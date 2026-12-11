//! Core retained-material domain types, constants, and entity lookups.

use super::{BarMap, LiveTiming, MacroControl};
use crate::mixer::{Duck, EffectDevice, EffectKind, OutStrip, Rack, RackRef, RackRole, RackSend};
use crate::music::{EndRule, NoteEvent, StepChange, TimeSignature};
use crate::params::{
    AddressClass, ConductorSlotParam, NodeParam, ParamAddress, ValueMode, VoiceSlotParam,
};
use crate::rack::{PanelPin, PatchCable, RackModule, RackPatch, RackZone};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

pub(super) const MAX_DERIVED_OFFSET: u32 = 1_048_576;

pub const VERSION: u32 = 2;
pub const MAX_BARS: usize = 2048;
pub const MAX_NODES: usize = 4096;
pub const MAX_LITERAL_STEPS: usize = 1024;
pub const MAX_LANES: usize = 32;
pub const MAX_LANE_LAUNCHABLES: usize = 32;
pub const MAX_LAUNCHABLES: usize = 512;
pub const MAX_PLACEMENTS: usize = 4096;
pub const MAX_DEPTH: usize = 32;
pub const MAX_LINKS: usize = 16;
pub const MAX_GLOBAL_MODULATIONS: usize = 256;
pub const MAX_SECTIONS: usize = 256;
/// How many times sections can be placed on the song in all.
pub const MAX_SECTION_INSTANCES: usize = 1024;
pub const MAX_TRANSACTION_EDITS: usize = 16_384;

/// Bounds of scalar transform, voice, and conductor parameters shared by validation,
/// `ParamAddress` normalization, and direct nudging.
pub const TIME_SCALE_FACTOR: RangeInclusive<u16> = 1..=16;
pub const SWING_AMOUNT: RangeInclusive<f32> = 0.0..=0.45;
pub const RATCHET_COUNT: RangeInclusive<u8> = 1..=8;
pub const CHANCE_PROBABILITY: RangeInclusive<f32> = 0.0..=1.0;
pub const EVERY_INTERVAL: RangeInclusive<u16> = 2..=64;
pub const ARP_RATE: RangeInclusive<u8> = 1..=4;
pub const TRANSPOSE_SEMITONES: RangeInclusive<i16> = -96..=96;
pub const DEGREE_OFFSET: RangeInclusive<i16> = -63..=63;
pub const VELOCITY_SCALE: RangeInclusive<f32> = 0.0..=2.0;
pub const TEMPO_BPM: RangeInclusive<f64> =
    crate::dsp::math::MIN_TEMPO_BPM..=crate::dsp::math::MAX_TEMPO_BPM;
pub const SHIFT_STEPS: RangeInclusive<i32> = -64..=64;

pub type Id = u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub title: String,
    pub bpm: f64,
    pub time_signature: TimeSignature,
    pub root_midi: u8,
    pub scale: Vec<i8>,
    pub bars: usize,
    /// The harmony every lane follows: a degree curve added to degree notes where they
    /// enter a chain, read at the song step they sound at. A chain that contains
    /// `TransformOp::Follow` does not also take this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Id>,
    /// The feel every lane plays with: swing on the song's 16th grid, applied after the
    /// chain. A chain with `TransformOp::Swing` does not also take this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
    pub nodes: Vec<Node>,
    /// All user Sound Racks (`Voice`, `Bus`, `Return`).
    pub racks: Vec<Rack>,
    /// Singular terminal `Master` Sound Rack (always present, undeletable).
    pub master: Rack,
    pub lanes: Vec<Lane>,
    /// The sections the song is built from, each defined once.
    pub sections: Vec<Section>,
    /// Where each section is placed on the song. Instances do not overlap.
    pub instances: Vec<SectionInstance>,
    pub ducks: Vec<Duck>,
    pub modulations: Vec<Modulation>,
    /// Assignable Project Macros 1–8 (`index` in `0..8`), omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<MacroControl>,
    /// Launch and live-edit timing defaults.
    #[serde(default, skip_serializing_if = "LiveTiming::is_default")]
    pub timing: LiveTiming,
    /// What song playback does at the end: loop, stop or continue.
    pub end: EndRule,
}

/// One addressable musical node in the shared material graph: a source (`Notes`, `Rhythm`,
/// `Values`, `SeededValues`, `Euclidean`), a transform (`Apply`), or a `Variation`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub body: NodeBody,
}

impl Node {
    pub fn new(id: Id, body: NodeBody) -> Self {
        Self {
            id,
            name: None,
            body,
        }
    }

    pub fn named(id: Id, name: impl Into<String>, body: NodeBody) -> Self {
        Self {
            id,
            name: Some(name.into()),
            body,
        }
    }

    pub fn name_str(&self) -> Option<&str> {
        self.name.as_deref().filter(|n| !n.trim().is_empty())
    }

    pub fn is_named(&self) -> bool {
        self.name_str().is_some()
    }

