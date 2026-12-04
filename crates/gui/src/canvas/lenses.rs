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
    build_curve_pts, centered_window_start, trim_label, DisplayList, QuadStyle, Rect, TextAlign,
};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_meter_bar, draw_mono_text_ui, draw_norm_gauge, draw_pill_ui, draw_safe_tag_ui,
    measure_pill_width_ui, mono_text_width_ui, MeterBarSpec, NormGaugeSpec, PillStyle,
};
use crate::widgets::studio::{
    ControlRow, ControlRowKind, GrMeter, MeterOrientation, Oscilloscope, StereoMeter,
};
pub use cadence_app::lens::{
    LENS_HANDLE_2D_POINT, LENS_HANDLE_BUS_CORE, LENS_HANDLE_BUS_DESTINATION,
    LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_INSERT, LENS_HANDLE_BUS_STRIP, LENS_HANDLE_CLOSE,
    LENS_HANDLE_CORNER_MOON, LENS_HANDLE_EUCLID_STEP, LENS_HANDLE_FADER, LENS_HANDLE_FILTER_MODE,
    LENS_HANDLE_HARMONY_OP, LENS_HANDLE_LOOP_REGION, LENS_HANDLE_MACRO_TARGET,
    LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_ORBIT_PART, LENS_HANDLE_ORBIT_STANDBY,
    LENS_HANDLE_PAD_ZONE, LENS_HANDLE_PARAM_ROW, LENS_HANDLE_SEND_BAR, LENS_HANDLE_SLICE,
    LENS_HANDLE_ZERO_SNAP, MASTER_INSERT_HANDLE_STRIDE,
};
use cadence_app::view::prelude::{
    BusRole, LensKind, MoonCorner, NodeId, SampleLoopMode, SegmentShape, SignalKind,
    CHANNEL_GAIN_UNITY_NORM,
};
use cadence_app::view::{
    meter_db_scale_ticks, AdsrCurveLensView, BusFeederView, BusInsertBadgeView, BusSendView,
    BusStripMixView, ComposeContinuationView, ConductorOrbitLensView, DspLensView, DspParamRowView,
    DspPlotKind, DspPlotView, LensBodyView, LensFlashBadgeView, LensView, MasterAuxSendArcView,
    PhraseBloomLensView, PolyrhythmMatrixLensView, SoundstageMacroLensView, TransformDiffLensView,
    WaveformSliceLensView,
};
use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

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
const ORBIT_CALLOUT_W_PX: f32 = 172.0;
const ORBIT_CALLOUT_H_PX: f32 = 24.0;
const ORBIT_STANDBY_W_PX: f32 = 136.0;
const ORBIT_STANDBY_H_PX: f32 = 22.0;
const ORBIT_BEAT_DOT_R_PX: f32 = 3.6;
const ORBIT_BEAT_DOT_SEL_R_PX: f32 = 4.5;
const ORBIT_HUB_MIN_R_PX: f32 = 54.0;
const ORBIT_HUB_MAX_R_PX: f32 = 68.0;

const PHRASE_TOOLBAR_H_PX: f32 = 28.0;
const PHRASE_GUTTER_W_PX: f32 = 50.0;
const PHRASE_RULER_H_PX: f32 = 20.0;
const PHRASE_VEL_LANE_FRAC: f32 = 0.20;
const PHRASE_VISIBLE_SEMITONES: usize = 20;
const PHRASE_VOICE_SPLINE_STEPS: usize = 20;
const PHRASE_GATE_DOT_R_PX: f32 = 2.6;
const PHRASE_VEL_STEM_W_PX: f32 = 2.0;
const PHRASE_VEL_HEAD_R_PX: f32 = 4.0;
const PHRASE_VEL_HEAD_FOCUSED_R_PX: f32 = 5.2;
const COMPOSE_RADIAL_BASE_R_PX: f32 = 96.0;
const COMPOSE_RADIAL_DASH_COUNT: usize = 36;
const COMPOSE_PETAL_H_PX: f32 = 31.0;
const COMPOSE_PETAL_MIN_W_PX: f32 = 78.0;
const COMPOSE_PETAL_MAX_W_PX: f32 = 112.0;
const TUPLET_PROMPT_H_PX: f32 = 34.0;

const WAVEFORM_TOOLBAR_H_PX: f32 = 30.0;
const WAVEFORM_MINIMAP_H_PX: f32 = 32.0;
const WAVEFORM_RULER_H_PX: f32 = 18.0;

const EUCLID_RING_SEGMENTS: usize = 64;
const EUCLID_STEP_DOT_R_PX: f32 = 11.0;

const FLASH_BADGE_H_PX: f32 = 18.0;
const FLASH_BADGE_MIN_W_PX: f32 = 22.0;
const FLASH_DIM_ALPHA: f32 = 0.22;

/// Frame-local lookup mapping `(target_kind, target_index)` handles emitted inside the active Lens
/// to exact logical bounds and focal `[x, y]` centers for element-scoped Radials and `f`-Flash badges.
#[derive(Default)]
struct LensAnchorRegistry {
    entries: Vec<((u16, u32), Rect, [f32; 2])>,
}

impl LensAnchorRegistry {
    #[inline]
    fn record_anchor(&mut self, kind: u16, index: u32, bounds: Rect, center: [f32; 2]) {
        let key = (kind, index);
        if let Some(slot) = self.entries.iter_mut().find(|(k, _, _)| *k == key) {
            slot.1 = bounds;
            slot.2 = center;
        } else {
            self.entries.push((key, bounds, center));
        }
    }

    #[inline]
    fn record_rect(&mut self, kind: u16, index: u32, bounds: Rect) {
        self.record_anchor(kind, index, bounds, bounds.center());
    }

    #[inline]
    fn record_circle(&mut self, kind: u16, index: u32, center: [f32; 2], radius: f32) {
        let r = radius.max(2.0);
        let bounds = Rect::new(center[0] - r, center[1] - r, r * 2.0, r * 2.0);
        self.record_anchor(kind, index, bounds, center);
    }

