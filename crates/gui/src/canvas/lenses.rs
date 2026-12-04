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
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_meter_bar, draw_mono_text, draw_norm_gauge, draw_pill, measure_pill_width, MeterBarSpec,
    NormGaugeSpec, PillStyle,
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
    meter_db_scale_ticks, AdsrCurveLensView, BusFeederView, BusInsertBadgeView, BusSendView,
    BusStripMixView, ConductorOrbitLensView, DspLensView, DspParamRowView, DspPlotKind,
    DspPlotView, LensBodyView, LensView, PhraseBloomLensView, PolyrhythmMatrixLensView,
    SoundstageMacroLensView, TransformDiffLensView, WaveformSliceLensView,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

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
pub const LENS_HANDLE_ORBIT_STANDBY: u16 = 13;
pub const LENS_HANDLE_BUS_STRIP: u16 = 14;
pub const LENS_HANDLE_BUS_INSERT: u16 = 15;
pub const LENS_HANDLE_BUS_FEEDER: u16 = 16;
pub const LENS_HANDLE_FILTER_MODE: u16 = 17;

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

const ORBIT_RING_SEGMENTS: usize = 72;
const ORBIT_CALLOUT_W_PX: f32 = 162.0;
const ORBIT_CALLOUT_H_PX: f32 = 24.0;
const ORBIT_STANDBY_W_PX: f32 = 132.0;
const ORBIT_STANDBY_H_PX: f32 = 22.0;
const ORBIT_BEAT_DOT_R_PX: f32 = 3.6;
const ORBIT_BEAT_DOT_SEL_R_PX: f32 = 4.5;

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
// 1. ConductorOrbit Lens (`Section` — Concentric Multi-Ring Beat-Dot Orbit)
// =============================================================================

