//! Strict wire JSON DTOs for `--script`, `--stdio`, `--ctl`, `--key-script`, and `cadence mcp`.
//!
//! All serialization and deserialization of [`Action`], [`KeySequence`], and selection enums
//! lives strictly in the host protocol layer (reusing [`cadence_formats::dto`] for core domain
//! payloads) so `cadence-app` and `cadence-core` remain 100% free of `serde`.
use anyhow::{anyhow, Result};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    Action, ArrangeView, BounceScope, BounceTarget, ChainSite, Detail, EditScope, KeyEventKind,
    KeySequence, KeyStep, PlacedSound, RecordingMode, SampleEditOp, StageChoice, Workspace,
};
use cadence_core::material::{Boundary, ContextMode, EditTiming, Id, PhaseMode};
use cadence_core::midi_map::MidiPadMode;
use cadence_core::mixer::{RackModKindTag, RackRole};
use cadence_core::music::EndRule;
use cadence_core::params::ValueMode;
use cadence_core::rack::{InPort, ModuleKindTag, RackTemplate, SampleLoopMode};
use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
use cadence_formats::dto::inspect::EventKeyDto;
use cadence_formats::dto::project::{
    ConductorSlotsDto, ContextModeDto, EditDto, KeyDto, LaunchableDto, NodeBodyDto, TransformOpDto,
    VoiceSlotsDto,
};
use cadence_formats::dto::rack::{PanelPinDto, RackModTargetDto, RackPatchDto, SampleSliceDto};
use cadence_formats::dto::{
    BoundaryDto, ChoiceDto, EditTimingDto, NoteEventDto, ParamRefDto, RackRefDto, TimeSignatureDto,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::PathBuf;

use cadence_formats::dto::deserialize_double_option;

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
trait ActionField<T>: Sized {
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

/// Both matches exhaust the declared fields. Adding an action or changing a
/// payload in cadence-app requires a corresponding wire representation.
macro_rules! wire_actions {
    ($($op:ident $({ $($(#[$attr:meta])* $field:ident: $ty:ty),* $(,)? })?),+ $(,)?) => {
        #[derive(Clone, Debug, Serialize, Deserialize)]
        #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
        pub enum ActionDto {
            $($op $({ $($(#[$attr])* $field: $ty),* })?),+
        }

        impl From<&Action> for ActionDto {
            fn from(action: &Action) -> Self {
                match action {
                    $(Action::$op $({ $($field),* })? =>
                        Self::$op $({ $($field: ActionField::encode($field)),* })?),+
                }
            }
        }

        impl TryFrom<ActionDto> for Action {
            type Error = anyhow::Error;

            fn try_from(dto: ActionDto) -> Result<Self> {
                Ok(match dto {
                    $(ActionDto::$op $({ $($field),* })? =>
                        Self::$op $({ $($field: ActionField::decode($field)?),* })?),+
                })
            }
        }
    };
}

wire_actions! {
    GetState,
    SetArrangeView {
        view: ArrangeViewDto,
    },
    SelectArrangementEvent {
        event: EventKeyDto,
    },
    InspectArrangementEvent {
        #[serde(default)]
        event: Option<EventKeyDto>,
    },
    InspectAssets,
    ReloadSamples,
    ReloadPresets,
    LoadGrooveBank {
        path: PathBuf,
    },
    ReloadGrooveBank,
    SaveBundle {
        dir: PathBuf,
    },
    SavePreset {
        rack: Id,
        path: PathBuf,
    },
    Inspect {
        #[serde(default)]
        node: Option<Id>,
    },
    Edit {
        edit: EditDto,
    },
    Transaction {
        edits: Vec<EditDto>,
    },
    CreateNode {
        #[serde(default)]
        name: Option<String>,
        body: NodeBodyDto,
    },
    RenameNode {
        node: Id,
        #[serde(default)]
        name: Option<String>,
    },
    DeleteNode {
        node: Id,
    },
    ResizeNode {
        node: Id,
        length: usize,
    },
    SetNodeBypass {
        node: Id,
        bypassed: bool,
    },
    SetNote {
        node: Id,
        step: u32,
        #[serde(default)]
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
        #[serde(default)]
        value: Option<f32>,
    },
    SetValueMode {
        node: Id,
        mode: ChoiceDto<ValueMode>,
    },
    VaryNode {
        base: Id,
        #[serde(default)]
        name: Option<String>,
    },
    DetachNode {
        node: Id,
        #[serde(default)]
        name: Option<String>,
    },
    SetVariationStep {
        node: Id,
        step: u32,
        #[serde(default)]
        events: Option<Vec<NoteEventDto>>,
    },
    ForkNode {
        source: Id,
        #[serde(default)]
        name: Option<String>,
    },
    FreezeNode {
        source: Id,
        #[serde(default)]
        name: Option<String>,
        start: i64,
        length: usize,
    },
    ExtractRhythm {
        source: Id,
        #[serde(default)]
        name: Option<String>,
    },
    ExtractContour {
        source: Id,
        #[serde(default)]
        name: Option<String>,
    },
    Wrap {
        site: ChainSiteDto,
        transform: TransformOpDto,
        #[serde(default)]
        side: Vec<Id>,
        #[serde(default)]
        name: Option<String>,
    },
    Unwrap {
        site: ChainSiteDto,
        stage: Id,
    },
    ReorderChain {
        site: ChainSiteDto,
        stage: Id,
        direction: i32,
    },
    CreateRack {
        name: String,
        role: ChoiceDto<RackRole>,
        #[serde(default)]
        sound: Option<SoundChoiceDto>,
    },
    CreateLane {
        name: String,
        rack: Id,
    },
    UpdateLane {
        lane: Id,
        #[serde(default)]
        rack: Option<Id>,
        #[serde(default)]
        voice: Option<VoiceSlotsDto>,
    },
    PlacedLane {
        name: String,
        sound: PlacedSoundDto,
        length_steps: u32,
        #[serde(default)]
        events: Vec<NoteEventDto>,
        #[serde(default)]
        start_step: i32,
        #[serde(default)]
        duration_steps: Option<u32>,
        #[serde(default)]
        phase: ChoiceDto<PhaseMode>,
        #[serde(default)]
        voice: VoiceSlotsDto,
    },
    PlaceNode {
        lane: Id,
        node: Id,
        start_step: i32,
        length_steps: u32,
        #[serde(default)]
        phase: ChoiceDto<PhaseMode>,
        #[serde(default)]
        offset_steps: i32,
        #[serde(default)]
        context: ContextModeDto,
        #[serde(default)]
        voice: VoiceSlotsDto,
    },
    SetException {
        placement: Id,
        step: u32,
        #[serde(default)]
        events: Option<Vec<NoteEventDto>>,
    },
    SelectNode {
        node: Id,
    },
    SelectLane {
        lane: Id,
    },
    SelectPlacement {
        placement: Id,
    },
    SelectRack {
        rack: RackRefDto,
    },
    SelectEffect {
        device: Id,
    },
    SetParam {
        address: ParamRefDto,
        value: f32,
    },
    SetRackPatch {
        rack: Id,
        patch: RackPatchDto,
    },
    RackAddModule {
        rack: Id,
        zone: u16,
        kind: ChoiceDto<ModuleKindTag>,
        #[serde(default)]
        name: Option<String>,
    },
    RackRemoveModule {
        rack: Id,
        zone: u16,
        module: u16,
    },
    RackRenameModule {
        rack: Id,
        zone: u16,
        module: u16,
        name: String,
    },
    RackSetModuleBypass {
        rack: Id,
        zone: u16,
        module: u16,
        bypassed: bool,
    },
    RackSetZoneMuted {
        rack: Id,
        zone: u16,
        muted: bool,
    },
    RackSetZoneSolo {
        rack: Id,
        zone: u16,
        solo: bool,
    },
    RackConnectCable {
        rack: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: ChoiceDto<InPort>,
        amount: f32,
    },
    RackDisconnectCable {
        rack: Id,
        zone: u16,
        cable: u16,
    },
    RackPinControl {
        rack: Id,
        pin: PanelPinDto,
    },
    RackUnpinControl {
        rack: Id,
        index: usize,
    },
    RackAddModulator {
        rack: RackRefDto,
        kind: ChoiceDto<RackModKindTag>,
        #[serde(default)]
        name: Option<String>,
    },
    RackRemoveModulator {
        rack: RackRefDto,
        modulator: u16,
    },
    RackSetModulatorBypass {
        rack: RackRefDto,
        modulator: u16,
        bypassed: bool,
    },
    RackSetModulatorTriggerLane {
        rack: RackRefDto,
        modulator: u16,
        lane: Option<Id>,
    },
    RackAddModLink {
        rack: RackRefDto,
        from_mod: u16,
        target: RackModTargetDto,
        amount: f32,
    },
    RackRemoveModLink {
        rack: RackRefDto,
        link: u16,
    },
    LoadPreset {
        rack: Id,
        preset: String,
    },
    RenameRack {
        rack: Id,
        name: String,
    },
    RenameLane {
        lane: Id,
        name: String,
    },
    ReorderLane {
        lane: Id,
        target_index: usize,
    },
    DeleteRack {
        rack: Id,
    },
    DeleteLane {
        lane: Id,
    },
    DeletePlacement {
        placement: Id,
    },
    DeleteSection {
        section: Id,
    },
    DeleteModulation {
        modulation: Id,
    },
    DeleteDuck {
        duck: Id,
    },
    UpdateDuck {
        duck: Id,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        source_lane: Option<Id>,
        #[serde(default)]
        target: Option<RackRefDto>,
        #[serde(default)]
        depth: Option<f32>,
        #[serde(default)]
        recovery_ms: Option<f32>,
    },
    AddEffect {
        rack: RackRefDto,
        kind: String,
    },
    DeleteEffect {
        device: Id,
    },
    MoveEffect {
        device: Id,
        rack: RackRefDto,
        position: usize,
    },
    SetEffectBypass {
        device: Id,
        bypassed: bool,
    },
    RenameEffect {
        device: Id,
        name: String,
    },
    SetLaneMuted {
        lane: Id,
        muted: bool,
    },
    SetLaneSolo {
        lane: Id,
        solo: bool,
    },
    SetRackMuted {
        rack: RackRefDto,
        muted: bool,
    },
    SetRackSolo {
        rack: RackRefDto,
        solo: bool,
    },
    SetRackOutput {
        rack: Id,
        output: RackRefDto,
    },
    SetRackSend {
        rack: Id,
        target: Id,
        amount: Option<f32>,
    },
    CreateSection {
        name: String,
        start_step: u32,
        length_steps: u32,
    },
    PlaceSection {
        section: Id,
        start_step: u32,
    },
    UnplaceSection {
        instance: Id,
    },
    MoveSectionInstance {
        instance: Id,
        start_step: u32,
    },
    RenameSection {
        section: Id,
        name: String,
    },
    ResizeSection {
        section: Id,
        length_steps: u32,
    },
    SetSectionKey {
        section: Id,
        #[serde(default)]
        key: Option<KeyDto>,
    },
    SetSectionHarmony {
        section: Id,
        #[serde(default)]
        harmony: Option<Id>,
    },
    SetSectionTempo {
        section: Id,
        #[serde(default)]
        bpm: Option<f64>,
    },
    SetSectionTimeSignature {
        section: Id,
        #[serde(default)]
        time_signature: Option<TimeSignatureDto>,
    },
    SetSectionFeel {
        section: Id,
        #[serde(default)]
        amount: Option<f32>,
    },
    SetSectionValue {
        section: Id,
        address: ParamRefDto,
        #[serde(default)]
        value: Option<f32>,
    },
    SetInstanceConductor {
        instance: Id,
        conductor: ConductorSlotsDto,
    },
    SetInstanceValue {
        instance: Id,
        address: ParamRefDto,
        #[serde(default)]
        value: Option<f32>,
    },
    SetSectionNodeOverride {
        section: Id,
        target: Id,
        #[serde(default)]
        replacement: Option<Id>,
    },
    SetInstanceNodeOverride {
        instance: Id,
        target: Id,
        #[serde(default)]
        replacement: Option<Id>,
    },
    CaptureSection {
        section: Id,
        #[serde(default)]
        at_step: Option<u32>,
    },
    DetachSection {
        section: Id,
        #[serde(default)]
        at_step: Option<u32>,
    },
    OwnSectionBlock {
        #[serde(default)]
        placement: Option<Id>,
    },
    RevertSectionBlock {
        placement: Id,
    },
    OpenLocalScope {
        #[serde(default)]
        placement: Option<Id>,
    },
    SilenceLane {
        lane: Id,
        start_step: u32,
        length_steps: u32,
        #[serde(default)]
        section: Option<Id>,
        #[serde(default)]
        instance: Option<Id>,
    },
    UpdatePlacement {
        placement: Id,
        #[serde(default)]
        node: Option<Id>,
        #[serde(default)]
        start_step: Option<i32>,
        #[serde(default)]
        length_steps: Option<u32>,
        #[serde(default)]
        phase: Option<ChoiceDto<PhaseMode>>,
        #[serde(default)]
        offset_steps: Option<i32>,
        #[serde(default)]
        context: Option<ContextModeDto>,
        #[serde(default)]
        voice: Option<VoiceSlotsDto>,
    },
    SetTempo {
        bpm: f64,
    },
    SetTimeSignature {
        time_signature: TimeSignatureDto,
    },
    SetBars {
        bars: u32,
    },
    SetKey {
        root_midi: u8,
        scale: Vec<i8>,
    },
    SetTitle {
        title: String,
    },
    SetTiming {
        #[serde(default)]
        launch: Option<BoundaryDto>,
        #[serde(default)]
        edits: Option<EditTimingDto>,
        #[serde(default)]
        late_tolerance_steps: Option<u32>,
    },
    SetFilterEnvSource {
        device: Id,
        #[serde(default)]
        node: Option<Id>,
    },
    SetSongHarmony {
        #[serde(default)]
        node: Option<Id>,
    },
    SetSongFeel {
        #[serde(default)]
        amount: Option<f32>,
    },
    SetEndRule {
        rule: ChoiceDto<EndRule>,
    },
    ToggleLoop,
    DisableLoop,
    ClearLoop,
    SetLoopRegion {
        start_step: u32,
        length_steps: u32,
    },
    LoopSection {
        section: Id,
    },
    AddModulation {
        name: String,
        target: ParamRefDto,
        node: Id,
    },
    AddDuck {
        name: String,
        source_lane: Id,
        target: RackRefDto,
        depth: f32,
        recovery_ms: f32,
    },
    ClearMeters {
        #[serde(default)]
        rack: Option<RackRefDto>,
    },
    Audition {
        node: Id,
        #[serde(default)]
        length: Option<usize>,
    },
    StopAudition,
    Play {
        playing: bool,
    },
    Stop,
    AudioPanic,
    RestartAudio,
    RescanAudio,
    RestartLoop,
    CueSelection {
        #[serde(default)]
        play: bool,
    },
    CueSong {
        step: usize,
        #[serde(default)]
        play: bool,
    },
    SetMonitor {
        visible: bool,
    },
    SetFollow {
        enabled: bool,
    },
    ToggleFollow,
    SetDeck {
        visible: bool,
    },
    PinDeck {
        pinned: bool,
    },
    CueBar {
        bar: usize,
    },
    Undo,
    Redo,
    Save {
        path: PathBuf,
    },
    Load {
        path: PathBuf,
    },
    ImportExternal {
        path: PathBuf,
    },
    New {
        #[serde(default)]
        title: Option<String>,
    },
    Export {
        path: PathBuf,
        #[serde(default)]
        bars: Option<u32>,
    },
    AddLaunchable {
        lane: Id,
        entry: LaunchableDto,
    },
    DropLaunchable {
        lane: Id,
        node: Id,
    },
    Launch {
        lane: Id,
        entry: LaunchableDto,
        #[serde(default)]
        at: Option<BoundaryDto>,
    },
    Release {
        lane: Id,
        #[serde(default)]
        at: Option<BoundaryDto>,
    },
    ReleaseAll {
        #[serde(default)]
        at: Option<BoundaryDto>,
    },
    ToggleLane {
        lane: Id,
        #[serde(default)]
        at: Option<BoundaryDto>,
    },
    CancelPending {
        #[serde(default)]
        all: bool,
    },
    Advance {
        steps: u64,
    },
    SetTakeArmed {
        armed: bool,
    },
    ToggleTakeArmed,
    DiscardTake,
    SaveTake {
        #[serde(default)]
        path: Option<PathBuf>,
    },
    LoadTake {
        path: PathBuf,
    },
    KeepOverride {
        #[serde(default)]
        lane: Option<Id>,
    },
    JumpSection {
        section: Id,
        #[serde(default)]
        at: Option<BoundaryDto>,
    },
    KeepRange {
        start_bar: usize,
        end_bar: usize,
    },
    Stage,
    FinishStaging {
        choice: StageChoiceDto,
    },
    ZoneSelect {
        #[serde(default)]
        rack: Option<Id>,
        zone: String,
    },
    ZoneStep {
        #[serde(default)]
        rack: Option<Id>,
        delta: isize,
    },
    ZoneAdd {
        #[serde(default)]
        rack: Option<Id>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        midi: Option<u8>,
        #[serde(default)]
        sample_path: Option<String>,
    },
    ZoneDuplicate {
        #[serde(default)]
        rack: Option<Id>,
        #[serde(default)]
        name: Option<String>,
    },
    ZoneRemove {
        #[serde(default)]
        rack: Option<Id>,
    },
    ZoneSetSample {
        #[serde(default)]
        rack: Option<Id>,
        path: String,
    },
    ZoneLoadPreset {
        #[serde(default)]
        rack: Option<Id>,
        preset: String,
    },
    ZoneRename {
        #[serde(default)]
        rack: Option<Id>,
        name: String,
    },
    ZoneSetRange {
        #[serde(default)]
        rack: Option<Id>,
        low_midi: u8,
        high_midi: u8,
        #[serde(default)]
        root_midi: Option<u8>,
    },
    ZoneSetVelocity {
        #[serde(default)]
        rack: Option<Id>,
        low_vel: f32,
        high_vel: f32,
    },
    ZoneSetChoke {
        #[serde(default)]
        rack: Option<Id>,
        choke_group: Option<u8>,
    },
    ZoneImportFolder {
        #[serde(default)]
        rack: Option<Id>,
        folder: String,
    },
    SetSamplerRegion {
        rack: Id,
        zone: u16,
        module: u16,
        #[serde(default)]
        sample_start: Option<usize>,
        #[serde(default)]
        sample_end: Option<usize>,
        #[serde(default)]
        loop_mode: Option<ChoiceDto<SampleLoopMode>>,
        #[serde(default)]
        loop_start: Option<usize>,
        #[serde(default)]
        loop_end: Option<usize>,
        #[serde(default)]
        loop_xfade_ms: Option<f32>,
    },
    SetSamplerSlices {
        rack: Id,
        zone: u16,
        module: u16,
        slices: Vec<SampleSliceDto>,
    },
    SliceToRackKit {
        rack: Id,
        zone: u16,
        module: u16,
        #[serde(default)]
        replace_existing: bool,
        #[serde(default)]
        create_node: bool,
        #[serde(default)]
        choke_group: Option<u8>,
        #[serde(default)]
        kit_name: Option<String>,
    },
    WriteSampleRiffMetadata {
        rack: Id,
        zone: u16,
        module: u16,
    },
    ProcessSample {
        rack: Id,
        zone: u16,
        module: u16,
        edit: SampleEditOpDto,
    },
    Bounce {
        #[serde(default)]
        scope: Option<BounceScopeDto>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        create_lane: bool,
        #[serde(default)]
        target: Option<BounceTargetDto>,
    },
    ToggleAudioRecord,
    StartAudioRecord {
        #[serde(default)]
        mode: Option<ChoiceDto<RecordingMode>>,
        #[serde(default)]
        target: Option<BounceTargetDto>,
        #[serde(default)]
        place_in_arrange: Option<bool>,
        #[serde(default)]
        bars: Option<usize>,
        #[serde(default)]
        name: Option<String>,
    },
    StopAudioRecord,
    CancelAudioRecord,
    CycleInputMonitor,
    SetMidiProfile {
        profile: String,
    },
    SetMidiPadMode {
        mode: ChoiceDto<MidiPadMode>,
    },
    SetMidiPickup {
        enabled: bool,
    },
    ConfigureAudioInput {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_double_option"
        )]
        device: Option<Option<String>>,
        #[serde(default)]
        mode: Option<ChoiceDto<AudioInputMode>>,
        #[serde(default)]
        latency_ms: Option<f32>,
        #[serde(default)]
        monitor: Option<ChoiceDto<InputMonitorMode>>,
    },
    SetMacro {
        index: u8,
        value: f32,
    },
    LiveValue {
        target: ParamRefDto,
        #[serde(default)]
        value: Option<f32>,
    },
    ReleaseLiveValues,
    KeepLiveValue {
        target: ParamRefDto,
        #[serde(default)]
        flatten: bool,
    },
    KeepAllLiveValues {
        #[serde(default)]
        flatten: bool,
    },
    RenameMacro {
        index: u8,
        name: String,
    },
    BindMacro {
        index: u8,
        target: ParamRefDto,
        min: f32,
        max: f32,
    },
    UnbindMacro {
        index: u8,
        #[serde(default)]
        binding: Option<usize>,
    },
    ClearMacro {
        index: u8,
    },
}

/// Parse a wire JSON [`Action`] string through [`ActionDto`].
pub fn parse_action_json(json: &str) -> Result<Action> {
    let dto: ActionDto = serde_json::from_str(json)?;
    Action::try_from(dto)
}

/// Serialize an [`Action`] to wire JSON through [`ActionDto`].
pub fn serialize_action_json(action: &Action) -> Result<String> {
    Ok(serde_json::to_string(&ActionDto::from(action))?)
}

/// Parse a wire JSON [`KeySequence`] string through [`KeySequenceDto`].
pub fn parse_key_sequence_json(json: &str) -> Result<KeySequence> {
    let dto: KeySequenceDto = serde_json::from_str(json).map_err(|e| anyhow!("{e}"))?;
    Ok(dto.0)
}

/// `#[serde(with)]` adapter for `Action`.
pub mod action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        action: &Action,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        ActionDto::from(action).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Action, D::Error> {
        let dto = ActionDto::deserialize(deserializer)?;
        Action::try_from(dto).map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `Option<Action>`.
pub mod opt_action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        action: &Option<Action>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        action.as_ref().map(ActionDto::from).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<Action>, D::Error> {
        let opt = Option::<ActionDto>::deserialize(deserializer)?;
        opt.map(Action::try_from)
            .transpose()
            .map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `Vec<Action>`.
pub mod vec_action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        actions: &[Action],
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let dtos: Vec<ActionDto> = actions.iter().map(ActionDto::from).collect();
        dtos.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Vec<Action>, D::Error> {
        let dtos = Vec::<ActionDto>::deserialize(deserializer)?;
        dtos.into_iter()
            .map(Action::try_from)
            .collect::<Result<Vec<_>>>()
            .map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `KeySequence`.
pub mod key_sequence_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        seq: &KeySequence,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        KeySequenceDto(seq.clone()).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<KeySequence, D::Error> {
        KeySequenceDto::deserialize(deserializer).map(|d| d.0)
    }
}

/// `#[serde(with)]` adapter for `Option<KeySequence>`.
pub mod opt_key_sequence_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        seq: &Option<KeySequence>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        seq.as_ref()
            .map(|s| KeySequenceDto(s.clone()))
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<KeySequence>, D::Error> {
        Option::<KeySequenceDto>::deserialize(deserializer).map(|opt| opt.map(|d| d.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::workflow::SoundChoice;
    use cadence_app::{KeyEventKind, PlacedSound};
    use cadence_core::material::{Boundary, ConductorSlots, EditTiming, TransformOp, VoiceSlots};
    use cadence_core::midi_map::MidiPadMode;
    use cadence_core::mixer::{RackRef, RackRole};
    use cadence_core::params::{ConductorSlotParam, ParamRef, ValueMode};
    use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
    use std::path::PathBuf;

    #[test]
    fn typed_actions_round_trip_through_wire_json_without_loss() {
        use cadence_core::mixer::{EffectDevice, EffectKindTag};
        let error = parse_action_json(
            r#"{"op":"add_effect","rack":{"kind":"master"},"kind":"unknown-fx"}"#,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains(EffectDevice::kind_names_hint()));
        let actions: Vec<Action> = vec![
            Action::AddEffect {
                rack: RackRef::Master,
                kind: EffectKindTag::Drive,
            },
            Action::SelectEffect { device: 42 },
            Action::SelectLane { lane: 7 },
            Action::SelectNode { node: 3 },
            Action::KeepOverride { lane: None },
            Action::KeepOverride { lane: Some(3) },
            Action::KeepLiveValue {
                target: ParamRef::Macro { index: 0 },
                flatten: false,
            },
            Action::KeepLiveValue {
                target: ParamRef::Song {
                    slot: ConductorSlotParam::Tempo,
                },
                flatten: true,
            },
            Action::KeepAllLiveValues { flatten: false },
            Action::KeepAllLiveValues { flatten: true },
            Action::JumpSection {
                section: 11,
                at: None,
            },
            Action::JumpSection {
                section: 11,
                at: Some(Boundary::Bar),
            },
            Action::SetFilterEnvSource {
                device: 9,
                node: Some(3),
            },
            Action::SetFilterEnvSource {
                device: 9,
                node: None,
            },
            Action::DeleteNode { node: 2 },
            Action::DeleteLane { lane: 4 },
            Action::DeletePlacement { placement: 5 },
            Action::DeleteSection { section: 6 },
            Action::DeleteModulation { modulation: 7 },
            Action::DeleteDuck { duck: 8 },
            Action::UpdateLane {
                lane: 1,
                rack: Some(3),
                voice: Some(VoiceSlots {
                    transpose: Some(-12),
                    dynamics: Some(0.85),
                    feel: Some(0.15),
                }),
            },
            Action::UpdateDuck {
                duck: 4,
                name: Some("Pump".into()),
                source_lane: Some(2),
                target: Some(RackRef::Rack(1)),
                depth: Some(0.7),
                recovery_ms: Some(180.0),
            },
            Action::SetTempo { bpm: 124.5 },
            Action::SetBars { bars: 32 },
            Action::SetKey {
                root_midi: 60,
                scale: vec![0, 2, 4, 5, 7, 9, 11],
            },
            Action::SetTitle {
                title: "Night Drive".into(),
            },
            Action::SetTiming {
                launch: Some(Boundary::Bars { count: 2 }),
                edits: Some(EditTiming::Launch),
                late_tolerance_steps: Some(3),
            },
            Action::SetValueMode {
                node: 7,
                mode: ValueMode::Hold,
            },
            Action::ResizeNode { node: 1, length: 8 },
            Action::SetNodeBypass {
                node: 5,
                bypassed: true,
            },
            Action::Wrap {
                site: ChainSite::Placement(10),
                transform: TransformOp::Transpose { semitones: 5 },
                side: Vec::new(),
                name: None,
            },
            Action::Unwrap {
                site: ChainSite::Placement(10),
                stage: 12,
            },
            Action::ReorderChain {
                site: ChainSite::Placement(10),
                stage: 12,
                direction: -1,
            },
            Action::SetSectionTempo {
                section: 11,
                bpm: Some(132.0),
            },
            Action::SetTimeSignature {
                time_signature: cadence_core::music::TimeSignature::new(7, 8).unwrap(),
            },
            Action::SetSectionTimeSignature {
                section: 11,
                time_signature: Some(cadence_core::music::TimeSignature::new(6, 8).unwrap()),
            },
            Action::SetSectionFeel {
                section: 11,
                amount: Some(0.0),
            },
            Action::SetSectionValue {
                section: 11,
                address: ParamRef::Macro { index: 1 },
                value: Some(0.75),
            },
            Action::SetInstanceConductor {
                instance: 20,
                conductor: ConductorSlots {
                    tempo: Some(128.0),
                    key: None,
                    harmony: None,
                    feel: Some(0.25),
                    time_signature: None,
                },
            },
            Action::SetInstanceValue {
                instance: 20,
                address: ParamRef::Macro { index: 2 },
                value: None,
            },
            Action::SetSectionNodeOverride {
                section: 11,
                target: 1,
                replacement: Some(2),
            },
            Action::SetInstanceNodeOverride {
                instance: 20,
                target: 1,
                replacement: None,
            },
            Action::SetMidiProfile {
                profile: "minilab3_daw".into(),
            },
            Action::SetMidiPadMode {
                mode: MidiPadMode::Sections,
            },
            Action::SetMidiPickup { enabled: false },
            Action::ConfigureAudioInput {
                device: None,
                mode: Some(AudioInputMode::MonoLeft),
                latency_ms: Some(-4.5),
                monitor: Some(InputMonitorMode::Auto),
            },
            Action::ConfigureAudioInput {
                device: Some(None),
                mode: None,
                latency_ms: None,
                monitor: None,
            },
            Action::ConfigureAudioInput {
                device: Some(Some("USB Audio".into())),
                mode: Some(AudioInputMode::Stereo),
                latency_ms: Some(0.0),
                monitor: Some(InputMonitorMode::On),
            },
            Action::CreateRack {
                name: "PresetKit".into(),
                role: RackRole::Voice,
                sound: Some(SoundChoice::Preset("tr-808".into())),
            },
            Action::ReloadPresets,
            Action::LoadGrooveBank {
                path: PathBuf::from("presets/filter_grooves.json"),
            },
            Action::ReloadGrooveBank,
            Action::SaveBundle {
                dir: PathBuf::from("out/bundle"),
            },
            Action::SavePreset {
                rack: 1,
                path: PathBuf::from("presets/lead.json"),
            },
        ];

        for action in actions {
            let json = serde_json::to_string(&ActionDto::from(&action)).unwrap();
            let round_trip = parse_action_json(&json).unwrap();
            assert_eq!(
                serialize_action_json(&action).unwrap(),
                serialize_action_json(&round_trip).unwrap(),
                "JSON round-trip mismatch for {json}"
            );
        }

        // Verify tri-state JSON semantics for `ConfigureAudioInput::device`.
        let omitted = parse_action_json(r#"{"op":"configure_audio_input"}"#).unwrap();
        assert!(matches!(
            omitted,
            Action::ConfigureAudioInput { device: None, .. }
        ));
        let explicit_null =
            parse_action_json(r#"{"op":"configure_audio_input","device":null}"#).unwrap();
        assert!(matches!(
            explicit_null,
            Action::ConfigureAudioInput {
                device: Some(None),
                ..
            }
        ));
        let explicit_name =
            parse_action_json(r#"{"op":"configure_audio_input","device":"Mic 1"}"#).unwrap();
        assert!(matches!(
            explicit_name,
            Action::ConfigureAudioInput {
                device: Some(Some(ref s)),
                ..
            } if s == "Mic 1"
        ));
    }

    #[test]
    fn wire_request_parses_placed_lane_wrap_and_omitted_voice_defaults() {
        use crate::host::protocol::HostRequest;

        let omitted = parse_action_json(
            r#"{
                "op": "placed_lane",
                "name": "DefaultPlaced",
                "sound": { "template": "synth" },
                "length_steps": 1,
                "events": [{
                    "step": 0,
                    "degree": 1,
                    "velocity": 0.8,
                    "gate": 1.0,
                    "condition": { "turn": 1, "every": 1 }
                }],
                "start_step": 0,
                "duration_steps": 16
            }"#,
        )
        .unwrap();
        assert!(matches!(
            omitted,
            Action::PlacedLane {
                sound: PlacedSound::New(_),
                voice,
                ..
            } if voice == VoiceSlots::default()
        ));

        let req_rack: HostRequest = serde_json::from_str(
            r#"{"id":"p","action":{"op":"placed_lane","name":"Clap",
                "sound":{"rack":5},
                "length_steps":1,
                "events":[{"step":0,"degree":1,"accidental":0,"velocity":0.8,"gate":0.75,
                            "condition":{"turn":1,"every":1}}]}}"#,
        )
        .unwrap();
        assert!(matches!(
            req_rack.action,
            Some(Action::PlacedLane {
                sound: PlacedSound::Rack(5),
                ..
            })
        ));

        let req_wrap: HostRequest = serde_json::from_str(
            r#"{"id":"w","action":{"op":"wrap","site":{"node":12},
                "transform":{"op":"chance","probability":0.5,"seed":7}}}"#,
        )
        .unwrap();
        assert!(matches!(
            req_wrap.action,
            Some(Action::Wrap {
                site: ChainSite::Node(12),
                transform: TransformOp::Chance { seed: 7, .. },
                ..
            })
        ));
    }

    #[test]
    fn wire_key_sequence_rejects_bad_entries_and_round_trips() {
        assert!(parse_key_sequence_json(r#"["Entr"]"#).is_err());
        assert!(parse_key_sequence_json(r#"[{"text":"hi","extra":1}]"#).is_err());
        assert!(parse_key_sequence_json(r#"[{"key":"z","bad":1}]"#).is_err());
        assert!(parse_key_sequence_json(r#"[{"text":"a\nb"}]"#).is_err());

        let json = r#"["g","a","<","(",{"text":"Hi!"},"Enter",{"key":"z","kind":"press"},{"key":"z","kind":"release"}]"#;
        let seq = parse_key_sequence_json(json).unwrap();
        assert_eq!(seq.len(), 10);
        assert!(!seq.decoded()[0].sustain);
        assert!(seq.decoded()[8].sustain);
        assert_eq!(seq.decoded()[8].event.kind, KeyEventKind::Press);
        assert!(seq.decoded()[9].sustain);
        assert_eq!(seq.decoded()[9].event.kind, KeyEventKind::Release);

        let serialized = serde_json::to_string(&KeySequenceDto(seq.clone())).unwrap();
        let reparsed = parse_key_sequence_json(&serialized).unwrap();
        assert_eq!(reparsed, seq);
    }
}
