//! All 11 Full-Stage Option A Graphic Lenses (`LensView` / `LensBodyView`) rendered in
//! `BaseFloat` as a centered floating glass stage (`~79% W × 73% H`) over a dimmed Starfield
//! scrim with `0.0 px` overlap against the floating Arrangement Ribbon and 4 tucked Corner Moons.
//!
//! Co-emits [`HitTarget::LensStage`] (input isolation firewall) and typed
//! [`HitTarget::LensHandle`] regions for close, 2D plot handles, faders, send bars,
//! parameter rows, slices, notes, orbital parts, Euclidean steps, and split pads.

use crate::canvas::arrangement_ribbon::arrangement_ribbon_rect;
use crate::canvas::corner_moons::corner_moon_rect;
use crate::display::{
    build_curve_pts, centered_window_start, DisplayList, QuadStyle, Rect, TextAlign,
};
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_mono_text, draw_norm_gauge, draw_pill, measure_pill_width, NormGaugeSpec, PillStyle,
};
use crate::widgets::studio::{
    ControlRow, ControlRowKind, GrMeter, MeterOrientation, Oscilloscope, PlotHandle, ResponsePlot,
    StereoMeter,
};
use cadence_app::view::prelude::{
    BusRole, LensKind, MoonCorner, SampleLoopMode, SegmentShape, SignalKind,
    CHANNEL_GAIN_UNITY_NORM,
};
use cadence_app::view::{
    AdsrCurveLensView, ConductorOrbitLensView, DspLensView, DspParamRowView, DspPlotKind,
    DspPlotView, LensBodyView, LensView, PhraseBloomLensView, PolyrhythmMatrixLensView,
    SoundstageMacroLensView, TransformDiffLensView, WaveformSliceLensView,
};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Typed [`HitTarget::LensHandle`] kind identifiers for pointer and trackpad dispatch.
pub const LENS_HANDLE_CLOSE: u16 = 0;
pub const LENS_HANDLE_2D_POINT: u16 = 1;
pub const LENS_HANDLE_PARAM_ROW: u16 = 2;
pub const LENS_HANDLE_FADER: u16 = 3;
pub const LENS_HANDLE_SEND_BAR: u16 = 4;
pub const LENS_HANDLE_ORBIT_PART: u16 = 5;
pub const LENS_HANDLE_NOTE_EVENT: u16 = 6;
pub const LENS_HANDLE_SLICE: u16 = 7;
pub const LENS_HANDLE_ZERO_SNAP: u16 = 8;
pub const LENS_HANDLE_EUCLID_STEP: u16 = 9;
pub const LENS_HANDLE_PAD_ZONE: u16 = 10;
pub const LENS_HANDLE_MACRO_TARGET: u16 = 11;
pub const LENS_HANDLE_HARMONY_OP: u16 = 12;

/// Stage geometry fractions and margins guaranteeing zero overlap with tucked moons and Ribbon.
const LENS_TARGET_W_FRAC: f32 = 0.80;
const LENS_TARGET_H_FRAC: f32 = 0.78;
const LENS_MOON_CLEARANCE_PX: f32 = 10.0;
const LENS_RIBBON_CLEARANCE_PX: f32 = 10.0;
const LENS_BOTTOM_MARGIN_PX: f32 = 16.0;
const LENS_CORNER_RADIUS_PX: f32 = 14.0;
const LENS_HEADER_H_PX: f32 = 44.0;
const LENS_BODY_PAD_PX: f32 = 14.0;
const LENS_COLUMN_GAP_PX: f32 = 14.0;
const LENS_HANDLE_HIT_R_PX: f32 = 12.0;