fn draw_conductor_orbit_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &ConductorOrbitLensView,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    // Full-stage dark orbital canvas (zero bulky right-hand sidebar table).
    dl.quad(
        body,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );

    let inner = body.inset(14.0, 10.0);
    if inner.is_empty() {
        return body.center();
    }

    // 1. Top metadata strip: Section duration, BPM, Meter, Scale, Capo, Base Delta & Roadmap icons.
    let (meta_bar, rest) = inner.split_top(24.0);
    let (orbit_area, footer_bar) = rest.split_bottom(18.0);

    let mut px = meta_bar.x;
    let ph = 20.0;
    let py = meta_bar.y + (meta_bar.h - ph) * 0.5;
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
    if v.is_segno {
        badges.push(("§ Segno".into(), accent));
    }
    if v.is_coda {
        badges.push(("⊕ Coda".into(), accent));
    }
    if v.is_fine {
        badges.push(("Fine".into(), theme.accent.warning_key));
    }

    let summary_txt = format!(
        "{} active · {} standby · {}",
        v.parts.len(),
        v.standby_parts.len(),
        pluralize(v.pin_count, "pin", "pins")
    );
    let summary_w = (ui.text_width(&summary_txt, ui.font.micro) + 12.0).ceil();
    let max_badge_x = (meta_bar.right() - summary_w - 8.0).max(meta_bar.x + 80.0);

    for (txt, col) in badges {
        let mut st = PillStyle::badge(col, theme);
        st.font_size = ui.font.micro;
        st.pad_x = 6.5;
        st.radius = ph * 0.5;
        let w = measure_pill_width(&txt, st, theme);
        if px + w > max_badge_x {
            break;
        }
        draw_pill(dl, Rect::new(px, py, w, ph), &txt, st, theme);
        px += w + 5.0;
    }
    draw_mono_text(
        dl,
        Rect::new(
            meta_bar.right() - summary_w,
            meta_bar.y,
            summary_w,
            meta_bar.h,
        ),
        &summary_txt,
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Right,
        theme,
    );

    // 2. Concentric Multi-Ring Geometry & Flank Layout.
    let [cx, cy] = orbit_area.center();
    let has_standby = !v.standby_parts.is_empty();
    let w_factor = if has_standby { 0.185 } else { 0.22 };
    let max_r = (orbit_area.h * 0.43)
        .min(orbit_area.w * w_factor)
        .clamp(68.0, 218.0);
    let outer_halo_r = max_r + 14.0;
    let hub_r = (max_r * 0.24).clamp(38.0, 54.0);

    // Subtle outer boundary hairline & cardinal beat crosshairs (`12, 3, 6, 9` o'clock).
    let outer_ring: Vec<(f32, f32)> = (0..=ORBIT_RING_SEGMENTS)
        .map(|i| {
            let a = (i as f32 / ORBIT_RING_SEGMENTS as f32) * TAU;
            (cx + outer_halo_r * a.cos(), cy + outer_halo_r * a.sin())
        })
        .collect();
    dl.polyline(
        &outer_ring,
        1.0,
        theme.border.grid_step.with_alpha(0.60),
        0.0,
        None,
    );
    for angle in [0.0_f32, FRAC_PI_2, PI, PI + FRAC_PI_2] {
        dl.polyline(
            &[
                (cx + hub_r * angle.cos(), cy + hub_r * angle.sin()),
                (cx + max_r * angle.cos(), cy + max_r * angle.sin()),
            ],
            0.9,
            theme.border.grid_step.with_alpha(0.45),
            0.0,
            None,
        );
    }

    // Live playhead radial sweep hand.
    if let Some(ph_frac) = v.playhead_fraction {
        let ph_a = ph_frac.clamp(0.0, 1.0) * TAU - FRAC_PI_2;
        dl.polyline(
            &[
                (cx + hub_r * ph_a.cos(), cy + hub_r * ph_a.sin()),
                (
                    cx + (max_r + 6.0) * ph_a.cos(),
                    cy + (max_r + 6.0) * ph_a.sin(),
                ),
            ],
            1.6,
            theme.accent.playhead.with_alpha(0.75),
            theme.glow.playhead * 0.45,
            None,
        );
    }

    // 3. Concentric Beat-Dot Rings (one glowing ring per active part, innermost -> outermost).
    let n_parts = v.parts.len();
    let ring_inner = hub_r + 16.0;
    let ring_span = (max_r - ring_inner).max(16.0);
    let mut ring_radii: Vec<f32> = Vec::with_capacity(n_parts);
    let mut part_colors: Vec<Color> = Vec::with_capacity(n_parts);

    for (idx, part) in v.parts.iter().enumerate() {
        let frac = if n_parts <= 1 {
            0.55
        } else {
            idx as f32 / (n_parts - 1) as f32
        };
        let r = ring_inner + ring_span * frac;
        ring_radii.push(r);

        let col = if part.suppressed {
            theme.badges.bypass
        } else if part.muted_override == Some(true) {
            theme.accent.alert
        } else if part.selected {
            theme.accent.edit
        } else {
            theme.track_color(idx)
        };
        part_colors.push(col);

        let alpha = if part.suppressed {
            0.30
        } else if part.selected {
            0.96
        } else {
            0.64
        };
        let stroke_w = if part.selected { 2.3 } else { 1.25 };
        let ring_pts: Vec<(f32, f32)> = (0..=ORBIT_RING_SEGMENTS)
            .map(|i| {
                let a = (i as f32 / ORBIT_RING_SEGMENTS as f32) * TAU - FRAC_PI_2;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        dl.polyline(
            &ring_pts,
            stroke_w,
            col.with_alpha(alpha),
            if part.selected {
                theme.glow.edit_border * 0.45
            } else {
                0.0
            },
            None,
        );

        // Beat-onset dots around the ring circumference!
        let dot_r = if part.selected {
            ORBIT_BEAT_DOT_SEL_R_PX
        } else {
            ORBIT_BEAT_DOT_R_PX
        };
        for &onset in &part.beat_onsets {
            let a = onset.rem_euclid(1.0) * TAU - FRAC_PI_2;
            let dx = cx + r * a.cos();
            let dy = cy + r * a.sin();
            let near_playhead = v.playhead_fraction.is_some_and(|pf| {
                let d = (onset - pf).abs();
                d.min(1.0 - d) < 0.045
            });
            let bead_col = if near_playhead && !part.suppressed {
                theme.accent.focus
            } else {
                col
            };
            let br = if near_playhead { dot_r + 1.1 } else { dot_r };
            dl.quad(
                Rect::new(dx - br, dy - br, br * 2.0, br * 2.0),
                QuadStyle::solid(bead_col.with_alpha(if part.suppressed { 0.40 } else { 0.96 }))
                    .with_radius(br)
                    .with_border(theme.starfield.hero_plot_bg, 0.8)
                    .with_emissive(if part.selected || near_playhead {
                        0.30
                    } else {
                        0.10
                    }),
            );
        }

        // Co-emit circular annulus band hit target on the ring itself.
        let band_half = (ring_span / n_parts.max(1) as f32 * 0.45).clamp(5.0, 14.0);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_ORBIT_PART,
                index: idx as u32,
            },
            HitShape::AnnulusArc {
                center: [cx, cy],
                inner_r: (r - band_half).max(hub_r),
                outer_r: r + band_half,
                start_rad: 0.0,
                sweep_rad: TAU,
            },
        );
    }

    // 4. Radial Callout Capsules fanning cleanly to Left & Right with non-crossing leader lines!
    let mut left_parts: Vec<usize> = Vec::new();
    let mut right_parts: Vec<usize> = Vec::new();
    for idx in 0..n_parts {
        if idx % 2 == 0 {
            left_parts.push(idx);
        } else {
            right_parts.push(idx);
        }
    }

    let flank_avail = ((orbit_area.w * 0.5) - outer_halo_r - 12.0).max(80.0);
    let show_outer_standby = has_standby && flank_avail >= 245.0;
    let standby_reserve = if show_outer_standby {
        ORBIT_STANDBY_W_PX + 14.0
    } else {
        0.0
    };
    let callout_w = ORBIT_CALLOUT_W_PX.min((flank_avail - standby_reserve - 24.0).max(96.0));
    let callout_h = ORBIT_CALLOUT_H_PX;
    let leader_gap = 24.0_f32.min((flank_avail - callout_w - standby_reserve).max(12.0));

    let mut focal = [cx, cy];
    for (is_left, side_indices) in [(true, &left_parts), (false, &right_parts)] {
        let count = side_indices.len();
        if count == 0 {
            continue;
        }
        let col_x = if is_left {
            (cx - outer_halo_r - leader_gap - callout_w).max(orbit_area.x + standby_reserve + 4.0)
        } else {
            (cx + outer_halo_r + leader_gap)
                .min(orbit_area.right() - standby_reserve - callout_w - 4.0)
        };
        let row_step = ((orbit_area.h - 24.0) / count.max(1) as f32).clamp(callout_h + 6.0, 56.0);
        let stack_h = (count.saturating_sub(1) as f32) * row_step + callout_h;
        let start_y = (cy - stack_h * 0.5).clamp(
            orbit_area.y + 8.0,
            (orbit_area.bottom() - stack_h - 8.0).max(orbit_area.y + 8.0),
        );

        for (slot, &idx) in side_indices.iter().enumerate() {
            let part = &v.parts[idx];
            let col = part_colors[idx];
            let r = ring_radii[idx];
            let cap_y = start_y + slot as f32 * row_step;
            let cap_rect = Rect::new(col_x, cap_y, callout_w, callout_h);
            let cap_cy = cap_rect.center()[1];

            // Compute non-crossing attachment angle on ring `r` matching capsule vertical position.
            let sin_val = ((cap_cy - cy) / (outer_halo_r * 1.12)).clamp(-0.82, 0.82);
            let theta = if is_left {
                PI - sin_val.asin()
            } else {
                sin_val.asin()
            };
            let anchor_x = cx + r * theta.cos();
            let anchor_y = cy + r * theta.sin();
            let edge_x = if is_left {
                cap_rect.right()
            } else {
                cap_rect.x
            };

            // Crisp radial leader line + ring anchor dot.
            dl.polyline(
                &[(anchor_x, anchor_y), (edge_x, cap_cy)],
                if part.selected { 1.4 } else { 0.95 },
                col.with_alpha(if part.selected { 0.85 } else { 0.36 }),
                0.0,
                None,
            );
            dl.quad(
                Rect::new(anchor_x - 2.5, anchor_y - 2.5, 5.0, 5.0),
                QuadStyle::solid(col).with_radius(2.5),
            );

            // Rounded callout capsule (`Chord Harmony · 1b` / `Euclid Hats · 7/16`).
            let suffix = if part.suppressed {
                "SUPP".to_string()
            } else if part.muted_override == Some(true) {
                "MUTE".to_string()
            } else if part.transpose_semitones != 0 {
                format!("{:+}st", part.transpose_semitones)
            } else if part.phase_offset_steps != 0 {
                format!("φ{:+}", part.phase_offset_steps)
            } else {
                part.summary_tag.clone()
            };
            let label = format!("{} · {suffix}", part.name);
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro.clamp(8.2, 9.8);
            st.pad_x = 8.0;
            st.radius = callout_h * 0.5;
            st.fill = if part.selected {
                theme.tint_surface(col, 0.36)
            } else {
                theme.starfield.card_fill
            };
            st.border = col.with_alpha(if part.selected { 0.95 } else { 0.52 });
            st.border_width = if part.selected { 1.4 } else { 1.0 };
            st.text_color = if part.suppressed {
                theme.text.muted
            } else if part.selected {
                theme.text.primary
            } else {
                theme.text.secondary
            };
            st.bold = part.selected;
            draw_pill(dl, cap_rect, &label, st, theme);

            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_ORBIT_PART,
                    index: idx as u32,
                },
                HitShape::Rect(cap_rect),
            );
            if part.selected {
                focal = cap_rect.center();
            }
        }
    }

    // 5. Outer Flanks — Compact Standby `+ Part` Capsules (split neatly left & right).
    if !v.standby_parts.is_empty() {
        let n_sb = v.standby_parts.len();
        let left_sb: Vec<usize> = (0..n_sb).filter(|i| i % 2 == 0).collect();
        let right_sb: Vec<usize> = (0..n_sb).filter(|i| i % 2 == 1).collect();
        let sb_w = ORBIT_STANDBY_W_PX.min((flank_avail * 0.44).max(94.0));
        let sb_h = ORBIT_STANDBY_H_PX;
        let sb_gap = 6.0;

        for (is_left, indices) in [(true, &left_sb), (false, &right_sb)] {
            if indices.is_empty() {
                continue;
            }
            let sb_x = if is_left {
                orbit_area.x + 2.0
            } else {
                orbit_area.right() - sb_w - 2.0
            };
            let total_h =
                indices.len() as f32 * sb_h + (indices.len().saturating_sub(1) as f32) * sb_gap;
            let start_y = if show_outer_standby {
                (cy - total_h * 0.5).clamp(
                    orbit_area.y + 12.0,
                    (orbit_area.bottom() - total_h - 10.0).max(orbit_area.y + 12.0),
                )
            } else {
                (orbit_area.bottom() - total_h - 6.0).max(orbit_area.y + 12.0)
            };

            for (row, &sb_idx) in indices.iter().enumerate() {
                let sb = &v.standby_parts[sb_idx];
                let sr = Rect::new(sb_x, start_y + row as f32 * (sb_h + sb_gap), sb_w, sb_h);
                let sb_col = theme.domain_color(sb.domain);
                dl.quad(
                    sr,
                    QuadStyle::solid(theme.starfield.card_fill.with_alpha(0.75))
                        .with_radius(sb_h * 0.5)
                        .with_border(sb_col.with_alpha(0.32), 0.9),
                );
                let tag_w = (ui.text_width(&sb.tag, ui.font.micro) + 6.0).min(sr.w * 0.34);
                draw_mono_text(
                    dl,
                    Rect::new(sr.x + 8.0, sr.y, (sr.w - tag_w - 14.0).max(20.0), sr.h),
                    &format!("+ {}", sb.name),
                    ui.font.micro.clamp(7.8, 9.2),
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                    theme,
                );
                draw_mono_text(
                    dl,
                    Rect::new(sr.right() - tag_w - 6.0, sr.y, tag_w, sr.h),
                    &sb.tag,
                    ui.font.micro.clamp(7.2, 8.6),
                    false,
                    theme.text.muted,
                    TextAlign::Right,
                    theme,
                );
                dl.push_hit(
                    HitTarget::LensHandle {
                        kind: LENS_HANDLE_ORBIT_STANDBY,
                        index: sb_idx as u32,
                    },
                    HitShape::Rect(sr),
                );
            }
        }
    }

    // 6. Center Conductor Hub showing active part name & live routing target!
    let sel_part = v
        .parts
        .iter()
        .find(|p| p.selected)
        .or_else(|| v.parts.first());
    let hub_accent = sel_part
        .and_then(|sp| v.parts.iter().position(|p| p.node_id == sp.node_id))
        .map_or(accent, |i| part_colors[i]);
    let hub_rect = Rect::new(cx - hub_r, cy - hub_r, hub_r * 2.0, hub_r * 2.0);
    dl.quad(
        hub_rect,
        QuadStyle::solid(theme.starfield.card_fill)
            .with_radius(hub_r)
            .with_border(hub_accent, 2.0)
            .with_emissive(theme.glow.focus_border * 0.55),
    );
    if let Some(sp) = sel_part {
        draw_mono_text(
            dl,
            Rect::new(hub_rect.x + 6.0, cy - 15.0, hub_rect.w - 12.0, 15.0),
            &sp.name,
            ui.font.caption,
            true,
            theme.text.primary,
            TextAlign::Center,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(hub_rect.x + 6.0, cy + 2.0, hub_rect.w - 12.0, 14.0),
            &sp.routing_target,
            ui.font.micro.clamp(7.5, 9.0),
            false,
            hub_accent,
            TextAlign::Center,
            theme,
        );
    } else {
        draw_mono_text(
            dl,
            Rect::new(hub_rect.x + 6.0, cy - 8.0, hub_rect.w - 12.0, 16.0),
            "NO PARTS",
            ui.font.caption,
            true,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    }

    // 7. Whisper footer hint inside stage.
    draw_mono_text(
        dl,
        footer_bar,
        "k/j Select Ring · m Mute · s Suppress · [/] Phase Shift · +/- Transpose · e Sculpt Section",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        theme,
    );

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
    let dsp = &v.plot;
    let is_filter = dsp.kind == DspPlotKind::Filter;

    let (top_bar, rest) = body.split_top(26.0);
    let footer_h = 16.0;
    let stage_rect = Rect::new(
        rest.x,
        rest.y + 6.0,
        rest.w,
        (rest.h - footer_h - 10.0).max(120.0),
    );
    let footer_rect = Rect::new(rest.x, stage_rect.bottom() + 4.0, rest.w, footer_h);

    // 1. Right-aligned sleek capsule Mode pills (`LP24 | Acid LP | BP12 | HP12 | LP6`) for Filter,
    //    or band focus pills (`HPF | Low | Mid | High`) for 3-Band EQ.
    let pill_h = 22.0;
    let pill_y = top_bar.y + (top_bar.h - pill_h) * 0.5;
    let mut right_limit = top_bar.right();

    if is_filter {
        let active_mode = dsp
            .params
            .first()
            .map(|p| p.value_label.as_str())
            .or_else(|| dsp.readouts.first().map(String::as_str))
            .unwrap_or("Low-pass");
        let mode_pills: [(&str, &[&str], u32); 4] = [
            ("4:HP12", &["High-pass", "HighPass"], 2),
            ("3:BP12", &["Band-pass", "BandPass"], 1),
            ("2:Acid LP", &["Acid LP", "AcidLowPass"], 3),
            ("1:LP24", &["Low-pass", "LowPass", "LP 6dB", "LowPass6"], 0),
        ];
        for (lbl, matchers, mode_idx) in mode_pills {
            let active = matchers.iter().any(|m| active_mode.eq_ignore_ascii_case(m));
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.caption;
            st.pad_x = 9.0;
            st.radius = pill_h * 0.5;
            if active {
                st.fill = accent.with_alpha(0.20);
                st.border = theme.focus_ring(accent);
                st.border_width = 1.35;
                st.text_color = if theme.is_light() {
                    accent
                } else {
                    theme.accent.warning_key
                };
                st.bold = true;
            } else {
                st.fill = theme.starfield.card_fill;
                st.border = theme.starfield.glass_border.with_alpha(0.55);
                st.text_color = theme.text.secondary;
            }
            let pw = measure_pill_width(lbl, st, theme);
            if right_limit - pw < top_bar.x + 180.0 {
                break;
            }
            right_limit -= pw;
            let pr = Rect::new(right_limit, pill_y, pw, pill_h);
            draw_pill(dl, pr, lbl, st, theme);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_FILTER_MODE,
                    index: mode_idx,
                },
                HitShape::Rect(pr),
            );
            right_limit -= 5.0;
        }
    } else {
        for (idx, lbl) in [
            (5_u32, "High"),
            (2_u32, "Mid"),
            (1_u32, "Low"),
            (0_u32, "HPF"),
        ] {
            let active = dsp.params.get(idx as usize).is_some_and(|p| p.selected);
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.caption;
            st.pad_x = 9.0;
            st.radius = pill_h * 0.5;
            if active {
                st.fill = accent.with_alpha(0.20);
                st.border = theme.focus_ring(accent);
                st.text_color = theme.text.primary;
                st.bold = true;
            } else {
                st.fill = theme.starfield.card_fill;
                st.border = theme.starfield.glass_border.with_alpha(0.55);
            }
            let pw = measure_pill_width(lbl, st, theme);
            if right_limit - pw < top_bar.x + 180.0 {
                break;
            }
            right_limit -= pw;
            let pr = Rect::new(right_limit, pill_y, pw, pill_h);
            draw_pill(dl, pr, lbl, st, theme);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_PARAM_ROW,
                    index: idx,
                },
                HitShape::Rect(pr),
            );
            right_limit -= 5.0;
        }
    }

    // 2. Left-aligned compact live numeric readouts (`Cut`, `Res`, `Drive`, `Mix` + optional Mod Peak).
    let mut lx = top_bar.x;
    if is_filter {
        let param_picks: [(usize, &str); 4] = [(1, "Cut"), (2, "Res"), (3, "Drive"), (6, "Mix")];
        for (p_idx, short_lbl) in param_picks {
            let Some(p) = dsp.params.get(p_idx) else {
                continue;
            };
            let txt = format!("{short_lbl} {}", p.value_label);
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.caption;
            st.pad_x = 8.0;
            st.radius = pill_h * 0.5;
            st.fill = if p.selected {
                theme.tint_surface(accent, 0.34)
            } else {
                theme.starfield.card_fill
            };
            st.border = if p.selected {
                theme.focus_ring(accent)
            } else if p.modulated {
                theme.accent.modulation.with_alpha(0.65)
            } else {
                theme.starfield.glass_border.with_alpha(0.50)
            };
            st.text_color = if p.modulated {
                theme.accent.modulation
            } else if p.selected {
                theme.text.primary
            } else {
                theme.text.secondary
            };
            st.bold = p.selected || p.modulated;
            let pw = measure_pill_width(&txt, st, theme);
            if lx + pw > right_limit - 8.0 {
                break;
            }
            let pr = Rect::new(lx, pill_y, pw, pill_h);
            draw_pill(dl, pr, &txt, st, theme);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_PARAM_ROW,
                    index: p_idx as u32,
                },
                HitShape::Rect(pr),
            );
            lx += pw + 5.0;
        }
    } else {
        for (i, readout) in dsp.readouts.iter().enumerate() {
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.caption;
            st.pad_x = 8.0;
            st.radius = pill_h * 0.5;
            st.fill = theme.starfield.card_fill;
            st.border = theme.starfield.glass_border.with_alpha(0.50);
            st.text_color = if i == 0 { accent } else { theme.text.secondary };
            let pw = measure_pill_width(readout, st, theme);
            if lx + pw > right_limit - 8.0 {
                break;
            }
            draw_pill(dl, Rect::new(lx, pill_y, pw, pill_h), readout, st, theme);
            lx += pw + 5.0;
        }
    }
    if let Some(ref_lbl) = &dsp.reference_label {
        let mut rst = PillStyle::badge(theme.accent.modulation, theme);
        rst.font_size = ui.font.micro;
        rst.pad_x = 7.0;
        rst.radius = pill_h * 0.5;
        let rw = measure_pill_width(ref_lbl, rst, theme);
        if lx + rw <= right_limit - 6.0 {
            draw_pill(
                dl,
                Rect::new(lx, pill_y + 1.0, rw, pill_h - 2.0),
                ref_lbl,
                rst,
                theme,
            );
        }
    }

    // 3. Full-Stage 2D Bode & Spectrum Plot (~92% of Lens stage).
    dl.quad(
        stage_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let y_gutter_w = 40.0;
    let x_gutter_h = 20.0;
    let plot = Rect::new(
        stage_rect.x + y_gutter_w,
        stage_rect.y + 10.0,
        (stage_rect.w - y_gutter_w - 14.0).max(80.0),
        (stage_rect.h - x_gutter_h - 16.0).max(60.0),
    );

    // Calibrated Y-axis dB gridlines & labels.
    let db_ticks: &[(&str, f32)] = if is_filter {
        // Filter plot range `-36 dB .. +18 dB` (`span = 54 dB`).
        &[
            ("+18dB", 1.0),
            ("+12dB", 48.0 / 54.0),
            ("0dB", 36.0 / 54.0),
            ("-12dB", 24.0 / 54.0),
            ("-24dB", 12.0 / 54.0),
            ("-36dB", 0.0),
        ]
    } else {
        // EQ plot range `-18 dB .. +18 dB` (`span = 36 dB`).
        &[
            ("+18dB", 1.0),
            ("+9dB", 0.75),
            ("0dB", 0.50),
            ("-9dB", 0.25),
            ("-18dB", 0.0),
        ]
    };
    for &(lbl, norm) in db_ticks {
        let gy = plot.bottom() - plot.h * norm;
        let is_zero = lbl == "0dB";
        dl.fill(
            Rect::new(plot.x, gy, plot.w, 1.0),
            if is_zero {
                theme.border.grid_bar.with_alpha(0.68)
            } else {
                theme.border.grid_step.with_alpha(0.55)
            },
        );
        draw_mono_text(
            dl,
            Rect::new(stage_rect.x + 4.0, gy - 6.0, y_gutter_w - 8.0, 12.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.2),
            is_zero,
            if is_zero {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            theme,
        );
    }

    // Calibrated X-axis log frequency gridlines & labels (`20 Hz .. 20 kHz`).
    let log_span = (20_000.0_f32 / 20.0_f32).ln();
    for (hz, lbl) in [
        (30.0_f32, "30Hz"),
        (100.0, "100Hz"),
        (300.0, "300Hz"),
        (1_000.0, "1k"),
        (3_000.0, "3k"),
        (10_000.0, "10k"),
    ] {
        let u = ((hz / 20.0).ln() / log_span).clamp(0.0, 1.0);
        let gx = plot.x + plot.w * u;
        dl.fill(
            Rect::new(gx, plot.y, 1.0, plot.h),
            theme.border.grid_step.with_alpha(0.50),
        );
        draw_mono_text(
            dl,
            Rect::new(gx - 22.0, plot.bottom() + 4.0, 44.0, 14.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.2),
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    }

    // Clipped plot interior: modulation band -> harmonic spectrum bars -> Bode curve -> crosshair -> 2D handle!
    let mut focal = plot.center();
    dl.with_clip(plot, |dl| {
        // 3a. Soft vertical violet modulation sweep band around cutoff handle (or spanning mod peak).
        if let Some(h0) = dsp.handles.first() {
            let hx = plot.x + plot.w * h0.x_norm.clamp(0.0, 1.0);
            let band_w = (plot.w * 0.028).clamp(14.0, 30.0);
            let band_x = (hx - band_w * 0.35).clamp(plot.x, (plot.right() - band_w).max(plot.x));
            dl.quad(
                Rect::new(band_x, plot.y, band_w, plot.h),
                QuadStyle::solid(theme.starfield.lens_mod_band),
            );
        }

        // 3b. Translucent warm harmonic spectrum bars shaped by the live Bode filter rolloff!
        let bars = 30_usize;
        let gap = 5.0_f32;
        let bw = ((plot.w - gap * (bars.saturating_sub(1) as f32)) / bars as f32).max(2.0);
        let live_energy: f32 = if v.live_waveform.is_empty() {
            0.78
        } else {
            let rms = (v.live_waveform.iter().map(|s| s * s).sum::<f32>()
                / v.live_waveform.len() as f32)
                .sqrt();
            (0.45 + rms * 0.85).clamp(0.45, 1.0)
        };
        for i in 0..bars {
            let u = i as f32 / (bars.saturating_sub(1).max(1) as f32);
            let curve_idx = ((u * (v.curve_samples.len().saturating_sub(1) as f32)).round()
                as usize)
                .min(v.curve_samples.len().saturating_sub(1));
            let c_norm = v
                .curve_samples
                .get(curve_idx)
                .map_or(0.3, |pt| pt[1].clamp(0.0, 1.0));
            let harmonic = 0.24 + 0.56 * ((u * 10.5 + 0.45).sin().abs()) * (1.0 - u * 0.30);
            let h = (plot.h * (c_norm * harmonic * live_energy * 0.78)).clamp(2.0, plot.h * 0.74);
            let bx = plot.x + i as f32 * (bw + gap);
            dl.quad(
                Rect::new(bx, plot.bottom() - h, bw, h),
                QuadStyle::solid(accent.with_alpha(0.18)).with_radius(1.5),
            );
        }

        // 3c. Optional subtle violet modulation peak curve.
        if dsp.reference_samples.len() >= 2 {
            let ref_pts = build_curve_pts(plot, &dsp.reference_samples);
            if ref_pts.len() >= 2 {
                dl.polyline(
                    &ref_pts,
                    1.8,
                    theme.dimmed(theme.accent.modulation, 0.52),
                    theme.glow.override_bar * 0.35,
                    None,
                );
            }
        }

        // 3d. Warm shaded 2D Bode response curve.
        let pts = build_curve_pts(plot, &v.curve_samples);
        if pts.len() >= 2 {
            dl.polyline(
                &pts,
                2.8,
                accent,
                theme.glow.scope,
                Some((plot.bottom(), 0.24)),
            );
        }

        // 3e. Dashed crosshair & glowing circular 2D handle(s).
        for (idx, h) in dsp.handles.iter().enumerate() {
            let hx = plot.x + plot.w * h.x_norm.clamp(0.0, 1.0);
            let hy = plot.bottom() - plot.h * h.y_norm.clamp(0.0, 1.0);
            let hcol = if h.selected {
                theme.accent.edit
            } else {
                accent
            };
            if h.selected || dsp.handles.len() == 1 {
                focal = [hx, hy];
                draw_dashed_line(
                    dl,
                    [plot.x, hy],
                    [plot.right(), hy],
                    1.0,
                    hcol.with_alpha(0.32),
                    4.0,
                    5.0,
                );
                draw_dashed_line(
                    dl,
                    [hx, plot.y],
                    [hx, plot.bottom()],
                    1.0,
                    hcol.with_alpha(0.32),
                    4.0,
                    5.0,
                );
            }
            let r = if h.selected || dsp.handles.len() == 1 {
                8.5
            } else {
                6.0
            };
            dl.quad(
                Rect::new(hx - r, hy - r, r * 2.0, r * 2.0),
                QuadStyle::solid(hcol)
                    .with_radius(r)
                    .with_border(theme.text.primary, 2.0)
                    .with_emissive(if h.selected { 0.42 } else { 0.20 }),
            );
            if dsp.handles.len() > 1 && h.selected {
                let mut st = PillStyle::badge(hcol, theme);
                st.font_size = ui.font.micro;
                let bw = measure_pill_width(&h.label, st, theme);
                let bx = (hx - bw * 0.5).clamp(plot.x + 4.0, (plot.right() - bw - 4.0).max(plot.x));
                let by = if hy - 28.0 >= plot.y + 4.0 {
                    hy - 28.0
                } else {
                    (hy + 12.0).min(plot.bottom() - 20.0)
                };
                draw_pill(dl, Rect::new(bx, by, bw, 18.0), &h.label, st, theme);
            }
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_2D_POINT,
                    index: idx as u32,
                },
                HitShape::Circle {
                    center: [hx, hy],
                    radius: LENS_HANDLE_HIT_R_PX + 4.0,
                },
            );
        }
    });

    draw_mono_text(
        dl,
        footer_rect,
        if is_filter {
            "Drag 2D Handle (X = Cutoff 20Hz..20kHz log, Y = Resonance) · h/l Param · k/j Sculpt · e Sculpt · u Undo"
        } else {
            "Drag EQ Band Handles (X = Freq 20Hz..20kHz log, Y = ±18 dB) · h/l Band · k/j Gain · e Sculpt · u Undo"
        },
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        theme,
    );

    focal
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

/// Named SPOT geometry fractions for the Master Out Multi-Bus Soundstage & Console Lens.
const MASTER_UPPER_H_FRAC: f32 = 0.62;
const MASTER_STAGE_W_FRAC: f32 = 0.56;
const MASTER_RAIL_GAP_PX: f32 = 10.0;
const MASTER_STRIP_GAP_PX: f32 = 7.0;
const MASTER_ORB_BASE_R_PX: f32 = 8.5;
const MASTER_ORB_SEL_R_PX: f32 = 10.0;
const MASTER_FADER_CAP_W_PX: f32 = 26.0;
const MASTER_FADER_CAP_H_PX: f32 = 12.0;

/// Named SPOT geometry fractions for the 3-Zone Group / Return Bus Confluence Channel Strip.
const BUS_FEEDERS_W_FRAC: f32 = 0.38;
const BUS_CENTER_W_FRAC: f32 = 0.34;
const BUS_STAGE_H_FRAC: f32 = 0.44;
const BUS_FADER_ZONE_H_FRAC: f32 = 0.54;

struct BusLensParams<'a> {
    role: BusRole,
    controls_hint: &'a str,
    gain_norm: f32,
    gain_label: &'a str,
    pan_norm: f32,
    width_norm: f32,
    muted: bool,
    solo: bool,
    peak_norm: [f32; 2],
    peak_hold_norm: [f32; 2],
    hot: bool,
    clipped: bool,
    gr_db: f32,
    gr_hold_db: f32,
    ceiling_db: f32,
    stereo_correlation: f32,
    master_selected: bool,
    destination_label: Option<&'a str>,
    sends: &'a [BusSendView],
    bus_strips: &'a [BusStripMixView],
    feeders: &'a [BusFeederView],
    inserts: &'a [BusInsertBadgeView],
}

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
            muted,
            solo,
            peak_norm,
            peak_hold_norm,
            hot,
            clipped,
            gr_db,
            gr_hold_db,
            ceiling_db,
            stereo_correlation,
            master_selected,
            destination_label,
            sends,
            bus_strips,
            feeders,
            inserts,
            ..
        } => {
            let p = BusLensParams {
                role: *role,
                controls_hint,
                gain_norm: *gain_norm,
                gain_label,
                pan_norm: *pan_norm,
                width_norm: *width_norm,
                muted: *muted,
                solo: *solo,
                peak_norm: *peak_norm,
                peak_hold_norm: *peak_hold_norm,
                hot: *hot,
                clipped: *clipped,
                gr_db: *gr_db,
                gr_hold_db: *gr_hold_db,
                ceiling_db: *ceiling_db,
                stereo_correlation: *stereo_correlation,
                master_selected: *master_selected,
                destination_label: destination_label.as_deref(),
                sends,
                bus_strips,
                feeders,
                inserts,
            };
            if *role == BusRole::Master {
                draw_master_soundstage_console(dl, body, &p, ui, theme)
            } else {
                draw_bus_confluence_strip(dl, body, &p, accent, ui, theme)
            }
        }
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

