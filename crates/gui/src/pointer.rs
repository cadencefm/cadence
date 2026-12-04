//! Authoritative immediate-mode mouse & trackpad state machine (`PointerController`)
//! and live gesture overlay renderer consumed identically by `winit` window/device
//! events and `--ctl pointer` / `cadence_pointer` requests against [`HitMap`].

use crate::canvas::lenses::{
    full_stage_dsp_plot_rect, lens_stage_rect, master_soundstage_field_rect,
};
use crate::canvas::starfield::StarfieldTransform;
use crate::display::{DisplayList, QuadStyle, Rect};
use crate::hit::{HitMap, HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::Theme;
use crate::widgets::jam_hud::JAM_HUD_H;
use crate::widgets::sheet::{
    CONFIRM_HIT_SAVE_AND_CONTINUE, SHEET_HIT_AUDITION_TOGGLE, SHEET_HIT_CARD, SHEET_HIT_CLOSE,
    SHEET_HIT_FILTER_ROW, SHEET_HIT_FORM_ROW, SHEET_HIT_SCOPE_TAB, SHEET_HIT_SEARCH, SHEET_HIT_TAB,
};
use cadence_app::keys::{CompassDir, KeyCode, KeyEvent, KeyModifiers};
use cadence_app::starfield::CAM_ZOOM_STEP_FACTOR;
use cadence_app::view::prelude::{
    BusRole, ClusterEndpoint, NodeId, SampleLoopMode, WorkspaceMode, LENS_HANDLE_2D_POINT,
    LENS_HANDLE_BUS_CORE, LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_STRIP, LENS_HANDLE_FADER,
    LENS_HANDLE_LOOP_REGION, LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_PARAM_ROW, LENS_HANDLE_SEND_BAR,
    LENS_HANDLE_SLICE,
};
use cadence_app::view::{
    AudioTelemetry, ComposeContinuationView, DspPlotView, LensBodyView, PhraseBloomLensView,
    SheetBodyView, SoundstageMacroLensView, WaveformSliceLensView, WorkspaceView,
};
use cadence_app::{
    App, AppOutcome, ContextRadialTarget, LensPointerOp, PetalRole, RadialActivateResult,
    RadialEffect,
};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};
use winit::keyboard::ModifiersState;

/// Maximum elapsed time between two left-clicks to register a double-click (`320 ms`).
pub const DOUBLE_CLICK_MAX_DURATION: Duration = Duration::from_millis(320);
/// Maximum cursor travel between two left-clicks to register a double-click (`6.0 px`).
pub const DOUBLE_CLICK_MAX_DIST_PX: f32 = 6.0;
/// Minimum cursor travel before a left press promotes into an active drag (`3.0 px`).
pub const DRAG_START_SLOP_PX: f32 = 3.0;
/// Minimum right-hold drag travel before rendering the Marking-Menu Flick ray & ring (`6.0 px`).
pub const FLICK_RAY_MIN_DIST_PX: f32 = 6.0;
/// Radial distance threshold activating Marking-Menu Flick selection & sub-ring traversal (`38.0 px`).
pub const MARKING_FLICK_THRESHOLD_PX: f32 = 38.0;
/// Magnetic port/card snap radius for drag-to-patch wire authoring (`18.0 px`).
pub const MAGNETIC_PORT_SNAP_RADIUS_PX: f32 = 18.0;
/// Fine-precision drag multiplier when `Shift` is held (`0.2×`).
pub const FINE_PRECISION_SCALE: f32 = 0.2;
/// Full-scale vertical 1D fader/knob travel in logical pixels (`180.0 px`).
pub const FADER_VERTICAL_SENSITIVITY_PX: f32 = 180.0;
/// Full-scale radial parameter petal drag travel in logical pixels (`160.0 px`).
pub const RADIAL_SCULPT_SCRUB_PX: f32 = 160.0;
/// Logical pixel scroll divisor translating trackpad `PixelDelta` into discrete wheel lines.
pub const WHEEL_PIXEL_PER_LINE: f32 = 36.0;
/// Maximum wheel step clamp per event (`±6.0` steps).
pub const MAX_WHEEL_STEPS: f32 = 6.0;
/// Minimum pointer-driven Starfield camera zoom (`0.35×`).
pub const POINTER_CAM_ZOOM_MIN: f32 = 0.35;
/// Maximum pointer-driven Starfield camera zoom (`1.75×`).
pub const POINTER_CAM_ZOOM_MAX: f32 = 1.75;
/// Number of intermediate steps synthesized for atomic `SyntheticPointerGesture::Drag` requests.
const SYNTHETIC_DRAG_SUBSTEPS: usize = 4;
/// Dash count for the `38 px` Marking-Menu Flick threshold ring.
const FLICK_RING_DASH_COUNT: usize = 32;
/// Dash duty cycle for the `38 px` Marking-Menu Flick threshold ring.
const FLICK_RING_DASH_DUTY: f32 = 0.54;
/// Polyline sample count for the live quadratic Bezier drag-to-patch cord preview.
const PATCH_CORD_BEZIER_STEPS: usize = 24;
/// Lens header height matching `canvas/lenses.rs`.
const LENS_HEADER_H_PX: f32 = 44.0;
/// Lens body padding matching `canvas/lenses.rs`.
const LENS_BODY_PAD_PX: f32 = 14.0;
/// PhraseBloom toolbar height matching `canvas/lenses.rs`.
const PHRASE_TOOLBAR_H_PX: f32 = 28.0;
/// PhraseBloom left pitch gutter width matching `canvas/lenses.rs`.
const PHRASE_GUTTER_W_PX: f32 = 54.0;
/// PhraseBloom top ghost rail height matching `canvas/lenses.rs`.
const PHRASE_GHOST_RAIL_H_PX: f32 = 16.0;
/// PhraseBloom velocity lane height fraction matching `canvas/lenses.rs`.
const PHRASE_VEL_LANE_FRAC: f32 = 0.21;
/// PhraseBloom visible semitone span matching `canvas/lenses.rs`.
const PHRASE_VISIBLE_SEMITONES: usize = 20;
/// PhraseBloom right-edge note gate resize handle width (`8.0 px`).
const PHRASE_GATE_HANDLE_W_PX: f32 = 8.0;
/// Compose continuation radial orbit radius at `1.0×` UI scale (`96.0 px`).
const COMPOSE_RADIAL_RADIUS_PX: f32 = 96.0;
/// Compose continuation petal hit half-width (`46.0 px`).
const COMPOSE_PETAL_HALF_W_PX: f32 = 46.0;
/// Compose continuation petal hit half-height (`18.0 px`).
const COMPOSE_PETAL_HALF_H_PX: f32 = 18.0;
/// WaveformSlice toolbar + minimap + ruler top chrome height (`30 + 38 + 20 = 88 px`).
const WAVEFORM_TOP_CHROME_H_PX: f32 = 88.0;
/// WaveformSlice boundary grab tolerance (`10.0 px`).
const WAVEFORM_MARKER_GRAB_TOL_PX: f32 = 10.0;
/// Parameter row 1D drag pixels per discrete nudge step (`7.0 px`).
const PARAM_ROW_PIXELS_PER_STEP: f32 = 7.0;

/// Mouse button normalized across `winit` and `--ctl pointer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButtonKind {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

/// Keyboard modifier flags normalized across `winit` and `--ctl pointer`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerMods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl PointerMods {
    #[inline]
    pub fn from_winit(mods: ModifiersState) -> Self {
        Self {
            shift: mods.shift_key(),
            ctrl: mods.control_key(),
            alt: mods.alt_key(),
            meta: mods.super_key(),
        }
    }

    #[inline]
    pub fn precision_scale(self) -> f32 {
        if self.shift {
            FINE_PRECISION_SCALE
        } else {
            1.0
        }
    }
}

/// Atomic pointer gesture command executed identically in headless & live `--ctl pointer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SyntheticPointerGesture {
    Move {
        pos: [f32; 2],
        mods: PointerMods,
    },
    Down {
        pos: [f32; 2],
        button: PointerButtonKind,
        mods: PointerMods,
    },
    Up {
        pos: [f32; 2],
        button: PointerButtonKind,
        mods: PointerMods,
    },
    Click {
        pos: [f32; 2],
        button: PointerButtonKind,
        mods: PointerMods,
    },
    DblClick {
        pos: [f32; 2],
        button: PointerButtonKind,
        mods: PointerMods,
    },
    Drag {
        from: [f32; 2],
        to: [f32; 2],
        button: PointerButtonKind,
        mods: PointerMods,
    },
    Wheel {
        pos: [f32; 2],
        delta_y: f32,
        mods: PointerMods,
    },
    Back,
    Forward,
}

/// Structured outcome of a pointer event or synthetic gesture.
#[derive(Clone, Debug)]
pub struct PointerDispatchResult {
    pub outcome: AppOutcome,
    pub handled: bool,
    pub mutated: bool,
    pub redraw: bool,
    pub effect: &'static str,
    pub target: Option<HitTarget>,
    /// `Some(true)` to engage 1D cursor grab/lock, `Some(false)` to release cursor grab.
    pub cursor_grab_change: Option<bool>,
}

impl PointerDispatchResult {
    fn empty(app: &App, effect: &'static str, target: Option<HitTarget>) -> Self {
        Self {
            outcome: AppOutcome {
                revision: app.revision(),
                dirty: app.dirty(),
                ..AppOutcome::default()
            },
            handled: false,
            mutated: false,
            redraw: false,
            effect,
            target,
            cursor_grab_change: None,
        }
    }

