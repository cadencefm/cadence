//! Co-emitted immediate-mode pointer hit-testing map (`HitMap`).
//!
//! Recorded directly alongside [`crate::display::DisplayList`] draw commands in the same
//! logical coordinate space, scissor clip stack, and 3-layer Z ordering
//! (`Overlay > BaseFloat > Base`), ensuring zero geometric drift between rendered UI and
//! pointer hit-testing.

use crate::display::Rect;
use crate::widgets::primitives::eval_cubic_bezier;
use cadence_app::layout::{DeckKind, GraphWindow, SplitAxis, SplitId, TileId};
use cadence_app::pointer::LensSource;
use cadence_app::view::{DevicesTab, MixerSlot, NodeParam, RackRef, RackTab, RollHeight};

/// Coarse chord sample count bracketing all local minima along a quadratic Bézier curve.
const QUAD_BEZIER_COARSE_SAMPLES: usize = 16;
/// Coarse chord sample count bracketing all local minima along a cubic Bézier patch cable.
const CUBIC_BEZIER_COARSE_SAMPLES: usize = 24;
/// Golden-section refinement iterations narrowing Bézier closest-point distance to sub-pixel precision.
const BEZIER_GOLDEN_ITERS: usize = 14;
/// Inverse golden ratio `(sqrt(5) - 1) / 2`.
const INV_PHI: f32 = 0.618_034;

/// Painter's-order Z layer for hit-testing (`Overlay > BaseFloat > Base`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HitLayer {
    Base = 0,
    BaseFloat = 1,
    Overlay = 2,
}

/// Interactive targets in the top transport bar, breadcrumb trail, BSP gutters, and tile frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChromeHit {
    PlayToggle,
    SoundRack { tile: TileId, lane: u64, rack: u64 },
    ModeToggle,
    ClipClear,
    FollowToggle,
    SongPropsOpen,
    FileHubOpen,
    PaletteOpen,
    HelpOpen,
    AudioDevices,
    AddTile,
    MacroBadge,
    RecordBadge(DeckKind),
    AuditionBadge,
    TrailCrumb(usize),
    SplitGutter { split_id: SplitId, axis: SplitAxis },
    TileHeader(TileId),
    TileLensButton(TileId),
    TilePinButton(TileId),
    TileZoomButton(TileId),
    TileSplitButton(TileId),
    TileCloseButton(TileId),
    DeckBody { tile: TileId, kind: DeckKind },
}

/// Interactive targets inside the Arrange timeline deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArrangeHit {
    Ruler,
    SectionBand {
        instance_id: u64,
    },
    LaneHeader {
        lane_id: u64,
    },
    LaneMute {
        lane_id: u64,
    },
    LaneSolo {
        lane_id: u64,
    },
    Placement {
        lane_id: u64,
        placement_id: u64,
        start_step: u32,
        length_steps: u32,
    },
    PlacementResizeRight {
        lane_id: u64,
        placement_id: u64,
        start_step: u32,
        length_steps: u32,
    },
    LaneTimelineRow {
        lane_id: u64,
    },
    TimelineBody,
    AddLaneButton,
    FormToggle(TileId),
    FormSectionCard {
        section_id: u64,
        instance_id: u64,
    },
    AddSectionButton,
    CompareToggle,
    InlineTab(cadence_app::ScoreInlineFocus),
    InlinePlacementPhase {
        placement_id: u64,
    },
    InlinePlacementOwn {
        placement_id: u64,
    },
    InlinePlacementReplace {
        placement_id: u64,
    },
    InlinePlacementLocal {
        placement_id: u64,
    },
    InlinePlacementOpenRack {
        lane_id: u64,
        placement_id: u64,
        start_step: u32,
    },
    InlineSectionLoop {
        section_id: u64,
    },
    InlineSectionDup {
        section_id: u64,
    },
    InlineSectionEdit {
        section_id: u64,
    },
    InlineOpenOrbit {
        instance_id: Option<u64>,
    },
    InlineLaneReplaceRack {
        lane_id: u64,
    },
    InlineLaneTranspose {
        lane_id: u64,
        delta: i8,
    },
}

/// Interactive targets inside the Material Rack / Pattern editor Lens (`Panel` | `Patchbay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PatternHit {
    StepRuler,
    PianoRollBody,
    NoteBar {
        step: usize,
        voice: usize,
        midi: u8,
    },
    NoteResizeRight {
        step: usize,
        voice: usize,
        midi: u8,
    },
    VelocityStem {
        step: usize,
        voice: usize,
    },
    RhythmPad {
        step: usize,
    },
    ValuePoint {
        index: usize,
    },
    ValueCanvas,
    SourceChip {
        node_id: u64,
    },
    MaterialTab {
        tile: TileId,
        tab: cadence_app::MaterialRackTab,
    },
    StageChip {
        tile: TileId,
        node_id: u64,
    },
    StageBypass {
        node_id: u64,
    },
    StageMonitorPin {
        tile: TileId,
        node_id: u64,
    },
    AddStage {
        tile: TileId,
        anchor_node: u64,
    },
    SideInput {
        tile: TileId,
        node_id: u64,
    },
    SideInputSwap {
        tile: TileId,
        target_node: u64,
        side_index: usize,
    },
    EditScope {
        tile: TileId,
        scope: cadence_app::MaterialEditScope,
    },
    ForkCopy {
        tile: TileId,
        node_id: u64,
    },
    ClearScopeOverride {
        tile: TileId,
        authored_node: u64,
    },
    UsesBadge {
        node_id: u64,
    },
    TraceToggle {
        tile: TileId,
    },
    TraceStep {
        tile: TileId,
        node_id: u64,
        step: usize,
    },
    MonitorHeader {
        tile: TileId,
        node_id: u64,
    },
    MonitorUnpin {
        tile: TileId,
        node_id: u64,
    },
    PatchbayNode {
        tile: TileId,
        node_id: u64,
    },
    PatchbaySidePort {
        tile: TileId,
        target_node: u64,
        side_index: usize,
    },
    NewMaterialButton {
        tile: TileId,
    },
    BranchButton {
        tile: TileId,
        node_id: u64,
    },
    TransformDial {
        node_id: u64,
        param: NodeParam,
    },
    TransformBypass {
        node_id: u64,
    },
    TransformModeCycle {
        node_id: u64,
    },
    ComposeToggle,
    GhostsToggle,
    ComposePetal(usize),
    TupletOption(Option<u8>),
    TupletBackdrop,
}

