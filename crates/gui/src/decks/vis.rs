//! Shared pure-theme GPU visualizer card, header, badge, log-frequency grid,
//! oscilloscope, shaded modulation corridor, 2D control handle, and telemetry
//! meter primitives (SPOT).
//!
//! Composed by both [`crate::decks::effect`] and [`crate::decks::instrument`] so
//! studio visualizer chrome stays visually consistent across insert FX and
//! Eurorack Rack modules with zero duplicated layout/grid code and zero hardcoded
//! RGBA outside [`crate::theme`].
use crate::display::{sample_curve_y, trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::{CardShell, Oscilloscope};
use cadence_app::view::FreqAxisView;

/// Split a visualizer row into a primary left card and an optional right-side
/// telemetry/scope card separated by a crisp 6 px gutter when `area.w >= min_total_w`.
#[inline]
pub(crate) fn split_side_card(area: Rect, min_total_w: f32, side_w: f32) -> (Rect, Option<Rect>) {
    if area.w >= min_total_w {
        let (left, right) = area.split_right(side_w);
        (
            Rect::new(left.x, left.y, (left.w - 6.0).max(0.0), left.h),
            Some(right),
        )
    } else {
        (area, None)
    }
}

/// Draw a recessed stage-glass visualizer card container (`CardShell::stage_glass`:
/// 2-stop vertical glass gradient + subtle top-edge specular sheen + crisp hairline rim)
/// and return its padded inner content rect.
#[inline]
pub(crate) fn draw_card_panel(dl: &mut DisplayList, rect: Rect, theme: &Theme) -> Rect {
    let pad_y = if rect.h < 96.0 { 4.0 } else { 5.0 };
    let mut shell = CardShell::stage_glass(theme.radii.pill, 8.0, pad_y);
    shell.shadow_offset_y = 1.5;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.12;
    shell.sheen_inset_x = 8.0;
    shell.draw(dl, rect, theme)
}

/// Draw a clip-safe visualizer card header with a left-aligned bold title and optional
/// right-aligned summary label (strictly styled from `&Theme`, zero text overlap).
pub(crate) fn draw_card_header(
    dl: &mut DisplayList,
    hdr: Rect,
    title: &str,
    right_summary: Option<&str>,
    title_col: Color,
    right_bold: bool,
    theme: &Theme,
) {
    if hdr.is_empty() {
        return;
    }
    dl.with_clip(hdr, |dl| {
        let font = theme.font.small - 1.0;
        let cw = theme.char_width(font);
        let natural_title_w = (title.chars().count() as f32 * cw + 6.0).min(hdr.w);
        let right_w = right_summary
            .filter(|s| !s.is_empty())
            .map(|s| {
                let max_r = (hdr.w - natural_title_w.min(hdr.w * 0.52) - 6.0).max(0.0);
                (s.chars().count() as f32 * cw + 6.0).min(max_r)
            })
            .unwrap_or(0.0);
        let title_w = (hdr.w - right_w - if right_w > 0.0 { 6.0 } else { 0.0 }).max(0.0);
        if !title.is_empty() && title_w >= 8.0 {
            let max_t = (title_w / cw).floor().max(1.0) as usize;
            dl.text(
                Rect::new(hdr.x, hdr.y, title_w, hdr.h),
                trim_label(title, max_t),
                font,
                true,
                title_col,
                TextAlign::Left,
            );
        }
        if let Some(summary) = right_summary.filter(|s| !s.is_empty()) {
            if right_w >= 28.0 {
                let max_r = (right_w / cw).floor().max(2.0) as usize;
                dl.text(
                    Rect::new(hdr.right() - right_w, hdr.y, right_w, hdr.h),
                    trim_label(summary, max_r),
                    font,
                    right_bold,
                    theme.text.secondary,
                    TextAlign::Right,
                );
            }
        }
    });
}

/// Draw a clip-safe visualizer card header featuring 1..N semantic badge pills on the left,
/// followed by the card title and an optional right-aligned summary label.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_badge_header(
    dl: &mut DisplayList,
    hdr: Rect,
    badges: &[(&str, Color)],
    title: &str,
    right_summary: Option<&str>,
    title_color: Color,
    bypassed: bool,
    theme: &Theme,
) {
    if hdr.is_empty() {
        return;
    }
    dl.with_clip(hdr, |dl| {
        let bfont = theme.font.small - 1.5;
        let bcw = theme.char_width(bfont);
        let bh = (hdr.h - 2.0).clamp(12.0, 16.0);
        let by = hdr.y + ((hdr.h - bh) * 0.5).max(0.0);

        let trailing_reserve = if title.is_empty() && right_summary.is_none_or(str::is_empty) {
            0.0
        } else {
            28.0
        };
        let mut x = hdr.x;
        for &(text, col) in badges {
            if text.is_empty() {
                continue;
            }
            let bw = (text.chars().count() as f32 * bcw + 10.0).min((hdr.right() - x).max(0.0));
            if bw < 20.0 || x + bw > hdr.right() - trailing_reserve {
                break;
            }
            let br = Rect::new(x, by, bw, bh);
            let (pill_bg, pill_border, pill_text) = theme.pill_colors(col, false);
            let (bg, border, fg, glow) = if bypassed {
                (
                    theme.dimmed(pill_bg, 0.55),
                    theme.dimmed(pill_border, 0.55),
                    theme.dimmed(pill_text, 0.72),
                    0.0,
                )
            } else {
                (pill_bg, pill_border, pill_text, 0.12)
            };
            dl.panel(br, bg, border, theme.radii.badge, 1.0, glow);
            dl.text(br, text, bfont, true, fg, TextAlign::Center);
            x += bw + 6.0;
        }

        let rest_w = (hdr.right() - x).max(0.0);
        if rest_w >= 24.0 {
            let show_right = right_summary.filter(|s| !s.is_empty() && rest_w >= 96.0);
            draw_card_header(
                dl,
                Rect::new(x, hdr.y, rest_w, hdr.h),
                title,
                show_right,
                title_color,
                false,
                theme,
            );
        }
    });
}