    pub fn display_name(&self) -> String {
        match self.name_str() {
            Some(name) => name.to_string(),
            None => self.body.summary(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueUnit {
    Degrees,
    Normalized,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValuePoint {
    pub step: u32,
    pub value: f32,
}

crate::define_choice_enum! {
    pub enum ArpMode [array] {
        Up => ("up", "up", ["u"]),
        Down => ("down", "down", ["dn", "d"]),
        UpDown => ("up_down", "up-down", ["updown", "ud", "pingpong"]),
        Random => ("random", "random", ["rand", "rnd", "r"]),
    }
}

/// Transform operation applied inside [`NodeBody::Apply`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransformOp {
    /// Shifts degree-pitched notes by a side degree curve (`main: Notes`, `side[0]: Values(Degrees)`).
    Follow,
    /// Passes `main` notes only where `side[0]` (`Rhythm | Notes`) is active.
    Mask,
    /// Chromatically transposes degree-pitched notes by `semitones` (`-96..=96`).
    Transpose { semitones: i16 },
    /// Multiplies note velocity by constant `scale` (`0.0..=2.0`).
    Velocity { scale: f32 },
    /// Shapes velocity (`side[0]: Values(Normalized)`) and optional gate (`side[1]: Values(Normalized)`).
    Shape,
    /// Attaches a per-note control lock named `target` from `side[0]: Values(Normalized)`.
    Control { target: String },
    /// Generates notes from `main: Values(Degrees)` gated by `side[0]: Rhythm | Notes`.
    NotesFromValues {
        degree_offset: i16,
        velocity: f32,
        gate: f32,
    },
    /// Scales timing by rational ratio `num / den` (`1..=16`).
    TimeScale { num: u16, den: u16 },
    /// Delays odd 16th steps by `amount` (`0.0..=0.45`).
    Swing { amount: f32 },
    /// Subdivides every hit into `count` (`1..=8`) evenly spaced sub-step retriggers.
    Ratchet { count: u8 },
    /// Rotates/shifts any node in time by `steps` 16th-steps.
    Shift { steps: i32 },
    /// Plays any node backwards over its natural period.
    Reverse,
    /// Deterministic per-hit probability gate (`0.0..=1.0`).
    Chance { probability: f32, seed: u32 },
    /// Plays `main` normally and switches to `side[0]` every `interval`-th cycle (`2..=64`).
    Every { interval: u16 },
    /// Arpeggiates held chord notes at `rate` (`1..=4`) sub-step notes per step.
    Arp { mode: ArpMode, rate: u8 },
    /// Folds out-of-range degree pitches by octaves into `[low_midi, high_midi]`.
    RangeFold { low_midi: u8, high_midi: u8 },
    /// Sequences `main` followed by `side[..]` end-to-end (all same type).
    Concat,
    /// Layers `main` and `side[..]` simultaneously (all same `Notes` or `Rhythm` type).
    Stack,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Definition body of a [`Node`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeBody {
    /// Sparse list of authored [`NoteEvent`]s over `length_steps` 16th-steps.
    Notes {
        length_steps: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        events: Vec<NoteEvent>,
    },
    /// Literal boolean rhythm trigger grid (`1..=MAX_LITERAL_STEPS`).
    Rhythm { steps: Vec<bool> },
    /// Breakpoint value curve (`Hold` or `Ramp`) over `period` steps.
    Values {
        unit: ValueUnit,
        period: u32,
        mode: ValueMode,
        points: Vec<ValuePoint>,
    },
    /// Deterministic seeded pseudo-random value source over `period` steps.
    SeededValues {
        unit: ValueUnit,
        period: u32,
        seed: u64,
        min: f32,
        max: f32,
    },
    /// Bjorklund / Bresenham Euclidean rhythm `E(pulses, steps, rotation)`.
    Euclidean {
        pulses: u16,
        steps: u16,
        rotation: i16,
    },
    /// Retained transform over one `main` input node and zero or more `side` input nodes.
    Apply {
        op: TransformOp,
        #[serde(default, skip_serializing_if = "is_false")]
        bypassed: bool,
        main: Id,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        side: Vec<Id>,
    },
    /// Sparse per-step variation over a `base` node, replacing only steps in `changes`.
    Variation {
        base: Id,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changes: Vec<StepChange>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "unit", rename_all = "snake_case")]
pub enum NodeType {
    Notes,
    Rhythm,
    Values(ValueUnit),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum NodeValue {
    Notes(Vec<NoteEvent>),
    Rhythm(bool),
    Value(f32),
}

impl NodeValue {
    pub fn notes(&self) -> Option<&[NoteEvent]> {
        if let Self::Notes(events) = self {
            Some(events.as_slice())
        } else {
            None
        }
    }

    pub fn active(&self) -> bool {
        match self {
            Self::Notes(events) => !events.is_empty(),
            Self::Rhythm(active) => *active,
            Self::Value(_) => false,
        }
    }
}

crate::define_choice_enum! {
    /// The clock a placement or launch slot reads its node on.
    #[derive(Default)]
    pub enum PhaseMode [array] {
        /// Counts on the song's clock, so the material keeps its place against the song.
        #[default]
        Song => ("song", "Song"),
        /// Counts from the first step of the section instance, so every instance sounds the same.
        Section => ("section", "Section", ["sec"]),
        /// Counts from the placement's or launch's own first step.
        Restart => ("restart", "Restart", ["rst"]),
    }
}

impl std::str::FromStr for PhaseMode {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or_else(|| {
            anyhow::anyhow!(
                "Unknown phase mode '{}'; expected song, section, or restart",
                s.trim()
            )
        })
    }
}

/// A key: a root note and the scale built on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub root_midi: u8,
    pub scale: Vec<i8>,
}

/// Optional conductor-level context overrides carried by a [`Section`] or [`SectionInstance`].
/// Conductor slots resolve by time (`Song -> Section -> Instance`, nearest wins).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConductorSlots {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_signature: Option<TimeSignature>,
}

impl ConductorSlots {
    pub fn is_empty(&self) -> bool {
        self.key.is_none()
            && self.harmony.is_none()
            && self.tempo.is_none()
            && self.feel.is_none()
            && self.time_signature.is_none()
    }

    pub fn get_slot(&self, slot: ConductorSlotParam) -> Option<f32> {
        match slot {
            ConductorSlotParam::Tempo => self.tempo.map(|bpm| bpm as f32),
            ConductorSlotParam::Feel => self.feel,
        }
    }

    pub fn set_slot(&mut self, slot: ConductorSlotParam, value: Option<f32>) -> Result<()> {
        if let Some(v) = value {
            slot.validate_native(v)?;
        }
        match slot {
            ConductorSlotParam::Tempo => self.tempo = value.map(f64::from),
            ConductorSlotParam::Feel => self.feel = value,
        }
        Ok(())
    }
}

/// Optional voice-level context carried by a [`Lane`] or [`Placement`].
/// `transpose` adds (`lane + placement`), `dynamics` multiplies (`lane * placement`),
/// and `feel` overrides the conductor feel (`placement -> lane -> conductor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSlots {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transpose: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamics: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
}

impl VoiceSlots {
    pub fn is_empty(&self) -> bool {
        self.transpose.is_none() && self.dynamics.is_none() && self.feel.is_none()
    }

    pub fn get_slot(&self, slot: VoiceSlotParam) -> Option<f32> {
        match slot {
            VoiceSlotParam::Transpose => self.transpose.map(f32::from),
            VoiceSlotParam::Dynamics => self.dynamics,
            VoiceSlotParam::Feel => self.feel,
        }
    }

    pub fn set_slot(&mut self, slot: VoiceSlotParam, value: Option<f32>) -> Result<()> {
        if let Some(v) = value {
            slot.validate_native(v)?;
        }
        match slot {
            VoiceSlotParam::Transpose => self.transpose = value.map(|v| v.round() as i16),
            VoiceSlotParam::Dynamics => self.dynamics = value,
            VoiceSlotParam::Feel => self.feel = value,
        }
        Ok(())
    }
}

/// How a [`Placement`] resolves Conductor context (`key`, `harmony`, and `feel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    content = "instance",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ContextMode {
    /// Read the conductor at each event's own song step (default on the Song sheet).
    #[default]
    Follow,
    /// Read the conductor from the section instance the item belongs to, across its whole span
    /// including pickups and tails (default in a Section or SectionInstance override).
    Own,
    /// Anchor conductor resolution to a specific section instance ID.
    Instance(Id),
}

impl ContextMode {
    pub fn is_follow(&self) -> bool {
        matches!(self, Self::Follow)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Follow => "Follow",
            Self::Own => "Own",
            Self::Instance(_) => "Instance",
        }
    }
}

/// A launchable node slot on a [`Lane`]: a node ID with its phase clock and offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launchable {
    pub node: Id,
    #[serde(default)]
    pub phase: PhaseMode,
    #[serde(default, skip_serializing_if = "offset_is_zero")]
    pub offset_steps: i32,
}

impl Launchable {
    pub fn new(node: Id) -> Self {
        Self {
            node,
            phase: PhaseMode::Song,
            offset_steps: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub id: Id,
    pub node: Id,
    /// Start step in its sheet's clock: non-negative on the song (`Lane.placements`),
    /// signed inside a section or instance (negative for pickups).
    pub start_step: i32,
    pub length_steps: u32,
    #[serde(default)]
    pub phase: PhaseMode,
    #[serde(default, skip_serializing_if = "offset_is_zero")]
    pub offset_steps: i32,
    #[serde(default, skip_serializing_if = "ContextMode::is_follow")]
    pub context: ContextMode,
    #[serde(default, skip_serializing_if = "VoiceSlots::is_empty")]
    pub voice: VoiceSlots,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<StepChange>,
}

/// One voice line in the arrangement: names its target Voice Rack, carries voice context slots,
/// launchable nodes, and song-sheet placements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub id: Id,
    pub name: String,
    pub rack: Id,
    #[serde(default, skip_serializing_if = "VoiceSlots::is_empty")]
    pub voice: VoiceSlots,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch: Vec<Launchable>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<Placement>,
}

/// Scope that supplied a material node override during evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeOverrideScope {
    /// Shared across every visit of this section (`Section::node_overrides`).
    Section(Id),
    /// Local to a single visit (`SectionInstance::node_overrides`).
    Instance(Id),
}

/// A named stretch of music, defined once and placed on the song as instances.
/// Carries conductor context, pinned section parameter values, scoped material
/// node overrides, and lane items.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub id: Id,
    pub name: String,
    pub length_steps: u32,
    #[serde(default, skip_serializing_if = "ConductorSlots::is_empty")]
    pub conductor: ConductorSlots,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<(ParamAddress, f32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_overrides: Vec<(Id, Id)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

impl Section {
    /// A section that sets no conductor overrides, no section values, no node overrides,
    /// and plays no items.
    pub fn new(id: Id, name: impl Into<String>, length_steps: u32) -> Self {
        Self {
            id,
            name: name.into(),
            length_steps,
            conductor: ConductorSlots::default(),
            values: Vec::new(),
            node_overrides: Vec::new(),
            items: Vec::new(),
        }
    }
}

/// One entry on a section or instance sheet: either a placed node or explicit silence
/// that covers lower sheets on its lane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Item {
    Play {
        lane: Id,
        placement: Placement,
    },
    Silence {
        id: Id,
        lane: Id,
        start_step: i32,
        length_steps: u32,
    },
}

