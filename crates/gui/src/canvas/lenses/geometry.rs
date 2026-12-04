//! Authoritative Render + Pointer geometry SPOT for all 11 Graphic Lenses.
//!
//! Consumed identically by `canvas::lenses::*`, [`crate::pointer::PointerController`],
//! and GPU/pointer integration tests so rendered coordinates and pointer hit/drag domains
//! never drift.

use crate::canvas::arrangement_ribbon::arrangement_ribbon_rect;
use crate::canvas::corner_moons::corner_moon_rect;
use crate::display::Rect;
use crate::metrics::UiMetrics;
use crate::widgets::jam_hud::JAM_HUD_H;
use cadence_app::lens::{
    DEFAULT_PHRASE_GRID_TICKS, PHRASE_DUR_QUARTER_TICKS, PHRASE_GRID_DUPLET_TICKS,
};
use cadence_app::view::prelude::{ClusterEndpoint, MoonCorner, SampleLoopMode};
use cadence_app::view::{
    AdsrCurveLensView, PhraseBloomLensView, PhraseSpanView, StarfieldNodeView,
    WaveformSliceLensView, WorkspaceView,
};

// =============================================================================
// GUI-Local Interactive Lens Handle Kinds (`>= 100`, disjoint from `0..=21`)
// =============================================================================

/// Lens header `[e] Sculpt` capsule button.
pub const LENS_HANDLE_SCULPT: u16 = 100;
/// `PhraseBloom` note right-edge gate resize zone (`gate_rect` right handle).
pub const LENS_HANDLE_NOTE_GATE: u16 = 101;
/// `WaveformSlice` toolbar `"Loop Off / Loop Fwd / Loop PingPong"` mode cycle pill.
pub const LENS_HANDLE_SAMPLER_LOOP_MODE: u16 = 102;
/// `PhraseBloom` toolbar `[B] Ghosts: ON/OFF` toggle pill.
pub const LENS_HANDLE_PHRASE_GHOSTS: u16 = 103;
/// `PhraseBloom` toolbar `[a] Compose` / `[Esc] Exit Compose` toggle pill.
pub const LENS_HANDLE_PHRASE_COMPOSE: u16 = 104;
/// `AdsrCurve` (`Curve`) top-bar breakpoint selector pill (selects without arming 2D drag).
pub const LENS_HANDLE_CURVE_POINT_PILL: u16 = 105;
/// `PhraseBloom` `/` Tuplet Subdivision Prompt option capsule (`index = 2..=5` or `0` for `Esc`).
pub const LENS_HANDLE_TUPLET_OPTION: u16 = 106;
/// `PhraseBloom` `/` Tuplet Subdivision Prompt bar backdrop (prevents click-through to piano roll).
pub const LENS_HANDLE_TUPLET_BACKDROP: u16 = 107;

// =============================================================================
// Shared Stage & Lens Envelope Constants
// =============================================================================

/// Target horizontal fraction of workspace occupied by the floating Lens stage.
pub const LENS_TARGET_W_FRAC: f32 = 0.80;
/// Target vertical fraction of workspace occupied by the floating Lens stage.
pub const LENS_TARGET_H_FRAC: f32 = 0.78;
/// Minimum horizontal clearance between tucked Corner Moons and the Lens stage.
pub const LENS_MOON_CLEARANCE_PX: f32 = 10.0;
/// Minimum vertical clearance below the floating Arrangement Ribbon.
pub const LENS_RIBBON_CLEARANCE_PX: f32 = 10.0;
/// Bottom margin below the floating Lens stage.
pub const LENS_BOTTOM_MARGIN_PX: f32 = 16.0;
/// Fallback minimum width fraction when viewport is ultra-narrow.
const LENS_MIN_SAFE_W_FRAC: f32 = 0.56;
/// Minimum horizontal viewport margin around the Lens stage.
const LENS_VIEWPORT_SIDE_MARGIN_PX: f32 = 16.0;
/// Top margin when the Arrangement Ribbon is hidden.
const LENS_TOP_FALLBACK_MARGIN_PX: f32 = 14.0;
/// Minimum usable stage height floor.
const LENS_MIN_STAGE_H_PX: f32 = 80.0;
/// Maximum fraction of workspace body height consumed by a docked Jam HUD.
pub const WORKSPACE_JAM_HUD_MAX_H_FRAC: f32 = 0.36;

/// Rounded corner radius of the floating Lens stage card.
pub const LENS_CORNER_RADIUS_PX: f32 = 14.0;
/// Height of the Lens header bar (`← Back to Map`, title, `[e] Sculpt`).
pub const LENS_HEADER_H_PX: f32 = 44.0;
/// Uniform inner body padding inside the Lens stage below the header bar.
pub const LENS_BODY_PAD_PX: f32 = 14.0;
/// Horizontal gap between split columns inside multi-column Lenses.
pub const LENS_COLUMN_GAP_PX: f32 = 14.0;
/// Base interactive hit radius around 2D plot handles.
pub const LENS_HANDLE_HIT_R_PX: f32 = 12.0;

/// Standard top parameter/metadata bar height inside full-stage Lenses.
pub const LENS_STAGE_TOP_BAR_H_PX: f32 = 26.0;
/// Standard centered whisper footer hint height inside full-stage Lenses.
pub const LENS_STAGE_FOOTER_H_PX: f32 = 16.0;
/// Vertical gap between the top parameter bar and the dark plot/stage card.
pub const LENS_STAGE_TOP_GAP_PX: f32 = 6.0;
/// Vertical gap between the dark plot/stage card and the footer hint.
pub const LENS_STAGE_FOOTER_GAP_PX: f32 = 4.0;

// =============================================================================
// PhraseBloom Constants
// =============================================================================

