//! The project: a song's own settings, its nodes, its mixer and its arrangement, whole
//! together.
//!
//! Each of the three is whole in itself. What a [`Project`] adds is everything that
//! crosses them: a lane plays a rack that can be played, an item plays a node that
//! yields notes, and everything fits inside the song. To change a project, take a
//! [`Draft`], change the draft, and [`Draft::finish`] it.

use crate::arrangement::{self, Arrangement, Part, SheetRef};
use crate::groove_bank::GrooveBankRef;
use crate::material::kind::{Kind, ValueUnit};
use crate::material::nodes::{self, Mistyped, Nodes};
use crate::measures;
use crate::timing::{Boundary, LiveTiming, MAX_BOUNDARY_BARS, MAX_LATE_TOLERANCE};
use cadence_id::{EffectId, InstanceId, ItemId, LaneId, NodeId, RackId};
use cadence_music::bars::{BarMap, Stretch};
use cadence_music::key::Key;
use cadence_music::tempo::{BarCount, Bpm};
use cadence_music::time::{EndRule, TimeSignature};
use cadence_notation::name::Name;
use cadence_notation::spec::Refusal;
use cadence_sound::mixer::{EffectKind, Mixer, Strip};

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
}

/// What plays a node that must yield notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    Item(ItemId),
    /// A launch slot of a lane.
    Launch(LaneId),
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

/// A song: its settings, nodes, mixer and arrangement, whole together.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    song: Song,
    nodes: Nodes,
    mixer: Mixer,
    arrangement: Arrangement,
}

impl Project {
    /// A project of these parts, when they are whole together.
    pub fn new(
        song: Song,
        nodes: Nodes,
        mixer: Mixer,
        arrangement: Arrangement,
    ) -> Result<Self, Refused> {
        let project = Self {
            song,
            nodes,
            mixer,
            arrangement,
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

    /// A copy to change.
    pub fn draft(&self) -> Draft {
        Draft {
            song: self.song.clone(),
            nodes: self.nodes.draft(),
            mixer: self.mixer.clone(),
            arrangement: self.arrangement.draft(),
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
        } = self;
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
        None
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

/// A project being changed. Its parts need not be whole together until it is finished.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub song: Song,
    pub nodes: nodes::Draft,
    pub mixer: Mixer,
    pub arrangement: arrangement::Draft,
}

impl Draft {
    /// The project this draft has become, when it is whole.
    pub fn finish(self) -> Result<Project, Refused> {
        Project::new(
            self.song,
            self.nodes.finish()?,
            self.mixer,
            self.arrangement.finish()?,
        )
    }

    /// Takes a lane away, with everything written for it and everything in the mixer
    /// that followed it.
    pub fn remove_lane(&mut self, lane: LaneId) -> Result<arrangement::lane::Lane, Refused> {
        let removed = self.arrangement.remove_lane(lane)?;
        self.mixer.forget_lane(lane);
        Ok(removed)
    }

    /// Takes a node away, and has it stood in for nowhere. What still reads or plays it
    /// keeps the draft from finishing.
    pub fn remove_node(&mut self, node: NodeId) -> Result<crate::material::node::Node, Refused> {
        let removed = self.nodes.remove(node)?;
        self.arrangement.forget_node(node);
        Ok(removed)
    }
}

#[cfg(test)]
mod tests;
