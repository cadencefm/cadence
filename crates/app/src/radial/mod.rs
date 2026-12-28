//! Unified tethered Capsule Radial engine (`OverlayView::Radial`) uniting element Sculpt
//! parameter sliders + contextual Actions (`;` / `Right-Click`), per-parameter `;` bind
//! sub-rings (`Assign Macro ▸`, `MIDI Learn`, `Modulation Curve ▸`), and global leader
//! radials (`g`, `t`, `z`, `v`, `Alt+Enter` Stage, `m` Interpolation).

mod builders;
mod exec;
mod leaders;

use crate::drafts::WorkflowKind;
use crate::layout::{DeckKind, TileId};
use crate::pointer::HoveredContext;
use crate::verbs::ObjectCommand;
use crate::{ArrangeView, ChainSite, SampleEditOp, StageChoice};
use cadence_core::material::Id;
use cadence_core::mixer::{EffectKindTag, RackRef};
use cadence_core::params::{ParamRef, ValueMode};
use cadence_core::rack::ModuleKindTag;

impl RadialCommand {
    /// Whether this item edits at the cursor of a lens, or opens an editor for what is selected
    /// there. Choosing it moves focus and selection to where the menu was opened. Every other
    /// item names all it acts on, so the player stays where they were.
    fn works_in_lens(&self) -> bool {
        match self {
            Self::ToggleFoldSharedLanes
            | Self::CreateAndPlacePatternOnLane { .. }
            | Self::PlaceExistingOnLane { .. }
            | Self::OpenCreateChooser
            | Self::NewEuclideanNode
            | Self::QuantizePatternNotes { .. }
            | Self::PatternTransform { .. }
            | Self::TogglePatternGhosts
            | Self::PatternVoicing { .. }
            | Self::PatternStackVoice
            | Self::PatternTonnetz { .. }
            | Self::PatternTieMerge
            | Self::PatternTupletSplit { .. }
            | Self::PatternNoteTweak { .. }
            | Self::InsertPatternNote { .. }
            | Self::DeletePatternNote { .. }
            | Self::ToggleRhythmStep { .. }
            | Self::ClearRhythmStep { .. }
            | Self::DeleteValuePoint { .. }
            | Self::ClearPatternPitchRow { .. }
            | Self::SetValueInterpolation(_)
            | Self::TogglePhraseBloom
            | Self::TogglePatternEditScope
            | Self::FreezeNode { .. }
            | Self::InspectNode { .. }
            | Self::BranchPattern { .. }
            | Self::AssignValueToParam { .. }
            | Self::SampleProcess {
                op: SampleEditOp::FadeIn { .. } | SampleEditOp::FadeOut { .. },
                ..
            }
            | Self::BrowseSamples
            | Self::SampleBrowseAssign
            | Self::ShowModLinks
            | Self::OpenLinksMenu
            | Self::BeginWorkflow(_)
            | Self::FollowSource
            | Self::NavigateEdge { .. }
            | Self::KeepTakeSelection
            | Self::WindowCycleFocus
            | Self::WindowZoomActive
            | Self::WindowTogglePin
            | Self::WindowCloseDeck
            | Self::WindowOnlyDeck
            | Self::WindowFocusDir(_)
            | Self::WindowZoomView(_)
            | Self::WindowZoomViewReset
            | Self::SetArrangeView(_)
            | Self::SetRackTab(_)
            | Self::SetGraphMode(_)
            | Self::SetDevicesTab(_)
            | Self::AddTileKind(_) => true,
            Self::Object(_)
            | Self::OpenArrangePlacement { .. }
            | Self::InspectPlacement { .. }
            | Self::WrapPlacement { .. }
            | Self::OpenWrapPlacementForm { .. }
            | Self::ForkPlacement { .. }
            | Self::OwnSectionBlock { .. }
            | Self::RevertSectionBlock { .. }
            | Self::ClearPlacementExceptions { .. }
            | Self::DuplicatePlacement { .. }
            | Self::BounceLane { .. }
            | Self::OpenChainStage { .. }
            | Self::WrapChainStage { .. }
            | Self::UnwrapChainStage { .. }
            | Self::AuditionLane { .. }
            | Self::OpenRack { .. }
            | Self::EditSection { .. }
            | Self::AppendSectionPass { .. }
            | Self::CreateRootMaterial { .. }
            | Self::OpenMaterialInPattern { .. }
            | Self::PlaceMaterialOnSelectedLane { .. }
            | Self::AddMaterialToLaunch { .. }
            | Self::EditNodeDefinition { .. }
            | Self::DerivePattern { .. }
            | Self::ForkNode { .. }
            | Self::AuditionNode { .. }
            | Self::SetNodeValueMode { .. }
            | Self::RackAddModule { .. }
            | Self::RackTogglePinModule { .. }
            | Self::BrowseRackSamples { .. }
            | Self::OpenPresetBrowser { .. }
            | Self::AuditionRack { .. }
            | Self::RackAddZone { .. }
            | Self::RackOpenWaveform { .. }
            | Self::RouteRack { .. }
            | Self::OpenGrooveBrowser { .. }
            | Self::ForkGroove { .. }
            | Self::MoveEffect { .. }
            | Self::MoveEffectRack { .. }
            | Self::AddEffect { .. }
            | Self::AddRackModulator { .. }
            | Self::CycleRackModulatorTriggerLane { .. }
            | Self::AddRackModLink { .. }
            | Self::FocusRackChain { .. }
            | Self::AddBusRack
            | Self::AddDuck { .. }
            | Self::CreateSend { .. }
            | Self::ClearRackMeters { .. }
            | Self::SampleAudition { .. }
            | Self::SampleDetectTransients { .. }
            | Self::SampleEqualGridSlice { .. }
            | Self::SampleRenameSlice { .. }
            | Self::SampleClearSlices { .. }
            | Self::SampleProcess { .. }
            | Self::SampleBuildPadKit { .. }
            | Self::SampleWriteRiff { .. }
            | Self::BankOpenPattern { .. }
            | Self::BankAudition { .. }
            | Self::GraphOpenNode(_)
            | Self::MacroAddBinding { .. }
            | Self::ClearMacro { .. }
            | Self::InvertMacroBinding { .. }
            | Self::ToggleRackPin { .. }
            | Self::MidiLearnParam { .. }
            | Self::BindParamToMacro { .. }
            | Self::AttachModulation { .. }
            | Self::UnlinkAllModulations { .. }
            | Self::ResetParamDefault { .. }
            | Self::ExactParamInput { .. }
            | Self::GoDeck(_)
            | Self::ToggleOutputMonitor
            | Self::EnterJam
            | Self::OpenFileHub
            | Self::OpenSongProperties
            | Self::OpenSettings
            | Self::Transport(_)
            | Self::WindowLayoutPreset(_)
            | Self::OpenSectionDetail { .. }
            | Self::FinishStaging(_)
            | Self::ResetDeckZoom { .. }
            | Self::OpenPalette
            | Self::OpenHelp
            | Self::SetTileKind { .. }
            | Self::ClearPattern { .. }
            | Self::DiscardTake
            | Self::DevicesRescan
            | Self::DevicesRestartAudio
            | Self::DevicesAudioPanic
            | Self::DevicesSaveConfig => false,
        }
    }
}

