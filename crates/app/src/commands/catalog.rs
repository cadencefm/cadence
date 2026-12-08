//! Authoritative `COMMANDS` & `HELP_ENTRIES` catalog shared across the Action Palette (`:`),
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

/// Authoritative catalog of static Cadence commands consumed by the Action Palette (`:`).
pub(crate) const COMMANDS: &[CommandSpec] = &[
    // Sound & Sample Processing
    cmd(
        "sound.reload_presets",
        "SOUND",
        "Reload External Presets",
        "Rescan configured preset directories and filter groove banks",
        "reload rescan refresh external presets catalog grooves",
        "P: R / gf Import: R",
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
        "B / gS / Ctrl+Shift+b",
        StaticPaletteOp::BrowseSamples,
    ),
    cmd(
        "sample.auto_slice",
        "SOUND",
        "Auto-Slice Sample Transients",
        "Detect percussive onsets and place slice markers in Sample deck",
        "slice auto transient onset detect chop drum break beat",
        "Sample e: d",
        StaticPaletteOp::SampleAutoSlice,
    ),
    cmd(
        "sample.grid_slice",
        "SOUND",
        "Grid-Slice Sample Regions",
        "Divide cropped sample into equal zero-crossing-snapped slices",
        "slice grid equal divisions chop loop sample",
        "Sample e: D",
        StaticPaletteOp::SampleGridSlice,
    ),
    cmd(
        "sample.slice_to_kit",
        "SOUND",
        "Slice Sample to Rack Kit",
        "Convert slice markers into a chromatic multi-zone Rack Kit (+ optional Pattern)",
        "slice kit zones drum pads chop convert pattern",
        "Sample: K",
        StaticPaletteOp::SampleSliceToKit,
    ),
    cmd(
        "sample.write_riff_meta",
        "SOUND",
        "Write Sample RIFF Cue/Loop Metadata",
        "Losslessly save slice cues and loop bounds into source WAV file",
        "sample riff cue labl smpl inst write save metadata wav",
        "Sample: W",
        StaticPaletteOp::SampleWriteRiffMeta,
    ),
    cmd(
        "sample.trim",
        "SOUND",
        "Trim Sample Crop to New WAV",
        "Write cropped sample region into a new portable WAV in samples/ (undoable)",
        "sample trim crop cut export wav offline edit",
        "Sample: T",
        StaticPaletteOp::SampleProcess(SampleEditOp::Trim),
    ),
    cmd(
        "sample.normalize",
        "SOUND",
        "Normalize Sample Peak (-0.5 dBFS)",
        "Stereo-linked peak normalization into a new portable WAV in samples/",
        "sample normalize norm gain loud peak wav offline edit",
        "Sample: N",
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
        "Sample: E",
        StaticPaletteOp::SampleProcess(SampleEditOp::Reverse),
    ),
    cmd(
        "sample.fade_in",
        "SOUND",
        "Fade In Sample",
        "Apply raised-cosine (Hann) fade-in to active crop into a new portable WAV",
        "sample fade in ramp attack smooth wav offline edit",
        "Sample: E",
        StaticPaletteOp::SampleProcess(SampleEditOp::FadeIn { duration_ms: None }),
    ),
    cmd(
        "sample.fade_out",
        "SOUND",
        "Fade Out Sample",
        "Apply raised-cosine (Hann) fade-out to active crop into a new portable WAV",
        "sample fade out tail decay smooth wav offline edit",
        "Sample: E",
        StaticPaletteOp::SampleProcess(SampleEditOp::FadeOut { duration_ms: None }),
    ),
    cmd(
        "workflow.instrument",
        "SOUND",
        "New Instrument",
        "Create unified Rack instrument (Synth, Sampler, Kit, or Modular)",
        "new create instrument rack synth sampler kit modular",
        "ni",
        StaticPaletteOp::Workflow(WorkflowKind::Instrument),
    ),
    // Transport & Recording
    cmd(
        "transport.stop",
        "TRANSPORT",
        "Stop & Return to Start",
        "Stop transport and reset playhead to bar 1",
        "stop reset home rewind",
        "ts / Home",
        StaticPaletteOp::Stop,
    ),
    cmd(
        "transport.discard_take",
        "TRANSPORT",
        "Discard Active Take",
        "Clear current unsaved performance take",
        "discard take delete clear",
        "gt X",
        StaticPaletteOp::DiscardTake,
    ),
    cmd(
        "transport.toggle_loop",
        "TRANSPORT",
        "Toggle Loop Region",
        "Enable or disable song loop",
        "loop cycle repeat",
        "\\",
        StaticPaletteOp::ToggleLoop,
    ),
    cmd(
        "transport.toggle_follow",
        "TRANSPORT",
        "Toggle Follow Playhead",
        "Auto-scroll workspace with playback",
        "follow playhead scroll",
        "tf",
        StaticPaletteOp::ToggleFollow,
    ),
    cmd(
        "transport.bounce",
        "TRANSPORT",
        "Bounce Selection to Audio Sample",
        "Render selection offline into a Sampler instrument",
        "bounce resample wav freeze audio",
        "tb",
        StaticPaletteOp::BounceSelection,
    ),
    cmd(
        "transport.record_toggle",
        "TRANSPORT",
        "Record Audio Input (Toggle Arm / Stop)",
        "Arm quantized audio input capture or stop & save 24-bit WAV",
        "record rec audio mic input sample capture",
        "ta",
        StaticPaletteOp::ToggleAudioRecord,
    ),
    cmd(
        "transport.record_dialog",
        "TRANSPORT",
        "Record Audio Input Dialog",
        "Configure mode (quantized/count-in/free), bars, target, and name",
        "record rec audio dialog zone bars countin free",
        "tA",
        StaticPaletteOp::OpenRecordDialog,
    ),
    cmd(
        "transport.input_monitor",
        "TRANSPORT",
        "Cycle Audio Input Monitor (Off / Auto / On)",
        "Toggle live software input monitoring in the audio engine",
        "monitor input mic audio live listen",
        "ti",
        StaticPaletteOp::CycleInputMonitor,
    ),
    cmd(
        "transport.cue_bar",
        "TRANSPORT",
        "Cue Playback to Bar…",
        "Jump or cue transport playback directly to a 1-based bar number",
        "cue bar jump goto playhead transport",
        "tg",
        StaticPaletteOp::CueBar,
    ),
    // Authoring & Material Algebra
    cmd(
        "author.new_node",
        "AUTHOR",
        "New Node",
        "Create Notes, Rhythm, Values, or Euclidean material node",
        "new create node pattern notes rhythm values euclid",
        "n",
        StaticPaletteOp::CreateNode,
    ),
    cmd(
        "author.derive_node",
        "AUTHOR",
        "Derive Node",
        "Create derived node from existing material",
        "derive transform node pattern transpose mask arp swing velocity control",
        "d",
        StaticPaletteOp::DeriveNode,
    ),
    cmd(
        "author.wrap_transform",
        "AUTHOR",
        "Wrap / Add Transform",
        "Insert a non-destructive transform onto the active Arrange, Bank, Lane, or Pattern chain",
        "wrap add transform chain derive transpose shift swing mask arp chance rangefold velocity control arrange bank pattern",
        "e: w / d",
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
        "b",
        StaticPaletteOp::ToggleTransformBypass,
    ),
    cmd(
        "author.vary_node",
        "AUTHOR",
        "Vary Node",
        "Create a Variation following the base node (untouched steps keep following base)",
        "vary variation node derive sparse override follow base",
        "Palette",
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
        "nl",
        StaticPaletteOp::Workflow(WorkflowKind::Lane),
    ),
    cmd(
        "workflow.place",
        "AUTHOR",
        "Place Node on Arrangement",
        "Schedule a node onto a lane",
        "place node pattern arrangement clip",
        "no",
        StaticPaletteOp::Workflow(WorkflowKind::Place),
    ),
    cmd(
        "workflow.placed_lane",
        "AUTHOR",
        "New Placed Lane",
        "Create Node, Instrument, Lane, and Arrangement placement in one workflow",
        "new placed lane quick create track clip arrangement",
        "np",
        StaticPaletteOp::Workflow(WorkflowKind::PlacedLane),
    ),
    cmd(
        "author.rename_node",
        "AUTHOR",
        "Rename Node",
        "Edit the selected node's name and metadata",
        "rename edit node pattern material",
        "gp: r",
        StaticPaletteOp::RenameNode,
    ),
    cmd(
        "author.rename_lane",
        "AUTHOR",
        "Rename Lane",
        "Rename the selected arrangement lane",
        "rename lane track",
        "ga: r",
        StaticPaletteOp::RenameLane,
    ),
    cmd(
        "workflow.section",
        "AUTHOR",
        "New Section",
        "Define a named musical section",
        "new section marker verse chorus drop",
        "nt",
        StaticPaletteOp::Workflow(WorkflowKind::Section),
    ),
    cmd(
        "create.fork_node",
        "CREATE",
        "Fork Selected Node",
        "Duplicate the selected node into an independent copy keeping its upstream inputs",
        "fork node pattern clone duplicate material",
        "f (Pattern)",
        StaticPaletteOp::ForkNode,
    ),
    cmd(
        "create.freeze_node",
        "CREATE",
        "Freeze Node to Literal…",
        "Bake a derived, Variation, Euclidean, or Seeded node into editable steps",
        "freeze bake flatten literal node pattern",
        "F (Pattern)",
        StaticPaletteOp::FreezeNode,
    ),
    cmd(
        "create.delete_node",
        "CREATE",
        "Delete Selected Node…",
        "Remove the selected node with dependency confirmation",
        "delete remove node pattern material",
        "X (Material)",
        StaticPaletteOp::DeleteNode,
    ),
    // Mixer, Routing & Filter Grooves
    cmd(
        "mixer.rename_effect",
        "MIXER",
        "Rename Effect",
        "Rename the focused or active insert effect device",
        "rename effect fx insert",
        "FX: r",
        StaticPaletteOp::RenameEffect,
    ),
    cmd(
        "workflow.channel",
        "MIXER",
        "New Mixer Channel",
        "Add an Audio, Group, or Return channel",
        "new channel bus group return",
        "nc",
        StaticPaletteOp::Workflow(WorkflowKind::Channel),
    ),
    cmd(
        "fx.fork_groove",
        "FX",
        "Fork Filter Groove to Pattern",
        "Extract active Filter groove into an editable project Pattern",
        "fork filter groove pattern extract edit values",
        "f",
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
        "P: o",
        StaticPaletteOp::LoadFilterGrooveBank,
    ),
    cmd(
        "workflow.send",
        "MIXER",
        "Add Channel Send",
        "Route an audio/group channel to a Return bus",
        "send return aux reverb delay bus",
        "nw",
        StaticPaletteOp::Workflow(WorkflowKind::Send),
    ),
    cmd(
        "workflow.duck",
        "MIXER",
        "Add Sidechain Duck",
        "Configure lane-triggered sidechain ducking",
        "duck sidechain pump kick lane",
        "nu",
        StaticPaletteOp::Workflow(WorkflowKind::Duck),
    ),
    cmd(
        "workflow.modulation",
        "MIXER",
        "Add Global Modulation",
        "Automate any Rack, FX, mixer, macro, or score parameter",
        "mod modulation automation curve node lane section song",
        "ny",
        StaticPaletteOp::Workflow(WorkflowKind::Modulation),
    ),
    cmd(
        "mixer.clear_meters",
        "MIXER",
        "Clear Clipped Meters",
        "Clear peak and clip holds across all channels and Master",
        "clear clips meters peak hold hot reset mixer output",
        "C / tC",
        StaticPaletteOp::ClearMeters,
    ),
    // Decks & Layouts
    cmd(
        "deck.arrange",
        "DECK",
        "Open Arrange Deck",
        "Focus workspace deck",
        "deck arrange timeline song",
        "ga / Ctrl+a",
        StaticPaletteOp::GoDeck(DeckKind::Arrange),
    ),
    cmd(
        "deck.bank",
        "DECK",
        "Open Bank Launchpad",
        "Focus workspace deck",
        "deck bank clips launchpad material",
        "gb / Ctrl+b",
        StaticPaletteOp::GoDeck(DeckKind::Bank),
    ),
    cmd(
        "deck.pattern",
        "DECK",
        "Open Pattern Deck",
        "Focus workspace deck",
        "deck pattern piano roll notes values",
        "gp / Ctrl+p",
        StaticPaletteOp::GoDeck(DeckKind::Pattern),
    ),
    cmd(
        "deck.sample",
        "DECK",
        "Open Sample / Waveform Deck",
        "Focus workspace deck",
        "deck sample waveform slice chop cue riff loop crop",
        "gw",
        StaticPaletteOp::GoDeck(DeckKind::Sample),
    ),
    cmd(
        "deck.mixer",
        "DECK",
        "Open Mixer Deck",
        "Focus workspace deck",
        "deck mixer console faders strips",
        "gm / Ctrl+m",
        StaticPaletteOp::GoDeck(DeckKind::Mixer),
    ),
    cmd(
        "deck.take",
        "DECK",
        "Open Take Deck",
        "Focus workspace deck",
        "deck take performance recording",
        "gt / Ctrl+t",
        StaticPaletteOp::GoDeck(DeckKind::Take),
    ),
    cmd(
        "deck.graph",
        "DECK",
        "Open Signal Graph",
        "Focus workspace deck",
        "deck graph routing cables modular",
        "gG / Ctrl+g",
        StaticPaletteOp::GoDeck(DeckKind::Graph),
    ),
    cmd(
        "deck.macros",
        "DECK",
        "Open Macros Deck",
        "Focus workspace deck",
        "deck macros dials m1 m8",
        "gk / Ctrl+k",
        StaticPaletteOp::GoDeck(DeckKind::Macros),
    ),
    cmd(
        "deck.devices_audio",
        "DECK",
        "Devices · Audio",
        "Configure audio output, input, sample rate, buffer size & engine health",
        "deck devices audio interface output input cue sample rate buffer latency health cpu xruns",
        "gd / Ctrl+d",
        StaticPaletteOp::GoDevices(DevicesTab::Audio),
    ),
    cmd(
        "deck.devices_midi",
        "DECK",
        "Open MIDI Deck",
        "Focus Devices · MIDI controller deck",
        "deck devices midi controller learn cc ports profile",
        "gd / Ctrl+d",
        StaticPaletteOp::GoDevices(DevicesTab::Midi),
    ),
    cmd(
        "audio.panic",
        "AUDIO",
        "Audio Panic (Silence All)",
        "Immediately silence ringing voices & FX tails and clear overload latch",
        "audio panic silence all notes off reset overload stop tails",
        "Ctrl+d → Panic",
        StaticPaletteOp::AudioPanic,
    ),
    cmd(
        "audio.restart",
        "AUDIO",
        "Restart Audio Engine",
        "Reopen the active hardware audio stream with current device settings",
        "audio restart engine stream recover device interface",
        "Ctrl+d → Restart",
        StaticPaletteOp::RestartAudio,
    ),
    cmd(
        "audio.rescan",
        "AUDIO",
        "Rescan Audio & MIDI Devices",
        "Re-enumerate hot-plugged OS audio interfaces and MIDI ports",
        "audio midi rescan devices ports refresh hotplug",
        "Ctrl+d: r",
        StaticPaletteOp::RescanAudio,
    ),
    cmd(
        "deck.output_monitor",
        "DECK",
        "Toggle Output Monitor Scope",
        "Show or hide final output waveform & peak meters",
        "output monitor scope meter",
        "go / Ctrl+o",
        StaticPaletteOp::ToggleOutputMonitor,
    ),
    cmd(
        "layout.preset_1",
        "LAYOUT",
        "Layout: Compose",
        "Arrange + Pattern",
        "layout workspace preset Layout: Compose",
        "z1",
        StaticPaletteOp::LayoutPreset(1),
    ),
    cmd(
        "layout.preset_2",
        "LAYOUT",
        "Layout: Perform",
        "Arrange + Bank + Output",
        "layout workspace preset Layout: Perform",
        "z2",
        StaticPaletteOp::LayoutPreset(2),
    ),
    cmd(
        "layout.preset_3",
        "LAYOUT",
        "Layout: Sound Design",
        "Pattern + Instrument + Output",
        "layout workspace preset Layout: Sound Design",
        "z3",
        StaticPaletteOp::LayoutPreset(3),
    ),
    cmd(
        "layout.preset_4",
        "LAYOUT",
        "Layout: Mix",
        "Arrange + Mixer + Output",
        "layout workspace preset Layout: Mix",
        "z4",
        StaticPaletteOp::LayoutPreset(4),
    ),
    cmd(
        "layout.zoom_deck",
        "LAYOUT",
        "Toggle Zoom Focused Deck",
        "Expand or restore active deck full-screen",
        "zoom fullscreen maximize deck",
        "zz",
        StaticPaletteOp::ToggleZoom,
    ),
    cmd(
        "layout.zoom_in",
        "LAYOUT",
        "Zoom Timeline In",
        "Zoom in horizontal bars/steps in Arrange or Pattern",
        "zoom in timeline bars steps arrange pattern overview roll",
        "z= / Ctrl+=",
        StaticPaletteOp::ZoomViewIn,
    ),
    cmd(
        "layout.zoom_out",
        "LAYOUT",
        "Zoom Timeline Out",
        "Zoom out horizontal bars/steps in Arrange or Pattern",
        "zoom out timeline bars steps arrange pattern overview roll",
        "z- / Ctrl+-",
        StaticPaletteOp::ZoomViewOut,
    ),
    cmd(
        "layout.zoom_reset",
        "LAYOUT",
        "Reset Timeline Zoom (100%)",
        "Reset Arrange or Pattern horizontal zoom back to 100%",
        "zoom reset default 100 timeline arrange pattern",
        "z0 / Ctrl+0",
        StaticPaletteOp::ZoomViewReset,
    ),
    // Files, Live Overrides, Themes & App
    cmd(
        "file.new_project",
        "FILE",
        "New Blank Project",
        "Create an empty Cadence project using Settings defaults",
        "new blank empty project start fresh",
        "gf → NEW",
        StaticPaletteOp::NewProject,
    ),
    cmd(
        "file.hub_quick",
        "FILE",
        "Open File Hub (Quick Open / Recent)",
        "Start a blank project or open recent projects, examples, and takes",
        "file hub open project load recent examples quick takes",
        "gf / Ctrl+Shift+o",
        StaticPaletteOp::OpenFileHub(FileHubTab::Quick),
    ),
    cmd(
        "file.hub_browse",
        "FILE",
        "Browse Files & Folders",
        "Navigate directories, portable bundles, projects, and external songs on disk",
        "browse files folders directory filesystem open bundle",
        "gf → 2 Browse",
        StaticPaletteOp::OpenFileHub(FileHubTab::Browse),
    ),
    cmd(
        "file.hub_import",
        "FILE",
        "Import… (.rbs / Preset / MIDI / Take)",
        "Open File Hub Import tab for ReBirth .rbs, Instrument Presets, MIDI Profiles, or Takes",
        "import rbs preset midi profile take file hub",
        "gf → 4 Import",
        StaticPaletteOp::OpenFileHub(FileHubTab::Import),
    ),
    cmd(
        "file.hub_save",
        "FILE",
        "Save Project / Save As / Bundle",
        "Save project, portable bundle, preset, or MIDI profile",
        "save as bundle write project",
        "Ctrl+Shift+s",
        StaticPaletteOp::OpenFileHub(FileHubTab::Save),
    ),
    cmd(
        "file.save_midi_profile",
        "FILE",
        "Save Active MIDI Profile",
        "Export active controller profile and user MIDI Learn mappings to .midi.json",
        "save export midi profile custom controller json",
        "gd MIDI: Ctrl+Shift+s",
        StaticPaletteOp::SaveMidiProfileHub,
    ),
    cmd(
        "file.load_midi_profile",
        "FILE",
        "Load Custom MIDI Profile",
        "Import a custom .midi.json controller profile via File Hub",
        "load import midi profile custom controller json",
        "gd: Profile Enter",
        StaticPaletteOp::LoadMidiProfileHub,
    ),
    cmd(
        "file.hub_export",
        "FILE",
        "Export WAV / Stems",
        "Render 16-bit PCM master WAV and per-channel stems",
        "export wav stems render audio mixdown 16-bit pcm",
        "Ctrl+Shift+e",
        StaticPaletteOp::OpenFileHub(FileHubTab::Export),
    ),
    cmd(
        "live.keep_focused",
        "LIVE",
        "Keep Focused Live Override",
        "Commit the focused lane's live override (or Take selection) into the arrangement",
        "keep commit override focused lane live",
        "Alt+c",
        StaticPaletteOp::KeepFocusedOverride,
    ),
    cmd(
        "live.keep_all",
        "LIVE",
        "Keep All Live Overrides",
        "Atomically commit all active live lane overrides into the arrangement",
        "keep all commit overrides live arrangement",
        "Alt+C",
        StaticPaletteOp::KeepAllOverrides,
    ),
    cmd(
        "live.release_focused",
        "LIVE",
        "Release Focused Lane Override",
        "Release the focused lane back to the authored arrangement",
        "release focused lane override live",
        "Alt+x",
        StaticPaletteOp::ReleaseFocusedLane,
    ),
    cmd(
        "live.release_all",
        "LIVE",
        "Release All Lane Overrides",
        "Release every live lane override back to the authored arrangement",
        "release all lanes overrides live",
        "Alt+X",
        StaticPaletteOp::ReleaseAllLanes,
    ),
    cmd(
        "live.cancel_pending",
        "LIVE",
        "Cancel All Pending Live Changes",
        "Cancel every queued lane launch, release, flag, or section jump",
        "cancel pending live queue clear all",
        "tX",
        StaticPaletteOp::CancelAllPending,
    ),
    cmd(
        "app.inspect",
        "APP",
        "Inspect Node Dependencies",
        "View full node dependency graph, consumers, and provenance",
        "inspect dependencies consumers material graph node pattern",
        "I (Pattern)",
        StaticPaletteOp::OpenInspect,
    ),
    cmd(
        "app.settings",
        "APP",
        "Settings & Live Timing",
        "Configure theme, hints, default scale, sample/preset dirs, take arming",
        "settings preferences config directories",
        "g, / Ctrl+,",
        StaticPaletteOp::OpenSettings,
    ),
    cmd(
        "theme.cadence_dark",
        "THEME",
        "Theme: Cadence Dark",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Cadence Dark",
        "g,",
        StaticPaletteOp::SetTheme(ThemeId::CadenceDark),
    ),
    cmd(
        "theme.midnight_neon",
        "THEME",
        "Theme: Midnight Neon",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Midnight Neon",
        "g,",
        StaticPaletteOp::SetTheme(ThemeId::MidnightNeon),
    ),
    cmd(
        "theme.studio_light",
        "THEME",
        "Theme: Studio Light",
        "Switch UI color theme immediately",
        "theme appearance color dark light neon Studio Light",
        "g,",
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
        "Ctrl+c",
        StaticPaletteOp::Quit,
    ),
    cmd(
        "edit.undo",
        "EDIT",
        "Undo Last Change",
        "Step backward in undo history",
        "undo revert",
        "u / Ctrl+z",
        StaticPaletteOp::Undo,
    ),
    cmd(
        "edit.redo",
        "EDIT",
        "Redo Change",
        "Step forward in redo history",
        "redo",
        "U / Ctrl+Shift+z",
        StaticPaletteOp::Redo,
    ),
];

