//! GPU-accelerated frontend for Cadence (`winit` + `wgpu` + `Slug`).
//!
//! Zero desktop widget toolkits: Cadence owns the entire GPU frame with semantic `&Theme`
//! tokens, custom WGSL SDF/scope/bloom/Slug pipelines, co-emitted pointer hit-testing, and
//! textureless HiDPI vector typography (`Intel One Mono` & `JetBrains Mono`).
pub(crate) mod chrome;
pub mod decks;
pub mod display;
pub mod font;
pub(crate) mod gpu;
pub mod headless;
pub mod hit;
pub(crate) mod icon;
pub(crate) mod keys;
pub mod layout;
pub mod metrics;
pub(crate) mod overlays;
pub mod pointer;
pub mod theme;
pub mod widgets;

use anyhow::{Context, Result};
use cadence_app::view::{
    AudioInputStatus, AudioSnapshot, MidiInputEvent, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH,
    MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
};
use cadence_app::{App, Outcome};
use decks::{populate_display_list, populate_display_list_animated};
use display::{DisplayList, Rect};
use gpu::GpuRenderer;
use pointer::{
    PointerButtonKind, PointerController, PointerCursorKind, PointerEvent, PointerMods,
    WHEEL_PIXEL_PER_LINE,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::Theme;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{
    ElementState, KeyEvent as WinitKeyEvent, MouseScrollDelta, TouchPhase, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode as PhysicalCode, ModifiersState, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowAttributes, WindowId};

/// Result returned by [`HostBridge::poll_host`] on each event-loop wakeup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostPollResult {
    /// Set when host background work (e.g. a `--ctl` control request) mutated state and needs redraw.
    pub redraw: bool,
    /// Set when a host action requested clean GUI shutdown (e.g. `Action::Quit`).
    pub quit: bool,
}

/// Dimensions and scale factor of a PNG captured by [`FrameCapture::capture_png`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// Offscreen PNG capture and live pointer dispatch capability supplied to [`HostBridge::poll_host`]
/// while the GPU window is live.
pub trait FrameCapture {
    fn capture_png(
        &mut self,
        frame: &cadence_app::view::FrameView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame>;

    /// Current logical viewport `(width, height, scale_factor)` of the live GUI window.
    fn viewport_info(&self) -> (f32, f32, f32) {
        (1440.0, 900.0, 1.0)
    }

    /// Execute a synthetic pointer gesture against the live window's hit map and pointer state machine.
    fn apply_pointer_gesture(
        &mut self,
        _app: &mut App,
        _frame: &cadence_app::view::FrameView,
        _gesture: pointer::SyntheticPointerGesture,
    ) -> Option<pointer::PointerResult> {
        None
    }
}

/// Host runtime bridge supplied by the `cadence` binary to the GUI event loop.
pub trait HostBridge {
    fn snapshot(&self) -> AudioSnapshot;
    /// Returns true if this action or a native dialog it opened accepted a quit.
    fn apply_outcome(&mut self, app: &mut App, outcome: &Outcome) -> Result<bool>;
    fn poll_midi(&mut self) -> Vec<MidiInputEvent>;
    fn audio_status(&self) -> &str;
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

/// Dispatch in arrival order. A gap can release a key that the very next
/// event plays again, so combining note lists across the batch is unsafe.
pub fn dispatch_midi_events(
    app: &mut App,
    events: impl IntoIterator<Item = MidiInputEvent>,
    mut apply: impl FnMut(&mut App, &Outcome) -> Result<bool>,
) -> HostPollResult {
    let mut result = HostPollResult::default();
    for event in events {
        match app.handle_midi(event) {
            Ok(out) => match apply(app, &out) {
                Ok(true) => {
                    return HostPollResult {
                        redraw: true,
                        quit: true,
                    }
                }
                Ok(false) => {}
                Err(err) => app.set_status(format!("Audio: {err:#}")),
            },
            Err(err) => app.set_status(format!("{err:#}")),
        }
        result.redraw = true;
    }
    result
}

fn drain_midi(app: &mut App, host: &mut dyn HostBridge) -> HostPollResult {
    dispatch_midi_events(app, host.poll_midi(), |app, out| {
        host.apply_outcome(app, out)
    })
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
enum GuiWake {
    Host,
    #[cfg(target_os = "macos")]
    ThreeFingerTap,
}

#[cfg(target_os = "macos")]
struct MacTouchMonitor(objc2::rc::Retained<objc2::runtime::AnyObject>);

#[cfg(target_os = "macos")]
impl Drop for MacTouchMonitor {
    fn drop(&mut self) {
        unsafe {
            objc2_app_kit::NSEvent::removeMonitor(&self.0);
        }
    }
}

#[cfg(target_os = "macos")]
fn enable_macos_indirect_touches(window: &Window) {
    use objc2_app_kit::{NSTouchTypeMask, NSView};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
        let view_ptr = appkit.ns_view.as_ptr().cast::<NSView>();
        // SAFETY: `winit` guarantees `ns_view` is a valid non-null `NSView` on the main AppKit thread.
        unsafe {
            (&*view_ptr).setAllowedTouchTypes(NSTouchTypeMask::Indirect);
        }
    }
}

#[cfg(target_os = "macos")]
fn install_macos_three_finger_tap_monitor(
    proxy: winit::event_loop::EventLoopProxy<GuiWake>,
) -> Option<MacTouchMonitor> {
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSTouchPhase, NSTouchType};
    use std::cell::RefCell;
    use std::ptr::NonNull;

    let tracker = RefCell::new(pointer::ThreeFingerTapTracker::new());
    let mask = NSEventMask::Gesture | NSEventMask::BeginGesture | NSEventMask::EndGesture;
    let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit invokes local event monitors synchronously on the main thread with a valid `NSEvent`.
        unsafe {
            let ev = event_ptr.as_ref();
            let touches = ev.touchesMatchingPhase_inView(NSTouchPhase::Any, None);
            let mut active = [(0usize, [0.0_f32; 2]); 6];
            let mut active_len = 0usize;
            let mut any_cancelled = false;
            let mut saw_indirect = false;

            for touch in &touches {
                if touch.r#type() != NSTouchType::Indirect {
                    continue;
                }
                saw_indirect = true;
                let phase = touch.phase();
                if phase.intersects(NSTouchPhase::Cancelled) {
                    any_cancelled = true;
                } else if phase.intersects(NSTouchPhase::Touching) && !touch.isResting() {
                    let id_obj = touch.identity();
                    let id_key = objc2::rc::Retained::as_ptr(&id_obj) as usize;
                    let np = touch.normalizedPosition();
                    if active_len < active.len() {
                        active[active_len] = (id_key, [np.x as f32, np.y as f32]);
                    }
                    active_len += 1;
                }
            }

            if saw_indirect {
                let slice = &active[..active_len.min(active.len())];
                if tracker.borrow_mut().update(
                    Instant::now(),
                    slice,
                    any_cancelled || active_len > active.len(),
                ) {
                    let _ = proxy.send_event(GuiWake::ThreeFingerTap);
                }
            }
        }
        event_ptr.as_ptr()
    });
    // SAFETY: `mask` and `block` (`RcBlock`, heap-allocated) satisfy `addLocalMonitorForEventsMatchingMask:handler:`.
    let retained = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) }?;
    Some(MacTouchMonitor(retained))
}

