//! `PolyrhythmMatrix` (`Euclidean`) and `TransformDiff` (`Transform`) Lenses.

use super::chrome::{
    draw_empty_state_card, draw_lens_param_rack, draw_lens_param_row, LensParamRowSpec,
};
use super::geometry::LENS_COLUMN_GAP_PX;
use super::LensAnchorRegistry;
use crate::display::{DisplayList, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_mono_text_ui;
use cadence_app::lens::LENS_HANDLE_EUCLID_STEP;
use cadence_app::view::{PolyrhythmMatrixLensView, TransformDiffLensView};
use std::f32::consts::{FRAC_PI_2, TAU};

const EUCLID_RING_SEGMENTS: usize = 64;
const EUCLID_STEP_DOT_R_PX: f32 = 11.0;

/// Authoritative `EUCLID_SPECS` parameter indices (`0` = Pulses, `3` = Velocity, `5` = Gate).
const EUCLID_PARAM_PULSES_IDX: u32 = 0;
const EUCLID_PARAM_VELOCITY_IDX: u32 = 3;
const EUCLID_PARAM_GATE_IDX: u32 = 5;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_polyrhythm_matrix_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &PolyrhythmMatrixLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let left_w = (body.w * 0.50).max(200.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        (body.w - left_w - LENS_COLUMN_GAP_PX).max(160.0),
        body.h,
    );

    // 1. Left circular Bjorklund Euclidean polygon.
    dl.panel(
        left_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let [cx, cy] = left_rect.center();
    let rad = (left_rect.w.min(left_rect.h) * 0.38).clamp(54.0, 200.0);

    let ring: Vec<(f32, f32)> = (0..=EUCLID_RING_SEGMENTS)
        .map(|i| {
            let a = (i as f32 / EUCLID_RING_SEGMENTS as f32) * TAU - FRAC_PI_2;
            (cx + rad * a.cos(), cy + rad * a.sin())
        })
        .collect();
    dl.polyline(&ring, 1.4, theme.border.grid_bar, 0.0, None);

    let steps = v.steps.max(1) as usize;
    let mut poly_pts: Vec<(f32, f32)> = Vec::new();
    for s in 0..steps {
        let a = (s as f32 / steps as f32) * TAU - FRAC_PI_2;
        let px = cx + rad * a.cos();
        let py = cy + rad * a.sin();
        if v.active_steps.get(s).copied().unwrap_or(false) {
            poly_pts.push((px, py));
        }
    }
    if poly_pts.len() >= 2 {
        poly_pts.push(poly_pts[0]);
        dl.polyline(&poly_pts, 2.2, accent, theme.glow.scope * 0.75, None);
    }

    for s in 0..steps {
        let a = (s as f32 / steps as f32) * TAU - FRAC_PI_2;
        let px = cx + rad * a.cos();
        let py = cy + rad * a.sin();
        let active = v.active_steps.get(s).copied().unwrap_or(false);
        let is_play = v.playhead_step == Some(s as u8);
        let dot_r = if is_play {
            EUCLID_STEP_DOT_R_PX + 2.0
        } else if active {
            EUCLID_STEP_DOT_R_PX
        } else {
            7.0
        };
        let fill = if is_play {
            theme.accent.playhead
        } else if active {
            accent
        } else {
            theme.surface.elevated
        };
        let border = if is_play {
            theme.text.primary
        } else if active {
            accent
        } else {
            theme.border.hairline
        };
        dl.panel(
            Rect::new(px - dot_r, py - dot_r, dot_r * 2.0, dot_r * 2.0),
            fill,
            border,
            dot_r,
            1.4,
            if is_play || active {
                theme.glow.active_note * 0.6
            } else {
                0.0
            },
        );
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_EUCLID_STEP,
                index: s as u32,
            },
            HitShape::Circle {
                center: [px, py],
                radius: dot_r + 4.0,
            },
        );
        anchors.record_circle(LENS_HANDLE_EUCLID_STEP, s as u32, [px, py], dot_r);
    }

    draw_mono_text_ui(
        dl,
        Rect::new(cx - 84.0, cy - 18.0, 168.0, 22.0),
        &format!("E({}, {})", v.pulses, v.steps),
        ui.font.title,
        true,
        theme.text.primary,
        TextAlign::Center,
        ui,
    );
    draw_mono_text_ui(
        dl,
        Rect::new(cx - 84.0, cy + 4.0, 168.0, 18.0),
        &format!("rot {:+} · {}", v.rotate, v.pitch_label),
        ui.font.caption,
        false,
        theme.text.secondary,
        TextAlign::Center,
        ui,
    );

    // 2. Right linear step matrix + `&UiMetrics`-scaled interactive parameter rows.
    dl.panel(
        right_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ri = right_rect.inset(12.0, 12.0);
    draw_mono_text_ui(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        "STEP MATRIX",
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );

    let cols = steps.clamp(1, 8);
    let rows = steps.div_ceil(cols);
    let gap = 5.0;
    let cell_w = ((ri.w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(20.0);
    let cell_h = (34.0 * ui.ui_scale.min(1.15)).clamp(30.0, 40.0);
    let grid_top = ri.y + 26.0;
    for s in 0..steps {
        let c = s % cols;
        let r = s / cols;
        let cr = Rect::new(
            ri.x + c as f32 * (cell_w + gap),
            grid_top + r as f32 * (cell_h + gap),
            cell_w,
            cell_h,
        );
        let active = v.active_steps.get(s).copied().unwrap_or(false);
        let is_play = v.playhead_step == Some(s as u8);
        dl.panel(
            cr,
            if is_play {
                theme.tint_surface(theme.accent.playhead, 0.45)
            } else if active {
                theme.tint_surface(accent, 0.35)
            } else {
                theme.surface.elevated
            },
            if is_play {
                theme.accent.playhead
            } else if active {
                accent
            } else {
                theme.border.hairline
            },
            theme.radii.pill,
            if is_play || active { 1.5 } else { 1.0 },
            if is_play {
                theme.glow.playhead * 0.5
            } else {
                0.0
            },
        );
        draw_mono_text_ui(
            dl,
            cr,
            &format!("{}", s + 1),
            ui.font.small,
            active || is_play,
            if active || is_play {
                theme.text.primary
            } else {
                theme.text.muted
            },
            TextAlign::Center,
            ui,
        );
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_EUCLID_STEP,
                index: s as u32,
            },
            HitShape::Rect(cr),
        );
    }

    let stats_y = grid_top + rows as f32 * (cell_h + gap) + 18.0;
    let row_h = ui.row_h.max(28.0);
    let row_gap = ui.pad_xs.max(5.0);
    let specs = [
        (
            EUCLID_PARAM_PULSES_IDX,
            "Pulses",
            format!("{} / {}", v.pulses, v.steps),
            (f32::from(v.pulses) / 64.0).clamp(0.0, 1.0),
        ),
        (
            EUCLID_PARAM_GATE_IDX,
            "Gate",
            format!("{:.0}%", v.gate * 100.0),
            ((v.gate - 0.05) / 0.95).clamp(0.0, 1.0),
        ),
        (
            EUCLID_PARAM_VELOCITY_IDX,
            "Velocity",
            format!("{:.0}%", v.velocity * 100.0),
            v.velocity.clamp(0.0, 1.0),
        ),
    ];
    for (slot, (param_idx, lbl, val, norm)) in specs.into_iter().enumerate() {
        let sy = stats_y + slot as f32 * (row_h + row_gap);
        if sy + row_h > ri.bottom() + 1.0 {
            break;
        }
        let rr = Rect::new(ri.x, sy, ri.w, row_h);
        draw_lens_param_row(
            dl,
            rr,
            &LensParamRowSpec {
                index: param_idx,
                tag: None,
                label: lbl,
                value_label: &val,
                base_norm: norm,
                effective_norm: norm,
                default_norm: None,
                bipolar: false,
                modulated: false,
                selected: false,
            },
            accent,
            anchors,
            ui,
            theme,
        );
    }

    [cx, cy]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_transform_diff_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &TransformDiffLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let right_w = (body.w * 0.38).clamp(260.0, 420.0);
    let left_w = (body.w - right_w - LENS_COLUMN_GAP_PX).max(200.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        right_w,
        body.h,
    );

    dl.panel(
        left_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let li = left_rect.inset(12.0, 10.0);
    let src = v.source_name.as_deref().unwrap_or("(No upstream source)");
    let hdr = format!("{src}  |>  {}", v.op_summary);
    draw_mono_text_ui(
        dl,
        Rect::new(li.x, li.y, li.w, 22.0),
        &hdr,
        ui.font.body,
        true,
        accent,
        TextAlign::Left,
        ui,
    );

    let tbl_y = li.y + 30.0;
    draw_mono_text_ui(
        dl,
        Rect::new(li.x + 8.0, tbl_y, 56.0, 16.0),
        "STEP",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    draw_mono_text_ui(
        dl,
        Rect::new(li.x + 70.0, tbl_y, (li.w - 90.0) * 0.44, 16.0),
        "INPUT EVENT",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    draw_mono_text_ui(
        dl,
        Rect::new(
            li.x + 70.0 + (li.w - 90.0) * 0.52,
            tbl_y,
            (li.w - 90.0) * 0.46,
            16.0,
        ),
        "TRANSFORMED OUTPUT",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );

    let list_y = tbl_y + 20.0;
    let list_h = (li.bottom() - list_y).max(20.0);
    if v.diffs.is_empty() {
        draw_empty_state_card(
            dl,
            Rect::new(li.x, list_y, li.w, list_h),
            "Connect an upstream Notes generator to preview live event diffs",
            false,
            ui,
            theme,
        );
    } else {
        let row_h = (26.0 * ui.ui_scale).max(24.0);
        let gap = 3.0;
        let max_rows = (((list_h + gap) / (row_h + gap)).floor() as usize).max(1);
        let col_w = (li.w - 90.0) * 0.44;
        for (i, d) in v.diffs.iter().take(max_rows).enumerate() {
            let rr = Rect::new(li.x, list_y + i as f32 * (row_h + gap), li.w, row_h);
            dl.panel(
                rr,
                if d.changed {
                    theme.tint_surface(theme.accent.edit, 0.20)
                } else {
                    theme.surface.elevated
                },
                if d.changed {
                    theme.subtle_border(theme.accent.edit)
                } else {
                    theme.border.subtle
                },
                theme.radii.badge,
                1.0,
                0.0,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(rr.x + 8.0, rr.y, 56.0, rr.h),
                &format!("{:02}", d.step + 1),
                ui.font.caption,
                false,
                theme.text.muted,
                TextAlign::Left,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(rr.x + 70.0, rr.y, col_w, rr.h),
                &d.input_label,
                ui.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(rr.x + 70.0 + col_w, rr.y, 26.0, rr.h),
                "→",
                ui.font.small,
                true,
                if d.changed {
                    theme.accent.edit
                } else {
                    theme.text.muted
                },
                TextAlign::Center,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(rr.x + 96.0 + col_w, rr.y, col_w, rr.h),
                &d.output_label,
                ui.font.small,
                d.changed,
                if d.changed {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
                TextAlign::Left,
                ui,
            );
        }
    }

    draw_lens_param_rack(dl, right_rect, &v.params, accent, anchors, ui, theme);

    left_rect.center()
}
