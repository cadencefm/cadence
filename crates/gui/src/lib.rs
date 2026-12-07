//! GPU-accelerated keyboard, mouse & trackpad frontend for Cadence (`winit` + `wgpu` + textureless `Slug`).
//!
//! Consumes immutable [`cadence_app::view::WorkspaceView`] snapshots and emits a single
//! painter-ordered [`DisplayList`] across three Z layers (`base`, `base_float`, `overlay`)
//! for the Derived Causal Starfield, Floating Arrangement Ribbon, 4 Symmetrical Corner Moons,
//! 11 Full-Stage Graphic Lenses, Radial Halo, Jam HUD, and Earned-Split Stage Glass Sheets,
//! rendered with `&Theme` semantic tokens, `&UiMetrics` scaling, WGSL SDF/scope/Slug/bloom
//! pipelines, co-emitted [`hit::HitMap`] targets, and embedded dual-font `Intel One Mono`
//! (default) + `JetBrains Mono` Slug GPU vector outlines.

pub mod canvas;
pub mod display;
pub mod font;
pub mod gpu;
pub mod headless;
pub mod hit;
pub mod icon;
pub mod keys;
pub mod layout;
pub mod metrics;
pub mod pointer;
pub mod theme;
pub mod widgets;

pub use pointer::{
    PointerButtonKind, PointerController, PointerDispatchResult, PointerMods,
    SyntheticPointerGesture,
};

use anyhow::{Context, Result};
use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::view::prelude::{
    AudioInputStatus, CapturePhase, MidiMessage, WorkspaceMode, MAX_WINDOW_HEIGHT,
    MAX_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
};
use cadence_app::view::{AudioTelemetry, WorkspaceView};
use cadence_app::{App, AppOutcome, HostCommand};
use canvas::arrangement_ribbon::draw_arrangement_ribbon;
use canvas::corner_moons::draw_corner_moons;
use canvas::lenses::draw_full_stage_lens;
use canvas::lenses::geometry::{
    lens_header_height, workspace_footer_height, WORKSPACE_JAM_HUD_MAX_H_FRAC,
};
use canvas::starfield::{draw_starfield_canvas, draw_starfield_float_layer};
use display::DisplayList;
use gpu::GpuRenderer;
use metrics::UiMetrics;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::Theme;
use widgets::chrome_bar::{draw_bottom_hints_bar, draw_breadcrumb_pill, draw_top_chrome_bar};
use widgets::jam_hud::{draw_jam_hud, jam_hud_height};
use widgets::radial_halo::{draw_radial_halo_with_tether, RadialBloomAnim};
use widgets::sheet::{draw_confirm_modal, draw_sheet_modal};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent as WinitKeyEvent, MouseButton, MouseScrollDelta,
    WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode as PhysicalCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowAttributes, WindowId};

/// Minimum physical GPU render target dimension in pixels (shared with [`headless`]).
pub(crate) const MIN_GPU_TARGET_DIM_PX: u32 = 64;
/// Base safe stage inset keeping compact Lens radials inside the Lens stage border (`8.0 px` at `1.0×`).
const LENS_RADIAL_SAFE_INSET_BASE_PX: f32 = 8.0;
/// Base corner-moon radial safe workspace inset (`10.0 px` at `1.0×`).
const MOON_RADIAL_SAFE_INSET_BASE_PX: f32 = 10.0;
/// Silence floor above which audio meters keep the GUI redraw loop active.
const AUDIO_ACTIVITY_EPSILON: f32 = 1e-4;
/// Sustained key-repeat hold thresholds & multipliers (`1× -> 2× -> 4×`).
const REPEAT_ACCEL_MID_STREAK: u32 = 6;
const REPEAT_ACCEL_HIGH_STREAK: u32 = 14;
const REPEAT_ACCEL_MID_MULT: u32 = 2;
const REPEAT_ACCEL_HIGH_MULT: u32 = 4;
const REPEAT_MAX_QUEUED: u32 = 2;
const REPEAT_MAX_STEPS: u32 = 4;
/// Idle background poll cadence when hidden/occluded (`50 ms`, 20 Hz) vs visible idle (`120 ms`).
const HIDDEN_IDLE_POLL_INTERVAL: Duration = Duration::from_millis(50);
const VISIBLE_IDLE_POLL_INTERVAL: Duration = Duration::from_millis(120);

/// Project `WorkspaceView` into `DisplayList` across `base`, `base_float`, and `overlay` layers
/// with balanced scissor clips and painter's order (settled static layout for headless & snapshots).
pub fn populate_display_list(
    dl: &mut DisplayList,
    view: &WorkspaceView,
    logical_width: f32,
    logical_height: f32,
    scale: f32,
    theme: &Theme,
) {
    populate_display_list_with_pointer(
        dl,
        view,
        logical_width,
        logical_height,
        scale,
        theme,
        None,
        None,
    );
}

