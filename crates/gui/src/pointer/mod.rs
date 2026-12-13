//! Immediate-mode pointer controller (`PointerController`), synthetic gesture runner,
//! and live hover & drag-to-patch GPU overlay renderer over co-emitted [`HitMap`] geometry.
//!
//! Live and simulated gestures invoke narrow capability operations on [`App`].

use crate::decks::build_display_list;
use crate::display::{DisplayList, QuadStyle, Rect};
use crate::hit::{
    eval_quad_bezier, ArrangeHit, BankHit, ChromeHit, DevicesHit, EffectHit, EqBandKind, GraphHit,
    HitEntry as HoverState, HitLayer, HitMap, HitShape, HitTarget, MacroHit, MixerHit, OrbitHit,
    OverlayHit, PatternHit, RackHit, RadialHit, SampleHit, TakeHit,
};
use crate::theme::Theme;
use crate::widgets::primitives::{draw_arc_polyline, draw_circle_outline, eval_cubic_bezier};
use crate::widgets::radial_halo::{
    draw_marking_ray_overlay, marking_ray_deadzone, radial_sector_for_ray,
};
use cadence_app::layout::{DeckKind, DropZone, SplitAxis, SplitId, TileId};
use cadence_app::pointer::{
    BindingSource, ChainOp, ControlOp, DragOp, GraphOp, LensOp, MaterialOp, MixerOp, OverlayOp,
    PatternNoteSource, PerformanceOp, SampleOp, ScoreOp, SoundOp, ViewportOp, ViewportTarget,
    WorkspaceOp,
};
use cadence_app::pointer::{OverlayStamp, PointerObservation, RingOp, SheetOp};
use cadence_app::view::{
    ArrangeDeckView, ControlView, DeckView, EffectDeckView, EffectVisualView, FrameView,
    MacrosDeckView, MixerDeckView, MixerSlot, ModuleVisualView, OverlayView, PatternContentView,
    PatternDeckView, RackLensView, RackLensVisualView, RadialPetalKindView, SampleDeckView,
};
use cadence_app::view::{
    AudioSnapshot, EffectParam, ModuleKindTag, ModuleParam, OutParam, ParamRef, RackRef, ValueUnit,
    CHANNEL_GAIN_UNITY_NORM,
};
use cadence_app::{App, Outcome, RadialTarget};
use std::time::{Duration, Instant};
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;
use winit::window::CursorIcon;

/// Maximum elapsed time between two left-clicks to register a double-click (`320 ms`).
mod binding;
mod click;
mod drag;
mod geometry;
mod lens_hit;
mod marquee;
mod motion;
use motion::{ControlDrag, MaterialDrag, SampleDrag, ScoreDrag, TimelineOrigin, WorkspaceDrag};
mod patch;
mod promote;
mod scroll;
#[cfg(test)]
mod tests;

use self::geometry::*;

pub const DOUBLE_CLICK_MAX_DURATION: Duration = Duration::from_millis(320);
/// Maximum logical cursor travel between two left-clicks to register a double-click (`6.0 px`).
pub const DOUBLE_CLICK_MAX_DIST_PX: f32 = 6.0;
/// Minimum logical cursor travel before a left press promotes into an active drag (`3.0 px`).
pub const DRAG_START_SLOP_PX: f32 = 3.0;
/// Minimum logical cursor travel before a middle press promotes from a quick action into 2D grab-pan (`4.0 px`).
pub const MIDDLE_PAN_SLOP_PX: f32 = 4.0;
/// Logical pixel divisor translating `Middle-Drag` 2D canvas grab-pan into deck scroll steps (`28.0 px`).
pub const MIDDLE_PAN_PX_PER_STEP: f32 = 28.0;
/// Maximum duration of a stationary 3-finger trackpad tap (`320 ms`).
pub const THREE_FINGER_TAP_MAX_DURATION: Duration = Duration::from_millis(320);
/// Maximum normalized `[0..1]` per-finger trackpad drift allowed for a 3-finger tap (`0.055`).
pub const THREE_FINGER_TAP_MAX_NORM_DRIFT: f32 = 0.055;
/// Fine-precision drag multiplier when `Shift` is held (`0.1×` = 10× fine precision).
pub const FINE_PRECISION_SCALE: f32 = 0.1;
/// Magnetic input-port snap radius for drag-to-patch cable authoring (`18.0 px`).
pub const MAGNETIC_PORT_SNAP_RADIUS_PX: f32 = 18.0;
/// Logical pixel scroll divisor translating trackpad `PixelDelta` into discrete wheel lines.
pub const WHEEL_PIXEL_PER_LINE: f32 = 36.0;
/// Maximum wheel line step clamp per event (`±6.0` lines).
pub const MAX_WHEEL_STEPS: f32 = 6.0;
/// Full-scale 1D fader / rotary knob `(dx - dy)` drag travel in logical pixels (`180.0 px`).
pub const FADER_VERTICAL_SENSITIVITY_PX: f32 = 180.0;
/// Logical pixel travel per discrete stepped-switch / toolbar increment (`16.0 px`, `160.0 px` with `Shift`).
pub const STEPPED_CONTROL_PX_PER_STEP: f32 = 16.0;

const MIN_PLOT_SPAN: f32 = 60.0;
const MOTION_EPSILON: f32 = 1e-4;
const VALUE_EPSILON: f32 = 1e-5;

fn plot_span(length: f32, fallback: f32) -> f32 {
    if length.is_finite() && length > 1.0 {
        length.max(MIN_PLOT_SPAN)
    } else {
        fallback
    }
}

/// Convert a normalized logarithmic frequency range to its displayed width.
fn frequency_drag_span(param: EffectParam, plot_width: f32, freq_high_hz: f32) -> f32 {
    let (lo, hi) = param.range();
    let range = (hi / lo).ln() / (freq_high_hz / 20.0).ln();
    (plot_width * range.clamp(0.15, 1.0)).max(MIN_PLOT_SPAN)
}
fn control_drag_span(length: f32, scale: f32) -> f32 {
    length.clamp(100.0 * scale, 240.0 * scale)
}
fn pan_drag_span(length: f32, scale: f32) -> f32 {
    length.clamp(80.0 * scale, 180.0 * scale)
}
use cadence_app::view::WHEEL_ZOOM_BASE_FACTOR;
const PINCH_MIN_FACTOR: f32 = 0.5;
const PINCH_MAX_FACTOR: f32 = 2.0;
const HANDLE_2D_X_SENSITIVITY_PX: f32 = 220.0;
const HANDLE_2D_Y_SENSITIVITY_PX: f32 = 160.0;
const DIAL_HORIZ_WEIGHT: f32 = 1.0;
const SYNTHETIC_DRAG_MIN_STEPS: usize = 1;
const PATCH_CORD_CURVE_STEPS: usize = 28;
const HOVER_CURVE_STEPS: usize = 24;

/// Mouse button normalized across `winit` events and synthetic pointer gestures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerButtonKind {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl PointerButtonKind {
    /// Map a `winit` [`MouseButton`] to [`PointerButtonKind`].
    pub const fn from_winit(button: MouseButton) -> Option<Self> {
        match button {
            MouseButton::Left => Some(Self::Left),
            MouseButton::Right => Some(Self::Right),
            MouseButton::Middle => Some(Self::Middle),
            MouseButton::Back => Some(Self::Back),
            MouseButton::Forward => Some(Self::Forward),
            MouseButton::Other(_) => None,
        }
    }
}

/// Keyboard modifier flags normalized across `winit` events and synthetic pointer gestures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointerMods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl PointerMods {
    /// Construct [`PointerMods`] from `winit`'s [`ModifiersState`].
    #[inline]
    pub fn from_winit(mods: ModifiersState) -> Self {
        Self {
            shift: mods.shift_key(),
            ctrl: mods.control_key(),
            alt: mods.alt_key(),
            meta: mods.super_key(),
        }
    }

    /// Fine-precision scale factor (`0.1` when `Shift` is held, `1.0` otherwise).
    #[inline]
    pub const fn precision_scale(self) -> f32 {
        if self.shift {
            FINE_PRECISION_SCALE
        } else {
            1.0
        }
    }
}

/// Semantic cursor hint returned by [`PointerController`] and mapped onto OS window cursors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PointerCursorKind {
    #[default]
    Default,
    Pointer,
    EwResize,
    NsResize,
    Grab,
    Grabbing,
    Crosshair,
}

