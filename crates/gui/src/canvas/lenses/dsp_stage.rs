//! Analytical Full-Stage DSP & Modulation Lenses:
//! `BodeEq` (`Filter`, `Eq`), `Oscilloscope` (`Vco`, `Noise`), `TransferGr` (`Drive`, `Compressor`,
//! `Limiter`, `LoFi`, `Vca`), `SpaceTapModal` (`Delay`, `Reverb`, `Chorus`, `Resonator`), and
//! `AdsrCurve` (`Env`, `Lfo`, `Curve`).

use super::chrome::{
    draw_2d_plot_handles, draw_dashed_line, draw_dsp_inline_level_strip, draw_dsp_top_param_bar,
    draw_lens_stage_frame, draw_linear_x_axis_ticks, draw_log_hz_x_axis,
    draw_mini_scope_inset_pill, draw_phase_deg_x_axis, draw_plot_curves, draw_stage_footer_hint,
    draw_y_axis_ticks, dsp_y_gutter_x_and_w, PlotHandleSpec,
};
use super::geometry::{
    curve_value_to_norm, resolve_curve_max_steps, DspStageLayout, LENS_HANDLE_CURVE_POINT_PILL,
};
use super::LensAnchorRegistry;
use crate::display::{
    build_curve_pts, centered_window_start, DisplayList, QuadStyle, Rect, TextAlign,
};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_mono_text_ui, draw_pill_ui, measure_pill_width_ui, PillStyle,
};
use crate::widgets::studio::{GrMeter, MeterOrientation, Oscilloscope};
use cadence_app::sheet::pluralize;
use cadence_app::view::prelude::SegmentShape;
use cadence_app::view::{AdsrCurveLensView, DspLensView, DspPlotKind, DspPlotView};

fn dsp_handle_specs(dsp: &DspPlotView, always_label_cap: usize) -> Vec<PlotHandleSpec<'_>> {
    let show_all = dsp.handles.len() <= always_label_cap;
    dsp.handles
        .iter()
        .enumerate()
        .map(|(idx, h)| PlotHandleSpec {
            index: idx as u32,
            x_norm: h.x_norm,
            y_norm: h.y_norm,
            label: h.label.as_str(),
            selected: h.selected,
            show_label: h.selected || show_all,
        })
        .collect()
}

// =============================================================================
// 1. BodeEq Lens (`Filter`, `Eq`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_bode_eq_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let is_filter = dsp.kind == DspPlotKind::Filter;
    let layout = DspStageLayout::compute(body, false, dsp.show_level_meter);
    let stage_rect = layout.stage_rect;
    let plot = layout.plot;

    draw_dsp_top_param_bar(
        dl,
        layout.top_bar,
        dsp,
        v.audition_active,
        accent,
        anchors,
        ui,
        theme,
    );
    draw_lens_stage_frame(dl, stage_rect, theme);
    draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);

    let db_ticks: &[(&str, f32)] = if is_filter {
        &[
            ("+18dB", 1.0),
            ("+12dB", 48.0 / 54.0),
            ("0dB", 36.0 / 54.0),
            ("-12dB", 24.0 / 54.0),
            ("-24dB", 12.0 / 54.0),
            ("-36dB", 0.0),
        ]
    } else {
        &[
            ("+18dB", 1.0),
            ("+9dB", 0.75),
            ("0dB", 0.50),
            ("-9dB", 0.25),
            ("-18dB", 0.0),
        ]
    };
    let (gx, gw) = dsp_y_gutter_x_and_w(stage_rect);
    draw_y_axis_ticks(dl, plot, gx, gw, db_ticks, ui, theme);
    draw_log_hz_x_axis(dl, plot, ui, theme);

    let mut focal = plot.center();
    dl.with_clip(plot, |dl| {
        if let Some(h0) = dsp.handles.first() {
            let hx = plot.x + plot.w * h0.x_norm.clamp(0.0, 1.0);
            let band_w = (plot.w * 0.028).clamp(14.0, 30.0);
            let band_x = (hx - band_w * 0.35).clamp(plot.x, (plot.right() - band_w).max(plot.x));
            dl.quad(
                Rect::new(band_x, plot.y, band_w, plot.h),
                QuadStyle::solid(theme.starfield.lens_mod_band),
            );
        }

        draw_plot_curves(
            dl,
            plot,
            &dsp.reference_samples,
            &v.curve_samples,
            accent,
            if is_filter {
                plot.bottom()
            } else {
                plot.center()[1]
            },
            theme,
        );

        if dsp.show_scope && !v.live_waveform.is_empty() {
            let inset = Rect::new(
                (plot.right() - 178.0).max(plot.x + 8.0),
                plot.y + 8.0,
                170.0_f32.min(plot.w * 0.30),
                46.0,
            );
            draw_mini_scope_inset_pill(
                dl,
                inset,
                &dsp.scope_label,
                &v.live_waveform,
                if v.audition_active {
                    theme.accent.audition
                } else {
                    accent
                },
                ui,
                theme,
            );
        }
    });

    let specs = dsp_handle_specs(dsp, 1);
    dl.with_clip(stage_rect, |dl| {
        if let Some(sel_pt) = draw_2d_plot_handles(dl, plot, &specs, accent, anchors, ui, theme) {
            focal = sel_pt;
        }
    });

    draw_stage_footer_hint(
        dl,
        layout.footer_rect,
        if is_filter {
            "Drag 2D Handle (X = Cutoff 20Hz..20kHz log, Y = Resonance) · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        } else {
            "Drag EQ Band Handles (X = Freq 20Hz..20kHz log, Y = ±18 dB) · h/l Band · k/j Gain · f Flash · e Sculpt"
        },
        ui,
        theme,
    );

    focal
}

