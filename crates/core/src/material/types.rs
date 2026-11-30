//! Core retained-material domain types, constants, and entity lookups.

use super::{LanePart, LiveTiming, MacroControl, STEPS_PER_BAR};
use crate::mixer::{
    Channel, ChannelRef, ChannelSend, Duck, EffectDevice, EffectKind, EffectParam, MasterChannel,
};
use crate::music::{EndRule, Step};
use crate::params::{InstrumentParam, ParamAddress, ValueMode};
use crate::rack::{PanelPin, PatchCable, RackModule, RackPatch, RackZone};
use serde::{Deserialize, Serialize};

pub(super) const MAX_DERIVED_OFFSET: u32 = 1_048_576;

pub const VERSION: u32 = 3;
pub const MAX_BARS: usize = 2048;
pub const MAX_PATTERNS: usize = 2048;
pub const MAX_LITERAL_STEPS: usize = 1024;
pub const MAX_INSTRUMENTS: usize = 16;
pub const MAX_LANES: usize = 16;
pub const MAX_PLACEMENTS: usize = 4096;
pub const MAX_DEPTH: usize = 32;
pub const MAX_PARTS: usize = 1024;
pub const MAX_LINKS: usize = 16;
pub const MAX_GLOBAL_MODULATIONS: usize = 256;
pub const MAX_SECTIONS: usize = 256;
/// How many times sections can be placed on the song in all.
pub const MAX_SECTION_INSTANCES: usize = 1024;
pub const MAX_TRANSACTION_EDITS: usize = 16_384;

/// Bounds of the scalar derivation parameters, shared by validation and direct adjustment.
pub const TIME_SCALE_FACTOR: std::ops::RangeInclusive<u16> = 1..=16;
pub const SWING_AMOUNT: std::ops::RangeInclusive<f32> = 0.0..=0.45;
pub const RATCHET_COUNT: std::ops::RangeInclusive<u8> = 1..=8;
pub const CHANCE_PROBABILITY: std::ops::RangeInclusive<f32> = 0.0..=1.0;
pub const EVERY_INTERVAL: std::ops::RangeInclusive<u16> = 2..=64;
pub const ARP_RATE: std::ops::RangeInclusive<u8> = 1..=4;
pub const TRANSPOSE_SEMITONES: std::ops::RangeInclusive<i16> = -96..=96;
pub const DEGREE_OFFSET: std::ops::RangeInclusive<i16> = -63..=63;

pub type Id = u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub title: String,
    pub bpm: f64,
    pub root_midi: u8,
    pub scale: Vec<i8>,
    pub bars: usize,
    /// The harmony every lane follows: a degree curve added to degree notes where they
    /// enter a chain, read at the song step they sound at. A chain that follows a harmony
    /// of its own (`AddDegrees`) does not also take this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Id>,
    /// The feel every lane plays with: swing on the song's 16th grid, applied after the
    /// chain. A chain with a swing of its own does not also take this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
    pub patterns: Vec<Pattern>,
    pub instruments: Vec<InstrumentInstance>,
    pub parts: Vec<Part>,
    pub lanes: Vec<Lane>,
    /// The sections the song is built from, each defined once.
    pub sections: Vec<Section>,
    /// Where each section is placed on the song. Instances do not overlap.
    pub instances: Vec<SectionInstance>,
    pub mixer: MixerGraph,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixerGraph {
    pub master: MasterChannel,
    pub channels: Vec<Channel>,
}

impl MixerGraph {
    /// Iterate over every insert effect device across all channels and Master.
    pub fn all_inserts(&self) -> impl Iterator<Item = &EffectDevice> {
        self.channels
            .iter()
            .flat_map(|c| c.inserts.iter())
            .chain(self.master.inserts.iter())
    }

