//! `CurveDrawerView` canvas: interactive `NodeBody::Curve` breakpoint editor with
//! crisp X/Y axis labels (`h/l`, `k/j`, `H/L`, `Enter`, `x`, `s`, `e`) plus clean
//! delegation to `dsp_plots::draw_dsp_plot_drawer` for all DSP & synth visualizers.

use crate::canvas::dsp_plots::draw_dsp_plot_drawer;
use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{sample_curve_y, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::draw_mono_text;
use crate::widgets::studio::{PlotHandle, ResponsePlot};
use cadence_app::view::prelude::SegmentShape;
use cadence_app::view::CurveDrawerView;

fn shape_badge(shape: SegmentShape) -> &'static str {
    match shape {
        SegmentShape::Hold => "Hold",
        SegmentShape::Linear => "Lin",
        SegmentShape::Smooth => "Smooth",
        SegmentShape::Exp(_) => "Exp",
    }
}

/// Render `CurveDrawerView` and return the screen-space `[x, y]` of the selected breakpoint or handle.
pub fn draw_curve_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    cv: &CurveDrawerView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if let Some(dsp) = &cv.dsp {
        return draw_dsp_plot_drawer(dl, rect, cv, dsp, has_focus, theme);
    }
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let meta = if let Some(pt) = cv.points.iter().find(|p| p.selected) {
            format!(
                "Pt #{} · step {:.2}/{} · val {:+.2} · {}",
                pt.index + 1,
                pt.step_pos,
                cv.length_steps,
                pt.value,
                shape_badge(pt.shape)
            )
        } else {
            format!("{} steps · {}", cv.length_steps, cv.domain_label)
        };

        let inner = draw_drawer_shell(
            dl,
            rect,
            "AUTOMATION CURVE",
            &cv.title,
            &meta,
            has_focus,
            theme,
        );
        if inner.is_empty() {
            return rect.center();
        }

        let axis_x_h = 16.0;
        let plot = Rect::new(
            inner.x + 4.0,
            inner.y + 2.0,
            (inner.w - 8.0).max(24.0),
            (inner.h - axis_x_h - 6.0).max(48.0),
        );
        let axis_x_rect = Rect::new(
            plot.x + 8.0,
            plot.bottom() + 2.0,
            (plot.w - 16.0).max(24.0),
            axis_x_h,
        );

        let horizon = f32::from(cv.length_steps.max(1));
        let handles: Vec<PlotHandle> = cv
            .points
            .iter()
            .map(|pt| {
                let xn = (pt.step_pos / horizon).clamp(0.0, 1.0);
                let yn = sample_curve_y(&cv.curve_samples, xn);
                PlotHandle {
                    x_norm: xn,
                    y_norm: yn,
                    selected: pt.selected,
                    label: pt
                        .selected
                        .then(|| format!("#{} {}", pt.index + 1, shape_badge(pt.shape))),
                    color: None,
                }
            })
            .collect();

        let y_lbl = format!("Y: {}", cv.domain_label);
        let layout = ResponsePlot::new(&cv.curve_samples, theme.accent.modulation)
            .handles(&handles)
            .axis_label(Some(&y_lbl))
            .draw(dl, plot, theme);

        let mid_step = cv.length_steps / 2;
        let x_lbl = format!(
            "Step 0 ──────────── Step {mid_step} ──────────── Step {}",
            cv.length_steps
        );
        draw_mono_text(
            dl,
            axis_x_rect,
            &x_lbl,
            10.0,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );

        layout.focal_anchor
    })
}
