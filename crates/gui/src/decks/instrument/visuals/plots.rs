//! Pure GPU curve, envelope, sampler peak, modal resonator, and stereo soundstage plot painters
//! composed by `decks::instrument::visuals`.
use crate::decks::vis::{
    draw_control_handle, draw_curve_corridor, draw_freq_ticks_and_grid, draw_handle_callout_pill,
    draw_handle_callout_pill_avoiding, draw_log_freq_grid, draw_zero_db_line,
};
use crate::display::{build_curve_pts, sample_curve_y, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, RackHit, SampleHit};
use crate::theme::{Color, Theme};
use crate::widgets::Oscilloscope;
use cadence_app::view::{FreqAxisView, SampleLoopMode};

/// Extract visual stage corner coordinates from envelope screen points so both sparse
/// piecewise fixtures and dense `eval_modular_env_curve` curves render crisp glowing
/// ADSR / HoldDecay / burst breakpoint nodes without crowding.
fn extract_env_breakpoints(pts: &[(f32, f32)], min_dx_px: f32) -> Vec<(f32, f32)> {
    if pts.len() <= 8 {
        return pts.to_vec();
    }
    let n = pts.len();
    let mut out = Vec::with_capacity(8);
    out.push(pts[0]);
    for i in 1..(n - 1) {
        let (x0, y0) = pts[i - 1];
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[i + 1];
        let dx0 = x1 - x0;
        let dy0 = y1 - y0;
        let dx1 = x2 - x1;
        let dy1 = y2 - y1;
        let l0 = dx0.hypot(dy0);
        let l1 = dx1.hypot(dy1);
        if l0 < 1e-4 || l1 < 1e-4 {
            continue;
        }
        let is_peak = (y1 <= y0 && y1 < y2) || (y1 < y0 && y1 <= y2);
        let is_valley = (y1 >= y0 && y1 > y2) || (y1 > y0 && y1 >= y2);
        let cos_ang = (dx0 * dx1 + dy0 * dy1) / (l0 * l1);
        if is_peak || is_valley || cos_ang < 0.88 {
            if let Some(&(lx, ly)) = out.last() {
                if (x1 - lx).abs() < min_dx_px && (y1 - ly).abs() < 4.0 {
                    continue;
                }
            }
            out.push((x1, y1));
        }
    }
    let last = pts[n - 1];
    if out
        .last()
        .is_none_or(|&(lx, ly)| (last.0 - lx).abs() >= min_dx_px || (last.1 - ly).abs() >= 4.0)
    {
        out.push(last);
    }
    out
}

