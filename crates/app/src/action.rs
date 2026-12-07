//! Complete strongly typed [`Action`] protocol (`docs/spec/protocols.md` §1) and
//! side-effect [`AppOutcome`] / [`HostCommand`] boundary contracts.

use cadence_core::graph::{
    ActivationSpec, CurvePoint, GroupId, GroupScope, InPort, NodeBody, NodeId, NoteSpan, OutPort,
    ParamId, ParamTarget, PitchSpec, Project, SafeTag, ScaleSpec, SectionDelta, SubgraphPreset,
    UpdatePolicy, WireId, WirePayload,
};
use cadence_core::midi_map::{MidiSource, MidiTarget, MidiValueMode};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::runtime::{
    AudioInputMode, AudioInputRequest, AudioStreamRequest, InputMonitorMode, TransportIntent,
};
use cadence_core::sampler::{SampleLoopMode, SamplePreview, SampleSlice};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Normalized `[0.0, 1.0]` float or unit-suffixed string (`"440Hz"`, `"-3dB"`) parsed via `ValueScale`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValueInput {
    Norm(f32),
    Text(String),
}

impl From<f32> for ParamValueInput {
    #[inline]
    fn from(v: f32) -> Self {
        Self::Norm(v)
    }
}

impl From<&str> for ParamValueInput {
    #[inline]
    fn from(s: &str) -> Self {
        Self::Text(s.to_string())
    }
}

impl From<String> for ParamValueInput {
    #[inline]
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}

/// Source selector for `Action::CloneSubgraph` (`Y` / `P`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SubgraphRef {
    Node { node: NodeId },
    Group { group: GroupId },
    Selection { nodes: BTreeSet<NodeId> },
}

/// Destructive or analytical offline sample buffer operation (`dsp::slice::*`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SampleBufferOp {
    Trim {
        start_frame: usize,
        end_frame: usize,
    },
    Normalize {
        target_dbfs: f32,
    },
    Reverse,
    FadeIn {
        start_frame: usize,
        end_frame: usize,
        fade_frames: usize,
    },
    FadeOut {
        start_frame: usize,
        end_frame: usize,
        fade_frames: usize,
    },
    SliceTransients {
        sensitivity: f32,
        min_gap_ms: f32,
        max_slices: usize,
    },
    SliceGrid {
        divisions: usize,
        snap_zero: bool,
    },
}

/// Serializable audio stream configuration payload for `Action::ConfigureAudioInput` / Settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioStreamConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer_frames: Option<u32>,
}

/// Serializable audio input configuration payload for `Action::ConfigureAudioInput`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioInputConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_device: Option<String>,
    #[serde(default)]
    pub mode: AudioInputMode,
    #[serde(default)]
    pub monitor: InputMonitorMode,
}

