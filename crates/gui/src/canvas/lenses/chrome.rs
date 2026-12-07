//! Shared Lens chrome, header, flash badges, calibrated axes, plot curves, 2D handles,
//! leader-tethered pill placement, and `&UiMetrics`-scaled parameter rows.

use super::geometry::{
    lens_header_height, DSP_PLOT_X_GUTTER_H_PX, DSP_PLOT_Y_GUTTER_W_PX, LENS_HANDLE_HIT_R_PX,
};
use super::LensAnchorRegistry;
use crate::canvas::corner_moons::corner_moon_rect;
use crate::display::{build_curve_pts, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_dashed_segment, draw_mono_text_ui, draw_pill_ui, measure_pill_width_ui,
    mono_text_width_ui, PillStyle,
};
use crate::widgets::studio::{MeterOrientation, Oscilloscope, StereoMeter};
use cadence_app::lens::dsp_eval::{BODE_MAX_HZ, BODE_MIN_HZ};
use cadence_app::view::prelude::{LensHandle, MoonCorner};
use cadence_app::view::{DspPlotKind, DspPlotView, LensFlashBadgeView, LensView};

const FLASH_BADGE_MIN_H_PX: f32 = 18.0;
const FLASH_BADGE_MIN_W_PX: f32 = 22.0;
const FLASH_DIM_ALPHA: f32 = 0.22;
const STAGE_PANEL_RADIUS_PX: f32 = 10.0;

/// Draw a dashed straight line segment cleanly between `a` and `b`.
#[inline]
pub fn draw_dashed_line(
    dl: &mut DisplayList,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: Color,
    dash_px: f32,
    gap_px: f32,
) {
    draw_dashed_segment(dl, a, b, width, color, dash_px, gap_px, 0.0);
}

/// Draw a delicate dashed rectangular perimeter (used for pitched sibling ghost capsules).
#[inline]
pub fn draw_dashed_rect_outline(
    dl: &mut DisplayList,
    rect: Rect,
    color: Color,
    stroke_w: f32,
    dash_px: f32,
    gap_px: f32,
) {
    crate::widgets::primitives::draw_dashed_rect_outline(
        dl, rect, stroke_w, color, dash_px, gap_px,
    );
}

/// Draw the unified dark glass plot/stage card inside a full-stage Lens.
#[inline]
pub fn draw_lens_stage_frame(dl: &mut DisplayList, stage_rect: Rect, theme: &Theme) {
    dl.quad(
        stage_rect,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(STAGE_PANEL_RADIUS_PX)
            .with_border(theme.starfield.glass_border.with_alpha(0.55), 1.0),
    );
}

/// Draw a centered empty-state message card/panel (`framed == true` draws a recessed panel border).
pub fn draw_empty_state_card(
    dl: &mut DisplayList,
    rect: Rect,
    message: &str,
    framed: bool,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    if framed {
        dl.panel(
            rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.panel,
            1.0,
            0.0,
        );
    }
    draw_mono_text_ui(
        dl,
        rect.inset(8.0, 4.0),
        message,
        ui.font.small,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );
}

/// Render the Lens top header bar (`← Back to Map`, category badge, title, `[f] FLASH`, and `[e] Sculpt`),
/// co-emitting explicit [`HitTarget::LensHandle`] regions for both `LENS_HANDLE_CLOSE` and `LENS_HANDLE_SCULPT`.
pub fn draw_lens_header(
    dl: &mut DisplayList,
    header: Rect,
    lens: &LensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let pill_h = ui.pill_h.clamp(21.0, (header.h - 8.0).max(21.0));
    let pill_y = header.y + (header.h - pill_h) * 0.5;
    let mut lx = header.x + 14.0;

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
        HitTarget::LensHandle(LensHandle::Close),
        HitShape::Rect(close_rect),
    );
    anchors.record_rect(LensHandle::Close, close_rect);
    lx += close_w + 10.0;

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
        Rect::new(lx, pill_y + 1.5, sub_w, (pill_h - 3.0).max(16.0)),
        &badge_lbl,
        sub_st,
        ui,
    );
    lx += sub_w + 10.0;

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
    dl.push_hit(
        HitTarget::LensHandle(LensHandle::Sculpt),
        HitShape::Rect(sculpt_rect),
    );
    anchors.record_rect(LensHandle::Sculpt, sculpt_rect);
    let mut right_limit = sculpt_rect.x;

    if !lens.flash_badges.is_empty() {
        let flash_lbl = "[f] FLASH · Shift=Dive";
        let mut fst = PillStyle::solid_accent(theme.accent.warning_key, 0.25, theme);
        fst.font_size = ui.font.micro;
        fst.pad_x = 8.5;
        fst.radius = pill_h * 0.5;
        let fw = measure_pill_width_ui(flash_lbl, fst, ui);
        if right_limit - fw - 8.0 > lx + 80.0 {
            let frect = Rect::new(
                right_limit - fw - 8.0,
                pill_y + 1.0,
                fw,
                (pill_h - 2.0).max(16.0),
            );
            draw_pill_ui(dl, frect, flash_lbl, fst, ui);
            right_limit = frect.x;
        }
    }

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

