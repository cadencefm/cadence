//! Universal `{h, j, k, l}`-free Translucent Non-Occluding Glass Focal Radial Halo
//! (`RadialHaloView`) rendered on the overlay layer with dynamic `skrifa`-measured widths,
//! a whisper-faint dashed orbital ring strictly outside the Living Hero perimeter,
//! sleek rounded glass capsule petals, vector `IconId::ChevronRight` sub-ring indicators,
//! `=` exact-input hint pill, and co-emitted [`HitShape::AnnulusArc`] marking-menu flick targets.

use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{eval_quad_bezier, HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_circle_outline, draw_dashed_polyline, draw_glass_top_sheen, draw_mono_text_ui,
    draw_norm_gauge, draw_pill_ui, draw_safe_tag_ui, fit_mono_text_ui, measure_capsule_width_ui,
    NormGaugeSpec, PillStyle,
};
use cadence_app::view::{RadialHaloView, RadialPetalView};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::Instant;

/// Smooth eased bloom timer for Radial Halo open transitions.
///
/// Settles cleanly to `is_active() == false` within ~180 ms so the GUI event loop returns
/// to zero-CPU idle with no spinning redraw loop.
#[derive(Clone, Debug)]
pub struct RadialBloomAnim {
    radial_bloom: f32,
    radial_was_open: bool,
    last_tick: Option<Instant>,
    active: bool,
}

impl Default for RadialBloomAnim {
    fn default() -> Self {
        Self {
            radial_bloom: 1.0,
            radial_was_open: false,
            last_tick: None,
            active: false,
        }
    }
}

impl RadialBloomAnim {
    /// True while a radial bloom open transition is still in flight.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Current eased radial bloom factor in `[0.0, 1.0]`.
    #[inline]
    pub fn radial_bloom(&self) -> f32 {
        self.radial_bloom
    }

    /// Advance radial-halo bloom animation toward settled `1.0`.
    pub fn step_radial(&mut self, now: Instant, radial_open: bool) {
        const NOMINAL_DT_SECS: f32 = 1.0 / 60.0;
        const MIN_DT_SECS: f32 = 0.001;
        const MAX_DT_SECS: f32 = 0.05;
        const BLOOM_RATE_PER_60HZ: f32 = 0.34;
        const BLOOM_SETTLE_EPS: f32 = 0.015;
        const BLOOM_ACTIVE_CEIL: f32 = 0.995;

        let dt_secs = self.last_tick.map_or(NOMINAL_DT_SECS, |prev| {
            now.saturating_duration_since(prev)
                .as_secs_f32()
                .clamp(MIN_DT_SECS, MAX_DT_SECS)
        });
        self.last_tick = Some(now);
        let mut moving = false;
        if radial_open {
            if !self.radial_was_open {
                self.radial_bloom = 0.0;
                self.radial_was_open = true;
                moving = true;
            } else if self.radial_bloom < BLOOM_ACTIVE_CEIL {
                let kr = 1.0 - (1.0 - BLOOM_RATE_PER_60HZ).powf(dt_secs * 60.0);
                let nb = self.radial_bloom + (1.0 - self.radial_bloom) * kr;
                if 1.0 - nb < BLOOM_SETTLE_EPS {
                    self.radial_bloom = 1.0;
                } else {
                    self.radial_bloom = nb;
                    moving = true;
                }
            }
        } else {
            self.radial_was_open = false;
            self.radial_bloom = 1.0;
        }
        self.active = moving;
    }
}

/// Named SPOT radial geometry, Hero/compact perimeter clearance, Bezier tether, marking-menu flick, and glass styling constants (logical px).
const RADIAL_SCRIM_STRENGTH: f32 = 0.34;
const RADIAL_COMPACT_SCRIM_STRENGTH: f32 = 0.22;
const RADIAL_ORBIT_DASH_COUNT: usize = 56;
const RADIAL_COMPACT_ORBIT_DASH_COUNT: usize = 40;
const RADIAL_ORBIT_DASH_DUTY: f32 = 0.44;
const RADIAL_ORBIT_STROKE_W: f32 = 1.15;
const RADIAL_ORBIT_PIP_SIZE: f32 = 5.5;
const RADIAL_HERO_CLEAR_HALF_W: f32 = 142.0;
const RADIAL_HERO_CLEAR_HALF_H: f32 = 76.0;
const RADIAL_COMPACT_CLEAR_HALF_W: f32 = 34.0;
const RADIAL_COMPACT_CLEAR_HALF_H: f32 = 24.0;
const RADIAL_ORBIT_MIN_RX: f32 = 198.0;
const RADIAL_ORBIT_MIN_RY: f32 = 118.0;
const RADIAL_COMPACT_ORBIT_BASE_RX: f32 = 118.0;
const RADIAL_COMPACT_ORBIT_BASE_RY: f32 = 84.0;
const RADIAL_COMPACT_ORBIT_MIN_RX: f32 = 96.0;
const RADIAL_COMPACT_ORBIT_MIN_RY: f32 = 68.0;
const RADIAL_BLOOM_MIN_SCALE: f32 = 0.72;
const RADIAL_BLOOM_DELTA_SCALE: f32 = 0.28;
const RADIAL_SCULPT_CAPSULE_RADIUS: f32 = 13.0;
const RADIAL_PETAL_RAIL_W: f32 = 2.5;
const RADIAL_PETAL_RAIL_INSET_Y: f32 = 7.0;
const RADIAL_PETAL_PAD_X: f32 = 10.0;
const RADIAL_PETAL_MIN_W: f32 = 128.0;
const RADIAL_PETAL_MAX_W: f32 = 244.0;
const RADIAL_COMPACT_PETAL_MIN_W: f32 = 106.0;
const RADIAL_COMPACT_PETAL_MAX_W: f32 = 212.0;
const RADIAL_PETAL_SCULPT_H: f32 = 46.0;
const RADIAL_PETAL_ACTION_H: f32 = 32.0;
const RADIAL_COMPACT_PETAL_SCULPT_H: f32 = 40.0;
const RADIAL_COMPACT_PETAL_ACTION_H: f32 = 29.0;
const RADIAL_PETAL_TAG_H: f32 = 19.0;
const RADIAL_CHEVRON_SIZE: f32 = 9.0;
const RADIAL_CHEVRON_GAP: f32 = 6.0;
const RADIAL_CROWN_H: f32 = 25.0;
const RADIAL_HINT_H: f32 = 22.0;
const RADIAL_HINT_GAP_Y: f32 = 5.0;
const RADIAL_CROWN_PAD_X: f32 = 11.0;
const RADIAL_SAFE_INSET: f32 = 8.0;
const RADIAL_TETHER_MIN_SHIFT_PX: f32 = 8.0;
const RADIAL_TETHER_RING_R_PX: f32 = 6.2;
const RADIAL_TETHER_GLOW_R_PX: f32 = 13.5;
const RADIAL_TETHER_DASH_PX: f32 = 5.5;
const RADIAL_TETHER_GAP_PX: f32 = 4.5;
const RADIAL_TETHER_STEPS: usize = 20;
const RADIAL_COLLISION_GAP: f32 = 7.0;
const RADIAL_COLLISION_ITERS: usize = 14;
const RADIAL_EXACT_BADGE_GAP: f32 = 6.0;
const RADIAL_MARKING_FLICK_INNER_R: f32 = 38.0;
const RADIAL_MARKING_FLICK_OUTER_PAD: f32 = 42.0;
const RADIAL_GAUGE_H: f32 = 5.5;
const RADIAL_UI_SCALE_MIN: f32 = 0.85;
const RADIAL_UI_SCALE_MAX: f32 = 1.35;
const SUBRING_TITLE_SEP: &str = " › ";
const TEXT_SLACK_PX: f32 = 2.0;

