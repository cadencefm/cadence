//! The form of a song: its sections where their instances place them, in the order they
//! play, and what each sets for everything sounding in it.

use super::context::ConductorContext;
use super::section::{Instance, Section, Settings};
use super::Contents;
use crate::address::Address;
use crate::material::nodes::Mistyped;
use crate::material::replacements::Replacements;
use cadence_dsp::tempo::Bpm;
use cadence_id::{InstanceId, NodeId, SectionId};
use cadence_music::key::Key;
use cadence_music::time::TimeSignature;

/// A section where one instance places it. What the instance sets holds there, and
/// what it leaves unset the section may set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<'a> {
    pub instance: &'a Instance,
    pub section: &'a Section,
}

impl<'a> Placed<'a> {
    /// The song step it starts at, which its sheets count from.
    pub fn start(&self) -> u32 {
        self.instance.start
    }

    /// The song step after its last.
    pub fn end(&self) -> u64 {
        u64::from(self.instance.start) + u64::from(self.section.length)
    }

    /// Whether a song step is in it.
    pub fn covers(&self, song_step: u64) -> bool {
        (u64::from(self.start())..self.end()).contains(&song_step)
    }

    /// What the instance sets, then what its section sets where the instance leaves
    /// it unset.
    fn settings(&self) -> (&'a Settings, &'a Settings) {
        (&self.instance.settings, &self.section.settings)
    }

    fn conductors(&self) -> (&'a ConductorContext, &'a ConductorContext) {
        let (own, shared) = self.settings();
        (&own.conductor, &shared.conductor)
    }

    pub fn key(&self) -> Option<&'a Key> {
        let (own, shared) = self.conductors();
        own.key.as_ref().or(shared.key.as_ref())
    }

    pub fn time_signature(&self) -> Option<TimeSignature> {
        let (own, shared) = self.conductors();
        own.time_signature.or(shared.time_signature)
    }

    /// The degree curve degree notes follow here, read from this place's first step.
    pub fn harmony(&self) -> Option<NodeId> {
        let (own, shared) = self.conductors();
        own.harmony.or(shared.harmony)
    }

    pub fn tempo(&self) -> Option<Bpm> {
        let (own, shared) = self.conductors();
        own.tempo().or(shared.tempo())
    }

    pub fn feel(&self) -> Option<f32> {
        let (own, shared) = self.conductors();
        own.feel().or(shared.feel())
    }

    /// The node that stands in here for `node` directly: the instance's own, or else its
    /// section's. It may be stood in for in turn; what is read wherever `node` is named
    /// is the last of that chain, as [`Placed::replacements`] gives it.
    pub fn stand_in(&self, node: NodeId) -> Option<NodeId> {
        let (own, shared) = self.settings();
        let stood_in = own.stand_ins.get(node);
        stood_in.or_else(|| shared.stand_ins.get(node))
    }

    /// What is read here in place of each node the instance or its section stands
    /// another in for, each chain of stand-ins followed once: in proportion to the
    /// stand-ins of both. Refused where a chain comes back to a node on it, or is longer
    /// than [`MAX_DEPTH`](crate::material::nodes::MAX_DEPTH).
    pub fn replacements(&self) -> Result<Replacements, Mistyped> {
        let (own, shared) = self.settings();
        let stood_in = own.stand_ins.iter().chain(shared.stand_ins.iter());
        let stood_in = stood_in.map(|(node, _)| node);
        Replacements::follow(stood_in, |node| self.stand_in(node))
    }

    /// Whether any node is read for another here.
    pub fn stands_in(&self) -> bool {
        let (own, shared) = self.settings();
        !(own.stand_ins.is_empty() && shared.stand_ins.is_empty())
    }

    /// The value a parameter is held at here.
    pub fn pinned(&self, address: Address) -> Option<f32> {
        let (own, shared) = self.settings();
        let held = own.pins.get(address);
        held.or_else(|| shared.pins.get(address))
    }
}

impl Contents {
    /// An instance with its section.
    pub fn placed(&self, instance: InstanceId) -> Option<Placed<'_>> {
        self.place(self.instance(instance)?)
    }

    /// An instance with its section, when the section is there.
    pub(super) fn place<'a>(&'a self, instance: &'a Instance) -> Option<Placed<'a>> {
        let section = self.section(instance.section)?;
        Some(Placed { instance, section })
    }

    /// Every section where an instance places it, in the order they play.
    pub fn form(&self) -> Vec<Placed<'_>> {
        let placed = self.instances.iter();
        let mut form: Vec<_> = placed.filter_map(|instance| self.place(instance)).collect();
        form.sort_by_key(|placed| (placed.start(), placed.instance.id));
        form
    }

    /// What a song step is in. No two instances lie over each other, so it is in one
    /// at most.
    pub fn placed_at(&self, song_step: u64) -> Option<Placed<'_>> {
        let mut placed = self.instances.iter();
        placed.find_map(|instance| {
            self.place(instance)
                .filter(|placed| placed.covers(song_step))
        })
    }

    /// One section's instances, in the order they play.
    pub fn instances_of(&self, section: SectionId) -> Vec<&Instance> {
        let all = self.instances.iter();
        let mut instances: Vec<_> = all.filter(|instance| instance.section == section).collect();
        instances.sort_by_key(|instance| (instance.start, instance.id));
        instances
    }
}
