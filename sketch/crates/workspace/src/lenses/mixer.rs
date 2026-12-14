//! The Mixer lens: one strip per rack.

use cadence_model::{ParamRef, RackId};
use cadence_session::capability::{Adjust, Audition, Author, Perform, Read};
use cadence_view::hit::Target;
use cadence_view::input::Phase;
use cadence_view::layout::{column, label, meter, row, Extent, Node, Space};

use crate::command::Command;
use crate::event::{Event, Response};
use crate::lens::{Lens, Responder, Subject, Ui};
use crate::widgets::control::Control;

/// The Mixer puts a hand on levels, edits routing, mutes and solos, and
/// auditions a rack. It cannot move the transport.
pub trait MixerSession: Adjust + Author + Perform + Audition {}
impl<T: Adjust + Author + Perform + Audition + ?Sized> MixerSession for T {}

#[derive(Default)]
pub struct MixerLens {
    levels: Control,
}

impl Responder for MixerLens {
    type Session = dyn MixerSession;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response {
        if let Some(ParamRef::RackGain(rack)) = pressed_control(event) {
            ui.subject.rack = Some(rack);
        }
        if self.levels.respond(event, session, ui) == Response::Consumed {
            return Response::Consumed;
        }
        match (*event, ui.subject.rack) {
            (Event::Command(Command::Mute), Some(rack)) => {
                session.set_muted(rack, true);
                Response::Consumed
            }
            _ => Response::Pass,
        }
    }
}

impl MixerLens {
    /// One strip: a name, a level and a meter. When the tile is short the
    /// meter goes first, then the name; the level stays.
    fn strip(&self, rack: RackId, session: &dyn Read) -> Node {
        let level = self.levels.view(ParamRef::RackGain(rack), session);
        column(
            Space::Xs,
            vec![
                label(format!("Rack {}", rack.0)).shed(1),
                level.fill(1),
                meter(0.0).shed(0),
            ],
        )
        .fixed(Extent::Strip)
    }
}

fn pressed_control(event: &Event<'_>) -> Option<ParamRef> {
    match *event {
        Event::Pointer(pointer, hits) if pointer.phase == Phase::Press => {
            match hits.at(pointer.at)?.target {
                Target::Control(_, hit) => Some(hit.param),
                _ => None,
            }
        }
        _ => None,
    }
}

impl Lens for MixerLens {
    fn view(&self, session: &dyn Read, subject: &Subject) -> Node {
        let racks = session.document().project().racks().into_iter();
        row(
            Space::Sm,
            racks
                .map(|rack| {
                    self.strip(rack, session)
                        .selected(subject.rack == Some(rack))
                })
                .collect(),
        )
        .padded(Space::Md)
    }

    fn controls(&self, subject: &Subject) -> Vec<ParamRef> {
        subject.rack.map(ParamRef::RackGain).into_iter().collect()
    }
}
