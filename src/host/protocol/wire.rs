//! Strict wire JSON DTOs for `--script`, `--stdio`, `--ctl`, `--key-script`, and `cadence mcp`.
//!
//! All serialization and deserialization of [`Action`], [`KeySequence`], and selection enums
//! lives strictly in the host protocol layer (reusing [`cadence_formats::dto`] for core domain
//! payloads) so `cadence-app` and `cadence-core` remain 100% free of `serde`.
use anyhow::{anyhow, bail, Result};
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
use cadence_core::store::Destination;
use cadence_core::wav::{WavDepth, WavFormat};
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

fn default_true() -> bool {
    true
}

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
        #[serde(default)]
        replace: bool,
    },
    SavePreset {
        rack: Id,
        path: PathBuf,
        #[serde(default)]
        replace: bool,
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
    PauseAndFade,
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
        #[serde(default)]
        replace: bool,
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
        replace: bool,
        #[serde(default)]
        bars: Option<u32>,
        #[serde(default)]
        depth: ChoiceDto<WavDepth>,
        #[serde(default = "default_true")]
        dither: bool,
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
        #[serde(default)]
        replace: bool,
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

impl From<&Action> for ActionDto {
    fn from(a: &Action) -> Self {
        match a {
            Action::GetState => Self::GetState,
            Action::SetArrangeView { view } => Self::SetArrangeView {
                view: ArrangeViewDto::from(*view),
            },
            Action::SelectArrangementEvent { event } => Self::SelectArrangementEvent {
                event: EventKeyDto::from(*event),
            },
            Action::InspectArrangementEvent { event } => Self::InspectArrangementEvent {
                event: event.map(EventKeyDto::from),
            },
            Action::InspectAssets => Self::InspectAssets,
            Action::ReloadSamples => Self::ReloadSamples,
            Action::ReloadPresets => Self::ReloadPresets,
            Action::LoadGrooveBank { path } => Self::LoadGrooveBank { path: path.clone() },
            Action::ReloadGrooveBank => Self::ReloadGrooveBank,
            Action::SaveBundle { to } => Self::SaveBundle {
                dir: to.path().into(),
                replace: to.replaces(),
            },
            Action::SavePreset { rack, to } => Self::SavePreset {
                rack: *rack,
                path: to.path().into(),
                replace: to.replaces(),
            },
            Action::Inspect { node } => Self::Inspect { node: *node },
            Action::Edit { edit } => Self::Edit {
                edit: EditDto::from(edit),
            },
            Action::Transaction { edits } => Self::Transaction {
                edits: edits.iter().map(EditDto::from).collect(),
            },
            Action::CreateNode { name, body } => Self::CreateNode {
                name: name.clone(),
                body: NodeBodyDto::from(body),
            },
            Action::RenameNode { node, name } => Self::RenameNode {
                node: *node,
                name: name.clone(),
            },
            Action::DeleteNode { node } => Self::DeleteNode { node: *node },
            Action::ResizeNode { node, length } => Self::ResizeNode {
                node: *node,
                length: *length,
            },
            Action::SetNodeBypass { node, bypassed } => Self::SetNodeBypass {
                node: *node,
                bypassed: *bypassed,
            },
            Action::SetNote { node, step, events } => Self::SetNote {
                node: *node,
                step: *step,
                events: events.iter().map(NoteEventDto::from).collect(),
            },
            Action::SetRhythm { node, step, active } => Self::SetRhythm {
                node: *node,
                step: *step,
                active: *active,
            },
            Action::SetValue { node, step, value } => Self::SetValue {
                node: *node,
                step: *step,
                value: *value,
            },
            Action::SetValueMode { node, mode } => Self::SetValueMode {
                node: *node,
                mode: ChoiceDto(*mode),
            },
            Action::VaryNode { base, name } => Self::VaryNode {
                base: *base,
                name: name.clone(),
            },
            Action::DetachNode { node, name } => Self::DetachNode {
                node: *node,
                name: name.clone(),
            },
            Action::SetVariationStep { node, step, events } => Self::SetVariationStep {
                node: *node,
                step: *step,
                events: events
                    .as_ref()
                    .map(|evs| evs.iter().map(NoteEventDto::from).collect()),
            },
            Action::ForkNode { source, name } => Self::ForkNode {
                source: *source,
                name: name.clone(),
            },
            Action::FreezeNode {
                source,
                name,
                start,
                length,
            } => Self::FreezeNode {
                source: *source,
                name: name.clone(),
                start: *start,
                length: *length,
            },
            Action::ExtractRhythm { source, name } => Self::ExtractRhythm {
                source: *source,
                name: name.clone(),
            },
            Action::ExtractContour { source, name } => Self::ExtractContour {
                source: *source,
                name: name.clone(),
            },
            Action::Wrap {
                site,
                transform,
                side,
                name,
            } => Self::Wrap {
                site: ChainSiteDto::from(*site),
                transform: TransformOpDto::from(transform),
                side: side.clone(),
                name: name.clone(),
            },
            Action::Unwrap { site, stage } => Self::Unwrap {
                site: ChainSiteDto::from(*site),
                stage: *stage,
            },
            Action::ReorderChain {
                site,
                stage,
                direction,
            } => Self::ReorderChain {
                site: ChainSiteDto::from(*site),
                stage: *stage,
                direction: *direction,
            },
            Action::CreateRack { name, role, sound } => Self::CreateRack {
                name: name.clone(),
                role: ChoiceDto(*role),
                sound: sound.as_ref().map(SoundChoiceDto::from),
            },
            Action::CreateLane { name, rack } => Self::CreateLane {
                name: name.clone(),
                rack: *rack,
            },
            Action::UpdateLane { lane, rack, voice } => Self::UpdateLane {
                lane: *lane,
                rack: *rack,
                voice: voice.map(VoiceSlotsDto::from),
            },
            Action::PlacedLane {
                name,
                sound,
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            } => Self::PlacedLane {
                name: name.clone(),
                sound: PlacedSoundDto::from(sound),
                length_steps: *length_steps,
                events: events.iter().map(NoteEventDto::from).collect(),
                start_step: *start_step,
                duration_steps: *duration_steps,
                phase: ChoiceDto(*phase),
                voice: VoiceSlotsDto::from(*voice),
            },
            Action::PlaceNode {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => Self::PlaceNode {
                lane: *lane,
                node: *node,
                start_step: *start_step,
                length_steps: *length_steps,
                phase: ChoiceDto(*phase),
                offset_steps: *offset_steps,
                context: ContextModeDto::from(*context),
                voice: VoiceSlotsDto::from(*voice),
            },
            Action::SetException {
                placement,
                step,
                events,
            } => Self::SetException {
                placement: *placement,
                step: *step,
                events: events
                    .as_ref()
                    .map(|evs| evs.iter().map(NoteEventDto::from).collect()),
            },
            Action::SelectNode { node } => Self::SelectNode { node: *node },
            Action::SelectLane { lane } => Self::SelectLane { lane: *lane },
            Action::SelectPlacement { placement } => Self::SelectPlacement {
                placement: *placement,
            },
            Action::SelectRack { rack } => Self::SelectRack {
                rack: RackRefDto::from(*rack),
            },
            Action::SelectEffect { device } => Self::SelectEffect { device: *device },
            Action::SetParam { address, value } => Self::SetParam {
                address: ParamRefDto::from(*address),
                value: *value,
            },
            Action::SetRackPatch { rack, patch } => Self::SetRackPatch {
                rack: *rack,
                patch: RackPatchDto::from(patch),
            },
            Action::RackAddModule {
                rack,
                zone,
                kind,
                name,
            } => Self::RackAddModule {
                rack: *rack,
                zone: *zone,
                kind: ChoiceDto(*kind),
                name: name.clone(),
            },
            Action::RackRemoveModule { rack, zone, module } => Self::RackRemoveModule {
                rack: *rack,
                zone: *zone,
                module: *module,
            },
            Action::RackRenameModule {
                rack,
                zone,
                module,
                name,
            } => Self::RackRenameModule {
                rack: *rack,
                zone: *zone,
                module: *module,
                name: name.clone(),
            },
            Action::RackSetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => Self::RackSetModuleBypass {
                rack: *rack,
                zone: *zone,
                module: *module,
                bypassed: *bypassed,
            },
            Action::RackSetZoneMuted { rack, zone, muted } => Self::RackSetZoneMuted {
                rack: *rack,
                zone: *zone,
                muted: *muted,
            },
            Action::RackSetZoneSolo { rack, zone, solo } => Self::RackSetZoneSolo {
                rack: *rack,
                zone: *zone,
                solo: *solo,
            },
            Action::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => Self::RackConnectCable {
                rack: *rack,
                zone: *zone,
                from_module: *from_module,
                to_module: *to_module,
                to_port: ChoiceDto(*to_port),
                amount: *amount,
            },
            Action::RackDisconnectCable { rack, zone, cable } => Self::RackDisconnectCable {
                rack: *rack,
                zone: *zone,
                cable: *cable,
            },
            Action::RackPinControl { rack, pin } => Self::RackPinControl {
                rack: *rack,
                pin: PanelPinDto::from(pin),
            },
            Action::RackUnpinControl { rack, index } => Self::RackUnpinControl {
                rack: *rack,
                index: *index,
            },
            Action::RackAddModulator { rack, kind, name } => Self::RackAddModulator {
                rack: RackRefDto::from(*rack),
                kind: ChoiceDto(*kind),
                name: name.clone(),
            },
            Action::RackRemoveModulator { rack, modulator } => Self::RackRemoveModulator {
                rack: RackRefDto::from(*rack),
                modulator: *modulator,
            },
            Action::RackSetModulatorBypass {
                rack,
                modulator,
                bypassed,
            } => Self::RackSetModulatorBypass {
                rack: RackRefDto::from(*rack),
                modulator: *modulator,
                bypassed: *bypassed,
            },
            Action::RackSetModulatorTriggerLane {
                rack,
                modulator,
                lane,
            } => Self::RackSetModulatorTriggerLane {
                rack: RackRefDto::from(*rack),
                modulator: *modulator,
                lane: *lane,
            },
            Action::RackAddModLink {
                rack,
                from_mod,
                target,
                amount,
            } => Self::RackAddModLink {
                rack: RackRefDto::from(*rack),
                from_mod: *from_mod,
                target: RackModTargetDto::from(*target),
                amount: *amount,
            },
            Action::RackRemoveModLink { rack, link } => Self::RackRemoveModLink {
                rack: RackRefDto::from(*rack),
                link: *link,
            },
            Action::LoadPreset { rack, preset } => Self::LoadPreset {
                rack: *rack,
                preset: preset.clone(),
            },
            Action::RenameRack { rack, name } => Self::RenameRack {
                rack: *rack,
                name: name.clone(),
            },
            Action::RenameLane { lane, name } => Self::RenameLane {
                lane: *lane,
                name: name.clone(),
            },
            Action::ReorderLane { lane, target_index } => Self::ReorderLane {
                lane: *lane,
                target_index: *target_index,
            },
            Action::DeleteRack { rack } => Self::DeleteRack { rack: *rack },
            Action::DeleteLane { lane } => Self::DeleteLane { lane: *lane },
            Action::DeletePlacement { placement } => Self::DeletePlacement {
                placement: *placement,
            },
            Action::DeleteSection { section } => Self::DeleteSection { section: *section },
            Action::DeleteModulation { modulation } => Self::DeleteModulation {
                modulation: *modulation,
            },
            Action::DeleteDuck { duck } => Self::DeleteDuck { duck: *duck },
            Action::UpdateDuck {
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => Self::UpdateDuck {
                duck: *duck,
                name: name.clone(),
                source_lane: *source_lane,
                target: target.map(RackRefDto::from),
                depth: *depth,
                recovery_ms: *recovery_ms,
            },
            Action::AddEffect { rack, kind } => Self::AddEffect {
                rack: RackRefDto::from(*rack),
                kind: kind.clone(),
            },
            Action::DeleteEffect { device } => Self::DeleteEffect { device: *device },
            Action::MoveEffect {
                device,
                rack,
                position,
            } => Self::MoveEffect {
                device: *device,
                rack: RackRefDto::from(*rack),
                position: *position,
            },
            Action::SetEffectBypass { device, bypassed } => Self::SetEffectBypass {
                device: *device,
                bypassed: *bypassed,
            },
            Action::RenameEffect { device, name } => Self::RenameEffect {
                device: *device,
                name: name.clone(),
            },
            Action::SetLaneMuted { lane, muted } => Self::SetLaneMuted {
                lane: *lane,
                muted: *muted,
            },
            Action::SetLaneSolo { lane, solo } => Self::SetLaneSolo {
                lane: *lane,
                solo: *solo,
            },
            Action::SetRackMuted { rack, muted } => Self::SetRackMuted {
                rack: RackRefDto::from(*rack),
                muted: *muted,
            },
            Action::SetRackSolo { rack, solo } => Self::SetRackSolo {
                rack: RackRefDto::from(*rack),
                solo: *solo,
            },
            Action::SetRackOutput { rack, output } => Self::SetRackOutput {
                rack: *rack,
                output: RackRefDto::from(*output),
            },
            Action::SetRackSend {
                rack,
                target,
                amount,
            } => Self::SetRackSend {
                rack: *rack,
                target: *target,
                amount: *amount,
            },
            Action::CreateSection {
                name,
                start_step,
                length_steps,
            } => Self::CreateSection {
                name: name.clone(),
                start_step: *start_step,
                length_steps: *length_steps,
            },
            Action::PlaceSection {
                section,
                start_step,
            } => Self::PlaceSection {
                section: *section,
                start_step: *start_step,
            },
            Action::UnplaceSection { instance } => Self::UnplaceSection {
                instance: *instance,
            },
            Action::MoveSectionInstance {
                instance,
                start_step,
            } => Self::MoveSectionInstance {
                instance: *instance,
                start_step: *start_step,
            },
            Action::RenameSection { section, name } => Self::RenameSection {
                section: *section,
                name: name.clone(),
            },
            Action::ResizeSection {
                section,
                length_steps,
            } => Self::ResizeSection {
                section: *section,
                length_steps: *length_steps,
            },
            Action::SetSectionKey { section, key } => Self::SetSectionKey {
                section: *section,
                key: key.as_ref().map(KeyDto::from),
            },
            Action::SetSectionHarmony { section, harmony } => Self::SetSectionHarmony {
                section: *section,
                harmony: *harmony,
            },
            Action::SetSectionTempo { section, bpm } => Self::SetSectionTempo {
                section: *section,
                bpm: *bpm,
            },
            Action::SetSectionTimeSignature {
                section,
                time_signature,
            } => Self::SetSectionTimeSignature {
                section: *section,
                time_signature: time_signature.map(TimeSignatureDto::from),
            },
            Action::SetSectionFeel { section, amount } => Self::SetSectionFeel {
                section: *section,
                amount: *amount,
            },
            Action::SetSectionValue {
                section,
                address,
                value,
            } => Self::SetSectionValue {
                section: *section,
                address: ParamRefDto::from(*address),
                value: *value,
            },
            Action::SetInstanceConductor {
                instance,
                conductor,
            } => Self::SetInstanceConductor {
                instance: *instance,
                conductor: ConductorSlotsDto::from(conductor),
            },
            Action::SetInstanceValue {
                instance,
                address,
                value,
            } => Self::SetInstanceValue {
                instance: *instance,
                address: ParamRefDto::from(*address),
                value: *value,
            },
            Action::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => Self::SetSectionNodeOverride {
                section: *section,
                target: *target,
                replacement: *replacement,
            },
            Action::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => Self::SetInstanceNodeOverride {
                instance: *instance,
                target: *target,
                replacement: *replacement,
            },
            Action::CaptureSection { section, at_step } => Self::CaptureSection {
                section: *section,
                at_step: *at_step,
            },
            Action::DetachSection { section, at_step } => Self::DetachSection {
                section: *section,
                at_step: *at_step,
            },
            Action::OwnSectionBlock { placement } => Self::OwnSectionBlock {
                placement: *placement,
            },
            Action::RevertSectionBlock { placement } => Self::RevertSectionBlock {
                placement: *placement,
            },
            Action::OpenLocalScope { placement } => Self::OpenLocalScope {
                placement: *placement,
            },
            Action::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            } => Self::SilenceLane {
                lane: *lane,
                start_step: *start_step,
                length_steps: *length_steps,
                section: *section,
                instance: *instance,
            },
            Action::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => Self::UpdatePlacement {
                placement: *placement,
                node: *node,
                start_step: *start_step,
                length_steps: *length_steps,
                phase: phase.map(ChoiceDto),
                offset_steps: *offset_steps,
                context: context.map(ContextModeDto::from),
                voice: voice.map(VoiceSlotsDto::from),
            },
            Action::SetTempo { bpm } => Self::SetTempo { bpm: *bpm },
            Action::SetTimeSignature { time_signature } => Self::SetTimeSignature {
                time_signature: TimeSignatureDto::from(*time_signature),
            },
            Action::SetBars { bars } => Self::SetBars { bars: *bars },
            Action::SetKey { root_midi, scale } => Self::SetKey {
                root_midi: *root_midi,
                scale: scale.clone(),
            },
            Action::SetTitle { title } => Self::SetTitle {
                title: title.clone(),
            },
            Action::SetTiming {
                launch,
                edits,
                late_tolerance_steps,
            } => Self::SetTiming {
                launch: launch.map(BoundaryDto::from),
                edits: edits.map(EditTimingDto::from),
                late_tolerance_steps: *late_tolerance_steps,
            },
            Action::SetFilterEnvSource { device, node } => Self::SetFilterEnvSource {
                device: *device,
                node: *node,
            },
            Action::SetSongHarmony { node } => Self::SetSongHarmony { node: *node },
            Action::SetSongFeel { amount } => Self::SetSongFeel { amount: *amount },
            Action::SetEndRule { rule } => Self::SetEndRule {
                rule: ChoiceDto(*rule),
            },
            Action::ToggleLoop => Self::ToggleLoop,
            Action::DisableLoop => Self::DisableLoop,
            Action::ClearLoop => Self::ClearLoop,
            Action::SetLoopRegion {
                start_step,
                length_steps,
            } => Self::SetLoopRegion {
                start_step: *start_step,
                length_steps: *length_steps,
            },
            Action::LoopSection { section } => Self::LoopSection { section: *section },
            Action::AddModulation { name, target, node } => Self::AddModulation {
                name: name.clone(),
                target: ParamRefDto::from(*target),
                node: *node,
            },
            Action::AddDuck {
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => Self::AddDuck {
                name: name.clone(),
                source_lane: *source_lane,
                target: RackRefDto::from(*target),
                depth: *depth,
                recovery_ms: *recovery_ms,
            },
            Action::ClearMeters { rack } => Self::ClearMeters {
                rack: rack.map(RackRefDto::from),
            },
            Action::Audition { node, length } => Self::Audition {
                node: *node,
                length: *length,
            },
            Action::StopAudition => Self::StopAudition,
            Action::Play { playing } => Self::Play { playing: *playing },
            Action::Stop => Self::Stop,
            Action::PauseAndFade => Self::PauseAndFade,
            Action::AudioPanic => Self::AudioPanic,
            Action::RestartAudio => Self::RestartAudio,
            Action::RescanAudio => Self::RescanAudio,
            Action::RestartLoop => Self::RestartLoop,
            Action::CueSelection { play } => Self::CueSelection { play: *play },
            Action::CueSong { step, play } => Self::CueSong {
                step: *step,
                play: *play,
            },
            Action::SetMonitor { visible } => Self::SetMonitor { visible: *visible },
            Action::SetFollow { enabled } => Self::SetFollow { enabled: *enabled },
            Action::ToggleFollow => Self::ToggleFollow,
            Action::SetDeck { visible } => Self::SetDeck { visible: *visible },
            Action::PinDeck { pinned } => Self::PinDeck { pinned: *pinned },
            Action::CueBar { bar } => Self::CueBar { bar: *bar },
            Action::Undo => Self::Undo,
            Action::Redo => Self::Redo,
            Action::Save { to } => Self::Save {
                path: to.path().into(),
                replace: to.replaces(),
            },
            Action::Load { path } => Self::Load { path: path.clone() },
            Action::ImportExternal { path } => Self::ImportExternal { path: path.clone() },
            Action::New { title } => Self::New {
                title: title.clone(),
            },
            Action::Export { to, bars, format } => Self::Export {
                path: to.path().into(),
                replace: to.replaces(),
                bars: *bars,
                depth: format.depth().into(),
                dither: *format != WavFormat::Pcm16 { dither: false },
            },
            Action::AddLaunchable { lane, entry } => Self::AddLaunchable {
                lane: *lane,
                entry: LaunchableDto::from(*entry),
            },
            Action::DropLaunchable { lane, node } => Self::DropLaunchable {
                lane: *lane,
                node: *node,
            },
            Action::Launch { lane, entry, at } => Self::Launch {
                lane: *lane,
                entry: LaunchableDto::from(*entry),
                at: at.map(BoundaryDto::from),
            },
            Action::Release { lane, at } => Self::Release {
                lane: *lane,
                at: at.map(BoundaryDto::from),
            },
            Action::ReleaseAll { at } => Self::ReleaseAll {
                at: at.map(BoundaryDto::from),
            },
            Action::ToggleLane { lane, at } => Self::ToggleLane {
                lane: *lane,
                at: at.map(BoundaryDto::from),
            },
            Action::CancelPending { all } => Self::CancelPending { all: *all },
            Action::Advance { steps } => Self::Advance { steps: *steps },
            Action::SetTakeArmed { armed } => Self::SetTakeArmed { armed: *armed },
            Action::ToggleTakeArmed => Self::ToggleTakeArmed,
            Action::DiscardTake => Self::DiscardTake,
            Action::SaveTake { to } => Self::SaveTake {
                path: to.as_ref().map(|to| to.path().into()),
                replace: to.as_ref().is_some_and(Destination::replaces),
            },
            Action::LoadTake { path } => Self::LoadTake { path: path.clone() },
            Action::KeepOverride { lane } => Self::KeepOverride { lane: *lane },
            Action::JumpSection { section, at } => Self::JumpSection {
                section: *section,
                at: at.map(BoundaryDto::from),
            },
            Action::KeepRange { start_bar, end_bar } => Self::KeepRange {
                start_bar: *start_bar,
                end_bar: *end_bar,
            },
            Action::Stage => Self::Stage,
            Action::FinishStaging { choice } => Self::FinishStaging {
                choice: StageChoiceDto::from(choice.clone()),
            },
            Action::ZoneSelect { rack, zone } => Self::ZoneSelect {
                rack: *rack,
                zone: zone.clone(),
            },
            Action::ZoneStep { rack, delta } => Self::ZoneStep {
                rack: *rack,
                delta: *delta,
            },
            Action::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            } => Self::ZoneAdd {
                rack: *rack,
                name: name.clone(),
                midi: *midi,
                sample_path: sample_path.clone(),
            },
            Action::ZoneDuplicate { rack, name } => Self::ZoneDuplicate {
                rack: *rack,
                name: name.clone(),
            },
            Action::ZoneRemove { rack } => Self::ZoneRemove { rack: *rack },
            Action::ZoneSetSample { rack, path } => Self::ZoneSetSample {
                rack: *rack,
                path: path.clone(),
            },
            Action::ZoneLoadPreset { rack, preset } => Self::ZoneLoadPreset {
                rack: *rack,
                preset: preset.clone(),
            },
            Action::ZoneRename { rack, name } => Self::ZoneRename {
                rack: *rack,
                name: name.clone(),
            },
            Action::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            } => Self::ZoneSetRange {
                rack: *rack,
                low_midi: *low_midi,
                high_midi: *high_midi,
                root_midi: *root_midi,
            },
            Action::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            } => Self::ZoneSetVelocity {
                rack: *rack,
                low_vel: *low_vel,
                high_vel: *high_vel,
            },
            Action::ZoneSetChoke { rack, choke_group } => Self::ZoneSetChoke {
                rack: *rack,
                choke_group: *choke_group,
            },
            Action::ZoneImportFolder { rack, folder } => Self::ZoneImportFolder {
                rack: *rack,
                folder: folder.clone(),
            },
            Action::SetSamplerRegion {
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
                rack: *rack,
                zone: *zone,
                module: *module,
                sample_start: *sample_start,
                sample_end: *sample_end,
                loop_mode: loop_mode.map(ChoiceDto),
                loop_start: *loop_start,
                loop_end: *loop_end,
                loop_xfade_ms: *loop_xfade_ms,
            },
            Action::SetSamplerSlices {
                rack,
                zone,
                module,
                slices,
            } => Self::SetSamplerSlices {
                rack: *rack,
                zone: *zone,
                module: *module,
                slices: slices.iter().map(SampleSliceDto::from).collect(),
            },
            Action::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => Self::SliceToRackKit {
                rack: *rack,
                zone: *zone,
                module: *module,
                replace_existing: *replace_existing,
                create_node: *create_node,
                choke_group: *choke_group,
                kit_name: kit_name.clone(),
            },
            Action::WriteSampleRiffMetadata { rack, zone, module } => {
                Self::WriteSampleRiffMetadata {
                    rack: *rack,
                    zone: *zone,
                    module: *module,
                }
            }
            Action::ProcessSample {
                rack,
                zone,
                module,
                edit,
            } => Self::ProcessSample {
                rack: *rack,
                zone: *zone,
                module: *module,
                edit: SampleEditOpDto::from(*edit),
            },
            Action::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => Self::Bounce {
                scope: scope.map(BounceScopeDto::from),
                name: name.clone(),
                create_lane: *create_lane,
                target: target.as_ref().map(BounceTargetDto::from),
            },
            Action::ToggleAudioRecord => Self::ToggleAudioRecord,
            Action::StartAudioRecord {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            } => Self::StartAudioRecord {
                mode: mode.map(ChoiceDto),
                target: target.as_ref().map(BounceTargetDto::from),
                place_in_arrange: *place_in_arrange,
                bars: *bars,
                name: name.clone(),
            },
            Action::StopAudioRecord => Self::StopAudioRecord,
            Action::CancelAudioRecord => Self::CancelAudioRecord,
            Action::CycleInputMonitor => Self::CycleInputMonitor,
            Action::SetMidiProfile { profile } => Self::SetMidiProfile {
                profile: profile.clone(),
            },
            Action::SetMidiPadMode { mode } => Self::SetMidiPadMode {
                mode: ChoiceDto(*mode),
            },
            Action::SetMidiPickup { enabled } => Self::SetMidiPickup { enabled: *enabled },
            Action::ConfigureAudioInput {
                device,
                mode,
                latency_ms,
                monitor,
            } => Self::ConfigureAudioInput {
                device: device.clone(),
                mode: mode.map(ChoiceDto),
                latency_ms: *latency_ms,
                monitor: monitor.map(ChoiceDto),
            },
            Action::SetMacro { index, value } => Self::SetMacro {
                index: *index,
                value: *value,
            },
            Action::LiveValue { target, value } => Self::LiveValue {
                target: ParamRefDto::from(*target),
                value: *value,
            },
            Action::ReleaseLiveValues => Self::ReleaseLiveValues,
            Action::KeepLiveValue { target, flatten } => Self::KeepLiveValue {
                target: ParamRefDto::from(*target),
                flatten: *flatten,
            },
            Action::KeepAllLiveValues { flatten } => Self::KeepAllLiveValues { flatten: *flatten },
            Action::RenameMacro { index, name } => Self::RenameMacro {
                index: *index,
                name: name.clone(),
            },
            Action::BindMacro {
                index,
                target,
                min,
                max,
            } => Self::BindMacro {
                index: *index,
                target: ParamRefDto::from(*target),
                min: *min,
                max: *max,
            },
            Action::UnbindMacro { index, binding } => Self::UnbindMacro {
                index: *index,
                binding: *binding,
            },
            Action::ClearMacro { index } => Self::ClearMacro { index: *index },
        }
    }
}