#[inline]
fn bus_channel_accent(role: BusRole, idx: usize, theme: &Theme) -> Color {
    match role {
        BusRole::Master => theme.accent.playhead,
        BusRole::Return => theme.accent.modulation,
        BusRole::Group => theme.track_color(idx),
    }
}

#[inline]
fn format_pan_short(pan_signed: f32) -> String {
    let pct = (pan_signed.clamp(-1.0, 1.0) * 100.0).round() as i32;
    if pct.abs() <= 1 {
        "C".to_string()
    } else if pct < 0 {
        format!("L{}", -pct)
    } else {
        format!("R{pct}")
    }
}

/// Draw sweeping curved left/right stereo width wings centered at `(cx, cy)`.
#[allow(clippy::too_many_arguments)]
fn draw_stereo_width_wings(
    dl: &mut DisplayList,
    cx: f32,
    cy: f32,
    wing_rx: f32,
    wing_ry: f32,
    color: Color,
    stroke_w: f32,
    emissive: f32,
) {
    if wing_rx < 6.0 || wing_ry < 4.0 {
        return;
    }
    const SEGMENTS: usize = 10;
    let mut left_arc = Vec::with_capacity(SEGMENTS + 1);
    let mut right_arc = Vec::with_capacity(SEGMENTS + 1);
    for i in 0..=SEGMENTS {
        let t = i as f32 / SEGMENTS as f32;
        let a_right = -0.68 + t * 1.36;
        right_arc.push((cx + wing_rx * a_right.cos(), cy + wing_ry * a_right.sin()));
        let a_left = PI - 0.68 + t * 1.36;
        left_arc.push((cx + wing_rx * a_left.cos(), cy + wing_ry * a_left.sin()));
    }
    dl.polyline(&left_arc, stroke_w, color, emissive, None);
    dl.polyline(&right_arc, stroke_w, color, emissive, None);
}

/// Draw a dashed straight line segment cleanly between `a` and `b`.
fn draw_dashed_line(
    dl: &mut DisplayList,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: Color,
    dash_px: f32,
    gap_px: f32,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.hypot(dy);
    if len < 1.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let step = (dash_px + gap_px).max(2.0);
    let mut t = 0.0_f32;
    while t < len {
        let t1 = (t + dash_px).min(len);
        dl.polyline(
            &[
                (a[0] + ux * t, a[1] + uy * t),
                (a[0] + ux * t1, a[1] + uy * t1),
            ],
            width,
            color,
            0.0,
            None,
        );
        t += step;
    }
}

