//! The project: a song's own settings, its nodes, its mixer and its arrangement, whole
//! together.
//!
//! Each of the three is whole in itself, and so are its modulations and its macros.
//! What a [`Project`] adds is everything that crosses them: a lane plays a rack that
//! can be played, an item plays a node that yields notes, a macro turns what is there
//! to turn, and everything fits inside the song. To change a project, take a
//! [`Draft`], change the draft, and [`Draft::finish`] it.

use crate::address::{Address, Target, Undrivable};
use crate::arrangement::context::ConductorParam;
use crate::arrangement::laid::Lay;
use crate::arrangement::section::{SettingsRef, StandIns};
use crate::arrangement::{self, Arrangement, Part, SheetRef};
use crate::macros::{self, MacroSlot, Macros};
use crate::material::kind::{Kind, ValueUnit};
use crate::material::node;
use crate::material::nodes::{
    self, Halt, Mistyped, Nodes, Reading, Readings, Resolutions, Room, Spent,
};
use crate::material::replacements::Replacements;
use crate::modulation::{self, Modulations};
use crate::song::{self, Song, SongName};
use crate::timing::{Boundary, MAX_BOUNDARY_BARS, MAX_LATE_TOLERANCE};
use cadence_id::{EffectId, ItemId, LaneId, ModulationId, NodeId, RackId};
use cadence_music::bars::{BarMap, Stretch};
use cadence_sound::instrument;
use cadence_sound::mixer::{self, Mixer};
use cadence_sound::param::ParamError;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::ops::Deref;

/// What plays a node that must yield notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    Item(ItemId),
    /// A launch slot of a lane.
    Launch(LaneId),
}

/// What moves a target or holds a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    Modulation(ModulationId),
    Macro(MacroSlot),
    /// The pins of a section or of an instance.
    Pins(SettingsRef),
}

/// What reads a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reader {
    /// Another node, as one of its inputs.
    Node(NodeId),
    /// A setting of the song.
    Song(song::Reader),
    /// Something in the arrangement.
    Arrangement(arrangement::Reader),
    /// A modulation, for the share it moves its target by.
    Modulation(ModulationId),
    /// A filter that follows it.
    Effect(EffectId),
}

/// One change to a project: a change to one of its parts.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Song(song::Edit),
    Nodes(nodes::Edit),
    Mixer(mixer::Edit),
    Arrangement(arrangement::Edit),
    Modulations(modulation::Edit),
    Macros(macros::Edit),
}

impl Edit {
    /// The change that sets the parameter at `address` to a value.
    pub fn set(address: Address, value: f32) -> Self {
        match address {
            Address::Instrument { rack, param } => {
                let edit = instrument::Edit::Set { param, value };
                Self::Mixer(mixer::Edit::Instrument { rack, edit })
            }
            Address::Mixer(param) => Self::Mixer(mixer::Edit::Set { param, value }),
            Address::Node { node, param } => {
                let edit = node::Edit::Set { param, value };
                Self::Nodes(nodes::Edit::Node { node, edit })
            }
            Address::Arrangement(param) => {
                let value = Some(value);
                Self::Arrangement(arrangement::Edit::Set { param, value })
            }
            Address::Song(ConductorParam::Tempo) => Self::Song(song::Edit::Tempo(value)),
            Address::Song(ConductorParam::Feel) => Self::Song(song::Edit::Feel(Some(value))),
            Address::Macro(slot) => Self::Macros(macros::Edit::Turn { slot, value }),
        }
    }

    /// The change that leaves the parameter at `address` unset, to follow what lies
    /// under it. None for a parameter that always has a value.
    pub fn unset(address: Address) -> Option<Self> {
        match address {
            Address::Arrangement(param) => {
                let value = None;
                Some(Self::Arrangement(arrangement::Edit::Set { param, value }))
            }
            Address::Song(ConductorParam::Feel) => Some(Self::Song(song::Edit::Feel(None))),
            Address::Song(ConductorParam::Tempo)
            | Address::Instrument { .. }
            | Address::Mixer(_)
            | Address::Node { .. }
            | Address::Macro(_) => None,
        }
    }
}

impl From<song::Edit> for Edit {
    fn from(edit: song::Edit) -> Self {
        Self::Song(edit)
    }
}

impl From<nodes::Edit> for Edit {
    fn from(edit: nodes::Edit) -> Self {
        Self::Nodes(edit)
    }
}

