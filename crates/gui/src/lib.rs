//! GPU-accelerated keyboard-driven frontend for Cadence (`winit` + `wgpu` + `glyphon`).
//!
//! Consumes immutable [`cadence_app::view::WorkspaceView`] snapshots and emits a single
//! painter-ordered [`DisplayList`] rendered with `&Theme` semantic tokens, WGSL SDF/scope/bloom
//! pipelines, and embedded hermetic `JetBrains Mono` typography.

pub mod canvas;
pub mod display;
pub mod gpu;
pub mod headless;
pub mod icon;
pub mod keys;
pub mod theme;
pub mod widgets;

use anyhow::{Context, Result};
use cadence_app::view::{AudioTelemetry, WorkspaceView};
use cadence_app::{App, AppOutcome, HostCommand};
use cadence_core::runtime::{AudioInputStatus, CapturePhase, MidiMessage};
use canvas::cluster::{draw_cluster_canvas, draw_cluster_float_layer, ClusterTransform};
use canvas::ribbon::{draw_score_ribbon, SCORE_RIBBON_H};
use canvas::{draw_leaf_drawer, preferred_drawer_height};
use display::DisplayList;
use gpu::GpuRenderer;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::Theme;
use widgets::chrome_bar::{
    draw_bottom_hints_bar, draw_top_chrome_bar, BOTTOM_CHROME_H, TOP_CHROME_H,
};
use widgets::jam_hud::{draw_jam_hud, JAM_HUD_H};
use widgets::radial_halo::draw_radial_halo;
use widgets::sheet::draw_sheet_modal;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent as WinitKeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode as PhysicalCode, ModifiersState, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowAttributes, WindowId};

/// Project `WorkspaceView` into `DisplayList` across `base`, `base_float`, and `overlay` layers
/// with balanced scissor clips and painter's order.
pub fn populate_display_list(
    dl: &mut DisplayList,
    view: &WorkspaceView,
    logical_width: f32,
    logical_height: f32,
    scale: f32,
    theme: &Theme,
) {
    let w = logical_width.max(1.0);
    let h = logical_height.max(1.0);
    dl.reset(w, h, scale.max(1.0));

    let viewport = dl.viewport;
    dl.fill(viewport, theme.surface.canvas);

    let (top_bar, rem) = viewport.split_top(TOP_CHROME_H.min(viewport.h * 0.15));
    let footer_h = if view.show_key_hints || view.status_banner.is_some() {
        BOTTOM_CHROME_H.min(rem.h * 0.14)
    } else {
        0.0
    };
    let (workspace_area, bottom_bar) = rem.split_bottom(footer_h);
    let (ribbon_rect, mut body_rect) =
        workspace_area.split_top(SCORE_RIBBON_H.min(workspace_area.h * 0.18));

    let jam_rect = if view.jam_hud.is_some() {
        let jh = JAM_HUD_H.min(body_rect.h * 0.36);
        let (rest, jr) = body_rect.split_bottom(jh);
        body_rect = rest;
        Some(jr)
    } else {
        None
    };

    let drawer_rect = if let Some(drawer) = &view.drawer {
        let dh = preferred_drawer_height(drawer, body_rect.h);
        let (rest, dr) = body_rect.split_bottom(dh);
        body_rect = rest;
        Some(dr)
    } else {
        None
    };

    let cluster_rect = body_rect;

    // 1. Base workspace surfaces in painter's order.
    draw_top_chrome_bar(dl, top_bar, view, theme);
    draw_score_ribbon(dl, ribbon_rect, &view.ribbon, theme);

    let cluster_xform: ClusterTransform = draw_cluster_canvas(
        dl,
        cluster_rect,
        &view.cluster,
        view.ribbon.playhead_fraction,
        theme,
    );

    let drawer_anchor = match (&view.drawer, drawer_rect) {
        (Some(drawer), Some(dr)) => Some(draw_leaf_drawer(
            dl,
            dr,
            drawer,
            view.cluster.drawer_has_focus,
            theme,
        )),
        _ => None,
    };

    if let (Some(jam), Some(jr)) = (&view.jam_hud, jam_rect) {
        draw_jam_hud(dl, jr, jam, theme);
    }

    if !bottom_bar.is_empty() {
        draw_bottom_hints_bar(dl, bottom_bar, view, theme);
    }

    // 2. Floating workspace badges & wire pills strictly above base text (`base_float`).
    dl.begin_base_float();
    draw_cluster_float_layer(dl, cluster_rect, &view.cluster, cluster_xform, theme);

    // 3. Modal / Halo overlays rendered strictly on top of base & base_float, crisp and bloom-free.
    if view.radial.is_some() || view.sheet.is_some() {
        dl.begin_overlay();
        if let Some(halo) = &view.radial {
            let screen_anchor = match halo.anchor {
                cadence_app::view::RadialAnchor::Cluster(pt) => cluster_xform.map_point(pt),
                cadence_app::view::RadialAnchor::Drawer => {
                    drawer_anchor.unwrap_or_else(|| workspace_area.center())
                }
            };
            draw_radial_halo(dl, halo, screen_anchor, workspace_area, theme);
        }
        if let Some(sheet) = &view.sheet {
            draw_sheet_modal(dl, viewport, sheet, theme);
        }
    }
}