fn destination(path: PathBuf, replace: bool) -> Destination {
    match replace {
        true => Destination::replacing(path),
        false => Destination::unused(path),
    }
}

impl TryFrom<ActionDto> for Action {
    type Error = anyhow::Error;

    fn try_from(dto: ActionDto) -> Result<Self> {
        Ok(match dto {
            ActionDto::GetState => Self::GetState,
            ActionDto::SetArrangeView { view } => Self::SetArrangeView { view: view.into() },
            ActionDto::SelectArrangementEvent { event } => Self::SelectArrangementEvent {
                event: event.into(),
            },
            ActionDto::InspectArrangementEvent { event } => Self::InspectArrangementEvent {
                event: event.map(Into::into),
            },
            ActionDto::InspectAssets => Self::InspectAssets,
            ActionDto::ReloadSamples => Self::ReloadSamples,
            ActionDto::ReloadPresets => Self::ReloadPresets,
            ActionDto::LoadGrooveBank { path } => Self::LoadGrooveBank { path },
            ActionDto::ReloadGrooveBank => Self::ReloadGrooveBank,
            ActionDto::SaveBundle { dir, replace } => Self::SaveBundle {
                to: destination(dir, replace),
            },
            ActionDto::SavePreset {
                rack,
                path,
                replace,
            } => Self::SavePreset {
                rack,
                to: destination(path, replace),
            },
            ActionDto::Inspect { node } => Self::Inspect { node },
            ActionDto::Edit { edit } => Self::Edit {
                edit: edit.try_into()?,
            },
            ActionDto::Transaction { edits } => Self::Transaction {
                edits: edits
                    .into_iter()
                    .map(TryInto::try_into)
                    .collect::<Result<Vec<_>>>()?,
            },
            ActionDto::CreateNode { name, body } => Self::CreateNode {
                name,
                body: body.try_into()?,
            },
            ActionDto::RenameNode { node, name } => Self::RenameNode { node, name },
            ActionDto::DeleteNode { node } => Self::DeleteNode { node },
            ActionDto::ResizeNode { node, length } => Self::ResizeNode { node, length },
            ActionDto::SetNodeBypass { node, bypassed } => Self::SetNodeBypass { node, bypassed },
            ActionDto::SetNote { node, step, events } => Self::SetNote {
                node,
                step,
                events: events
                    .into_iter()
                    .map(TryInto::try_into)
                    .collect::<Result<Vec<_>>>()?,
            },
            ActionDto::SetRhythm { node, step, active } => Self::SetRhythm { node, step, active },
            ActionDto::SetValue { node, step, value } => Self::SetValue { node, step, value },
            ActionDto::SetValueMode { node, mode } => Self::SetValueMode {
                node,
                mode: mode.into_inner(),
            },
            ActionDto::VaryNode { base, name } => Self::VaryNode { base, name },
            ActionDto::DetachNode { node, name } => Self::DetachNode { node, name },
            ActionDto::SetVariationStep { node, step, events } => Self::SetVariationStep {
                node,
                step,
                events: events
                    .map(|evs| {
                        evs.into_iter()
                            .map(TryInto::try_into)
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?,
            },
            ActionDto::ForkNode { source, name } => Self::ForkNode { source, name },
            ActionDto::FreezeNode {
                source,
                name,
                start,
                length,
            } => Self::FreezeNode {
                source,
                name,
                start,
                length,
            },
            ActionDto::ExtractRhythm { source, name } => Self::ExtractRhythm { source, name },
            ActionDto::ExtractContour { source, name } => Self::ExtractContour { source, name },
            ActionDto::Wrap {
                site,
                transform,
                side,
                name,
            } => Self::Wrap {
                site: site.into(),
                transform: transform.try_into()?,
                side,
                name,
            },
            ActionDto::Unwrap { site, stage } => Self::Unwrap {
                site: site.into(),
                stage,
            },
            ActionDto::ReorderChain {
                site,
                stage,
                direction,
            } => Self::ReorderChain {
                site: site.into(),
                stage,
                direction,
            },
            ActionDto::CreateRack { name, role, sound } => Self::CreateRack {
                name,
                role: role.into_inner(),
                sound: sound.map(Into::into),
            },
            ActionDto::CreateLane { name, rack } => Self::CreateLane { name, rack },
            ActionDto::UpdateLane { lane, rack, voice } => Self::UpdateLane {
                lane,
                rack,
                voice: voice.map(Into::into),
            },
            ActionDto::PlacedLane {
                name,
                sound,
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            } => Self::PlacedLane {
                name,
                sound: sound.into(),
                length_steps,
                events: events
                    .into_iter()
                    .map(TryInto::try_into)
                    .collect::<Result<Vec<_>>>()?,
                start_step,
                duration_steps,
                phase: phase.into_inner(),
                voice: voice.into(),
            },
            ActionDto::PlaceNode {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => Self::PlaceNode {
                lane,
                node,
                start_step,
                length_steps,
                phase: phase.into_inner(),
                offset_steps,
                context: ContextMode::from(context),
                voice: voice.into(),
            },
            ActionDto::SetException {
                placement,
                step,
                events,
            } => Self::SetException {
                placement,
                step,
                events: events
                    .map(|evs| {
                        evs.into_iter()
                            .map(TryInto::try_into)
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?,
            },
            ActionDto::SelectNode { node } => Self::SelectNode { node },
            ActionDto::SelectLane { lane } => Self::SelectLane { lane },
            ActionDto::SelectPlacement { placement } => Self::SelectPlacement { placement },
            ActionDto::SelectRack { rack } => Self::SelectRack { rack: rack.into() },
            ActionDto::SelectEffect { device } => Self::SelectEffect { device },
            ActionDto::SetParam { address, value } => Self::SetParam {
                address: address.into(),
                value,
            },
            ActionDto::SetRackPatch { rack, patch } => Self::SetRackPatch {
                rack,
                patch: patch.into(),
            },
            ActionDto::RackAddModule {
                rack,
                zone,
                kind,
                name,
            } => Self::RackAddModule {
                rack,
                zone,
                kind: kind.into_inner(),
                name,
            },
            ActionDto::RackRemoveModule { rack, zone, module } => {
                Self::RackRemoveModule { rack, zone, module }
            }
            ActionDto::RackRenameModule {
                rack,
                zone,
                module,
                name,
            } => Self::RackRenameModule {
                rack,
                zone,
                module,
                name,
            },
            ActionDto::RackSetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => Self::RackSetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            },
            ActionDto::RackSetZoneMuted { rack, zone, muted } => {
                Self::RackSetZoneMuted { rack, zone, muted }
            }
            ActionDto::RackSetZoneSolo { rack, zone, solo } => {
                Self::RackSetZoneSolo { rack, zone, solo }
            }
            ActionDto::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => Self::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port: to_port.into_inner(),
                amount,
            },
            ActionDto::RackDisconnectCable { rack, zone, cable } => {
                Self::RackDisconnectCable { rack, zone, cable }
            }
            ActionDto::RackPinControl { rack, pin } => Self::RackPinControl {
                rack,
                pin: pin.into(),
            },
            ActionDto::RackUnpinControl { rack, index } => Self::RackUnpinControl { rack, index },
            ActionDto::RackAddModulator { rack, kind, name } => Self::RackAddModulator {
                rack: rack.into(),
                kind: kind.into_inner(),
                name,
            },
            ActionDto::RackRemoveModulator { rack, modulator } => Self::RackRemoveModulator {
                rack: rack.into(),
                modulator,
            },
            ActionDto::RackSetModulatorBypass {
                rack,
                modulator,
                bypassed,
            } => Self::RackSetModulatorBypass {
                rack: rack.into(),
                modulator,
                bypassed,
            },
            ActionDto::RackSetModulatorTriggerLane {
                rack,
                modulator,
                lane,
            } => Self::RackSetModulatorTriggerLane {
                rack: rack.into(),
                modulator,
                lane,
            },
            ActionDto::RackAddModLink {
                rack,
                from_mod,
                target,
                amount,
            } => Self::RackAddModLink {
                rack: rack.into(),
                from_mod,
                target: target.into(),
                amount,
            },
            ActionDto::RackRemoveModLink { rack, link } => Self::RackRemoveModLink {
                rack: rack.into(),
                link,
            },
            ActionDto::LoadPreset { rack, preset } => Self::LoadPreset { rack, preset },
            ActionDto::RenameRack { rack, name } => Self::RenameRack { rack, name },
            ActionDto::RenameLane { lane, name } => Self::RenameLane { lane, name },
            ActionDto::ReorderLane { lane, target_index } => {
                Self::ReorderLane { lane, target_index }
            }
            ActionDto::DeleteRack { rack } => Self::DeleteRack { rack },
            ActionDto::DeleteLane { lane } => Self::DeleteLane { lane },
            ActionDto::DeletePlacement { placement } => Self::DeletePlacement { placement },
            ActionDto::DeleteSection { section } => Self::DeleteSection { section },
            ActionDto::DeleteModulation { modulation } => Self::DeleteModulation { modulation },
            ActionDto::DeleteDuck { duck } => Self::DeleteDuck { duck },
            ActionDto::UpdateDuck {
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => Self::UpdateDuck {
                duck,
                name,
                source_lane,
                target: target.map(Into::into),
                depth,
                recovery_ms,
            },
            ActionDto::AddEffect { rack, kind } => Self::AddEffect {
                rack: rack.into(),
                kind,
            },
            ActionDto::DeleteEffect { device } => Self::DeleteEffect { device },
            ActionDto::MoveEffect {
                device,
                rack,
                position,
            } => Self::MoveEffect {
                device,
                rack: rack.into(),
                position,
            },
            ActionDto::SetEffectBypass { device, bypassed } => {
                Self::SetEffectBypass { device, bypassed }
            }
            ActionDto::RenameEffect { device, name } => Self::RenameEffect { device, name },
            ActionDto::SetLaneMuted { lane, muted } => Self::SetLaneMuted { lane, muted },
            ActionDto::SetLaneSolo { lane, solo } => Self::SetLaneSolo { lane, solo },
            ActionDto::SetRackMuted { rack, muted } => Self::SetRackMuted {
                rack: rack.into(),
                muted,
            },
            ActionDto::SetRackSolo { rack, solo } => Self::SetRackSolo {
                rack: rack.into(),
                solo,
            },
            ActionDto::SetRackOutput { rack, output } => Self::SetRackOutput {
                rack,
                output: output.into(),
            },
            ActionDto::SetRackSend {
                rack,
                target,
                amount,
            } => Self::SetRackSend {
                rack,
                target,
                amount,
            },
            ActionDto::CreateSection {
                name,
                start_step,
                length_steps,
            } => Self::CreateSection {
                name,
                start_step,
                length_steps,
            },
            ActionDto::PlaceSection {
                section,
                start_step,
            } => Self::PlaceSection {
                section,
                start_step,
            },
            ActionDto::UnplaceSection { instance } => Self::UnplaceSection { instance },
            ActionDto::MoveSectionInstance {
                instance,
                start_step,
            } => Self::MoveSectionInstance {
                instance,
                start_step,
            },
            ActionDto::RenameSection { section, name } => Self::RenameSection { section, name },
            ActionDto::ResizeSection {
                section,
                length_steps,
            } => Self::ResizeSection {
                section,
                length_steps,
            },
            ActionDto::SetSectionKey { section, key } => Self::SetSectionKey {
                section,
                key: key.map(Into::into),
            },
            ActionDto::SetSectionHarmony { section, harmony } => {
                Self::SetSectionHarmony { section, harmony }
            }
            ActionDto::SetSectionTempo { section, bpm } => Self::SetSectionTempo { section, bpm },
            ActionDto::SetSectionTimeSignature {
                section,
                time_signature,
            } => Self::SetSectionTimeSignature {
                section,
                time_signature: time_signature.map(TryInto::try_into).transpose()?,
            },
            ActionDto::SetSectionFeel { section, amount } => {
                Self::SetSectionFeel { section, amount }
            }
            ActionDto::SetSectionValue {
                section,
                address,
                value,
            } => Self::SetSectionValue {
                section,
                address: address.into(),
                value,
            },
            ActionDto::SetInstanceConductor {
                instance,
                conductor,
            } => Self::SetInstanceConductor {
                instance,
                conductor: conductor.try_into()?,
            },
            ActionDto::SetInstanceValue {
                instance,
                address,
                value,
            } => Self::SetInstanceValue {
                instance,
                address: address.into(),
                value,
            },
            ActionDto::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => Self::SetSectionNodeOverride {
                section,
                target,
                replacement,
            },
            ActionDto::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => Self::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            },
            ActionDto::CaptureSection { section, at_step } => {
                Self::CaptureSection { section, at_step }
            }
            ActionDto::DetachSection { section, at_step } => {
                Self::DetachSection { section, at_step }
            }
            ActionDto::OwnSectionBlock { placement } => Self::OwnSectionBlock { placement },
            ActionDto::RevertSectionBlock { placement } => Self::RevertSectionBlock { placement },
            ActionDto::OpenLocalScope { placement } => Self::OpenLocalScope { placement },
            ActionDto::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            } => Self::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            },
            ActionDto::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => Self::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase: phase.map(ChoiceDto::into_inner),
                offset_steps,
                context: context.map(ContextMode::from),
                voice: voice.map(Into::into),
            },
            ActionDto::SetTempo { bpm } => Self::SetTempo { bpm },
            ActionDto::SetTimeSignature { time_signature } => Self::SetTimeSignature {
                time_signature: time_signature.try_into()?,
            },
            ActionDto::SetBars { bars } => Self::SetBars { bars },
            ActionDto::SetKey { root_midi, scale } => Self::SetKey { root_midi, scale },
            ActionDto::SetTitle { title } => Self::SetTitle { title },
            ActionDto::SetTiming {
                launch,
                edits,
                late_tolerance_steps,
            } => Self::SetTiming {
                launch: launch.map(Boundary::from),
                edits: edits.map(EditTiming::from),
                late_tolerance_steps,
            },
            ActionDto::SetFilterEnvSource { device, node } => {
                Self::SetFilterEnvSource { device, node }
            }
            ActionDto::SetSongHarmony { node } => Self::SetSongHarmony { node },
            ActionDto::SetSongFeel { amount } => Self::SetSongFeel { amount },
            ActionDto::SetEndRule { rule } => Self::SetEndRule {
                rule: rule.into_inner(),
            },
            ActionDto::ToggleLoop => Self::ToggleLoop,
            ActionDto::DisableLoop => Self::DisableLoop,
            ActionDto::ClearLoop => Self::ClearLoop,
            ActionDto::SetLoopRegion {
                start_step,
                length_steps,
            } => Self::SetLoopRegion {
                start_step,
                length_steps,
            },
            ActionDto::LoopSection { section } => Self::LoopSection { section },
            ActionDto::AddModulation { name, target, node } => Self::AddModulation {
                name,
                target: target.into(),
                node,
            },
            ActionDto::AddDuck {
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => Self::AddDuck {
                name,
                source_lane,
                target: target.into(),
                depth,
                recovery_ms,
            },
            ActionDto::ClearMeters { rack } => Self::ClearMeters {
                rack: rack.map(Into::into),
            },
            ActionDto::Audition { node, length } => Self::Audition { node, length },
            ActionDto::StopAudition => Self::StopAudition,
            ActionDto::Play { playing } => Self::Play { playing },
            ActionDto::Stop => Self::Stop,
            ActionDto::PauseAndFade => Self::PauseAndFade,
            ActionDto::AudioPanic => Self::AudioPanic,
            ActionDto::RestartAudio => Self::RestartAudio,
            ActionDto::RescanAudio => Self::RescanAudio,
            ActionDto::RestartLoop => Self::RestartLoop,
            ActionDto::CueSelection { play } => Self::CueSelection { play },
            ActionDto::CueSong { step, play } => Self::CueSong { step, play },
            ActionDto::SetMonitor { visible } => Self::SetMonitor { visible },
            ActionDto::SetFollow { enabled } => Self::SetFollow { enabled },
            ActionDto::ToggleFollow => Self::ToggleFollow,
            ActionDto::SetDeck { visible } => Self::SetDeck { visible },
            ActionDto::PinDeck { pinned } => Self::PinDeck { pinned },
            ActionDto::CueBar { bar } => Self::CueBar { bar },
            ActionDto::Undo => Self::Undo,
            ActionDto::Redo => Self::Redo,
            ActionDto::Save { path, replace } => Self::Save {
                to: destination(path, replace),
            },
            ActionDto::Load { path } => Self::Load { path },
            ActionDto::ImportExternal { path } => Self::ImportExternal { path },
            ActionDto::New { title } => Self::New { title },
            ActionDto::Export {
                path,
                replace,
                bars,
                depth,
                dither,
            } => Self::Export {
                to: destination(path, replace),
                bars,
                format: WavFormat::new(depth.into_inner(), dither),
            },
            ActionDto::AddLaunchable { lane, entry } => Self::AddLaunchable {
                lane,
                entry: entry.into(),
            },
            ActionDto::DropLaunchable { lane, node } => Self::DropLaunchable { lane, node },
            ActionDto::Launch { lane, entry, at } => Self::Launch {
                lane,
                entry: entry.into(),
                at: at.map(Boundary::from),
            },
            ActionDto::Release { lane, at } => Self::Release {
                lane,
                at: at.map(Boundary::from),
            },
            ActionDto::ReleaseAll { at } => Self::ReleaseAll {
                at: at.map(Boundary::from),
            },
            ActionDto::ToggleLane { lane, at } => Self::ToggleLane {
                lane,
                at: at.map(Boundary::from),
            },
            ActionDto::CancelPending { all } => Self::CancelPending { all },
            ActionDto::Advance { steps } => Self::Advance { steps },
            ActionDto::SetTakeArmed { armed } => Self::SetTakeArmed { armed },
            ActionDto::ToggleTakeArmed => Self::ToggleTakeArmed,
            ActionDto::DiscardTake => Self::DiscardTake,
            ActionDto::SaveTake {
                path: None,
                replace: true,
            } => bail!("`replace` needs a `path`"),
            ActionDto::SaveTake { path, replace } => Self::SaveTake {
                to: path.map(|path| destination(path, replace)),
            },
            ActionDto::LoadTake { path } => Self::LoadTake { path },
            ActionDto::KeepOverride { lane } => Self::KeepOverride { lane },
            ActionDto::JumpSection { section, at } => Self::JumpSection {
                section,
                at: at.map(Boundary::from),
            },
            ActionDto::KeepRange { start_bar, end_bar } => Self::KeepRange { start_bar, end_bar },
            ActionDto::Stage => Self::Stage,
            ActionDto::FinishStaging { choice } => Self::FinishStaging {
                choice: choice.into(),
            },
            ActionDto::ZoneSelect { rack, zone } => Self::ZoneSelect { rack, zone },
            ActionDto::ZoneStep { rack, delta } => Self::ZoneStep { rack, delta },
            ActionDto::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            } => Self::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            },
            ActionDto::ZoneDuplicate { rack, name } => Self::ZoneDuplicate { rack, name },
            ActionDto::ZoneRemove { rack } => Self::ZoneRemove { rack },
            ActionDto::ZoneSetSample { rack, path } => Self::ZoneSetSample { rack, path },
            ActionDto::ZoneLoadPreset { rack, preset } => Self::ZoneLoadPreset { rack, preset },
            ActionDto::ZoneRename { rack, name } => Self::ZoneRename { rack, name },
            ActionDto::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            } => Self::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            },
            ActionDto::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            } => Self::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            },
            ActionDto::ZoneSetChoke { rack, choke_group } => {
                Self::ZoneSetChoke { rack, choke_group }
            }
            ActionDto::ZoneImportFolder { rack, folder } => Self::ZoneImportFolder { rack, folder },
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
            } => Self::SetSamplerRegion {
                rack,
                zone,
                module,
                sample_start,
                sample_end,
                loop_mode: loop_mode.map(ChoiceDto::into_inner),
                loop_start,
                loop_end,
                loop_xfade_ms,
            },
            ActionDto::SetSamplerSlices {
                rack,
                zone,
                module,
                slices,
            } => Self::SetSamplerSlices {
                rack,
                zone,
                module,
                slices: slices.into_iter().map(Into::into).collect(),
            },
            ActionDto::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => Self::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            },
            ActionDto::WriteSampleRiffMetadata { rack, zone, module } => {
                Self::WriteSampleRiffMetadata { rack, zone, module }
            }
            ActionDto::ProcessSample {
                rack,
                zone,
                module,
                edit,
            } => Self::ProcessSample {
                rack,
                zone,
                module,
                edit: edit.into(),
            },
            ActionDto::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => Self::Bounce {
                scope: scope.map(Into::into),
                name,
                create_lane,
                target: target.map(Into::into),
            },
            ActionDto::ToggleAudioRecord => Self::ToggleAudioRecord,
            ActionDto::StartAudioRecord {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            } => Self::StartAudioRecord {
                mode: mode.map(ChoiceDto::into_inner),
                target: target.map(Into::into),
                place_in_arrange,
                bars,
                name,
            },
            ActionDto::StopAudioRecord => Self::StopAudioRecord,
            ActionDto::CancelAudioRecord => Self::CancelAudioRecord,
            ActionDto::CycleInputMonitor => Self::CycleInputMonitor,
            ActionDto::SetMidiProfile { profile } => Self::SetMidiProfile { profile },
            ActionDto::SetMidiPadMode { mode } => Self::SetMidiPadMode {
                mode: mode.into_inner(),
            },
            ActionDto::SetMidiPickup { enabled } => Self::SetMidiPickup { enabled },
            ActionDto::ConfigureAudioInput {
                device,
                mode,
                latency_ms,
                monitor,
            } => Self::ConfigureAudioInput {
                device,
                mode: mode.map(ChoiceDto::into_inner),
                latency_ms,
                monitor: monitor.map(ChoiceDto::into_inner),
            },
            ActionDto::SetMacro { index, value } => Self::SetMacro { index, value },
            ActionDto::LiveValue { target, value } => Self::LiveValue {
                target: target.into(),
                value,
            },
            ActionDto::ReleaseLiveValues => Self::ReleaseLiveValues,
            ActionDto::KeepLiveValue { target, flatten } => Self::KeepLiveValue {
                target: target.into(),
                flatten,
            },
            ActionDto::KeepAllLiveValues { flatten } => Self::KeepAllLiveValues { flatten },
            ActionDto::RenameMacro { index, name } => Self::RenameMacro { index, name },
            ActionDto::BindMacro {
                index,
                target,
                min,
                max,
            } => Self::BindMacro {
                index,
                target: target.into(),
                min,
                max,
            },
            ActionDto::UnbindMacro { index, binding } => Self::UnbindMacro { index, binding },
            ActionDto::ClearMacro { index } => Self::ClearMacro { index },
        })
    }
}

