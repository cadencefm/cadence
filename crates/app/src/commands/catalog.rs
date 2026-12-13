//! Studio operations and their searchable entries.
use super::available::Group;
use crate::drafts::WorkflowKind;
use crate::layout::DeckKind;
use crate::{
    ConductorSlotParam, EntityRef, Id, ParamRef, PinScope, RackRef, SongPropRow, TransportCommand,
};
use crate::{DevicesTab, FileHubTab, SampleCommand, SampleEditOp};
use cadence_core::config::ThemeId;
use cadence_core::mixer::EffectKindTag;
use cadence_core::rack::{module_sample_key, ModuleSampleKey};

/// The subject to replace on a placement or its lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replacement {
    Node,
    Rack,
}

/// Commands shared by the chord map, palette and marking menus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StudioCommand {
    ToggleJam,
    EnterJam,
    DismissOverlay,
    LeaveJam,
    ToggleHelp,
    OpenPalette,
    PlayOrStopPreview,
    SetPlayback(crate::PlaybackToggle),
    SongProperties {
        row: SongPropRow,
        edit: bool,
    },
    BrowsePresets(Option<Id>),
    BrowseFilterGrooves(Option<Id>),
    RenameEntity(EntityRef),
    DeleteEntity(EntityRef),
    KeepLiveValue {
        target: Option<ParamRef>,
        flatten: bool,
    },
    KeepAllLiveValues {
        flatten: bool,
    },
    ReleaseLiveValues,
    SetSectionConductor(Option<Id>, ConductorSlotParam),
    SetSongTimeSignature,
    SetSectionTimeSignature(Id),
    SetNoteSubStepOffset,
    PinValue(PinScope),
    SetPlacementContext(Id),
    AddEffect {
        rack: RackRef,
        kind: EffectKindTag,
    },
    OpenDefaultScale,
    CycleTopBarMeter,
    ToggleArrangeLaneMeters,
    JumpSection(Id),
    LoopSection(Id),
    PlaceSection {
        section: Id,
        start_step: u32,
    },
    UnplaceSection(Id),
    CaptureSection {
        section: Id,
        at_step: Option<u32>,
    },
    DetachSection {
        section: Id,
        at_step: u32,
    },
    OwnSectionBlock(Id),
    RevertSectionBlock(Id),
    SilenceLaneAtCursor,
    ToggleFoldSharedLanes,
    ExtractRhythm(Option<Id>),
    ExtractContour(Option<Id>),
    OpenSection(Id),
    OpenNode(Id),
    OpenPlacement(Id),
    OpenMacro {
        index: u8,
        binding: Option<usize>,
    },
    SetRackTab(crate::RackTab),
    SetGraphMode(crate::GraphMode),
    SetDevicesTab(DevicesTab),
    OpenRack(RackRef),
    OpenEffect(Id),
    OpenLane(Id),
    InspectLane(Id),
    ReplacePlacement(Id, Replacement),
    OpenSaveAs,
    SaveConfig,
    SaveActive,
    Cut,
    Copy,
    Paste,
    PasteInPlace,
    SelectAllContext,
    ReviewStage,
    Transport(TransportCommand),
    ToggleForm,
    QuickAddLane,
    MidiLearn,
    ToggleMidiRecord,
    ReloadPresets,
    ReloadSamples,
    BrowseSamples,
    Sample {
        target: ModuleSampleKey,
        command: SampleCommand,
    },
    Workflow(WorkflowKind),
    DiscardTake,
    ToggleLoop,
    CreateNode,
    DeriveNode,
    WrapTransform,
    AddControlTransform,
    AddVelocityTransform,
    ToggleTransformBypass,
    VaryNode,
    DetachNode,
    RenameNode,
    RenameLane,
    RenameEffect,
    ForkFilterGroove,
    SaveFilterGroove,
    GoDeck(DeckKind),
    GoDevices(DevicesTab),
    AudioPanic,
    RestartAudio,
    RescanAudio,
    ToggleOutputMonitor,
    LayoutPreset(u8),
    ToggleZoom,
    ZoomViewIn,
    ZoomViewOut,
    ZoomViewReset,
    NewProject,
    FileHub(crate::FileHubTarget),
    KeepFocusedOverride,
    KeepAllOverrides,
    ReleaseFocusedLane,
    ReleaseAllLanes,
    ForkNode,
    FreezeNode(Id),
    DeleteNode,
    OpenInspect,
    OpenSettings,
    SetTheme(ThemeId),
    OpenHelp {
        tab: Option<crate::HelpTab>,
        scroll: usize,
    },
    OpenAssets,
    Quit,
    Undo,
    Redo,
}

impl From<crate::view::GraphTarget> for StudioCommand {
    fn from(target: crate::view::GraphTarget) -> Self {
        use crate::view::GraphTarget;
        match target {
            GraphTarget::Node(id) => Self::OpenNode(id),
            GraphTarget::Lane(id) => Self::InspectLane(id),
            GraphTarget::Rack(rack) => Self::OpenRack(rack),
            GraphTarget::Effect(id) => Self::OpenEffect(id),
            GraphTarget::Macro(index) => Self::OpenMacro {
                index,
                binding: None,
            },
        }
    }
}

impl StudioCommand {
    pub const HELP: Self = Self::OpenHelp {
        tab: None,
        scroll: 0,
    };

    pub(crate) const fn file_tab(tab: FileHubTab) -> Self {
        Self::FileHub(crate::FileHubTarget::Tab(tab))
    }

    pub(crate) const SONG_PROPERTIES: Self = Self::SongProperties {
        row: SongPropRow::Title,
        edit: false,
    };
}

/// Search metadata paired with a typed operation.
#[derive(Clone, Copy, Debug)]
pub(super) struct CommandSpec<T = StudioCommand> {
    pub id: &'static str,
    pub category: Group,
    label: &'static str,
    pub detail: &'static str,
    pub keywords: &'static str,
    pub op: T,
}

const fn cmd<T>(
    id: &'static str,
    category: Group,
    label: &'static str,
    detail: &'static str,
    keywords: &'static str,
    op: T,
) -> CommandSpec<T> {
    CommandSpec {
        id,
        category,
        label,
        detail,
        keywords,
        op,
    }
}

