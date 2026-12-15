//! The one driver.
//!
//! A window, a controller and a control client are sources of input, and whatever
//! draws is a reader of the scene. The loop does not know which are attached: with no
//! window it is headless, with no control client it is a plain desktop session, and
//! with both a client drives the editor the user is watching. Nothing else differs
//! between the modes, and nothing here knows what a graphics device is.
//!
//! The loop is taken a [`turn`] at a time, because a desktop's window owns the thread
//! it runs on and calls in: the window's loop takes a turn each time it wakes, and
//! with no window [`run`] takes them. A turn says what to wait for before the next.

use cadence_playback::link::{ControllerEvent, Telemetry};
use cadence_scene::{compose, DisplayList, Image, Scene, Viewport};
use cadence_session::capability::{Audition, Read};
use cadence_session::song::document::{Change, DocumentId, Revision};
use cadence_session::Session;
use cadence_view::input::{KeyPress, Pinch, PointerEvent, Scroll};
use cadence_wire::fault::Fault;
use cadence_wire::reply::Size;
use cadence_wire::{Request, State};
use cadence_workspace::command::Command;
use cadence_workspace::event::Event;
pub use cadence_workspace::status::Unpainted;
use cadence_workspace::{Flow, Workspace};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// One thing that happened, from any source.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Key(KeyPress),
    Pointer(PointerEvent),
    Scroll(Scroll),
    Pinch(Pinch),
    Controller(ControllerEvent),
    Command(Command),
    Change(Change),
}

/// The session and the workspace, and the scene last laid out from them.
///
/// A frame reads the workspace's own state, the room there is to draw in, and the
/// session as [`Read`] shows it. The workspace changes only when it is offered an input
/// or told that a frame was not painted, and the room only when the window is resized;
/// the session also changes by itself, as what plays it reports. So the scene is laid
/// out again after each of those, and after a tick in which the song, whether it is
/// saved or what plays it reported has changed, and at no other time. A scene laid out
/// again that paints what the one before it painted is not put on the screen again.
pub struct Editor {
    session: Session,
    workspace: Workspace,
    viewport: Viewport,
    screen: Screen,
    watch: Watch,
}

/// What a control client is told.
pub enum Reply {
    /// Told as it is: the state after a request that was done, the state as it is for
    /// a change that was stale, or why a screenshot could not be taken.
    Told(cadence_wire::Reply),
    /// The editor as it is drawn, in the room it is drawn in. The connection makes the
    /// picture a client is sent, away from the loop.
    Drawn { image: Image, points: Size },
}

impl Editor {
    pub fn new(session: Session, viewport: Viewport) -> Self {
        Self {
            workspace: Workspace::new(&session),
            watch: Watch::new(Reading::of(&session)),
            session,
            viewport,
            screen: Screen::default(),
        }
    }

    /// Once each time round the loop, in every mode: takes in what moved by itself and
    /// what controllers sent.
    pub fn tick(&mut self) -> Flow {
        self.session.tick();
        let mut flow = Flow::Continue;
        let (events, lost) = self.session.controllers().into_parts();
        for event in events {
            if self.offer(Input::Controller(event)) == Flow::Quit {
                flow = Flow::Quit;
            }
        }
        if lost.any() {
            self.session.silence();
            self.screen.stale();
        }
        self.workspace.tick(&self.session);
        if self.watch.see(Reading::of(&self.session)) {
            self.screen.stale();
        }
        flow
    }

    /// Every input enters here, whatever sent it.
    pub fn offer(&mut self, input: Input) -> Flow {
        let session = &mut self.session;
        let flow = match &input {
            Input::Key(key) => self.workspace.offer(&Event::Key(key), session),
            Input::Pointer(pointer) => {
                let (screen, workspace) = (&mut self.screen, &mut self.workspace);
                let scene = Self::laid_out(screen, workspace, session, self.viewport);
                let event = Event::Pointer(pointer, &scene.hits);
                self.workspace.offer(&event, session)
            }
            Input::Scroll(scroll) => {
                let (screen, workspace) = (&mut self.screen, &mut self.workspace);
                let scene = Self::laid_out(screen, workspace, session, self.viewport);
                self.workspace
                    .offer(&Event::Scroll(scroll, &scene.hits), session)
            }
            Input::Pinch(pinch) => {
                let (screen, workspace) = (&mut self.screen, &mut self.workspace);
                let scene = Self::laid_out(screen, workspace, session, self.viewport);
                self.workspace
                    .offer(&Event::Pinch(pinch, &scene.hits), session)
            }
            Input::Controller(event) => self.workspace.offer(&Event::Controller(event), session),
            Input::Command(command) => self.workspace.offer(&Event::Command(*command), session),
            Input::Change(change) => self.workspace.offer(&Event::Change(change), session),
        };
        self.screen.stale();
        flow
    }

