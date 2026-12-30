//! Strict on-disk `serde` Data Transfer Objects (DTOs) shared by all persistence codecs.
//!
//! DTOs enforce exact schema validation (`deny_unknown_fields`, closed choice slugs,
//! and domain-constructor invariants) at the crate boundary so `cadence-core` stays
//! pure in-memory Rust.

pub mod config;
pub mod inspect;
pub mod project;
pub mod rack;
pub mod take;

use anyhow::{bail, Result};
use cadence_core::macros::{MacroBinding, MacroControl};
use cadence_core::material::{Boundary, EditTiming, Id, LiveTiming};
use cadence_core::mixer::{EffectParam, OutParam, RackRef};
use cadence_core::music::{
    ChordTone, EndRule, NoteEvent, Pitch, StepChange, StepCondition, TimeSignature, DEFAULT_GATE,
    DEFAULT_VELOCITY,
};
use cadence_core::params::{
    ChoiceEnum, ConductorSlotParam, InstrumentParam, ModuleParam, NodeParam, ParamRef, RackParam,
    VoiceSlotParam, ZoneParam,
};
use cadence_core::timeline::Segment;
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

/// Deserialize an optional nullable field so omitted -> `None`, explicit `null` -> `Some(None)`,
/// and a present value -> `Some(Some(value))`.
pub fn deserialize_double_option<'de, T, D>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

// ─── Generic Zero-Duplication Choice & Parameter Slug DTOs ──────────────────

/// Transparent `serde` wrapper for any `cadence_core::params::ChoiceEnum`.
///
/// Serializes via [`ChoiceEnum::slug`] and deserializes strictly against exact
/// canonical slugs in [`ChoiceEnum::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ChoiceDto<T: ChoiceEnum>(pub T);

impl<T: ChoiceEnum + Default> Default for ChoiceDto<T> {
    fn default() -> Self {
        Self(T::default())
    }
}

impl<T: ChoiceEnum> From<T> for ChoiceDto<T> {
    #[inline]
    fn from(value: T) -> Self {
        Self(value)
    }
}

impl<T: ChoiceEnum> ChoiceDto<T> {
    #[inline]
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T: ChoiceEnum> Serialize for ChoiceDto<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.slug())
    }
}

impl<'de, T: ChoiceEnum> Deserialize<'de> for ChoiceDto<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        T::ALL
            .iter()
            .copied()
            .find(|v| v.slug() == raw)
            .map(Self)
            .ok_or_else(|| de::Error::custom(format!("unknown choice variant `{raw}`")))
    }
}

macro_rules! define_param_slug_dto {
    ($dto:ident, $domain:ty, $slug_fn:expr) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(transparent)]
        pub struct $dto(pub $domain);

        impl From<$domain> for $dto {
            #[inline]
            fn from(value: $domain) -> Self {
                Self(value)
            }
        }

        impl From<$dto> for $domain {
            #[inline]
            fn from(dto: $dto) -> Self {
                dto.0
            }
        }

        impl Serialize for $dto {
            fn serialize<S: Serializer>(
                &self,
                serializer: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(($slug_fn)(self.0))
            }
        }

        impl<'de> Deserialize<'de> for $dto {
            fn deserialize<D: Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                let raw = String::deserialize(deserializer)?;
                <$domain>::ALL
                    .iter()
                    .copied()
                    .find(|&v| ($slug_fn)(v) == raw)
                    .map(Self)
                    .ok_or_else(|| de::Error::custom(format!("unknown parameter `{raw}`")))
            }
        }
    };
}

define_param_slug_dto!(RackParamDto, RackParam, RackParam::name);
define_param_slug_dto!(ZoneParamDto, ZoneParam, ZoneParam::name);
define_param_slug_dto!(ModuleParamDto, ModuleParam, ModuleParam::name);
define_param_slug_dto!(EffectParamDto, EffectParam, EffectParam::name);

// ─── Shared Musical Primitives ──────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeSignatureDto {
    pub numerator: u8,
    pub denominator: u8,
}

impl From<TimeSignature> for TimeSignatureDto {
    fn from(ts: TimeSignature) -> Self {
        Self {
            numerator: ts.numerator(),
            denominator: ts.denominator(),
        }
    }
}