/// Hard maximum capsule petals rendered on any single radial ring.
/// Lists exceeding 8 items automatically chunk into 7 primary petals + a `"More ▸"` sub-ring.
pub const MAX_RADIAL_PETALS: usize = 8;

/// Keys reserved for radial grammar (`0` reset, `=` exact entry, `Space` activate) and never
/// assigned as petal `SafeTag`s.
pub const RESERVED_RADIAL_TAGS: [char; 3] = ['0', '=', ' '];

/// Ordered pool of stationary left-hand mnemonics (`1..5`, `Q W E R T`, `A S D F G`, `Z X C V`)
/// shared across all Target/Bind Pies and Global Cursor Pies.
pub const SAFE_LEFT_HAND_TAGS: &[char] = &[
    '1', '2', '3', '4', '5', 'w', 'e', 'r', 't', 'a', 's', 'd', 'f', 'g', 'z', 'x', 'c', 'v', 'q',
];

pub(crate) const DYNAMIC_PETAL_TAGS: &[char] = SAFE_LEFT_HAND_TAGS;

const OVERFLOW_CANDIDATE_TAGS: &[char] = &['v', 'c', 'x', 'z', 'g', '5', '4'];

/// True when `tag` belongs to the validated left-hand cluster (`1..5`, `Q W E R T`, `A S D F G`,
/// `Z X C V`) and does not collide with [`RESERVED_RADIAL_TAGS`].
#[inline]
pub const fn is_safe_radial_tag(tag: char) -> bool {
    let lower = tag.to_ascii_lowercase();
    matches!(
        lower,
        '1' | '2'
            | '3'
            | '4'
            | '5'
            | 'q'
            | 'w'
            | 'e'
            | 'r'
            | 't'
            | 'a'
            | 's'
            | 'd'
            | 'f'
            | 'g'
            | 'z'
            | 'x'
            | 'c'
            | 'v'
    )
}

