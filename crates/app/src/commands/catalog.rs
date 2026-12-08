//! Authoritative `COMMANDS` & `HELP_ENTRIES` catalog shared across the Action Palette (`` ` `` / `:`),
//! `?` Help cheatsheet, and automated binding-drift verification.

use crate::drafts::WorkflowKind;
use crate::layout::DeckKind;
use crate::view::{HelpEntry, HelpTab};
use crate::{DevicesTab, FileHubTab, SampleEditOp};
use cadence_core::config::ThemeId;

/// Copyable static Action Palette operation declared directly on [`CommandSpec`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StaticPaletteOp {
    ReloadPresets,
    ReloadSamples,
    BrowseSamples,
    SampleAutoSlice,
    SampleGridSlice,
    SampleSliceToKit,
    SampleWriteRiffMeta,
    SampleProcess(SampleEditOp),
    Workflow(WorkflowKind),
    Stop,
    DiscardTake,
    ToggleLoop,
    ToggleFollow,
    BounceSelection,
    ToggleAudioRecord,
    OpenRecordDialog,
    CycleInputMonitor,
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
    LoadFilterGrooveBank,
    ClearMeters,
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
    OpenFileHub(FileHubTab),
    SaveMidiProfileHub,
    LoadMidiProfileHub,
    CueBar,
    KeepFocusedOverride,
    KeepAllOverrides,
    ReleaseFocusedLane,
    ReleaseAllLanes,
    CancelAllPending,
    ForkNode,
    FreezeNode,
    DeleteNode,
    OpenInspect,
    OpenSettings,
    SetTheme(ThemeId),
    OpenHelp,
    OpenAssets,
    OpenTutorial,
    Quit,
    Undo,
    Redo,
}

/// One declarative command specification in the authoritative [`COMMANDS`] catalog.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CommandSpec {
    pub id: &'static str,
    pub category: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
    pub keywords: &'static str,
    pub shortcut: &'static str,
    pub priority: i32,
    pub op: StaticPaletteOp,
}

const fn cmd(
    id: &'static str,
    category: &'static str,
    label: &'static str,
    detail: &'static str,
    keywords: &'static str,
    shortcut: &'static str,
    op: StaticPaletteOp,
) -> CommandSpec {
    CommandSpec {
        id,
        category,
        label,
        detail,
        keywords,
        shortcut,
        priority: 0,
        op,
    }
}