    /// The room there is to draw in, in points, is now `viewport`.
    pub fn resize(&mut self, viewport: Viewport) {
        if viewport != self.viewport {
            self.viewport = viewport;
            self.screen.stale();
        }
    }

    /// Whether anything on the screen moves with nobody touching it, so that the next
    /// frame may differ from this one: the song is playing, the transport was asked to
    /// start or stop and has not yet been heard to, or what plays the song reported
    /// something new at the last tick and may again. What plays the song reports
    /// nothing else today.
    pub fn moving(&self) -> bool {
        moving_for(&self.session, self.watch.settling)
    }

    /// The scene as things stand, laid out only where something it reads has changed
    /// since it last was.
    pub fn scene(&mut self) -> &Scene {
        Self::laid_out(
            &mut self.screen,
            &mut self.workspace,
            &self.session,
            self.viewport,
        )
    }

    /// Puts the scene on the screen, unless the screen already holds it or cannot be
    /// seen. Nothing is laid out for a screen that cannot be seen.
    fn present(&mut self, draw: &mut dyn Draw) {
        if !draw.showing() {
            return;
        }
        self.scene();
        self.screen.present(draw, &mut self.workspace);
    }

    /// Answers a control request. It is input, offered where a key from the window is
    /// offered, so a client is answered as the user would be. With nothing attached
    /// that draws, a screenshot is the only thing that cannot be done.
    pub fn handle(&mut self, request: Request, draw: Option<&mut dyn Draw>) -> (Reply, Flow) {
        let told = |reply| (Reply::Told(reply), Flow::Continue);
        let inputs = match request {
            Request::State => Vec::new(),
            Request::Keys(chords) => chords
                .into_iter()
                .map(|chord| {
                    Input::Key(KeyPress {
                        key: chord.key,
                        modifiers: chord.modifiers,
                        repeat: false,
                    })
                })
                .collect(),
            Request::Pointer(event) => vec![Input::Pointer(event)],
            Request::Scroll(scroll) => vec![Input::Scroll(scroll)],
            Request::Pinch(pinch) => vec![Input::Pinch(pinch)],
            Request::Controller(event) => vec![Input::Controller(event)],
            Request::Run(command) => vec![Input::Command(command)],
            Request::Change { expecting, change } => {
                if self.session.document().version() != expecting {
                    return told(cadence_wire::Reply::Stale(self.state()));
                }
                vec![Input::Change(change)]
            }
            Request::Screenshot => {
                let points = self.points();
                return match draw.map(|draw| draw.capture(&self.scene().display)) {
                    Some(Ok(image)) => (Reply::Drawn { image, points }, Flow::Continue),
                    Some(Err(why)) => told(cadence_wire::Reply::Fault(Fault::Unpainted {
                        reason: wire_unpainted(why),
                    })),
                    None => told(cadence_wire::Reply::Fault(Fault::Undrawn)),
                };
            }
        };
        let mut flow = Flow::Continue;
        for input in inputs {
            if self.offer(input) == Flow::Quit {
                flow = Flow::Quit;
                break;
            }
        }
        (Reply::Told(cadence_wire::Reply::State(self.state())), flow)
    }

    /// Shows these lenses in place of the current tiles.
    pub fn lay_out(&mut self, kinds: &[cadence_workspace::lens::LensKind]) {
        self.workspace.lay_out(kinds);
        self.screen.stale();
    }

    fn state(&self) -> State {
        cadence_wire::reply::state(&self.session, &self.workspace, self.points())
    }

    /// The room the editor is drawn in, as the protocol says a size.
    fn points(&self) -> Size {
        Size {
            width: self.viewport.width,
            height: self.viewport.height,
        }
    }

    /// The scene, laid out afresh where it may be stale, the workspace told what each
    /// scroll found room for each time it is (rebuilding once if newly exposed room
    /// requires lanes or items that were not built yet).
    fn laid_out<'a>(
        screen: &'a mut Screen,
        workspace: &mut Workspace,
        session: &Session,
        viewport: Viewport,
    ) -> &'a Scene {
        screen.laid_out(|| {
            let built = compose(&workspace.frame(session), viewport);
            if workspace.fit(&built.scrolled) {
                let rebuilt = compose(&workspace.frame(session), viewport);
                workspace.fit(&rebuilt.scrolled);
                rebuilt
            } else {
                built
            }
        })
    }
}