/// Result returned by [`HostBridge::poll_host`] on each event-loop wakeup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostPollResult {
    /// Set when host background work (e.g. a `--ctl` control request) mutated state and needs redraw.
    pub redraw: bool,
    /// Set when a host action requested clean GUI shutdown.
    pub quit: bool,
}

/// Dimensions and scale factor of a PNG captured by [`FrameCapture::capture_png`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// Offscreen PNG capture capability supplied to [`HostBridge::poll_host`] while the GPU window is live.
pub trait FrameCapture {
    fn capture_png(
        &mut self,
        view: &WorkspaceView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame>;
}

/// Host runtime bridge supplied by the `cadence` binary to the GUI event loop.
pub trait HostBridge {
    fn telemetry(&self) -> AudioTelemetry;
    fn apply_outcome(&mut self, app: &mut App, outcome: &AppOutcome) -> Result<()>;
    fn poll_midi(&mut self) -> Vec<MidiMessage>;
    /// Register an immediate event-loop wakeup callback invoked by off-GUI threads (such as `--ctl`).
    fn set_wake_callback(&mut self, _wake: Arc<dyn Fn() + Send + Sync>) {}
    /// Drain any pending host-initiated work (such as `--ctl` socket requests) synchronously on the GUI thread.
    fn poll_host(
        &mut self,
        _app: &mut App,
        _capture: Option<&mut dyn FrameCapture>,
    ) -> HostPollResult {
        HostPollResult::default()
    }
}

/// Interactive GUI launch options.
#[derive(Clone, Debug)]
pub struct GuiOptions {
    pub title: String,
}

impl Default for GuiOptions {
    fn default() -> Self {
        Self {
            title: "Cadence".into(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct GuiWake;

/// Launch the interactive keyboard-driven `wgpu` GUI frontend.
pub fn run_gui(app: &mut App, host: &mut dyn HostBridge, options: &GuiOptions) -> Result<()> {
    let mut builder = EventLoop::<GuiWake>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_default_menu(false);
    }
    let event_loop = builder.build().context("Creating winit event loop")?;
    let proxy = event_loop.create_proxy();
    host.set_wake_callback(Arc::new(move || {
        let _ = proxy.send_event(GuiWake);
    }));
    let initial_normal_size = app.config.window_dimensions();
    let mut runner = GuiApp {
        app,
        host,
        options,
        modifiers: ModifiersState::empty(),
        gpu: None,
        last_normal_size: initial_normal_size,
        shutdown_done: false,
        redraw_needed: true,
        occluded: false,
        surface_occluded: false,
        next_surface_probe: None,
        next_frame_at: None,
        cached_telemetry: None,
        telemetry_for_redraw: false,
        telemetry_from_redraw: false,
        was_active_audio: false,
        error: None,
    };
    event_loop
        .run_app(&mut runner)
        .context("Running winit event loop")?;
    if let Some(err) = runner.error {
        return Err(err);
    }
    Ok(())
}

struct WindowGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    renderer: GpuRenderer,
    display_list: DisplayList,
    // Keep window last so `surface` drops before `window`.
    window: Arc<Window>,
}

impl WindowGpu {
    fn new(window: Arc<Window>, event_loop: &ActiveEventLoop) -> Result<Self> {
        pollster::block_on(Self::new_async(window, event_loop))
    }

    async fn new_async(window: Arc<Window>, event_loop: &ActiveEventLoop) -> Result<Self> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(event_loop.owned_display_handle()),
        ));
        let surface = instance
            .create_surface(Arc::clone(&window))
            .context("Creating wgpu surface")?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .context("Requesting GPU adapter")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .context("Requesting GPU device")?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .unwrap_or(caps.formats[0]);
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes[0]
        };
        let alpha_mode = caps.alpha_modes[0];
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &surface_config);

        let scale = (window.scale_factor() as f32).max(1.0);
        let renderer = GpuRenderer::new(&device, &queue, format, width, height);
        let display_list = DisplayList::new(width as f32 / scale, height as f32 / scale, scale);
        Ok(Self {
            device,
            queue,
            surface,
            surface_config,
            renderer,
            display_list,
            window,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
        self.renderer.resize(&self.device, width, height);
    }

    fn logical_size(&self) -> (f32, f32) {
        let scale = (self.window.scale_factor() as f32).max(1.0);
        (
            self.surface_config.width as f32 / scale,
            self.surface_config.height as f32 / scale,
        )
    }
}

