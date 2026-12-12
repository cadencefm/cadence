//! Authoritative 270° GPU vector rotary arc-dial widget shared between `Deck::Macros`
//! and the multi-column wrapping Rotary Knob & Switch Grid across Rack, Effects, Object,
//! and Sample decks (`AGENTS.md` §1 SPOT/DRY).
//!
//! Zero hardcoded RGBA: every track, fill, cap, tick, and modulation glow color derives
//! exclusively from `&Theme`.

use crate::display::{DisplayList, QuadStyle, Rect};
use crate::theme::{Color, Theme};
use std::f32::consts::PI;

/// `7:30` clock start angle (`135°` clockwise from `+X`).
pub const ROTARY_ARC_START_RAD: f32 = 0.75 * PI;
/// `270°` clockwise sweep ending at `4:30` (`405°`).
pub const ROTARY_ARC_SWEEP_RAD: f32 = 1.50 * PI;

/// Point `(x, y)` on the 270° rotary arc for normalized `[0.0, 1.0]` (`0.5` = `12 o'clock`).
#[inline]
pub fn rotary_arc_point(cx: f32, cy: f32, radius: f32, norm: f32) -> (f32, f32) {
    let ang = ROTARY_ARC_START_RAD + norm.clamp(0.0, 1.0) * ROTARY_ARC_SWEEP_RAD;
    (cx + radius * ang.cos(), cy + radius * ang.sin())
}

/// Sample a polyline along the 270° rotary arc from `t0` to `t1` (`[0.0, 1.0]`).
pub fn sample_rotary_arc(
    cx: f32,
    cy: f32,
    radius: f32,
    t0: f32,
    t1: f32,
    steps: usize,
) -> Vec<(f32, f32)> {
    let n = steps.max(2);
    let a0 = ROTARY_ARC_START_RAD + t0.clamp(0.0, 1.0) * ROTARY_ARC_SWEEP_RAD;
    let a1 = ROTARY_ARC_START_RAD + t1.clamp(0.0, 1.0) * ROTARY_ARC_SWEEP_RAD;
    (0..=n)
        .map(|i| {
            let f = i as f32 / n as f32;
            let ang = a0 + (a1 - a0) * f;
            (cx + radius * ang.cos(), cy + radius * ang.sin())
        })
        .collect()
}

/// Specification for rendering a 270° rotary arc dial (hero Macro gauge or compact synth knob).
#[derive(Clone, Copy, Debug)]
pub struct RotaryDialSpec {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub stroke: f32,
    /// Authored base normalized value `[0.0, 1.0]`.
    pub base_norm: f32,
    /// Optional live modulated/automated effective value `[0.0, 1.0]`.
    pub effective_norm: Option<f32>,
    /// When true, sweeps outward left/right from `0.5` (`12 o'clock`) with a center detent tick.
    pub bipolar: bool,
    /// When true (compact device knobs), renders a tactile inner cap disc inside the arc track.
    pub show_inner_cap: bool,
    /// When true (`Deck::Macros`), draws the outer modulation arc from `0.0..eff` instead of `base..eff`.
    pub mod_from_origin: bool,
    /// When true (centered value readout inside dial ring), draws a crisp outer-rim indicator dot
    /// instead of an inward-pointing needle so center text never collides with the pointer.
    pub rim_dot_only: bool,
    pub disabled: bool,
    pub active: bool,
    pub accent: Color,
}

