//! Action-first declarative binding & command registry (`docs/spec/workspace-and-interaction.md` §1.1).
//!
//! Single authoritative catalog that mechanically derives:
//! 1. Cluster key router dispatch (`lookup_cluster_command` / `execute_command_intent`),
//! 2. Context-sensitive `WorkspaceView.footer_hints: Vec<KeyHint>` (including per-dock hints),
//! 3. Categorized `?` Help sheet entries across `All` + all 7 `CommandCategory` tabs, and
//! 4. Non-Ex Action Palette entries (`:` / `Ctrl+Shift+p`) with verified shortcut badges.

use crate::action::{Action, AppOutcome, AuditionCommand, HostCommand};
use crate::authoring::{infer_best_connection, plan_cord_plug};
use crate::cluster::{ClusterSolver, FocusPane};
use crate::keys::{CompassDir, KeyCode, KeyEvent, KeyModifiers};
use crate::leaf::LeafMode;
use crate::lens::LensKind;
use crate::midi::MidiTarget;
use crate::modal::{ActiveOverlay, ConfirmAction};
use crate::radial::{global_menus, menus, topology_menus, SheetRequest};
use crate::router::{commit_cluster_endpoint, radial_exec, step_outside_folded_group};
use crate::score_walk::resolve_endpoint_audition_target;
use crate::sheet::{FilePromptKind, SheetBody};
use crate::starfield::{
    solve_starfield, MoonCorner, WorkspaceMode, STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W,
};
use crate::view::KeyHint;
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::config::{ThemeId, TopBarMeterMode, MAX_DEFAULT_BPM, MIN_DEFAULT_BPM};
use cadence_core::graph::{
    BusRole, BusSpec, ClusterEndpoint, GroupScope, MacroSpec, NodeBody, NodeId, ParamTarget,
    Project, SectionSpec, SplitSpec,
};

/// Pure-UI focus, drawer, sheet, radial, config, performance, and confirmation command currency
/// complementing domain [`Action`] mutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiCommand {
    RoamCluster(CompassDir),
    CommitSector(CompassDir),
    CommitOrToggleHub,
    PromoteAndDiveLens,
    CycleSibling(isize),
    SnapFocusToCenter,
    ZoomFit,
    ZoomOneToOne,
    ZoomStep(i8),
    CenterCamera,
    ToggleArrangementRibbon,
    FocusMoon(MoonCorner),
    CycleMoon(bool),
    PopHistory,
    ToggleFocusPane,
    ToggleHubDrawer,
    CloseDrawer,
    OpenConsoleStrip,
    OpenMacroStrip,
    ToggleJamHud,
    OpenFlashRadial,
    OpenFlashTwoHop,
    JumpToMaster,
    JumpToStartSection,
    JumpNextSection,
    JumpPrevSection,
    OpenSculptRadial,
    OpenNodeOpsRadial,
    OpenWireRadial,
    OpenSpliceRadial,
    ArmAttachSector,
    OpenGroupRadial,
    GroupToggleFold,
    GroupWrapPoly,
    GroupWrapVisual,
    GroupUnwrap,
    OpenGoRadial,
    OpenCueRadial,
    ClearCue,
    OpenTransportRadial,
    OpenSheet(SheetRequest),
    YankCord,
    PlugCord,
    ClearHeldCord,
    YankBlueprint,
    PasteBlueprint,
    UnplugFocusedWire,
    DissolveFocusedNode,
    DeleteFocusedNode,
    RenameFocusedNode,
    ToggleFocusedMute,
    ToggleFocusedSolo,
    ClearAllSolos,
    UnmuteAllNodes,
    TogglePlay,
    ToggleVamp,
    ToggleFollow,
    ToggleAudition,
    StopAudition,
    ToggleRecord,
    RewindTransport,
    NudgeBpm(i16),
    NudgeSwing(i8),
    AudioPanic,
    ClearClips,
    CycleTheme,
    ToggleKeyHints,
    ToggleTopBarCpu,
    CycleTopBarMeter,
    JamOctaveDelta(i8),
    JamVelocityDelta(i8),
    JamToggleAccent,
    JamCycleChord,
    JamCycleTarget,
    ArmMidiLearnFocused,
    ClearMidiLearn,
    TriggerTestTone,
    ToggleAutoRecordTakes,
    FilePrompt(FilePromptKind),
    RequestNewProject,
    RequestQuit,
}

/// Unified executable intent dispatched by the key router and non-Ex Action Palette.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandIntent {
    Action(Action),
    Ui(UiCommand),
}

/// Logical category shared across `?` Help tabs and Action Palette entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandCategory {
    Navigation,
    Editing,
    Topology,
    Transport,
    Surfaces,
    Performance,
    Session,
}

impl CommandCategory {
    pub const ALL: [Self; 7] = [
        Self::Navigation,
        Self::Editing,
        Self::Topology,
        Self::Transport,
        Self::Surfaces,
        Self::Performance,
        Self::Session,
    ];

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Editing => "Editing",
            Self::Topology => "Topology",
            Self::Transport => "Transport",
            Self::Surfaces => "Surfaces",
            Self::Performance => "Performance",
            Self::Session => "Session",
        }
    }
}

/// Active Studio Dock kind driving per-dock context-sensitive footer hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockSurface {
    PianoRoll,
    EnsembleStave,
    Curve,
    DspPlot,
    Waveform,
    SplitStrip,
    ConsoleStrip,
    MacroStrip,
}

/// Exact active surface & sub-mode driving context-sensitive footer hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActiveSurface {
    Cluster,
    Lens(LensKind),
    CornerMoon(MoonCorner),
    AttachArmed,
    SculptRadial,
    ActionRadial,
    RadialValueEntry,
    Drawer(DockSurface),
    Jam,
    SheetTaggedForm,
    SheetFilterListFocused,
    SheetFilterQueryFocused,
    Confirm,
}

/// Trigger pattern for direct Cluster-surface key dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClusterTrigger {
    PlainChar(char),
    KeyCode(KeyCode),
}

/// How an entry builds its executable [`CommandIntent`] for the Action Palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteCommand {
    Ui(UiCommand),
    Undo,
    Redo,
    Save,
    CreateMacro,
    CreateSection,
    CreateGroupBus,
    CreateReturnBus,
    CreateSplit,
    KeepLiveValues,
    ReleaseLiveValues,
}

impl PaletteCommand {
    pub fn to_intent(self) -> CommandIntent {
        match self {
            Self::Ui(cmd) => CommandIntent::Ui(cmd),
            Self::Undo => CommandIntent::Action(Action::Undo),
            Self::Redo => CommandIntent::Action(Action::Redo),
            Self::Save => CommandIntent::Action(Action::Save { path: None }),
            Self::CreateMacro => CommandIntent::Action(Action::CreateNode {
                name: "Macro".into(),
                body: NodeBody::Macro(MacroSpec::default()),
                group: None,
            }),
            Self::CreateSection => CommandIntent::Action(Action::CreateNode {
                name: "Section".into(),
                body: NodeBody::Section(SectionSpec::default()),
                group: None,
            }),
            Self::CreateGroupBus => CommandIntent::Action(Action::CreateNode {
                name: "Bus".into(),
                body: NodeBody::Bus(BusSpec::group()),
                group: None,
            }),
            Self::CreateReturnBus => CommandIntent::Action(Action::CreateNode {
                name: "Return".into(),
                body: NodeBody::Bus(BusSpec {
                    role: BusRole::Return,
                    ..BusSpec::default()
                }),
                group: None,
            }),
            Self::CreateSplit => CommandIntent::Action(Action::CreateNode {
                name: "Split".into(),
                body: NodeBody::Split(SplitSpec::default()),
                group: None,
            }),
            Self::KeepLiveValues => CommandIntent::Action(Action::KeepLiveValues),
            Self::ReleaseLiveValues => CommandIntent::Action(Action::ReleaseLiveValues),
        }
    }
}

/// Single declarative command & keybinding specification.
#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub category: CommandCategory,
    pub chord: &'static str,
    pub short_hint: &'static str,
    pub scope: &'static str,
    pub summary: &'static str,
    pub cluster_trigger: Option<ClusterTrigger>,
    pub palette: Option<PaletteCommand>,
    pub show_in_help: bool,
    pub show_in_cluster_footer: bool,
}

