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
use crate::arrangement::section::Pins;
use crate::arrangement::{self, Arrangement, Part, SheetRef};
use crate::groove_bank::GrooveBankRef;
use crate::macros::{MacroSlot, Macros};
use crate::material::kind::{Kind, ValueUnit};
use crate::material::nodes::{self, Mistyped, Nodes};
use crate::measures;
use crate::modulation::Modulations;
use crate::timing::{Boundary, LiveTiming, MAX_BOUNDARY_BARS, MAX_LATE_TOLERANCE};
use cadence_id::{EffectId, InstanceId, ItemId, LaneId, ModulationId, NodeId, RackId};
use cadence_music::bars::{BarMap, Stretch};
use cadence_music::key::Key;
use cadence_music::tempo::{BarCount, Bpm};
use cadence_music::time::{EndRule, TimeSignature};
use cadence_notation::name::Name;
use cadence_notation::spec::Refusal;
use cadence_sound::mixer::{EffectKind, Mixer, Strip};
use cadence_sound::param::ParamError;

pub type SongName = Name<120>;

/// What holds for a whole song, wherever a section does not set it otherwise.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: SongName,
    pub key: Key,
    pub tempo: Bpm,
    pub time_signature: TimeSignature,
    /// How long the song is.
    pub bars: BarCount,
    /// The degree curve degree notes follow.
    pub harmony: Option<NodeId>,
    /// The swing every lane plays with.
    pub feel: Option<f32>,
    /// What playback does at the song's end.
    pub end: EndRule,
    pub timing: LiveTiming,
    /// The groove bank its filters follow.
    pub groove_bank: Option<GrooveBankRef>,
}

impl Song {
    /// A song with a title and nothing else decided: D minor, common time, sixteen
    /// bars, and a clock that keeps running past the end.
    pub fn titled(title: SongName) -> Self {
        let d_minor = Key::new(62, vec![0, 2, 3, 5, 7, 8, 10]);
        Self {
            title,
            key: d_minor.expect("D natural minor is a key"),
            tempo: Bpm::clamped(f64::from(measures::SONG_TEMPO)),
            time_signature: TimeSignature::COMMON,
            bars: BarCount::default(),
            harmony: None,
            feel: None,
            end: EndRule::Continue,
            timing: LiveTiming::default(),
            groove_bank: None,
        }
    }

    /// The song's tempo, or its feel when it has one.
    pub fn param(&self, param: ConductorParam) -> Option<f32> {
        match param {
            ConductorParam::Tempo => Some(self.tempo.as_f32()),
            ConductorParam::Feel => self.feel,
        }
    }

    /// Sets the song's tempo or feel to a value its specification accepts.
    pub fn set_param(&mut self, param: ConductorParam, value: f32) -> Result<(), Refusal> {
        param.spec().check(value)?;
        match param {
            ConductorParam::Tempo => self.tempo = Bpm::clamped(f64::from(value)),
            ConductorParam::Feel => self.feel = Some(value),
        }
        Ok(())
    }
}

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
    Pins(SheetRef),
}

/// Why a parameter cannot be left unset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsettable {
    /// Nothing in the project has this address.
    Absent,
    /// The parameter always has a value: nothing lies under it to follow.
    AlwaysSet,
}

