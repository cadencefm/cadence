//! The desktop's window: the only part of the program that is absent from a build
//! without `gui`.
//!
//! The window's loop owns the thread the desktop gives windows, and takes the driver's
//! [turns](crate::driver::turn) from it: everything the window reported since the last
//! turn is read in the editor's words and handed over in one. A turn draws only what is
//! not already on the screen, and nothing while the window cannot be seen.
//!
//! - **Pacing.** With nothing moving, the loop sleeps in the system's wait and takes a
//!   turn only when the window reports something or a control request arrives, at
//!   once. While something moves, it takes one each refresh of the window's display,
//!   paced by the surface's vsync when frames are drawn and by the display's reported
//!   refresh when nothing is presented; what the window reports meanwhile waits for
//!   that turn.
//! - **Input.** What the window reports is said as the editor's input can say it, and
//!   what that cannot say (another button, a key's release, a key held with Control on
//!   macOS) is left unsaid rather than said as something else.
//! - **Size.** The window's size in points is the editor's viewport; how many of the
//!   display's pixels a point spans is the renderer's scale, which is not the user's
//!   interface scale. A window moved to a display of another density is drawn again at
//!   it.
//! - **Resizing** draws a frame at each new size as the size changes, so the window
//!   never shows an old frame stretched to fit.
//! - **Hidden or minimised**, the window is not drawn; the editor still takes its turns
//!   while something moves, and draws what changed when the window is seen again.
//! - **Closing** the window asks the editor to quit, as its own command does: whatever
//!   the editor asks before quitting, it asks then too.
//! - **A frame the graphics device cannot draw** is told the user in the status line,
//!   and what the device said of it is written to standard error, once for each fault
//!   in a row. What was on the screen stays there, the editor carries on, and the
//!   frame is tried again at the next turn. Where the device was lost, the renderer has
//!   already tried once to open another.
//! - **On macOS** the editor is quit by its own command (⌘Q), not by the menu the
//!   window library would add, so that quitting is always the editor's to ask about.

mod input;
mod pace;

use crate::driver::{self, Control, Draw, Editor, Unpainted, WindowEvent, FRAME};
use cadence_gpu::{Fault, Renderer, Scale, Size, Unavailable};
use cadence_scene::{DisplayList, Image, Viewport};
use input::{Desktop, Reader};
use pace::{Gate, Wait};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::error::{EventLoopError, OsError};
use winit::event::{ElementState, WindowEvent as Reported};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::monitor::MonitorHandle;
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{Window, WindowId};

/// What the window is called.
const TITLE: &str = "Cadence";

/// The size the window opens at, in points, where its display has room.
///
/// A window's own sizes are the desktop's business, not the layout's: they say how
/// large a window the system opens and how small it lets the user make it, and nothing
/// inside the window is laid out from them. The layout engine lays the studio out in
/// whatever room the window gives it.
const OPENING: LogicalSize<f64> = LogicalSize::new(1440.0, 900.0);

/// The most of its display's size the window opens over, leaving room for the
/// system's own bars.
const ROOM: f64 = 0.9;

/// The smallest the window can be made, in points: room for the studio's header and
/// footer at the largest interface scale and a tile between them.
const SMALLEST: LogicalSize<f64> = LogicalSize::new(800.0, 500.0);

