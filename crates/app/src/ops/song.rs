//! Authored song operations routed through the single transactional publication boundary.
//!
//! Every [`SongOp`] suspends any active browser preview trial (restoring it on error),
//! validates against the authored [`crate::Document`], prepares a matching live playback
//! window, and records undo history as one atomic unit.

use crate::ops::{ChainSite, PlacedSound, SampleEditOp};
use crate::{
    workflow, Boundary, BypassTarget, ConductorSlots, ContextMode, Edit, EditTiming, EndRule,
    HandGesture, HistoryStep, Id, Key, Launchable, MixFlag, NodeBody, NoteEvent, ParamRef,
    PhaseMode, ScoreGesture, SwitchIntent, TransformOp, ValueMode, VoiceSlots,
};
use cadence_core::mixer::{EffectKindTag, RackModKindTag, RackModTarget, RackRef, RackRole};
use cadence_core::music::TimeSignature;
use cadence_core::rack::{InPort, ModuleKindTag, PanelPin, RackPatch, SampleLoopMode};
use cadence_core::sampler::SampleSlice;

/// Top-level authored song operation. Only this family acquires document-commit authority.
#[derive(Clone, Debug)]
pub enum SongOp {
    Material(MaterialEdit),
    Score(ScoreEdit),
    Rack(RackOp),
    Sample(SampleSongOp),
    Param(ParamOp),
    History(HistoryStep),
}

/// Authored material graph operations (nodes, notes, rhythms, values, variations, transforms).
#[derive(Clone, Debug)]
pub enum MaterialEdit {
    Edit {
        edit: Edit,
    },
    Transaction {
        edits: Vec<Edit>,
    },
    /// Create a musical node (`Notes`, `Rhythm`, `Values`, `SeededValues`, `Euclidean`, `Apply`,
    /// or `Variation`), optionally named.
    CreateNode {
        name: Option<String>,
        body: NodeBody,
    },
    /// Rename a node, or clear its name (`None`) so single-consumer nodes render inline.
    RenameNode {
        node: Id,
        name: Option<String>,
    },
    DeleteNode {
        node: Id,
    },
    /// Resize a literal `Notes`, `Rhythm`, `Values`, or `Euclidean` node to `length` steps.
    ResizeNode {
        node: Id,
        length: usize,
    },
    /// Bypass or re-enable a bypassable transform (`NodeBody::Apply`) node.
    SetNodeBypass {
        node: Id,
        bypassed: bool,
    },
    /// Replace all authored [`NoteEvent`]s on `step` of a literal `Notes` node (empty clears the step).
    SetNote {
        node: Id,
        step: u32,
        events: Vec<NoteEvent>,
    },
    /// Toggle one step on a literal `Rhythm` node.
    SetRhythm {
        node: Id,
        step: usize,
        active: bool,
    },
    /// Set or clear (`None`) a breakpoint on `step` of a literal `Values` node.
    SetValue {
        node: Id,
        step: u32,
        value: Option<f32>,
    },
    /// Set interpolation mode (`Hold` or `Ramp`) on a `Values` node.
    SetValueMode {
        node: Id,
        mode: ValueMode,
    },
    /// Create a `Variation` node following `base` with empty initial step changes.
    VaryNode {
        base: Id,
        name: Option<String>,
    },
    /// Materialize a `Variation` (or derived node) into an independent literal copy.
    DetachNode {
        node: Id,
        name: Option<String>,
    },
    /// Set (`Some(events)`) or clear (`None`) a step override on a `Variation` node.
    SetVariationStep {
        node: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    },
    /// Duplicate a node with a fresh ID while keeping its upstream inputs shared.
    ForkNode {
        source: Id,
        name: Option<String>,
    },
    /// Freeze a finite evaluated range `[start, start + length)` of `source` into a literal node.
    FreezeNode {
        source: Id,
        name: Option<String>,
        start: i64,
        length: usize,
    },
    /// Extract a literal `Rhythm` node from a `Notes` node.
    ExtractRhythm {
        source: Id,
        name: Option<String>,
    },
    /// Extract a literal `Values(Degrees)` contour from a `Notes` node.
    ExtractContour {
        source: Id,
        name: Option<String>,
    },
    /// Wrap the node read by `site` in a new `NodeBody::Apply` stage.
    Wrap {
        site: ChainSite,
        transform: TransformOp,
        side: Vec<Id>,
        name: Option<String>,
    },
    /// Remove transform `stage` from the chain read by `site`.
    Unwrap {
        site: ChainSite,
        stage: Id,
    },
    /// Move transform `stage` earlier (`direction < 0`) or later (`direction > 0`).
    ReorderChain {
        site: ChainSite,
        stage: Id,
        direction: i32,
    },
}