/// Typed machine-control and interactive mutation command (`#[serde(tag = "op", rename_all = "snake_case")]`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    // 1. Session & transactions
    GetState {
        #[serde(default)]
        compact: bool,
    },
    Transaction {
        actions: Vec<Action>,
    },
    Undo,
    Redo,
    New {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    Save {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<PathBuf>,
    },
    SaveBundle {
        dir: PathBuf,
    },
    Load {
        path: PathBuf,
    },
    Export {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bars: Option<(u32, u32)>,
        #[serde(default)]
        stems: bool,
    },
    ImportExternal {
        path: PathBuf,
    },
    LoadGrooveBank {
        path: PathBuf,
    },
    ReloadGrooveBank,

    // 2. Project metadata
    SetTitle {
        title: String,
    },
    SetTempo {
        bpm: f64,
    },
    SetTimeSignature {
        time_signature: TimeSignature,
    },
    SetKey {
        scale: ScaleSpec,
    },
    SetSwing {
        swing: f32,
    },
    SetEndRule {
        end_rule: EndRule,
    },
    SetStartSection {
        section: NodeId,
    },

    // 3. Graph nodes, wires & groups
    CreateNode {
        name: String,
        body: NodeBody,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<GroupId>,
    },
    RenameNode {
        node: NodeId,
        name: String,
    },
    DeleteNode {
        node: NodeId,
    },
    DissolveNode {
        node: NodeId,
    },
    SpliceNode {
        wire: WireId,
        name: String,
        body: NodeBody,
    },
    CloneSubgraph {
        source: SubgraphRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attach_to: Option<(NodeId, InPort)>,
    },
    InsertPreset {
        preset: SubgraphPreset,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attach_to: Option<(NodeId, InPort)>,
    },
    ForkFilterGroove {
        filter_node: NodeId,
    },
    FreezeNode {
        node: NodeId,
    },
    SetNodeMute {
        node: NodeId,
        muted: bool,
    },
    SetNodeSolo {
        node: NodeId,
        solo: bool,
    },
    ConnectWire {
        from: (NodeId, OutPort),
        to: (NodeId, InPort),
        payload: WirePayload,
    },
    UpdateWire {
        wire: WireId,
        payload: WirePayload,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        muted: Option<bool>,
    },
    DisconnectWire {
        wire: WireId,
    },
    WrapGroup {
        name: String,
        scope: GroupScope,
        members: BTreeSet<NodeId>,
    },
    UnwrapGroup {
        group: GroupId,
    },
    RenameGroup {
        group: GroupId,
        name: String,
    },
    SetGroupScope {
        group: GroupId,
        scope: GroupScope,
    },
    SetGroupMembers {
        group: GroupId,
        members: BTreeSet<NodeId>,
    },
    ToggleGroupFold {
        group: GroupId,
    },
    PinGroupMacro {
        group: GroupId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preferred_tag: Option<SafeTag>,
        label: String,
        node: NodeId,
        param: ParamId,
    },

    // 4. Parameters, Macros, Leaf Contents & Live Performance
    SetParam {
        target: ParamTarget,
        value: ParamValueInput,
    },
    ResetParam {
        target: ParamTarget,
    },
    BindParamToMacro {
        target: ParamTarget,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        macro_node: Option<NodeId>,
        #[serde(default = "default_half")]
        amount: f32,
    },
    AttachModulator {
        target: ParamTarget,
        name: String,
        body: NodeBody,
        #[serde(default = "default_half")]
        amount: f32,
    },
    SetNote {
        node: NodeId,
        note: NoteSpan,
    },
    SetNotesEvents {
        node: NodeId,
        events: Vec<NoteSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        coalesce_step: Option<u16>,
    },
    DeleteNote {
        node: NodeId,
        step: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<PitchSpec>,
    },
    SetNotePitch {
        node: NodeId,
        step: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_pitch: Option<PitchSpec>,
        pitch: PitchSpec,
    },
    SetNoteParamLock {
        node: NodeId,
        step: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<PitchSpec>,
        target: ParamTarget,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        norm: Option<f32>,
    },
    SetEuclidPitch {
        node: NodeId,
        pitch: PitchSpec,
    },
    SetCurvePoint {
        node: NodeId,
        point: CurvePoint,
    },
    MoveCurvePoint {
        node: NodeId,
        index: usize,
        step_pos: f32,
        value: f32,
    },
    DeleteCurvePoint {
        node: NodeId,
        index: usize,
    },
    SetSectionBase {
        section: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_section: Option<NodeId>,
    },
    SetSectionKey {
        section: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<ScaleSpec>,
    },
    SetSectionMeter {
        section: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_signature: Option<TimeSignature>,
    },
    SetSectionLoop {
        section: NodeId,
        passes: u8,
    },
    SetSectionFlags {
        section: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_segno: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_coda: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_fine: Option<bool>,
    },
    SetSectionDelta {
        section: NodeId,
        delta: SectionDelta,
        #[serde(default)]
        remove: bool,
    },
    /// Upsert (`activation: Some(spec)`) or remove (`activation: None`) the
    /// `Section.Activate -> target.ScoreActivate` smart wire for `pass`.
    SetSectionActivation {
        section: NodeId,
        target: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pass: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activation: Option<ActivationSpec>,
    },
    /// Toggle pre-fader vs post-fader tapping on an audio send wire.
    SetWirePreFader {
        wire: WireId,
        pre_fader: bool,
    },
    /// Attach or reorder a studio effect node in a Bus's owned insert chain.
    AttachBusInsert {
        bus: NodeId,
        fx: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Detach a studio effect node from a Bus's owned insert chain (leaving the node intact).
    DetachBusInsert {
        bus: NodeId,
        fx: NodeId,
    },
    LoadSample {
        node: NodeId,
        path: String,
    },
    SetSamplerRegion {
        node: NodeId,
        sample_start: usize,
        sample_end: usize,
        #[serde(default)]
        loop_mode: SampleLoopMode,
        #[serde(default)]
        loop_start: usize,
        #[serde(default)]
        loop_end: usize,
        #[serde(default)]
        loop_xfade_ms: f32,
    },
    SetSamplerSlices {
        node: NodeId,
        slices: Vec<SampleSlice>,
    },
    MoveSamplerSlice {
        node: NodeId,
        index: usize,
        frame: usize,
    },
    ProcessSample {
        node: NodeId,
        operation: SampleBufferOp,
    },
    CueSection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pass: Option<u8>,
    },
    SetVamp {
        enabled: bool,
    },
    SetFollow {
        enabled: bool,
    },
    SetPlay {
        playing: bool,
    },
    SeekStep {
        step: u64,
    },
    ClearClips,
    AuditionNode {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
    },
    LiveValue {
        target: ParamTarget,
        norm: f32,
    },
    ReleaseLiveValues,
    KeepLiveValues,
    ArmMidiLearn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<MidiTarget>,
    },
    BindMidi {
        source: MidiSource,
        #[serde(default)]
        mode: MidiValueMode,
        target: MidiTarget,
    },
    UnbindMidi {
        id: u64,
    },
    ToggleAudioRecord {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        armed: Option<bool>,
    },
    ConfigureAudioInput {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stream: Option<AudioStreamConfig>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<AudioInputConfig>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        latency_trim_ms: Option<f32>,
    },
}