/// Opens the desktop's window on an editor and takes the driver's turns from the
/// window's own loop, on the thread the desktop gives windows, until the editor is
/// quit.
pub fn run(editor: &mut Editor, mut control: Option<&mut dyn Control>) -> Result<(), Unopened> {
    let desktop = desktop().map_err(Unopened::NoDesktop)?;
    if let Some(control) = control.as_deref_mut() {
        control.on_request(waking(desktop.create_proxy()));
    }
    desktop.set_control_flow(ControlFlow::Wait);
    let mut shell = Shell {
        editor,
        control,
        open: None,
        gate: Gate::new(FRAME),
        quit: false,
        unopened: None,
    };
    desktop.run_app(&mut shell).map_err(Unopened::Ended)?;
    match shell.unopened {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Why the window could not be opened, or its loop not run.
#[derive(Debug)]
pub enum Unopened {
    /// The desktop gave no loop to run a window in: there is no display, or this is not
    /// a thread a window can be made on.
    NoDesktop(EventLoopError),
    /// The desktop would not make the window.
    NoWindow(OsError),
    /// There is nothing to draw on the window with.
    NoRenderer(Unavailable),
    /// The window's loop ended in a fault.
    Ended(EventLoopError),
}

impl fmt::Display for Unopened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDesktop(why) => write!(f, "no window can be opened here: {why}"),
            Self::NoWindow(why) => write!(f, "the desktop would not make a window: {why}"),
            Self::NoRenderer(why) => write!(f, "the window cannot be drawn: {why}"),
            Self::Ended(why) => write!(f, "the window's loop failed: {why}"),
        }
    }
}

impl std::error::Error for Unopened {}

/// Sent to the window's loop when a control request arrives.
#[derive(Clone, Copy, Debug)]
struct Wake;

/// The desktop's loop, with the editor's own way to quit on macOS.
fn desktop() -> Result<EventLoop<Wake>, EventLoopError> {
    let mut desktop = EventLoop::<Wake>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        desktop.with_default_menu(false);
    }
    desktop.build()
}

/// What a control connection calls, on its own thread, when a request arrives.
fn waking(desktop: EventLoopProxy<Wake>) -> Box<dyn Fn() + Send + Sync> {
    Box::new(move || {
        // A loop that has ended has nobody to wake.
        let _ = desktop.send_event(Wake);
    })
}

struct Shell<'a, 'c> {
    editor: &'a mut Editor,
    control: Option<&'a mut (dyn Control + 'c)>,
    open: Option<Open>,
    gate: Gate,
    /// Whether the editor was quit: no turn follows.
    quit: bool,
    unopened: Option<Unopened>,
}

/// The window, what draws on it and what it has said.
struct Open {
    screen: Screen,
    window: Arc<Window>,
    /// The window's size in pixels, as last handed to the renderer.
    size: Size,
    /// The display's density in pixels per point, normalized once for every consumer.
    scale: Scale,
    reader: Reader,
    /// The display the window was last seen on.
    display: Option<MonitorHandle>,
}

impl Open {
    fn new(desktop: &ActiveEventLoop) -> Result<Self, Unopened> {
        let initial = opening(desktop.primary_monitor());
        let attributes = Window::default_attributes()
            .with_title(TITLE)
            .with_inner_size(initial)
            .with_min_inner_size(smallest_for(initial));
        let window = desktop
            .create_window(attributes)
            .map_err(Unopened::NoWindow)?;
        let window = Arc::new(window);
        let density = scale(window.scale_factor());
        let inner = window.inner_size();
        let size = pixels(inner);
        let renderer = Renderer::on_window(Arc::clone(&window), size, density)
            .map_err(Unopened::NoRenderer)?;
        Ok(Self {
            display: window.current_monitor(),
            reader: Reader::new(this_desktop(desktop), density_f64(density)),
            screen: Screen {
                renderer,
                window: Arc::clone(&window),
                occluded: false,
                area: has_area(inner),
                told: None,
            },
            window,
            size,
            scale: density,
        })
    }

    /// The window's size in points, at its current density.
    fn viewport(&self, size: PhysicalSize<u32>) -> Viewport {
        viewport_for(size, self.scale)
    }

    /// How long a frame is shown on the window's display, where that may have changed.
    fn refresh(&mut self) -> Option<Duration> {
        let display = self.window.current_monitor();
        if display == self.display {
            return None;
        }
        self.display = display;
        Some(refresh(self.display.as_ref()))
    }
}

/// The size the window opens at: [`OPENING`], within [`ROOM`] of the display it opens
/// on where that is known, and no smaller than [`SMALLEST`] where the display fits it.
fn opening(display: Option<MonitorHandle>) -> LogicalSize<f64> {
    let Some(display) = display else {
        return OPENING;
    };
    opening_in(display.size(), display.scale_factor())
}