// =============================================================================
// 2. Oscilloscope Lens (`Vco`, `Noise`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_oscilloscope_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let layout = DspStageLayout::compute(body, false, dsp.show_level_meter);
    let stage_rect = layout.stage_rect;
    let full_plot = layout.plot;
    let (scope_plot, contour_plot) = layout.oscilloscope_split_rects(v.curve_samples.len() >= 2);

    draw_dsp_top_param_bar(
        dl,
        layout.top_bar,
        dsp,
        v.audition_active,
        accent,
        anchors,
        ui,
        theme,
    );
    draw_lens_stage_frame(dl, stage_rect, theme);
    draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);

    let (gx, gw) = dsp_y_gutter_x_and_w(stage_rect);
    draw_y_axis_ticks(
        dl,
        scope_plot,
        gx,
        gw,
        &[
            ("+1.0", 1.0),
            ("+0.5", 0.75),
            ("0.0", 0.50),
            ("-0.5", 0.25),
            ("-1.0", 0.0),
        ],
        ui,
        theme,
    );
    for col_idx in 0..=8 {
        let vx = scope_plot.x + scope_plot.w * (col_idx as f32 / 8.0);
        dl.fill(
            Rect::new(vx, scope_plot.y, 1.0, scope_plot.h),
            theme.border.grid_step.with_alpha(0.42),
        );
    }

    let scope_col = if v.audition_active {
        theme.accent.audition
    } else {
        accent
    };
    dl.with_clip(scope_plot, |dl| {
        Oscilloscope::new(&v.live_waveform, scope_col)
            .stroke_width(2.4)
            .fill_alpha(Some(0.18))
            .framed(false)
            .trigger_lock(true)
            .draw(dl, scope_plot, theme);
    });
    draw_mono_text_ui(
        dl,
        Rect::new(
            scope_plot.x + 8.0,
            scope_plot.y + 4.0,
            (scope_plot.w - 16.0).max(40.0),
            14.0,
        ),
        &format!("{} · TRIGGER-LOCKED ZERO-CROSSING", dsp.scope_label),
        ui.font.nano,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );

    let mut focal = scope_plot.center();
    if let Some(cp) = contour_plot {
        dl.fill(
            Rect::new(cp.x, cp.y - 4.0, cp.w, 1.0),
            theme.border.hairline.with_alpha(0.55),
        );
        for norm in [0.0_f32, 0.50, 1.0] {
            let gy = cp.bottom() - cp.h * norm;
            dl.fill(
                Rect::new(cp.x, gy, cp.w, 1.0),
                theme.border.grid_step.with_alpha(0.45),
            );
        }
        if dsp.kind == DspPlotKind::Noise {
            draw_log_hz_x_axis(dl, cp, ui, theme);
        } else {
            draw_phase_deg_x_axis(dl, cp, ui, theme);
        }

        draw_mono_text_ui(
            dl,
            Rect::new(gx, cp.center()[1] - 6.0, gw, 12.0),
            if dsp.kind == DspPlotKind::Noise {
                "dB"
            } else {
                "CYCLE"
            },
            ui.font.nano,
            true,
            theme.text.muted,
            TextAlign::Right,
            ui,
        );

        dl.with_clip(cp, |dl| {
            draw_plot_curves(
                dl,
                cp,
                &dsp.reference_samples,
                &v.curve_samples,
                accent,
                if dsp.kind == DspPlotKind::Noise {
                    cp.bottom()
                } else {
                    cp.center()[1]
                },
                theme,
            );
        });
        let specs = dsp_handle_specs(dsp, 5);
        dl.with_clip(stage_rect, |dl| {
            if let Some(sel_pt) = draw_2d_plot_handles(dl, cp, &specs, accent, anchors, ui, theme) {
                focal = sel_pt;
            }
        });
    } else {
        let specs = dsp_handle_specs(dsp, 5);
        dl.with_clip(stage_rect, |dl| {
            if let Some(sel_pt) =
                draw_2d_plot_handles(dl, full_plot, &specs, accent, anchors, ui, theme)
            {
                focal = sel_pt;
            }
        });
        draw_mono_text_ui(
            dl,
            Rect::new(full_plot.x, full_plot.bottom() + 4.0, full_plot.w, 14.0),
            &dsp.x_axis_label,
            ui.font.nano,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    draw_stage_footer_hint(
        dl,
        layout.footer_rect,
        if dsp.handles.is_empty() {
            "Click / Drag Top Parameter Pills · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
        } else {
            "Drag Spectral Handles · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
        },
        ui,
        theme,
    );

    focal
}

// =============================================================================
// 3. TransferGr Lens (`Drive`, `Compressor`, `Limiter`, `LoFi`, `Vca`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_transfer_gr_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let has_gr = dsp.show_gr_meter;
    let layout = DspStageLayout::compute(body, has_gr, !has_gr && dsp.show_level_meter);
    let stage_rect = layout.stage_rect;
    let plot = layout.plot;

    draw_dsp_top_param_bar(
        dl,
        layout.top_bar,
        dsp,
        v.audition_active,
        accent,
        anchors,
        ui,
        theme,
    );
    draw_lens_stage_frame(dl, stage_rect, theme);
    if !has_gr {
        draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);
    }

    type AxisTicks = &'static [(&'static str, f32)];
    let (y_ticks, x_ticks): (AxisTicks, AxisTicks) = match dsp.kind {
        DspPlotKind::Compressor => (
            &[
                ("0dB", 1.0),
                ("-12dB", 0.8),
                ("-24dB", 0.6),
                ("-36dB", 0.4),
                ("-48dB", 0.2),
                ("-60dB", 0.0),
            ],
            &[
                ("-60dB", 0.0),
                ("-48dB", 0.2),
                ("-36dB", 0.4),
                ("-24dB", 0.6),
                ("-12dB", 0.8),
                ("0dB", 1.0),
            ],
        ),
        DspPlotKind::Limiter => (
            &[
                ("+12dB", 1.0),
                ("0dB", 0.8),
                ("-12dB", 0.6),
                ("-24dB", 0.4),
                ("-36dB", 0.2),
                ("-48dB", 0.0),
            ],
            &[
                ("-48dB", 0.0),
                ("-36dB", 0.2),
                ("-24dB", 0.4),
                ("-12dB", 0.6),
                ("0dB", 0.8),
                ("+12dB", 1.0),
            ],
        ),
        DspPlotKind::Drive => (
            &[
                ("+1.5", 1.0),
                ("+0.75", 0.75),
                ("0.0", 0.50),
                ("-0.75", 0.25),
                ("-1.5", 0.0),
            ],
            &[
                ("-1.0", 0.0),
                ("-0.5", 0.25),
                ("0.0", 0.50),
                ("+0.5", 0.75),
                ("+1.0", 1.0),
            ],
        ),
        _ => (
            &[
                ("+1.0", 1.0),
                ("+0.5", 0.75),
                ("0.0", 0.50),
                ("-0.5", 0.25),
                ("-1.0", 0.0),
            ],
            &[
                ("-1.0", 0.0),
                ("-0.5", 0.25),
                ("0.0", 0.50),
                ("+0.5", 0.75),
                ("+1.0", 1.0),
            ],
        ),
    };

    let (gx, gw) = dsp_y_gutter_x_and_w(stage_rect);
    draw_y_axis_ticks(dl, plot, gx, gw, y_ticks, ui, theme);
    draw_linear_x_axis_ticks(dl, plot, x_ticks, ui, theme);

    let mut focal = plot.center();
    dl.with_clip(plot, |dl| {
        let unity_pts = if dsp.reference_samples.len() >= 2 {
            build_curve_pts(plot, &dsp.reference_samples)
        } else {
            vec![(plot.x, plot.bottom()), (plot.right(), plot.y)]
        };
        if unity_pts.len() >= 2 {
            draw_dashed_line(
                dl,
                [unity_pts[0].0, unity_pts[0].1],
                [
                    unity_pts[unity_pts.len() - 1].0,
                    unity_pts[unity_pts.len() - 1].1,
                ],
                1.25,
                theme.dimmed(theme.accent.modulation, 0.55),
                5.0,
                4.5,
            );
        }

        let fill_base = if matches!(dsp.kind, DspPlotKind::Drive | DspPlotKind::LoFi) {
            plot.center()[1]
        } else {
            plot.bottom()
        };
        draw_plot_curves(dl, plot, &[], &v.curve_samples, accent, fill_base, theme);

        if dsp.show_scope && !v.live_waveform.is_empty() {
            let inset = Rect::new(
                (plot.right() - 178.0).max(plot.x + 8.0),
                (plot.bottom() - 56.0).max(plot.y + 8.0),
                170.0_f32.min(plot.w * 0.32),
                48.0,
            );
            draw_mini_scope_inset_pill(
                dl,
                inset,
                &dsp.scope_label,
                &v.live_waveform,
                if v.audition_active {
                    theme.accent.audition
                } else {
                    accent
                },
                ui,
                theme,
            );
        }
    });

    let specs = dsp_handle_specs(dsp, 5);
    dl.with_clip(stage_rect, |dl| {
        if let Some(sel_pt) = draw_2d_plot_handles(dl, plot, &specs, accent, anchors, ui, theme) {
            focal = sel_pt;
        }
    });

    if let Some(gr_panel) = layout.gr_panel {
        draw_lens_stage_frame(dl, gr_panel, theme);
        let gi = gr_panel.inset(10.0, 10.0);
        draw_mono_text_ui(
            dl,
            Rect::new(gi.x, gi.y, gi.w, 14.0),
            "GAIN RED.",
            ui.font.nano,
            true,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
        let meter_top = gi.y + 20.0;
        let meter_h = (gi.h - 56.0).max(48.0);
        let scale_w = 30.0;
        let bar_rect = Rect::new(
            gi.x + scale_w + 4.0,
            meter_top,
            (gi.w - scale_w - 8.0).max(16.0),
            meter_h,
        );
        for (lbl, db_frac) in [
            ("0", 0.0_f32),
            ("-3", 3.0 / 24.0),
            ("-6", 6.0 / 24.0),
            ("-12", 12.0 / 24.0),
            ("-18", 18.0 / 24.0),
            ("-24", 1.0),
        ] {
            let ty = meter_top + meter_h * db_frac;
            draw_mono_text_ui(
                dl,
                Rect::new(gi.x, ty - 6.0, scale_w, 12.0),
                lbl,
                ui.font.nano,
                lbl == "0",
                if lbl == "0" {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
                ui,
            );
            dl.fill(
                Rect::new(bar_rect.x - 3.0, ty, 3.0, 1.0),
                theme.border.grid_step.with_alpha(0.65),
            );
        }
        GrMeter::new(dsp.gr_db, dsp.gr_hold_db)
            .orientation(MeterOrientation::Vertical)
            .draw(dl, bar_rect, theme);

        let rd_y = meter_top + meter_h + 6.0;
        draw_mono_text_ui(
            dl,
            Rect::new(gi.x - 2.0, rd_y, gi.w + 4.0, 14.0),
            &format!("-{:.1} dB", dsp.gr_db),
            ui.font.caption,
            true,
            if dsp.gr_db > 0.4 {
                theme.meter.gr
            } else {
                theme.text.primary
            },
            TextAlign::Center,
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(gi.x - 2.0, rd_y + 14.0, gi.w + 4.0, 13.0),
            &format!("pk -{:.1}", dsp.gr_hold_db),
            ui.font.nano,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    draw_stage_footer_hint(
        dl,
        layout.footer_rect,
        if dsp.handles.is_empty() {
            "1:1 Waveshaper Transfer · Click/Drag Top Pills · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        } else {
            "Drag Knee / Ceiling Handle · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        },
        ui,
        theme,
    );

    focal
}

// =============================================================================
// 4. SpaceTapModal Lens (`Delay`, `Reverb`, `Chorus`, `Resonator`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_space_tap_modal_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let layout = DspStageLayout::compute(body, false, dsp.show_level_meter);
    let stage_rect = layout.stage_rect;
    let plot = layout.plot;

    draw_dsp_top_param_bar(
        dl,
        layout.top_bar,
        dsp,
        v.audition_active,
        accent,
        anchors,
        ui,
        theme,
    );
    draw_lens_stage_frame(dl, stage_rect, theme);
    draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);

    let y_ticks: &[(&str, f32)] = match dsp.kind {
        DspPlotKind::Reverb => &[
            ("0dB", 1.0),
            ("-15dB", 0.75),
            ("-30dB", 0.50),
            ("-45dB", 0.25),
            ("-60dB", 0.0),
        ],
        DspPlotKind::Chorus => &[
            ("+100%", 1.0),
            ("+50%", 0.75),
            ("0%", 0.50),
            ("-50%", 0.25),
            ("-100%", 0.0),
        ],
        _ => &[
            ("100%", 1.0),
            ("75%", 0.75),
            ("50%", 0.50),
            ("25%", 0.25),
            ("0%", 0.0),
        ],
    };
    let (gx, gw) = dsp_y_gutter_x_and_w(stage_rect);
    draw_y_axis_ticks(dl, plot, gx, gw, y_ticks, ui, theme);

    if dsp.kind == DspPlotKind::Resonator {
        draw_log_hz_x_axis(dl, plot, ui, theme);
    } else {
        for i in 0..=8 {
            let vx = plot.x + plot.w * (i as f32 / 8.0);
            dl.fill(
                Rect::new(vx, plot.y, 1.0, plot.h),
                theme.border.grid_step.with_alpha(0.45),
            );
        }
        draw_mono_text_ui(
            dl,
            Rect::new(plot.x, plot.bottom() + 4.0, plot.w, 14.0),
            &dsp.x_axis_label,
            ui.font.nano,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    let mut focal = plot.center();
    dl.with_clip(plot, |dl| {
        match dsp.kind {
            DspPlotKind::Reverb => {
                if let Some(pre_h) = dsp.handles.first() {
                    let pre_w = (plot.w * pre_h.x_norm.clamp(0.0, 0.95)).max(0.0);
                    if pre_w > 2.0 {
                        dl.quad(
                            Rect::new(plot.x, plot.y, pre_w, plot.h),
                            QuadStyle::solid(theme.starfield.lens_mod_band),
                        );
                    }
                }
            }
            DspPlotKind::Delay | DspPlotKind::Resonator => {
                for (idx, h) in dsp.handles.iter().enumerate() {
                    let sx = plot.x + plot.w * h.x_norm.clamp(0.0, 1.0);
                    let sy = plot.bottom() - plot.h * h.y_norm.clamp(0.0, 1.0);
                    let stem_col = if dsp.kind == DspPlotKind::Delay && idx % 2 == 1 {
                        theme.accent.modulation
                    } else {
                        accent
                    };
                    dl.rounded(
                        Rect::new(sx - 1.5, sy, 3.0, (plot.bottom() - sy).max(2.0)),
                        stem_col.with_alpha(0.62),
                        1.5,
                    );
                }
            }
            _ => {}
        }

        let fill_base = if dsp.kind == DspPlotKind::Chorus {
            plot.center()[1]
        } else {
            plot.bottom()
        };
        draw_plot_curves(
            dl,
            plot,
            &dsp.reference_samples,
            &v.curve_samples,
            accent,
            fill_base,
            theme,
        );

        if dsp.show_scope && !v.live_waveform.is_empty() {
            let inset = Rect::new(
                (plot.right() - 178.0).max(plot.x + 8.0),
                plot.y + 8.0,
                170.0_f32.min(plot.w * 0.30),
                46.0,
            );
            draw_mini_scope_inset_pill(
                dl,
                inset,
                &dsp.scope_label,
                &v.live_waveform,
                if v.audition_active {
                    theme.accent.audition
                } else {
                    accent
                },
                ui,
                theme,
            );
        }
    });

    let specs = dsp_handle_specs(dsp, 5);
    dl.with_clip(stage_rect, |dl| {
        if let Some(sel_pt) = draw_2d_plot_handles(dl, plot, &specs, accent, anchors, ui, theme) {
            focal = sel_pt;
        }
    });

    let footer_hint = match dsp.kind {
        DspPlotKind::Delay => {
            "Drag Tap Handle (X = Steps, Y = Feedback) · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        }
        DspPlotKind::Reverb => {
            "Drag Pre-Delay / RT60 Handle · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        }
        DspPlotKind::Chorus => {
            "Quadrature L/R Chorus Phase · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        }
        DspPlotKind::Resonator => {
            "32-Mode Modal Resonator Spectrum · Drag Mode Handle · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        }
        _ => "h/l Select Param · k/j Sculpt · f Flash · e Sculpt",
    };
    draw_stage_footer_hint(dl, layout.footer_rect, footer_hint, ui, theme);

    focal
}

// =============================================================================
// 5. AdsrCurve Lens (`Env`, `Lfo`, `Curve`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_adsr_curve_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &AdsrCurveLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    if let Some(dsp) = &v.dsp {
        let layout = DspStageLayout::compute(body, false, dsp.show_level_meter);
        let stage_rect = layout.stage_rect;
        let plot = layout.plot;

        draw_dsp_top_param_bar(dl, layout.top_bar, dsp, false, accent, anchors, ui, theme);
        draw_lens_stage_frame(dl, stage_rect, theme);
        draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);

        let is_bipolar_lfo = dsp.kind == DspPlotKind::Lfo && dsp.y_axis_label.starts_with('+');
        let y_ticks: &[(&str, f32)] = if is_bipolar_lfo {
            &[
                ("+1.0", 1.0),
                ("+0.5", 0.75),
                ("0.0", 0.50),
                ("-0.5", 0.25),
                ("-1.0", 0.0),
            ]
        } else {
            &[
                ("100%", 1.0),
                ("75%", 0.75),
                ("50%", 0.50),
                ("25%", 0.25),
                ("0%", 0.0),
            ]
        };
        let (gx, gw) = dsp_y_gutter_x_and_w(stage_rect);
        draw_y_axis_ticks(dl, plot, gx, gw, y_ticks, ui, theme);

        if dsp.kind == DspPlotKind::Lfo {
            draw_phase_deg_x_axis(dl, plot, ui, theme);
        } else {
            for col_idx in 0..=8 {
                let vx = plot.x + plot.w * (col_idx as f32 / 8.0);
                dl.fill(
                    Rect::new(vx, plot.y, 1.0, plot.h),
                    theme.border.grid_step.with_alpha(0.45),
                );
            }
            draw_mono_text_ui(
                dl,
                Rect::new(plot.x, plot.bottom() + 4.0, plot.w, 14.0),
                &dsp.x_axis_label,
                ui.font.nano,
                false,
                theme.text.muted,
                TextAlign::Center,
                ui,
            );
        }

        let mut focal = plot.center();
        dl.with_clip(plot, |dl| {
            if dsp.kind == DspPlotKind::Env && dsp.handles.len() >= 2 {
                let atk_x = plot.x + plot.w * dsp.handles[0].x_norm.clamp(0.0, 1.0);
                let dec_x = plot.x + plot.w * dsp.handles[1].x_norm.clamp(0.0, 1.0);
                for sx in [atk_x, dec_x] {
                    draw_dashed_line(
                        dl,
                        [sx, plot.y + 4.0],
                        [sx, plot.bottom()],
                        0.95,
                        accent.with_alpha(0.26),
                        3.5,
                        4.5,
                    );
                }
                let stage_tags = [
                    ((plot.x + atk_x) * 0.5, "ATK"),
                    ((atk_x + dec_x) * 0.5, "DEC"),
                    ((dec_x + plot.right()) * 0.5, "SUS / REL"),
                ];
                for (tx, tlbl) in stage_tags {
                    draw_mono_text_ui(
                        dl,
                        Rect::new(
                            (tx - 32.0).clamp(plot.x + 4.0, (plot.right() - 68.0).max(plot.x)),
                            plot.bottom() - 16.0,
                            64.0,
                            12.0,
                        ),
                        tlbl,
                        ui.font.nano,
                        true,
                        theme.text.muted.with_alpha(0.75),
                        TextAlign::Center,
                        ui,
                    );
                }
            }

            let fill_base = if is_bipolar_lfo {
                plot.center()[1]
            } else {
                plot.bottom()
            };
            draw_plot_curves(
                dl,
                plot,
                &dsp.reference_samples,
                &v.curve_samples,
                accent,
                fill_base,
                theme,
            );

            if dsp.show_scope {
                let inset_title = if dsp.kind == DspPlotKind::Lfo {
                    "MODULATION CYCLE"
                } else {
                    "DRY VOICE SCOPE"
                };
                let inset = Rect::new(
                    (plot.right() - 180.0).max(plot.x + 8.0),
                    plot.y + 8.0,
                    172.0_f32.min(plot.w * 0.30),
                    48.0,
                );
                draw_mini_scope_inset_pill(dl, inset, inset_title, &[], accent, ui, theme);
            }
        });

        let specs = dsp_handle_specs(dsp, 5);
        dl.with_clip(stage_rect, |dl| {
            if let Some(sel_pt) = draw_2d_plot_handles(dl, plot, &specs, accent, anchors, ui, theme)
            {
                focal = sel_pt;
            }
        });

        draw_stage_footer_hint(
            dl,
            layout.footer_rect,
            if dsp.kind == DspPlotKind::Env {
                "Drag Attack / Sustain Stage Handles · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
            } else {
                "Click / Drag Top Parameter Pills · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
            },
            ui,
            theme,
        );

        return focal;
    }

    // Full-stage breakpoint curve contour (`NodeBody::Curve`).
    let layout = DspStageLayout::compute(body, false, false);
    let top_bar = layout.top_bar;
    let stage_rect = layout.stage_rect;
    let plot = layout.plot;

    let pill_h = 22.0_f32.min(top_bar.h);
    let pill_y = top_bar.y + (top_bar.h - pill_h) * 0.5;
    let mut lx = top_bar.x;
    for (lbl, col) in [
        v.clock_label
            .as_deref()
            .map(|c| (format!("Clock {c}"), accent)),
        v.domain_label
            .as_deref()
            .map(|d| (format!("Domain {d}"), theme.accent.routing)),
        Some((
            pluralize(v.points.len(), "Breakpoint", "Breakpoints"),
            theme.badges.conductor,
        )),
    ]
    .into_iter()
    .flatten()
    {
        let mut st = PillStyle::badge(col, theme);
        st.font_size = ui.font.caption;
        st.pad_x = 7.5;
        st.radius = pill_h * 0.5;
        let w = measure_pill_width_ui(&lbl, st, ui);
        if lx + w > top_bar.right() - 80.0 {
            break;
        }
        draw_pill_ui(dl, Rect::new(lx, pill_y, w, pill_h), &lbl, st, ui);
        lx += w + 5.0;
    }

    // Top-bar breakpoint selector pills emit `LENS_HANDLE_CURVE_POINT_PILL` so clicking selects
    // a breakpoint cleanly without arming 2D canvas coordinate drag!
    if !v.points.is_empty() && lx + 76.0 < top_bar.right() {
        lx += 4.0;
        let avail = (top_bar.right() - lx).max(60.0);
        let est_slots = ((avail / 94.0).floor() as usize).max(1);
        let start = centered_window_start(v.selected_point, v.points.len(), est_slots);
        for pt in v.points.iter().skip(start) {
            let ptxt = format!(
                "#{} {:.1}s {}",
                pt.index + 1,
                pt.step_pos,
                shape_label(pt.shape)
            );
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.nano;
            st.pad_x = 7.0;
            st.radius = pill_h * 0.5;
            st.fill = if pt.selected {
                theme.tint_surface(theme.accent.edit, 0.34)
            } else {
                theme.starfield.card_fill
            };
            st.border = if pt.selected {
                theme.accent.edit
            } else {
                theme.starfield.glass_border.with_alpha(0.50)
            };
            st.border_width = if pt.selected { 1.4 } else { 1.0 };
            st.text_color = if pt.selected {
                theme.accent.warning_key
            } else {
                theme.text.secondary
            };
            st.bold = pt.selected;
            let pw = measure_pill_width_ui(&ptxt, st, ui);
            if lx + pw > top_bar.right() {
                break;
            }
            let pr = Rect::new(lx, pill_y, pw, pill_h);
            draw_pill_ui(dl, pr, &ptxt, st, ui);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_CURVE_POINT_PILL,
                    index: pt.index as u32,
                },
                HitShape::Rect(pr),
            );
            anchors.record_rect(LENS_HANDLE_CURVE_POINT_PILL, pt.index as u32, pr);
            lx += pw + 5.0;
        }
    }

    draw_lens_stage_frame(dl, stage_rect, theme);

    let domain_lbl = v.domain_label.as_deref();
    let is_deg_curve = domain_lbl.is_some_and(|d| d.contains("deg"));
    let is_bipolar_curve = is_deg_curve || domain_lbl.is_some_and(|d| d.starts_with('-'));
    let y_ticks: &[(&str, f32)] = if is_deg_curve {
        &[
            ("+12°", 1.0),
            ("+6°", 0.75),
            ("0°", 0.50),
            ("-6°", 0.25),
            ("-12°", 0.0),
        ]
    } else if is_bipolar_curve {
        &[
            ("+1.0", 1.0),
            ("+0.5", 0.75),
            ("0.0", 0.50),
            ("-0.5", 0.25),
            ("-1.0", 0.0),
        ]
    } else {
        &[
            ("1.00", 1.0),
            ("0.75", 0.75),
            ("0.50", 0.50),
            ("0.25", 0.25),
            ("0.00", 0.0),
        ]
    };
    let (gx, gw) = dsp_y_gutter_x_and_w(stage_rect);
    draw_y_axis_ticks(dl, plot, gx, gw, y_ticks, ui, theme);

    let max_step = resolve_curve_max_steps(v, None);
    for col_idx in 0..=8 {
        let frac = col_idx as f32 / 8.0;
        let vx = plot.x + plot.w * frac;
        dl.fill(
            Rect::new(vx, plot.y, 1.0, plot.h),
            if col_idx % 2 == 0 {
                theme.border.grid_bar.with_alpha(0.55)
            } else {
                theme.border.grid_step.with_alpha(0.45)
            },
        );
        if col_idx % 2 == 0 {
            draw_mono_text_ui(
                dl,
                Rect::new(vx - 22.0, plot.bottom() + 4.0, 44.0, 14.0),
                &format!("{:.0}st", max_step * frac),
                ui.font.nano,
                false,
                theme.text.muted,
                TextAlign::Center,
                ui,
            );
        }
    }

    let mut focal = plot.center();
    dl.with_clip(plot, |dl| {
        let fill_base = if is_bipolar_curve {
            plot.center()[1]
        } else {
            plot.bottom()
        };
        draw_plot_curves(dl, plot, &[], &v.curve_samples, accent, fill_base, theme);
    });

    let point_labels: Vec<String> = v
        .points
        .iter()
        .map(|pt| format!("#{} · {}", pt.index + 1, shape_label(pt.shape)))
        .collect();
    let specs: Vec<PlotHandleSpec<'_>> = v
        .points
        .iter()
        .enumerate()
        .map(|(idx, pt)| PlotHandleSpec {
            index: idx as u32,
            x_norm: (pt.step_pos / max_step).clamp(0.0, 1.0),
            y_norm: curve_value_to_norm(pt.value, domain_lbl),
            label: point_labels[idx].as_str(),
            selected: pt.selected,
            show_label: true,
        })
        .collect();
    dl.with_clip(stage_rect, |dl| {
        if let Some(sel_pt) = draw_2d_plot_handles(dl, plot, &specs, accent, anchors, ui, theme) {
            focal = sel_pt;
        }
    });

    draw_stage_footer_hint(
        dl,
        layout.footer_rect,
        "Drag Breakpoints (X = Step, Y = Value) · h/l Select · k/j Value · Space Shape · Enter Add · x Delete · f Flash · e Sculpt",
        ui,
        theme,
    );

    focal
}

fn shape_label(shape: SegmentShape) -> &'static str {
    match shape {
        SegmentShape::Hold => "Hold",
        SegmentShape::Linear => "Lin",
        SegmentShape::Smooth => "Smooth",
        SegmentShape::Exp(_) => "Exp",
    }
}
