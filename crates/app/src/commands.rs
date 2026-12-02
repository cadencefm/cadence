//! Action-first declarative binding & command registry (`docs/spec/workspace-and-interaction.md` §1.1).
//!
//! Single authoritative catalog that mechanically derives:
//! 1. Cluster key router dispatch (`lookup_cluster_binding` / `execute_command_intent`),
//! 2. Context-sensitive `WorkspaceView.footer_hints: Vec<KeyHint>`,
//! 3. Categorized `?` Help sheet entries, and
//! 4. Non-Ex Action Palette entries (`:` / `Ctrl+Shift+p`) with verified shortcut badges.

use crate::action::{Action, AppOutcome};
use crate::authoring::{infer_best_connection, plan_cord_plug};
use crate::cluster::{ClusterSolver, FocusPane};
use crate::keys::{CompassDir, KeyCode, KeyEvent};
use crate::modal::{ActiveOverlay, ConfirmAction};
use crate::radial::{global_menus, menus, topology_menus, SheetRequest};
use crate::router::commit_cluster_endpoint;
use crate::score_walk::resolve_endpoint_audition_target;
use crate::sheet::SheetBody;
use crate::view::KeyHint;
use crate::App;
use cadence_core::graph::{ClusterEndpoint, MacroSpec, NodeBody, NodeId, Project};

/// Pure-UI focus, drawer, sheet, radial, and confirmation command currency
/// complementing domain [`Action`] mutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiCommand {
    RoamCluster(CompassDir),
    CommitSector(CompassDir),
    CommitOrToggleHub,
    PopHistory,
    ToggleFocusPane,
    ToggleHubDrawer,
    OpenConsoleStrip,
    ToggleJamHud,
    OpenFlashRadial,
    OpenSculptRadial,
    OpenWireRadial,
    OpenSpliceRadial,
    ArmAttachSector,
    OpenGroupRadial,
    OpenGoRadial,
    OpenCueRadial,
    OpenTransportRadial,
    OpenSheet(SheetRequest),
    YankCord,
    PlugCord,
    YankBlueprint,
    PasteBlueprint,
    UnplugFocusedWire,
    DissolveFocusedNode,
    ToggleFocusedMute,
    ToggleFocusedSolo,
    TogglePlay,
    ToggleVamp,
    ToggleFollow,
    ToggleAudition,
    ToggleRecord,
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

/// Exact active surface & sub-mode driving context-sensitive footer hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActiveSurface {
    Cluster,
    AttachArmed,
    SculptRadial,
    ActionRadial,
    RadialValueEntry,
    Drawer,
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

/// Authoritative declarative command & binding catalog.
pub const COMMANDS: &[CommandSpec] = &[
    // --- Navigation ---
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
        summary: "Flash Jump 1-hop / 2-hop (ff) neighborhood via SafeTag",
        cluster_trigger: Some(ClusterTrigger::PlainChar('f')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenFlashRadial)),
        show_in_help: true,
        show_in_cluster_footer: true,
    },
    // --- Editing ---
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
    // --- Topology ---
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
        title: "Group Actions",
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
        id: "cluster.unplug_wire",
        title: "Unplug Active Wire",
        category: CommandCategory::Topology,
        chord: "x",
        short_hint: "Unplug",
        scope: "Wire",
        summary: "Disconnect wire between center Hub and focused neighbor",
        cluster_trigger: Some(ClusterTrigger::PlainChar('x')),
        palette: Some(PaletteCommand::Ui(UiCommand::UnplugFocusedWire)),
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
    // --- Transport ---
    CommandSpec {
        id: "transport.play_pause",
        title: "Play / Pause Transport",
        category: CommandCategory::Transport,
        chord: "Space",
        short_hint: "Play",
        scope: "Global",
        summary: "Toggle Play / Pause transport across radials, docks, and list-focused sheets",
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
        id: "transport.vamp",
        title: "Toggle Vamp (Loop Section)",
        category: CommandCategory::Transport,
        chord: "tv",
        short_hint: "Vamp",
        scope: "Global",
        summary: "Lock playback loop to the active Section",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleVamp)),
        show_in_help: false,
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
        show_in_help: false,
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
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    // --- Surfaces ---
    CommandSpec {
        id: "surface.go",
        title: "Go & Surfaces Radial",
        category: CommandCategory::Surfaces,
        chord: "g",
        short_hint: "Go",
        scope: "Global",
        summary: "Go Radial: Sections, [m] Macros, [b] Console, [s] Browser, [d] Devices, [o] Files, [,] Settings",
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
        id: "surface.console",
        title: "Open Console Strip",
        category: CommandCategory::Surfaces,
        chord: "gb",
        short_hint: "Console",
        scope: "Global",
        summary: "Open the docked Bus Console meter & fader bridge",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenConsoleStrip)),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.macros",
        title: "Open Macros",
        category: CommandCategory::Surfaces,
        chord: "gm",
        short_hint: "Macros",
        scope: "Global",
        summary: "Open song-wide Macros overview",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(SheetRequest::Macros))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.browser",
        title: "Open Sample & Preset Browser",
        category: CommandCategory::Surfaces,
        chord: "gs",
        short_hint: "Browser",
        scope: "Global",
        summary: "Open Sample & Sub-Graph Preset Browser Sheet",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::SampleBrowser {
                target_sampler: None,
            },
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
        summary: "Open Project File Hub (Save, Bundle, Export, Recent)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::FileHub,
        ))),
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.settings",
        title: "Open App Settings",
        category: CommandCategory::Surfaces,
        chord: "g,",
        short_hint: "Settings",
        scope: "Global",
        summary: "Open App Settings Sheet (Theme, Audio, MIDI, Defaults)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::Settings,
        ))),
        show_in_help: false,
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
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "surface.palette",
        title: "Action Palette",
        category: CommandCategory::Surfaces,
        chord: ":",
        short_hint: "Actions",
        scope: "Global",
        summary: "Open searchable Action Palette (: or Ctrl+Shift+p)",
        cluster_trigger: Some(ClusterTrigger::PlainChar(':')),
        palette: None,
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
    // --- Performance ---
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
    // --- Session ---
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
        show_in_help: false,
        show_in_cluster_footer: false,
    },
    CommandSpec {
        id: "session.new",
        title: "New Empty Project",
        category: CommandCategory::Session,
        chord: "",
        short_hint: "New",
        scope: "Session",
        summary: "Start a fresh empty project (prompts if unsaved changes exist)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RequestNewProject)),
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
        summary: "Exit Cadence cleanly (prompts to confirm if unsaved changes exist)",
        cluster_trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RequestQuit)),
        show_in_help: false,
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