/// Draw a unified stage-glass live dry oscilloscope card composing [`Oscilloscope`]
/// (trigger-locked rising-zero-crossing phosphor scope with silence floor and ±6 dB graticules).
pub(crate) fn draw_dry_scope_card(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    right_badge: Option<&str>,
    waveform: &[f32],
    color: Color,
    theme: &Theme,
) {
    let inner = draw_card_panel(dl, rect, theme);
    if inner.is_empty() {
        return;
    }
    let (hdr, body) = inner.split_top(16.0);
    draw_card_header(dl, hdr, title, right_badge, color, true, theme);
    let plot = Rect::new(body.x, body.y + 2.0, body.w, (body.h - 2.0).max(0.0));
    if plot.is_empty() {
        return;
    }
    dl.with_clip(plot, |dl| {
        Oscilloscope::new(waveform, color)
            .stroke_width(1.35)
            .fill_alpha(Some(0.10))
            .framed(true)
            .show_graticules(false)
            .trigger_lock(true)
            .draw(dl, plot, theme);
    });
}

/// Draw a floating translucent readout callout pill anchored directly above or below a 2D plot
/// control handle (`[cx, cy]`), clamped cleanly inside `plot`.
pub(crate) fn draw_handle_callout_pill(
    dl: &mut DisplayList,
    plot: Rect,
    handle: [f32; 2],
    label: &str,
    accent: Color,
    bypassed: bool,
    theme: &Theme,
) {
    let mut placed = Vec::new();
    let _ = draw_handle_callout_pill_avoiding(
        dl,
        plot,
        handle,
        label,
        accent,
        bypassed,
        &mut placed,
        theme,
    );
}