const fn lens(
    id: &'static str,
    kind: DeckKind,
    detail: &'static str,
    keywords: &'static str,
) -> CommandSpec {
    cmd(
        id,
        Group::Lens,
        kind.lens_name(),
        detail,
        keywords,
        StudioCommand::GoDeck(kind),
    )
}

impl CommandSpec {
    pub(crate) fn title(&self) -> String {
        match self.op {
            StudioCommand::GoDeck(_) => format!("Open {}", self.label),
            StudioCommand::Sample {
                command: SampleCommand::Process(edit),
                ..
            } => edit.command_label(self.label),
            _ => self.label.into(),
        }
    }
}

/// Bind each source to the subject visible when the catalog was requested.
pub(super) fn commands(view: &super::CommandView<'_>) -> impl Iterator<Item = CommandSpec> {
    let workspace = view.editor.workspace();
    let sample = workspace
        .resolve_sample_deck_target(view.playback.document().project())
        .map(|(rack, zone, module)| module_sample_key(rack, zone, module));
    let samples = sample.into_iter().flat_map(|target| {
        SAMPLES.iter().map(move |spec| {
            cmd(
                spec.id,
                spec.category,
                spec.label,
                spec.detail,
                spec.keywords,
                StudioCommand::Sample {
                    target,
                    command: spec.op,
                },
            )
        })
    });
    let freeze = workspace.selection().node().map(|node| {
        cmd(
            "create.freeze_node",
            Group::Create,
            "Freeze Node to Literal…",
            "Bake a derived, Variation, Euclidean, or Seeded node into editable steps",
            "freeze bake flatten literal node pattern",
            StudioCommand::FreezeNode(node),
        )
    });
    LIBRARY
        .iter()
        .copied()
        .chain(samples)
        .chain(AUTHORING.iter().copied())
        .chain(freeze)
        .chain(STUDIO.iter().copied())
}