fn offset_is_zero(offset: &i32) -> bool {
    *offset == 0
}

impl Item {
    pub fn id(&self) -> Id {
        match self {
            Self::Play { placement, .. } => placement.id,
            Self::Silence { id, .. } => *id,
        }
    }

    pub fn lane(&self) -> Id {
        match self {
            Self::Play { lane, .. } | Self::Silence { lane, .. } => *lane,
        }
    }

    pub fn start_step(&self) -> i32 {
        match self {
            Self::Play { placement, .. } => placement.start_step,
            Self::Silence { start_step, .. } => *start_step,
        }
    }

    pub fn length_steps(&self) -> u32 {
        match self {
            Self::Play { placement, .. } => placement.length_steps,
            Self::Silence { length_steps, .. } => *length_steps,
        }
    }

    pub fn end_step(&self) -> Option<i32> {
        i32::try_from(self.length_steps())
            .ok()
            .and_then(|len| self.start_step().checked_add(len))
    }

    pub fn as_play(&self) -> Option<&Placement> {
        match self {
            Self::Play { placement, .. } => Some(placement),
            Self::Silence { .. } => None,
        }
    }

    pub fn as_play_mut(&mut self) -> Option<&mut Placement> {
        match self {
            Self::Play { placement, .. } => Some(placement),
            Self::Silence { .. } => None,
        }
    }

    pub fn is_silence(&self) -> bool {
        matches!(self, Self::Silence { .. })
    }

    /// The placement this item makes in an instance that starts at `instance_start`,
    /// or `None` when this item is explicit silence. Preserves `context` and `voice`.
    pub fn placed(&self, instance_start: u32) -> Option<Placement> {
        let Self::Play { placement, .. } = self else {
            return None;
        };
        let origin = instance_start as i32;
        let (phase, offset_steps) = match placement.phase {
            // The section's clock is the song's clock counted from the instance's first
            // step, so the placement keeps its place against the section when it is moved.
            PhaseMode::Section => (PhaseMode::Song, placement.offset_steps - origin),
            PhaseMode::Restart => (PhaseMode::Restart, placement.offset_steps),
            PhaseMode::Song => (PhaseMode::Song, placement.offset_steps),
        };
        Some(Placement {
            id: placement.id,
            node: placement.node,
            start_step: origin + placement.start_step,
            length_steps: placement.length_steps,
            phase,
            offset_steps,
            context: placement.context,
            voice: placement.voice,
            exceptions: placement.exceptions.clone(),
        })
    }

    /// The `Play` item that plays, in an instance starting at `instance_start`, what
    /// `placement` plays on the song there. Preserves `context` and `voice`.
    pub fn from_placed(lane: Id, placement: &Placement, instance_start: u32) -> Self {
        let origin = instance_start as i32;
        let start_step = placement.start_step - origin;
        let (phase, offset_steps) = match placement.phase {
            // The song's clock at the instance's first step, carried in the offset.
            PhaseMode::Song => (PhaseMode::Section, placement.offset_steps + origin),
            PhaseMode::Section => (PhaseMode::Section, placement.offset_steps),
            PhaseMode::Restart => (PhaseMode::Restart, placement.offset_steps),
        };
        Self::Play {
            lane,
            placement: Placement {
                id: placement.id,
                node: placement.node,
                start_step,
                length_steps: placement.length_steps,
                phase,
                offset_steps,
                context: placement.context,
                voice: placement.voice,
                exceptions: placement.exceptions.clone(),
            },
        }
    }

    /// This item changed to be what `placement` is on the song, in an instance starting at
    /// `instance_start`. An item on the song's own clock stays on it.
    pub fn rewritten(&self, lane: Id, placement: &Placement, instance_start: u32) -> Self {
        let mut item = Self::from_placed(lane, placement, instance_start);
        if let (
            Self::Play {
                placement: prev, ..
            },
            Self::Play {
                placement: next, ..
            },
        ) = (self, &mut item)
        {
            if prev.phase == PhaseMode::Song && placement.phase == PhaseMode::Song {
                next.phase = PhaseMode::Song;
                next.offset_steps = placement.offset_steps;
            }
        }
        item
    }
}

/// One placing of a section on the song, with optional instance-local conductor,
/// section-value, material node, and item overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionInstance {
    pub id: Id,
    pub section: Id,
    pub start_step: u32,
    #[serde(default, skip_serializing_if = "ConductorSlots::is_empty")]
    pub conductor: ConductorSlots,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<(ParamAddress, f32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_overrides: Vec<(Id, Id)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<Item>,
}

impl SectionInstance {
    /// An instance that plays its section as defined.
    pub fn new(id: Id, section: Id, start_step: u32) -> Self {
        Self {
            id,
            section,
            start_step,
            conductor: ConductorSlots::default(),
            values: Vec::new(),
            node_overrides: Vec::new(),
            overrides: Vec::new(),
        }
    }
}