// =============================================================================
// Shared `f`-Flash Tag Capsule & Candidate Non-Overlapping Pill Placement
// =============================================================================

/// Measure a `[tag]` `f`-Flash capsule `(width, height)` scaled cleanly by `ui.font.micro`.
#[inline]
pub fn measure_flash_tag_capsule(tag: &str, ui: &UiMetrics) -> (String, f32, f32) {
    let tag_txt = format!("[{tag}]");
    let bw = (mono_text_width_ui(&tag_txt, ui.font.micro, ui) + 10.0).max(FLASH_BADGE_MIN_W_PX);
    let bh = (ui.line_height(ui.font.micro) + 4.0)
        .round()
        .max(FLASH_BADGE_MIN_H_PX);
    (tag_txt, bw, bh)
}

/// Draw a single glowing amber/gold `f`-Flash `[tag]` badge capsule (shared between Lens handles
/// and tucked Corner Moon badges).
pub fn draw_flash_tag_capsule(
    dl: &mut DisplayList,
    rect: Rect,
    tag_txt: &str,
    prefix_matched: bool,
    is_active: bool,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let alpha_scale = if is_active { 1.0 } else { FLASH_DIM_ALPHA };
    let flash_col = if prefix_matched {
        theme.accent.edit
    } else {
        theme.accent.warning_key
    };

    if is_active {
        let glow_r = (rect.w.max(rect.h) * 0.72).max(12.0);
        let [gcx, gcy] = rect.center();
        dl.quad(
            Rect::new(gcx - glow_r, gcy - glow_r, glow_r * 2.0, glow_r * 2.0),
            QuadStyle::radial_glow(
                flash_col.with_alpha(if prefix_matched { 0.42 } else { 0.24 }),
                glow_r,
                0.0,
            ),
        );
    }

    let fill_top = if prefix_matched {
        flash_col
    } else {
        theme
            .surface
            .overlay
            .mix(flash_col, if theme.is_light() { 0.22 } else { 0.28 })
            .with_alpha(0.96 * alpha_scale)
    };
    let fill_bot = if prefix_matched {
        flash_col.scale_rgb(0.88)
    } else {
        theme.surface.recessed.with_alpha(0.96 * alpha_scale)
    };
    let text_col = if prefix_matched {
        theme.text.inverted
    } else {
        flash_col.with_alpha(alpha_scale)
    };

    dl.quad_full(
        rect,
        QuadStyle {
            color_top: fill_top,
            color_bottom: fill_bot,
            radius: 5.0,
            border_color: flash_col.with_alpha(0.95 * alpha_scale),
            border_width: if prefix_matched { 1.6 } else { 1.25 },
            emissive: if prefix_matched {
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
        rect.inset(2.0, 0.0),
        tag_txt,
        ui.font.micro,
        true,
        text_col,
        TextAlign::Center,
        ui,
    );
}

/// Place a `(w, h)` pill inside `bounds` using candidate `(x, y)` positions, choosing the first
/// non-overlapping candidate or the minimum-overlap/closest fallback.
pub fn place_non_overlapping_pill(
    size: (f32, f32),
    anchor: [f32; 2],
    candidates: &[(f32, f32)],
    bounds: Rect,
    obstacles: &[Rect],
    placed: &[Rect],
) -> Rect {
    let (w, h) = size;
    let min_x = bounds.x;
    let max_x = (bounds.right() - w).max(min_x);
    let min_y = bounds.y;
    let max_y = (bounds.bottom() - h).max(min_y);

    let default_pos = candidates
        .first()
        .copied()
        .unwrap_or((anchor[0] - w * 0.5, anchor[1] - h * 0.5));
    let mut best_rect = Rect::new(
        default_pos.0.clamp(min_x, max_x),
        default_pos.1.clamp(min_y, max_y),
        w,
        h,
    );
    let mut best_score = f32::INFINITY;

    for &(cx_try, cy_try) in candidates {
        let cand = Rect::new(cx_try.clamp(min_x, max_x), cy_try.clamp(min_y, max_y), w, h);
        let mut penalty = 0.0_f32;
        for ob in obstacles {
            let inter = cand.intersect(*ob);
            if !inter.is_empty() {
                penalty += 12_000.0 + inter.w * inter.h;
            }
        }
        for pl in placed {
            let inter = cand.intersect(pl.expand(2.5));
            if !inter.is_empty() {
                penalty += 6_000.0 + inter.w * inter.h;
            }
        }
        if penalty == 0.0 {
            return cand;
        }
        let [ccx, ccy] = cand.center();
        let score = penalty + (ccx - anchor[0]).hypot(ccy - anchor[1]);
        if score < best_score {
            best_score = score;
            best_rect = cand;
        }
    }
    best_rect
}

/// Draw a leader line / dashed tether from `anchor` (with clearance `anchor_r`) to `pill_rect`
/// whenever the pill was displaced past `min_dist_px`.
pub fn draw_pill_tether(
    dl: &mut DisplayList,
    anchor: [f32; 2],
    anchor_r: f32,
    pill_rect: Rect,
    min_dist_px: f32,
    dashed: bool,
    color: Color,
) {
    let [pcx, pcy] = pill_rect.center();
    let dist = (pcx - anchor[0]).hypot(pcy - anchor[1]);
    if dist <= min_dist_px {
        return;
    }
    let ux = (pcx - anchor[0]) / dist.max(1.0);
    let uy = (pcy - anchor[1]) / dist.max(1.0);
    let p0 = [
        anchor[0] + ux * (anchor_r + 1.5).min(dist * 0.5),
        anchor[1] + uy * (anchor_r + 1.5).min(dist * 0.5),
    ];
    let p1 = if anchor_r > 0.0 {
        [
            pcx.clamp(pill_rect.x + 6.0, pill_rect.right() - 6.0),
            if pcy < anchor[1] {
                pill_rect.bottom()
            } else {
                pill_rect.y
            },
        ]
    } else {
        [pcx, pcy]
    };
    if dashed {
        draw_dashed_line(dl, p0, p1, 0.95, color, 3.0, 3.0);
    } else {
        dl.polyline(&[(p0[0], p0[1]), (p1[0], p1[1])], 1.05, color, 0.0, None);
    }
}

/// Stamp Lens-local `f`-Flash tag capsules directly onto matching `(target_kind, target_index)`
/// handles inside `stage`.
pub fn draw_lens_flash_overlay(
    dl: &mut DisplayList,
    stage: Rect,
    badges: &[LensFlashBadgeView],
    anchors: &LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let any_prefix_active = badges.iter().any(|b| b.prefix_matched);
    let safe_full = stage.inset(6.0, 6.0);
    let hdr_h = lens_header_height(ui);
    let bounds = Rect::new(
        safe_full.x,
        safe_full.y + hdr_h - 4.0,
        safe_full.w,
        (safe_full.h - hdr_h + 4.0).max(24.0),
    );
    let mut placed: Vec<Rect> = Vec::with_capacity(badges.len());

    for badge in badges {
        if matches!(badge.handle, LensHandle::CornerMoon(_)) {
            continue;
        }
        let Some((target_bounds, target_center)) = anchors.get(badge.handle) else {
            continue;
        };

        let is_active = !any_prefix_active || badge.prefix_matched;
        let (tag_txt, bw, bh) = measure_flash_tag_capsule(&badge.tag, ui);

        let (pref_x, pref_y) = if target_bounds.w <= 52.0 {
            (
                target_center[0] - bw * 0.5,
                (target_bounds.y - bh * 0.45).min(target_center[1] - bh * 0.5),
            )
        } else if target_bounds.x - bw - 5.0 >= bounds.x + 8.0 {
            (target_bounds.x - bw - 4.0, target_center[1] - bh * 0.5)
        } else {
            (
                target_bounds.right() - bw - 2.0,
                target_bounds.y - bh * 0.55,
            )
        };

        let candidates: [(f32, f32); 7] = [
            (pref_x, pref_y),
            (pref_x, pref_y - (bh + 3.0)),
            (pref_x, pref_y + bh + 3.0),
            (pref_x + bw + 4.0, pref_y),
            (pref_x - (bw + 4.0), pref_y),
            (pref_x + bw * 0.6, pref_y - (bh + 3.0)),
            (pref_x - bw * 0.6, pref_y + bh + 3.0),
        ];
        let chosen =
            place_non_overlapping_pill((bw, bh), target_center, &candidates, bounds, &[], &placed);
        draw_flash_tag_capsule(
            dl,
            chosen,
            &tag_txt,
            badge.prefix_matched,
            is_active,
            ui,
            theme,
        );
        placed.push(chosen);
    }
}

/// Stamp `[1]..[4]` `f`-Flash badges directly on the 4 tucked Corner Moons in `workspace`.
pub fn draw_corner_moon_flash_badges(
    dl: &mut DisplayList,
    workspace: Rect,
    badges: &[LensFlashBadgeView],
    ui: &UiMetrics,
    theme: &Theme,
) {
    let any_prefix_active = badges.iter().any(|b| b.prefix_matched);
    for badge in badges {
        let LensHandle::CornerMoon(corner) = badge.handle else {
            continue;
        };
        let moon = corner_moon_rect(workspace, corner, true, ui);
        if moon.is_empty() {
            continue;
        }
        let is_active = !any_prefix_active || badge.prefix_matched;
        let (tag_txt, bw, bh) = measure_flash_tag_capsule(&badge.tag, ui);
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
        draw_flash_tag_capsule(
            dl,
            Rect::new(bx, by, bw, bh),
            &tag_txt,
            badge.prefix_matched,
            is_active,
            ui,
            theme,
        );
    }
}

// =============================================================================
// Unified DSP Top Status / Discrete Mode Bar, Calibrated Axes, Curves & 2D Handles
// =============================================================================

/// Render the cohesive top status & discrete mode pill bar (`26 px`) shared across
/// ALL 5 DSP Lenses (`BodeEq`, `Oscilloscope`, `TransferGr`, `SpaceTapModal`, and `AdsrCurve`):
/// quiet read-only telemetry readouts on the left, discrete mode selector pills + reference/audition
/// badges on the right. Secondary parameter sculpting lives exclusively on the `e` Sculpt Radial.
#[allow(clippy::too_many_arguments)]
pub fn draw_dsp_top_param_bar(
    dl: &mut DisplayList,
    top_bar: Rect,
    dsp: &DspPlotView,
    audition_active: bool,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let pill_h = 22.0_f32.min(top_bar.h);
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
                Rect::new(right_limit, pill_y + 1.0, aw, (pill_h - 2.0).max(16.0)),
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
                Rect::new(right_limit, pill_y + 1.0, rw, (pill_h - 2.0).max(16.0)),
                ref_lbl,
                rst,
                ui,
            );
            right_limit -= 5.0;
        }
    }

    // Discrete right-hand mode selector pills for `Filter` (`5:LP6..1:LP24`) and `Drive` (`3:Fold..1:Tape`).
    let mode_specs: &[(&str, &[&str], u32)] = match dsp.kind {
        DspPlotKind::Filter => &[
            ("5:LP6", &["LP 6dB", "LowPass6"], 4),
            ("4:HP12", &["High-pass", "HighPass"], 2),
            ("3:BP12", &["Band-pass", "BandPass"], 1),
            ("2:Acid LP", &["Acid LP", "AcidLowPass"], 3),
            ("1:LP24", &["Low-pass", "LowPass"], 0),
        ],
        DspPlotKind::Drive => &[
            ("3:Fold", &["Fold"], 2),
            ("2:Hard", &["Hard Clip", "HardClip"], 1),
            ("1:Tape", &["Tape"], 0),
        ],
        _ => &[],
    };
    if !mode_specs.is_empty() {
        let active_mode = dsp
            .params
            .first()
            .map(|p| p.value_label.as_str())
            .or_else(|| dsp.readouts.first().map(String::as_str))
            .unwrap_or("");
        for &(lbl, matchers, mode_idx) in mode_specs {
            let active = matchers.iter().any(|m| active_mode.eq_ignore_ascii_case(m));
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro;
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
            if right_limit - pw < top_bar.x + 140.0 {
                break;
            }
            right_limit -= pw;
            let pr = Rect::new(right_limit, pill_y, pw, pill_h);
            draw_pill_ui(dl, pr, lbl, st, ui);
            let handle = LensHandle::FilterMode(mode_idx as usize);
            dl.push_hit(HitTarget::LensHandle(handle), HitShape::Rect(pr));
            anchors.record_rect(handle, pr);
            right_limit -= 5.0;
        }
    }

    // Quiet read-only telemetry badges (never a clickable parameter-row strip).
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
}

