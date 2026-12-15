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

use cadence_playback::link::ControllerEvent;
use cadence_scene::{compose, DisplayList, Image, Scene, Viewport};
use cadence_session::capability::{Audition, Read};
use cadence_session::song::document::Change;
use cadence_session::Session;
use cadence_view::input::{KeyPress, Pinch, PointerEvent, Scroll};
use cadence_wire::{Request, State};
use cadence_workspace::command::Command;
use cadence_workspace::event::Event;
use cadence_workspace::{Flow, Workspace};
use std::time::Duration;

/// One thing that happened, from any source.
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
pub struct Editor {
    session: Session,
    workspace: Workspace,
    viewport: Viewport,
    /// Laid out when asked for and dropped whenever anything may have changed.
    scene: Option<Scene>,
}

/// What a control client is told.
pub enum Reply {
    /// Every request that does something is answered with the state after it.
    State(State),
    Image(Image),
    /// The version the client named is not the recorded one.
    Stale(State),
    /// Nothing is attached that can draw.
    Undrawn,
    /// What draws could not.
    Unpainted(Unpainted),
}

impl Editor {
    pub fn new(session: Session, viewport: Viewport) -> Self {
        Self {
            workspace: Workspace::new(&session),
            session,
            viewport,
            scene: None,
        }
    }

