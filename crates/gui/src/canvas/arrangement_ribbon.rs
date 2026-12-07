//! Slim Floating Unrolled Arrangement Ribbon (`ArrangementRibbonView`, toggled via `g r`):
//! - Sleek dark-glass outer pill capsule holding proportional rounded pass capsules
//!   (`Intro`, `Verse¹`, `Turn`, `Verse²`, `Chorus¹`, `Bridge Δ`, `Coda`) + right total-bars badge (`17b`)
//! - Vector roadmap markers (`IconId::{Segno, Coda, Loop, Vamp, Diamond}`)
//! - Crisp horizontal `2 px` domain-colored rig density slivers inside each pass capsule
//! - Exact active-pass Vamp lock styling, live emerald playhead needle, and floating hover tooltip
//! - Co-emitted [`HitTarget::RibbonStage`] per span

use crate::canvas::corner_moons::corner_moon_rect;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_glass_top_sheen, draw_mono_text_ui, draw_pill_ui, measure_pill_width_ui, PillStyle,
};
use cadence_app::sheet::pluralize;
use cadence_app::view::prelude::{MoonCorner, SignalKind};
use cadence_app::view::{ArrangementRibbonView, ArrangementSpanView};

/// Vertical margin between top of workspace and floating Arrangement Ribbon (logical px).
pub const RIBBON_TOP_MARGIN_PX: f32 = 8.0;
/// Preferred maximum floating Arrangement Ribbon width at `ui_scale = 1.0`.
pub const RIBBON_MAX_W_PX: f32 = 960.0;
/// Minimum floating Arrangement Ribbon width on compact windows.
pub const RIBBON_MIN_W_PX: f32 = 220.0;
/// Guaranteed horizontal breathing clearance between Ribbon and TL/TR Corner Moons.
pub const RIBBON_MOON_GAP_PX: f32 = 14.0;

const RIBBON_MIN_H_PX: f32 = 36.0;
const RIBBON_OUTER_RADIUS_PX: f32 = 14.5;
const RIBBON_SPAN_RADIUS_PX: f32 = 7.5;
const RIBBON_SPAN_GAP_PX: f32 = 3.5;
const RIBBON_SPAN_MIN_W_PX: f32 = 36.0;
const RIBBON_ICON_MIN_EXTRA_W_PX: f32 = 14.0;
const RIBBON_INNER_PAD_X: f32 = 6.0;
const RIBBON_INNER_PAD_Y: f32 = 3.5;
const RIBBON_TOTAL_BADGE_W_PX: f32 = 36.0;
const RIBBON_TOTAL_BADGE_GAP_PX: f32 = 5.0;
const RIBBON_MICRO_LANE_H_PX: f32 = 1.8;
const RIBBON_MICRO_LANE_GAP_PX: f32 = 1.2;
const RIBBON_MAX_LANES: usize = 5;
const RIBBON_ICON_SIZE_PX: f32 = 8.5;
const RIBBON_PLAYHEAD_W_PX: f32 = 2.0;

/// Compute the floating Arrangement Ribbon rectangle inside `workspace`,
/// strictly clear of the TR Tonnetz Corner Moon while opening full sky above West `§ SCORE`.
pub fn arrangement_ribbon_rect(workspace: Rect, tucked_moons: bool, ui: &UiMetrics) -> Rect {
    if workspace.is_empty() {
        return Rect::default();
    }
    let tr = corner_moon_rect(workspace, MoonCorner::TopRight, tucked_moons, ui);
    let left_bound = workspace.x + 16.0;
    let right_bound = tr.x - RIBBON_MOON_GAP_PX;
    let avail_w = (right_bound - left_bound).max(0.0);
    if avail_w < 80.0 {
        return Rect::default();
    }
    let target_w = (RIBBON_MAX_W_PX * ui.ui_scale)
        .min(avail_w)
        .max(RIBBON_MIN_W_PX.min(avail_w));
    let ideal_x = workspace.x + (workspace.w - target_w) * 0.5;
    let x = ideal_x.clamp(left_bound, (right_bound - target_w).max(left_bound));
    let h = ui.ribbon_h.max(RIBBON_MIN_H_PX).min(workspace.h * 0.14);
    Rect::new(x, workspace.y + RIBBON_TOP_MARGIN_PX, target_w, h)
}

