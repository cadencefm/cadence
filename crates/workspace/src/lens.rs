//! What every lens provides, the kinds of lens there are, and what they share.

use crate::event::{Event, Response};
use crate::lenses::mixer::MixerLens;
use crate::lenses::output::OutputLens;
use crate::lenses::score::ScoreLens;
use crate::responder::{Grant, Responder, Ui};
use cadence_id::{ItemId, RackId};
use cadence_model::address::Address;
use cadence_model::project::Project;
use cadence_session::capability::Read;
use cadence_session::Session;
use cadence_view::frame::Scrolled;
use cadence_view::layout::Node;

/// A view of the song that fills one tile.
pub trait Lens: Responder {
    /// What the lens shows and how it is arranged, composed from its widgets. Reading
    /// only: building a view changes neither the session nor the lens.
    fn view(&self, session: &dyn Read, subject: &Subject) -> Node;

    /// The controls a knob that follows focus addresses, in order.
    fn controls(&self, subject: &Subject) -> Vec<Address>;

    /// Takes in what this lens's scrolls found room for when the frame was last laid
    /// out. Returns whether what was just shown reached outside what the lens built in
    /// full, so the frame needs laying out once more.
    fn fit(&mut self, _scrolled: &[Scrolled]) -> bool {
        false
    }
}

/// Every kind of lens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LensKind {
    /// The song laid out in time: lanes, items, sections.
    Score,
    /// Every definition the song holds.
    Bank,
    /// One piece of material and the stages it passes through.
    Material,
    /// What sounds now, around the playhead.
    Orbit,
    /// One sample and its markers.
    Sample,
    /// A strip for every rack, and the master.
    Mixer,
    /// What leaves the master.
    Output,
    /// A recorded take and what it changed.
    Take,
    /// How material, lanes and racks feed one another.
    Graph,
    /// Controllers and what they are mapped to.
    Midi,
    /// The song's macros and what each turns.
    Macros,
    /// One rack from the inside: its instrument's zones, modules and cables.
    Rack,
    /// One effect of a strip.
    Effect,
}

impl LensKind {
    pub const ALL: [Self; 13] = [
        Self::Score,
        Self::Bank,
        Self::Material,
        Self::Orbit,
        Self::Sample,
        Self::Mixer,
        Self::Output,
        Self::Take,
        Self::Graph,
        Self::Midi,
        Self::Macros,
        Self::Rack,
        Self::Effect,
    ];

    /// The one name the lens goes by wherever the user reads it.
    pub const fn label(self) -> &'static str {
        self.names().1
    }

    /// Its name in the control protocol, which does not change when its label does.
    pub const fn name(self) -> &'static str {
        self.names().0
    }

    /// The kind of lens with this name in the control protocol.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Its name and its label.
    const fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Score => ("score", "Score"),
            Self::Bank => ("bank", "Bank"),
            Self::Material => ("material", "Material"),
            Self::Orbit => ("orbit", "Orbit"),
            Self::Sample => ("sample", "Sample"),
            Self::Mixer => ("mixer", "Mixer"),
            Self::Output => ("output", "Output"),
            Self::Take => ("take", "Take"),
            Self::Graph => ("graph", "Graph"),
            Self::Midi => ("midi", "MIDI"),
            Self::Macros => ("macros", "Macros"),
            Self::Rack => ("rack", "Rack"),
            Self::Effect => ("effect", "Effect"),
        }
    }
}

/// What the user is working on. There is one in a workspace: tiles that follow read
/// it, and a lens changes it when the user selects something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Subject {
    pub item: Option<ItemId>,
    pub rack: Option<RackId>,
}

impl Subject {
    /// Keeps only what still exists. After an undo, a redo or a new song the selection
    /// is whatever of it survived.
    pub(crate) fn retain(&mut self, project: &Project) {
        let arrangement = project.arrangement();
        self.item = self.item.filter(|&item| arrangement.item(item).is_some());
        self.rack = self
            .rack
            .filter(|&rack| project.mixer().rack(rack).is_some());
    }
}

/// A lens as a tile holds it: offered the whole session, of which it is lent only the
/// authority it named.
pub(crate) trait Tile {
    fn respond(&mut self, event: &Event<'_>, session: &mut Session, ui: &mut Ui<'_>) -> Response;
    fn view(&self, session: &Session, subject: &Subject) -> Node;
    fn controls(&self, subject: &Subject) -> Vec<Address>;
    fn fit(&mut self, scrolled: &[Scrolled]) -> bool;
}

impl<L> Tile for L
where
    L: Lens,
    Session: Grant<L::Session>,
{
    fn respond(&mut self, event: &Event<'_>, session: &mut Session, ui: &mut Ui<'_>) -> Response {
        Responder::respond(self, event, session.grant(), ui)
    }

    fn view(&self, session: &Session, subject: &Subject) -> Node {
        Lens::view(self, session, subject)
    }

    fn controls(&self, subject: &Subject) -> Vec<Address> {
        Lens::controls(self, subject)
    }

    fn fit(&mut self, scrolled: &[Scrolled]) -> bool {
        Lens::fit(self, scrolled)
    }
}

/// A lens of a kind, as it is when a tile first shows it.
pub(crate) fn open(kind: LensKind) -> Box<dyn Tile> {
    match kind {
        LensKind::Score => Box::new(ScoreLens::default()),
        LensKind::Mixer => Box::new(MixerLens::default()),
        LensKind::Output => Box::new(OutputLens),
        LensKind::Bank => todo!("the Bank lens"),
        LensKind::Material => todo!("the Material lens"),
        LensKind::Orbit => todo!("the Orbit lens"),
        LensKind::Sample => todo!("the Sample lens"),
        LensKind::Take => todo!("the Take lens"),
        LensKind::Graph => todo!("the Graph lens"),
        LensKind::Midi => todo!("the MIDI lens"),
        LensKind::Macros => todo!("the Macros lens"),
        LensKind::Rack => todo!("the Rack lens"),
        LensKind::Effect => todo!("the Effect lens"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_kind_of_lens_has_a_name_of_its_own_and_is_found_by_it() {
        let names: HashSet<_> = LensKind::ALL.iter().map(|kind| kind.name()).collect();
        assert_eq!(names.len(), LensKind::ALL.len());
        for kind in LensKind::ALL {
            assert_eq!(LensKind::named(kind.name()), Some(kind));
            assert_eq!(LensKind::named(kind.label()), None, "{kind:?}");
        }
        assert_eq!(
            (LensKind::Midi.name(), LensKind::Midi.label()),
            ("midi", "MIDI")
        );
    }
}