impl FrameCapture for WindowGpu {
    fn capture_png(
        &mut self,
        view: &WorkspaceView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame> {
        let surface_w = self.surface_config.width.max(64);
        let surface_h = self.surface_config.height.max(64);
        let has_override = width_override.is_some() || height_override.is_some();
        let (phys_w, phys_h, scale) = if has_override {
            let (lw, lh) = self.logical_size();
            let w = width_override.unwrap_or_else(|| (lw.round() as u32).max(64));
            let h = height_override.unwrap_or_else(|| (lh.round() as u32).max(64));
            (w.max(64), h.max(64), 1.0_f32)
        } else {
            (
                surface_w,
                surface_h,
                (self.window.scale_factor() as f32).max(1.0),
            )
        };
        let logical_w = phys_w as f32 / scale;
        let logical_h = phys_h as f32 / scale;
        let format = self.surface_config.format;
        let (target_tex, target_view) =
            headless::create_offscreen_target_with_format(&self.device, phys_w, phys_h, format);

        let resized_temporarily =
            phys_w != self.surface_config.width || phys_h != self.surface_config.height;
        if resized_temporarily {
            self.renderer.resize(&self.device, phys_w, phys_h);
        }

        let active_theme = Theme::from_id(view.theme);
        populate_display_list(
            &mut self.display_list,
            view,
            logical_w,
            logical_h,
            scale,
            &active_theme,
        );
        let render_result = self.renderer.render(
            &self.device,
            &self.queue,
            &target_view,
            &self.display_list,
            &active_theme,
        );
        if resized_temporarily {
            self.renderer.resize(
                &self.device,
                self.surface_config.width.max(1),
                self.surface_config.height.max(1),
            );
        }
        render_result?;

        let rgba = headless::readback_texture_rgba8(
            &self.device,
            &self.queue,
            &target_tex,
            phys_w,
            phys_h,
            format,
        )?;
        headless::save_rgba8_png(out_path, phys_w, phys_h, &rgba)?;
        Ok(CapturedFrame {
            width: phys_w,
            height: phys_h,
            scale,
        })
    }
}

const ACTIVE_FRAME_INTERVAL: Duration = Duration::from_millis(16);

struct GuiApp<'a> {
    app: &'a mut App,
    host: &'a mut dyn HostBridge,
    options: &'a GuiOptions,
    modifiers: ModifiersState,
    gpu: Option<WindowGpu>,
    last_normal_size: (u32, u32),
    shutdown_done: bool,
    redraw_needed: bool,
    occluded: bool,
    surface_occluded: bool,
    next_surface_probe: Option<Instant>,
    next_frame_at: Option<Instant>,
    cached_telemetry: Option<AudioTelemetry>,
    telemetry_for_redraw: bool,
    telemetry_from_redraw: bool,
    was_active_audio: bool,
    error: Option<anyhow::Error>,
}