/// Validated 1-character left-hand mnemonic tag enforcing [`SAFE_LEFT_HAND_TAGS`] at construction time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SafeTag(char);

impl SafeTag {
    /// Construct a validated left-hand mnemonic tag (canonicalized to lowercase), returning `None`
    /// for reserved or right-hand keys so automatic left-hand tag assignment kicks in cleanly.
    #[inline]
    pub const fn new(c: char) -> Option<Self> {
        let lower = c.to_ascii_lowercase();
        if is_safe_radial_tag(lower) {
            Some(Self(lower))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_char(self) -> char {
        self.0
    }
}

#[inline]
pub(crate) fn dynamic_petal_tag(idx: usize) -> Option<char> {
    DYNAMIC_PETAL_TAGS.get(idx).copied()
}

/// How the active radial menu was summoned (controls viewport anchoring in the GPU renderer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialOrigin {
    /// Summoned from the keyboard (`;`, `g`, `t`, `z`, `v`); anchors over the focused stage.
    Keyboard,
    /// Summoned by pointer right-click at logical viewport coordinates `(x, y)`.
    Pointer { x: f32, y: f32 },
}

/// Global pie radials unified onto the Capsule Radial system (`G`, `T`, `Z`, `V`, `Alt+Enter` Stage).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RadialLeader {
    Go,
    Transport,
    Window,
    Lens,
    Stage,
    Interpolation,
}

impl RadialLeader {
    pub const fn mode_name(self) -> &'static str {
        match self {
            Self::Go => "GO",
            Self::Transport => "TRANSPORT",
            Self::Window => "LAYOUT",
            Self::Lens => "LENS",
            Self::Stage => "STAGE",
            Self::Interpolation => "INTERPOLATION",
        }
    }
}

/// Authoritative domain entity or global leader targeted by an open Capsule Radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialTarget {
    Leader(RadialLeader),
    ArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    ArrangeLane {
        lane_id: Id,
    },
    ArrangeSection {
        instance_id: Id,
    },
    PatternStep {
        node_id: Id,
        step: usize,
    },
    MaterialNode {
        node_id: Id,
    },
    NewMaterial {
        tile: Option<TileId>,
    },
    RackModule {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    RackCable {
        rack_id: Id,
        zone_id: u16,
        cable_id: u16,
    },
    VoiceRack {
        rack_id: Id,
    },
    RackZone {
        rack_id: Id,
        zone_id: u16,
    },
    Effect {
        rack: RackRef,
        device_id: Id,
    },
    AddRackEffect {
        rack: RackRef,
    },
    AddRackModulator {
        rack: RackRef,
    },
    RackModulator {
        rack: RackRef,
        modulator: u16,
    },
    AddRackModLink {
        rack: RackRef,
        modulator: u16,
    },
    MixerRack {
        rack: RackRef,
    },
    Sample {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        slice_index: Option<usize>,
    },
    Bank {
        lane_idx: usize,
        slot_idx: Option<usize>,
    },
    GraphNode {
        is_composition: bool,
        col: usize,
        row: usize,
    },
    MacroSlot {
        index: u8,
    },
    ChainStage {
        site: ChainSite,
        node_id: Id,
        curve_id: Option<Id>,
    },
    FocusedParam {
        address: ParamRef,
    },
    TileLens {
        tile: TileId,
    },
    AddTile,
    BranchPattern {
        tile: Option<TileId>,
        node_id: Id,
    },
    DeckGeneric {
        deck: DeckKind,
    },
}

