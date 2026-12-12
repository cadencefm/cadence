//! Standalone Conductor Orbit Lens (`DeckKind::Orbit`):
//! Concentric polyrhythmic phase-ring visualizer for the active or pinned Section,
//! featuring live sweeping master & per-ring playheads, evaluated note arcs & onset
//! constellation dots, directly draggable angular `offset_steps` phase handles
//! (`Alt+Click` to reset), and clickable left/right lane-part callouts with elbow
//! leader wires.
//!
//! Zero hardcoded RGBA and zero `FontTokens` arithmetic: all colors, typography, and
//! spacing derive strictly from `&Theme` and `theme.scale_px(...)`.

use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OrbitHit};
use crate::theme::Theme;
use crate::widgets::CardShell;
use cadence_app::view::{ConductorOrbitRing, ConductorOrbitView, UiModeKind};
use std::f32::consts::{FRAC_PI_2, TAU};

#[inline]
fn orbit_angle_rad(norm: f32) -> f32 {
    -FRAC_PI_2 + norm * TAU
}

#[inline]
fn orbit_point(cx: f32, cy: f32, radius: f32, norm: f32) -> (f32, f32) {
    let a = orbit_angle_rad(norm);
    (cx + radius * a.cos(), cy + radius * a.sin())
}

fn sample_orbit_circle(cx: f32, cy: f32, radius: f32, steps: usize) -> Vec<(f32, f32)> {
    let n = steps.max(16);
    (0..=n)
        .map(|i| orbit_point(cx, cy, radius, i as f32 / n as f32))
        .collect()
}

fn sample_orbit_arc(
    cx: f32,
    cy: f32,
    radius: f32,
    start_norm: f32,
    span_norm: f32,
    steps: usize,
) -> Vec<(f32, f32)> {
    let n = steps.max(2);
    (0..=n)
        .map(|i| {
            let f = i as f32 / n as f32;
            orbit_point(cx, cy, radius, start_norm + span_norm * f)
        })
        .collect()
}