/// Draw a floating readout callout pill anchored above or below `handle` without overlapping
/// any previously placed callout rects in `placed` (trying the opposite vertical side of `handle`
/// first before eliding).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_handle_callout_pill_avoiding(
    dl: &mut DisplayList,
    plot: Rect,
    handle: [f32; 2],
    label: &str,
    accent: Color,
    bypassed: bool,
    placed: &mut Vec<Rect>,
    theme: &Theme,
) -> Option<Rect> {
    if label.is_empty()
        || plot.w < 112.0
        || plot.h < 38.0
        || !handle[0].is_finite()
        || !handle[1].is_finite()
    {
        return None;
    }
    let tag_font = (theme.font.small - 2.0).max(8.5);
    let cw = theme.char_width(tag_font);
    let tag_w = (label.chars().count() as f32 * cw + 10.0).min((plot.w - 8.0).max(36.0));
    let tag_h = (tag_font + 5.0).max(15.0);
    let tag_x = (handle[0] - tag_w * 0.5)
        .clamp(plot.x + 4.0, (plot.right() - tag_w - 4.0).max(plot.x + 4.0));
    let above_y = handle[1] - tag_h - 8.0;
    let below_y = handle[1] + 9.0;
    let can_above = above_y >= plot.y + 2.0;
    let can_below = below_y + tag_h <= plot.bottom() - 2.0;

    let candidates: [Option<f32>; 2] = if can_above {
        [Some(above_y), can_below.then_some(below_y)]
    } else {
        [
            Some(below_y.min((plot.bottom() - tag_h - 3.0).max(plot.y + 2.0))),
            (handle[1] - plot.y >= tag_h + 4.0)
                .then_some((handle[1] - tag_h - 4.0).max(plot.y + 2.0)),
        ]
    };

    let chosen = candidates.into_iter().flatten().find_map(|y| {
        let rect = Rect::new(tag_x, y, tag_w, tag_h);
        placed
            .iter()
            .all(|prev| prev.expand(3.0).intersect(rect).is_empty())
            .then_some(rect)
    })?;

    let col = if bypassed { theme.text.muted } else { accent };
    dl.panel(
        chosen,
        theme.translucent_overlay(0.94),
        theme.subtle_border(col),
        theme.radii.badge,
        1.0,
        if bypassed { 0.0 } else { 0.14 },
    );
    let max_chars = ((tag_w - 6.0) / cw).max(1.0) as usize;
    dl.text(
        chosen,
        trim_label(label, max_chars),
        tag_font,
        true,
        col,
        TextAlign::Center,
    );
    placed.push(chosen);
    Some(chosen)
}

/// Draw a crisp glowing 2D control handle ring (analytical radial optical halo +
/// translucent outer ring + bright solid inner dot) for Bode plots, dynamics knees,
/// and envelope breakpoints.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_control_handle(
    dl: &mut DisplayList,
    cx: f32,
    cy: f32,
    accent: Color,
    primary: bool,
    bypassed: bool,
    emissive: f32,
    theme: &Theme,
) {
    if !cx.is_finite() || !cy.is_finite() {
        return;
    }
    let (glow_r, ring_r, dot_r, border_w) = if primary {
        (11.5, 5.8, 2.8, 1.45)
    } else {
        (7.5, 4.2, 2.1, 1.15)
    };
    let ring_col = if bypassed {
        theme.dimmed(accent, 0.55)
    } else {
        theme.focus_ring(accent)
    };
    if !bypassed && emissive > 0.01 {
        dl.quad_full(
            Rect::new(cx - glow_r, cy - glow_r, glow_r * 2.0, glow_r * 2.0),
            QuadStyle::radial_glow(
                theme.dimmed(accent, if primary { 0.36 } else { 0.26 }),
                glow_r,
                emissive * 0.48,
            ),
        );
    }
    dl.panel(
        Rect::new(cx - ring_r, cy - ring_r, ring_r * 2.0, ring_r * 2.0),
        theme.translucent_overlay(if primary { 0.88 } else { 0.82 }),
        ring_col,
        ring_r,
        border_w,
        if bypassed { 0.0 } else { emissive * 0.62 },
    );
    dl.rounded_glow(
        Rect::new(cx - dot_r, cy - dot_r, dot_r * 2.0, dot_r * 2.0),
        accent,
        dot_r,
        if bypassed { 0.0 } else { emissive },
    );
}