/// Authored Score, lane, placement, section, and song-conductor operations.
#[derive(Clone, Debug)]
pub enum ScoreEdit {
    CreateLane {
        name: String,
        rack: Id,
    },
    UpdateLane {
        lane: Id,
        rack: Option<Id>,
        voice: Option<VoiceSlots>,
    },
    RenameLane {
        lane: Id,
        name: String,
    },
    ReorderLane {
        lane: Id,
        target_index: usize,
    },
    DeleteLane {
        lane: Id,
    },
    /// Create a `Notes` node, optional Voice Rack, lane, and placement in one transaction.
    PlacedLane {
        name: String,
        sound: PlacedSound,
        length_steps: u32,
        events: Vec<NoteEvent>,
        start_step: i32,
        duration_steps: Option<u32>,
        phase: PhaseMode,
        voice: VoiceSlots,
    },
    PlaceNode {
        lane: Id,
        node: Id,
        start_step: i32,
        length_steps: u32,
        phase: PhaseMode,
        offset_steps: i32,
        context: ContextMode,
        voice: VoiceSlots,
    },
    UpdatePlacement {
        placement: Id,
        node: Option<Id>,
        start_step: Option<i32>,
        length_steps: Option<u32>,
        phase: Option<PhaseMode>,
        offset_steps: Option<i32>,
        context: Option<ContextMode>,
        voice: Option<VoiceSlots>,
    },
    DeletePlacement {
        placement: Id,
    },
    SetException {
        placement: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    },
    SilenceLane {
        lane: Id,
        start_step: u32,
        length_steps: u32,
        section: Option<Id>,
        instance: Option<Id>,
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
    DeleteSection {
        section: Id,
    },
    SetSectionKey {
        section: Id,
        key: Option<Key>,
    },
    SetSectionHarmony {
        section: Id,
        harmony: Option<Id>,
    },
    SetSectionTempo {
        section: Id,
        bpm: Option<f64>,
    },
    SetSectionTimeSignature {
        section: Id,
        time_signature: Option<TimeSignature>,
    },
    SetSectionFeel {
        section: Id,
        amount: Option<f32>,
    },
    SetSectionValue {
        section: Id,
        address: ParamRef,
        value: Option<f32>,
    },
    SetInstanceConductor {
        instance: Id,
        conductor: ConductorSlots,
    },
    SetInstanceValue {
        instance: Id,
        address: ParamRef,
        value: Option<f32>,
    },
    SetSectionNodeOverride {
        section: Id,
        target: Id,
        replacement: Option<Id>,
    },
    SetInstanceNodeOverride {
        instance: Id,
        target: Id,
        replacement: Option<Id>,
    },
    CaptureSection {
        section: Id,
        at_step: Option<u32>,
    },
    DetachSection {
        section: Id,
        at_step: Option<u32>,
    },
    OwnSectionBlock {
        placement: Option<Id>,
    },
    RevertSectionBlock {
        placement: Id,
    },
    SetTempo {
        bpm: f64,
    },
    SetTimeSignature {
        time_signature: TimeSignature,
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
        launch: Option<Boundary>,
        edits: Option<EditTiming>,
        late_tolerance_steps: Option<u32>,
    },
    SetSongHarmony {
        node: Option<Id>,
    },
    SetSongFeel {
        amount: Option<f32>,
    },
    SetEndRule {
        rule: EndRule,
    },
    AddLaunchable {
        lane: Id,
        entry: Launchable,
    },
    DropLaunchable {
        lane: Id,
        node: Id,
    },
    Gesture(ScoreGesture),
}

/// Authored Sound Rack, zone, module, cable, modulator, effect, routing, and duck operations.
#[derive(Clone, Debug)]
pub enum RackOp {
    CreateRack {
        name: String,
        role: RackRole,
        sound: Option<workflow::SoundChoice>,
    },
    RenameRack {
        rack: Id,
        name: String,
    },
    DeleteRack {
        rack: Id,
    },
    SetRackPatch {
        rack: Id,
        patch: RackPatch,
    },
    SetRackOutput {
        rack: Id,
        output: RackRef,
    },
    SetRackSend {
        rack: Id,
        target: Id,
        amount: Option<f32>,
    },
    AddModule {
        rack: Id,
        zone: u16,
        kind: ModuleKindTag,
        name: Option<String>,
    },
    RemoveModule {
        rack: Id,
        zone: u16,
        module: u16,
    },
    RenameModule {
        rack: Id,
        zone: u16,
        module: u16,
        name: String,
    },
    SetModuleBypass {
        rack: Id,
        zone: u16,
        module: u16,
        bypassed: bool,
    },
    SetZoneSwitch {
        rack: Id,
        zone: u16,
        flag: MixFlag,
        intent: SwitchIntent,
    },
    ConnectCable {
        rack: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        amount: f32,
    },
    DisconnectCable {
        rack: Id,
        zone: u16,
        cable: u16,
    },
    PinControl {
        rack: Id,
        pin: PanelPin,
    },
    UnpinControl {
        rack: Id,
        index: usize,
    },
    AddModulator {
        rack: RackRef,
        kind: RackModKindTag,
        name: Option<String>,
    },
    RemoveModulator {
        rack: RackRef,
        modulator: u16,
    },
    SetModulatorBypass {
        rack: RackRef,
        modulator: u16,
        bypassed: bool,
    },
    SetModulatorTriggerLane {
        rack: RackRef,
        modulator: u16,
        lane: Option<Id>,
    },
    AddModLink {
        rack: RackRef,
        from_mod: u16,
        target: RackModTarget,
        amount: f32,
    },
    RemoveModLink {
        rack: RackRef,
        link: u16,
    },
    LoadPreset {
        rack: Id,
        preset: String,
    },
    InstallPreset {
        rack: Id,
        preset: Box<cadence_core::presets::RackPreset>,
    },
    AddEffect {
        rack: RackRef,
        kind: EffectKindTag,
    },
    DeleteEffect {
        device: Id,
    },
    MoveEffect {
        device: Id,
        rack: RackRef,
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
    SetFilterEnvSource {
        device: Id,
        node: Option<Id>,
    },
    AddDuck {
        name: String,
        source_lane: Id,
        target: RackRef,
        depth: f32,
        recovery_ms: f32,
    },
    UpdateDuck {
        duck: Id,
        name: Option<String>,
        source_lane: Option<Id>,
        target: Option<RackRef>,
        depth: Option<f32>,
        recovery_ms: Option<f32>,
    },
    DeleteDuck {
        duck: Id,
    },
    ZoneAdd {
        rack: Option<Id>,
        name: Option<String>,
        midi: Option<u8>,
        sample_path: Option<String>,
    },
    ZoneDuplicate {
        rack: Option<Id>,
        name: Option<String>,
    },
    ZoneRemove {
        rack: Option<Id>,
    },
    ZoneSetSample {
        rack: Option<Id>,
        path: String,
    },
    ZoneLoadPreset {
        rack: Option<Id>,
        preset: String,
    },
    ZoneRename {
        rack: Option<Id>,
        name: String,
    },
    ZoneSetRange {
        rack: Option<Id>,
        low_midi: u8,
        high_midi: u8,
        root_midi: Option<u8>,
    },
    ZoneSetVelocity {
        rack: Option<Id>,
        low_vel: f32,
        high_vel: f32,
    },
    ZoneSetChoke {
        rack: Option<Id>,
        choke_group: Option<u8>,
    },
    ZoneImportFolder {
        rack: Option<Id>,
        folder: String,
    },
    Bypass(BypassTarget, SwitchIntent),
}

impl RackOp {
    pub fn set_zone_muted(rack: Id, zone: u16, muted: bool) -> Self {
        Self::SetZoneSwitch {
            rack,
            zone,
            flag: MixFlag::Mute,
            intent: SwitchIntent::Set(muted),
        }
    }

