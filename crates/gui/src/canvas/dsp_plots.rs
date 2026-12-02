//! Rich studio DSP & synth visualizers (`DspPlotView`) composing shared studio widgets
//! (`ResponsePlot`, `StereoMeter`, `GrMeter`, `Oscilloscope`, `ControlRow`) with pure
//! presentation inputs and full `CadenceDark`/`MidnightNeon`/`StudioLight` theme parity.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{draw_mono_text, draw_pill, measure_pill_width, PillStyle};
use crate::widgets::studio::{
    ControlRow, ControlRowKind, GrMeter, MeterOrientation, Oscilloscope, PlotHandle, ResponsePlot,
    StereoMeter,
};
use cadence_app::view::{CurveDrawerView, DspPlotKind, DspPlotView};

fn plot_accent(kind: DspPlotKind, theme: &Theme) -> Color {
    match kind {
        DspPlotKind::Eq | DspPlotKind::Filter => theme.accent.focus,
        DspPlotKind::Compressor | DspPlotKind::Limiter => theme.accent.warning_key,
        DspPlotKind::Drive | DspPlotKind::LoFi => theme.accent.edit,
        DspPlotKind::Delay | DspPlotKind::Reverb | DspPlotKind::Chorus => theme.accent.routing,
        DspPlotKind::Vco | DspPlotKind::Resonator | DspPlotKind::Noise => theme.accent.playhead,
        DspPlotKind::Env | DspPlotKind::Lfo => theme.accent.modulation,
        DspPlotKind::Generic => theme.accent.routing,
    }
}

