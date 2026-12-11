//! Session/controller for the retained material workspace.
//! Musical edits pass through one validated transaction; key input is an adapter.
use crate::drafts::{Draft, DraftOutcome, DraftView, WorkflowDraft, WorkflowKind};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::{load_project_samples_with, SampleIssue};
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::follow::FollowState;
use cadence_core::material::{self, Audition, Block, BlockKind, Home, AUDITION_RACK_ID};
use cadence_core::mixer::{
    Duck, EffectDevice, EffectParam, LiveFlags, OutParam, Rack, RackRef, RackRole, RackSend,
};
use cadence_core::presets::{InstrumentPreset, PresetCatalog, INSTRUMENT_PRESET_VERSION};
use cadence_core::rack::{
    module_sample_key, InPort, ModuleKind, ModuleKindTag, ModuleParam, PanelPin, PatchCable,
    RackModule, RackParam, RackPatch, RackTemplate, RackZone, ZoneParam,
};
use cadence_core::runtime::{SampleBank, TransportIntent};
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::score::ScoreWindow;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
const HISTORY_LIMIT: usize = 128;
pub use cadence_core::store::MAX_PROJECT_BYTES;

pub use cadence_core::material::{
    ArpMode, Boundary, ConductorSlots, Consumer, ContextMode, Edit, EditTiming, EventOrigin, Id,
    Item, Key, Lane, Launchable, LiveTiming, Modulation, Node, NodeBody, NodeType, NodeValue,
    PhaseMode, Placement, Project, Section, SectionInstance, TransformOp, ValuePoint, ValueUnit,
    VoiceSlots,
};
pub use cadence_core::mixer::{
    OutParam as AppOutParam, Rack as SoundRack, RackRef as SoundRackRef, RackRole as SoundRackRole,
};
pub use cadence_core::music::{ChordTone, EndRule, NoteEvent, Pitch, StepChange, StepCondition};
pub use cadence_core::params::{
    AddressClass, ConductorSlotParam, EntityRef, InstrumentParam, NodeParam, ParamRef, ParamSpec,
    ValueMode, VoiceSlotParam,
};

mod action;
mod apply;
mod arrangement;
mod bounce;
mod browser;
mod clipboard;
pub(crate) mod commands;
mod controls;
mod decks;
mod devices;
mod document;
pub mod drafts;
mod editing;
mod file_hub;
mod follow;
mod groove_browser;
mod hints;
pub mod host_io;
mod input;
pub mod keys;
pub mod layout;
mod links_ui;
mod macros;
mod midi;
mod navigation;
mod overrides;
mod palette;
mod param_ops;
mod perform;
pub mod phrase_bloom;
mod picker;
pub mod pointer;
mod preset_browser;
mod preview;
mod preview_browser;
pub mod rack;
pub mod radial;
mod recording;
mod sample_deck;
mod sections;
pub mod selection;
mod song_props;
mod state;
mod transport;
mod value_editor;
mod verbs;
pub mod view;
mod zones;

pub use action::{Action, ChainSite, PlacedSound, Request, SampleEditOp};
pub use arrangement::{ArrangeView, EventInspectionView, EventSourceView};
pub use bounce::{BounceRequest, BounceScope, BounceTarget};
pub use browser::{BrowserEntryView, BrowserView};
pub use controls::{Control, ControlTarget};
pub use devices::{
    format_buffer_latency, format_sample_rate, AudioDeckRow, AudioDevicesState, DevicesTab,
};
pub use document::{load_document, load_document_with_io, load_project, load_project_with_io};
pub use drafts::pattern as authoring;
pub use drafts::workflow;
pub use editing::snap_note_gate;
pub use file_hub::{
    ExportMode, ExportScopeKind, ExportSummary, FileDialogRequest, FileEntryKind, FileHubTab,
};
pub use groove_browser::{GrooveBrowserItemView, GrooveBrowserPreview, GrooveBrowserView};
pub use host_io::{
    find_import_format_by_ext, find_import_format_for_path, CoreHostIo, DirEntryInfo, HostIo,
    ImportFormatSpec, ImportedProject, MemoryHostIo,
};
pub use input::{format_key_stroke, normalize_shifted_key, parse_key_stroke};
pub use keys::{DecodedKey, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeySequence, KeyStep};
pub use layout::DeckKind;
pub use midi::{MidiConnectRequest, MidiLogEntry};
pub use palette::{PaletteCategoryTone, PaletteItemView, PaletteView};
pub use perform::{StageChoice, LANE_KEYS, SECTION_KEYS};
pub use picker::PickerView;
pub use pointer::{BankPane, PointerDragSession, PointerOp};
pub use preset_browser::{PresetBrowserItemView, PresetBrowserView};
pub use preview::AUDITION_STOP_HINT;
pub use rack::{RackChainFocus, RackTab};
pub use radial::{
    cap_petals_with_overflow, is_safe_radial_tag, BranchPatternPreset, PatternQuickTransform,
    PlacementQuickWrap, QuantizeMode, RadialCommand, RadialLeader, RadialMenuState, RadialOrigin,
    RadialPetal, RadialPetalKind, RadialRing, RadialTarget, RootMaterialKind, SafeTag,
    MAX_RADIAL_PETALS, RESERVED_RADIAL_TAGS,
};
pub use recording::{
    CompletedRecording, RecordingHostCommand, RecordingMode, RecordingRequest, RecordingState,
    StartRecordingOpts,
};
pub use song_props::{SongPropRow, SongPropRowView, SongPropertiesView};
pub use state::{
    ArrangeUiState, AssetCatalogs, HelpUiState, MidiState, RackUiState, SampleDeckUiState,
    SampleToolbarField, SettingsUiState, TakeSession, ViewState,
};
pub use transport::Transport;
pub use value_editor::{ValueCursorView, ValueInputView};
pub use view::HelpTab;
pub use zones::ZoneControl;

use browser::BrowserTarget;
use cadence_core::arrangement_view::EventKey;
pub use document::Document;
use document::{absolute_parent_with_io, HistoryStep};
use input::Input;
use state::{ActiveOverlay, OverlayStack, WorkspaceMode};

