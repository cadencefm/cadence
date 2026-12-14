//! A section: a stretch of music defined once and placed on the song as instances.

use super::context::ConductorContext;
use super::sheet::Sheet;
use crate::address::Address;
use cadence_id::{InstanceId, NodeId, SectionId};
use cadence_notation::name::Name;

pub type SectionName = Name<120>;

/// Nodes stood in for by others, for as long as a section or one instance of it plays:
/// wherever the first of a pair is read, the second is read in its place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StandIns {
    pairs: Vec<(NodeId, NodeId)>,
}

impl StandIns {
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// Each node stood in for, with its stand-in.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        self.pairs.iter().copied()
    }

    /// What stands in for a node, when anything does.
    pub fn get(&self, node: NodeId) -> Option<NodeId> {
        self.pairs
            .iter()
            .find(|(stood_in_for, _)| *stood_in_for == node)
            .map(|(_, stand_in)| *stand_in)
    }

    /// Stands `stand_in` in for a node, or has the node read as itself again. A node
    /// standing in for itself is the node read as itself.
    pub fn set(&mut self, node: NodeId, stand_in: Option<NodeId>) {
        self.pairs.retain(|(stood_in_for, _)| *stood_in_for != node);
        if let Some(stand_in) = stand_in.filter(|stand_in| *stand_in != node) {
            self.pairs.push((node, stand_in));
        }
    }
}

impl FromIterator<(NodeId, NodeId)> for StandIns {
    /// The last pair given for a node is the one kept.
    fn from_iter<T: IntoIterator<Item = (NodeId, NodeId)>>(pairs: T) -> Self {
        let mut stand_ins = Self::default();
        for (node, stand_in) in pairs {
            stand_ins.set(node, Some(stand_in));
        }
        stand_ins
    }
}

/// Parameters held at a value for as long as a section or one instance of it plays,
/// whatever is written where each parameter lives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins {
    held: Vec<(Address, f32)>,
}

impl Pins {
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Each parameter held, with the value it is held at.
    pub fn iter(&self) -> impl Iterator<Item = (Address, f32)> + '_ {
        self.held.iter().copied()
    }

    /// The value a parameter is held at, when it is held.
    pub fn get(&self, address: Address) -> Option<f32> {
        let held = self.held.iter().find(|(pinned, _)| *pinned == address);
        held.map(|(_, value)| *value)
    }

    /// Holds a parameter at a value, or lets it go.
    pub fn set(&mut self, address: Address, value: Option<f32>) {
        self.held.retain(|(pinned, _)| *pinned != address);
        if let Some(value) = value {
            self.held.push((address, value));
        }
    }
}

impl FromIterator<(Address, f32)> for Pins {
    /// The last value given for a parameter is the one it is held at.
    fn from_iter<T: IntoIterator<Item = (Address, f32)>>(pins: T) -> Self {
        let mut held = Self::default();
        for (address, value) in pins {
            held.set(address, Some(value));
        }
        held
    }
}

/// A section: its length, what it sets for everything sounding in it, and the items
/// every instance of it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub id: SectionId,
    pub name: SectionName,
    /// How many steps of the song an instance takes. Items may start before and end
    /// after, as pickups and tails.
    pub length: u32,
    pub conductor: ConductorContext,
    pub stand_ins: StandIns,
    pub pins: Pins,
    pub sheet: Sheet,
}

impl Section {
    /// A section that sets nothing and plays nothing.
    pub fn new(id: SectionId, name: SectionName, length: u32) -> Self {
        Self {
            id,
            name,
            length,
            conductor: ConductorContext::default(),
            stand_ins: StandIns::default(),
            pins: Pins::default(),
            sheet: Sheet::default(),
        }
    }
}

/// One placing of a section on the song. What it sets and writes lies over its
/// section's, for this placing only.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub id: InstanceId,
    pub section: SectionId,
    /// The song step its first step is at.
    pub start: u32,
    pub conductor: ConductorContext,
    pub stand_ins: StandIns,
    pub pins: Pins,
    pub sheet: Sheet,
}

impl Instance {
    /// An instance that plays its section as defined.
    pub fn new(id: InstanceId, section: SectionId, start: u32) -> Self {
        Self {
            id,
            section,
            start,
            conductor: ConductorContext::default(),
            stand_ins: StandIns::default(),
            pins: Pins::default(),
            sheet: Sheet::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;

    #[test]
    fn a_node_has_one_stand_in_or_none() {
        let (a, b, c) = (id!(NodeId(1)), id!(NodeId(2)), id!(NodeId(3)));
        let mut stand_ins = StandIns::default();
        stand_ins.set(a, Some(b));
        stand_ins.set(a, Some(c));
        assert_eq!(stand_ins.get(a), Some(c));
        assert_eq!(stand_ins.iter().count(), 1);
        stand_ins.set(a, Some(a));
        assert!(stand_ins.is_empty());
        stand_ins.set(b, Some(c));
        stand_ins.set(b, None);
        assert_eq!(stand_ins.get(b), None);
        let collected: StandIns = [(a, b), (b, c), (a, c)].into_iter().collect();
        assert_eq!((collected.get(a), collected.get(b)), (Some(c), Some(c)));
    }
}