/// Draw calibrated dual-ballistic L/R vertical Peak+RMS meters with optional dBFS tick gutter.
#[allow(clippy::too_many_arguments)]
fn draw_calibrated_lr_meters(
    dl: &mut DisplayList,
    rect: Rect,
    peak_norm: [f32; 2],
    hold_norm: [f32; 2],
    hot: bool,
    clipped: bool,
    show_scale: bool,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let scale_w = if show_scale { 28.0 } else { 0.0 };
    let label_h = 15.0;
    let meter_h = (rect.h - label_h - 4.0).max(24.0);
    let meter_x = rect.x + scale_w;
    let meter_w = (rect.w - scale_w).max(16.0);
    let bar_gap = 5.0_f32.min(meter_w * 0.16);
    let bar_w = ((meter_w - bar_gap) * 0.5).max(5.0);

    let ticks = meter_db_scale_ticks();
    if show_scale {
        for (lbl, norm) in ticks {
            let ty = rect.y + meter_h * (1.0 - norm.clamp(0.0, 1.0));
            let is_zero = lbl == "0";
            draw_mono_text(
                dl,
                Rect::new(rect.x, ty - 6.0, scale_w - 4.0, 12.0),
                lbl,
                ui.font.micro.clamp(7.5, 9.2),
                is_zero,
                if is_zero {
                    theme.text.primary
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
                theme,
            );
            dl.fill(
                Rect::new(meter_x - 3.0, ty, 3.0, 1.0),
                if is_zero {
                    theme.meter.zero_db.with_alpha(0.65)
                } else {
                    theme.border.grid_beat
                },
            );
        }
    }

    for (ch, (lbl, pk, hold)) in [
        ("L", peak_norm[0], hold_norm[0]),
        ("R", peak_norm[1], hold_norm[1]),
    ]
    .into_iter()
    .enumerate()
    {
        let bx = meter_x + ch as f32 * (bar_w + bar_gap);
        let track = Rect::new(bx, rect.y, bar_w, meter_h);
        draw_meter_bar(
            dl,
            track,
            MeterBarSpec {
                level_norm: pk,
                hold_norm: hold,
                hot,
                clipped,
            },
            theme,
        );
        // Inner RMS ballistic core highlight (`~0.76 * peak`) giving studio dual-ballistic depth.
        let rms = (pk * 0.76).clamp(0.0, 1.0);
        if rms > 0.03 && bar_w >= 8.0 {
            let inner = track.inset(2.5, 1.0);
            let rh = inner.h * rms;
            let rms_col = if clipped {
                theme.meter.clip.brighten(0.25)
            } else if hot {
                theme.meter.hot.brighten(0.22)
            } else {
                theme.text.primary.with_alpha(0.22)
            };
            dl.rounded(
                Rect::new(inner.x, inner.bottom() - rh, inner.w, rh.max(2.0)),
                rms_col,
                1.0,
            );
        }
        draw_mono_text(
            dl,
            Rect::new(bx - 3.0, track.bottom() + 2.0, bar_w + 6.0, label_h),
            lbl,
            ui.font.micro,
            true,
            theme.text.secondary,
            TextAlign::Center,
            theme,
        );
    }
}

/// Draw a calibrated vertical studio fader with unity `0 dB` detent tick, tactile cap, and readout.
#[allow(clippy::too_many_arguments)]
fn draw_vertical_fader(
    dl: &mut DisplayList,
    rect: Rect,
    gain_norm: f32,
    gain_label: &str,
    accent: Color,
    selected: bool,
    hit_index: u32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let label_h = 16.0;
    let track_top = rect.y + 4.0;
    let track_h = (rect.h - label_h - 10.0).max(28.0);
    let cx = rect.center()[0];
    let groove_w = 5.0;
    let groove = Rect::new(cx - groove_w * 0.5, track_top, groove_w, track_h);

    // Subtle console calibration tick marks flanking the fader slot.
    let unity_y = track_top + track_h * (1.0 - CHANNEL_GAIN_UNITY_NORM);
    for (_, norm) in meter_db_scale_ticks() {
        let ty = track_top + track_h * (1.0 - norm.clamp(0.0, 1.0));
        let is_unity = (norm - CHANNEL_GAIN_UNITY_NORM).abs() < 0.01;
        let tw = if is_unity { 8.0 } else { 4.5 };
        let col = if is_unity {
            theme.meter.zero_db.with_alpha(0.75)
        } else {
            theme.border.grid_bar.with_alpha(0.55)
        };
        dl.fill(Rect::new(cx - groove_w * 0.5 - tw - 3.0, ty, tw, 1.0), col);
        dl.fill(Rect::new(cx + groove_w * 0.5 + 3.0, ty, tw, 1.0), col);
    }

    dl.quad(
        groove,
        QuadStyle::solid(theme.meter.track_bg)
            .with_radius(2.5)
            .with_border(theme.border.subtle, 0.9),
    );
    let clamped = gain_norm.clamp(0.0, 1.0);
    let fill_h = (track_h * clamped).max(2.0);
    dl.quad(
        Rect::new(
            groove.x + 1.0,
            groove.bottom() - fill_h,
            groove.w - 2.0,
            fill_h,
        ),
        QuadStyle::solid(accent.with_alpha(if selected { 0.92 } else { 0.70 })).with_radius(1.5),
    );
    // Unity hairline across groove.
    dl.fill(
        Rect::new(cx - 10.0, unity_y, 20.0, 1.0),
        theme.meter.zero_db.with_alpha(0.35),
    );

    // Machined tactile fader cap.
    let cap_w = MASTER_FADER_CAP_W_PX.min((rect.w - 4.0).max(16.0));
    let cap_h = MASTER_FADER_CAP_H_PX;
    let cap_cy = (track_top + track_h * (1.0 - clamped))
        .clamp(track_top + cap_h * 0.5, track_top + track_h - cap_h * 0.5);
    let cap_rect = Rect::new(cx - cap_w * 0.5, cap_cy - cap_h * 0.5, cap_w, cap_h);
    dl.quad_full(
        cap_rect,
        QuadStyle {
            color_top: if selected {
                theme.tint_surface(accent, 0.42)
            } else {
                theme.surface.elevated
            },
            color_bottom: theme.surface.recessed,
            radius: 3.5,
            border_color: if selected {
                theme.focus_ring(accent)
            } else {
                theme.border.hairline
            },
            border_width: if selected { 1.4 } else { 1.0 },
            emissive: if selected { 0.16 } else { 0.0 },
            hatch_period: 0.0,
        },
    );
    dl.fill(
        Rect::new(
            cap_rect.x + 3.0,
            cap_cy - 0.5,
            (cap_rect.w - 6.0).max(4.0),
            1.5,
        ),
        accent,
    );

    draw_mono_text(
        dl,
        Rect::new(rect.x, track_top + track_h + 4.0, rect.w, label_h),
        gain_label,
        ui.font.micro,
        selected,
        if selected {
            theme.text.primary
        } else {
            theme.text.secondary
        },
        TextAlign::Center,
        theme,
    );

    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_FADER,
            index: hit_index,
        },
        HitShape::Rect(Rect::new(rect.x, track_top, rect.w, track_h)),
    );
}

