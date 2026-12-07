//! Pure-graphic `PolyrhythmMatrix` (`Euclidean`) and multi-hop `TransformDiff` (`Transform` / `Variation`) Lenses.

use super::chrome::draw_empty_state_card;
use super::geometry::LENS_COLUMN_GAP_PX;
use super::LensAnchorRegistry;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_circle_outline, draw_mono_text_ui, draw_pill_ui, measure_pill_width_ui, PillStyle,
};
use cadence_app::view::prelude::LensHandle;
use cadence_app::view::{PolyrhythmMatrixLensView, TransformDiffLensView, TransformLaneEventView};
use std::f32::consts::{FRAC_PI_2, TAU};

const EUCLID_RING_SEGMENTS: usize = 64;
const EUCLID_STEP_DOT_R_PX: f32 = 11.0;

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
            HitTarget::LensHandle(LensHandle::EuclidStep(s)),
            HitShape::Circle {
                center: [px, py],
                radius: dot_r + 4.0,
            },
        );
        anchors.record_circle(LensHandle::EuclidStep(s), [px, py], dot_r);
    }

    // Interactive 2D hub on polygon center: drag X = Steps, Y = Pulses.
    let hub_r = (rad * 0.56).clamp(32.0, 88.0);
    draw_circle_outline(dl, [cx, cy], hub_r, 1.2, accent.with_alpha(0.32), 36);
    dl.push_hit(
        HitTarget::LensHandle(LensHandle::Point2d(0)),
        HitShape::Circle {
            center: [cx, cy],
            radius: hub_r,
        },
    );
    anchors.record_circle(LensHandle::Point2d(0), [cx, cy], hub_r);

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
    draw_mono_text_ui(
        dl,
        Rect::new(cx - 96.0, cy + 24.0, 192.0, 14.0),
        "Drag Hub: Steps × Pulses",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    // 2. Right linear step matrix + compact read-only telemetry chips (secondary params on `e` Sculpt Radial).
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
            HitTarget::LensHandle(LensHandle::EuclidStep(s)),
            HitShape::Rect(cr),
        );
    }

    let stats_y = grid_top + rows as f32 * (cell_h + gap) + 16.0;
    let avail_h = (ri.bottom() - stats_y).max(0.0);
    if avail_h >= 24.0 && !v.params.is_empty() {
        let mut px = ri.x;
        let mut py = stats_y;
        let ph = 22.0_f32;
        for pr in &v.params {
            let txt = format!("{} {}", pr.label, pr.value_label);
            let mut st = if pr.modulated {
                PillStyle::badge(theme.accent.modulation, theme)
            } else {
                PillStyle::subtle(theme)
            };
            st.font_size = ui.font.caption;
            st.pad_x = 8.0;
            st.radius = ph * 0.5;
            let pw = measure_pill_width_ui(&txt, st, ui);
            if px > ri.x && px + pw > ri.right() {
                px = ri.x;
                py += ph + 6.0;
            }
            if py + ph > ri.bottom() - 18.0 {
                break;
            }
            draw_pill_ui(dl, Rect::new(px, py, pw, ph), &txt, st, ui);
            px += pw + 6.0;
        }
        draw_mono_text_ui(
            dl,
            Rect::new(ri.x, ri.bottom() - 16.0, ri.w, 16.0),
            "Press [e] for Sculpt Radial",
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Left,
            ui,
        );
    }

    [cx, cy]
}

struct TransformLaneSpec<'a> {
    title: &'a str,
    window_steps: f32,
    events: &'a [TransformLaneEventView],
    accent: Color,
    highlight_changes: bool,
}

