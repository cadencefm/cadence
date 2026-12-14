//! How racks feed one another: the one rule, and what is read from it. Nothing here
//! changes a mixer.

use super::{Mixer, Rack, Refused, StripRef};
use cadence_id::RackId;
use std::collections::HashSet;

/// What feeds a rack. A lens words a strip from this: a rack that others output to is
/// a bus to them, and one that others send to is a return to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FedBy {
    /// It has something to play notes with.
    pub instrument: bool,
    /// How many racks send their output here.
    pub outputs: usize,
    /// How many racks send a share here.
    pub sends: usize,
}

impl Mixer {
    /// Whether sound leaving `from` passes through `to`, by outputs or by sends. A
    /// rack reaches itself.
    pub fn reaches(&self, from: RackId, to: RackId) -> bool {
        let mut seen = HashSet::new();
        let mut ahead = vec![from];
        while let Some(at) = ahead.pop() {
            if at == to {
                return true;
            }
            if seen.insert(at) {
                ahead.extend(self.rack(at).into_iter().flat_map(Rack::feeds));
            }
        }
        false
    }

    /// The one rule of routing: what a rack feeds is here, and nothing feeds what
    /// feeds it. A rack reaches itself, so none feeds itself.
    pub(super) fn feeding(&self, from: RackId, to: RackId) -> Result<(), Refused> {
        let (rack, target) = (from, to);
        if self.rack(to).is_none() {
            return Err(Refused::FeedsNothing { rack, target });
        }
        if self.reaches(to, from) {
            return Err(Refused::ComesBackRound { rack, target });
        }
        Ok(())
    }

    /// Whether everything `rack` feeds, by its output and by its sends, is something
    /// it may feed.
    pub(super) fn routed(&self, rack: &Rack) -> Result<(), Refused> {
        let mut fed = rack.feeds();
        fed.try_for_each(|to| self.feeding(rack.id(), to))
    }

    /// The racks `from` may feed, by its output or by a send: those its sound would
    /// not come back round from. A lens offers these, and the mixer accepts them.
    pub fn may_feed_any(&self, from: RackId) -> Vec<RackId> {
        let racks = self.racks().iter().map(Rack::id);
        let here = self.rack(from).is_some();
        racks
            .filter(|&to| here && self.feeding(from, to).is_ok())
            .collect()
    }

    /// The order to sound the racks in: each after everything that feeds it, and racks
    /// that wait on nothing in the order they are held. The master, which every rack
    /// reaches, comes after them all.
    pub fn order(&self) -> Vec<RackId> {
        let racks = self.racks();
        let mut order: Vec<RackId> = Vec::with_capacity(racks.len());
        // Nothing feeds what feeds it, so every pass places a rack until all are placed.
        let mut placed = usize::MAX;
        while order.len() != placed {
            placed = order.len();
            for rack in racks {
                let waits = racks.iter().any(|other| {
                    !order.contains(&other.id()) && other.feeds().any(|to| to == rack.id())
                });
                if !waits && !order.contains(&rack.id()) {
                    order.push(rack.id());
                }
            }
        }
        order
    }

    pub fn fed_by(&self, id: RackId) -> Option<FedBy> {
        let rack = self.rack(id)?;
        let others = || self.racks().iter().filter(move |other| other.id() != id);
        Some(FedBy {
            instrument: rack.instrument().is_some(),
            outputs: others()
                .filter(|other| other.output() == StripRef::Rack(id))
                .count(),
            sends: others().filter(|other| other.send(id).is_some()).count(),
        })
    }

    /// The racks whose output is `output`, in their order: a bus's members, which a
    /// lens draws beside it.
    pub fn members(&self, output: StripRef) -> Vec<RackId> {
        let fed = self.racks().iter().filter(|rack| rack.output() == output);
        fed.map(Rack::id).collect()
    }

    /// The racks that take a send from any rack, in their order. A lens shows every
    /// strip a send for each of them.
    pub fn send_columns(&self) -> Vec<RackId> {
        let taking = |id: &RackId| self.racks().iter().any(|rack| rack.send(*id).is_some());
        self.racks().iter().map(Rack::id).filter(taking).collect()
    }
}