/// Top toolbar height in `PhraseBloom`.
pub const PHRASE_TOOLBAR_H_PX: f32 = 28.0;
/// Left pitch-label gutter width in `PhraseBloom`.
pub const PHRASE_GUTTER_W_PX: f32 = 50.0;
/// Top musical Bar/Beat ruler height in `PhraseBloom`.
pub const PHRASE_RULER_H_PX: f32 = 20.0;
/// Fraction of `roll_and_vel` height allocated to the bottom `VEL` lollipop lane.
pub const PHRASE_VEL_LANE_FRAC: f32 = 0.20;
/// Minimum clamped height of the `VEL` lollipop lane.
pub const PHRASE_VEL_MIN_H_PX: f32 = 62.0;
/// Maximum clamped height of the `VEL` lollipop lane.
pub const PHRASE_VEL_MAX_H_PX: f32 = 124.0;
/// Minimum visible semitone rows in `PhraseBloom`.
pub const PHRASE_VISIBLE_SEMITONES_MIN: usize = 20;
/// Maximum expanded semitone rows in `PhraseBloom` for wide-voicing phrases.
pub const PHRASE_VISIBLE_SEMITONES_MAX: usize = 30;
/// Semitone breathing margin (`+3` above and below) around active phrase span range.
const PHRASE_PITCH_WINDOW_MARGIN: usize = 6;
/// Right-edge note gate resize handle width (`px`).
pub const PHRASE_GATE_HANDLE_W_PX: f32 = 8.0;
/// Horizontal stem inset aligning velocity lollipops cleanly inside note left edges.
pub const PHRASE_VEL_STEM_X_OFFSET_PX: f32 = 2.5;
/// Top padding inside the `VEL` lollipop panel.
const PHRASE_VEL_TOP_INSET_PX: f32 = 8.0;
/// Total vertical padding inside the `VEL` lollipop panel (`top + bottom`).
const PHRASE_VEL_TOTAL_INSET_H_PX: f32 = 14.0;
/// Bottom status strip height inside `VEL` when `COMPOSE` radial is active.
pub const PHRASE_VEL_COMPOSE_STATUS_H_PX: f32 = 16.0;
/// Authoritative minimum note duration in ticks (`240 / 20 = 12`, matching `MIN_DUR_TICKS`).
pub const PHRASE_MIN_GATE_TICKS: u32 = DEFAULT_PHRASE_GRID_TICKS / 20;
/// Authoritative minimum note velocity clamp floor (`0.05`).
pub const MIN_NOTE_VELOCITY: f32 = 0.05;
/// Maximum MIDI note number (`127`).
pub const MAX_MIDI_PITCH: u8 = 127;

// =============================================================================
// WaveformSlice, DSP Stage & Soundstage Constants
// =============================================================================

/// Top toolbar height in `WaveformSlice`.
pub const WAVEFORM_TOOLBAR_H_PX: f32 = 30.0;
/// Overview minimap height in `WaveformSlice`.
pub const WAVEFORM_MINIMAP_H_PX: f32 = 32.0;
/// Vertical outer margin around the overview minimap (`+6.0 px`).
const WAVEFORM_MINIMAP_OUTER_PAD_PX: f32 = 6.0;
/// Time/frame ruler height in `WaveformSlice`.
pub const WAVEFORM_RULER_H_PX: f32 = 18.0;
/// Vertical gap below the time/frame ruler (`+2.0 px`).
const WAVEFORM_RULER_GAP_PX: f32 = 2.0;
/// Inner padding inside the main `WaveformSlice` peak envelope panel.
pub const WAVEFORM_INNER_INSET_PX: f32 = 6.0;
/// Horizontal grab tolerance (`px`) for sample trim and loop boundary markers.
pub const WAVEFORM_MARKER_GRAB_TOL_PX: f32 = 10.0;

/// Width of the right-hand calibrated Gain Reduction meter column in `TransferGr`.
pub const DSP_GR_STRIP_W_PX: f32 = 108.0;
/// Gap between the main Transfer Curve panel and the calibrated `GR` meter column.
pub const DSP_GR_STRIP_GAP_PX: f32 = 10.0;
/// Width reserved on the right inside a DSP stage when `show_level_meter` is active.
pub const DSP_LEVEL_METER_RESERVE_W_PX: f32 = 28.0;
/// Left gutter width for calibrated Y-axis labels across all 5 full-stage DSP Lenses.
pub const DSP_PLOT_Y_GUTTER_W_PX: f32 = 46.0;
/// Bottom gutter height for calibrated X-axis labels across all 5 full-stage DSP Lenses.
pub const DSP_PLOT_X_GUTTER_H_PX: f32 = 20.0;
/// Minimum full-plot height before `Oscilloscope` splits into top scope + bottom contour.
pub const OSCILLOSCOPE_SPLIT_MIN_H_PX: f32 = 190.0;
/// Top fraction allocated to the live zero-crossing oscilloscope when split.
const OSCILLOSCOPE_TOP_FRAC: f32 = 0.56;
/// Default fallback step horizon for `Curve` nodes when no explicit length metadata is present.
const DEFAULT_CURVE_STEPS: f32 = 16.0;

/// Width fraction of the `Master Out` console allocated to the 2D Soundstage & Confluence field.
pub const MASTER_STAGE_W_FRAC: f32 = 0.655;
/// East corridor width fraction inside the `Master Out` soundstage panel.
pub const MASTER_CONFLUENCE_CORRIDOR_FRAC: f32 = 0.21;
/// Minimum width of the `Master Out` confluence corridor.
pub const MASTER_CONFLUENCE_CORRIDOR_MIN_W: f32 = 114.0;
/// Maximum width of the `Master Out` confluence corridor.
pub const MASTER_CONFLUENCE_CORRIDOR_MAX_W: f32 = 162.0;

/// West feeder column width fraction inside `Group` / `Return` Bus Confluence.
pub const BUS_WEST_W_FRAC: f32 = 0.34;
/// Center hub column width fraction inside `Group` / `Return` Bus Confluence.
pub const BUS_CENTER_W_FRAC: f32 = 0.36;
/// Visual minimum vertical arc fraction on the semicircular Bus Soundstage Hub (`gain_norm = 0.0`).
pub const BUS_HUB_ARC_MIN_Y_FRAC: f32 = 0.18;
/// Visual maximum vertical arc fraction on the semicircular Bus Soundstage Hub (`gain_norm = 1.0`).
pub const BUS_HUB_ARC_MAX_Y_FRAC: f32 = 0.88;
/// Horizontal pan radius scale inside the semicircular Bus Soundstage Hub.
pub const BUS_HUB_PAN_ARC_SCALE: f32 = 0.82;

