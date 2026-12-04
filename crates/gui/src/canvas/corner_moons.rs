//! Four symmetrical floating Corner Moons (`TL`, `TR`, `BL`, `BR`) anchored to the
//! workspace corners in `BaseFloat`:
//! - `TL`: Transport, Master Peak Meter, Vamp state, Capo & Active Section Roadmap
//! - `TR`: Harmony & Neo-Riemannian Tonnetz (`P` / `L` / `R` triad flips + beat orbit ring)
//! - `BL`: Contextual Downstream Chain (Auto-Follow `Filter` / `Env` / `Group Bus`) & Pins
//! - `BR`: Performance Macros & Pinned Controls
//!
//! Honors auto-ghosting (`alpha == 0.14`) in `Map` mode whenever `focus_id` overlaps a corner
//! and tucked compact glass badges (`scale == 0.75`, `0.0 px` Lens overlap) in `Lens` mode.

use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_mono_text, draw_norm_gauge, draw_pill, measure_pill_width, NormGaugeSpec, PillStyle,
};
use cadence_app::view::prelude::MoonCorner;
use cadence_app::view::{CornerMoonCardView, CornerMoonsView, MoonControlView, TonnetzMoonView};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Outer margin separating Corner Moons from the workspace edges (logical px).
pub const MOON_MARGIN_PX: f32 = 8.0;
/// Full-scale Corner Moon card width in `Map` mode at `ui_scale = 1.0`.
pub const MOON_FULL_W_PX: f32 = 198.0;
/// Full-scale Corner Moon card height in `Map` mode at `ui_scale = 1.0`.
pub const MOON_FULL_H_PX: f32 = 132.0;
/// Compact tucked Corner Moon card width in `Lens` mode at `ui_scale = 1.0`.
pub const MOON_TUCKED_W_PX: f32 = 136.0;
/// Compact tucked Corner Moon card height in `Lens` mode at `ui_scale = 1.0`.
pub const MOON_TUCKED_H_PX: f32 = 86.0;

const MOON_MAX_W_RATIO_FULL: f32 = 0.24;
const MOON_MAX_W_RATIO_TUCKED: f32 = 0.16;
const MOON_MAX_H_RATIO: f32 = 0.28;
const MOON_UI_SCALE_MIN: f32 = 0.85;
const MOON_UI_SCALE_MAX: f32 = 1.20;
const MOON_CORNER_RADIUS_FULL: f32 = 10.0;
const MOON_CORNER_RADIUS_TUCKED: f32 = 8.0;
const MOON_HEADER_H_FULL: f32 = 24.0;
const MOON_HEADER_H_TUCKED: f32 = 20.0;
const MOON_ROW_H_FULL: f32 = 20.0;
const MOON_ROW_GAP_PX: f32 = 3.0;
const MOON_ARC_SEGMENTS: usize = 20;
const MOON_ORBIT_SEGMENTS: usize = 24;
const MOON_TONNETZ_TRIANGLE_R_PX: f32 = 18.0;
const MOON_ALPHA_MIN_RENDER: f32 = 0.04;
const MOON_FOCUS_BORDER_W: f32 = 2.0;
const MOON_REST_BORDER_W: f32 = 1.0;

