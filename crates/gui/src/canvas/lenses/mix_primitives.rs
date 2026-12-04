//! Shared stereo mix medallions, `M`/`S` badge pairs, `270°` dial arcs, stereo width wings,
//! calibrated Peak+Hold meters, unity-detented vertical faders, and Bezier confluence streams.

use super::LensAnchorRegistry;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{eval_quad_bezier, HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::bezier_wire::eval_cubic_bezier;
use crate::widgets::primitives::{draw_meter_bar, draw_mono_text_ui, MeterBarSpec};
use cadence_app::lens::LENS_HANDLE_FADER;
use cadence_app::view::meter_db_scale_ticks;
use cadence_app::view::prelude::{BusRole, CHANNEL_GAIN_UNITY_NORM};
use std::f32::consts::PI;

pub(super) const MEDALLION_CORE_BASE_R_PX: f32 = 15.0;
pub(super) const MEDALLION_CORE_SEL_R_PX: f32 = 17.0;
pub(super) const MEDALLION_MIN_SEP_PX: f32 = 58.0;

const MASTER_FADER_CAP_W_PX: f32 = 26.0;
const MASTER_FADER_CAP_H_PX: f32 = 12.0;
const DIAL_ARC_START_RAD: f32 = PI * 0.75;
const DIAL_ARC_SWEEP_RAD: f32 = PI * 1.50;
const DIAL_ARC_SEGMENTS: usize = 32;
const BEZIER_STREAM_SEGMENTS: usize = 24;
const QUAD_FILAMENT_SEGMENTS: usize = 22;

#[inline]
pub(super) fn bus_channel_accent(role: BusRole, idx: usize, theme: &Theme) -> Color {
    match role {
        BusRole::Master => theme.accent.playhead,
        BusRole::Return => theme.accent.modulation,
        BusRole::Group => theme.track_color(idx),
    }
}

#[inline]
pub(super) fn format_pan_short(pan_signed: f32) -> String {
    let pct = (pan_signed.clamp(-1.0, 1.0) * 100.0).round() as i32;
    if pct.abs() <= 1 {
        "C".to_string()
    } else if pct < 0 {
        format!("L{}", -pct)
    } else {
        format!("R{pct}")
    }
}

/// Draw a `270°` studio dial track + active sweep arc (`[lo_norm, hi_norm]`) centered at `center`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_dial_arc(
    dl: &mut DisplayList,
    center: [f32; 2],
    radius: f32,
    lo_norm: f32,
    hi_norm: f32,
    stroke_w: f32,
    track_col: Color,
    fill_col: Color,
    emissive: f32,
) {
    let [cx, cy] = center;
    let bg_pts: Vec<(f32, f32)> = (0..=DIAL_ARC_SEGMENTS)
        .map(|i| {
            let a = DIAL_ARC_START_RAD + DIAL_ARC_SWEEP_RAD * (i as f32 / DIAL_ARC_SEGMENTS as f32);
            (cx + radius * a.cos(), cy + radius * a.sin())
        })
        .collect();
    dl.polyline(&bg_pts, stroke_w, track_col, 0.0, None);

    let lo = lo_norm.clamp(0.0, 1.0);
    let hi = hi_norm.clamp(0.0, 1.0);
    let span = hi - lo;
    if span > 0.005 {
        let steps = ((span * DIAL_ARC_SEGMENTS as f32).ceil() as usize).clamp(2, DIAL_ARC_SEGMENTS);
        let fg_pts: Vec<(f32, f32)> = (0..=steps)
            .map(|i| {
                let frac = lo + span * (i as f32 / steps as f32);
                let a = DIAL_ARC_START_RAD + DIAL_ARC_SWEEP_RAD * frac;
                (cx + radius * a.cos(), cy + radius * a.sin())
            })
            .collect();
        dl.polyline(&fg_pts, stroke_w, fill_col, emissive, None);
    }
}

