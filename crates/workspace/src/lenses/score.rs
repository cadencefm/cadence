//! The Score lens: the song laid out in time.

use crate::command::Command;
use crate::event::{Event, Response};
use crate::lens::{Lens, Subject};
use crate::responder::{Responder, Ui};
use cadence_id::{ItemId, LaneId};
use cadence_model::address::Address;
use cadence_model::arrangement::{self, item, lane::Launch};
use cadence_session::capability::{Audition, Author, Conduct, Perform, Read};
use cadence_session::song::document::{Change, Trial};
use cadence_view::hit::{HitMap, ScoreHit, Target};
use cadence_view::input::{Phase, PointerEvent, ESCAPE};
use cadence_view::layout::Node;

crate::authority! {
    /// The Score edits the song, launches items, sounds them and moves the playhead.
    /// It cannot open or save a song, step through history or touch a device.
    pub ScoreSession: Author + Perform + Audition + Conduct
}

#[derive(Default)]
pub struct ScoreLens {
    /// The step of the song at the left edge.
    first_step: u32,
    drag: Option<Drag>,
}

/// An item being dragged along its lane. The move is a trial until the button comes
/// up.
struct Drag {
    trial: Trial,
    item: ItemId,
    lane: LaneId,
    length: u32,
    origin_step: i32,
    pressed_x: f32,
    points_per_step: f32,
}

impl Drag {
    /// The change that has the item start where the pointer has carried it.
    fn moved(&self, pointer: &PointerEvent) -> Change {
        let travelled = ((pointer.at.x - self.pressed_x) / self.points_per_step).round();
        let place = item::Edit::Place {
            lane: self.lane,
            start: self.origin_step.saturating_add(travelled as i32),
            length: self.length,
        };
        let edit = arrangement::Edit::Item {
            item: self.item,
            edit: place,
        };
        Change::of([edit.into()])
    }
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
        match (*event, ui.subject.item) {
            (Event::Pointer(pointer, hits), _) if pointer.phase == Phase::Press => {
                self.press(pointer, hits, session, ui)
            }
            (Event::Command(Command::Launch), Some(item)) => {
                let arrangement = session.document().project().arrangement();
                let launch = arrangement.item(item).and_then(|(_, item)| {
                    let play = item.play()?;
                    Some((item.lane(), Launch::of(play.node)))
                });
                match launch {
                    Some((lane, launch)) => session.launch(lane, launch),
                    None => ui.status.say("Nothing there to launch"),
                }
                Response::Consumed
            }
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
            ScoreHit::Item {
                item,
                start_step: _,
                points_per_step,
            } => {
                let arrangement = session.document().project().arrangement();
                let Some((_, written)) = arrangement.item(item) else {
                    return Response::Pass;
                };
                let (lane, length, origin_step) =
                    (written.lane(), written.length(), written.start());
                ui.subject.item = Some(item);
                self.drag = Some(Drag {
                    trial: session.open_trial(),
                    item,
                    lane,
                    length,
                    origin_step,
                    pressed_x: pointer.at.x,
                    points_per_step,
                });
                ui.hold();
            }
            ScoreHit::Ruler { points_per_step } => {
                let across = (pointer.at.x / points_per_step).max(0.0) as u32;
                session.seek(self.first_step.saturating_add(across));
            }
        }
        Response::Consumed
    }

    /// In the middle of a drag this lens is at the head of the chain. It keeps the
    /// pointer and `Esc`. Everything else carries on as if no drag were in flight: the
    /// song takes it beneath the trial.
    fn dragging(
        &mut self,
        drag: Drag,
        event: &Event<'_>,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        match *event {
            Event::Pointer(pointer, _) => match pointer.phase {
                Phase::Move => match session.propose(&drag.trial, drag.moved(pointer)) {
                    Ok(()) => self.drag = Some(drag),
                    Err(why) => {
                        ui.status.refuse(&why);
                        session.cancel(drag.trial);
                        ui.release();
                    }
                },
                Phase::Release => {
                    match session.keep(drag.trial) {
                        Ok(Some(_)) => ui.status.say("Moved item"),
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
            Event::Key(_) | Event::Controller(_) | Event::Command(_) | Event::Change(_) => {
                self.drag = Some(drag);
                return self.resting(event, session, ui);
            }
        }
        Response::Consumed
    }
}

impl Lens for ScoreLens {
    fn view(&self, session: &dyn Read, _subject: &Subject) -> Node {
        let _ = (session.document(), self.first_step);
        todo!("the song's lay as lanes and items on the timeline")
    }

    fn controls(&self, _subject: &Subject) -> Vec<Address> {
        Vec::new()
    }
}
