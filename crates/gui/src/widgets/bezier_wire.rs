//! Anti-aliased cubic Bezier `SmartWire` renderer: solid audio/event/score cords,
//! arc-length dashed modulation & `"z-1"` feedback wires, animated signal pulse orbs,
//! directional chevrons, and collision-free midpoint modifier pills.

use crate::display::{DisplayList, QuadStyle, Rect};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{draw_pill, measure_pill_width, PillStyle};
use cadence_app::view::prelude::{PortCoercion, SignalKind};
use cadence_app::view::SmartWireView;

const BEZIER_STEPS: usize = 28;
const CLUSTER_WIRE_UNDERGLOW_EXTRA_W_PX: f32 = 4.5;

/// Mapped screen-space geometry for one [`SmartWireView`].
#[derive(Clone, Debug)]
pub struct ScreenWire<'a> {
    pub view: &'a SmartWireView,
    pub p0: [f32; 2],
    pub ctrl1: [f32; 2],
    pub ctrl2: [f32; 2],
    pub p3: [f32; 2],
    pub midpoint: [f32; 2],
}

/// Evaluate cubic Bezier `(p0, c1, c2, p3)` at parameter `t` in `[0.0, 1.0]`.
#[inline]
pub fn eval_cubic_bezier(
    p0: [f32; 2],
    c1: [f32; 2],
    c2: [f32; 2],
    p3: [f32; 2],
    t: f32,
) -> [f32; 2] {
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    [
        b0 * p0[0] + b1 * c1[0] + b2 * c2[0] + b3 * p3[0],
        b0 * p0[1] + b1 * c1[1] + b2 * c2[1] + b3 * p3[1],
    ]
}

/// Sample a cubic Bezier curve into `BEZIER_STEPS + 1` `(x, y)` polyline vertices.
fn sample_bezier_pts(
    p0: [f32; 2],
    ctrl1: [f32; 2],
    ctrl2: [f32; 2],
    p3: [f32; 2],
) -> Vec<(f32, f32)> {
    (0..=BEZIER_STEPS)
        .map(|i| {
            let t = i as f32 / BEZIER_STEPS as f32;
            let [x, y] = eval_cubic_bezier(p0, ctrl1, ctrl2, p3, t);
            (x, y)
        })
        .collect()
}

/// Resolved screen-space cubic Bezier curve endpoints, control points, and midpoint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedWireGeometry {
    pub p0: [f32; 2],
    pub ctrl1: [f32; 2],
    pub ctrl2: [f32; 2],
    pub p3: [f32; 2],
    pub midpoint: [f32; 2],
}