    pub fn set_zone_solo(rack: Id, zone: u16, solo: bool) -> Self {
        Self::SetZoneSwitch {
            rack,
            zone,
            flag: MixFlag::Solo,
            intent: SwitchIntent::Set(solo),
        }
    }
}

/// Authored sampler region, slicing, and offline processing operations.
#[derive(Clone, Debug)]
pub enum SampleSongOp {
    SetSamplerRegion {
        rack: Id,
        zone: u16,
        module: u16,
        sample_start: Option<usize>,
        sample_end: Option<usize>,
        loop_mode: Option<SampleLoopMode>,
        loop_start: Option<usize>,
        loop_end: Option<usize>,
        loop_xfade_ms: Option<f32>,
    },
    SetSamplerSlices {
        rack: Id,
        zone: u16,
        module: u16,
        slices: Vec<SampleSlice>,
    },
    SliceToRackKit {
        rack: Id,
        zone: u16,
        module: u16,
        replace_existing: bool,
        create_node: bool,
        choke_group: Option<u8>,
        kit_name: Option<String>,
    },
    ProcessSample {
        rack: Id,
        zone: u16,
        module: u16,
        edit: SampleEditOp,
    },
}

/// Authored parameter, macro, modulation, and keep-performance operations.
#[derive(Clone, Debug)]
pub enum ParamOp {
    SetParam {
        address: ParamRef,
        value: f32,
    },
    SetMacro {
        index: u8,
        value: f32,
    },
    RenameMacro {
        index: u8,
        name: String,
    },
    BindMacro {
        index: u8,
        target: ParamRef,
        min: f32,
        max: f32,
    },
    UnbindMacro {
        index: u8,
        binding: Option<usize>,
    },
    ClearMacro {
        index: u8,
    },
    AddModulation {
        name: String,
        target: ParamRef,
        node: Id,
    },
    DeleteModulation {
        modulation: Id,
    },
    KeepLiveValue {
        target: ParamRef,
        flatten: bool,
    },
    KeepAllLiveValues {
        flatten: bool,
    },
    KeepOverride {
        lane: Option<Id>,
    },
    KeepRange {
        start_bar: usize,
        end_bar: usize,
    },
    Hand(HandGesture),
}

impl From<MaterialEdit> for SongOp {
    fn from(value: MaterialEdit) -> Self {
        Self::Material(value)
    }
}

impl From<ScoreEdit> for SongOp {
    fn from(value: ScoreEdit) -> Self {
        Self::Score(value)
    }
}

impl From<ScoreGesture> for SongOp {
    fn from(value: ScoreGesture) -> Self {
        Self::Score(ScoreEdit::Gesture(value))
    }
}

impl From<RackOp> for SongOp {
    fn from(value: RackOp) -> Self {
        Self::Rack(value)
    }
}

impl From<SampleSongOp> for SongOp {
    fn from(value: SampleSongOp) -> Self {
        Self::Sample(value)
    }
}

impl From<ParamOp> for SongOp {
    fn from(value: ParamOp) -> Self {
        Self::Param(value)
    }
}

impl From<HandGesture> for SongOp {
    fn from(value: HandGesture) -> Self {
        Self::Param(ParamOp::Hand(value))
    }
}

impl From<HistoryStep> for SongOp {
    fn from(value: HistoryStep) -> Self {
        Self::History(value)
    }
}
