//! Derived deterministic `ScoreRibbonView` canvas across the top of the workspace:
//! proportional section bar widths, volta pass labels (`1/2`, `2/2`), pickup markers,
//! `c` Cue highlights, `t -> v` Vamp lock state, and live glowing playhead needle.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_pill, measure_pill_width, CardFrameSpec, PillStyle,
};
use cadence_app::view::prelude::SignalKind;
use cadence_app::view::ScoreRibbonView;

pub const SCORE_RIBBON_H: f32 = 46.0;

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
        let gap = 4.0;
        let total_gap = gap * (ribbon.spans.len().saturating_sub(1) as f32);
        let usable_w = (track.w - total_gap).max(40.0);
        let frac_sum: f32 = ribbon
            .spans
            .iter()
            .map(|s| s.width_fraction.max(0.02))
            .sum::<f32>()
            .max(1e-4);

        let mut cur_x = track.x;
        for (idx, span) in ribbon.spans.iter().enumerate() {
            let sw = if idx + 1 == ribbon.spans.len() {
                (track.right() - cur_x).max(24.0)
            } else {
                (usable_w * (span.width_fraction.max(0.02) / frac_sum)).max(36.0)
            };
            let sr = Rect::new(cur_x, track.y, sw, track.h);

            let (border, bw, glow) = if span.is_vamped {
                (theme.accent.warning_key, 2.0, theme.glow.override_bar)
            } else if span.is_cued {
                (theme.accent.edit, 1.8, theme.glow.edit_border * 0.7)
            } else if span.is_active {
                (score_col, 1.6, theme.glow.focus_border * 0.8)
            } else {
                (theme.border.hairline, 1.0, 0.0)
            };

            let fill_top = if span.is_active {
                theme.tint_surface(score_col, 0.48)
            } else {
                theme.surface.elevated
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
                    left_rail: span.is_active.then_some(score_col),
                    top_rail: span.is_vamped.then_some(theme.accent.warning_key),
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
                if rx - w > sr.x + 48.0 {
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

            let bar_info = format!("{} · {}b", span.name, span.bars);
            let lw = (rx - (sr.x + 8.0)).max(0.0);
            draw_mono_text(
                dl,
                Rect::new(sr.x + 8.0, sr.y, lw, sr.h),
                &bar_info,
                theme.font.small,
                span.is_active,
                if span.is_active {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
                TextAlign::Left,
                theme,
            );

            cur_x += sw + gap;
        }

        // Live glowing playhead needle across the unrolled timeline.
        let ph_x = (track.x + track.w * ribbon.playhead_fraction.clamp(0.0, 1.0))
            .clamp(track.x, track.right() - 2.0);
        dl.rounded_glow(
            Rect::new(ph_x - 1.0, rect.y + 2.0, 2.5, rect.h - 4.0),
            theme.accent.playhead,
            1.25,
            theme.glow.playhead,
        );
        dl.rounded_glow(
            Rect::new(ph_x - 4.0, rect.y + 2.0, 8.5, 5.0),
            theme.accent.playhead,
            2.5,
            theme.glow.playhead,
        );
    });
}