    #[inline]
    fn get(&self, target: (u16, u32)) -> Option<(Rect, [f32; 2])> {
        self.entries
            .iter()
            .find(|(k, _, _)| *k == target)
            .map(|&(_, b, c)| (b, c))
    }
}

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
/// exact element-scoped `[x, y]` anchor for contextual radials opened inside the Lens.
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
    let mut anchors = LensAnchorRegistry::default();

    let default_focal = dl.with_clip(stage, |dl| {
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
        draw_lens_header(dl, header, lens, accent, &mut anchors, ui, theme);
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

        let focal = match &lens.body {
            LensBodyView::ConductorOrbit(v) => {
                draw_conductor_orbit_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::PhraseBloom(v) => {
                draw_phrase_bloom_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::WaveformSlice(v) => {
                draw_waveform_slice_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::PolyrhythmMatrix(v) => {
                draw_polyrhythm_matrix_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::BodeEq(v) => {
                draw_bode_eq_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::AdsrCurve(v) => {
                draw_adsr_curve_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::Oscilloscope(v) => {
                draw_oscilloscope_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::TransferGr(v) => {
                draw_transfer_gr_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::SpaceTapModal(v) => {
                draw_space_tap_modal_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::TransformDiff(v) => {
                draw_transform_diff_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
            LensBodyView::SoundstageMacro(v) => {
                draw_soundstage_macro_lens(dl, body, v, accent, &mut anchors, ui, theme)
            }
        };

        if !lens.flash_badges.is_empty() {
            draw_lens_flash_overlay(dl, stage, &lens.flash_badges, &anchors, ui, theme);
        }

        focal
    });

    if !lens.flash_badges.is_empty() {
        draw_corner_moon_flash_badges(dl, workspace, &lens.flash_badges, ui, theme);
    }

    if let Some((LENS_HANDLE_CORNER_MOON, q)) = lens.active_radial_target {
        if let Some(&corner) = MoonCorner::ALL.get(q as usize) {
            return corner_moon_rect(workspace, corner, true, ui).center();
        }
    }
    let is_full_stage_dsp = matches!(
        lens.kind,
        LensKind::BodeEq
            | LensKind::AdsrCurve
            | LensKind::Oscilloscope
            | LensKind::TransferGr
            | LensKind::SpaceTapModal
    );
    if let Some(target) = lens.active_radial_target {
        if !(is_full_stage_dsp && target.0 == LENS_HANDLE_PARAM_ROW) {
            if let Some((_, center)) = anchors.get(target) {
                return center;
            }
        }
    }
    default_focal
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
    anchors: &mut LensAnchorRegistry,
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
    let close_w = measure_pill_width_ui(close_lbl, close_st, ui);
    let close_rect = Rect::new(lx, pill_y, close_w, pill_h);
    draw_pill_ui(dl, close_rect, close_lbl, close_st, ui);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_CLOSE,
            index: 0,
        },
        HitShape::Rect(close_rect),
    );
    anchors.record_rect(LENS_HANDLE_CLOSE, 0, close_rect);
    lx += close_w + 10.0;

    // Soft domain-tinted Lens category badge (`SAMPLER WAVEFORM`, `2D BODE & SPECTRUM`, etc.).
    let badge_lbl = lens.subtitle.to_ascii_uppercase();
    let mut sub_st = PillStyle::badge(accent, theme);
    sub_st.font_size = ui.font.micro;
    sub_st.pad_x = 7.0;
    sub_st.radius = 5.5;
    sub_st.fill = accent.with_alpha(0.16);
    sub_st.border = accent.with_alpha(0.36);
    let sub_w = measure_pill_width_ui(&badge_lbl, sub_st, ui);
    draw_pill_ui(
        dl,
        Rect::new(lx, pill_y + 1.5, sub_w, pill_h - 3.0),
        &badge_lbl,
        sub_st,
        ui,
    );
    lx += sub_w + 10.0;

    // Right-aligned amber `[e] Sculpt` capsule button (+ optional `[f] FLASH` status capsule).
    let sculpt_lbl = "[e] Sculpt";
    let mut sculpt_st = PillStyle::subtle(theme);
    sculpt_st.font_size = ui.font.caption;
    sculpt_st.pad_x = 10.0;
    sculpt_st.radius = pill_h * 0.5;
    sculpt_st.fill = theme.accent.edit.with_alpha(0.14);
    sculpt_st.border = theme.accent.edit.with_alpha(0.72);
    sculpt_st.text_color = if theme.is_light() {
        theme.accent.edit
    } else {
        theme.accent.warning_key
    };
    sculpt_st.bold = true;
    let sculpt_w = measure_pill_width_ui(sculpt_lbl, sculpt_st, ui);
    let sculpt_rect = Rect::new(header.right() - sculpt_w - 14.0, pill_y, sculpt_w, pill_h);
    draw_pill_ui(dl, sculpt_rect, sculpt_lbl, sculpt_st, ui);
    let mut right_limit = sculpt_rect.x;

    if !lens.flash_badges.is_empty() {
        let flash_lbl = "[f] FLASH · Shift=Dive";
        let mut fst = PillStyle::solid_accent(theme.accent.warning_key, 0.25, theme);
        fst.font_size = ui.font.micro;
        fst.pad_x = 8.5;
        fst.radius = pill_h * 0.5;
        let fw = measure_pill_width_ui(flash_lbl, fst, ui);
        if right_limit - fw - 8.0 > lx + 80.0 {
            let frect = Rect::new(right_limit - fw - 8.0, pill_y + 1.0, fw, pill_h - 2.0);
            draw_pill_ui(dl, frect, flash_lbl, fst, ui);
            right_limit = frect.x;
        }
    }

    // Bold primary node title + kind label cleanly filling center-left span.
    let title_str = format!("{} · {}", lens.title, lens.kind_label);
    let title_w = (right_limit - lx - 12.0).max(40.0);
    draw_mono_text_ui(
        dl,
        Rect::new(lx, header.y, title_w, header.h),
        &title_str,
        ui.font.title,
        true,
        theme.text.primary,
        TextAlign::Left,
        ui,
    );
}

/// Stamp high-contrast amber/gold Lens-local `f`-Flash tag capsules directly onto every matching
/// `(target_kind, target_index)` handle inside `stage`, dimming unmatched tags when a 2-char
/// prefix is active and highlighting `prefix_matched` candidates.
fn draw_lens_flash_overlay(
    dl: &mut DisplayList,
    stage: Rect,
    badges: &[LensFlashBadgeView],
    anchors: &LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let any_prefix_active = badges.iter().any(|b| b.prefix_matched);
    let safe = stage.inset(6.0, 6.0);
    let mut placed: Vec<Rect> = Vec::with_capacity(badges.len());

    for badge in badges {
        let is_active = !any_prefix_active || badge.prefix_matched;
        let alpha_scale = if is_active { 1.0 } else { FLASH_DIM_ALPHA };
        let flash_col = if badge.prefix_matched {
            theme.accent.edit
        } else {
            theme.accent.warning_key
        };

        if badge.target_kind == LENS_HANDLE_CORNER_MOON {
            continue;
        }

        let Some((target_bounds, target_center)) =
            anchors.get((badge.target_kind, badge.target_index))
        else {
            continue;
        };

        let tag_txt = format!("[{}]", badge.tag);
        let fz = ui.font.micro.clamp(8.5, 10.2);
        let bw = (mono_text_width_ui(&tag_txt, fz, ui) + 10.0).max(FLASH_BADGE_MIN_W_PX);
        let bh = FLASH_BADGE_H_PX;

        let (pref_x, pref_y) = if target_bounds.w <= 52.0 {
            (
                target_center[0] - bw * 0.5,
                (target_bounds.y - bh * 0.45).min(target_center[1] - bh * 0.5),
            )
        } else if target_bounds.x - bw - 5.0 >= safe.x + 8.0 {
            // Sit cleanly left-outside wide pill/card targets so 100% of card text remains legible!
            (target_bounds.x - bw - 4.0, target_center[1] - bh * 0.5)
        } else {
            (
                target_bounds.right() - bw - 2.0,
                target_bounds.y - bh * 0.55,
            )
        };

        let min_x = safe.x;
        let max_x = (safe.right() - bw).max(min_x);
        let min_y = safe.y + LENS_HEADER_H_PX - 4.0;
        let max_y = (safe.bottom() - bh).max(min_y);

        let offsets: [(f32, f32); 7] = [
            (0.0, 0.0),
            (0.0, -(bh + 3.0)),
            (0.0, bh + 3.0),
            (bw + 4.0, 0.0),
            (-(bw + 4.0), 0.0),
            (bw * 0.6, -(bh + 3.0)),
            (-(bw * 0.6), bh + 3.0),
        ];
        let mut chosen = Rect::new(
            pref_x.clamp(min_x, max_x),
            pref_y.clamp(min_y, max_y),
            bw,
            bh,
        );
        for (dx, dy) in offsets {
            let cand = Rect::new(
                (pref_x + dx).clamp(min_x, max_x),
                (pref_y + dy).clamp(min_y, max_y),
                bw,
                bh,
            );
            let overlaps = placed
                .iter()
                .any(|p| !p.expand(2.0).intersect(cand).is_empty());
            if !overlaps {
                chosen = cand;
                break;
            }
        }

        if is_active {
            let glow_r = (bw.max(bh) * 0.72).max(12.0);
            let [gcx, gcy] = chosen.center();
            dl.quad(
                Rect::new(gcx - glow_r, gcy - glow_r, glow_r * 2.0, glow_r * 2.0),
                QuadStyle::radial_glow(
                    flash_col.with_alpha(if badge.prefix_matched { 0.42 } else { 0.24 }),
                    glow_r,
                    0.0,
                ),
            );
        }

        let fill_top = if badge.prefix_matched {
            flash_col
        } else {
            theme
                .surface
                .overlay
                .mix(flash_col, if theme.is_light() { 0.22 } else { 0.28 })
                .with_alpha(0.96 * alpha_scale)
        };
        let fill_bot = if badge.prefix_matched {
            flash_col.scale_rgb(0.88)
        } else {
            theme.surface.recessed.with_alpha(0.96 * alpha_scale)
        };
        let text_col = if badge.prefix_matched {
            theme.text.inverted
        } else {
            flash_col.with_alpha(alpha_scale)
        };
        dl.quad_full(
            chosen,
            QuadStyle {
                color_top: fill_top,
                color_bottom: fill_bot,
                radius: 5.0,
                border_color: flash_col.with_alpha(0.95 * alpha_scale),
                border_width: if badge.prefix_matched { 1.6 } else { 1.25 },
                emissive: if badge.prefix_matched {
                    theme.glow.edit_border * 0.65
                } else if is_active {
                    theme.glow.edit_border * 0.28
                } else {
                    0.0
                },
                hatch_period: 0.0,
            },
        );
        draw_mono_text_ui(
            dl,
            chosen.inset(2.0, 0.0),
            &tag_txt,
            fz,
            true,
            text_col,
            TextAlign::Center,
            ui,
        );
        placed.push(chosen);
    }
}

/// Stamp `[1]..[4]` `f`-Flash badges directly on the 4 tucked Corner Moons in `workspace`
/// so Corner Moon shortcuts never cover pills inside the Lens top readout bar.
fn draw_corner_moon_flash_badges(
    dl: &mut DisplayList,
    workspace: Rect,
    badges: &[LensFlashBadgeView],
    ui: &UiMetrics,
    theme: &Theme,
) {
    let any_prefix_active = badges.iter().any(|b| b.prefix_matched);
    for badge in badges {
        if badge.target_kind != LENS_HANDLE_CORNER_MOON {
            continue;
        }
        let Some(&corner) = MoonCorner::ALL.get(badge.target_index as usize) else {
            continue;
        };
        let moon = corner_moon_rect(workspace, corner, true, ui);
        if moon.is_empty() {
            continue;
        }
        let is_active = !any_prefix_active || badge.prefix_matched;
        let alpha_scale = if is_active { 1.0 } else { FLASH_DIM_ALPHA };
        let flash_col = if badge.prefix_matched {
            theme.accent.edit
        } else {
            theme.accent.warning_key
        };
        let tag_txt = format!("[{}]", badge.tag);
        let fz = ui.font.micro.clamp(8.5, 10.2);
        let bw = (mono_text_width_ui(&tag_txt, fz, ui) + 10.0).max(FLASH_BADGE_MIN_W_PX);
        let bh = FLASH_BADGE_H_PX;
        let bx = match corner {
            MoonCorner::TopLeft => moon.right() - bw * 0.55,
            MoonCorner::TopRight => moon.x - bw * 0.45,
            MoonCorner::BottomLeft => moon.x + 34.0,
            MoonCorner::BottomRight => moon.right() - 34.0 - bw,
        }
        .clamp(
            workspace.x + 2.0,
            (workspace.right() - bw - 2.0).max(workspace.x),
        );
        let raw_by = match corner {
            MoonCorner::TopLeft | MoonCorner::TopRight => moon.y - 2.0,
            MoonCorner::BottomLeft | MoonCorner::BottomRight => moon.bottom() - 52.0,
        };
        let by = raw_by.clamp(
            workspace.y + 2.0,
            (workspace.bottom() - bh - 2.0).max(workspace.y),
        );
        let crect = Rect::new(bx, by, bw, bh);
        if is_active {
            let [gcx, gcy] = crect.center();
            dl.quad(
                Rect::new(gcx - 14.0, gcy - 14.0, 28.0, 28.0),
                QuadStyle::radial_glow(flash_col.with_alpha(0.32), 14.0, 0.0),
            );
        }
        dl.quad_full(
            crect,
            QuadStyle {
                color_top: theme
                    .surface
                    .overlay
                    .mix(flash_col, 0.28)
                    .with_alpha(0.96 * alpha_scale),
                color_bottom: theme.surface.recessed.with_alpha(0.96 * alpha_scale),
                radius: 5.0,
                border_color: flash_col.with_alpha(0.95 * alpha_scale),
                border_width: 1.3,
                emissive: if is_active {
                    theme.glow.edit_border * 0.30
                } else {
                    0.0
                },
                hatch_period: 0.0,
            },
        );
        draw_mono_text_ui(
            dl,
            crect.inset(2.0, 0.0),
            &tag_txt,
            fz,
            true,
            flash_col.with_alpha(alpha_scale),
            TextAlign::Center,
            ui,
        );
    }
}

// =============================================================================
// 1. ConductorOrbit Lens (`Section` — Concentric Multi-Ring Beat-Dot Orbit)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_conductor_orbit_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &ConductorOrbitLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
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
        let w = measure_pill_width_ui(&txt, st, ui);
        if px + w > max_badge_x {
            break;
        }
        draw_pill_ui(dl, Rect::new(px, py, w, ph), &txt, st, ui);
        px += w + 5.0;
    }
    draw_mono_text_ui(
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
        ui,
    );

    // 2. Concentric Multi-Ring Geometry & Flank Layout.
    let [cx, cy] = orbit_area.center();
    let has_standby = !v.standby_parts.is_empty();
    let w_factor = if has_standby { 0.188 } else { 0.225 };
    let max_r = (orbit_area.h * 0.43)
        .min(orbit_area.w * w_factor)
        .clamp(76.0, 218.0);
    let outer_halo_r = max_r + 14.0;
    let hub_r = (max_r * 0.30).clamp(ORBIT_HUB_MIN_R_PX, ORBIT_HUB_MAX_R_PX);

    // Soft ambient center hub radial glow.
    dl.quad(
        Rect::new(
            cx - hub_r * 1.45,
            cy - hub_r * 1.45,
            hub_r * 2.9,
            hub_r * 2.9,
        ),
        QuadStyle::radial_glow(accent.with_alpha(0.16), hub_r * 1.45, 0.0),
    );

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
    let ring_inner = hub_r + 14.0;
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
        anchors.record_circle(LENS_HANDLE_ORBIT_PART, idx as u32, [cx, cy - r], 8.0);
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
        ORBIT_STANDBY_W_PX + 12.0
    } else {
        0.0
    };
    let callout_w = ORBIT_CALLOUT_W_PX.min((flank_avail - standby_reserve - 20.0).max(102.0));
    let callout_h = ORBIT_CALLOUT_H_PX;
    let leader_gap = 22.0_f32.min((flank_avail - callout_w - standby_reserve).max(10.0));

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
            draw_pill_ui(dl, cap_rect, &label, st, ui);

            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_ORBIT_PART,
                    index: idx as u32,
                },
                HitShape::Rect(cap_rect),
            );
            anchors.record_rect(LENS_HANDLE_ORBIT_PART, idx as u32, cap_rect);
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
                    QuadStyle::gradient(
                        theme.starfield.card_fill_top.with_alpha(0.85),
                        theme.starfield.card_fill_bottom.with_alpha(0.85),
                    )
                    .with_radius(sb_h * 0.5)
                    .with_border(sb_col.with_alpha(0.38), 0.95),
                );
                let tag_w = (ui.text_width(&sb.tag, ui.font.micro) + 6.0).min(sr.w * 0.34);
                draw_mono_text_ui(
                    dl,
                    Rect::new(sr.x + 8.0, sr.y, (sr.w - tag_w - 14.0).max(20.0), sr.h),
                    &format!("+ {}", sb.name),
                    ui.font.micro.clamp(7.8, 9.2),
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                    ui,
                );
                draw_mono_text_ui(
                    dl,
                    Rect::new(sr.right() - tag_w - 6.0, sr.y, tag_w, sr.h),
                    &sb.tag,
                    ui.font.micro.clamp(7.2, 8.6),
                    false,
                    theme.text.muted,
                    TextAlign::Right,
                    ui,
                );
                dl.push_hit(
                    HitTarget::LensHandle {
                        kind: LENS_HANDLE_ORBIT_STANDBY,
                        index: sb_idx as u32,
                    },
                    HitShape::Rect(sr),
                );
                anchors.record_rect(LENS_HANDLE_ORBIT_STANDBY, sb_idx as u32, sr);
            }
        }
    }

    // 6. Center Conductor Hub showing active part name (`"Chord Harmony"` 100% untruncated!) & live routing target!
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
        QuadStyle::gradient(
            theme.starfield.card_fill_top,
            theme.starfield.card_fill_bottom,
        )
        .with_radius(hub_r)
        .with_border(hub_accent, 2.0)
        .with_emissive(theme.glow.focus_border * 0.55),
    );
    if let Some(sp) = sel_part {
        let name_avail_w = (hub_rect.w - 10.0).max(32.0);
        let mut hub_name_fz = ui.font.caption;
        let needed_w = mono_text_width_ui(&sp.name, hub_name_fz, ui);
        if needed_w > name_avail_w {
            hub_name_fz = (hub_name_fz * (name_avail_w / needed_w)).clamp(8.4, ui.font.caption);
        }
        draw_mono_text_ui(
            dl,
            Rect::new(hub_rect.x + 5.0, cy - 15.0, name_avail_w, 15.0),
            &sp.name,
            hub_name_fz,
            true,
            theme.text.primary,
            TextAlign::Center,
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                hub_rect.x + 6.0,
                cy + 2.0,
                (hub_rect.w - 12.0).max(24.0),
                14.0,
            ),
            &sp.routing_target,
            ui.font.micro.clamp(7.5, 9.0),
            false,
            hub_accent,
            TextAlign::Center,
            ui,
        );
    } else {
        draw_mono_text_ui(
            dl,
            Rect::new(
                hub_rect.x + 6.0,
                cy - 8.0,
                (hub_rect.w - 12.0).max(24.0),
                16.0,
            ),
            "NO PARTS",
            ui.font.caption,
            true,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    // 7. Whisper footer hint inside stage.
    draw_mono_text_ui(
        dl,
        footer_bar,
        "k/j Select Ring · m Mute · s Suppress · [/] Phase Shift · +/- Transpose · a Add Part · f Flash · e Sculpt",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    focal
}

// =============================================================================
// 2. PhraseBloom Lens (`Notes`, Rational 960 PPQ Polyphonic Piano Roll)
// =============================================================================

fn is_black_key(midi: u8) -> bool {
    matches!(midi % 12, 1 | 3 | 6 | 8 | 10)
}

#[inline]
fn eval_cubic_bezier(p0: [f32; 2], c0: [f32; 2], c1: [f32; 2], p1: [f32; 2], t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    (
        b0 * p0[0] + b1 * c0[0] + b2 * c1[0] + b3 * p1[0],
        b0 * p0[1] + b1 * c0[1] + b2 * c1[1] + b3 * p1[1],
    )
}

/// Draw a delicate dashed rectangular perimeter for translucent sibling ghost capsules.
fn draw_dashed_rect_outline(
    dl: &mut DisplayList,
    rect: Rect,
    color: Color,
    stroke_w: f32,
    dash_px: f32,
    gap_px: f32,
) {
    if rect.is_empty() {
        return;
    }
    let tl = [rect.x, rect.y];
    let tr = [rect.right(), rect.y];
    let br = [rect.right(), rect.bottom()];
    let bl = [rect.x, rect.bottom()];
    draw_dashed_line(dl, tl, tr, stroke_w, color, dash_px, gap_px);
    draw_dashed_line(dl, bl, br, stroke_w, color, dash_px, gap_px);
    if rect.h >= 6.0 {
        draw_dashed_line(dl, tl, bl, stroke_w, color, 3.0, 3.0);
        draw_dashed_line(dl, tr, br, stroke_w, color, 3.0, 3.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_phrase_bloom_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &PhraseBloomLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let (toolbar, roll_and_vel) = body.split_top(PHRASE_TOOLBAR_H_PX);
    let vel_h = (roll_and_vel.h * PHRASE_VEL_LANE_FRAC).clamp(62.0, 124.0);
    let (roll_area, vel_area) = roll_and_vel.split_bottom(vel_h);
    let roll_area = Rect::new(
        roll_area.x,
        roll_area.y + 4.0,
        roll_area.w,
        (roll_area.h - 8.0).max(48.0),
    );

    // 1. Toolbar: Right-aligned `[a] Compose` / `[Esc] Exit Compose`, `[B] Ghosts: ON/OFF`, and `P / L / R`.
    let ph = 20.0;
    let py = toolbar.y + (toolbar.h - ph) * 0.5;
    let mut rx = toolbar.right();

    for (idx, lbl) in [(2u32, "R"), (1u32, "L"), (0u32, "P")] {
        let mut st = PillStyle::badge(theme.accent.modulation, theme);
        st.font_size = ui.font.caption;
        st.pad_x = 7.0;
        let w = measure_pill_width_ui(lbl, st, ui);
        rx -= w;
        let pr = Rect::new(rx, py, w, ph);
        draw_pill_ui(dl, pr, lbl, st, ui);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_HARMONY_OP,
                index: idx,
            },
            HitShape::Rect(pr),
        );
        anchors.record_rect(LENS_HANDLE_HARMONY_OP, idx, pr);
        rx -= 4.0;
    }

    rx -= 4.0;
    let ghosts_lbl = if v.ghosts_visible {
        "[B] Ghosts: ON"
    } else {
        "[B] Ghosts: OFF"
    };
    let mut g_st = PillStyle::subtle(theme);
    g_st.font_size = ui.font.caption;
    g_st.pad_x = 8.0;
    g_st.radius = ph * 0.5;
    if v.ghosts_visible {
        g_st.fill = theme.badges.pointer.with_alpha(0.16);
        g_st.border = theme.badges.pointer.with_alpha(0.72);
        g_st.text_color = theme.badges.pointer;
        g_st.bold = true;
    } else {
        g_st.fill = theme.starfield.card_fill;
        g_st.border = theme.starfield.glass_border.with_alpha(0.55);
        g_st.text_color = theme.text.muted;
    }
    let gw = measure_pill_width_ui(ghosts_lbl, g_st, ui);
    rx -= gw;
    draw_pill_ui(dl, Rect::new(rx, py, gw, ph), ghosts_lbl, g_st, ui);
    rx -= 6.0;

    let compose_lbl = if v.compose_mode {
        "[Esc] Exit Compose"
    } else {
        "[a] Compose"
    };
    let mut c_st = PillStyle::subtle(theme);
    c_st.font_size = ui.font.caption;
    c_st.pad_x = 9.0;
    c_st.radius = ph * 0.5;
    if v.compose_mode {
        c_st.fill = theme.accent.edit.with_alpha(0.22);
        c_st.border = theme.accent.edit;
        c_st.border_width = 1.4;
        c_st.text_color = if theme.is_light() {
            theme.accent.edit
        } else {
            theme.accent.warning_key
        };
        c_st.bold = true;
        c_st.emissive = theme.glow.edit_border * 0.45;
    } else {
        c_st.fill = theme.starfield.card_fill;
        c_st.border = theme.accent.edit.with_alpha(0.58);
        c_st.text_color = theme.accent.warning_key;
        c_st.bold = true;
    }
    let cw_pill = measure_pill_width_ui(compose_lbl, c_st, ui);
    rx -= cw_pill;
    draw_pill_ui(dl, Rect::new(rx, py, cw_pill, ph), compose_lbl, c_st, ui);
    let left_max_x = (rx - 8.0).max(toolbar.x + 120.0);

    // Left-aligned Scale, Grid, Bar count, and Cursor Pitch/Tick capsules.
    let mut lx = toolbar.x;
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
        st.pad_x = 6.5;
        let w = measure_pill_width_ui(&txt, st, ui);
        if lx + w > left_max_x {
            break;
        }
        draw_pill_ui(dl, Rect::new(lx, py, w, ph), &txt, st, ui);
        lx += w + 6.0;
    }

    // 2. Main 960 PPQ Piano Roll grid with pitch window centered cleanly around active notes, ghosts & compose anchor.
    let (mut min_midi, mut max_midi) = (v.cursor_midi, v.cursor_midi);
    for sp in &v.spans {
        let pitches = if sp.midi_pitches.is_empty() {
            &sp.midi_notes
        } else {
            &sp.midi_pitches
        };
        for &m in pitches {
            min_midi = min_midi.min(m);
            max_midi = max_midi.max(m);
        }
    }
    if let Some(comp) = &v.compose_radial {
        min_midi = min_midi.min(comp.anchor_midi);
        max_midi = max_midi.max(comp.anchor_midi);
    }
    let span_semitones = usize::from(max_midi.saturating_sub(min_midi)) + 6;
    let visible_rows = span_semitones.clamp(PHRASE_VISIBLE_SEMITONES, 30);
    let center_midi = ((u16::from(min_midi) + u16::from(max_midi)) / 2) as u8;
    let half_span = (visible_rows / 2) as u8;
    let low_midi = center_midi
        .saturating_sub(half_span)
        .min(127_u8.saturating_sub(visible_rows as u8 - 1));
    let high_midi = (low_midi + visible_rows as u8 - 1).min(127);
    let num_rows = usize::from(high_midi - low_midi + 1);

    let (gutter_full, grid_full) = roll_area.split_left(PHRASE_GUTTER_W_PX);
    let (ruler_bar, pitch_grid) = grid_full.split_top(PHRASE_RULER_H_PX);
    let pitch_gutter = Rect::new(gutter_full.x, pitch_grid.y, gutter_full.w, pitch_grid.h);

    dl.panel(
        roll_area,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );

    // Crisp `20 px` Musical Bar/Beat Ruler header backdrop + bottom hairline.
    dl.fill(
        Rect::new(
            roll_area.x + 1.0,
            ruler_bar.y + 1.0,
            roll_area.w - 2.0,
            ruler_bar.h - 1.0,
        ),
        theme.surface.header.with_alpha(0.72),
    );
    dl.fill(
        Rect::new(
            roll_area.x + 1.0,
            ruler_bar.bottom() - 1.0,
            roll_area.w - 2.0,
            1.0,
        ),
        theme.border.grid_bar.with_alpha(0.75),
    );

    // Horizontal pitch rows with scale shading & tonic accent.
    let row_h = pitch_grid.h / num_rows as f32;
    let midi_to_row_y = |midi: u8| -> f32 {
        let clamped = midi.clamp(low_midi, high_midi);
        pitch_grid.y + f32::from(high_midi - clamped) * row_h
    };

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
            draw_mono_text_ui(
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
                ui,
            );
        }
    }

    // Vertical grid lines & `20 px` Musical Bar/Beat Ruler (`BAR 1 | 1.2 | 1.3 | 1.4 | BAR 2 ...`).
    let total_ticks = v.total_ticks.max(1) as f32;
    let bars = v.length_bars.max(1) as usize;
    let ticks_per_bar = (total_ticks / bars as f32).max(1.0);
    let beats_per_bar = (ticks_per_bar / 960.0).round().clamp(1.0, 16.0) as usize;
    let ticks_per_beat = ticks_per_bar / beats_per_bar as f32;
    let grid_ticks = v.grid_ticks.max(1) as f32;
    let sub_divs = (total_ticks / grid_ticks).round().clamp(1.0, 128.0) as usize;

    for i in 0..=sub_divs {
        let tick = i as f32 * grid_ticks;
        let gx = pitch_grid.x + (tick / total_ticks) * pitch_grid.w;
        let is_bar = (tick % ticks_per_bar).abs() < 1.0 || i == 0;
        let is_beat = (tick % ticks_per_beat).abs() < 1.0;
        let col = if is_bar {
            theme.border.grid_bar
        } else if is_beat {
            theme.border.grid_beat
        } else {
            theme.border.grid_step
        };
        dl.fill(Rect::new(gx, pitch_grid.y, 1.0, pitch_grid.h), col);
    }

    let total_beats = bars * beats_per_bar;
    for b_idx in 0..total_beats {
        let bar_num = b_idx / beats_per_bar + 1;
        let beat_in_bar = b_idx % beats_per_bar + 1;
        let tick = b_idx as f32 * ticks_per_beat;
        let bx = ruler_bar.x + (tick / total_ticks) * ruler_bar.w;
        let is_bar_start = beat_in_bar == 1;
        dl.fill(
            Rect::new(
                bx,
                if is_bar_start {
                    ruler_bar.y + 3.0
                } else {
                    ruler_bar.bottom() - 6.0
                },
                1.0,
                if is_bar_start { ruler_bar.h - 3.0 } else { 6.0 },
            ),
            if is_bar_start {
                theme.border.grid_bar
            } else {
                theme.border.grid_beat
            },
        );
        let beat_w = (ruler_bar.w / total_beats.max(1) as f32 - 4.0).max(20.0);
        let lbl = if is_bar_start {
            format!("BAR {bar_num}")
        } else {
            format!("{bar_num}.{beat_in_bar}")
        };
        if is_bar_start || beat_w >= 28.0 {
            draw_mono_text_ui(
                dl,
                Rect::new(bx + 5.0, ruler_bar.y, beat_w, ruler_bar.h - 1.0),
                &lbl,
                ui.font.micro.clamp(7.8, 9.4),
                is_bar_start,
                if is_bar_start {
                    theme.text.primary
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
                ui,
            );
        }
    }

    // True Pitched Ghost Capsules (`v.ghost_spans`) softly behind active foreground spans!
    dl.with_clip(pitch_grid, |dl| {
        if v.ghosts_visible {
            let ghost_col = theme.badges.pointer;
            for gs in &v.ghost_spans {
                if gs.midi_pitch < low_midi || gs.midi_pitch > high_midi {
                    continue;
                }
                let gx = pitch_grid.x + (gs.start_tick as f32 / total_ticks) * pitch_grid.w;
                let gw = ((gs.dur_tick.max(1) as f32 / total_ticks) * pitch_grid.w)
                    .max(6.0)
                    .min(pitch_grid.right() - gx);
                let gy = midi_to_row_y(gs.midi_pitch) + 2.0;
                let gh = (row_h - 4.0).max(3.5);
                let grect = Rect::new(gx, gy, gw, gh);
                dl.quad(
                    grect,
                    QuadStyle::solid(ghost_col.with_alpha(0.11)).with_radius(gh * 0.45),
                );
                draw_dashed_rect_outline(dl, grect, ghost_col.with_alpha(0.36), 1.0, 4.0, 3.5);
            }
        }
    });

    // Cursor cell highlight.
    let mut focal = pitch_grid.center();
    let mut cursor_head = focal;
    if v.cursor_midi >= low_midi && v.cursor_midi <= high_midi {
        let cx = pitch_grid.x + (v.cursor_tick as f32 / total_ticks) * pitch_grid.w;
        let cw = ((grid_ticks / total_ticks) * pitch_grid.w).max(12.0);
        let cy = midi_to_row_y(v.cursor_midi);
        let cur_rect = Rect::new(cx, cy, cw, row_h);
        dl.panel(
            cur_rect,
            theme.translucent_tint(theme.accent.edit_cursor, 0.28),
            theme.accent.edit_cursor.with_alpha(0.75),
            theme.radii.note,
            1.2,
            0.0,
        );
        focal = cur_rect.center();
        cursor_head = focal;
    }

    // Precompute span horizontal & lead-pitch coordinates for Cubic Bezier Voice-Leading Splines
    // and non-colliding Tuplet Brackets!
    struct SpanGeom {
        nx: f32,
        slot_w: f32,
        gate_w: f32,
        top_y: f32,
        bot_y: f32,
        lead_cy: f32,
        has_visible: bool,
    }
    let mut span_geoms: Vec<SpanGeom> = Vec::with_capacity(v.spans.len());
    for sp in &v.spans {
        let nx = pitch_grid.x + (sp.start_tick as f32 / total_ticks) * pitch_grid.w;
        let max_w = (pitch_grid.right() - nx).max(4.0);
        let slot_w = ((sp.slot_dur_tick.max(1) as f32 / total_ticks) * pitch_grid.w)
            .max(6.0)
            .min(max_w);
        let eff_gate_ticks = (sp.gate_dur_tick.max(1) as f32)
            .max(sp.slot_dur_tick.max(1) as f32 * sp.gate_ratio.max(0.05));
        let gate_w = ((eff_gate_ticks / total_ticks) * pitch_grid.w)
            .max(4.0)
            .min(max_w);
        let pitches = if sp.midi_pitches.is_empty() {
            &sp.midi_notes
        } else {
            &sp.midi_pitches
        };
        let mut top_y = pitch_grid.bottom();
        let mut bot_y = pitch_grid.y;
        let mut lead_cy = pitch_grid.center()[1];
        let mut has_visible = false;
        let mut highest_vis = 0_u8;
        for &m in pitches {
            if m >= low_midi && m <= high_midi {
                let ny = midi_to_row_y(m) + 1.0;
                let nh = (row_h - 2.0).max(4.0);
                top_y = top_y.min(ny);
                bot_y = bot_y.max(ny + nh);
                if !has_visible || m >= highest_vis {
                    highest_vis = m;
                    lead_cy = ny + nh * 0.5;
                }
                has_visible = true;
            }
        }
        span_geoms.push(SpanGeom {
            nx,
            slot_w,
            gate_w,
            top_y,
            bot_y,
            lead_cy,
            has_visible,
        });
    }

    dl.with_clip(pitch_grid, |dl| {
        // Cubic Bezier Voice-Leading Splines connecting sequential note/chord heads across time,
        // glowing bright amber (`2.2 px` + soft under-glow) when `sp.slide == true`!
        for idx in 1..v.spans.len() {
            let prev_g = &span_geoms[idx - 1];
            let curr_g = &span_geoms[idx];
            if !prev_g.has_visible || !curr_g.has_visible {
                continue;
            }
            let x0 = (prev_g.nx + prev_g.gate_w * 0.85).min(curr_g.nx);
            let y0 = prev_g.lead_cy;
            let x1 = curr_g.nx + 2.0;
            let y1 = curr_g.lead_cy;
            if x1 <= x0 + 2.0 && (y1 - y0).abs() < 1.5 {
                continue;
            }
            let mx = (x0 + x1) * 0.5;
            let p0 = [x0, y0];
            let c0 = [mx, y0];
            let c1 = [mx, y1];
            let p1 = [x1, y1];
            let mut curve = Vec::with_capacity(PHRASE_VOICE_SPLINE_STEPS + 1);
            for s in 0..=PHRASE_VOICE_SPLINE_STEPS {
                let t = s as f32 / PHRASE_VOICE_SPLINE_STEPS as f32;
                curve.push(eval_cubic_bezier(p0, c0, c1, p1, t));
            }
            let is_slide = v.spans[idx].slide || v.spans[idx - 1].slide;
            if is_slide {
                dl.polyline(&curve, 5.2, theme.accent.edit.with_alpha(0.24), 0.0, None);
                dl.polyline(
                    &curve,
                    2.2,
                    theme.accent.edit,
                    theme.glow.active_note * 0.55,
                    None,
                );
            } else {
                dl.polyline(
                    &curve,
                    1.25,
                    theme.accent.routing.with_alpha(0.44),
                    0.0,
                    None,
                );
            }
        }

        // Foreground Vertical Chord Pillars, Dual-Layer Slot + Gate Capsules, Chord Symbols & Tuplets!
        for (sp_idx, sp) in v.spans.iter().enumerate() {
            let g = &span_geoms[sp_idx];
            let pitches = if sp.midi_pitches.is_empty() {
                &sp.midi_notes
            } else {
                &sp.midi_pitches
            };
            let is_focused = v.focused_span_index == Some(sp_idx);
            let vel = sp.velocity.clamp(0.15, 1.0);
            let note_col = if is_focused {
                theme.accent.edit
            } else if !sp.locks.is_empty() {
                theme.accent.modulation
            } else if sp.tuplet_group.is_some() {
                theme.accent.routing.mix(theme.accent.edit, 0.38)
            } else {
                theme.accent.routing
            };

            // Vertical Harmonic Chord Pillar uniting lowest -> highest chord tone (`len >= 2`).
            if pitches.len() >= 2 && g.has_visible && g.bot_y > g.top_y + 4.0 {
                let wash_w = g.gate_w.min(g.slot_w).clamp(6.0, 22.0);
                dl.quad(
                    Rect::new(g.nx + 1.0, g.top_y + 2.0, wash_w, g.bot_y - g.top_y - 4.0),
                    QuadStyle::solid(note_col.with_alpha(0.10)).with_radius(3.0),
                );
                dl.quad(
                    Rect::new(g.nx + 2.0, g.top_y + 2.0, 3.0, g.bot_y - g.top_y - 4.0),
                    QuadStyle::solid(note_col.with_alpha(0.58)).with_radius(1.5),
                );
            }

            let mut recorded_span_anchor = false;
            let nh = (row_h - 2.0).max(4.5);

            // Iterate descending pitch so highest (melodic lead) note records primary span anchor!
            for &midi in pitches.iter().rev() {
                if midi < low_midi || midi > high_midi {
                    continue;
                }
                let ny = midi_to_row_y(midi) + 1.0;
                let slot_rect = Rect::new(g.nx, ny, g.slot_w, nh);
                let gate_rect = Rect::new(g.nx, ny, g.gate_w, nh);
                let rad = (nh * 0.46).min(6.5);

                // Outer rhythmic `slot_dur_tick` shell (`alpha ~ 0.18` + hairline border).
                dl.quad_full(
                    slot_rect,
                    QuadStyle {
                        color_top: note_col.with_alpha(0.18),
                        color_bottom: note_col.with_alpha(0.12),
                        radius: rad,
                        border_color: note_col.with_alpha(0.40),
                        border_width: 1.0,
                        emissive: 0.0,
                        hatch_period: 0.0,
                    },
                );

                // Inner glowing 2-stop `gate_dur_tick` fill (supporting `gate_ratio > 1.0` legato overlap!).
                let fill_top = note_col
                    .brighten(if is_focused { 0.24 } else { 0.15 })
                    .with_alpha(0.76 + 0.22 * vel);
                let fill_bot = note_col.with_alpha(0.58 + 0.34 * vel);
                dl.quad_full(
                    gate_rect,
                    QuadStyle {
                        color_top: fill_top,
                        color_bottom: fill_bot,
                        radius: rad,
                        border_color: if is_focused {
                            theme.text.primary
                        } else {
                            note_col.brighten(0.25)
                        },
                        border_width: if is_focused { 1.45 } else { 1.0 },
                        emissive: if is_focused {
                            theme.glow.active_note * 0.55
                        } else if vel > 0.85 {
                            theme.glow.active_note * 0.28
                        } else {
                            0.0
                        },
                        hatch_period: 0.0,
                    },
                );

                // Crisp right-edge gate handle dot (`r = 2.6 px`).
                if gate_rect.w >= 9.0 {
                    let dr = PHRASE_GATE_DOT_R_PX;
                    let dx = (gate_rect.right() - dr - 2.2).max(gate_rect.x + dr + 1.0);
                    let dy = gate_rect.center()[1];
                    dl.quad(
                        Rect::new(dx - dr, dy - dr, dr * 2.0, dr * 2.0),
                        QuadStyle::solid(theme.text.primary.with_alpha(0.92)).with_radius(dr),
                    );
                }

                // Ratchet subdivisions inside note bar.
                if sp.ratchet > 1 && gate_rect.w >= 10.0 {
                    for r in 1..sp.ratchet {
                        let rx = gate_rect.x + gate_rect.w * (f32::from(r) / f32::from(sp.ratchet));
                        dl.fill(
                            Rect::new(rx, gate_rect.y + 1.5, 1.0, (gate_rect.h - 3.0).max(2.0)),
                            theme.text.inverted.with_alpha(0.75),
                        );
                    }
                }

                // Tie arc extending smoothly to the next note onset.
                if sp.tie_next {
                    let ax0 = gate_rect.right() - 2.0;
                    let ax1 = (gate_rect.right() + 16.0).min(pitch_grid.right());
                    let ay = gate_rect.y;
                    let arc_pts = [
                        (ax0, ay + 2.0),
                        ((ax0 + ax1) * 0.5, (ay - 5.5).max(pitch_grid.y + 1.0)),
                        (ax1, ay + 2.0),
                    ];
                    dl.polyline(&arc_pts, 1.5, theme.text.primary, 0.0, None);
                }

                let hit_rect = Rect::new(g.nx, ny, g.slot_w.max(g.gate_w), nh);
                dl.push_hit(
                    HitTarget::LensHandle {
                        kind: LENS_HANDLE_NOTE_EVENT,
                        index: sp_idx as u32,
                    },
                    HitShape::Rect(hit_rect),
                );
                if !recorded_span_anchor {
                    anchors.record_rect(LENS_HANDLE_NOTE_EVENT, sp_idx as u32, gate_rect);
                    if is_focused {
                        focal = gate_rect.center();
                        cursor_head = gate_rect.center();
                    }
                    recorded_span_anchor = true;
                }
            }

            // Extended Chord Symbol (`Dm9`, `Cmaj9`, `G13`, `C/E`) above highest chord tone!
            if let Some(chord) = &sp.chord_label {
                if g.has_visible {
                    let cy = (g.top_y - 14.0).max(pitch_grid.y + 1.0);
                    draw_mono_text_ui(
                        dl,
                        Rect::new(g.nx, cy, g.slot_w.max(54.0), 13.0),
                        chord,
                        ui.font.micro.clamp(8.2, 9.8),
                        true,
                        if is_focused {
                            theme.accent.warning_key
                        } else {
                            theme.accent.focus
                        },
                        TextAlign::Left,
                        ui,
                    );
                }
            }

            // Non-Colliding Tuplet Bracket (`╰3╯` / `╰5╯`) lifted cleanly above ALL notes & chord symbols in group!
            if let Some(tg) = sp.tuplet_group {
                if tg.index == 0 && g.has_visible {
                    let mut grp_end_x = g.nx + g.slot_w * f32::from(tg.actual);
                    let mut grp_top_y = g.top_y;
                    let mut any_chord_in_grp = sp.chord_label.is_some();
                    for k in 1..usize::from(tg.actual) {
                        let Some(next_sp) = v.spans.get(sp_idx + k) else {
                            break;
                        };
                        if next_sp
                            .tuplet_group
                            .is_some_and(|ntg| ntg.actual == tg.actual && ntg.index == k as u8)
                        {
                            let ng = &span_geoms[sp_idx + k];
                            grp_end_x = grp_end_x.max(ng.nx + ng.slot_w);
                            if ng.has_visible {
                                grp_top_y = grp_top_y.min(ng.top_y);
                            }
                            any_chord_in_grp |= next_sp.chord_label.is_some();
                        }
                    }
                    let grp_w = (grp_end_x - g.nx).max(24.0).min(pitch_grid.right() - g.nx);
                    let chord_lift = if any_chord_in_grp { 14.0 } else { 0.0 };
                    let by = (grp_top_y - 16.0 - chord_lift).max(pitch_grid.y + 2.0);
                    let tup_lbl = format!("╰{}╯", tg.actual);
                    let lbl_w = mono_text_width_ui(&tup_lbl, ui.font.micro, ui) + 6.0;
                    let mid_x = g.nx + grp_w * 0.5;
                    let arm_l_end = (mid_x - lbl_w * 0.5).max(g.nx + 3.0);
                    let arm_r_start = (mid_x + lbl_w * 0.5).min(g.nx + grp_w - 3.0);
                    if arm_l_end > g.nx + 3.0 {
                        dl.polyline(
                            &[(g.nx, by + 10.0), (g.nx, by + 6.0), (arm_l_end, by + 6.0)],
                            1.2,
                            theme.accent.edit,
                            0.0,
                            None,
                        );
                    }
                    if g.nx + grp_w > arm_r_start + 3.0 {
                        dl.polyline(
                            &[
                                (arm_r_start, by + 6.0),
                                (g.nx + grp_w, by + 6.0),
                                (g.nx + grp_w, by + 10.0),
                            ],
                            1.2,
                            theme.accent.edit,
                            0.0,
                            None,
                        );
                    }
                    draw_mono_text_ui(
                        dl,
                        Rect::new(mid_x - lbl_w * 0.5, by, lbl_w, 13.0),
                        &tup_lbl,
                        ui.font.micro.clamp(8.0, 9.6),
                        true,
                        theme.accent.edit,
                        TextAlign::Center,
                        ui,
                    );
                }
            }
        }
    });

    // Live emerald playhead needle across piano roll.
    if let Some(ptick) = v.playhead_tick {
        let px = pitch_grid.x + ((ptick / total_ticks).clamp(0.0, 1.0)) * pitch_grid.w;
        dl.rounded_glow(
            Rect::new(px - 1.0, pitch_grid.y, 2.0, pitch_grid.h),
            theme.accent.playhead,
            1.0,
            theme.glow.playhead,
        );
    }

    // Note-Head Anchored 9-Petal `COMPOSE` Continuation Radial (`v.compose_radial`)!
    if let Some(comp) = &v.compose_radial {
        let anchor_pt = comp
            .anchor_span_index
            .and_then(|idx| anchors.get((LENS_HANDLE_NOTE_EVENT, idx as u32)))
            .map(|(_, c)| c)
            .unwrap_or(cursor_head);
        draw_phrase_compose_radial(dl, pitch_grid, comp, anchor_pt, ui, theme);
    }

    // Interactive `/` Tuplet Subdivision Prompt (`v.tuplet_split_prompt`)!
    if v.tuplet_split_prompt {
        draw_tuplet_split_prompt_bar(dl, pitch_grid, ui, theme);
    }

    // 3. Bottom synced `VEL` Lollipop Velocity Lane (`1:1` horizontal alignment with `pitch_grid`!).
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
    let (vel_gutter, _vel_right) = vel_area.split_left(PHRASE_GUTTER_W_PX);
    draw_mono_text_ui(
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
        ui,
    );

    let status_h = if v.compose_radial.is_some() {
        16.0
    } else {
        0.0
    };
    let vi = Rect::new(
        pitch_grid.x,
        vel_area.y + 8.0,
        pitch_grid.w,
        (vel_area.h - 14.0 - status_h).max(18.0),
    );
    if !vi.is_empty() {
        for frac in [0.25_f32, 0.50, 0.75] {
            dl.fill(
                Rect::new(vi.x, vi.y + vi.h * frac, vi.w, 1.0),
                theme
                    .border
                    .grid_step
                    .with_alpha(if (frac - 0.5).abs() < 0.01 {
                        0.85
                    } else {
                        0.45
                    }),
            );
        }
        for b_idx in 0..=bars {
            let gx = vi.x + (b_idx as f32 / bars as f32) * vi.w;
            dl.fill(
                Rect::new(gx, vi.y, 1.0, vi.h),
                theme.border.grid_bar.with_alpha(0.45),
            );
        }
        for (sp_idx, sp) in v.spans.iter().enumerate() {
            let is_focused = v.focused_span_index == Some(sp_idx);
            let sx = vi.x + (sp.start_tick as f32 / total_ticks) * vi.w + 2.5;
            let vh = (vi.h * sp.velocity.clamp(0.06, 1.0)).max(5.0);
            let head_y = vi.bottom() - vh;
            let col = if is_focused {
                theme.accent.edit
            } else {
                theme.accent.routing
            };
            let head_r = if is_focused {
                PHRASE_VEL_HEAD_FOCUSED_R_PX
            } else {
                PHRASE_VEL_HEAD_R_PX
            };

            // Crisp `2 px` vertical lollipop stem.
            dl.rounded(
                Rect::new(
                    sx - PHRASE_VEL_STEM_W_PX * 0.5,
                    head_y,
                    PHRASE_VEL_STEM_W_PX,
                    vh,
                ),
                col.with_alpha(if is_focused { 0.96 } else { 0.76 }),
                1.0,
            );
            // Soft radial glow + glowing circular lollipop head!
            let glow_r = head_r * 2.1;
            dl.quad(
                Rect::new(sx - glow_r, head_y - glow_r, glow_r * 2.0, glow_r * 2.0),
                QuadStyle::radial_glow(
                    col.with_alpha(if is_focused { 0.36 } else { 0.18 }),
                    glow_r,
                    0.0,
                ),
            );
            dl.quad(
                Rect::new(sx - head_r, head_y - head_r, head_r * 2.0, head_r * 2.0),
                QuadStyle::solid(col)
                    .with_radius(head_r)
                    .with_border(
                        theme
                            .text
                            .primary
                            .with_alpha(if is_focused { 0.95 } else { 0.55 }),
                        1.1,
                    )
                    .with_emissive(if is_focused { 0.36 } else { 0.14 }),
            );
        }

        if let Some(ptick) = v.playhead_tick {
            let px = vi.x + ((ptick / total_ticks).clamp(0.0, 1.0)) * vi.w;
            dl.fill(
                Rect::new(px - 0.75, vi.y, 1.5, vi.h),
                theme.accent.playhead.with_alpha(0.75),
            );
        }
    }

    if let Some(comp) = &v.compose_radial {
        let dot_suffix = if comp.dotted && !comp.dur_label.ends_with('.') {
            "."
        } else {
            ""
        };
        let status_txt = format!(
            "COMPOSE: {}{} ({}t) · uiopymnbr write · 1..4 dur · . dot · /2..5 split · = tie · Esc browse",
            comp.dur_label, dot_suffix, comp.dur_ticks
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                vel_area.x + 12.0,
                vel_area.bottom() - 16.0,
                (vel_area.w - 24.0).max(40.0),
                14.0,
            ),
            &status_txt,
            ui.font.micro.clamp(7.8, 9.2),
            true,
            theme.accent.warning_key,
            TextAlign::Center,
            ui,
        );
    }

    focal
}