// =============================================================================
// Workspace & Stage Envelope Helpers
// =============================================================================

/// Compute the workspace body [`Rect`] inside `viewport` after subtracting top chrome,
/// bottom status/hint chrome, and any open docked Jam HUD (`lib.rs` & `pointer.rs` SPOT).
pub fn workspace_body_rect(view: &WorkspaceView, viewport: Rect, ui: &UiMetrics) -> Rect {
    let (_, rem) = viewport.split_top(ui.top_chrome_h);
    let footer_h =
        if view.show_key_hints || view.status_banner.is_some() || view.status_toast.is_some() {
            ui.bottom_chrome_h
        } else {
            0.0
        };
    let (mut body_rect, _) = rem.split_bottom(footer_h);
    if view.jam_hud.is_some() {
        let jh = JAM_HUD_H.min(body_rect.h * WORKSPACE_JAM_HUD_MAX_H_FRAC);
        body_rect = body_rect.split_bottom(jh).0;
    }
    body_rect
}

/// Compute the centered full-stage Lens [`Rect`] inside `workspace`, guaranteed to have
/// `0.0 px` overlap with the 4 tucked Corner Moons and the floating Arrangement Ribbon.
pub fn lens_stage_rect(workspace: Rect, ribbon_visible: bool, ui: &UiMetrics) -> Rect {
    if workspace.is_empty() {
        return Rect::default();
    }
    let tl = corner_moon_rect(workspace, MoonCorner::TopLeft, true, ui);
    let tr = corner_moon_rect(workspace, MoonCorner::TopRight, true, ui);
    let left_safe = tl.right() + LENS_MOON_CLEARANCE_PX;
    let right_safe = tr.x - LENS_MOON_CLEARANCE_PX;
    let max_w = (right_safe - left_safe).max(workspace.w * LENS_MIN_SAFE_W_FRAC);
    let stage_w = (workspace.w * LENS_TARGET_W_FRAC)
        .min(max_w)
        .min((workspace.w - LENS_VIEWPORT_SIDE_MARGIN_PX).max(0.0));

    let top_safe = if ribbon_visible {
        let rr = arrangement_ribbon_rect(workspace, true, ui);
        if !rr.is_empty() {
            rr.bottom() + LENS_RIBBON_CLEARANCE_PX
        } else {
            workspace.y + LENS_TOP_FALLBACK_MARGIN_PX
        }
    } else {
        workspace.y + LENS_TOP_FALLBACK_MARGIN_PX
    };
    let bottom_safe =
        (workspace.bottom() - LENS_BOTTOM_MARGIN_PX).max(top_safe + LENS_MIN_STAGE_H_PX);
    let max_h = (bottom_safe - top_safe).max(0.0);
    let stage_h = (workspace.h * LENS_TARGET_H_FRAC).min(max_h);

    let x = workspace.x + (workspace.w - stage_w) * 0.5;
    let y = top_safe + (max_h - stage_h) * 0.5;
    Rect::new(x, y, stage_w, stage_h)
}

/// Compute the active Lens stage [`Rect`] directly from [`WorkspaceView`] and `viewport`.
#[inline]
pub fn workspace_lens_stage_rect(view: &WorkspaceView, viewport: Rect, ui: &UiMetrics) -> Rect {
    let body_rect = workspace_body_rect(view, viewport, ui);
    lens_stage_rect(body_rect, view.arrangement_ribbon.visible, ui)
}

/// Split `stage` into `(header_rect, padded_body_rect)`.
#[inline]
pub fn lens_header_and_body_rects(stage: Rect) -> (Rect, Rect) {
    let (header, rest) = stage.split_top(LENS_HEADER_H_PX);
    (header, rest.inset(LENS_BODY_PAD_PX, LENS_BODY_PAD_PX))
}

/// Split a Lens `body` into `(top_bar, stage_outer, footer_rect)` for full-stage Lenses.
#[inline]
pub fn stage_top_body_footer_rects(body: Rect, min_stage_h: f32) -> (Rect, Rect, Rect) {
    let (top_bar, rest) = body.split_top(LENS_STAGE_TOP_BAR_H_PX);
    let stage_outer = Rect::new(
        rest.x,
        rest.y + LENS_STAGE_TOP_GAP_PX,
        rest.w,
        (rest.h - LENS_STAGE_FOOTER_H_PX - (LENS_STAGE_TOP_GAP_PX + LENS_STAGE_FOOTER_GAP_PX))
            .max(min_stage_h),
    );
    let footer_rect = Rect::new(
        rest.x,
        stage_outer.bottom() + LENS_STAGE_FOOTER_GAP_PX,
        rest.w,
        LENS_STAGE_FOOTER_H_PX,
    );
    (top_bar, stage_outer, footer_rect)
}

// =============================================================================
// 1. PhraseBloom Geometry SPOT
// =============================================================================

/// Precomputed horizontal & vertical span geometry for one [`PhraseSpanView`].
#[derive(Clone, Copy, Debug)]
pub struct PhraseSpanGeometry {
    pub nx: f32,
    pub slot_w: f32,
    pub gate_w: f32,
    pub eff_gate_ticks: u32,
    pub top_y: f32,
    pub bot_y: f32,
    pub lead_cy: f32,
    pub has_visible: bool,
}

/// Shared layout & coordinate mapping for the `PhraseBloom` 960 PPQ Piano Roll & Velocity Lane.
#[derive(Clone, Copy, Debug)]
pub struct PhraseBloomLayout {
    pub toolbar: Rect,
    pub roll_area: Rect,
    pub pitch_gutter: Rect,
    pub ruler_bar: Rect,
    pub pitch_grid: Rect,
    pub vel_area: Rect,
    pub vel_inner: Rect,
    pub low_midi: u8,
    pub high_midi: u8,
    pub num_rows: usize,
    pub row_h: f32,
    pub total_ticks: u32,
}