/// Authoritative declarative command & binding catalog (~80+ typed actions across all 7 categories).
pub const COMMANDS: &[CommandSpec] = &[
    // =========================================================================
    // 1. Navigation
    // =========================================================================
    CommandSpec {
        id: "cluster.roam",
        title: "Roam Cluster Sectors",
        category: CommandCategory::Navigation,
        chord: "hjkl",
        short_hint: "Roam",
        scope: "Cluster / Drawer",
        summary: "Roam cluster sectors (frozen topology) or move drawer cursor",
        cluster_trigger: None,
        palette: None,
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "cluster.commit_dir",
        title: "Step & Commit Recenter",
        category: CommandCategory::Navigation,
        chord: "HJKL",
        short_hint: "Step",
        scope: "Cluster / Drawer",
        summary: "Step into sector and immediately commit recenter",
        cluster_trigger: None,
        palette: None,
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.commit_or_open",
        title: "Commit Neighbor / Toggle Hub Drawer",
        category: CommandCategory::Navigation,
        chord: "Enter",
        short_hint: "Commit/Open",
        scope: "Cluster / Drawer",
        summary: "Commit recenter on neighbor; unfold folded Group or toggle Hub Leaf Drawer",
        cluster_trigger: Some(ClusterTrigger::KeyCode(KeyCode::Enter)),
        palette: Some(PaletteCommand::Ui(UiCommand::CommitOrToggleHub)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "cluster.history_back",
        title: "Navigation History Back",
        category: CommandCategory::Navigation,
        chord: "Backspace",
        short_hint: "Back",
        scope: "Cluster / Radial",
        summary: "Pop navigation history (Cluster); reset active petal to default (Radial)",
        cluster_trigger: Some(ClusterTrigger::KeyCode(KeyCode::Backspace)),
        palette: Some(PaletteCommand::Ui(UiCommand::PopHistory)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "workspace.toggle_focus",
        title: "Switch Focus Cluster / Drawer",
        category: CommandCategory::Navigation,
        chord: "Tab",
        short_hint: "Focus",
        scope: "Workspace / Jam",
        summary: "Switch focus between Cluster and open Studio Dock; cycle Jam synth target",
        cluster_trigger: Some(ClusterTrigger::KeyCode(KeyCode::Tab)),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFocusPane)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.flash",
        title: "Flash Jump",
        category: CommandCategory::Navigation,
        chord: "f",
        short_hint: "Flash",
        scope: "Cluster",
        summary: "Flash Jump 1-hop neighborhood via inline SafeTag pills",
        cluster_trigger: Some(ClusterTrigger::PlainChar('f')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenFlashRadial)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "cluster.flash_two_hop",
        title: "Flash Jump (2-Hop Neighborhood)",
        category: CommandCategory::Navigation,
        chord: "ff",
        short_hint: "Flash 2-Hop",
        scope: "Cluster",
        summary: "Expand inline Flash Jump to 2-hop outer neighborhood",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenFlashTwoHop)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "nav.jump_master",
        title: "Jump to Master Bus",
        category: CommandCategory::Navigation,
        chord: "",
        short_hint: "Master",
        scope: "Cluster",
        summary: "Center the Compass Cluster directly on the Master output bus",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpToMaster)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "nav.jump_start_section",
        title: "Jump to Start Section",
        category: CommandCategory::Navigation,
        chord: "",
        short_hint: "Start Sec",
        scope: "Cluster",
        summary: "Center the Compass Cluster on the project's start Section",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpToStartSection)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "nav.jump_next_section",
        title: "Jump to Next Section",
        category: CommandCategory::Navigation,
        chord: "",
        short_hint: "Next Sec",
        scope: "Cluster",
        summary: "Commit and focus the next Section in the project",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpNextSection)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "nav.jump_prev_section",
        title: "Jump to Previous Section",
        category: CommandCategory::Navigation,
        chord: "",
        short_hint: "Prev Sec",
        scope: "Cluster",
        summary: "Commit and focus the previous Section in the project",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpPrevSection)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    // =========================================================================
    // 2. Editing
    // =========================================================================
    CommandSpec {
        id: "cluster.sculpt",
        title: "Sculpt Focused Parameters",
        category: CommandCategory::Editing,
        chord: "e",
        short_hint: "Sculpt",
        scope: "Node / Note / Slice",
        summary: "Open Sculpt Radial Halo (= exact value, W bind modulation, Backspace reset)",
        cluster_trigger: Some(ClusterTrigger::PlainChar('e')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSculptRadial)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "cluster.wire",
        title: "Sculpt / Connect Wire",
        category: CommandCategory::Editing,
        chord: "w",
        short_hint: "Wire",
        scope: "Neighbor / Hub",
        summary: "Wire Sculptor at Bezier midpoint on neighbor; connect existing node on Hub",
        cluster_trigger: Some(ClusterTrigger::PlainChar('w')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenWireRadial)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "cluster.mute",
        title: "Toggle Mute / Bypass",
        category: CommandCategory::Editing,
        chord: "m",
        short_hint: "Mute",
        scope: "Focused Node",
        summary: "Toggle Mute / Bypass on focused node or folded group",
        cluster_trigger: Some(ClusterTrigger::PlainChar('m')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFocusedMute)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.solo",
        title: "Toggle Solo",
        category: CommandCategory::Editing,
        chord: "s",
        short_hint: "Solo",
        scope: "Focused Node",
        summary: "Toggle Solo on focused node or folded group",
        cluster_trigger: Some(ClusterTrigger::PlainChar('s')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFocusedSolo)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "editing.rename_node",
        title: "Rename Focused Node / Group",
        category: CommandCategory::Editing,
        chord: "",
        short_hint: "Rename",
        scope: "Focused Node",
        summary: "Open inline rename prompt for the focused node or folded group",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RenameFocusedNode)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "editing.delete_node",
        title: "Delete Focused Node (No Heal)",
        category: CommandCategory::Editing,
        chord: "",
        short_hint: "Delete",
        scope: "Focused Node",
        summary: "Delete focused node and prune all incident wires without healing",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::DeleteFocusedNode)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.undo",
        title: "Undo",
        category: CommandCategory::Editing,
        chord: "u",
        short_hint: "Undo",
        scope: "Global",
        summary: "Undo last edit",
        cluster_trigger: Some(ClusterTrigger::PlainChar('u')),
        palette: Some(PaletteCommand::Undo),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.redo",
        title: "Redo",
        category: CommandCategory::Editing,
        chord: "U",
        short_hint: "Redo",
        scope: "Global",
        summary: "Redo undone edit",
        cluster_trigger: Some(ClusterTrigger::PlainChar('U')),
        palette: Some(PaletteCommand::Redo),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "editing.keep_live_values",
        title: "Commit Live Overrides to Project",
        category: CommandCategory::Editing,
        chord: "",
        short_hint: "Keep Live",
        scope: "Performance",
        summary: "Write all active temporary live parameter overrides permanently into the graph",
        cluster_trigger: None,
        palette: Some(PaletteCommand::KeepLiveValues),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "editing.release_live_values",
        title: "Release Live Overrides",
        category: CommandCategory::Editing,
        chord: "",
        short_hint: "Release Live",
        scope: "Performance",
        summary: "Discard all temporary live parameter overrides and revert to authored values",
        cluster_trigger: None,
        palette: Some(PaletteCommand::ReleaseLiveValues),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "editing.clear_all_solos",
        title: "Clear All Solos",
        category: CommandCategory::Editing,
        chord: "",
        short_hint: "Unsolo All",
        scope: "Graph",
        summary: "Disable solo across every node in the project",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearAllSolos)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "editing.unmute_all",
        title: "Unmute All Nodes",
        category: CommandCategory::Editing,
        chord: "",
        short_hint: "Unmute All",
        scope: "Graph",
        summary: "Clear mute/bypass across every node in the project",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::UnmuteAllNodes)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    // =========================================================================
    // 3. Topology
    // =========================================================================
    CommandSpec {
        id: "cluster.attach",
        title: "Attach Node in Sector",
        category: CommandCategory::Topology,
        chord: "a",
        short_hint: "Attach",
        scope: "Cluster",
        summary: "Arm sector attach (a + h/j/k/l) to create & wire generator, Split, DSP, or modulator",
        cluster_trigger: Some(ClusterTrigger::PlainChar('a')),
        palette: Some(PaletteCommand::Ui(UiCommand::ArmAttachSector)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "cluster.splice",
        title: "Splice Node Inline",
        category: CommandCategory::Topology,
        chord: "i",
        short_hint: "Splice",
        scope: "Wire / Node",
        summary: "Splice a domain-valid node inline onto the active wire and sculpt it",
        cluster_trigger: Some(ClusterTrigger::PlainChar('i')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSpliceRadial)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.group",
        title: "Group Actions Radial",
        category: CommandCategory::Topology,
        chord: "z",
        short_hint: "Group",
        scope: "Cluster",
        summary: "Group Radial: [z] Fold, [p] Poly(8), [g] Visual, [a] Member, [n] Pin, [u] Unwrap",
        cluster_trigger: Some(ClusterTrigger::PlainChar('z')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenGroupRadial)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "topology.group_fold",
        title: "Fold / Unfold Active Group",
        category: CommandCategory::Topology,
        chord: "zz",
        short_hint: "Fold",
        scope: "Cluster",
        summary: "Toggle folded state on the focused or hub Group container",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupToggleFold)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "topology.wrap_poly",
        title: "Wrap into Poly(8) Group",
        category: CommandCategory::Topology,
        chord: "zp",
        short_hint: "Wrap Poly",
        scope: "Cluster",
        summary: "Wrap focused voice signal chain into an 8-voice polyphonic Group",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupWrapPoly)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "topology.wrap_visual",
        title: "Wrap into Visual Group",
        category: CommandCategory::Topology,
        chord: "zg",
        short_hint: "Wrap Group",
        scope: "Cluster",
        summary: "Wrap Hub and focused neighbor into a collapsible Visual Group",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupWrapVisual)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "topology.unwrap_group",
        title: "Unwrap Active Group",
        category: CommandCategory::Topology,
        chord: "zu",
        short_hint: "Unwrap",
        scope: "Cluster",
        summary: "Dissolve the active Group container while keeping member nodes intact",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupUnwrap)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.yank_cord",
        title: "Yank Output Cord",
        category: CommandCategory::Topology,
        chord: "y",
        short_hint: "Yank",
        scope: "Global Register",
        summary: "Grab live output cord from focused node for plugging elsewhere",
        cluster_trigger: Some(ClusterTrigger::PlainChar('y')),
        palette: Some(PaletteCommand::Ui(UiCommand::YankCord)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.plug_cord",
        title: "Plug Held Cord",
        category: CommandCategory::Topology,
        chord: "p",
        short_hint: "Plug",
        scope: "Global Register",
        summary: "Plug held output cord as a SmartWire into focused target or parameter",
        cluster_trigger: Some(ClusterTrigger::PlainChar('p')),
        palette: Some(PaletteCommand::Ui(UiCommand::PlugCord)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "topology.clear_cord",
        title: "Clear Held Cord Register",
        category: CommandCategory::Topology,
        chord: "",
        short_hint: "Drop Cord",
        scope: "Global Register",
        summary: "Release any currently yanked output cord without connecting it",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearHeldCord)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.yank_blueprint",
        title: "Yank Subgraph Blueprint",
        category: CommandCategory::Topology,
        chord: "Y",
        short_hint: "Clone",
        scope: "Global Register",
        summary: "Yank focused node or group blueprint for independent duplication",
        cluster_trigger: Some(ClusterTrigger::PlainChar('Y')),
        palette: Some(PaletteCommand::Ui(UiCommand::YankBlueprint)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.paste_blueprint",
        title: "Paste Cloned Blueprint",
        category: CommandCategory::Topology,
        chord: "P",
        short_hint: "Paste",
        scope: "Global Register",
        summary: "Duplicate yanked blueprint and wire onto focused target",
        cluster_trigger: Some(ClusterTrigger::PlainChar('P')),
        palette: Some(PaletteCommand::Ui(UiCommand::PasteBlueprint)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.node_ops",
        title: "Node Ops Radial",
        category: CommandCategory::Topology,
        chord: "x",
        short_hint: "Node Ops",
        scope: "Node",
        summary: "Open destructive & structural node operations radial (xx Dissolve, xd Delete, xr Rename, xw Unplug)",
        cluster_trigger: Some(ClusterTrigger::PlainChar('x')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenNodeOpsRadial)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.unplug_wire",
        title: "Unplug Active Wire",
        category: CommandCategory::Topology,
        chord: "x w",
        short_hint: "Unplug",
        scope: "Wire",
        summary: "Disconnect wire between center Hub and focused neighbor",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::UnplugFocusedWire)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.cycle_sibling_prev",
        title: "Previous Sibling",
        category: CommandCategory::Navigation,
        chord: "[",
        short_hint: "Prev Sib",
        scope: "Map",
        summary: "Cycle stationary focus cursor to the previous sibling in the current causal rank",
        cluster_trigger: Some(ClusterTrigger::PlainChar('[')),
        palette: Some(PaletteCommand::Ui(UiCommand::CycleSibling(-1))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.cycle_sibling_next",
        title: "Next Sibling",
        category: CommandCategory::Navigation,
        chord: "]",
        short_hint: "Next Sib",
        scope: "Map",
        summary: "Cycle stationary focus cursor to the next sibling in the current causal rank",
        cluster_trigger: Some(ClusterTrigger::PlainChar(']')),
        palette: Some(PaletteCommand::Ui(UiCommand::CycleSibling(1))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.zoom_fit",
        title: "Starfield Zoom Fit",
        category: CommandCategory::Navigation,
        chord: "0 / g 0",
        short_hint: "Fit",
        scope: "Map",
        summary: "Fit entire causal Starfield into viewport (g 0 exits Lens first)",
        cluster_trigger: Some(ClusterTrigger::PlainChar('0')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomFit)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.zoom_one_to_one",
        title: "Starfield Zoom 1.00×",
        category: CommandCategory::Navigation,
        chord: "1 / g 1",
        short_hint: "1:1",
        scope: "Map",
        summary: "Reset Starfield camera zoom to 1.00× (g 1 exits Lens first)",
        cluster_trigger: Some(ClusterTrigger::PlainChar('1')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomOneToOne)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.zoom_out",
        title: "Starfield Zoom Out",
        category: CommandCategory::Navigation,
        chord: "-",
        short_hint: "Zoom -",
        scope: "Map",
        summary: "Step continuous Starfield zoom outward",
        cluster_trigger: Some(ClusterTrigger::PlainChar('-')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomStep(-1))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.zoom_in",
        title: "Starfield Zoom In",
        category: CommandCategory::Navigation,
        chord: "=",
        short_hint: "Zoom +",
        scope: "Map",
        summary: "Step continuous Starfield zoom inward",
        cluster_trigger: Some(ClusterTrigger::PlainChar('=')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomStep(1))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.center_camera",
        title: "Center Starfield Camera",
        category: CommandCategory::Navigation,
        chord: "Home",
        short_hint: "Center",
        scope: "Map",
        summary: "Re-center Starfield camera pan on active Living Hero",
        cluster_trigger: Some(ClusterTrigger::KeyCode(KeyCode::Home)),
        palette: Some(PaletteCommand::Ui(UiCommand::CenterCamera)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "starfield.toggle_ribbon",
        title: "Toggle Arrangement Ribbon",
        category: CommandCategory::Surfaces,
        chord: "g r",
        short_hint: "Ribbon",
        scope: "Global",
        summary: "Show or hide the slim floating Arrangement Ribbon",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleArrangementRibbon)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "cluster.dissolve_node",
        title: "Dissolve Node & Heal Wires",
        category: CommandCategory::Topology,
        chord: "X",
        short_hint: "Dissolve",
        scope: "Node",
        summary: "Remove focused node and heal upstream -> downstream connections",
        cluster_trigger: Some(ClusterTrigger::PlainChar('X')),
        palette: Some(PaletteCommand::Ui(UiCommand::DissolveFocusedNode)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "graph.new_macro",
        title: "New Macro Node",
        category: CommandCategory::Topology,
        chord: "",
        short_hint: "Macro",
        scope: "Graph",
        summary: "Create a new song-wide Macro controller node",
        cluster_trigger: None,
        palette: Some(PaletteCommand::CreateMacro),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "graph.new_section",
        title: "New Section Node",
        category: CommandCategory::Topology,
        chord: "",
        short_hint: "Section",
        scope: "Graph",
        summary: "Create a new song arrangement Section node",
        cluster_trigger: None,
        palette: Some(PaletteCommand::CreateSection),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "graph.new_group_bus",
        title: "New Group Bus Node",
        category: CommandCategory::Topology,
        chord: "",
        short_hint: "Group Bus",
        scope: "Graph",
        summary: "Create a new stereo mix Group Bus node",
        cluster_trigger: None,
        palette: Some(PaletteCommand::CreateGroupBus),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "graph.new_return_bus",
        title: "New FX Return Bus Node",
        category: CommandCategory::Topology,
        chord: "",
        short_hint: "Return Bus",
        scope: "Graph",
        summary: "Create a new stereo FX Return Bus node",
        cluster_trigger: None,
        palette: Some(PaletteCommand::CreateReturnBus),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "graph.new_split",
        title: "New Split Pad Router",
        category: CommandCategory::Topology,
        chord: "",
        short_hint: "Split",
        scope: "Graph",
        summary: "Create a new Event Split key/velocity/choke router node",
        cluster_trigger: None,
        palette: Some(PaletteCommand::CreateSplit),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    // =========================================================================
    // 4. Transport
    // =========================================================================
    CommandSpec {
        id: "transport.play_pause",
        title: "Play / Pause Transport",
        category: CommandCategory::Transport,
        chord: "Space",
        short_hint: "Play",
        scope: "Global",
        summary: "Stop active audition or toggle Play / Pause transport across all surfaces",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::TogglePlay)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.radial",
        title: "Transport Radial",
        category: CommandCategory::Transport,
        chord: "t",
        short_hint: "Transport",
        scope: "Global",
        summary: "Transport Radial: [p] Play [v] Vamp [f] Follow [u] Audition [r] Rec [b] BPM [s] Swing",
        cluster_trigger: Some(ClusterTrigger::PlainChar('t')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenTransportRadial)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.cue",
        title: "Cue Section Pass",
        category: CommandCategory::Transport,
        chord: "c",
        short_hint: "Cue",
        scope: "Global",
        summary: "Cue quantized jump to any unrolled Section pass or clear cue",
        cluster_trigger: Some(ClusterTrigger::PlainChar('c')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenCueRadial)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.clear_cue",
        title: "Clear Pending Section Cue",
        category: CommandCategory::Transport,
        chord: "cx",
        short_hint: "Clear Cue",
        scope: "Global",
        summary: "Cancel any pending quantized section cue",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearCue)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.vamp",
        title: "Toggle Vamp (Loop Section)",
        category: CommandCategory::Transport,
        chord: "tv",
        short_hint: "Vamp",
        scope: "Global",
        summary: "Lock playback loop to the active Section",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleVamp)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.follow",
        title: "Toggle Follow Playhead",
        category: CommandCategory::Transport,
        chord: "tf",
        short_hint: "Follow",
        scope: "Global",
        summary: "Follow active Section as transport advances",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFollow)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.audition",
        title: "Audition Focused Node",
        category: CommandCategory::Transport,
        chord: "tu",
        short_hint: "Audition",
        scope: "Global",
        summary: "Toggle isolated audition of focused node or subgraph",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleAudition)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.stop_audition",
        title: "Stop Active Audition",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "Stop Aud",
        scope: "Global",
        summary: "Silence any active isolated node, sample preview, or test-tone audition",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::StopAudition)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.record",
        title: "Arm / Stop Recording",
        category: CommandCategory::Transport,
        chord: "tr",
        short_hint: "Record",
        scope: "Global",
        summary: "Toggle audio & live MIDI capture arming",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleRecord)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.rewind",
        title: "Rewind Playhead to Bar 1",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "Rewind",
        scope: "Global",
        summary: "Seek transport clock back to step 0 (start of score)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RewindTransport)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.bpm_up_1",
        title: "Increase Tempo (+1 BPM)",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "BPM +1",
        scope: "Global",
        summary: "Nudge project tempo up by 1 BPM",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(1))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.bpm_down_1",
        title: "Decrease Tempo (-1 BPM)",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "BPM -1",
        scope: "Global",
        summary: "Nudge project tempo down by 1 BPM",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(-1))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.bpm_up_5",
        title: "Increase Tempo (+5 BPM)",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "BPM +5",
        scope: "Global",
        summary: "Nudge project tempo up by 5 BPM",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(5))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.bpm_down_5",
        title: "Decrease Tempo (-5 BPM)",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "BPM -5",
        scope: "Global",
        summary: "Nudge project tempo down by 5 BPM",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(-5))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.swing_up",
        title: "Increase Global Swing (+5%)",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "Swing +",
        scope: "Global",
        summary: "Increase global shuffle swing by 5%",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeSwing(5))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.swing_down",
        title: "Decrease Global Swing (-5%)",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "Swing -",
        scope: "Global",
        summary: "Decrease global shuffle swing by 5%",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeSwing(-5))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.panic",
        title: "Audio Panic / All Notes Off",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "Panic",
        scope: "Global",
        summary: "Stop audition, release all held voices, and send All Notes Off",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::AudioPanic)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "transport.clear_clips",
        title: "Clear Meter Clips",
        category: CommandCategory::Transport,
        chord: "",
        short_hint: "Clear Clips",
        scope: "Global",
        summary: "Clear latched clip indicators and peak holds across all mixer buses",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearClips)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    // =========================================================================
    // 5. Surfaces
    // =========================================================================
    CommandSpec {
        id: "surface.go",
        title: "Go & Surfaces Radial",
        category: CommandCategory::Surfaces,
        chord: "g",
        short_hint: "Go",
        scope: "Global",
        summary: "Go Radial: Sections, [m] Macros, [b] Console, [s] Browser, [d] Devices, [o] Files, [,] Settings, [t] Takes",
        cluster_trigger: Some(ClusterTrigger::PlainChar('g')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenGoRadial)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "surface.drawer",
        title: "Toggle Node Leaf Drawer",
        category: CommandCategory::Surfaces,
        chord: "o",
        short_hint: "Drawer",
        scope: "Cluster / Drawer",
        summary: "Open or close the docked node-adaptive Leaf Drawer",
        cluster_trigger: Some(ClusterTrigger::PlainChar('o')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleHubDrawer)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.close_drawer",
        title: "Close Open Studio Dock",
        category: CommandCategory::Surfaces,
        chord: "",
        short_hint: "Close Dock",
        scope: "Workspace",
        summary: "Dismiss any open Studio Dock and return focus to the Cluster",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::CloseDrawer)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.console",
        title: "Open Console Strip Dock",
        category: CommandCategory::Surfaces,
        chord: "gb",
        short_hint: "Master Mix",
        scope: "Global",
        summary: "Dive into the Master Soundstage confluence mixing console",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenConsoleStrip)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.macros",
        title: "Open Macro Strip Dock",
        category: CommandCategory::Surfaces,
        chord: "gm",
        short_hint: "Macros",
        scope: "Global",
        summary: "Open the persistent multi-macro performance dock",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenMacroStrip)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.browser",
        title: "Open Sample & Preset Browser",
        category: CommandCategory::Surfaces,
        chord: "gs",
        short_hint: "Browser",
        scope: "Global",
        summary: "Open Sample & Sub-Graph Preset Browser Sheet with live PreviewSession",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::SampleBrowser {
                target_sampler: None,
            },
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.presets",
        title: "Open Sub-Graph Preset Browser",
        category: CommandCategory::Surfaces,
        chord: "",
        short_hint: "Presets",
        scope: "Global",
        summary: "Open Browser directly on the Sub-Graph Presets tab",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::PresetBrowser,
        ))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.file_hub",
        title: "Open Project File Hub",
        category: CommandCategory::Surfaces,
        chord: "go",
        short_hint: "Files",
        scope: "Global",
        summary: "Open Project File Hub (Open, Save, Bundle, Export, Recent)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::FileHub,
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.settings",
        title: "Open App Settings",
        category: CommandCategory::Surfaces,
        chord: "g,",
        short_hint: "Settings",
        scope: "Global",
        summary: "Open App Settings Sheet (Theme, Audio, MIDI, Directories, Defaults)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::Settings,
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.devices",
        title: "Open Audio & MIDI Devices",
        category: CommandCategory::Surfaces,
        chord: "gd",
        short_hint: "Devices",
        scope: "Global",
        summary: "Open Audio & MIDI Devices diagnostic and routing Sheet",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::Devices,
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.song_properties",
        title: "Open Song Properties",
        category: CommandCategory::Session,
        chord: "gP",
        short_hint: "Song Props",
        scope: "Global",
        summary: "Edit project title, tempo, time signature, key, scale, swing, end rule, and start section",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::SongProperties,
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.take_journal",
        title: "Open Take Journal",
        category: CommandCategory::Surfaces,
        chord: "gt",
        short_hint: "Takes",
        scope: "Global",
        summary: "Open Take Journal Sheet to inspect and replay recorded .take.jsonl takes",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::TakeJournal,
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.palette",
        title: "Open Action Palette",
        category: CommandCategory::Surfaces,
        chord: ":",
        short_hint: "Actions",
        scope: "Global",
        summary: "Open searchable Action Palette (: or Ctrl+Shift+p)",
        cluster_trigger: Some(ClusterTrigger::PlainChar(':')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::CommandPalette,
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.help",
        title: "Keymap & Help Reference",
        category: CommandCategory::Surfaces,
        chord: "?",
        short_hint: "Help",
        scope: "Global",
        summary: "Open categorized Help & Keymap Reference Sheet",
        cluster_trigger: Some(ClusterTrigger::PlainChar('?')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(SheetRequest::Help))),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "surface.theme_cycle",
        title: "Cycle Workspace Theme",
        category: CommandCategory::Surfaces,
        chord: "",
        short_hint: "Theme",
        scope: "UI",
        summary: "Cycle theme between Cadence Dark, Midnight Neon, and Studio Light",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::CycleTheme)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.toggle_key_hints",
        title: "Toggle Footer Key Hints",
        category: CommandCategory::Surfaces,
        chord: "",
        short_hint: "Hints",
        scope: "UI",
        summary: "Show or hide context-sensitive keyboard hints in the footer chrome bar",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleKeyHints)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.toggle_top_bar_cpu",
        title: "Toggle Top Bar CPU Load",
        category: CommandCategory::Surfaces,
        chord: "",
        short_hint: "CPU",
        scope: "UI",
        summary: "Show or hide the DSP CPU load pill in the top chrome bar",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleTopBarCpu)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.cycle_top_bar_meter",
        title: "Cycle Top Bar Master Meter",
        category: CommandCategory::Surfaces,
        chord: "",
        short_hint: "Meter",
        scope: "UI",
        summary: "Cycle top bar master stereo meter mode (Auto / Always / Off)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::CycleTopBarMeter)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    // =========================================================================
    // 6. Performance
    // =========================================================================
    CommandSpec {
        id: "performance.jam",
        title: "Toggle Jam Performance HUD",
        category: CommandCategory::Performance,
        chord: ";",
        short_hint: "Jam",
        scope: "Global",
        summary: "Toggle Jam Performance HUD (z..m, chromatic, 1..8 scale degrees; also Ctrl+Shift+j)",
        cluster_trigger: Some(ClusterTrigger::PlainChar(';')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleJamHud)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    CommandSpec {
        id: "performance.jam_oct_up",
        title: "Jam Octave Up",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Oct +",
        scope: "Jam HUD",
        summary: "Raise Jam keyboard octave by +1 (up to C7)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamOctaveDelta(1))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.jam_oct_down",
        title: "Jam Octave Down",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Oct -",
        scope: "Jam HUD",
        summary: "Lower Jam keyboard octave by -1 (down to C0)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamOctaveDelta(-1))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.jam_vel_up",
        title: "Jam Velocity Up (+10%)",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Vel +",
        scope: "Jam HUD",
        summary: "Increase Jam base note velocity by +10%",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamVelocityDelta(10))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.jam_vel_down",
        title: "Jam Velocity Down (-10%)",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Vel -",
        scope: "Jam HUD",
        summary: "Decrease Jam base note velocity by -10%",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamVelocityDelta(-10))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.jam_accent",
        title: "Jam Toggle Accent Latch",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Accent",
        scope: "Jam HUD",
        summary: "Toggle full-velocity (100%) Accent Latch on Jam notes",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamToggleAccent)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.jam_chord",
        title: "Jam Cycle Chord Latch",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Chord",
        scope: "Jam HUD",
        summary: "Cycle Jam scale-degree chord voicing (Single / Triad / 7th / 5th)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamCycleChord)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.jam_target",
        title: "Jam Cycle Target Rig",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Target",
        scope: "Jam HUD",
        summary: "Cycle active Jam playable synth or sampler target rig",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamCycleTarget)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.midi_learn",
        title: "Arm MIDI Learn on Focused Param",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "MIDI Learn",
        scope: "MIDI",
        summary: "Arm MIDI Learn for the last sculpted or primary parameter of the focused node",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ArmMidiLearnFocused)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.midi_learn_clear",
        title: "Cancel MIDI Learn",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Clear Learn",
        scope: "MIDI",
        summary: "Disarm active MIDI Learn capture",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearMidiLearn)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "performance.test_tone",
        title: "Trigger -12 dBFS Test Tone",
        category: CommandCategory::Performance,
        chord: "",
        short_hint: "Test Tone",
        scope: "Audio",
        summary: "Play a brief -12 dBFS calibration sine burst through the audio output",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::TriggerTestTone)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    // =========================================================================
    // 7. Session
    // =========================================================================
    CommandSpec {
        id: "session.new",
        title: "New Empty Project",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "New",
        scope: "Session",
        summary: "Start a fresh empty project (prompts Confirm guard if unsaved changes exist)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RequestNewProject)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.open",
        title: "Open Project…",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Open",
        scope: "Session",
        summary: "Open a .cadence, .json, or .cadpkg project via native file dialog",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::OpenProject,
        ))),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.save",
        title: "Save Project",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Save",
        scope: "Session",
        summary: "Save current project atomically to disk",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Save),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.save_as",
        title: "Save Project As…",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Save As",
        scope: "Session",
        summary: "Save current project to a new path via native file dialog",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::SaveProjectAs,
        ))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.save_bundle",
        title: "Save Portable Bundle…",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Bundle",
        scope: "Session",
        summary: "Export a self-contained .cadpkg folder with all referenced samples",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::SaveBundleFolder,
        ))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.export_wav",
        title: "Export Master WAV…",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Export WAV",
        scope: "Session",
        summary: "Render the full arrangement to a stereo WAV file",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::ExportWav { stems: false },
        ))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.export_stems",
        title: "Export Stems WAV…",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Stems",
        scope: "Session",
        summary: "Render separate per-bus stereo WAV stems",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::ExportWav { stems: true },
        ))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.import_external",
        title: "Import External Song…",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Import",
        scope: "Session",
        summary: "Import an external song format into a Cadence project",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::ImportExternal,
        ))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.toggle_auto_takes",
        title: "Toggle Auto-Record Takes",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Auto Takes",
        scope: "Session",
        summary: "Toggle automatic .take.jsonl recording whenever playback runs",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleAutoRecordTakes)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.quit",
        title: "Quit Cadence",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "Quit",
        scope: "Session",
        summary: "Exit Cadence cleanly (prompts Confirm guard if unsaved changes exist)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RequestQuit)),
        show_in_help: true,
        show_in_cluster_footer: false,
    },
];