    fn merge_from(&mut self, next: Self) {
        self.outcome.merge(next.outcome);
        self.handled |= next.handled;
        self.mutated |= next.mutated;
        self.redraw |= next.redraw;
        let next_is_generic_up = next.effect == "up";
        if (next.handled && (!next_is_generic_up || matches!(self.effect, "noop" | "down")))
            || self.effect == "noop"
        {
            self.effect = next.effect;
        }
        if next.target.is_some() {
            self.target = next.target;
        }
        if next.cursor_grab_change.is_some() {
            self.cursor_grab_change = next.cursor_grab_change;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct LastClickRecord {
    time: Instant,
    pos: [f32; 2],
    target: Option<HitTarget>,
}

#[derive(Clone, Copy, Debug)]
struct MarkingFlickSession {
    initial_origin: [f32; 2],
    flick_origin: [f32; 2],
    cursor_pos: [f32; 2],
    max_dist_from_initial: f32,
    crossed_in_ring: bool,
    subrings_entered: usize,
    highlighted_petal: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
struct PatchCordSession {
    source_node: NodeId,
    source_is_output: bool,
    source_pos: [f32; 2],
    cursor_pos: [f32; 2],
    snap_target: Option<(NodeId, [f32; 2])>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PhraseDragKind {
    Move2d {
        init_start_tick: u32,
        init_midi: u8,
        row_h: f32,
        grid_w: f32,
        total_ticks: u32,
        grid_ticks: u32,
    },
    GateRight {
        init_dur_tick: u32,
        grid_w: f32,
        total_ticks: u32,
        grid_ticks: u32,
    },
    Velocity {
        cur_vel: f32,
        lane_h: f32,
    },
}

#[derive(Clone, Copy, Debug)]
enum ContinuousDragKind {
    MapPan,
    RadialSculpt {
        petal_idx: usize,
    },
    SoundstageOrb {
        strip_index: Option<usize>,
        cur_pan_norm: f32,
        cur_gain_norm: f32,
        field_w: f32,
        field_h: f32,
    },
    BusFader {
        kind: u16,
        index: u32,
        cur_norm: f32,
        horizontal_span: Option<f32>,
    },
    Dsp2d {
        handle_index: usize,
        cur_x_norm: f32,
        cur_y_norm: f32,
        plot_w: f32,
        plot_h: f32,
    },
    CurveBreakpoint {
        point_index: usize,
        cur_step_norm: f32,
        cur_val_norm: f32,
        plot_w: f32,
        plot_h: f32,
    },
    SamplerMarker {
        slice_index: Option<usize>,
        is_end: bool,
        is_loop: bool,
        wave_rect: Rect,
        view_start: usize,
        view_end: usize,
    },
    PhraseNote {
        span_index: usize,
        origin_pos: [f32; 2],
        mode: PhraseDragKind,
    },
    ParamRow {
        accum_px: f32,
    },
}

#[derive(Clone, Copy, Debug)]
struct ContinuousDragSession {
    origin_pos: [f32; 2],
    last_pos: [f32; 2],
    started_gesture: bool,
    wants_1d_lock: bool,
    initial_target: Option<HitTarget>,
    kind: ContinuousDragKind,
}

#[derive(Clone, Copy, Debug)]
enum ActivePointerSession {
    MarkingFlick(MarkingFlickSession),
    PatchCord(PatchCordSession),
    ContinuousDrag(ContinuousDragSession),
}

/// Pure, deterministic pointer & trackpad controller shared across `winit` and `--ctl pointer`.
#[derive(Clone, Debug, Default)]
pub struct PointerController {
    cursor_pos: [f32; 2],
    last_click: Option<LastClickRecord>,
    active: Option<ActivePointerSession>,
    cursor_locked: bool,
    /// Screen-space override anchor for Wire / EmptySky right-click radials in Map mode.
    radial_screen_override: Option<[f32; 2]>,
}

impl PointerController {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub const fn cursor_pos(&self) -> [f32; 2] {
        self.cursor_pos
    }

    #[inline]
    pub const fn is_cursor_locked(&self) -> bool {
        self.cursor_locked
    }

    #[inline]
    pub fn set_cursor_locked(&mut self, locked: bool) {
        self.cursor_locked = locked;
    }

    /// Optional screen-space radial anchor override for Wire / EmptySky context radials.
    #[inline]
    pub const fn radial_screen_override(&self) -> Option<[f32; 2]> {
        self.radial_screen_override
    }

    /// Clear transient radial anchor overrides and orphaned flick sessions once the Radial Halo closes.
    #[inline]
    pub fn sync_modal_state(&mut self, radial_open: bool) {
        if !radial_open {
            self.radial_screen_override = None;
            if matches!(self.active, Some(ActivePointerSession::MarkingFlick(_))) {
                self.active = None;
            }
        }
    }

    /// True when an active Marking-Menu Flick (`dist > 6 px`) or Magnetic Patch Cord drag
    /// requires rendering an overlay on [`DisplayList`]'s `Overlay` layer.
    pub fn has_visual_overlay(&self) -> bool {
        match self.active {
            Some(ActivePointerSession::MarkingFlick(s)) => {
                let d = (s.cursor_pos[0] - s.flick_origin[0])
                    .hypot(s.cursor_pos[1] - s.flick_origin[1]);
                d > FLICK_RAY_MIN_DIST_PX || s.subrings_entered > 0
            }
            Some(ActivePointerSession::PatchCord(_)) => true,
            _ => false,
        }
    }

    /// Cancel any in-flight drag or cursor lock cleanly (e.g. on window focus loss).
    pub fn cancel_active_gesture(&mut self, app: &mut App) -> bool {
        let mut released_grab = false;
        if let Some(ActivePointerSession::ContinuousDrag(drag)) = self.active.take() {
            if drag.started_gesture {
                app.end_continuous_gesture();
            }
            if drag.wants_1d_lock {
                released_grab = true;
            }
        }
        if self.cursor_locked {
            self.cursor_locked = false;
            released_grab = true;
        }
        released_grab
    }

    /// Render active Marking-Menu Flick threshold/ray or Magnetic Patch Cord preview onto `Overlay`.
    pub fn draw_overlays(&self, dl: &mut DisplayList, viewport: Rect, theme: &Theme) {
        if viewport.is_empty() {
            return;
        }
        match self.active {
            Some(ActivePointerSession::MarkingFlick(s)) => {
                let dx = s.cursor_pos[0] - s.flick_origin[0];
                let dy = s.cursor_pos[1] - s.flick_origin[1];
                let dist = dx.hypot(dy);
                if dist <= FLICK_RAY_MIN_DIST_PX && s.subrings_entered == 0 {
                    return;
                }
                dl.with_clip(viewport, |dl| {
                    let armed = dist >= MARKING_FLICK_THRESHOLD_PX;
                    let ring_col = if armed {
                        theme.accent.playhead.with_alpha(0.78)
                    } else {
                        theme.text.secondary.with_alpha(0.46)
                    };
                    let step = TAU / FLICK_RING_DASH_COUNT as f32;
                    let arc = step * FLICK_RING_DASH_DUTY;
                    for i in 0..FLICK_RING_DASH_COUNT {
                        let a0 = -FRAC_PI_2 + i as f32 * step;
                        let a1 = a0 + arc * 0.5;
                        let a2 = a0 + arc;
                        let pts = [
                            (
                                s.flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a0.cos(),
                                s.flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a0.sin(),
                            ),
                            (
                                s.flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a1.cos(),
                                s.flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a1.sin(),
                            ),
                            (
                                s.flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a2.cos(),
                                s.flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a2.sin(),
                            ),
                        ];
                        dl.polyline(&pts, 1.35, ring_col, 0.0, None);
                    }

                    // Origin anchor dot + glowing emerald ray to cursor.
                    let ray_col = theme.accent.playhead;
                    dl.rounded(
                        Rect::new(s.flick_origin[0] - 3.2, s.flick_origin[1] - 3.2, 6.4, 6.4),
                        ray_col.with_alpha(0.90),
                        3.2,
                    );
                    if dist > 1.5 {
                        let seg = [
                            (s.flick_origin[0], s.flick_origin[1]),
                            (s.cursor_pos[0], s.cursor_pos[1]),
                        ];
                        dl.polyline(&seg, 4.8, ray_col.with_alpha(0.22), 0.0, None);
                        dl.polyline(
                            &seg,
                            2.0,
                            ray_col.with_alpha(0.95),
                            theme.glow.playhead * 0.55,
                            None,
                        );
                    }
                    if armed {
                        let glow_r = 12.0;
                        dl.quad(
                            Rect::new(
                                s.cursor_pos[0] - glow_r,
                                s.cursor_pos[1] - glow_r,
                                glow_r * 2.0,
                                glow_r * 2.0,
                            ),
                            QuadStyle::radial_glow(ray_col.with_alpha(0.42), glow_r, 0.25),
                        );
                    }
                    dl.rounded(
                        Rect::new(s.cursor_pos[0] - 4.0, s.cursor_pos[1] - 4.0, 8.0, 8.0),
                        ray_col,
                        4.0,
                    );
                });
            }
            Some(ActivePointerSession::PatchCord(cord)) => {
                dl.with_clip(viewport, |dl| {
                    let end_pos = cord.snap_target.map_or(cord.cursor_pos, |(_, pt)| pt);
                    let snapped = cord.snap_target.is_some();
                    let col = if snapped {
                        theme.accent.playhead
                    } else {
                        theme.accent.routing
                    };

                    // Magnetic `+18 px` snap halo around snapped target jack.
                    if let Some((_, snap_pt)) = cord.snap_target {
                        let r = MAGNETIC_PORT_SNAP_RADIUS_PX;
                        dl.quad(
                            Rect::new(snap_pt[0] - r, snap_pt[1] - r, r * 2.0, r * 2.0),
                            QuadStyle::radial_glow(col.with_alpha(0.42), r, 0.28),
                        );
                        let ring_r = 8.5;
                        let mut ring_pts = Vec::with_capacity(25);
                        for i in 0..=24 {
                            let a = (i as f32 / 24.0) * TAU;
                            ring_pts.push((
                                snap_pt[0] + ring_r * a.cos(),
                                snap_pt[1] + ring_r * a.sin(),
                            ));
                        }
                        dl.polyline(&ring_pts, 1.6, col.with_alpha(0.95), 0.0, None);
                    }

                    // Glowing quadratic Bezier patch cord from source jack to cursor/snap point.
                    let p0 = cord.source_pos;
                    let p2 = end_pos;
                    let span = (p2[0] - p0[0]).hypot(p2[1] - p0[1]);
                    let bow = (span * 0.18).clamp(12.0, 56.0);
                    let p1 = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5 - bow];
                    let mut pts = Vec::with_capacity(PATCH_CORD_BEZIER_STEPS + 1);
                    for i in 0..=PATCH_CORD_BEZIER_STEPS {
                        let t = i as f32 / PATCH_CORD_BEZIER_STEPS as f32;
                        let u = 1.0 - t;
                        pts.push((
                            u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
                            u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
                        ));
                    }
                    dl.polyline(&pts, 5.2, col.with_alpha(0.24), 0.0, None);
                    dl.polyline(
                        &pts,
                        2.2,
                        col.with_alpha(0.96),
                        theme.glow.playhead * 0.55,
                        None,
                    );
                    dl.rounded(Rect::new(p0[0] - 4.0, p0[1] - 4.0, 8.0, 8.0), col, 4.0);
                    dl.rounded(
                        Rect::new(p2[0] - 4.2, p2[1] - 4.2, 8.4, 8.4),
                        theme.text.primary.mix(col, 0.55),
                        4.2,
                    );
                });
            }
            _ => {}
        }
    }

    /// Handle cursor motion at logical coordinates `pos`.
    pub fn on_cursor_moved(
        &mut self,
        pos: [f32; 2],
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) -> PointerDispatchResult {
        if !pos[0].is_finite() || !pos[1].is_finite() {
            return PointerDispatchResult::empty(app, "noop", None);
        }
        self.cursor_pos = pos;
        if self.cursor_locked {
            return PointerDispatchResult::empty(app, "noop", None);
        }

        if self.active.is_some() {
            return self.step_active_drag(pos, None, mods, app, view, hits, viewport);
        }

        // Hover tracking across Starfield Bezier wires and Arrangement Ribbon passes.
        let top_hit = hits.hit_test(pos[0], pos[1]);
        let next_wire = match top_hit {
            Some(HitTarget::Wire(raw_id)) => view
                .starfield
                .wires
                .iter()
                .find(|w| w.wire_id.get() == raw_id)
                .map(|w| w.wire_id),
            _ => None,
        };
        let next_ribbon = match top_hit {
            Some(HitTarget::RibbonStage(idx)) => Some(idx),
            _ => None,
        };
        let prev_wire = app.starfield().hovered_wire;
        let prev_ribbon = app.starfield().hovered_ribbon_span;
        app.set_hovered_wire(next_wire);
        app.set_hovered_ribbon_span(next_ribbon);

        let hover_changed = prev_wire != next_wire || prev_ribbon != next_ribbon;
        let effect = if next_wire.is_some() {
            "hover_wire"
        } else if next_ribbon.is_some() {
            "hover_ribbon"
        } else {
            "move"
        };
        PointerDispatchResult {
            outcome: AppOutcome {
                revision: app.revision(),
                dirty: app.dirty(),
                ..AppOutcome::default()
            },
            handled: true,
            mutated: hover_changed,
            redraw: hover_changed,
            effect,
            target: top_hit,
            cursor_grab_change: None,
        }
    }

    /// Handle relative `(dx, dy)` mouse motion while `CursorGrabMode::Locked` is active on a 1D scrub.
    pub fn on_locked_motion(
        &mut self,
        delta: (f64, f64),
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) -> PointerDispatchResult {
        if !self.cursor_locked || self.active.is_none() {
            return PointerDispatchResult::empty(app, "noop", None);
        }
        let dx = delta.0 as f32;
        let dy = delta.1 as f32;
        if !dx.is_finite() || !dy.is_finite() || (dx.abs() < 1e-4 && dy.abs() < 1e-4) {
            return PointerDispatchResult::empty(app, "noop", None);
        }
        self.step_active_drag(
            self.cursor_pos,
            Some([dx, dy]),
            mods,
            app,
            view,
            hits,
            viewport,
        )
    }

    /// Handle mouse button press or release at the current `cursor_pos`.
    #[allow(clippy::too_many_arguments)]
    pub fn on_mouse_button(
        &mut self,
        button: PointerButtonKind,
        pressed: bool,
        now: Instant,
        force_double_click: Option<bool>,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) -> PointerDispatchResult {
        if matches!(button, PointerButtonKind::Back | PointerButtonKind::Forward) {
            if !pressed {
                return PointerDispatchResult::empty(app, "up", None);
            }
            return self.handle_nav_button(button == PointerButtonKind::Back, app);
        }

        if pressed {
            self.handle_button_down(
                button,
                now,
                force_double_click,
                mods,
                app,
                view,
                hits,
                viewport,
            )
        } else {
            self.handle_button_up(button, app, hits)
        }
    }

    /// Handle scroll wheel (`delta_x`, `delta_y` in line units; `> 0` = scroll up / zoom in).
    #[allow(clippy::too_many_arguments)]
    pub fn on_mouse_wheel(
        &mut self,
        delta_x: f32,
        delta_y: f32,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) -> PointerDispatchResult {
        let pos = self.cursor_pos;
        let top_hit = hits.hit_test(pos[0], pos[1]);
        let dy = delta_y.clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS);
        let dx = delta_x.clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS);
        if dy.abs() <= f32::EPSILON && dx.abs() <= f32::EPSILON {
            return PointerDispatchResult::empty(app, "noop", top_hit);
        }

        // 1. Over a Radial Halo petal or modal backdrop: scrub continuous/discrete parameter petal.
        let radial_wheel_idx = match top_hit {
            Some(HitTarget::RadialPetal(idx)) if app.radial().is_some() => Some(idx),
            Some(HitTarget::ModalBackdrop) => app.radial().and_then(|rad| {
                matches!(
                    rad.petals.get(rad.selected).map(|p| &p.role),
                    Some(PetalRole::Sculpt { .. })
                )
                .then_some(rad.selected)
            }),
            _ => None,
        };
        if let Some(sel_idx) = radial_wheel_idx {
            let delta_norm = dy * 0.04;
            let out = app.pointer_scrub_radial_petal(sel_idx, delta_norm, mods.shift);
            return PointerDispatchResult {
                outcome: out,
                handled: true,
                mutated: true,
                redraw: true,
                effect: "scrub_radial_petal",
                target: top_hit,
                cursor_grab_change: None,
            };
        }

        // 2. Over an open Sheet modal: scroll rows cleanly.
        if app.sheet().is_some() {
            let steps = dy.abs().round().clamp(1.0, 4.0) as usize;
            let code = if dy > 0.0 { KeyCode::Up } else { KeyCode::Down };
            let mut combined = AppOutcome {
                revision: app.revision(),
                dirty: app.dirty(),
                ..AppOutcome::default()
            };
            for _ in 0..steps {
                combined.merge(app.handle_key(KeyEvent::new(code, KeyModifiers::NONE)));
            }
            return PointerDispatchResult {
                outcome: combined,
                handled: true,
                mutated: true,
                redraw: true,
                effect: "scroll_sheet",
                target: top_hit,
                cursor_grab_change: None,
            };
        }

        // 3. Modal backdrop firewall when Confirm/Radial is open.
        if app.confirm().is_some() || app.radial().is_some() {
            return PointerDispatchResult::empty(app, "noop", top_hit);
        }

        // 4. Inside an active Option A Lens: route Soundstage Width & Waveform Zoom/Pan,
        //    and firewall background Map camera zoom!
        if app.workspace_mode() == WorkspaceMode::Lens {
            if let Some(lens) = &view.lens {
                match &lens.body {
                    LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
                        role,
                        bus_strips,
                        ..
                    }) => {
                        let strip_index = match top_hit {
                            Some(HitTarget::LensHandle {
                                kind: LENS_HANDLE_2D_POINT | LENS_HANDLE_BUS_STRIP,
                                index,
                            }) if *role == BusRole::Master => Some(index as usize),
                            _ if *role == BusRole::Master => {
                                bus_strips.iter().position(|s| s.selected)
                            }
                            _ => None,
                        };
                        let steps = if dy > 0.0 {
                            dy.ceil() as i32
                        } else {
                            dy.floor() as i32
                        };
                        if steps != 0 {
                            let out =
                                app.pointer_lens_action(LensPointerOp::SoundstageWidthWheel {
                                    strip_index,
                                    delta_steps: steps,
                                });
                            return PointerDispatchResult {
                                outcome: out,
                                handled: true,
                                mutated: true,
                                redraw: true,
                                effect: "wheel_soundstage_width",
                                target: top_hit,
                                cursor_grab_change: None,
                            };
                        }
                    }
                    LensBodyView::WaveformSlice(wv) => {
                        let out =
                            self.wheel_waveform_slice(pos, dx, dy, mods, app, view, wv, viewport);
                        return PointerDispatchResult {
                            outcome: out,
                            handled: true,
                            mutated: true,
                            redraw: true,
                            effect: "wheel_sampler_viewport",
                            target: top_hit,
                            cursor_grab_change: None,
                        };
                    }
                    _ => {}
                }
            }
            return PointerDispatchResult::empty(app, "lens_firewalled", top_hit);
        }

        // 5. Map mode: cursor-anchored continuous zoom (`0.35×..1.75×`) keeping world point stationary!
        let factor = CAM_ZOOM_STEP_FACTOR.powf(dy);
        self.zoom_map_at_cursor(pos, factor, app, view, hits, viewport, top_hit)
    }

