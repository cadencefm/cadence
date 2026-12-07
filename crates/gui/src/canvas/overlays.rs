//! Live pointer gesture overlays rendered onto `DisplayList::overlay` (`Overlay` layer):
//! - Marking-Menu Flick threshold ring (`38 px`), origin dot, and emerald aiming ray.
//! - Magnetic `+18 px` Drag-to-Patch quadratic Bézier patch cord and snap halo.

use crate::display::{DisplayList, QuadStyle, Rect};
use crate::hit::eval_quad_bezier;
use crate::metrics::UiMetrics;
use crate::pointer::{
    FLICK_RAY_MIN_DIST_PX, MAGNETIC_PORT_SNAP_RADIUS_PX, MARKING_FLICK_THRESHOLD_PX,
};
use crate::theme::Theme;
use crate::widgets::primitives::draw_circle_outline;
use std::f32::consts::{FRAC_PI_2, TAU};

/// Dash count for the `38 px` Marking-Menu Flick threshold ring.
const FLICK_RING_DASH_COUNT: usize = 32;
/// Dash duty cycle for the `38 px` Marking-Menu Flick threshold ring.
const FLICK_RING_DASH_DUTY: f32 = 0.54;
/// Polyline sample count for the live quadratic Bézier drag-to-patch cord preview.
const PATCH_CORD_BEZIER_STEPS: usize = 24;

/// Render the active Marking-Menu Flick threshold ring and aiming ray onto `dl`.
pub fn draw_marking_flick_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    flick_origin: [f32; 2],
    cursor_pos: [f32; 2],
    subrings_entered: usize,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    let dx = cursor_pos[0] - flick_origin[0];
    let dy = cursor_pos[1] - flick_origin[1];
    let dist = dx.hypot(dy);
    if dist <= FLICK_RAY_MIN_DIST_PX && subrings_entered == 0 {
        return;
    }
    let s = ui.ui_scale;
    dl.with_clip(viewport, |dl| {
        let armed = dist >= MARKING_FLICK_THRESHOLD_PX;
        let ring_col = if armed {
            theme.accent.playhead.with_alpha(0.78)
        } else {
            theme.text.secondary.with_alpha(0.46)
        };
        let step = TAU / FLICK_RING_DASH_COUNT as f32;
        let arc = step * FLICK_RING_DASH_DUTY;
        let ring_stroke = (1.35 * s).clamp(1.2, 2.0);
        for i in 0..FLICK_RING_DASH_COUNT {
            let a0 = -FRAC_PI_2 + i as f32 * step;
            let a1 = a0 + arc * 0.5;
            let a2 = a0 + arc;
            let pts = [
                [
                    flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a0.cos(),
                    flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a0.sin(),
                ],
                [
                    flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a1.cos(),
                    flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a1.sin(),
                ],
                [
                    flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a2.cos(),
                    flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a2.sin(),
                ],
            ];
            dl.stroke_pts(&pts, ring_stroke, ring_col, 0.0);
        }

        // Origin anchor dot + glowing emerald ray to cursor.
        let ray_col = theme.accent.playhead;
        let orig_r = (3.2 * s).clamp(2.8, 4.8);
        dl.rounded(
            Rect::new(
                flick_origin[0] - orig_r,
                flick_origin[1] - orig_r,
                orig_r * 2.0,
                orig_r * 2.0,
            ),
            ray_col.with_alpha(0.90),
            orig_r,
        );
        if dist > 1.5 {
            let seg = [flick_origin, cursor_pos];
            dl.stroke_pts(&seg, 4.8 * s.min(1.25), ray_col.with_alpha(0.22), 0.0);
            dl.stroke_pts(
                &seg,
                2.0 * s.min(1.25),
                ray_col.with_alpha(0.95),
                theme.glow.playhead * 0.55,
            );
        }
        if armed {
            let glow_r = 12.0 * s.min(1.25);
            dl.quad(
                Rect::new(
                    cursor_pos[0] - glow_r,
                    cursor_pos[1] - glow_r,
                    glow_r * 2.0,
                    glow_r * 2.0,
                ),
                QuadStyle::radial_glow(ray_col.with_alpha(0.42), glow_r, 0.25),
            );
        }
        let tip_r = (4.0 * s).clamp(3.4, 5.6);
        dl.rounded(
            Rect::new(
                cursor_pos[0] - tip_r,
                cursor_pos[1] - tip_r,
                tip_r * 2.0,
                tip_r * 2.0,
            ),
            ray_col,
            tip_r,
        );
    });
}

/// Render the live drag-to-patch quadratic Bézier cord and magnetic snap halo onto `dl`.
pub fn draw_patch_cord_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    source_pos: [f32; 2],
    cursor_pos: [f32; 2],
    snap_point: Option<[f32; 2]>,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    let s = ui.ui_scale;
    dl.with_clip(viewport, |dl| {
        let end_pos = snap_point.unwrap_or(cursor_pos);
        let col = if snap_point.is_some() {
            theme.accent.playhead
        } else {
            theme.accent.routing
        };

        // Magnetic `+18 px` snap halo around snapped target jack.
        if let Some(snap_pt) = snap_point {
            let r = MAGNETIC_PORT_SNAP_RADIUS_PX;
            dl.quad(
                Rect::new(snap_pt[0] - r, snap_pt[1] - r, r * 2.0, r * 2.0),
                QuadStyle::radial_glow(col.with_alpha(0.42), r, 0.28),
            );
            let ring_r = (8.5 * s).clamp(7.5, 11.5);
            draw_circle_outline(
                dl,
                snap_pt,
                ring_r,
                (1.6 * s).clamp(1.4, 2.2),
                col.with_alpha(0.95),
                24,
            );
        }

        // Glowing quadratic Bézier patch cord from source jack to cursor/snap point.
        let p0 = source_pos;
        let p2 = end_pos;
        let span = (p2[0] - p0[0]).hypot(p2[1] - p0[1]);
        let bow = (span * 0.18).clamp(12.0, 56.0);
        let p1 = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5 - bow];
        let mut pts = Vec::with_capacity(PATCH_CORD_BEZIER_STEPS + 1);
        for i in 0..=PATCH_CORD_BEZIER_STEPS {
            let t = i as f32 / PATCH_CORD_BEZIER_STEPS as f32;
            pts.push(eval_quad_bezier(p0, p1, p2, t));
        }
        dl.stroke_pts(&pts, 5.2 * s.min(1.25), col.with_alpha(0.24), 0.0);
        dl.stroke_pts(
            &pts,
            2.2 * s.min(1.25),
            col.with_alpha(0.96),
            theme.glow.playhead * 0.55,
        );
        let jack_r = (4.0 * s).clamp(3.4, 5.6);
        dl.rounded(
            Rect::new(p0[0] - jack_r, p0[1] - jack_r, jack_r * 2.0, jack_r * 2.0),
            col,
            jack_r,
        );
        let end_r = (4.2 * s).clamp(3.6, 5.8);
        dl.rounded(
            Rect::new(p2[0] - end_r, p2[1] - end_r, end_r * 2.0, end_r * 2.0),
            theme.text.primary.mix(col, 0.55),
            end_r,
        );
    });
}