/// Launch the interactive keyboard-driven `wgpu` GUI frontend.
pub fn run_gui(app: &mut App, host: &mut dyn HostBridge, options: &GuiOptions) -> Result<()> {
    let mut builder = EventLoop::<GuiWake>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        // Disable winit's default AppKit menu whose Cmd+Q item calls `terminate:` directly
        // without routing through `CloseRequested` or dirty-save confirmation.
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_default_menu(false);
    }
    let event_loop = builder.build().context("Creating winit event loop")?;
    let proxy = event_loop.create_proxy();
    #[cfg(target_os = "macos")]
    let _mac_touch_monitor = install_macos_three_finger_tap_monitor(event_loop.create_proxy());
    host.set_wake_callback(Arc::new(move || {
        let _ = proxy.send_event(GuiWake::Host);
    }));
    let initial_normal_size = app.config().window_dimensions();
    let mut runner = GuiApp {
        app,
        host,
        options,
        modifiers: ModifiersState::empty(),
        pointer: PointerController::new(),
        last_frame: None,
        last_cursor: PointerCursorKind::Default,
        gpu: None,
        last_normal_size: initial_normal_size,
        shutdown_done: false,
        redraw_needed: true,
        occluded: false,
        surface_occluded: false,
        next_surface_probe: None,
        next_frame_at: None,
        cached_snapshot: None,
        snapshot_phase: SnapshotCachePhase::Idle,
        was_active_audio: false,
        suppressed_pie_key: None,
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
    radial_bloom: widgets::RadialBloomAnim,
    bloom_animating: bool,
    hits_valid: bool,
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
            radial_bloom: widgets::RadialBloomAnim::default(),
            bloom_animating: false,
            hits_valid: false,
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
        self.hits_valid = false;
    }

    fn viewport_info(&self) -> (f32, f32, f32) {
        let scale = (self.window.scale_factor() as f32).max(1.0);
        (
            self.surface_config.width as f32 / scale,
            self.surface_config.height as f32 / scale,
            scale,
        )
    }

    fn logical_size(&self) -> (f32, f32) {
        let (lw, lh, _) = self.viewport_info();
        (lw, lh)
    }

    fn populate_live_display_list(
        &mut self,
        frame: &cadence_app::view::FrameView,
        pointer: Option<(&mut PointerController, &mut App)>,
    ) -> (Theme, bool) {
        let (logical_w, logical_h, scale) = self.viewport_info();
        let (bloom_t, animating) = self
            .radial_bloom
            .sync(frame.overlay.as_ref(), Instant::now());
        self.bloom_animating = animating;
        let scaled_theme = populate_live_scene(
            &mut self.display_list,
            frame,
            logical_w,
            logical_h,
            scale,
            bloom_t,
            pointer,
        );
        self.hits_valid = true;
        scaled_theme
    }

    fn render_with_pointer(
        &mut self,
        frame: &cadence_app::view::FrameView,
        pointer: Option<(&mut PointerController, &mut App)>,
    ) -> SurfacePresentResult {
        let (active_theme, hover_changed) = self.populate_live_display_list(frame, pointer);
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(surface_tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(surface_tex) => {
                let view = surface_tex
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let render_err = self
                    .renderer
                    .render(
                        &self.device,
                        &self.queue,
                        &view,
                        &self.display_list,
                        &active_theme,
                    )
                    .err();
                self.queue.present(surface_tex);
                match render_err {
                    Some(err) => SurfacePresentResult::RenderError(err),
                    None => SurfacePresentResult::Presented { hover_changed },
                }
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                let size = self.window.inner_size();
                self.resize(size.width, size.height);
                SurfacePresentResult::Reconfigured
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                SurfacePresentResult::Occluded
            }
            wgpu::CurrentSurfaceTexture::Validation => SurfacePresentResult::ValidationError,
        }
    }

    fn capture_png_with_pointer(
        &mut self,
        frame: &cadence_app::view::FrameView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
        pointer: Option<&mut PointerController>,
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

        let base_theme = Theme::from_id(frame.chrome.theme);
        let render_result = if has_override {
            // Keep offscreen override captures isolated so the live window's HitMap is untouched.
            let mut offscreen_dl = DisplayList::new(logical_w, logical_h, scale);
            let scaled_theme = populate_display_list(
                &mut offscreen_dl,
                frame,
                logical_w,
                logical_h,
                scale,
                &base_theme,
            );
            self.renderer.render(
                &self.device,
                &self.queue,
                &target_view,
                &offscreen_dl,
                &scaled_theme,
            )
        } else {
            let scaled_theme = populate_display_list(
                &mut self.display_list,
                frame,
                logical_w,
                logical_h,
                scale,
                &base_theme,
            );
            self.hits_valid = true;
            if let Some(ptr) = pointer {
                ptr.sync_hover(self.display_list.hits());
                ptr.draw_pointer_overlays(&mut self.display_list, &scaled_theme);
            }
            self.renderer.render(
                &self.device,
                &self.queue,
                &target_view,
                &self.display_list,
                &scaled_theme,
            )
        };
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

enum SurfacePresentResult {
    Presented { hover_changed: bool },
    Reconfigured,
    Occluded,
    ValidationError,
    RenderError(anyhow::Error),
}

fn populate_live_scene(
    dl: &mut DisplayList,
    frame: &cadence_app::view::FrameView,
    logical_w: f32,
    logical_h: f32,
    scale: f32,
    bloom_t: f32,
    pointer: Option<(&mut PointerController, &mut App)>,
) -> (Theme, bool) {
    let base_theme = Theme::from_id(frame.chrome.theme);
    let scaled_theme = populate_display_list_animated(
        dl,
        frame,
        logical_w,
        logical_h,
        scale,
        bloom_t,
        &base_theme,
    );
    let hover_changed = pointer.is_some_and(|(ptr, app)| {
        let changed = ptr.sync_hover_with_app(app, frame, dl.hits());
        ptr.draw_pointer_overlays(dl, &scaled_theme);
        changed
    });
    (scaled_theme, hover_changed)
}

impl FrameCapture for WindowGpu {
    fn capture_png(
        &mut self,
        frame: &cadence_app::view::FrameView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame> {
        self.capture_png_with_pointer(frame, out_path, width_override, height_override, None)
    }

    fn viewport_info(&self) -> (f32, f32, f32) {
        WindowGpu::viewport_info(self)
    }
}

struct LiveFrameCapture<'a> {
    gpu: &'a mut WindowGpu,
    pointer: &'a mut PointerController,
    last_cursor: &'a mut PointerCursorKind,
}

impl FrameCapture for LiveFrameCapture<'_> {
    fn capture_png(
        &mut self,
        frame: &cadence_app::view::FrameView,
        out_path: &std::path::Path,
        width_override: Option<u32>,
        height_override: Option<u32>,
    ) -> Result<CapturedFrame> {
        self.gpu.capture_png_with_pointer(
            frame,
            out_path,
            width_override,
            height_override,
            Some(&mut *self.pointer),
        )
    }

    fn viewport_info(&self) -> (f32, f32, f32) {
        self.gpu.viewport_info()
    }

    fn apply_pointer_gesture(
        &mut self,
        app: &mut App,
        frame: &cadence_app::view::FrameView,
        gesture: pointer::SyntheticPointerGesture,
    ) -> Option<pointer::PointerResult> {
        let _ = self.gpu.populate_live_display_list(frame, None);
        let res =
            self.pointer
                .apply_synthetic_gesture(gesture, app, frame, self.gpu.display_list.hits());
        if res.cursor != *self.last_cursor {
            *self.last_cursor = res.cursor;
            self.gpu
                .window
                .set_cursor(res.cursor.to_winit_cursor_icon());
        }
        if res.outcome.changed || res.redraw {
            self.gpu.hits_valid = false;
        }
        Some(res)
    }
}