    /// Handle macOS/trackpad two-finger pinch magnification (`delta > 0` = zoom in).
    pub fn on_pinch_gesture(
        &mut self,
        delta: f64,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) -> PointerDispatchResult {
        if !delta.is_finite() || delta.abs() <= 1e-5 {
            return PointerDispatchResult::empty(app, "noop", None);
        }
        let pos = self.cursor_pos;
        let top_hit = hits.hit_test(pos[0], pos[1]);
        if app.modals().is_open() {
            return PointerDispatchResult::empty(app, "noop", top_hit);
        }
        if app.workspace_mode() == WorkspaceMode::Lens {
            if let Some(lens) = &view.lens {
                if let LensBodyView::WaveformSlice(wv) = &lens.body {
                    let zoom_dir = if delta > 0.0 { 1.0 } else { -1.0 };
                    let out = self.wheel_waveform_slice(
                        pos,
                        0.0,
                        zoom_dir,
                        PointerMods::default(),
                        app,
                        view,
                        wv,
                        viewport,
                    );
                    return PointerDispatchResult {
                        outcome: out,
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: "wheel_sampler_viewport",
                        target: top_hit,
                        cursor_grab_change: None,
                    };
                }
            }
            return PointerDispatchResult::empty(app, "lens_firewalled", top_hit);
        }
        let factor = (1.0 + delta as f32).clamp(0.5, 2.0);
        self.zoom_map_at_cursor(pos, factor, app, view, hits, viewport, top_hit)
    }