impl PointerCursorKind {
    /// Convert this semantic cursor hint into a `winit` [`CursorIcon`].
    #[inline]
    pub const fn to_winit_cursor_icon(self) -> CursorIcon {
        match self {
            Self::Default => CursorIcon::Default,
            Self::Pointer => CursorIcon::Pointer,
            Self::EwResize => CursorIcon::EwResize,
            Self::NsResize => CursorIcon::NsResize,
            Self::Grab => CursorIcon::Grab,
            Self::Grabbing => CursorIcon::Grabbing,
            Self::Crosshair => CursorIcon::Crosshair,
        }
    }
}

/// Logical-coordinate pointer event consumed by [`PointerController::handle_event`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerEvent {
    Move {
        x: f32,
        y: f32,
        mods: PointerMods,
    },
    ButtonDown {
        x: f32,
        y: f32,
        button: PointerButtonKind,
        mods: PointerMods,
    },
    ButtonUp {
        x: f32,
        y: f32,
        button: PointerButtonKind,
        mods: PointerMods,
    },
    Wheel {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        mods: PointerMods,
    },
    Pinch {
        x: f32,
        y: f32,
        delta: f32,
        mods: PointerMods,
    },
    Leave,
}

/// High-level atomic pointer gesture executed through the production [`PointerController`]
/// state machine (shared by control-socket requests and automated tests).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SyntheticPointerGesture {
    Move {
        x: f32,
        y: f32,
        mods: PointerMods,
    },
    Click {
        x: f32,
        y: f32,
        button: PointerButtonKind,
        mods: PointerMods,
    },
    DoubleClick {
        x: f32,
        y: f32,
        button: PointerButtonKind,
        mods: PointerMods,
    },
    RightClick {
        x: f32,
        y: f32,
        mods: PointerMods,
    },
    Drag {
        from_x: f32,
        from_y: f32,
        to_x: f32,
        to_y: f32,
        button: PointerButtonKind,
        mods: PointerMods,
        steps: usize,
    },
    Wheel {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        mods: PointerMods,
    },
    Pinch {
        x: f32,
        y: f32,
        delta: f32,
        mods: PointerMods,
    },
}

/// Anchored Capsule Radial request emitted on right-click or sibling re-anchoring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadialRequest {
    pub target: HitTarget,
    pub anchor_x: f32,
    pub anchor_y: f32,
}

/// Structured result of processing one pointer event or synthetic gesture.
#[derive(Clone, Debug, Default)]
pub struct PointerResult {
    pub outcome: Outcome,
    pub redraw: bool,
    pub cursor: PointerCursorKind,
    pub radial: Option<RadialRequest>,
    pub hovered: Option<HitTarget>,
}

impl PointerResult {
    /// Merge a subsequent pointer step result into `self`.
    pub fn merge(&mut self, other: Self) {
        self.outcome.merge(other.outcome);
        self.redraw |= other.redraw;
        self.cursor = other.cursor;
        if other.radial.is_some() {
            self.radial = other.radial;
        }
        self.hovered = other.hovered;
    }
}

/// Input trigger currently driving a `0ms` Marking-Menu / Cursor Pie ray gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RayTrigger {
    RightButton,
    PieKey(char),
}

#[derive(Clone, Debug)]
struct RadialRayGesture {
    stamp: OverlayStamp,
    trigger: RayTrigger,
    center: [f32; 2],
    current: [f32; 2],
    aimed_petal: Option<usize>,
    left_center: bool,
}

impl RadialRayGesture {
    fn begin(
        app: &mut App,
        outcome: &mut Outcome,
        target: RadialTarget,
        trigger: RayTrigger,
        center: [f32; 2],
    ) -> Option<Self> {
        let [anchor_x, anchor_y] = center;
        outcome.merge(
            app.pointer_overlay(OverlayOp::OpenRadial {
                target,
                anchor_x,
                anchor_y,
            })
            .ok()?,
        );
        let stamp = app.overlay_stamp()?;
        Some(Self {
            stamp,
            trigger,
            center,
            current: center,
            aimed_petal: None,
            left_center: false,
        })
    }

    fn matches(&self, frame: &FrameView) -> bool {
        frame.overlay_stamp.as_ref() == Some(&self.stamp)
    }
}

#[derive(Clone, Copy, Debug)]
enum MiddleGesture {
    /// Middle button is pressed within [`MIDDLE_PAN_SLOP_PX`]; stationary release toggles `Phrase Bloom` on Pattern `Notes` or opens Target Pie.
    Pending {
        origin: [f32; 2],
        target: Option<ViewportTarget>,
    },
    /// Promoted (`>= 4.0 px`) into 2D canvas grab-panning across the hovered deck.
    Panning {
        target: ViewportTarget,
        last_pos: [f32; 2],
        accum: [f32; 2],
    },
}

/// Zero-allocation recognizer distinguishing stationary 3-finger trackpad taps (toggling `e` Mode)
/// from 2-finger clicks, 3-finger swipes/drags, and 4-finger OS desktop gestures.
#[derive(Clone, Copy, Debug, Default)]
pub struct ThreeFingerTapTracker {
    started_at: Option<Instant>,
    peak_fingers: usize,
    cancelled: bool,
    origins: [Option<(usize, [f32; 2])>; 6],
}

