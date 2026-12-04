//! Slim Floating Unrolled Arrangement Ribbon (`ArrangementRibbonView`, toggled via `g r`):
//! - Proportional unrolled pass spans (`Verse¹`, `Verse²`, `Verse³`, `Chorus¹`, `Coda`)
//! - Vector roadmap markers (`IconId::{Segno, Coda, Loop, Vamp, Diamond}`)
//! - Stacked `2 px` domain-colored rig density slivers (`ArrangementSliverView`)
//! - Exact active-pass Vamp brackets, hover cross-illumination highlight, and live playhead needle
//! - Co-emitted [`HitTarget::RibbonStage`] per span

use crate::canvas::corner_moons::corner_moon_rect;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::Theme;
use crate::widgets::primitives::draw_mono_text;
use cadence_app::view::prelude::{MoonCorner, SignalKind};
use cadence_app::view::{ArrangementRibbonView, ArrangementSpanView};

/// Vertical margin between top of workspace and floating Arrangement Ribbon (logical px).
pub const RIBBON_TOP_MARGIN_PX: f32 = 8.0;
/// Preferred maximum floating Arrangement Ribbon width at `ui_scale = 1.0`.
pub const RIBBON_MAX_W_PX: f32 = 780.0;
/// Minimum floating Arrangement Ribbon width on compact windows.
pub const RIBBON_MIN_W_PX: f32 = 200.0;
/// Guaranteed horizontal breathing clearance between Ribbon and TL/TR Corner Moons.
pub const RIBBON_MOON_GAP_PX: f32 = 12.0;

const RIBBON_MIN_H_PX: f32 = 28.0;
const RIBBON_CORNER_RADIUS_PX: f32 = 8.0;
const RIBBON_SPAN_RADIUS_PX: f32 = 4.0;
const RIBBON_SPAN_GAP_PX: f32 = 3.0;
const RIBBON_SPAN_MIN_W_PX: f32 = 28.0;
const RIBBON_INNER_PAD_X: f32 = 6.0;
const RIBBON_INNER_PAD_Y: f32 = 3.0;
const RIBBON_SLIVER_GAP_PX: f32 = 1.0;
const RIBBON_MAX_SLIVERS: usize = 3;
const RIBBON_ICON_SIZE_PX: f32 = 9.0;
const RIBBON_PLAYHEAD_W_PX: f32 = 2.0;
const RIBBON_VAMP_RAIL_H_PX: f32 = 2.0;

/// Compute the centered floating Arrangement Ribbon rectangle inside `workspace`,
/// strictly clear of the TL and TR Corner Moons.
pub fn arrangement_ribbon_rect(workspace: Rect, tucked_moons: bool, ui: &UiMetrics) -> Rect {
    if workspace.is_empty() {
        return Rect::default();
    }
    let tl = corner_moon_rect(workspace, MoonCorner::TopLeft, tucked_moons, ui);
    let tr = corner_moon_rect(workspace, MoonCorner::TopRight, tucked_moons, ui);
    let left_bound = tl.right() + RIBBON_MOON_GAP_PX;
    let right_bound = tr.x - RIBBON_MOON_GAP_PX;
    let avail_w = (right_bound - left_bound).max(0.0);
    if avail_w < 80.0 {
        return Rect::default();
    }
    let target_w = (RIBBON_MAX_W_PX * ui.ui_scale.clamp(0.85, 1.35))
        .min(avail_w)
        .max(RIBBON_MIN_W_PX.min(avail_w));
    let x = left_bound + (avail_w - target_w) * 0.5;
    let h = ui.ribbon_h.max(RIBBON_MIN_H_PX).min(workspace.h * 0.14);
    Rect::new(x, workspace.y + RIBBON_TOP_MARGIN_PX, target_w, h)
}

