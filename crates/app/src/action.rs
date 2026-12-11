//! Typed actions: the one path every input takes into the session.
use super::*;

/// Deserialize an optional nullable field so omitted -> `None`, explicit `null` -> `Some(None)`,
/// and a string value -> `Some(Some(value))`.
fn deserialize_double_option<'de, T, D>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Offline destructive WAV operations executed on the Sample deck (always writing a new
/// portable WAV under `samples/` and committing via Undo so the source file is never clobbered).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SampleEditOp {
    /// Export the active crop range `[sample_start..sample_end)` to a new WAV with remapped loop & slices.
    Trim,
    /// Stereo-linked peak normalization to `target_dbfs` (`-24.0..=0.0`, default `-0.5 dBFS`).
    Normalize { target_dbfs: f32 },
    /// Reverse audio frames along with crop bounds, loop points, and labeled slice regions.
    Reverse,
    /// Smooth half-cosine (Hann) fade-in inside the active crop window.
    FadeIn {
        #[serde(default)]
        duration_ms: Option<f32>,
    },
    /// Smooth half-cosine (Hann) fade-out inside the active crop window.
    FadeOut {
        #[serde(default)]
        duration_ms: Option<f32>,
    },
}

/// What a placed lane plays: an existing Voice Rack (shared with any lanes already naming it),
/// or a new Voice Rack created directly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacedSound {
    Rack(Id),
    #[serde(untagged)]
    New(workflow::SoundChoice),
}