/// Shade a directional translucent modulation sweep corridor between `static_curve`
/// and `mod_curve` inside `plot` for vertical scalar `bounds = [min, max]`.
///
/// The vertical gradient runs brighter along the live modulated edge and softens
/// smoothly toward the static baseline curve so positive boosts and negative cuts
/// read clearly across both dark and light themes.
pub(crate) fn draw_curve_corridor(
    dl: &mut DisplayList,
    plot: Rect,
    static_curve: &[f32],
    mod_curve: &[f32],
    bounds: [f32; 2],
    color: Color,
    theme: &Theme,
) {
    if plot.is_empty() || static_curve.len() < 2 || mod_curve.len() < 2 {
        return;
    }
    let bins = ((plot.w / 2.5).ceil() as usize).clamp(32, 160);
    let bin_w = plot.w / bins as f32;
    let hi_col = theme.translucent_tint(color, 0.92);
    let lo_col = theme.translucent_tint(color, 0.18);

    for i in 0..bins {
        let nx = (i as f32 + 0.5) / bins as f32;
        let y_stat = sample_curve_y(static_curve, nx, bounds, plot);
        let y_mod = sample_curve_y(mod_curve, nx, bounds, plot);
        let diff = (y_stat - y_mod).abs();
        if diff < 0.75 {
            continue;
        }
        let x0 = plot.x + i as f32 * bin_w;
        let y_top = y_stat.min(y_mod);
        let (top_col, bot_col) = if y_mod < y_stat {
            (hi_col, lo_col)
        } else {
            (lo_col, hi_col)
        };
        dl.gradient_v(
            Rect::new(x0, y_top, bin_w + 0.5, diff),
            top_col,
            bot_col,
            0.0,
            0.0,
        );
    }
}

/// Draw vertical logarithmic frequency reference lines across `[20 Hz .. axis.high_hz]`
/// from pre-normalized [`FreqAxisView`] coordinates.
pub(crate) fn draw_log_freq_grid(
    dl: &mut DisplayList,
    plot: Rect,
    axis: &FreqAxisView,
    include_minor: bool,
    theme: &Theme,
) {
    for entry in axis.grid_lines.into_iter().flatten() {
        let (norm_x, is_major) = entry;
        if !include_minor && !is_major {
            continue;
        }
        let x = plot.x + plot.w * norm_x;
        let major = include_minor && is_major;
        let line_col = if major {
            theme.dimmed(theme.grid_line(true), 0.72)
        } else {
            theme.grid_line(false)
        };
        dl.fill(Rect::new(x, plot.y, 1.0, plot.h), line_col);
    }
}

/// Draw logarithmic frequency reference gridlines plus formatted x-axis frequency tick labels
/// across `[20 Hz .. axis.high_hz]`.
pub(crate) fn draw_freq_ticks_and_grid(
    dl: &mut DisplayList,
    plot: Rect,
    x_axis: Rect,
    axis: &FreqAxisView,
    theme: &Theme,
) {
    draw_log_freq_grid(dl, plot, axis, true, theme);
    let font_sz = theme.font.small - 2.0;
    let show_10k = plot.w >= 320.0 && axis.high_hz >= 14_000.0;
    for (nx, is_10k, label, align) in [
        (0.0_f32, false, "20Hz", TextAlign::Left),
        (axis.norm_100, false, "100", TextAlign::Center),
        (axis.norm_1k, false, "1k", TextAlign::Center),
        (axis.norm_10k, true, "10k", TextAlign::Center),
        (1.0, false, axis.right_label.as_str(), TextAlign::Right),
    ] {
        if is_10k && !show_10k {
            continue;
        }
        let rx = match align {
            TextAlign::Left => Rect::new(plot.x, x_axis.y, 38.0, x_axis.h),
            TextAlign::Right => Rect::new(plot.right() - 38.0, x_axis.y, 38.0, x_axis.h),
            TextAlign::Center => Rect::new(plot.x + plot.w * nx - 20.0, x_axis.y, 40.0, x_axis.h),
        };
        dl.text(rx, label, font_sz, false, theme.text.muted, align);
    }
}

