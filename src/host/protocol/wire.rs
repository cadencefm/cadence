//! Strict wire JSON DTOs for `--script`, `--stdio`, `--ctl`, `--key-script`, and `cadence mcp`.
//!
//! All serialization and deserialization of [`HostOp`], [`KeySequence`], and selection enums
//! lives strictly in the host protocol layer (reusing [`cadence_formats::dto`] for core domain
//! payloads) so `cadence-app` and `cadence-core` remain 100% free of `serde`.
use anyhow::{anyhow, Result};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    ArrangeView, AudioInputDeviceChoice, BounceScope, BounceTarget, ChainSite, Detail, EditScope,
    HardwareOp, HistoryStep, KeyEventKind, KeySequence, KeyStep, LiveMixTarget, LiveOp, LoopChange,
    MaterialEdit, MixFlag, ParamOp, PlacedSound, RackOp, RecordingMode, SampleEditOp, SampleSongOp,
    ScoreEdit, SessionOp, SongOp, StageChoice, StartRecordingOpts, SwitchIntent, ViewOp, Workspace,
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

/// Decoded host wire request: either a pure read-only query against `&App`
/// or a capability-scoped domain operation.
#[derive(Clone, Debug)]
pub enum HostOp {
    GetState,
    Inspect { node: Option<Id> },
    InspectAssets,
    View(ViewOp),
    Live(LiveOp),
    Song(SongOp),
    Hardware(HardwareOp),
    Session(SessionOp),
}

impl HostOp {
    /// Execute a decoded wire request using the narrowest matching capability on [`App`].
    pub fn dispatch(self, app: &mut cadence_app::App) -> Result<cadence_app::Outcome> {
        match self {
            Self::GetState => Ok(cadence_app::Outcome::default()),
            Self::Inspect { node } => Ok(cadence_app::Outcome {
                inspection: Some(cadence_app::InspectionReport::Node(Box::new(
                    app.inspect_node(node),
                ))),
                ..cadence_app::Outcome::default()
            }),
            Self::InspectAssets => Ok(cadence_app::Outcome {
                inspection: Some(cadence_app::InspectionReport::Assets(app.inspect_assets())),
                ..cadence_app::Outcome::default()
            }),
            Self::View(op) => app.view(op),
            Self::Live(op) => app.live(op),
            Self::Song(op) => app.author(op),
            Self::Hardware(op) => app.hardware(op),
            Self::Session(op) => app.session(op),
        }
    }
}