impl ThreeFingerTapTracker {
    /// Construct a fresh idle [`ThreeFingerTapTracker`].
    pub const fn new() -> Self {
        Self {
            started_at: None,
            peak_fingers: 0,
            cancelled: false,
            origins: [None; 6],
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    /// Feed the current snapshot of active indirect trackpad touches `(identity_id, [norm_x, norm_y])`.
    /// Returns `true` strictly on the falling edge when all 3 fingers lift within `320 ms` and `<= 0.055` drift.
    pub fn update(
        &mut self,
        now: Instant,
        active_touches: &[(usize, [f32; 2])],
        any_cancelled: bool,
    ) -> bool {
        if any_cancelled {
            self.reset();
            return false;
        }
        if !active_touches.is_empty() {
            let t0 = *self.started_at.get_or_insert(now);
            if now.saturating_duration_since(t0) > THREE_FINGER_TAP_MAX_DURATION {
                self.cancelled = true;
            }
            self.peak_fingers = self.peak_fingers.max(active_touches.len());
            if self.peak_fingers > 3 {
                self.cancelled = true;
            }
            for &(id, pos) in active_touches {
                if !pos[0].is_finite() || !pos[1].is_finite() {
                    self.cancelled = true;
                    continue;
                }
                if let Some((_, orig)) = self
                    .origins
                    .iter()
                    .flatten()
                    .copied()
                    .find(|&(oid, _)| oid == id)
                {
                    if (pos[0] - orig[0]).hypot(pos[1] - orig[1]) > THREE_FINGER_TAP_MAX_NORM_DRIFT
                    {
                        self.cancelled = true;
                    }
                } else if let Some(slot) = self.origins.iter_mut().find(|s| s.is_none()) {
                    *slot = Some((id, pos));
                } else {
                    self.cancelled = true;
                }
            }
            return false;
        }

        let Some(t0) = self.started_at else {
            return false;
        };
        let fired = !self.cancelled
            && self.peak_fingers == 3
            && now.saturating_duration_since(t0) <= THREE_FINGER_TAP_MAX_DURATION;
        self.reset();
        fired
    }
}

#[derive(Clone, Copy, Debug)]
enum DragAxis {
    Horizontal,
    Vertical,
    Dial,
}

#[derive(Clone, Debug)]
enum SteppedControlKind {
    ControlRow(usize),
    SampleToolbar {
        source: cadence_app::pointer::LensSource,
        field_idx: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MarqueeKind {
    PatternNotes(Option<TileId>),
    PatternSteps {
        tile: Option<TileId>,
        origin_step: usize,
    },
    Arrange(TileId),
    Take,
}

#[derive(Clone, Debug, PartialEq)]
enum PressIdentity {
    Timeline(TimelineOrigin),
    Overlay(OverlayStamp),
    Lens(Option<lens_hit::LensHit>),
}

impl PressIdentity {
    fn capture(tile: Option<TileId>, target: HitTarget, frame: &FrameView, hits: &HitMap) -> Self {
        if let (HitTarget::Overlay(_) | HitTarget::Radial(_), Some(stamp)) =
            (target, &frame.overlay_stamp)
        {
            return Self::Overlay(stamp.clone());
        }
        if matches!(
            target,
            HitTarget::Arrange(
                ArrangeHit::Ruler
                    | ArrangeHit::Placement { .. }
                    | ArrangeHit::PlacementResizeRight { .. }
            ) | HitTarget::Pattern(
                PatternHit::PianoRollBody
                    | PatternHit::StepRuler
                    | PatternHit::NoteBar { .. }
                    | PatternHit::NoteResizeRight { .. }
                    | PatternHit::VelocityStem { .. }
                    | PatternHit::ValuePoint { .. }
                    | PatternHit::ValueCanvas
            ) | HitTarget::Orbit(OrbitHit::PhaseHandle { .. })
        ) {
            if let Some(source) = tile.and_then(|id| TimelineOrigin::capture(id, frame, hits)) {
                return Self::Timeline(source);
            }
        }
        Self::Lens(lens_hit::LensHit::capture(tile, target, frame, hits))
    }

    fn same_target(&self, other: &Self, target: HitTarget) -> bool {
        match (self, other, target) {
            (Self::Overlay(first), Self::Overlay(next), HitTarget::Overlay(OverlayHit::Row(_))) => {
                first.same_rows(next)
            }
            _ => self == other,
        }
    }

    fn on_map(&self, hits: &HitMap) -> bool {
        match self {
            Self::Lens(Some(lens_hit::LensHit::Resolved(source, _))) => {
                hits.lens_source(source.tile()) == Some(source)
            }
            Self::Lens(Some(lens_hit::LensHit::Missing)) => false,
            Self::Timeline(_) | Self::Lens(None) | Self::Overlay(_) => true,
        }
    }

    fn matches(
        &self,
        tile: Option<TileId>,
        target: HitTarget,
        frame: &FrameView,
        hits: &HitMap,
    ) -> bool {
        self.on_map(hits) && self.same_target(&Self::capture(tile, target, frame, hits), target)
    }
}

#[derive(Debug)]
struct RecentClick {
    time: Instant,
    pos: [f32; 2],
    target: HitTarget,
    identity: PressIdentity,
}

impl RecentClick {
    fn nearby(&self, now: Instant, [x, y]: [f32; 2], scale: f32) -> bool {
        now.saturating_duration_since(self.time) <= DOUBLE_CLICK_MAX_DURATION
            && (x - self.pos[0]).hypot(y - self.pos[1]) <= DOUBLE_CLICK_MAX_DIST_PX * scale
    }
}

#[derive(Clone, Debug)]
enum ActiveDrag {
    /// Left button is pressed and waiting to cross [`DRAG_START_SLOP_PX`] before promoting.
    Pending {
        target: HitTarget,
        identity: PressIdentity,
        bounds: Rect,
        clip: Rect,
        origin: [f32; 2],
        press_mods: PointerMods,
        draggable: bool,
    },
    Control(ControlDrag),
    Material(TimelineOrigin, MaterialDrag),
    Score(TimelineOrigin, ScoreDrag),
    Sample(SampleDrag),
    Workspace(WorkspaceDrag),
    /// Modular Rack magnetic drag-to-patch cable authoring from an output port.
    PatchCable(patch::PatchCableDrag),
    /// `Shift + Left-Drag` rubber-band box multi-selection across Pattern, Arrange, or Take.
    MarqueeSelect {
        kind: MarqueeKind,
        canvas_bounds: Rect,
        origin: [f32; 2],
        current: [f32; 2],
        last_box: Option<(usize, usize, usize, usize)>,
    },
}

#[derive(Clone, Debug)]
enum Param1DKind {
    Fader(RackRef),
    Pan(RackRef),
    Macro(u8),
    Param(ParamRef),
    RadialPetal { stamp: OverlayStamp, index: usize },
}

#[derive(Clone, Copy, Debug)]
enum SampleMarkerKind {
    CropStart,
    CropEnd,
    LoopStart,
    LoopEnd,
    Slice(usize),
}

impl ActiveDrag {
    fn is_promoted(&self) -> bool {
        !matches!(self, Self::Pending { .. })
    }

    fn uses_undo_drag_session(&self) -> bool {
        match self {
            Self::Control(_) => true,
            Self::Material(_, drag) => drag.edits_document(),
            Self::Score(_, drag) => drag.edits_document(),
            Self::Sample(SampleDrag::Marker { .. }) => true,
            Self::Sample(SampleDrag::CursorScrub { .. })
            | Self::Workspace(_)
            | Self::MarqueeSelect { .. }
            | Self::PatchCable(_)
            | Self::Pending { .. } => false,
        }
    }
}

/// Immediate-mode mouse & trackpad state machine shared by the live `winit` frontend
/// and headless/control-socket pointer gestures.
#[derive(Debug, Default)]
pub struct PointerController {
    cursor_pos: Option<[f32; 2]>,
    hovered: Option<HoverState>,
    active_drag: Option<ActiveDrag>,
    drag_highlight_target: Option<HitTarget>,
    middle_gesture: Option<MiddleGesture>,
    right_ray: Option<RadialRayGesture>,
    wheel_accum: Option<scroll::WheelCarry>,
    last_click: Option<RecentClick>,
    last_radial_request: Option<RadialRequest>,
    /// Each newly opened ring starts with the cursor at rest.
    radial_sig: Option<OverlayStamp>,
    radial_open_cursor: Option<[f32; 2]>,
}

impl PointerController {
    /// Construct a fresh idle [`PointerController`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Last known cursor position in logical viewport coordinates.
    #[inline]
    pub fn cursor_pos(&self) -> Option<[f32; 2]> {
        self.cursor_pos
    }

    /// Currently hovered `(HitTarget, Rect)` under the cursor, if any.
    #[inline]
    pub fn hovered(&self) -> Option<(HitTarget, Rect)> {
        self.hovered.map(|h| (h.target, h.bounds))
    }

    /// True while a promoted drag gesture or latched Marking-Menu scrub is actively tracking cursor movement.
    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.active_drag
            .as_ref()
            .is_some_and(ActiveDrag::is_promoted)
            || matches!(self.middle_gesture, Some(MiddleGesture::Panning { .. }))
            || self.right_ray.is_some()
    }

    /// True while dragging a live Rack patch cable from an output jack.
    #[inline]
    pub fn is_patching(&self) -> bool {
        matches!(self.active_drag, Some(ActiveDrag::PatchCable(_)))
    }

    /// Last emitted right-click [`RadialRequest`], if any.
    #[inline]
    pub fn last_radial_request(&self) -> Option<RadialRequest> {
        self.last_radial_request
    }

    /// Take and clear the pending right-click [`RadialRequest`].
    #[inline]
    pub fn take_radial_request(&mut self) -> Option<RadialRequest> {
        self.last_radial_request.take()
    }

    /// Active held Pie key (`'q'`, `'g'`, `'t'`, `'z'`, or `'v'`) when a Key-Hold Cursor Pie ray is armed.
    #[inline]
    pub fn active_pie_key(&self) -> Option<char> {
        match self.right_ray.as_ref().map(|ray| ray.trigger) {
            Some(RayTrigger::PieKey(c)) => Some(c),
            _ => None,
        }
    }

    /// Clear any accumulated fractional trackpad/wheel scroll remainder (e.g. on `TouchPhase::Started`/`Ended`).
    #[inline]
    pub fn reset_wheel_accum(&mut self) {
        self.wheel_accum = None;
    }

    /// Cancel any in-progress press, drag, or radial ray (e.g. on window focus loss or `Esc`)
    /// and close any active Undo drag coalescing boundary cleanly.
    pub fn cancel_active_drag(&mut self, app: &mut App) -> bool {
        let mut cancelled = false;
        if self.middle_gesture.take().is_some() {
            cancelled = true;
        }
        if self.right_ray.take().is_some() {
            cancelled = true;
        }
        if let Some(drag) = self.active_drag.take() {
            self.drag_highlight_target = None;
            if drag.uses_undo_drag_session() {
                app.end_drag();
            }
            cancelled = true;
        }
        cancelled
    }

    /// Process one [`PointerEvent`] against the live `App`, last rendered `FrameView`,
    /// and its co-emitted [`HitMap`].
    pub fn handle_event(
        &mut self,
        event: PointerEvent,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        self.handle_event_at(Instant::now(), event, app, frame, hits)
    }

    /// Execute one [`SyntheticPointerGesture`] through the exact same state machine as live events.
    pub fn apply_synthetic_gesture(
        &mut self,
        gesture: SyntheticPointerGesture,
        app: &mut App,
        snapshot: &AudioSnapshot,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let now = Instant::now();
        let mut combined = PointerResult::default();
        let mut run = |ctrl: &mut Self, ev: PointerEvent| {
            let res = ctrl.handle_event_at(now, ev, app, frame, hits);
            combined.merge(res);
        };

        match gesture {
            SyntheticPointerGesture::Move { x, y, mods } => {
                run(self, PointerEvent::Move { x, y, mods });
            }
            SyntheticPointerGesture::Click { x, y, button, mods } => {
                run(self, PointerEvent::Move { x, y, mods });
                run(self, PointerEvent::ButtonDown { x, y, button, mods });
                run(self, PointerEvent::ButtonUp { x, y, button, mods });
            }
            SyntheticPointerGesture::DoubleClick { x, y, button, mods } => {
                let click = SyntheticPointerGesture::Click { x, y, button, mods };
                let mut result = self.apply_synthetic_gesture(click, app, snapshot, frame, hits);
                if let Some(scale) = hits.frame_scale() {
                    // The first click can preview a different item, rearrange the
                    // list, dismiss the overlay, or replace the whole workflow.
                    let refreshed = app.frame_view(snapshot, &frame.chrome.audio_status);
                    let same_sheet = match (&frame.overlay_stamp, &refreshed.overlay_stamp) {
                        (Some(first), Some(next)) => first.same_rows(next),
                        (None, None) => true,
                        _ => false,
                    };
                    if !same_sheet || !hits.overlay_matches(frame) {
                        self.last_click = None;
                        return result;
                    }
                    let viewport = hits.viewport();
                    let theme = Theme::from_id(refreshed.chrome.theme);
                    let list =
                        build_display_list(&refreshed, viewport.w, viewport.h, scale, &theme);
                    result.merge(self.apply_synthetic_gesture(
                        click,
                        app,
                        snapshot,
                        &refreshed,
                        list.hits(),
                    ));
                } else {
                    result.merge(self.apply_synthetic_gesture(click, app, snapshot, frame, hits));
                }
                return result;
            }
            SyntheticPointerGesture::RightClick { x, y, mods } => {
                run(self, PointerEvent::Move { x, y, mods });
                run(
                    self,
                    PointerEvent::ButtonDown {
                        x,
                        y,
                        button: PointerButtonKind::Right,
                        mods,
                    },
                );
                run(
                    self,
                    PointerEvent::ButtonUp {
                        x,
                        y,
                        button: PointerButtonKind::Right,
                        mods,
                    },
                );
            }
            SyntheticPointerGesture::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
                button,
                mods,
                steps,
            } => {
                let n = steps.max(SYNTHETIC_DRAG_MIN_STEPS);
                run(
                    self,
                    PointerEvent::Move {
                        x: from_x,
                        y: from_y,
                        mods,
                    },
                );
                run(
                    self,
                    PointerEvent::ButtonDown {
                        x: from_x,
                        y: from_y,
                        button,
                        mods,
                    },
                );
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let x = from_x + (to_x - from_x) * t;
                    let y = from_y + (to_y - from_y) * t;
                    run(self, PointerEvent::Move { x, y, mods });
                }
                run(
                    self,
                    PointerEvent::ButtonUp {
                        x: to_x,
                        y: to_y,
                        button,
                        mods,
                    },
                );
            }
            SyntheticPointerGesture::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                mods,
            } => {
                run(
                    self,
                    PointerEvent::Wheel {
                        x,
                        y,
                        delta_x,
                        delta_y,
                        mods,
                    },
                );
            }
            SyntheticPointerGesture::Pinch { x, y, delta, mods } => {
                run(self, PointerEvent::Pinch { x, y, delta, mods });
            }
        }
        combined
    }

