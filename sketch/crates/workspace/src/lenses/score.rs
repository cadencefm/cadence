//! The Score lens: placements on the timeline.

use cadence_model::{Edit, ParamRef, PlacementId, Scope};
use cadence_playback::SongPosition;
use cadence_session::capability::{Audition, Author, Conduct, Perform, Read};
use cadence_session::song::document::{Change, Trial};
use cadence_view::frame::ScoreCanvas;
use cadence_view::hit::{HitMap, ScoreHit, Target};
use cadence_view::input::{Phase, PointerEvent, ESCAPE};
use cadence_view::layout::{score, Node};

use crate::command::Command;
use crate::event::{Event, Response};
use crate::lens::{Lens, Responder, Subject, Ui};

/// The Score lens edits the song, launches placements, auditions them and
/// moves the playhead. It cannot open or save a song, step through history,
/// touch a device or reach another lens.
pub trait ScoreSession: Author + Perform + Audition + Conduct {}
impl<T: Author + Perform + Audition + Conduct + ?Sized> ScoreSession for T {}

#[derive(Default)]
pub struct ScoreLens {
    first_step: u32,
    drag: Option<Drag>,
}

/// A placement being dragged. The move is a trial until the button comes up.
struct Drag {
    trial: Trial,
    placement: PlacementId,
    origin_step: u32,
    pressed_x: f32,
    points_per_step: f32,
}

impl Responder for ScoreLens {
    type Session = dyn ScoreSession;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response {
        match self.drag.take() {
            Some(drag) => self.dragging(drag, event, session, ui),
            None => self.resting(event, session, ui),
        }
    }
}

impl ScoreLens {
    fn resting(
        &mut self,
        event: &Event<'_>,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        match *event {
            Event::Pointer(pointer, hits) if pointer.phase == Phase::Press => {
                self.press(pointer, hits, session, ui)
            }
            Event::Command(Command::Launch) => match ui.subject.placement {
                Some(placement) => {
                    session.launch(placement);
                    Response::Consumed
                }
                None => Response::Pass,
            },
            _ => Response::Pass,
        }
    }

    fn press(
        &mut self,
        pointer: &PointerEvent,
        hits: &HitMap,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        let Some(Target::Score(_, hit)) = hits.at(pointer.at).map(|entry| entry.target) else {
            return Response::Pass;
        };
        match hit {
            ScoreHit::Placement {
                placement,
                start_step,
                points_per_step,
            } => {
                let placement = PlacementId(placement);
                ui.subject.placement = Some(placement);
                self.drag = Some(Drag {
                    trial: session.open_trial(),
                    placement,
                    origin_step: start_step,
                    pressed_x: pointer.at.x,
                    points_per_step,
                });
                ui.hold();
            }
            ScoreHit::Ruler { points_per_step } => {
                let step = self.first_step + (pointer.at.x / points_per_step) as u32;
                session.seek(SongPosition { step });
            }
        }
        Response::Consumed
    }

    /// Mid-drag this lens is at the head of the chain. It keeps the pointer
    /// and `Esc`. Everything else carries on as if no drag were in flight:
    /// the song takes it beneath the trial.
    fn dragging(
        &mut self,
        drag: Drag,
        event: &Event<'_>,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        match *event {
            Event::Pointer(pointer, _) => match pointer.phase {
                Phase::Move => {
                    let travelled =
                        ((pointer.at.x - drag.pressed_x) / drag.points_per_step).round();
                    let start_step = (drag.origin_step as f32 + travelled).max(0.0) as u32;
                    let moved = Change {
                        edits: vec![Edit::MovePlacement {
                            placement: drag.placement,
                            start_step,
                        }],
                        scope: Scope::Source,
                    };
                    match session.propose(&drag.trial, moved) {
                        Ok(()) => self.drag = Some(drag),
                        Err(why) => {
                            ui.status.refuse(&why);
                            session.cancel(drag.trial);
                            ui.release();
                        }
                    }
                }
                Phase::Release => {
                    match session.keep(drag.trial) {
                        Ok(Some(_)) => ui.status.say("Moved placement"),
                        Ok(None) => {}
                        Err(why) => ui.status.refuse(&why),
                    }
                    ui.release();
                }
                Phase::Cancel => {
                    session.cancel(drag.trial);
                    ui.release();
                }
                Phase::Press => self.drag = Some(drag),
            },
            Event::Key(key) if key.key == ESCAPE => {
                session.cancel(drag.trial);
                ui.release();
            }
            _ => {
                self.drag = Some(drag);
                return self.resting(event, session, ui);
            }
        }
        Response::Consumed
    }
}

impl Lens for ScoreLens {
    fn view(&self, _session: &dyn Read, _subject: &Subject) -> Node {
        score(ScoreCanvas {
            placements: Vec::new(),
            steps_per_screen: 64.0,
        })
    }

    fn controls(&self, _subject: &Subject) -> Vec<ParamRef> {
        Vec::new()
    }
}
