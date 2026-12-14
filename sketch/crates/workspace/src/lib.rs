//! The editor without a screen: tiles and the lenses in them, overlays, the
//! shared selection, the command catalog and every word the user reads. It
//! exists in every mode; headless means only that nothing draws it.
//!
//! Input is offered to a chain of responders. Each one consumes the event or
//! passes it on, and one that accepts it acts on the session directly.

pub mod command;
pub mod event;
pub mod lens;
pub mod lenses;
pub mod overlays;
pub mod widgets;

use cadence_model::{ParamRef, Project};
use cadence_playback::MidiEvent;
use cadence_session::capability::{
    Adjust, Audition, Author, Conduct, Files, Meaning, Read, Rewind, Surface,
};
use cadence_session::song::document::{DocumentId, Rejected};
use cadence_session::Session;
use cadence_view::frame::{Appearance, Chrome, Frame, Measured, TileId};
use cadence_view::hit::{ChromeHit, Target};
use cadence_view::input::Phase;
use cadence_view::layout::{row, tile, Space};

use command::Command;
use event::{Event, Response};
use lens::{Lens, Responder, Subject, Ui};
use lenses::mixer::MixerLens;
use lenses::output::OutputLens;
use lenses::score::ScoreLens;
use overlays::presets::PresetBrowser;

/// Whether the editor carries on after an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Quit,
}

/// The one line of feedback. Every refusal is worded here.
#[derive(Default)]
pub struct Status {
    line: Option<String>,
}

impl Status {
    pub fn say(&mut self, text: impl Into<String>) {
        self.line = Some(text.into());
    }

    pub fn refuse(&mut self, why: &Rejected) {
        self.say(match why {
            Rejected::Stale => "The song changed underneath this edit",
            Rejected::Invalid(_) => "The song cannot take that edit",
        });
    }
}

impl Subject {
    /// Keep only what still exists. After an undo, a redo or a new song the
    /// selection is whatever of it survived.
    fn retain(&mut self, project: &Project) {
        self.placement = self.placement.filter(|&id| project.has_placement(id));
        self.rack = self.rack.filter(|&id| project.has_rack(id));
    }
}

/// A tile holds exactly one lens, and the lens holds its own state.
enum AnyLens {
    Score(ScoreLens),
    Mixer(MixerLens),
    Output(OutputLens),
}

struct Pane {
    id: TileId,
    lens: AnyLens,
}

enum AnyOverlay {
    Presets(PresetBrowser),
}

pub struct Workspace {
    panes: Vec<Pane>,
    focused: TileId,
    /// Open overlays, innermost last. The innermost sees every event first.
    overlays: Vec<AnyOverlay>,
    /// A tile in the middle of a gesture. It sees every event before the
    /// tile the event is aimed at.
    holding: Option<TileId>,
    subject: Subject,
    status: Status,
    document: DocumentId,
    measured: Measured,
}

impl Workspace {
    pub fn new(session: &Session) -> Self {
        let pane = |id, lens| Pane {
            id: TileId(id),
            lens,
        };
        Self {
            panes: vec![
                pane(1, AnyLens::Score(ScoreLens::default())),
                pane(2, AnyLens::Mixer(MixerLens::default())),
                pane(3, AnyLens::Output(OutputLens)),
            ],
            focused: TileId(1),
            overlays: Vec::new(),
            holding: None,
            subject: Subject::default(),
            status: Status::default(),
            document: session.document().id(),
            measured: Measured::default(),
        }
    }

    /// Offer one event to the chain: the innermost overlay, a tile that is
    /// holding, the tile the event is aimed at, then the workspace itself.
    /// A key nobody wanted goes round again as the command it is bound to.
    pub fn offer(&mut self, event: &Event<'_>, session: &mut Session) -> Flow {
        if self.head(event, session) == Response::Consumed {
            return Flow::Continue;
        }
        if let Some(tile) = self.aim(event) {
            if matches!(event, Event::Pointer(pointer, _) if pointer.phase == Phase::Press) {
                self.focused = tile;
            }
            if self.holding != Some(tile) && self.tile(tile, event, session) == Response::Consumed {
                return Flow::Continue;
            }
        }
        match (self.own(event, session), event) {
            ((Response::Consumed, flow), _) => flow,
            ((Response::Pass, _), Event::Key(key)) => match command::bound(key) {
                Some(command) => self.offer(&Event::Command(command), session),
                None => Flow::Continue,
            },
            ((Response::Pass, _), _) => Flow::Continue,
        }
    }

    /// Runs after the session's own tick: notice a new song, and drop a
    /// selection whose subject no longer exists.
    pub fn tick(&mut self, session: &Session) {
        let document = session.document();
        if document.id() != self.document {
            self.document = document.id();
            self.overlays.clear();
            self.holding = None;
        }
        self.subject.retain(document.project());
    }

    pub fn fit(&mut self, measured: Measured) {
        self.measured = measured;
    }

