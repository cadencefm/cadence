//! Universal `{h, j, k, l}`-free Translucent Non-Occluding Focal Radial Halo
//! (`RadialHaloView`) rendered on the overlay layer above whichever surface
//! (`Cluster` or `LeafDrawer`) owns the anchor.
//!
//! Uses a soft workspace scrim (`theme.scrim(0.45)`) paired with an open framed
//! center aperture so the Hub or focused card's title and readout stay visible.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, draw_safe_tag, measure_pill_width,
    mono_text_width, CardFrameSpec, NormGaugeSpec, PillStyle,
};
use cadence_app::view::{RadialHaloView, RadialPetalMeta, RadialPetalView};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Render the translucent non-occluding Radial Halo around `screen_anchor`
/// (clamped safely inside `safe_bounds`), smoothly scaled by `bloom_progress` (`0.0..=1.0`).
#[allow(clippy::too_many_arguments)]
pub fn draw_radial_halo(
    dl: &mut DisplayList,
    halo: &RadialHaloView,
    petal_meta: &[RadialPetalMeta],
    screen_anchor: [f32; 2],
    safe_bounds: Rect,
    bloom_progress: f32,
    theme: &Theme,
) {
    if safe_bounds.is_empty() {
        return;
    }
    dl.with_clip(safe_bounds, |dl| {
        // 1. Soft workspace scrim (`0.45`) keeping spatial graph context legible underneath.
        dl.fill(safe_bounds, theme.scrim(0.45));

        let n = halo.petals.len();
        let any_sculpt = halo.petals.iter().any(|p| p.is_sculpt);

        let (pw, ph, base_rx, base_ry): (f32, f32, f32, f32) = match (any_sculpt, n) {
            (true, 0..=8) => (192.0, 44.0, 232.0, 146.0),
            (true, 9..=12) => (168.0, 40.0, 258.0, 174.0),
            (true, _) => (146.0, 36.0, 280.0, 198.0),
            (false, 0..=8) => (164.0, 30.0, 212.0, 140.0),
            (false, 9..=14) => (148.0, 28.0, 246.0, 170.0),
            (false, _) => (130.0, 26.0, 274.0, 198.0),
        };

        let ease = 1.0 - (1.0 - bloom_progress.clamp(0.0, 1.0)).powi(3);
        let bloom_scale = 0.65 + 0.35 * ease;

        let max_rx = (safe_bounds.w * 0.5 - pw * 0.5 - 14.0).max(96.0);
        let max_ry = (safe_bounds.h * 0.5 - ph * 0.5 - 32.0).max(78.0);
        let rx = (base_rx.min(max_rx)) * bloom_scale;
        let ry = (base_ry.min(max_ry)) * bloom_scale;

        let crown_h = 26.0;
        let margin_x = rx + pw * 0.5 + 10.0;
        let margin_y = ry + ph * 0.5 + crown_h + 12.0;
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

        // 2. Open framed center aperture + subtle outer orbital ring (ZERO opaque center box over Hub!).
        let ring_steps = 48usize;
        let outer_pts: Vec<(f32, f32)> = (0..=ring_steps)
            .map(|i| {
                let a = (i as f32 / ring_steps as f32) * TAU;
                (cx + rx * a.cos(), cy + ry * a.sin())
            })
            .collect();
        dl.polyline(
            &outer_pts,
            1.25,
            theme.dimmed(theme.border.hairline, 0.72),
            0.0,
            None,
        );

        let ap_rx = (rx * 0.48).clamp(64.0, 128.0);
        let ap_ry = (ry * 0.34).clamp(32.0, 52.0);
        let inner_pts: Vec<(f32, f32)> = (0..=ring_steps)
            .map(|i| {
                let a = (i as f32 / ring_steps as f32) * TAU;
                (cx + ap_rx * a.cos(), cy + ap_ry * a.sin())
            })
            .collect();
        dl.polyline(
            &inner_pts,
            1.6,
            theme.dimmed(theme.focus_ring(theme.accent.edit), 0.75),
            0.0,
            None,
        );

        // 3. Crown title pill (and `=` exact value input) positioned cleanly ABOVE the ring
        //    so it never occludes the Hub card's title or parameter readout at `(cx, cy)`.
        let crown_text = if let Some(inp) = &halo.value_input {
            format!("{} · = {}▌", halo.title, inp)
        } else {
            halo.title.clone()
        };
        let mut crown_style = PillStyle::active_tab(theme.accent.edit, theme);
        crown_style.fill = theme.translucent_overlay(0.96);
        crown_style.font_size = theme.font.small;
        crown_style.emissive = 0.0;
        let crown_w = measure_pill_width(&crown_text, crown_style, theme).clamp(112.0, 290.0);
        let crown_y = (cy - ry - ph * 0.5 - crown_h - 8.0).clamp(
            safe_bounds.y + 6.0,
            (safe_bounds.bottom() - crown_h - 6.0).max(safe_bounds.y + 6.0),
        );
        let crown_rect = Rect::new(
            (cx - crown_w * 0.5).clamp(
                safe_bounds.x + 8.0,
                (safe_bounds.right() - crown_w - 8.0).max(safe_bounds.x + 8.0),
            ),
            crown_y,
            crown_w,
            crown_h,
        );

        // Open center exclusion box protecting the Hub/focus card title & readout from petal overlap.
        let center_exclusion = Rect::new(
            cx - ap_rx * 0.92,
            cy - ap_ry * 0.92,
            ap_rx * 1.84,
            ap_ry * 1.84,
        );

        // 4. Place petals clockwise starting at 12 o'clock (-PI/2), then run deterministic
        //    AABB separation against center aperture, crown pill, and sibling petals.
        let mut petal_rects: Vec<Rect> = (0..n)
            .map(|i| {
                let theta = -FRAC_PI_2 + (i as f32 / n.max(1) as f32) * TAU;
                let px = cx + rx * theta.cos() - pw * 0.5;
                let py = cy + ry * theta.sin() - ph * 0.5;
                Rect::new(px, py, pw, ph)
            })
            .collect();

        resolve_petal_collisions(
            &mut petal_rects,
            &[center_exclusion, crown_rect],
            safe_bounds.inset(6.0, 6.0),
        );

        // 5. Spoke lines radiating cleanly from the outer rim of the open center aperture to each petal.
        for (idx, pr) in petal_rects.iter().enumerate() {
            let is_sel = halo.petals[idx].is_selected || idx == halo.selected;
            let [px, py] = pr.center();
            let dx = px - cx;
            let dy = py - cy;
            let dist = (dx * dx + dy * dy).sqrt().max(1.0);
            let ux = dx / dist;
            let uy = dy / dist;
            // Point where ray `(ux, uy)` exits the inner aperture ellipse `(ap_rx, ap_ry)`.
            let inv_r = ((ux / ap_rx).powi(2) + (uy / ap_ry).powi(2))
                .sqrt()
                .max(1e-4);
            let rim_d = (1.0 / inv_r).min(dist * 0.85);
            let rim_x = cx + ux * rim_d;
            let rim_y = cy + uy * rim_d;

            let (col, w) = if is_sel {
                (theme.focus_ring(theme.accent.edit), 2.0)
            } else {
                (theme.dimmed(theme.border.hairline, 0.75), 1.15)
            };
            dl.polyline(&[(rim_x, rim_y), (px, py)], w, col, 0.0, None);
        }

        // If `screen_anchor` was clamped substantially away from `(cx, cy)`, draw a subtle tether.
        let adx = screen_anchor[0] - cx;
        let ady = screen_anchor[1] - cy;
        if adx * adx + ady * ady > 2500.0 {
            dl.polyline(
                &[(screen_anchor[0], screen_anchor[1]), (cx, cy)],
                1.2,
                theme.dimmed(theme.accent.edit, 0.45),
                0.0,
                None,
            );
            dl.rounded(
                Rect::new(screen_anchor[0] - 3.5, screen_anchor[1] - 3.5, 7.0, 7.0),
                theme.accent.edit,
                3.5,
            );
        }

        // 6. Crown title pill & collision-free SafeTag petal cards.
        draw_pill(dl, crown_rect, &crown_text, crown_style, theme);

        for (idx, (petal, pr)) in halo.petals.iter().zip(petal_rects.iter()).enumerate() {
            let selected = petal.is_selected || idx == halo.selected;
            let meta = petal_meta.get(idx).copied().unwrap_or_default();
            draw_petal_card(dl, *pr, petal, meta, selected, theme);
        }
    });
}