/// What reads a chain: a placement on any sheet, the main input of another node, or a lane's
/// launch slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainSite {
    Placement(Id),
    Node(Id),
    Launch { lane: Id, slot: usize },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    GetState,
    SetArrangeView {
        view: ArrangeView,
    },
    SelectArrangementEvent {
        event: EventKey,
    },
    InspectArrangementEvent {
        #[serde(default)]
        event: Option<EventKey>,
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
        edit: Edit,
    },
    Transaction {
        edits: Vec<Edit>,
    },
    /// Create a musical node (`Notes`, `Rhythm`, `Values`, `SeededValues`, `Euclidean`, `Apply`,
    /// or `Variation`), optionally named.
    CreateNode {
        #[serde(default)]
        name: Option<String>,
        body: NodeBody,
    },
    /// Rename a node, or clear its name (`None`) so single-consumer nodes render inline.
    RenameNode {
        node: Id,
        #[serde(default)]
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
        #[serde(default)]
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
        #[serde(default)]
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
        #[serde(default)]
        name: Option<String>,
    },
    /// Materialize a `Variation` (or derived node) into an independent literal copy that no longer
    /// follows its base.
    DetachNode {
        node: Id,
        #[serde(default)]
        name: Option<String>,
    },
    /// Set (`Some(events)`) or clear (`None`, reverting to base) a step override on a `Variation` node.
    SetVariationStep {
        node: Id,
        step: u32,
        #[serde(default)]
        events: Option<Vec<NoteEvent>>,
    },
    /// Duplicate a node with a fresh ID while keeping its upstream inputs shared.
    ForkNode {
        source: Id,
        #[serde(default)]
        name: Option<String>,
    },
    /// Freeze a finite evaluated range `[start, start + length)` of `source` into a literal node.
    FreezeNode {
        source: Id,
        #[serde(default)]
        name: Option<String>,
        start: i64,
        length: usize,
    },
    /// Extract a literal `Rhythm` node from a `Notes` node.
    ExtractRhythm {
        source: Id,
        #[serde(default)]
        name: Option<String>,
    },
    /// Extract a literal `Values(Degrees)` contour from a `Notes` node.
    ExtractContour {
        source: Id,
        #[serde(default)]
        name: Option<String>,
    },
    /// Wrap the node read by `site` in a new `NodeBody::Apply { op: transform, side, .. }` stage.
    /// Unnamed wraps render inline at 1 pointer unless `name` is supplied.
    Wrap {
        site: ChainSite,
        transform: TransformOp,
        #[serde(default)]
        side: Vec<Id>,
        #[serde(default)]
        name: Option<String>,
    },
    /// Remove transform `stage` from the chain read by `site` so its consumer reads `stage`'s
    /// main input directly. Unreferenced unnamed stages are collected automatically.
    Unwrap {
        site: ChainSite,
        stage: Id,
    },
    /// Move transform `stage` earlier (`direction < 0`, toward source) or later
    /// (`direction > 0`, toward `site`) inside `site`'s chain. Refuses when shared or incompatible.
    ReorderChain {
        site: ChainSite,
        stage: Id,
        direction: i32,
    },
    /// Create a Sound Rack (`Voice`, `Bus`, or `Return`).
    /// For `Voice` racks, `sound` selects the initial patch/preset/template (defaults to synth).
    CreateRack {
        name: String,
        role: RackRole,
        #[serde(default)]
        sound: Option<workflow::SoundChoice>,
    },
    /// Create a lane naming an existing Voice Rack.
    CreateLane {
        name: String,
        rack: Id,
    },
    /// Update a lane's target Voice Rack or voice slots (`transpose`, `dynamics`, local `feel`).
    UpdateLane {
        lane: Id,
        #[serde(default)]
        rack: Option<Id>,
        #[serde(default)]
        voice: Option<VoiceSlots>,
    },
    /// Create a `Notes` node, optional instrument/channel, lane, and placement in one transaction.
    PlacedLane {
        name: String,
        sound: PlacedSound,
        length_steps: u32,
        #[serde(default)]
        events: Vec<NoteEvent>,
        #[serde(default)]
        start_step: i32,
        #[serde(default)]
        duration_steps: Option<u32>,
        #[serde(default)]
        phase: PhaseMode,
        #[serde(default)]
        voice: VoiceSlots,
    },
    /// Place an existing node onto `lane` on the song sheet.
    PlaceNode {
        lane: Id,
        node: Id,
        start_step: i32,
        length_steps: u32,
        #[serde(default)]
        phase: PhaseMode,
        #[serde(default)]
        offset_steps: i32,
        #[serde(default)]
        context: ContextMode,
        #[serde(default)]
        voice: VoiceSlots,
    },
    /// Set (`Some(events)`) or clear (`None`) a one-off placement-relative step exception.
    SetException {
        placement: Id,
        step: u32,
        #[serde(default)]
        events: Option<Vec<NoteEvent>>,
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
        rack: RackRef,
    },
    SelectEffect {
        device: Id,
    },
    SetParam {
        address: ParamAddress,
        value: f32,
    },
    SetRackPatch {
        rack: Id,
        patch: RackPatch,
    },
    RackAddModule {
        rack: Id,
        zone: u16,
        kind: ModuleKindTag,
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
        to_port: InPort,
        amount: f32,
    },
    RackDisconnectCable {
        rack: Id,
        zone: u16,
        cable: u16,
    },
    RackPinControl {
        rack: Id,
        pin: PanelPin,
    },
    RackUnpinControl {
        rack: Id,
        index: usize,
    },
    RackAddModulator {
        rack: RackRef,
        kind: cadence_core::mixer::RackModKindTag,
        #[serde(default)]
        name: Option<String>,
    },
    RackRemoveModulator {
        rack: RackRef,
        modulator: u16,
    },
    RackSetModulatorBypass {
        rack: RackRef,
        modulator: u16,
        bypassed: bool,
    },
    RackSetModulatorTriggerLane {
        rack: RackRef,
        modulator: u16,
        lane: Option<Id>,
    },
    RackAddModLink {
        rack: RackRef,
        from_mod: u16,
        target: cadence_core::mixer::RackModTarget,
        amount: f32,
    },
    RackRemoveModLink {
        rack: RackRef,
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
    /// Update one or more properties of an existing sidechain duck.
    UpdateDuck {
        duck: Id,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        source_lane: Option<Id>,
        #[serde(default)]
        target: Option<RackRef>,
        #[serde(default)]
        depth: Option<f32>,
        #[serde(default)]
        recovery_ms: Option<f32>,
    },
    AddEffect {
        rack: RackRef,
        kind: String,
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
    SetLaneMuted {
        lane: Id,
        muted: bool,
    },
    SetLaneSolo {
        lane: Id,
        solo: bool,
    },
    SetRackMuted {
        rack: RackRef,
        muted: bool,
    },
    SetRackSolo {
        rack: RackRef,
        solo: bool,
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
    /// Define a section and place its first instance at `start_step`.
    CreateSection {
        name: String,
        start_step: u32,
        length_steps: u32,
    },
    /// Place another instance of an existing section starting at `start_step`.
    PlaceSection {
        section: Id,
        start_step: u32,
    },
    /// Remove a placed section instance from the song without deleting the section definition.
    UnplaceSection {
        instance: Id,
    },
    /// Move a placed section instance (along with its instance-only overrides) to `start_step`.
    MoveSectionInstance {
        instance: Id,
        start_step: u32,
    },
    /// Rename an existing section definition.
    RenameSection {
        section: Id,
        name: String,
    },
    /// Resize an existing section definition in steps (must be a non-zero length).
    ResizeSection {
        section: Id,
        length_steps: u32,
    },
    /// Set or clear a section's key override (`None` inherits the song key).
    SetSectionKey {
        section: Id,
        #[serde(default)]
        key: Option<cadence_core::material::Key>,
    },
    /// Set or clear a section's harmony node override (`None` inherits song harmony).
    SetSectionHarmony {
        section: Id,
        #[serde(default)]
        harmony: Option<Id>,
    },
    /// Set or clear a section's tempo override (`None` inherits song tempo).
    SetSectionTempo {
        section: Id,
        #[serde(default)]
        bpm: Option<f64>,
    },
    /// Set or clear a section's time signature override (`None` inherits song time signature).
    SetSectionTimeSignature {
        section: Id,
        #[serde(default)]
        time_signature: Option<cadence_core::music::TimeSignature>,
    },
    /// Set or clear a section's feel/swing override (`None` inherits song feel).
    SetSectionFeel {
        section: Id,
        #[serde(default)]
        amount: Option<f32>,
    },
    /// Pin (`Some(native)`) or clear (`None`) a section-level parameter value across all instances.
    SetSectionValue {
        section: Id,
        address: ParamAddress,
        #[serde(default)]
        value: Option<f32>,
    },
    /// Replace a section instance's local conductor slot overrides.
    SetInstanceConductor {
        instance: Id,
        conductor: ConductorSlots,
    },
    /// Pin (`Some(native)`) or clear (`None`) an instance-local parameter value override.
    SetInstanceValue {
        instance: Id,
        address: ParamAddress,
        #[serde(default)]
        value: Option<f32>,
    },
    /// Substitute `target` with `replacement` across every visit of `section` (`None` clears).
    SetSectionNodeOverride {
        section: Id,
        target: Id,
        #[serde(default)]
        replacement: Option<Id>,
    },
    /// Substitute `target` with `replacement` inside one visit `instance` (`None` clears).
    SetInstanceNodeOverride {
        instance: Id,
        target: Id,
        #[serde(default)]
        replacement: Option<Id>,
    },
    /// Capture what the song plays at `at_step` (or under the Arrange cursor) into `section`.
    CaptureSection {
        section: Id,
        #[serde(default)]
        at_step: Option<u32>,
    },
    /// Write one instance of `section` back to the song as ordinary placements and remove the instance.
    DetachSection {
        section: Id,
        #[serde(default)]
        at_step: Option<u32>,
    },
    /// Make a section block (explicit `placement` or the selected block) this instance's own override.
    OwnSectionBlock {
        #[serde(default)]
        placement: Option<Id>,
    },
    /// Remove an instance-only override block so the section's shared block plays again.
    RevertSectionBlock {
        placement: Id,
    },
    /// Open placement-relative local exceptions in the Pattern deck for `placement` (or selection).
    OpenLocalScope {
        #[serde(default)]
        placement: Option<Id>,
    },
    /// Silence `lane` over `[start_step, start_step + length_steps)` on an explicit or
    /// covering section/instance sheet (toggling off an exact matching `Item::Silence`), or
    /// clear the span on the Song sheet when outside every section.
    SilenceLane {
        lane: Id,
        start_step: u32,
        length_steps: u32,
        #[serde(default)]
        section: Option<Id>,
        #[serde(default)]
        instance: Option<Id>,
    },
    /// Update one or more properties of an existing placement or section block.
    UpdatePlacement {
        placement: Id,
        #[serde(default)]
        node: Option<Id>,
        #[serde(default)]
        start_step: Option<i32>,
        #[serde(default)]
        length_steps: Option<u32>,
        #[serde(default)]
        phase: Option<PhaseMode>,
        #[serde(default)]
        offset_steps: Option<i32>,
        #[serde(default)]
        context: Option<ContextMode>,
        #[serde(default)]
        voice: Option<VoiceSlots>,
    },
    /// Set the song tempo in BPM.
    SetTempo {
        bpm: f64,
    },
    /// Set the song default time signature (e.g. `4/4`, `3/4`, `6/8`, `7/8`).
    SetTimeSignature {
        time_signature: cadence_core::music::TimeSignature,
    },
    /// Set the song arrangement length in bars.
    SetBars {
        bars: u32,
    },
    /// Set the song musical key (tonic MIDI note and scale interval semitones).
    SetKey {
        root_midi: u8,
        scale: Vec<i8>,
    },
    /// Rename the song title.
    SetTitle {
        title: String,
    },
    /// Update one or more project live-timing settings (launch boundary, edit timing, late tolerance).
    SetTiming {
        #[serde(default)]
        launch: Option<cadence_core::material::Boundary>,
        #[serde(default)]
        edits: Option<cadence_core::material::EditTiming>,
        #[serde(default)]
        late_tolerance_steps: Option<u32>,
    },
    /// Set or clear a Filter effect's rhythmic envelope node source (`None` uses the Groove Bank).
    SetFilterEnvSource {
        device: Id,
        #[serde(default)]
        node: Option<Id>,
    },
    /// Set or clear the song's harmony node (`None` clears song harmony).
    SetSongHarmony {
        #[serde(default)]
        node: Option<Id>,
    },
    /// Set or clear the song's feel/swing amount (`None` resets to straight).
    SetSongFeel {
        #[serde(default)]
        amount: Option<f32>,
    },
    /// Set what playback does when it reaches the end of the song.
    SetEndRule {
        rule: cadence_core::music::EndRule,
    },
    /// Toggle between linear song playback and looping the remembered/selected region.
    ToggleLoop,
    /// Exit any active loop and return to linear song playback.
    DisableLoop,
    /// Clear remembered loop brackets and return to linear song playback.
    ClearLoop,
    /// Activate a loop covering `[start_step, start_step + length_steps)`.
    SetLoopRegion {
        start_step: u32,
        length_steps: u32,
    },
    /// Activate a loop covering the next placed instance of `section`.
    LoopSection {
        section: Id,
    },
    /// Drive any automatable [`ParamAddress`] from a normalized `Values` node.
    AddModulation {
        name: String,
        target: ParamAddress,
        node: Id,
    },
    /// Create a sidechain duck triggered by `source_lane` attenuating `target`.
    AddDuck {
        name: String,
        source_lane: Id,
        target: RackRef,
        depth: f32,
        recovery_ms: f32,
    },
    ClearMeters {
        #[serde(default)]
        rack: Option<RackRef>,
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
    /// Silence all ringing voices & FX tails immediately at the current step and clear overload latches.
    AudioPanic,
    /// Request the host to restart/reopen the active hardware audio stream.
    RestartAudio,
    /// Request the host to rescan hot-plugged OS audio and MIDI devices.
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
    /// Import a supported external song format via `cadence-formats`.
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
    /// Add or update a launchable node slot on `lane`.
    AddLaunchable {
        lane: Id,
        entry: Launchable,
    },
    /// Remove `node` from `lane`'s launch slots.
    DropLaunchable {
        lane: Id,
        node: Id,
    },
    /// Launch a node on `lane` at the launch boundary, or at `at`.
    Launch {
        lane: Id,
        entry: Launchable,
        #[serde(default)]
        at: Option<cadence_core::material::Boundary>,
    },
    Release {
        lane: Id,
        #[serde(default)]
        at: Option<cadence_core::material::Boundary>,
    },
    ReleaseAll {
        #[serde(default)]
        at: Option<cadence_core::material::Boundary>,
    },
    /// Release a playing lane, or relaunch its last node.
    ToggleLane {
        lane: Id,
        #[serde(default)]
        at: Option<cadence_core::material::Boundary>,
    },
    CancelPending {
        #[serde(default)]
        all: bool,
    },
    /// Headless transport: advance the transport as if it played `steps`.
    Advance {
        steps: u64,
    },
    /// Explicitly arm or disarm live take recording.
    SetTakeArmed {
        armed: bool,
    },
    /// Toggle live take recording arm state (`tr`).
    ToggleTakeArmed,
    /// Discard the active or loaded take and clear Take deck marks.
    DiscardTake,
    /// Save the active (or most recently sealed) take to a file.
    SaveTake {
        #[serde(default)]
        path: Option<PathBuf>,
    },
    /// Load a saved `.take.jsonl` performance file into the Take deck via `HostIo`.
    LoadTake {
        path: PathBuf,
    },
    /// Keep active live overrides into the arrangement (`None` = all overriding lanes, `Some(lane)` = that lane).
    KeepOverride {
        #[serde(default)]
        lane: Option<Id>,
    },
    /// Jump song or loop playback to the next placed instance of `section` (optionally at an explicit boundary).
    JumpSection {
        section: Id,
        #[serde(default)]
        at: Option<cadence_core::material::Boundary>,
    },
    /// Keep an inclusive 1-based bar range from the active/last take into the arrangement.
    KeepRange {
        start_bar: usize,
        end_bar: usize,
    },
    /// Collect live gestures without letting them land.
    Stage,
    FinishStaging {
        choice: StageChoice,
    },
    /// Rack zone navigation and authoring actions.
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
    /// Update crop, loop mode/bounds, and loop crossfade on a specific Sampler module.
    SetSamplerRegion {
        rack: Id,
        zone: u16,
        module: u16,
        #[serde(default)]
        sample_start: Option<usize>,
        #[serde(default)]
        sample_end: Option<usize>,
        #[serde(default)]
        loop_mode: Option<cadence_core::rack::SampleLoopMode>,
        #[serde(default)]
        loop_start: Option<usize>,
        #[serde(default)]
        loop_end: Option<usize>,
        #[serde(default)]
        loop_xfade_ms: Option<f32>,
    },
    /// Replace the persisted slice markers on a specific Sampler module.
    SetSamplerSlices {
        rack: Id,
        zone: u16,
        module: u16,
        slices: Vec<cadence_core::sampler::SampleSlice>,
    },
    /// Convert a Sampler module's slice markers into a multi-zone chromatic Rack Kit
    /// (with optional sequential slice `Notes` node + lane placement in one undoable transaction).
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
    /// Losslessly write a Sampler module's loop/root/cue slice markers into its RIFF WAV file on disk.
    WriteSampleRiffMetadata {
        rack: Id,
        zone: u16,
        module: u16,
    },
    /// Process a Sampler module's audio offline (Trim, Normalize, Reverse, Fade In/Out),
    /// writing a new portable WAV into `samples/` and switching the Sampler atomically on Undo.
    ProcessSample {
        rack: Id,
        zone: u16,
        module: u16,
        edit: SampleEditOp,
    },
    /// Resample / bounce a lane, node, or bar range to a portable WAV + playable `Sampler`
    /// or directly into a Rack zone.
    Bounce {
        #[serde(default)]
        scope: Option<BounceScope>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        create_lane: bool,
        #[serde(default)]
        target: Option<BounceTarget>,
    },
    /// Toggle live hardware audio recording (`Idle` -> arm/start, `Armed` -> disarm, `Recording` -> stop).
    ToggleAudioRecord,
    /// Arm or start live hardware audio input recording with explicit or smart-default options.
    StartAudioRecord {
        #[serde(default)]
        mode: Option<RecordingMode>,
        #[serde(default)]
        target: Option<BounceTarget>,
        #[serde(default)]
        place_in_arrange: Option<bool>,
        #[serde(default)]
        bars: Option<usize>,
        #[serde(default)]
        name: Option<String>,
    },
    /// Stop an active audio recording cleanly and finalize the 24-bit WAV clip.
    StopAudioRecord,
    /// Cancel an armed or active audio recording immediately without writing a WAV.
    CancelAudioRecord,
    /// Cycle software input monitoring (`Off` -> `Auto (Armed)` -> `On`).
    CycleInputMonitor,
    /// Switch the active built-in MIDI controller profile (`generic`, `standard_cc`, `minilab3_daw`).
    SetMidiProfile {
        profile: String,
    },
    /// Set the hardware MIDI pad performance mode (`Notes`, `Sections`, or `Mutes`).
    SetMidiPadMode {
        mode: cadence_core::midi_map::MidiPadMode,
    },
    /// Enable or disable soft MIDI parameter pickup (value catch-up).
    SetMidiPickup {
        enabled: bool,
    },
    /// Configure live audio input device, channel routing mode, latency trim, and software monitoring.
    ConfigureAudioInput {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_double_option"
        )]
        device: Option<Option<String>>,
        #[serde(default)]
        mode: Option<cadence_core::runtime::AudioInputMode>,
        #[serde(default)]
        latency_ms: Option<f32>,
        #[serde(default)]
        monitor: Option<cadence_core::runtime::InputMonitorMode>,
    },
    /// Set an assignable Project Macro (`0..8`) normalized value (`0.0..=1.0`).
    SetMacro {
        index: u8,
        value: f32,
    },
    /// Give any valid parameter address a live value (`0.0..=1.0`) heard in place of its written
    /// or driven value, or release it when `value` is absent. Not an edit: the song is unchanged.
    LiveValue {
        target: ParamAddress,
        #[serde(default)]
        value: Option<f32>,
    },
    /// Release every live value, returning each parameter to its written or driven value.
    ReleaseLiveValues,
    /// Keep one live value into the document: by default (`flatten: false`) inserts a held
    /// breakpoint at the current step if a curve drives `target` or writes the constant otherwise;
    /// when `flatten: true`, writes the constant directly.
    KeepLiveValue {
        target: ParamAddress,
        #[serde(default)]
        flatten: bool,
    },
    /// Keep all active live values into the document (same `flatten` semantics as `KeepLiveValue`).
    KeepAllLiveValues {
        #[serde(default)]
        flatten: bool,
    },
    /// Rename (or initialize) an assignable Project Macro (`0..8`).
    RenameMacro {
        index: u8,
        name: String,
    },
    /// Bind a normalized target parameter range (`min..max` in `0.0..=1.0`, allowing `min > max`) onto a Project Macro.
    BindMacro {
        index: u8,
        target: ParamAddress,
        min: f32,
        max: f32,
    },
    /// Remove a binding from a Project Macro by 0-based binding index, or `None` to remove all bindings.
    UnbindMacro {
        index: u8,
        #[serde(default)]
        binding: Option<usize>,
    },
    /// Clear/remove a Project Macro slot (`0..8`).
    ClearMacro {
        index: u8,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub id: Option<serde_json::Value>,
    #[serde(default)]
    pub expected_revision: Option<u64>,
    #[serde(default)]
    pub compact: bool,
    pub action: Action,
}