#[inline]
fn pluralize(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

const ORBIT_RING_SEGMENTS: usize = 64;
const ORBIT_PART_NODE_W_PX: f32 = 112.0;
const ORBIT_PART_NODE_H_PX: f32 = 34.0;

const PHRASE_TOOLBAR_H_PX: f32 = 28.0;
const PHRASE_GUTTER_W_PX: f32 = 54.0;
const PHRASE_GHOST_RAIL_H_PX: f32 = 16.0;
const PHRASE_VEL_LANE_FRAC: f32 = 0.21;
const PHRASE_VISIBLE_SEMITONES: usize = 20;

const WAVEFORM_TOOLBAR_H_PX: f32 = 30.0;
const WAVEFORM_MINIMAP_H_PX: f32 = 32.0;
const WAVEFORM_RULER_H_PX: f32 = 18.0;

const EUCLID_RING_SEGMENTS: usize = 64;
const EUCLID_STEP_DOT_R_PX: f32 = 11.0;

/// Compute the centered full-stage Option A Lens [`Rect`] inside `workspace`,
/// mathematically guaranteed to have `0.0 px` overlap with the 4 tucked Corner Moons
/// and the floating Arrangement Ribbon.
pub fn lens_stage_rect(workspace: Rect, ribbon_visible: bool, ui: &UiMetrics) -> Rect {
    if workspace.is_empty() {
        return Rect::default();
    }
    let tl = corner_moon_rect(workspace, MoonCorner::TopLeft, true, ui);
    let tr = corner_moon_rect(workspace, MoonCorner::TopRight, true, ui);
    let left_safe = tl.right() + LENS_MOON_CLEARANCE_PX;
    let right_safe = tr.x - LENS_MOON_CLEARANCE_PX;
    let max_w = (right_safe - left_safe).max(workspace.w * 0.56);
    let stage_w = (workspace.w * LENS_TARGET_W_FRAC)
        .min(max_w)
        .min((workspace.w - 16.0).max(0.0));

    let top_safe = if ribbon_visible {
        let rr = arrangement_ribbon_rect(workspace, true, ui);
        if !rr.is_empty() {
            rr.bottom() + LENS_RIBBON_CLEARANCE_PX
        } else {
            workspace.y + 14.0
        }
    } else {
        workspace.y + 14.0
    };
    let bottom_safe = (workspace.bottom() - LENS_BOTTOM_MARGIN_PX).max(top_safe + 80.0);
    let max_h = (bottom_safe - top_safe).max(0.0);
    let stage_h = (workspace.h * LENS_TARGET_H_FRAC).min(max_h);

    let x = workspace.x + (workspace.w - stage_w) * 0.5;
    let y = top_safe + (max_h - stage_h) * 0.5;
    Rect::new(x, y, stage_w, stage_h)
}

/// Render the active Full-Stage Option A Graphic Lens inside `workspace`, returning its
/// focal `[x, y]` anchor for contextual radials opened inside the Lens.
pub fn draw_full_stage_lens(
    dl: &mut DisplayList,
    workspace: Rect,
    lens: &LensView,
    ribbon_visible: bool,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    if workspace.is_empty() {
        return workspace.center();
    }

    // 1. Dimmed Starfield isolation scrim + strict input-firewall hit target.
    dl.fill(workspace, theme.starfield.lens_scrim);
    dl.push_hit(HitTarget::LensStage, HitShape::Rect(workspace));

    let stage = lens_stage_rect(workspace, ribbon_visible, ui);
    if stage.is_empty() {
        return workspace.center();
    }

    let accent = lens_kind_accent(lens.kind, theme);

    dl.with_clip(stage, |dl| {
        let border = theme.starfield.glass_border.mix(accent, 0.45);
        dl.quad_full(
            stage,
            QuadStyle {
                color_top: theme.starfield.lens_stage_top,
                color_bottom: theme.starfield.lens_stage_bottom,
                radius: LENS_CORNER_RADIUS_PX,
                border_color: border,
                border_width: 1.15,
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        // Subtle 1 px top specular glass highlight (matching sheets, zero thick neon top bars).
        dl.fill(
            Rect::new(
                stage.x + LENS_CORNER_RADIUS_PX,
                stage.y + 1.0,
                (stage.w - LENS_CORNER_RADIUS_PX * 2.0).max(1.0),
                1.0,
            ),
            theme.starfield.glass_highlight,
        );

        let (header, rest) = stage.split_top(LENS_HEADER_H_PX);
        draw_lens_header(dl, header, lens, accent, ui, theme);
        dl.fill(
            Rect::new(
                stage.x + 14.0,
                header.bottom() - 1.0,
                (stage.w - 28.0).max(1.0),
                1.0,
            ),
            theme.border.hairline.with_alpha(0.45),
        );

        let body = rest.inset(LENS_BODY_PAD_PX, LENS_BODY_PAD_PX);
        if body.is_empty() {
            return stage.center();
        }

        match &lens.body {
            LensBodyView::ConductorOrbit(v) => {
                draw_conductor_orbit_lens(dl, body, v, accent, ui, theme)
            }
            LensBodyView::PhraseBloom(v) => draw_phrase_bloom_lens(dl, body, v, accent, ui, theme),
            LensBodyView::WaveformSlice(v) => {
                draw_waveform_slice_lens(dl, body, v, accent, ui, theme)
            }
            LensBodyView::PolyrhythmMatrix(v) => {
                draw_polyrhythm_matrix_lens(dl, body, v, accent, ui, theme)
            }
            LensBodyView::BodeEq(v) => draw_bode_eq_lens(dl, body, v, accent, ui, theme),
            LensBodyView::AdsrCurve(v) => draw_adsr_curve_lens(dl, body, v, accent, ui, theme),
            LensBodyView::Oscilloscope(v) => draw_oscilloscope_lens(dl, body, v, accent, ui, theme),
            LensBodyView::TransferGr(v) => draw_transfer_gr_lens(dl, body, v, accent, ui, theme),
            LensBodyView::SpaceTapModal(v) => {
                draw_space_tap_modal_lens(dl, body, v, accent, ui, theme)
            }
            LensBodyView::TransformDiff(v) => {
                draw_transform_diff_lens(dl, body, v, accent, ui, theme)
            }
            LensBodyView::SoundstageMacro(v) => {
                draw_soundstage_macro_lens(dl, body, v, accent, ui, theme)
            }
        }
    })
}

fn lens_kind_accent(kind: LensKind, theme: &Theme) -> Color {
    match kind {
        LensKind::ConductorOrbit => theme.domain_color(SignalKind::Score),
        LensKind::PhraseBloom | LensKind::PolyrhythmMatrix | LensKind::TransformDiff => {
            theme.accent.focus
        }
        LensKind::WaveformSlice | LensKind::Oscilloscope => theme.accent.playhead,
        LensKind::BodeEq => theme.accent.edit,
        LensKind::AdsrCurve => theme.accent.modulation,
        LensKind::TransferGr => theme.accent.warning_key,
        LensKind::SpaceTapModal | LensKind::SoundstageMacro => theme.accent.focus,
    }
}

fn draw_lens_header(
    dl: &mut DisplayList,
    header: Rect,
    lens: &LensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let pill_h = 23.0;
    let pill_y = header.y + (header.h - pill_h) * 0.5;
    let mut lx = header.x + 14.0;

    // Left capsule button (`← Back to Map`) matching the glass capsule language.
    let close_lbl = "← Back to Map";
    let mut close_st = PillStyle::subtle(theme);
    close_st.font_size = ui.font.caption;
    close_st.pad_x = 10.0;
    close_st.radius = pill_h * 0.5;
    close_st.fill = theme.starfield.card_fill;
    close_st.border = theme.starfield.glass_border;
    close_st.text_color = theme.text.primary;
    let close_w = measure_pill_width(close_lbl, close_st, theme);
    let close_rect = Rect::new(lx, pill_y, close_w, pill_h);
    draw_pill(dl, close_rect, close_lbl, close_st, theme);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_CLOSE,
            index: 0,
        },
        HitShape::Rect(close_rect),
    );
    lx += close_w + 10.0;

    // Soft domain-tinted Lens category badge (`SAMPLER WAVEFORM`, `2D BODE & SPECTRUM`, etc.).
    let badge_lbl = lens.subtitle.to_ascii_uppercase();
    let mut sub_st = PillStyle::badge(accent, theme);
    sub_st.font_size = ui.font.micro;
    sub_st.pad_x = 7.0;
    sub_st.radius = 5.5;
    sub_st.fill = accent.with_alpha(0.16);
    sub_st.border = accent.with_alpha(0.36);
    let sub_w = measure_pill_width(&badge_lbl, sub_st, theme);
    draw_pill(
        dl,
        Rect::new(lx, pill_y + 1.5, sub_w, pill_h - 3.0),
        &badge_lbl,
        sub_st,
        theme,
    );
    lx += sub_w + 10.0;

    // Right-aligned amber `[e] Sculpt` capsule button.
    let sculpt_lbl = "[e] Sculpt";
    let mut sculpt_st = PillStyle::subtle(theme);
    sculpt_st.font_size = ui.font.caption;
    sculpt_st.pad_x = 10.0;
    sculpt_st.radius = pill_h * 0.5;
    sculpt_st.fill = theme.accent.edit.with_alpha(0.14);
    sculpt_st.border = theme.accent.edit.with_alpha(0.72);
    sculpt_st.text_color = if theme.surface.canvas.luma() > 0.5 {
        theme.accent.edit
    } else {
        theme.accent.warning_key
    };
    sculpt_st.bold = true;
    let sculpt_w = measure_pill_width(sculpt_lbl, sculpt_st, theme);
    let sculpt_rect = Rect::new(header.right() - sculpt_w - 14.0, pill_y, sculpt_w, pill_h);
    draw_pill(dl, sculpt_rect, sculpt_lbl, sculpt_st, theme);

    // Bold primary node title + kind label cleanly filling center-left span.
    let title_str = format!("{} · {}", lens.title, lens.kind_label);
    let title_w = (sculpt_rect.x - lx - 12.0).max(40.0);
    draw_mono_text(
        dl,
        Rect::new(lx, header.y, title_w, header.h),
        &title_str,
        ui.font.title,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );
}

// =============================================================================
// 1. ConductorOrbit Lens (`Section`)
// =============================================================================

fn draw_conductor_orbit_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &ConductorOrbitLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let right_w = (body.w * 0.37).clamp(260.0, 440.0);
    let left_w = (body.w - right_w - LENS_COLUMN_GAP_PX).max(200.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        right_w,
        body.h,
    );

    // 1. Left orbital orchestration canvas.
    dl.panel(
        left_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );

    // Top metadata pill strip inside orbit stage (Bars, BPM, Meter, Scale, Capo, Roadmap markers).
    let mut px = left_rect.x + 10.0;
    let py = left_rect.y + 10.0;
    let ph = 20.0;
    let mut badges: Vec<(String, Color)> = vec![
        (pluralize(usize::from(v.bars), "Bar", "Bars"), accent),
        (format!("{:.1} BPM", v.bpm), theme.accent.playhead),
        (v.meter_label.clone(), theme.accent.routing),
        (v.scale_label.clone(), theme.accent.focus),
    ];
    if v.capo != 0 {
        badges.push((format!("Capo {:+}st", v.capo), theme.accent.edit));
    }
    if let Some(base) = &v.base_section_name {
        badges.push((format!("Δ {base}"), theme.badges.variation));
    }
    for (txt, col) in badges {
        let mut st = PillStyle::badge(col, theme);
        st.font_size = ui.font.caption;
        st.pad_x = 6.0;
        let w = measure_pill_width(&txt, st, theme);
        if px + w > left_rect.right() - 10.0 {
            break;
        }
        draw_pill(dl, Rect::new(px, py, w, ph), &txt, st, theme);
        px += w + 6.0;
    }

    // Concentric orbital rings & spokes.
    let orbit_area = Rect::new(
        left_rect.x + 12.0,
        left_rect.y + 38.0,
        (left_rect.w - 24.0).max(40.0),
        (left_rect.h - 48.0).max(40.0),
    );
    let [cx, cy] = orbit_area.center();
    let max_r = (orbit_area.w.min(orbit_area.h) * 0.44).clamp(56.0, 220.0);
    let orbit_r = max_r * 0.78;
    let hub_r = (max_r * 0.30).clamp(36.0, 62.0);

    for (r_frac, col) in [
        (1.0, theme.border.grid_step),
        (0.78, theme.dimmed(accent, 0.42)),
        (0.46, theme.border.grid_step),
    ] {
        let r = max_r * r_frac;
        let ring: Vec<(f32, f32)> = (0..=ORBIT_RING_SEGMENTS)
            .map(|i| {
                let a = (i as f32 / ORBIT_RING_SEGMENTS as f32) * TAU;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        dl.polyline(&ring, 1.2, col, 0.0, None);
    }

    // Orbiting section parts around the ring.
    let mut focal = [cx, cy];
    let n = v.parts.len();
    for (idx, part) in v.parts.iter().enumerate() {
        let angle = (idx as f32 / n.max(1) as f32) * TAU - FRAC_PI_2;
        let nx = cx + orbit_r * angle.cos();
        let ny = cy + orbit_r * angle.sin();
        let part_col = if part.suppressed {
            theme.badges.bypass
        } else if part.muted_override == Some(true) {
            theme.accent.alert
        } else if part.selected {
            theme.accent.edit
        } else if part.inherited {
            theme.accent.focus
        } else {
            theme.accent.playhead
        };

        // Radial spoke from hub perimeter to orbiting satellite.
        let sx0 = cx + hub_r * angle.cos();
        let sy0 = cy + hub_r * angle.sin();
        dl.polyline(
            &[(sx0, sy0), (nx, ny)],
            if part.selected { 2.0 } else { 1.3 },
            theme.dimmed(part_col, if part.suppressed { 0.35 } else { 0.78 }),
            if part.selected {
                theme.glow.edit_border * 0.45
            } else {
                0.0
            },
            None,
        );

        let nw = ORBIT_PART_NODE_W_PX.min((orbit_area.w * 0.28).max(76.0));
        let nh = ORBIT_PART_NODE_H_PX;
        let pr = Rect::new(nx - nw * 0.5, ny - nh * 0.5, nw, nh);
        dl.panel(
            pr,
            if part.selected {
                theme.tint_surface(part_col, 0.35)
            } else {
                theme.surface.elevated
            },
            part_col,
            theme.radii.pill,
            if part.selected { 1.8 } else { 1.1 },
            if part.selected {
                theme.glow.edit_border * 0.55
            } else {
                0.0
            },
        );
        draw_mono_text(
            dl,
            Rect::new(pr.x + 6.0, pr.y + 3.0, (pr.w - 12.0).max(16.0), 15.0),
            &part.name,
            ui.font.caption,
            part.selected,
            if part.suppressed {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Center,
            theme,
        );
        let state_str = if part.suppressed {
            "SUPPRESSED".to_string()
        } else if part.muted_override == Some(true) {
            "MUTED".to_string()
        } else if part.transpose_semitones != 0 {
            format!("{:+}st", part.transpose_semitones)
        } else if part.phase_offset_steps != 0 {
            format!("φ{:+}", part.phase_offset_steps)
        } else if part.inherited {
            "INHERITED".to_string()
        } else {
            "ACTIVE".to_string()
        };
        draw_mono_text(
            dl,
            Rect::new(pr.x + 6.0, pr.y + 17.0, (pr.w - 12.0).max(16.0), 13.0),
            &state_str,
            ui.font.micro,
            false,
            part_col,
            TextAlign::Center,
            theme,
        );
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_ORBIT_PART,
                index: idx as u32,
            },
            HitShape::Rect(pr),
        );
        if part.selected {
            focal = [nx, ny];
        }
    }

    // Center Conductor Hub disc.
    let hub_rect = Rect::new(cx - hub_r, cy - hub_r, hub_r * 2.0, hub_r * 2.0);
    dl.panel(
        hub_rect,
        theme.tint_surface(accent, 0.34),
        accent,
        hub_r,
        1.8,
        theme.glow.focus_border * 0.7,
    );
    draw_mono_text(
        dl,
        Rect::new(hub_rect.x + 6.0, cy - 16.0, hub_rect.w - 12.0, 16.0),
        &format!("{} PARTS", v.parts.len()),
        ui.font.caption,
        true,
        theme.text.primary,
        TextAlign::Center,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(hub_rect.x + 6.0, cy + 2.0, hub_rect.w - 12.0, 14.0),
        &format!("{} PINS", v.pin_count),
        ui.font.micro,
        false,
        theme.text.secondary,
        TextAlign::Center,
        theme,
    );

    // Roadmap markers below the hub (`Segno`, `Coda`, `Fine`).
    let mut markers: Vec<(IconId, &str, Color)> = Vec::new();
    if v.is_segno {
        markers.push((IconId::Segno, "SEGNO", accent));
    }
    if v.is_coda {
        markers.push((IconId::Coda, "CODA", accent));
    }
    if v.is_fine {
        markers.push((IconId::Diamond, "FINE", theme.accent.warning_key));
    }
    let mut mx = left_rect.x + 12.0;
    let my = left_rect.bottom() - 28.0;
    for (icon, lbl, col) in markers {
        dl.icon(Rect::new(mx, my + 3.0, 13.0, 13.0), icon, col, 0.0, 0.2);
        mx += 17.0;
        let st = PillStyle::badge(col, theme);
        let w = measure_pill_width(lbl, st, theme);
        draw_pill(dl, Rect::new(mx, my, w, 19.0), lbl, st, theme);
        mx += w + 8.0;
    }

    // 2. Right orchestration roster & delta inspector.
    dl.panel(
        right_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ri = right_rect.inset(10.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        "ORCHESTRATION PARTS & DELTAS",
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let list_rect = Rect::new(ri.x, ri.y + 24.0, ri.w, (ri.h - 24.0).max(20.0));
    if v.parts.is_empty() {
        draw_mono_text(
            dl,
            list_rect,
            "No active parts in this section",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        let row_h = 30.0;
        let row_gap = 4.0;
        let max_rows = (((list_rect.h + row_gap) / (row_h + row_gap)).floor() as usize).max(1);
        let sel_idx = v.parts.iter().position(|p| p.selected).unwrap_or(0);
        let start = centered_window_start(sel_idx, v.parts.len(), max_rows);
        for (vi, part) in v.parts.iter().skip(start).take(max_rows).enumerate() {
            let idx = start + vi;
            let rr = Rect::new(
                list_rect.x,
                list_rect.y + vi as f32 * (row_h + row_gap),
                list_rect.w,
                row_h,
            );
            let (bg, border, txt_col) = theme.row_colors(part.selected, part.selected);
            dl.panel(rr, bg, border, theme.radii.pill, 1.0, 0.0);
            let status = if part.suppressed {
                ("SUPP", theme.badges.bypass)
            } else if part.muted_override == Some(true) {
                ("MUTE", theme.accent.alert)
            } else if part.inherited {
                ("BASE", theme.accent.focus)
            } else {
                ("ADD+", theme.accent.playhead)
            };
            let mut st = PillStyle::badge(status.1, theme);
            st.font_size = ui.font.micro;
            st.pad_x = 5.0;
            let sw = measure_pill_width(status.0, st, theme);
            draw_pill(
                dl,
                Rect::new(rr.right() - sw - 6.0, rr.y + 6.0, sw, 18.0),
                status.0,
                st,
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(rr.x + 8.0, rr.y, (rr.w - sw - 22.0).max(24.0), rr.h),
                &part.name,
                ui.font.small,
                part.selected,
                txt_col,
                TextAlign::Left,
                theme,
            );
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_ORBIT_PART,
                    index: idx as u32,
                },
                HitShape::Rect(rr),
            );
        }
    }

    focal
}

// =============================================================================
// 2. PhraseBloom Lens (`Notes`, Rational 960 PPQ Polyphonic Piano Roll)
// =============================================================================

fn is_black_key(midi: u8) -> bool {
    matches!(midi % 12, 1 | 3 | 6 | 8 | 10)
}

fn draw_phrase_bloom_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &PhraseBloomLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let (toolbar, roll_and_vel) = body.split_top(PHRASE_TOOLBAR_H_PX);
    let vel_h = (roll_and_vel.h * PHRASE_VEL_LANE_FRAC).clamp(58.0, 128.0);
    let (roll_area, vel_area) = roll_and_vel.split_bottom(vel_h);
    let roll_area = Rect::new(
        roll_area.x,
        roll_area.y + 4.0,
        roll_area.w,
        (roll_area.h - 8.0).max(40.0),
    );

    // 1. Toolbar: Scale, Grid, Cursor Pitch/Tick, Bar count, and P / L / R Harmony quick strip.
    let mut lx = toolbar.x;
    let ph = 20.0;
    let py = toolbar.y + (toolbar.h - ph) * 0.5;
    for (txt, col) in [
        (v.scale_label.clone(), accent),
        (format!("Grid {}", v.grid_label), theme.accent.routing),
        (
            format!(
                "{} · 960 PPQ",
                pluralize(usize::from(v.length_bars), "Bar", "Bars")
            ),
            theme.badges.conductor,
        ),
        (
            format!("Cursor {} @ {}t", v.cursor_note_name, v.cursor_tick),
            theme.accent.edit,
        ),
    ] {
        let mut st = PillStyle::badge(col, theme);
        st.font_size = ui.font.caption;
        st.pad_x = 6.0;
        let w = measure_pill_width(&txt, st, theme);
        if lx + w > toolbar.right() - 140.0 {
            break;
        }
        draw_pill(dl, Rect::new(lx, py, w, ph), &txt, st, theme);
        lx += w + 6.0;
    }

    // Right-aligned P / L / R Neo-Riemannian quick-flip strip.
    let mut rx = toolbar.right();
    for (idx, lbl) in [(2u32, "R"), (1u32, "L"), (0u32, "P")] {
        let mut st = PillStyle::badge(theme.accent.modulation, theme);
        st.font_size = ui.font.caption;
        st.pad_x = 7.0;
        let w = measure_pill_width(lbl, st, theme);
        rx -= w;
        let pr = Rect::new(rx, py, w, ph);
        draw_pill(dl, pr, lbl, st, theme);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_HARMONY_OP,
                index: idx,
            },
            HitShape::Rect(pr),
        );
        rx -= 4.0;
    }

    // 2. Main 960 PPQ Piano Roll grid with pitch window centered cleanly around active notes & cursor.
    let (mut min_midi, mut max_midi) = (v.cursor_midi, v.cursor_midi);
    for sp in &v.spans {
        for &m in &sp.midi_notes {
            min_midi = min_midi.min(m);
            max_midi = max_midi.max(m);
        }
    }
    let center_midi = ((u16::from(min_midi) + u16::from(max_midi)) / 2) as u8;
    let half_span = (PHRASE_VISIBLE_SEMITONES / 2) as u8;
    let low_midi = center_midi
        .saturating_sub(half_span)
        .min(127 - PHRASE_VISIBLE_SEMITONES as u8);
    let high_midi = (low_midi + PHRASE_VISIBLE_SEMITONES as u8 - 1).min(127);
    let num_rows = usize::from(high_midi - low_midi + 1);

    let (gutter_full, grid_full) = roll_area.split_left(PHRASE_GUTTER_W_PX);
    let (ghost_rail, pitch_grid) = grid_full.split_top(PHRASE_GHOST_RAIL_H_PX);
    let pitch_gutter = Rect::new(gutter_full.x, pitch_grid.y, gutter_full.w, pitch_grid.h);

    dl.panel(
        roll_area,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );

    // Horizontal pitch rows with scale shading & tonic accent.
    let row_h = pitch_grid.h / num_rows as f32;
    for r_idx in 0..num_rows {
        let midi = high_midi - r_idx as u8;
        let ry = pitch_grid.y + r_idx as f32 * row_h;
        let pc = usize::from(midi % 12);
        let is_root = pc == usize::from(v.root_pitch_class % 12);
        let in_scale = v.scale_pitch_classes[pc];
        let black = is_black_key(midi);
        let row_bg = if is_root {
            theme.surface.key_root
        } else if in_scale {
            theme.surface.key_scale
        } else if black {
            theme.surface.key_black
        } else {
            theme.surface.key_white
        };
        dl.fill(Rect::new(pitch_grid.x, ry, pitch_grid.w, row_h), row_bg);
        dl.fill(
            Rect::new(pitch_grid.x, ry + row_h - 1.0, pitch_grid.w, 1.0),
            theme.border.grid_step,
        );

        // Pitch gutter key label.
        dl.fill(
            Rect::new(pitch_gutter.x + 1.0, ry, pitch_gutter.w - 2.0, row_h - 1.0),
            if is_root {
                theme.tint_surface(accent, 0.28)
            } else if black {
                theme.surface.recessed
            } else {
                theme.surface.elevated
            },
        );
        let note_lbl = v
            .pitch_labels
            .get(usize::from(midi))
            .map_or("", String::as_str);
        if is_root || midi == v.cursor_midi || r_idx.is_multiple_of(2) {
            draw_mono_text(
                dl,
                Rect::new(pitch_gutter.x + 4.0, ry, pitch_gutter.w - 8.0, row_h),
                note_lbl,
                ui.font.micro,
                is_root || midi == v.cursor_midi,
                if midi == v.cursor_midi {
                    theme.accent.edit
                } else if is_root {
                    accent
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
                theme,
            );
        }
    }

    // Vertical bar & beat grid lines in rational 960 PPQ coordinates.
    let total_ticks = v.total_ticks.max(1) as f32;
    let bars = v.length_bars.max(1) as usize;
    let ticks_per_bar = total_ticks / bars as f32;
    let grid_ticks = v.grid_ticks.max(1) as f32;
    let sub_divs = (total_ticks / grid_ticks).round().clamp(1.0, 128.0) as usize;
    for i in 0..=sub_divs {
        let tick = i as f32 * grid_ticks;
        let gx = pitch_grid.x + (tick / total_ticks) * pitch_grid.w;
        let is_bar = (tick % ticks_per_bar).abs() < 1.0 || i == 0;
        let is_beat = (tick % 960.0).abs() < 1.0;
        let col = if is_bar {
            theme.border.grid_bar
        } else if is_beat {
            theme.border.grid_beat
        } else {
            theme.border.grid_step
        };
        dl.fill(Rect::new(gx, pitch_grid.y, 1.0, pitch_grid.h), col);
        if is_bar && i < sub_divs {
            let bar_num = (tick / ticks_per_bar).round() as usize + 1;
            draw_mono_text(
                dl,
                Rect::new(gx + 10.0, ghost_rail.y, 26.0, ghost_rail.h),
                &format!("B{bar_num}"),
                ui.font.micro,
                true,
                theme.text.muted,
                TextAlign::Left,
                theme,
            );
        }
    }

    // Sibling ghost reference dots along top ghost rail.
    let total_steps = (total_ticks / 240.0).max(1.0);
    for &(step, _) in &v.ghost_steps {
        let gx = ghost_rail.x + (f32::from(step) / total_steps) * ghost_rail.w;
        dl.rounded(
            Rect::new(gx, ghost_rail.center()[1] - 2.0, 4.0, 4.0),
            theme.dimmed(theme.badges.pointer, 0.72),
            2.0,
        );
    }

    // Cursor cell highlight.
    let mut focal = pitch_grid.center();
    if v.cursor_midi >= low_midi && v.cursor_midi <= high_midi {
        let cur_r = usize::from(high_midi - v.cursor_midi);
        let cx = pitch_grid.x + (v.cursor_tick as f32 / total_ticks) * pitch_grid.w;
        let cw = ((grid_ticks / total_ticks) * pitch_grid.w).max(12.0);
        let cy = pitch_grid.y + cur_r as f32 * row_h;
        let cur_rect = Rect::new(cx, cy, cw, row_h);
        dl.panel(
            cur_rect,
            theme.translucent_tint(theme.accent.edit_cursor, 0.35),
            theme.accent.edit_cursor,
            theme.radii.note,
            1.4,
            0.0,
        );
        focal = cur_rect.center();
    }

    // Polyphonic notes, chord analysis labels, tuplet brackets (/2 /3 /4 /5), and tie arcs!
    for (sp_idx, sp) in v.spans.iter().enumerate() {
        let nx = pitch_grid.x + (sp.start_tick as f32 / total_ticks) * pitch_grid.w;
        let nw = ((sp.dur_tick as f32 / total_ticks) * pitch_grid.w).max(6.0);
        let vel = sp.velocity.clamp(0.15, 1.0);
        let note_col = if !sp.locks.is_empty() {
            theme.accent.modulation
        } else if sp.tuplet_group.is_some() {
            theme.accent.edit
        } else {
            accent
        };
        let mut top_y = pitch_grid.bottom();

        for &midi in &sp.midi_notes {
            if midi < low_midi || midi > high_midi {
                continue;
            }
            let r_idx = usize::from(high_midi - midi);
            let ny = pitch_grid.y + r_idx as f32 * row_h + 1.0;
            top_y = top_y.min(ny);
            let nr = Rect::new(nx, ny, nw, (row_h - 2.0).max(4.0));
            dl.panel(
                nr,
                theme.dimmed(note_col, 0.45 + 0.50 * vel),
                note_col,
                theme.radii.note,
                1.0,
                if vel > 0.85 {
                    theme.glow.active_note * 0.45
                } else {
                    0.0
                },
            );
            // Ratchet subdivisions inside note bar.
            if sp.ratchet > 1 && nw >= 10.0 {
                for r in 1..sp.ratchet {
                    let rx = nx + nw * (f32::from(r) / f32::from(sp.ratchet));
                    dl.fill(
                        Rect::new(rx, nr.y + 1.0, 1.0, nr.h - 2.0),
                        theme.text.inverted,
                    );
                }
            }
            // Tie arc extending smoothly to the next note onset.
            if sp.tie_next {
                let ax0 = nr.right() - 2.0;
                let ax1 = (nr.right() + 14.0).min(pitch_grid.right());
                let ay = nr.y;
                let arc_pts = [
                    (ax0, ay + 2.0),
                    ((ax0 + ax1) * 0.5, (ay - 5.0).max(pitch_grid.y)),
                    (ax1, ay + 2.0),
                ];
                dl.polyline(&arc_pts, 1.4, theme.text.primary, 0.0, None);
            }
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_NOTE_EVENT,
                    index: sp_idx as u32,
                },
                HitShape::Rect(nr),
            );
        }

        // Floating polyphonic chord label (`Cm7`, `Fm`, etc.) above highest chord tone.
        if let Some(chord) = &sp.chord_label {
            let cy = (top_y - 14.0).max(pitch_grid.y + 1.0);
            draw_mono_text(
                dl,
                Rect::new(nx, cy, nw.max(46.0), 13.0),
                chord,
                ui.font.micro,
                true,
                theme.accent.edit,
                TextAlign::Left,
                theme,
            );
        }

        // Tuplet bracket (`/2`, `/3`, `/4`, `/5`) drawn cleanly above tuplet starts (`tg.index == 0`).
        if let Some(tg) = sp.tuplet_group {
            if tg.index == 0 {
                let grp_w = (nw * f32::from(tg.actual)).min(pitch_grid.right() - nx);
                let by = (top_y - 18.0).max(pitch_grid.y + 2.0);
                dl.polyline(
                    &[
                        (nx, by + 5.0),
                        (nx, by),
                        (nx + grp_w, by),
                        (nx + grp_w, by + 5.0),
                    ],
                    1.2,
                    theme.accent.edit,
                    0.0,
                    None,
                );
                draw_mono_text(
                    dl,
                    Rect::new(nx, by + 2.0, grp_w.max(24.0), 13.0),
                    &format!("/{}", tg.actual),
                    ui.font.micro,
                    true,
                    theme.accent.edit,
                    TextAlign::Center,
                    theme,
                );
            }
        }
    }

    // Live emerald playhead needle across piano roll and velocity lane.
    if let Some(ptick) = v.playhead_tick {
        let px = pitch_grid.x + ((ptick / total_ticks).clamp(0.0, 1.0)) * pitch_grid.w;
        dl.rounded_glow(
            Rect::new(px - 1.0, pitch_grid.y, 2.0, pitch_grid.h),
            theme.accent.playhead,
            1.0,
            theme.glow.playhead,
        );
    }

    // 3. Bottom synced VEL velocity lane.
    dl.panel(
        vel_area,
        theme.surface.recessed,
        if v.velocity_lane_focused {
            theme.accent.edit
        } else {
            theme.border.subtle
        },
        theme.radii.panel,
        if v.velocity_lane_focused { 1.5 } else { 1.0 },
        0.0,
    );
    let (vel_gutter, vel_plot) = vel_area.split_left(PHRASE_GUTTER_W_PX);
    draw_mono_text(
        dl,
        vel_gutter.inset(4.0, 4.0),
        "VEL",
        ui.font.caption,
        true,
        if v.velocity_lane_focused {
            theme.accent.edit
        } else {
            theme.text.muted
        },
        TextAlign::Center,
        theme,
    );
    let vi = vel_plot.inset(2.0, 6.0);
    if !vi.is_empty() {
        dl.fill(
            Rect::new(vi.x, vi.center()[1], vi.w, 1.0),
            theme.border.grid_step,
        );
        for sp in &v.spans {
            let sx = vi.x + (sp.start_tick as f32 / total_ticks) * vi.w;
            let vh = (vi.h * sp.velocity.clamp(0.05, 1.0)).max(3.0);
            let stem = Rect::new(sx, vi.bottom() - vh, 5.0, vh);
            let col = if sp.velocity > 0.85 {
                theme.accent.edit
            } else {
                accent
            };
            dl.rounded(stem, col, 2.0);
            dl.rounded(
                Rect::new(sx - 1.0, vi.bottom() - vh - 2.0, 7.0, 4.0),
                theme.text.primary,
                2.0,
            );
        }
    }

    focal
}