    /// Reading only. Building a frame never changes the session or the
    /// workspace. Each lens and overlay says what it shows; this collects
    /// them in painter's order.
    pub fn frame(&self, session: &Session) -> Frame {
        let tiles = self.panes.iter().map(|pane| {
            let view = match &pane.lens {
                AnyLens::Score(lens) => lens.view(session, &self.subject),
                AnyLens::Mixer(lens) => lens.view(session, &self.subject),
                AnyLens::Output(lens) => lens.view(session, &self.subject),
            };
            tile(pane.id, view)
        });
        Frame {
            appearance: Appearance {
                ui_scale: 1.0,
                light: false,
            },
            chrome: Chrome {
                playing: session.transport().playing,
                status: self.status.line.clone(),
            },
            root: row(Space::Xs, tiles.collect()),
            overlays: self
                .overlays
                .iter()
                .map(|overlay| match overlay {
                    AnyOverlay::Presets(browser) => browser.view(),
                })
                .collect(),
            focused: self.focused,
        }
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn status(&self) -> Option<&str> {
        self.status.line.as_deref()
    }

    /// Whether a responder is at the head of the chain.
    pub fn held(&self) -> bool {
        self.holding.is_some() || !self.overlays.is_empty()
    }

    fn head(&mut self, event: &Event<'_>, session: &mut Session) -> Response {
        if let Some(mut overlay) = self.overlays.pop() {
            let mut holding = true;
            let mut ui = Ui::new(&mut self.subject, &mut self.status, &mut holding);
            let response = match &mut overlay {
                AnyOverlay::Presets(browser) => browser.respond(event, session, &mut ui),
            };
            if holding {
                self.overlays.push(overlay);
            }
            if response == Response::Consumed {
                return response;
            }
        }
        match self.holding {
            Some(tile) => self.tile(tile, event, session),
            None => Response::Pass,
        }
    }

    /// The tile a pointer event lands on; the focused tile for everything else.
    fn aim(&self, event: &Event<'_>) -> Option<TileId> {
        match event {
            Event::Pointer(pointer, hits) => {
                hits.at(pointer.at).and_then(|entry| entry.target.tile())
            }
            _ => Some(self.focused),
        }
    }

    fn tile(&mut self, id: TileId, event: &Event<'_>, session: &mut Session) -> Response {
        let mut holding = self.holding == Some(id);
        let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) else {
            return Response::Pass;
        };
        let mut ui = Ui::new(&mut self.subject, &mut self.status, &mut holding);
        let response = match &mut pane.lens {
            AnyLens::Score(lens) => lens.respond(event, session, &mut ui),
            AnyLens::Mixer(lens) => lens.respond(event, session, &mut ui),
            AnyLens::Output(lens) => lens.respond(event, session, &mut ui),
        };
        if holding {
            self.holding = Some(id);
        } else if self.holding == Some(id) {
            self.holding = None;
        }
        response
    }

    /// The end of the chain: what belongs to no tile and no overlay.
    fn own(&mut self, event: &Event<'_>, session: &mut Session) -> (Response, Flow) {
        let mut flow = Flow::Continue;
        let response = match *event {
            Event::Pointer(pointer, hits) if pointer.phase == Phase::Press => {
                match hits.at(pointer.at).map(|entry| entry.target) {
                    Some(Target::Chrome(ChromeHit::Play)) => {
                        return self.own(&Event::Command(Command::PlayOrStop), session)
                    }
                    _ => Response::Pass,
                }
            }
            Event::Command(command) => {
                flow = self.run(command, session);
                Response::Consumed
            }
            Event::Change(change) => {
                if let Err(why) = session.commit(change.clone()) {
                    self.status.refuse(&why);
                }
                Response::Consumed
            }
            Event::Midi(midi) => self.controller(midi, session),
            Event::Key(_) | Event::Pointer(..) => Response::Pass,
        };
        (response, flow)
    }

    fn run(&mut self, command: Command, session: &mut Session) -> Flow {
        match command {
            Command::PlayOrStop => {
                if session.transport().playing {
                    session.stop();
                } else {
                    session.play();
                }
            }
            Command::Undo => match session.undo() {
                Some(_) => self.status.say("Undid one change"),
                None => self.status.say("Nothing to undo"),
            },
            Command::Redo => match session.redo() {
                Some(_) => self.status.say("Redid one change"),
                None => self.status.say("Nothing to redo"),
            },
            Command::Save => match session.save() {
                Ok(()) => self.status.say("Saved"),
                Err(_) => self.status.say("Could not save"),
            },
            Command::BrowsePresets => match self.subject.rack {
                Some(rack) => match PresetBrowser::open(rack, session) {
                    Ok(browser) => self.overlays.push(AnyOverlay::Presets(browser)),
                    Err(why) => self.status.refuse(&why),
                },
                None => self.status.say("Select a rack first"),
            },
            // No lens took it: there was nothing for it to act on.
            Command::Launch | Command::Mute => self.status.say("Nothing selected"),
            Command::Quit => return Flow::Quit,
        }
        Flow::Continue
    }

    /// A controller message nobody ahead claimed. The session says what it
    /// means; a knob that follows focus lands on the focused lens's controls.
    fn controller(&mut self, midi: &MidiEvent, session: &mut Session) -> Response {
        let (param, normalized) = match session.meaning(midi) {
            Meaning::Param { param, normalized } => (param, normalized),
            Meaning::Focused { slot, normalized } => match self.controls().get(usize::from(slot)) {
                Some(&param) => (param, normalized),
                None => return Response::Pass,
            },
            Meaning::Note { note, .. } => match self.subject.rack {
                Some(rack) => {
                    session.audition(rack, note);
                    return Response::Consumed;
                }
                None => return Response::Pass,
            },
            Meaning::Unmapped => return Response::Pass,
        };
        if let Err(why) = session.set(param, normalized) {
            self.status.refuse(&why);
        }
        Response::Consumed
    }

    fn controls(&self) -> Vec<ParamRef> {
        match self.panes.iter().find(|pane| pane.id == self.focused) {
            Some(pane) => match &pane.lens {
                AnyLens::Score(lens) => lens.controls(&self.subject),
                AnyLens::Mixer(lens) => lens.controls(&self.subject),
                AnyLens::Output(lens) => lens.controls(&self.subject),
            },
            None => Vec::new(),
        }
    }
}
