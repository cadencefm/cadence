//! The Mixer lens: a strip for every rack.

use crate::command::Command;
use crate::event::{Event, Response};
use crate::lens::{Lens, Subject};
use crate::responder::{Responder, Ui};
use crate::widgets::control::Control;
use cadence_id::RackId;
use cadence_model::address::Address;
use cadence_session::capability::{Adjust, Audition, Author, Perform, Read};
use cadence_sound::mixer::{MixerParam, Rack, StripParam, StripRef};
use cadence_view::hit::Target;
use cadence_view::input::Phase;
use cadence_view::layout::{column, label, meter, row, Extent, Node, Space};

crate::authority! {
    /// The Mixer puts a hand on levels, edits routing, mutes and solos, and sounds a
    /// rack. It cannot move the transport, open a song or step through history.
    pub MixerSession: Adjust + Author + Perform + Audition
}

#[derive(Default)]
pub struct MixerLens {
    levels: Control,
}

fn gain(rack: RackId) -> Address {
    let strip = StripRef::Rack(rack);
    let param = StripParam::Gain;
    Address::Mixer(MixerParam::Strip { strip, param })
}

/// The rack whose control a press landed on.
fn pressed(event: &Event<'_>) -> Option<RackId> {
    let Event::Pointer(pointer, hits) = *event else {
        return None;
    };
    if pointer.phase != Phase::Press {
        return None;
    }
    match hits.at(pointer.at)?.target {
        Target::Control(_, hit) => match hit.address {
            Address::Mixer(MixerParam::Strip { strip, .. }) => strip.rack(),
            _ => None,
        },
        _ => None,
    }
}

impl Responder for MixerLens {
    type Session = dyn MixerSession;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response {
        if let Some(rack) = pressed(event) {
            ui.subject.rack = Some(rack);
        }
        if self.levels.respond(event, session, ui) == Response::Consumed {
            return Response::Consumed;
        }
        match (*event, ui.subject.rack) {
            (Event::Command(Command::Mute), Some(rack)) => {
                let strip = StripRef::Rack(rack);
                let muted = session.flags().strip_muted(strip);
                session.mute(strip, !muted);
                Response::Consumed
            }
            _ => Response::Pass,
        }
    }
}

fn strip_level(_rack: RackId, _session: &dyn Read) -> f32 {
    todo!("each strip's level, once telemetry carries it")
}

impl MixerLens {
    /// One strip: a name, a level and a meter. When the tile is short the meter goes
    /// first, then the name; the level stays.
    fn strip(&self, rack: &Rack, session: &dyn Read) -> Node {
        let level = self.levels.view(gain(rack.id()), session);
        let parts = vec![
            label(rack.name().as_str()).shed(1),
            level.fill(1),
            meter(strip_level(rack.id(), session)).shed(0),
        ];
        column(Space::Xs, parts).fixed(Extent::Strip)
    }
}

impl Lens for MixerLens {
    fn view(&self, session: &dyn Read, subject: &Subject) -> Node {
        let racks = session.document().project().mixer().racks().iter();
        let strip = |rack: &Rack| {
            let selected = subject.rack == Some(rack.id());
            self.strip(rack, session).selected(selected)
        };
        row(Space::Sm, racks.map(strip).collect()).padded(Space::Md)
    }

    fn controls(&self, subject: &Subject) -> Vec<Address> {
        subject.rack.map(gain).into_iter().collect()
    }
}