/// The opening size for a display of `size` pixels at `reported_scale` pixels per point.
fn opening_in(size: PhysicalSize<u32>, reported_scale: f64) -> LogicalSize<f64> {
    let room = size.to_logical::<f64>(density_f64(scale(reported_scale)));
    fit_opening(room)
}

/// Fits [`OPENING`] into a display of `room` points, keeping [`ROOM`] headroom without
/// falling below [`SMALLEST`] unless the display itself is smaller.
fn fit_opening(room: LogicalSize<f64>) -> LogicalSize<f64> {
    let fit = |want: f64, least: f64, available: f64| {
        if !available.is_finite() || available <= 0.0 {
            return want;
        }
        want.min(available * ROOM).max(least).min(available)
    };
    LogicalSize::new(
        fit(OPENING.width, SMALLEST.width, room.width),
        fit(OPENING.height, SMALLEST.height, room.height),
    )
}

/// The smallest the window may be shrunk to: [`SMALLEST`], held within `opening` so a
/// compact display is never exceeded by its own minimum size.
fn smallest_for(opening: LogicalSize<f64>) -> LogicalSize<f64> {
    LogicalSize::new(
        SMALLEST.width.min(opening.width),
        SMALLEST.height.min(opening.height),
    )
}

/// How long a display shows a frame, as it says, or [`FRAME`] where it does not.
fn refresh(display: Option<&MonitorHandle>) -> Duration {
    let millihertz = display.and_then(MonitorHandle::refresh_rate_millihertz);
    match millihertz.filter(|&millihertz| millihertz > 0) {
        Some(millihertz) => Duration::from_nanos(1_000_000_000_000 / u64::from(millihertz)),
        None => FRAME,
    }
}

/// How the desktop the loop runs on treats what its events do not say.
fn this_desktop(desktop: &ActiveEventLoop) -> Desktop {
    let macos = cfg!(target_os = "macos");
    Desktop {
        command: if macos {
            input::Command::Super
        } else {
            input::Command::Control
        },
        line: line(),
        leave_cancels: wayland(desktop),
        turns_shifted_wheel: macos,
    }
}

/// How far the system scrolls a wheel's line, in points: macOS says; elsewhere it is
/// [`input::LINE`].
fn line() -> f32 {
    #[cfg(target_os = "macos")]
    {
        use objc2_core_graphics::{CGEventSource, CGEventSourceStateID};
        let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
        let points = CGEventSource::pixels_per_line(source.as_deref()) as f32;
        if points.is_finite() && points > 0.0 {
            return points;
        }
    }
    input::LINE
}

/// Whether the loop runs under Wayland, where a press holds the pointer to its window
/// until it ends and the pointer leaves only when the compositor takes it away.
#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten",
        target_os = "redox"
    ))
))]
fn wayland(desktop: &ActiveEventLoop) -> bool {
    use winit::platform::wayland::ActiveEventLoopExtWayland;
    desktop.is_wayland()
}

/// Whether the loop runs under Wayland, which it never does here.
#[cfg(not(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten",
        target_os = "redox"
    ))
)))]
fn wayland(_desktop: &ActiveEventLoop) -> bool {
    false
}

fn pixels(size: PhysicalSize<u32>) -> Size {
    Size {
        width: size.width,
        height: size.height,
    }
}

fn has_area(size: PhysicalSize<u32>) -> bool {
    size.width > 0 && size.height > 0
}

/// The renderer's scale for a density the desktop reports. Any non-finite,
/// non-positive, subnormal or overflowed density falls back to one pixel per point so
/// the renderer, viewport and pointer mapping always agree on one positive normal
/// scale.
fn scale(density: f64) -> Scale {
    let narrowed = density as f32;
    if narrowed.is_normal() {
        Scale::new(narrowed)
    } else {
        None
    }
    .unwrap_or(Scale::ONE)
}

/// A normalized [`Scale`] widened for `dpi` conversions (guaranteed positive normal).
fn density_f64(scale: Scale) -> f64 {
    f64::from(scale.pixels_per_point())
}

