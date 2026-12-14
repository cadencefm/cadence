//! The form of a song: its sections where their instances place them, in the order they
//! play, and what each sets for everything sounding in it.

use super::section::{Instance, Section};
use super::Contents;
use crate::address::Address;
use cadence_id::{InstanceId, NodeId, SectionId};
use cadence_music::key::Key;
use cadence_music::tempo::Bpm;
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

    pub fn key(&self) -> Option<&'a Key> {
        let (instance, section) = (self.instance, self.section);
        instance
            .conductor
            .key
            .as_ref()
            .or(section.conductor.key.as_ref())
    }

    pub fn time_signature(&self) -> Option<TimeSignature> {
        let own = self.instance.conductor.time_signature;
        own.or(self.section.conductor.time_signature)
    }

    /// The degree curve degree notes follow here, read from this place's first step.
    pub fn harmony(&self) -> Option<NodeId> {
        let own = self.instance.conductor.harmony;
        own.or(self.section.conductor.harmony)
    }

    pub fn tempo(&self) -> Option<Bpm> {
        let own = self.instance.conductor.tempo();
        own.or(self.section.conductor.tempo())
    }

    pub fn feel(&self) -> Option<f32> {
        let own = self.instance.conductor.feel();
        own.or(self.section.conductor.feel())
    }

    /// The node read here wherever `node` is named.
    pub fn stand_in(&self, node: NodeId) -> Option<NodeId> {
        let own = self.instance.stand_ins.get(node);
        own.or_else(|| self.section.stand_ins.get(node))
    }

    /// Whether any node is read for another here.
    pub fn stands_in(&self) -> bool {
        !(self.instance.stand_ins.is_empty() && self.section.stand_ins.is_empty())
    }

    /// The value a parameter is held at here.
    pub fn pinned(&self, address: Address) -> Option<f32> {
        let own = self.instance.pins.get(address);
        own.or_else(|| self.section.pins.get(address))
    }
}

impl Contents {
    /// An instance with its section.
    pub fn placed(&self, instance: InstanceId) -> Option<Placed<'_>> {
        self.place(self.instance(instance)?)
    }

    fn place<'a>(&'a self, instance: &'a Instance) -> Option<Placed<'a>> {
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