/// Render the Note-Head Anchored 9-Petal `COMPOSE` Continuation Radial (`uiopymnbr`)
/// clamped cleanly inside `pitch_grid` with zero capsule collisions!
fn draw_phrase_compose_radial(
    dl: &mut DisplayList,
    pitch_grid: Rect,
    comp: &ComposeContinuationView,
    note_head: [f32; 2],
    ui: &UiMetrics,
    theme: &Theme,
) {
    if pitch_grid.is_empty() || comp.petals.is_empty() {
        return;
    }
    let scale = ui.ui_scale.clamp(0.85, 1.25);
    let ring_r = (COMPOSE_RADIAL_BASE_R_PX * scale)
        .min(pitch_grid.h * 0.35)
        .min(pitch_grid.w * 0.22)
        .max(66.0);
    let pad_x = ring_r + 52.0;
    let pad_y = ring_r + 22.0;
    let rcx = note_head[0].clamp(
        (pitch_grid.x + pad_x).min(pitch_grid.center()[0]),
        (pitch_grid.right() - pad_x).max(pitch_grid.center()[0]),
    );
    let rcy = note_head[1].clamp(
        (pitch_grid.y + pad_y).min(pitch_grid.center()[1]),
        (pitch_grid.bottom() - pad_y).max(pitch_grid.center()[1]),
    );

    dl.with_clip(pitch_grid, |dl| {
        // Soft warm radial aura centered on the compose ring.
        let aura_r = ring_r * 1.18;
        dl.quad(
            Rect::new(rcx - aura_r, rcy - aura_r, aura_r * 2.0, aura_r * 2.0),
            QuadStyle::radial_glow(theme.accent.edit.with_alpha(0.09), aura_r, 0.0),
        );

        // If boundary clamping shifted `(rcx, rcy)` away from `note_head`, tether them cleanly!
        if (rcx - note_head[0]).hypot(rcy - note_head[1]) > 6.0 {
            draw_dashed_line(
                dl,
                note_head,
                [rcx, rcy],
                1.2,
                theme.accent.edit.with_alpha(0.65),
                4.0,
                3.5,
            );
        }

        // Whisper-faint dashed amber orbital ring (`r = ring_r`).
        let dash_step = TAU / COMPOSE_RADIAL_DASH_COUNT as f32;
        let dash_arc = dash_step * 0.45;
        for i in 0..COMPOSE_RADIAL_DASH_COUNT {
            let a0 = i as f32 * dash_step;
            let a1 = a0 + dash_arc;
            dl.polyline(
                &[
                    (rcx + ring_r * a0.cos(), rcy + ring_r * a0.sin()),
                    (rcx + ring_r * a1.cos(), rcy + ring_r * a1.sin()),
                ],
                1.1,
                theme.accent.edit.with_alpha(0.42),
                0.0,
                None,
            );
        }

        // Measure & position all 9 dark-glass preview capsules around `(rcx, rcy)`.
        let safe_roll = pitch_grid.inset(4.0, 4.0);
        let ph = (COMPOSE_PETAL_H_PX * scale).round().max(28.0);
        let top_fz = ui.font.caption.clamp(9.2, 11.2);
        let sub_fz = ui.font.micro.clamp(7.5, 9.0);

        let mut rects: Vec<Rect> = Vec::with_capacity(comp.petals.len());
        let mut top_lines: Vec<String> = Vec::with_capacity(comp.petals.len());
        let mut colors: Vec<Color> = Vec::with_capacity(comp.petals.len());

        for petal in &comp.petals {
            let top_txt = format!("[{}] {}", petal.key, petal.preview_label);
            let pw = (mono_text_width_ui(&top_txt, top_fz, ui).max(mono_text_width_ui(
                petal.label,
                sub_fz,
                ui,
            )) + 16.0)
                .clamp(
                    COMPOSE_PETAL_MIN_W_PX * scale,
                    COMPOSE_PETAL_MAX_W_PX * scale,
                );
            let rad = petal.angle_deg.to_radians();
            let px = (rcx + (ring_r * 1.12) * rad.cos() - pw * 0.5)
                .clamp(safe_roll.x, (safe_roll.right() - pw).max(safe_roll.x));
            let py = (rcy + (ring_r * 1.05) * rad.sin() - ph * 0.5)
                .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));

            let pcol = match petal.degree_delta {
                None => theme.badges.bypass,
                Some(0) => theme.accent.focus,
                Some(1 | 2) => theme.accent.routing,
                Some(4 | -4) => theme.accent.playhead,
                Some(d) if d >= 7 => theme.accent.modulation,
                Some(_) => theme.accent.edit,
            };
            rects.push(Rect::new(px, py, pw, ph));
            top_lines.push(top_txt);
            colors.push(pcol);
        }

        // Pairwise relaxation + clearance from `note_head` so zero capsules overlap!
        let head_clear = Rect::new(note_head[0] - 20.0, note_head[1] - 10.0, 40.0, 20.0);
        for _ in 0..10 {
            for i in 0..rects.len() {
                let inter_h = rects[i].intersect(head_clear);
                if !inter_h.is_empty() {
                    let dy = if rects[i].center()[1] <= note_head[1] {
                        -(inter_h.h + 4.0)
                    } else {
                        inter_h.h + 4.0
                    };
                    rects[i].y = (rects[i].y + dy)
                        .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                }
                for j in (i + 1)..rects.len() {
                    let pad_a = rects[i].expand(4.5);
                    let pad_b = rects[j].expand(4.5);
                    let inter = pad_a.intersect(pad_b);
                    if !inter.is_empty() {
                        if inter.w < inter.h {
                            let push = inter.w * 0.52;
                            let sign = if rects[i].center()[0] <= rects[j].center()[0] {
                                -1.0
                            } else {
                                1.0
                            };
                            rects[i].x = (rects[i].x + sign * push).clamp(
                                safe_roll.x,
                                (safe_roll.right() - rects[i].w).max(safe_roll.x),
                            );
                            rects[j].x = (rects[j].x - sign * push).clamp(
                                safe_roll.x,
                                (safe_roll.right() - rects[j].w).max(safe_roll.x),
                            );
                        } else {
                            let push = inter.h * 0.52;
                            let sign = if rects[i].center()[1] <= rects[j].center()[1] {
                                -1.0
                            } else {
                                1.0
                            };
                            rects[i].y = (rects[i].y + sign * push)
                                .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                            rects[j].y = (rects[j].y - sign * push)
                                .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                        }
                    }
                }
            }
        }

        // Subtle spokes from near `(rcx, rcy)` to each petal center.
        for (idx, pr) in rects.iter().enumerate() {
            let [pcx, pcy] = pr.center();
            let dx = pcx - rcx;
            let dy = pcy - rcy;
            let len = dx.hypot(dy);
            if len > 20.0 {
                let ux = dx / len;
                let uy = dy / len;
                dl.polyline(
                    &[(rcx + ux * 16.0, rcy + uy * 16.0), (pcx, pcy)],
                    0.95,
                    colors[idx].with_alpha(0.24),
                    0.0,
                    None,
                );
            }
        }

        // Render the 9 dark-glass two-line preview capsules!
        for (idx, ((petal, pr), top_txt)) in comp
            .petals
            .iter()
            .zip(rects.iter())
            .zip(top_lines.iter())
            .enumerate()
        {
            let pcol = colors[idx];
            dl.quad_full(
                *pr,
                QuadStyle {
                    color_top: theme.surface.overlay.with_alpha(0.94),
                    color_bottom: theme.surface.recessed.with_alpha(0.95),
                    radius: 9.5,
                    border_color: pcol.with_alpha(0.78),
                    border_width: 1.2,
                    emissive: 0.08,
                    hatch_period: 0.0,
                },
            );
            draw_mono_text_ui(
                dl,
                Rect::new(pr.x + 5.0, pr.y + 2.0, pr.w - 10.0, 15.0),
                top_txt,
                top_fz,
                true,
                theme.text.primary,
                TextAlign::Center,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(pr.x + 5.0, pr.y + 16.0, pr.w - 10.0, 12.0),
                petal.label,
                sub_fz,
                false,
                pcol,
                TextAlign::Center,
                ui,
            );
            dl.push_hit(HitTarget::RadialPetal(idx), HitShape::Rect(*pr));
        }
    });
}

/// Render the centered floating amber-rimmed `/` Tuplet Subdivision Prompt Bar inside `pitch_grid`.
fn draw_tuplet_split_prompt_bar(
    dl: &mut DisplayList,
    pitch_grid: Rect,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let entries: [(&str, &str); 5] = [
        ("2", "÷2"),
        ("3", "÷3 ╰3╯"),
        ("4", "÷4"),
        ("5", "÷5 ╰5╯"),
        ("Esc", "Cancel"),
    ];
    let prefix = "Split Span into Tuplet:";
    let fz = ui.font.caption;
    let mut bar_w = mono_text_width_ui(prefix, fz, ui) + 28.0;
    for (key, desc) in entries {
        bar_w += mono_text_width_ui(key, ui.font.micro, ui)
            + 16.0
            + mono_text_width_ui(desc, fz, ui)
            + 16.0;
    }
    bar_w = bar_w.min((pitch_grid.w - 20.0).max(180.0));
    let bar_h = TUPLET_PROMPT_H_PX;
    let bx = pitch_grid.x + (pitch_grid.w - bar_w) * 0.5;
    let by = (pitch_grid.bottom() - bar_h - 14.0).max(pitch_grid.y + 8.0);
    let bar_rect = Rect::new(bx, by, bar_w, bar_h);

    dl.quad_full(
        bar_rect,
        QuadStyle {
            color_top: theme.surface.overlay.with_alpha(0.96),
            color_bottom: theme.surface.recessed.with_alpha(0.96),
            radius: bar_h * 0.5,
            border_color: theme.accent.edit,
            border_width: 1.5,
            emissive: theme.glow.edit_border * 0.45,
            hatch_period: 0.0,
        },
    );

    let mut cx = bar_rect.x + 14.0;
    let pref_w = mono_text_width_ui(prefix, fz, ui);
    draw_mono_text_ui(
        dl,
        Rect::new(cx, bar_rect.y, pref_w, bar_rect.h),
        prefix,
        fz,
        true,
        theme.accent.warning_key,
        TextAlign::Left,
        ui,
    );
    cx += pref_w + 10.0;

    let tag_h = 19.0;
    let tag_y = bar_rect.y + (bar_rect.h - tag_h) * 0.5;
    for (idx, (key, desc)) in entries.into_iter().enumerate() {
        let is_cancel = key == "Esc";
        let kcol = if is_cancel {
            theme.badges.bypass
        } else {
            theme.accent.edit
        };
        let kw = draw_safe_tag_ui(dl, cx, tag_y, tag_h, key, !is_cancel, kcol, ui, theme);
        cx += kw + 5.0;
        let dw = mono_text_width_ui(desc, fz, ui);
        if cx + dw > bar_rect.right() - 10.0 {
            break;
        }
        draw_mono_text_ui(
            dl,
            Rect::new(cx, bar_rect.y, dw + 2.0, bar_rect.h),
            desc,
            fz,
            !is_cancel,
            if is_cancel {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
            ui,
        );
        cx += dw + if idx + 1 < entries.len() { 12.0 } else { 0.0 };
    }
}

// =============================================================================
// 3. WaveformSlice Lens (`Sampler`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_waveform_slice_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &WaveformSliceLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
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
    let sw = measure_pill_width_ui(sample_lbl, s_st, ui).min(toolbar.w * 0.38);
    draw_pill_ui(dl, Rect::new(lx, py, sw, ph), sample_lbl, s_st, ui);
    lx += sw + 6.0;

    let loop_str = match v.loop_mode {
        SampleLoopMode::Off => "Loop Off",
        SampleLoopMode::Forward => "Loop Fwd",
        SampleLoopMode::PingPong => "Loop PingPong",
    };
    let toolbar_items = [
        (format!("{} Hz", v.sample_rate), theme.accent.routing, false),
        (
            format!("Root {}", v.root_note_name),
            theme.accent.focus,
            false,
        ),
        (loop_str.to_string(), theme.accent.modulation, true),
        (
            pluralize(v.slices.len(), "Slice", "Slices"),
            theme.badges.conductor,
            false,
        ),
    ];
    for (txt, col, is_loop_pill) in toolbar_items {
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.caption;
        st.radius = ph * 0.5;
        st.text_color = col;
        let w = measure_pill_width_ui(&txt, st, ui);
        if lx + w > toolbar.right() - 160.0 {
            break;
        }
        let pr = Rect::new(lx, py, w, ph);
        draw_pill_ui(dl, pr, &txt, st, ui);
        if is_loop_pill {
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_LOOP_REGION,
                    index: 0,
                },
                HitShape::Rect(pr),
            );
            anchors.record_rect(LENS_HANDLE_LOOP_REGION, 0, pr);
        }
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
    let zw = measure_pill_width_ui(zsnap_lbl, z_st, ui);
    let z_rect = Rect::new(toolbar.right() - zw, py, zw, ph);
    draw_pill_ui(dl, z_rect, zsnap_lbl, z_st, ui);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_ZERO_SNAP,
            index: 0,
        },
        HitShape::Rect(z_rect),
    );
    anchors.record_rect(LENS_HANDLE_ZERO_SNAP, 0, z_rect);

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
        draw_mono_text_ui(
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
            ui,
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
            let lrect = Rect::new(lx0, inner.y, lx1 - lx0, inner.h);
            dl.quad(
                lrect,
                QuadStyle::solid(theme.starfield.lens_loop_wash)
                    .with_radius(4.0)
                    .with_border(theme.accent.routing.with_alpha(0.32), 1.0),
            );
            anchors.record_anchor(
                LENS_HANDLE_LOOP_REGION,
                0,
                Rect::new(lx0, inner.y + 4.0, (lx1 - lx0).min(80.0), 18.0),
                [(lx0 + lx1) * 0.5, inner.y + 18.0],
            );
        }
    }

    // Peak envelope or empty state.
    if v.peaks.is_empty() {
        draw_mono_text_ui(
            dl,
            inner,
            "No audio buffer loaded — press [gs] to browse & load a sample",
            ui.font.body,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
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
        let tw = measure_pill_width_ui(&tag, st, ui);
        let tr = Rect::new(
            (sx - tw * 0.5).clamp(inner.x + 2.0, (inner.right() - tw - 2.0).max(inner.x)),
            inner.bottom() - 20.0,
            tw,
            17.0,
        );
        draw_pill_ui(dl, tr, &tag, st, ui);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_SLICE,
                index: sl.index as u32,
            },
            HitShape::Rect(Rect::new(sx - 8.0, inner.y, 16.0, inner.h)),
        );
        anchors.record_anchor(LENS_HANDLE_SLICE, sl.index as u32, tr, [sx, mid_y]);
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

#[allow(clippy::too_many_arguments)]
fn draw_polyrhythm_matrix_lens(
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
        Rect::new(cx - 72.0, cy - 18.0, 144.0, 20.0),
        &format!("E({}, {})", v.pulses, v.steps),
        ui.font.title,
        true,
        theme.text.primary,
        TextAlign::Center,
        ui,
    );
    draw_mono_text_ui(
        dl,
        Rect::new(cx - 72.0, cy + 4.0, 144.0, 16.0),
        &format!("rot {:+} · {}", v.rotate, v.pitch_label),
        ui.font.caption,
        false,
        theme.text.secondary,
        TextAlign::Center,
        ui,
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
        let rr = Rect::new(ri.x, sy, ri.w, 30.0);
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
        .draw(dl, rr, theme);
        anchors.record_rect(LENS_HANDLE_PARAM_ROW, i as u32, rr);
    }

    [cx, cy]
}

// =============================================================================
// 5, 7, 8, 9. Analytical DSP Lenses (`BodeEq`, `Oscilloscope`, `TransferGr`, `SpaceTapModal`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_bode_eq_lens(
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
        let mode_pills: [(&str, &[&str], u32); 5] = [
            ("5:LP6", &["LP 6dB", "LowPass6"], 4),
            ("4:HP12", &["High-pass", "HighPass"], 2),
            ("3:BP12", &["Band-pass", "BandPass"], 1),
            ("2:Acid LP", &["Acid LP", "AcidLowPass"], 3),
            ("1:LP24", &["Low-pass", "LowPass"], 0),
        ];
        for (lbl, matchers, mode_idx) in mode_pills {
            let active = matchers.iter().any(|m| active_mode.eq_ignore_ascii_case(m));
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.caption;
            st.pad_x = 8.0;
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
            let pw = measure_pill_width_ui(lbl, st, ui);
            if right_limit - pw < top_bar.x + 180.0 {
                break;
            }
            right_limit -= pw;
            let pr = Rect::new(right_limit, pill_y, pw, pill_h);
            draw_pill_ui(dl, pr, lbl, st, ui);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_FILTER_MODE,
                    index: mode_idx,
                },
                HitShape::Rect(pr),
            );
            anchors.record_rect(LENS_HANDLE_FILTER_MODE, mode_idx, pr);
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
            let pw = measure_pill_width_ui(lbl, st, ui);
            if right_limit - pw < top_bar.x + 180.0 {
                break;
            }
            right_limit -= pw;
            let pr = Rect::new(right_limit, pill_y, pw, pill_h);
            draw_pill_ui(dl, pr, lbl, st, ui);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_PARAM_ROW,
                    index: idx,
                },
                HitShape::Rect(pr),
            );
            anchors.record_rect(LENS_HANDLE_PARAM_ROW, idx, pr);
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
            let pw = measure_pill_width_ui(&txt, st, ui);
            if lx + pw > right_limit - 8.0 {
                break;
            }
            let pr = Rect::new(lx, pill_y, pw, pill_h);
            draw_pill_ui(dl, pr, &txt, st, ui);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_PARAM_ROW,
                    index: p_idx as u32,
                },
                HitShape::Rect(pr),
            );
            anchors.record_rect(LENS_HANDLE_PARAM_ROW, p_idx as u32, pr);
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
            let pw = measure_pill_width_ui(readout, st, ui);
            if lx + pw > right_limit - 8.0 {
                break;
            }
            let pr = Rect::new(lx, pill_y, pw, pill_h);
            draw_pill_ui(dl, pr, readout, st, ui);
            anchors.record_rect(LENS_HANDLE_PARAM_ROW, i as u32, pr);
            lx += pw + 5.0;
        }
    }
    if let Some(ref_lbl) = &dsp.reference_label {
        let mut rst = PillStyle::badge(theme.accent.modulation, theme);
        rst.font_size = ui.font.micro;
        rst.pad_x = 7.0;
        rst.radius = pill_h * 0.5;
        let rw = measure_pill_width_ui(ref_lbl, rst, ui);
        if lx + rw <= right_limit - 6.0 {
            draw_pill_ui(
                dl,
                Rect::new(lx, pill_y + 1.0, rw, pill_h - 2.0),
                ref_lbl,
                rst,
                ui,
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
        draw_mono_text_ui(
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
            ui,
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
        draw_mono_text_ui(
            dl,
            Rect::new(gx - 22.0, plot.bottom() + 4.0, 44.0, 14.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.2),
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    // Clipped plot interior: modulation band -> harmonic spectrum bars -> Bode curve -> crosshair -> 2D handle!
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
                let bw = measure_pill_width_ui(&h.label, st, ui);
                let bx = (hx - bw * 0.5).clamp(plot.x + 4.0, (plot.right() - bw - 4.0).max(plot.x));
                let by = if hy - 28.0 >= plot.y + 4.0 {
                    hy - 28.0
                } else {
                    (hy + 12.0).min(plot.bottom() - 20.0)
                };
                draw_pill_ui(dl, Rect::new(bx, by, bw, 18.0), &h.label, st, ui);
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
            anchors.record_circle(LENS_HANDLE_2D_POINT, idx as u32, [hx, hy], r + 2.0);
        }
    });

    draw_mono_text_ui(
        dl,
        footer_rect,
        if is_filter {
            "Drag 2D Handle (X = Cutoff 20Hz..20kHz log, Y = Resonance) · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        } else {
            "Drag EQ Band Handles (X = Freq 20Hz..20kHz log, Y = ±18 dB) · h/l Band · k/j Gain · f Flash · e Sculpt"
        },
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    focal
}

/// Width of the right-hand calibrated Gain Reduction meter column in `TransferGr` (`Compressor`/`Limiter`).
const DSP_GR_STRIP_W_PX: f32 = 108.0;
/// Gap between the main Transfer Curve panel and the calibrated `GR` meter column.
const DSP_GR_STRIP_GAP_PX: f32 = 10.0;
/// Width reserved on the right inside a full-stage DSP canvas when `show_level_meter` is active.
const DSP_LEVEL_METER_RESERVE_W_PX: f32 = 28.0;
/// Left gutter width for calibrated Y-axis labels across full-stage DSP plots.
const DSP_PLOT_Y_GUTTER_W_PX: f32 = 46.0;
/// Bottom gutter height for calibrated X-axis labels across full-stage DSP plots.
const DSP_PLOT_X_GUTTER_H_PX: f32 = 20.0;

/// Compute the inner 2D graphic plot [`Rect`] inside `lens_body` for full-stage Option A DSP Lenses
/// (`AdsrCurve`, `Oscilloscope`, `TransferGr`, `SpaceTapModal`), shared with `PointerController`.
pub fn full_stage_dsp_plot_rect(
    lens_body: Rect,
    has_gr_strip: bool,
    has_level_strip: bool,
) -> Rect {
    let (_, rest) = lens_body.split_top(26.0);
    let footer_h = 16.0;
    let stage_outer = Rect::new(
        rest.x,
        rest.y + 6.0,
        rest.w,
        (rest.h - footer_h - 10.0).max(120.0),
    );
    let stage_w = if has_gr_strip {
        (stage_outer.w - DSP_GR_STRIP_W_PX - DSP_GR_STRIP_GAP_PX).max(160.0)
    } else {
        stage_outer.w
    };
    let right_pad = if !has_gr_strip && has_level_strip {
        14.0 + DSP_LEVEL_METER_RESERVE_W_PX
    } else {
        14.0
    };
    Rect::new(
        stage_outer.x + DSP_PLOT_Y_GUTTER_W_PX,
        stage_outer.y + 10.0,
        (stage_w - DSP_PLOT_Y_GUTTER_W_PX - right_pad).max(80.0),
        (stage_outer.h - DSP_PLOT_X_GUTTER_H_PX - 16.0).max(60.0),
    )
}

fn compact_dsp_param_label(label: &str) -> &str {
    match label {
        "Attack" => "Atk",
        "Decay" => "Dec",
        "Sustain" => "Sus",
        "Release" => "Rel",
        "Pre-Delay" | "Predelay" => "Pre",
        "Threshold" => "Thr",
        "Resonance" => "Res",
        "Feedback" => "FB",
        "Pulse Width" => "PW",
        "Waveform" => "Wave",
        "Unison" => "Uni",
        "Detune" => "Det",
        "Brightness" => "Bright",
        "Structure" => "Struc",
        "Position" => "Pos",
        "Damping" => "Damp",
        "Highpass" | "High-Pass" => "HP",
        "Lowpass" | "Low-Pass" => "LP",
        "Burst Space" => "Space",
        "Bursts" => "Brst",
        "Trigger" => "Trig",
        "Division" => "Div",
        "Retrigger" => "Retrig",
        "Asymmetry" => "Asym",
        "Ceiling" => "Ceil",
        "Makeup" => "Make",
        "Sample Rate" => "SR",
        other => other,
    }
}

/// Render the cohesive full-stage Option A top horizontal parameter/mode pill bar (`26 px`),
/// highlighting the active parameter pill, co-emitting `LENS_HANDLE_PARAM_ROW` (and
/// `LENS_HANDLE_FILTER_MODE` for `Drive`), and recording every pill in `LensAnchorRegistry`.
#[allow(clippy::too_many_arguments)]
fn draw_dsp_top_param_bar(
    dl: &mut DisplayList,
    top_bar: Rect,
    dsp: &DspPlotView,
    audition_active: bool,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let pill_h = 22.0;
    let pill_y = top_bar.y + (top_bar.h - pill_h) * 0.5;
    let mut right_limit = top_bar.right();

    if audition_active {
        let aud_lbl = "AUDITION";
        let mut ast = PillStyle::solid_accent(theme.accent.audition, 0.20, theme);
        ast.font_size = ui.font.micro;
        ast.pad_x = 7.5;
        ast.radius = pill_h * 0.5;
        let aw = measure_pill_width_ui(aud_lbl, ast, ui);
        if right_limit - aw > top_bar.x + 140.0 {
            right_limit -= aw;
            draw_pill_ui(
                dl,
                Rect::new(right_limit, pill_y + 1.0, aw, pill_h - 2.0),
                aud_lbl,
                ast,
                ui,
            );
            right_limit -= 5.0;
        }
    }

    if let Some(ref_lbl) = &dsp.reference_label {
        let mut rst = PillStyle::badge(theme.accent.modulation, theme);
        rst.font_size = ui.font.micro;
        rst.pad_x = 7.0;
        rst.radius = pill_h * 0.5;
        let rw = measure_pill_width_ui(ref_lbl, rst, ui);
        if right_limit - rw > top_bar.x + 160.0 {
            right_limit -= rw;
            draw_pill_ui(
                dl,
                Rect::new(right_limit, pill_y + 1.0, rw, pill_h - 2.0),
                ref_lbl,
                rst,
                ui,
            );
            right_limit -= 5.0;
        }
    }

    // Discrete waveshaper mode pills on the right for `Drive` (mirroring `Filter` mode pills in `BodeEq`).
    if dsp.kind == DspPlotKind::Drive {
        let active_mode = dsp
            .params
            .first()
            .map(|p| p.value_label.as_str())
            .or_else(|| dsp.readouts.first().map(String::as_str))
            .unwrap_or("Tape");
        let drive_modes: [(&str, &[&str], u32); 3] = [
            ("3:Fold", &["Fold"], 2),
            ("2:Hard", &["Hard Clip", "HardClip"], 1),
            ("1:Tape", &["Tape"], 0),
        ];
        for (lbl, matchers, mode_idx) in drive_modes {
            let active = matchers.iter().any(|m| active_mode.eq_ignore_ascii_case(m));
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro.clamp(8.5, 10.0);
            st.pad_x = 7.5;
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
            let pw = measure_pill_width_ui(lbl, st, ui);
            if right_limit - pw < top_bar.x + 180.0 {
                break;
            }
            right_limit -= pw;
            let pr = Rect::new(right_limit, pill_y, pw, pill_h);
            draw_pill_ui(dl, pr, lbl, st, ui);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_FILTER_MODE,
                    index: mode_idx,
                },
                HitShape::Rect(pr),
            );
            anchors.record_rect(LENS_HANDLE_FILTER_MODE, mode_idx, pr);
            right_limit -= 5.0;
        }
    }

    if dsp.params.is_empty() {
        let mut lx = top_bar.x;
        for (i, readout) in dsp.readouts.iter().enumerate() {
            let mut st = if i == 0 {
                PillStyle::badge(accent, theme)
            } else {
                PillStyle::subtle(theme)
            };
            st.font_size = ui.font.caption;
            st.pad_x = 8.0;
            st.radius = pill_h * 0.5;
            let pw = measure_pill_width_ui(readout, st, ui);
            if lx + pw > right_limit - 4.0 {
                break;
            }
            draw_pill_ui(dl, Rect::new(lx, pill_y, pw, pill_h), readout, st, ui);
            lx += pw + 5.0;
        }
        return;
    }

    let avail_w = (right_limit - top_bar.x - 4.0).max(80.0);
    let dense = dsp.params.len() >= 8;
    let pill_fz = if dense {
        ui.font.micro.clamp(8.6, 10.2)
    } else {
        ui.font.caption
    };
    let pad_x = if dense { 6.5 } else { 8.0 };
    let gap = 5.0_f32;

    let mut labels_and_widths: Vec<(String, PillStyle, f32)> = Vec::with_capacity(dsp.params.len());
    for p in &dsp.params {
        let short_lbl = compact_dsp_param_label(&p.label);
        let val_compact = if dense {
            p.value_label.replace(" ms", "ms").replace(" Hz", "Hz")
        } else {
            p.value_label.clone()
        };
        let txt = format!("{short_lbl} {val_compact}");
        let mut st = PillStyle::subtle(theme);
        st.font_size = pill_fz;
        st.pad_x = pad_x;
        st.radius = pill_h * 0.5;
        st.fill = if p.selected {
            theme.tint_surface(accent, 0.36)
        } else {
            theme.starfield.card_fill
        };
        st.border = if p.selected {
            theme.focus_ring(accent)
        } else if p.modulated {
            theme.accent.modulation.with_alpha(0.68)
        } else {
            theme.starfield.glass_border.with_alpha(0.52)
        };
        st.border_width = if p.selected { 1.4 } else { 1.0 };
        st.text_color = if p.modulated && !p.selected {
            theme.accent.modulation
        } else if p.selected {
            if theme.is_light() {
                theme.text.primary
            } else {
                theme.accent.warning_key
            }
        } else {
            theme.text.secondary
        };
        st.bold = p.selected || p.modulated;
        let pw = measure_pill_width_ui(&txt, st, ui);
        labels_and_widths.push((txt, st, pw));
    }

    // Expand a contiguous visible window around `sel_idx` so the active parameter pill is always visible.
    let sel_idx = dsp
        .params
        .iter()
        .position(|p| p.selected)
        .unwrap_or(0)
        .min(dsp.params.len() - 1);
    let mut start = sel_idx;
    let mut end = sel_idx + 1;
    let mut used_w = labels_and_widths[sel_idx].2;
    loop {
        let mut grew = false;
        if end < labels_and_widths.len() {
            let need = gap + labels_and_widths[end].2;
            if used_w + need <= avail_w {
                used_w += need;
                end += 1;
                grew = true;
            }
        }
        if start > 0 {
            let need = gap + labels_and_widths[start - 1].2;
            if used_w + need <= avail_w {
                used_w += need;
                start -= 1;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }

    let mut lx = top_bar.x;
    for (idx, (txt, st, pw)) in labels_and_widths
        .into_iter()
        .enumerate()
        .skip(start)
        .take(end - start)
    {
        let p = &dsp.params[idx];
        let pr = Rect::new(lx, pill_y, pw, pill_h);
        draw_pill_ui(dl, pr, &txt, st, ui);
        if p.selected || p.modulated {
            let bar_in = Rect::new(pr.x + 8.0, pr.bottom() - 3.0, (pr.w - 16.0).max(6.0), 1.6);
            let fill_w = (bar_in.w * p.effective_norm.clamp(0.0, 1.0)).max(2.0);
            dl.rounded(
                Rect::new(bar_in.x, bar_in.y, fill_w, bar_in.h),
                if p.modulated {
                    theme.accent.modulation
                } else {
                    accent
                },
                0.8,
            );
        }
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_PARAM_ROW,
                index: idx as u32,
            },
            HitShape::Rect(pr),
        );
        anchors.record_rect(LENS_HANDLE_PARAM_ROW, idx as u32, pr);
        lx += pw + gap;
    }
}