/// One-click / one-key wrap transform presets offered on Arrange placements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementQuickWrap {
    TransposeUpOctave,
    TransposeDownOctave,
    Reverse,
    Swing,
    Chance,
    RatchetDouble,
}

/// Per-event Note Sculpt parameter field exposed directly on the Pattern `Notes` `;` radial top ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteSculptField {
    Velocity,
    Gate,
    Probability,
}

impl NoteSculptField {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Velocity => "Velocity",
            Self::Gate => "Gate",
            Self::Probability => "Probability",
        }
    }
}

/// One-click / one-key note-step expression tweaks offered inside the Pattern Note radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternNoteTweak {
    VelocityUp,
    VelocityDown,
    GateUp,
    CycleCondition,
    CycleConditionPrev,
    ProbabilityDown,
    RetriggerUp,
    OffsetFineUp,
}

/// Non-destructive child branch presets offered by `+ Branch` in the Pattern Material Tree & radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchPatternPreset {
    Variation,
    TransposeUpOctave,
    TransposeDownOctave,
    Arp,
    Shift,
    Swing,
    Chance,
    Reverse,
    Ratchet,
}

/// Standalone root material type created from the Pattern Material Tree `+ New` radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootMaterialKind {
    Notes,
    Rhythm,
    Values,
}

/// Scope of note timing/length quantization executed from the Pattern `Notes` radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuantizeMode {
    Start,
    Gate,
    Both,
}

/// One-click / one-key in-place transforms offered inside the Pattern radial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternQuickTransform {
    Transpose(i8),
    Reverse,
    Invert,
    DoubleLength,
    HalveLength,
}

/// Executable semantic action attached to a [`RadialPetalKind::Action`] petal.
#[derive(Clone, Debug, PartialEq)]
pub enum RadialCommand {
    Object(ObjectCommand),

    // ── Arrange Placement ──
    OpenArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    InspectPlacement {
        placement_id: Id,
    },
    WrapPlacement {
        placement_id: Id,
        wrap: PlacementQuickWrap,
    },
    OpenWrapPlacementForm {
        placement_id: Id,
    },
    ForkPlacement {
        placement_id: Id,
    },
    OwnSectionBlock {
        placement_id: Id,
        start_step: u32,
    },
    RevertSectionBlock {
        placement_id: Id,
    },
    ClearPlacementExceptions {
        placement_id: Id,
    },
    DuplicatePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    BounceLane {
        lane_id: Id,
    },

    // ── Chain Stage ──
    OpenChainStage {
        node_id: Id,
    },
    WrapChainStage {
        site: ChainSite,
    },
    UnwrapChainStage {
        site: ChainSite,
        node_id: Id,
    },

    // ── Arrange Lane ──
    /// Quick-place or create material directly on an Arrange lane.
    CreateAndPlacePatternOnLane {
        lane_id: Id,
        step: u32,
    },
    PlaceExistingOnLane {
        lane_id: Id,
        step: u32,
    },
    AuditionLane {
        lane_id: Id,
    },
    OpenRack {
        rack: RackRef,
    },
    ToggleFoldSharedLanes,

    // ── Arrange Section ──
    EditSection {
        section_id: Id,
    },
    AppendSectionPass {
        section_id: Id,
    },