/// Compute the deterministic screen rectangle for one Corner Moon strictly inside `workspace`.
pub fn corner_moon_rect(workspace: Rect, corner: MoonCorner, tucked: bool, ui: &UiMetrics) -> Rect {
    if workspace.is_empty() {
        return Rect::default();
    }
    let s = ui.ui_scale.clamp(MOON_UI_SCALE_MIN, MOON_UI_SCALE_MAX);
    let (base_w, base_h, max_w_ratio) = if tucked {
        (MOON_TUCKED_W_PX, MOON_TUCKED_H_PX, MOON_MAX_W_RATIO_TUCKED)
    } else {
        (MOON_FULL_W_PX, MOON_FULL_H_PX, MOON_MAX_W_RATIO_FULL)
    };
    let w = (base_w * s)
        .min((workspace.w * max_w_ratio).max(92.0))
        .min((workspace.w - MOON_MARGIN_PX * 2.0).max(0.0));
    let h = (base_h * s)
        .min((workspace.h * MOON_MAX_H_RATIO).max(62.0))
        .min((workspace.h - MOON_MARGIN_PX * 2.0).max(0.0));

    let x = match corner {
        MoonCorner::TopLeft | MoonCorner::BottomLeft => workspace.x + MOON_MARGIN_PX,
        MoonCorner::TopRight | MoonCorner::BottomRight => workspace.right() - MOON_MARGIN_PX - w,
    };
    let y = match corner {
        MoonCorner::TopLeft | MoonCorner::TopRight => workspace.y + MOON_MARGIN_PX,
        MoonCorner::BottomLeft | MoonCorner::BottomRight => workspace.bottom() - MOON_MARGIN_PX - h,
    };
    Rect::new(x, y, w, h)
}

/// Render all four symmetrical Corner Moons in `BaseFloat` and co-emit their [`HitTarget::CornerMoon`] regions.
pub fn draw_corner_moons(
    dl: &mut DisplayList,
    workspace: Rect,
    moons: &CornerMoonsView,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if workspace.is_empty() {
        return;
    }
    draw_single_moon(dl, workspace, &moons.top_left, None, ui, theme);
    draw_single_moon(
        dl,
        workspace,
        &moons.top_right,
        Some(&moons.tonnetz),
        ui,
        theme,
    );
    draw_single_moon(dl, workspace, &moons.bottom_left, None, ui, theme);
    draw_single_moon(dl, workspace, &moons.bottom_right, None, ui, theme);
}

fn moon_accent(corner: MoonCorner, theme: &Theme) -> Color {
    match corner {
        MoonCorner::TopLeft => theme.accent.playhead,
        MoonCorner::TopRight => theme.accent.focus,
        MoonCorner::BottomLeft => theme.accent.routing,
        MoonCorner::BottomRight => theme.accent.modulation,
    }
}

fn moon_icon(corner: MoonCorner) -> IconId {
    match corner {
        MoonCorner::TopLeft => IconId::Play,
        MoonCorner::TopRight => IconId::Diamond,
        MoonCorner::BottomLeft => IconId::Pin,
        MoonCorner::BottomRight => IconId::Flash,
    }
}

fn moon_hotkey(corner: MoonCorner) -> &'static str {
    match corner {
        MoonCorner::TopLeft => "Alt+1",
        MoonCorner::TopRight => "Alt+2",
        MoonCorner::BottomLeft => "Alt+3",
        MoonCorner::BottomRight => "Alt+4",
    }
}