fn draw_petal_card(
    dl: &mut DisplayList,
    rect: Rect,
    petal: &RadialPetalView,
    meta: RadialPetalMeta,
    selected: bool,
    theme: &Theme,
) {
    let accent = if selected {
        theme.accent.edit
    } else if petal.is_sculpt {
        theme.accent.focus
    } else {
        theme.accent.routing
    };
    let (fill_top, fill_bot, border, bw) = if selected {
        let (sel_bg, sel_border, _) = theme.row_colors(true, true);
        (sel_bg, theme.surface.overlay, sel_border, 1.8)
    } else {
        (
            theme.translucent_overlay(0.94),
            theme.surface.elevated,
            theme.border.hairline,
            1.0,
        )
    };

    draw_card_frame(
        dl,
        rect,
        CardFrameSpec {
            fill_top,
            fill_bottom: fill_bot,
            border,
            border_width: bw,
            radius: theme.radii.pill,
            emissive: 0.0,
            left_rail: selected.then_some(theme.accent.edit),
            top_rail: None,
        },
        theme,
    );

    let pad_x = if selected { 8.0 } else { 6.0 };
    if petal.is_sculpt && rect.h >= 34.0 {
        let top_h = 18.0;
        let top_y = rect.y + 4.0;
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
        let lx = rect.x + pad_x + tag_w + 5.0;
        let val_font = (theme.font.small - 0.5).max(10.0);
        let val_str = petal.value_label.as_deref().unwrap_or("");
        let val_w = if val_str.is_empty() {
            0.0
        } else {
            mono_text_width(val_str, val_font, theme).min(rect.w * 0.42)
        };
        let lbl_w = (rect.right() - pad_x - val_w - lx - 4.0).max(0.0);
        draw_mono_text(
            dl,
            Rect::new(lx, top_y, lbl_w, top_h),
            &petal.label,
            theme.font.small,
            selected,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );
        if val_w > 0.0 {
            draw_mono_text(
                dl,
                Rect::new(rect.right() - pad_x - val_w, top_y, val_w, top_h),
                val_str,
                val_font,
                true,
                if selected {
                    theme.accent.edit
                } else {
                    theme.text.secondary
                },
                TextAlign::Right,
                theme,
            );
        }

        let base = petal.norm.unwrap_or(0.0);
        let eff = petal.effective_norm.unwrap_or(base);
        let gauge_rect = Rect::new(
            rect.x + pad_x,
            rect.bottom() - 10.0,
            (rect.w - pad_x * 2.0).max(8.0),
            5.5,
        );
        let is_unipolar_zero = !meta.bipolar && base <= 0.004 && eff <= 0.004;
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
                    default_norm: meta.default_norm,
                    bipolar: meta.bipolar,
                    accent,
                    emissive: 0.0,
                },
                theme,
            );
        }
    } else {
        let tag_h = (rect.h - 8.0).clamp(16.0, 20.0);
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
        let lw = (rect.right() - pad_x - lx).max(0.0);
        draw_mono_text(
            dl,
            Rect::new(lx, tag_y, lw, tag_h),
            &petal.label,
            theme.font.small,
            selected,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );
    }
}

fn resolve_petal_collisions(petals: &mut [Rect], obstacles: &[Rect], bounds: Rect) {
    let gap = 5.0;
    for _ in 0..10 {
        let mut moved = false;
        // Push petals clear of open center aperture & crown title pill.
        for obs in obstacles {
            for p in petals.iter_mut() {
                if let Some((dx, dy)) = aabb_push_apart(*p, *obs, gap + 2.0) {
                    p.x += dx;
                    p.y += dy;
                    moved = true;
                }
            }
        }
        // Pairwise separation across sibling petals.
        let len = petals.len();
        for i in 0..len {
            for j in (i + 1)..len {
                if let Some((dx, dy)) = aabb_push_apart(petals[i], petals[j], gap) {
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