/// Why a draft is not a project.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// The nodes do not make a graph.
    Nodes(nodes::Refused),
    /// The arrangement is not whole in itself.
    Arrangement(arrangement::Refused),
    /// A feel the song's specification refuses.
    Feel(Refusal),
    /// A launch that waits for no bars or more than [`MAX_BOUNDARY_BARS`], or a late
    /// tolerance past [`MAX_LATE_TOLERANCE`].
    Timing,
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
        at: SheetRef,
        node: NodeId,
        stand_in: NodeId,
    },
    /// Nodes that do not make a graph where a section or an instance stands some in.
    StoodIn { at: SheetRef, why: Mistyped },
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
    /// Something moved or held that may not be.
    Undrivable {
        by: Driver,
        target: Target,
        why: Undrivable,
    },
    /// A parameter held at a value its specification refuses.
    Pinned {
        at: SheetRef,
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

/// The parts of a project, or of a draft of one, side by side to read.
#[derive(Clone, Copy, Debug)]
pub struct Parts<'a> {
    pub song: &'a Song,
    pub nodes: &'a nodes::Graph,
    pub mixer: &'a Mixer,
    pub arrangement: &'a arrangement::Contents,
    pub modulations: &'a Modulations,
    pub macros: &'a Macros,
}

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
        match project.broken() {
            Some(refused) => Err(refused),
            None => Ok(project),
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

    /// The meter an instance is in, when it or its section sets one.
    fn meter_of(&self, instance: InstanceId) -> Option<TimeSignature> {
        let instance = self.arrangement.instance(instance)?;
        let section = self.arrangement.section(instance.section)?;
        instance
            .conductor
            .time_signature
            .or(section.conductor.time_signature)
    }

    /// Where each bar of the song starts and what meter it is in.
    pub fn bar_map(&self) -> BarMap {
        let stretches: Vec<_> = self
            .arrangement
            .instances()
            .iter()
            .filter_map(|instance| {
                let (from, until) = self.arrangement.span(instance)?;
                Some(Stretch {
                    from: u64::from(from),
                    until: u64::from(until),
                    meter: self.meter_of(instance.id)?,
                })
            })
            .collect();
        BarMap::new(self.song.time_signature, &stretches)
    }

    /// How many steps long the song is.
    pub fn steps(&self) -> u64 {
        self.bar_map().bar_start(self.song.bars.get())
    }

    /// The first thing that keeps these parts from being a project together.
    fn broken(&self) -> Option<Refused> {
        let Self {
            song,
            nodes,
            mixer,
            arrangement,
            modulations,
            macros,
        } = self;
        let parts = self.parts();
        if let Some(Err(refusal)) = song.feel.map(|feel| measures::SWING.check(feel)) {
            return Some(Refused::Feel(refusal));
        }
        let bars_fit = match song.timing.launch {
            Boundary::Bars { count } => (1..=MAX_BOUNDARY_BARS).contains(&count),
            Boundary::Cycle { node } if !nodes.contains(node) => {
                return Some(Refused::NoNode(node))
            }
            Boundary::Now | Boundary::Beat | Boundary::Bar | Boundary::Cycle { .. } => true,
        };
        if !bars_fit || song.timing.late_tolerance_steps > MAX_LATE_TOLERANCE {
            return Some(Refused::Timing);
        }

        let kind = |node: NodeId| match nodes.resolve(node) {
            Ok(resolved) => Ok(resolved.kind),
            Err(_) => Err(Refused::NoNode(node)),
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

        let steps = self.steps();
        let past = |end: i64| end > steps as i64;
        for section in arrangement.sections() {
            let at = SheetRef::Section(section.id);
            if past(i64::from(section.length)) {
                return Some(Refused::PastEnd(Part::Section(section.id)));
            }
            let stood_in = |node| section.stand_ins.get(node);
            if let Some(refused) = harmony(at, section.conductor.harmony)
                .or_else(|| self.stand_ins(at, section.stand_ins.iter(), stood_in))
                .or_else(|| parts.pins(at, &section.pins))
            {
                return Some(refused);
            }
        }
        for instance in arrangement.instances() {
            let at = SheetRef::Instance(instance.id);
            let section = arrangement.section(instance.section);
            let until = arrangement
                .span(instance)
                .map(|(_, until)| i64::from(until));
            if until.is_none_or(past) {
                return Some(Refused::PastEnd(Part::Instance(instance.id)));
            }
            let stood_in = |node| {
                let its_own = instance.stand_ins.get(node);
                its_own.or_else(|| section.and_then(|section| section.stand_ins.get(node)))
            };
            if let Some(refused) = harmony(at, instance.conductor.harmony)
                .or_else(|| self.stand_ins(at, instance.stand_ins.iter(), stood_in))
                .or_else(|| parts.pins(at, &instance.pins))
            {
                return Some(refused);
            }
        }
        if let Some(item) = arrangement
            .song()
            .iter()
            .find(|item| past(i64::from(item.end())))
        {
            return Some(Refused::PastEnd(Part::Item(item.id())));
        }

        let lane = |lane: LaneId| {
            arrangement
                .lane(lane)
                .is_none()
                .then_some(Refused::NoLane(lane))
        };
        if let Some(refused) = mixer
            .ducks()
            .iter()
            .find_map(|duck| lane(duck.source_lane()))
        {
            return Some(refused);
        }
        let strips = mixer.racks().iter().map(|rack| rack.strip());
        for strip in std::iter::once(mixer.master()).chain(strips) {
            let triggers = strip.modulators().iter().filter_map(|m| m.trigger_lane());
            if let Some(refused) = triggers
                .into_iter()
                .find_map(lane)
                .or_else(|| self.followed(strip))
            {
                return Some(refused);
            }
        }

        for modulation in modulations.iter() {
            let by = Driver::Modulation(modulation.id);
            let refused = match kind(modulation.node) {
                Err(refused) => Some(refused),
                Ok(Kind::Values(ValueUnit::Normalized)) => parts.moved(by, modulation.target),
                Ok(_) => Some(Refused::NotAShare {
                    modulation: modulation.id,
                    node: modulation.node,
                }),
            };
            if refused.is_some() {
                return refused;
            }
        }
        let mut bound = macros.iter().flat_map(|(slot, held)| {
            let targets = held.bindings().iter().map(|binding| binding.target());
            targets.map(move |target| (Driver::Macro(slot), target))
        });
        bound.find_map(|(by, target)| parts.moved(by, target))
    }

    /// What is wrong with the stand-ins of one section or instance: a pair of two
    /// kinds, or a graph that does not resolve with all that apply there stood in.
    fn stand_ins(
        &self,
        at: SheetRef,
        pairs: impl Iterator<Item = (NodeId, NodeId)>,
        stood_in: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Option<Refused> {
        let mut any = false;
        for (node, stand_in) in pairs {
            any = true;
            match (self.nodes.resolve(node), self.nodes.resolve(stand_in)) {
                (Err(_), _) => return Some(Refused::NoNode(node)),
                (_, Err(_)) => return Some(Refused::NoNode(stand_in)),
                (Ok(a), Ok(b)) if a.kind != b.kind => {
                    return Some(Refused::StandIn { at, node, stand_in });
                }
                _ => {}
            }
        }
        if !any {
            return None;
        }
        let why = self.nodes.resolves_where(stood_in).err()?;
        Some(Refused::StoodIn { at, why })
    }

    /// What is wrong with the nodes a strip's filters follow.
    fn followed(&self, strip: &Strip) -> Option<Refused> {
        strip.chain().iter().find_map(|device| {
            let EffectKind::Filter(filter) = device.kind() else {
                return None;
            };
            let node = filter.env_node_id?;
            match self.nodes.resolve(node) {
                Err(_) => Some(Refused::NoNode(node)),
                Ok(resolved) if resolved.kind == Kind::Values(ValueUnit::Degrees) => {
                    Some(Refused::FilterFollows {
                        effect: device.id(),
                        node,
                    })
                }
                Ok(_) => None,
            }
        })
    }
}

impl Parts<'_> {
    /// What keeps something from moving a target.
    fn moved(&self, by: Driver, target: Target) -> Option<Refused> {
        let why = self.drivable(target).err()?;
        Some(Refused::Undrivable { by, target, why })
    }

    /// What is wrong with the pins of one section or instance: a parameter that may not
    /// be held, or a value its specification refuses.
    fn pins(&self, at: SheetRef, pins: &Pins) -> Option<Refused> {
        pins.iter().find_map(|(address, value)| {
            let held = self.moved(Driver::Pins(at), address.into());
            held.or_else(|| {
                let why = self.check(address, value).err()?;
                Some(Refused::Pinned { at, address, why })
            })
        })
    }
}

/// A project being changed. Its parts need not be whole together until it is finished.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub song: Song,
    pub nodes: nodes::Draft,
    pub mixer: Mixer,
    pub arrangement: arrangement::Draft,
    pub modulations: Modulations,
    pub macros: Macros,
}