/// Wire JSON single-action request envelope (`{ id, expected_revision, compact, action }`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestDto {
    #[serde(default)]
    pub id: Option<serde_json::Value>,
    #[serde(default)]
    pub expected_revision: Option<u64>,
    #[serde(default)]
    pub compact: bool,
    pub action: ActionDto,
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
        let actions: Vec<Action> = vec![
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
                to: Destination::unused("out/bundle"),
            },
            Action::SavePreset {
                rack: 1,
                to: Destination::replacing("presets/lead.json"),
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

        let req_rack: RequestDto = serde_json::from_str(
            r#"{"id":"p","action":{"op":"placed_lane","name":"Clap",
                "sound":{"rack":5},
                "length_steps":1,
                "events":[{"step":0,"degree":1,"accidental":0,"velocity":0.8,"gate":0.75,
                            "condition":{"turn":1,"every":1}}]}}"#,
        )
        .unwrap();
        assert!(matches!(
            Action::try_from(req_rack.action).unwrap(),
            Action::PlacedLane {
                sound: PlacedSound::Rack(5),
                ..
            }
        ));

        let req_wrap: RequestDto = serde_json::from_str(
            r#"{"id":"w","action":{"op":"wrap","site":{"node":12},
                "transform":{"op":"chance","probability":0.5,"seed":7}}}"#,
        )
        .unwrap();
        assert!(matches!(
            Action::try_from(req_wrap.action).unwrap(),
            Action::Wrap {
                site: ChainSite::Node(12),
                transform: TransformOp::Chance { seed: 7, .. },
                ..
            }
        ));
    }

    #[test]
    fn a_scripted_export_is_24_bit_and_a_16_bit_one_dithered_unless_told_otherwise() {
        let format = |fields: &str| {
            let json = format!(r#"{{"op":"export","path":"song.wav"{fields}}}"#);
            match parse_action_json(&json).unwrap() {
                Action::Export { format, .. } => format,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(format(""), WavFormat::Pcm24);
        assert_eq!(
            format(r#","depth":"16_bit""#),
            WavFormat::Pcm16 { dither: true }
        );
        assert_eq!(
            format(r#","depth":"16_bit","dither":false"#),
            WavFormat::Pcm16 { dither: false }
        );
        assert_eq!(format(r#","depth":"32_bit_float""#), WavFormat::Float32);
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
