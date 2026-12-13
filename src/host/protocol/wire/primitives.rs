//! Small app-layer wire DTO enums, key-sequence wire codecs, and the [`ActionField`] conversion trait.
use anyhow::{anyhow, Result};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    ArrangeView, AudioInputDeviceChoice, BounceScope, BounceTarget, ChainSite, Detail, EditScope,
    KeyEventKind, KeySequence, KeyStep, PlacedSound, SampleEditOp, StageChoice, Workspace,
};
use cadence_core::material::{Boundary, ContextMode, EditTiming, Id};
use cadence_core::rack::RackTemplate;
use cadence_formats::dto::inspect::EventKeyDto;
use cadence_formats::dto::project::{
    ConductorSlotsDto, ContextModeDto, EditDto, KeyDto, LaunchableDto, NodeBodyDto, TransformOpDto,
    VoiceSlotsDto,
};
use cadence_formats::dto::rack::{PanelPinDto, RackModTargetDto, RackPatchDto, SampleSliceDto};
use cadence_formats::dto::{
    BoundaryDto, ChoiceDto, EditTimingDto, NoteEventDto, ParamRefDto, RackRefDto, TimeSignatureDto,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// ─── Small App-Layer Wire Enums ─────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceDto {
    #[default]
    Arrange,
    Pattern,
    Mixer,
}