/// Derived `?` Help sheet entry produced mechanically from [`COMMANDS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpEntrySpec {
    pub chord: &'static str,
    pub category: CommandCategory,
    pub scope: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
}

/// Derived Action Palette entry produced mechanically from [`COMMANDS`].
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteEntrySpec {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub category: CommandCategory,
    pub intent: CommandIntent,
}

/// Derive all `?` Help sheet entries directly from [`COMMANDS`].
pub fn help_entries() -> Vec<HelpEntrySpec> {
    COMMANDS
        .iter()
        .filter(|spec| spec.show_in_help)
        .map(|spec| HelpEntrySpec {
            chord: spec.chord,
            category: spec.category,
            scope: spec.scope,
            title: spec.title,
            summary: spec.summary,
        })
        .collect()
}

/// Derive all non-Ex Action Palette entries directly from [`COMMANDS`].
pub fn palette_entries(project: &Project) -> Vec<PaletteEntrySpec> {
    COMMANDS
        .iter()
        .filter_map(|spec| {
            let pal = spec.palette?;
            let subtitle = if spec.id == "graph.new_macro" {
                format!("Add Macro controller to '{}'", project.meta.title)
            } else {
                spec.summary.to_string()
            };
            let badge = if spec.chord.is_empty() {
                spec.category.label().to_string()
            } else {
                spec.chord.to_string()
            };
            Some(PaletteEntrySpec {
                title: spec.title.to_string(),
                subtitle,
                badge,
                category: spec.category,
                intent: pal.to_intent(),
            })
        })
        .collect()
}