    // ── Pattern ──
    /// Create a fresh standalone root material from the Pattern Material Tree (`+ New`).
    CreateRootMaterial {
        tile: Option<TileId>,
        kind: RootMaterialKind,
    },
    /// Open the full create / generator chooser (`C`) for advanced algebra/generators.
    OpenCreateChooser,
    /// Quantize note start micro-timing and/or gate lengths to the step grid.
    QuantizePatternNotes {
        node_id: Id,
        step: usize,
        mode: QuantizeMode,
    },
    /// Open a Material node in the Pattern Lens from Bank / Material radial.
    OpenMaterialInPattern {
        node_id: Id,
    },
    /// Place a Material node onto the currently selected Arrange lane at cursor bar.
    PlaceMaterialOnSelectedLane {
        node_id: Id,
    },
    /// Add a Material node as a launch slot on the currently selected Bank lane.
    AddMaterialToLaunch {
        node_id: Id,
    },
    EditNodeDefinition {
        node_id: Id,
    },
    PatternTransform {
        node_id: Id,
        op: PatternQuickTransform,
    },
    DerivePattern {
        node_id: Id,
    },
    ForkNode {
        node_id: Id,
    },
    AuditionNode {
        node_id: Id,
    },
    TogglePatternGhosts,
    PatternVoicing {
        op: crate::phrase_bloom::PhraseVoicingOp,
    },
    PatternStackVoice,
    PatternTonnetz {
        op: cadence_core::music::NeoRiemannianOp,
    },
    PatternTieMerge,
    PatternTupletSplit {
        divisor: u8,
    },
    PatternNoteTweak {
        step: usize,
        tweak: PatternNoteTweak,
    },
    InsertPatternNote {
        step: usize,
    },
    DeletePatternNote {
        step: usize,
    },
    ToggleRhythmStep {
        node_id: Id,
        step: usize,
    },
    ClearRhythmStep {
        node_id: Id,
        step: usize,
    },
    NewEuclideanNode,
    SetNodeValueMode {
        node_id: Id,
        mode: ValueMode,
    },
    DeleteValuePoint {
        node_id: Id,
        step: usize,
    },
    AssignValueToParam {
        node_id: Id,
    },
    FreezeNode {
        node_id: Id,
    },
    InspectNode {
        node_id: Id,
    },

