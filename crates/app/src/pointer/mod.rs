//! Typed pointer controller layer (`PointerOp`, `PointerDragSession`, `App::apply_pointer_op`)
//! and deck scroll dispatch with single-gesture coalesced Undo.
//!
//! Frontends translate hit-tested clicks, drags, double-clicks, wheel scrolls, and pinch gestures
//! into pure [`PointerOp`] values and route every mutation through [`App::apply_pointer_op`],
//! reusing the exact same validation, follow, staging, live-riding, and Undo invariants as
//! keyboard and MIDI actions.
mod binding;
use crate::document::CoalesceKey;
use crate::layout::{DeckKind, DropZone, SplitAxis, SplitId, TileId, WorkspacePreset};
use crate::sample_deck::{sample_deck_window, SAMPLE_MIN_VISIBLE_FRAMES};
use crate::*;
pub use binding::{BindingSource, BindingTarget};
use cadence_core::macros::MAX_PROJECT_MACROS;
use cadence_core::rack::cable_default_amount;

/// Tracks an active continuous pointer drag gesture so every mouse-move frame collapses into
/// a single Undo transaction while consecutive separate drags remain distinct Undo steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerDragSession {
    /// True while a drag gesture opened by [`App::begin_pointer_drag`] is in progress.
    pub active: bool,
    /// Monotonic gesture generation incremented on every [`App::begin_pointer_drag`].
    pub gesture_id: u64,
    /// Number of document edits committed during the current active gesture.
    pub edits_committed: usize,
}

/// Sub-pane region inside the dual-live `Bank` deck (`SECTIONS`, `LAUNCH`, `MATERIAL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BankPane {
    Sections,
    Launch,
    Material,
}

/// Domain entity currently hovered under the GUI cursor for hover-first left-hand verb targeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoveredEntity {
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
    ArrangeStep {
        step: u32,
    },
    PatternNote {
        node_id: Id,
        step: usize,
        voice: usize,
        midi: u8,
    },
    PatternStep {
        node_id: Id,
        step: usize,
    },
    PatternSource {
        node_id: Id,
    },
    RackModule {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        panel_slot: Option<usize>,
        patchbay_pos: Option<(usize, usize)>,
    },
    RackZone {
        rack_id: Id,
        zone_id: u16,
        zone_idx: usize,
    },
    RackCable {
        rack_id: Id,
        zone_id: u16,
        cable_id: u16,
    },
    ControlRow {
        deck: DeckKind,
        row: usize,
    },
    Effect {
        rack: RackRef,
        device_id: Id,
    },
    MixerRack {
        rack: RackRef,
        slot: Option<MixerSlot>,
    },
    SampleSlice {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        slice_index: usize,
    },
    SampleWave {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        frame: usize,
    },
    BankSection {
        index: usize,
    },
    BankSlot {
        lane_idx: usize,
        slot_idx: usize,
    },
    BankMaterial {
        index: usize,
    },
    BankPane(BankPane),
    MacroSlot {
        index: u8,
        binding: Option<usize>,
    },
    GraphSignalNode {
        col: usize,
        row: usize,
    },
    GraphSignalCable {
        index: usize,
    },
    GraphCompNode {
        col: usize,
        row: usize,
    },
    TakeBar {
        bar_index: usize,
    },
    SampleToolbar {
        field_idx: usize,
    },
    DevicesRow {
        row: usize,
    },
    OrbitPhase {
        placement_id: Id,
    },
}

/// Frontend-neutral live pointer hover snapshot synced on pointer motion so single-key
/// left-hand verbs (`W`, `S`, `E`, `0`, `R`, `A`, `D`, `F`, `X`, `Q`, `V`, `C`, `Space`)
/// act hover-first on whatever the cursor points at before falling back to deck selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoveredContext {
    pub cursor_pos: [f32; 2],
    pub tile: Option<TileId>,
    pub deck: Option<DeckKind>,
    pub entity: Option<HoveredEntity>,
    pub param: Option<ParamRef>,
    pub radial_target: Option<crate::radial::RadialTarget>,
}

/// A rendered note hit uses the pitch-sorted voice index. A continuing drag tracks
/// the selection because the index can change after moving into another chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternNoteSource {
    Hit { step: usize, voice: usize, midi: u8 },
    Dragged { step: usize, midi: u8 },
}