impl From<mixer::Edit> for Edit {
    fn from(edit: mixer::Edit) -> Self {
        Self::Mixer(edit)
    }
}

impl From<arrangement::Edit> for Edit {
    fn from(edit: arrangement::Edit) -> Self {
        Self::Arrangement(edit)
    }
}

impl From<modulation::Edit> for Edit {
    fn from(edit: modulation::Edit) -> Self {
        Self::Modulations(edit)
    }
}

impl From<macros::Edit> for Edit {
    fn from(edit: macros::Edit) -> Self {
        Self::Macros(edit)
    }
}

/// Why a change to a project was not made, or a draft is not a project.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// A change the song's own settings refused, or a tempo or feel they may not have.
    Song(song::Refused),
    /// A change the nodes refused, or nodes that do not make a graph.
    Nodes(nodes::Refused),
    /// A change the mixer refused.
    Mixer(mixer::Refused),
    /// A change the arrangement refused, or an arrangement not whole in itself.
    Arrangement(arrangement::Refused),
    /// A change the modulations refused.
    Modulations(modulation::Refused),
    /// A change the macros refused.
    Macros(macros::Refused),
    /// A launch that waits for a multiple of no bars, or of more than
    /// [`MAX_BOUNDARY_BARS`].
    LaunchBars(u32),
    /// A late tolerance of more steps than [`MAX_LATE_TOLERANCE`].
    LateTolerance(u32),
    /// A node that is named and is not there.
    NoNode(NodeId),
    /// A lane that is named and is not there.
    NoLane(LaneId),
    /// A harmony that is not a degree curve. `at` is whose it is.
    Harmony { at: SheetRef, node: NodeId },
    /// A lane whose rack is not there, or has nothing to play notes with.
    Unplayable { lane: LaneId, rack: RackId },
    /// An item or a launch slot whose node does not yield notes.
    NotNotes { node: NodeId, by: Player },
    /// A node stood in for by one of another kind.
    StandIn {
        at: SettingsRef,
        node: NodeId,
        stand_in: NodeId,
    },
    /// Nodes that do not make a graph where a section or an instance stands some in.
    StoodIn { at: SettingsRef, why: Mistyped },
    /// More readings to check the sections and instances than
    /// [`Limit::Readings`](arrangement::Limit::Readings) allows. `at` is the section or
    /// instance being checked when they ran out.
    Readings { at: SettingsRef },
    /// A node with no name that nothing reads: no node, and nothing outside the graph.
    /// Nothing could find it again, and finishing a draft does not keep one.
    Unread(NodeId),
    /// A section longer than the song, or an instance or an item of the song's own
    /// sheet ending past its end.
    PastEnd(Part),
    /// A filter that follows a degree curve. It follows notes, a rhythm or a share.
    FilterFollows { effect: EffectId, node: NodeId },
    /// A modulation whose node does not yield a share.
    NotAShare {
        modulation: ModulationId,
        node: NodeId,
    },
    /// A modulation whose curve reads, at any remove, a node whose setting it moves,
    /// directly or through a macro, so that reading the node would never end. `at` is
    /// the section or instance whose stand-ins make it so, or none when it is so
    /// everywhere.
    Feedback {
        modulation: ModulationId,
        at: Option<SettingsRef>,
    },
    /// Something moved or held that may not be.
    Undrivable {
        by: Driver,
        target: Target,
        why: Undrivable,
    },
    /// A parameter held at a value its specification refuses.
    Pinned {
        at: SettingsRef,
        address: Address,
        why: ParamError,
    },
}

impl From<nodes::Refused> for Refused {
    fn from(refused: nodes::Refused) -> Self {
        Self::Nodes(refused)
    }
}

impl From<arrangement::Refused> for Refused {
    fn from(refused: arrangement::Refused) -> Self {
        Self::Arrangement(refused)
    }
}

impl From<song::Refused> for Refused {
    fn from(refused: song::Refused) -> Self {
        Self::Song(refused)
    }
}

impl From<mixer::Refused> for Refused {
    fn from(refused: mixer::Refused) -> Self {
        Self::Mixer(refused)
    }
}

impl From<modulation::Refused> for Refused {
    fn from(refused: modulation::Refused) -> Self {
        Self::Modulations(refused)
    }
}