#[inline]
fn radial_scale(ui: &UiMetrics) -> f32 {
    ui.ui_scale.clamp(RADIAL_UI_SCALE_MIN, RADIAL_UI_SCALE_MAX)
}

/// Detect composable sub-ring petals suffixed with `>` (e.g. `"Transform >"`, `"Score Jump >"`),
/// returning `(clean_label, is_subring)` so the renderer draws a vector [`IconId::ChevronRight`].
#[inline]
fn split_subring_label(label: &str) -> (&str, bool) {
    if let Some(base) = label.strip_suffix(" >") {
        (base.trim_end(), true)
    } else if let Some(base) = label.strip_suffix('>') {
        let trimmed = base.trim_end();
        if !trimmed.is_empty() {
            (trimmed, true)
        } else {
            (label, false)
        }
    } else {
        (label, false)
    }
}

/// Split `halo.title` into `(base_title, optional_exact_input_hint)` when `=` exact input is active.
fn split_exact_input_title(title: &str, exact_active: bool) -> (&str, Option<&str>) {
    if !exact_active {
        return (title, None);
    }
    if let Some((head, tail)) = title.rsplit_once(" · ") {
        if !head.is_empty() && !tail.is_empty() {
            return (head, Some(tail));
        }
    }
    (title, None)
}

/// Measure exact `skrifa`-derived width for one petal capsule so zero labels truncate.
fn measure_petal_width(petal: &RadialPetalView, compact: bool, metrics: &UiMetrics) -> f32 {
    let scale = radial_scale(metrics);
    let (base_min_w, base_max_w) = if compact {
        (RADIAL_COMPACT_PETAL_MIN_W, RADIAL_COMPACT_PETAL_MAX_W)
    } else {
        (RADIAL_PETAL_MIN_W, RADIAL_PETAL_MAX_W)
    };
    let min_w = (base_min_w * scale).round();
    let max_w = (base_max_w * scale).round();
    let (clean_label, is_subring) = split_subring_label(&petal.label);
    let tag_w = (metrics.text_width(&petal.tag, metrics.font.small) + 10.0)
        .max((RADIAL_PETAL_TAG_H * scale).round() + 2.0);
    let lbl_w = metrics.text_width(clean_label, metrics.font.small);
    let val_w = petal
        .value_label
        .as_deref()
        .filter(|s| !s.is_empty())
        .map_or(0.0, |v| metrics.text_width(v, metrics.font.caption) + 10.0);
    let chevron_w = if is_subring {
        RADIAL_CHEVRON_SIZE + RADIAL_CHEVRON_GAP
    } else {
        0.0
    };
    (RADIAL_PETAL_PAD_X * 2.0 + tag_w + 6.0 + lbl_w + val_w + chevron_w + 10.0)
        .ceil()
        .clamp(min_w, max_w)
}

/// Draw a whisper-faint dashed elliptical orbital ring strictly outside the focal perimeter.
fn draw_dashed_orbit_ring(
    dl: &mut DisplayList,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    compact: bool,
    color: Color,
) {
    let dash_count = if compact {
        RADIAL_COMPACT_ORBIT_DASH_COUNT
    } else {
        RADIAL_ORBIT_DASH_COUNT
    };
    let dash_step = TAU / dash_count as f32;
    let dash_arc = dash_step * RADIAL_ORBIT_DASH_DUTY;
    for i in 0..dash_count {
        let a0 = -FRAC_PI_2 + i as f32 * dash_step;
        let a1 = a0 + dash_arc * 0.5;
        let a2 = a0 + dash_arc;
        let pts = [
            (cx + rx * a0.cos(), cy + ry * a0.sin()),
            (cx + rx * a1.cos(), cy + ry * a1.sin()),
            (cx + rx * a2.cos(), cy + ry * a2.sin()),
        ];
        dl.polyline(&pts, RADIAL_ORBIT_STROKE_W, color, 0.0, None);
    }
}