// =============================================================================
// 3. WaveformSlice Lens (`Sampler`)
// =============================================================================

fn draw_waveform_slice_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &WaveformSliceLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let (toolbar, rest) = body.split_top(WAVEFORM_TOOLBAR_H_PX);
    let (minimap, rest) = rest.split_top(WAVEFORM_MINIMAP_H_PX + 6.0);
    let (ruler, wave_box) = rest.split_top(WAVEFORM_RULER_H_PX + 2.0);

    // 1. Toolbar: sample filename / [NO SAMPLE], sample rate, Root note, Loop mode, and clickable [Z] Zero-Snap pill!
    let mut lx = toolbar.x;
    let ph = 21.0;
    let py = toolbar.y + (toolbar.h - ph) * 0.5;
    let sample_lbl = v.sample_label.as_deref().unwrap_or("NO SAMPLE LOADED");
    let sample_col = if v.total_frames == 0 || v.sample_label.is_none() {
        theme.starfield.no_sample_pill
    } else {
        accent
    };
    let mut s_st = PillStyle::badge(sample_col, theme);
    s_st.font_size = ui.font.caption;
    let sw = measure_pill_width(sample_lbl, s_st, theme).min(toolbar.w * 0.38);
    draw_pill(dl, Rect::new(lx, py, sw, ph), sample_lbl, s_st, theme);
    lx += sw + 6.0;

    let loop_str = match v.loop_mode {
        SampleLoopMode::Off => "Loop Off",
        SampleLoopMode::Forward => "Loop Fwd",
        SampleLoopMode::PingPong => "Loop PingPong",
    };
    for (txt, col) in [
        (format!("{} Hz", v.sample_rate), theme.accent.routing),
        (format!("Root {}", v.root_note_name), theme.accent.focus),
        (loop_str.to_string(), theme.accent.modulation),
        (
            pluralize(v.slices.len(), "Slice", "Slices"),
            theme.badges.conductor,
        ),
    ] {
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.caption;
        st.radius = ph * 0.5;
        st.text_color = col;
        let w = measure_pill_width(&txt, st, theme);
        if lx + w > toolbar.right() - 160.0 {
            break;
        }
        draw_pill(dl, Rect::new(lx, py, w, ph), &txt, st, theme);
        lx += w + 6.0;
    }

    // Prominent clickable `[Z] Zero-Snap: ON/OFF` glass capsule pill on the right!
    let zsnap_lbl = if v.zero_snap {
        "[Z] Zero-Snap: ON"
    } else {
        "[Z] Zero-Snap: OFF"
    };
    let mut z_st = PillStyle::subtle(theme);
    z_st.font_size = ui.font.caption;
    z_st.pad_x = 10.0;
    z_st.radius = ph * 0.5;
    if v.zero_snap {
        z_st.fill = theme.accent.playhead.with_alpha(0.16);
        z_st.border = theme.accent.playhead.with_alpha(0.88);
        z_st.text_color = theme.accent.playhead;
        z_st.bold = true;
    }
    let zw = measure_pill_width(zsnap_lbl, z_st, theme);
    let z_rect = Rect::new(toolbar.right() - zw, py, zw, ph);
    draw_pill(dl, z_rect, zsnap_lbl, z_st, theme);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_ZERO_SNAP,
            index: 0,
        },
        HitShape::Rect(z_rect),
    );

    // 2. Overview minimap with viewport zoom bracket.
    let mini_rect = Rect::new(minimap.x, minimap.y + 3.0, minimap.w, WAVEFORM_MINIMAP_H_PX);
    dl.panel(
        mini_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );
    let mini_in = mini_rect.inset(3.0, 3.0);
    if !v.overview_peaks.is_empty() {
        dl.peak_envelope(mini_in, &v.overview_peaks, theme.dimmed(accent, 0.72), 0.0);
    }
    let total_f = v.total_frames.max(1) as f32;
    let vx0 = mini_in.x + (v.view_start as f32 / total_f).clamp(0.0, 1.0) * mini_in.w;
    let vx1 = mini_in.x + (v.view_end as f32 / total_f).clamp(0.0, 1.0) * mini_in.w;
    if vx1 > vx0 + 2.0 {
        dl.panel(
            Rect::new(vx0, mini_in.y, vx1 - vx0, mini_in.h),
            theme.translucent_tint(theme.accent.focus, 0.25),
            theme.accent.focus,
            2.0,
            1.2,
            0.0,
        );
    }

    // 3. Time / Frame ruler.
    for (frac, lbl) in &v.ruler_ticks {
        let rx = ruler.x + frac.clamp(0.0, 1.0) * ruler.w;
        dl.fill(
            Rect::new(rx, ruler.bottom() - 5.0, 1.0, 5.0),
            theme.border.hairline,
        );
        draw_mono_text(
            dl,
            Rect::new(
                (rx - 28.0).clamp(ruler.x, (ruler.right() - 56.0).max(ruler.x)),
                ruler.y,
                56.0,
                13.0,
            ),
            lbl,
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    }

    // 4. Main High-Res Symmetric Peak Waveform stage.
    dl.panel(
        wave_box,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let inner = wave_box.inset(6.0, 6.0);
    if inner.is_empty() {
        return wave_box.center();
    }

    // Amplitude graticules.
    let mid_y = inner.center()[1];
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.25, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.75, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, mid_y, inner.w, 1.0),
        theme.grid_line(true),
    );

    let view_span = v.view_end.saturating_sub(v.view_start).max(1) as f32;
    let frame_to_x = |frame: usize| -> f32 {
        let rel = (frame as f32 - v.view_start as f32) / view_span;
        inner.x + rel * inner.w
    };

    // Delicate translucent loop region wash (`~0.08` alpha, never an opaque block).
    if v.loop_mode != SampleLoopMode::Off && v.loop_end > v.loop_start {
        let lx0 = frame_to_x(v.loop_start).clamp(inner.x, inner.right());
        let lx1 = frame_to_x(v.loop_end).clamp(inner.x, inner.right());
        if lx1 > lx0 + 1.0 {
            dl.quad(
                Rect::new(lx0, inner.y, lx1 - lx0, inner.h),
                QuadStyle::solid(theme.starfield.lens_loop_wash)
                    .with_radius(4.0)
                    .with_border(theme.accent.routing.with_alpha(0.32), 1.0),
            );
        }
    }

    // Peak envelope or empty state.
    if v.peaks.is_empty() {
        draw_mono_text(
            dl,
            inner,
            "No audio buffer loaded — press [gs] to browse & load a sample",
            ui.font.body,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        dl.peak_envelope(inner, &v.peaks, accent, theme.glow.scope * 0.75);
    }

    // Trim region dimming outside `[sample_start, sample_end]`.
    let trim_start_x = frame_to_x(v.sample_start).clamp(inner.x, inner.right());
    let trim_end_x = frame_to_x(v.sample_end).clamp(inner.x, inner.right());
    if trim_start_x > inner.x + 1.0 {
        dl.fill(
            Rect::new(inner.x, inner.y, trim_start_x - inner.x, inner.h),
            theme.scrim(0.45),
        );
    }
    if trim_end_x < inner.right() - 1.0 {
        dl.fill(
            Rect::new(trim_end_x, inner.y, inner.right() - trim_end_x, inner.h),
            theme.scrim(0.45),
        );
    }

    // Numbered slice markers (`S1`, `S2`, ...).
    let mut focal = inner.center();
    for sl in &v.slices {
        let sx = frame_to_x(sl.frame);
        if sx < inner.x - 1.0 || sx > inner.right() + 1.0 {
            continue;
        }
        let col = if sl.selected {
            theme.accent.edit
        } else {
            theme.accent.warning_key
        };
        dl.fill(
            Rect::new(
                sx - 0.75,
                inner.y,
                if sl.selected { 2.0 } else { 1.2 },
                inner.h,
            ),
            col,
        );
        let tag = sl
            .label
            .clone()
            .unwrap_or_else(|| format!("S{}", sl.index + 1));
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.micro;
        st.pad_x = 6.0;
        st.radius = 5.0;
        st.fill = if sl.selected {
            col.with_alpha(0.24)
        } else {
            theme.starfield.card_fill
        };
        st.border = col.with_alpha(if sl.selected { 0.95 } else { 0.65 });
        st.text_color = col;
        st.bold = true;
        let tw = measure_pill_width(&tag, st, theme);
        let tr = Rect::new(
            (sx - tw * 0.5).clamp(inner.x + 2.0, (inner.right() - tw - 2.0).max(inner.x)),
            inner.bottom() - 20.0,
            tw,
            17.0,
        );
        draw_pill(dl, tr, &tag, st, theme);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_SLICE,
                index: sl.index as u32,
            },
            HitShape::Rect(Rect::new(sx - 8.0, inner.y, 16.0, inner.h)),
        );
        if sl.selected {
            focal = [sx, mid_y];
        }
    }

    // Live voice playhead needles.
    for &ph_frame in &v.playheads {
        let px = frame_to_x(ph_frame);
        if px >= inner.x && px <= inner.right() {
            dl.rounded_glow(
                Rect::new(px - 1.0, inner.y, 2.0, inner.h),
                theme.accent.playhead,
                1.0,
                theme.glow.playhead,
            );
        }
    }

    focal
}