impl From<macros::Refused> for Refused {
    fn from(refused: macros::Refused) -> Self {
        Self::Macros(refused)
    }
}

/// The parts of a project side by side to read, or with `A` an
/// [`arrangement::Draft`], the parts of a draft of one. What only a whole arrangement
/// answers for, where its bars fall and what plays at a step, is asked only of the
/// parts of a project; a draft may hold instances over each other.
///
/// ```compile_fail
/// let draft = cadence_model::project::Project::sketch().draft();
/// draft.parts().bar_map();
/// ```
#[derive(Debug)]
pub struct Parts<'a, A = Arrangement> {
    pub song: &'a Song,
    pub nodes: &'a nodes::Graph,
    pub mixer: &'a Mixer,
    pub arrangement: &'a A,
    pub modulations: &'a Modulations,
    pub macros: &'a Macros,
}

impl<A> Clone for Parts<'_, A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A> Copy for Parts<'_, A> {}

/// A song: its settings, nodes, mixer, arrangement, modulations and macros, whole
/// together.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    song: Song,
    nodes: Nodes,
    mixer: Mixer,
    arrangement: Arrangement,
    modulations: Modulations,
    macros: Macros,
}

impl Project {
    /// A project of these parts, when they are whole together.
    pub fn new(
        song: Song,
        nodes: Nodes,
        mixer: Mixer,
        arrangement: Arrangement,
        modulations: Modulations,
        macros: Macros,
    ) -> Result<Self, Refused> {
        let project = Self {
            song,
            nodes,
            mixer,
            arrangement,
            modulations,
            macros,
        };
        project.checked(&mut Tally::default())
    }

    /// This project, when its parts are whole together, with the work of checking them
    /// counted in `tally`.
    fn checked(self, tally: &mut Tally) -> Result<Self, Refused> {
        match self.broken(tally) {
            Some(refused) => Err(refused),
            None => Ok(self),
        }
    }

    /// A song with a title, a master and nothing else.
    pub fn titled(title: SongName) -> Self {
        Self {
            song: Song::titled(title),
            nodes: Nodes::default(),
            mixer: Mixer::default(),
            arrangement: Arrangement::default(),
            modulations: Modulations::default(),
            macros: Macros::default(),
        }
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    pub fn nodes(&self) -> &Nodes {
        &self.nodes
    }

    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    pub fn arrangement(&self) -> &Arrangement {
        &self.arrangement
    }

    pub fn modulations(&self) -> &Modulations {
        &self.modulations
    }

    pub fn macros(&self) -> &Macros {
        &self.macros
    }

    /// The parts side by side, which is what answers for an [`Address`].
    pub fn parts(&self) -> Parts<'_> {
        Parts {
            song: &self.song,
            nodes: &self.nodes,
            mixer: &self.mixer,
            arrangement: &self.arrangement,
            modulations: &self.modulations,
            macros: &self.macros,
        }
    }

    /// A copy to change.
    pub fn draft(&self) -> Draft {
        Draft {
            song: self.song.clone(),
            nodes: self.nodes.draft(),
            mixer: self.mixer.clone(),
            arrangement: self.arrangement.draft(),
            modulations: self.modulations.clone(),
            macros: self.macros.clone(),
        }
    }

    /// The project these changes leave, made in order: each is made, and what they
    /// leave is whole.
    pub fn edited(&self, edits: impl IntoIterator<Item = Edit>) -> Result<Self, Refused> {
        let mut draft = self.draft();
        for edit in edits {
            draft.apply(edit)?;
        }
        draft.finish()
    }