/// Resolve a Cluster-surface [`KeyEvent`] against the single declarative [`COMMANDS`] table.
pub fn lookup_cluster_command(key: KeyEvent) -> Option<CommandIntent> {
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
            if spec.id == "surface.palette" {
                return Some(CommandIntent::Ui(UiCommand::OpenSheet(
                    SheetRequest::CommandPalette,
                )));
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
            } else if app.leaf.is_open() && app.nav.focus_pane == FocusPane::Drawer {
                ActiveSurface::Drawer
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
        ActiveSurface::Drawer => vec![
            KeyHint {
                keys: "hjkl",
                label: "Cursor",
            },
            KeyHint {
                keys: "Enter",
                label: "Toggle",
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
                keys: "Tab",
                label: "Scope",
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
            app.nav.roam(dir, &solved);
            app.empty_outcome()
        }
        UiCommand::CommitSector(dir) => {
            let target_ep = match solved.locate(app.nav.focus) {
                Some((Some(cur_dir), _)) if cur_dir == dir => Some(app.nav.focus),
                _ => solved.sector_cards(dir).first().map(|c| c.endpoint),
            };
            match target_ep {
                Some(ep) => commit_cluster_endpoint(app, ep),
                None => app.empty_outcome(),
            }
        }
        UiCommand::CommitOrToggleHub => {
            if app.nav.focus != solved.hub.endpoint {
                return commit_cluster_endpoint(app, app.nav.focus);
            }
            toggle_hub_drawer(app);
            app.empty_outcome()
        }
        UiCommand::PopHistory => {
            app.nav.pop_history(app.doc.project());
            app.empty_outcome()
        }
        UiCommand::ToggleFocusPane => {
            if app.leaf.is_open() {
                app.nav.focus_pane = match app.nav.focus_pane {
                    FocusPane::Cluster => FocusPane::Drawer,
                    FocusPane::Drawer => FocusPane::Cluster,
                };
            }
            app.empty_outcome()
        }
        UiCommand::ToggleHubDrawer => {
            toggle_hub_drawer(app);
            app.empty_outcome()
        }
        UiCommand::OpenConsoleStrip => {
            app.leaf.open_console_strip();
            app.nav.focus_pane = FocusPane::Drawer;
            app.empty_outcome()
        }
        UiCommand::ToggleJamHud => {
            let cmds = app.jam.toggle();
            app.outcome_with_commands(cmds)
        }
        UiCommand::OpenFlashRadial => {
            app.modals
                .open_radial(menus::build_flash_radial(app.doc.project(), &solved, false));
            app.empty_outcome()
        }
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
            let target_wire = if app.nav.focus != solved.hub.endpoint {
                solved.wire_for_neighbor(app.nav.focus)
            } else {
                solved.wires.first()
            };
            if let Some(sw) = target_wire {
                if let Some(r) = topology_menus::build_splice_radial(
                    app.doc.project(),
                    sw.primary_wire,
                    sw.midpoint,
                ) {
                    app.modals.open_radial(r);
                }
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
        UiCommand::OpenTransportRadial => {
            app.modals.open_radial(global_menus::build_transport_radial(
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
                app.nav.commit_node(next_center, app.doc.project());
            }
            out
        }
        UiCommand::ToggleFocusedMute => toggle_endpoint_flag(app, app.nav.focus, true),
        UiCommand::ToggleFocusedSolo => toggle_endpoint_flag(app, app.nav.focus, false),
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
        UiCommand::ToggleRecord => app.run_or_banner(Action::ToggleAudioRecord { armed: None }),
        UiCommand::RequestNewProject => {
            app.request_destructive(ConfirmAction::NewProject { title: None })
        }
        UiCommand::RequestQuit => app.request_destructive(ConfirmAction::Quit),
    }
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