/// Global value-curve modulation driving any automatable [`ParamAddress`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modulation {
    pub id: Id,
    pub name: String,
    pub target: ParamAddress,
    pub node: Id,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EventOrigin {
    pub song_step: u32,
    pub lane: Id,
    pub placement: Id,
    pub node: Id,
    pub rack: Id,
    pub pattern_time: i64,
    pub local_exception: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PreviewStep {
    pub time: i64,
    pub value: NodeValue,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Consumer {
    pub kind: String,
    pub id: Id,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlacementSample {
    pub lane: Id,
    pub placement: Id,
    pub node: Id,
    pub rack: Id,
    pub song_step: u32,
    pub pattern_time: i64,
    pub events: Vec<NoteEvent>,
    pub eligible: bool,
    pub local_exception: bool,
}

/// Persistent edits only. Platform IO and transport remain application actions.
/// IDs are supplied by the session allocator and never recycle through undo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    PutNode {
        node: Node,
    },
    RemoveNode {
        id: Id,
    },
    RenameNode {
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    SetNote {
        node: Id,
        step: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        events: Vec<NoteEvent>,
    },
    SetRhythm {
        node: Id,
        step: usize,
        active: bool,
    },
    SetValue {
        node: Id,
        step: u32,
        value: Option<f32>,
    },
    ResizeNode {
        node: Id,
        length: usize,
    },
    ForkNode {
        source: Id,
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    FreezeNode {
        source: Id,
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        start: i64,
        length: usize,
    },
    SetVariationStep {
        node: Id,
        step: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        events: Option<Vec<NoteEvent>>,
    },
    SetNodeBypass {
        node: Id,
        bypassed: bool,
    },
    CreateRack {
        rack: Rack,
    },
    UpdateRackMeta {
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<RackRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sends: Option<Vec<RackSend>>,
    },
    UpdateRackVoice {
        id: Id,
        voice: RackPatch,
    },
    AddRackZone {
        rack: Id,
        zone: RackZone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemoveRackZone {
        rack: Id,
        zone: u16,
    },
    ReorderRackZone {
        rack: Id,
        zone: u16,
        target_index: usize,
    },
    AddRackModule {
        rack: Id,
        zone: u16,
        module: RackModule,
    },
    RemoveRackModule {
        rack: Id,
        zone: u16,
        module: u16,
    },
    RenameRackModule {
        rack: Id,
        zone: u16,
        module: u16,
        name: String,
    },
    SetRackModuleBypass {
        rack: Id,
        zone: u16,
        module: u16,
        bypassed: bool,
    },
    SetRackZoneMuted {
        rack: Id,
        zone: u16,
        muted: bool,
    },
    SetRackZoneSolo {
        rack: Id,
        zone: u16,
        solo: bool,
    },
    ConnectCable {
        rack: Id,
        zone: u16,
        cable: PatchCable,
    },
    DisconnectCable {
        rack: Id,
        zone: u16,
        cable: u16,
    },
    PinPanelControl {
        rack: Id,
        pin: PanelPin,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    UnpinPanelControl {
        rack: Id,
        index: usize,
    },
    RemoveRack {
        id: Id,
    },
    PutLane {
        lane: Lane,
    },
    RemoveLane {
        id: Id,
    },
    ReorderLane {
        lane: Id,
        target_index: usize,
    },
    AddLaunchable {
        lane: Id,
        entry: Launchable,
    },
    DropLaunchable {
        lane: Id,
        node: Id,
    },
    PutPlacement {
        lane: Id,
        placement: Placement,
    },
    RemovePlacement {
        id: Id,
    },
    SetException {
        placement: Id,
        step: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        events: Option<Vec<NoteEvent>>,
    },
    PutSection {
        section: Section,
    },
    /// Remove a section and every instance of it.
    RemoveSection {
        id: Id,
    },
    /// Place a section on the song, or move/update an instance.
    PutInstance {
        instance: SectionInstance,
    },
    RemoveInstance {
        id: Id,
    },
    SetSectionValue {
        section: Id,
        address: ParamAddress,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f32>,
    },
    SetInstanceValue {
        instance: Id,
        address: ParamAddress,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f32>,
    },
    /// Substitute `target` with `replacement` across every visit of `section` (`None` clears).
    SetSectionNodeOverride {
        section: Id,
        target: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replacement: Option<Id>,
    },
    /// Substitute `target` with `replacement` inside one visit `instance` (`None` clears).
    SetInstanceNodeOverride {
        instance: Id,
        target: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replacement: Option<Id>,
    },
    AddEffect {
        rack: RackRef,
        device: EffectDevice,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemoveEffect {
        device: Id,
    },
    MoveEffect {
        device: Id,
        target_rack: RackRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_slot: Option<usize>,
    },
    UpdateEffect {
        device: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bypassed: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<EffectKind>,
    },
    AddRackModulator {
        rack: RackRef,
        modulator: crate::mixer::RackModulator,
    },
    RemoveRackModulator {
        rack: RackRef,
        modulator: u16,
    },
    UpdateRackModulator {
        rack: RackRef,
        modulator: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bypassed: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger_lane: Option<Option<Id>>,
    },
    AddRackModLink {
        rack: RackRef,
        link: crate::mixer::RackModLink,
    },
    RemoveRackModLink {
        rack: RackRef,
        link: u16,
    },
    SetParam {
        address: ParamAddress,
        value: f32,
    },
    PutModulation {
        modulation: Modulation,
    },
    RemoveModulation {
        id: Id,
    },
    PutDuck {
        duck: Duck,
    },
    RemoveDuck {
        id: Id,
    },
    SetTempo {
        bpm: f64,
    },
    SetTimeSignature {
        time_signature: TimeSignature,
    },
    SetKey {
        root_midi: u8,
        scale: Vec<i8>,
    },
    /// Set or clear the harmony every lane follows.
    SetHarmony {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<Id>,
    },
    /// Set or clear the feel every lane plays with.
    SetFeel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        amount: Option<f32>,
    },
    SetEndRule {
        end: EndRule,
    },
    SetBars {
        bars: usize,
    },
    RenameProject {
        title: String,
    },
    SetLiveTiming {
        timing: LiveTiming,
    },
    SetMacroValue {
        index: u8,
        value: f32,
    },
    PutMacro {
        macro_control: MacroControl,
    },
    RemoveMacro {
        index: u8,
    },
}

impl TransformOp {
    /// True when bypassing this transform preserves its output type and static period
    /// (every transform except `NotesFromValues`, `TimeScale`, `Every`, `Concat`, and `Stack`).
    pub fn can_bypass(&self) -> bool {
        !matches!(
            self,
            Self::NotesFromValues { .. }
                | Self::TimeScale { .. }
                | Self::Every { .. }
                | Self::Concat
                | Self::Stack
        )
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Follow => "Follow",
            Self::Mask => "Mask",
            Self::Transpose { .. } => "Transpose",
            Self::Velocity { .. } => "Velocity",
            Self::Shape => "Shape",
            Self::Control { .. } => "Control",
            Self::NotesFromValues { .. } => "Notes from values",
            Self::TimeScale { .. } => "Time scale",
            Self::Swing { .. } => "Swing",
            Self::Ratchet { .. } => "Ratchet",
            Self::Shift { .. } => "Shift",
            Self::Reverse => "Reverse",
            Self::Chance { .. } => "Chance",
            Self::Every { .. } => "Every",
            Self::Arp { .. } => "Arp",
            Self::RangeFold { .. } => "Range fold",
            Self::Concat => "Concat",
            Self::Stack => "Stack",
        }
    }

    /// Transform label followed by its primary parameters, such as `Chance 30%` or `Time scale ×3`.
    pub fn summary(&self) -> String {
        let label = self.label();
        match self {
            Self::Transpose { semitones } => format!("{label} {semitones:+} st"),
            Self::Velocity { scale } => format!("{label} {}%", percent(*scale)),
            Self::Control { target } if !target.trim().is_empty() => format!("{label} {target}"),
            Self::NotesFromValues { degree_offset, .. } if *degree_offset != 0 => {
                format!("{label} {degree_offset:+}")
            }
            Self::TimeScale { num, den } if *den == 1 => format!("{label} ×{num}"),
            Self::TimeScale { num, den } => format!("{label} ×{num}/{den}"),
            Self::Swing { amount } => format!("{label} {}%", percent(*amount)),
            Self::Ratchet { count } => format!("{label} ×{count}"),
            Self::Shift { steps } => format!("{label} {steps:+}"),
            Self::Chance { probability, .. } => format!("{label} {}%", percent(*probability)),
            Self::Every { interval } => format!("{label} {interval}"),
            Self::Arp { mode, rate } => format!("{label} {} ×{rate}", mode.label()),
            Self::RangeFold {
                low_midi,
                high_midi,
            } => format!(
                "{label} {}–{}",
                crate::music::note_name(*low_midi),
                crate::music::note_name(*high_midi)
            ),
            _ => label.to_string(),
        }
    }

    /// The same transform with its primary scalar parameter moved `direction` fine or coarse
    /// increments inside its bounds. `None` when the transform has no scalar nudge parameter.
    pub fn nudged(&self, direction: i32, coarse: bool) -> Option<Self> {
        let mut next = self.clone();
        if let Some(param) = self.primary_node_param() {
            if param == NodeParam::RangeLow {
                return None;
            }
            let current = self.read_param(param)?;
            let dir = direction.clamp(-1, 1) as i8;
            let stepped = param.nudge_native(current, dir, coarse);
            next.write_param(param, stepped).ok()?;
            return Some(next);
        }
        match &mut next {
            Self::TimeScale { num, .. } => {
                *num = step_int(
                    *num,
                    direction,
                    if coarse { 4 } else { 1 },
                    &TIME_SCALE_FACTOR,
                );
                Some(next)
            }
            Self::Every { interval } => {
                *interval = step_int(
                    *interval,
                    direction,
                    if coarse { 4 } else { 1 },
                    &EVERY_INTERVAL,
                );
                Some(next)
            }
            _ => None,
        }
    }

    /// Automatable [`NodeParam`]s exposed by this transform.
    pub fn supported_params(&self) -> &'static [NodeParam] {
        match self {
            Self::Transpose { .. } => &[NodeParam::Transpose],
            Self::Velocity { .. } => &[NodeParam::Velocity],
            Self::Swing { .. } => &[NodeParam::SwingAmount],
            Self::Ratchet { .. } => &[NodeParam::RatchetCount],
            Self::Shift { .. } => &[NodeParam::ShiftSteps],
            Self::Chance { .. } => &[NodeParam::ChanceProb],
            Self::Arp { .. } => &[NodeParam::ArpRate],
            Self::RangeFold { .. } => &[NodeParam::RangeLow, NodeParam::RangeHigh],
            Self::NotesFromValues { .. } => &[
                NodeParam::DegreeOffset,
                NodeParam::NotesVel,
                NodeParam::NotesGate,
            ],
            Self::Follow
            | Self::Mask
            | Self::Shape
            | Self::Control { .. }
            | Self::TimeScale { .. }
            | Self::Reverse
            | Self::Every { .. }
            | Self::Concat
            | Self::Stack => &[],
        }
    }

    /// Primary automatable [`NodeParam`] of this transform, if any.
    pub fn primary_node_param(&self) -> Option<NodeParam> {
        self.supported_params().first().copied()
    }

    /// Read a native-unit parameter value from this transform.
    pub fn read_param(&self, param: NodeParam) -> Option<f32> {
        match (self, param) {
            (Self::Transpose { semitones }, NodeParam::Transpose) => Some(f32::from(*semitones)),
            (Self::Velocity { scale }, NodeParam::Velocity) => Some(*scale),
            (Self::Swing { amount }, NodeParam::SwingAmount) => Some(*amount),
            (Self::Ratchet { count }, NodeParam::RatchetCount) => Some(f32::from(*count)),
            (Self::Shift { steps }, NodeParam::ShiftSteps) => Some(*steps as f32),
            (Self::Chance { probability, .. }, NodeParam::ChanceProb) => Some(*probability),
            (Self::Arp { rate, .. }, NodeParam::ArpRate) => Some(f32::from(*rate)),
            (Self::RangeFold { low_midi, .. }, NodeParam::RangeLow) => Some(f32::from(*low_midi)),
            (Self::RangeFold { high_midi, .. }, NodeParam::RangeHigh) => {
                Some(f32::from(*high_midi))
            }
            (Self::NotesFromValues { degree_offset, .. }, NodeParam::DegreeOffset) => {
                Some(f32::from(*degree_offset))
            }
            (Self::NotesFromValues { velocity, .. }, NodeParam::NotesVel) => Some(*velocity),
            (Self::NotesFromValues { gate, .. }, NodeParam::NotesGate) => Some(*gate),
            _ => None,
        }
    }

    /// Write a validated native-unit parameter value onto this transform.
    pub fn write_param(&mut self, param: NodeParam, value: f32) -> Result<()> {
        param.validate_native(value)?;
        match (self, param) {
            (Self::Transpose { semitones }, NodeParam::Transpose) => {
                *semitones = value.round() as i16;
            }
            (Self::Velocity { scale }, NodeParam::Velocity) => {
                *scale = value;
            }
            (Self::Swing { amount }, NodeParam::SwingAmount) => {
                *amount = value;
            }
            (Self::Ratchet { count }, NodeParam::RatchetCount) => {
                *count = value.round() as u8;
            }
            (Self::Shift { steps }, NodeParam::ShiftSteps) => {
                *steps = value.round() as i32;
            }
            (Self::Chance { probability, .. }, NodeParam::ChanceProb) => {
                *probability = value;
            }
            (Self::Arp { rate, .. }, NodeParam::ArpRate) => {
                *rate = value.round() as u8;
            }
            (
                Self::RangeFold {
                    low_midi,
                    high_midi,
                },
                NodeParam::RangeLow,
            ) => {
                let next_low = value.round() as u8;
                anyhow::ensure!(
                    next_low <= *high_midi && (*high_midi - next_low) >= 11,
                    "RangeFold low_midi ({next_low}) must leave at least one octave below high_midi ({})",
                    *high_midi
                );
                *low_midi = next_low;
            }
            (
                Self::RangeFold {
                    low_midi,
                    high_midi,
                },
                NodeParam::RangeHigh,
            ) => {
                let next_high = value.round() as u8;
                anyhow::ensure!(
                    *low_midi <= next_high && (next_high - *low_midi) >= 11,
                    "RangeFold high_midi ({next_high}) must leave at least one octave above low_midi ({})",
                    *low_midi
                );
                *high_midi = next_high;
            }
            (Self::NotesFromValues { degree_offset, .. }, NodeParam::DegreeOffset) => {
                *degree_offset = value.round() as i16;
            }
            (Self::NotesFromValues { velocity, .. }, NodeParam::NotesVel) => {
                *velocity = value;
            }
            (Self::NotesFromValues { gate, .. }, NodeParam::NotesGate) => {
                *gate = value;
            }
            (op, _) => {
                bail!(
                    "Transform '{}' does not support parameter {}",
                    op.label(),
                    param.label()
                );
            }
        }
        Ok(())
    }
}

impl NodeBody {
    pub fn is_source(&self) -> bool {
        !matches!(self, Self::Apply { .. } | Self::Variation { .. })
    }

    pub fn is_literal(&self) -> bool {
        matches!(
            self,
            Self::Notes { .. } | Self::Rhythm { .. } | Self::Values { .. } | Self::Euclidean { .. }
        )
    }

    pub fn can_bypass(&self) -> bool {
        matches!(self, Self::Apply { op, .. } if op.can_bypass())
    }

    pub fn is_bypassed(&self) -> bool {
        matches!(self, Self::Apply { bypassed: true, .. })
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Notes { .. } => "Notes",
            Self::Rhythm { .. } => "Rhythm",
            Self::Values { .. } => "Values",
            Self::SeededValues { .. } => "Seeded values",
            Self::Euclidean { .. } => "Euclidean",
            Self::Apply { op, .. } => op.label(),
            Self::Variation { .. } => "Variation",
        }
    }

    /// Node label followed by its primary parameters, such as `Chance 30%` or `Euclidean 3/8`.
    pub fn summary(&self) -> String {
        match self {
            Self::Euclidean {
                pulses,
                steps,
                rotation,
            } if *rotation != 0 => format!("Euclidean {pulses}/{steps} {rotation:+}"),
            Self::Euclidean { pulses, steps, .. } => format!("Euclidean {pulses}/{steps}"),
            Self::Apply { op, .. } => op.summary(),
            Self::Variation { changes, .. } if !changes.is_empty() => {
                format!("Variation ({})", changes.len())
            }
            _ => self.label().to_string(),
        }
    }

    pub fn nudged(&self, direction: i32, coarse: bool) -> Option<Self> {
        match self {
            Self::Apply {
                op,
                bypassed,
                main,
                side,
            } => op.nudged(direction, coarse).map(|next_op| Self::Apply {
                op: next_op,
                bypassed: *bypassed,
                main: *main,
                side: side.clone(),
            }),
            Self::Euclidean {
                pulses,
                steps,
                rotation,
            } => Some(Self::Euclidean {
                pulses: step_int(
                    *pulses,
                    direction,
                    if coarse { 4 } else { 1 },
                    &(0..=*steps),
                ),
                steps: *steps,
                rotation: *rotation,
            }),
            _ => None,
        }
    }

    pub fn supported_params(&self) -> &'static [NodeParam] {
        match self {
            Self::Apply { op, .. } => op.supported_params(),
            _ => &[],
        }
    }

    pub fn primary_node_param(&self) -> Option<NodeParam> {
        match self {
            Self::Apply { op, .. } => op.primary_node_param(),
            _ => None,
        }
    }

    pub fn read_param(&self, param: NodeParam) -> Option<f32> {
        match self {
            Self::Apply { op, .. } => op.read_param(param),
            _ => None,
        }
    }

    pub fn write_param(&mut self, param: NodeParam, value: f32) -> Result<()> {
        match self {
            Self::Apply { op, .. } => op.write_param(param, value),
            other => bail!(
                "Node '{}' does not support parameter {}",
                other.label(),
                param.label()
            ),
        }
    }

    /// All upstream node IDs read by this node (`main` first, then `side` inputs, or `[base]`).
    pub fn sources(&self) -> Vec<Id> {
        match self {
            Self::Apply { main, side, .. } => {
                let mut out = Vec::with_capacity(1 + side.len());
                out.push(*main);
                out.extend_from_slice(side);
                out
            }
            Self::Variation { base, .. } => vec![*base],
            _ => Vec::new(),
        }
    }

    /// The primary upstream node this node passes through (`main` for `Apply`, `base` for `Variation`).
    pub fn main_source(&self) -> Option<Id> {
        match self {
            Self::Apply { main, .. } => Some(*main),
            Self::Variation { base, .. } => Some(*base),
            _ => None,
        }
    }

    /// Side-input node IDs for `Apply`, empty for sources and variations.
    pub fn side_sources(&self) -> &[Id] {
        match self {
            Self::Apply { side, .. } => side.as_slice(),
            _ => &[],
        }
    }

    /// The same node body reading its main input from `source`. `None` for source nodes.
    pub fn with_main_source(&self, source: Id) -> Option<Self> {
        match self {
            Self::Apply {
                op, bypassed, side, ..
            } => Some(Self::Apply {
                op: op.clone(),
                bypassed: *bypassed,
                main: source,
                side: side.clone(),
            }),
            Self::Variation { changes, .. } => Some(Self::Variation {
                base: source,
                changes: changes.clone(),
            }),
            _ => None,
        }
    }

    /// Upstream node IDs paired with their human-readable role labels.
    pub fn source_roles(&self) -> Vec<(Id, &'static str)> {
        match self {
            Self::Variation { base, .. } => vec![(*base, "Base")],
            Self::Apply { op, main, side, .. } => {
                let mut out = Vec::with_capacity(1 + side.len());
                match op {
                    TransformOp::Follow => {
                        out.push((*main, "Notes"));
                        if let Some(&harmony) = side.first() {
                            out.push((harmony, "Degrees"));
                        }
                    }
                    TransformOp::Mask => {
                        out.push((*main, "Notes"));
                        if let Some(&mask) = side.first() {
                            out.push((mask, "Mask"));
                        }
                    }
                    TransformOp::Transpose { .. } => out.push((*main, "Transposed")),
                    TransformOp::Velocity { .. } => out.push((*main, "Velocity")),
                    TransformOp::Shape => {
                        out.push((*main, "Notes"));
                        if let Some(&vel) = side.first() {
                            out.push((vel, "Velocity"));
                        }
                        if let Some(&gate) = side.get(1) {
                            out.push((gate, "Gate"));
                        }
                    }
                    TransformOp::Control { .. } => {
                        out.push((*main, "Notes"));
                        if let Some(&ctrl) = side.first() {
                            out.push((ctrl, "Control"));
                        }
                    }
                    TransformOp::NotesFromValues { .. } => {
                        out.push((*main, "Degrees"));
                        if let Some(&rhythm) = side.first() {
                            out.push((rhythm, "Rhythm"));
                        }
                    }
                    TransformOp::TimeScale { .. } => out.push((*main, "Time-scaled")),
                    TransformOp::Swing { .. } => out.push((*main, "Swung")),
                    TransformOp::Ratchet { .. } => out.push((*main, "Ratcheted")),
                    TransformOp::Shift { .. } => out.push((*main, "Shifted")),
                    TransformOp::Reverse => out.push((*main, "Reversed")),
                    TransformOp::Chance { .. } => out.push((*main, "Chance")),
                    TransformOp::Every { .. } => {
                        out.push((*main, "Base"));
                        if let Some(&alt) = side.first() {
                            out.push((alt, "Every alt"));
                        }
                    }
                    TransformOp::Arp { .. } => out.push((*main, "Arp chord")),
                    TransformOp::RangeFold { .. } => out.push((*main, "Folded")),
                    TransformOp::Concat => {
                        out.push((*main, "Concat"));
                        for &id in side {
                            out.push((id, "Concat"));
                        }
                    }
                    TransformOp::Stack => {
                        out.push((*main, "Stack"));
                        for &id in side {
                            out.push((id, "Stack"));
                        }
                    }
                }
                out
            }
            _ => Vec::new(),
        }
    }

    pub fn remap_sources(&self, mut map: impl FnMut(Id) -> Id) -> Self {
        match self {
            Self::Apply {
                op,
                bypassed,
                main,
                side,
            } => Self::Apply {
                op: op.clone(),
                bypassed: *bypassed,
                main: map(*main),
                side: side.iter().map(|&id| map(id)).collect(),
            },
            Self::Variation { base, changes } => Self::Variation {
                base: map(*base),
                changes: changes.clone(),
            },
            other => other.clone(),
        }
    }
}

impl Lane {
    pub fn new(id: Id, name: impl Into<String>, rack: Id) -> Self {
        Self {
            id,
            name: name.into(),
            rack,
            voice: VoiceSlots::default(),
            launch: Vec::new(),
            placements: Vec::new(),
        }
    }
}

impl Placement {
    /// Placement on the song sheet (`PhaseMode::Song`, `ContextMode::Follow`).
    pub fn new(id: Id, node: Id, start_step: i32, length_steps: u32) -> Self {
        Self {
            id,
            node,
            start_step,
            length_steps,
            phase: PhaseMode::Song,
            offset_steps: 0,
            context: ContextMode::Follow,
            voice: VoiceSlots::default(),
            exceptions: Vec::new(),
        }
    }

    /// Placement inside a section or instance override (`PhaseMode::Section`, `ContextMode::Own`).
    pub fn in_section(id: Id, node: Id, start_step: i32, length_steps: u32) -> Self {
        Self {
            id,
            node,
            start_step,
            length_steps,
            phase: PhaseMode::Section,
            offset_steps: 0,
            context: ContextMode::Own,
            voice: VoiceSlots::default(),
            exceptions: Vec::new(),
        }
    }

    pub fn pattern_time(&self, song_step: i64) -> i64 {
        let base = match self.phase {
            PhaseMode::Song | PhaseMode::Section => song_step,
            PhaseMode::Restart => song_step - i64::from(self.start_step),
        };
        base + i64::from(self.offset_steps)
    }

    pub fn end_step(&self) -> Option<i32> {
        i32::try_from(self.length_steps)
            .ok()
            .and_then(|len| self.start_step.checked_add(len))
    }

    /// The sub-span of this placement starting `skip` steps in, `length` steps long,
    /// sounding identically to the corresponding portion of the original placement.
    pub fn trimmed(&self, skip: u32, length: u32) -> Placement {
        let mut trimmed = self.clone();
        trimmed.start_step += skip as i32;
        trimmed.length_steps = length;
        if trimmed.phase == PhaseMode::Restart {
            trimmed.offset_steps += skip as i32;
        }
        trimmed.exceptions = self
            .exceptions
            .iter()
            .filter(|o| (skip..skip + length).contains(&o.step))
            .map(|o| {
                let step = o.step - skip;
                StepChange {
                    step,
                    events: o
                        .events
                        .iter()
                        .cloned()
                        .map(|mut ev| {
                            ev.step = step;
                            ev
                        })
                        .collect(),
                }
            })
            .collect();
        trimmed
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::empty()
    }
}

impl Project {
    /// Authoritative bar-boundary map honoring song and per-section time signatures.
    pub fn bar_map(&self) -> BarMap {
        BarMap::for_project(self)
    }

    /// Smallest arrangement step horizon required to keep all existing placements, sections,
    /// and placed section instances in bounds.
    pub fn minimum_occupied_steps(&self) -> u64 {
        let mut max_end = 0u64;
        for lane in &self.lanes {
            for place in &lane.placements {
                let end =
                    (i64::from(place.start_step) + i64::from(place.length_steps)).max(0) as u64;
                max_end = max_end.max(end);
            }
        }
        for section in &self.sections {
            max_end = max_end.max(u64::from(section.length_steps));
        }
        for inst in &self.instances {
            if let Some(sec) = self.section(inst.section) {
                max_end = max_end.max(u64::from(inst.start_step) + u64::from(sec.length_steps));
            }
        }
        max_end
    }

    pub fn arrangement_steps(&self) -> usize {
        self.bar_map().bar_start(self.bars) as usize
    }

    pub fn step_seconds(&self) -> f64 {
        crate::dsp::step_seconds_at_bpm(self.bpm)
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.iter().find(|x| x.id == id)
    }

    pub fn node_mut(&mut self, id: Id) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|x| x.id == id)
    }

    pub fn rack(&self, id: Id) -> Option<&Rack> {
        self.racks.iter().find(|r| r.id == id)
    }

    pub fn rack_mut(&mut self, id: Id) -> Option<&mut Rack> {
        self.racks.iter_mut().find(|r| r.id == id)
    }

    pub fn rack_ref(&self, rack: RackRef) -> Option<&Rack> {
        match rack {
            RackRef::Master => Some(&self.master),
            RackRef::Rack(id) => self.rack(id),
        }
    }

    pub fn rack_ref_mut(&mut self, rack: RackRef) -> Option<&mut Rack> {
        match rack {
            RackRef::Master => Some(&mut self.master),
            RackRef::Rack(id) => self.rack_mut(id),
        }
    }

    pub fn voice_racks(&self) -> impl Iterator<Item = &Rack> {
        self.racks.iter().filter(|r| r.role == RackRole::Voice)
    }

    pub fn voice_racks_mut(&mut self) -> impl Iterator<Item = &mut Rack> {
        self.racks.iter_mut().filter(|r| r.role == RackRole::Voice)
    }

    pub fn voice_rack(&self, id: Id) -> Option<&Rack> {
        self.rack(id).filter(|r| r.role == RackRole::Voice)
    }

    pub fn voice_rack_mut(&mut self, id: Id) -> Option<&mut Rack> {
        self.rack_mut(id).filter(|r| r.role == RackRole::Voice)
    }

    pub fn voice_patch(&self, id: Id) -> Option<&crate::rack::RackPatch> {
        self.voice_rack(id).and_then(|r| r.voice.as_ref())
    }

    pub fn voice_rack_count(&self) -> usize {
        self.racks.iter().filter(|r| r.is_voice()).count()
    }

    pub fn lane(&self, id: Id) -> Option<&Lane> {
        self.lanes.iter().find(|x| x.id == id)
    }

    pub fn lane_mut(&mut self, id: Id) -> Option<&mut Lane> {
        self.lanes.iter_mut().find(|x| x.id == id)
    }

    pub fn section(&self, id: Id) -> Option<&Section> {
        self.sections.iter().find(|x| x.id == id)
    }

    pub fn section_mut(&mut self, id: Id) -> Option<&mut Section> {
        self.sections.iter_mut().find(|x| x.id == id)
    }

    pub fn instance(&self, id: Id) -> Option<&SectionInstance> {
        self.instances.iter().find(|x| x.id == id)
    }

    pub fn instance_mut(&mut self, id: Id) -> Option<&mut SectionInstance> {
        self.instances.iter_mut().find(|x| x.id == id)
    }

    pub fn placement(&self, id: Id) -> Option<(&Lane, &Placement)> {
        self.lanes.iter().find_map(|lane| {
            lane.placements
                .iter()
                .find(|p| p.id == id)
                .map(|p| (lane, p))
        })
    }

    /// The placement of the song with `id`.
    pub fn placement_mut(&mut self, id: Id) -> Option<&mut Placement> {
        self.lanes
            .iter_mut()
            .find_map(|lane| lane.placements.iter_mut().find(|p| p.id == id))
    }

    /// Find `(lane_id, &Placement)` for `id` across the song sheet, section items, and instance overrides.
    pub fn any_placement(&self, id: Id) -> Option<(Id, &Placement)> {
        if let Some((lane, pl)) = self.placement(id) {
            return Some((lane.id, pl));
        }
        self.sheet_items().find_map(|item| {
            item.as_play()
                .filter(|p| p.id == id)
                .map(|p| (item.lane(), p))
        })
    }

    /// Mutable reference to the `Placement` with `id` across the song sheet, section items, and instance overrides.
    pub fn any_placement_mut(&mut self, id: Id) -> Option<&mut Placement> {
        if let Some(idx) = self
            .lanes
            .iter()
            .position(|l| l.placements.iter().any(|p| p.id == id))
        {
            return self.lanes[idx].placements.iter_mut().find(|p| p.id == id);
        }
        self.sections
            .iter_mut()
            .flat_map(|s| s.items.iter_mut())
            .chain(
                self.instances
                    .iter_mut()
                    .flat_map(|i| i.overrides.iter_mut()),
            )
            .find_map(|item| item.as_play_mut().filter(|p| p.id == id))
    }

    /// The length and local exceptions of the placement with `id`, on whichever sheet
    /// holds it: the song, a section, or an instance.
    pub fn exceptions_mut(&mut self, id: Id) -> Option<(u32, &mut Vec<StepChange>)> {
        let on_the_song = self
            .lanes
            .iter_mut()
            .flat_map(|lane| lane.placements.iter_mut())
            .map(|p| (p.id, p.length_steps, &mut p.exceptions));
        let above = self
            .sections
            .iter_mut()
            .flat_map(|section| section.items.iter_mut())
            .chain(
                self.instances
                    .iter_mut()
                    .flat_map(|instance| instance.overrides.iter_mut()),
            )
            .filter_map(|item| {
                item.as_play_mut()
                    .map(|p| (p.id, p.length_steps, &mut p.exceptions))
            });
        on_the_song
            .chain(above)
            .find(|(found, _, _)| *found == id)
            .map(|(_, length, exceptions)| (length, exceptions))
    }

    /// Resolve the terminal [`OutStrip`] for any [`RackRef`] (`Master` or user `Rack`).
    pub fn rack_out(&self, rack: RackRef) -> Option<&OutStrip> {
        self.rack_ref(rack).map(|r| &r.out)
    }

    /// Mutably resolve the terminal [`OutStrip`] for any [`RackRef`].
    pub fn rack_out_mut(&mut self, rack: RackRef) -> Option<&mut OutStrip> {
        self.rack_ref_mut(rack).map(|r| &mut r.out)
    }

    /// Resolve the stereo effect chain slice for any [`RackRef`].
    pub fn rack_chain(&self, rack: RackRef) -> Option<&[EffectDevice]> {
        self.rack_ref(rack).map(|r| r.chain.as_slice())
    }

    /// Mutably resolve the stereo effect chain `Vec` for any [`RackRef`].
    pub fn rack_chain_mut(&mut self, rack: RackRef) -> Option<&mut Vec<EffectDevice>> {
        self.rack_ref_mut(rack).map(|r| &mut r.chain)
    }

    /// Resolve the human-readable display name for `rack` (`"Master"` or the Rack's authored name).
    pub fn rack_name(&self, rack: RackRef) -> Option<&str> {
        self.rack_ref(rack).map(|r| r.name.as_str())
    }

    /// Iterate over every rack-chain effect device across all user Racks and Master.
    pub fn all_effects(&self) -> impl Iterator<Item = &EffectDevice> {
        self.racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(self.master.chain.iter())
    }

    /// Iterate over every rack-chain effect device paired with its owning [`RackRef`].
    pub fn all_effects_with_owner(&self) -> impl Iterator<Item = (RackRef, &EffectDevice)> {
        self.racks
            .iter()
            .flat_map(|r| {
                let owner = RackRef::Rack(r.id);
                r.chain.iter().map(move |d| (owner, d))
            })
            .chain(self.master.chain.iter().map(|d| (RackRef::Master, d)))
    }

    /// Mutably iterate over every rack-chain effect device across all user Racks and Master.
    pub fn all_effects_mut(&mut self) -> impl Iterator<Item = &mut EffectDevice> {
        self.racks
            .iter_mut()
            .flat_map(|r| r.chain.iter_mut())
            .chain(self.master.chain.iter_mut())
    }

    pub fn device(&self, id: Id) -> Option<(RackRef, &EffectDevice)> {
        self.racks
            .iter()
            .find_map(|rack| {
                rack.chain
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| (RackRef::Rack(rack.id), d))
            })
            .or_else(|| {
                self.master
                    .chain
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| (RackRef::Master, d))
            })
    }

    pub fn device_mut(&mut self, id: Id) -> Option<&mut EffectDevice> {
        self.all_effects_mut().find(|d| d.id == id)
    }

    pub fn macro_control(&self, index: u8) -> Option<&MacroControl> {
        self.macros.iter().find(|m| m.index == index)
    }

    pub fn macro_control_mut(&mut self, index: u8) -> Option<&mut MacroControl> {
        self.macros.iter_mut().find(|m| m.index == index)
    }

    /// Effective dispatch class of `address` in this project.
    /// A `ParamAddress::Macro` classifies as `Score` if any of its bindings targets a
    /// `Score` address, and `Sound` otherwise.
    pub fn address_class(&self, address: ParamAddress) -> AddressClass {
        if let ParamAddress::Macro { index } = address {
            if let Some(mac) = self.macro_control(index) {
                if mac
                    .bindings
                    .iter()
                    .any(|b| b.target.static_class() == AddressClass::Score)
                {
                    return AddressClass::Score;
                }
            }
            return AddressClass::Sound;
        }
        address.static_class()
    }

    pub fn max_id(&self) -> Id {
        self.nodes
            .iter()
            .map(|x| x.id)
            .chain(self.racks.iter().map(|x| x.id))
            .chain(self.lanes.iter().map(|x| x.id))
            .chain(
                self.lanes
                    .iter()
                    .flat_map(|l| l.placements.iter().map(|x| x.id)),
            )
            .chain(self.sections.iter().map(|x| x.id))
            .chain(
                self.sections
                    .iter()
                    .flat_map(|s| s.items.iter().map(Item::id)),
            )
            .chain(self.instances.iter().map(|x| x.id))
            .chain(
                self.instances
                    .iter()
                    .flat_map(|i| i.overrides.iter().map(Item::id)),
            )
            .chain(self.all_effects().map(|x| x.id))
            .chain(self.ducks.iter().map(|x| x.id))
            .chain(self.modulations.iter().map(|x| x.id))
            .max()
            .unwrap_or(0)
    }
}