    /// The first thing that keeps these parts from being a project together.
    fn broken(&self, tally: &mut Tally) -> Option<Refused> {
        let Self {
            song,
            nodes,
            mixer,
            arrangement,
            modulations,
            macros: _,
        } = self;
        let parts = self.parts();
        if let Some(refused) = song.refused() {
            return Some(Refused::Song(refused));
        }
        match song.timing.launch {
            Boundary::Bars { count } if !(1..=MAX_BOUNDARY_BARS).contains(&count) => {
                return Some(Refused::LaunchBars(count));
            }
            Boundary::Cycle { node } if !nodes.contains(node) => {
                return Some(Refused::NoNode(node));
            }
            Boundary::Now
            | Boundary::Beat
            | Boundary::Bar
            | Boundary::Bars { .. }
            | Boundary::Cycle { .. } => {}
        }
        let late = song.timing.late_tolerance_steps;
        if late > MAX_LATE_TOLERANCE {
            return Some(Refused::LateTolerance(late));
        }

        // Every node resolved once; each that is read is then looked up by identity.
        let resolved = match nodes.resolutions() {
            Ok(resolved) => resolved,
            Err(why) => return Some(Refused::Nodes(nodes::Refused::Mistyped(why))),
        };
        let inputs = nodes.iter().flat_map(|node| node.body().inputs());
        let read: HashSet<NodeId> = inputs.chain(parts.reads()).collect();
        let unread = nodes
            .iter()
            .find(|node| node.name().is_none() && !read.contains(&node.id()));
        if let Some(node) = unread {
            return Some(Refused::Unread(node.id()));
        }
        let kind = |node: NodeId| match resolved.get(node) {
            Some(resolved) => Ok(resolved.kind),
            None => Err(Refused::NoNode(node)),
        };
        let harmony = |at: SheetRef, node: Option<NodeId>| match node.map(|node| (node, kind(node)))
        {
            Some((_, Err(refused))) => Some(refused),
            Some((node, Ok(kind))) if kind != Kind::Values(ValueUnit::Degrees) => {
                Some(Refused::Harmony { at, node })
            }
            _ => None,
        };
        let notes = |node: NodeId, by: Player| match kind(node) {
            Err(refused) => Some(refused),
            Ok(Kind::Notes) => None,
            Ok(_) => Some(Refused::NotNotes { node, by }),
        };

        if let Some(refused) = harmony(SheetRef::Song, song.harmony) {
            return Some(refused);
        }
        for lane in arrangement.lanes() {
            if mixer.instrument(lane.rack).is_none() {
                return Some(Refused::Unplayable {
                    lane: lane.id,
                    rack: lane.rack,
                });
            }
            let by = Player::Launch(lane.id);
            if let Some(refused) = lane.launch.iter().find_map(|launch| notes(launch.node, by)) {
                return Some(refused);
            }
        }
        for (_, item) in arrangement.items() {
            let played = item
                .play()
                .and_then(|play| notes(play.node, Player::Item(item.id())));
            if let Some(refused) = played {
                return Some(refused);
            }
        }

        // Each section's and each instance's own stand-ins are looked at first, each once,
        // before anything is worked out from them: a pair that names a node that is not
        // there, or two of different kinds, is refused for its place there. What each
        // stands in for, and what is built from that, is marked to be read again.
        let sections = arrangement.sections();
        let form = arrangement.form();
        let steps = parts.steps();
        let past = |end: i64| end > steps as i64;
        let readings = &mut tally.readings;
        let mut room = resolved.room();
        for section in sections {
            let at = SettingsRef::Section(section.id);
            if past(i64::from(section.length)) {
                return Some(Refused::PastEnd(Part::Section(section.id)));
            }
            if let Some(refused) = harmony(at.into(), section.settings.conductor.harmony) {
                return Some(refused);
            }
            let held = held_where(
                &resolved,
                &mut room,
                at,
                &section.settings.stand_ins,
                readings,
            );
            if let Err(refused) = held {
                return Some(refused);
            }
        }
        for placed in &form {
            let instance = placed.instance;
            let at = SettingsRef::Instance(instance.id);
            if past(placed.end() as i64) {
                return Some(Refused::PastEnd(Part::Instance(instance.id)));
            }
            if let Some(refused) = harmony(at.into(), instance.settings.conductor.harmony) {
                return Some(refused);
            }
            let held = held_where(
                &resolved,
                &mut room,
                at,
                &instance.settings.stand_ins,
                readings,
            );
            if let Err(refused) = held {
                return Some(refused);
            }
        }

        // Then what each section, and each instance with stand-ins of its own, reads in
        // place of what it stands in for. With none of its own, an instance stands in what
        // its section does, which is checked with the section.
        let mut scopes = Scopes::new(&resolved, room, readings);
        for section in sections {
            let at = SettingsRef::Section(section.id);
            let read = section.settings.stand_ins.replacements(scopes.readings);
            if let Err(refused) = read.and_then(|read| scopes.check(at, read)) {
                return Some(scoped(at, refused));
            }
        }
        for placed in form
            .iter()
            .filter(|placed| !placed.instance.settings.stand_ins.is_empty())
        {
            let at = SettingsRef::Instance(placed.instance.id);
            let read = placed.replacements(scopes.readings);
            if let Err(refused) = read.and_then(|read| scopes.check(at, read)) {
                return Some(scoped(at, refused));
            }
        }
        if let Some(item) = arrangement
            .song()
            .iter()
            .find(|item| past(i64::from(item.end())))
        {
            return Some(Refused::PastEnd(Part::Item(item.id())));
        }

        let gone = |lane: LaneId| arrangement.lane(lane).is_none();
        if let Some(lane) = mixer.lanes().find(|lane| gone(*lane)) {
            return Some(Refused::NoLane(lane));
        }
        for (effect, node) in mixer.followed() {
            match kind(node) {
                Err(refused) => return Some(refused),
                Ok(Kind::Values(ValueUnit::Degrees)) => {
                    return Some(Refused::FilterFollows { effect, node });
                }
                Ok(_) => {}
            }
        }
        for modulation in modulations.iter() {
            match kind(modulation.node) {
                Err(refused) => return Some(refused),
                Ok(Kind::Values(ValueUnit::Normalized)) => {}
                Ok(_) => {
                    return Some(Refused::NotAShare {
                        modulation: modulation.id,
                        node: modulation.node,
                    });
                }
            }
        }

        if let Err(refused) = feedback::feedback(&parts, &scopes.scoped, scopes.readings) {
            return Some(refused);
        }

        let mut driven = parts.driven();
        let undrivable = driven.find_map(|(by, target)| {
            let why = parts.drivable(target).err()?;
            Some(Refused::Undrivable { by, target, why })
        });
        undrivable.or_else(|| {
            let held = arrangement.settings();
            let mut held = held.flat_map(|(at, set)| set.pins.iter().map(move |pin| (at, pin)));
            held.find_map(|(at, (address, value))| {
                let why = parts.check(address, value).err()?;
                Some(Refused::Pinned { at, address, why })
            })
        })
    }
}