fn draw_transform_piano_lane(
    dl: &mut DisplayList,
    lane_rect: Rect,
    spec: &TransformLaneSpec<'_>,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let TransformLaneSpec {
        title,
        window_steps,
        events,
        accent,
        highlight_changes,
    } = *spec;
    dl.panel(
        lane_rect,
        theme.surface.elevated,
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );
    let inner = lane_rect.inset(10.0, 8.0);
    if inner.w < 24.0 || inner.h < 24.0 {
        return;
    }
    draw_mono_text_ui(
        dl,
        Rect::new(inner.x, inner.y, inner.w, 16.0),
        title,
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let plot = Rect::new(inner.x, inner.y + 20.0, inner.w, (inner.h - 22.0).max(16.0));
    let win = window_steps.max(1.0);
    let beats = (win / 4.0).ceil().max(1.0) as usize;
    for b in 0..=beats {
        let frac = ((b as f32 * 4.0) / win).clamp(0.0, 1.0);
        let gx = plot.x + frac * plot.w;
        dl.stroke_pts(
            &[[gx, plot.y], [gx, plot.bottom()]],
            if b % 4 == 0 { 1.1 } else { 0.8 },
            if b % 4 == 0 {
                theme.border.grid_bar
            } else {
                theme.border.hairline.with_alpha(0.45)
            },
            0.0,
        );
    }
    if events.is_empty() {
        draw_mono_text_ui(
            dl,
            plot,
            "No evaluated events",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
        return;
    }
    let note_h = (plot.h * 0.14).clamp(7.0, 14.0);
    for ev in events {
        let x0 = plot.x + (ev.step_pos / win).clamp(0.0, 0.98) * plot.w;
        let nw = ((ev.gate / win) * plot.w).clamp(10.0, plot.right() - x0);
        let y = plot.y + (1.0 - ev.pitch_norm.clamp(0.0, 1.0)) * (plot.h - note_h);
        let col = if highlight_changes && ev.changed {
            theme.accent.edit
        } else {
            accent
        };
        let nr = Rect::new(x0, y, nw, note_h);
        dl.quad(
            nr,
            QuadStyle::solid(col.with_alpha(0.40 + ev.velocity.clamp(0.0, 1.0) * 0.54))
                .with_radius(note_h * 0.45)
                .with_emissive(if highlight_changes && ev.changed {
                    0.30
                } else {
                    0.14
                }),
        );
        if nw >= 24.0 && note_h >= 10.0 {
            draw_mono_text_ui(
                dl,
                nr.inset(3.0, 0.0),
                &ev.label,
                (ui.font.nano).clamp(7.5, 9.5),
                ev.changed,
                theme.text.primary,
                TextAlign::Left,
                ui,
            );
        }
    }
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
    let right_w = (body.w * 0.38).clamp(240.0, 420.0);
    let left_w = (body.w - right_w - LENS_COLUMN_GAP_PX).max(200.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        right_w,
        body.h,
    );

    // 1. Left: Multi-hop causal chain breadcrumb + visual Input vs Output piano-roll lanes.
    dl.panel(
        left_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let li = left_rect.inset(12.0, 10.0);
    let chain_hdr = if v.chain_labels.len() >= 2 {
        format!("{}  ·  {}", v.chain_labels.join(" › "), v.op_summary)
    } else {
        let src = v.source_name.as_deref().unwrap_or("(No upstream source)");
        format!("{src}  |>  {}", v.op_summary)
    };
    draw_mono_text_ui(
        dl,
        Rect::new(li.x, li.y, li.w, 22.0),
        &chain_hdr,
        ui.font.body,
        true,
        accent,
        TextAlign::Left,
        ui,
    );

    let lanes_area = Rect::new(li.x, li.y + 28.0, li.w, (li.h - 28.0).max(40.0));
    if v.input_lanes.is_empty() && v.output_lanes.is_empty() {
        draw_empty_state_card(
            dl,
            lanes_area,
            "Connect an upstream Notes or Euclidean generator to preview live event lanes",
            false,
            ui,
            theme,
        );
    } else {
        let gap = 12.0;
        let lane_h = ((lanes_area.h - gap) * 0.5).max(32.0);
        let in_rect = Rect::new(lanes_area.x, lanes_area.y, lanes_area.w, lane_h);
        let out_rect = Rect::new(lanes_area.x, in_rect.bottom() + gap, lanes_area.w, lane_h);
        let in_title = format!("ROOT INPUT STREAM ({} events)", v.input_lanes.len());
        draw_transform_piano_lane(
            dl,
            in_rect,
            &TransformLaneSpec {
                title: &in_title,
                window_steps: v.window_steps,
                events: &v.input_lanes,
                accent: theme.accent.focus,
                highlight_changes: false,
            },
            ui,
            theme,
        );
        let out_title = format!("EVALUATED OUTPUT ({} events)", v.output_lanes.len());
        draw_transform_piano_lane(
            dl,
            out_rect,
            &TransformLaneSpec {
                title: &out_title,
                window_steps: v.window_steps,
                events: &v.output_lanes,
                accent,
                highlight_changes: true,
            },
            ui,
            theme,
        );
    }

    // 2. Right: Interactive 2D Transform Pad (`LENS_HANDLE_2D_POINT`) + quiet status chips.
    dl.panel(
        right_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ri = right_rect.inset(14.0, 12.0);
    draw_mono_text_ui(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        "2D TRANSFORM PAD",
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );

    let pad_top = ri.y + 24.0;
    let footer_reserve = 56.0;
    let pad_h = (ri.bottom() - pad_top - footer_reserve).max(80.0);
    let pad_rect = Rect::new(ri.x, pad_top, ri.w, pad_h);
    dl.panel(
        pad_rect,
        theme.surface.elevated,
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );

    // Subtle 4x4 pad grid.
    for i in 1..4 {
        let u = i as f32 / 4.0;
        let gx = pad_rect.x + u * pad_rect.w;
        let gy = pad_rect.y + u * pad_rect.h;
        let gcol = theme.border.hairline.with_alpha(0.35);
        dl.stroke_pts(
            &[[gx, pad_rect.y + 4.0], [gx, pad_rect.bottom() - 4.0]],
            0.8,
            gcol,
            0.0,
        );
        dl.stroke_pts(
            &[[pad_rect.x + 4.0, gy], [pad_rect.right() - 4.0, gy]],
            0.8,
            gcol,
            0.0,
        );
    }

    let pad_inner = pad_rect.inset(14.0, 14.0);
    let hx = pad_inner.x + v.pad_x_norm.clamp(0.0, 1.0) * pad_inner.w;
    let hy = pad_inner.bottom() - v.pad_y_norm.clamp(0.0, 1.0) * pad_inner.h;
    if v.pad_x_label.is_some() || v.pad_y_label.is_some() {
        dl.stroke_pts(
            &[[hx, pad_rect.y + 4.0], [hx, pad_rect.bottom() - 4.0]],
            1.1,
            accent.with_alpha(0.35),
            0.0,
        );
        dl.stroke_pts(
            &[[pad_rect.x + 4.0, hy], [pad_rect.right() - 4.0, hy]],
            1.1,
            accent.with_alpha(0.35),
            0.0,
        );
        let hr = 9.0_f32;
        dl.panel(
            Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0),
            accent,
            theme.text.primary,
            hr,
            1.6,
            0.42,
        );
        dl.push_hit(
            HitTarget::LensHandle(LensHandle::Point2d(0)),
            HitShape::Rect(pad_rect),
        );
        anchors.record_circle(LensHandle::Point2d(0), [hx, hy], hr + 6.0);
    } else {
        draw_mono_text_ui(
            dl,
            pad_rect,
            "Pure structural transform\n(no continuous parameters)",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    // Read-only axis value badges + `[e]` Sculpt whisper below the pad.
    let mut bx = ri.x;
    let by = pad_rect.bottom() + 10.0;
    let bh = 22.0_f32;
    if let Some(xl) = &v.pad_x_label {
        let txt = format!("X: {xl} {}", v.pad_x_value);
        let mut st = PillStyle::badge(accent, theme);
        st.font_size = ui.font.micro;
        st.radius = bh * 0.5;
        let pw = measure_pill_width_ui(&txt, st, ui);
        draw_pill_ui(dl, Rect::new(bx, by, pw.min(ri.w), bh), &txt, st, ui);
        bx += pw + 6.0;
    }
    if let Some(yl) = &v.pad_y_label {
        let txt = format!("Y: {yl} {}", v.pad_y_value);
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.micro;
        st.radius = bh * 0.5;
        let pw = measure_pill_width_ui(&txt, st, ui);
        if bx + pw <= ri.right() {
            draw_pill_ui(dl, Rect::new(bx, by, pw, bh), &txt, st, ui);
        }
    }
    draw_mono_text_ui(
        dl,
        Rect::new(ri.x, ri.bottom() - 16.0, ri.w, 16.0),
        "Drag 2D Pad · Press [e] for Sculpt Radial",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );

    [hx, hy]
}