impl PhraseBloomLayout {
    pub fn compute(body: Rect, v: &PhraseBloomLensView) -> Self {
        let (toolbar, roll_and_vel) = body.split_top(PHRASE_TOOLBAR_H_PX);
        let vel_h =
            (roll_and_vel.h * PHRASE_VEL_LANE_FRAC).clamp(PHRASE_VEL_MIN_H_PX, PHRASE_VEL_MAX_H_PX);
        let (roll_raw, vel_area) = roll_and_vel.split_bottom(vel_h);
        let roll_area = Rect::new(
            roll_raw.x,
            roll_raw.y + 4.0,
            roll_raw.w,
            (roll_raw.h - 8.0).max(48.0),
        );

        let (mut min_midi, mut max_midi) = (v.cursor_midi, v.cursor_midi);
        for sp in &v.spans {
            let pitches = if sp.midi_pitches.is_empty() {
                &sp.midi_notes
            } else {
                &sp.midi_pitches
            };
            for &m in pitches {
                min_midi = min_midi.min(m);
                max_midi = max_midi.max(m);
            }
        }
        if let Some(comp) = &v.compose_radial {
            min_midi = min_midi.min(comp.anchor_midi);
            max_midi = max_midi.max(comp.anchor_midi);
        }
        let span_semitones =
            usize::from(max_midi.saturating_sub(min_midi)) + PHRASE_PITCH_WINDOW_MARGIN;
        let visible_rows =
            span_semitones.clamp(PHRASE_VISIBLE_SEMITONES_MIN, PHRASE_VISIBLE_SEMITONES_MAX);
        let center_midi = ((u16::from(min_midi) + u16::from(max_midi)) / 2) as u8;
        let half_span = (visible_rows / 2) as u8;
        let low_midi = center_midi
            .saturating_sub(half_span)
            .min(MAX_MIDI_PITCH.saturating_sub(visible_rows as u8 - 1));
        let high_midi = (low_midi + visible_rows as u8 - 1).min(MAX_MIDI_PITCH);
        let num_rows = usize::from(high_midi - low_midi + 1).max(1);

        let (gutter_full, grid_full) = roll_area.split_left(PHRASE_GUTTER_W_PX);
        let (ruler_bar, pitch_grid) = grid_full.split_top(PHRASE_RULER_H_PX);
        let pitch_gutter = Rect::new(gutter_full.x, pitch_grid.y, gutter_full.w, pitch_grid.h);
        let row_h = pitch_grid.h / num_rows as f32;

        let status_h = if v.compose_radial.is_some() {
            PHRASE_VEL_COMPOSE_STATUS_H_PX
        } else {
            0.0
        };
        let vel_inner = Rect::new(
            pitch_grid.x,
            vel_area.y + PHRASE_VEL_TOP_INSET_PX,
            pitch_grid.w,
            (vel_area.h - PHRASE_VEL_TOTAL_INSET_H_PX - status_h).max(18.0),
        );

        Self {
            toolbar,
            roll_area,
            pitch_gutter,
            ruler_bar,
            pitch_grid,
            vel_area,
            vel_inner,
            low_midi,
            high_midi,
            num_rows,
            row_h,
            total_ticks: v.total_ticks.max(1),
        }
    }

    #[inline]
    pub fn tick_to_x(&self, tick: f32) -> f32 {
        self.pitch_grid.x + (tick / self.total_ticks as f32) * self.pitch_grid.w
    }

    #[inline]
    pub fn x_to_tick(&self, x: f32) -> u32 {
        if self.pitch_grid.w <= 0.0 {
            return 0;
        }
        let u = ((x - self.pitch_grid.x) / self.pitch_grid.w).clamp(0.0, 0.999_9);
        (u * self.total_ticks as f32).floor() as u32
    }

    #[inline]
    pub fn midi_to_row_y(&self, midi: u8) -> f32 {
        let clamped = midi.clamp(self.low_midi, self.high_midi);
        self.pitch_grid.y + f32::from(self.high_midi - clamped) * self.row_h
    }

    #[inline]
    pub fn y_to_midi(&self, y: f32) -> u8 {
        let row_idx = ((y - self.pitch_grid.y) / self.row_h.max(1.0))
            .floor()
            .clamp(0.0, (self.num_rows - 1) as f32) as u8;
        self.high_midi.saturating_sub(row_idx)
    }

    #[inline]
    pub fn vel_stem_x(&self, start_tick: u32) -> f32 {
        self.vel_inner.x
            + (start_tick as f32 / self.total_ticks as f32) * self.vel_inner.w
            + PHRASE_VEL_STEM_X_OFFSET_PX
    }

    #[inline]
    pub fn vel_to_head_y(&self, velocity: f32) -> (f32, f32) {
        let vh = (self.vel_inner.h * velocity.clamp(MIN_NOTE_VELOCITY, 1.0)).max(5.0);
        (self.vel_inner.bottom() - vh, vh)
    }

    #[inline]
    pub fn y_to_vel(&self, y: f32) -> f32 {
        (1.0 - (y - self.vel_inner.y) / self.vel_inner.h.max(1.0)).clamp(MIN_NOTE_VELOCITY, 1.0)
    }

