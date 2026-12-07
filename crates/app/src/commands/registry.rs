//! Compact declarative command catalog (`COMMANDS`) and surface-scoped footer hint table.

use super::{
    ActiveSurface, ClusterTrigger, CommandCategory, CommandSpec, PaletteCommand, UiCommand,
};
use crate::action::Action;
use crate::keys::KeyCode;
use crate::lens::LensKind;
use crate::radial::SheetRequest;
use crate::sheet::FilePromptKind;
use crate::starfield::MoonCorner;
use crate::view::KeyHint;

#[inline]
const fn ch(c: char) -> Option<ClusterTrigger> {
    Some(ClusterTrigger::PlainChar(c))
}

#[inline]
const fn kc(code: KeyCode) -> Option<ClusterTrigger> {
    Some(ClusterTrigger::KeyCode(code))
}

#[inline]
const fn skc(code: KeyCode) -> Option<ClusterTrigger> {
    Some(ClusterTrigger::ShiftKeyCode(code))
}

#[inline]
const fn alt(c: char) -> Option<ClusterTrigger> {
    Some(ClusterTrigger::AltChar(c))
}

#[inline]
const fn ui(cmd: UiCommand) -> Option<PaletteCommand> {
    Some(PaletteCommand::Ui(cmd))
}

#[inline]
const fn act(build: fn() -> Action) -> Option<PaletteCommand> {
    Some(PaletteCommand::Action(build))
}

macro_rules! cmd {
    (
        $id:literal, $title:literal, $cat:ident, $chord:literal, $hint:literal, $scope:literal,
        $summary:literal;
        $trig:expr, $pal:expr, [$leader:literal, $help:literal, $footer:literal]
    ) => {
        CommandSpec {
            id: $id,
            title: $title,
            category: CommandCategory::$cat,
            chord: $chord,
            short_hint: $hint,
            scope: $scope,
            summary: $summary,
            cluster_trigger: $trig,
            palette: $pal,
            is_global_leader: $leader,
            show_in_help: $help,
            show_in_cluster_footer: $footer,
        }
    };
}

