//! Anti-aliased cubic Bezier `SmartWire` renderer: solid audio/event/score cords,
//! arc-length dashed modulation & `"z-1"` feedback wires, animated signal pulse orbs,
//! directional chevrons, and collision-free midpoint modifier pills.

use crate::display::{DisplayList, Rect};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{draw_pill, measure_pill_width, PillStyle};
use cadence_app::view::SmartWireView;
use cadence_core::graph::{PortCoercion, SignalKind};

const BEZIER_STEPS: usize = 28;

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
fn sample_bezier_pts(w: &ScreenWire<'_>) -> Vec<(f32, f32)> {
    (0..=BEZIER_STEPS)
        .map(|i| {
            let t = i as f32 / BEZIER_STEPS as f32;
            let [x, y] = eval_cubic_bezier(w.p0, w.ctrl1, w.ctrl2, w.p3, t);
            (x, y)
        })
        .collect()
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
    v.domain == SignalKind::Control
        || matches!(
            v.coercion,
            Some(
                PortCoercion::ControlToCv
                    | PortCoercion::AudioToModulation
                    | PortCoercion::EventsToSidechain
            )
        )
        || is_feedback_wire(v)
}

fn is_feedback_wire(v: &SmartWireView) -> bool {
    v.modifier_pill
        .as_deref()
        .is_some_and(|s| s.starts_with("Loop") || s.contains("z-1"))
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

/// Draw all Bezier wire strokes, port terminals, directional chevrons, and animated pulse dots.
pub fn draw_cluster_wire_strokes(
    dl: &mut DisplayList,
    wires: &[ScreenWire<'_>],
    playhead_fraction: f32,
    theme: &Theme,
) {
    for (idx, w) in wires.iter().enumerate() {
        let v = w.view;
        let base_col = theme.domain_color(v.domain);
        let alpha = if v.muted {
            0.28
        } else if v.is_focused {
            0.98
        } else {
            0.78
        };
        let col = if v.muted {
            theme.badges.bypass.with_alpha(alpha)
        } else {
            base_col.with_alpha(alpha)
        };
        let stroke_w = if v.is_focused {
            2.8
        } else if v.pulse > 0.08 {
            2.3
        } else {
            1.85
        };
        let glow = if v.muted {
            0.0
        } else if v.is_focused {
            theme.glow.scope * 0.95
        } else {
            theme.glow.scope * (0.22 + 0.55 * v.pulse.clamp(0.0, 1.0))
        };

        let pts = sample_bezier_pts(w);
        if is_dashed_wire(v) {
            dl.polyline(&pts, 1.0, col.with_alpha(alpha * 0.22), 0.0, None);
            draw_arc_dashed_polyline(dl, &pts, 8.5, 5.5, stroke_w, col, glow);
        } else {
            dl.polyline(&pts, stroke_w, col, glow, None);
        }

        // Directional chevron at t = 0.76 pointing from `p0` -> `p3`.
        let [cx, cy] = eval_cubic_bezier(w.p0, w.ctrl1, w.ctrl2, w.p3, 0.76);
        let [px, py] = eval_cubic_bezier(w.p0, w.ctrl1, w.ctrl2, w.p3, 0.71);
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

        // Source & destination port terminal dots.
        for &[tx, ty] in &[w.p0, w.p3] {
            dl.rounded_glow(
                Rect::new(tx - 3.5, ty - 3.5, 7.0, 7.0),
                col,
                3.5,
                glow * 0.7,
            );
        }

        // Live signal pulse orb traveling from source `p0` to destination `p3`.
        if !v.muted && (v.pulse > 0.02 || v.is_focused) {
            let phase_seed = (idx as f32 * 0.23).fract();
            let t_pulse = if playhead_fraction > 0.0 {
                (playhead_fraction * 2.0 + phase_seed).fract()
            } else {
                (0.32 + phase_seed * 0.36).clamp(0.22, 0.78)
            };
            let [ox, oy] = eval_cubic_bezier(w.p0, w.ctrl1, w.ctrl2, w.p3, t_pulse);
            let r = if v.is_focused { 4.5 } else { 3.8 };
            dl.rounded_glow(
                Rect::new(ox - r, oy - r, r * 2.0, r * 2.0),
                theme.text.primary.mix(base_col, 0.45),
                r,
                theme.glow.playhead * (0.45 + 0.55 * v.pulse.clamp(0.0, 1.0)),
            );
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

    for w in wires {
        let v = w.view;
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
            // Keep clean concise labels; show focused or non-trivial coercions/amounts.
            if v.is_focused || summary != "Add +100%" || parts.is_empty() {
                parts.push(summary.clone());
            }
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
        let mut style = if v.is_focused {
            PillStyle::badge(accent, theme)
        } else {
            PillStyle::subtle(theme)
        };
        style.fill = theme.surface.elevated.with_alpha(0.94);
        style.border = accent.with_alpha(if v.is_focused { 0.95 } else { 0.55 });
        style.text_color = if v.is_focused {
            theme.text.primary
        } else {
            accent
        };
        if v.is_focused {
            style.emissive = theme.glow.edit_border * 0.45;
        }

        let pw = measure_pill_width(&label, style, theme).min(196.0);
        let base_x = (w.midpoint[0] - pw * 0.5).clamp(
            bounds.x + 6.0,
            (bounds.right() - pw - 6.0).max(bounds.x + 6.0),
        );
        let base_y = (w.midpoint[1] - pill_h * 0.5).clamp(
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