    /// Find the closest span to `x` inside the velocity lane, accounting for `+2.5 px` stem offset.
    pub fn nearest_vel_span(&self, x: f32, spans: &[PhraseSpanView]) -> Option<usize> {
        spans
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let da = (self.vel_stem_x(a.start_tick) - x).abs();
                let db = (self.vel_stem_x(b.start_tick) - x).abs();
                da.total_cmp(&db)
            })
            .map(|(idx, _)| idx)
    }

    pub fn span_geometry(&self, sp: &PhraseSpanView) -> PhraseSpanGeometry {
        let total_f = self.total_ticks as f32;
        let nx = self.tick_to_x(sp.start_tick as f32);
        let max_w = (self.pitch_grid.right() - nx).max(4.0);
        let slot_w = ((sp.slot_dur_tick.max(1) as f32 / total_f) * self.pitch_grid.w)
            .max(6.0)
            .min(max_w);
        let eff_gate_f = (sp.gate_dur_tick.max(1) as f32)
            .max(sp.slot_dur_tick.max(1) as f32 * sp.gate_ratio.max(MIN_NOTE_VELOCITY));
        let gate_w = ((eff_gate_f / total_f) * self.pitch_grid.w)
            .max(4.0)
            .min(max_w);
        let pitches = if sp.midi_pitches.is_empty() {
            &sp.midi_notes
        } else {
            &sp.midi_pitches
        };
        let mut top_y = self.pitch_grid.bottom();
        let mut bot_y = self.pitch_grid.y;
        let mut lead_cy = self.pitch_grid.center()[1];
        let mut has_visible = false;
        let mut highest_vis = 0_u8;
        let nh = (self.row_h - 2.0).max(4.0);
        for &m in pitches {
            if m >= self.low_midi && m <= self.high_midi {
                let ny = self.midi_to_row_y(m) + 1.0;
                top_y = top_y.min(ny);
                bot_y = bot_y.max(ny + nh);
                if !has_visible || m >= highest_vis {
                    highest_vis = m;
                    lead_cy = ny + nh * 0.5;
                }
                has_visible = true;
            }
        }
        PhraseSpanGeometry {
            nx,
            slot_w,
            gate_w,
            eff_gate_ticks: eff_gate_f.round().max(PHRASE_MIN_GATE_TICKS as f32) as u32,
            top_y,
            bot_y,
            lead_cy,
            has_visible,
        }
    }

    /// Compute `(slot_rect, gate_rect, full_hit_rect, gate_resize_rect)` for a chord/note row.
    ///
    /// `gate_resize_rect` is anchored directly on `gate_rect.right()` so staccato notes
    /// (`gate_ratio < 1.0`, `gate_w < slot_w`) expose an exact, reachable gate-resize handle!
    #[inline]
    pub fn note_rects(&self, g: &PhraseSpanGeometry, midi: u8) -> (Rect, Rect, Rect, Rect) {
        let ny = self.midi_to_row_y(midi) + 1.0;
        let nh = (self.row_h - 2.0).max(4.5);
        let slot_rect = Rect::new(g.nx, ny, g.slot_w, nh);
        let gate_rect = Rect::new(g.nx, ny, g.gate_w, nh);
        let hit_rect = Rect::new(g.nx, ny, g.slot_w.max(g.gate_w), nh);
        let handle_w = PHRASE_GATE_HANDLE_W_PX.min(gate_rect.w * 0.40);
        let handle_x = (gate_rect.right() - handle_w).max(gate_rect.x);
        let gate_handle_rect = Rect::new(handle_x, ny, handle_w + 2.0, nh);
        (slot_rect, gate_rect, hit_rect, gate_handle_rect)
    }
}

/// Derive `(bars, beats_per_bar, ticks_per_beat)` cleanly across quarter-beat (`4/4`, `3/4`, `5/4`),
/// eighth-beat (`5/8`, `7/8`, `9/8`, `11/8`), and sixteenth-beat meters without assuming `960.0`!
pub fn infer_bar_beat_grid(total_ticks: u32, length_bars: u16) -> (usize, usize, f32) {
    let bars = usize::from(length_bars.max(1));
    let ticks_per_bar = (total_ticks.max(1) / bars as u32).max(1);
    let beat_ticks = if ticks_per_bar.is_multiple_of(PHRASE_DUR_QUARTER_TICKS) {
        PHRASE_DUR_QUARTER_TICKS
    } else if ticks_per_bar.is_multiple_of(PHRASE_GRID_DUPLET_TICKS) {
        PHRASE_GRID_DUPLET_TICKS
    } else if ticks_per_bar.is_multiple_of(DEFAULT_PHRASE_GRID_TICKS) {
        DEFAULT_PHRASE_GRID_TICKS
    } else {
        PHRASE_DUR_QUARTER_TICKS
    };
    let beats_per_bar = ((ticks_per_bar as f32 / beat_ticks as f32)
        .round()
        .clamp(1.0, 16.0)) as usize;
    let ticks_per_beat = (total_ticks.max(1) as f32 / (bars * beats_per_bar) as f32).max(1.0);
    (bars, beats_per_bar, ticks_per_beat)
}

// =============================================================================
// 2. WaveformSlice Geometry SPOT
// =============================================================================

/// Shared layout & frame-coordinate mapping for `WaveformSlice`.
#[derive(Clone, Copy, Debug)]
pub struct WaveformSliceLayout {
    pub toolbar: Rect,
    pub minimap_outer: Rect,
    pub mini_rect: Rect,
    pub ruler: Rect,
    pub wave_box: Rect,
    pub inner: Rect,
    pub view_start: usize,
    pub view_end: usize,
}

impl WaveformSliceLayout {
    pub fn compute(body: Rect, view_start: usize, view_end: usize) -> Self {
        let (toolbar, rest) = body.split_top(WAVEFORM_TOOLBAR_H_PX);
        let (minimap_outer, rest) =
            rest.split_top(WAVEFORM_MINIMAP_H_PX + WAVEFORM_MINIMAP_OUTER_PAD_PX);
        let (ruler, wave_box) = rest.split_top(WAVEFORM_RULER_H_PX + WAVEFORM_RULER_GAP_PX);
        let mini_rect = Rect::new(
            minimap_outer.x,
            minimap_outer.y + WAVEFORM_MINIMAP_OUTER_PAD_PX * 0.5,
            minimap_outer.w,
            WAVEFORM_MINIMAP_H_PX,
        );
        let inner = wave_box.inset(WAVEFORM_INNER_INSET_PX, WAVEFORM_INNER_INSET_PX);
        Self {
            toolbar,
            minimap_outer,
            mini_rect,
            ruler,
            wave_box,
            inner,
            view_start,
            view_end,
        }
    }

    #[inline]
    pub fn view_span(&self) -> f32 {
        self.view_end.saturating_sub(self.view_start).max(1) as f32
    }

    #[inline]
    pub fn frame_to_x(&self, frame: usize) -> f32 {
        let rel = (frame as f32 - self.view_start as f32) / self.view_span();
        self.inner.x + rel * self.inner.w
    }

