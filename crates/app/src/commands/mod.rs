//! Action-first declarative binding & command registry (`docs/spec/workspace-and-interaction.md` §1.1).
//!
//! Single authoritative catalog that mechanically derives:
//! 1. Starfield Map & Global Leader key router dispatch (`lookup_cluster_command`, `lookup_global_leader`, `execute_command_intent`),
//! 2. Context-sensitive `WorkspaceView.footer_hints: Vec<KeyHint>` across Map, Lenses, Moons, Radials, Jam, and Sheets,
//! 3. Categorized `?` Help sheet entries across `All` + all 7 `CommandCategory` tabs, and
//! 4. Action Palette entries (`:` / `Ctrl+Shift+p`) including exhaustive `NODE_CREATION_SPECS` across all 26 `NodeBody` kinds.

mod exec;
mod registry;

pub use exec::{execute_command_intent, execute_ui_command};
pub use registry::{footer_hints_for, COMMANDS};

use crate::action::{Action, HostCommand};
use crate::keys::{CompassDir, KeyCode, KeyEvent, KeyModifiers};
use crate::lens::LensKind;
use crate::modal::ActiveOverlay;
use crate::radial::{topology_menus, SheetRequest};
use crate::sheet::{FilePromptKind, SheetBody};
use crate::starfield::MoonCorner;
use crate::App;
use cadence_core::graph::{
    ArpMode, AudioInSpec, BusSpec, CurveSpec, EuclidSpec, MacroSpec, NodeBody, NodeId, NotesSpec,
    ParamTarget, Project, SectionSpec, SplitSpec, TransformOp, TransposeMode, VariationSpec,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};

/// Pure-UI focus, lens, sheet, radial, config, performance, and confirmation command currency
/// complementing direct domain [`Action`] mutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiCommand {
    RoamCluster(CompassDir),
    CommitSector(CompassDir),
    CommitOrDiveLens,
    PromoteAndDiveLens,
    CycleSibling(isize),
    SnapFocusToCenter,
    ZoomFit,
    ZoomOneToOne,
    ZoomStep(i8),
    CenterCamera,
    ToggleArrangementRibbon,
    ToggleMixFocus,
    ToggleInlineProvenance,
    FocusMoon(MoonCorner),
    CycleMoon(bool),
    PopHistory,
    ToggleLensOrPeek,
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
    NudgeBpm(i16),
    NudgeSwing(i8),
    AudioPanic,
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
    LensMacro,
    LensSplit,
    CornerMoon(MoonCorner),
    AttachArmed,
    SculptRadial,
    ActionRadial,
    RadialValueEntry,
    Jam,
    Provenance,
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

/// Const-constructible intent builder for declarative [`COMMANDS`] entries.
#[derive(Clone, Copy)]
pub enum PaletteCommand {
    Ui(UiCommand),
    Action(fn() -> Action),
}

impl std::fmt::Debug for PaletteCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ui(cmd) => f.debug_tuple("Ui").field(cmd).finish(),
            Self::Action(_) => f.write_str("Action(..)"),
        }
    }
}

