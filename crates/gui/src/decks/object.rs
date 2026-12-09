//! GPU Object Stage Decks (`Placement`, `Section`, `Lane`, `Channel`):
//! 1. Top 1–2 Row Responsive Wrapping Rotary Knob & Stepped Switch Grid (`draw_param_pill_strip`)
//! 2. Horizontal Signal / Transform / Insert Chain Pill Ribbon (`[NOTES · Lead] → [Follow ×2] [+ Wrap]`)
//! 3. Full-Width ~75% 2D Stage:
//!    - **`Conductor Orbit`** Polyrhythmic Concentric Phase-Ring Visualizer (`Section` & `Placement`,
//!      toggling with Linear Evaluated Piano Roll + Bar-Exception Strip via `[Orbit | Roll]`)
//!    - Full-Width Evaluated Piano Roll (`Lane`)
//!    - Visual Channel Bus Signal Flow Stage (`Channel`)
//!
//! Zero hardcoded RGBA: all colors derive strictly from `&Theme`.

use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{EffectHit, HitTarget, ObjectHit, RackHit};
use crate::theme::Theme;
use crate::widgets::primitives::draw_dashed_rect_outline;
use crate::widgets::{
    draw_param_pill_strip, param_knob_grid_height, pill_scroll_window, CardShell, HStack, VStack,
};
use cadence_app::view::{
    ConductorOrbitRing, ConductorOrbitView, ControlView, ObjectChainPillKind, ObjectChainPillView,
    ObjectDeckView, ObjectPreviewView, ObjectStageMode, UiModeKind,
};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Target domain for co-emitted `ControlRow(idx)` hits inside [`crate::widgets::draw_param_pill_strip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlHitDomain {
    Object,
    Rack,
    Effect,
}

impl ControlHitDomain {
    pub(crate) fn hit_target(self, idx: usize) -> HitTarget {
        match self {
            Self::Object => HitTarget::Object(ObjectHit::ControlRow(idx)),
            Self::Rack => HitTarget::Rack(RackHit::ControlRow(idx)),
            Self::Effect => HitTarget::Effect(EffectHit::ControlRow(idx)),
        }
    }
}

pub fn draw_object(
    dl: &mut DisplayList,
    area: Rect,
    view: &ObjectDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let accent = if !view.warnings.is_empty() {
        theme.badges.warning
    } else {
        theme.accent.focus
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: &view.title,
            right_badge: Some(view.kind.label()),
            accent,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 120.0 || inner.h < 48.0 {
        return;
    }

    dl.with_clip(inner, |dl| {
        let mut stack = VStack::new(inner, 0.0);

        if !view.warnings.is_empty() && stack.fits(72.0) {
            let two_lines = view.warnings.len() > 1 && stack.remaining() >= 180.0;
            let banner_h = if two_lines { 38.0 } else { 22.0 };
            let banner = stack.take(banner_h);
            draw_warnings_banner(dl, banner, &view.warnings, two_lines, theme);
            stack.spacer(5.0);
        }

        // 1. Top 1–2 Row Wrapping Rotary Knob & Stepped Switch Grid (scalar / switch controls).
        let knob_controls: Vec<ControlView> = view
            .controls
            .iter()
            .filter(|c| !c.is_chain_item)
            .cloned()
            .collect();
        let has_stage =
            view.orbit.is_some() || view.preview.is_some() || !view.chain_pills.is_empty();
        if !knob_controls.is_empty() {
            let param_h = if has_stage && stack.remaining() >= 136.0 {
                param_knob_grid_height(knob_controls.len(), stack.width(), stack.remaining(), theme)
            } else {
                stack.remaining().min(
                    param_knob_grid_height(
                        knob_controls.len(),
                        stack.width(),
                        stack.remaining() * 2.4,
                        theme,
                    )
                    .max(stack.remaining()),
                )
            };
            if param_h >= 32.0 {
                let knob_area = stack.take(param_h);
                draw_param_pill_strip(
                    dl,
                    knob_area,
                    &knob_controls,
                    view.control_cursor,
                    ControlHitDomain::Object,
                    focused,
                    mode,
                    theme,
                );
                stack.spacer(4.0);
            }
        }

        // 2. Horizontal Signal / Transform / Insert Chain Pill Ribbon (`[NOTES] → [Follow ×2] [+ Wrap]`).
        let ribbon_h = theme.scale_px(26.0).clamp(22.0, 32.0);
        if (!view.chain_pills.is_empty() || view.can_wrap_chain)
            && stack.remaining() >= ribbon_h + 44.0
        {
            let ribbon_area = stack.take(ribbon_h);
            draw_chain_pill_ribbon(
                dl,
                ribbon_area,
                &view.chain_pills,
                view.can_wrap_chain,
                view.wrap_button_label,
                theme,
            );
            stack.spacer(4.0);
        }

        // 3. Primary ~70–75% 2D Visual Stage (`Conductor Orbit`, `Linear Roll`, or `Channel Bus Flow`).
        let stage_area = stack.take_remaining();
        if stage_area.h < 44.0 || stage_area.w < 120.0 {
            return;
        }

        let has_orbit_toggle = view.orbit.is_some() && view.preview.is_some();
        match (view.stage_mode, &view.orbit, &view.preview) {
            (ObjectStageMode::Orbit, Some(orbit), _) => {
                draw_conductor_orbit(dl, stage_area, orbit, has_orbit_toggle, theme);
            }
            (_, _, Some(preview)) => {
                draw_object_preview(
                    dl,
                    stage_area,
                    preview,
                    has_orbit_toggle,
                    view.stage_mode,
                    theme,
                );
            }
            (_, Some(orbit), None) => {
                draw_conductor_orbit(dl, stage_area, orbit, false, theme);
            }
            _ => {
                draw_channel_signal_stage(dl, stage_area, view, theme);
            }
        }
    });
}

fn draw_chain_pill_ribbon(
    dl: &mut DisplayList,
    row: Rect,
    pills: &[ObjectChainPillView],
    can_wrap: bool,
    wrap_label: &str,
    theme: &Theme,
) {
    if row.is_empty() {
        return;
    }
    dl.with_clip(row, |dl| {
        let s = theme.ui_scale().clamp(0.85, 1.50);
        let font = (theme.font.small - 0.5).max(9.5);
        let tag_font = (theme.font.small - 2.0).max(8.5);
        let cw = theme.char_width(font);
        let tcw = theme.char_width(tag_font);
        let gap = (4.0 * s).round().max(3.0);
        let pill_h = (row.h - 4.0).clamp(18.0, 26.0);
        let pill_y = row.y + (row.h - pill_h) * 0.5;

        let wrap_w = if can_wrap && !wrap_label.is_empty() {
            (wrap_label.chars().count() as f32 * cw + 16.0 * s).clamp(52.0, 92.0)
        } else {
            0.0
        };
        let avail_for_pills = (row.w
            - if wrap_w > 0.0 {
                wrap_w + gap + 4.0
            } else {
                0.0
            })
        .max(48.0);

        let widths: Vec<f32> = pills
            .iter()
            .map(|p| {
                let tag_w = p.tag.chars().count().min(8) as f32 * tcw + 8.0;
                let lbl_chars = p.label.chars().count().min(16)
                    + if p.detail.is_empty() {
                        0
                    } else {
                        p.detail.chars().count().min(10) + 2
                    };
                let extra = if p.bypassed { 26.0 } else { 0.0 }
                    + p.shared_badge.as_ref().map_or(0.0, |_| 22.0)
                    + if p.warning { 38.0 } else { 0.0 };
                (tag_w + lbl_chars as f32 * cw + extra + 16.0).clamp(68.0, 224.0)
            })
            .collect();

        let active_idx = pills.iter().position(|p| p.selected).unwrap_or(0);
        let (start, end) = pill_scroll_window(&widths, active_idx, avail_for_pills, gap);
        let mut strip = HStack::new(Rect::new(row.x, pill_y, avail_for_pills, pill_h), gap);

        if start > 0 {
            let r = strip.take_full(12.0);
            dl.text(r, "◀", tag_font, true, theme.text.muted, TextAlign::Center);
        }

        for (vis_i, idx) in (start..end).enumerate() {
            if vis_i > 0 && strip.remaining() >= 24.0 {
                let arr = strip.take_full(10.0);
                dl.text(
                    arr,
                    "→",
                    tag_font,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
            let p = &pills[idx];
            let pw = widths[idx].min(strip.remaining());
            if pw < 44.0 {
                break;
            }
            let pr = strip.take_full(pw);
            let accent = if p.warning {
                theme.badges.warning
            } else if p.bypassed {
                theme.badges.bypass
            } else {
                match p.kind {
                    ObjectChainPillKind::Effect | ObjectChainPillKind::Source => theme.accent.focus,
                    ObjectChainPillKind::Macro
                    | ObjectChainPillKind::Modulation
                    | ObjectChainPillKind::Control => theme.accent.modulation,
                    ObjectChainPillKind::Stage | ObjectChainPillKind::Duck => theme.accent.routing,
                    ObjectChainPillKind::Link => theme.badges.pointer,
                }
            };

            let (bg, border, _) = theme.pill_colors(accent, p.selected);
            dl.panel(
                pr,
                bg,
                border,
                theme.radii.badge,
                if p.selected { 1.3 } else { 1.0 },
                if p.selected { 0.16 } else { 0.0 },
            );

            let mut inner = pr.inset(5.0, 1.0);
            let tag_w = (p.tag.chars().count().min(8) as f32 * tcw + 6.0).min(inner.w * 0.34);
            let (tag_r, rest) = inner.split_left(tag_w);
            dl.text(
                tag_r,
                trim_label(&p.tag, 8),
                tag_font,
                true,
                accent,
                TextAlign::Left,
            );
            inner = Rect::new(rest.x + 3.0, rest.y, (rest.w - 3.0).max(0.0), rest.h);

            // Trailing status badges (`BYP`, `×N`, `⚠ CTRL`) so tests & studio users see exact state!
            let mut right_reserve = 0.0_f32;
            if p.warning && inner.w >= 46.0 {
                let bw = (6.0 * tcw + 6.0).min(inner.w * 0.45);
                let br = Rect::new(
                    inner.right() - bw,
                    inner.y + 1.0,
                    bw,
                    (inner.h - 2.0).max(10.0),
                );
                dl.text(
                    br,
                    "⚠ CTRL",
                    tag_font,
                    true,
                    theme.badges.warning,
                    TextAlign::Right,
                );
                right_reserve += bw + 3.0;
            }
            if let Some(shared) = &p.shared_badge {
                if inner.w - right_reserve >= 26.0 {
                    let bw = (shared.chars().count() as f32 * tcw + 4.0).min(24.0);
                    let br = Rect::new(
                        inner.right() - right_reserve - bw,
                        inner.y + 1.0,
                        bw,
                        (inner.h - 2.0).max(10.0),
                    );
                    dl.text(
                        br,
                        shared.as_str(),
                        tag_font,
                        true,
                        theme.badges.pointer,
                        TextAlign::Right,
                    );
                    right_reserve += bw + 3.0;
                }
            }
            if p.bypassed && inner.w - right_reserve >= 28.0 {
                let bw = (3.0 * tcw + 4.0).min(26.0);
                let br = Rect::new(
                    inner.right() - right_reserve - bw,
                    inner.y + 1.0,
                    bw,
                    (inner.h - 2.0).max(10.0),
                );
                dl.text(
                    br,
                    "BYP",
                    tag_font,
                    true,
                    theme.badges.bypass,
                    TextAlign::Right,
                );
                right_reserve += bw + 3.0;
            }

            let text_w = (inner.w - right_reserve).max(0.0);
            if text_w >= 14.0 {
                let summary = if p.detail.is_empty() || p.detail == p.label {
                    p.label.clone()
                } else {
                    format!("{} · {}", p.label, p.detail)
                };
                let max_c = (text_w / cw).floor().max(2.0) as usize;
                dl.text(
                    Rect::new(inner.x, inner.y, text_w, inner.h),
                    trim_label(&summary, max_c),
                    font,
                    p.selected,
                    if p.bypassed {
                        theme.text.muted
                    } else {
                        theme.text.primary
                    },
                    TextAlign::Left,
                );
            }
            dl.push_hit_rect(
                pr,
                HitTarget::Object(ObjectHit::ControlRow(p.control_index)),
            );
        }

        if end < pills.len() {
            let r = Rect::new(avail_for_pills + row.x - 12.0, pill_y, 12.0, pill_h);
            dl.text(r, "▶", tag_font, true, theme.text.muted, TextAlign::Center);
        }

        if wrap_w > 0.0 {
            let wr = Rect::new(row.right() - wrap_w, pill_y, wrap_w, pill_h);
            let (wbg, wbdr, wfg) = theme.pill_colors(theme.accent.edit, false);
            dl.panel(wr, wbg, wbdr, theme.radii.pill, 1.0, 0.08);
            dl.text(wr, wrap_label, font, true, wfg, TextAlign::Center);
            dl.push_hit_rect(wr, HitTarget::Object(ObjectHit::WrapChain));
        }
    });
}

fn draw_stage_lens_toggle(
    dl: &mut DisplayList,
    header_row: Rect,
    active_mode: ObjectStageMode,
    theme: &Theme,
) -> f32 {
    let toggle_w = 96.0_f32.min(header_row.w * 0.36);
    if toggle_w < 64.0 {
        return 0.0;
    }
    let pill_h = (header_row.h - 2.0).clamp(14.0, 18.0);
    let box_r = Rect::new(
        header_row.right() - toggle_w,
        header_row.y,
        toggle_w,
        pill_h,
    );
    dl.panel(
        box_r,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.pill,
        1.0,
        0.0,
    );
    let half_w = box_r.w * 0.5;
    let font = (theme.font.small - 2.0).max(8.5);
    for (i, (mode, label)) in [
        (ObjectStageMode::Orbit, "Orbit"),
        (ObjectStageMode::Roll, "Roll"),
    ]
    .into_iter()
    .enumerate()
    {
        let seg = Rect::new(box_r.x + i as f32 * half_w, box_r.y, half_w, box_r.h);
        let is_active = active_mode == mode;
        if is_active {
            let (bg, border, fg) = theme.pill_colors(theme.accent.focus, true);
            dl.panel(seg.inset(1.0, 1.0), bg, border, theme.radii.pill, 1.0, 0.14);
            dl.text(seg, label, font, true, fg, TextAlign::Center);
        } else {
            dl.text(seg, label, font, false, theme.text.muted, TextAlign::Center);
        }
        dl.push_hit_rect(seg, HitTarget::Object(ObjectHit::StageMode(mode)));
    }
    toggle_w + 8.0
}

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

fn draw_conductor_orbit(
    dl: &mut DisplayList,
    area: Rect,
    orbit: &ConductorOrbitView,
    show_lens_toggle: bool,
    theme: &Theme,
) {
    let mut shell = CardShell::stage_glass(theme.radii.panel, 8.0, 6.0);
    shell.shadow_offset_y = 1.5;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.14;
    shell.sheen_inset_x = 8.0;
    let content = shell.draw(dl, area, theme);

    dl.with_clip(area.inset(1.0, 1.0), |dl| {
        let header_h = 19.0_f32.min(content.h);
        let (header_row, rest) = content.split_top(header_h);
        let right_used = if show_lens_toggle {
            draw_stage_lens_toggle(dl, header_row, ObjectStageMode::Orbit, theme)
        } else {
            0.0
        };
        let title_w = (header_row.w - right_used).max(32.0);
        let header_font = theme.font.small - 0.5;
        let max_c = (title_w / theme.char_width(header_font)).floor().max(4.0) as usize;
        dl.text(
            Rect::new(
                header_row.x,
                header_row.y,
                title_w,
                (header_row.h - 2.0).max(10.0),
            ),
            trim_label(&orbit.header, max_c),
            header_font,
            true,
            theme.accent.routing,
            TextAlign::Left,
        );
        dl.fill(
            Rect::new(header_row.x, header_row.bottom() - 1.0, header_row.w, 1.0),
            theme.dimmed(theme.border.subtle, 0.78),
        );

        let (_, body) = rest.split_top(4.0_f32.min(rest.h));
        if body.w < 60.0 || body.h < 40.0 {
            return;
        }
        if orbit.rings.is_empty() {
            dl.text(
                body,
                "No active polyrhythmic placements in span · press C to place material",
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Center,
            );
            return;
        }

        let (cx, cy, callout_w, inner_r, outer_r) = orbit_stage_geometry(body);
        let ring_count = orbit.rings.len();

        // Subtle radial beat / downbeat clock graticules (`12`, `3`, `6`, `9` o'clock).
        for q in 0..4 {
            let norm = q as f32 * 0.25;
            let p0 = orbit_point(cx, cy, inner_r * 0.55, norm);
            let p1 = orbit_point(cx, cy, outer_r + 6.0, norm);
            let col = if q == 0 {
                theme.dimmed(theme.accent.playhead, 0.52)
            } else {
                theme.dimmed(theme.border.grid_beat, 0.48)
            };
            dl.polyline(&[p0, p1], if q == 0 { 1.4 } else { 1.0 }, col, 0.0, None);
        }

        // Center hub anchor dot.
        dl.rounded(
            Rect::new(cx - 3.0, cy - 3.0, 6.0, 6.0),
            theme.border.hairline,
            3.0,
        );

        // Master sweeping playhead phase ray across all concentric rings when playing.
        if let Some(ph_norm) = orbit.master_playhead_norm {
            let ray_end = orbit_point(cx, cy, outer_r + 7.0, ph_norm);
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
            let track_col_base = theme.track_color(ring.color_index);
            let ring_accent = if ring.muted {
                theme.badges.bypass
            } else if ring.is_hero {
                theme.lit_accent(track_col_base, 0.14)
            } else {
                track_col_base
            };

            // 1. Circular orbit track.
            let circle_pts = sample_orbit_circle(cx, cy, r, 64);
            let track_alpha = if ring.is_hero { 0.52 } else { 0.28 };
            dl.polyline(
                &circle_pts,
                if ring.is_hero { 2.2 } else { 1.4 },
                theme.dimmed(ring_accent, track_alpha),
                if ring.is_hero && !ring.muted {
                    0.10
                } else {
                    0.0
                },
                None,
            );

            // 2. Evaluated note gate arcs + onset constellation dots around the ring.
            for note in &ring.notes {
                let radial_jitter = (note.pitch_norm - 0.5) * 3.5;
                let nr = (r + radial_jitter).max(8.0);
                if note.gate_norm > 0.012 {
                    let segs = ((note.gate_norm * 40.0).ceil() as usize).clamp(2, 24);
                    let gate_pts =
                        sample_orbit_arc(cx, cy, nr, note.angle_norm, note.gate_norm, segs);
                    let arc_col = if note.local_exception {
                        theme.accent.modulation
                    } else {
                        ring_accent
                    };
                    dl.polyline(
                        &gate_pts,
                        if ring.is_hero { 2.8 } else { 2.0 },
                        theme.dimmed(arc_col, 0.38 + 0.44 * note.velocity),
                        if ring.is_hero { 0.16 } else { 0.06 },
                        None,
                    );
                }
                let (nx, ny) = orbit_point(cx, cy, nr, note.angle_norm);
                let dot_r = if ring.is_hero {
                    2.4 + 1.2 * note.velocity
                } else {
                    1.8 + 0.9 * note.velocity
                };
                let dot_col = if note.local_exception {
                    theme.accent.modulation
                } else {
                    ring_accent
                };
                let sounding = ring.playhead_angle_norm.is_some_and(|ph| {
                    let d = (ph - note.angle_norm).rem_euclid(1.0);
                    d <= note.gate_norm.max(0.03)
                });
                dl.rounded_glow(
                    Rect::new(nx - dot_r, ny - dot_r, dot_r * 2.0, dot_r * 2.0),
                    if sounding {
                        theme.lit_accent(dot_col, 0.25)
                    } else {
                        dot_col
                    },
                    dot_r,
                    if sounding {
                        theme.glow.active_note
                    } else if ring.is_hero {
                        0.28
                    } else {
                        0.12
                    },
                );
            }

            // 3. Per-ring live playhead bead (reflecting polyrhythmic cycle wrap!).
            if let Some(ph) = ring.playhead_angle_norm {
                let (px, py) = orbit_point(cx, cy, r, ph);
                dl.rounded_glow(
                    Rect::new(px - 3.5, py - 3.5, 7.0, 7.0),
                    theme.accent.playhead,
                    3.5,
                    theme.glow.playhead,
                );
            }

            // 4. Draggable angular `offset_steps` Phase Handle marker.
            let (hx, hy) = orbit_point(cx, cy, r, ring.phase_angle_norm);
            let hr = if ring.is_hero { 5.0 } else { 3.8 };
            let handle_rect = Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0);
            dl.panel(
                handle_rect,
                theme.surface.elevated,
                ring_accent,
                hr,
                if ring.is_hero { 1.6 } else { 1.2 },
                if ring.is_hero { 0.24 } else { 0.08 },
            );
            let hit_pad = 4.0;
            dl.push_hit_rect(
                Rect::new(
                    handle_rect.x - hit_pad,
                    handle_rect.y - hit_pad,
                    handle_rect.w + hit_pad * 2.0,
                    handle_rect.h + hit_pad * 2.0,
                ),
                HitTarget::Object(ObjectHit::OrbitPhaseHandle {
                    placement_id: ring.placement_id,
                    cycle_steps: ring.cycle_steps,
                    center_x_bits: cx.to_bits(),
                    center_y_bits: cy.to_bits(),
                }),
            );
        }

        // 5. Left & Right margin Clickable Part Callout Pills (`[1b] Drums · Kick`) + leader lines.
        if callout_w >= 96.0 {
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

fn orbit_stage_geometry(body: Rect) -> (f32, f32, f32, f32, f32) {
    let cx = body.x + body.w * 0.5;
    let cy = body.y + body.h * 0.52;
    let callout_w = if body.w >= 460.0 {
        (body.w * 0.23).clamp(108.0, 210.0)
    } else {
        0.0
    };
    let avail_diam = ((body.w - callout_w * 2.0 - 16.0).max(80.0)).min((body.h - 10.0).max(56.0));
    let outer_r = (avail_diam * 0.46).max(22.0);
    let inner_r = (outer_r * 0.28).clamp(12.0, outer_r - 6.0);
    (cx, cy, callout_w, inner_r, outer_r)
}

/// Outside-in concentric radius for `Conductor Orbit` ring `idx` (`0` = outermost ring matching
/// the top-most callout card down to `ring_count - 1` = innermost ring matching the lowest card).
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
) -> Vec<OrbitCalloutSlot> {
    let pill_h = 22.0_f32;
    let gap = 5.0_f32;
    let side_rows = ring_count.div_ceil(2);
    let col_h = if side_rows == 0 {
        0.0
    } else {
        side_rows as f32 * pill_h + (side_rows - 1) as f32 * gap
    };
    let min_y = body.y + 4.0;
    let max_y = (body.bottom() - col_h - 4.0).max(min_y);
    let start_y = (cy - outer_r * 0.72 - pill_h * 0.5).clamp(min_y, max_y);

    let mut left_y = start_y;
    let mut right_y = start_y;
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
                (pill_edge_x + 10.0).min(rx - 3.0)
            } else {
                (pill_edge_x - 10.0).max(rx + 3.0)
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
    let font = (theme.font.small - 1.0).max(9.0);
    let badge_font = (theme.font.small - 2.0).max(8.5);
    let cw = theme.char_width(font);
    let bcw = theme.char_width(badge_font);
    let slots = orbit_callout_slots(body, callout_w, (cx, cy, inner_r, outer_r), rings.len());

    for slot in slots {
        let ring = &rings[slot.idx];
        let pr = slot.pill_rect;
        let accent = if ring.muted {
            theme.badges.bypass
        } else {
            theme.track_color(ring.color_index)
        };

        if let Some(pts) = slot.wire {
            let (rx, ry) = pts[2];
            dl.polyline(
                &pts,
                if ring.is_hero { 1.35 } else { 1.05 },
                theme.dimmed(accent, if ring.is_hero { 0.64 } else { 0.38 }),
                0.0,
                None,
            );
            dl.rounded(
                Rect::new(rx - 2.2, ry - 2.2, 4.4, 4.4),
                theme.dimmed(accent, if ring.is_hero { 0.85 } else { 0.58 }),
                2.2,
            );
        }
        let (bg, border, _) = theme.pill_colors(accent, ring.is_hero);
        dl.panel(
            pr,
            bg,
            border,
            theme.radii.badge,
            if ring.is_hero { 1.4 } else { 1.0 },
            if ring.is_hero { 0.16 } else { 0.0 },
        );

        let inner = pr.inset(5.0, 2.0);
        let cyc_w = (ring.cycle_badge.chars().count() as f32 * bcw + 6.0).min(inner.w * 0.30);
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
        let max_c = ((txt_r.w - 3.0).max(8.0) / cw).floor().max(3.0) as usize;
        dl.text(
            Rect::new(txt_r.x + 3.0, txt_r.y, (txt_r.w - 3.0).max(0.0), txt_r.h),
            trim_label(&label, max_c),
            font,
            ring.is_hero,
            if ring.muted {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
        );
        dl.push_hit_rect(
            pr,
            HitTarget::Object(ObjectHit::OrbitPartPill {
                lane_id: ring.lane_id,
                placement_id: ring.placement_id,
                start_step: ring.start_step,
            }),
        );
    }
}

fn draw_channel_signal_stage(
    dl: &mut DisplayList,
    area: Rect,
    view: &ObjectDeckView,
    theme: &Theme,
) {
    let mut shell = CardShell::stage_glass(theme.radii.panel, 10.0, 8.0);
    shell.shadow_offset_y = 1.5;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.12;
    let content = shell.draw(dl, area, theme);

    dl.with_clip(area.inset(1.0, 1.0), |dl| {
        let (fx_count, send_count, duck_count, out_lbl) =
            match view.channel_flow_summary.as_ref() {
                Some(sum) => (
                    sum.fx_count,
                    sum.send_count,
                    sum.duck_count,
                    sum.output_label.as_str(),
                ),
                None => (
                    view.chain_pills
                        .iter()
                        .filter(|p| p.kind == ObjectChainPillKind::Effect)
                        .count(),
                    0,
                    view.chain_pills
                        .iter()
                        .filter(|p| p.kind == ObjectChainPillKind::Duck)
                        .count(),
                    "Master",
                ),
            };

        let header_h = 18.0_f32.min(content.h);
        let (hdr, body) = content.split_top(header_h);
        dl.text(
            hdr,
            format!(
                "SIGNAL BUS FLOW  ·  {fx_count} FX  ·  {send_count} SEND{}  ·  {duck_count} DUCK{}  →  {out_lbl}",
                if send_count == 1 { "" } else { "S" },
                if duck_count == 1 { "" } else { "S" },
            ),
            theme.font.small - 0.5,
            true,
            theme.accent.routing,
            TextAlign::Left,
        );
        if body.h < 28.0 || body.w < 160.0 {
            return;
        }
        let nodes = [
            ("INPUT", "Sources", theme.accent.routing),
            (
                "INSERTS",
                if fx_count == 0 { "Clean" } else { "Active FX" },
                theme.accent.focus,
            ),
            ("FADER / PAN", "32-bit Float", theme.accent.playhead),
            ("OUTPUT", out_lbl, theme.accent.modulation),
        ];
        let node_h = 36.0_f32.min(body.h - 4.0);
        let ny = body.y + (body.h - node_h) * 0.5;
        let gap = 18.0_f32;
        let node_w = ((body.w - gap * 3.0) / 4.0).clamp(44.0, 190.0);
        let total_w = node_w * 4.0 + gap * 3.0;
        let start_x = body.x + ((body.w - total_w) * 0.5).max(0.0);

        for (i, (tag, sub, col)) in nodes.iter().enumerate() {
            let nx = start_x + i as f32 * (node_w + gap);
            let nr = Rect::new(nx, ny, node_w, node_h);
            dl.quad_full(
                nr,
                QuadStyle::gradient(theme.surface.elevated, theme.surface.recessed)
                    .with_radius(theme.radii.panel.min(6.0))
                    .with_border(theme.subtle_border(*col), 1.0),
            );
            let inner_n = nr.inset(6.0, 3.0);
            let (top_n, bot_n) = inner_n.split_top(inner_n.h * 0.48);
            dl.text(top_n, *tag, theme.font.small - 1.5, true, *col, TextAlign::Center);
            let max_c = (bot_n.w / theme.char_width(theme.font.small - 0.5))
                .floor()
                .max(3.0) as usize;
            dl.text(
                bot_n,
                trim_label(sub, max_c),
                theme.font.small - 0.5,
                false,
                theme.text.primary,
                TextAlign::Center,
            );
            if i < 3 {
                let ax = nr.right();
                dl.text(
                    Rect::new(ax, ny, gap, node_h),
                    "→",
                    theme.font.small,
                    true,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
        }
    });
}

fn draw_warnings_banner(
    dl: &mut DisplayList,
    area: Rect,
    warnings: &[String],
    two_lines: bool,
    theme: &Theme,
) {
    if warnings.is_empty() || area.w < 80.0 || area.h < 18.0 {
        return;
    }
    let col = theme.badges.warning;
    let (banner_bg, banner_border, badge_fg) = theme.pill_colors(col, false);
    dl.panel(area, banner_bg, banner_border, theme.radii.badge, 1.0, 0.14);
    let inner = area.inset(6.0, 2.0);
    let badge_font = theme.font.small - 1.0;
    let badge_cw = theme.char_width(badge_font);
    let badge_label = if warnings.len() == 1 {
        "⚠ WARN".to_string()
    } else {
        format!("⚠ {} WARN", warnings.len())
    };
    let badge_w = (badge_label.chars().count() as f32 * badge_cw + 12.0).min(inner.w * 0.35);
    let badge_h = 16.0_f32.min(inner.h);
    let badge_r = Rect::new(
        inner.x,
        inner.y + (inner.h - badge_h) * 0.5,
        badge_w,
        badge_h,
    );
    dl.rounded(
        badge_r,
        theme.translucent_tint(col, 0.92),
        theme.radii.badge,
    );
    dl.text(
        badge_r,
        badge_label,
        badge_font,
        true,
        badge_fg,
        TextAlign::Center,
    );

    let text_x = badge_r.right() + 8.0;
    let text_w = (inner.right() - text_x).max(0.0);
    if text_w < 24.0 {
        return;
    }
    let font = theme.font.small - 0.5;
    let max_c = (text_w / theme.char_width(font)).floor().max(4.0) as usize;
    if two_lines && warnings.len() >= 2 {
        let (line1, line2) = Rect::new(text_x, inner.y, text_w, inner.h).split_top(inner.h * 0.5);
        dl.text(
            line1,
            trim_label(&warnings[0], max_c),
            font,
            false,
            theme.text.primary,
            TextAlign::Left,
        );
        let second = if warnings.len() > 2 {
            format!("{} (+{} more)", warnings[1], warnings.len() - 2)
        } else {
            warnings[1].clone()
        };
        dl.text(
            line2,
            trim_label(&second, max_c),
            font,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
    } else {
        let msg = if warnings.len() > 1 {
            format!("{} (+{} more)", warnings[0], warnings.len() - 1)
        } else {
            warnings[0].clone()
        };
        dl.text(
            Rect::new(text_x, inner.y, text_w, inner.h),
            trim_label(&msg, max_c),
            font,
            false,
            theme.text.primary,
            TextAlign::Left,
        );
    }
}

fn draw_object_preview(
    dl: &mut DisplayList,
    area: Rect,
    preview: &ObjectPreviewView,
    show_lens_toggle: bool,
    active_mode: ObjectStageMode,
    theme: &Theme,
) {
    if area.w < 120.0 || area.h < 44.0 {
        return;
    }
    let mut shell = CardShell::stage_glass(theme.radii.panel, 8.0, 6.0);
    shell.shadow_offset_y = 1.5;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.12;
    shell.sheen_inset_x = 8.0;
    let content = shell.draw(dl, area, theme);

    dl.with_clip(area.inset(1.0, 1.0), |dl| {
        let header_h = 19.0_f32.min(content.h);
        let (header_row, rest) = content.split_top(header_h);
        let right_used = if show_lens_toggle {
            draw_stage_lens_toggle(dl, header_row, active_mode, theme)
        } else {
            0.0
        };
        let header_w = (header_row.w - right_used).max(32.0);
        let header_font = theme.font.small - 0.5;
        let max_header_c = (header_w / theme.char_width(header_font)).floor().max(4.0) as usize;
        dl.text(
            Rect::new(
                header_row.x,
                header_row.y,
                header_w,
                (header_row.h - 2.0).max(10.0),
            ),
            trim_label(&preview.header, max_header_c),
            header_font,
            true,
            if preview.is_silence {
                theme.text.muted
            } else {
                theme.accent.routing
            },
            TextAlign::Left,
        );
        dl.fill(
            Rect::new(header_row.x, header_row.bottom() - 1.0, header_row.w, 1.0),
            theme.dimmed(theme.border.subtle, 0.78),
        );

        let (_, raw_body) = rest.split_top(4.0_f32.min(rest.h));
        if raw_body.h < 16.0 || raw_body.w < 40.0 {
            return;
        }

        // Optional clickable Bar-Exception Strip beneath the linear piano roll.
        let has_exc_strip = !preview.exception_bars.is_empty()
            && preview.placement_id.is_some()
            && raw_body.h >= 58.0;
        let (body, exc_strip) = if has_exc_strip {
            let (b, strip) = raw_body.split_bottom(20.0);
            (Rect::new(b.x, b.y, b.w, (b.h - 3.0).max(16.0)), Some(strip))
        } else {
            (raw_body, None)
        };

        if let (Some(strip), Some(placement_id)) = (exc_strip, preview.placement_id) {
            let badge_font = (theme.font.small - 1.5).max(8.5);
            let bcw = theme.char_width(badge_font);
            let mut hs = HStack::new(strip, 4.0);
            let lbl = hs.take_full(62.0);
            dl.text(
                lbl,
                "EXCEPTIONS",
                badge_font,
                true,
                theme.accent.modulation,
                TextAlign::Left,
            );
            for &(bar_off, count) in &preview.exception_bars {
                let txt = format!("Bar +{} ({count})", bar_off + 1);
                let pw = (txt.chars().count() as f32 * bcw + 12.0).min(hs.remaining());
                if pw < 36.0 {
                    break;
                }
                let pr = hs.take_full(pw);
                let (pbg, pbdr, pfg) = theme.pill_colors(theme.accent.modulation, false);
                dl.panel(pr, pbg, pbdr, theme.radii.badge, 1.0, 0.10);
                dl.text(pr, txt, badge_font, true, pfg, TextAlign::Center);
                dl.push_hit_rect(
                    pr,
                    HitTarget::Object(ObjectHit::ExceptionBar {
                        placement_id,
                        bar_offset: bar_off,
                    }),
                );
            }
        }

        if preview.is_silence {
            let card_w = (body.w - 16.0).clamp(120.0, 280.0).min(body.w);
            let card_h = (body.h - 12.0).clamp(42.0, 80.0).min(body.h);
            let card = Rect::new(
                body.x + (body.w - card_w) * 0.5,
                body.y + (body.h - card_h) * 0.5,
                card_w,
                card_h,
            );
            dl.rounded(
                card,
                theme.dimmed(theme.surface.canvas, 0.85),
                theme.radii.panel,
            );
            draw_dashed_rect_outline(dl, card, 1.2, theme.border.hairline, 5.0, 4.0);
            let card_inner = card.inset(8.0, 5.0);
            let (title_r, hint_r) = card_inner.split_top((card_inner.h * 0.52).max(14.0));
            dl.text(
                title_r,
                "⊘ SILENCE",
                theme.font.body,
                true,
                theme.text.secondary,
                TextAlign::Center,
            );
            if !preview.empty_hint.is_empty() && hint_r.h >= 12.0 {
                let max_c = (hint_r.w / theme.char_width(theme.font.small))
                    .floor()
                    .max(4.0) as usize;
                dl.text(
                    hint_r,
                    trim_label(&preview.empty_hint, max_c),
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
            return;
        }

        let label_col_w = if body.w >= 180.0 { 32.0 } else { 0.0 };
        let (pitch_col, roll_outer) = body.split_left(label_col_w);
        let roll = if label_col_w > 0.0 {
            let (_, r) = roll_outer.split_left(4.0_f32.min(roll_outer.w));
            r
        } else {
            roll_outer
        };

        let lo = preview.min_midi;
        let hi = preview.max_midi.max(lo.saturating_add(1));

        if label_col_w > 0.0 {
            let lbl_font = (theme.font.small - 1.5).max(8.5);
            let lbl_h = 13.0_f32.min(pitch_col.h * 0.5);
            dl.text(
                Rect::new(pitch_col.x, pitch_col.y, pitch_col.w, lbl_h),
                preview.max_note,
                lbl_font,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
            if pitch_col.h >= 64.0 {
                dl.text(
                    Rect::new(
                        pitch_col.x,
                        pitch_col.y + (pitch_col.h - lbl_h) * 0.5,
                        pitch_col.w,
                        lbl_h,
                    ),
                    preview.mid_note,
                    lbl_font,
                    false,
                    theme.dimmed(theme.text.muted, 0.65),
                    TextAlign::Right,
                );
            }
            dl.text(
                Rect::new(
                    pitch_col.x,
                    (pitch_col.bottom() - lbl_h).max(pitch_col.y),
                    pitch_col.w,
                    lbl_h,
                ),
                preview.min_note,
                lbl_font,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
        }

        dl.panel(
            roll,
            theme.dimmed(theme.surface.canvas, 0.84),
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );

        let plot = roll.inset(1.0, 2.0);
        if plot.w < 12.0 || plot.h < 10.0 {
            return;
        }
        dl.with_clip(roll.inset(1.0, 1.0), |dl| {
            let total_steps = preview.total_steps.max(1);
            let total_f = total_steps as f32;
            let step_to_x = |s: f32| plot.x + (s / total_f) * plot.w;
            let pitch_span = f32::from(hi - lo).max(1.0);
            let note_h = (plot.h / (pitch_span + 1.0)).clamp(3.0, 9.0);
            let usable_h = (plot.h - note_h).max(0.0);

            for midi in lo..=hi {
                if midi.is_multiple_of(12) {
                    let norm_y = 1.0 - f32::from(midi - lo) / pitch_span;
                    let gy = plot.y + norm_y * usable_h + note_h * 0.5;
                    dl.fill(
                        Rect::new(plot.x, gy, plot.w, 1.0),
                        theme.dimmed(theme.grid_line(false), 0.55),
                    );
                }
            }

            let sp_beat = u32::from(preview.steps_per_beat.max(1));
            let sp_bar = u32::from(preview.steps_per_bar.max(1));
            let px_per_beat = plot.w * (sp_beat as f32 / total_f);
            let px_per_bar = plot.w * (sp_bar as f32 / total_f);
            if px_per_beat >= 10.0 {
                let mut step = sp_beat;
                while step < total_steps {
                    if !step.is_multiple_of(sp_bar) {
                        let bx = step_to_x(step as f32);
                        dl.fill(
                            Rect::new(bx, plot.y, 1.0, plot.h),
                            theme.dimmed(theme.grid_line(true), 0.50),
                        );
                    }
                    step += sp_beat;
                }
            }
            if px_per_bar >= 12.0 {
                let mut step = sp_bar;
                while step < total_steps {
                    let bx = step_to_x(step as f32);
                    dl.fill(
                        Rect::new(bx, plot.y, 1.0, plot.h),
                        theme.dimmed(theme.grid_line(true), 0.85),
                    );
                    step += sp_bar;
                }
            }

            if preview.notes.is_empty() {
                let max_c = (plot.w / theme.char_width(theme.font.small))
                    .floor()
                    .max(4.0) as usize;
                dl.text(
                    plot.inset(6.0, 0.0),
                    trim_label(&preview.empty_hint, max_c),
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            } else {
                let radius = theme.radii.note.min(note_h * 0.45);
                for note in &preview.notes {
                    let x0 = step_to_x(note.step);
                    let gate = note.gate.max(0.25);
                    let x1 = step_to_x((note.step + gate).min(total_f));
                    if x1 <= plot.x || x0 >= plot.right() {
                        continue;
                    }
                    let nw = (x1 - x0).max(3.0).min((plot.right() - x0).max(0.0));
                    if nw <= 0.5 {
                        continue;
                    }
                    let norm_y = 1.0 - f32::from(note.midi.clamp(lo, hi) - lo) / pitch_span;
                    let ny = plot.y + norm_y * usable_h;
                    let nr = Rect::new(x0, ny, nw, note_h);
                    let vel = note.velocity.clamp(0.0, 1.0);
                    let base = if note.local_exception {
                        theme.accent.modulation
                    } else {
                        theme.accent.focus
                    };
                    let sounding = preview
                        .playhead_step
                        .is_some_and(|ph| ph >= note.step && ph <= note.step + gate);
                    let fill = if sounding {
                        theme.dimmed(theme.lit_accent(base, 0.20), 0.96)
                    } else {
                        theme.dimmed(
                            theme.shaded_accent(base, 0.68 + 0.32 * vel),
                            0.44 + 0.52 * vel,
                        )
                    };
                    let glow = if sounding {
                        theme.glow.active_note
                    } else if note.local_exception {
                        0.18
                    } else {
                        0.0
                    };
                    dl.rounded_glow(nr, fill, radius, glow);
                }
            }

            if let Some(ph) = preview.playhead_step {
                if ph.is_finite() && ph >= 0.0 && ph <= total_f {
                    let px = step_to_x(ph).clamp(plot.x, (plot.right() - 1.5).max(plot.x));
                    dl.rounded_glow(
                        Rect::new(px - 0.75, plot.y, 1.5, plot.h),
                        theme.accent.playhead,
                        0.5,
                        theme.glow.playhead,
                    );
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::layout::DeckKind;
    use cadence_app::view::{ObjectPreviewNote, OrbitNoteDot};

    fn sample_control(idx: usize, label: &str, is_chain_item: bool) -> ControlView {
        ControlView {
            control_index: idx,
            module: if is_chain_item { "CHAIN" } else { "VOICE" },
            label: label.into(),
            display: format!("{idx}%"),
            normalized: if is_chain_item { None } else { Some(0.5) },
            base_normalized: if is_chain_item { None } else { Some(0.5) },
            default_normalized: None,
            bipolar: idx == 0,
            discrete: false,
            steppable: true,
            is_chain_item,
            disabled: false,
            address: None,
            controlled: false,
            driver_pills: Vec::new(),
            driver_pill_kinds: Vec::new(),
            driver_bypassed: false,
            pinned: false,
            selected: idx == 0,
            active_edit: false,
            midi_badge: None,
            midi_learning: false,
        }
    }

    #[test]
    fn draw_object_renders_conductor_orbit_rings_phase_handles_and_roll_toggle_cleanly() {
        let theme = Theme::cadence_dark();
        let controls = vec![
            sample_control(0, "Transpose", false),
            sample_control(1, "Dynamics", false),
            sample_control(2, "Feel", false),
            sample_control(3, "Follow", true),
            sample_control(4, "Vel", true),
        ];
        let chain_pills = vec![
            ObjectChainPillView {
                control_index: 3,
                kind: ObjectChainPillKind::Stage,
                tag: "FOLLOW".into(),
                label: "Follow".into(),
                detail: "Chord".into(),
                bypassed: true,
                shared_badge: Some("×3".into()),
                warning: false,
                selected: false,
            },
            ObjectChainPillView {
                control_index: 4,
                kind: ObjectChainPillKind::Control,
                tag: "CTRL".into(),
                label: "Vel".into(),
                detail: "cutoff".into(),
                bypassed: false,
                shared_badge: None,
                warning: true,
                selected: false,
            },
        ];
        let orbit = ConductorOrbitView {
            header: "CONDUCTOR ORBIT · ~Chorus · 4 bars · 2 rings".into(),
            section_name: Some("Chorus".into()),
            span_steps: 64,
            steps_per_bar: 16,
            steps_per_beat: 4,
            master_playhead_norm: Some(0.25),
            rings: vec![
                ConductorOrbitRing {
                    lane_id: 10,
                    placement_id: 101,
                    start_step: 0,
                    color_index: 0,
                    lane_name: "Drums".into(),
                    node_name: "Kick".into(),
                    instrument_name: "909".into(),
                    cycle_steps: 16,
                    cycle_badge: "1b".into(),
                    phase_label: "Song",
                    offset_steps: 0,
                    phase_angle_norm: 0.0,
                    is_hero: false,
                    muted: false,
                    notes: vec![OrbitNoteDot {
                        angle_norm: 0.0,
                        gate_norm: 0.06,
                        midi: 36,
                        pitch_norm: 0.5,
                        velocity: 0.9,
                        local_exception: false,
                    }],
                    playhead_angle_norm: Some(0.25),
                },
                ConductorOrbitRing {
                    lane_id: 20,
                    placement_id: 202,
                    start_step: 0,
                    color_index: 1,
                    lane_name: "Bass".into(),
                    node_name: "Acid".into(),
                    instrument_name: "303".into(),
                    cycle_steps: 64,
                    cycle_badge: "4b".into(),
                    phase_label: "Restart",
                    offset_steps: 4,
                    phase_angle_norm: 4.0 / 64.0,
                    is_hero: true,
                    muted: false,
                    notes: vec![OrbitNoteDot {
                        angle_norm: 0.5,
                        gate_norm: 0.1,
                        midi: 48,
                        pitch_norm: 0.5,
                        velocity: 1.0,
                        local_exception: true,
                    }],
                    playhead_angle_norm: Some(0.25),
                },
            ],
        };
        let preview = ObjectPreviewView {
            header: "LIVE PREVIEW · 64 steps · 2 notes".into(),
            total_steps: 64,
            steps_per_bar: 16,
            steps_per_beat: 4,
            min_midi: 36,
            max_midi: 60,
            min_note: "C2",
            mid_note: "C3",
            max_note: "C4",
            notes: vec![ObjectPreviewNote {
                step: 0.0,
                gate: 2.0,
                midi: 48,
                velocity: 0.9,
                local_exception: true,
            }],
            playhead_step: Some(8.0),
            is_silence: false,
            empty_hint: "No notes in span".into(),
            placement_id: Some(202),
            exception_bars: vec![(0, 1)],
        };

        let mut view = ObjectDeckView {
            kind: DeckKind::Placement,
            title: "PLACEMENT Acid · Bass · B01".into(),
            controls,
            control_cursor: 0,
            stage_mode: ObjectStageMode::Orbit,
            chain_pills,
            channel_flow_summary: None,
            can_wrap_chain: true,
            wrap_button_label: "+ Wrap",
            orbit: Some(orbit),
            preview: Some(preview),
            warnings: vec!["Lane Bass: unresolved control 'cutoff'".into()],
        };

        let area = Rect::new(0.0, 0.0, 1100.0, 380.0);
        let sentinel = Rect::new(2.0, 2.0, 1096.0, 376.0);
        let mut dl = DisplayList::new(1100.0, 380.0, 1.0);
        dl.push_clip(sentinel);
        draw_object(&mut dl, area, &view, true, UiModeKind::Normal, &theme);
        assert_eq!(
            dl.current_clip(),
            sentinel,
            "clip stack must remain balanced"
        );

        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("CONDUCTOR ORBIT")));
        assert!(texts.contains(&"Orbit") && texts.contains(&"Roll"));
        assert!(texts.contains(&"1b") && texts.contains(&"4b"));
        assert!(texts.contains(&"BYP") && texts.contains(&"×3") && texts.contains(&"⚠ CTRL"));
        assert!(texts.contains(&"+ Wrap"));
        assert!(
            dl.hits().entries().iter().any(|h| matches!(
                h.target,
                HitTarget::Object(ObjectHit::OrbitPhaseHandle {
                    placement_id: 202,
                    ..
                })
            )),
            "Conductor Orbit must emit draggable OrbitPhaseHandle hit target"
        );
        assert!(
            dl.hits().entries().iter().any(|h| matches!(
                h.target,
                HitTarget::Object(ObjectHit::OrbitPartPill {
                    placement_id: 101,
                    ..
                })
            )),
            "Conductor Orbit must emit clickable OrbitPartPill hit target"
        );

        // Switching stage_mode to Roll renders the Linear Piano Roll + Bar-Exception Strip.
        view.stage_mode = ObjectStageMode::Roll;
        let mut dl_roll = DisplayList::new(1100.0, 380.0, 1.0);
        dl_roll.push_clip(sentinel);
        draw_object(&mut dl_roll, area, &view, true, UiModeKind::Normal, &theme);
        assert_eq!(dl_roll.current_clip(), sentinel);
        let roll_texts: Vec<&str> = dl_roll.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(roll_texts.iter().any(|t| t.contains("LIVE PREVIEW")));
        assert!(roll_texts.contains(&"EXCEPTIONS") && roll_texts.contains(&"Bar +1 (1)"));
        assert!(dl_roll.hits().entries().iter().any(|h| matches!(
            h.target,
            HitTarget::Object(ObjectHit::ExceptionBar {
                placement_id: 202,
                bar_offset: 0
            })
        )));
    }

    #[test]
    fn draw_object_renders_silence_card_with_balanced_clips() {
        let theme = Theme::cadence_dark();
        let silence_view = ObjectDeckView {
            kind: DeckKind::Placement,
            title: "SILENCE · Drums · B05".into(),
            controls: vec![sample_control(0, "Length", false)],
            control_cursor: 0,
            stage_mode: ObjectStageMode::Roll,
            chain_pills: Vec::new(),
            channel_flow_summary: None,
            can_wrap_chain: false,
            wrap_button_label: "",
            orbit: None,
            preview: Some(ObjectPreviewView {
                header: "SILENCE · 16 steps · blocks lower sheets".into(),
                total_steps: 16,
                steps_per_bar: 16,
                steps_per_beat: 4,
                min_midi: 48,
                max_midi: 72,
                min_note: "C3",
                mid_note: "C4",
                max_note: "C5",
                notes: Vec::new(),
                playhead_step: None,
                is_silence: true,
                empty_hint: "Blocks lower sheets on Drums".into(),
                placement_id: Some(99),
                exception_bars: Vec::new(),
            }),
            warnings: Vec::new(),
        };
        let area = Rect::new(0.0, 0.0, 900.0, 280.0);
        let sentinel = Rect::new(2.0, 2.0, 896.0, 276.0);
        let mut dl = DisplayList::new(900.0, 280.0, 1.0);
        dl.push_clip(sentinel);
        draw_object(
            &mut dl,
            area,
            &silence_view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), sentinel);
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.contains(&"⊘ SILENCE"));
        assert!(texts
            .iter()
            .any(|t| t.contains("Blocks lower sheets on Drums")));
    }

    fn segments_intersect_2d(
        a0: (f32, f32),
        a1: (f32, f32),
        b0: (f32, f32),
        b1: (f32, f32),
    ) -> bool {
        fn cross(o: (f32, f32), p: (f32, f32), q: (f32, f32)) -> f32 {
            (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0)
        }
        fn on_seg(p: (f32, f32), q: (f32, f32), r: (f32, f32)) -> bool {
            let eps = 1e-4;
            q.0 >= p.0.min(r.0) - eps
                && q.0 <= p.0.max(r.0) + eps
                && q.1 >= p.1.min(r.1) - eps
                && q.1 <= p.1.max(r.1) + eps
        }

        let eps = 1e-4;
        let d1 = cross(a0, a1, b0);
        let d2 = cross(a0, a1, b1);
        let d3 = cross(b0, b1, a0);
        let d4 = cross(b0, b1, a1);

        if ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
            && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
        {
            return true;
        }
        (d1.abs() <= eps && on_seg(a0, b0, a1))
            || (d2.abs() <= eps && on_seg(a0, b1, a1))
            || (d3.abs() <= eps && on_seg(b0, a0, b1))
            || (d4.abs() <= eps && on_seg(b0, a1, b1))
    }

    fn polylines_intersect(a: &[(f32, f32); 3], b: &[(f32, f32); 3]) -> bool {
        let a_segs = [(a[0], a[1]), (a[1], a[2])];
        let b_segs = [(b[0], b[1]), (b[1], b[2])];
        for &(a0, a1) in &a_segs {
            for &(b0, b1) in &b_segs {
                if segments_intersect_2d(a0, a1, b0, b1) {
                    return true;
                }
            }
        }
        false
    }

    fn assert_orbit_wires_uncrossed(body: Rect, ring_count: usize) {
        let (cx, cy, callout_w, inner_r, outer_r) = orbit_stage_geometry(body);
        if callout_w < 96.0 {
            return;
        }
        let slots = orbit_callout_slots(body, callout_w, (cx, cy, inner_r, outer_r), ring_count);
        for side in [true, false] {
            let side_slots: Vec<&OrbitCalloutSlot> =
                slots.iter().filter(|s| (s.idx % 2 == 0) == side).collect();
            let wires: Vec<(usize, [(f32, f32); 3])> = side_slots
                .iter()
                .filter_map(|s| s.wire.map(|w| (s.idx, w)))
                .collect();
            for &(wire_idx, pts) in &wires {
                for slot in &side_slots {
                    let r = slot.pill_rect;
                    let pill_edges = [
                        ((r.x, r.y), (r.right(), r.y)),
                        ((r.right(), r.y), (r.right(), r.bottom())),
                        ((r.right(), r.bottom()), (r.x, r.bottom())),
                        ((r.x, r.bottom()), (r.x, r.y)),
                    ];
                    for &(w0, w1) in &[(pts[0], pts[1]), (pts[1], pts[2])] {
                        for &(e0, e1) in &pill_edges {
                            assert!(
                                !segments_intersect_2d(w0, w1, e0, e1),
                                "Conductor Orbit leader wire {wire_idx} intersected callout card {}: body={body:?}",
                                slot.idx
                            );
                        }
                    }
                }
            }
            for i in 0..wires.len() {
                for j in (i + 1)..wires.len() {
                    assert!(
                        !polylines_intersect(&wires[i].1, &wires[j].1),
                        "Conductor Orbit leader wires crossed on {} side for ring_count={ring_count}, body={body:?}: ring {} {:?} vs ring {} {:?}",
                        if side { "left" } else { "right" },
                        wires[i].0,
                        wires[i].1,
                        wires[j].0,
                        wires[j].1,
                    );
                }
            }
        }
    }

    #[test]
    fn orbit_ring_radius_maps_outside_in_and_leader_wires_never_cross_across_ring_counts() {
        let inner_r = 24.0;
        let outer_r = 96.0;
        assert!(
            (orbit_ring_radius(inner_r, outer_r, 0, 1) - (inner_r + (outer_r - inner_r) * 0.78))
                .abs()
                < 1e-5
        );
        for count in 2..=6 {
            let first = orbit_ring_radius(inner_r, outer_r, 0, count);
            let last = orbit_ring_radius(inner_r, outer_r, count - 1, count);
            assert!((first - outer_r).abs() < 1e-5);
            assert!((last - inner_r).abs() < 1e-5);
            for idx in 1..count {
                let prev = orbit_ring_radius(inner_r, outer_r, idx - 1, count);
                let curr = orbit_ring_radius(inner_r, outer_r, idx, count);
                assert!(
                    curr < prev,
                    "ring radii must decrease strictly outside-in: count={count}, idx={idx}"
                );
            }
        }

        for w in [
            460.0, 480.0, 520.0, 640.0, 800.0, 960.0, 1180.0, 1380.0, 1400.0, 1920.0, 2560.0,
            3840.0,
        ] {
            for h in [
                40.0, 60.0, 76.0, 80.0, 86.0, 95.0, 105.0, 115.0, 125.0, 140.0, 180.0, 200.0,
                220.0, 280.0, 360.0, 420.0, 560.0, 800.0, 1200.0, 2160.0,
            ] {
                let body = Rect::new(16.0, 96.0, w, h);
                for ring_count in 1..=6 {
                    assert_orbit_wires_uncrossed(body, ring_count);
                }
            }
        }
    }

    #[test]
    fn shared_ground_conductor_orbit_preserves_canonical_lane_order_colors_and_uncrossed_wires() {
        use cadence_app::layout::DeckKind;
        use cadence_app::view::DeckView;
        use cadence_app::{App, PointerOp};
        use cadence_core::runtime::AudioSnapshot;
        use std::path::PathBuf;

        let sg_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/shared-ground/project.json");
        let sg_bytes =
            cadence_core::store::read_bounded(&sg_path, cadence_core::store::MAX_PROJECT_BYTES)
                .expect("read examples/shared-ground/project.json");
        let (project, _) =
            cadence_core::material::parse_document_json(&sg_bytes).expect("parse Shared Ground");
        let snap = AudioSnapshot::default();
        let theme = Theme::cadence_dark();

        let extract_orbit = |app: &App| -> ConductorOrbitView {
            let fv = app.frame_view(&snap, "");
            fv.decks
                .into_iter()
                .find_map(|d| match d.view {
                    DeckView::Object(o) => o.orbit,
                    _ => None,
                })
                .expect("ConductorOrbitView present")
        };

        let mut app = App::new_in_memory(project.clone(), PathBuf::from("sg_orbit.json")).unwrap();
        let body = Rect::new(20.0, 120.0, 1380.0, 240.0);

        // 1. Inspect both Verse (instance 35) and Chorus (instance 37): canonical Arrange order
        //    `[0, 1, 2, 3, 4, 5]` (`Kick, Hats, Clap, Bass, Lead, Pad`) stays identical between
        //    `Detail::Section`, `Detail::Placement(Bass)`, and `Detail::Placement(Kick)`.
        for &(inst_id, sec_start, bass_pid, kick_pid) in &[
            (35_u64, 0_u32, 41_u64, 38_u64),
            (37_u64, 128_u32, 46_u64, 43_u64),
            (49_u64, 384_u32, 46_u64, 43_u64),
        ] {
            app.apply_pointer_op(PointerOp::OpenArrangeSection {
                instance_id: inst_id,
            })
            .unwrap();
            let sec_orbit = extract_orbit(&app);
            assert_eq!(sec_orbit.rings.len(), 6);
            let sec_indices: Vec<usize> = sec_orbit.rings.iter().map(|r| r.color_index).collect();
            assert_eq!(sec_indices, vec![0, 1, 2, 3, 4, 5]);
            assert!(sec_orbit.rings.iter().all(|r| !r.is_hero));
            assert_eq!(
                sec_orbit
                    .rings
                    .iter()
                    .find(|r| r.placement_id == bass_pid)
                    .unwrap()
                    .start_step,
                sec_start,
                "section placement ring must carry that section instance's exact start_step"
            );
            assert_orbit_wires_uncrossed(body, sec_orbit.rings.len());

            // Select `Bass` placement (`lane_id = 22`, `color_index = 3`): rings & callout slots do NOT shift!
            app.apply_pointer_op(PointerOp::SelectOrbitPlacement {
                lane_id: 22,
                placement_id: bass_pid,
                start_step: sec_start,
                open: false,
            })
            .unwrap();
            let bass_orbit = extract_orbit(&app);
            assert_eq!(
                bass_orbit
                    .rings
                    .iter()
                    .map(|r| (r.lane_id, r.color_index))
                    .collect::<Vec<_>>(),
                sec_orbit
                    .rings
                    .iter()
                    .map(|r| (r.lane_id, r.color_index))
                    .collect::<Vec<_>>(),
                "selecting Bass placement must keep every lane at its exact canonical ring & callout index"
            );
            assert_eq!(
                bass_orbit
                    .rings
                    .iter()
                    .map(|r| r.is_hero)
                    .collect::<Vec<_>>(),
                vec![false, false, false, true, false, false]
            );
            assert_orbit_wires_uncrossed(body, bass_orbit.rings.len());

            // Select `Kick` placement (`lane_id = 10`, `color_index = 0`): still exact same ring & color layout!
            app.apply_pointer_op(PointerOp::SelectOrbitPlacement {
                lane_id: 10,
                placement_id: kick_pid,
                start_step: sec_start,
                open: false,
            })
            .unwrap();
            let kick_orbit = extract_orbit(&app);
            assert_eq!(
                kick_orbit
                    .rings
                    .iter()
                    .map(|r| (r.lane_id, r.color_index))
                    .collect::<Vec<_>>(),
                sec_orbit
                    .rings
                    .iter()
                    .map(|r| (r.lane_id, r.color_index))
                    .collect::<Vec<_>>(),
            );
            assert_eq!(
                kick_orbit
                    .rings
                    .iter()
                    .map(|r| r.is_hero)
                    .collect::<Vec<_>>(),
                vec![true, false, false, false, false, false]
            );

            // Verify rendered callout badge colors match `theme.track_color(ring.color_index)` 1:1.
            let fv = app.frame_view(&snap, "");
            let obj = fv
                .decks
                .iter()
                .find_map(|d| match &d.view {
                    DeckView::Object(o) => Some(o),
                    _ => None,
                })
                .unwrap();
            assert_eq!(obj.kind, DeckKind::Placement);
            let mut dl = DisplayList::new(1400.0, 380.0, 1.0);
            draw_object(
                &mut dl,
                Rect::new(0.0, 0.0, 1400.0, 380.0),
                obj,
                true,
                UiModeKind::Normal,
                &theme,
            );
            for ring in &kick_orbit.rings {
                let expected_col = theme.track_color(ring.color_index);
                assert!(
                    dl.base
                        .texts
                        .iter()
                        .any(|t| t.text == ring.cycle_badge && t.color == expected_col),
                    "callout cycle badge for lane {} must use canonical Arrange track_color({})",
                    ring.lane_name,
                    ring.color_index
                );
            }
        }

        // 2. Selecting 7th lane `Arp` (`lane_id = 57`, `color_index = 6` > `MAX_ORBIT_RINGS - 1`)
        //    guarantees `Arp` is included and sorted canonically `[0, 1, 2, 3, 4, 6]`.
        app.apply_pointer_op(PointerOp::SelectOrbitPlacement {
            lane_id: 57,
            placement_id: 58,
            start_step: 128,
            open: false,
        })
        .unwrap();
        let arp_orbit = extract_orbit(&app);
        assert_eq!(
            arp_orbit
                .rings
                .iter()
                .map(|r| r.color_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4, 6]
        );
        assert!(arp_orbit.rings[5].is_hero && arp_orbit.rings[5].lane_id == 57);

        // 3. 5-ring Verse configuration (clearing song-level `Pad`/`Arp` placements) also maintains
        //    canonical `[0, 1, 2, 3, 4]` order across `Section` vs `Placement(Bass)` with uncrossed wires.
        let mut five_ring_proj = project;
        for lane in &mut five_ring_proj.lanes {
            lane.placements.clear();
        }
        let mut five_app =
            App::new_in_memory(five_ring_proj, PathBuf::from("sg_five_ring.json")).unwrap();
        five_app
            .apply_pointer_op(PointerOp::OpenArrangeSection { instance_id: 35 })
            .unwrap();
        let verse5_sec = extract_orbit(&five_app);
        assert_eq!(
            verse5_sec
                .rings
                .iter()
                .map(|r| r.color_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
        assert_orbit_wires_uncrossed(body, 5);
        five_app
            .apply_pointer_op(PointerOp::SelectOrbitPlacement {
                lane_id: 22,
                placement_id: 41,
                start_step: 0,
                open: false,
            })
            .unwrap();
        let verse5_bass = extract_orbit(&five_app);
        assert_eq!(
            verse5_bass
                .rings
                .iter()
                .map(|r| r.color_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
        assert!(verse5_bass.rings[3].is_hero);
        assert_orbit_wires_uncrossed(body, 5);
    }
}