impl From<Workspace> for WorkspaceDto {
    fn from(w: Workspace) -> Self {
        match w {
            Workspace::Arrange => Self::Arrange,
            Workspace::Pattern => Self::Pattern,
            Workspace::Mixer => Self::Mixer,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrangeViewDto {
    #[default]
    Placements,
    Overview,
    Roll,
}

impl From<ArrangeView> for ArrangeViewDto {
    fn from(v: ArrangeView) -> Self {
        match v {
            ArrangeView::Placements => Self::Placements,
            ArrangeView::Overview => Self::Overview,
            ArrangeView::Roll => Self::Roll,
        }
    }
}

impl From<ArrangeViewDto> for ArrangeView {
    fn from(v: ArrangeViewDto) -> Self {
        match v {
            ArrangeViewDto::Placements => Self::Placements,
            ArrangeViewDto::Overview => Self::Overview,
            ArrangeViewDto::Roll => Self::Roll,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", content = "id", rename_all = "snake_case")]
pub enum EditScopeDto {
    #[default]
    Definition,
    Placement(Id),
}

impl From<EditScope> for EditScopeDto {
    fn from(s: EditScope) -> Self {
        match s {
            EditScope::Definition => Self::Definition,
            EditScope::Placement(id) => Self::Placement(id),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum DetailDto {
    #[default]
    None,
    Orbit(Option<Id>),
    Rack(RackRefDto),
    Effect(Id),
}

impl From<Detail> for DetailDto {
    fn from(d: Detail) -> Self {
        match d {
            Detail::None => Self::None,
            Detail::Orbit(inst) => Self::Orbit(inst),
            Detail::Rack(r) => Self::Rack(RackRefDto::from(r)),
            Detail::Effect(id) => Self::Effect(id),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageChoiceDto {
    Fire,
    Discard,
}

impl From<StageChoice> for StageChoiceDto {
    fn from(c: StageChoice) -> Self {
        match c {
            StageChoice::Fire => Self::Fire,
            StageChoice::Discard => Self::Discard,
        }
    }
}

impl From<StageChoiceDto> for StageChoice {
    fn from(c: StageChoiceDto) -> Self {
        match c {
            StageChoiceDto::Fire => Self::Fire,
            StageChoiceDto::Discard => Self::Discard,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SampleEditOpDto {
    Trim,
    Normalize {
        target_dbfs: f32,
    },
    Reverse,
    FadeIn {
        #[serde(default)]
        duration_ms: Option<f32>,
    },
    FadeOut {
        #[serde(default)]
        duration_ms: Option<f32>,
    },
}

impl From<SampleEditOp> for SampleEditOpDto {
    fn from(op: SampleEditOp) -> Self {
        match op {
            SampleEditOp::Trim => Self::Trim,
            SampleEditOp::Normalize { target_dbfs } => Self::Normalize { target_dbfs },
            SampleEditOp::Reverse => Self::Reverse,
            SampleEditOp::FadeIn { duration_ms } => Self::FadeIn { duration_ms },
            SampleEditOp::FadeOut { duration_ms } => Self::FadeOut { duration_ms },
        }
    }
}

impl From<SampleEditOpDto> for SampleEditOp {
    fn from(op: SampleEditOpDto) -> Self {
        match op {
            SampleEditOpDto::Trim => Self::Trim,
            SampleEditOpDto::Normalize { target_dbfs } => Self::Normalize { target_dbfs },
            SampleEditOpDto::Reverse => Self::Reverse,
            SampleEditOpDto::FadeIn { duration_ms } => Self::FadeIn { duration_ms },
            SampleEditOpDto::FadeOut { duration_ms } => Self::FadeOut { duration_ms },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SoundChoiceDto {
    Template(ChoiceDto<RackTemplate>),
    Preset(String),
    Sampler {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Folder {
        path: String,
        label: String,
    },
}

impl From<&SoundChoice> for SoundChoiceDto {
    fn from(c: &SoundChoice) -> Self {
        match c {
            SoundChoice::Template(t) => Self::Template(ChoiceDto(*t)),
            SoundChoice::Preset(p) => Self::Preset(p.clone()),
            SoundChoice::Sampler { path, label } => Self::Sampler {
                path: path.clone(),
                label: label.clone(),
            },
            SoundChoice::Folder { path, label } => Self::Folder {
                path: path.clone(),
                label: label.clone(),
            },
        }
    }
}

impl From<SoundChoiceDto> for SoundChoice {
    fn from(c: SoundChoiceDto) -> Self {
        match c {
            SoundChoiceDto::Template(t) => Self::Template(t.into_inner()),
            SoundChoiceDto::Preset(p) => Self::Preset(p),
            SoundChoiceDto::Sampler { path, label } => Self::Sampler { path, label },
            SoundChoiceDto::Folder { path, label } => Self::Folder { path, label },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacedSoundDto {
    Rack(Id),
    #[serde(untagged)]
    New(SoundChoiceDto),
}

impl From<&PlacedSound> for PlacedSoundDto {
    fn from(s: &PlacedSound) -> Self {
        match s {
            PlacedSound::Rack(id) => Self::Rack(*id),
            PlacedSound::New(choice) => Self::New(SoundChoiceDto::from(choice)),
        }
    }
}

impl From<PlacedSoundDto> for PlacedSound {
    fn from(s: PlacedSoundDto) -> Self {
        match s {
            PlacedSoundDto::Rack(id) => Self::Rack(id),
            PlacedSoundDto::New(choice) => Self::New(choice.into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainSiteDto {
    Placement(Id),
    Node(Id),
    Launch { lane: Id, slot: usize },
}

impl From<ChainSite> for ChainSiteDto {
    fn from(s: ChainSite) -> Self {
        match s {
            ChainSite::Placement(id) => Self::Placement(id),
            ChainSite::Node(id) => Self::Node(id),
            ChainSite::Launch { lane, slot } => Self::Launch { lane, slot },
        }
    }
}

impl From<ChainSiteDto> for ChainSite {
    fn from(s: ChainSiteDto) -> Self {
        match s {
            ChainSiteDto::Placement(id) => Self::Placement(id),
            ChainSiteDto::Node(id) => Self::Node(id),
            ChainSiteDto::Launch { lane, slot } => Self::Launch { lane, slot },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BounceScopeDto {
    Lane { id: Id },
    Node { id: Id },
    Range { start_bar: usize, end_bar: usize },
}

impl From<BounceScope> for BounceScopeDto {
    fn from(s: BounceScope) -> Self {
        match s {
            BounceScope::Lane(id) => Self::Lane { id },
            BounceScope::Node(id) => Self::Node { id },
            BounceScope::Range { start_bar, end_bar } => Self::Range { start_bar, end_bar },
        }
    }
}

impl From<BounceScopeDto> for BounceScope {
    fn from(s: BounceScopeDto) -> Self {
        match s {
            BounceScopeDto::Lane { id } => Self::Lane(id),
            BounceScopeDto::Node { id } => Self::Node(id),
            BounceScopeDto::Range { start_bar, end_bar } => Self::Range { start_bar, end_bar },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BounceTargetDto {
    #[default]
    NewSampler,
    ReplaceZone {
        rack: Id,
        zone_id: u16,
        #[serde(default)]
        zone_name: Option<String>,
    },
    NewZone {
        rack: Id,
        midi: u8,
        #[serde(default)]
        zone_name: Option<String>,
    },
}

impl From<&BounceTarget> for BounceTargetDto {
    fn from(t: &BounceTarget) -> Self {
        match t {
            BounceTarget::NewSampler => Self::NewSampler,
            BounceTarget::ReplaceZone {
                rack,
                zone_id,
                zone_name,
            } => Self::ReplaceZone {
                rack: *rack,
                zone_id: *zone_id,
                zone_name: zone_name.clone(),
            },
            BounceTarget::NewZone {
                rack,
                midi,
                zone_name,
            } => Self::NewZone {
                rack: *rack,
                midi: *midi,
                zone_name: zone_name.clone(),
            },
        }
    }
}

impl From<BounceTargetDto> for BounceTarget {
    fn from(t: BounceTargetDto) -> Self {
        match t {
            BounceTargetDto::NewSampler => Self::NewSampler,
            BounceTargetDto::ReplaceZone {
                rack,
                zone_id,
                zone_name,
            } => Self::ReplaceZone {
                rack,
                zone_id,
                zone_name,
            },
            BounceTargetDto::NewZone {
                rack,
                midi,
                zone_name,
            } => Self::NewZone {
                rack,
                midi,
                zone_name,
            },
        }
    }
}

// ─── Wire KeySequence DTO ───────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyEventKindDto {
    #[default]
    Press,
    Repeat,
    Release,
}

impl From<KeyEventKind> for KeyEventKindDto {
    fn from(k: KeyEventKind) -> Self {
        match k {
            KeyEventKind::Press => Self::Press,
            KeyEventKind::Repeat => Self::Repeat,
            KeyEventKind::Release => Self::Release,
        }
    }
}

impl From<KeyEventKindDto> for KeyEventKind {
    fn from(k: KeyEventKindDto) -> Self {
        match k {
            KeyEventKindDto::Press => Self::Press,
            KeyEventKindDto::Repeat => Self::Repeat,
            KeyEventKindDto::Release => Self::Release,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum KeyStepDto {
    Stroke(String),
    Text {
        text: String,
    },
    Event {
        key: String,
        #[serde(default)]
        kind: KeyEventKindDto,
    },
}

impl From<KeyStep> for KeyStepDto {
    fn from(step: KeyStep) -> Self {
        match step {
            KeyStep::Stroke(s) => Self::Stroke(s),
            KeyStep::Text { text } => Self::Text { text },
            KeyStep::Event { key, kind } => Self::Event {
                key,
                kind: KeyEventKindDto::from(kind),
            },
        }
    }
}

impl From<KeyStepDto> for KeyStep {
    fn from(step: KeyStepDto) -> Self {
        match step {
            KeyStepDto::Stroke(s) => Self::Stroke(s),
            KeyStepDto::Text { text } => Self::Text { text },
            KeyStepDto::Event { key, kind } => Self::Event {
                key,
                kind: KeyEventKind::from(kind),
            },
        }
    }
}

/// Wire JSON representation of [`KeySequence`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<KeyStepDto>", into = "Vec<KeyStepDto>")]
pub struct KeySequenceDto(pub KeySequence);

impl TryFrom<Vec<KeyStepDto>> for KeySequenceDto {
    type Error = String;

    fn try_from(steps: Vec<KeyStepDto>) -> std::result::Result<Self, Self::Error> {
        let domain_steps: Vec<KeyStep> = steps.into_iter().map(KeyStep::from).collect();
        KeySequence::try_from(domain_steps).map(Self)
    }
}

impl From<KeySequenceDto> for Vec<KeyStepDto> {
    fn from(dto: KeySequenceDto) -> Self {
        Vec::<KeyStep>::from(dto.0)
            .into_iter()
            .map(KeyStepDto::from)
            .collect()
    }
}

// ─── Wire Action DTO ────────────────────────────────────────────────────────

/// Conversion is a property of a field type. The target field on the typed
/// action disambiguates identical wire types such as a name and an effect slug.
pub(super) trait ActionField<T>: Sized {
    fn encode(value: &T) -> Self;
    fn decode(self) -> Result<T>;
}

impl<T, W: ActionField<T>> ActionField<Option<T>> for Option<W> {
    fn encode(value: &Option<T>) -> Self {
        value.as_ref().map(W::encode)
    }

    fn decode(self) -> Result<Option<T>> {
        self.map(W::decode).transpose()
    }
}

impl<T, W: ActionField<T>> ActionField<Vec<T>> for Vec<W> {
    fn encode(value: &Vec<T>) -> Self {
        value.iter().map(W::encode).collect()
    }

    fn decode(self) -> Result<Vec<T>> {
        self.into_iter().map(W::decode).collect()
    }
}

impl<T: cadence_core::params::ChoiceEnum> ActionField<T> for ChoiceDto<T> {
    fn encode(value: &T) -> Self {
        Self(*value)
    }

    fn decode(self) -> Result<T> {
        Ok(self.into_inner())
    }
}

impl ActionField<cadence_core::mixer::EffectKindTag> for String {
    fn encode(value: &cadence_core::mixer::EffectKindTag) -> Self {
        value.slug().to_owned()
    }

    fn decode(self) -> Result<cadence_core::mixer::EffectKindTag> {
        cadence_core::mixer::EffectKindTag::parse(&self).ok_or_else(|| {
            anyhow!(
                "Effects: {}",
                cadence_core::mixer::EffectDevice::kind_names_hint()
            )
        })
    }
}

// Reuse each DTO's domain conversion, including fallible constructors.
fn decode_field<T, W: TryInto<T>>(wire: W) -> Result<T>
where
    W::Error: Into<anyhow::Error>,
{
    wire.try_into().map_err(Into::into)
}

macro_rules! action_fields {
    (values: $($value:ty),+; owned: $($wire:ty => $domain:ty),+; borrowed: $($dto:ty => $model:ty),+ $(;)?) => {
        $(impl ActionField<$value> for $value {
            fn encode(value: &$value) -> Self { value.clone() }
            fn decode(self) -> Result<$value> { Ok(self) }
        })+
        $(impl ActionField<$domain> for $wire {
            fn encode(value: &$domain) -> Self { Self::from(value.clone()) }
            fn decode(self) -> Result<$domain> { decode_field(self) }
        })+
        $(impl ActionField<$model> for $dto {
            fn encode(value: &$model) -> Self { Self::from(value) }
            fn decode(self) -> Result<$model> { decode_field(self) }
        })+
    };
}

action_fields! {
    values: bool, u8, u16, u32, u64, usize, i8, i32, i64, isize, f32, f64, String, PathBuf;
    owned:
        ArrangeViewDto => ArrangeView,
        EventKeyDto => cadence_core::arrangement_view::EventKey,
        ChainSiteDto => ChainSite,
        ContextModeDto => ContextMode,
        LaunchableDto => cadence_core::material::Launchable,
        ParamRefDto => cadence_core::params::ParamRef,
        RackModTargetDto => cadence_core::mixer::RackModTarget,
        RackRefDto => cadence_core::mixer::RackRef,
        SampleEditOpDto => SampleEditOp,
        StageChoiceDto => StageChoice,
        TimeSignatureDto => cadence_core::music::TimeSignature,
        VoiceSlotsDto => cadence_core::material::VoiceSlots,
        BoundaryDto => Boundary,
        EditTimingDto => EditTiming,
        BounceScopeDto => BounceScope;
    borrowed:
        ConductorSlotsDto => cadence_core::material::ConductorSlots,
        EditDto => cadence_core::material::Edit,
        NodeBodyDto => cadence_core::material::NodeBody,
        PanelPinDto => cadence_core::rack::PanelPin,
        PlacedSoundDto => PlacedSound,
        RackPatchDto => cadence_core::rack::RackPatch,
        TransformOpDto => cadence_core::material::TransformOp,
        BounceTargetDto => BounceTarget,
        KeyDto => cadence_core::material::Key,
        SoundChoiceDto => SoundChoice,
        NoteEventDto => cadence_core::music::NoteEvent,
        SampleSliceDto => cadence_core::sampler::SampleSlice;
}

impl ActionField<AudioInputDeviceChoice> for Option<Option<String>> {
    fn encode(value: &AudioInputDeviceChoice) -> Self {
        match value {
            AudioInputDeviceChoice::Unchanged => None,
            AudioInputDeviceChoice::Disabled => Some(None),
            AudioInputDeviceChoice::Named(name) => Some(Some(name.clone())),
        }
    }

    fn decode(self) -> Result<AudioInputDeviceChoice> {
        Ok(match self {
            None => AudioInputDeviceChoice::Unchanged,
            Some(None) => AudioInputDeviceChoice::Disabled,
            Some(Some(name)) => AudioInputDeviceChoice::Named(name),
        })
    }
}