impl Draft {
    /// The project this draft has become, when it is whole.
    pub fn finish(self) -> Result<Project, Refused> {
        Project::new(
            self.song,
            self.nodes.finish()?,
            self.mixer,
            self.arrangement.finish()?,
            self.modulations,
            self.macros,
        )
    }

    /// The parts as they now stand, side by side.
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

    /// Sets the parameter at `address` to a value its specification accepts.
    pub fn set_param(&mut self, address: Address, value: f32) -> Result<(), ParamError> {
        match address {
            Address::Instrument { rack, param } => {
                let instrument = self.mixer.instrument_mut(rack);
                instrument
                    .ok_or(ParamError::Absent)?
                    .set_param(param, value)?;
            }
            Address::Mixer(param) => self.mixer.set_param(param, value)?,
            Address::Node { node, param } => match self.nodes.set_param(node, param, value) {
                Err(nodes::Refused::Param(why)) => return Err(why),
                Err(_) => return Err(ParamError::Absent),
                Ok(()) => {}
            },
            Address::Arrangement(param) => self.arrangement.set_param(param, Some(value))?,
            Address::Song(param) => self.song.set_param(param, value)?,
            Address::Macro(slot) => {
                let held = self.macros.get_mut(slot).ok_or(ParamError::Absent)?;
                held.set_value(value)?;
            }
        }
        Ok(())
    }