    /// Mutably iterate over every insert effect device across all channels and Master.
    pub fn all_inserts_mut(&mut self) -> impl Iterator<Item = &mut EffectDevice> {
        self.channels
            .iter_mut()
            .flat_map(|c| c.inserts.iter_mut())
            .chain(self.master.inserts.iter_mut())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    pub id: Id,
    pub name: String,
    pub kind: PatternKind,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArpMode {
    Up,
    Down,
    UpDown,
    Random,
}

impl ArpMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "up" | "u" => Some(Self::Up),
            "down" | "dn" | "d" => Some(Self::Down),
            "updown" | "up_down" | "ud" | "pingpong" => Some(Self::UpDown),
            "random" | "rand" | "rnd" | "r" => Some(Self::Random),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::UpDown => "up-down",
            Self::Random => "random",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PatternKind {
    Notes {
        steps: Vec<Step>,
    },
    Rhythm {
        steps: Vec<bool>,
    },
    Values {
        unit: ValueUnit,
        period: u32,
        mode: ValueMode,
        points: Vec<ValuePoint>,
    },
    SeededValues {
        unit: ValueUnit,
        period: u32,
        seed: u64,
        min: f32,
        max: f32,
    },
    /// Strudel/Tidal-inspired inline mini-notation over `steps` sixteenth-steps per cycle.
    Mini {
        code: String,
        steps: u16,
    },
    /// Euclidean rhythm `E(pulses, steps, rotation)`.
    Euclidean {
        pulses: u16,
        steps: u16,
        rotation: i16,
    },
    AddDegrees {
        notes: Id,
        values: Id,
    },
    Mask {
        notes: Id,
        rhythm: Id,
    },
    Transpose {
        source: Id,
        semitones: i16,
    },
    NotesFromValues {
        values: Id,
        rhythm: Id,
        degree_offset: i16,
        velocity: f32,
        gate: f32,
    },
    /// Time-scaling (`num > den` = fast / triplets / subdivisions, `num < den` = slow).
    TimeScale {
        source: Id,
        num: u16,
        den: u16,
    },
    /// Sub-step 16th-note swing (`amount` in `0.0..=0.45`; delays odd 16th steps cleanly).
    Swing {
        source: Id,
        amount: f32,
    },
    /// Subdivides every active hit into `count` (1..=8) evenly-spaced sub-step retriggers.
    Ratchet {
        source: Id,
        count: u8,
    },
    /// Rotates/shifts any pattern in time by `steps` sixteenth-steps.
    Shift {
        source: Id,
        steps: i32,
    },
    /// Plays any pattern backwards over its natural period.
    Reverse {
        source: Id,
    },
    /// Deterministic per-hit probability gate using pure `det_hash(seed, id, time, salt)`.
    Chance {
        source: Id,
        probability: f32,
        seed: u32,
    },
    /// Plays `base` normally and switches to `alt` every `interval`-th cycle (bar/period turnaround).
    Every {
        interval: u16,
        base: Id,
        alt: Id,
    },
    /// Arpeggiates held chord notes of `source` at `rate` (1..=4) sub-step notes per step.
    Arp {
        source: Id,
        mode: ArpMode,
        rate: u8,
    },
    /// Folds out-of-range notes by octaves into `[low_midi, high_midi]`.
    RangeFold {
        source: Id,
        low_midi: u8,
        high_midi: u8,
    },
    /// Sequences multiple patterns end-to-end (`parts[0]` then `parts[1]` then ...).
    Concat {
        parts: Vec<Id>,
    },
    /// Layers multiple patterns simultaneously (merging sub-step events sorted by offset).
    Stack {
        parts: Vec<Id>,
    },
    /// Shapes velocity (and optionally gate) of `source` using normalized `Values` patterns.
    Shape {
        source: Id,
        velocity: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gate: Option<Id>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "unit", rename_all = "snake_case")]
pub enum PatternType {
    Notes,
    Rhythm,
    Values(ValueUnit),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum PatternValue {
    Notes(Step),
    Rhythm(bool),
    Value(f32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstrumentInstance {
    pub id: Id,
    pub name: String,
    pub rack: RackPatch,
    pub channel: Id,
}

/// Per-note values sampled in the placement's clock and captured at onset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterLink {
    pub target: InstrumentParam,
    pub pattern: Id,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub id: Id,
    pub name: String,
    pub pattern: Id,
    pub instrument: Id,
    pub transpose: i16,
    pub velocity_scale: f32,
    pub parameter_links: Vec<ParameterLink>,
}

/// The clock a placement or launch slot reads its pattern on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseMode {
    /// Counts on the song's clock, so the material keeps its place against the song.
    #[default]
    Song,
    /// Counts from the first step of the section instance, so every instance sounds the same.
    Section,
    /// Counts from the placement's or launch's own first step.
    Restart,
}

impl PhaseMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Song => "Song",
            Self::Section => "Section",
            Self::Restart => "Restart",
        }
    }
}