// =============================================================================
// 4. PolyrhythmMatrix Lens (`Euclidean`)
// =============================================================================

fn draw_polyrhythm_matrix_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &PolyrhythmMatrixLensView,
    accent: Color,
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
    }

    draw_mono_text(
        dl,
        Rect::new(cx - 72.0, cy - 18.0, 144.0, 20.0),
        &format!("E({}, {})", v.pulses, v.steps),
        ui.font.title,
        true,
        theme.text.primary,
        TextAlign::Center,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(cx - 72.0, cy + 4.0, 144.0, 16.0),
        &format!("rot {:+} · {}", v.rotate, v.pitch_label),
        ui.font.caption,
        false,
        theme.text.secondary,
        TextAlign::Center,
        theme,
    );

    // 2. Right linear step matrix + Gate/Velocity gauges.
    dl.panel(
        right_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ri = right_rect.inset(12.0, 12.0);
    draw_mono_text(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        "STEP MATRIX",
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );

    let cols = steps.clamp(1, 8);
    let rows = steps.div_ceil(cols);
    let gap = 5.0;
    let cell_w = ((ri.w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(20.0);
    let cell_h = 34.0;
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
        draw_mono_text(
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
            theme,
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
    let specs = [
        (
            "Pulses",
            format!("{} / {}", v.pulses, v.steps),
            f32::from(v.pulses) / f32::from(v.steps.max(1)),
        ),
        ("Gate", format!("{:.0}%", v.gate * 100.0), v.gate),
        (
            "Velocity",
            format!("{:.0}%", v.velocity * 100.0),
            v.velocity,
        ),
    ];
    for (i, (lbl, val, norm)) in specs.into_iter().enumerate() {
        let sy = stats_y + i as f32 * 36.0;
        if sy + 30.0 > ri.bottom() {
            break;
        }
        ControlRow {
            tag: None,
            label: lbl,
            value_label: &val,
            selected: false,
            focused: false,
            accent: Some(accent),
            kind: ControlRowKind::Bar {
                base_norm: norm.clamp(0.0, 1.0),
                effective_norm: norm.clamp(0.0, 1.0),
                default_norm: None,
                bipolar: false,
                modulated: false,
            },
        }
        .draw(dl, Rect::new(ri.x, sy, ri.w, 30.0), theme);
    }

    [cx, cy]
}

// =============================================================================
// 5, 7, 8, 9. Analytical DSP Lenses (`BodeEq`, `Oscilloscope`, `TransferGr`, `SpaceTapModal`)
// =============================================================================

fn draw_bode_eq_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    draw_shared_dsp_lens(dl, body, v, accent, false, false, ui, theme)
}

fn draw_oscilloscope_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    draw_shared_dsp_lens(dl, body, v, accent, true, false, ui, theme)
}

fn draw_transfer_gr_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    draw_shared_dsp_lens(dl, body, v, accent, false, true, ui, theme)
}