/// Render an analytical DSP/synth studio visualizer dock and return its `[x, y]` focal anchor.
pub fn draw_dsp_plot_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    cv: &CurveDrawerView,
    dsp: &DspPlotView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let meta = if let Some(sel) = dsp.params.iter().find(|p| p.selected) {
            format!("{} · {}: {}", dsp.subtitle, sel.label, sel.value_label)
        } else {
            dsp.subtitle.clone()
        };

        let inner = draw_drawer_shell(dl, rect, dsp.badge, &cv.title, &meta, has_focus, theme);
        if inner.is_empty() {
            return rect.center();
        }

        let accent = plot_accent(dsp.kind, theme);

        // Split into main analytical plot on the left (~60%) and studio scope/meter/params rack on right (~40%).
        let right_w = (inner.w * 0.39).clamp(280.0, 460.0).min(inner.w * 0.48);
        let gap = 10.0;
        let left_w = (inner.w - right_w - gap).max(180.0);
        let left_rect = Rect::new(inner.x, inner.y, left_w, inner.h);
        let right_rect = Rect::new(left_rect.right() + gap, inner.y, right_w, inner.h);

        // 1. Left column: readout pill ribbon + ResponsePlot + X/Y axis footer.
        let pill_bar_h = 22.0;
        let axis_h = 16.0;
        let (pill_bar, left_rest) = left_rect.split_top(pill_bar_h);
        let plot_rect = Rect::new(
            left_rest.x,
            left_rest.y + 4.0,
            left_rest.w,
            (left_rest.h - axis_h - 6.0).max(48.0),
        );
        let axis_rect = Rect::new(
            left_rest.x + 6.0,
            plot_rect.bottom() + 2.0,
            (left_rest.w - 12.0).max(24.0),
            axis_h,
        );

        let mut px = pill_bar.x;
        for (i, readout) in dsp.readouts.iter().enumerate() {
            let mut st = if i == 0 {
                PillStyle::badge(accent, theme)
            } else {
                PillStyle::subtle(theme)
            };
            st.font_size = 10.0;
            st.pad_x = 5.5;
            let w = measure_pill_width(readout, st, theme);
            if px + w > pill_bar.right() {
                break;
            }
            draw_pill(
                dl,
                Rect::new(px, pill_bar.y + 1.0, w, 19.0),
                readout,
                st,
                theme,
            );
            px += w + 5.0;
        }
        if let Some(ref_lbl) = &dsp.reference_label {
            let mut rst = PillStyle::badge(theme.accent.modulation, theme);
            rst.font_size = 9.5;
            rst.pad_x = 5.0;
            let rw = measure_pill_width(ref_lbl, rst, theme);
            if pill_bar.right() - rw > px + 6.0 {
                draw_pill(
                    dl,
                    Rect::new(pill_bar.right() - rw, pill_bar.y + 1.0, rw, 19.0),
                    ref_lbl,
                    rst,
                    theme,
                );
            }
        }

        let handles: Vec<PlotHandle> = dsp
            .handles
            .iter()
            .map(|h| PlotHandle {
                x_norm: h.x_norm,
                y_norm: h.y_norm,
                selected: h.selected,
                label: Some(h.label.clone()),
                color: Some(if h.selected {
                    theme.accent.edit
                } else {
                    accent
                }),
            })
            .collect();

        let mut rp = ResponsePlot::new(&cv.curve_samples, accent)
            .stroke_width(2.4)
            .fill_alpha(Some(0.20))
            .handles(&handles)
            .axis_label(Some(&dsp.y_axis_label));
        if dsp.reference_samples.len() >= 2 {
            rp = rp.reference(&dsp.reference_samples, theme.accent.modulation);
        }
        let layout = rp.draw(dl, plot_rect, theme);

        draw_mono_text(
            dl,
            axis_rect,
            &dsp.x_axis_label,
            10.0,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );

        // 2. Right column: Dynamics GR meter or Isolated Dry Oscilloscope + StereoMeter + ControlRow rack.
        let mut cursor_y = right_rect.y;
        if dsp.show_gr_meter {
            let gr_box_h = 56.0_f32.min(right_rect.h * 0.34);
            let gr_box = Rect::new(right_rect.x, cursor_y, right_rect.w, gr_box_h);
            dl.panel(
                gr_box,
                theme.surface.recessed,
                theme.border.subtle,
                theme.radii.panel,
                1.0,
                0.0,
            );
            let gi = gr_box.inset(8.0, 6.0);
            draw_mono_text(
                dl,
                Rect::new(gi.x, gi.y, gi.w * 0.55, 14.0),
                "GAIN REDUCTION",
                9.5,
                true,
                theme.text.muted,
                TextAlign::Left,
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(gi.x + gi.w * 0.55, gi.y, gi.w * 0.45, 14.0),
                &format!("-{:.1} dB  (pk -{:.1})", dsp.gr_db, dsp.gr_hold_db),
                10.0,
                true,
                if dsp.gr_db > 0.5 {
                    theme.meter.gr
                } else {
                    theme.text.secondary
                },
                TextAlign::Right,
                theme,
            );
            GrMeter::new(dsp.gr_db, dsp.gr_hold_db)
                .orientation(MeterOrientation::Horizontal)
                .draw(
                    dl,
                    Rect::new(gi.x, gi.y + 18.0, gi.w, (gi.h - 20.0).max(12.0)),
                    theme,
                );
            cursor_y = gr_box.bottom() + 6.0;
        } else if dsp.show_scope {
            let scope_box_h = 68.0_f32.min(right_rect.h * 0.38);
            let scope_row = Rect::new(right_rect.x, cursor_y, right_rect.w, scope_box_h);
            let meter_w = if dsp.show_level_meter { 22.0 } else { 0.0 };
            let meter_gap = if dsp.show_level_meter { 6.0 } else { 0.0 };
            let scope_w = (scope_row.w - meter_w - meter_gap).max(80.0);

            let scope_hdr_h = 14.0;
            draw_mono_text(
                dl,
                Rect::new(scope_row.x + 2.0, scope_row.y, scope_w - 4.0, scope_hdr_h),
                &dsp.scope_label,
                9.5,
                true,
                theme.text.muted,
                TextAlign::Left,
                theme,
            );
            let scope_col = if cv.audition_active {
                theme.accent.audition
            } else {
                accent
            };
            Oscilloscope::new(&cv.live_waveform, scope_col)
                .stroke_width(1.7)
                .fill_alpha(Some(0.14))
                .framed(true)
                .trigger_lock(true)
                .draw(
                    dl,
                    Rect::new(
                        scope_row.x,
                        scope_row.y + scope_hdr_h + 2.0,
                        scope_w,
                        (scope_row.h - scope_hdr_h - 2.0).max(24.0),
                    ),
                    theme,
                );

            if dsp.show_level_meter {
                StereoMeter::new(dsp.level_norm, dsp.level_hold_norm)
                    .orientation(MeterOrientation::Vertical)
                    .channel_gap(3.0)
                    .draw(
                        dl,
                        Rect::new(
                            scope_row.x + scope_w + meter_gap,
                            scope_row.y + scope_hdr_h + 2.0,
                            meter_w,
                            (scope_row.h - scope_hdr_h - 2.0).max(24.0),
                        ),
                        theme,
                    );
            }
            cursor_y = scope_row.bottom() + 6.0;
        }

        // 3. Live parameter control rows (`ControlRow`) in remaining right column space.
        let params_h = (right_rect.bottom() - cursor_y).max(0.0);
        if !dsp.params.is_empty() && params_h >= 24.0 {
            let row_h = 26.0;
            let row_gap = 3.0;
            let max_rows = (((params_h + row_gap) / (row_h + row_gap)).floor() as usize).max(1);
            let sel_idx = dsp.params.iter().position(|p| p.selected).unwrap_or(0);
            let start = centered_window_start(sel_idx, dsp.params.len(), max_rows);
            for (vi, p) in dsp.params.iter().skip(start).take(max_rows).enumerate() {
                let ry = cursor_y + vi as f32 * (row_h + row_gap);
                if ry + row_h > right_rect.bottom() + 1.0 {
                    break;
                }
                ControlRow {
                    tag: Some(p.tag.as_str()),
                    label: p.label.as_str(),
                    value_label: p.value_label.as_str(),
                    selected: p.selected,
                    focused: p.selected && has_focus,
                    accent: Some(accent),
                    kind: ControlRowKind::Bar {
                        base_norm: p.base_norm,
                        effective_norm: p.effective_norm,
                        default_norm: Some(p.default_norm),
                        bipolar: p.bipolar,
                        modulated: p.modulated,
                    },
                }
                .draw(dl, Rect::new(right_rect.x, ry, right_rect.w, row_h), theme);
            }
        }

        layout.focal_anchor
    })
}
