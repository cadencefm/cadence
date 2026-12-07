//! Action-first declarative binding & command registry (`docs/spec/workspace-and-interaction.md` §1.1).
//!
//! Single authoritative catalog that mechanically derives:
//! 1. Starfield Map & Global Leader key router dispatch (`lookup_cluster_command`, `lookup_global_leader`, `execute_command_intent`),
//! 2. Context-sensitive `WorkspaceView.footer_hints: Vec<KeyHint>` across Map, Lenses, Moons, Radials, Jam, and Sheets,
//! 3. Categorized `?` Help sheet entries across `All` + all 7 `CommandCategory` tabs, and
//! 4. Action Palette entries (`:` / `Ctrl+Shift+p`) including exhaustive `NODE_CREATION_SPECS` across all 25 `NodeBody` kinds.

use crate::action::{Action, AppOutcome, AuditionCommand, HostCommand};
use crate::authoring::{infer_best_connection, plan_cord_plug};
use crate::keys::{CompassDir, KeyCode, KeyEvent, KeyModifiers};
use crate::lens::LensKind;
use crate::midi::MidiTarget;
use crate::modal::{ActiveOverlay, ConfirmAction};
use crate::nav::ordered_macros;
use crate::radial::{global_menus, menus, topology_menus, SheetRequest};
use crate::router::{commit_cluster_endpoint, radial_exec};
use crate::sheet::{FilePromptKind, SheetBody};
use crate::starfield::{
    solve_starfield_with_timeline, MoonCorner, StarfieldLayout, WorkspaceMode,
    STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W,
};
use crate::view::KeyHint;
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::config::{ThemeId, TopBarMeterMode, MAX_DEFAULT_BPM, MIN_DEFAULT_BPM};
use cadence_core::graph::{
    effective_cluster_node, ArpMode, AudioInSpec, BusSpec, ClusterEndpoint, CurveSpec, EuclidSpec,
    GroupScope, MacroSpec, NodeBody, NodeId, NotesSpec, ParamTarget, Project, SectionSpec,
    SplitSpec, TransformOp, TransposeMode, WireId,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};

/// Pure-UI focus, lens, sheet, radial, config, performance, and confirmation command currency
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
    ForkFocusedFilterGroove,
    FreezeFocusedNode,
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
    Jam,
    SheetTaggedForm,
    SheetFilterListFocused,
    SheetFilterQueryFocused,
    Confirm,
}

/// Trigger pattern for direct Map-surface and Global Leader key dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClusterTrigger {
    PlainChar(char),
    KeyCode(KeyCode),
    ShiftKeyCode(KeyCode),
    AltChar(char),
}

/// How an entry builds its executable [`CommandIntent`] for the Action Palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteCommand {
    Ui(UiCommand),
    Undo,
    Redo,
    Save,
    KeepLiveValues,
    ReleaseLiveValues,
    ReloadGrooveBank,
}