/// Authoritative declarative command & binding catalog across all 7 categories.
pub const COMMANDS: &[CommandSpec] = &[
    cmd!(
        "starfield.roam", "Roam Starfield Neighbors", Navigation, "hjkl", "Roam", "Map / Lens",
        "Roam 2D causal Starfield neighbors or move active Lens cursor";
        None, None, [false, true, true]
    ),
    cmd!(
        "starfield.commit_dir", "Step & Commit Center", Navigation, "HJKL", "Step", "Map",
        "Step in compass direction and immediately promote node to Hero";
        None, None, [false, true, false]
    ),
    cmd!(
        "starfield.commit_or_dive", "Promote Neighbor / Dive Lens", Navigation, "Enter", "Promote/Dive", "Map",
        "Promote focused neighbor to Hero; unfold folded Group or dive into Hero Lens";
        kc(KeyCode::Enter), ui(UiCommand::CommitOrDiveLens), [false, true, true]
    ),
    cmd!(
        "starfield.promote_and_dive", "Promote Focused Node & Dive Lens", Navigation, "Shift+Enter", "Dive", "Map",
        "Promote focused neighbor directly to Hero and immediately enter its Full-Stage Lens";
        skc(KeyCode::Enter), ui(UiCommand::PromoteAndDiveLens), [false, true, false]
    ),
    cmd!(
        "starfield.snap_center", "Snap Focus to Hero / Clear Cord", Navigation, "Esc", "Center", "Map / Lens",
        "Snap roaming cursor back to active Hero, clear held cord, or exit sub-mode/Lens";
        kc(KeyCode::Esc), ui(UiCommand::SnapFocusToCenter), [false, true, false]
    ),
    cmd!(
        "starfield.history_back", "Navigation History Back", Navigation, "Backspace", "Back", "Map / Lens / Radial",
        "Pop Lens stack or navigation history; reset active petal to default in Radial";
        kc(KeyCode::Backspace), ui(UiCommand::PopHistory), [false, true, false]
    ),
    cmd!(
        "workspace.cycle_moon_next", "Cycle Corner Moons", Navigation, "Tab", "Moon", "Map / Lens / Jam",
        "Cycle focus forward across the three persistent Corner Moons (TR, BL, BR)";
        kc(KeyCode::Tab), ui(UiCommand::CycleMoon(false)), [false, true, false]
    ),
    cmd!(
        "workspace.cycle_moon_prev", "Previous Corner Moon", Navigation, "Shift+Tab", "Prev Moon", "Map / Lens",
        "Cycle focus backward across the three persistent Corner Moons";
        kc(KeyCode::BackTab), ui(UiCommand::CycleMoon(true)), [false, true, false]
    ),
    cmd!(
        "moon.focus_tr", "Focus Top-Right Tonnetz Moon", Navigation, "Alt+1", "TR Moon", "Global",
        "Focus Top-Right Harmony, Scale & Neo-Riemannian Tonnetz Corner Moon";
        alt('1'), ui(UiCommand::FocusMoon(MoonCorner::TopRight)), [false, true, false]
    ),
    cmd!(
        "moon.focus_bl", "Focus Bottom-Left Voice Moon", Navigation, "Alt+2", "BL Moon", "Global",
        "Focus Bottom-Left Auto-Follow Downstream Voice Corner Moon";
        alt('2'), ui(UiCommand::FocusMoon(MoonCorner::BottomLeft)), [false, true, false]
    ),
    cmd!(
        "moon.focus_br", "Focus Bottom-Right Macros Moon", Navigation, "Alt+3", "BR Moon", "Global",
        "Focus Bottom-Right Macros & User-Pinned Parameters Corner Moon";
        alt('3'), ui(UiCommand::FocusMoon(MoonCorner::BottomRight)), [false, true, false]
    ),
    cmd!(
        "starfield.flash", "Flash Jump", Navigation, "f", "Flash", "Map / Lens",
        "Flash Jump across Starfield (1-char & 2-char SafeTag pills) or active Lens handles";
        ch('f'), ui(UiCommand::OpenFlashRadial), [true, true, true]
    ),
    cmd!(
        "starfield.flash_two_hop", "Flash Jump (2-Hop Neighborhood)", Navigation, "ff", "Flash 2-Hop", "Map",
        "Expand Starfield Flash Jump with 2-hop neighborhood priority";
        None, ui(UiCommand::OpenFlashTwoHop), [false, true, false]
    ),
    cmd!(
        "nav.jump_master", "Jump to Master Bus", Navigation, "", "Master", "Map",
        "Promote the Master output bus to Hero on the Starfield";
        None, ui(UiCommand::JumpToMaster), [false, false, false]
    ),
    cmd!(
        "nav.jump_start_section", "Jump to Start Section", Navigation, "", "Start Sec", "Map",
        "Promote the project's start Section to Hero on the Starfield";
        None, ui(UiCommand::JumpToStartSection), [false, false, false]
    ),
    cmd!(
        "nav.jump_next_section", "Jump to Next Section", Navigation, "", "Next Sec", "Map",
        "Commit and focus the next Section in the project";
        None, ui(UiCommand::JumpNextSection), [false, false, false]
    ),
    cmd!(
        "nav.jump_prev_section", "Jump to Previous Section", Navigation, "", "Prev Sec", "Map",
        "Commit and focus the previous Section in the project";
        None, ui(UiCommand::JumpPrevSection), [false, false, false]
    ),
    cmd!(
        "starfield.cycle_sibling_prev", "Previous Sibling", Navigation, "[", "Prev Sib", "Map",
        "Cycle stationary focus cursor to the previous sibling in the 1-hop ring or rank";
        ch('['), ui(UiCommand::CycleSibling(-1)), [false, true, false]
    ),
    cmd!(
        "starfield.cycle_sibling_next", "Next Sibling", Navigation, "]", "Next Sib", "Map",
        "Cycle stationary focus cursor to the next sibling in the 1-hop ring or rank";
        ch(']'), ui(UiCommand::CycleSibling(1)), [false, true, false]
    ),
    cmd!(
        "starfield.zoom_fit", "Starfield Zoom Fit", Navigation, "0 / g 0", "Fit", "Map",
        "Fit entire causal Starfield into viewport (g 0 exits Lens first)";
        ch('0'), ui(UiCommand::ZoomFit), [false, true, false]
    ),
    cmd!(
        "starfield.zoom_one_to_one", "Starfield Zoom 1.00×", Navigation, "1 / g 1", "1:1", "Map",
        "Reset Starfield camera zoom to 1.00× (g 1 exits Lens first)";
        ch('1'), ui(UiCommand::ZoomOneToOne), [false, true, false]
    ),
    cmd!(
        "starfield.zoom_out", "Starfield Zoom Out", Navigation, "-", "Zoom -", "Map",
        "Step continuous Starfield zoom outward";
        ch('-'), ui(UiCommand::ZoomStep(-1)), [false, true, false]
    ),
    cmd!(
        "starfield.zoom_in", "Starfield Zoom In", Navigation, "=", "Zoom +", "Map",
        "Step continuous Starfield zoom inward";
        ch('='), ui(UiCommand::ZoomStep(1)), [false, true, false]
    ),
    cmd!(
        "starfield.center_camera", "Center Starfield Camera", Navigation, "Home", "Center", "Map",
        "Re-center Starfield camera pan on active Living Hero";
        kc(KeyCode::Home), ui(UiCommand::CenterCamera), [false, true, false]
    ),
    cmd!(
        "starfield.sculpt", "Sculpt Focused Parameters", Editing, "e", "Sculpt", "Node / Note / Slice",
        "Open Sculpt Radial Halo (= exact value, W bind modulation, Backspace reset)";
        ch('e'), ui(UiCommand::OpenSculptRadial), [false, true, true]
    ),
    cmd!(
        "starfield.wire", "Sculpt / Connect Wire", Editing, "w", "Wire", "Neighbor / Hero",
        "Wire Sculptor at Bezier midpoint on neighbor; connect existing node on Hero";
        ch('w'), ui(UiCommand::OpenWireRadial), [false, true, true]
    ),
    cmd!(
        "starfield.mute", "Toggle Mute / Bypass", Editing, "m", "Mute", "Focused Node",
        "Toggle Mute / Bypass on focused node or folded group";
        ch('m'), ui(UiCommand::ToggleFocusedMute), [false, true, false]
    ),
    cmd!(
        "starfield.solo", "Toggle Solo", Editing, "s", "Solo", "Focused Node",
        "Toggle Solo on focused node or folded group";
        ch('s'), ui(UiCommand::ToggleFocusedSolo), [false, true, false]
    ),
    cmd!(
        "editing.rename_node", "Rename Focused Node / Group", Editing, "", "Rename", "Focused Node",
        "Open inline rename prompt for the focused node or folded group";
        None, ui(UiCommand::RenameFocusedNode), [false, false, false]
    ),
    cmd!(
        "editing.delete_node", "Delete Focused Node (No Heal)", Editing, "", "Delete", "Focused Node",
        "Delete focused node and prune all incident wires without healing";
        None, ui(UiCommand::DeleteFocusedNode), [false, false, false]
    ),
    cmd!(
        "session.undo", "Undo", Editing, "u", "Undo", "Global",
        "Undo last edit";
        ch('u'), act(|| Action::Undo), [true, true, false]
    ),
    cmd!(
        "session.redo", "Redo", Editing, "U", "Redo", "Global",
        "Redo undone edit";
        ch('U'), act(|| Action::Redo), [true, true, false]
    ),
    cmd!(
        "editing.keep_live_values", "Commit Live Overrides to Project", Editing, "", "Keep Live", "Performance",
        "Write all active temporary live parameter overrides permanently into the graph";
        None, act(|| Action::KeepLiveValues), [false, false, false]
    ),
    cmd!(
        "editing.release_live_values", "Release Live Overrides", Editing, "", "Release Live", "Performance",
        "Discard all temporary live parameter overrides and revert to authored values";
        None, act(|| Action::ReleaseLiveValues), [false, false, false]
    ),
    cmd!(
        "editing.clear_all_solos", "Clear All Solos", Editing, "", "Unsolo All", "Graph",
        "Disable solo across every node in the project";
        None, ui(UiCommand::ClearAllSolos), [false, false, false]
    ),
    cmd!(
        "editing.unmute_all", "Unmute All Nodes", Editing, "", "Unmute All", "Graph",
        "Clear mute/bypass across every node in the project";
        None, ui(UiCommand::UnmuteAllNodes), [false, false, false]
    ),
    cmd!(
        "starfield.attach", "Attach Node in Sector", Topology, "a", "Attach", "Map",
        "Arm sector attach (a + h/j/k/l) to create & wire generator, Split, DSP, or modulator";
        ch('a'), ui(UiCommand::ArmAttachSector), [false, true, true]
    ),
    cmd!(
        "starfield.splice", "Splice Node Inline", Topology, "i", "Splice", "Wire / Node",
        "Splice a domain-valid node inline onto the active wire and sculpt it";
        ch('i'), ui(UiCommand::OpenSpliceRadial), [false, true, false]
    ),
    cmd!(
        "starfield.group", "Group & Pins Radial", Topology, "z", "Group", "Global",
        "Group & Pins Radial: [z] Fold, [p] Poly(8), [g] Visual, [b] Pin Moon, [n] Pin Ring, [u] Unwrap";
        ch('z'), ui(UiCommand::OpenGroupRadial), [true, true, true]
    ),
    cmd!(
        "topology.group_fold", "Fold / Unfold Active Group", Topology, "zz", "Fold", "Map",
        "Toggle folded state on the focused or Hero Group container";
        None, ui(UiCommand::GroupToggleFold), [false, true, false]
    ),
    cmd!(
        "topology.wrap_poly", "Wrap into Poly(8) Group", Topology, "zp", "Wrap Poly", "Map",
        "Wrap focused voice signal chain into an 8-voice polyphonic Group";
        None, ui(UiCommand::GroupWrapPoly), [false, true, false]
    ),
    cmd!(
        "topology.wrap_visual", "Wrap into Visual Group", Topology, "zg", "Wrap Group", "Map",
        "Wrap Hero and focused neighbor into a collapsible Visual Group";
        None, ui(UiCommand::GroupWrapVisual), [false, true, false]
    ),
    cmd!(
        "topology.unwrap_group", "Unwrap Active Group", Topology, "zu", "Unwrap", "Map",
        "Dissolve the active Group container while keeping member nodes intact";
        None, ui(UiCommand::GroupUnwrap), [false, true, false]
    ),
    cmd!(
        "starfield.yank_cord", "Yank Output Cord", Topology, "y", "Yank", "Global Register",
        "Grab live output cord from focused node for plugging elsewhere";
        ch('y'), ui(UiCommand::YankCord), [false, true, false]
    ),
    cmd!(
        "starfield.plug_cord", "Plug Held Cord", Topology, "p", "Plug", "Global Register",
        "Plug held output cord as a SmartWire into focused target or parameter";
        ch('p'), ui(UiCommand::PlugCord), [false, true, false]
    ),
    cmd!(
        "topology.clear_cord", "Clear Held Cord Register", Topology, "", "Drop Cord", "Global Register",
        "Release any currently yanked output cord without connecting it";
        None, ui(UiCommand::ClearHeldCord), [false, false, false]
    ),
    cmd!(
        "starfield.yank_blueprint", "Yank Subgraph Blueprint", Topology, "Y", "Clone", "Global Register",
        "Yank focused node or group blueprint for independent duplication";
        ch('Y'), ui(UiCommand::YankBlueprint), [false, true, false]
    ),
    cmd!(
        "starfield.paste_blueprint", "Paste Cloned Blueprint", Topology, "P", "Paste", "Global Register",
        "Duplicate yanked blueprint and wire onto focused target";
        ch('P'), ui(UiCommand::PasteBlueprint), [false, true, false]
    ),
    cmd!(
        "starfield.node_ops", "Node Ops Radial", Topology, "x", "Node Ops", "Node",
        "Open structural node operations radial (xx Dissolve, xd Delete, xr Rename, xz Freeze, xf Fork Groove, xw Unplug)";
        ch('x'), ui(UiCommand::OpenNodeOpsRadial), [false, true, false]
    ),
    cmd!(
        "starfield.unplug_wire", "Unplug Active Wire", Topology, "x w", "Unplug", "Wire",
        "Disconnect wire between active Hero and focused neighbor";
        None, ui(UiCommand::UnplugFocusedWire), [false, true, false]
    ),
    cmd!(
        "starfield.dissolve_node", "Dissolve Node & Heal Wires", Topology, "xx", "Dissolve", "Node",
        "Remove focused node and heal upstream -> downstream connections";
        None, ui(UiCommand::DissolveFocusedNode), [false, true, false]
    ),
    cmd!(
        "starfield.mix_focus", "Toggle In-Graph Mix Focus", Surfaces, "X / g x", "Mix Focus", "Map",
        "Frame Voice Groups -> Mix & Returns -> Master directly on the Starfield";
        ch('X'), ui(UiCommand::ToggleMixFocus), [false, true, false]
    ),
    cmd!(
        "topology.fork_filter_groove", "Fork Filter Groove to Notes", Topology, "", "Fork Groove", "Filter",
        "Materialize the focused Filter's active rhythmic groove slot into an editable Notes node wired to TrigIn";
        None, ui(UiCommand::ForkFocusedFilterGroove), [false, false, false]
    ),
    cmd!(
        "topology.freeze_events_node", "Freeze Events to Notes", Topology, "", "Freeze", "Transform / Euclidean",
        "Bake the focused Transform or Euclidean generator chain into an editable 960 PPQ Notes node";
        None, ui(UiCommand::FreezeFocusedNode), [false, false, false]
    ),
    cmd!(
        "transport.play_pause", "Play / Pause Transport", Transport, "Space", "Play", "Global",
        "Stop active audition or toggle Play / Pause transport across all surfaces";
        None, ui(UiCommand::TogglePlay), [false, true, false]
    ),
    cmd!(
        "transport.radial", "Transport Radial", Transport, "t", "Transport", "Global",
        "Transport Radial: [p] Play [v] Vamp [f] Follow [u] Audition [r] Rec [b] BPM [s] Swing";
        ch('t'), ui(UiCommand::OpenTransportRadial), [true, true, false]
    ),
    cmd!(
        "transport.cue", "Cue Section Pass", Transport, "c", "Cue", "Map",
        "Cue quantized jump to any unrolled Section pass or clear cue";
        ch('c'), ui(UiCommand::OpenCueRadial), [true, true, false]
    ),
    cmd!(
        "transport.clear_cue", "Clear Pending Section Cue", Transport, "cx", "Clear Cue", "Global",
        "Cancel any pending quantized section cue";
        None, act(|| Action::CueSection { section: None, pass: None }), [false, true, false]
    ),
    cmd!(
        "transport.vamp", "Toggle Vamp (Loop Section)", Transport, "tv", "Vamp", "Global",
        "Lock playback loop to the active Section";
        None, ui(UiCommand::ToggleVamp), [false, true, false]
    ),
    cmd!(
        "transport.follow", "Toggle Follow Playhead", Transport, "tf", "Follow", "Global",
        "Follow active Section as transport advances";
        None, ui(UiCommand::ToggleFollow), [false, true, false]
    ),
    cmd!(
        "transport.audition", "Audition Focused Node", Transport, "tu", "Audition", "Global",
        "Toggle isolated audition of focused node or subgraph";
        None, ui(UiCommand::ToggleAudition), [false, true, false]
    ),
    cmd!(
        "transport.stop_audition", "Stop Active Audition", Transport, "", "Stop Aud", "Global",
        "Silence any active isolated node, sample preview, or test-tone audition";
        None, ui(UiCommand::StopAudition), [false, false, false]
    ),
    cmd!(
        "transport.record", "Arm / Stop Recording", Transport, "tr", "Record", "Global",
        "Toggle audio & live MIDI capture arming";
        None, act(|| Action::ToggleAudioRecord { armed: None }), [false, true, false]
    ),
    cmd!(
        "transport.rewind", "Rewind Playhead to Bar 1", Transport, "", "Rewind", "Global",
        "Seek transport clock back to step 0 (start of score)";
        None, act(|| Action::SeekStep { step: 0 }), [false, false, false]
    ),
    cmd!(
        "transport.bpm_up_1", "Increase Tempo (+1 BPM)", Transport, "", "BPM +1", "Global",
        "Nudge project tempo up by 1 BPM";
        None, ui(UiCommand::NudgeBpm(1)), [false, false, false]
    ),
    cmd!(
        "transport.bpm_down_1", "Decrease Tempo (-1 BPM)", Transport, "", "BPM -1", "Global",
        "Nudge project tempo down by 1 BPM";
        None, ui(UiCommand::NudgeBpm(-1)), [false, false, false]
    ),
    cmd!(
        "transport.bpm_up_5", "Increase Tempo (+5 BPM)", Transport, "", "BPM +5", "Global",
        "Nudge project tempo up by 5 BPM";
        None, ui(UiCommand::NudgeBpm(5)), [false, false, false]
    ),
    cmd!(
        "transport.bpm_down_5", "Decrease Tempo (-5 BPM)", Transport, "", "BPM -5", "Global",
        "Nudge project tempo down by 5 BPM";
        None, ui(UiCommand::NudgeBpm(-5)), [false, false, false]
    ),
    cmd!(
        "transport.swing_up", "Increase Global Swing (+5%)", Transport, "", "Swing +", "Global",
        "Increase global shuffle swing by 5%";
        None, ui(UiCommand::NudgeSwing(5)), [false, false, false]
    ),
    cmd!(
        "transport.swing_down", "Decrease Global Swing (-5%)", Transport, "", "Swing -", "Global",
        "Decrease global shuffle swing by 5%";
        None, ui(UiCommand::NudgeSwing(-5)), [false, false, false]
    ),
    cmd!(
        "transport.panic", "Audio Panic / All Notes Off", Transport, "", "Panic", "Global",
        "Stop audition, release all held voices, and send All Notes Off";
        None, ui(UiCommand::AudioPanic), [false, false, false]
    ),
    cmd!(
        "transport.clear_clips", "Clear Meter Clips", Transport, "", "Clear Clips", "Global",
        "Clear latched clip indicators and peak holds across all mixer buses";
        None, act(|| Action::ClearClips), [false, true, false]
    ),
    cmd!(
        "starfield.catch_provenance", "Catch Inline Event Provenance", Surfaces, "C", "Catch", "Map / Orbit",
        "Inspect multi-hop event provenance with Root A / Output B audition and Keep Here vs Keep Shared";
        ch('C'), ui(UiCommand::ToggleInlineProvenance), [false, true, true]
    ),
    cmd!(
        "surface.go", "Go & Surfaces Radial", Surfaces, "g", "Go", "Global",
        "Go Radial: Sections, [m] Macros, [b] Console, [s] Browser, [d] Devices, [o] Files, [,] Settings, [t] Takes";
        ch('g'), ui(UiCommand::OpenGoRadial), [true, true, true]
    ),
    cmd!(
        "surface.lens_toggle", "Toggle Focused Full-Stage Lens", Surfaces, "o", "Lens", "Map / Lens",
        "Dive into or exit the Hero's Full-Stage Graphic Lens (or peek folded Group)";
        ch('o'), ui(UiCommand::ToggleLensOrPeek), [false, true, false]
    ),
    cmd!(
        "starfield.toggle_ribbon", "Toggle Arrangement Ribbon", Surfaces, "g r", "Ribbon", "Global",
        "Show or hide the slim floating Arrangement Ribbon";
        None, ui(UiCommand::ToggleArrangementRibbon), [false, true, false]
    ),
    cmd!(
        "surface.console", "Open Master Soundstage Lens", Surfaces, "gb", "Master Mix", "Global",
        "Dive into the Master Soundstage confluence mixing console Lens";
        None, ui(UiCommand::OpenConsoleStrip), [false, true, false]
    ),
    cmd!(
        "surface.macros", "Open Macro Soundstage Lens", Surfaces, "gm", "Macros", "Global",
        "Dive into the Macro Soundstage performance Lens (or focus BR Macros Moon)";
        None, ui(UiCommand::OpenMacroStrip), [false, true, false]
    ),
    cmd!(
        "surface.browser", "Open Sample & Preset Browser", Surfaces, "gs", "Browser", "Global",
        "Open Sample, Sub-Graph Preset & Groove Bank Browser Sheet with live PreviewSession";
        None, ui(UiCommand::OpenSheet( SheetRequest::SampleBrowser { target_sampler: None, }, )), [false, true, false]
    ),
    cmd!(
        "surface.presets", "Open Sub-Graph Preset Browser", Surfaces, "", "Presets", "Global",
        "Open Browser directly on the Sub-Graph Presets & Groove Banks tab";
        None, ui(UiCommand::OpenSheet( SheetRequest::PresetBrowser, )), [false, false, false]
    ),
    cmd!(
        "surface.file_hub", "Open Project File Hub", Surfaces, "go", "Files", "Global",
        "Open Project File Hub (Open, Browse, Save, Bundle, Export, Import,Groove Banks)";
        None, ui(UiCommand::OpenSheet( SheetRequest::FileHub, )), [false, true, false]
    ),
    cmd!(
        "surface.settings", "Open App Settings", Surfaces, "g,", "Settings", "Global",
        "Open App Settings Sheet (Theme, Audio, MIDI, Directories, Defaults)";
        None, ui(UiCommand::OpenSheet( SheetRequest::Settings, )), [false, true, false]
    ),
    cmd!(
        "surface.devices", "Open Audio & MIDI Devices", Surfaces, "gd", "Devices", "Global",
        "Open Audio & MIDI Devices diagnostic and routing Sheet";
        None, ui(UiCommand::OpenSheet( SheetRequest::Devices, )), [false, true, false]
    ),
    cmd!(
        "surface.song_properties", "Open Song Properties", Session, "gP", "Song Props", "Global",
        "Edit project title, tempo, time signature, key, scale, swing, end rule, and start section";
        None, ui(UiCommand::OpenSheet( SheetRequest::SongProperties, )), [false, true, false]
    ),
    cmd!(
        "surface.take_journal", "Open Take Journal", Surfaces, "gt", "Takes", "Global",
        "Open Take Journal Sheet to inspect and replay recorded .take.jsonl takes";
        None, ui(UiCommand::OpenSheet( SheetRequest::TakeJournal, )), [false, true, false]
    ),
    cmd!(
        "surface.palette", "Open Action Palette", Surfaces, ":", "Actions", "Global",
        "Open searchable Action Palette (: or Ctrl+Shift+p)";
        ch(':'), ui(UiCommand::OpenSheet( SheetRequest::CommandPalette, )), [true, true, false]
    ),
    cmd!(
        "surface.help", "Keymap & Help Reference", Surfaces, "?", "Help", "Global",
        "Open categorized Help & Keymap Reference Sheet";
        ch('?'), ui(UiCommand::OpenSheet(SheetRequest::Help)), [true, true, true]
    ),
    cmd!(
        "surface.theme_cycle", "Cycle Workspace Theme", Surfaces, "", "Theme", "UI",
        "Cycle theme between Cadence Dark, Midnight Neon, and Studio Light";
        None, ui(UiCommand::CycleTheme), [false, false, false]
    ),
    cmd!(
        "surface.toggle_key_hints", "Toggle Footer Key Hints", Surfaces, "", "Hints", "UI",
        "Show or hide context-sensitive keyboard hints in the footer chrome bar";
        None, ui(UiCommand::ToggleKeyHints), [false, false, false]
    ),
    cmd!(
        "surface.toggle_top_bar_cpu", "Toggle Top Bar CPU Load", Surfaces, "", "CPU", "UI",
        "Show or hide the DSP CPU load pill in the top chrome bar";
        None, ui(UiCommand::ToggleTopBarCpu), [false, false, false]
    ),
    cmd!(
        "surface.cycle_top_bar_meter", "Cycle Top Bar Master Meter", Surfaces, "", "Meter", "UI",
        "Cycle top bar master stereo meter mode (Auto / Always / Off)";
        None, ui(UiCommand::CycleTopBarMeter), [false, false, false]
    ),
    cmd!(
        "performance.jam", "Toggle Jam Performance HUD", Performance, ";", "Jam", "Global",
        "Toggle Jam Performance HUD (z..m, chromatic, 1..8 scale degrees; also Ctrl+Shift+j)";
        ch(';'), ui(UiCommand::ToggleJamHud), [true, true, true]
    ),
    cmd!(
        "performance.jam_oct_up", "Jam Octave Up", Performance, "", "Oct +", "Jam HUD",
        "Raise Jam keyboard octave by +1 (up to C7)";
        None, ui(UiCommand::JamOctaveDelta(1)), [false, false, false]
    ),
    cmd!(
        "performance.jam_oct_down", "Jam Octave Down", Performance, "", "Oct -", "Jam HUD",
        "Lower Jam keyboard octave by -1 (down to C0)";
        None, ui(UiCommand::JamOctaveDelta(-1)), [false, false, false]
    ),
    cmd!(
        "performance.jam_vel_up", "Jam Velocity Up (+10%)", Performance, "", "Vel +", "Jam HUD",
        "Increase Jam base note velocity by +10%";
        None, ui(UiCommand::JamVelocityDelta(10)), [false, false, false]
    ),
    cmd!(
        "performance.jam_vel_down", "Jam Velocity Down (-10%)", Performance, "", "Vel -", "Jam HUD",
        "Decrease Jam base note velocity by -10%";
        None, ui(UiCommand::JamVelocityDelta(-10)), [false, false, false]
    ),
    cmd!(
        "performance.jam_accent", "Jam Toggle Accent Latch", Performance, "", "Accent", "Jam HUD",
        "Toggle full-velocity (100%) Accent Latch on Jam notes";
        None, ui(UiCommand::JamToggleAccent), [false, false, false]
    ),
    cmd!(
        "performance.jam_chord", "Jam Cycle Chord Latch", Performance, "", "Chord", "Jam HUD",
        "Cycle Jam scale-degree chord voicing (Single / Triad / 7th / 5th)";
        None, ui(UiCommand::JamCycleChord), [false, false, false]
    ),
    cmd!(
        "performance.jam_target", "Jam Cycle Target Rig", Performance, "", "Target", "Jam HUD",
        "Cycle active Jam playable synth or sampler target rig";
        None, ui(UiCommand::JamCycleTarget), [false, false, false]
    ),
    cmd!(
        "performance.midi_learn", "Arm MIDI Learn on Focused Param", Performance, "", "MIDI Learn", "MIDI",
        "Arm MIDI Learn for the last sculpted or primary parameter of the focused node";
        None, ui(UiCommand::ArmMidiLearnFocused), [false, false, false]
    ),
    cmd!(
        "performance.midi_learn_clear", "Cancel MIDI Learn", Performance, "", "Clear Learn", "MIDI",
        "Disarm active MIDI Learn capture";
        None, act(|| Action::ArmMidiLearn { target: None }), [false, false, false]
    ),
    cmd!(
        "performance.test_tone", "Trigger -12 dBFS Test Tone", Performance, "", "Test Tone", "Audio",
        "Play a brief -12 dBFS calibration sine burst through the audio output";
        None, ui(UiCommand::TriggerTestTone), [false, false, false]
    ),
    cmd!(
        "session.new", "New Empty Project", Session, "", "New", "Session",
        "Start a fresh empty project (prompts Confirm guard if unsaved changes exist)";
        None, ui(UiCommand::RequestNewProject), [false, true, false]
    ),
    cmd!(
        "session.open", "Open Project…", Session, "", "Open", "Session",
        "Open a .cadence, .json, or .cadpkg project via native file dialog";
        None, ui(UiCommand::FilePrompt( FilePromptKind::OpenProject, )), [false, true, false]
    ),
    cmd!(
        "session.save", "Save Project", Session, "", "Save", "Session",
        "Save current project atomically to disk";
        None, act(|| Action::Save { path: None }), [false, true, false]
    ),
    cmd!(
        "session.save_as", "Save Project As…", Session, "", "Save As", "Session",
        "Save current project to a new path via native file dialog";
        None, ui(UiCommand::FilePrompt( FilePromptKind::SaveProjectAs, )), [false, false, false]
    ),
    cmd!(
        "session.save_bundle", "Save Portable Bundle…", Session, "", "Bundle", "Session",
        "Export a self-contained .cadpkg folder with all referenced samples";
        None, ui(UiCommand::FilePrompt( FilePromptKind::SaveBundleFolder, )), [false, false, false]
    ),
    cmd!(
        "session.export_wav", "Export Master WAV…", Session, "", "Export WAV", "Session",
        "Render the full arrangement to a stereo WAV file";
        None, ui(UiCommand::FilePrompt( FilePromptKind::ExportWav { stems: false }, )), [false, false, false]
    ),
    cmd!(
        "session.export_stems", "Export Stems WAV…", Session, "", "Stems", "Session",
        "Render separate per-bus stereo WAV stems";
        None, ui(UiCommand::FilePrompt( FilePromptKind::ExportWav { stems: true }, )), [false, false, false]
    ),
    cmd!(
        "session.import_external", "Import External Song…", Session, "", "Import", "Session",
        "Import an external song format into a Cadence project";
        None, ui(UiCommand::FilePrompt( FilePromptKind::ImportExternal, )), [false, false, false]
    ),
    cmd!(
        "session.reload_groove_bank", "Reload Filter Groove Bank", Session, "", "Reload Grooves", "Session",
        "Re-discover and reload rhythmic Filter groove banks from disk";
        None, act(|| Action::ReloadGrooveBank), [false, false, false]
    ),
    cmd!(
        "session.toggle_auto_takes", "Toggle Auto-Record Takes", Session, "", "Auto Takes", "Session",
        "Toggle automatic .take.jsonl recording whenever playback runs";
        None, ui(UiCommand::ToggleAutoRecordTakes), [false, false, false]
    ),
    cmd!(
        "session.quit", "Quit Cadence", Session, "", "Quit", "Session",
        "Exit Cadence cleanly (prompts Confirm guard if unsaved changes exist)";
        None, ui(UiCommand::RequestQuit), [false, true, false]
    ),
];

