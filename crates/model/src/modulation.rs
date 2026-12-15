//! Modulations: curves that move parameters as the song plays.

use crate::address::Target;
use cadence_id::{ModulationId, NodeId};
use cadence_notation::name::Name;
use std::collections::HashSet;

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

/// Why a change to a song's modulations was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// There are [`MAX_MODULATIONS`] already.
    Full,
    /// Two modulations with one identity.
    Twice(ModulationId),
    /// No such modulation.
    Absent(ModulationId),
    /// Another modulation moves the target. Two curves for one target are combined in
    /// the graph, into one node.
    Moved { by: ModulationId },
}

/// One change to a song's modulations.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Adds a modulation after the others.
    Add(Modulation),
    /// Takes a modulation away.
    Remove(ModulationId),
    Rename {
        modulation: ModulationId,
        name: ModulationName,
    },
    /// Has a modulation move another target.
    Target {
        modulation: ModulationId,
        target: Target,
    },
    /// Has a modulation follow another node.
    Node {
        modulation: ModulationId,
        node: NodeId,
    },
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

    /// What keeps a modulation from moving a target: another that moves it.
    fn moved_by_another(&self, id: ModulationId, target: Target) -> Result<(), Refused> {
        let other = self.moving(target).filter(|other| other.id != id);
        other.map_or(Ok(()), |other| Err(Refused::Moved { by: other.id }))
    }

    fn held_mut(&mut self, id: ModulationId) -> Result<&mut Modulation, Refused> {
        let mut held = self.held.iter_mut();
        held.find(|held| held.id == id).ok_or(Refused::Absent(id))
    }

    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::Add(modulation) => {
                if self.get(modulation.id).is_some() {
                    return Err(Refused::Twice(modulation.id));
                }
                if self.held.len() >= MAX_MODULATIONS {
                    return Err(Refused::Full);
                }
                self.moved_by_another(modulation.id, modulation.target)?;
                self.held.push(modulation);
            }
            Edit::Remove(id) => {
                let at = self.held.iter().position(|held| held.id == id);
                self.held.remove(at.ok_or(Refused::Absent(id))?);
            }
            Edit::Rename { modulation, name } => self.held_mut(modulation)?.name = name,
            Edit::Target { modulation, target } => {
                self.moved_by_another(modulation, target)?;
                self.held_mut(modulation)?.target = target;
            }
            Edit::Node { modulation, node } => self.held_mut(modulation)?.node = node,
        }
        Ok(())
    }

    /// Has nothing move any of the targets in `gone`.
    pub(crate) fn forget(&mut self, gone: &HashSet<Target>) {
        self.held.retain(|held| !gone.contains(&held.target));
    }

    /// Follows `to` wherever a modulation followed `from`.
    pub(crate) fn read_instead(&mut self, from: NodeId, to: NodeId) {
        let following = self.held.iter_mut().filter(|held| held.node == from);
        following.for_each(|held| held.node = to);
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
        let (first, second) = (id!(ModulationId(1)), id!(ModulationId(2)));
        let (tempo, feel) = (ConductorParam::Tempo, ConductorParam::Feel);
        let mut modulations = Modulations::default();
        modulations.apply(Edit::Add(moving(1, tempo))).unwrap();
        assert_eq!(
            modulations.apply(Edit::Add(moving(2, tempo))),
            Err(Refused::Moved { by: first })
        );
        assert_eq!(
            modulations.apply(Edit::Add(moving(1, feel))),
            Err(Refused::Twice(first))
        );
        modulations.apply(Edit::Add(moving(2, feel))).unwrap();

        // One that is already here may be given another target, but not a taken one.
        let target = |modulation, param| Edit::Target {
            modulation,
            target: Address::Song(param).into(),
        };
        assert_eq!(
            modulations.apply(target(second, tempo)),
            Err(Refused::Moved { by: first })
        );
        assert_eq!(modulations.apply(target(first, tempo)), Ok(()));
        assert_eq!(modulations.len(), 2);
        assert_eq!(modulations.next_id(), ModulationId::new(3));
        let moved = Address::Song(tempo).into();
        assert_eq!(modulations.moving(moved).map(|held| held.id), Some(first));

        let other = id!(NodeId(2));
        let follow = Edit::Node {
            modulation: second,
            node: other,
        };
        let rename = Edit::Rename {
            modulation: second,
            name: name!("Fall"),
        };
        assert_eq!(modulations.apply(follow), Ok(()));
        assert_eq!(modulations.apply(rename), Ok(()));
        let held = modulations.get(second).unwrap();
        assert_eq!((held.node, held.name.as_str()), (other, "Fall"));
        modulations.read_instead(other, id!(NodeId(3)));
        assert_eq!(modulations.get(second).unwrap().node, id!(NodeId(3)));
        assert_eq!(modulations.get(first).unwrap().node, id!(NodeId(1)));

        assert_eq!(modulations.apply(Edit::Remove(first)), Ok(()));
        assert_eq!(modulations.moving(moved), None);
        let gone = Err(Refused::Absent(first));
        assert_eq!(modulations.apply(Edit::Remove(first)), gone);
        assert_eq!(modulations.apply(target(first, tempo)), gone);
        modulations.forget(&HashSet::from([Address::Song(feel).into()]));
        assert!(modulations.is_empty());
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
            modulations.apply(Edit::Add(one)).unwrap();
        }
        assert_eq!(
            modulations.apply(Edit::Add(moving(999, ConductorParam::Feel))),
            Err(Refused::Full)
        );
    }
}
