//! A section: a stretch of music defined once and placed on the song as instances, and
//! what a section and each instance of it set for as long as they play.

use super::context::ConductorContext;
use super::sheet::Sheet;
use super::{Limit, Reader};
use crate::address::{Address, Target};
use crate::material::nodes::Mistyped;
use crate::material::replacements::Replacements;
use cadence_id::{InstanceId, NodeId, SectionId};
use cadence_music::key::Key;
use cadence_music::time::TimeSignature;
use cadence_notation::name::Name;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

pub type SectionName = Name<120>;

/// Nodes stood in for by others, for as long as a section or one instance of it plays:
/// wherever the first of a pair is read, the second is read in its place. They are kept
/// in the order of the nodes stood in for, so the stand-in for a node is found without a
/// search of them all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StandIns {
    pairs: Vec<(NodeId, NodeId)>,
}

impl StandIns {
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// Each node stood in for, with its stand-in, in the order of the nodes stood in for.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        self.pairs.iter().copied()
    }

    /// Where the pair for a node is, or where it would go.
    fn position(&self, node: NodeId) -> Result<usize, usize> {
        self.pairs
            .binary_search_by_key(&node, |(stood_in_for, _)| *stood_in_for)
    }

    /// What stands in for a node directly, when anything does.
    pub fn get(&self, node: NodeId) -> Option<NodeId> {
        let at = self.position(node).ok()?;
        Some(self.pairs[at].1)
    }

    /// What is read in place of each node stood in for, where these are all the
    /// stand-ins there are, each chain of them followed once: in proportion to how many
    /// there are. Refused where a chain comes back to a node on it, or is longer than
    /// [`MAX_DEPTH`](crate::material::nodes::MAX_DEPTH).
    pub fn replacements(&self) -> Result<Replacements, Mistyped> {
        let stood_in = self.pairs.iter().map(|(node, _)| *node);
        Replacements::follow(stood_in, |node| self.get(node))
    }

    /// Stands `stand_in` in for a node, or with none has the node read as itself again.
    /// A node is no stand-in for itself: standing it in for itself has it read as itself,
    /// as none does, and is refused as that is when nothing stands in for it. A stand-in
    /// for a node none stands in for is refused when there are as many as one section
    /// holds.
    fn set(&mut self, node: NodeId, stand_in: Option<NodeId>) -> Result<(), Refused> {
        match (
            self.position(node),
            stand_in.filter(|stand_in| *stand_in != node),
        ) {
            (Ok(at), Some(stand_in)) => self.pairs[at].1 = stand_in,
            (Err(at), Some(stand_in)) if self.pairs.len() < Limit::StandIns.most() => {
                self.pairs.insert(at, (node, stand_in));
            }
            (Err(_), Some(_)) => return Err(Refused::Full(Limit::StandIns)),
            (Ok(at), None) => drop(self.pairs.remove(at)),
            (Err(_), None) => return Err(Refused::NotStoodIn(node)),
        }
        Ok(())
    }

    /// Has every node in `gone` read as itself, wherever another stood in for it.
    pub(super) fn forget(&mut self, gone: &HashSet<NodeId>) {
        self.pairs.retain(|(node, _)| !gone.contains(node));
    }

    /// Has `to` stand in wherever `from` did. Where that would have `to` stand in for
    /// itself, it is read as itself.
    pub(super) fn read_instead(&mut self, from: NodeId, to: NodeId) {
        let stand_ins = self.pairs.iter_mut().map(|(_, stand_in)| stand_in);
        stand_ins
            .filter(|stand_in| **stand_in == from)
            .for_each(|stand_in| *stand_in = to);
        self.pairs.retain(|(node, stand_in)| node != stand_in);
    }
}

impl FromIterator<(NodeId, NodeId)> for StandIns {
    /// The last pair given for a node is the one kept, as setting each in turn keeps it.
    /// A pair of a node with itself is no stand-in, and has the node read as itself: it
    /// is not kept, and neither is any given for the node before it.
    fn from_iter<T: IntoIterator<Item = (NodeId, NodeId)>>(pairs: T) -> Self {
        let pairs = last_given(pairs);
        let pairs = pairs
            .into_iter()
            .filter(|(node, stand_in)| node != stand_in);
        let mut pairs: Vec<_> = pairs.collect();
        pairs.sort_unstable_by_key(|(node, _)| *node);
        Self { pairs }
    }
}

/// Parameters held at a value for as long as a section or one instance of it plays,
/// whatever is written where each parameter lives. They are kept in the order they were
/// last held.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins {
    held: Vec<(Address, f32)>,
}

