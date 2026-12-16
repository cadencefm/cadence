//! Session/controller for the retained material workspace.
//! Musical edits pass through one validated transaction; key input is an adapter.
use crate::drafts::{Draft, DraftOutcome, DraftView, PropertySheet, WorkflowDraft, WorkflowKind};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::SampleIssue;
use cadence_core::material::{self, Audition, Block, BlockKind, Home, AUDITION_RACK_ID};
use cadence_core::mixer::{
    Duck, EffectDevice, EffectParam, LiveFlags, OutParam, Rack, RackRef, RackRole, RackSend,
};
use cadence_core::presets::{PresetCatalog, RackPreset, RACK_PRESET_VERSION};
use cadence_core::rack::{
    module_sample_key, InPort, ModuleKind, ModuleKindTag, ModuleParam, PanelPin, PatchCable,
    RackModule, RackParam, RackPatch, RackTemplate, RackZone, ZoneParam,
};
use cadence_core::runtime::{SampleBank, TransportIntent};
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::score::ScoreWindow;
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
mod capture_session;
mod clipboard;
pub(crate) mod commands;
mod controls;
mod devices;
mod document;
pub mod drafts;
mod editing;
mod feedback;
mod file_hub;
mod follow;
mod generation;
mod groove_browser;
mod hints;
pub mod host_io;
mod input;
pub mod keys;
pub mod layout;
mod links_ui;
mod live_session;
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
mod preferences;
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
mod workspace;
pub use workspace::{ArrangeUiState, BankUiState, MixerUiState};
mod zones;

pub use action::{Action, ChainSite, PlacedSound, SampleEditOp};
pub use arrangement::{ArrangeView, EventInspectionView, EventSourceView};
pub use bounce::{BounceRequest, BounceScope, BounceTarget};
pub use browser::{BrowserAction, BrowserEntryView, BrowserView};
pub use capture_session::MidiState;
pub use commands::TransportCommand;
pub use controls::{Control, ControlTarget};
pub use devices::{
    format_buffer_latency, format_sample_rate, AudioDeckRow, AudioDevicesState, DevicesTab,
};
pub use document::{load_document_with_io, load_project_with_io};
pub use drafts::pattern as authoring;
pub use drafts::workflow;
pub use editing::snap_note_gate;
pub use file_hub::{
    ExportMode, ExportScopeKind, ExportSummary, FileDialogRequest, FileEntryKind, FileHubTab,
};
pub use groove_browser::{GrooveBrowserItemView, GrooveBrowserPreview, GrooveBrowserView};
pub use host_io::{
    find_import_format_by_ext, find_import_format_for_path, DirEntryInfo, FileMetadataSummary,
    HostIo, ImportFormatSpec, ImportedProject, MemoryHostIo,
};
pub use input::responder::PieBinding;
pub use input::{format_key_stroke, normalize_shifted_key, parse_key_stroke};
pub use keys::{DecodedKey, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeySequence, KeyStep};
pub use layout::{
    DeckKind, MaterialEditScope, MaterialRackState, MaterialRackTab, ScoreInlineFocus,
    ScoreLensState,
};
pub use midi::{MidiConnectRequest, MidiLogEntry, MidiPort};
pub use palette::{PaletteCategoryTone, PaletteItemView, PaletteView};
pub use param_ops::{PinScope, ScoreControl, ScorePin};
pub use perform::{
    LiveAuditionSummary, LivePendingItem, LiveStateSnapshot, LiveTakeSummary, StageChoice,
    LANE_KEYS, SECTION_KEYS,
};
pub use picker::PickerView;
pub use pointer::{BankPane, PointerDragSession, PointerOp};
pub use preset_browser::{PresetBrowserItemView, PresetBrowserView};
pub use preview::{AssetsInspection, InspectionReport, NodeInspection};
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
pub use state::{AssetCatalogs, HelpUiState, SampleToolbarField, SettingsUiState, TakeSession};
pub use transport::Transport;
pub use value_editor::{ValueCursorView, ValueInputView};
pub use view::HelpTab;
pub use workspace::{FocusContext, HoverContext, MacroUiState, RackUiState, SampleDeckUiState};
pub use zones::ZoneControl;