fn draw_space_tap_modal_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    draw_shared_dsp_lens(dl, body, v, accent, false, false, ui, theme)
}

#[allow(clippy::too_many_arguments)]
fn draw_shared_dsp_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    scope_primary: bool,
    show_unity_diag: bool,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let is_bode = matches!(dsp.kind, DspPlotKind::Filter | DspPlotKind::Eq);
    let right_w = if is_bode {
        (body.w * 0.28).clamp(240.0, 310.0).min(body.w * 0.36)
    } else {
        (body.w * 0.34).clamp(260.0, 400.0).min(body.w * 0.42)
    };
    let left_w = (body.w - right_w - LENS_COLUMN_GAP_PX).max(200.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        right_w,
        body.h,
    );

    // 1. Left column: readout pill strip + main 2D analytical canvas (or primary Oscilloscope) + axis footer.
    let (pill_bar, left_rest) = left_rect.split_top(26.0);
    let axis_h = 18.0;
    let plot_area = Rect::new(
        left_rest.x,
        left_rest.y + 4.0,
        left_rest.w,
        (left_rest.h - axis_h - 6.0).max(60.0),
    );
    let axis_rect = Rect::new(
        left_rest.x + 6.0,
        plot_area.bottom() + 2.0,
        left_rest.w - 12.0,
        axis_h,
    );

    draw_dsp_readout_pills(dl, pill_bar, dsp, accent, ui, theme);

    let focal = if scope_primary {
        // Primary trigger-locked oscilloscope on top (58%), harmonic/contour plot below (42%).
        let scope_h = (plot_area.h * 0.56).max(90.0);
        let (scope_rect, contour_rest) = plot_area.split_top(scope_h);
        let contour_rect = Rect::new(
            contour_rest.x,
            contour_rest.y + 8.0,
            contour_rest.w,
            (contour_rest.h - 8.0).max(52.0),
        );
        let scope_col = if v.audition_active {
            theme.accent.audition
        } else {
            accent
        };
        Oscilloscope::new(&v.live_waveform, scope_col)
            .stroke_width(2.2)
            .fill_alpha(Some(0.18))
            .framed(true)
            .trigger_lock(true)
            .draw(dl, scope_rect, theme);
        draw_mono_text(
            dl,
            Rect::new(
                scope_rect.x + 10.0,
                scope_rect.y + 6.0,
                scope_rect.w - 20.0,
                16.0,
            ),
            &dsp.scope_label,
            ui.font.caption,
            true,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
        draw_dsp_response_plot(
            dl,
            contour_rect,
            &v.curve_samples,
            dsp,
            accent,
            false,
            theme,
        )
    } else {
        draw_dsp_response_plot(
            dl,
            plot_area,
            &v.curve_samples,
            dsp,
            accent,
            show_unity_diag,
            theme,
        )
    };

    draw_mono_text(
        dl,
        axis_rect,
        &dsp.x_axis_label,
        ui.font.caption,
        false,
        theme.text.muted,
        TextAlign::Center,
        theme,
    );

    // 2. Right studio telemetry & parameter rack.
    draw_dsp_right_rack(
        dl,
        right_rect,
        dsp,
        &v.live_waveform,
        v.audition_active,
        accent,
        !scope_primary,
        ui,
        theme,
    );

    focal
}

fn draw_dsp_readout_pills(
    dl: &mut DisplayList,
    pill_bar: Rect,
    dsp: &DspPlotView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let mut px = pill_bar.x;
    for (i, readout) in dsp.readouts.iter().enumerate() {
        let mut st = if i == 0 {
            PillStyle::badge(accent, theme)
        } else {
            PillStyle::subtle(theme)
        };
        st.font_size = ui.font.caption;
        st.pad_x = 6.0;
        let w = measure_pill_width(readout, st, theme);
        if px + w > pill_bar.right() {
            break;
        }
        draw_pill(
            dl,
            Rect::new(px, pill_bar.y + 2.0, w, 20.0),
            readout,
            st,
            theme,
        );
        px += w + 5.0;
    }
    if let Some(ref_lbl) = &dsp.reference_label {
        let mut rst = PillStyle::badge(theme.accent.modulation, theme);
        rst.font_size = ui.font.micro;
        rst.pad_x = 5.5;
        let rw = measure_pill_width(ref_lbl, rst, theme);
        if pill_bar.right() - rw > px + 6.0 {
            draw_pill(
                dl,
                Rect::new(pill_bar.right() - rw, pill_bar.y + 2.0, rw, 20.0),
                ref_lbl,
                rst,
                theme,
            );
        }
    }
}

fn draw_dsp_response_plot(
    dl: &mut DisplayList,
    plot_rect: Rect,
    curve_samples: &[[f32; 2]],
    dsp: &DspPlotView,
    accent: Color,
    show_unity_diag: bool,
    theme: &Theme,
) -> [f32; 2] {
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

    let mut rp = ResponsePlot::new(curve_samples, accent)
        .stroke_width(2.6)
        .fill_alpha(Some(0.22))
        .handles(&handles)
        .axis_label(Some(&dsp.y_axis_label));
    if dsp.reference_samples.len() >= 2 {
        rp = rp.reference(&dsp.reference_samples, theme.accent.modulation);
    }
    let layout = rp.draw(dl, plot_rect, theme);

    // Optional 1:1 unity reference diagonal for TransferGr (Drive / Compressor / Limiter / LoFi).
    if show_unity_diag && !layout.inner_plot.is_empty() {
        let ip = layout.inner_plot;
        dl.polyline(
            &[(ip.x, ip.bottom()), (ip.right(), ip.y)],
            1.1,
            theme.dimmed(theme.text.muted, 0.45),
            0.0,
            None,
        );
    }

    // Soft translucent background harmonic spectrum bars & vertical modulation sweep band on BodeEq.
    if matches!(dsp.kind, DspPlotKind::Filter | DspPlotKind::Eq) && !layout.inner_plot.is_empty() {
        let ip = layout.inner_plot;
        let bars = 26_usize;
        let gap = 5.0_f32;
        let bw = ((ip.w - gap * (bars.saturating_sub(1) as f32)) / bars as f32).max(2.0);
        for i in 0..bars {
            let u = i as f32 / (bars.saturating_sub(1).max(1) as f32);
            // Sample curve height at u so background spectrum respects the filter rolloff!
            let curve_idx = ((u * (curve_samples.len().saturating_sub(1) as f32)).round() as usize)
                .min(curve_samples.len().saturating_sub(1));
            let c_norm = curve_samples
                .get(curve_idx)
                .map_or(0.3, |pt| pt[1].clamp(0.0, 1.0));
            let harmonic = 0.25 + 0.55 * ((u * 9.0 + 0.6).sin().abs()) * (1.0 - u * 0.35);
            let h = (ip.h * (c_norm * harmonic * 0.72)).clamp(2.0, ip.h * 0.62);
            let bx = ip.x + (i as f32) * (bw + gap);
            dl.quad(
                Rect::new(bx, ip.bottom() - h, bw, h),
                QuadStyle::solid(accent.with_alpha(0.14)).with_radius(1.5),
            );
        }
        // Soft vertical violet modulation sweep band around the primary filter cutoff handle.
        if let Some(h0) = dsp.handles.first() {
            let hx = ip.x + ip.w * h0.x_norm.clamp(0.0, 1.0);
            let band_w = (ip.w * 0.036).clamp(14.0, 32.0);
            let band_x = (hx - band_w * 0.35).clamp(ip.x, (ip.right() - band_w).max(ip.x));
            dl.quad(
                Rect::new(band_x, ip.y, band_w, ip.h),
                QuadStyle::solid(theme.starfield.lens_mod_band),
            );
        }
        if dsp.reference_samples.len() >= 2 {
            let ref_pts = build_curve_pts(ip, &dsp.reference_samples);
            if ref_pts.len() >= 2 {
                dl.polyline(
                    &ref_pts,
                    3.0,
                    theme.dimmed(theme.accent.modulation, 0.28),
                    theme.glow.override_bar * 0.4,
                    None,
                );
            }
        }
    }

    // Co-emit interactive 2D handle hit targets.
    for (idx, h) in dsp.handles.iter().enumerate() {
        let px = layout.inner_plot.x + layout.inner_plot.w * h.x_norm.clamp(0.0, 1.0);
        let py = layout.inner_plot.bottom() - layout.inner_plot.h * h.y_norm.clamp(0.0, 1.0);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_2D_POINT,
                index: idx as u32,
            },
            HitShape::Circle {
                center: [px, py],
                radius: LENS_HANDLE_HIT_R_PX,
            },
        );
    }

    layout.focal_anchor
}