impl TryFrom<TimeSignatureDto> for TimeSignature {
    type Error = anyhow::Error;

    fn try_from(raw: TimeSignatureDto) -> Result<Self> {
        TimeSignature::new(raw.numerator, raw.denominator)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepConditionDto {
    pub turn: u8,
    pub every: u8,
}

impl Default for StepConditionDto {
    fn default() -> Self {
        Self { turn: 1, every: 1 }
    }
}

impl StepConditionDto {
    pub fn is_always(&self) -> bool {
        self.turn == 1 && self.every == 1
    }
}

impl From<StepCondition> for StepConditionDto {
    fn from(c: StepCondition) -> Self {
        Self {
            turn: c.turn,
            every: c.every,
        }
    }
}

impl From<StepConditionDto> for StepCondition {
    fn from(dto: StepConditionDto) -> Self {
        Self {
            turn: dto.turn,
            every: dto.every,
        }
    }
}

fn pitch_to_fields(pitch: Pitch) -> (Option<i16>, Option<i8>, Option<u8>) {
    match pitch {
        Pitch::Degree { degree, accidental } => {
            (Some(degree), (accidental != 0).then_some(accidental), None)
        }
        Pitch::Midi(midi) => (None, None, Some(midi)),
    }
}

fn fields_to_pitch(degree: Option<i16>, accidental: Option<i8>, midi: Option<u8>) -> Result<Pitch> {
    match (degree, accidental, midi) {
        (Some(degree), accidental, None) => Ok(Pitch::Degree {
            degree,
            accidental: accidental.unwrap_or(0),
        }),
        (None, None, Some(midi)) => Ok(Pitch::Midi(midi)),
        (None, _, None) => bail!("a note needs a `degree` or a `midi` note"),
        _ => bail!("a note has either a `degree` or a `midi` note, not both"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChordToneDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degree: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accidental: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<u8>,
    pub velocity: f32,
    pub gate: f32,
}

impl From<ChordTone> for ChordToneDto {
    fn from(tone: ChordTone) -> Self {
        let (degree, accidental, midi) = pitch_to_fields(tone.pitch);
        Self {
            degree,
            accidental,
            midi,
            velocity: tone.velocity.as_f32(),
            gate: tone.gate.as_f32(),
        }
    }
}

impl TryFrom<ChordToneDto> for ChordTone {
    type Error = anyhow::Error;

    fn try_from(dto: ChordToneDto) -> Result<Self> {
        Ok(Self {
            pitch: fields_to_pitch(dto.degree, dto.accidental, dto.midi)?,
            velocity: dto.velocity.try_into()?,
            gate: dto.gate.try_into()?,
        })
    }
}

fn offset_is_default(offset: &f32) -> bool {
    *offset == 0.0
}

fn default_velocity() -> f32 {
    DEFAULT_VELOCITY
}

fn default_gate() -> f32 {
    DEFAULT_GATE
}

fn default_probability() -> f32 {
    1.0
}

fn probability_is_default(probability: &f32) -> bool {
    *probability == 1.0
}

fn default_retrigger() -> u8 {
    1
}

fn retrigger_is_default(retrigger: &u8) -> bool {
    *retrigger == 1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteEventDto {
    pub step: u32,
    #[serde(default, skip_serializing_if = "offset_is_default")]
    pub offset: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degree: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accidental: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<u8>,
    #[serde(default = "default_velocity")]
    pub velocity: f32,
    #[serde(default = "default_gate")]
    pub gate: f32,
    #[serde(default, skip_serializing_if = "StepConditionDto::is_always")]
    pub condition: StepConditionDto,
    #[serde(
        default = "default_probability",
        skip_serializing_if = "probability_is_default"
    )]
    pub probability: f32,
    #[serde(
        default = "default_retrigger",
        skip_serializing_if = "retrigger_is_default"
    )]
    pub retrigger: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chord: Vec<ChordToneDto>,
}

impl From<&NoteEvent> for NoteEventDto {
    fn from(event: &NoteEvent) -> Self {
        let (degree, accidental, midi) = pitch_to_fields(event.pitch);
        Self {
            step: event.step,
            offset: event.offset,
            degree,
            accidental,
            midi,
            velocity: event.velocity.as_f32(),
            gate: event.gate.as_f32(),
            condition: event.condition.into(),
            probability: event.probability,
            retrigger: event.retrigger,
            chord: event.chord.iter().copied().map(Into::into).collect(),
        }
    }
}

impl TryFrom<NoteEventDto> for NoteEvent {
    type Error = anyhow::Error;

