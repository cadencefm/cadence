//! Session/controller for the retained material workspace.
//! Musical edits pass through one validated transaction; key input is an adapter.
use crate::drafts::{Draft, DraftOutcome, PropertySheet, WorkflowDraft, WorkflowKind};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::SampleIssue;
use cadence_core::material::{self, Audition, Block, BlockKind, Home, AUDITION_RACK_ID};
use cadence_core::mixer::{
    Duck, EffectDevice, EffectParam, LiveFlags, OutParam, Rack, RackRef, RackRole, RackSend,
};
use cadence_core::presets::{PresetCatalog, RackPreset};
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

pub(crate) mod commands;
mod confirmation;
mod controller;
mod controls;
pub mod drafts;
mod feedback;
mod generation;
pub mod host_io;
pub mod keys;
pub mod layout;
mod links_ui;
mod live_session;
pub mod ops;
mod param_ops;
mod preview_browser;
mod state;
pub mod view;

pub use controller::dispatch::playback::preview::PlaybackToggle;
pub use controller::dispatch::playback::Playback;
pub use controller::dispatch::{BypassTarget, HandGesture, MixTarget, ScoreGesture, SpanEdge};
use controller::dispatch::{TimingChange, TimingField};
pub use controller::editor::Editor;
pub use controller::editor::{phrase_bloom, pointer, rack, radial, selection};
use controller::hardware::Hardware;
pub use controller::App;
pub(crate) use controller::{
    dispatch::playback::{document, follow, overrides, perform, preview, sections, transport},
    dispatch::{bounce, clipboard, recording, GroupOperation},
    editor::{
        arrangement, browser, editing, file_hub, groove_browser, input, navigation, picker,
        preset_browser, sample_deck, song_props, value_editor, workspace, zones,
    },
    hardware::{capture_session, devices, midi, preferences},
};

pub use workspace::{ArrangeUiState, BankUiState, Cursor, MixerUiState};

pub use arrangement::{ArrangeView, EventInspectionView, EventSourceView};
pub use bounce::{BounceRequest, BounceScope, BounceTarget};
pub use browser::{BrowserAction, BrowserEntryView, BrowserView};
pub use capture_session::MidiState;
pub use capture_session::{CapturedAudio, RecordingInput, RecordingState, RecordingWrite};
use commands::palette;
pub use commands::performance::{LANE_KEYS, SECTION_KEYS};
pub use commands::{CommandView, ConfirmVerb, Replacement, StudioCommand, TransportCommand};
pub use controller::dispatch::playback::assets::{AssetCatalogs, SampleRoots};
pub use controls::{Control, ControlTarget, Controls, DuckField};
pub use devices::{
    format_buffer_latency, format_sample_rate, AudioDeckRow, AudioDevicesState, DevicesTab,
};
pub use document::{load_document_with_io, load_project_with_io};
pub use drafts::pattern as authoring;
pub use drafts::workflow;
pub use editing::snap_note_gate;
pub use file_hub::export::{ExportRequest, ExportSource};
pub use file_hub::{
    ExportMode, ExportScopeKind, ExportSummary, FileDialogKind, FileDialogRequest, FileEntryKind,
    FileHubTab, FileHubTarget,
};
pub use groove_browser::{GrooveBrowserItemView, GrooveBrowserPreview, GrooveBrowserView};
pub use host_io::{
    find_import_format_by_ext, find_import_format_for_path, DirEntryInfo, FileLookup,
    FileMetadataSummary, HostIo, ImportFormatSpec, ImportedProject, MemoryHostIo,
};
pub use input::responder::{Bindings, PieBinding, ResponderId};
pub use input::{format_key_stroke, normalize_shifted_key, parse_key_stroke, Input, MaterialQuery};
pub use keys::{DecodedKey, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeySequence, KeyStep};
pub use layout::{
    DeckKind, MaterialEditScope, MaterialRackState, MaterialRackTab, ScoreInlineFocus,
    ScoreLensState,
};
pub use live_session::{MixFlag, Staging, SwitchIntent, TakeGesture, TakeSession};
pub use midi::{MidiConnectRequest, MidiLogEntry, MidiPort, Surface as MidiSurface};
pub use ops::{
    AudioInputDeviceChoice, ChainSite, HardwareOp, LiveMixTarget, LiveOp, MaterialEdit, ParamOp,
    PlacedSound, RackOp, SampleEditOp, SampleSongOp, ScoreEdit, SessionOp, SongOp, ViewOp,
};
pub use palette::{PaletteCategoryTone, PaletteItemView, PaletteView};
pub use param_ops::{Parameters, PinScope, ScoreControl, ScorePin};
pub use perform::{
    LiveAuditionSummary, LivePendingItem, LiveStateSnapshot, LiveTakeSummary, StageChoice,
};
pub use picker::PickerView;
pub use pointer::{BankPane, PointerDragSession, WorkspaceOp};
pub use preset_browser::{PresetBrowserItemView, PresetBrowserView};
use preview::AuditionRequest;
pub use preview::{AssetsInspection, InspectionReport, NodeInspection};
pub use rack::{RackChainFocus, RackTab};
pub use radial::{
    cap_petals_with_overflow, is_safe_radial_tag, BranchPatternPreset, PatternQuickTransform,
    PlacementQuickWrap, QuantizeMode, RadialCommand, RadialLeader, RadialMenuState, RadialOrigin,
    RadialPetal, RadialPetalKind, RadialRing, RadialTarget, RootMaterialKind, SafeTag,
    MAX_RADIAL_PETALS, RESERVED_RADIAL_TAGS,
};
pub use recording::{RecordingHostCommand, RecordingMode, RecordingRequest, StartRecordingOpts};
pub use sample_deck::SampleCommand;
pub use song_props::{SongPropRow, SongPropRowView, SongPropertiesView};
pub use state::{HelpUiState, SampleToolbarField, SettingsUiState};
pub use transport::{LoopChange, Transport};
pub use value_editor::{ValueCursorView, ValueInputView};
pub use view::HelpTab;
pub use workspace::{FocusContext, HoverContext, MacroUiState, RackUiState, SampleDeckUiState};
pub use zones::ZoneControl;

use cadence_core::arrangement_view::EventKey;
use capture_session::CaptureSession;
use confirmation::ConfirmAction;
use document::absolute_parent_with_io;
pub use document::{Document, DocumentPath, DurableDocument, HistoryStep, PersistenceStamp};
use live_session::LiveSession;
pub use state::OverlayStack;
use state::{ActiveOverlay, OverlayCard, WorkspaceMode};
use workspace::Navigation;
pub use workspace::{MaterialPosition, Selection, Workspace as WorkspaceController};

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
    pub bundle: Option<cadence_core::store::BundleReport>,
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
    /// Single-use request to publish a sealed recording. It needs no live device.
    pub recording_write: Option<RecordingWrite>,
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
            bundle,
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
            recording_write,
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
        if bundle.is_some() {
            self.bundle = bundle;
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
        if recording_write.is_some() {
            self.recording_write = recording_write;
        }
        if file_dialog.is_some() {
            self.file_dialog = file_dialog;
        }
    }
}

use state::{SettingsCoreRow, SettingsDirKind, SettingsRowTarget};

/// Initial song for a host session. Imports retain their own source directory
/// and require an explicit first save, like a new song.
pub enum SessionSource {
    Open(PathBuf),
    Import(PathBuf),
    Empty,
    Demo,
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