    /// Execute a complete [`SyntheticPointerGesture`] (`Move`, `Down`, `Up`, `Click`, `DblClick`,
    /// `Drag`, `Wheel`, `Back`, `Forward`) against a freshly populated `DisplayList` + `HitMap`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_gesture(
        &mut self,
        gesture: SyntheticPointerGesture,
        app: &mut App,
        telemetry: &AudioTelemetry,
        dl: &mut DisplayList,
        logical_w: f32,
        logical_h: f32,
        scale: f32,
    ) -> PointerDispatchResult {
        let refresh = |app_ref: &App, dl_mut: &mut DisplayList, ptr: &Self| {
            let vw = app_ref.workspace_view(telemetry);
            let theme = Theme::from_id(vw.theme);
            crate::populate_display_list_with_pointer(
                dl_mut,
                &vw,
                logical_w,
                logical_h,
                scale,
                &theme,
                None,
                Some(ptr),
            );
            vw
        };

        self.sync_modal_state(app.radial().is_some());
        let mut view = refresh(app, dl, self);
        let vp = dl.viewport;
        let now = Instant::now();

        match gesture {
            SyntheticPointerGesture::Back => self.handle_nav_button(true, app),
            SyntheticPointerGesture::Forward => self.handle_nav_button(false, app),
            SyntheticPointerGesture::Move { pos, mods } => {
                self.on_cursor_moved(pos, mods, app, &view, &dl.hits, vp)
            }
            SyntheticPointerGesture::Down { pos, button, mods } => {
                self.cursor_pos = pos;
                self.last_click = None;
                self.on_mouse_button(
                    button,
                    true,
                    now,
                    Some(false),
                    mods,
                    app,
                    &view,
                    &dl.hits,
                    vp,
                )
            }
            SyntheticPointerGesture::Up { pos, button, mods } => {
                let mut combined = self.on_cursor_moved(pos, mods, app, &view, &dl.hits, vp);
                if combined.mutated {
                    self.sync_modal_state(app.radial().is_some());
                    view = refresh(app, dl, self);
                }
                let up_res =
                    self.on_mouse_button(button, false, now, None, mods, app, &view, &dl.hits, vp);
                combined.merge_from(up_res);
                combined
            }
            SyntheticPointerGesture::Click { pos, button, mods } => {
                self.cursor_pos = pos;
                self.last_click = None;
                let mut res = self.on_mouse_button(
                    button,
                    true,
                    now,
                    Some(false),
                    mods,
                    app,
                    &view,
                    &dl.hits,
                    vp,
                );
                if res.mutated {
                    self.sync_modal_state(app.radial().is_some());
                    view = refresh(app, dl, self);
                }
                let up = self.on_mouse_button(
                    button,
                    false,
                    now,
                    Some(false),
                    mods,
                    app,
                    &view,
                    &dl.hits,
                    vp,
                );
                res.merge_from(up);
                self.last_click = None;
                res
            }
            SyntheticPointerGesture::DblClick { pos, button, mods } => {
                self.cursor_pos = pos;
                self.last_click = None;
                let mut res = self.on_mouse_button(
                    button,
                    true,
                    now,
                    Some(true),
                    mods,
                    app,
                    &view,
                    &dl.hits,
                    vp,
                );
                if res.mutated {
                    self.sync_modal_state(app.radial().is_some());
                    view = refresh(app, dl, self);
                }
                let up = self.on_mouse_button(
                    button,
                    false,
                    now,
                    Some(true),
                    mods,
                    app,
                    &view,
                    &dl.hits,
                    vp,
                );
                res.merge_from(up);
                self.last_click = None;
                res
            }
            SyntheticPointerGesture::Drag {
                from,
                to,
                button,
                mods,
            } => {
                self.cursor_pos = from;
                self.last_click = None;
                let mut res = self.on_mouse_button(
                    button,
                    true,
                    now,
                    Some(false),
                    mods,
                    app,
                    &view,
                    &dl.hits,
                    vp,
                );
                if res.mutated {
                    self.sync_modal_state(app.radial().is_some());
                    view = refresh(app, dl, self);
                }
                for step in 1..=SYNTHETIC_DRAG_SUBSTEPS {
                    let t = step as f32 / SYNTHETIC_DRAG_SUBSTEPS as f32;
                    let mid = [
                        from[0] + (to[0] - from[0]) * t,
                        from[1] + (to[1] - from[1]) * t,
                    ];
                    let mv = self.on_cursor_moved(mid, mods, app, &view, &dl.hits, vp);
                    let changed = mv.mutated;
                    res.merge_from(mv);
                    if changed {
                        self.sync_modal_state(app.radial().is_some());
                        view = refresh(app, dl, self);
                    }
                }
                let up = self.on_mouse_button(
                    button,
                    false,
                    now,
                    Some(false),
                    mods,
                    app,
                    &view,
                    &dl.hits,
                    vp,
                );
                res.merge_from(up);
                self.last_click = None;
                res
            }
            SyntheticPointerGesture::Wheel { pos, delta_y, mods } => {
                self.cursor_pos = pos;
                self.on_mouse_wheel(0.0, delta_y, mods, app, &view, &dl.hits, vp)
            }
        }
    }

    // =========================================================================
    // Internal State Transitions & Geometry Helpers
    // =========================================================================

    fn handle_nav_button(&mut self, back: bool, app: &mut App) -> PointerDispatchResult {
        if back {
            if app.radial().is_some() && app.pointer_pop_or_close_radial() {
                self.sync_modal_state(app.radial().is_some());
                return PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "pop_radial",
                    target: None,
                    cursor_grab_change: None,
                };
            }
            if app.modals().is_open() {
                app.close_modal();
                self.radial_screen_override = None;
                return PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "close_modal",
                    target: None,
                    cursor_grab_change: None,
                };
            }
            if app.pop_lens() {
                return PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "pop_lens",
                    target: None,
                    cursor_grab_change: None,
                };
            }
            PointerDispatchResult::empty(app, "noop", None)
        } else {
            if let Some(frame) = app.starfield_mut().forward_lens() {
                app.commit_center(frame.node_id);
                let proj = app.project_arc();
                app.lens_mut().on_enter_node(&proj, frame.node_id);
                return PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "forward_lens",
                    target: None,
                    cursor_grab_change: None,
                };
            }
            PointerDispatchResult::empty(app, "noop", None)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_button_down(
        &mut self,
        button: PointerButtonKind,
        now: Instant,
        force_double_click: Option<bool>,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) -> PointerDispatchResult {
        let pos = self.cursor_pos;
        let top_region = hits.hit_region(pos[0], pos[1]);
        let top_hit = top_region.map(|r| r.target);

        match button {
            PointerButtonKind::Middle => {
                if !app.modals().is_open() && app.workspace_mode() == WorkspaceMode::Map {
                    self.ensure_starfield_pan_initialized(app, view, hits, viewport);
                    self.active = Some(ActivePointerSession::ContinuousDrag(
                        ContinuousDragSession {
                            origin_pos: pos,
                            last_pos: pos,
                            started_gesture: true,
                            wants_1d_lock: false,
                            initial_target: top_hit,
                            kind: ContinuousDragKind::MapPan,
                        },
                    ));
                    return PointerDispatchResult {
                        outcome: AppOutcome {
                            revision: app.revision(),
                            dirty: app.dirty(),
                            ..AppOutcome::default()
                        },
                        handled: true,
                        mutated: false,
                        redraw: false,
                        effect: "down",
                        target: top_hit,
                        cursor_grab_change: None,
                    };
                }
                if app.workspace_mode() == WorkspaceMode::Lens {
                    return PointerDispatchResult::empty(app, "lens_firewalled", top_hit);
                }
                PointerDispatchResult::empty(app, "noop", top_hit)
            }
            PointerButtonKind::Right => {
                self.handle_right_down(pos, app, view, hits, viewport, top_hit)
            }
            PointerButtonKind::Left => {
                let is_dbl = force_double_click.unwrap_or_else(|| {
                    self.last_click.is_some_and(|prev| {
                        now.saturating_duration_since(prev.time) <= DOUBLE_CLICK_MAX_DURATION
                            && (pos[0] - prev.pos[0]).hypot(pos[1] - prev.pos[1])
                                <= DOUBLE_CLICK_MAX_DIST_PX
                            && prev.target == top_hit
                    })
                });
                if is_dbl {
                    self.last_click = None;
                } else {
                    self.last_click = Some(LastClickRecord {
                        time: now,
                        pos,
                        target: top_hit,
                    });
                }
                self.handle_left_down(pos, is_dbl, mods, app, view, hits, viewport, top_region)
            }
            PointerButtonKind::Back | PointerButtonKind::Forward => {
                self.handle_nav_button(button == PointerButtonKind::Back, app)
            }
        }
    }

    fn handle_right_down(
        &mut self,
        pos: [f32; 2],
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
        top_hit: Option<HitTarget>,
    ) -> PointerDispatchResult {
        // If a Sheet or Confirm modal is open, right-click closes/pops cleanly.
        if app.confirm().is_some() || app.sheet().is_some() {
            app.close_modal();
            return PointerDispatchResult {
                outcome: AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                },
                handled: true,
                mutated: true,
                redraw: true,
                effect: "close_modal",
                target: top_hit,
                cursor_grab_change: None,
            };
        }

        // If a Radial Halo is already open:
        // - Inside a sub-ring, right-click on backdrop pops back one ring.
        // - At root ring on backdrop, look underneath `ModalBackdrop` so right-clicking
        //   directly onto another node/wire/handle opens its radial in one click!
        let mut effective_hit = top_hit;
        if let Some(rad) = app.radial() {
            if !rad.subring_stack.is_empty() && matches!(top_hit, Some(HitTarget::ModalBackdrop)) {
                app.pointer_pop_or_close_radial();
                self.sync_modal_state(app.radial().is_some());
                return PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "pop_radial",
                    target: top_hit,
                    cursor_grab_change: None,
                };
            }
            if matches!(top_hit, Some(HitTarget::RadialPetal(_))) {
                // Start a Marking-Menu Flick session directly on the already-open radial!
                self.active = Some(ActivePointerSession::MarkingFlick(MarkingFlickSession {
                    initial_origin: pos,
                    flick_origin: pos,
                    cursor_pos: pos,
                    max_dist_from_initial: 0.0,
                    crossed_in_ring: false,
                    subrings_entered: 0,
                    highlighted_petal: None,
                }));
                return PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: false,
                    redraw: true,
                    effect: "open_context_radial",
                    target: top_hit,
                    cursor_grab_change: None,
                };
            }
            let stack = hits.hit_test_all(pos[0], pos[1]);
            effective_hit = stack
                .into_iter()
                .find(|t| !matches!(t, HitTarget::ModalBackdrop | HitTarget::RadialPetal(_)));
            app.close_modal();
            self.radial_screen_override = None;
        }

        let canvas_rect = starfield_canvas_rect(hits, viewport);
        let xform = StarfieldTransform::compute(canvas_rect, &view.starfield);

        let mut override_anchor: Option<[f32; 2]> = None;
        let ctx_target: Option<ContextRadialTarget> = match effective_hit {
            Some(HitTarget::Node(nid)) | Some(HitTarget::Port { node: nid, .. }) => {
                Some(ContextRadialTarget::Node {
                    endpoint: ClusterEndpoint::Node(nid),
                    anchor: pos,
                })
            }
            Some(HitTarget::Wire(raw_id)) => view
                .starfield
                .wires
                .iter()
                .find(|w| w.wire_id.get() == raw_id)
                .map(|w| {
                    override_anchor = Some(pos);
                    ContextRadialTarget::Wire {
                        wire_id: w.wire_id,
                        midpoint: pos,
                    }
                }),
            Some(HitTarget::CornerMoon { quadrant, .. }) => {
                let corner = moon_corner_from_quadrant(quadrant);
                Some(ContextRadialTarget::CornerMoon(corner))
            }
            Some(HitTarget::LensHandle { kind, index }) => {
                Some(ContextRadialTarget::LensHandle { kind, index })
            }
            Some(HitTarget::LensStage) => Some(ContextRadialTarget::Node {
                endpoint: ClusterEndpoint::Node(app.starfield().center_id),
                anchor: pos,
            }),
            Some(HitTarget::EmptySky) => {
                if let Some(folded_ep) = find_folded_group_at(&xform, pos) {
                    Some(ContextRadialTarget::Node {
                        endpoint: folded_ep,
                        anchor: pos,
                    })
                } else {
                    let [hcx, hcy] = xform.hero_screen_center;
                    let dx = pos[0] - hcx;
                    let dy = pos[1] - hcy;
                    let dir = if dx.abs() >= dy.abs() {
                        if dx < 0.0 {
                            CompassDir::West
                        } else {
                            CompassDir::East
                        }
                    } else if dy < 0.0 {
                        CompassDir::North
                    } else {
                        CompassDir::South
                    };
                    override_anchor = Some(pos);
                    Some(ContextRadialTarget::EmptySky { dir, anchor: pos })
                }
            }
            _ => None,
        };

        let Some(target) = ctx_target else {
            return PointerDispatchResult::empty(app, "noop", effective_hit);
        };

        let out = app.pointer_open_context_radial(target);
        if app.radial().is_some() {
            self.radial_screen_override = override_anchor;
            self.active = Some(ActivePointerSession::MarkingFlick(MarkingFlickSession {
                initial_origin: pos,
                flick_origin: pos,
                cursor_pos: pos,
                max_dist_from_initial: 0.0,
                crossed_in_ring: false,
                subrings_entered: 0,
                highlighted_petal: None,
            }));
            PointerDispatchResult {
                outcome: out,
                handled: true,
                mutated: true,
                redraw: true,
                effect: "open_context_radial",
                target: effective_hit,
                cursor_grab_change: None,
            }
        } else {
            PointerDispatchResult::empty(app, "noop", effective_hit)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_left_down(
        &mut self,
        pos: [f32; 2],
        is_dbl: bool,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
        top_region: Option<&crate::hit::HitRegion>,
    ) -> PointerDispatchResult {
        let top_hit = top_region.map(|r| r.target);

        if app.radial().is_some() && !matches!(top_hit, Some(HitTarget::RadialPetal(_))) {
            app.pointer_pop_or_close_radial();
            self.sync_modal_state(app.radial().is_some());
            return PointerDispatchResult {
                outcome: AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                },
                handled: true,
                mutated: true,
                redraw: true,
                effect: "pop_radial",
                target: top_hit,
                cursor_grab_change: None,
            };
        }

        match top_hit {
            // -----------------------------------------------------------------
            // 1. Modal Overlay Targets (`RadialPetal`, `SheetControl`, `ConfirmAction`, `ModalBackdrop`)
            // -----------------------------------------------------------------
            Some(HitTarget::RadialPetal(idx)) => {
                if app.radial().is_none() {
                    if let Some(out) =
                        self.try_click_compose_petal(pos, Some(idx), app, view, viewport)
                    {
                        return out;
                    }
                    return PointerDispatchResult::empty(app, "noop", top_hit);
                }
                match app.pointer_activate_radial_petal(idx) {
                    RadialActivateResult::NoRadial => {
                        PointerDispatchResult::empty(app, "noop", top_hit)
                    }
                    RadialActivateResult::OpenedSubRing => PointerDispatchResult {
                        outcome: AppOutcome {
                            revision: app.revision(),
                            dirty: app.dirty(),
                            ..AppOutcome::default()
                        },
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: "click_radial_subring",
                        target: top_hit,
                        cursor_grab_change: None,
                    },
                    RadialActivateResult::SelectedParam => {
                        self.active = Some(ActivePointerSession::ContinuousDrag(
                            ContinuousDragSession {
                                origin_pos: pos,
                                last_pos: pos,
                                started_gesture: false,
                                wants_1d_lock: true,
                                initial_target: top_hit,
                                kind: ContinuousDragKind::RadialSculpt { petal_idx: idx },
                            },
                        ));
                        PointerDispatchResult {
                            outcome: AppOutcome {
                                revision: app.revision(),
                                dirty: app.dirty(),
                                ..AppOutcome::default()
                            },
                            handled: true,
                            mutated: true,
                            redraw: true,
                            effect: "click_radial_petal",
                            target: top_hit,
                            cursor_grab_change: Some(true),
                        }
                    }
                    RadialActivateResult::ExecutedAndClosed(out) => {
                        self.sync_modal_state(app.radial().is_some());
                        PointerDispatchResult {
                            outcome: *out,
                            handled: true,
                            mutated: true,
                            redraw: true,
                            effect: "click_radial_petal",
                            target: top_hit,
                            cursor_grab_change: None,
                        }
                    }
                }
            }
            Some(HitTarget::ConfirmAction(ok)) => {
                let code = if ok { KeyCode::Enter } else { KeyCode::Esc };
                let out = app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: if ok {
                        "confirm_accept"
                    } else {
                        "confirm_cancel"
                    },
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            Some(HitTarget::SheetControl { kind, index }) => {
                self.handle_sheet_control_click(kind, index, is_dbl, app, view, top_hit)
            }
            Some(HitTarget::ModalBackdrop) => {
                if app.radial().is_some() {
                    app.pointer_pop_or_close_radial();
                    self.sync_modal_state(app.radial().is_some());
                    PointerDispatchResult {
                        outcome: AppOutcome {
                            revision: app.revision(),
                            dirty: app.dirty(),
                            ..AppOutcome::default()
                        },
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: "pop_radial",
                        target: top_hit,
                        cursor_grab_change: None,
                    }
                } else {
                    app.close_modal();
                    PointerDispatchResult {
                        outcome: AppOutcome {
                            revision: app.revision(),
                            dirty: app.dirty(),
                            ..AppOutcome::default()
                        },
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: "close_modal",
                        target: top_hit,
                        cursor_grab_change: None,
                    }
                }
            }

            // -----------------------------------------------------------------
            // 2. Global Chrome, Arrangement Ribbon & Corner Moons
            // -----------------------------------------------------------------
            Some(HitTarget::ChromeControl(slot)) => {
                let out = app.pointer_click_chrome(slot);
                self.sync_modal_state(app.radial().is_some());
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "click_chrome",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            Some(HitTarget::RibbonStage(stage_idx)) => {
                let out = app.pointer_click_ribbon_stage(stage_idx);
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "click_ribbon_stage",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            Some(HitTarget::CornerMoon { quadrant, index }) => {
                let out = app.pointer_click_corner_moon(quadrant, index, is_dbl);
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: if is_dbl {
                        "dblclick_corner_moon"
                    } else {
                        "click_corner_moon"
                    },
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }

            // -----------------------------------------------------------------
            // 3. Starfield Port Drag-to-Patch, Nodes, Wires & Empty Sky
            // -----------------------------------------------------------------
            Some(HitTarget::Port {
                node, is_output, ..
            }) => {
                let source_pos = top_region.map_or(pos, |r| r.shape.anchor_point());
                let snap = hits.find_magnetic_patch_target(
                    node,
                    is_output,
                    pos[0],
                    pos[1],
                    MAGNETIC_PORT_SNAP_RADIUS_PX,
                );
                self.active = Some(ActivePointerSession::PatchCord(PatchCordSession {
                    source_node: node,
                    source_is_output: is_output,
                    source_pos,
                    cursor_pos: pos,
                    snap_target: snap,
                }));
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: false,
                    redraw: true,
                    effect: "patch_cord_preview",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            Some(HitTarget::Node(nid)) => {
                let shift_focus = mods.shift && !is_dbl;
                let out = app.pointer_click_node(nid, shift_focus, is_dbl);
                let effect = if is_dbl {
                    "dblclick_node"
                } else if shift_focus {
                    "shift_focus_node"
                } else {
                    "click_node"
                };
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect,
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            Some(HitTarget::Wire(raw_id)) => {
                if let Some(w) = view
                    .starfield
                    .wires
                    .iter()
                    .find(|w| w.wire_id.get() == raw_id)
                {
                    if is_dbl {
                        let out = app.pointer_open_context_radial(ContextRadialTarget::Wire {
                            wire_id: w.wire_id,
                            midpoint: pos,
                        });
                        self.radial_screen_override = Some(pos);
                        return PointerDispatchResult {
                            outcome: out,
                            handled: true,
                            mutated: true,
                            redraw: true,
                            effect: "open_context_radial",
                            target: top_hit,
                            cursor_grab_change: None,
                        };
                    }
                    app.set_hovered_wire(Some(w.wire_id));
                    return PointerDispatchResult {
                        outcome: AppOutcome {
                            revision: app.revision(),
                            dirty: app.dirty(),
                            ..AppOutcome::default()
                        },
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: "click_wire",
                        target: top_hit,
                        cursor_grab_change: None,
                    };
                }
                PointerDispatchResult::empty(app, "noop", top_hit)
            }
            Some(HitTarget::EmptySky) => {
                let canvas_rect = starfield_canvas_rect(hits, viewport);
                let xform = StarfieldTransform::compute(canvas_rect, &view.starfield);
                if let Some(folded_ep) = find_folded_group_at(&xform, pos) {
                    let shift_focus = mods.shift && !is_dbl;
                    let out = app.pointer_click_node(folded_ep, shift_focus, is_dbl);
                    return PointerDispatchResult {
                        outcome: out,
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: if is_dbl {
                            "dblclick_node"
                        } else if shift_focus {
                            "shift_focus_node"
                        } else {
                            "click_node"
                        },
                        target: top_hit,
                        cursor_grab_change: None,
                    };
                }
                self.ensure_starfield_pan_initialized(app, view, hits, viewport);
                self.active = Some(ActivePointerSession::ContinuousDrag(
                    ContinuousDragSession {
                        origin_pos: pos,
                        last_pos: pos,
                        started_gesture: false,
                        wants_1d_lock: false,
                        initial_target: top_hit,
                        kind: ContinuousDragKind::MapPan,
                    },
                ));
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: false,
                    redraw: false,
                    effect: "empty_sky",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }

            // -----------------------------------------------------------------
            // 4. Option A Graphic Lens Handles & Stage
            // -----------------------------------------------------------------
            Some(HitTarget::LensHandle { kind, index }) => self.handle_lens_handle_down(
                pos, kind, index, is_dbl, mods, app, view, top_region, viewport,
            ),
            Some(HitTarget::LensStage) => {
                self.handle_lens_stage_down(pos, is_dbl, app, view, viewport, top_hit)
            }
            None => PointerDispatchResult::empty(app, "noop", None),
        }
    }

    fn handle_button_up(
        &mut self,
        button: PointerButtonKind,
        app: &mut App,
        hits: &HitMap,
    ) -> PointerDispatchResult {
        let pos = self.cursor_pos;
        let top_hit = hits.hit_test(pos[0], pos[1]);
        let Some(session) = self.active.take() else {
            return PointerDispatchResult::empty(app, "up", top_hit);
        };

        match (button, session) {
            (PointerButtonKind::Right, ActivePointerSession::MarkingFlick(flick)) => {
                if flick.subrings_entered == 0
                    && flick.max_dist_from_initial < MARKING_FLICK_THRESHOLD_PX
                {
                    // Quick right-click (< 38 px): keep contextual radial open!
                    return PointerDispatchResult {
                        outcome: AppOutcome {
                            revision: app.revision(),
                            dirty: app.dirty(),
                            ..AppOutcome::default()
                        },
                        handled: true,
                        mutated: false,
                        redraw: true,
                        effect: "open_context_radial",
                        target: top_hit,
                        cursor_grab_change: None,
                    };
                }
                if flick.crossed_in_ring {
                    if let Some(petal_idx) = flick.highlighted_petal {
                        match app.pointer_activate_radial_petal(petal_idx) {
                            RadialActivateResult::ExecutedAndClosed(out) => {
                                self.sync_modal_state(app.radial().is_some());
                                return PointerDispatchResult {
                                    outcome: *out,
                                    handled: true,
                                    mutated: true,
                                    redraw: true,
                                    effect: "marking_flick_execute",
                                    target: Some(HitTarget::RadialPetal(petal_idx)),
                                    cursor_grab_change: None,
                                };
                            }
                            RadialActivateResult::SelectedParam => {
                                return PointerDispatchResult {
                                    outcome: AppOutcome {
                                        revision: app.revision(),
                                        dirty: app.dirty(),
                                        ..AppOutcome::default()
                                    },
                                    handled: true,
                                    mutated: true,
                                    redraw: true,
                                    effect: "marking_flick_select",
                                    target: Some(HitTarget::RadialPetal(petal_idx)),
                                    cursor_grab_change: None,
                                };
                            }
                            RadialActivateResult::OpenedSubRing => {
                                return PointerDispatchResult {
                                    outcome: AppOutcome {
                                        revision: app.revision(),
                                        dirty: app.dirty(),
                                        ..AppOutcome::default()
                                    },
                                    handled: true,
                                    mutated: true,
                                    redraw: true,
                                    effect: "marking_flick_subring",
                                    target: Some(HitTarget::RadialPetal(petal_idx)),
                                    cursor_grab_change: None,
                                };
                            }
                            RadialActivateResult::NoRadial => {}
                        }
                    }
                }
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: false,
                    redraw: true,
                    effect: if flick.subrings_entered > 0 {
                        "marking_flick_subring"
                    } else {
                        "up"
                    },
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            (PointerButtonKind::Left, ActivePointerSession::PatchCord(cord)) => {
                let final_snap = hits
                    .find_magnetic_patch_target(
                        cord.source_node,
                        cord.source_is_output,
                        pos[0],
                        pos[1],
                        MAGNETIC_PORT_SNAP_RADIUS_PX,
                    )
                    .or(cord.snap_target);
                if let Some((other_node, _)) = final_snap {
                    let (from_node, to_node) = if cord.source_is_output {
                        (cord.source_node, other_node)
                    } else {
                        (other_node, cord.source_node)
                    };
                    let out = app.pointer_connect_ports(from_node, to_node);
                    return PointerDispatchResult {
                        outcome: out,
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: "connect_ports",
                        target: Some(HitTarget::Node(other_node)),
                        cursor_grab_change: None,
                    };
                }
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: false,
                    redraw: true,
                    effect: "cancel_patch_cord",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            (_, ActivePointerSession::ContinuousDrag(drag)) => {
                if drag.started_gesture {
                    app.end_continuous_gesture();
                }
                let release_grab = if drag.wants_1d_lock || self.cursor_locked {
                    self.cursor_locked = false;
                    Some(false)
                } else {
                    None
                };
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: false,
                    redraw: drag.started_gesture,
                    effect: "up",
                    target: drag.initial_target.or(top_hit),
                    cursor_grab_change: release_grab,
                }
            }
            (_, other) => {
                self.active = Some(other);
                PointerDispatchResult::empty(app, "up", top_hit)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_active_drag(
        &mut self,
        pos: [f32; 2],
        locked_delta: Option<[f32; 2]>,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) -> PointerDispatchResult {
        let Some(mut session) = self.active.take() else {
            return PointerDispatchResult::empty(app, "noop", None);
        };

        match &mut session {
            ActivePointerSession::MarkingFlick(flick) => {
                flick.cursor_pos = pos;
                let init_d =
                    (pos[0] - flick.initial_origin[0]).hypot(pos[1] - flick.initial_origin[1]);
                flick.max_dist_from_initial = flick.max_dist_from_initial.max(init_d);

                let dx = pos[0] - flick.flick_origin[0];
                let dy = pos[1] - flick.flick_origin[1];
                let dist = dx.hypot(dy);
                let mut mutated = false;
                let mut effect = "marking_flick_preview";

                if dist >= MARKING_FLICK_THRESHOLD_PX {
                    if let Some(petal_count) =
                        app.radial().map(|r| r.petals.len()).filter(|&n| n > 0)
                    {
                        let step_rad = TAU / petal_count as f32;
                        let angle = dy.atan2(dx);
                        let rel = (angle - (-FRAC_PI_2)).rem_euclid(TAU);
                        let petal_idx = ((rel / step_rad).round() as usize) % petal_count;

                        let is_subring = app.radial().is_some_and(|r| {
                            matches!(
                                r.petals.get(petal_idx).map(|p| &p.role),
                                Some(PetalRole::Action(RadialEffect::PushSubRing(_)))
                            )
                        });
                        let is_sculpt = app.radial().is_some_and(|r| {
                            matches!(
                                r.petals.get(petal_idx).map(|p| &p.role),
                                Some(PetalRole::Sculpt { .. })
                            )
                        });

                        if is_subring {
                            if matches!(
                                app.pointer_activate_radial_petal(petal_idx),
                                RadialActivateResult::OpenedSubRing
                            ) {
                                flick.flick_origin = pos;
                                flick.crossed_in_ring = false;
                                flick.subrings_entered += 1;
                                flick.highlighted_petal = None;
                                mutated = true;
                                effect = "marking_flick_subring";
                            }
                        } else {
                            flick.crossed_in_ring = true;
                            if flick.highlighted_petal != Some(petal_idx) {
                                flick.highlighted_petal = Some(petal_idx);
                                if is_sculpt {
                                    let _ = app.pointer_activate_radial_petal(petal_idx);
                                } else {
                                    // Highlight action petal without executing until mouse-up.
                                    let _ = app.pointer_scrub_radial_petal(petal_idx, 0.0, false);
                                }
                                mutated = true;
                            }
                            effect = "marking_flick_aim";
                        }
                    }
                }

                let target = flick.highlighted_petal.map(HitTarget::RadialPetal);
                self.active = Some(session);
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated,
                    redraw: true,
                    effect,
                    target,
                    cursor_grab_change: None,
                }
            }
            ActivePointerSession::PatchCord(cord) => {
                cord.cursor_pos = pos;
                cord.snap_target = hits.find_magnetic_patch_target(
                    cord.source_node,
                    cord.source_is_output,
                    pos[0],
                    pos[1],
                    MAGNETIC_PORT_SNAP_RADIUS_PX,
                );
                let target = cord.snap_target.map(|(n, _)| HitTarget::Node(n));
                self.active = Some(session);
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: false,
                    redraw: true,
                    effect: "patch_cord_preview",
                    target,
                    cursor_grab_change: None,
                }
            }
            ActivePointerSession::ContinuousDrag(drag) => {
                let [dx, dy] =
                    locked_delta.unwrap_or([pos[0] - drag.last_pos[0], pos[1] - drag.last_pos[1]]);
                if locked_delta.is_none() {
                    let total_travel =
                        (pos[0] - drag.origin_pos[0]).hypot(pos[1] - drag.origin_pos[1]);
                    if !drag.started_gesture && total_travel < DRAG_START_SLOP_PX {
                        let init_target = drag.initial_target;
                        self.active = Some(session);
                        return PointerDispatchResult::empty(app, "move", init_target);
                    }
                    drag.last_pos = pos;
                }

                let prec = mods.precision_scale();
                let mut out = AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                };
                let effect: &'static str;

                match &mut drag.kind {
                    ContinuousDragKind::MapPan => {
                        drag.started_gesture = false;
                        let zoom = app.starfield().cam_zoom.clamp(POINTER_CAM_ZOOM_MIN, 2.20);
                        app.starfield_mut().pan_by(-dx / zoom, -dy / zoom);
                        effect = "map_pan";
                    }
                    ContinuousDragKind::RadialSculpt { petal_idx } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        let raw_delta = (-dy + dx * 0.65) / RADIAL_SCULPT_SCRUB_PX;
                        out = app.pointer_scrub_radial_petal(
                            *petal_idx,
                            raw_delta * if mods.shift { 0.8 } else { 1.0 },
                            mods.shift,
                        );
                        effect = "scrub_radial_petal";
                    }
                    ContinuousDragKind::SoundstageOrb {
                        strip_index,
                        cur_pan_norm,
                        cur_gain_norm,
                        field_w,
                        field_h,
                    } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        *cur_pan_norm =
                            (*cur_pan_norm + (dx * prec) / field_w.max(60.0)).clamp(0.0, 1.0);
                        *cur_gain_norm =
                            (*cur_gain_norm - (dy * prec) / field_h.max(60.0)).clamp(0.0, 1.0);
                        out = app.pointer_lens_action(LensPointerOp::SoundstageOrbDrag {
                            strip_index: *strip_index,
                            pan_norm: *cur_pan_norm,
                            gain_norm: *cur_gain_norm,
                        });
                        effect = "drag_soundstage_orb";
                    }
                    ContinuousDragKind::BusFader {
                        kind,
                        index,
                        cur_norm,
                        horizontal_span,
                    } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        let delta_norm = match horizontal_span {
                            Some(span_w) if dx.abs() >= dy.abs() => (dx * prec) / span_w.max(48.0),
                            _ => (-dy * prec) / FADER_VERTICAL_SENSITIVITY_PX,
                        };
                        *cur_norm = (*cur_norm + delta_norm).clamp(0.0, 1.0);
                        out = app.pointer_lens_action(LensPointerOp::BusFaderDrag {
                            kind: *kind,
                            index: *index,
                            norm: *cur_norm,
                        });
                        effect = "drag_bus_fader";
                    }
                    ContinuousDragKind::Dsp2d {
                        handle_index,
                        cur_x_norm,
                        cur_y_norm,
                        plot_w,
                        plot_h,
                    } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        *cur_x_norm =
                            (*cur_x_norm + (dx * prec) / plot_w.max(80.0)).clamp(0.0, 1.0);
                        *cur_y_norm =
                            (*cur_y_norm - (dy * prec) / plot_h.max(60.0)).clamp(0.0, 1.0);
                        out = app.pointer_lens_action(LensPointerOp::Dsp2dDrag {
                            handle_index: *handle_index,
                            x_norm: *cur_x_norm,
                            y_norm: *cur_y_norm,
                        });
                        effect = "drag_dsp_2d";
                    }
                    ContinuousDragKind::CurveBreakpoint {
                        point_index,
                        cur_step_norm,
                        cur_val_norm,
                        plot_w,
                        plot_h,
                    } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        *cur_step_norm =
                            (*cur_step_norm + (dx * prec) / plot_w.max(80.0)).clamp(0.0, 1.0);
                        *cur_val_norm =
                            (*cur_val_norm - (dy * prec) / plot_h.max(60.0)).clamp(0.0, 1.0);
                        out = app.pointer_lens_action(LensPointerOp::CurveBreakpointDrag {
                            point_index: *point_index,
                            step_norm: *cur_step_norm,
                            value_norm: *cur_val_norm,
                        });
                        *point_index = app.lens().selected_breakpoint;
                        effect = "drag_curve_breakpoint";
                    }
                    ContinuousDragKind::SamplerMarker {
                        slice_index,
                        is_end,
                        is_loop,
                        wave_rect,
                        view_start,
                        view_end,
                    } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        let u = ((pos[0] - wave_rect.x) / wave_rect.w.max(1.0)).clamp(0.0, 1.0);
                        let span = view_end.saturating_sub(*view_start).max(1) as f32;
                        let frame = *view_start + (u * span).round() as usize;
                        out = app.pointer_lens_action(LensPointerOp::SamplerMarkerDrag {
                            slice_index: *slice_index,
                            is_end: *is_end,
                            is_loop: *is_loop,
                            frame,
                        });
                        effect = "drag_sampler_marker";
                    }
                    ContinuousDragKind::PhraseNote {
                        span_index,
                        origin_pos,
                        mode,
                    } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        match mode {
                            PhraseDragKind::Move2d {
                                init_start_tick,
                                init_midi,
                                row_h,
                                grid_w,
                                total_ticks,
                                grid_ticks,
                            } => {
                                let rel_x = (pos[0] - origin_pos[0]) * prec;
                                let rel_y = (pos[1] - origin_pos[1]) * prec;
                                let raw_dtick = (rel_x / grid_w.max(40.0)) * (*total_ticks as f32);
                                let raw_tick =
                                    (*init_start_tick as f32 + raw_dtick).max(0.0).round() as u32;
                                let next_tick = if mods.shift {
                                    raw_tick
                                } else {
                                    let g = (*grid_ticks).max(1);
                                    ((raw_tick + g / 2) / g) * g
                                };
                                let d_semi = (-rel_y / row_h.max(4.0)).round() as i16;
                                let next_midi =
                                    (i16::from(*init_midi) + d_semi).clamp(0, 127) as u8;
                                out = app.pointer_lens_action(LensPointerOp::PhraseNoteDrag {
                                    span_index: *span_index,
                                    start_tick: Some(next_tick),
                                    dur_tick: None,
                                    midi_pitch: Some(next_midi),
                                    velocity: None,
                                });
                            }
                            PhraseDragKind::GateRight {
                                init_dur_tick,
                                grid_w,
                                total_ticks,
                                grid_ticks,
                            } => {
                                let rel_x = (pos[0] - origin_pos[0]) * prec;
                                let raw_ddur = (rel_x / grid_w.max(40.0)) * (*total_ticks as f32);
                                let raw_dur =
                                    (*init_dur_tick as f32 + raw_ddur).max(15.0).round() as u32;
                                let next_dur = if mods.shift {
                                    raw_dur
                                } else {
                                    let g = ((*grid_ticks) / 2).max(15);
                                    ((raw_dur + g / 2) / g).max(1) * g
                                };
                                out = app.pointer_lens_action(LensPointerOp::PhraseNoteDrag {
                                    span_index: *span_index,
                                    start_tick: None,
                                    dur_tick: Some(next_dur),
                                    midi_pitch: None,
                                    velocity: None,
                                });
                            }
                            PhraseDragKind::Velocity { cur_vel, lane_h } => {
                                *cur_vel =
                                    (*cur_vel - (dy * prec) / lane_h.max(40.0)).clamp(0.05, 1.0);
                                out = app.pointer_lens_action(LensPointerOp::PhraseNoteDrag {
                                    span_index: *span_index,
                                    start_tick: None,
                                    dur_tick: None,
                                    midi_pitch: None,
                                    velocity: Some(*cur_vel),
                                });
                            }
                        }
                        effect = "drag_phrase_note";
                    }
                    ContinuousDragKind::ParamRow { accum_px } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        let dominant = if dx.abs() > dy.abs() { dx } else { -dy };
                        *accum_px += dominant * prec;
                        let steps = (*accum_px / PARAM_ROW_PIXELS_PER_STEP).trunc() as i32;
                        if steps != 0 {
                            *accum_px -= (steps as f32) * PARAM_ROW_PIXELS_PER_STEP;
                            let code = if steps > 0 {
                                KeyCode::Up
                            } else {
                                KeyCode::Down
                            };
                            for _ in 0..steps.unsigned_abs().min(8) {
                                out.merge(app.handle_key(KeyEvent::new(code, KeyModifiers::NONE)));
                            }
                        }
                        effect = "drag_param_row";
                    }
                }

                let _ = (view, viewport);
                let target = drag.initial_target;
                self.active = Some(session);
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect,
                    target,
                    cursor_grab_change: None,
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_lens_handle_down(
        &mut self,
        pos: [f32; 2],
        kind: u16,
        index: u32,
        is_dbl: bool,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        top_region: Option<&crate::hit::HitRegion>,
        viewport: Rect,
    ) -> PointerDispatchResult {
        let top_hit = Some(HitTarget::LensHandle { kind, index });
        let out = app.pointer_lens_action(LensPointerOp::ClickHandle {
            kind,
            index,
            double_click: is_dbl,
        });

        let base_effect = if is_dbl {
            "dblclick_lens_handle"
        } else {
            "click_lens_handle"
        };

        // On double-click (which dives into child Lens, deletes a note, etc.), do not arm a drag.
        if is_dbl {
            return PointerDispatchResult {
                outcome: out,
                handled: true,
                mutated: true,
                redraw: true,
                effect: base_effect,
                target: top_hit,
                cursor_grab_change: None,
            };
        }

        let Some(lens) = &view.lens else {
            return PointerDispatchResult {
                outcome: out,
                handled: true,
                mutated: true,
                redraw: true,
                effect: base_effect,
                target: top_hit,
                cursor_grab_change: None,
            };
        };

        let stage = compute_lens_stage(view, viewport);
        let lens_body = stage
            .split_top(LENS_HEADER_H_PX)
            .1
            .inset(LENS_BODY_PAD_PX, LENS_BODY_PAD_PX);
        let region_rect = top_region.and_then(|r| match r.shape {
            HitShape::Rect(rc) => Some(rc),
            _ => None,
        });

        let drag_setup: Option<(ContinuousDragKind, bool)> = match (&lens.body, kind) {
            (
                LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
                    role,
                    pan_norm,
                    gain_norm,
                    bus_strips,
                    ..
                }),
                LENS_HANDLE_2D_POINT,
            ) => {
                if *role == BusRole::Master {
                    let idx = index as usize;
                    let field = master_soundstage_field_rect(lens_body);
                    let (p_norm, g_norm) =
                        bus_strips.get(idx).map_or((*pan_norm, *gain_norm), |s| {
                            (
                                ((s.pan + 1.0) * 0.5).clamp(0.0, 1.0),
                                s.gain_norm.clamp(0.0, 1.0),
                            )
                        });
                    Some((
                        ContinuousDragKind::SoundstageOrb {
                            strip_index: Some(idx),
                            cur_pan_norm: p_norm,
                            cur_gain_norm: g_norm,
                            field_w: field.w.max(120.0),
                            field_h: field.h.max(120.0),
                        },
                        false,
                    ))
                } else {
                    Some((
                        ContinuousDragKind::SoundstageOrb {
                            strip_index: None,
                            cur_pan_norm: *pan_norm,
                            cur_gain_norm: *gain_norm,
                            field_w: (lens_body.w * 0.30).max(120.0),
                            field_h: (lens_body.h * 0.32).max(80.0),
                        },
                        false,
                    ))
                }
            }
            (
                LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
                    role,
                    gain_norm,
                    bus_strips,
                    sends,
                    feeders,
                    ..
                }),
                LENS_HANDLE_FADER
                | LENS_HANDLE_BUS_CORE
                | LENS_HANDLE_SEND_BAR
                | LENS_HANDLE_BUS_FEEDER,
            ) => {
                let init_norm = match kind {
                    LENS_HANDLE_SEND_BAR => {
                        sends.get(index as usize).map_or(0.5, |s| s.amount_norm)
                    }
                    LENS_HANDLE_BUS_FEEDER => {
                        feeders.get(index as usize).map_or(1.0, |f| f.trim_norm)
                    }
                    _ if *role == BusRole::Master => bus_strips
                        .get(index as usize)
                        .map_or(*gain_norm, |s| s.gain_norm),
                    _ => *gain_norm,
                };
                let horiz = matches!(kind, LENS_HANDLE_SEND_BAR | LENS_HANDLE_BUS_FEEDER)
                    .then(|| region_rect.map_or(180.0, |r| r.w));
                let lock_1d = matches!(kind, LENS_HANDLE_FADER | LENS_HANDLE_BUS_CORE);
                Some((
                    ContinuousDragKind::BusFader {
                        kind,
                        index,
                        cur_norm: init_norm.clamp(0.0, 1.0),
                        horizontal_span: horiz,
                    },
                    lock_1d,
                ))
            }
            (
                LensBodyView::SoundstageMacro(SoundstageMacroLensView::Macro { base_norm, .. }),
                LENS_HANDLE_FADER,
            ) => Some((
                ContinuousDragKind::BusFader {
                    kind,
                    index,
                    cur_norm: base_norm.clamp(0.0, 1.0),
                    horizontal_span: None,
                },
                true,
            )),
            (LensBodyView::BodeEq(dsp_view), LENS_HANDLE_2D_POINT) => {
                let idx = index as usize;
                let (xn, yn) = initial_dsp_2d_base_norms(&dsp_view.plot, idx);
                Some((
                    ContinuousDragKind::Dsp2d {
                        handle_index: idx,
                        cur_x_norm: xn,
                        cur_y_norm: yn,
                        plot_w: (lens_body.w - 54.0).max(120.0),
                        plot_h: (lens_body.h - 68.0).max(80.0),
                    },
                    false,
                ))
            }
            (
                LensBodyView::TransferGr(dsp_view)
                | LensBodyView::SpaceTapModal(dsp_view)
                | LensBodyView::Oscilloscope(dsp_view),
                LENS_HANDLE_2D_POINT,
            ) => {
                let idx = index as usize;
                let (xn, yn) = initial_dsp_2d_base_norms(&dsp_view.plot, idx);
                let has_gr = dsp_view.plot.show_gr_meter;
                let plot = full_stage_dsp_plot_rect(
                    lens_body,
                    has_gr,
                    !has_gr && dsp_view.plot.show_level_meter,
                );
                let plot_h = if matches!(lens.body, LensBodyView::Oscilloscope(_))
                    && dsp_view.curve_samples.len() >= 2
                    && plot.h >= 190.0
                {
                    (plot.h * 0.44 - 8.0).max(56.0)
                } else {
                    plot.h
                };
                Some((
                    ContinuousDragKind::Dsp2d {
                        handle_index: idx,
                        cur_x_norm: xn,
                        cur_y_norm: yn,
                        plot_w: plot.w,
                        plot_h,
                    },
                    false,
                ))
            }
            (LensBodyView::AdsrCurve(cv), LENS_HANDLE_2D_POINT) => {
                let idx = index as usize;
                let has_lvl = cv.dsp.as_ref().is_some_and(|d| d.show_level_meter);
                let plot = full_stage_dsp_plot_rect(lens_body, false, has_lvl);
                if let Some(dsp) = &cv.dsp {
                    let (xn, yn) = initial_dsp_2d_base_norms(dsp, idx);
                    Some((
                        ContinuousDragKind::Dsp2d {
                            handle_index: idx,
                            cur_x_norm: xn,
                            cur_y_norm: yn,
                            plot_w: plot.w,
                            plot_h: plot.h,
                        },
                        false,
                    ))
                } else {
                    let max_step = cv
                        .points
                        .iter()
                        .map(|p| p.step_pos)
                        .fold(16.0_f32, f32::max)
                        .max(1.0);
                    let (sn, vn) = cv.points.get(idx).map_or((0.5, 0.5), |pt| {
                        (
                            (pt.step_pos / max_step).clamp(0.0, 1.0),
                            pt.value.clamp(0.0, 1.0),
                        )
                    });
                    Some((
                        ContinuousDragKind::CurveBreakpoint {
                            point_index: idx,
                            cur_step_norm: sn,
                            cur_val_norm: vn,
                            plot_w: plot.w,
                            plot_h: plot.h,
                        },
                        false,
                    ))
                }
            }
            (LensBodyView::WaveformSlice(wv), LENS_HANDLE_SLICE | LENS_HANDLE_LOOP_REGION) => {
                let wave_inner = waveform_inner_rect(lens_body);
                Some((
                    ContinuousDragKind::SamplerMarker {
                        slice_index: (kind == LENS_HANDLE_SLICE).then_some(index as usize),
                        is_end: kind == LENS_HANDLE_LOOP_REGION && index > 0,
                        is_loop: kind == LENS_HANDLE_LOOP_REGION,
                        wave_rect: wave_inner,
                        view_start: wv.view_start,
                        view_end: wv.view_end,
                    },
                    false,
                ))
            }
            (LensBodyView::PhraseBloom(pv), LENS_HANDLE_NOTE_EVENT) => {
                let idx = index as usize;
                pv.spans.get(idx).map(|sp| {
                    let (pitch_grid, vel_area, _, _) = phrase_bloom_geometry(lens_body, pv);
                    let nr =
                        region_rect.unwrap_or(Rect::new(pos[0] - 8.0, pos[1] - 6.0, 24.0, 14.0));
                    let gate_zone = pos[0] >= nr.right() - PHRASE_GATE_HANDLE_W_PX.min(nr.w * 0.35);
                    let mode = if mods.alt {
                        PhraseDragKind::Velocity {
                            cur_vel: sp.velocity,
                            lane_h: vel_area.h.max(60.0),
                        }
                    } else if gate_zone {
                        PhraseDragKind::GateRight {
                            init_dur_tick: sp.dur_tick,
                            grid_w: pitch_grid.w,
                            total_ticks: pv.total_ticks.max(1),
                            grid_ticks: pv.grid_ticks.max(1),
                        }
                    } else {
                        let base_midi = sp
                            .midi_pitches
                            .first()
                            .or_else(|| sp.midi_notes.first())
                            .copied()
                            .unwrap_or(pv.cursor_midi);
                        PhraseDragKind::Move2d {
                            init_start_tick: sp.start_tick,
                            init_midi: base_midi,
                            row_h: (nr.h + 2.0).max(8.0),
                            grid_w: pitch_grid.w,
                            total_ticks: pv.total_ticks.max(1),
                            grid_ticks: pv.grid_ticks.max(1),
                        }
                    };
                    (
                        ContinuousDragKind::PhraseNote {
                            span_index: idx,
                            origin_pos: pos,
                            mode,
                        },
                        false,
                    )
                })
            }
            (_, LENS_HANDLE_PARAM_ROW) => {
                Some((ContinuousDragKind::ParamRow { accum_px: 0.0 }, true))
            }
            _ => None,
        };

        let mut grab_req = None;
        if let Some((drag_kind, lock_1d)) = drag_setup {
            if lock_1d {
                grab_req = Some(true);
            }
            self.active = Some(ActivePointerSession::ContinuousDrag(
                ContinuousDragSession {
                    origin_pos: pos,
                    last_pos: pos,
                    started_gesture: false,
                    wants_1d_lock: lock_1d,
                    initial_target: top_hit,
                    kind: drag_kind,
                },
            ));
        }

        PointerDispatchResult {
            outcome: out,
            handled: true,
            mutated: true,
            redraw: true,
            effect: base_effect,
            target: top_hit,
            cursor_grab_change: grab_req,
        }
    }

    fn handle_lens_stage_down(
        &mut self,
        pos: [f32; 2],
        is_dbl: bool,
        app: &mut App,
        view: &WorkspaceView,
        viewport: Rect,
        top_hit: Option<HitTarget>,
    ) -> PointerDispatchResult {
        let Some(lens) = &view.lens else {
            return PointerDispatchResult::empty(app, "lens_firewalled", top_hit);
        };
        let stage = compute_lens_stage(view, viewport);

        // Top-right `[e] Sculpt` capsule button inside Lens header bar.
        if pos[1] >= stage.y
            && pos[1] <= stage.y + LENS_HEADER_H_PX
            && pos[0] >= stage.right() - 112.0
            && pos[0] <= stage.right() - 8.0
        {
            let out = app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
            return PointerDispatchResult {
                outcome: out,
                handled: true,
                mutated: true,
                redraw: true,
                effect: "open_context_radial",
                target: top_hit,
                cursor_grab_change: None,
            };
        }

        let lens_body = stage
            .split_top(LENS_HEADER_H_PX)
            .1
            .inset(LENS_BODY_PAD_PX, LENS_BODY_PAD_PX);

        match &lens.body {
            LensBodyView::PhraseBloom(pv) => {
                // 1. Check `COMPOSE` continuation petals (`uiopymnbr`) first when compose mode is active!
                if let Some(res) = self.try_click_compose_petal(pos, None, app, view, viewport) {
                    return res;
                }

                let (pitch_grid, vel_area, low_midi, high_midi) =
                    phrase_bloom_geometry(lens_body, pv);
                let num_rows = usize::from(high_midi.saturating_sub(low_midi) + 1).max(1);
                let row_h = pitch_grid.h / num_rows as f32;

                // 2. Dragging in the bottom `VEL` lane scrubs the nearest span's velocity!
                let vel_plot = vel_area.split_left(PHRASE_GUTTER_W_PX).1;
                if vel_plot.w > 8.0
                    && pos[0] >= vel_plot.x
                    && pos[0] <= vel_plot.right()
                    && pos[1] >= vel_plot.y
                    && pos[1] <= vel_plot.bottom()
                    && !pv.spans.is_empty()
                {
                    let total_t = pv.total_ticks.max(1) as f32;
                    let click_tick = ((pos[0] - vel_plot.x) / vel_plot.w).clamp(0.0, 1.0) * total_t;
                    if let Some((best_idx, sp)) =
                        pv.spans.iter().enumerate().min_by(|(_, a), (_, b)| {
                            (a.start_tick as f32 - click_tick)
                                .abs()
                                .total_cmp(&(b.start_tick as f32 - click_tick).abs())
                        })
                    {
                        let target_vel =
                            (1.0 - (pos[1] - vel_plot.y) / vel_plot.h.max(1.0)).clamp(0.05, 1.0);
                        app.begin_continuous_gesture();
                        let out = app.pointer_lens_action(LensPointerOp::PhraseNoteDrag {
                            span_index: best_idx,
                            start_tick: None,
                            dur_tick: None,
                            midi_pitch: None,
                            velocity: Some(target_vel),
                        });
                        self.active = Some(ActivePointerSession::ContinuousDrag(
                            ContinuousDragSession {
                                origin_pos: pos,
                                last_pos: pos,
                                started_gesture: true,
                                wants_1d_lock: false,
                                initial_target: top_hit,
                                kind: ContinuousDragKind::PhraseNote {
                                    span_index: best_idx,
                                    origin_pos: pos,
                                    mode: PhraseDragKind::Velocity {
                                        cur_vel: target_vel,
                                        lane_h: vel_plot.h.max(40.0),
                                    },
                                },
                            },
                        ));
                        let _ = sp;
                        return PointerDispatchResult {
                            outcome: out,
                            handled: true,
                            mutated: true,
                            redraw: true,
                            effect: "drag_phrase_note",
                            target: top_hit,
                            cursor_grab_change: None,
                        };
                    }
                }

                // 3. Inside the 960 PPQ Piano Roll grid: single-click moves cursor, double-click toggles note!
                if !pitch_grid.is_empty()
                    && pos[0] >= pitch_grid.x
                    && pos[0] <= pitch_grid.right()
                    && pos[1] >= pitch_grid.y
                    && pos[1] <= pitch_grid.bottom()
                {
                    let u = ((pos[0] - pitch_grid.x) / pitch_grid.w).clamp(0.0, 0.9999);
                    let tick = (u * pv.total_ticks.max(1) as f32).floor() as u32;
                    let row_idx = ((pos[1] - pitch_grid.y) / row_h.max(1.0))
                        .floor()
                        .clamp(0.0, (num_rows - 1) as f32) as u8;
                    let midi_pitch = high_midi.saturating_sub(row_idx);

                    if is_dbl {
                        let out = app.pointer_lens_action(LensPointerOp::PhraseToggleAt {
                            tick,
                            midi_pitch,
                        });
                        return PointerDispatchResult {
                            outcome: out,
                            handled: true,
                            mutated: true,
                            redraw: true,
                            effect: "toggle_phrase_note",
                            target: top_hit,
                            cursor_grab_change: None,
                        };
                    }

                    let stride = pv.grid_ticks.max(1);
                    app.lens_mut().phrase_cursor_tick = (tick / stride) * stride;
                    app.lens_mut().phrase_cursor_midi = midi_pitch;
                    return PointerDispatchResult {
                        outcome: AppOutcome {
                            revision: app.revision(),
                            dirty: app.dirty(),
                            ..AppOutcome::default()
                        },
                        handled: true,
                        mutated: true,
                        redraw: true,
                        effect: "move_phrase_cursor",
                        target: top_hit,
                        cursor_grab_change: None,
                    };
                }
            }
            LensBodyView::WaveformSlice(wv) => {
                let wave_inner = waveform_inner_rect(lens_body);
                if !wave_inner.is_empty()
                    && pos[0] >= wave_inner.x
                    && pos[0] <= wave_inner.right()
                    && pos[1] >= wave_inner.y
                    && pos[1] <= wave_inner.bottom()
                {
                    let view_span = wv.view_end.saturating_sub(wv.view_start).max(1) as f32;
                    let frame_to_x = |f: usize| -> f32 {
                        wave_inner.x
                            + ((f as f32 - wv.view_start as f32) / view_span) * wave_inner.w
                    };
                    let mut candidates: Vec<(f32, bool, bool)> = vec![
                        ((pos[0] - frame_to_x(wv.sample_start)).abs(), false, false),
                        ((pos[0] - frame_to_x(wv.sample_end)).abs(), false, true),
                    ];
                    if wv.loop_mode != SampleLoopMode::Off {
                        candidates.push(((pos[0] - frame_to_x(wv.loop_start)).abs(), true, false));
                        candidates.push(((pos[0] - frame_to_x(wv.loop_end)).abs(), true, true));
                    }
                    if let Some(&(dist, is_loop, is_end)) =
                        candidates.iter().min_by(|a, b| a.0.total_cmp(&b.0))
                    {
                        if dist <= WAVEFORM_MARKER_GRAB_TOL_PX {
                            self.active = Some(ActivePointerSession::ContinuousDrag(
                                ContinuousDragSession {
                                    origin_pos: pos,
                                    last_pos: pos,
                                    started_gesture: false,
                                    wants_1d_lock: false,
                                    initial_target: top_hit,
                                    kind: ContinuousDragKind::SamplerMarker {
                                        slice_index: None,
                                        is_end,
                                        is_loop,
                                        wave_rect: wave_inner,
                                        view_start: wv.view_start,
                                        view_end: wv.view_end,
                                    },
                                },
                            ));
                            return PointerDispatchResult {
                                outcome: AppOutcome {
                                    revision: app.revision(),
                                    dirty: app.dirty(),
                                    ..AppOutcome::default()
                                },
                                handled: true,
                                mutated: false,
                                redraw: true,
                                effect: "grab_sampler_marker",
                                target: top_hit,
                                cursor_grab_change: None,
                            };
                        }
                    }
                }
            }
            _ => {}
        }

        PointerDispatchResult::empty(app, "lens_firewalled", top_hit)
    }

    fn try_click_compose_petal(
        &self,
        pos: [f32; 2],
        explicit_idx: Option<usize>,
        app: &mut App,
        view: &WorkspaceView,
        viewport: Rect,
    ) -> Option<PointerDispatchResult> {
        let lens = view.lens.as_ref()?;
        let LensBodyView::PhraseBloom(pv) = &lens.body else {
            return None;
        };
        let comp: &ComposeContinuationView = pv.compose_radial.as_ref()?;

        if let Some(idx) = explicit_idx {
            let petal = comp.petals.get(idx)?;
            let out = app.handle_key(KeyEvent::new(KeyCode::Char(petal.key), KeyModifiers::NONE));
            return Some(PointerDispatchResult {
                outcome: out,
                handled: true,
                mutated: true,
                redraw: true,
                effect: "click_compose_petal",
                target: Some(HitTarget::RadialPetal(idx)),
                cursor_grab_change: None,
            });
        }

        let stage = compute_lens_stage(view, viewport);
        let lens_body = stage
            .split_top(LENS_HEADER_H_PX)
            .1
            .inset(LENS_BODY_PAD_PX, LENS_BODY_PAD_PX);
        let (pitch_grid, _, low_midi, high_midi) = phrase_bloom_geometry(lens_body, pv);
        let num_rows = usize::from(high_midi.saturating_sub(low_midi) + 1).max(1);
        let row_h = pitch_grid.h / num_rows as f32;
        let total_t = pv.total_ticks.max(1) as f32;

        let fx = pitch_grid.x + (comp.anchor_tick as f32 / total_t).clamp(0.0, 1.0) * pitch_grid.w;
        let clamped_midi = comp.anchor_midi.clamp(low_midi, high_midi);
        let fy = pitch_grid.y + f32::from(high_midi - clamped_midi) * row_h + row_h * 0.5;

        let scale = view.ui_scale.clamp(0.85, 1.35);
        let radius = COMPOSE_RADIAL_RADIUS_PX * scale;
        let margin_x = radius + COMPOSE_PETAL_HALF_W_PX + 6.0;
        let margin_y = radius + COMPOSE_PETAL_HALF_H_PX + 6.0;
        let rcx = if pitch_grid.w > margin_x * 2.0 {
            fx.clamp(pitch_grid.x + margin_x, pitch_grid.right() - margin_x)
        } else {
            pitch_grid.center()[0]
        };
        let rcy = if pitch_grid.h > margin_y * 2.0 {
            fy.clamp(pitch_grid.y + margin_y, pitch_grid.bottom() - margin_y)
        } else {
            pitch_grid.center()[1]
        };

        let mut best: Option<(f32, usize)> = None;
        for (idx, petal) in comp.petals.iter().enumerate() {
            let rad = petal.angle_deg.to_radians();
            for [cx, cy] in [[rcx, rcy], [fx, fy]] {
                let px = cx + radius * rad.cos();
                let py = cy + radius * rad.sin();
                let adx = (pos[0] - px).abs();
                let ady = (pos[1] - py).abs();
                if adx <= COMPOSE_PETAL_HALF_W_PX * scale && ady <= COMPOSE_PETAL_HALF_H_PX * scale
                {
                    let d = adx.hypot(ady);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, idx));
                    }
                }
            }
        }
        let (_, hit_idx) = best?;
        let key_ch = comp.petals[hit_idx].key;
        let out = app.handle_key(KeyEvent::new(KeyCode::Char(key_ch), KeyModifiers::NONE));
        Some(PointerDispatchResult {
            outcome: out,
            handled: true,
            mutated: true,
            redraw: true,
            effect: "click_compose_petal",
            target: Some(HitTarget::LensStage),
            cursor_grab_change: None,
        })
    }

    fn handle_sheet_control_click(
        &mut self,
        kind: u16,
        index: u32,
        is_dbl: bool,
        app: &mut App,
        view: &WorkspaceView,
        top_hit: Option<HitTarget>,
    ) -> PointerDispatchResult {
        match kind {
            CONFIRM_HIT_SAVE_AND_CONTINUE => {
                let out = app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "confirm_save_and_continue",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            SHEET_HIT_CARD => PointerDispatchResult {
                outcome: AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                },
                handled: true,
                mutated: false,
                redraw: false,
                effect: "click_sheet_card",
                target: top_hit,
                cursor_grab_change: None,
            },
            SHEET_HIT_CLOSE => {
                app.close_modal();
                PointerDispatchResult {
                    outcome: AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    },
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "close_modal",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            SHEET_HIT_TAB => {
                let mut out = AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                };
                if let Some(ch) = char::from_u32(('1' as u32).saturating_add(index)) {
                    if ('1'..='9').contains(&ch) {
                        out = app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::ALT));
                    }
                }
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "click_sheet_control",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            SHEET_HIT_SEARCH => {
                let already_focused = matches!(
                    view.sheet.as_ref().map(|s| &s.body),
                    Some(SheetBodyView::FilterList {
                        query_focused: true,
                        ..
                    })
                );
                let out = if already_focused {
                    AppOutcome {
                        revision: app.revision(),
                        dirty: app.dirty(),
                        ..AppOutcome::default()
                    }
                } else {
                    app.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE))
                };
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: !already_focused,
                    redraw: true,
                    effect: "click_sheet_control",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            SHEET_HIT_AUDITION_TOGGLE => {
                let out = app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "click_sheet_control",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            SHEET_HIT_SCOPE_TAB => {
                let mut out = AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                };
                if let Some(SheetBodyView::FilterList {
                    query_focused,
                    scope_tabs,
                    active_scope,
                    ..
                }) = view.sheet.as_ref().map(|s| &s.body)
                {
                    let n = scope_tabs.len();
                    let target = index as usize;
                    if n > 1 && target < n && target != *active_scope {
                        if *query_focused {
                            out.merge(
                                app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
                            );
                        }
                        let steps = (target + n - *active_scope) % n;
                        for _ in 0..steps {
                            out.merge(
                                app.handle_key(KeyEvent::new(
                                    KeyCode::Char(']'),
                                    KeyModifiers::NONE,
                                )),
                            );
                        }
                    }
                }
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "click_sheet_control",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            SHEET_HIT_FILTER_ROW => {
                let mut out = AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                };
                if let Some(SheetBodyView::FilterList {
                    selected, items, ..
                }) = view.sheet.as_ref().map(|s| &s.body)
                {
                    let target = (index as usize).min(items.len().saturating_sub(1));
                    if target == *selected || is_dbl {
                        while app
                            .sheet()
                            .and_then(|s| match &s.body {
                                cadence_app::SheetBody::FilterList { selected: cur, .. } => {
                                    Some(*cur)
                                }
                                _ => None,
                            })
                            .is_some_and(|cur| cur != target)
                        {
                            let cur = match &app.sheet().unwrap().body {
                                cadence_app::SheetBody::FilterList { selected: c, .. } => *c,
                                _ => target,
                            };
                            let code = if target > cur {
                                KeyCode::Down
                            } else {
                                KeyCode::Up
                            };
                            out.merge(app.handle_key(KeyEvent::new(code, KeyModifiers::NONE)));
                        }
                        out.merge(
                            app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                        );
                    } else if target > *selected {
                        for _ in 0..(target - *selected) {
                            out.merge(
                                app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
                            );
                        }
                    } else {
                        for _ in 0..(*selected - target) {
                            out.merge(
                                app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
                            );
                        }
                    }
                }
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "click_sheet_control",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            SHEET_HIT_FORM_ROW => {
                let mut out = AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    ..AppOutcome::default()
                };
                if let Some(SheetBodyView::TaggedForm {
                    rows, focused_row, ..
                }) = view.sheet.as_ref().map(|s| &s.body)
                {
                    let target = index as usize;
                    if let Some(row) = rows.get(target) {
                        if target != *focused_row {
                            out.merge(app.handle_key(KeyEvent::new(
                                KeyCode::Char(row.tag.as_char()),
                                KeyModifiers::NONE,
                            )));
                        }
                        out.merge(
                            app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                        );
                    }
                }
                PointerDispatchResult {
                    outcome: out,
                    handled: true,
                    mutated: true,
                    redraw: true,
                    effect: "click_sheet_control",
                    target: top_hit,
                    cursor_grab_change: None,
                }
            }
            _ => PointerDispatchResult::empty(app, "noop", top_hit),
        }
    }

    fn ensure_starfield_pan_initialized(
        &self,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
    ) {
        let sf = app.starfield();
        if sf.pan_x.abs() < 1e-4 && sf.pan_y.abs() < 1e-4 {
            let canvas_rect = starfield_canvas_rect(hits, viewport);
            let xform = StarfieldTransform::compute(canvas_rect, &view.starfield);
            let sf_mut = app.starfield_mut();
            sf_mut.pan_x = xform.pan_x;
            sf_mut.pan_y = xform.pan_y;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn zoom_map_at_cursor(
        &self,
        pos: [f32; 2],
        raw_factor: f32,
        app: &mut App,
        view: &WorkspaceView,
        hits: &HitMap,
        viewport: Rect,
        top_hit: Option<HitTarget>,
    ) -> PointerDispatchResult {
        self.ensure_starfield_pan_initialized(app, view, hits, viewport);
        let canvas_rect = starfield_canvas_rect(hits, viewport);
        let old_zoom = app
            .starfield()
            .cam_zoom
            .clamp(POINTER_CAM_ZOOM_MIN, POINTER_CAM_ZOOM_MAX);
        let new_zoom = (old_zoom * raw_factor).clamp(POINTER_CAM_ZOOM_MIN, POINTER_CAM_ZOOM_MAX);
        let eff_factor = new_zoom / old_zoom;
        let local_x = pos[0] - canvas_rect.x;
        let local_y = pos[1] - canvas_rect.y;
        app.starfield_mut().zoom_at_screen_point(
            eff_factor,
            local_x,
            local_y,
            canvas_rect.w.max(1.0),
            canvas_rect.h.max(1.0),
        );
        PointerDispatchResult {
            outcome: AppOutcome {
                revision: app.revision(),
                dirty: app.dirty(),
                ..AppOutcome::default()
            },
            handled: true,
            mutated: true,
            redraw: true,
            effect: "map_zoom",
            target: top_hit,
            cursor_grab_change: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn wheel_waveform_slice(
        &self,
        pos: [f32; 2],
        dx: f32,
        dy: f32,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        wv: &WaveformSliceLensView,
        viewport: Rect,
    ) -> AppOutcome {
        if mods.shift || (dx.abs() > dy.abs() && dx.abs() > 0.05) {
            let scroll = if dx.abs() > dy.abs() { dx } else { -dy };
            let pan_delta = scroll * 0.08;
            return app.pointer_lens_action(LensPointerOp::SamplerViewportWheel {
                zoom_delta: 0,
                pan_delta,
            });
        }

        let zoom_delta: i8 = if dy > 0.0 { 1 } else { -1 };
        let stage = compute_lens_stage(view, viewport);
        let lens_body = stage
            .split_top(LENS_HEADER_H_PX)
            .1
            .inset(LENS_BODY_PAD_PX, LENS_BODY_PAD_PX);
        let wave_inner = waveform_inner_rect(lens_body);
        let u = if wave_inner.w > 1.0 {
            ((pos[0] - wave_inner.x) / wave_inner.w).clamp(0.0, 1.0)
        } else {
            0.5
        };

        let cur_pow = app.lens().waveform_zoom_power;
        let next_pow = if zoom_delta > 0 {
            (cur_pow + 1).min(6)
        } else {
            cur_pow.saturating_sub(1)
        };
        let total = wv.total_frames.max(1) as f32;
        let old_span = (total / (1_u32 << cur_pow) as f32).max(1.0);
        let new_span = (total / (1_u32 << next_pow) as f32).max(1.0);
        let anchor_frame = wv.view_start as f32 + u * old_span;
        let desired_pan = if total > new_span {
            ((anchor_frame - u * new_span) / (total - new_span)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pan_delta = desired_pan - app.lens().waveform_pan;

        app.pointer_lens_action(LensPointerOp::SamplerViewportWheel {
            zoom_delta,
            pan_delta,
        })
    }
}

fn starfield_canvas_rect(hits: &HitMap, viewport: Rect) -> Rect {
    hits.find_region(HitTarget::EmptySky)
        .and_then(|r| match r.shape {
            HitShape::Rect(rc) => Some(rc),
            _ => None,
        })
        .unwrap_or(viewport)
}

fn find_folded_group_at(xform: &StarfieldTransform, pos: [f32; 2]) -> Option<ClusterEndpoint> {
    xform.node_rects.iter().find_map(|(&ep, &rc)| {
        (matches!(ep, ClusterEndpoint::FoldedGroup(_))
            && pos[0] >= rc.x
            && pos[0] <= rc.right()
            && pos[1] >= rc.y
            && pos[1] <= rc.bottom())
        .then_some(ep)
    })
}

fn moon_corner_from_quadrant(quadrant: u8) -> cadence_app::starfield::MoonCorner {
    use cadence_app::starfield::MoonCorner;
    match quadrant {
        0 => MoonCorner::TopLeft,
        1 => MoonCorner::TopRight,
        2 => MoonCorner::BottomLeft,
        _ => MoonCorner::BottomRight,
    }
}

/// Read unmodulated `(x_base_norm, y_base_norm)` matching `DspPlotKind::drag_param_indices` so
/// 2D/1D plot drags apply smooth relative deltas without jumping to modulated or dB-mapped `y_norm`.
fn initial_dsp_2d_base_norms(plot: &DspPlotView, handle_index: usize) -> (f32, f32) {
    let fallback = plot
        .handles
        .get(handle_index)
        .map_or((0.5, 0.5), |h| (h.x_norm, h.y_norm));
    let Some((xi, yi)) = plot.kind.drag_param_indices(handle_index) else {
        return fallback;
    };
    let x = xi
        .and_then(|i| plot.params.get(i))
        .map_or(fallback.0, |p| p.base_norm)
        .clamp(0.0, 1.0);
    let y = yi
        .and_then(|i| plot.params.get(i))
        .map_or(fallback.1, |p| p.base_norm)
        .clamp(0.0, 1.0);
    (x, y)
}

fn compute_lens_stage(view: &WorkspaceView, viewport: Rect) -> Rect {
    let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
    let (_, rem) = viewport.split_top(ui.top_chrome_h);
    let footer_h =
        if view.show_key_hints || view.status_banner.is_some() || view.status_toast.is_some() {
            ui.bottom_chrome_h
        } else {
            0.0
        };
    let (mut body_rect, _) = rem.split_bottom(footer_h);
    if view.jam_hud.is_some() {
        let jh = JAM_HUD_H.min(body_rect.h * 0.36);
        body_rect = body_rect.split_bottom(jh).0;
    }
    lens_stage_rect(body_rect, view.arrangement_ribbon.visible, &ui)
}

fn waveform_inner_rect(lens_body: Rect) -> Rect {
    let wave_box = lens_body.split_top(WAVEFORM_TOP_CHROME_H_PX).1;
    wave_box.inset(6.0, 6.0)
}

fn phrase_bloom_geometry(lens_body: Rect, v: &PhraseBloomLensView) -> (Rect, Rect, u8, u8) {
    let (_, roll_and_vel) = lens_body.split_top(PHRASE_TOOLBAR_H_PX);
    let vel_h = (roll_and_vel.h * PHRASE_VEL_LANE_FRAC).clamp(58.0, 128.0);
    let (roll_raw, vel_area) = roll_and_vel.split_bottom(vel_h);
    let roll_area = Rect::new(
        roll_raw.x,
        roll_raw.y + 4.0,
        roll_raw.w,
        (roll_raw.h - 8.0).max(40.0),
    );
    let (_, grid_full) = roll_area.split_left(PHRASE_GUTTER_W_PX);
    let (_, pitch_grid) = grid_full.split_top(PHRASE_GHOST_RAIL_H_PX);

    let (mut min_midi, mut max_midi) = (v.cursor_midi, v.cursor_midi);
    for sp in &v.spans {
        for &m in sp.midi_pitches.iter().chain(sp.midi_notes.iter()) {
            min_midi = min_midi.min(m);
            max_midi = max_midi.max(m);
        }
    }
    if v.ghosts_visible {
        for g in &v.ghost_spans {
            min_midi = min_midi.min(g.midi_pitch);
            max_midi = max_midi.max(g.midi_pitch);
        }
    }
    let center_midi = ((u16::from(min_midi) + u16::from(max_midi)) / 2) as u8;
    let half_span = (PHRASE_VISIBLE_SEMITONES / 2) as u8;
    let low_midi = center_midi
        .saturating_sub(half_span)
        .min(127 - PHRASE_VISIBLE_SEMITONES as u8);
    let high_midi = (low_midi + PHRASE_VISIBLE_SEMITONES as u8 - 1).min(127);
    (pitch_grid, vel_area, low_midi, high_midi)
}