    /// Once each time round the loop, in every mode.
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
        }
        self.workspace.tick(&self.session);
        self.scene = None;
        flow
    }

    /// Every input enters here, whatever sent it.
    pub fn offer(&mut self, input: Input) -> Flow {
        let session = &mut self.session;
        let flow = match &input {
            Input::Key(key) => self.workspace.offer(&Event::Key(key), session),
            Input::Pointer(pointer) => {
                let scene =
                    Self::laid_out(&mut self.scene, &mut self.workspace, session, self.viewport);
                let event = Event::Pointer(pointer, &scene.hits);
                self.workspace.offer(&event, session)
            }
            Input::Scroll(scroll) => {
                let scene =
                    Self::laid_out(&mut self.scene, &mut self.workspace, session, self.viewport);
                self.workspace
                    .offer(&Event::Scroll(scroll, &scene.hits), session)
            }
            Input::Pinch(pinch) => {
                let scene =
                    Self::laid_out(&mut self.scene, &mut self.workspace, session, self.viewport);
                self.workspace
                    .offer(&Event::Pinch(pinch, &scene.hits), session)
            }
            Input::Controller(event) => self.workspace.offer(&Event::Controller(event), session),
            Input::Command(command) => self.workspace.offer(&Event::Command(*command), session),
            Input::Change(change) => self.workspace.offer(&Event::Change(change), session),
        };
        self.scene = None;
        flow
    }

    /// The room there is to draw in changed.
    pub fn resize(&mut self, viewport: Viewport) {
        self.viewport = viewport;
        self.scene = None;
    }

    /// Whether anything on the screen moves with nobody touching it, so that the next
    /// frame differs from this one.
    pub fn moving(&self) -> bool {
        todo!("what moves by itself: a song playing, a meter falling, a fade in flight")
    }

    /// The scene as things stand.
    pub fn scene(&mut self) -> &Scene {
        Self::laid_out(
            &mut self.scene,
            &mut self.workspace,
            &self.session,
            self.viewport,
        )
    }

    /// Answers a control request. With nothing attached that draws, a screenshot is the
    /// only thing that cannot be done.
    pub fn handle(&mut self, request: Request, draw: Option<&mut dyn Draw>) -> (Reply, Flow) {
        let inputs = match request {
            Request::State => Vec::new(),
            Request::Keys(keys) => keys.into_iter().map(Input::Key).collect(),
            Request::Pointer(event) => vec![Input::Pointer(event)],
            Request::Scroll(scroll) => vec![Input::Scroll(scroll)],
            Request::Pinch(pinch) => vec![Input::Pinch(pinch)],
            Request::Controller(event) => vec![Input::Controller(event)],
            Request::Run(command) => vec![Input::Command(command)],
            Request::Change { expecting, change } => {
                if self.session.document().version() != expecting {
                    return (Reply::Stale(self.state()), Flow::Continue);
                }
                vec![Input::Change(change)]
            }
            Request::Screenshot => {
                let reply = match draw.map(|draw| draw.capture(&self.scene().display)) {
                    Some(Ok(image)) => Reply::Image(image),
                    Some(Err(why)) => Reply::Unpainted(why),
                    None => Reply::Undrawn,
                };
                return (reply, Flow::Continue);
            }
        };
        let mut flow = Flow::Continue;
        for input in inputs {
            if self.offer(input) == Flow::Quit {
                flow = Flow::Quit;
                break;
            }
        }
        (Reply::State(self.state()), flow)
    }

    fn state(&self) -> State {
        cadence_wire::state(&self.session, &self.workspace)
    }

    fn laid_out<'a>(
        scene: &'a mut Option<Scene>,
        workspace: &mut Workspace,
        session: &Session,
        viewport: Viewport,
    ) -> &'a Scene {
        scene.get_or_insert_with(|| {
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

/// What a window reports.
pub enum WindowEvent {
    Input(Input),
    Resized(Viewport),
    Closed,
}

/// Why a frame was not painted. What the device said of it in its own words stays
/// with whatever draws: this is the fact a client or the screen is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unpainted {
    /// There is no device to draw with, or the device or its surface was lost and none
    /// could be had in its place.
    Unavailable,
    /// The device ran out of memory.
    OutOfMemory,
    /// The device refused the frame's work.
    Refused,
    /// The device did not finish drawing in time.
    TimedOut,
    /// The frame is larger than the device draws.
    TooLarge,
}

/// Whatever draws: onto a window's surface, or into images with no window at all.
pub trait Draw {
    /// Puts a display list on the screen, where there is one.
    fn present(&mut self, display: &DisplayList) -> Result<(), Unpainted>;

    /// A display list as pixels.
    fn capture(&mut self, display: &DisplayList) -> Result<Image, Unpainted>;
}

/// One control client among those connected, as the connection names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Client(pub u64);

/// A connection to control clients. What a client sent that is not a request never
/// arrives here: the connection answers that itself.
pub trait Control {
    /// Every request received since the last call, in the order received, each with
    /// the client that asked.
    fn requests(&mut self) -> Vec<(Client, Request)>;

    /// Answers a request of a client's: one reply for each request, in the client's
    /// own order.
    fn reply(&mut self, to: Client, reply: Reply);

    /// Returns when a request has arrived or the time is up, whichever is first; with
    /// no time given, when a request has arrived.
    fn wait(&mut self, at_most: Option<Duration>);

    /// Has `wake` called each time a request arrives, on whatever thread it arrives:
    /// how a loop that waits on something else, as a window's waits on the desktop,
    /// learns that there is a request to take.
    fn on_request(&mut self, wake: Box<dyn Fn() + Send + Sync>);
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
/// drawn.
pub fn turn(
    editor: &mut Editor,
    events: impl IntoIterator<Item = WindowEvent>,
    mut draw: Option<&mut dyn Draw>,
    control: Option<&mut dyn Control>,
) -> Turn {
    if editor.tick() == Flow::Quit {
        return Turn::Quit;
    }
    for event in events {
        let flow = match event {
            WindowEvent::Input(input) => editor.offer(input),
            WindowEvent::Resized(viewport) => {
                editor.resize(viewport);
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
        if let Err(why) = draw.present(&editor.scene().display) {
            todo!("tell the user where they read it that the screen could not be drawn: {why:?}")
        }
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
            Some(control) => control.wait(wait),
            None => todo!("what a session with no window and no client waits on: {wait:?}"),
        }
    }
}

/// How long a frame is shown with no screen to say: a sixtieth of a second.
const FRAME: Duration = Duration::from_nanos(16_666_667);

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_model::arrangement::{
        self,
        lane::{Lane, LaneName},
    };
    use cadence_playback::link;
    use cadence_sound::filter_grooves::GrooveBank;
    use cadence_testkit::{arranged, Nowhere};
    use cadence_view::hit::{ScoreHit, Target};
    use cadence_workspace::lens::LensKind;

    fn twenty_lanes() -> Session {
        let base = arranged();
        let template = base.arrangement().lanes()[0].clone();
        let mut id = base.arrangement().lanes().last().expect("lane").id;
        let edits: Vec<_> = (4..=20u64)
            .map(|number| {
                id = id.next().expect("next lane id");
                arrangement::Edit::AddLane(Lane {
                    id,
                    name: LaneName::new(&format!("Lane {number}")).expect("unique lane name"),
                    ..template.clone()
                })
                .into()
            })
            .collect();
        let (near, _far) = link::open();
        Session::new(
            base.edited(edits).expect("valid arrangement"),
            GrooveBank::empty(),
            near,
            Box::new(Nowhere),
        )
    }

    #[test]
    fn resizing_taller_rebuilds_newly_exposed_lanes_in_the_same_scene() {
        let compact = Viewport {
            width: 1000.0,
            height: 360.0,
        };
        let tall = Viewport {
            width: 1000.0,
            height: 900.0,
        };
        let mut editor = Editor::new(twenty_lanes(), compact);
        editor.workspace.lay_out(&[LensKind::Score]);

        let initial_lanes = editor
            .scene()
            .hits
            .entries()
            .iter()
            .filter(|entry| matches!(entry.target, Target::Score(_, ScoreHit::Lane { .. })))
            .count();
        assert!(initial_lanes < 20);

        editor.resize(tall);
        let after_grow = editor
            .scene()
            .hits
            .entries()
            .iter()
            .filter(|entry| matches!(entry.target, Target::Score(_, ScoreHit::Lane { .. })))
            .count();
        assert_eq!(after_grow, 20);
    }
}
