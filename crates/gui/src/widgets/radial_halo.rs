//! Universal `{h, j, k, l}`-free Translucent Non-Occluding Glass Focal Radial Halo
//! (`RadialHaloView`) rendered on the overlay layer with dynamic `skrifa`-measured widths,
//! vector `IconId::ChevronRight` sub-ring indicators, `=` exact-input hint pill, and
//! co-emitted [`HitShape::AnnulusArc`] marking-menu flick targets.

use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::font::global_slug_atlas;
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::{UiMetrics, UI_SCALE_DEFAULT};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_norm_gauge, draw_pill, draw_safe_tag, NormGaugeSpec, PillStyle,
};
use cadence_app::view::{RadialHaloView, RadialPetalView};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Named SPOT radial geometry, marking-menu flick, and glass styling constants (logical pixels).
const RADIAL_SCRIM_STRENGTH: f32 = 0.42;
const RADIAL_RING_STEPS: usize = 48;
const RADIAL_BLOOM_MIN_SCALE: f32 = 0.65;
const RADIAL_BLOOM_DELTA_SCALE: f32 = 0.35;
const RADIAL_PETAL_RADIUS: f32 = 8.0;
const RADIAL_PETAL_RAIL_W: f32 = 2.5;
const RADIAL_PETAL_RAIL_INSET_Y: f32 = 5.0;
const RADIAL_PETAL_PAD_X: f32 = 8.0;
const RADIAL_PETAL_MIN_W: f32 = 124.0;
const RADIAL_PETAL_MAX_W: f32 = 232.0;
const RADIAL_PETAL_SCULPT_H: f32 = 46.0;
const RADIAL_PETAL_ACTION_H: f32 = 32.0;
const RADIAL_PETAL_TAG_H: f32 = 19.0;
const RADIAL_CHEVRON_SIZE: f32 = 9.0;
const RADIAL_CHEVRON_GAP: f32 = 6.0;
const RADIAL_CROWN_H: f32 = 26.0;
const RADIAL_HINT_H: f32 = 22.0;
const RADIAL_HINT_GAP_Y: f32 = 5.0;
const RADIAL_CROWN_PAD_X: f32 = 10.0;
const RADIAL_SAFE_INSET: f32 = 8.0;
const RADIAL_TETHER_MIN_DIST_SQ: f32 = 2500.0;
const RADIAL_COLLISION_GAP: f32 = 6.0;
const RADIAL_COLLISION_ITERS: usize = 12;
const RADIAL_EXACT_BADGE_GAP: f32 = 6.0;
const RADIAL_MARKING_FLICK_INNER_R: f32 = 38.0;
const RADIAL_MARKING_FLICK_OUTER_PAD: f32 = 40.0;
const RADIAL_GAUGE_H: f32 = 5.5;
const TEXT_SLACK_PX: f32 = 2.0;

#[inline]
fn radial_metrics(dl: &DisplayList) -> UiMetrics {
    UiMetrics::for_viewport(
        dl.viewport,
        UI_SCALE_DEFAULT,
        global_slug_atlas().metrics(false),
    )
}

#[inline]
fn fit_text(text: &str, avail_w: f32, font_size: f32, metrics: &UiMetrics) -> String {
    let cols = metrics.max_chars((avail_w - TEXT_SLACK_PX).max(0.0), font_size);
    trim_label(text, cols)
}