impl Pins {
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn len(&self) -> usize {
        self.held.len()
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

    /// Holds a parameter at a value, or with none lets it go. Holding one more than a
    /// section holds is refused, and so is letting go of one that is not held.
    fn set(&mut self, address: Address, value: Option<f32>) -> Result<(), Refused> {
        let at = self.held.iter().position(|(pinned, _)| *pinned == address);
        match (at, value) {
            (None, Some(_)) if self.held.len() >= Limit::Pins.most() => {
                Err(Refused::Full(Limit::Pins))
            }
            (None, None) => Err(Refused::NotPinned(address)),
            (at, value) => {
                if let Some(at) = at {
                    self.held.remove(at);
                }
                self.held.extend(value.map(|value| (address, value)));
                Ok(())
            }
        }
    }

    /// Lets go of each parameter held whose target is in `gone`.
    pub(super) fn forget(&mut self, gone: &HashSet<Target>) {
        self.held
            .retain(|(pinned, _)| !gone.contains(&Target::Param(*pinned)));
    }
}

impl FromIterator<(Address, f32)> for Pins {
    /// The last value given for a parameter is the one it is held at, as setting each in
    /// turn holds it.
    fn from_iter<T: IntoIterator<Item = (Address, f32)>>(pins: T) -> Self {
        Self {
            held: last_given(pins),
        }
    }
}

/// Of the pairs given for one key, the last, each where it was given: what setting
/// each in turn leaves, in time in proportion to how many are given.
fn last_given<K: Copy + Eq + Hash, V>(given: impl IntoIterator<Item = (K, V)>) -> Vec<(K, V)> {
    let given: Vec<(K, V)> = given.into_iter().collect();
    let mut last = HashMap::with_capacity(given.len());
    for (at, (key, _)) in given.iter().enumerate() {
        last.insert(*key, at);
    }
    let given = given.into_iter().enumerate();
    let kept = given.filter(|(at, (key, _))| last.get(key) == Some(at));
    kept.map(|(_, pair)| pair).collect()
}

/// One change to what a section, or one instance of it, sets for as long as it plays.
/// Its tempo and its feel are parameters, and are set as parameters are.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    /// Sets the key degree notes are read in, or leaves it to what lies beneath.
    Key(Option<Key>),
    /// Sets the degree curve degree notes follow, or leaves it to what lies beneath.
    Harmony(Option<NodeId>),
    /// Sets the meter bars are counted in, or leaves it to what lies beneath.
    TimeSignature(Option<TimeSignature>),
    /// Holds a parameter at a value, or lets it go.
    Pin {
        address: Address,
        value: Option<f32>,
    },
    /// Stands `stand_in` in for a node, or has the node read as itself again.
    StandIn {
        node: NodeId,
        stand_in: Option<NodeId>,
    },
}

/// Why a change to what a section or an instance sets was not made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// As many pins or stand-ins as one section or instance holds already.
    Full(Limit),
    /// A parameter to let go of that is not held.
    NotPinned(Address),
    /// A node to have read as itself that is not stood in for.
    NotStoodIn(NodeId),
}

/// What a section, or one instance of it, sets for as long as it plays: what holds for
/// everything sounding in it, the nodes it reads for others, and the parameters it
/// holds at a value. Each is left to what lies beneath until it is set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub conductor: ConductorContext,
    pub stand_ins: StandIns,
    pub pins: Pins,
}

impl Settings {
    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, setting: Setting) -> Result<(), Refused> {
        match setting {
            Setting::Key(key) => self.conductor.key = key,
            Setting::Harmony(harmony) => self.conductor.harmony = harmony,
            Setting::TimeSignature(meter) => self.conductor.time_signature = meter,
            Setting::Pin { address, value } => self.pins.set(address, value)?,
            Setting::StandIn { node, stand_in } => self.stand_ins.set(node, stand_in)?,
        }
        Ok(())
    }

    /// The first of these settings' pins and stand-ins past what one section holds.
    pub(super) fn full(&self) -> Option<Limit> {
        let over = |count: usize, limit: Limit| (count > limit.most()).then_some(limit);
        over(self.stand_ins.len(), Limit::StandIns).or(over(self.pins.len(), Limit::Pins))
    }

    /// The nodes these settings read, with what reads each: the harmony, and every
    /// node that stands in for another. A node only stood in for is not read.
    pub(super) fn readers(&self, at: SettingsRef) -> impl Iterator<Item = (Reader, NodeId)> + '_ {
        let harmony = self.conductor.harmony;
        let harmony = harmony.map(|node| (Reader::Harmony(at), node));
        let stand_ins = self.stand_ins.iter();
        let standing_in =
            stand_ins.map(move |(of, stand_in)| (Reader::StandIn { at, of }, stand_in));
        harmony.into_iter().chain(standing_in)
    }

    /// Reads `to` wherever these settings read `from`.
    pub(super) fn read_instead(&mut self, from: NodeId, to: NodeId) {
        if self.conductor.harmony == Some(from) {
            self.conductor.harmony = Some(to);
        }
        self.stand_ins.read_instead(from, to);
    }
}

/// Names the settings of a section, or of one instance of one. The song's own settings
/// are its [`Song`](crate::song::Song), which stands nothing in and holds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsRef {
    Section(SectionId),
    Instance(InstanceId),
}

/// One change to a section.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Rename(SectionName),
    /// Has every instance take this many steps of the song.
    Length(u32),
}

/// One change to an instance.
#[derive(Clone, Debug, PartialEq)]
pub enum InstanceEdit {
    /// Has it be an instance of another section.
    Section(SectionId),
    /// Has its first step be at this song step.
    Start(u32),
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
    pub settings: Settings,
    pub sheet: Sheet,
}