/// The work a check of a project or a finish of a draft did, counted as it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tally {
    /// The readings checking the sections and instances spends, held to
    /// [`Limit::Readings`](arrangement::Limit::Readings).
    pub(crate) readings: Readings,
    /// Readings of nodes counted before any is taken away.
    pub(crate) counted: usize,
    /// Readings that went with what read them.
    pub(crate) lowered: usize,
    /// Nodes with no name that nothing read, taken away.
    pub(crate) dropped: usize,
}

impl Default for Tally {
    fn default() -> Self {
        Self {
            readings: Readings::new(arrangement::Limit::Readings.most()),
            counted: 0,
            lowered: 0,
            dropped: 0,
        }
    }
}

/// Looks at each stand-in a section or an instance holds, at `at`, once: each names
/// nodes of `resolved`, and of one kind. Then marks in `room` what it stands in for and
/// what is built from that. Each stand-in is spent from `readings` before it is looked
/// at.
fn held_where(
    resolved: &Resolutions<'_>,
    room: &mut Room,
    at: SettingsRef,
    pairs: &StandIns,
    readings: &mut Readings,
) -> Result<(), Refused> {
    let spent = |Spent| Refused::Readings { at };
    for (node, stand_in) in pairs.iter() {
        readings.spend(Reading::StandIn, 1).map_err(spent)?;
        match (resolved.get(node), resolved.get(stand_in)) {
            (None, _) => return Err(Refused::NoNode(node)),
            (_, None) => return Err(Refused::NoNode(stand_in)),
            (Some(a), Some(b)) if a.kind != b.kind => {
                return Err(Refused::StandIn { at, node, stand_in });
            }
            _ => {}
        }
    }
    let stood_in = pairs.iter().map(|(node, _)| node);
    resolved.touch(room, stood_in, readings).map_err(spent)
}

/// Why reading a section or an instance at `at` stopped, as a refusal of the project.
fn scoped(at: SettingsRef, halt: Halt) -> Refused {
    match halt {
        Halt::Mistyped(why) => Refused::StoodIn { at, why },
        Halt::Spent => Refused::Readings { at },
    }
}