/// Interactive targets inside the unified Sound Rack Lens (`Panel`, `Patchbay`, `Zones`, stereo FX chain).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RackHit {
    Tab(RackTab),
    ModulePill(usize),
    BrowseModule(usize),
    ModuleBypass(u16),
    ZonePill(usize),
    ZoneMute(usize),
    ZoneSolo(usize),
    ToggleKitGrid,
    KitZoneCard(usize),
    ChainOverview,
    ChainOut,
    ChainEffect(u64),
    ChainEffectBypass(u64),
    AddChainEffect,
    ModulatorPill(u16),
    ModulatorBypass(u16),
    ModulatorTriggerLane(u16),
    AddModulator,
    AddModLink(u16),
    RemoveModLink(u16),
    ParamDial(cadence_app::view::ParamRef),
    OpenSampleDeck {
        module_id: u16,
    },
    ScrollQuickStrip {
        target_first: usize,
    },
    ZoneBlock {
        zone_id: u16,
    },
    PatchbayNode {
        col: usize,
        row: usize,
        module_id: u16,
    },
    PatchbayPort {
        module_id: u16,
        is_output: bool,
        port_index: Option<u8>,
    },
    PatchbayCable {
        cable_id: u16,
    },
    ControlRow(usize),
    FilterHandle {
        module_id: Option<u16>,
    },
    EnvPoint {
        module_id: Option<u16>,
        stage: usize,
    },
}

/// Studio EQ interactive band handle identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EqBandKind {
    Hpf,
    Low,
    Mid,
    High,
}

/// Interactive targets inside the Effect deck (`Filter`, `EQ`, `Dynamics`, `Drive`, controls).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectHit {
    FilterCutoffHandle,
    EqBandHandle(EqBandKind),
    DynamicsThresholdHandle,
    DriveHandle,
    ControlRow(usize),
    BypassToggle,
}

/// Interactive targets inside the Mixer deck (Rack Out strips, faders, pans, toggles, detail rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixerHit {
    Strip(RackRef),
    Fader(RackRef),
    Pan(RackRef),
    Mute(RackRef),
    Solo(RackRef),
    DetailRow { rack: RackRef, slot: MixerSlot },
}

/// Interactive targets inside the Sample waveform & slice editor deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SampleHit {
    WaveformCanvas,
    MinimapCanvas,
    SliceFlag(usize),
    CropStart,
    CropEnd,
    LoopStart,
    LoopEnd,
    ToolbarField(usize),
    ToggleLoop,
    ToggleSnapZero,
    RiffSyncButton,
    WavEditButton,
    SliceActionButton,
    Browse,
}

/// Interactive targets inside the Bank deck (sub-pane regions, section pills, live launch grid, material rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BankHit {
    SectionsPane,
    LaunchPane,
    MaterialPane,
    SectionPill(usize),
    LaunchSlot { lane_idx: usize, slot_idx: usize },
    MaterialRow(usize),
    EmptyCreate { material: bool },
}

/// Interactive targets inside the Signal Graph and Composition Graph decks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphHit {
    SignalNode { col: usize, row: usize },
    SignalCable(usize),
    CompNode { col: usize, row: usize },
    ModeToggle(cadence_app::GraphMode),
    Canvas,
}

/// Interactive targets inside the Project Macros deck (`M1..M8` dials and binding rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MacroHit {
    Dial(u8),
    AssignHandle(u8),
    ScrollStrip {
        target_first: usize,
    },
    BindingRow {
        macro_index: u8,
        binding_index: usize,
    },
}

/// Interactive targets inside the unified Devices deck (`Audio` / `MIDI` tabs and rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DevicesHit {
    Tab(DevicesTab),
    Row(usize),
}

/// Interactive targets inside the Take deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TakeHit {
    BarCard(usize),
    ArmToggle,
    SaveAs,
}

/// Interactive targets inside the standalone Conductor Orbit Lens (`DeckKind::Orbit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OrbitHit {
    PhaseHandle {
        placement_id: u64,
        cycle_steps: u32,
        center_x_bits: u32,
        center_y_bits: u32,
    },
    PartPill {
        lane_id: u64,
        placement_id: u64,
        start_step: u32,
    },
}

/// Interactive targets inside modal overlay cards, browsers, palettes, and dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayHit {
    Backdrop,
    Card,
    Tab(usize),
    Search,
    Row(usize),
    FieldRow(usize),
    ActionButton(usize),
    BrowserAction(cadence_app::BrowserAction),
    JamKey(char),
    LaunchPart(usize),
}

/// Interactive targets inside floating Capsule Radials (`Q`, `Right-Click`, `G`, `T`, `Z`, `V`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RadialHit {
    Backdrop,
    Crown,
    CenterBack,
    CenterCancel,
    Petal(usize),
}

/// Typed interactive target emitted alongside visual geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitTarget {
    Chrome(ChromeHit),
    Arrange(ArrangeHit),
    Pattern(PatternHit),
    Orbit(OrbitHit),
    Rack(RackHit),
    Effect(EffectHit),
    Mixer(MixerHit),
    Sample(SampleHit),
    Bank(BankHit),
    Graph(GraphHit),
    Macros(MacroHit),
    Devices(DevicesHit),
    Take(TakeHit),
    Overlay(OverlayHit),
    Radial(RadialHit),
}

#[inline]
fn pt_is_finite(pt: [f32; 2]) -> bool {
    pt[0].is_finite() && pt[1].is_finite()
}

#[inline]
fn rect_is_finite(r: Rect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()
}

/// Analytical 2D hit-test shape in logical viewport coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HitShape {
    Rect(Rect),
    /// A control can have a larger input area than its visible face. Hover
    /// adds only a wash if the painter has already outlined that face.
    Control {
        hit: Rect,
        face: Rect,
        framed: bool,
    },
    Circle {
        center: [f32; 2],
        radius: f32,
    },
    /// Polar annulus-sector wedge (`inner_r..=outer_r`, clockwise from `start_rad` through `sweep_rad`).
    AnnulusArc {
        center: [f32; 2],
        inner_r: f32,
        outer_r: f32,
        start_rad: f32,
        sweep_rad: f32,
    },
    QuadBezier {
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        /// Half-width hit tolerance in logical pixels (`<= 0` never hits).
        half_tol: f32,
    },
    CubicBezier {
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        p3: [f32; 2],
        /// Half-width hit tolerance in logical pixels (`<= 0` never hits).
        half_tol: f32,
    },
}