/// Which graph the Graph deck shows: sound from parts to the master, or music from where
/// it is written to where it is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphMode {
    #[default]
    Signal,
    Composition,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Workspace {
    #[default]
    Arrange,
    Pattern,
    Mixer,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    Library,
    #[default]
    Canvas,
    Inspector,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", content = "id", rename_all = "snake_case")]
pub enum EditScope {
    #[default]
    Definition,
    Placement(Id),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectStageMode {
    #[default]
    Orbit,
    Roll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum Detail {
    #[default]
    None,
    Lane(Id),
    Placement(Id),
    Section(Id),
    Rack(RackRef),
    Effect(Id),
}

/// Focused interactive slot within the selected rack strip on the Mixer deck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "slot", content = "index", rename_all = "snake_case")]
pub enum MixerSlot {
    #[default]
    Fader,
    Pan,
    Insert(usize),
    Send(usize),
    Output,
    Duck(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConfirmAction {
    Quit,
    New(Option<String>),
    Open(PathBuf),
    ImportExternal(PathBuf),
    LoadTake(PathBuf),
    DeleteRack(Id),
    DeleteEffect(Id),
    DeleteNode(Id),
    DeleteLane(Id),
    DeleteSection(Id),
    DiscardTake,
    ClearMidiMappings,
    SwitchMidiProfile(String),
}
#[derive(Clone, Copy, Debug)]
struct ArrangeNav {
    view: ArrangeView,
    step: u32,
    event: Option<EventKey>,
    pitch_anchor: Option<u8>,
    source_cursor: usize,
    inspecting: bool,
}

#[derive(Clone, Copy, Debug)]
struct SelectionNav {
    scope: EditScope,
    node: Option<Id>,
    lane: Option<Id>,
    placement: Option<Id>,
    rack: RackRef,
}

#[derive(Clone, Copy, Debug)]
struct CursorNav {
    step: usize,
    note_voice: usize,
    control: usize,
    source: usize,
    mixer_slot: MixerSlot,
    macro_binding: Option<usize>,
}

/// Navigation history is session state, separate from musical undo.
#[derive(Clone, Debug)]
pub(crate) struct Navigation {
    layout: layout::Layout,
    arrange: ArrangeNav,
    selection: SelectionNav,
    cursors: CursorNav,
    rack_ui: RackUiState,
    query: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackNoteOn {
    pub rack_id: Id,
    pub midi: u8,
    pub velocity: f32,
    pub sustain: bool,
    pub lane_id: Option<Id>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackNoteOff {
    pub rack_id: Id,
    pub midi: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportRequest {
    pub path: PathBuf,
    pub bars: u32,
    pub start_step: u64,
    pub steps: u64,
    pub sample_rate: u32,
    pub mode: ExportMode,
    pub use_take: bool,
}
/// Unified off-timeline audition/preview command emitted by `App` for the audio engine.
///
/// Using a single last-write-wins field on [`Outcome`] guarantees that merging a later
/// `Stop` onto an earlier preview start (or vice versa) never drops or reorders commands.
#[derive(Clone, Debug)]
pub enum AuditionCommand {
    Stop,
    RackNote {
        rack_id: Id,
        midi: u8,
        velocity: f32,
    },
    Sample(cadence_core::sampler::SamplePreview),
    Rack {
        patch: RackPatch,
        midi: u8,
        velocity: f32,
    },
}

impl AuditionCommand {
    pub fn is_stop(&self) -> bool {
        matches!(self, Self::Stop)
    }

    pub fn is_rack_note(&self) -> bool {
        matches!(self, Self::RackNote { .. })
    }

    pub fn is_rack(&self) -> bool {
        matches!(self, Self::Rack { .. })
    }

    pub fn sample_preview(&self) -> Option<&cadence_core::sampler::SamplePreview> {
        match self {
            Self::Sample(spec) => Some(spec),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub changed: bool,
    pub samples_changed: bool,
    pub project_boundary: bool,
    pub transport: Vec<TransportIntent>,
    pub audition: Option<AuditionCommand>,
    pub live_notes_on: Vec<RackNoteOn>,
    pub live_notes_off: Vec<RackNoteOff>,
    pub clear_mixer_meters: Option<Option<RackRef>>,
    pub export: Option<ExportRequest>,
    pub bounce: Option<BounceRequest>,
    pub inspection: Option<serde_json::Value>,
    pub quit: bool,
    /// True when the user explicitly confirmed `"Discard & Quit"`, instructing the host
    /// to clear any crash-recovery autosave snapshot before exiting.
    pub discard_recovery: bool,
    /// Outgoing semantic MIDI feedback packets (OLED display, RGB pad/transport LEDs, CC echo).
    pub midi_feedback: Vec<cadence_core::midi_map::MidiFeedback>,
    /// Optional request for the host to connect/disconnect MIDI input/output ports.
    pub midi_connect: Option<MidiConnectRequest>,
    /// Request for the host to rescan hot-plugged OS MIDI ports.
    pub midi_rescan: bool,
    /// Request for the host to reconfigure the live hardware audio stream (output, rate, buffer).
    pub audio_reconfigure: Option<cadence_core::runtime::AudioStreamRequest>,
    /// Request for the host to reconfigure the live audio input device, channel mode, or monitor
    /// policy without interrupting active output playback.
    pub audio_input_reconfigure: Option<cadence_core::runtime::AudioInputRequest>,
    /// Request for the host to restart/reopen the active hardware audio stream.
    pub audio_restart: bool,
    /// Request for the host to re-enumerate available OS audio input/output devices.
    pub audio_rescan: bool,
    /// Request for the host recorder + audio engine to arm, stop, or cancel live input capture.
    pub recording_command: Option<RecordingHostCommand>,
    /// Request for the GUI host to open a native OS Finder / desktop file dialog (`rfd`).
    pub file_dialog: Option<FileDialogRequest>,
}

impl Outcome {
    /// Merge every field of `src` into `self` with zero silent drops.
    /// Destructuring all fields ensures any future `Outcome` field must be handled explicitly.
    pub fn merge(&mut self, src: Outcome) {
        let Outcome {
            changed,
            samples_changed,
            project_boundary,
            transport,
            audition,
            live_notes_on,
            live_notes_off,
            clear_mixer_meters,
            export,
            bounce,
            inspection,
            quit,
            discard_recovery,
            midi_feedback,
            midi_connect,
            midi_rescan,
            audio_reconfigure,
            audio_input_reconfigure,
            audio_restart,
            audio_rescan,
            recording_command,
            file_dialog,
        } = src;
        self.changed |= changed;
        self.samples_changed |= samples_changed;
        self.project_boundary |= project_boundary;
        self.transport.extend(transport);
        if audition.is_some() {
            self.audition = audition;
        }
        self.live_notes_on.extend(live_notes_on);
        self.live_notes_off.extend(live_notes_off);
        if let Some(clear) = clear_mixer_meters {
            if self.clear_mixer_meters != Some(None) {
                self.clear_mixer_meters = Some(clear);
            }
        }
        if export.is_some() {
            self.export = export;
        }
        if bounce.is_some() {
            self.bounce = bounce;
        }
        if inspection.is_some() {
            self.inspection = inspection;
        }
        self.quit |= quit;
        self.discard_recovery |= discard_recovery;
        self.midi_feedback.extend(midi_feedback);
        if let Some(next_conn) = midi_connect {
            match &mut self.midi_connect {
                Some(existing) => {
                    if next_conn.input.is_some() {
                        existing.input = next_conn.input;
                    }
                    if next_conn.output.is_some() {
                        existing.output = next_conn.output;
                    }
                }
                None => self.midi_connect = Some(next_conn),
            }
        }
        self.midi_rescan |= midi_rescan;
        if audio_reconfigure.is_some() {
            self.audio_reconfigure = audio_reconfigure;
        }
        if audio_input_reconfigure.is_some() {
            self.audio_input_reconfigure = audio_input_reconfigure;
        }
        self.audio_restart |= audio_restart;
        self.audio_rescan |= audio_rescan;
        if recording_command.is_some() {
            self.recording_command = recording_command;
        }
        if file_dialog.is_some() {
            self.file_dialog = file_dialog;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsDirKind {
    SampleDirs,
    PresetDirs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsCoreRow {
    Theme,
    FontFamily,
    UiScale,
    Preset,
    KeyHints,
    Monitor,
    TopBarCpu,
    TopBarMeter,
    ArrangeLaneMeters,
    Follow,
    AutoRecord,
    DefaultBpm,
    DefaultRoot,
    DefaultScale,
    LaunchQuantize,
    EditTiming,
    LateTolerance,
}

impl SettingsCoreRow {
    pub(crate) const ALL: [Self; 17] = [
        Self::Theme,
        Self::FontFamily,
        Self::UiScale,
        Self::Preset,
        Self::KeyHints,
        Self::Monitor,
        Self::TopBarCpu,
        Self::TopBarMeter,
        Self::ArrangeLaneMeters,
        Self::Follow,
        Self::AutoRecord,
        Self::DefaultBpm,
        Self::DefaultRoot,
        Self::DefaultScale,
        Self::LaunchQuantize,
        Self::EditTiming,
        Self::LateTolerance,
    ];

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|&r| r == self).unwrap_or(0)
    }

    pub(crate) fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Theme | Self::FontFamily | Self::UiScale => "APPEARANCE",
            Self::Preset | Self::KeyHints => "WORKSPACE",
            Self::Monitor | Self::TopBarCpu | Self::TopBarMeter | Self::ArrangeLaneMeters => {
                "MONITORING"
            }
            Self::Follow | Self::AutoRecord => "TRANSPORT",
            Self::DefaultBpm | Self::DefaultRoot | Self::DefaultScale => "NEW PROJECT",
            Self::LaunchQuantize | Self::EditTiming | Self::LateTolerance => {
                "LIVE TIMING (PROJECT)"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsRowTarget {
    Core(SettingsCoreRow),
    AddDir(SettingsDirKind),
    DirEntry(SettingsDirKind, usize),
}

impl SettingsRowTarget {
    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Core(row) => row.group(),
            Self::AddDir(_) | Self::DirEntry(_, _) => "ASSET DIRECTORIES",
        }
    }
}

pub struct App {
    // ── Core Document, I/O, Input, Layout & Active Modal ──
    doc: Document,
    io: Arc<dyn HostIo>,
    input: Input,
    layout: layout::Layout,
    pub(crate) overlays: OverlayStack,
    pub(crate) pending_confirm_action: Option<ConfirmAction>,

    // ── Session Infrastructure & Persisted Global Preferences ──
    clipboard: Option<clipboard::Clip>,
    back: Vec<Navigation>,
    last_edit: Option<Vec<Edit>>,
    preview_patch: RackPatch,
    /// Persisted global user preferences (`g,` or `Ctrl+,`).
    pub(crate) config: cadence_core::config::UserConfig,

    // ── Live Transport, Compiled Score, Staging & Status ──
    pub(crate) transport: Transport,
    follow: FollowState,
    /// Live performance state: timeline, overrides, pending changes, audition.
    pub(crate) live: cadence_core::live::Performance,
    /// Always-current compiled ring window published to the audio engine.
    audio_score: ScoreWindow,
    staging: Option<Vec<cadence_core::live::StagedChange>>,
    pub(crate) preview_audition: Option<preview::PreviewAuditionState>,
    pub(crate) last_audition_generation: u32,
    pub(crate) status: String,
    pub(crate) from_here: bool,
    /// Most recent WAV / Stem export telemetry for display inside File Hub.
    pub(crate) last_export_summary: Option<ExportSummary>,

    // ── Cohesive Domain & UI Sub-States ──
    pub(crate) devices: AudioDevicesState,
    pub(crate) recording: RecordingState,
    pub(crate) midi: MidiState,
    pub(crate) takes: TakeSession,
    pub(crate) assets: AssetCatalogs,
    pub(crate) settings_ui: SettingsUiState,
    pub(crate) help_ui: HelpUiState,
    pub(crate) rack_ui: RackUiState,
    /// Per-rack saved `RackUiState` so sibling pinned Rack tiles keep independent tabs,
    /// active modules, zone cursors, scroll offsets, and drill state.
    pub(crate) rack_ui_by_rack: HashMap<Id, RackUiState>,
    /// Voice Rack whose working state is currently loaded in `self.rack_ui`.
    pub(crate) active_rack_ui: Option<Id>,
    pub(crate) sample_ui: SampleDeckUiState,
    pub(crate) arrange_ui: ArrangeUiState,
    pub(crate) view_state: ViewState,
    pub(crate) pointer_drag: PointerDragSession,

    // ── Primary Musical Selection & Editing Cursors ──
    pub(crate) detail: Detail,
    pub(crate) scope: EditScope,
    pub(crate) selected_node: Option<Id>,
    pub(crate) selected_lane: Option<Id>,
    pub(crate) selected_placement: Option<Id>,
    /// Single authoritative Sound Rack selection (Voice, Bus, Return, or Master).
    pub(crate) selected_rack: RackRef,
    pub(crate) cursor: usize,
    /// Visually ordered voice index (`0` = lowest pitch .. `N-1` = highest pitch) at `cursor` in Pattern Notes.
    pub(crate) note_voice: usize,
    pub(crate) control_cursor: usize,
    pub(crate) source_cursor: usize,
    pub(crate) query: String,
}

impl App {
    pub fn new(project: Project, save_path: PathBuf) -> Result<Self> {
        Self::new_with_flags(project, LiveFlags::default(), save_path)
    }
    pub fn new_with_flags(project: Project, flags: LiveFlags, save_path: PathBuf) -> Result<Self> {
        let library = SampleLibrary::discover(&[], Some(&save_path));
        Self::new_with_library_and_flags(project, flags, save_path, library)
    }
    pub fn new_with_library(
        project: Project,
        save_path: PathBuf,
        library: SampleLibrary,
    ) -> Result<Self> {
        Self::new_with_library_and_flags(project, LiveFlags::default(), save_path, library)
    }
    pub fn new_with_library_and_flags(
        project: Project,
        flags: LiveFlags,
        save_path: PathBuf,
        library: SampleLibrary,
    ) -> Result<Self> {
        Self::with_host_io(project, flags, save_path, library, Arc::new(CoreHostIo))
    }

    /// Construct a pure in-memory session backed by [`MemoryHostIo`] with zero OS filesystem reads.
    pub fn new_in_memory(project: Project, save_path: PathBuf) -> Result<Self> {
        let root = save_path
            .parent()
            .filter(|p| p.is_absolute() && !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/virtual"));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(root));
        Self::new_with_host_io(project, save_path, io)
    }

    /// Construct a pure session backed by an injected [`HostIo`] and empty sample roots
    /// (zero OS filesystem reads when paired with [`MemoryHostIo`]).
    pub fn new_with_host_io(
        project: Project,
        save_path: PathBuf,
        io: Arc<dyn HostIo>,
    ) -> Result<Self> {
        let project_dir = absolute_parent_with_io(io.as_ref(), &save_path)?;
        let library = SampleLibrary::empty_virtual(project_dir);
        Self::with_host_io(project, LiveFlags::default(), save_path, library, io)
    }

    /// Full constructor injecting [`HostIo`] alongside explicit `LiveFlags` and `SampleLibrary`.
    pub fn with_host_io(
        project: Project,
        flags: LiveFlags,
        save_path: PathBuf,
        library: SampleLibrary,
        io: Arc<dyn HostIo>,
    ) -> Result<Self> {
        let project_for_live = project.clone();
        let flags_for_live = flags.clone();
        let asset_base = match library.project_directory() {
            Some(dir) => PathBuf::from(dir),
            None => io.current_dir()?,
        };
        let selected_node = project
            .nodes
            .iter()
            .find(|n| n.is_named())
            .or_else(|| project.nodes.first())
            .map(|n| n.id);
        let selected_lane = project.lanes.first().map(|l| l.id);
        let first_voice_rack = project.voice_racks().next().map(|r| r.id);
        let selected_rack = first_voice_rack
            .map(RackRef::Rack)
            .unwrap_or(RackRef::Master);
        let default_config = cadence_core::config::UserConfig::default();
        let presets = io.discover_presets(&[], Some(&save_path), &default_config);
        let groove_roots = filter_groove_roots_for(&asset_base, presets.roots());
        let filter_grooves = io.load_filter_grooves(&groove_roots);
        let groove_bank = filter_grooves.compiled_bank();
        let doc = Document::new(
            project,
            flags,
            save_path,
            asset_base,
            Arc::clone(&groove_bank),
        )?;
        let mut live =
            cadence_core::live::Performance::new_with_flags(&project_for_live, flags_for_live);
        let audio_score =
            live.compile_with_grooves(doc.project(), doc.flags(), None, Arc::clone(&groove_bank))?;
        let mut app = Self {
            doc,
            io,
            input: Input::default(),
            layout: Self::default_layout_for(selected_node, first_voice_rack.map(RackRef::Rack)),
            overlays: OverlayStack::default(),
            pending_confirm_action: None,
            clipboard: None,
            back: Vec::new(),
            last_edit: None,
            preview_patch: RackPatch::default_synth(),
            config: cadence_core::config::UserConfig::default(),
            transport: Transport::default(),
            follow: FollowState::default(),
            live,
            audio_score,
            staging: None,
            preview_audition: None,
            last_audition_generation: 0,
            status: "1–4 decks · Drag adjust · Q/R-Click pie · G go · ` palette · ? help".into(),
            from_here: false,
            last_export_summary: None,
            devices: AudioDevicesState::default(),
            recording: RecordingState::default(),
            midi: MidiState::default(),
            takes: TakeSession::new(default_config.auto_record_takes),
            assets: AssetCatalogs::new(library, presets, filter_grooves),
            settings_ui: SettingsUiState::default(),
            help_ui: HelpUiState::default(),
            rack_ui: RackUiState::default(),
            rack_ui_by_rack: HashMap::new(),
            active_rack_ui: first_voice_rack,
            sample_ui: SampleDeckUiState::default(),
            arrange_ui: ArrangeUiState::new(selected_lane),
            view_state: ViewState::default(),
            pointer_drag: PointerDragSession::default(),
            detail: Detail::None,
            scope: EditScope::Definition,
            selected_node,
            selected_lane,
            selected_placement: None,
            selected_rack,
            cursor: 0,
            note_voice: 0,
            control_cursor: 0,
            source_cursor: 0,
            query: String::new(),
        };
        app.sync_loaded_samples();
        app.normalize_focus();
        app.select_at_cursor();
        Ok(app)
    }
    /// Authoritative `RackUiState` for Voice Rack `rack_id`: returns live `self.rack_ui` when
    /// `rack_id` is the active Voice Rack, otherwise its stashed per-rack state.
    pub(crate) fn rack_ui_for(&self, rack_id: Id) -> &RackUiState {
        static DEFAULT_RACK_UI: std::sync::OnceLock<RackUiState> = std::sync::OnceLock::new();
        if self.active_rack_ui == Some(rack_id)
            || (self.active_rack_ui.is_none() && self.selected_rack == RackRef::Rack(rack_id))
        {
            &self.rack_ui
        } else {
            self.rack_ui_by_rack
                .get(&rack_id)
                .unwrap_or_else(|| DEFAULT_RACK_UI.get_or_init(RackUiState::default))
        }
    }

    /// Save the active Voice Rack's `self.rack_ui` into `rack_ui_by_rack` and load
    /// `next_rack`'s state whenever switching Voice Racks.
    pub(crate) fn sync_active_rack_ui(&mut self, next_rack: Option<Id>) {
        if let Some(prev) = self.active_rack_ui {
            self.rack_ui_by_rack.insert(prev, self.rack_ui);
        }
        if self.active_rack_ui != next_rack {
            if let Some(next) = next_rack {
                if self.active_rack_ui.is_some() || self.rack_ui_by_rack.contains_key(&next) {
                    self.rack_ui = self.rack_ui_by_rack.get(&next).copied().unwrap_or_default();
                }
            }
            self.active_rack_ui = next_rack;
        }
    }

    /// Update viewport-dependent paging and scroll metrics from the frontend's Mixer pane
    /// inner dimensions so keyboard paging stays aligned without mutating `view_state` directly.
    pub fn set_viewport_metrics(&mut self, mixer_inner_w: f32, mixer_inner_h: f32) {
        let total_racks = self.all_racks().len();
        self.view_state.mixer_page_size =
            view::mixer_bank_capacity_for_width(mixer_inner_w, total_racks, true).max(1);
        self.view_state.mixer_detail_rows =
            view::mixer_detail_visible_rows_for_height(mixer_inner_h).max(1);
        self.arrange_ui.page_steps = None;
        let page_steps = self.arrange_page_steps();
        self.set_arrange_page_size(page_steps);
        self.sync_viewports();
    }

    /// Update Bank pane visible row capacities from rendered GPU geometry for jump-free wheel scroll.
    pub fn set_bank_viewport_rows(&mut self, lane_rows: usize, material_rows: usize) {
        self.view_state.bank_lane_rows = Some(lane_rows.max(1));
        self.view_state.bank_material_rows = Some(material_rows.max(1));
    }

    pub(crate) fn sync_viewports(&mut self) {
        self.sync_arrange_viewport();
        self.sync_mixer_scroll();
    }

    /// Update the status banner message from the host/frontend without mutating `App::status` directly.
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
    }

    /// Current status banner text.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Prepend a startup/host warning onto the active status banner cleanly.
    pub fn prepend_status_warning(&mut self, warning: impl Into<String>) {
        let w = warning.into();
        if self.status.is_empty() {
            self.status = w;
        } else {
            self.status = format!("{w} · {}", self.status);
        }
    }

    pub fn config(&self) -> &cadence_core::config::UserConfig {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut cadence_core::config::UserConfig {
        &mut self.config
    }

    pub fn transport(&self) -> &Transport {
        &self.transport
    }

    pub fn live(&self) -> &cadence_core::live::Performance {
        &self.live
    }

    pub fn live_mut(&mut self) -> &mut cadence_core::live::Performance {
        &mut self.live
    }

    pub fn from_here(&self) -> bool {
        self.from_here
    }

    pub fn set_from_here(&mut self, enabled: bool) {
        self.from_here = enabled;
    }

    pub fn last_export_summary(&self) -> Option<&ExportSummary> {
        self.last_export_summary.as_ref()
    }

    pub fn set_last_export_summary(&mut self, summary: Option<ExportSummary>) {
        self.last_export_summary = summary;
    }

    pub fn devices(&self) -> &AudioDevicesState {
        &self.devices
    }

    pub fn devices_mut(&mut self) -> &mut AudioDevicesState {
        &mut self.devices
    }

    pub fn recording(&self) -> &RecordingState {
        &self.recording
    }

    pub fn recording_mut(&mut self) -> &mut RecordingState {
        &mut self.recording
    }

    pub fn midi(&self) -> &MidiState {
        &self.midi
    }

    pub fn midi_mut(&mut self) -> &mut MidiState {
        &mut self.midi
    }

    pub fn set_midi_in_port(&mut self, port: Option<String>) {
        self.midi.port = port;
    }

    pub fn set_midi_out_port(&mut self, port: Option<String>) {
        self.midi.out_port = port;
    }

    pub fn takes(&self) -> &TakeSession {
        &self.takes
    }

    pub fn takes_mut(&mut self) -> &mut TakeSession {
        &mut self.takes
    }

    pub fn assets(&self) -> &AssetCatalogs {
        &self.assets
    }

    pub fn assets_mut(&mut self) -> &mut AssetCatalogs {
        &mut self.assets
    }

    pub fn sample_library_mut(&mut self) -> &mut SampleLibrary {
        &mut self.assets.library
    }

    pub fn settings_ui(&self) -> &SettingsUiState {
        &self.settings_ui
    }

    pub fn settings_ui_mut(&mut self) -> &mut SettingsUiState {
        &mut self.settings_ui
    }

    pub fn help_ui(&self) -> &HelpUiState {
        &self.help_ui
    }

    pub fn help_ui_mut(&mut self) -> &mut HelpUiState {
        &mut self.help_ui
    }

    pub fn rack_ui(&self) -> &RackUiState {
        &self.rack_ui
    }

    pub fn rack_ui_mut(&mut self) -> &mut RackUiState {
        &mut self.rack_ui
    }

    pub fn sample_ui(&self) -> &SampleDeckUiState {
        &self.sample_ui
    }

    pub fn sample_ui_mut(&mut self) -> &mut SampleDeckUiState {
        &mut self.sample_ui
    }

    pub fn arrange_ui(&self) -> &ArrangeUiState {
        &self.arrange_ui
    }

    pub fn arrange_ui_mut(&mut self) -> &mut ArrangeUiState {
        &mut self.arrange_ui
    }

    pub fn view_state(&self) -> &ViewState {
        &self.view_state
    }

    pub fn view_state_mut(&mut self) -> &mut ViewState {
        &mut self.view_state
    }

    pub fn detail(&self) -> Detail {
        self.detail
    }

    pub fn set_detail(&mut self, detail: Detail) {
        self.detail = detail;
    }

    pub fn scope(&self) -> EditScope {
        self.scope
    }

    pub fn set_scope(&mut self, scope: EditScope) {
        self.scope = scope;
    }

    pub fn selected_node(&self) -> Option<Id> {
        self.selected_node
    }

    pub fn set_selected_node(&mut self, node: Option<Id>) {
        self.selected_node = node;
    }

    pub fn selected_lane(&self) -> Option<Id> {
        self.selected_lane
    }

    pub fn set_selected_lane(&mut self, lane: Option<Id>) {
        self.selected_lane = lane;
    }

    pub fn selected_placement(&self) -> Option<Id> {
        self.selected_placement
    }

    pub fn set_selected_placement(&mut self, placement: Option<Id>) {
        self.selected_placement = placement;
    }

    pub fn selected_rack(&self) -> RackRef {
        self.selected_rack
    }

    pub fn set_selected_rack(&mut self, rack: RackRef) {
        self.selected_rack = rack;
        if let RackRef::Rack(id) = rack {
            if self.rack(id).is_some_and(|r| r.role.is_voice()) {
                self.sync_active_rack_ui(Some(id));
            }
        }
        self.sync_mixer_scroll();
    }

    /// Resolve the active Voice Rack ID from `selected_rack` (if Voice), falling back to the
    /// selected lane's target Rack or the project's first Voice Rack.
    pub fn selected_voice_rack_id(&self) -> Option<Id> {
        if let RackRef::Rack(id) = self.selected_rack {
            if self.rack(id).is_some_and(Rack::is_voice) {
                return Some(id);
            }
        }
        self.selected_lane_object()
            .map(|l| l.rack)
            .filter(|&id| self.rack(id).is_some_and(Rack::is_voice))
            .or_else(|| self.doc.project().voice_racks().next().map(|r| r.id))
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.cursor = cursor;
    }

    pub fn note_voice(&self) -> usize {
        self.note_voice
    }

    pub fn set_note_voice(&mut self, note_voice: usize) {
        self.note_voice = note_voice;
    }

    pub fn control_cursor(&self) -> usize {
        self.control_cursor
    }

    pub fn set_control_cursor(&mut self, control_cursor: usize) {
        self.control_cursor = control_cursor;
    }

    pub fn source_cursor(&self) -> usize {
        self.source_cursor
    }

    pub fn set_source_cursor(&mut self, source_cursor: usize) {
        self.source_cursor = source_cursor;
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
    }

    /// Configure a directory for streaming auto-recorded session take journals.
    /// When unset (default for pure/headless runs), takes record in memory only.
    pub fn set_session_takes_dir(&mut self, dir: PathBuf) {
        self.takes.session_dir = Some(dir);
    }
    /// Snapshot of the currently rolling take, or the most recently sealed take.
    pub fn current_take(&self) -> Option<cadence_core::take::Take> {
        if let Some(journal) = &self.takes.active {
            Some(journal.snapshot(self.live.next_step))
        } else {
            self.takes.last.clone()
        }
    }
    /// Disk path of the currently open session take journal, if disk-backed.
    pub fn active_take_path(&self) -> Option<&Path> {
        self.takes.active.as_ref().and_then(|t| t.path.as_deref())
    }
    /// Disk path of the most recently sealed session take journal, if disk-backed.
    pub fn last_sealed_take_path(&self) -> Option<&Path> {
        self.takes.last_sealed_path.as_deref()
    }
    /// Read-only access to the injected [`HostIo`] implementation.
    pub fn host_io(&self) -> &dyn HostIo {
        self.io.as_ref()
    }

    pub(crate) fn record_recent_project(&mut self, path: &Path) {
        let canonical = self
            .io
            .canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf());
        self.config.record_recent_project_canonical(canonical);
    }

    /// Export the current (or most recently sealed) take to `path`.
    pub fn save_take(&self, path: &Path) -> Result<cadence_core::take::Take> {
        let take = self
            .current_take()
            .context("No take has been recorded yet")?;
        let bytes = take.to_jsonl_bytes()?;
        self.io
            .write_atomic(path, cadence_core::take::MAX_TAKE_BYTES, &bytes)?;
        Ok(take)
    }
    /// The authored project. Changes go through actions and commands.
    pub fn project(&self) -> &Project {
        self.doc.project()
    }
    /// Live mute and solo flags (saved with the project, outside undo).
    pub fn flags(&self) -> &LiveFlags {
        self.doc.flags()
    }
    /// Increases with every recorded change, undo and redo.
    pub fn revision(&self) -> u64 {
        self.doc.revision()
    }
    pub fn document(&self) -> &Document {
        &self.doc
    }
    pub fn compiled_project(&self) -> &ScoreWindow {
        self.doc.compiled()
    }
    pub fn performance(&self) -> &ScoreWindow {
        self.compiled_project()
    }
    /// The compiled ring score currently heard by the audio engine.
    pub fn audio_project(&self) -> &ScoreWindow {
        &self.audio_score
    }
    /// The compiled ring window (score + provenance + required instruments).
    pub fn audio_compiled(&self) -> &ScoreWindow {
        &self.audio_score
    }
    pub fn audition(&self) -> Option<Audition> {
        self.live.audition
    }
    pub fn is_auditioning(&self) -> bool {
        self.live.audition.is_some()
    }
    pub fn has_preview_audition(&self) -> bool {
        self.preview_audition.is_some()
    }
    pub fn is_any_auditioning(&self) -> bool {
        self.live.audition.is_some() || self.preview_audition.is_some()
    }
    pub fn has_pending_or_active_audition(&self) -> bool {
        self.is_any_auditioning()
            || self
                .overlays
                .browser()
                .is_some_and(|b| b.audition_when_ready)
    }
    pub fn is_solo_auditioning(&self) -> bool {
        self.live.audition.is_some_and(|a| a.solo)
    }
    pub fn audition_node(&self) -> Option<Id> {
        self.live.audition.map(|a| a.node)
    }
    pub fn scope_rack(&self) -> Option<Id> {
        self.detail_voice_rack_id()
            .filter(|_| self.deck_active())
            .or_else(|| {
                self.sample_deck_focused()
                    .then(|| self.focused_sample_target().map(|(id, _, _)| id))
                    .flatten()
            })
            .or_else(|| self.live.audition.map(|a| a.rack))
            .or_else(|| self.preview_audition_rack())
            .or_else(|| self.selected_voice_rack_id())
    }
    pub fn sync_loaded_samples(&mut self) {
        let io = Arc::clone(&self.io);
        let report = load_project_samples_with(
            self.doc.compiled(),
            &mut self.assets.library,
            |p| io.is_file(p),
            |p| io.canonicalize(p),
            |p, lbl| io.load_sample_file(p, lbl),
        );
        self.assets.samples = report.bank.into_iter().collect();
        self.assets.issues = report.issues;
    }

    pub(crate) fn load_library_sample(&mut self, locator: &str) -> Result<Arc<SampleData>> {
        let io = Arc::clone(&self.io);
        self.assets.library.load_with(
            locator,
            |p| io.is_file(p),
            |p| io.canonicalize(p),
            |p, lbl| io.load_sample_file(p, lbl),
        )
    }

    pub(crate) fn reload_library_sample(&mut self, locator: &str) -> Result<Arc<SampleData>> {
        let io = Arc::clone(&self.io);
        self.assets.library.reload_with(
            locator,
            |p| io.is_file(p),
            |p| io.canonicalize(p),
            |p, lbl| io.load_sample_file(p, lbl),
        )
    }

    pub(crate) fn resolve_library_sample_path(&self, locator: &str) -> Option<PathBuf> {
        self.assets
            .library
            .resolve_path_with(locator, |p| self.io.is_file(p))
    }
    pub fn sample_bank(&self) -> SampleBank {
        let mut bank: SampleBank = self
            .assets
            .samples
            .iter()
            .map(|(&id, s)| (id, Arc::clone(s)))
            .collect();
        cadence_core::runtime::sort_sample_bank(&mut bank);
        bank
    }
    pub fn sample_issues(&self) -> &[SampleIssue] {
        &self.assets.issues
    }
    pub fn required_sample_issues(&self) -> Vec<&SampleIssue> {
        self.assets
            .issues
            .iter()
            .filter(|s| self.doc.compiled().required_rack_ids.contains(&s.rack_id))
            .collect()
    }
    pub fn ready(&self) -> bool {
        self.required_sample_issues().is_empty()
    }
    pub fn ensure_samples_ready(&self) -> Result<()> {
        let issues: Vec<_> = self.required_sample_issues().into_iter().cloned().collect();
        cadence_core::assets::ensure_samples_ready(&issues)
    }
    pub fn rack_sample(
        &self,
        sample_key: cadence_core::rack::ModuleSampleKey,
    ) -> Option<&Arc<SampleData>> {
        self.assets.samples.get(&sample_key)
    }
    pub fn dirty(&self) -> bool {
        if let Some(original_dirty) = self.overlays.preview_original_dirty() {
            return original_dirty;
        }
        self.doc.dirty()
    }
    pub(crate) fn has_preview_browser(&self) -> bool {
        self.overlays.is_preview_browser()
    }
    pub(crate) fn cancel_active_preview_browser(&mut self) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::PresetBrowser(_)) => self.cancel_preset_browser(),
            Some(ActiveOverlay::GrooveBrowser(_)) => self.cancel_groove_browser(),
            _ => Ok(Outcome::default()),
        }
    }
    pub fn command_line(&self) -> Option<&str> {
        self.overlays.palette().map(|p| p.query.as_str())
    }
    pub fn authoring_view(&self) -> Option<DraftView> {
        let mut view = match self.overlays.top() {
            Some(ActiveOverlay::Create { .. }) => self.create_view(),
            Some(ActiveOverlay::Workflow { draft, .. }) => draft.view(self.doc.project()),
            Some(ActiveOverlay::Authoring { draft, .. }) => draft.view(self.doc.project()),
            _ => return None,
        };
        view.scroll_offset = self.help_ui.draft_scroll_offset;
        Some(view)
    }
    pub fn is_authoring(&self) -> bool {
        matches!(
            self.overlays.top(),
            Some(
                ActiveOverlay::Create { .. }
                    | ActiveOverlay::Workflow { .. }
                    | ActiveOverlay::Authoring { .. }
            )
        )
    }
    pub fn is_value_input(&self) -> bool {
        self.overlays.value_input().is_some()
    }
    pub fn pending_count(&self) -> Option<usize> {
        self.input.count
    }
    pub fn search_line(&self) -> Option<&str> {
        self.overlays.search_query()
    }
    pub fn show_help(&self) -> bool {
        matches!(self.overlays.top(), Some(ActiveOverlay::Help))
    }
    pub fn show_settings(&self) -> bool {
        matches!(self.overlays.top(), Some(ActiveOverlay::Settings))
    }
    #[inline]
    pub fn is_compose_halo_active(&self) -> bool {
        self.overlays.is_empty()
            && self.input.workspace_mode == WorkspaceMode::Normal
            && self.view_state.pattern_compose.active
            && self.normal_scope() == commands::NormalScope::PatternNotes
    }
    #[inline]
    pub fn is_normal(&self) -> bool {
        self.overlays.is_empty() && self.input.workspace_mode == WorkspaceMode::Normal
    }
    #[inline]
    pub fn hovered_context(&self) -> Option<pointer::HoveredContext> {
        self.view_state.hovered
    }
    #[inline]
    pub fn set_hovered_context(&mut self, hovered: Option<pointer::HoveredContext>) {
        if hovered.is_some() {
            self.view_state.hover_suppressed_until_move = false;
        }
        self.view_state.hovered = hovered;
    }
    #[inline]
    pub fn is_hover_suppressed_until_move(&self) -> bool {
        self.view_state.hover_suppressed_until_move
    }
    #[inline]
    pub fn clear_hover_suppression(&mut self) {
        self.view_state.hover_suppressed_until_move = false;
    }
    pub fn ui_mode_kind(&self) -> view::UiModeKind {
        match self.overlays.top() {
            Some(ActiveOverlay::Radial(r)) if r.leader() == Some(RadialLeader::Stage) => {
                view::UiModeKind::Jam
            }
            Some(_) => view::UiModeKind::Overlay,
            None => match self.input.workspace_mode {
                WorkspaceMode::Normal if self.is_compose_halo_active() => view::UiModeKind::Compose,
                WorkspaceMode::Normal => view::UiModeKind::Normal,
                WorkspaceMode::Jam => view::UiModeKind::Jam,
            },
        }
    }
    pub fn show_inspection(&self) -> bool {
        matches!(
            self.overlays.top(),
            Some(ActiveOverlay::Inspect | ActiveOverlay::Assets)
        )
    }
    pub fn show_assets(&self) -> bool {
        matches!(self.overlays.top(), Some(ActiveOverlay::Assets))
    }
    pub fn in_confirm_mode(&self) -> bool {
        self.overlays.confirm().is_some()
    }
    /// Action-specific labels for the active [`ConfirmAction`]:
    /// `(confirm_button_label, optional_save_and_continue_button_label)`.
    pub(crate) fn confirm_button_labels(&self) -> Option<(&'static str, Option<&'static str>)> {
        let action = self.overlays.confirm()?;
        let untitled = self.doc.is_untitled();
        let dirty = self.dirty();
        Some(match action {
            ConfirmAction::Quit if dirty => (
                "Discard & Quit",
                Some(if untitled {
                    "Save As…"
                } else {
                    "Save & Quit"
                }),
            ),
            ConfirmAction::Quit => ("Quit", None),
            ConfirmAction::New(_) if dirty => (
                "Discard & New",
                Some(if untitled { "Save As…" } else { "Save & New" }),
            ),
            ConfirmAction::New(_) => ("New Project", None),
            ConfirmAction::Open(_) if dirty => (
                "Discard & Open",
                Some(if untitled {
                    "Save As…"
                } else {
                    "Save & Open"
                }),
            ),
            ConfirmAction::Open(_) => ("Open", None),
            ConfirmAction::ImportExternal(_) if dirty => (
                "Discard & Import",
                Some(if untitled {
                    "Save As…"
                } else {
                    "Save & Import"
                }),
            ),
            ConfirmAction::ImportExternal(_) => ("Import", None),
            ConfirmAction::LoadTake(_) if self.has_unsaved_take_events() => {
                ("Discard Take & Load", Some("Save Take & Load"))
            }
            ConfirmAction::LoadTake(_) => ("Load Take", None),
            ConfirmAction::DeleteRack(_)
            | ConfirmAction::DeleteEffect(_)
            | ConfirmAction::DeleteNode(_)
            | ConfirmAction::DeleteLane(_)
            | ConfirmAction::DeleteSection(_) => ("Delete", None),
            ConfirmAction::DiscardTake => ("Discard Take", None),
            ConfirmAction::ClearMidiMappings => ("Clear All", None),
            ConfirmAction::SwitchMidiProfile(_) => ("Switch", None),
        })
    }

    pub fn confirm_prompt(&self) -> Option<(&'static str, String)> {
        let action = self.overlays.confirm()?;
        Some(match action {
            ConfirmAction::Quit if self.dirty() && self.doc.is_untitled() => (
                "UNSAVED MATERIAL",
                "Unsaved changes in this untitled project will be lost.\nChoose Save As… to keep your work before quitting."
                    .into(),
            ),
            ConfirmAction::Quit if self.dirty() => (
                "UNSAVED MATERIAL",
                "Unsaved changes will be lost.\nSave before quitting, or discard them?".into(),
            ),
            ConfirmAction::Quit => ("QUIT CADENCE", "Quit Cadence now?".into()),
            ConfirmAction::New(_) if self.dirty() && self.doc.is_untitled() => (
                "UNSAVED MATERIAL",
                "Unsaved changes in this untitled project will be lost.\nChoose Save As… before starting a new project."
                    .into(),
            ),
            ConfirmAction::New(_) if self.dirty() => (
                "UNSAVED MATERIAL",
                "Unsaved changes will be lost.\nSave before starting a new project, or discard them?"
                    .into(),
            ),
            ConfirmAction::New(_) => ("NEW PROJECT", "Start a fresh blank project?".into()),
            ConfirmAction::Open(_) if self.dirty() && self.doc.is_untitled() => (
                "UNSAVED MATERIAL",
                "Unsaved changes in this untitled project will be lost.\nChoose Save As… before opening another project."
                    .into(),
            ),
            ConfirmAction::Open(_) if self.dirty() => (
                "UNSAVED MATERIAL",
                "Unsaved changes will be lost.\nSave before opening another project, or discard them?"
                    .into(),
            ),
            ConfirmAction::Open(_) => ("OPEN PROJECT", "Open the selected project?".into()),
            ConfirmAction::ImportExternal(path) => {
                let label = find_import_format_for_path(self.io.as_ref(), path)
                    .map_or("external song", |spec| spec.label);
                let msg = if self.dirty() && self.doc.is_untitled() {
                    format!("Unsaved changes in this untitled project will be lost.\nChoose Save As… before importing {label}.")
                } else if self.dirty() {
                    format!("Unsaved changes will be lost.\nSave before importing {label}, or discard them?")
                } else {
                    format!("Import {label} into a new project?")
                };
                ("UNSAVED MATERIAL", msg)
            }
            ConfirmAction::LoadTake(_) if self.has_unsaved_take_events() => (
                "UNSAVED TAKE",
                "Current take has unsaved events.\nSave the take before loading, or discard it and load?"
                    .into(),
            ),
            ConfirmAction::LoadTake(_) => ("LOAD TAKE", "Load the selected take?".into()),
            ConfirmAction::DeleteRack(_) => (
                "DELETE RACK",
                "y / Enter delete rack and update dependents · Esc cancel".into(),
            ),
            ConfirmAction::DeleteEffect(id) => (
                "DELETE EFFECT",
                self.effect_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete effect?".into()),
            ),
            ConfirmAction::DeleteNode(id) => (
                "DELETE NODE",
                self.node_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete node?".into()),
            ),
            ConfirmAction::DeleteLane(id) => (
                "DELETE LANE",
                self.lane_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete lane?".into()),
            ),
            ConfirmAction::DeleteSection(id) => (
                "DELETE SECTION",
                self.section_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete section?".into()),
            ),
            ConfirmAction::DiscardTake => (
                "DISCARD TAKE",
                "y / Enter discard unsaved take and marks · Esc cancel".into(),
            ),
            ConfirmAction::ClearMidiMappings => {
                let count = self.config.midi_mappings.len();
                (
                    "CLEAR USER MIDI MAPPINGS",
                    format!(
                        "Clear {count} user MIDI mapping{}? Built-in profile bindings remain · y / Enter confirm · Esc cancel",
                        if count == 1 { "" } else { "s" }
                    ),
                )
            }
            ConfirmAction::SwitchMidiProfile(target_id) => {
                let target_name = cadence_core::midi_map::MidiProfile::by_id(target_id).name;
                let detail = match (
                    self.midi.custom_profile.as_ref(),
                    self.config.midi_mappings.len(),
                ) {
                    (Some(custom), 0) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}' · y / Enter confirm · Esc cancel",
                        custom.name
                    ),
                    (Some(custom), n) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}' and clears {n} user mapping{} · y / Enter confirm · Esc cancel",
                        custom.name,
                        if n == 1 { "" } else { "s" }
                    ),
                    (None, n) => format!(
                        "Switch profile to {target_name}? Clears {n} user mapping{} · y / Enter confirm · Esc cancel",
                        if n == 1 { "" } else { "s" }
                    ),
                };
                ("SWITCH MIDI PROFILE", detail)
            }
        })
    }
    pub fn confirm_detail(&self) -> Option<String> {
        let action = self.overlays.confirm()?;
        match action {
            ConfirmAction::DeleteRack(id) => {
                self.rack_delete_summary(*id).ok().map(|(_, detail)| detail)
            }
            _ => self.confirm_prompt().map(|(_, msg)| msg),
        }
    }
    pub fn is_transport_prefix(&self) -> bool {
        self.radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Transport))
    }
    pub fn is_window_prefix(&self) -> bool {
        self.radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Window))
    }
    pub fn deck_active(&self) -> bool {
        self.deck_visible() && self.detail != Detail::None
    }
    /// Whether the Take deck currently has focus.
    pub fn take_focused(&self) -> bool {
        self.layout
            .focused()
            .is_some_and(|d| d.kind == layout::DeckKind::Take)
    }
    /// Whether the Relationship / Patchbay Graph deck currently has focus.
    pub fn graph_focused(&self) -> bool {
        self.layout
            .focused()
            .is_some_and(|d| d.kind == layout::DeckKind::Graph)
    }
    /// Whether the Assignable Project Macros deck currently has focus.
    pub fn macros_focused(&self) -> bool {
        self.layout
            .focused()
            .is_some_and(|d| d.kind == layout::DeckKind::Macros)
    }
    /// Currently held MIDI notes across keyboard Jam + hardware MIDI (for Jam keyboard HUD).
    pub fn held_midi_notes(&self) -> Vec<u8> {
        let mut notes: Vec<u8> = self
            .input
            .held
            .iter()
            .map(|&(_, _, midi)| midi)
            .chain(self.input.midi_held.iter().map(|&(m, _)| m))
            .collect();
        notes.sort_unstable();
        notes.dedup();
        notes
    }
    pub fn deck_focused(&self) -> bool {
        self.layout.focused().is_some_and(|d| d.kind.is_object())
    }
    pub fn detail_rack(&self) -> Option<RackRef> {
        match self.detail {
            Detail::Rack(r) => Some(r),
            _ => None,
        }
    }
    pub fn detail_voice_rack_id(&self) -> Option<Id> {
        match self.detail {
            Detail::Rack(RackRef::Rack(id)) if self.rack(id).is_some_and(Rack::is_voice) => {
                Some(id)
            }
            _ => None,
        }
    }
    pub(crate) fn active_voice_rack_id(&self) -> Option<Id> {
        if self.deck_focused() {
            self.detail_voice_rack_id()
                .or_else(|| self.selected_voice_rack_id())
        } else {
            self.selected_voice_rack_id()
        }
    }
    pub fn visible_nodes(&self) -> Vec<&Node> {
        let query = self.overlays.search_query().unwrap_or(self.query.as_str());
        let project = self.doc.project();
        let counts = project.pointer_counts();
        project
            .nodes
            .iter()
            .filter(|n| n.is_named() || counts.get(&n.id).copied().unwrap_or(0) >= 2)
            .filter(|n| {
                matches_query(
                    query,
                    &format!("{} {}", n.display_name(), kind_label(&n.body)),
                )
            })
            .collect()
    }
    pub fn node(&self, id: Id) -> Option<&Node> {
        self.doc.project().nodes.iter().find(|n| n.id == id)
    }
    pub fn rack(&self, id: Id) -> Option<&Rack> {
        self.doc.project().rack(id)
    }
    pub fn rack_ref(&self, rack: RackRef) -> Option<&Rack> {
        self.doc.project().rack_ref(rack)
    }
    pub fn voice_rack(&self, id: Id) -> Option<&Rack> {
        self.rack(id).filter(|r| r.is_voice())
    }
    pub fn voice_patch(&self, id: Id) -> Option<&RackPatch> {
        self.rack(id).and_then(|r| r.voice.as_ref())
    }
    pub fn lane(&self, id: Id) -> Option<&Lane> {
        self.doc.project().lanes.iter().find(|p| p.id == id)
    }
    /// The placement with `id` on any sheet, as it lies on the song, with its lane.
    /// Returns `None` for missing IDs or explicit silence blocks.
    pub fn placement(&self, id: Id) -> Option<(&Lane, Placement)> {
        let block = self.block(id)?;
        let placement = block.as_play()?.clone();
        Some((self.lane(block.lane)?, placement))
    }
    /// The block (placement or silence) with `id` on any sheet and where it is written.
    /// A section's block lies in every instance of its section: it is given in the one
    /// under the Arrange cursor, otherwise in the section's first.
    pub fn block(&self, id: Id) -> Option<Block> {
        let project = self.doc.project();
        let step = self.arrange_ui.step;
        let view = self
            .selected_lane
            .and_then(|lane| {
                project
                    .sheets()
                    .at(lane, u64::from(step))
                    .filter(|played| played.id() == id)
                    .and_then(|played| played.instance.map(|inst| inst.id))
            })
            .or_else(|| {
                project
                    .instance_at(u64::from(step))
                    .map(|(instance, _)| instance.id)
            });
        project.block(id, view)
    }
    /// The edit that writes `placement`, given as it lies on the song, back where the
    /// placement with its ID is written. A new placement goes on the song.
    pub(crate) fn put_placement(&self, lane: Id, placement: Placement) -> Result<Edit> {
        let home = self
            .block(placement.id)
            .map_or(Home::Song, |block| block.home);
        self.put_placement_in(home, lane, placement)
    }
    /// The edit that sets the clock the placement with `id` reads its node on, and its
    /// offset on that clock.
    pub(crate) fn put_placement_clock(
        &self,
        id: Id,
        phase: PhaseMode,
        offset_steps: i32,
    ) -> Result<Edit> {
        let block = self.block(id).context("Placement missing")?;
        self.doc
            .project()
            .put_block_clock(&block, phase, offset_steps)
            .context("A placement on the song reads the song's clock or restarts · phase is song or restart")
    }
    /// The edit that writes `placement`, given as it lies on the song, to `home`.
    pub(crate) fn put_placement_in(
        &self,
        home: Home,
        lane: Id,
        placement: Placement,
    ) -> Result<Edit> {
        self.doc
            .project()
            .put_block(home, lane, placement)
            .context("The section this block belongs to is gone")
    }
    pub fn selected_node_object(&self) -> Option<&Node> {
        self.selected_node.and_then(|id| self.node(id))
    }
    pub fn selected_lane_object(&self) -> Option<&Lane> {
        self.selected_lane.and_then(|id| self.lane(id))
    }
    pub fn selected_rack_object(&self) -> Option<&Rack> {
        self.rack_ref(self.selected_rack)
    }
    pub fn resolve_node(&self, id: Id, time: i64) -> Result<NodeValue> {
        self.doc.project().evaluate_node(id, time)
    }
    pub fn node_period(&self, id: Id) -> usize {
        self.doc.project().node_period(id).unwrap_or(1) as usize
    }
    pub fn consumers(&self, id: Id) -> Vec<Consumer> {
        self.doc.project().consumers(id)
    }
    pub fn current_length(&self) -> usize {
        self.length_of(self.selected_node, self.scope)
    }
    /// The number of steps a Pattern deck shows for a node and scope.
    pub fn length_of(&self, node: Option<Id>, scope: EditScope) -> usize {
        match scope {
            EditScope::Placement(id) => self
                .placement(id)
                .map_or(1, |(_, p)| p.length_steps as usize),
            EditScope::Definition => match node.and_then(|id| self.node(id)).map(|n| &n.body) {
                Some(NodeBody::Notes { length_steps, .. }) => (*length_steps as usize).max(1),
                Some(NodeBody::Rhythm { steps }) => steps.len().max(1),
                _ => node.map_or(1, |id| self.node_period(id)),
            },
        }
    }
    pub fn current_value(&self, step: usize) -> Result<NodeValue> {
        self.value_of(self.selected_node, self.scope, step)
    }
    /// A step's value as a Pattern deck shows it for a node and scope.
    pub fn value_of(&self, node: Option<Id>, scope: EditScope, step: usize) -> Result<NodeValue> {
        match scope {
            EditScope::Definition => {
                let id = node.context("Select a node")?;
                if matches!(
                    self.node(id).map(|n| &n.body),
                    Some(NodeBody::Notes { .. } | NodeBody::Variation { .. })
                ) {
                    let step_u32 = u32::try_from(step).context("Step is out of range")?;
                    return Ok(NodeValue::Notes(self.authored_notes_at(id, step_u32)?));
                }
                self.resolve_node(id, step as i64)
            }
            EditScope::Placement(id) => {
                let (_, place) = self.placement(id).context("Placement missing")?;
                ensure!(
                    step < place.length_steps as usize,
                    "Step is outside this placement"
                );
                if let Some(local) = place.exceptions.iter().find(|o| o.step as usize == step) {
                    Ok(NodeValue::Notes(local.events.clone()))
                } else {
                    self.resolve_node(
                        place.node,
                        place.pattern_time(i64::from(place.start_step) + step as i64),
                    )
                }
            }
        }
    }
    pub fn chain(&self) -> String {
        let current_ws = self.workspace();
        let workspace = match current_ws {
            Workspace::Arrange => "ARRANGE",
            Workspace::Pattern => "PATTERN",
            Workspace::Mixer => "MIXER",
        };
        let selection = match if self.deck_focused() {
            self.detail
        } else {
            Detail::None
        } {
            Detail::Rack(r) => {
                let label = match self.rack_ref(r) {
                    Some(rk) => format!("{} · {}", rk.role.label(), rk.name),
                    None => format!("{r}"),
                };
                label
            }
            Detail::Effect(id) => format!("Device {id}"),
            Detail::Lane(id) => format!(
                "Lane · {}",
                self.lane(id).map_or("missing", |x| x.name.as_str())
            ),
            Detail::Placement(id) => match self.block(id) {
                Some(block) => {
                    let lane_name = self.lane(block.lane).map_or("?", |l| l.name.as_str());
                    match &block.kind {
                        BlockKind::Play { placement, .. } => {
                            let node_name = self
                                .node(placement.node)
                                .map_or_else(|| "?".to_string(), |n| n.display_name());
                            format!("Placement · {node_name} ({lane_name})")
                        }
                        BlockKind::Silence { .. } => format!("Silence · {lane_name}"),
                    }
                }
                None => format!("Placement {id}"),
            },
            Detail::Section(id) => match self.resolve_placed_section_for_id(id) {
                Some(placed) => format!("Section · {}", placed.name),
                None => match self.doc.project().section(id) {
                    Some(sec) => format!("Section · {}", sec.name),
                    None => format!("Section {id}"),
                },
            },
            Detail::None => match current_ws {
                Workspace::Pattern => self.selected_node_object().map_or("No node".into(), |n| {
                    format!("{} · {}", n.display_name(), kind_label(&n.body))
                }),
                Workspace::Arrange => self
                    .selected_lane_object()
                    .map_or("No lane".into(), |l| l.name.clone()),
                Workspace::Mixer => format!("{}", self.selected_rack),
            },
        };
        let scope = match self.scope {
            EditScope::Definition => "DEFINITION".into(),
            EditScope::Placement(id) => format!("PLACEMENT {id} · EXCEPTIONS"),
        };
        format!(
            "{workspace} › {selection} · {scope}{}",
            match self.audition() {
                Some(aud) if aud.solo => " · AUDITION (SOLO)",
                Some(_) => " · AUDITION (LIVE)",
                None => "",
            }
        )
    }

    /// Read-only access to the active external instrument preset catalog.
    pub fn presets(&self) -> &PresetCatalog {
        &self.assets.presets
    }
    /// Read-only access to the active external rhythmic filter groove catalog.
    pub fn filter_grooves(&self) -> &FilterGrooveCatalog {
        &self.assets.filter_grooves
    }
    /// Replace the active external preset catalog (e.g., from CLI `--preset-dir` or tests).
    pub fn set_preset_catalog(&mut self, presets: PresetCatalog) {
        self.assets.presets = presets;
        self.assets.custom_presets = true;
    }
    /// Replace the active external filter groove catalog and immediately refresh the compiled
    /// lock-free `Mixer::filter_grooves` snapshot for the audio engine.
    pub fn set_filter_grooves(&mut self, catalog: FilterGrooveCatalog) {
        let bank = catalog.compiled_bank();
        self.assets.filter_grooves = catalog;
        self.doc.set_filter_grooves_bank(Arc::clone(&bank));
        self.audio_score.mixer.filter_grooves = bank;
    }
    pub(crate) fn filter_groove_search_roots(&self) -> Vec<PathBuf> {
        filter_groove_roots_for(self.doc.asset_base(), self.assets.presets.roots())
    }
    /// Reload `filter_grooves.json` around the current project and preset roots without
    /// altering an explicitly installed custom `PresetCatalog`.
    pub(crate) fn reload_filter_grooves(&mut self) {
        let groove_roots = self.filter_groove_search_roots();
        let grooves = self.io.load_filter_grooves(&groove_roots);
        self.set_filter_grooves(grooves);
    }
    /// Rescan configured `preset_dirs` and `filter_grooves.json` around the current project directory.
    pub fn reload_presets(&mut self) {
        self.assets.presets =
            self.io
                .discover_presets(&[], Some(self.doc.save_path()), &self.config);
        self.reload_filter_grooves();
        self.assets.custom_presets = false;
    }

    pub(crate) fn reload_presets_with_status(&mut self) -> usize {
        self.reload_presets();
        let total = self.assets.presets.entries().len();
        let grooves = self.assets.filter_grooves.len();
        self.status = format!(
            "Reloaded {total} Rack preset{} · {grooves} filter groove{}",
            if total == 1 { "" } else { "s" },
            if grooves == 1 { "" } else { "s" }
        );
        total
    }

    pub(crate) fn reload_sample_library_from_config(&mut self) {
        self.assets.library =
            self.io
                .discover_samples(&[], Some(self.doc.save_path()), &self.config);
        self.sync_loaded_samples();
    }

    pub(crate) fn settings_row_targets(&self) -> Vec<SettingsRowTarget> {
        let mut out = Vec::with_capacity(
            SettingsCoreRow::ALL.len()
                + 2
                + self.config.sample_dirs.len()
                + self.config.preset_dirs.len(),
        );
        for row in SettingsCoreRow::ALL {
            out.push(SettingsRowTarget::Core(row));
        }
        out.push(SettingsRowTarget::AddDir(SettingsDirKind::SampleDirs));
        for i in 0..self.config.sample_dirs.len() {
            out.push(SettingsRowTarget::DirEntry(SettingsDirKind::SampleDirs, i));
        }
        out.push(SettingsRowTarget::AddDir(SettingsDirKind::PresetDirs));
        for i in 0..self.config.preset_dirs.len() {
            out.push(SettingsRowTarget::DirEntry(SettingsDirKind::PresetDirs, i));
        }
        out
    }

    pub(crate) fn add_config_dir(&mut self, kind: SettingsDirKind, raw: String) -> Result<()> {
        let trimmed = raw.trim().to_string();
        ensure!(
            !trimmed.is_empty() && trimmed.len() <= 512 && !trimmed.chars().any(char::is_control),
            "Directory path must be 1..=512 printable characters"
        );
        let list = match kind {
            SettingsDirKind::SampleDirs => &mut self.config.sample_dirs,
            SettingsDirKind::PresetDirs => &mut self.config.preset_dirs,
        };
        if !list.iter().any(|d| d == &trimmed) {
            list.push(trimmed.clone());
        }
        self.settings_ui.config_dirty = true;
        self.maybe_persist_config();
        match kind {
            SettingsDirKind::SampleDirs => {
                self.reload_sample_library_from_config();
                self.status = format!(
                    "Added sample dir '{trimmed}' · {} sample{} indexed",
                    self.assets.library.total_count(),
                    if self.assets.library.total_count() == 1 {
                        ""
                    } else {
                        "s"
                    }
                );
            }
            SettingsDirKind::PresetDirs => {
                let count = self.reload_presets_with_status();
                self.status = format!("Added preset dir '{trimmed}' · {count} presets discovered");
            }
        }
        Ok(())
    }

    pub(crate) fn remove_config_dir(&mut self, kind: SettingsDirKind, idx: usize) -> bool {
        let removed = match kind {
            SettingsDirKind::SampleDirs if idx < self.config.sample_dirs.len() => {
                Some(self.config.sample_dirs.remove(idx))
            }
            SettingsDirKind::PresetDirs if idx < self.config.preset_dirs.len() => {
                Some(self.config.preset_dirs.remove(idx))
            }
            _ => None,
        };
        let Some(removed) = removed else {
            return false;
        };
        self.settings_ui.config_dirty = true;
        self.maybe_persist_config();
        let max_idx = self.settings_row_targets().len().saturating_sub(1);
        self.settings_ui.cursor = self.settings_ui.cursor.min(max_idx);
        match kind {
            SettingsDirKind::SampleDirs => {
                self.reload_sample_library_from_config();
                self.status = format!(
                    "Removed sample dir '{removed}' · {} samples indexed",
                    self.assets.library.total_count()
                );
            }
            SettingsDirKind::PresetDirs => {
                let count = self.reload_presets_with_status();
                self.status =
                    format!("Removed preset dir '{removed}' · {count} presets discovered");
            }
        }
        true
    }
    /// Apply persisted global user preferences (called on startup and after Settings edits).
    pub fn apply_config(&mut self, cfg: cadence_core::config::UserConfig) {
        use cadence_core::follow::FollowMode;
        self.config = cfg.clone();
        self.midi.custom_profile = cfg.midi_profile_path.as_deref().and_then(|path| {
            let bytes = self
                .io
                .read_bounded(path, cadence_core::midi_map::MAX_MIDI_PROFILE_BYTES)
                .ok()?;
            cadence_core::midi_map::MidiProfile::from_json_bytes(&bytes).ok()
        });
        self.settings_ui.config_dirty = false;
        self.settings_ui.persist_on_change = true;
        if !self.assets.custom_presets {
            self.reload_presets();
        }
        let prev_status = self.status.clone();
        self.follow
            .set_enabled(cfg.default_follow == FollowMode::Active);
        let _ = self.set_take_armed(cfg.auto_record_takes);
        if cfg.default_preset != 1 {
            self.apply_layout_preset(cfg.default_preset);
        }
        if cfg.show_output_monitor {
            self.set_output_visible(true);
        } else {
            self.set_output_visible(false);
        }
        self.status = prev_status;
        self.view_state.tips = cfg.show_key_hints;
    }

    /// Control whether routine Settings/window updates auto-save `config.json`.
    /// Disabled by the host when an existing `config.json` failed to parse on startup so
    /// background state persistence never overwrites a user's recoverable file until explicit save.
    pub fn set_config_persist_on_change(&mut self, persist: bool) {
        self.settings_ui.persist_on_change = persist;
    }

    /// Update contextual footer key hints visibility (shared by Settings and Action Palette).
    pub(crate) fn set_key_hints_visible(&mut self, visible: bool) {
        self.view_state.tips = visible;
        self.config.show_key_hints = visible;
        self.settings_ui.config_dirty = true;
        self.maybe_persist_config();
        self.status = format!(
            "Contextual key hints → {}",
            if visible { "On" } else { "Off" }
        );
    }

    pub(crate) fn set_top_bar_cpu_visible(&mut self, visible: bool) {
        self.config.show_top_bar_cpu = visible;
        self.settings_ui.config_dirty = true;
        self.maybe_persist_config();
        self.status = format!("Top-bar DSP CPU → {}", if visible { "On" } else { "Off" });
    }

    pub(crate) fn cycle_top_bar_meter(&mut self, delta: i32) {
        self.config.top_bar_meter = self.config.top_bar_meter.cycle(delta);
        self.settings_ui.config_dirty = true;
        self.maybe_persist_config();
        self.status = format!(
            "Top-bar stereo meter → {}",
            self.config.top_bar_meter.label()
        );
    }

    pub(crate) fn set_arrange_lane_meters_visible(&mut self, visible: bool) {
        self.config.show_arrange_lane_meters = visible;
        self.settings_ui.config_dirty = true;
        self.maybe_persist_config();
        self.status = format!(
            "Arrange lane meters → {}",
            if visible { "On" } else { "Off" }
        );
    }

    pub(crate) fn maybe_persist_config(&mut self) {
        if self.settings_ui.persist_on_change && self.io.save_user_config(&self.config).is_ok() {
            self.settings_ui.config_dirty = false;
        }
    }

    /// Record and persist GUI window dimensions & maximized/fullscreen state cleanly on shutdown.
    pub fn persist_window_state(
        &mut self,
        width: u32,
        height: u32,
        maximized: bool,
        fullscreen: bool,
    ) {
        use cadence_core::config::{
            MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
        };
        let clamped_w = Some(width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH));
        let clamped_h = Some(height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT));
        let changed = self.config.window_width != clamped_w
            || self.config.window_height != clamped_h
            || self.config.window_maximized != maximized
            || self.config.window_fullscreen != fullscreen;
        if !changed {
            return;
        }
        self.config.window_width = clamped_w;
        self.config.window_height = clamped_h;
        self.config.window_maximized = maximized;
        self.config.window_fullscreen = fullscreen;
        self.maybe_persist_config();
    }

    /// Clear all transient modal/overlay session state cleanly back to baseline.
    pub(crate) fn dismiss_transient_modals(&mut self) {
        self.stop_pending_browser_audition();
        self.clear_entry_state();
        self.settings_ui.clear_editing();
        self.help_ui.clear_search();
    }

    /// Single authoritative dirty-checked quit flow shared by Action Palette,
    /// OS window close (`CloseRequested`), and macOS `Cmd+Q` / `Cmd+W`.
    pub fn request_quit(&mut self) -> Outcome {
        let mut out = if self.has_preview_browser() {
            self.cancel_active_preview_browser().unwrap_or_default()
        } else {
            Outcome::default()
        };
        self.dismiss_transient_modals();
        out.merge(self.release_held());
        if self.dirty() {
            self.open_confirm_overlay(ConfirmAction::Quit);
        } else {
            out.quit = true;
        }
        out
    }

    /// Open a destructive confirmation modal on [`OverlayStack`].
    pub(crate) fn open_confirm_overlay(&mut self, action: ConfirmAction) {
        self.input.count = None;
        self.overlays.open_confirm(action);
    }

    /// Open a top-level modal sheet on [`OverlayStack`], clearing any pending numeric count prefix.
    pub(crate) fn open_sheet_overlay(&mut self, overlay: ActiveOverlay) {
        self.input.count = None;
        self.help_ui.draft_scroll_offset = None;
        self.overlays.open_sheet(overlay);
    }

    /// Open the Help (`?`) modal sheet.
    pub(crate) fn open_help_overlay(&mut self) {
        self.input.count = None;
        self.help_ui.searching = false;
        self.help_ui.query.clear();
        self.help_ui.overlay_scroll = 0;
        self.overlays.open_sheet(ActiveOverlay::Help);
    }

    /// Pop the top overlay frame from [`OverlayStack`].
    pub(crate) fn close_modal(&mut self) {
        self.overlays.pop();
    }

    /// Adjust the focused core row in the Settings modal live.
    pub(crate) fn adjust_setting(&mut self, dir: isize, coarse: bool) -> Result<Outcome> {
        use cadence_core::config::{MAX_DEFAULT_ROOT_MIDI, MIN_DEFAULT_ROOT_MIDI};
        use cadence_core::dsp::{MAX_TEMPO_BPM, MIN_TEMPO_BPM};
        use cadence_core::follow::FollowMode;
        use cadence_core::music::{cycle_scale, named_scale, note_name, scale_label};
        let step_sign = if dir >= 0 { 1isize } else { -1isize };
        let Some(row) = SettingsCoreRow::from_index(self.settings_ui.cursor) else {
            return Ok(Outcome::default());
        };
        let mut out = Outcome::default();
        match row {
            SettingsCoreRow::Theme => {
                self.config.theme = self.config.theme.cycle(step_sign as i32);
                self.status = format!("Theme: {} (previewing live)", self.config.theme.label());
            }
            SettingsCoreRow::FontFamily => {
                self.config.font_family = self.config.font_family.cycle(step_sign as i32);
                self.status = format!(
                    "Font: {} (previewing live)",
                    self.config.font_family.label()
                );
            }
            SettingsCoreRow::UiScale => {
                let delta = if coarse { 0.10 } else { 0.05 } * step_sign as f32;
                let next = ((self.config.ui_scale + delta) * 20.0).round() / 20.0;
                self.config.ui_scale = next.clamp(
                    cadence_core::config::UI_SCALE_MIN,
                    cadence_core::config::UI_SCALE_MAX,
                );
                self.status = format!(
                    "UI Scale: {:.0}% (previewing live)",
                    self.config.ui_scale * 100.0
                );
            }
            SettingsCoreRow::Preset => {
                let next =
                    ((self.config.default_preset as isize - 1 + step_sign).rem_euclid(4) + 1) as u8;
                self.config.default_preset = next;
                self.apply_layout_preset(next);
            }
            SettingsCoreRow::Monitor => {
                self.config.show_output_monitor = !self.config.show_output_monitor;
                out.merge(self.apply(Action::SetMonitor {
                    visible: self.config.show_output_monitor,
                })?);
                self.status = format!(
                    "Output monitor: {}",
                    if self.monitor_visible() {
                        "on"
                    } else {
                        "hidden"
                    }
                );
            }
            SettingsCoreRow::TopBarCpu => {
                self.config.show_top_bar_cpu = !self.config.show_top_bar_cpu;
                self.status = format!(
                    "Top-bar DSP CPU: {}",
                    if self.config.show_top_bar_cpu {
                        "on"
                    } else {
                        "hidden"
                    }
                );
            }
            SettingsCoreRow::TopBarMeter => {
                self.config.top_bar_meter = self.config.top_bar_meter.cycle(step_sign as i32);
                self.status = format!(
                    "Top-bar stereo meter: {}",
                    self.config.top_bar_meter.label()
                );
            }
            SettingsCoreRow::ArrangeLaneMeters => {
                self.config.show_arrange_lane_meters = !self.config.show_arrange_lane_meters;
                self.status = format!(
                    "Arrange lane meters: {}",
                    if self.config.show_arrange_lane_meters {
                        "on"
                    } else {
                        "hidden"
                    }
                );
            }
            SettingsCoreRow::KeyHints => {
                self.config.show_key_hints = !self.config.show_key_hints;
                self.view_state.tips = self.config.show_key_hints;
                self.status = format!(
                    "Contextual key hints: {}",
                    if self.config.show_key_hints {
                        "on"
                    } else {
                        "hidden"
                    }
                );
            }
            SettingsCoreRow::Follow => {
                let next = match self.config.default_follow {
                    FollowMode::Off => FollowMode::Active,
                    FollowMode::Active | FollowMode::Suspended => FollowMode::Off,
                };
                self.config.default_follow = next;
                self.follow.set_enabled(next == FollowMode::Active);
                self.status = format!("Default follow: {}", next.label());
            }
            SettingsCoreRow::AutoRecord => {
                self.config.auto_record_takes = !self.config.auto_record_takes;
                out.merge(self.set_take_armed(self.config.auto_record_takes)?);
                self.status = format!(
                    "Auto-record takes: {} (live take {})",
                    if self.config.auto_record_takes {
                        "on"
                    } else {
                        "off"
                    },
                    if self.takes.armed {
                        "armed"
                    } else {
                        "disarmed"
                    }
                );
            }
            SettingsCoreRow::DefaultBpm => {
                let delta = step_sign as f64 * if coarse { 10.0 } else { 1.0 };
                self.config.default_bpm =
                    (self.config.default_bpm + delta).clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
                self.status = format!("Default new-song BPM: {:.0}", self.config.default_bpm);
            }
            SettingsCoreRow::DefaultRoot => {
                let delta = step_sign * if coarse { 12 } else { 1 };
                self.config.default_root_midi = (self.config.default_root_midi as isize + delta)
                    .clamp(
                        isize::from(MIN_DEFAULT_ROOT_MIDI),
                        isize::from(MAX_DEFAULT_ROOT_MIDI),
                    ) as u8;
                self.status = format!(
                    "Default new-song key: {}",
                    note_name(self.config.default_root_midi)
                );
            }
            SettingsCoreRow::DefaultScale => {
                let current = named_scale(&self.config.default_scale)
                    .unwrap_or_else(|| vec![0, 2, 3, 5, 7, 8, 10]);
                let hops = if coarse { 3 } else { 1 };
                let mut cur = current;
                let mut next_spec = cycle_scale(&cur, step_sign as i8);
                for _ in 1..hops {
                    cur = next_spec.intervals.to_vec();
                    next_spec = cycle_scale(&cur, step_sign as i8);
                }
                self.config.default_scale = next_spec.id.to_string();
                self.status = format!(
                    "Default new-song scale: {}",
                    scale_label(next_spec.intervals)
                );
            }
            SettingsCoreRow::LaunchQuantize => {
                return self.cycle_launch_boundary(step_sign);
            }
            SettingsCoreRow::EditTiming => {
                return self.toggle_edit_timing();
            }
            SettingsCoreRow::LateTolerance => {
                return self.adjust_late_tolerance(step_sign);
            }
        }
        self.settings_ui.config_dirty = true;
        Ok(out)
    }

    /// Reset the currently focused core row in Settings back to its authoritative default (`0` or `Backspace`).
    pub(crate) fn reset_focused_setting(&mut self) -> Result<Outcome> {
        use cadence_core::follow::FollowMode;
        use cadence_core::music::{named_scale, note_name, scale_label};
        let Some(row) = SettingsCoreRow::from_index(self.settings_ui.cursor) else {
            return Ok(Outcome::default());
        };
        let def = cadence_core::config::UserConfig::default();
        let proj_def = Project::default();
        let mut out = Outcome::default();
        match row {
            SettingsCoreRow::Theme => {
                self.config.theme = def.theme;
                self.status = format!("Reset Theme → {}", self.config.theme.label());
            }
            SettingsCoreRow::FontFamily => {
                self.config.font_family = def.font_family;
                self.status = format!("Reset Font → {}", self.config.font_family.label());
            }
            SettingsCoreRow::UiScale => {
                self.config.ui_scale = def.ui_scale;
                self.status = format!("Reset UI Scale → {:.0}%", self.config.ui_scale * 100.0);
            }
            SettingsCoreRow::Preset => {
                self.config.default_preset = def.default_preset;
                self.apply_layout_preset(def.default_preset);
            }
            SettingsCoreRow::Monitor => {
                self.config.show_output_monitor = def.show_output_monitor;
                out.merge(self.apply(Action::SetMonitor {
                    visible: self.config.show_output_monitor,
                })?);
                self.status = "Reset Output monitor → default".into();
            }
            SettingsCoreRow::TopBarCpu => {
                self.config.show_top_bar_cpu = def.show_top_bar_cpu;
                self.status = "Reset Top-bar DSP CPU → Visible".into();
            }
            SettingsCoreRow::TopBarMeter => {
                self.config.top_bar_meter = def.top_bar_meter;
                self.status = format!("Reset Top-bar stereo meter → {}", def.top_bar_meter.label());
            }
            SettingsCoreRow::ArrangeLaneMeters => {
                self.config.show_arrange_lane_meters = def.show_arrange_lane_meters;
                self.status = "Reset Arrange lane meters → Hidden".into();
            }
            SettingsCoreRow::KeyHints => {
                self.config.show_key_hints = def.show_key_hints;
                self.view_state.tips = def.show_key_hints;
                self.status = "Reset Contextual key hints → On".into();
            }
            SettingsCoreRow::Follow => {
                self.config.default_follow = def.default_follow;
                self.follow
                    .set_enabled(def.default_follow == FollowMode::Active);
                self.status = format!("Reset Default follow → {}", def.default_follow.label());
            }
            SettingsCoreRow::AutoRecord => {
                self.config.auto_record_takes = def.auto_record_takes;
                out.merge(self.set_take_armed(def.auto_record_takes)?);
                self.status = "Reset Auto-record takes → default".into();
            }
            SettingsCoreRow::DefaultBpm => {
                self.config.default_bpm = def.default_bpm;
                self.status = format!("Reset Default BPM → {:.0}", self.config.default_bpm);
            }
            SettingsCoreRow::DefaultRoot => {
                self.config.default_root_midi = def.default_root_midi;
                self.status = format!(
                    "Reset Default key → {}",
                    note_name(self.config.default_root_midi)
                );
            }
            SettingsCoreRow::DefaultScale => {
                self.config.default_scale = def.default_scale.clone();
                let label = named_scale(&self.config.default_scale)
                    .map(|s| scale_label(&s))
                    .unwrap_or("Natural Minor");
                self.status = format!("Reset Default scale → {label}");
            }
            SettingsCoreRow::LaunchQuantize => {
                let mut timing = self.doc.project().timing;
                timing.launch = proj_def.timing.launch;
                let label = format!(
                    "Reset Launch quantize → {}",
                    timing.launch.label(self.doc.project())
                );
                return self.commit(vec![Edit::SetLiveTiming { timing }], label);
            }
            SettingsCoreRow::EditTiming => {
                let mut timing = self.doc.project().timing;
                timing.edits = proj_def.timing.edits;
                return self.commit(
                    vec![Edit::SetLiveTiming { timing }],
                    "Reset Edit timing → default".into(),
                );
            }
            SettingsCoreRow::LateTolerance => {
                let mut timing = self.doc.project().timing;
                timing.late_tolerance_steps = proj_def.timing.late_tolerance_steps;
                let label = format!(
                    "Reset Late tolerance → {} steps",
                    timing.late_tolerance_steps
                );
                return self.commit(vec![Edit::SetLiveTiming { timing }], label);
            }
        }
        self.settings_ui.config_dirty = true;
        Ok(out)
    }

    pub(crate) fn reset_config(&mut self) {
        let def = cadence_core::config::UserConfig::default();
        self.apply_config(def);
        self.reload_sample_library_from_config();
        self.settings_ui.config_dirty = true;
        self.settings_ui.cursor = self
            .settings_ui
            .cursor
            .min(self.settings_row_targets().len().saturating_sub(1));
        self.status = "Settings reset to defaults · Ctrl+s saves config.json".into();
    }

    pub fn save_config(&mut self) -> Result<()> {
        let path = self.io.save_user_config(&self.config)?;
        self.settings_ui.config_dirty = false;
        self.status = format!("Saved settings to {}", path.display());
        Ok(())
    }
}
fn matches_query(query: &str, text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    query
        .split_whitespace()
        .all(|q| text.contains(&q.to_ascii_lowercase()))
}
pub fn kind_label(body: &NodeBody) -> &'static str {
    body.label()
}