/// Draw a horizontal `0 dB` reference line inside `plot` for vertical dB `bounds = [min, max]`
/// (with 3 px top/bottom plot inset matching `build_curve_pts`) and return its `y` coordinate.
#[inline]
pub(crate) fn draw_zero_db_line(
    dl: &mut DisplayList,
    plot: Rect,
    bounds: [f32; 2],
    theme: &Theme,
) -> f32 {
    let span = (bounds[1] - bounds[0]).max(1e-4);
    let zero_norm = ((0.0 - bounds[0]) / span).clamp(0.0, 1.0);
    let zero_y = plot.bottom() - 3.0 - zero_norm * (plot.h - 6.0).max(1.0);
    dl.fill(
        Rect::new(plot.x, zero_y, plot.w, 1.0),
        theme.grid_line(true),
    );
    zero_y
}

/// Draw a stacked label/value readout above a glowing horizontal normalized meter bar.
pub(crate) fn draw_meter_bar_row(
    dl: &mut DisplayList,
    rect: Rect,
    label: &str,
    value_text: &str,
    norm: f32,
    color: Color,
    theme: &Theme,
) {
    if rect.h < 16.0 || rect.w < 40.0 {
        return;
    }
    let font_sz = theme.font.small - 1.5;
    let label_h = (rect.h - 6.0).clamp(11.0, 13.0);
    let (top, bot) = rect.split_top(label_h);
    dl.text(
        top,
        label,
        font_sz,
        false,
        theme.text.muted,
        TextAlign::Left,
    );
    dl.text(
        top,
        value_text,
        font_sz,
        true,
        theme.text.primary,
        TextAlign::Right,
    );
    let bar_h = if rect.h < 22.0 { 4.0 } else { 5.0 };
    let track = Rect::new(bot.x, bot.y + 1.0, bot.w, bar_h);
    dl.rounded(track, theme.meter.track_bg, bar_h * 0.5);
    let fw = (track.w * norm.clamp(0.0, 1.0)).max(0.0);
    if fw > 0.5 {
        dl.rounded_glow(
            Rect::new(track.x, track.y, fw, track.h),
            color,
            bar_h * 0.5,
            0.20,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vis_primitives_stage_glass_dry_scope_corridor_and_handle_balance_clips() {
        let wave: Vec<f32> = (0..128)
            .map(|i| ((i as f32 / 32.0 + 0.25) * std::f32::consts::TAU).sin() * 0.7)
            .collect();
        let stat_db: Vec<f32> = (0..64).map(|i| -(i as f32) * 0.4).collect();
        let mod_db: Vec<f32> = (0..64).map(|i| -(i as f32) * 0.2 + 4.0).collect();

        for theme in [Theme::cadence_dark(), Theme::studio_light()] {
            let mut dl = DisplayList::new(640.0, 260.0, 1.0);
            let left = Rect::new(10.0, 10.0, 380.0, 180.0);
            let right = Rect::new(396.0, 10.0, 230.0, 180.0);

            let inner = draw_card_panel(&mut dl, left, &theme);
            let (hdr, plot) = inner.split_top(18.0);
            draw_badge_header(
                &mut dl,
                hdr,
                &[("FLT", theme.accent.warning_key)],
                "Acid LP",
                Some("1.2 kHz"),
                theme.accent.warning_key,
                false,
                &theme,
            );
            dl.with_clip(plot, |dl| {
                let axis = FreqAxisView::for_high_hz(9_900.0);
                draw_log_freq_grid(dl, plot, &axis, true, &theme);
                draw_curve_corridor(
                    dl,
                    plot,
                    &stat_db,
                    &mod_db,
                    [-48.0, 18.0],
                    theme.accent.modulation,
                    &theme,
                );
                draw_control_handle(
                    dl,
                    plot.x + plot.w * 0.5,
                    plot.y + plot.h * 0.4,
                    theme.accent.warning_key,
                    true,
                    false,
                    0.5,
                    &theme,
                );
            });

            draw_dry_scope_card(
                &mut dl,
                right,
                "DRY SCOPE",
                Some("2 PINS"),
                &wave,
                theme.accent.focus,
                &theme,
            );

            assert_eq!(dl.clip_depth(), 1);
            assert_eq!(dl.current_clip(), dl.viewport);
            assert!(!dl.base.quads.is_empty());
            assert!(!dl.base.curve_vertices.is_empty());
            assert!(dl.base.emissive_count > 0);
        }
    }
}
