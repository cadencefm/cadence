//! Strict on-disk `serde` DTOs for retained-material [`Project`] documents,
//! material graph nodes, lanes, sections, placements, overrides, and edits.

use super::rack::{
    DuckDto, EffectDeviceDto, EffectKindDto, LiveFlagsDto, PanelPinDto, PatchCableDto, RackDto,
    RackModLinkDto, RackModulatorDto, RackModuleDto, RackPatchDto, RackSendDto, RackZoneDto,
};
use super::{
    ChoiceDto, LiveTimingDto, MacroControlDto, NoteEventDto, ParamRefDto, RackRefDto,
    StepChangeDto, TimeSignatureDto,
};
use anyhow::Result;
use cadence_core::filter_patterns::GrooveBankRef;
use cadence_core::material::{
    ArpMode, ConductorSlots, ContextMode, Edit, Id, Item, Key, Lane, Launchable, LiveFlags,
    Modulation, Node, NodeBody, Override, PhaseMode, Placement, Project, Section, SectionInstance,
    TransformOp, ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::mixer::Rack;
use cadence_core::music::{EndRule, NoteEvent, StepChange, TimeSignature};
use cadence_core::params::ValueMode;
use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

fn offset_is_zero(offset: &i32) -> bool {
    *offset == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueUnitDto {
    Degrees,
    Normalized,
}

impl From<ValueUnit> for ValueUnitDto {
    fn from(u: ValueUnit) -> Self {
        match u {
            ValueUnit::Degrees => Self::Degrees,
            ValueUnit::Normalized => Self::Normalized,
        }
    }
}

impl From<ValueUnitDto> for ValueUnit {
    fn from(dto: ValueUnitDto) -> Self {
        match dto {
            ValueUnitDto::Degrees => Self::Degrees,
            ValueUnitDto::Normalized => Self::Normalized,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValuePointDto {
    pub step: u32,
    pub value: f32,
}

impl From<ValuePoint> for ValuePointDto {
    fn from(p: ValuePoint) -> Self {
        Self {
            step: p.step,
            value: p.value,
        }
    }
}

impl From<ValuePointDto> for ValuePoint {
    fn from(dto: ValuePointDto) -> Self {
        Self {
            step: dto.step,
            value: dto.value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransformOpDto {
    Follow,
    Mask,
    Transpose {
        semitones: i16,
    },
    Velocity {
        scale: f32,
    },
    Shape,
    Control {
        target: String,
    },
    NotesFromValues {
        degree_offset: i16,
        velocity: f32,
        gate: f32,
    },
    TimeScale {
        num: u16,
        den: u16,
    },
    Swing {
        amount: f32,
    },
    Ratchet {
        count: u8,
    },
    Shift {
        steps: i32,
    },
    Reverse,
    Chance {
        probability: f32,
        seed: u32,
    },
    Every {
        interval: u16,
    },
    Arp {
        mode: ChoiceDto<ArpMode>,
        rate: u8,
    },
    RangeFold {
        low_midi: u8,
        high_midi: u8,
    },
    Concat,
    Stack,
}

impl From<&TransformOp> for TransformOpDto {
    fn from(op: &TransformOp) -> Self {
        match op {
            TransformOp::Follow => Self::Follow,
            TransformOp::Mask => Self::Mask,
            TransformOp::Transpose { semitones } => Self::Transpose {
                semitones: *semitones,
            },
            TransformOp::Velocity { scale } => Self::Velocity { scale: *scale },
            TransformOp::Shape => Self::Shape,
            TransformOp::Control { target } => Self::Control {
                target: target.clone(),
            },
            TransformOp::NotesFromValues {
                degree_offset,
                velocity,
                gate,
            } => Self::NotesFromValues {
                degree_offset: *degree_offset,
                velocity: velocity.as_f32(),
                gate: gate.as_f32(),
            },
            TransformOp::TimeScale { num, den } => Self::TimeScale {
                num: *num,
                den: *den,
            },
            TransformOp::Swing { amount } => Self::Swing { amount: *amount },
            TransformOp::Ratchet { count } => Self::Ratchet { count: *count },
            TransformOp::Shift { steps } => Self::Shift { steps: *steps },
            TransformOp::Reverse => Self::Reverse,
            TransformOp::Chance { probability, seed } => Self::Chance {
                probability: *probability,
                seed: *seed,
            },
            TransformOp::Every { interval } => Self::Every {
                interval: *interval,
            },
            TransformOp::Arp { mode, rate } => Self::Arp {
                mode: (*mode).into(),
                rate: *rate,
            },
            TransformOp::RangeFold {
                low_midi,
                high_midi,
            } => Self::RangeFold {
                low_midi: *low_midi,
                high_midi: *high_midi,
            },
            TransformOp::Concat => Self::Concat,
            TransformOp::Stack => Self::Stack,
        }
    }
}

impl TryFrom<TransformOpDto> for TransformOp {
    type Error = anyhow::Error;
    fn try_from(dto: TransformOpDto) -> Result<Self> {
        Ok(match dto {
            TransformOpDto::Follow => Self::Follow,
            TransformOpDto::Mask => Self::Mask,
            TransformOpDto::Transpose { semitones } => Self::Transpose { semitones },
            TransformOpDto::Velocity { scale } => Self::Velocity { scale },
            TransformOpDto::Shape => Self::Shape,
            TransformOpDto::Control { target } => Self::Control { target },
            TransformOpDto::NotesFromValues {
                degree_offset,
                velocity,
                gate,
            } => Self::NotesFromValues {
                degree_offset,
                velocity: velocity.try_into()?,
                gate: gate.try_into()?,
            },
            TransformOpDto::TimeScale { num, den } => Self::TimeScale { num, den },
            TransformOpDto::Swing { amount } => Self::Swing { amount },
            TransformOpDto::Ratchet { count } => Self::Ratchet { count },
            TransformOpDto::Shift { steps } => Self::Shift { steps },
            TransformOpDto::Reverse => Self::Reverse,
            TransformOpDto::Chance { probability, seed } => Self::Chance { probability, seed },
            TransformOpDto::Every { interval } => Self::Every { interval },
            TransformOpDto::Arp { mode, rate } => Self::Arp {
                mode: mode.into_inner(),
                rate,
            },
            TransformOpDto::RangeFold {
                low_midi,
                high_midi,
            } => Self::RangeFold {
                low_midi,
                high_midi,
            },
            TransformOpDto::Concat => Self::Concat,
            TransformOpDto::Stack => Self::Stack,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeBodyDto {
    Notes {
        length_steps: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        events: Vec<NoteEventDto>,
    },
    Rhythm {
        steps: Vec<bool>,
    },
    Values {
        unit: ValueUnitDto,
        period: u32,
        mode: ChoiceDto<ValueMode>,
        points: Vec<ValuePointDto>,
    },
    SeededValues {
        unit: ValueUnitDto,
        period: u32,
        seed: u64,
        min: f32,
        max: f32,
    },
    Euclidean {
        pulses: u16,
        steps: u16,
        rotation: i16,
    },
    Apply {
        op: TransformOpDto,
        #[serde(default, skip_serializing_if = "is_false")]
        bypassed: bool,
        main: Id,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        side: Vec<Id>,
    },
    Variation {
        base: Id,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changes: Vec<StepChangeDto>,
    },
}

impl From<&NodeBody> for NodeBodyDto {
    fn from(body: &NodeBody) -> Self {
        match body {
            NodeBody::Notes {
                length_steps,
                events,
            } => Self::Notes {
                length_steps: *length_steps,
                events: events.iter().map(Into::into).collect(),
            },
            NodeBody::Rhythm { steps } => Self::Rhythm {
                steps: steps.clone(),
            },
            NodeBody::Values {
                unit,
                period,
                mode,
                points,
            } => Self::Values {
                unit: (*unit).into(),
                period: *period,
                mode: (*mode).into(),
                points: points.iter().copied().map(Into::into).collect(),
            },
            NodeBody::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => Self::SeededValues {
                unit: (*unit).into(),
                period: *period,
                seed: *seed,
                min: *min,
                max: *max,
            },
            NodeBody::Euclidean {
                pulses,
                steps,
                rotation,
            } => Self::Euclidean {
                pulses: *pulses,
                steps: *steps,
                rotation: *rotation,
            },
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => Self::Apply {
                op: op.into(),
                bypassed: *bypassed,
                main: *main,
                side: side.clone(),
            },
            NodeBody::Variation { base, changes } => Self::Variation {
                base: *base,
                changes: changes.iter().map(Into::into).collect(),
            },
        }
    }
}

impl TryFrom<NodeBodyDto> for NodeBody {
    type Error = anyhow::Error;

    fn try_from(dto: NodeBodyDto) -> Result<Self> {
        Ok(match dto {
            NodeBodyDto::Notes {
                length_steps,
                events,
            } => Self::Notes {
                length_steps,
                events: events
                    .into_iter()
                    .map(NoteEvent::try_from)
                    .collect::<Result<Vec<_>>>()?,
            },
            NodeBodyDto::Rhythm { steps } => Self::Rhythm { steps },
            NodeBodyDto::Values {
                unit,
                period,
                mode,
                points,
            } => Self::Values {
                unit: unit.into(),
                period,
                mode: mode.into_inner(),
                points: points.into_iter().map(Into::into).collect(),
            },
            NodeBodyDto::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => Self::SeededValues {
                unit: unit.into(),
                period,
                seed,
                min,
                max,
            },
            NodeBodyDto::Euclidean {
                pulses,
                steps,
                rotation,
            } => Self::Euclidean {
                pulses,
                steps,
                rotation,
            },
            NodeBodyDto::Apply {
                op,
                bypassed,
                main,
                side,
            } => Self::Apply {
                op: op.try_into()?,
                bypassed,
                main,
                side,
            },
            NodeBodyDto::Variation { base, changes } => Self::Variation {
                base,
                changes: changes
                    .into_iter()
                    .map(StepChange::try_from)
                    .collect::<Result<Vec<_>>>()?,
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDto {
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub body: NodeBodyDto,
}

impl From<&Node> for NodeDto {
    fn from(n: &Node) -> Self {
        Self {
            id: n.id,
            name: n.name.clone(),
            body: (&n.body).into(),
        }
    }
}

impl TryFrom<NodeDto> for Node {
    type Error = anyhow::Error;

    fn try_from(dto: NodeDto) -> Result<Self> {
        Ok(Self {
            id: dto.id,
            name: dto.name,
            body: NodeBody::try_from(dto.body)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyDto {
    pub root_midi: u8,
    pub scale: Vec<i8>,
}

impl From<&Key> for KeyDto {
    fn from(k: &Key) -> Self {
        Self {
            root_midi: k.root_midi(),
            scale: k.scale().to_vec(),
        }
    }
}

impl TryFrom<KeyDto> for Key {
    type Error = anyhow::Error;

    fn try_from(dto: KeyDto) -> Result<Self> {
        Self::new(dto.root_midi, dto.scale)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConductorSlotsDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_signature: Option<TimeSignatureDto>,
}

impl ConductorSlotsDto {
    pub fn is_empty(&self) -> bool {
        self.key.is_none()
            && self.harmony.is_none()
            && self.tempo.is_none()
            && self.feel.is_none()
            && self.time_signature.is_none()
    }
}

impl From<&ConductorSlots> for ConductorSlotsDto {
    fn from(c: &ConductorSlots) -> Self {
        Self {
            key: c.key.as_ref().map(Into::into),
            harmony: c.harmony,
            tempo: c.tempo,
            feel: c.feel,
            time_signature: c.time_signature.map(Into::into),
        }
    }
}

impl TryFrom<ConductorSlotsDto> for ConductorSlots {
    type Error = anyhow::Error;

    fn try_from(dto: ConductorSlotsDto) -> Result<Self> {
        Ok(Self {
            key: dto.key.map(Key::try_from).transpose()?,
            harmony: dto.harmony,
            tempo: dto.tempo,
            feel: dto.feel,
            time_signature: dto
                .time_signature
                .map(TimeSignature::try_from)
                .transpose()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSlotsDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transpose: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamics: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
}

impl VoiceSlotsDto {
    pub fn is_empty(&self) -> bool {
        self.transpose.is_none() && self.dynamics.is_none() && self.feel.is_none()
    }
}

impl From<VoiceSlots> for VoiceSlotsDto {
    fn from(v: VoiceSlots) -> Self {
        Self {
            transpose: v.transpose,
            dynamics: v.dynamics,
            feel: v.feel,
        }
    }
}

impl From<VoiceSlotsDto> for VoiceSlots {
    fn from(dto: VoiceSlotsDto) -> Self {
        Self {
            transpose: dto.transpose,
            dynamics: dto.dynamics,
            feel: dto.feel,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    content = "instance",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ContextModeDto {
    #[default]
    Follow,
    Own,
    Instance(Id),
}

impl ContextModeDto {
    pub fn is_follow(&self) -> bool {
        matches!(self, Self::Follow)
    }
}

impl From<ContextMode> for ContextModeDto {
    fn from(m: ContextMode) -> Self {
        match m {
            ContextMode::Follow => Self::Follow,
            ContextMode::Own => Self::Own,
            ContextMode::Instance(id) => Self::Instance(id),
        }
    }
}

impl From<ContextModeDto> for ContextMode {
    fn from(dto: ContextModeDto) -> Self {
        match dto {
            ContextModeDto::Follow => Self::Follow,
            ContextModeDto::Own => Self::Own,
            ContextModeDto::Instance(id) => Self::Instance(id),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchableDto {
    pub node: Id,
    #[serde(default)]
    pub phase: ChoiceDto<PhaseMode>,
    #[serde(default, skip_serializing_if = "offset_is_zero")]
    pub offset_steps: i32,
}

impl From<Launchable> for LaunchableDto {
    fn from(l: Launchable) -> Self {
        Self {
            node: l.node,
            phase: l.phase.into(),
            offset_steps: l.offset_steps,
        }
    }
}

impl From<LaunchableDto> for Launchable {
    fn from(dto: LaunchableDto) -> Self {
        Self {
            node: dto.node,
            phase: dto.phase.into_inner(),
            offset_steps: dto.offset_steps,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideDto {
    pub lane: Id,
    pub entry: LaunchableDto,
    pub anchor: u64,
}

impl From<Override> for OverrideDto {
    fn from(ov: Override) -> Self {
        Self {
            lane: ov.lane,
            entry: ov.entry.into(),
            anchor: ov.anchor,
        }
    }
}

impl From<OverrideDto> for Override {
    fn from(dto: OverrideDto) -> Self {
        Self {
            lane: dto.lane,
            entry: dto.entry.into(),
            anchor: dto.anchor,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementDto {
    pub id: Id,
    pub node: Id,
    pub start_step: i32,
    pub length_steps: u32,
    #[serde(default)]
    pub phase: ChoiceDto<PhaseMode>,
    #[serde(default, skip_serializing_if = "offset_is_zero")]
    pub offset_steps: i32,
    #[serde(default, skip_serializing_if = "ContextModeDto::is_follow")]
    pub context: ContextModeDto,
    #[serde(default, skip_serializing_if = "VoiceSlotsDto::is_empty")]
    pub voice: VoiceSlotsDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<StepChangeDto>,
}

impl From<&Placement> for PlacementDto {
    fn from(p: &Placement) -> Self {
        Self {
            id: p.id,
            node: p.node,
            start_step: p.start_step,
            length_steps: p.length_steps,
            phase: p.phase.into(),
            offset_steps: p.offset_steps,
            context: p.context.into(),
            voice: p.voice.into(),
            exceptions: p.exceptions.iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<PlacementDto> for Placement {
    type Error = anyhow::Error;

    fn try_from(dto: PlacementDto) -> Result<Self> {
        Ok(Self {
            id: dto.id,
            node: dto.node,
            start_step: dto.start_step,
            length_steps: dto.length_steps,
            phase: dto.phase.into_inner(),
            offset_steps: dto.offset_steps,
            context: dto.context.into(),
            voice: dto.voice.into(),
            exceptions: dto
                .exceptions
                .into_iter()
                .map(StepChange::try_from)
                .collect::<Result<Vec<_>>>()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneDto {
    pub id: Id,
    pub name: String,
    pub rack: Id,
    #[serde(default, skip_serializing_if = "VoiceSlotsDto::is_empty")]
    pub voice: VoiceSlotsDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch: Vec<LaunchableDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<PlacementDto>,
}

impl From<&Lane> for LaneDto {
    fn from(l: &Lane) -> Self {
        Self {
            id: l.id,
            name: l.name.clone(),
            rack: l.rack,
            voice: l.voice.into(),
            launch: l.launch.iter().copied().map(Into::into).collect(),
            placements: l.placements.iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<LaneDto> for Lane {
    type Error = anyhow::Error;

    fn try_from(dto: LaneDto) -> Result<Self> {
        Ok(Self {
            id: dto.id,
            name: dto.name,
            rack: dto.rack,
            voice: dto.voice.into(),
            launch: dto.launch.into_iter().map(Into::into).collect(),
            placements: dto
                .placements
                .into_iter()
                .map(Placement::try_from)
                .collect::<Result<Vec<_>>>()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ItemDto {
    Play {
        lane: Id,
        placement: PlacementDto,
    },
    Silence {
        id: Id,
        lane: Id,
        start_step: i32,
        length_steps: u32,
    },
}

impl From<&Item> for ItemDto {
    fn from(i: &Item) -> Self {
        match i {
            Item::Play { lane, placement } => Self::Play {
                lane: *lane,
                placement: placement.into(),
            },
            Item::Silence {
                id,
                lane,
                start_step,
                length_steps,
            } => Self::Silence {
                id: *id,
                lane: *lane,
                start_step: *start_step,
                length_steps: *length_steps,
            },
        }
    }
}

impl TryFrom<ItemDto> for Item {
    type Error = anyhow::Error;

    fn try_from(dto: ItemDto) -> Result<Self> {
        Ok(match dto {
            ItemDto::Play { lane, placement } => Self::Play {
                lane,
                placement: Placement::try_from(placement)?,
            },
            ItemDto::Silence {
                id,
                lane,
                start_step,
                length_steps,
            } => Self::Silence {
                id,
                lane,
                start_step,
                length_steps,
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionDto {
    pub id: Id,
    pub name: String,
    pub length_steps: u32,
    #[serde(default, skip_serializing_if = "ConductorSlotsDto::is_empty")]
    pub conductor: ConductorSlotsDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<(ParamRefDto, f32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_overrides: Vec<(Id, Id)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemDto>,
}

impl From<&Section> for SectionDto {
    fn from(s: &Section) -> Self {
        Self {
            id: s.id,
            name: s.name.clone(),
            length_steps: s.length_steps,
            conductor: (&s.conductor).into(),
            values: s.values.iter().map(|&(p, v)| (p.into(), v)).collect(),
            node_overrides: s.node_overrides.clone(),
            items: s.items.iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<SectionDto> for Section {
    type Error = anyhow::Error;

    fn try_from(dto: SectionDto) -> Result<Self> {
        Ok(Self {
            id: dto.id,
            name: dto.name,
            length_steps: dto.length_steps,
            conductor: ConductorSlots::try_from(dto.conductor)?,
            values: dto.values.into_iter().map(|(p, v)| (p.into(), v)).collect(),
            node_overrides: dto.node_overrides,
            items: dto
                .items
                .into_iter()
                .map(Item::try_from)
                .collect::<Result<Vec<_>>>()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionInstanceDto {
    pub id: Id,
    pub section: Id,
    pub start_step: u32,
    #[serde(default, skip_serializing_if = "ConductorSlotsDto::is_empty")]
    pub conductor: ConductorSlotsDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<(ParamRefDto, f32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_overrides: Vec<(Id, Id)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<ItemDto>,
}

impl From<&SectionInstance> for SectionInstanceDto {
    fn from(i: &SectionInstance) -> Self {
        Self {
            id: i.id,
            section: i.section,
            start_step: i.start_step,
            conductor: (&i.conductor).into(),
            values: i.values.iter().map(|&(p, v)| (p.into(), v)).collect(),
            node_overrides: i.node_overrides.clone(),
            overrides: i.overrides.iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<SectionInstanceDto> for SectionInstance {
    type Error = anyhow::Error;

    fn try_from(dto: SectionInstanceDto) -> Result<Self> {
        Ok(Self {
            id: dto.id,
            section: dto.section,
            start_step: dto.start_step,
            conductor: ConductorSlots::try_from(dto.conductor)?,
            values: dto.values.into_iter().map(|(p, v)| (p.into(), v)).collect(),
            node_overrides: dto.node_overrides,
            overrides: dto
                .overrides
                .into_iter()
                .map(Item::try_from)
                .collect::<Result<Vec<_>>>()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModulationDto {
    pub id: Id,
    pub name: String,
    pub target: ParamRefDto,
    pub node: Id,
}

impl From<&Modulation> for ModulationDto {
    fn from(m: &Modulation) -> Self {
        Self {
            id: m.id,
            name: m.name.clone(),
            target: m.target.into(),
            node: m.node,
        }
    }
}

impl From<ModulationDto> for Modulation {
    fn from(dto: ModulationDto) -> Self {
        Self {
            id: dto.id,
            name: dto.name,
            target: dto.target.into(),
            node: dto.node,
        }
    }
}

/// Strict on-disk representation of a standalone [`Project`] (embedded in takes/RPCs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDto {
    pub version: u32,
    pub title: String,
    pub bpm: f64,
    pub time_signature: TimeSignatureDto,
    pub root_midi: u8,
    pub scale: Vec<i8>,
    pub bars: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
    pub nodes: Vec<NodeDto>,
    pub racks: Vec<RackDto>,
    pub master: RackDto,
    pub lanes: Vec<LaneDto>,
    pub sections: Vec<SectionDto>,
    pub instances: Vec<SectionInstanceDto>,
    pub ducks: Vec<DuckDto>,
    pub modulations: Vec<ModulationDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<MacroControlDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groove_bank: Option<GrooveBankRefDto>,
    #[serde(default, skip_serializing_if = "LiveTimingDto::is_default")]
    pub timing: LiveTimingDto,
    pub end: ChoiceDto<EndRule>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrooveBankRefDto {
    pub path: String,
    pub fingerprint: String,
}

impl From<&GrooveBankRef> for GrooveBankRefDto {
    fn from(reference: &GrooveBankRef) -> Self {
        Self {
            path: reference.path.clone(),
            fingerprint: reference.fingerprint.clone(),
        }
    }
}

impl From<GrooveBankRefDto> for GrooveBankRef {
    fn from(dto: GrooveBankRefDto) -> Self {
        Self {
            path: dto.path,
            fingerprint: dto.fingerprint,
        }
    }
}

impl From<&Project> for ProjectDto {
    fn from(p: &Project) -> Self {
        Self {
            version: p.version,
            title: p.title.to_string(),
            bpm: p.bpm.as_f64(),
            time_signature: p.time_signature.into(),
            root_midi: p.root_midi,
            scale: p.scale.clone(),
            bars: p.bars.get(),
            harmony: p.harmony,
            feel: p.feel,
            nodes: p.nodes.iter().map(Into::into).collect(),
            racks: p.racks.iter().map(Into::into).collect(),
            master: (&p.master).into(),
            lanes: p.lanes.iter().map(Into::into).collect(),
            sections: p.sections.iter().map(Into::into).collect(),
            instances: p.instances.iter().map(Into::into).collect(),
            ducks: p.ducks.iter().map(Into::into).collect(),
            modulations: p.modulations.iter().map(Into::into).collect(),
            macros: p.macros.iter().map(Into::into).collect(),
            groove_bank: p.groove_bank.as_ref().map(Into::into),
            timing: p.timing.into(),
            end: p.end.into(),
        }
    }
}

impl TryFrom<ProjectDto> for Project {
    type Error = anyhow::Error;

    fn try_from(dto: ProjectDto) -> Result<Self> {
        Ok(Self {
            version: dto.version,
            title: cadence_core::domain::SongName::new(dto.title, "Project")?,
            bpm: cadence_core::domain::Bpm::new(dto.bpm)?,
            time_signature: TimeSignature::try_from(dto.time_signature)?,
            root_midi: dto.root_midi,
            scale: dto.scale,
            bars: dto.bars.try_into()?,
            harmony: dto.harmony,
            feel: dto.feel,
            nodes: dto
                .nodes
                .into_iter()
                .map(Node::try_from)
                .collect::<Result<Vec<_>>>()?,
            racks: dto
                .racks
                .into_iter()
                .map(Rack::try_from)
                .collect::<Result<_>>()?,
            master: dto.master.try_into()?,
            lanes: dto
                .lanes
                .into_iter()
                .map(Lane::try_from)
                .collect::<Result<Vec<_>>>()?,
            sections: dto
                .sections
                .into_iter()
                .map(Section::try_from)
                .collect::<Result<Vec<_>>>()?,
            instances: dto
                .instances
                .into_iter()
                .map(SectionInstance::try_from)
                .collect::<Result<Vec<_>>>()?,
            ducks: dto
                .ducks
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<Vec<_>>>()?,
            modulations: dto.modulations.into_iter().map(Into::into).collect(),
            macros: dto.macros.into_iter().map(Into::into).collect(),
            groove_bank: dto.groove_bank.map(Into::into),
            timing: dto.timing.into(),
            end: dto.end.into_inner(),
        })
    }
}

/// Flat persisted `.json` document (`Project` fields + optional `flags`),
/// enforcing `deny_unknown_fields` in a single typed pass with zero DOM buffering.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentFileDto {
    pub version: u32,
    pub title: String,
    pub bpm: f64,
    pub time_signature: TimeSignatureDto,
    pub root_midi: u8,
    pub scale: Vec<i8>,
    pub bars: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<f32>,
    pub nodes: Vec<NodeDto>,
    pub racks: Vec<RackDto>,
    pub master: RackDto,
    pub lanes: Vec<LaneDto>,
    pub sections: Vec<SectionDto>,
    pub instances: Vec<SectionInstanceDto>,
    pub ducks: Vec<DuckDto>,
    pub modulations: Vec<ModulationDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<MacroControlDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groove_bank: Option<GrooveBankRefDto>,
    #[serde(default, skip_serializing_if = "LiveTimingDto::is_default")]
    pub timing: LiveTimingDto,
    pub end: ChoiceDto<EndRule>,
    #[serde(default, skip_serializing_if = "LiveFlagsDto::is_empty")]
    pub flags: LiveFlagsDto,
}

impl DocumentFileDto {
    pub fn from_parts(project: &Project, flags: &LiveFlags) -> Self {
        let p = ProjectDto::from(project);
        Self {
            version: p.version,
            title: p.title,
            bpm: p.bpm,
            time_signature: p.time_signature,
            root_midi: p.root_midi,
            scale: p.scale,
            bars: p.bars,
            harmony: p.harmony,
            feel: p.feel,
            nodes: p.nodes,
            racks: p.racks,
            master: p.master,
            lanes: p.lanes,
            sections: p.sections,
            instances: p.instances,
            ducks: p.ducks,
            modulations: p.modulations,
            macros: p.macros,
            groove_bank: p.groove_bank,
            timing: p.timing,
            end: p.end,
            flags: LiveFlagsDto::from(flags),
        }
    }

    pub fn into_parts(self) -> Result<(Project, LiveFlags)> {
        let flags = LiveFlags::from(self.flags);
        let project = Project::try_from(ProjectDto {
            version: self.version,
            title: self.title,
            bpm: self.bpm,
            time_signature: self.time_signature,
            root_midi: self.root_midi,
            scale: self.scale,
            bars: self.bars,
            harmony: self.harmony,
            feel: self.feel,
            nodes: self.nodes,
            racks: self.racks,
            master: self.master,
            lanes: self.lanes,
            sections: self.sections,
            instances: self.instances,
            ducks: self.ducks,
            modulations: self.modulations,
            macros: self.macros,
            groove_bank: self.groove_bank,
            timing: self.timing,
            end: self.end,
        })?;
        Ok((project, flags))
    }
}

/// Strict on-disk/wire DTO for [`Edit`] transactions (used in `.take.jsonl` journals
/// and edge host protocols).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum EditDto {
    InsertStage {
        node: NodeDto,
    },
    PutNode {
        node: NodeDto,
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
        events: Vec<NoteEventDto>,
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
        events: Option<Vec<NoteEventDto>>,
    },
    SetNodeBypass {
        node: Id,
        bypassed: bool,
    },
    CreateRack {
        rack: RackDto,
    },
    UpdateRackMeta {
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<RackRefDto>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sends: Option<Vec<RackSendDto>>,
    },
    UpdateRackVoice {
        id: Id,
        voice: RackPatchDto,
    },
    ReplaceRackVoice {
        id: Id,
        voice: RackPatchDto,
    },
    AddRackZone {
        rack: Id,
        zone: RackZoneDto,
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
        module: RackModuleDto,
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
        cable: PatchCableDto,
    },
    DisconnectCable {
        rack: Id,
        zone: u16,
        cable: u16,
    },
    PinPanelControl {
        rack: Id,
        pin: PanelPinDto,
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
        lane: LaneDto,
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
        entry: LaunchableDto,
    },
    DropLaunchable {
        lane: Id,
        node: Id,
    },
    PutPlacement {
        lane: Id,
        placement: PlacementDto,
    },
    RemovePlacement {
        id: Id,
    },
    SetException {
        placement: Id,
        step: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        events: Option<Vec<NoteEventDto>>,
    },
    PutSection {
        section: SectionDto,
    },
    RemoveSection {
        id: Id,
    },
    PutInstance {
        instance: SectionInstanceDto,
    },
    RemoveInstance {
        id: Id,
    },
    SetSectionValue {
        section: Id,
        address: ParamRefDto,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f32>,
    },
    SetInstanceValue {
        instance: Id,
        address: ParamRefDto,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f32>,
    },
    SetSectionNodeOverride {
        section: Id,
        target: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replacement: Option<Id>,
    },
    SetInstanceNodeOverride {
        instance: Id,
        target: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replacement: Option<Id>,
    },
    AddEffect {
        rack: RackRefDto,
        device: EffectDeviceDto,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemoveEffect {
        device: Id,
    },
    MoveEffect {
        device: Id,
        target_rack: RackRefDto,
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
        kind: Option<EffectKindDto>,
    },
    AddRackModulator {
        rack: RackRefDto,
        modulator: RackModulatorDto,
    },
    RemoveRackModulator {
        rack: RackRefDto,
        modulator: u16,
    },
    UpdateRackModulator {
        rack: RackRefDto,
        modulator: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bypassed: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "super::deserialize_double_option"
        )]
        trigger_lane: Option<Option<Id>>,
    },
    AddRackModLink {
        rack: RackRefDto,
        link: RackModLinkDto,
    },
    RemoveRackModLink {
        rack: RackRefDto,
        link: u16,
    },
    SetParam {
        address: ParamRefDto,
        value: f32,
    },
    PutModulation {
        modulation: ModulationDto,
    },
    RemoveModulation {
        id: Id,
    },
    PutDuck {
        duck: DuckDto,
    },
    RemoveDuck {
        id: Id,
    },
    SetTempo {
        bpm: f64,
    },
    SetTimeSignature {
        time_signature: TimeSignatureDto,
    },
    SetKey {
        root_midi: u8,
        scale: Vec<i8>,
    },
    SetHarmony {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<Id>,
    },
    SetFeel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        amount: Option<f32>,
    },
    SetEndRule {
        end: ChoiceDto<EndRule>,
    },
    SetBars {
        bars: usize,
    },
    RenameProject {
        title: String,
    },
    SetLiveTiming {
        timing: LiveTimingDto,
    },
    SetMacroValue {
        index: u8,
        value: f32,
    },
    PutMacro {
        macro_control: MacroControlDto,
    },
    RemoveMacro {
        index: u8,
    },
}

impl From<&Edit> for EditDto {
    fn from(edit: &Edit) -> Self {
        match edit {
            Edit::InsertStage { node } => Self::InsertStage { node: node.into() },
            Edit::PutNode { node } => Self::PutNode { node: node.into() },
            Edit::RemoveNode { id } => Self::RemoveNode { id: *id },
            Edit::RenameNode { id, name } => Self::RenameNode {
                id: *id,
                name: name.clone(),
            },
            Edit::SetNote { node, step, events } => Self::SetNote {
                node: *node,
                step: *step,
                events: events.iter().map(Into::into).collect(),
            },
            Edit::SetRhythm { node, step, active } => Self::SetRhythm {
                node: *node,
                step: *step,
                active: *active,
            },
            Edit::SetValue { node, step, value } => Self::SetValue {
                node: *node,
                step: *step,
                value: *value,
            },
            Edit::ResizeNode { node, length } => Self::ResizeNode {
                node: *node,
                length: *length,
            },
            Edit::ForkNode { source, id, name } => Self::ForkNode {
                source: *source,
                id: *id,
                name: name.clone(),
            },
            Edit::FreezeNode {
                source,
                id,
                name,
                start,
                length,
            } => Self::FreezeNode {
                source: *source,
                id: *id,
                name: name.clone(),
                start: *start,
                length: *length,
            },
            Edit::SetVariationStep { node, step, events } => Self::SetVariationStep {
                node: *node,
                step: *step,
                events: events
                    .as_ref()
                    .map(|list| list.iter().map(Into::into).collect()),
            },
            Edit::SetNodeBypass { node, bypassed } => Self::SetNodeBypass {
                node: *node,
                bypassed: *bypassed,
            },
            Edit::CreateRack { rack } => Self::CreateRack { rack: rack.into() },
            Edit::UpdateRackMeta {
                id,
                name,
                output,
                sends,
            } => Self::UpdateRackMeta {
                id: *id,
                name: name.clone(),
                output: output.map(Into::into),
                sends: sends
                    .as_ref()
                    .map(|list| list.iter().map(Into::into).collect()),
            },
            Edit::UpdateRackVoice { id, voice } => Self::UpdateRackVoice {
                id: *id,
                voice: voice.into(),
            },
            Edit::ReplaceRackVoice { id, voice } => Self::ReplaceRackVoice {
                id: *id,
                voice: voice.into(),
            },
            Edit::AddRackZone { rack, zone, index } => Self::AddRackZone {
                rack: *rack,
                zone: zone.into(),
                index: *index,
            },
            Edit::RemoveRackZone { rack, zone } => Self::RemoveRackZone {
                rack: *rack,
                zone: *zone,
            },
            Edit::ReorderRackZone {
                rack,
                zone,
                target_index,
            } => Self::ReorderRackZone {
                rack: *rack,
                zone: *zone,
                target_index: *target_index,
            },
            Edit::AddRackModule { rack, zone, module } => Self::AddRackModule {
                rack: *rack,
                zone: *zone,
                module: module.into(),
            },
            Edit::RemoveRackModule { rack, zone, module } => Self::RemoveRackModule {
                rack: *rack,
                zone: *zone,
                module: *module,
            },
            Edit::RenameRackModule {
                rack,
                zone,
                module,
                name,
            } => Self::RenameRackModule {
                rack: *rack,
                zone: *zone,
                module: *module,
                name: name.clone(),
            },
            Edit::SetRackModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => Self::SetRackModuleBypass {
                rack: *rack,
                zone: *zone,
                module: *module,
                bypassed: *bypassed,
            },
            Edit::SetRackZoneMuted { rack, zone, muted } => Self::SetRackZoneMuted {
                rack: *rack,
                zone: *zone,
                muted: *muted,
            },
            Edit::SetRackZoneSolo { rack, zone, solo } => Self::SetRackZoneSolo {
                rack: *rack,
                zone: *zone,
                solo: *solo,
            },
            Edit::ConnectCable { rack, zone, cable } => Self::ConnectCable {
                rack: *rack,
                zone: *zone,
                cable: (*cable).into(),
            },
            Edit::DisconnectCable { rack, zone, cable } => Self::DisconnectCable {
                rack: *rack,
                zone: *zone,
                cable: *cable,
            },
            Edit::PinPanelControl { rack, pin, index } => Self::PinPanelControl {
                rack: *rack,
                pin: pin.into(),
                index: *index,
            },
            Edit::UnpinPanelControl { rack, index } => Self::UnpinPanelControl {
                rack: *rack,
                index: *index,
            },
            Edit::RemoveRack { id } => Self::RemoveRack { id: *id },
            Edit::PutLane { lane } => Self::PutLane { lane: lane.into() },
            Edit::RemoveLane { id } => Self::RemoveLane { id: *id },
            Edit::ReorderLane { lane, target_index } => Self::ReorderLane {
                lane: *lane,
                target_index: *target_index,
            },
            Edit::AddLaunchable { lane, entry } => Self::AddLaunchable {
                lane: *lane,
                entry: (*entry).into(),
            },
            Edit::DropLaunchable { lane, node } => Self::DropLaunchable {
                lane: *lane,
                node: *node,
            },
            Edit::PutPlacement { lane, placement } => Self::PutPlacement {
                lane: *lane,
                placement: placement.into(),
            },
            Edit::RemovePlacement { id } => Self::RemovePlacement { id: *id },
            Edit::SetException {
                placement,
                step,
                events,
            } => Self::SetException {
                placement: *placement,
                step: *step,
                events: events
                    .as_ref()
                    .map(|list| list.iter().map(Into::into).collect()),
            },
            Edit::PutSection { section } => Self::PutSection {
                section: section.into(),
            },
            Edit::RemoveSection { id } => Self::RemoveSection { id: *id },
            Edit::PutInstance { instance } => Self::PutInstance {
                instance: instance.into(),
            },
            Edit::RemoveInstance { id } => Self::RemoveInstance { id: *id },
            Edit::SetSectionValue {
                section,
                address,
                value,
            } => Self::SetSectionValue {
                section: *section,
                address: (*address).into(),
                value: *value,
            },
            Edit::SetInstanceValue {
                instance,
                address,
                value,
            } => Self::SetInstanceValue {
                instance: *instance,
                address: (*address).into(),
                value: *value,
            },
            Edit::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => Self::SetSectionNodeOverride {
                section: *section,
                target: *target,
                replacement: *replacement,
            },
            Edit::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => Self::SetInstanceNodeOverride {
                instance: *instance,
                target: *target,
                replacement: *replacement,
            },
            Edit::AddEffect {
                rack,
                device,
                index,
            } => Self::AddEffect {
                rack: (*rack).into(),
                device: device.into(),
                index: *index,
            },
            Edit::RemoveEffect { device } => Self::RemoveEffect { device: *device },
            Edit::MoveEffect {
                device,
                target_rack,
                target_slot,
            } => Self::MoveEffect {
                device: *device,
                target_rack: (*target_rack).into(),
                target_slot: *target_slot,
            },
            Edit::UpdateEffect {
                device,
                name,
                bypassed,
                kind,
            } => Self::UpdateEffect {
                device: *device,
                name: name.clone(),
                bypassed: *bypassed,
                kind: kind.map(Into::into),
            },
            Edit::AddRackModulator { rack, modulator } => Self::AddRackModulator {
                rack: (*rack).into(),
                modulator: modulator.into(),
            },
            Edit::RemoveRackModulator { rack, modulator } => Self::RemoveRackModulator {
                rack: (*rack).into(),
                modulator: *modulator,
            },
            Edit::UpdateRackModulator {
                rack,
                modulator,
                name,
                bypassed,
                trigger_lane,
            } => Self::UpdateRackModulator {
                rack: (*rack).into(),
                modulator: *modulator,
                name: name.clone(),
                bypassed: *bypassed,
                trigger_lane: *trigger_lane,
            },
            Edit::AddRackModLink { rack, link } => Self::AddRackModLink {
                rack: (*rack).into(),
                link: (*link).into(),
            },
            Edit::RemoveRackModLink { rack, link } => Self::RemoveRackModLink {
                rack: (*rack).into(),
                link: *link,
            },
            Edit::SetParam { address, value } => Self::SetParam {
                address: (*address).into(),
                value: *value,
            },
            Edit::PutModulation { modulation } => Self::PutModulation {
                modulation: modulation.into(),
            },
            Edit::RemoveModulation { id } => Self::RemoveModulation { id: *id },
            Edit::PutDuck { duck } => Self::PutDuck { duck: duck.into() },
            Edit::RemoveDuck { id } => Self::RemoveDuck { id: *id },
            Edit::SetTempo { bpm } => Self::SetTempo { bpm: *bpm },
            Edit::SetTimeSignature { time_signature } => Self::SetTimeSignature {
                time_signature: (*time_signature).into(),
            },
            Edit::SetKey { root_midi, scale } => Self::SetKey {
                root_midi: *root_midi,
                scale: scale.clone(),
            },
            Edit::SetHarmony { node } => Self::SetHarmony { node: *node },
            Edit::SetFeel { amount } => Self::SetFeel { amount: *amount },
            Edit::SetEndRule { end } => Self::SetEndRule { end: (*end).into() },
            Edit::SetBars { bars } => Self::SetBars { bars: *bars },
            Edit::RenameProject { title } => Self::RenameProject {
                title: title.clone(),
            },
            Edit::SetLiveTiming { timing } => Self::SetLiveTiming {
                timing: (*timing).into(),
            },
            Edit::SetMacroValue { index, value } => Self::SetMacroValue {
                index: *index,
                value: *value,
            },
            Edit::PutMacro { macro_control } => Self::PutMacro {
                macro_control: macro_control.into(),
            },
            Edit::RemoveMacro { index } => Self::RemoveMacro { index: *index },
        }
    }
}

impl TryFrom<EditDto> for Edit {
    type Error = anyhow::Error;

    fn try_from(dto: EditDto) -> Result<Self> {
        Ok(match dto {
            EditDto::InsertStage { node } => Self::InsertStage {
                node: Node::try_from(node)?,
            },
            EditDto::PutNode { node } => Self::PutNode {
                node: Node::try_from(node)?,
            },
            EditDto::RemoveNode { id } => Self::RemoveNode { id },
            EditDto::RenameNode { id, name } => Self::RenameNode { id, name },
            EditDto::SetNote { node, step, events } => Self::SetNote {
                node,
                step,
                events: events
                    .into_iter()
                    .map(NoteEvent::try_from)
                    .collect::<Result<Vec<_>>>()?,
            },
            EditDto::SetRhythm { node, step, active } => Self::SetRhythm { node, step, active },
            EditDto::SetValue { node, step, value } => Self::SetValue { node, step, value },
            EditDto::ResizeNode { node, length } => Self::ResizeNode { node, length },
            EditDto::ForkNode { source, id, name } => Self::ForkNode { source, id, name },
            EditDto::FreezeNode {
                source,
                id,
                name,
                start,
                length,
            } => Self::FreezeNode {
                source,
                id,
                name,
                start,
                length,
            },
            EditDto::SetVariationStep { node, step, events } => Self::SetVariationStep {
                node,
                step,
                events: events
                    .map(|list| {
                        list.into_iter()
                            .map(NoteEvent::try_from)
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?,
            },
            EditDto::SetNodeBypass { node, bypassed } => Self::SetNodeBypass { node, bypassed },
            EditDto::CreateRack { rack } => Self::CreateRack {
                rack: rack.try_into()?,
            },
            EditDto::UpdateRackMeta {
                id,
                name,
                output,
                sends,
            } => Self::UpdateRackMeta {
                id,
                name,
                output: output.map(Into::into),
                sends: sends
                    .map(|list| {
                        list.into_iter()
                            .map(TryInto::try_into)
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?,
            },
            EditDto::UpdateRackVoice { id, voice } => Self::UpdateRackVoice {
                id,
                voice: voice.try_into()?,
            },
            EditDto::ReplaceRackVoice { id, voice } => Self::ReplaceRackVoice {
                id,
                voice: voice.try_into()?,
            },
            EditDto::AddRackZone { rack, zone, index } => Self::AddRackZone {
                rack,
                zone: zone.try_into()?,
                index,
            },
            EditDto::RemoveRackZone { rack, zone } => Self::RemoveRackZone { rack, zone },
            EditDto::ReorderRackZone {
                rack,
                zone,
                target_index,
            } => Self::ReorderRackZone {
                rack,
                zone,
                target_index,
            },
            EditDto::AddRackModule { rack, zone, module } => Self::AddRackModule {
                rack,
                zone,
                module: module.into(),
            },
            EditDto::RemoveRackModule { rack, zone, module } => {
                Self::RemoveRackModule { rack, zone, module }
            }
            EditDto::RenameRackModule {
                rack,
                zone,
                module,
                name,
            } => Self::RenameRackModule {
                rack,
                zone,
                module,
                name,
            },
            EditDto::SetRackModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => Self::SetRackModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            },
            EditDto::SetRackZoneMuted { rack, zone, muted } => {
                Self::SetRackZoneMuted { rack, zone, muted }
            }
            EditDto::SetRackZoneSolo { rack, zone, solo } => {
                Self::SetRackZoneSolo { rack, zone, solo }
            }
            EditDto::ConnectCable { rack, zone, cable } => Self::ConnectCable {
                rack,
                zone,
                cable: cable.into(),
            },
            EditDto::DisconnectCable { rack, zone, cable } => {
                Self::DisconnectCable { rack, zone, cable }
            }
            EditDto::PinPanelControl { rack, pin, index } => Self::PinPanelControl {
                rack,
                pin: pin.into(),
                index,
            },
            EditDto::UnpinPanelControl { rack, index } => Self::UnpinPanelControl { rack, index },
            EditDto::RemoveRack { id } => Self::RemoveRack { id },
            EditDto::PutLane { lane } => Self::PutLane {
                lane: Lane::try_from(lane)?,
            },
            EditDto::RemoveLane { id } => Self::RemoveLane { id },
            EditDto::ReorderLane { lane, target_index } => Self::ReorderLane { lane, target_index },
            EditDto::AddLaunchable { lane, entry } => Self::AddLaunchable {
                lane,
                entry: entry.into(),
            },
            EditDto::DropLaunchable { lane, node } => Self::DropLaunchable { lane, node },
            EditDto::PutPlacement { lane, placement } => Self::PutPlacement {
                lane,
                placement: Placement::try_from(placement)?,
            },
            EditDto::RemovePlacement { id } => Self::RemovePlacement { id },
            EditDto::SetException {
                placement,
                step,
                events,
            } => Self::SetException {
                placement,
                step,
                events: events
                    .map(|list| {
                        list.into_iter()
                            .map(NoteEvent::try_from)
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?,
            },
            EditDto::PutSection { section } => Self::PutSection {
                section: Section::try_from(section)?,
            },
            EditDto::RemoveSection { id } => Self::RemoveSection { id },
            EditDto::PutInstance { instance } => Self::PutInstance {
                instance: SectionInstance::try_from(instance)?,
            },
            EditDto::RemoveInstance { id } => Self::RemoveInstance { id },
            EditDto::SetSectionValue {
                section,
                address,
                value,
            } => Self::SetSectionValue {
                section,
                address: address.into(),
                value,
            },
            EditDto::SetInstanceValue {
                instance,
                address,
                value,
            } => Self::SetInstanceValue {
                instance,
                address: address.into(),
                value,
            },
            EditDto::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => Self::SetSectionNodeOverride {
                section,
                target,
                replacement,
            },
            EditDto::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => Self::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            },
            EditDto::AddEffect {
                rack,
                device,
                index,
            } => Self::AddEffect {
                rack: rack.into(),
                device: device.into(),
                index,
            },
            EditDto::RemoveEffect { device } => Self::RemoveEffect { device },
            EditDto::MoveEffect {
                device,
                target_rack,
                target_slot,
            } => Self::MoveEffect {
                device,
                target_rack: target_rack.into(),
                target_slot,
            },
            EditDto::UpdateEffect {
                device,
                name,
                bypassed,
                kind,
            } => Self::UpdateEffect {
                device,
                name,
                bypassed,
                kind: kind.map(Into::into),
            },
            EditDto::AddRackModulator { rack, modulator } => Self::AddRackModulator {
                rack: rack.into(),
                modulator: modulator.into(),
            },
            EditDto::RemoveRackModulator { rack, modulator } => Self::RemoveRackModulator {
                rack: rack.into(),
                modulator,
            },
            EditDto::UpdateRackModulator {
                rack,
                modulator,
                name,
                bypassed,
                trigger_lane,
            } => Self::UpdateRackModulator {
                rack: rack.into(),
                modulator,
                name,
                bypassed,
                trigger_lane,
            },
            EditDto::AddRackModLink { rack, link } => Self::AddRackModLink {
                rack: rack.into(),
                link: link.try_into()?,
            },
            EditDto::RemoveRackModLink { rack, link } => Self::RemoveRackModLink {
                rack: rack.into(),
                link,
            },
            EditDto::SetParam { address, value } => Self::SetParam {
                address: address.into(),
                value,
            },
            EditDto::PutModulation { modulation } => Self::PutModulation {
                modulation: modulation.into(),
            },
            EditDto::RemoveModulation { id } => Self::RemoveModulation { id },
            EditDto::PutDuck { duck } => Self::PutDuck {
                duck: duck.try_into()?,
            },
            EditDto::RemoveDuck { id } => Self::RemoveDuck { id },
            EditDto::SetTempo { bpm } => Self::SetTempo { bpm },
            EditDto::SetTimeSignature { time_signature } => Self::SetTimeSignature {
                time_signature: TimeSignature::try_from(time_signature)?,
            },
            EditDto::SetKey { root_midi, scale } => Self::SetKey { root_midi, scale },
            EditDto::SetHarmony { node } => Self::SetHarmony { node },
            EditDto::SetFeel { amount } => Self::SetFeel { amount },
            EditDto::SetEndRule { end } => Self::SetEndRule {
                end: end.into_inner(),
            },
            EditDto::SetBars { bars } => Self::SetBars { bars },
            EditDto::RenameProject { title } => Self::RenameProject { title },
            EditDto::SetLiveTiming { timing } => Self::SetLiveTiming {
                timing: timing.into(),
            },
            EditDto::SetMacroValue { index, value } => Self::SetMacroValue { index, value },
            EditDto::PutMacro { macro_control } => Self::PutMacro {
                macro_control: macro_control.into(),
            },
            EditDto::RemoveMacro { index } => Self::RemoveMacro { index },
        })
    }
}