/// Authoritative catalog of static Cadence commands consumed by the Action Palette (`` ` `` / `:`).
pub(crate) const COMMANDS: &[CommandSpec] = &[
    // Sound & Sample Processing
    cmd(
        "sound.reload_presets",
        "SOUND",
        "Reload External Presets",
        "Rescan configured preset directories and filter groove banks",
        "reload rescan refresh external presets catalog grooves",
        "Presets: R / Import: R",
        StaticPaletteOp::ReloadPresets,
    ),
    cmd(
        "sound.reload_samples",
        "SOUND",
        "Reload Project Samples",
        "Invalidate sample cache and reload all project audio files from disk",
        "reload rescan refresh project samples wav audio assets",
        "Assets: r",
        StaticPaletteOp::ReloadSamples,
    ),
    cmd(
        "sound.browse_samples",
        "SOUND",
        "Browse Sample Library",
        "Audition and assign audio samples",
        "samples browser audio wav kit",
        "Cmd/Ctrl+B · G → F → S",
        StaticPaletteOp::BrowseSamples,
    ),
    cmd(
        "sample.auto_slice",
        "SOUND",
        "Auto-Slice Sample Transients",
        "Detect percussive onsets and place slice markers in Sample deck",
        "slice auto transient onset detect chop drum break beat",
        "Sample: Q → T",
        StaticPaletteOp::SampleAutoSlice,
    ),
    cmd(
        "sample.grid_slice",
        "SOUND",
        "Grid-Slice Sample Regions",
        "Divide cropped sample into equal zero-crossing-snapped slices",
        "slice grid equal divisions chop loop sample",
        "Sample: Q → G",
        StaticPaletteOp::SampleGridSlice,
    ),
    cmd(
        "sample.slice_to_kit",
        "SOUND",
        "Slice Sample to Rack Kit",
        "Convert slice markers into a chromatic multi-zone Rack Kit (+ optional Pattern)",
        "slice kit zones drum pads chop convert pattern",
        "Sample: Q → F → E",
        StaticPaletteOp::SampleSliceToKit,
    ),
    cmd(
        "sample.write_riff_meta",
        "SOUND",
        "Write Sample RIFF Cue/Loop Metadata",
        "Losslessly save slice cues and loop bounds into source WAV file",
        "sample riff cue labl smpl inst write save metadata wav",
        "Sample: Q → F → W",
        StaticPaletteOp::SampleWriteRiffMeta,
    ),
    cmd(
        "sample.trim",
        "SOUND",
        "Trim Sample Crop to New WAV",
        "Write cropped sample region into a new portable WAV in samples/ (undoable)",
        "sample trim crop cut export wav offline edit",
        "Sample: Q → E → 2",
        StaticPaletteOp::SampleProcess(SampleEditOp::Trim),
    ),
    cmd(
        "sample.normalize",
        "SOUND",
        "Normalize Sample Peak (-0.5 dBFS)",
        "Stereo-linked peak normalization into a new portable WAV in samples/",
        "sample normalize norm gain loud peak wav offline edit",
        "Sample: Q → E → 1",
        StaticPaletteOp::SampleProcess(SampleEditOp::Normalize {
            target_dbfs: cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS,
        }),
    ),
    cmd(
        "sample.reverse",
        "SOUND",
        "Reverse Sample Audio & Slices",
        "Reverse audio frames, crop bounds, loop points, and slices into a new WAV",
        "sample reverse rev backwards flip wav offline edit",
        "Sample: Q → E → 3",
        StaticPaletteOp::SampleProcess(SampleEditOp::Reverse),
    ),
    cmd(
        "sample.fade_in",
        "SOUND",
        "Fade In Sample",
        "Apply raised-cosine (Hann) fade-in to active crop into a new portable WAV",
        "sample fade in ramp attack smooth wav offline edit",
        "Sample: Q → E → 4",
        StaticPaletteOp::SampleProcess(SampleEditOp::FadeIn { duration_ms: None }),
    ),
    cmd(
        "sample.fade_out",
        "SOUND",
        "Fade Out Sample",
        "Apply raised-cosine (Hann) fade-out to active crop into a new portable WAV",
        "sample fade out tail decay smooth wav offline edit",
        "Sample: Q → E → 5",
        StaticPaletteOp::SampleProcess(SampleEditOp::FadeOut { duration_ms: None }),
    ),
    cmd(
        "workflow.instrument",
        "SOUND",
        "New Instrument",
        "Create unified Rack instrument (Synth, Sampler, Kit, or Modular)",
        "new create instrument rack synth sampler kit modular",
        "C → i",
        StaticPaletteOp::Workflow(WorkflowKind::Instrument),
    ),
    // Transport & Recording
    cmd(
        "transport.stop",
        "TRANSPORT",
        "Stop & Return to Start",
        "Stop transport and reset playhead to bar 1",
        "stop reset home rewind",
        "T → S → S / Home",
        StaticPaletteOp::Stop,
    ),
    cmd(
        "transport.discard_take",
        "TRANSPORT",
        "Discard Active Take",
        "Clear current unsaved performance take",
        "discard take delete clear",
        "Take: Shift+X",
        StaticPaletteOp::DiscardTake,
    ),
    cmd(
        "transport.toggle_loop",
        "TRANSPORT",
        "Toggle Loop Region",
        "Enable or disable song loop",
        "loop cycle repeat",
        "\\ · T → E",
        StaticPaletteOp::ToggleLoop,
    ),
    cmd(
        "transport.toggle_follow",
        "TRANSPORT",
        "Toggle Follow Playhead",
        "Auto-scroll workspace with playback",
        "follow playhead scroll",
        "T → W",
        StaticPaletteOp::ToggleFollow,
    ),
    cmd(
        "transport.bounce",
        "TRANSPORT",
        "Bounce Selection to Audio Sample",
        "Render selection offline into a Sampler instrument",
        "bounce resample wav freeze audio",
        "T → R → D",
        StaticPaletteOp::BounceSelection,
    ),
    cmd(
        "transport.record_toggle",
        "TRANSPORT",
        "Record Audio Input (Toggle Arm / Stop)",
        "Arm quantized audio input capture or stop & save 24-bit WAV",
        "record rec audio mic input sample capture",
        "T → R → R",
        StaticPaletteOp::ToggleAudioRecord,
    ),
    cmd(
        "transport.record_dialog",
        "TRANSPORT",
        "Record Audio Input Dialog",
        "Configure mode (quantized/count-in/free), bars, target, and name",
        "record rec audio dialog zone bars countin free",
        "T → R → E",
        StaticPaletteOp::OpenRecordDialog,
    ),
    cmd(
        "transport.input_monitor",
        "TRANSPORT",
        "Cycle Audio Input Monitor (Off / Auto / On)",
        "Toggle live software input monitoring in the audio engine",
        "monitor input mic audio live listen",
        "T → R → W",
        StaticPaletteOp::CycleInputMonitor,
    ),
    cmd(
        "transport.cue_bar",
        "TRANSPORT",
        "Cue Playback to Bar…",
        "Jump or cue transport playback directly to a 1-based bar number",
        "cue bar jump goto playhead transport",
        "T → G",
        StaticPaletteOp::CueBar,
    ),
    // Authoring & Material Algebra
    cmd(
        "author.new_node",
        "AUTHOR",
        "New Node",
        "Create Notes, Rhythm, Values, or Euclidean material node",
        "new create node pattern notes rhythm values euclid",
        "C / Cmd/Ctrl+N",
        StaticPaletteOp::CreateNode,
    ),
    cmd(
        "author.derive_node",
        "AUTHOR",
        "Derive Node",
        "Create derived node from existing material",
        "derive transform node pattern transpose mask arp swing velocity control",
        "Pattern: Shift+D",
        StaticPaletteOp::DeriveNode,
    ),
    cmd(
        "author.wrap_transform",
        "AUTHOR",
        "Wrap / Add Transform",
        "Insert a non-destructive transform onto the active Arrange, Bank, Lane, or Pattern chain",
        "wrap add transform chain derive transpose shift swing mask arp chance rangefold velocity control arrange bank pattern",
        "Placement/Lane: C",
        StaticPaletteOp::WrapTransform,
    ),
    cmd(
        "author.add_control_transform",
        "AUTHOR",
        "Add Control Transform",
        "Attach a per-note normalized curve (TransformOp::Control) onto the active chain",
        "add control transform curve per-note parameter automation wrap chain",
        "Palette",
        StaticPaletteOp::AddControlTransform,
    ),
    cmd(
        "author.add_velocity_transform",
        "AUTHOR",
        "Add Velocity Transform",
        "Wrap the active chain with a Velocity dynamics stage (TransformOp::Velocity)",
        "add velocity transform dynamics scale wrap chain",
        "Palette",
        StaticPaletteOp::AddVelocityTransform,
    ),
    cmd(
        "author.toggle_transform_bypass",
        "AUTHOR",
        "Toggle Transform Bypass",
        "Bypass or re-enable the focused transform stage without removing it from the chain",
        "toggle transform bypass mute disable enable chain stage",
        "W",
        StaticPaletteOp::ToggleTransformBypass,
    ),
    cmd(
        "author.vary_node",
        "AUTHOR",
        "Vary Node",
        "Create a Variation following the base node (untouched steps keep following base)",
        "vary variation node derive sparse override follow base",
        "Q → Vary",
        StaticPaletteOp::VaryNode,
    ),
    cmd(
        "author.detach_node",
        "AUTHOR",
        "Detach Node",
        "Materialize a Variation or derived node into an independent literal copy",
        "detach node materialize decouple literal independent",
        "Palette",
        StaticPaletteOp::DetachNode,
    ),
    cmd(
        "workflow.lane",
        "AUTHOR",
        "New Lane",
        "Add an arrangement lane bound to an instrument",
        "new lane track instrument",
        "C → l",
        StaticPaletteOp::Workflow(WorkflowKind::Lane),
    ),
    cmd(
        "workflow.place",
        "AUTHOR",
        "Place Node on Arrangement",
        "Schedule a node onto a lane",
        "place node pattern arrangement clip",
        "C → o",
        StaticPaletteOp::Workflow(WorkflowKind::Place),
    ),
    cmd(
        "workflow.placed_lane",
        "AUTHOR",
        "New Placed Lane",
        "Create Node, Instrument, Lane, and Arrangement placement in one workflow",
        "new placed lane quick create track clip arrangement",
        "C → p",
        StaticPaletteOp::Workflow(WorkflowKind::PlacedLane),
    ),
    cmd(
        "author.rename_node",
        "AUTHOR",
        "Rename Node",
        "Edit the selected node's name and metadata",
        "rename edit node pattern material",
        "2: R",
        StaticPaletteOp::RenameNode,
    ),
    cmd(
        "author.rename_lane",
        "AUTHOR",
        "Rename Lane",
        "Rename the selected arrangement lane",
        "rename lane track",
        "1: R",
        StaticPaletteOp::RenameLane,
    ),
    cmd(
        "workflow.section",
        "AUTHOR",
        "New Section",
        "Define a named musical section",
        "new section marker verse chorus drop",
        "C → t",
        StaticPaletteOp::Workflow(WorkflowKind::Section),
    ),
    cmd(
        "create.fork_node",
        "CREATE",
        "Fork Selected Node",
        "Duplicate the selected node into an independent copy keeping its upstream inputs",
        "fork node pattern clone duplicate material",
        "2: D",
        StaticPaletteOp::ForkNode,
    ),
    cmd(
        "create.freeze_node",
        "CREATE",
        "Freeze Node to Literal…",
        "Bake a derived, Variation, Euclidean, or Seeded node into editable steps",
        "freeze bake flatten literal node pattern",
        "2: Q → Freeze",
        StaticPaletteOp::FreezeNode,
    ),
    cmd(
        "create.delete_node",
        "CREATE",
        "Delete Selected Node…",
        "Remove the selected node with dependency confirmation",
        "delete remove node pattern material",
        "2: Shift+X",
        StaticPaletteOp::DeleteNode,
    ),
    // Mixer, Routing & Filter Grooves
    cmd(
        "mixer.rename_effect",
        "MIXER",
        "Rename Effect",
        "Rename the focused or active insert effect device",
        "rename effect fx insert",
        "FX: R",
        StaticPaletteOp::RenameEffect,
    ),
    cmd(
        "workflow.channel",
        "MIXER",
        "New Mixer Channel",
        "Add an Audio, Group, or Return channel",
        "new channel bus group return",
        "C → c",
        StaticPaletteOp::Workflow(WorkflowKind::Channel),
    ),
    cmd(
        "fx.fork_groove",
        "FX",
        "Fork Filter Groove to Pattern",
        "Extract active Filter groove into an editable project Pattern",
        "fork filter groove pattern extract edit values",
        "Filter: D",
        StaticPaletteOp::ForkFilterGroove,
    ),
    cmd(
        "fx.save_groove",
        "FX",
        "Save Filter Groove to Bank",
        "Export active Filter groove into presets/filter_grooves.json",
        "save export filter groove bank json custom share",
        "Palette",
        StaticPaletteOp::SaveFilterGroove,
    ),
    cmd(
        "fx.load_groove_bank",
        "FX",
        "Load Filter Groove Bank",
        "Pick any filter_grooves.json or *.grooves.json bank file (File Hub / Finder)",
        "load import open filter groove bank json file picker custom",
        "Grooves: o",
        StaticPaletteOp::LoadFilterGrooveBank,
    ),
    cmd(
        "workflow.send",
        "MIXER",
        "Add Channel Send",
        "Route an audio/group channel to a Return bus",
        "send return aux reverb delay bus",
        "C → w",
        StaticPaletteOp::Workflow(WorkflowKind::Send),
    ),
    cmd(
        "workflow.duck",
        "MIXER",
        "Add Sidechain Duck",
        "Configure lane-triggered sidechain ducking",
        "duck sidechain pump kick lane",
        "C → u",
        StaticPaletteOp::Workflow(WorkflowKind::Duck),
    ),
    cmd(
        "workflow.modulation",
        "MIXER",
        "Add Global Modulation",
        "Automate any Rack, FX, mixer, macro, or score parameter",
        "mod modulation automation curve node lane section song",
        "C → y",
        StaticPaletteOp::Workflow(WorkflowKind::Modulation),
    ),
    cmd(
        "mixer.clear_meters",
        "MIXER",
        "Clear Clipped Meters",
        "Clear peak and clip holds across all channels and Master",
        "clear clips meters peak hold hot reset mixer output",
        "T → S → F",
        StaticPaletteOp::ClearMeters,
    ),
    // Decks & Layouts
    cmd(
        "deck.arrange",
        "DECK",
        "Open Arrange Deck",
        "Focus workspace deck",
        "deck arrange timeline song",
        "1 · G → 1",
        StaticPaletteOp::GoDeck(DeckKind::Arrange),
    ),
    cmd(
        "deck.bank",
        "DECK",
        "Open Bank Launchpad",
        "Focus workspace deck",
        "deck bank clips launchpad material",
        "5 · G → W",
        StaticPaletteOp::GoDeck(DeckKind::Bank),
    ),
    cmd(
        "deck.pattern",
        "DECK",
        "Open Pattern Deck",
        "Focus workspace deck",
        "deck pattern piano roll notes values",
        "2 · G → 2",
        StaticPaletteOp::GoDeck(DeckKind::Pattern),
    ),
    cmd(
        "deck.sample",
        "DECK",
        "Open Sample / Waveform Deck",
        "Focus workspace deck",
        "deck sample waveform slice chop cue riff loop crop",
        "5 · G → 5",
        StaticPaletteOp::GoDeck(DeckKind::Sample),
    ),
    cmd(
        "deck.mixer",
        "DECK",
        "Open Mixer Deck",
        "Focus workspace deck",
        "deck mixer console faders strips",
        "4 · G → 4",
        StaticPaletteOp::GoDeck(DeckKind::Mixer),
    ),
    cmd(
        "deck.take",
        "DECK",
        "Open Take Deck",
        "Focus workspace deck",
        "deck take performance recording",
        "G → E → 3",
        StaticPaletteOp::GoDeck(DeckKind::Take),
    ),
    cmd(
        "deck.graph",
        "DECK",
        "Open Signal Graph",
        "Focus workspace deck",
        "deck graph routing cables modular",
        "G → E → 2",
        StaticPaletteOp::GoDeck(DeckKind::Graph),
    ),
    cmd(
        "deck.macros",
        "DECK",
        "Open Macros Deck",
        "Focus workspace deck",
        "deck macros dials m1 m8",
        "G → E → 1",
        StaticPaletteOp::GoDeck(DeckKind::Macros),
    ),
    cmd(
        "deck.devices_audio",
        "DECK",
        "Devices · Audio",
        "Configure audio output, input, sample rate, buffer size & engine health",
        "deck devices audio interface output input cue sample rate buffer latency health cpu xruns",
        "G → E → 4",
        StaticPaletteOp::GoDevices(DevicesTab::Audio),
    ),
    cmd(
        "deck.devices_midi",
        "DECK",
        "Open MIDI Deck",
        "Focus Devices · MIDI controller deck",
        "deck devices midi controller learn cc ports profile",
        "G → E → 4 · V → E",
        StaticPaletteOp::GoDevices(DevicesTab::Midi),
    ),
    cmd(
        "audio.panic",
        "AUDIO",
        "Audio Panic (Silence All)",
        "Immediately silence ringing voices & FX tails and clear overload latch",
        "audio panic silence all notes off reset overload stop tails",
        "Devices → Panic",
        StaticPaletteOp::AudioPanic,
    ),
    cmd(
        "audio.restart",
        "AUDIO",
        "Restart Audio Engine",
        "Reopen the active hardware audio stream with current device settings",
        "audio restart engine stream recover device interface",
        "Devices → Restart",
        StaticPaletteOp::RestartAudio,
    ),
    cmd(
        "audio.rescan",
        "AUDIO",
        "Rescan Audio & MIDI Devices",
        "Re-enumerate hot-plugged OS audio interfaces and MIDI ports",
        "audio midi rescan devices ports refresh hotplug",
        "Devices: R",
        StaticPaletteOp::RescanAudio,
    ),
    cmd(
        "deck.output_monitor",
        "DECK",
        "Toggle Output Monitor Scope",
        "Show or hide final output waveform & peak meters",
        "output monitor scope meter",
        "G → E → 5",
        StaticPaletteOp::ToggleOutputMonitor,
    ),
    cmd(
        "layout.preset_1",
        "LAYOUT",
        "Layout: Compose",
        "Arrange + Pattern",
        "layout workspace preset Layout: Compose",
        "Z → D → 1",
        StaticPaletteOp::LayoutPreset(1),
    ),
    cmd(
        "layout.preset_2",
        "LAYOUT",
        "Layout: Perform",
        "Arrange + Bank + Output",
        "layout workspace preset Layout: Perform",
        "Z → D → 2",
        StaticPaletteOp::LayoutPreset(2),
    ),
    cmd(
        "layout.preset_3",
        "LAYOUT",
        "Layout: Sound Design",
        "Pattern + Instrument + Output",
        "layout workspace preset Layout: Sound Design",
        "Z → D → 3",
        StaticPaletteOp::LayoutPreset(3),
    ),
    cmd(
        "layout.preset_4",
        "LAYOUT",
        "Layout: Mix",
        "Arrange + Mixer + Output",
        "layout workspace preset Layout: Mix",
        "Z → D → 4",
        StaticPaletteOp::LayoutPreset(4),
    ),
    cmd(
        "layout.zoom_deck",
        "LAYOUT",
        "Toggle Zoom Focused Deck",
        "Expand or restore active deck full-screen",
        "zoom fullscreen maximize deck",
        "Z → Z",
        StaticPaletteOp::ToggleZoom,
    ),
    cmd(
        "layout.zoom_in",
        "LAYOUT",
        "Zoom Timeline In",
        "Zoom in horizontal bars/steps in Arrange or Pattern",
        "zoom in timeline bars steps arrange pattern overview roll",
        "Cmd/Ctrl+=",
        StaticPaletteOp::ZoomViewIn,
    ),
    cmd(
        "layout.zoom_out",
        "LAYOUT",
        "Zoom Timeline Out",
        "Zoom out horizontal bars/steps in Arrange or Pattern",
        "zoom out timeline bars steps arrange pattern overview roll",
        "Cmd/Ctrl+-",
        StaticPaletteOp::ZoomViewOut,
    ),
    cmd(
        "layout.zoom_reset",
        "LAYOUT",
        "Reset Timeline Zoom (100%)",
        "Reset Arrange or Pattern horizontal zoom back to 100%",
        "zoom reset default 100 timeline arrange pattern",
        "F / Cmd/Ctrl+0",
        StaticPaletteOp::ZoomViewReset,
    ),
    // Files, Live Overrides, Themes & App
    cmd(
        "file.new_project",
        "FILE",
        "New Blank Project",
        "Create an empty Cadence project using Settings defaults",
        "new blank empty project start fresh",
        "Cmd/Ctrl+Shift+N",
        StaticPaletteOp::NewProject,
    ),
    cmd(
        "file.hub_quick",
        "FILE",
        "Open File Hub (Quick Open / Recent)",
        "Start a blank project or open recent projects, examples, and takes",
        "file hub open project load recent examples quick takes",
        "Cmd/Ctrl+F · Cmd/Ctrl+O",
        StaticPaletteOp::OpenFileHub(FileHubTab::Quick),
    ),
    cmd(
        "file.hub_browse",
        "FILE",
        "Browse Files & Folders",
        "Navigate directories, portable bundles, projects, and external songs on disk",
        "browse files folders directory filesystem open bundle",
        "Cmd/Ctrl+F → 2 Browse",
        StaticPaletteOp::OpenFileHub(FileHubTab::Browse),
    ),
    cmd(
        "file.hub_import",
        "FILE",
        "Import… (Song / Preset / MIDI / Take)",
        "Open File Hub Import tab for external songs, Instrument Presets, Groove Banks, MIDI Profiles, or Takes",
        "import song rbs preset midi profile take file hub",
        "Cmd/Ctrl+F → 4 Import",
        StaticPaletteOp::OpenFileHub(FileHubTab::Import),
    ),
    cmd(
        "file.hub_save",
        "FILE",
        "Save Project / Save As / Bundle",
        "Save project, portable bundle, preset, or MIDI profile",
        "save as bundle write project",
        "Cmd/Ctrl+Shift+S",
        StaticPaletteOp::OpenFileHub(FileHubTab::Save),
    ),
    cmd(
        "file.save_midi_profile",
        "FILE",
        "Save Active MIDI Profile",
        "Export active controller profile and user MIDI Learn mappings to .midi.json",
        "save export midi profile custom controller json",
        "MIDI: Cmd/Ctrl+Shift+S",
        StaticPaletteOp::SaveMidiProfileHub,
    ),
    cmd(
        "file.load_midi_profile",
        "FILE",
        "Load Custom MIDI Profile",
        "Import a custom .midi.json controller profile via File Hub",
        "load import midi profile custom controller json",
        "MIDI: Profile Enter",
        StaticPaletteOp::LoadMidiProfileHub,
    ),
    cmd(
        "file.hub_export",
        "FILE",
        "Export WAV / Stems",
        "Render 16-bit PCM master WAV and per-channel stems",
        "export wav stems render audio mixdown 16-bit pcm",
        "Cmd/Ctrl+Shift+E",
        StaticPaletteOp::OpenFileHub(FileHubTab::Export),
    ),
    cmd(
        "live.keep_focused",
        "LIVE",
        "Keep Focused Live Override",
        "Commit the focused lane's live override (or Take selection) into the arrangement",
        "keep commit override focused lane live",
        "Alt+C",
        StaticPaletteOp::KeepFocusedOverride,
    ),
    cmd(
        "live.keep_all",
        "LIVE",
        "Keep All Live Overrides",
        "Atomically commit all active live lane overrides into the arrangement",
        "keep all commit overrides live arrangement",
        "Alt+Shift+C",
        StaticPaletteOp::KeepAllOverrides,
    ),
    cmd(
        "live.release_focused",
        "LIVE",
        "Release Focused Lane Override",
        "Release the focused lane back to the authored arrangement",
        "release focused lane override live",
        "Alt+X",
        StaticPaletteOp::ReleaseFocusedLane,
    ),
    cmd(
        "live.release_all",
        "LIVE",
        "Release All Lane Overrides",
        "Release every live lane override back to the authored arrangement",
        "release all lanes overrides live",
        "Alt+Shift+X",
        StaticPaletteOp::ReleaseAllLanes,
    ),
    cmd(
        "live.cancel_pending",
        "LIVE",
        "Cancel All Pending Live Changes",
        "Cancel every queued lane launch, release, flag, or section jump",
        "cancel pending live queue clear all",
        "T → S → X",
        StaticPaletteOp::CancelAllPending,
    ),
    cmd(
        "app.inspect",
        "APP",
        "Inspect Node Dependencies",
        "View full node dependency graph, consumers, and provenance",
        "inspect dependencies consumers material graph node pattern",
        "Q → Inspect",
        StaticPaletteOp::OpenInspect,
    ),
    cmd(
        "app.settings",
        "APP",
        "Settings & Live Timing",
        "Configure theme, hints, default scale, sample/preset dirs, take arming",
        "settings preferences config directories",
        "Cmd/Ctrl+, · G → F → C",
        StaticPaletteOp::OpenSettings,
    ),
    cmd(
        "theme.cadence_dark",
        "THEME",
        "Theme: Cadence Dark",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Cadence Dark",
        "Cmd/Ctrl+,",
        StaticPaletteOp::SetTheme(ThemeId::CadenceDark),
    ),
    cmd(
        "theme.midnight_neon",
        "THEME",
        "Theme: Midnight Neon",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Midnight Neon",
        "Cmd/Ctrl+,",
        StaticPaletteOp::SetTheme(ThemeId::MidnightNeon),
    ),
    cmd(
        "theme.studio_light",
        "THEME",
        "Theme: Studio Light",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Studio Light",
        "Cmd/Ctrl+,",
        StaticPaletteOp::SetTheme(ThemeId::StudioLight),
    ),
    cmd(
        "app.help",
        "APP",
        "Keyboard Help & Cheatsheet",
        "Searchable reference of all decks, keys, mouse gestures, and commands",
        "help cheatsheet keys bindings mouse wheel pinch manual",
        "? / Ctrl+Shift+/",
        StaticPaletteOp::OpenHelp,
    ),
    cmd(
        "app.assets",
        "APP",
        "Inspect Sample Assets & Readiness",
        "Audit sample paths and missing audio files",
        "assets samples readiness check missing",
        "Palette",
        StaticPaletteOp::OpenAssets,
    ),
    cmd(
        "app.tutorial",
        "APP",
        "Interactive Tutorial",
        "Guided 10-step material-first walkthrough",
        "tutorial walkthrough guide learn",
        "Palette",
        StaticPaletteOp::OpenTutorial,
    ),
    cmd(
        "app.quit",
        "APP",
        "Quit Cadence",
        "Exit Cadence (prompts if unsaved changes exist)",
        "quit exit close leave bye q",
        "Cmd/Ctrl+Q",
        StaticPaletteOp::Quit,
    ),
    cmd(
        "edit.undo",
        "EDIT",
        "Undo Last Change",
        "Step backward in undo history",
        "undo revert",
        "Cmd/Ctrl+Z",
        StaticPaletteOp::Undo,
    ),
    cmd(
        "edit.redo",
        "EDIT",
        "Redo Change",
        "Step forward in redo history",
        "redo",
        "Cmd/Ctrl+Shift+Z · Ctrl+Y",
        StaticPaletteOp::Redo,
    ),
];