/// Authoritative `?` Help catalog covering keyboard grammar, Capsule Radials, 3-button mouse,
/// `0ms` Marking-Menu rays, `Shift+Wheel` 1D horizontal scroll, and `Cmd/Ctrl+Wheel`/`Alt+Wheel`/`Pinch` zoom.
pub const HELP_ENTRIES: &[HelpEntry] = &[
    // Navigate & Workspace
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "DECKS",
        keys: "ga/Ctrl+a · gb/Ctrl+b · gp/Ctrl+p · gw · gm/Ctrl+m · gi/Ctrl+i · gk/Ctrl+k · gt/Ctrl+t · gG/Ctrl+g · gd/Ctrl+d · go/Ctrl+o",
        summary: "Jump directly to Arrange · Bank · Pattern · Sample/Wave · Mixer · Instrument · Macros · Take · Signal Graph · Devices · Output",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "PALETTE",
        keys: ": · Ctrl+Shift+p · ↑/↓ · Tab · Enter · Esc",
        summary: "Fuzzy Action Palette: search any action, deck, workflow, FX, section, node, lane, channel, macro or modulation",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "CAPSULE RADIAL",
        keys: "; · Right-Click · j/k · <tag>/Enter · h/l H/L · 0 · = · ; bind · Bksp · Esc",
        summary: "Unified Capsule Radial (; and g/t/z/v leaders): live Sculpt parameter capsules + contextual Actions, 0 reset, = exact entry, ; Macro/MIDI/Curve bind sub-ring",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "MOUSE & GESTURES",
        keys: "Left-Click/Drag/Double-Click · Middle-Click e-mode · Middle-Drag pan · Right-Hold ray · Wheel · Shift+Wheel · Cmd/Ctrl+Wheel · Alt+Wheel · Pinch",
        summary: "Left-Click selects (or re-anchors open radial to uncovered sibling) · Middle-Click/3-Finger Tap toggles e mode · Right-Hold ≥18px fires 0ms marking-menu ray (160ms ▸ sub-ring, 150ms sculpt scrub) · Shift+Wheel 1D horizontal scroll · Cmd/Ctrl+Wheel & Pinch H-zoom · Alt+Wheel & Alt+Pinch V-zoom",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "MODALS",
        keys: "Ctrl+Shift+f/o/s/e/i/,/b/n/? · Ctrl+Shift+j · gj",
        summary: "File Hub · Open · Save As · Export · Song Properties · Settings (Ctrl+,) · Sample Browser · Create Menu · Help · Jam",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "LAYOUT",
        keys: "z1–z4 · zz · zp · zx · zo · Ctrl+w · Tab/Shift+Tab",
        summary: "Layout presets (Compose/Perform/Sound/Mix) · zoom full-screen · pin · close · only · window prefix · cycle focus",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "NAV",
        keys: "0/$ · G/End · PgUp/PgDn · gg/ge · Enter · Esc · Bksp · z=/z-/z0 · Ctrl+=/−/0",
        summary: "Start/end of focused list or timeline · page scroll · song start/end · follow/exact · unwind trail · zoom time",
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
        keys: "gG/Ctrl+g · hjkl · Enter · o/r · a · s/m/d · e · x/X · v",
        summary: "Interactive 5/6-column Signal Graph incl. FX nodes: open deck · route bus · add/edit/unlink Send, Mod & Duck cables · v shows the Composition Graph",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "COMPOSITION",
        keys: "gG then v · hjkl · Enter · e edit (h/l param) · d · x · r · v",
        summary: "Sources, each stage of transforms, lanes and instruments · solid cable main input, dashed side input · unnamed 1-pointer transforms fold inline · e sculpts parameters in place",
    },
    HelpEntry {
        tab: HelpTab::Navigate,
        category: "MODAL EDIT",
        keys: "NORMAL: hjkl/H/L/{/}/w/b nav · &/gl links · e EDIT (h/l H/L adjust · j/k row · J/K reorder · Bksp reset · Enter exact · Esc NORMAL) · i INSERT",
        summary: "Consistent modal grammar: NORMAL strictly navigates and runs explicit structural verbs · e (or Middle-Click) enters zero-modifier home-row EDIT · Esc returns cleanly to NORMAL",
    },
    // Compose & Edit
    HelpEntry {
        tab: HelpTab::Compose,
        category: "ARRANGE",
        keys: "hjkl · H/L · e EDIT (h/l move · j/k lane · ,/. </> resize · o scope) · d dup · vp/vo/vr · Enter · n→t · r/x/X",
        summary: "Navigate lanes/bars/sections · press e to move/resize/re-lane placements directly · Overview/Roll · open/place · edit/del Section",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "NOTES",
        keys: "h/l step · {/} bar · j/k voice · w/b note · e EDIT (j/k pitch · J/K oct · h/l gate · ,/. vel · (/)/n offset · o/O/s chord/sub/div · v/V voice · c/p/t cond/prob/ret · x/X del) · i insert · A audition",
        summary: "2D polyphonic & sub-step sculpting inside EDIT (e) · exact offset via Palette · piano/degree step entry in INSERT (i) · A audition",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "STEP INSERT",
        keys: "i · 1–8 · zsxdcvgbhnjm, · Shift · </> oct · . rest · Esc",
        summary: "Piano-keyboard step entry (preserves chord stack when editing a chord voice) · Shift accents · . rest · Esc normal",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "FORK & FREEZE",
        keys: "' (apostrophe) · f fork · F freeze · o local (Placement)",
        summary: "Arm From-Here fork (next edit forks from current bar) · fork pattern · freeze to literal · open local occurrence",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "DERIVED",
        keys: "H/L source · {/} bar · w/b event · Enter/gs open · e EDIT (h/l parameter) · r edit · F freeze",
        summary: "Cycle horizontal source chips · jump bars or active events · press e to sculpt parameters in place (swing, chance, time scale, ratchet, transpose) · freeze",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "CHAIN",
        keys: "Placement/Lane deck · d wrap · b bypass · J/K reorder · x unwrap · e EDIT (h/l param) · Enter open",
        summary: "The CHAIN rows list what a placement plays, source first · wrap transforms inline without naming · bypass, reorder, unwrap, or sculpt parameters with live preview",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "VALUES",
        keys: "h/l · {/} bar · w/b · e EDIT (j/k value · h/l slide · m Hold/Ramp · x del) · Enter exact · & consumers",
        summary: "Browse steps/breakpoints · press e to sculpt values/slide/Hold-Ramp directly · exact ValueInput · inspect Mod/Control consumers (&)",
    },
    HelpEntry {
        tab: HelpTab::Compose,
        category: "CREATE & EDIT",
        keys: "n · d · r · [N]y/p/P · @ repeat · ; radial · u/Ctrl+z · U/Ctrl+r/Ctrl+Shift+z",
        summary: "Create sources, transforms, variations, lanes & sections · wrap any transform · edit in-place · repeat last edit (@) · capsule radial (;) · undo/redo",
    },
    // Node Algebra, Context & Variations
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "VARIATION",
        keys: "Vary Node (Palette) · Detach Node · o local (Placement)",
        summary: "A Variation follows its base node and stores only changed/rested steps; Placement exceptions apply to one occurrence; Detach materializes a full copy",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "CONTEXT",
        keys: "Conductor (Song → Section → Instance) · Voice (Lane → Placement) · Follow/Own/Instance",
        summary: "Key, harmony, tempo and feel inherit from the conductor by time; transpose, dynamics and local feel come from the lane and placement",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "EUCLIDEAN",
        keys: "n→e (New Euclidean) · r edit · F freeze",
        summary: "Generate Bjorklund Euclidean rhythm (pulses, steps, rotation) via Create workflow · r edits parameters · F freezes to literal",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "HARMONY",
        keys: "d (Wrap) · follow · mask · transpose · velocity · control · from · fold",
        summary: "Follow degree curve · mask by rhythm · transpose · scale velocity · attach per-note Control curve · notes from values · octave range-fold",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "TIME & GROOVE",
        keys: "d (Wrap) · arp · swing · ratchet · time scale · shift · reverse",
        summary: "Arpeggiate held chords (up/down/up-down/random) · micro-swing · sub-step ratchets · rational time scale · rotate · mirror",
    },
    HelpEntry {
        tab: HelpTab::Algebra,
        category: "STRUCTURE",
        keys: "d (Wrap) · every · concat · stack · shape · chance · b bypass",
        summary: "Cycle alternation · sequence nodes · poly-stack · velocity/gate envelope · seeded chance · bypass any type/period-preserving transform",
    },
    // Sound & Studio FX
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "RACK PANEL",
        keys: "H/L tab · h/l module · j/k param · w/b group · e EDIT (h/l adjust · J/K pin order · Bksp reset) · a/x mod · p/&/r/o/X",
        summary: "Unified Eurorack Panel: Quick curated pins or per-module faceplate · Enter exact · a/x mod · p pin · & links · r rename · o route",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "PATCHBAY",
        keys: "hjkl node · w/b cable · e EDIT (h/l amt · j/k cable · Bksp reset) · c patch · C/Enter exact · x cut/del · a mod · p pin · & links",
        summary: "4-column Eurorack patchbay (SOURCES | MODULATORS | PROCESSORS | VCA / OUT) · attenuverter cables with z-1 feedback · Enter→Panel",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "RACK ZONES",
        keys: "h/l zone · j/k ctrl · w/b group · e EDIT (h/l adjust · J/K reorder · Bksp reset) · a/d/x zone · r ren · B sample · & links",
        summary: "Horizontal Zone strip + 2D Key×Velocity map + vertical Zone/Voice/Rack controls · each zone owns its modular graph · Enter exact/browse",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "PRESETS",
        keys: "P (Rack) · h/l H/L category · j/k preview · / filter · A audition · s save · R reload · Enter load · Esc restore",
        summary: "Unified Rack Preset Browser (All/Synth/Sampler/Drums/Kit/Modular + bare templates) with live non-destructive preview",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "MIXER",
        keys: "gm/Ctrl+m · h/l strip · j/k row · e EDIT (h/l adjust · J/K reorder · Bksp reset) · a add · o ch · & links · b/r/v fx · C clip",
        summary: "Strips + vertical FX/SND/OUT/DUCK stack · e enters EDIT · Enter open/exact · f/w/d fx/send/duck · m/s mute/solo · C/tC clears clip",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "STUDIO FX",
        keys: "f (Mixer/Ch) · j/k param · w/b group · e EDIT (h/l adjust · J/K reorder · Bksp reset) · r rename · v move · m bypass · & links · X del",
        summary: "8 zero-alloc native FX (EQ, Filter, Comp, Limiter, Drive, Delay, Chorus, Reverb) · live modulated values · press e to sculpt",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "FILTER GROOVES",
        keys: "P/Enter (Filter) · / filter · j/k live preview · f fork pattern · s save · o load bank",
        summary: "Browse or load any filter_grooves.json / *.grooves.json bank (up to 128 slots) with live non-destructive preview · f forks · s saves · o picks bank",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "BOUNCE",
        keys: "tb · Bounce Selection (Palette)",
        summary: "Resample lane, node, or bars into a new Sampler Rack or directly into any Rack zone's Sampler module",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "RECORD AUDIO",
        keys: "ta · tA · ti · Record Audio (Palette)",
        summary: "Arm/stop quantized 24-bit WAV audio input recording (ta), open Record dialog (tA), cycle input monitor (ti) — lands in Sampler + Arrange or Rack zone",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "SAMPLES",
        keys: "B/gS/Ctrl+Shift+b · Sample row Enter · / filter · A audition · r/R reload/rescan · Esc",
        summary: "Open Sample Browser to load WAV into active zone's Sampler module (auto-adds Sampler if needed) with RIFF smpl/inst/cue metadata",
    },
    HelpEntry {
        tab: HelpTab::SoundFx,
        category: "SAMPLE / SLICE",
        keys: "gw · W (Rack) · h/l scrub · w/b slice · =/- zoom · e EDIT ([/] crop · {/} loop · m/s/d/D · Bksp reset) · E/T/N WAV · ta rec · A play · K kit · W RIFF",
        summary: "Zoomable Waveform, Slicer & Live Input Recording Monitor deck: zero-crossing crop/loop, transient/grid slicing, offline WAV Trim/Normalize/Reverse/Fade (undoable), Slice→Rack Kit & lossless RIFF cue/labl write",
    },
    // Live Performance, Launchpad & Jam
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "TRANSPORT",
        keys: "Space · Home · \\ · [/] · tc/tp · tC · te · tr/tR · ta/tA/ti · ts · tl/tx · tf · tb · tq/tQ/tE",
        summary: "Play · stop · loop · cue · clear clips (tC) · end rule · arm take (tr) · audio rec/dialog/monitor (ta/tA/ti) · follow · bounce · LiveTiming",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "STAGING",
        keys: "S · Alt+Enter · Enter/f/S · x · u · Esc",
        summary: "Stage synchronized multi-lane launches/mutes/solos/releases (S never shadowed) · Enter/f/S fire on boundary · x discard · u pop · Esc keep/discard",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "MACROS",
        keys: "gk/Ctrl+k · h/l 1–8 slot · j/k dial/binding · e EDIT (h/l H/L dial/min/max · J/K reorder · Bksp reset) · a/r/&/v/x/X",
        summary: "1D horizontal M1–M8 strip + scrollable Bindings · e enters EDIT · Enter exact ValueInput or jump target · M MIDI learn",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "AUDIO DEV",
        keys: "gd/Ctrl+d · H/L tab · j/k row · w/b group · e EDIT (h/l cycle · Bksp reset) · Enter pick/run · r rescan · Ctrl+s",
        summary: "Audio Output/Input/Cue, Input Mode/Monitor & Latency Trim, Sample Rate & Buffer Size with ms latency, live CPU/xruns/input meters, Audio Panic & Restart",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "MIDI CTRL",
        keys: "gd/Ctrl+d · H/L tab · j/k row · w/b group · e EDIT (h/l cycle · Bksp reset) · Enter pick/learn · a add · v inv · r rescan · x/X del/clear · M/R · Ctrl+s",
        summary: "Navigable DEVICE & PROFILE (IN/OUT/Profile/Pads/Pickup) + MAPPINGS · MIDI Learn/Unlearn (M) · NOTE+CC REC (R) · save custom profiles",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "LAUNCHPAD",
        keys: "gb/Ctrl+b · v · zz · j/k lane · h/l slot · e reorder · Enter/Shift+Enter · a/r/X · A audition · x release · m/s",
        summary: "Row-oriented Launchpad (lanes=rows, launchable nodes=horizontal cards) · launch (Shift+Enter now) · add/edit phase/drop · audition · release",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "JAM MODE",
        keys: "gj · Ctrl+Shift+j · 1–0 · q–p + 1–9 · z–, · </> · Ctrl+Shift+p · Ctrl+Shift+/",
        summary: "Live keyboard HUD · jump sections · trigger lane layers · 13-key piano · shift octave · Palette & Help reachable from Jam",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "ALT LAYER",
        keys: "Alt+1–0 · Alt+q–p · Alt+m/M · Alt+s/S · Alt+x/X · Alt+c/C · Alt+Enter",
        summary: "Dedicated live performance layer in any mode: sections · lanes · mute/unmute all · solo/clear · release/all · Keep Override / Atomic Keep All · Stage",
    },
    HelpEntry {
        tab: HelpTab::LiveJam,
        category: "TAKE DECK",
        keys: "gt/Ctrl+t · tr · h/l · 0/$/G · v · Enter/Alt+c keep · Ctrl+s/Ctrl+Shift+s save · o load · x/X",
        summary: "Arm/disarm take (tr) · browse bars · visual mark range (v) · keep into arrangement · save/save as · load · clear marks · discard",
    },
    // Files, Settings & CLI
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "FILE HUB",
        keys: "gf · Ctrl+Shift+f/o/s/e · Ctrl+s save · H/L Tab 1–5 · e edit/path · / · F · Import: R",
        summary: "5-tab Hub: Quick Open · Browse · Save (+ Bundle/Preset/MIDI/Take) · Import (External Songs/Presets/Grooves/MIDI) · Export WAV/Stems",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "SONG PROPS",
        keys: "gP/Ctrl+Shift+i · j/k · w/b · e EDIT (h/l adjust · Bksp reset) · Enter exact/rename · u/U undo",
        summary: "Edit song Title, Tempo, Time Signature, Key Root, Scale (13 scales), Harmony, Feel, Length (Bars), End Rule & Live Timing cleanly on the undo stack",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "SETTINGS",
        keys: "g,/Ctrl+,/Ctrl+Shift+, · j/k · w/b · e EDIT (h/l adjust · Bksp reset) · Enter exact/toggle · a/x · F · r defaults · Ctrl+s save",
        summary: "Theme · layout · key hints · follow · auto-arm takes · default BPM/key/scale · LiveTiming · sample_dirs/preset_dirs",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "PROJECT & AUDIO",
        keys: "Ctrl+s · Ctrl+Shift+s · Ctrl+Shift+e · gf → Save/Export",
        summary: "Save project · package portable bundle + samples · render 16-bit Master WAV or per-channel Stems · inspect Sample Assets in Palette",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "EXTERNAL IMPORT",
        keys: "gf → Import (.rbs) · --import-rbs FILE.rbs",
        summary: "Clean-room import of third-party song files incl. ReBirth RB-338 v1.x & v2.0 songs (2x 303, 808, 909, PCF, Dist, Delay, Comp)",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "RENAME",
        keys: "r (on any deck) · Palette → Rename",
        summary: "Rename instrument, channel, fx, node, lane, section, module, pin, zone, or macro (all variants also available in Action Palette)",
    },
    HelpEntry {
        tab: HelpTab::FilesCli,
        category: "CLI & IO",
        keys: "--project · --import-rbs · --render · --take · --stdio",
        summary: "Launch/import song · offline WAV render · replay live take · crash recovery · JSONL API",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{
        resolve_chord_binding, resolve_go_prefix, resolve_normal_binding, resolve_transport_prefix,
        resolve_window_prefix, BindingScope, ChordContext, EditVerb, NormalScope, NormalVerb,
        OverlaySubMode, ARRANGE_VIEWS_PREFIX_BINDINGS, CHORD_BINDINGS, CONFIRM_BINDINGS,
        EDIT_BINDINGS, FILE_HUB_EXPORT_BINDINGS, FILE_HUB_SAVE_BINDINGS, GO_PREFIX_BINDINGS,
        HELP_BINDINGS, INSPECT_BINDINGS, NORMAL_BINDINGS, SETTINGS_BINDINGS, SONG_PROPS_BINDINGS,
        TRANSPORT_PREFIX_BINDINGS, TUTORIAL_BINDINGS, WINDOW_PREFIX_BINDINGS,
    };
    use crate::hints::edit_hints_for_scope;
    use crate::input::parse_key_stroke;
    use crate::KeyCode;
    use std::collections::HashSet;

    #[test]
    fn normal_and_edit_bindings_have_zero_same_specificity_collisions_in_every_scope() {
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

            let mut seen_edit: Vec<(KeyCode, u8, EditVerb)> = Vec::new();
            for b in EDIT_BINDINGS {
                if !b.scope.matches(scope) {
                    continue;
                }
                let spec = b.scope.specificity();
                if let Some(&(_, _, prev_verb)) =
                    seen_edit.iter().find(|&&(k, s, _)| k == b.key && s == spec)
                {
                    panic!(
                        "Duplicate Edit binding in scope {scope:?} at specificity {spec} for {:?}: {prev_verb:?} vs {:?}",
                        b.key, b.verb
                    );
                }
                seen_edit.push((b.key, spec, b.verb));
            }
        }
    }

    #[test]
    fn chord_overlay_and_prefix_tables_have_zero_collisions_and_unique_command_ids() {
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
            (
                "GO",
                GO_PREFIX_BINDINGS.iter().map(|b| b.key).collect::<Vec<_>>(),
            ),
            (
                "TRANSPORT",
                TRANSPORT_PREFIX_BINDINGS
                    .iter()
                    .map(|b| b.key)
                    .collect::<Vec<_>>(),
            ),
            (
                "WINDOW",
                WINDOW_PREFIX_BINDINGS
                    .iter()
                    .map(|b| b.key)
                    .collect::<Vec<_>>(),
            ),
            (
                "ARRANGE_VIEWS",
                ARRANGE_VIEWS_PREFIX_BINDINGS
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
    fn help_entries_edit_hints_and_capsule_radial_grammar_reject_keymap_drift() {
        for &scope in NormalScope::ALL {
            let e = resolve_normal_binding(scope, KeyCode::Char('e')).expect("e bound");
            assert_eq!(e.verb, NormalVerb::EnterEdit);
            let radial = resolve_normal_binding(scope, KeyCode::Char(';')).expect("; bound");
            assert_eq!(radial.verb, NormalVerb::OpenRadial);
            for ch in [',', '.', '<', '>'] {
                assert!(
                    resolve_normal_binding(scope, KeyCode::Char(ch)).is_none(),
                    "Normal mode must not bind {ch:?} in {scope:?}"
                );
            }
        }

        for scope in [NormalScope::DevicesAudio, NormalScope::DevicesMidi] {
            for (keys, desc) in edit_hints_for_scope(scope) {
                assert!(
                    !keys.contains('J') && !keys.contains('K'),
                    "Edit hint ({keys:?}, {desc:?}) in {scope:?} must not advertise no-op J/K reorder"
                );
            }
        }

        for entry in HELP_ENTRIES {
            for raw_chunk in entry.keys.split(|c: char| c.is_whitespace() || c == '·') {
                let chunk = raw_chunk.trim_matches(|c| matches!(c, '(' | ')' | ','));
                if chunk.is_empty() {
                    continue;
                }
                for tok in chunk.split('/') {
                    let tok = tok.trim();
                    if tok.is_empty() {
                        continue;
                    }
                    if tok.chars().count() == 2 {
                        let mut chars = tok.chars();
                        let prefix = chars.next().unwrap();
                        let second = chars.next().unwrap();
                        match prefix {
                            'g' if second.is_ascii_alphabetic() || second == ',' => {
                                assert!(
                                    resolve_go_prefix(KeyCode::Char(second)).is_some(),
                                    "HELP_ENTRIES[{}] advertises unbound Go prefix {tok:?}",
                                    entry.category
                                );
                            }
                            't' if second.is_ascii_alphabetic() => {
                                assert!(
                                    resolve_transport_prefix(KeyCode::Char(second)).is_some(),
                                    "HELP_ENTRIES[{}] advertises unbound Transport prefix {tok:?}",
                                    entry.category
                                );
                            }
                            'z' if matches!(
                                second,
                                'z' | 'p' | 'x' | 'o' | '=' | '-' | '0' | '1'..='4'
                            ) =>
                            {
                                assert!(
                                    resolve_window_prefix(KeyCode::Char(second)).is_some(),
                                    "HELP_ENTRIES[{}] advertises unbound Window prefix {tok:?}",
                                    entry.category
                                );
                            }
                            _ => {}
                        }
                    }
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

        // Verify Capsule Radial & 3-button mouse / Shift+Wheel / Pinch gestures are documented in Help.
        assert!(HELP_ENTRIES.iter().any(|e| e.category == "CAPSULE RADIAL"));
        let gestures = HELP_ENTRIES
            .iter()
            .find(|e| e.category == "MOUSE & GESTURES")
            .expect("MOUSE & GESTURES HelpEntry");
        assert!(gestures.keys.contains("Shift+Wheel") && gestures.keys.contains("Pinch"));
        assert!(gestures.summary.contains("150ms") && gestures.summary.contains("re-anchors"));
    }
}