impl GuiApp<'_> {
    fn is_hidden(&self) -> bool {
        self.occluded
            || self.gpu.as_ref().is_some_and(|gpu| {
                gpu.window.is_minimized().unwrap_or(false)
                    || gpu.window.inner_size().width == 0
                    || gpu.window.inner_size().height == 0
            })
    }

    fn poll_background(&mut self) -> HostPollResult {
        let mut result = HostPollResult::default();
        for msg in self.host.poll_midi() {
            let out = self.app.handle_midi(msg);
            if let Err(err) = self.host.apply_outcome(self.app, &out) {
                self.app.status = Some(format!("Audio: {err:#}"));
            }
            result.quit |= out.quit;
            self.redraw_needed = true;
            result.redraw = true;
        }
        let host_polled = self.host.poll_host(
            self.app,
            self.gpu.as_mut().map(|g| g as &mut dyn FrameCapture),
        );
        if host_polled.redraw {
            self.redraw_needed = true;
            result.redraw = true;
        }
        result.quit |= host_polled.quit;
        result
    }

    fn take_or_fetch_redraw_telemetry(&mut self) -> AudioTelemetry {
        if self.telemetry_for_redraw {
            self.telemetry_for_redraw = false;
            if let Some(t) = self.cached_telemetry.take() {
                return t;
            }
        }
        self.host.telemetry()
    }

    fn take_or_fetch_wait_telemetry(&mut self) -> AudioTelemetry {
        if self.telemetry_from_redraw {
            self.telemetry_from_redraw = false;
            if let Some(t) = self.cached_telemetry.take() {
                return t;
            }
        }
        self.host.telemetry()
    }

    fn record_normal_window_size(&mut self, lw: f32, lh: f32) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        if gpu.window.is_maximized()
            || gpu.window.fullscreen().is_some()
            || gpu.window.is_minimized().unwrap_or(false)
        {
            return;
        }
        if lw >= f32::from(cadence_core::config::MIN_WINDOW_WIDTH as u16)
            && lh >= f32::from(cadence_core::config::MIN_WINDOW_HEIGHT as u16)
        {
            self.last_normal_size = (
                (lw.round() as u32).clamp(
                    cadence_core::config::MIN_WINDOW_WIDTH,
                    cadence_core::config::MAX_WINDOW_WIDTH,
                ),
                (lh.round() as u32).clamp(
                    cadence_core::config::MIN_WINDOW_HEIGHT,
                    cadence_core::config::MAX_WINDOW_HEIGHT,
                ),
            );
        }
    }

    fn request_quit(&mut self, event_loop: &ActiveEventLoop) {
        self.shutdown();
        event_loop.exit();
    }

    fn handle_os_window_shortcut(
        &mut self,
        event: &WinitKeyEvent,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        if !cfg!(target_os = "macos")
            || event.state != ElementState::Pressed
            || event.repeat
            || !self.modifiers.super_key()
            || self.modifiers.control_key()
            || self.modifiers.alt_key()
        {
            return false;
        }
        let is_key = |ch: char, phys: PhysicalCode| {
            matches!(&event.logical_key, Key::Character(s) if s.eq_ignore_ascii_case(&ch.to_string()))
                || matches!(event.physical_key, PhysicalKey::Code(code) if code == phys)
        };
        if is_key('q', PhysicalCode::KeyQ) || is_key('w', PhysicalCode::KeyW) {
            self.request_quit(event_loop);
            return true;
        }
        if is_key('m', PhysicalCode::KeyM) {
            if let Some(gpu) = &self.gpu {
                gpu.window.set_minimized(true);
            }
            return true;
        }
        false
    }

    fn release_jam_notes(&mut self) {
        let mut cmds = self.app.jam.release_all();
        if !cmds.is_empty() {
            cmds.push(HostCommand::AllNotesOff);
            let out = AppOutcome {
                revision: self.app.revision(),
                dirty: self.app.dirty(),
                commands: cmds,
                ..AppOutcome::default()
            };
            let _ = self.host.apply_outcome(self.app, &out);
        }
    }

    fn shutdown(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        let state = self.gpu.as_ref().map(|gpu| {
            let maximized = gpu.window.is_maximized();
            let fullscreen = gpu.window.fullscreen().is_some();
            let normal_size =
                (!maximized && !fullscreen && !gpu.window.is_minimized().unwrap_or(false))
                    .then(|| gpu.logical_size());
            (maximized, fullscreen, normal_size)
        });
        if let Some((maximized, fullscreen, normal_size)) = state {
            if let Some((lw, lh)) = normal_size {
                self.record_normal_window_size(lw, lh);
            }
            let (w, h) = self.last_normal_size;
            self.app.config.window_width = Some(w);
            self.app.config.window_height = Some(h);
            self.app.config.window_maximized = maximized;
            self.app.config.window_fullscreen = fullscreen;
            let _ = self.app.host_io.save_user_config(&self.app.config);
        }
        let mut cmds = self.app.jam.release_all();
        cmds.push(HostCommand::AllNotesOff);
        cmds.push(HostCommand::Quit);
        let out = AppOutcome {
            revision: self.app.revision(),
            dirty: self.app.dirty(),
            quit: true,
            commands: cmds,
            ..AppOutcome::default()
        };
        let _ = self.host.apply_outcome(self.app, &out);
    }

    fn is_audio_active(&self, t: &AudioTelemetry) -> bool {
        let active_input = t.input.capture_phase != CapturePhase::Idle
            || t.input.peak[0] > 1e-4
            || t.input.peak[1] > 1e-4
            || t.input.peak_hold[0] > 1e-4
            || t.input.peak_hold[1] > 1e-4
            || t.input.status == AudioInputStatus::Running;
        let active_buses = t.bus_meters.values().any(|m| {
            m.output_peak[0] > 1e-4
                || m.output_peak[1] > 1e-4
                || m.input_peak[0] > 1e-4
                || m.input_peak[1] > 1e-4
        });
        t.playing
            || t.master_peak[0] > 1e-4
            || t.master_peak[1] > 1e-4
            || active_input
            || t.audition_active
            || self.app.transport.audition_node.is_some()
            || !self.app.jam.held.is_empty()
            || !t.sampler_playheads.is_empty()
            || active_buses
    }

    /// Compute `(should_request_redraw, wait_deadline)` for visible unoccluded `about_to_wait`,
    /// emitting one final settling redraw when transitioning from `active_audio -> idle`.
    fn decide_wait_pacing(&mut self, now: Instant, telemetry: AudioTelemetry) -> (bool, Instant) {
        let active_audio = self.is_audio_active(&telemetry);
        if self.redraw_needed {
            self.was_active_audio = active_audio;
            let next = now + ACTIVE_FRAME_INTERVAL;
            self.next_frame_at = Some(next);
            self.cached_telemetry = Some(telemetry);
            self.telemetry_for_redraw = true;
            (true, next)
        } else if active_audio {
            self.was_active_audio = true;
            let target = self.next_frame_at.unwrap_or(now);
            if now >= target {
                let next = now + ACTIVE_FRAME_INTERVAL;
                self.next_frame_at = Some(next);
                self.cached_telemetry = Some(telemetry);
                self.telemetry_for_redraw = true;
                (true, next)
            } else {
                self.cached_telemetry = Some(telemetry);
                (false, target)
            }
        } else if self.was_active_audio {
            self.was_active_audio = false;
            self.next_frame_at = None;
            self.cached_telemetry = Some(telemetry);
            self.telemetry_for_redraw = true;
            (true, now + ACTIVE_FRAME_INTERVAL)
        } else {
            self.next_frame_at = None;
            self.cached_telemetry = Some(telemetry);
            (false, now + Duration::from_millis(120))
        }
    }
}