/// A name for a new derived node, made from the source of its chain and what it does, such
/// as `Hats chance`. Stacked transforms share the source's name, so names stay short.
pub(crate) fn derivation_name(project: &Project, op: &TransformOp, main: Id) -> String {
    let source = project
        .chain(main)
        .first()
        .copied()
        .and_then(|id| project.node(id))
        .map_or_else(|| "Node".to_string(), |node| node.display_name());
    unique_name(
        &format!("{source} {}", op.label().to_lowercase()),
        project.nodes.iter().filter_map(|n| n.name_str()),
        Some(120),
    )
}

pub(crate) fn node_type_label(kind: NodeType) -> &'static str {
    match kind {
        NodeType::Notes => "Notes",
        NodeType::Rhythm => "Rhythm",
        NodeType::Values(ValueUnit::Degrees) => "Degree values",
        NodeType::Values(ValueUnit::Normalized) => "Normalized values",
    }
}

/// Choose a unique name derived from `base` (case-insensitive against `existing`),
/// stripping control chars and defaulting blank inputs to `"Untitled"`.
pub(crate) fn unique_name_in<'a>(
    base: &str,
    existing: impl IntoIterator<Item = &'a str>,
) -> String {
    unique_name_bounded(base, existing, None)
}

/// Choose a unique name derived from `base` (case-insensitive against `taken`),
/// stripping control chars and optionally clamping character length to `limit`.
pub(crate) fn unique_name<'a>(
    base: &str,
    taken: impl IntoIterator<Item = &'a str>,
    limit: Option<usize>,
) -> String {
    match limit {
        None => unique_name_in(base, taken),
        Some(lim) => unique_name_bounded(base, taken, Some(lim)),
    }
}