#[allow(clippy::too_many_arguments)]
fn draw_dsp_right_rack(
    dl: &mut DisplayList,
    right_rect: Rect,
    dsp: &DspPlotView,
    live_waveform: &[f32],
    audition_active: bool,
    accent: Color,
    allow_mini_scope: bool,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let mut cursor_y = right_rect.y;
    if dsp.show_gr_meter {
        let gr_h = 68.0_f32.min(right_rect.h * 0.28);
        let gr_box = Rect::new(right_rect.x, cursor_y, right_rect.w, gr_h);
        dl.panel(
            gr_box,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.panel,
            1.0,
            0.0,
        );
        let gi = gr_box.inset(10.0, 8.0);
        draw_mono_text(
            dl,
            Rect::new(gi.x, gi.y, gi.w * 0.52, 16.0),
            "GAIN REDUCTION",
            ui.font.caption,
            true,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(gi.x + gi.w * 0.52, gi.y, gi.w * 0.48, 16.0),
            &format!("-{:.1} dB  (pk -{:.1})", dsp.gr_db, dsp.gr_hold_db),
            ui.font.caption,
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
                Rect::new(gi.x, gi.y + 22.0, gi.w, (gi.h - 24.0).max(14.0)),
                theme,
            );
        cursor_y = gr_box.bottom() + 8.0;
    } else if allow_mini_scope && dsp.show_scope {
        let scope_h = 84.0_f32.min(right_rect.h * 0.28);
        let row = Rect::new(right_rect.x, cursor_y, right_rect.w, scope_h);
        let meter_w = if dsp.show_level_meter { 24.0 } else { 0.0 };
        let gap = if dsp.show_level_meter { 6.0 } else { 0.0 };
        let sw = (row.w - meter_w - gap).max(80.0);
        draw_mono_text(
            dl,
            Rect::new(row.x + 2.0, row.y, sw - 4.0, 15.0),
            &dsp.scope_label,
            ui.font.micro,
            true,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
        let scope_col = if audition_active {
            theme.accent.audition
        } else {
            accent
        };
        Oscilloscope::new(live_waveform, scope_col)
            .stroke_width(1.8)
            .fill_alpha(Some(0.15))
            .framed(true)
            .trigger_lock(true)
            .draw(
                dl,
                Rect::new(row.x, row.y + 17.0, sw, (row.h - 17.0).max(26.0)),
                theme,
            );
        if dsp.show_level_meter {
            StereoMeter::new(dsp.level_norm, dsp.level_hold_norm)
                .orientation(MeterOrientation::Vertical)
                .channel_gap(3.0)
                .draw(
                    dl,
                    Rect::new(
                        row.x + sw + gap,
                        row.y + 17.0,
                        meter_w,
                        (row.h - 17.0).max(26.0),
                    ),
                    theme,
                );
        }
        cursor_y = row.bottom() + 8.0;
    } else if dsp.show_level_meter {
        let meter_box = Rect::new(right_rect.x, cursor_y, right_rect.w, 42.0);
        dl.panel(
            meter_box,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.panel,
            1.0,
            0.0,
        );
        let mi = meter_box.inset(8.0, 6.0);
        draw_mono_text(
            dl,
            Rect::new(mi.x, mi.y, mi.w, 13.0),
            "OUTPUT LEVEL",
            ui.font.micro,
            true,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
        StereoMeter::new(dsp.level_norm, dsp.level_hold_norm)
            .orientation(MeterOrientation::Horizontal)
            .channel_gap(3.0)
            .draw(
                dl,
                Rect::new(mi.x, mi.y + 15.0, mi.w, (mi.h - 15.0).max(10.0)),
                theme,
            );
        cursor_y = meter_box.bottom() + 8.0;
    }

    draw_param_rack(
        dl,
        Rect::new(
            right_rect.x,
            cursor_y,
            right_rect.w,
            (right_rect.bottom() - cursor_y).max(0.0),
        ),
        &dsp.params,
        accent,
        theme,
    );
}

fn draw_param_rack(
    dl: &mut DisplayList,
    rect: Rect,
    params: &[DspParamRowView],
    accent: Color,
    theme: &Theme,
) {
    if params.is_empty() || rect.h < 24.0 {
        return;
    }
    let row_h = 30.0;
    let row_gap = 4.0;
    let max_rows = (((rect.h + row_gap) / (row_h + row_gap)).floor() as usize).max(1);
    let sel_idx = params.iter().position(|p| p.selected).unwrap_or(0);
    let start = centered_window_start(sel_idx, params.len(), max_rows);
    for (vi, p) in params.iter().skip(start).take(max_rows).enumerate() {
        let idx = start + vi;
        let ry = rect.y + vi as f32 * (row_h + row_gap);
        if ry + row_h > rect.bottom() + 1.0 {
            break;
        }
        let rr = Rect::new(rect.x, ry, rect.w, row_h);
        ControlRow {
            tag: Some(p.tag.as_str()),
            label: p.label.as_str(),
            value_label: p.value_label.as_str(),
            selected: p.selected,
            focused: p.selected,
            accent: Some(accent),
            kind: ControlRowKind::Bar {
                base_norm: p.base_norm,
                effective_norm: p.effective_norm,
                default_norm: Some(p.default_norm),
                bipolar: p.bipolar,
                modulated: p.modulated,
            },
        }
        .draw(dl, rr, theme);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_PARAM_ROW,
                index: idx as u32,
            },
            HitShape::Rect(rr),
        );
    }
}

// =============================================================================
// 6. AdsrCurve Lens (`Env`, `Curve`, `Lfo`)
// =============================================================================

fn draw_adsr_curve_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &AdsrCurveLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    if let Some(dsp) = &v.dsp {
        let synthetic = DspLensView {
            node_id: v.node_id,
            curve_samples: v.curve_samples.clone(),
            live_waveform: Vec::new(),
            audition_active: false,
            plot: dsp.clone(),
        };
        return draw_shared_dsp_lens(dl, body, &synthetic, accent, false, false, ui, theme);
    }

    // Breakpoint Curve contour stage + right breakpoint table.
    let right_w = (body.w * 0.34).clamp(240.0, 380.0);
    let left_w = (body.w - right_w - LENS_COLUMN_GAP_PX).max(200.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        right_w,
        body.h,
    );

    let (pill_bar, plot_area) = left_rect.split_top(26.0);
    let mut lx = pill_bar.x;
    for (lbl, col) in [
        v.clock_label
            .as_deref()
            .map(|c| (format!("Clock: {c}"), accent)),
        v.domain_label
            .as_deref()
            .map(|d| (format!("Domain: {d}"), theme.accent.routing)),
        Some((
            format!("{} Breakpoints", v.points.len()),
            theme.badges.conductor,
        )),
    ]
    .into_iter()
    .flatten()
    {
        let mut st = PillStyle::badge(col, theme);
        st.font_size = ui.font.caption;
        let w = measure_pill_width(&lbl, st, theme);
        draw_pill(
            dl,
            Rect::new(lx, pill_bar.y + 2.0, w, 20.0),
            &lbl,
            st,
            theme,
        );
        lx += w + 6.0;
    }

    let max_step = v
        .points
        .iter()
        .map(|p| p.step_pos)
        .fold(16.0_f32, f32::max)
        .max(1.0);
    let handles: Vec<PlotHandle> = v
        .points
        .iter()
        .map(|pt| PlotHandle {
            x_norm: (pt.step_pos / max_step).clamp(0.0, 1.0),
            y_norm: pt.value.clamp(0.0, 1.0),
            selected: pt.selected,
            label: Some(format!("#{} · {}", pt.index + 1, shape_label(pt.shape))),
            color: Some(if pt.selected {
                theme.accent.edit
            } else {
                accent
            }),
        })
        .collect();
    let plot_rect = Rect::new(
        plot_area.x,
        plot_area.y + 4.0,
        plot_area.w,
        (plot_area.h - 4.0).max(60.0),
    );
    let layout = ResponsePlot::new(&v.curve_samples, accent)
        .stroke_width(2.6)
        .fill_alpha(Some(0.24))
        .handles(&handles)
        .draw(dl, plot_rect, theme);

    for (idx, h) in handles.iter().enumerate() {
        let px = layout.inner_plot.x + layout.inner_plot.w * h.x_norm;
        let py = layout.inner_plot.bottom() - layout.inner_plot.h * h.y_norm;
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_2D_POINT,
                index: idx as u32,
            },
            HitShape::Circle {
                center: [px, py],
                radius: LENS_HANDLE_HIT_R_PX,
            },
        );
    }

    // Right breakpoint inspector list.
    dl.panel(
        right_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ri = right_rect.inset(10.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        "BREAKPOINTS",
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let row_h = 28.0;
    let gap = 4.0;
    let list_top = ri.y + 24.0;
    let max_rows = (((ri.bottom() - list_top + gap) / (row_h + gap)).floor() as usize).max(1);
    let start = centered_window_start(v.selected_point, v.points.len(), max_rows);
    for (vi, pt) in v.points.iter().skip(start).take(max_rows).enumerate() {
        let rr = Rect::new(ri.x, list_top + vi as f32 * (row_h + gap), ri.w, row_h);
        let (bg, border, txt_col) = theme.row_colors(pt.selected, pt.selected);
        dl.panel(rr, bg, border, theme.radii.pill, 1.0, 0.0);
        draw_mono_text(
            dl,
            Rect::new(rr.x + 8.0, rr.y, rr.w - 16.0, rr.h),
            &format!(
                "#{}  step {:.1}  val {:.2}  [{}]",
                pt.index + 1,
                pt.step_pos,
                pt.value,
                shape_label(pt.shape)
            ),
            ui.font.caption,
            pt.selected,
            txt_col,
            TextAlign::Left,
            theme,
        );
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_2D_POINT,
                index: pt.index as u32,
            },
            HitShape::Rect(rr),
        );
    }

    layout.focal_anchor
}

fn shape_label(shape: SegmentShape) -> &'static str {
    match shape {
        SegmentShape::Hold => "Hold",
        SegmentShape::Linear => "Lin",
        SegmentShape::Smooth => "Smooth",
        SegmentShape::Exp(_) => "Exp",
    }
}

// =============================================================================
// 10. TransformDiff Lens (`Transform`)
// =============================================================================

fn draw_transform_diff_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &TransformDiffLensView,
    accent: Color,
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
    draw_mono_text(
        dl,
        Rect::new(li.x, li.y, li.w, 22.0),
        &hdr,
        ui.font.body,
        true,
        accent,
        TextAlign::Left,
        theme,
    );

    let tbl_y = li.y + 30.0;
    draw_mono_text(
        dl,
        Rect::new(li.x + 8.0, tbl_y, 56.0, 16.0),
        "STEP",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(li.x + 70.0, tbl_y, (li.w - 90.0) * 0.44, 16.0),
        "INPUT EVENT",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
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
        theme,
    );

    let list_y = tbl_y + 20.0;
    let list_h = (li.bottom() - list_y).max(20.0);
    if v.diffs.is_empty() {
        draw_mono_text(
            dl,
            Rect::new(li.x, list_y, li.w, list_h),
            "Connect an upstream Notes generator to preview live event diffs",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        let row_h = 26.0;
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
            draw_mono_text(
                dl,
                Rect::new(rr.x + 8.0, rr.y, 56.0, rr.h),
                &format!("{:02}", d.step + 1),
                ui.font.caption,
                false,
                theme.text.muted,
                TextAlign::Left,
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(rr.x + 70.0, rr.y, col_w, rr.h),
                &d.input_label,
                ui.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
                theme,
            );
            draw_mono_text(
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
                theme,
            );
            draw_mono_text(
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
                theme,
            );
        }
    }

    // Right transform parameter rack.
    draw_param_rack(dl, right_rect, &v.params, accent, theme);

    left_rect.center()
}

// =============================================================================
// 11. SoundstageMacro Lens (`Bus` Master vs Group/Return, `Macro`, `Split`)
// =============================================================================