/// Typed, frontend-neutral pointer operation covering workspace chrome, every deck, and overlays.
#[derive(Clone, Debug, PartialEq)]
pub enum PointerOp {
    // ── Chrome, Focus & BSP Tiling ──
    TogglePlay,
    OpenGoMenu,
    SongProperties,
    FileHub,
    Palette,
    Help,
    StepDiscrete {
        address: ParamRef,
        delta: i8,
    },
    ClickControl {
        row: usize,
        delta: i8,
        wrap: Option<ParamRef>,
    },
    BeginMacroAssignment(u8),
    ClearClips,
    CycleFollow,
    FocusTile(TileId),
    OpenDeck(DeckKind),
    ApplyWorkspacePreset(WorkspacePreset),
    ResizeSplit {
        split: SplitId,
        ratio: f32,
    },
    DockTile {
        src: TileId,
        dst: TileId,
        zone: DropZone,
    },
    SplitTile {
        tile: TileId,
        axis: SplitAxis,
        kind: Option<DeckKind>,
    },
    CloseTile(TileId),
    ToggleTilePin(TileId),
    SetTileKind {
        tile: TileId,
        kind: DeckKind,
    },
    CycleTileKind(TileId),
    ToggleTileForm(TileId),
    ToggleTileZoom(TileId),
    ActivateTrailCrumb(usize),
    DismissOverlay,
    BrowserAction(crate::BrowserAction),
    JamKey(char),
    LaunchPart(usize),

