//! The one driver.
//!
//! A window, a controller and a control client are sources of input, and whatever
//! draws is a reader of the scene. The loop does not know which are attached: with no
//! window it is headless, with no control client it is a plain desktop session, and
//! with both a client drives the editor the user is watching. Nothing else differs
//! between the modes, and nothing here knows what a graphics device is.

use cadence_playback::link::ControllerEvent;
use cadence_scene::{compose, DisplayList, Image, Scene, Viewport};
use cadence_session::capability::{Audition, Read};
use cadence_session::song::document::Change;
use cadence_session::Session;
use cadence_view::input::{KeyPress, PointerEvent};
use cadence_wire::{Request, State};
use cadence_workspace::command::Command;
use cadence_workspace::event::Event;
use cadence_workspace::{Flow, Workspace};

/// One thing that happened, from any source.
pub enum Input {
    Key(KeyPress),
    Pointer(PointerEvent),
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
    /// What draws could not, for the reason given.
    Unpainted(String),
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
                    Self::laid_out(&mut self.scene, &self.workspace, session, self.viewport);
                let event = Event::Pointer(pointer, &scene.hits);
                self.workspace.offer(&event, session)
            }
            Input::Controller(event) => self.workspace.offer(&Event::Controller(event), session),
            Input::Command(command) => self.workspace.offer(&Event::Command(*command), session),
            Input::Change(change) => self.workspace.offer(&Event::Change(change), session),
        };
        self.scene = None;
        flow
    }

    /// The scene as things stand.
    pub fn scene(&mut self) -> &Scene {
        let scene = Self::laid_out(
            &mut self.scene,
            &self.workspace,
            &self.session,
            self.viewport,
        );
        self.workspace.fit(&scene.scrolled);
        scene
    }

    /// Answers a control request. With nothing attached that draws, a screenshot is the
    /// only thing that cannot be done.
    pub fn handle(&mut self, request: Request, draw: Option<&mut dyn Draw>) -> (Reply, Flow) {
        let inputs = match request {
            Request::State => Vec::new(),
            Request::Keys(keys) => keys.into_iter().map(Input::Key).collect(),
            Request::Pointer(event) => vec![Input::Pointer(event)],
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
                    Some(Err(why)) => Reply::Unpainted(why.to_string()),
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
        workspace: &Workspace,
        session: &Session,
        viewport: Viewport,
    ) -> &'a Scene {
        scene.get_or_insert_with(|| compose(&workspace.frame(session), viewport))
    }
}

/// What a window reports.
pub enum WindowEvent {
    Input(Input),
    Resized(Viewport),
    Closed,
}

/// A window on the user's screen, as a source of input.
pub trait Window {
    /// Everything that happened to it since the last call.
    fn events(&mut self) -> Vec<WindowEvent>;
}

/// Why whatever draws could not, in its own words.
pub type Failure = Box<dyn std::error::Error + Send + Sync>;

/// Whatever draws: onto a window's surface, or into images with no window at all.
pub trait Draw {
    /// Puts a display list on the screen, where there is one.
    fn present(&mut self, display: &DisplayList) -> Result<(), Failure>;

    /// A display list as pixels.
    fn capture(&mut self, display: &DisplayList) -> Result<Image, Failure>;
}

/// A connection to control clients.
pub trait Control {
    /// Every request received since the last call.
    fn requests(&mut self) -> Vec<Request>;
    fn reply(&mut self, reply: Reply);
}

/// The loop, with whatever is attached.
pub fn run(
    editor: &mut Editor,
    mut window: Option<&mut dyn Window>,
    mut draw: Option<&mut dyn Draw>,
    mut control: Option<&mut dyn Control>,
) {
    loop {
        if editor.tick() == Flow::Quit {
            return;
        }
        if let Some(window) = &mut window {
            for event in window.events() {
                let flow = match event {
                    WindowEvent::Input(input) => editor.offer(input),
                    WindowEvent::Resized(viewport) => {
                        editor.viewport = viewport;
                        Flow::Continue
                    }
                    WindowEvent::Closed => editor.offer(Input::Command(Command::Quit)),
                };
                if flow == Flow::Quit {
                    return;
                }
            }
        }
        if let Some(control) = &mut control {
            for request in control.requests() {
                let drawing: Option<&mut dyn Draw> = match &mut draw {
                    Some(draw) => Some(&mut **draw),
                    None => None,
                };
                let (reply, flow) = editor.handle(request, drawing);
                control.reply(reply);
                if flow == Flow::Quit {
                    return;
                }
            }
        }
        if let Some(draw) = &mut draw {
            if let Err(why) = draw.present(&editor.scene().display) {
                todo!("tell the user where they read it that the screen could not be drawn: {why}")
            }
        }
    }
}