/// The sections and instances that stand some nodes in for others, each checked as it
/// comes, with what each reads in place of them, and the readings checking them spends.
struct Scopes<'r, 't> {
    resolved: &'r Resolutions<'r>,
    room: Room,
    readings: &'t mut Readings,
    /// What each reads in place of the nodes it stands in for, in the order checked, where
    /// it reads otherwise than every one before it: one that reads as another does is
    /// whole there as that one is, and is not checked again.
    scoped: Vec<(SettingsRef, Replacements)>,
    /// Where in `scoped` each set of what is read in place of nodes is, by its hash.
    hashed: HashMap<u64, Vec<usize>>,
    hasher: RandomState,
}

impl<'r, 't> Scopes<'r, 't> {
    /// Sections and instances to check in `room`, where everything any of them stands in
    /// for is marked, spending what checking them reads from `readings`.
    fn new(resolved: &'r Resolutions<'r>, room: Room, readings: &'t mut Readings) -> Self {
        Self {
            resolved,
            room,
            readings,
            scoped: Vec::new(),
            hashed: HashMap::new(),
            hasher: RandomState::new(),
        }
    }

    /// Checks one section or instance, which reads what `replacements` gives in place of
    /// each node it names: every node it reads otherwise than the song resolves there.
    /// One that reads as one before it is not checked again; telling so looks through
    /// what it reads in place of nodes once, and once again for each before it that
    /// looks the same at a glance.
    fn check(&mut self, at: SettingsRef, replacements: Replacements) -> Result<(), Halt> {
        if replacements.is_empty() {
            return Ok(());
        }
        let count = replacements.len();
        self.readings.spend(Reading::StandIn, count)?;
        let hash = self.hasher.hash_one(&replacements);
        for &before in self.hashed.get(&hash).into_iter().flatten() {
            self.readings.spend(Reading::StandIn, count)?;
            if self.scoped[before].1 == replacements {
                return Ok(());
            }
        }
        let resolved = self.resolved;
        resolved.stood_in(&mut self.room, &replacements, self.readings)?;
        self.hashed.entry(hash).or_default().push(self.scoped.len());
        self.scoped.push((at, replacements));
        Ok(())
    }
}

impl<'a> Parts<'a> {
    /// Where each bar of the song starts and what meter it is in.
    pub fn bar_map(&self) -> BarMap {
        let form = self.arrangement.form();
        let stretches = form.iter().filter_map(|placed| {
            Some(Stretch {
                from: u64::from(placed.start()),
                until: placed.end(),
                meter: placed.time_signature()?,
            })
        });
        let stretches: Vec<_> = stretches.collect();
        BarMap::new(self.song.time_signature, &stretches)
            .expect("no two instances of a whole arrangement lie over each other")
    }

    /// How many steps long the song is.
    pub fn steps(&self) -> u64 {
        self.bar_map().bar_start(self.song.bars.get())
    }

    /// What every lane plays or is silent for once the sheets lie over one another.
    pub fn lay(&self) -> Lay<'a> {
        self.arrangement.lay(self.steps())
    }
}

impl<'a, A: Deref<Target = arrangement::Contents>> Parts<'a, A> {
    /// What is arranged, whole or being changed.
    fn arranged(&self) -> &'a arrangement::Contents {
        self.arrangement
    }

    /// Everything that moves or holds something, with what it moves or holds: each
    /// modulation with its target, each macro with each target it turns, and each
    /// section or instance with each parameter it pins.
    pub fn driven(&self) -> impl Iterator<Item = (Driver, Target)> + 'a {
        let modulations = self.modulations.iter();
        let moved = modulations.map(|held| (Driver::Modulation(held.id), held.target));
        let turned = self.macros.iter().flat_map(|(slot, held)| {
            let targets = held.bindings().iter().map(|binding| binding.target());
            targets.map(move |target| (Driver::Macro(slot), target))
        });
        let pinned = self.arranged().settings().flat_map(|(at, set)| {
            let held = set.pins.iter().map(|(address, _)| Target::Param(address));
            held.map(move |target| (Driver::Pins(at), target))
        });
        moved.chain(turned).chain(pinned)
    }

    /// Everything outside the graph that reads a node, with the node, once for each
    /// reading: the song's own settings, the arrangement, a modulation, or a filter of
    /// the mixer.
    fn outside(&self) -> impl Iterator<Item = (Reader, NodeId)> + 'a {
        let song = self.song.readers();
        let song = song.map(|(reader, node)| (Reader::Song(reader), node));
        let arranged = self.arranged().readers();
        let arranged = arranged.map(|(reader, node)| (Reader::Arrangement(reader), node));
        let modulations = self.modulations.iter();
        let moving = modulations.map(|held| (Reader::Modulation(held.id), held.node));
        let followed = self.mixer.followed();
        let followed = followed.map(|(effect, node)| (Reader::Effect(effect), node));
        song.chain(arranged).chain(moving).chain(followed)
    }

    /// Everything that reads a node, with the node, once for each reading: a node
    /// that has it for an input, and everything outside the graph.
    pub fn readers(&self) -> impl Iterator<Item = (Reader, NodeId)> + 'a {
        let nodes = self.nodes.iter().flat_map(|node| {
            let inputs = node.body().inputs();
            inputs.map(move |input| (Reader::Node(node.id()), input))
        });
        nodes.chain(self.outside())
    }

    /// Every node read from outside the graph, once for each reading.
    pub fn reads(&self) -> impl Iterator<Item = NodeId> + 'a {
        self.outside().map(|(_, node)| node)
    }
}