use browser::BrowserTarget;
use cadence_core::arrangement_view::EventKey;
use capture_session::CaptureSession;
pub use document::Document;
use document::{absolute_parent_with_io, HistoryStep};
use input::Input;
use live_session::LiveSession;
use state::{ActiveOverlay, OverlayCard, OverlayStack, WorkspaceMode};
use workspace::Navigation;
use workspace::Workspace as WorkspaceController;

/// Which graph the Graph deck shows: sound from parts to the master, or music from where
/// it is written to where it is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GraphMode {
    #[default]
    Signal,
    Composition,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Workspace {
    #[default]
    Arrange,
    Pattern,
    Mixer,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    Library,
    #[default]
    Canvas,
    Inspector,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditScope {
    #[default]
    Definition,
    Placement(Id),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Detail {
    #[default]
    None,
    Orbit(Option<Id>),
    Rack(RackRef),
    Effect(Id),
}

/// Focused interactive slot within the selected rack strip on the Mixer deck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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
/// A live voice has one gate for each rack and pitch. Perform attacks and
/// releases in delivery order, including across merged outcomes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LiveNoteEvent {
    On(RackNoteOn),
    Off(RackNoteOff),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackNoteOn {
    pub rack_id: Id,
    pub midi: u8,
    pub velocity: f32,
    pub sustain: bool,
    pub lane_id: Option<Id>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RackNoteOff {
    pub rack_id: Id,
    pub midi: u8,
}
/// Arrangement exports may produce stems. A take replays one stereo performance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportSource {
    Arrangement {
        mode: ExportMode,
        start_step: u64,
        steps: u64,
    },
    ActiveTake,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportRequest {
    pub path: PathBuf,
    pub sample_rate: u32,
    pub source: ExportSource,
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
    pub live_notes: Vec<LiveNoteEvent>,
    pub clear_mixer_meters: Option<Option<RackRef>>,
    pub export: Option<ExportRequest>,
    pub bounce: Option<BounceRequest>,
    pub inspection: Option<InspectionReport>,
    pub quit: bool,
    /// True when the user explicitly confirmed `"Discard & Quit"`, instructing the host
    /// to clear any crash-recovery autosave snapshot before exiting.
    pub discard_recovery: bool,
    /// Outgoing semantic MIDI feedback packets (OLED display, RGB pad/transport LEDs, CC echo).
    pub midi_feedback: Vec<cadence_core::midi_map::MidiFeedback>,
    /// Independent changes to the MIDI input and feedback destination.
    pub midi_connect: MidiConnectRequest,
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
    fn releasing(notes: impl IntoIterator<Item = RackNoteOff>) -> Self {
        Self {
            live_notes: notes.into_iter().map(LiveNoteEvent::Off).collect(),
            ..Self::default()
        }
    }

    /// Merge every field of `src` into `self` with zero silent drops.
    /// Destructuring all fields ensures any future `Outcome` field must be handled explicitly.
    pub fn merge(&mut self, src: Outcome) {
        let Outcome {
            changed,
            samples_changed,
            project_boundary,
            transport,
            audition,
            live_notes,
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
        self.live_notes.extend(live_notes);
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
        self.midi_connect.merge(midi_connect);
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

use state::{SettingsCoreRow, SettingsDirKind, SettingsRowTarget};

/// Public session facade. Each field owns its transitions behind a module boundary.
pub struct App {
    doc: Document,
    io: Arc<dyn HostIo>,
    input: Input,
    workspace: WorkspaceController,
    overlays: OverlayStack,
    preferences: preferences::Preferences,
    session: LiveSession,
    capture: CaptureSession,
    feedback: feedback::Feedback,
    assets: AssetCatalogs,
}

impl App {
    /// Construct a pure in-memory session backed by [`MemoryHostIo`] with zero OS filesystem reads.
    pub fn new_in_memory(project: Project, save_path: PathBuf) -> Result<Self> {
        Self::new_in_memory_with_flags(project, LiveFlags::default(), save_path)
    }

    /// Construct a pure in-memory session with explicit [`LiveFlags`] and zero OS filesystem reads.
    pub fn new_in_memory_with_flags(
        project: Project,
        flags: LiveFlags,
        save_path: PathBuf,
    ) -> Result<Self> {
        let root = save_path
            .parent()
            .filter(|p| p.is_absolute() && !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/virtual"));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(root));
        let project_dir = absolute_parent_with_io(io.as_ref(), &save_path)?;
        let library = SampleLibrary::empty_virtual(project_dir);
        Self::with_host_io(project, flags, save_path, library, io)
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
        let preferences = preferences::Preferences::default();
        let assets = AssetCatalogs::discover(
            library,
            io.as_ref(),
            &save_path,
            &asset_base,
            preferences.get(),
        );
        let groove_bank = assets.filter_grooves().compiled_bank();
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
            live.compile_with_grooves(doc.project(), doc.flags(), None, groove_bank)?;
        let workspace = WorkspaceController::new(doc.project());
        let mut app = Self {
            doc,
            io,
            input: Input::default(),
            workspace,
            overlays: OverlayStack::default(),
            session: LiveSession::new(live, audio_score, preferences.get().auto_record_takes),
            preferences,
            capture: CaptureSession::default(),
            feedback: Default::default(),
            assets,
        };
        app.sync_loaded_samples();
        app.normalize_focus();
        app.select_at_cursor();
        Ok(app)
    }
    /// Authoritative `RackUiState` for Voice Rack `rack_id`, read directly from the owning tile.
    pub(crate) fn rack_ui_for(&self, rack_id: Id) -> &RackUiState {
        self.workspace.rack_ui_for_rack(rack_id)
    }

    pub fn mixer_ui(&self) -> &MixerUiState {
        self.workspace.mixer()
    }

    pub fn mixer_viewport_context(&self, tile: layout::TileId) -> Option<(view::ListZoom, usize)> {
        let deck = self.workspace.lens_at(DeckKind::Mixer, Some(tile))?;
        Some((deck.state.mixer.zoom(), self.doc.project().racks.len() + 1))
    }

    pub fn set_mixer_viewport(&mut self, tile: layout::TileId, capacity: view::MixerCapacity) {
        self.workspace.update_mixer_viewport(tile, capacity);
    }

    /// Reconcile cursor windows once all visible tiles have received their dimensions.
    pub fn sync_viewport_metrics(&mut self) {
        self.workspace.invalidate_score_page();
        let page_steps = self.arrange_page_steps();
        self.set_arrange_page_size(page_steps);
        self.sync_viewports();
    }

    pub(crate) fn sync_viewports(&mut self) {
        self.sync_arrange_viewport();
        self.sync_mixer_scroll();
    }

    /// Publish a transient message from the host.
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.feedback.show(msg.into());
    }

    pub fn status(&self) -> &str {
        self.feedback.status(&self.capture, self.takes())
    }

    pub fn prepend_status_warning(&mut self, warning: impl Into<String>) {
        self.feedback.prepend_warning(warning.into());
    }

    pub fn config(&self) -> &cadence_core::config::UserConfig {
        self.preferences.get()
    }

    pub fn transport(&self) -> &Transport {
        self.session.transport()
    }

    pub fn live(&self) -> &cadence_core::live::Performance {
        self.session.performance()
    }

    pub fn from_here(&self) -> bool {
        self.session.is_from_here_armed()
    }

    pub fn set_from_here(&mut self, enabled: bool) {
        self.session.set_from_here(enabled);
    }

    pub fn last_export_summary(&self) -> Option<&ExportSummary> {
        self.session.last_export()
    }

    pub fn devices(&self) -> &AudioDevicesState {
        self.capture.devices()
    }

    pub fn recording(&self) -> &RecordingState {
        self.capture.recording()
    }

    pub fn midi(&self) -> &MidiState {
        self.capture.midi()
    }

    /// Publish the actual connection, including a failed or closed input.
    #[must_use = "release the previous input's sounding notes on the audio engine"]
    pub fn replace_midi_input(&mut self, port: MidiPort) -> Vec<RackNoteOff> {
        self.doc.break_coalesce();
        self.capture.replace_midi_input(port)
    }

    pub fn set_midi_out_port(&mut self, port: MidiPort) {
        self.capture.connect_midi_output(port);
    }

    pub fn takes(&self) -> &TakeSession {
        self.session.takes()
    }

    pub fn assets(&self) -> &AssetCatalogs {
        &self.assets
    }

    pub fn settings_ui(&self) -> &SettingsUiState {
        self.overlays.settings()
    }

    pub fn help_ui(&self) -> &HelpUiState {
        self.overlays.help()
    }

    pub fn rack_ui(&self) -> &RackUiState {
        self.workspace.rack_ui()
    }

    pub fn sample_ui(&self) -> &SampleDeckUiState {
        self.workspace.sample()
    }

    pub fn score_viewport(&self) -> &layout::ScoreLensState {
        self.workspace.score_state()
    }

    pub fn arrange_ui(&self) -> &ArrangeUiState {
        self.workspace.arrange()
    }

    pub fn detail(&self) -> Detail {
        self.workspace.detail()
    }

    pub fn scope(&self) -> EditScope {
        self.workspace.pattern_scope()
    }

    pub fn set_scope(&mut self, scope: EditScope) {
        self.workspace.set_pattern_scope(scope);
    }

    pub fn selected_node(&self) -> Option<Id> {
        self.workspace.selection().node()
    }

    pub fn selected_lane(&self) -> Option<Id> {
        self.workspace.selection().lane()
    }

    pub fn selected_placement(&self) -> Option<Id> {
        self.workspace.selection().placement()
    }

    pub fn selected_rack(&self) -> RackRef {
        self.workspace.selection().rack()
    }

    pub(crate) fn set_selected_rack(&mut self, rack: RackRef) {
        self.workspace.select_rack(rack);
        self.sync_mixer_scroll();
    }

    pub fn selected_voice_rack_id(&self) -> Option<Id> {
        self.workspace.selection().voice_rack(self.project())
    }

    pub fn cursor(&self) -> usize {
        self.workspace.pattern_state().position.step()
    }

    pub fn set_cursor(&mut self, step: usize) {
        self.focus_material_voice(step, self.note_voice());
    }

    pub(crate) fn focus_material_voice(&mut self, step: usize, voice: usize) {
        self.workspace
            .move_material_cursor(self.doc.project(), step, voice);
    }

    pub fn note_voice(&self) -> usize {
        self.workspace.pattern_state().position.voice()
    }

    pub fn set_note_voice(&mut self, voice: usize) {
        self.focus_material_voice(self.cursor(), voice);
    }

    pub fn control_cursor(&self) -> usize {
        self.workspace.control_cursor()
    }

    pub fn set_control_cursor(&mut self, control_cursor: usize) {
        self.workspace
            .focus_control(&self.control_descriptors(), control_cursor);
    }

    pub fn source_cursor(&self) -> usize {
        self.workspace.pattern_state().position.source()
    }

    pub fn set_source_cursor(&mut self, source_cursor: usize) {
        self.workspace
            .select_source(self.doc.project(), source_cursor);
    }

    pub fn query(&self) -> &str {
        self.bank_ui().query().as_str()
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.workspace.accept_material_query(query.into().into());
    }

    /// Configure a directory for streaming auto-recorded session take journals.
    /// When unset (default for pure/headless runs), takes record in memory only.
    pub fn set_session_takes_dir(&mut self, dir: PathBuf) {
        self.session.set_takes_dir(dir);
    }
    /// Snapshot of the currently rolling take, or the most recently sealed take.
    pub fn current_take(&self) -> Option<cadence_core::take::Take> {
        self.session.current_take()
    }
    /// Disk path of the currently open session take journal, if disk-backed.
    pub fn active_take_path(&self) -> Option<&Path> {
        self.session
            .takes()
            .active
            .as_ref()
            .and_then(|t| t.path.as_deref())
    }
    /// Disk path of the most recently sealed session take journal, if disk-backed.
    pub fn last_sealed_take_path(&self) -> Option<&Path> {
        self.session.takes().last_sealed_path.as_deref()
    }
    /// Read-only access to the injected [`HostIo`] implementation.
    pub fn host_io(&self) -> &dyn HostIo {
        self.io.as_ref()
    }

    /// Update the recent-project list through the host's path and preferences policy.
    /// The in-memory change remains available for a manual save after an I/O error.
    pub fn record_recent_project(&mut self, path: &Path) -> Result<()> {
        let canonical = self
            .io
            .canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf());
        self.preferences.record_recent(canonical);
        self.preferences
            .persist_if_enabled(self.io.as_ref())
            .context("Could not save recent project to config")
    }

    /// Once a project operation has succeeded, a preferences failure is a
    /// warning, not a failure of the project operation itself.
    fn note_project_success(&mut self, path: &Path) {
        if let Err(error) = self.record_recent_project(path) {
            self.prepend_status_warning(format!("{error:#}"));
        }
    }

    /// Export the current (or most recently sealed) take to `path`.
    pub fn save_take(&mut self, path: &Path) -> Result<cadence_core::take::Take> {
        self.session.save_take(self.io.as_ref(), path)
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
        self.session.audio_score()
    }
    /// The compiled ring window (score + provenance + required instruments).
    pub fn audio_compiled(&self) -> &ScoreWindow {
        self.session.audio_score()
    }
    pub fn audition(&self) -> Option<Audition> {
        self.session.performance().audition
    }
    pub fn is_auditioning(&self) -> bool {
        self.session.performance().audition.is_some()
    }
    pub fn has_preview_audition(&self) -> bool {
        self.session.preview_audition().is_some()
    }
    pub fn is_any_auditioning(&self) -> bool {
        self.session.has_any_audition()
    }
    pub fn has_pending_or_active_audition(&self) -> bool {
        self.is_any_auditioning()
            || (self.is_sample_browser()
                && self.assets.pending_sample_action() == Some(state::SampleIntent::Audition))
    }
    pub fn is_solo_auditioning(&self) -> bool {
        self.session.performance().audition.is_some_and(|a| a.solo)
    }
    pub fn audition_node(&self) -> Option<Id> {
        self.session.performance().audition.map(|a| a.node)
    }
    pub fn scope_rack(&self) -> Option<Id> {
        self.detail_voice_rack_id()
            .filter(|_| self.deck_active())
            .or_else(|| {
                self.sample_deck_focused()
                    .then(|| self.focused_sample_target().map(|(id, _, _)| id))
                    .flatten()
            })
            .or_else(|| self.session.performance().audition.map(|a| a.rack))
            .or_else(|| self.preview_audition_rack())
            .or_else(|| self.selected_voice_rack_id())
    }
    pub fn sync_loaded_samples(&mut self) {
        self.assets
            .sync_score(self.doc.compiled(), self.io.as_ref());
    }

    pub fn prepare_take_samples(
        &mut self,
        scores: &[(u64, ScoreWindow)],
    ) -> Result<Vec<SampleBank>> {
        let report = self.assets.take_samples(scores, self.io.as_ref());
        report
            .ensure_ready()
            .context("Take needs unavailable samples. Open it with --project in its folder")?;
        Ok(report.segments)
    }

    pub(crate) fn resolve_library_sample_path(&self, locator: &str) -> Option<PathBuf> {
        self.assets.resolve_sample_path(self.io.as_ref(), locator)
    }
    pub fn sample_bank(&self) -> SampleBank {
        self.assets.bank()
    }
    pub fn sample_issues(&self) -> &[SampleIssue] {
        self.assets.issues()
    }
    pub fn required_sample_issues(&self) -> Vec<&SampleIssue> {
        self.assets
            .issues()
            .iter()
            .filter(|s| {
                self.doc
                    .compiled()
                    .required_rack_ids()
                    .contains(&s.key.rack_id)
            })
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
        self.assets.sample(sample_key)
    }
    pub fn dirty(&self) -> bool {
        match self.overlays.preview_document(&self.doc) {
            Some(base) => self.doc.dirty_for(&base.project),
            None => self.doc.dirty(),
        }
    }
    pub(crate) fn has_preview_browser(&self) -> bool {
        self.overlays.is_preview_browser()
    }
    pub(crate) fn cancel_active_preview_browser(&mut self) -> Result<Outcome> {
        match self.overlays.take_preview() {
            Some(ActiveOverlay::PresetBrowser(pb)) => self.restore_preset_preview(*pb),
            Some(ActiveOverlay::GrooveBrowser(gb)) => self.restore_groove_preview(*gb),
            _ => Ok(Outcome::default()),
        }
    }
    pub fn command_line(&self) -> Option<&str> {
        self.overlays.palette().map(|p| p.list.query.as_str())
    }
    pub fn authoring_view(&self) -> Option<DraftView> {
        self.overlays
            .properties()
            .map(|sheet| sheet.view(self.doc.project()))
    }
    pub fn is_authoring(&self) -> bool {
        self.overlays.properties().is_some()
    }
    pub fn is_value_input(&self) -> bool {
        self.overlays.value_input().is_some()
    }
    pub fn search_line(&self) -> Option<&str> {
        self.overlays
            .search_query()
            .map(input::MaterialQuery::as_str)
    }
    pub fn show_help(&self) -> bool {
        matches!(
            self.overlays.top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            })
        )
    }
    pub fn show_settings(&self) -> bool {
        matches!(self.overlays.top(), Some(ActiveOverlay::Settings))
    }
    #[inline]
    pub fn is_compose_halo_active(&self) -> bool {
        self.overlays.is_empty()
            && self.input.mode() == WorkspaceMode::Normal
            && self.workspace.bloom().active()
            && self.normal_scope() == commands::NormalScope::PatternNotes
    }
    #[inline]
    pub fn is_normal(&self) -> bool {
        self.overlays.is_empty() && self.input.mode() == WorkspaceMode::Normal
    }
    #[inline]
    pub fn hovered_context(&self) -> Option<pointer::HoveredContext> {
        self.workspace.hovered_context()
    }
    #[inline]
    pub fn set_hovered_context(&mut self, hovered: Option<pointer::HoveredContext>) {
        self.workspace.set_hover(hovered);
    }
    #[inline]
    pub fn is_hover_suppressed_until_move(&self) -> bool {
        self.workspace.hover_suppressed()
    }
    #[inline]
    pub fn clear_hover_suppression(&mut self) {
        self.workspace.allow_hover();
    }
    pub fn ui_mode_kind(&self) -> view::UiModeKind {
        match self.overlays.top() {
            Some(ActiveOverlay::Radial(r)) if r.leader() == Some(RadialLeader::Stage) => {
                view::UiModeKind::Jam
            }
            Some(_) => view::UiModeKind::Overlay,
            None => match self.input.mode() {
                WorkspaceMode::Normal if self.is_compose_halo_active() => view::UiModeKind::Compose,
                WorkspaceMode::Normal => view::UiModeKind::Normal,
                WorkspaceMode::Jam => view::UiModeKind::Jam,
            },
        }
    }
    pub fn show_inspection(&self) -> bool {
        matches!(
            self.overlays.top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Inspect | OverlayCard::Assets,
                ..
            })
        )
    }
    pub fn show_assets(&self) -> bool {
        matches!(
            self.overlays.top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Assets,
                ..
            })
        )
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
            ConfirmAction::LoadTake(_) if self.session.takes().needs_confirmation() => {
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
            ConfirmAction::LoadTake(_) if self.session.takes().needs_confirmation() => (
                "UNSAVED TAKE",
                "The current take has not been saved.\nSave the take before loading, or discard it and load?"
                    .into(),
            ),
            ConfirmAction::LoadTake(_) => ("LOAD TAKE", "Load the selected take?".into()),
            ConfirmAction::DeleteRack(id) => (
                "DELETE RACK",
                self.rack_delete_summary(*id).unwrap_or_else(|_| "Rack missing".into()),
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
                "Discard this unsaved take and its marks?".into(),
            ),
            ConfirmAction::ClearMidiMappings => {
                let count = self.config().midi_mappings.len();
                (
                    "CLEAR USER MIDI MAPPINGS",
                    format!(
                        "Clear {count} user MIDI mapping{}? Built-in profile bindings remain.",
                        if count == 1 { "" } else { "s" }
                    ),
                )
            }
            ConfirmAction::SwitchMidiProfile(target_id) => {
                let target_name = cadence_core::midi_map::MidiProfile::by_id(target_id).name;
                let detail = match (
                    self.midi().custom_profile(),
                    self.config().midi_mappings.len(),
                ) {
                    (Some(custom), 0) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}'.",
                        custom.name
                    ),
                    (Some(custom), n) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}' and clears {n} user mapping{}.",
                        custom.name,
                        if n == 1 { "" } else { "s" }
                    ),
                    (None, n) => format!(
                        "Switch profile to {target_name}? Clears {n} user mapping{}.",
                        if n == 1 { "" } else { "s" }
                    ),
                };
                ("SWITCH MIDI PROFILE", detail)
            }
        })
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
        self.deck_visible() && self.detail() != Detail::None
    }
    /// Whether the Take deck currently has focus.
    pub fn take_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Take)
    }
    /// Whether the Relationship / Patchbay Graph deck currently has focus.
    pub fn graph_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Graph)
    }
    /// Whether the Assignable Project Macros deck currently has focus.
    pub fn macros_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Macros)
    }
    /// Currently held MIDI notes across keyboard Jam + hardware MIDI (for Jam keyboard HUD).
    pub fn held_midi_notes(&self) -> Vec<u8> {
        self.capture.held_pitches()
    }
    fn release_all_notes(&mut self) -> Outcome {
        self.capture.release_all_notes()
    }
    pub fn deck_focused(&self) -> bool {
        self.layout().focused().is_some_and(|d| d.kind.is_object())
    }
    pub fn detail_rack(&self) -> Option<RackRef> {
        match self.detail() {
            Detail::Rack(r) => Some(r),
            _ => None,
        }
    }
    pub fn detail_voice_rack_id(&self) -> Option<Id> {
        match self.detail() {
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
        self.bank_visible_nodes(self.bank_ui(), true)
    }
    pub fn node(&self, id: Id) -> Option<&Node> {
        self.doc.project().node(id)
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
        self.rack(id).and_then(|r| r.voice_patch())
    }
    pub fn lane(&self, id: Id) -> Option<&Lane> {
        self.doc.project().lane(id)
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
        self.material_context().block(id)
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
        self.selected_node().and_then(|id| self.node(id))
    }
    pub fn selected_lane_object(&self) -> Option<&Lane> {
        self.selected_lane().and_then(|id| self.lane(id))
    }
    pub fn selected_rack_object(&self) -> Option<&Rack> {
        self.rack_ref(self.selected_rack())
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
    pub(crate) fn material_context(&self) -> workspace::MaterialContext<'_> {
        self.workspace.material_context(self.doc.project())
    }
    pub fn current_length(&self) -> usize {
        self.material_context().length()
    }
    pub fn length_of(&self, node: Option<Id>, scope: EditScope) -> usize {
        self.material_context().length_of(node, scope)
    }
    pub fn current_value(&self, step: usize) -> Result<NodeValue> {
        self.value_of(self.selected_node(), self.scope(), step)
    }
    pub fn value_of(&self, node: Option<Id>, scope: EditScope, step: usize) -> Result<NodeValue> {
        self.material_context().value_of(node, scope, step)
    }
    pub(crate) fn reload_presets_with_status(&mut self) -> usize {
        self.reload_presets();
        let total = self.presets().entries().len();
        let grooves = self.filter_grooves().len();
        self.feedback.show(format!(
            "Reloaded {total} Rack preset{} · {grooves} filter groove{}",
            if total == 1 { "" } else { "s" },
            if grooves == 1 { "" } else { "s" }
        ));
        total
    }

    pub(crate) fn reload_sample_library_from_config(&mut self) {
        self.assets.rediscover_samples(
            self.io.as_ref(),
            self.doc.save_path(),
            self.preferences.get(),
        );
        self.sync_loaded_samples();
    }

    /// Clear all transient modal/overlay session state cleanly back to baseline.
    pub(crate) fn dismiss_transient_modals(&mut self) {
        self.stop_pending_browser_audition();
        self.clear_entry_state();
        self.overlays.clear();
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
        if let Err(error) = self.session.takes().require_saved_recovery() {
            self.feedback.show(format!("{error:#}"));
        } else if self.dirty() {
            self.open_confirm_overlay(ConfirmAction::Quit);
        } else if let Err(error) = self.finish_take_for_exit() {
            self.feedback.show(format!("{error:#}"));
        } else {
            out.quit = true;
        }
        out
    }

    /// Open a destructive confirmation modal on [`OverlayStack`].
    pub(crate) fn open_confirm_overlay(&mut self, action: ConfirmAction) {
        self.overlays.open_confirm(action);
    }

    /// Present a sheet and its opening message together.
    pub(crate) fn open_sheet_overlay(&mut self, overlay: ActiveOverlay) {
        match &overlay {
            ActiveOverlay::Properties(sheet) => self.feedback.show(sheet.mode_name().into()),
            ActiveOverlay::Search { .. } => self.feedback.show("Filter material".into()),
            _ => {}
        }
        self.overlays.open_sheet(overlay);
    }

    pub(crate) fn open_card_overlay(&mut self, kind: OverlayCard, scroll: usize) {
        self.feedback.show(
            match kind {
                OverlayCard::Help => "Help",
                OverlayCard::Inspect => "Material dependencies",
                OverlayCard::Assets => "Sample readiness",
            }
            .into(),
        );
        self.open_sheet_overlay(ActiveOverlay::Card { kind, scroll });
    }

    pub(crate) fn open_help_overlay(&mut self) {
        self.open_help_view(None, 0);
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