fn unique_name_bounded<'a>(
    base: &str,
    taken: impl IntoIterator<Item = &'a str>,
    limit: Option<usize>,
) -> String {
    let taken: Vec<&str> = taken.into_iter().collect();
    let trimmed = base.trim();
    let base = if trimmed.is_empty() {
        "Untitled"
    } else {
        trimmed
    };
    let clean: String = match limit {
        Some(lim) => base.chars().filter(|c| !c.is_control()).take(lim).collect(),
        None => base.chars().filter(|c| !c.is_control()).collect(),
    };
    let clean = if clean.trim().is_empty() {
        "Untitled".to_string()
    } else {
        clean
    };
    if !taken.iter().any(|t| t.eq_ignore_ascii_case(&clean)) {
        return clean;
    }
    for n in 2..=taken.len() + 2 {
        let suffix = format!(" {n}");
        let candidate = match limit {
            Some(lim) => format!(
                "{}{suffix}",
                clean
                    .chars()
                    .take(lim.saturating_sub(suffix.len()))
                    .collect::<String>()
            ),
            None => format!("{clean}{suffix}"),
        };
        if !taken.iter().any(|t| t.eq_ignore_ascii_case(&candidate)) {
            return candidate;
        }
    }
    format!("{clean} {}", taken.len() + 3)
}