/// The scene last laid out, and what became of it on the screen.
#[derive(Default)]
struct Screen {
    scene: Option<Scene>,
    /// Whether anything the scene was laid out from may have changed since.
    stale: bool,
    /// Whether the screen shows what the scene paints: it took the scene's display
    /// list, or one that paints the same, and nothing has gone from it since.
    current: bool,
    /// Why the last display list handed to the screen was refused, until one is taken.
    fault: Option<Unpainted>,
}

impl Screen {
    /// Something the scene was laid out from may have changed.
    fn stale(&mut self) {
        self.stale = true;
    }

    /// What was on the screen is gone, or is to be drawn again.
    fn exposed(&mut self) {
        self.current = false;
    }

    /// The scene, laid out by `lay_out` where there is none or it may be stale. A
    /// scene that paints anything other than the one before it is not on the screen.
    fn laid_out(&mut self, lay_out: impl FnOnce() -> Scene) -> &Scene {
        let scene = match self.scene.take() {
            Some(scene) if !self.stale => scene,
            before => {
                let scene = lay_out();
                if before.is_none_or(|before| before.display != scene.display) {
                    self.current = false;
                }
                self.stale = false;
                scene
            }
        };
        self.scene.insert(scene)
    }

    /// Hands the scene laid out to the screen, unless the screen shows it already or
    /// cannot be seen. A display list the screen refused is handed to it again the
    /// next time, and what was on the screen stays there meanwhile. A refusal is told
    /// the user in the status, once for each fault in a row of them, and the scene is
    /// laid out again to show it.
    fn present(&mut self, draw: &mut dyn Draw, workspace: &mut Workspace) {
        let Some(scene) = &self.scene else {
            return;
        };
        if self.current || !draw.showing() {
            return;
        }
        match draw.present(&scene.display) {
            Ok(()) => {
                self.current = true;
                self.fault = None;
            }
            Err(why) => {
                if self.fault != Some(why) {
                    workspace.unpainted(why);
                    self.stale = true;
                }
                self.fault = Some(why);
            }
        }
    }
}

/// Whether anything on the screen moves with nobody touching it: the transport is
/// playing, was asked to start or stop and has not yet confirmed, or fresh telemetry
/// arrived at the last tick.
fn moving_for(session: &dyn Read, settling: bool) -> bool {
    session.telemetry().transport.playing || session.awaiting() || settling
}

/// What a frame reads of the session that can change with no input: the song, whether
/// it is saved, and what plays it reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    document: DocumentId,
    revision: Revision,
    dirty: bool,
    telemetry: Telemetry,
}

impl Reading {
    fn of(session: &Session) -> Self {
        let document = session.document();
        Self {
            document: document.id(),
            revision: document.revision(),
            dirty: session.dirty(),
            telemetry: *session.telemetry(),
        }
    }
}

/// What the session read at the last tick.
struct Watch {
    reading: Reading,
    /// Whether what plays the song reported something new at the last tick: while
    /// that runs on, something on the screen moves.
    settling: bool,
}

impl Watch {
    fn new(reading: Reading) -> Self {
        Self {
            reading,
            settling: false,
        }
    }

    /// Takes in what the session reads now, and says whether a frame laid out before
    /// may differ from one laid out now.
    fn see(&mut self, now: Reading) -> bool {
        self.settling = now.telemetry != self.reading.telemetry;
        let changed = now != self.reading;
        self.reading = now;
        changed
    }
}

/// What a window reports.
pub enum WindowEvent {
    Input(Input),
    /// The room there is to draw in is now this many points.
    Resized(Viewport),
    /// What was on the screen is gone, or is to be drawn at another density: the
    /// window was shown again, moved to another display, or asked by the system to be
    /// drawn.
    Exposed,
    /// The user asked to close the window.
    Closed,
}

fn wire_unpainted(why: Unpainted) -> cadence_wire::fault::Unpainted {
    match why {
        Unpainted::Unavailable => cadence_wire::fault::Unpainted::Unavailable,
        Unpainted::OutOfMemory => cadence_wire::fault::Unpainted::OutOfMemory,
        Unpainted::Refused => cadence_wire::fault::Unpainted::Refused,
        Unpainted::TimedOut => cadence_wire::fault::Unpainted::TimedOut,
        Unpainted::TooLarge => cadence_wire::fault::Unpainted::TooLarge,
    }
}
/// Whatever draws: onto a window's surface, or into images with no window at all.
pub trait Draw {
    /// Whether a frame put on the screen now would be seen: there is a screen, and its
    /// window is not hidden, minimised or without area.
    fn showing(&self) -> bool {
        true
    }