fn draw_bus_top_readout_strip(
    dl: &mut DisplayList,
    top_strip: Rect,
    p: &BusLensParams<'_>,
    role_col: Color,
    extra_pill: Option<String>,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let pan_signed = (p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0);
    let pan_str = format!("Pan {}", format_pan_short(pan_signed));
    let role_badge = match p.role {
        BusRole::Master => "MASTER SOUNDSTAGE & CONSOLE",
        BusRole::Group => "GROUP BUS CONFLUENCE",
        BusRole::Return => "FX RETURN CONFLUENCE",
    };

    let (status_lbl, status_col) = if p.clipped {
        ("!CLIP", theme.meter.clip)
    } else if p.hot {
        ("HOT (>0 dBFS)", theme.meter.hot)
    } else {
        ("HEADROOM OK", theme.meter.mid)
    };
    let mut s_st = PillStyle::solid_accent(status_col, 0.12, theme);
    s_st.font_size = ui.font.micro;
    s_st.pad_x = 8.0;
    s_st.radius = 10.0;
    let sw = measure_pill_width(status_lbl, s_st, theme);
    let status_x = top_strip.right() - sw;
    draw_pill(
        dl,
        Rect::new(status_x, top_strip.y + 3.0, sw, 19.0),
        status_lbl,
        s_st,
        theme,
    );

    let mut pills: Vec<(String, Color, bool)> = vec![
        (role_badge.to_string(), role_col, true),
        (format!("Gain {}", p.gain_label), theme.text.primary, false),
        (pan_str, theme.text.secondary, false),
        (
            format!("Width {:.0}%", p.width_norm * 200.0),
            theme.text.secondary,
            false,
        ),
        (p.controls_hint.to_string(), role_col, false),
    ];
    if let Some(extra) = extra_pill {
        pills.push((extra, theme.accent.edit, false));
    }

    let mut sx = top_strip.x;
    for (lbl, col, filled) in pills {
        let mut st = if filled {
            PillStyle::solid_accent(col, 0.14, theme)
        } else {
            PillStyle::subtle(theme)
        };
        st.font_size = ui.font.caption;
        st.pad_x = 8.0;
        st.radius = 10.5;
        if !filled {
            st.fill = theme.starfield.card_fill;
            st.border = theme.starfield.glass_border.with_alpha(0.55);
            st.text_color = col;
        }
        let pw = measure_pill_width(&lbl, st, theme);
        if sx + pw > status_x - 8.0 {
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
}

/// Master Out Lens — High-Density Multi-Bus Spatial Soundstage & Console:
/// - Top Left (~56%): Multi-Bus Spatial Soundstage Field plotting every upstream Group/Return bus
/// - Top Right (~44%): Calibrated Dual-Ballistic L/R Meters, Stereo Correlation, Master Fader & Limiter GR
/// - Bottom Rail (~34%): Full-width Glass Console Strips for every upstream Bus + pinned Master strip
fn draw_master_soundstage_console(
    dl: &mut DisplayList,
    body: Rect,
    p: &BusLensParams<'_>,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let role_col = theme.accent.playhead;
    let (top_strip, main_area) = body.split_top(26.0);
    let footer_h = 16.0;
    let console = Rect::new(
        main_area.x,
        main_area.y + 6.0,
        main_area.w,
        (main_area.h - footer_h - 10.0).max(160.0),
    );
    let footer_rect = Rect::new(main_area.x, console.bottom() + 4.0, main_area.w, footer_h);

    let sel_summary = p
        .bus_strips
        .iter()
        .find(|b| b.selected)
        .map(|b| format!("Selected: {}", b.name))
        .unwrap_or_else(|| "Selected: Master".to_string());
    draw_bus_top_readout_strip(dl, top_strip, p, role_col, Some(sel_summary), ui, theme);

    let upper_h = (console.h * MASTER_UPPER_H_FRAC).round();
    let lower_h = (console.h - upper_h - MASTER_RAIL_GAP_PX).max(110.0);
    let upper_rect = Rect::new(console.x, console.y, console.w, upper_h);
    let rail_rect = Rect::new(
        console.x,
        upper_rect.bottom() + MASTER_RAIL_GAP_PX,
        console.w,
        lower_h,
    );

    let stage_w = (upper_rect.w * MASTER_STAGE_W_FRAC).round();
    let stage_rect = Rect::new(upper_rect.x, upper_rect.y, stage_w, upper_rect.h);
    let master_panel = Rect::new(
        stage_rect.right() + LENS_COLUMN_GAP_PX,
        upper_rect.y,
        (upper_rect.w - stage_w - LENS_COLUMN_GAP_PX).max(200.0),
        upper_rect.h,
    );

    // -------------------------------------------------------------------------
    // 1. Top Left (~56%): Multi-Bus Spatial Soundstage Field
    // -------------------------------------------------------------------------
    dl.quad(
        stage_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let stage_hdr = Rect::new(
        stage_rect.x + 12.0,
        stage_rect.y + 6.0,
        stage_rect.w - 24.0,
        15.0,
    );
    draw_mono_text(
        dl,
        stage_hdr,
        &format!(
            "MULTI-BUS SPATIAL SOUNDSTAGE ({} UPSTREAM BUSES)",
            p.bus_strips.len()
        ),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        stage_hdr,
        "X: Pan L..R · Y: Gain dB · Wings: Width",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Right,
        theme,
    );

    let field = Rect::new(
        stage_rect.x + 34.0,
        stage_rect.y + 24.0,
        (stage_rect.w - 48.0).max(80.0),
        (stage_rect.h - 40.0).max(60.0),
    );
    let center_x = field.center()[0];

    // Calibrated horizontal dB grid lines (`+6`, `0`, `-6`, `-12`, `-24`) + vertical Pan L/C/R axes.
    for (lbl, norm) in meter_db_scale_ticks() {
        if lbl == "-3" || lbl == "-48" {
            continue;
        }
        let gy = field.bottom() - field.h * norm.clamp(0.0, 1.0);
        let is_zero = lbl == "0";
        dl.fill(
            Rect::new(field.x, gy, field.w, 1.0),
            if is_zero {
                theme.border.grid_bar.with_alpha(0.65)
            } else {
                theme.border.grid_step.with_alpha(0.55)
            },
        );
        draw_mono_text(
            dl,
            Rect::new(stage_rect.x + 4.0, gy - 6.0, 26.0, 12.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.0),
            is_zero,
            if is_zero {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            theme,
        );
    }
    for (frac, lbl) in [
        (0.0, "L100"),
        (0.25, "L50"),
        (0.5, "C"),
        (0.75, "R50"),
        (1.0, "R100"),
    ] {
        let gx = field.x + field.w * frac;
        if (frac - 0.5).abs() < 0.01 {
            draw_dashed_line(
                dl,
                [gx, field.y],
                [gx, field.bottom()],
                1.0,
                theme.border.grid_bar.with_alpha(0.55),
                4.0,
                4.0,
            );
        } else {
            dl.fill(
                Rect::new(gx, field.y, 1.0, field.h),
                theme.border.grid_step.with_alpha(0.35),
            );
        }
        draw_mono_text(
            dl,
            Rect::new(gx - 18.0, field.bottom() + 2.0, 36.0, 12.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.0),
            (frac - 0.5).abs() < 0.01,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    }

    // Plot every upstream Group/Return bus as a Stereo Orb with collision-aware label placement.
    let mut focal = [center_x, field.center()[1]];
    let mut placed_labels: Vec<Rect> = Vec::new();
    let pad_x = 18.0_f32.min(field.w * 0.12);
    let pad_y = 12.0_f32.min(field.h * 0.12);
    let mut orb_centers: Vec<[f32; 2]> = p
        .bus_strips
        .iter()
        .map(|strip| {
            let pan_u = ((strip.pan + 1.0) * 0.5).clamp(0.0, 1.0);
            let ox = field.x + pad_x + (field.w - pad_x * 2.0) * pan_u;
            let oy = field.bottom()
                - pad_y
                - (field.h - pad_y * 2.0) * strip.gain_norm.clamp(0.04, 0.96);
            [ox, oy]
        })
        .collect();

    // Gentle deterministic visual separation if two buses sit at nearly identical (pan, gain).
    for i in 0..orb_centers.len() {
        for j in (i + 1)..orb_centers.len() {
            let dx = orb_centers[j][0] - orb_centers[i][0];
            let dy = orb_centers[j][1] - orb_centers[i][1];
            let dist = dx.hypot(dy);
            if dist < 28.0 {
                let sign = if (j % 2) == 0 { 1.0 } else { -1.0 };
                let spread = (28.0 - dist) * 0.58 + 7.0;
                orb_centers[j][0] = (orb_centers[j][0] + sign * spread)
                    .clamp(field.x + pad_x, field.right() - pad_x);
                orb_centers[j][1] = (orb_centers[j][1] + if j % 3 == 0 { -8.0 } else { 8.0 })
                    .clamp(field.y + pad_y, field.bottom() - pad_y);
            }
        }
    }

    // Pass 1: Draw all Stereo Orbs, halos, width wings, and hit circles; collect orb clear boxes.
    let mut orb_obstacles: Vec<Rect> = Vec::with_capacity(p.bus_strips.len());
    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(orb_centers.iter()).enumerate() {
        let base_col = bus_channel_accent(strip.role, idx, theme);
        let col = if strip.muted {
            theme.badges.bypass
        } else {
            base_col
        };
        let peak = strip.peak_l.max(strip.peak_r).clamp(0.0, 1.0);
        let orb_r = if strip.selected {
            MASTER_ORB_SEL_R_PX
        } else {
            MASTER_ORB_BASE_R_PX
        };

        // Live RMS halo pulse scaled by bus peak level.
        let halo_r = orb_r + 6.0 + peak * 18.0;
        dl.quad(
            Rect::new(ox - halo_r, oy - halo_r, halo_r * 2.0, halo_r * 2.0),
            QuadStyle::solid(col.with_alpha(if strip.muted {
                0.05
            } else {
                0.11 + peak * 0.10
            }))
            .with_radius(halo_r),
        );

        // Curved horizontal stereo width wings (`Width %`).
        let wing_rx = (orb_r + 6.0 + strip.width.clamp(0.0, 2.0) * 20.0).min(field.w * 0.24);
        let wing_ry = (orb_r + 5.0 + strip.width.clamp(0.0, 2.0) * 5.0).min(28.0);
        draw_stereo_width_wings(
            dl,
            ox,
            oy,
            wing_rx,
            wing_ry,
            col.with_alpha(if strip.selected { 0.88 } else { 0.55 }),
            if strip.selected { 1.8 } else { 1.3 },
            if strip.selected { 0.22 } else { 0.0 },
        );

        // Selection ring or Solo ring around active orb.
        if strip.selected || strip.solo {
            let sel_r = orb_r + 4.5;
            dl.quad(
                Rect::new(ox - sel_r, oy - sel_r, sel_r * 2.0, sel_r * 2.0),
                QuadStyle::solid(Color::TRANSPARENT)
                    .with_radius(sel_r)
                    .with_border(
                        if strip.solo {
                            theme.accent.warning_key
                        } else {
                            theme.text.primary
                        },
                        1.5,
                    ),
            );
        }

        // Core Stereo Orb.
        dl.quad(
            Rect::new(ox - orb_r, oy - orb_r, orb_r * 2.0, orb_r * 2.0),
            QuadStyle::solid(col)
                .with_radius(orb_r)
                .with_border(
                    theme
                        .text
                        .primary
                        .with_alpha(if strip.selected { 0.95 } else { 0.65 }),
                    1.5,
                )
                .with_emissive(if strip.muted {
                    0.0
                } else if strip.selected {
                    0.34
                } else {
                    0.18
                }),
        );

        let clear_r = orb_r + 8.0;
        orb_obstacles.push(Rect::new(
            ox - clear_r,
            oy - clear_r,
            clear_r * 2.0,
            clear_r * 2.0,
        ));

        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_2D_POINT,
                index: idx as u32,
            },
            HitShape::Circle {
                center: [ox, oy],
                radius: orb_r + 8.0,
            },
        );
        if strip.selected {
            focal = [ox, oy];
        }
    }

    // Pass 2: Place all orb label pills cleanly outside EVERY orb and every other label pill.
    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(orb_centers.iter()).enumerate() {
        let base_col = bus_channel_accent(strip.role, idx, theme);
        let col = if strip.muted {
            theme.badges.bypass
        } else {
            base_col
        };
        let orb_r = if strip.selected {
            MASTER_ORB_SEL_R_PX
        } else {
            MASTER_ORB_BASE_R_PX
        };
        let pill_txt = format!(
            "{} · {}",
            crate::display::trim_label(&strip.name, 12),
            strip.gain_label
        );
        let mut lbl_st = PillStyle::subtle(theme);
        lbl_st.font_size = ui.font.micro.clamp(8.0, 9.6);
        lbl_st.pad_x = 6.0;
        lbl_st.radius = 7.5;
        lbl_st.fill = theme.starfield.card_fill;
        lbl_st.border = col.with_alpha(if strip.selected { 0.92 } else { 0.45 });
        lbl_st.text_color = if strip.selected {
            theme.text.primary
        } else {
            theme.text.secondary
        };
        lbl_st.bold = strip.selected;
        let lw = measure_pill_width(&pill_txt, lbl_st, theme);
        let lh = 16.0;
        let min_x = field.x + 2.0;
        let max_x = (field.right() - lw - 2.0).max(min_x);
        let min_y = field.y + 2.0;
        let max_y = (field.bottom() - lh - 2.0).max(min_y);

        let gap_y = orb_r + 9.0;
        let gap_x = orb_r + 14.0;
        let candidates: [(f32, f32); 10] = [
            (ox - lw * 0.5, oy - gap_y - lh),
            (ox - lw * 0.5, oy + gap_y),
            (ox - lw - gap_x, oy - lh * 0.5),
            (ox + gap_x, oy - lh * 0.5),
            (ox - lw - gap_x * 0.4, oy - gap_y - lh - 12.0),
            (ox + gap_x * 0.4, oy - gap_y - lh - 12.0),
            (ox - lw - gap_x * 0.4, oy + gap_y + 12.0),
            (ox + gap_x * 0.4, oy + gap_y + 12.0),
            (ox - lw * 0.5, oy - gap_y - lh * 2.0 - 12.0),
            (ox - lw * 0.5, oy + gap_y + lh + 12.0),
        ];

        let mut best_lr = Rect::new(
            (ox - lw * 0.5).clamp(min_x, max_x),
            (oy + gap_y).clamp(min_y, max_y),
            lw,
            lh,
        );
        let mut best_score = f32::INFINITY;
        for (cx_try, cy_try) in candidates {
            let cand = Rect::new(
                cx_try.clamp(min_x, max_x),
                cy_try.clamp(min_y, max_y),
                lw,
                lh,
            );
            let mut penalty = 0.0_f32;
            for ob in &orb_obstacles {
                let inter = cand.intersect(*ob);
                if !inter.is_empty() {
                    penalty += 10_000.0 + inter.w * inter.h;
                }
            }
            for pl in &placed_labels {
                let padded = Rect::new(pl.x - 2.0, pl.y - 2.0, pl.w + 4.0, pl.h + 4.0);
                let inter = cand.intersect(padded);
                if !inter.is_empty() {
                    penalty += 5_000.0 + inter.w * inter.h;
                }
            }
            let [lcx, lcy] = cand.center();
            let dist = (lcx - ox).hypot(lcy - oy);
            let score = penalty + dist;
            if score < best_score {
                best_score = score;
                best_lr = cand;
            }
        }

        // Draw a delicate leader tether whenever the collision-free label sits away from the orb rim.
        let [lcx, lcy] = best_lr.center();
        let ldist = (lcx - ox).hypot(lcy - oy);
        if ldist > orb_r + 22.0 {
            let ux = (lcx - ox) / ldist.max(1.0);
            let uy = (lcy - oy) / ldist.max(1.0);
            let p0 = (ox + ux * (orb_r + 3.0), oy + uy * (orb_r + 3.0));
            let p1 = (
                lcx.clamp(best_lr.x + 6.0, best_lr.right() - 6.0),
                if lcy < oy {
                    best_lr.bottom()
                } else {
                    best_lr.y
                },
            );
            dl.polyline(&[p0, p1], 1.0, col.with_alpha(0.45), 0.0, None);
        }

        draw_pill(dl, best_lr, &pill_txt, lbl_st, theme);
        placed_labels.push(best_lr);
    }

    // -------------------------------------------------------------------------
    // 2. Top Right (~44%): Master Strip & Mastering Telemetry
    // -------------------------------------------------------------------------
    dl.quad(
        master_panel,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(
                if p.master_selected {
                    theme.focus_ring(role_col).with_alpha(0.75)
                } else {
                    theme.starfield.glass_border.with_alpha(0.55)
                },
                if p.master_selected { 1.3 } else { 1.0 },
            ),
    );
    let mi = master_panel.inset(12.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(mi.x, mi.y, mi.w, 15.0),
        "MASTER STRIP & MASTERING TELEMETRY",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let master_body = Rect::new(mi.x, mi.y + 19.0, mi.w, (mi.h - 19.0).max(60.0));
    let meters_w = (master_body.w * 0.30).clamp(76.0, 114.0);
    let fader_w = (master_body.w * 0.22).clamp(52.0, 82.0);
    let telem_x = master_body.x + meters_w + 10.0 + fader_w + 10.0;
    let telem_w = (master_body.right() - telem_x).max(96.0);

    // 2a. Calibrated Dual-Ballistic L/R Peak+RMS vertical meters with dBFS scale ticks.
    draw_calibrated_lr_meters(
        dl,
        Rect::new(master_body.x, master_body.y, meters_w, master_body.h),
        p.peak_norm,
        p.peak_hold_norm,
        p.hot,
        p.clipped,
        true,
        ui,
        theme,
    );

    // 2b. Master Output Fader with 0 dB unity detent tick.
    draw_vertical_fader(
        dl,
        Rect::new(
            master_body.x + meters_w + 10.0,
            master_body.y,
            fader_w,
            master_body.h,
        ),
        p.gain_norm,
        p.gain_label,
        role_col,
        p.master_selected,
        p.bus_strips.len() as u32,
        ui,
        theme,
    );

    // 2c. Mastering Telemetry Stack (Stereo Correlation bar + compact Limiter/Comp GR & Ceiling).
    let telem_rect = Rect::new(telem_x, master_body.y, telem_w, master_body.h);
    let corr_h = (telem_rect.h * 0.44).clamp(62.0, 96.0);
    let corr_card = Rect::new(telem_rect.x, telem_rect.y, telem_rect.w, corr_h);
    dl.quad(
        corr_card,
        QuadStyle::solid(theme.starfield.card_fill)
            .with_radius(8.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.50), 1.0),
    );
    let ci = corr_card.inset(10.0, 8.0);
    draw_mono_text(
        dl,
        Rect::new(ci.x, ci.y, ci.w * 0.62, 14.0),
        "CORRELATION",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let corr = p.stereo_correlation.clamp(-1.0, 1.0);
    let corr_col = if corr >= 0.25 {
        theme.accent.playhead
    } else if corr >= -0.15 {
        theme.accent.warning_key
    } else {
        theme.accent.alert
    };
    draw_mono_text(
        dl,
        Rect::new(ci.x + ci.w * 0.62, ci.y, ci.w * 0.38, 14.0),
        &format!("{corr:+.2}"),
        ui.font.caption,
        true,
        corr_col,
        TextAlign::Right,
        theme,
    );

    // Horizontal `-1 .. 0 .. +1` correlation meter bar.
    let bar_y = ci.y + 20.0;
    let bar_h = 10.0;
    let bar_r = Rect::new(ci.x, bar_y, ci.w, bar_h);
    dl.quad(
        bar_r,
        QuadStyle::solid(theme.meter.track_bg)
            .with_radius(4.0)
            .with_border(theme.border.subtle, 0.9),
    );
    let mid_x = bar_r.center()[0];
    let fill_x0 = if corr >= 0.0 {
        mid_x
    } else {
        mid_x + corr * (bar_r.w * 0.5)
    };
    let fill_w = (corr.abs() * (bar_r.w * 0.5)).max(2.0);
    dl.rounded(
        Rect::new(fill_x0, bar_r.y + 1.5, fill_w, bar_h - 3.0),
        corr_col,
        2.5,
    );
    dl.fill(
        Rect::new(mid_x - 0.5, bar_r.y, 1.0, bar_h),
        theme.meter.zero_db.with_alpha(0.65),
    );

    let tick_y = bar_r.bottom() + 3.0;
    for (lbl, align) in [
        ("-1", TextAlign::Left),
        ("0", TextAlign::Center),
        ("+1", TextAlign::Right),
    ] {
        draw_mono_text(
            dl,
            Rect::new(ci.x, tick_y, ci.w, 12.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.0),
            false,
            theme.text.muted,
            align,
            theme,
        );
    }
    if ci.bottom() >= tick_y + 24.0 {
        draw_mono_text(
            dl,
            Rect::new(ci.x, ci.bottom() - 14.0, ci.w, 14.0),
            &format!("Width {:.0}% · 32f Float", p.width_norm * 200.0),
            ui.font.micro,
            false,
            theme.text.secondary,
            TextAlign::Left,
            theme,
        );
    }

    // Compact Master Limiter / Comp GR & Ceiling readout card (zero giant empty orange block).
    let dyn_y = corr_card.bottom() + 8.0;
    let dyn_card = Rect::new(
        telem_rect.x,
        dyn_y,
        telem_rect.w,
        (telem_rect.bottom() - dyn_y).max(52.0),
    );
    dl.quad(
        dyn_card,
        QuadStyle::solid(theme.starfield.card_fill)
            .with_radius(8.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.50), 1.0),
    );
    let di = dyn_card.inset(10.0, 8.0);
    draw_mono_text(
        dl,
        Rect::new(di.x, di.y, di.w * 0.56, 14.0),
        "MASTER LIMITER",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(di.x + di.w * 0.56, di.y, di.w * 0.44, 14.0),
        &format!("Ceil {:.1} dB", p.ceiling_db),
        ui.font.micro,
        true,
        theme.accent.warning_key,
        TextAlign::Right,
        theme,
    );
    GrMeter::new(p.gr_db, p.gr_hold_db)
        .orientation(MeterOrientation::Horizontal)
        .draw(dl, Rect::new(di.x, di.y + 20.0, di.w, 11.0), theme);
    draw_mono_text(
        dl,
        Rect::new(di.x, di.y + 35.0, di.w, 14.0),
        &format!("GR -{:.1} dB  (pk -{:.1} dB)", p.gr_db, p.gr_hold_db),
        ui.font.micro,
        p.gr_db > 0.4,
        if p.gr_db > 0.4 {
            theme.meter.gr
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
        theme,
    );
    if !p.inserts.is_empty() && di.bottom() >= di.y + 68.0 {
        let mut ix = di.x;
        let iy = di.bottom() - 18.0;
        for (ins_idx, ins) in p.inserts.iter().take(2).enumerate() {
            let txt = if ins.gr_db > 0.1 {
                format!("{} -{:.1}dB", ins.name, ins.gr_db)
            } else {
                ins.name.clone()
            };
            let mut st = PillStyle::badge(theme.accent.edit, theme);
            st.font_size = ui.font.micro;
            st.pad_x = 5.0;
            let iw = measure_pill_width(&txt, st, theme).min(di.right() - ix);
            if iw < 32.0 {
                break;
            }
            let ir = Rect::new(ix, iy, iw, 17.0);
            draw_pill(dl, ir, &txt, st, theme);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_BUS_INSERT,
                    index: ins_idx as u32,
                },
                HitShape::Rect(ir),
            );
            ix += iw + 4.0;
        }
    }

    // -------------------------------------------------------------------------
    // 3. Bottom Rail (~34% height): Compact Multi-Bus Console Strips + Pinned Master Strip
    // -------------------------------------------------------------------------
    let master_strip_w = (rail_rect.w * 0.165).clamp(132.0, 196.0);
    let divider_gap = 12.0;
    let buses_rail_w = (rail_rect.w - master_strip_w - divider_gap).max(120.0);

    let n_buses = p.bus_strips.len();
    if n_buses == 0 {
        dl.quad(
            Rect::new(rail_rect.x, rail_rect.y, buses_rail_w, rail_rect.h),
            QuadStyle::solid(theme.starfield.card_fill)
                .with_radius(9.0)
                .with_border(theme.starfield.glass_border.with_alpha(0.45), 1.0),
        );
        draw_mono_text(
            dl,
            Rect::new(rail_rect.x, rail_rect.y, buses_rail_w, rail_rect.h),
            "No upstream Group / Return buses wired yet",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        let strip_w = ((buses_rail_w - MASTER_STRIP_GAP_PX * (n_buses.saturating_sub(1) as f32))
            / n_buses as f32)
            .max(96.0);
        for (idx, strip) in p.bus_strips.iter().enumerate() {
            let sx = rail_rect.x + idx as f32 * (strip_w + MASTER_STRIP_GAP_PX);
            if sx + 48.0 > rail_rect.x + buses_rail_w + 1.0 {
                break;
            }
            let sr = Rect::new(
                sx,
                rail_rect.y,
                strip_w.min((rail_rect.x + buses_rail_w - sx).max(0.0)),
                rail_rect.h,
            );
            let ch_col = bus_channel_accent(strip.role, idx, theme);
            draw_compact_console_strip(dl, sr, strip, idx, ch_col, ui, theme);
        }
    }

    // Subtle vertical console divider before pinned Master strip.
    let div_x = rail_rect.x + buses_rail_w + divider_gap * 0.5;
    dl.fill(
        Rect::new(
            div_x,
            rail_rect.y + 10.0,
            1.0,
            (rail_rect.h - 20.0).max(10.0),
        ),
        theme.border.hairline.with_alpha(0.55),
    );

    // Pinned Master strip on the far right of the console rail.
    let master_strip_rect = Rect::new(
        rail_rect.right() - master_strip_w,
        rail_rect.y,
        master_strip_w,
        rail_rect.h,
    );
    let master_synthetic = BusStripMixView {
        node_id: p.bus_strips.first().map_or_else(
            || cadence_app::view::prelude::NodeId(std::num::NonZeroU64::MIN),
            |b| b.node_id,
        ),
        name: "Master Out".into(),
        role: BusRole::Master,
        domain: SignalKind::Audio,
        gain_db: 0.0,
        gain_label: p.gain_label.to_string(),
        gain_norm: p.gain_norm,
        pan: (p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0),
        width: (p.width_norm * 2.0).clamp(0.0, 2.0),
        muted: p.muted,
        solo: p.solo,
        peak_l: p.peak_norm[0],
        peak_r: p.peak_norm[1],
        peak_hold_l: p.peak_hold_norm[0],
        peak_hold_r: p.peak_hold_norm[1],
        hot: p.hot,
        clipped: p.clipped,
        send_levels: Vec::new(),
        inserts: p.inserts.to_vec(),
        selected: p.master_selected,
    };
    draw_compact_console_strip(
        dl,
        master_strip_rect,
        &master_synthetic,
        n_buses,
        role_col,
        ui,
        theme,
    );

    draw_mono_text(
        dl,
        footer_rect,
        "h/l Select Bus · k/j Gain · Shift+h/l Pan · [/] Width · m Mute · s Solo · Enter Dive Bus · e Sculpt",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        theme,
    );

    focal
}

#[allow(clippy::too_many_arguments)]
fn draw_compact_console_strip(
    dl: &mut DisplayList,
    rect: Rect,
    strip: &BusStripMixView,
    strip_index: usize,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let is_master = strip.role == BusRole::Master;
    let bg = if strip.selected {
        theme.tint_surface(accent, 0.34)
    } else if is_master {
        theme.tint_surface(accent, 0.16)
    } else {
        theme.starfield.card_fill
    };
    let border = if strip.selected {
        theme.focus_ring(accent)
    } else if is_master {
        accent.with_alpha(0.55)
    } else {
        theme.starfield.glass_border.with_alpha(0.55)
    };
    dl.quad_full(
        rect,
        QuadStyle {
            color_top: bg,
            color_bottom: theme.surface.recessed.with_alpha(0.92),
            radius: 9.0,
            border_color: border,
            border_width: if strip.selected { 1.4 } else { 1.0 },
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );
    // Crisp top channel color bar matching its Stereo Orb in the Soundstage Field.
    dl.rounded(
        Rect::new(rect.x + 8.0, rect.y + 2.0, (rect.w - 16.0).max(8.0), 2.5),
        if strip.muted {
            theme.badges.bypass
        } else {
            accent
        },
        1.25,
    );
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_BUS_STRIP,
            index: strip_index as u32,
        },
        HitShape::Rect(rect),
    );

    let inner = rect.inset(8.0, 7.0);
    if inner.is_empty() {
        return;
    }

    // Row 1: Channel Name + Role tag (`GRP` / `RET` / `MST`).
    let role_tag = match strip.role {
        BusRole::Master => "MST",
        BusRole::Return => "RET",
        BusRole::Group => "GRP",
    };
    let tag_w = 26.0;
    draw_mono_text(
        dl,
        Rect::new(inner.x, inner.y, (inner.w - tag_w - 4.0).max(20.0), 15.0),
        &strip.name,
        ui.font.caption,
        true,
        if strip.muted {
            theme.text.muted
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        theme,
    );
    dl.rounded(
        Rect::new(inner.right() - tag_w, inner.y + 1.0, tag_w, 13.0),
        accent.with_alpha(0.20),
        3.5,
    );
    draw_mono_text(
        dl,
        Rect::new(inner.right() - tag_w, inner.y + 1.0, tag_w, 13.0),
        role_tag,
        ui.font.micro.clamp(7.2, 8.8),
        true,
        accent,
        TextAlign::Center,
        theme,
    );

    // Row 2: M / S mini pills + compact Pan readout & slider.
    let row2_y = inner.y + 19.0;
    let ms_w = 18.0;
    let ms_h = 15.0;
    for (k, (ch, active, col)) in [
        ("M", strip.muted, theme.accent.alert),
        ("S", strip.solo, theme.accent.warning_key),
    ]
    .into_iter()
    .enumerate()
    {
        let mx = inner.x + k as f32 * (ms_w + 3.0);
        let mr = Rect::new(mx, row2_y, ms_w, ms_h);
        dl.quad(
            mr,
            QuadStyle::solid(if active {
                col.with_alpha(0.26)
            } else {
                theme.surface.recessed
            })
            .with_radius(3.5)
            .with_border(
                if active { col } else { theme.border.subtle },
                if active { 1.1 } else { 0.8 },
            ),
        );
        draw_mono_text(
            dl,
            mr,
            ch,
            ui.font.micro.clamp(7.5, 9.0),
            true,
            if active { col } else { theme.text.muted },
            TextAlign::Center,
            theme,
        );
    }

    let pan_x = inner.x + ms_w * 2.0 + 10.0;
    let pan_w = (inner.right() - pan_x).max(24.0);
    let pan_bar_y = row2_y + 5.0;
    let pan_bar = Rect::new(pan_x, pan_bar_y, pan_w, 5.0);
    dl.rounded(pan_bar, theme.meter.track_bg, 2.5);
    dl.fill(
        Rect::new(pan_bar.center()[0] - 0.5, pan_bar.y, 1.0, pan_bar.h),
        theme.border.grid_bar,
    );
    let pan_u = ((strip.pan + 1.0) * 0.5).clamp(0.0, 1.0);
    let thumb_x = pan_bar.x + pan_bar.w * pan_u;
    dl.rounded(
        Rect::new(thumb_x - 2.5, pan_bar.y - 1.5, 5.0, 8.0),
        accent,
        2.0,
    );

    // Row 3 (bottom-reserved): Inline insert badge (`Synth Duck -6.4dB`) or Send summary dots!
    let badge_h = 18.0;
    let badge_y = inner.bottom() - badge_h;
    if let Some(ins) = strip.inserts.first() {
        let ins_lbl = if ins.gr_db > 0.1 {
            format!(
                "{} -{:.1}dB",
                crate::display::trim_label(&ins.name, 13),
                ins.gr_db
            )
        } else {
            crate::display::trim_label(&ins.name, 16)
        };
        let ins_col = if ins.gr_db > 0.3 {
            theme.meter.gr
        } else {
            theme.accent.focus
        };
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.micro.clamp(7.5, 9.0);
        st.pad_x = 5.0;
        st.radius = 5.0;
        st.fill = ins_col.with_alpha(0.14);
        st.border = ins_col.with_alpha(0.58);
        st.text_color = ins_col;
        st.bold = true;
        let ir = Rect::new(inner.x, badge_y, inner.w, badge_h);
        draw_pill(dl, ir, &ins_lbl, st, theme);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_BUS_INSERT,
                index: (strip_index * 8) as u32,
            },
            HitShape::Rect(ir),
        );
    } else if !strip.send_levels.is_empty() {
        let mut sx = inner.x;
        for (sname, amt) in strip.send_levels.iter().take(2) {
            let txt = format!(
                "{} {:.0}%",
                crate::display::trim_label(sname, 11),
                amt * 100.0
            );
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro.clamp(7.2, 8.8);
            st.pad_x = 4.5;
            st.radius = 5.0;
            st.fill = theme.accent.modulation.with_alpha(0.12);
            st.border = theme.accent.modulation.with_alpha(0.45);
            st.text_color = theme.accent.modulation;
            let sw = measure_pill_width(&txt, st, theme).min(inner.right() - sx);
            if sw < 28.0 {
                break;
            }
            draw_pill(dl, Rect::new(sx, badge_y, sw, badge_h), &txt, st, theme);
            sx += sw + 3.0;
        }
    } else {
        draw_mono_text(
            dl,
            Rect::new(inner.x, badge_y, inner.w, badge_h),
            &format!(
                "{} · W{:.0}%",
                format_pan_short(strip.pan),
                strip.width * 100.0
            ),
            ui.font.micro.clamp(7.5, 9.0),
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    }

    // Middle zone between Row 2 and Bottom Badge: mini L/R stereo meter + sleek fader bar + dB readout.
    let mid_y = row2_y + ms_h + 6.0;
    let mid_h = (badge_y - mid_y - 5.0).max(24.0);
    let meter_w = 18.0_f32.min(inner.w * 0.24);
    StereoMeter::new(
        [strip.peak_l, strip.peak_r],
        [strip.peak_hold_l, strip.peak_hold_r],
    )
    .hot(strip.hot)
    .clipped(strip.clipped)
    .orientation(MeterOrientation::Vertical)
    .channel_gap(2.5)
    .draw(dl, Rect::new(inner.x, mid_y, meter_w, mid_h), theme);

    let info_x = inner.x + meter_w + 8.0;
    let info_w = (inner.right() - info_x).max(28.0);
    draw_mono_text(
        dl,
        Rect::new(info_x, mid_y, info_w, 16.0),
        &strip.gain_label,
        ui.font.small,
        true,
        if strip.selected {
            theme.text.primary
        } else {
            theme.text.secondary
        },
        TextAlign::Right,
        theme,
    );
    // Horizontal mini fader bar with 0 dB unity marker.
    let fbar_y = mid_y + 20.0;
    if fbar_y + 8.0 <= mid_y + mid_h {
        let fbar = Rect::new(info_x, fbar_y, info_w, 7.0);
        dl.quad(
            fbar,
            QuadStyle::solid(theme.meter.track_bg)
                .with_radius(3.5)
                .with_border(theme.border.subtle, 0.8),
        );
        let fw = (fbar.w * strip.gain_norm.clamp(0.0, 1.0)).max(2.0);
        dl.rounded(
            Rect::new(
                fbar.x + 1.0,
                fbar.y + 1.0,
                (fw - 2.0).max(2.0),
                fbar.h - 2.0,
            ),
            if strip.muted {
                theme.badges.bypass
            } else {
                accent
            },
            2.5,
        );
        dl.fill(
            Rect::new(
                fbar.x + fbar.w * CHANNEL_GAIN_UNITY_NORM,
                fbar.y,
                1.0,
                fbar.h,
            ),
            theme.meter.zero_db.with_alpha(0.55),
        );
    }
    // Compact send indicator dots underneath fader bar when both inserts and sends exist!
    if !strip.send_levels.is_empty() && !strip.inserts.is_empty() && mid_h >= 42.0 {
        let dot_y = mid_y + 33.0;
        let mut dx = info_x;
        for (sname, amt) in strip.send_levels.iter().take(2) {
            let dr = 3.5;
            dl.rounded(
                Rect::new(dx, dot_y + 2.0, dr * 2.0, dr * 2.0),
                theme
                    .accent
                    .modulation
                    .with_alpha(0.4 + 0.6 * amt.clamp(0.0, 1.0)),
                dr,
            );
            dx += 9.0;
            let stxt = format!("{:.0}%", amt * 100.0);
            let tw = (ui.text_width(&stxt, ui.font.micro) + 4.0).min(info_x + info_w - dx);
            if tw >= 16.0 {
                draw_mono_text(
                    dl,
                    Rect::new(dx, dot_y, tw, 11.0),
                    &stxt,
                    ui.font.micro.clamp(7.2, 8.8),
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                    theme,
                );
                dx += tw + 4.0;
            }
            let _ = sname;
        }
    }
}

/// Group / Return Bus Lens — 3-Zone Confluence Channel Strip:
/// - Left (~38%): Incoming Feeders pouring into this Bus
/// - Center (~34%): Bus Soundstage stereo arc & Inline Insert Chain mini-cards
/// - Right (~28%): Calibrated Output Fader, L/R Peak+Hold Meter, Aux FX Sends & `→ Destination` badge
fn draw_bus_confluence_strip(
    dl: &mut DisplayList,
    body: Rect,
    p: &BusLensParams<'_>,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let role_col = match p.role {
        BusRole::Return => theme.accent.modulation,
        _ => accent,
    };
    let (top_strip, main_area) = body.split_top(26.0);
    let footer_h = 16.0;
    let console = Rect::new(
        main_area.x,
        main_area.y + 6.0,
        main_area.w,
        (main_area.h - footer_h - 10.0).max(160.0),
    );
    let footer_rect = Rect::new(main_area.x, console.bottom() + 4.0, main_area.w, footer_h);

    let feeder_badge = pluralize(p.feeders.len(), "Feeder", "Feeders");
    draw_bus_top_readout_strip(dl, top_strip, p, role_col, Some(feeder_badge), ui, theme);

    let gap = LENS_COLUMN_GAP_PX;
    let left_w = ((console.w - gap * 2.0) * BUS_FEEDERS_W_FRAC).round();
    let center_w = ((console.w - gap * 2.0) * BUS_CENTER_W_FRAC).round();
    let right_w = (console.w - left_w - center_w - gap * 2.0).max(160.0);

    let left_rect = Rect::new(console.x, console.y, left_w, console.h);
    let center_rect = Rect::new(left_rect.right() + gap, console.y, center_w, console.h);
    let right_rect = Rect::new(center_rect.right() + gap, console.y, right_w, console.h);

    // -------------------------------------------------------------------------
    // 1. Left (~38%): Incoming Feeders
    // -------------------------------------------------------------------------
    dl.quad(
        left_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let li = left_rect.inset(12.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(li.x, li.y, li.w * 0.65, 16.0),
        &format!("INCOMING FEEDERS ({})", p.feeders.len()),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(li.x + li.w * 0.65, li.y, li.w * 0.35, 16.0),
        "↵ Dive Voice",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Right,
        theme,
    );

    let feeders_area = Rect::new(li.x, li.y + 22.0, li.w, (li.h - 22.0).max(40.0));
    if p.feeders.is_empty() {
        draw_mono_text(
            dl,
            feeders_area,
            "No incoming voices patched into this Bus.\nWire Audio sources East into this Bus.",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        let row_h = 56.0_f32.min(
            ((feeders_area.h - 6.0 * (p.feeders.len().saturating_sub(1) as f32))
                / p.feeders.len() as f32)
                .clamp(44.0, 62.0),
        );
        let row_gap = 6.0;
        let max_rows = (((feeders_area.h + row_gap) / (row_h + row_gap)).floor() as usize).max(1);
        let sel_idx = p.feeders.iter().position(|f| f.selected).unwrap_or(0);
        let start = centered_window_start(sel_idx, p.feeders.len(), max_rows);
        for (vi, f) in p.feeders.iter().skip(start).take(max_rows).enumerate() {
            let idx = start + vi;
            let fr = Rect::new(
                feeders_area.x,
                feeders_area.y + vi as f32 * (row_h + row_gap),
                feeders_area.w,
                row_h,
            );
            let fcol = theme.domain_color(f.domain);
            dl.quad_full(
                fr,
                QuadStyle {
                    color_top: if f.selected {
                        theme.tint_surface(fcol, 0.36)
                    } else {
                        theme.starfield.card_fill
                    },
                    color_bottom: theme.surface.recessed.with_alpha(0.92),
                    radius: 8.0,
                    border_color: if f.selected {
                        theme.focus_ring(fcol)
                    } else {
                        theme.starfield.glass_border.with_alpha(0.50)
                    },
                    border_width: if f.selected { 1.3 } else { 1.0 },
                    emissive: 0.0,
                    hatch_period: 0.0,
                },
            );
            // Left domain rail.
            dl.rounded(
                Rect::new(fr.x + 2.5, fr.y + 6.0, 2.5, (fr.h - 12.0).max(8.0)),
                if f.muted { theme.badges.bypass } else { fcol },
                1.25,
            );

            let fi = fr.inset(10.0, 6.0);
            // Top sub-row: Feeder Name + Kind tag + M / S pills + ↵ badge.
            let jump_w = 24.0;
            let ms_w = 18.0;
            let right_ctrl_w = jump_w + ms_w * 2.0 + 10.0;
            let name_w = (fi.w - right_ctrl_w - 6.0).max(40.0);
            draw_mono_text(
                dl,
                Rect::new(fi.x, fi.y, name_w, 16.0),
                &format!("{} · {}", f.name, f.kind_label),
                ui.font.small,
                true,
                if f.muted {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                theme,
            );
            let mut rx = fi.right() - jump_w;
            let jump_r = Rect::new(rx, fi.y, jump_w, 16.0);
            dl.quad(
                jump_r,
                QuadStyle::solid(if f.selected {
                    fcol.with_alpha(0.24)
                } else {
                    theme.surface.recessed
                })
                .with_radius(4.0)
                .with_border(
                    if f.selected {
                        fcol
                    } else {
                        theme.border.subtle
                    },
                    0.9,
                ),
            );
            draw_mono_text(
                dl,
                jump_r,
                "↵",
                ui.font.caption,
                true,
                if f.selected { fcol } else { theme.text.muted },
                TextAlign::Center,
                theme,
            );
            for (ch, active, col) in [
                ("S", f.solo, theme.accent.warning_key),
                ("M", f.muted, theme.accent.alert),
            ] {
                rx -= ms_w + 3.0;
                let mr = Rect::new(rx, fi.y, ms_w, 16.0);
                dl.quad(
                    mr,
                    QuadStyle::solid(if active {
                        col.with_alpha(0.24)
                    } else {
                        theme.surface.recessed
                    })
                    .with_radius(3.5)
                    .with_border(if active { col } else { theme.border.subtle }, 0.9),
                );
                draw_mono_text(
                    dl,
                    mr,
                    ch,
                    ui.font.micro,
                    true,
                    if active { col } else { theme.text.muted },
                    TextAlign::Center,
                    theme,
                );
            }

            // Bottom sub-row: Live pre-bus meter bar + per-wire Trim bar & readout.
            let meter_y = fi.y + 21.0;
            let trim_lbl_w = 50.0;
            let bars_w = (fi.w - trim_lbl_w - 8.0).max(40.0);
            draw_meter_bar(
                dl,
                Rect::new(fi.x, meter_y, bars_w, 7.0),
                MeterBarSpec {
                    level_norm: if f.muted { 0.0 } else { f.peak },
                    hold_norm: if f.muted { 0.0 } else { f.peak },
                    hot: f.peak > CHANNEL_GAIN_UNITY_NORM,
                    clipped: false,
                },
                theme,
            );
            draw_norm_gauge(
                dl,
                Rect::new(fi.x, meter_y + 10.0, bars_w, 5.5),
                NormGaugeSpec {
                    base_norm: f.trim_norm,
                    effective_norm: f.trim_norm,
                    default_norm: Some(1.0),
                    bipolar: false,
                    accent: fcol,
                    emissive: 0.0,
                },
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(fi.right() - trim_lbl_w, meter_y, trim_lbl_w, 16.0),
                &f.trim_label,
                ui.font.micro,
                true,
                theme.text.secondary,
                TextAlign::Right,
                theme,
            );

            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_BUS_FEEDER,
                    index: idx as u32,
                },
                HitShape::Rect(fr),
            );
        }
    }

    // -------------------------------------------------------------------------
    // 2. Center (~34%): Bus Soundstage Stereo Arc & Inline Insert Chain
    // -------------------------------------------------------------------------
    let stage_h = (center_rect.h * BUS_STAGE_H_FRAC).round();
    let stage_card = Rect::new(center_rect.x, center_rect.y, center_rect.w, stage_h);
    let inserts_card = Rect::new(
        center_rect.x,
        stage_card.bottom() + 10.0,
        center_rect.w,
        (center_rect.h - stage_h - 10.0).max(80.0),
    );

    // 2a. Compact Bus Soundstage Stereo Arc.
    dl.quad(
        stage_card,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let si = stage_card.inset(12.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(si.x, si.y, si.w * 0.55, 14.0),
        "BUS SOUNDSTAGE",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let pan_signed = (p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0);
    draw_mono_text(
        dl,
        Rect::new(si.x + si.w * 0.55, si.y, si.w * 0.45, 14.0),
        &format!(
            "{} · W{:.0}%",
            format_pan_short(pan_signed),
            p.width_norm * 200.0
        ),
        ui.font.micro,
        true,
        role_col,
        TextAlign::Right,
        theme,
    );

    let arc_area = Rect::new(si.x, si.y + 18.0, si.w, (si.h - 22.0).max(48.0));
    let [acx, acy] = arc_area.center();
    let base_y = arc_area.bottom() - 10.0;
    let arc_rx = (arc_area.w * 0.44).max(36.0);
    let arc_ry = (arc_area.h * 0.72).max(32.0);
    // Semicircular stereo soundstage arc guide (`L .. C .. R`).
    let semi: Vec<(f32, f32)> = (0..=32)
        .map(|i| {
            let a = PI + (i as f32 / 32.0) * PI;
            (acx + arc_rx * a.cos(), base_y + arc_ry * a.sin())
        })
        .collect();
    dl.polyline(
        &semi,
        1.2,
        theme.border.grid_bar.with_alpha(0.55),
        0.0,
        None,
    );
    draw_dashed_line(
        dl,
        [acx, base_y],
        [acx, base_y - arc_ry],
        1.0,
        theme.border.grid_step.with_alpha(0.65),
        4.0,
        4.0,
    );
    draw_mono_text(
        dl,
        Rect::new(arc_area.x, base_y - 12.0, 18.0, 12.0),
        "L",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(arc_area.right() - 18.0, base_y - 12.0, 18.0, 12.0),
        "R",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Right,
        theme,
    );

    let puck_x = arc_area.x + arc_area.w * p.pan_norm.clamp(0.08, 0.92);
    let puck_y = base_y - arc_ry * p.gain_norm.clamp(0.15, 0.90);
    let wing_rx = (16.0 + p.width_norm.clamp(0.0, 1.0) * 44.0).min(arc_area.w * 0.36);
    let wing_ry = (14.0 + p.width_norm.clamp(0.0, 1.0) * 14.0).min(arc_area.h * 0.32);
    draw_stereo_width_wings(
        dl,
        puck_x,
        puck_y,
        wing_rx,
        wing_ry,
        role_col.with_alpha(0.75),
        1.8,
        0.20,
    );
    let pr = 9.0;
    dl.quad(
        Rect::new(puck_x - pr, puck_y - pr, pr * 2.0, pr * 2.0),
        QuadStyle::solid(role_col)
            .with_radius(pr)
            .with_border(theme.text.primary, 1.8)
            .with_emissive(0.30),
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

    // 2b. Inline Insert Chain (`POST-BUS INSERTS`).
    dl.quad(
        inserts_card,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let ii = inserts_card.inset(12.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(ii.x, ii.y, ii.w * 0.65, 15.0),
        &format!("INLINE INSERT CHAIN ({})", p.inserts.len()),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(ii.x + ii.w * 0.65, ii.y, ii.w * 0.35, 15.0),
        "Click to Dive",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Right,
        theme,
    );

    let chain_area = Rect::new(ii.x, ii.y + 20.0, ii.w, (ii.h - 20.0).max(36.0));
    if p.inserts.is_empty() {
        let empty_r = Rect::new(
            chain_area.x,
            chain_area.y,
            chain_area.w,
            48.0_f32.min(chain_area.h),
        );
        dl.quad(
            empty_r,
            QuadStyle::solid(theme.starfield.card_fill)
                .with_radius(8.0)
                .with_border(theme.border.subtle, 1.0),
        );
        draw_mono_text(
            dl,
            empty_r,
            "No post-bus inserts · Patch EQ / Comp East",
            ui.font.caption,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        let card_h = 54.0_f32.min(
            ((chain_area.h - 6.0 * (p.inserts.len().saturating_sub(1) as f32))
                / p.inserts.len() as f32)
                .clamp(40.0, 60.0),
        );
        for (idx, ins) in p.inserts.iter().take(3).enumerate() {
            let cy = chain_area.y + idx as f32 * (card_h + 6.0);
            if cy + card_h > chain_area.bottom() + 1.0 {
                break;
            }
            let cr = Rect::new(chain_area.x, cy, chain_area.w, card_h);
            let icol = if ins.bypassed {
                theme.badges.bypass
            } else if ins.gr_db > 0.2 {
                theme.meter.gr
            } else {
                theme.domain_color(ins.domain)
            };
            dl.quad_full(
                cr,
                QuadStyle {
                    color_top: theme.tint_surface(icol, 0.22),
                    color_bottom: theme.surface.recessed.with_alpha(0.92),
                    radius: 8.0,
                    border_color: icol.with_alpha(0.60),
                    border_width: 1.1,
                    emissive: 0.0,
                    hatch_period: 0.0,
                },
            );
            let ci = cr.inset(10.0, 6.0);
            draw_mono_text(
                dl,
                Rect::new(ci.x, ci.y, ci.w * 0.65, 16.0),
                &ins.name,
                ui.font.small,
                true,
                if ins.bypassed {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                theme,
            );
            let badge_txt = if ins.bypassed {
                "BYP".to_string()
            } else if ins.gr_db > 0.1 {
                format!("GR -{:.1} dB", ins.gr_db)
            } else {
                ins.kind_label.clone()
            };
            draw_mono_text(
                dl,
                Rect::new(ci.x + ci.w * 0.65, ci.y, ci.w * 0.35, 16.0),
                &badge_txt,
                ui.font.micro,
                true,
                icol,
                TextAlign::Right,
                theme,
            );
            // Live GR bar for dynamics inserts or crisp mini response trace for EQ/Reverb/Filter inserts.
            let vis_y = ci.y + 22.0;
            let vis_h = (ci.bottom() - vis_y).max(10.0);
            if ins.gr_db > 0.05 || matches!(ins.kind_label.as_str(), "Compressor" | "Limiter") {
                GrMeter::new(ins.gr_db, ins.gr_db)
                    .orientation(MeterOrientation::Horizontal)
                    .draw(
                        dl,
                        Rect::new(ci.x, vis_y + 2.0, ci.w, vis_h.min(10.0)),
                        theme,
                    );
            } else {
                let mut pts = Vec::with_capacity(17);
                for s in 0..=16 {
                    let u = s as f32 / 16.0;
                    let yv = if ins.kind_label == "Reverb" || ins.kind_label == "Delay" {
                        (-u * 2.8).exp()
                    } else {
                        0.5 + 0.32 * (u * PI * 2.0).sin() * (1.0 - u * 0.35)
                    };
                    pts.push((
                        ci.x + u * ci.w,
                        vis_y + vis_h * (1.0 - yv.clamp(0.05, 0.95)),
                    ));
                }
                dl.polyline(&pts, 1.6, icol, 0.15, None);
            }
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_BUS_INSERT,
                    index: idx as u32,
                },
                HitShape::Rect(cr),
            );
        }
    }

    // -------------------------------------------------------------------------
    // 3. Right (~28%): Calibrated Bus Fader, L/R Meter, Aux FX Sends & Destination Badge
    // -------------------------------------------------------------------------
    dl.quad(
        right_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(
                if p.master_selected {
                    theme.focus_ring(role_col)
                } else {
                    theme.starfield.glass_border.with_alpha(0.55)
                },
                if p.master_selected { 1.4 } else { 1.0 },
            ),
    );
    let ri = right_rect.inset(12.0, 10.0);
    draw_mono_text(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 15.0),
        "BUS OUTPUT & AUX SENDS",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );

    let dest_h = 24.0;
    let body_r = Rect::new(ri.x, ri.y + 19.0, ri.w, (ri.h - dest_h - 25.0).max(80.0));
    let fader_zone_h = (body_r.h * BUS_FADER_ZONE_H_FRAC).round();
    let fader_zone = Rect::new(body_r.x, body_r.y, body_r.w, fader_zone_h);
    let sends_zone = Rect::new(
        body_r.x,
        fader_zone.bottom() + 10.0,
        body_r.w,
        (body_r.h - fader_zone_h - 10.0).max(48.0),
    );

    // 3a. Calibrated L/R Meter + Vertical Bus Fader side-by-side.
    let m_w = (fader_zone.w * 0.50).clamp(64.0, 104.0);
    draw_calibrated_lr_meters(
        dl,
        Rect::new(fader_zone.x, fader_zone.y, m_w, fader_zone.h),
        p.peak_norm,
        p.peak_hold_norm,
        p.hot,
        p.clipped,
        true,
        ui,
        theme,
    );
    let f_x = fader_zone.x + m_w + 10.0;
    draw_vertical_fader(
        dl,
        Rect::new(
            f_x,
            fader_zone.y,
            (fader_zone.right() - f_x).max(48.0),
            fader_zone.h,
        ),
        p.gain_norm,
        p.gain_label,
        role_col,
        true,
        0,
        ui,
        theme,
    );

    // 3b. Sleek Horizontal Aux FX Send Bars.
    draw_mono_text(
        dl,
        Rect::new(sends_zone.x, sends_zone.y, sends_zone.w, 14.0),
        &format!("AUX FX SENDS ({})", p.sends.len()),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    let sends_list = Rect::new(
        sends_zone.x,
        sends_zone.y + 18.0,
        sends_zone.w,
        (sends_zone.h - 18.0).max(24.0),
    );
    if p.sends.is_empty() {
        draw_mono_text(
            dl,
            sends_list,
            "No Aux FX sends patched",
            ui.font.caption,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
    } else {
        let send_palette = [
            theme.accent.modulation,
            theme.accent.routing,
            theme.accent.focus,
        ];
        let s_row_h = 34.0_f32.min(
            ((sends_list.h - 4.0 * (p.sends.len().saturating_sub(1) as f32))
                / p.sends.len() as f32)
                .clamp(26.0, 38.0),
        );
        for (idx, send) in p.sends.iter().take(4).enumerate() {
            let sy = sends_list.y + idx as f32 * (s_row_h + 4.0);
            if sy + s_row_h > sends_list.bottom() + 1.0 {
                break;
            }
            let sr = Rect::new(sends_list.x, sy, sends_list.w, s_row_h);
            let scol = if send.muted {
                theme.badges.bypass
            } else {
                send_palette[idx % send_palette.len()]
            };
            dl.quad(
                sr,
                QuadStyle::solid(if send.selected {
                    theme.tint_surface(scol, 0.30)
                } else {
                    theme.starfield.card_fill
                })
                .with_radius(6.5)
                .with_border(
                    if send.selected {
                        theme.focus_ring(scol)
                    } else {
                        scol.with_alpha(0.45)
                    },
                    if send.selected { 1.25 } else { 0.9 },
                ),
            );
            let s_in = sr.inset(7.0, 4.0);
            let tag_str = if send.muted {
                "MUTE"
            } else if send.post_fader {
                "POST"
            } else {
                "PRE"
            };
            let right_w = 68.0_f32.min(s_in.w * 0.45);
            draw_mono_text(
                dl,
                Rect::new(s_in.x, s_in.y, (s_in.w - right_w - 4.0).max(24.0), 13.0),
                &send.target_name,
                ui.font.micro,
                true,
                if send.muted {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(s_in.right() - right_w, s_in.y, right_w, 13.0),
                &format!("{} · {tag_str}", send.amount_label),
                ui.font.micro.clamp(7.5, 9.0),
                true,
                scol,
                TextAlign::Right,
                theme,
            );
            draw_norm_gauge(
                dl,
                Rect::new(s_in.x, s_in.bottom() - 6.0, s_in.w, 5.5),
                NormGaugeSpec {
                    base_norm: send.amount_norm,
                    effective_norm: send.amount_norm,
                    default_norm: None,
                    bipolar: false,
                    accent: scol,
                    emissive: 0.0,
                },
                theme,
            );
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_SEND_BAR,
                    index: idx as u32,
                },
                HitShape::Rect(sr),
            );
        }
    }

    // 3c. Bottom Destination Routing Pill (`→ Master Out` / `→ Synth Duck → Master`).
    let dest_lbl = format!("→ {}", p.destination_label.unwrap_or("Master Out"));
    let mut dest_st = PillStyle::subtle(theme);
    dest_st.font_size = ui.font.caption;
    dest_st.radius = dest_h * 0.5;
    dest_st.fill = theme.accent.playhead.with_alpha(0.14);
    dest_st.border = theme.accent.playhead.with_alpha(0.55);
    dest_st.text_color = theme.accent.playhead;
    dest_st.bold = true;
    draw_pill(
        dl,
        Rect::new(ri.x, ri.bottom() - dest_h, ri.w, dest_h),
        &dest_lbl,
        dest_st,
        theme,
    );

    draw_mono_text(
        dl,
        footer_rect,
        "h/l Select Feeder / Send · k/j Level · Shift+h/l Pan · [/] Width · m Mute · s Solo · Enter Dive",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        theme,
    );

    let _ = acy;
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