/// Render the standalone Conductor Orbit Lens (`DeckView::Orbit`).
pub fn draw_orbit(
    dl: &mut DisplayList,
    area: Rect,
    orbit: &ConductorOrbitView,
    mode: UiModeKind,
    theme: &Theme,
) {
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: &orbit.title,
            right_badge: Some("ORBIT"),
            accent: theme.accent.routing,
            focused: orbit.focused,
            mode,
        },
        theme,
    );
    if inner.w < theme.scale_px(100.0) || inner.h < theme.scale_px(48.0) {
        return;
    }

    let pad_x = theme.scale_px(8.0);
    let pad_y = theme.scale_px(6.0);
    let mut shell = CardShell::stage_glass(theme.radii.panel, pad_x, pad_y);
    shell.shadow_offset_y = theme.scale_px(1.5);
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.14;
    shell.sheen_inset_x = pad_x;
    let content = shell.draw(dl, inner, theme);

    dl.with_clip(inner.inset(1.0, 1.0), |dl| {
        let header_h = theme.scale_px(20.0).min(content.h);
        let (header_row, rest) = content.split_top(header_h);
        let header_font = theme.font.small;
        let max_c = (header_row.w / theme.char_width(header_font))
            .floor()
            .max(4.0) as usize;
        dl.text(
            Rect::new(
                header_row.x,
                header_row.y,
                header_row.w,
                (header_row.h - 2.0).max(theme.scale_px(10.0)),
            ),
            trim_label(&orbit.header, max_c),
            header_font,
            true,
            theme.accent.routing,
            TextAlign::Left,
        );
        dl.fill(
            Rect::new(header_row.x, header_row.bottom() - 1.0, header_row.w, 1.0),
            theme.dimmed(theme.border.subtle, theme.opacity.prominent),
        );

        let (_, body) = rest.split_top(theme.scale_px(4.0).min(rest.h));
        if body.w < theme.scale_px(60.0) || body.h < theme.scale_px(40.0) {
            return;
        }
        if orbit.rings.is_empty() {
            dl.text(
                body,
                "No active polyrhythmic placements in span · place material in Score",
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Center,
            );
            return;
        }

        let (cx, cy, callout_w, inner_r, outer_r) = orbit_stage_geometry(body, theme);
        let ring_count = orbit.rings.len();
        let tick_extend = theme.scale_px(6.0);

        // Subtle radial beat / downbeat clock graticules (`12`, `3`, `6`, `9` o'clock).
        for q in 0..4 {
            let norm = q as f32 * 0.25;
            let p0 = orbit_point(cx, cy, inner_r * 0.55, norm);
            let p1 = orbit_point(cx, cy, outer_r + tick_extend, norm);
            let col = if q == 0 {
                theme.dimmed(theme.accent.playhead, theme.opacity.secondary)
            } else {
                theme.dimmed(theme.border.grid_beat, theme.opacity.muted)
            };
            dl.polyline(
                &[p0, p1],
                if q == 0 { 1.4 } else { 1.0 },
                col,
                theme.glow.none,
                None,
            );
        }

        // Center hub anchor dot.
        let hub_r = theme.scale_px(3.0);
        dl.rounded(
            Rect::new(cx - hub_r, cy - hub_r, hub_r * 2.0, hub_r * 2.0),
            theme.border.hairline,
            hub_r,
        );

        // Master sweeping playhead phase ray across all concentric rings when playing.
        if let Some(ph_norm) = orbit.master_playhead_norm {
            let ray_end = orbit_point(cx, cy, outer_r + tick_extend + 1.0, ph_norm);
            dl.polyline(
                &[(cx, cy), ray_end],
                1.6,
                theme.accent.playhead,
                theme.glow.playhead * 0.55,
                None,
            );
        }

        for (idx, ring) in orbit.rings.iter().enumerate() {
            let r = orbit_ring_radius(inner_r, outer_r, idx, ring_count);
            let active = ring.is_hero || ring.is_hovered;
            let track_col_base = theme.track_color(ring.color_index);
            let ring_accent = if ring.muted {
                theme.badges.bypass
            } else if active {
                theme.lit_accent(track_col_base, 0.16)
            } else {
                track_col_base
            };

            // 1. Circular orbit track (quiet resting hairline vs luminous focused/hovered ring).
            let circle_pts = sample_orbit_circle(cx, cy, r, 64);
            let track_alpha = if ring.is_hero {
                0.56
            } else if ring.is_hovered {
                0.46
            } else {
                0.28
            };
            dl.polyline(
                &circle_pts,
                if active { 2.2 } else { 1.4 },
                theme.dimmed(ring_accent, track_alpha),
                if active && !ring.muted {
                    theme.glow.subtle
                } else {
                    theme.glow.none
                },
                None,
            );

            // 2. Evaluated note gate arcs + onset constellation dots around the ring.
            let jitter_span = theme.scale_px(3.5);
            for note in &ring.notes {
                let radial_jitter = (note.pitch_norm - 0.5) * jitter_span;
                let nr = (r + radial_jitter).max(theme.scale_px(8.0));
                let note_col = if note.local_exception {
                    theme.accent.modulation
                } else {
                    ring_accent
                };
                if note.gate_norm > 0.012 {
                    let segs = ((note.gate_norm * 40.0).ceil() as usize).clamp(2, 24);
                    let gate_pts =
                        sample_orbit_arc(cx, cy, nr, note.angle_norm, note.gate_norm, segs);
                    dl.polyline(
                        &gate_pts,
                        if active { 2.8 } else { 2.0 },
                        theme.dimmed(note_col, 0.38 + 0.44 * note.velocity),
                        if active {
                            theme.glow.active
                        } else {
                            theme.glow.subtle
                        },
                        None,
                    );
                }
                let (nx, ny) = orbit_point(cx, cy, nr, note.angle_norm);
                let dot_r = theme.scale_px(if active {
                    2.4 + 1.2 * note.velocity
                } else {
                    1.8 + 0.9 * note.velocity
                });
                let sounding = ring.playhead_angle_norm.is_some_and(|ph| {
                    let d = (ph - note.angle_norm).rem_euclid(1.0);
                    d <= note.gate_norm.max(0.03)
                });
                dl.rounded_glow(
                    Rect::new(nx - dot_r, ny - dot_r, dot_r * 2.0, dot_r * 2.0),
                    if sounding {
                        theme.lit_accent(note_col, 0.25)
                    } else {
                        note_col
                    },
                    dot_r,
                    if sounding {
                        theme.glow.active_note
                    } else if active {
                        0.28
                    } else {
                        0.12
                    },
                );
            }

            // 3. Per-ring live playhead bead (reflecting polyrhythmic cycle wrap).
            if let Some(ph) = ring.playhead_angle_norm {
                let (px, py) = orbit_point(cx, cy, r, ph);
                let bead_r = theme.scale_px(3.5);
                dl.rounded_glow(
                    Rect::new(px - bead_r, py - bead_r, bead_r * 2.0, bead_r * 2.0),
                    theme.accent.playhead,
                    bead_r,
                    theme.glow.playhead,
                );
            }

            // 4. Draggable angular `offset_steps` Phase Handle marker (`Alt+Click` resets to 0).
            let (hx, hy) = orbit_point(cx, cy, r, ring.phase_angle_norm);
            let hr = theme.scale_px(if active { 5.2 } else { 4.0 });
            let handle_rect = Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0);
            dl.panel(
                handle_rect,
                theme.surface.elevated,
                ring_accent,
                hr,
                if active {
                    theme.stroke.focus
                } else {
                    theme.stroke.hairline
                },
                if active {
                    theme.glow.focus_border
                } else {
                    theme.glow.subtle
                },
            );
            let hit_pad = theme.scale_px(4.5);
            dl.push_hit_rect(
                Rect::new(
                    handle_rect.x - hit_pad,
                    handle_rect.y - hit_pad,
                    handle_rect.w + hit_pad * 2.0,
                    handle_rect.h + hit_pad * 2.0,
                ),
                HitTarget::Orbit(OrbitHit::PhaseHandle {
                    placement_id: ring.placement_id,
                    cycle_steps: ring.cycle_steps,
                    center_x_bits: cx.to_bits(),
                    center_y_bits: cy.to_bits(),
                }),
            );
        }

        // 5. Left & Right margin clickable part callout pills + elbow leader wires.
        if callout_w >= theme.scale_px(96.0) {
            draw_orbit_callouts(
                dl,
                body,
                callout_w,
                (cx, cy, inner_r, outer_r),
                &orbit.rings,
                theme,
            );
        }
    });
}