/// Resolve a Cluster/Starfield Map [`KeyEvent`] against the single declarative [`COMMANDS`] table.
pub fn lookup_cluster_command(key: KeyEvent) -> Option<CommandIntent> {
    if key.code == KeyCode::Enter && key.modifiers.contains(KeyModifiers::SHIFT) {
        return Some(CommandIntent::Ui(UiCommand::PromoteAndDiveLens));
    }
    if key.code == KeyCode::Esc {
        return Some(CommandIntent::Ui(UiCommand::SnapFocusToCenter));
    }
    if key.code == KeyCode::BackTab {
        return Some(CommandIntent::Ui(UiCommand::CycleMoon(true)));
    }
    if let Some(dir) = key.compass_roam() {
        return Some(CommandIntent::Ui(UiCommand::RoamCluster(dir)));
    }
    if let Some(dir) = key.compass_commit() {
        return Some(CommandIntent::Ui(UiCommand::CommitSector(dir)));
    }
    let plain = key.plain_char();
    for spec in COMMANDS {
        let matched = match spec.cluster_trigger {
            Some(ClusterTrigger::PlainChar(c)) => plain == Some(c),
            Some(ClusterTrigger::KeyCode(code)) => key.code == code,
            None => false,
        };
        if matched {
            if let Some(pal) = spec.palette {
                return Some(pal.to_intent());
            }
        }
    }
    None
}