    #[inline]
    pub fn x_to_frame(&self, x: f32) -> usize {
        let u = ((x - self.inner.x) / self.inner.w.max(1.0)).clamp(0.0, 1.0);
        self.view_start + (u * self.view_span()).round() as usize
    }

    /// Hit-test sample trim and active loop markers within `WAVEFORM_MARKER_GRAB_TOL_PX`,
    /// returning `Some((is_loop, is_end))`.
    pub fn nearest_boundary_marker(
        &self,
        x: f32,
        y: f32,
        wv: &WaveformSliceLensView,
    ) -> Option<(bool, bool)> {
        if self.inner.is_empty()
            || x < self.inner.x
            || x > self.inner.right()
            || y < self.inner.y
            || y > self.inner.bottom()
        {
            return None;
        }
        let mut candidates: [(f32, bool, bool); 4] = [
            ((x - self.frame_to_x(wv.sample_start)).abs(), false, false),
            ((x - self.frame_to_x(wv.sample_end)).abs(), false, true),
            (f32::INFINITY, true, false),
            (f32::INFINITY, true, true),
        ];
        if wv.loop_mode != SampleLoopMode::Off {
            candidates[2].0 = (x - self.frame_to_x(wv.loop_start)).abs();
            candidates[3].0 = (x - self.frame_to_x(wv.loop_end)).abs();
        }
        let &(dist, is_loop, is_end) = candidates.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
        (dist <= WAVEFORM_MARKER_GRAB_TOL_PX).then_some((is_loop, is_end))
    }
}

// =============================================================================
// 3. Full-Stage DSP & Curve Geometry SPOT (`BodeEq`, `Oscilloscope`, `TransferGr`,
//    `SpaceTapModal`, `AdsrCurve`)
// =============================================================================

/// Unified geometry layout for ALL 5 full-stage DSP & Modulation Lenses.
#[derive(Clone, Copy, Debug)]
pub struct DspStageLayout {
    pub top_bar: Rect,
    pub stage_outer: Rect,
    pub stage_rect: Rect,
    pub gr_panel: Option<Rect>,
    pub plot: Rect,
    pub footer_rect: Rect,
}

impl DspStageLayout {
    pub fn compute(body: Rect, has_gr_strip: bool, has_level_strip: bool) -> Self {
        let (top_bar, stage_outer, footer_rect) = stage_top_body_footer_rects(body, 120.0);
        let (stage_w, gr_panel) = if has_gr_strip {
            let sw = (stage_outer.w - DSP_GR_STRIP_W_PX - DSP_GR_STRIP_GAP_PX).max(160.0);
            let gp = Rect::new(
                stage_outer.x + sw + DSP_GR_STRIP_GAP_PX,
                stage_outer.y,
                DSP_GR_STRIP_W_PX,
                stage_outer.h,
            );
            (sw, Some(gp))
        } else {
            (stage_outer.w, None)
        };
        let stage_rect = Rect::new(stage_outer.x, stage_outer.y, stage_w, stage_outer.h);
        let right_pad = if !has_gr_strip && has_level_strip {
            14.0 + DSP_LEVEL_METER_RESERVE_W_PX
        } else {
            14.0
        };
        let plot = Rect::new(
            stage_rect.x + DSP_PLOT_Y_GUTTER_W_PX,
            stage_rect.y + 10.0,
            (stage_rect.w - DSP_PLOT_Y_GUTTER_W_PX - right_pad).max(80.0),
            (stage_rect.h - DSP_PLOT_X_GUTTER_H_PX - 16.0).max(60.0),
        );
        Self {
            top_bar,
            stage_outer,
            stage_rect,
            gr_panel,
            plot,
            footer_rect,
        }
    }

    /// Split `self.plot` into `(scope_plot, contour_plot)` for `Oscilloscope` Lenses.
    #[inline]
    pub fn oscilloscope_split_rects(&self, has_contour: bool) -> (Rect, Option<Rect>) {
        if has_contour && self.plot.h >= OSCILLOSCOPE_SPLIT_MIN_H_PX {
            let sh = (self.plot.h * OSCILLOSCOPE_TOP_FRAC).round();
            let (top_s, bot_s) = self.plot.split_top(sh);
            (
                Rect::new(top_s.x, top_s.y, top_s.w, (top_s.h - 6.0).max(60.0)),
                Some(Rect::new(
                    bot_s.x,
                    bot_s.y + 8.0,
                    bot_s.w,
                    (bot_s.h - 8.0).max(56.0),
                )),
            )
        } else {
            (self.plot, None)
        }
    }
}

/// Compute the inner 2D graphic plot [`Rect`] inside `lens_body` for any full-stage DSP Lens.
#[inline]
pub fn full_stage_dsp_plot_rect(
    lens_body: Rect,
    has_gr_strip: bool,
    has_level_strip: bool,
) -> Rect {
    DspStageLayout::compute(lens_body, has_gr_strip, has_level_strip).plot
}

