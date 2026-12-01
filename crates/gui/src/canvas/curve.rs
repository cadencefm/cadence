//! `CurveDrawerView` canvas: analytical `cadence_core::dsp::*` transfer fill & stroke
//! (`Filter`, `Eq`, `Drive`, `Env`, `Curve`) plus interactive `CurvePointView` breakpoints.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::canvas::waveform::draw_oscilloscope_trace;
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{draw_mono_text, draw_pill, measure_pill_width, PillStyle};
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
    dl.push_clip(rect);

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
        dl.pop_clip();
        return rect.center();
    }

    let plot = inner.inset(6.0, 4.0);
    dl.panel(
        plot,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );

    let inner_plot = plot.inset(10.0, 10.0);
    // Horizontal & vertical studio graticules.
    for i in 0..=4 {
        let gy = inner_plot.y + inner_plot.h * (i as f32 / 4.0);
        let col = if i == 2 {
            theme.border.grid_bar
        } else {
            theme.border.grid_step
        };
        dl.fill(Rect::new(inner_plot.x, gy, inner_plot.w, 1.0), col);
    }
    for i in 0..=8usize {
        let gx = inner_plot.x + inner_plot.w * (i as f32 / 8.0);
        let col = if i.is_multiple_of(2) {
            theme.border.grid_beat
        } else {
            theme.border.grid_step
        };
        dl.fill(Rect::new(gx, inner_plot.y, 1.0, inner_plot.h), col);
    }

    // Analytical / breakpoint curve stroke + translucent baseline fill.
    let accent = if cv.points.is_empty() {
        theme.accent.routing
    } else {
        theme.accent.modulation
    };
    if cv.curve_samples.len() >= 2 {
        let pts: Vec<(f32, f32)> = cv
            .curve_samples
            .iter()
            .map(|&[xn, yn]| {
                (
                    inner_plot.x + inner_plot.w * xn.clamp(0.0, 1.0),
                    inner_plot.bottom() - inner_plot.h * yn.clamp(0.0, 1.0),
                )
            })
            .collect();
        dl.polyline(
            &pts,
            2.4,
            accent,
            theme.glow.scope,
            Some((inner_plot.bottom(), 0.22)),
        );
    }

    if cv.live_waveform.len() >= 8 {
        let scope_col = if cv.audition_active {
            theme.accent.audition
        } else {
            theme.accent.playhead
        };
        draw_oscilloscope_trace(
            dl,
            inner_plot,
            &cv.live_waveform,
            1.7,
            scope_col,
            Some(0.10),
            theme,
        );
    }

    // Breakpoint handles (`CurvePointView`).
    let mut focal_anchor = inner_plot.center();
    if !cv.points.is_empty() {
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

        for pt in &cv.points {
            let xn = (pt.step_pos / horizon).clamp(0.0, 1.0);
            let yn = sample_curve_yn(&cv.curve_samples, xn);
            let px = inner_plot.x + inner_plot.w * xn;
            let py = inner_plot.bottom() - inner_plot.h * yn;

            let r = if pt.selected { 6.0 } else { 4.5 };
            let col = if pt.selected {
                theme.accent.edit
            } else {
                accent
            };
            dl.panel(
                Rect::new(px - r, py - r, r * 2.0, r * 2.0),
                if pt.selected {
                    theme.accent.edit
                } else {
                    theme.surface.elevated
                },
                col,
                3.0,
                1.6,
                if pt.selected {
                    theme.glow.edit_border * 0.8
                } else {
                    theme.glow.scope * 0.4
                },
            );

            if pt.selected {
                focal_anchor = [px, py];
                let lbl = format!("#{} {}", pt.index + 1, shape_badge(pt.shape));
                let st = PillStyle::badge(theme.accent.edit, theme);
                let bw = measure_pill_width(&lbl, st, theme);
                let bx = (px - bw * 0.5)
                    .clamp(inner_plot.x, (inner_plot.right() - bw).max(inner_plot.x));
                let by = if py - 28.0 >= inner_plot.y {
                    py - 28.0
                } else {
                    (py + 10.0).min(inner_plot.bottom() - 20.0)
                };
                draw_pill(dl, Rect::new(bx, by, bw, 19.0), &lbl, st, theme);
            }
        }
    } else {
        draw_mono_text(
            dl,
            Rect::new(inner_plot.x + 8.0, inner_plot.y + 4.0, 260.0, 18.0),
            "20 Hz ────────────── 20 kHz",
            10.0,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
    }

    dl.pop_clip();
    focal_anchor
}

fn sample_curve_yn(samples: &[[f32; 2]], xn: f32) -> f32 {
    if samples.is_empty() {
        return 0.5;
    }
    if samples.len() == 1 {
        return samples[0][1].clamp(0.0, 1.0);
    }
    let f = xn.clamp(0.0, 1.0) * (samples.len() - 1) as f32;
    let i0 = (f.floor() as usize).min(samples.len() - 1);
    let i1 = (i0 + 1).min(samples.len() - 1);
    let t = f - i0 as f32;
    (samples[i0][1] * (1.0 - t) + samples[i1][1] * t).clamp(0.0, 1.0)
}