fn default_half() -> f32 {
    0.5
}

/// Unified last-write-wins audition/preview request executed by the host audio bridge.
#[derive(Clone, Debug)]
pub enum AuditionCommand {
    Stop,
    Node(NodeId),
    Sample(SamplePreview),
    TestTone,
}

/// Host/engine side-effect command emitted by [`crate::App`] in response to actions or keys.
#[derive(Clone, Debug)]
pub enum HostCommand {
    Transport(TransportIntent),
    Audition(AuditionCommand),
    LiveNoteOn {
        target: NodeId,
        midi_note: u8,
        velocity: f32,
    },
    LiveNoteOff {
        target: NodeId,
        midi_note: u8,
    },
    /// Finite-gate one-shot live chord/note preview (never leaves sustained voices held).
    LiveNotePreview {
        target: NodeId,
        midi_note: u8,
        velocity: f32,
    },
    AllNotesOff,
    ClearClips,
    ExportWav {
        path: PathBuf,
        bars: Option<(u32, u32)>,
        stems: bool,
    },
    ReconfigureAudioStream(AudioStreamRequest),
    ReconfigureAudioInput {
        request: AudioInputRequest,
        latency_trim_ms: f32,
    },
    SetCaptureArmed(bool),
    PromptOpenProject,
    PromptSaveProject,
    PromptSaveProjectAs,
    PromptExportWav {
        stems: bool,
    },
    PromptImportExternal,
    PromptPickFolder,
    Quit,
}

/// Strongly typed session snapshot returned by `Action::GetState`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateReport {
    pub revision: u64,
    pub dirty: bool,
    pub mode: String,
    pub title: String,
    pub bpm: f64,
    pub active_bpm: f64,
    pub time_signature: TimeSignature,
    pub active_time_signature: TimeSignature,
    pub playing: bool,
    pub step: u64,
    pub center_node: NodeId,
    pub active_section: NodeId,
    pub nodes: usize,
    pub wires: usize,
    pub groups: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<Project>,
}

/// Result returned by [`crate::App::apply`] and [`crate::App::handle_key`].
#[derive(Clone, Debug, Default)]
pub struct AppOutcome {
    pub revision: u64,
    pub dirty: bool,
    pub quit: bool,
    pub commands: Vec<HostCommand>,
    pub state: Option<StateReport>,
    pub created_node: Option<NodeId>,
    pub created_wire: Option<WireId>,
    pub created_group: Option<GroupId>,
    /// True when sample paths/buffers or whole-project loads require rebuilding `SampleBank`.
    pub samples_changed: bool,
    /// Present when this outcome mutated strictly a single parameter (`SetParam` / `ResetParam`),
    /// enabling Tier-0 (`Continuous`) / Tier-1 (`OnTrigger`) fast paths and lightweight take logs.
    pub mutated_param: Option<(ParamTarget, f32, UpdatePolicy)>,
    /// Flag set when any non-parameter mutation occurred so `merge` never
    /// misclassifies a mixed batch as a single-parameter fast path.
    pub non_param_mutation: bool,
}

impl AppOutcome {
    pub fn merge(&mut self, other: Self) {
        let self_had_non_param = self.non_param_mutation;
        let other_had_non_param = other.non_param_mutation;
        self.revision = other.revision;
        self.dirty = other.dirty;
        self.quit |= other.quit;
        self.commands.extend(other.commands);
        if other.state.is_some() {
            self.state = other.state;
        }
        if other.created_node.is_some() {
            self.created_node = other.created_node;
        }
        if other.created_wire.is_some() {
            self.created_wire = other.created_wire;
        }
        if other.created_group.is_some() {
            self.created_group = other.created_group;
        }
        self.samples_changed |= other.samples_changed;
        self.non_param_mutation |= other_had_non_param
            || other.created_node.is_some()
            || other.created_wire.is_some()
            || other.created_group.is_some()
            || self.samples_changed;
        if self.non_param_mutation {
            self.mutated_param = None;
        } else {
            match (self.mutated_param, other.mutated_param) {
                (None, Some(m)) if !self_had_non_param => self.mutated_param = Some(m),
                (Some((t1, _, _)), Some((t2, n2, p2))) if t1 == t2 && !other_had_non_param => {
                    self.mutated_param = Some((t2, n2, p2));
                }
                (Some(_), Some(_)) => {
                    self.mutated_param = None;
                    self.non_param_mutation = true;
                }
                _ => {}
            }
        }
    }
}