/// Determine the exact active interaction surface & sub-mode for footer hint projection.
pub fn active_surface(app: &App) -> ActiveSurface {
    match app.modals.active() {
        Some(ActiveOverlay::Confirm(_)) => ActiveSurface::Confirm,
        Some(ActiveOverlay::Sheet(sheet)) => match &sheet.body {
            SheetBody::TaggedForm { .. } => ActiveSurface::SheetTaggedForm,
            SheetBody::FilterList { query_focused, .. } => {
                if *query_focused {
                    ActiveSurface::SheetFilterQueryFocused
                } else {
                    ActiveSurface::SheetFilterListFocused
                }
            }
        },
        Some(ActiveOverlay::Radial(rad)) => {
            if rad.is_value_entry_open() {
                ActiveSurface::RadialValueEntry
            } else if rad.is_sculpt_mode() {
                ActiveSurface::SculptRadial
            } else {
                ActiveSurface::ActionRadial
            }
        }
        None => {
            if app.nav.pending_attach {
                ActiveSurface::AttachArmed
            } else if app.jam.is_open() {
                ActiveSurface::Jam
            } else if let Some(corner) = app.starfield.focused_moon {
                ActiveSurface::CornerMoon(corner)
            } else if let Some(frame) = app.starfield.active_lens() {
                ActiveSurface::Lens(frame.lens_kind)
            } else if app.leaf.is_open() && app.nav.focus_pane == FocusPane::Drawer {
                match app.leaf.active_mode(app.doc.project(), app.nav.center_id) {
                    Some(LeafMode::PianoRoll(_)) => ActiveSurface::Drawer(DockSurface::PianoRoll),
                    Some(LeafMode::EnsembleStave(_)) => {
                        ActiveSurface::Drawer(DockSurface::EnsembleStave)
                    }
                    Some(LeafMode::Curve(nid)) => {
                        if matches!(
                            app.doc.project().graph.node(nid).map(|n| &n.body),
                            Some(NodeBody::Curve(_))
                        ) {
                            ActiveSurface::Drawer(DockSurface::Curve)
                        } else {
                            ActiveSurface::Drawer(DockSurface::DspPlot)
                        }
                    }
                    Some(LeafMode::Waveform(_)) => ActiveSurface::Drawer(DockSurface::Waveform),
                    Some(LeafMode::SplitStrip(_)) => ActiveSurface::Drawer(DockSurface::SplitStrip),
                    Some(LeafMode::ConsoleStrip) => {
                        ActiveSurface::Drawer(DockSurface::ConsoleStrip)
                    }
                    Some(LeafMode::MacroStrip) => ActiveSurface::Drawer(DockSurface::MacroStrip),
                    None => ActiveSurface::Cluster,
                }
            } else {
                ActiveSurface::Cluster
            }
        }
    }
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
            LensKind::PhraseBloom => vec![
                KeyHint {
                    keys: "h/l",
                    label: "Step",
                },
                KeyHint {
                    keys: "j/k",
                    label: "Pitch",
                },
                KeyHint {
                    keys: "Enter",
                    label: "Toggle",
                },
                KeyHint {
                    keys: "c",
                    label: "Chord",
                },
                KeyHint {
                    keys: "P/L/R",
                    label: "Triad",
                },
                KeyHint {
                    keys: "v",
                    label: "Vel",
                },
                KeyHint {
                    keys: "e",
                    label: "Sculpt",
                },
                KeyHint {
                    keys: "Backspace",
                    label: "Map",
                },
            ],
            LensKind::WaveformSlice => vec![
                KeyHint {
                    keys: "h/l",
                    label: "Slice",
                },
                KeyHint {
                    keys: "Z",
                    label: "Zero-Snap",
                },
                KeyHint {
                    keys: "+/-",
                    label: "Zoom",
                },
                KeyHint {
                    keys: "s/d",
                    label: "Transient/Grid",
                },
                KeyHint {
                    keys: "e",
                    label: "Region",
                },
                KeyHint {
                    keys: "z",
                    label: "Pin/Grp",
                },
                KeyHint {
                    keys: "Backspace",
                    label: "Map",
                },
            ],
            _ => vec![
                KeyHint {
                    keys: "h/l",
                    label: "Select",
                },
                KeyHint {
                    keys: "k/j",
                    label: "Sculpt",
                },
                KeyHint {
                    keys: "e",
                    label: "Radial",
                },
                KeyHint {
                    keys: "Alt+1..4",
                    label: "Moons",
                },
                KeyHint {
                    keys: "Backspace",
                    label: "Map",
                },
            ],
        },
        ActiveSurface::CornerMoon(MoonCorner::TopRight) => vec![
            KeyHint {
                keys: "P/L/R",
                label: "Tonnetz",
            },
            KeyHint {
                keys: "Tab",
                label: "Next Moon",
            },
            KeyHint {
                keys: "Esc",
                label: "Exit Moon",
            },
        ],
        ActiveSurface::CornerMoon(_) => vec![
            KeyHint {
                keys: "h/l",
                label: "Item",
            },
            KeyHint {
                keys: "k/j",
                label: "Sculpt",
            },
            KeyHint {
                keys: "Enter",
                label: "Dive",
            },
            KeyHint {
                keys: "Tab",
                label: "Next Moon",
            },
            KeyHint {
                keys: "Esc",
                label: "Exit Moon",
            },
        ],
        ActiveSurface::AttachArmed => vec![
            KeyHint {
                keys: "h",
                label: "West",
            },
            KeyHint {
                keys: "j",
                label: "South",
            },
            KeyHint {
                keys: "k",
                label: "North",
            },
            KeyHint {
                keys: "l",
                label: "East",
            },
            KeyHint {
                keys: "Esc",
                label: "Cancel",
            },
        ],
        ActiveSurface::SculptRadial => vec![
            KeyHint {
                keys: "Tag",
                label: "Petal",
            },
            KeyHint {
                keys: "h/l",
                label: "Ring",
            },
            KeyHint {
                keys: "k/j",
                label: "Sculpt",
            },
            KeyHint {
                keys: "=",
                label: "Exact",
            },
            KeyHint {
                keys: "W",
                label: "Bind",
            },
            KeyHint {
                keys: "Bksp",
                label: "Reset",
            },
            KeyHint {
                keys: "Esc",
                label: "Done",
            },
        ],
        ActiveSurface::ActionRadial => vec![
            KeyHint {
                keys: "Tag",
                label: "Run",
            },
            KeyHint {
                keys: "h/l",
                label: "Ring",
            },
            KeyHint {
                keys: "Enter",
                label: "Select",
            },
            KeyHint {
                keys: "Esc",
                label: "Close",
            },
        ],
        ActiveSurface::RadialValueEntry => vec![
            KeyHint {
                keys: "Text",
                label: "Value",
            },
            KeyHint {
                keys: "Bksp",
                label: "Delete",
            },
            KeyHint {
                keys: "Enter",
                label: "Apply",
            },
            KeyHint {
                keys: "Esc",
                label: "Cancel",
            },
        ],
        ActiveSurface::Drawer(DockSurface::PianoRoll) => vec![
            KeyHint {
                keys: "hjkl",
                label: "Step/Pitch",
            },
            KeyHint {
                keys: "Enter",
                label: "Note",
            },
            KeyHint {
                keys: "x",
                label: "Delete",
            },
            KeyHint {
                keys: "e",
                label: "Sculpt",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
            KeyHint {
                keys: "Space",
                label: "Play",
            },
        ],
        ActiveSurface::Drawer(DockSurface::EnsembleStave) => vec![
            KeyHint {
                keys: "j/k",
                label: "Lane",
            },
            KeyHint {
                keys: "h/l",
                label: "Step",
            },
            KeyHint {
                keys: "Enter",
                label: "Note",
            },
            KeyHint {
                keys: "x",
                label: "Delete",
            },
            KeyHint {
                keys: "e",
                label: "Sculpt",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
        ],
        ActiveSurface::Drawer(DockSurface::Curve) => vec![
            KeyHint {
                keys: "h/l",
                label: "Point",
            },
            KeyHint {
                keys: "k/j",
                label: "Value",
            },
            KeyHint {
                keys: "s",
                label: "Shape",
            },
            KeyHint {
                keys: "Enter",
                label: "Add",
            },
            KeyHint {
                keys: "x",
                label: "Del",
            },
            KeyHint {
                keys: "e",
                label: "Sculpt",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
        ],
        ActiveSurface::Drawer(DockSurface::DspPlot) => vec![
            KeyHint {
                keys: "h/l",
                label: "Param",
            },
            KeyHint {
                keys: "k/j",
                label: "Adjust",
            },
            KeyHint {
                keys: "K/J",
                label: "Coarse",
            },
            KeyHint {
                keys: "Bksp",
                label: "Reset",
            },
            KeyHint {
                keys: "e",
                label: "Sculpt",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
        ],
        ActiveSurface::Drawer(DockSurface::Waveform) => vec![
            KeyHint {
                keys: "h/l",
                label: "Slice",
            },
            KeyHint {
                keys: "k/j",
                label: "Zoom",
            },
            KeyHint {
                keys: "H/L",
                label: "Pan",
            },
            KeyHint {
                keys: "s/S",
                label: "Slice",
            },
            KeyHint {
                keys: "T/N/R",
                label: "Edit",
            },
            KeyHint {
                keys: "e",
                label: "Region",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
        ],
        ActiveSurface::Drawer(DockSurface::SplitStrip) => vec![
            KeyHint {
                keys: "h/l",
                label: "Zone",
            },
            KeyHint {
                keys: "p",
                label: "Audition",
            },
            KeyHint {
                keys: "m",
                label: "Mute",
            },
            KeyHint {
                keys: "e",
                label: "Route",
            },
            KeyHint {
                keys: "Enter",
                label: "Focus",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
        ],
        ActiveSurface::Drawer(DockSurface::ConsoleStrip) => vec![
            KeyHint {
                keys: "h/l",
                label: "Bus",
            },
            KeyHint {
                keys: "k/j",
                label: "Fader",
            },
            KeyHint {
                keys: "m",
                label: "Mute",
            },
            KeyHint {
                keys: "s",
                label: "Solo",
            },
            KeyHint {
                keys: "Enter",
                label: "Focus",
            },
            KeyHint {
                keys: "e",
                label: "Sculpt",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
        ],
        ActiveSurface::Drawer(DockSurface::MacroStrip) => vec![
            KeyHint {
                keys: "h/l",
                label: "Macro",
            },
            KeyHint {
                keys: "k/j",
                label: "Value",
            },
            KeyHint {
                keys: "Bksp",
                label: "Reset",
            },
            KeyHint {
                keys: "n",
                label: "New",
            },
            KeyHint {
                keys: "i",
                label: "MIDI",
            },
            KeyHint {
                keys: "Enter",
                label: "Focus",
            },
            KeyHint {
                keys: "e",
                label: "Sculpt",
            },
            KeyHint {
                keys: "Tab",
                label: "Cluster",
            },
            KeyHint {
                keys: "o",
                label: "Close",
            },
        ],
        ActiveSurface::Jam => vec![
            KeyHint {
                keys: "z..m,",
                label: "Chromatic",
            },
            KeyHint {
                keys: "1..8",
                label: "Degrees",
            },
            KeyHint {
                keys: "</>",
                label: "Octave",
            },
            KeyHint {
                keys: "-/=",
                label: "Vel",
            },
            KeyHint {
                keys: "'",
                label: "Accent",
            },
            KeyHint {
                keys: "Tab",
                label: "Rig",
            },
            KeyHint {
                keys: ";",
                label: "Exit",
            },
        ],
        ActiveSurface::SheetTaggedForm => vec![
            KeyHint {
                keys: "1..9",
                label: "Tabs",
            },
            KeyHint {
                keys: "j/k",
                label: "Row",
            },
            KeyHint {
                keys: "h/l",
                label: "Adjust",
            },
            KeyHint {
                keys: "Tag",
                label: "Jump",
            },
            KeyHint {
                keys: "Enter",
                label: "Toggle",
            },
            KeyHint {
                keys: "Esc",
                label: "Close",
            },
        ],
        ActiveSurface::SheetFilterListFocused => vec![
            KeyHint {
                keys: "j/k",
                label: "Row",
            },
            KeyHint {
                keys: "h/l",
                label: "Tabs",
            },
            KeyHint {
                keys: "1..9",
                label: "Tabs",
            },
            KeyHint {
                keys: "/",
                label: "Filter",
            },
            KeyHint {
                keys: "Tab",
                label: "Scope",
            },
            KeyHint {
                keys: "Enter",
                label: "Open",
            },
            KeyHint {
                keys: "Esc",
                label: "Close",
            },
        ],
        ActiveSurface::SheetFilterQueryFocused => vec![
            KeyHint {
                keys: "Up/Dn",
                label: "Row",
            },
            KeyHint {
                keys: "Ctrl+j/k",
                label: "Row",
            },
            KeyHint {
                keys: "Ctrl+n/p",
                label: "Row",
            },
            KeyHint {
                keys: "Tab",
                label: "Next",
            },
            KeyHint {
                keys: "Enter",
                label: "Run",
            },
            KeyHint {
                keys: "Esc",
                label: "Back/Close",
            },
        ],
        ActiveSurface::Confirm => vec![
            KeyHint {
                keys: "y/Enter",
                label: "Confirm",
            },
            KeyHint {
                keys: "n/Esc",
                label: "Cancel",
            },
        ],
    }
}

/// Execute either a domain [`Action`] or pure-UI [`UiCommand`] through the single spine.
pub fn execute_command_intent(app: &mut App, intent: CommandIntent) -> AppOutcome {
    match intent {
        CommandIntent::Action(action) => app.run_or_banner(action),
        CommandIntent::Ui(cmd) => execute_ui_command(app, cmd),
    }
}

/// Execute a pure-UI [`UiCommand`] against [`App`].
pub fn execute_ui_command(app: &mut App, cmd: UiCommand) -> AppOutcome {
    let solved = ClusterSolver::solve(app.doc.project(), app.nav.center_id, app.nav.active_section);
    let focus_anchor = || {
        crate::view::RadialAnchor::Cluster(
            solved
                .all_cards()
                .into_iter()
                .find(|c| c.endpoint == app.nav.focus)
                .map_or_else(|| solved.hub.rect.center(), |c| c.rect.center()),
        )
    };

    match cmd {
        UiCommand::RoamCluster(dir) => {
            app.clear_status_toast();
            let before = app.nav.focus;
            let moved = app.nav.roam(dir, &solved);
            if moved && app.nav.focus != before {
                app.starfield.focus_id = app.nav.focus;
            } else {
                let layout =
                    solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
                let at_same_sector_edge = matches!(
                    solved.locate(before),
                    Some((Some(cur_dir), _)) if cur_dir == dir
                );
                if let Some(next) = layout.roam_direction(app.starfield.focus_id, dir) {
                    let allow = if at_same_sector_edge {
                        // At a 1-hop sector boundary, only step further outward along a real wire (never back to Hub).
                        next != solved.hub.endpoint
                            && layout.wires.iter().any(|w| {
                                (w.from == before && w.to == next)
                                    || (w.to == before && w.from == next)
                            })
                    } else {
                        true
                    };
                    if allow {
                        app.set_focus(next);
                    }
                }
            }
            app.empty_outcome()
        }
        UiCommand::CommitSector(dir) => {
            app.clear_status_toast();
            let target_ep = match solved.locate(app.nav.focus) {
                Some((Some(cur_dir), _)) if cur_dir == dir => Some(app.nav.focus),
                _ => solved.sector_cards(dir).first().map(|c| c.endpoint),
            }
            .or_else(|| {
                let layout =
                    solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
                layout.roam_direction(app.starfield.focus_id, dir)
            });
            match target_ep {
                Some(ep) => commit_cluster_endpoint(app, ep),
                None => app.empty_outcome(),
            }
        }
        UiCommand::CommitOrToggleHub => {
            app.clear_status_toast();
            if app.starfield.focus_id != ClusterEndpoint::Node(app.starfield.center_id) {
                return commit_cluster_endpoint(app, app.starfield.focus_id);
            }
            app.dive_active_lens();
            app.empty_outcome()
        }
        UiCommand::PromoteAndDiveLens => {
            app.clear_status_toast();
            let mut out = app.empty_outcome();
            if app.starfield.focus_id != ClusterEndpoint::Node(app.starfield.center_id) {
                out.merge(commit_cluster_endpoint(app, app.starfield.focus_id));
            }
            app.dive_active_lens();
            out
        }
        UiCommand::CycleSibling(delta) => {
            app.clear_status_toast();
            let layout = solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
            if let Some(next) = layout.cycle_sibling(
                ClusterEndpoint::Node(app.starfield.center_id),
                app.starfield.focus_id,
                delta,
            ) {
                app.set_focus(next);
            }
            app.empty_outcome()
        }
        UiCommand::SnapFocusToCenter => {
            app.clear_status_toast();
            if app.starfield.focus_id != ClusterEndpoint::Node(app.starfield.center_id) {
                app.starfield.snap_focus_to_center();
                app.nav.focus = ClusterEndpoint::Node(app.nav.center_id);
            } else if app.leaf.is_open() {
                app.leaf.close();
                app.nav.focus_pane = FocusPane::Cluster;
            } else if app.authoring.cord_source.is_some() {
                app.authoring.cord_source = None;
            }
            app.empty_outcome()
        }
        UiCommand::ZoomFit => {
            app.clear_status_toast();
            let layout = solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
            app.starfield
                .zoom_fit(&layout, STARFIELD_VIEWPORT_W, STARFIELD_VIEWPORT_H);
            app.empty_outcome()
        }
        UiCommand::ZoomOneToOne => {
            app.clear_status_toast();
            app.starfield.zoom_one_to_one();
            app.empty_outcome()
        }
        UiCommand::ZoomStep(delta) => {
            app.clear_status_toast();
            app.starfield.step_zoom(delta);
            app.empty_outcome()
        }
        UiCommand::CenterCamera => {
            app.clear_status_toast();
            let layout = solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
            app.starfield
                .center_camera_on(&layout, ClusterEndpoint::Node(app.starfield.center_id));
            app.empty_outcome()
        }
        UiCommand::ToggleArrangementRibbon => {
            let shown = app.starfield.toggle_ribbon();
            app.set_status_toast(
                if shown {
                    "Arrangement Ribbon: Shown"
                } else {
                    "Arrangement Ribbon: Hidden"
                },
                DEFAULT_TOAST_TTL_SECS,
            );
            app.empty_outcome()
        }
        UiCommand::FocusMoon(corner) => {
            app.starfield.focus_moon(corner);
            app.empty_outcome()
        }
        UiCommand::CycleMoon(reverse) => {
            app.starfield.cycle_moon(reverse);
            app.empty_outcome()
        }
        UiCommand::PopHistory => {
            app.clear_status_toast();
            app.nav.pop_history(app.doc.project());
            app.starfield.promote_center(app.nav.center_id);
            app.starfield.focus_id = app.nav.focus;
            app.empty_outcome()
        }
        UiCommand::ToggleFocusPane => {
            if app.leaf.is_open() {
                app.nav.focus_pane = match app.nav.focus_pane {
                    FocusPane::Cluster => FocusPane::Drawer,
                    FocusPane::Drawer => FocusPane::Cluster,
                };
            } else {
                app.starfield.cycle_moon(false);
            }
            app.empty_outcome()
        }
        UiCommand::ToggleHubDrawer => {
            if app.starfield.mode == WorkspaceMode::Lens {
                app.pop_lens();
            } else if let ClusterEndpoint::FoldedGroup(gid) = app.starfield.focus_id {
                let peeking = app.toggle_peek_folded_group(gid);
                app.set_status_toast(
                    if peeking {
                        "Peeking inside folded group (browse-only)"
                    } else {
                        "Closed folded group peek"
                    },
                    DEFAULT_TOAST_TTL_SECS,
                );
            } else {
                toggle_hub_drawer(app);
            }
            app.empty_outcome()
        }
        UiCommand::CloseDrawer => {
            app.leaf.close();
            app.nav.focus_pane = FocusPane::Cluster;
            app.empty_outcome()
        }
        UiCommand::OpenConsoleStrip => {
            if let Some(master) = app.doc.project().graph.master_bus_id() {
                app.dive_lens_to(master);
            }
            app.empty_outcome()
        }
        UiCommand::OpenMacroStrip => {
            app.leaf.open_macro_strip();
            app.nav.focus_pane = FocusPane::Drawer;
            app.empty_outcome()
        }
        UiCommand::ToggleJamHud => {
            let cmds = app.jam.toggle();
            app.outcome_with_commands(cmds)
        }
        UiCommand::OpenFlashRadial => {
            let layout = solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &solved,
                &layout,
                false,
            ));
            app.empty_outcome()
        }
        UiCommand::OpenFlashTwoHop => {
            let layout = solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &solved,
                &layout,
                true,
            ));
            app.empty_outcome()
        }
        UiCommand::JumpToMaster => {
            app.clear_status_toast();
            if let Some(master) = app.doc.project().graph.master_bus_id() {
                app.commit_center(master);
            }
            app.empty_outcome()
        }
        UiCommand::JumpToStartSection => {
            app.clear_status_toast();
            let start = app.doc.project().start_section;
            app.commit_center(start);
            app.empty_outcome()
        }
        UiCommand::JumpNextSection => jump_relative_section(app, 1),
        UiCommand::JumpPrevSection => jump_relative_section(app, -1),
        UiCommand::OpenSculptRadial => {
            let anchor = focus_anchor();
            let rad = match app.nav.focus {
                ClusterEndpoint::Node(nid) => menus::build_node_sculpt_radial(
                    app.doc.project(),
                    nid,
                    anchor,
                    app.nav.last_sculpted_param,
                ),
                ClusterEndpoint::FoldedGroup(gid) => {
                    menus::build_folded_group_sculpt_radial(app.doc.project(), gid, anchor)
                }
            };
            if let Some(r) = rad {
                app.modals.open_radial(r);
            }
            app.empty_outcome()
        }
        UiCommand::OpenNodeOpsRadial => {
            let target_node = app
                .starfield
                .focus_id
                .as_node()
                .unwrap_or(app.starfield.center_id);
            let focused_wire = (app.nav.focus != solved.hub.endpoint)
                .then(|| {
                    solved
                        .wire_for_neighbor(app.nav.focus)
                        .map(|sw| sw.primary_wire)
                })
                .flatten();
            if let Some(r) = menus::build_node_ops_radial(
                app.doc.project(),
                target_node,
                focused_wire,
                focus_anchor(),
            ) {
                app.modals.open_radial(r);
            }
            app.empty_outcome()
        }
        UiCommand::OpenWireRadial => {
            if app.nav.focus != solved.hub.endpoint {
                if let Some(sw) = solved.wire_for_neighbor(app.nav.focus) {
                    if let Some(r) = topology_menus::build_wire_sculpt_radial(
                        app.doc.project(),
                        sw.primary_wire,
                        sw.midpoint,
                    ) {
                        app.modals.open_radial(r);
                    }
                }
            } else {
                app.modals
                    .open_radial(topology_menus::build_hub_wire_picker_radial(
                        app.doc.project(),
                        app.nav.center_id,
                        focus_anchor(),
                    ));
            }
            app.empty_outcome()
        }
        UiCommand::OpenSpliceRadial => {
            if app.nav.focus == solved.hub.endpoint {
                if let Some(picker) = topology_menus::build_hub_splice_picker_radial(
                    app.doc.project(),
                    app.nav.center_id,
                    &solved,
                    focus_anchor(),
                ) {
                    app.set_status_toast(
                        "Pick a wire to splice (or focus a neighbor with h/j/k/l first)",
                        DEFAULT_TOAST_TTL_SECS,
                    );
                    app.modals.open_radial(picker);
                } else {
                    app.set_status_toast(
                        "No connected wires on Hero to splice — attach or connect a node first (a / w)",
                        DEFAULT_TOAST_TTL_SECS,
                    );
                }
                return app.empty_outcome();
            }
            if let Some(sw) = solved.wire_for_neighbor(app.nav.focus) {
                if let Some(r) = topology_menus::build_splice_radial(
                    app.doc.project(),
                    sw.primary_wire,
                    sw.midpoint,
                ) {
                    app.modals.open_radial(r);
                }
            } else {
                app.set_status_toast(
                    "No direct wire between active Hero and focused node to splice",
                    DEFAULT_TOAST_TTL_SECS,
                );
            }
            app.empty_outcome()
        }
        UiCommand::ArmAttachSector => {
            app.nav.pending_attach = true;
            app.empty_outcome()
        }
        UiCommand::OpenGroupRadial => {
            app.modals.open_radial(global_menus::build_group_radial(
                app.doc.project(),
                app.nav.center_id,
                app.nav.focus,
                app.nav.last_sculpted_param,
                focus_anchor(),
            ));
            app.empty_outcome()
        }
        UiCommand::GroupToggleFold => {
            let Some(gid) = active_group_for_focus(app) else {
                app.status = Some("Focus a Group or group member to fold/unfold".into());
                return app.empty_outcome();
            };
            let was_folded = app.doc.project().graph.group(gid).is_some_and(|g| g.folded);
            let out = app.run_or_banner(Action::ToggleGroupFold { group: gid });
            if !was_folded
                && app
                    .doc
                    .project()
                    .graph
                    .node(app.nav.center_id)
                    .and_then(|n| n.group)
                    == Some(gid)
            {
                step_outside_folded_group(app, gid);
            }
            out
        }
        UiCommand::GroupWrapPoly => {
            let scope = GroupScope::poly_default();
            let members = radial_exec::collect_group_wrap_members(app, &scope);
            app.run_or_banner(Action::WrapGroup {
                name: "Poly Synth".into(),
                scope,
                members,
            })
        }
        UiCommand::GroupWrapVisual => {
            let scope = GroupScope::Visual;
            let members = radial_exec::collect_group_wrap_members(app, &scope);
            app.run_or_banner(Action::WrapGroup {
                name: "Subgraph".into(),
                scope,
                members,
            })
        }
        UiCommand::GroupUnwrap => {
            let Some(gid) = active_group_for_focus(app) else {
                app.status = Some("Focus a Group or group member to unwrap".into());
                return app.empty_outcome();
            };
            app.run_or_banner(Action::UnwrapGroup { group: gid })
        }
        UiCommand::OpenGoRadial => {
            app.modals.open_radial(global_menus::build_go_radial(
                app.doc.project(),
                crate::view::RadialAnchor::Cluster(solved.hub.rect.center()),
            ));
            app.empty_outcome()
        }
        UiCommand::OpenCueRadial => {
            app.modals.open_radial(global_menus::build_cue_radial(
                app.doc.project(),
                crate::view::RadialAnchor::Cluster(solved.hub.rect.center()),
            ));
            app.empty_outcome()
        }
        UiCommand::ClearCue => app.run_or_banner(Action::CueSection {
            section: None,
            pass: None,
        }),
        UiCommand::OpenTransportRadial => {
            app.modals.open_radial(global_menus::build_transport_radial(
                &app.transport,
                crate::view::RadialAnchor::Cluster(solved.hub.rect.center()),
            ));
            app.empty_outcome()
        }
        UiCommand::OpenSheet(req) => {
            app.open_sheet_request(req);
            app.empty_outcome()
        }
        UiCommand::YankCord => {
            if let Err(e) = app.authoring.yank_cord(app.doc.project(), app.nav.focus) {
                app.status = Some(format!("{e:#}"));
            }
            app.empty_outcome()
        }
        UiCommand::PlugCord => {
            let Some(src) = app.authoring.cord_source else {
                return app.empty_outcome();
            };
            match plan_cord_plug(
                app.doc.project(),
                src,
                app.nav.focus,
                app.nav.last_sculpted_param,
            ) {
                Ok(actions) => app.run_or_banner(Action::Transaction { actions }),
                Err(e) => {
                    app.status = Some(format!("{e:#}"));
                    app.empty_outcome()
                }
            }
        }
        UiCommand::ClearHeldCord => {
            app.authoring.cord_source = None;
            app.empty_outcome()
        }
        UiCommand::YankBlueprint => {
            if let Err(e) = app
                .authoring
                .yank_blueprint(app.doc.project(), app.nav.focus)
            {
                app.status = Some(format!("{e:#}"));
            }
            app.empty_outcome()
        }
        UiCommand::PasteBlueprint => paste_yanked_blueprint(app),
        UiCommand::UnplugFocusedWire => match solved.wire_for_neighbor(app.nav.focus) {
            Some(sw) => app.run_or_banner(Action::DisconnectWire {
                wire: sw.primary_wire,
            }),
            None => app.empty_outcome(),
        },
        UiCommand::DissolveFocusedNode => {
            let ClusterEndpoint::Node(nid) = app.nav.focus else {
                return app.empty_outcome();
            };
            let fallback = solved
                .west
                .first()
                .or_else(|| solved.east.first())
                .and_then(|c| c.endpoint.as_node());
            let out = app.run_or_banner(Action::DissolveNode { node: nid });
            if let Some(next_center) = fallback.filter(|_| nid == app.nav.center_id) {
                app.commit_center(next_center);
            }
            app.sanitize_nav();
            out
        }
        UiCommand::DeleteFocusedNode => {
            let ClusterEndpoint::Node(nid) = app.nav.focus else {
                return app.empty_outcome();
            };
            let fallback = solved
                .west
                .first()
                .or_else(|| solved.east.first())
                .and_then(|c| c.endpoint.as_node());
            let out = app.run_or_banner(Action::DeleteNode { node: nid });
            if let Some(next_center) = fallback.filter(|_| nid == app.nav.center_id) {
                app.commit_center(next_center);
            }
            app.sanitize_nav();
            out
        }
        UiCommand::RenameFocusedNode => {
            let anchor = focus_anchor();
            let rad = match app.nav.focus {
                ClusterEndpoint::Node(nid) => {
                    menus::build_rename_node_radial(app.doc.project(), nid, anchor)
                }
                ClusterEndpoint::FoldedGroup(gid) => {
                    menus::build_rename_group_radial(app.doc.project(), gid, anchor)
                }
            };
            if let Some(r) = rad {
                app.modals.open_radial(r);
            }
            app.empty_outcome()
        }
        UiCommand::ToggleFocusedMute => toggle_endpoint_flag(app, app.nav.focus, true),
        UiCommand::ToggleFocusedSolo => toggle_endpoint_flag(app, app.nav.focus, false),
        UiCommand::ClearAllSolos => {
            let actions: Vec<Action> = app
                .doc
                .project()
                .graph
                .nodes()
                .iter()
                .filter_map(|(&nid, n)| {
                    n.solo.then_some(Action::SetNodeSolo {
                        node: nid,
                        solo: false,
                    })
                })
                .collect();
            if actions.is_empty() {
                app.empty_outcome()
            } else {
                app.run_or_banner(Action::Transaction { actions })
            }
        }
        UiCommand::UnmuteAllNodes => {
            let actions: Vec<Action> = app
                .doc
                .project()
                .graph
                .nodes()
                .iter()
                .filter_map(|(&nid, n)| {
                    n.muted.then_some(Action::SetNodeMute {
                        node: nid,
                        muted: false,
                    })
                })
                .collect();
            if actions.is_empty() {
                app.empty_outcome()
            } else {
                app.run_or_banner(Action::Transaction { actions })
            }
        }
        UiCommand::TogglePlay => app.run_or_banner(Action::SetPlay {
            playing: !app.transport.playing,
        }),
        UiCommand::ToggleVamp => app.run_or_banner(Action::SetVamp {
            enabled: !app.transport.vamp,
        }),
        UiCommand::ToggleFollow => app.run_or_banner(Action::SetFollow {
            enabled: !app.transport.follow,
        }),
        UiCommand::ToggleAudition => {
            let next = if app.transport.audition_node.is_some() {
                None
            } else {
                resolve_endpoint_audition_target(app.doc.project(), app.nav.focus)
                    .or(Some(app.nav.center_id))
            };
            app.run_or_banner(Action::AuditionNode { node: next })
        }
        UiCommand::StopAudition => app.stop_audition(),
        UiCommand::ToggleRecord => app.run_or_banner(Action::ToggleAudioRecord { armed: None }),
        UiCommand::RewindTransport => app.run_or_banner(Action::SeekStep { step: 0 }),
        UiCommand::NudgeBpm(delta) => {
            let next = (app.doc.project().meta.bpm + f64::from(delta))
                .clamp(MIN_DEFAULT_BPM, MAX_DEFAULT_BPM);
            app.run_or_banner(Action::SetTempo { bpm: next })
        }
        UiCommand::NudgeSwing(delta_pct) => {
            let next = (app.doc.project().meta.swing + f32::from(delta_pct) * 0.01).clamp(0.0, 0.5);
            app.run_or_banner(Action::SetSwing { swing: next })
        }
        UiCommand::AudioPanic => {
            let mut cmds = app.jam.release_all();
            if app.audition.is_active() {
                let stop_out = app.stop_audition();
                cmds.extend(stop_out.commands);
            }
            cmds.push(HostCommand::AllNotesOff);
            app.status = Some("Audio Panic: All Notes Off".into());
            app.outcome_with_commands(cmds)
        }
        UiCommand::ClearClips => {
            app.status = Some("Cleared meter clip latches".into());
            app.run_or_banner(Action::ClearClips)
        }
        UiCommand::CycleTheme => {
            app.config.theme = match app.config.theme {
                ThemeId::CadenceDark => ThemeId::MidnightNeon,
                ThemeId::MidnightNeon => ThemeId::StudioLight,
                ThemeId::StudioLight => ThemeId::CadenceDark,
            };
            let _ = app.host_io.save_user_config(&app.config);
            app.status = Some(format!("Theme: {}", app.config.theme.label()));
            app.empty_outcome()
        }
        UiCommand::ToggleKeyHints => {
            app.config.show_key_hints = !app.config.show_key_hints;
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        UiCommand::ToggleTopBarCpu => {
            app.config.show_top_bar_cpu = !app.config.show_top_bar_cpu;
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        UiCommand::CycleTopBarMeter => {
            app.config.top_bar_meter = match app.config.top_bar_meter {
                TopBarMeterMode::Auto => TopBarMeterMode::Always,
                TopBarMeterMode::Always => TopBarMeterMode::Off,
                TopBarMeterMode::Off => TopBarMeterMode::Auto,
            };
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        UiCommand::JamOctaveDelta(delta) => {
            app.jam.octave = (app.jam.octave + delta).clamp(0, 7);
            app.status = Some(format!("Jam Octave: C{}", app.jam.octave));
            app.empty_outcome()
        }
        UiCommand::JamVelocityDelta(delta_pct) => {
            app.jam.base_velocity =
                (app.jam.base_velocity + f32::from(delta_pct) * 0.01).clamp(0.1, 1.0);
            app.status = Some(format!(
                "Jam Velocity: {}%",
                (app.jam.base_velocity * 100.0).round() as u32
            ));
            app.empty_outcome()
        }
        UiCommand::JamToggleAccent => {
            app.jam.accent_latch = !app.jam.accent_latch;
            app.status = Some(if app.jam.accent_latch {
                "Jam Accent Latch: ON".into()
            } else {
                "Jam Accent Latch: OFF".into()
            });
            app.empty_outcome()
        }
        UiCommand::JamCycleChord => {
            app.jam.cycle_chord_latch();
            app.status = Some(format!("Jam Chord Latch: {:?}", app.jam.chord_latch));
            app.empty_outcome()
        }
        UiCommand::JamCycleTarget => {
            let target =
                app.jam
                    .cycle_target(app.doc.project(), app.nav.focus, app.nav.center_id, false);
            if let Some(name) = target
                .and_then(|nid| app.doc.project().graph.node(nid))
                .map(|n| n.name.clone())
            {
                app.status = Some(format!("Jam Target: {name}"));
            }
            app.empty_outcome()
        }
        UiCommand::ArmMidiLearnFocused => {
            let target = app
                .nav
                .last_sculpted_param
                .map(|(nid, pid)| ParamTarget::node(nid, pid))
                .or_else(|| {
                    let nid = app.nav.focus.as_node().unwrap_or(app.nav.center_id);
                    app.doc
                        .project()
                        .graph
                        .node(nid)?
                        .body
                        .param_specs()
                        .iter()
                        .find(|s| s.is_modulatable())
                        .map(|s| ParamTarget::node(nid, s.id))
                });
            if let Some(pt) = target {
                app.run_or_banner(Action::ArmMidiLearn {
                    target: Some(MidiTarget::param(pt)),
                })
            } else {
                app.status = Some("No modulatable parameter on focused node for MIDI Learn".into());
                app.empty_outcome()
            }
        }
        UiCommand::ClearMidiLearn => app.run_or_banner(Action::ArmMidiLearn { target: None }),
        UiCommand::TriggerTestTone => app.start_audition(AuditionCommand::TestTone),
        UiCommand::ToggleAutoRecordTakes => {
            app.config.auto_record_takes = !app.config.auto_record_takes;
            let _ = app.host_io.save_user_config(&app.config);
            app.status = Some(if app.config.auto_record_takes {
                "Auto-Record Takes: ON".into()
            } else {
                "Auto-Record Takes: OFF".into()
            });
            app.empty_outcome()
        }
        UiCommand::FilePrompt(kind) => app.outcome_with_commands(vec![file_prompt_command(kind)]),
        UiCommand::RequestNewProject => {
            app.request_destructive(ConfirmAction::NewProject { title: None })
        }
        UiCommand::RequestQuit => app.request_destructive(ConfirmAction::Quit),
    }
}

/// Map a [`FilePromptKind`] to its single authoritative [`HostCommand`] prompt.
#[inline]
pub const fn file_prompt_command(kind: FilePromptKind) -> HostCommand {
    match kind {
        FilePromptKind::OpenProject => HostCommand::PromptOpenProject,
        FilePromptKind::SaveProjectAs => HostCommand::PromptSaveProjectAs,
        FilePromptKind::SaveBundleFolder => HostCommand::PromptPickFolder,
        FilePromptKind::ExportWav { stems } => HostCommand::PromptExportWav { stems },
        FilePromptKind::ImportExternal => HostCommand::PromptImportExternal,
    }
}

fn active_group_for_focus(app: &App) -> Option<cadence_core::graph::GroupId> {
    match app.nav.focus {
        ClusterEndpoint::FoldedGroup(gid) => Some(gid),
        ClusterEndpoint::Node(nid) => app
            .doc
            .project()
            .graph
            .node(nid)
            .and_then(|n| n.group)
            .or_else(|| {
                app.doc
                    .project()
                    .graph
                    .node(app.nav.center_id)
                    .and_then(|n| n.group)
            }),
    }
}

fn jump_relative_section(app: &mut App, delta: isize) -> AppOutcome {
    let sections: Vec<NodeId> = app
        .doc
        .project()
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| matches!(n.body, NodeBody::Section(_)).then_some(nid))
        .collect();
    if sections.is_empty() {
        return app.empty_outcome();
    }
    let cur_idx = sections
        .iter()
        .position(|&s| s == app.nav.active_section)
        .unwrap_or(0) as isize;
    let next = sections[(cur_idx + delta).rem_euclid(sections.len() as isize) as usize];
    app.commit_center(next);
    app.empty_outcome()
}

fn toggle_hub_drawer(app: &mut App) {
    if app.leaf.is_open() {
        app.leaf.close();
        app.nav.focus_pane = FocusPane::Cluster;
    } else {
        app.leaf.open_for_hub();
        app.nav.focus_pane = FocusPane::Drawer;
    }
}

fn toggle_endpoint_flag(app: &mut App, endpoint: ClusterEndpoint, is_mute: bool) -> AppOutcome {
    match endpoint {
        ClusterEndpoint::Node(nid) => {
            let Some(node) = app.doc.project().graph.node(nid) else {
                return app.empty_outcome();
            };
            if is_mute {
                app.run_or_banner(Action::SetNodeMute {
                    node: nid,
                    muted: !node.muted,
                })
            } else {
                app.run_or_banner(Action::SetNodeSolo {
                    node: nid,
                    solo: !node.solo,
                })
            }
        }
        ClusterEndpoint::FoldedGroup(gid) => {
            let Some(group) = app.doc.project().graph.group(gid) else {
                return app.empty_outcome();
            };
            let members: Vec<NodeId> = group.members.iter().copied().collect();
            let next_val = !members.iter().all(|&m| {
                app.doc
                    .project()
                    .graph
                    .node(m)
                    .is_some_and(|n| if is_mute { n.muted } else { n.solo })
            });
            let actions = members
                .into_iter()
                .map(|m| {
                    if is_mute {
                        Action::SetNodeMute {
                            node: m,
                            muted: next_val,
                        }
                    } else {
                        Action::SetNodeSolo {
                            node: m,
                            solo: next_val,
                        }
                    }
                })
                .collect();
            app.run_or_banner(Action::Transaction { actions })
        }
    }
}

fn paste_yanked_blueprint(app: &mut App) -> AppOutcome {
    let Some(preset) = app.authoring.blueprint.clone() else {
        return app.empty_outcome();
    };
    let attach_to = app.nav.focus.as_node().zip(preset.exit_port).and_then(
        |(dst_id, (exit_nid, exit_port))| {
            let exit_body = &preset.graph.node(exit_nid)?.body;
            let dst_body = &app.doc.project().graph.node(dst_id)?.body;
            let (_, in_port, _) = infer_best_connection(
                exit_body,
                (exit_nid, exit_port),
                dst_body,
                dst_id,
                app.nav.last_sculpted_param,
            )
            .ok()?;
            Some((dst_id, in_port))
        },
    );
    app.run_or_banner(Action::InsertPreset { preset, attach_to })
}