    // ── Rack Module / Cable / Zone ──
    RackAddModule {
        rack_id: Id,
        zone_id: u16,
        kind: ModuleKindTag,
    },
    RackTogglePinModule {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    BrowseRackSamples {
        rack_id: Id,
    },
    OpenPresetBrowser {
        rack_id: Id,
    },
    AuditionRack {
        rack_id: Id,
    },
    RackAddZone {
        rack_id: Id,
    },
    BrowseSamples,
    RackOpenWaveform {
        rack_id: Id,
    },
    RouteRack {
        rack_id: Id,
    },

    // ── Effect ──
    OpenGrooveBrowser {
        device_id: Id,
    },
    ForkGroove {
        device_id: Id,
    },
    MoveEffect {
        device_id: Id,
        delta: isize,
    },
    MoveEffectRack {
        device_id: Id,
    },
    ShowModLinks,
    AddEffect {
        rack: RackRef,
        kind: EffectKindTag,
    },
    AddRackModulator {
        rack: RackRef,
        kind: cadence_core::mixer::RackModKindTag,
    },
    CycleRackModulatorTriggerLane {
        rack: RackRef,
        modulator: u16,
    },
    AddRackModLink {
        rack: RackRef,
        from_mod: u16,
        target: cadence_core::mixer::RackModTarget,
    },
    FocusRackChain {
        rack: RackRef,
        focus: crate::RackChainFocus,
    },

    // ── Mixer Rack Strip ──
    AddBusRack,
    AddDuck {
        target: RackRef,
    },
    CreateSend {
        rack: RackRef,
    },
    ClearRackMeters {
        rack: RackRef,
    },

    // ── Sample Deck ──
    SampleAudition {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        slice_index: Option<usize>,
    },
    SampleDetectTransients {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleEqualGridSlice {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleRenameSlice {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        slice_index: usize,
    },
    SampleClearSlices {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleProcess {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        op: SampleEditOp,
    },
    SampleBuildPadKit {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleWriteRiff {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    },
    SampleBrowseAssign,

    // ── Bank ──
    BankOpenPattern {
        lane_idx: usize,
        slot_idx: Option<usize>,
    },
    BankAudition {
        lane_idx: usize,
        slot_idx: Option<usize>,
    },

    // ── Graph ──
    GraphOpenNode(crate::view::GraphTarget),

    // ── Macros & Per-Parameter Bindings ──
    MacroAddBinding {
        index: u8,
    },
    ClearMacro {
        index: u8,
    },
    InvertMacroBinding {
        index: u8,
        binding: usize,
    },
    ToggleRackPin {
        address: ParamRef,
    },
    MidiLearnParam {
        address: ParamRef,
    },
    BindParamToMacro {
        address: ParamRef,
        slot: u8,
    },
    AttachModulation {
        address: ParamRef,
        node: Option<Id>,
    },
    UnlinkAllModulations {
        address: ParamRef,
    },
    ResetParamDefault {
        address: ParamRef,
    },
    ExactParamInput {
        address: ParamRef,
    },

    // ── Global Leader Commands (`g`, `t`, `z`, `v`, Stage, Interpolation) ──
    GoDeck(DeckKind),
    ToggleOutputMonitor,
    EnterJam,
    OpenFileHub,
    OpenLinksMenu,
    OpenSongProperties,
    OpenSettings,
    FollowSource,
    NavigateEdge {
        end: bool,
    },
    Transport(crate::TransportCommand),
    WindowCycleFocus,
    WindowZoomActive,
    WindowTogglePin,
    WindowCloseDeck,
    WindowOnlyDeck,
    WindowFocusDir(crate::layout::Direction),
    WindowZoomView(i8),
    WindowZoomViewReset,
    WindowLayoutPreset(u8),
    SetArrangeView(ArrangeView),
    SetRackTab(crate::RackTab),
    SetGraphMode(crate::GraphMode),
    SetDevicesTab(crate::DevicesTab),
    TogglePhraseBloom,
    TogglePatternEditScope,
    OpenSectionDetail {
        instance_id: Id,
    },
    FinishStaging(StageChoice),
    SetValueInterpolation(Option<ValueMode>),

    // ── Shared / Generic ──
    BeginWorkflow(WorkflowKind),
    ResetDeckZoom {
        deck: DeckKind,
    },
    OpenPalette,
    OpenHelp,
    SetTileKind {
        tile: TileId,
        kind: DeckKind,
    },
    AddTileKind(DeckKind),
    BranchPattern {
        tile: Option<TileId>,
        node_id: Id,
        preset: BranchPatternPreset,
    },
    ClearPattern {
        node_id: Id,
    },
    ClearPatternPitchRow {
        node_id: Id,
        midi: u8,
    },
    KeepTakeSelection,
    DiscardTake,
    DevicesRescan,
    DevicesRestartAudio,
    DevicesAudioPanic,
    DevicesSaveConfig,
}

/// Semantic kind of one petal on a [`RadialRing`].
#[derive(Clone, Debug, PartialEq)]
pub enum RadialPetalKind {
    Action {
        command: RadialCommand,
        badge: Option<String>,
        destructive: bool,
    },
    SubRing {
        title: String,
        petals: Vec<RadialPetal>,
    },
    Sculpt {
        address: ParamRef,
        label_override: Option<String>,
        disabled: bool,
    },
    NoteSculpt {
        node_id: Id,
        step: usize,
        field: NoteSculptField,
    },
}

/// One petal on a [`RadialRing`] (`<= 8` petals per ring).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialPetal {
    pub tag: Option<char>,
    pub label: String,
    pub kind: RadialPetalKind,
}

impl RadialPetal {
    pub fn action(
        tag: char,
        label: impl Into<String>,
        command: RadialCommand,
        badge: Option<String>,
        destructive: bool,
    ) -> Self {
        Self {
            tag: SafeTag::new(tag).map(SafeTag::as_char),
            label: label.into(),
            kind: RadialPetalKind::Action {
                command,
                badge,
                destructive,
            },
        }
    }

    pub fn subring(
        tag: char,
        label: impl Into<String>,
        title: impl Into<String>,
        petals: Vec<RadialPetal>,
    ) -> Self {
        let title_str = title.into();
        let capped = cap_petals_with_overflow(petals, &title_str);
        Self {
            tag: SafeTag::new(tag).map(SafeTag::as_char),
            label: label.into(),
            kind: RadialPetalKind::SubRing {
                title: title_str,
                petals: capped,
            },
        }
    }

    pub fn sculpt(
        tag: Option<char>,
        label: impl Into<String>,
        address: ParamRef,
        label_override: Option<String>,
        disabled: bool,
    ) -> Self {
        Self {
            tag: tag.and_then(SafeTag::new).map(SafeTag::as_char),
            label: label.into(),
            kind: RadialPetalKind::Sculpt {
                address,
                label_override,
                disabled,
            },
        }
    }

    pub fn note_sculpt(tag: char, node_id: Id, step: usize, field: NoteSculptField) -> Self {
        Self {
            tag: SafeTag::new(tag).map(SafeTag::as_char),
            label: field.label().into(),
            kind: RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            },
        }
    }

    #[inline]
    pub(crate) fn matches_char(&self, c: char) -> bool {
        self.tag == Some(c.to_ascii_lowercase())
    }

    #[inline]
    pub fn is_sculpt(&self) -> bool {
        matches!(
            self.kind,
            RadialPetalKind::Sculpt { .. } | RadialPetalKind::NoteSculpt { .. }
        )
    }
}

/// Recursively cap `petals` to [`MAX_RADIAL_PETALS`] (`8`), chunking overflow items into
/// a `"More"` sub-ring with a non-colliding left-hand `SafeTag`.
pub fn cap_petals_with_overflow(
    mut petals: Vec<RadialPetal>,
    more_title: &str,
) -> Vec<RadialPetal> {
    for p in &mut petals {
        if let RadialPetalKind::SubRing { title, petals: sub } = &mut p.kind {
            let taken = std::mem::take(sub);
            *sub = cap_petals_with_overflow(taken, title);
        }
    }
    if petals.len() > MAX_RADIAL_PETALS {
        let keep = MAX_RADIAL_PETALS - 1;
        let overflow = petals.split_off(keep);
        let next_title = format!("{more_title} · MORE");
        let capped_overflow = cap_petals_with_overflow(overflow, &next_title);
        let used: Vec<char> = petals.iter().filter_map(|p| p.tag).collect();
        let more_tag = OVERFLOW_CANDIDATE_TAGS
            .iter()
            .copied()
            .chain(SAFE_LEFT_HAND_TAGS.iter().copied())
            .filter(|&c| is_safe_radial_tag(c))
            .find(|c| !used.contains(c));
        petals.push(RadialPetal {
            tag: more_tag,
            label: "More".into(),
            kind: RadialPetalKind::SubRing {
                title: next_title,
                petals: capped_overflow,
            },
        });
    }
    dedup_ring_tags(&mut petals);
    petals
}

fn dedup_ring_tags(petals: &mut [RadialPetal]) {
    let mut used: Vec<char> = Vec::with_capacity(petals.len());
    for petal in petals.iter_mut() {
        let valid = petal
            .tag
            .and_then(SafeTag::new)
            .map(SafeTag::as_char)
            .filter(|c| !used.contains(c));
        if let Some(c) = valid {
            used.push(c);
            petal.tag = Some(c);
        } else {
            let fallback = SAFE_LEFT_HAND_TAGS
                .iter()
                .copied()
                .find(|c| !used.contains(c));
            if let Some(c) = fallback {
                used.push(c);
            }
            petal.tag = fallback;
        }
    }
}

/// One active ring level inside [`RadialMenuState`]'s sub-ring navigation stack.
#[derive(Clone, Debug, PartialEq)]
pub struct RadialRing {
    pub title: String,
    pub subtitle: Option<String>,
    pub petals: Vec<RadialPetal>,
    pub cursor: usize,
    pub hover_active: bool,
}

impl RadialRing {
    pub fn new(
        title: impl Into<String>,
        subtitle: Option<String>,
        petals: Vec<RadialPetal>,
    ) -> Self {
        let title_str = title.into();
        let capped = cap_petals_with_overflow(petals, &title_str);
        Self {
            title: title_str,
            subtitle,
            petals: capped,
            cursor: 0,
            hover_active: true,
        }
    }

    #[inline]
    pub fn clamped_cursor(&self) -> usize {
        if self.petals.is_empty() {
            0
        } else {
            self.cursor.min(self.petals.len() - 1)
        }
    }

    #[inline]
    pub fn focused_petal(&self) -> Option<&RadialPetal> {
        self.petals.get(self.clamped_cursor())
    }

    #[inline]
    pub fn has_sculpt_petals(&self) -> bool {
        self.petals.iter().any(RadialPetal::is_sculpt)
    }

    /// Resolve a left-hand `[tag]` character against active petals on this ring.
    pub(crate) fn match_char(&self, c: char) -> Option<usize> {
        self.petals.iter().position(|p| p.matches_char(c))
    }
}

/// Retained controller state for an open Capsule Radial (`ActiveOverlay::Radial`).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialMenuState {
    pub target: RadialTarget,
    pub origin: RadialOrigin,
    /// Where a key opened this menu. Focus and selection stay behind until an item that works
    /// there is chosen.
    pointed: Option<HoveredContext>,
    stack: Vec<RadialRing>,
    ring: crate::generation::Generation,
}

impl RadialRing {
    fn follow_copy(petals: &mut [RadialPetal], source: Id, copy: Id) {
        for petal in petals {
            match &mut petal.kind {
                RadialPetalKind::SubRing { petals, .. } => Self::follow_copy(petals, source, copy),
                RadialPetalKind::NoteSculpt { node_id: node, .. }
                | RadialPetalKind::Sculpt {
                    address: ParamRef::Node { node, .. },
                    ..
                }
                | RadialPetalKind::Action {
                    command:
                        RadialCommand::ResetParamDefault {
                            address: ParamRef::Node { node, .. },
                        }
                        | RadialCommand::ExactParamInput {
                            address: ParamRef::Node { node, .. },
                        },
                    ..
                } if *node == source => *node = copy,
                _ => {}
            }
        }
    }
}

impl RadialMenuState {
    /// The first edit in a visit or section gives it a copy of the stage. The open menu then
    /// reads and changes that copy.
    pub(crate) fn follow_copy(&mut self, source: Id, copy: Id) {
        for ring in &mut self.stack {
            RadialRing::follow_copy(&mut ring.petals, source, copy);
        }
    }

    fn new(
        target: RadialTarget,
        origin: RadialOrigin,
        root: RadialRing,
        pointed: Option<HoveredContext>,
    ) -> Self {
        Self {
            target,
            origin,
            pointed,
            stack: vec![root],
            ring: Default::default(),
        }
    }

    pub(crate) fn pointed(&self) -> Option<&HoveredContext> {
        self.pointed.as_ref()
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub(crate) fn ring_identity(&self) -> crate::generation::Generation {
        self.ring.clone()
    }

    fn push(&mut self, ring: RadialRing) {
        self.ring.invalidate();
        self.stack.push(ring);
    }

    fn pop(&mut self) -> bool {
        if !self.can_go_back() {
            return false;
        }
        self.ring.invalidate();
        self.stack.pop();
        true
    }

    #[inline]
    pub fn leader(&self) -> Option<RadialLeader> {
        match self.target {
            RadialTarget::Leader(l) => Some(l),
            _ => None,
        }
    }

    #[inline]
    pub fn mode_name(&self) -> &'static str {
        match self.leader() {
            Some(l) => l.mode_name(),
            None => "RADIAL",
        }
    }

    #[inline]
    pub fn active_ring(&self) -> Option<&RadialRing> {
        self.stack.last()
    }

    #[inline]
    pub fn active_ring_mut(&mut self) -> Option<&mut RadialRing> {
        self.stack.last_mut()
    }

    #[inline]
    pub fn can_go_back(&self) -> bool {
        self.stack.len() > 1
    }

    /// Breadcrumb trail of ring titles from root to active sub-ring.
    pub fn breadcrumb(&self) -> Vec<String> {
        self.stack.iter().map(|r| r.title.clone()).collect()
    }

    /// Crown title string joined by `" › "` across nested sub-rings.
    pub fn crown_title(&self) -> String {
        self.breadcrumb().join(" › ")
    }
}