fn orbit_stage_geometry(body: Rect, theme: &Theme) -> (f32, f32, f32, f32, f32) {
    let cx = body.x + body.w * 0.5;
    let cy = body.y + body.h * 0.52;
    let min_callout_stage_w = theme.scale_px(420.0);
    let callout_w = if body.w >= min_callout_stage_w {
        (body.w * 0.24).clamp(theme.scale_px(112.0), theme.scale_px(228.0))
    } else {
        0.0
    };
    let avail_diam = ((body.w - callout_w * 2.0 - theme.scale_px(16.0)).max(theme.scale_px(76.0)))
        .min((body.h - theme.scale_px(10.0)).max(theme.scale_px(56.0)));
    let outer_r = (avail_diam * 0.46).max(theme.scale_px(22.0));
    let inner_r = (outer_r * 0.28).clamp(theme.scale_px(12.0), (outer_r - 6.0).max(8.0));
    (cx, cy, callout_w, inner_r, outer_r)
}

/// Outside-in concentric radius for ring `idx` (`0` = outermost ring matching the top-most
/// callout down to `ring_count - 1` = innermost ring matching the lowest callout).
fn orbit_ring_radius(inner_r: f32, outer_r: f32, idx: usize, ring_count: usize) -> f32 {
    let frac = if ring_count <= 1 {
        0.78
    } else {
        1.0 - idx as f32 / (ring_count - 1) as f32
    };
    inner_r + (outer_r - inner_r) * frac
}

#[derive(Clone, Copy, Debug)]
struct OrbitCalloutSlot {
    idx: usize,
    pill_rect: Rect,
    wire: Option<[(f32, f32); 3]>,
}

fn orbit_callout_slots(
    body: Rect,
    callout_w: f32,
    (cx, cy, inner_r, outer_r): (f32, f32, f32, f32),
    ring_count: usize,
    theme: &Theme,
) -> Vec<OrbitCalloutSlot> {
    let pill_h = theme.scale_px(24.0);
    let gap = theme.scale_px(5.0);
    let side_rows = ring_count.div_ceil(2);
    let col_h = if side_rows == 0 {
        0.0
    } else {
        side_rows as f32 * pill_h + (side_rows - 1) as f32 * gap
    };
    let pad = theme.scale_px(4.0);
    let min_y = body.y + pad;
    let max_y = (body.bottom() - col_h - pad).max(min_y);
    let start_y = (cy - outer_r * 0.72 - pill_h * 0.5).clamp(min_y, max_y);

    let mut left_y = start_y;
    let mut right_y = start_y;
    let elbow_step = theme.scale_px(10.0);
    let mut slots = Vec::with_capacity(ring_count);
    for idx in 0..ring_count {
        let on_left = idx % 2 == 0;
        let y = if on_left { &mut left_y } else { &mut right_y };
        if *y + pill_h > body.bottom() {
            continue;
        }
        let x = if on_left {
            body.x + 2.0
        } else {
            body.right() - callout_w - 2.0
        };
        let pr = Rect::new(x, *y, callout_w, pill_h);
        *y += pill_h + gap;

        let r = orbit_ring_radius(inner_r, outer_r, idx, ring_count);
        let pill_y = pr.y + pr.h * 0.5;
        let sin_a = ((pill_y - cy) / r.max(12.0)).clamp(-0.78, 0.78);
        let cos_a = (1.0 - sin_a * sin_a).max(0.0).sqrt();
        let rx = if on_left {
            cx - r * cos_a
        } else {
            cx + r * cos_a
        };
        let ry = cy + r * sin_a;
        let pill_edge_x = if on_left {
            pr.right() + 1.5
        } else {
            pr.x - 1.5
        };
        let wire = if (on_left && rx > pill_edge_x + 4.0) || (!on_left && rx < pill_edge_x - 4.0) {
            let elbow_x = if on_left {
                (pill_edge_x + elbow_step).min(rx - 3.0)
            } else {
                (pill_edge_x - elbow_step).max(rx + 3.0)
            };
            Some([(pill_edge_x, pill_y), (elbow_x, pill_y), (rx, ry)])
        } else {
            None
        };
        slots.push(OrbitCalloutSlot {
            idx,
            pill_rect: pr,
            wire,
        });
    }
    slots
}