#[allow(clippy::too_many_arguments)]
fn draw_fitted_text(
    dl: &mut DisplayList,
    rect: Rect,
    text: &str,
    font_size: f32,
    bold: bool,
    color: Color,
    align: TextAlign,
    metrics: &UiMetrics,
) {
    if rect.is_empty() || text.is_empty() {
        return;
    }
    let fitted = fit_text(text, rect.w, font_size, metrics);
    if !fitted.is_empty() {
        dl.text(rect, fitted, font_size, bold, color, align);
    }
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

/// Measure exact `skrifa`-derived width for one petal card so zero labels truncate.
fn measure_petal_width(petal: &RadialPetalView, metrics: &UiMetrics) -> f32 {
    let (clean_label, is_subring) = split_subring_label(&petal.label);
    let tag_w =
        (metrics.text_width(&petal.tag, metrics.font.small) + 10.0).max(RADIAL_PETAL_TAG_H + 2.0);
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
    (RADIAL_PETAL_PAD_X * 2.0 + tag_w + 6.0 + lbl_w + val_w + chevron_w + 8.0)
        .ceil()
        .clamp(RADIAL_PETAL_MIN_W, RADIAL_PETAL_MAX_W)
}

/// Render the translucent non-occluding glass Radial Halo around `screen_anchor`
/// (clamped safely inside `safe_bounds`), smoothly scaled by `bloom_progress` (`0.0..=1.0`),
/// and co-emit [`HitShape::AnnulusArc`] regions for every petal.
pub fn draw_radial_halo(
    dl: &mut DisplayList,
    halo: &RadialHaloView,
    screen_anchor: [f32; 2],
    safe_bounds: Rect,
    bloom_progress: f32,
    theme: &Theme,
) {
    if safe_bounds.is_empty() {
        return;
    }
    let metrics = radial_metrics(dl);
    dl.with_clip(safe_bounds, |dl| {
        // 1. Soft scrim keeping spatial Starfield / Lens context legible underneath.
        dl.fill(safe_bounds, theme.scrim(RADIAL_SCRIM_STRENGTH));
        dl.push_hit(HitTarget::ModalBackdrop, HitShape::Rect(safe_bounds));

        let n = halo.petals.len();
        let any_sculpt = halo.petals.iter().any(|p| p.is_sculpt);

        let petal_widths: Vec<f32> = halo
            .petals
            .iter()
            .map(|p| measure_petal_width(p, &metrics))
            .collect();
        let max_pw = petal_widths
            .iter()
            .copied()
            .fold(RADIAL_PETAL_MIN_W, f32::max);
        let ph = if any_sculpt {
            RADIAL_PETAL_SCULPT_H
        } else {
            RADIAL_PETAL_ACTION_H
        };

        let (base_rx, base_ry): (f32, f32) = match (any_sculpt, n) {
            (true, 0..=8) => (228.0, 146.0),
            (true, 9..=12) => (256.0, 174.0),
            (true, _) => (280.0, 198.0),
            (false, 0..=8) => (208.0, 138.0),
            (false, 9..=14) => (244.0, 168.0),
            (false, _) => (272.0, 196.0),
        };

        let ease = 1.0 - (1.0 - bloom_progress.clamp(0.0, 1.0)).powi(3);
        let bloom_scale = RADIAL_BLOOM_MIN_SCALE + RADIAL_BLOOM_DELTA_SCALE * ease;

        let (base_title, exact_hint) =
            split_exact_input_title(&halo.title, halo.value_input.is_some());
        let crown_block_h = RADIAL_CROWN_H
            + if exact_hint.is_some() {
                RADIAL_HINT_GAP_Y + RADIAL_HINT_H
            } else {
                0.0
            };

        let max_rx = (safe_bounds.w * 0.5 - max_pw * 0.5 - 14.0).max(96.0);
        let max_ry = (safe_bounds.h * 0.5 - ph * 0.5 - crown_block_h - 14.0).max(78.0);
        let rx = base_rx.min(max_rx) * bloom_scale;
        let ry = base_ry.min(max_ry) * bloom_scale;

        let margin_x = rx + max_pw * 0.5 + 10.0;
        let margin_y = ry + ph * 0.5 + crown_block_h + 14.0;
        let cx = if safe_bounds.w > margin_x * 2.0 {
            screen_anchor[0].clamp(safe_bounds.x + margin_x, safe_bounds.right() - margin_x)
        } else {
            safe_bounds.x + safe_bounds.w * 0.5
        };
        let cy = if safe_bounds.h > margin_y * 2.0 {
            screen_anchor[1].clamp(safe_bounds.y + margin_y, safe_bounds.bottom() - margin_y)
        } else {
            safe_bounds.y + safe_bounds.h * 0.5
        };

        // 2. Open framed center aperture + quiet outer orbital hairline (zero center occlusion).
        let outer_pts: Vec<(f32, f32)> = (0..=RADIAL_RING_STEPS)
            .map(|i| {
                let a = (i as f32 / RADIAL_RING_STEPS as f32) * TAU;
                (cx + rx * a.cos(), cy + ry * a.sin())
            })
            .collect();
        dl.polyline(
            &outer_pts,
            1.1,
            theme.dimmed(theme.border.hairline, 0.65),
            0.0,
            None,
        );

        let ap_rx = (rx * 0.46).clamp(60.0, 122.0);
        let ap_ry = (ry * 0.34).clamp(32.0, 50.0);
        let inner_pts: Vec<(f32, f32)> = (0..=RADIAL_RING_STEPS)
            .map(|i| {
                let a = (i as f32 / RADIAL_RING_STEPS as f32) * TAU;
                (cx + ap_rx * a.cos(), cy + ap_ry * a.sin())
            })
            .collect();
        let ring_accent = if halo.value_input.is_some() {
            theme.accent.edit
        } else {
            theme.accent.focus
        };
        dl.polyline(
            &inner_pts,
            1.4,
            theme.dimmed(theme.focus_ring(ring_accent), 0.70),
            0.0,
            None,
        );

        // 3. Crown title + `=` exact-input pill (and optional full-width hint pill below).
        let crown_y = (cy - ry - ph * 0.5 - crown_block_h - 10.0).clamp(
            safe_bounds.y + 6.0,
            (safe_bounds.bottom() - crown_block_h - 6.0).max(safe_bounds.y + 6.0),
        );

        let title_w = (metrics.text_width(base_title, metrics.font.small)
            + RADIAL_CROWN_PAD_X * 2.0
            + TEXT_SLACK_PX)
            .clamp(96.0, (safe_bounds.w * 0.42).max(160.0));
        let exact_pill_text = match &halo.value_input {
            Some(inp) => Some(format!("= {inp}▌")),
            None if any_sculpt => Some("[=] Exact".to_string()),
            None => None,
        };
        let exact_pill_w = exact_pill_text.as_deref().map_or(0.0, |txt| {
            (metrics.text_width(txt, metrics.font.caption)
                + RADIAL_CROWN_PAD_X * 2.0
                + TEXT_SLACK_PX)
                .ceil()
        });
        let crown_total_w = title_w
            + if exact_pill_w > 0.0 {
                RADIAL_EXACT_BADGE_GAP + exact_pill_w
            } else {
                0.0
            };
        let crown_x = (cx - crown_total_w * 0.5).clamp(
            safe_bounds.x + RADIAL_SAFE_INSET,
            (safe_bounds.right() - crown_total_w - RADIAL_SAFE_INSET)
                .max(safe_bounds.x + RADIAL_SAFE_INSET),
        );
        let crown_rect = Rect::new(crown_x, crown_y, title_w, RADIAL_CROWN_H);
        let exact_rect = (exact_pill_w > 0.0).then(|| {
            Rect::new(
                crown_rect.right() + RADIAL_EXACT_BADGE_GAP,
                crown_y + 1.0,
                exact_pill_w,
                RADIAL_CROWN_H - 2.0,
            )
        });
        let hint_rect = exact_hint.map(|hint_str| {
            let max_hw = (safe_bounds.w - RADIAL_SAFE_INSET * 2.0).max(140.0);
            let hw = (metrics.text_width(hint_str, metrics.font.caption)
                + RADIAL_CROWN_PAD_X * 2.0
                + TEXT_SLACK_PX)
                .clamp(120.0, max_hw);
            let hx = (cx - hw * 0.5).clamp(
                safe_bounds.x + RADIAL_SAFE_INSET,
                (safe_bounds.right() - hw - RADIAL_SAFE_INSET)
                    .max(safe_bounds.x + RADIAL_SAFE_INSET),
            );
            Rect::new(
                hx,
                crown_rect.bottom() + RADIAL_HINT_GAP_Y,
                hw,
                RADIAL_HINT_H,
            )
        });

        // Open center exclusion box protecting the Living Hero title & readout.
        let center_exclusion = Rect::new(
            cx - ap_rx * 0.92,
            cy - ap_ry * 0.92,
            ap_rx * 1.84,
            ap_ry * 1.84,
        );
        let mut obstacles = vec![center_exclusion, crown_rect];
        if let Some(er) = exact_rect {
            obstacles.push(er);
        }
        if let Some(hr) = hint_rect {
            obstacles.push(hr);
        }

        // 4. Arrange petals clockwise starting at 12 o'clock (-PI/2) and run AABB separation.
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
            safe_bounds.inset(RADIAL_SAFE_INSET, RADIAL_SAFE_INSET),
        );

        // 5. Co-emit `HitShape::AnnulusArc` sectors for every petal so marking-menu
        //    flicks (> 38 px toward a petal angle) hit deterministically.
        if n > 0 {
            let flick_inner_r =
                RADIAL_MARKING_FLICK_INNER_R.min((ap_rx.min(ap_ry) * 0.85).max(16.0));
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
        }

        // 6. Spoke lines radiating cleanly from the center aperture rim to each petal.
        for (idx, pr) in petal_rects.iter().enumerate() {
            let is_sel = halo.petals[idx].is_selected || idx == halo.selected;
            let [px, py] = pr.center();
            let dx = px - cx;
            let dy = py - cy;
            let dist = dx.hypot(dy).max(1.0);
            let ux = dx / dist;
            let uy = dy / dist;
            let inv_r = ((ux / ap_rx).powi(2) + (uy / ap_ry).powi(2))
                .sqrt()
                .max(1e-4);
            let rim_d = (1.0 / inv_r).min(dist * 0.85);
            let rim_x = cx + ux * rim_d;
            let rim_y = cy + uy * rim_d;

            let (col, w) = if is_sel {
                (theme.focus_ring(ring_accent), 1.8)
            } else {
                (theme.dimmed(theme.border.hairline, 0.70), 1.0)
            };
            dl.polyline(&[(rim_x, rim_y), (px, py)], w, col, 0.0, None);
        }

        // Subtle tether back to `screen_anchor` when sky-clamping moved the halo (e.g. Corner Moons).
        let adx = screen_anchor[0] - cx;
        let ady = screen_anchor[1] - cy;
        if adx * adx + ady * ady > RADIAL_TETHER_MIN_DIST_SQ {
            dl.polyline(
                &[(screen_anchor[0], screen_anchor[1]), (cx, cy)],
                1.2,
                theme.dimmed(ring_accent, 0.45),
                0.0,
                None,
            );
            dl.rounded(
                Rect::new(screen_anchor[0] - 3.5, screen_anchor[1] - 3.5, 7.0, 7.0),
                ring_accent,
                3.5,
            );
        }

        // 7. Glass Crown Title Pill + `=` Exact-Input Pill + Optional Hint Pill.
        let crown_style = PillStyle {
            fill: theme.translucent_overlay(0.95),
            border: theme.subtle_border(ring_accent).with_alpha(0.65),
            text_color: theme.text.primary,
            font_size: metrics.font.small,
            bold: true,
            radius: RADIAL_PETAL_RADIUS,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: RADIAL_CROWN_PAD_X,
        };
        draw_pill(dl, crown_rect, base_title, crown_style, theme);

        if let (Some(er), Some(txt)) = (exact_rect, exact_pill_text.as_deref()) {
            let exact_st = if halo.value_input.is_some() {
                let (bg, border, text_col) = theme.pill_colors(theme.accent.edit, true);
                PillStyle {
                    fill: bg,
                    border: border.with_alpha(0.85),
                    text_color: text_col,
                    font_size: metrics.font.caption,
                    bold: true,
                    radius: RADIAL_PETAL_RADIUS,
                    border_width: 1.0,
                    emissive: 0.0,
                    pad_x: RADIAL_CROWN_PAD_X,
                }
            } else {
                PillStyle {
                    fill: theme.translucent_overlay(0.92),
                    border: theme.border.subtle.mix(theme.border.hairline, 0.65),
                    text_color: theme.text.muted,
                    font_size: metrics.font.caption,
                    bold: false,
                    radius: RADIAL_PETAL_RADIUS,
                    border_width: 1.0,
                    emissive: 0.0,
                    pad_x: RADIAL_CROWN_PAD_X,
                }
            };
            draw_pill(dl, er, txt, exact_st, theme);
        }

        if let (Some(hr), Some(hint_str)) = (hint_rect, exact_hint) {
            let hint_st = PillStyle {
                fill: theme.translucent_overlay(0.94),
                border: theme.subtle_border(theme.accent.edit).with_alpha(0.45),
                text_color: theme.text.secondary,
                font_size: metrics.font.caption,
                bold: false,
                radius: theme.radii.pill,
                border_width: 1.0,
                emissive: 0.0,
                pad_x: RADIAL_CROWN_PAD_X,
            };
            draw_pill(dl, hr, hint_str, hint_st, theme);
        }

        // 8. Glass petal cards + direct `HitShape::Rect` hits layered above annulus arcs.
        for (idx, (petal, pr)) in halo.petals.iter().zip(petal_rects.iter()).enumerate() {
            let selected = petal.is_selected || idx == halo.selected;
            draw_petal_card(
                dl,
                *pr,
                petal,
                selected,
                halo.value_input.is_some(),
                &metrics,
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

    let (fill_top, fill_bot, border) = if selected {
        (
            theme.tint_surface(accent, 0.52),
            theme.surface.overlay.with_alpha(0.96),
            theme.subtle_border(accent).with_alpha(0.65),
        )
    } else {
        (
            theme.translucent_overlay(0.95),
            theme.surface.elevated.with_alpha(0.96),
            theme.border.subtle.mix(theme.border.hairline, 0.65),
        )
    };

    dl.quad_full(
        rect,
        QuadStyle {
            color_top: fill_top,
            color_bottom: fill_bot,
            radius: RADIAL_PETAL_RADIUS,
            border_color: border,
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );
    if selected {
        dl.rounded(
            Rect::new(
                rect.x + 2.0,
                rect.y + RADIAL_PETAL_RAIL_INSET_Y,
                RADIAL_PETAL_RAIL_W,
                (rect.h - RADIAL_PETAL_RAIL_INSET_Y * 2.0).max(4.0),
            ),
            accent,
            RADIAL_PETAL_RAIL_W * 0.5,
        );
    }

    let pad_x = if selected {
        RADIAL_PETAL_PAD_X + 2.0
    } else {
        RADIAL_PETAL_PAD_X
    };
    if petal.is_sculpt && rect.h >= 34.0 {
        let top_h = 19.0;
        let top_y = rect.y + 5.0;
        let tag_w = draw_safe_tag(
            dl,
            rect.x + pad_x,
            top_y,
            top_h,
            &petal.tag,
            selected,
            accent,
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
        draw_fitted_text(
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
            draw_fitted_text(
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
                2.0,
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
        let tag_h = (rect.h - 10.0).clamp(16.0, 20.0);
        let tag_y = rect.y + (rect.h - tag_h) * 0.5;
        let tag_w = draw_safe_tag(
            dl,
            rect.x + pad_x,
            tag_y,
            tag_h,
            &petal.tag,
            selected,
            accent,
            theme,
        );
        let lx = rect.x + pad_x + tag_w + 6.0;
        let right_reserve = if is_subring {
            RADIAL_CHEVRON_SIZE + RADIAL_CHEVRON_GAP
        } else {
            0.0
        };
        let lw = (rect.right() - pad_x - right_reserve - lx).max(0.0);
        draw_fitted_text(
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
    use cadence_app::view::RadialAnchor;

    #[test]
    fn subring_label_strips_chevron_suffix_cleanly() {
        assert_eq!(split_subring_label("Transform >"), ("Transform", true));
        assert_eq!(split_subring_label("Score Jump >"), ("Score Jump", true));
        assert_eq!(split_subring_label("Unplug Wire"), ("Unplug Wire", false));
    }

    #[test]
    fn radial_halo_emits_annulus_arc_hits_subring_chevrons_and_exact_hint() {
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
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        dl.begin_overlay();
        draw_radial_halo(&mut dl, &halo, anchor, bounds, 1.0, &theme);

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

        // Open center aperture falls through to backdrop (does not trigger a flick).
        assert_eq!(dl.hit_test(720.0, 450.0), Some(HitTarget::ModalBackdrop));
        assert_eq!(dl.clip_depth(), 1);
    }
}