impl std::str::FromStr for PhaseMode {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "song" => Ok(Self::Song),
            "section" | "sec" => Ok(Self::Section),
            "restart" | "rst" => Ok(Self::Restart),
            other => {
                anyhow::bail!("Unknown phase mode '{other}'; expected song, section, or restart")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    pub step: u32,
    pub value: Step,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub id: Id,
    pub part: Id,
    /// Start step in its sheet's clock: non-negative on the song (`Lane.placements`),
    /// signed inside a section or instance (negative for pickups).
    pub start_step: i32,
    pub length_steps: u32,
    #[serde(default)]
    pub phase: PhaseMode,
    #[serde(default, skip_serializing_if = "offset_is_zero")]
    pub offset_steps: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<Exception>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub id: Id,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<LanePart>,
    pub placements: Vec<Placement>,
}

/// A key: a root note and the scale built on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub root_midi: u8,
    pub scale: Vec<i8>,
}

/// A named stretch of music, defined once and placed on the song as instances. A section
/// can set the key and the harmony; every lane hears them by time inside each instance,
/// whatever it is playing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub id: Id,
    pub name: String,
    pub length_steps: u32,
    /// The key inside this section. Without one the song's key applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
    /// The harmony every lane follows inside this section, read from each instance's
    /// first step. Without one the song's harmony applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Id>,
    /// What the section plays or silences, lane by lane. In every instance an item covers
    /// whatever the song has on that lane under it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

impl Section {
    /// A section that sets nothing of its own and plays nothing of its own.
    pub fn new(id: Id, name: impl Into<String>, length_steps: u32) -> Self {
        Self {
            id,
            name: name.into(),
            length_steps,
            key: None,
            harmony: None,
            items: Vec::new(),
        }
    }
}

/// One entry on a section or instance sheet: either a placed part or explicit silence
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
    /// or `None` when this item is explicit silence.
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
            part: placement.part,
            start_step: origin + placement.start_step,
            length_steps: placement.length_steps,
            phase,
            offset_steps,
            exceptions: placement.exceptions.clone(),
        })
    }

    /// The `Play` item that plays, in an instance starting at `instance_start`, what
    /// `placement` plays on the song there.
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
                part: placement.part,
                start_step,
                length_steps: placement.length_steps,
                phase,
                offset_steps,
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

/// One placing of a section on the song.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionInstance {
    pub id: Id,
    pub section: Id,
    pub start_step: u32,
    /// What this instance plays or silences differently from its section, in the instance's
    /// own time: on its lane and for its span an override covers the section's items and the song.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<Item>,
}

