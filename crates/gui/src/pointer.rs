//! Authoritative immediate-mode mouse & trackpad state machine (`PointerController`)
//! and live gesture overlay renderer consumed identically by `winit` window/device
//! events and `--ctl pointer` / `cadence_pointer` requests against [`HitMap`].

use crate::canvas::lenses::geometry::{
    curve_value_to_norm, lens_header_and_body_rects, master_soundstage_field_rect,
    resolve_curve_max_steps, workspace_lens_stage_rect, BusHubArcLayout, DspStageLayout,
    PhraseBloomLayout, WaveformSliceLayout, MAX_MIDI_PITCH, MIN_NOTE_VELOCITY,
};
use crate::canvas::overlays::{draw_marking_flick_overlay, draw_patch_cord_overlay};
use crate::canvas::starfield::StarfieldTransform;
use crate::display::{DisplayList, Rect};
use crate::hit::{HitMap, HitShape, HitTarget, SheetControl};
use crate::metrics::UiMetrics;
use crate::theme::Theme;
use cadence_app::keys::CompassDir;
use cadence_app::lens::WAVEFORM_MAX_ZOOM_POWER;
pub use cadence_app::starfield::{
    CAM_ZOOM_MAX as POINTER_CAM_ZOOM_MAX, CAM_ZOOM_MIN as POINTER_CAM_ZOOM_MIN,
    CAM_ZOOM_STEP_FACTOR,
};
use cadence_app::view::prelude::{
    BusRole, ClusterEndpoint, LensHandle, NodeId, WorkspaceMode, MIN_DUR_TICKS,
};
use cadence_app::view::{
    AudioTelemetry, DspPlotView, LensBodyView, SoundstageMacroLensView, WaveformSliceLensView,
    WorkspaceView,
};
use cadence_app::{
    App, AppOutcome, ConfirmButton, ContextRadialTarget, LensPointerOp, PetalRole,
    RadialActivateResult, RadialEffect,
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
/// Number of intermediate steps synthesized for atomic `SyntheticPointerGesture::Drag` requests.
const SYNTHETIC_DRAG_SUBSTEPS: usize = 4;
/// Normalized scrub step per wheel line over a Radial Halo parameter petal.
const RADIAL_WHEEL_STEP_NORM: f32 = 0.04;
/// Horizontal pan step per wheel line inside `WaveformSlice`.
const WAVEFORM_WHEEL_PAN_STEP: f32 = 0.08;
/// Minimum per-event trackpad pinch zoom factor clamp.
const PINCH_MIN_FACTOR: f32 = 0.5;
/// Maximum per-event trackpad pinch zoom factor clamp.
const PINCH_MAX_FACTOR: f32 = 2.0;
/// Horizontal-to-vertical contribution weight during Radial Halo 1D parameter scrubbing.
const RADIAL_SCULPT_HORIZ_WEIGHT: f32 = 0.65;
/// Additional damping factor when `Shift` is held during Radial Halo parameter scrubbing.
const RADIAL_SCULPT_SHIFT_DAMP: f32 = 0.8;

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

    fn handled(outcome: AppOutcome, effect: &'static str, target: Option<HitTarget>) -> Self {
        Self {
            outcome,
            handled: true,
            mutated: true,
            redraw: true,
            effect,
            target,
            cursor_grab_change: None,
        }
    }

    fn ui_only(
        app: &App,
        mutated: bool,
        redraw: bool,
        effect: &'static str,
        target: Option<HitTarget>,
    ) -> Self {
        Self {
            outcome: AppOutcome {
                revision: app.revision(),
                dirty: app.dirty(),
                ..AppOutcome::default()
            },
            handled: true,
            mutated,
            redraw,
            effect,
            target,
            cursor_grab_change: None,
        }
    }

    fn with_grab(mut self, grab: Option<bool>) -> Self {
        self.cursor_grab_change = grab;
        self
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
        handle: LensHandle,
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
    OrbitArc {
        part_index: usize,
        is_end: bool,
        center: [f32; 2],
        section_steps: u16,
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
    RibbonScrub { origin_x: f32 },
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
    pub fn draw_overlays(
        &self,
        dl: &mut DisplayList,
        viewport: Rect,
        ui: &UiMetrics,
        theme: &Theme,
    ) {
        match self.active {
            Some(ActivePointerSession::MarkingFlick(s_flick)) => draw_marking_flick_overlay(
                dl,
                viewport,
                s_flick.flick_origin,
                s_flick.cursor_pos,
                s_flick.subrings_entered,
                ui,
                theme,
            ),
            Some(ActivePointerSession::PatchCord(cord)) => draw_patch_cord_overlay(
                dl,
                viewport,
                cord.source_pos,
                cord.cursor_pos,
                cord.snap_target.map(|(_, pt)| pt),
                ui,
                theme,
            ),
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
            let delta_norm = dy * RADIAL_WHEEL_STEP_NORM;
            let out = app.pointer_scrub_radial_petal(sel_idx, delta_norm, mods.shift);
            return PointerDispatchResult::handled(out, "scrub_radial_petal", top_hit);
        }

        // 2. Over an open Sheet modal: scroll rows cleanly without synthesizing key events.
        if app.sheet().is_some() {
            let steps = dy.abs().round().clamp(1.0, 4.0) as isize;
            let delta = if dy > 0.0 { -steps } else { steps };
            let out = app.pointer_sheet_scroll_rows(delta);
            return PointerDispatchResult::handled(out, "scroll_sheet", top_hit);
        }

        // 3. Modal backdrop firewall when Confirm/Radial is open.
        if app.confirm().is_some() || app.radial().is_some() {
            return PointerDispatchResult::empty(app, "noop", top_hit);
        }

        // 4. Inside an active Lens: route Soundstage Width & Waveform Zoom/Pan,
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
                            Some(HitTarget::LensHandle(
                                LensHandle::Point2d(index) | LensHandle::BusStrip(index),
                            )) if *role == BusRole::Master => Some(index),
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
                            return PointerDispatchResult::handled(
                                out,
                                "wheel_soundstage_width",
                                top_hit,
                            );
                        }
                    }
                    LensBodyView::WaveformSlice(wv) => {
                        let out =
                            self.wheel_waveform_slice(pos, dx, dy, mods, app, view, wv, viewport);
                        return PointerDispatchResult::handled(
                            out,
                            "wheel_sampler_viewport",
                            top_hit,
                        );
                    }
                    _ => {}
                }
            }
            return PointerDispatchResult::empty(app, "lens_firewalled", top_hit);
        }

        // 5. Map mode: cursor-anchored continuous zoom (`CAM_ZOOM_MIN..CAM_ZOOM_MAX`) keeping world point stationary!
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
        let factor = (1.0 + delta as f32).clamp(PINCH_MIN_FACTOR, PINCH_MAX_FACTOR);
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
                return PointerDispatchResult::ui_only(app, true, true, "pop_radial", None);
            }
            if app.modals().is_open() {
                app.close_modal();
                self.radial_screen_override = None;
                return PointerDispatchResult::ui_only(app, true, true, "close_modal", None);
            }
            if app.pop_lens() {
                return PointerDispatchResult::ui_only(app, true, true, "pop_lens", None);
            }
            PointerDispatchResult::empty(app, "noop", None)
        } else {
            if let Some(frame) = app.starfield_mut().forward_lens() {
                app.commit_center(frame.node_id);
                let proj = app.project_arc();
                app.lens_mut().on_enter_node(&proj, frame.node_id);
                return PointerDispatchResult::ui_only(app, true, true, "forward_lens", None);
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
                    return PointerDispatchResult::ui_only(app, false, false, "down", top_hit);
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
            return PointerDispatchResult::ui_only(app, true, true, "close_modal", top_hit);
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
                return PointerDispatchResult::ui_only(app, true, true, "pop_radial", top_hit);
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
                return PointerDispatchResult::ui_only(
                    app,
                    false,
                    true,
                    "open_context_radial",
                    top_hit,
                );
            }
            let stack = hits.hit_test_all(pos[0], pos[1]);
            effective_hit = stack
                .into_iter()
                .find(|t| !matches!(t, HitTarget::ModalBackdrop | HitTarget::RadialPetal(_)));
            app.close_modal();
            self.radial_screen_override = None;
        }

        if !matches!(effective_hit, Some(HitTarget::CornerMoon { .. })) {
            app.starfield_mut().clear_moon_focus();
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
            Some(HitTarget::FoldedGroup(gid)) | Some(HitTarget::GroupHaloFold(gid)) => {
                Some(ContextRadialTarget::Node {
                    endpoint: ClusterEndpoint::FoldedGroup(gid),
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
            Some(HitTarget::RibbonStage(stage_idx)) => {
                view.arrangement_ribbon.spans.get(stage_idx).map(|sp| {
                    let below = [pos[0], (pos[1] + 56.0).min(viewport.bottom() - 80.0)];
                    override_anchor = Some(below);
                    ContextRadialTarget::Node {
                        endpoint: ClusterEndpoint::Node(sp.section_id),
                        anchor: below,
                    }
                })
            }
            Some(HitTarget::LensHandle(handle)) => match handle {
                LensHandle::NoteGate(idx) => {
                    Some(ContextRadialTarget::LensHandle(LensHandle::NoteEvent(idx)))
                }
                LensHandle::CurvePointPill(idx) => {
                    Some(ContextRadialTarget::LensHandle(LensHandle::Point2d(idx)))
                }
                LensHandle::SamplerLoopMode => {
                    Some(ContextRadialTarget::LensHandle(LensHandle::LoopRegion))
                }
                LensHandle::Sculpt
                | LensHandle::PhraseGhosts
                | LensHandle::PhraseCompose
                | LensHandle::TupletOption(_)
                | LensHandle::TupletBackdrop => Some(ContextRadialTarget::Node {
                    endpoint: ClusterEndpoint::Node(app.starfield().center_id),
                    anchor: pos,
                }),
                other => Some(ContextRadialTarget::LensHandle(other)),
            },
            Some(HitTarget::LensStage) => Some(ContextRadialTarget::Node {
                endpoint: ClusterEndpoint::Node(app.starfield().center_id),
                anchor: pos,
            }),
            Some(HitTarget::EmptySky) => {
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
            PointerDispatchResult::handled(out, "open_context_radial", effective_hit)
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
            return PointerDispatchResult::ui_only(app, true, true, "pop_radial", top_hit);
        }

        match top_hit {
            // -----------------------------------------------------------------
            // 1. Modal Overlay Targets (`RadialPetal`, `SheetControl`, `ConfirmAction`, `ModalBackdrop`)
            // -----------------------------------------------------------------
            Some(HitTarget::RadialPetal(idx)) => {
                if app.radial().is_none() {
                    if let Some(out) = self.try_click_compose_petal(idx, app, view) {
                        return out;
                    }
                    return PointerDispatchResult::empty(app, "noop", top_hit);
                }
                match app.pointer_activate_radial_petal(idx) {
                    RadialActivateResult::NoRadial => {
                        PointerDispatchResult::empty(app, "noop", top_hit)
                    }
                    RadialActivateResult::OpenedSubRing => PointerDispatchResult::ui_only(
                        app,
                        true,
                        true,
                        "click_radial_subring",
                        top_hit,
                    ),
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
                        PointerDispatchResult::ui_only(
                            app,
                            true,
                            true,
                            "click_radial_petal",
                            top_hit,
                        )
                        .with_grab(Some(true))
                    }
                    RadialActivateResult::ExecutedAndClosed(out) => {
                        self.sync_modal_state(app.radial().is_some());
                        PointerDispatchResult::handled(*out, "click_radial_petal", top_hit)
                    }
                }
            }
            Some(HitTarget::ConfirmAction(button)) => {
                let out = app.pointer_confirm_button(button);
                let effect = match button {
                    ConfirmButton::Accept => "confirm_accept",
                    ConfirmButton::SaveAndContinue => "confirm_save_and_continue",
                    ConfirmButton::Cancel => "confirm_cancel",
                };
                PointerDispatchResult::handled(out, effect, top_hit)
            }
            Some(HitTarget::ProvenanceAction(action)) => {
                let out = app.pointer_provenance_action(action);
                PointerDispatchResult::handled(out, "click_provenance_action", top_hit)
            }
            Some(HitTarget::SheetControl(control)) => {
                self.handle_sheet_control_click(control, is_dbl, app, top_hit)
            }
            Some(HitTarget::ModalBackdrop) => {
                if app.radial().is_some() {
                    app.pointer_pop_or_close_radial();
                    self.sync_modal_state(app.radial().is_some());
                    PointerDispatchResult::ui_only(app, true, true, "pop_radial", top_hit)
                } else {
                    app.close_modal();
                    PointerDispatchResult::ui_only(app, true, true, "close_modal", top_hit)
                }
            }

            // -----------------------------------------------------------------
            // 2. Global Chrome, Arrangement Ribbon & Corner Moons
            // -----------------------------------------------------------------
            Some(HitTarget::ChromeControl(slot)) => {
                let out = app.pointer_click_chrome(slot);
                self.sync_modal_state(app.radial().is_some());
                PointerDispatchResult::handled(out, "click_chrome", top_hit)
            }
            Some(HitTarget::RibbonStage(stage_idx)) => {
                if mods.alt {
                    let out = app.pointer_alt_click_ribbon_stage(stage_idx);
                    PointerDispatchResult::handled(out, "alt_click_ribbon_vamp", top_hit)
                } else if is_dbl {
                    let out = app.pointer_dblclick_ribbon_stage(stage_idx);
                    PointerDispatchResult::handled(out, "dblclick_ribbon_orbit", top_hit)
                } else {
                    let local_frac = top_region
                        .and_then(|r| match r.shape {
                            HitShape::Rect(sr) if sr.w > 1.0 => {
                                Some(((pos[0] - sr.x) / sr.w).clamp(0.0, 1.0))
                            }
                            _ => None,
                        })
                        .unwrap_or(0.0);
                    let out = app.pointer_click_ribbon_stage(stage_idx, local_frac);
                    self.active = Some(ActivePointerSession::RibbonScrub { origin_x: pos[0] });
                    PointerDispatchResult::handled(out, "click_ribbon_stage", top_hit)
                }
            }
            Some(HitTarget::CornerMoon { quadrant, index }) => {
                let out = app.pointer_click_corner_moon(quadrant, index, is_dbl);
                let effect = if is_dbl {
                    "dblclick_corner_moon"
                } else {
                    "click_corner_moon"
                };
                PointerDispatchResult::handled(out, effect, top_hit)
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
                PointerDispatchResult::ui_only(app, false, true, "patch_cord_preview", top_hit)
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
                PointerDispatchResult::handled(out, effect, top_hit)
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
                        return PointerDispatchResult::handled(out, "open_context_radial", top_hit);
                    }
                    app.set_hovered_wire(Some(w.wire_id));
                    return PointerDispatchResult::ui_only(app, true, true, "click_wire", top_hit);
                }
                PointerDispatchResult::empty(app, "noop", top_hit)
            }
            Some(HitTarget::FoldedGroup(gid)) => {
                let shift_focus = mods.shift && !is_dbl;
                let out = app.pointer_click_node(gid, shift_focus, is_dbl);
                let effect = if is_dbl {
                    "dblclick_folded_group"
                } else if shift_focus {
                    "shift_focus_folded_group"
                } else {
                    "click_folded_group"
                };
                PointerDispatchResult::handled(out, effect, top_hit)
            }
            Some(HitTarget::GroupHaloFold(gid)) => {
                let out = app.pointer_toggle_group_fold(gid);
                PointerDispatchResult::handled(out, "click_group_halo_fold", top_hit)
            }
            Some(HitTarget::EmptySky) => {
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
                PointerDispatchResult::ui_only(app, false, false, "empty_sky", top_hit)
            }

            // -----------------------------------------------------------------
            // 4. Graphic Lens Handles & Stage
            // -----------------------------------------------------------------
            Some(HitTarget::LensHandle(handle)) => self.handle_lens_handle_down(
                pos, handle, is_dbl, mods, app, view, top_region, viewport,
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
                    return PointerDispatchResult::ui_only(
                        app,
                        false,
                        true,
                        "open_context_radial",
                        top_hit,
                    );
                }
                if flick.crossed_in_ring {
                    if let Some(petal_idx) = flick.highlighted_petal {
                        let petal_hit = Some(HitTarget::RadialPetal(petal_idx));
                        match app.pointer_activate_radial_petal(petal_idx) {
                            RadialActivateResult::ExecutedAndClosed(out) => {
                                self.sync_modal_state(app.radial().is_some());
                                return PointerDispatchResult::handled(
                                    *out,
                                    "marking_flick_execute",
                                    petal_hit,
                                );
                            }
                            RadialActivateResult::SelectedParam => {
                                return PointerDispatchResult::ui_only(
                                    app,
                                    true,
                                    true,
                                    "marking_flick_select",
                                    petal_hit,
                                );
                            }
                            RadialActivateResult::OpenedSubRing => {
                                return PointerDispatchResult::ui_only(
                                    app,
                                    true,
                                    true,
                                    "marking_flick_subring",
                                    petal_hit,
                                );
                            }
                            RadialActivateResult::NoRadial => {}
                        }
                    }
                }
                let effect = if flick.subrings_entered > 0 {
                    "marking_flick_subring"
                } else {
                    "up"
                };
                PointerDispatchResult::ui_only(app, false, true, effect, top_hit)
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
                    return PointerDispatchResult::handled(
                        out,
                        "connect_ports",
                        Some(HitTarget::Node(other_node)),
                    );
                }
                PointerDispatchResult::ui_only(app, false, true, "cancel_patch_cord", top_hit)
            }
            (PointerButtonKind::Left, ActivePointerSession::RibbonScrub { .. }) => {
                PointerDispatchResult::ui_only(app, false, false, "up", top_hit)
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
                PointerDispatchResult::ui_only(
                    app,
                    false,
                    drag.started_gesture,
                    "up",
                    drag.initial_target.or(top_hit),
                )
                .with_grab(release_grab)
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
                PointerDispatchResult::ui_only(app, mutated, true, effect, target)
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
                PointerDispatchResult::ui_only(app, false, true, "patch_cord_preview", target)
            }
            ActivePointerSession::RibbonScrub { origin_x } => {
                let mut out = AppOutcome::default();
                let mut hit_span = None;
                if (pos[0] - *origin_x).abs() >= DRAG_START_SLOP_PX {
                    for reg in hits.regions().iter().rev() {
                        if let (HitTarget::RibbonStage(idx), HitShape::Rect(sr)) =
                            (reg.target, reg.shape)
                        {
                            if pos[0] >= sr.x && pos[0] <= sr.right() && sr.w > 1.0 {
                                let frac = ((pos[0] - sr.x) / sr.w).clamp(0.0, 1.0);
                                out = app.pointer_scrub_ribbon_stage(idx, frac);
                                hit_span = Some(HitTarget::RibbonStage(idx));
                                break;
                            }
                        }
                    }
                }
                self.active = Some(session);
                PointerDispatchResult::handled(out, "scrub_ribbon_stage", hit_span)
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
                        let zoom = app
                            .starfield()
                            .cam_zoom
                            .clamp(POINTER_CAM_ZOOM_MIN, POINTER_CAM_ZOOM_MAX);
                        app.starfield_mut().pan_by(-dx / zoom, -dy / zoom);
                        effect = "map_pan";
                    }
                    ContinuousDragKind::RadialSculpt { petal_idx } => {
                        if !drag.started_gesture {
                            app.begin_continuous_gesture();
                            drag.started_gesture = true;
                        }
                        let raw_delta =
                            (-dy + dx * RADIAL_SCULPT_HORIZ_WEIGHT) / RADIAL_SCULPT_SCRUB_PX;
                        out = app.pointer_scrub_radial_petal(
                            *petal_idx,
                            raw_delta
                                * if mods.shift {
                                    RADIAL_SCULPT_SHIFT_DAMP
                                } else {
                                    1.0
                                },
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
                        handle,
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
                            handle: *handle,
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
                                let next_midi = (i16::from(*init_midi) + d_semi)
                                    .clamp(0, i16::from(MAX_MIDI_PITCH))
                                    as u8;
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
                                let raw_dur = (*init_dur_tick as f32 + raw_ddur)
                                    .max(MIN_DUR_TICKS as f32)
                                    .round() as u32;
                                let next_dur = if mods.shift {
                                    raw_dur
                                } else {
                                    let g = ((*grid_ticks) / 2).max(MIN_DUR_TICKS);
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
                                *cur_vel = (*cur_vel - (dy * prec) / lane_h.max(40.0))
                                    .clamp(MIN_NOTE_VELOCITY, 1.0);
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
                    ContinuousDragKind::OrbitArc {
                        part_index,
                        is_end,
                        center,
                        section_steps,
                    } => {
                        let angle = (pos[1] - center[1]).atan2(pos[0] - center[0]);
                        let frac = ((angle + FRAC_PI_2).rem_euclid(TAU)) / TAU;
                        let total = f32::from((*section_steps).max(1));
                        let raw_step = (frac * total).round();
                        let snap = if mods.shift { 1.0 } else { 4.0 };
                        let snapped = ((raw_step / snap).round() * snap).clamp(0.0, total) as u16;
                        // Allow dragging near 12 o'clock on the End handle to snap cleanly to full `section_steps`.
                        let target_step = if *is_end && snapped == 0 && frac > 0.5 {
                            *section_steps
                        } else {
                            snapped
                        };
                        out = app.pointer_lens_action(LensPointerOp::OrbitArcDrag {
                            part_index: *part_index,
                            is_end: *is_end,
                            step: target_step,
                        });
                        effect = "drag_orbit_arc";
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
        handle: LensHandle,
        is_dbl: bool,
        mods: PointerMods,
        app: &mut App,
        view: &WorkspaceView,
        top_region: Option<&crate::hit::HitRegion>,
        viewport: Rect,
    ) -> PointerDispatchResult {
        let top_hit = Some(HitTarget::LensHandle(handle));

        // 1. Immediate Lens toolbar/prompt capsule actions (dispatched directly via `cadence-app`
        //    without arming coordinate drags).
        if matches!(
            handle,
            LensHandle::Sculpt
                | LensHandle::PhraseGhosts
                | LensHandle::PhraseCompose
                | LensHandle::TupletOption(_)
                | LensHandle::TupletBackdrop
                | LensHandle::SamplerLoopMode
                | LensHandle::CurvePointPill(_)
        ) {
            let out = app.pointer_lens_action(LensPointerOp::ClickHandle {
                handle,
                double_click: is_dbl,
            });
            let (mutated, redraw, effect) = match handle {
                LensHandle::Sculpt => (true, true, "open_context_radial"),
                LensHandle::PhraseGhosts => (true, true, "toggle_phrase_ghosts"),
                LensHandle::PhraseCompose => (true, true, "toggle_phrase_compose"),
                LensHandle::TupletOption(_) => (true, true, "click_tuplet_option"),
                LensHandle::TupletBackdrop => (false, false, "tuplet_prompt_backdrop"),
                LensHandle::SamplerLoopMode => (true, true, "cycle_sampler_loop_mode"),
                LensHandle::CurvePointPill(_) => (
                    true,
                    true,
                    if is_dbl {
                        "dblclick_lens_handle"
                    } else {
                        "click_lens_handle"
                    },
                ),
                _ => unreachable!(),
            };
            return PointerDispatchResult {
                outcome: out,
                handled: true,
                mutated,
                redraw,
                effect,
                target: top_hit,
                cursor_grab_change: None,
            };
        }

        let out = app.pointer_lens_action(LensPointerOp::ClickHandle {
            handle,
            double_click: is_dbl,
        });

        let base_effect = if is_dbl {
            "dblclick_lens_handle"
        } else {
            "click_lens_handle"
        };

        // On double-click (which dives into child Lens, deletes a note, etc.), do not arm a drag.
        if is_dbl {
            return PointerDispatchResult::handled(out, base_effect, top_hit);
        }

        let Some(lens) = &view.lens else {
            return PointerDispatchResult::handled(out, base_effect, top_hit);
        };

        let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
        let stage = workspace_lens_stage_rect(view, viewport, &ui);
        let (_, lens_body) = lens_header_and_body_rects(stage, &ui);
        let region_rect = top_region.and_then(|r| match r.shape {
            HitShape::Rect(rc) => Some(rc),
            _ => None,
        });
        let hit_is_circle = top_region.is_some_and(|r| matches!(r.shape, HitShape::Circle { .. }));

        let drag_setup: Option<(ContinuousDragKind, bool)> = match (&lens.body, handle) {
            (
                LensBodyView::ConductorOrbit(ov),
                LensHandle::OrbitArcStart(idx) | LensHandle::OrbitArcEnd(idx),
            ) => {
                let is_end = matches!(handle, LensHandle::OrbitArcEnd(_));
                let sec_steps = ov.parts.get(idx).map_or(16, |p| p.section_steps.max(1));
                let center =
                    crate::canvas::lenses::conductor_orbit_center(lens_body, !ov.pins.is_empty());
                Some((
                    ContinuousDragKind::OrbitArc {
                        part_index: idx,
                        is_end,
                        center,
                        section_steps: sec_steps,
                    },
                    false,
                ))
            }
            (
                LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
                    role,
                    pan_norm,
                    gain_norm,
                    bus_strips,
                    inserts,
                    ..
                }),
                LensHandle::Point2d(idx) | LensHandle::BusStrip(idx),
            ) if matches!(handle, LensHandle::Point2d(_))
                || (*role == BusRole::Master && idx < bus_strips.len() && hit_is_circle) =>
            {
                if *role == BusRole::Master {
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
                    let (field_w, field_h) =
                        BusHubArcLayout::compute(lens_body, inserts.len()).drag_spans();
                    Some((
                        ContinuousDragKind::SoundstageOrb {
                            strip_index: None,
                            cur_pan_norm: *pan_norm,
                            cur_gain_norm: *gain_norm,
                            field_w,
                            field_h,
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
                LensHandle::Fader(_)
                | LensHandle::BusCore
                | LensHandle::SendBar(_)
                | LensHandle::BusFeeder(_),
            ) => {
                let init_norm = match handle {
                    LensHandle::SendBar(idx) => sends.get(idx).map_or(0.5, |s| s.amount_norm),
                    LensHandle::BusFeeder(idx) => feeders.get(idx).map_or(1.0, |f| f.trim_norm),
                    LensHandle::Fader(idx) if *role == BusRole::Master => {
                        bus_strips.get(idx).map_or(*gain_norm, |s| s.gain_norm)
                    }
                    _ => *gain_norm,
                };
                let horiz = matches!(handle, LensHandle::SendBar(_) | LensHandle::BusFeeder(_))
                    .then(|| region_rect.map_or(FADER_VERTICAL_SENSITIVITY_PX, |r| r.w));
                let lock_1d = matches!(handle, LensHandle::Fader(_) | LensHandle::BusCore);
                Some((
                    ContinuousDragKind::BusFader {
                        handle,
                        cur_norm: init_norm.clamp(0.0, 1.0),
                        horizontal_span: horiz,
                    },
                    lock_1d,
                ))
            }
            (
                LensBodyView::SoundstageMacro(SoundstageMacroLensView::Macro { base_norm, .. }),
                LensHandle::Fader(_),
            ) => Some((
                ContinuousDragKind::BusFader {
                    handle,
                    cur_norm: base_norm.clamp(0.0, 1.0),
                    horizontal_span: None,
                },
                true,
            )),
            (
                LensBodyView::BodeEq(dsp_view)
                | LensBodyView::TransferGr(dsp_view)
                | LensBodyView::SpaceTapModal(dsp_view)
                | LensBodyView::Oscilloscope(dsp_view),
                LensHandle::Point2d(idx),
            ) => {
                let (xn, yn) = initial_dsp_2d_base_norms(&dsp_view.plot, idx);
                let has_gr =
                    matches!(lens.body, LensBodyView::TransferGr(_)) && dsp_view.plot.show_gr_meter;
                let dsp_layout = DspStageLayout::compute(
                    lens_body,
                    has_gr,
                    !has_gr && dsp_view.plot.show_level_meter,
                );
                let plot_rect = if matches!(lens.body, LensBodyView::Oscilloscope(_)) {
                    let (scope_r, contour_r) =
                        dsp_layout.oscilloscope_split_rects(dsp_view.curve_samples.len() >= 2);
                    contour_r.unwrap_or(scope_r)
                } else {
                    dsp_layout.plot
                };
                Some((
                    ContinuousDragKind::Dsp2d {
                        handle_index: idx,
                        cur_x_norm: xn,
                        cur_y_norm: yn,
                        plot_w: plot_rect.w,
                        plot_h: plot_rect.h,
                    },
                    false,
                ))
            }
            (LensBodyView::AdsrCurve(cv), LensHandle::Point2d(idx)) => {
                let has_lvl = cv.dsp.as_ref().is_some_and(|d| d.show_level_meter);
                let plot = DspStageLayout::compute(lens_body, false, has_lvl).plot;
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
                    let max_step = resolve_curve_max_steps(cv);
                    let (sn, vn) = cv.points.get(idx).map_or((0.5, 0.5), |pt| {
                        (
                            (pt.step_pos / max_step).clamp(0.0, 1.0),
                            curve_value_to_norm(pt.value, cv.value_bounds),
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
            (LensBodyView::WaveformSlice(wv), LensHandle::Slice(idx)) => {
                let wave_inner =
                    WaveformSliceLayout::compute(lens_body, wv.view_start, wv.view_end).inner;
                Some((
                    ContinuousDragKind::SamplerMarker {
                        slice_index: Some(idx),
                        is_end: false,
                        is_loop: false,
                        wave_rect: wave_inner,
                        view_start: wv.view_start,
                        view_end: wv.view_end,
                    },
                    false,
                ))
            }
            (
                LensBodyView::PhraseBloom(pv),
                LensHandle::NoteEvent(idx) | LensHandle::NoteGate(idx),
            ) => pv.spans.get(idx).map(|sp| {
                let layout = PhraseBloomLayout::compute(lens_body, pv);
                let span_geom = layout.span_geometry(sp);
                let mode = if mods.alt {
                    PhraseDragKind::Velocity {
                        cur_vel: sp.velocity,
                        lane_h: layout.vel_inner.h.max(40.0),
                    }
                } else if matches!(handle, LensHandle::NoteGate(_)) {
                    PhraseDragKind::GateRight {
                        init_dur_tick: span_geom.eff_gate_ticks,
                        grid_w: layout.pitch_grid.w,
                        total_ticks: layout.total_ticks,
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
                        row_h: layout.row_h.max(8.0),
                        grid_w: layout.pitch_grid.w,
                        total_ticks: layout.total_ticks,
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
            }),
            (LensBodyView::PolyrhythmMatrix(pm), LensHandle::Point2d(_)) => {
                let x_norm = pm.params.get(1).map_or(0.5, |p| p.base_norm);
                let y_norm = pm.params.first().map_or(0.5, |p| p.base_norm);
                Some((
                    ContinuousDragKind::Dsp2d {
                        handle_index: 0,
                        cur_x_norm: x_norm,
                        cur_y_norm: y_norm,
                        plot_w: (lens_body.w * 0.45).max(120.0),
                        plot_h: (lens_body.h * 0.60).max(120.0),
                    },
                    false,
                ))
            }
            (LensBodyView::TransformDiff(td), LensHandle::Point2d(_)) => {
                let x_norm = td.params.first().map_or(0.5, |p| p.base_norm);
                let y_norm = td.params.get(1).map_or(0.5, |p| p.base_norm);
                Some((
                    ContinuousDragKind::Dsp2d {
                        handle_index: 0,
                        cur_x_norm: x_norm,
                        cur_y_norm: y_norm,
                        plot_w: (lens_body.w * 0.36).max(140.0),
                        plot_h: (lens_body.h * 0.65).max(120.0),
                    },
                    false,
                ))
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

        PointerDispatchResult::handled(out, base_effect, top_hit).with_grab(grab_req)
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
        let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
        let stage = workspace_lens_stage_rect(view, viewport, &ui);
        let (_, lens_body) = lens_header_and_body_rects(stage, &ui);

        match &lens.body {
            LensBodyView::PhraseBloom(pv) => {
                let layout = PhraseBloomLayout::compute(lens_body, pv);

                // 1. Dragging in the bottom `VEL` lane scrubs the nearest span's velocity.
                let vel_plot = layout.vel_inner;
                if vel_plot.w > 8.0
                    && pos[0] >= vel_plot.x
                    && pos[0] <= vel_plot.right()
                    && pos[1] >= layout.vel_area.y
                    && pos[1] <= layout.vel_area.bottom()
                    && !pv.spans.is_empty()
                {
                    if let Some(best_idx) = layout.nearest_vel_span(pos[0], &pv.spans) {
                        let target_vel = layout.y_to_vel(pos[1]);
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
                        return PointerDispatchResult::handled(out, "drag_phrase_note", top_hit);
                    }
                }

                // 2. Inside the 960 PPQ Piano Roll grid: single-click moves cursor, double-click toggles note.
                let pitch_grid = layout.pitch_grid;
                if !pitch_grid.is_empty()
                    && pos[0] >= pitch_grid.x
                    && pos[0] <= pitch_grid.right()
                    && pos[1] >= pitch_grid.y
                    && pos[1] <= pitch_grid.bottom()
                {
                    let tick = layout.x_to_tick(pos[0]);
                    let midi_pitch = layout.y_to_midi(pos[1]);

                    if is_dbl {
                        let out = app.pointer_lens_action(LensPointerOp::PhraseToggleAt {
                            tick,
                            midi_pitch,
                        });
                        return PointerDispatchResult::handled(out, "toggle_phrase_note", top_hit);
                    }

                    let stride = pv.grid_ticks.max(1);
                    app.lens_mut().phrase_cursor_tick = (tick / stride) * stride;
                    app.lens_mut().phrase_cursor_midi = midi_pitch;
                    return PointerDispatchResult::ui_only(
                        app,
                        true,
                        true,
                        "move_phrase_cursor",
                        top_hit,
                    );
                }
            }
            LensBodyView::WaveformSlice(wv) => {
                let layout = WaveformSliceLayout::compute(lens_body, wv.view_start, wv.view_end);
                if let Some((is_loop, is_end)) = layout.nearest_boundary_marker(pos[0], pos[1], wv)
                {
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
                                wave_rect: layout.inner,
                                view_start: wv.view_start,
                                view_end: wv.view_end,
                            },
                        },
                    ));
                    return PointerDispatchResult::ui_only(
                        app,
                        false,
                        true,
                        "grab_sampler_marker",
                        top_hit,
                    );
                }
            }
            _ => {}
        }

        PointerDispatchResult::empty(app, "lens_firewalled", top_hit)
    }

    fn try_click_compose_petal(
        &self,
        idx: usize,
        app: &mut App,
        _view: &WorkspaceView,
    ) -> Option<PointerDispatchResult> {
        let out = app.pointer_click_compose_petal(idx)?;
        Some(PointerDispatchResult::handled(
            out,
            "click_compose_petal",
            Some(HitTarget::RadialPetal(idx)),
        ))
    }

    fn handle_sheet_control_click(
        &mut self,
        control: SheetControl,
        is_dbl: bool,
        app: &mut App,
        top_hit: Option<HitTarget>,
    ) -> PointerDispatchResult {
        match control {
            SheetControl::Card => {
                PointerDispatchResult::ui_only(app, false, false, "click_sheet_card", top_hit)
            }
            SheetControl::Close => {
                app.close_modal();
                PointerDispatchResult::ui_only(app, true, true, "close_modal", top_hit)
            }
            SheetControl::Tab(idx) => PointerDispatchResult::handled(
                app.pointer_sheet_select_tab(idx),
                "click_sheet_control",
                top_hit,
            ),
            SheetControl::Search => PointerDispatchResult::handled(
                app.pointer_sheet_focus_search(),
                "click_sheet_control",
                top_hit,
            ),
            SheetControl::AuditionToggle => PointerDispatchResult::handled(
                app.pointer_sheet_toggle_auto_audition(),
                "click_sheet_control",
                top_hit,
            ),
            SheetControl::ScopeTab(idx) => PointerDispatchResult::handled(
                app.pointer_sheet_select_scope(idx),
                "click_sheet_control",
                top_hit,
            ),
            SheetControl::FilterRow(idx) => PointerDispatchResult::handled(
                app.pointer_sheet_click_filter_row(idx, is_dbl),
                "click_sheet_control",
                top_hit,
            ),
            SheetControl::FormRow(idx) => PointerDispatchResult::handled(
                app.pointer_sheet_click_form_row(idx, None),
                "click_sheet_control",
                top_hit,
            ),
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
            let pan_delta = scroll * WAVEFORM_WHEEL_PAN_STEP;
            return app.pointer_lens_action(LensPointerOp::SamplerViewportWheel {
                zoom_delta: 0,
                pan_delta,
            });
        }

        let zoom_delta: i8 = if dy > 0.0 { 1 } else { -1 };
        let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
        let stage = workspace_lens_stage_rect(view, viewport, &ui);
        let (_, lens_body) = lens_header_and_body_rects(stage, &ui);
        let wave_inner = WaveformSliceLayout::compute(lens_body, wv.view_start, wv.view_end).inner;
        let u = if wave_inner.w > 1.0 {
            ((pos[0] - wave_inner.x) / wave_inner.w).clamp(0.0, 1.0)
        } else {
            0.5
        };

        let cur_pow = app.lens().waveform_zoom_power;
        let next_pow = if zoom_delta > 0 {
            (cur_pow + 1).min(WAVEFORM_MAX_ZOOM_POWER)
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

fn moon_corner_from_quadrant(quadrant: u8) -> cadence_app::starfield::MoonCorner {
    cadence_app::starfield::MoonCorner::from_index(quadrant)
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