/// A project being changed. Its parts need not be whole together until it is finished.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    song: Song,
    nodes: nodes::Draft,
    mixer: Mixer,
    arrangement: arrangement::Draft,
    modulations: Modulations,
    macros: Macros,
}

impl Draft {
    /// The project this draft has become, when it is whole. Its nodes are checked as
    /// they stand. Then a node with no name that nothing reads is not kept, nothing goes
    /// on moving its settings or standing in for it, and what read another node only to
    /// move it or stand in for it reads it no longer: all of it until nothing more goes,
    /// so that a project is what finishing it again gives, and holds no node
    /// [`Project::new`] refuses as unread.
    pub fn finish(self) -> Result<Project, Refused> {
        self.finish_counting(&mut Tally::default())
    }

    /// Finishes the draft as [`Draft::finish`] does, counting the work in `tally`.
    pub(crate) fn finish_counting(mut self, tally: &mut Tally) -> Result<Project, Refused> {
        self.nodes.check()?;
        let held = self.held();
        self.drop_unread(&held, tally);
        let project = Project {
            song: self.song,
            nodes: self.nodes.finish()?,
            mixer: self.mixer,
            arrangement: self.arrangement.finish()?,
            modulations: self.modulations,
            macros: self.macros,
        };
        project.checked(tally)
    }