const ACTIVE_FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Ownership phase of [`GuiApp::cached_snapshot`] across `RedrawRequested` and `about_to_wait`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SnapshotCachePhase {
    #[default]
    Idle,
    /// `about_to_wait` just captured `cached_snapshot` right before `request_redraw`.
    ReadyForRedraw,
    /// `RedrawRequested` just captured `cached_snapshot` right before `about_to_wait`.
    FreshFromRedraw,
}

struct GuiApp<'a> {
    app: &'a mut App,
    host: &'a mut dyn HostBridge,
    options: &'a GuiOptions,
    modifiers: ModifiersState,
    pointer: PointerController,
    last_frame: Option<cadence_app::view::FrameView>,
    last_cursor: PointerCursorKind,
    gpu: Option<WindowGpu>,
    /// Last non-maximized, non-fullscreen logical window size `(width, height)`.
    last_normal_size: (u32, u32),
    shutdown_done: bool,
    redraw_needed: bool,
    occluded: bool,
    surface_occluded: bool,
    next_surface_probe: Option<Instant>,
    /// Next ~60 Hz display-paced frame deadline during active audio playback/metering.
    next_frame_at: Option<Instant>,
    /// Latest cached [`AudioSnapshot`] shared across `RedrawRequested` and `about_to_wait`
    /// so a frame queries `host.snapshot()` again only when the host has changed since.
    cached_snapshot: Option<AudioSnapshot>,
    snapshot_phase: SnapshotCachePhase,
    /// Tracks previous `about_to_wait` active-audio state so every `true -> false` falling edge
    /// triggers one guaranteed settled redraw (clearing scopes, peak holds, and badges cleanly).
    was_active_audio: bool,
    /// Physical pie key (`q`/`g`/`t`/`z`/`v`) held down since `begin_key_pie` so `Repeat` and
    /// trailing `Release` events never leak into an overlay opened mid-hold (e.g. clicking `"Exact Value"`).
    suppressed_pie_key: Option<char>,
    error: Option<anyhow::Error>,
}

