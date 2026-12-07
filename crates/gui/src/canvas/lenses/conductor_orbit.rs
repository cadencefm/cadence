//! `ConductorOrbit` Lens (`Section` — concentric multi-ring beat-dot orbital stage).

use super::chrome::draw_lens_stage_frame;
use super::LensAnchorRegistry;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_mono_text_ui, draw_pill_ui, measure_pill_width_ui, mono_text_width_ui, PillStyle,
};
use cadence_app::sheet::pluralize;
use cadence_app::view::prelude::LensHandle;
use cadence_app::view::ConductorOrbitLensView;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const ORBIT_RING_SEGMENTS: usize = 72;
const ORBIT_CALLOUT_W_PX: f32 = 172.0;
const ORBIT_CALLOUT_H_PX: f32 = 24.0;
const ORBIT_STANDBY_W_PX: f32 = 136.0;
const ORBIT_STANDBY_H_PX: f32 = 22.0;
const ORBIT_BEAT_DOT_R_PX: f32 = 3.6;
const ORBIT_BEAT_DOT_SEL_R_PX: f32 = 4.5;
const ORBIT_HUB_MIN_R_PX: f32 = 54.0;
const ORBIT_HUB_MAX_R_PX: f32 = 68.0;
const ORBIT_ARC_HANDLE_R_PX: f32 = 5.5;
const ORBIT_ARC_HANDLE_HIT_R_PX: f32 = 10.5;
const ORBIT_PIN_STRIP_H_PX: f32 = 24.0;

/// Compute the shared `(meta_bar, orbit_area, optional_pin_bar)` rectangles inside `body`.
fn conductor_orbit_layout(body: Rect, has_pins: bool) -> (Rect, Rect, Option<Rect>) {
    let inner = body.inset(14.0, 10.0);
    if inner.is_empty() {
        return (Rect::default(), Rect::default(), None);
    }
    let (meta_bar, rest) = inner.split_top(24.0);
    if has_pins && rest.h > 140.0 {
        let (orbit_area, pin_bar) = rest.split_bottom(ORBIT_PIN_STRIP_H_PX);
        (meta_bar, orbit_area, Some(pin_bar))
    } else {
        (meta_bar, rest, None)
    }
}

