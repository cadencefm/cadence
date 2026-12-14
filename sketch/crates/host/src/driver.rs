//! The one driver. A window, a controller and a control client are three
//! sources of input and two readers of the same scene; the loop does not
//! know which are attached.

use cadence_gpu::{Image, Renderer};
use cadence_playback::MidiEvent;
use cadence_scene::{compose, Scene, Viewport};
use cadence_session::capability::Read;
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
    Midi(MidiEvent),
    Command(Command),
    Change(Change),
}

pub struct Editor {
    session: Session,
    workspace: Workspace,
    viewport: Viewport,
    /// Laid out on demand and dropped whenever anything may have changed.
    scene: Option<Scene>,
}

pub enum Reply {
    /// Every request that does something is answered with the state after it.
    State(State),
    Image(Image),
    /// The version the client named is not the recorded one.
    Stale(State),
    NoRenderer,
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

    /// Once per iteration of the loop, in every mode.
    pub fn tick(&mut self) -> Flow {
        self.session.tick();
        let mut flow = Flow::Continue;
        for midi in self.session.midi_in() {
            if self.offer(Input::Midi(midi)) == Flow::Quit {
                flow = Flow::Quit;
            }
        }
        self.workspace.tick(&self.session);
        self.scene = None;
        flow
    }

    /// Every input enters here, whatever sent it.
    pub fn offer(&mut self, input: Input) -> Flow {
        let flow = match &input {
            Input::Key(key) => self.workspace.offer(&Event::Key(key), &mut self.session),
            Input::Pointer(pointer) => {
                let hits = &Self::laid_out(
                    &mut self.scene,
                    &self.workspace,
                    &self.session,
                    self.viewport,
                )
                .hits;
                self.workspace
                    .offer(&Event::Pointer(pointer, hits), &mut self.session)
            }
            Input::Midi(midi) => self.workspace.offer(&Event::Midi(midi), &mut self.session),
            Input::Command(command) => self
                .workspace
                .offer(&Event::Command(*command), &mut self.session),
            Input::Change(change) => self
                .workspace
                .offer(&Event::Change(change), &mut self.session),
        };
        self.scene = None;
        flow
    }

    pub fn scene(&mut self) -> &Scene {
        let scene = Self::laid_out(
            &mut self.scene,
            &self.workspace,
            &self.session,
            self.viewport,
        );
        self.workspace.fit(scene.measured);
        scene
    }

    /// A control request. `renderer` is absent when the build has no GPU;
    /// a screenshot is the only thing such a build cannot do.
    pub fn handle(&mut self, request: Request, renderer: Option<&mut Renderer>) -> (Reply, Flow) {
        let inputs = match request {
            Request::State => Vec::new(),
            Request::Keys(keys) => keys.into_iter().map(Input::Key).collect(),
            Request::Pointer(event) => vec![Input::Pointer(event)],
            Request::Midi(event) => vec![Input::Midi(event)],
            Request::Run(command) => vec![Input::Command(command)],
            Request::Change { expecting, change } => {
                if self.session.document().version() != expecting {
                    return (Reply::Stale(self.state()), Flow::Continue);
                }
                vec![Input::Change(change)]
            }
            Request::Screenshot => {
                let reply = match renderer {
                    Some(renderer) => Reply::Image(renderer.capture(&self.scene().display)),
                    None => Reply::NoRenderer,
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

/// What a window reports. A control connection reports requests instead.
pub enum WindowEvent {
    Input(Input),
    Resized(Viewport),
    Closed,
}

pub trait Window {
    fn events(&mut self) -> Vec<WindowEvent>;
}

pub trait Control {
    fn requests(&mut self) -> Vec<Request>;
    fn reply(&mut self, reply: Reply);
}

/// The loop. With no window it is headless; with no control client it is a
/// plain desktop session; with both, an agent drives the editor the user is
/// watching. Nothing else differs between the modes.
pub fn run(
    editor: &mut Editor,
    mut window: Option<(&mut dyn Window, &mut Renderer)>,
    mut control: Option<&mut dyn Control>,
) {
    loop {
        if editor.tick() == Flow::Quit {
            return;
        }
        if let Some((window, _)) = &mut window {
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
                let renderer = window.as_mut().map(|(_, renderer)| &mut **renderer);
                let (reply, flow) = editor.handle(request, renderer);
                control.reply(reply);
                if flow == Flow::Quit {
                    return;
                }
            }
        }
        if let Some((_, renderer)) = &mut window {
            renderer.present(&editor.scene().display);
        }
    }
}