/// Draw calibrated horizontal Y-axis gridlines and right-aligned gutter tick labels (shared 7× SPOT).
pub fn draw_y_axis_ticks(
    dl: &mut DisplayList,
    plot: Rect,
    gutter_x: f32,
    gutter_w: f32,
    ticks: &[(&str, f32)],
    ui: &UiMetrics,
    theme: &Theme,
) {
    let label_h = ui.line_height(ui.font.nano).max(12.0);
    for &(lbl, norm) in ticks {
        let gy = plot.bottom() - plot.h * norm.clamp(0.0, 1.0);
        let is_zero = matches!(lbl, "0" | "0dB" | "0.0" | "0%" | "0.00");
        let is_ref = is_zero || matches!(lbl, "100%" | "1.00");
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
            Rect::new(gutter_x, gy - label_h * 0.5, gutter_w, label_h),
            lbl,
            ui.font.nano,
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
}

/// Draw calibrated logarithmic frequency X-axis gridlines & labels (`BODE_MIN_HZ .. BODE_MAX_HZ`).
pub fn draw_log_hz_x_axis(dl: &mut DisplayList, plot: Rect, ui: &UiMetrics, theme: &Theme) {
    let log_span = (BODE_MAX_HZ / BODE_MIN_HZ).ln();
    for (hz, lbl) in [
        (30.0_f32, "30Hz"),
        (100.0, "100Hz"),
        (300.0, "300Hz"),
        (1_000.0, "1k"),
        (3_000.0, "3k"),
        (10_000.0, "10k"),
    ] {
        let u = ((hz / BODE_MIN_HZ).ln() / log_span).clamp(0.0, 1.0);
        let gx = plot.x + plot.w * u;
        dl.fill(
            Rect::new(gx, plot.y, 1.0, plot.h),
            theme.border.grid_step.with_alpha(0.50),
        );
        draw_mono_text_ui(
            dl,
            Rect::new(gx - 22.0, plot.bottom() + 4.0, 44.0, 14.0),
            lbl,
            ui.font.nano,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }
}

/// Draw dual-cycle `0° .. 720°` phase X-axis gridlines & labels (`Oscilloscope` & `Lfo`).
pub fn draw_phase_deg_x_axis(dl: &mut DisplayList, plot: Rect, ui: &UiMetrics, theme: &Theme) {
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
            ui.font.nano,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }
}

/// Draw calibrated linear X-axis vertical gridlines and centered labels (`TransferGr`, etc.).
pub fn draw_linear_x_axis_ticks(
    dl: &mut DisplayList,
    plot: Rect,
    ticks: &[(&str, f32)],
    ui: &UiMetrics,
    theme: &Theme,
) {
    for &(lbl, norm) in ticks {
        let gx = plot.x + plot.w * norm.clamp(0.0, 1.0);
        let is_zero = matches!(lbl, "0dB" | "0.0" | "C");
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
            ui.font.nano,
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
}

/// Draw optional modulation/reference polyline + glowing primary analytical curve + fill under-wash.
pub fn draw_plot_curves(
    dl: &mut DisplayList,
    plot: Rect,
    reference_samples: &[[f32; 2]],
    curve_samples: &[[f32; 2]],
    accent: Color,
    fill_base_y: f32,
    theme: &Theme,
) {
    if reference_samples.len() >= 2 {
        let ref_pts = build_curve_pts(plot, reference_samples);
        if ref_pts.len() >= 2 {
            dl.polyline(
                &ref_pts,
                1.85,
                theme.dimmed(theme.accent.modulation, 0.62),
                theme.glow.override_bar * 0.35,
                None,
            );
        }
    }
    let pts = build_curve_pts(plot, curve_samples);
    if pts.len() >= 2 {
        dl.polyline(
            &pts,
            2.8,
            accent,
            theme.glow.scope,
            Some((fill_base_y, 0.22)),
        );
    }
}

/// Descriptor for one interactive 2D handle rendered inside `plot`.
pub struct PlotHandleSpec<'a> {
    pub index: u32,
    pub x_norm: f32,
    pub y_norm: f32,
    pub label: &'a str,
    pub selected: bool,
    pub show_label: bool,
}

/// Draw interactive `LENS_HANDLE_2D_POINT` markers, dashed crosshairs, and floating badges
/// unified across `BodeEq`, `Oscilloscope`, `TransferGr`, `SpaceTapModal`, and `AdsrCurve`/`Curve`!
pub fn draw_2d_plot_handles(
    dl: &mut DisplayList,
    plot: Rect,
    handles: &[PlotHandleSpec<'_>],
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> Option<[f32; 2]> {
    let mut selected_focal = None;
    let single = handles.len() == 1;
    let pill_h = (ui.line_height(ui.font.nano) + 5.0).round().max(17.0);

    for h in handles {
        let hx = plot.x + plot.w * h.x_norm.clamp(0.0, 1.0);
        let hy = plot.bottom() - plot.h * h.y_norm.clamp(0.0, 1.0);
        let is_sel = h.selected || single;
        let hcol = if h.selected {
            theme.accent.edit
        } else {
            accent
        };

        if is_sel {
            if h.selected || selected_focal.is_none() {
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

        let r = if is_sel { 8.2 } else { 6.0 };
        dl.quad(
            Rect::new(hx - r, hy - r, r * 2.0, r * 2.0),
            QuadStyle::solid(hcol)
                .with_radius(r)
                .with_border(theme.text.primary, 1.8)
                .with_emissive(if is_sel { 0.40 } else { 0.18 }),
        );

        if !h.label.is_empty() && h.show_label {
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.nano;
            st.pad_x = 6.0;
            st.radius = pill_h * 0.5;
            st.fill = theme.surface.overlay.with_alpha(0.92);
            st.border = hcol.with_alpha(if is_sel { 0.90 } else { 0.55 });
            st.text_color = if is_sel {
                theme.text.primary
            } else {
                hcol.brighten(0.18)
            };
            st.bold = is_sel;
            let bw = measure_pill_width_ui(h.label, st, ui);
            let bx = (hx - bw * 0.5).clamp(plot.x + 4.0, (plot.right() - bw - 4.0).max(plot.x));
            let by = if hy - pill_h - 9.0 >= plot.y + 4.0 {
                hy - pill_h - 9.0
            } else {
                (hy + 11.0).min(plot.bottom() - pill_h - 2.0)
            };
            draw_pill_ui(dl, Rect::new(bx, by, bw, pill_h), h.label, st, ui);
        }

        let handle = LensHandle::Point2d(h.index as usize);
        dl.push_hit(
            HitTarget::LensHandle(handle),
            HitShape::Circle {
                center: [hx, hy],
                radius: LENS_HANDLE_HIT_R_PX + 3.0,
            },
        );
        anchors.record_circle(handle, [hx, hy], r + 2.0);
    }

    selected_focal
}

/// Draw a slim vertical stereo output meter inside the right rim of a full-stage DSP panel.
pub fn draw_dsp_inline_level_strip(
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
        ui.font.nano,
        true,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );
}

/// Draw a compact translucent live scope inset pill inside an open corner of `plot`.
///
/// Renders strictly real `live_waveform` audio samples or a clean silent zero-crossing baseline
/// (never synthetic sine waves!).
pub fn draw_mini_scope_inset_pill(
    dl: &mut DisplayList,
    inset_rect: Rect,
    title: &str,
    live_waveform: &[f32],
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
        ui.font.nano,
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
    } else {
        let mid_y = wave_box.center()[1];
        dl.fill(
            Rect::new(wave_box.x, mid_y, wave_box.w, 1.0),
            theme.grid_line(true).with_alpha(0.65),
        );
    }
}

// =============================================================================
// `&UiMetrics`-Scaled Interactive Parameter Rows (`PolyrhythmMatrix` & `TransformDiff`)
// =============================================================================

/// Gutter helper returning `(gutter_x, gutter_w)` for `DspStageLayout` Y-axis tick labels.
#[inline]
pub fn dsp_y_gutter_x_and_w(stage_rect: Rect) -> (f32, f32) {
    (stage_rect.x + 4.0, DSP_PLOT_Y_GUTTER_W_PX - 8.0)
}
