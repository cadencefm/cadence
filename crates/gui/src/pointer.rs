//! Immediate-mode pointer controller (`PointerController`), synthetic gesture runner,
//! and live hover & drag-to-patch GPU overlay renderer over co-emitted [`HitMap`] geometry.
//!
//! All state mutations flow strictly through [`App::apply_pointer_op`],
//! [`App::begin_pointer_drag`], and [`App::end_pointer_drag`] so live `winit` events,
//! control-socket pointer gestures, and tests share one authoritative state machine.

use crate::decks::build_display_list;
use crate::display::{DisplayList, QuadStyle, Rect};
use crate::hit::{
    eval_quad_bezier, ArrangeHit, BankHit, ChromeHit, DevicesHit, EffectHit, EqBandKind, GraphHit,
    HitLayer, HitMap, HitShape, HitTarget, MacroHit, MixerHit, ObjectHit, OverlayHit, PatternHit,
    RackHit, RadialHit, SampleHit,
};
use crate::theme::Theme;
use crate::widgets::primitives::{draw_arc_polyline, draw_circle_outline, eval_cubic_bezier};
use crate::widgets::radial_halo::{
    draw_marking_ray_overlay, radial_sector_for_ray, MARKING_RAY_DEADZONE_PX,
};
use cadence_app::layout::{DeckKind, Spot};
use cadence_app::pointer::PointerOp;
use cadence_app::view::{
    ArrangeDeckView, ControlView, DeckView, EffectDeckView, EffectVisualView, FrameView,
    InstrumentDeckView, InstrumentVisualView, MacrosDeckView, MixerDeckView, MixerSlot,
    ModuleVisualView, OverlayView, PatternContentView, PatternDeckView, RadialPetalKindView,
    SampleDeckView,
};
use cadence_app::{App, Outcome, RadialPetalKind, RadialTarget};
use cadence_core::dsp::CHANNEL_GAIN_UNITY_NORM;
use cadence_core::material::ValueUnit;
use cadence_core::mixer::{ChannelParam, ChannelRef, EffectParam};
use cadence_core::params::ParamAddress;
use cadence_core::rack::{ModuleKindTag, ModuleParam};
use std::time::{Duration, Instant};
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;
use winit::window::CursorIcon;

/// Maximum elapsed time between two left-clicks to register a double-click (`320 ms`).
pub const DOUBLE_CLICK_MAX_DURATION: Duration = Duration::from_millis(320);
/// Maximum logical cursor travel between two left-clicks to register a double-click (`6.0 px`).
pub const DOUBLE_CLICK_MAX_DIST_PX: f32 = 6.0;
/// Minimum logical cursor travel before a left press promotes into an active drag (`3.0 px`).
pub const DRAG_START_SLOP_PX: f32 = 3.0;
/// Fine-precision drag multiplier when `Shift` is held (`0.2×`).
pub const FINE_PRECISION_SCALE: f32 = 0.2;
/// Magnetic input-port snap radius for drag-to-patch cable authoring (`18.0 px`).
pub const MAGNETIC_PORT_SNAP_RADIUS_PX: f32 = 18.0;
/// Logical pixel scroll divisor translating trackpad `PixelDelta` into discrete wheel lines.
pub const WHEEL_PIXEL_PER_LINE: f32 = 36.0;
/// Maximum wheel line step clamp per event (`±6.0` lines).
pub const MAX_WHEEL_STEPS: f32 = 6.0;
/// Full-scale vertical 1D fader/dial drag travel in logical pixels (`180.0 px`).
pub const FADER_VERTICAL_SENSITIVITY_PX: f32 = 180.0;

const WHEEL_ZOOM_BASE_FACTOR: f32 = 1.15;
const PINCH_MIN_FACTOR: f32 = 0.5;
const PINCH_MAX_FACTOR: f32 = 2.0;
const HANDLE_2D_X_SENSITIVITY_PX: f32 = 220.0;
const HANDLE_2D_Y_SENSITIVITY_PX: f32 = 160.0;
const DIAL_HORIZ_WEIGHT: f32 = 0.65;
const SYNTHETIC_DRAG_MIN_STEPS: usize = 4;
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

    /// Fine-precision scale factor (`0.2` when `Shift` is held, `1.0` otherwise).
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

/// Dwell duration on a `▸` sub-ring petal during a Right-Hold Marking-Menu ray before chaining (`160 ms`).
pub const SUB_RING_DWELL_DURATION: Duration = Duration::from_millis(160);
/// Dwell duration on a `Sculpt` parameter petal during a Right-Hold Marking-Menu ray before latching live `Δx` scrub (`150 ms`).
pub const SCULPT_SCRUB_DWELL_DURATION: Duration = Duration::from_millis(150);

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

#[derive(Clone, Copy, Debug)]
enum RightRayGesture {
    /// Aiming a `0ms` Marking-Menu ray from `center`; `< 18px` is stationary click deadzone.
    Aiming {
        center: [f32; 2],
        current: [f32; 2],
        aimed_petal: Option<usize>,
        entered_at: Instant,
    },
    /// Latched into live horizontal `Δx` parameter scrubbing after `150ms` dwell on a `Sculpt` petal.
    ScrubLatched {
        origin: [f32; 2],
        current: [f32; 2],
        petal_index: usize,
        last_x: f32,
        norm: f32,
    },
}

#[derive(Clone, Copy, Debug)]
struct HoverState {
    target: HitTarget,
    bounds: Rect,
    shape: HitShape,
    clip: Rect,
    layer: HitLayer,
}

#[derive(Clone, Copy, Debug)]
enum DragAxis {
    Horizontal,
    Vertical,
    Dial,
}

#[derive(Clone, Debug)]
enum ActiveDrag {
    /// Left button is pressed and waiting to cross [`DRAG_START_SLOP_PX`] before promoting.
    Pending {
        target: HitTarget,
        bounds: Rect,
        shape: HitShape,
        origin: [f32; 2],
        draggable: bool,
    },
    /// Continuous 1D parameter drag (`SetChannelFader`, `SetChannelPan`, `SetMacroValue`, `SetParamNormalized`).
    Param1D {
        kind: Param1DKind,
        axis: DragAxis,
        span_px: f32,
        last_pos: [f32; 2],
        norm: f32,
    },
    /// Continuous 2D parameter pair drag (`SetParamPairNormalized`).
    Param2D {
        addr_x: ParamAddress,
        addr_y: ParamAddress,
        span_x_px: f32,
        span_y_px: f32,
        last_pos: [f32; 2],
        norm_x: f32,
        norm_y: f32,
    },
    /// Arrange timeline playhead ruler scrub.
    ArrangeRulerScrub {
        bounds: Rect,
        last_step: Option<u32>,
    },
    /// Arrange placement horizontal move or right-edge resize.
    ArrangePlacement {
        lane_id: u64,
        placement_id: u64,
        resize: bool,
        px_per_step: f32,
        last_pos: [f32; 2],
        accum_steps: f64,
        last_sent: u32,
    },
    /// Pattern step ruler scrub.
    PatternRulerScrub {
        bounds: Rect,
        last_step: Option<usize>,
    },
    /// Pattern note gate drag (`NoteResizeRight`).
    PatternNoteGate {
        step: usize,
        voice: usize,
        px_per_step: f32,
        last_pos: [f32; 2],
        gate: f32,
    },
    /// Pattern velocity stem vertical drag (`VelocityStem`).
    PatternVelocity {
        step: usize,
        voice: usize,
        span_px: f32,
        last_pos: [f32; 2],
        velocity: f32,
    },
    /// Pattern single breakpoint vertical drag (`ValuePoint`).
    PatternValuePoint {
        index: usize,
        unit: ValueUnit,
        range: (f32, f32),
        span_px: f32,
        last_pos: [f32; 2],
        value: f32,
    },
    /// Pattern freehand value curve paint (`ValueCanvas`).
    PatternValueCanvas { bounds: Rect },
    /// Sample waveform / minimap cursor scrub.
    SampleCursorScrub {
        bounds: Rect,
        full_range: bool,
        last_frame: Option<usize>,
    },
    /// Sample crop / loop / slice marker horizontal drag.
    SampleMarker {
        kind: SampleMarkerKind,
        frames_per_px: f64,
        total_frames: usize,
        last_pos: [f32; 2],
        accum_frame: f64,
        last_sent: usize,
    },
    /// Modular Rack magnetic drag-to-patch cable authoring from an output port.
    PatchCable {
        from_module: u16,
        source_pos: [f32; 2],
        current_pos: [f32; 2],
        snap_target: Option<(u16, [f32; 2])>,
    },
}

#[derive(Clone, Copy, Debug)]
enum Param1DKind {
    Fader(ChannelRef),
    Pan(ChannelRef),
    Macro(u8),
    Param(ParamAddress),
    RadialPetal(usize),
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
        matches!(
            self,
            Self::Param1D { .. }
                | Self::Param2D { .. }
                | Self::ArrangePlacement { .. }
                | Self::PatternNoteGate { .. }
                | Self::PatternVelocity { .. }
                | Self::PatternValuePoint { .. }
                | Self::PatternValueCanvas { .. }
                | Self::SampleMarker { .. }
        )
    }
}