impl PaletteCommand {
    pub fn to_intent(self) -> CommandIntent {
        match self {
            Self::Ui(cmd) => CommandIntent::Ui(cmd),
            Self::Undo => CommandIntent::Action(Action::Undo),
            Self::Redo => CommandIntent::Action(Action::Redo),
            Self::Save => CommandIntent::Action(Action::Save { path: None }),
            Self::KeepLiveValues => CommandIntent::Action(Action::KeepLiveValues),
            Self::ReleaseLiveValues => CommandIntent::Action(Action::ReleaseLiveValues),
            Self::ReloadGrooveBank => CommandIntent::Action(Action::ReloadGrooveBank),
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
    pub is_global_leader: bool,
    pub show_in_help: bool,
    pub show_in_cluster_footer: bool,
}

/// Declarative node-creation entry in [`NODE_CREATION_SPECS`] covering all 25 [`NodeBody`] kinds.
#[derive(Clone, Copy)]
pub struct NodeCreationSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub default_name: &'static str,
    pub summary: &'static str,
    pub build: fn(&Project) -> NodeBody,
}

fn build_lock_transform_body(project: &Project) -> NodeBody {
    let target = topology_menus::default_lock_target_for_project(project, None)
        .unwrap_or_else(|| ParamTarget::node(NodeId::new(1).expect("id 1"), BusSpec::PARAM_GAIN));
    NodeBody::Transform(TransformOp::Lock { target })
}

/// Exhaustive catalog of node creation actions covering all 25 [`NodeBody`] variants
/// (plus core `TransformOp` operators and `Group`/`Return` Bus roles).
pub const NODE_CREATION_SPECS: &[NodeCreationSpec] = &[
    NodeCreationSpec {
        id: "node.new_section",
        title: "New Section Node",
        default_name: "Section",
        summary: "Create a song arrangement Section conductor node",
        build: |_| NodeBody::Section(SectionSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_notes",
        title: "New Notes Pattern Node",
        default_name: "Notes",
        summary: "Create a rational 960 PPQ polyphonic Notes generator node",
        build: |_| NodeBody::Notes(NotesSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_euclidean",
        title: "New Euclidean Rhythm Node",
        default_name: "Euclid",
        summary: "Create a Bjorklund Euclidean rhythm generator node",
        build: |_| NodeBody::Euclidean(EuclidSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_curve",
        title: "New Curve Automation Node",
        default_name: "Curve",
        summary: "Create a breakpoint Curve modulation generator node",
        build: |_| NodeBody::Curve(CurveSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_macro",
        title: "New Macro Node",
        default_name: "Macro",
        summary: "Create a song-wide Macro controller node",
        build: |_| NodeBody::Macro(MacroSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_transform_transpose",
        title: "New Transpose Transform Node",
        default_name: "Transpose",
        summary: "Create a Semitone / Scale-Degree Transpose event transform node",
        build: |_| {
            NodeBody::Transform(TransformOp::Transpose {
                amount: 0,
                mode: TransposeMode::Semitones,
            })
        },
    },
    NodeCreationSpec {
        id: "node.new_transform_arp",
        title: "New Arp Transform Node",
        default_name: "Arp",
        summary: "Create an Arpeggiator event transform node",
        build: |_| {
            NodeBody::Transform(TransformOp::Arp {
                mode: ArpMode::Up,
                rate_div: 1,
                octaves: 1,
                gate: 0.75,
            })
        },
    },
    NodeCreationSpec {
        id: "node.new_transform_swing",
        title: "New Swing Transform Node",
        default_name: "Swing",
        summary: "Create a per-stream Swing timing transform node",
        build: |_| NodeBody::Transform(TransformOp::Swing { amount: 0.1 }),
    },
    NodeCreationSpec {
        id: "node.new_transform_ratchet",
        title: "New Ratchet Transform Node",
        default_name: "Ratchet",
        summary: "Create a Ratchet subdivision event transform node",
        build: |_| {
            NodeBody::Transform(TransformOp::Ratchet {
                count: 2,
                decay: 0.0,
            })
        },
    },
    NodeCreationSpec {
        id: "node.new_transform_every",
        title: "New Every Transform Node",
        default_name: "Every",
        summary: "Create a conditional multi-bar Every N-cycle event transform node",
        build: |_| {
            NodeBody::Transform(TransformOp::Every {
                period: 4,
                cycle_hit: 4,
                op: Box::new(TransformOp::Reverse),
            })
        },
    },
    NodeCreationSpec {
        id: "node.new_transform_sample_pitch",
        title: "New SamplePitch Transform Node",
        default_name: "SamplePitch",
        summary: "Create a Curve-driven SamplePitch melody contour transform node",
        build: |_| NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 0 }),
    },
    NodeCreationSpec {
        id: "node.new_transform_lock",
        title: "New Lock Transform Node",
        default_name: "Lock",
        summary: "Create a Control-driven per-hit parameter Lock transform node",
        build: build_lock_transform_body,
    },
    NodeCreationSpec {
        id: "node.new_transform_extract_rhythm",
        title: "New ExtractRhythm Transform Node",
        default_name: "Extract Rhythm",
        summary: "Create an ExtractRhythm transform extracting onset timing onto a fixed pitch",
        build: |_| NodeBody::Transform(TransformOp::ExtractRhythm { pitch_midi: 60 }),
    },
    NodeCreationSpec {
        id: "node.new_transform_extract_contour",
        title: "New ExtractContour Transform Node",
        default_name: "Extract Contour",
        summary: "Create an ExtractContour transform extracting relative melodic pitch contour",
        build: |_| NodeBody::Transform(TransformOp::ExtractContour { anchor_midi: 60 }),
    },
    NodeCreationSpec {
        id: "node.new_variation",
        title: "New Variation Material Node",
        default_name: "Variation",
        summary: "Create a live-linked non-destructive sparse delta Variation node",
        build: |_| NodeBody::Variation(cadence_core::graph::VariationSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_split",
        title: "New Split Pad Router",
        default_name: "Split",
        summary: "Create an Event Split key/velocity/choke router node",
        build: |_| NodeBody::Split(SplitSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_vco",
        title: "New VCO Synth Node",
        default_name: "VCO",
        summary: "Create a bandlimited PolyBLEP VCO oscillator node",
        build: |_| NodeBody::Vco(VcoModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_sampler",
        title: "New Sampler Node",
        default_name: "Sampler",
        summary: "Create a stereo audio Sampler voice node",
        build: |_| NodeBody::Sampler(SamplerModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_noise",
        title: "New Noise Generator Node",
        default_name: "Noise",
        summary: "Create a White / Pink Noise generator node",
        build: |_| NodeBody::Noise(NoiseModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_audio_in",
        title: "New AudioIn Hardware Node",
        default_name: "Audio In",
        summary: "Create a live hardware Audio Input source node",
        build: |_| NodeBody::AudioIn(AudioInSpec::default()),
    },
    NodeCreationSpec {
        id: "node.new_env",
        title: "New Envelope Node",
        default_name: "Env",
        summary: "Create an ADSR / Hold-Decay Envelope modulator node",
        build: |_| NodeBody::Env(EnvModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_lfo",
        title: "New LFO Modulator Node",
        default_name: "LFO",
        summary: "Create a tempo-syncable LFO modulator node",
        build: |_| NodeBody::Lfo(LfoModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_filter",
        title: "New Filter Node",
        default_name: "Filter",
        summary: "Create a multi-mode ZDF Filter DSP node with rhythmic groove envelope",
        build: |_| NodeBody::Filter(FilterModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_drive",
        title: "New Drive Saturator Node",
        default_name: "Drive",
        summary: "Create a Tape / HardClip / Fold Drive waveshaper node",
        build: |_| NodeBody::Drive(DriveModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_lofi",
        title: "New LoFi Node",
        default_name: "LoFi",
        summary: "Create a bit-depth / sample-rate LoFi processor node",
        build: |_| NodeBody::LoFi(LoFiModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_resonator",
        title: "New Resonator Node",
        default_name: "Resonator",
        summary: "Create a physical-modeling modal Resonator node",
        build: |_| NodeBody::Resonator(ResonatorModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_vca",
        title: "New VCA Node",
        default_name: "VCA",
        summary: "Create a Voltage-Controlled Amplifier / Ring Modulator node",
        build: |_| NodeBody::Vca(VcaModule::default()),
    },
    NodeCreationSpec {
        id: "node.new_eq",
        title: "New EQ Node",
        default_name: "EQ",
        summary: "Create a 3-band parametric Equalizer node",
        build: |_| NodeBody::Eq(EqPatch::default()),
    },
    NodeCreationSpec {
        id: "node.new_compressor",
        title: "New Compressor Node",
        default_name: "Comp",
        summary: "Create a soft-knee dynamics Compressor node",
        build: |_| NodeBody::Compressor(CompressorPatch::default()),
    },
    NodeCreationSpec {
        id: "node.new_limiter",
        title: "New Limiter Node",
        default_name: "Limiter",
        summary: "Create a brickwall peak Limiter node",
        build: |_| NodeBody::Limiter(LimiterPatch::default()),
    },
    NodeCreationSpec {
        id: "node.new_delay",
        title: "New Delay Node",
        default_name: "Delay",
        summary: "Create a tempo-sync stereo / ping-pong Delay node",
        build: |_| NodeBody::Delay(DelayPatch::default()),
    },
    NodeCreationSpec {
        id: "node.new_reverb",
        title: "New Reverb Node",
        default_name: "Reverb",
        summary: "Create a stereo algorithmic Reverb node",
        build: |_| NodeBody::Reverb(ReverbPatch::default()),
    },
    NodeCreationSpec {
        id: "node.new_chorus",
        title: "New Chorus Node",
        default_name: "Chorus",
        summary: "Create a quadrature BBD Chorus node",
        build: |_| NodeBody::Chorus(ChorusPatch::default()),
    },
    NodeCreationSpec {
        id: "node.new_group_bus",
        title: "New Group Bus Node",
        default_name: "Bus",
        summary: "Create a stereo mix Group Bus node",
        build: |_| NodeBody::Bus(BusSpec::group()),
    },
    NodeCreationSpec {
        id: "node.new_return_bus",
        title: "New FX Return Bus Node",
        default_name: "Return",
        summary: "Create a stereo FX Return Bus node",
        build: |_| NodeBody::Bus(BusSpec::aux_return()),
    },
];

/// Authoritative declarative command & binding catalog across all 7 categories.
macro_rules! cmd {
    (
        id: $id:literal,
        title: $title:literal,
        category: $cat:ident,
        chord: $chord:literal,
        short_hint: $hint:literal,
        scope: $scope:literal,
        summary: $summary:literal,
        trigger: $trig:expr,
        palette: $pal:expr,
        leader: $leader:literal,
        help: $help:literal,
        footer: $footer:literal $(,)?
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

pub const COMMANDS: &[CommandSpec] = &[
    // =========================================================================
    // 1. Navigation
    // =========================================================================
    cmd! {
        id: "starfield.roam",
        title: "Roam Starfield Neighbors",
        category: Navigation,
        chord: "hjkl",
        short_hint: "Roam",
        scope: "Map / Lens",
        summary: "Roam 2D causal Starfield neighbors or move active Lens cursor",
        trigger: None,
        palette: None,
        leader: false,
        help: true,
        footer: true,
    },
    cmd! {
        id: "starfield.commit_dir",
        title: "Step & Commit Center",
        category: Navigation,
        chord: "HJKL",
        short_hint: "Step",
        scope: "Map",
        summary: "Step in compass direction and immediately promote node to Hero",
        trigger: None,
        palette: None,
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.commit_or_dive",
        title: "Promote Neighbor / Dive Lens",
        category: Navigation,
        chord: "Enter",
        short_hint: "Promote/Dive",
        scope: "Map",
        summary: "Promote focused neighbor to Hero; unfold folded Group or dive into Hero Lens",
        trigger: Some(ClusterTrigger::KeyCode(KeyCode::Enter)),
        palette: Some(PaletteCommand::Ui(UiCommand::CommitOrToggleHub)),
        leader: false,
        help: true,
        footer: true,
    },
    cmd! {
        id: "starfield.promote_and_dive",
        title: "Promote Focused Node & Dive Lens",
        category: Navigation,
        chord: "Shift+Enter",
        short_hint: "Dive",
        scope: "Map",
        summary: "Promote focused neighbor directly to Hero and immediately enter its Full-Stage Lens",
        trigger: Some(ClusterTrigger::ShiftKeyCode(KeyCode::Enter)),
        palette: Some(PaletteCommand::Ui(UiCommand::PromoteAndDiveLens)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.snap_center",
        title: "Snap Focus to Hero / Clear Cord",
        category: Navigation,
        chord: "Esc",
        short_hint: "Center",
        scope: "Map / Lens",
        summary: "Snap roaming cursor back to active Hero, clear held cord, or exit sub-mode/Lens",
        trigger: Some(ClusterTrigger::KeyCode(KeyCode::Esc)),
        palette: Some(PaletteCommand::Ui(UiCommand::SnapFocusToCenter)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.history_back",
        title: "Navigation History Back",
        category: Navigation,
        chord: "Backspace",
        short_hint: "Back",
        scope: "Map / Lens / Radial",
        summary: "Pop Lens stack or navigation history; reset active petal to default in Radial",
        trigger: Some(ClusterTrigger::KeyCode(KeyCode::Backspace)),
        palette: Some(PaletteCommand::Ui(UiCommand::PopHistory)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "workspace.cycle_moon_next",
        title: "Cycle Corner Moons",
        category: Navigation,
        chord: "Tab",
        short_hint: "Moon",
        scope: "Map / Lens / Jam",
        summary: "Cycle focus forward across the four persistent Corner Moons (TL, TR, BL, BR)",
        trigger: Some(ClusterTrigger::KeyCode(KeyCode::Tab)),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFocusPane)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "workspace.cycle_moon_prev",
        title: "Previous Corner Moon",
        category: Navigation,
        chord: "Shift+Tab",
        short_hint: "Prev Moon",
        scope: "Map / Lens",
        summary: "Cycle focus backward across the four persistent Corner Moons",
        trigger: Some(ClusterTrigger::KeyCode(KeyCode::BackTab)),
        palette: Some(PaletteCommand::Ui(UiCommand::CycleMoon(true))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "moon.focus_tl",
        title: "Focus Top-Left Transport Moon",
        category: Navigation,
        chord: "Alt+1",
        short_hint: "TL Moon",
        scope: "Global",
        summary: "Focus Top-Left Transport, Tempo & Master Gain Corner Moon",
        trigger: Some(ClusterTrigger::AltChar('1')),
        palette: Some(PaletteCommand::Ui(UiCommand::FocusMoon(MoonCorner::TopLeft))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "moon.focus_tr",
        title: "Focus Top-Right Tonnetz Moon",
        category: Navigation,
        chord: "Alt+2",
        short_hint: "TR Moon",
        scope: "Global",
        summary: "Focus Top-Right Harmony, Scale & Neo-Riemannian Tonnetz Corner Moon",
        trigger: Some(ClusterTrigger::AltChar('2')),
        palette: Some(PaletteCommand::Ui(UiCommand::FocusMoon(MoonCorner::TopRight))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "moon.focus_bl",
        title: "Focus Bottom-Left Voice Moon",
        category: Navigation,
        chord: "Alt+3",
        short_hint: "BL Moon",
        scope: "Global",
        summary: "Focus Bottom-Left Auto-Follow Downstream Voice Corner Moon",
        trigger: Some(ClusterTrigger::AltChar('3')),
        palette: Some(PaletteCommand::Ui(UiCommand::FocusMoon(MoonCorner::BottomLeft))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "moon.focus_br",
        title: "Focus Bottom-Right Macros Moon",
        category: Navigation,
        chord: "Alt+4",
        short_hint: "BR Moon",
        scope: "Global",
        summary: "Focus Bottom-Right Macros & User-Pinned Parameters Corner Moon",
        trigger: Some(ClusterTrigger::AltChar('4')),
        palette: Some(PaletteCommand::Ui(UiCommand::FocusMoon(MoonCorner::BottomRight))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.flash",
        title: "Flash Jump",
        category: Navigation,
        chord: "f",
        short_hint: "Flash",
        scope: "Map / Lens",
        summary: "Flash Jump across Starfield (1-char & 2-char SafeTag pills) or active Lens handles",
        trigger: Some(ClusterTrigger::PlainChar('f')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenFlashRadial)),
        leader: true,
        help: true,
        footer: true,
    },
    cmd! {
        id: "starfield.flash_two_hop",
        title: "Flash Jump (2-Hop Neighborhood)",
        category: Navigation,
        chord: "ff",
        short_hint: "Flash 2-Hop",
        scope: "Map",
        summary: "Expand Starfield Flash Jump with 2-hop neighborhood priority",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenFlashTwoHop)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "nav.jump_master",
        title: "Jump to Master Bus",
        category: Navigation,
        chord: "",
        short_hint: "Master",
        scope: "Map",
        summary: "Promote the Master output bus to Hero on the Starfield",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpToMaster)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "nav.jump_start_section",
        title: "Jump to Start Section",
        category: Navigation,
        chord: "",
        short_hint: "Start Sec",
        scope: "Map",
        summary: "Promote the project's start Section to Hero on the Starfield",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpToStartSection)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "nav.jump_next_section",
        title: "Jump to Next Section",
        category: Navigation,
        chord: "",
        short_hint: "Next Sec",
        scope: "Map",
        summary: "Commit and focus the next Section in the project",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpNextSection)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "nav.jump_prev_section",
        title: "Jump to Previous Section",
        category: Navigation,
        chord: "",
        short_hint: "Prev Sec",
        scope: "Map",
        summary: "Commit and focus the previous Section in the project",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JumpPrevSection)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "starfield.cycle_sibling_prev",
        title: "Previous Sibling",
        category: Navigation,
        chord: "[",
        short_hint: "Prev Sib",
        scope: "Map",
        summary: "Cycle stationary focus cursor to the previous sibling in the 1-hop ring or rank",
        trigger: Some(ClusterTrigger::PlainChar('[')),
        palette: Some(PaletteCommand::Ui(UiCommand::CycleSibling(-1))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.cycle_sibling_next",
        title: "Next Sibling",
        category: Navigation,
        chord: "]",
        short_hint: "Next Sib",
        scope: "Map",
        summary: "Cycle stationary focus cursor to the next sibling in the 1-hop ring or rank",
        trigger: Some(ClusterTrigger::PlainChar(']')),
        palette: Some(PaletteCommand::Ui(UiCommand::CycleSibling(1))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.zoom_fit",
        title: "Starfield Zoom Fit",
        category: Navigation,
        chord: "0 / g 0",
        short_hint: "Fit",
        scope: "Map",
        summary: "Fit entire causal Starfield into viewport (g 0 exits Lens first)",
        trigger: Some(ClusterTrigger::PlainChar('0')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomFit)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.zoom_one_to_one",
        title: "Starfield Zoom 1.00×",
        category: Navigation,
        chord: "1 / g 1",
        short_hint: "1:1",
        scope: "Map",
        summary: "Reset Starfield camera zoom to 1.00× (g 1 exits Lens first)",
        trigger: Some(ClusterTrigger::PlainChar('1')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomOneToOne)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.zoom_out",
        title: "Starfield Zoom Out",
        category: Navigation,
        chord: "-",
        short_hint: "Zoom -",
        scope: "Map",
        summary: "Step continuous Starfield zoom outward",
        trigger: Some(ClusterTrigger::PlainChar('-')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomStep(-1))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.zoom_in",
        title: "Starfield Zoom In",
        category: Navigation,
        chord: "=",
        short_hint: "Zoom +",
        scope: "Map",
        summary: "Step continuous Starfield zoom inward",
        trigger: Some(ClusterTrigger::PlainChar('=')),
        palette: Some(PaletteCommand::Ui(UiCommand::ZoomStep(1))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.center_camera",
        title: "Center Starfield Camera",
        category: Navigation,
        chord: "Home",
        short_hint: "Center",
        scope: "Map",
        summary: "Re-center Starfield camera pan on active Living Hero",
        trigger: Some(ClusterTrigger::KeyCode(KeyCode::Home)),
        palette: Some(PaletteCommand::Ui(UiCommand::CenterCamera)),
        leader: false,
        help: true,
        footer: false,
    },
    // =========================================================================
    // 2. Editing
    // =========================================================================
    cmd! {
        id: "starfield.sculpt",
        title: "Sculpt Focused Parameters",
        category: Editing,
        chord: "e",
        short_hint: "Sculpt",
        scope: "Node / Note / Slice",
        summary: "Open Sculpt Radial Halo (= exact value, W bind modulation, Backspace reset)",
        trigger: Some(ClusterTrigger::PlainChar('e')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSculptRadial)),
        leader: false,
        help: true,
        footer: true,
    },
    cmd! {
        id: "starfield.wire",
        title: "Sculpt / Connect Wire",
        category: Editing,
        chord: "w",
        short_hint: "Wire",
        scope: "Neighbor / Hero",
        summary: "Wire Sculptor at Bezier midpoint on neighbor; connect existing node on Hero",
        trigger: Some(ClusterTrigger::PlainChar('w')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenWireRadial)),
        leader: false,
        help: true,
        footer: true,
    },
    cmd! {
        id: "starfield.mute",
        title: "Toggle Mute / Bypass",
        category: Editing,
        chord: "m",
        short_hint: "Mute",
        scope: "Focused Node",
        summary: "Toggle Mute / Bypass on focused node or folded group",
        trigger: Some(ClusterTrigger::PlainChar('m')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFocusedMute)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.solo",
        title: "Toggle Solo",
        category: Editing,
        chord: "s",
        short_hint: "Solo",
        scope: "Focused Node",
        summary: "Toggle Solo on focused node or folded group",
        trigger: Some(ClusterTrigger::PlainChar('s')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFocusedSolo)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "editing.rename_node",
        title: "Rename Focused Node / Group",
        category: Editing,
        chord: "",
        short_hint: "Rename",
        scope: "Focused Node",
        summary: "Open inline rename prompt for the focused node or folded group",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RenameFocusedNode)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "editing.delete_node",
        title: "Delete Focused Node (No Heal)",
        category: Editing,
        chord: "",
        short_hint: "Delete",
        scope: "Focused Node",
        summary: "Delete focused node and prune all incident wires without healing",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::DeleteFocusedNode)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.undo",
        title: "Undo",
        category: Editing,
        chord: "u",
        short_hint: "Undo",
        scope: "Global",
        summary: "Undo last edit",
        trigger: Some(ClusterTrigger::PlainChar('u')),
        palette: Some(PaletteCommand::Undo),
        leader: true,
        help: true,
        footer: false,
    },
    cmd! {
        id: "session.redo",
        title: "Redo",
        category: Editing,
        chord: "U",
        short_hint: "Redo",
        scope: "Global",
        summary: "Redo undone edit",
        trigger: Some(ClusterTrigger::PlainChar('U')),
        palette: Some(PaletteCommand::Redo),
        leader: true,
        help: true,
        footer: false,
    },
    cmd! {
        id: "editing.keep_live_values",
        title: "Commit Live Overrides to Project",
        category: Editing,
        chord: "",
        short_hint: "Keep Live",
        scope: "Performance",
        summary: "Write all active temporary live parameter overrides permanently into the graph",
        trigger: None,
        palette: Some(PaletteCommand::KeepLiveValues),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "editing.release_live_values",
        title: "Release Live Overrides",
        category: Editing,
        chord: "",
        short_hint: "Release Live",
        scope: "Performance",
        summary: "Discard all temporary live parameter overrides and revert to authored values",
        trigger: None,
        palette: Some(PaletteCommand::ReleaseLiveValues),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "editing.clear_all_solos",
        title: "Clear All Solos",
        category: Editing,
        chord: "",
        short_hint: "Unsolo All",
        scope: "Graph",
        summary: "Disable solo across every node in the project",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearAllSolos)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "editing.unmute_all",
        title: "Unmute All Nodes",
        category: Editing,
        chord: "",
        short_hint: "Unmute All",
        scope: "Graph",
        summary: "Clear mute/bypass across every node in the project",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::UnmuteAllNodes)),
        leader: false,
        help: false,
        footer: false,
    },
    // =========================================================================
    // 3. Topology
    // =========================================================================
    cmd! {
        id: "starfield.attach",
        title: "Attach Node in Sector",
        category: Topology,
        chord: "a",
        short_hint: "Attach",
        scope: "Map",
        summary: "Arm sector attach (a + h/j/k/l) to create & wire generator, Split, DSP, or modulator",
        trigger: Some(ClusterTrigger::PlainChar('a')),
        palette: Some(PaletteCommand::Ui(UiCommand::ArmAttachSector)),
        leader: false,
        help: true,
        footer: true,
    },
    cmd! {
        id: "starfield.splice",
        title: "Splice Node Inline",
        category: Topology,
        chord: "i",
        short_hint: "Splice",
        scope: "Wire / Node",
        summary: "Splice a domain-valid node inline onto the active wire and sculpt it",
        trigger: Some(ClusterTrigger::PlainChar('i')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSpliceRadial)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.group",
        title: "Group & Pins Radial",
        category: Topology,
        chord: "z",
        short_hint: "Group",
        scope: "Global",
        summary: "Group & Pins Radial: [z] Fold, [p] Poly(8), [g] Visual, [b] Pin Moon, [n] Pin Ring, [u] Unwrap",
        trigger: Some(ClusterTrigger::PlainChar('z')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenGroupRadial)),
        leader: true,
        help: true,
        footer: true,
    },
    cmd! {
        id: "topology.group_fold",
        title: "Fold / Unfold Active Group",
        category: Topology,
        chord: "zz",
        short_hint: "Fold",
        scope: "Map",
        summary: "Toggle folded state on the focused or Hero Group container",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupToggleFold)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "topology.wrap_poly",
        title: "Wrap into Poly(8) Group",
        category: Topology,
        chord: "zp",
        short_hint: "Wrap Poly",
        scope: "Map",
        summary: "Wrap focused voice signal chain into an 8-voice polyphonic Group",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupWrapPoly)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "topology.wrap_visual",
        title: "Wrap into Visual Group",
        category: Topology,
        chord: "zg",
        short_hint: "Wrap Group",
        scope: "Map",
        summary: "Wrap Hero and focused neighbor into a collapsible Visual Group",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupWrapVisual)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "topology.unwrap_group",
        title: "Unwrap Active Group",
        category: Topology,
        chord: "zu",
        short_hint: "Unwrap",
        scope: "Map",
        summary: "Dissolve the active Group container while keeping member nodes intact",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::GroupUnwrap)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.yank_cord",
        title: "Yank Output Cord",
        category: Topology,
        chord: "y",
        short_hint: "Yank",
        scope: "Global Register",
        summary: "Grab live output cord from focused node for plugging elsewhere",
        trigger: Some(ClusterTrigger::PlainChar('y')),
        palette: Some(PaletteCommand::Ui(UiCommand::YankCord)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.plug_cord",
        title: "Plug Held Cord",
        category: Topology,
        chord: "p",
        short_hint: "Plug",
        scope: "Global Register",
        summary: "Plug held output cord as a SmartWire into focused target or parameter",
        trigger: Some(ClusterTrigger::PlainChar('p')),
        palette: Some(PaletteCommand::Ui(UiCommand::PlugCord)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "topology.clear_cord",
        title: "Clear Held Cord Register",
        category: Topology,
        chord: "",
        short_hint: "Drop Cord",
        scope: "Global Register",
        summary: "Release any currently yanked output cord without connecting it",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearHeldCord)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "starfield.yank_blueprint",
        title: "Yank Subgraph Blueprint",
        category: Topology,
        chord: "Y",
        short_hint: "Clone",
        scope: "Global Register",
        summary: "Yank focused node or group blueprint for independent duplication",
        trigger: Some(ClusterTrigger::PlainChar('Y')),
        palette: Some(PaletteCommand::Ui(UiCommand::YankBlueprint)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.paste_blueprint",
        title: "Paste Cloned Blueprint",
        category: Topology,
        chord: "P",
        short_hint: "Paste",
        scope: "Global Register",
        summary: "Duplicate yanked blueprint and wire onto focused target",
        trigger: Some(ClusterTrigger::PlainChar('P')),
        palette: Some(PaletteCommand::Ui(UiCommand::PasteBlueprint)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.node_ops",
        title: "Node Ops Radial",
        category: Topology,
        chord: "x",
        short_hint: "Node Ops",
        scope: "Node",
        summary: "Open structural node operations radial (xx Dissolve, xd Delete, xr Rename, xz Freeze, xf Fork Groove, xw Unplug)",
        trigger: Some(ClusterTrigger::PlainChar('x')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenNodeOpsRadial)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.unplug_wire",
        title: "Unplug Active Wire",
        category: Topology,
        chord: "x w",
        short_hint: "Unplug",
        scope: "Wire",
        summary: "Disconnect wire between active Hero and focused neighbor",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::UnplugFocusedWire)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.dissolve_node",
        title: "Dissolve Node & Heal Wires",
        category: Topology,
        chord: "X",
        short_hint: "Dissolve",
        scope: "Node",
        summary: "Remove focused node and heal upstream -> downstream connections",
        trigger: Some(ClusterTrigger::PlainChar('X')),
        palette: Some(PaletteCommand::Ui(UiCommand::DissolveFocusedNode)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "topology.fork_filter_groove",
        title: "Fork Filter Groove to Notes",
        category: Topology,
        chord: "",
        short_hint: "Fork Groove",
        scope: "Filter",
        summary: "Materialize the focused Filter's active rhythmic groove slot into an editable Notes node wired to TrigIn",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ForkFocusedFilterGroove)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "topology.freeze_events_node",
        title: "Freeze Events to Notes",
        category: Topology,
        chord: "",
        short_hint: "Freeze",
        scope: "Transform / Euclidean",
        summary: "Bake the focused Transform or Euclidean generator chain into an editable 960 PPQ Notes node",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FreezeFocusedNode)),
        leader: false,
        help: false,
        footer: false,
    },
    // =========================================================================
    // 4. Transport
    // =========================================================================
    cmd! {
        id: "transport.play_pause",
        title: "Play / Pause Transport",
        category: Transport,
        chord: "Space",
        short_hint: "Play",
        scope: "Global",
        summary: "Stop active audition or toggle Play / Pause transport across all surfaces",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::TogglePlay)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.radial",
        title: "Transport Radial",
        category: Transport,
        chord: "t",
        short_hint: "Transport",
        scope: "Global",
        summary: "Transport Radial: [p] Play [v] Vamp [f] Follow [u] Audition [r] Rec [b] BPM [s] Swing",
        trigger: Some(ClusterTrigger::PlainChar('t')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenTransportRadial)),
        leader: true,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.cue",
        title: "Cue Section Pass",
        category: Transport,
        chord: "c",
        short_hint: "Cue",
        scope: "Map",
        summary: "Cue quantized jump to any unrolled Section pass or clear cue",
        trigger: Some(ClusterTrigger::PlainChar('c')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenCueRadial)),
        leader: true,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.clear_cue",
        title: "Clear Pending Section Cue",
        category: Transport,
        chord: "cx",
        short_hint: "Clear Cue",
        scope: "Global",
        summary: "Cancel any pending quantized section cue",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearCue)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.vamp",
        title: "Toggle Vamp (Loop Section)",
        category: Transport,
        chord: "tv",
        short_hint: "Vamp",
        scope: "Global",
        summary: "Lock playback loop to the active Section",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleVamp)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.follow",
        title: "Toggle Follow Playhead",
        category: Transport,
        chord: "tf",
        short_hint: "Follow",
        scope: "Global",
        summary: "Follow active Section as transport advances",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleFollow)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.audition",
        title: "Audition Focused Node",
        category: Transport,
        chord: "tu",
        short_hint: "Audition",
        scope: "Global",
        summary: "Toggle isolated audition of focused node or subgraph",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleAudition)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.stop_audition",
        title: "Stop Active Audition",
        category: Transport,
        chord: "",
        short_hint: "Stop Aud",
        scope: "Global",
        summary: "Silence any active isolated node, sample preview, or test-tone audition",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::StopAudition)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.record",
        title: "Arm / Stop Recording",
        category: Transport,
        chord: "tr",
        short_hint: "Record",
        scope: "Global",
        summary: "Toggle audio & live MIDI capture arming",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleRecord)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "transport.rewind",
        title: "Rewind Playhead to Bar 1",
        category: Transport,
        chord: "",
        short_hint: "Rewind",
        scope: "Global",
        summary: "Seek transport clock back to step 0 (start of score)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RewindTransport)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.bpm_up_1",
        title: "Increase Tempo (+1 BPM)",
        category: Transport,
        chord: "",
        short_hint: "BPM +1",
        scope: "Global",
        summary: "Nudge project tempo up by 1 BPM",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(1))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.bpm_down_1",
        title: "Decrease Tempo (-1 BPM)",
        category: Transport,
        chord: "",
        short_hint: "BPM -1",
        scope: "Global",
        summary: "Nudge project tempo down by 1 BPM",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(-1))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.bpm_up_5",
        title: "Increase Tempo (+5 BPM)",
        category: Transport,
        chord: "",
        short_hint: "BPM +5",
        scope: "Global",
        summary: "Nudge project tempo up by 5 BPM",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(5))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.bpm_down_5",
        title: "Decrease Tempo (-5 BPM)",
        category: Transport,
        chord: "",
        short_hint: "BPM -5",
        scope: "Global",
        summary: "Nudge project tempo down by 5 BPM",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeBpm(-5))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.swing_up",
        title: "Increase Global Swing (+5%)",
        category: Transport,
        chord: "",
        short_hint: "Swing +",
        scope: "Global",
        summary: "Increase global shuffle swing by 5%",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeSwing(5))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.swing_down",
        title: "Decrease Global Swing (-5%)",
        category: Transport,
        chord: "",
        short_hint: "Swing -",
        scope: "Global",
        summary: "Decrease global shuffle swing by 5%",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::NudgeSwing(-5))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.panic",
        title: "Audio Panic / All Notes Off",
        category: Transport,
        chord: "",
        short_hint: "Panic",
        scope: "Global",
        summary: "Stop audition, release all held voices, and send All Notes Off",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::AudioPanic)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "transport.clear_clips",
        title: "Clear Meter Clips",
        category: Transport,
        chord: "C",
        short_hint: "Clear Clips",
        scope: "Global",
        summary: "Clear latched clip indicators and peak holds across all mixer buses",
        trigger: Some(ClusterTrigger::PlainChar('C')),
        palette: Some(PaletteCommand::Ui(UiCommand::ClearClips)),
        leader: true,
        help: true,
        footer: false,
    },
    // =========================================================================
    // 5. Surfaces
    // =========================================================================
    cmd! {
        id: "surface.go",
        title: "Go & Surfaces Radial",
        category: Surfaces,
        chord: "g",
        short_hint: "Go",
        scope: "Global",
        summary: "Go Radial: Sections, [m] Macros, [b] Console, [s] Browser, [d] Devices, [o] Files, [,] Settings, [t] Takes",
        trigger: Some(ClusterTrigger::PlainChar('g')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenGoRadial)),
        leader: true,
        help: true,
        footer: true,
    },
    cmd! {
        id: "surface.lens_toggle",
        title: "Toggle Focused Full-Stage Lens",
        category: Surfaces,
        chord: "o",
        short_hint: "Lens",
        scope: "Map / Lens",
        summary: "Dive into or exit the Hero's Full-Stage Graphic Lens (or peek folded Group)",
        trigger: Some(ClusterTrigger::PlainChar('o')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleHubDrawer)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "starfield.toggle_ribbon",
        title: "Toggle Arrangement Ribbon",
        category: Surfaces,
        chord: "g r",
        short_hint: "Ribbon",
        scope: "Global",
        summary: "Show or hide the slim floating Arrangement Ribbon",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleArrangementRibbon)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.console",
        title: "Open Master Soundstage Lens",
        category: Surfaces,
        chord: "gb",
        short_hint: "Master Mix",
        scope: "Global",
        summary: "Dive into the Master Soundstage confluence mixing console Lens",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenConsoleStrip)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.macros",
        title: "Open Macro Soundstage Lens",
        category: Surfaces,
        chord: "gm",
        short_hint: "Macros",
        scope: "Global",
        summary: "Dive into the Macro Soundstage performance Lens (or focus BR Macros Moon)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenMacroStrip)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.browser",
        title: "Open Sample & Preset Browser",
        category: Surfaces,
        chord: "gs",
        short_hint: "Browser",
        scope: "Global",
        summary: "Open Sample, Sub-Graph Preset & Groove Bank Browser Sheet with live PreviewSession",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::SampleBrowser {
                target_sampler: None,
            },
        ))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.presets",
        title: "Open Sub-Graph Preset Browser",
        category: Surfaces,
        chord: "",
        short_hint: "Presets",
        scope: "Global",
        summary: "Open Browser directly on the Sub-Graph Presets & Groove Banks tab",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::PresetBrowser,
        ))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "surface.file_hub",
        title: "Open Project File Hub",
        category: Surfaces,
        chord: "go",
        short_hint: "Files",
        scope: "Global",
        summary: "Open Project File Hub (Open, Browse, Save, Bundle, Export, Import,Groove Banks)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::FileHub,
        ))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.settings",
        title: "Open App Settings",
        category: Surfaces,
        chord: "g,",
        short_hint: "Settings",
        scope: "Global",
        summary: "Open App Settings Sheet (Theme, Audio, MIDI, Directories, Defaults)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::Settings,
        ))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.devices",
        title: "Open Audio & MIDI Devices",
        category: Surfaces,
        chord: "gd",
        short_hint: "Devices",
        scope: "Global",
        summary: "Open Audio & MIDI Devices diagnostic and routing Sheet",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::Devices,
        ))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.song_properties",
        title: "Open Song Properties",
        category: Session,
        chord: "gP",
        short_hint: "Song Props",
        scope: "Global",
        summary: "Edit project title, tempo, time signature, key, scale, swing, end rule, and start section",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::SongProperties,
        ))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.take_journal",
        title: "Open Take Journal",
        category: Surfaces,
        chord: "gt",
        short_hint: "Takes",
        scope: "Global",
        summary: "Open Take Journal Sheet to inspect and replay recorded .take.jsonl takes",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::TakeJournal,
        ))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.palette",
        title: "Open Action Palette",
        category: Surfaces,
        chord: ":",
        short_hint: "Actions",
        scope: "Global",
        summary: "Open searchable Action Palette (: or Ctrl+Shift+p)",
        trigger: Some(ClusterTrigger::PlainChar(':')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(
            SheetRequest::CommandPalette,
        ))),
        leader: true,
        help: true,
        footer: false,
    },
    cmd! {
        id: "surface.help",
        title: "Keymap & Help Reference",
        category: Surfaces,
        chord: "?",
        short_hint: "Help",
        scope: "Global",
        summary: "Open categorized Help & Keymap Reference Sheet",
        trigger: Some(ClusterTrigger::PlainChar('?')),
        palette: Some(PaletteCommand::Ui(UiCommand::OpenSheet(SheetRequest::Help))),
        leader: true,
        help: true,
        footer: true,
    },
    cmd! {
        id: "surface.theme_cycle",
        title: "Cycle Workspace Theme",
        category: Surfaces,
        chord: "",
        short_hint: "Theme",
        scope: "UI",
        summary: "Cycle theme between Cadence Dark, Midnight Neon, and Studio Light",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::CycleTheme)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "surface.toggle_key_hints",
        title: "Toggle Footer Key Hints",
        category: Surfaces,
        chord: "",
        short_hint: "Hints",
        scope: "UI",
        summary: "Show or hide context-sensitive keyboard hints in the footer chrome bar",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleKeyHints)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "surface.toggle_top_bar_cpu",
        title: "Toggle Top Bar CPU Load",
        category: Surfaces,
        chord: "",
        short_hint: "CPU",
        scope: "UI",
        summary: "Show or hide the DSP CPU load pill in the top chrome bar",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleTopBarCpu)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "surface.cycle_top_bar_meter",
        title: "Cycle Top Bar Master Meter",
        category: Surfaces,
        chord: "",
        short_hint: "Meter",
        scope: "UI",
        summary: "Cycle top bar master stereo meter mode (Auto / Always / Off)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::CycleTopBarMeter)),
        leader: false,
        help: false,
        footer: false,
    },
    // =========================================================================
    // 6. Performance
    // =========================================================================
    cmd! {
        id: "performance.jam",
        title: "Toggle Jam Performance HUD",
        category: Performance,
        chord: ";",
        short_hint: "Jam",
        scope: "Global",
        summary: "Toggle Jam Performance HUD (z..m, chromatic, 1..8 scale degrees; also Ctrl+Shift+j)",
        trigger: Some(ClusterTrigger::PlainChar(';')),
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleJamHud)),
        leader: true,
        help: true,
        footer: true,
    },
    cmd! {
        id: "performance.jam_oct_up",
        title: "Jam Octave Up",
        category: Performance,
        chord: "",
        short_hint: "Oct +",
        scope: "Jam HUD",
        summary: "Raise Jam keyboard octave by +1 (up to C7)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamOctaveDelta(1))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.jam_oct_down",
        title: "Jam Octave Down",
        category: Performance,
        chord: "",
        short_hint: "Oct -",
        scope: "Jam HUD",
        summary: "Lower Jam keyboard octave by -1 (down to C0)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamOctaveDelta(-1))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.jam_vel_up",
        title: "Jam Velocity Up (+10%)",
        category: Performance,
        chord: "",
        short_hint: "Vel +",
        scope: "Jam HUD",
        summary: "Increase Jam base note velocity by +10%",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamVelocityDelta(10))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.jam_vel_down",
        title: "Jam Velocity Down (-10%)",
        category: Performance,
        chord: "",
        short_hint: "Vel -",
        scope: "Jam HUD",
        summary: "Decrease Jam base note velocity by -10%",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamVelocityDelta(-10))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.jam_accent",
        title: "Jam Toggle Accent Latch",
        category: Performance,
        chord: "",
        short_hint: "Accent",
        scope: "Jam HUD",
        summary: "Toggle full-velocity (100%) Accent Latch on Jam notes",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamToggleAccent)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.jam_chord",
        title: "Jam Cycle Chord Latch",
        category: Performance,
        chord: "",
        short_hint: "Chord",
        scope: "Jam HUD",
        summary: "Cycle Jam scale-degree chord voicing (Single / Triad / 7th / 5th)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamCycleChord)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.jam_target",
        title: "Jam Cycle Target Rig",
        category: Performance,
        chord: "",
        short_hint: "Target",
        scope: "Jam HUD",
        summary: "Cycle active Jam playable synth or sampler target rig",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::JamCycleTarget)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.midi_learn",
        title: "Arm MIDI Learn on Focused Param",
        category: Performance,
        chord: "",
        short_hint: "MIDI Learn",
        scope: "MIDI",
        summary: "Arm MIDI Learn for the last sculpted or primary parameter of the focused node",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ArmMidiLearnFocused)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.midi_learn_clear",
        title: "Cancel MIDI Learn",
        category: Performance,
        chord: "",
        short_hint: "Clear Learn",
        scope: "MIDI",
        summary: "Disarm active MIDI Learn capture",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ClearMidiLearn)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "performance.test_tone",
        title: "Trigger -12 dBFS Test Tone",
        category: Performance,
        chord: "",
        short_hint: "Test Tone",
        scope: "Audio",
        summary: "Play a brief -12 dBFS calibration sine burst through the audio output",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::TriggerTestTone)),
        leader: false,
        help: false,
        footer: false,
    },
    // =========================================================================
    // 7. Session
    // =========================================================================
    cmd! {
        id: "session.new",
        title: "New Empty Project",
        category: Session,
        chord: "",
        short_hint: "New",
        scope: "Session",
        summary: "Start a fresh empty project (prompts Confirm guard if unsaved changes exist)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RequestNewProject)),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "session.open",
        title: "Open Project…",
        category: Session,
        chord: "",
        short_hint: "Open",
        scope: "Session",
        summary: "Open a .cadence, .json, or .cadpkg project via native file dialog",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::OpenProject,
        ))),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "session.save",
        title: "Save Project",
        category: Session,
        chord: "",
        short_hint: "Save",
        scope: "Session",
        summary: "Save current project atomically to disk",
        trigger: None,
        palette: Some(PaletteCommand::Save),
        leader: false,
        help: true,
        footer: false,
    },
    cmd! {
        id: "session.save_as",
        title: "Save Project As…",
        category: Session,
        chord: "",
        short_hint: "Save As",
        scope: "Session",
        summary: "Save current project to a new path via native file dialog",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::SaveProjectAs,
        ))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.save_bundle",
        title: "Save Portable Bundle…",
        category: Session,
        chord: "",
        short_hint: "Bundle",
        scope: "Session",
        summary: "Export a self-contained .cadpkg folder with all referenced samples",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::SaveBundleFolder,
        ))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.export_wav",
        title: "Export Master WAV…",
        category: Session,
        chord: "",
        short_hint: "Export WAV",
        scope: "Session",
        summary: "Render the full arrangement to a stereo WAV file",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::ExportWav { stems: false },
        ))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.export_stems",
        title: "Export Stems WAV…",
        category: Session,
        chord: "",
        short_hint: "Stems",
        scope: "Session",
        summary: "Render separate per-bus stereo WAV stems",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::ExportWav { stems: true },
        ))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.import_external",
        title: "Import External Song…",
        category: Session,
        chord: "",
        short_hint: "Import",
        scope: "Session",
        summary: "Import an external song format into a Cadence project",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::FilePrompt(
            FilePromptKind::ImportExternal,
        ))),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.reload_groove_bank",
        title: "Reload Filter Groove Bank",
        category: Session,
        chord: "",
        short_hint: "Reload Grooves",
        scope: "Session",
        summary: "Re-discover and reload rhythmic Filter groove banks from disk",
        trigger: None,
        palette: Some(PaletteCommand::ReloadGrooveBank),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.toggle_auto_takes",
        title: "Toggle Auto-Record Takes",
        category: Session,
        chord: "",
        short_hint: "Auto Takes",
        scope: "Session",
        summary: "Toggle automatic .take.jsonl recording whenever playback runs",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::ToggleAutoRecordTakes)),
        leader: false,
        help: false,
        footer: false,
    },
    cmd! {
        id: "session.quit",
        title: "Quit Cadence",
        category: Session,
        chord: "",
        short_hint: "Quit",
        scope: "Session",
        summary: "Exit Cadence cleanly (prompts Confirm guard if unsaved changes exist)",
        trigger: None,
        palette: Some(PaletteCommand::Ui(UiCommand::RequestQuit)),
        leader: false,
        help: true,
        footer: false,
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

/// Derive all Action Palette entries directly from [`COMMANDS`] and [`NODE_CREATION_SPECS`].
pub fn palette_entries(project: &Project) -> Vec<PaletteEntrySpec> {
    let mut entries: Vec<PaletteEntrySpec> = COMMANDS
        .iter()
        .filter_map(|spec| {
            let pal = spec.palette?;
            let badge = if spec.chord.is_empty() {
                spec.category.label().to_string()
            } else {
                spec.chord.to_string()
            };
            Some(PaletteEntrySpec {
                title: spec.title.to_string(),
                subtitle: spec.summary.to_string(),
                badge,
                category: spec.category,
                intent: pal.to_intent(),
            })
        })
        .collect();

    for spec in NODE_CREATION_SPECS {
        let subtitle = if spec.id == "node.new_macro" {
            format!("Add Macro controller to '{}'", project.meta.title)
        } else {
            spec.summary.to_string()
        };
        entries.push(PaletteEntrySpec {
            title: spec.title.to_string(),
            subtitle,
            badge: CommandCategory::Topology.label().to_string(),
            category: CommandCategory::Topology,
            intent: CommandIntent::Action(Action::CreateNode {
                name: spec.default_name.to_string(),
                body: (spec.build)(project),
                group: None,
            }),
        });
    }

    entries
}

fn matches_cluster_trigger(trigger: ClusterTrigger, key: KeyEvent) -> bool {
    match trigger {
        ClusterTrigger::PlainChar(c) => key.plain_char() == Some(c),
        ClusterTrigger::KeyCode(code) => {
            key.code == code
                && !key
                    .modifiers
                    .intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT)
        }
        ClusterTrigger::ShiftKeyCode(code) => {
            key.code == code
                && key.modifiers.contains(KeyModifiers::SHIFT)
                && !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        }
        ClusterTrigger::AltChar(c) => {
            key.modifiers.contains(KeyModifiers::ALT)
                && !key.modifiers.contains(KeyModifiers::CONTROL)
                && key.code == KeyCode::Char(c)
        }
    }
}