/// Draw a glowing dashed quadratic Bezier tether + target anchor reticle linking `target_anchor`
/// to the clamped radial perimeter `perim` whenever boundary clamping shifts the ring `> 8 px`.
fn draw_glowing_bezier_tether(
    dl: &mut DisplayList,
    target_anchor: [f32; 2],
    perim: [f32; 2],
    accent: Color,
    safe_stage: Rect,
) {
    let anch = [
        target_anchor[0].clamp(
            safe_stage.x + 6.0,
            (safe_stage.right() - 6.0).max(safe_stage.x + 6.0),
        ),
        target_anchor[1].clamp(
            safe_stage.y + 6.0,
            (safe_stage.bottom() - 6.0).max(safe_stage.y + 6.0),
        ),
    ];

    // 1. Target anchor radial glow + crisp concentric reticle ring.
    dl.quad(
        Rect::new(
            anch[0] - RADIAL_TETHER_GLOW_R_PX,
            anch[1] - RADIAL_TETHER_GLOW_R_PX,
            RADIAL_TETHER_GLOW_R_PX * 2.0,
            RADIAL_TETHER_GLOW_R_PX * 2.0,
        ),
        QuadStyle::radial_glow(accent.with_alpha(0.36), RADIAL_TETHER_GLOW_R_PX, 0.0),
    );
    draw_circle_outline(
        dl,
        anch,
        RADIAL_TETHER_RING_R_PX,
        1.5,
        accent.with_alpha(0.92),
        24,
    );
    dl.rounded(
        Rect::new(anch[0] - 2.4, anch[1] - 2.4, 4.8, 4.8),
        accent,
        2.4,
    );

    // 2. Dashed quadratic Bezier curve from the target reticle rim to `perim`.
    let dx = perim[0] - anch[0];
    let dy = perim[1] - anch[1];
    let dist = dx.hypot(dy);
    if dist <= RADIAL_TETHER_RING_R_PX + 2.0 {
        return;
    }
    let ux = dx / dist;
    let uy = dy / dist;
    let p0 = [
        anch[0] + ux * (RADIAL_TETHER_RING_R_PX + 1.0),
        anch[1] + uy * (RADIAL_TETHER_RING_R_PX + 1.0),
    ];
    let p2 = perim;
    let seg_len = (p2[0] - p0[0]).hypot(p2[1] - p0[1]);
    let bow = (seg_len * 0.16).clamp(4.0, 22.0);
    let mid = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5];
    let p1 = [mid[0] - uy * bow, mid[1] + ux * bow];

    let mut curve_pts = Vec::with_capacity(RADIAL_TETHER_STEPS + 1);
    for i in 0..=RADIAL_TETHER_STEPS {
        let t = i as f32 / RADIAL_TETHER_STEPS as f32;
        curve_pts.push(eval_quad_bezier(p0, p1, p2, t));
    }

    // Soft continuous optical under-glow + equal-arc-length dashed core along the Bezier tether.
    dl.stroke_pts(&curve_pts, 4.2, accent.with_alpha(0.16), 0.0);
    draw_dashed_polyline(
        dl,
        &curve_pts,
        1.65,
        accent.with_alpha(0.90),
        RADIAL_TETHER_DASH_PX,
        RADIAL_TETHER_GAP_PX,
        0.0,
    );

    // Perimeter junction pip on the dashed orbital ring.
    dl.rounded(
        Rect::new(perim[0] - 2.8, perim[1] - 2.8, 5.6, 5.6),
        accent.with_alpha(0.90),
        2.8,
    );
}