/// Draw a slim vertical stereo output meter inside the right rim of a full-stage DSP panel.
fn draw_dsp_inline_level_strip(
    dl: &mut DisplayList,
    stage_rect: Rect,
    dsp: &DspPlotView,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if !dsp.show_level_meter || stage_rect.w < 160.0 {
        return;
    }
    let mw = 18.0;
    let mx = stage_rect.right() - mw - 10.0;
    let my = stage_rect.y + 12.0;
    let mh = (stage_rect.h - DSP_PLOT_X_GUTTER_H_PX - 20.0).max(40.0);
    StereoMeter::new(dsp.level_norm, dsp.level_hold_norm)
        .orientation(MeterOrientation::Vertical)
        .channel_gap(3.0)
        .draw(dl, Rect::new(mx, my, mw, mh), theme);
    draw_mono_text_ui(
        dl,
        Rect::new(mx - 4.0, my + mh + 3.0, mw + 8.0, 13.0),
        "OUT",
        ui.font.micro.clamp(7.0, 8.6),
        true,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );
}

/// Draw interactive `LENS_HANDLE_2D_POINT` markers + optional selected crosshair & badge inside `plot`,
/// returning `Some(selected_handle_center)` when a handle is explicitly selected.
fn draw_dsp_plot_handles(
    dl: &mut DisplayList,
    plot: Rect,
    dsp: &DspPlotView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> Option<[f32; 2]> {
    let mut selected_focal = None;
    for (idx, h) in dsp.handles.iter().enumerate() {
        let hx = plot.x + plot.w * h.x_norm.clamp(0.0, 1.0);
        let hy = plot.bottom() - plot.h * h.y_norm.clamp(0.0, 1.0);
        let is_sel = h.selected || dsp.handles.len() == 1;
        let hcol = if h.selected {
            theme.accent.edit
        } else {
            accent
        };
        if is_sel {
            if h.selected {
                selected_focal = Some([hx, hy]);
            }
            draw_dashed_line(
                dl,
                [plot.x, hy],
                [plot.right(), hy],
                1.0,
                hcol.with_alpha(0.30),
                4.0,
                5.0,
            );
            draw_dashed_line(
                dl,
                [hx, plot.y],
                [hx, plot.bottom()],
                1.0,
                hcol.with_alpha(0.30),
                4.0,
                5.0,
            );
        }
        let r = if is_sel { 8.0 } else { 6.0 };
        dl.quad(
            Rect::new(hx - r, hy - r, r * 2.0, r * 2.0),
            QuadStyle::solid(hcol)
                .with_radius(r)
                .with_border(theme.text.primary, 1.8)
                .with_emissive(if is_sel { 0.38 } else { 0.18 }),
        );
        if !h.label.is_empty() && (is_sel || dsp.handles.len() <= 5) {
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro.clamp(7.6, 9.2);
            st.pad_x = 6.0;
            st.radius = 8.5;
            st.fill = theme.surface.overlay.with_alpha(0.92);
            st.border = hcol.with_alpha(if is_sel { 0.90 } else { 0.55 });
            st.text_color = if is_sel {
                theme.text.primary
            } else {
                hcol.brighten(0.18)
            };
            st.bold = is_sel;
            let bw = measure_pill_width_ui(&h.label, st, ui);
            let bx = (hx - bw * 0.5).clamp(plot.x + 4.0, (plot.right() - bw - 4.0).max(plot.x));
            let by = if hy - 26.0 >= plot.y + 4.0 {
                hy - 26.0
            } else {
                (hy + 11.0).min(plot.bottom() - 19.0)
            };
            draw_pill_ui(dl, Rect::new(bx, by, bw, 17.0), &h.label, st, ui);
        }
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_2D_POINT,
                index: idx as u32,
            },
            HitShape::Circle {
                center: [hx, hy],
                radius: LENS_HANDLE_HIT_R_PX + 3.0,
            },
        );
        anchors.record_circle(LENS_HANDLE_2D_POINT, idx as u32, [hx, hy], r + 2.0);
    }
    selected_focal
}