impl SectionInstance {
    /// An instance that plays its section as it is.
    pub fn new(id: Id, section: Id, start_step: u32) -> Self {
        Self {
            id,
            section,
            start_step,
            overrides: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModulationTarget {
    Instrument {
        instrument: Id,
        parameter: InstrumentParam,
    },
    Effect {
        device: Id,
        parameter: EffectParam,
    },
    ChannelGain {
        channel: ChannelRef,
    },
    ChannelPan {
        channel: ChannelRef,
    },
    Send {
        channel: ChannelRef,
        target: Id,
    },
    Macro {
        index: u8,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modulation {
    pub id: Id,
    pub name: String,
    pub target: ModulationTarget,
    pub pattern: Id,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EventOrigin {
    pub song_step: u32,
    pub lane: Id,
    pub placement: Id,
    pub part: Id,
    pub pattern: Id,
    pub instrument: Id,
    pub pattern_time: i64,
    pub local_exception: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PreviewStep {
    pub time: i64,
    pub value: PatternValue,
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
    pub part: Id,
    pub instrument: Id,
    pub song_step: u32,
    pub pattern_time: i64,
    pub value: Step,
    pub eligible: bool,
    pub local_exception: bool,
}

/// Persistent edits only. Platform IO and transport remain application actions.
/// IDs are supplied by the session allocator and never recycle through undo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    PutPattern {
        pattern: Pattern,
    },
    RemovePattern {
        id: Id,
    },
    SetNote {
        pattern: Id,
        step: usize,
        value: Step,
    },
    SetRhythm {
        pattern: Id,
        step: usize,
        active: bool,
    },
    SetValue {
        pattern: Id,
        step: u32,
        value: Option<f32>,
    },
    ResizePattern {
        pattern: Id,
        length: usize,
    },
    ForkPattern {
        source: Id,
        id: Id,
        name: String,
    },
    FreezePattern {
        source: Id,
        id: Id,
        name: String,
        start: i64,
        length: usize,
    },
    CreateInstrument {
        instrument: InstrumentInstance,
    },
    UpdateInstrumentMeta {
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<Id>,
    },
    UpdateRackPatch {
        id: Id,
        rack: RackPatch,
    },
    AddRackZone {
        instrument: Id,
        zone: RackZone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemoveRackZone {
        instrument: Id,
        zone: u16,
    },
    ReorderRackZone {
        instrument: Id,
        zone: u16,
        target_index: usize,
    },
    AddRackModule {
        instrument: Id,
        zone: u16,
        module: RackModule,
    },
    RemoveRackModule {
        instrument: Id,
        zone: u16,
        module: u16,
    },
    RenameRackModule {
        instrument: Id,
        zone: u16,
        module: u16,
        name: String,
    },
    ConnectCable {
        instrument: Id,
        zone: u16,
        cable: PatchCable,
    },
    DisconnectCable {
        instrument: Id,
        zone: u16,
        cable: u16,
    },
    SetCableAmount {
        instrument: Id,
        zone: u16,
        cable: u16,
        amount: f32,
    },
    PinPanelControl {
        instrument: Id,
        pin: PanelPin,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    UnpinPanelControl {
        instrument: Id,
        index: usize,
    },
    RemoveInstrument {
        id: Id,
    },
    PutPart {
        part: Part,
    },
    RemovePart {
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
    AddLanePart {
        lane: Id,
        entry: LanePart,
    },
    DropLanePart {
        lane: Id,
        part: Id,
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
        value: Option<Step>,
    },
    PutSection {
        section: Section,
    },
    /// Remove a section and every instance of it.
    RemoveSection {
        id: Id,
    },
    /// Place a section on the song, or move an instance.
    PutInstance {
        instance: SectionInstance,
    },
    RemoveInstance {
        id: Id,
    },
    CreateChannel {
        channel: Channel,
    },
    UpdateChannelMeta {
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<ChannelRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sends: Option<Vec<ChannelSend>>,
    },
    RemoveChannel {
        id: Id,
    },
    AddEffect {
        channel: ChannelRef,
        device: EffectDevice,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemoveEffect {
        device: Id,
    },
    MoveEffect {
        device: Id,
        target_channel: ChannelRef,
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
    SetKey {
        root_midi: u8,
        scale: Vec<i8>,
    },
    /// Set or clear the harmony every lane follows.
    SetHarmony {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pattern: Option<Id>,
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

impl PatternKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Notes { .. } => "Notes",
            Self::Rhythm { .. } => "Rhythm",
            Self::Values { .. } => "Values",
            Self::SeededValues { .. } => "Seeded values",
            Self::Mini { .. } => "Mini",
            Self::Euclidean { .. } => "Euclidean",
            Self::AddDegrees { .. } => "Degree add",
            Self::Mask { .. } => "Mask",
            Self::Transpose { .. } => "Transpose",
            Self::NotesFromValues { .. } => "Notes from values",
            Self::TimeScale { .. } => "Time scale",
            Self::Swing { .. } => "Swing",
            Self::Ratchet { .. } => "Ratchet",
            Self::Shift { .. } => "Shift",
            Self::Reverse { .. } => "Reverse",
            Self::Chance { .. } => "Chance",
            Self::Every { .. } => "Every",
            Self::Arp { .. } => "Arp",
            Self::RangeFold { .. } => "Range fold",
            Self::Concat { .. } => "Concat",
            Self::Stack { .. } => "Stack",
            Self::Shape { .. } => "Shape",
        }
    }
    /// The kind label followed by its scalar parameters, such as `Chance 30%` or `Time scale ×3`.
    pub fn summary(&self) -> String {
        let label = self.label();
        match self {
            Self::Transpose { semitones, .. } => format!("{label} {semitones:+} st"),
            Self::TimeScale { num, den, .. } if *den == 1 => format!("{label} ×{num}"),
            Self::TimeScale { num, den, .. } => format!("{label} ×{num}/{den}"),
            Self::Swing { amount, .. } => format!("{label} {}%", percent(*amount)),
            Self::Ratchet { count, .. } => format!("{label} ×{count}"),
            Self::Shift { steps, .. } => format!("{label} {steps:+}"),
            Self::Chance { probability, .. } => format!("{label} {}%", percent(*probability)),
            Self::Every { interval, .. } => format!("{label} {interval}"),
            Self::Arp { mode, rate, .. } => format!("{label} {} ×{rate}", mode.label()),
            Self::RangeFold {
                low_midi,
                high_midi,
                ..
            } => format!(
                "{label} {}–{}",
                crate::music::note_name(*low_midi),
                crate::music::note_name(*high_midi)
            ),
            Self::NotesFromValues { degree_offset, .. } if *degree_offset != 0 => {
                format!("{label} {degree_offset:+}")
            }
            Self::Euclidean {
                pulses,
                steps,
                rotation,
            } if *rotation != 0 => format!("{label} {pulses}/{steps} {rotation:+}"),
            Self::Euclidean { pulses, steps, .. } => format!("{label} {pulses}/{steps}"),
            _ => label.to_string(),
        }
    }

    /// The same kind with its primary scalar parameter moved `direction` fine or coarse
    /// increments and held inside its bounds. `None` when the kind has no such parameter.
    pub fn nudged(&self, direction: i32, coarse: bool) -> Option<Self> {
        let mut next = self.clone();
        match &mut next {
            Self::Transpose { semitones, .. } => {
                *semitones = step_int(
                    *semitones,
                    direction,
                    if coarse { 12 } else { 1 },
                    &TRANSPOSE_SEMITONES,
                );
            }
            Self::TimeScale { num, .. } => {
                *num = step_int(
                    *num,
                    direction,
                    if coarse { 4 } else { 1 },
                    &TIME_SCALE_FACTOR,
                );
            }
            Self::Swing { amount, .. } => {
                *amount = step_unit(
                    *amount,
                    direction,
                    if coarse { 0.05 } else { 0.01 },
                    &SWING_AMOUNT,
                );
            }
            Self::Ratchet { count, .. } => {
                *count = step_int(
                    *count,
                    direction,
                    if coarse { 2 } else { 1 },
                    &RATCHET_COUNT,
                );
            }
            Self::Shift { steps, .. } => {
                *steps = steps.saturating_add(direction.saturating_mul(if coarse { 4 } else { 1 }));
            }
            Self::Chance { probability, .. } => {
                *probability = step_unit(
                    *probability,
                    direction,
                    if coarse { 0.15 } else { 0.05 },
                    &CHANCE_PROBABILITY,
                );
            }
            Self::Every { interval, .. } => {
                *interval = step_int(
                    *interval,
                    direction,
                    if coarse { 4 } else { 1 },
                    &EVERY_INTERVAL,
                );
            }
            Self::Arp { rate, .. } => *rate = step_int(*rate, direction, 1, &ARP_RATE),
            Self::NotesFromValues { degree_offset, .. } => {
                *degree_offset = step_int(
                    *degree_offset,
                    direction,
                    if coarse { 7 } else { 1 },
                    &DEGREE_OFFSET,
                );
            }
            Self::Euclidean { pulses, steps, .. } => {
                *pulses = step_int(
                    *pulses,
                    direction,
                    if coarse { 4 } else { 1 },
                    &(0..=*steps),
                );
            }
            _ => return None,
        }
        Some(next)
    }

    pub fn sources(&self) -> Vec<Id> {
        match self {
            Self::AddDegrees { notes, values } => vec![*notes, *values],
            Self::Mask { notes, rhythm } => vec![*notes, *rhythm],
            Self::Transpose { source, .. }
            | Self::TimeScale { source, .. }
            | Self::Swing { source, .. }
            | Self::Ratchet { source, .. }
            | Self::Shift { source, .. }
            | Self::Reverse { source }
            | Self::Chance { source, .. }
            | Self::Arp { source, .. }
            | Self::RangeFold { source, .. } => vec![*source],
            Self::NotesFromValues { values, rhythm, .. } => vec![*values, *rhythm],
            Self::Every { base, alt, .. } => vec![*base, *alt],
            Self::Concat { parts } | Self::Stack { parts } => parts.clone(),
            Self::Shape {
                source,
                velocity,
                gate,
            } => {
                let mut v = vec![*source, *velocity];
                if let Some(g) = gate {
                    v.push(*g);
                }
                v
            }
            _ => Vec::new(),
        }
    }
    /// The input a derived kind passes through: the notes of a mask, the base of an every,
    /// the first part of a concat or stack. `None` for a kind with no inputs.
    pub fn main_source(&self) -> Option<Id> {
        self.sources().first().copied()
    }
    /// The same kind reading its main input from `source`. `None` for a kind with no inputs.
    pub fn with_main_source(&self, source: Id) -> Option<Self> {
        let mut next = self.clone();
        match &mut next {
            Self::AddDegrees { notes: main, .. }
            | Self::Mask { notes: main, .. }
            | Self::NotesFromValues { values: main, .. }
            | Self::Every { base: main, .. }
            | Self::Transpose { source: main, .. }
            | Self::TimeScale { source: main, .. }
            | Self::Swing { source: main, .. }
            | Self::Ratchet { source: main, .. }
            | Self::Shift { source: main, .. }
            | Self::Reverse { source: main }
            | Self::Chance { source: main, .. }
            | Self::Arp { source: main, .. }
            | Self::RangeFold { source: main, .. }
            | Self::Shape { source: main, .. } => *main = source,
            Self::Concat { parts } | Self::Stack { parts } => *parts.first_mut()? = source,
            Self::Notes { .. }
            | Self::Rhythm { .. }
            | Self::Values { .. }
            | Self::SeededValues { .. }
            | Self::Mini { .. }
            | Self::Euclidean { .. } => return None,
        }
        Some(next)
    }
    pub fn source_roles(&self) -> Vec<(Id, &'static str)> {
        match self {
            Self::AddDegrees { notes, values } => vec![(*notes, "Notes"), (*values, "Degrees")],
            Self::Mask { notes, rhythm } => vec![(*notes, "Notes"), (*rhythm, "Mask")],
            Self::Transpose { source, .. } => vec![(*source, "Transposed source")],
            Self::NotesFromValues { values, rhythm, .. } => {
                vec![(*values, "Degrees"), (*rhythm, "Rhythm")]
            }
            Self::TimeScale { source, .. } => vec![(*source, "Time-scaled")],
            Self::Swing { source, .. } => vec![(*source, "Swung")],
            Self::Ratchet { source, .. } => vec![(*source, "Ratcheted")],
            Self::Shift { source, .. } => vec![(*source, "Shifted")],
            Self::Reverse { source } => vec![(*source, "Reversed")],
            Self::Chance { source, .. } => vec![(*source, "Chance")],
            Self::Every { base, alt, .. } => vec![(*base, "Base"), (*alt, "Every alt")],
            Self::Arp { source, .. } => vec![(*source, "Arp chord")],
            Self::RangeFold { source, .. } => vec![(*source, "Folded")],
            Self::Concat { parts } => parts.iter().map(|&id| (id, "Concat")).collect(),
            Self::Stack { parts } => parts.iter().map(|&id| (id, "Stack")).collect(),
            Self::Shape {
                source,
                velocity,
                gate,
            } => {
                let mut v = vec![(*source, "Notes"), (*velocity, "Velocity")];
                if let Some(g) = gate {
                    v.push((*g, "Gate"));
                }
                v
            }
            _ => Vec::new(),
        }
    }
    pub fn remap_sources(&self, mut map: impl FnMut(Id) -> Id) -> Self {
        match self {
            Self::AddDegrees { notes, values } => Self::AddDegrees {
                notes: map(*notes),
                values: map(*values),
            },
            Self::Mask { notes, rhythm } => Self::Mask {
                notes: map(*notes),
                rhythm: map(*rhythm),
            },
            Self::Transpose { source, semitones } => Self::Transpose {
                source: map(*source),
                semitones: *semitones,
            },
            Self::NotesFromValues {
                values,
                rhythm,
                degree_offset,
                velocity,
                gate,
            } => Self::NotesFromValues {
                values: map(*values),
                rhythm: map(*rhythm),
                degree_offset: *degree_offset,
                velocity: *velocity,
                gate: *gate,
            },
            Self::TimeScale { source, num, den } => Self::TimeScale {
                source: map(*source),
                num: *num,
                den: *den,
            },
            Self::Swing { source, amount } => Self::Swing {
                source: map(*source),
                amount: *amount,
            },
            Self::Ratchet { source, count } => Self::Ratchet {
                source: map(*source),
                count: *count,
            },
            Self::Shift { source, steps } => Self::Shift {
                source: map(*source),
                steps: *steps,
            },
            Self::Reverse { source } => Self::Reverse {
                source: map(*source),
            },
            Self::Chance {
                source,
                probability,
                seed,
            } => Self::Chance {
                source: map(*source),
                probability: *probability,
                seed: *seed,
            },
            Self::Every {
                interval,
                base,
                alt,
            } => Self::Every {
                interval: *interval,
                base: map(*base),
                alt: map(*alt),
            },
            Self::Arp { source, mode, rate } => Self::Arp {
                source: map(*source),
                mode: *mode,
                rate: *rate,
            },
            Self::RangeFold {
                source,
                low_midi,
                high_midi,
            } => Self::RangeFold {
                source: map(*source),
                low_midi: *low_midi,
                high_midi: *high_midi,
            },
            Self::Concat { parts } => Self::Concat {
                parts: parts.iter().map(|&id| map(id)).collect(),
            },
            Self::Stack { parts } => Self::Stack {
                parts: parts.iter().map(|&id| map(id)).collect(),
            },
            Self::Shape {
                source,
                velocity,
                gate,
            } => Self::Shape {
                source: map(*source),
                velocity: map(*velocity),
                gate: gate.map(&mut map),
            },
            other => other.clone(),
        }
    }
}
impl PatternValue {
    pub fn notes(&self) -> Option<&Step> {
        if let Self::Notes(step) = self {
            Some(step)
        } else {
            None
        }
    }
    pub fn active(&self) -> bool {
        match self {
            Self::Notes(step) => step.active,
            Self::Rhythm(active) => *active,
            Self::Value(_) => false,
        }
    }
}
impl Part {
    pub fn new(id: Id, name: impl Into<String>, pattern: Id, instrument: Id) -> Self {
        Self {
            id,
            name: name.into(),
            pattern,
            instrument,
            transpose: 0,
            velocity_scale: 1.0,
            parameter_links: Vec::new(),
        }
    }
}
impl Lane {
    pub fn new(id: Id, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            parts: Vec::new(),
            placements: Vec::new(),
        }
    }
}
impl Placement {
    pub fn new(id: Id, part: Id, start_step: i32, length_steps: u32) -> Self {
        Self {
            id,
            part,
            start_step,
            length_steps,
            phase: PhaseMode::Song,
            offset_steps: 0,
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
    /// The part of this placement from `skip` steps in, `length` steps long, sounding as
    /// it did inside the whole.
    pub fn trimmed(&self, skip: u32, length: u32) -> Placement {
        let mut part = self.clone();
        part.start_step += skip as i32;
        part.length_steps = length;
        if part.phase == PhaseMode::Restart {
            part.offset_steps += skip as i32;
        }
        part.exceptions = self
            .exceptions
            .iter()
            .filter(|o| (skip..skip + length).contains(&o.step))
            .map(|o| Exception {
                step: o.step - skip,
                value: o.value.clone(),
            })
            .collect();
        part
    }
}
impl Default for Project {
    fn default() -> Self {
        Self::empty()
    }
}

impl Project {
    pub fn arrangement_steps(&self) -> usize {
        self.bars * STEPS_PER_BAR
    }
    pub fn step_seconds(&self) -> f64 {
        15.0 / self.bpm
    }
    pub fn pattern(&self, id: Id) -> Option<&Pattern> {
        self.patterns.iter().find(|x| x.id == id)
    }
    pub fn pattern_mut(&mut self, id: Id) -> Option<&mut Pattern> {
        self.patterns.iter_mut().find(|x| x.id == id)
    }
    pub fn instrument(&self, id: Id) -> Option<&InstrumentInstance> {
        self.instruments.iter().find(|x| x.id == id)
    }
    pub fn instrument_mut(&mut self, id: Id) -> Option<&mut InstrumentInstance> {
        self.instruments.iter_mut().find(|x| x.id == id)
    }
    pub fn part(&self, id: Id) -> Option<&Part> {
        self.parts.iter().find(|x| x.id == id)
    }
    pub fn part_mut(&mut self, id: Id) -> Option<&mut Part> {
        self.parts.iter_mut().find(|x| x.id == id)
    }
    pub fn lane(&self, id: Id) -> Option<&Lane> {
        self.lanes.iter().find(|x| x.id == id)
    }
    pub fn lane_mut(&mut self, id: Id) -> Option<&mut Lane> {
        self.lanes.iter_mut().find(|x| x.id == id)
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
    /// The length and the local exceptions of the placement with `id`, on whichever sheet
    /// holds it: the song, a section, or an instance.
    pub fn exceptions_mut(&mut self, id: Id) -> Option<(u32, &mut Vec<Exception>)> {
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
    pub fn channel(&self, id: Id) -> Option<&Channel> {
        self.mixer.channels.iter().find(|x| x.id == id)
    }
    pub fn channel_mut(&mut self, id: Id) -> Option<&mut Channel> {
        self.mixer.channels.iter_mut().find(|x| x.id == id)
    }
    /// Iterate over every mixer insert effect device across all channels and Master.
    pub fn all_inserts(&self) -> impl Iterator<Item = &EffectDevice> {
        self.mixer.all_inserts()
    }

    /// Mutably iterate over every mixer insert effect device across all channels and Master.
    pub fn all_inserts_mut(&mut self) -> impl Iterator<Item = &mut EffectDevice> {
        self.mixer.all_inserts_mut()
    }

    pub fn device(&self, id: Id) -> Option<(ChannelRef, &EffectDevice)> {
        self.mixer
            .channels
            .iter()
            .find_map(|channel| {
                channel
                    .inserts
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| (ChannelRef::Channel(channel.id), d))
            })
            .or_else(|| {
                self.mixer
                    .master
                    .inserts
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| (ChannelRef::Master, d))
            })
    }
    pub fn device_mut(&mut self, id: Id) -> Option<&mut EffectDevice> {
        self.all_inserts_mut().find(|d| d.id == id)
    }
    pub fn channel_name(&self, channel: ChannelRef) -> Option<&str> {
        match channel {
            ChannelRef::Master => Some("Master"),
            ChannelRef::Channel(id) => self.channel(id).map(|c| c.name.as_str()),
        }
    }
    pub fn macro_control(&self, index: u8) -> Option<&MacroControl> {
        self.macros.iter().find(|m| m.index == index)
    }
    pub fn macro_control_mut(&mut self, index: u8) -> Option<&mut MacroControl> {
        self.macros.iter_mut().find(|m| m.index == index)
    }
    pub fn max_id(&self) -> Id {
        self.patterns
            .iter()
            .map(|x| x.id)
            .chain(self.instruments.iter().map(|x| x.id))
            .chain(self.parts.iter().map(|x| x.id))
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
            .chain(self.mixer.channels.iter().map(|x| x.id))
            .chain(self.all_inserts().map(|x| x.id))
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
fn step_int<T>(value: T, direction: i32, size: i32, bounds: &std::ops::RangeInclusive<T>) -> T
where
    T: Copy + TryFrom<i64> + Into<i64>,
{
    let low: i64 = (*bounds.start()).into();
    let high: i64 = (*bounds.end()).into();
    let moved = value.into() + i64::from(direction) * i64::from(size);
    T::try_from(moved.clamp(low, high)).unwrap_or(value)
}

/// Move a unit-range parameter `direction * size`, rounded to whole percent, inside `bounds`.
fn step_unit(value: f32, direction: i32, size: f32, bounds: &std::ops::RangeInclusive<f32>) -> f32 {
    let moved = value + direction as f32 * size;
    ((moved * 100.0).round() / 100.0).clamp(*bounds.start(), *bounds.end())
}