/// A unit-range amount as a whole percentage.
fn percent(amount: f32) -> i32 {
    (amount * 100.0).round() as i32
}

/// Move an integer parameter `direction * size` and hold it inside `bounds`.
fn step_int<T>(value: T, direction: i32, size: i32, bounds: &RangeInclusive<T>) -> T
where
    T: Copy + TryFrom<i64> + Into<i64>,
{
    let low: i64 = (*bounds.start()).into();
    let high: i64 = (*bounds.end()).into();
    let moved = value.into() + i64::from(direction) * i64::from(size);
    T::try_from(moved.clamp(low, high)).unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::Pitch;

    #[test]
    fn transform_op_bypass_rules_and_param_read_write_match_spec() {
        assert!(!TransformOp::NotesFromValues {
            degree_offset: 0,
            velocity: 0.8,
            gate: 0.75,
        }
        .can_bypass());
        assert!(!TransformOp::TimeScale { num: 3, den: 2 }.can_bypass());
        assert!(!TransformOp::Every { interval: 4 }.can_bypass());
        assert!(!TransformOp::Concat.can_bypass());
        assert!(!TransformOp::Stack.can_bypass());

        for op in [
            TransformOp::Follow,
            TransformOp::Mask,
            TransformOp::Transpose { semitones: 12 },
            TransformOp::Velocity { scale: 0.6 },
            TransformOp::Shape,
            TransformOp::Control {
                target: "cutoff".into(),
            },
            TransformOp::Swing { amount: 0.18 },
            TransformOp::Ratchet { count: 2 },
            TransformOp::Shift { steps: 1 },
            TransformOp::Reverse,
            TransformOp::Chance {
                probability: 0.5,
                seed: 7,
            },
            TransformOp::Arp {
                mode: ArpMode::Up,
                rate: 2,
            },
            TransformOp::RangeFold {
                low_midi: 36,
                high_midi: 48,
            },
        ] {
            assert!(op.can_bypass(), "{} must be bypassable", op.label());
        }

        let mut vel = TransformOp::Velocity { scale: 0.8 };
        assert_eq!(vel.primary_node_param(), Some(NodeParam::Velocity));
        assert_eq!(vel.read_param(NodeParam::Velocity), Some(0.8));
        vel.write_param(NodeParam::Velocity, 1.5).unwrap();
        assert_eq!(vel.read_param(NodeParam::Velocity), Some(1.5));
        assert!(vel.write_param(NodeParam::Velocity, 2.5).is_err());
        assert!(vel.write_param(NodeParam::SwingAmount, 0.2).is_err());

        let mut fold = TransformOp::RangeFold {
            low_midi: 36,
            high_midi: 48,
        };
        assert!(
            fold.write_param(NodeParam::RangeLow, 40.0).is_err(),
            "RangeFold span below one octave (< 11 semitones) must fail"
        );
        fold.write_param(NodeParam::RangeHigh, 60.0).unwrap();
        fold.write_param(NodeParam::RangeLow, 40.0).unwrap();
        assert!(
            fold.write_param(NodeParam::RangeHigh, 50.0).is_err(),
            "RangeFold high_midi within 10 semitones of low_midi must fail"
        );
        assert_eq!(fold.read_param(NodeParam::RangeLow), Some(40.0));
        assert_eq!(fold.read_param(NodeParam::RangeHigh), Some(60.0));

        let mut nfv = TransformOp::NotesFromValues {
            degree_offset: 0,
            velocity: 0.8,
            gate: 0.75,
        };
        nfv.write_param(NodeParam::DegreeOffset, -7.0).unwrap();
        nfv.write_param(NodeParam::NotesVel, 0.9).unwrap();
        nfv.write_param(NodeParam::NotesGate, 2.0).unwrap();
        assert_eq!(nfv.read_param(NodeParam::DegreeOffset), Some(-7.0));
        assert_eq!(nfv.read_param(NodeParam::NotesVel), Some(0.9));
        assert_eq!(nfv.read_param(NodeParam::NotesGate), Some(2.0));
    }

    #[test]
    fn item_placed_and_from_placed_preserve_context_voice_and_exceptions() {
        let mut p = Placement::in_section(10, 5, -4, 20);
        p.voice = VoiceSlots {
            transpose: Some(-12),
            dynamics: Some(0.8),
            feel: Some(0.0),
        };
        p.exceptions = vec![StepChange::events(
            2,
            vec![NoteEvent::note(2, Pitch::degree(5))],
        )];
        let item = Item::Play {
            lane: 1,
            placement: p.clone(),
        };
        let laid = item.placed(64).unwrap();
        assert_eq!(laid.start_step, 60);
        assert_eq!(laid.node, 5);
        assert_eq!(laid.context, ContextMode::Own);
        assert_eq!(laid.voice, p.voice);
        assert_eq!(laid.exceptions, p.exceptions);

        let roundtripped = Item::from_placed(1, &laid, 64);
        assert_eq!(roundtripped, item);

        let trimmed = laid.trimmed(2, 10);
        assert_eq!(trimmed.start_step, 62);
        assert_eq!(trimmed.length_steps, 10);
        assert_eq!(trimmed.context, ContextMode::Own);
        assert_eq!(trimmed.voice, p.voice);
        assert_eq!(trimmed.exceptions.len(), 1);
        assert_eq!(trimmed.exceptions[0].step, 0);
        assert_eq!(trimmed.exceptions[0].events[0].step, 0);
    }

    #[test]
    fn node_conductor_voice_section_and_edit_roundtrip_json() {
        let node = Node::new(
            7,
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: 1,
                side: vec![2],
            },
        );
        assert!(!node.is_named());
        assert_eq!(node.display_name(), "Control cutoff");
        let node_json = serde_json::to_string(&node).unwrap();
        assert!(!node_json.contains("name"));
        assert!(!node_json.contains("bypassed"));
        assert_eq!(serde_json::from_str::<Node>(&node_json).unwrap(), node);

        let mut sec = Section::new(30, "Chorus", 64);
        sec.conductor.tempo = Some(128.0);
        sec.conductor.feel = Some(0.0);
        sec.values.push((
            ParamAddress::Node {
                node: 7,
                param: NodeParam::ArpRate,
            },
            2.0,
        ));
        let sec_json = serde_json::to_string(&sec).unwrap();
        assert_eq!(serde_json::from_str::<Section>(&sec_json).unwrap(), sec);

        let edit = Edit::SetSectionValue {
            section: 30,
            address: ParamAddress::Lane {
                lane: 3,
                slot: VoiceSlotParam::Dynamics,
            },
            value: Some(0.75),
        };
        let edit_json = serde_json::to_string(&edit).unwrap();
        assert_eq!(serde_json::from_str::<Edit>(&edit_json).unwrap(), edit);
    }
}