/// Draw a pair of `M` (Mute) and `S` (Solo) micro-badges starting at `(start_x, y)` from left to right.
///
/// Shared across medallion bottom notches, `Master Out Core` header, incoming feeder cards,
/// and `Bus Output Stage` header (eliminating 4 duplicated `M`/`S` loops).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_ms_badges(
    dl: &mut DisplayList,
    start_x: f32,
    y: f32,
    badge_w: f32,
    badge_h: f32,
    gap: f32,
    muted: bool,
    solo: bool,
    solid_active: bool,
    ui: &UiMetrics,
    theme: &Theme,
) -> f32 {
    for (slot, (ch, active, bcol)) in [
        ("M", muted, theme.accent.alert),
        ("S", solo, theme.accent.warning_key),
    ]
    .into_iter()
    .enumerate()
    {
        let bx = start_x + slot as f32 * (badge_w + gap);
        let br = Rect::new(bx, y, badge_w, badge_h);
        if active && solid_active {
            dl.quad(
                Rect::new(bx - 4.0, y - 4.0, badge_w + 8.0, badge_h + 8.0),
                QuadStyle::radial_glow(bcol.with_alpha(0.45), 9.0, 0.18),
            );
        }
        let fill = if active {
            if solid_active {
                bcol
            } else {
                bcol.with_alpha(0.26)
            }
        } else {
            theme.surface.recessed.with_alpha(0.90)
        };
        let border = if active {
            if solid_active {
                theme.text.primary.with_alpha(0.85)
            } else {
                bcol
            }
        } else {
            theme.border.subtle.with_alpha(0.80)
        };
        let text_col = if active {
            if solid_active {
                theme.text.inverted
            } else {
                bcol
            }
        } else {
            theme.text.muted
        };
        dl.quad(
            br,
            QuadStyle::solid(fill)
                .with_radius(3.0)
                .with_border(border, 0.85),
        );
        draw_mono_text_ui(
            dl,
            br,
            ch,
            ui.font.nano,
            true,
            text_col,
            TextAlign::Center,
            ui,
        );
    }
    badge_w * 2.0 + gap
}

/// Draw sweeping curved left/right stereo width wings centered at `(cx, cy)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_stereo_width_wings(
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

/// Draw a glowing cubic Bezier audio confluence stream from `p0` to `p1` (dashed when `muted`).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_confluence_bezier_stream(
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
        let [bx, by] = eval_cubic_bezier(p0, c0, c1, p1, t);
        pts.push((bx, by));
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
pub(super) fn draw_dashed_quad_filament(
    dl: &mut DisplayList,
    p0: [f32; 2],
    ctrl: [f32; 2],
    p2: [f32; 2],
    color: Color,
    selected: bool,
    muted: bool,
) {
    let mut pts: Vec<[f32; 2]> = Vec::with_capacity(QUAD_FILAMENT_SEGMENTS + 1);
    for i in 0..=QUAD_FILAMENT_SEGMENTS {
        let t = i as f32 / QUAD_FILAMENT_SEGMENTS as f32;
        pts.push(eval_quad_bezier(p0, ctrl, p2, t));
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

/// Draw concentric `270°` L/R Peak+Hold arc-meters wrapping a Stereo Mix Medallion perimeter.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_concentric_lr_arc_meters(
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
        let pk = if muted { 0.0 } else { pk_raw.clamp(0.0, 1.0) };
        let col = meter_arc_color(pk, hot, clipped, theme);
        draw_dial_arc(
            dl,
            center,
            r,
            0.0,
            if pk > 0.015 { pk } else { 0.0 },
            2.2,
            theme.meter.track_bg.with_alpha(0.90),
            col.with_alpha(0.88),
            0.14,
        );
        if !muted {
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
}

/// Render a Stereo Mix Medallion (radial aura, curved width wings, concentric `270°` L/R Peak+Hold
/// arc-meters, 2-stop glass core, center tag, and bottom-notch `M`/`S` micro-badges).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_living_stereo_medallion(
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

    draw_concentric_lr_arc_meters(
        dl, center, core_r, peak_lr, hold_lr, hot, clipped, muted, theme,
    );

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
        ui.font.nano,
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

    let ms_w = (12.0 * ui.ui_scale.min(1.2)).max(12.0);
    let ms_h = (11.0 * ui.ui_scale.min(1.2)).max(11.0);
    let ms_gap = 2.0;
    let total_ms_w = ms_w * 2.0 + ms_gap;
    draw_ms_badges(
        dl,
        ox - total_ms_w * 0.5,
        oy + core_r + 0.5,
        ms_w,
        ms_h,
        ms_gap,
        muted,
        solo,
        true,
        ui,
        theme,
    );
}

/// Draw calibrated L/R vertical Peak+Hold meters with optional dBFS tick gutter.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_calibrated_lr_meters(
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

    if show_scale {
        for (lbl, norm) in meter_db_scale_ticks() {
            let ty = rect.y + meter_h * (1.0 - norm.clamp(0.0, 1.0));
            let is_zero = lbl == "0";
            draw_mono_text_ui(
                dl,
                Rect::new(rect.x, ty - 6.0, scale_w - 4.0, 12.0),
                lbl,
                ui.font.nano,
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
pub(super) fn draw_vertical_fader(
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
