//! Derived deterministic `ScoreRibbonView` canvas across the top of the workspace:
//! `B1`/`B9` bar markers, strictly bounded proportional section widths, distinct
//! playing (emerald) vs focused context (domain accent) spans, volta pass labels,
//! pickup notches, `c` Cue highlights, `t -> v` Vamp lock state, and exact active-span
//! playhead synchronization across mixed meters.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_pill, measure_pill_width, CardFrameSpec, PillStyle,
};
use cadence_app::view::prelude::SignalKind;
use cadence_app::view::{RibbonSpanView, ScoreRibbonView};

pub const SCORE_RIBBON_H: f32 = 46.0;

/// Compute proportional span rectangles strictly bounded inside `[track.x, track.right()]`
/// with zero overflow even on long multi-section timelines or narrow viewports.
pub fn compute_ribbon_span_rects(track: Rect, spans: &[RibbonSpanView], gap: f32) -> Vec<Rect> {
    let n = spans.len();
    if n == 0 || track.is_empty() {
        return Vec::new();
    }
    let eff_gap = if n > 1 {
        gap.min((track.w * 0.18) / (n - 1) as f32)
    } else {
        0.0
    };
    let total_gap = eff_gap * (n.saturating_sub(1) as f32);
    let usable_w = (track.w - total_gap).max(1.0);
    let min_w = (usable_w / n as f32).min(36.0);
    let extra_pool = (usable_w - min_w * n as f32).max(0.0);

    let weights: Vec<f32> = spans.iter().map(|s| s.width_fraction.max(0.001)).collect();
    let sum_w: f32 = weights.iter().sum::<f32>().max(1e-4);

    let mut rects = Vec::with_capacity(n);
    let mut cur_x = track.x;
    for (idx, w_val) in weights.into_iter().enumerate() {
        let sw = if idx + 1 == n {
            (track.right() - cur_x).max(0.0)
        } else {
            (min_w + extra_pool * (w_val / sum_w)).min((track.right() - cur_x).max(0.0))
        };
        rects.push(Rect::new(cur_x, track.y, sw, track.h));
        cur_x += sw + eff_gap;
    }
    rects
}

