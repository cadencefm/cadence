//! `CurveDrawerView` canvas: analytical `cadence_core::dsp::*` transfer fill & stroke
//! (`Filter`, `Eq`, `Drive`, `Env`, `Curve`) plus interactive `CurvePointView` breakpoints.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{sample_curve_y, DisplayList, Rect};
use crate::theme::Theme;
use crate::widgets::studio::{Oscilloscope, PlotHandle, ResponsePlot};
use cadence_app::view::CurveDrawerView;
use cadence_core::graph::SegmentShape;

fn shape_badge(shape: SegmentShape) -> &'static str {
    match shape {
        SegmentShape::Hold => "Hold",
        SegmentShape::Linear => "Lin",
        SegmentShape::Smooth => "Smooth",
        SegmentShape::Exp(_) => "Exp",
    }
}

/// Render `CurveDrawerView` and return the screen-space `[x, y]` of the selected breakpoint.
pub fn draw_curve_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    cv: &CurveDrawerView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let meta = if let Some(pt) = cv.points.iter().find(|p| p.selected) {
            format!(
                "Pt #{} · step {:.2} · val {:+.2} · {}",
                pt.index + 1,
                pt.step_pos,
                pt.value,
                shape_badge(pt.shape)
            )
        } else if cv.live_waveform.len() >= 8 {
            if cv.audition_active {
                "DSP Transfer · Live Audition Scope".into()
            } else {
                "DSP Transfer · Live Output Scope".into()
            }
        } else {
            "Analytical DSP Transfer Response".into()
        };

        let inner = draw_drawer_shell(
            dl,
            rect,
            "CURVE / TRANSFER",
            &cv.title,
            &meta,
            has_focus,
            theme,
        );
        if inner.is_empty() {
            return rect.center();
        }

        let plot = inner.inset(6.0, 4.0);
        let accent = if cv.points.is_empty() {
            theme.accent.routing
        } else {
            theme.accent.modulation
        };

        let handles: Vec<PlotHandle> = if !cv.points.is_empty() {
            let horizon = cv
                .points
                .iter()
                .map(|p| p.step_pos)
                .fold(16.0_f32, |acc, s| {
                    if s > acc {
                        (s / 16.0).ceil() * 16.0
                    } else {
                        acc
                    }
                })
                .max(1.0);
            cv.points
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
                .collect()
        } else {
            Vec::new()
        };

        let axis_label = cv
            .points
            .is_empty()
            .then_some("20 Hz ────────────── 20 kHz");
        let layout = ResponsePlot::new(&cv.curve_samples, accent)
            .handles(&handles)
            .axis_label(axis_label)
            .draw(dl, plot, theme);

        if cv.live_waveform.len() >= 8 {
            let scope_col = if cv.audition_active {
                theme.accent.audition
            } else {
                theme.accent.playhead
            };
            Oscilloscope::new(&cv.live_waveform, scope_col)
                .stroke_width(1.7)
                .fill_alpha(Some(0.10))
                .framed(false)
                .draw(dl, layout.inner_plot, theme);
        }

        layout.focal_anchor
    })
}
