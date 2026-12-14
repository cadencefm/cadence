//! How racks feed one another: the one rule, and what follows from it.

use super::{Mixer, Rack, StripRef};
use anyhow::{ensure, Context, Result};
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

/// The order to sound `racks` in, each after everything that feeds it, or nothing when
/// some of them feed one another in a loop. Racks that wait on nothing keep their order.
pub(super) fn order(racks: &[Rack]) -> Option<Vec<RackId>> {
    let mut order: Vec<RackId> = Vec::with_capacity(racks.len());
    while order.len() < racks.len() {
        let before = order.len();
        for rack in racks {
            let waits = racks
                .iter()
                .any(|other| !order.contains(&other.id) && other.feeds().any(|to| to == rack.id));
            if !waits && !order.contains(&rack.id) {
                order.push(rack.id);
            }
        }
        if order.len() == before {
            return None;
        }
    }
    Some(order)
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

    /// The one rule of routing: both racks are here, and nothing feeds what feeds it.
    pub(super) fn may_feed(&self, from: RackId, to: RackId) -> bool {
        self.rack(from).is_some() && self.rack(to).is_some() && !self.reaches(to, from)
    }

    /// The racks `from` may feed, by its output or by a send: those its sound would
    /// not come back round from. A lens offers these, and the mixer accepts them.
    pub fn may_feed_any(&self, from: RackId) -> Vec<RackId> {
        let racks = self.racks.iter().map(Rack::id);
        racks.filter(|&to| self.may_feed(from, to)).collect()
    }

    /// Sends a rack's sound to the master, or to a rack it [may feed](Self::may_feed_any).
    pub fn set_output(&mut self, rack: RackId, output: StripRef) -> Result<()> {
        let name = self.rack(rack).map(Rack::name);
        let name = name.with_context(|| format!("Rack {rack} does not exist"))?;
        if let StripRef::Rack(to) = output {
            ensure!(
                self.may_feed(rack, to),
                "Rack '{name}' cannot feed {output}: its sound would come back round"
            );
        }
        if let Some(rack) = self.rack_mut(rack) {
            rack.output = output;
        }
        Ok(())
    }

    /// Ends the send from `rack` to `target`, with any modulation link that moved it.
    pub fn remove_send(&mut self, rack: RackId, target: RackId) -> Result<()> {
        let from = self.rack_mut(rack);
        let from = from.with_context(|| format!("Rack {rack} does not exist"))?;
        ensure!(
            from.send(target).is_some(),
            "Rack '{}' has no send to rack:{target}",
            from.name()
        );
        from.sends.retain(|send| send.target() != target);
        from.strip.prune_links(&from.sends);
        Ok(())
    }

    /// The order to sound the racks in: each after everything that feeds it. The
    /// master, which every rack reaches, comes after them all.
    pub fn order(&self) -> Vec<RackId> {
        // A mixer is whole, so its racks feed one another in no loop.
        order(&self.racks).unwrap_or_default()
    }

    pub fn fed_by(&self, id: RackId) -> Option<FedBy> {
        let rack = self.rack(id)?;
        let others = || self.racks.iter().filter(move |other| other.id != id);
        Some(FedBy {
            instrument: rack.instrument.is_some(),
            outputs: others()
                .filter(|other| other.output == StripRef::Rack(id))
                .count(),
            sends: others().filter(|other| other.send(id).is_some()).count(),
        })
    }

    /// The racks whose output is `output`, in their order: a bus's members, which a
    /// lens draws beside it.
    pub fn members(&self, output: StripRef) -> Vec<RackId> {
        let fed = self.racks.iter().filter(|rack| rack.output == output);
        fed.map(Rack::id).collect()
    }

    /// The racks that take a send from any rack, in their order. A lens shows every
    /// strip a send for each of them.
    pub fn send_columns(&self) -> Vec<RackId> {
        let taking = |id: &RackId| self.racks.iter().any(|rack| rack.send(*id).is_some());
        self.racks.iter().map(Rack::id).filter(taking).collect()
    }
}