impl GuiApp<'_> {
    fn evaluate_audio_activity(&mut self, snap: &AudioSnapshot) -> (bool, bool) {
        let active_audio = snap.has_visual_activity()
            || self.app.has_pending_or_active_audition()
            || (snap.input.status == AudioInputStatus::Running && self.app.devices_focused())
            || self.app.recording().is_active()
            || self.app.browser_busy();
        let falling_edge = self.was_active_audio && !active_audio;
        self.was_active_audio = active_audio;
        if falling_edge {
            self.redraw_needed = true;
        }
        (active_audio, falling_edge)
    }

    fn is_hidden(&self) -> bool {
        self.occluded
            || self.gpu.as_ref().is_some_and(|gpu| {
                gpu.window.is_minimized().unwrap_or(false)
                    || gpu.window.inner_size().width == 0
                    || gpu.window.inner_size().height == 0
            })
    }

    fn poll_background(&mut self) -> HostPollResult {
        let mut result = drain_midi(self.app, self.host);
        if result.quit {
            return result;
        }
        match self.app.poll_browser_updates() {
            Ok(out) => {
                result.redraw |= out.changed || !out.transport.is_empty();
                if let Err(err) = self.host.apply_outcome(self.app, &out) {
                    self.app.set_status(format!("Audio: {err:#}"));
                }
            }
            Err(err) => self.app.set_status(format!("{err:#}")),
        }
        self.redraw_needed |= result.redraw;
        if let Some((lw, lh)) = self.gpu.as_ref().map(WindowGpu::logical_size) {
            self.update_viewport_metrics(lw, lh);
        }
        let host_polled = {
            let mut live_capture = self.gpu.as_mut().map(|gpu| LiveFrameCapture {
                gpu,
                pointer: &mut self.pointer,
                last_cursor: &mut self.last_cursor,
            });
            self.host.poll_host(
                self.app,
                live_capture.as_mut().map(|c| c as &mut dyn FrameCapture),
            )
        };
        if host_polled.redraw {
            if let Some(gpu) = &mut self.gpu {
                gpu.hits_valid = false;
                let (lw, lh) = gpu.logical_size();
                self.update_viewport_metrics(lw, lh);
            }
            self.redraw_needed = true;
            result.redraw = true;
        }
        if result.redraw {
            self.discard_cached_snapshot();
        }
        result.quit |= host_polled.quit;
        result
    }

    /// Starts a frame with what the app and the engine agree on now, or `None` to quit.
    /// Dispatching comes first, so a snapshot from before it is never observed.
    fn begin_redraw(&mut self) -> Option<AudioSnapshot> {
        if self.poll_background().quit {
            return None;
        }
        let snapshot = self.take_or_fetch_redraw_snapshot();
        self.observe_transport_and_midi(&snapshot);
        Some(snapshot)
    }

    fn observe_transport_and_midi(&mut self, snapshot: &AudioSnapshot) {
        let mut observed = self.app.observe_snapshot(snapshot);
        self.app.sync_midi_feedback(&mut observed);
        if let Err(err) = self.host.apply_outcome(self.app, &observed) {
            self.app.set_status(format!("Audio: {err:#}"));
        }
    }

    /// A snapshot captured before the app dispatched an outcome describes the
    /// transport that the outcome replaced, and predates its `pending` flag.
    /// Observing it would undo the gesture in the app until the next frame.
    fn discard_cached_snapshot(&mut self) {
        self.cached_snapshot = None;
        self.snapshot_phase = SnapshotCachePhase::Idle;
    }

    fn take_or_fetch_redraw_snapshot(&mut self) -> AudioSnapshot {
        if self.snapshot_phase == SnapshotCachePhase::ReadyForRedraw {
            self.snapshot_phase = SnapshotCachePhase::Idle;
            if let Some(snap) = self.cached_snapshot.take() {
                return snap;
            }
        }
        self.host.snapshot()
    }

    fn take_or_fetch_wait_snapshot(&mut self) -> (AudioSnapshot, bool) {
        if self.snapshot_phase == SnapshotCachePhase::FreshFromRedraw {
            self.snapshot_phase = SnapshotCachePhase::Idle;
            if let Some(snap) = self.cached_snapshot.take() {
                return (snap, false);
            }
        }
        (self.host.snapshot(), true)
    }

    fn update_viewport_metrics(&mut self, logical_width: f32, logical_height: f32) {
        // Keep keyboard PageUp/PageDown & Arrange paging aligned with actual GUI pane geometry.
        let viewport = Rect::new(0.0, 0.0, logical_width.max(1.0), logical_height.max(1.0));
        layout::apply_pane_metrics(self.app, viewport);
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

    fn dispatch_input(&mut self, event_loop: &ActiveEventLoop, out: &Outcome) -> bool {
        match self.host.apply_outcome(self.app, out) {
            Ok(true) => {
                self.shutdown();
                event_loop.exit();
                true
            }
            Ok(false) => false,
            Err(err) => {
                self.app.set_status(format!("Audio: {err:#}"));
                false
            }
        }
    }

    fn request_quit(&mut self, event_loop: &ActiveEventLoop) {
        let out = self.app.request_quit();
        if !self.dispatch_input(event_loop, &out) {
            self.redraw_needed = true;
            if let Some(gpu) = &self.gpu {
                gpu.window.request_redraw();
            }
        }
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
        if is_key('w', PhysicalCode::KeyW) {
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

    fn set_cursor_if_changed(&mut self, cursor: PointerCursorKind) {
        if cursor != self.last_cursor {
            self.last_cursor = cursor;
            if let Some(gpu) = &self.gpu {
                gpu.window.set_cursor(cursor.to_winit_cursor_icon());
            }
        }
    }

    fn ensure_pointer_frame(&mut self, refresh_if_dirty: bool) -> bool {
        let Some(gpu) = &self.gpu else {
            return false;
        };
        let needs_refresh = self.last_frame.is_none()
            || !gpu.hits_valid
            || (refresh_if_dirty && self.redraw_needed);
        if needs_refresh {
            let snapshot = self.host.snapshot();
            let frame_view = self.app.frame_view(&snapshot, self.host.audio_status());
            if let Some(gpu) = &mut self.gpu {
                let _ = gpu.populate_live_display_list(&frame_view, None);
                self.redraw_needed |= self.pointer.sync_hover_with_app(
                    self.app,
                    &frame_view,
                    gpu.display_list.hits(),
                );
            }
            self.last_frame = Some(frame_view);
        }
        self.last_frame.is_some()
    }

    fn dispatch_pointer_event(
        &mut self,
        event: PointerEvent,
        refresh_if_dirty: bool,
        poll_bg: bool,
        event_loop: &ActiveEventLoop,
    ) {
        if poll_bg && self.poll_background().quit {
            self.shutdown();
            event_loop.exit();
            return;
        }
        if !self.ensure_pointer_frame(refresh_if_dirty) {
            return;
        }
        let res = {
            let Some(frame) = self.last_frame.as_ref() else {
                return;
            };
            let Some(gpu) = self.gpu.as_ref() else {
                return;
            };
            self.pointer
                .handle_event(event, self.app, frame, gpu.display_list.hits())
        };
        if self.dispatch_input(event_loop, &res.outcome) {
            return;
        }
        self.set_cursor_if_changed(res.cursor);
        if res.outcome.changed || res.redraw {
            let layout_may_shift =
                res.outcome.changed || (!matches!(event, PointerEvent::Move { .. }) && res.redraw);
            if layout_may_shift {
                if let Some((lw, lh)) = self.gpu.as_ref().map(WindowGpu::logical_size) {
                    self.update_viewport_metrics(lw, lh);
                }
                if !self.pointer.is_dragging() {
                    if let Some(gpu) = &mut self.gpu {
                        gpu.hits_valid = false;
                    }
                }
            }
            self.redraw_needed = true;
            self.discard_cached_snapshot();
            if !self.is_hidden() {
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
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
            self.app.persist_window_state(w, h, maximized, fullscreen);
        }
        let out = self.app.shutdown();
        let _ = self.host.apply_outcome(self.app, &out);
    }
}

impl ApplicationHandler<GuiWake> for GuiApp<'_> {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: GuiWake) {
        if self.shutdown_done {
            return;
        }
        match event {
            GuiWake::Host => {
                let polled = self.poll_background();
                if polled.quit {
                    self.shutdown();
                    event_loop.exit();
                    return;
                }
                if polled.redraw {
                    if let Some(gpu) = &mut self.gpu {
                        gpu.hits_valid = false;
                        let (lw, lh) = gpu.logical_size();
                        self.update_viewport_metrics(lw, lh);
                    }
                    self.redraw_needed = true;
                    if !self.is_hidden() {
                        if let Some(gpu) = &self.gpu {
                            gpu.window.request_redraw();
                        }
                    }
                }
            }
            #[cfg(target_os = "macos")]
            GuiWake::ThreeFingerTap => {
                let fallback = self.gpu.as_ref().map_or([0.0, 0.0], |g| {
                    let (lw, lh) = g.logical_size();
                    [lw * 0.5, lh * 0.5]
                });
                let [x, y] = self.pointer.cursor_pos().unwrap_or(fallback);
                let mods = PointerMods::from_winit(self.modifiers);
                self.dispatch_pointer_event(
                    PointerEvent::ButtonDown {
                        x,
                        y,
                        button: PointerButtonKind::Middle,
                        mods,
                    },
                    true,
                    false,
                    event_loop,
                );
                self.dispatch_pointer_event(
                    PointerEvent::ButtonUp {
                        x,
                        y,
                        button: PointerButtonKind::Middle,
                        mods,
                    },
                    false,
                    true,
                    event_loop,
                );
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
                #[cfg(target_os = "macos")]
                enable_macos_indirect_touches(&window);
                let window = Arc::new(window);
                match WindowGpu::new(Arc::clone(&window), event_loop) {
                    Ok(gpu) => {
                        let (lw, lh) = gpu.logical_size();
                        self.gpu = Some(gpu);
                        self.update_viewport_metrics(lw, lh);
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
        if self.shutdown_done {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                self.request_quit(event_loop);
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::Focused(false) => {
                self.modifiers = ModifiersState::empty();
                self.suppressed_pie_key = None;
                let had_key_pie = self.pointer.active_pie_key().is_some();
                if self.pointer.cancel_active_drag(self.app) {
                    self.set_cursor_if_changed(PointerCursorKind::Default);
                }
                if had_key_pie {
                    self.app.close_radial();
                    if let Some(gpu) = &mut self.gpu {
                        gpu.hits_valid = false;
                    }
                }
                self.pointer.reset_wheel_accum();
                let release = self.app.release_held();
                let _ = self.host.apply_outcome(self.app, &release);
                self.redraw_needed = true;
                self.discard_cached_snapshot();
                if !self.is_hidden() {
                    if let Some(gpu) = &self.gpu {
                        gpu.window.request_redraw();
                    }
                }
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
                if self.pointer.cancel_active_drag(self.app) {
                    self.set_cursor_if_changed(PointerCursorKind::Default);
                }
                self.pointer.reset_wheel_accum();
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
                    self.update_viewport_metrics(lw, lh);
                }
                self.redraw_needed = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if self.pointer.cancel_active_drag(self.app) {
                    self.set_cursor_if_changed(PointerCursorKind::Default);
                }
                self.pointer.reset_wheel_accum();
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
                    self.update_viewport_metrics(lw, lh);
                }
                self.redraw_needed = true;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let Some(scale) = self
                    .gpu
                    .as_ref()
                    .map(|g| f64::from((g.window.scale_factor() as f32).max(1.0)))
                else {
                    return;
                };
                let x = (position.x / scale) as f32;
                let y = (position.y / scale) as f32;
                let mods = PointerMods::from_winit(self.modifiers);
                self.dispatch_pointer_event(
                    PointerEvent::Move { x, y, mods },
                    false,
                    false,
                    event_loop,
                );
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer.reset_wheel_accum();
                self.dispatch_pointer_event(PointerEvent::Leave, false, false, event_loop);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(btn) = PointerButtonKind::from_winit(button) else {
                    return;
                };
                let [x, y] = self.pointer.cursor_pos().unwrap_or([0.0, 0.0]);
                let mods = PointerMods::from_winit(self.modifiers);
                let (ev, refresh) = match state {
                    ElementState::Pressed => (
                        PointerEvent::ButtonDown {
                            x,
                            y,
                            button: btn,
                            mods,
                        },
                        true,
                    ),
                    ElementState::Released => (
                        PointerEvent::ButtonUp {
                            x,
                            y,
                            button: btn,
                            mods,
                        },
                        false,
                    ),
                };
                self.dispatch_pointer_event(ev, refresh, true, event_loop);
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let Some(scale) = self
                    .gpu
                    .as_ref()
                    .map(|g| f64::from((g.window.scale_factor() as f32).max(1.0)))
                else {
                    return;
                };
                if matches!(phase, TouchPhase::Started) {
                    self.pointer.reset_wheel_accum();
                }
                let mods = PointerMods::from_winit(self.modifiers);
                let (delta_x, delta_y) = match delta {
                    MouseScrollDelta::LineDelta(dx, dy) => (dx, dy),
                    MouseScrollDelta::PixelDelta(pos) => {
                        let lx = (pos.x / scale) as f32;
                        let ly = (pos.y / scale) as f32;
                        (lx / WHEEL_PIXEL_PER_LINE, ly / WHEEL_PIXEL_PER_LINE)
                    }
                };
                if delta_x.abs() >= 1e-4 || delta_y.abs() >= 1e-4 {
                    let [x, y] = self.pointer.cursor_pos().unwrap_or([0.0, 0.0]);
                    self.dispatch_pointer_event(
                        PointerEvent::Wheel {
                            x,
                            y,
                            delta_x,
                            delta_y,
                            mods,
                        },
                        true,
                        true,
                        event_loop,
                    );
                }
                if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    self.pointer.reset_wheel_accum();
                }
            }
            WindowEvent::PinchGesture { delta, .. } => {
                let [x, y] = self.pointer.cursor_pos().unwrap_or([0.0, 0.0]);
                let mods = PointerMods::from_winit(self.modifiers);
                self.dispatch_pointer_event(
                    PointerEvent::Pinch {
                        x,
                        y,
                        delta: delta as f32,
                        mods,
                    },
                    true,
                    true,
                    event_loop,
                );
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
                if let Some((lw, lh)) = self.gpu.as_ref().map(WindowGpu::logical_size) {
                    self.update_viewport_metrics(lw, lh);
                }

                // Blender-style Key-Hold + Mouse-Flick Cursor Pie lifecycle (`Q`, `G`, `T`, `Z`, `V`):
                // Press blooms immediately (`0ms`) at cursor & arms Marking-Menu ray; Repeat is swallowed;
                // Release fires aimed sector (`>= 18px`) in 0 clicks or parks open (`< 18px`).
                if let cadence_app::keys::KeyCode::Char(ch) = key.code {
                    let lower = ch.to_ascii_lowercase();
                    if self.pointer.active_pie_key() == Some(lower) {
                        match key.kind {
                            cadence_app::keys::KeyEventKind::Repeat => return,
                            cadence_app::keys::KeyEventKind::Release => {
                                self.suppressed_pie_key = None;
                                if self.ensure_pointer_frame(false) {
                                    let res = {
                                        let Some(frame) = self.last_frame.as_ref() else {
                                            return;
                                        };
                                        self.pointer.finish_key_pie(lower, self.app, frame)
                                    };
                                    if self.dispatch_input(event_loop, &res.outcome) {
                                        return;
                                    }
                                    self.set_cursor_if_changed(res.cursor);
                                    if let Some(gpu) = &mut self.gpu {
                                        gpu.hits_valid = false;
                                        let (lw, lh) = gpu.logical_size();
                                        self.update_viewport_metrics(lw, lh);
                                    }
                                    self.redraw_needed = true;
                                    self.discard_cached_snapshot();
                                    if !self.is_hidden() {
                                        if let Some(gpu) = &self.gpu {
                                            gpu.window.request_redraw();
                                        }
                                    }
                                }
                                return;
                            }
                            cadence_app::keys::KeyEventKind::Press => {}
                        }
                    } else if self.suppressed_pie_key == Some(lower) {
                        match key.kind {
                            cadence_app::keys::KeyEventKind::Repeat => return,
                            cadence_app::keys::KeyEventKind::Release => {
                                self.suppressed_pie_key = None;
                                return;
                            }
                            cadence_app::keys::KeyEventKind::Press => {
                                self.suppressed_pie_key = None;
                            }
                        }
                    }
                    let pie = if key.kind == cadence_app::keys::KeyEventKind::Press
                        && !key.modifiers.intersects(
                            cadence_app::keys::KeyModifiers::CONTROL
                                | cadence_app::keys::KeyModifiers::ALT,
                        )
                        && self.pointer.active_pie_key().is_none()
                    {
                        self.app.workspace_pie_for_key(lower)
                    } else {
                        None
                    };
                    if let Some(pie) = pie.filter(|_| self.ensure_pointer_frame(true)) {
                        self.suppressed_pie_key = Some(lower);
                        let fallback_center = self.gpu.as_ref().map_or([720.0, 450.0], |g| {
                            let (lw, lh) = g.logical_size();
                            [lw * 0.5, lh * 0.5]
                        });
                        let res = {
                            let Some(frame) = self.last_frame.as_ref() else {
                                return;
                            };
                            let Some(gpu) = self.gpu.as_ref() else {
                                return;
                            };
                            self.pointer.begin_key_pie(
                                pie,
                                self.app,
                                frame,
                                gpu.display_list.hits(),
                                fallback_center,
                            )
                        };
                        if self.dispatch_input(event_loop, &res.outcome) {
                            return;
                        }
                        self.set_cursor_if_changed(res.cursor);
                        if let Some(gpu) = &mut self.gpu {
                            gpu.hits_valid = false;
                        }
                        self.redraw_needed = true;
                        self.discard_cached_snapshot();
                        if !self.is_hidden() {
                            if let Some(gpu) = &self.gpu {
                                gpu.window.request_redraw();
                            }
                        }
                        return;
                    }
                }

                if key.kind == cadence_app::keys::KeyEventKind::Press
                    && self.pointer.cancel_active_drag(self.app)
                {
                    self.set_cursor_if_changed(PointerCursorKind::Default);
                }
                match self.app.handle_key(key) {
                    Ok(out) => {
                        if self.dispatch_input(event_loop, &out) {
                            return;
                        }
                    }
                    Err(err) => self.app.set_status(format!("{err:#}")),
                }
                // Re-sync metrics after key handling in case zoom/pin/arrange view changed.
                if let Some(gpu) = &mut self.gpu {
                    gpu.hits_valid = false;
                    let (lw, lh) = gpu.logical_size();
                    self.update_viewport_metrics(lw, lh);
                }
                self.redraw_needed = true;
                self.discard_cached_snapshot();
                if !self.is_hidden() {
                    if let Some(gpu) = &self.gpu {
                        gpu.window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(snapshot) = self.begin_redraw() else {
                    self.shutdown();
                    event_loop.exit();
                    return;
                };
                if self.is_hidden() {
                    self.cached_snapshot = Some(snapshot);
                    self.snapshot_phase = SnapshotCachePhase::FreshFromRedraw;
                    self.redraw_needed = false;
                    return;
                }

                let frame_view = self.app.frame_view(&snapshot, self.host.audio_status());
                self.redraw_needed = false;
                if let Some(gpu) = &mut self.gpu {
                    match gpu.render_with_pointer(&frame_view, Some((&mut self.pointer, self.app)))
                    {
                        SurfacePresentResult::Presented { hover_changed } => {
                            // Hit testing follows projection. A stationary pointer can
                            // acquire a new target while the transport is stopped.
                            self.redraw_needed = hover_changed;
                            self.surface_occluded = false;
                            self.next_surface_probe = None;
                        }
                        SurfacePresentResult::RenderError(err) => {
                            self.surface_occluded = false;
                            self.next_surface_probe = None;
                            self.app.set_status(format!("GPU: {err:#}"));
                        }
                        SurfacePresentResult::Reconfigured => {}
                        SurfacePresentResult::Occluded => {
                            self.surface_occluded = true;
                            self.next_surface_probe = Some(Instant::now() + ACTIVE_FRAME_INTERVAL);
                        }
                        SurfacePresentResult::ValidationError => {
                            self.app.set_status("GPU surface validation error");
                        }
                    }
                }
                self.last_frame = Some(frame_view);
                self.cached_snapshot = Some(snapshot);
                self.snapshot_phase = SnapshotCachePhase::FreshFromRedraw;
                self.next_frame_at = Some(Instant::now() + ACTIVE_FRAME_INTERVAL);
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.shutdown();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.shutdown_done {
            return;
        }
        if self.poll_background().quit {
            self.shutdown();
            event_loop.exit();
            return;
        }
        let (snap, fetched_now) = self.take_or_fetch_wait_snapshot();
        let health_changed = fetched_now && self.app.audio_health_alert_changed(&snap.health);
        if health_changed {
            self.redraw_needed = true;
        }
        let (active_audio, falling_edge) = self.evaluate_audio_activity(&snap);
        if self.is_hidden() {
            // Avoid 100% CPU busy-spin while occluded or minimized.
            if fetched_now && (active_audio || falling_edge || health_changed) {
                self.observe_transport_and_midi(&snap);
            }
            self.cached_snapshot = Some(snap);
            if active_audio {
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + ACTIVE_FRAME_INTERVAL,
                ));
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(50),
                ));
            }
            return;
        }
        if self.surface_occluded {
            if fetched_now && (active_audio || falling_edge || health_changed) {
                self.observe_transport_and_midi(&snap);
            }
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
                self.cached_snapshot = Some(snap);
                self.snapshot_phase = SnapshotCachePhase::ReadyForRedraw;
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(next));
            } else {
                self.cached_snapshot = Some(snap);
                event_loop.set_control_flow(ControlFlow::WaitUntil(probe_at));
            }
            return;
        }
        let now = Instant::now();
        let bloom_active = self.gpu.as_ref().is_some_and(|g| g.bloom_animating);
        if self.redraw_needed {
            let next = now + ACTIVE_FRAME_INTERVAL;
            self.next_frame_at = Some(next);
            self.cached_snapshot = Some(snap);
            self.snapshot_phase = SnapshotCachePhase::ReadyForRedraw;
            if let Some(gpu) = &self.gpu {
                gpu.window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(next));
        } else if active_audio || bloom_active {
            // Smooth ~60 Hz display pacing without pegging a CPU core via `ControlFlow::Poll`.
            let target = self.next_frame_at.unwrap_or(now);
            if now >= target {
                let next = now + ACTIVE_FRAME_INTERVAL;
                self.next_frame_at = Some(next);
                self.cached_snapshot = Some(snap);
                self.snapshot_phase = SnapshotCachePhase::ReadyForRedraw;
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(next));
            } else {
                self.cached_snapshot = Some(snap);
                event_loop.set_control_flow(ControlFlow::WaitUntil(target));
            }
        } else {
            self.next_frame_at = None;
            self.cached_snapshot = Some(snap);
            // Near-zero idle CPU/GPU wakeups when stopped and silent.
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(120)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::Action;
    use cadence_core::material::Project;
    use cadence_core::runtime::TransportIntent;
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    fn windowless<'a>(
        app: &'a mut App,
        host: &'a mut dyn HostBridge,
        options: &'a GuiOptions,
    ) -> GuiApp<'a> {
        GuiApp {
            app,
            host,
            options,
            modifiers: ModifiersState::empty(),
            pointer: PointerController::new(),
            last_frame: None,
            last_cursor: PointerCursorKind::Default,
            gpu: None,
            last_normal_size: (1440, 900),
            shutdown_done: false,
            redraw_needed: false,
            occluded: false,
            surface_occluded: false,
            next_surface_probe: None,
            next_frame_at: None,
            cached_snapshot: None,
            snapshot_phase: SnapshotCachePhase::Idle,
            was_active_audio: false,
            suppressed_pie_key: None,
            error: None,
        }
    }

    /// An engine that applies queued transport only when the test runs an audio
    /// block, with remote requests waiting for the next host poll.
    #[derive(Default)]
    struct SteppedEngine {
        heard: AudioSnapshot,
        queued: Vec<TransportIntent>,
        requests: Vec<Action>,
    }

    impl SteppedEngine {
        fn run_block(&mut self) {
            for intent in self.queued.drain(..) {
                match intent {
                    TransportIntent::Play { playing } => self.heard.playing = playing,
                    TransportIntent::FadeSources { .. } => {}
                    TransportIntent::Seek { step } | TransportIntent::Reset { step } => {
                        self.heard.absolute_step = step;
                        self.heard.next_step = step;
                    }
                }
            }
        }
    }

    impl HostBridge for &RefCell<SteppedEngine> {
        fn snapshot(&self) -> AudioSnapshot {
            let engine = self.borrow();
            AudioSnapshot {
                pending: !engine.queued.is_empty(),
                ..engine.heard.clone()
            }
        }

        fn apply_outcome(&mut self, _app: &mut App, outcome: &Outcome) -> Result<bool> {
            self.borrow_mut().queued.extend(&outcome.transport);
            Ok(outcome.quit)
        }

        fn poll_midi(&mut self) -> Vec<MidiInputEvent> {
            Vec::new()
        }

        fn audio_status(&self) -> &str {
            "Test"
        }

        fn poll_host(
            &mut self,
            app: &mut App,
            _capture: Option<&mut dyn FrameCapture>,
        ) -> HostPollResult {
            let requests = std::mem::take(&mut self.borrow_mut().requests);
            for action in &requests {
                let out = app.apply(action.clone()).unwrap();
                self.apply_outcome(app, &out).unwrap();
            }
            HostPollResult {
                redraw: !requests.is_empty(),
                quit: false,
            }
        }
    }

    /// The transport half of `RedrawRequested`.
    fn redraw(runner: &mut GuiApp) {
        runner.cached_snapshot = runner.begin_redraw();
        runner.snapshot_phase = SnapshotCachePhase::FreshFromRedraw;
    }

    /// The transport half of an `about_to_wait` that requests a redraw.
    fn wait(runner: &mut GuiApp) {
        runner.poll_background();
        let (snapshot, _) = runner.take_or_fetch_wait_snapshot();
        runner.cached_snapshot = Some(snapshot);
        runner.snapshot_phase = SnapshotCachePhase::ReadyForRedraw;
    }

    #[test]
    fn a_cached_snapshot_cannot_undo_transport_dispatched_after_its_capture() {
        let opts = GuiOptions::default();
        let play = |playing| Action::Play { playing };
        for (was_playing, gesture, playing) in [
            (true, Action::Stop, false),
            (true, play(false), false),
            (false, play(true), true),
            (false, Action::CueSelection { play: true }, true),
        ] {
            for arrives_before_wait in [false, true] {
                let case = format!("{gesture:?}, before wait: {arrives_before_wait}");
                let mut app = App::new_in_memory(Project::demo(), "frame.json".into()).unwrap();
                app.apply(play(was_playing)).unwrap();
                let engine = RefCell::new(SteppedEngine::default());
                engine.borrow_mut().heard = AudioSnapshot {
                    playing: was_playing,
                    absolute_step: 40,
                    next_step: 41,
                    ..AudioSnapshot::default()
                };
                let mut bridge = &engine;
                let mut runner = windowless(&mut app, &mut bridge, &opts);

                redraw(&mut runner);
                assert_eq!(runner.app.playing(), was_playing, "{case}");
                if !arrives_before_wait {
                    wait(&mut runner);
                }
                engine.borrow_mut().requests.push(gesture.clone());
                if arrives_before_wait {
                    wait(&mut runner);
                }
                redraw(&mut runner);
                assert_eq!(runner.app.playing(), playing, "{case}");

                engine.borrow_mut().requests.push(Action::CueBar { bar: 9 });
                runner.poll_background();
                let status = runner.app.status();
                assert_eq!(status.contains("lands at"), playing, "{case}: {status}");
                if !playing {
                    engine.borrow_mut().requests.push(play(true));
                    runner.poll_background();
                    engine.borrow_mut().run_block();
                    redraw(&mut runner);
                    assert!(runner.app.playing(), "{case}");
                    assert_eq!(runner.app.song_step_heard(), 144, "{case}");
                }
            }
        }
    }

    #[test]
    fn a_sample_that_finishes_loading_between_frames_ends_a_phrase_audition() {
        use cadence_app::HostIo;
        use cadence_core::config::UserConfig;
        use cadence_core::mixer::LiveFlags;
        use cadence_core::sampler::{encode_wav_with_metadata_bytes, SampleMetadata};
        use cadence_core::wav::WavFormat;
        let io = std::sync::Arc::new(cadence_app::MemoryHostIo::new("/song"));
        let meta = SampleMetadata::default();
        let sound = encode_wav_with_metadata_bytes(
            &vec![0.1; 960_000],
            None,
            48_000,
            WavFormat::Pcm16 { dither: false },
            &meta,
        );
        io.insert_file("/song/samples/long.wav", sound.unwrap());
        let path = PathBuf::from("/song/project.json");
        let library = io.discover_samples(&[], Some(&path), &UserConfig::default());
        let song = Project::demo();
        let mut app = App::with_host_io(song, LiveFlags::default(), path, library, io).unwrap();
        let opts = GuiOptions::default();
        let engine = RefCell::new(SteppedEngine::default());
        let mut bridge = &engine;

        let node = app.selected_node().unwrap();
        let audition = app.apply(Action::Audition { node, length: None }).unwrap();
        bridge.apply_outcome(&mut app, &audition).unwrap();
        engine.borrow_mut().run_block();
        app.press_keys(["Ctrl+b", "a"]).unwrap();
        assert!(app.browser_busy(), "{}", app.status());

        let mut runner = windowless(&mut app, &mut bridge, &opts);
        redraw(&mut runner);
        assert!(runner.app.playing());
        let deadline = Instant::now() + Duration::from_secs(30);
        while runner.app.audition().is_some() {
            let status = runner.app.status();
            assert!(Instant::now() < deadline, "never loaded: {status}");
            wait(&mut runner);
            std::thread::sleep(Duration::from_millis(5));
            redraw(&mut runner);
        }
        assert!(!runner.app.playing());
    }

    struct CountingBridge {
        snapshots: Cell<usize>,
        playing: bool,
    }

    impl HostBridge for CountingBridge {
        fn snapshot(&self) -> AudioSnapshot {
            self.snapshots.set(self.snapshots.get() + 1);
            AudioSnapshot {
                playing: self.playing,
                sample_rate: 48_000,
                ..AudioSnapshot::default()
            }
        }

        fn apply_outcome(&mut self, _app: &mut App, outcome: &Outcome) -> Result<bool> {
            Ok(outcome.quit)
        }

        fn poll_midi(&mut self) -> Vec<MidiInputEvent> {
            Vec::new()
        }

        fn audio_status(&self) -> &str {
            "Test · 48 kHz"
        }
    }

    #[test]
    fn a_midi_gap_releases_a_key_before_a_new_attack_on_the_same_pitch() {
        use cadence_app::view::MidiMessage;
        use std::num::NonZeroU64;
        struct InputBridge {
            events: Vec<MidiInputEvent>,
            dispatched: Vec<cadence_app::LiveNoteEvent>,
        }
        impl HostBridge for InputBridge {
            fn snapshot(&self) -> AudioSnapshot {
                AudioSnapshot::default()
            }
            fn audio_status(&self) -> &str {
                "Test"
            }
            fn poll_midi(&mut self) -> Vec<MidiInputEvent> {
                std::mem::take(&mut self.events)
            }
            fn apply_outcome(&mut self, _app: &mut App, out: &Outcome) -> Result<bool> {
                self.dispatched.extend_from_slice(&out.live_notes);
                Ok(out.quit)
            }
        }

        let mut app = App::new_in_memory(Project::demo(), "midi-input.json".into()).unwrap();
        let key = MidiMessage::NoteOn {
            channel: 0,
            note: 64,
            velocity: 98,
        };
        let mut bridge = InputBridge {
            events: vec![
                key.into(),
                MidiInputEvent::Lost(NonZeroU64::new(2).unwrap()),
                key.into(),
            ],
            dispatched: Vec::new(),
        };
        assert!(drain_midi(&mut app, &mut bridge).redraw);
        use cadence_app::LiveNoteEvent::{Off, On};
        assert!(
            matches!(bridge.dispatched.as_slice(), [On(first), Off(released), On(second)]
            if first == second && first.rack_id == released.rack_id && first.midi == released.midi)
        );
        assert_eq!(app.held_midi_notes(), [64]);
        assert!(!drain_midi(&mut app, &mut bridge).redraw);
    }

    #[test]
    fn redraw_and_wait_cache_snapshot_without_duplicate_host_queries() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("gui-cache.json")).unwrap();
        let mut bridge = CountingBridge {
            snapshots: Cell::new(0),
            playing: true,
        };
        let opts = GuiOptions::default();
        let mut runner = windowless(&mut app, &mut bridge, &opts);

        // 1. RedrawRequested fetches once, caches, and marks `FreshFromRedraw`.
        let s1 = runner.take_or_fetch_redraw_snapshot();
        runner.cached_snapshot = Some(s1);
        runner.snapshot_phase = SnapshotCachePhase::FreshFromRedraw;
        assert_eq!(runner.host.snapshot().sample_rate, 48_000); // baseline check: now 2
                                                                // Reset counter via fresh cycle: wait reuses redraw snapshot without querying host.
        assert_eq!(runner.snapshot_phase, SnapshotCachePhase::FreshFromRedraw);
        let (wait_snap, fetched_now) = runner.take_or_fetch_wait_snapshot();
        assert!(!fetched_now);
        assert!(wait_snap.playing);

        // 2. When wait requests a redraw, it caches with `ReadyForRedraw`,
        //    so RedrawRequested consumes the cached snapshot without re-querying host.
        runner.cached_snapshot = Some(wait_snap);
        runner.snapshot_phase = SnapshotCachePhase::ReadyForRedraw;
        let redraw_snap = runner.take_or_fetch_redraw_snapshot();
        assert!(redraw_snap.playing);
        assert_eq!(runner.snapshot_phase, SnapshotCachePhase::Idle);
        drop(runner);
        assert_eq!(bridge.snapshots.get(), 2);
    }

    #[test]
    fn active_audio_tracks_visual_activity_audition_and_triggers_falling_edge_settling_redraw() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("gui-settling.json")).unwrap();
        let mut bridge = CountingBridge {
            snapshots: Cell::new(0),
            playing: false,
        };
        let opts = GuiOptions::default();
        let mut runner = windowless(&mut app, &mut bridge, &opts);

        // Silent idle snapshot -> inactive, no falling-edge redraw.
        let silent = AudioSnapshot::default();
        assert_eq!(runner.evaluate_audio_activity(&silent), (false, false));
        assert!(!runner.redraw_needed);

        // Non-zero dry track_waveform (even when master peak == 0.0 and stopped) -> active!
        let dry_scope_active = AudioSnapshot {
            track_waveforms: vec![vec![0.0, 0.25, -0.25, 0.0]],
            ..AudioSnapshot::default()
        };
        assert_eq!(
            runner.evaluate_audio_activity(&dry_scope_active),
            (true, false)
        );
        assert!(!runner.redraw_needed);

        // Transition back to silence -> falling edge sets ONE guaranteed settled redraw!
        assert_eq!(runner.evaluate_audio_activity(&silent), (false, true));
        assert!(runner.redraw_needed);
        runner.redraw_needed = false;

        // Subsequent silent frame -> stays idle without re-triggering redraw.
        assert_eq!(runner.evaluate_audio_activity(&silent), (false, false));
        assert!(!runner.redraw_needed);

        // Pending/active audition in App keeps active_audio true even while snapshot is silent.
        let rack_id = runner.app.project().voice_racks().next().unwrap().id;
        runner
            .app
            .open_rack(cadence_core::mixer::RackRef::Rack(rack_id))
            .unwrap();
        runner.app.press_keys(["A"]).unwrap();
        assert!(runner.app.has_pending_or_active_audition());
        assert_eq!(runner.evaluate_audio_activity(&silent), (true, false));

        // Stopping audition transitions true -> false and requests one settling redraw.
        runner.app.press_keys(["Esc"]).unwrap();
        assert!(!runner.app.has_pending_or_active_audition());
        assert_eq!(runner.evaluate_audio_activity(&silent), (false, true));
        assert!(runner.redraw_needed);
    }

    #[test]
    fn populate_live_scene_passes_scaled_theme_and_font_family_to_pointer_overlays() {
        use crate::hit::{ChromeHit, HitTarget};
        use crate::metrics::{FontFamily, UiMetrics};
        use cadence_app::layout::DeckKind;

        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("gui-live-scale.json")).unwrap();
        app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::SplitTile {
            tile: app.layout().find_kind(DeckKind::Pattern).unwrap(),
            axis: cadence_app::layout::SplitAxis::Horizontal,
            kind: Some(DeckKind::Rack),
        })
        .unwrap();
        let mut frame = app.frame_view(&AudioSnapshot::default(), "Test · 48 kHz");
        frame.chrome.ui_scale = 1.50;
        frame.chrome.font_family = FontFamily::JetBrainsMono;

        let viewport = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let expected_ui = UiMetrics::for_family(viewport, 1.50, FontFamily::JetBrainsMono);
        let mut dl = DisplayList::new(viewport.w, viewport.h, 1.0);
        let mut ptr = PointerController::new();

        let (scaled_theme, _) = populate_live_scene(
            &mut dl,
            &frame,
            viewport.w,
            viewport.h,
            1.0,
            1.0,
            Some((&mut ptr, &mut app)),
        );
        assert!((scaled_theme.ui_scale() - 1.50).abs() < 1e-5);
        assert_eq!(scaled_theme.font, expected_ui.font);
        assert_eq!(scaled_theme.font.family, FontFamily::JetBrainsMono.label());

        // Start a tile-header drag to trigger the live tile-snap pointer overlay.
        let rack_tile = frame
            .decks
            .iter()
            .find(|d| d.kind == DeckKind::Rack)
            .expect("Split Rack tile")
            .id;
        let rack_hdr = dl
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::TileHeader(rack_tile)))
            .expect("Rack tile header hit target")
            .bounds;
        let arrange_body = dl
            .hits()
            .entries()
            .iter()
            .find(|e| {
                matches!(
                    e.target,
                    HitTarget::Chrome(ChromeHit::DeckBody {
                        kind: DeckKind::Arrange,
                        ..
                    })
                )
            })
            .expect("Arrange tile body hit target")
            .bounds;
        let start = [rack_hdr.x + 28.0, rack_hdr.center()[1]];
        let over_right = [arrange_body.right() - 24.0, arrange_body.center()[1]];
        ptr.handle_event(
            PointerEvent::ButtonDown {
                x: start[0],
                y: start[1],
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            dl.hits(),
        );
        ptr.handle_event(
            PointerEvent::Move {
                x: over_right[0],
                y: over_right[1],
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            dl.hits(),
        );

        let (scaled_theme2, _) = populate_live_scene(
            &mut dl,
            &frame,
            viewport.w,
            viewport.h,
            1.0,
            1.0,
            Some((&mut ptr, &mut app)),
        );
        assert_eq!(scaled_theme2.font, expected_ui.font);
        let snap_run = dl
            .base_float
            .texts
            .iter()
            .find(|t| t.text.contains("SNAP"))
            .expect("live tile-snap badge text in base_float layer");
        assert!(
            (snap_run.size - expected_ui.font.small).abs() < 1e-4,
            "pointer overlay text must render at scaled 150% font size ({}), got {}",
            expected_ui.font.small,
            snap_run.size
        );
        assert!(
            dl.base_float.quads.iter().any(|q| {
                (q.rect[0] - snap_run.rect.x).abs() < 1.0
                    && (q.rect[1] - snap_run.rect.y).abs() < 1.0
                    && q.color_top[3] >= 0.90
            }),
            "tile-snap badge panel must use opaque-grade overlay alpha (~0.94)"
        );
    }
}
