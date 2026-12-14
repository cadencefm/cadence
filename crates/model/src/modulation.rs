//! Modulations: curves that move parameters as the song plays.

use crate::address::Target;
use cadence_id::{ModulationId, NodeId};
use cadence_notation::name::Name;

/// The most modulations a song has.
pub const MAX_MODULATIONS: usize = 256;

pub type ModulationName = Name<120>;

/// A curve moving one target as the song plays. The share the node yields at a step is
/// where along its dial the target is at that step.
#[derive(Clone, Debug, PartialEq)]
pub struct Modulation {
    pub id: ModulationId,
    pub name: ModulationName,
    pub target: Target,
    pub node: NodeId,
}

/// Why a modulation was not put among a song's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// There are [`MAX_MODULATIONS`] already.
    Full,
    /// Another modulation moves the target. Two curves for one target are combined in
    /// the graph, into one node.
    Moved { by: ModulationId },
}

/// The modulations of a song. No two share an identity, and no target is moved by two.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modulations {
    held: Vec<Modulation>,
}

impl Modulations {
    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The modulations, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = &Modulation> + '_ {
        self.held.iter()
    }

    pub fn get(&self, id: ModulationId) -> Option<&Modulation> {
        self.held.iter().find(|held| held.id == id)
    }

    /// The modulation that moves a target, when one does.
    pub fn moving(&self, target: Target) -> Option<&Modulation> {
        self.held.iter().find(|held| held.target == target)
    }

    /// The lowest identity no modulation has had the chance to take.
    pub fn next_id(&self) -> Option<ModulationId> {
        ModulationId::after(self.held.iter().map(|held| held.id))
    }

    /// Adds a modulation, or puts it in place of the one with its identity.
    pub fn put(&mut self, modulation: Modulation) -> Result<(), Refused> {
        let other = self.moving(modulation.target);
        if let Some(other) = other.filter(|other| other.id != modulation.id) {
            return Err(Refused::Moved { by: other.id });
        }
        match self.held.iter().position(|held| held.id == modulation.id) {
            Some(at) => self.held[at] = modulation,
            None if self.held.len() >= MAX_MODULATIONS => return Err(Refused::Full),
            None => self.held.push(modulation),
        }
        Ok(())
    }

    /// Takes a modulation away.
    pub fn remove(&mut self, id: ModulationId) -> Option<Modulation> {
        let at = self.held.iter().position(|held| held.id == id)?;
        Some(self.held.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::Address;
    use crate::arrangement::context::ConductorParam;
    use cadence_id::id;
    use cadence_notation::name;

    fn moving(id: u64, param: ConductorParam) -> Modulation {
        Modulation {
            id: ModulationId::new(id).unwrap(),
            name: name!("Rise"),
            target: Address::Song(param).into(),
            node: id!(NodeId(1)),
        }
    }

    #[test]
    fn no_target_is_moved_by_two_modulations() {
        let mut modulations = Modulations::default();
        modulations.put(moving(1, ConductorParam::Tempo)).unwrap();
        let first = id!(ModulationId(1));
        assert_eq!(
            modulations.put(moving(2, ConductorParam::Tempo)),
            Err(Refused::Moved { by: first })
        );
        modulations.put(moving(2, ConductorParam::Feel)).unwrap();
        // One that is already here may be given another target, but not a taken one.
        assert_eq!(
            modulations.put(moving(2, ConductorParam::Tempo)),
            Err(Refused::Moved { by: first })
        );
        modulations.put(moving(1, ConductorParam::Tempo)).unwrap();
        assert_eq!(modulations.len(), 2);
        assert_eq!(modulations.next_id(), ModulationId::new(3));
        let tempo = Address::Song(ConductorParam::Tempo).into();
        assert_eq!(modulations.moving(tempo).map(|held| held.id), Some(first));
        assert_eq!(modulations.remove(first).map(|held| held.id), Some(first));
        assert_eq!(modulations.moving(tempo), None);
        assert_eq!(modulations.remove(first), None);
    }

    #[test]
    fn a_song_has_room_for_so_many_modulations() {
        let mut modulations = Modulations::default();
        for id in 1..=MAX_MODULATIONS as u64 {
            let mut one = moving(id, ConductorParam::Tempo);
            one.target = Target::Param(Address::Node {
                node: NodeId::new(id).unwrap(),
                param: crate::material::transform::NodeParam::Transpose,
            });
            modulations.put(one).unwrap();
        }
        assert_eq!(
            modulations.put(moving(999, ConductorParam::Feel)),
            Err(Refused::Full)
        );
        assert!(modulations.put(moving(1, ConductorParam::Feel)).is_ok());
    }
}