impl From<ViewOp> for HostOp {
    fn from(v: ViewOp) -> Self {
        Self::View(v)
    }
}
impl From<LiveOp> for HostOp {
    fn from(v: LiveOp) -> Self {
        Self::Live(v)
    }
}
impl From<SongOp> for HostOp {
    fn from(v: SongOp) -> Self {
        Self::Song(v)
    }
}
impl From<MaterialEdit> for HostOp {
    fn from(v: MaterialEdit) -> Self {
        Self::Song(v.into())
    }
}
impl From<ScoreEdit> for HostOp {
    fn from(v: ScoreEdit) -> Self {
        Self::Song(v.into())
    }
}
impl From<RackOp> for HostOp {
    fn from(v: RackOp) -> Self {
        Self::Song(v.into())
    }
}
impl From<SampleSongOp> for HostOp {
    fn from(v: SampleSongOp) -> Self {
        Self::Song(v.into())
    }
}
impl From<ParamOp> for HostOp {
    fn from(v: ParamOp) -> Self {
        Self::Song(v.into())
    }
}
impl From<HistoryStep> for HostOp {
    fn from(v: HistoryStep) -> Self {
        Self::Song(v.into())
    }
}
impl From<HardwareOp> for HostOp {
    fn from(v: HardwareOp) -> Self {
        Self::Hardware(v)
    }
}
impl From<SessionOp> for HostOp {
    fn from(v: SessionOp) -> Self {
        Self::Session(v)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActionDto {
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

impl TryFrom<ActionDto> for HostOp {
    type Error = anyhow::Error;

    fn try_from(dto: ActionDto) -> Result<Self> {
        Ok(match dto {
            ActionDto::GetState => HostOp::GetState,
            ActionDto::SetArrangeView { view } => HostOp::View(ViewOp::SetArrangeView {
                view: ActionField::decode(view)?,
            }),
            ActionDto::SelectArrangementEvent { event } => {
                HostOp::View(ViewOp::SelectArrangementEvent {
                    event: ActionField::decode(event)?,
                })
            }
            ActionDto::InspectArrangementEvent { event } => {
                HostOp::View(ViewOp::InspectArrangementEvent {
                    event: ActionField::decode(event)?,
                })
            }
            ActionDto::InspectAssets => HostOp::InspectAssets,
            ActionDto::ReloadSamples => HostOp::Session(SessionOp::ReloadSamples),
            ActionDto::ReloadPresets => HostOp::Session(SessionOp::ReloadPresets),
            ActionDto::LoadGrooveBank { path } => HostOp::Session(SessionOp::LoadGrooveBank {
                path: ActionField::decode(path)?,
            }),
            ActionDto::ReloadGrooveBank => HostOp::Session(SessionOp::ReloadGrooveBank),
            ActionDto::SaveBundle { dir } => HostOp::Session(SessionOp::SaveBundle {
                dir: ActionField::decode(dir)?,
            }),
            ActionDto::SavePreset { rack, path } => HostOp::Session(SessionOp::SavePreset {
                rack: ActionField::decode(rack)?,
                path: ActionField::decode(path)?,
            }),
            ActionDto::Inspect { node } => HostOp::Inspect { node },
            ActionDto::Edit { edit } => HostOp::Song(SongOp::Material(MaterialEdit::Edit {
                edit: ActionField::decode(edit)?,
            })),
            ActionDto::Transaction { edits } => {
                HostOp::Song(SongOp::Material(MaterialEdit::Transaction {
                    edits: ActionField::decode(edits)?,
                }))
            }
            ActionDto::CreateNode { name, body } => {
                HostOp::Song(SongOp::Material(MaterialEdit::CreateNode {
                    name: ActionField::decode(name)?,
                    body: ActionField::decode(body)?,
                }))
            }
            ActionDto::RenameNode { node, name } => {
                HostOp::Song(SongOp::Material(MaterialEdit::RenameNode {
                    node: ActionField::decode(node)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::DeleteNode { node } => {
                HostOp::Song(SongOp::Material(MaterialEdit::DeleteNode {
                    node: ActionField::decode(node)?,
                }))
            }
            ActionDto::ResizeNode { node, length } => {
                HostOp::Song(SongOp::Material(MaterialEdit::ResizeNode {
                    node: ActionField::decode(node)?,
                    length: ActionField::decode(length)?,
                }))
            }
            ActionDto::SetNodeBypass { node, bypassed } => {
                HostOp::Song(SongOp::Material(MaterialEdit::SetNodeBypass {
                    node: ActionField::decode(node)?,
                    bypassed: ActionField::decode(bypassed)?,
                }))
            }
            ActionDto::SetNote { node, step, events } => {
                HostOp::Song(SongOp::Material(MaterialEdit::SetNote {
                    node: ActionField::decode(node)?,
                    step: ActionField::decode(step)?,
                    events: ActionField::decode(events)?,
                }))
            }
            ActionDto::SetRhythm { node, step, active } => {
                HostOp::Song(SongOp::Material(MaterialEdit::SetRhythm {
                    node: ActionField::decode(node)?,
                    step: ActionField::decode(step)?,
                    active: ActionField::decode(active)?,
                }))
            }
            ActionDto::SetValue { node, step, value } => {
                HostOp::Song(SongOp::Material(MaterialEdit::SetValue {
                    node: ActionField::decode(node)?,
                    step: ActionField::decode(step)?,
                    value: ActionField::decode(value)?,
                }))
            }
            ActionDto::SetValueMode { node, mode } => {
                HostOp::Song(SongOp::Material(MaterialEdit::SetValueMode {
                    node: ActionField::decode(node)?,
                    mode: ActionField::decode(mode)?,
                }))
            }
            ActionDto::VaryNode { base, name } => {
                HostOp::Song(SongOp::Material(MaterialEdit::VaryNode {
                    base: ActionField::decode(base)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::DetachNode { node, name } => {
                HostOp::Song(SongOp::Material(MaterialEdit::DetachNode {
                    node: ActionField::decode(node)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::SetVariationStep { node, step, events } => {
                HostOp::Song(SongOp::Material(MaterialEdit::SetVariationStep {
                    node: ActionField::decode(node)?,
                    step: ActionField::decode(step)?,
                    events: ActionField::decode(events)?,
                }))
            }
            ActionDto::ForkNode { source, name } => {
                HostOp::Song(SongOp::Material(MaterialEdit::ForkNode {
                    source: ActionField::decode(source)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::FreezeNode {
                source,
                name,
                start,
                length,
            } => HostOp::Song(SongOp::Material(MaterialEdit::FreezeNode {
                source: ActionField::decode(source)?,
                name: ActionField::decode(name)?,
                start: ActionField::decode(start)?,
                length: ActionField::decode(length)?,
            })),
            ActionDto::ExtractRhythm { source, name } => {
                HostOp::Song(SongOp::Material(MaterialEdit::ExtractRhythm {
                    source: ActionField::decode(source)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::ExtractContour { source, name } => {
                HostOp::Song(SongOp::Material(MaterialEdit::ExtractContour {
                    source: ActionField::decode(source)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::Wrap {
                site,
                transform,
                side,
                name,
            } => HostOp::Song(SongOp::Material(MaterialEdit::Wrap {
                site: ActionField::decode(site)?,
                transform: ActionField::decode(transform)?,
                side: ActionField::decode(side)?,
                name: ActionField::decode(name)?,
            })),
            ActionDto::Unwrap { site, stage } => {
                HostOp::Song(SongOp::Material(MaterialEdit::Unwrap {
                    site: ActionField::decode(site)?,
                    stage: ActionField::decode(stage)?,
                }))
            }
            ActionDto::ReorderChain {
                site,
                stage,
                direction,
            } => HostOp::Song(SongOp::Material(MaterialEdit::ReorderChain {
                site: ActionField::decode(site)?,
                stage: ActionField::decode(stage)?,
                direction: ActionField::decode(direction)?,
            })),
            ActionDto::CreateRack { name, role, sound } => {
                HostOp::Song(SongOp::Rack(RackOp::CreateRack {
                    name: ActionField::decode(name)?,
                    role: ActionField::decode(role)?,
                    sound: ActionField::decode(sound)?,
                }))
            }
            ActionDto::CreateLane { name, rack } => {
                HostOp::Song(SongOp::Score(ScoreEdit::CreateLane {
                    name: ActionField::decode(name)?,
                    rack: ActionField::decode(rack)?,
                }))
            }
            ActionDto::UpdateLane { lane, rack, voice } => {
                HostOp::Song(SongOp::Score(ScoreEdit::UpdateLane {
                    lane: ActionField::decode(lane)?,
                    rack: ActionField::decode(rack)?,
                    voice: ActionField::decode(voice)?,
                }))
            }
            ActionDto::PlacedLane {
                name,
                sound,
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            } => HostOp::Song(SongOp::Score(ScoreEdit::PlacedLane {
                name: ActionField::decode(name)?,
                sound: ActionField::decode(sound)?,
                length_steps: ActionField::decode(length_steps)?,
                events: ActionField::decode(events)?,
                start_step: ActionField::decode(start_step)?,
                duration_steps: ActionField::decode(duration_steps)?,
                phase: ActionField::decode(phase)?,
                voice: ActionField::decode(voice)?,
            })),
            ActionDto::PlaceNode {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => HostOp::Song(SongOp::Score(ScoreEdit::PlaceNode {
                lane: ActionField::decode(lane)?,
                node: ActionField::decode(node)?,
                start_step: ActionField::decode(start_step)?,
                length_steps: ActionField::decode(length_steps)?,
                phase: ActionField::decode(phase)?,
                offset_steps: ActionField::decode(offset_steps)?,
                context: ActionField::decode(context)?,
                voice: ActionField::decode(voice)?,
            })),
            ActionDto::SetException {
                placement,
                step,
                events,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetException {
                placement: ActionField::decode(placement)?,
                step: ActionField::decode(step)?,
                events: ActionField::decode(events)?,
            })),
            ActionDto::SelectNode { node } => HostOp::View(ViewOp::SelectNode {
                node: ActionField::decode(node)?,
            }),
            ActionDto::SelectLane { lane } => HostOp::View(ViewOp::SelectLane {
                lane: ActionField::decode(lane)?,
            }),
            ActionDto::SelectPlacement { placement } => HostOp::View(ViewOp::SelectPlacement {
                placement: ActionField::decode(placement)?,
            }),
            ActionDto::SelectRack { rack } => HostOp::View(ViewOp::SelectRack {
                rack: ActionField::decode(rack)?,
            }),
            ActionDto::SelectEffect { device } => HostOp::View(ViewOp::SelectEffect {
                device: ActionField::decode(device)?,
            }),
            ActionDto::SetParam { address, value } => {
                HostOp::Song(SongOp::Param(ParamOp::SetParam {
                    address: ActionField::decode(address)?,
                    value: ActionField::decode(value)?,
                }))
            }
            ActionDto::SetRackPatch { rack, patch } => {
                HostOp::Song(SongOp::Rack(RackOp::SetRackPatch {
                    rack: ActionField::decode(rack)?,
                    patch: ActionField::decode(patch)?,
                }))
            }
            ActionDto::RackAddModule {
                rack,
                zone,
                kind,
                name,
            } => HostOp::Song(SongOp::Rack(RackOp::AddModule {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                kind: ActionField::decode(kind)?,
                name: ActionField::decode(name)?,
            })),
            ActionDto::RackRemoveModule { rack, zone, module } => {
                HostOp::Song(SongOp::Rack(RackOp::RemoveModule {
                    rack: ActionField::decode(rack)?,
                    zone: ActionField::decode(zone)?,
                    module: ActionField::decode(module)?,
                }))
            }
            ActionDto::RackRenameModule {
                rack,
                zone,
                module,
                name,
            } => HostOp::Song(SongOp::Rack(RackOp::RenameModule {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                module: ActionField::decode(module)?,
                name: ActionField::decode(name)?,
            })),
            ActionDto::RackSetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => HostOp::Song(SongOp::Rack(RackOp::SetModuleBypass {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                module: ActionField::decode(module)?,
                bypassed: ActionField::decode(bypassed)?,
            })),
            ActionDto::RackSetZoneMuted { rack, zone, muted } => {
                HostOp::Song(SongOp::Rack(RackOp::set_zone_muted(rack, zone, muted)))
            }
            ActionDto::RackSetZoneSolo { rack, zone, solo } => {
                HostOp::Song(SongOp::Rack(RackOp::set_zone_solo(rack, zone, solo)))
            }
            ActionDto::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => HostOp::Song(SongOp::Rack(RackOp::ConnectCable {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                from_module: ActionField::decode(from_module)?,
                to_module: ActionField::decode(to_module)?,
                to_port: ActionField::decode(to_port)?,
                amount: ActionField::decode(amount)?,
            })),
            ActionDto::RackDisconnectCable { rack, zone, cable } => {
                HostOp::Song(SongOp::Rack(RackOp::DisconnectCable {
                    rack: ActionField::decode(rack)?,
                    zone: ActionField::decode(zone)?,
                    cable: ActionField::decode(cable)?,
                }))
            }
            ActionDto::RackPinControl { rack, pin } => {
                HostOp::Song(SongOp::Rack(RackOp::PinControl {
                    rack: ActionField::decode(rack)?,
                    pin: ActionField::decode(pin)?,
                }))
            }
            ActionDto::RackUnpinControl { rack, index } => {
                HostOp::Song(SongOp::Rack(RackOp::UnpinControl {
                    rack: ActionField::decode(rack)?,
                    index: ActionField::decode(index)?,
                }))
            }
            ActionDto::RackAddModulator { rack, kind, name } => {
                HostOp::Song(SongOp::Rack(RackOp::AddModulator {
                    rack: ActionField::decode(rack)?,
                    kind: ActionField::decode(kind)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::RackRemoveModulator { rack, modulator } => {
                HostOp::Song(SongOp::Rack(RackOp::RemoveModulator {
                    rack: ActionField::decode(rack)?,
                    modulator: ActionField::decode(modulator)?,
                }))
            }
            ActionDto::RackSetModulatorBypass {
                rack,
                modulator,
                bypassed,
            } => HostOp::Song(SongOp::Rack(RackOp::SetModulatorBypass {
                rack: ActionField::decode(rack)?,
                modulator: ActionField::decode(modulator)?,
                bypassed: ActionField::decode(bypassed)?,
            })),
            ActionDto::RackSetModulatorTriggerLane {
                rack,
                modulator,
                lane,
            } => HostOp::Song(SongOp::Rack(RackOp::SetModulatorTriggerLane {
                rack: ActionField::decode(rack)?,
                modulator: ActionField::decode(modulator)?,
                lane: ActionField::decode(lane)?,
            })),
            ActionDto::RackAddModLink {
                rack,
                from_mod,
                target,
                amount,
            } => HostOp::Song(SongOp::Rack(RackOp::AddModLink {
                rack: ActionField::decode(rack)?,
                from_mod: ActionField::decode(from_mod)?,
                target: ActionField::decode(target)?,
                amount: ActionField::decode(amount)?,
            })),
            ActionDto::RackRemoveModLink { rack, link } => {
                HostOp::Song(SongOp::Rack(RackOp::RemoveModLink {
                    rack: ActionField::decode(rack)?,
                    link: ActionField::decode(link)?,
                }))
            }
            ActionDto::LoadPreset { rack, preset } => {
                HostOp::Song(SongOp::Rack(RackOp::LoadPreset {
                    rack: ActionField::decode(rack)?,
                    preset: ActionField::decode(preset)?,
                }))
            }
            ActionDto::RenameRack { rack, name } => {
                HostOp::Song(SongOp::Rack(RackOp::RenameRack {
                    rack: ActionField::decode(rack)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::RenameLane { lane, name } => {
                HostOp::Song(SongOp::Score(ScoreEdit::RenameLane {
                    lane: ActionField::decode(lane)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::ReorderLane { lane, target_index } => {
                HostOp::Song(SongOp::Score(ScoreEdit::ReorderLane {
                    lane: ActionField::decode(lane)?,
                    target_index: ActionField::decode(target_index)?,
                }))
            }
            ActionDto::DeleteRack { rack } => HostOp::Song(SongOp::Rack(RackOp::DeleteRack {
                rack: ActionField::decode(rack)?,
            })),
            ActionDto::DeleteLane { lane } => HostOp::Song(SongOp::Score(ScoreEdit::DeleteLane {
                lane: ActionField::decode(lane)?,
            })),
            ActionDto::DeletePlacement { placement } => {
                HostOp::Song(SongOp::Score(ScoreEdit::DeletePlacement {
                    placement: ActionField::decode(placement)?,
                }))
            }
            ActionDto::DeleteSection { section } => {
                HostOp::Song(SongOp::Score(ScoreEdit::DeleteSection {
                    section: ActionField::decode(section)?,
                }))
            }
            ActionDto::DeleteModulation { modulation } => {
                HostOp::Song(SongOp::Param(ParamOp::DeleteModulation {
                    modulation: ActionField::decode(modulation)?,
                }))
            }
            ActionDto::DeleteDuck { duck } => HostOp::Song(SongOp::Rack(RackOp::DeleteDuck {
                duck: ActionField::decode(duck)?,
            })),
            ActionDto::UpdateDuck {
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => HostOp::Song(SongOp::Rack(RackOp::UpdateDuck {
                duck: ActionField::decode(duck)?,
                name: ActionField::decode(name)?,
                source_lane: ActionField::decode(source_lane)?,
                target: ActionField::decode(target)?,
                depth: ActionField::decode(depth)?,
                recovery_ms: ActionField::decode(recovery_ms)?,
            })),
            ActionDto::AddEffect { rack, kind } => HostOp::Song(SongOp::Rack(RackOp::AddEffect {
                rack: ActionField::decode(rack)?,
                kind: ActionField::decode(kind)?,
            })),
            ActionDto::DeleteEffect { device } => {
                HostOp::Song(SongOp::Rack(RackOp::DeleteEffect {
                    device: ActionField::decode(device)?,
                }))
            }
            ActionDto::MoveEffect {
                device,
                rack,
                position,
            } => HostOp::Song(SongOp::Rack(RackOp::MoveEffect {
                device: ActionField::decode(device)?,
                rack: ActionField::decode(rack)?,
                position: ActionField::decode(position)?,
            })),
            ActionDto::SetEffectBypass { device, bypassed } => {
                HostOp::Song(SongOp::Rack(RackOp::SetEffectBypass {
                    device: ActionField::decode(device)?,
                    bypassed: ActionField::decode(bypassed)?,
                }))
            }
            ActionDto::RenameEffect { device, name } => {
                HostOp::Song(SongOp::Rack(RackOp::RenameEffect {
                    device: ActionField::decode(device)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::SetLaneMuted { lane, muted } => {
                HostOp::Live(LiveOp::set_lane_muted(lane, muted))
            }
            ActionDto::SetLaneSolo { lane, solo } => {
                HostOp::Live(LiveOp::set_lane_solo(lane, solo))
            }
            ActionDto::SetRackMuted { rack, muted } => {
                HostOp::Live(LiveOp::set_rack_muted(ActionField::decode(rack)?, muted))
            }
            ActionDto::SetRackSolo { rack, solo } => {
                HostOp::Live(LiveOp::set_rack_solo(ActionField::decode(rack)?, solo))
            }
            ActionDto::SetRackOutput { rack, output } => {
                HostOp::Song(SongOp::Rack(RackOp::SetRackOutput {
                    rack: ActionField::decode(rack)?,
                    output: ActionField::decode(output)?,
                }))
            }
            ActionDto::SetRackSend {
                rack,
                target,
                amount,
            } => HostOp::Song(SongOp::Rack(RackOp::SetRackSend {
                rack: ActionField::decode(rack)?,
                target: ActionField::decode(target)?,
                amount: ActionField::decode(amount)?,
            })),
            ActionDto::CreateSection {
                name,
                start_step,
                length_steps,
            } => HostOp::Song(SongOp::Score(ScoreEdit::CreateSection {
                name: ActionField::decode(name)?,
                start_step: ActionField::decode(start_step)?,
                length_steps: ActionField::decode(length_steps)?,
            })),
            ActionDto::PlaceSection {
                section,
                start_step,
            } => HostOp::Song(SongOp::Score(ScoreEdit::PlaceSection {
                section: ActionField::decode(section)?,
                start_step: ActionField::decode(start_step)?,
            })),
            ActionDto::UnplaceSection { instance } => {
                HostOp::Song(SongOp::Score(ScoreEdit::UnplaceSection {
                    instance: ActionField::decode(instance)?,
                }))
            }
            ActionDto::MoveSectionInstance {
                instance,
                start_step,
            } => HostOp::Song(SongOp::Score(ScoreEdit::MoveSectionInstance {
                instance: ActionField::decode(instance)?,
                start_step: ActionField::decode(start_step)?,
            })),
            ActionDto::RenameSection { section, name } => {
                HostOp::Song(SongOp::Score(ScoreEdit::RenameSection {
                    section: ActionField::decode(section)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::ResizeSection {
                section,
                length_steps,
            } => HostOp::Song(SongOp::Score(ScoreEdit::ResizeSection {
                section: ActionField::decode(section)?,
                length_steps: ActionField::decode(length_steps)?,
            })),
            ActionDto::SetSectionKey { section, key } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetSectionKey {
                    section: ActionField::decode(section)?,
                    key: ActionField::decode(key)?,
                }))
            }
            ActionDto::SetSectionHarmony { section, harmony } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetSectionHarmony {
                    section: ActionField::decode(section)?,
                    harmony: ActionField::decode(harmony)?,
                }))
            }
            ActionDto::SetSectionTempo { section, bpm } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetSectionTempo {
                    section: ActionField::decode(section)?,
                    bpm: ActionField::decode(bpm)?,
                }))
            }
            ActionDto::SetSectionTimeSignature {
                section,
                time_signature,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetSectionTimeSignature {
                section: ActionField::decode(section)?,
                time_signature: ActionField::decode(time_signature)?,
            })),
            ActionDto::SetSectionFeel { section, amount } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetSectionFeel {
                    section: ActionField::decode(section)?,
                    amount: ActionField::decode(amount)?,
                }))
            }
            ActionDto::SetSectionValue {
                section,
                address,
                value,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetSectionValue {
                section: ActionField::decode(section)?,
                address: ActionField::decode(address)?,
                value: ActionField::decode(value)?,
            })),
            ActionDto::SetInstanceConductor {
                instance,
                conductor,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetInstanceConductor {
                instance: ActionField::decode(instance)?,
                conductor: ActionField::decode(conductor)?,
            })),
            ActionDto::SetInstanceValue {
                instance,
                address,
                value,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetInstanceValue {
                instance: ActionField::decode(instance)?,
                address: ActionField::decode(address)?,
                value: ActionField::decode(value)?,
            })),
            ActionDto::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetSectionNodeOverride {
                section: ActionField::decode(section)?,
                target: ActionField::decode(target)?,
                replacement: ActionField::decode(replacement)?,
            })),
            ActionDto::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetInstanceNodeOverride {
                instance: ActionField::decode(instance)?,
                target: ActionField::decode(target)?,
                replacement: ActionField::decode(replacement)?,
            })),
            ActionDto::CaptureSection { section, at_step } => {
                HostOp::Song(SongOp::Score(ScoreEdit::CaptureSection {
                    section: ActionField::decode(section)?,
                    at_step: ActionField::decode(at_step)?,
                }))
            }
            ActionDto::DetachSection { section, at_step } => {
                HostOp::Song(SongOp::Score(ScoreEdit::DetachSection {
                    section: ActionField::decode(section)?,
                    at_step: ActionField::decode(at_step)?,
                }))
            }
            ActionDto::OwnSectionBlock { placement } => {
                HostOp::Song(SongOp::Score(ScoreEdit::OwnSectionBlock {
                    placement: ActionField::decode(placement)?,
                }))
            }
            ActionDto::RevertSectionBlock { placement } => {
                HostOp::Song(SongOp::Score(ScoreEdit::RevertSectionBlock {
                    placement: ActionField::decode(placement)?,
                }))
            }
            ActionDto::OpenLocalScope { placement } => HostOp::View(ViewOp::OpenLocalScope {
                placement: ActionField::decode(placement)?,
            }),
            ActionDto::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SilenceLane {
                lane: ActionField::decode(lane)?,
                start_step: ActionField::decode(start_step)?,
                length_steps: ActionField::decode(length_steps)?,
                section: ActionField::decode(section)?,
                instance: ActionField::decode(instance)?,
            })),
            ActionDto::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => HostOp::Song(SongOp::Score(ScoreEdit::UpdatePlacement {
                placement: ActionField::decode(placement)?,
                node: ActionField::decode(node)?,
                start_step: ActionField::decode(start_step)?,
                length_steps: ActionField::decode(length_steps)?,
                phase: ActionField::decode(phase)?,
                offset_steps: ActionField::decode(offset_steps)?,
                context: ActionField::decode(context)?,
                voice: ActionField::decode(voice)?,
            })),
            ActionDto::SetTempo { bpm } => HostOp::Song(SongOp::Score(ScoreEdit::SetTempo {
                bpm: ActionField::decode(bpm)?,
            })),
            ActionDto::SetTimeSignature { time_signature } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetTimeSignature {
                    time_signature: ActionField::decode(time_signature)?,
                }))
            }
            ActionDto::SetBars { bars } => HostOp::Song(SongOp::Score(ScoreEdit::SetBars {
                bars: ActionField::decode(bars)?,
            })),
            ActionDto::SetKey { root_midi, scale } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetKey {
                    root_midi: ActionField::decode(root_midi)?,
                    scale: ActionField::decode(scale)?,
                }))
            }
            ActionDto::SetTitle { title } => HostOp::Song(SongOp::Score(ScoreEdit::SetTitle {
                title: ActionField::decode(title)?,
            })),
            ActionDto::SetTiming {
                launch,
                edits,
                late_tolerance_steps,
            } => HostOp::Song(SongOp::Score(ScoreEdit::SetTiming {
                launch: ActionField::decode(launch)?,
                edits: ActionField::decode(edits)?,
                late_tolerance_steps: ActionField::decode(late_tolerance_steps)?,
            })),
            ActionDto::SetFilterEnvSource { device, node } => {
                HostOp::Song(SongOp::Rack(RackOp::SetFilterEnvSource {
                    device: ActionField::decode(device)?,
                    node: ActionField::decode(node)?,
                }))
            }
            ActionDto::SetSongHarmony { node } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetSongHarmony {
                    node: ActionField::decode(node)?,
                }))
            }
            ActionDto::SetSongFeel { amount } => {
                HostOp::Song(SongOp::Score(ScoreEdit::SetSongFeel {
                    amount: ActionField::decode(amount)?,
                }))
            }
            ActionDto::SetEndRule { rule } => HostOp::Song(SongOp::Score(ScoreEdit::SetEndRule {
                rule: ActionField::decode(rule)?,
            })),
            ActionDto::ToggleLoop => HostOp::Live(LiveOp::Loop(LoopChange::Toggle)),
            ActionDto::DisableLoop => HostOp::Live(LiveOp::Loop(LoopChange::Disable)),
            ActionDto::ClearLoop => HostOp::Live(LiveOp::Loop(LoopChange::Clear)),
            ActionDto::SetLoopRegion {
                start_step,
                length_steps,
            } => HostOp::Live(LiveOp::Loop(LoopChange::Span {
                start: start_step,
                length: length_steps,
            })),
            ActionDto::LoopSection { section } => {
                HostOp::Live(LiveOp::Loop(LoopChange::Section(section)))
            }
            ActionDto::AddModulation { name, target, node } => {
                HostOp::Song(SongOp::Param(ParamOp::AddModulation {
                    name: ActionField::decode(name)?,
                    target: ActionField::decode(target)?,
                    node: ActionField::decode(node)?,
                }))
            }
            ActionDto::AddDuck {
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => HostOp::Song(SongOp::Rack(RackOp::AddDuck {
                name: ActionField::decode(name)?,
                source_lane: ActionField::decode(source_lane)?,
                target: ActionField::decode(target)?,
                depth: ActionField::decode(depth)?,
                recovery_ms: ActionField::decode(recovery_ms)?,
            })),
            ActionDto::ClearMeters { rack } => HostOp::Live(LiveOp::ClearMeters {
                rack: ActionField::decode(rack)?,
            }),
            ActionDto::Audition { node, length } => HostOp::Live(LiveOp::Audition {
                node: ActionField::decode(node)?,
                length: ActionField::decode(length)?,
            }),
            ActionDto::StopAudition => HostOp::Live(LiveOp::StopAudition),
            ActionDto::Play { playing } => HostOp::Live(LiveOp::Play {
                playing: ActionField::decode(playing)?,
            }),
            ActionDto::Stop => HostOp::Live(LiveOp::Stop),
            ActionDto::AudioPanic => HostOp::Live(LiveOp::AudioPanic),
            ActionDto::RestartAudio => HostOp::Hardware(HardwareOp::RestartAudio),
            ActionDto::RescanAudio => HostOp::Hardware(HardwareOp::RescanAudio),
            ActionDto::RestartLoop => HostOp::Live(LiveOp::RestartLoop),
            ActionDto::CueSelection { play } => HostOp::Live(LiveOp::CueSelection {
                play: ActionField::decode(play)?,
            }),
            ActionDto::CueSong { step, play } => HostOp::Live(LiveOp::CueSong {
                step: ActionField::decode(step)?,
                play: ActionField::decode(play)?,
            }),
            ActionDto::SetMonitor { visible } => HostOp::View(ViewOp::set_monitor(visible)),
            ActionDto::SetFollow { enabled } => HostOp::Live(LiveOp::set_follow(enabled)),
            ActionDto::ToggleFollow => HostOp::Live(LiveOp::toggle_follow()),
            ActionDto::SetDeck { visible } => HostOp::View(ViewOp::set_deck(visible)),
            ActionDto::PinDeck { pinned } => HostOp::View(ViewOp::pin_deck(pinned)),
            ActionDto::CueBar { bar } => HostOp::Live(LiveOp::CueBar {
                bar: ActionField::decode(bar)?,
            }),
            ActionDto::Undo => HostOp::Song(SongOp::History(HistoryStep::Undo)),
            ActionDto::Redo => HostOp::Song(SongOp::History(HistoryStep::Redo)),
            ActionDto::Save { path } => HostOp::Session(SessionOp::Save {
                path: ActionField::decode(path)?,
            }),
            ActionDto::Load { path } => HostOp::Session(SessionOp::Open { path }),
            ActionDto::ImportExternal { path } => HostOp::Session(SessionOp::ImportExternal {
                path: ActionField::decode(path)?,
            }),
            ActionDto::New { title } => HostOp::Session(SessionOp::New {
                title: ActionField::decode(title)?,
            }),
            ActionDto::Export { path, bars } => HostOp::Session(SessionOp::Export {
                path: ActionField::decode(path)?,
                bars: ActionField::decode(bars)?,
            }),
            ActionDto::AddLaunchable { lane, entry } => {
                HostOp::Song(SongOp::Score(ScoreEdit::AddLaunchable {
                    lane: ActionField::decode(lane)?,
                    entry: ActionField::decode(entry)?,
                }))
            }
            ActionDto::DropLaunchable { lane, node } => {
                HostOp::Song(SongOp::Score(ScoreEdit::DropLaunchable {
                    lane: ActionField::decode(lane)?,
                    node: ActionField::decode(node)?,
                }))
            }
            ActionDto::Launch { lane, entry, at } => HostOp::Live(LiveOp::Launch {
                lane: ActionField::decode(lane)?,
                entry: ActionField::decode(entry)?,
                at: ActionField::decode(at)?,
            }),
            ActionDto::Release { lane, at } => HostOp::Live(LiveOp::Release {
                lane: ActionField::decode(lane)?,
                at: ActionField::decode(at)?,
            }),
            ActionDto::ReleaseAll { at } => HostOp::Live(LiveOp::ReleaseAll {
                at: ActionField::decode(at)?,
            }),
            ActionDto::ToggleLane { lane, at } => HostOp::Live(LiveOp::ToggleLane {
                lane: ActionField::decode(lane)?,
                at: ActionField::decode(at)?,
            }),
            ActionDto::CancelPending { all } => HostOp::Live(LiveOp::CancelPending {
                all: ActionField::decode(all)?,
            }),
            ActionDto::Advance { steps } => HostOp::Live(LiveOp::Advance {
                steps: ActionField::decode(steps)?,
            }),
            ActionDto::SetTakeArmed { armed } => HostOp::Live(LiveOp::set_take_armed(armed)),
            ActionDto::ToggleTakeArmed => HostOp::Live(LiveOp::toggle_take_armed()),
            ActionDto::DiscardTake => HostOp::Session(SessionOp::DiscardTake),
            ActionDto::SaveTake { path } => HostOp::Session(SessionOp::SaveTake {
                path: ActionField::decode(path)?,
            }),
            ActionDto::LoadTake { path } => HostOp::Session(SessionOp::LoadTake {
                path: ActionField::decode(path)?,
            }),
            ActionDto::KeepOverride { lane } => {
                HostOp::Song(SongOp::Param(ParamOp::KeepOverride {
                    lane: ActionField::decode(lane)?,
                }))
            }
            ActionDto::JumpSection { section, at } => HostOp::Live(LiveOp::JumpSection {
                section: ActionField::decode(section)?,
                at: ActionField::decode(at)?,
            }),
            ActionDto::KeepRange { start_bar, end_bar } => {
                HostOp::Song(SongOp::Param(ParamOp::KeepRange {
                    start_bar: ActionField::decode(start_bar)?,
                    end_bar: ActionField::decode(end_bar)?,
                }))
            }
            ActionDto::Stage => HostOp::Live(LiveOp::Stage),
            ActionDto::FinishStaging { choice } => HostOp::Live(LiveOp::FinishStaging {
                choice: ActionField::decode(choice)?,
            }),
            ActionDto::ZoneSelect { rack, zone } => HostOp::View(ViewOp::ZoneSelect {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
            }),
            ActionDto::ZoneStep { rack, delta } => HostOp::View(ViewOp::ZoneStep {
                rack: ActionField::decode(rack)?,
                delta: ActionField::decode(delta)?,
            }),
            ActionDto::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            } => HostOp::Song(SongOp::Rack(RackOp::ZoneAdd {
                rack: ActionField::decode(rack)?,
                name: ActionField::decode(name)?,
                midi: ActionField::decode(midi)?,
                sample_path: ActionField::decode(sample_path)?,
            })),
            ActionDto::ZoneDuplicate { rack, name } => {
                HostOp::Song(SongOp::Rack(RackOp::ZoneDuplicate {
                    rack: ActionField::decode(rack)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::ZoneRemove { rack } => HostOp::Song(SongOp::Rack(RackOp::ZoneRemove {
                rack: ActionField::decode(rack)?,
            })),
            ActionDto::ZoneSetSample { rack, path } => {
                HostOp::Song(SongOp::Rack(RackOp::ZoneSetSample {
                    rack: ActionField::decode(rack)?,
                    path: ActionField::decode(path)?,
                }))
            }
            ActionDto::ZoneLoadPreset { rack, preset } => {
                HostOp::Song(SongOp::Rack(RackOp::ZoneLoadPreset {
                    rack: ActionField::decode(rack)?,
                    preset: ActionField::decode(preset)?,
                }))
            }
            ActionDto::ZoneRename { rack, name } => {
                HostOp::Song(SongOp::Rack(RackOp::ZoneRename {
                    rack: ActionField::decode(rack)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            } => HostOp::Song(SongOp::Rack(RackOp::ZoneSetRange {
                rack: ActionField::decode(rack)?,
                low_midi: ActionField::decode(low_midi)?,
                high_midi: ActionField::decode(high_midi)?,
                root_midi: ActionField::decode(root_midi)?,
            })),
            ActionDto::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            } => HostOp::Song(SongOp::Rack(RackOp::ZoneSetVelocity {
                rack: ActionField::decode(rack)?,
                low_vel: ActionField::decode(low_vel)?,
                high_vel: ActionField::decode(high_vel)?,
            })),
            ActionDto::ZoneSetChoke { rack, choke_group } => {
                HostOp::Song(SongOp::Rack(RackOp::ZoneSetChoke {
                    rack: ActionField::decode(rack)?,
                    choke_group: ActionField::decode(choke_group)?,
                }))
            }
            ActionDto::ZoneImportFolder { rack, folder } => {
                HostOp::Song(SongOp::Rack(RackOp::ZoneImportFolder {
                    rack: ActionField::decode(rack)?,
                    folder: ActionField::decode(folder)?,
                }))
            }
            ActionDto::SetSamplerRegion {
                rack,
                zone,
                module,
                sample_start,
                sample_end,
                loop_mode,
                loop_start,
                loop_end,
                loop_xfade_ms,
            } => HostOp::Song(SongOp::Sample(SampleSongOp::SetSamplerRegion {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                module: ActionField::decode(module)?,
                sample_start: ActionField::decode(sample_start)?,
                sample_end: ActionField::decode(sample_end)?,
                loop_mode: ActionField::decode(loop_mode)?,
                loop_start: ActionField::decode(loop_start)?,
                loop_end: ActionField::decode(loop_end)?,
                loop_xfade_ms: ActionField::decode(loop_xfade_ms)?,
            })),
            ActionDto::SetSamplerSlices {
                rack,
                zone,
                module,
                slices,
            } => HostOp::Song(SongOp::Sample(SampleSongOp::SetSamplerSlices {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                module: ActionField::decode(module)?,
                slices: ActionField::decode(slices)?,
            })),
            ActionDto::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => HostOp::Song(SongOp::Sample(SampleSongOp::SliceToRackKit {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                module: ActionField::decode(module)?,
                replace_existing: ActionField::decode(replace_existing)?,
                create_node: ActionField::decode(create_node)?,
                choke_group: ActionField::decode(choke_group)?,
                kit_name: ActionField::decode(kit_name)?,
            })),
            ActionDto::WriteSampleRiffMetadata { rack, zone, module } => {
                HostOp::Session(SessionOp::WriteSampleRiffMetadata {
                    rack: ActionField::decode(rack)?,
                    zone: ActionField::decode(zone)?,
                    module: ActionField::decode(module)?,
                })
            }
            ActionDto::ProcessSample {
                rack,
                zone,
                module,
                edit,
            } => HostOp::Song(SongOp::Sample(SampleSongOp::ProcessSample {
                rack: ActionField::decode(rack)?,
                zone: ActionField::decode(zone)?,
                module: ActionField::decode(module)?,
                edit: ActionField::decode(edit)?,
            })),
            ActionDto::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => HostOp::Session(SessionOp::Bounce {
                scope: ActionField::decode(scope)?,
                name: ActionField::decode(name)?,
                create_lane: ActionField::decode(create_lane)?,
                target: ActionField::decode(target)?,
            }),
            ActionDto::ToggleAudioRecord => HostOp::Hardware(HardwareOp::ToggleAudioRecord),
            ActionDto::StartAudioRecord {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            } => HostOp::Hardware(HardwareOp::StartAudioRecord(StartRecordingOpts {
                mode: ActionField::decode(mode)?,
                target: ActionField::decode(target)?,
                place_in_arrange,
                bars,
                name,
            })),
            ActionDto::StopAudioRecord => HostOp::Hardware(HardwareOp::StopAudioRecord),
            ActionDto::CancelAudioRecord => HostOp::Hardware(HardwareOp::CancelAudioRecord),
            ActionDto::CycleInputMonitor => HostOp::Hardware(HardwareOp::CycleInputMonitor),
            ActionDto::SetMidiProfile { profile } => HostOp::Hardware(HardwareOp::SetMidiProfile {
                profile: ActionField::decode(profile)?,
            }),
            ActionDto::SetMidiPadMode { mode } => HostOp::Hardware(HardwareOp::SetMidiPadMode {
                mode: ActionField::decode(mode)?,
            }),
            ActionDto::SetMidiPickup { enabled } => HostOp::Hardware(HardwareOp::SetMidiPickup {
                enabled: ActionField::decode(enabled)?,
            }),
            ActionDto::ConfigureAudioInput {
                device,
                mode,
                latency_ms,
                monitor,
            } => HostOp::Hardware(HardwareOp::ConfigureAudioInput {
                device: ActionField::decode(device)?,
                mode: ActionField::decode(mode)?,
                latency_ms: ActionField::decode(latency_ms)?,
                monitor: ActionField::decode(monitor)?,
            }),
            ActionDto::SetMacro { index, value } => {
                HostOp::Song(SongOp::Param(ParamOp::SetMacro {
                    index: ActionField::decode(index)?,
                    value: ActionField::decode(value)?,
                }))
            }
            ActionDto::LiveValue { target, value } => HostOp::Live(LiveOp::LiveValue {
                target: ActionField::decode(target)?,
                value: ActionField::decode(value)?,
            }),
            ActionDto::ReleaseLiveValues => HostOp::Live(LiveOp::ReleaseLiveValues),
            ActionDto::KeepLiveValue { target, flatten } => {
                HostOp::Song(SongOp::Param(ParamOp::KeepLiveValue {
                    target: ActionField::decode(target)?,
                    flatten: ActionField::decode(flatten)?,
                }))
            }
            ActionDto::KeepAllLiveValues { flatten } => {
                HostOp::Song(SongOp::Param(ParamOp::KeepAllLiveValues {
                    flatten: ActionField::decode(flatten)?,
                }))
            }
            ActionDto::RenameMacro { index, name } => {
                HostOp::Song(SongOp::Param(ParamOp::RenameMacro {
                    index: ActionField::decode(index)?,
                    name: ActionField::decode(name)?,
                }))
            }
            ActionDto::BindMacro {
                index,
                target,
                min,
                max,
            } => HostOp::Song(SongOp::Param(ParamOp::BindMacro {
                index: ActionField::decode(index)?,
                target: ActionField::decode(target)?,
                min: ActionField::decode(min)?,
                max: ActionField::decode(max)?,
            })),
            ActionDto::UnbindMacro { index, binding } => {
                HostOp::Song(SongOp::Param(ParamOp::UnbindMacro {
                    index: ActionField::decode(index)?,
                    binding: ActionField::decode(binding)?,
                }))
            }
            ActionDto::ClearMacro { index } => HostOp::Song(SongOp::Param(ParamOp::ClearMacro {
                index: ActionField::decode(index)?,
            })),
        })
    }
}

impl TryFrom<&HostOp> for ActionDto {
    type Error = anyhow::Error;

    fn try_from(op: &HostOp) -> Result<Self> {
        Ok(match op {
            HostOp::GetState => Self::GetState,
            HostOp::Inspect { node } => Self::Inspect { node: *node },
            HostOp::InspectAssets => Self::InspectAssets,
            HostOp::View(view) => match view {
                ViewOp::SetArrangeView { view } => Self::SetArrangeView {
                    view: ActionField::encode(view),
                },
                ViewOp::SelectArrangementEvent { event } => Self::SelectArrangementEvent {
                    event: ActionField::encode(event),
                },
                ViewOp::InspectArrangementEvent { event } => Self::InspectArrangementEvent {
                    event: ActionField::encode(event),
                },
                ViewOp::SelectNode { node } => Self::SelectNode {
                    node: ActionField::encode(node),
                },
                ViewOp::SelectLane { lane } => Self::SelectLane {
                    lane: ActionField::encode(lane),
                },
                ViewOp::SelectPlacement { placement } => Self::SelectPlacement {
                    placement: ActionField::encode(placement),
                },
                ViewOp::SelectRack { rack } => Self::SelectRack {
                    rack: ActionField::encode(rack),
                },
                ViewOp::SelectEffect { device } => Self::SelectEffect {
                    device: ActionField::encode(device),
                },
                ViewOp::OpenLocalScope { placement } => Self::OpenLocalScope {
                    placement: ActionField::encode(placement),
                },
                ViewOp::ZoneSelect { rack, zone } => Self::ZoneSelect {
                    rack: ActionField::encode(rack),
                    zone: ActionField::encode(zone),
                },
                ViewOp::ZoneStep { rack, delta } => Self::ZoneStep {
                    rack: ActionField::encode(rack),
                    delta: ActionField::encode(delta),
                },
                ViewOp::Workspace(cadence_app::WorkspaceOp::SetMonitor(visible)) => {
                    Self::SetMonitor { visible: *visible }
                }
                ViewOp::Workspace(cadence_app::WorkspaceOp::SetDeckVisible(visible)) => {
                    Self::SetDeck { visible: *visible }
                }
                ViewOp::Workspace(cadence_app::WorkspaceOp::SetPinned(pinned)) => {
                    Self::PinDeck { pinned: *pinned }
                }
                other => {
                    return Err(anyhow!(
                        "View operation is not representable on wire JSON: {other:?}"
                    ))
                }
            },
            HostOp::Live(live) => match live {
                LiveOp::ClearMeters { rack } => Self::ClearMeters {
                    rack: ActionField::encode(rack),
                },
                LiveOp::Audition { node, length } => Self::Audition {
                    node: ActionField::encode(node),
                    length: ActionField::encode(length),
                },
                LiveOp::StopAudition => Self::StopAudition,
                LiveOp::Play { playing } => Self::Play {
                    playing: ActionField::encode(playing),
                },
                LiveOp::Stop => Self::Stop,
                LiveOp::AudioPanic => Self::AudioPanic,
                LiveOp::RestartLoop => Self::RestartLoop,
                LiveOp::CueSelection { play } => Self::CueSelection {
                    play: ActionField::encode(play),
                },
                LiveOp::CueSong { step, play } => Self::CueSong {
                    step: ActionField::encode(step),
                    play: ActionField::encode(play),
                },
                LiveOp::CueBar { bar } => Self::CueBar {
                    bar: ActionField::encode(bar),
                },
                LiveOp::Launch { lane, entry, at } => Self::Launch {
                    lane: ActionField::encode(lane),
                    entry: ActionField::encode(entry),
                    at: ActionField::encode(at),
                },
                LiveOp::Release { lane, at } => Self::Release {
                    lane: ActionField::encode(lane),
                    at: ActionField::encode(at),
                },
                LiveOp::ReleaseAll { at } => Self::ReleaseAll {
                    at: ActionField::encode(at),
                },
                LiveOp::ToggleLane { lane, at } => Self::ToggleLane {
                    lane: ActionField::encode(lane),
                    at: ActionField::encode(at),
                },
                LiveOp::CancelPending { all } => Self::CancelPending {
                    all: ActionField::encode(all),
                },
                LiveOp::Advance { steps } => Self::Advance {
                    steps: ActionField::encode(steps),
                },
                LiveOp::JumpSection { section, at } => Self::JumpSection {
                    section: ActionField::encode(section),
                    at: ActionField::encode(at),
                },
                LiveOp::Stage => Self::Stage,
                LiveOp::FinishStaging { choice } => Self::FinishStaging {
                    choice: ActionField::encode(choice),
                },
                LiveOp::LiveValue { target, value } => Self::LiveValue {
                    target: ActionField::encode(target),
                    value: ActionField::encode(value),
                },
                LiveOp::ReleaseLiveValues => Self::ReleaseLiveValues,
                LiveOp::Follow(SwitchIntent::Set(enabled)) => Self::SetFollow { enabled: *enabled },
                LiveOp::Follow(SwitchIntent::Toggle) => Self::ToggleFollow,
                LiveOp::Mix {
                    target: LiveMixTarget::Lane(lane),
                    flag: MixFlag::Mute,
                    intent: SwitchIntent::Set(muted),
                } => Self::SetLaneMuted {
                    lane: *lane,
                    muted: *muted,
                },
                LiveOp::Mix {
                    target: LiveMixTarget::Lane(lane),
                    flag: MixFlag::Solo,
                    intent: SwitchIntent::Set(solo),
                } => Self::SetLaneSolo {
                    lane: *lane,
                    solo: *solo,
                },
                LiveOp::Mix {
                    target: LiveMixTarget::Rack(rack),
                    flag: MixFlag::Mute,
                    intent: SwitchIntent::Set(muted),
                } => Self::SetRackMuted {
                    rack: ActionField::encode(rack),
                    muted: *muted,
                },
                LiveOp::Mix {
                    target: LiveMixTarget::Rack(rack),
                    flag: MixFlag::Solo,
                    intent: SwitchIntent::Set(solo),
                } => Self::SetRackSolo {
                    rack: ActionField::encode(rack),
                    solo: *solo,
                },
                LiveOp::Loop(LoopChange::Toggle) => Self::ToggleLoop,
                LiveOp::Loop(LoopChange::Disable) => Self::DisableLoop,
                LiveOp::Loop(LoopChange::Clear) => Self::ClearLoop,
                LiveOp::Loop(LoopChange::Span { start, length }) => Self::SetLoopRegion {
                    start_step: *start,
                    length_steps: *length,
                },
                LiveOp::Loop(LoopChange::Section(section)) => {
                    Self::LoopSection { section: *section }
                }
                LiveOp::TakeArmed(SwitchIntent::Set(armed)) => Self::SetTakeArmed { armed: *armed },
                LiveOp::TakeArmed(SwitchIntent::Toggle) => Self::ToggleTakeArmed,
                other => {
                    return Err(anyhow!(
                        "Live operation is not representable on wire JSON: {other:?}"
                    ))
                }
            },
            HostOp::Song(song) => match song {
                SongOp::Material(mat) => match mat {
                    MaterialEdit::Edit { edit } => Self::Edit {
                        edit: ActionField::encode(edit),
                    },
                    MaterialEdit::Transaction { edits } => Self::Transaction {
                        edits: ActionField::encode(edits),
                    },
                    MaterialEdit::CreateNode { name, body } => Self::CreateNode {
                        name: ActionField::encode(name),
                        body: ActionField::encode(body),
                    },
                    MaterialEdit::RenameNode { node, name } => Self::RenameNode {
                        node: ActionField::encode(node),
                        name: ActionField::encode(name),
                    },
                    MaterialEdit::DeleteNode { node } => Self::DeleteNode {
                        node: ActionField::encode(node),
                    },
                    MaterialEdit::ResizeNode { node, length } => Self::ResizeNode {
                        node: ActionField::encode(node),
                        length: ActionField::encode(length),
                    },
                    MaterialEdit::SetNodeBypass { node, bypassed } => Self::SetNodeBypass {
                        node: ActionField::encode(node),
                        bypassed: ActionField::encode(bypassed),
                    },
                    MaterialEdit::SetNote { node, step, events } => Self::SetNote {
                        node: ActionField::encode(node),
                        step: ActionField::encode(step),
                        events: ActionField::encode(events),
                    },
                    MaterialEdit::SetRhythm { node, step, active } => Self::SetRhythm {
                        node: ActionField::encode(node),
                        step: ActionField::encode(step),
                        active: ActionField::encode(active),
                    },
                    MaterialEdit::SetValue { node, step, value } => Self::SetValue {
                        node: ActionField::encode(node),
                        step: ActionField::encode(step),
                        value: ActionField::encode(value),
                    },
                    MaterialEdit::SetValueMode { node, mode } => Self::SetValueMode {
                        node: ActionField::encode(node),
                        mode: ActionField::encode(mode),
                    },
                    MaterialEdit::VaryNode { base, name } => Self::VaryNode {
                        base: ActionField::encode(base),
                        name: ActionField::encode(name),
                    },
                    MaterialEdit::DetachNode { node, name } => Self::DetachNode {
                        node: ActionField::encode(node),
                        name: ActionField::encode(name),
                    },
                    MaterialEdit::SetVariationStep { node, step, events } => {
                        Self::SetVariationStep {
                            node: ActionField::encode(node),
                            step: ActionField::encode(step),
                            events: ActionField::encode(events),
                        }
                    }
                    MaterialEdit::ForkNode { source, name } => Self::ForkNode {
                        source: ActionField::encode(source),
                        name: ActionField::encode(name),
                    },
                    MaterialEdit::FreezeNode {
                        source,
                        name,
                        start,
                        length,
                    } => Self::FreezeNode {
                        source: ActionField::encode(source),
                        name: ActionField::encode(name),
                        start: ActionField::encode(start),
                        length: ActionField::encode(length),
                    },
                    MaterialEdit::ExtractRhythm { source, name } => Self::ExtractRhythm {
                        source: ActionField::encode(source),
                        name: ActionField::encode(name),
                    },
                    MaterialEdit::ExtractContour { source, name } => Self::ExtractContour {
                        source: ActionField::encode(source),
                        name: ActionField::encode(name),
                    },
                    MaterialEdit::Wrap {
                        site,
                        transform,
                        side,
                        name,
                    } => Self::Wrap {
                        site: ActionField::encode(site),
                        transform: ActionField::encode(transform),
                        side: ActionField::encode(side),
                        name: ActionField::encode(name),
                    },
                    MaterialEdit::Unwrap { site, stage } => Self::Unwrap {
                        site: ActionField::encode(site),
                        stage: ActionField::encode(stage),
                    },
                    MaterialEdit::ReorderChain {
                        site,
                        stage,
                        direction,
                    } => Self::ReorderChain {
                        site: ActionField::encode(site),
                        stage: ActionField::encode(stage),
                        direction: ActionField::encode(direction),
                    },
                },
                SongOp::Score(score) => match score {
                    ScoreEdit::CreateLane { name, rack } => Self::CreateLane {
                        name: ActionField::encode(name),
                        rack: ActionField::encode(rack),
                    },
                    ScoreEdit::UpdateLane { lane, rack, voice } => Self::UpdateLane {
                        lane: ActionField::encode(lane),
                        rack: ActionField::encode(rack),
                        voice: ActionField::encode(voice),
                    },
                    ScoreEdit::PlacedLane {
                        name,
                        sound,
                        length_steps,
                        events,
                        start_step,
                        duration_steps,
                        phase,
                        voice,
                    } => Self::PlacedLane {
                        name: ActionField::encode(name),
                        sound: ActionField::encode(sound),
                        length_steps: ActionField::encode(length_steps),
                        events: ActionField::encode(events),
                        start_step: ActionField::encode(start_step),
                        duration_steps: ActionField::encode(duration_steps),
                        phase: ActionField::encode(phase),
                        voice: ActionField::encode(voice),
                    },
                    ScoreEdit::PlaceNode {
                        lane,
                        node,
                        start_step,
                        length_steps,
                        phase,
                        offset_steps,
                        context,
                        voice,
                    } => Self::PlaceNode {
                        lane: ActionField::encode(lane),
                        node: ActionField::encode(node),
                        start_step: ActionField::encode(start_step),
                        length_steps: ActionField::encode(length_steps),
                        phase: ActionField::encode(phase),
                        offset_steps: ActionField::encode(offset_steps),
                        context: ActionField::encode(context),
                        voice: ActionField::encode(voice),
                    },
                    ScoreEdit::SetException {
                        placement,
                        step,
                        events,
                    } => Self::SetException {
                        placement: ActionField::encode(placement),
                        step: ActionField::encode(step),
                        events: ActionField::encode(events),
                    },
                    ScoreEdit::RenameLane { lane, name } => Self::RenameLane {
                        lane: ActionField::encode(lane),
                        name: ActionField::encode(name),
                    },
                    ScoreEdit::ReorderLane { lane, target_index } => Self::ReorderLane {
                        lane: ActionField::encode(lane),
                        target_index: ActionField::encode(target_index),
                    },
                    ScoreEdit::DeleteLane { lane } => Self::DeleteLane {
                        lane: ActionField::encode(lane),
                    },
                    ScoreEdit::DeletePlacement { placement } => Self::DeletePlacement {
                        placement: ActionField::encode(placement),
                    },
                    ScoreEdit::DeleteSection { section } => Self::DeleteSection {
                        section: ActionField::encode(section),
                    },
                    ScoreEdit::CreateSection {
                        name,
                        start_step,
                        length_steps,
                    } => Self::CreateSection {
                        name: ActionField::encode(name),
                        start_step: ActionField::encode(start_step),
                        length_steps: ActionField::encode(length_steps),
                    },
                    ScoreEdit::PlaceSection {
                        section,
                        start_step,
                    } => Self::PlaceSection {
                        section: ActionField::encode(section),
                        start_step: ActionField::encode(start_step),
                    },
                    ScoreEdit::UnplaceSection { instance } => Self::UnplaceSection {
                        instance: ActionField::encode(instance),
                    },
                    ScoreEdit::MoveSectionInstance {
                        instance,
                        start_step,
                    } => Self::MoveSectionInstance {
                        instance: ActionField::encode(instance),
                        start_step: ActionField::encode(start_step),
                    },
                    ScoreEdit::RenameSection { section, name } => Self::RenameSection {
                        section: ActionField::encode(section),
                        name: ActionField::encode(name),
                    },
                    ScoreEdit::ResizeSection {
                        section,
                        length_steps,
                    } => Self::ResizeSection {
                        section: ActionField::encode(section),
                        length_steps: ActionField::encode(length_steps),
                    },
                    ScoreEdit::SetSectionKey { section, key } => Self::SetSectionKey {
                        section: ActionField::encode(section),
                        key: ActionField::encode(key),
                    },
                    ScoreEdit::SetSectionHarmony { section, harmony } => Self::SetSectionHarmony {
                        section: ActionField::encode(section),
                        harmony: ActionField::encode(harmony),
                    },
                    ScoreEdit::SetSectionTempo { section, bpm } => Self::SetSectionTempo {
                        section: ActionField::encode(section),
                        bpm: ActionField::encode(bpm),
                    },
                    ScoreEdit::SetSectionTimeSignature {
                        section,
                        time_signature,
                    } => Self::SetSectionTimeSignature {
                        section: ActionField::encode(section),
                        time_signature: ActionField::encode(time_signature),
                    },
                    ScoreEdit::SetSectionFeel { section, amount } => Self::SetSectionFeel {
                        section: ActionField::encode(section),
                        amount: ActionField::encode(amount),
                    },
                    ScoreEdit::SetSectionValue {
                        section,
                        address,
                        value,
                    } => Self::SetSectionValue {
                        section: ActionField::encode(section),
                        address: ActionField::encode(address),
                        value: ActionField::encode(value),
                    },
                    ScoreEdit::SetInstanceConductor {
                        instance,
                        conductor,
                    } => Self::SetInstanceConductor {
                        instance: ActionField::encode(instance),
                        conductor: ActionField::encode(conductor),
                    },
                    ScoreEdit::SetInstanceValue {
                        instance,
                        address,
                        value,
                    } => Self::SetInstanceValue {
                        instance: ActionField::encode(instance),
                        address: ActionField::encode(address),
                        value: ActionField::encode(value),
                    },
                    ScoreEdit::SetSectionNodeOverride {
                        section,
                        target,
                        replacement,
                    } => Self::SetSectionNodeOverride {
                        section: ActionField::encode(section),
                        target: ActionField::encode(target),
                        replacement: ActionField::encode(replacement),
                    },
                    ScoreEdit::SetInstanceNodeOverride {
                        instance,
                        target,
                        replacement,
                    } => Self::SetInstanceNodeOverride {
                        instance: ActionField::encode(instance),
                        target: ActionField::encode(target),
                        replacement: ActionField::encode(replacement),
                    },
                    ScoreEdit::CaptureSection { section, at_step } => Self::CaptureSection {
                        section: ActionField::encode(section),
                        at_step: ActionField::encode(at_step),
                    },
                    ScoreEdit::DetachSection { section, at_step } => Self::DetachSection {
                        section: ActionField::encode(section),
                        at_step: ActionField::encode(at_step),
                    },
                    ScoreEdit::OwnSectionBlock { placement } => Self::OwnSectionBlock {
                        placement: ActionField::encode(placement),
                    },
                    ScoreEdit::RevertSectionBlock { placement } => Self::RevertSectionBlock {
                        placement: ActionField::encode(placement),
                    },
                    ScoreEdit::SilenceLane {
                        lane,
                        start_step,
                        length_steps,
                        section,
                        instance,
                    } => Self::SilenceLane {
                        lane: ActionField::encode(lane),
                        start_step: ActionField::encode(start_step),
                        length_steps: ActionField::encode(length_steps),
                        section: ActionField::encode(section),
                        instance: ActionField::encode(instance),
                    },
                    ScoreEdit::UpdatePlacement {
                        placement,
                        node,
                        start_step,
                        length_steps,
                        phase,
                        offset_steps,
                        context,
                        voice,
                    } => Self::UpdatePlacement {
                        placement: ActionField::encode(placement),
                        node: ActionField::encode(node),
                        start_step: ActionField::encode(start_step),
                        length_steps: ActionField::encode(length_steps),
                        phase: ActionField::encode(phase),
                        offset_steps: ActionField::encode(offset_steps),
                        context: ActionField::encode(context),
                        voice: ActionField::encode(voice),
                    },
                    ScoreEdit::SetTempo { bpm } => Self::SetTempo {
                        bpm: ActionField::encode(bpm),
                    },
                    ScoreEdit::SetTimeSignature { time_signature } => Self::SetTimeSignature {
                        time_signature: ActionField::encode(time_signature),
                    },
                    ScoreEdit::SetBars { bars } => Self::SetBars {
                        bars: ActionField::encode(bars),
                    },
                    ScoreEdit::SetKey { root_midi, scale } => Self::SetKey {
                        root_midi: ActionField::encode(root_midi),
                        scale: ActionField::encode(scale),
                    },
                    ScoreEdit::SetTitle { title } => Self::SetTitle {
                        title: ActionField::encode(title),
                    },
                    ScoreEdit::SetTiming {
                        launch,
                        edits,
                        late_tolerance_steps,
                    } => Self::SetTiming {
                        launch: ActionField::encode(launch),
                        edits: ActionField::encode(edits),
                        late_tolerance_steps: ActionField::encode(late_tolerance_steps),
                    },
                    ScoreEdit::SetSongHarmony { node } => Self::SetSongHarmony {
                        node: ActionField::encode(node),
                    },
                    ScoreEdit::SetSongFeel { amount } => Self::SetSongFeel {
                        amount: ActionField::encode(amount),
                    },
                    ScoreEdit::SetEndRule { rule } => Self::SetEndRule {
                        rule: ActionField::encode(rule),
                    },
                    ScoreEdit::AddLaunchable { lane, entry } => Self::AddLaunchable {
                        lane: ActionField::encode(lane),
                        entry: ActionField::encode(entry),
                    },
                    ScoreEdit::DropLaunchable { lane, node } => Self::DropLaunchable {
                        lane: ActionField::encode(lane),
                        node: ActionField::encode(node),
                    },
                    ScoreEdit::Gesture(g) => {
                        return Err(anyhow!(
                            "Interactive score gesture is not a wire action: {g:?}"
                        ))
                    }
                },
                SongOp::Rack(rack) => match rack {
                    RackOp::CreateRack { name, role, sound } => Self::CreateRack {
                        name: ActionField::encode(name),
                        role: ActionField::encode(role),
                        sound: ActionField::encode(sound),
                    },
                    RackOp::SetRackPatch { rack, patch } => Self::SetRackPatch {
                        rack: ActionField::encode(rack),
                        patch: ActionField::encode(patch),
                    },
                    RackOp::AddModule {
                        rack,
                        zone,
                        kind,
                        name,
                    } => Self::RackAddModule {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        kind: ActionField::encode(kind),
                        name: ActionField::encode(name),
                    },
                    RackOp::RemoveModule { rack, zone, module } => Self::RackRemoveModule {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                    },
                    RackOp::RenameModule {
                        rack,
                        zone,
                        module,
                        name,
                    } => Self::RackRenameModule {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                        name: ActionField::encode(name),
                    },
                    RackOp::SetModuleBypass {
                        rack,
                        zone,
                        module,
                        bypassed,
                    } => Self::RackSetModuleBypass {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                        bypassed: ActionField::encode(bypassed),
                    },
                    RackOp::ConnectCable {
                        rack,
                        zone,
                        from_module,
                        to_module,
                        to_port,
                        amount,
                    } => Self::RackConnectCable {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        from_module: ActionField::encode(from_module),
                        to_module: ActionField::encode(to_module),
                        to_port: ActionField::encode(to_port),
                        amount: ActionField::encode(amount),
                    },
                    RackOp::DisconnectCable { rack, zone, cable } => Self::RackDisconnectCable {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        cable: ActionField::encode(cable),
                    },
                    RackOp::PinControl { rack, pin } => Self::RackPinControl {
                        rack: ActionField::encode(rack),
                        pin: ActionField::encode(pin),
                    },
                    RackOp::UnpinControl { rack, index } => Self::RackUnpinControl {
                        rack: ActionField::encode(rack),
                        index: ActionField::encode(index),
                    },
                    RackOp::AddModulator { rack, kind, name } => Self::RackAddModulator {
                        rack: ActionField::encode(rack),
                        kind: ActionField::encode(kind),
                        name: ActionField::encode(name),
                    },
                    RackOp::RemoveModulator { rack, modulator } => Self::RackRemoveModulator {
                        rack: ActionField::encode(rack),
                        modulator: ActionField::encode(modulator),
                    },
                    RackOp::SetModulatorBypass {
                        rack,
                        modulator,
                        bypassed,
                    } => Self::RackSetModulatorBypass {
                        rack: ActionField::encode(rack),
                        modulator: ActionField::encode(modulator),
                        bypassed: ActionField::encode(bypassed),
                    },
                    RackOp::SetModulatorTriggerLane {
                        rack,
                        modulator,
                        lane,
                    } => Self::RackSetModulatorTriggerLane {
                        rack: ActionField::encode(rack),
                        modulator: ActionField::encode(modulator),
                        lane: ActionField::encode(lane),
                    },
                    RackOp::AddModLink {
                        rack,
                        from_mod,
                        target,
                        amount,
                    } => Self::RackAddModLink {
                        rack: ActionField::encode(rack),
                        from_mod: ActionField::encode(from_mod),
                        target: ActionField::encode(target),
                        amount: ActionField::encode(amount),
                    },
                    RackOp::RemoveModLink { rack, link } => Self::RackRemoveModLink {
                        rack: ActionField::encode(rack),
                        link: ActionField::encode(link),
                    },
                    RackOp::LoadPreset { rack, preset } => Self::LoadPreset {
                        rack: ActionField::encode(rack),
                        preset: ActionField::encode(preset),
                    },
                    RackOp::RenameRack { rack, name } => Self::RenameRack {
                        rack: ActionField::encode(rack),
                        name: ActionField::encode(name),
                    },
                    RackOp::DeleteRack { rack } => Self::DeleteRack {
                        rack: ActionField::encode(rack),
                    },
                    RackOp::DeleteDuck { duck } => Self::DeleteDuck {
                        duck: ActionField::encode(duck),
                    },
                    RackOp::UpdateDuck {
                        duck,
                        name,
                        source_lane,
                        target,
                        depth,
                        recovery_ms,
                    } => Self::UpdateDuck {
                        duck: ActionField::encode(duck),
                        name: ActionField::encode(name),
                        source_lane: ActionField::encode(source_lane),
                        target: ActionField::encode(target),
                        depth: ActionField::encode(depth),
                        recovery_ms: ActionField::encode(recovery_ms),
                    },
                    RackOp::AddEffect { rack, kind } => Self::AddEffect {
                        rack: ActionField::encode(rack),
                        kind: ActionField::encode(kind),
                    },
                    RackOp::DeleteEffect { device } => Self::DeleteEffect {
                        device: ActionField::encode(device),
                    },
                    RackOp::MoveEffect {
                        device,
                        rack,
                        position,
                    } => Self::MoveEffect {
                        device: ActionField::encode(device),
                        rack: ActionField::encode(rack),
                        position: ActionField::encode(position),
                    },
                    RackOp::SetEffectBypass { device, bypassed } => Self::SetEffectBypass {
                        device: ActionField::encode(device),
                        bypassed: ActionField::encode(bypassed),
                    },
                    RackOp::RenameEffect { device, name } => Self::RenameEffect {
                        device: ActionField::encode(device),
                        name: ActionField::encode(name),
                    },
                    RackOp::SetRackOutput { rack, output } => Self::SetRackOutput {
                        rack: ActionField::encode(rack),
                        output: ActionField::encode(output),
                    },
                    RackOp::SetRackSend {
                        rack,
                        target,
                        amount,
                    } => Self::SetRackSend {
                        rack: ActionField::encode(rack),
                        target: ActionField::encode(target),
                        amount: ActionField::encode(amount),
                    },
                    RackOp::SetFilterEnvSource { device, node } => Self::SetFilterEnvSource {
                        device: ActionField::encode(device),
                        node: ActionField::encode(node),
                    },
                    RackOp::AddDuck {
                        name,
                        source_lane,
                        target,
                        depth,
                        recovery_ms,
                    } => Self::AddDuck {
                        name: ActionField::encode(name),
                        source_lane: ActionField::encode(source_lane),
                        target: ActionField::encode(target),
                        depth: ActionField::encode(depth),
                        recovery_ms: ActionField::encode(recovery_ms),
                    },
                    RackOp::ZoneAdd {
                        rack,
                        name,
                        midi,
                        sample_path,
                    } => Self::ZoneAdd {
                        rack: ActionField::encode(rack),
                        name: ActionField::encode(name),
                        midi: ActionField::encode(midi),
                        sample_path: ActionField::encode(sample_path),
                    },
                    RackOp::ZoneDuplicate { rack, name } => Self::ZoneDuplicate {
                        rack: ActionField::encode(rack),
                        name: ActionField::encode(name),
                    },
                    RackOp::ZoneRemove { rack } => Self::ZoneRemove {
                        rack: ActionField::encode(rack),
                    },
                    RackOp::ZoneSetSample { rack, path } => Self::ZoneSetSample {
                        rack: ActionField::encode(rack),
                        path: ActionField::encode(path),
                    },
                    RackOp::ZoneLoadPreset { rack, preset } => Self::ZoneLoadPreset {
                        rack: ActionField::encode(rack),
                        preset: ActionField::encode(preset),
                    },
                    RackOp::ZoneRename { rack, name } => Self::ZoneRename {
                        rack: ActionField::encode(rack),
                        name: ActionField::encode(name),
                    },
                    RackOp::ZoneSetRange {
                        rack,
                        low_midi,
                        high_midi,
                        root_midi,
                    } => Self::ZoneSetRange {
                        rack: ActionField::encode(rack),
                        low_midi: ActionField::encode(low_midi),
                        high_midi: ActionField::encode(high_midi),
                        root_midi: ActionField::encode(root_midi),
                    },
                    RackOp::ZoneSetVelocity {
                        rack,
                        low_vel,
                        high_vel,
                    } => Self::ZoneSetVelocity {
                        rack: ActionField::encode(rack),
                        low_vel: ActionField::encode(low_vel),
                        high_vel: ActionField::encode(high_vel),
                    },
                    RackOp::ZoneSetChoke { rack, choke_group } => Self::ZoneSetChoke {
                        rack: ActionField::encode(rack),
                        choke_group: ActionField::encode(choke_group),
                    },
                    RackOp::ZoneImportFolder { rack, folder } => Self::ZoneImportFolder {
                        rack: ActionField::encode(rack),
                        folder: ActionField::encode(folder),
                    },
                    RackOp::SetZoneSwitch {
                        rack,
                        zone,
                        flag: MixFlag::Mute,
                        intent: SwitchIntent::Set(muted),
                    } => Self::RackSetZoneMuted {
                        rack: *rack,
                        zone: *zone,
                        muted: *muted,
                    },
                    RackOp::SetZoneSwitch {
                        rack,
                        zone,
                        flag: MixFlag::Solo,
                        intent: SwitchIntent::Set(solo),
                    } => Self::RackSetZoneSolo {
                        rack: *rack,
                        zone: *zone,
                        solo: *solo,
                    },
                    other => {
                        return Err(anyhow!(
                            "Interactive rack op is not a wire action: {other:?}"
                        ))
                    }
                },
                SongOp::Sample(sample) => match sample {
                    SampleSongOp::SetSamplerRegion {
                        rack,
                        zone,
                        module,
                        sample_start,
                        sample_end,
                        loop_mode,
                        loop_start,
                        loop_end,
                        loop_xfade_ms,
                    } => Self::SetSamplerRegion {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                        sample_start: ActionField::encode(sample_start),
                        sample_end: ActionField::encode(sample_end),
                        loop_mode: ActionField::encode(loop_mode),
                        loop_start: ActionField::encode(loop_start),
                        loop_end: ActionField::encode(loop_end),
                        loop_xfade_ms: ActionField::encode(loop_xfade_ms),
                    },
                    SampleSongOp::SetSamplerSlices {
                        rack,
                        zone,
                        module,
                        slices,
                    } => Self::SetSamplerSlices {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                        slices: ActionField::encode(slices),
                    },
                    SampleSongOp::SliceToRackKit {
                        rack,
                        zone,
                        module,
                        replace_existing,
                        create_node,
                        choke_group,
                        kit_name,
                    } => Self::SliceToRackKit {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                        replace_existing: ActionField::encode(replace_existing),
                        create_node: ActionField::encode(create_node),
                        choke_group: ActionField::encode(choke_group),
                        kit_name: ActionField::encode(kit_name),
                    },
                    SampleSongOp::ProcessSample {
                        rack,
                        zone,
                        module,
                        edit,
                    } => Self::ProcessSample {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                        edit: ActionField::encode(edit),
                    },
                },
                SongOp::Param(param) => match param {
                    ParamOp::SetParam { address, value } => Self::SetParam {
                        address: ActionField::encode(address),
                        value: ActionField::encode(value),
                    },
                    ParamOp::DeleteModulation { modulation } => Self::DeleteModulation {
                        modulation: ActionField::encode(modulation),
                    },
                    ParamOp::AddModulation { name, target, node } => Self::AddModulation {
                        name: ActionField::encode(name),
                        target: ActionField::encode(target),
                        node: ActionField::encode(node),
                    },
                    ParamOp::KeepOverride { lane } => Self::KeepOverride {
                        lane: ActionField::encode(lane),
                    },
                    ParamOp::KeepRange { start_bar, end_bar } => Self::KeepRange {
                        start_bar: ActionField::encode(start_bar),
                        end_bar: ActionField::encode(end_bar),
                    },
                    ParamOp::SetMacro { index, value } => Self::SetMacro {
                        index: ActionField::encode(index),
                        value: ActionField::encode(value),
                    },
                    ParamOp::KeepLiveValue { target, flatten } => Self::KeepLiveValue {
                        target: ActionField::encode(target),
                        flatten: ActionField::encode(flatten),
                    },
                    ParamOp::KeepAllLiveValues { flatten } => Self::KeepAllLiveValues {
                        flatten: ActionField::encode(flatten),
                    },
                    ParamOp::RenameMacro { index, name } => Self::RenameMacro {
                        index: ActionField::encode(index),
                        name: ActionField::encode(name),
                    },
                    ParamOp::BindMacro {
                        index,
                        target,
                        min,
                        max,
                    } => Self::BindMacro {
                        index: ActionField::encode(index),
                        target: ActionField::encode(target),
                        min: ActionField::encode(min),
                        max: ActionField::encode(max),
                    },
                    ParamOp::UnbindMacro { index, binding } => Self::UnbindMacro {
                        index: ActionField::encode(index),
                        binding: ActionField::encode(binding),
                    },
                    ParamOp::ClearMacro { index } => Self::ClearMacro {
                        index: ActionField::encode(index),
                    },
                    ParamOp::Hand(g) => {
                        return Err(anyhow!(
                            "Interactive parameter gesture is not a wire action: {g:?}"
                        ))
                    }
                },
                SongOp::History(HistoryStep::Undo) => Self::Undo,
                SongOp::History(HistoryStep::Redo) => Self::Redo,
            },
            HostOp::Hardware(hw) => match hw {
                HardwareOp::RestartAudio => Self::RestartAudio,
                HardwareOp::RescanAudio => Self::RescanAudio,
                HardwareOp::ToggleAudioRecord => Self::ToggleAudioRecord,
                HardwareOp::StopAudioRecord => Self::StopAudioRecord,
                HardwareOp::CancelAudioRecord => Self::CancelAudioRecord,
                HardwareOp::CycleInputMonitor => Self::CycleInputMonitor,
                HardwareOp::SetMidiProfile { profile } => Self::SetMidiProfile {
                    profile: ActionField::encode(profile),
                },
                HardwareOp::SetMidiPadMode { mode } => Self::SetMidiPadMode {
                    mode: ActionField::encode(mode),
                },
                HardwareOp::SetMidiPickup { enabled } => Self::SetMidiPickup {
                    enabled: ActionField::encode(enabled),
                },
                HardwareOp::ConfigureAudioInput {
                    device,
                    mode,
                    latency_ms,
                    monitor,
                } => Self::ConfigureAudioInput {
                    device: ActionField::encode(device),
                    mode: ActionField::encode(mode),
                    latency_ms: ActionField::encode(latency_ms),
                    monitor: ActionField::encode(monitor),
                },
                HardwareOp::StartAudioRecord(opts) => Self::StartAudioRecord {
                    mode: ActionField::encode(&opts.mode),
                    target: ActionField::encode(&opts.target),
                    place_in_arrange: opts.place_in_arrange,
                    bars: opts.bars,
                    name: opts.name.clone(),
                },
                HardwareOp::Midi(_) => {
                    return Err(anyhow!("Raw MIDI events are not wire JSON actions"))
                }
            },
            HostOp::Session(sess) => match sess {
                SessionOp::ReloadSamples => Self::ReloadSamples,
                SessionOp::ReloadPresets => Self::ReloadPresets,
                SessionOp::LoadGrooveBank { path } => Self::LoadGrooveBank {
                    path: ActionField::encode(path),
                },
                SessionOp::ReloadGrooveBank => Self::ReloadGrooveBank,
                SessionOp::SaveBundle { dir } => Self::SaveBundle {
                    dir: ActionField::encode(dir),
                },
                SessionOp::SavePreset { rack, path } => Self::SavePreset {
                    rack: ActionField::encode(rack),
                    path: ActionField::encode(path),
                },
                SessionOp::Save { path } => Self::Save {
                    path: ActionField::encode(path),
                },
                SessionOp::Open { path } => Self::Load { path: path.clone() },
                SessionOp::ImportExternal { path } => Self::ImportExternal {
                    path: ActionField::encode(path),
                },
                SessionOp::New { title } => Self::New {
                    title: ActionField::encode(title),
                },
                SessionOp::Export { path, bars } => Self::Export {
                    path: ActionField::encode(path),
                    bars: ActionField::encode(bars),
                },
                SessionOp::DiscardTake => Self::DiscardTake,
                SessionOp::SaveTake { path } => Self::SaveTake {
                    path: ActionField::encode(path),
                },
                SessionOp::LoadTake { path } => Self::LoadTake {
                    path: ActionField::encode(path),
                },
                SessionOp::WriteSampleRiffMetadata { rack, zone, module } => {
                    Self::WriteSampleRiffMetadata {
                        rack: ActionField::encode(rack),
                        zone: ActionField::encode(zone),
                        module: ActionField::encode(module),
                    }
                }
                SessionOp::Bounce {
                    scope,
                    name,
                    create_lane,
                    target,
                } => Self::Bounce {
                    scope: ActionField::encode(scope),
                    name: ActionField::encode(name),
                    create_lane: ActionField::encode(create_lane),
                    target: ActionField::encode(target),
                },
                other => {
                    return Err(anyhow!(
                        "Internal session op is not a wire JSON action: {other:?}"
                    ))
                }
            },
        })
    }
}

/// Parse a wire JSON [`HostOp`] string through [`ActionDto`].
pub fn parse_action_json(json: &str) -> Result<HostOp> {
    let dto: ActionDto = serde_json::from_str(json)?;
    HostOp::try_from(dto)
}

/// Serialize a [`HostOp`] to wire JSON through [`ActionDto`].
pub fn serialize_action_json(action: &HostOp) -> Result<String> {
    let dto = ActionDto::try_from(action)?;
    Ok(serde_json::to_string(&dto)?)
}

/// Parse a wire JSON [`KeySequence`] string through [`KeySequenceDto`].
pub fn parse_key_sequence_json(json: &str) -> Result<KeySequence> {
    let dto: KeySequenceDto = serde_json::from_str(json).map_err(|e| anyhow!("{e}"))?;
    Ok(dto.0)
}

/// `#[serde(with)]` adapter for [`HostOp`].
pub mod action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        action: &HostOp,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        ActionDto::try_from(action)
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<HostOp, D::Error> {
        let dto = ActionDto::deserialize(deserializer)?;
        HostOp::try_from(dto).map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `Option<HostOp>`.
pub mod opt_action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        action: &Option<HostOp>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let dto = action
            .as_ref()
            .map(ActionDto::try_from)
            .transpose()
            .map_err(serde::ser::Error::custom)?;
        dto.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<HostOp>, D::Error> {
        let opt = Option::<ActionDto>::deserialize(deserializer)?;
        opt.map(HostOp::try_from)
            .transpose()
            .map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `Vec<HostOp>`.
pub mod vec_action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        actions: &[HostOp],
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let dtos: Vec<ActionDto> = actions
            .iter()
            .map(ActionDto::try_from)
            .collect::<Result<_>>()
            .map_err(serde::ser::Error::custom)?;
        dtos.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Vec<HostOp>, D::Error> {
        let dtos = Vec::<ActionDto>::deserialize(deserializer)?;
        dtos.into_iter()
            .map(HostOp::try_from)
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
        let actions: Vec<HostOp> = vec![
            HostOp::GetState,
            HostOp::Inspect { node: None },
            HostOp::Inspect { node: Some(5) },
            HostOp::InspectAssets,
            RackOp::AddEffect {
                rack: RackRef::Master,
                kind: EffectKindTag::Drive,
            }
            .into(),
            ViewOp::SelectEffect { device: 42 }.into(),
            ViewOp::SelectLane { lane: 7 }.into(),
            ViewOp::SelectNode { node: 3 }.into(),
            ParamOp::KeepOverride { lane: None }.into(),
            ParamOp::KeepOverride { lane: Some(3) }.into(),
            ParamOp::KeepLiveValue {
                target: ParamRef::Macro { index: 0 },
                flatten: false,
            }
            .into(),
            ParamOp::KeepLiveValue {
                target: ParamRef::Song {
                    slot: ConductorSlotParam::Tempo,
                },
                flatten: true,
            }
            .into(),
            ParamOp::KeepAllLiveValues { flatten: false }.into(),
            ParamOp::KeepAllLiveValues { flatten: true }.into(),
            LiveOp::JumpSection {
                section: 11,
                at: None,
            }
            .into(),
            LiveOp::JumpSection {
                section: 11,
                at: Some(Boundary::Bar),
            }
            .into(),
            RackOp::SetFilterEnvSource {
                device: 9,
                node: Some(3),
            }
            .into(),
            RackOp::SetFilterEnvSource {
                device: 9,
                node: None,
            }
            .into(),
            MaterialEdit::DeleteNode { node: 2 }.into(),
            ScoreEdit::DeleteLane { lane: 4 }.into(),
            ScoreEdit::DeletePlacement { placement: 5 }.into(),
            ScoreEdit::DeleteSection { section: 6 }.into(),
            ParamOp::DeleteModulation { modulation: 7 }.into(),
            RackOp::DeleteDuck { duck: 8 }.into(),
            ScoreEdit::UpdateLane {
                lane: 1,
                rack: Some(3),
                voice: Some(VoiceSlots {
                    transpose: Some(-12),
                    dynamics: Some(0.85),
                    feel: Some(0.15),
                }),
            }
            .into(),
            RackOp::UpdateDuck {
                duck: 4,
                name: Some("Pump".into()),
                source_lane: Some(2),
                target: Some(RackRef::Rack(1)),
                depth: Some(0.7),
                recovery_ms: Some(180.0),
            }
            .into(),
            ScoreEdit::SetTempo { bpm: 124.5 }.into(),
            ScoreEdit::SetBars { bars: 32 }.into(),
            ScoreEdit::SetKey {
                root_midi: 60,
                scale: vec![0, 2, 4, 5, 7, 9, 11],
            }
            .into(),
            ScoreEdit::SetTitle {
                title: "Night Drive".into(),
            }
            .into(),
            ScoreEdit::SetTiming {
                launch: Some(Boundary::Bars { count: 2 }),
                edits: Some(EditTiming::Launch),
                late_tolerance_steps: Some(3),
            }
            .into(),
            MaterialEdit::SetValueMode {
                node: 7,
                mode: ValueMode::Hold,
            }
            .into(),
            MaterialEdit::ResizeNode { node: 1, length: 8 }.into(),
            MaterialEdit::SetNodeBypass {
                node: 5,
                bypassed: true,
            }
            .into(),
            MaterialEdit::Wrap {
                site: ChainSite::Placement(10),
                transform: TransformOp::Transpose { semitones: 5 },
                side: Vec::new(),
                name: None,
            }
            .into(),
            MaterialEdit::Unwrap {
                site: ChainSite::Placement(10),
                stage: 12,
            }
            .into(),
            MaterialEdit::ReorderChain {
                site: ChainSite::Placement(10),
                stage: 12,
                direction: -1,
            }
            .into(),
            ScoreEdit::SetSectionTempo {
                section: 11,
                bpm: Some(132.0),
            }
            .into(),
            ScoreEdit::SetTimeSignature {
                time_signature: cadence_core::music::TimeSignature::new(7, 8).unwrap(),
            }
            .into(),
            ScoreEdit::SetSectionTimeSignature {
                section: 11,
                time_signature: Some(cadence_core::music::TimeSignature::new(6, 8).unwrap()),
            }
            .into(),
            ScoreEdit::SetSectionFeel {
                section: 11,
                amount: Some(0.0),
            }
            .into(),
            ScoreEdit::SetSectionValue {
                section: 11,
                address: ParamRef::Macro { index: 1 },
                value: Some(0.75),
            }
            .into(),
            ScoreEdit::SetInstanceConductor {
                instance: 20,
                conductor: ConductorSlots {
                    tempo: Some(128.0),
                    key: None,
                    harmony: None,
                    feel: Some(0.25),
                    time_signature: None,
                },
            }
            .into(),
            ScoreEdit::SetInstanceValue {
                instance: 20,
                address: ParamRef::Macro { index: 2 },
                value: None,
            }
            .into(),
            ScoreEdit::SetSectionNodeOverride {
                section: 11,
                target: 1,
                replacement: Some(2),
            }
            .into(),
            ScoreEdit::SetInstanceNodeOverride {
                instance: 20,
                target: 1,
                replacement: None,
            }
            .into(),
            HardwareOp::SetMidiProfile {
                profile: "minilab3_daw".into(),
            }
            .into(),
            HardwareOp::SetMidiPadMode {
                mode: MidiPadMode::Sections,
            }
            .into(),
            HardwareOp::SetMidiPickup { enabled: false }.into(),
            HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Unchanged,
                mode: Some(AudioInputMode::MonoLeft),
                latency_ms: Some(-4.5),
                monitor: Some(InputMonitorMode::Auto),
            }
            .into(),
            HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Disabled,
                mode: None,
                latency_ms: None,
                monitor: None,
            }
            .into(),
            HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Named("USB Audio".into()),
                mode: Some(AudioInputMode::Stereo),
                latency_ms: Some(0.0),
                monitor: Some(InputMonitorMode::On),
            }
            .into(),
            RackOp::CreateRack {
                name: "PresetKit".into(),
                role: RackRole::Voice,
                sound: Some(SoundChoice::Preset("tr-808".into())),
            }
            .into(),
            SessionOp::ReloadPresets.into(),
            SessionOp::LoadGrooveBank {
                path: PathBuf::from("presets/filter_grooves.json"),
            }
            .into(),
            SessionOp::ReloadGrooveBank.into(),
            SessionOp::SaveBundle {
                dir: PathBuf::from("out/bundle"),
            }
            .into(),
            SessionOp::SavePreset {
                rack: 1,
                path: PathBuf::from("presets/lead.json"),
            }
            .into(),
        ];

        for action in actions {
            let json = serde_json::to_string(&ActionDto::try_from(&action).unwrap()).unwrap();
            let round_trip = parse_action_json(&json).unwrap();
            assert_eq!(
                serialize_action_json(&action).unwrap(),
                serialize_action_json(&round_trip).unwrap(),
                "JSON round-trip mismatch for {json}"
            );
        }

        // Verify read-only query ops decode & serialize directly through wire JSON.
        assert!(matches!(
            parse_action_json(r#"{"op":"get_state"}"#).unwrap(),
            HostOp::GetState
        ));
        assert_eq!(
            serialize_action_json(&HostOp::GetState).unwrap(),
            r#"{"op":"get_state"}"#
        );
        assert!(matches!(
            parse_action_json(r#"{"op":"inspect"}"#).unwrap(),
            HostOp::Inspect { node: None }
        ));
        assert!(matches!(
            parse_action_json(r#"{"op":"inspect","node":7}"#).unwrap(),
            HostOp::Inspect { node: Some(7) }
        ));
        assert_eq!(
            serialize_action_json(&HostOp::Inspect { node: Some(7) }).unwrap(),
            r#"{"op":"inspect","node":7}"#
        );
        assert!(matches!(
            parse_action_json(r#"{"op":"inspect_assets"}"#).unwrap(),
            HostOp::InspectAssets
        ));
        assert_eq!(
            serialize_action_json(&HostOp::InspectAssets).unwrap(),
            r#"{"op":"inspect_assets"}"#
        );

        // Verify tri-state JSON semantics for `ConfigureAudioInput::device`.
        let omitted = parse_action_json(r#"{"op":"configure_audio_input"}"#).unwrap();
        assert!(matches!(
            omitted,
            HostOp::Hardware(HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Unchanged,
                ..
            })
        ));
        let explicit_null =
            parse_action_json(r#"{"op":"configure_audio_input","device":null}"#).unwrap();
        assert!(matches!(
            explicit_null,
            HostOp::Hardware(HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Disabled,
                ..
            })
        ));
        let explicit_name =
            parse_action_json(r#"{"op":"configure_audio_input","device":"Mic 1"}"#).unwrap();
        assert!(matches!(
            explicit_name,
            HostOp::Hardware(HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Named(ref s),
                ..
            }) if s == "Mic 1"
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
            HostOp::Song(SongOp::Score(ScoreEdit::PlacedLane {
                sound: PlacedSound::New(_),
                voice,
                ..
            })) if voice == VoiceSlots::default()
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
            Some(HostOp::Song(SongOp::Score(ScoreEdit::PlacedLane {
                sound: PlacedSound::Rack(5),
                ..
            })))
        ));

        let req_wrap: HostRequest = serde_json::from_str(
            r#"{"id":"w","action":{"op":"wrap","site":{"node":12},
                "transform":{"op":"chance","probability":0.5,"seed":7}}}"#,
        )
        .unwrap();
        assert!(matches!(
            req_wrap.action,
            Some(HostOp::Song(SongOp::Material(MaterialEdit::Wrap {
                site: ChainSite::Node(12),
                transform: TransformOp::Chance { seed: 7, .. },
                ..
            })))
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