/// Render the crown header capsule supporting multi-segment `" › "` sub-ring breadcrumbs
/// with dimmed parent segments and a bold highlighted active sub-ring segment.
fn draw_crown_title_capsule(
    dl: &mut DisplayList,
    rect: Rect,
    base_title: &str,
    ring_accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let radius = rect.h * 0.5;
    let (glass_top, glass_bot, _) = theme.glass_surface(1.0);
    let border = theme.subtle_border(ring_accent).with_alpha(0.58);
    dl.quad_full(
        rect,
        QuadStyle {
            color_top: glass_top,
            color_bottom: glass_bot,
            radius,
            border_color: border,
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );
    let sheen_inset = (radius * 0.70).max(7.0);
    draw_glass_top_sheen(dl, rect, sheen_inset, theme.starfield.glass_highlight);

    let segments: Vec<&str> = base_title
        .split(SUBRING_TITLE_SEP)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let fz = ui.font.small;
    let inner_pad = RADIAL_CROWN_PAD_X * 0.75;
    let avail_w = (rect.w - inner_pad * 2.0).max(0.0);

    if segments.len() <= 1 {
        draw_mono_text_ui(
            dl,
            rect.inset(inner_pad, 0.0),
            base_title,
            fz,
            true,
            theme.text.primary,
            TextAlign::Center,
            ui,
        );
        return;
    }

    let sep_w = ui.text_width(SUBRING_TITLE_SEP, fz);
    let total_text_w: f32 = segments.iter().map(|s| ui.text_width(s, fz)).sum::<f32>()
        + sep_w * (segments.len().saturating_sub(1) as f32);

    if total_text_w > avail_w {
        // Fallback when tightly constrained: preserve active tail segment with parent prefix trimmed.
        let active = *segments.last().unwrap_or(&base_title);
        let active_w = ui.text_width(active, fz);
        if active_w + sep_w + 16.0 <= avail_w {
            let parent_joined = segments[..segments.len() - 1].join(SUBRING_TITLE_SEP);
            let parent_avail = (avail_w - active_w - sep_w).max(12.0);
            let parent_fit = fit_mono_text_ui(&parent_joined, parent_avail + TEXT_SLACK_PX, fz, ui);
            let pw = ui.text_width(&parent_fit, fz);
            let run_w = pw + sep_w + active_w;
            let mut tx = rect.x + (rect.w - run_w) * 0.5;
            dl.text(
                Rect::new(tx, rect.y, pw + 2.0, rect.h),
                &parent_fit,
                fz,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
            tx += pw;
            dl.text(
                Rect::new(tx, rect.y, sep_w + 2.0, rect.h),
                SUBRING_TITLE_SEP,
                fz,
                false,
                theme.dimmed(ring_accent, 0.78),
                TextAlign::Left,
            );
            tx += sep_w;
            let active_col = ring_accent.mix(
                theme.text.primary,
                if theme.is_light() { 0.28 } else { 0.42 },
            );
            dl.text(
                Rect::new(tx, rect.y, active_w + 2.0, rect.h),
                active,
                fz,
                true,
                active_col,
                TextAlign::Left,
            );
        } else {
            draw_mono_text_ui(
                dl,
                rect.inset(inner_pad, 0.0),
                active,
                fz,
                true,
                theme.text.primary,
                TextAlign::Center,
                ui,
            );
        }
        return;
    }

    let mut tx = rect.x + (rect.w - total_text_w) * 0.5;
    let active_col = ring_accent.mix(
        theme.text.primary,
        if theme.is_light() { 0.28 } else { 0.42 },
    );
    let last_idx = segments.len() - 1;
    for (idx, seg) in segments.into_iter().enumerate() {
        let sw = ui.text_width(seg, fz);
        let is_active = idx == last_idx;
        dl.text(
            Rect::new(tx, rect.y, sw + 2.0, rect.h),
            seg,
            fz,
            is_active,
            if is_active {
                active_col
            } else {
                theme.text.muted
            },
            TextAlign::Left,
        );
        tx += sw;
        if !is_active {
            dl.text(
                Rect::new(tx, rect.y, sep_w + 2.0, rect.h),
                SUBRING_TITLE_SEP,
                fz,
                false,
                theme.dimmed(ring_accent, 0.78),
                TextAlign::Left,
            );
            tx += sep_w;
        }
    }
}

/// Render the translucent non-occluding glass Radial Halo around `screen_anchor`
/// (clamped safely inside `safe_bounds`), smoothly scaled by `bloom_progress` (`0.0..=1.0`),
/// and co-emit [`HitShape::AnnulusArc`] regions for every petal.
///
/// The Living Hero interior stays 100% open (zero spokes and zero inner aperture ellipse):
/// a whisper-faint dashed orbital ring frames the Hero strictly outside its `270 × 140 px`
/// perimeter, with sleek rounded glass capsule petals floating cleanly along that outer orbit.
pub fn draw_radial_halo(
    dl: &mut DisplayList,
    halo: &RadialHaloView,
    screen_anchor: [f32; 2],
    safe_bounds: Rect,
    bloom_progress: f32,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    draw_radial_halo_with_tether(
        dl,
        halo,
        screen_anchor,
        safe_bounds,
        false,
        bloom_progress,
        metrics,
        theme,
    );
}

/// Render a full-Hero (`compact == false`) or element-anchored Lens (`compact == true`)
/// glass Radial Halo clamped strictly inside `safe_stage`, drawing a glowing dashed
/// quadratic Bezier tether + target reticle whenever clamping shifts the ring center
/// away from `target_anchor` by `> 8 px`.
#[allow(clippy::too_many_arguments)]
pub fn draw_radial_halo_with_tether(
    dl: &mut DisplayList,
    halo: &RadialHaloView,
    target_anchor: [f32; 2],
    safe_stage: Rect,
    compact: bool,
    bloom: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if safe_stage.is_empty() {
        return;
    }
    let scale = radial_scale(ui);
    let crown_h = (RADIAL_CROWN_H * scale).round();
    let hint_h = (RADIAL_HINT_H * scale).round();

    dl.with_clip(safe_stage, |dl| {
        // 1. Calm soft scrim keeping the Living Hero or Lens graphic legible underneath.
        let scrim_strength = if compact {
            RADIAL_COMPACT_SCRIM_STRENGTH
        } else {
            RADIAL_SCRIM_STRENGTH
        };
        dl.fill(safe_stage, theme.scrim(scrim_strength));
        dl.push_hit(HitTarget::ModalBackdrop, HitShape::Rect(safe_stage));

        let n = halo.petals.len();
        let any_sculpt = halo.petals.iter().any(|p| p.is_sculpt);

        let min_pw_floor = if compact {
            RADIAL_COMPACT_PETAL_MIN_W
        } else {
            RADIAL_PETAL_MIN_W
        };
        let petal_widths: Vec<f32> = halo
            .petals
            .iter()
            .map(|p| measure_petal_width(p, compact, ui))
            .collect();
        let max_pw = petal_widths
            .iter()
            .copied()
            .fold((min_pw_floor * scale).round(), f32::max);
        let ph = match (compact, any_sculpt) {
            (true, true) => (RADIAL_COMPACT_PETAL_SCULPT_H * scale).round(),
            (true, false) => (RADIAL_COMPACT_PETAL_ACTION_H * scale).round(),
            (false, true) => (RADIAL_PETAL_SCULPT_H * scale).round(),
            (false, false) => (RADIAL_PETAL_ACTION_H * scale).round(),
        };

        let (base_rx, base_ry, min_rx, min_ry): (f32, f32, f32, f32) = if compact {
            let (crx, cry) = match n {
                0..=6 => (
                    RADIAL_COMPACT_ORBIT_BASE_RX * scale,
                    RADIAL_COMPACT_ORBIT_BASE_RY * scale,
                ),
                7..=10 => (134.0 * scale, 96.0 * scale),
                _ => (148.0 * scale, 108.0 * scale),
            };
            (
                crx,
                cry,
                RADIAL_COMPACT_ORBIT_MIN_RX * scale,
                RADIAL_COMPACT_ORBIT_MIN_RY * scale,
            )
        } else {
            // Generous elliptical radii strictly clearing the Living Hero perimeter at any UI scale.
            let (hrx, hry) = match (any_sculpt, n) {
                (true, 0..=8) => (246.0 * scale, 152.0 * scale),
                (true, 9..=12) => (272.0 * scale, 176.0 * scale),
                (true, _) => (294.0 * scale, 198.0 * scale),
                (false, 0..=8) => (232.0 * scale, 140.0 * scale),
                (false, 9..=14) => (258.0 * scale, 168.0 * scale),
                (false, _) => (284.0 * scale, 192.0 * scale),
            };
            (
                hrx,
                hry,
                RADIAL_ORBIT_MIN_RX * scale,
                RADIAL_ORBIT_MIN_RY * scale,
            )
        };

        let ease = 1.0 - (1.0 - bloom.clamp(0.0, 1.0)).powi(3);
        let bloom_scale = RADIAL_BLOOM_MIN_SCALE + RADIAL_BLOOM_DELTA_SCALE * ease;

        let (base_title, exact_hint) =
            split_exact_input_title(&halo.title, halo.value_input.is_some());
        let crown_block_h = crown_h
            + if exact_hint.is_some() {
                RADIAL_HINT_GAP_Y + hint_h
            } else {
                0.0
            };

        let min_fit_rx = if compact { 72.0 } else { 96.0 };
        let min_fit_ry = if compact { 54.0 } else { 78.0 };
        let max_rx = (safe_stage.w * 0.5 - max_pw * 0.5 - 12.0).max(min_fit_rx);
        let max_ry = ((safe_stage.h - ph - crown_block_h - 24.0) * 0.5).max(min_fit_ry);
        let rx = (base_rx.max(min_rx)).min(max_rx) * bloom_scale;
        let ry = (base_ry.max(min_ry)).min(max_ry) * bloom_scale;

        let margin_x = rx + max_pw * 0.5 + 10.0;
        let top_margin_y = ry + ph * 0.5 + crown_block_h + 12.0;
        let bot_margin_y = ry + ph * 0.5 + 10.0;
        let cx = if safe_stage.w > margin_x * 2.0 {
            target_anchor[0].clamp(safe_stage.x + margin_x, safe_stage.right() - margin_x)
        } else {
            safe_stage.x + safe_stage.w * 0.5
        };
        let min_cy = safe_stage.y + top_margin_y;
        let max_cy = safe_stage.bottom() - bot_margin_y;
        let cy = if min_cy <= max_cy {
            target_anchor[1].clamp(min_cy, max_cy)
        } else {
            (min_cy + max_cy) * 0.5
        };

        let ring_accent = if halo.value_input.is_some() {
            theme.accent.edit
        } else {
            theme.accent.focus
        };

        // 2. Whisper-faint dashed orbital ring strictly OUTSIDE the focal perimeter.
        let orbit_col = theme.dimmed(
            ring_accent.mix(theme.border.hairline, 0.52),
            if theme.is_light() { 0.44 } else { 0.32 },
        );
        draw_dashed_orbit_ring(dl, cx, cy, rx, ry, compact, orbit_col);

        // 2b. Glowing dashed quadratic Bezier tether + target reticle whenever clamping shifts
        //     the ring center away from `target_anchor` by `> 8 px`!
        let adx = target_anchor[0] - cx;
        let ady = target_anchor[1] - cy;
        let shift_dist = adx.hypot(ady);
        if shift_dist > RADIAL_TETHER_MIN_SHIFT_PX {
            let ell_denom = ((adx / rx.max(1.0)).powi(2) + (ady / ry.max(1.0)).powi(2))
                .sqrt()
                .max(1e-4);
            let t_ell = 1.0 / ell_denom;
            let perim = [cx + adx * t_ell, cy + ady * t_ell];
            if compact || t_ell < 1.0 {
                draw_glowing_bezier_tether(dl, target_anchor, perim, ring_accent, safe_stage);
            } else {
                dl.rounded(
                    Rect::new(target_anchor[0] - 3.5, target_anchor[1] - 3.5, 7.0, 7.0),
                    ring_accent.with_alpha(0.80),
                    3.5,
                );
            }
        }

        // 3. Crown title capsule (with multi-segment `" › "` sub-ring breadcrumb styling)
        //    + `=` exact-input pill (and optional full-width hint pill below).
        let crown_y = (cy - ry - ph * 0.5 - crown_block_h - 8.0).clamp(
            safe_stage.y + RADIAL_SAFE_INSET,
            (safe_stage.bottom() - crown_block_h - RADIAL_SAFE_INSET)
                .max(safe_stage.y + RADIAL_SAFE_INSET),
        );

        let max_title_cap = (safe_stage.w * 0.56).max(160.0);
        let title_w = measure_capsule_width_ui(base_title, ui.font.small, RADIAL_CROWN_PAD_X, ui)
            .clamp(96.0, max_title_cap);
        let exact_pill_text = match &halo.value_input {
            Some(inp) => Some(format!("= {inp}▌")),
            None if any_sculpt => Some("[=] Exact".to_string()),
            None => None,
        };
        let exact_pill_w = exact_pill_text.as_deref().map_or(0.0, |txt| {
            measure_capsule_width_ui(txt, ui.font.caption, RADIAL_CROWN_PAD_X, ui)
        });
        let crown_total_w = title_w
            + if exact_pill_w > 0.0 {
                RADIAL_EXACT_BADGE_GAP + exact_pill_w
            } else {
                0.0
            };
        let crown_x = (cx - crown_total_w * 0.5).clamp(
            safe_stage.x + RADIAL_SAFE_INSET,
            (safe_stage.right() - crown_total_w - RADIAL_SAFE_INSET)
                .max(safe_stage.x + RADIAL_SAFE_INSET),
        );
        let crown_rect = Rect::new(crown_x, crown_y, title_w, crown_h);
        let exact_rect = (exact_pill_w > 0.0).then(|| {
            Rect::new(
                crown_rect.right() + RADIAL_EXACT_BADGE_GAP,
                crown_y + 1.0,
                exact_pill_w,
                (crown_h - 2.0).max(16.0),
            )
        });
        let hint_rect = exact_hint.map(|hint_str| {
            let max_hw = (safe_stage.w - RADIAL_SAFE_INSET * 2.0).max(140.0);
            let hw = (ui.text_width(hint_str, ui.font.caption)
                + RADIAL_CROWN_PAD_X * 2.0
                + TEXT_SLACK_PX)
                .clamp(120.0, max_hw);
            let hx = (cx - hw * 0.5).clamp(
                safe_stage.x + RADIAL_SAFE_INSET,
                (safe_stage.right() - hw - RADIAL_SAFE_INSET).max(safe_stage.x + RADIAL_SAFE_INSET),
            );
            Rect::new(hx, crown_rect.bottom() + RADIAL_HINT_GAP_Y, hw, hint_h)
        });

        // Open center exclusion box protecting the Living Hero or focused Lens handle.
        let (clear_hw, clear_hh) = if compact {
            (
                RADIAL_COMPACT_CLEAR_HALF_W * scale,
                RADIAL_COMPACT_CLEAR_HALF_H * scale,
            )
        } else {
            (
                RADIAL_HERO_CLEAR_HALF_W * scale,
                RADIAL_HERO_CLEAR_HALF_H * scale,
            )
        };
        let ex_hw = clear_hw.min(rx * 0.80);
        let ex_hh = clear_hh.min(ry * 0.80);
        let center_exclusion = Rect::new(cx - ex_hw, cy - ex_hh, ex_hw * 2.0, ex_hh * 2.0);
        let mut obstacles = vec![center_exclusion, crown_rect];
        if let Some(er) = exact_rect {
            obstacles.push(er);
        }
        if let Some(hr) = hint_rect {
            obstacles.push(hr);
        }

        // 4. Arrange capsule petals clockwise starting at 12 o'clock (-PI/2) and run AABB separation.
        let step_rad = TAU / n.max(1) as f32;
        let mut petal_rects: Vec<Rect> = (0..n)
            .map(|i| {
                let theta = -FRAC_PI_2 + i as f32 * step_rad;
                let pw = petal_widths[i];
                let px = cx + rx * theta.cos() - pw * 0.5;
                let py = cy + ry * theta.sin() - ph * 0.5;
                Rect::new(px, py, pw, ph)
            })
            .collect();

        resolve_petal_collisions(
            &mut petal_rects,
            &obstacles,
            safe_stage.inset(RADIAL_SAFE_INSET, RADIAL_SAFE_INSET),
        );

        // 5. Co-emit `HitShape::AnnulusArc` sectors for every petal so marking-menu
        //    flicks hit deterministically.
        if n > 0 {
            let flick_inner_r = RADIAL_MARKING_FLICK_INNER_R.min((ex_hh * 0.65).max(14.0));
            let flick_outer_r = rx.max(ry) + max_pw * 0.5 + RADIAL_MARKING_FLICK_OUTER_PAD;
            for idx in 0..n {
                let theta = -FRAC_PI_2 + idx as f32 * step_rad;
                dl.push_hit(
                    HitTarget::RadialPetal(idx),
                    HitShape::AnnulusArc {
                        center: [cx, cy],
                        inner_r: flick_inner_r,
                        outer_r: flick_outer_r,
                        start_rad: theta - step_rad * 0.5,
                        sweep_rad: step_rad,
                    },
                );
            }

            // Highlight the selected petal's orbital anchor on the outer dashed ring.
            let sel_idx = halo
                .petals
                .iter()
                .position(|p| p.is_selected)
                .unwrap_or(halo.selected)
                .min(n - 1);
            let sel_theta = -FRAC_PI_2 + sel_idx as f32 * step_rad;
            let ox = cx + rx * sel_theta.cos();
            let oy = cy + ry * sel_theta.sin();
            dl.rounded(
                Rect::new(
                    ox - RADIAL_ORBIT_PIP_SIZE * 0.5,
                    oy - RADIAL_ORBIT_PIP_SIZE * 0.5,
                    RADIAL_ORBIT_PIP_SIZE,
                    RADIAL_ORBIT_PIP_SIZE,
                ),
                ring_accent.with_alpha(0.85),
                RADIAL_ORBIT_PIP_SIZE * 0.5,
            );
        }

        // 6. Floating Glass Crown Title Capsule + `=` Exact-Input Pill + Optional Hint Pill.
        draw_crown_title_capsule(dl, crown_rect, base_title, ring_accent, ui, theme);

        let (glass_top, _, glass_border) = theme.glass_surface(1.0);
        if let (Some(er), Some(txt)) = (exact_rect, exact_pill_text.as_deref()) {
            let exact_r = er.h * 0.5;
            let exact_st = if halo.value_input.is_some() {
                let (bg, border, text_col) = theme.pill_colors(theme.accent.edit, true);
                PillStyle {
                    fill: bg,
                    border: border.with_alpha(0.85),
                    text_color: text_col,
                    font_size: ui.font.caption,
                    bold: true,
                    radius: exact_r,
                    border_width: 1.0,
                    emissive: 0.0,
                    pad_x: RADIAL_CROWN_PAD_X,
                }
            } else {
                PillStyle {
                    fill: glass_top,
                    border: glass_border,
                    text_color: theme.text.muted,
                    font_size: ui.font.caption,
                    bold: false,
                    radius: exact_r,
                    border_width: 1.0,
                    emissive: 0.0,
                    pad_x: RADIAL_CROWN_PAD_X,
                }
            };
            draw_pill_ui(dl, er, txt, exact_st, ui);
        }

        if let (Some(hr), Some(hint_str)) = (hint_rect, exact_hint) {
            let hint_st = PillStyle {
                fill: glass_top,
                border: theme.subtle_border(theme.accent.edit).with_alpha(0.45),
                text_color: theme.text.secondary,
                font_size: ui.font.caption,
                bold: false,
                radius: hr.h * 0.5,
                border_width: 1.0,
                emissive: 0.0,
                pad_x: RADIAL_CROWN_PAD_X,
            };
            draw_pill_ui(dl, hr, hint_str, hint_st, ui);
        }

        // 7. Sleek rounded glass petal capsules + direct `HitShape::Rect` hits above annulus arcs.
        for (idx, (petal, pr)) in halo.petals.iter().zip(petal_rects.iter()).enumerate() {
            let selected = petal.is_selected || idx == halo.selected;
            draw_petal_card(
                dl,
                *pr,
                petal,
                selected,
                halo.value_input.is_some(),
                ui,
                theme,
            );
            dl.push_hit(HitTarget::RadialPetal(idx), HitShape::Rect(*pr));
        }
    });
}

fn draw_petal_card(
    dl: &mut DisplayList,
    rect: Rect,
    petal: &RadialPetalView,
    selected: bool,
    exact_active: bool,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let (clean_label, is_subring) = split_subring_label(&petal.label);
    let accent = if selected {
        if exact_active {
            theme.accent.edit
        } else {
            theme.accent.focus
        }
    } else if petal.is_sculpt {
        theme.accent.focus
    } else {
        theme.accent.routing
    };

    let (glass_top, glass_bot, glass_border) = theme.glass_surface(1.0);
    let (fill_top, fill_bot, border, border_w) = if selected {
        (
            theme.tint_surface(accent, 0.42).with_alpha(0.96),
            theme.surface.overlay.with_alpha(0.95),
            accent.with_alpha(0.85),
            1.35,
        )
    } else {
        (glass_top, glass_bot, glass_border, 1.0)
    };

    let capsule_radius = if petal.is_sculpt && rect.h >= 34.0 {
        RADIAL_SCULPT_CAPSULE_RADIUS.min(rect.h * 0.45)
    } else {
        (rect.h * 0.5).min(18.0)
    };

    dl.quad_full(
        rect,
        QuadStyle {
            color_top: fill_top,
            color_bottom: fill_bot,
            radius: capsule_radius,
            border_color: border,
            border_width: border_w,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );

    // Subtle specular glass highlight along the top inner edge of each capsule.
    let sheen_inset = (capsule_radius * 0.65).max(8.0);
    draw_glass_top_sheen(
        dl,
        rect,
        sheen_inset,
        if selected {
            accent.with_alpha(0.32)
        } else {
            theme.starfield.glass_highlight
        },
    );

    if selected && petal.is_sculpt {
        dl.rounded(
            Rect::new(
                rect.x + 3.0,
                rect.y + RADIAL_PETAL_RAIL_INSET_Y,
                RADIAL_PETAL_RAIL_W,
                (rect.h - RADIAL_PETAL_RAIL_INSET_Y * 2.0).max(4.0),
            ),
            accent,
            RADIAL_PETAL_RAIL_W * 0.5,
        );
    }

    let scale = radial_scale(metrics);
    let pad_x = if selected && petal.is_sculpt {
        RADIAL_PETAL_PAD_X + 2.0
    } else {
        RADIAL_PETAL_PAD_X
    };
    if petal.is_sculpt && rect.h >= 34.0 {
        let top_h = (RADIAL_PETAL_TAG_H * scale).round();
        let top_y = rect.y + 5.0;
        let tag_w = draw_safe_tag_ui(
            dl,
            rect.x + pad_x,
            top_y,
            top_h,
            &petal.tag,
            selected,
            accent,
            metrics,
            theme,
        );
        let lx = rect.x + pad_x + tag_w + 6.0;
        let val_str = petal.value_label.as_deref().unwrap_or("");
        let val_w = if val_str.is_empty() {
            0.0
        } else {
            (metrics.text_width(val_str, metrics.font.caption) + 4.0).min(rect.w * 0.44)
        };
        let lbl_w = (rect.right() - pad_x - val_w - lx - 4.0).max(0.0);
        draw_mono_text_ui(
            dl,
            Rect::new(lx, top_y, lbl_w, top_h),
            clean_label,
            metrics.font.small,
            selected,
            theme.text.primary,
            TextAlign::Left,
            metrics,
        );
        if val_w > 0.0 {
            draw_mono_text_ui(
                dl,
                Rect::new(rect.right() - pad_x - val_w, top_y, val_w, top_h),
                val_str,
                metrics.font.caption,
                true,
                if selected {
                    accent
                } else {
                    theme.text.secondary
                },
                TextAlign::Right,
                metrics,
            );
        }

        let base = petal.norm.unwrap_or(0.0);
        let eff = petal.effective_norm.unwrap_or(base);
        let gauge_rect = Rect::new(
            rect.x + pad_x,
            rect.bottom() - 10.5,
            (rect.w - pad_x * 2.0).max(8.0),
            RADIAL_GAUGE_H,
        );
        let is_unipolar_zero = !petal.bipolar && base <= 0.004 && eff <= 0.004;
        if is_unipolar_zero {
            dl.panel(
                gauge_rect,
                theme.meter.track_bg,
                theme.border.subtle,
                2.5,
                1.0,
                0.0,
            );
        } else {
            draw_norm_gauge(
                dl,
                gauge_rect,
                NormGaugeSpec {
                    base_norm: base,
                    effective_norm: eff,
                    default_norm: petal.default_norm,
                    bipolar: petal.bipolar,
                    accent,
                    emissive: 0.0,
                },
                theme,
            );
        }
    } else {
        let tag_h = (rect.h - 10.0).clamp(16.0, (22.0 * scale).round());
        let tag_y = rect.y + (rect.h - tag_h) * 0.5;
        let tag_w = draw_safe_tag_ui(
            dl,
            rect.x + pad_x,
            tag_y,
            tag_h,
            &petal.tag,
            selected,
            accent,
            metrics,
            theme,
        );
        let lx = rect.x + pad_x + tag_w + 6.0;
        let right_reserve = if is_subring {
            RADIAL_CHEVRON_SIZE + RADIAL_CHEVRON_GAP
        } else {
            0.0
        };
        let lw = (rect.right() - pad_x - right_reserve - lx).max(0.0);
        draw_mono_text_ui(
            dl,
            Rect::new(lx, tag_y, lw, tag_h),
            clean_label,
            metrics.font.small,
            selected,
            theme.text.primary,
            TextAlign::Left,
            metrics,
        );
        if is_subring {
            let chev_rect = Rect::new(
                rect.right() - pad_x - RADIAL_CHEVRON_SIZE,
                rect.y + (rect.h - RADIAL_CHEVRON_SIZE) * 0.5,
                RADIAL_CHEVRON_SIZE,
                RADIAL_CHEVRON_SIZE,
            );
            let chev_col = if selected { accent } else { theme.text.muted };
            dl.icon(chev_rect, IconId::ChevronRight, chev_col, 0.0, 0.0);
        }
    }
}

fn resolve_petal_collisions(petals: &mut [Rect], obstacles: &[Rect], bounds: Rect) {
    for _ in 0..RADIAL_COLLISION_ITERS {
        let mut moved = false;
        for obs in obstacles {
            for p in petals.iter_mut() {
                if let Some((dx, dy)) = aabb_push_apart(*p, *obs, RADIAL_COLLISION_GAP + 2.0) {
                    p.x += dx;
                    p.y += dy;
                    moved = true;
                }
            }
        }
        let len = petals.len();
        for i in 0..len {
            for j in (i + 1)..len {
                if let Some((dx, dy)) = aabb_push_apart(petals[i], petals[j], RADIAL_COLLISION_GAP)
                {
                    petals[i].x += dx * 0.5;
                    petals[i].y += dy * 0.5;
                    petals[j].x -= dx * 0.5;
                    petals[j].y -= dy * 0.5;
                    moved = true;
                }
            }
        }
        for p in petals.iter_mut() {
            p.x = p.x.clamp(bounds.x, (bounds.right() - p.w).max(bounds.x));
            p.y = p.y.clamp(bounds.y, (bounds.bottom() - p.h).max(bounds.y));
        }
        if !moved {
            break;
        }
    }
}

fn aabb_push_apart(a: Rect, b: Rect, gap: f32) -> Option<(f32, f32)> {
    let [ax, ay] = a.center();
    let [bx, by] = b.center();
    let ox = (a.w + b.w) * 0.5 + gap - (ax - bx).abs();
    let oy = (a.h + b.h) * 0.5 + gap - (ay - by).abs();
    if ox <= 0.0 || oy <= 0.0 {
        return None;
    }
    if oy <= ox {
        let sign = if ay >= by { 1.0 } else { -1.0 };
        Some((0.0, sign * oy))
    } else {
        let sign = if ax >= bx { 1.0 } else { -1.0 };
        Some((sign * ox, 0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::FontFamily;
    use cadence_app::view::RadialAnchor;

    #[test]
    fn subring_label_strips_chevron_suffix_cleanly() {
        assert_eq!(split_subring_label("Transform >"), ("Transform", true));
        assert_eq!(split_subring_label("Score Jump >"), ("Score Jump", true));
        assert_eq!(split_subring_label("Unplug Wire"), ("Unplug Wire", false));
    }

    #[test]
    fn radial_halo_keeps_hero_clear_and_emits_annulus_arc_hits() {
        let halo = RadialHaloView {
            title: "Ladder Filter · Hz (20..20000Hz, e.g. 440Hz)".into(),
            anchor: RadialAnchor::Cluster([0.0, 0.0]),
            petals: vec![
                RadialPetalView {
                    tag: "c".into(),
                    label: "Cutoff".into(),
                    value_label: Some("1.4 kHz".into()),
                    norm: Some(0.62),
                    effective_norm: Some(0.68),
                    default_norm: Some(0.5),
                    bipolar: false,
                    is_sculpt: true,
                    is_selected: true,
                },
                RadialPetalView {
                    tag: "t".into(),
                    label: "Transform >".into(),
                    value_label: None,
                    norm: None,
                    effective_norm: None,
                    default_norm: None,
                    bipolar: false,
                    is_sculpt: false,
                    is_selected: false,
                },
                RadialPetalView {
                    tag: "r".into(),
                    label: "Score Jump >".into(),
                    value_label: None,
                    norm: None,
                    effective_norm: None,
                    default_norm: None,
                    bipolar: false,
                    is_sculpt: false,
                    is_selected: false,
                },
                RadialPetalView {
                    tag: "x".into(),
                    label: "Unplug Wire".into(),
                    value_label: None,
                    norm: None,
                    effective_norm: None,
                    default_norm: None,
                    bipolar: false,
                    is_sculpt: false,
                    is_selected: false,
                },
            ],
            selected: 0,
            value_input: Some("440".into()),
        };

        let bounds = Rect::new(0.0, 36.0, 1440.0, 836.0);
        let anchor = [720.0, 450.0];
        let theme = Theme::cadence_dark();
        let ui = UiMetrics::for_family(
            Rect::new(0.0, 0.0, 1440.0, 900.0),
            1.0,
            FontFamily::default(),
        );
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        dl.begin_overlay();
        draw_radial_halo(&mut dl, &halo, anchor, bounds, 1.0, &ui, &theme);

        // Verify AnnulusArc emitted for every petal (0..4) and marking-menu flick hits each sector!
        let arc_count = dl
            .hits
            .regions()
            .iter()
            .filter(|r| matches!(r.shape, HitShape::AnnulusArc { .. }))
            .count();
        assert_eq!(arc_count, 4);

        // Flick 80 px north (-FRAC_PI_2) -> Petal 0; east (0) -> Petal 1; south (+FRAC_PI_2) -> Petal 2; west (PI) -> Petal 3.
        assert_eq!(
            dl.hit_test(720.0, 450.0 - 80.0),
            Some(HitTarget::RadialPetal(0))
        );
        assert_eq!(
            dl.hit_test(720.0 + 80.0, 450.0),
            Some(HitTarget::RadialPetal(1))
        );
        assert_eq!(
            dl.hit_test(720.0, 450.0 + 80.0),
            Some(HitTarget::RadialPetal(2))
        );
        assert_eq!(
            dl.hit_test(720.0 - 80.0, 450.0),
            Some(HitTarget::RadialPetal(3))
        );

        // Open center Hero area falls through to backdrop and has ZERO strokes/spokes crossing it!
        assert_eq!(dl.hit_test(720.0, 450.0), Some(HitTarget::ModalBackdrop));
        let hero_x0 = anchor[0] - 135.0;
        let hero_x1 = anchor[0] + 135.0;
        let hero_y0 = anchor[1] - 70.0;
        let hero_y1 = anchor[1] + 70.0;
        for v in &dl.overlay.curve_vertices {
            let inside_hero = v.pos[0] >= hero_x0
                && v.pos[0] <= hero_x1
                && v.pos[1] >= hero_y0
                && v.pos[1] <= hero_y1;
            assert!(
                !inside_hero,
                "radial stroke vertex slashed across the 270x140 Hero interior: {:?}",
                v.pos
            );
        }
        assert_eq!(dl.clip_depth(), 1);
    }

    #[test]
    fn compact_radial_halo_clamps_inside_safe_stage_and_draws_bezier_tether() {
        let halo = RadialHaloView {
            title: "Soundstage › Synth Bus › Pan & Width".into(),
            anchor: RadialAnchor::Drawer,
            petals: vec![
                RadialPetalView {
                    tag: "p".into(),
                    label: "Pan".into(),
                    value_label: Some("-36%".into()),
                    norm: Some(0.32),
                    effective_norm: Some(0.32),
                    default_norm: Some(0.5),
                    bipolar: true,
                    is_sculpt: true,
                    is_selected: true,
                },
                RadialPetalView {
                    tag: "w".into(),
                    label: "Width".into(),
                    value_label: Some("128%".into()),
                    norm: Some(0.64),
                    effective_norm: Some(0.64),
                    default_norm: Some(0.5),
                    bipolar: false,
                    is_sculpt: true,
                    is_selected: false,
                },
                RadialPetalView {
                    tag: "r".into(),
                    label: "Reverb Send".into(),
                    value_label: Some("42%".into()),
                    norm: Some(0.42),
                    effective_norm: Some(0.42),
                    default_norm: Some(0.0),
                    bipolar: false,
                    is_sculpt: true,
                    is_selected: false,
                },
            ],
            selected: 0,
            value_input: None,
        };

        // Simulate a Lens body stage below a 44 px Lens header bar, with an orb near the top-left corner!
        let safe_stage = Rect::new(144.0, 128.0, 1152.0, 640.0);
        let target_anchor = [180.0, 148.0];
        let theme = Theme::cadence_dark();
        let ui = UiMetrics::for_family(
            Rect::new(0.0, 0.0, 1440.0, 900.0),
            1.0,
            FontFamily::default(),
        );
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        dl.begin_overlay();
        draw_radial_halo_with_tether(
            &mut dl,
            &halo,
            target_anchor,
            safe_stage,
            true,
            1.0,
            &ui,
            &theme,
        );

        assert_eq!(dl.clip_depth(), 1);
        assert!(dl.first_missing_glyph().is_none());

        // Every petal rect hit region must stay strictly inside `safe_stage` (never overlapping Lens header y < 128)!
        for region in dl.hits.regions() {
            if let (HitTarget::RadialPetal(_), HitShape::Rect(r)) = (&region.target, &region.shape)
            {
                assert!(
                    r.y >= safe_stage.y && r.bottom() <= safe_stage.bottom(),
                    "compact petal {r:?} escaped safe_stage vertical bounds {safe_stage:?}"
                );
                assert!(
                    r.x >= safe_stage.x && r.right() <= safe_stage.right(),
                    "compact petal {r:?} escaped safe_stage horizontal bounds {safe_stage:?}"
                );
            }
        }

        // Verify analytical radial_glow quad emitted for the target anchor reticle (`params[3] < -0.5`)
        // and curve vertices emitted for the dashed Bezier tether + compact orbital ring!
        assert!(
            dl.overlay.quads.iter().any(|q| q.params[3] < -0.5),
            "clamped compact halo (> 8 px shift) must emit analytical radial_glow target reticle"
        );
        assert!(
            dl.overlay.curve_vertices.len() > 240,
            "clamped compact halo must emit dashed orbital ring + glowing dashed Bezier tether"
        );
    }
}