/// Resolve screen-space Bezier geometry for wire `idx`:
/// - Self-loops (`wire.from == wire.to`) render as a crisp corner arc off the top-right corner
///   of the Hub card (avoiding crossing through the Hub card interior).
/// - Bidirectional pairs (`A -> B` and `B -> A`, e.g. forward `Next` + backward `LoopBack`)
///   and parallel same-endpoint Score arcs bow cleanly along opposite normals so they never collide.
pub fn resolve_screen_wire_geometry(wires: &[ScreenWire<'_>], idx: usize) -> ResolvedWireGeometry {
    let w = &wires[idx];
    let v = w.view;
    if v.from == v.to {
        let dx = w.p3[0] - w.p0[0];
        let dy = w.p3[1] - w.p0[1];
        let span = (dx * dx + dy * dy).sqrt();
        if span < 56.0 {
            return ResolvedWireGeometry {
                p0: w.p0,
                ctrl1: w.ctrl1,
                ctrl2: w.ctrl2,
                p3: w.p3,
                midpoint: w.midpoint,
            };
        }
        let self_idx = wires[..idx]
            .iter()
            .filter(|prev| prev.view.from == prev.view.to && prev.view.from == v.from)
            .count();
        let spread = (self_idx as f32) * 10.0;
        let hub_top = w.p0[1].min(w.p3[1]);
        let hub_bot = w.p0[1].max(w.p3[1]);
        let hub_h = (hub_bot - hub_top).max(48.0);
        let hub_w = hub_h * (260.0 / 92.0);
        let hub_cx = w.p3[0];
        let hub_right = hub_cx + hub_w * 0.5;
        let p0 = [hub_right - 22.0 - spread * 0.4, hub_top];
        let p3 = [hub_right, hub_top + 22.0 + spread * 0.4];
        let ctrl1 = [hub_right + 18.0 + spread, hub_top - 44.0 - spread];
        let ctrl2 = [hub_right + 56.0 + spread, hub_top + 6.0 + spread];
        let midpoint = eval_cubic_bezier(p0, ctrl1, ctrl2, p3, 0.5);
        return ResolvedWireGeometry {
            p0,
            ctrl1,
            ctrl2,
            p3,
            midpoint,
        };
    }

    let has_reverse = wires
        .iter()
        .enumerate()
        .any(|(j, other)| j != idx && other.view.from == v.to && other.view.to == v.from);
    let same_pair_total = wires
        .iter()
        .filter(|other| other.view.from == v.from && other.view.to == v.to)
        .count();
    let same_pair_rank = wires[..idx]
        .iter()
        .filter(|other| other.view.from == v.from && other.view.to == v.to)
        .count();

    let bow_px = if has_reverse {
        let base = 28.0_f32;
        base + (same_pair_rank as f32) * 18.0
    } else if same_pair_total > 1 {
        ((same_pair_rank as f32) - ((same_pair_total - 1) as f32) * 0.5) * 28.0
    } else if is_score_loop_wire(v) {
        22.0
    } else {
        0.0
    };

    if bow_px.abs() <= 1e-3 {
        return ResolvedWireGeometry {
            p0: w.p0,
            ctrl1: w.ctrl1,
            ctrl2: w.ctrl2,
            p3: w.p3,
            midpoint: w.midpoint,
        };
    }
    let dx = w.p3[0] - w.p0[0];
    let dy = w.p3[1] - w.p0[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1.0 {
        return ResolvedWireGeometry {
            p0: w.p0,
            ctrl1: w.ctrl1,
            ctrl2: w.ctrl2,
            p3: w.p3,
            midpoint: w.midpoint,
        };
    }
    let nx = -dy / len;
    let ny = dx / len;
    let ctrl1 = [w.ctrl1[0] + nx * bow_px, w.ctrl1[1] + ny * bow_px];
    let ctrl2 = [w.ctrl2[0] + nx * bow_px, w.ctrl2[1] + ny * bow_px];
    let midpoint = eval_cubic_bezier(w.p0, ctrl1, ctrl2, w.p3, 0.5);
    ResolvedWireGeometry {
        p0: w.p0,
        ctrl1,
        ctrl2,
        p3: w.p3,
        midpoint,
    }
}

/// Emit equal arc-length dashes along `pts` into `dl.polyline`.
fn draw_arc_dashed_polyline(
    dl: &mut DisplayList,
    pts: &[(f32, f32)],
    dash_px: f32,
    gap_px: f32,
    width: f32,
    color: Color,
    emissive: f32,
) {
    if pts.len() < 2 {
        return;
    }
    let period = (dash_px + gap_px).max(2.0);
    let mut dist = 0.0_f32;
    let mut dash_buf: Vec<(f32, f32)> = Vec::with_capacity(8);

    for seg in pts.windows(2) {
        let (mut x0, mut y0) = seg[0];
        let (x1, y1) = seg[1];
        let dx = x1 - x0;
        let dy = y1 - y0;
        let seg_len = (dx * dx + dy * dy).sqrt();
        if seg_len < 1e-4 {
            continue;
        }
        let ux = dx / seg_len;
        let uy = dy / seg_len;
        let mut rem = seg_len;

        while rem > 1e-3 {
            let phase = dist.rem_euclid(period);
            let in_dash = phase < dash_px;
            let step_avail = if in_dash {
                dash_px - phase
            } else {
                period - phase
            };
            let step = rem.min(step_avail.max(1e-3));
            let nx = x0 + ux * step;
            let ny = y0 + uy * step;

            if in_dash {
                if dash_buf.is_empty() {
                    dash_buf.push((x0, y0));
                }
                dash_buf.push((nx, ny));
                if (phase + step) >= dash_px - 1e-3 {
                    dl.polyline(&dash_buf, width, color, emissive, None);
                    dash_buf.clear();
                }
            } else if !dash_buf.is_empty() {
                dl.polyline(&dash_buf, width, color, emissive, None);
                dash_buf.clear();
            }

            x0 = nx;
            y0 = ny;
            dist += step;
            rem -= step;
        }
    }
    if dash_buf.len() >= 2 {
        dl.polyline(&dash_buf, width, color, emissive, None);
    }
}

fn is_dashed_wire(v: &SmartWireView) -> bool {
    v.is_context_cord
        || v.domain == SignalKind::Control
        || matches!(
            v.coercion,
            Some(
                PortCoercion::ControlToCv
                    | PortCoercion::AudioToModulation
                    | PortCoercion::EventsToSidechain
            )
        )
        || is_feedback_wire(v)
        || is_score_loop_wire(v)
}

fn is_score_loop_wire(v: &SmartWireView) -> bool {
    v.domain == SignalKind::Score
        && (v.from == v.to
            || v.modifier_pill
                .as_deref()
                .is_some_and(|s| s.starts_with("Loop") || s.starts_with('×')))
}

fn is_feedback_wire(v: &SmartWireView) -> bool {
    v.domain != SignalKind::Score
        && v.modifier_pill
            .as_deref()
            .is_some_and(|s| s.starts_with("Loop") || s.contains("z-1"))
}

fn is_default_neutral_summary(summary: &str) -> bool {
    matches!(
        summary,
        "Add +100%" | "Events" | "Activate" | "Next" | "Group" | "Δ ctx"
    )
}

fn coercion_tag(coercion: Option<PortCoercion>) -> Option<&'static str> {
    match coercion {
        Some(PortCoercion::EventsToPitchCv) => Some("1V/Oct"),
        Some(PortCoercion::EventsToTrigGate) => Some("Trig"),
        Some(PortCoercion::EventsToSidechain) => Some("SC"),
        Some(PortCoercion::ControlToCv) => Some("CV"),
        Some(PortCoercion::AudioToModulation) => Some("FM"),
        _ => None,
    }
}

/// Draw all Bezier wire strokes, port terminals, directional chevrons, and transport-synced pulse orbs.
pub fn draw_cluster_wire_strokes(
    dl: &mut DisplayList,
    wires: &[ScreenWire<'_>],
    transport_active: bool,
    beat_phase: f32,
    theme: &Theme,
) {
    for (idx, w) in wires.iter().enumerate() {
        let v = w.view;
        let base_col = theme.domain_color(v.domain);
        let alpha = if v.muted {
            0.28
        } else if v.is_context_cord {
            if v.is_focused {
                0.86
            } else {
                0.48
            }
        } else if v.is_focused {
            0.98
        } else {
            0.78
        };
        let col = if v.muted {
            theme.dimmed(theme.badges.bypass, alpha)
        } else {
            theme.dimmed(base_col, alpha)
        };
        let stroke_w = if v.is_context_cord {
            if v.is_focused {
                2.0
            } else {
                1.35
            }
        } else if v.is_focused {
            2.8
        } else if transport_active && v.pulse > 0.08 {
            2.3
        } else {
            1.85
        };
        let glow = if v.muted || v.is_context_cord {
            0.0
        } else if v.is_focused {
            theme.glow.scope * 0.95
        } else if transport_active {
            theme.glow.scope * (0.20 + 0.55 * v.pulse.clamp(0.0, 1.0))
        } else {
            theme.glow.scope * 0.14
        };

        let geom = resolve_screen_wire_geometry(wires, idx);
        let (p0, ctrl1, ctrl2, p3) = (geom.p0, geom.ctrl1, geom.ctrl2, geom.p3);
        let pts = sample_bezier_pts(p0, ctrl1, ctrl2, p3);
        if !v.muted && !v.is_context_cord && (v.is_focused || transport_active) {
            let under_alpha = if theme.is_light() { 0.10 } else { 0.16 };
            let under_glow = if theme.is_light() { 0.0 } else { 0.20 };
            dl.polyline(
                &pts,
                stroke_w + CLUSTER_WIRE_UNDERGLOW_EXTRA_W_PX,
                base_col.with_alpha(under_alpha),
                under_glow,
                None,
            );
        }
        if is_dashed_wire(v) {
            let (dash, gap) = if v.is_context_cord {
                (5.5, 5.5)
            } else {
                (8.5, 5.5)
            };
            if !v.is_context_cord {
                dl.polyline(&pts, 1.0, theme.dimmed(col, 0.22), 0.0, None);
            }
            draw_arc_dashed_polyline(dl, &pts, dash, gap, stroke_w, col, glow);
        } else {
            dl.polyline(&pts, stroke_w, col, glow, None);
        }

        // Directional chevron at t = 0.76 pointing from `p0` -> `p3` (skip heavy chevron on quiet context cords).
        if !v.is_context_cord || v.is_focused {
            let [cx, cy] = eval_cubic_bezier(p0, ctrl1, ctrl2, p3, 0.76);
            let [px, py] = eval_cubic_bezier(p0, ctrl1, ctrl2, p3, 0.71);
            let dx = cx - px;
            let dy = cy - py;
            let dlen = (dx * dx + dy * dy).sqrt();
            if dlen > 0.5 {
                let tx = dx / dlen;
                let ty = dy / dlen;
                let nx = -ty;
                let ny = tx;
                let arm = 5.5;
                let wing = 3.8;
                let chev = [
                    (cx - tx * arm + nx * wing, cy - ty * arm + ny * wing),
                    (cx, cy),
                    (cx - tx * arm - nx * wing, cy - ty * arm - ny * wing),
                ];
                dl.polyline(&chev, 1.8, col, glow * 0.6, None);
            }
        }

        // Source & destination port terminal dots.
        let dot_r = if v.is_context_cord { 2.5 } else { 3.5 };
        for &[tx, ty] in &[p0, p3] {
            dl.rounded_glow(
                Rect::new(tx - dot_r, ty - dot_r, dot_r * 2.0, dot_r * 2.0),
                col,
                dot_r,
                glow * 0.7,
            );
        }

        // Dual staggered glowing signal particles across Event, Score, Control, and Audio wires during playback.
        if transport_active && !v.muted && !v.is_context_cord {
            let phase_seed = (idx as f32 * 0.23).fract();
            let base_phase = (beat_phase + phase_seed).fract();
            let pulse_boost = v.pulse.clamp(0.0, 1.0);
            for offset in [0.0_f32, 0.5_f32] {
                let t_pulse = (base_phase + offset).fract();
                let [ox, oy] = eval_cubic_bezier(p0, ctrl1, ctrl2, p3, t_pulse);
                let size_mul = if offset > 0.0 { 0.86 } else { 1.0 };
                let r = (if v.is_focused { 3.8 } else { 3.1 } + pulse_boost * 0.9) * size_mul;
                let halo_r = r * 2.4;
                dl.quad(
                    Rect::new(ox - halo_r, oy - halo_r, halo_r * 2.0, halo_r * 2.0),
                    QuadStyle::radial_glow(
                        base_col.with_alpha(if theme.is_light() { 0.24 } else { 0.38 }),
                        halo_r,
                        if theme.is_light() { 0.08 } else { 0.36 },
                    ),
                );
                dl.rounded_glow(
                    Rect::new(ox - r, oy - r, r * 2.0, r * 2.0),
                    theme.focus_ring(base_col.brighten(if theme.is_light() { 0.08 } else { 0.28 })),
                    r,
                    theme.glow.playhead * (0.45 + 0.55 * pulse_boost),
                );
            }
        }
    }
}

/// Render collision-free inline modifier & cross-port coercion pills at wire midpoints.
pub fn draw_cluster_wire_pills(
    dl: &mut DisplayList,
    wires: &[ScreenWire<'_>],
    obstacle_cards: &[Rect],
    bounds: Rect,
    theme: &Theme,
) {
    let pill_h = 20.0;
    let mut placed: Vec<Rect> = Vec::with_capacity(wires.len());

    for (idx, w) in wires.iter().enumerate() {
        let v = w.view;
        let resolved_mid = resolve_screen_wire_geometry(wires, idx).midpoint;
        let mut parts: Vec<String> = Vec::new();
        if let Some(ctag) = coercion_tag(v.coercion) {
            parts.push(ctag.to_string());
        }
        if is_feedback_wire(v)
            && !v
                .modifier_pill
                .as_deref()
                .is_some_and(|s| s.contains("z-1"))
        {
            parts.push("z-1".to_string());
        }
        if let Some(summary) = &v.modifier_pill {
            // Keep resting wires visually quiet: hide default neutral pills (`Add +100%`, etc.) unless focused.
            if v.is_focused {
                parts.push(summary.clone());
            } else if summary.starts_with("Add +100% (+") {
                if v.wire_ids.len() > 1 {
                    parts.push(format!("×{}", v.wire_ids.len()));
                }
            } else if !is_default_neutral_summary(summary) {
                parts.push(summary.clone());
            }
        }
        if v.is_focused && !v.is_context_cord {
            parts.push("[w/i/x]".to_string());
        }
        if parts.is_empty() {
            continue;
        }
        let label = parts.join(" · ");
        let accent = if v.muted {
            theme.badges.bypass
        } else if v.is_focused {
            theme.accent.edit
        } else {
            theme.domain_color(v.domain)
        };
        let (fill, border, text_color) = theme.pill_colors(accent, v.is_focused);
        let mut style = if v.is_focused {
            PillStyle::badge(accent, theme)
        } else {
            PillStyle::subtle(theme)
        };
        style.fill = theme.dimmed(fill, 0.96);
        style.border = border;
        style.text_color = text_color;
        if v.is_focused {
            style.emissive = theme.glow.edit_border * 0.45;
        }

        let pw = measure_pill_width(&label, style, theme).min(196.0);
        let base_x = (resolved_mid[0] - pw * 0.5).clamp(
            bounds.x + 6.0,
            (bounds.right() - pw - 6.0).max(bounds.x + 6.0),
        );
        let base_y = (resolved_mid[1] - pill_h * 0.5).clamp(
            bounds.y + 6.0,
            (bounds.bottom() - pill_h - 6.0).max(bounds.y + 6.0),
        );

        // Deterministic collision-avoidance search along vertical/horizontal offsets.
        let offsets: [(f32, f32); 9] = [
            (0.0, 0.0),
            (0.0, -23.0),
            (0.0, 23.0),
            (0.0, -46.0),
            (0.0, 46.0),
            (-28.0, -18.0),
            (28.0, 18.0),
            (-28.0, 18.0),
            (28.0, -18.0),
        ];
        let mut chosen = Rect::new(base_x, base_y, pw, pill_h);
        for (ox, oy) in offsets {
            let cand = Rect::new(
                (base_x + ox).clamp(
                    bounds.x + 4.0,
                    (bounds.right() - pw - 4.0).max(bounds.x + 4.0),
                ),
                (base_y + oy).clamp(
                    bounds.y + 4.0,
                    (bounds.bottom() - pill_h - 4.0).max(bounds.y + 4.0),
                ),
                pw,
                pill_h,
            );
            let padded = Rect::new(cand.x - 3.0, cand.y - 2.0, cand.w + 6.0, cand.h + 4.0);
            let hits_placed = placed.iter().any(|r| !r.intersect(padded).is_empty());
            let hits_card = obstacle_cards
                .iter()
                .any(|r| !r.intersect(padded).is_empty());
            if !hits_placed && !hits_card {
                chosen = cand;
                break;
            }
        }
        placed.push(chosen);
        draw_pill(dl, chosen, &label, style, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::AudioTelemetry;
    use cadence_app::{App, KeySequence, KeyStep, MemoryHostIo};
    use std::sync::Arc;

    #[test]
    fn self_loop_and_bidirectional_score_wires_separate_cleanly() {
        let mut app = App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")));
        // Enable ×4 self-loop on start section via `e -> o -> k k k -> Esc`.
        let seq = KeySequence::from_steps(
            ["e", "o", "k", "k", "k", "Esc"]
                .into_iter()
                .map(KeyStep::stroke),
        )
        .unwrap();
        app.handle_key_sequence(&seq);

        let view = app.workspace_view(&AudioTelemetry::default());
        let self_v = view
            .cluster
            .wires
            .iter()
            .find(|w| w.from == w.to)
            .expect("self-loop SmartWireView present");
        assert_eq!(self_v.modifier_pill.as_deref(), Some("×4"));

        // Simulate build_screen_wires opposite-edge anchors (`p0` on hub bottom, `p3` on hub top).
        let sw = ScreenWire {
            view: self_v,
            p0: [640.0, 406.0],
            ctrl1: [640.0, 360.0],
            ctrl2: [640.0, 360.0],
            p3: [640.0, 314.0],
            midpoint: [640.0, 360.0],
        };
        let geom = resolve_screen_wire_geometry(&[sw], 0);
        assert!(
            geom.midpoint[0] > 760.0 && geom.midpoint[1] < 320.0,
            "self-loop corner arc must bow cleanly off top-right of Hub, got {geom:?}"
        );

        // Bidirectional pair (`A -> B` and `B -> A`) must bow to opposite sides of the corridor.
        let mut fwd = self_v.clone();
        let mut back = self_v.clone();
        // Create a distinct second endpoint via `a -> l -> s` (Next Section).
        let seq2 =
            KeySequence::from_steps(["a", "l", "s"].into_iter().map(KeyStep::stroke)).unwrap();
        app.handle_key_sequence(&seq2);
        let view2 = app.workspace_view(&AudioTelemetry::default());
        let next_v = view2
            .cluster
            .wires
            .iter()
            .find(|w| w.from != w.to)
            .expect("Next Section wire present");
        fwd.from = next_v.from;
        fwd.to = next_v.to;
        fwd.modifier_pill = Some("Next".into());
        back.from = next_v.to;
        back.to = next_v.from;
        back.modifier_pill = Some("Loop ×2".into());

        let pair = [
            ScreenWire {
                view: &fwd,
                p0: [640.0, 406.0],
                ctrl1: [640.0, 500.0],
                ctrl2: [640.0, 500.0],
                p3: [640.0, 594.0],
                midpoint: [640.0, 500.0],
            },
            ScreenWire {
                view: &back,
                p0: [640.0, 594.0],
                ctrl1: [640.0, 500.0],
                ctrl2: [640.0, 500.0],
                p3: [640.0, 406.0],
                midpoint: [640.0, 500.0],
            },
        ];
        let m0 = resolve_screen_wire_geometry(&pair, 0).midpoint;
        let m1 = resolve_screen_wire_geometry(&pair, 1).midpoint;
        assert!(
            (m0[0] - m1[0]).abs() > 35.0,
            "forward Next and backward LoopBack must separate cleanly, got m0={m0:?} m1={m1:?}"
        );
    }
}