    // ── Arrange ──
    SeekArrangeStep {
        step: u32,
    },
    SelectArrangeSection {
        instance_id: Id,
    },
    OpenArrangeSection {
        instance_id: Id,
    },
    SelectFormSection {
        section_id: Id,
    },
    QuickAddSection,
    ToggleScoreCompare,
    SetScoreInlineFocus(crate::layout::ScoreInlineFocus),
    CyclePlacementPhase {
        placement_id: Id,
    },
    TogglePlacementOwn {
        placement_id: Id,
    },
    OpenPlacementReplacePicker {
        placement_id: Id,
    },
    OpenPlacementLocalSteps {
        placement_id: Id,
    },
    OpenLaneRack {
        lane_id: Id,
    },
    OpenLaneReplaceRack {
        lane_id: Id,
    },
    LoopSection {
        section_id: Id,
    },
    DuplicateSection {
        section_id: Id,
    },
    EditSection {
        section_id: Id,
    },
    NudgeLaneTranspose {
        lane_id: Id,
        delta: i8,
    },
    SelectArrangeLane {
        lane_id: Id,
    },
    OpenArrangeLane {
        lane_id: Id,
    },
    ToggleLaneMute {
        lane_id: Id,
    },
    ToggleLaneSolo {
        lane_id: Id,
    },
    CreateAndPlacePatternAt {
        lane_id: Id,
        step: u32,
    },
    QuickAddLane,
    SelectArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    OpenArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    MoveArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_start_step: u32,
    },
    DuplicateArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_start_step: u32,
    },
    ResizeArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_length_steps: u32,
    },
    MarqueeSelectArrange {
        start_row: usize,
        end_row: usize,
        start_step: u32,
        end_step: u32,
    },
    ExtendArrangeSelection {
        lane_id: Id,
        start_step: u32,
        end_step: u32,
    },
    MoveArrangePlacementsGroup {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
    },
    DuplicateArrangePlacementsGroup {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
    },

    // ── Pattern ──
    SelectPatternStep {
        step: usize,
    },
    SelectPatternNote {
        step: usize,
        voice: usize,
    },
    ClickPatternNoteCell {
        step: usize,
        midi: u8,
        voice: Option<usize>,
    },
    MarqueeSelectPatternNotes {
        start_step: usize,
        end_step: usize,
        min_midi: u8,
        max_midi: u8,
    },
    MarqueeSelectPatternSteps {
        start_step: usize,
        end_step: usize,
    },
    ExtendPatternNoteSelection {
        step: usize,
        midi: u8,
    },
    ExtendPatternStepSelection {
        step: usize,
    },
    MovePatternMultiNotes {
        delta_step: isize,
        delta_midi: i16,
    },
    DuplicatePatternMultiNotes {
        delta_step: isize,
        delta_midi: i16,
    },
    TogglePatternNote {
        step: usize,
        midi: u8,
    },
    PaintPatternNote {
        step: usize,
        midi: u8,
        gate: f32,
    },
    DeletePatternNote {
        step: usize,
        voice: usize,
        midi: u8,
    },
    MovePatternNote {
        from: PatternNoteSource,
        to_step: usize,
        to_midi: u8,
    },
    DuplicatePatternNote {
        from: PatternNoteSource,
        to_step: usize,
        to_midi: u8,
    },
    SetPatternNoteGate {
        step: usize,
        voice: usize,
        gate: f32,
    },
    SetPatternNoteVelocity {
        step: usize,
        voice: usize,
        velocity: f32,
    },
    ToggleRhythmStep {
        step: usize,
    },
    SetValuePoint {
        index: usize,
        value: f32,
    },
    OpenSourceNode {
        node_id: Id,
    },
    SelectPatternNodeInTile {
        tile: TileId,
        node_id: Id,
    },
    SetMaterialRackTab {
        tile: TileId,
        tab: crate::layout::MaterialRackTab,
    },
    SelectMaterialStage {
        tile: TileId,
        node_id: Id,
        step: Option<usize>,
    },
    ToggleMaterialStageMonitorPin {
        tile: TileId,
        node_id: Id,
    },
    SetMaterialEditScope {
        tile: TileId,
        scope: crate::layout::MaterialEditScope,
    },
    ToggleMaterialTrace {
        tile: TileId,
    },
    ForkMaterialNode {
        tile: TileId,
        node_id: Id,
    },
    ClearMaterialScopeOverride {
        tile: TileId,
        authored_node: Id,
    },
    OpenMaterialAddStagePicker {
        tile: TileId,
        anchor_node: Id,
    },
    OpenMaterialSideInputPicker {
        tile: TileId,
        target_node: Id,
        side_index: usize,
    },
    OpenMaterialUsesPicker {
        node_id: Id,
    },
    BranchPatternNode {
        tile: Option<TileId>,
        node_id: Id,
        preset: crate::radial::BranchPatternPreset,
    },
    ToggleTransformBypass {
        node_id: Id,
    },
    CycleTransformMode {
        node_id: Id,
    },
    ClearPattern {
        node_id: Id,
    },
    ClearPatternPitchRow {
        node_id: Id,
        midi: u8,
    },
    ActivatePatternComposePetal {
        index: usize,
    },
    TogglePatternGhosts,
    ApplyPatternTonnetz {
        op: cadence_core::music::NeoRiemannianOp,
    },
    SelectPatternTupletOption {
        divisor: Option<u8>,
    },

    // ── Rack & Effect ──
    SelectRackTab(RackTab),
    SelectRackModule(usize),
    SelectRackZone(usize),
    ToggleRackModuleBypass {
        module_id: u16,
    },
    ToggleRackZoneMuted {
        zone_index: usize,
    },
    ToggleRackZoneSolo {
        zone_index: usize,
    },
    ToggleRackKitGrid,
    SelectRackKitZone(usize),
    FocusRackChain {
        rack: RackRef,
        focus: crate::RackChainFocus,
    },
    ToggleRackModulatorBypass {
        rack: RackRef,
        modulator: u16,
    },
    CycleRackModulatorTriggerLane {
        rack: RackRef,
        modulator: u16,
    },
    RemoveRackModulator {
        rack: RackRef,
        modulator: u16,
    },
    RemoveRackModLink {
        rack: RackRef,
        link: u16,
    },
    ToggleEffectBypass {
        device_id: Id,
    },
    OpenEffectDevice(Id),
    OpenRackSampleDeck {
        module_id: u16,
    },
    SetRackStripScroll(usize),
    SelectRackCable(u16),
    SelectPatchbayNode {
        col: usize,
        row: usize,
        open: bool,
    },
    ConnectRackCable {
        from_module: u16,
        to_module: u16,
        to_port_index: Option<u8>,
    },
    DisconnectRackCable {
        cable_id: u16,
    },
    SelectControlRow(usize),
    NudgeControlRow {
        row: usize,
        delta: i8,
    },
    OpenFocusedControl,
    ResetFocusedControl,
    ResetParam {
        address: ParamRef,
    },
    OpenParamValueInput {
        address: ParamRef,
    },
    SetParamNormalized {
        address: ParamRef,
        norm: f32,
    },
    SetParamPairNormalized {
        a: (ParamRef, f32),
        b: (ParamRef, f32),
    },
    ToggleFocusedEffectBypass,

    // ── Mixer ──
    SelectMixerRack(RackRef),
    OpenRack(RackRef),
    SelectMixerSlot(MixerSlot),
    SetRackFader {
        rack: RackRef,
        norm: f32,
    },
    SetRackPan {
        rack: RackRef,
        norm: f32,
    },
    ToggleRackMute(RackRef),
    ToggleRackSolo(RackRef),
    OpenRackEffect {
        rack: RackRef,
        slot: usize,
    },

    // ── Sample ──
    SetSampleCursor {
        frame: usize,
    },
    SetSampleCrop {
        start: Option<usize>,
        end: Option<usize>,
    },
    SetSampleLoop {
        start: Option<usize>,
        end: Option<usize>,
    },
    SelectSampleSlice {
        index: usize,
    },
    MoveSampleSlice {
        index: usize,
        frame: usize,
    },
    SelectSampleToolbar(usize),
    NudgeSampleToolbar {
        field_idx: usize,
        delta: i8,
    },
    ResetSampleToolbar {
        field_idx: usize,
    },
    OpenSampleToolbarValueInput {
        field_idx: usize,
    },
    CycleSampleLoopMode,
    ToggleSampleSnapZero,
    WriteSampleRiffMetadata,
    SampleSliceOrKitAction,
    BrowseSamples,

    // ── Orbit Lens ──
    SelectOrbitPlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
        open: bool,
    },
    OpenOrbitLens {
        instance_id: Option<Id>,
    },

    // ── Bank, Macros, Graphs, Devices, Overlays ──
    LaunchBankSection {
        index: usize,
    },
    OpenBankSectionDetail {
        index: usize,
    },
    LaunchBankSlot {
        lane_idx: usize,
        slot_idx: usize,
    },
    SelectBankMaterial {
        index: usize,
        open: bool,
    },
    SelectMacro {
        index: u8,
    },
    SetMacroValue {
        index: u8,
        value: f32,
    },
    SelectMacroBinding {
        index: u8,
        binding: usize,
    },
    BindControl {
        source: BindingSource,
        address: ParamRef,
    },
    ActivateMacroFocused,
    SetMacroStripScroll(usize),
    SelectTakeBar {
        bar_index: usize,
        extend_mark: bool,
    },
    MarqueeSelectTakeBars {
        start_bar: usize,
        end_bar: usize,
    },
    KeepTakeSelection,
    ToggleTakeArmed,
    SelectGraphNode {
        col: usize,
        row: usize,
        open: bool,
    },
    SelectSignalCable {
        index: usize,
    },
    SelectCompositionNode {
        col: usize,
        row: usize,
        open: bool,
    },
    SetGraphMode(crate::GraphMode),
    SelectDevicesTab(DevicesTab),
    SelectDevicesRow {
        row: usize,
        activate: bool,
    },
    SelectOverlayRow {
        row: usize,
        activate: bool,
    },
    SelectOverlayFieldRow {
        field_index: usize,
    },
    ResetOverlayRow {
        row: usize,
    },
    SelectOverlayTab(usize),
    ActivateOverlayButton {
        index: usize,
    },
    FocusOverlaySearch,

    // ── Capsule Radial & In-Place Stage Mode ──
    OpenRadial {
        target: RadialTarget,
        anchor_x: f32,
        anchor_y: f32,
    },
    HoverRadialPetal {
        index: usize,
    },
    ClearRadialHover,
    ActivateRadialPetal {
        index: usize,
    },
    OpenRadialPetalBind {
        index: usize,
    },
    ResetRadialPetal {
        index: usize,
    },
    ScrubRadialPetal {
        index: usize,
        norm: f32,
    },
    PopRadial,
    CloseRadial,
    TogglePhraseBloom {
        tile: Option<TileId>,
    },

    // ── Placement Clock Offset ──
    SetPlacementOffset {
        placement_id: Id,
        offset_steps: i32,
    },

    // ── Scroll & Zoom ──
    ScrollDeck {
        deck: DeckKind,
        delta_x: f32,
        delta_y: f32,
    },
    ZoomDeckHorizontal {
        deck: DeckKind,
        factor: f32,
    },
    ZoomDeckVertical {
        deck: DeckKind,
        factor: f32,
    },
    ResetDeckZoom {
        deck: DeckKind,
    },
}