/// Authoritative `?` Help catalog covering modeless Bimanual Left-Hand + Mouse ergonomics,
/// Key-Hold + Mouse-Flick Cursor Pies, 270° Rotary Arc Knobs, `Phrase Bloom`, `Conductor Orbit`,
/// and Full CUA shortcuts.
pub const HELP_ENTRIES: &[HelpEntry] = &[
    // Navigate & Workspace
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "DECKS",
        keys: "1 Arrange · 2 Pattern · 3 Instrument · 4 Mixer · 5 Sample/Bank · Tab/Shift+Tab · G pie",
        summary: "Direct left-hand number row jumps to core decks (5 toggles Sample ↔ Bank) · Tab cycles split panes · G blooms the Go Pie for Macros, Take, Graph, Devices & Output",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "PALETTE",
        keys: "` · : · Ctrl+k · Ctrl+Shift+p · ↑/↓ · Tab · Enter · Esc",
        summary: "Fuzzy Action Palette: search any action, deck, workflow, FX, section, node, lane, channel, macro or modulation",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "CURSOR PIES",
        keys: "Q target/bind · G go · T transport · Z layout/zoom · V lens · Right-Hold · [tag] · 0 · = · Bksp · Esc",
        summary: "Hold Q/G/T/Z/V or Right-Button, flick ≥18px toward a sector, and release to fire in 0 clicks (160ms ▸ sub-ring, 150ms sculpt scrub) · quick tap parks open for click or [tag]",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "MOUSE & GESTURES",
        keys: "Left-Click/Drag/Double-Click · Shift+Drag 10× fine · Alt+Click reset · Alt+Drag dup · Middle-Drag pan · Middle-Click · Right-Hold ray · Wheel · Shift+Wheel · Cmd/Ctrl+Wheel · Alt+Wheel · Pinch",
        summary: "Left-Click selects without jumping values (or re-anchors open radial to uncovered sibling) · (dx - dy) Left-Drag turns knobs/faders/handles · Middle-Click toggles Phrase Bloom / Target Pie · Middle-Drag pans · Shift+Wheel 1D horizontal scroll · Cmd/Ctrl+Wheel & Pinch H-zoom · Alt+Wheel & Alt+Pinch V-zoom",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "LEFT-HAND CLUSTER",
        keys: "W mute/byp · S solo · E/= exact · 0 reset · R rename/props · A audition · D dup/fork · F fit · X del · Shift+X del container · C compose/add · Space · Shift+Space",
        summary: "Stationary WASD-zone verbs act hover-first on whatever entity or knob sits under the cursor (falling back to the active deck's selection)",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "CUA SHORTCUTS",
        keys: "Ctrl+z · Ctrl+Shift+z · Ctrl+y · Ctrl+x/c/v/a · Ctrl+s · Ctrl+Shift+s · Ctrl+f · Ctrl+o · Ctrl+Shift+e · Ctrl+n · Ctrl+Shift+n · Ctrl+i · Ctrl+, · Ctrl+j · Ctrl+q",
        summary: "Full standard Cmd (macOS) & Ctrl shortcuts: Undo · Redo · Cut/Copy/Paste/Select All · Save/Save As · File Hub (Cmd/Ctrl+F & O) · Export · Create/New Project · Song Props · Settings · Jam · Quit",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "LAYOUT & ZOOM",
        keys: "Z pie (Z max · W pin · E next · X close · S only · D → 1–4 presets) · F fit · Ctrl+=/−/0",
        summary: "Layout presets (Compose/Perform/Sound/Mix) · maximize/pin/close/only panes via Z Cursor Pie · F frames full song/wave/pattern",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "SEARCH",
        keys: "/ · Enter · Esc · Ctrl+u",
        summary: "Universal filter in Bank, Sample/Preset/Groove Browsers, File Hub, Picker & Help · Enter applies · Esc clears then closes",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "GRAPH",
        keys: "G → E → 2 · Click/Enter open · C add link · E edit · R route · X/Shift+X unlink · V Signal ↔ Composition · F fit",
        summary: "Interactive Signal & Composition Graphs: open deck · route bus · add/unlink Send, Mod & Duck cables · V toggles Composition chain graph",
    },
    // Compose & Edit
    HelpEntry {
        tab: HelpTab::Compose,
        category: "ARRANGE",
        keys: "1 · Drag move/trim · Alt+Drag dup · Click ~Section → Section Orbit · D dup · W/S mute/solo · R edit · X/Shift+X del · V lens · F fit",
        summary: "Always-live timeline clips and section headers · drag clips across bars/lanes · click any ~Section band to inspect its polyrhythmic Conductor Orbit",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "PHRASE BLOOM",
        keys: "2 · C or Middle-Click · W/E/R/T ↑ · S/D/F/G ↓ · A repeat · X rest · 1–4/. dur · /2–5 tuplet · Z P/L/R chord/triad · Esc",
        summary: "Stationary left-hand melodic & harmonic continuation halo anchored at the active note: step/skip/5th/octave up & down, repeat, rest, duration, tuplets & Neo-Riemannian triads",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "PIANO ROLL",
        keys: "2 · Click toggle/select · Drag move/trim · Alt+Drag dup · Double-Click/X del · Q/Right-Click Note Sculpt (Vel/Gate/Prob) · A audition",
        summary: "Direct modeless piano roll with top-ring Velocity, Gate & Probability radial sculpt sliders and key-aware flat/sharp chord rulers",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "STEP INSERT",
        keys: "i · 1–8 · zsxdcvgbhnjm, · Shift · </> oct · . rest · Esc",
        summary: "Piano-keyboard step entry (preserves chord stack when editing a chord voice) · Shift accents · . rest · Esc returns to Studio",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "CONDUCTOR ORBIT",
        keys: "Placement/Section deck · V [Orbit|Roll] · Drag phase handle · Click ring/callout · C [+ Wrap] · W bypass · X unwrap",
        summary: "Polyrhythmic concentric phase-ring visualizer showing hero & sibling loops (1b/2b/4b), live playhead phase ray, evaluated note constellations, and draggable offset_steps phase handle",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "DERIVED & FREEZE",
        keys: "Click source pill · D fork · Shift+D derive · Q → Freeze/Vary/Inspect",
        summary: "Follow upstream source pills directly · fork independent copies · wrap derived transforms · freeze procedural/derived material into editable steps",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "VALUES",
        keys: "2 · Drag breakpoint · E/Double-Click exact · 0/X del point · Q → Hold/Ramp",
        summary: "Direct 2D breakpoint curve editing with Hold/Ramp interpolation and live Macro/Modulation consumer links",
    },
    // Node Algebra, Context & Variations
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "VARIATION",
        keys: "Q → Vary · Detach Node (Palette) · Exception Bar click (Roll)",
        summary: "A Variation follows its base node and stores only changed/rested steps; Placement exceptions apply to one occurrence; Detach materializes a full copy",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "CONTEXT",
        keys: "Conductor (Song → Section → Instance) · Voice knobs (Lane → Placement) · Follow/Own/Instance",
        summary: "Key, harmony, tempo and feel inherit from the conductor by time; transpose, dynamics and local feel come from the lane and placement",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "EUCLIDEAN",
        keys: "C → e (New Euclidean) · R edit · Q → Freeze",
        summary: "Generate Bjorklund Euclidean rhythm (pulses, steps, rotation) via Create workflow · R edits parameters · Freeze bakes to literal",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "HARMONY",
        keys: "C [+ Wrap] · follow · mask · transpose · velocity · control · from · fold",
        summary: "Follow degree curve · mask by rhythm · transpose · scale velocity · attach per-note Control curve · notes from values · octave range-fold",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "TIME & GROOVE",
        keys: "C [+ Wrap] · arp · swing · ratchet · time scale · shift · reverse",
        summary: "Arpeggiate held chords (up/down/up-down/random) · micro-swing · sub-step ratchets · rational time scale · rotate · mirror",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "STRUCTURE",
        keys: "C [+ Wrap] · every · concat · stack · shape · chance · W bypass",
        summary: "Cycle alternation · sequence nodes · poly-stack · velocity/gate envelope · seeded chance · W bypasses any type/period-preserving transform",
    },
    // Sound & Studio FX
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "ROTARY KNOB GRID",
        keys: "(dx - dy) Left-Drag · Shift+Drag 10× fine · Alt+Click/0 reset · Double-Click/E exact · Right-Click/Q Bind Pie",
        summary: "Shared multi-column wrapping 270° rotary arc knobs (unipolar 7→5 o'clock & bipolar 12 o'clock detent + live glowing mod ring) and stepped selector switches",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "RACK PANEL",
        keys: "3 · Module pills · Rotary knob grid · 2D plot + corner DRY SCOPE · C/X add/del mod · V tab · Q Bind Pie · A audition",
        summary: "Eurorack Panel with simultaneous wrapping rotary knobs (incl. outgoing cable attenuverters), full-width 2D waveform/Bode/ADSR plot, and quiet corner DRY SCOPE inset",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "PATCHBAY & ZONES",
        keys: "3 → V (Patchbay/Zones) · Drag port to patch · D patch · Drag cable knob · Drag 2D Key×Vel zone box · C/D/X zone · Ctrl+b sample",
        summary: "4-column Eurorack patchbay with z-1 feedback cables + 2D Key×Velocity multi-zone mapper with top rotary knob grid & corner DRY SCOPE",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "PRESETS",
        keys: "Q → Presets · ←/→ category · ↑/↓ preview · / filter · A audition · s save · R reload · Enter load · Esc restore",
        summary: "Unified Rack Preset Browser (All/Synth/Sampler/Drums/Kit/Modular + bare templates) with live non-destructive preview",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "MIXER & FX",
        keys: "4 · Drag fader/pan/send · W/S mute/solo · C add FX/send/duck · 0 unity · E exact · Right-Click/Q Bind Pie",
        summary: "Full-height console strips + 8 zero-alloc studio FX (EQ, Filter, Comp, Limiter, Drive, Delay, Chorus, Reverb) with wrapping rotary knobs & 2D handle stages",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "SAMPLE / SLICE",
        keys: "5 · Ctrl+b browse · Drag crop/loop/slice flags & top knobs · C slice · X/Shift+X del/clear · R rename · A audition · F fit · Q Sample Pie",
        summary: "Zoomable Waveform, Slicer & Live Input Recording Monitor: zero-crossing crop/loop, transient/grid slicing, offline WAV Trim/Normalize/Reverse/Fade, Slice→Rack Kit & RIFF write",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "BOUNCE & RECORD",
        keys: "T → R → D Bounce · T → R → R/E/W Record Audio (Arm/Dialog/Monitor)",
        summary: "Resample selection into a Sampler Rack or arm quantized 24-bit WAV audio input recording via the Transport Cursor Pie (T)",
    },
    // Live Performance, Launchpad & Jam
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "TRANSPORT PIE",
        keys: "Space · Shift+Space play from target · \\ loop · T pie (Stop · Loop · Follow · Bounce · Clear Clips · Take · Audio Rec · Timing)",
        summary: "Instant playback control plus 0-click Transport Cursor Pie (T) for loop bounds, take arming, quantized audio capture, bounce, and LiveTiming",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "STAGING",
        keys: "Alt+Enter · Enter/f fire · x discard · Ctrl+z pop · Esc",
        summary: "Stage synchronized multi-lane launches, mutes, solos, and section jumps cleanly on the next musical boundary",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "MACROS",
        keys: "G → E → 1 · Drag 270° hero dials & binding range bars · C bind · E exact · 0 reset · R rename · Q/Right-Click Bind Pie",
        summary: "8 project Macro controls (M1–M8) with glowing live modulation arcs, multi-parameter range bindings, and instant MIDI Learn",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "DEVICES",
        keys: "G → E → 4 · V Audio ↔ MIDI · Click/Enter pick/learn · C add map · W invert · X/Shift+X del/clear · R rescan · Ctrl+s save",
        summary: "Hardware Audio I/O, sample rate, buffer size, latency trim, CPU/xrun telemetry, DEVICE & PROFILE MIDI mappings, CC Learn, and NOTE+CC REC",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "LAUNCHPAD",
        keys: "5 (Bank) · V Launch ↔ Material · Click/Enter launch (Shift+Enter now) · C add · W/S mute/solo · X release · A audition",
        summary: "Row-oriented Launchpad (lanes=rows, launchable nodes=cards, top SECTIONS pills open Section Orbit or trigger section jumps)",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "JAM & ALT LAYER",
        keys: "Ctrl+j · G → E → W · 1–0 sections · q–p lanes · z–, piano · </> oct · Alt+1–0 · Alt+q–p · Alt+m/s/x/c · Alt+Enter",
        summary: "Dedicated live keyboard HUD (Cmd/Ctrl+J) and global Alt performance layer for section jumps, lane overrides, and atomic Keep Override",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "TAKE DECK",
        keys: "G → E → 3 · T → R → T arm take · Click bar · Enter/Alt+c keep range · Ctrl+s/Ctrl+Shift+s save · X/Shift+X clear/discard",
        summary: "Non-destructive performance journal capturing live launches, mutes, section jumps, and edits bar-by-bar for selective Keep into Arrange",
    },
    // Files, Settings & CLI
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "FILE HUB",
        keys: "Ctrl+f · Ctrl+o · Ctrl+Shift+s · Ctrl+Shift+e · Ctrl+s save · ←/→ Tab 1–5 · / filter · F Finder",
        summary: "5-tab Hub (Cmd/Ctrl+F or Cmd/Ctrl+O): Quick Open · Browse · Save (+ Bundle/Preset/MIDI/Take) · Import · Export WAV/Stems",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "SONG PROPS",
        keys: "Ctrl+i · G → F → R · ↑/↓ row · ←/→ adjust · Enter exact/rename · Bksp reset · Ctrl+z undo",
        summary: "Edit song Title, Tempo, Time Signature, Key Root, Scale (13 scales), Harmony, Feel, Length (Bars), End Rule & Live Timing on the undo stack",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "SETTINGS",
        keys: "Ctrl+, · G → F → C · ↑/↓ row · ←/→ adjust · Enter exact/toggle · a/x dir · F Finder · r defaults · Ctrl+s save",
        summary: "Theme (Cadence Dark / Midnight Neon / Studio Light) · UI Scale (85%–150%) · layout · hints · follow · sample_dirs/preset_dirs",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "CLI & IO",
        keys: "--project · --import · --render · --take · --stdio",
        summary: "Launch/import song · offline 16-bit WAV/stem render · replay live take · crash recovery · JSONL / MCP control API",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{
        resolve_chord_binding, resolve_normal_binding, BindingScope, ChordContext, NormalScope,
        NormalVerb, OverlaySubMode, CHORD_BINDINGS, CONFIRM_BINDINGS, FILE_HUB_EXPORT_BINDINGS,
        FILE_HUB_SAVE_BINDINGS, HELP_BINDINGS, INSPECT_BINDINGS, NORMAL_BINDINGS,
        SETTINGS_BINDINGS, SONG_PROPS_BINDINGS, TUTORIAL_BINDINGS,
    };
    use crate::input::parse_key_stroke;
    use crate::radial::RadialLeader;
    use crate::{App, KeyCode};
    use cadence_core::material::Project;
    use std::collections::HashSet;

    #[test]
    fn normal_bindings_have_zero_same_specificity_collisions_and_zero_vim_nav_keys() {
        for &scope in NormalScope::ALL {
            let mut seen_normal: Vec<(KeyCode, u8, NormalVerb)> = Vec::new();
            for b in NORMAL_BINDINGS {
                if !b.scope.matches(scope) {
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

            // Verify zero workspace `hjkl`, `;`, or arrow navigation keys exist in modeless Studio.
            for retired in [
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
                    resolve_normal_binding(scope, retired).is_none(),
                    "Retired navigation key {retired:?} must not be bound in workspace scope {scope:?}"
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
                        .collect::<Vec<_>>(),
                ),
                (
                    "SONG_PROPS",
                    SONG_PROPS_BINDINGS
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
                "TUTORIAL",
                TUTORIAL_BINDINGS.iter().map(|b| b.key).collect::<Vec<_>>(),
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
            let ring = app.build_leader_radial_ring(leader);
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
        for spec in COMMANDS {
            assert!(
                ids.insert(spec.id),
                "Duplicate CommandSpec id {:?}",
                spec.id
            );
            assert!(!spec.label.is_empty() && !spec.shortcut.is_empty());
        }
    }

    #[test]
    fn help_entries_left_hand_cluster_and_cua_chords_reject_keymap_drift() {
        for &scope in NormalScope::ALL {
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('`')).map(|b| b.verb),
                Some(NormalVerb::OpenPalette)
            );
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('q')).map(|b| b.verb),
                Some(NormalVerb::OpenTargetPie)
            );
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('g')).map(|b| b.verb),
                Some(NormalVerb::OpenGoPie)
            );
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('t')).map(|b| b.verb),
                Some(NormalVerb::OpenTransportPie)
            );
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('z')).map(|b| b.verb),
                Some(NormalVerb::OpenLayoutPie)
            );
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('v')).map(|b| b.verb),
                Some(NormalVerb::OpenLensPie)
            );
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('e')).map(|b| b.verb),
                Some(NormalVerb::ExactValueEntry)
            );
            assert_eq!(
                resolve_normal_binding(scope, KeyCode::Char('0')).map(|b| b.verb),
                Some(NormalVerb::ResetDefault)
            );
        }

        for entry in HELP_ENTRIES {
            assert!(
                !entry.keys.contains("hjkl") && !entry.keys.contains("e EDIT"),
                "HELP_ENTRIES[{}] contains retired modal/hjkl token: {}",
                entry.category,
                entry.keys
            );
            for raw_chunk in entry.keys.split(|c: char| c.is_whitespace() || c == '·') {
                let chunk = raw_chunk.trim_matches(|c| matches!(c, '(' | ')' | ','));
                for tok in chunk.split('/') {
                    let tok = tok.trim();
                    if tok.starts_with("Ctrl+")
                        && tok != "Ctrl+u"
                        && !tok.contains('−')
                        && !tok.ends_with('+')
                        && tok.chars().filter(|&c| c == '+').count() <= 2
                    {
                        if let Ok(ev) = parse_key_stroke(tok) {
                            let resolved = ChordContext::ALL
                                .iter()
                                .any(|&ctx| resolve_chord_binding(ctx, ev).is_some());
                            assert!(
                                resolved,
                                "HELP_ENTRIES[{}] advertises unbound chord {tok:?}",
                                entry.category
                            );
                        }
                    }
                }
            }
        }

        assert!(HELP_ENTRIES.iter().any(|e| e.category == "CURSOR PIES"));
        assert!(HELP_ENTRIES
            .iter()
            .any(|e| e.category == "ROTARY KNOB GRID"));
        assert!(HELP_ENTRIES.iter().any(|e| e.category == "CONDUCTOR ORBIT"));
        let gestures = HELP_ENTRIES
            .iter()
            .find(|e| e.category == "MOUSE & GESTURES")
            .expect("MOUSE & GESTURES HelpEntry");
        assert!(gestures.keys.contains("Shift+Wheel") && gestures.keys.contains("Pinch"));
        assert!(gestures.summary.contains("(dx - dy)") && gestures.summary.contains("re-anchors"));
    }

    #[test]
    fn every_radial_leader_and_target_ring_enforces_max_8_petals_and_left_hand_safe_tags() {
        use crate::layout::DeckKind;
        use crate::radial::{
            is_safe_radial_tag, RadialLeader, RadialPetalKind, RadialRing, RadialTarget,
            MAX_RADIAL_PETALS,
        };
        use crate::{Action, BankMode, DevicesTab, GraphMode};
        use cadence_core::mixer::{ChannelParam, ChannelRef};
        use cadence_core::params::ParamAddress;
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
        app.apply(Action::CreateInstrument {
            name: "KitForRadial".into(),
            sound: crate::workflow::SoundChoice::Template(RackTemplate::Kit),
            channel: None,
        })
        .unwrap();
        app.apply(Action::AddEffect {
            channel: ChannelRef::Master,
            kind: "filter".into(),
        })
        .unwrap();
        app.apply(Action::AddEffect {
            channel: ChannelRef::Master,
            kind: "reverb".into(),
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
            let ring = app.build_radial_ring(RadialTarget::Leader(leader));
            assert_ring(&ring, &format!("Leader::{leader:?}"));
        }

        // Verify Lens Pie across every deck mode.
        for deck in [
            DeckKind::Arrange,
            DeckKind::Pattern,
            DeckKind::Instrument,
            DeckKind::Placement,
            DeckKind::Section,
            DeckKind::Bank,
            DeckKind::Sample,
            DeckKind::Graph,
            DeckKind::Midi,
            DeckKind::Mixer,
        ] {
            let _ = app.open_deck(deck);
            let ring = app.build_radial_ring(RadialTarget::Leader(RadialLeader::Lens));
            assert_ring(&ring, &format!("Lens::{deck:?}"));
        }
        app.view_state.bank_mode = BankMode::Material;
        assert_ring(
            &app.build_radial_ring(RadialTarget::Leader(RadialLeader::Lens)),
            "Lens::BankMaterial",
        );
        app.view_state.graph_mode = GraphMode::Composition;
        assert_ring(
            &app.build_radial_ring(RadialTarget::Leader(RadialLeader::Lens)),
            "Lens::GraphComposition",
        );
        app.devices.tab = DevicesTab::Midi;
        assert_ring(
            &app.build_radial_ring(RadialTarget::Leader(RadialLeader::Lens)),
            "Lens::DevicesMidi",
        );

        let lane_id = app.project().lanes[0].id;
        let placement_id = app.project().lanes[0].placements[0].id;
        let instance_id = app.project().instances[0].id;
        let synth_id = app.project().instruments[0].id;
        let kit_id = app
            .project()
            .instruments
            .iter()
            .find(|i| i.name == "KitForRadial")
            .unwrap()
            .id;
        let cable_id = app.project().instruments[0].rack.zones[0].cables[0].id;
        let filter_fx = app.project().mixer.master.inserts[0].id;
        let reverb_fx = app.project().mixer.master.inserts[1].id;
        let ch0 = ChannelRef::Channel(app.project().mixer.channels[0].id);

        let mut targets = vec![
            RadialTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step: 0,
            },
            RadialTarget::ArrangeLane { lane_id },
            RadialTarget::ArrangeSection { instance_id },
            RadialTarget::RackModule {
                instrument_id: synth_id,
                zone_id: 1,
                module_id: 1,
            },
            RadialTarget::RackCable {
                instrument_id: synth_id,
                zone_id: 1,
                cable_id,
            },
            RadialTarget::RackZone {
                instrument_id: kit_id,
                zone_id: 1,
            },
            RadialTarget::Effect {
                channel: ChannelRef::Master,
                device_id: filter_fx,
            },
            RadialTarget::Effect {
                channel: ChannelRef::Master,
                device_id: reverb_fx,
            },
            RadialTarget::MixerChannel { channel: ch0 },
            RadialTarget::MixerChannel {
                channel: ChannelRef::Master,
            },
            RadialTarget::Sample {
                instrument_id: kit_id,
                zone_id: 1,
                module_id: 1,
                slice_index: None,
            },
            RadialTarget::Sample {
                instrument_id: kit_id,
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
                address: ParamAddress::Channel {
                    channel: ch0,
                    param: ChannelParam::Gain,
                },
            },
        ];
        for node in &app.project().nodes {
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
            DeckKind::Instrument,
            DeckKind::Effect,
            DeckKind::Placement,
            DeckKind::Section,
            DeckKind::Lane,
            DeckKind::Channel,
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
            let ring = app.build_radial_ring(target);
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
        for spec in COMMANDS {
            for clause in spec.shortcut.split(" · ") {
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
                    let root = app.build_leader_radial_ring(leader);
                    let mut cur_title = root.title;
                    let mut cur_petals = root.petals;
                    for (depth, step_str) in parts[1..].iter().enumerate() {
                        assert_eq!(
                            step_str.chars().count(),
                            1,
                            "command `{}` radial step `{step_str}` in `{}` must be a 1-char SafeTag",
                            spec.id,
                            spec.shortcut
                        );
                        let tag = step_str.chars().next().unwrap().to_ascii_lowercase();
                        let petal = cur_petals
                            .iter()
                            .find(|p| p.tag == Some(tag))
                            .unwrap_or_else(|| {
                                panic!(
                                    "command `{}` shortcut `{}` missing tag `{tag}` in ring `{}`",
                                    spec.id, spec.shortcut, cur_title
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
                                    spec.id, spec.shortcut, sub_title
                                );
                                cur_title = sub_title;
                                cur_petals = sub_petals;
                            }
                            RadialPetalKind::Action { .. } => {
                                assert!(
                                    is_last,
                                    "command `{}` shortcut `{}` traversed past Action petal `{}`",
                                    spec.id, spec.shortcut, petal.label
                                );
                            }
                            other => panic!(
                                "command `{}` shortcut `{}` hit non-action petal `{other:?}`",
                                spec.id, spec.shortcut
                            ),
                        }
                    }
                }
            }
        }
    }
}