    /// Render crisp floating hover halos and active magnetic drag-to-patch cubic Bézier cables
    /// into `dl` strictly using semantic `&Theme` tokens.
    /// Re-synchronize cached hover state against a freshly rebuilt [`HitMap`] so hover halos never
    /// linger at stale positions or across closed overlay layers after `Esc`, scroll, zoom, or resize.
    pub fn sync_hover(&mut self, hits: &HitMap) -> bool {
        match self.cursor_pos {
            Some([x, y]) if x.is_finite() && y.is_finite() => self.update_hover(x, y, hits),
            _ => self.hovered.take().is_some(),
        }
    }

    /// Re-synchronize cached hover state AND update `App`'s hover-first [`HoveredContext`].
    pub fn sync_hover_with_app(&mut self, app: &mut App, frame: &FrameView, hits: &HitMap) -> bool {
        let next_sig = match frame.overlay.as_ref() {
            Some(OverlayView::Radial(_)) => frame.overlay_stamp.clone(),
            _ => None,
        };
        let same_ring = match (&self.radial_sig, &next_sig) {
            (Some(old), Some(new)) => old.same_ring(new),
            (None, None) => true,
            _ => false,
        };
        if !same_ring {
            self.radial_open_cursor = next_sig.as_ref().and(self.cursor_pos);
            self.radial_sig = next_sig;
        }
        let suppressed = frame.interaction.hover_suppressed;
        let mut changed = self.cancel_stale_drag(app, frame, hits);
        if suppressed {
            return self.hovered.take().is_some() || changed;
        }
        changed |= self.sync_hover(hits);
        match self.cursor_pos {
            Some(pos) if pos[0].is_finite() && pos[1].is_finite() => {
                let ctx = build_hovered_context(pos, self.hovered, frame, hits);
                app.observe_pointer(PointerObservation::Refresh(Some(ctx)));
            }
            _ => app.observe_pointer(PointerObservation::Refresh(None)),
        }
        changed
    }