fn draw_orbit_callouts(
    dl: &mut DisplayList,
    body: Rect,
    callout_w: f32,
    (cx, cy, inner_r, outer_r): (f32, f32, f32, f32),
    rings: &[ConductorOrbitRing],
    theme: &Theme,
) {
    let font = theme.font.small;
    let badge_font = theme.font.micro;
    let cw = theme.char_width(font);
    let bcw = theme.char_width(badge_font);
    let slots = orbit_callout_slots(
        body,
        callout_w,
        (cx, cy, inner_r, outer_r),
        rings.len(),
        theme,
    );

    for slot in slots {
        let ring = &rings[slot.idx];
        let pr = slot.pill_rect;
        let active = ring.is_hero || ring.is_hovered;
        let accent = if ring.muted {
            theme.badges.bypass
        } else {
            theme.track_color(ring.color_index)
        };

        if let Some(pts) = slot.wire {
            let (rx, ry) = pts[2];
            dl.polyline(
                &pts,
                if active { 1.35 } else { 1.05 },
                theme.dimmed(
                    accent,
                    if active {
                        theme.opacity.subdued
                    } else {
                        theme.opacity.ghost
                    },
                ),
                theme.glow.none,
                None,
            );
            let node_r = theme.scale_px(2.2);
            dl.rounded(
                Rect::new(rx - node_r, ry - node_r, node_r * 2.0, node_r * 2.0),
                theme.dimmed(
                    accent,
                    if active {
                        theme.opacity.strong
                    } else {
                        theme.opacity.secondary
                    },
                ),
                node_r,
            );
        }

        let (bg, border, _) = theme.pill_colors(accent, active);
        dl.panel(
            pr,
            bg,
            border,
            theme.radii.badge,
            if active {
                theme.stroke.focus
            } else {
                theme.stroke.hairline
            },
            if active {
                theme.glow.active
            } else {
                theme.glow.none
            },
        );

        // Crisp vertical left accent strip matching Material graph & pill anatomy.
        let strip_w = theme.scale_px(3.0);
        dl.rounded(
            Rect::new(pr.x + 1.0, pr.y + 3.0, strip_w, (pr.h - 6.0).max(4.0)),
            accent,
            strip_w * 0.5,
        );

        let inner = Rect::new(
            pr.x + strip_w + theme.scale_px(5.0),
            pr.y + 2.0,
            (pr.w - strip_w - theme.scale_px(9.0)).max(8.0),
            (pr.h - 4.0).max(8.0),
        );
        let cyc_w = (ring.cycle_badge.chars().count() as f32 * bcw + theme.scale_px(6.0))
            .min(inner.w * 0.32);
        let (cyc_r, txt_r) = inner.split_left(cyc_w);
        dl.text(
            cyc_r,
            ring.cycle_badge.as_str(),
            badge_font,
            true,
            accent,
            TextAlign::Left,
        );
        let offset_suffix = if ring.offset_steps != 0 {
            format!(" {:+}st", ring.offset_steps)
        } else {
            String::new()
        };
        let label = format!("{} · {}{offset_suffix}", ring.lane_name, ring.node_name);
        let max_c = ((txt_r.w - 2.0).max(8.0) / cw).floor().max(3.0) as usize;
        dl.text(
            Rect::new(txt_r.x + 2.0, txt_r.y, (txt_r.w - 2.0).max(0.0), txt_r.h),
            trim_label(&label, max_c),
            font,
            active,
            if ring.muted {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
        );
        dl.push_hit_rect(
            pr,
            HitTarget::Orbit(OrbitHit::PartPill {
                lane_id: ring.lane_id,
                placement_id: ring.placement_id,
                start_step: ring.start_step,
            }),
        );
    }
}