impl ApplicationHandler<GuiWake> for GuiApp<'_> {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: GuiWake) {
        let polled = self.poll_background();
        if polled.quit {
            self.shutdown();
            event_loop.exit();
            return;
        }
        if polled.redraw {
            self.redraw_needed = true;
            self.telemetry_for_redraw = false;
            if !self.is_hidden() {
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        let (init_w, init_h) = self.app.config.window_dimensions();
        self.last_normal_size = (init_w, init_h);
        let mut attrs = icon::apply_window_icon(
            WindowAttributes::default()
                .with_title(self.options.title.clone())
                .with_inner_size(LogicalSize::new(f64::from(init_w), f64::from(init_h)))
                .with_min_inner_size(LogicalSize::new(
                    f64::from(cadence_core::config::MIN_WINDOW_WIDTH),
                    f64::from(cadence_core::config::MIN_WINDOW_HEIGHT),
                )),
        );
        if self.app.config.window_fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        } else if self.app.config.window_maximized {
            attrs = attrs.with_maximized(true);
        }

        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::{OptionAsAlt, WindowAttributesExtMacOS};
            attrs = attrs.with_option_as_alt(OptionAsAlt::Both);
            icon::install_app_icon();
        }

        match event_loop.create_window(attrs) {
            Ok(window) => {
                let window = Arc::new(window);
                match WindowGpu::new(Arc::clone(&window), event_loop) {
                    Ok(gpu) => {
                        self.gpu = Some(gpu);
                        self.redraw_needed = true;
                        window.request_redraw();
                    }
                    Err(err) => {
                        self.error = Some(err);
                        event_loop.exit();
                    }
                }
            }
            Err(err) => {
                self.error = Some(err.into());
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.request_quit(event_loop);
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::Focused(false) => {
                self.release_jam_notes();
                self.redraw_needed = true;
            }
            WindowEvent::Focused(true) => {
                self.occluded = false;
                self.surface_occluded = false;
                self.next_surface_probe = None;
                self.redraw_needed = true;
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if !occluded {
                    self.surface_occluded = false;
                    self.next_surface_probe = None;
                    self.redraw_needed = true;
                    if let Some(gpu) = &self.gpu {
                        gpu.window.request_redraw();
                    }
                }
            }
            WindowEvent::Resized(size) => {
                let logical_size = if let Some(gpu) = &mut self.gpu {
                    gpu.resize(size.width, size.height);
                    if size.width > 0 && size.height > 0 {
                        let scale = (gpu.window.scale_factor() as f32).max(1.0);
                        gpu.window.request_redraw();
                        Some((size.width as f32 / scale, size.height as f32 / scale))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((lw, lh)) = logical_size {
                    self.record_normal_window_size(lw, lh);
                }
                self.redraw_needed = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let logical_size = if let Some(gpu) = &mut self.gpu {
                    let size = gpu.window.inner_size();
                    gpu.resize(size.width, size.height);
                    gpu.window.request_redraw();
                    let sf = (scale_factor as f32).max(1.0);
                    if size.width > 0 && size.height > 0 {
                        Some((size.width as f32 / sf, size.height as f32 / sf))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((lw, lh)) = logical_size {
                    self.record_normal_window_size(lw, lh);
                }
                self.redraw_needed = true;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if self.handle_os_window_shortcut(&event, event_loop) {
                    return;
                }
                let Some(key) = keys::from_winit(&event, self.modifiers) else {
                    return;
                };
                if self.poll_background().quit {
                    self.shutdown();
                    event_loop.exit();
                    return;
                }
                let out = self.app.handle_key(key);
                if let Err(err) = self.host.apply_outcome(self.app, &out) {
                    self.app.status = Some(format!("Audio: {err:#}"));
                }
                if out.quit {
                    self.shutdown();
                    event_loop.exit();
                    return;
                }
                self.redraw_needed = true;
                self.telemetry_for_redraw = false;
                if !self.is_hidden() {
                    if let Some(gpu) = &self.gpu {
                        gpu.window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if self.poll_background().quit {
                    self.shutdown();
                    event_loop.exit();
                    return;
                }
                let telemetry = self.take_or_fetch_redraw_telemetry();
                if self.is_hidden() {
                    self.cached_telemetry = Some(telemetry);
                    self.telemetry_from_redraw = true;
                    self.redraw_needed = false;
                    return;
                }

                let view = self.app.workspace_view(&telemetry);
                if let Some(gpu) = &mut self.gpu {
                    let scale = (gpu.window.scale_factor() as f32).max(1.0);
                    let logical_w = gpu.surface_config.width as f32 / scale;
                    let logical_h = gpu.surface_config.height as f32 / scale;
                    let active_theme = Theme::from_id(view.theme);
                    populate_display_list(
                        &mut gpu.display_list,
                        &view,
                        logical_w,
                        logical_h,
                        scale,
                        &active_theme,
                    );

                    match gpu.surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(surface_tex)
                        | wgpu::CurrentSurfaceTexture::Suboptimal(surface_tex) => {
                            self.surface_occluded = false;
                            self.next_surface_probe = None;
                            let tex_view = surface_tex
                                .texture
                                .create_view(&wgpu::TextureViewDescriptor::default());
                            if let Err(err) = gpu.renderer.render(
                                &gpu.device,
                                &gpu.queue,
                                &tex_view,
                                &gpu.display_list,
                                &active_theme,
                            ) {
                                self.app.status = Some(format!("GPU: {err:#}"));
                            }
                            gpu.queue.present(surface_tex);
                        }
                        wgpu::CurrentSurfaceTexture::Outdated
                        | wgpu::CurrentSurfaceTexture::Lost => {
                            let size = gpu.window.inner_size();
                            gpu.resize(size.width, size.height);
                        }
                        wgpu::CurrentSurfaceTexture::Timeout
                        | wgpu::CurrentSurfaceTexture::Occluded => {
                            self.surface_occluded = true;
                            self.next_surface_probe = Some(Instant::now() + ACTIVE_FRAME_INTERVAL);
                        }
                        wgpu::CurrentSurfaceTexture::Validation => {
                            self.app.status = Some("GPU surface validation error".into());
                        }
                    }
                }
                self.was_active_audio = self.is_audio_active(&telemetry);
                self.cached_telemetry = Some(telemetry);
                self.telemetry_from_redraw = true;
                self.next_frame_at = Some(Instant::now() + ACTIVE_FRAME_INTERVAL);
                self.redraw_needed = false;
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.shutdown();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.poll_background().quit {
            self.shutdown();
            event_loop.exit();
            return;
        }
        let telemetry = self.take_or_fetch_wait_telemetry();
        let active_audio = self.is_audio_active(&telemetry);

        if self.is_hidden() {
            self.was_active_audio = active_audio;
            self.cached_telemetry = Some(telemetry);
            let wait = if active_audio {
                ACTIVE_FRAME_INTERVAL
            } else {
                Duration::from_millis(50)
            };
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + wait));
            return;
        }

        if self.surface_occluded {
            self.was_active_audio = active_audio;
            let now = Instant::now();
            let delay = if active_audio || self.redraw_needed {
                ACTIVE_FRAME_INTERVAL
            } else {
                Duration::from_millis(50)
            };
            let probe_at = self.next_surface_probe.unwrap_or_else(|| now + delay);
            if now >= probe_at {
                let next = now + delay;
                self.next_surface_probe = Some(next);
                self.cached_telemetry = Some(telemetry);
                self.telemetry_for_redraw = true;
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(next));
            } else {
                self.cached_telemetry = Some(telemetry);
                event_loop.set_control_flow(ControlFlow::WaitUntil(probe_at));
            }
            return;
        }

        let now = Instant::now();
        let (request_redraw, wake_at) = self.decide_wait_pacing(now, telemetry);
        if request_redraw {
            if let Some(gpu) = &self.gpu {
                gpu.window.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake_at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::MemoryHostIo;
    use cadence_core::graph::Project;
    use std::cell::Cell;

    struct CountingBridge {
        queries: Cell<usize>,
        playing: bool,
    }

    impl HostBridge for CountingBridge {
        fn telemetry(&self) -> AudioTelemetry {
            self.queries.set(self.queries.get() + 1);
            AudioTelemetry {
                playing: self.playing,
                sample_rate: 48_000,
                ..AudioTelemetry::default()
            }
        }

        fn apply_outcome(&mut self, _app: &mut App, _outcome: &AppOutcome) -> Result<()> {
            Ok(())
        }

        fn poll_midi(&mut self) -> Vec<MidiMessage> {
            Vec::new()
        }
    }

    #[test]
    fn redraw_and_wait_cache_telemetry_without_duplicate_host_queries() {
        let host_io = Arc::new(MemoryHostIo::default());
        let mut app = App::from_project(Project::default(), host_io);
        let mut bridge = CountingBridge {
            queries: Cell::new(0),
            playing: true,
        };
        let opts = GuiOptions::default();
        let mut runner = GuiApp {
            app: &mut app,
            host: &mut bridge,
            options: &opts,
            modifiers: ModifiersState::empty(),
            gpu: None,
            last_normal_size: (1440, 900),
            shutdown_done: false,
            redraw_needed: true,
            occluded: false,
            surface_occluded: false,
            next_surface_probe: None,
            next_frame_at: None,
            cached_telemetry: None,
            telemetry_for_redraw: false,
            telemetry_from_redraw: false,
            was_active_audio: false,
            error: None,
        };

        let t1 = runner.take_or_fetch_redraw_telemetry();
        runner.cached_telemetry = Some(t1);
        runner.telemetry_from_redraw = true;
        let wait_t = runner.take_or_fetch_wait_telemetry();
        assert!(wait_t.playing);

        runner.cached_telemetry = Some(wait_t);
        runner.telemetry_for_redraw = true;
        let redraw_t = runner.take_or_fetch_redraw_telemetry();
        assert!(redraw_t.playing);
        assert!(!runner.telemetry_for_redraw);
        drop(runner);
        assert_eq!(bridge.queries.get(), 1);
    }

    #[test]
    fn active_to_idle_transition_triggers_settling_redraw_and_checks_all_live_sources() {
        use cadence_app::view::BusMeterTelemetry;
        use cadence_app::{KeyEventKind, KeySequence, KeyStep};
        use cadence_core::graph::NodeBody;
        use cadence_core::rack::VcoModule;

        let host_io = Arc::new(MemoryHostIo::default());
        let mut project = Project::default();
        let vco_id = project
            .graph
            .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let master_id = project.graph.master_bus_id().unwrap();
        let mut app = App::from_project(project, host_io);
        let mut bridge = CountingBridge {
            queries: Cell::new(0),
            playing: false,
        };
        let opts = GuiOptions::default();
        let mut runner = GuiApp {
            app: &mut app,
            host: &mut bridge,
            options: &opts,
            modifiers: ModifiersState::empty(),
            gpu: None,
            last_normal_size: (1440, 900),
            shutdown_done: false,
            redraw_needed: false,
            occluded: false,
            surface_occluded: false,
            next_surface_probe: None,
            next_frame_at: None,
            cached_telemetry: None,
            telemetry_for_redraw: false,
            telemetry_from_redraw: false,
            was_active_audio: false,
            error: None,
        };

        let silent = AudioTelemetry::default();
        assert!(!runner.is_audio_active(&silent));

        // 1. Pre-RT-mailbox `audition_node` keeps pacing active.
        runner.app.transport.audition_node = Some(vco_id);
        assert!(runner.is_audio_active(&silent));
        runner.app.transport.audition_node = None;

        // 2. Sustained Jam notes keep pacing active even before RT peak telemetry arrives.
        runner.app.handle_key_sequence(
            &KeySequence::from_steps([
                KeyStep::stroke(";"),
                KeyStep::event("z", KeyEventKind::Press),
            ])
            .unwrap(),
        );
        assert!(!runner.app.jam.held.is_empty());
        assert!(runner.is_audio_active(&silent));
        runner.app.jam.release_all();

        // 3. Sampler playheads and non-master bus meters keep pacing active.
        let mut playhead_tel = AudioTelemetry::default();
        playhead_tel.sampler_playheads.insert(vco_id, vec![1200]);
        assert!(runner.is_audio_active(&playhead_tel));

        let mut bus_tel = AudioTelemetry::default();
        bus_tel.bus_meters.insert(
            master_id,
            BusMeterTelemetry {
                output_peak: [0.25, 0.22],
                ..BusMeterTelemetry::default()
            },
        );
        assert!(runner.is_audio_active(&bus_tel));

        // 4. Active -> Idle settling redraw: while active, `was_active_audio` latches `true`;
        //    the first silent `about_to_wait` requests one settling redraw, and the next sleeps 120ms.
        let t0 = Instant::now();
        let (req_active, wake_active) = runner.decide_wait_pacing(t0, bus_tel);
        assert!(req_active);
        assert!(runner.was_active_audio);
        assert!(runner.telemetry_for_redraw);
        assert_eq!(wake_active, t0 + ACTIVE_FRAME_INTERVAL);

        // Simulate RedrawRequested consuming the cached active frame.
        let _ = runner.take_or_fetch_redraw_telemetry();
        runner.redraw_needed = false;

        let t1 = t0 + ACTIVE_FRAME_INTERVAL;
        let (req_settle, wake_settle) = runner.decide_wait_pacing(t1, AudioTelemetry::default());
        assert!(
            req_settle,
            "first silent frame after active audio must trigger a settling redraw"
        );
        assert!(!runner.was_active_audio);
        assert!(runner.telemetry_for_redraw);
        assert_eq!(wake_settle, t1 + ACTIVE_FRAME_INTERVAL);

        // Consume settling frame; subsequent silent wait sleeps 120ms with zero redraw request.
        let _ = runner.take_or_fetch_redraw_telemetry();
        let t2 = t1 + ACTIVE_FRAME_INTERVAL;
        let (req_idle, wake_idle) = runner.decide_wait_pacing(t2, AudioTelemetry::default());
        assert!(!req_idle);
        assert_eq!(wake_idle, t2 + Duration::from_millis(120));
    }
}