/// The logical viewport in points for a window of `size` pixels at `scale`.
fn viewport_for(size: PhysicalSize<u32>, scale: Scale) -> Viewport {
    let size = size.to_logical::<f64>(density_f64(scale));
    Viewport {
        width: size.width as f32,
        height: size.height as f32,
    }
}

/// Whether a window with these visibility facts can be drawn to.
fn can_show(area: bool, occluded: bool, minimized: Option<bool>) -> bool {
    area && !occluded && !minimized.unwrap_or(false)
}

impl Shell<'_, '_> {
    /// Takes a turn now, if the editor has not been quit and the window is open, and
    /// sets what the loop waits for after it.
    fn turn(&mut self, desktop: &ActiveEventLoop) {
        let Some(open) = &mut self.open else {
            return;
        };
        if self.quit {
            return;
        }
        let control: Option<&mut dyn Control> = match &mut self.control {
            Some(control) => Some(&mut **control),
            None => None,
        };
        let screen: &mut dyn Draw = &mut open.screen;
        let began = Instant::now();
        let turn = driver::turn(self.editor, self.gate.take(), Some(screen), control);
        let ended = Instant::now();
        match self.gate.after(turn, began, ended) {
            Wait::Exit => {
                self.quit = true;
                desktop.exit();
            }
            Wait::Event => desktop.set_control_flow(ControlFlow::Wait),
            Wait::Until(due) => desktop.set_control_flow(ControlFlow::WaitUntil(due)),
        }
    }

    fn report(&mut self, event: Option<driver::Input>) {
        if let Some(input) = event {
            self.gate.push(WindowEvent::Input(input));
        }
    }
}

impl ApplicationHandler<Wake> for Shell<'_, '_> {
    fn resumed(&mut self, desktop: &ActiveEventLoop) {
        if self.open.is_some() || self.quit || self.unopened.is_some() {
            return;
        }
        match Open::new(desktop) {
            Ok(open) => {
                self.gate.refresh(refresh(open.display.as_ref()));
                let viewport = open.viewport(open.window.inner_size());
                self.gate.push(WindowEvent::Resized(viewport));
                self.open = Some(open);
                self.turn(desktop);
            }
            Err(why) => {
                self.unopened = Some(why);
                desktop.exit();
            }
        }
    }

    fn user_event(&mut self, _desktop: &ActiveEventLoop, _wake: Wake) {
        self.gate.wake();
    }

