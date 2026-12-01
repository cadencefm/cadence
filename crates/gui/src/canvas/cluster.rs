//! Primary Compass Cluster canvas (`ClusterGraphView`): affine `(1280 × 720)` solver
//! projection, compass sector labels, Ghost slots, Bezier `SmartWire`s, and Node cards.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::bezier_wire::{draw_cluster_wire_pills, draw_cluster_wire_strokes, ScreenWire};
use crate::widgets::node_card::{draw_cluster_card, draw_ghost_slot};
use crate::widgets::primitives::draw_mono_text;
use cadence_app::cluster::{CLUSTER_CANVAS_H, CLUSTER_CANVAS_W};
use cadence_app::view::ClusterGraphView;
use cadence_app::LayoutRect;

/// Exact positive affine transform mapping `SolvedCluster` `(1280 × 720)` coordinates
/// into the active `cluster_rect` viewport region, preserving port anchors and Bezier tangents.
#[derive(Clone, Copy, Debug)]
pub struct ClusterTransform {
    pub ox: f32,
    pub oy: f32,
    pub sx: f32,
    pub sy: f32,
}

impl ClusterTransform {
    pub fn from_bounds(bounds: Rect) -> Self {
        let sx = (bounds.w / CLUSTER_CANVAS_W).clamp(0.58, 1.09);
        let sy = (bounds.h / CLUSTER_CANVAS_H).clamp(0.50, 1.09);
        let used_w = CLUSTER_CANVAS_W * sx;
        let used_h = CLUSTER_CANVAS_H * sy;
        Self {
            ox: bounds.x + (bounds.w - used_w) * 0.5,
            oy: bounds.y + (bounds.h - used_h) * 0.5,
            sx,
            sy,
        }
    }

    #[inline]
    pub fn map_point(self, pt: [f32; 2]) -> [f32; 2] {
        [self.ox + pt[0] * self.sx, self.oy + pt[1] * self.sy]
    }

    #[inline]
    pub fn map_rect(self, r: LayoutRect) -> Rect {
        Rect::new(
            self.ox + r.x * self.sx,
            self.oy + r.y * self.sy,
            r.w * self.sx,
            r.h * self.sy,
        )
    }
}

/// Render the Compass Cluster base layer (`base`) and return the [`ClusterTransform`] used
/// for `base_float` pills and radial anchoring.
pub fn draw_cluster_canvas(
    dl: &mut DisplayList,
    rect: Rect,
    cluster: &ClusterGraphView,
    playhead_fraction: f32,
    theme: &Theme,
) -> ClusterTransform {
    let xform = ClusterTransform::from_bounds(rect);
    if rect.is_empty() {
        return xform;
    }

    dl.with_clip(rect, |dl| {
        // 1. Subtle studio crosshair guides & compass sector watermarks.
        draw_compass_backdrop(dl, rect, xform, theme);

        // 2. Ghost sector attachment slots (`a + h/j/k/l`).
        for ghost in &cluster.ghosts {
            // When vertical height is compact (< 500 px) and attach mode isn't armed, hide top/bottom
            // ghosts if North/South cards are populated so sector cards have extra breathing room.
            let crowded_v = rect.h < 500.0
                && !ghost.armed
                && ((ghost.dir == cadence_app::CompassDir::North && !cluster.north.is_empty())
                    || (ghost.dir == cadence_app::CompassDir::South && !cluster.south.is_empty()));
            if !crowded_v {
                draw_ghost_slot(dl, xform.map_rect(ghost.rect), ghost, theme);
            }
        }

        // 3. Bezier `SmartWire` curves, directional chevrons, and animated pulse orbs.
        let screen_wires = map_screen_wires(cluster, xform);
        draw_cluster_wire_strokes(dl, &screen_wires, playhead_fraction, theme);

        // 4. Compass sector cards (`North`, `West`, `East`, `South`) + central `Hub` card.
        let dimmed = cluster.drawer_has_focus;
        for card in cluster
            .north
            .iter()
            .chain(cluster.west.iter())
            .chain(cluster.east.iter())
            .chain(cluster.south.iter())
        {
            draw_cluster_card(dl, xform.map_rect(card.rect), card, dimmed, theme);
        }
        draw_cluster_card(
            dl,
            xform.map_rect(cluster.hub.rect),
            &cluster.hub,
            dimmed,
            theme,
        );
    });
    xform
}

/// Render floating Compass Cluster badges (inline wire modifier/coercion pills) on the
/// `base_float` layer strictly above base text and below modal overlays.
pub fn draw_cluster_float_layer(
    dl: &mut DisplayList,
    rect: Rect,
    cluster: &ClusterGraphView,
    xform: ClusterTransform,
    theme: &Theme,
) {
    if rect.is_empty() || cluster.wires.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        let card_rects: Vec<Rect> = std::iter::once(&cluster.hub)
            .chain(cluster.north.iter())
            .chain(cluster.west.iter())
            .chain(cluster.east.iter())
            .chain(cluster.south.iter())
            .map(|c| xform.map_rect(c.rect))
            .collect();
        let screen_wires = map_screen_wires(cluster, xform);
        draw_cluster_wire_pills(dl, &screen_wires, &card_rects, rect, theme);
    });
}

fn map_screen_wires<'a>(
    cluster: &'a ClusterGraphView,
    xform: ClusterTransform,
) -> Vec<ScreenWire<'a>> {
    cluster
        .wires
        .iter()
        .map(|w| ScreenWire {
            view: w,
            p0: xform.map_point(w.p0),
            ctrl1: xform.map_point(w.ctrl1),
            ctrl2: xform.map_point(w.ctrl2),
            p3: xform.map_point(w.p3),
            midpoint: xform.map_point(w.midpoint),
        })
        .collect()
}

fn draw_compass_backdrop(dl: &mut DisplayList, rect: Rect, xform: ClusterTransform, theme: &Theme) {
    let [hx, hy] = xform.map_point([CLUSTER_CANVAS_W * 0.5, CLUSTER_CANVAS_H * 0.5]);
    let guide_col = theme.grid_line(false);
    dl.fill(
        Rect::new(rect.x + 24.0, hy - 0.5, (rect.w - 48.0).max(0.0), 1.0),
        guide_col,
    );
    dl.fill(
        Rect::new(hx - 0.5, rect.y + 18.0, 1.0, (rect.h - 36.0).max(0.0)),
        guide_col,
    );

    // Subtle concentric studio range ring around Hub.
    let ring_rx = 235.0 * xform.sx;
    let ring_ry = 165.0 * xform.sy;
    let steps = 48usize;
    let pts: Vec<(f32, f32)> = (0..=steps)
        .map(|i| {
            let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
            (hx + ring_rx * a.cos(), hy + ring_ry * a.sin())
        })
        .collect();
    dl.polyline(
        &pts,
        1.0,
        theme.dimmed(theme.border.subtle, 0.65),
        0.0,
        None,
    );

    if rect.h >= 520.0 {
        let lbl_col = theme.dimmed(theme.text.muted, 0.55);
        draw_mono_text(
            dl,
            Rect::new(rect.x + 18.0, rect.y + 8.0, 180.0, 16.0),
            "COMPASS CLUSTER",
            10.5,
            true,
            lbl_col,
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(rect.x + 18.0, hy - 22.0, 96.0, 16.0),
            "W · INPUT [h]",
            10.0,
            false,
            lbl_col,
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(rect.right() - 122.0, hy - 22.0, 104.0, 16.0),
            "E · OUTPUT [l]",
            10.0,
            false,
            lbl_col,
            TextAlign::Right,
            theme,
        );
    }
}