impl PaletteCommand {
    #[inline]
    pub fn to_intent(self) -> CommandIntent {
        match self {
            Self::Ui(cmd) => CommandIntent::Ui(cmd),
            Self::Action(build) => CommandIntent::Action(build()),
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

/// Declarative node-creation entry in [`NODE_CREATION_SPECS`] covering all 26 [`NodeBody`] kinds.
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

macro_rules! node_spec {
    ($id:literal, $title:literal, $name:literal, $summary:literal, $build:expr) => {
        NodeCreationSpec {
            id: $id,
            title: $title,
            default_name: $name,
            summary: $summary,
            build: $build,
        }
    };
}

/// Exhaustive catalog of node creation actions covering all 26 [`NodeBody`] variants
/// (plus core `TransformOp` operators and `Group`/`Return` Bus roles).
pub const NODE_CREATION_SPECS: &[NodeCreationSpec] = &[
    node_spec!(
        "node.new_section",
        "New Section Node",
        "Section",
        "Create a song arrangement Section conductor node",
        |_| NodeBody::Section(SectionSpec::default())
    ),
    node_spec!(
        "node.new_notes",
        "New Notes Pattern Node",
        "Notes",
        "Create a rational 960 PPQ polyphonic Notes generator node",
        |_| NodeBody::Notes(NotesSpec::default())
    ),
    node_spec!(
        "node.new_euclidean",
        "New Euclidean Rhythm Node",
        "Euclid",
        "Create a Bjorklund Euclidean rhythm generator node",
        |_| NodeBody::Euclidean(EuclidSpec::default())
    ),
    node_spec!(
        "node.new_curve",
        "New Curve Automation Node",
        "Curve",
        "Create a breakpoint Curve modulation generator node",
        |_| NodeBody::Curve(CurveSpec::default())
    ),
    node_spec!(
        "node.new_macro",
        "New Macro Node",
        "Macro",
        "Create a song-wide Macro controller node",
        |_| NodeBody::Macro(MacroSpec::default())
    ),
    node_spec!(
        "node.new_transform_transpose",
        "New Transpose Transform Node",
        "Transpose",
        "Create a Semitone / Scale-Degree Transpose event transform node",
        |_| NodeBody::Transform(TransformOp::Transpose {
            amount: 0,
            mode: TransposeMode::Semitones
        })
    ),
    node_spec!(
        "node.new_transform_arp",
        "New Arp Transform Node",
        "Arp",
        "Create an Arpeggiator event transform node",
        |_| NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::Up,
            rate_div: 1,
            octaves: 1,
            gate: 0.75
        })
    ),
    node_spec!(
        "node.new_transform_swing",
        "New Swing Transform Node",
        "Swing",
        "Create a per-stream Swing timing transform node",
        |_| NodeBody::Transform(TransformOp::Swing { amount: 0.1 })
    ),
    node_spec!(
        "node.new_transform_ratchet",
        "New Ratchet Transform Node",
        "Ratchet",
        "Create a Ratchet subdivision event transform node",
        |_| NodeBody::Transform(TransformOp::Ratchet {
            count: 2,
            decay: 0.0
        })
    ),
    node_spec!(
        "node.new_transform_every",
        "New Every Transform Node",
        "Every",
        "Create a conditional multi-bar Every N-cycle event transform node",
        |_| NodeBody::Transform(TransformOp::Every {
            period: 4,
            cycle_hit: 4,
            op: Box::new(TransformOp::Reverse)
        })
    ),
    node_spec!(
        "node.new_transform_sample_pitch",
        "New SamplePitch Transform Node",
        "SamplePitch",
        "Create a Curve-driven SamplePitch melody contour transform node",
        |_| NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 0 })
    ),
    node_spec!(
        "node.new_transform_lock",
        "New Lock Transform Node",
        "Lock",
        "Create a Control-driven per-hit parameter Lock transform node",
        build_lock_transform_body
    ),
    node_spec!(
        "node.new_transform_extract_rhythm",
        "New ExtractRhythm Transform Node",
        "Extract Rhythm",
        "Create an ExtractRhythm transform extracting onset timing onto a fixed pitch",
        |_| NodeBody::Transform(TransformOp::ExtractRhythm { pitch_midi: 60 })
    ),
    node_spec!(
        "node.new_transform_extract_contour",
        "New ExtractContour Transform Node",
        "Extract Contour",
        "Create an ExtractContour transform extracting relative melodic pitch contour",
        |_| NodeBody::Transform(TransformOp::ExtractContour { anchor_midi: 60 })
    ),
    node_spec!(
        "node.new_variation",
        "New Variation Material Node",
        "Variation",
        "Create a live-linked non-destructive sparse delta Variation node",
        |_| NodeBody::Variation(VariationSpec::default())
    ),
    node_spec!(
        "node.new_split",
        "New Split Pad Router",
        "Split",
        "Create an Event Split key/velocity/choke router node",
        |_| NodeBody::Split(SplitSpec::default())
    ),
    node_spec!(
        "node.new_vco",
        "New VCO Synth Node",
        "VCO",
        "Create a bandlimited PolyBLEP VCO oscillator node",
        |_| NodeBody::Vco(VcoModule::default())
    ),
    node_spec!(
        "node.new_sampler",
        "New Sampler Node",
        "Sampler",
        "Create a stereo audio Sampler voice node",
        |_| NodeBody::Sampler(SamplerModule::default())
    ),
    node_spec!(
        "node.new_noise",
        "New Noise Generator Node",
        "Noise",
        "Create a White / Pink Noise generator node",
        |_| NodeBody::Noise(NoiseModule::default())
    ),
    node_spec!(
        "node.new_audio_in",
        "New AudioIn Hardware Node",
        "Audio In",
        "Create a live hardware Audio Input source node",
        |_| NodeBody::AudioIn(AudioInSpec::default())
    ),
    node_spec!(
        "node.new_env",
        "New Envelope Node",
        "Env",
        "Create an ADSR / Hold-Decay Envelope modulator node",
        |_| NodeBody::Env(EnvModule::default())
    ),
    node_spec!(
        "node.new_lfo",
        "New LFO Modulator Node",
        "LFO",
        "Create a tempo-syncable LFO modulator node",
        |_| NodeBody::Lfo(LfoModule::default())
    ),
    node_spec!(
        "node.new_filter",
        "New Filter Node",
        "Filter",
        "Create a multi-mode ZDF Filter DSP node with rhythmic groove envelope",
        |_| NodeBody::Filter(FilterModule::default())
    ),
    node_spec!(
        "node.new_drive",
        "New Drive Saturator Node",
        "Drive",
        "Create a Tape / HardClip / Fold Drive waveshaper node",
        |_| NodeBody::Drive(DriveModule::default())
    ),
    node_spec!(
        "node.new_lofi",
        "New LoFi Node",
        "LoFi",
        "Create a bit-depth / sample-rate LoFi processor node",
        |_| NodeBody::LoFi(LoFiModule::default())
    ),
    node_spec!(
        "node.new_resonator",
        "New Resonator Node",
        "Resonator",
        "Create a physical-modeling modal Resonator node",
        |_| NodeBody::Resonator(ResonatorModule::default())
    ),
    node_spec!(
        "node.new_vca",
        "New VCA Node",
        "VCA",
        "Create a Voltage-Controlled Amplifier / Ring Modulator node",
        |_| NodeBody::Vca(VcaModule::default())
    ),
    node_spec!(
        "node.new_eq",
        "New EQ Node",
        "EQ",
        "Create a 3-band parametric Equalizer node",
        |_| NodeBody::Eq(EqPatch::default())
    ),
    node_spec!(
        "node.new_compressor",
        "New Compressor Node",
        "Comp",
        "Create a soft-knee dynamics Compressor node",
        |_| NodeBody::Compressor(CompressorPatch::default())
    ),
    node_spec!(
        "node.new_limiter",
        "New Limiter Node",
        "Limiter",
        "Create a brickwall peak Limiter node",
        |_| NodeBody::Limiter(LimiterPatch::default())
    ),
    node_spec!(
        "node.new_delay",
        "New Delay Node",
        "Delay",
        "Create a tempo-sync stereo / ping-pong Delay node",
        |_| NodeBody::Delay(DelayPatch::default())
    ),
    node_spec!(
        "node.new_reverb",
        "New Reverb Node",
        "Reverb",
        "Create a stereo algorithmic Reverb node",
        |_| NodeBody::Reverb(ReverbPatch::default())
    ),
    node_spec!(
        "node.new_chorus",
        "New Chorus Node",
        "Chorus",
        "Create a quadrature BBD Chorus node",
        |_| NodeBody::Chorus(ChorusPatch::default())
    ),
    node_spec!(
        "node.new_group_bus",
        "New Group Bus Node",
        "Bus",
        "Create a stereo mix Group Bus node",
        |_| NodeBody::Bus(BusSpec::group())
    ),
    node_spec!(
        "node.new_return_bus",
        "New FX Return Bus Node",
        "Return",
        "Create a stereo FX Return Bus node",
        |_| NodeBody::Bus(BusSpec::aux_return())
    ),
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
            } else if app.starfield.provenance.is_some() {
                ActiveSurface::Provenance
            } else if let Some(corner) = app.starfield.focused_moon {
                ActiveSurface::CornerMoon(corner)
            } else if let Some(frame) = app.starfield.active_lens() {
                if frame.lens_kind == LensKind::SoundstageMacro {
                    match app.doc.project().graph.node(frame.node_id).map(|n| &n.body) {
                        Some(NodeBody::Macro(_)) => ActiveSurface::LensMacro,
                        Some(NodeBody::Split(_)) => ActiveSurface::LensSplit,
                        _ => ActiveSurface::Lens(frame.lens_kind),
                    }
                } else {
                    ActiveSurface::Lens(frame.lens_kind)
                }
            } else {
                ActiveSurface::Cluster
            }
        }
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
            NodeBody::Variation(VariationSpec::default()),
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