    fn window_event(&mut self, desktop: &ActiveEventLoop, _window: WindowId, event: Reported) {
        let Some(open) = &mut self.open else {
            return;
        };
        match event {
            Reported::CloseRequested => {
                self.gate.push(WindowEvent::Closed);
                self.turn(desktop);
            }
            Reported::Destroyed => {
                self.quit = true;
                desktop.exit();
            }
            Reported::Resized(size) => {
                let physical = pixels(size);
                if physical != open.size {
                    open.size = physical;
                    open.screen.renderer.resize(physical);
                    open.screen.area = has_area(size);
                    self.gate.push(WindowEvent::Exposed);
                }
                let viewport = open.viewport(size);
                self.gate.push(WindowEvent::Resized(viewport));
                self.turn(desktop);
            }
            Reported::ScaleFactorChanged { scale_factor, .. } => {
                let density = scale(scale_factor);
                open.scale = density;
                open.screen.renderer.set_scale(density);
                open.reader.rescale(scale_factor);
                if let Some(refresh) = open.refresh() {
                    self.gate.refresh(refresh);
                }
                let viewport = open.viewport(open.window.inner_size());
                self.gate.push(WindowEvent::Resized(viewport));
                self.gate.push(WindowEvent::Exposed);
            }
            Reported::Moved(_) => {
                if let Some(refresh) = open.refresh() {
                    self.gate.refresh(refresh);
                }
            }
            Reported::Occluded(occluded) => {
                open.screen.occluded = occluded;
                if !occluded {
                    self.gate.push(WindowEvent::Exposed);
                    self.turn(desktop);
                }
            }
            Reported::RedrawRequested => {
                self.gate.push(WindowEvent::Exposed);
                self.turn(desktop);
            }
            Reported::Focused(false) => {
                let cancelled = open.reader.unfocused();
                self.report(cancelled);
            }
            Reported::ModifiersChanged(modifiers) => open.reader.modifiers(modifiers.state()),
            Reported::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Pressed => {
                let alone = event.key_without_modifiers();
                let pressed = open.reader.key(&event.logical_key, &alone, event.repeat);
                self.report(pressed);
            }
            Reported::CursorMoved { position, .. } => {
                let moved = open.reader.moved(position);
                self.report(moved);
            }
            Reported::CursorLeft { .. } => {
                let cancelled = open.reader.left();
                self.report(cancelled);
            }
            Reported::MouseInput { state, button, .. } => {
                for said in open.reader.button(state, button) {
                    self.gate.push(WindowEvent::Input(said));
                }
            }
            Reported::MouseWheel { delta, .. } => {
                let scrolled = open.reader.wheel(delta);
                self.report(scrolled);
            }
            Reported::PinchGesture { delta, .. } => {
                let pinched = open.reader.pinch(delta);
                self.report(pinched);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, desktop: &ActiveEventLoop) {
        if self.gate.ready(Instant::now()) {
            self.turn(desktop);
        }
    }
}

/// A renderer outside a window draws only into images when asked; a window's renderer
/// draws through the window's own screen, which knows when the window can be seen.
impl Draw for Renderer {
    fn showing(&self) -> bool {
        false
    }

    fn present(&mut self, display: &DisplayList) -> Result<(), Unpainted> {
        Renderer::present(self, display).map_err(report_fault)
    }

    fn capture(&mut self, display: &DisplayList) -> Result<Image, Unpainted> {
        Renderer::capture(self, display).map_err(report_fault)
    }
}

/// The renderer on the window, and whether the window can be seen.
struct Screen {
    /// Kept ahead of `window` so its surface drops before the window does.
    renderer: Renderer,
    window: Arc<Window>,
    /// Whether the window is hidden, minimised or covered whole.
    occluded: bool,
    /// Whether the window has any area to draw in.
    area: bool,
    /// The fault last written to standard error, until a frame is drawn.
    told: Option<Unpainted>,
}

impl Screen {
    /// The fact a renderer's fault is passed on as. What the device said of it is
    /// written to standard error, which is as far as its words travel, once for each
    /// fault in a row.
    fn unpainted(&mut self, fault: Fault) -> Unpainted {
        let why = unpainted(&fault);
        if self.told != Some(why) {
            eprintln!("cadence: {fault}");
        }
        self.told = Some(why);
        why
    }
}

impl Draw for Screen {
    fn showing(&self) -> bool {
        can_show(self.area, self.occluded, self.window.is_minimized())
    }

    fn present(&mut self, display: &DisplayList) -> Result<(), Unpainted> {
        match self.renderer.present(display) {
            Ok(()) => {
                self.told = None;
                Ok(())
            }
            Err(fault) => Err(self.unpainted(fault)),
        }
    }

    fn capture(&mut self, display: &DisplayList) -> Result<Image, Unpainted> {
        self.renderer.capture(display).map_err(report_fault)
    }
}

/// Writes what the device said of `fault` to standard error and maps it to the typed
/// fact the driver passes on.
fn report_fault(fault: Fault) -> Unpainted {
    eprintln!("cadence: {fault}");
    unpainted(&fault)
}

/// The fact the driver passes on for a renderer's fault.
fn unpainted(fault: &Fault) -> Unpainted {
    match fault {
        Fault::Unavailable(_) => Unpainted::Unavailable,
        Fault::OutOfMemory => Unpainted::OutOfMemory,
        Fault::Refused(_) => Unpainted::Refused,
        Fault::Timeout => Unpainted::TimedOut,
        Fault::TooLarge(_) => Unpainted::TooLarge,
    }
}

#[cfg(test)]
mod tests;