impl HitShape {
    /// True when this shape has non-finite coordinates or non-positive extent and can never hit.
    pub fn is_empty(&self) -> bool {
        match *self {
            // Input is continuous even when a painted mark covers a single pixel.
            HitShape::Rect(r) | HitShape::Control { hit: r, .. } => {
                !rect_is_finite(r) || r.w <= 0.0 || r.h <= 0.0
            }
            HitShape::Circle { center, radius } => {
                !pt_is_finite(center) || !radius.is_finite() || radius <= 0.0
            }
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => {
                !pt_is_finite(center)
                    || !inner_r.is_finite()
                    || !outer_r.is_finite()
                    || !start_rad.is_finite()
                    || !sweep_rad.is_finite()
                    || inner_r < 0.0
                    || outer_r <= inner_r
                    || sweep_rad <= 0.0
            }
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            } => {
                !pt_is_finite(p0)
                    || !pt_is_finite(p1)
                    || !pt_is_finite(p2)
                    || !half_tol.is_finite()
                    || half_tol <= 0.0
            }
            HitShape::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                half_tol,
            } => {
                !pt_is_finite(p0)
                    || !pt_is_finite(p1)
                    || !pt_is_finite(p2)
                    || !pt_is_finite(p3)
                    || !half_tol.is_finite()
                    || half_tol <= 0.0
            }
        }
    }

    /// Axis-aligned logical bounding box enclosing this shape (`Rect::ZERO` when degenerate).
    pub fn bounds(&self) -> Rect {
        if self.is_empty() {
            return Rect::ZERO;
        }
        match *self {
            HitShape::Rect(r) | HitShape::Control { hit: r, .. } => r,
            HitShape::Circle { center, radius } => Rect::new(
                center[0] - radius,
                center[1] - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => annulus_arc_bounds(center, inner_r, outer_r, start_rad, sweep_rad),
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            } => {
                let min_x = p0[0].min(p1[0]).min(p2[0]) - half_tol;
                let max_x = p0[0].max(p1[0]).max(p2[0]) + half_tol;
                let min_y = p0[1].min(p1[1]).min(p2[1]) - half_tol;
                let max_y = p0[1].max(p1[1]).max(p2[1]) + half_tol;
                Rect::new(
                    min_x,
                    min_y,
                    (max_x - min_x).max(0.0),
                    (max_y - min_y).max(0.0),
                )
            }
            HitShape::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                half_tol,
            } => {
                let min_x = p0[0].min(p1[0]).min(p2[0]).min(p3[0]) - half_tol;
                let max_x = p0[0].max(p1[0]).max(p2[0]).max(p3[0]) + half_tol;
                let min_y = p0[1].min(p1[1]).min(p2[1]).min(p3[1]) - half_tol;
                let max_y = p0[1].max(p1[1]).max(p2[1]).max(p3[1]) + half_tol;
                Rect::new(
                    min_x,
                    min_y,
                    (max_x - min_x).max(0.0),
                    (max_y - min_y).max(0.0),
                )
            }
        }
    }

    /// True when logical point `(x, y)` lies within this analytical shape.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || self.is_empty() {
            return false;
        }
        match *self {
            HitShape::Rect(r) | HitShape::Control { hit: r, .. } => {
                x >= r.x && x <= r.right() && y >= r.y && y <= r.bottom()
            }
            HitShape::Circle { center, radius } => {
                let dx = x - center[0];
                let dy = y - center[1];
                dx * dx + dy * dy <= radius * radius
            }
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => {
                let dx = x - center[0];
                let dy = y - center[1];
                let dist_sq = dx * dx + dy * dy;
                if dist_sq < inner_r * inner_r || dist_sq > outer_r * outer_r {
                    return false;
                }
                if dist_sq <= 1e-12 {
                    return inner_r <= 0.0;
                }
                annulus_arc_contains_angle(start_rad, sweep_rad, dy.atan2(dx))
            }
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            } => {
                let b = self.bounds();
                if x < b.x || x > b.right() || y < b.y || y > b.bottom() {
                    return false;
                }
                quad_bezier_min_dist_sq(p0, p1, p2, [x, y]) <= half_tol * half_tol
            }
            HitShape::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                half_tol,
            } => {
                let b = self.bounds();
                if x < b.x || x > b.right() || y < b.y || y > b.bottom() {
                    return false;
                }
                cubic_bezier_min_dist_sq(p0, p1, p2, p3, [x, y]) <= half_tol * half_tol
            }
        }
    }

    /// Representative logical anchor `[x, y]` for this shape (center for rects/circles, midpoint for curves).
    pub fn anchor_point(&self) -> [f32; 2] {
        match *self {
            HitShape::Rect(r) | HitShape::Control { hit: r, .. } => r.center(),
            HitShape::Circle { center, .. } => center,
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => {
                let mid_r = 0.5 * (inner_r + outer_r);
                let mid_a = start_rad + 0.5 * sweep_rad.min(std::f32::consts::TAU);
                [
                    center[0] + mid_r * mid_a.cos(),
                    center[1] + mid_r * mid_a.sin(),
                ]
            }
            HitShape::QuadBezier { p0, p1, p2, .. } => eval_quad_bezier(p0, p1, p2, 0.5),
            HitShape::CubicBezier { p0, p1, p2, p3, .. } => eval_cubic_bezier(p0, p1, p2, p3, 0.5),
        }
    }

    /// Minimum Euclidean distance (`>= 0.0`) from logical point `(x, y)` to this shape (`0.0` when inside).
    pub fn distance_to_point(&self, x: f32, y: f32) -> f32 {
        if !x.is_finite() || !y.is_finite() || self.is_empty() {
            return f32::INFINITY;
        }
        match *self {
            HitShape::Rect(r) | HitShape::Control { hit: r, .. } => {
                let dx = (r.x - x).max(0.0).max(x - r.right());
                let dy = (r.y - y).max(0.0).max(y - r.bottom());
                dx.hypot(dy)
            }
            HitShape::Circle { center, radius } => {
                ((x - center[0]).hypot(y - center[1]) - radius).max(0.0)
            }
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => {
                if self.contains(x, y) {
                    return 0.0;
                }
                let dx = x - center[0];
                let dy = y - center[1];
                let dist = dx.hypot(dy);
                if dist > 1e-6 && annulus_arc_contains_angle(start_rad, sweep_rad, dy.atan2(dx)) {
                    return if dist < inner_r {
                        inner_r - dist
                    } else {
                        (dist - outer_r).max(0.0)
                    };
                }
                let end_rad = start_rad + sweep_rad;
                let s0 = [
                    center[0] + inner_r * start_rad.cos(),
                    center[1] + inner_r * start_rad.sin(),
                ];
                let s1 = [
                    center[0] + outer_r * start_rad.cos(),
                    center[1] + outer_r * start_rad.sin(),
                ];
                let e0 = [
                    center[0] + inner_r * end_rad.cos(),
                    center[1] + inner_r * end_rad.sin(),
                ];
                let e1 = [
                    center[0] + outer_r * end_rad.cos(),
                    center[1] + outer_r * end_rad.sin(),
                ];
                point_segment_dist_sq(s0, s1, [x, y])
                    .min(point_segment_dist_sq(e0, e1, [x, y]))
                    .sqrt()
            }
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            } => (quad_bezier_min_dist_sq(p0, p1, p2, [x, y]).sqrt() - half_tol).max(0.0),
            HitShape::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                half_tol,
            } => (cubic_bezier_min_dist_sq(p0, p1, p2, p3, [x, y]).sqrt() - half_tol).max(0.0),
        }
    }
}