/// Draw a compact translucent live scope / contour inset pill inside an open corner of `plot`.
#[allow(clippy::too_many_arguments)]
fn draw_mini_scope_inset_pill(
    dl: &mut DisplayList,
    inset_rect: Rect,
    title: &str,
    live_waveform: &[f32],
    fallback_curve: &[[f32; 2]],
    color: Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if inset_rect.w < 96.0 || inset_rect.h < 34.0 {
        return;
    }
    dl.quad_full(
        inset_rect,
        QuadStyle {
            color_top: theme.surface.overlay.with_alpha(0.88),
            color_bottom: theme.surface.recessed.with_alpha(0.90),
            radius: 8.5,
            border_color: theme.starfield.glass_border.with_alpha(0.62),
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );
    draw_mono_text_ui(
        dl,
        Rect::new(
            inset_rect.x + 8.0,
            inset_rect.y + 3.0,
            inset_rect.w - 16.0,
            12.0,
        ),
        title,
        ui.font.micro.clamp(7.0, 8.4),
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let wave_box = Rect::new(
        inset_rect.x + 6.0,
        inset_rect.y + 16.0,
        (inset_rect.w - 12.0).max(24.0),
        (inset_rect.h - 20.0).max(12.0),
    );
    if !live_waveform.is_empty() {
        Oscilloscope::new(live_waveform, color)
            .stroke_width(1.5)
            .fill_alpha(Some(0.14))
            .framed(false)
            .trigger_lock(true)
            .draw(dl, wave_box, theme);
    } else if fallback_curve.len() >= 2 {
        let mid_y = wave_box.center()[1];
        dl.fill(
            Rect::new(wave_box.x, mid_y, wave_box.w, 1.0),
            theme.grid_line(false),
        );
        let pts: Vec<(f32, f32)> = fallback_curve
            .iter()
            .step_by((fallback_curve.len() / 32).max(1))
            .enumerate()
            .map(|(i, pt)| {
                let u = (i as f32 / 31.0).min(1.0);
                let carrier = (u * TAU * 5.0).sin();
                let env_amp = pt[1].clamp(0.0, 1.0);
                let y = mid_y - carrier * env_amp * (wave_box.h * 0.44);
                (wave_box.x + wave_box.w * pt[0].clamp(0.0, 1.0), y)
            })
            .collect();
        if pts.len() >= 2 {
            dl.polyline(
                &pts,
                1.45,
                color.with_alpha(0.90),
                theme.glow.scope * 0.45,
                None,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_oscilloscope_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let (top_bar, rest) = body.split_top(26.0);
    let footer_h = 16.0;
    let stage_rect = Rect::new(
        rest.x,
        rest.y + 6.0,
        rest.w,
        (rest.h - footer_h - 10.0).max(120.0),
    );
    let footer_rect = Rect::new(rest.x, stage_rect.bottom() + 4.0, rest.w, footer_h);

    draw_dsp_top_param_bar(
        dl,
        top_bar,
        dsp,
        v.audition_active,
        accent,
        anchors,
        ui,
        theme,
    );

    dl.quad(
        stage_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);

    let full_plot = full_stage_dsp_plot_rect(body, false, dsp.show_level_meter);
    let has_contour = v.curve_samples.len() >= 2;
    let (scope_plot, contour_plot) = if has_contour && full_plot.h >= 190.0 {
        let sh = (full_plot.h * 0.56).round();
        let (top_s, bot_s) = full_plot.split_top(sh);
        (
            Rect::new(top_s.x, top_s.y, top_s.w, (top_s.h - 6.0).max(60.0)),
            Some(Rect::new(
                bot_s.x,
                bot_s.y + 8.0,
                bot_s.w,
                (bot_s.h - 8.0).max(56.0),
            )),
        )
    } else {
        (full_plot, None)
    };

    // 1. Primary Full-Stage Trigger-Locked Oscilloscope with calibrated amplitude graticules.
    for (lbl, norm) in [
        ("+1.0", 1.0_f32),
        ("+0.5", 0.75),
        ("0.0", 0.50),
        ("-0.5", 0.25),
        ("-1.0", 0.0),
    ] {
        let gy = scope_plot.bottom() - scope_plot.h * norm;
        let is_zero = (norm - 0.50).abs() < 0.01;
        dl.fill(
            Rect::new(scope_plot.x, gy, scope_plot.w, 1.0),
            if is_zero {
                theme.border.grid_bar.with_alpha(0.70)
            } else {
                theme.border.grid_step.with_alpha(0.50)
            },
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                stage_rect.x + 4.0,
                gy - 6.0,
                DSP_PLOT_Y_GUTTER_W_PX - 8.0,
                12.0,
            ),
            lbl,
            ui.font.micro.clamp(7.4, 9.0),
            is_zero,
            if is_zero {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            ui,
        );
    }
    for col_idx in 0..=8 {
        let gx = scope_plot.x + scope_plot.w * (col_idx as f32 / 8.0);
        dl.fill(
            Rect::new(gx, scope_plot.y, 1.0, scope_plot.h),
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
        ui.font.micro.clamp(7.5, 9.2),
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );

    // 2. Synchronized Full-Width Cycle / Spectral Contour strip (`Vco` cycle or `Noise` HP/LP contour).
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
                let gx = cp.x + cp.w * u;
                dl.fill(
                    Rect::new(gx, cp.y, 1.0, cp.h),
                    theme.border.grid_step.with_alpha(0.45),
                );
                draw_mono_text_ui(
                    dl,
                    Rect::new(gx - 22.0, cp.bottom() + 4.0, 44.0, 14.0),
                    lbl,
                    ui.font.micro.clamp(7.4, 9.0),
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                    ui,
                );
            }
        } else {
            for (u, lbl) in [
                (0.0_f32, "0°"),
                (0.25, "180°"),
                (0.50, "360°"),
                (0.75, "540°"),
                (1.0, "720°"),
            ] {
                let gx = cp.x + cp.w * u;
                dl.fill(
                    Rect::new(gx, cp.y, 1.0, cp.h),
                    theme.border.grid_step.with_alpha(0.45),
                );
                draw_mono_text_ui(
                    dl,
                    Rect::new(gx - 20.0, cp.bottom() + 4.0, 40.0, 14.0),
                    lbl,
                    ui.font.micro.clamp(7.4, 9.0),
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                    ui,
                );
            }
        }

        draw_mono_text_ui(
            dl,
            Rect::new(
                stage_rect.x + 4.0,
                cp.center()[1] - 6.0,
                DSP_PLOT_Y_GUTTER_W_PX - 8.0,
                12.0,
            ),
            if dsp.kind == DspPlotKind::Noise {
                "dB"
            } else {
                "CYCLE"
            },
            ui.font.micro.clamp(7.2, 8.6),
            true,
            theme.text.muted,
            TextAlign::Right,
            ui,
        );

        dl.with_clip(cp, |dl| {
            if dsp.reference_samples.len() >= 2 {
                let ref_pts = build_curve_pts(cp, &dsp.reference_samples);
                if ref_pts.len() >= 2 {
                    dl.polyline(
                        &ref_pts,
                        1.8,
                        theme.dimmed(theme.accent.modulation, 0.58),
                        theme.glow.override_bar * 0.35,
                        None,
                    );
                }
            }
            let pts = build_curve_pts(cp, &v.curve_samples);
            if pts.len() >= 2 {
                dl.polyline(
                    &pts,
                    2.5,
                    accent,
                    theme.glow.scope * 0.85,
                    Some((
                        if dsp.kind == DspPlotKind::Noise {
                            cp.bottom()
                        } else {
                            cp.center()[1]
                        },
                        0.20,
                    )),
                );
            }
            if let Some(sel_pt) = draw_dsp_plot_handles(dl, cp, dsp, accent, anchors, ui, theme) {
                focal = sel_pt;
            }
        });
    } else {
        draw_mono_text_ui(
            dl,
            Rect::new(full_plot.x, full_plot.bottom() + 4.0, full_plot.w, 14.0),
            &dsp.x_axis_label,
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    draw_mono_text_ui(
        dl,
        footer_rect,
        if dsp.handles.is_empty() {
            "Click / Drag Top Parameter Pills · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
        } else {
            "Drag Spectral Handles · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
        },
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    focal
}

#[allow(clippy::too_many_arguments)]
fn draw_transfer_gr_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let (top_bar, rest) = body.split_top(26.0);
    let footer_h = 16.0;
    let stage_outer = Rect::new(
        rest.x,
        rest.y + 6.0,
        rest.w,
        (rest.h - footer_h - 10.0).max(120.0),
    );
    let footer_rect = Rect::new(rest.x, stage_outer.bottom() + 4.0, rest.w, footer_h);

    draw_dsp_top_param_bar(
        dl,
        top_bar,
        dsp,
        v.audition_active,
        accent,
        anchors,
        ui,
        theme,
    );

    let has_gr = dsp.show_gr_meter;
    let stage_w = if has_gr {
        (stage_outer.w - DSP_GR_STRIP_W_PX - DSP_GR_STRIP_GAP_PX).max(160.0)
    } else {
        stage_outer.w
    };
    let stage_rect = Rect::new(stage_outer.x, stage_outer.y, stage_w, stage_outer.h);
    dl.quad(
        stage_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    if !has_gr {
        draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);
    }

    let plot = full_stage_dsp_plot_rect(body, has_gr, !has_gr && dsp.show_level_meter);

    // Calibrated 1:1 Transfer X & Y gridlines.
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

    for &(lbl, norm) in y_ticks {
        let gy = plot.bottom() - plot.h * norm;
        let is_zero = lbl == "0dB" || lbl == "0.0";
        dl.fill(
            Rect::new(plot.x, gy, plot.w, 1.0),
            if is_zero {
                theme.border.grid_bar.with_alpha(0.68)
            } else {
                theme.border.grid_step.with_alpha(0.52)
            },
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                stage_rect.x + 4.0,
                gy - 6.0,
                DSP_PLOT_Y_GUTTER_W_PX - 8.0,
                12.0,
            ),
            lbl,
            ui.font.micro.clamp(7.4, 9.0),
            is_zero,
            if is_zero {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            ui,
        );
    }
    for &(lbl, norm) in x_ticks {
        let gx = plot.x + plot.w * norm;
        let is_zero = lbl == "0dB" || lbl == "0.0";
        dl.fill(
            Rect::new(gx, plot.y, 1.0, plot.h),
            if is_zero {
                theme.border.grid_bar.with_alpha(0.62)
            } else {
                theme.border.grid_step.with_alpha(0.48)
            },
        );
        draw_mono_text_ui(
            dl,
            Rect::new(gx - 22.0, plot.bottom() + 4.0, 44.0, 14.0),
            lbl,
            ui.font.micro.clamp(7.4, 9.0),
            is_zero,
            if is_zero {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Center,
            ui,
        );
    }

    let mut focal = plot.center();
    dl.with_clip(plot, |dl| {
        // Crisp 1:1 unity reference diagonal.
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
        let pts = build_curve_pts(plot, &v.curve_samples);
        if pts.len() >= 2 {
            dl.polyline(&pts, 2.8, accent, theme.glow.scope, Some((fill_base, 0.22)));
        }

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
                &[],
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
    dl.with_clip(stage_rect, |dl| {
        if let Some(sel_pt) = draw_dsp_plot_handles(dl, plot, dsp, accent, anchors, ui, theme) {
            focal = sel_pt;
        }
    });

    // Dedicated slim calibrated Gain Reduction meter strip (`Compressor` / `Limiter`).
    if has_gr {
        let gr_panel = Rect::new(
            stage_rect.right() + DSP_GR_STRIP_GAP_PX,
            stage_outer.y,
            DSP_GR_STRIP_W_PX,
            stage_outer.h,
        );
        dl.quad(
            gr_panel,
            QuadStyle::solid(theme.starfield.hero_plot_bg)
                .with_radius(10.0)
                .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
        );
        let gi = gr_panel.inset(10.0, 10.0);
        draw_mono_text_ui(
            dl,
            Rect::new(gi.x, gi.y, gi.w, 14.0),
            "GAIN RED.",
            ui.font.micro,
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
                ui.font.micro.clamp(7.2, 8.8),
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
            ui.font.micro.clamp(7.2, 8.6),
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    draw_mono_text_ui(
        dl,
        footer_rect,
        if dsp.handles.is_empty() {
            "1:1 Waveshaper Transfer · Click/Drag Top Pills · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        } else {
            "Drag Knee / Ceiling Handle · h/l Param · k/j Sculpt · f Flash · e Sculpt"
        },
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    focal
}

#[allow(clippy::too_many_arguments)]
fn draw_space_tap_modal_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &DspLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let dsp = &v.plot;
    let (top_bar, rest) = body.split_top(26.0);
    let footer_h = 16.0;
    let stage_rect = Rect::new(
        rest.x,
        rest.y + 6.0,
        rest.w,
        (rest.h - footer_h - 10.0).max(120.0),
    );
    let footer_rect = Rect::new(rest.x, stage_rect.bottom() + 4.0, rest.w, footer_h);

    draw_dsp_top_param_bar(
        dl,
        top_bar,
        dsp,
        v.audition_active,
        accent,
        anchors,
        ui,
        theme,
    );

    dl.quad(
        stage_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);

    let plot = full_stage_dsp_plot_rect(body, false, dsp.show_level_meter);

    // Calibrated Y-axis gridlines tailored to Delay / Reverb / Chorus / 32-Mode Resonator.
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
    for &(lbl, norm) in y_ticks {
        let gy = plot.bottom() - plot.h * norm;
        let is_ref = lbl == "0%" || lbl == "0dB" || lbl == "100%";
        dl.fill(
            Rect::new(plot.x, gy, plot.w, 1.0),
            if lbl == "0%" {
                theme.border.grid_bar.with_alpha(0.68)
            } else {
                theme.border.grid_step.with_alpha(0.50)
            },
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                stage_rect.x + 4.0,
                gy - 6.0,
                DSP_PLOT_Y_GUTTER_W_PX - 8.0,
                12.0,
            ),
            lbl,
            ui.font.micro.clamp(7.4, 9.0),
            is_ref,
            if is_ref {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            ui,
        );
    }

    // Calibrated X-axis gridlines (`20 Hz .. 20 kHz` log for Resonator, time/cycle grid otherwise).
    if dsp.kind == DspPlotKind::Resonator {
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
            draw_mono_text_ui(
                dl,
                Rect::new(gx - 22.0, plot.bottom() + 4.0, 44.0, 14.0),
                lbl,
                ui.font.micro.clamp(7.4, 9.0),
                false,
                theme.text.muted,
                TextAlign::Center,
                ui,
            );
        }
    } else {
        for i in 0..=8 {
            let gx = plot.x + plot.w * (i as f32 / 8.0);
            dl.fill(
                Rect::new(gx, plot.y, 1.0, plot.h),
                theme.border.grid_step.with_alpha(0.45),
            );
        }
        draw_mono_text_ui(
            dl,
            Rect::new(plot.x, plot.bottom() + 4.0, plot.w, 14.0),
            &dsp.x_axis_label,
            ui.font.micro.clamp(7.4, 9.0),
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    let mut focal = plot.center();
    dl.with_clip(plot, |dl| {
        // Reverb pre-delay corridor wash; Delay discrete stereo echo tap stems; Resonator modal stems.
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

        if dsp.reference_samples.len() >= 2 {
            let ref_pts = build_curve_pts(plot, &dsp.reference_samples);
            if ref_pts.len() >= 2 {
                dl.polyline(
                    &ref_pts,
                    2.0,
                    theme.dimmed(theme.accent.modulation, 0.72),
                    theme.glow.override_bar * 0.40,
                    None,
                );
            }
        }

        let fill_base = if dsp.kind == DspPlotKind::Chorus {
            plot.center()[1]
        } else {
            plot.bottom()
        };
        let pts = build_curve_pts(plot, &v.curve_samples);
        if pts.len() >= 2 {
            dl.polyline(&pts, 2.7, accent, theme.glow.scope, Some((fill_base, 0.22)));
        }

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
                &[],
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
    dl.with_clip(stage_rect, |dl| {
        if let Some(sel_pt) = draw_dsp_plot_handles(dl, plot, dsp, accent, anchors, ui, theme) {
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
    draw_mono_text_ui(
        dl,
        footer_rect,
        footer_hint,
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    focal
}

fn draw_param_rack(
    dl: &mut DisplayList,
    rect: Rect,
    params: &[DspParamRowView],
    accent: Color,
    anchors: &mut LensAnchorRegistry,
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
        anchors.record_rect(LENS_HANDLE_PARAM_ROW, idx as u32, rr);
    }
}

// =============================================================================
// 6. AdsrCurve Lens (`Env`, `Curve`, `Lfo`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_adsr_curve_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &AdsrCurveLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let (top_bar, rest) = body.split_top(26.0);
    let footer_h = 16.0;
    let stage_rect = Rect::new(
        rest.x,
        rest.y + 6.0,
        rest.w,
        (rest.h - footer_h - 10.0).max(120.0),
    );
    let footer_rect = Rect::new(rest.x, stage_rect.bottom() + 4.0, rest.w, footer_h);

    if let Some(dsp) = &v.dsp {
        draw_dsp_top_param_bar(dl, top_bar, dsp, false, accent, anchors, ui, theme);

        dl.quad(
            stage_rect,
            QuadStyle::solid(theme.starfield.hero_plot_bg)
                .with_radius(10.0)
                .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
        );
        draw_dsp_inline_level_strip(dl, stage_rect, dsp, ui, theme);

        let plot = full_stage_dsp_plot_rect(body, false, dsp.show_level_meter);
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
        for &(lbl, norm) in y_ticks {
            let gy = plot.bottom() - plot.h * norm;
            let is_ref = lbl == "0.0" || lbl == "0%" || lbl == "100%";
            dl.fill(
                Rect::new(plot.x, gy, plot.w, 1.0),
                if lbl == "0.0" {
                    theme.border.grid_bar.with_alpha(0.68)
                } else {
                    theme.border.grid_step.with_alpha(0.50)
                },
            );
            draw_mono_text_ui(
                dl,
                Rect::new(
                    stage_rect.x + 4.0,
                    gy - 6.0,
                    DSP_PLOT_Y_GUTTER_W_PX - 8.0,
                    12.0,
                ),
                lbl,
                ui.font.micro.clamp(7.4, 9.0),
                is_ref,
                if is_ref {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
                ui,
            );
        }

        if dsp.kind == DspPlotKind::Lfo {
            for (u, lbl) in [
                (0.0_f32, "0°"),
                (0.25, "180°"),
                (0.50, "360°"),
                (0.75, "540°"),
                (1.0, "720°"),
            ] {
                let gx = plot.x + plot.w * u;
                dl.fill(
                    Rect::new(gx, plot.y, 1.0, plot.h),
                    theme.border.grid_step.with_alpha(0.48),
                );
                draw_mono_text_ui(
                    dl,
                    Rect::new(gx - 20.0, plot.bottom() + 4.0, 40.0, 14.0),
                    lbl,
                    ui.font.micro.clamp(7.4, 9.0),
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                    ui,
                );
            }
        } else {
            for col_idx in 0..=8 {
                let gx = plot.x + plot.w * (col_idx as f32 / 8.0);
                dl.fill(
                    Rect::new(gx, plot.y, 1.0, plot.h),
                    theme.border.grid_step.with_alpha(0.45),
                );
            }
            draw_mono_text_ui(
                dl,
                Rect::new(plot.x, plot.bottom() + 4.0, plot.w, 14.0),
                &dsp.x_axis_label,
                ui.font.micro.clamp(7.4, 9.0),
                false,
                theme.text.muted,
                TextAlign::Center,
                ui,
            );
        }

        let mut focal = plot.center();
        dl.with_clip(plot, |dl| {
            // Envelope stage boundary guides (`ATK`, `DEC/SUS`, `REL`) along the ADSR contour.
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
                        ui.font.micro.clamp(7.0, 8.4),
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
            let pts = build_curve_pts(plot, &v.curve_samples);
            if pts.len() >= 2 {
                dl.polyline(&pts, 2.8, accent, theme.glow.scope, Some((fill_base, 0.24)));
            }

            // Sleek upper-right mini dry voice / modulation scope inset pill!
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
            draw_mini_scope_inset_pill(
                dl,
                inset,
                inset_title,
                &[],
                &v.curve_samples,
                accent,
                ui,
                theme,
            );
        });
        dl.with_clip(stage_rect, |dl| {
            if let Some(sel_pt) = draw_dsp_plot_handles(dl, plot, dsp, accent, anchors, ui, theme) {
                focal = sel_pt;
            }
        });

        draw_mono_text_ui(
            dl,
            footer_rect,
            if dsp.kind == DspPlotKind::Env {
                "Drag Attack / Sustain Stage Handles · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
            } else {
                "Click / Drag Top Parameter Pills · h/l Select Param · k/j Sculpt · f Flash · e Sculpt"
            },
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );

        return focal;
    }

    // Full-Stage Breakpoint Curve Contour (`NodeBody::Curve`) — top metadata + breakpoint pills + full-width stage.
    let pill_h = 22.0;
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

    // Compact interactive breakpoint selector pills across remaining top bar width.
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
            st.font_size = ui.font.micro.clamp(8.4, 9.8);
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
                    kind: LENS_HANDLE_2D_POINT,
                    index: pt.index as u32,
                },
                HitShape::Rect(pr),
            );
            lx += pw + 5.0;
        }
    }

    dl.quad(
        stage_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(10.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
    let plot = full_stage_dsp_plot_rect(body, false, false);
    let is_bipolar_curve = v
        .domain_label
        .as_deref()
        .is_some_and(|d| d.starts_with('-'));
    let y_ticks: &[(&str, f32)] = if is_bipolar_curve {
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
    for &(lbl, norm) in y_ticks {
        let gy = plot.bottom() - plot.h * norm;
        let is_zero = lbl == "0.0" || lbl == "0.00" || lbl == "1.00";
        dl.fill(
            Rect::new(plot.x, gy, plot.w, 1.0),
            if lbl == "0.0" {
                theme.border.grid_bar.with_alpha(0.68)
            } else {
                theme.border.grid_step.with_alpha(0.50)
            },
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                stage_rect.x + 4.0,
                gy - 6.0,
                DSP_PLOT_Y_GUTTER_W_PX - 8.0,
                12.0,
            ),
            lbl,
            ui.font.micro.clamp(7.4, 9.0),
            is_zero,
            if is_zero {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            ui,
        );
    }

    let max_step = v
        .points
        .iter()
        .map(|p| p.step_pos)
        .fold(16.0_f32, f32::max)
        .max(1.0);
    for col_idx in 0..=8 {
        let frac = col_idx as f32 / 8.0;
        let gx = plot.x + plot.w * frac;
        dl.fill(
            Rect::new(gx, plot.y, 1.0, plot.h),
            if col_idx % 2 == 0 {
                theme.border.grid_bar.with_alpha(0.55)
            } else {
                theme.border.grid_step.with_alpha(0.45)
            },
        );
        if col_idx % 2 == 0 {
            draw_mono_text_ui(
                dl,
                Rect::new(gx - 22.0, plot.bottom() + 4.0, 44.0, 14.0),
                &format!("{:.0}st", max_step * frac),
                ui.font.micro.clamp(7.4, 9.0),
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
        let pts = build_curve_pts(plot, &v.curve_samples);
        if pts.len() >= 2 {
            dl.polyline(&pts, 2.8, accent, theme.glow.scope, Some((fill_base, 0.24)));
        }
    });
    dl.with_clip(stage_rect, |dl| {
        for (idx, pt) in v.points.iter().enumerate() {
            let xn = (pt.step_pos / max_step).clamp(0.0, 1.0);
            let yn = pt.value.clamp(0.0, 1.0);
            let hx = plot.x + plot.w * xn;
            let hy = plot.bottom() - plot.h * yn;
            let hcol = if pt.selected {
                theme.accent.edit
            } else {
                accent
            };
            if pt.selected {
                focal = [hx, hy];
                draw_dashed_line(
                    dl,
                    [plot.x, hy],
                    [plot.right(), hy],
                    1.0,
                    hcol.with_alpha(0.30),
                    4.0,
                    5.0,
                );
                draw_dashed_line(
                    dl,
                    [hx, plot.y],
                    [hx, plot.bottom()],
                    1.0,
                    hcol.with_alpha(0.30),
                    4.0,
                    5.0,
                );
            }
            let r = if pt.selected { 8.2 } else { 6.2 };
            dl.quad(
                Rect::new(hx - r, hy - r, r * 2.0, r * 2.0),
                QuadStyle::solid(hcol)
                    .with_radius(r)
                    .with_border(theme.text.primary, 1.8)
                    .with_emissive(if pt.selected { 0.40 } else { 0.18 }),
            );
            let lbl = format!("#{} · {}", pt.index + 1, shape_label(pt.shape));
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro.clamp(7.5, 9.0);
            st.pad_x = 5.5;
            st.radius = 8.0;
            st.fill = theme.surface.overlay.with_alpha(0.92);
            st.border = hcol.with_alpha(if pt.selected { 0.92 } else { 0.52 });
            st.text_color = if pt.selected {
                theme.text.primary
            } else {
                theme.text.secondary
            };
            st.bold = pt.selected;
            let bw = measure_pill_width_ui(&lbl, st, ui);
            let bx = (hx - bw * 0.5).clamp(plot.x + 4.0, (plot.right() - bw - 4.0).max(plot.x));
            let by = if hy - 25.0 >= plot.y + 4.0 {
                hy - 25.0
            } else {
                (hy + 11.0).min(plot.bottom() - 19.0)
            };
            draw_pill_ui(dl, Rect::new(bx, by, bw, 17.0), &lbl, st, ui);
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_2D_POINT,
                    index: idx as u32,
                },
                HitShape::Circle {
                    center: [hx, hy],
                    radius: LENS_HANDLE_HIT_R_PX + 3.0,
                },
            );
            anchors.record_circle(LENS_HANDLE_2D_POINT, idx as u32, [hx, hy], r + 2.0);
        }
    });

    draw_mono_text_ui(
        dl,
        footer_rect,
        "Drag Breakpoints (X = Step, Y = Value) · h/l Select · k/j Value · Space Shape · Enter Add · x Delete · f Flash · e Sculpt",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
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

// =============================================================================
// 10. TransformDiff Lens (`Transform`)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_transform_diff_lens(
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
        draw_mono_text_ui(
            dl,
            Rect::new(li.x, list_y, li.w, list_h),
            "Connect an upstream Notes generator to preview live event diffs",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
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

    // Right transform parameter rack.
    draw_param_rack(dl, right_rect, &v.params, accent, anchors, theme);

    left_rect.center()
}

// =============================================================================
// 11. SoundstageMacro Lens (`Bus` Master vs Group/Return, `Macro`, `Split`)
// =============================================================================

/// Named SPOT geometry fractions & radii for the Spatial Soundstage & Signal Confluence Lenses.
const MASTER_STAGE_W_FRAC: f32 = 0.655;
const MASTER_CONFLUENCE_CORRIDOR_FRAC: f32 = 0.21;
const MASTER_CONFLUENCE_CORRIDOR_MIN_W: f32 = 114.0;
const MASTER_CONFLUENCE_CORRIDOR_MAX_W: f32 = 162.0;
const MEDALLION_CORE_BASE_R_PX: f32 = 15.0;
const MEDALLION_CORE_SEL_R_PX: f32 = 17.0;
const MEDALLION_MIN_SEP_PX: f32 = 58.0;
const MASTER_FADER_CAP_W_PX: f32 = 26.0;
const MASTER_FADER_CAP_H_PX: f32 = 12.0;
const DIAL_ARC_START_RAD: f32 = PI * 0.75;
const DIAL_ARC_SWEEP_RAD: f32 = PI * 1.50;
const DIAL_ARC_SEGMENTS: usize = 28;
const BEZIER_STREAM_SEGMENTS: usize = 24;

/// Named SPOT geometry fractions for the Expanded Bus Confluence Sub-Graph (`Group` / `Return`).
const BUS_WEST_W_FRAC: f32 = 0.34;
const BUS_CENTER_W_FRAC: f32 = 0.36;
const BUS_MULTI_COL_FEEDER_THRESHOLD: usize = 6;

struct BusLensParams<'a> {
    node_id: NodeId,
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
    aux_send_arcs: &'a [MasterAuxSendArcView],
    bus_feeder_counts: &'a BTreeMap<NodeId, usize>,
}

#[allow(clippy::too_many_arguments)]
fn draw_soundstage_macro_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &SoundstageMacroLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    match v {
        SoundstageMacroLensView::Bus {
            node_id,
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
            aux_send_arcs,
            bus_feeder_counts,
        } => {
            let p = BusLensParams {
                node_id: *node_id,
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
                aux_send_arcs,
                bus_feeder_counts,
            };
            if *role == BusRole::Master {
                draw_master_soundstage_console(dl, body, &p, anchors, ui, theme)
            } else {
                draw_bus_confluence_strip(dl, body, &p, accent, anchors, ui, theme)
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
            anchors,
            ui,
            theme,
        ),
        SoundstageMacroLensView::Split { zones, .. } => {
            draw_split_zone_matrix(dl, body, zones, accent, anchors, ui, theme)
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

/// Draw a glowing cubic Bezier audio confluence stream from `p0` to `p1` (dashed when `muted`).
#[allow(clippy::too_many_arguments)]
fn draw_confluence_bezier_stream(
    dl: &mut DisplayList,
    p0: [f32; 2],
    c0: [f32; 2],
    c1: [f32; 2],
    p1: [f32; 2],
    color: Color,
    energy: f32,
    selected: bool,
    muted: bool,
) {
    let mut pts = Vec::with_capacity(BEZIER_STREAM_SEGMENTS + 1);
    for i in 0..=BEZIER_STREAM_SEGMENTS {
        let t = i as f32 / BEZIER_STREAM_SEGMENTS as f32;
        pts.push(eval_cubic_bezier(p0, c0, c1, p1, t));
    }
    if muted {
        for seg in pts.windows(2).step_by(2) {
            dl.polyline(&[seg[0], seg[1]], 1.2, color.with_alpha(0.30), 0.0, None);
        }
        return;
    }
    let e = energy.clamp(0.0, 1.0);
    dl.polyline(
        &pts,
        if selected { 6.0 } else { 4.6 },
        color.with_alpha(if selected { 0.24 } else { 0.10 + e * 0.12 }),
        0.0,
        None,
    );
    dl.polyline(
        &pts,
        if selected { 2.4 } else { 1.55 + e * 0.45 },
        color.with_alpha(if selected { 0.96 } else { 0.58 + e * 0.28 }),
        if selected { 0.34 } else { 0.10 + e * 0.16 },
        None,
    );
}

/// Draw a curved equal-arc-length dashed quadratic Bezier filament (Aux FX Send arcs).
fn draw_dashed_quad_filament(
    dl: &mut DisplayList,
    p0: [f32; 2],
    ctrl: [f32; 2],
    p2: [f32; 2],
    color: Color,
    selected: bool,
    muted: bool,
) {
    const STEPS: usize = 22;
    let mut pts: Vec<[f32; 2]> = Vec::with_capacity(STEPS + 1);
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        pts.push([
            u * u * p0[0] + 2.0 * u * t * ctrl[0] + t * t * p2[0],
            u * u * p0[1] + 2.0 * u * t * ctrl[1] + t * t * p2[1],
        ]);
    }
    if !muted {
        let under: Vec<(f32, f32)> = pts.iter().map(|&[x, y]| (x, y)).collect();
        dl.polyline(
            &under,
            if selected { 4.6 } else { 3.4 },
            color.with_alpha(if selected { 0.20 } else { 0.11 }),
            0.0,
            None,
        );
    }
    let dash_px = 5.5_f32;
    let gap_px = 4.5_f32;
    let period = dash_px + gap_px;
    let mut acc = 0.0_f32;
    let alpha = if muted {
        0.30
    } else if selected {
        0.95
    } else {
        0.78
    };
    let width = if selected { 1.85 } else { 1.4 };
    for seg in pts.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let slen = dx.hypot(dy);
        if slen <= 1e-3 {
            continue;
        }
        let ux = dx / slen;
        let uy = dy / slen;
        let mut cur = 0.0_f32;
        while cur < slen {
            let phase = (acc + cur) % period;
            if phase < dash_px {
                let take = (dash_px - phase).min(slen - cur);
                dl.polyline(
                    &[
                        (a[0] + ux * cur, a[1] + uy * cur),
                        (a[0] + ux * (cur + take), a[1] + uy * (cur + take)),
                    ],
                    width,
                    color.with_alpha(alpha),
                    if selected && !muted { 0.20 } else { 0.0 },
                    None,
                );
                cur += take;
            } else {
                cur += (period - phase).min(slen - cur);
            }
        }
        acc += slen;
    }
}

/// Resolve studio meter arc color for normalized level `norm` (`0..=1`).
#[inline]
fn meter_arc_color(norm: f32, hot: bool, clipped: bool, theme: &Theme) -> Color {
    if clipped {
        theme.meter.clip
    } else if hot || norm > CHANNEL_GAIN_UNITY_NORM + 0.04 {
        theme.meter.hot
    } else if norm > CHANNEL_GAIN_UNITY_NORM - 0.10 {
        theme.meter.high
    } else if norm > 0.35 {
        theme.meter.mid
    } else {
        theme.meter.low
    }
}

/// Draw concentric `270°` L/R Peak+RMS+Hold arc-meters wrapping a Stereo Mix Medallion perimeter.
#[allow(clippy::too_many_arguments)]
fn draw_concentric_lr_arc_meters(
    dl: &mut DisplayList,
    center: [f32; 2],
    core_r: f32,
    peak_lr: [f32; 2],
    hold_lr: [f32; 2],
    hot: bool,
    clipped: bool,
    muted: bool,
    theme: &Theme,
) {
    let [cx, cy] = center;
    for (ch, (pk_raw, hold_raw)) in [(peak_lr[0], hold_lr[0]), (peak_lr[1], hold_lr[1])]
        .into_iter()
        .enumerate()
    {
        let r = core_r + 3.2 + ch as f32 * 3.1;
        let bg_pts: Vec<(f32, f32)> = (0..=DIAL_ARC_SEGMENTS)
            .map(|i| {
                let a =
                    DIAL_ARC_START_RAD + DIAL_ARC_SWEEP_RAD * (i as f32 / DIAL_ARC_SEGMENTS as f32);
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        dl.polyline(
            &bg_pts,
            2.2,
            theme.meter.track_bg.with_alpha(0.90),
            0.0,
            None,
        );

        if muted {
            continue;
        }
        let pk = pk_raw.clamp(0.0, 1.0);
        let rms = (pk * 0.76).clamp(0.0, 1.0);
        if pk > 0.015 {
            let steps =
                ((pk * DIAL_ARC_SEGMENTS as f32).ceil() as usize).clamp(2, DIAL_ARC_SEGMENTS);
            let fg_pts: Vec<(f32, f32)> = (0..=steps)
                .map(|i| {
                    let a =
                        DIAL_ARC_START_RAD + DIAL_ARC_SWEEP_RAD * pk * (i as f32 / steps as f32);
                    (cx + r * a.cos(), cy + r * a.sin())
                })
                .collect();
            let col = meter_arc_color(pk, hot, clipped, theme);
            dl.polyline(&fg_pts, 2.2, col.with_alpha(0.88), 0.14, None);
        }
        if rms > 0.03 {
            let r_steps =
                ((rms * DIAL_ARC_SEGMENTS as f32).ceil() as usize).clamp(2, DIAL_ARC_SEGMENTS);
            let rms_pts: Vec<(f32, f32)> = (0..=r_steps)
                .map(|i| {
                    let a =
                        DIAL_ARC_START_RAD + DIAL_ARC_SWEEP_RAD * rms * (i as f32 / r_steps as f32);
                    (cx + r * a.cos(), cy + r * a.sin())
                })
                .collect();
            dl.polyline(
                &rms_pts,
                1.1,
                theme.text.primary.with_alpha(0.32),
                0.0,
                None,
            );
        }
        let hold = hold_raw.clamp(0.0, 1.0);
        if hold > 0.03 {
            let ha = DIAL_ARC_START_RAD + DIAL_ARC_SWEEP_RAD * hold;
            dl.polyline(
                &[
                    (cx + (r - 1.3) * ha.cos(), cy + (r - 1.3) * ha.sin()),
                    (cx + (r + 1.3) * ha.cos(), cy + (r + 1.3) * ha.sin()),
                ],
                1.5,
                theme.meter.hold_tick.with_alpha(0.90),
                0.0,
                None,
            );
        }
    }
}

/// Render a Living Stereo Mix Medallion (`QuadStyle::radial_glow` aura + curved Width wings +
/// concentric `270°` L/R Peak/RMS arc-meters + 2-stop glass core + center tag + `M`/`S` badge glow).
#[allow(clippy::too_many_arguments)]
fn draw_living_stereo_medallion(
    dl: &mut DisplayList,
    center: [f32; 2],
    core_r: f32,
    width_ratio: f32,
    max_wing_rx: f32,
    accent: Color,
    center_tag: &str,
    muted: bool,
    solo: bool,
    selected: bool,
    peak_lr: [f32; 2],
    hold_lr: [f32; 2],
    hot: bool,
    clipped: bool,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let [ox, oy] = center;
    let col = if muted { theme.badges.bypass } else { accent };
    let peak = peak_lr[0].max(peak_lr[1]).clamp(0.0, 1.0);
    let outer_arc_r = core_r + 7.5;

    // 1. Smooth optical `QuadStyle::radial_glow` aura scaled by live stereo peak energy.
    let aura_r = outer_arc_r + 10.0 + peak * 18.0;
    dl.quad(
        Rect::new(ox - aura_r, oy - aura_r, aura_r * 2.0, aura_r * 2.0),
        QuadStyle::radial_glow(
            col.with_alpha(if muted {
                0.06
            } else if selected {
                0.30 + peak * 0.14
            } else {
                0.16 + peak * 0.12
            }),
            aura_r,
            if selected && !muted { 0.12 } else { 0.0 },
        ),
    );

    // 2. Curved Stereo Width wings (`0..200%`) flanking the concentric arc-meters.
    let wing_rx = (outer_arc_r + 5.0 + width_ratio.clamp(0.0, 2.0) * 19.0).min(max_wing_rx);
    let wing_ry = (outer_arc_r + 2.0 + width_ratio.clamp(0.0, 2.0) * 5.5).min(34.0);
    draw_stereo_width_wings(
        dl,
        ox,
        oy,
        wing_rx,
        wing_ry,
        col.with_alpha(if selected { 0.88 } else { 0.52 }),
        if selected { 1.85 } else { 1.3 },
        if selected && !muted { 0.22 } else { 0.0 },
    );

    // 3. Concentric `270°` L/R Peak+RMS+Hold arc-meters wrapping the medallion perimeter!
    draw_concentric_lr_arc_meters(
        dl, center, core_r, peak_lr, hold_lr, hot, clipped, muted, theme,
    );

    // 4. Focus / Solo outer ring highlight.
    if selected || solo {
        let ring_r = outer_arc_r + 2.2;
        dl.quad(
            Rect::new(ox - ring_r, oy - ring_r, ring_r * 2.0, ring_r * 2.0),
            QuadStyle::solid(Color::TRANSPARENT)
                .with_radius(ring_r)
                .with_border(
                    if solo {
                        theme.accent.warning_key
                    } else {
                        theme.focus_ring(col)
                    },
                    if selected { 1.6 } else { 1.3 },
                ),
        );
    }

    // 5. 2-stop glass medallion core + feeder count / role tag.
    let top_fill = if selected {
        theme.tint_surface(col, 0.42)
    } else {
        theme.starfield.moon_fill_top.mix(col, 0.22)
    };
    let bot_fill = theme.starfield.moon_fill_bottom;
    dl.quad_full(
        Rect::new(ox - core_r, oy - core_r, core_r * 2.0, core_r * 2.0),
        QuadStyle {
            color_top: top_fill,
            color_bottom: bot_fill,
            radius: core_r,
            border_color: if selected {
                theme.text.primary
            } else {
                col.with_alpha(0.82)
            },
            border_width: if selected { 1.6 } else { 1.2 },
            emissive: if muted {
                0.0
            } else if selected {
                0.28
            } else {
                0.12
            },
            hatch_period: 0.0,
        },
    );
    draw_mono_text_ui(
        dl,
        Rect::new(ox - core_r + 2.0, oy - 7.0, (core_r - 2.0) * 2.0, 14.0),
        center_tag,
        ui.font.micro.clamp(7.4, 8.8),
        true,
        if muted {
            theme.text.muted
        } else if selected {
            theme.text.primary
        } else {
            col.brighten(0.22)
        },
        TextAlign::Center,
        ui,
    );

    // 6. `M` / `S` micro-badges perched cleanly in the open `90°` bottom notch of the arc-meters!
    let ms_w = 12.0;
    let ms_h = 11.0;
    let notch_y = oy + core_r + 0.5;
    for (slot, (ch, active, bcol)) in [
        ("M", muted, theme.accent.alert),
        ("S", solo, theme.accent.warning_key),
    ]
    .into_iter()
    .enumerate()
    {
        let bx = if slot == 0 { ox - ms_w - 1.0 } else { ox + 1.0 };
        let br = Rect::new(bx, notch_y, ms_w, ms_h);
        if active {
            dl.quad(
                Rect::new(bx - 4.0, notch_y - 4.0, ms_w + 8.0, ms_h + 8.0),
                QuadStyle::radial_glow(bcol.with_alpha(0.45), 9.0, 0.18),
            );
        }
        dl.quad(
            br,
            QuadStyle::solid(if active {
                bcol
            } else {
                theme.surface.recessed.with_alpha(0.88)
            })
            .with_radius(3.0)
            .with_border(
                if active {
                    theme.text.primary.with_alpha(0.85)
                } else {
                    theme.border.subtle.with_alpha(0.75)
                },
                0.85,
            ),
        );
        draw_mono_text_ui(
            dl,
            br,
            ch,
            ui.font.micro.clamp(6.8, 8.0),
            true,
            if active {
                theme.text.inverted
            } else {
                theme.text.muted
            },
            TextAlign::Center,
            ui,
        );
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
            draw_mono_text_ui(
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
                ui,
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
        draw_mono_text_ui(
            dl,
            Rect::new(bx - 3.0, track.bottom() + 2.0, bar_w + 6.0, label_h),
            lbl,
            ui.font.micro,
            true,
            theme.text.secondary,
            TextAlign::Center,
            ui,
        );
    }
}

/// Draw a calibrated vertical studio fader with unity `0 dB` detent tick, tactile cap, and readout,
/// returning the cap [`Rect`] for anchor registration.
#[allow(clippy::too_many_arguments)]
fn draw_vertical_fader(
    dl: &mut DisplayList,
    rect: Rect,
    gain_norm: f32,
    gain_label: &str,
    accent: Color,
    selected: bool,
    hit_index: u32,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> Rect {
    if rect.is_empty() {
        return rect;
    }
    let label_h = 16.0;
    let track_top = rect.y + 4.0;
    let track_h = (rect.h - label_h - 10.0).max(28.0);
    let cx = rect.center()[0];
    let groove_w = 5.0;
    let groove = Rect::new(cx - groove_w * 0.5, track_top, groove_w, track_h);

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
    dl.fill(
        Rect::new(cx - 10.0, unity_y, 20.0, 1.0),
        theme.meter.zero_db.with_alpha(0.35),
    );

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

    draw_mono_text_ui(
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
        ui,
    );

    let hit_r = Rect::new(rect.x, track_top, rect.w, track_h);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_FADER,
            index: hit_index,
        },
        HitShape::Rect(hit_r),
    );
    anchors.record_rect(LENS_HANDLE_FADER, hit_index, cap_rect);
    cap_rect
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
        BusRole::Master => "MASTER SOUNDSTAGE & CONFLUENCE",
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
    let sw = measure_pill_width_ui(status_lbl, s_st, ui);
    let status_x = top_strip.right() - sw;
    draw_pill_ui(
        dl,
        Rect::new(status_x, top_strip.y + 3.0, sw, 19.0),
        status_lbl,
        s_st,
        ui,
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
        let pw = measure_pill_width_ui(&lbl, st, ui);
        if sx + pw > status_x - 8.0 {
            break;
        }
        draw_pill_ui(dl, Rect::new(sx, top_strip.y + 2.0, pw, 21.0), &lbl, st, ui);
        sx += pw + 6.0;
    }
}

/// Compute the calibrated 2D Spatial Soundstage `Pan × Gain dB` field [`Rect`] inside `lens_body`
/// for the `Master Out` console (`X = L100..C..R100`, `Y = +6..-48 dBFS`), shared with
/// `PointerController` and layout invariant tests.
pub fn master_soundstage_field_rect(lens_body: Rect) -> Rect {
    let (_, main_area) = lens_body.split_top(26.0);
    let footer_h = 16.0;
    let console = Rect::new(
        main_area.x,
        main_area.y + 6.0,
        main_area.w,
        (main_area.h - footer_h - 10.0).max(180.0),
    );
    let stage_w = (console.w * MASTER_STAGE_W_FRAC).round();
    let stage_rect = Rect::new(console.x, console.y, stage_w, console.h);
    let confl_w = (stage_rect.w * MASTER_CONFLUENCE_CORRIDOR_FRAC)
        .clamp(
            MASTER_CONFLUENCE_CORRIDOR_MIN_W,
            MASTER_CONFLUENCE_CORRIDOR_MAX_W,
        )
        .min(stage_rect.w * 0.30);
    Rect::new(
        stage_rect.x + 38.0,
        stage_rect.y + 30.0,
        (stage_rect.w - 46.0 - confl_w).max(120.0),
        (stage_rect.h - 54.0).max(120.0),
    )
}

/// `Master Out` Lens — Full-Height Spatial Soundstage & Signal Confluence Sub-Graph (ZERO bottom strip cards!):
/// - Left (~66%, full height): 2D Spatial Soundstage & Signal Confluence Field (`+6..-48 dB` × `L100..C..R100`)
///   with Living Stereo Mix Medallions, concentric `270°` L/R Peak/RMS arc-meters, curved Stereo Width wings,
///   curved dashed Aux Send filaments (`aux_send_arcs`), and glowing Bezier Confluence Streams wired through
///   inline insert pills (`[Synth Duck · GR -6.4dB]`, `[Hall Reverb]`) into the right-hand `Master ∑` portal!
/// - Right (~34%, full height): Calibrated `Master Out Core` (`+6..-48 dBFS` L/R Peak+RMS+Hold meters,
///   Unity-detented Master Fader, Stereo Phase Correlation `-1..+1`, Master Limiter GR/Ceiling, and Master's
///   own inline inserts packed cleanly at `n_buses * MASTER_INSERT_HANDLE_STRIDE + ins_idx`).
fn draw_master_soundstage_console(
    dl: &mut DisplayList,
    body: Rect,
    p: &BusLensParams<'_>,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let role_col = theme.accent.playhead;
    let _master_node_id = p.node_id;
    let (top_strip, main_area) = body.split_top(26.0);
    let footer_h = 16.0;
    let console = Rect::new(
        main_area.x,
        main_area.y + 6.0,
        main_area.w,
        (main_area.h - footer_h - 10.0).max(180.0),
    );
    let footer_rect = Rect::new(main_area.x, console.bottom() + 4.0, main_area.w, footer_h);

    let sel_summary = p
        .bus_strips
        .iter()
        .find(|b| b.selected)
        .map(|b| format!("Selected: {}", b.name))
        .or_else(|| {
            p.bus_strips
                .iter()
                .flat_map(|b| b.inserts.iter())
                .chain(p.inserts.iter())
                .find(|ins| ins.selected)
                .map(|ins| format!("Selected: {}", ins.name))
        })
        .unwrap_or_else(|| "Selected: Master Out".to_string());
    draw_bus_top_readout_strip(dl, top_strip, p, role_col, Some(sel_summary), ui, theme);

    let stage_w = (console.w * MASTER_STAGE_W_FRAC).round();
    let stage_rect = Rect::new(console.x, console.y, stage_w, console.h);
    let master_panel = Rect::new(
        stage_rect.right() + LENS_COLUMN_GAP_PX,
        console.y,
        (console.w - stage_w - LENS_COLUMN_GAP_PX).max(220.0),
        console.h,
    );

    // =========================================================================
    // 1. Left (~66%, Full Height): 2D Spatial Soundstage & Signal Confluence Field
    // =========================================================================
    dl.quad_full(
        stage_rect,
        QuadStyle {
            color_top: theme.starfield.hero_plot_bg,
            color_bottom: theme.surface.recessed,
            radius: 11.0,
            border_color: theme.starfield.glass_border.with_alpha(0.58),
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );

    let stage_hdr = Rect::new(
        stage_rect.x + 14.0,
        stage_rect.y + 7.0,
        stage_rect.w - 28.0,
        15.0,
    );
    draw_mono_text_ui(
        dl,
        stage_hdr,
        &format!(
            "SPATIAL SOUNDSTAGE & CONFLUENCE ({} UPSTREAM BUSES)",
            p.bus_strips.len()
        ),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    draw_mono_text_ui(
        dl,
        stage_hdr,
        "Pan L..R × Gain dB · Streams → Master ∑",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Right,
        ui,
    );

    let confl_w = (stage_rect.w * MASTER_CONFLUENCE_CORRIDOR_FRAC)
        .clamp(
            MASTER_CONFLUENCE_CORRIDOR_MIN_W,
            MASTER_CONFLUENCE_CORRIDOR_MAX_W,
        )
        .min(stage_rect.w * 0.30);
    let field = master_soundstage_field_rect(body);
    let corridor_rect = Rect::new(
        field.right(),
        field.y,
        (stage_rect.right() - field.right() - 6.0).max(60.0),
        field.h,
    );
    let center_x = field.center()[0];

    // Subtle spatial acoustic horizon glow centered on the right-edge Master Portal.
    let portal_x = stage_rect.right() - 10.0;
    let portal_cy = field.center()[1];
    let portal_glow_r = (field.h * 0.34).clamp(64.0, 148.0);
    dl.with_clip(stage_rect.inset(1.0, 1.0), |dl| {
        dl.quad(
            Rect::new(
                portal_x - portal_glow_r,
                portal_cy - portal_glow_r,
                portal_glow_r * 2.0,
                portal_glow_r * 2.0,
            ),
            QuadStyle::radial_glow(role_col.with_alpha(0.12), portal_glow_r, 0.0),
        );
    });

    // Calibrated horizontal dB gridlines (`+6 .. -48 dB`) + vertical Pan axes (`L100 .. C .. R100`).
    for (lbl, norm) in meter_db_scale_ticks() {
        let gy = field.bottom() - field.h * norm.clamp(0.0, 1.0);
        let is_zero = lbl == "0";
        dl.fill(
            Rect::new(field.x, gy, field.w, 1.0),
            if is_zero {
                theme.border.grid_bar.with_alpha(0.72)
            } else {
                theme.border.grid_step.with_alpha(0.55)
            },
        );
        draw_mono_text_ui(
            dl,
            Rect::new(stage_rect.x + 4.0, gy - 6.0, 28.0, 12.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.0),
            is_zero,
            if is_zero {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            ui,
        );
    }
    for (frac, lbl) in [
        (0.0_f32, "L100"),
        (0.25, "L50"),
        (0.50, "C"),
        (0.75, "R50"),
        (1.00, "R100"),
    ] {
        let gx = field.x + field.w * frac;
        let is_center = (frac - 0.50).abs() < 0.01;
        if is_center {
            draw_dashed_line(
                dl,
                [gx, field.y],
                [gx, field.bottom()],
                1.0,
                theme.border.grid_bar.with_alpha(0.62),
                4.5,
                4.5,
            );
        } else {
            dl.fill(
                Rect::new(gx, field.y, 1.0, field.h),
                theme.border.grid_step.with_alpha(0.38),
            );
        }
        draw_mono_text_ui(
            dl,
            Rect::new(gx - 18.0, field.bottom() + 4.0, 36.0, 13.0),
            lbl,
            ui.font.micro.clamp(7.5, 9.0),
            is_center,
            if is_center {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Center,
            ui,
        );
    }

    // Subtle divider hairline marking the Signal Confluence Corridor on the East edge of the stage.
    draw_dashed_line(
        dl,
        [corridor_rect.x, field.y + 6.0],
        [corridor_rect.x, field.bottom() - 6.0],
        0.9,
        theme.border.grid_step.with_alpha(0.45),
        3.0,
        5.0,
    );

    let n_buses = p.bus_strips.len();
    let mut focal = [center_x, portal_cy];

    if n_buses == 0 {
        draw_mono_text_ui(
            dl,
            field,
            "No upstream Group or Return buses wired into Master Out yet",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    // Compute calibrated `(pan_x, gain_y)` coordinates and resolve medallion-body collisions
    // horizontally (`±Δx` fan) while keeping every medallion's `Y` strictly faithful to its
    // true `gain_norm` dB line (at most `±3 px` vertical nudge if horizontal walls saturate).
    let min_ox = field.x + 22.0_f32.min(field.w * 0.10);
    let max_ox = (field.right() - 22.0_f32.min(field.w * 0.10)).max(min_ox);
    let min_oy = (stage_rect.y + 24.0).min(field.y);
    let max_oy = (stage_rect.bottom() - 22.0).max(field.bottom());

    let true_coords: Vec<[f32; 2]> = p
        .bus_strips
        .iter()
        .map(|strip| {
            let pan_u = ((strip.pan + 1.0) * 0.5).clamp(0.0, 1.0);
            let tx = field.x + field.w * pan_u;
            let ty =
                (field.bottom() - field.h * strip.gain_norm.clamp(0.0, 1.0)).clamp(min_oy, max_oy);
            [tx, ty]
        })
        .collect();

    let mut y_rank_order: Vec<usize> = (0..n_buses).collect();
    y_rank_order.sort_by(|&a, &b| {
        true_coords[a][1]
            .total_cmp(&true_coords[b][1])
            .then_with(|| a.cmp(&b))
    });
    let mut seed_dx = vec![0.0_f32; n_buses];
    for (rank, &idx) in y_rank_order.iter().enumerate() {
        if rank > 0 {
            let mag = rank.div_ceil(2) as f32 * 0.75;
            seed_dx[idx] = if rank % 2 == 1 { -mag } else { mag };
        }
    }

    let mut med_centers: Vec<[f32; 2]> = (0..n_buses)
        .map(|idx| {
            [
                (true_coords[idx][0] + seed_dx[idx]).clamp(min_ox, max_ox),
                true_coords[idx][1],
            ]
        })
        .collect();

    for iter in 0..24 {
        if iter < 12 {
            for idx in 0..n_buses {
                let target_x = true_coords[idx][0].clamp(min_ox, max_ox);
                med_centers[idx][0] += (target_x - med_centers[idx][0]) * 0.14;
            }
        }
        for pos_a in 0..n_buses {
            let i = y_rank_order[pos_a];
            for &j in &y_rank_order[(pos_a + 1)..] {
                let dy = med_centers[j][1] - med_centers[i][1];
                if dy.abs() >= MEDALLION_MIN_SEP_PX {
                    continue;
                }
                let req_dx = (MEDALLION_MIN_SEP_PX * MEDALLION_MIN_SEP_PX - dy * dy)
                    .max(0.0)
                    .sqrt();
                let dx = med_centers[j][0] - med_centers[i][0];
                if dx.abs() < req_dx {
                    let overlap = req_dx - dx.abs() + 0.5;
                    let dir = if dx.abs() > 1e-3 {
                        dx.signum()
                    } else if seed_dx[j] >= seed_dx[i] {
                        1.0
                    } else {
                        -1.0
                    };
                    let next_i = med_centers[i][0] - dir * overlap * 0.5;
                    let next_j = med_centers[j][0] + dir * overlap * 0.5;
                    let clamped_i = next_i.clamp(min_ox, max_ox);
                    let clamped_j = next_j.clamp(min_ox, max_ox);
                    let rem_i = next_i - clamped_i;
                    let rem_j = next_j - clamped_j;
                    med_centers[i][0] = (clamped_i - rem_j).clamp(min_ox, max_ox);
                    med_centers[j][0] = (clamped_j - rem_i).clamp(min_ox, max_ox);
                }
            }
        }
    }

    // Only if extreme bus counts saturate the horizontal field width, allow at most `±3.0 px` Y stagger.
    for pos_a in 0..n_buses {
        let i = y_rank_order[pos_a];
        for &j in &y_rank_order[(pos_a + 1)..] {
            let dx = med_centers[j][0] - med_centers[i][0];
            let dy = med_centers[j][1] - med_centers[i][1];
            if dx.hypot(dy) < MEDALLION_MIN_SEP_PX * 0.88 {
                let sign = if dy >= 0.0 { 1.0 } else { -1.0 };
                med_centers[i][1] = (med_centers[i][1] - sign * 1.5)
                    .clamp(true_coords[i][1] - 3.0, true_coords[i][1] + 3.0)
                    .clamp(min_oy, max_oy);
                med_centers[j][1] = (med_centers[j][1] + sign * 1.5)
                    .clamp(true_coords[j][1] - 3.0, true_coords[j][1] + 3.0)
                    .clamp(min_oy, max_oy);
            }
        }
    }

    // Order arrival slots vertically along the right-edge `Master ∑` Portal so streams flow cleanly!
    let mut y_order: Vec<usize> = (0..n_buses).collect();
    y_order.sort_by(|&a, &b| {
        med_centers[a][1]
            .total_cmp(&med_centers[b][1])
            .then_with(|| med_centers[a][0].total_cmp(&med_centers[b][0]))
    });
    let portal_span_h = (field.h * 0.54).clamp(64.0, 210.0);
    let portal_top_y = portal_cy - portal_span_h * 0.5;
    let mut portal_targets = vec![[portal_x, portal_cy]; n_buses];
    for (rank, &b_idx) in y_order.iter().enumerate() {
        let frac = if n_buses <= 1 {
            0.5
        } else {
            rank as f32 / (n_buses - 1) as f32
        };
        portal_targets[b_idx] = [portal_x - 6.0, portal_top_y + portal_span_h * frac];
    }

    let obstacles: Vec<Rect> = med_centers
        .iter()
        .map(|&[ox, oy]| Rect::new(ox - 27.0, oy - 27.0, 54.0, 58.0))
        .collect();
    let mut placed_pills: Vec<Rect> = Vec::new();

    // Pass 1: Glowing Bezier Signal Confluence Streams + Inline Insert Pills wired along streams!
    struct PendingInsertPill {
        strip_idx: usize,
        ins_idx: usize,
        rect: Rect,
        stream_pt: [f32; 2],
        label: String,
        col: Color,
        selected: bool,
        bypassed: bool,
    }
    let mut pending_inserts: Vec<PendingInsertPill> = Vec::new();

    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(med_centers.iter()).enumerate() {
        let col = bus_channel_accent(strip.role, idx, theme);
        let peak = strip.peak_l.max(strip.peak_r).clamp(0.0, 1.0);
        let core_r = if strip.selected {
            MEDALLION_CORE_SEL_R_PX
        } else {
            MEDALLION_CORE_BASE_R_PX
        };
        let p0 = [ox + core_r + 7.5, oy];
        let p1 = portal_targets[idx];
        let span_x = (p1[0] - p0[0]).max(32.0);
        let c0 = [p0[0] + span_x * 0.42, p0[1] + (p1[1] - p0[1]) * 0.22];
        let c1 = [p1[0] - span_x * 0.36, p1[1]];
        let any_ins_sel = strip.inserts.iter().any(|i| i.selected);
        draw_confluence_bezier_stream(
            dl,
            p0,
            c0,
            c1,
            p1,
            if strip.muted {
                theme.badges.bypass
            } else {
                col
            },
            peak,
            strip.selected || any_ins_sel,
            strip.muted,
        );

        for (ins_idx, ins) in strip.inserts.iter().take(2).enumerate() {
            let t = if strip.inserts.len() == 1 {
                0.68
            } else {
                0.52 + ins_idx as f32 * 0.24
            };
            let (sx, sy) = eval_cubic_bezier(p0, c0, c1, p1, t);
            let ins_txt = if ins.bypassed {
                format!("{} · BYP", trim_label(&ins.name, 12))
            } else if ins.gr_db > 0.1 {
                format!("{} · GR -{:.1}dB", trim_label(&ins.name, 11), ins.gr_db)
            } else {
                trim_label(&ins.name, 16)
            };
            let icol = if ins.bypassed {
                theme.badges.bypass
            } else if ins.gr_db > 0.25 {
                theme.meter.gr
            } else {
                col.mix(theme.accent.focus, 0.45)
            };
            let fz = ui.font.micro.clamp(7.8, 9.2);
            let iw = (mono_text_width_ui(&ins_txt, fz, ui) + 14.0).clamp(64.0, confl_w + 34.0);
            let ih = 19.0;
            let min_ix = (field.x + 20.0).min(corridor_rect.x - 16.0);
            let max_ix = (portal_x - iw - 10.0).max(min_ix);
            let ix = (sx - iw * 0.5).clamp(min_ix, max_ix);
            let mut iy =
                (sy - ih * 0.5).clamp(field.y + 4.0, (field.bottom() - ih - 4.0).max(field.y));
            for step in 0..8_usize {
                let dy = if step == 0 {
                    0.0
                } else if step % 2 == 1 {
                    -((step.div_ceil(2) as f32) * (ih + 4.0))
                } else {
                    (step / 2) as f32 * (ih + 4.0)
                };
                let cand = Rect::new(
                    ix,
                    (iy + dy).clamp(field.y + 4.0, (field.bottom() - ih - 4.0).max(field.y)),
                    iw,
                    ih,
                );
                let hit_obs = obstacles
                    .iter()
                    .chain(placed_pills.iter())
                    .any(|o| !o.expand(2.0).intersect(cand).is_empty());
                if !hit_obs {
                    iy = cand.y;
                    break;
                }
            }
            let irect = Rect::new(ix, iy, iw, ih);
            placed_pills.push(irect);
            pending_inserts.push(PendingInsertPill {
                strip_idx: idx,
                ins_idx,
                rect: irect,
                stream_pt: [sx, sy],
                label: ins_txt,
                col: icol,
                selected: ins.selected,
                bypassed: ins.bypassed,
            });
        }
    }

    // Glowing right-edge `Master ∑` Collector Portal bridging into `Master Out Core`!
    let portal_pill_h = (portal_span_h + 26.0).clamp(78.0, field.h * 0.72);
    let portal_rect = Rect::new(
        portal_x - 12.0,
        portal_cy - portal_pill_h * 0.5,
        12.0,
        portal_pill_h,
    );
    dl.quad_full(
        portal_rect,
        QuadStyle {
            color_top: role_col.with_alpha(0.32),
            color_bottom: theme.tint_surface(role_col, 0.24),
            radius: 6.0,
            border_color: role_col.with_alpha(0.85),
            border_width: 1.25,
            emissive: 0.22,
            hatch_period: 0.0,
        },
    );
    for &[px_t, py_t] in &portal_targets {
        dl.quad(
            Rect::new(px_t - 2.5, py_t - 2.5, 5.0, 5.0),
            QuadStyle::solid(role_col.brighten(0.25)).with_radius(2.5),
        );
    }

    // Pass 2: Curved Dashed Aux Send Filaments (`p.aux_send_arcs`) with mid-arc percentage pills!
    for (arc_ord, arc) in p.aux_send_arcs.iter().enumerate() {
        let Some(from_idx) = p
            .bus_strips
            .iter()
            .position(|b| b.node_id == arc.from_bus_id)
        else {
            continue;
        };
        let Some(to_idx) = p
            .bus_strips
            .iter()
            .position(|b| b.node_id == arc.to_return_id)
        else {
            continue;
        };
        if from_idx == to_idx {
            continue;
        }
        let a = med_centers[from_idx];
        let b = med_centers[to_idx];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let dist = dx.hypot(dy).max(1.0);
        let ux = dx / dist;
        let uy = dy / dist;
        let p0 = [a[0] + ux * 23.0, a[1] + uy * 23.0];
        let p2 = [b[0] - ux * 23.0, b[1] - uy * 23.0];
        let mid = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5];
        let bow = (dist * 0.34 + 28.0 + (arc_ord as f32) * 16.0).clamp(34.0, 78.0);
        // Alternate / orient send filament bows away from crowded center medallions so every
        // Aux Send arc and its percentage pill stay cleanly legible!
        let normal_sign = if arc_ord % 2 == 0 { 1.0 } else { -1.0 };
        let ctrl = [
            mid[0] - uy * bow * normal_sign,
            (mid[1] + ux * bow * normal_sign).clamp(field.y + 8.0, field.bottom() - 8.0),
        ];
        let send_col = if arc.muted {
            theme.badges.bypass
        } else {
            theme.accent.modulation
        };
        let from_sel = p.bus_strips[from_idx].selected || p.bus_strips[to_idx].selected;
        draw_dashed_quad_filament(dl, p0, ctrl, p2, send_col, from_sel, arc.muted);

        // Mid-arc percentage pill (`"22% POST"` / `"35% POST"`).
        let apex = [
            0.25 * p0[0] + 0.50 * ctrl[0] + 0.25 * p2[0],
            0.25 * p0[1] + 0.50 * ctrl[1] + 0.25 * p2[1],
        ];
        let mode_str = if arc.muted {
            "MUTE"
        } else if arc.pre_fader {
            "PRE"
        } else {
            "POST"
        };
        let send_txt = format!("{:.0}% {mode_str}", arc.amount_norm.clamp(0.0, 1.0) * 100.0);
        let mut sst = PillStyle::subtle(theme);
        sst.font_size = ui.font.micro.clamp(7.2, 8.6);
        sst.pad_x = 5.5;
        sst.radius = 7.5;
        sst.fill = theme.surface.overlay.with_alpha(0.93);
        sst.border = send_col.with_alpha(0.75);
        sst.text_color = send_col;
        sst.bold = true;
        let sw = measure_pill_width_ui(&send_txt, sst, ui);
        let sh = 15.0;
        let s_min_x = field.x + 2.0;
        let s_max_x = (portal_x - sw - 14.0).max(s_min_x);
        let s_min_y = field.y + 2.0;
        let s_max_y = (field.bottom() - sh - 2.0).max(s_min_y);

        let arc_candidates: [(f32, f32); 7] = [
            (0.0, 0.0),
            (0.0, normal_sign * 16.0),
            (0.0, normal_sign * 30.0),
            (-24.0, normal_sign * 18.0),
            (24.0, normal_sign * 18.0),
            (0.0, -normal_sign * 20.0),
            (-32.0, 0.0),
        ];
        let mut best_srect = Rect::new(
            (apex[0] - sw * 0.5).clamp(s_min_x, s_max_x),
            (apex[1] - sh * 0.5).clamp(s_min_y, s_max_y),
            sw,
            sh,
        );
        for (dx_try, dy_try) in arc_candidates {
            let cand = Rect::new(
                (apex[0] - sw * 0.5 + dx_try).clamp(s_min_x, s_max_x),
                (apex[1] - sh * 0.5 + dy_try).clamp(s_min_y, s_max_y),
                sw,
                sh,
            );
            let hits_core = med_centers.iter().any(|&[mx, my]| {
                !Rect::new(mx - 20.0, my - 20.0, 40.0, 40.0)
                    .intersect(cand)
                    .is_empty()
            });
            let hits_pill = placed_pills
                .iter()
                .any(|pl| !pl.expand(2.0).intersect(cand).is_empty());
            if !hits_core && !hits_pill {
                best_srect = cand;
                break;
            }
        }
        let [scx, scy] = best_srect.center();
        if (scx - apex[0]).hypot(scy - apex[1]) > 9.0 {
            draw_dashed_line(
                dl,
                apex,
                [scx, scy],
                0.95,
                send_col.with_alpha(0.55),
                3.0,
                3.0,
            );
        }
        draw_pill_ui(dl, best_srect, &send_txt, sst, ui);
        placed_pills.push(best_srect);
    }

    // Render tethered Inline Insert Pills on top of streams (`LENS_HANDLE_BUS_INSERT`).
    for pi in pending_inserts {
        let [icx, icy] = pi.rect.center();
        if (icx - pi.stream_pt[0]).hypot(icy - pi.stream_pt[1]) > 10.0 {
            dl.polyline(
                &[(pi.stream_pt[0], pi.stream_pt[1]), (icx, icy)],
                1.0,
                pi.col.with_alpha(0.55),
                0.0,
                None,
            );
        }
        dl.quad_full(
            pi.rect,
            QuadStyle {
                color_top: if pi.selected {
                    theme.tint_surface(pi.col, 0.40)
                } else {
                    theme.surface.overlay.with_alpha(0.94)
                },
                color_bottom: theme.surface.recessed.with_alpha(0.95),
                radius: 6.0,
                border_color: if pi.selected {
                    theme.focus_ring(pi.col)
                } else {
                    pi.col.with_alpha(0.72)
                },
                border_width: if pi.selected { 1.5 } else { 1.05 },
                emissive: if pi.selected { 0.28 } else { 0.06 },
                hatch_period: 0.0,
            },
        );
        draw_mono_text_ui(
            dl,
            pi.rect.inset(4.0, 0.0),
            &pi.label,
            ui.font.micro.clamp(7.6, 9.0),
            true,
            if pi.bypassed {
                theme.text.muted
            } else if pi.selected {
                theme.text.primary
            } else {
                pi.col.brighten(0.18)
            },
            TextAlign::Center,
            ui,
        );
        let packed = (pi.strip_idx * MASTER_INSERT_HANDLE_STRIDE + pi.ins_idx) as u32;
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_BUS_INSERT,
                index: packed,
            },
            HitShape::Rect(pi.rect),
        );
        anchors.record_rect(LENS_HANDLE_BUS_INSERT, packed, pi.rect);
        if pi.selected {
            focal = pi.rect.center();
        }
    }

    // Pass 3: Render true-coordinate pin dots + short leader ticks (when horizontal fan shifts
    // a medallion `> 6 px` from exact `pan_x`) and Living Stereo Mix Medallions (`0..n_buses`)!
    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(med_centers.iter()).enumerate() {
        let base_col = bus_channel_accent(strip.role, idx, theme);
        let pin_col = if strip.muted {
            theme.badges.bypass
        } else {
            base_col
        };
        let core_r = if strip.selected {
            MEDALLION_CORE_SEL_R_PX
        } else {
            MEDALLION_CORE_BASE_R_PX
        };
        let [true_x, true_y] = true_coords[idx];
        let pin_x = true_x.clamp(field.x, field.right());
        if (ox - pin_x).abs() > 6.0 {
            let outer_r = core_r + 8.5;
            let rim_x = if ox > pin_x {
                (ox - outer_r).max(pin_x)
            } else {
                (ox + outer_r).min(pin_x)
            };
            draw_dashed_line(
                dl,
                [pin_x, true_y],
                [rim_x, oy],
                1.15,
                pin_col.with_alpha(0.55),
                3.5,
                3.0,
            );
            dl.quad(
                Rect::new(pin_x - 5.5, true_y - 5.5, 11.0, 11.0),
                QuadStyle::radial_glow(pin_col.with_alpha(0.32), 5.5, 0.0),
            );
            dl.quad(
                Rect::new(pin_x - 2.5, true_y - 2.5, 5.0, 5.0),
                QuadStyle::solid(pin_col.with_alpha(0.94))
                    .with_radius(2.5)
                    .with_border(theme.starfield.hero_plot_bg, 0.85),
            );
        }

        let fcount = p
            .bus_feeder_counts
            .get(&strip.node_id)
            .copied()
            .unwrap_or(0);
        let center_tag = if strip.role == BusRole::Return && fcount == 0 {
            "RET".to_string()
        } else {
            format!("{fcount} ch")
        };

        draw_living_stereo_medallion(
            dl,
            [ox, oy],
            core_r,
            strip.width,
            field.w * 0.22,
            base_col,
            &center_tag,
            strip.muted,
            strip.solo,
            strip.selected,
            [strip.peak_l, strip.peak_r],
            [strip.peak_hold_l, strip.peak_hold_r],
            strip.hot,
            strip.clipped,
            ui,
            theme,
        );

        // Outer ring hit (`LENS_HANDLE_BUS_STRIP`) + inner draggable puck (`LENS_HANDLE_2D_POINT`).
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_BUS_STRIP,
                index: idx as u32,
            },
            HitShape::Circle {
                center: [ox, oy],
                radius: core_r + 9.0,
            },
        );
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_2D_POINT,
                index: idx as u32,
            },
            HitShape::Circle {
                center: [ox, oy],
                radius: core_r + 1.0,
            },
        );
        anchors.record_circle(LENS_HANDLE_BUS_STRIP, idx as u32, [ox, oy], core_r + 8.0);
        anchors.record_circle(LENS_HANDLE_2D_POINT, idx as u32, [ox, oy], core_r + 8.0);
        if strip.selected {
            focal = [ox, oy];
        }
    }

    // Pass 4: Zero-overlap leader-tethered Medallion Label Pills (`Drums Bus · -2.9 dB`).
    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(med_centers.iter()).enumerate() {
        let base_col = bus_channel_accent(strip.role, idx, theme);
        let col = if strip.muted {
            theme.badges.bypass
        } else {
            base_col
        };
        let outer_r = (if strip.selected {
            MEDALLION_CORE_SEL_R_PX
        } else {
            MEDALLION_CORE_BASE_R_PX
        }) + 8.5;
        let pill_txt = format!("{} · {}", trim_label(&strip.name, 13), strip.gain_label);
        let mut lbl_st = PillStyle::subtle(theme);
        lbl_st.font_size = ui.font.micro.clamp(8.0, 9.6);
        lbl_st.pad_x = 6.5;
        lbl_st.radius = 8.5;
        lbl_st.fill = if strip.selected {
            theme.tint_surface(col, 0.34)
        } else {
            theme.starfield.card_fill
        };
        lbl_st.border = col.with_alpha(if strip.selected { 0.95 } else { 0.50 });
        lbl_st.border_width = if strip.selected { 1.3 } else { 1.0 };
        lbl_st.text_color = if strip.selected {
            theme.text.primary
        } else {
            theme.text.secondary
        };
        lbl_st.bold = strip.selected;
        let lw = measure_pill_width_ui(&pill_txt, lbl_st, ui);
        let lh = 17.0;
        let min_x = field.x + 2.0;
        let max_x = (portal_x - lw - 14.0).max(min_x);
        let min_y = field.y + 2.0;
        let max_y = (field.bottom() - lh - 2.0).max(min_y);

        let gap_above = outer_r + 5.0;
        let gap_below = outer_r + 13.0;
        let gap_side = outer_r + 12.0;
        let candidates: [(f32, f32); 10] = [
            (ox - lw * 0.5, oy - gap_above - lh),
            (ox - lw * 0.5, oy + gap_below),
            (ox - lw - gap_side, oy - lh * 0.5),
            (ox + gap_side, oy - lh * 0.5),
            (ox - lw * 0.85, oy - gap_above - lh - 12.0),
            (ox - lw * 0.15, oy - gap_above - lh - 12.0),
            (ox - lw * 0.85, oy + gap_below + 12.0),
            (ox - lw * 0.15, oy + gap_below + 12.0),
            (ox - lw * 0.5, oy - gap_above - lh * 2.0 - 12.0),
            (ox - lw * 0.5, oy + gap_below + lh + 12.0),
        ];

        let mut best_lr = Rect::new(
            (ox - lw * 0.5).clamp(min_x, max_x),
            (oy - gap_above - lh).clamp(min_y, max_y),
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
            for ob in &obstacles {
                let inter = cand.intersect(*ob);
                if !inter.is_empty() {
                    penalty += 12_000.0 + inter.w * inter.h;
                }
            }
            for pl in &placed_pills {
                let inter = cand.intersect(pl.expand(2.5));
                if !inter.is_empty() {
                    penalty += 6_000.0 + inter.w * inter.h;
                }
            }
            let [lcx, lcy] = cand.center();
            let score = penalty + (lcx - ox).hypot(lcy - oy);
            if score < best_score {
                best_score = score;
                best_lr = cand;
            }
        }

        let [lcx, lcy] = best_lr.center();
        let ldist = (lcx - ox).hypot(lcy - oy);
        if ldist > outer_r + 12.0 {
            let ux = (lcx - ox) / ldist.max(1.0);
            let uy = (lcy - oy) / ldist.max(1.0);
            let p0 = (ox + ux * (outer_r + 1.5), oy + uy * (outer_r + 1.5));
            let p1 = (
                lcx.clamp(best_lr.x + 6.0, best_lr.right() - 6.0),
                if lcy < oy {
                    best_lr.bottom()
                } else {
                    best_lr.y
                },
            );
            dl.polyline(&[p0, p1], 1.05, col.with_alpha(0.48), 0.0, None);
        }

        draw_pill_ui(dl, best_lr, &pill_txt, lbl_st, ui);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_BUS_STRIP,
                index: idx as u32,
            },
            HitShape::Rect(best_lr),
        );
        placed_pills.push(best_lr);
    }

    // =========================================================================
    // 2. Right (~34%, Full Height): Calibrated `Master Out Core`
    // =========================================================================
    dl.quad_full(
        master_panel,
        QuadStyle {
            color_top: theme.starfield.hero_plot_bg,
            color_bottom: theme.surface.recessed,
            radius: 11.0,
            border_color: if p.master_selected {
                theme.focus_ring(role_col)
            } else {
                theme.starfield.glass_border.with_alpha(0.58)
            },
            border_width: if p.master_selected { 1.45 } else { 1.0 },
            emissive: if p.master_selected { 0.14 } else { 0.0 },
            hatch_period: 0.0,
        },
    );
    let mi = master_panel.inset(12.0, 10.0);

    // Master Core Header (`LENS_HANDLE_BUS_STRIP, index = n_buses`).
    let mhdr_rect = Rect::new(mi.x, mi.y, mi.w, 20.0);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_BUS_STRIP,
            index: n_buses as u32,
        },
        HitShape::Rect(mhdr_rect),
    );
    anchors.record_rect(LENS_HANDLE_BUS_STRIP, n_buses as u32, mhdr_rect);

    draw_mono_text_ui(
        dl,
        Rect::new(mi.x, mi.y, mi.w * 0.62, 18.0),
        "MASTER OUT CORE",
        ui.font.caption,
        true,
        if p.master_selected {
            role_col
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        ui,
    );
    let mut mrx = mi.right();
    for (ch, active, bcol) in [
        ("S", p.solo, theme.accent.warning_key),
        ("M", p.muted, theme.accent.alert),
    ] {
        mrx -= 18.0;
        let mr = Rect::new(mrx, mi.y + 1.0, 18.0, 16.0);
        dl.quad(
            mr,
            QuadStyle::solid(if active {
                bcol.with_alpha(0.28)
            } else {
                theme.surface.recessed
            })
            .with_radius(3.5)
            .with_border(if active { bcol } else { theme.border.subtle }, 0.9),
        );
        draw_mono_text_ui(
            dl,
            mr,
            ch,
            ui.font.micro,
            true,
            if active { bcol } else { theme.text.muted },
            TextAlign::Center,
            ui,
        );
        mrx -= 4.0;
    }

    // Upper (~56%): Calibrated `+6 .. -48 dBFS` L/R Peak+RMS+Hold Meters + Unity-Detented Master Fader.
    let inner_body = Rect::new(mi.x, mi.y + 24.0, mi.w, (mi.h - 24.0).max(120.0));
    let meters_stage_h = (inner_body.h * 0.55).clamp(130.0, 290.0);
    let meters_stage = Rect::new(inner_body.x, inner_body.y, inner_body.w, meters_stage_h);
    let telem_stage = Rect::new(
        inner_body.x,
        meters_stage.bottom() + 10.0,
        inner_body.w,
        (inner_body.h - meters_stage_h - 10.0).max(88.0),
    );

    let lr_w = (meters_stage.w * 0.56).clamp(92.0, 176.0);
    draw_calibrated_lr_meters(
        dl,
        Rect::new(meters_stage.x, meters_stage.y, lr_w, meters_stage.h),
        p.peak_norm,
        p.peak_hold_norm,
        p.hot,
        p.clipped,
        true,
        ui,
        theme,
    );
    let fader_rect = Rect::new(
        meters_stage.x + lr_w + 12.0,
        meters_stage.y,
        (meters_stage.w - lr_w - 12.0).max(56.0),
        meters_stage.h,
    );
    let master_cap = draw_vertical_fader(
        dl,
        fader_rect,
        p.gain_norm,
        p.gain_label,
        role_col,
        p.master_selected,
        n_buses as u32,
        anchors,
        ui,
        theme,
    );
    if p.master_selected {
        focal = master_cap.center();
    }

    // Lower (~44%): Stereo Phase Correlation (`-1..+1`) + Master Limiter GR/Ceiling + Master Inserts.
    let corr_h = (telem_stage.h * 0.44).clamp(58.0, 86.0);
    let corr_card = Rect::new(telem_stage.x, telem_stage.y, telem_stage.w, corr_h);
    dl.quad(
        corr_card,
        QuadStyle::gradient(
            theme.starfield.card_fill_top,
            theme.starfield.card_fill_bottom,
        )
        .with_radius(8.0)
        .with_border(theme.starfield.glass_border.with_alpha(0.50), 1.0),
    );
    let ci = corr_card.inset(10.0, 7.0);
    draw_mono_text_ui(
        dl,
        Rect::new(ci.x, ci.y, ci.w * 0.62, 14.0),
        "PHASE CORRELATION",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let corr = p.stereo_correlation.clamp(-1.0, 1.0);
    let corr_col = if corr >= 0.25 {
        theme.accent.playhead
    } else if corr >= -0.15 {
        theme.accent.warning_key
    } else {
        theme.accent.alert
    };
    draw_mono_text_ui(
        dl,
        Rect::new(ci.x + ci.w * 0.62, ci.y, ci.w * 0.38, 14.0),
        &format!("{corr:+.2}"),
        ui.font.caption,
        true,
        corr_col,
        TextAlign::Right,
        ui,
    );

    let bar_y = ci.y + 18.0;
    let bar_h = 9.0;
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

    let tick_y = bar_r.bottom() + 2.0;
    for (lbl, align) in [
        ("-1", TextAlign::Left),
        ("0", TextAlign::Center),
        ("+1", TextAlign::Right),
    ] {
        draw_mono_text_ui(
            dl,
            Rect::new(ci.x, tick_y, ci.w, 12.0),
            lbl,
            ui.font.micro.clamp(7.2, 8.8),
            false,
            theme.text.muted,
            align,
            ui,
        );
    }
    if ci.bottom() >= tick_y + 22.0 {
        draw_mono_text_ui(
            dl,
            Rect::new(ci.x, ci.bottom() - 13.0, ci.w, 13.0),
            &format!(
                "Pan {} · Width {:.0}% · 32f Float",
                format_pan_short((p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0)),
                p.width_norm * 200.0
            ),
            ui.font.micro.clamp(7.5, 9.0),
            false,
            theme.text.secondary,
            TextAlign::Left,
            ui,
        );
    }

    let dyn_y = corr_card.bottom() + 8.0;
    let dyn_card = Rect::new(
        telem_stage.x,
        dyn_y,
        telem_stage.w,
        (telem_stage.bottom() - dyn_y).max(58.0),
    );
    dl.quad(
        dyn_card,
        QuadStyle::gradient(
            theme.starfield.card_fill_top,
            theme.starfield.card_fill_bottom,
        )
        .with_radius(8.0)
        .with_border(theme.starfield.glass_border.with_alpha(0.50), 1.0),
    );
    let di = dyn_card.inset(10.0, 7.0);
    draw_mono_text_ui(
        dl,
        Rect::new(di.x, di.y, di.w * 0.56, 14.0),
        "MASTER LIMITER",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    draw_mono_text_ui(
        dl,
        Rect::new(di.x + di.w * 0.56, di.y, di.w * 0.44, 14.0),
        &format!("Ceil {:.1} dB", p.ceiling_db),
        ui.font.micro,
        true,
        theme.accent.warning_key,
        TextAlign::Right,
        ui,
    );
    GrMeter::new(p.gr_db, p.gr_hold_db)
        .orientation(MeterOrientation::Horizontal)
        .draw(dl, Rect::new(di.x, di.y + 18.0, di.w, 10.0), theme);
    draw_mono_text_ui(
        dl,
        Rect::new(di.x, di.y + 32.0, di.w, 14.0),
        &format!("GR -{:.1} dB  (pk -{:.1} dB)", p.gr_db, p.gr_hold_db),
        ui.font.micro,
        p.gr_db > 0.4,
        if p.gr_db > 0.4 {
            theme.meter.gr
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
        ui,
    );

    if !p.inserts.is_empty() && di.bottom() >= di.y + 62.0 {
        let mut ix = di.x;
        let iy = di.bottom() - 18.0;
        for (ins_idx, ins) in p.inserts.iter().take(3).enumerate() {
            let txt = if ins.gr_db > 0.1 {
                format!("{} -{:.1}dB", ins.name, ins.gr_db)
            } else {
                ins.name.clone()
            };
            let mut st = PillStyle::badge(theme.accent.edit, theme);
            st.font_size = ui.font.micro;
            st.pad_x = 5.5;
            if ins.selected {
                st.border = theme.focus_ring(theme.accent.edit);
                st.border_width = 1.4;
            }
            let iw = measure_pill_width_ui(&txt, st, ui).min(di.right() - ix);
            if iw < 32.0 {
                break;
            }
            let ir = Rect::new(ix, iy, iw, 17.0);
            draw_pill_ui(dl, ir, &txt, st, ui);
            let packed = (n_buses * MASTER_INSERT_HANDLE_STRIDE + ins_idx) as u32;
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_BUS_INSERT,
                    index: packed,
                },
                HitShape::Rect(ir),
            );
            anchors.record_rect(LENS_HANDLE_BUS_INSERT, packed, ir);
            if ins.selected {
                focal = ir.center();
            }
            ix += iw + 4.0;
        }
    }

    draw_mono_text_ui(
        dl,
        footer_rect,
        "h/l Select Medallion / Insert · k/j Gain · Shift+h/l Pan · [/] Width · m Mute · s Solo · Enter Dive · f Flash · e Sculpt",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    focal
}

/// Group / Return Bus Lens — Expanded Bus Confluence Sub-Graph:
/// - West (~34%): Vertically centered staggered Incoming Feeder Node Cards (auto-splitting `> 6`
///   into 2 compact columns with zero scroll and zero empty outer box) + live Bezier streams
/// - Center Hub (~36%): Focused Bus Spatial Soundstage Medallion (`LENS_HANDLE_BUS_CORE`) wired
///   serially into focused Inline Insert Chain cards (`LENS_HANDLE_BUS_INSERT`)
/// - East / South-East (~30%): Calibrated Bus Output Fader, L/R Meter & `→ Destination` pill
///   (`LENS_HANDLE_BUS_DESTINATION`) + curved dashed Aux Send filaments into Return FX Send cards
#[allow(clippy::too_many_arguments)]
fn draw_bus_confluence_strip(
    dl: &mut DisplayList,
    body: Rect,
    p: &BusLensParams<'_>,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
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
        (main_area.h - footer_h - 10.0).max(180.0),
    );
    let footer_rect = Rect::new(main_area.x, console.bottom() + 4.0, main_area.w, footer_h);

    let feeder_badge = pluralize(p.feeders.len(), "Feeder", "Feeders");
    draw_bus_top_readout_strip(dl, top_strip, p, role_col, Some(feeder_badge), ui, theme);

    // Unified open sub-graph stage backdrop (eliminates disjoint boxy containers & empty feeder box).
    dl.quad_full(
        console,
        QuadStyle {
            color_top: theme.starfield.hero_plot_bg.with_alpha(0.86),
            color_bottom: theme.surface.recessed.with_alpha(0.92),
            radius: 12.0,
            border_color: theme.starfield.glass_border.with_alpha(0.48),
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );

    let inner = console.inset(14.0, 12.0);
    let gap = 20.0;
    let west_w = ((inner.w - gap * 2.0) * BUS_WEST_W_FRAC).round();
    let center_w = ((inner.w - gap * 2.0) * BUS_CENTER_W_FRAC).round();
    let east_w = (inner.w - west_w - center_w - gap * 2.0).max(168.0);

    let west_rect = Rect::new(inner.x, inner.y, west_w, inner.h);
    let center_rect = Rect::new(west_rect.right() + gap, inner.y, center_w, inner.h);
    let east_rect = Rect::new(center_rect.right() + gap, inner.y, east_w, inner.h);

    // Subtle radial atmospheric glow behind the Center Hub.
    let [stage_cx, stage_cy] = [
        center_rect.center()[0],
        center_rect.y + center_rect.h * 0.34,
    ];
    let stage_aura_r = (center_rect.w * 0.62).clamp(90.0, 210.0);
    dl.quad(
        Rect::new(
            stage_cx - stage_aura_r,
            stage_cy - stage_aura_r,
            stage_aura_r * 2.0,
            stage_aura_r * 2.0,
        ),
        QuadStyle::radial_glow(role_col.with_alpha(0.11), stage_aura_r, 0.0),
    );

    // Precompute Center Hub geometry first so West Feeder Bezier streams can land cleanly on its rim.
    let has_inserts = !p.inserts.is_empty();
    let hub_h = if has_inserts {
        (center_rect.h * 0.48).clamp(156.0, 248.0)
    } else {
        (center_rect.h * 0.60).clamp(176.0, 284.0)
    };
    let chain_count = p.inserts.len().min(3);
    let ins_card_h = if has_inserts {
        56.0_f32.min(
            ((center_rect.h - hub_h - 28.0 - 8.0 * (chain_count.saturating_sub(1) as f32))
                / chain_count.max(1) as f32)
                .clamp(44.0, 62.0),
        )
    } else {
        38.0
    };
    let chain_total_h = if has_inserts {
        20.0 + chain_count as f32 * ins_card_h + (chain_count.saturating_sub(1) as f32) * 8.0
    } else {
        ins_card_h
    };
    let center_stack_h = (hub_h + 16.0 + chain_total_h).min(center_rect.h);
    let hub_y = center_rect.y + ((center_rect.h - center_stack_h) * 0.5).max(0.0);
    let hub_rect = Rect::new(center_rect.x, hub_y, center_rect.w, hub_h);

    let mut focal = hub_rect.center();

    // =========================================================================
    // 1. West (~34%): Vertically Centered Staggered Incoming Feeder Node Cards
    // =========================================================================
    struct FeederCardPlacement {
        idx: usize,
        rect: Rect,
        port_out: [f32; 2],
        col: Color,
        peak: f32,
        selected: bool,
        muted: bool,
    }
    let mut feeder_cards: Vec<FeederCardPlacement> = Vec::with_capacity(p.feeders.len());

    if p.feeders.is_empty() {
        let empty_h = 44.0;
        let empty_w = (west_rect.w * 0.88).clamp(140.0, 280.0);
        let empty_r = Rect::new(
            west_rect.center()[0] - empty_w * 0.5,
            hub_rect.center()[1] - empty_h * 0.5,
            empty_w,
            empty_h,
        );
        dl.quad(
            empty_r,
            QuadStyle::gradient(
                theme.starfield.card_fill_top,
                theme.starfield.card_fill_bottom,
            )
            .with_radius(9.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.45), 1.0),
        );
        let empty_msg = if p.role == BusRole::Return {
            "FX Return · Fed via Aux Send Filaments"
        } else {
            "No Direct Feeders · Patch Audio East"
        };
        draw_mono_text_ui(
            dl,
            empty_r.inset(10.0, 6.0),
            empty_msg,
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
        draw_dashed_line(
            dl,
            [empty_r.right() + 2.0, empty_r.center()[1]],
            [hub_rect.x - 2.0, hub_rect.center()[1]],
            1.1,
            role_col.with_alpha(0.35),
            5.0,
            4.0,
        );
    } else {
        let n_feed = p.feeders.len();
        let cols = if n_feed > BUS_MULTI_COL_FEEDER_THRESHOLD {
            2
        } else {
            1
        };
        let rows = n_feed.div_ceil(cols).max(1);
        let avail_h = (west_rect.h - 24.0).max(80.0);
        let row_gap = if rows > 5 { 6.0 } else { 9.0 };
        let stagger_drop = if cols == 2 { 12.0 } else { 0.0 };
        let card_h = ((avail_h - stagger_drop - row_gap * (rows.saturating_sub(1) as f32))
            / rows as f32)
            .clamp(38.0, 58.0);
        let cluster_h =
            rows as f32 * card_h + (rows.saturating_sub(1) as f32) * row_gap + stagger_drop;
        let cluster_top =
            (west_rect.y + 22.0 + (avail_h - cluster_h) * 0.5).max(west_rect.y + 20.0);

        // Sleek floating West header right above the centered feeder cluster.
        let hdr_y = (cluster_top - 19.0).max(west_rect.y);
        draw_mono_text_ui(
            dl,
            Rect::new(west_rect.x + 2.0, hdr_y, west_rect.w * 0.68, 15.0),
            &format!("INCOMING FEEDERS · {n_feed}"),
            ui.font.micro,
            true,
            theme.text.muted,
            TextAlign::Left,
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                west_rect.x + west_rect.w * 0.68,
                hdr_y,
                west_rect.w * 0.32 - 2.0,
                15.0,
            ),
            "↵ Dive",
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Right,
            ui,
        );

        let col_gap = 8.0;
        let single_stagger_x = if cols == 1 && n_feed >= 2 { 10.0 } else { 0.0 };
        let col_w = if cols == 2 {
            ((west_rect.w - col_gap) * 0.5).max(88.0)
        } else {
            (west_rect.w - single_stagger_x).max(120.0)
        };

        for (idx, f) in p.feeders.iter().enumerate() {
            let c = if cols == 2 { idx % 2 } else { 0 };
            let r = if cols == 2 { idx / 2 } else { idx };
            let x_off = if cols == 2 {
                c as f32 * (col_w + col_gap)
            } else if idx % 2 == 1 {
                single_stagger_x
            } else {
                0.0
            };
            let y_off = r as f32 * (card_h + row_gap) + if c == 1 { stagger_drop } else { 0.0 };
            let fr = Rect::new(west_rect.x + x_off, cluster_top + y_off, col_w, card_h);
            let fcol = theme.domain_color(f.domain);
            let port_out = [fr.right(), fr.center()[1]];
            feeder_cards.push(FeederCardPlacement {
                idx,
                rect: fr,
                port_out,
                col: fcol,
                peak: if f.muted { 0.0 } else { f.peak },
                selected: f.selected,
                muted: f.muted,
            });
        }
    }

    // Draw Live Bezier Confluence Streams from West Feeder cards into the Center Hub summing rim
    // first so feeder cards & hub rims sit crisply above stream endpoints!
    let n_streams = feeder_cards.len();
    let mut hub_in_ports: Vec<[f32; 2]> = Vec::with_capacity(n_streams);
    let rim_span_h = ((n_streams.saturating_sub(1) as f32) * 16.0).min(hub_rect.h * 0.58);
    let rim_top_y = hub_rect.center()[1] - rim_span_h * 0.5;
    for (s_ord, fc) in feeder_cards.iter().enumerate() {
        let target_y = if n_streams <= 1 {
            hub_rect.center()[1]
        } else {
            rim_top_y + rim_span_h * (s_ord as f32 / (n_streams - 1) as f32)
        };
        let p0 = fc.port_out;
        let p1 = [hub_rect.x, target_y];
        let dx = (p1[0] - p0[0]).max(24.0);
        let c0 = [p0[0] + dx * 0.48, p0[1]];
        let c1 = [p1[0] - dx * 0.40, p1[1]];
        draw_confluence_bezier_stream(
            dl,
            p0,
            c0,
            c1,
            p1,
            if fc.muted {
                theme.badges.bypass
            } else {
                fc.col
            },
            fc.peak,
            fc.selected,
            fc.muted,
        );
        hub_in_ports.push(p1);
    }

    // Render Staggered Incoming Feeder Node Cards on top of stream origins.
    for fc in &feeder_cards {
        let f = &p.feeders[fc.idx];
        let fr = fc.rect;
        let fcol = fc.col;
        let compact = fr.w < 175.0 || fr.h < 44.0;
        dl.quad_full(
            fr,
            QuadStyle {
                color_top: if f.selected {
                    theme.tint_surface(fcol, 0.36)
                } else {
                    theme.starfield.card_fill_top
                },
                color_bottom: theme.starfield.card_fill_bottom,
                radius: 8.5,
                border_color: if f.selected {
                    theme.focus_ring(fcol)
                } else {
                    theme.starfield.glass_border.with_alpha(0.56)
                },
                border_width: if f.selected { 1.45 } else { 1.0 },
                emissive: if f.selected { 0.16 } else { 0.0 },
                hatch_period: 0.0,
            },
        );
        // Left domain rail.
        dl.rounded(
            Rect::new(fr.x + 2.5, fr.y + 5.5, 2.5, (fr.h - 11.0).max(8.0)),
            if f.muted { theme.badges.bypass } else { fcol },
            1.25,
        );
        // Right output port pip.
        dl.quad(
            Rect::new(fc.port_out[0] - 3.0, fc.port_out[1] - 3.0, 6.0, 6.0),
            QuadStyle::solid(if f.muted {
                theme.badges.bypass
            } else {
                fcol.brighten(0.20)
            })
            .with_radius(3.0)
            .with_border(theme.surface.canvas, 1.0),
        );

        let fi = fr.inset(9.0, 5.0);
        let jump_w = if compact { 18.0 } else { 22.0 };
        let ms_w = if compact { 14.0 } else { 17.0 };
        let right_ctrl_w = jump_w + ms_w * 2.0 + 8.0;
        let name_w = (fi.w - right_ctrl_w - 4.0).max(32.0);
        let title_str = if compact {
            f.name.clone()
        } else {
            format!("{} · {}", f.name, f.kind_label)
        };
        draw_mono_text_ui(
            dl,
            Rect::new(fi.x, fi.y, name_w, 15.0),
            &title_str,
            if compact {
                ui.font.micro
            } else {
                ui.font.small
            },
            true,
            if f.muted {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
            ui,
        );

        let mut rx = fi.right() - jump_w;
        let jump_r = Rect::new(rx, fi.y, jump_w, 15.0);
        dl.quad(
            jump_r,
            QuadStyle::solid(if f.selected {
                fcol.with_alpha(0.26)
            } else {
                theme.surface.recessed
            })
            .with_radius(3.5)
            .with_border(
                if f.selected {
                    fcol
                } else {
                    theme.border.subtle
                },
                0.9,
            ),
        );
        draw_mono_text_ui(
            dl,
            jump_r,
            "↵",
            ui.font.micro,
            true,
            if f.selected { fcol } else { theme.text.muted },
            TextAlign::Center,
            ui,
        );
        for (ch, active, col) in [
            ("S", f.solo, theme.accent.warning_key),
            ("M", f.muted, theme.accent.alert),
        ] {
            rx -= ms_w + 2.5;
            let mr = Rect::new(rx, fi.y, ms_w, 15.0);
            dl.quad(
                mr,
                QuadStyle::solid(if active {
                    col.with_alpha(0.26)
                } else {
                    theme.surface.recessed
                })
                .with_radius(3.0)
                .with_border(if active { col } else { theme.border.subtle }, 0.85),
            );
            draw_mono_text_ui(
                dl,
                mr,
                ch,
                ui.font.micro.clamp(7.0, 8.6),
                true,
                if active { col } else { theme.text.muted },
                TextAlign::Center,
                ui,
            );
        }

        // Bottom sub-row: Live stereo/pre-bus meter bar + per-wire Trim gauge + dB readout.
        let meter_y = (fi.bottom() - 14.0).max(fi.y + 16.0);
        let trim_lbl_w = if compact { 40.0 } else { 48.0 };
        let bars_w = (fi.w - trim_lbl_w - 6.0).max(28.0);
        draw_meter_bar(
            dl,
            Rect::new(fi.x, meter_y, bars_w, 6.0),
            MeterBarSpec {
                level_norm: if f.muted { 0.0 } else { f.peak },
                hold_norm: if f.muted { 0.0 } else { f.peak },
                hot: f.peak > CHANNEL_GAIN_UNITY_NORM,
                clipped: false,
            },
            theme,
        );
        if fi.h >= 30.0 {
            draw_norm_gauge(
                dl,
                Rect::new(fi.x, meter_y + 8.0, bars_w, 5.0),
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
        }
        draw_mono_text_ui(
            dl,
            Rect::new(fi.right() - trim_lbl_w, meter_y - 1.0, trim_lbl_w, 14.0),
            &f.trim_label,
            ui.font.micro.clamp(7.2, 8.8),
            true,
            theme.text.secondary,
            TextAlign::Right,
            ui,
        );

        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_BUS_FEEDER,
                index: fc.idx as u32,
            },
            HitShape::Rect(fr),
        );
        anchors.record_rect(LENS_HANDLE_BUS_FEEDER, fc.idx as u32, fr);
        if f.selected {
            focal = fr.center();
        }
    }

    // =========================================================================
    // 2. Center Hub (~36%): Focused Bus Spatial Soundstage Medallion + Serial Inserts
    // =========================================================================
    let east_out_h = if p.sends.is_empty() {
        (east_rect.h * 0.72).clamp(180.0, 320.0)
    } else {
        (east_rect.h * 0.56).clamp(164.0, 276.0)
    };
    let out_card = Rect::new(east_rect.x, east_rect.y, east_rect.w, east_out_h);
    let sends_area = Rect::new(
        east_rect.x,
        out_card.bottom() + 12.0,
        east_rect.w,
        (east_rect.bottom() - out_card.bottom() - 12.0).max(52.0),
    );

    // Precompute Aux Send Satellite card rects so dashed send filaments render underneath hub & cards!
    let send_palette = [
        theme.accent.modulation,
        theme.accent.routing,
        theme.accent.focus,
    ];
    let mut send_cards: Vec<(usize, Rect, Color)> = Vec::new();
    if !p.sends.is_empty() {
        let sends_list_y = sends_area.y + 18.0;
        let sends_list_h = (sends_area.h - 18.0).max(28.0);
        let s_count = p.sends.len().min(4);
        let s_row_h = 38.0_f32.min(
            ((sends_list_h - 6.0 * (s_count.saturating_sub(1) as f32)) / s_count as f32)
                .clamp(28.0, 42.0),
        );
        for (idx, send) in p.sends.iter().take(s_count).enumerate() {
            let sy = sends_list_y + idx as f32 * (s_row_h + 6.0);
            let sr = Rect::new(sends_area.x, sy, sends_area.w, s_row_h);
            let scol = if send.muted {
                theme.badges.bypass
            } else {
                send_palette[idx % send_palette.len()]
            };
            send_cards.push((idx, sr, scol));
        }
    }

    // Draw Curved Dashed Aux Send Filaments out of the Center Hub into Return FX Send Satellite cards!
    for &(idx, sr, scol) in &send_cards {
        let send = &p.sends[idx];
        let tap_y = hub_rect.y + hub_rect.h * (0.62 + idx as f32 * 0.10).min(0.88);
        let p0 = [hub_rect.right(), tap_y];
        let p2 = [sr.x, sr.center()[1]];
        let mid = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5];
        let ctrl = [mid[0] + 10.0, p0[1].min(p2[1]) - 14.0];
        draw_dashed_quad_filament(dl, p0, ctrl, p2, scol, send.selected, send.muted);
    }

    // Precompute serial Inline Insert cards (or Direct Thru capsule) so the main Bus Output cable
    // can be drawn cleanly underneath the cards!
    let chain_top_y = hub_rect.bottom() + 16.0;
    let mut insert_rects: Vec<Rect> = Vec::new();
    let chain_out_port: [f32; 2] = if has_inserts {
        let list_y = chain_top_y + 18.0;
        for idx in 0..chain_count {
            let cy = list_y + idx as f32 * (ins_card_h + 8.0);
            insert_rects.push(Rect::new(
                center_rect.x + 8.0,
                cy,
                center_rect.w - 16.0,
                ins_card_h,
            ));
        }
        let last = insert_rects.last().copied().unwrap_or(hub_rect);
        [last.right(), last.center()[1]]
    } else {
        let thru_w = (center_rect.w * 0.78).clamp(150.0, 260.0);
        let thru_r = Rect::new(
            center_rect.center()[0] - thru_w * 0.5,
            chain_top_y,
            thru_w,
            ins_card_h,
        );
        insert_rects.push(thru_r);
        [thru_r.right(), thru_r.center()[1]]
    };

    // Main Glowing Bus Cable flowing from Center Hub / Insert Chain into East Calibrated Output Stage!
    let out_in_port = [out_card.x, out_card.y + out_card.h * 0.46];
    {
        let span_dx = (out_in_port[0] - chain_out_port[0]).max(22.0);
        let c0 = [chain_out_port[0] + span_dx * 0.50, chain_out_port[1]];
        let c1 = [out_in_port[0] - span_dx * 0.42, out_in_port[1]];
        let out_peak = p.peak_norm[0].max(p.peak_norm[1]);
        draw_confluence_bezier_stream(
            dl,
            chain_out_port,
            c0,
            c1,
            out_in_port,
            if p.muted {
                theme.badges.bypass
            } else {
                role_col
            },
            out_peak,
            p.master_selected,
            p.muted,
        );
    }

    // Vertical serial bus spine linking Center Hub -> Inline Insert Chain!
    let hub_cx = hub_rect.center()[0];
    if let Some(last_ins) = insert_rects.last() {
        dl.polyline(
            &[(hub_cx, hub_rect.bottom()), (hub_cx, last_ins.center()[1])],
            2.4,
            if p.muted {
                theme.badges.bypass.with_alpha(0.45)
            } else {
                role_col.with_alpha(0.75)
            },
            if p.muted { 0.0 } else { 0.18 },
            None,
        );
    }

    // 2a. Focused Bus Spatial Soundstage Hub (`LENS_HANDLE_BUS_CORE`).
    dl.quad_full(
        hub_rect,
        QuadStyle {
            color_top: if p.master_selected {
                theme.tint_surface(role_col, 0.22)
            } else {
                theme.starfield.card_fill_top
            },
            color_bottom: theme.starfield.card_fill_bottom,
            radius: 13.0,
            border_color: if p.master_selected {
                theme.focus_ring(role_col)
            } else {
                role_col.with_alpha(0.55)
            },
            border_width: if p.master_selected { 1.55 } else { 1.1 },
            emissive: if p.master_selected { 0.16 } else { 0.04 },
            hatch_period: 0.0,
        },
    );
    // Summing input pips along the left rim of the Hub.
    for &[px_i, py_i] in &hub_in_ports {
        dl.quad(
            Rect::new(px_i - 2.5, py_i - 2.5, 5.0, 5.0),
            QuadStyle::solid(role_col.brighten(0.22)).with_radius(2.5),
        );
    }
    // Bottom serial output pip on the Hub.
    dl.quad(
        Rect::new(hub_cx - 3.0, hub_rect.bottom() - 3.0, 6.0, 6.0),
        QuadStyle::solid(role_col.brighten(0.22)).with_radius(3.0),
    );

    let hi = hub_rect.inset(12.0, 9.0);
    draw_mono_text_ui(
        dl,
        Rect::new(hi.x, hi.y, hi.w * 0.56, 15.0),
        "BUS SOUNDSTAGE HUB",
        ui.font.micro,
        true,
        if p.master_selected {
            role_col
        } else {
            theme.text.muted
        },
        TextAlign::Left,
        ui,
    );
    let pan_signed = (p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0);
    draw_mono_text_ui(
        dl,
        Rect::new(hi.x + hi.w * 0.56, hi.y, hi.w * 0.44, 15.0),
        &format!(
            "{} · W{:.0}%",
            format_pan_short(pan_signed),
            p.width_norm * 200.0
        ),
        ui.font.micro,
        true,
        role_col,
        TextAlign::Right,
        ui,
    );

    let arc_area = Rect::new(hi.x, hi.y + 18.0, hi.w, (hi.h - 20.0).max(64.0));
    let acx = arc_area.center()[0];
    let base_y = arc_area.bottom() - 14.0;
    let arc_rx = (arc_area.w * 0.44).max(44.0);
    let arc_ry = (arc_area.h * 0.74).max(38.0);

    // Outer semicircular stereo soundstage arc (`L .. C .. R`) + inner `0 dB` unity arc.
    let semi: Vec<(f32, f32)> = (0..=36)
        .map(|i| {
            let a = PI + (i as f32 / 36.0) * PI;
            (acx + arc_rx * a.cos(), base_y + arc_ry * a.sin())
        })
        .collect();
    dl.polyline(
        &semi,
        1.25,
        theme.border.grid_bar.with_alpha(0.60),
        0.0,
        None,
    );
    let unity_arc: Vec<(f32, f32)> = (0..=32)
        .map(|i| {
            let a = PI + (i as f32 / 32.0) * PI;
            (
                acx + arc_rx * CHANNEL_GAIN_UNITY_NORM * a.cos(),
                base_y + arc_ry * CHANNEL_GAIN_UNITY_NORM * a.sin(),
            )
        })
        .collect();
    dl.polyline(
        &unity_arc,
        1.0,
        theme.meter.zero_db.with_alpha(0.32),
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
    for (lbl, lx, align) in [
        ("L100", arc_area.x, TextAlign::Left),
        ("C", acx - 12.0, TextAlign::Center),
        ("R100", arc_area.right() - 32.0, TextAlign::Right),
    ] {
        draw_mono_text_ui(
            dl,
            Rect::new(
                lx,
                base_y - 11.0,
                if lbl == "C" { 24.0 } else { 32.0 },
                12.0,
            ),
            lbl,
            ui.font.micro.clamp(7.2, 8.8),
            false,
            theme.text.muted,
            align,
            ui,
        );
    }

    let puck_x =
        (acx + pan_signed * arc_rx * 0.82).clamp(arc_area.x + 28.0, arc_area.right() - 28.0);
    let puck_y =
        (base_y - arc_ry * p.gain_norm.clamp(0.18, 0.88)).clamp(arc_area.y + 24.0, base_y - 18.0);
    let bus_core_tag = if p.role == BusRole::Return && p.feeders.is_empty() {
        "RET".to_string()
    } else {
        format!("{} ch", p.feeders.len())
    };
    let hub_med_r = if p.master_selected { 18.5 } else { 16.5 };
    draw_living_stereo_medallion(
        dl,
        [puck_x, puck_y],
        hub_med_r,
        p.width_norm * 2.0,
        arc_area.w * 0.38,
        role_col,
        &bus_core_tag,
        p.muted,
        p.solo,
        p.master_selected,
        p.peak_norm,
        p.peak_hold_norm,
        p.hot,
        p.clipped,
        ui,
        theme,
    );

    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_BUS_CORE,
            index: 0,
        },
        HitShape::Rect(hub_rect),
    );
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
        HitShape::Circle {
            center: [puck_x, puck_y],
            radius: hub_med_r + 8.0,
        },
    );
    anchors.record_anchor(LENS_HANDLE_BUS_CORE, 0, hub_rect, [puck_x, puck_y]);
    anchors.record_circle(LENS_HANDLE_2D_POINT, 0, [puck_x, puck_y], hub_med_r + 8.0);
    if p.master_selected {
        focal = [puck_x, puck_y];
    }

    // 2b. Serial Inline Insert Chain Cards (`LENS_HANDLE_BUS_INSERT`).
    if !has_inserts {
        if let Some(&thru_r) = insert_rects.first() {
            dl.quad(
                thru_r,
                QuadStyle::gradient(
                    theme.starfield.card_fill_top,
                    theme.starfield.card_fill_bottom,
                )
                .with_radius(8.5)
                .with_border(role_col.with_alpha(0.45), 1.0),
            );
            dl.quad(
                Rect::new(thru_r.right() - 3.0, thru_r.center()[1] - 3.0, 6.0, 6.0),
                QuadStyle::solid(role_col.brighten(0.20)).with_radius(3.0),
            );
            draw_mono_text_ui(
                dl,
                thru_r.inset(8.0, 4.0),
                "DIRECT THRU · Patch FX East to Insert",
                ui.font.micro,
                false,
                theme.text.secondary,
                TextAlign::Center,
                ui,
            );
        }
    } else {
        draw_mono_text_ui(
            dl,
            Rect::new(center_rect.x + 8.0, chain_top_y, center_rect.w * 0.66, 15.0),
            &format!("SERIAL INSERT CHAIN · {}", p.inserts.len()),
            ui.font.micro,
            true,
            theme.text.muted,
            TextAlign::Left,
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                center_rect.x + center_rect.w * 0.66,
                chain_top_y,
                center_rect.w * 0.34 - 8.0,
                15.0,
            ),
            "↵ Dive FX",
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Right,
            ui,
        );

        for (idx, (&cr, ins)) in insert_rects.iter().zip(p.inserts.iter()).enumerate() {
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
                    color_top: if ins.selected {
                        theme.tint_surface(icol, 0.38)
                    } else {
                        theme.tint_surface(icol, 0.18)
                    },
                    color_bottom: theme.starfield.card_fill_bottom,
                    radius: 8.5,
                    border_color: if ins.selected {
                        theme.focus_ring(icol)
                    } else {
                        icol.with_alpha(0.62)
                    },
                    border_width: if ins.selected { 1.5 } else { 1.1 },
                    emissive: if ins.selected { 0.22 } else { 0.04 },
                    hatch_period: 0.0,
                },
            );
            // Serial top input pip (and right output pip on final insert).
            dl.quad(
                Rect::new(hub_cx - 2.5, cr.y - 2.5, 5.0, 5.0),
                QuadStyle::solid(icol.brighten(0.22)).with_radius(2.5),
            );
            if idx + 1 == insert_rects.len() {
                dl.quad(
                    Rect::new(cr.right() - 3.0, cr.center()[1] - 3.0, 6.0, 6.0),
                    QuadStyle::solid(role_col.brighten(0.22)).with_radius(3.0),
                );
            }

            let ci = cr.inset(10.0, 6.0);
            draw_mono_text_ui(
                dl,
                Rect::new(ci.x, ci.y, ci.w * 0.62, 16.0),
                &ins.name,
                ui.font.small,
                true,
                if ins.bypassed {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                ui,
            );
            let badge_txt = if ins.bypassed {
                "BYP".to_string()
            } else if ins.gr_db > 0.1 {
                format!("GR -{:.1} dB", ins.gr_db)
            } else {
                ins.kind_label.clone()
            };
            draw_mono_text_ui(
                dl,
                Rect::new(ci.x + ci.w * 0.62, ci.y, ci.w * 0.38, 16.0),
                &badge_txt,
                ui.font.micro,
                true,
                icol,
                TextAlign::Right,
                ui,
            );

            let vis_y = ci.y + 20.0;
            let vis_h = (ci.bottom() - vis_y).max(9.0);
            if ins.gr_db > 0.05 || matches!(ins.kind_label.as_str(), "Compressor" | "Limiter") {
                GrMeter::new(ins.gr_db, ins.gr_db)
                    .orientation(MeterOrientation::Horizontal)
                    .draw(
                        dl,
                        Rect::new(ci.x, vis_y + 1.5, ci.w, vis_h.min(9.5)),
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
            anchors.record_rect(LENS_HANDLE_BUS_INSERT, idx as u32, cr);
            if ins.selected {
                focal = cr.center();
            }
        }
    }

    // =========================================================================
    // 3. East / South-East (~30%): Calibrated Output Stage + Return FX Send Satellites
    // =========================================================================
    dl.quad_full(
        out_card,
        QuadStyle {
            color_top: theme.starfield.card_fill_top,
            color_bottom: theme.starfield.card_fill_bottom,
            radius: 11.0,
            border_color: if p.master_selected {
                theme.focus_ring(role_col)
            } else {
                theme.starfield.glass_border.with_alpha(0.56)
            },
            border_width: if p.master_selected { 1.4 } else { 1.0 },
            emissive: if p.master_selected { 0.10 } else { 0.0 },
            hatch_period: 0.0,
        },
    );
    // Input port pip on the left edge of `out_card`.
    dl.quad(
        Rect::new(out_in_port[0] - 3.0, out_in_port[1] - 3.0, 6.0, 6.0),
        QuadStyle::solid(role_col.brighten(0.22)).with_radius(3.0),
    );

    let oi = out_card.inset(12.0, 9.0);
    draw_mono_text_ui(
        dl,
        Rect::new(oi.x, oi.y, oi.w * 0.66, 15.0),
        "BUS OUTPUT STAGE",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let mut orx = oi.right();
    for (ch, active, bcol) in [
        ("S", p.solo, theme.accent.warning_key),
        ("M", p.muted, theme.accent.alert),
    ] {
        orx -= 17.0;
        let mr = Rect::new(orx, oi.y, 17.0, 15.0);
        dl.quad(
            mr,
            QuadStyle::solid(if active {
                bcol.with_alpha(0.26)
            } else {
                theme.surface.recessed
            })
            .with_radius(3.0)
            .with_border(if active { bcol } else { theme.border.subtle }, 0.85),
        );
        draw_mono_text_ui(
            dl,
            mr,
            ch,
            ui.font.micro.clamp(7.0, 8.6),
            true,
            if active { bcol } else { theme.text.muted },
            TextAlign::Center,
            ui,
        );
        orx -= 3.0;
    }

    let dest_h = 24.0;
    let fader_zone = Rect::new(oi.x, oi.y + 20.0, oi.w, (oi.h - dest_h - 28.0).max(76.0));
    let m_w = (fader_zone.w * 0.52).clamp(68.0, 118.0);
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
        p.master_selected,
        0,
        anchors,
        ui,
        theme,
    );

    // Clickable `→ Destination` routing pill (`LENS_HANDLE_BUS_DESTINATION`).
    let dest_rect = Rect::new(oi.x, oi.bottom() - dest_h, oi.w, dest_h);
    let dest_lbl = format!("→ {}", p.destination_label.unwrap_or("Master Out"));
    let mut dest_st = PillStyle::subtle(theme);
    dest_st.font_size = ui.font.caption;
    dest_st.radius = dest_h * 0.5;
    dest_st.fill = theme.accent.playhead.with_alpha(0.16);
    dest_st.border = theme.accent.playhead.with_alpha(0.62);
    dest_st.text_color = theme.accent.playhead;
    dest_st.bold = true;
    draw_pill_ui(dl, dest_rect, &dest_lbl, dest_st, ui);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_BUS_DESTINATION,
            index: 0,
        },
        HitShape::Rect(dest_rect),
    );
    anchors.record_rect(LENS_HANDLE_BUS_DESTINATION, 0, dest_rect);

    // South-East: Return FX Send Satellite Cards (`LENS_HANDLE_SEND_BAR`).
    draw_mono_text_ui(
        dl,
        Rect::new(sends_area.x + 2.0, sends_area.y, sends_area.w - 4.0, 15.0),
        &format!("AUX FX SENDS · {}", p.sends.len()),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    if send_cards.is_empty() {
        let empty_sr = Rect::new(sends_area.x, sends_area.y + 18.0, sends_area.w, 34.0);
        dl.quad(
            empty_sr,
            QuadStyle::gradient(
                theme.starfield.card_fill_top,
                theme.starfield.card_fill_bottom,
            )
            .with_radius(7.5)
            .with_border(theme.border.subtle, 0.9),
        );
        draw_mono_text_ui(
            dl,
            empty_sr.inset(8.0, 4.0),
            "No Aux FX Sends Patched",
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    } else {
        for &(idx, sr, scol) in &send_cards {
            let send = &p.sends[idx];
            dl.quad_full(
                sr,
                QuadStyle {
                    color_top: if send.selected {
                        theme.tint_surface(scol, 0.34)
                    } else {
                        theme.starfield.card_fill_top
                    },
                    color_bottom: theme.starfield.card_fill_bottom,
                    radius: 8.0,
                    border_color: if send.selected {
                        theme.focus_ring(scol)
                    } else {
                        scol.with_alpha(0.55)
                    },
                    border_width: if send.selected { 1.45 } else { 1.0 },
                    emissive: if send.selected { 0.18 } else { 0.0 },
                    hatch_period: 0.0,
                },
            );
            // Left send filament landing pip.
            dl.quad(
                Rect::new(sr.x - 2.5, sr.center()[1] - 2.5, 5.0, 5.0),
                QuadStyle::solid(scol.brighten(0.20)).with_radius(2.5),
            );

            let s_in = sr.inset(8.0, 4.5);
            let tag_str = if send.muted {
                "MUTE"
            } else if send.post_fader {
                "POST"
            } else {
                "PRE"
            };
            let right_w = 76.0_f32.min(s_in.w * 0.48);
            draw_mono_text_ui(
                dl,
                Rect::new(s_in.x, s_in.y, (s_in.w - right_w - 4.0).max(24.0), 14.0),
                &send.target_name,
                ui.font.micro,
                true,
                if send.muted {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(s_in.right() - right_w, s_in.y, right_w, 14.0),
                &format!("{} {tag_str}", send.amount_label),
                ui.font.micro.clamp(7.4, 9.0),
                true,
                scol,
                TextAlign::Right,
                ui,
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
            anchors.record_rect(LENS_HANDLE_SEND_BAR, idx as u32, sr);
            if send.selected {
                focal = sr.center();
            }
        }
    }

    draw_mono_text_ui(
        dl,
        footer_rect,
        "h/l Select Feeder / Hub / Insert / Send · k/j Level · Shift+h/l Pan · [/] Width · p Pre/Post · Enter Dive · f Flash",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );

    focal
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
    anchors: &mut LensAnchorRegistry,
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
    draw_mono_text_ui(
        dl,
        Rect::new(cx - 72.0, cy - 14.0, 144.0, 26.0),
        value_label,
        ui.font.title * 1.2,
        true,
        theme.text.primary,
        TextAlign::Center,
        ui,
    );
    draw_mono_text_ui(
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
        ui,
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
    anchors.record_circle(LENS_HANDLE_FADER, 0, [cx, cy], rad + 8.0);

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
    draw_mono_text_ui(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        &format!("MODULATION FAN-OUT ({} TARGETS)", targets.len()),
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let list_y = ri.y + 26.0;
    if targets.is_empty() {
        draw_mono_text_ui(
            dl,
            Rect::new(ri.x, list_y, ri.w, 48.0),
            "No parameter targets bound yet — press [W] -> [m] on any parameter to bind.",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            ui,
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
            draw_mono_text_ui(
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
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(ti.x + ti.w * 0.72, ti.y, ti.w * 0.28, 16.0),
                &format!("{:+.0}%", t.amount * 100.0),
                ui.font.caption,
                true,
                col,
                TextAlign::Right,
                ui,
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
            anchors.record_rect(LENS_HANDLE_MACRO_TARGET, idx as u32, rr);
        }
    }

    [cx, cy]
}

fn draw_split_zone_matrix(
    dl: &mut DisplayList,
    body: Rect,
    zones: &[cadence_app::view::SplitZoneView],
    accent: Color,
    anchors: &mut LensAnchorRegistry,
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
    draw_mono_text_ui(
        dl,
        Rect::new(ki.x, ki.y, ki.w, 15.0),
        "KEY-RANGE ZONE MAP (C-1 .. G9)",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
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
        draw_mono_text_ui(
            dl,
            pads_rect,
            "No Split event routes patched — connect East to voice rigs to build drum pads / key zones.",
            ui.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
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
        draw_mono_text_ui(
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
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(pi.x, pi.y + 20.0, pi.w, 16.0),
            &format!("{} · vel {}", z.key_range_label, z.vel_range_label),
            ui.font.caption,
            false,
            accent,
            TextAlign::Left,
            ui,
        );
        if let Some(choke) = z.choke_group {
            let lbl = format!("Choke {choke}");
            let st = PillStyle::badge(theme.accent.warning_key, theme);
            let cw = measure_pill_width_ui(&lbl, st, ui);
            draw_pill_ui(
                dl,
                Rect::new(pi.x, pi.bottom() - 18.0, cw, 18.0),
                &lbl,
                st,
                ui,
            );
        }
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_PAD_ZONE,
                index: idx as u32,
            },
            HitShape::Rect(pr),
        );
        anchors.record_rect(LENS_HANDLE_PAD_ZONE, idx as u32, pr);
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

    #[test]
    fn lens_anchor_registry_resolves_exact_element_centers_and_flash_overlay() {
        let mut reg = LensAnchorRegistry::default();
        let med = [420.0, 310.0];
        let ins_rect = Rect::new(610.0, 280.0, 118.0, 20.0);
        reg.record_circle(LENS_HANDLE_BUS_STRIP, 1, med, 23.0);
        reg.record_rect(LENS_HANDLE_BUS_INSERT, 8, ins_rect);

        assert_eq!(
            reg.get((LENS_HANDLE_BUS_STRIP, 1)).map(|(_, c)| c),
            Some(med)
        );
        assert_eq!(
            reg.get((LENS_HANDLE_BUS_INSERT, 8)).map(|(_, c)| c),
            Some(ins_rect.center())
        );

        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let stage = Rect::new(140.0, 90.0, 1160.0, 700.0);
        let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        let badges = vec![
            LensFlashBadgeView {
                tag: "sa".to_string(),
                label: "Synth Bus".to_string(),
                target_kind: LENS_HANDLE_BUS_STRIP,
                target_index: 1,
                prefix_matched: true,
            },
            LensFlashBadgeView {
                tag: "d".to_string(),
                label: "Synth Duck".to_string(),
                target_kind: LENS_HANDLE_BUS_INSERT,
                target_index: 8,
                prefix_matched: false,
            },
        ];
        let before =
            dl.base.commands.len() + dl.base_float.commands.len() + dl.overlay.commands.len();
        draw_lens_flash_overlay(&mut dl, stage, &badges, &reg, &ui, &theme);
        let after =
            dl.base.commands.len() + dl.base_float.commands.len() + dl.overlay.commands.len();
        assert!(
            after > before,
            "flash overlay must emit tag badge draw commands"
        );
        assert!(dl.first_missing_glyph().is_none());
    }
}