fn is_coalesced_drag_op(op: &PointerOp) -> bool {
    matches!(
        op,
        PointerOp::MoveArrangePlacement { .. }
            | PointerOp::MoveArrangePlacementsGroup { .. }
            | PointerOp::ResizeArrangePlacement { .. }
            | PointerOp::MovePatternNote { .. }
            | PointerOp::MovePatternMultiNotes { .. }
            | PointerOp::PaintPatternNote { .. }
            | PointerOp::SetPatternNoteGate { .. }
            | PointerOp::SetPatternNoteVelocity { .. }
            | PointerOp::SetValuePoint { .. }
            | PointerOp::NudgeControlRow { .. }
            | PointerOp::NudgeSampleToolbar { .. }
            | PointerOp::SetParamNormalized { .. }
            | PointerOp::SetParamPairNormalized { .. }
            | PointerOp::SetRackFader { .. }
            | PointerOp::SetRackPan { .. }
            | PointerOp::SetSampleCrop { .. }
            | PointerOp::SetSampleLoop { .. }
            | PointerOp::MoveSampleSlice { .. }
            | PointerOp::SetMacroValue { .. }
            | PointerOp::ScrubRadialPetal { .. }
            | PointerOp::SetPlacementOffset { .. }
    )
}

mod ops;
mod scroll;
#[cfg(test)]
mod tests;