pub(super) fn draw_wave_plot(
    dl: &mut DisplayList,
    plot: Rect,
    values: &[f32],
    bounds: [f32; 2],
    color: Color,
    active: bool,
    theme: &Theme,
) {
    if values.len() < 2 || plot.is_empty() {
        return;
    }
    dl.with_clip(plot, |dl| {
        let span = (bounds[1] - bounds[0]).max(1e-4);
        let map_y = |v: f32| {
            let yn = ((v - bounds[0]) / span).clamp(0.0, 1.0);
            plot.bottom() - 3.0 - yn * (plot.h - 6.0).max(1.0)
        };
        let zero_y = map_y(0.0);
        if bounds[0] < -0.5 {
            dl.fill(
                Rect::new(plot.x, map_y(1.0), plot.w, 1.0),
                theme.grid_line(false),
            );
            dl.fill(
                Rect::new(plot.x, map_y(-1.0), plot.w, 1.0),
                theme.grid_line(false),
            );
        } else {
            dl.fill(
                Rect::new(plot.x, map_y(0.5), plot.w, 1.0),
                theme.grid_line(false),
            );
            dl.fill(
                Rect::new(plot.x, map_y(1.0), plot.w, 1.0),
                theme.grid_line(false),
            );
        }
        dl.fill(
            Rect::new(plot.x, zero_y, plot.w, 1.0),
            theme.dimmed(theme.grid_line(true), theme.opacity.prominent),
        );

        let pts = build_curve_pts(values, bounds, plot);
        dl.polyline(
            &pts,
            1.85,
            color,
            if active { theme.glow.scope * 0.78 } else { 0.0 },
            Some((zero_y, if active { 0.16 } else { 0.04 })),
        );
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_filter_plot(
    dl: &mut DisplayList,
    area: Rect,
    module_id: Option<u16>,
    values: &[f32],
    base_curve: Option<&[f32]>,
    freq_axis: &FreqAxisView,
    cutoff_norm: f32,
    mod_cutoff_norm: Option<f32>,
    callout: Option<&str>,
    show_grid: bool,
    theme: &Theme,
) {
    if values.len() < 2 || area.is_empty() {
        return;
    }
    let bounds = [-48.0_f32, 18.0_f32];
    let (plot, x_axis) = if show_grid && area.h >= 54.0 {
        let (p, x) = area.split_bottom(13.0);
        (p, Some(x))
    } else {
        (area, None)
    };
    if plot.is_empty() {
        return;
    }

    if let Some(xa) = x_axis {
        draw_freq_ticks_and_grid(dl, plot, xa, freq_axis, theme);
    } else if show_grid {
        draw_log_freq_grid(dl, plot, freq_axis, false, theme);
    }

    dl.with_clip(plot, |dl| {
        let _ = draw_zero_db_line(dl, plot, bounds, theme);

        let base_x = plot.x + plot.w * cutoff_norm.clamp(0.0, 1.0);
        let valid_base = base_curve.filter(|bc| bc.len() >= 2);
        let curve_differs = valid_base.is_some_and(|bc| {
            bc.len() != values.len()
                || bc
                    .iter()
                    .zip(values.iter())
                    .any(|(a, b)| (a - b).abs() > 0.15)
        });
        let show_dual = valid_base.is_some() && (mod_cutoff_norm.is_some() || curve_differs);

        if let Some(mod_norm) = mod_cutoff_norm {
            let mod_x = plot.x + plot.w * mod_norm.clamp(0.0, 1.0);
            let x0 = base_x.min(mod_x);
            let x1 = base_x.max(mod_x);
            if x1 - x0 >= 1.5 {
                dl.fill(
                    Rect::new(x0, plot.y, x1 - x0, plot.h),
                    theme.translucent_tint(theme.accent.modulation, 0.50),
                );
            }
        }

        let base_y = if let Some(base) = valid_base.filter(|_| show_dual) {
            draw_curve_corridor(
                dl,
                plot,
                base,
                values,
                bounds,
                theme.accent.modulation,
                theme,
            );
            let base_pts = build_curve_pts(base, bounds, plot);
            dl.polyline(
                &base_pts,
                1.85,
                theme.accent.warning_key,
                theme.glow.scope * 0.65,
                Some((plot.bottom() - 2.0, 0.12)),
            );
            let mod_pts = build_curve_pts(values, bounds, plot);
            dl.polyline(
                &mod_pts,
                1.95,
                theme.accent.modulation,
                theme.glow.scope * 0.85,
                Some((plot.bottom() - 2.0, 0.10)),
            );

            let base_y = sample_curve_y(base, cutoff_norm, bounds, plot);
            let eff_norm = mod_cutoff_norm.unwrap_or(cutoff_norm).clamp(0.0, 1.0);
            let mod_x = plot.x + plot.w * eff_norm;
            let mod_y = sample_curve_y(values, eff_norm, bounds, plot);

            dl.fill(
                Rect::new(base_x - 0.5, plot.y, 1.0, plot.h),
                theme.dimmed(theme.accent.warning_key, theme.opacity.muted),
            );
            if mod_cutoff_norm.is_some() {
                dl.fill(
                    Rect::new(mod_x - 0.5, plot.y, 1.2, plot.h),
                    theme.dimmed(theme.accent.modulation, theme.opacity.prominent),
                );
            }
            draw_control_handle(
                dl,
                base_x,
                base_y,
                theme.accent.warning_key,
                false,
                false,
                0.35,
                theme,
            );
            draw_control_handle(
                dl,
                mod_x,
                mod_y,
                theme.accent.modulation,
                true,
                false,
                0.56,
                theme,
            );
            if let Some(tag) = callout {
                draw_handle_callout_pill(
                    dl,
                    plot,
                    [mod_x, mod_y],
                    tag,
                    theme.accent.modulation,
                    false,
                    theme,
                );
            }
            base_y
        } else {
            let pts = build_curve_pts(values, bounds, plot);
            dl.polyline(
                &pts,
                1.9,
                theme.accent.warning_key,
                theme.glow.scope * 0.75,
                Some((plot.bottom() - 2.0, 0.14)),
            );
            let base_y = sample_curve_y(values, cutoff_norm, bounds, plot);
            dl.fill(
                Rect::new(base_x - 0.5, plot.y, 1.0, plot.h),
                theme.dimmed(theme.accent.warning_key, theme.opacity.muted),
            );
            if let Some(mod_norm) = mod_cutoff_norm {
                let mn = mod_norm.clamp(0.0, 1.0);
                let mod_x = plot.x + plot.w * mn;
                let mod_y = sample_curve_y(values, mn, bounds, plot);
                dl.fill(
                    Rect::new(mod_x - 0.5, plot.y, 1.2, plot.h),
                    theme.dimmed(theme.accent.modulation, theme.opacity.prominent),
                );
                draw_control_handle(
                    dl,
                    base_x,
                    base_y,
                    theme.accent.warning_key,
                    false,
                    false,
                    0.35,
                    theme,
                );
                draw_control_handle(
                    dl,
                    mod_x,
                    mod_y,
                    theme.accent.modulation,
                    true,
                    false,
                    0.56,
                    theme,
                );
                if let Some(tag) = callout {
                    draw_handle_callout_pill(
                        dl,
                        plot,
                        [mod_x, mod_y],
                        tag,
                        theme.accent.modulation,
                        false,
                        theme,
                    );
                }
            } else {
                draw_control_handle(
                    dl,
                    base_x,
                    base_y,
                    theme.accent.warning_key,
                    true,
                    false,
                    0.45,
                    theme,
                );
                if let Some(tag) = callout {
                    draw_handle_callout_pill(
                        dl,
                        plot,
                        [base_x, base_y],
                        tag,
                        theme.accent.warning_key,
                        false,
                        theme,
                    );
                }
            }
            base_y
        };
        dl.push_hit_circle(
            [base_x, base_y],
            10.0,
            HitTarget::Rack(RackHit::FilterHandle { module_id }),
        );
    });
}

pub(super) fn draw_resonator_plot(
    dl: &mut DisplayList,
    plot: Rect,
    modes: &[(f32, f32, f32)],
    freq_axis: &FreqAxisView,
    accent: Color,
    theme: &Theme,
) {
    if plot.is_empty() {
        return;
    }
    dl.with_clip(plot, |dl| {
        draw_log_freq_grid(dl, plot, freq_axis, true, theme);
        let baseline = plot.bottom() - 4.0;
        let usable_h = (plot.h - 10.0).max(4.0);
        dl.fill(
            Rect::new(plot.x, baseline, plot.w, 1.0),
            theme.grid_line(true),
        );
        dl.fill(
            Rect::new(plot.x, baseline - usable_h * 0.5, plot.w, 1.0),
            theme.grid_line(false),
        );

        let dense = modes.len() >= 20;
        let stem_w = if dense { 1.6 } else { 2.0 };
        let node_r = if dense { 1.9 } else { 2.4 };
        let mut env_pts: Vec<(f32, f32)> = Vec::with_capacity(modes.len());
        for &(freq_norm, amp_norm, decay_norm) in modes {
            let x = plot.x + plot.w * freq_norm.clamp(0.0, 1.0);
            let h = (amp_norm.clamp(0.0, 1.0) * usable_h).max(2.0);
            let top_y = baseline - h;
            let stem_color = theme.blend(
                accent,
                theme.accent.warning_key,
                (1.0 - decay_norm).clamp(0.0, 1.0) * 0.45,
            );
            dl.gradient_v(
                Rect::new(x - stem_w * 0.5, top_y, stem_w, h),
                theme.dimmed(stem_color, theme.opacity.strong),
                theme.dimmed(stem_color, theme.opacity.faint),
                0.75,
                0.0,
            );
            dl.rounded_glow(
                Rect::new(x - node_r, top_y - node_r, node_r * 2.0, node_r * 2.0),
                stem_color,
                node_r,
                0.38,
            );
            env_pts.push((x, top_y));
        }
        if env_pts.len() >= 2 {
            dl.polyline(
                &env_pts,
                1.15,
                theme.dimmed(accent, theme.opacity.secondary),
                theme.glow.scope * 0.35,
                Some((baseline, 0.09)),
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_noise_band_plot(
    dl: &mut DisplayList,
    area: Rect,
    band_curve: &[f32],
    freq_axis: &FreqAxisView,
    highpass_norm: f32,
    lowpass_norm: f32,
    color: Color,
    theme: &Theme,
) {
    if band_curve.len() < 2 || area.is_empty() {
        return;
    }
    let bounds = [-48.0_f32, 12.0_f32];
    let (plot, x_axis) = if area.h >= 54.0 {
        let (p, x) = area.split_bottom(13.0);
        (p, Some(x))
    } else {
        (area, None)
    };
    if plot.is_empty() {
        return;
    }

    if let Some(xa) = x_axis {
        draw_freq_ticks_and_grid(dl, plot, xa, freq_axis, theme);
    } else {
        draw_log_freq_grid(dl, plot, freq_axis, true, theme);
    }

    dl.with_clip(plot, |dl| {
        let hp_x = plot.x + plot.w * highpass_norm.clamp(0.0, 1.0);
        let lp_x = plot.x + plot.w * lowpass_norm.clamp(0.0, 1.0);
        if lp_x > hp_x + 1.0 {
            dl.fill(
                Rect::new(hp_x, plot.y, lp_x - hp_x, plot.h),
                theme.translucent_tint(color, 0.34),
            );
        }

        let _ = draw_zero_db_line(dl, plot, bounds, theme);

        let pts = build_curve_pts(band_curve, bounds, plot);
        dl.polyline(
            &pts,
            1.85,
            color,
            theme.glow.scope * 0.65,
            Some((plot.bottom() - 2.0, 0.14)),
        );

        let hp_y = sample_curve_y(band_curve, highpass_norm, bounds, plot);
        let lp_y = sample_curve_y(band_curve, lowpass_norm, bounds, plot);
        dl.fill(
            Rect::new(hp_x - 0.5, plot.y, 1.0, plot.h),
            theme.dimmed(theme.accent.focus, theme.opacity.subdued),
        );
        draw_control_handle(
            dl,
            hp_x,
            hp_y,
            theme.accent.focus,
            false,
            false,
            0.42,
            theme,
        );
        dl.fill(
            Rect::new(lp_x - 0.5, plot.y, 1.0, plot.h),
            theme.dimmed(theme.accent.warning_key, theme.opacity.subdued),
        );
        draw_control_handle(
            dl,
            lp_x,
            lp_y,
            theme.accent.warning_key,
            false,
            false,
            0.42,
            theme,
        );
    });
}

pub(super) fn draw_env_plot(
    dl: &mut DisplayList,
    plot: Rect,
    module_id: Option<u16>,
    curve: &[(f32, f32)],
    stage_callouts: &[String],
    theme: &Theme,
) {
    if curve.len() < 2 || plot.is_empty() {
        return;
    }
    dl.with_clip(plot, |dl| {
        let base_y = plot.bottom() - 4.0;
        let mid_y = plot.y + plot.h * 0.5;
        dl.fill(
            Rect::new(plot.x, mid_y, plot.w, 1.0),
            theme.grid_line(false),
        );
        dl.fill(
            Rect::new(plot.x, base_y, plot.w, 1.0),
            theme.grid_line(true),
        );

        let pts: Vec<(f32, f32)> = curve
            .iter()
            .map(|&(nx, ny)| {
                let x = plot.x + 4.0 + nx.clamp(0.0, 1.0) * (plot.w - 8.0).max(1.0);
                let y = base_y - ny.clamp(0.0, 1.0) * (plot.h - 8.0).max(1.0);
                (x, y)
            })
            .collect();
        dl.polyline(
            &pts,
            1.95,
            theme.accent.playhead,
            theme.glow.scope * 0.75,
            Some((base_y, 0.18)),
        );

        let min_dx = (plot.w * 0.035).clamp(6.0, 14.0);
        let nodes = extract_env_breakpoints(&pts, min_dx);
        let mut placed_callouts = Vec::with_capacity(nodes.len());
        for (idx, &(px, py)) in nodes.iter().enumerate() {
            if base_y - py > 3.0 {
                dl.fill(
                    Rect::new(px - 0.5, py, 1.0, (base_y - py).max(0.0)),
                    theme.dimmed(theme.accent.playhead, theme.opacity.faint),
                );
            }
            draw_control_handle(
                dl,
                px,
                py,
                theme.accent.playhead,
                idx == 1,
                false,
                0.42,
                theme,
            );
            dl.push_hit_circle(
                [px, py],
                9.0,
                HitTarget::Rack(RackHit::EnvPoint {
                    module_id,
                    stage: idx,
                }),
            );
            if plot.w >= 210.0 {
                if let Some(tag) = stage_callouts.get(idx).filter(|s| !s.is_empty()) {
                    draw_handle_callout_pill_avoiding(
                        dl,
                        plot,
                        [px, py],
                        tag,
                        theme.accent.playhead,
                        false,
                        &mut placed_callouts,
                        theme,
                    );
                }
            }
        }
    });
}

pub(super) struct SamplerPlotSpec<'a> {
    pub peaks: &'a [(f32, f32)],
    pub sample_start: f32,
    pub sample_end: f32,
    pub loop_mode: SampleLoopMode,
    pub loop_start: f32,
    pub loop_end: f32,
    pub quick_slot: Option<usize>,
}

pub(super) fn draw_sampler_plot(
    dl: &mut DisplayList,
    plot: Rect,
    spec: &SamplerPlotSpec<'_>,
    theme: &Theme,
) {
    if plot.is_empty() {
        return;
    }
    let SamplerPlotSpec {
        peaks,
        sample_start,
        sample_end,
        loop_mode,
        loop_start,
        loop_end,
        quick_slot,
    } = *spec;

    dl.with_clip(plot, |dl| {
        dl.fill(
            Rect::new(plot.x, plot.y + plot.h * 0.5, plot.w, 1.0),
            theme.grid_line(false),
        );
        if peaks.is_empty() {
            let font = theme.font.caption;
            let label = if theme.fit_chars(plot.w - theme.space.sm, font) >= 14 {
                "Browse samples"
            } else {
                "Browse"
            };
            let width = (theme.char_width(font) * label.chars().count() as f32 + theme.space.lg)
                .min(plot.w);
            let height = theme.space.pill_h.min(plot.h);
            let button = Rect::new(
                plot.x + (plot.w - width) * 0.5,
                plot.y + (plot.h - height) * 0.5,
                width,
                height,
            );
            let (bg, border, fg) = theme.pill_colors(theme.accent.focus, false);
            dl.panel(
                button,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(button, label, font, true, fg, TextAlign::Center);
            let target = match quick_slot {
                Some(slot) => HitTarget::Rack(RackHit::BrowseModule(slot)),
                None => HitTarget::Sample(SampleHit::Browse),
            };
            dl.push_hit_rect(button, target);
            return;
        }

        dl.peak_envelope(plot, peaks, theme.accent.focus, theme.glow.scope * 0.55);

        let sx = plot.x + plot.w * sample_start.clamp(0.0, 1.0);
        let ex = plot.x + plot.w * sample_end.clamp(0.0, 1.0);
        if sx > plot.x {
            dl.fill(
                Rect::new(plot.x, plot.y, sx - plot.x, plot.h),
                theme.dimmed(theme.surface.canvas, theme.opacity.subdued),
            );
            dl.fill(
                Rect::new(sx, plot.y, 1.2, plot.h),
                theme.dimmed(theme.accent.warning_key, theme.opacity.strong),
            );
        }
        if ex < plot.right() {
            dl.fill(
                Rect::new(ex, plot.y, plot.right() - ex, plot.h),
                theme.dimmed(theme.surface.canvas, theme.opacity.subdued),
            );
            dl.fill(
                Rect::new(ex - 1.2, plot.y, 1.2, plot.h),
                theme.dimmed(theme.accent.warning_key, theme.opacity.strong),
            );
        }
        if loop_mode != SampleLoopMode::Off {
            let lx0 = plot.x + plot.w * loop_start.clamp(0.0, 1.0);
            let lx1 = plot.x + plot.w * loop_end.clamp(0.0, 1.0);
            if lx1 > lx0 {
                dl.panel(
                    Rect::new(lx0, plot.y, lx1 - lx0, plot.h),
                    theme.translucent_tint(theme.accent.playhead, 0.48),
                    theme.subtle_border(theme.accent.playhead),
                    0.0,
                    theme.stroke.hairline,
                    theme.glow.active,
                );
            }
        }
    });
}

pub(super) fn draw_bipolar_transfer_plot(
    dl: &mut DisplayList,
    plot: Rect,
    transfer_curve: &[f32],
    y_bounds: [f32; 2],
    color: Color,
    theme: &Theme,
) {
    if transfer_curve.len() < 2 || plot.is_empty() {
        return;
    }
    dl.with_clip(plot, |dl| {
        let span = (y_bounds[1] - y_bounds[0]).max(1e-4);
        let px_of = |x: f32| {
            let nx = ((x + 1.0) * 0.5).clamp(0.0, 1.0);
            plot.x + 4.0 + nx * (plot.w - 8.0).max(1.0)
        };
        let py_of = |y: f32| {
            let ny = ((y - y_bounds[0]) / span).clamp(0.0, 1.0);
            plot.bottom() - 4.0 - ny * (plot.h - 8.0).max(1.0)
        };

        // Grid axes at x=0, y=0, y=±1 and unity diagonal y = x.
        dl.fill(
            Rect::new(plot.x, py_of(1.0), plot.w, 1.0),
            theme.grid_line(false),
        );
        dl.fill(
            Rect::new(plot.x, py_of(-1.0), plot.w, 1.0),
            theme.grid_line(false),
        );
        dl.fill(
            Rect::new(plot.x, py_of(0.0), plot.w, 1.0),
            theme.dimmed(theme.grid_line(true), theme.opacity.prominent),
        );
        dl.fill(
            Rect::new(px_of(0.0), plot.y, 1.0, plot.h),
            theme.dimmed(theme.grid_line(true), theme.opacity.prominent),
        );
        dl.polyline(
            &[(px_of(-1.0), py_of(-1.0)), (px_of(1.0), py_of(1.0))],
            1.1,
            theme.grid_line(true),
            theme.glow.none,
            None,
        );

        let n = transfer_curve.len();
        let pts: Vec<(f32, f32)> = transfer_curve
            .iter()
            .enumerate()
            .map(|(i, &y)| {
                let x = (i as f32 / (n - 1) as f32) * 2.0 - 1.0;
                (px_of(x), py_of(y))
            })
            .collect();
        dl.polyline(
            &pts,
            2.0,
            color,
            theme.glow.scope * 0.80,
            Some((py_of(0.0), 0.15)),
        );
    });
}

pub(super) fn draw_vca_transfer_plot(
    dl: &mut DisplayList,
    plot: Rect,
    transfer_curve: &[f32],
    ring_mod: bool,
    color: Color,
    theme: &Theme,
) {
    if transfer_curve.len() < 2 || plot.is_empty() {
        return;
    }
    let bounds: [f32; 2] = if ring_mod { [-2.1, 2.1] } else { [-0.1, 2.1] };
    let span = (bounds[1] - bounds[0]).max(1e-4);
    let py_of = |y: f32| {
        let ny = ((y - bounds[0]) / span).clamp(0.0, 1.0);
        plot.bottom() - 4.0 - ny * (plot.h - 8.0).max(1.0)
    };
    dl.with_clip(plot, |dl| {
        // Unity gain + zero reference lines.
        dl.fill(
            Rect::new(plot.x, py_of(1.0), plot.w, 1.0),
            theme.grid_line(false),
        );
        if ring_mod {
            dl.fill(
                Rect::new(plot.x, py_of(-1.0), plot.w, 1.0),
                theme.grid_line(false),
            );
            dl.fill(
                Rect::new(plot.x + plot.w * 0.5, plot.y, 1.0, plot.h),
                theme.dimmed(theme.grid_line(true), theme.opacity.prominent),
            );
        }
        let zero_y = py_of(0.0);
        dl.fill(
            Rect::new(plot.x, zero_y, plot.w, 1.0),
            theme.grid_line(true),
        );

        let n = transfer_curve.len();
        let pts: Vec<(f32, f32)> = transfer_curve
            .iter()
            .enumerate()
            .map(|(i, &y)| {
                let x = plot.x + 4.0 + (i as f32 / (n - 1) as f32) * (plot.w - 8.0).max(1.0);
                (x, py_of(y))
            })
            .collect();
        dl.polyline(
            &pts,
            2.0,
            color,
            theme.glow.scope * 0.75,
            Some((zero_y, 0.16)),
        );
    });
}

pub(super) struct OutSoundstageSpec<'a> {
    pub gain_db: f32,
    pub pan: f32,
    pub pan_label: &'a str,
    pub spread: f32,
    pub live_waveform: &'a [f32],
}

/// Render a 2D Stereo Soundstage Field (L–C–R polar hemisphere, concentric dB gain rings,
/// shaded stereo spread cone, pan vector ray + handle callout, and subtle stage-floor live
/// output waveform trace) — zero horizontal parameter bars.
pub(super) fn draw_out_soundstage_plot(
    dl: &mut DisplayList,
    plot: Rect,
    spec: &OutSoundstageSpec<'_>,
    theme: &Theme,
) {
    if plot.w < 48.0 || plot.h < 28.0 {
        return;
    }
    dl.panel(
        plot,
        theme.surface.recessed,
        theme.border.hairline,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.none,
    );
    dl.with_clip(plot, |dl| {
        const MAX_STAGE_DEG: f32 = 74.0;
        let max_stage_rad = MAX_STAGE_DEG.to_radians();
        let compact = plot.h < 96.0 || plot.w < 180.0;

        let wave_h = if compact {
            (plot.h * 0.24).clamp(12.0, 22.0)
        } else {
            (plot.h * 0.22).clamp(22.0, 44.0)
        };
        let (field_rect, floor_rect) = plot.split_bottom(wave_h);
        if !floor_rect.is_empty() {
            dl.fill(
                Rect::new(
                    floor_rect.x + 6.0,
                    floor_rect.y,
                    (floor_rect.w - 12.0).max(0.0),
                    1.0,
                ),
                theme.grid_line(false),
            );
            let wave_plot = floor_rect.inset(4.0, 2.0);
            if !wave_plot.is_empty() {
                Oscilloscope::new(
                    spec.live_waveform,
                    theme.dimmed(theme.accent.focus, theme.opacity.strong),
                )
                .stroke_width(1.25)
                .fill_alpha(Some(0.08))
                .framed(false)
                .show_graticules(false)
                .trigger_lock(true)
                .draw(dl, wave_plot, theme);
            }
        }

        let ox = field_rect.x + field_rect.w * 0.5;
        let oy = field_rect.bottom() - if compact { 6.0 } else { 10.0 };
        let top_pad = if compact { 8.0 } else { 18.0 };
        let max_r = (oy - (field_rect.y + top_pad))
            .min(field_rect.w * 0.44)
            .max(16.0);
        let polar_pt = |ang_from_center: f32, r: f32| -> (f32, f32) {
            let screen_ang = -std::f32::consts::FRAC_PI_2 + ang_from_center;
            (ox + r * screen_ang.cos(), oy + r * screen_ang.sin())
        };

        // Concentric dB gain arcs (-24 dB, -12 dB, 0 dB unity ring, +12 dB stage rim).
        let arc_steps = 36usize;
        for (frac, is_unity) in [
            (0.34_f32, false),
            (0.56, false),
            (0.78, true),
            (1.00, false),
        ] {
            let r = max_r * frac;
            let pts: Vec<(f32, f32)> = (0..=arc_steps)
                .map(|i| {
                    let t = i as f32 / arc_steps as f32;
                    let ang = -max_stage_rad + t * (2.0 * max_stage_rad);
                    polar_pt(ang, r)
                })
                .collect();
            dl.polyline(
                &pts,
                if is_unity { 1.3 } else { 1.0 },
                theme.grid_line(is_unity),
                theme.glow.none,
                None,
            );
        }

        // Radial azimuth spokes (-74° L, -37° L50, 0° C, +37° R50, +74° R).
        for (spoke_frac, major) in [
            (-1.0_f32, true),
            (-0.5, false),
            (0.0, true),
            (0.5, false),
            (1.0, true),
        ] {
            let tip = polar_pt(spoke_frac * max_stage_rad, max_r);
            dl.polyline(
                &[(ox, oy), tip],
                1.0,
                theme.grid_line(major),
                theme.glow.none,
                None,
            );
        }

        if !compact {
            let lbl_font = theme.font.micro;
            let (lx, ly) = polar_pt(-max_stage_rad, max_r + 10.0);
            let (cx, cy) = polar_pt(0.0, max_r + 9.0);
            let (rx, ry) = polar_pt(max_stage_rad, max_r + 10.0);
            dl.text(
                Rect::new(lx - 10.0, ly - 7.0, 20.0, 14.0),
                "L",
                lbl_font,
                true,
                theme.text.muted,
                TextAlign::Center,
            );
            dl.text(
                Rect::new(cx - 12.0, (cy - 8.0).max(field_rect.y + 1.0), 24.0, 14.0),
                "C",
                lbl_font,
                true,
                theme.text.secondary,
                TextAlign::Center,
            );
            dl.text(
                Rect::new(rx - 10.0, ry - 7.0, 20.0, 14.0),
                "R",
                lbl_font,
                true,
                theme.text.muted,
                TextAlign::Center,
            );
            let (ux, uy) = polar_pt(-max_stage_rad, max_r * 0.78);
            dl.text(
                Rect::new((ux - 34.0).max(field_rect.x + 4.0), uy - 7.0, 30.0, 13.0),
                "0 dB",
                lbl_font,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
        }

        // Map gain_db (-36..+12 dB) onto the concentric dB radius scale (0 dB == 0.78 * max_r).
        let gain_frac = if spec.gain_db <= 0.0 {
            ((spec.gain_db + 36.0) / 36.0).clamp(0.12, 1.0) * 0.78
        } else {
            0.78 + (spec.gain_db / 12.0).clamp(0.0, 1.0) * 0.22
        };
        let r_gain = max_r * gain_frac;
        let pan_ang = spec.pan.clamp(-1.0, 1.0) * max_stage_rad;
        let half_spread = spec.spread.clamp(0.0, 1.0) * (56.0_f32.to_radians());
        let ang_lo = (pan_ang - half_spread).clamp(-max_stage_rad, max_stage_rad);
        let ang_hi = (pan_ang + half_spread).clamp(-max_stage_rad, max_stage_rad);

        // Stereo width polar cone when spread > 0.
        if ang_hi - ang_lo > 0.02 {
            let spread_col = theme.accent.routing;
            for ring_i in 1..=5 {
                let rf = r_gain * (ring_i as f32 / 5.0);
                let shimmer: Vec<(f32, f32)> = (0..=20)
                    .map(|k| {
                        let a = ang_lo + (ang_hi - ang_lo) * (k as f32 / 20.0);
                        polar_pt(a, rf)
                    })
                    .collect();
                dl.polyline(
                    &shimmer,
                    if ring_i == 5 { 2.0 } else { 1.2 },
                    if ring_i == 5 {
                        spread_col
                    } else {
                        theme.translucent_tint(spread_col, 0.26 + 0.08 * ring_i as f32)
                    },
                    if ring_i == 5 {
                        theme.glow.focus_border
                    } else {
                        theme.glow.none
                    },
                    None,
                );
            }
            let edge_l = polar_pt(ang_lo, r_gain);
            let edge_r = polar_pt(ang_hi, r_gain);
            let edge_col = theme.dimmed(spread_col, theme.opacity.strong);
            dl.polyline(&[(ox, oy), edge_l], 1.35, edge_col, theme.glow.subtle, None);
            dl.polyline(&[(ox, oy), edge_r], 1.35, edge_col, theme.glow.subtle, None);
            dl.rounded_glow(
                Rect::new(edge_l.0 - 2.5, edge_l.1 - 2.5, 5.0, 5.0),
                spread_col,
                2.5,
                theme.glow.active,
            );
            dl.rounded_glow(
                Rect::new(edge_r.0 - 2.5, edge_r.1 - 2.5, 5.0, 5.0),
                spread_col,
                2.5,
                theme.glow.active,
            );
        }

        // Primary pan + gain vector ray & focal sound-source node.
        let (px, py) = polar_pt(pan_ang, r_gain);
        dl.polyline(
            &[(ox, oy), (px, py)],
            2.2,
            theme.accent.focus,
            theme.glow.scope * 0.80,
            None,
        );
        dl.rounded(
            Rect::new(ox - 3.0, oy - 3.0, 6.0, 6.0),
            theme.text.secondary,
            3.0,
        );
        draw_control_handle(dl, px, py, theme.accent.focus, true, false, 0.45, theme);

        if !compact {
            let callout = format!(
                "{:+.1} dB · {} · {:.0}%W",
                spec.gain_db,
                spec.pan_label,
                spec.spread * 100.0
            );
            draw_handle_callout_pill(
                dl,
                field_rect.inset(4.0, 4.0),
                [px, py],
                &callout,
                theme.accent.focus,
                false,
                theme,
            );
        }
    });
}