/// Parse an explicit `"<N> steps"` / `"<N>st"` token from a formatted label when present.
pub fn parse_steps_from_label(label: &str) -> Option<f32> {
    let tokens: Vec<&str> = label
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter(|s| !s.is_empty())
        .collect();
    for (idx, tok) in tokens.iter().enumerate() {
        if let Some(num_str) = tok.strip_suffix("steps").or_else(|| tok.strip_suffix("st")) {
            if let Ok(v) = num_str.parse::<f32>() {
                if v >= 1.0 && v.is_finite() {
                    return Some(v);
                }
            }
        }
        if let Ok(v) = tok.parse::<f32>() {
            if v >= 1.0 && v.is_finite() {
                if let Some(next) = tokens.get(idx + 1) {
                    if next.eq_ignore_ascii_case("step")
                        || next.eq_ignore_ascii_case("steps")
                        || next.eq_ignore_ascii_case("st")
                    {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

/// Resolve `(vmin, vmax)` value bounds for a `Curve` node from `domain_label`.
#[inline]
pub fn curve_domain_bounds(domain_label: Option<&str>) -> (f32, f32) {
    match domain_label {
        Some(lbl) if lbl.contains("deg") => (-12.0, 12.0),
        Some(lbl) if lbl.starts_with('-') => (-1.0, 1.0),
        _ => (0.0, 1.0),
    }
}

/// Normalize a `Curve` breakpoint's native `value` into `[0.0, 1.0]` matching `CurveDomain::value_bounds`.
#[inline]
pub fn curve_value_to_norm(value: f32, domain_label: Option<&str>) -> f32 {
    let (vmin, vmax) = curve_domain_bounds(domain_label);
    let span = (vmax - vmin).max(1e-4);
    ((value - vmin) / span).clamp(0.0, 1.0)
}

/// Resolve the authoritative horizontal `length_steps` denominator for `AdsrCurveLensView` (`Curve`):
/// 1. Parse step count from `cv.clock_label` if formatted (e.g. `"Section · 8 steps"` / `"32 steps"`).
/// 2. Check `StarfieldNodeView` parameter chips (`ParamId(0)` = `"<N> steps"`) when `starfield_nodes` is available.
/// 3. Match non-trivial breakpoint positions against `cv.curve_samples` (`t = step_pos / length_steps`).
/// 4. Fall back cleanly to `max(DEFAULT_CURVE_STEPS, max_point_step)`.
pub fn resolve_curve_max_steps(
    cv: &AdsrCurveLensView,
    starfield_nodes: Option<&[StarfieldNodeView]>,
) -> f32 {
    let max_pt_step = cv.points.iter().map(|p| p.step_pos).fold(0.0_f32, f32::max);

    if let Some(lbl) = cv.clock_label.as_deref() {
        if let Some(steps) = parse_steps_from_label(lbl) {
            return steps.max(max_pt_step).max(1.0);
        }
    }

    if let Some(nodes) = starfield_nodes {
        if let Some(sn) = nodes
            .iter()
            .find(|n| n.endpoint == ClusterEndpoint::Node(cv.node_id))
        {
            if let Some(steps) = sn
                .params
                .first()
                .and_then(|p| parse_steps_from_label(&p.value_text))
                .or_else(|| parse_steps_from_label(&sn.summary_line))
            {
                return steps.max(max_pt_step).max(1.0);
            }
        }
    }

    // Analytical curve-sample alignment check when `curve_samples` has non-flat variation.
    if cv.curve_samples.len() >= 8 && cv.points.iter().any(|p| p.step_pos > 0.0) {
        let ys: Vec<f32> = cv.curve_samples.iter().map(|s| s[1]).collect();
        let y_min = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let y_max = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        if y_max - y_min > 0.04 {
            let sample_at = |u: f32| -> f32 {
                let pos = u.clamp(0.0, 1.0) * (cv.curve_samples.len() - 1) as f32;
                let i0 = (pos.floor() as usize).min(cv.curve_samples.len() - 1);
                let i1 = (i0 + 1).min(cv.curve_samples.len() - 1);
                let frac = pos - i0 as f32;
                cv.curve_samples[i0][1] * (1.0 - frac) + cv.curve_samples[i1][1] * frac
            };
            let min_cand = (max_pt_step.ceil() as u16).max(1);
            let mut best: Option<(f32, u16)> = None;
            for cand in [8_u16, 16, 32, 4, 12, 24, 48, 64, 128]
                .into_iter()
                .chain(min_cand..=64)
            {
                if (cand as f32) < max_pt_step - 1e-3 {
                    continue;
                }
                let mut err = 0.0_f32;
                for pt in &cv.points {
                    let u = (pt.step_pos / f32::from(cand)).clamp(0.0, 1.0);
                    let expected_y = curve_value_to_norm(pt.value, cv.domain_label.as_deref());
                    let dy = (sample_at(u) - expected_y).abs();
                    err += dy * dy;
                }
                if best.is_none_or(|(be, _)| err + 1e-5 < be) {
                    best = Some((err, cand));
                }
            }
            if let Some((err, cand)) = best {
                if err < 0.0025 {
                    return f32::from(cand);
                }
            }
        }
    }

    max_pt_step.max(DEFAULT_CURVE_STEPS).max(1.0)
}

// =============================================================================
// 4. Master Soundstage & Bus Hub Semicircular Soundstage Geometry SPOT
// =============================================================================

/// Shared geometry for the `Master Out` 2D Spatial Soundstage & Signal Confluence Console.
#[derive(Clone, Copy, Debug)]
pub struct MasterSoundstageLayout {
    pub top_strip: Rect,
    pub console: Rect,
    pub stage_rect: Rect,
    pub field: Rect,
    pub corridor_rect: Rect,
    pub confl_w: f32,
    pub portal_x: f32,
    pub portal_cy: f32,
    pub master_panel: Rect,
    pub footer_rect: Rect,
}

impl MasterSoundstageLayout {
    pub fn compute(body: Rect) -> Self {
        let (top_strip, console, footer_rect) = stage_top_body_footer_rects(body, 180.0);
        let stage_w = (console.w * MASTER_STAGE_W_FRAC).round();
        let stage_rect = Rect::new(console.x, console.y, stage_w, console.h);
        let master_panel = Rect::new(
            stage_rect.right() + LENS_COLUMN_GAP_PX,
            console.y,
            (console.w - stage_w - LENS_COLUMN_GAP_PX).max(220.0),
            console.h,
        );
        let confl_w = (stage_rect.w * MASTER_CONFLUENCE_CORRIDOR_FRAC)
            .clamp(
                MASTER_CONFLUENCE_CORRIDOR_MIN_W,
                MASTER_CONFLUENCE_CORRIDOR_MAX_W,
            )
            .min(stage_rect.w * 0.30);
        let field = Rect::new(
            stage_rect.x + 38.0,
            stage_rect.y + 30.0,
            (stage_rect.w - 46.0 - confl_w).max(120.0),
            (stage_rect.h - 54.0).max(120.0),
        );
        let corridor_rect = Rect::new(
            field.right(),
            field.y,
            (stage_rect.right() - field.right() - 6.0).max(60.0),
            field.h,
        );
        let portal_x = stage_rect.right() - 10.0;
        let portal_cy = field.center()[1];
        Self {
            top_strip,
            console,
            stage_rect,
            field,
            corridor_rect,
            confl_w,
            portal_x,
            portal_cy,
            master_panel,
            footer_rect,
        }
    }

    #[inline]
    pub fn pan_gain_to_xy(&self, pan_signed: f32, gain_norm: f32) -> [f32; 2] {
        let min_oy = (self.stage_rect.y + 24.0).min(self.field.y);
        let max_oy = (self.stage_rect.bottom() - 22.0).max(self.field.bottom());
        let pan_u = ((pan_signed + 1.0) * 0.5).clamp(0.0, 1.0);
        let tx = self.field.x + self.field.w * pan_u;
        let ty =
            (self.field.bottom() - self.field.h * gain_norm.clamp(0.0, 1.0)).clamp(min_oy, max_oy);
        [tx, ty]
    }
}

/// Compute the calibrated 2D Spatial Soundstage `Pan × Gain dB` field [`Rect`] inside `lens_body`.
#[inline]
pub fn master_soundstage_field_rect(lens_body: Rect) -> Rect {
    MasterSoundstageLayout::compute(lens_body).field
}

/// Shared geometry for the `Group` / `Return` Bus Confluence Sub-Graph & Semicircular Hub.
#[derive(Clone, Copy, Debug)]
pub struct BusHubArcLayout {
    pub top_strip: Rect,
    pub console: Rect,
    pub west_rect: Rect,
    pub center_rect: Rect,
    pub east_rect: Rect,
    pub hub_rect: Rect,
    pub arc_area: Rect,
    pub arc_cx: f32,
    pub base_y: f32,
    pub arc_rx: f32,
    pub arc_ry: f32,
    pub pan_half_span: f32,
    pub gain_top_y: f32,
    pub gain_bot_y: f32,
    pub ins_card_h: f32,
    pub chain_top_y: f32,
    pub footer_rect: Rect,
}

impl BusHubArcLayout {
    pub fn compute(body: Rect, insert_count: usize) -> Self {
        let (top_strip, console, footer_rect) = stage_top_body_footer_rects(body, 180.0);
        let inner = console.inset(14.0, 12.0);
        let gap = 20.0;
        let west_w = ((inner.w - gap * 2.0) * BUS_WEST_W_FRAC).round();
        let center_w = ((inner.w - gap * 2.0) * BUS_CENTER_W_FRAC).round();
        let east_w = (inner.w - west_w - center_w - gap * 2.0).max(168.0);

        let west_rect = Rect::new(inner.x, inner.y, west_w, inner.h);
        let center_rect = Rect::new(west_rect.right() + gap, inner.y, center_w, inner.h);
        let east_rect = Rect::new(center_rect.right() + gap, inner.y, east_w, inner.h);

        let has_inserts = insert_count > 0;
        let hub_h = if has_inserts {
            (center_rect.h * 0.48).clamp(156.0, 248.0)
        } else {
            (center_rect.h * 0.60).clamp(176.0, 284.0)
        };
        let chain_count = insert_count.min(3);
        let ins_card_h = if has_inserts {
            56.0_f32.min(
                ((center_rect.h - hub_h - 28.0 - 8.0 * (chain_count.saturating_sub(1) as f32))
                    / chain_count.max(1) as f32)
                    .clamp(44.0, 62.0),
            )
        } else {
            38.0
        };
        let chain_total_h = if has_inserts {
            20.0 + chain_count as f32 * ins_card_h + (chain_count.saturating_sub(1) as f32) * 8.0
        } else {
            ins_card_h
        };
        let center_stack_h = (hub_h + 16.0 + chain_total_h).min(center_rect.h);
        let hub_y = center_rect.y + ((center_rect.h - center_stack_h) * 0.5).max(0.0);
        let hub_rect = Rect::new(center_rect.x, hub_y, center_rect.w, hub_h);
        let chain_top_y = hub_rect.bottom() + 16.0;

        let hi = hub_rect.inset(12.0, 9.0);
        let arc_area = Rect::new(hi.x, hi.y + 18.0, hi.w, (hi.h - 20.0).max(64.0));
        let arc_cx = arc_area.center()[0];
        let base_y = arc_area.bottom() - 14.0;
        let arc_rx = (arc_area.w * 0.44).max(44.0);
        let arc_ry = (arc_area.h * 0.74).max(38.0);

        let pan_half_span =
            (arc_rx * BUS_HUB_PAN_ARC_SCALE).min(((arc_area.w - 56.0) * 0.5).max(24.0));
        let gain_top_y = (base_y - arc_ry * BUS_HUB_ARC_MAX_Y_FRAC).max(arc_area.y + 24.0);
        let gain_bot_y = (base_y - arc_ry * BUS_HUB_ARC_MIN_Y_FRAC)
            .min(base_y - 18.0)
            .max(gain_top_y + 24.0);

        Self {
            top_strip,
            console,
            west_rect,
            center_rect,
            east_rect,
            hub_rect,
            arc_area,
            arc_cx,
            base_y,
            arc_rx,
            arc_ry,
            pan_half_span,
            gain_top_y,
            gain_bot_y,
            ins_card_h,
            chain_top_y,
            footer_rect,
        }
    }

    /// Map `(pan_norm, gain_norm)` in `[0.0, 1.0]²` smoothly across the `[0.18, 0.88]` semicircular hub!
    #[inline]
    pub fn puck_center(&self, pan_norm: f32, gain_norm: f32) -> [f32; 2] {
        let pan_signed = (pan_norm.clamp(0.0, 1.0) * 2.0 - 1.0).clamp(-1.0, 1.0);
        let px = self.arc_cx + pan_signed * self.pan_half_span;
        let py = self.gain_bot_y - (self.gain_bot_y - self.gain_top_y) * gain_norm.clamp(0.0, 1.0);
        [px, py]
    }

    /// Exact `(pan_span_px, gain_span_px)` matching [`Self::puck_center`] for 1:1 pointer dragging.
    #[inline]
    pub fn drag_spans(&self) -> (f32, f32) {
        (
            (self.pan_half_span * 2.0).max(48.0),
            (self.gain_bot_y - self.gain_top_y).max(36.0),
        )
    }
}