/// Compute strictly bounded proportional span rectangles inside `track`.
pub fn compute_arrangement_span_rects(
    track: Rect,
    spans: &[ArrangementSpanView],
    gap: f32,
) -> Vec<Rect> {
    let n = spans.len();
    if n == 0 || track.is_empty() {
        return Vec::new();
    }
    let eff_gap = if n > 1 {
        gap.min((track.w * 0.14) / (n - 1) as f32)
    } else {
        0.0
    };
    let total_gap = eff_gap * (n.saturating_sub(1) as f32);
    let usable_w = (track.w - total_gap).max(1.0);
    let min_w = (usable_w / n as f32).min(RIBBON_SPAN_MIN_W_PX);
    let extra_pool = (usable_w - min_w * n as f32).max(0.0);

    let weights: Vec<f32> = spans.iter().map(|s| s.width_fraction.max(0.001)).collect();
    let sum_w: f32 = weights.iter().sum::<f32>().max(1e-4);

    let mut out = Vec::with_capacity(n);
    let mut cur_x = track.x;
    for (idx, w_val) in weights.into_iter().enumerate() {
        let sw = if idx + 1 == n {
            (track.right() - cur_x).max(0.0)
        } else {
            (min_w + extra_pool * (w_val / sum_w)).min((track.right() - cur_x).max(0.0))
        };
        out.push(Rect::new(cur_x, track.y, sw, track.h));
        cur_x += sw + eff_gap;
    }
    out
}