/// Compute strictly bounded proportional span rectangles inside `track`, honoring
/// icon-aware minimum widths so short icon-bearing passes (`⊕ Coda ◆`) stay legible.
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

    // Icon-aware per-span minimums (scaled smoothly if total exceeds `usable_w`).
    let mut mins: Vec<f32> = spans
        .iter()
        .map(|s| {
            let lead_icon = s.is_vamped || s.is_segno || s.is_coda;
            let trail_icon = s.is_fine || s.has_loop_back;
            let icon_extra = (if lead_icon {
                RIBBON_ICON_MIN_EXTRA_W_PX
            } else {
                0.0
            }) + (if trail_icon {
                RIBBON_ICON_MIN_EXTRA_W_PX
            } else {
                0.0
            });
            RIBBON_SPAN_MIN_W_PX + icon_extra
        })
        .collect();
    let sum_mins: f32 = mins.iter().sum::<f32>().max(1e-4);
    if sum_mins > usable_w {
        let scale = usable_w / sum_mins;
        for m in &mut mins {
            *m *= scale;
        }
    }
    let total_min: f32 = mins.iter().sum();
    let extra_pool = (usable_w - total_min).max(0.0);

    let weights: Vec<f32> = spans.iter().map(|s| s.width_fraction.max(0.001)).collect();
    let sum_w: f32 = weights.iter().sum::<f32>().max(1e-4);

    let mut out = Vec::with_capacity(n);
    let mut cur_x = track.x;
    for (idx, (min_w, w_val)) in mins.into_iter().zip(weights).enumerate() {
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

    let outer_r = RIBBON_OUTER_RADIUS_PX.min(rect.h * 0.5);
    dl.with_clip(rect, |dl| {
        let (fill_top, fill_bot, border) = theme.glass_surface(1.0);
        dl.quad_full(
            rect,
            QuadStyle {
                color_top: fill_top,
                color_bottom: fill_bot,
                radius: outer_r,
                border_color: border,
                border_width: 1.0,
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        draw_glass_top_sheen(dl, rect, outer_r, theme.starfield.glass_highlight);

        let inner = rect.inset(RIBBON_INNER_PAD_X, RIBBON_INNER_PAD_Y);
        if inner.is_empty() {
            return;
        }
        if ribbon.spans.is_empty() {
            draw_mono_text_ui(
                dl,
                inner,
                "Arrangement Timeline",
                ui.font.caption,
                false,
                theme.text.muted,
                TextAlign::Center,
                ui,
            );
            return;
        }

        // Reserve compact right total-bars pill (`17b`) when width permits.
        let total_badge_w = (RIBBON_TOTAL_BADGE_W_PX * ui.ui_scale).round();
        let show_total = inner.w >= 260.0 && ribbon.total_bars > 0;
        let track = if show_total {
            Rect::new(
                inner.x,
                inner.y,
                (inner.w - total_badge_w - RIBBON_TOTAL_BADGE_GAP_PX).max(60.0),
                inner.h,
            )
        } else {
            inner
        };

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

        if show_total {
            let badge_rect = Rect::new(
                inner.right() - total_badge_w,
                inner.y + 1.0,
                total_badge_w,
                (inner.h - 2.0).max(10.0),
            );
            let total_lbl = format!("{}b", ribbon.total_bars);
            dl.quad(
                badge_rect,
                QuadStyle::solid(theme.surface.recessed.with_alpha(0.84))
                    .with_radius(RIBBON_SPAN_RADIUS_PX)
                    .with_border(theme.accent.routing.with_alpha(0.32), 0.9),
            );
            draw_mono_text_ui(
                dl,
                badge_rect,
                &total_lbl,
                ui.font.micro.min(badge_rect.h * 0.72),
                true,
                theme.accent.routing,
                TextAlign::Center,
                ui,
            );
        }
    });

    // Floating hover summary capsule cleanly below the Ribbon when hovering a pass span.
    if let Some(hov_idx) = ribbon.hovered_span {
        if let Some(span) = ribbon.spans.get(hov_idx) {
            let capo_txt = if span.capo != 0 {
                format!(" · Capo {:+}st", span.capo)
            } else {
                String::new()
            };
            let parts_lbl = pluralize(span.slivers.len(), "part", "parts");
            let end_bar = span.start_bar + u32::from(span.bars);
            let bar_txt = if span.bars <= 1 {
                format!("B{}", span.start_bar + 1)
            } else {
                format!("B{}–B{end_bar}", span.start_bar + 1)
            };
            let summary = format!(
                "Pass {}/{} · § {} ({bar_txt}) · {parts_lbl}{capo_txt}",
                span.pass, span.total_passes, span.display_label
            );
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro;
            st.pad_x = 10.0;
            st.radius = 9.0;
            st.fill = theme.starfield.card_fill_top;
            st.border = theme.accent.routing.with_alpha(0.55);
            st.text_color = theme.text.primary;
            let pw = measure_pill_width_ui(&summary, st, ui).min(workspace.w - 32.0);
            let ph = (st.font_size + 7.5).max(17.0);
            let pr = Rect::new(
                (rect.center()[0] - pw * 0.5)
                    .clamp(workspace.x + 12.0, workspace.right() - pw - 12.0),
                rect.bottom() + 4.0,
                pw,
                ph,
            );
            draw_pill_ui(dl, pr, &summary, st, ui);
        }
    }

    rect
}

#[allow(clippy::too_many_arguments)]
fn draw_arrangement_span(
    dl: &mut DisplayList,
    sr: Rect,
    span: &ArrangementSpanView,
    playing: bool,
    score_col: Color,
    play_col: Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let is_playing_span = span.is_active && playing;
    let has_capo = span.capo != 0;
    let (fill, border, bw) = if span.is_vamped {
        (theme.accent.edit.with_alpha(0.22), theme.accent.edit, 1.35)
    } else if span.is_hovered {
        (
            theme.accent.routing.with_alpha(0.22),
            theme.accent.routing,
            1.35,
        )
    } else if is_playing_span || span.is_active {
        (play_col.with_alpha(0.20), play_col.with_alpha(0.92), 1.3)
    } else if span.is_cued {
        (
            theme.accent.warning_key.with_alpha(0.20),
            theme.accent.warning_key,
            1.2,
        )
    } else if has_capo {
        (
            theme.accent.modulation.with_alpha(0.16),
            theme.accent.modulation.with_alpha(0.56),
            1.0,
        )
    } else {
        (
            theme.surface.elevated.with_alpha(0.76),
            theme.starfield.glass_border.with_alpha(0.65),
            0.9,
        )
    };

    let fill_bot = fill.mix(theme.surface.recessed.with_alpha(fill.a), 0.28);
    dl.quad(
        sr,
        QuadStyle::gradient(fill, fill_bot)
            .with_radius(RIBBON_SPAN_RADIUS_PX)
            .with_border(border, bw),
    );

    let lane_rows = span
        .slivers
        .first()
        .map_or(0, |s| usize::from(s.lane_count))
        .min(RIBBON_MAX_LANES);
    let lanes_band_h = if lane_rows > 0 {
        (lane_rows as f32) * RIBBON_MICRO_LANE_H_PX
            + (lane_rows.saturating_sub(1) as f32) * RIBBON_MICRO_LANE_GAP_PX
            + 3.5
    } else {
        2.0
    };
    let label_h = (sr.h - lanes_band_h).max(11.0);
    let mut lx = sr.x + 5.0;
    let mut rx = sr.right() - 5.0;

    // Leading nonlinear roadmap marker (`Segno` / `Coda` / `Vamp`).
    let lead_icon = if span.is_vamped {
        Some((IconId::Vamp, theme.accent.edit))
    } else if span.is_segno {
        Some((IconId::Segno, score_col))
    } else if span.is_coda {
        Some((IconId::Coda, score_col))
    } else {
        None
    };
    if let Some((icon, col)) = lead_icon {
        if sr.w >= 42.0 {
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
            lx += RIBBON_ICON_SIZE_PX + 2.5;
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
        if rx - lx >= 36.0 {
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
            rx -= 2.5;
        }
    }

    // Span label (`Intro`, `Verse¹`, `Turn`, `Chorus¹`, `Bridge Δ`, `Coda`)
    let label_w = (rx - lx).max(0.0);
    if label_w >= 14.0 {
        let label = if has_capo && label_w >= 92.0 {
            format!("{} {:+}st", span.display_label, span.capo)
        } else {
            span.display_label.clone()
        };
        let text_col = if span.is_vamped {
            theme.accent.warning_key
        } else if is_playing_span || span.is_active || span.is_hovered {
            theme.text.primary
        } else {
            theme.text.secondary
        };
        let fz = if sr.w < 54.0 {
            (ui.font.micro * 0.88).min(label_h * 0.72)
        } else {
            ui.font.micro.min(label_h * 0.78)
        };
        draw_mono_text_ui(
            dl,
            Rect::new(lx, sr.y + 1.0, label_w, label_h),
            &label,
            fz,
            span.is_active || span.is_hovered || span.is_vamped,
            text_col,
            TextAlign::Center,
            ui,
        );
    }

    // Stacked windowed voice micro-lanes (`1.8 px` rows) plotted at exact `[start_frac..end_frac]`
    // so entrances, dropouts, and half-bar pre-drop breaths read cleanly across the whole song!
    if lane_rows > 0 && sr.w >= 16.0 {
        let sl_pad = 5.0;
        let sl_total_w = (sr.w - sl_pad * 2.0).max(4.0);
        let lanes_h = (lane_rows as f32) * RIBBON_MICRO_LANE_H_PX
            + (lane_rows.saturating_sub(1) as f32) * RIBBON_MICRO_LANE_GAP_PX;
        let band_top = (sr.bottom() - lanes_h - 2.5).max(sr.y + label_h);
        let row_pitch = RIBBON_MICRO_LANE_H_PX + RIBBON_MICRO_LANE_GAP_PX;

        // Subtle dark track guide behind partial-window rows so breath gaps read cleanly.
        let track_col = theme.surface.recessed.with_alpha(0.45);
        for row in 0..lane_rows {
            let ry = band_top + (row as f32) * row_pitch;
            dl.quad(
                Rect::new(sr.x + sl_pad, ry, sl_total_w, RIBBON_MICRO_LANE_H_PX),
                QuadStyle::solid(track_col).with_radius(0.9),
            );
        }

        for sliver in &span.slivers {
            let row = usize::from(sliver.lane_index).min(lane_rows.saturating_sub(1));
            let sf = sliver.start_frac.clamp(0.0, 1.0);
            let ef = sliver.end_frac.clamp(sf, 1.0);
            let sl_x = sr.x + sl_pad + sf * sl_total_w;
            let sl_w = ((ef - sf) * sl_total_w).max(2.2);
            let ry = band_top + (row as f32) * row_pitch;
            let col = theme.domain_color(sliver.domain);
            let c = if span.is_active || span.is_hovered {
                col.with_alpha(0.95)
            } else {
                col.with_alpha(0.76)
            };
            dl.quad(
                Rect::new(sl_x, ry, sl_w, RIBBON_MICRO_LANE_H_PX),
                QuadStyle::solid(c).with_radius(0.9),
            );
        }
    }

    // Live emerald playhead needle + top glowing bead strictly inside active span.
    if let Some(local_frac) = span.playhead_local_fraction {
        let frac = if local_frac.is_finite() {
            local_frac.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = (sr.x + sr.w * frac - RIBBON_PLAYHEAD_W_PX * 0.5).clamp(
            sr.x + 1.5,
            (sr.right() - RIBBON_PLAYHEAD_W_PX - 1.5).max(sr.x + 1.5),
        );
        dl.quad(
            Rect::new(px, sr.y + 1.0, RIBBON_PLAYHEAD_W_PX, (sr.h - 2.0).max(2.0)),
            QuadStyle::solid(play_col)
                .with_radius(1.0)
                .with_emissive(theme.glow.playhead * 0.65),
        );
        let bead_r = 2.4;
        dl.quad(
            Rect::new(
                px + RIBBON_PLAYHEAD_W_PX * 0.5 - bead_r,
                sr.y,
                bead_r * 2.0,
                bead_r * 2.0,
            ),
            QuadStyle::solid(play_col.brighten(0.28)).with_radius(bead_r),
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
            let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
            for tucked in [false, true] {
                let rr = arrangement_ribbon_rect(ws, tucked, &ui);
                assert!(!rr.is_empty());
                let tr = corner_moon_rect(ws, MoonCorner::TopRight, tucked, &ui);
                assert!(rr.x >= ws.x);
                assert!(rr.intersect(tr).is_empty());
            }
        }
    }
}