impl App {
    /// Inspect the current pointer drag session state.
    pub fn pointer_drag_session(&self) -> PointerDragSession {
        self.pointer_drag
    }

    /// Begin a continuous pointer drag gesture. Every coalescable pointer mutation applied
    /// before [`Self::end_pointer_drag`] collapses into a single Undo transaction.
    pub fn begin_pointer_drag(&mut self) {
        self.pointer_drag.gesture_id = self.pointer_drag.gesture_id.wrapping_add(1).max(1);
        self.pointer_drag.active = true;
        self.pointer_drag.edits_committed = 0;
        self.doc.break_coalesce();
    }

    /// End the active pointer drag gesture and close its Undo coalescing boundary so the next
    /// drag or edit starts a distinct Undo entry.
    pub fn end_pointer_drag(&mut self) {
        self.pointer_drag.active = false;
        self.pointer_drag.edits_committed = 0;
        self.doc.break_coalesce();
    }

    fn pointer_coalesce_key(&self, fallback: CoalesceKey) -> CoalesceKey {
        if self.pointer_drag.active {
            CoalesceKey::PointerDrag(self.pointer_drag.gesture_id)
        } else {
            fallback
        }
    }

    fn pointer_param_coalesce_key(&self, address: ParamRef) -> CoalesceKey {
        if self.pointer_drag.active {
            CoalesceKey::PointerParamDrag {
                gesture_id: self.pointer_drag.gesture_id,
                address,
            }
        } else {
            CoalesceKey::Param(address)
        }
    }

    fn pointer_param_pair_coalesce_key(&self, a: ParamRef, b: ParamRef) -> CoalesceKey {
        if self.pointer_drag.active {
            CoalesceKey::PointerParamPairDrag {
                gesture_id: self.pointer_drag.gesture_id,
                a,
                b,
            }
        } else {
            CoalesceKey::ParamPair(a, b)
        }
    }

    /// True whenever an exclusive modal sheet, value prompt, confirm dialog, or capsule radial
    /// is open and must absorb wheel/pinch gestures without leaking into background decks.
    pub fn has_blocking_overlay(&self) -> bool {
        !self.overlays.is_empty()
    }

    fn record_pointer_drag_edit(&mut self, out: &Outcome) {
        if self.pointer_drag.active && out.changed {
            self.pointer_drag.edits_committed = self.pointer_drag.edits_committed.saturating_add(1);
        }
    }
}