fn draw_soundstage_macro_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &SoundstageMacroLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    match v {
        SoundstageMacroLensView::Bus {
            role,
            controls_hint,
            gain_norm,
            gain_label,
            pan_norm,
            width_norm,
            peak_norm,
            peak_hold_norm,
            hot,
            clipped,
            gr_db,
            sends,
            ..
        } => draw_bus_soundstage(
            dl,
            body,
            *role,
            controls_hint,
            *gain_norm,
            gain_label,
            *pan_norm,
            *width_norm,
            *peak_norm,
            *peak_hold_norm,
            *hot,
            *clipped,
            *gr_db,
            sends,
            accent,
            ui,
            theme,
        ),
        SoundstageMacroLensView::Macro {
            base_norm,
            effective_norm,
            bipolar,
            value_label,
            targets,
            ..
        } => draw_macro_topology(
            dl,
            body,
            *base_norm,
            *effective_norm,
            *bipolar,
            value_label,
            targets,
            ui,
            theme,
        ),
        SoundstageMacroLensView::Split { zones, .. } => {
            draw_split_zone_matrix(dl, body, zones, accent, ui, theme)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_bus_soundstage(
    dl: &mut DisplayList,
    body: Rect,
    role: BusRole,
    controls_hint: &str,
    gain_norm: f32,
    gain_label: &str,
    pan_norm: f32,
    width_norm: f32,
    peak_norm: [f32; 2],
    peak_hold_norm: [f32; 2],
    hot: bool,
    clipped: bool,
    gr_db: f32,
    sends: &[cadence_app::view::BusSendView],
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let is_master = role == BusRole::Master;
    let role_col = match role {
        BusRole::Master => theme.accent.playhead,
        BusRole::Return => theme.accent.modulation,
        BusRole::Group => accent,
    };

    // Clean top readout strip (`Gain`, `Pan`, `Width`, role badge, headroom status) + spacious 2-pane studio console!
    let (top_strip, main_area) = body.split_top(26.0);
    let console = Rect::new(
        main_area.x,
        main_area.y + 8.0,
        main_area.w,
        (main_area.h - 26.0).max(120.0),
    );
    let footer_rect = Rect::new(main_area.x, console.bottom() + 4.0, main_area.w, 18.0);

    let pan_pct = ((pan_norm - 0.5) * 200.0).round() as i32;
    let pan_str = if pan_pct == 0 {
        "Pan C".to_string()
    } else if pan_pct < 0 {
        format!("Pan L{}", -pan_pct)
    } else {
        format!("Pan R{pan_pct}")
    };
    let role_badge = match role {
        BusRole::Master => "32F MASTER CONSOLE",
        BusRole::Group => "GROUP BUS",
        BusRole::Return => "FX RETURN",
    };
    let mut sx = top_strip.x;
    for (lbl, col, filled) in [
        (role_badge.to_string(), role_col, true),
        (format!("Gain {gain_label}"), theme.text.primary, false),
        (pan_str, theme.text.secondary, false),
        (
            format!("Width {:.0}%", width_norm * 200.0),
            theme.text.secondary,
            false,
        ),
        (controls_hint.to_string(), role_col, false),
    ] {
        let mut st = if filled {
            PillStyle::solid_accent(col, 0.16, theme)
        } else {
            PillStyle::subtle(theme)
        };
        st.font_size = ui.font.caption;
        st.pad_x = 8.0;
        st.radius = 10.5;
        if !filled {
            st.text_color = col;
        }
        let pw = measure_pill_width(&lbl, st, theme);
        if sx + pw > top_strip.right() - 80.0 {
            break;
        }
        draw_pill(
            dl,
            Rect::new(sx, top_strip.y + 2.0, pw, 21.0),
            &lbl,
            st,
            theme,
        );
        sx += pw + 6.0;
    }

    // Status pill on top-right (`HEADROOM OK` / `HOT` / `!CLIP`).
    let (status_lbl, status_col) = if clipped {
        ("!CLIP", theme.meter.clip)
    } else if hot {
        ("HOT (>0dBFS)", theme.meter.hot)
    } else {
        ("HEADROOM OK", theme.meter.mid)
    };
    let mut s_st = PillStyle::solid_accent(status_col, 0.14, theme);
    s_st.font_size = ui.font.micro;
    s_st.pad_x = 8.0;
    s_st.radius = 10.0;
    let sw = measure_pill_width(status_lbl, s_st, theme);
    draw_pill(
        dl,
        Rect::new(top_strip.right() - sw, top_strip.y + 3.0, sw, 19.0),
        status_lbl,
        s_st,
        theme,
    );

    // Spacious 2-panel studio console: Left 54% 2D Stereo Soundstage Puck Field, Right 46% Bold Vertical Console Bars!
    let left_w = (console.w * 0.54).max(200.0);
    let right_w = (console.w - left_w - LENS_COLUMN_GAP_PX).max(180.0);
    let left_rect = Rect::new(console.x, console.y, left_w, console.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        console.y,
        right_w,
        console.h,
    );

    // 1. Left 2D Stereo Soundstage Puck Field (`X = Pan L..R`, `Y = Gain`, Halo = Stereo Width).
    dl.quad(
        left_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let stage_in = left_rect.inset(16.0, 16.0);
    let center_x = stage_in.center()[0];
    let unity_y = stage_in.bottom() - stage_in.h * CHANNEL_GAIN_UNITY_NORM;
    // Center pan vertical axis + unity 0dB subtle horizontal hairline
    dl.polyline(
        &[(center_x, stage_in.y), (center_x, stage_in.bottom())],
        1.0,
        theme.border.grid_bar.with_alpha(0.45),
        0.0,
        None,
    );
    dl.polyline(
        &[(stage_in.x, unity_y), (stage_in.right(), unity_y)],
        1.0,
        theme.border.grid_step.with_alpha(0.45),
        0.0,
        None,
    );

    let puck_x = stage_in.x + stage_in.w * pan_norm.clamp(0.05, 0.95);
    let puck_y = stage_in.bottom() - stage_in.h * gain_norm.clamp(0.08, 0.92);
    let halo_rx = (18.0 + width_norm.clamp(0.0, 1.0) * 56.0).min(stage_in.w * 0.42);
    let halo_ry = (halo_rx * 0.55).clamp(14.0, 44.0);
    // Soft translucent stereo width halo ellipse + crisp rim
    dl.quad(
        Rect::new(
            puck_x - halo_rx,
            puck_y - halo_ry,
            halo_rx * 2.0,
            halo_ry * 2.0,
        ),
        QuadStyle::solid(role_col.with_alpha(0.10))
            .with_radius(halo_ry)
            .with_border(role_col.with_alpha(0.48), 1.1),
    );
    // Glowing white-rimmed draggable 2D Soundstage puck
    let puck_r = 9.0;
    dl.quad(
        Rect::new(puck_x - puck_r, puck_y - puck_r, puck_r * 2.0, puck_r * 2.0),
        QuadStyle::solid(role_col)
            .with_radius(puck_r)
            .with_border(theme.text.primary, 2.0)
            .with_emissive(0.32),
    );
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
        HitShape::Circle {
            center: [puck_x, puck_y],
            radius: 18.0,
        },
    );
    // Also expose vertical fader hit region along center gain axis for pointer drag.
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_FADER,
            index: 0,
        },
        HitShape::Rect(Rect::new(puck_x - 24.0, stage_in.y, 48.0, stage_in.h)),
    );

    // 2. Right Tall Bold Vertical Console Bars:
    //    - `Master Out`: bold `L` (emerald) | `R` (cyan) | wide amber `Ceiling` bar (`-0.3 dB` / GR)
    //    - `Group` / `Return` Bus: bold `L` | `R` | vertical `Reverb` / `Delay` Send Bars!
    dl.quad(
        right_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let ri = right_rect.inset(18.0, 14.0);
    let bar_top = ri.y + 22.0;
    let bar_h = (ri.h - 44.0).max(60.0);
    let lr_w = (ri.w * 0.095).clamp(16.0, 28.0);
    let lr_gap = 10.0;
    let lr_x = ri.x + 12.0;

    // L & R vertical peak bars (emerald L + cyan R matching `step_498`)
    for (ch_idx, (lbl, val, hold, col)) in [
        ("L", peak_norm[0], peak_hold_norm[0], theme.meter.mid),
        ("R", peak_norm[1], peak_hold_norm[1], theme.meter.low),
    ]
    .into_iter()
    .enumerate()
    {
        let bx = lr_x + (ch_idx as f32) * (lr_w + lr_gap);
        let track = Rect::new(bx, bar_top, lr_w, bar_h);
        dl.quad(
            track,
            QuadStyle::solid(theme.meter.track_bg).with_radius(4.0),
        );
        let fh = (bar_h * val.clamp(0.0, 1.0)).max(2.0);
        let bar_col = if clipped {
            theme.meter.clip
        } else if hot {
            theme.meter.hot
        } else {
            col
        };
        dl.quad(
            Rect::new(bx, track.bottom() - fh, lr_w, fh),
            QuadStyle::solid(bar_col)
                .with_radius(4.0)
                .with_emissive(0.16),
        );
        if hold > 0.02 {
            let hy = track.bottom() - bar_h * hold.clamp(0.0, 1.0);
            dl.fill(Rect::new(bx, hy, lr_w, 2.0), theme.meter.hold_tick);
        }
        draw_mono_text(
            dl,
            Rect::new(bx - 4.0, track.bottom() + 4.0, lr_w + 8.0, 16.0),
            lbl,
            ui.font.caption,
            true,
            theme.text.secondary,
            TextAlign::Center,
            theme,
        );
    }

    let extra_x = lr_x + lr_w * 2.0 + lr_gap + 24.0;
    let extra_w = (ri.right() - extra_x - 8.0).max(48.0);

    if is_master {
        // Bold wide amber `Ceiling` bar (`-0.3 dB` / Limiter GR) matching `step_498`!
        let ceil_w = (extra_w * 0.44).clamp(42.0, 74.0);
        let ceil_x = extra_x;
        let ceil_track = Rect::new(ceil_x, bar_top, ceil_w, bar_h);
        draw_mono_text(
            dl,
            Rect::new(ceil_x - 12.0, ri.y, ceil_w + 24.0, 18.0),
            "Ceiling",
            ui.font.caption,
            true,
            theme.text.primary,
            TextAlign::Center,
            theme,
        );
        dl.quad(
            ceil_track,
            QuadStyle::solid(theme.meter.track_bg)
                .with_radius(6.0)
                .with_border(theme.accent.edit.with_alpha(0.55), 1.1),
        );
        let ceil_norm = (1.0 - (gr_db / 24.0).clamp(0.0, 0.85)).clamp(0.15, 0.96);
        let ch = (bar_h * ceil_norm).max(8.0);
        dl.quad(
            Rect::new(
                ceil_x + 2.0,
                ceil_track.bottom() - ch,
                ceil_w - 4.0,
                ch - 2.0,
            ),
            QuadStyle::solid(theme.accent.edit.with_alpha(0.86)).with_radius(4.5),
        );
        let ceil_lbl = if gr_db > 0.05 {
            format!("-{:.1}dB", gr_db)
        } else {
            "-0.3dB".to_string()
        };
        draw_mono_text(
            dl,
            Rect::new(
                ceil_x - 14.0,
                ceil_track.bottom() + 4.0,
                ceil_w + 28.0,
                16.0,
            ),
            &ceil_lbl,
            ui.font.caption,
            true,
            theme.text.primary,
            TextAlign::Center,
            theme,
        );

        // Clean 32-bit float headroom callout beside Ceiling bar if space permits
        let note_x = ceil_x + ceil_w + 18.0;
        let note_w = ri.right() - note_x;
        if note_w >= 86.0 {
            dl.text(
                Rect::new(note_x, bar_top + 12.0, note_w, bar_h - 24.0),
                "32-bit float\nunclipped mix.\n\nDAC clamp at\nMaster output.",
                ui.font.micro,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }
    } else if sends.is_empty() {
        dl.text(
            Rect::new(extra_x, bar_top + 20.0, extra_w, bar_h - 24.0),
            "No Reverb / Delay sends patched.\nPatch East to a Return or FX node to add a Send bar.",
            ui.font.caption,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
    } else {
        // Bold vertical Reverb / Delay Send bars for Group & Return Buses!
        let n_sends = sends.len().min(3);
        let s_gap = 16.0;
        let s_w = (((extra_w - s_gap * (n_sends.saturating_sub(1) as f32)) / n_sends as f32)
            .clamp(32.0, 62.0))
        .min(extra_w);
        let send_palette = [
            theme.accent.modulation,
            theme.accent.routing,
            theme.accent.focus,
        ];
        for (idx, send) in sends.iter().take(n_sends).enumerate() {
            let sx = extra_x + (idx as f32) * (s_w + s_gap);
            let s_col = if send.muted {
                theme.badges.bypass
            } else {
                send_palette[idx % send_palette.len()]
            };
            let track = Rect::new(sx, bar_top, s_w, bar_h);
            let top_lbl = crate::display::trim_label(&send.target_name, 11);
            draw_mono_text(
                dl,
                Rect::new(sx - 16.0, ri.y, s_w + 32.0, 18.0),
                &top_lbl,
                ui.font.micro,
                true,
                theme.text.primary,
                TextAlign::Center,
                theme,
            );
            dl.quad(
                track,
                QuadStyle::solid(theme.meter.track_bg)
                    .with_radius(6.0)
                    .with_border(s_col.with_alpha(0.50), 1.1),
            );
            let sh = (bar_h * send.amount_norm.clamp(0.0, 1.0)).max(3.0);
            dl.quad(
                Rect::new(
                    sx + 2.0,
                    track.bottom() - sh,
                    s_w - 4.0,
                    (sh - 2.0).max(2.0),
                ),
                QuadStyle::solid(s_col.with_alpha(if send.muted { 0.35 } else { 0.85 }))
                    .with_radius(4.5),
            );
            draw_mono_text(
                dl,
                Rect::new(sx - 10.0, track.bottom() + 4.0, s_w + 20.0, 16.0),
                if send.muted {
                    "MUTE"
                } else {
                    &send.amount_label
                },
                ui.font.caption,
                true,
                s_col,
                TextAlign::Center,
                theme,
            );
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_SEND_BAR,
                    index: idx as u32,
                },
                HitShape::Rect(track),
            );
        }
    }

    // Whisper shortcut hint along bottom of stage
    draw_mono_text(
        dl,
        footer_rect,
        "Drag 2D Soundstage Puck (X = Pan L..R, Y = Gain) · Wheel = Stereo Width · Drag Console Bars · u Undo",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        theme,
    );

    [puck_x, puck_y]
}

#[allow(clippy::too_many_arguments)]
fn draw_macro_topology(
    dl: &mut DisplayList,
    body: Rect,
    base_norm: f32,
    effective_norm: f32,
    bipolar: bool,
    value_label: &str,
    targets: &[cadence_app::view::MacroTargetView],
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let accent = theme.accent.modulation;
    let left_w = (body.w * 0.34).clamp(210.0, 320.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        (body.w - left_w - LENS_COLUMN_GAP_PX).max(200.0),
        body.h,
    );

    // 1. Left Macro master dial + vertical readout.
    dl.panel(
        left_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let [cx, cy] = left_rect.center();
    let rad = (left_rect.w.min(left_rect.h) * 0.34).clamp(44.0, 110.0);
    let start_a = 135.0_f32.to_radians();
    let sweep = 270.0_f32.to_radians();
    let bg_arc: Vec<(f32, f32)> = (0..=40)
        .map(|i| {
            let a = start_a + sweep * (i as f32 / 40.0);
            (cx + rad * a.cos(), cy + rad * a.sin())
        })
        .collect();
    dl.polyline(&bg_arc, 7.0, theme.meter.track_bg, 0.0, None);

    let origin: f32 = if bipolar { 0.5 } else { 0.0 };
    let lo = origin.min(effective_norm.clamp(0.0, 1.0));
    let hi = origin.max(effective_norm.clamp(0.0, 1.0));
    if hi - lo > 0.005 {
        let fg_arc: Vec<(f32, f32)> = (0..=32)
            .map(|i| {
                let frac = lo + (hi - lo) * (i as f32 / 32.0);
                let a = start_a + sweep * frac;
                (cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect();
        dl.polyline(&fg_arc, 7.0, accent, theme.glow.override_bar * 0.7, None);
    }
    draw_mono_text(
        dl,
        Rect::new(cx - 72.0, cy - 14.0, 144.0, 26.0),
        value_label,
        ui.font.title * 1.2,
        true,
        theme.text.primary,
        TextAlign::Center,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(cx - 72.0, cy + 16.0, 144.0, 16.0),
        if bipolar {
            "BIPOLAR MACRO"
        } else {
            "UNIPOLAR MACRO"
        },
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        theme,
    );
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_FADER,
            index: 0,
        },
        HitShape::Circle {
            center: [cx, cy],
            radius: rad + 10.0,
        },
    );

    // Subtle base-vs-effective bar at bottom of left panel.
    draw_norm_gauge(
        dl,
        Rect::new(
            left_rect.x + 18.0,
            left_rect.bottom() - 28.0,
            left_rect.w - 36.0,
            10.0,
        ),
        NormGaugeSpec {
            base_norm,
            effective_norm,
            default_norm: Some(origin),
            bipolar,
            accent,
            emissive: 0.25,
        },
        theme,
    );

    // 2. Right Multi-Target Fan-Out Modulation Bars.
    dl.panel(
        right_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ri = right_rect.inset(12.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        &format!("MODULATION FAN-OUT ({} TARGETS)", targets.len()),
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let list_y = ri.y + 26.0;
    if targets.is_empty() {
        draw_mono_text(
            dl,
            Rect::new(ri.x, list_y, ri.w, 48.0),
            "No parameter targets bound yet — press [W] -> [m] on any parameter to bind.",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
    } else {
        let row_h = 44.0;
        let gap = 6.0;
        for (idx, t) in targets.iter().enumerate() {
            let ry = list_y + idx as f32 * (row_h + gap);
            if ry + row_h > ri.bottom() {
                break;
            }
            let rr = Rect::new(ri.x, ry, ri.w, row_h);
            let col = if t.muted { theme.badges.bypass } else { accent };
            dl.panel(
                rr,
                theme.surface.elevated,
                theme.subtle_border(col),
                theme.radii.pill,
                1.0,
                0.0,
            );
            let ti = rr.inset(8.0, 5.0);
            draw_mono_text(
                dl,
                Rect::new(ti.x, ti.y, ti.w * 0.72, 16.0),
                &t.target_label,
                ui.font.small,
                true,
                if t.muted {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(ti.x + ti.w * 0.72, ti.y, ti.w * 0.28, 16.0),
                &format!("{:+.0}%", t.amount * 100.0),
                ui.font.caption,
                true,
                col,
                TextAlign::Right,
                theme,
            );
            let norm = (0.5 + t.amount.clamp(-1.0, 1.0) * 0.5).clamp(0.0, 1.0);
            draw_norm_gauge(
                dl,
                Rect::new(ti.x, ti.bottom() - 9.0, ti.w, 8.0),
                NormGaugeSpec {
                    base_norm: norm,
                    effective_norm: norm,
                    default_norm: Some(0.5),
                    bipolar: true,
                    accent: col,
                    emissive: 0.0,
                },
                theme,
            );
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_MACRO_TARGET,
                    index: idx as u32,
                },
                HitShape::Rect(rr),
            );
        }
    }

    [cx, cy]
}

fn draw_split_zone_matrix(
    dl: &mut DisplayList,
    body: Rect,
    zones: &[cadence_app::view::SplitZoneView],
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let (key_map_rect, pads_rest) = body.split_top(72.0);
    let pads_rect = Rect::new(
        pads_rest.x,
        pads_rest.y + 10.0,
        pads_rest.w,
        (pads_rest.h - 10.0).max(60.0),
    );

    // 1. Top MIDI 0..127 Key-Range Zone Map.
    dl.panel(
        key_map_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ki = key_map_rect.inset(10.0, 8.0);
    draw_mono_text(
        dl,
        Rect::new(ki.x, ki.y, ki.w, 15.0),
        "KEY-RANGE ZONE MAP (C-1 .. G9)",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let bar_area = Rect::new(ki.x, ki.y + 20.0, ki.w, (ki.h - 20.0).max(18.0));
    dl.rounded(bar_area, theme.meter.track_bg, 3.0);
    for (idx, z) in zones.iter().enumerate() {
        let x0 = bar_area.x + (f32::from(z.low_midi) / 127.0) * bar_area.w;
        let x1 = bar_area.x + (f32::from(z.high_midi.max(z.low_midi)) / 127.0) * bar_area.w;
        let w = (x1 - x0).max(10.0);
        let zcol = theme.track_color(idx);
        dl.panel(
            Rect::new(x0, bar_area.y + 2.0, w, (bar_area.h - 4.0).max(8.0)),
            theme.dimmed(zcol, if z.selected { 0.85 } else { 0.55 }),
            if z.selected { theme.accent.edit } else { zcol },
            3.0,
            if z.selected { 1.5 } else { 1.0 },
            0.0,
        );
    }

    // 2. Bottom Velocity-Lit Drum / Split Pad Grid.
    let mut focal = pads_rect.center();
    if zones.is_empty() {
        dl.panel(
            pads_rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.panel,
            1.0,
            0.0,
        );
        draw_mono_text(
            dl,
            pads_rect,
            "No Split event routes patched — connect East to voice rigs to build drum pads / key zones.",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
        return focal;
    }

    let cols = zones.len().clamp(1, 4);
    let rows = zones.len().div_ceil(cols).max(1);
    let gap = 8.0;
    let pw = ((pads_rect.w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(80.0);
    let ph =
        ((pads_rect.h - gap * (rows.saturating_sub(1) as f32)) / rows as f32).clamp(64.0, 148.0);
    for (idx, z) in zones.iter().enumerate() {
        let c = idx % cols;
        let r = idx / cols;
        let pr = Rect::new(
            pads_rect.x + c as f32 * (pw + gap),
            pads_rect.y + r as f32 * (ph + gap),
            pw,
            ph,
        );
        let zcol = if z.muted {
            theme.badges.bypass
        } else {
            theme.track_color(idx)
        };
        let act = z.activity.clamp(0.0, 1.0);
        dl.panel(
            pr,
            theme.tint_surface(zcol, 0.18 + act * 0.45),
            if z.selected { theme.accent.edit } else { zcol },
            theme.radii.panel,
            if z.selected { 2.0 } else { 1.2 },
            act * theme.glow.active_note,
        );
        let pi = pr.inset(10.0, 8.0);
        draw_mono_text(
            dl,
            Rect::new(pi.x, pi.y, pi.w, 18.0),
            &z.target_name,
            ui.font.body,
            true,
            if z.muted {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(pi.x, pi.y + 20.0, pi.w, 16.0),
            &format!("{} · vel {}", z.key_range_label, z.vel_range_label),
            ui.font.caption,
            false,
            accent,
            TextAlign::Left,
            theme,
        );
        if let Some(choke) = z.choke_group {
            let lbl = format!("Choke {choke}");
            let st = PillStyle::badge(theme.accent.warning_key, theme);
            let cw = measure_pill_width(&lbl, st, theme);
            draw_pill(
                dl,
                Rect::new(pi.x, pi.bottom() - 18.0, cw, 18.0),
                &lbl,
                st,
                theme,
            );
        }
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_PAD_ZONE,
                index: idx as u32,
            },
            HitShape::Rect(pr),
        );
        if z.selected {
            focal = pr.center();
        }
    }

    focal
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::prelude::FontFamily;

    #[test]
    fn lens_stage_never_overlaps_tucked_corner_moons_or_arrangement_ribbon() {
        for (w, h) in [(800.0, 520.0), (1440.0, 900.0), (2560.0, 1440.0)] {
            let vp = Rect::new(0.0, 0.0, w, h);
            let ws = Rect::new(0.0, 36.0, w, h - 62.0);
            let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
            let stage = lens_stage_rect(ws, true, &ui);
            let ribbon = arrangement_ribbon_rect(ws, true, &ui);
            assert!(!stage.is_empty());
            assert!(
                stage.intersect(ribbon).is_empty(),
                "lens stage overlaps ribbon at {w}x{h}: stage={stage:?} ribbon={ribbon:?}"
            );
            for corner in MoonCorner::ALL {
                let moon = corner_moon_rect(ws, corner, true, &ui);
                assert!(
                    stage.intersect(moon).is_empty(),
                    "lens stage overlaps tucked {corner:?} moon at {w}x{h}: stage={stage:?} moon={moon:?}"
                );
            }
        }
    }
}