/// Render one 270° vector rotary arc dial into `dl`.
pub fn draw_rotary_dial(dl: &mut DisplayList, spec: &RotaryDialSpec, theme: &Theme) {
    if spec.radius < 5.0 {
        return;
    }
    let segments = if spec.radius >= 20.0 { 32 } else { 22 };
    let base = spec.base_norm.clamp(0.0, 1.0);
    let automated = spec.effective_norm.is_some() && !spec.disabled;

    // 1. Optional tactile inner cap disc for compact synth/device knobs.
    if spec.show_inner_cap {
        let cap_r = (spec.radius - spec.stroke * 1.15).max(3.5);
        let cap_rect = Rect::new(spec.cx - cap_r, spec.cy - cap_r, cap_r * 2.0, cap_r * 2.0);
        let (cap_top, cap_bot) = if spec.disabled {
            (theme.surface.recessed, theme.surface.recessed)
        } else if spec.active {
            (
                theme.tint_surface(spec.accent, 0.22),
                theme.surface.elevated,
            )
        } else {
            (theme.surface.elevated, theme.surface.recessed)
        };
        let cap_border = if spec.active && !spec.disabled {
            theme.subtle_border(spec.accent)
        } else {
            theme.border.subtle
        };
        dl.quad_full(
            cap_rect,
            QuadStyle::gradient(cap_top, cap_bot)
                .with_radius(cap_r)
                .with_border(cap_border, theme.stroke.hairline),
        );
    }

    // 2. Full 270° recessed track rail (always visible even at 0%).
    let track_col = if spec.disabled {
        theme.dimmed(theme.border.subtle, theme.opacity.secondary)
    } else {
        theme.border.hairline
    };
    let track_pts = sample_rotary_arc(spec.cx, spec.cy, spec.radius, 0.0, 1.0, segments);
    dl.polyline(&track_pts, spec.stroke, track_col, theme.glow.none, None);

    // 3. Bipolar `12 o'clock` center detent tick.
    if spec.bipolar {
        let det_in = rotary_arc_point(spec.cx, spec.cy, spec.radius + spec.stroke * 0.45, 0.5);
        let det_out = rotary_arc_point(
            spec.cx,
            spec.cy,
            spec.radius + spec.stroke * 1.25 + 1.0,
            0.5,
        );
        dl.polyline(
            &[det_in, det_out],
            1.4,
            theme.dimmed(theme.text.secondary, theme.opacity.prominent),
            theme.glow.none,
            None,
        );
    }

    // 4. Authored value arc (`0.0 -> base` for unipolar, `0.5 <-> base` for bipolar).
    let (arc_from, arc_to) = if spec.bipolar {
        (0.5_f32.min(base), 0.5_f32.max(base))
    } else {
        (0.0, base)
    };
    let span = (arc_to - arc_from).abs();
    if !spec.disabled && span > 0.004 {
        let val_steps = ((span * segments as f32).ceil() as usize).max(2);
        let val_pts = sample_rotary_arc(spec.cx, spec.cy, spec.radius, arc_from, arc_to, val_steps);
        let static_col = if automated {
            theme.dimmed(spec.accent, theme.opacity.muted)
        } else {
            spec.accent
        };
        let static_glow = if automated {
            0.08
        } else if spec.active {
            0.34
        } else {
            0.24
        };
        dl.polyline(&val_pts, spec.stroke, static_col, static_glow, None);
    }

    // 5. Crisp pointer indicator: outer-rim dot when centered text sits inside, else perimeter tick.
    let tick_col = if spec.disabled {
        theme.dimmed(theme.text.muted, theme.opacity.muted)
    } else if spec.active {
        theme.text.primary
    } else {
        theme.dimmed(
            theme.text.primary,
            if automated {
                theme.opacity.secondary
            } else {
                theme.opacity.strong
            },
        )
    };
    if spec.rim_dot_only {
        let dot_r = (spec.stroke * 0.72).clamp(1.6, 3.0);
        let (dx, dy) = rotary_arc_point(spec.cx, spec.cy, spec.radius, base);
        dl.rounded(
            Rect::new(dx - dot_r, dy - dot_r, dot_r * 2.0, dot_r * 2.0),
            tick_col,
            dot_r,
        );
    } else {
        let tick_inner_r = if spec.show_inner_cap {
            (spec.radius - spec.stroke * 2.15).max(2.0)
        } else {
            (spec.radius - spec.stroke * 1.45).max(4.0)
        };
        let p_in = rotary_arc_point(spec.cx, spec.cy, tick_inner_r, base);
        let p_out = rotary_arc_point(spec.cx, spec.cy, spec.radius + 0.4, base);
        dl.polyline(
            &[p_in, p_out],
            if spec.radius >= 20.0 { 2.0 } else { 1.6 },
            tick_col,
            theme.glow.none,
            None,
        );
    }

    // 6. Live glowing modulation rim sweep arc + effective pointer dot.
    if let Some(raw_eff) = spec.effective_norm.filter(|_| !spec.disabled) {
        let eff = raw_eff.clamp(0.0, 1.0);
        let rim_r = spec.radius + spec.stroke * 0.72;
        let (m0, m1) = if spec.mod_from_origin {
            if spec.bipolar {
                (0.5_f32.min(eff), 0.5_f32.max(eff))
            } else {
                (0.0, eff)
            }
        } else {
            (base.min(eff), base.max(eff))
        };
        let mod_span = (m1 - m0).abs();
        if mod_span > 0.004 {
            let eff_steps = ((mod_span * segments as f32).ceil() as usize).max(2);
            let eff_pts = sample_rotary_arc(spec.cx, spec.cy, rim_r, m0, m1, eff_steps);
            dl.polyline(
                &eff_pts,
                (spec.stroke * 0.64).max(1.8),
                theme.accent.modulation,
                0.52,
                None,
            );
        }
        let dot_r = if spec.radius >= 20.0 { 3.5 } else { 2.4 };
        let (gx, gy) = rotary_arc_point(spec.cx, spec.cy, rim_r, eff);
        dl.rounded_glow(
            Rect::new(gx - dot_r, gy - dot_r, dot_r * 2.0, dot_r * 2.0),
            theme.accent.modulation,
            dot_r,
            0.70,
        );
    }
}