impl Section {
    /// A section that sets nothing and plays nothing.
    pub fn new(id: SectionId, name: SectionName, length: u32) -> Self {
        Self {
            id,
            name,
            length,
            settings: Settings::default(),
            sheet: Sheet::default(),
        }
    }

    /// Makes one change.
    pub fn apply(&mut self, edit: Edit) {
        match edit {
            Edit::Rename(name) => self.name = name,
            Edit::Length(length) => self.length = length,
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
    pub settings: Settings,
    pub sheet: Sheet,
}

impl Instance {
    /// An instance that plays its section as defined.
    pub fn new(id: InstanceId, section: SectionId, start: u32) -> Self {
        Self {
            id,
            section,
            start,
            settings: Settings::default(),
            sheet: Sheet::default(),
        }
    }

    /// Makes one change.
    pub fn apply(&mut self, edit: InstanceEdit) {
        match edit {
            InstanceEdit::Section(section) => self.section = section,
            InstanceEdit::Start(start) => self.start = start,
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
        assert_eq!(stand_ins.set(a, Some(b)), Ok(()));
        assert_eq!(stand_ins.set(a, Some(c)), Ok(()));
        assert_eq!(stand_ins.get(a), Some(c));
        assert_eq!(stand_ins.iter().count(), 1);
        assert_eq!(stand_ins.set(a, Some(a)), Ok(()));
        assert!(stand_ins.is_empty());
        assert_eq!(stand_ins.set(b, Some(c)), Ok(()));
        assert_eq!(stand_ins.set(b, None), Ok(()));
        assert_eq!(stand_ins.get(b), None);
        // A node is read as itself again only when something stood in for it.
        assert_eq!(stand_ins.set(b, None), Err(Refused::NotStoodIn(b)));
        assert_eq!(stand_ins.set(b, Some(b)), Err(Refused::NotStoodIn(b)));
        let collected: StandIns = [(a, b), (b, c), (a, c)].into_iter().collect();
        assert_eq!((collected.get(a), collected.get(b)), (Some(c), Some(c)));
    }

    #[test]
    fn what_is_collected_is_what_setting_each_in_turn_leaves() {
        let (a, b, c) = (id!(NodeId(1)), id!(NodeId(2)), id!(NodeId(3)));
        let given = [(a, b), (b, c), (c, a), (a, c), (b, b), (c, b)];
        let mut set = StandIns::default();
        for (node, stand_in) in given {
            set.set(node, Some(stand_in)).unwrap();
        }
        let collected: StandIns = given.into_iter().collect();
        assert_eq!(collected, set);
        assert_eq!(collected.iter().collect::<Vec<_>>(), [(a, c), (c, b)]);

        let tempo = Address::Song(crate::arrangement::context::ConductorParam::Tempo);
        let feel = Address::Song(crate::arrangement::context::ConductorParam::Feel);
        let given = [(tempo, 90.0), (feel, 0.1), (tempo, 100.0)];
        let mut held = Pins::default();
        for (address, value) in given {
            held.set(address, Some(value)).unwrap();
        }
        let collected: Pins = given.into_iter().collect();
        assert_eq!(collected, held);
        assert_eq!(
            collected.iter().collect::<Vec<_>>(),
            [(feel, 0.1), (tempo, 100.0)]
        );
        assert_eq!(held.set(feel, None), Ok(()));
        assert_eq!(held.set(feel, None), Err(Refused::NotPinned(feel)));
    }

    #[test]
    fn a_section_holds_so_many_stand_ins_and_pins() {
        let node = |number: usize| NodeId::new(number as u64).unwrap();
        let mut settings = Settings::default();
        let most = Limit::StandIns.most();
        for number in 1..=most {
            let stand_in = Setting::StandIn {
                node: node(number),
                stand_in: Some(node(number + most)),
            };
            assert_eq!(settings.apply(stand_in), Ok(()));
        }
        let one_more = Setting::StandIn {
            node: node(2 * most + 1),
            stand_in: Some(node(1)),
        };
        assert_eq!(
            settings.apply(one_more),
            Err(Refused::Full(Limit::StandIns))
        );
        // One already stood in for may be stood in for by another.
        let again = Setting::StandIn {
            node: node(1),
            stand_in: Some(node(3 * most)),
        };
        assert_eq!(settings.apply(again), Ok(()));
        assert_eq!(settings.stand_ins.len(), most);

        let pin = |number: usize| Setting::Pin {
            address: Address::Macro(crate::macros::MacroSlot::ALL[0]),
            value: Some(number as f32),
        };
        let node_pin = |number: usize| Setting::Pin {
            address: Address::Node {
                node: node(number),
                param: crate::material::transform::NodeParam::Transpose,
            },
            value: Some(0.0),
        };
        for number in 1..=Limit::Pins.most() {
            assert_eq!(settings.apply(node_pin(number)), Ok(()));
        }
        assert_eq!(settings.apply(pin(1)), Err(Refused::Full(Limit::Pins)));
        assert_eq!(settings.apply(node_pin(1)), Ok(()));
        assert_eq!(settings.full(), None);
    }
}