fn draw_single_moon(
    dl: &mut DisplayList,
    workspace: Rect,
    card: &CornerMoonCardView,
    tonnetz: Option<&TonnetzMoonView>,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let rect = corner_moon_rect(workspace, card.corner, card.tucked, ui);
    if rect.is_empty() {
        return;
    }

    let alpha = if card.alpha.is_finite() {
        card.alpha.clamp(MOON_ALPHA_MIN_RENDER, 1.0)
    } else {
        1.0
    };
    let accent = moon_accent(card.corner, theme);
    let quadrant = card.corner.index() as u8;

    dl.with_clip(rect, |dl| {
        let (fill_top, fill_bot, base_border) = theme.glass_surface(alpha);
        let border = if card.focused {
            theme.dimmed(theme.focus_ring(accent), alpha)
        } else {
            base_border
        };
        let border_w = if card.focused {
            MOON_FOCUS_BORDER_W
        } else {
            MOON_REST_BORDER_W
        };
        let radius = if card.tucked {
            MOON_CORNER_RADIUS_TUCKED
        } else {
            MOON_CORNER_RADIUS_FULL
        };
        let emissive = if card.focused && !card.ghosted {
            theme.glow.focus_border * 1.1
        } else {
            0.0
        };

        dl.quad_full(
            rect,
            QuadStyle {
                color_top: fill_top,
                color_bottom: fill_bot,
                radius,
                border_color: border,
                border_width: border_w,
                emissive,
                hatch_period: 0.0,
            },
        );

        // Subtle 1 px glass top specular highlight.
        dl.fill(
            Rect::new(
                rect.x + radius * 0.6,
                rect.y + 1.0,
                (rect.w - radius * 1.2).max(1.0),
                1.0,
            ),
            theme.dimmed(theme.starfield.glass_highlight, alpha),
        );

        // Subtle orbital corner arc motif anchoring the moon radially to its viewport corner.
        draw_corner_arc_motif(dl, rect, card.corner, accent, alpha, theme);

        // Co-emit whole-moon hit target first so per-item targets win on top.
        dl.push_hit(
            HitTarget::CornerMoon { quadrant, index: 0 },
            HitShape::Rect(rect),
        );

        let pad = if card.tucked { 6.0 } else { 8.0 };
        let inner = rect.inset(pad, pad * 0.8);
        if inner.is_empty() {
            return;
        }

        // Header row: micro-icon + short corner title + [Alt+N] hint pill.
        let hdr_h = if card.tucked {
            MOON_HEADER_H_TUCKED
        } else {
            MOON_HEADER_H_FULL
        };
        let (hdr_rect, body_rect) = inner.split_top(hdr_h);

        let icon_sz = if card.tucked { 10.0 } else { 12.0 };
        dl.icon(
            Rect::new(
                hdr_rect.x,
                hdr_rect.y + (hdr_rect.h - icon_sz) * 0.5,
                icon_sz,
                icon_sz,
            ),
            moon_icon(card.corner),
            theme.dimmed(accent, alpha),
            0.0,
            if card.focused && !card.ghosted {
                theme.glow.focus_border * 0.6
            } else {
                0.0
            },
        );

        let hotkey = moon_hotkey(card.corner);
        let mut hk_st = if card.focused {
            PillStyle::badge(accent, theme)
        } else {
            PillStyle::subtle(theme)
        };
        hk_st.font_size = ui.font.micro;
        hk_st.pad_x = 4.0;
        hk_st.fill = theme.dimmed(hk_st.fill, alpha);
        hk_st.border = theme.dimmed(hk_st.border, alpha);
        hk_st.text_color = theme.dimmed(hk_st.text_color, alpha);
        let hk_w = measure_pill_width(hotkey, hk_st, theme);
        let hk_h = (hdr_rect.h - 4.0).clamp(13.0, 16.0);
        if hdr_rect.w > hk_w + icon_sz + 24.0 {
            draw_pill(
                dl,
                Rect::new(
                    hdr_rect.right() - hk_w,
                    hdr_rect.y + (hdr_rect.h - hk_h) * 0.5,
                    hk_w,
                    hk_h,
                ),
                hotkey,
                hk_st,
                theme,
            );
        }

        let title_x = hdr_rect.x + icon_sz + 5.0;
        let title_w = (hdr_rect.right() - hk_w - 4.0 - title_x).max(20.0);
        let title_label = if card.tucked {
            card.corner.short_label()
        } else {
            card.title.as_str()
        };
        draw_mono_text(
            dl,
            Rect::new(title_x, hdr_rect.y, title_w, hdr_rect.h),
            title_label,
            if card.tucked {
                ui.font.caption
            } else {
                ui.font.small
            },
            true,
            theme.dimmed(theme.text.primary, alpha),
            TextAlign::Left,
            theme,
        );

        // Subtitle readout line (`Verse¹`, `Cm · C Minor`, `Auto-Follow · Motif`, `2 Macros`).
        let sub_h = if card.tucked { 14.0 } else { 16.0 };
        let (sub_rect, content_rect) = body_rect.split_top(sub_h);
        draw_mono_text(
            dl,
            sub_rect,
            &card.subtitle,
            ui.font.micro,
            false,
            theme.dimmed(
                if card.focused {
                    accent
                } else {
                    theme.text.secondary
                },
                alpha,
            ),
            TextAlign::Left,
            theme,
        );

        if content_rect.is_empty() {
            return;
        }

        if let Some(ton) = tonnetz {
            draw_tonnetz_body(
                dl,
                content_rect,
                ton,
                card,
                quadrant,
                accent,
                alpha,
                ui,
                theme,
            );
        } else if card.tucked {
            draw_tucked_summary(dl, content_rect, card, quadrant, accent, alpha, ui, theme);
        } else {
            draw_moon_items(dl, content_rect, card, quadrant, accent, alpha, ui, theme);
        }
    });
}

