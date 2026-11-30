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

/// What a placed part plays: an instrument that exists, shared with every lane that already
/// plays it, or a new instrument on its own channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacedSound {
    Instrument(Id),
    #[serde(untagged)]
    New(workflow::SoundChoice),
}

/// What reads a chain: a part's pattern, or the main input of a derived pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainSite {
    Part(Id),
    Pattern(Id),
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
        instrument: Id,
        path: PathBuf,
    },
    Inspect {
        #[serde(default)]
        pattern: Option<Id>,
    },
    Edit {
        edit: Edit,
    },
    Transaction {
        edits: Vec<Edit>,
    },
    CreatePattern {
        name: String,
        kind: PatternKind,
    },
    CreateLane {
        name: String,
    },
    CreateInstrument {
        name: String,
        sound: workflow::SoundChoice,
        #[serde(default)]
        channel: Option<Id>,
    },
    CreatePart {
        name: String,
        pattern: Id,
        instrument: Id,
        #[serde(default)]
        transpose: Option<i8>,
        #[serde(default)]
        velocity_scale: Option<f32>,
    },
    Place {
        part: Id,
        lane: Id,
        start_step: u32,
        length_steps: u32,
        #[serde(default)]
        phase: PhaseMode,
        #[serde(default)]
        offset_steps: i32,
    },
    PlacedPart {
        name: String,
        sound: PlacedSound,
        notes: Vec<Step>,
        #[serde(default)]
        start_step: u32,
        #[serde(default)]
        length_steps: Option<u32>,
        #[serde(default)]
        transpose: Option<i8>,
        #[serde(default)]
        velocity_scale: Option<f32>,
    },
    Fork {
        source: Id,
        name: String,
    },
    Freeze {
        source: Id,
        name: String,
        start: i64,
        length: usize,
    },
    /// Add a transform between `site` and what it reads. The main input of `kind` is
    /// replaced by what `site` reads now; without a `name` one is made from that input
    /// and the transform.
    Wrap {
        site: ChainSite,
        kind: PatternKind,
        #[serde(default)]
        name: Option<String>,
    },
    /// Remove the transform `site` reads, so that `site` reads the transform's main input.
    /// The transform is deleted when nothing else reads it.
    Unwrap {
        site: ChainSite,
    },
    /// Swap two adjacent compatible transforms in the chain read by `site` (`delta` `-1` moves
    /// earlier toward the source, `+1` moves later toward `site`). Refuses when either transform
    /// is shared by more than one reader or when the swapped order is type-incompatible.
    ReorderChain {
        site: ChainSite,
        index: usize,
        delta: i8,
    },
    /// Extract a literal `Rhythm` pattern from a `Notes` pattern into a new pattern.
    ExtractRhythm {
        pattern: Id,
        #[serde(default)]
        name: Option<String>,
    },
    /// Extract a literal `Values(Degrees)` contour from a `Notes` pattern into a new pattern.
    ExtractContour {
        pattern: Id,
        #[serde(default)]
        name: Option<String>,
    },
    SelectPattern {
        pattern: Id,
    },
    SelectLane {
        lane: Id,
    },
    SelectPlacement {
        placement: Id,
    },
    SelectInstrument {
        instrument: Id,
    },
    SelectChannel {
        channel: ChannelRef,
    },
    SelectEffect {
        device: Id,
    },
    SelectPart {
        part: Id,
    },
    SetParam {
        address: ParamAddress,
        value: f32,
    },
    SetRack {
        instrument: Id,
        rack: RackPatch,
    },
    RackAddModule {
        instrument: Id,
        zone: u16,
        kind: ModuleKindTag,
        #[serde(default)]
        name: Option<String>,
    },
    RackRemoveModule {
        instrument: Id,
        zone: u16,
        module: u16,
    },
    RackRenameModule {
        instrument: Id,
        zone: u16,
        module: u16,
        name: String,
    },
    RackConnectCable {
        instrument: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        amount: f32,
    },
    RackDisconnectCable {
        instrument: Id,
        zone: u16,
        cable: u16,
    },
    RackPinControl {
        instrument: Id,
        pin: PanelPin,
    },
    RackUnpinControl {
        instrument: Id,
        index: usize,
    },
    LoadPreset {
        instrument: Id,
        preset: String,
    },
    RenameInstrument {
        instrument: Id,
        name: String,
    },
    RenamePattern {
        pattern: Id,
        name: String,
    },
    RenamePart {
        part: Id,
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
    DeleteInstrument {
        instrument: Id,
    },
    DeletePattern {
        pattern: Id,
    },
    DeletePart {
        part: Id,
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
    /// Update one or more properties of an existing part.
    UpdatePart {
        part: Id,
        #[serde(default)]
        pattern: Option<Id>,
        #[serde(default)]
        instrument: Option<Id>,
        #[serde(default)]
        transpose: Option<i16>,
        #[serde(default)]
        velocity_scale: Option<f32>,
    },
    /// Update one or more properties of an existing sidechain duck.
    UpdateDuck {
        duck: Id,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        source_part: Option<Id>,
        #[serde(default)]
        target: Option<ChannelRef>,
        #[serde(default)]
        depth: Option<f32>,
        #[serde(default)]
        recovery_ms: Option<f32>,
    },
    CreateChannel {
        name: String,
        kind: ChannelKind,
    },
    RenameChannel {
        channel: Id,
        name: String,
    },
    DeleteChannel {
        channel: Id,
    },
    AddEffect {
        channel: ChannelRef,
        kind: String,
    },
    DeleteEffect {
        device: Id,
    },
    MoveEffect {
        device: Id,
        channel: ChannelRef,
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
    RouteInstrument {
        instrument: Id,
        channel: Id,
    },
    SetLaneMuted {
        lane: Id,
        muted: bool,
    },
    SetLaneSolo {
        lane: Id,
        solo: bool,
    },
    SetChannelMuted {
        channel: ChannelRef,
        muted: bool,
    },
    SetChannelSolo {
        channel: ChannelRef,
        solo: bool,
    },
    SetChannelOutput {
        channel: Id,
        output: ChannelRef,
    },
    SetChannelSend {
        channel: Id,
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
    /// Set or clear a section's harmony pattern override (`None` inherits song harmony).
    SetSectionHarmony {
        section: Id,
        #[serde(default)]
        harmony: Option<Id>,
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
        start_step: Option<i32>,
        #[serde(default)]
        length_steps: Option<u32>,
        #[serde(default)]
        part: Option<Id>,
        #[serde(default)]
        phase: Option<PhaseMode>,
        #[serde(default)]
        offset_steps: Option<i32>,
    },
    /// Set the song tempo in BPM.
    SetTempo {
        bpm: f64,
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
    /// Set interpolation mode (`Hold` or `Ramp`) on a normalized `Values` pattern.
    SetValueMode {
        pattern: Id,
        mode: ValueMode,
    },
    /// Resize a literal `Notes`, `Rhythm`, or `Values` pattern to `length` steps.
    ResizePattern {
        pattern: Id,
        length: u32,
    },
    /// Set or clear a Filter effect's rhythmic envelope pattern source (`None` uses the Groove Bank).
    SetFilterEnvSource {
        device: Id,
        #[serde(default)]
        pattern: Option<Id>,
    },
    /// Bind a normalized `Values` pattern to a per-note instrument parameter on a part.
    AddPartParamLink {
        part: Id,
        param: String,
        source: Id,
    },
    /// Remove a per-note parameter link from a part.
    RemovePartParamLink {
        part: Id,
        param: String,
    },
    /// Set or clear the song's harmony pattern (`None` clears song harmony).
    SetSongHarmony {
        #[serde(default)]
        pattern: Option<Id>,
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
    CreateModulation {
        name: String,
        target: ModulationTarget,
        pattern: Id,
    },
    CreateDuck {
        name: String,
        source_part: Id,
        target: ChannelRef,
        depth: f32,
        recovery_ms: f32,
    },
    ClearMeters {
        #[serde(default)]
        channel: Option<ChannelRef>,
    },
    Audition {
        pattern: Id,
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
    ImportRbs {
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
    AddLanePart {
        lane: Id,
        entry: LanePart,
    },
    DropLanePart {
        lane: Id,
        part: Id,
    },
    /// Launch a part on a lane at the launch boundary, or at `at`.
    Launch {
        lane: Id,
        part: LanePart,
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
    /// Release a playing lane, or relaunch its last part.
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
    /// Load a saved `.take.jsonl` performance file into the Take deck (`gt`) via `HostIo`.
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
        instrument: Option<Id>,
        zone: String,
    },
    ZoneStep {
        #[serde(default)]
        instrument: Option<Id>,
        delta: isize,
    },
    ZoneAdd {
        #[serde(default)]
        instrument: Option<Id>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        midi: Option<u8>,
        #[serde(default)]
        sample_path: Option<String>,
    },
    ZoneDuplicate {
        #[serde(default)]
        instrument: Option<Id>,
        #[serde(default)]
        name: Option<String>,
    },
    ZoneRemove {
        #[serde(default)]
        instrument: Option<Id>,
    },
    ZoneSetSample {
        #[serde(default)]
        instrument: Option<Id>,
        path: String,
    },
    ZoneLoadPreset {
        #[serde(default)]
        instrument: Option<Id>,
        preset: String,
    },
    ZoneRename {
        #[serde(default)]
        instrument: Option<Id>,
        name: String,
    },
    ZoneSetRange {
        #[serde(default)]
        instrument: Option<Id>,
        low_midi: u8,
        high_midi: u8,
        #[serde(default)]
        root_midi: Option<u8>,
    },
    ZoneSetVelocity {
        #[serde(default)]
        instrument: Option<Id>,
        low_vel: f32,
        high_vel: f32,
    },
    ZoneSetChoke {
        #[serde(default)]
        instrument: Option<Id>,
        choke_group: Option<u8>,
    },
    ZoneImportFolder {
        #[serde(default)]
        instrument: Option<Id>,
        folder: String,
    },
    /// Update crop, loop mode/bounds, and loop crossfade on a specific Sampler module.
    SetSamplerRegion {
        instrument: Id,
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
        instrument: Id,
        zone: u16,
        module: u16,
        slices: Vec<cadence_core::sampler::SampleSlice>,
    },
    /// Convert a Sampler module's slice markers into a multi-zone chromatic Rack Kit
    /// (with optional sequential slice Pattern + Arrange Placement in one undoable transaction).
    SliceToRackKit {
        instrument: Id,
        zone: u16,
        module: u16,
        #[serde(default)]
        replace_existing: bool,
        #[serde(default)]
        create_pattern: bool,
        #[serde(default)]
        choke_group: Option<u8>,
        #[serde(default)]
        kit_name: Option<String>,
    },
    /// Losslessly write a Sampler module's loop/root/cue slice markers into its RIFF WAV file on disk.
    WriteSampleRiffMetadata {
        instrument: Id,
        zone: u16,
        module: u16,
    },
    /// Process a Sampler module's audio offline (Trim, Normalize, Reverse, Fade In/Out),
    /// writing a new portable WAV into `samples/` and switching the Sampler atomically on Undo.
    ProcessSample {
        instrument: Id,
        zone: u16,
        module: u16,
        edit: SampleEditOp,
    },
    /// Resample / bounce a part, pattern, or bar range to a portable WAV + playable `Sampler`
    /// or directly into a Rack zone.
    Bounce {
        #[serde(default)]
        scope: Option<BounceScope>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        create_part: bool,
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
    /// Give a driven parameter a live value (`0.0..=1.0`) heard in place of its curve, or
    /// release it to the curve when `value` is absent. Not an edit: the song is unchanged.
    LiveValue {
        target: ModulationTarget,
        #[serde(default)]
        value: Option<f32>,
    },
    /// Release every live value, returning each parameter to its curve.
    ReleaseLiveValues,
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
