//! Multi-mode Delay (`PingPong` / `Stereo`) tap timeline and Chorus quadrature LFO visualizers.
use super::{
    build_curve_pts, draw_card_header, draw_mode_badge_header, EffectPresentation, ModeBadgeHeader,
};
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use cadence_app::view::{DelayMode, EffectVisualView};

pub(super) fn draw_delay_visual(
    dl: &mut DisplayList,
    area: Rect,
    visual: &EffectVisualView,
    presentation: EffectPresentation,
    bypassed: bool,
    theme: &Theme,
) {
    let EffectVisualView::Delay {
        mode,
        delay_ms,
        grid_steps,
        taps,
        summary,
        ..
    } = visual
    else {
        return;
    };
    let (mode, delay_ms, grid_steps) = (*mode, *delay_ms, *grid_steps);

    // Full-width Rhythmic Step-Grid Feedback Tap Bars.
    let (hdr, body) = presentation.header_and_body(dl, area, theme);
    let tap_l_col = if bypassed {
        theme.text.muted
    } else {
        theme.accent.focus
    };
    let tap_r_col = if bypassed {
        theme.text.muted
    } else {
        theme.accent.routing
    };
    let (mode_badge, badge_col) = match mode {
        DelayMode::PingPong => ("PING-PONG", tap_l_col),
        DelayMode::Stereo => ("STEREO", tap_r_col),
    };
    let hdr_summary = if summary.contains("ms") {
        summary.clone()
    } else {
        format!("{delay_ms:.0} ms · {summary}")
    };
    draw_mode_badge_header(
        dl,
        hdr,
        &ModeBadgeHeader {
            badge: mode_badge,
            badge_col,
            title: "DELAY  ·  STEP TAPS",
            summary: &hdr_summary,
            title_col: tap_l_col,
            bypassed,
        },
        theme,
    );
    if body.h >= 40.0 {
        let (plot_outer, x_axis) = body.split_bottom(14.0);
        let plot = plot_outer.inset(6.0, 4.0);
        if !plot.is_empty() {
            let total_steps = grid_steps.max(4.0);
            let font_sz = theme.font.micro;

            // Beat / bar vertical grid lines + clean non-overlapping step labels.
            let label_stride = if total_steps <= 20.0 {
                4
            } else if total_steps <= 40.0 {
                8
            } else {
                16
            };
            let max_step = total_steps.round() as i32;
            for s in (0..=max_step).step_by(2) {
                let nx = (s as f32 / total_steps).clamp(0.0, 1.0);
                let x = plot.x + plot.w * nx;
                let is_bar = s % 16 == 0;
                let is_beat = s % 4 == 0;
                dl.fill(
                    Rect::new(x, plot.y, 1.0, plot.h),
                    if is_bar {
                        theme.grid_line(true)
                    } else if is_beat {
                        theme.dimmed(theme.grid_line(true), theme.opacity.secondary)
                    } else {
                        theme.grid_line(false)
                    },
                );
                if s % label_stride == 0 {
                    let (rx, align) = if s == 0 {
                        (Rect::new(plot.x, x_axis.y, 34.0, x_axis.h), TextAlign::Left)
                    } else if s == max_step {
                        (
                            Rect::new(plot.right() - 34.0, x_axis.y, 34.0, x_axis.h),
                            TextAlign::Right,
                        )
                    } else {
                        (
                            Rect::new(x - 16.0, x_axis.y, 32.0, x_axis.h),
                            TextAlign::Center,
                        )
                    };
                    dl.text(
                        rx,
                        if s == 0 { "0".into() } else { format!("{s}st") },
                        font_sz,
                        is_bar,
                        theme.text.muted,
                        align,
                    );
                }
            }
            // Baseline hairline.
            dl.fill(
                Rect::new(plot.x, plot.bottom() - 1.0, plot.w, 1.0),
                theme.grid_line(true),
            );

            dl.with_clip(plot, |dl| {
                // Exponential echo decay envelope across non-dry taps.
                let env_pts: Vec<(f32, f32)> = taps
                    .iter()
                    .filter(|t| !t.is_dry)
                    .map(|t| {
                        let x = plot.x + 8.0 + t.x_norm * (plot.w - 16.0).max(1.0);
                        let y = plot.bottom()
                            - 2.0
                            - t.amplitude.clamp(0.0, 1.0) * (plot.h - 10.0).max(1.0);
                        (x, y)
                    })
                    .collect();
                if env_pts.len() >= 2 {
                    dl.polyline(
                        &env_pts,
                        1.3,
                        theme.dimmed(
                            tap_r_col,
                            if bypassed {
                                theme.opacity.faint
                            } else {
                                theme.opacity.secondary
                            },
                        ),
                        theme.glow.none,
                        None,
                    );
                }

                let bar_w = (plot.w / 32.0).clamp(6.0, 14.0);
                let sub_w = (bar_w * 0.52).clamp(3.0, 7.0);
                let pair_gap = 1.5;
                for tap in taps {
                    let cx = plot.x + 8.0 + tap.x_norm * (plot.w - 16.0).max(1.0);
                    let bh = (tap.amplitude.clamp(0.0, 1.0) * (plot.h - 10.0)).max(0.0);
                    if bh < 1.5 {
                        continue;
                    }
                    let top_y = plot.bottom() - 2.0 - bh;
                    if !tap.is_dry && mode == DelayMode::Stereo {
                        // Aligned dual L + R stereo tap bars at each echo step.
                        let left_bar = Rect::new(cx - sub_w - pair_gap * 0.5, top_y, sub_w, bh);
                        let right_bar = Rect::new(cx + pair_gap * 0.5, top_y, sub_w, bh);
                        for (bar, col) in [(left_bar, tap_l_col), (right_bar, tap_r_col)] {
                            dl.gradient_v(
                                bar,
                                col,
                                theme.dimmed(col, theme.opacity.faint),
                                2.0,
                                if bypassed { 0.0 } else { 0.28 },
                            );
                            dl.rounded_glow(
                                Rect::new(bar.x, bar.y, bar.w, 3.0),
                                col,
                                1.5,
                                if bypassed { 0.0 } else { 0.55 },
                            );
                        }
                    } else {
                        let col = if tap.is_dry {
                            theme.text.secondary
                        } else if tap.left_channel {
                            tap_l_col
                        } else {
                            tap_r_col
                        };
                        let bar = Rect::new(cx - bar_w * 0.5, top_y, bar_w, bh);
                        dl.gradient_v(
                            bar,
                            col,
                            theme.dimmed(col, theme.opacity.faint),
                            2.5,
                            if bypassed || tap.is_dry { 0.0 } else { 0.28 },
                        );
                        // Crisp glowing cap.
                        dl.rounded_glow(
                            Rect::new(bar.x, bar.y, bar.w, 3.0),
                            col,
                            1.5,
                            if bypassed || tap.is_dry { 0.0 } else { 0.55 },
                        );
                    }
                }
                if plot.w >= 140.0 && plot.h >= 34.0 {
                    let legend = match mode {
                        DelayMode::PingPong => "L / R BOUNCE",
                        DelayMode::Stereo => "L + R STEREO",
                    };
                    dl.text(
                        Rect::new(plot.right() - 96.0, plot.y + 2.0, 90.0, 12.0),
                        legend,
                        font_sz,
                        true,
                        theme.dimmed(badge_col, theme.opacity.strong),
                        TextAlign::Right,
                    );
                }
            });
        }
    }
}