fn draw_corner_arc_motif(
    dl: &mut DisplayList,
    rect: Rect,
    corner: MoonCorner,
    accent: Color,
    alpha: f32,
    theme: &Theme,
) {
    let r = (rect.w.min(rect.h) * 0.42).clamp(18.0, 48.0);
    let (cx, cy, start_a, end_a) = match corner {
        MoonCorner::TopLeft => (rect.x, rect.y, 0.0, FRAC_PI_2),
        MoonCorner::TopRight => (rect.right(), rect.y, FRAC_PI_2, std::f32::consts::PI),
        MoonCorner::BottomLeft => (rect.x, rect.bottom(), -FRAC_PI_2, 0.0),
        MoonCorner::BottomRight => (
            rect.right(),
            rect.bottom(),
            std::f32::consts::PI,
            std::f32::consts::PI + FRAC_PI_2,
        ),
    };
    let pts: Vec<(f32, f32)> = (0..=MOON_ARC_SEGMENTS)
        .map(|i| {
            let t = i as f32 / MOON_ARC_SEGMENTS as f32;
            let a = start_a + (end_a - start_a) * t;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    dl.polyline(&pts, 1.0, theme.dimmed(accent, 0.22 * alpha), 0.0, None);
}

#[allow(clippy::too_many_arguments)]
fn draw_tonnetz_body(
    dl: &mut DisplayList,
    rect: Rect,
    ton: &TonnetzMoonView,
    card: &CornerMoonCardView,
    quadrant: u8,
    accent: Color,
    alpha: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let badge_h = if card.tucked { 17.0 } else { 20.0 };
    let (visual_area, plr_row) = rect.split_bottom(badge_h + 2.0);

    // Compact Tonnetz Triad Triangle + Beat Orbit Ring when full-scale (and simplified in tucked mode).
    if !card.tucked && visual_area.h >= 28.0 {
        let cx = visual_area.x + visual_area.w * 0.28;
        let cy = visual_area.y + visual_area.h * 0.50;
        let rad = (visual_area.h * 0.40).min(MOON_TONNETZ_TRIANGLE_R_PX);

        // Beat-phase orbit ring.
        let ring: Vec<(f32, f32)> = (0..=MOON_ORBIT_SEGMENTS)
            .map(|i| {
                let a = (i as f32 / MOON_ORBIT_SEGMENTS as f32) * TAU - FRAC_PI_2;
                (cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect();
        dl.polyline(
            &ring,
            1.1,
            theme.dimmed(theme.starfield.tonnetz_edge, alpha),
            0.0,
            None,
        );

        // Tonnetz triad vertices mapped onto the chromatic clock.
        let mut tri_pts: Vec<(f32, f32)> = ton
            .pitch_classes
            .iter()
            .map(|&pc| {
                let a = (f32::from(pc % 12) / 12.0) * TAU - FRAC_PI_2;
                (cx + rad * 0.86 * a.cos(), cy + rad * 0.86 * a.sin())
            })
            .collect();
        if let Some(&first) = tri_pts.first() {
            tri_pts.push(first);
        }
        dl.polyline(
            &tri_pts,
            1.6,
            theme.dimmed(theme.starfield.tonnetz_active, alpha),
            if card.ghosted {
                0.0
            } else {
                theme.glow.focus_border * 0.7
            },
            None,
        );

        // Beat-phase pulse dot orbiting the ring.
        let beat_a = ton.beat_phase.clamp(0.0, 1.0) * TAU - FRAC_PI_2;
        let bx = cx + rad * beat_a.cos();
        let by = cy + rad * beat_a.sin();
        dl.rounded_glow(
            Rect::new(bx - 2.5, by - 2.5, 5.0, 5.0),
            theme.dimmed(theme.accent.playhead, alpha),
            2.5,
            if card.ghosted {
                0.0
            } else {
                theme.glow.playhead * 0.45
            },
        );

        // Right-side Triad & Swing readout.
        let info_x = visual_area.x + visual_area.w * 0.52;
        let info_w = (visual_area.right() - info_x).max(20.0);
        draw_mono_text(
            dl,
            Rect::new(info_x, visual_area.y + 4.0, info_w, 18.0),
            &ton.triad_label,
            ui.font.title,
            true,
            theme.dimmed(theme.text.primary, alpha),
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(info_x, visual_area.y + 23.0, info_w, 14.0),
            &format!("Swing {}", ton.swing_label),
            ui.font.micro,
            false,
            theme.dimmed(theme.text.muted, alpha),
            TextAlign::Left,
            theme,
        );
    }

    // Direct P / L / R Neo-Riemannian transformation badges.
    let gap = 4.0;
    let bw = ((plr_row.w - gap * 2.0) / 3.0).max(20.0);
    let specs = [
        ("P", ton.p_label.as_str(), 0usize),
        ("L", ton.l_label.as_str(), 1usize),
        ("R", ton.r_label.as_str(), 2usize),
    ];
    for (i, (key, target_lbl, item_idx)) in specs.into_iter().enumerate() {
        let bx = plr_row.x + i as f32 * (bw + gap);
        let br = Rect::new(bx, plr_row.y + 1.0, bw, badge_h);
        let is_sel = card.focused && card.items.get(item_idx).is_some_and(|it| it.selected);
        let mut st = if is_sel {
            PillStyle::solid_accent(accent, 0.25, theme)
        } else {
            PillStyle::badge(accent, theme)
        };
        st.font_size = ui.font.micro;
        st.pad_x = 3.0;
        st.fill = theme.dimmed(st.fill, alpha);
        st.border = theme.dimmed(st.border, alpha);
        st.text_color = theme.dimmed(st.text_color, alpha);
        let label = if card.tucked {
            format!("{key}:{target_lbl}")
        } else {
            format!("{key} {target_lbl}")
        };
        draw_pill(dl, br, &label, st, theme);
        dl.push_hit(
            HitTarget::CornerMoon {
                quadrant,
                index: item_idx + 1,
            },
            HitShape::Rect(br),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tucked_summary(
    dl: &mut DisplayList,
    rect: Rect,
    card: &CornerMoonCardView,
    quadrant: u8,
    accent: Color,
    alpha: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if card.items.is_empty() {
        draw_mono_text(
            dl,
            rect,
            "No pins",
            ui.font.micro,
            false,
            theme.dimmed(theme.text.muted, alpha),
            TextAlign::Left,
            theme,
        );
        return;
    }
    let row_h = 16.0_f32.min(rect.h * 0.5);
    for (idx, item) in card.items.iter().take(2).enumerate() {
        let ry = rect.y + idx as f32 * (row_h + 2.0);
        if ry + row_h > rect.bottom() + 1.0 {
            break;
        }
        let rr = Rect::new(rect.x, ry, rect.w, row_h);
        draw_moon_control_row(dl, rr, item, card.focused, accent, alpha, true, ui, theme);
        dl.push_hit(
            HitTarget::CornerMoon {
                quadrant,
                index: idx + 1,
            },
            HitShape::Rect(rr),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_moon_items(
    dl: &mut DisplayList,
    rect: Rect,
    card: &CornerMoonCardView,
    quadrant: u8,
    accent: Color,
    alpha: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if card.items.is_empty() {
        draw_mono_text(
            dl,
            Rect::new(rect.x, rect.y + 4.0, rect.w, 16.0),
            "Pin controls with [z]",
            ui.font.micro,
            false,
            theme.dimmed(theme.text.muted, alpha),
            TextAlign::Left,
            theme,
        );
        return;
    }
    let max_rows = (((rect.h + MOON_ROW_GAP_PX) / (MOON_ROW_H_FULL + MOON_ROW_GAP_PX)).floor()
        as usize)
        .clamp(1, 4);
    for (idx, item) in card.items.iter().take(max_rows).enumerate() {
        let ry = rect.y + idx as f32 * (MOON_ROW_H_FULL + MOON_ROW_GAP_PX);
        if ry + MOON_ROW_H_FULL > rect.bottom() + 1.0 {
            break;
        }
        let rr = Rect::new(rect.x, ry, rect.w, MOON_ROW_H_FULL);
        draw_moon_control_row(dl, rr, item, card.focused, accent, alpha, false, ui, theme);
        dl.push_hit(
            HitTarget::CornerMoon {
                quadrant,
                index: idx + 1,
            },
            HitShape::Rect(rr),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_moon_control_row(
    dl: &mut DisplayList,
    rect: Rect,
    item: &MoonControlView,
    moon_focused: bool,
    accent: Color,
    alpha: f32,
    compact: bool,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let is_active = moon_focused && item.selected;
    if is_active {
        dl.panel(
            rect,
            theme.dimmed(theme.surface.selection, alpha),
            theme.dimmed(theme.focus_ring(accent), alpha),
            theme.radii.badge,
            1.0,
            0.0,
        );
    }
    let inner = rect.inset(3.0, 1.0);
    if inner.is_empty() {
        return;
    }

    let has_bar = item.norm.is_some() && !compact && inner.h >= 16.0;
    let text_h = if has_bar {
        (inner.h - 5.0).max(10.0)
    } else {
        inner.h
    };
    let val_w = (inner.w * 0.44).clamp(34.0, 68.0);
    let lbl_w = (inner.w - val_w - 4.0).max(18.0);

    draw_mono_text(
        dl,
        Rect::new(inner.x, inner.y, lbl_w, text_h),
        &item.label,
        ui.font.micro,
        is_active,
        theme.dimmed(
            if is_active {
                theme.text.primary
            } else {
                theme.text.secondary
            },
            alpha,
        ),
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(inner.right() - val_w, inner.y, val_w, text_h),
        &item.value_text,
        ui.font.micro,
        true,
        theme.dimmed(
            if item.value_text.starts_with('!') {
                theme.meter.clip
            } else if is_active {
                accent
            } else {
                theme.text.primary
            },
            alpha,
        ),
        TextAlign::Right,
        theme,
    );

    if has_bar {
        if let Some(base_norm) = item.norm {
            let eff_norm = item.effective_norm.unwrap_or(base_norm);
            draw_norm_gauge(
                dl,
                Rect::new(inner.x, inner.bottom() - 4.0, inner.w, 4.0),
                NormGaugeSpec {
                    base_norm,
                    effective_norm: eff_norm,
                    default_norm: None,
                    bipolar: false,
                    accent: theme.dimmed(accent, alpha),
                    emissive: 0.0,
                },
                theme,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::prelude::FontFamily;

    #[test]
    fn corner_moons_never_overlap_across_studio_and_compact_viewports() {
        for (w, h) in [(800.0, 520.0), (1440.0, 900.0), (2560.0, 1440.0)] {
            let vp = Rect::new(0.0, 0.0, w, h);
            let ws = Rect::new(0.0, 36.0, w, h - 62.0);
            let ui = UiMetrics::for_family(vp, 1.0, FontFamily::JetBrainsMono);
            for tucked in [false, true] {
                let rects: Vec<Rect> = MoonCorner::ALL
                    .into_iter()
                    .map(|c| corner_moon_rect(ws, c, tucked, &ui))
                    .collect();
                for i in 0..rects.len() {
                    assert!(!rects[i].is_empty());
                    for j in (i + 1)..rects.len() {
                        assert!(
                            rects[i].intersect(rects[j]).is_empty(),
                            "moons {i} and {j} overlap at {w}x{h} (tucked={tucked})"
                        );
                    }
                }
            }
        }
    }
}