/// Recorded hit entry bound to its painter's-order layer, scissor clip, and logical shape bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitEntry {
    pub layer: HitLayer,
    pub shape: HitShape,
    pub clip: Rect,
    pub bounds: Rect,
    pub target: HitTarget,
}

impl HitEntry {
    fn prefers_nearest(&self) -> bool {
        matches!(
            self.target,
            HitTarget::Pattern(PatternHit::ValuePoint { .. })
        )
    }

    fn same_value_canvas(&self, other: &Self) -> bool {
        self.prefers_nearest()
            && other.prefers_nearest()
            && self.layer == other.layer
            && self.clip == other.clip
    }

    fn center_distance_squared(&self, x: f32, y: f32) -> f32 {
        let [cx, cy] = match self.shape {
            HitShape::Circle { center, .. } => center,
            _ => self.bounds.center(),
        };
        (cx - x).powi(2) + (cy - y).powi(2)
    }

    fn compare_distance(&self, other: &Self, x: f32, y: f32) -> std::cmp::Ordering {
        self.center_distance_squared(x, y)
            .total_cmp(&other.center_distance_squared(x, y))
    }

    /// True when logical point `(x, y)` passes both scissor clipping and the analytical shape test.
    #[inline]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || !rect_is_finite(self.clip) || self.clip.is_empty() {
            return false;
        }
        x >= self.clip.x
            && x <= self.clip.right()
            && y >= self.clip.y
            && y <= self.clip.bottom()
            && self.shape.contains(x, y)
    }

    /// Clamped normalized `[nx, ny]` coordinates of logical point `(x, y)` within `self.bounds`.
    #[inline]
    pub fn normalized_pos(&self, x: f32, y: f32) -> [f32; 2] {
        let nx = if x.is_finite() && self.bounds.w.is_finite() && self.bounds.w > 0.0 {
            ((x - self.bounds.x) / self.bounds.w).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ny = if y.is_finite() && self.bounds.h.is_finite() && self.bounds.h > 0.0 {
            ((y - self.bounds.y) / self.bounds.h).clamp(0.0, 1.0)
        } else {
            0.0
        };
        [nx, ny]
    }
}

/// Immediate-mode hit-testing catalog cleared and populated alongside [`crate::display::DisplayList`].
#[derive(Clone, Debug, Default)]
pub struct HitMap {
    viewport: Rect,
    overlay_stamp: Option<cadence_app::pointer::OverlayStamp>,
    lens_sources: Vec<LensSource>,
    graph_windows: Vec<(TileId, GraphWindow)>,
    roll_heights: Vec<(TileId, RollHeight)>,
    frame_scale: Option<f32>,
    entries: Vec<HitEntry>,
}

impl HitMap {
    /// Construct an empty `HitMap` with pre-allocated entry capacity.
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            viewport: Rect::ZERO,
            overlay_stamp: None,
            lens_sources: Vec::new(),
            graph_windows: Vec::new(),
            roll_heights: Vec::new(),
            frame_scale: None,
            entries: Vec::with_capacity(cap),
        }
    }

    /// Update the logical viewport `Rect` associated with this `HitMap`.
    #[inline]
    pub fn set_viewport(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }

    /// Logical viewport `Rect` recorded when this `HitMap` was built.
    #[inline]
    pub const fn viewport(&self) -> Rect {
        self.viewport
    }

    /// Clear all recorded hit entries while retaining allocated capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.entries.clear();
        self.graph_windows.clear();
        self.roll_heights.clear();
        self.lens_sources.clear();
        self.overlay_stamp = None;
        self.frame_scale = None;
    }

    #[inline]
    pub(crate) fn record_frame(&mut self, frame: &cadence_app::view::FrameView, scale: f32) {
        self.overlay_stamp = frame.overlay_stamp.clone();
        self.lens_sources.clear();
        if frame.overlay.is_none() {
            self.lens_sources.extend(frame.lens_sources().cloned());
        }
        self.frame_scale = Some(scale);
    }

    /// One handle per uncovered lens guards the geometry emitted for all its rows.
    pub(crate) fn lens_source(&self, tile: TileId) -> Option<&LensSource> {
        self.lens_sources
            .iter()
            .find(|source| source.tile() == tile)
    }

    pub(crate) fn lens_matches(&self, frame: &cadence_app::view::FrameView, tile: TileId) -> bool {
        self.lens_source(tile).is_some_and(|source| {
            frame.overlay.is_none() && frame.lens_sources().any(|current| current == source)
        })
    }

    /// The pane being drawn. Each one emits its DeckBody before its controls.
    fn current_tile(&self) -> Option<TileId> {
        self.entries
            .iter()
            .rev()
            .find_map(|entry| match entry.target {
                HitTarget::Chrome(ChromeHit::DeckBody { tile, .. }) => Some(tile),
                _ => None,
            })
    }

    /// Keep the graph's measured window with its pane even if several show the same patch.
    pub(crate) fn record_graph_window(&mut self, window: GraphWindow) {
        if let Some(tile) = self.current_tile() {
            self.graph_windows.push((tile, window));
        }
    }

    pub(crate) fn record_roll_height(&mut self, height: RollHeight) {
        if let Some(tile) = self.current_tile() {
            self.roll_heights.push((tile, height));
        }
    }

    /// Tell the app what the frame showed, where only drawing it gives the size.
    pub(crate) fn report_drawn_sizes(&self, app: &mut cadence_app::App) {
        for &(tile, height) in &self.roll_heights {
            app.set_roll_height(tile, height);
        }
    }

    pub(crate) fn graph_window(&self, tile: TileId) -> Option<GraphWindow> {
        self.graph_windows
            .iter()
            .find(|(id, _)| *id == tile)
            .map(|(_, window)| *window)
    }

    pub(crate) fn frame_scale(&self) -> Option<f32> {
        self.frame_scale
    }

    pub(crate) fn overlay_matches(&self, frame: &cadence_app::view::FrameView) -> bool {
        self.overlay_stamp == frame.overlay_stamp
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.entries.capacity()
    }

    #[inline]
    pub fn entries(&self) -> &[HitEntry] {
        &self.entries
    }

    /// Record a hit entry clipped by `clip` on `layer`.
    /// Entries with an empty/non-finite clip or degenerate shape are ignored.
    pub fn push(&mut self, layer: HitLayer, shape: HitShape, clip: Rect, target: HitTarget) {
        if !rect_is_finite(clip) || clip.is_empty() || shape.is_empty() {
            return;
        }
        let bounds = shape.bounds();
        self.entries.push(HitEntry {
            layer,
            shape,
            clip,
            bounds,
            target,
        });
    }

    fn hits_at(&self, x: f32, y: f32) -> impl Iterator<Item = &HitEntry> {
        [HitLayer::Overlay, HitLayer::BaseFloat, HitLayer::Base]
            .into_iter()
            .flat_map(move |layer| {
                self.entries
                    .iter()
                    .rev()
                    .filter(move |entry| entry.layer == layer && entry.contains(x, y))
            })
    }

    /// Topmost hit in painter's order. Overlapping handles on the same Values
    /// canvas prefer the closest breakpoint, with paint order breaking ties.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<&HitEntry> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let mut hits = self.hits_at(x, y);
        let top = hits.next()?;
        if !top.prefers_nearest() {
            return Some(top);
        }
        std::iter::once(top)
            .chain(hits.take_while(|hit| top.same_value_canvas(hit)))
            .min_by(|a, b| a.compare_distance(b, x, y))
    }

    /// All matching hits, using the same top-to-bottom priority as [`Self::hit_test`].
    pub fn hit_test_all(&self, x: f32, y: f32) -> Vec<&HitEntry> {
        if !x.is_finite() || !y.is_finite() {
            return Vec::new();
        }
        let mut out: Vec<_> = self.hits_at(x, y).collect();
        for points in out.chunk_by_mut(|a, b| a.same_value_canvas(b)) {
            points.sort_by(|a, b| a.compare_distance(b, x, y));
        }
        out
    }

    /// Look up the topmost recorded [`HitEntry`] matching `target`
    /// (`Overlay > BaseFloat > Base`, reverse insertion order within each layer).
    pub fn find_target(&self, target: HitTarget) -> Option<&HitEntry> {
        for layer in [HitLayer::Overlay, HitLayer::BaseFloat, HitLayer::Base] {
            for entry in self.entries.iter().rev() {
                if entry.layer == layer && entry.target == target {
                    return Some(entry);
                }
            }
        }
        None
    }
}