    /// Puts a display list on the screen.
    fn present(&mut self, display: &DisplayList) -> Result<(), Unpainted>;

    /// A display list as pixels.
    fn capture(&mut self, display: &DisplayList) -> Result<Image, Unpainted>;
}

/// One control client among those connected, as the connection names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Client(pub u64);

/// A connection to control clients. What a client sent that is not a request never
/// arrives here: the connection answers that itself, in its place among the client's
/// replies.
pub trait Control {
    /// Every request received since the last call, in the order received, each with
    /// the client that asked.
    fn requests(&mut self) -> Vec<(Client, Request)>;

    /// Answers a request of a client's: one reply for each request, in the client's
    /// own order.
    fn reply(&mut self, to: Client, reply: Reply);

    /// Returns when a request has arrived or the time is up, whichever is first; with
    /// no time given, when a request has arrived. Returns at once, closed, when no
    /// client can reach the editor any more and none ever will.
    fn wait(&mut self, at_most: Option<Duration>) -> Reach;

    /// Has `wake` called each time a request arrives, on whatever thread it arrives:
    /// how a loop that waits on something else, as a window's waits on the desktop,
    /// learns that there is a request to take.
    fn on_request(&mut self, wake: Box<dyn Fn() + Send + Sync>);
}

/// Whether a client can still reach the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Open,
    /// The last way in is gone: standard input was closed, with no socket to connect
    /// to.
    Closed,
}

/// What the loop waits for after a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// The editor was quit: there is no next turn.
    Quit,
    /// Something on the screen moves by itself: the next turn is the next frame.
    Moving,
    /// Nothing changes until something happens: the next turn is the next window
    /// event or control request.
    Still,
}

/// One turn of the loop, with whatever is attached: what moved by itself is taken in,
/// then each thing the window reported, then each control request, and the scene is
/// put on the screen if it is not there already.
pub fn turn(
    editor: &mut Editor,
    events: impl IntoIterator<Item = WindowEvent>,
    draw: Option<&mut dyn Draw>,
    control: Option<&mut dyn Control>,
) -> Turn {
    if editor.tick() == Flow::Quit {
        return Turn::Quit;
    }
    drive(editor, events, draw, control)
}

/// The part of a [`turn`] after the session ticks: window events, control requests,
/// presenting what changed and deciding whether anything moves.
fn drive(
    editor: &mut Editor,
    events: impl IntoIterator<Item = WindowEvent>,
    mut draw: Option<&mut dyn Draw>,
    control: Option<&mut dyn Control>,
) -> Turn {
    for event in events {
        let flow = match event {
            WindowEvent::Input(input) => editor.offer(input),
            WindowEvent::Resized(viewport) => {
                editor.resize(viewport);
                Flow::Continue
            }
            WindowEvent::Exposed => {
                editor.screen.exposed();
                Flow::Continue
            }
            WindowEvent::Closed => editor.offer(Input::Command(Command::Quit)),
        };
        if flow == Flow::Quit {
            return Turn::Quit;
        }
    }
    if let Some(control) = control {
        for (client, request) in control.requests() {
            let drawing: Option<&mut dyn Draw> = match &mut draw {
                Some(draw) => Some(&mut **draw),
                None => None,
            };
            let (reply, flow) = editor.handle(request, drawing);
            control.reply(client, reply);
            if flow == Flow::Quit {
                return Turn::Quit;
            }
        }
    }
    if let Some(draw) = draw {
        editor.present(draw);
    }
    if editor.moving() {
        Turn::Moving
    } else {
        Turn::Still
    }
}

/// The loop with no window: turns taken as fast as the screen would show them while
/// anything moves, and otherwise as control requests arrive.
pub fn run(
    editor: &mut Editor,
    mut draw: Option<&mut dyn Draw>,
    mut control: Option<&mut dyn Control>,
) {
    loop {
        let drawing: Option<&mut dyn Draw> = match &mut draw {
            Some(draw) => Some(&mut **draw),
            None => None,
        };
        let listening: Option<&mut dyn Control> = match &mut control {
            Some(control) => Some(&mut **control),
            None => None,
        };
        let wait = match turn(editor, [], drawing, listening) {
            Turn::Quit => return,
            Turn::Moving => Some(FRAME),
            Turn::Still => None,
        };
        match &mut control {
            Some(control) => {
                if control.wait(wait) == Reach::Closed {
                    return;
                }
            }
            None => todo!("what a session with no window and no client waits on: {wait:?}"),
        }
    }
}

/// How long a frame is shown with no screen to say: a sixtieth of a second.
pub(crate) const FRAME: Duration = Duration::from_nanos(16_666_667);