    /// The parts as they now stand, side by side.
    pub fn parts(&self) -> Parts<'_, arrangement::Draft> {
        Parts {
            song: &self.song,
            nodes: &self.nodes,
            mixer: &self.mixer,
            arrangement: &self.arrangement,
            modulations: &self.modulations,
            macros: &self.macros,
        }
    }

    /// Makes one change, or refuses it and stays as it was. Whatever moved or held
    /// something the change takes away lets go of it: a modulation stops, a macro
    /// unbinds, a pin is lifted. What the draft is left as need not be a project, and
    /// nothing that crosses its parts is checked here, a modulation that comes round to
    /// what it moves among them: that is for [`Draft::finish`] to say.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        let mut held = self.held();
        self.change(edit)?;
        self.let_go(&mut held);
        Ok(())
    }

    /// One change to one part, with what follows from it in the others.
    fn change(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::Song(edit) => self.song.apply(edit)?,
            Edit::Nodes(nodes::Edit::InsertStage(stage)) => {
                let (id, after) = (stage.id(), stage.body().main());
                self.nodes.apply(nodes::Edit::InsertStage(stage))?;
                // Everything outside the graph that read the input reads the stage.
                // A node the input stands in for, or that stands in for it, is left.
                if let Some(after) = after {
                    self.song.read_instead(after, id);
                    self.arrangement.read_instead(after, id);
                    self.modulations.read_instead(after, id);
                    self.mixer.follow_instead(after, id);
                }
            }
            Edit::Nodes(edit) => self.nodes.apply(edit)?,
            Edit::Mixer(edit) => self.mixer.apply(edit)?,
            Edit::Arrangement(arrangement::Edit::RemoveLane(lane)) => {
                self.arrangement
                    .apply(arrangement::Edit::RemoveLane(lane))?;
                self.mixer.forget_lane(lane);
            }
            Edit::Arrangement(edit) => self.arrangement.apply(edit)?,
            Edit::Modulations(edit) => self.modulations.apply(edit)?,
            Edit::Macros(edit) => self.macros.apply(edit)?,
        }
        Ok(())
    }

    /// Everything moved or held that may be moved as the draft now stands.
    fn held(&self) -> Vec<Target> {
        let parts = self.parts();
        let driven = parts.driven().map(|(_, target)| target);
        driven
            .filter(|target| parts.drivable(*target).is_ok())
            .collect()
    }

    /// Takes away every node with no name that nothing reads, in one pass. Each node's
    /// readings are counted once: by the nodes that read it, and by everything outside
    /// the graph. A node taken away lowers the count of each node it read; lets go of
    /// whatever of `held` moves or holds a setting of its own, which lowers the count of
    /// the curve of each modulation let go; and is stood in for nowhere, which lowers
    /// the count of what stood in for it. A node with no name whose count comes to
    /// nought goes in turn. Past the counting, what it costs is what goes and what that
    /// touches, each node that goes counted in `tally`.
    fn drop_unread(&mut self, held: &[Target], tally: &mut Tally) {
        let graph: &nodes::Graph = &self.nodes;
        let mut readings = vec![0_usize; graph.len()];
        let read = self.parts().readers().map(|(_, node)| node);
        for at in read.filter_map(|node| graph.place(node)) {
            readings[at] += 1;
            tally.counted += 1;
        }
        // What lets go of a node with it, found by the node's place in the list.
        let mut targets: HashMap<usize, Vec<Target>> = HashMap::new();
        for &target in held {
            if let Target::Param(Address::Node { node, .. }) = target {
                if let Some(at) = graph.place(node) {
                    targets.entry(at).or_default().push(target);
                }
            }
        }
        let mut curves: HashMap<Target, Vec<NodeId>> = HashMap::new();
        for modulation in self.modulations.iter() {
            let target = curves.entry(modulation.target).or_default();
            target.push(modulation.node);
        }
        let mut standing: HashMap<usize, Vec<NodeId>> = HashMap::new();
        let settings = self.arrangement.settings();
        for (node, stand_in) in settings.flat_map(|(_, set)| set.stand_ins.iter()) {
            if let Some(at) = graph.place(node) {
                standing.entry(at).or_default().push(stand_in);
            }
        }

        let unnamed: Vec<bool> = graph.iter().map(|node| node.name().is_none()).collect();
        let loose = |at: &usize| unnamed[*at] && readings[*at] == 0;
        let mut pending: Vec<usize> = (0..graph.len()).filter(loose).collect();
        let mut dropped = vec![false; graph.len()];
        let mut gone = HashSet::new();
        let mut lowered = Vec::new();
        while let Some(at) = pending.pop() {
            dropped[at] = true;
            tally.dropped += 1;
            lowered.extend(
                graph
                    .at(at)
                    .into_iter()
                    .flat_map(|node| node.body().inputs()),
            );
            for target in targets.remove(&at).into_iter().flatten() {
                gone.insert(target);
                lowered.extend(curves.remove(&target).into_iter().flatten());
            }
            lowered.extend(standing.remove(&at).into_iter().flatten());
            // Each was counted for the reading it loses, so none is lowered past nought.
            for read in lowered.drain(..).filter_map(|node| graph.place(node)) {
                readings[read] -= 1;
                tally.lowered += 1;
                if unnamed[read] && readings[read] == 0 {
                    pending.push(read);
                }
            }
        }
        if dropped.contains(&true) {
            let dropped: HashSet<NodeId> = self.nodes.take_marked(&dropped).into_iter().collect();
            self.arrangement.forget_nodes(&dropped);
        }
        if !gone.is_empty() {
            self.modulations.forget(&gone);
            self.macros.forget(&gone);
            self.arrangement.forget_pinned(&gone);
        }
    }

    /// Has nothing move or hold those of `held` that are no longer there to move, and
    /// leaves in `held` those that are. Something put on what was never there is left, to
    /// keep the draft from finishing.
    fn let_go(&mut self, held: &mut Vec<Target>) {
        let parts = self.parts();
        let (still, gone): (Vec<_>, Vec<_>) = held
            .drain(..)
            .partition(|target| parts.drivable(*target).is_ok());
        *held = still;
        let gone: HashSet<Target> = gone.into_iter().collect();
        self.modulations.forget(&gone);
        self.macros.forget(&gone);
        self.arrangement.forget_pinned(&gone);
    }
}

mod feedback;

#[cfg(test)]
mod tests;