    fn try_from(dto: NoteEventDto) -> Result<Self> {
        let chord = dto
            .chord
            .into_iter()
            .map(ChordTone::try_from)
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            step: dto.step,
            offset: dto.offset,
            pitch: fields_to_pitch(dto.degree, dto.accidental, dto.midi)?,
            velocity: dto.velocity.try_into()?,
            gate: dto.gate.try_into()?,
            condition: dto.condition.into(),
            probability: dto.probability,
            retrigger: dto.retrigger,
            chord,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepChangeDto {
    pub step: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<NoteEventDto>,
}

impl From<&StepChange> for StepChangeDto {
    fn from(change: &StepChange) -> Self {
        Self {
            step: change.step,
            events: change.events.iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<StepChangeDto> for StepChange {
    type Error = anyhow::Error;

    fn try_from(dto: StepChangeDto) -> Result<Self> {
        Ok(Self {
            step: dto.step,
            events: dto
                .events
                .into_iter()
                .map(NoteEvent::try_from)
                .collect::<Result<Vec<_>>>()?,
        })
    }
}

// ─── RackRef, InstrumentParam, ParamRef ─────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "id",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum RackRefDto {
    Rack(u64),
    Master,
}

impl RackRefDto {
    pub fn is_master(&self) -> bool {
        matches!(self, Self::Master)
    }
}

impl From<RackRef> for RackRefDto {
    fn from(r: RackRef) -> Self {
        match r {
            RackRef::Rack(id) => Self::Rack(id),
            RackRef::Master => Self::Master,
        }
    }
}

impl From<RackRefDto> for RackRef {
    fn from(dto: RackRefDto) -> Self {
        match dto {
            RackRefDto::Rack(id) => Self::Rack(id),
            RackRefDto::Master => Self::Master,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
pub enum InstrumentParamDto {
    Rack {
        param: RackParamDto,
    },
    Zone {
        zone: u16,
        param: ZoneParamDto,
    },
    Module {
        zone: u16,
        module: u16,
        param: ModuleParamDto,
    },
    Cable {
        zone: u16,
        cable: u16,
    },
}

impl From<InstrumentParam> for InstrumentParamDto {
    fn from(p: InstrumentParam) -> Self {
        match p {
            InstrumentParam::Rack { param } => Self::Rack {
                param: param.into(),
            },
            InstrumentParam::Zone { zone, param } => Self::Zone {
                zone,
                param: param.into(),
            },
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => Self::Module {
                zone,
                module,
                param: param.into(),
            },
            InstrumentParam::Cable { zone, cable } => Self::Cable { zone, cable },
        }
    }
}

impl From<InstrumentParamDto> for InstrumentParam {
    fn from(dto: InstrumentParamDto) -> Self {
        match dto {
            InstrumentParamDto::Rack { param } => Self::Rack {
                param: param.into(),
            },
            InstrumentParamDto::Zone { zone, param } => Self::Zone {
                zone,
                param: param.into(),
            },
            InstrumentParamDto::Module {
                zone,
                module,
                param,
            } => Self::Module {
                zone,
                module,
                param: param.into(),
            },
            InstrumentParamDto::Cable { zone, cable } => Self::Cable { zone, cable },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ParamRefDto {
    Rack {
        rack: u64,
        param: RackParamDto,
    },
    Zone {
        rack: u64,
        zone: u16,
        param: ZoneParamDto,
    },
    Module {
        rack: u64,
        zone: u16,
        module: u16,
        param: ModuleParamDto,
    },
    Cable {
        rack: u64,
        zone: u16,
        cable: u16,
    },
    Out {
        rack: RackRefDto,
        param: ChoiceDto<OutParam>,
    },
    Send {
        rack: RackRefDto,
        target: u64,
    },
    Effect {
        device: u64,
        param: EffectParamDto,
    },
    RackMod {
        rack: RackRefDto,
        modulator: u16,
        param: ModuleParamDto,
    },
    RackModLink {
        rack: RackRefDto,
        link: u16,
    },
    Macro {
        index: u8,
    },
    Node {
        node: u64,
        param: ChoiceDto<NodeParam>,
    },
    Lane {
        lane: u64,
        slot: ChoiceDto<VoiceSlotParam>,
    },
    Placement {
        placement: u64,
        slot: ChoiceDto<VoiceSlotParam>,
    },
    Song {
        slot: ChoiceDto<ConductorSlotParam>,
    },
    Section {
        section: u64,
        slot: ChoiceDto<ConductorSlotParam>,
    },
}

impl From<ParamRef> for ParamRefDto {
    fn from(r: ParamRef) -> Self {
        match r {
            ParamRef::Rack { rack, param } => Self::Rack {
                rack,
                param: param.into(),
            },
            ParamRef::Zone { rack, zone, param } => Self::Zone {
                rack,
                zone,
                param: param.into(),
            },
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } => Self::Module {
                rack,
                zone,
                module,
                param: param.into(),
            },
            ParamRef::Cable { rack, zone, cable } => Self::Cable { rack, zone, cable },
            ParamRef::Out { rack, param } => Self::Out {
                rack: rack.into(),
                param: param.into(),
            },
            ParamRef::Send { rack, target } => Self::Send {
                rack: rack.into(),
                target,
            },
            ParamRef::Effect { device, param } => Self::Effect {
                device,
                param: param.into(),
            },
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => Self::RackMod {
                rack: rack.into(),
                modulator,
                param: param.into(),
            },
            ParamRef::RackModLink { rack, link } => Self::RackModLink {
                rack: rack.into(),
                link,
            },
            ParamRef::Macro { index } => Self::Macro { index },
            ParamRef::Node { node, param } => Self::Node {
                node,
                param: param.into(),
            },
            ParamRef::Lane { lane, slot } => Self::Lane {
                lane,
                slot: slot.into(),
            },
            ParamRef::Placement { placement, slot } => Self::Placement {
                placement,
                slot: slot.into(),
            },
            ParamRef::Song { slot } => Self::Song { slot: slot.into() },
            ParamRef::Section { section, slot } => Self::Section {
                section,
                slot: slot.into(),
            },
        }
    }
}

impl From<ParamRefDto> for ParamRef {
    fn from(dto: ParamRefDto) -> Self {
        match dto {
            ParamRefDto::Rack { rack, param } => Self::Rack {
                rack,
                param: param.into(),
            },
            ParamRefDto::Zone { rack, zone, param } => Self::Zone {
                rack,
                zone,
                param: param.into(),
            },
            ParamRefDto::Module {
                rack,
                zone,
                module,
                param,
            } => Self::Module {
                rack,
                zone,
                module,
                param: param.into(),
            },
            ParamRefDto::Cable { rack, zone, cable } => Self::Cable { rack, zone, cable },
            ParamRefDto::Out { rack, param } => Self::Out {
                rack: rack.into(),
                param: param.into_inner(),
            },
            ParamRefDto::Send { rack, target } => Self::Send {
                rack: rack.into(),
                target,
            },
            ParamRefDto::Effect { device, param } => Self::Effect {
                device,
                param: param.into(),
            },
            ParamRefDto::RackMod {
                rack,
                modulator,
                param,
            } => Self::RackMod {
                rack: rack.into(),
                modulator,
                param: param.into(),
            },
            ParamRefDto::RackModLink { rack, link } => Self::RackModLink {
                rack: rack.into(),
                link,
            },
            ParamRefDto::Macro { index } => Self::Macro { index },
            ParamRefDto::Node { node, param } => Self::Node {
                node,
                param: param.into_inner(),
            },
            ParamRefDto::Lane { lane, slot } => Self::Lane {
                lane,
                slot: slot.into_inner(),
            },
            ParamRefDto::Placement { placement, slot } => Self::Placement {
                placement,
                slot: slot.into_inner(),
            },
            ParamRefDto::Song { slot } => Self::Song {
                slot: slot.into_inner(),
            },
            ParamRefDto::Section { section, slot } => Self::Section {
                section,
                slot: slot.into_inner(),
            },
        }
    }
}

// ─── Timeline, LiveTiming, and Macros ───────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentDto {
    pub from: u64,
    pub song: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<(u64, u64)>,
    pub end: ChoiceDto<EndRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<u64>,
}

impl From<Segment> for SegmentDto {
    fn from(seg: Segment) -> Self {
        Self {
            from: seg.from,
            song: seg.song,
            region: seg.region,
            end: seg.end.into(),
            leaves: seg.leaves,
        }
    }
}

impl From<SegmentDto> for Segment {
    fn from(dto: SegmentDto) -> Self {
        Self {
            from: dto.from,
            song: dto.song,
            region: dto.region,
            end: dto.end.into_inner(),
            leaves: dto.leaves,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case", deny_unknown_fields)]
pub enum BoundaryDto {
    Now,
    Beat,
    Bar,
    Bars { count: u32 },
    Cycle { node: Id },
}

impl From<Boundary> for BoundaryDto {
    fn from(b: Boundary) -> Self {
        match b {
            Boundary::Now => Self::Now,
            Boundary::Beat => Self::Beat,
            Boundary::Bar => Self::Bar,
            Boundary::Bars { count } => Self::Bars { count },
            Boundary::Cycle { node } => Self::Cycle { node },
        }
    }
}

impl From<BoundaryDto> for Boundary {
    fn from(dto: BoundaryDto) -> Self {
        match dto {
            BoundaryDto::Now => Self::Now,
            BoundaryDto::Beat => Self::Beat,
            BoundaryDto::Bar => Self::Bar,
            BoundaryDto::Bars { count } => Self::Bars { count },
            BoundaryDto::Cycle { node } => Self::Cycle { node },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditTimingDto {
    #[default]
    Now,
    Launch,
}

impl From<EditTiming> for EditTimingDto {
    fn from(t: EditTiming) -> Self {
        match t {
            EditTiming::Now => Self::Now,
            EditTiming::Launch => Self::Launch,
        }
    }
}

impl From<EditTimingDto> for EditTiming {
    fn from(dto: EditTimingDto) -> Self {
        match dto {
            EditTimingDto::Now => Self::Now,
            EditTimingDto::Launch => Self::Launch,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveTimingDto {
    pub launch: BoundaryDto,
    pub edits: EditTimingDto,
    pub late_tolerance_steps: u32,
}

impl Default for LiveTimingDto {
    fn default() -> Self {
        LiveTiming::default().into()
    }
}

impl LiveTimingDto {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl From<LiveTiming> for LiveTimingDto {
    fn from(t: LiveTiming) -> Self {
        Self {
            launch: t.launch.into(),
            edits: t.edits.into(),
            late_tolerance_steps: t.late_tolerance_steps,
        }
    }
}

impl From<LiveTimingDto> for LiveTiming {
    fn from(dto: LiveTimingDto) -> Self {
        Self {
            launch: dto.launch.into(),
            edits: dto.edits.into(),
            late_tolerance_steps: dto.late_tolerance_steps,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroBindingDto {
    pub target: ParamRefDto,
    pub min: f32,
    pub max: f32,
}

impl From<MacroBinding> for MacroBindingDto {
    fn from(b: MacroBinding) -> Self {
        Self {
            target: b.target.into(),
            min: b.min,
            max: b.max,
        }
    }
}

impl From<MacroBindingDto> for MacroBinding {
    fn from(dto: MacroBindingDto) -> Self {
        Self {
            target: dto.target.into(),
            min: dto.min,
            max: dto.max,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroControlDto {
    pub index: u8,
    pub name: String,
    pub value: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<MacroBindingDto>,
}

impl From<&MacroControl> for MacroControlDto {
    fn from(m: &MacroControl) -> Self {
        Self {
            index: m.index,
            name: m.name.clone(),
            value: m.value,
            bindings: m.bindings.iter().copied().map(Into::into).collect(),
        }
    }
}

impl From<MacroControlDto> for MacroControl {
    fn from(dto: MacroControlDto) -> Self {
        Self {
            index: dto.index,
            name: dto.name,
            value: dto.value,
            bindings: dto.bindings.into_iter().map(Into::into).collect(),
        }
    }
}