#[inline]
fn annulus_arc_contains_angle(start_rad: f32, sweep_rad: f32, angle: f32) -> bool {
    if sweep_rad >= std::f32::consts::TAU - 1e-5 {
        return true;
    }
    let rel = (angle - start_rad).rem_euclid(std::f32::consts::TAU);
    rel <= sweep_rad + 1e-5
}

fn annulus_arc_bounds(
    center: [f32; 2],
    inner_r: f32,
    outer_r: f32,
    start_rad: f32,
    sweep_rad: f32,
) -> Rect {
    if sweep_rad >= std::f32::consts::TAU - 1e-5 {
        return Rect::new(
            center[0] - outer_r,
            center[1] - outer_r,
            outer_r * 2.0,
            outer_r * 2.0,
        );
    }
    let end_rad = start_rad + sweep_rad;
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut include = |x: f32, y: f32| {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    };
    for &r in &[inner_r, outer_r] {
        for &a in &[start_rad, end_rad] {
            include(center[0] + r * a.cos(), center[1] + r * a.sin());
        }
    }
    for &cardinal in &[
        0.0_f32,
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
        3.0 * std::f32::consts::FRAC_PI_2,
    ] {
        if annulus_arc_contains_angle(start_rad, sweep_rad, cardinal) {
            for &r in &[inner_r, outer_r] {
                include(
                    center[0] + r * cardinal.cos(),
                    center[1] + r * cardinal.sin(),
                );
            }
        }
    }
    Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    )
}

/// Evaluate quadratic Bézier `(p0, p1, p2)` at parameter `t` in `[0.0, 1.0]`.
#[inline]
pub fn eval_quad_bezier(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    [
        u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
        u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
    ]
}

#[inline]
fn point_segment_dist_sq(a: [f32; 2], b: [f32; 2], pt: [f32; 2]) -> f32 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let apx = pt[0] - a[0];
    let apy = pt[1] - a[1];
    let ab_len_sq = abx * abx + aby * aby;
    let t = if ab_len_sq > 1e-12 {
        ((apx * abx + apy * aby) / ab_len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = a[0] + abx * t - pt[0];
    let dy = a[1] + aby * t - pt[1];
    dx * dx + dy * dy
}

fn refine_golden(eval_dist_sq: &impl Fn(f32) -> f32, mut lo: f32, mut hi: f32) -> f32 {
    let mut best_d = eval_dist_sq(lo).min(eval_dist_sq(hi));
    for _ in 0..BEZIER_GOLDEN_ITERS {
        let m1 = hi - (hi - lo) * INV_PHI;
        let m2 = lo + (hi - lo) * INV_PHI;
        let d1 = eval_dist_sq(m1);
        let d2 = eval_dist_sq(m2);
        if d1 < d2 {
            hi = m2;
            if d1 < best_d {
                best_d = d1;
            }
        } else {
            lo = m1;
            if d2 < best_d {
                best_d = d2;
            }
        }
    }
    best_d.min(eval_dist_sq(0.5 * (lo + hi)))
}

/// Minimum squared Euclidean distance from `pt` to parametric curve `eval(t)` for `t ∈ [0, 1]`.
///
/// Scans `samples` coarse chord segments to bracket every local minimum (including S-curves,
/// backward feedback drapes, and tight self-feedback loops), then refines each candidate
/// bracket via golden-section search.
fn curve_min_dist_sq(eval: impl Fn(f32) -> [f32; 2], samples: usize, pt: [f32; 2]) -> f32 {
    let n = samples.max(1);
    let step = 1.0 / n as f32;
    let eval_dist_sq = |t: f32| -> f32 {
        let [bx, by] = eval(t);
        let dx = bx - pt[0];
        let dy = by - pt[1];
        dx * dx + dy * dy
    };

    let mut best_d = eval_dist_sq(0.0).min(eval_dist_sq(1.0));
    let refine_segment = |seg_idx: usize, best: &mut f32| {
        let lo = (seg_idx as f32 - 0.5).max(0.0) * step;
        let hi = (seg_idx as f32 + 1.5).min(n as f32) * step;
        let d = refine_golden(&eval_dist_sq, lo, hi);
        if d < *best {
            *best = d;
        }
    };

    let mut p_prev = eval(0.0);
    let mut d_prev = f32::INFINITY;
    let mut d_curr = f32::INFINITY;
    let mut min_seg_idx = 0_usize;
    let mut min_seg_d = f32::INFINITY;
    let mut last_refined: Option<usize> = None;

    for i in 0..n {
        let t_next = (i + 1) as f32 * step;
        let p_next = eval(t_next);
        let seg_d = point_segment_dist_sq(p_prev, p_next, pt);
        p_prev = p_next;

        if seg_d < min_seg_d {
            min_seg_d = seg_d;
            min_seg_idx = i;
        }

        if i > 0 && d_curr <= d_prev && d_curr <= seg_d {
            refine_segment(i - 1, &mut best_d);
            last_refined = Some(i - 1);
        }
        d_prev = d_curr;
        d_curr = seg_d;
    }
    if d_curr <= d_prev {
        refine_segment(n - 1, &mut best_d);
        last_refined = Some(n - 1);
    }
    if last_refined != Some(min_seg_idx) {
        refine_segment(min_seg_idx, &mut best_d);
    }
    best_d
}

/// Minimum squared Euclidean distance from point `pt` to quadratic Bézier `(p0, p1, p2)` for `t ∈ [0, 1]`.
fn quad_bezier_min_dist_sq(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], pt: [f32; 2]) -> f32 {
    curve_min_dist_sq(
        |t| eval_quad_bezier(p0, p1, p2, t),
        QUAD_BEZIER_COARSE_SAMPLES,
        pt,
    )
}