    /// Leaves the parameter at `address` unset, to follow what lies under it.
    pub fn unset_param(&mut self, address: Address) -> Result<(), Unsettable> {
        match address {
            Address::Arrangement(param) => match self.arrangement.set_param(param, None) {
                Ok(()) => Ok(()),
                Err(_) => Err(Unsettable::Absent),
            },
            Address::Song(ConductorParam::Feel) => {
                self.song.feel = None;
                Ok(())
            }
            _ if self.parts().contains(address.into()) => Err(Unsettable::AlwaysSet),
            _ => Err(Unsettable::Absent),
        }
    }

    /// Has nothing move or hold what is no longer there to move: modulations stop,
    /// macros let go, and pins are lifted. A send taken away is gone as a rack is.
    pub fn forget_what_is_gone(&mut self) {
        let parts = self.parts();
        let gone = |target: Target| parts.drivable(target).is_err();
        let stopped: Vec<_> = {
            let all = self.modulations.iter();
            all.filter(|held| gone(held.target))
                .map(|held| held.id)
                .collect()
        };
        let let_go: Vec<_> = {
            let bound = self.macros.iter().flat_map(|(slot, held)| {
                let targets = held.bindings().iter().map(|binding| binding.target());
                targets.map(move |target| (slot, target))
            });
            bound.filter(|(_, target)| gone(*target)).collect()
        };
        let lifted = |pins: &Pins| -> Vec<Address> {
            let held = pins.iter().map(|(address, _)| address);
            held.filter(|address| gone((*address).into())).collect()
        };
        let sections: Vec<_> = {
            let all = self.arrangement.sections().iter();
            all.map(|section| (section.id, lifted(&section.pins)))
                .collect()
        };
        let instances: Vec<_> = {
            let all = self.arrangement.instances().iter();
            all.map(|instance| (instance.id, lifted(&instance.pins)))
                .collect()
        };

        for id in stopped {
            self.modulations.remove(id);
        }
        for (slot, target) in let_go {
            if let Some(held) = self.macros.get_mut(slot) {
                held.unbind(target);
            }
        }
        for (id, addresses) in sections {
            if let Some(section) = self.arrangement.section_mut(id) {
                addresses
                    .into_iter()
                    .for_each(|address| section.pins.set(address, None));
            }
        }
        for (id, addresses) in instances {
            if let Some(instance) = self.arrangement.instance_mut(id) {
                addresses
                    .into_iter()
                    .for_each(|address| instance.pins.set(address, None));
            }
        }
    }

    /// Takes a lane away, with everything written for it, everything in the mixer that
    /// followed it, and everything that moved or held what was its.
    pub fn remove_lane(&mut self, lane: LaneId) -> Result<arrangement::lane::Lane, Refused> {
        let removed = self.arrangement.remove_lane(lane)?;
        self.mixer.forget_lane(lane);
        self.forget_what_is_gone();
        Ok(removed)
    }

    /// Takes a node away, has it stood in for nowhere, and has nothing move or hold its
    /// settings. What still reads or plays it keeps the draft from finishing.
    pub fn remove_node(&mut self, node: NodeId) -> Result<crate::material::node::Node, Refused> {
        let removed = self.nodes.remove(node)?;
        self.arrangement.forget_node(node);
        self.forget_what_is_gone();
        Ok(removed)
    }
}

#[cfg(test)]
mod tests;