/// Authoritative SPOT for the `ConductorOrbit` concentric ring center `[cx, cy]` (shared with pointer arc drag).
#[inline]
pub(crate) fn conductor_orbit_center(body: Rect, has_pins: bool) -> [f32; 2] {
    conductor_orbit_layout(body, has_pins).1.center()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_conductor_orbit_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &ConductorOrbitLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    draw_lens_stage_frame(dl, body, theme);

    let (meta_bar, orbit_area, pin_bar) = conductor_orbit_layout(body, !v.pins.is_empty());
    if orbit_area.is_empty() {
        return body.center();
    }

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

    // 2. Concentric multi-ring geometry and flank layout.
    let [cx, cy] = orbit_area.center();
    let has_standby = !v.standby_parts.is_empty();
    let w_factor = if has_standby { 0.188 } else { 0.225 };
    let max_r = (orbit_area.h * 0.43)
        .min(orbit_area.w * w_factor)
        .clamp(76.0, 218.0);
    let outer_halo_r = max_r + 14.0;
    let hub_r = (max_r * 0.30).clamp(ORBIT_HUB_MIN_R_PX, ORBIT_HUB_MAX_R_PX);

    dl.quad(
        Rect::new(
            cx - hub_r * 1.45,
            cy - hub_r * 1.45,
            hub_r * 2.9,
            hub_r * 2.9,
        ),
        QuadStyle::radial_glow(accent.with_alpha(0.16), hub_r * 1.45, 0.0),
    );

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

    // 3. Concentric beat-dot rings (one glowing ring per active part, innermost -> outermost).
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
        let stroke_w = if part.selected { 2.4 } else { 1.35 };
        let w_start = part.window_start_frac.clamp(0.0, 1.0);
        let w_end = part.window_end_frac.clamp(w_start, 1.0);
        let is_partial = w_start > 1e-3 || w_end < 1.0 - 1e-3;

        // Subtle full-circle track behind partial-window arcs so breaths/entrances read crisply.
        let full_ring: Vec<(f32, f32)> = (0..=ORBIT_RING_SEGMENTS)
            .map(|i| {
                let a = (i as f32 / ORBIT_RING_SEGMENTS as f32) * TAU - FRAC_PI_2;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        if is_partial {
            dl.polyline(
                &full_ring,
                1.0,
                col.with_alpha(if part.suppressed { 0.10 } else { 0.18 }),
                0.0,
                None,
            );
            let arc_segs = ((w_end - w_start) * ORBIT_RING_SEGMENTS as f32)
                .ceil()
                .max(8.0) as usize;
            let arc_pts: Vec<(f32, f32)> = (0..=arc_segs)
                .map(|i| {
                    let frac_pos = w_start + (w_end - w_start) * (i as f32 / arc_segs as f32);
                    let a = frac_pos * TAU - FRAC_PI_2;
                    (cx + r * a.cos(), cy + r * a.sin())
                })
                .collect();
            dl.polyline(
                &arc_pts,
                stroke_w + 0.35,
                col.with_alpha(alpha),
                if part.selected {
                    theme.glow.edit_border * 0.50
                } else {
                    0.12
                },
                None,
            );
        } else {
            dl.polyline(
                &full_ring,
                stroke_w,
                col.with_alpha(alpha),
                if part.selected {
                    theme.glow.edit_border * 0.45
                } else {
                    0.0
                },
                None,
            );
        }

        let dot_r = if part.selected {
            ORBIT_BEAT_DOT_SEL_R_PX
        } else {
            ORBIT_BEAT_DOT_R_PX
        };
        for &onset in &part.beat_onsets {
            let norm_onset = onset.rem_euclid(1.0);
            let in_window =
                !is_partial || (norm_onset >= w_start - 1e-4 && norm_onset < w_end - 1e-4);
            let a = norm_onset * TAU - FRAC_PI_2;
            let dx = cx + r * a.cos();
            let dy = cy + r * a.sin();
            let near_playhead = in_window
                && v.playhead_fraction.is_some_and(|pf| {
                    let d = (norm_onset - pf).abs();
                    d.min(1.0 - d) < 0.045
                });
            let bead_col = if near_playhead && !part.suppressed {
                theme.accent.focus
            } else {
                col
            };
            let br = if near_playhead {
                dot_r + 1.1
            } else if !in_window {
                (dot_r - 1.1).max(2.0)
            } else {
                dot_r
            };
            let dot_alpha = if part.suppressed {
                0.35
            } else if !in_window {
                0.22
            } else {
                0.96
            };
            dl.quad(
                Rect::new(dx - br, dy - br, br * 2.0, br * 2.0),
                QuadStyle::solid(bead_col.with_alpha(dot_alpha))
                    .with_radius(br)
                    .with_border(theme.starfield.hero_plot_bg, 0.8)
                    .with_emissive(if in_window && (part.selected || near_playhead) {
                        0.30
                    } else if in_window {
                        0.10
                    } else {
                        0.0
                    }),
            );
        }

        let band_half = (ring_span / n_parts.max(1) as f32 * 0.45).clamp(5.0, 14.0);
        dl.push_hit(
            HitTarget::LensHandle(LensHandle::OrbitPart(idx)),
            HitShape::AnnulusArc {
                center: [cx, cy],
                inner_r: (r - band_half).max(hub_r),
                outer_r: r + band_half,
                start_rad: 0.0,
                sweep_rad: TAU,
            },
        );
        anchors.record_circle(LensHandle::OrbitPart(idx), [cx, cy - r], 8.0);

        // Draggable Start & End circular window arc handles on the selected ring (or partial arcs).
        if (part.selected || is_partial) && !part.suppressed {
            let start_a = w_start * TAU - FRAC_PI_2;
            let end_a = if is_partial {
                w_end * TAU - FRAC_PI_2
            } else {
                // Slight visual offset (`-0.015` rev) when full 360° so End handle stays grabbable beside Start!
                0.985 * TAU - FRAC_PI_2
            };
            for (is_end, angle, handle) in [
                (false, start_a, LensHandle::OrbitArcStart(idx)),
                (true, end_a, LensHandle::OrbitArcEnd(idx)),
            ] {
                let hx = cx + r * angle.cos();
                let hy = cy + r * angle.sin();
                let hr = if part.selected {
                    ORBIT_ARC_HANDLE_R_PX
                } else {
                    ORBIT_ARC_HANDLE_R_PX - 1.0
                };
                let fill = if is_end {
                    col
                } else {
                    theme.starfield.hero_plot_bg
                };
                dl.quad(
                    Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0),
                    QuadStyle::solid(fill)
                        .with_radius(hr)
                        .with_border(col.brighten(0.25), 1.6)
                        .with_emissive(if part.selected { 0.35 } else { 0.12 }),
                );
                dl.push_hit(
                    HitTarget::LensHandle(handle),
                    HitShape::Circle {
                        center: [hx, hy],
                        radius: ORBIT_ARC_HANDLE_HIT_R_PX,
                    },
                );
                anchors.record_circle(handle, [hx, hy], hr + 2.0);
            }
        }
    }

    // 4. Radial callout capsules fanning to left & right with non-crossing leader lines.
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

            let is_partial = part.window_start_frac > 1e-3 || part.window_end_frac < 1.0 - 1e-3;
            let suffix = if part.suppressed {
                "SUPP".to_string()
            } else if part.muted_override == Some(true) {
                "MUTE".to_string()
            } else if is_partial {
                let p0 = (part.window_start_frac * 100.0).round() as u16;
                let p1 = (part.window_end_frac * 100.0).round() as u16;
                format!("{p0}–{p1}%")
            } else if part.transpose_semitones != 0 {
                format!("{:+}st", part.transpose_semitones)
            } else if part.phase_offset_steps != 0 {
                format!("↔{:+}", part.phase_offset_steps)
            } else {
                part.summary_tag.clone()
            };
            let label = format!("{} · {suffix}", part.name);
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.nano;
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
                HitTarget::LensHandle(LensHandle::OrbitPart(idx)),
                HitShape::Rect(cap_rect),
            );
            anchors.record_rect(LensHandle::OrbitPart(idx), cap_rect);
            if part.selected {
                focal = cap_rect.center();
            }
        }
    }

    // 5. Outer flanks — compact standby `+ Part` capsules.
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
                let tag_w = (ui.text_width(&sb.tag, ui.font.nano) + 6.0).min(sr.w * 0.34);
                draw_mono_text_ui(
                    dl,
                    Rect::new(sr.x + 8.0, sr.y, (sr.w - tag_w - 14.0).max(20.0), sr.h),
                    &format!("+ {}", sb.name),
                    ui.font.nano,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                    ui,
                );
                draw_mono_text_ui(
                    dl,
                    Rect::new(sr.right() - tag_w - 6.0, sr.y, tag_w, sr.h),
                    &sb.tag,
                    ui.font.nano,
                    false,
                    theme.text.muted,
                    TextAlign::Right,
                    ui,
                );
                dl.push_hit(
                    HitTarget::LensHandle(LensHandle::OrbitStandby(sb_idx)),
                    HitShape::Rect(sr),
                );
                anchors.record_rect(LensHandle::OrbitStandby(sb_idx), sr);
            }
        }
    }

    // 6. Center Conductor Hub showing active part name and live routing target.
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
            hub_name_fz = (hub_name_fz * (name_avail_w / needed_w))
                .max(ui.font.nano)
                .min(ui.font.caption);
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
            ui.font.nano,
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

    // 7. Inspectable Section Pin chips along the bottom floor (clickable to sculpt/clear).
    if let Some(pbar) = pin_bar {
        let mut chip_x = pbar.x;
        let chip_h = 20.0_f32.min(pbar.h);
        let chip_y = pbar.y + (pbar.h - chip_h) * 0.5;
        for (p_idx, pin) in v.pins.iter().enumerate() {
            let txt = format!("§ {} · {}", pin.label, pin.value_text);
            let mut st = PillStyle::badge(theme.accent.modulation, theme);
            st.font_size = ui.font.nano;
            st.pad_x = 7.0;
            st.radius = chip_h * 0.5;
            let w = measure_pill_width_ui(&txt, st, ui);
            if chip_x + w > pbar.right() {
                break;
            }
            let cr = Rect::new(chip_x, chip_y, w, chip_h);
            draw_pill_ui(dl, cr, &txt, st, ui);
            dl.push_hit(
                HitTarget::LensHandle(LensHandle::OrbitPin(p_idx)),
                HitShape::Rect(cr),
            );
            anchors.record_rect(LensHandle::OrbitPin(p_idx), cr);
            chip_x += w + 6.0;
        }
    }

    focal
}