/// Resolve an `Alt+1..4` Corner Moon focus shortcut from [`COMMANDS`].
pub fn alt_moon_shortcut(key: KeyEvent) -> Option<MoonCorner> {
    for spec in COMMANDS {
        if let Some(trig @ ClusterTrigger::AltChar(_)) = spec.cluster_trigger {
            if matches_cluster_trigger(trig, key) {
                if let Some(PaletteCommand::Ui(UiCommand::FocusMoon(corner))) = spec.palette {
                    return Some(corner);
                }
            }
        }
    }
    None
}

/// Resolve a Global Leader [`KeyEvent`] directly from [`COMMANDS`].
pub fn lookup_global_leader(key: KeyEvent) -> Option<CommandIntent> {
    for spec in COMMANDS {
        if !spec.is_global_leader {
            continue;
        }
        if let Some(trig) = spec.cluster_trigger {
            if matches_cluster_trigger(trig, key) {
                if let Some(pal) = spec.palette {
                    return Some(pal.to_intent());
                }
            }
        }
    }
    None
}

/// Resolve a Starfield Map [`KeyEvent`] against the single declarative [`COMMANDS`] table.
pub fn lookup_cluster_command(key: KeyEvent) -> Option<CommandIntent> {
    if let Some(dir) = key.compass_roam() {
        return Some(CommandIntent::Ui(UiCommand::RoamCluster(dir)));
    }
    if let Some(dir) = key.compass_commit() {
        return Some(CommandIntent::Ui(UiCommand::CommitSector(dir)));
    }
    for spec in COMMANDS {
        if let Some(trig) = spec.cluster_trigger {
            if matches_cluster_trigger(trig, key) {
                if let Some(pal) = spec.palette {
                    return Some(pal.to_intent());
                }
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
            LensKind::ConductorOrbit => vec![
                KeyHint {
                    keys: "h/l",
                    label: "Part",
                },
                KeyHint {
                    keys: "k/j",
                    label: "Transpose",
                },
                KeyHint {
                    keys: "m",
                    label: "Mute §",
                },
                KeyHint {
                    keys: "a",
                    label: "Activate",
                },
                KeyHint {
                    keys: "Enter",
                    label: "Dive",
                },
                KeyHint {
                    keys: "e",
                    label: "Radial",
                },
                KeyHint {
                    keys: "Backspace",
                    label: "Map",
                },
            ],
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
            LensKind::PolyrhythmMatrix => vec![
                KeyHint {
                    keys: "h/l",
                    label: "Param",
                },
                KeyHint {
                    keys: "k/j",
                    label: "Adjust",
                },
                KeyHint {
                    keys: "r",
                    label: "Rotate",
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
            LensKind::AdsrCurve => vec![
                KeyHint {
                    keys: "h/l",
                    label: "Point/Seg",
                },
                KeyHint {
                    keys: "k/j",
                    label: "Adjust",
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
                    keys: "Backspace",
                    label: "Map",
                },
            ],
            LensKind::SoundstageMacro => vec![
                KeyHint {
                    keys: "h/l",
                    label: "Strip",
                },
                KeyHint {
                    keys: "k/j",
                    label: "Fader",
                },
                KeyHint {
                    keys: "m/s",
                    label: "Mute/Solo",
                },
                KeyHint {
                    keys: "a",
                    label: "Add/Send",
                },
                KeyHint {
                    keys: "Enter",
                    label: "Dive",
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
            LensKind::BodeEq
            | LensKind::Oscilloscope
            | LensKind::TransferGr
            | LensKind::SpaceTapModal
            | LensKind::TransformDiff => vec![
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
                    keys: "e",
                    label: "Sculpt",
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

fn solve_current_starfield(app: &App) -> StarfieldLayout {
    let timeline = app.cached_timeline();
    solve_starfield_with_timeline(
        app.doc.project(),
        app.nav.active_section,
        &app.starfield,
        &timeline,
    )
}

fn starfield_endpoint_anchor(
    layout: &StarfieldLayout,
    ep: ClusterEndpoint,
    fallback: ClusterEndpoint,
) -> crate::view::RadialAnchor {
    layout
        .node_for(ep)
        .or_else(|| layout.node_for(fallback))
        .map_or(crate::view::RadialAnchor::Cluster([0.0, 0.0]), |n| {
            crate::view::RadialAnchor::Cluster(n.projected_rect().center())
        })
}

fn wire_between_endpoints(
    project: &Project,
    layout: &StarfieldLayout,
    center_ep: ClusterEndpoint,
    focus_ep: ClusterEndpoint,
) -> Option<(WireId, [f32; 2])> {
    if center_ep == focus_ep {
        return None;
    }
    if let Some(sw) = layout.wires.iter().find(|w| {
        (w.from == center_ep && w.to == focus_ep) || (w.to == center_ep && w.from == focus_ep)
    }) {
        return Some((sw.wire_id, sw.midpoint));
    }
    for (&wid, w) in project.graph.wires() {
        let center_ctx = center_ep.as_node();
        let from_ep = effective_cluster_node(&project.graph, w.from.0, center_ctx);
        let to_ep = effective_cluster_node(&project.graph, w.to.0, center_ctx);
        if (from_ep == center_ep && to_ep == focus_ep)
            || (to_ep == center_ep && from_ep == focus_ep)
        {
            return Some((wid, [0.0, 0.0]));
        }
    }
    None
}

#[inline]
fn center_endpoint(app: &App) -> ClusterEndpoint {
    let cid = app.nav.center_id;
    effective_cluster_node(&app.doc.project().graph, cid, Some(cid))
}

/// Execute a pure-UI [`UiCommand`] against [`App`].
pub fn execute_ui_command(app: &mut App, cmd: UiCommand) -> AppOutcome {
    match cmd {
        UiCommand::RoamCluster(dir) => {
            app.clear_status_toast();
            let layout = solve_current_starfield(app);
            if let Some(next) = layout.roam_direction(app.starfield.focus_id, dir) {
                app.set_focus(next);
            }
            app.empty_outcome()
        }
        UiCommand::CommitSector(dir) => {
            app.clear_status_toast();
            let layout = solve_current_starfield(app);
            let cid = app.starfield.center_id;
            let center_ep = effective_cluster_node(&app.doc.project().graph, cid, Some(cid));
            let target_ep = if app.starfield.focus_id != center_ep
                && layout.roam_direction(center_ep, dir) == Some(app.starfield.focus_id)
            {
                Some(app.starfield.focus_id)
            } else {
                layout
                    .roam_direction(app.starfield.focus_id, dir)
                    .or_else(|| layout.roam_direction(center_ep, dir))
            };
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
            let layout = solve_current_starfield(app);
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
            } else if app.authoring.cord_source.is_some() {
                app.authoring.cord_source = None;
            }
            app.empty_outcome()
        }
        UiCommand::ZoomFit => {
            app.clear_status_toast();
            let layout = solve_current_starfield(app);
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
            let layout = solve_current_starfield(app);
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
            app.starfield.cycle_moon(false);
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
                app.dive_active_lens();
            }
            app.empty_outcome()
        }
        UiCommand::OpenConsoleStrip => {
            if let Some(master) = app.doc.project().graph.master_bus_id() {
                app.dive_lens_to(master);
            }
            app.empty_outcome()
        }
        UiCommand::OpenMacroStrip => {
            if let Some(&macro_id) = ordered_macros(app.doc.project()).first() {
                app.dive_lens_to(macro_id);
            } else {
                app.starfield.focus_moon(MoonCorner::BottomRight);
            }
            app.empty_outcome()
        }
        UiCommand::ToggleJamHud => {
            let cmds = app.jam.toggle();
            app.outcome_with_commands(cmds)
        }
        UiCommand::OpenFlashRadial => {
            let layout = solve_current_starfield(app);
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &layout,
                app.starfield.center_id,
                false,
            ));
            app.empty_outcome()
        }
        UiCommand::OpenFlashTwoHop => {
            let layout = solve_current_starfield(app);
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &layout,
                app.starfield.center_id,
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
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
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
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            let target_node = app
                .starfield
                .focus_id
                .as_node()
                .unwrap_or(app.starfield.center_id);
            let focused_wire =
                wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus)
                    .map(|(wid, _)| wid);
            if let Some(r) =
                menus::build_node_ops_radial(app.doc.project(), target_node, focused_wire, anchor)
            {
                app.modals.open_radial(r);
            }
            app.empty_outcome()
        }
        UiCommand::OpenWireRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            if app.nav.focus != center_ep {
                if let Some((wid, mid)) =
                    wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus)
                {
                    if let Some(r) =
                        topology_menus::build_wire_sculpt_radial(app.doc.project(), wid, mid)
                    {
                        app.modals.open_radial(r);
                    }
                }
            } else {
                app.modals
                    .open_radial(topology_menus::build_hub_wire_picker_radial(
                        app.doc.project(),
                        app.nav.center_id,
                        anchor,
                    ));
            }
            app.empty_outcome()
        }
        UiCommand::OpenSpliceRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            if app.nav.focus == center_ep {
                if let Some(picker) = topology_menus::build_hub_splice_picker_radial(
                    app.doc.project(),
                    app.nav.center_id,
                    anchor,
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
            if let Some((wid, mid)) =
                wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus)
            {
                if let Some(r) = topology_menus::build_splice_radial(app.doc.project(), wid, mid) {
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
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            app.modals.open_radial(global_menus::build_group_radial(
                app.doc.project(),
                app.nav.center_id,
                app.nav.focus,
                app.nav.last_sculpted_param,
                anchor,
            ));
            app.empty_outcome()
        }
        UiCommand::GroupToggleFold => {
            let Some(gid) = active_group_for_focus(app) else {
                app.status = Some("Focus a Group or group member to fold/unfold".into());
                return app.empty_outcome();
            };
            app.toggle_group_fold_and_step_out(gid)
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
        UiCommand::ForkFocusedFilterGroove => {
            let nid = app.nav.focus.as_node().unwrap_or(app.nav.center_id);
            app.run_or_banner(Action::ForkFilterGroove { filter_node: nid })
        }
        UiCommand::FreezeFocusedNode => {
            let nid = app.nav.focus.as_node().unwrap_or(app.nav.center_id);
            app.run_or_banner(Action::FreezeNode { node: nid })
        }
        UiCommand::OpenGoRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, center_ep, center_ep);
            app.modals
                .open_radial(global_menus::build_go_radial(app.doc.project(), anchor));
            app.empty_outcome()
        }
        UiCommand::OpenCueRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, center_ep, center_ep);
            app.modals
                .open_radial(global_menus::build_cue_radial(app.doc.project(), anchor));
            app.empty_outcome()
        }
        UiCommand::ClearCue => app.run_or_banner(Action::CueSection {
            section: None,
            pass: None,
        }),
        UiCommand::OpenTransportRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, center_ep, center_ep);
            app.modals
                .open_radial(global_menus::build_transport_radial(&app.transport, anchor));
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
        UiCommand::UnplugFocusedWire => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            match wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus) {
                Some((wid, _)) => app.run_or_banner(Action::DisconnectWire { wire: wid }),
                None => app.empty_outcome(),
            }
        }
        UiCommand::DissolveFocusedNode => {
            let ClusterEndpoint::Node(nid) = app.nav.focus else {
                return app.empty_outcome();
            };
            app.delete_or_dissolve_node(nid, true)
        }
        UiCommand::DeleteFocusedNode => {
            let ClusterEndpoint::Node(nid) = app.nav.focus else {
                return app.empty_outcome();
            };
            app.delete_or_dissolve_node(nid, false)
        }
        UiCommand::RenameFocusedNode => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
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
        UiCommand::ToggleAudition => app.toggle_focused_audition(),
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
            let oct = app.jam.step_octave(delta);
            app.status = Some(format!("Jam Octave: C{oct}"));
            app.empty_outcome()
        }
        UiCommand::JamVelocityDelta(delta_pct) => {
            let pct = (app.jam.step_velocity(f32::from(delta_pct) * 0.01) * 100.0).round() as u32;
            app.status = Some(format!("Jam Velocity: {pct}%"));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn all_node_body_samples() -> [NodeBody; 26] {
        [
            NodeBody::Section(SectionSpec::default()),
            NodeBody::Notes(NotesSpec::default()),
            NodeBody::Euclidean(EuclidSpec::default()),
            NodeBody::Curve(CurveSpec::default()),
            NodeBody::Macro(MacroSpec::default()),
            NodeBody::Transform(TransformOp::Reverse),
            NodeBody::Variation(cadence_core::graph::VariationSpec::default()),
            NodeBody::Split(SplitSpec::default()),
            NodeBody::Vco(VcoModule::default()),
            NodeBody::Sampler(SamplerModule::default()),
            NodeBody::Noise(NoiseModule::default()),
            NodeBody::AudioIn(AudioInSpec::default()),
            NodeBody::Env(EnvModule::default()),
            NodeBody::Lfo(LfoModule::default()),
            NodeBody::Filter(FilterModule::default()),
            NodeBody::Drive(DriveModule::default()),
            NodeBody::LoFi(LoFiModule::default()),
            NodeBody::Resonator(ResonatorModule::default()),
            NodeBody::Vca(VcaModule::default()),
            NodeBody::Eq(EqPatch::default()),
            NodeBody::Compressor(CompressorPatch::default()),
            NodeBody::Limiter(LimiterPatch::default()),
            NodeBody::Delay(DelayPatch::default()),
            NodeBody::Reverb(ReverbPatch::default()),
            NodeBody::Chorus(ChorusPatch::default()),
            NodeBody::Bus(BusSpec::group()),
        ]
    }

    #[test]
    fn node_creation_specs_cover_all_node_body_variants_and_validate() {
        let base_project = Project::new("Node Catalog Spec");
        let covered: HashSet<std::mem::Discriminant<NodeBody>> = NODE_CREATION_SPECS
            .iter()
            .map(|spec| std::mem::discriminant(&(spec.build)(&base_project)))
            .collect();

        let expected = all_node_body_samples();
        for sample in &expected {
            assert!(
                covered.contains(&std::mem::discriminant(sample)),
                "NODE_CREATION_SPECS is missing NodeBody variant {}",
                sample.kind_label()
            );
        }
        assert_eq!(covered.len(), expected.len());

        for spec in NODE_CREATION_SPECS {
            let mut proj = Project::new("Validate Creation");
            let body = (spec.build)(&proj);
            proj.graph
                .insert_node(spec.default_name, body)
                .expect("insert created node");
            proj.validate()
                .unwrap_or_else(|e| panic!("{} failed Project::validate: {e:#}", spec.id));
        }
    }

    #[test]
    fn global_leaders_in_commands_table_all_have_triggers_and_palettes() {
        let leaders: Vec<&CommandSpec> = COMMANDS.iter().filter(|s| s.is_global_leader).collect();
        assert!(!leaders.is_empty());
        for spec in leaders {
            assert!(
                spec.cluster_trigger.is_some() && spec.palette.is_some(),
                "Global leader {} must define both cluster_trigger and palette",
                spec.id
            );
        }
    }
}