pub(super) fn draw_chorus_visual(
    dl: &mut DisplayList,
    area: Rect,
    visual: &EffectVisualView,
    presentation: EffectPresentation,
    bypassed: bool,
    theme: &Theme,
) {
    let EffectVisualView::Chorus {
        left_lfo,
        right_lfo,
        phase_deg,
        summary,
        ..
    } = visual
    else {
        return;
    };
    let phase_deg = *phase_deg;

    // Full-width Dual Quadrature LFO Phase/Depth Sine Waves.
    let (hdr, body) = presentation.header_and_body(dl, area, theme);
    let l_col = if bypassed {
        theme.text.muted
    } else {
        theme.accent.focus
    };
    let r_col = if bypassed {
        theme.text.muted
    } else {
        theme.accent.modulation
    };
    draw_card_header(
        dl,
        hdr,
        "QUADRATURE LFO  ·  L / R",
        &format!("L 0° · R +{phase_deg:.0}° · {summary}"),
        l_col,
        theme,
    );
    if left_lfo.len() >= 2 && right_lfo.len() >= 2 && body.h >= 40.0 {
        let (y_axis, plot) = body.inset(0.0, 4.0).split_left(28.0);
        if !plot.is_empty() {
            let bounds = [-1.1_f32, 1.1_f32];
            let mid_y = plot.y + plot.h * 0.5;
            let font_sz = theme.font.micro;
            for (v, label) in [(1.0_f32, "+"), (0.0, "0"), (-1.0, "-")] {
                let yn = ((v - bounds[0]) / (bounds[1] - bounds[0])).clamp(0.0, 1.0);
                let y = plot.bottom() - 3.0 - yn * (plot.h - 6.0).max(1.0);
                dl.fill(
                    Rect::new(plot.x, y, plot.w, if v == 0.0 { 1.2 } else { 1.0 }),
                    theme.grid_line(v == 0.0),
                );
                dl.text(
                    Rect::new(y_axis.x, y - 6.0, y_axis.w - 4.0, 12.0),
                    label,
                    font_sz,
                    v == 0.0,
                    theme.text.muted,
                    TextAlign::Right,
                );
            }
            dl.with_clip(plot, |dl| {
                let lpts = build_curve_pts(left_lfo, bounds, plot);
                let rpts = build_curve_pts(right_lfo, bounds, plot);
                dl.polyline(
                    &lpts,
                    2.0,
                    l_col,
                    if bypassed {
                        0.0
                    } else {
                        theme.glow.scope * 0.75
                    },
                    Some((mid_y, if bypassed { 0.04 } else { 0.14 })),
                );
                dl.polyline(
                    &rpts,
                    2.0,
                    r_col,
                    if bypassed {
                        0.0
                    } else {
                        theme.glow.scope * 0.75
                    },
                    Some((mid_y, if bypassed { 0.03 } else { 0.10 })),
                );
            });
        }
    }
}