const LIBRARY: &[CommandSpec] = &[
    cmd(
        "sound.reload_presets",
        Group::Sound,
        "Reload External Presets",
        "Rescan Rack preset directories and keep the active filter groove bank",
        "reload rescan refresh external rack presets catalog",
        StudioCommand::ReloadPresets,
    ),
    cmd(
        "sound.reload_samples",
        Group::Sound,
        "Reload Project Samples",
        "Invalidate sample cache and reload all project audio files from disk",
        "reload rescan refresh project samples wav audio assets",
        StudioCommand::ReloadSamples,
    ),
    cmd(
        "sound.browse_samples",
        Group::Sound,
        "Browse Sample Library",
        "Audition and assign audio samples",
        "samples browser audio wav kit",
        StudioCommand::BrowseSamples,
    ),
];
const SAMPLES: &[CommandSpec<SampleCommand>] = &[
    cmd(
        "sample.auto_slice",
        Group::Sound,
        "Auto-Slice Sample Transients",
        "Detect percussive onsets and place slice markers in Sample deck",
        "slice auto transient onset detect chop drum break beat",
        SampleCommand::DetectHits,
    ),
    cmd(
        "sample.grid_slice",
        Group::Sound,
        "Grid-Slice Sample Regions",
        "Divide cropped sample into equal zero-crossing-snapped slices",
        "slice grid equal divisions chop loop sample",
        SampleCommand::Grid,
    ),
    cmd(
        "sample.slice_to_kit",
        Group::Sound,
        "Slice Sample to Rack Kit",
        "Convert slice markers into a chromatic multi-zone Rack Kit (+ optional Pattern)",
        "slice kit zones drum pads chop convert pattern",
        SampleCommand::BuildKit,
    ),
    cmd(
        "sample.write_riff_meta",
        Group::Sound,
        "Write Sample RIFF Cue/Loop Metadata",
        "Losslessly save slice cues and loop bounds into source WAV file",
        "sample riff cue labl smpl inst write save metadata wav",
        SampleCommand::WriteMetadata,
    ),
    cmd(
        "sample.trim",
        Group::Sound,
        "Trim Sample Crop to New WAV",
        "Write cropped sample region into a new portable WAV in samples/ (undoable)",
        "sample trim crop cut export wav offline edit",
        SampleCommand::Process(SampleEditOp::Trim),
    ),
    cmd(
        "sample.normalize",
        Group::Sound,
        "Normalize Sample Peak",
        "Stereo-linked peak normalization into a new portable WAV in samples/",
        "sample normalize norm gain loud peak wav offline edit",
        SampleCommand::Process(SampleEditOp::DEFAULT_NORMALIZE),
    ),
    cmd(
        "sample.reverse",
        Group::Sound,
        "Reverse Sample Audio & Slices",
        "Reverse audio frames, crop bounds, loop points, and slices into a new WAV",
        "sample reverse rev backwards flip wav offline edit",
        SampleCommand::Process(SampleEditOp::Reverse),
    ),
    cmd(
        "sample.fade_in",
        Group::Sound,
        "Fade In Sample",
        "Apply raised-cosine (Hann) fade-in to active crop into a new portable WAV",
        "sample fade in ramp attack smooth wav offline edit",
        SampleCommand::Process(SampleEditOp::FadeIn { duration_ms: None }),
    ),
    cmd(
        "sample.fade_out",
        Group::Sound,
        "Fade Out Sample",
        "Apply raised-cosine (Hann) fade-out to active crop into a new portable WAV",
        "sample fade out tail decay smooth wav offline edit",
        SampleCommand::Process(SampleEditOp::FadeOut { duration_ms: None }),
    ),
];
const AUTHORING: &[CommandSpec]=&[
    cmd(
        "workflow.rack",
        Group::Sound,
        "New Voice Rack",
        "Create unified Sound Rack (Synth, Sampler, Kit, or Modular)",
        "new create rack instrument synth sampler kit modular",
        StudioCommand::Workflow(WorkflowKind::Rack),
    ),
    // Transport & Recording
    cmd(
        "transport.stop",
        Group::Transport,
        "Stop & Return to Start",
        "Stop transport and reset playhead to bar 1",
        "stop reset home rewind",
        StudioCommand::Transport(TransportCommand::Stop),
    ),
    cmd(
        "transport.discard_take",
        Group::Transport,
        "Discard Active Take",
        "Clear current unsaved performance take",
        "discard take delete clear",
        StudioCommand::DiscardTake,
    ),
    cmd(
        "transport.toggle_loop",
        Group::Transport,
        "Toggle Loop Region",
        "Enable or disable song loop",
        "loop cycle repeat",
        StudioCommand::ToggleLoop,
    ),
    cmd(
        "transport.toggle_follow",
        Group::Transport,
        "Toggle Follow Playhead",
        "Auto-scroll workspace with playback",
        "follow playhead scroll",
        StudioCommand::Transport(TransportCommand::ToggleFollow),
    ),
    cmd(
        "transport.bounce",
        Group::Transport,
        "Bounce Selection to Audio Sample",
        "Render selection offline into a Sampler instrument",
        "bounce resample wav freeze audio",
        StudioCommand::Transport(TransportCommand::OpenBounceDialog),
    ),
    cmd(
        "transport.record_toggle",
        Group::Transport,
        "Record Audio Input (Toggle Arm / Stop)",
        "Arm quantized audio input capture or stop & save 24-bit WAV",
        "record rec audio mic input sample capture",
        StudioCommand::Transport(TransportCommand::ToggleAudioRecord),
    ),
    cmd(
        "transport.record_dialog",
        Group::Transport,
        "Record Audio Input Dialog",
        "Configure mode (quantized/count-in/free), bars, target, and name",
        "record rec audio dialog zone bars countin free",
        StudioCommand::Transport(TransportCommand::OpenRecordDialog),
    ),
    cmd(
        "transport.input_monitor",
        Group::Transport,
        "Cycle Audio Input Monitor (Off / Auto / On)",
        "Toggle live software input monitoring in the audio engine",
        "monitor input mic audio live listen",
        StudioCommand::Transport(TransportCommand::CycleInputMonitor),
    ),
    cmd(
        "transport.cue_bar",
        Group::Transport,
        "Cue Playback to Bar…",
        "Jump or cue transport playback directly to a 1-based bar number",
        "cue bar jump goto playhead transport",
        StudioCommand::Transport(TransportCommand::CueBar),
    ),
    // Authoring & Material Algebra
    cmd(
        "author.new_node",
        Group::Author,
        "New Node",
        "Create Notes, Rhythm, Values, or Euclidean material node",
        "new create node pattern notes rhythm values euclid",
        StudioCommand::CreateNode,
    ),
    cmd(
        "author.derive_node",
        Group::Author,
        "Derive Node",
        "Create derived node from existing material",
        "derive transform node pattern transpose mask arp swing velocity control",
        StudioCommand::DeriveNode,
    ),
    cmd(
        "author.wrap_transform",
        Group::Author,
        "Wrap / Add Transform",
        "Insert a non-destructive transform onto the active Arrange, Bank, Lane, or Pattern chain",
        "wrap add transform chain derive transpose shift swing mask arp chance rangefold velocity control arrange bank pattern",
        StudioCommand::WrapTransform,
    ),
    cmd(
        "author.add_control_transform",
        Group::Author,
        "Add Control Transform",
        "Attach a per-note normalized curve (TransformOp::Control) onto the active chain",
        "add control transform curve per-note parameter automation wrap chain",
        StudioCommand::AddControlTransform,
    ),
    cmd(
        "author.add_velocity_transform",
        Group::Author,
        "Add Velocity Transform",
        "Wrap the active chain with a Velocity dynamics stage (TransformOp::Velocity)",
        "add velocity transform dynamics scale wrap chain",
        StudioCommand::AddVelocityTransform,
    ),
    cmd(
        "author.toggle_transform_bypass",
        Group::Author,
        "Toggle Transform Bypass",
        "Bypass or re-enable the focused transform stage without removing it from the chain",
        "toggle transform bypass mute disable enable chain stage",
        StudioCommand::ToggleTransformBypass,
    ),
    cmd(
        "author.vary_node",
        Group::Author,
        "Vary Node",
        "Create a Variation following the base node (untouched steps keep following base)",
        "vary variation node derive sparse override follow base",
        StudioCommand::VaryNode,
    ),
    cmd(
        "author.detach_node",
        Group::Author,
        "Detach Node",
        "Materialize a Variation or derived node into an independent literal copy",
        "detach node materialize decouple literal independent",
        StudioCommand::DetachNode,
    ),
    cmd(
        "score.new_lane",
        Group::Author,
        "New Lane",
        "Add a lane and a playable synth in one edit",
        "new lane track instrument",
        StudioCommand::QuickAddLane,
    ),
    cmd(
        "workflow.place",
        Group::Author,
        "Place Material on Score",
        "Schedule a node onto a lane",
        "place node pattern arrangement clip",
        StudioCommand::Workflow(WorkflowKind::Place),
    ),
    cmd(
        "workflow.placed_lane",
        Group::Author,
        "New Placed Lane",
        "Create Node, Instrument, Lane, and Score placement in one workflow",
        "new placed lane quick create track clip arrangement",
        StudioCommand::Workflow(WorkflowKind::PlacedLane),
    ),
    cmd(
        "author.rename_node",
        Group::Author,
        "Rename Node",
        "Edit the selected node's name and metadata",
        "rename edit node pattern material",
        StudioCommand::RenameNode,
    ),
    cmd(
        "author.rename_lane",
        Group::Author,
        "Rename Lane",
        "Rename the selected arrangement lane",
        "rename lane track",
        StudioCommand::RenameLane,
    ),
    cmd(
        "workflow.section",
        Group::Author,
        "New Section",
        "Define a named musical section",
        "new section marker verse chorus drop",
        StudioCommand::Workflow(WorkflowKind::Section),
    ),
    cmd(
        "create.fork_node",
        Group::Create,
        "Fork Selected Node",
        "Duplicate the selected node into an independent copy keeping its upstream inputs",
        "fork node pattern clone duplicate material",
        StudioCommand::ForkNode,
    ),
];
const STUDIO: &[CommandSpec]=&[
    cmd(
        "create.delete_node",
        Group::Create,
        "Delete Selected Node…",
        "Remove the selected node with dependency confirmation",
        "delete remove node pattern material",
        StudioCommand::DeleteNode,
    ),
    // Mixer, Routing & Filter Grooves
    cmd(
        "mixer.rename_effect",
        Group::Mixer,
        "Rename Effect",
        "Rename the focused or active insert effect device",
        "rename effect fx insert",
        StudioCommand::RenameEffect,
    ),
    cmd(
        "workflow.bus_rack",
        Group::Mixer,
        "New Bus / Return Rack",
        "Add a Bus or Return Sound Rack",
        "new rack channel bus group return",
        StudioCommand::Workflow(WorkflowKind::BusRack),
    ),
    cmd(
        "fx.fork_groove",
        Group::Fx,
        "Fork Filter Groove to Pattern",
        "Extract active Filter groove into an editable project Pattern",
        "fork filter groove pattern extract edit values",
        StudioCommand::ForkFilterGroove,
    ),
    cmd(
        "fx.save_groove",
        Group::Fx,
        "Save Filter Groove to Bank",
        "Export the current groove to a project bank without changing the Filter",
        "save export filter groove bank json custom share",
        StudioCommand::SaveFilterGroove,
    ),
    cmd(
        "fx.load_groove_bank",
        Group::Fx,
        "Load Filter Groove Bank",
        "Choose a filter groove bank from a JSON file",
        "load import open filter groove bank json file picker custom",
        StudioCommand::FileHub(crate::FileHubTarget::LoadGrooveBank),
    ),
    cmd(
        "workflow.send",
        Group::Mixer,
        "Add Channel Send",
        "Route an audio/group channel to a Return bus",
        "send return aux reverb delay bus",
        StudioCommand::Workflow(WorkflowKind::Send),
    ),
    cmd(
        "workflow.duck",
        Group::Mixer,
        "Add Sidechain Duck",
        "Configure lane-triggered sidechain ducking",
        "duck sidechain pump kick lane",
        StudioCommand::Workflow(WorkflowKind::Duck),
    ),
    cmd(
        "workflow.modulation",
        Group::Mixer,
        "Add Global Modulation",
        "Automate any Rack, FX, mixer, macro, or score parameter",
        "mod modulation automation curve node lane section song",
        StudioCommand::Workflow(WorkflowKind::Modulation),
    ),
    cmd(
        "mixer.clear_meters",
        Group::Mixer,
        "Clear Clipped Meters",
        "Clear peak and clip holds across all channels and Master",
        "clear clips meters peak hold hot reset mixer output",
        StudioCommand::Transport(TransportCommand::ClearMeters),
    ),
    // Score and lens navigation
    cmd("score.form", Group::View, "Toggle § Form Rail", "Show or hide section order above the Score",
        "form section overview arrange timeline", StudioCommand::ToggleForm),
    lens("deck.rack", DeckKind::Rack, "Inspect the selected voice or mix destination", "instrument channel rack patchbay effects"),
    lens("deck.orbit", DeckKind::Orbit, "Compare phases in the selected section", "orbit phase section cycles"),
    lens("deck.arrange", DeckKind::Arrange, "Arrange placements and inspect events", "arrange timeline song"),
    lens("deck.bank", DeckKind::Bank, "Launch parts and browse material", "bank clips launchpad material"),
    lens("deck.pattern", DeckKind::Pattern, "Edit the phrase and its contributing stages", "pattern piano roll notes values"),
    lens("deck.sample", DeckKind::Sample, "Inspect the waveform, crop and slices", "sample waveform slice chop cue riff loop crop"),
    lens("deck.mixer", DeckKind::Mixer, "Balance levels and trace routing", "mixer console faders strips"),
    lens("deck.take", DeckKind::Take, "Review a recorded performance", "take performance recording"),
    lens("deck.graph", DeckKind::Graph, "Trace signal and composition paths", "graph routing cables modular signal composition"),
    lens("deck.macros", DeckKind::Macros, "Perform with macros and edit bindings", "macros dials m1 m8"),
    cmd(
        "deck.devices_audio",
        Group::Lens,
        "Devices · Audio",
        "Configure audio output, input, sample rate, buffer size & engine health",
        "deck devices audio interface output input cue sample rate buffer latency health cpu xruns",
        StudioCommand::GoDevices(DevicesTab::Audio),
    ),
    cmd(
        "deck.devices_midi",
        Group::Lens,
        "Devices · MIDI",
        "Choose ports and configure a controller",
        "deck devices midi controller learn cc ports profile",
        StudioCommand::GoDevices(DevicesTab::Midi),
    ),
    cmd(
        "midi.learn",
        Group::Midi,
        "MIDI Learn",
        "Assign the next hardware control to the focused parameter, macro or mapping",
        "midi controller learn mapping knob button cc",
        StudioCommand::MidiLearn,
    ),
    cmd(
        "midi.record",
        Group::Midi,
        "Toggle MIDI Note + CC Recording",
        "Write notes while stopped or capture notes and controller changes during playback",
        "midi record step entry overdub controller cc automation",
        StudioCommand::ToggleMidiRecord,
    ),
    cmd(
        "audio.panic",
        Group::Audio,
        "Audio Panic (Silence All)",
        "Immediately silence ringing voices & FX tails and clear overload latch",
        "audio panic silence all notes off reset overload stop tails",
        StudioCommand::AudioPanic,
    ),
    cmd(
        "audio.restart",
        Group::Audio,
        "Restart Audio Engine",
        "Reopen the active hardware audio stream with current device settings",
        "audio restart engine stream recover device interface",
        StudioCommand::RestartAudio,
    ),
    cmd(
        "audio.rescan",
        Group::Audio,
        "Rescan Audio & MIDI Devices",
        "Re-enumerate hot-plugged OS audio interfaces and MIDI ports",
        "audio midi rescan devices ports refresh hotplug",
        StudioCommand::RescanAudio,
    ),
    cmd(
        "deck.output_monitor",
        Group::Lens,
        "Toggle Output Monitor Scope",
        "Show or hide final output waveform & peak meters",
        "output monitor scope meter",
        StudioCommand::ToggleOutputMonitor,
    ),
    cmd(
        "layout.preset_1",
        Group::Layout,
        "Layout: Compose",
        "Score + Material Rack",
        "layout workspace preset Layout: Compose",
        StudioCommand::LayoutPreset(1),
    ),
    cmd(
        "layout.preset_2",
        Group::Layout,
        "Layout: Sound Design",
        "Material Rack + Sound Rack",
        "layout workspace preset Layout: Sound Design",
        StudioCommand::LayoutPreset(2),
    ),
    cmd(
        "layout.preset_3",
        Group::Layout,
        "Layout: Mix",
        "Score + Mixer Console",
        "layout workspace preset Layout: Mix",
        StudioCommand::LayoutPreset(3),
    ),
    cmd(
        "layout.preset_4",
        Group::Layout,
        "Layout: Song Map",
        "Song Graph + Score + Material Rack",
        "layout workspace preset Layout: Song Map",
        StudioCommand::LayoutPreset(4),
    ),
    cmd(
        "layout.zoom_deck",
        Group::Layout,
        "Toggle Zoom Focused Deck",
        "Expand or restore active deck full-screen",
        "zoom fullscreen maximize deck",
        StudioCommand::ToggleZoom,
    ),
    cmd(
        "layout.zoom_in",
        Group::Layout,
        "Zoom Timeline In",
        "Zoom in horizontal bars/steps in Score or Material Rack",
        "zoom in timeline bars steps arrange pattern overview roll",
        StudioCommand::ZoomViewIn,
    ),
    cmd(
        "layout.zoom_out",
        Group::Layout,
        "Zoom Timeline Out",
        "Zoom out horizontal bars/steps in Score or Material Rack",
        "zoom out timeline bars steps arrange pattern overview roll",
        StudioCommand::ZoomViewOut,
    ),
    cmd(
        "layout.zoom_reset",
        Group::Layout,
        "Reset Timeline Zoom (100%)",
        "Reset Score or Material Rack horizontal zoom back to 100%",
        "zoom reset default 100 timeline arrange pattern",
        StudioCommand::ZoomViewReset,
    ),
    // Files, Live Overrides, Themes & App
    cmd(
        "file.new_project",
        Group::File,
        "New Blank Project",
        "Create an empty Cadence project using Settings defaults",
        "new blank empty project start fresh",
        StudioCommand::NewProject,
    ),
    cmd(
        "file.hub_quick",
        Group::File,
        "Open File Hub (Quick Open / Recent)",
        "Start a blank project or open recent projects, examples, and takes",
        "file hub open project load recent examples quick takes",
        StudioCommand::file_tab(FileHubTab::Quick),
    ),
    cmd(
        "file.hub_browse",
        Group::File,
        "Browse Files & Folders",
        "Navigate directories, portable bundles, projects, and external songs on disk",
        "browse files folders directory filesystem open bundle",
        StudioCommand::file_tab(FileHubTab::Browse),
    ),
    cmd(
        "file.hub_import",
        Group::File,
        "Import… (Song / Preset / MIDI / Take)",
        "Open File Hub Import tab for external songs, Instrument Presets, Groove Banks, MIDI Profiles, or Takes",
        "import song rbs preset midi profile take file hub",
        StudioCommand::file_tab(FileHubTab::Import),
    ),
    cmd(
        "file.hub_save",
        Group::File,
        "Save Project / Save As / Bundle",
        "Save project, portable bundle, preset, or MIDI profile",
        "save as bundle write project",
        StudioCommand::file_tab(FileHubTab::Save),
    ),
    cmd(
        "file.save_midi_profile",
        Group::File,
        "Save Active MIDI Profile",
        "Export active controller profile and user MIDI Learn mappings to .midi.json",
        "save export midi profile custom controller json",
        StudioCommand::FileHub(crate::FileHubTarget::SaveMidiProfile),
    ),
    cmd(
        "file.load_midi_profile",
        Group::File,
        "Load Custom MIDI Profile",
        "Import a custom .midi.json controller profile via File Hub",
        "load import midi profile custom controller json",
        StudioCommand::FileHub(crate::FileHubTarget::LoadMidiProfile),
    ),
    cmd(
        "file.hub_export",
        Group::File,
        "Export WAV / Stems",
        "Render a 16-bit PCM master WAV with optional Voice Rack stems",
        "export wav stems render audio mixdown",
        StudioCommand::file_tab(FileHubTab::Export),
    ),
    cmd(
        "live.keep_focused",
        Group::Live,
        "Keep Focused Live Override",
        "Commit the focused lane's live override (or Take selection) into the arrangement",
        "keep commit override focused lane live",
        StudioCommand::KeepFocusedOverride,
    ),
    cmd(
        "live.keep_all",
        Group::Live,
        "Keep All Live Overrides",
        "Atomically commit all active live lane overrides into the arrangement",
        "keep all commit overrides live arrangement",
        StudioCommand::KeepAllOverrides,
    ),
    cmd(
        "live.release_focused",
        Group::Live,
        "Release Focused Lane Override",
        "Release the focused lane back to the authored arrangement",
        "release focused lane override live",
        StudioCommand::ReleaseFocusedLane,
    ),
    cmd(
        "live.release_all",
        Group::Live,
        "Release All Lane Overrides",
        "Release every live lane override back to the authored arrangement",
        "release all lanes overrides live",
        StudioCommand::ReleaseAllLanes,
    ),
    cmd(
        "live.cancel_pending",
        Group::Live,
        "Cancel All Pending Live Changes",
        "Cancel every queued lane launch, release, flag, or section jump",
        "cancel pending live queue clear all",
        StudioCommand::Transport(TransportCommand::CancelAllPending),
    ),
    cmd(
        "app.inspect",
        Group::App,
        "Inspect Node Dependencies",
        "View full node dependency graph, consumers, and provenance",
        "inspect dependencies consumers material graph node pattern",
        StudioCommand::OpenInspect,
    ),
    cmd(
        "app.settings",
        Group::App,
        "Settings & Live Timing",
        "Configure theme, scale, library locations and recording preferences",
        "settings preferences config directories",
        StudioCommand::OpenSettings,
    ),
    cmd(
        "theme.cadence_dark",
        Group::Theme,
        "Theme: Cadence Dark",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Cadence Dark",
        StudioCommand::SetTheme(ThemeId::CadenceDark),
    ),
    cmd(
        "theme.midnight_neon",
        Group::Theme,
        "Theme: Midnight Neon",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Midnight Neon",
        StudioCommand::SetTheme(ThemeId::MidnightNeon),
    ),
    cmd(
        "theme.studio_light",
        Group::Theme,
        "Theme: Studio Light",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Studio Light",
        StudioCommand::SetTheme(ThemeId::StudioLight),
    ),
    cmd(
        "app.help",
        Group::App,
        "Keyboard Help & Cheatsheet",
        "Searchable reference of all decks, keys, mouse gestures, and commands",
        "help cheatsheet keys bindings mouse wheel pinch manual",
        StudioCommand::HELP,
    ),
    cmd(
        "app.assets",
        Group::App,
        "Inspect Sample Assets & Readiness",
        "Audit sample paths and missing audio files",
        "assets samples readiness check missing",
        StudioCommand::OpenAssets,
    ),
    cmd(
        "app.quit",
        Group::App,
        "Quit Cadence",
        "Exit Cadence (prompts if unsaved changes exist)",
        "quit exit close leave bye q",
        StudioCommand::Quit,
    ),
    cmd(
        "edit.undo",
        Group::Edit,
        "Undo Last Change",
        "Step backward in undo history",
        "undo revert",
        StudioCommand::Undo,
    ),
    cmd(
        "edit.redo",
        Group::Edit,
        "Redo Change",
        "Step forward in redo history",
        "redo",
        StudioCommand::Redo,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{
        resolve_normal_binding, BindingScope, ChordContext, NormalScope, NormalVerb,
        OverlaySubMode, CHORD_BINDINGS, CONFIRM_BINDINGS, FILE_HUB_EXPORT_BINDINGS,
        FILE_HUB_SAVE_BINDINGS, HELP_BINDINGS, INSPECT_BINDINGS, NORMAL_BINDINGS,
        PROPERTY_BINDINGS, SETTINGS_BINDINGS,
    };
    use crate::input::parse_key_stroke;
    use crate::radial::RadialLeader;
    use crate::{App, KeyCode, KeyEvent, KeyModifiers};
    use cadence_core::material::Project;
    use std::collections::HashSet;

    #[test]
    fn normal_bindings_have_zero_same_specificity_collisions_and_stay_modeless() {
        for &scope in NormalScope::ALL {
            let mut seen_normal: Vec<(KeyCode, u8, NormalVerb)> = Vec::new();
            for b in NORMAL_BINDINGS {
                if !b.scope.scope.matches(scope) {
                    continue;
                }
                let spec = b.scope.specificity();
                if let Some(&(_, _, prev_verb)) = seen_normal
                    .iter()
                    .find(|&&(k, s, _)| k == b.key && s == spec)
                {
                    panic!(
                        "Duplicate Normal binding in scope {scope:?} at specificity {spec} for {:?}: {prev_verb:?} vs {:?}",
                        b.key, b.verb
                    );
                }
                seen_normal.push((b.key, spec, b.verb));
            }

            // Studio workspace navigation is direct pointer + leader driven, leaving
            // cursor-motion keys unbound across all Normal scopes.
            for unbound in [
                KeyCode::Char('h'),
                KeyCode::Char('j'),
                KeyCode::Char('k'),
                KeyCode::Char('l'),
                KeyCode::Char(';'),
                KeyCode::Left,
                KeyCode::Right,
                KeyCode::Up,
                KeyCode::Down,
            ] {
                assert!(
                    resolve_normal_binding(scope, KeyEvent::new(unbound, KeyModifiers::NONE))
                        .is_none(),
                    "Cursor-motion key {unbound:?} must stay unbound in workspace scope {scope:?}"
                );
            }
        }
    }

    #[test]
    fn chord_overlay_and_radial_trees_have_zero_collisions_and_unique_command_ids() {
        for &ctx in ChordContext::ALL {
            for shifted in [false, true] {
                let mut seen: Vec<(KeyCode, u8)> = Vec::new();
                for b in CHORD_BINDINGS {
                    if !b.scope.matches((ctx, shifted)) {
                        continue;
                    }
                    let spec = b.scope.specificity();
                    assert!(
                        !seen.contains(&(b.key, spec)),
                        "Duplicate Chord binding in ({ctx:?}, shifted={shifted}) for {:?}",
                        b.key
                    );
                    seen.push((b.key, spec));
                }
            }
        }

        for &sub in OverlaySubMode::ALL {
            for (label, keys) in [
                (
                    "SETTINGS",
                    SETTINGS_BINDINGS
                        .iter()
                        .filter(|b| b.scope.matches(sub))
                        .map(|b| (b.key, b.scope.specificity()))
                        .chain(
                            PROPERTY_BINDINGS
                                .iter()
                                .filter(|b| b.scope.matches(sub))
                                .map(|b| (b.key, b.scope.specificity())),
                        )
                        .collect::<Vec<_>>(),
                ),
                (
                    "SONG_PROPS",
                    PROPERTY_BINDINGS
                        .iter()
                        .filter(|b| b.scope.matches(sub))
                        .map(|b| (b.key, b.scope.specificity()))
                        .collect::<Vec<_>>(),
                ),
                (
                    "FILE_HUB_EXPORT",
                    FILE_HUB_EXPORT_BINDINGS
                        .iter()
                        .filter(|b| b.scope.matches(sub))
                        .map(|b| (b.key, b.scope.specificity()))
                        .collect::<Vec<_>>(),
                ),
            ] {
                let mut set = HashSet::new();
                for pair in keys {
                    assert!(
                        set.insert(pair),
                        "Duplicate {label} binding in {sub:?}: {pair:?}"
                    );
                }
            }
        }

        for (label, keys) in [
            (
                "HELP",
                HELP_BINDINGS.iter().map(|b| b.key).collect::<Vec<_>>(),
            ),
            (
                "CONFIRM",
                CONFIRM_BINDINGS.iter().map(|b| b.key).collect::<Vec<_>>(),
            ),
            (
                "INSPECT",
                INSPECT_BINDINGS.iter().map(|b| b.key).collect::<Vec<_>>(),
            ),
            (
                "FILE_HUB_SAVE",
                FILE_HUB_SAVE_BINDINGS
                    .iter()
                    .map(|b| b.key)
                    .collect::<Vec<_>>(),
            ),
        ] {
            let mut set = HashSet::new();
            for k in keys {
                assert!(set.insert(k), "Duplicate {label} key {k:?}");
            }
        }

        let app = App::new_in_memory(Project::demo(), "leader-spot.json".into()).unwrap();
        for leader in [
            RadialLeader::Go,
            RadialLeader::Transport,
            RadialLeader::Window,
            RadialLeader::Lens,
            RadialLeader::Stage,
            RadialLeader::Interpolation,
        ] {
            let ring = app.commands().menu().build_leader_radial_ring(leader);
            let mut root_tags = HashSet::new();
            for p in &ring.petals {
                if let Some(t) = p.tag {
                    assert!(
                        root_tags.insert(t),
                        "Duplicate tag {t:?} in {leader:?} root radial ring"
                    );
                }
            }
        }

        let mut ids = HashSet::new();
        for spec in commands(&app.commands()) {
            assert!(
                ids.insert(spec.id),
                "Duplicate CommandSpec id {:?}",
                spec.id
            );
            assert!(!spec.label.is_empty());
        }
    }

    #[test]
    fn studio_actions_resolve_across_lenses() {
        for &scope in NormalScope::ALL {
            for (stroke, expected) in [
                ("`", NormalVerb::Studio(StudioCommand::OpenPalette)),
                ("q", NormalVerb::OpenTargetPie),
                ("g", NormalVerb::OpenLeader(crate::RadialLeader::Go)),
                ("t", NormalVerb::OpenLeader(crate::RadialLeader::Transport)),
                ("z", NormalVerb::OpenLeader(crate::RadialLeader::Window)),
                ("v", NormalVerb::OpenLeader(crate::RadialLeader::Lens)),
                (
                    "e",
                    NormalVerb::Target(crate::commands::TargetVerb::ExactValueEntry),
                ),
                (
                    "0",
                    NormalVerb::Target(crate::commands::TargetVerb::ResetDefault),
                ),
                (
                    "d",
                    NormalVerb::Target(crate::commands::TargetVerb::DuplicateOrDerive),
                ),
                (
                    "Shift+d",
                    NormalVerb::Target(crate::commands::TargetVerb::DeriveTransform),
                ),
                (
                    "x",
                    NormalVerb::Target(crate::commands::TargetVerb::DeleteOrClear),
                ),
                (
                    "X",
                    NormalVerb::Target(crate::commands::TargetVerb::DeleteContainer),
                ),
                (
                    "Space",
                    NormalVerb::Studio(StudioCommand::PlayOrStopPreview),
                ),
                (
                    "Shift+Space",
                    NormalVerb::Target(crate::commands::TargetVerb::PlayFromTarget),
                ),
            ] {
                let key = parse_key_stroke(stroke).unwrap();
                assert_eq!(
                    resolve_normal_binding(scope, key).map(|b| b.verb),
                    Some(expected)
                );
            }
        }
    }

    #[test]
    fn every_radial_leader_and_target_ring_enforces_max_8_petals_and_left_hand_safe_tags() {
        use crate::layout::DeckKind;
        use crate::radial::{
            is_safe_radial_tag, RadialLeader, RadialPetalKind, RadialRing, RadialTarget,
            MAX_RADIAL_PETALS,
        };
        use crate::{DevicesTab, GraphMode};
        use cadence_core::mixer::{OutParam, RackRef, RackRole};
        use cadence_core::params::ParamRef;
        use cadence_core::rack::RackTemplate;

        fn assert_ring_invariants(title: &str, petals: &[crate::radial::RadialPetal], path: &str) {
            assert!(
                petals.len() <= MAX_RADIAL_PETALS,
                "Radial ring '{path}' ({title}) has {} petals > MAX_RADIAL_PETALS ({})",
                petals.len(),
                MAX_RADIAL_PETALS
            );
            let mut seen_tags = HashSet::new();
            for petal in petals {
                if let Some(tag) = petal.tag {
                    assert!(
                        is_safe_radial_tag(tag),
                        "Radial petal '{}' in '{path}' has non-left-hand tag {tag:?}",
                        petal.label
                    );
                    assert!(
                        seen_tags.insert(tag),
                        "Radial ring '{path}' ({title}) has duplicate petal tag {tag:?}",
                    );
                }
                if let RadialPetalKind::SubRing {
                    title: sub_title,
                    petals: sub_petals,
                } = &petal.kind
                {
                    assert_ring_invariants(
                        sub_title,
                        sub_petals,
                        &format!("{path} → {}", petal.label),
                    );
                }
            }
        }

        let assert_ring = |ring: &RadialRing, path: &str| {
            assert_ring_invariants(&ring.title, &ring.petals, path);
        };

        let mut app = App::new_in_memory(Project::demo(), "radial-invariants.json".into()).unwrap();
        app.author(crate::RackOp::CreateRack {
            name: "KitForRadial".into(),
            role: RackRole::Voice,
            sound: Some(crate::workflow::SoundChoice::Template(RackTemplate::Kit)),
        })
        .unwrap();
        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Master,
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Master,
            kind: cadence_core::mixer::EffectKindTag::Reverb,
        })
        .unwrap();

        for leader in [
            RadialLeader::Go,
            RadialLeader::Transport,
            RadialLeader::Window,
            RadialLeader::Lens,
            RadialLeader::Stage,
            RadialLeader::Interpolation,
        ] {
            let ring = app
                .commands()
                .menu()
                .build_radial_ring(RadialTarget::Leader(leader));
            assert_ring(&ring, &format!("Leader::{leader:?}"));
        }

        // Verify Lens Pie across every deck mode.
        for deck in [
            DeckKind::Arrange,
            DeckKind::Pattern,
            DeckKind::Rack,
            DeckKind::Bank,
            DeckKind::Sample,
            DeckKind::Graph,
            DeckKind::Midi,
            DeckKind::Mixer,
        ] {
            let _ = app.studio(StudioCommand::GoDeck(deck));
            let ring = app
                .commands()
                .menu()
                .build_radial_ring(RadialTarget::Leader(RadialLeader::Lens));
            assert_ring(&ring, &format!("Lens::{deck:?}"));
        }
        app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        assert_ring(
            &app.commands()
                .menu()
                .build_radial_ring(RadialTarget::Leader(RadialLeader::Lens)),
            "Lens::GraphComposition",
        );
        app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
            .unwrap();
        assert_ring(
            &app.commands()
                .menu()
                .build_radial_ring(RadialTarget::Leader(RadialLeader::Lens)),
            "Lens::DevicesMidi",
        );

        let lane_id = app.document().project().lanes[0].id;
        let placement_id = app.document().project().lanes[0].placements[0].id;
        let instance_id = app.document().project().instances[0].id;
        let synth_id = app.document().project().racks[0].id;
        let kit_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "KitForRadial")
            .unwrap()
            .id;
        let cable_id = app.document().project().racks[0]
            .voice_patch()
            .unwrap()
            .first_zone()
            .cables()[0]
            .id;
        let filter_fx = app.document().project().master.chain[0].id;
        let reverb_fx = app.document().project().master.chain[1].id;
        let rack0 = RackRef::Rack(synth_id);

        let mut targets = vec![
            RadialTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step: 0,
            },
            RadialTarget::ArrangeLane { lane_id },
            RadialTarget::ArrangeSection { instance_id },
            RadialTarget::RackModule {
                rack_id: synth_id,
                zone_id: 1,
                module_id: 1,
            },
            RadialTarget::RackCable {
                rack_id: synth_id,
                zone_id: 1,
                cable_id,
            },
            RadialTarget::RackZone {
                rack_id: kit_id,
                zone_id: 1,
            },
            RadialTarget::Effect {
                rack: RackRef::Master,
                device_id: filter_fx,
            },
            RadialTarget::Effect {
                rack: RackRef::Master,
                device_id: reverb_fx,
            },
            RadialTarget::MixerRack { rack: rack0 },
            RadialTarget::MixerRack {
                rack: RackRef::Master,
            },
            RadialTarget::Sample {
                rack_id: kit_id,
                zone_id: 1,
                module_id: 1,
                slice_index: None,
            },
            RadialTarget::Sample {
                rack_id: kit_id,
                zone_id: 1,
                module_id: 1,
                slice_index: Some(0),
            },
            RadialTarget::Bank {
                lane_idx: 0,
                slot_idx: Some(0),
            },
            RadialTarget::Bank {
                lane_idx: 0,
                slot_idx: None,
            },
            RadialTarget::GraphNode {
                is_composition: false,
                col: 0,
                row: 0,
            },
            RadialTarget::GraphNode {
                is_composition: true,
                col: 0,
                row: 0,
            },
            RadialTarget::MacroSlot { index: 0 },
            RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    rack: rack0,
                    param: OutParam::Gain,
                },
            },
        ];
        for node in &app.document().project().nodes {
            targets.push(RadialTarget::PatternStep {
                node_id: node.id,
                step: 0,
            });
            targets.push(RadialTarget::PatternStep {
                node_id: node.id,
                step: 1,
            });
        }
        for deck in [
            DeckKind::Arrange,
            DeckKind::Pattern,
            DeckKind::Rack,
            DeckKind::Effect,
            DeckKind::Mixer,
            DeckKind::Sample,
            DeckKind::Bank,
            DeckKind::Macros,
            DeckKind::Graph,
            DeckKind::Take,
            DeckKind::Midi,
            DeckKind::Output,
        ] {
            targets.push(RadialTarget::DeckGeneric { deck });
        }

        for target in targets {
            let ring = app.commands().menu().build_radial_ring(target);
            assert_ring(&ring, &format!("{target:?}"));
        }
    }

    #[test]
    fn command_catalog_leader_radial_paths_match_authoritative_pie_trees() {
        use crate::radial::{RadialLeader, RadialPetalKind};
        use crate::App;
        use cadence_core::material::Project;
        use std::path::PathBuf;

        let app =
            App::new_in_memory(Project::demo(), PathBuf::from("catalog_pie_paths.json")).unwrap();
        let shortcuts = app.commands().palette_shortcuts();
        for spec in commands(&app.commands()) {
            let shortcut = shortcuts.label(spec.op);
            for clause in shortcut.split(" · ") {
                for alt in clause.split(" / ") {
                    let parts: Vec<&str> = alt.split(" → ").map(str::trim).collect();
                    if parts.len() < 2 {
                        continue;
                    }
                    let leader = match parts[0] {
                        "G" => RadialLeader::Go,
                        "T" => RadialLeader::Transport,
                        "Z" => RadialLeader::Window,
                        _ => continue,
                    };
                    let root = app.commands().menu().build_leader_radial_ring(leader);
                    let mut cur_title = root.title;
                    let mut cur_petals = root.petals;
                    for (depth, step_str) in parts[1..].iter().enumerate() {
                        assert_eq!(
                            step_str.chars().count(),
                            1,
                            "command `{}` radial step `{step_str}` in `{}` must be a 1-char SafeTag",
                            spec.id,
                            shortcut
                        );
                        let tag = step_str.chars().next().unwrap().to_ascii_lowercase();
                        let petal = cur_petals
                            .iter()
                            .find(|p| p.tag == Some(tag))
                            .unwrap_or_else(|| {
                                panic!(
                                    "command `{}` shortcut `{}` missing tag `{tag}` in ring `{}`",
                                    spec.id, shortcut, cur_title
                                )
                            })
                            .clone();
                        let is_last = depth + 2 == parts.len();
                        match petal.kind {
                            RadialPetalKind::SubRing {
                                title: sub_title,
                                petals: sub_petals,
                            } => {
                                assert!(
                                    !is_last,
                                    "command `{}` shortcut `{}` stopped on SubRing `{}` instead of an Action",
                                    spec.id, shortcut, sub_title
                                );
                                cur_title = sub_title;
                                cur_petals = sub_petals;
                            }
                            RadialPetalKind::Action { .. } => {
                                assert!(
                                    is_last,
                                    "command `{}` shortcut `{}` traversed past Action petal `{}`",
                                    spec.id, shortcut, petal.label
                                );
                            }
                            other => panic!(
                                "command `{}` shortcut `{}` hit non-action petal `{other:?}`",
                                spec.id, shortcut
                            ),
                        }
                    }
                }
            }
        }
    }
}