fn move_id(current: Option<Id>, ids: &[Id], delta: isize) -> Option<Id> {
    if ids.is_empty() {
        None
    } else {
        let index = current
            .and_then(|id| ids.iter().position(|&candidate| candidate == id))
            .unwrap_or(0);
        Some(ids[(index as isize + delta).clamp(0, ids.len() as isize - 1) as usize])
    }
}

/// Shared URL/filename slugifier used by File Hub default paths and Bounce export filenames.
pub(crate) fn slugify(raw: &str, fallback: &str, max_chars: Option<usize>) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || ch == '-' || ch == '_')
            && !out.ends_with('-')
            && !out.is_empty()
        {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        fallback.to_string()
    } else if let Some(max) = max_chars {
        trimmed.chars().take(max).collect()
    } else {
        trimmed.to_string()
    }
}

/// Shared cyclic group-start jump helper for vertical control lists, Settings, and Song Properties.
pub(crate) fn jump_group_index(groups: &[&str], current: usize, forward: bool) -> Option<usize> {
    if groups.is_empty() {
        return None;
    }
    let starts: Vec<usize> = groups
        .iter()
        .enumerate()
        .filter_map(|(i, g)| (i == 0 || *g != groups[i - 1]).then_some(i))
        .collect();
    let cur = current.min(groups.len() - 1);
    if starts.len() <= 1 {
        return Some(cur);
    }
    if forward {
        Some(
            starts
                .iter()
                .copied()
                .find(|&s| s > cur)
                .unwrap_or(starts[0]),
        )
    } else {
        Some(
            starts
                .iter()
                .copied()
                .rev()
                .find(|&s| s < cur)
                .or_else(|| starts.last().copied())
                .unwrap_or(0),
        )
    }
}

pub(crate) fn filter_groove_roots_for(asset_base: &Path, preset_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::with_capacity(preset_roots.len() + 1);
    let project_presets = asset_base.join("presets");
    roots.push(project_presets);
    for r in preset_roots {
        if !roots.iter().any(|existing| existing == r) {
            roots.push(r.clone());
        }
    }
    roots
}