    pub fn draw_pointer_overlays(&self, dl: &mut DisplayList, theme: &Theme) {
        let patch_state = match &self.active_drag {
            Some(ActiveDrag::PatchCable(cable)) => Some(cable),
            _ => None,
        };
        let marquee_state = match &self.active_drag {
            Some(ActiveDrag::MarqueeSelect {
                canvas_bounds,
                origin,
                current,
                ..
            }) => Some((*canvas_bounds, *origin, *current)),
            _ => None,
        };
        let ray_state = match &self.right_ray {
            Some(RadialRayGesture {
                center, current, ..
            }) if (current[0] - center[0]).hypot(current[1] - center[1])
                >= theme.scale_px(DOUBLE_CLICK_MAX_DIST_PX) =>
            {
                Some((*center, *current, false))
            }
            _ => None,
        };
        let tile_snap_state = match &self.active_drag {
            Some(ActiveDrag::Workspace(WorkspaceDrag::TileHeaderDock {
                drop_target: Some((_, tile_rect, zone)),
                ..
            })) => Some((*tile_rect, *zone)),
            _ => None,
        };
        let binding_state = match &self.active_drag {
            Some(ActiveDrag::Workspace(WorkspaceDrag::BindControl {
                source,
                origin,
                current,
                drop_target,
            })) => Some((*source, *origin, *current, drop_target.clone())),
            _ => None,
        };
        let ghost_state = self.active_duplicate_ghost_rects(dl, theme);
        let is_promoted_drag = self
            .active_drag
            .as_ref()
            .is_some_and(ActiveDrag::is_promoted);
        let hover_state = if patch_state.is_some()
            || ray_state.is_some()
            || marquee_state.is_some()
            || tile_snap_state.is_some()
            || binding_state.is_some()
        {
            None
        } else if is_promoted_drag {
            self.drag_highlight_target
                .and_then(|t| dl.hits().find_target(t))
                .copied()
                .filter(|h| should_highlight_hover(h.target))
        } else if self.hovered.is_some()
            && !dl.hits().entries().is_empty()
            && self.cursor_pos.is_some()
        {
            let [x, y] = self.cursor_pos.unwrap_or_default();
            dl.hits().hit_test(x, y).copied().filter(|h| {
                should_highlight_hover(h.target)
                    && !(self.radial_open_cursor.is_some()
                        && matches!(h.target, HitTarget::Radial(RadialHit::Petal(_))))
            })
        } else {
            self.hovered.filter(|h| {
                should_highlight_hover(h.target)
                    && !(self.radial_open_cursor.is_some()
                        && matches!(h.target, HitTarget::Radial(RadialHit::Petal(_))))
            })
        };

        if patch_state.is_none()
            && ray_state.is_none()
            && marquee_state.is_none()
            && tile_snap_state.is_none()
            && binding_state.is_none()
            && ghost_state.is_none()
            && hover_state.is_none()
        {
            return;
        }

        // Transition Base -> BaseFloat so hover halos and live patch cords draw cleanly above
        // deck content; when an Overlay is already open, draw directly on top of the Overlay layer.
        let current_layer = dl.current_hit_layer();
        if current_layer == HitLayer::Base {
            dl.begin_base_float();
        }

        if let Some(hover) = hover_state {
            let expected_layer = match current_layer {
                HitLayer::Overlay => HitLayer::Overlay,
                HitLayer::Base | HitLayer::BaseFloat => HitLayer::Base,
            };
            if hover.layer == expected_layer && !hover.clip.is_empty() && !hover.shape.is_empty() {
                draw_hover_halo(dl, hover, theme);
            }
        }

        if let Some((clip_rect, ghosts)) = ghost_state {
            if !clip_rect.is_empty() {
                dl.with_clip(clip_rect, |dl| {
                    let fill = theme.translucent_tint(theme.accent.playhead, 0.22);
                    let border = theme.focus_ring(theme.accent.playhead);
                    for g in ghosts {
                        let visible = g.intersect(clip_rect);
                        if !visible.is_empty() {
                            dl.panel(g, fill, border, 3.0, 1.2, 0.14);
                        }
                    }
                });
            }
        }

        if let Some(cable) = patch_state {
            cable.draw(dl, theme);
        }

        if let Some((origin, tip, locked)) = ray_state {
            draw_marking_ray_overlay(dl, origin, tip, locked, theme);
        }

        if let Some((tile_rect, zone)) = tile_snap_state {
            let preview = crate::layout::drop_zone_preview_rect(tile_rect, zone);
            crate::chrome::draw_tile_snap_overlay(dl, preview, zone, theme);
        }

        if let Some((source, origin, current, drop_target)) = binding_state {
            draw_binding_overlay(
                dl,
                dl.viewport,
                source,
                origin,
                current,
                drop_target
                    .as_ref()
                    .map(|(_, rect, label)| (*rect, label.as_str())),
                theme,
            );
        }

        if let Some((canvas_bounds, origin, current)) = marquee_state {
            let x0 = origin[0].min(current[0]);
            let y0 = origin[1].min(current[1]);
            let x1 = origin[0].max(current[0]);
            let y1 = origin[1].max(current[1]);
            let raw = Rect::new(x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0));
            let clipped = if canvas_bounds.is_empty() {
                raw
            } else {
                raw.intersect(canvas_bounds)
            };
            if !clipped.is_empty() {
                dl.with_clip(clipped.expand(2.0), |dl| {
                    dl.panel(
                        clipped,
                        theme.translucent_tint(theme.accent.focus, 0.18),
                        theme.focus_ring(theme.accent.focus),
                        2.0,
                        1.0,
                        0.12,
                    );
                });
            }
        }
    }

    fn active_duplicate_ghost_rects(
        &self,
        dl: &DisplayList,
        theme: &Theme,
    ) -> Option<(Rect, Vec<Rect>)> {
        let note_ghost = |note: Rect, dx: f32, dy: f32| {
            let width = note.w.max(theme.stroke.hairline);
            Rect::new(
                note.x + dx + (note.w - width) * 0.5,
                note.y + dy,
                width,
                note.h,
            )
        };
        match &self.active_drag {
            Some(ActiveDrag::Material(
                _,
                MaterialDrag::Note {
                    source:
                        PatternNoteSource::Hit {
                            voice: origin_voice,
                            ..
                        },
                    cur_step,
                    cur_midi,
                    origin_step,
                    origin_midi,
                    step_w,
                    row_h,
                    duplicate_on_drop: true,
                    body_bounds,
                    ..
                },
            )) if (*cur_step, *cur_midi) != (*origin_step, *origin_midi) => {
                let dx = (*cur_step as isize - *origin_step as isize) as f32 * *step_w;
                let dy = (i16::from(*origin_midi) - i16::from(*cur_midi)) as f32 * *row_h;
                let mut rects = Vec::new();
                for entry in dl.hits().entries() {
                    if let HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) =
                        entry.target
                    {
                        if step == *origin_step
                            && midi == *origin_midi
                            && voice == *origin_voice
                            && !HitShape::Rect(entry.bounds.intersect(*body_bounds)).is_empty()
                        {
                            rects.push(note_ghost(entry.bounds, dx, dy));
                            break;
                        }
                    }
                }
                (!rects.is_empty()).then_some((*body_bounds, rects))
            }
            Some(ActiveDrag::Material(
                _,
                MaterialDrag::MultiNote {
                    selected_notes,
                    applied_delta: (ds, dm),
                    step_w,
                    row_h,
                    duplicate_on_drop: true,
                    body_bounds,
                    ..
                },
            )) if (*ds, *dm) != (0, 0) => {
                let dx = *ds as f32 * *step_w;
                let dy = -(*dm as f32) * *row_h;
                let mut rects = Vec::new();
                for entry in dl.hits().entries() {
                    if let HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. }) = entry.target
                    {
                        if selected_notes.binary_search(&(step, midi)).is_ok()
                            && !HitShape::Rect(entry.bounds.intersect(*body_bounds)).is_empty()
                        {
                            rects.push(note_ghost(entry.bounds, dx, dy));
                        }
                    }
                }
                (!rects.is_empty()).then_some((*body_bounds, rects))
            }
            Some(ActiveDrag::Score(
                _,
                ScoreDrag::Placement {
                    tile,
                    placement_id,
                    resize: false,
                    duplicate_on_drop: true,
                    origin_step,
                    px_per_step,
                    last_sent,
                    ..
                },
            )) if *last_sent != *origin_step => {
                let dx = (*last_sent as i64 - *origin_step as i64) as f32 * *px_per_step;
                let entry = tile_hits(dl.hits(), *tile, DeckKind::Arrange).find(|e| {
                    matches!(
                        e.target,
                        HitTarget::Arrange(ArrangeHit::Placement {
                            placement_id: pid,
                            ..
                        }) if pid == *placement_id
                    )
                })?;
                let clip = score_bounds(dl.hits(), *tile, ArrangeHit::TimelineBody)?;
                Some((
                    clip,
                    vec![Rect::new(
                        entry.bounds.x + dx,
                        entry.bounds.y,
                        entry.bounds.w,
                        entry.bounds.h,
                    )],
                ))
            }
            Some(ActiveDrag::Score(
                _,
                ScoreDrag::MultiPlacement {
                    tile,
                    items,
                    origin_row_y,
                    cur_row_y,
                    px_per_step,
                    last_delta: (dl_lane, ds),
                    duplicate_on_drop: true,
                    ..
                },
            )) if (*dl_lane, *ds) != (0, 0) => {
                let dx = *ds as f32 * *px_per_step;
                let dy = match (*origin_row_y, *cur_row_y) {
                    (Some(y0), Some(y1)) => y1 - y0,
                    _ => 0.0,
                };
                let mut rects = Vec::new();
                for entry in tile_hits(dl.hits(), *tile, DeckKind::Arrange) {
                    if let HitTarget::Arrange(ArrangeHit::Placement { placement_id, .. }) =
                        entry.target
                    {
                        if items.iter().any(|&(pid, _, _)| pid == placement_id) {
                            rects.push(Rect::new(
                                entry.bounds.x + dx,
                                entry.bounds.y + dy,
                                entry.bounds.w,
                                entry.bounds.h,
                            ));
                        }
                    }
                }
                let clip = score_bounds(dl.hits(), *tile, ArrangeHit::TimelineBody)?;
                (!rects.is_empty()).then_some((clip, rects))
            }
            _ => None,
        }
    }

    /// Process a pointer event with an explicit timestamp (used by `handle_event` and deterministic tests).
    pub fn handle_event_at(
        &mut self,
        now: Instant,
        event: PointerEvent,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        match event {
            PointerEvent::Leave => {
                self.reset_wheel_accum();
                let had_hover = self
                    .hovered
                    .take()
                    .is_some_and(|h| should_highlight_hover(h.target));
                self.cursor_pos = None;
                app.observe_pointer(PointerObservation::Leave);
                PointerResult {
                    outcome: Outcome::default(),
                    redraw: had_hover,
                    cursor: self.current_cursor(frame),
                    radial: None,
                    hovered: None,
                }
            }
            PointerEvent::Move { x, y, mods } => {
                if !x.is_finite() || !y.is_finite() {
                    return self.idle_result(frame, false);
                }
                let physically_moved = self
                    .cursor_pos
                    .is_none_or(|prev| (prev[0] - x).hypot(prev[1] - y) > 0.01);
                self.cursor_pos = Some([x, y]);
                if let Some(origin) = self.radial_open_cursor {
                    if (x - origin[0]).hypot(y - origin[1])
                        >= DOUBLE_CLICK_MAX_DIST_PX * frame.chrome.ui_scale
                    {
                        self.radial_open_cursor = None;
                    }
                }
                if !physically_moved
                    && frame.interaction.hover_suppressed
                    && self.right_ray.is_none()
                    && self.middle_gesture.is_none()
                    && self.active_drag.is_none()
                {
                    let cleared = self.hovered.take().is_some();
                    return self.idle_result(frame, cleared);
                }
                let hover_changed = self.update_hover(x, y, hits);
                let hit = build_hovered_context([x, y], self.hovered, frame, hits);
                app.observe_pointer(if physically_moved {
                    PointerObservation::Contact(hit)
                } else {
                    PointerObservation::Refresh(Some(hit))
                });

                if self.right_ray.is_some() {
                    return self.handle_right_ray_move(x, y, app, frame, hits);
                }

                if self.middle_gesture.is_some() {
                    return self.handle_middle_move(x, y, hover_changed, app, frame, hits);
                }

                if self.active_drag.is_some() {
                    return self.handle_drag_move(x, y, mods, app, frame, hits);
                }

                let mut outcome = Outcome::default();
                let mut redraw = hover_changed;
                if let Some(OverlayView::Radial(rad)) = frame.overlay.as_ref() {
                    if self.radial_open_cursor.is_none() {
                        match self.hovered.map(|h| h.target) {
                            Some(HitTarget::Radial(RadialHit::Petal(index))) => {
                                if hover_changed || rad.selected != Some(index) {
                                    click::act_on_ring(
                                        frame,
                                        RingOp::Hover { index },
                                        app,
                                        &mut outcome,
                                        &mut redraw,
                                    );
                                }
                            }
                            Some(HitTarget::Radial(
                                RadialHit::CenterCancel | RadialHit::CenterBack,
                            )) if rad.selected.is_some() => {
                                click::act_on_ring(
                                    frame,
                                    RingOp::ClearHover,
                                    app,
                                    &mut outcome,
                                    &mut redraw,
                                );
                            }
                            _ => {}
                        }
                    }
                }

                PointerResult {
                    outcome,
                    redraw,
                    cursor: self.current_cursor(frame),
                    radial: None,
                    hovered: self.hovered.map(|h| h.target),
                }
            }
            PointerEvent::ButtonDown { x, y, button, mods } => {
                if !x.is_finite() || !y.is_finite() {
                    return self.idle_result(frame, false);
                }
                self.cursor_pos = Some([x, y]);
                let hover_changed = self.update_hover(x, y, hits);
                app.observe_pointer(PointerObservation::Contact(build_hovered_context(
                    [x, y],
                    self.hovered,
                    frame,
                    hits,
                )));
                match button {
                    PointerButtonKind::Left => {
                        self.handle_left_down(now, x, y, mods, hover_changed, app, frame, hits)
                    }
                    PointerButtonKind::Right => self.handle_right_down(x, y, app, frame, hits),
                    PointerButtonKind::Middle => {
                        self.handle_middle_down(x, y, hover_changed, frame, hits)
                    }
                    PointerButtonKind::Back | PointerButtonKind::Forward => {
                        self.idle_result(frame, hover_changed)
                    }
                }
            }
            PointerEvent::ButtonUp { x, y, button, mods } => {
                if !x.is_finite() || !y.is_finite() {
                    let cancelled = self.cancel_active_drag(app);
                    return self.idle_result(frame, cancelled);
                }
                self.cursor_pos = Some([x, y]);
                let hover_changed = self.update_hover(x, y, hits);
                app.observe_pointer(PointerObservation::Contact(build_hovered_context(
                    [x, y],
                    self.hovered,
                    frame,
                    hits,
                )));
                match button {
                    PointerButtonKind::Left => {
                        self.handle_left_up(now, x, y, mods, hover_changed, app, frame, hits)
                    }
                    PointerButtonKind::Right => {
                        if self
                            .right_ray
                            .as_ref()
                            .is_some_and(|r| r.trigger == RayTrigger::RightButton)
                        {
                            self.handle_right_up(x, y, hover_changed, app, frame)
                        } else {
                            self.idle_result(frame, hover_changed)
                        }
                    }
                    PointerButtonKind::Middle => {
                        self.handle_middle_up(x, y, hover_changed, app, frame, hits)
                    }
                    PointerButtonKind::Back | PointerButtonKind::Forward => {
                        self.idle_result(frame, hover_changed)
                    }
                }
            }
            PointerEvent::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                mods,
            } => {
                if !x.is_finite() || !y.is_finite() {
                    return self.idle_result(frame, false);
                }
                let input = scroll::WheelInput {
                    now,
                    pos: [x, y],
                    delta: [delta_x, delta_y],
                    mods,
                };
                self.handle_wheel(input, app, frame, hits)
            }
            PointerEvent::Pinch { x, y, delta, mods } => {
                if !x.is_finite() || !y.is_finite() || !delta.is_finite() {
                    return self.idle_result(frame, false);
                }
                self.handle_pinch([x, y], delta, mods, app, frame, hits)
            }
        }
    }

    fn idle_result(&self, frame: &FrameView, redraw: bool) -> PointerResult {
        PointerResult {
            outcome: Outcome::default(),
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn dispatched_result(
        &self,
        frame: &FrameView,
        result: anyhow::Result<Outcome>,
    ) -> PointerResult {
        PointerResult {
            outcome: result.unwrap_or_default(),
            redraw: true,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn handle_middle_down(
        &mut self,
        x: f32,
        y: f32,
        hover_changed: bool,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let origin = [x, y];
        let target = if frame.overlay.is_some() || frame.interaction.blocking_overlay {
            None
        } else {
            scroll::target_at(origin, frame, hits)
        };
        self.middle_gesture = Some(MiddleGesture::Pending { origin, target });
        self.idle_result(frame, hover_changed)
    }

    fn handle_middle_move(
        &mut self,
        x: f32,
        y: f32,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let mut outcome = Outcome::default();
        let mut redraw = hover_changed;

        if let Some(MiddleGesture::Pending { origin, target }) = self.middle_gesture {
            let dist = (x - origin[0]).hypot(y - origin[1]);
            if dist < MIDDLE_PAN_SLOP_PX * frame.chrome.ui_scale {
                return self.idle_result(frame, redraw);
            }
            let Some(target) = target else {
                self.middle_gesture = None;
                return self.idle_result(frame, redraw);
            };
            self.middle_gesture = Some(MiddleGesture::Panning {
                target,
                last_pos: origin,
                accum: [0.0, 0.0],
            });
        }

        if frame.overlay.is_some() || frame.interaction.blocking_overlay {
            self.middle_gesture = None;
            return self.idle_result(frame, redraw);
        }
        if let Some(MiddleGesture::Panning {
            target,
            ref mut last_pos,
            ref mut accum,
        }) = self.middle_gesture
        {
            let dx_px = x - last_pos[0];
            let dy_px = y - last_pos[1];
            *last_pos = [x, y];
            // Grab-pan moves the canvas directly with the hand (opposite scroll axis).
            accum[0] -= dx_px / (MIDDLE_PAN_PX_PER_STEP * frame.chrome.ui_scale);
            accum[1] -= dy_px / (MIDDLE_PAN_PX_PER_STEP * frame.chrome.ui_scale);
            let sx = accum[0].trunc();
            let sy = accum[1].trunc();
            accum[0] -= sx;
            accum[1] -= sy;
            if sx.abs() >= 1.0 || sy.abs() >= 1.0 {
                record_outcome(
                    app.view(scroll::pan_op(hits, target, sx, sy)),
                    &mut outcome,
                    &mut redraw,
                );
            }
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn handle_middle_up(
        &mut self,
        x: f32,
        y: f32,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let mut outcome = Outcome::default();
        let mut redraw = hover_changed;
        let mut radial = None;
        if let Some(MiddleGesture::Pending { origin, target }) = self.middle_gesture.take() {
            let overlay = frame.overlay.is_some() || frame.interaction.blocking_overlay;
            let released = if overlay {
                None
            } else {
                scroll::target_at([x, y], frame, hits)
            };
            if released == target
                && (x - origin[0]).hypot(y - origin[1]) < MIDDLE_PAN_SLOP_PX * frame.chrome.ui_scale
            {
                let tile = target.and_then(ViewportTarget::tile_id);
                let on_editable_pattern_notes = target
                    .is_some_and(|at| at.deck() == DeckKind::Pattern)
                    && find_pattern_view_for_tile(frame, tile)
                        .is_some_and(pattern_view_can_edit_notes);
                if on_editable_pattern_notes {
                    record_outcome(
                        app.pointer_material(MaterialOp::TogglePhraseBloom { tile }),
                        &mut outcome,
                        &mut redraw,
                    );
                } else {
                    // Outside editable Pattern Notes, stationary Middle-Click focuses & opens the Target Pie!
                    radial = self.open_stationary_target_pie(
                        x,
                        y,
                        app,
                        frame,
                        hits,
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
        }
        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn update_hover(&mut self, x: f32, y: f32, hits: &HitMap) -> bool {
        let prev = self.hovered;
        let next = hits.hit_test(x, y).copied();
        self.hovered = next;
        let prev_hl = prev.filter(|h| should_highlight_hover(h.target));
        let next_hl = next.filter(|h| should_highlight_hover(h.target));
        match (prev_hl, next_hl) {
            (None, None) => false,
            (Some(a), Some(b)) => a.target != b.target || a.bounds != b.bounds,
            _ => true,
        }
    }

    fn current_cursor(&self, frame: &FrameView) -> PointerCursorKind {
        if matches!(self.middle_gesture, Some(MiddleGesture::Panning { .. })) {
            return PointerCursorKind::Grabbing;
        }
        if let Some(drag) = &self.active_drag {
            match drag {
                ActiveDrag::Pending { target, .. } => cursor_for_target(*target, frame),
                ActiveDrag::Control(ControlDrag::Param1D { axis, .. }) => match axis {
                    DragAxis::Horizontal => PointerCursorKind::EwResize,
                    DragAxis::Vertical | DragAxis::Dial => PointerCursorKind::NsResize,
                },
                ActiveDrag::Control(ControlDrag::SteppedControl { .. }) => {
                    PointerCursorKind::NsResize
                }
                ActiveDrag::Control(ControlDrag::Param2D { .. })
                | ActiveDrag::Material(_, MaterialDrag::ValueCanvas { .. })
                | ActiveDrag::MarqueeSelect { .. } => PointerCursorKind::Crosshair,
                ActiveDrag::Score(_, ScoreDrag::RulerScrub { .. })
                | ActiveDrag::Material(_, MaterialDrag::RulerScrub { .. })
                | ActiveDrag::Sample(SampleDrag::CursorScrub { .. }) => PointerCursorKind::EwResize,
                ActiveDrag::Score(_, ScoreDrag::Placement { resize, .. }) => {
                    if *resize {
                        PointerCursorKind::EwResize
                    } else {
                        PointerCursorKind::Grabbing
                    }
                }
                ActiveDrag::Material(_, MaterialDrag::Note { .. })
                | ActiveDrag::Material(_, MaterialDrag::MultiNote { .. })
                | ActiveDrag::Score(_, ScoreDrag::MultiPlacement { .. })
                | ActiveDrag::Score(_, ScoreDrag::OrbitPhase { .. }) => PointerCursorKind::Grabbing,
                ActiveDrag::Material(_, MaterialDrag::PaintNote { .. })
                | ActiveDrag::Material(_, MaterialDrag::NoteGate { .. })
                | ActiveDrag::Sample(SampleDrag::Marker { .. }) => PointerCursorKind::EwResize,
                ActiveDrag::Material(_, MaterialDrag::Velocity { .. })
                | ActiveDrag::Material(_, MaterialDrag::ValuePoint { .. }) => {
                    PointerCursorKind::NsResize
                }
                ActiveDrag::PatchCable(_)
                | ActiveDrag::Workspace(WorkspaceDrag::TileHeaderDock { .. })
                | ActiveDrag::Workspace(WorkspaceDrag::BindControl { .. }) => {
                    PointerCursorKind::Grabbing
                }
                ActiveDrag::Workspace(WorkspaceDrag::SplitGutter {
                    axis: SplitAxis::Horizontal,
                    ..
                }) => PointerCursorKind::EwResize,
                ActiveDrag::Workspace(WorkspaceDrag::SplitGutter {
                    axis: SplitAxis::Vertical,
                    ..
                }) => PointerCursorKind::NsResize,
            }
        } else if let Some(h) = self.hovered {
            cursor_for_target(h.target, frame)
        } else {
            PointerCursorKind::Default
        }
    }
}

/// Build a [`DisplayList`] for `frame` at the given viewport geometry and dispatch one
/// [`SyntheticPointerGesture`] through `controller` against its co-emitted [`HitMap`].
#[allow(clippy::too_many_arguments)]
pub fn dispatch_pointer_gesture_on_frame(
    controller: &mut PointerController,
    gesture: SyntheticPointerGesture,
    app: &mut App,
    snapshot: &AudioSnapshot,
    frame: &FrameView,
    logical_width: f32,
    logical_height: f32,
    scale_factor: f32,
) -> PointerResult {
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(frame, logical_width, logical_height, scale_factor, &theme);
    controller.apply_synthetic_gesture(gesture, app, snapshot, frame, dl.hits())
}

// ── Internal Routing & Resolution Helpers ─────────────────────────────────────

fn record_outcome(
    result: anyhow::Result<Outcome>,
    outcome: &mut Outcome,
    redraw: &mut bool,
) -> bool {
    *redraw = true;
    if let Ok(out) = result {
        let changed = out.changed;
        outcome.merge(out);
        changed
    } else {
        false
    }
}

// ── GPU Hover Halo & Magnetic Drag-to-Patch Overlay Rendering ─────────────────

fn draw_hover_halo(dl: &mut DisplayList, hover: HoverState, theme: &Theme) {
    let accent = match hover.target {
        HitTarget::Rack(RackHit::PatchbayPort { .. } | RackHit::PatchbayCable { .. })
        | HitTarget::Graph(GraphHit::SignalCable(_)) => theme.accent.routing,
        HitTarget::Effect(
            EffectHit::FilterCutoffHandle
            | EffectHit::EqBandHandle(_)
            | EffectHit::DynamicsThresholdHandle
            | EffectHit::DriveHandle,
        )
        | HitTarget::Rack(RackHit::FilterHandle { .. } | RackHit::EnvPoint { .. })
        | HitTarget::Radial(RadialHit::Petal(_) | RadialHit::CenterBack) => theme.accent.edit,
        _ => theme.accent.focus,
    };
    let ring = theme.focus_ring(accent);
    let border = theme.glow_tint(theme.subtle_border(accent), theme.opacity.prominent);
    let wash = theme.translucent_tint(accent, 0.24);

    dl.with_clip(hover.clip, |dl| match hover.shape {
        HitShape::Control { face, framed, .. } => {
            // The drawing layer has already converted the face to viewport coordinates.
            let radius = theme.radii.badge * theme.ui_scale();
            if framed {
                dl.rounded(face, wash, radius);
            } else {
                dl.panel(
                    face,
                    wash,
                    border,
                    radius,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
            }
        }
        HitShape::Rect(rect) => {
            let radius = theme.radii.badge.min(rect.h * 0.45).max(1.5);
            dl.panel(
                rect,
                wash,
                border,
                radius,
                1.0,
                theme.glow.focus_border * 0.35,
            );
        }
        HitShape::Circle { center, radius } => {
            let glow_r = (radius + 5.0).max(8.0);
            dl.quad(
                Rect::new(
                    center[0] - glow_r,
                    center[1] - glow_r,
                    glow_r * 2.0,
                    glow_r * 2.0,
                ),
                QuadStyle::radial_glow(theme.glow_tint(ring, theme.opacity.ghost), glow_r, 0.18),
            );
            draw_circle_outline(
                dl,
                center,
                radius + 1.5,
                1.5,
                theme.glow_tint(ring, theme.opacity.strong),
                24,
            );
        }
        HitShape::AnnulusArc {
            center,
            inner_r,
            outer_r,
            start_rad,
            sweep_rad,
        } => {
            let mid_r = 0.5 * (inner_r + outer_r);
            draw_arc_polyline(
                dl,
                center,
                mid_r,
                start_rad,
                start_rad + sweep_rad,
                2.0,
                ring,
                theme.glow.focus_border * 0.35,
                18,
            );
        }
        HitShape::QuadBezier { p0, p1, p2, .. } => {
            let mut pts = Vec::with_capacity(HOVER_CURVE_STEPS + 1);
            for i in 0..=HOVER_CURVE_STEPS {
                let t = i as f32 / HOVER_CURVE_STEPS as f32;
                pts.push(eval_quad_bezier(p0, p1, p2, t));
            }
            dl.stroke_pts(
                &pts,
                4.2,
                theme.glow_tint(ring, theme.opacity.ghost),
                theme.glow.focus_border * 0.5,
            );
        }
        HitShape::CubicBezier { p0, p1, p2, p3, .. } => {
            let mut pts = Vec::with_capacity(HOVER_CURVE_STEPS + 1);
            for i in 0..=HOVER_CURVE_STEPS {
                let t = i as f32 / HOVER_CURVE_STEPS as f32;
                pts.push(eval_cubic_bezier(p0, p1, p2, p3, t));
            }
            dl.stroke_pts(
                &pts,
                4.2,
                theme.glow_tint(ring, theme.opacity.ghost),
                theme.glow.focus_border * 0.5,
            );
        }
    });
}

fn patch_cord_curve(
    source: [f32; 2],
    first: [f32; 2],
    second: [f32; 2],
    destination: [f32; 2],
) -> [[f32; 2]; PATCH_CORD_CURVE_STEPS + 1] {
    std::array::from_fn(|i| {
        let t = i as f32 / PATCH_CORD_CURVE_STEPS as f32;
        eval_cubic_bezier(source, first, second, destination, t)
    })
}

fn draw_patch_cord_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    source_pos: [f32; 2],
    cursor_pos: [f32; 2],
    snap_point: Option<[f32; 2]>,
    valid_targets: impl Iterator<Item = [f32; 2]>,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    dl.with_clip(viewport, |dl| {
        let end_pos = snap_point.unwrap_or(cursor_pos);
        let col = if snap_point.is_some() {
            theme.accent.playhead
        } else {
            theme.accent.routing
        };

        // Brighten all valid destination input jacks on Patchbay cards while dragging a cable.
        let target_ring_col = theme.focus_ring(theme.accent.playhead);
        for pt in valid_targets {
            draw_circle_outline(dl, pt, 5.5, 1.4, target_ring_col, 18);
        }

        // Magnetic capture halo and crisp snap target ring when locked onto an input jack.
        if let Some(snap_pt) = snap_point {
            let r = theme.scale_px(MAGNETIC_PORT_SNAP_RADIUS_PX);
            dl.quad(
                Rect::new(snap_pt[0] - r, snap_pt[1] - r, r * 2.0, r * 2.0),
                QuadStyle::radial_glow(theme.glow_tint(col, theme.opacity.muted), r, 0.28),
            );
            draw_circle_outline(dl, snap_pt, 9.0, 1.8, theme.focus_ring(col), 24);
        }

        // Smooth right-out -> left-in cubic Bézier patch cable with S-loop drape when patching backward.
        let p0 = source_pos;
        let p3 = end_pos;
        let dx = p3[0] - p0[0];
        let dy = p3[1] - p0[1];
        let dist = dx.hypot(dy);
        let tangent = (dx.abs() * 0.45).max((dist * 0.28).clamp(24.0, 120.0));
        let base_sag = (dist * 0.08).clamp(0.0, 28.0);
        let sag = if dx < 0.0 && dy.abs() < 36.0 {
            base_sag.max(26.0)
        } else {
            base_sag
        };
        let c1 = [p0[0] + tangent, p0[1] + sag];
        let c2 = [p3[0] - tangent, p3[1] + sag];

        let pts = patch_cord_curve(p0, c1, c2, p3);

        dl.stroke_pts(&pts, 5.4, theme.glow_tint(col, theme.opacity.faint), 0.0);
        dl.stroke_pts(
            &pts,
            2.2,
            theme.glow_tint(col, theme.opacity.solid),
            theme.glow.playhead * 0.65,
        );

        let src_r = 4.0;
        dl.rounded(
            Rect::new(p0[0] - src_r, p0[1] - src_r, src_r * 2.0, src_r * 2.0),
            col,
            src_r,
        );
        let dst_r = 4.4;
        dl.rounded(
            Rect::new(p3[0] - dst_r, p3[1] - dst_r, dst_r * 2.0, dst_r * 2.0),
            theme.blend(theme.text.primary, col, 0.55),
            dst_r,
        );
    });
}

fn draw_binding_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    source: BindingSource,
    origin: [f32; 2],
    cursor_pos: [f32; 2],
    drop_target: Option<(Rect, &str)>,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    dl.with_clip(viewport, |dl| {
        let locked = drop_target.is_some();
        let col = theme.accent.modulation;
        let end_pos = drop_target.map_or(cursor_pos, |(r, _)| r.center());

        if let Some((target_rect, _)) = drop_target {
            let halo = target_rect.expand(2.5);
            let rad = (theme.radii.badge + 2.0).min(halo.h * 0.45).max(2.0);
            dl.panel(
                halo,
                theme.translucent_tint(col, 0.28),
                theme.focus_ring(col),
                rad,
                1.8,
                0.35,
            );
        }

        let p0 = origin;
        let p3 = end_pos;
        let dx = p3[0] - p0[0];
        let dy = p3[1] - p0[1];
        let dist = dx.hypot(dy);
        let tangent = (dx.abs() * 0.35).max((dist * 0.25).clamp(24.0, 110.0));
        let sag = (dist * 0.10).clamp(6.0, 34.0);
        let c1 = [
            p0[0] + if dx >= 0.0 { tangent } else { -tangent },
            p0[1] + sag,
        ];
        let c2 = [
            p3[0] - if dx >= 0.0 { tangent } else { -tangent },
            p3[1] + sag,
        ];

        let pts = patch_cord_curve(p0, c1, c2, p3);

        dl.stroke_pts(
            &pts,
            if locked { 6.0 } else { 4.8 },
            theme.glow_tint(
                col,
                if locked {
                    theme.opacity.ghost
                } else {
                    theme.opacity.faint
                },
            ),
            0.0,
        );
        dl.stroke_pts(
            &pts,
            if locked { 2.4 } else { 1.9 },
            theme.glow_tint(
                col,
                if locked {
                    theme.opacity.solid
                } else {
                    theme.opacity.strong
                },
            ),
            if locked { 0.42 } else { 0.24 },
        );

        let src_r = 4.0;
        dl.rounded(
            Rect::new(p0[0] - src_r, p0[1] - src_r, src_r * 2.0, src_r * 2.0),
            col,
            src_r,
        );
        let dst_r = if locked { 5.0 } else { 3.8 };
        dl.rounded(
            Rect::new(p3[0] - dst_r, p3[1] - dst_r, dst_r * 2.0, dst_r * 2.0),
            theme.blend(theme.text.primary, col, 0.45),
            dst_r,
        );

        let caption = match source {
            BindingSource::Macro(index) => format!("M{}", usize::from(index) + 1),
            BindingSource::Values(_) => "Values".into(),
            BindingSource::VoiceMod { .. } => "Voice CV".into(),
            BindingSource::RackMod { .. } => "Rack modulation".into(),
        };
        let label = match drop_target {
            Some((_, name)) => format!("{caption} → {name}"),
            None => format!("{caption} → Drop on a compatible control"),
        };
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let pw = (label.chars().count() as f32 * cw + 14.0).clamp(72.0, 260.0);
        let ph = theme.scale_px(20.0).clamp(18.0, 28.0);
        let px = (cursor_pos[0] + 14.0).clamp(
            viewport.x + 8.0,
            (viewport.right() - pw - 8.0).max(viewport.x + 8.0),
        );
        let py = (cursor_pos[1] - ph - 10.0).clamp(
            viewport.y + 8.0,
            (viewport.bottom() - ph - 8.0).max(viewport.y + 8.0),
        );
        let pill = Rect::new(px, py, pw, ph);
        let (pbg, pbdr, pfg) = theme.pill_colors(col, locked);
        dl.panel(
            pill,
            pbg,
            pbdr,
            theme.radii.pill,
            1.2,
            if locked { 0.26 } else { 0.12 },
        );
        dl.text(
            pill,
            label,
            font,
            true,
            pfg,
            crate::display::TextAlign::Center,
        );
    });
}