/// Immediate-mode mouse & trackpad state machine shared by the live `winit` frontend
/// and headless/control-socket pointer gestures.
#[derive(Debug, Default)]
pub struct PointerController {
    cursor_pos: Option<[f32; 2]>,
    hovered: Option<HoverState>,
    active_drag: Option<ActiveDrag>,
    right_ray: Option<RightRayGesture>,
    last_click: Option<(Instant, [f32; 2], HitTarget)>,
    last_radial_request: Option<RadialRequest>,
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
            || self.right_ray.is_some()
    }

    /// True while dragging a live Rack patch cable from an output jack.
    #[inline]
    pub fn is_patching(&self) -> bool {
        matches!(self.active_drag, Some(ActiveDrag::PatchCable { .. }))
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

    /// Next wake deadline if a Right-Hold Marking-Menu ray is dwelling on a `SubRing` (`160ms`)
    /// or `Sculpt` (`150ms`) petal; `None` when idle (`0%` background CPU).
    pub fn next_right_ray_deadline(&self, app: &App) -> Option<Instant> {
        let RightRayGesture::Aiming {
            aimed_petal: Some(idx),
            entered_at,
            ..
        } = self.right_ray?
        else {
            return None;
        };
        let ring = app.radial()?.active_ring()?;
        match &ring.petals.get(idx)?.kind {
            RadialPetalKind::SubRing { .. } => Some(entered_at + SUB_RING_DWELL_DURATION),
            RadialPetalKind::Sculpt {
                disabled: false, ..
            } => Some(entered_at + SCULPT_SCRUB_DWELL_DURATION),
            _ => None,
        }
    }

    /// Advance Right-Hold Marking-Menu dwell timers when the cursor rests stationary on a `▸`
    /// sub-ring or `Sculpt` parameter petal.
    pub fn poll_right_ray_dwell(&mut self, now: Instant, app: &mut App) -> Option<Outcome> {
        let RightRayGesture::Aiming {
            center,
            current,
            aimed_petal: Some(idx),
            entered_at,
        } = self.right_ray?
        else {
            return None;
        };
        let mut outcome = Outcome::default();
        let mut redraw = false;
        if self.try_promote_right_ray_dwell(
            now,
            center,
            current,
            idx,
            entered_at,
            app,
            &mut outcome,
            &mut redraw,
        ) {
            Some(outcome)
        } else {
            None
        }
    }

    /// Cancel any in-progress press, drag, or right-hold ray (e.g. on window focus loss or `Esc`)
    /// and close any active Undo drag coalescing boundary cleanly.
    pub fn cancel_active_drag(&mut self, app: &mut App) -> bool {
        let mut cancelled = false;
        if let Some(ray) = self.right_ray.take() {
            if matches!(ray, RightRayGesture::ScrubLatched { .. }) {
                app.end_pointer_drag();
            }
            cancelled = true;
        }
        if let Some(drag) = self.active_drag.take() {
            if drag.uses_undo_drag_session() {
                app.end_pointer_drag();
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
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let now = Instant::now();
        let mut combined = PointerResult::default();
        let mut run = |ctrl: &mut Self, ev: PointerEvent| {
            let res = ctrl.handle_event_at(now, ev, app, frame, hits);
            combined.outcome.merge(res.outcome);
            combined.redraw |= res.redraw;
            combined.cursor = res.cursor;
            if res.radial.is_some() {
                combined.radial = res.radial;
            }
            combined.hovered = res.hovered;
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
            SyntheticPointerGesture::DoubleClick { x, y, mods } => {
                run(self, PointerEvent::Move { x, y, mods });
                for _ in 0..2 {
                    run(
                        self,
                        PointerEvent::ButtonDown {
                            x,
                            y,
                            button: PointerButtonKind::Left,
                            mods,
                        },
                    );
                    run(
                        self,
                        PointerEvent::ButtonUp {
                            x,
                            y,
                            button: PointerButtonKind::Left,
                            mods,
                        },
                    );
                }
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
                run(self, PointerEvent::Move { x, y, mods });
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
                run(self, PointerEvent::Move { x, y, mods });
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

    pub fn draw_pointer_overlays(&self, dl: &mut DisplayList, theme: &Theme) {
        let patch_state = match &self.active_drag {
            Some(ActiveDrag::PatchCable {
                source_pos,
                current_pos,
                snap_target,
                ..
            }) => Some((*source_pos, *current_pos, *snap_target)),
            _ => None,
        };
        let ray_state = match self.right_ray {
            Some(RightRayGesture::Aiming {
                center, current, ..
            }) if (current[0] - center[0]).hypot(current[1] - center[1]) >= 6.0 => {
                Some((center, current, false))
            }
            Some(RightRayGesture::ScrubLatched {
                origin, current, ..
            }) => Some((origin, current, true)),
            _ => None,
        };
        let hover_state = if patch_state.is_some() || ray_state.is_some() {
            None
        } else if let (false, Some([x, y])) = (dl.hits().entries().is_empty(), self.cursor_pos) {
            dl.hits()
                .hit_test(x, y)
                .map(|entry| HoverState {
                    target: entry.target,
                    bounds: entry.bounds,
                    shape: entry.shape,
                    clip: entry.clip,
                    layer: entry.layer,
                })
                .filter(|h| should_highlight_hover(h.target))
        } else {
            self.hovered.filter(|h| should_highlight_hover(h.target))
        };

        if patch_state.is_none() && ray_state.is_none() && hover_state.is_none() {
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

        if let Some((source_pos, current_pos, snap_target)) = patch_state {
            draw_patch_cord_overlay(
                dl,
                dl.viewport,
                source_pos,
                current_pos,
                snap_target.map(|(_, pt)| pt),
                theme,
            );
        }

        if let Some((origin, tip, locked)) = ray_state {
            draw_marking_ray_overlay(dl, origin, tip, locked, theme);
        }
    }

    fn handle_event_at(
        &mut self,
        now: Instant,
        event: PointerEvent,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        match event {
            PointerEvent::Leave => {
                let had_hover = self
                    .hovered
                    .take()
                    .is_some_and(|h| should_highlight_hover(h.target));
                self.cursor_pos = None;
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
                self.cursor_pos = Some([x, y]);
                let hover_changed = self.update_hover(x, y, hits);

                if self.right_ray.is_some() {
                    return self.handle_right_ray_move(now, x, y, mods, app, frame, hits);
                }

                if self.active_drag.is_some() {
                    return self.handle_drag_move(x, y, mods, app, frame, hits);
                }

                let mut outcome = Outcome::default();
                let mut redraw = hover_changed;
                if let Some(HoverState {
                    target: HitTarget::Radial(RadialHit::Petal(index)),
                    ..
                }) = self.hovered
                {
                    let cursor_differs = match frame.overlay.as_ref() {
                        Some(OverlayView::Radial(rad)) => rad.selected != index,
                        _ => false,
                    };
                    if hover_changed || cursor_differs {
                        apply_op(
                            app,
                            PointerOp::HoverRadialPetal { index },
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
            PointerEvent::ButtonDown { x, y, button, mods } => {
                if !x.is_finite() || !y.is_finite() {
                    return self.idle_result(frame, false);
                }
                self.cursor_pos = Some([x, y]);
                let hover_changed = self.update_hover(x, y, hits);
                match button {
                    PointerButtonKind::Left => {
                        self.handle_left_down(x, y, mods, hover_changed, app, frame, hits)
                    }
                    PointerButtonKind::Right => self.handle_right_down(now, x, y, app, frame, hits),
                    PointerButtonKind::Middle
                    | PointerButtonKind::Back
                    | PointerButtonKind::Forward => self.idle_result(frame, hover_changed),
                }
            }
            PointerEvent::ButtonUp { x, y, button, mods } => {
                if !x.is_finite() || !y.is_finite() {
                    let cancelled = self.cancel_active_drag(app);
                    return self.idle_result(frame, cancelled);
                }
                self.cursor_pos = Some([x, y]);
                let hover_changed = self.update_hover(x, y, hits);
                match button {
                    PointerButtonKind::Left => {
                        self.handle_left_up(now, x, y, mods, hover_changed, app, frame, hits)
                    }
                    PointerButtonKind::Right => {
                        self.handle_right_up(x, y, hover_changed, app, frame)
                    }
                    PointerButtonKind::Middle
                    | PointerButtonKind::Back
                    | PointerButtonKind::Forward => self.idle_result(frame, hover_changed),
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
                self.cursor_pos = Some([x, y]);
                let _ = self.update_hover(x, y, hits);
                self.handle_wheel(x, y, delta_x, delta_y, mods, app, frame, hits)
            }
            PointerEvent::Pinch { x, y, delta, mods } => {
                if !x.is_finite() || !y.is_finite() || !delta.is_finite() {
                    return self.idle_result(frame, false);
                }
                self.cursor_pos = Some([x, y]);
                let _ = self.update_hover(x, y, hits);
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

    fn update_hover(&mut self, x: f32, y: f32, hits: &HitMap) -> bool {
        let prev = self.hovered;
        let next = hits.hit_test(x, y).map(|entry| HoverState {
            target: entry.target,
            bounds: entry.bounds,
            shape: entry.shape,
            clip: entry.clip,
            layer: entry.layer,
        });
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
        if let Some(drag) = &self.active_drag {
            match drag {
                ActiveDrag::Pending { target, .. } => cursor_for_target(*target, frame),
                ActiveDrag::Param1D { axis, .. } => match axis {
                    DragAxis::Horizontal => PointerCursorKind::EwResize,
                    DragAxis::Vertical | DragAxis::Dial => PointerCursorKind::NsResize,
                },
                ActiveDrag::Param2D { .. } | ActiveDrag::PatternValueCanvas { .. } => {
                    PointerCursorKind::Crosshair
                }
                ActiveDrag::ArrangeRulerScrub { .. }
                | ActiveDrag::PatternRulerScrub { .. }
                | ActiveDrag::SampleCursorScrub { .. } => PointerCursorKind::EwResize,
                ActiveDrag::ArrangePlacement { resize, .. } => {
                    if *resize {
                        PointerCursorKind::EwResize
                    } else {
                        PointerCursorKind::Grabbing
                    }
                }
                ActiveDrag::PatternNoteGate { .. } | ActiveDrag::SampleMarker { .. } => {
                    PointerCursorKind::EwResize
                }
                ActiveDrag::PatternVelocity { .. } | ActiveDrag::PatternValuePoint { .. } => {
                    PointerCursorKind::NsResize
                }
                ActiveDrag::PatchCable { .. } => PointerCursorKind::Grabbing,
            }
        } else if let Some(h) = self.hovered {
            cursor_for_target(h.target, frame)
        } else {
            PointerCursorKind::Default
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_left_down(
        &mut self,
        x: f32,
        y: f32,
        _mods: PointerMods,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        // Cancel any lingering drag session before starting a fresh press.
        self.cancel_active_drag(app);

        let Some(entry) = hits.hit_test(x, y).copied() else {
            return self.idle_result(frame, hover_changed);
        };

        let mut outcome = Outcome::default();
        let mut redraw = hover_changed;

        // Focus the clicked deck before dispatching any deck-local controls.
        if !matches!(
            entry.target,
            HitTarget::Overlay(_) | HitTarget::Radial(_) | HitTarget::Chrome(_)
        ) {
            if let Some(spot) = resolve_spot_at(x, y, entry.target, frame, hits) {
                if spot != frame.focused {
                    apply_op(app, PointerOp::FocusSpot(spot), &mut outcome, &mut redraw);
                }
            }
        }

        let draggable = is_target_draggable(entry.target, frame);
        self.active_drag = Some(ActiveDrag::Pending {
            target: entry.target,
            bounds: entry.bounds,
            shape: entry.shape,
            origin: [x, y],
            draggable,
        });

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn handle_drag_move(
        &mut self,
        x: f32,
        y: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let mut outcome = Outcome::default();
        let mut redraw = false;

        // Promote a pending draggable press once travel exceeds `DRAG_START_SLOP_PX`.
        if let Some(ActiveDrag::Pending {
            target,
            bounds,
            shape,
            origin,
            draggable,
        }) = self.active_drag
        {
            if !draggable {
                return self.idle_result(frame, false);
            }
            let dist = (x - origin[0]).hypot(y - origin[1]);
            if dist < DRAG_START_SLOP_PX {
                return self.idle_result(frame, false);
            }
            if let Some(promoted) =
                promote_drag(target, bounds, shape, origin, [x, y], app, frame, hits)
            {
                if promoted.uses_undo_drag_session() {
                    app.begin_pointer_drag();
                }
                self.active_drag = Some(promoted);
                redraw = true;
            } else {
                // Target could not resolve a valid drag (e.g. non-parameter control row).
                return self.idle_result(frame, false);
            }
        }

        if let Some(drag) = self.active_drag.as_mut() {
            step_active_drag(
                drag,
                [x, y],
                mods,
                app,
                frame,
                hits,
                &mut outcome,
                &mut redraw,
            );
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_left_up(
        &mut self,
        now: Instant,
        x: f32,
        y: f32,
        _mods: PointerMods,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let Some(drag) = self.active_drag.take() else {
            return self.idle_result(frame, hover_changed);
        };

        let mut outcome = Outcome::default();
        let mut redraw = hover_changed;
        let mut radial_req = None;

        match drag {
            ActiveDrag::Pending {
                target,
                bounds,
                origin,
                ..
            } => {
                // Fire click only when release stays over the pressed target (or within drag slop).
                let dist = (x - origin[0]).hypot(y - origin[1]);
                let release_hit = hits.hit_test(x, y).map(|e| e.target);
                if release_hit == Some(target) || dist <= DRAG_START_SLOP_PX {
                    if matches!(target, HitTarget::Radial(RadialHit::Backdrop)) {
                        // Sibling re-anchoring: single left-click on an uncovered sibling entity
                        // re-anchors the open Capsule Radial directly to that sibling!
                        let underlying = hits
                            .hit_test_all(x, y)
                            .into_iter()
                            .find(|e| {
                                !matches!(e.target, HitTarget::Overlay(_) | HitTarget::Radial(_))
                            })
                            .copied();
                        if let Some(under) =
                            underlying.filter(|u| is_reanchorable_sibling_hit(u.target))
                        {
                            self.focus_and_select_entity(
                                x,
                                y,
                                under.target,
                                under.bounds,
                                frame,
                                hits,
                                app,
                                &mut outcome,
                                &mut redraw,
                            );
                            if let Some(rad_target) =
                                radial_target_for_hit(under.target, app, frame)
                            {
                                apply_op(
                                    app,
                                    PointerOp::OpenRadial {
                                        target: rad_target,
                                        anchor_x: x,
                                        anchor_y: y,
                                    },
                                    &mut outcome,
                                    &mut redraw,
                                );
                                let req = RadialRequest {
                                    target: under.target,
                                    anchor_x: x,
                                    anchor_y: y,
                                };
                                self.last_radial_request = Some(req);
                                radial_req = Some(req);
                            } else {
                                apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
                                self.last_radial_request = None;
                            }
                        } else {
                            apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
                            self.last_radial_request = None;
                        }
                        redraw = true;
                    } else {
                        let is_double_click = self.consume_or_record_click(now, [x, y], target);
                        dispatch_left_click(
                            target,
                            bounds,
                            [x, y],
                            is_double_click,
                            app,
                            frame,
                            &mut outcome,
                            &mut redraw,
                        );
                    }
                }
            }
            ActiveDrag::PatchCable {
                from_module,
                snap_target,
                ..
            } => {
                redraw = true;
                if let Some((to_module, _)) = snap_target {
                    apply_op(
                        app,
                        PointerOp::ConnectRackCable {
                            from_module,
                            to_module,
                        },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            other => {
                if other.uses_undo_drag_session() {
                    app.end_pointer_drag();
                }
                redraw = true;
            }
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: radial_req,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn focus_and_select_entity(
        &mut self,
        x: f32,
        y: f32,
        effective_target: HitTarget,
        effective_bounds: Rect,
        frame: &FrameView,
        hits: &HitMap,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        match effective_target {
            HitTarget::Chrome(ChromeHit::DeckBody { spot, .. } | ChromeHit::DeckFrame(spot)) => {
                if spot != frame.focused {
                    apply_op(app, PointerOp::FocusSpot(spot), outcome, redraw);
                }
            }
            HitTarget::Overlay(_) | HitTarget::Radial(_) | HitTarget::Chrome(_) => {}
            _ => {
                if let Some(spot) = resolve_spot_at(x, y, effective_target, frame, hits) {
                    if spot != frame.focused {
                        apply_op(app, PointerOp::FocusSpot(spot), outcome, redraw);
                    }
                }
            }
        }
        select_for_radial(
            effective_target,
            effective_bounds,
            [x, y],
            frame,
            app,
            outcome,
            redraw,
        );
    }

    fn handle_right_down(
        &mut self,
        now: Instant,
        x: f32,
        y: f32,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        self.cancel_active_drag(app);
        let Some(entry) = hits.hit_test(x, y).copied() else {
            return self.idle_result(frame, false);
        };

        let mut outcome = Outcome::default();
        let mut redraw = true;

        let (effective_target, effective_bounds) = match entry.target {
            HitTarget::Overlay(OverlayHit::Backdrop) => {
                apply_op(app, PointerOp::DismissOverlay, &mut outcome, &mut redraw);
                self.last_radial_request = None;
                return PointerResult {
                    outcome,
                    redraw,
                    cursor: self.current_cursor(frame),
                    radial: None,
                    hovered: self.hovered.map(|h| h.target),
                };
            }
            HitTarget::Radial(RadialHit::Backdrop) => {
                // Re-anchor cleanly if right-clicking a deck target underneath the backdrop;
                // otherwise close the open radial.
                let underlying = hits
                    .hit_test_all(x, y)
                    .into_iter()
                    .find(|e| !matches!(e.target, HitTarget::Overlay(_) | HitTarget::Radial(_)))
                    .copied();
                if let Some(under) = underlying {
                    (under.target, under.bounds)
                } else {
                    apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
                    self.last_radial_request = None;
                    return PointerResult {
                        outcome,
                        redraw,
                        cursor: self.current_cursor(frame),
                        radial: None,
                        hovered: self.hovered.map(|h| h.target),
                    };
                }
            }
            HitTarget::Radial(_) => {
                apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
                self.last_radial_request = None;
                return PointerResult {
                    outcome,
                    redraw,
                    cursor: self.current_cursor(frame),
                    radial: None,
                    hovered: self.hovered.map(|h| h.target),
                };
            }
            other => (other, entry.bounds),
        };

        self.focus_and_select_entity(
            x,
            y,
            effective_target,
            effective_bounds,
            frame,
            hits,
            app,
            &mut outcome,
            &mut redraw,
        );

        let Some(rad_target) = radial_target_for_hit(effective_target, app, frame) else {
            if matches!(frame.overlay, Some(OverlayView::Radial(_))) || app.radial().is_some() {
                apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
            }
            self.last_radial_request = None;
            return PointerResult {
                outcome,
                redraw,
                cursor: self.current_cursor(frame),
                radial: None,
                hovered: self.hovered.map(|h| h.target),
            };
        };

        apply_op(
            app,
            PointerOp::OpenRadial {
                target: rad_target,
                anchor_x: x,
                anchor_y: y,
            },
            &mut outcome,
            &mut redraw,
        );

        // Arm `0ms` Marking-Menu ray from `[x, y]` immediately on Right-Down!
        self.right_ray = Some(RightRayGesture::Aiming {
            center: [x, y],
            current: [x, y],
            aimed_petal: None,
            entered_at: now,
        });

        let req = RadialRequest {
            target: effective_target,
            anchor_x: x,
            anchor_y: y,
        };
        self.last_radial_request = Some(req);

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: Some(req),
            hovered: self.hovered.map(|h| h.target),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_right_ray_move(
        &mut self,
        now: Instant,
        x: f32,
        y: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let mut outcome = Outcome::default();
        let mut redraw = true;

        match self.right_ray {
            Some(RightRayGesture::ScrubLatched {
                origin,
                petal_index,
                last_x,
                mut norm,
                ..
            }) => {
                let dx = x - last_x;
                let scale = mods.precision_scale();
                if dx.abs() >= 1e-4 {
                    let next = (norm + (dx * scale) / 180.0).clamp(0.0, 1.0);
                    if (next - norm).abs() >= 1e-5 {
                        norm = next;
                        apply_op(
                            app,
                            PointerOp::ScrubRadialPetal {
                                index: petal_index,
                                norm,
                            },
                            &mut outcome,
                            &mut redraw,
                        );
                    }
                }
                self.right_ray = Some(RightRayGesture::ScrubLatched {
                    origin,
                    current: [x, y],
                    petal_index,
                    last_x: x,
                    norm,
                });
            }
            Some(RightRayGesture::Aiming {
                center,
                aimed_petal,
                mut entered_at,
                ..
            }) => {
                let petal_count = app
                    .radial()
                    .and_then(|r| r.active_ring())
                    .map_or(0, |ring| ring.petals.len());
                let dist = (x - center[0]).hypot(y - center[1]);
                let hit_petal = if dist >= MARKING_RAY_DEADZONE_PX {
                    match hits.hit_test(x, y).map(|e| e.target) {
                        Some(HitTarget::Radial(RadialHit::Petal(idx))) if idx < petal_count => {
                            Some(idx)
                        }
                        _ => radial_sector_for_ray(center, [x, y], petal_count),
                    }
                } else {
                    None
                };

                if hit_petal != aimed_petal {
                    entered_at = now;
                    if let Some(idx) = hit_petal {
                        apply_op(
                            app,
                            PointerOp::HoverRadialPetal { index: idx },
                            &mut outcome,
                            &mut redraw,
                        );
                    }
                }

                self.right_ray = Some(RightRayGesture::Aiming {
                    center,
                    current: [x, y],
                    aimed_petal: hit_petal,
                    entered_at,
                });

                if let Some(idx) = hit_petal {
                    let _ = self.try_promote_right_ray_dwell(
                        now,
                        center,
                        [x, y],
                        idx,
                        entered_at,
                        app,
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            None => {}
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn try_promote_right_ray_dwell(
        &mut self,
        now: Instant,
        center: [f32; 2],
        current: [f32; 2],
        idx: usize,
        entered_at: Instant,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) -> bool {
        let elapsed = now.saturating_duration_since(entered_at);
        let kind = app
            .radial()
            .and_then(|r| r.active_ring())
            .and_then(|ring| ring.petals.get(idx))
            .map(|p| match p.kind {
                RadialPetalKind::SubRing { .. } => (true, None),
                RadialPetalKind::Sculpt {
                    address, disabled, ..
                } if !disabled => (false, Some(address)),
                _ => (false, None),
            });
        match kind {
            Some((true, _)) if elapsed >= SUB_RING_DWELL_DURATION => {
                // `~160ms` dwell on a `▸` sub-ring chains into the child ring and re-centers the ray!
                apply_op(
                    app,
                    PointerOp::ActivateRadialPetal { index: idx },
                    outcome,
                    redraw,
                );
                self.right_ray = Some(RightRayGesture::Aiming {
                    center: current,
                    current,
                    aimed_petal: None,
                    entered_at: now,
                });
                *redraw = true;
                true
            }
            Some((false, Some(address))) if elapsed >= SCULPT_SCRUB_DWELL_DURATION => {
                // `~150ms` dwell on a `Sculpt` petal latches live horizontal `Δx` scrubbing in 1 stroke!
                let cur_norm = app.read_param_normalized(address).unwrap_or(0.5);
                app.begin_pointer_drag();
                self.right_ray = Some(RightRayGesture::ScrubLatched {
                    origin: center,
                    current,
                    petal_index: idx,
                    last_x: current[0],
                    norm: cur_norm,
                });
                *redraw = true;
                true
            }
            _ => false,
        }
    }

    fn handle_right_up(
        &mut self,
        x: f32,
        y: f32,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
    ) -> PointerResult {
        let Some(ray) = self.right_ray.take() else {
            return self.idle_result(frame, hover_changed);
        };

        let mut outcome = Outcome::default();
        let mut redraw = true;

        match ray {
            RightRayGesture::ScrubLatched { .. } => {
                app.end_pointer_drag();
            }
            RightRayGesture::Aiming {
                center,
                aimed_petal,
                ..
            } => {
                let dist = (x - center[0]).hypot(y - center[1]);
                if dist >= MARKING_RAY_DEADZONE_PX {
                    let petal_count = app
                        .radial()
                        .and_then(|r| r.active_ring())
                        .map_or(0, |ring| ring.petals.len());
                    if let Some(idx) =
                        aimed_petal.or_else(|| radial_sector_for_ray(center, [x, y], petal_count))
                    {
                        let is_sculpt = app
                            .radial()
                            .and_then(|r| r.active_ring())
                            .and_then(|ring| ring.petals.get(idx))
                            .is_some_and(|p| matches!(p.kind, RadialPetalKind::Sculpt { .. }));
                        if is_sculpt {
                            // Release on a Sculpt parameter petal parks focus for immediate scrub/keys.
                            apply_op(
                                app,
                                PointerOp::HoverRadialPetal { index: idx },
                                &mut outcome,
                                &mut redraw,
                            );
                        } else {
                            // Release on an Action fires & closes; release on a SubRing opens it.
                            apply_op(
                                app,
                                PointerOp::ActivateRadialPetal { index: idx },
                                &mut outcome,
                                &mut redraw,
                            );
                        }
                    }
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

    #[allow(clippy::too_many_arguments)]
    fn handle_wheel(
        &mut self,
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let dx = sanitize_wheel_delta(delta_x);
        let dy = sanitize_wheel_delta(delta_y);
        if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
            return self.idle_result(frame, false);
        }

        let overlay_open = frame.overlay.is_some();
        let deck = resolve_deck_at(x, y, frame, hits);
        let mut outcome = Outcome::default();
        let mut redraw = false;

        let op = if mods.ctrl || mods.meta {
            if overlay_open {
                return self.idle_result(frame, false);
            }
            let steps = if dy.abs() >= dx.abs() { dy } else { dx };
            let factor = WHEEL_ZOOM_BASE_FACTOR.powf(steps);
            PointerOp::ZoomDeckHorizontal { deck, factor }
        } else if mods.alt {
            if overlay_open {
                return self.idle_result(frame, false);
            }
            let steps = if dy.abs() >= dx.abs() { dy } else { dx };
            let factor = WHEEL_ZOOM_BASE_FACTOR.powf(steps);
            PointerOp::ZoomDeckVertical { deck, factor }
        } else if mods.shift {
            // `Shift+Wheel` remaps primary 1D wheel scroll into horizontal scroll across both
            // raw `dy` mice (Linux/Windows) and OS-swapped `dx` devices (macOS).
            let raw = if dx.abs() >= dy.abs() { dx } else { dy };
            let horiz = -raw;
            PointerOp::ScrollDeck {
                deck,
                delta_x: horiz,
                delta_y: 0.0,
            }
        } else {
            PointerOp::ScrollDeck {
                deck,
                delta_x: -dx,
                delta_y: -dy,
            }
        };

        apply_op(app, op, &mut outcome, &mut redraw);
        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn handle_pinch(
        &mut self,
        pos: [f32; 2],
        delta: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        if frame.overlay.is_some() {
            return self.idle_result(frame, false);
        }
        let factor = (1.0 + delta).clamp(PINCH_MIN_FACTOR, PINCH_MAX_FACTOR);
        if (factor - 1.0).abs() < 1e-4 {
            return self.idle_result(frame, false);
        }
        let deck = resolve_deck_at(pos[0], pos[1], frame, hits);
        let mut outcome = Outcome::default();
        let mut redraw = false;
        let op = if mods.alt {
            PointerOp::ZoomDeckVertical { deck, factor }
        } else {
            PointerOp::ZoomDeckHorizontal { deck, factor }
        };
        apply_op(app, op, &mut outcome, &mut redraw);
        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn consume_or_record_click(&mut self, now: Instant, pos: [f32; 2], target: HitTarget) -> bool {
        if let Some((prev_time, prev_pos, prev_target)) = self.last_click {
            let elapsed = now.saturating_duration_since(prev_time);
            let dist = (pos[0] - prev_pos[0]).hypot(pos[1] - prev_pos[1]);
            if prev_target == target
                && elapsed <= DOUBLE_CLICK_MAX_DURATION
                && dist <= DOUBLE_CLICK_MAX_DIST_PX
            {
                // Consume the double-click so a rapid third click starts a fresh sequence.
                self.last_click = None;
                return true;
            }
        }
        self.last_click = Some((now, pos, target));
        false
    }
}

/// Build a [`DisplayList`] for `frame` at the given viewport geometry and dispatch one
/// [`SyntheticPointerGesture`] through `controller` against its co-emitted [`HitMap`].
pub fn dispatch_pointer_gesture_on_frame(
    controller: &mut PointerController,
    gesture: SyntheticPointerGesture,
    app: &mut App,
    frame: &FrameView,
    logical_width: f32,
    logical_height: f32,
    scale_factor: f32,
) -> PointerResult {
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(frame, logical_width, logical_height, scale_factor, &theme);
    controller.apply_synthetic_gesture(gesture, app, frame, dl.hits())
}

// ── Internal Routing & Resolution Helpers ─────────────────────────────────────

#[inline]
fn sanitize_wheel_delta(delta: f32) -> f32 {
    if delta.is_finite() {
        delta.clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS)
    } else {
        0.0
    }
}

fn apply_op(app: &mut App, op: PointerOp, outcome: &mut Outcome, redraw: &mut bool) {
    match app.apply_pointer_op(op) {
        Ok(out) => {
            outcome.merge(out);
            *redraw = true;
        }
        Err(err) => {
            app.set_status(format!("{err:#}"));
            *redraw = true;
        }
    }
}

fn should_highlight_hover(target: HitTarget) -> bool {
    !matches!(
        target,
        HitTarget::Chrome(ChromeHit::DeckFrame(_) | ChromeHit::DeckBody { .. })
            | HitTarget::Arrange(ArrangeHit::TimelineBody)
            | HitTarget::Pattern(PatternHit::PianoRollBody)
            | HitTarget::Sample(SampleHit::WaveformCanvas | SampleHit::MinimapCanvas)
            | HitTarget::Graph(GraphHit::Canvas)
            | HitTarget::Overlay(OverlayHit::Backdrop | OverlayHit::Card)
            | HitTarget::Radial(RadialHit::Backdrop | RadialHit::Crown)
    )
}

fn cursor_for_target(target: HitTarget, frame: &FrameView) -> PointerCursorKind {
    match target {
        HitTarget::Chrome(h) => match h {
            ChromeHit::PlayToggle
            | ChromeHit::ClipClear
            | ChromeHit::FollowToggle
            | ChromeHit::MacroBadge
            | ChromeHit::RecordBadge
            | ChromeHit::AuditionBadge
            | ChromeHit::TrailCrumb(_) => PointerCursorKind::Pointer,
            ChromeHit::DeckFrame(_) | ChromeHit::DeckBody { .. } => PointerCursorKind::Default,
        },
        HitTarget::Arrange(h) => match h {
            ArrangeHit::Ruler
            | ArrangeHit::SectionBand { .. }
            | ArrangeHit::LaneHeader { .. }
            | ArrangeHit::LaneMute { .. }
            | ArrangeHit::LaneSolo { .. } => PointerCursorKind::Pointer,
            ArrangeHit::Placement { .. } => PointerCursorKind::Grab,
            ArrangeHit::PlacementResizeRight { .. } => PointerCursorKind::EwResize,
            ArrangeHit::TimelineBody => PointerCursorKind::Default,
        },
        HitTarget::Pattern(h) => match h {
            PatternHit::StepRuler
            | PatternHit::NoteBar { .. }
            | PatternHit::RhythmPad { .. }
            | PatternHit::SourceChip { .. } => PointerCursorKind::Pointer,
            PatternHit::NoteResizeRight { .. } => PointerCursorKind::EwResize,
            PatternHit::VelocityStem { .. } | PatternHit::ValuePoint { .. } => {
                PointerCursorKind::NsResize
            }
            PatternHit::ValueCanvas => PointerCursorKind::Crosshair,
            PatternHit::PianoRollBody => PointerCursorKind::Default,
        },
        HitTarget::Rack(h) => match h {
            RackHit::Tab(_)
            | RackHit::ModulePill(_)
            | RackHit::ZonePill(_)
            | RackHit::ZoneBlock { .. }
            | RackHit::PatchbayNode { .. }
            | RackHit::PatchbayCable { .. } => PointerCursorKind::Pointer,
            RackHit::PatchbayPort { .. } | RackHit::FilterHandle | RackHit::EnvPoint(_) => {
                PointerCursorKind::Crosshair
            }
            RackHit::ControlRow(row) => {
                if find_instrument_view(frame)
                    .and_then(|v| v.controls.get(row))
                    .is_some_and(control_view_is_draggable)
                {
                    PointerCursorKind::EwResize
                } else {
                    PointerCursorKind::Pointer
                }
            }
        },
        HitTarget::Effect(h) => match h {
            EffectHit::FilterCutoffHandle
            | EffectHit::EqBandHandle(_)
            | EffectHit::DynamicsThresholdHandle
            | EffectHit::DriveHandle => PointerCursorKind::Crosshair,
            EffectHit::BypassToggle => PointerCursorKind::Pointer,
            EffectHit::ControlRow(row) => {
                if find_effect_view(frame)
                    .and_then(|v| v.controls.get(row))
                    .is_some_and(control_view_is_draggable)
                {
                    PointerCursorKind::EwResize
                } else {
                    PointerCursorKind::Pointer
                }
            }
        },
        HitTarget::Mixer(h) => match h {
            MixerHit::Strip(_) | MixerHit::Mute(_) | MixerHit::Solo(_) => {
                PointerCursorKind::Pointer
            }
            MixerHit::DetailRow {
                slot: MixerSlot::Send(_),
                ..
            } => PointerCursorKind::EwResize,
            MixerHit::DetailRow { .. } => PointerCursorKind::Pointer,
            MixerHit::Fader(_) => PointerCursorKind::NsResize,
            MixerHit::Pan(_) => PointerCursorKind::EwResize,
        },
        HitTarget::Sample(h) => match h {
            SampleHit::WaveformCanvas => PointerCursorKind::Crosshair,
            SampleHit::MinimapCanvas | SampleHit::ToolbarField(_) => PointerCursorKind::Pointer,
            SampleHit::SliceFlag(_)
            | SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd => PointerCursorKind::EwResize,
        },
        HitTarget::Bank(_) => PointerCursorKind::Pointer,
        HitTarget::Graph(h) => match h {
            GraphHit::Canvas => PointerCursorKind::Default,
            GraphHit::SignalNode { .. } | GraphHit::SignalCable(_) | GraphHit::CompNode { .. } => {
                PointerCursorKind::Pointer
            }
        },
        HitTarget::Macros(h) => match h {
            MacroHit::Dial(_) => PointerCursorKind::NsResize,
            MacroHit::BindingRow { .. } => PointerCursorKind::Pointer,
        },
        HitTarget::Devices(_) => PointerCursorKind::Pointer,
        HitTarget::Object(ObjectHit::ControlRow(row)) => {
            if find_object_view(frame)
                .and_then(|v| v.controls.get(row))
                .is_some_and(control_view_is_draggable)
            {
                PointerCursorKind::EwResize
            } else {
                PointerCursorKind::Pointer
            }
        }
        HitTarget::Overlay(h) => match h {
            OverlayHit::Backdrop | OverlayHit::Card => PointerCursorKind::Default,
            OverlayHit::Close
            | OverlayHit::Tab(_)
            | OverlayHit::Search
            | OverlayHit::Row(_)
            | OverlayHit::ActionButton(_) => PointerCursorKind::Pointer,
        },
        HitTarget::Radial(h) => match h {
            RadialHit::Backdrop => PointerCursorKind::Default,
            RadialHit::Crown => {
                if matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::Radial(r)) if r.can_go_back && r.value_input_text.is_none()
                ) {
                    PointerCursorKind::Pointer
                } else {
                    PointerCursorKind::Default
                }
            }
            RadialHit::Petal(idx) => match frame.overlay.as_ref() {
                Some(OverlayView::Radial(r)) => match r.petals.get(idx).map(|p| &p.kind) {
                    Some(RadialPetalKindView::Sculpt {
                        disabled: false, ..
                    }) => PointerCursorKind::EwResize,
                    _ => PointerCursorKind::Pointer,
                },
                _ => PointerCursorKind::Pointer,
            },
        },
    }
}

fn deck_kind_for_target(target: HitTarget) -> Option<DeckKind> {
    match target {
        HitTarget::Chrome(ChromeHit::DeckBody { kind, .. }) => Some(kind),
        HitTarget::Arrange(_) => Some(DeckKind::Arrange),
        HitTarget::Pattern(_) => Some(DeckKind::Pattern),
        HitTarget::Rack(_) => Some(DeckKind::Instrument),
        HitTarget::Effect(_) => Some(DeckKind::Effect),
        HitTarget::Mixer(_) => Some(DeckKind::Mixer),
        HitTarget::Sample(_) => Some(DeckKind::Sample),
        HitTarget::Bank(_) => Some(DeckKind::Bank),
        HitTarget::Graph(_) => Some(DeckKind::Graph),
        HitTarget::Macros(_) => Some(DeckKind::Macros),
        HitTarget::Devices(_) => Some(DeckKind::Midi),
        HitTarget::Object(_) => None,
        HitTarget::Chrome(_) | HitTarget::Overlay(_) | HitTarget::Radial(_) => None,
    }
}

fn resolve_spot_at(
    x: f32,
    y: f32,
    target: HitTarget,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<Spot> {
    for entry in hits.hit_test_all(x, y) {
        match entry.target {
            HitTarget::Chrome(ChromeHit::DeckBody { spot, .. })
            | HitTarget::Chrome(ChromeHit::DeckFrame(spot)) => return Some(spot),
            _ => {}
        }
    }
    if let Some(kind) = deck_kind_for_target(target) {
        if let Some(slot) = frame.decks.iter().find(|d| d.kind == kind) {
            return Some(slot.spot);
        }
    }
    if matches!(target, HitTarget::Object(_)) {
        if let Some(slot) = frame
            .decks
            .iter()
            .find(|d| matches!(d.view, DeckView::Object(_)))
        {
            return Some(slot.spot);
        }
    }
    None
}

fn resolve_deck_at(x: f32, y: f32, frame: &FrameView, hits: &HitMap) -> DeckKind {
    for entry in hits.hit_test_all(x, y) {
        if let Some(kind) = deck_kind_for_target(entry.target) {
            return kind;
        }
        if let HitTarget::Chrome(ChromeHit::DeckFrame(spot)) = entry.target {
            if let Some(slot) = frame.decks.iter().find(|d| d.spot == spot) {
                return slot.kind;
            }
        }
        if matches!(entry.target, HitTarget::Object(_)) {
            if let Some(slot) = frame
                .decks
                .iter()
                .find(|d| matches!(d.view, DeckView::Object(_)))
            {
                return slot.kind;
            }
        }
    }
    frame
        .decks
        .iter()
        .find(|d| d.focused)
        .map_or(DeckKind::Arrange, |d| d.kind)
}

fn find_arrange_view(frame: &FrameView) -> Option<&ArrangeDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Arrange(v) => Some(v),
        _ => None,
    })
}

fn find_pattern_view(frame: &FrameView) -> Option<&PatternDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Pattern(v) => Some(v),
        _ => None,
    })
}

fn find_instrument_view(frame: &FrameView) -> Option<&InstrumentDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Instrument(v) => Some(v),
        _ => None,
    })
}

fn find_effect_view(frame: &FrameView) -> Option<&EffectDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Effect(v) => Some(v),
        _ => None,
    })
}

fn find_mixer_view(frame: &FrameView) -> Option<&MixerDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Mixer(v) => Some(v),
        _ => None,
    })
}

fn find_sample_view(frame: &FrameView) -> Option<&SampleDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Sample(v) => Some(v),
        _ => None,
    })
}

fn find_macros_view(frame: &FrameView) -> Option<&MacrosDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Macros(v) => Some(v),
        _ => None,
    })
}

fn find_object_view(frame: &FrameView) -> Option<&cadence_app::view::ObjectDeckView> {
    frame.decks.iter().find_map(|d| match &d.view {
        DeckView::Object(v) => Some(v),
        _ => None,
    })
}

fn control_view_is_draggable(ctrl: &ControlView) -> bool {
    ctrl.address
        .is_some_and(|addr| matches!(addr, ParamAddress::Macro { .. }) || ctrl.normalized.is_some())
}

fn find_control_view(target: HitTarget, frame: &FrameView) -> Option<&ControlView> {
    match target {
        HitTarget::Rack(RackHit::ControlRow(row)) => find_instrument_view(frame)?.controls.get(row),
        HitTarget::Effect(EffectHit::ControlRow(row)) => find_effect_view(frame)?.controls.get(row),
        HitTarget::Object(ObjectHit::ControlRow(row)) => find_object_view(frame)?.controls.get(row),
        _ => None,
    }
}

fn resolve_control_drag_target(
    target: HitTarget,
    app: &App,
    frame: &FrameView,
) -> Option<(Param1DKind, f32)> {
    let ctrl = find_control_view(target, frame)?;
    let address = ctrl.address?;
    match address {
        ParamAddress::Macro { index } => {
            let start = app
                .read_param_normalized(address)
                .or(ctrl.normalized)
                .unwrap_or(0.0);
            Some((Param1DKind::Macro(index), start))
        }
        _ if ctrl.normalized.is_some() => {
            let start = app
                .read_param_normalized(address)
                .or(ctrl.normalized)
                .unwrap_or(0.5);
            Some((Param1DKind::Param(address), start))
        }
        _ => None,
    }
}

fn resolve_mixer_send_param(
    channel: ChannelRef,
    send_idx: usize,
    app: &App,
    frame: &FrameView,
) -> Option<(ParamAddress, f32)> {
    let ch = find_mixer_view(frame)?
        .channels
        .iter()
        .find(|c| c.channel == channel)?;
    let addr = *ch.send_addresses.get(send_idx)?;
    let norm = app
        .read_param_normalized(addr)
        .or_else(|| ch.sends.get(send_idx).map(|(_, v)| *v))
        .unwrap_or(0.0);
    Some((addr, norm))
}

fn is_target_draggable(target: HitTarget, frame: &FrameView) -> bool {
    match target {
        HitTarget::Mixer(
            MixerHit::Fader(_)
            | MixerHit::Pan(_)
            | MixerHit::DetailRow {
                slot: MixerSlot::Send(_),
                ..
            },
        )
        | HitTarget::Macros(MacroHit::Dial(_))
        | HitTarget::Effect(
            EffectHit::FilterCutoffHandle
            | EffectHit::EqBandHandle(_)
            | EffectHit::DynamicsThresholdHandle
            | EffectHit::DriveHandle,
        )
        | HitTarget::Rack(
            RackHit::FilterHandle
            | RackHit::EnvPoint(_)
            | RackHit::PatchbayPort {
                is_output: true, ..
            },
        )
        | HitTarget::Arrange(
            ArrangeHit::Ruler
            | ArrangeHit::Placement { .. }
            | ArrangeHit::PlacementResizeRight { .. },
        )
        | HitTarget::Pattern(
            PatternHit::StepRuler
            | PatternHit::NoteResizeRight { .. }
            | PatternHit::VelocityStem { .. }
            | PatternHit::ValuePoint { .. }
            | PatternHit::ValueCanvas,
        )
        | HitTarget::Sample(
            SampleHit::WaveformCanvas
            | SampleHit::MinimapCanvas
            | SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd
            | SampleHit::SliceFlag(_),
        ) => true,
        HitTarget::Rack(RackHit::ControlRow(_))
        | HitTarget::Effect(EffectHit::ControlRow(_))
        | HitTarget::Object(ObjectHit::ControlRow(_)) => {
            find_control_view(target, frame).is_some_and(control_view_is_draggable)
        }
        HitTarget::Radial(RadialHit::Petal(idx)) => matches!(
            frame.overlay.as_ref(),
            Some(OverlayView::Radial(r))
                if matches!(
                    r.petals.get(idx).map(|p| &p.kind),
                    Some(RadialPetalKindView::Sculpt {
                        disabled: false,
                        ..
                    })
                )
        ),
        _ => false,
    }
}

fn arrange_step_at_x(bounds: Rect, x: f32, view: &ArrangeDeckView) -> u32 {
    let steps = view.page_steps.max(1);
    let nx = ((x - bounds.x) / bounds.w.max(1.0)).clamp(0.0, 0.999_999);
    let rel = (nx * steps as f32).floor() as usize;
    (view.page_start_step + rel.min(steps - 1)) as u32
}

fn arrange_px_per_step(
    hits: &HitMap,
    fallback_bounds: Rect,
    length_steps: u32,
    frame: &FrameView,
) -> f32 {
    if let Some(arrange) = find_arrange_view(frame) {
        let steps = arrange.page_steps.max(1) as f32;
        if let Some(body) = hits
            .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
            .or_else(|| hits.find_target(HitTarget::Arrange(ArrangeHit::Ruler)))
        {
            if body.bounds.w > 1.0 {
                return (body.bounds.w / steps).max(1.0);
            }
        }
    }
    if length_steps > 0 && fallback_bounds.w > 1.0 {
        (fallback_bounds.w / length_steps as f32).max(1.0)
    } else {
        16.0
    }
}

fn pattern_step_at_x(bounds: Rect, x: f32, view: &PatternDeckView) -> usize {
    let steps = view.page_steps.max(1);
    let nx = ((x - bounds.x) / bounds.w.max(1.0)).clamp(0.0, 0.999_999);
    let rel = (nx * steps as f32).floor() as usize;
    (view.page_start + rel.min(steps - 1)).min(view.period.saturating_sub(1))
}

fn pattern_midi_at_y(
    bounds: Rect,
    y: f32,
    view: &PatternDeckView,
    v_zoom: f32,
    pitch_scroll: isize,
) -> Option<u8> {
    crate::decks::pattern::PianoRollPitchLayout::from_view(bounds, view, v_zoom, pitch_scroll)
        .map(|layout| layout.midi_at_y(y))
}

fn pattern_value_at_y(bounds: Rect, y: f32, unit: ValueUnit, range: (f32, f32)) -> f32 {
    let ny_up = (1.0 - (y - bounds.y) / bounds.h.max(1.0)).clamp(0.0, 1.0);
    match unit {
        ValueUnit::Normalized => ny_up,
        ValueUnit::Degrees => (range.0 + ny_up * (range.1 - range.0)).round(),
    }
}

fn pattern_px_per_step(hits: &HitMap, frame: &FrameView) -> f32 {
    if let Some(pat) = find_pattern_view(frame) {
        let steps = pat.page_steps.max(1) as f32;
        if let Some(body) = hits
            .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
            .or_else(|| hits.find_target(HitTarget::Pattern(PatternHit::StepRuler)))
        {
            if body.bounds.w > 1.0 {
                return (body.bounds.w / steps).max(2.0);
            }
        }
    }
    24.0
}

fn sample_frame_at_x(bounds: Rect, x: f32, view: &SampleDeckView, full_range: bool) -> usize {
    if view.total_frames == 0 {
        return 0;
    }
    let nx = ((x - bounds.x) / bounds.w.max(1.0)).clamp(0.0, 1.0);
    if full_range {
        ((nx * view.total_frames.saturating_sub(1) as f32).round() as usize)
            .min(view.total_frames - 1)
    } else {
        let span = view
            .view_end_frame
            .saturating_sub(view.view_start_frame)
            .max(1);
        (view.view_start_frame + (nx * span as f32).round() as usize).min(view.total_frames - 1)
    }
}

fn resolve_rack_module_id(
    inst: &InstrumentDeckView,
    target_tag: ModuleKindTag,
    fallback_param: ModuleParam,
) -> Option<(u16, u16)> {
    let InstrumentVisualView::Rack(rack) = &inst.visual else {
        return None;
    };
    let zone_id = rack.active_zone_id;
    match (&rack.visual, target_tag) {
        (ModuleVisualView::Filter { module_id, .. }, ModuleKindTag::Filter) => {
            return Some((zone_id, *module_id));
        }
        (ModuleVisualView::Env { module_id, .. }, ModuleKindTag::Env) => {
            return Some((zone_id, *module_id));
        }
        _ => {}
    }
    if let Some(mod_id) = rack
        .modules
        .iter()
        .find(|m| m.kind == Some(target_tag))
        .and_then(|m| m.module_id)
    {
        return Some((zone_id, mod_id));
    }
    inst.controls.iter().find_map(|c| match c.address {
        Some(ParamAddress::Module {
            zone,
            module,
            param,
            ..
        }) if param == fallback_param => Some((zone, module)),
        _ => None,
    })
}

fn find_nearest_input_port(
    from_module: u16,
    pos: [f32; 2],
    hits: &HitMap,
) -> Option<(u16, [f32; 2])> {
    let mut best: Option<(u16, [f32; 2], f32)> = None;
    for entry in hits.entries() {
        let HitTarget::Rack(RackHit::PatchbayPort {
            module_id,
            is_output: false,
        }) = entry.target
        else {
            continue;
        };
        if module_id == from_module {
            continue;
        }
        let anchor = entry.shape.anchor_point();
        let dist = if entry.contains(pos[0], pos[1]) {
            0.0
        } else {
            (pos[0] - anchor[0]).hypot(pos[1] - anchor[1])
        };
        if dist <= MAGNETIC_PORT_SNAP_RADIUS_PX && best.is_none_or(|(_, _, best_d)| dist < best_d) {
            best = Some((module_id, anchor, dist));
        }
    }
    best.map(|(id, anchor, _)| (id, anchor))
}

#[allow(clippy::too_many_arguments)]
fn promote_drag(
    target: HitTarget,
    bounds: Rect,
    shape: HitShape,
    origin: [f32; 2],
    current: [f32; 2],
    app: &App,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<ActiveDrag> {
    match target {
        HitTarget::Mixer(MixerHit::Fader(channel)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Channel {
                    channel,
                    param: ChannelParam::Gain,
                })
                .unwrap_or(CHANNEL_GAIN_UNITY_NORM);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Fader(channel),
                axis: DragAxis::Vertical,
                span_px: bounds.h.clamp(100.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Mixer(MixerHit::Pan(channel)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Channel {
                    channel,
                    param: ChannelParam::Pan,
                })
                .unwrap_or(0.5);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Pan(channel),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(80.0, 180.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Mixer(MixerHit::DetailRow {
            channel,
            slot: MixerSlot::Send(send_idx),
        }) => {
            let (addr, norm) = resolve_mixer_send_param(channel, send_idx, app, frame)?;
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Param(addr),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(100.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Macros(MacroHit::Dial(index)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Macro { index })
                .or_else(|| {
                    find_macros_view(frame)
                        .and_then(|m| m.slots.iter().find(|s| s.index == index))
                        .map(|s| s.value)
                })
                .unwrap_or(0.0);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Macro(index),
                axis: DragAxis::Dial,
                span_px: FADER_VERTICAL_SENSITIVITY_PX,
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Rack(RackHit::ControlRow(_))
        | HitTarget::Effect(EffectHit::ControlRow(_))
        | HitTarget::Object(ObjectHit::ControlRow(_)) => {
            let (kind, norm) = resolve_control_drag_target(target, app, frame)?;
            Some(ActiveDrag::Param1D {
                kind,
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(120.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Radial(RadialHit::Petal(index)) => {
            let norm = match frame.overlay.as_ref() {
                Some(OverlayView::Radial(rad)) => match rad.petals.get(index).map(|p| &p.kind) {
                    Some(RadialPetalKindView::Sculpt {
                        effective_norm,
                        disabled: false,
                        ..
                    }) => *effective_norm,
                    _ => return None,
                },
                _ => return None,
            };
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::RadialPetal(index),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(90.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Effect(EffectHit::FilterCutoffHandle) => {
            let fx = find_effect_view(frame)?;
            let addr_x = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Cutoff,
            };
            let addr_y = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Resonance,
            };
            Some(ActiveDrag::Param2D {
                addr_x,
                addr_y,
                span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.2),
            })
        }
        HitTarget::Effect(EffectHit::EqBandHandle(band)) => {
            let fx = find_effect_view(frame)?;
            match band {
                EqBandKind::Hpf => {
                    let addr = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Hpf,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: HANDLE_2D_X_SENSITIVITY_PX,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.0),
                    })
                }
                EqBandKind::Low => {
                    let addr = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Low,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Vertical,
                        span_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.5),
                    })
                }
                EqBandKind::High => {
                    let addr = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::High,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Vertical,
                        span_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.5),
                    })
                }
                EqBandKind::Mid => {
                    let addr_x = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::MidFreq,
                    };
                    let addr_y = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Mid,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.5),
                    })
                }
            }
        }
        HitTarget::Effect(EffectHit::DynamicsThresholdHandle) => {
            let fx = find_effect_view(frame)?;
            match &fx.visual {
                EffectVisualView::Limiter { .. } => {
                    let addr_x = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::InputDrive,
                    };
                    let addr_y = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Ceiling,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.25),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.9),
                    })
                }
                _ => {
                    let addr_x = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Threshold,
                    };
                    let addr_y = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Ratio,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.4),
                    })
                }
            }
        }
        HitTarget::Effect(EffectHit::DriveHandle) => {
            let fx = find_effect_view(frame)?;
            let addr_x = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Drive,
            };
            let addr_y = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Tone,
            };
            Some(ActiveDrag::Param2D {
                addr_x,
                addr_y,
                span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.5),
            })
        }
        HitTarget::Rack(RackHit::FilterHandle) => {
            let inst = find_instrument_view(frame)?;
            let (zone, module) =
                resolve_rack_module_id(inst, ModuleKindTag::Filter, ModuleParam::Cutoff)?;
            let addr_x = ParamAddress::Module {
                instrument: inst.id,
                zone,
                module,
                param: ModuleParam::Cutoff,
            };
            let addr_y = ParamAddress::Module {
                instrument: inst.id,
                zone,
                module,
                param: ModuleParam::Resonance,
            };
            Some(ActiveDrag::Param2D {
                addr_x,
                addr_y,
                span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.2),
            })
        }
        HitTarget::Rack(RackHit::EnvPoint(stage)) => {
            let inst = find_instrument_view(frame)?;
            let (zone, module) =
                resolve_rack_module_id(inst, ModuleKindTag::Env, ModuleParam::Attack)?;
            match stage {
                0 | 1 => {
                    let addr = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Attack,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: HANDLE_2D_X_SENSITIVITY_PX,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.1),
                    })
                }
                2 => {
                    let addr_x = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Decay,
                    };
                    let addr_y = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Sustain,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.3),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.7),
                    })
                }
                3 => {
                    let addr_x = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Release,
                    };
                    let addr_y = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Sustain,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.3),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.7),
                    })
                }
                _ => {
                    let addr = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Release,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: HANDLE_2D_X_SENSITIVITY_PX,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.3),
                    })
                }
            }
        }
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id,
            is_output: true,
        }) => {
            let source_pos = shape.anchor_point();
            let snap_target = find_nearest_input_port(module_id, current, hits);
            Some(ActiveDrag::PatchCable {
                from_module: module_id,
                source_pos,
                current_pos: current,
                snap_target,
            })
        }
        HitTarget::Arrange(ArrangeHit::Ruler) => Some(ActiveDrag::ArrangeRulerScrub {
            bounds,
            last_step: None,
        }),
        HitTarget::Arrange(ArrangeHit::Placement {
            lane_id,
            placement_id,
            start_step,
            length_steps,
        }) => Some(ActiveDrag::ArrangePlacement {
            lane_id,
            placement_id,
            resize: false,
            px_per_step: arrange_px_per_step(hits, bounds, length_steps, frame),
            last_pos: origin,
            accum_steps: f64::from(start_step),
            last_sent: start_step,
        }),
        HitTarget::Arrange(ArrangeHit::PlacementResizeRight {
            lane_id,
            placement_id,
            length_steps,
            ..
        }) => Some(ActiveDrag::ArrangePlacement {
            lane_id,
            placement_id,
            resize: true,
            px_per_step: arrange_px_per_step(hits, bounds, length_steps, frame),
            last_pos: origin,
            accum_steps: f64::from(length_steps),
            last_sent: length_steps,
        }),
        HitTarget::Pattern(PatternHit::StepRuler) => Some(ActiveDrag::PatternRulerScrub {
            bounds,
            last_step: None,
        }),
        HitTarget::Pattern(PatternHit::NoteResizeRight { step, voice, .. }) => {
            let start_gate = find_pattern_view(frame)
                .and_then(|p| match &p.content {
                    PatternContentView::Notes { steps, .. } => steps
                        .iter()
                        .find(|s| s.step_index == step)
                        .and_then(|s| s.voices.get(voice).map(|v| v.gate).or(Some(s.gate))),
                    _ => None,
                })
                .unwrap_or(0.8);
            Some(ActiveDrag::PatternNoteGate {
                step,
                voice,
                px_per_step: pattern_px_per_step(hits, frame),
                last_pos: origin,
                gate: start_gate,
            })
        }
        HitTarget::Pattern(PatternHit::VelocityStem { step, voice }) => {
            let start_vel = find_pattern_view(frame)
                .and_then(|p| match &p.content {
                    PatternContentView::Notes { steps, .. } => steps
                        .iter()
                        .find(|s| s.step_index == step)
                        .and_then(|s| s.voices.get(voice).map(|v| v.velocity).or(Some(s.velocity))),
                    _ => None,
                })
                .unwrap_or(0.8);
            Some(ActiveDrag::PatternVelocity {
                step,
                voice,
                span_px: bounds.h.max(96.0),
                last_pos: origin,
                velocity: start_vel,
            })
        }
        HitTarget::Pattern(PatternHit::ValuePoint { index }) => {
            let pat = find_pattern_view(frame)?;
            let PatternContentView::Values {
                unit,
                range,
                points,
                cursor_value,
                ..
            } = &pat.content
            else {
                return None;
            };
            let start_val = points
                .iter()
                .find(|(rel, _)| (pat.page_start as f64 + *rel).round() as usize == index)
                .map_or(*cursor_value, |(_, v)| *v);
            let canvas_h = hits
                .find_target(HitTarget::Pattern(PatternHit::ValueCanvas))
                .map_or(140.0, |e| e.bounds.h.max(100.0));
            Some(ActiveDrag::PatternValuePoint {
                index,
                unit: *unit,
                range: *range,
                span_px: canvas_h,
                last_pos: origin,
                value: start_val,
            })
        }
        HitTarget::Pattern(PatternHit::ValueCanvas) => {
            Some(ActiveDrag::PatternValueCanvas { bounds })
        }
        HitTarget::Sample(SampleHit::WaveformCanvas) => Some(ActiveDrag::SampleCursorScrub {
            bounds,
            full_range: false,
            last_frame: None,
        }),
        HitTarget::Sample(SampleHit::MinimapCanvas) => Some(ActiveDrag::SampleCursorScrub {
            bounds,
            full_range: true,
            last_frame: None,
        }),
        HitTarget::Sample(
            kind_hit @ (SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd
            | SampleHit::SliceFlag(_)),
        ) => {
            let smp = find_sample_view(frame)?;
            if smp.total_frames == 0 {
                return None;
            }
            let wave_w = hits
                .find_target(HitTarget::Sample(SampleHit::WaveformCanvas))
                .map_or(bounds.w.max(240.0), |e| e.bounds.w.max(1.0));
            let vis_span = smp
                .view_end_frame
                .saturating_sub(smp.view_start_frame)
                .max(1);
            let frames_per_px = vis_span as f64 / f64::from(wave_w);
            let (kind, start_frame) = match kind_hit {
                SampleHit::CropStart => (SampleMarkerKind::CropStart, smp.sample_start),
                SampleHit::CropEnd => {
                    let end = if smp.sample_end == 0 {
                        smp.total_frames
                    } else {
                        smp.sample_end
                    };
                    (SampleMarkerKind::CropEnd, end)
                }
                SampleHit::LoopStart => (SampleMarkerKind::LoopStart, smp.loop_start),
                SampleHit::LoopEnd => {
                    let end = if smp.loop_end == 0 {
                        if smp.sample_end == 0 {
                            smp.total_frames
                        } else {
                            smp.sample_end
                        }
                    } else {
                        smp.loop_end
                    };
                    (SampleMarkerKind::LoopEnd, end)
                }
                SampleHit::SliceFlag(idx) => {
                    let f = smp.slices.get(idx)?.frame;
                    (SampleMarkerKind::Slice(idx), f)
                }
                _ => return None,
            };
            Some(ActiveDrag::SampleMarker {
                kind,
                frames_per_px,
                total_frames: smp.total_frames,
                last_pos: origin,
                accum_frame: start_frame as f64,
                last_sent: start_frame,
            })
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn step_active_drag(
    drag: &mut ActiveDrag,
    pos: [f32; 2],
    mods: PointerMods,
    app: &mut App,
    frame: &FrameView,
    hits: &HitMap,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    let scale = mods.precision_scale();
    match drag {
        ActiveDrag::Pending { .. } => {}
        ActiveDrag::Param1D {
            kind,
            axis,
            span_px,
            last_pos,
            norm,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            let travel = match axis {
                DragAxis::Horizontal => dx,
                DragAxis::Vertical => dy,
                DragAxis::Dial => dy + dx * DIAL_HORIZ_WEIGHT,
            };
            if travel.abs() < 1e-4 {
                return;
            }
            let next = (*norm + (travel * scale) / (*span_px).max(1.0)).clamp(0.0, 1.0);
            if (next - *norm).abs() < 1e-5 {
                return;
            }
            *norm = next;
            let op = match *kind {
                Param1DKind::Fader(channel) => PointerOp::SetChannelFader {
                    channel,
                    norm: next,
                },
                Param1DKind::Pan(channel) => PointerOp::SetChannelPan {
                    channel,
                    norm: next,
                },
                Param1DKind::Macro(index) => PointerOp::SetMacroValue { index, value: next },
                Param1DKind::Param(address) => PointerOp::SetParamNormalized {
                    address,
                    norm: next,
                },
                Param1DKind::RadialPetal(index) => {
                    PointerOp::ScrubRadialPetal { index, norm: next }
                }
            };
            apply_op(app, op, outcome, redraw);
        }
        ActiveDrag::Param2D {
            addr_x,
            addr_y,
            span_x_px,
            span_y_px,
            last_pos,
            norm_x,
            norm_y,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
                return;
            }
            let next_x = (*norm_x + (dx * scale) / (*span_x_px).max(1.0)).clamp(0.0, 1.0);
            let next_y = (*norm_y + (dy * scale) / (*span_y_px).max(1.0)).clamp(0.0, 1.0);
            if (next_x - *norm_x).abs() < 1e-5 && (next_y - *norm_y).abs() < 1e-5 {
                return;
            }
            *norm_x = next_x;
            *norm_y = next_y;
            apply_op(
                app,
                PointerOp::SetParamPairNormalized {
                    a: (*addr_x, next_x),
                    b: (*addr_y, next_y),
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::ArrangeRulerScrub { bounds, last_step } => {
            if let Some(arrange) = find_arrange_view(frame) {
                let step = arrange_step_at_x(*bounds, pos[0], arrange);
                if *last_step != Some(step) {
                    *last_step = Some(step);
                    apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                }
            }
        }
        ActiveDrag::ArrangePlacement {
            lane_id,
            placement_id,
            resize,
            px_per_step,
            last_pos,
            accum_steps,
            last_sent,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < 1e-4 {
                return;
            }
            *accum_steps += f64::from(dx * scale / (*px_per_step).max(1.0));
            let next = if *resize {
                accum_steps.round().max(4.0) as u32
            } else {
                accum_steps.round().max(0.0) as u32
            };
            if next != *last_sent {
                *last_sent = next;
                let op = if *resize {
                    PointerOp::ResizeArrangePlacement {
                        lane_id: *lane_id,
                        placement_id: *placement_id,
                        new_length_steps: next,
                    }
                } else {
                    PointerOp::MoveArrangePlacement {
                        lane_id: *lane_id,
                        placement_id: *placement_id,
                        new_start_step: next,
                    }
                };
                apply_op(app, op, outcome, redraw);
            }
        }
        ActiveDrag::PatternRulerScrub { bounds, last_step } => {
            if let Some(pat) = find_pattern_view(frame) {
                let step = pattern_step_at_x(*bounds, pos[0], pat);
                if *last_step != Some(step) {
                    *last_step = Some(step);
                    apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                }
            }
        }
        ActiveDrag::PatternNoteGate {
            step,
            voice,
            px_per_step,
            last_pos,
            gate,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < 1e-4 {
                return;
            }
            let next = (*gate + (dx * scale) / (*px_per_step).max(1.0)).clamp(0.05, 32.0);
            if (next - *gate).abs() < 1e-4 {
                return;
            }
            *gate = next;
            apply_op(
                app,
                PointerOp::SetPatternNoteGate {
                    step: *step,
                    voice: *voice,
                    gate: next,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternVelocity {
            step,
            voice,
            span_px,
            last_pos,
            velocity,
        } => {
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dy.abs() < 1e-4 {
                return;
            }
            let next = (*velocity + (dy * scale) / (*span_px).max(1.0)).clamp(0.05, 1.0);
            if (next - *velocity).abs() < 1e-4 {
                return;
            }
            *velocity = next;
            apply_op(
                app,
                PointerOp::SetPatternNoteVelocity {
                    step: *step,
                    voice: *voice,
                    velocity: next,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternValuePoint {
            index,
            unit,
            range,
            span_px,
            last_pos,
            value,
        } => {
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dy.abs() < 1e-4 {
                return;
            }
            let span_val = match unit {
                ValueUnit::Normalized => 1.0,
                ValueUnit::Degrees => (range.1 - range.0).max(1.0),
            };
            let delta = (dy * scale / (*span_px).max(1.0)) * span_val;
            let next = match unit {
                ValueUnit::Normalized => (*value + delta).clamp(0.0, 1.0),
                ValueUnit::Degrees => (*value + delta).clamp(range.0, range.1),
            };
            if (next - *value).abs() < 1e-5 {
                return;
            }
            *value = next;
            let quantized = match unit {
                ValueUnit::Normalized => next,
                ValueUnit::Degrees => next.round(),
            };
            apply_op(
                app,
                PointerOp::SetValuePoint {
                    index: *index,
                    value: quantized,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternValueCanvas { bounds } => {
            if let Some(pat) = find_pattern_view(frame) {
                if let PatternContentView::Values { unit, range, .. } = &pat.content {
                    let step = pattern_step_at_x(*bounds, pos[0], pat);
                    let value = pattern_value_at_y(*bounds, pos[1], *unit, *range);
                    apply_op(
                        app,
                        PointerOp::SetValuePoint { index: step, value },
                        outcome,
                        redraw,
                    );
                }
            }
        }
        ActiveDrag::SampleCursorScrub {
            bounds,
            full_range,
            last_frame,
        } => {
            if let Some(smp) = find_sample_view(frame) {
                let f = sample_frame_at_x(*bounds, pos[0], smp, *full_range);
                if *last_frame != Some(f) {
                    *last_frame = Some(f);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
        }
        ActiveDrag::SampleMarker {
            kind,
            frames_per_px,
            total_frames,
            last_pos,
            accum_frame,
            last_sent,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < 1e-4 {
                return;
            }
            *accum_frame = (*accum_frame + f64::from(dx * scale) * *frames_per_px)
                .clamp(0.0, *total_frames as f64);
            let next = accum_frame.round() as usize;
            if next == *last_sent {
                return;
            }
            *last_sent = next;
            let op = match *kind {
                SampleMarkerKind::CropStart => PointerOp::SetSampleCrop {
                    start: Some(next),
                    end: None,
                },
                SampleMarkerKind::CropEnd => PointerOp::SetSampleCrop {
                    start: None,
                    end: Some(next),
                },
                SampleMarkerKind::LoopStart => PointerOp::SetSampleLoop {
                    start: Some(next),
                    end: None,
                },
                SampleMarkerKind::LoopEnd => PointerOp::SetSampleLoop {
                    start: None,
                    end: Some(next),
                },
                SampleMarkerKind::Slice(index) => PointerOp::MoveSampleSlice { index, frame: next },
            };
            apply_op(app, op, outcome, redraw);
        }
        ActiveDrag::PatchCable {
            from_module,
            current_pos,
            snap_target,
            ..
        } => {
            *current_pos = pos;
            *snap_target = find_nearest_input_port(*from_module, pos, hits);
            *redraw = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_left_click(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    is_double_click: bool,
    app: &mut App,
    frame: &FrameView,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    match target {
        HitTarget::Chrome(h) => match h {
            ChromeHit::PlayToggle | ChromeHit::AuditionBadge => {
                apply_op(app, PointerOp::TogglePlay, outcome, redraw);
            }
            ChromeHit::ClipClear => {
                apply_op(app, PointerOp::ClearClips, outcome, redraw);
            }
            ChromeHit::FollowToggle => {
                apply_op(app, PointerOp::CycleFollow, outcome, redraw);
            }
            ChromeHit::MacroBadge => {
                apply_op(app, PointerOp::OpenDeck(DeckKind::Macros), outcome, redraw);
            }
            ChromeHit::RecordBadge => {
                apply_op(app, PointerOp::OpenDeck(DeckKind::Sample), outcome, redraw);
            }
            ChromeHit::TrailCrumb(i) => {
                apply_op(app, PointerOp::ActivateTrailCrumb(i), outcome, redraw);
            }
            ChromeHit::DeckFrame(spot) | ChromeHit::DeckBody { spot, .. } => {
                apply_op(app, PointerOp::FocusSpot(spot), outcome, redraw);
            }
        },
        HitTarget::Arrange(h) => match h {
            ArrangeHit::Ruler | ArrangeHit::TimelineBody => {
                if let Some(arrange) = find_arrange_view(frame) {
                    let step = arrange_step_at_x(bounds, pos[0], arrange);
                    apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                }
            }
            ArrangeHit::SectionBand { instance_id } => {
                apply_op(
                    app,
                    PointerOp::SelectArrangeSection { instance_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::LaneHeader { lane_id } => {
                apply_op(
                    app,
                    PointerOp::SelectArrangeLane { lane_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::LaneMute { lane_id } => {
                apply_op(app, PointerOp::ToggleLaneMute { lane_id }, outcome, redraw);
            }
            ArrangeHit::LaneSolo { lane_id } => {
                apply_op(app, PointerOp::ToggleLaneSolo { lane_id }, outcome, redraw);
            }
            ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                ..
            } => {
                let op = if is_double_click {
                    PointerOp::OpenArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    }
                } else {
                    PointerOp::SelectArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    }
                };
                apply_op(app, op, outcome, redraw);
            }
            ArrangeHit::PlacementResizeRight {
                lane_id,
                placement_id,
                start_step,
                ..
            } => {
                apply_op(
                    app,
                    PointerOp::SelectArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    },
                    outcome,
                    redraw,
                );
            }
        },
        HitTarget::Pattern(h) => match h {
            PatternHit::StepRuler => {
                if let Some(pat) = find_pattern_view(frame) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                }
            }
            PatternHit::PianoRollBody => {
                if let Some(pat) = find_pattern_view(frame) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    if is_double_click {
                        if let Some(midi) = pattern_midi_at_y(
                            bounds,
                            pos[1],
                            pat,
                            frame.deck_zoom.pattern_v,
                            frame.deck_zoom.pattern_pitch_scroll,
                        ) {
                            apply_op(
                                app,
                                PointerOp::TogglePatternNote { step, midi },
                                outcome,
                                redraw,
                            );
                        } else {
                            apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                        }
                    } else {
                        apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                    }
                }
            }
            PatternHit::NoteBar { step, midi, .. } => {
                apply_op(
                    app,
                    PointerOp::TogglePatternNote { step, midi },
                    outcome,
                    redraw,
                );
            }
            PatternHit::NoteResizeRight { step, .. }
            | PatternHit::VelocityStem { step, .. }
            | PatternHit::ValuePoint { index: step } => {
                apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
            }
            PatternHit::ValueCanvas => {
                if let Some(pat) = find_pattern_view(frame) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    if is_double_click {
                        if let PatternContentView::Values { unit, range, .. } = &pat.content {
                            let value = pattern_value_at_y(bounds, pos[1], *unit, *range);
                            apply_op(
                                app,
                                PointerOp::SetValuePoint { index: step, value },
                                outcome,
                                redraw,
                            );
                            return;
                        }
                    }
                    apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                }
            }
            PatternHit::RhythmPad { step } => {
                apply_op(app, PointerOp::ToggleRhythmStep { step }, outcome, redraw);
            }
            PatternHit::SourceChip { node_id } => {
                apply_op(app, PointerOp::OpenSourceNode { node_id }, outcome, redraw);
            }
        },
        HitTarget::Rack(h) => match h {
            RackHit::Tab(tab) => {
                apply_op(app, PointerOp::SelectRackTab(tab), outcome, redraw);
            }
            RackHit::ModulePill(slot) => {
                apply_op(app, PointerOp::SelectRackModule(slot), outcome, redraw);
            }
            RackHit::ZonePill(idx) => {
                apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
            }
            RackHit::ZoneBlock { zone_id } => {
                if let Some(inst) = find_instrument_view(frame) {
                    if let InstrumentVisualView::Rack(rack) = &inst.visual {
                        if let Some(idx) = rack.zones.iter().position(|z| z.id == zone_id) {
                            apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
                        }
                    }
                }
            }
            RackHit::PatchbayNode { col, row, .. } => {
                apply_op(
                    app,
                    PointerOp::SelectPatchbayNode {
                        col,
                        row,
                        open: is_double_click,
                    },
                    outcome,
                    redraw,
                );
            }
            RackHit::PatchbayPort { module_id, .. } => {
                if let Some(inst) = find_instrument_view(frame) {
                    if let InstrumentVisualView::Rack(rack) = &inst.visual {
                        if let Some(node) = rack
                            .patchbay
                            .nodes
                            .iter()
                            .find(|n| n.module_id == module_id)
                        {
                            apply_op(
                                app,
                                PointerOp::SelectPatchbayNode {
                                    col: node.col,
                                    row: node.row,
                                    open: false,
                                },
                                outcome,
                                redraw,
                            );
                        }
                    }
                }
            }
            RackHit::PatchbayCable { cable_id } => {
                apply_op(app, PointerOp::SelectRackCable(cable_id), outcome, redraw);
            }
            RackHit::ControlRow(row) => {
                apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
            }
            RackHit::FilterHandle | RackHit::EnvPoint(_) => {}
        },
        HitTarget::Effect(h) => match h {
            EffectHit::BypassToggle => {
                apply_op(app, PointerOp::ToggleFocusedEffectBypass, outcome, redraw);
            }
            EffectHit::ControlRow(row) => {
                apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
            }
            EffectHit::FilterCutoffHandle
            | EffectHit::EqBandHandle(_)
            | EffectHit::DynamicsThresholdHandle
            | EffectHit::DriveHandle => {}
        },
        HitTarget::Mixer(h) => match h {
            MixerHit::Strip(ch) => {
                apply_op(app, PointerOp::SelectMixerChannel(ch), outcome, redraw);
            }
            MixerHit::Fader(ch) => {
                apply_op(app, PointerOp::SelectMixerChannel(ch), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::SelectMixerSlot(MixerSlot::Fader),
                    outcome,
                    redraw,
                );
                if is_double_click {
                    apply_op(
                        app,
                        PointerOp::SetChannelFader {
                            channel: ch,
                            norm: CHANNEL_GAIN_UNITY_NORM,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            MixerHit::Pan(ch) => {
                apply_op(app, PointerOp::SelectMixerChannel(ch), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::SelectMixerSlot(MixerSlot::Pan),
                    outcome,
                    redraw,
                );
                if is_double_click {
                    apply_op(
                        app,
                        PointerOp::SetChannelPan {
                            channel: ch,
                            norm: 0.5,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            MixerHit::Mute(ch) => {
                apply_op(app, PointerOp::ToggleChannelMute(ch), outcome, redraw);
            }
            MixerHit::Solo(ch) => {
                apply_op(app, PointerOp::ToggleChannelSolo(ch), outcome, redraw);
            }
            MixerHit::DetailRow { channel, slot } => {
                apply_op(app, PointerOp::SelectMixerChannel(channel), outcome, redraw);
                apply_op(app, PointerOp::SelectMixerSlot(slot), outcome, redraw);
                if is_double_click {
                    if let MixerSlot::Insert(idx) = slot {
                        apply_op(
                            app,
                            PointerOp::OpenChannelInsert { channel, slot: idx },
                            outcome,
                            redraw,
                        );
                    }
                }
            }
        },
        HitTarget::Sample(h) => match h {
            SampleHit::WaveformCanvas => {
                if let Some(smp) = find_sample_view(frame) {
                    let f = sample_frame_at_x(bounds, pos[0], smp, false);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::MinimapCanvas => {
                if let Some(smp) = find_sample_view(frame) {
                    let f = sample_frame_at_x(bounds, pos[0], smp, true);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::SliceFlag(index) => {
                apply_op(app, PointerOp::SelectSampleSlice { index }, outcome, redraw);
            }
            SampleHit::ToolbarField(idx) => {
                apply_op(app, PointerOp::SelectSampleToolbar(idx), outcome, redraw);
            }
            SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd => {}
        },
        HitTarget::Bank(h) => match h {
            BankHit::SectionPill(index) => {
                apply_op(app, PointerOp::LaunchBankSection { index }, outcome, redraw);
            }
            BankHit::LaunchSlot { lane_idx, slot_idx } => {
                apply_op(
                    app,
                    PointerOp::LaunchBankSlot { lane_idx, slot_idx },
                    outcome,
                    redraw,
                );
            }
            BankHit::MaterialRow(index) => {
                apply_op(
                    app,
                    PointerOp::SelectBankMaterial {
                        index,
                        open: is_double_click,
                    },
                    outcome,
                    redraw,
                );
            }
        },
        HitTarget::Graph(h) => match h {
            GraphHit::SignalNode { col, row } => {
                apply_op(
                    app,
                    PointerOp::SelectGraphNode {
                        col,
                        row,
                        open: is_double_click,
                    },
                    outcome,
                    redraw,
                );
            }
            GraphHit::CompNode { col, row } => {
                apply_op(
                    app,
                    PointerOp::SelectCompositionNode {
                        col,
                        row,
                        open: is_double_click,
                    },
                    outcome,
                    redraw,
                );
            }
            GraphHit::SignalCable(index) => {
                apply_op(app, PointerOp::SelectSignalCable { index }, outcome, redraw);
            }
            GraphHit::Canvas => {}
        },
        HitTarget::Macros(h) => match h {
            MacroHit::Dial(index) => {
                apply_op(app, PointerOp::SelectMacro { index }, outcome, redraw);
            }
            MacroHit::BindingRow {
                macro_index,
                binding_index,
            } => {
                apply_op(
                    app,
                    PointerOp::SelectMacroBinding {
                        index: macro_index,
                        binding: binding_index,
                    },
                    outcome,
                    redraw,
                );
            }
        },
        HitTarget::Devices(h) => match h {
            DevicesHit::Tab(tab) => {
                apply_op(app, PointerOp::SelectDevicesTab(tab), outcome, redraw);
            }
            DevicesHit::Row(row) => {
                apply_op(
                    app,
                    PointerOp::SelectDevicesRow {
                        row,
                        activate: is_double_click,
                    },
                    outcome,
                    redraw,
                );
            }
        },
        HitTarget::Object(ObjectHit::ControlRow(row)) => {
            apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
        }
        HitTarget::Overlay(h) => match h {
            OverlayHit::Backdrop | OverlayHit::Close => {
                apply_op(app, PointerOp::DismissOverlay, outcome, redraw);
            }
            OverlayHit::Tab(tab) => {
                apply_op(app, PointerOp::SelectOverlayTab(tab), outcome, redraw);
            }
            OverlayHit::Row(row) => {
                let single_click_action = overlay_row_is_single_click_action(frame, row);
                apply_op(
                    app,
                    PointerOp::SelectOverlayRow {
                        row,
                        activate: is_double_click || single_click_action,
                    },
                    outcome,
                    redraw,
                );
            }
            OverlayHit::ActionButton(index) => {
                apply_op(
                    app,
                    PointerOp::ActivateOverlayButton { index },
                    outcome,
                    redraw,
                );
            }
            OverlayHit::Search => {
                apply_op(app, PointerOp::FocusOverlaySearch, outcome, redraw);
            }
            OverlayHit::Card => {}
        },
        HitTarget::Radial(h) => match h {
            RadialHit::Backdrop => {
                apply_op(app, PointerOp::CloseRadial, outcome, redraw);
            }
            RadialHit::Crown => {
                if matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::Radial(r)) if r.can_go_back && r.value_input_text.is_none()
                ) {
                    apply_op(app, PointerOp::PopRadial, outcome, redraw);
                }
            }
            RadialHit::Petal(index) => {
                let is_sculpt = matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::Radial(r))
                        if matches!(
                            r.petals.get(index).map(|p| &p.kind),
                            Some(RadialPetalKindView::Sculpt { .. })
                        )
                );
                if is_sculpt {
                    if is_double_click {
                        apply_op(
                            app,
                            PointerOp::ActivateRadialPetal { index },
                            outcome,
                            redraw,
                        );
                    } else {
                        apply_op(app, PointerOp::HoverRadialPetal { index }, outcome, redraw);
                    }
                } else {
                    apply_op(
                        app,
                        PointerOp::ActivateRadialPetal { index },
                        outcome,
                        redraw,
                    );
                }
            }
        },
    }
}

fn overlay_row_is_single_click_action(frame: &FrameView, row: usize) -> bool {
    match frame.overlay.as_ref() {
        Some(OverlayView::Confirm { .. }) => true,
        Some(OverlayView::FileHub(hub)) => hub.rows.get(row).is_some_and(|r| r.is_action),
        _ => false,
    }
}

fn is_reanchorable_sibling_hit(target: HitTarget) -> bool {
    matches!(
        target,
        HitTarget::Arrange(
            ArrangeHit::Placement { .. }
                | ArrangeHit::PlacementResizeRight { .. }
                | ArrangeHit::LaneHeader { .. }
                | ArrangeHit::LaneMute { .. }
                | ArrangeHit::LaneSolo { .. }
                | ArrangeHit::SectionBand { .. }
        ) | HitTarget::Pattern(
            PatternHit::NoteBar { .. }
                | PatternHit::NoteResizeRight { .. }
                | PatternHit::VelocityStem { .. }
                | PatternHit::RhythmPad { .. }
                | PatternHit::ValuePoint { .. }
                | PatternHit::SourceChip { .. }
        ) | HitTarget::Rack(
            RackHit::ModulePill(_)
                | RackHit::ZonePill(_)
                | RackHit::ZoneBlock { .. }
                | RackHit::PatchbayNode { .. }
                | RackHit::PatchbayPort { .. }
                | RackHit::PatchbayCable { .. }
                | RackHit::ControlRow(_)
        ) | HitTarget::Effect(EffectHit::ControlRow(_))
            | HitTarget::Mixer(
                MixerHit::Strip(_)
                    | MixerHit::Fader(_)
                    | MixerHit::Pan(_)
                    | MixerHit::Mute(_)
                    | MixerHit::Solo(_)
                    | MixerHit::DetailRow { .. }
            )
            | HitTarget::Sample(SampleHit::SliceFlag(_))
            | HitTarget::Bank(
                BankHit::LaunchSlot { .. } | BankHit::MaterialRow(_) | BankHit::SectionPill(_)
            )
            | HitTarget::Graph(
                GraphHit::SignalNode { .. } | GraphHit::SignalCable(_) | GraphHit::CompNode { .. }
            )
            | HitTarget::Macros(MacroHit::Dial(_) | MacroHit::BindingRow { .. })
            | HitTarget::Devices(DevicesHit::Row(_))
            | HitTarget::Object(ObjectHit::ControlRow(_))
    )
}

fn select_for_radial(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    frame: &FrameView,
    app: &mut App,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    match target {
        HitTarget::Arrange(ArrangeHit::SectionBand { instance_id }) => {
            apply_op(
                app,
                PointerOp::SelectArrangeSection { instance_id },
                outcome,
                redraw,
            );
        }
        HitTarget::Arrange(
            ArrangeHit::LaneHeader { lane_id }
            | ArrangeHit::LaneMute { lane_id }
            | ArrangeHit::LaneSolo { lane_id },
        ) => {
            apply_op(
                app,
                PointerOp::SelectArrangeLane { lane_id },
                outcome,
                redraw,
            );
        }
        HitTarget::Arrange(
            ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                ..
            }
            | ArrangeHit::PlacementResizeRight {
                lane_id,
                placement_id,
                start_step,
                ..
            },
        ) => {
            apply_op(
                app,
                PointerOp::SelectArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                },
                outcome,
                redraw,
            );
        }
        HitTarget::Pattern(
            PatternHit::NoteBar { step, .. }
            | PatternHit::NoteResizeRight { step, .. }
            | PatternHit::VelocityStem { step, .. }
            | PatternHit::RhythmPad { step }
            | PatternHit::ValuePoint { index: step },
        ) => {
            apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
        }
        HitTarget::Pattern(
            PatternHit::StepRuler | PatternHit::PianoRollBody | PatternHit::ValueCanvas,
        ) => {
            if let Some(pat) = find_pattern_view(frame) {
                let step = pattern_step_at_x(bounds, pos[0], pat);
                apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
            }
        }
        HitTarget::Rack(RackHit::ModulePill(slot)) => {
            apply_op(app, PointerOp::SelectRackModule(slot), outcome, redraw);
        }
        HitTarget::Rack(RackHit::ZonePill(idx)) => {
            apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
        }
        HitTarget::Rack(RackHit::ZoneBlock { zone_id }) => {
            if let Some(inst) = find_instrument_view(frame) {
                if let InstrumentVisualView::Rack(rack) = &inst.visual {
                    if let Some(idx) = rack.zones.iter().position(|z| z.id == zone_id) {
                        apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
                    }
                }
            }
        }
        HitTarget::Rack(RackHit::PatchbayNode { col, row, .. }) => {
            apply_op(
                app,
                PointerOp::SelectPatchbayNode {
                    col,
                    row,
                    open: false,
                },
                outcome,
                redraw,
            );
        }
        HitTarget::Rack(RackHit::PatchbayPort { module_id, .. }) => {
            if let Some(inst) = find_instrument_view(frame) {
                if let InstrumentVisualView::Rack(rack) = &inst.visual {
                    if let Some(node) = rack
                        .patchbay
                        .nodes
                        .iter()
                        .find(|n| n.module_id == module_id)
                    {
                        apply_op(
                            app,
                            PointerOp::SelectPatchbayNode {
                                col: node.col,
                                row: node.row,
                                open: false,
                            },
                            outcome,
                            redraw,
                        );
                    }
                }
            }
        }
        HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
            apply_op(app, PointerOp::SelectRackCable(cable_id), outcome, redraw);
        }
        HitTarget::Rack(RackHit::ControlRow(row))
        | HitTarget::Effect(EffectHit::ControlRow(row))
        | HitTarget::Object(ObjectHit::ControlRow(row)) => {
            apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
        }
        HitTarget::Mixer(MixerHit::Strip(ch) | MixerHit::Mute(ch) | MixerHit::Solo(ch)) => {
            apply_op(app, PointerOp::SelectMixerChannel(ch), outcome, redraw);
        }
        HitTarget::Mixer(MixerHit::Fader(ch)) => {
            apply_op(app, PointerOp::SelectMixerChannel(ch), outcome, redraw);
            apply_op(
                app,
                PointerOp::SelectMixerSlot(MixerSlot::Fader),
                outcome,
                redraw,
            );
        }
        HitTarget::Mixer(MixerHit::Pan(ch)) => {
            apply_op(app, PointerOp::SelectMixerChannel(ch), outcome, redraw);
            apply_op(
                app,
                PointerOp::SelectMixerSlot(MixerSlot::Pan),
                outcome,
                redraw,
            );
        }
        HitTarget::Mixer(MixerHit::DetailRow { channel, slot }) => {
            apply_op(app, PointerOp::SelectMixerChannel(channel), outcome, redraw);
            apply_op(app, PointerOp::SelectMixerSlot(slot), outcome, redraw);
        }
        HitTarget::Sample(SampleHit::SliceFlag(index)) => {
            apply_op(app, PointerOp::SelectSampleSlice { index }, outcome, redraw);
        }
        HitTarget::Bank(BankHit::MaterialRow(index)) => {
            apply_op(
                app,
                PointerOp::SelectBankMaterial { index, open: false },
                outcome,
                redraw,
            );
        }
        HitTarget::Graph(GraphHit::SignalNode { col, row }) => {
            apply_op(
                app,
                PointerOp::SelectGraphNode {
                    col,
                    row,
                    open: false,
                },
                outcome,
                redraw,
            );
        }
        HitTarget::Graph(GraphHit::SignalCable(index)) => {
            apply_op(app, PointerOp::SelectSignalCable { index }, outcome, redraw);
        }
        HitTarget::Graph(GraphHit::CompNode { col, row }) => {
            apply_op(
                app,
                PointerOp::SelectCompositionNode {
                    col,
                    row,
                    open: false,
                },
                outcome,
                redraw,
            );
        }
        HitTarget::Macros(MacroHit::Dial(index)) => {
            apply_op(app, PointerOp::SelectMacro { index }, outcome, redraw);
        }
        HitTarget::Macros(MacroHit::BindingRow {
            macro_index,
            binding_index,
        }) => {
            apply_op(
                app,
                PointerOp::SelectMacroBinding {
                    index: macro_index,
                    binding: binding_index,
                },
                outcome,
                redraw,
            );
        }
        HitTarget::Devices(DevicesHit::Row(row)) => {
            apply_op(
                app,
                PointerOp::SelectDevicesRow {
                    row,
                    activate: false,
                },
                outcome,
                redraw,
            );
        }
        _ => {}
    }
}

fn radial_target_for_hit(target: HitTarget, app: &App, frame: &FrameView) -> Option<RadialTarget> {
    match target {
        HitTarget::Arrange(h) => match h {
            ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                ..
            }
            | ArrangeHit::PlacementResizeRight {
                lane_id,
                placement_id,
                start_step,
                ..
            } => Some(RadialTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }),
            ArrangeHit::LaneHeader { lane_id }
            | ArrangeHit::LaneMute { lane_id }
            | ArrangeHit::LaneSolo { lane_id } => Some(RadialTarget::ArrangeLane { lane_id }),
            ArrangeHit::SectionBand { instance_id } => {
                Some(RadialTarget::ArrangeSection { instance_id })
            }
            ArrangeHit::Ruler | ArrangeHit::TimelineBody => Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Arrange,
            }),
        },
        HitTarget::Pattern(h) => {
            let node_id = find_pattern_view(frame)
                .and_then(|p| p.node_id)
                .or(app.selected_node());
            match h {
                PatternHit::SourceChip { node_id } => {
                    Some(RadialTarget::PatternStep { node_id, step: 0 })
                }
                PatternHit::NoteBar { step, .. }
                | PatternHit::NoteResizeRight { step, .. }
                | PatternHit::VelocityStem { step, .. }
                | PatternHit::RhythmPad { step }
                | PatternHit::ValuePoint { index: step } => node_id
                    .map(|id| RadialTarget::PatternStep { node_id: id, step })
                    .or(Some(RadialTarget::DeckGeneric {
                        deck: DeckKind::Pattern,
                    })),
                PatternHit::StepRuler | PatternHit::PianoRollBody | PatternHit::ValueCanvas => {
                    node_id
                        .map(|id| RadialTarget::PatternStep {
                            node_id: id,
                            step: app.cursor(),
                        })
                        .or(Some(RadialTarget::DeckGeneric {
                            deck: DeckKind::Pattern,
                        }))
                }
            }
        }
        HitTarget::Rack(h) => {
            let inst = find_instrument_view(frame);
            let rack = inst.and_then(|i| match &i.visual {
                InstrumentVisualView::Rack(r) => Some((i.id, r)),
                _ => None,
            });
            match h {
                RackHit::PatchbayCable { cable_id } => {
                    rack.map(|(inst_id, r)| RadialTarget::RackCable {
                        instrument_id: inst_id,
                        zone_id: r.active_zone_id,
                        cable_id,
                    })
                }
                RackHit::PatchbayNode { module_id, .. }
                | RackHit::PatchbayPort { module_id, .. } => {
                    rack.map(|(inst_id, r)| RadialTarget::RackModule {
                        instrument_id: inst_id,
                        zone_id: r.active_zone_id,
                        module_id,
                    })
                }
                RackHit::ModulePill(slot) => rack.and_then(|(inst_id, r)| {
                    r.modules
                        .get(slot)
                        .and_then(|m| m.module_id)
                        .map(|module_id| RadialTarget::RackModule {
                            instrument_id: inst_id,
                            zone_id: r.active_zone_id,
                            module_id,
                        })
                        .or(Some(RadialTarget::RackZone {
                            instrument_id: inst_id,
                            zone_id: r.active_zone_id,
                        }))
                }),
                RackHit::ZonePill(idx) => rack.and_then(|(inst_id, r)| {
                    r.zones.get(idx).map(|z| RadialTarget::RackZone {
                        instrument_id: inst_id,
                        zone_id: z.id,
                    })
                }),
                RackHit::ZoneBlock { zone_id } => rack.map(|(inst_id, _)| RadialTarget::RackZone {
                    instrument_id: inst_id,
                    zone_id,
                }),
                RackHit::Tab(_)
                | RackHit::ControlRow(_)
                | RackHit::FilterHandle
                | RackHit::EnvPoint(_) => Some(app.radial_target_from_focus()),
            }
            .or(Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Instrument,
            }))
        }
        HitTarget::Effect(_) => find_effect_view(frame)
            .and_then(|fx| {
                app.effect(fx.id).map(|(channel, _)| RadialTarget::Effect {
                    channel,
                    device_id: fx.id,
                })
            })
            .or_else(|| Some(app.radial_target_from_focus())),
        HitTarget::Mixer(h) => match h {
            MixerHit::DetailRow {
                channel,
                slot: MixerSlot::Insert(idx),
            } => {
                let device_id = match channel {
                    ChannelRef::Master => app.project().mixer.master.inserts.get(idx).map(|d| d.id),
                    ChannelRef::Channel(id) => app
                        .channel(id)
                        .and_then(|c| c.inserts.get(idx))
                        .map(|d| d.id),
                };
                if let Some(device_id) = device_id {
                    Some(RadialTarget::Effect { channel, device_id })
                } else {
                    Some(RadialTarget::MixerChannel { channel })
                }
            }
            MixerHit::Strip(channel)
            | MixerHit::Fader(channel)
            | MixerHit::Pan(channel)
            | MixerHit::Mute(channel)
            | MixerHit::Solo(channel)
            | MixerHit::DetailRow { channel, .. } => Some(RadialTarget::MixerChannel { channel }),
        },
        HitTarget::Sample(h) => {
            let slice_index = match h {
                SampleHit::SliceFlag(idx) => Some(idx),
                _ => None,
            };
            find_sample_view(frame)
                .map(|s| RadialTarget::Sample {
                    instrument_id: s.instrument_id,
                    zone_id: s.zone_id,
                    module_id: s.module_id,
                    slice_index,
                })
                .or(Some(RadialTarget::DeckGeneric {
                    deck: DeckKind::Sample,
                }))
        }
        HitTarget::Bank(h) => match h {
            BankHit::LaunchSlot { lane_idx, slot_idx } => Some(RadialTarget::Bank {
                lane_idx,
                slot_idx: Some(slot_idx),
            }),
            BankHit::MaterialRow(_) => app
                .selected_node()
                .map(|node_id| RadialTarget::PatternStep { node_id, step: 0 })
                .or(Some(RadialTarget::Bank {
                    lane_idx: app.view_state().bank_lane_idx,
                    slot_idx: None,
                })),
            BankHit::SectionPill(_) => Some(RadialTarget::Bank {
                lane_idx: app.view_state().bank_lane_idx,
                slot_idx: None,
            }),
        },
        HitTarget::Graph(h) => match h {
            GraphHit::SignalNode { col, row } => Some(RadialTarget::GraphNode {
                is_composition: false,
                col,
                row,
            }),
            GraphHit::CompNode { col, row } => Some(RadialTarget::GraphNode {
                is_composition: true,
                col,
                row,
            }),
            GraphHit::SignalCable(_) | GraphHit::Canvas => Some(app.radial_target_from_focus()),
        },
        HitTarget::Macros(h) => match h {
            MacroHit::Dial(index)
            | MacroHit::BindingRow {
                macro_index: index, ..
            } => Some(RadialTarget::MacroSlot { index }),
        },
        HitTarget::Devices(_) => Some(RadialTarget::DeckGeneric {
            deck: DeckKind::Midi,
        }),
        HitTarget::Object(_) => Some(app.radial_target_from_focus()),
        HitTarget::Chrome(ChromeHit::DeckBody { kind, .. }) => {
            Some(RadialTarget::DeckGeneric { deck: kind })
        }
        HitTarget::Chrome(_) | HitTarget::Overlay(_) | HitTarget::Radial(_) => None,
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
        | HitTarget::Rack(RackHit::FilterHandle | RackHit::EnvPoint(_))
        | HitTarget::Radial(RadialHit::Petal(_)) => theme.accent.edit,
        _ => theme.accent.focus,
    };
    let ring = theme.focus_ring(accent);
    let border = theme.subtle_border(accent).with_alpha(0.72);
    let wash = theme.translucent_tint(accent, 0.24);

    dl.with_clip(hover.clip, |dl| match hover.shape {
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
                QuadStyle::radial_glow(ring.with_alpha(0.32), glow_r, 0.18),
            );
            draw_circle_outline(dl, center, radius + 1.5, 1.5, ring.with_alpha(0.86), 24);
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
                ring.with_alpha(0.34),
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
                ring.with_alpha(0.34),
                theme.glow.focus_border * 0.5,
            );
        }
    });
}

fn draw_patch_cord_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    source_pos: [f32; 2],
    cursor_pos: [f32; 2],
    snap_point: Option<[f32; 2]>,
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

        // Magnetic capture halo and crisp snap target ring when locked onto an input jack.
        if let Some(snap_pt) = snap_point {
            let r = MAGNETIC_PORT_SNAP_RADIUS_PX;
            dl.quad(
                Rect::new(snap_pt[0] - r, snap_pt[1] - r, r * 2.0, r * 2.0),
                QuadStyle::radial_glow(col.with_alpha(0.42), r, 0.28),
            );
            draw_circle_outline(dl, snap_pt, 9.0, 1.8, theme.focus_ring(col), 24);
        }

        // Smooth horizontal-tangent cubic Bézier patch cable with gentle physical sag.
        let p0 = source_pos;
        let p3 = end_pos;
        let dx = p3[0] - p0[0];
        let dy = p3[1] - p0[1];
        let dist = dx.hypot(dy);
        let tangent = (dx.abs() * 0.45).max((dist * 0.28).clamp(24.0, 120.0));
        let sag = (dist * 0.08).clamp(0.0, 28.0);
        let c1 = [p0[0] + tangent, p0[1] + sag];
        let c2 = [p3[0] - tangent, p3[1] + sag];

        let mut pts = Vec::with_capacity(PATCH_CORD_CURVE_STEPS + 1);
        for i in 0..=PATCH_CORD_CURVE_STEPS {
            let t = i as f32 / PATCH_CORD_CURVE_STEPS as f32;
            pts.push(eval_cubic_bezier(p0, c1, c2, p3, t));
        }

        dl.stroke_pts(&pts, 5.4, col.with_alpha(0.24), 0.0);
        dl.stroke_pts(&pts, 2.2, col.with_alpha(0.96), theme.glow.playhead * 0.65);

        let src_r = 4.0;
        dl.rounded(
            Rect::new(p0[0] - src_r, p0[1] - src_r, src_r * 2.0, src_r * 2.0),
            col,
            src_r,
        );
        let dst_r = 4.4;
        dl.rounded(
            Rect::new(p3[0] - dst_r, p3[1] - dst_r, dst_r * 2.0, dst_r * 2.0),
            theme.text.primary.mix(col, 0.55),
            dst_r,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::RackTab;
    use cadence_app::Action;
    use cadence_core::material::Project;
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    fn demo_app() -> App {
        App::new_in_memory(Project::demo(), PathBuf::from("pointer_ctrl_test.json")).unwrap()
    }

    fn snapshot_frame(app: &App) -> FrameView {
        app.frame_view(&AudioSnapshot::default(), "ready")
    }

    #[test]
    fn pointer_mods_from_winit_and_precision_scale() {
        let none = PointerMods::from_winit(ModifiersState::empty());
        assert!(!none.shift && !none.ctrl && !none.alt && !none.meta);
        assert!((none.precision_scale() - 1.0).abs() < 1e-6);

        let all = PointerMods::from_winit(
            ModifiersState::SHIFT
                | ModifiersState::CONTROL
                | ModifiersState::ALT
                | ModifiersState::SUPER,
        );
        assert!(all.shift && all.ctrl && all.alt && all.meta);
        assert!((all.precision_scale() - FINE_PRECISION_SCALE).abs() < 1e-6);

        assert_eq!(
            PointerCursorKind::EwResize.to_winit_cursor_icon(),
            CursorIcon::EwResize
        );
        assert_eq!(
            PointerCursorKind::Grabbing.to_winit_cursor_icon(),
            CursorIcon::Grabbing
        );
        assert_eq!(
            PointerCursorKind::Crosshair.to_winit_cursor_icon(),
            CursorIcon::Crosshair
        );
        assert_eq!(
            PointerButtonKind::from_winit(MouseButton::Left),
            Some(PointerButtonKind::Left)
        );
        assert_eq!(
            PointerButtonKind::from_winit(MouseButton::Right),
            Some(PointerButtonKind::Right)
        );
        assert_eq!(PointerButtonKind::from_winit(MouseButton::Other(9)), None);
    }

    #[test]
    fn double_click_window_and_distance_thresholds() {
        let mut app = demo_app();
        let frame = snapshot_frame(&app);
        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);

        let (pl_lane, pl_id, pl_start, pl_len) = app
            .project()
            .lanes
            .iter()
            .find_map(|l| {
                l.placements
                    .first()
                    .map(|p| (l.id, p.id, p.start_step as u32, p.length_steps))
            })
            .expect("demo placement");
        let target = HitTarget::Arrange(ArrangeHit::Placement {
            lane_id: pl_lane,
            placement_id: pl_id,
            start_step: pl_start,
            length_steps: pl_len,
        });
        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(100.0, 100.0, 120.0, 32.0)),
            full,
            target,
        );

        let mut ctrl = PointerController::new();
        let t0 = Instant::now();
        let click_at = |ctrl: &mut PointerController, app: &mut App, t: Instant, x: f32, y: f32| {
            ctrl.handle_event_at(
                t,
                PointerEvent::ButtonDown {
                    x,
                    y,
                    button: PointerButtonKind::Left,
                    mods: PointerMods::default(),
                },
                app,
                &frame,
                &hits,
            );
            ctrl.handle_event_at(
                t,
                PointerEvent::ButtonUp {
                    x,
                    y,
                    button: PointerButtonKind::Left,
                    mods: PointerMods::default(),
                },
                app,
                &frame,
                &hits,
            )
        };

        // Two clicks separated by > 320 ms stay single-clicks (Arrange remains focused).
        click_at(&mut ctrl, &mut app, t0, 120.0, 112.0);
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));
        click_at(
            &mut ctrl,
            &mut app,
            t0 + DOUBLE_CLICK_MAX_DURATION + Duration::from_millis(5),
            120.0,
            112.0,
        );
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

        // Two clicks within 320 ms but > 6.0 px apart do NOT register as a double-click.
        click_at(
            &mut ctrl,
            &mut app,
            t0 + Duration::from_millis(450),
            120.0 + DOUBLE_CLICK_MAX_DIST_PX + 2.0,
            112.0,
        );
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

        // Two clicks within 320 ms and <= 6.0 px open the placement into Pattern deck.
        let t_fast = t0 + Duration::from_millis(500);
        click_at(&mut ctrl, &mut app, t_fast, 130.0, 112.0);
        click_at(
            &mut ctrl,
            &mut app,
            t_fast + Duration::from_millis(120),
            133.0,
            114.0,
        );
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    }

    #[test]
    fn drag_slop_promotion_shift_fine_precision_and_single_undo() {
        let mut app = demo_app();
        app.apply_pointer_op(PointerOp::OpenDeck(DeckKind::Mixer))
            .unwrap();
        let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
        let gain_addr = ParamAddress::Channel {
            channel: ch,
            param: ChannelParam::Gain,
        };
        app.apply_pointer_op(PointerOp::SetChannelFader {
            channel: ch,
            norm: 0.5,
        })
        .unwrap();
        let start_norm = app.read_param_normalized(gain_addr).unwrap();
        let frame = snapshot_frame(&app);

        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let fader_rect = Rect::new(100.0, 100.0, 28.0, 200.0);
        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Rect(fader_rect),
            full,
            HitTarget::Mixer(MixerHit::Fader(ch)),
        );

        let mut ctrl = PointerController::new();

        // Hover over fader reports NsResize cursor.
        let hover_res = ctrl.handle_event(
            PointerEvent::Move {
                x: 114.0,
                y: 200.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert_eq!(hover_res.cursor, PointerCursorKind::NsResize);
        assert_eq!(
            hover_res.hovered,
            Some(HitTarget::Mixer(MixerHit::Fader(ch)))
        );

        // Sub-slop movement (< 3.0 px) must NOT promote a drag or mutate fader gain.
        ctrl.handle_event(
            PointerEvent::ButtonDown {
                x: 114.0,
                y: 200.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        ctrl.handle_event(
            PointerEvent::Move {
                x: 114.0,
                y: 198.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(!ctrl.is_dragging());
        assert!(!app.pointer_drag_session().active);
        ctrl.handle_event(
            PointerEvent::ButtonUp {
                x: 114.0,
                y: 198.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!((app.read_param_normalized(gain_addr).unwrap() - start_norm).abs() < 1e-4);

        // Full multi-step drag upward by 60 px without Shift -> coalesced single Undo step.
        let drag_res = ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: 114.0,
                from_y: 200.0,
                to_x: 114.0,
                to_y: 140.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
                steps: 6,
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(drag_res.outcome.changed);
        assert!(!ctrl.is_dragging());
        assert!(!app.pointer_drag_session().active);
        let coarse_delta = app.read_param_normalized(gain_addr).unwrap() - start_norm;
        assert!(
            coarse_delta > 0.25,
            "expected +0.30 norm delta, got {coarse_delta}"
        );

        // Single Undo reverts the entire 6-step drag cleanly!
        app.apply(Action::Undo).unwrap();
        assert!((app.read_param_normalized(gain_addr).unwrap() - start_norm).abs() < 1e-4);

        // Identical 60 px drag WITH Shift held moves exactly `0.2x` as far!
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: 114.0,
                from_y: 200.0,
                to_x: 114.0,
                to_y: 140.0,
                button: PointerButtonKind::Left,
                mods: PointerMods {
                    shift: true,
                    ..PointerMods::default()
                },
                steps: 6,
            },
            &mut app,
            &frame,
            &hits,
        );
        let fine_delta = app.read_param_normalized(gain_addr).unwrap() - start_norm;
        let ratio = fine_delta / coarse_delta;
        assert!(
            (ratio - FINE_PRECISION_SCALE).abs() < 0.03,
            "expected Shift fine-precision ratio ~0.2, got {ratio:.3} (fine={fine_delta:.4}, coarse={coarse_delta:.4})"
        );
    }

    #[test]
    fn magnetic_patchbay_port_snapping_and_overlay_rendering() {
        let mut app = demo_app();
        let inst_id = app.project().instruments[0].id;
        app.open_instrument(inst_id).unwrap();
        app.apply_pointer_op(PointerOp::SelectRackTab(RackTab::Patchbay))
            .unwrap();
        let frame = snapshot_frame(&app);

        let (from_mod, to_mod) = match &find_instrument_view(&frame).unwrap().visual {
            InstrumentVisualView::Rack(rack) => {
                let src = rack
                    .patchbay
                    .nodes
                    .iter()
                    .find(|n| n.has_output && n.kind == ModuleKindTag::Lfo)
                    .or_else(|| rack.patchbay.nodes.iter().find(|n| n.has_output))
                    .expect("output module")
                    .module_id;
                let dst = rack
                    .patchbay
                    .nodes
                    .iter()
                    .find(|n| n.module_id != src && !n.incoming_ports.is_empty())
                    .expect("input module")
                    .module_id;
                (src, dst)
            }
            InstrumentVisualView::Missing => panic!("expected rack visual"),
        };

        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Circle {
                center: [200.0, 200.0],
                radius: 8.0,
            },
            full,
            HitTarget::Rack(RackHit::PatchbayPort {
                module_id: from_mod,
                is_output: true,
            }),
        );
        hits.push(
            HitLayer::Base,
            HitShape::Circle {
                center: [420.0, 260.0],
                radius: 8.0,
            },
            full,
            HitTarget::Rack(RackHit::PatchbayPort {
                module_id: to_mod,
                is_output: false,
            }),
        );

        let cables_before = match &find_instrument_view(&frame).unwrap().visual {
            InstrumentVisualView::Rack(r) => r.patchbay.cables.len(),
            InstrumentVisualView::Missing => 0,
        };

        let mut ctrl = PointerController::new();
        // Start drag from output port and stop OUTSIDE snap radius (> 18 px): must NOT connect.
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: 200.0,
                from_y: 200.0,
                to_x: 420.0,
                to_y: 260.0 + MAGNETIC_PORT_SNAP_RADIUS_PX + 10.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
                steps: 4,
            },
            &mut app,
            &frame,
            &hits,
        );
        let after_miss = snapshot_frame(&app);
        let cables_after_miss = match &find_instrument_view(&after_miss).unwrap().visual {
            InstrumentVisualView::Rack(r) => r.patchbay.cables.len(),
            InstrumentVisualView::Missing => 0,
        };
        assert_eq!(cables_after_miss, cables_before);

        // Start drag and move within <= 18 px magnetic radius -> snaps & renders glowing cord.
        ctrl.handle_event(
            PointerEvent::ButtonDown {
                x: 200.0,
                y: 200.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        let mid_res = ctrl.handle_event(
            PointerEvent::Move {
                x: 420.0 + 10.0,
                y: 260.0 + 10.0, // dist = 14.14 px <= 18.0 px
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(ctrl.is_patching());
        assert_eq!(mid_res.cursor, PointerCursorKind::Grabbing);

        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(1200.0, 800.0, 1.0);
        ctrl.draw_pointer_overlays(&mut dl, &theme);
        assert_eq!(dl.clip_depth(), 1);
        assert!(
            !dl.base_float.curve_vertices.is_empty(),
            "live cubic Bézier patch cord must emit curve vertices on base_float"
        );
        assert!(
            !dl.base_float.quads.is_empty(),
            "magnetic snap halo & plug dots must emit quads on base_float"
        );

        // Releasing while snapped connects the Rack cable cleanly.
        let up_res = ctrl.handle_event(
            PointerEvent::ButtonUp {
                x: 420.0 + 10.0,
                y: 260.0 + 10.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(!ctrl.is_patching());
        assert!(up_res.outcome.changed);
        let after_hit = snapshot_frame(&app);
        let cables_after_hit = match &find_instrument_view(&after_hit).unwrap().visual {
            InstrumentVisualView::Rack(r) => r.patchbay.cables.len(),
            InstrumentVisualView::Missing => 0,
        };
        assert_eq!(cables_after_hit, cables_before + 1);
    }

    #[test]
    fn wheel_zoom_modifier_routing_and_pinch_dispatch() {
        let mut app = demo_app();
        let frame = snapshot_frame(&app);
        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Rect(full),
            full,
            HitTarget::Chrome(ChromeHit::DeckBody {
                spot: Spot::Pinned(0),
                kind: DeckKind::Arrange,
            }),
        );

        let mut ctrl = PointerController::new();
        let h_before = find_arrange_view(&frame).unwrap().zoom;
        let v_before = frame.deck_zoom.arrange_v;

        // Ctrl+Wheel zooms horizontally.
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Wheel {
                x: 400.0,
                y: 300.0,
                delta_x: 0.0,
                delta_y: 2.0,
                mods: PointerMods {
                    ctrl: true,
                    ..PointerMods::default()
                },
            },
            &mut app,
            &frame,
            &hits,
        );
        let after_h = snapshot_frame(&app);
        assert!(find_arrange_view(&after_h).unwrap().zoom > h_before);

        // Alt/Option+Wheel zooms vertically.
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Wheel {
                x: 400.0,
                y: 300.0,
                delta_x: 0.0,
                delta_y: 2.0,
                mods: PointerMods {
                    alt: true,
                    ..PointerMods::default()
                },
            },
            &mut app,
            &after_h,
            &hits,
        );
        let after_v = snapshot_frame(&app);
        assert!(after_v.deck_zoom.arrange_v > v_before);

        // Pinch gesture zooms horizontally.
        let h_pre_pinch = find_arrange_view(&after_v).unwrap().zoom;
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Pinch {
                x: 400.0,
                y: 300.0,
                delta: 0.35,
                mods: PointerMods::default(),
            },
            &mut app,
            &after_v,
            &hits,
        );
        let after_pinch = snapshot_frame(&app);
        assert!(find_arrange_view(&after_pinch).unwrap().zoom > h_pre_pinch);

        // Plain Wheel scrolls Arrange lanes downward (negative winit delta_y -> +1 row).
        let lane_before = find_arrange_view(&after_pinch).unwrap().selected_lane;
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Wheel {
                x: 400.0,
                y: 300.0,
                delta_x: 0.0,
                delta_y: -1.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &after_pinch,
            &hits,
        );
        let after_scroll = snapshot_frame(&app);
        assert_ne!(
            find_arrange_view(&after_scroll).unwrap().selected_lane,
            lane_before
        );
    }

    #[test]
    fn right_click_returns_anchored_radial_without_mutating_toggles() {
        let mut app = demo_app();
        let lane_id = app.project().lanes[0].id;
        assert!(!app.flags().lane_muted(lane_id));
        let frame = snapshot_frame(&app);
        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut hits = HitMap::default();
        let mute_target = HitTarget::Arrange(ArrangeHit::LaneMute { lane_id });
        hits.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(40.0, 120.0, 22.0, 22.0)),
            full,
            mute_target,
        );

        let mut ctrl = PointerController::new();
        let res = ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::RightClick {
                x: 51.0,
                y: 131.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(
            !app.flags().lane_muted(lane_id),
            "right-click must not toggle mute"
        );
        assert_eq!(
            res.radial,
            Some(RadialRequest {
                target: mute_target,
                anchor_x: 51.0,
                anchor_y: 131.0,
            })
        );
        assert_eq!(ctrl.take_radial_request(), res.radial);
        assert_eq!(ctrl.last_radial_request(), None);
        assert!(app.radial().is_some());
    }

    #[test]
    fn effect_2d_eq_handle_drag_updates_freq_and_gain_atomically() {
        let mut app = demo_app();
        let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
        app.apply(Action::AddEffect {
            channel: ch,
            kind: "eq".into(),
        })
        .unwrap();
        let eq_id = app.project().mixer.channels[0].inserts.last().unwrap().id;
        app.open_effect(eq_id).unwrap();
        let frame = snapshot_frame(&app);

        let addr_freq = ParamAddress::Effect {
            device: eq_id,
            param: EffectParam::MidFreq,
        };
        let addr_gain = ParamAddress::Effect {
            device: eq_id,
            param: EffectParam::Mid,
        };
        let freq_before = app.read_param_normalized(addr_freq).unwrap();
        let gain_before = app.read_param_normalized(addr_gain).unwrap();

        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Circle {
                center: [300.0, 220.0],
                radius: 12.0,
            },
            full,
            HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)),
        );

        let mut ctrl = PointerController::new();
        let res = ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: 300.0,
                from_y: 220.0,
                to_x: 366.0, // +66 px right -> higher MidFreq
                to_y: 172.0, // +48 px up -> higher Mid gain
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
                steps: 6,
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(res.outcome.changed);
        assert!(app.read_param_normalized(addr_freq).unwrap() > freq_before + 0.15);
        assert!(app.read_param_normalized(addr_gain).unwrap() > gain_before + 0.15);

        // One Undo reverses both MidFreq and Mid gain atomically.
        app.apply(Action::Undo).unwrap();
        assert!((app.read_param_normalized(addr_freq).unwrap() - freq_before).abs() < 1e-4);
        assert!((app.read_param_normalized(addr_gain).unwrap() - gain_before).abs() < 1e-4);
    }

    #[test]
    fn patchbay_node_double_click_opens_module_in_panel_tab() {
        let mut app = demo_app();
        let inst_id = app.project().instruments[0].id;
        app.open_instrument(inst_id).unwrap();
        app.apply_pointer_op(PointerOp::SelectRackTab(RackTab::Patchbay))
            .unwrap();
        let frame = snapshot_frame(&app);
        let target_node = match &find_instrument_view(&frame).unwrap().visual {
            InstrumentVisualView::Rack(r) => r.patchbay.nodes.last().unwrap().clone(),
            InstrumentVisualView::Missing => panic!("expected rack"),
        };

        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(300.0, 200.0, 110.0, 48.0)),
            full,
            HitTarget::Rack(RackHit::PatchbayNode {
                col: target_node.col,
                row: target_node.row,
                module_id: target_node.module_id,
            }),
        );

        let mut ctrl = PointerController::new();
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::DoubleClick {
                x: 340.0,
                y: 224.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        let after = snapshot_frame(&app);
        let InstrumentVisualView::Rack(rack) = &find_instrument_view(&after).unwrap().visual else {
            panic!("expected rack");
        };
        assert_eq!(rack.active_tab, RackTab::Panel);
        assert!(rack
            .modules
            .iter()
            .any(|m| m.active && m.module_id == Some(target_node.module_id)));
    }

    #[test]
    fn arrange_placement_move_and_resize_coalesce_into_single_undo_steps() {
        let mut app = demo_app();
        let (pl_lane, pl_id, pl_start, pl_len) = app
            .project()
            .lanes
            .iter()
            .find_map(|l| {
                l.placements
                    .iter()
                    .max_by_key(|p| p.start_step + p.length_steps as i32)
                    .map(|p| (l.id, p.id, p.start_step as u32, p.length_steps))
            })
            .expect("demo placement");
        let frame = snapshot_frame(&app);
        let arrange = find_arrange_view(&frame).unwrap();
        let px_per_step = 10.0_f32;
        let timeline_w = arrange.page_steps as f32 * px_per_step;
        let full = Rect::new(0.0, 0.0, timeline_w + 100.0, 600.0);

        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(50.0, 60.0, timeline_w, 300.0)),
            full,
            HitTarget::Arrange(ArrangeHit::TimelineBody),
        );
        hits.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(100.0, 100.0, pl_len as f32 * px_per_step, 32.0)),
            full,
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id: pl_lane,
                placement_id: pl_id,
                start_step: pl_start,
                length_steps: pl_len,
            }),
        );
        hits.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(
                100.0 + pl_len as f32 * px_per_step - 8.0,
                100.0,
                8.0,
                32.0,
            )),
            full,
            HitTarget::Arrange(ArrangeHit::PlacementResizeRight {
                lane_id: pl_lane,
                placement_id: pl_id,
                start_step: pl_start,
                length_steps: pl_len,
            }),
        );

        let find_placement = |app: &App, id: u64| -> (i32, u32) {
            app.project()
                .lanes
                .iter()
                .find_map(|l| {
                    l.placements
                        .iter()
                        .find(|p| p.id == id)
                        .map(|p| (p.start_step, p.length_steps))
                })
                .expect("placement present")
        };

        let mut ctrl = PointerController::new();
        // Move placement right by +80 px (+8 steps at 10 px/step) across 8 steps.
        let move_res = ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: 120.0,
                from_y: 116.0,
                to_x: 200.0,
                to_y: 116.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
                steps: 8,
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(move_res.outcome.changed);
        assert_eq!(find_placement(&app, pl_id).0, (pl_start + 8) as i32);
        app.apply(Action::Undo).unwrap();
        assert_eq!(find_placement(&app, pl_id).0, pl_start as i32);

        // Resize right edge by +40 px (+4 steps) across 4 steps.
        let edge_x = 100.0 + pl_len as f32 * px_per_step - 4.0;
        let resize_res = ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: edge_x,
                from_y: 116.0,
                to_x: edge_x + 40.0,
                to_y: 116.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
                steps: 4,
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(resize_res.outcome.changed);
        assert_eq!(find_placement(&app, pl_id).1, pl_len + 4);
        app.apply(Action::Undo).unwrap();
        assert_eq!(find_placement(&app, pl_id).1, pl_len);
    }

    #[test]
    fn control_row_and_macro_dial_scrub_and_hover_overlay_balance() {
        let mut app = demo_app();
        app.apply_pointer_op(PointerOp::OpenDeck(DeckKind::Macros))
            .unwrap();
        let frame = snapshot_frame(&app);
        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut hits = HitMap::default();
        let dial_rect = Rect::new(60.0, 100.0, 96.0, 96.0);
        hits.push(
            HitLayer::Base,
            HitShape::Rect(dial_rect),
            full,
            HitTarget::Macros(MacroHit::Dial(0)),
        );
        let macro_addr = ParamAddress::Macro { index: 0 };
        let macro_before = app.read_param_normalized(macro_addr).unwrap_or(0.0);

        let mut ctrl = PointerController::new();
        let hover = ctrl.handle_event(
            PointerEvent::Move {
                x: 108.0,
                y: 148.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(hover.redraw);
        assert_eq!(hover.cursor, PointerCursorKind::NsResize);

        // Hover halo renders cleanly onto base_float without leaking clips.
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(1200.0, 800.0, 1.0);
        ctrl.draw_pointer_overlays(&mut dl, &theme);
        assert_eq!(dl.clip_depth(), 1);
        assert!(!dl.base_float.quads.is_empty());

        // Drag macro dial upward by 90 px -> increases M1 cleanly.
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: 108.0,
                from_y: 148.0,
                to_x: 108.0,
                to_y: 58.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
                steps: 5,
            },
            &mut app,
            &frame,
            &hits,
        );
        let macro_after = app.read_param_normalized(macro_addr).unwrap();
        assert!(
            macro_after > macro_before + 0.35 || (macro_before > 0.65 && macro_after >= 0.99),
            "expected M1 dial drag to move value upward (before={macro_before}, after={macro_after})"
        );

        // Overlay-layer hover halo renders on Overlay layer cleanly without calling begin_base_float.
        let mut ov_hits = HitMap::default();
        ov_hits.push(
            HitLayer::Overlay,
            HitShape::Rect(Rect::new(200.0, 200.0, 300.0, 26.0)),
            full,
            HitTarget::Overlay(OverlayHit::Row(0)),
        );
        ctrl.handle_event(
            PointerEvent::Move {
                x: 240.0,
                y: 212.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &ov_hits,
        );
        let mut ov_dl = DisplayList::new(1200.0, 800.0, 1.0);
        ov_dl.begin_overlay();
        ctrl.draw_pointer_overlays(&mut ov_dl, &theme);
        assert_eq!(ov_dl.clip_depth(), 1);
        assert!(!ov_dl.overlay.quads.is_empty());

        // `Leave` clears hover state and requests redraw.
        let leave_res = ctrl.handle_event(PointerEvent::Leave, &mut app, &frame, &ov_hits);
        assert!(leave_res.redraw);
        assert_eq!(ctrl.hovered(), None);
        assert_eq!(ctrl.cursor_pos(), None);
    }

    #[test]
    fn chrome_click_and_overlay_backdrop_dismiss_and_non_finite_rect_guard() {
        assert!(Rect::new(f32::NAN, 0.0, 20.0, 20.0).is_empty());
        assert!(Rect::new(0.0, 0.0, f32::INFINITY, 20.0).is_empty());

        let mut app = demo_app();
        assert!(!app.playing());
        let frame = snapshot_frame(&app);
        let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut hits = HitMap::default();
        hits.push(
            HitLayer::Base,
            HitShape::Rect(Rect::new(10.0, 6.0, 48.0, 22.0)),
            full,
            HitTarget::Chrome(ChromeHit::PlayToggle),
        );

        let mut ctrl = PointerController::new();
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Click {
                x: 24.0,
                y: 16.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            &hits,
        );
        assert!(app.playing());

        // Open Help overlay and dismiss by clicking Backdrop.
        app.open_help_view(None, 0);
        let help_frame = snapshot_frame(&app);
        assert!(help_frame.overlay.is_some());
        let mut ov_hits = HitMap::default();
        ov_hits.push(
            HitLayer::Overlay,
            HitShape::Rect(full),
            full,
            HitTarget::Overlay(OverlayHit::Backdrop),
        );
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Click {
                x: 12.0,
                y: 12.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &help_frame,
            &ov_hits,
        );
        assert!(snapshot_frame(&app).overlay.is_none());
    }

    #[test]
    fn dispatch_pointer_gesture_on_frame_exercises_live_display_list_hits() {
        let mut app = demo_app();
        assert!(!app.playing());
        let frame = snapshot_frame(&app);
        let theme = Theme::from_id(frame.chrome.theme);
        let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
        let play_entry = dl
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::PlayToggle))
            .expect("chrome emits PlayToggle hit target");
        let [px, py] = play_entry.shape.anchor_point();

        let mut ctrl = PointerController::new();
        let res = dispatch_pointer_gesture_on_frame(
            &mut ctrl,
            SyntheticPointerGesture::Click {
                x: px,
                y: py,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            1440.0,
            900.0,
            1.0,
        );
        assert!(app.playing());
        assert!(res.redraw);
        assert_eq!(res.hovered, Some(HitTarget::Chrome(ChromeHit::PlayToggle)));
    }

    #[test]
    fn non_destructive_radial_petal_click_piano_roll_zoom_hit_shift_wheel_and_hover_layer_sync() {
        let mut app = demo_app();
        let ch = app.selected_channel();
        let gain_addr = ParamAddress::Channel {
            channel: ch,
            param: ChannelParam::Gain,
        };
        let initial_gain = app.read_param_normalized(gain_addr).unwrap();

        // 1. Single Left-Click on a Sculpt RadialHit::Petal focuses petal without jumping value.
        app.apply_pointer_op(PointerOp::OpenRadial {
            target: RadialTarget::MixerChannel { channel: ch },
            anchor_x: 420.0,
            anchor_y: 360.0,
        })
        .unwrap();
        let frame = snapshot_frame(&app);
        let theme = Theme::from_id(frame.chrome.theme);
        let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
        let petal0 = dl
            .hits()
            .find_target(HitTarget::Radial(RadialHit::Petal(0)))
            .expect("RadialHit::Petal(0) hit target");
        let mut ctrl = PointerController::new();
        dispatch_pointer_gesture_on_frame(
            &mut ctrl,
            SyntheticPointerGesture::Click {
                x: petal0.bounds.x + petal0.bounds.w * 0.92,
                y: petal0.bounds.y + petal0.bounds.h * 0.5,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            1440.0,
            900.0,
            1.0,
        );
        assert!(
            (app.read_param_normalized(gain_addr).unwrap() - initial_gain).abs() < 1e-5,
            "single Left-Click on a Sculpt petal must select petal without jumping parameter value"
        );

        // 2. Pinch & Ctrl+Wheel are blocked while an overlay is open, and closing the overlay never renders stale Overlay hover halo on Base.
        let zoom_before = app.arrange_ui().zoom;
        ctrl.handle_event(
            PointerEvent::Pinch {
                x: 400.0,
                y: 300.0,
                delta: 0.4,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            dl.hits(),
        );
        assert!((app.arrange_ui().zoom - zoom_before).abs() < 1e-6);

        app.press_keys(["Esc"]).unwrap();
        let base_frame = snapshot_frame(&app);
        let mut base_dl = build_display_list(&base_frame, 1440.0, 900.0, 1.0, &theme);
        ctrl.sync_hover(base_dl.hits());
        ctrl.draw_pointer_overlays(&mut base_dl, &theme);
        assert!(
            !matches!(ctrl.hovered(), Some((HitTarget::Radial(_), _))),
            "sync_hover after Esc must clear stale Radial hover target"
        );

        // 3. Right-click on non-radial ChromeHit::PlayToggle returns radial: None.
        let play_hit = base_dl
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::PlayToggle))
            .unwrap();
        let [px, py] = play_hit.shape.anchor_point();
        let right_res = ctrl.handle_event(
            PointerEvent::ButtonDown {
                x: px,
                y: py,
                button: PointerButtonKind::Right,
                mods: PointerMods::default(),
            },
            &mut app,
            &base_frame,
            base_dl.hits(),
        );
        assert!(right_res.radial.is_none());

        // 4. `Shift+Wheel` remaps 1D vertical wheel delta_y into horizontal Arrange scroll.
        let arrange_hit = base_dl
            .hits()
            .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
            .or_else(|| {
                base_dl
                    .hits()
                    .find_target(HitTarget::Arrange(ArrangeHit::Ruler))
            })
            .unwrap();
        let [ax, ay] = arrange_hit.shape.anchor_point();
        let step0 = app.arrange_ui().step;
        ctrl.handle_event(
            PointerEvent::Wheel {
                x: ax,
                y: ay,
                delta_x: 0.0,
                delta_y: -2.0,
                mods: PointerMods {
                    shift: true,
                    ..PointerMods::default()
                },
            },
            &mut app,
            &base_frame,
            base_dl.hits(),
        );
        assert!(app.arrange_ui().step > step0);

        // 5. PianoRollPitchLayout matches zoomed & scrolled row geometry for pattern_midi_at_y.
        let grid = Rect::new(100.0, 200.0, 400.0, 100.0);
        let layout =
            crate::decks::pattern::PianoRollPitchLayout::new((48, 72), grid, 2.0, Some(60), 2);
        let target_midi = 58;
        let row_center_y = layout.y_for_midi(target_midi) + layout.row_h * 0.5;
        assert_eq!(layout.midi_at_y(row_center_y), target_midi);
    }

    #[test]
    fn marking_menu_ray_flick_sculpt_dwell_scrub_subring_chain_and_sibling_reanchor() {
        let mut app = demo_app();
        app.apply_pointer_op(PointerOp::OpenDeck(DeckKind::Mixer))
            .unwrap();
        let ch0 = ChannelRef::Channel(app.project().mixer.channels[0].id);
        let ch_sibling = ChannelRef::Master;
        let gain0_addr = ParamAddress::Channel {
            channel: ch0,
            param: ChannelParam::Gain,
        };
        let gain0_before = app.read_param_normalized(gain0_addr).unwrap();

        let frame = snapshot_frame(&app);
        let theme = Theme::from_id(frame.chrome.theme);
        let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
        let strip0 = dl
            .hits()
            .find_target(HitTarget::Mixer(MixerHit::Strip(ch0)))
            .expect("MixerHit::Strip(ch0)");
        let strip_sib = dl
            .hits()
            .find_target(HitTarget::Mixer(MixerHit::Strip(ch_sibling)))
            .expect("MixerHit::Strip(Master)");
        let [s0x, s0y] = strip0.shape.anchor_point();
        let [s1x, s1y] = strip_sib.shape.anchor_point();

        let mut ctrl = PointerController::new();
        let t0 = Instant::now();

        // 1. `0ms` Right-Down opens Radial immediately; sliding ray >= 18px upward to petal 0 (Fader Sculpt)
        // and dwelling 150ms latches horizontal scrub in one continuous right-button stroke!
        ctrl.handle_event_at(
            t0,
            PointerEvent::ButtonDown {
                x: s0x,
                y: s0y,
                button: PointerButtonKind::Right,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame,
            dl.hits(),
        );
        assert!(app.radial().is_some());
        let rad_frame = snapshot_frame(&app);
        let rad_dl = build_display_list(&rad_frame, 1440.0, 900.0, 1.0, &theme);

        // Slide straight up by 48px into sector 0 (Fader Sculpt petal).
        ctrl.handle_event_at(
            t0 + Duration::from_millis(10),
            PointerEvent::Move {
                x: s0x,
                y: s0y - 48.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &rad_frame,
            rad_dl.hits(),
        );
        assert!(ctrl.next_right_ray_deadline(&app).is_some());

        // Advance past 150ms dwell -> latches ScrubLatched!
        let latch_time = t0 + Duration::from_millis(170);
        let _ = ctrl.poll_right_ray_dwell(latch_time, &mut app);
        assert_eq!(ctrl.next_right_ray_deadline(&app), None);

        // Drag horizontally +72px while still holding Right button -> scrubs Fader gain smoothly!
        ctrl.handle_event_at(
            latch_time + Duration::from_millis(16),
            PointerEvent::Move {
                x: s0x + 72.0,
                y: s0y - 48.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &rad_frame,
            rad_dl.hits(),
        );
        ctrl.handle_event_at(
            latch_time + Duration::from_millis(32),
            PointerEvent::ButtonUp {
                x: s0x + 72.0,
                y: s0y - 48.0,
                button: PointerButtonKind::Right,
                mods: PointerMods::default(),
            },
            &mut app,
            &rad_frame,
            rad_dl.hits(),
        );
        assert!(
            app.read_param_normalized(gain0_addr).unwrap() > gain0_before + 0.15,
            "1-stroke Right-Hold dwell + horizontal slide must scrub Fader gain"
        );
        // Single Undo reverts the entire right-hold scrub!
        app.apply(Action::Undo).unwrap();
        assert!((app.read_param_normalized(gain0_addr).unwrap() - gain0_before).abs() < 1e-4);

        // 2. While the radial is open on ch0, single Left-Click on uncovered sibling strip ch1
        // re-anchors the open radial directly to ch1 without requiring Esc first!
        let open_frame = snapshot_frame(&app);
        let open_dl = build_display_list(&open_frame, 1440.0, 900.0, 1.0, &theme);
        let reanchor_res = ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Click {
                x: s1x,
                y: s1y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &open_frame,
            open_dl.hits(),
        );
        assert!(
            app.radial().is_some(),
            "radial must remain open and re-anchor to sibling strip"
        );
        assert_eq!(app.selected_channel(), ch_sibling);
        assert!(reanchor_res.radial.is_some());

        // 3. Single Left-Click on non-sibling empty Chrome (top bar) closes the radial cleanly.
        let ch1_frame = snapshot_frame(&app);
        let ch1_dl = build_display_list(&ch1_frame, 1440.0, 900.0, 1.0, &theme);
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Click {
                x: 8.0,
                y: 8.0,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &ch1_frame,
            ch1_dl.hits(),
        );
        assert!(
            app.radial().is_none(),
            "clicking empty chrome backdrop must close radial"
        );
    }
}