/// Project `WorkspaceView` into `DisplayList` with active [`UiMetrics`], dual-font Slug face,
/// Causal Starfield, Slim Floating Arrangement Ribbon, 4 Corner Moons, and Full-Stage Graphic Lenses.
pub fn populate_display_list_animated(
    dl: &mut DisplayList,
    view: &WorkspaceView,
    logical_width: f32,
    logical_height: f32,
    scale: f32,
    theme: &Theme,
    anim: Option<&mut RadialBloomAnim>,
) {
    populate_display_list_with_pointer(
        dl,
        view,
        logical_width,
        logical_height,
        scale,
        theme,
        anim,
        None,
    );
}

/// Project `WorkspaceView` into `DisplayList` including live [`PointerController`] gesture overlays
/// (Marking-Menu Flick ray + `38 px` threshold ring and Magnetic `+18 px` Drag-to-Patch Bezier cord).
#[allow(clippy::too_many_arguments)]
pub fn populate_display_list_with_pointer(
    dl: &mut DisplayList,
    view: &WorkspaceView,
    logical_width: f32,
    logical_height: f32,
    scale: f32,
    theme: &Theme,
    anim: Option<&mut RadialBloomAnim>,
    pointer: Option<&PointerController>,
) {
    let w = logical_width.max(1.0);
    let h = logical_height.max(1.0);
    dl.reset(w, h, scale.max(1.0));
    dl.set_font_family(view.font_family);

    let viewport = dl.viewport;
    let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
    let frame_theme = theme.with_font_tokens(ui.font);

    dl.fill(viewport, frame_theme.starfield.sky_void);

    let (top_bar, rem) = viewport.split_top(ui.top_chrome_h);
    let footer_h = workspace_footer_height(view, &ui);
    let (workspace_area, bottom_bar) = rem.split_bottom(footer_h);

    let mut body_rect = workspace_area;
    let jam_rect = if view.jam_hud.is_some() {
        let jh = jam_hud_height(&ui).min(body_rect.h * WORKSPACE_JAM_HUD_MAX_H_FRAC);
        let (rest, jr) = body_rect.split_bottom(jh);
        body_rect = rest;
        Some(jr)
    } else {
        None
    };

    let lens_active = view.mode == WorkspaceMode::Lens && view.lens.is_some();

    // Let the open obsidian night sky breathe edge-to-edge behind the floating top capsules
    // and floating bottom hint pill (stopping above Jam HUD when docked).
    let sky_h = if jam_rect.is_some() {
        (body_rect.bottom() - viewport.y).max(0.0)
    } else {
        viewport.h
    };
    let starfield_rect = display::Rect::new(viewport.x, viewport.y, viewport.w, sky_h);

    // 1. Base workspace surfaces in painter's order.
    let starfield_xform =
        draw_starfield_canvas(dl, starfield_rect, &view.starfield, &ui, &frame_theme);

    if let (Some(jam), Some(jr)) = (&view.jam_hud, jam_rect) {
        draw_jam_hud(dl, jr, jam, &ui, &frame_theme);
    }

    // 2. Floating layer (`base_float`): Starfield pills -> Full-Stage Lens ->
    //    Slim Floating Arrangement Ribbon -> 4 Symmetrical Corner Moons ->
    //    Floating Top 3-Island Chrome, Top-Left Breadcrumb Pill & Bottom Hint/Toast Pill.
    dl.begin_base_float();
    if !lens_active {
        let toast_lift = if view.status_toast.is_some() {
            42.0 * ui.ui_scale
        } else {
            0.0
        };
        draw_starfield_float_layer(
            dl,
            starfield_rect,
            body_rect.bottom() - toast_lift,
            &view.starfield,
            &starfield_xform,
            &ui,
            &frame_theme,
        );
    }

    let lens_anchor = if lens_active {
        view.lens.as_ref().map(|lens| {
            draw_full_stage_lens(
                dl,
                body_rect,
                lens,
                view.arrangement_ribbon.visible,
                &ui,
                &frame_theme,
            )
        })
    } else {
        None
    };

    let ribbon_rect = draw_arrangement_ribbon(
        dl,
        body_rect,
        &view.arrangement_ribbon,
        lens_active,
        &ui,
        &frame_theme,
    );
    draw_corner_moons(dl, body_rect, &view.moons, &ui, &frame_theme);
    draw_top_chrome_bar(dl, top_bar, view, &ui, &frame_theme);
    draw_breadcrumb_pill(dl, body_rect, ribbon_rect, view, &ui, &frame_theme);
    if !bottom_bar.is_empty() || view.status_toast.is_some() {
        draw_bottom_hints_bar(dl, bottom_bar, view, &ui, &frame_theme);
    }

    // Advance radial bloom animation cleanly without mutating stationary Starfield coordinates.
    let bloom = if let Some(a) = anim {
        a.step_radial(Instant::now(), view.radial.is_some());
        a.radial_bloom()
    } else {
        1.0
    };

    // 3. Modal / Halo / Pointer Gesture overlays rendered strictly on top of base & base_float,
    //    crisp and bloom-free.
    let has_pointer_overlay = pointer.is_some_and(PointerController::has_visual_overlay);
    if view.provenance.is_some()
        || view.radial.is_some()
        || view.sheet.is_some()
        || view.confirm.is_some()
        || has_pointer_overlay
    {
        dl.begin_overlay();
        if let Some(prov) = &view.provenance {
            let anchor = starfield_xform
                .screen_rect_for(cadence_app::view::prelude::ClusterEndpoint::Node(
                    prov.node_id,
                ))
                .map(|r| [r.center()[0], r.y])
                .unwrap_or_else(|| body_rect.center());
            canvas::overlays::draw_inline_provenance_card(
                dl,
                body_rect,
                anchor,
                prov,
                &ui,
                &frame_theme,
            );
        }
        if let Some(halo) = &view.radial {
            let moon_corner = if matches!(halo.anchor, cadence_app::view::RadialAnchor::Drawer) {
                match view.lens.as_ref().and_then(|l| l.active_radial_target) {
                    Some(cadence_app::view::prelude::LensHandle::CornerMoon(c)) => Some(c),
                    Some(_) => None,
                    None => view.moons.focused,
                }
            } else {
                None
            };

            if let Some(corner) = moon_corner {
                let moon_card = match corner {
                    cadence_app::view::prelude::MoonCorner::TopRight => &view.moons.top_right,
                    cadence_app::view::prelude::MoonCorner::BottomLeft => &view.moons.bottom_left,
                    cadence_app::view::prelude::MoonCorner::BottomRight => &view.moons.bottom_right,
                };
                let sel_item_idx = moon_card
                    .items
                    .iter()
                    .position(|it| it.selected)
                    .unwrap_or(0);
                let quadrant = corner.index() as u8;
                let screen_anchor = dl
                    .hits
                    .find_region(hit::HitTarget::CornerMoon {
                        quadrant,
                        index: sel_item_idx,
                    })
                    .or_else(|| {
                        dl.hits
                            .find_region(hit::HitTarget::CornerMoon { quadrant, index: 0 })
                    })
                    .map(|r| r.shape.anchor_point())
                    .unwrap_or_else(|| {
                        canvas::corner_moons::corner_moon_rect(body_rect, corner, lens_active, &ui)
                            .center()
                    });
                let moon_inset = (MOON_RADIAL_SAFE_INSET_BASE_PX * ui.ui_scale).round();
                draw_radial_halo_with_tether(
                    dl,
                    halo,
                    screen_anchor,
                    body_rect.inset(moon_inset, moon_inset),
                    true,
                    bloom,
                    &ui,
                    &frame_theme,
                );
            } else {
                let screen_anchor = match halo.anchor {
                    cadence_app::view::RadialAnchor::Cluster(_) => pointer
                        .and_then(PointerController::radial_screen_override)
                        .unwrap_or(starfield_xform.focus_screen_center),
                    cadence_app::view::RadialAnchor::Drawer => {
                        lens_anchor.unwrap_or_else(|| body_rect.center())
                    }
                };
                if lens_active && matches!(halo.anchor, cadence_app::view::RadialAnchor::Drawer) {
                    let safe_inset = (LENS_RADIAL_SAFE_INSET_BASE_PX * ui.ui_scale).round();
                    let safe_stage = canvas::lenses::lens_stage_rect(
                        body_rect,
                        view.arrangement_ribbon.visible,
                        &ui,
                    )
                    .split_top(lens_header_height(&ui))
                    .1
                    .inset(safe_inset, safe_inset);
                    draw_radial_halo_with_tether(
                        dl,
                        halo,
                        screen_anchor,
                        safe_stage,
                        true,
                        bloom,
                        &ui,
                        &frame_theme,
                    );
                } else {
                    let tr = canvas::corner_moons::corner_moon_rect(
                        body_rect,
                        cadence_app::view::prelude::MoonCorner::TopRight,
                        false,
                        &ui,
                    );
                    let bl = canvas::corner_moons::corner_moon_rect(
                        body_rect,
                        cadence_app::view::prelude::MoonCorner::BottomLeft,
                        false,
                        &ui,
                    );
                    let br = canvas::corner_moons::corner_moon_rect(
                        body_rect,
                        cadence_app::view::prelude::MoonCorner::BottomRight,
                        false,
                        &ui,
                    );
                    let safe_left = bl.right() + 10.0;
                    let safe_right = tr.x.min(br.x) - 10.0;
                    let map_safe = if safe_right - safe_left >= 280.0 {
                        display::Rect::new(
                            safe_left,
                            body_rect.y + 8.0,
                            safe_right - safe_left,
                            (body_rect.h - 16.0).max(80.0),
                        )
                    } else {
                        workspace_area
                    };
                    draw_radial_halo_with_tether(
                        dl,
                        halo,
                        screen_anchor,
                        map_safe,
                        false,
                        bloom,
                        &ui,
                        &frame_theme,
                    );
                }
            }
        }
        if let Some(sheet) = &view.sheet {
            draw_sheet_modal(dl, viewport, sheet, &ui, &frame_theme);
        }
        if let Some(confirm) = &view.confirm {
            draw_confirm_modal(dl, viewport, confirm, &ui, &frame_theme);
        }
        if let Some(ptr) = pointer {
            ptr.draw_overlays(dl, viewport, &ui, &frame_theme);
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

/// Offscreen PNG capture and live `HitMap` pointer dispatch capability supplied to
/// [`HostBridge::poll_host`] while the GPU window is live.
pub trait FrameCapture {
    fn capture_png(
        &mut self,
        view: &WorkspaceView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame>;

    /// Dispatch a synthetic pointer gesture (`--ctl pointer` / `cadence_pointer`) against
    /// the live window's logical viewport and persistent [`PointerController`].
    fn dispatch_pointer(
        &mut self,
        _app: &mut App,
        _telemetry: &AudioTelemetry,
        _gesture: SyntheticPointerGesture,
    ) -> Option<PointerDispatchResult> {
        None
    }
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
    let initial_normal_size = app.config().window_dimensions();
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
        anim: RadialBloomAnim::default(),
        repeat_coalescer: RepeatCoalescer::default(),
        pointer: PointerController::default(),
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

impl WindowGpu {
    fn capture_png_with_pointer(
        &mut self,
        view: &WorkspaceView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
        pointer: Option<&PointerController>,
    ) -> Result<CapturedFrame> {
        let surface_w = self.surface_config.width.max(MIN_GPU_TARGET_DIM_PX);
        let surface_h = self.surface_config.height.max(MIN_GPU_TARGET_DIM_PX);
        let has_override = width_override.is_some() || height_override.is_some();
        let (phys_w, phys_h, scale) = if has_override {
            let (lw, lh) = self.logical_size();
            let w =
                width_override.unwrap_or_else(|| (lw.round() as u32).max(MIN_GPU_TARGET_DIM_PX));
            let h =
                height_override.unwrap_or_else(|| (lh.round() as u32).max(MIN_GPU_TARGET_DIM_PX));
            (
                w.max(MIN_GPU_TARGET_DIM_PX),
                h.max(MIN_GPU_TARGET_DIM_PX),
                1.0_f32,
            )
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
        populate_display_list_with_pointer(
            &mut self.display_list,
            view,
            logical_w,
            logical_h,
            scale,
            &active_theme,
            None,
            pointer,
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

impl FrameCapture for WindowGpu {
    fn capture_png(
        &mut self,
        view: &WorkspaceView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame> {
        self.capture_png_with_pointer(view, out_path, width_override, height_override, None)
    }
}

struct LiveFrameSurface<'a> {
    gpu: Option<&'a mut WindowGpu>,
    pointer: &'a mut PointerController,
}

impl FrameCapture for LiveFrameSurface<'_> {
    fn capture_png(
        &mut self,
        view: &WorkspaceView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame> {
        let gpu = self
            .gpu
            .as_deref_mut()
            .ok_or_else(|| anyhow::anyhow!("Live GPU window is not initialized yet"))?;
        gpu.capture_png_with_pointer(
            view,
            out_path,
            width_override,
            height_override,
            Some(&*self.pointer),
        )
    }

    fn dispatch_pointer(
        &mut self,
        app: &mut App,
        telemetry: &AudioTelemetry,
        gesture: SyntheticPointerGesture,
    ) -> Option<PointerDispatchResult> {
        if let Some(gpu) = self.gpu.as_deref_mut() {
            let scale = (gpu.window.scale_factor() as f32).max(1.0);
            let (lw, lh) = gpu.logical_size();
            Some(self.pointer.dispatch_gesture(
                gesture,
                app,
                telemetry,
                &mut gpu.display_list,
                lw.max(MIN_GPU_TARGET_DIM_PX as f32),
                lh.max(MIN_GPU_TARGET_DIM_PX as f32),
                scale,
            ))
        } else {
            let (w, h) = app.config().window_dimensions();
            let mut scratch = DisplayList::new(w as f32, h as f32, 1.0);
            Some(self.pointer.dispatch_gesture(
                gesture,
                app,
                telemetry,
                &mut scratch,
                w as f32,
                h as f32,
                1.0,
            ))
        }
    }
}

const ACTIVE_FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Per-frame `KeyEventKind::Repeat` coalescer with gentle `1× -> 2× -> 4×` hold
/// acceleration on sustained vertical sculpt/scroll (`j`/`k`/`Up`/`Down`) repeats.
///
/// Prevents rapid OS repeat bursts from starving VSync redraws while keeping `Press`
/// and `Release` strictly immediate (preserving undo coalescing breaks and polyphonic Jam gates).
#[derive(Clone, Debug, Default)]
struct RepeatCoalescer {
    pending: Option<(KeyEvent, u32)>,
    held_key: Option<(KeyCode, KeyModifiers)>,
    hold_streak: u32,
}

impl RepeatCoalescer {
    #[inline]
    fn is_acceleratable_key(code: KeyCode) -> bool {
        matches!(
            code,
            KeyCode::Char('j' | 'k' | 'J' | 'K') | KeyCode::Up | KeyCode::Down
        )
    }

    #[inline]
    fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Record a `KeyEventKind::Repeat` for per-frame coalescing; returns any previously
    /// queued repeat for a different key that must be flushed immediately.
    fn queue_repeat(&mut self, key: KeyEvent) -> Option<(KeyEvent, u32)> {
        let sig = (key.code, key.modifiers);
        if let Some((prev_key, count)) = &mut self.pending {
            if (prev_key.code, prev_key.modifiers) == sig {
                *count = count.saturating_add(1);
                return None;
            }
            let flushed = self.flush();
            self.pending = Some((key, 1));
            return flushed;
        }
        self.pending = Some((key, 1));
        None
    }

    /// Reset hold acceleration on a fresh `Press` and return any pending repeat to flush first.
    fn on_press(&mut self, key: KeyEvent) -> Option<(KeyEvent, u32)> {
        let flushed = self.flush();
        self.held_key = Some((key.code, key.modifiers));
        self.hold_streak = 0;
        flushed
    }

    /// Clear any matching queued repeat and hold streak on `Release`.
    fn on_release(&mut self, key: KeyEvent) {
        let sig = (key.code, key.modifiers);
        if self
            .pending
            .as_ref()
            .is_some_and(|(k, _)| (k.code, k.modifiers) == sig)
        {
            self.pending = None;
        }
        if self.held_key == Some(sig) {
            self.held_key = None;
            self.hold_streak = 0;
        }
    }

    /// Drain the coalesced repeat burst for the current frame, returning `(key, dispatch_steps)`
    /// with gentle `1× -> 2× -> 4×` acceleration on sustained `j`/`k`/`Up`/`Down` holds.
    fn flush(&mut self) -> Option<(KeyEvent, u32)> {
        let (key, queued) = self.pending.take()?;
        let sig = (key.code, key.modifiers);
        if self.held_key == Some(sig) {
            self.hold_streak = self.hold_streak.saturating_add(1);
        } else {
            self.held_key = Some(sig);
            self.hold_streak = 1;
        }
        let accel = if Self::is_acceleratable_key(key.code) {
            if self.hold_streak >= REPEAT_ACCEL_HIGH_STREAK {
                REPEAT_ACCEL_HIGH_MULT
            } else if self.hold_streak >= REPEAT_ACCEL_MID_STREAK {
                REPEAT_ACCEL_MID_MULT
            } else {
                1
            }
        } else {
            1
        };
        let steps =
            (queued.min(REPEAT_MAX_QUEUED).saturating_mul(accel)).clamp(1, REPEAT_MAX_STEPS);
        Some((key, steps))
    }
}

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
    anim: RadialBloomAnim,
    repeat_coalescer: RepeatCoalescer,
    pointer: PointerController,
    error: Option<anyhow::Error>,
}

fn map_winit_mouse_button(button: MouseButton) -> Option<PointerButtonKind> {
    match button {
        MouseButton::Left => Some(PointerButtonKind::Left),
        MouseButton::Right => Some(PointerButtonKind::Right),
        MouseButton::Middle => Some(PointerButtonKind::Middle),
        MouseButton::Back => Some(PointerButtonKind::Back),
        MouseButton::Forward => Some(PointerButtonKind::Forward),
        MouseButton::Other(_) => None,
    }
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
                self.app.set_status(format!("Audio: {err:#}"));
            }
            result.quit |= out.quit;
            self.redraw_needed = true;
            result.redraw = true;
        }
        let mut live_surface = LiveFrameSurface {
            gpu: self.gpu.as_mut(),
            pointer: &mut self.pointer,
        };
        let host_polled = self
            .host
            .poll_host(self.app, Some(&mut live_surface as &mut dyn FrameCapture));
        if host_polled.redraw {
            self.redraw_needed = true;
            result.redraw = true;
        }
        result.quit |= host_polled.quit;
        result
    }

    fn set_window_cursor_grab(&mut self, engage: bool) {
        let Some(gpu) = &self.gpu else {
            self.pointer.set_cursor_locked(false);
            return;
        };
        if engage {
            if gpu.window.set_cursor_grab(CursorGrabMode::Locked).is_ok() {
                gpu.window.set_cursor_visible(false);
                self.pointer.set_cursor_locked(true);
            } else {
                let _ = gpu.window.set_cursor_grab(CursorGrabMode::Confined);
                self.pointer.set_cursor_locked(false);
            }
        } else {
            let _ = gpu.window.set_cursor_grab(CursorGrabMode::None);
            gpu.window.set_cursor_visible(true);
            self.pointer.set_cursor_locked(false);
        }
    }

    fn prepare_pointer_frame(&mut self) -> Option<(WorkspaceView, display::Rect)> {
        self.pointer.sync_modal_state(self.app.radial().is_some());
        let telemetry = self
            .cached_telemetry
            .clone()
            .unwrap_or_else(|| self.host.telemetry());
        let view = self.app.workspace_view(&telemetry);
        let gpu = self.gpu.as_mut()?;
        if self.redraw_needed || gpu.display_list.hits.is_empty() {
            let scale = (gpu.window.scale_factor() as f32).max(1.0);
            let logical_w = (gpu.surface_config.width as f32 / scale).max(1.0);
            let logical_h = (gpu.surface_config.height as f32 / scale).max(1.0);
            let active_theme = Theme::from_id(view.theme);
            populate_display_list_with_pointer(
                &mut gpu.display_list,
                &view,
                logical_w,
                logical_h,
                scale,
                &active_theme,
                None,
                Some(&self.pointer),
            );
        }
        let viewport = gpu.display_list.viewport;
        Some((view, viewport))
    }

    fn apply_pointer_result(&mut self, res: PointerDispatchResult, event_loop: &ActiveEventLoop) {
        if let Some(engage) = res.cursor_grab_change {
            self.set_window_cursor_grab(engage);
        }
        self.pointer.sync_modal_state(self.app.radial().is_some());
        if res.mutated || !res.outcome.commands.is_empty() || res.outcome.quit {
            if let Err(err) = self.host.apply_outcome(self.app, &res.outcome) {
                self.app.set_status(format!("Audio: {err:#}"));
            }
        }
        if res.outcome.quit {
            self.request_quit(event_loop);
            return;
        }
        if res.redraw || res.mutated {
            self.redraw_needed = true;
            self.telemetry_for_redraw = false;
            if !self.is_hidden() {
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
        }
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
        if lw >= f32::from(MIN_WINDOW_WIDTH as u16) && lh >= f32::from(MIN_WINDOW_HEIGHT as u16) {
            self.last_normal_size = (
                (lw.round() as u32).clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH),
                (lh.round() as u32).clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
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
        let mut cmds = self.app.release_all_jam_notes();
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
            self.app.save_window_geometry(w, h, maximized, fullscreen);
        }
        let mut cmds = self.app.release_all_jam_notes();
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
            || t.input.peak[0] > AUDIO_ACTIVITY_EPSILON
            || t.input.peak[1] > AUDIO_ACTIVITY_EPSILON
            || t.input.peak_hold[0] > AUDIO_ACTIVITY_EPSILON
            || t.input.peak_hold[1] > AUDIO_ACTIVITY_EPSILON
            || t.input.status == AudioInputStatus::Running;
        let active_buses = t.bus_meters.values().any(|m| {
            m.output_peak[0] > AUDIO_ACTIVITY_EPSILON
                || m.output_peak[1] > AUDIO_ACTIVITY_EPSILON
                || m.input_peak[0] > AUDIO_ACTIVITY_EPSILON
                || m.input_peak[1] > AUDIO_ACTIVITY_EPSILON
        });
        t.playing
            || t.master_peak[0] > AUDIO_ACTIVITY_EPSILON
            || t.master_peak[1] > AUDIO_ACTIVITY_EPSILON
            || active_input
            || t.audition_active
            || self.app.has_live_activity()
            || !t.sampler_playheads.is_empty()
            || active_buses
    }

    fn dispatch_key_repeated(&mut self, key: KeyEvent, count: u32) -> bool {
        for _ in 0..count.max(1) {
            let out = self.app.handle_key(key);
            if let Err(err) = self.host.apply_outcome(self.app, &out) {
                self.app.set_status(format!("Audio: {err:#}"));
            }
            if out.quit {
                return true;
            }
        }
        false
    }

    fn flush_pending_repeat(&mut self) -> bool {
        if let Some((key, steps)) = self.repeat_coalescer.flush() {
            self.redraw_needed = true;
            self.telemetry_for_redraw = false;
            return self.dispatch_key_repeated(key, steps);
        }
        false
    }

    /// Compute `(should_request_redraw, wait_deadline)` for visible unoccluded `about_to_wait`,
    /// staying at 60 Hz while audio, spring animation, or coalesced repeats are active and
    /// emitting one final settling redraw when transitioning back to zero-CPU idle.
    fn decide_wait_pacing(&mut self, now: Instant, telemetry: AudioTelemetry) -> (bool, Instant) {
        let active_audio = self.is_audio_active(&telemetry);
        let active_animation = self.anim.is_active();
        let active_now = active_audio || active_animation;
        if self.redraw_needed || self.repeat_coalescer.has_pending() {
            self.was_active_audio = active_now;
            let next = now + ACTIVE_FRAME_INTERVAL;
            self.next_frame_at = Some(next);
            self.cached_telemetry = Some(telemetry);
            self.telemetry_for_redraw = true;
            (true, next)
        } else if active_now {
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
            (false, now + VISIBLE_IDLE_POLL_INTERVAL)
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
        let (init_w, init_h) = self.app.config().window_dimensions();
        self.last_normal_size = (init_w, init_h);
        let mut attrs = icon::apply_window_icon(
            WindowAttributes::default()
                .with_title(self.options.title.clone())
                .with_inner_size(LogicalSize::new(f64::from(init_w), f64::from(init_h)))
                .with_min_inner_size(LogicalSize::new(
                    f64::from(MIN_WINDOW_WIDTH),
                    f64::from(MIN_WINDOW_HEIGHT),
                )),
        );
        if self.app.config().window_fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        } else if self.app.config().window_maximized {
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
                if self.pointer.cancel_active_gesture(self.app) {
                    self.set_window_cursor_grab(false);
                }
                self.release_jam_notes();
                self.redraw_needed = true;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.poll_background().quit {
                    self.request_quit(event_loop);
                    return;
                }
                let Some((view, viewport)) = self.prepare_pointer_frame() else {
                    return;
                };
                let Some(gpu) = &self.gpu else {
                    return;
                };
                let scale = gpu.window.scale_factor().max(1.0);
                let pos = [(position.x / scale) as f32, (position.y / scale) as f32];
                let mods = PointerMods::from_winit(self.modifiers);
                let res = self.pointer.on_cursor_moved(
                    pos,
                    mods,
                    self.app,
                    &view,
                    &gpu.display_list.hits,
                    viewport,
                );
                self.apply_pointer_result(res, event_loop);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(btn) = map_winit_mouse_button(button) else {
                    return;
                };
                if self.poll_background().quit {
                    self.request_quit(event_loop);
                    return;
                }
                let Some((view, viewport)) = self.prepare_pointer_frame() else {
                    return;
                };
                let Some(gpu) = &self.gpu else {
                    return;
                };
                let pressed = state == ElementState::Pressed;
                let mods = PointerMods::from_winit(self.modifiers);
                let res = self.pointer.on_mouse_button(
                    btn,
                    pressed,
                    Instant::now(),
                    None,
                    mods,
                    self.app,
                    &view,
                    &gpu.display_list.hits,
                    viewport,
                );
                self.apply_pointer_result(res, event_loop);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.poll_background().quit {
                    self.request_quit(event_loop);
                    return;
                }
                let Some((view, viewport)) = self.prepare_pointer_frame() else {
                    return;
                };
                let Some(gpu) = &self.gpu else {
                    return;
                };
                let scale = (gpu.window.scale_factor() as f32).max(1.0);
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(lx, ly) => (lx, ly),
                    MouseScrollDelta::PixelDelta(px) => (
                        (px.x as f32) / (scale * pointer::WHEEL_PIXEL_PER_LINE),
                        (px.y as f32) / (scale * pointer::WHEEL_PIXEL_PER_LINE),
                    ),
                };
                let mods = PointerMods::from_winit(self.modifiers);
                let res = self.pointer.on_mouse_wheel(
                    dx,
                    dy,
                    mods,
                    self.app,
                    &view,
                    &gpu.display_list.hits,
                    viewport,
                );
                self.apply_pointer_result(res, event_loop);
            }
            WindowEvent::PinchGesture { delta, .. } => {
                if self.poll_background().quit {
                    self.request_quit(event_loop);
                    return;
                }
                let Some((view, viewport)) = self.prepare_pointer_frame() else {
                    return;
                };
                let Some(gpu) = &self.gpu else {
                    return;
                };
                let res = self.pointer.on_pinch_gesture(
                    delta,
                    self.app,
                    &view,
                    &gpu.display_list.hits,
                    viewport,
                );
                self.apply_pointer_result(res, event_loop);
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
                let mut should_quit = false;
                match key.kind {
                    KeyEventKind::Repeat => {
                        if let Some((prev_key, steps)) = self.repeat_coalescer.queue_repeat(key) {
                            should_quit |= self.dispatch_key_repeated(prev_key, steps);
                        }
                    }
                    KeyEventKind::Press => {
                        if let Some((prev_key, steps)) = self.repeat_coalescer.on_press(key) {
                            should_quit |= self.dispatch_key_repeated(prev_key, steps);
                        }
                        if !should_quit {
                            should_quit |= self.dispatch_key_repeated(key, 1);
                        }
                    }
                    KeyEventKind::Release => {
                        self.repeat_coalescer.on_release(key);
                        should_quit |= self.dispatch_key_repeated(key, 1);
                    }
                }
                if should_quit {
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
                if self.flush_pending_repeat() {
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
                self.pointer.sync_modal_state(view.radial.is_some());
                if let Some(gpu) = &mut self.gpu {
                    let scale = (gpu.window.scale_factor() as f32).max(1.0);
                    let logical_w = gpu.surface_config.width as f32 / scale;
                    let logical_h = gpu.surface_config.height as f32 / scale;
                    let active_theme = Theme::from_id(view.theme);
                    populate_display_list_with_pointer(
                        &mut gpu.display_list,
                        &view,
                        logical_w,
                        logical_h,
                        scale,
                        &active_theme,
                        Some(&mut self.anim),
                        Some(&self.pointer),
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
                                self.app.set_status(format!("GPU: {err:#}"));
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
                            self.app.set_status("GPU surface validation error");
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

    fn device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta } = event {
            if !self.pointer.is_cursor_locked() {
                return;
            }
            let Some((view, viewport)) = self.prepare_pointer_frame() else {
                return;
            };
            let Some(gpu) = &self.gpu else {
                return;
            };
            let mods = PointerMods::from_winit(self.modifiers);
            let res = self.pointer.on_locked_motion(
                delta,
                mods,
                self.app,
                &view,
                &gpu.display_list.hits,
                viewport,
            );
            self.apply_pointer_result(res, event_loop);
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if self.pointer.cancel_active_gesture(self.app) {
            self.set_window_cursor_grab(false);
        }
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
                HIDDEN_IDLE_POLL_INTERVAL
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
                HIDDEN_IDLE_POLL_INTERVAL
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
        let mut app = App::with_host_io(host_io);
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
            anim: RadialBloomAnim::default(),
            repeat_coalescer: RepeatCoalescer::default(),
            pointer: PointerController::default(),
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

        let host_io = Arc::new(MemoryHostIo::default());
        let mut app = App::with_host_io(host_io);
        // Attach a playable VCO to the default Master bus strictly via `cadence_app` key routing.
        let master_id = app.project().graph.master_bus_id().unwrap();
        app.commit_center(master_id);
        let attach_out = app.handle_key_sequence(
            &KeySequence::from_steps([
                KeyStep::stroke("a"),
                KeyStep::stroke("h"),
                KeyStep::stroke("v"),
            ])
            .unwrap(),
        );
        let vco_id = attach_out.created_node.expect("VCO attached");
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
            anim: RadialBloomAnim::default(),
            repeat_coalescer: RepeatCoalescer::default(),
            pointer: PointerController::default(),
            error: None,
        };

        let silent = AudioTelemetry::default();
        assert!(!runner.is_audio_active(&silent));

        // 1. Pre-RT-mailbox `audition_node` keeps pacing active.
        runner.app.set_audition_node_from_host(Some(vco_id));
        assert!(runner.is_audio_active(&silent));
        runner.app.set_audition_node_from_host(None);

        // 2. Sustained Jam notes keep pacing active even before RT peak telemetry arrives.
        runner.app.handle_key_sequence(
            &KeySequence::from_steps([
                KeyStep::stroke(";"),
                KeyStep::event("z", KeyEventKind::Press),
            ])
            .unwrap(),
        );
        assert!(runner.app.has_live_activity());
        assert!(runner.is_audio_active(&silent));
        runner.app.release_all_jam_notes();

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

    #[test]
    fn repeat_coalescer_batches_bursts_and_accelerates_sustained_jk_holds() {
        let mut rc = RepeatCoalescer::default();
        let press_k =
            KeyEvent::new_with_kind(KeyCode::Char('k'), KeyModifiers::NONE, KeyEventKind::Press);
        let rep_k =
            KeyEvent::new_with_kind(KeyCode::Char('k'), KeyModifiers::NONE, KeyEventKind::Repeat);
        let rel_k = KeyEvent::new_with_kind(
            KeyCode::Char('k'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );

        assert!(rc.on_press(press_k).is_none());

        // Single repeats on frames 1..5 yield 1x stepping.
        for _ in 0..5 {
            assert!(rc.queue_repeat(rep_k).is_none());
            let (_, steps) = rc.flush().expect("flushed repeat");
            assert_eq!(steps, 1);
        }
        // Frames 6..13 ramp to 2x hold acceleration.
        for _ in 0..8 {
            assert!(rc.queue_repeat(rep_k).is_none());
            let (_, steps) = rc.flush().expect("flushed repeat");
            assert_eq!(steps, 2);
        }
        // Frame 14+ ramps cleanly to 4x (and coalescing 5 queued repeats in one frame stays capped at 4).
        for _ in 0..5 {
            assert!(rc.queue_repeat(rep_k).is_none());
        }
        let (_, steps) = rc.flush().expect("flushed coalesced burst");
        assert_eq!(steps, 4);

        // Release resets acceleration cleanly back to 1x on the next press/repeat.
        rc.on_release(rel_k);
        assert!(rc.on_press(press_k).is_none());
        assert!(rc.queue_repeat(rep_k).is_none());
        let (_, steps_after_reset) = rc.flush().expect("flushed after reset");
        assert_eq!(steps_after_reset, 1);
    }
}
