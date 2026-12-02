//! Universal `{h, j, k, l}`-free Focal Radial Halo (`RadialHaloView`) rendered on the
//! overlay layer above whichever surface (`Cluster` or `LeafDrawer`) owns the anchor.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, draw_safe_tag, measure_pill_width,
    mono_text_width, CardFrameSpec, NormGaugeSpec, PillStyle,
};
use cadence_app::view::{RadialHaloView, RadialPetalView};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Render the focal Radial Halo around `screen_anchor` (clamped safely inside `safe_bounds`).
pub fn draw_radial_halo(
    dl: &mut DisplayList,
    halo: &RadialHaloView,
    screen_anchor: [f32; 2],
    safe_bounds: Rect,
    theme: &Theme,
) {
    if safe_bounds.is_empty() {
        return;
    }
    dl.with_clip(safe_bounds, |dl| {
        let n = halo.petals.len();
        let any_sculpt = halo.petals.iter().any(|p| p.is_sculpt);

        let (pw, ph, rx, ry): (f32, f32, f32, f32) = match (any_sculpt, n) {
            (true, 0..=8) => (192.0, 44.0, 224.0, 138.0),
            (true, 9..=12) => (168.0, 40.0, 250.0, 168.0),
            (true, _) => (144.0, 36.0, 276.0, 194.0),
            (false, 0..=8) => (164.0, 30.0, 204.0, 136.0),
            (false, 9..=14) => (148.0, 28.0, 242.0, 166.0),
            (false, _) => (130.0, 26.0, 272.0, 196.0),
        };

        let rx = rx.min((safe_bounds.w * 0.5 - pw * 0.5 - 14.0).max(96.0));
        let ry = ry.min((safe_bounds.h * 0.5 - ph * 0.5 - 14.0).max(74.0));

        let margin_x = rx + pw * 0.5 + 10.0;
        let margin_y = ry + ph * 0.5 + 10.0;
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

        // 1. Soft dimmed backdrop stadium/ellipse + crisp orbital guide ring.
        let back_w = (rx * 2.0 + pw + 40.0).min(safe_bounds.w - 8.0);
        let back_h = (ry * 2.0 + ph + 36.0).min(safe_bounds.h - 8.0);
        let back_rect = Rect::new(cx - back_w * 0.5, cy - back_h * 0.5, back_w, back_h);
        dl.panel(
            back_rect,
            theme.dimmed(theme.surface.canvas, 0.975),
            theme.dimmed(theme.border.hairline, 0.85),
            back_h.min(back_w) * 0.48,
            1.0,
            0.0,
        );

        let ring_steps = 48usize;
        let ring_pts: Vec<(f32, f32)> = (0..=ring_steps)
            .map(|i| {
                let a = (i as f32 / ring_steps as f32) * TAU;
                (cx + rx * a.cos(), cy + ry * a.sin())
            })
            .collect();
        dl.polyline(
            &ring_pts,
            1.25,
            theme.dimmed(theme.border.hairline, 0.65),
            0.0,
            None,
        );

        // 2. Center hub title pill (+ inline `=` exact value string input when active).
        let center_text = if let Some(inp) = &halo.value_input {
            format!("{} · = {}▌", halo.title, inp)
        } else {
            halo.title.clone()
        };
        let mut center_style = PillStyle::active_tab(theme.accent.edit, theme);
        center_style.fill = theme.surface.overlay;
        center_style.emissive = theme.glow.edit_border * 0.65;
        let center_w = measure_pill_width(&center_text, center_style, theme).clamp(112.0, 250.0);
        let center_h = 30.0;
        let center_rect = Rect::new(cx - center_w * 0.5, cy - center_h * 0.5, center_w, center_h);

        // 3. Place petals clockwise starting at 12 o'clock (-PI/2), then run deterministic
        //    AABB separation so adjacent petals and `center_rect` never overlap for any N.
        let mut petal_rects: Vec<Rect> = (0..n)
            .map(|i| {
                let theta = -FRAC_PI_2 + (i as f32 / n.max(1) as f32) * TAU;
                let px = cx + rx * theta.cos() - pw * 0.5;
                let py = cy + ry * theta.sin() - ph * 0.5;
                Rect::new(px, py, pw, ph)
            })
            .collect();

        resolve_petal_collisions(&mut petal_rects, center_rect, safe_bounds.inset(6.0, 6.0));

        // 4. Spoke lines from `(cx, cy)` to each resolved petal center (drawn behind pill & petals).
        for (idx, pr) in petal_rects.iter().enumerate() {
            let is_sel = halo.petals[idx].is_selected || idx == halo.selected;
            let [px, py] = pr.center();
            let (col, w, glow) = if is_sel {
                (theme.accent.edit, 2.2, theme.glow.edit_border * 0.85)
            } else {
                (theme.dimmed(theme.border.hairline, 0.85), 1.25, 0.0)
            };
            dl.polyline(&[(cx, cy), (px, py)], w, col, glow, None);
        }

        // If `screen_anchor` was clamped substantially away from `center_rect`, draw a subtle tether.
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
            dl.rounded_glow(
                Rect::new(screen_anchor[0] - 3.5, screen_anchor[1] - 3.5, 7.0, 7.0),
                theme.accent.edit,
                3.5,
                theme.glow.edit_border * 0.5,
            );
        }

        // 5. Center title pill on top of spoke origins.
        draw_pill(dl, center_rect, &center_text, center_style, theme);

        // 6. Radial petal cards on top of spoke endpoints.
        for (idx, (petal, pr)) in halo.petals.iter().zip(petal_rects.iter()).enumerate() {
            let selected = petal.is_selected || idx == halo.selected;
            draw_petal_card(dl, *pr, petal, selected, theme);
        }
    });
}

fn draw_petal_card(
    dl: &mut DisplayList,
    rect: Rect,
    petal: &RadialPetalView,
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
    let (fill_top, fill_bot, border, bw, glow) = if selected {
        let (sel_bg, sel_border, _) = theme.row_colors(true, true);
        (
            sel_bg,
            theme.surface.overlay,
            sel_border,
            1.8,
            theme.glow.edit_border * 0.75,
        )
    } else {
        (
            theme.surface.overlay,
            theme.surface.elevated,
            theme.border.hairline,
            1.0,
            0.0,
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
            emissive: glow,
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
        draw_norm_gauge(
            dl,
            gauge_rect,
            NormGaugeSpec {
                base_norm: base,
                effective_norm: eff,
                default_norm: None,
                bipolar: false,
                accent,
                emissive: if selected { glow * 0.35 } else { 0.0 },
            },
            theme,
        );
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

fn resolve_petal_collisions(petals: &mut [Rect], center: Rect, bounds: Rect) {
    let gap = 5.0;
    for _ in 0..8 {
        let mut moved = false;
        // Push petals clear of center pill.
        for p in petals.iter_mut() {
            if let Some((dx, dy)) = aabb_push_apart(*p, center, gap + 2.0) {
                p.x += dx;
                p.y += dy;
                moved = true;
            }
        }
        // Pairwise separation across petals.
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