#[inline]
fn hints(pairs: &[(&'static str, &'static str)]) -> Vec<KeyHint> {
    pairs
        .iter()
        .map(|&(keys, label)| KeyHint { keys, label })
        .collect()
}

/// Project exact context-sensitive footer [`KeyHint`] pills for `surface`.
///
/// `cadence-gui` renders these hints verbatim with zero hardcoded keybind prose.
pub fn footer_hints_for(surface: ActiveSurface) -> Vec<KeyHint> {
    match surface {
        ActiveSurface::Cluster => COMMANDS
            .iter()
            .filter(|spec| spec.show_in_cluster_footer)
            .map(|spec| KeyHint {
                keys: spec.chord,
                label: spec.short_hint,
            })
            .collect(),
        ActiveSurface::Lens(kind) => match kind {
            LensKind::ConductorOrbit => hints(&[
                ("h/l", "Part"),
                ("H/L", "Section"),
                ("{/}", "Win"),
                ("k/j", "Transpose"),
                ("s", "Suppress"),
                ("C", "Catch"),
                ("Enter", "Dive"),
                ("Backspace", "Map"),
            ]),
            LensKind::PhraseBloom => hints(&[
                ("h/l", "Step"),
                ("j/k", "Pitch"),
                ("Enter", "Toggle"),
                ("c", "Chord"),
                ("P/L/R", "Triad"),
                ("v", "Vel"),
                ("e", "Sculpt"),
                ("Backspace", "Map"),
            ]),
            LensKind::PolyrhythmMatrix => hints(&[
                ("h/l", "Param"),
                ("k/j", "Adjust"),
                ("r", "Rotate"),
                ("e", "Sculpt"),
                ("Backspace", "Map"),
            ]),
            LensKind::WaveformSlice => hints(&[
                ("h/l", "Slice"),
                ("Z", "Zero-Snap"),
                ("+/-", "Zoom"),
                ("s/d", "Transient/Grid"),
                ("e", "Region"),
                ("z", "Pin/Grp"),
                ("Backspace", "Map"),
            ]),
            LensKind::AdsrCurve => hints(&[
                ("h/l", "Point/Seg"),
                ("k/j", "Adjust"),
                ("s", "Shape"),
                ("Enter", "Add"),
                ("x", "Del"),
                ("e", "Sculpt"),
                ("Backspace", "Map"),
            ]),
            LensKind::SoundstageMacro => hints(&[
                ("h/l", "Strip"),
                ("k/j", "Fader"),
                ("m/s", "Mute/Solo"),
                ("a", "Add/Send"),
                ("Enter", "Dive"),
                ("e", "Sculpt"),
                ("Backspace", "Map"),
            ]),
            LensKind::BodeEq
            | LensKind::Oscilloscope
            | LensKind::TransferGr
            | LensKind::SpaceTapModal
            | LensKind::TransformDiff => hints(&[
                ("h/l", "Param"),
                ("k/j", "Adjust"),
                ("K/J", "Coarse"),
                ("e", "Sculpt"),
                ("Alt+1..3", "Moons"),
                ("Backspace", "Map"),
            ]),
        },
        ActiveSurface::LensMacro => hints(&[
            ("k/j", "Dial"),
            ("h/l", "Target"),
            ("Enter", "Dive"),
            ("e", "Sculpt"),
            ("Backspace", "Map"),
        ]),
        ActiveSurface::LensSplit => hints(&[
            ("h/l", "Zone"),
            ("m", "Mute"),
            ("Enter", "Dive"),
            ("e", "Sculpt"),
            ("Backspace", "Map"),
        ]),
        ActiveSurface::CornerMoon(MoonCorner::TopRight) => hints(&[
            ("P/L/R", "Audition"),
            ("a", "Apply § Key"),
            ("Tab", "Next Moon"),
            ("Esc", "Exit"),
        ]),
        ActiveSurface::CornerMoon(_) => hints(&[
            ("h/l", "Item"),
            ("k/j", "Sculpt"),
            ("Enter", "Dive"),
            ("Tab", "Next Moon"),
            ("Esc", "Exit"),
        ]),
        ActiveSurface::Provenance => hints(&[
            ("a/b", "A/B Aud"),
            ("k", "Keep Here"),
            ("s", "Edit Shared"),
            ("Enter", "Lens"),
            ("Esc", "Close"),
        ]),
        ActiveSurface::AttachArmed => hints(&[
            ("h", "West"),
            ("j", "South"),
            ("k", "North"),
            ("l", "East"),
            ("Esc", "Cancel"),
        ]),
        ActiveSurface::SculptRadial => hints(&[
            ("Tag", "Petal"),
            ("h/l", "Ring"),
            ("k/j", "Sculpt"),
            ("=", "Exact"),
            ("W", "Bind"),
            ("Bksp", "Reset"),
            ("Esc", "Done"),
        ]),
        ActiveSurface::ActionRadial => hints(&[
            ("Tag", "Run"),
            ("h/l", "Ring"),
            ("Enter", "Select"),
            ("Esc", "Close"),
        ]),
        ActiveSurface::RadialValueEntry => hints(&[
            ("Text", "Value"),
            ("Bksp", "Delete"),
            ("Enter", "Apply"),
            ("Esc", "Cancel"),
        ]),
        ActiveSurface::Jam => hints(&[
            ("z..m,", "Chromatic"),
            ("1..8", "Degrees"),
            ("</>", "Octave"),
            ("-/=", "Vel"),
            ("'", "Accent"),
            ("Tab", "Rig"),
            (";", "Exit"),
        ]),
        ActiveSurface::SheetTaggedForm => hints(&[
            ("1..9", "Tabs"),
            ("j/k", "Row"),
            ("h/l", "Adjust"),
            ("Tag", "Jump"),
            ("Enter", "Toggle"),
            ("Esc", "Close"),
        ]),
        ActiveSurface::SheetFilterListFocused => hints(&[
            ("j/k", "Row"),
            ("h/l", "Tabs"),
            ("1..9", "Tabs"),
            ("/", "Filter"),
            ("Tab", "Scope"),
            ("Enter", "Open"),
            ("Esc", "Close"),
        ]),
        ActiveSurface::SheetFilterQueryFocused => hints(&[
            ("Up/Dn", "Row"),
            ("Ctrl+j/k", "Row"),
            ("Ctrl+n/p", "Row"),
            ("Tab", "Next"),
            ("Enter", "Run"),
            ("Esc", "Back/Close"),
        ]),
        ActiveSurface::Confirm => hints(&[("y/Enter", "Confirm"), ("n/Esc", "Cancel")]),
    }
}