/// Render the unrolled deterministic Score Ribbon timeline.
pub fn draw_score_ribbon(
    dl: &mut DisplayList,
    rect: Rect,
    ribbon: &ScoreRibbonView,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        dl.fill(rect, theme.surface.recessed);
        dl.fill(
            Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0),
            theme.border.hairline,
        );

        let track = rect.inset(10.0, 5.0);
        if track.is_empty() {
            return;
        }

        if ribbon.spans.is_empty() {
            draw_mono_text(
                dl,
                track,
                "Empty Score Timeline",
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Center,
                theme,
            );
            return;
        }

        let score_col = theme.domain_color(SignalKind::Score);
        let play_col = theme.accent.playhead;
        let span_rects = compute_ribbon_span_rects(track, &ribbon.spans, 4.0);

        for (span, &sr) in ribbon.spans.iter().zip(span_rects.iter()) {
            let is_playing_span = span.is_active && ribbon.playing;
            let (border, bw, glow) = if span.is_vamped {
                (theme.accent.warning_key, 2.0, theme.glow.override_bar)
            } else if span.is_cued {
                (theme.accent.edit, 1.8, theme.glow.edit_border * 0.7)
            } else if is_playing_span {
                (play_col, 1.8, theme.glow.playhead * 0.65)
            } else if span.is_focused_context {
                (score_col, 1.6, theme.glow.focus_border * 0.75)
            } else if span.is_active {
                (theme.subtle_border(play_col), 1.2, 0.0)
            } else {
                (theme.border.hairline, 1.0, 0.0)
            };

            let fill_top = if is_playing_span {
                theme.tint_surface(play_col, 0.42)
            } else if span.is_focused_context {
                theme.tint_surface(score_col, 0.36)
            } else {
                theme.surface.elevated
            };
            let left_rail = if is_playing_span || span.is_active {
                Some(play_col)
            } else if span.is_focused_context {
                Some(score_col)
            } else {
                None
            };
            let top_rail = if span.is_vamped {
                Some(theme.accent.warning_key)
            } else if span.is_focused_context {
                Some(score_col)
            } else {
                None
            };

            draw_card_frame(
                dl,
                sr,
                CardFrameSpec {
                    fill_top,
                    fill_bottom: theme.surface.recessed,
                    border,
                    border_width: bw,
                    radius: theme.radii.pill,
                    emissive: glow,
                    left_rail,
                    top_rail,
                },
                theme,
            );

            if span.is_cued {
                dl.hatched_band(
                    sr.inset(1.5, 1.5),
                    theme.translucent_tint(theme.accent.edit, 0.65),
                    theme.dimmed(theme.accent.edit, 0.0),
                    theme.radii.pill,
                    10.0,
                    0.0,
                );
            }

            // Pickup lead-in notch on left edge when `pickup_steps != 0`.
            if span.pickup_steps != 0 && sr.w >= 48.0 {
                dl.rounded(
                    Rect::new(sr.x + 2.0, sr.bottom() - 6.0, 10.0, 4.0),
                    theme.accent.modulation,
                    2.0,
                );
            }

            // Bar subdivision ticks along bottom inside edge.
            let bars = span.bars.max(1) as usize;
            if bars > 1 && sr.w >= 40.0 {
                for b in 1..bars.min(16) {
                    let bx = sr.x + sr.w * (b as f32 / bars as f32);
                    dl.fill(
                        Rect::new(bx, sr.bottom() - 5.0, 1.0, 4.0),
                        theme.grid_line(true),
                    );
                }
            }

            // Right-aligned badges inside span (`VAMP`, `CUE`, `LOOP`, `pass_label`).
            let mut rx = sr.right() - 6.0;
            let badge_h = 18.0;
            let badge_y = sr.y + (sr.h - badge_h) * 0.5;
            let mut push_tag = |txt: &str, mut st: PillStyle| {
                st.font_size = 10.0;
                st.pad_x = 4.5;
                let w = measure_pill_width(txt, st, theme);
                if rx - w > sr.x + 56.0 {
                    rx -= w;
                    draw_pill(dl, Rect::new(rx, badge_y, w, badge_h), txt, st, theme);
                    rx -= 4.0;
                }
            };

            if span.is_vamped {
                push_tag("VAMP", PillStyle::badge(theme.accent.warning_key, theme));
            } else if span.is_cued {
                push_tag("CUE", PillStyle::badge(theme.accent.edit, theme));
            }
            if span.has_loop_back {
                push_tag("LOOP", PillStyle::badge(theme.accent.modulation, theme));
            }
            if let Some(pass) = &span.pass_label {
                push_tag(pass, PillStyle::subtle(theme));
            }

            // Leading 1-based start-bar marker (`B1`, `B9`, ...) + section name & bar count.
            let bar_num = span.start_bar + 1;
            let mut lx = sr.x + 8.0;
            if sr.w >= 64.0 {
                let b_txt = format!("B{bar_num}");
                let mut b_style = PillStyle::subtle(theme);
                b_style.font_size = 9.5;
                b_style.pad_x = 4.0;
                b_style.text_color = if is_playing_span {
                    play_col
                } else if span.is_focused_context {
                    score_col
                } else {
                    theme.text.muted
                };
                let bw_pill = measure_pill_width(&b_txt, b_style, theme);
                if lx + bw_pill + 24.0 < rx {
                    draw_pill(
                        dl,
                        Rect::new(lx, badge_y + 1.0, bw_pill, badge_h - 2.0),
                        &b_txt,
                        b_style,
                        theme,
                    );
                    lx += bw_pill + 5.0;
                }
            }

            let bar_info = if sr.w >= 112.0 {
                format!("{} · {}b", span.name, span.bars)
            } else {
                span.name.clone()
            };
            let lw = (rx - lx).max(0.0);
            let emphasize = is_playing_span || span.is_focused_context;
            draw_mono_text(
                dl,
                Rect::new(lx, sr.y, lw, sr.h),
                &bar_info,
                theme.font.small,
                emphasize,
                if emphasize {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
                TextAlign::Left,
                theme,
            );
        }

        // Exact playhead coordinate computed directly inside the active span's visual rect
        // (guaranteed synchronized even across mixed time signatures and min-width spans).
        let ph_x = ribbon
            .spans
            .iter()
            .zip(span_rects.iter())
            .find_map(|(sp, sr)| {
                sp.playhead_local_fraction
                    .map(|local| sr.x + sr.w * local.clamp(0.0, 1.0))
            })
            .unwrap_or_else(|| track.x + track.w * ribbon.playhead_fraction.clamp(0.0, 1.0))
            .clamp(track.x, (track.right() - 2.0).max(track.x));

        dl.rounded_glow(
            Rect::new(ph_x - 1.0, rect.y + 2.0, 2.5, rect.h - 4.0),
            play_col,
            1.25,
            theme.glow.playhead,
        );
        dl.rounded_glow(
            Rect::new(ph_x - 4.0, rect.y + 2.0, 8.5, 5.0),
            play_col,
            2.5,
            theme.glow.playhead,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::prelude::NodeId;
    use std::num::NonZeroU64;

    #[test]
    fn ribbon_span_rects_never_overflow_track_right() {
        let track = Rect::new(10.0, 5.0, 780.0, 36.0);
        let spans: Vec<RibbonSpanView> = (0..18)
            .map(|i| RibbonSpanView {
                section_id: NodeId::from(NonZeroU64::new(i as u64 + 1).unwrap()),
                name: format!("Sec {i}"),
                pass_label: None,
                start_bar: i * 4,
                bars: if i % 3 == 0 { 16 } else { 2 },
                width_fraction: if i % 3 == 0 { 0.12 } else { 0.015 },
                pickup_steps: 0,
                has_loop_back: false,
                is_active: i == 5,
                is_focused_context: i == 2,
                is_cued: false,
                is_vamped: false,
                playhead_local_fraction: (i == 5).then_some(0.5),
            })
            .collect();
        let rects = compute_ribbon_span_rects(track, &spans, 4.0);
        assert_eq!(rects.len(), spans.len());
        for (idx, r) in rects.iter().enumerate() {
            assert!(
                r.right() <= track.right() + 0.01,
                "span {idx} overflowed track.right(): {} > {}",
                r.right(),
                track.right()
            );
            if idx > 0 {
                assert!(
                    r.x >= rects[idx - 1].right() - 0.01,
                    "span {idx} overlapped previous span"
                );
            }
        }
    }
}