/// Minimum squared Euclidean distance from point `pt` to cubic Bézier `(p0, p1, p2, p3)` for `t ∈ [0, 1]`.
fn cubic_bezier_min_dist_sq(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p3: [f32; 2],
    pt: [f32; 2],
) -> f32 {
    curve_min_dist_sq(
        |t| eval_cubic_bezier(p0, p1, p2, p3, t),
        CUBIC_BEZIER_COARSE_SAMPLES,
        pt,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::DisplayList;
    use std::collections::HashSet;

    #[test]
    fn hit_map_enforces_three_layer_z_order_reverse_painters_order_and_clips() {
        let mut map = HitMap::default();
        let full = Rect::new(0.0, 0.0, 800.0, 600.0);
        let clip_left = Rect::new(0.0, 0.0, 150.0, 600.0);

        let body = HitTarget::Arrange(ArrangeHit::TimelineBody);
        let placement = HitTarget::Arrange(ArrangeHit::Placement {
            lane_id: 1,
            placement_id: 10,
            start_step: 0,
            length_steps: 16,
        });
        let hover_handle = HitTarget::Effect(EffectHit::FilterCutoffHandle);
        let menu_item = HitTarget::Radial(RadialHit::Petal(2));
        let top_base = HitTarget::Chrome(ChromeHit::PlayToggle);

        map.push(HitLayer::Base, HitShape::Rect(full), full, body);
        map.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(100.0, 50.0, 120.0, 40.0)),
            clip_left,
            placement,
        );
        map.push(
            HitLayer::BaseFloat,
            HitShape::Circle {
                center: [130.0, 70.0],
                radius: 16.0,
            },
            full,
            hover_handle,
        );
        map.push(
            HitLayer::Overlay,
            HitShape::Rect(Rect::new(130.0, 55.0, 30.0, 30.0)),
            full,
            menu_item,
        );
        // Emitted after BaseFloat & Overlay, but on Base layer — must NEVER beat higher layers.
        map.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(100.0, 50.0, 120.0, 40.0)),
            full,
            top_base,
        );

        // Inside Overlay rect [130..160, 55..85]: Overlay beats BaseFloat and Base.
        let hit_overlay = map.hit_test(140.0, 70.0).expect("overlay hit");
        assert_eq!(hit_overlay.target, menu_item);
        assert_eq!(hit_overlay.layer, HitLayer::Overlay);
        assert_eq!(hit_overlay.bounds, Rect::new(130.0, 55.0, 30.0, 30.0));

        // Left half of BaseFloat circle (x = 120, outside Overlay rect): BaseFloat beats Base.
        let hit_float = map.hit_test(120.0, 70.0).expect("base_float hit");
        assert_eq!(hit_float.target, hover_handle);
        assert_eq!(hit_float.layer, HitLayer::BaseFloat);
        assert_eq!(hit_float.bounds, Rect::new(114.0, 54.0, 32.0, 32.0));

        // Inside clipped-out right half of placement (x = 180 > clip_left.right() = 150):
        // placement is masked by its scissor clip, so top_base and body remain.
        let stack_clipped: Vec<HitTarget> = map
            .hit_test_all(180.0, 70.0)
            .into_iter()
            .map(|e| e.target)
            .collect();
        assert_eq!(stack_clipped, vec![top_base, body]);

        // Inside unclipped left edge of placement (x = 105, y = 70):
        // reverse insertion order within Base puts top_base before placement before body.
        let stack_left: Vec<HitTarget> = map
            .hit_test_all(105.0, 70.0)
            .into_iter()
            .map(|e| e.target)
            .collect();
        assert_eq!(stack_left, vec![top_base, placement, body]);

        // Non-finite query coordinates safely return None / empty.
        assert!(map.hit_test(f32::NAN, 70.0).is_none());
        assert!(map.hit_test(100.0, f32::INFINITY).is_none());
        assert!(map.hit_test_all(f32::NAN, 70.0).is_empty());
    }

    #[test]
    fn dense_material_hits_keep_fractional_cells_and_choose_the_nearest_breakpoint() {
        let mut map = HitMap::default();
        let clip = Rect::new(0.0, 0.0, 100.0, 100.0);
        for step in 0..4 {
            let x = 16.0 + step as f32 * 0.25;
            map.push(
                HitLayer::Base,
                HitShape::Rect(Rect::new(x, 10.0, 0.25, 10.0)),
                clip,
                HitTarget::Pattern(PatternHit::RhythmPad { step }),
            );
            map.push(
                HitLayer::Base,
                HitShape::Circle {
                    center: [x, 50.0],
                    radius: 9.0,
                },
                clip,
                HitTarget::Pattern(PatternHit::ValuePoint { index: 128 + step }),
            );
        }
        for step in 0..4 {
            let x = 16.0 + step as f32 * 0.25;
            let pad = map.hit_test(x + 0.125, 15.0).unwrap();
            assert_eq!(
                pad.target,
                HitTarget::Pattern(PatternHit::RhythmPad { step })
            );
            let point = HitTarget::Pattern(PatternHit::ValuePoint { index: 128 + step });
            assert_eq!(map.hit_test(x, 50.0).unwrap().target, point);
            assert_eq!(map.hit_test_all(x, 50.0)[0].target, point);
        }
        // Exact midpoint favors the later handle. A higher layer still wins.
        assert_eq!(
            map.hit_test(16.125, 50.0).unwrap().target,
            HitTarget::Pattern(PatternHit::ValuePoint { index: 129 })
        );
        let overlay = HitTarget::Overlay(OverlayHit::Backdrop);
        map.push(HitLayer::Overlay, HitShape::Rect(clip), clip, overlay);
        assert_eq!(map.hit_test(16.0, 50.0).unwrap().target, overlay);
    }

    #[test]
    fn hit_map_find_target_resolves_topmost_entry_and_skips_empty_clips() {
        let mut map = HitMap::default();
        let full = Rect::new(0.0, 0.0, 400.0, 300.0);
        let fader = HitTarget::Mixer(MixerHit::Fader(RackRef::Rack(3)));

        // Empty clip and degenerate shape are ignored.
        map.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(10.0, 10.0, 20.0, 100.0)),
            Rect::ZERO,
            fader,
        );
        map.push(
            HitLayer::Base,
            HitShape::Circle {
                center: [20.0, 20.0],
                radius: 0.0,
            },
            full,
            fader,
        );
        assert!(map.is_empty());

        let base_rect = Rect::new(10.0, 10.0, 20.0, 100.0);
        let float_rect = Rect::new(50.0, 20.0, 24.0, 120.0);
        map.push(HitLayer::Base, HitShape::Rect(base_rect), full, fader);
        map.push(HitLayer::BaseFloat, HitShape::Rect(float_rect), full, fader);

        let found = map.find_target(fader).expect("fader entry");
        assert_eq!(found.layer, HitLayer::BaseFloat);
        assert_eq!(found.bounds, float_rect);
        assert_eq!(found.normalized_pos(62.0, 80.0), [0.5, 0.5]);
        assert_eq!(found.normalized_pos(-10.0, 999.0), [0.0, 1.0]);
    }

    #[test]
    fn hit_shape_circle_and_quad_bezier_distance_and_bounds_are_accurate() {
        let circle = HitShape::Circle {
            center: [50.0, 80.0],
            radius: 12.0,
        };
        assert_eq!(circle.bounds(), Rect::new(38.0, 68.0, 24.0, 24.0));
        assert!(circle.contains(50.0, 80.0));
        assert!(circle.contains(62.0, 80.0));
        assert!(!circle.contains(62.1, 80.0));
        assert!((circle.distance_to_point(70.0, 80.0) - 8.0).abs() < 1e-4);

        // Symmetric quadratic arch from (0, 100) through control (100, 0) to (200, 100).
        // Exact midpoint at t = 0.5 is (100, 50).
        let wire = HitShape::QuadBezier {
            p0: [0.0, 100.0],
            p1: [100.0, 0.0],
            p2: [200.0, 100.0],
            half_tol: 8.0,
        };
        assert_eq!(wire.bounds(), Rect::new(-8.0, -8.0, 216.0, 116.0));
        assert_eq!(wire.anchor_point(), [100.0, 50.0]);
        assert!(wire.contains(100.0, 50.0));
        assert!(wire.contains(100.0, 57.5));
        assert!(wire.contains(100.0, 42.5));
        assert!(!wire.contains(100.0, 58.5));
        assert!(!wire.contains(100.0, 41.5));
        // Control point (100, 0) is 50 px away from the curve.
        assert!(!wire.contains(100.0, 0.0));
        assert!((wire.distance_to_point(100.0, 0.0) - 42.0).abs() < 1e-2);
        // Endpoints within tolerance hit cleanly.
        assert!(wire.contains(0.0, 105.0));
        assert!(wire.contains(204.0, 100.0));
    }

    #[test]
    fn hit_shape_cubic_bezier_handles_s_curves_and_feedback_loops() {
        // Standard left-to-right S-curve patch cable with exact inflection midpoint (50, 50).
        let s_cable = HitShape::CubicBezier {
            p0: [0.0, 0.0],
            p1: [80.0, 0.0],
            p2: [20.0, 100.0],
            p3: [100.0, 100.0],
            half_tol: 6.0,
        };
        assert_eq!(s_cable.bounds(), Rect::new(-6.0, -6.0, 112.0, 112.0));
        assert_eq!(s_cable.anchor_point(), [50.0, 50.0]);
        assert!(s_cable.contains(50.0, 50.0));
        assert!(s_cable.contains(0.0, 4.0));
        assert!(s_cable.contains(104.0, 100.0));

        // Sample dense points along the exact cubic curve and verify both on-curve hits
        // and off-curve misses at every quarter step.
        for &t in &[0.12, 0.25, 0.37, 0.5, 0.63, 0.75, 0.88] {
            let [cx, cy] =
                eval_cubic_bezier([0.0, 0.0], [80.0, 0.0], [20.0, 100.0], [100.0, 100.0], t);
            assert!(
                s_cable.contains(cx, cy),
                "expected on-curve point at t={t} ({cx}, {cy}) to hit"
            );
            assert!(s_cable.distance_to_point(cx, cy) <= 1e-3);
        }
        // Control points lie well off the curve.
        assert!(!s_cable.contains(80.0, 0.0));
        assert!(!s_cable.contains(20.0, 100.0));

        // Self-feedback loop cable starting and ending on the same node with wide right loop.
        let loop_cable = HitShape::CubicBezier {
            p0: [100.0, 40.0],
            p1: [180.0, 10.0],
            p2: [180.0, 90.0],
            p3: [100.0, 60.0],
            half_tol: 5.0,
        };
        let apex = eval_cubic_bezier(
            [100.0, 40.0],
            [180.0, 10.0],
            [180.0, 90.0],
            [100.0, 60.0],
            0.5,
        );
        assert!(loop_cable.contains(apex[0], apex[1]));
        assert!(loop_cable.contains(apex[0] + 4.5, apex[1]));
        assert!(!loop_cable.contains(apex[0] + 6.0, apex[1]));
        // Center of the empty interior of the loop does not hit.
        assert!(!loop_cable.contains(125.0, 50.0));

        // Asymmetric tight S-drape with two distinct local minima relative to a point near the second lobe.
        let drape = HitShape::CubicBezier {
            p0: [0.0, 0.0],
            p1: [200.0, 0.0],
            p2: [0.0, 120.0],
            p3: [200.0, 120.0],
            half_tol: 4.0,
        };
        let near_lobe2 =
            eval_cubic_bezier([0.0, 0.0], [200.0, 0.0], [0.0, 120.0], [200.0, 120.0], 0.82);
        assert!(drape.contains(near_lobe2[0], near_lobe2[1] + 3.5));
        assert!(!drape.contains(near_lobe2[0], near_lobe2[1] + 5.0));

        // Degenerate zero-length Béziers behave like a point of radius `half_tol`.
        let degen_quad = HitShape::QuadBezier {
            p0: [40.0, 40.0],
            p1: [40.0, 40.0],
            p2: [40.0, 40.0],
            half_tol: 5.0,
        };
        assert!(degen_quad.contains(43.0, 44.0));
        assert!(!degen_quad.contains(46.0, 40.0));

        let degen_cubic = HitShape::CubicBezier {
            p0: [40.0, 40.0],
            p1: [40.0, 40.0],
            p2: [40.0, 40.0],
            p3: [40.0, 40.0],
            half_tol: 5.0,
        };
        assert!(degen_cubic.contains(43.0, 44.0));
        assert!(!degen_cubic.contains(46.0, 40.0));
    }

    #[test]
    fn non_finite_and_empty_shapes_never_hit_or_push() {
        let mut dl = DisplayList::new(400.0, 300.0, 1.0);
        let target = HitTarget::Graph(GraphHit::SignalCable(0));

        dl.push_hit(HitShape::Rect(Rect::new(f32::NAN, 0.0, 50.0, 50.0)), target);
        dl.push_hit_circle([10.0, 10.0], -2.0, target);
        dl.push_hit_circle([f32::INFINITY, 10.0], 8.0, target);
        dl.push_hit_quad([0.0, 0.0], [f32::NAN, 10.0], [20.0, 0.0], 5.0, target);
        dl.push_hit_cubic(
            [0.0, 0.0],
            [10.0, 0.0],
            [20.0, 10.0],
            [30.0, 10.0],
            0.0,
            target,
        );
        // Disjoint scissor clip produces an empty clip -> skipped cleanly.
        dl.with_clip(Rect::new(900.0, 900.0, 50.0, 50.0), |dl| {
            dl.push_hit_rect(Rect::new(900.0, 900.0, 50.0, 50.0), target);
        });
        assert!(dl.hits().is_empty());

        // Valid quadratic Bézier pushed via `push_hit_quad` resolves cleanly.
        dl.push_hit_quad([0.0, 100.0], [100.0, 0.0], [200.0, 100.0], 6.0, target);
        assert_eq!(dl.hits().len(), 1);
        assert_eq!(dl.hit_test(100.0, 50.0).map(|e| e.target), Some(target));
    }

    #[test]
    fn display_list_co_emits_hits_across_layers_clips_and_clears_on_reset() {
        let mut dl = DisplayList::new(800.0, 600.0, 2.0);
        assert_eq!(dl.current_hit_layer(), HitLayer::Base);
        assert!(dl.hits().is_empty());

        let base_target = HitTarget::Chrome(ChromeHit::DeckBody {
            tile: TileId(1),
            kind: DeckKind::Arrange,
        });
        let cable_target = HitTarget::Rack(RackHit::PatchbayCable { cable_id: 7 });
        let float_target = HitTarget::Rack(RackHit::FilterHandle { module_id: None });
        let overlay_target = HitTarget::Overlay(OverlayHit::Row(1));

        dl.push_hit_rect(Rect::new(0.0, 0.0, 800.0, 600.0), base_target);
        dl.with_clip(Rect::new(100.0, 100.0, 100.0, 100.0), |dl| {
            dl.push_hit_cubic(
                [50.0, 150.0],
                [120.0, 110.0],
                [180.0, 190.0],
                [250.0, 150.0],
                7.0,
                cable_target,
            );
        });
        // Outside clip: point on cubic curve at x=50 is clipped out, falls back to base_target.
        assert_eq!(
            dl.hit_test(50.0, 150.0).map(|e| e.target),
            Some(base_target)
        );
        // Inside clip: midpoint of cubic curve at (150, 150) hits cable_target.
        assert_eq!(
            dl.hit_test(150.0, 150.0).map(|e| e.target),
            Some(cable_target)
        );

        dl.begin_base_float();
        assert_eq!(dl.current_hit_layer(), HitLayer::BaseFloat);
        dl.push_hit_circle([150.0, 150.0], 10.0, float_target);
        assert_eq!(
            dl.hit_test(150.0, 150.0).map(|e| e.target),
            Some(float_target)
        );

        dl.begin_overlay();
        assert_eq!(dl.current_hit_layer(), HitLayer::Overlay);
        dl.push_hit_rect(Rect::new(140.0, 140.0, 40.0, 20.0), overlay_target);
        assert_eq!(
            dl.hit_test(150.0, 150.0).map(|e| e.target),
            Some(overlay_target)
        );

        let cap_before = dl.hits().capacity();
        assert_eq!(dl.hits().len(), 4);

        dl.reset(1024.0, 768.0, 1.0);
        assert!(dl.hits().is_empty());
        assert_eq!(dl.current_hit_layer(), HitLayer::Base);
        assert!(dl.hits().capacity() >= cap_before);
        assert!(dl.hit_test(150.0, 150.0).is_none());
    }

    #[test]
    fn hit_target_variants_are_copy_eq_and_hashable() {
        let mut set = HashSet::new();
        let targets = [
            HitTarget::Chrome(ChromeHit::PlayToggle),
            HitTarget::Chrome(ChromeHit::TileHeader(TileId(1))),
            HitTarget::Chrome(ChromeHit::TilePinButton(TileId(2))),
            HitTarget::Chrome(ChromeHit::DeckBody {
                tile: TileId(2),
                kind: DeckKind::Mixer,
            }),
            HitTarget::Arrange(ArrangeHit::Ruler),
            HitTarget::Pattern(PatternHit::NoteBar {
                step: 4,
                voice: 0,
                midi: 60,
            }),
            HitTarget::Rack(RackHit::Tab(RackTab::Patchbay)),
            HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)),
            HitTarget::Mixer(MixerHit::Fader(RackRef::Master)),
            HitTarget::Sample(SampleHit::SliceFlag(3)),
            HitTarget::Bank(BankHit::LaunchSlot {
                lane_idx: 1,
                slot_idx: 2,
            }),
            HitTarget::Graph(GraphHit::SignalNode { col: 0, row: 1 }),
            HitTarget::Macros(MacroHit::Dial(0)),
            HitTarget::Devices(DevicesHit::Tab(DevicesTab::Audio)),
            HitTarget::Orbit(OrbitHit::PartPill {
                lane_id: 1,
                placement_id: 2,
                start_step: 0,
            }),
            HitTarget::Overlay(OverlayHit::Backdrop),
            HitTarget::Radial(RadialHit::Petal(0)),
        ];
        for t in targets {
            let copied: HitTarget = t;
            assert_eq!(copied, t);
            assert!(set.insert(t));
        }
        assert_eq!(set.len(), targets.len());
    }

    #[test]
    fn hit_shape_annulus_arc_respects_hollow_center_and_clockwise_sector_wrap() {
        // Top 12 o'clock petal wedge spanning -120° .. -60° (centered at -90° = -FRAC_PI_2).
        let top_wedge = HitShape::AnnulusArc {
            center: [200.0, 200.0],
            inner_r: 40.0,
            outer_r: 120.0,
            start_rad: -2.0 * std::f32::consts::FRAC_PI_3,
            sweep_rad: std::f32::consts::FRAC_PI_3,
        };
        // Hollow center (dist = 10 < 40) must NOT hit!
        assert!(!top_wedge.contains(200.0, 190.0));
        // Inside 12 o'clock wedge (dist = 80, angle = -90°): hits cleanly.
        assert!(top_wedge.contains(200.0, 120.0));
        // Outside outer radius (dist = 130 > 120): misses.
        assert!(!top_wedge.contains(200.0, 70.0));
        // Neighboring 3 o'clock sector (angle = 0°): misses.
        assert!(!top_wedge.contains(280.0, 200.0));
    }
}