/// Render the Slim Floating Unrolled Arrangement Ribbon when `ribbon.visible == true`,
/// returning its outer screen [`Rect`] (or empty [`Rect`] when hidden).
pub fn draw_arrangement_ribbon(
    dl: &mut DisplayList,
    workspace: Rect,
    ribbon: &ArrangementRibbonView,
    tucked_moons: bool,
    ui: &UiMetrics,
    theme: &Theme,
) -> Rect {
    if !ribbon.visible || workspace.is_empty() {
        return Rect::default();
    }
    let rect = arrangement_ribbon_rect(workspace, tucked_moons, ui);
    if rect.is_empty() {
        return Rect::default();
    }

    dl.with_clip(rect, |dl| {
        let (fill_top, fill_bot, border) = theme.glass_surface(1.0);
        dl.quad_full(
            rect,
            QuadStyle {
                color_top: fill_top,
                color_bottom: fill_bot,
                radius: RIBBON_CORNER_RADIUS_PX,
                border_color: border,
                border_width: 1.0,
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        // Subtle top glass specular edge.
        dl.fill(
            Rect::new(
                rect.x + RIBBON_CORNER_RADIUS_PX * 0.6,
                rect.y + 1.0,
                (rect.w - RIBBON_CORNER_RADIUS_PX * 1.2).max(1.0),
                1.0,
            ),
            theme.starfield.glass_highlight,
        );

        let track = rect.inset(RIBBON_INNER_PAD_X, RIBBON_INNER_PAD_Y);
        if track.is_empty() {
            return;
        }
        if ribbon.spans.is_empty() {
            draw_mono_text(
                dl,
                track,
                "Arrangement Timeline",
                ui.font.caption,
                false,
                theme.text.muted,
                TextAlign::Center,
                theme,
            );
            return;
        }

        let span_rects = compute_arrangement_span_rects(track, &ribbon.spans, RIBBON_SPAN_GAP_PX);
        let score_col = theme.domain_color(SignalKind::Score);
        let play_col = theme.accent.playhead;

        for (span, &sr) in ribbon.spans.iter().zip(span_rects.iter()) {
            if sr.is_empty() {
                continue;
            }
            draw_arrangement_span(dl, sr, span, ribbon.playing, score_col, play_col, ui, theme);
            dl.push_hit(HitTarget::RibbonStage(span.index), HitShape::Rect(sr));
        }
    });

    rect
}

#[allow(clippy::too_many_arguments)]
fn draw_arrangement_span(
    dl: &mut DisplayList,
    sr: Rect,
    span: &ArrangementSpanView,
    playing: bool,
    score_col: crate::theme::Color,
    play_col: crate::theme::Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let is_playing_span = span.is_active && playing;
    let (fill, border, bw, glow) = if span.is_vamped {
        (
            theme.tint_surface(theme.accent.warning_key, 0.36),
            theme.accent.warning_key,
            1.5,
            theme.glow.override_bar * 0.65,
        )
    } else if span.is_hovered {
        (
            theme.tint_surface(theme.accent.focus, 0.42),
            theme.focus_ring(theme.accent.focus),
            1.5,
            theme.glow.focus_border * 0.9,
        )
    } else if is_playing_span {
        (
            theme.tint_surface(play_col, 0.36),
            play_col,
            1.4,
            theme.glow.playhead * 0.5,
        )
    } else if span.is_cued {
        (
            theme.tint_surface(theme.accent.edit, 0.28),
            theme.accent.edit,
            1.3,
            theme.glow.edit_border * 0.5,
        )
    } else if span.is_active {
        (
            theme.tint_surface(score_col, 0.26),
            theme.subtle_border(score_col),
            1.1,
            0.0,
        )
    } else {
        (
            theme.surface.recessed.with_alpha(0.76),
            theme.border.subtle,
            1.0,
            0.0,
        )
    };

    dl.panel(sr, fill, border, RIBBON_SPAN_RADIUS_PX, bw, glow);

    // Exact-pass Vamp bracket rails locking onto this specific unrolled pass.
    if span.is_vamped {
        let v_col = theme.accent.warning_key;
        dl.fill(
            Rect::new(
                sr.x + 2.0,
                sr.y + 1.0,
                (sr.w - 4.0).max(1.0),
                RIBBON_VAMP_RAIL_H_PX,
            ),
            v_col,
        );
        dl.fill(
            Rect::new(
                sr.x + 2.0,
                sr.bottom() - RIBBON_VAMP_RAIL_H_PX - 1.0,
                (sr.w - 4.0).max(1.0),
                RIBBON_VAMP_RAIL_H_PX,
            ),
            v_col,
        );
    }

    // Reserve bottom strip for `2 px` domain-colored rig density slivers.
    let sliver_count = span.slivers.len().min(RIBBON_MAX_SLIVERS);
    let sliver_band_h = if sliver_count > 0 {
        sliver_count as f32 * 2.0 + (sliver_count.saturating_sub(1) as f32) * RIBBON_SLIVER_GAP_PX
    } else {
        0.0
    };
    let label_h = (sr.h - sliver_band_h - 3.0).max(10.0);
    let mut lx = sr.x + 4.0;
    let mut rx = sr.right() - 4.0;

    // Leading nonlinear roadmap marker (`Segno` / `Coda` / `Vamp`).
    let lead_icon = if span.is_vamped {
        Some((IconId::Vamp, theme.accent.warning_key))
    } else if span.is_segno {
        Some((IconId::Segno, score_col))
    } else if span.is_coda {
        Some((IconId::Coda, score_col))
    } else {
        None
    };
    if let Some((icon, col)) = lead_icon {
        if sr.w >= 34.0 {
            dl.icon(
                Rect::new(
                    lx,
                    sr.y + (label_h - RIBBON_ICON_SIZE_PX) * 0.5 + 1.0,
                    RIBBON_ICON_SIZE_PX,
                    RIBBON_ICON_SIZE_PX,
                ),
                icon,
                col,
                0.0,
                0.0,
            );
            lx += RIBBON_ICON_SIZE_PX + 3.0;
        }
    }

    // Trailing nonlinear return / fine marker (`Loop` / `Diamond`).
    let trail_icon = if span.is_fine {
        Some((IconId::Diamond, theme.accent.warning_key))
    } else if span.has_loop_back {
        Some((IconId::Loop, theme.accent.routing))
    } else {
        None
    };
    if let Some((icon, col)) = trail_icon {
        if rx - lx >= 28.0 {
            rx -= RIBBON_ICON_SIZE_PX;
            dl.icon(
                Rect::new(
                    rx,
                    sr.y + (label_h - RIBBON_ICON_SIZE_PX) * 0.5 + 1.0,
                    RIBBON_ICON_SIZE_PX,
                    RIBBON_ICON_SIZE_PX,
                ),
                icon,
                col,
                0.0,
                0.0,
            );
            rx -= 3.0;
        }
    }

    // Span label (`Verse¹`, `Turnaround`, `Chorus²`, `Bridge Delta`, `Coda`) + optional Capo cue.
    let label_w = (rx - lx).max(0.0);
    if label_w >= 14.0 {
        let label = if span.capo != 0 && label_w >= 86.0 {
            format!("{} {:+}st", span.display_label, span.capo)
        } else {
            span.display_label.clone()
        };
        let text_col = if is_playing_span || span.is_hovered || span.is_vamped || span.is_active {
            theme.text.primary
        } else {
            theme.text.secondary
        };
        draw_mono_text(
            dl,
            Rect::new(lx, sr.y + 1.0, label_w, label_h),
            &label,
            ui.font.micro,
            span.is_active || span.is_hovered,
            text_col,
            TextAlign::Center,
            theme,
        );
    }

    // Stacked `2 px` domain-colored rig density slivers along the bottom of the span.
    if sliver_count > 0 && sr.w > 8.0 {
        let sl_x = sr.x + 3.0;
        let sl_w = (sr.w - 6.0).max(2.0);
        let base_y = sr.bottom() - 2.0;
        for (i, sliver) in span.slivers.iter().take(sliver_count).enumerate() {
            let sh = sliver.height_px.clamp(1.5, 2.5);
            let sy = base_y - (i as f32) * (sh + RIBBON_SLIVER_GAP_PX) - sh;
            let col = theme.domain_color(sliver.domain);
            dl.rounded(
                Rect::new(sl_x, sy, sl_w, sh),
                if span.is_hovered || span.is_active {
                    col
                } else {
                    theme.dimmed(col, 0.72)
                },
                1.0,
            );
        }
    }

    // Exact active-pass emerald playhead needle strictly inside this span.
    if let Some(local_frac) = span.playhead_local_fraction {
        let frac = if local_frac.is_finite() {
            local_frac.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = (sr.x + sr.w * frac - RIBBON_PLAYHEAD_W_PX * 0.5).clamp(
            sr.x + 1.0,
            (sr.right() - RIBBON_PLAYHEAD_W_PX - 1.0).max(sr.x + 1.0),
        );
        dl.rounded_glow(
            Rect::new(px, sr.y + 1.0, RIBBON_PLAYHEAD_W_PX, (sr.h - 2.0).max(2.0)),
            play_col,
            1.0,
            theme.glow.playhead,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::prelude::FontFamily;

    #[test]
    fn arrangement_ribbon_never_overlaps_top_corner_moons() {
        for (w, h) in [(800.0, 520.0), (1440.0, 900.0), (2560.0, 1440.0)] {
            let vp = Rect::new(0.0, 0.0, w, h);
            let ws = Rect::new(0.0, 36.0, w, h - 62.0);
            let ui = UiMetrics::for_family(vp, 1.0, FontFamily::JetBrainsMono);
            for tucked in [false, true] {
                let rr = arrangement_ribbon_rect(ws, tucked, &ui);
                assert!(!rr.is_empty());
                let tl = corner_moon_rect(ws, MoonCorner::TopLeft, tucked, &ui);
                let tr = corner_moon_rect(ws, MoonCorner::TopRight, tucked, &ui);
                assert!(rr.intersect(tl).is_empty());
                assert!(rr.intersect(tr).is_empty());
            }
        }
    }
}
