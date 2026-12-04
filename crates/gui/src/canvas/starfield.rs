//! Stationary Derived 4-Quadrant Causal Starfield Canvas (`StarfieldView`):
//! - World-locked subtle dot matrix & rank guide columns (`MATERIAL`, `VOICES`, `PROCESSING`, `OUTPUT`, South `SCORE`)
//! - Continuous `cam_zoom` + `(pan_x, pan_y)` world-to-screen transform with local Hero `±X`/`±Y` breathing
//! - Living Hero faceplate (`center_id`) with live parameter chips, miniature modulation/activity gauges,
//!   domain accent rails, and micro-icons (`IconId`) vs. compact sibling cards + distinct roaming `focus_id` ring
//! - Smart Bezier cables (`CausalBezier`, `WestMarginArc`, `ScoreRoadmap`, `CollapsedBroadcast` endpoint stubs,
//!   staggered parallel fan-out, offset self-loops with `xN` badges, and live signal pulses)
//! - Inline `f` Flash 1/2-char lowercase pills on `BaseFloat`
//! - Co-emitted [`HitMap`] targets (`EmptySky`, `Wire`, `Node`, `Port`)

use crate::display::{DisplayList, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::bezier_wire::eval_cubic_bezier;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, draw_safe_tag, measure_pill_width,
    CardFrameSpec, NormGaugeSpec, PillStyle,
};
use cadence_app::view::prelude::{
    CausalRank, ClusterEndpoint, LensKind, PortCoercion, SignalKind, WireRouteKind,
};
use cadence_app::view::{StarfieldNodeView, StarfieldView, StarfieldWireView};
use std::collections::HashMap;

/// Minimum continuous zoom clamped during projection.
const STARFIELD_ZOOM_MIN: f32 = 0.35;
/// Maximum continuous zoom clamped during projection.
const STARFIELD_ZOOM_MAX: f32 = 2.20;
/// World-space pitch between subtle Starfield backdrop grid dots.
const DOT_GRID_WORLD_STEP_PX: f32 = 48.0;
/// Minimum screen-space dot pitch before doubling world stride (avoids aliasing at Fit zoom).
const DOT_GRID_MIN_SCREEN_STEP_PX: f32 = 22.0;
/// Radius of subtle backdrop dots in logical pixels.
const DOT_SIZE_PX: f32 = 1.6;
/// Vertical clearance below the top of the Starfield for floating Arrangement Ribbon before rank headers.
const RANK_HEADER_TOP_OFFSET_PX: f32 = 38.0;
/// Height of rank guide header strip.
const RANK_HEADER_H_PX: f32 = 15.0;
/// Horizontal padding around each rank column guide wash in world pixels.
const RANK_GUIDE_PAD_WORLD_PX: f32 = 24.0;
/// Number of polyline samples along each cubic Bezier Starfield cable.
const WIRE_BEZIER_STEPS: usize = 24;
/// Half-width hit tolerance (`<= 9 px` per spec) for clickable Bezier wires.
pub const WIRE_HIT_HALF_TOL_PX: f32 = 9.0;
/// Dash cadence for modulation (`SignalKind::Control`) and `"z-1"` feedback wires.
const DASH_LEN_PX: f32 = 7.0;
const DASH_GAP_PX: f32 = 5.0;
/// Staggered parallel wire bow offset (logical px).
const PARALLEL_WIRE_BOW_PX: f32 = 20.0;
/// Maximum self-loop arc expansion per stacked loop (logical px).
const SELF_LOOP_STEP_PX: f32 = 12.0;
/// Endpoint stub length for collapsed large-graph broadcast wires.
const COLLAPSED_STUB_LEN_PX: f32 = 18.0;
/// Port socket diameter at `1.0x` zoom.
const PORT_DOT_DIAMETER_PX: f32 = 7.5;
/// Clickable port hit radius in logical pixels.
const PORT_HIT_RADIUS_PX: f32 = 10.0;
/// Hero outer glow halo expansion (logical px).
const HERO_HALO_EXPAND_PX: f32 = 4.0;
/// Zoom threshold below which cards switch to high-legibility compact typography.
const LOW_ZOOM_THRESHOLD: f32 = 0.62;
/// Minimum screen-space card height to render Hero parameter chips.
const HERO_CHIP_MIN_CARD_H_PX: f32 = 56.0;
/// Arrowhead chevron size along destination ports.
const ARROW_HEAD_LEN_PX: f32 = 7.0;
const ARROW_HEAD_HALF_W_PX: f32 = 3.8;
/// Tolerance treating an uninitialized `(0, 0)` camera pan as auto-centered on graph bounds.
const DEFAULT_PAN_EPS: f32 = 1e-4;

/// World-to-screen projection transform and placed screen rectangles for one Starfield frame.
#[derive(Clone, Debug)]
pub struct StarfieldTransform {
    pub canvas_rect: Rect,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub node_rects: HashMap<ClusterEndpoint, Rect>,
    pub hero_screen_center: [f32; 2],
    pub focus_screen_center: [f32; 2],
}

impl StarfieldTransform {
    /// Build a deterministic world-to-screen transform for `starfield` inside `canvas_rect`.
    pub fn compute(canvas_rect: Rect, starfield: &StarfieldView) -> Self {
        let zoom = if starfield.cam_zoom.is_finite() {
            starfield
                .cam_zoom
                .clamp(STARFIELD_ZOOM_MIN, STARFIELD_ZOOM_MAX)
        } else {
            1.0
        };

        let bounds_center = starfield.bounds.center();
        let uninitialized_pan =
            starfield.pan_x.abs() < DEFAULT_PAN_EPS && starfield.pan_y.abs() < DEFAULT_PAN_EPS;
        let (pan_x, pan_y) = if uninitialized_pan && starfield.bounds.width() > 1.0 {
            (bounds_center[0], bounds_center[1])
        } else {
            (
                if starfield.pan_x.is_finite() {
                    starfield.pan_x
                } else {
                    bounds_center[0]
                },
                if starfield.pan_y.is_finite() {
                    starfield.pan_y
                } else {
                    bounds_center[1]
                },
            )
        };

        let mut xform = Self {
            canvas_rect,
            zoom,
            pan_x,
            pan_y,
            node_rects: HashMap::with_capacity(starfield.nodes.len()),
            hero_screen_center: canvas_rect.center(),
            focus_screen_center: canvas_rect.center(),
        };

        for node in &starfield.nodes {
            let sr = xform.world_rect_to_screen(Rect::new(
                node.rect.x,
                node.rect.y,
                node.rect.w,
                node.rect.h,
            ));
            xform.node_rects.insert(node.endpoint, sr);
            if node.is_hero {
                xform.hero_screen_center = sr.center();
            }
            if node.is_focused {
                xform.focus_screen_center = sr.center();
            }
        }
        xform
    }

    #[inline]
    pub fn world_to_screen(&self, pt: [f32; 2]) -> [f32; 2] {
        let [cx, cy] = self.canvas_rect.center();
        [
            (pt[0] - self.pan_x) * self.zoom + cx,
            (pt[1] - self.pan_y) * self.zoom + cy,
        ]
    }

    #[inline]
    pub fn world_rect_to_screen(&self, r: Rect) -> Rect {
        let [sx, sy] = self.world_to_screen([r.x, r.y]);
        Rect::new(sx, sy, r.w * self.zoom, r.h * self.zoom)
    }

    #[inline]
    pub fn screen_rect_for(&self, ep: ClusterEndpoint) -> Option<Rect> {
        self.node_rects.get(&ep).copied()
    }
}

/// Render the Causal Starfield `Base` layer (backdrop, rank columns, Bezier wires, port sockets,
/// compact sibling cards, and expanded Living Hero faceplate), returning [`StarfieldTransform`].
pub fn draw_starfield_canvas(
    dl: &mut DisplayList,
    canvas_rect: Rect,
    starfield: &StarfieldView,
    ui: &UiMetrics,
    theme: &Theme,
) -> StarfieldTransform {
    let xform = StarfieldTransform::compute(canvas_rect, starfield);
    if canvas_rect.is_empty() {
        return xform;
    }

    dl.with_clip(canvas_rect, |dl| {
        // 1. Empty sky hit target + subtle world-locked dot matrix & causal rank columns.
        dl.push_hit(HitTarget::EmptySky, HitShape::Rect(canvas_rect));
        draw_starfield_backdrop(dl, canvas_rect, starfield, &xform, ui, theme);

        // 2. Smart Bezier cables & collapsed broadcast stubs behind node cards.
        draw_starfield_wires(dl, starfield, &xform, ui, theme);

        // 3. Node cards in painter's order: compact siblings -> focused cursor -> Living Hero on top.
        for node in &starfield.nodes {
            if !node.is_hero && !node.is_focused {
                draw_starfield_node(dl, node, &xform, ui, theme);
            }
        }
        for node in &starfield.nodes {
            if node.is_focused && !node.is_hero {
                draw_starfield_node(dl, node, &xform, ui, theme);
            }
        }
        for node in &starfield.nodes {
            if node.is_hero {
                draw_starfield_node(dl, node, &xform, ui, theme);
            }
        }
    });

    xform
}

/// Render floating Starfield badges in `BaseFloat` (inline `f` Flash 1/2-char lowercase pills,
/// wire modifier pills, and collapsed broadcast counter badge).
pub fn draw_starfield_float_layer(
    dl: &mut DisplayList,
    canvas_rect: Rect,
    starfield: &StarfieldView,
    xform: &StarfieldTransform,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if canvas_rect.is_empty() {
        return;
    }
    dl.with_clip(canvas_rect, |dl| {
        // 1. Wire summary / coercion pills strictly on focused wires, self-loops, or Score roadmap
        //    wires — never cluttering background wires or occluding node card interiors.
        let mut placed_pills: Vec<Rect> = Vec::new();
        for (idx, wire) in starfield.wires.iter().enumerate() {
            if wire.collapsed {
                continue;
            }
            let is_score = wire.route_kind == WireRouteKind::ScoreRoadmap;
            let show_label = wire.is_focused || wire.from == wire.to || is_score;
            if !show_label {
                continue;
            }
            let Some(label) = wire_pill_label(wire) else {
                continue;
            };
            let geom = resolve_wire_screen_geom(starfield, idx, xform);
            let mut st = if wire.from == wire.to || wire.is_focused {
                PillStyle::badge(theme.domain_color(wire.domain), theme)
            } else {
                PillStyle::subtle(theme)
            };
            st.font_size = (ui.font.micro * xform.zoom.clamp(0.82, 1.05)).clamp(8.5, 11.0);
            st.pad_x = 4.5;
            st.fill = theme.translucent_overlay(0.92);
            let pw = measure_pill_width(&label, st, theme);
            let ph = (st.font_size + 6.0).clamp(15.0, 19.0);
            let mut pr = Rect::new(
                geom.midpoint[0] - pw * 0.5,
                geom.midpoint[1] - ph * 0.5,
                pw,
                ph,
            );
            // Stagger vertically when colliding with an already-placed wire pill.
            for other in &placed_pills {
                if !pr.intersect(*other).is_empty() {
                    pr.y = other.bottom() + 2.0;
                }
            }
            // Never stamp a floating wire pill on top of a Starfield node card's interior.
            let overlaps_card = xform
                .node_rects
                .values()
                .any(|nr| !pr.intersect(*nr).is_empty());
            if overlaps_card {
                continue;
            }
            if !pr.intersect(canvas_rect).is_empty() {
                draw_pill(dl, pr, &label, st, theme);
                placed_pills.push(pr);
            }
        }

        // 2. Inline `f` Flash lowercase 1-char / 2-char target pills directly on visible cards.
        if starfield.flash_active {
            for node in &starfield.nodes {
                let Some(tag) = &node.flash_tag else {
                    continue;
                };
                let Some(sr) = xform.screen_rect_for(node.endpoint) else {
                    continue;
                };
                if sr.intersect(canvas_rect).is_empty() {
                    continue;
                }
                let matches_prefix = starfield.flash_prefix.is_some_and(|p| tag.starts_with(p));
                let tag_h = (20.0 * xform.zoom.clamp(0.85, 1.15)).clamp(17.0, 22.0);
                let accent = if matches_prefix {
                    theme.accent.edit
                } else {
                    theme.accent.warning_key
                };
                let _w = draw_safe_tag(
                    dl,
                    sr.x - 4.0,
                    sr.y - 6.0,
                    tag_h,
                    tag,
                    matches_prefix || starfield.flash_prefix.is_none(),
                    accent,
                    theme,
                );
            }
        }

        // 3. Collapsed large-graph broadcast summary badge (only when `> 50` nodes collapsed wires).
        if starfield.broadcast_collapsed_count > 0 {
            let txt = format!(
                "{} distant broadcast wires collapsed · focus node to reveal",
                starfield.broadcast_collapsed_count
            );
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro;
            st.fill = theme.translucent_overlay(0.90);
            let pw = measure_pill_width(&txt, st, theme);
            let ph = 18.0;
            let pr = Rect::new(
                canvas_rect.center()[0] - pw * 0.5,
                canvas_rect.bottom() - ph - 10.0,
                pw,
                ph,
            );
            draw_pill(dl, pr, &txt, st, theme);
        }
    });
}

fn draw_starfield_backdrop(
    dl: &mut DisplayList,
    canvas_rect: Rect,
    starfield: &StarfieldView,
    xform: &StarfieldTransform,
    ui: &UiMetrics,
    theme: &Theme,
) {
    // 1. Subtle rank column guide bands & uppercase headers (`MATERIAL`, `VOICES`, `PROCESSING`, `OUTPUT`, South `SCORE`).
    let mut rank_bounds: [(f32, f32, f32, f32); 4] = [(
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ); 4];
    let mut score_bounds: (f32, f32, f32, f32) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );

    for node in &starfield.nodes {
        let r = node.rect;
        match node.rank {
            CausalRank::Score => {
                score_bounds.0 = score_bounds.0.min(r.x);
                score_bounds.1 = score_bounds.1.min(r.y);
                score_bounds.2 = score_bounds.2.max(r.x + r.w);
                score_bounds.3 = score_bounds.3.max(r.y + r.h);
            }
            rank => {
                let idx = usize::from(rank.index()).min(3);
                rank_bounds[idx].0 = rank_bounds[idx].0.min(r.x);
                rank_bounds[idx].1 = rank_bounds[idx].1.min(r.y);
                rank_bounds[idx].2 = rank_bounds[idx].2.max(r.x + r.w);
                rank_bounds[idx].3 = rank_bounds[idx].3.max(r.y + r.h);
            }
        }
    }

    let rank_headers = ["MATERIAL", "VOICES", "PROCESSING", "OUTPUT"];
    let score_band_top_screen = if score_bounds.1.is_finite() {
        xform.world_to_screen([0.0, score_bounds.1 - 44.0])[1]
    } else {
        canvas_rect.bottom() - 8.0
    };

    let min_header_y = canvas_rect.y + RANK_HEADER_TOP_OFFSET_PX;
    for (idx, &(min_x, min_y, max_x, max_y)) in rank_bounds.iter().enumerate() {
        if !min_x.is_finite() || !max_x.is_finite() || !min_y.is_finite() {
            continue;
        }
        let sx0 = xform.world_to_screen([min_x - RANK_GUIDE_PAD_WORLD_PX, 0.0])[0];
        let sx1 = xform.world_to_screen([max_x + RANK_GUIDE_PAD_WORLD_PX, 0.0])[0];
        let top_card_y = xform.world_to_screen([0.0, min_y])[1];
        let bot_card_y = xform.world_to_screen([0.0, max_y])[1];
        let guide_top = (top_card_y - RANK_HEADER_H_PX - 5.0).max(min_header_y);
        let guide_bottom = (bot_card_y + 16.0)
            .min(score_band_top_screen)
            .max(guide_top + 40.0);
        let band = Rect::new(
            sx0,
            guide_top,
            (sx1 - sx0).max(0.0),
            guide_bottom - guide_top,
        );
        if !band.intersect(canvas_rect).is_empty() {
            dl.rounded(band, theme.starfield.rank_guide_bg, theme.radii.panel);
            // Draw subtle rank header strictly above the top card so cards never occlude header prose.
            let hdr_y = (top_card_y - RANK_HEADER_H_PX - 2.0).max(min_header_y);
            if hdr_y + RANK_HEADER_H_PX <= top_card_y + 1.0 {
                draw_mono_text(
                    dl,
                    Rect::new(
                        band.x + 8.0,
                        hdr_y,
                        (band.w - 16.0).max(0.0),
                        RANK_HEADER_H_PX,
                    ),
                    rank_headers[idx],
                    ui.font.micro,
                    true,
                    theme.starfield.rank_header_text,
                    TextAlign::Left,
                    theme,
                );
            }
        }
    }

    // Dedicated South `SCORE` horizon wash + header strictly clear above Section cards.
    if score_bounds.0.is_finite() && score_bounds.2.is_finite() {
        let sx0 = xform.world_to_screen([score_bounds.0 - RANK_GUIDE_PAD_WORLD_PX, 0.0])[0];
        let sx1 = xform.world_to_screen([score_bounds.2 + RANK_GUIDE_PAD_WORLD_PX, 0.0])[0];
        let top_sec_y = xform.world_to_screen([0.0, score_bounds.1])[1];
        let bot_sec_y = xform.world_to_screen([0.0, score_bounds.3])[1];
        let sy0 = top_sec_y - RANK_HEADER_H_PX - 12.0;
        let sy1 = bot_sec_y + 24.0;
        let score_rect = Rect::new(sx0, sy0, (sx1 - sx0).max(0.0), (sy1 - sy0).max(0.0));
        if !score_rect.intersect(canvas_rect).is_empty() {
            dl.panel(
                score_rect,
                theme.starfield.score_horizon_bg,
                theme.dimmed(theme.domain_color(SignalKind::Score), 0.24),
                theme.radii.panel,
                1.0,
                0.0,
            );
            draw_mono_text(
                dl,
                Rect::new(
                    score_rect.x + 10.0,
                    score_rect.y + 3.0,
                    (score_rect.w - 20.0).max(0.0),
                    RANK_HEADER_H_PX,
                ),
                "SCORE ROADMAP",
                ui.font.micro,
                true,
                theme.dimmed(theme.domain_color(SignalKind::Score), 0.85),
                TextAlign::Left,
                theme,
            );
        }
    }

    // 2. World-locked subtle dot matrix (coarsens cleanly at low Fit zoom to stay whisper-quiet).
    let mut world_step = DOT_GRID_WORLD_STEP_PX;
    while world_step * xform.zoom < DOT_GRID_MIN_SCREEN_STEP_PX {
        world_step *= 2.0;
    }
    let screen_step = world_step * xform.zoom;
    let [cx, cy] = canvas_rect.center();
    let origin_x = cx - xform.pan_x * xform.zoom;
    let origin_y = cy - xform.pan_y * xform.zoom;

    let first_ix = ((canvas_rect.x - origin_x) / screen_step).floor() as i32;
    let last_ix = ((canvas_rect.right() - origin_x) / screen_step).ceil() as i32;
    let first_iy = ((canvas_rect.y - origin_y) / screen_step).floor() as i32;
    let last_iy = ((canvas_rect.bottom() - origin_y) / screen_step).ceil() as i32;

    let dot_col = theme.starfield.backdrop_dot;
    let half_dot = DOT_SIZE_PX * 0.5;
    for iy in first_iy..=last_iy {
        let sy = origin_y + iy as f32 * screen_step;
        if sy < canvas_rect.y || sy > canvas_rect.bottom() {
            continue;
        }
        for ix in first_ix..=last_ix {
            let sx = origin_x + ix as f32 * screen_step;
            if sx < canvas_rect.x || sx > canvas_rect.right() {
                continue;
            }
            dl.rounded(
                Rect::new(sx - half_dot, sy - half_dot, DOT_SIZE_PX, DOT_SIZE_PX),
                dot_col,
                half_dot,
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ScreenWireGeom {
    p0: [f32; 2],
    ctrl1: [f32; 2],
    ctrl2: [f32; 2],
    p3: [f32; 2],
    midpoint: [f32; 2],
}

fn resolve_wire_screen_geom(
    starfield: &StarfieldView,
    idx: usize,
    xform: &StarfieldTransform,
) -> ScreenWireGeom {
    let w = &starfield.wires[idx];
    let p0 = xform.world_to_screen(w.p0);
    let ctrl1 = xform.world_to_screen(w.ctrl1);
    let ctrl2 = xform.world_to_screen(w.ctrl2);
    let p3 = xform.world_to_screen(w.p3);

    // Self-loop offset arc cleanly outside the card's top-right corner.
    if w.from == w.to {
        if let Some(sr) = xform.screen_rect_for(w.from) {
            let self_rank = starfield.wires[..idx]
                .iter()
                .filter(|prev| prev.from == prev.to && prev.from == w.from)
                .count() as f32;
            let spread = self_rank * SELF_LOOP_STEP_PX * xform.zoom.clamp(0.6, 1.2);
            let lp0 = [sr.right() - 18.0 * xform.zoom, sr.y];
            let lp3 = [sr.right(), sr.y + 18.0 * xform.zoom];
            let lc1 = [
                sr.right() + 18.0 * xform.zoom + spread,
                sr.y - 36.0 * xform.zoom - spread,
            ];
            let lc2 = [
                sr.right() + 44.0 * xform.zoom + spread,
                sr.y + 4.0 * xform.zoom + spread,
            ];
            let mid = eval_cubic_bezier(lp0, lc1, lc2, lp3, 0.5);
            return ScreenWireGeom {
                p0: lp0,
                ctrl1: lc1,
                ctrl2: lc2,
                p3: lp3,
                midpoint: mid,
            };
        }
    }

    // Parallel or reverse same-endpoint wires fan out cleanly along perpendicular normal.
    let has_reverse =
        starfield.wires.iter().enumerate().any(|(j, other)| {
            j != idx && !other.collapsed && other.from == w.to && other.to == w.from
        });
    let same_total = starfield
        .wires
        .iter()
        .filter(|other| !other.collapsed && other.from == w.from && other.to == w.to)
        .count();
    let same_rank = starfield.wires[..idx]
        .iter()
        .filter(|other| !other.collapsed && other.from == w.from && other.to == w.to)
        .count();

    let bow = if has_reverse {
        (PARALLEL_WIRE_BOW_PX + same_rank as f32 * 14.0) * xform.zoom.clamp(0.65, 1.15)
    } else if same_total > 1 {
        ((same_rank as f32) - (same_total as f32 - 1.0) * 0.5)
            * PARALLEL_WIRE_BOW_PX
            * xform.zoom.clamp(0.65, 1.15)
    } else {
        0.0
    };

    if bow.abs() > 0.5 {
        let dx = p3[0] - p0[0];
        let dy = p3[1] - p0[1];
        let len = dx.hypot(dy).max(1.0);
        let nx = -dy / len;
        let ny = dx / len;
        let c1 = [ctrl1[0] + nx * bow, ctrl1[1] + ny * bow];
        let c2 = [ctrl2[0] + nx * bow, ctrl2[1] + ny * bow];
        let mid = eval_cubic_bezier(p0, c1, c2, p3, 0.5);
        return ScreenWireGeom {
            p0,
            ctrl1: c1,
            ctrl2: c2,
            p3,
            midpoint: mid,
        };
    }

    let midpoint = eval_cubic_bezier(p0, ctrl1, ctrl2, p3, 0.5);
    ScreenWireGeom {
        p0,
        ctrl1,
        ctrl2,
        p3,
        midpoint,
    }
}

fn draw_starfield_wires(
    dl: &mut DisplayList,
    starfield: &StarfieldView,
    xform: &StarfieldTransform,
    ui: &UiMetrics,
    theme: &Theme,
) {
    // Track collapsed broadcast endpoint counts per node for compact `→ N` / `← N` badges.
    let mut collapsed_out: HashMap<ClusterEndpoint, (usize, Color)> = HashMap::new();
    let mut collapsed_in: HashMap<ClusterEndpoint, (usize, Color)> = HashMap::new();

    for (idx, wire) in starfield.wires.iter().enumerate() {
        let dom_col = theme.domain_color(wire.domain);
        if wire.collapsed || wire.route_kind == WireRouteKind::CollapsedBroadcast {
            collapsed_out
                .entry(wire.from)
                .and_modify(|e| e.0 += 1)
                .or_insert((1, dom_col));
            collapsed_in
                .entry(wire.to)
                .and_modify(|e| e.0 += 1)
                .or_insert((1, dom_col));
            continue;
        }

        let geom = resolve_wire_screen_geom(starfield, idx, xform);
        let emphasized = wire.is_focused || wire.is_illuminated;
        let stroke_w = if emphasized {
            2.4
        } else if wire.route_kind == WireRouteKind::ScoreRoadmap {
            1.8
        } else {
            1.6
        } * xform.zoom.clamp(0.72, 1.15);

        let color = if wire.muted {
            theme.dimmed(theme.badges.bypass, 0.48)
        } else if emphasized {
            dom_col
        } else if wire.route_kind == WireRouteKind::WestMarginArc {
            theme.dimmed(dom_col, 0.72)
        } else {
            theme.dimmed(dom_col, 0.58)
        };

        let pulse = if starfield.transport_active && !wire.muted {
            wire.pulse.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let emissive = if wire.muted {
            0.0
        } else if emphasized {
            theme.glow.focus_border * 0.9 + pulse * 0.35
        } else if pulse > 0.04 {
            pulse * 0.45
        } else {
            0.0
        };

        let pts: Vec<(f32, f32)> = (0..=WIRE_BEZIER_STEPS)
            .map(|i| {
                let t = i as f32 / WIRE_BEZIER_STEPS as f32;
                let [x, y] = eval_cubic_bezier(geom.p0, geom.ctrl1, geom.ctrl2, geom.p3, t);
                (x, y)
            })
            .collect();

        let is_feedback = wire
            .summary
            .as_deref()
            .is_some_and(|s| s.contains("z-1") || s.contains("z⁻¹"));
        let is_dashed = matches!(wire.domain, SignalKind::Control)
            || matches!(
                wire.coercion,
                Some(PortCoercion::ControlToCv | PortCoercion::AudioToModulation)
            )
            || is_feedback
            || wire.muted;

        if is_dashed {
            draw_dashed_polyline(dl, &pts, stroke_w, color, emissive);
        } else {
            dl.polyline(&pts, stroke_w, color, emissive, None);
        }

        // Crisp destination arrowhead chevron.
        if pts.len() >= 2 {
            let tip = pts[pts.len() - 1];
            let prev = pts[pts.len() - 2];
            draw_arrow_chevron(dl, prev, tip, color, xform.zoom.clamp(0.7, 1.1), emissive);
        }

        // Animated signal pulse orb riding the cable while transport/audition is active.
        if pulse > 0.03 {
            let orb_t = (starfield.beat_phase + (idx as f32 * 0.19)).fract();
            let [ox, oy] = eval_cubic_bezier(geom.p0, geom.ctrl1, geom.ctrl2, geom.p3, orb_t);
            let r = (3.4 + pulse * 2.0) * xform.zoom.clamp(0.7, 1.15);
            dl.rounded_glow(
                Rect::new(ox - r, oy - r, r * 2.0, r * 2.0),
                dom_col,
                r,
                theme.glow.playhead * (0.65 + pulse * 0.4),
            );
        }

        // Co-emit clickable `HitShape::QuadBezier` split cleanly at `t = 0.5` for exact S-curve hit accuracy.
        emit_cubic_wire_hit(dl, HitTarget::Wire(wire.wire_id.get()), geom);
    }

    // Draw subtle collapsed broadcast endpoint stubs + `→N` / `←N` pills for dense `> 50` node graphs.
    for (ep, (count, col)) in collapsed_out {
        if let Some(sr) = xform.screen_rect_for(ep) {
            let y = sr.center()[1];
            let x0 = sr.right();
            let x1 = x0 + COLLAPSED_STUB_LEN_PX * xform.zoom.clamp(0.7, 1.1);
            dl.polyline(
                &[(x0, y), (x1, y)],
                1.4,
                theme.starfield.wire_dim,
                0.0,
                None,
            );
            let lbl = format!("→{count}");
            let mut st = PillStyle::badge(col, theme);
            st.font_size = ui.font.micro;
            st.pad_x = 3.5;
            let pw = measure_pill_width(&lbl, st, theme);
            draw_pill(dl, Rect::new(x1 + 2.0, y - 7.5, pw, 15.0), &lbl, st, theme);
        }
    }
    for (ep, (count, col)) in collapsed_in {
        if let Some(sr) = xform.screen_rect_for(ep) {
            let y = sr.center()[1];
            let x1 = sr.x;
            let x0 = x1 - COLLAPSED_STUB_LEN_PX * xform.zoom.clamp(0.7, 1.1);
            dl.polyline(
                &[(x0, y), (x1, y)],
                1.4,
                theme.starfield.wire_dim,
                0.0,
                None,
            );
            let lbl = format!("{count}→");
            let mut st = PillStyle::badge(col, theme);
            st.font_size = ui.font.micro;
            st.pad_x = 3.5;
            let pw = measure_pill_width(&lbl, st, theme);
            draw_pill(
                dl,
                Rect::new(x0 - pw - 2.0, y - 7.5, pw, 15.0),
                &lbl,
                st,
                theme,
            );
        }
    }
}

fn emit_cubic_wire_hit(dl: &mut DisplayList, target: HitTarget, g: ScreenWireGeom) {
    // De Casteljau split at t = 0.5 into two accurate quadratic Bézier hit segments.
    let mid = |a: [f32; 2], b: [f32; 2]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
    let m01 = mid(g.p0, g.ctrl1);
    let m12 = mid(g.ctrl1, g.ctrl2);
    let m23 = mid(g.ctrl2, g.p3);
    let m012 = mid(m01, m12);
    let m123 = mid(m12, m23);
    let split = mid(m012, m123);

    let q1_a = [
        0.75 * (m01[0] + m012[0]) - 0.25 * (g.p0[0] + split[0]),
        0.75 * (m01[1] + m012[1]) - 0.25 * (g.p0[1] + split[1]),
    ];
    let q1_b = [
        0.75 * (m123[0] + m23[0]) - 0.25 * (split[0] + g.p3[0]),
        0.75 * (m123[1] + m23[1]) - 0.25 * (split[1] + g.p3[1]),
    ];

    dl.push_hit(
        target,
        HitShape::QuadBezier {
            p0: g.p0,
            p1: q1_a,
            p2: split,
            half_tol: WIRE_HIT_HALF_TOL_PX,
        },
    );
    dl.push_hit(
        target,
        HitShape::QuadBezier {
            p0: split,
            p1: q1_b,
            p2: g.p3,
            half_tol: WIRE_HIT_HALF_TOL_PX,
        },
    );
}

fn draw_dashed_polyline(
    dl: &mut DisplayList,
    pts: &[(f32, f32)],
    width: f32,
    color: Color,
    emissive: f32,
) {
    if pts.len() < 2 {
        return;
    }
    let period = DASH_LEN_PX + DASH_GAP_PX;
    let mut dist = 0.0_f32;
    let mut seg_buf: Vec<(f32, f32)> = Vec::with_capacity(8);

    for win in pts.windows(2) {
        let a = win[0];
        let b = win[1];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let seg_len = dx.hypot(dy);
        if seg_len < 1e-4 {
            continue;
        }
        let mut t_cur = 0.0_f32;
        while t_cur < seg_len {
            let phase = dist % period;
            let in_dash = phase < DASH_LEN_PX;
            let remain_phase = if in_dash {
                DASH_LEN_PX - phase
            } else {
                period - phase
            };
            let step = remain_phase.min(seg_len - t_cur);
            let f0 = t_cur / seg_len;
            let f1 = (t_cur + step) / seg_len;
            if in_dash {
                let p0 = (a.0 + dx * f0, a.1 + dy * f0);
                let p1 = (a.0 + dx * f1, a.1 + dy * f1);
                if seg_buf.is_empty() {
                    seg_buf.push(p0);
                }
                seg_buf.push(p1);
            } else if seg_buf.len() >= 2 {
                dl.polyline(&seg_buf, width, color, emissive, None);
                seg_buf.clear();
            } else {
                seg_buf.clear();
            }
            t_cur += step;
            dist += step;
        }
    }
    if seg_buf.len() >= 2 {
        dl.polyline(&seg_buf, width, color, emissive, None);
    }
}

fn draw_arrow_chevron(
    dl: &mut DisplayList,
    prev: (f32, f32),
    tip: (f32, f32),
    color: Color,
    scale: f32,
    emissive: f32,
) {
    let dx = tip.0 - prev.0;
    let dy = tip.1 - prev.1;
    let len = dx.hypot(dy);
    if len < 1e-4 {
        return;
    }
    let tx = dx / len;
    let ty = dy / len;
    let nx = -ty;
    let ny = tx;
    let back_len = ARROW_HEAD_LEN_PX * scale;
    let wing = ARROW_HEAD_HALF_W_PX * scale;
    let p_left = (
        tip.0 - tx * back_len + nx * wing,
        tip.1 - ty * back_len + ny * wing,
    );
    let p_right = (
        tip.0 - tx * back_len - nx * wing,
        tip.1 - ty * back_len - ny * wing,
    );
    dl.polyline(&[p_left, tip, p_right], 1.5 * scale, color, emissive, None);
}

fn wire_pill_label(wire: &StarfieldWireView) -> Option<String> {
    if wire.from == wire.to {
        return Some(wire.summary.clone().unwrap_or_else(|| "×2".to_string()));
    }
    if let Some(summary) = &wire.summary {
        if !summary.is_empty() {
            return Some(summary.clone());
        }
    }
    match wire.coercion {
        Some(PortCoercion::EventsToPitchCv) => Some("1V/Oct".into()),
        Some(PortCoercion::EventsToTrigGate) => Some("Trig".into()),
        Some(PortCoercion::EventsToChoke) => Some("Choke".into()),
        Some(PortCoercion::EventsToSidechain) => Some("SC".into()),
        Some(PortCoercion::ControlToCv) => Some("CV".into()),
        Some(PortCoercion::AudioToModulation) => Some("FM/Mod".into()),
        Some(PortCoercion::Identity(_)) | None => None,
    }
}

fn node_icon(node: &StarfieldNodeView) -> IconId {
    match node.lens_kind {
        Some(LensKind::ConductorOrbit) => IconId::Segno,
        Some(LensKind::PhraseBloom) | Some(LensKind::PolyrhythmMatrix) => IconId::Grid,
        Some(LensKind::WaveformSlice) => IconId::Play,
        Some(LensKind::BodeEq) | Some(LensKind::TransferGr) | Some(LensKind::SpaceTapModal) => {
            IconId::Diamond
        }
        Some(LensKind::AdsrCurve) => IconId::Flash,
        Some(LensKind::Oscilloscope) => IconId::Dot,
        Some(LensKind::TransformDiff) => IconId::ArrowRight,
        Some(LensKind::SoundstageMacro) => {
            if node.muted {
                IconId::SpeakerMuted
            } else {
                IconId::Speaker
            }
        }
        None => IconId::Grid,
    }
}

fn is_unhydrated_sampler(node: &StarfieldNodeView) -> bool {
    if !node.kind_label.eq_ignore_ascii_case("Sampler") {
        return false;
    }
    let lower = node.summary_line.to_ascii_lowercase();
    lower.contains("no sample") || lower.contains("unloaded") || lower.contains("empty")
}

fn draw_starfield_node(
    dl: &mut DisplayList,
    node: &StarfieldNodeView,
    xform: &StarfieldTransform,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let Some(sr) = xform.screen_rect_for(node.endpoint) else {
        return;
    };
    if sr.is_empty() || sr.intersect(xform.canvas_rect).is_empty() {
        return;
    }

    let dom_col = theme.domain_color(node.domain);
    let alpha = if node.muted { 0.68 } else { 1.0 };
    let (fill_top, fill_bot, base_border) =
        theme.card_surface(dom_col, node.is_hero, node.is_focused);

    // Subtle ambient halo behind the active Living Hero faceplate.
    if node.is_hero {
        let halo = Rect::new(
            sr.x - HERO_HALO_EXPAND_PX,
            sr.y - HERO_HALO_EXPAND_PX,
            sr.w + HERO_HALO_EXPAND_PX * 2.0,
            sr.h + HERO_HALO_EXPAND_PX * 2.0,
        );
        dl.panel(
            halo,
            theme.starfield.hero_halo,
            theme.dimmed(dom_col, 0.35),
            theme.radii.panel + 3.0,
            1.0,
            theme.glow.focus_border * 0.9,
        );
    }

    let (border, border_w, emissive) = if node.is_focused && !node.is_hero {
        (
            theme.focus_ring(theme.accent.focus),
            2.2,
            theme.glow.focus_border * 1.45,
        )
    } else if node.is_hero {
        (
            theme.focus_ring(dom_col),
            2.0,
            theme.glow.focus_border * 1.25,
        )
    } else if node.is_illuminated {
        (
            theme.focus_ring(dom_col),
            1.8,
            theme.glow.focus_border * 0.85,
        )
    } else if node.is_active_context {
        (theme.subtle_border(dom_col), 1.3, 0.0)
    } else {
        (base_border, 1.0, 0.0)
    };

    let card_fill_top = if node.is_illuminated && !node.is_hero {
        theme.tint_surface(dom_col, 0.36)
    } else {
        fill_top
    };

    draw_card_frame(
        dl,
        sr,
        CardFrameSpec {
            fill_top: theme.dimmed(card_fill_top, alpha),
            fill_bottom: theme.dimmed(fill_bot, alpha),
            border: theme.dimmed(border, alpha),
            border_width: border_w,
            radius: theme.radii.panel,
            emissive,
            left_rail: Some(if node.muted {
                theme.dimmed(theme.badges.bypass, 0.7)
            } else {
                theme.dimmed(dom_col, alpha)
            }),
            top_rail: node.is_hero.then_some(theme.dimmed(dom_col, 0.85)),
        },
        theme,
    );

    // Distinct corner focus brackets when roaming cursor `focus_id != center_id`.
    if node.is_focused && !node.is_hero {
        draw_focus_brackets(
            dl,
            sr,
            theme.focus_ring(theme.accent.focus),
            theme.glow.focus_border,
        );
    }

    // Co-emit interactive card hit target + West/East port sockets.
    if let ClusterEndpoint::Node(nid) = node.endpoint {
        dl.push_hit(HitTarget::Node(nid), HitShape::Rect(sr));
        draw_node_ports(dl, sr, nid, dom_col, xform.zoom, theme);
    }

    dl.with_clip(sr, |dl| {
        if node.is_hero {
            draw_hero_faceplate_body(dl, sr, node, dom_col, xform.zoom, ui, theme);
        } else {
            draw_compact_sibling_body(dl, sr, node, dom_col, xform.zoom, ui, theme);
        }
    });
}

fn draw_focus_brackets(dl: &mut DisplayList, sr: Rect, color: Color, glow: f32) {
    let arm = (sr.h * 0.24).clamp(6.0, 12.0);
    let pad = 2.5;
    let x0 = sr.x - pad;
    let y0 = sr.y - pad;
    let x1 = sr.right() + pad;
    let y1 = sr.bottom() + pad;
    dl.polyline(
        &[(x0, y0 + arm), (x0, y0), (x0 + arm, y0)],
        1.8,
        color,
        glow,
        None,
    );
    dl.polyline(
        &[(x1 - arm, y0), (x1, y0), (x1, y0 + arm)],
        1.8,
        color,
        glow,
        None,
    );
    dl.polyline(
        &[(x0, y1 - arm), (x0, y1), (x0 + arm, y1)],
        1.8,
        color,
        glow,
        None,
    );
    dl.polyline(
        &[(x1 - arm, y1), (x1, y1), (x1, y1 - arm)],
        1.8,
        color,
        glow,
        None,
    );
}

fn draw_node_ports(
    dl: &mut DisplayList,
    sr: Rect,
    nid: cadence_app::view::prelude::NodeId,
    dom_col: Color,
    zoom: f32,
    theme: &Theme,
) {
    let d = (PORT_DOT_DIAMETER_PX * zoom.clamp(0.65, 1.15)).clamp(4.5, 9.0);
    let r = d * 0.5;
    let cy = sr.center()[1];
    let left_pt = [sr.x, cy];
    let right_pt = [sr.right(), cy];

    for (pt, is_output) in [(left_pt, false), (right_pt, true)] {
        dl.panel(
            Rect::new(pt[0] - r, pt[1] - r, d, d),
            theme.starfield.port_fill,
            if is_output {
                dom_col
            } else {
                theme.starfield.port_ring
            },
            r,
            1.2,
            0.0,
        );
        dl.push_hit(
            HitTarget::Port {
                node: nid,
                port_index: 0,
                is_output,
            },
            HitShape::Circle {
                center: pt,
                radius: PORT_HIT_RADIUS_PX,
            },
        );
    }
}

fn draw_hero_faceplate_body(
    dl: &mut DisplayList,
    sr: Rect,
    node: &StarfieldNodeView,
    dom_col: Color,
    zoom: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let z = zoom.clamp(0.55, 1.25);
    let pad_l = 10.0 * z;
    let pad_r = 8.0 * z;
    let top_y = sr.y + 6.0 * z;
    let row1_h = (18.0 * z).clamp(13.0, 22.0);
    let title_sz = (ui.font.body * z).clamp(9.5, 16.0);
    let small_sz = (ui.font.micro * z).clamp(8.0, 11.5);

    // Leading micro-icon.
    let icon_sz = (12.0 * z).clamp(8.5, 14.0);
    dl.icon(
        Rect::new(
            sr.x + pad_l,
            top_y + (row1_h - icon_sz) * 0.5,
            icon_sz,
            icon_sz,
        ),
        node_icon(node),
        dom_col,
        0.0,
        theme.glow.focus_border * 0.5,
    );

    // Right-aligned status pills (`[NO SAMPLE]`, `M`, `S`, kind badge).
    let mut rx = sr.right() - pad_r;
    let badge_h = (15.0 * z).clamp(12.0, 17.0);
    let badge_y = top_y + (row1_h - badge_h) * 0.5;
    let mut push_badge = |txt: &str, mut st: PillStyle| {
        st.font_size = (small_sz - 0.5).max(8.0);
        st.pad_x = 4.0 * z.clamp(0.7, 1.0);
        let w = measure_pill_width(txt, st, theme);
        if rx - w > sr.x + pad_l + icon_sz + 32.0 {
            rx -= w;
            draw_pill(dl, Rect::new(rx, badge_y, w, badge_h), txt, st, theme);
            rx -= 4.0;
        }
    };

    if is_unhydrated_sampler(node) {
        push_badge(
            "NO SAMPLE",
            PillStyle::badge(theme.starfield.no_sample_pill, theme),
        );
    }
    if node.solo {
        push_badge(
            "S",
            PillStyle::solid_accent(theme.accent.warning_key, 0.3, theme),
        );
    }
    if node.muted {
        push_badge("M", PillStyle::badge(theme.badges.bypass, theme));
    }
    if zoom >= LOW_ZOOM_THRESHOLD {
        push_badge(&node.kind_label, PillStyle::badge(dom_col, theme));
    }

    let title_x = sr.x + pad_l + icon_sz + 5.0;
    let title_w = (rx - title_x - 4.0).max(16.0);
    draw_mono_text(
        dl,
        Rect::new(title_x, top_y, title_w, row1_h),
        &node.title,
        title_sz,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    // Live parameter chips or compact readout depending on projected height / zoom.
    let body_y = top_y + row1_h + 4.0 * z;
    let meter_h = 3.0;
    let body_h = (sr.bottom() - meter_h - 6.0 - body_y).max(0.0);

    if sr.h >= HERO_CHIP_MIN_CARD_H_PX && !node.params.is_empty() && body_h >= 18.0 {
        let max_chips = if zoom < LOW_ZOOM_THRESHOLD {
            1
        } else {
            node.params.len().min(3)
        };
        let gap = 4.0 * z;
        let inner_w = (sr.w - pad_l - pad_r).max(20.0);
        let chip_w =
            ((inner_w - gap * (max_chips.saturating_sub(1) as f32)) / max_chips as f32).max(24.0);
        let chip_h = body_h.min(34.0 * z).max(18.0);
        for (i, p) in node.params.iter().take(max_chips).enumerate() {
            let cr = Rect::new(
                sr.x + pad_l + i as f32 * (chip_w + gap),
                body_y,
                chip_w,
                chip_h,
            );
            dl.panel(
                cr,
                theme.surface.recessed.with_alpha(0.85),
                if p.modulated {
                    theme.dimmed(theme.accent.modulation, 0.72)
                } else {
                    theme.border.subtle
                },
                theme.radii.badge,
                1.0,
                0.0,
            );
            let ci = cr.inset(3.5, 2.0);
            if !ci.is_empty() {
                draw_mono_text(
                    dl,
                    Rect::new(ci.x, ci.y, ci.w, (ci.h * 0.45).max(8.0)),
                    &p.label,
                    (small_sz - 1.0).max(7.5),
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                    theme,
                );
                draw_mono_text(
                    dl,
                    Rect::new(ci.x, ci.y + ci.h * 0.36, ci.w, (ci.h * 0.42).max(8.0)),
                    &p.value_text,
                    small_sz,
                    true,
                    if p.modulated {
                        theme.accent.modulation
                    } else {
                        theme.text.primary
                    },
                    TextAlign::Left,
                    theme,
                );
                if ci.h >= 20.0 {
                    draw_norm_gauge(
                        dl,
                        Rect::new(ci.x, ci.bottom() - 3.5, ci.w, 3.5),
                        NormGaugeSpec {
                            base_norm: p.base_norm,
                            effective_norm: p.effective_norm,
                            default_norm: Some(p.default_norm),
                            bipolar: p.bipolar,
                            accent: dom_col,
                            emissive: 0.0,
                        },
                        theme,
                    );
                }
            }
        }
    } else if body_h >= 10.0 {
        draw_mono_text(
            dl,
            Rect::new(
                sr.x + pad_l,
                body_y,
                (sr.w - pad_l - pad_r).max(16.0),
                body_h,
            ),
            &node.summary_line,
            small_sz,
            false,
            theme.text.secondary,
            TextAlign::Left,
            theme,
        );
    }

    // Bottom live activity energy bar across the Hero faceplate.
    let bar_w = (sr.w - pad_l - pad_r).max(8.0);
    let bar_rect = Rect::new(sr.x + pad_l, sr.bottom() - meter_h - 3.5, bar_w, meter_h);
    dl.rounded(bar_rect, theme.meter.track_bg, 1.5);
    let act = node.activity.clamp(0.0, 1.0);
    if act > 0.02 {
        dl.rounded_glow(
            Rect::new(bar_rect.x, bar_rect.y, (bar_rect.w * act).max(3.0), meter_h),
            dom_col,
            1.5,
            theme.glow.active_note * act,
        );
    }
}

fn draw_compact_sibling_body(
    dl: &mut DisplayList,
    sr: Rect,
    node: &StarfieldNodeView,
    dom_col: Color,
    zoom: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let z = zoom.clamp(0.55, 1.20);
    let pad_l = 9.0 * z;
    let pad_r = 7.0 * z;
    let title_sz = (ui.font.small * z).clamp(8.5, 13.5);
    let sub_sz = (ui.font.micro * z).clamp(7.5, 10.5);

    // Live activity LED dot on the far right.
    let led_d = (6.0 * z).clamp(4.0, 7.0);
    let act = node.activity.clamp(0.0, 1.0);
    let mut rx = sr.right() - pad_r;
    if act > 0.05 {
        rx -= led_d;
        dl.rounded_glow(
            Rect::new(rx, sr.y + 8.0 * z, led_d, led_d),
            dom_col,
            led_d * 0.5,
            theme.glow.active_note * act,
        );
        rx -= 4.0;
    }

    // Optional compact badge (`NO SAMPLE`, folded group `⊞ GRP`, `M`/`S`).
    let badge_h = (13.0 * z).clamp(10.0, 15.0);
    let badge_y = sr.y + 5.0 * z;
    let mut push_right_pill = |txt: &str, mut st: PillStyle| {
        st.font_size = (sub_sz - 0.5).max(7.5);
        st.pad_x = 3.5;
        let w = measure_pill_width(txt, st, theme);
        if rx - w > sr.x + pad_l + 34.0 {
            rx -= w;
            draw_pill(dl, Rect::new(rx, badge_y, w, badge_h), txt, st, theme);
            rx -= 3.0;
        }
    };

    if is_unhydrated_sampler(node) {
        push_right_pill(
            "NO SAMPLE",
            PillStyle::badge(theme.starfield.no_sample_pill, theme),
        );
    } else if let Some(gb) = &node.group_badge {
        if matches!(node.endpoint, ClusterEndpoint::FoldedGroup(_)) {
            push_right_pill(gb, PillStyle::badge(theme.badges.pointer, theme));
        }
    }
    if node.muted {
        push_right_pill("M", PillStyle::badge(theme.badges.bypass, theme));
    } else if node.solo {
        push_right_pill(
            "S",
            PillStyle::solid_accent(theme.accent.warning_key, 0.2, theme),
        );
    }

    let top_h = (sr.h * 0.50).max(12.0);
    let title_w = (rx - (sr.x + pad_l) - 2.0).max(14.0);
    draw_mono_text(
        dl,
        Rect::new(sr.x + pad_l, sr.y + 3.0 * z, title_w, top_h),
        &node.title,
        title_sz,
        node.is_focused || node.is_illuminated,
        if node.muted {
            theme.text.muted
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        theme,
    );

    if sr.h >= 28.0 {
        let sub_y = sr.y + top_h + 1.0;
        let sub_h = (sr.bottom() - sub_y - 3.0).max(8.0);
        let summary = if zoom < LOW_ZOOM_THRESHOLD {
            node.kind_label.as_str()
        } else {
            node.summary_line.as_str()
        };
        draw_mono_text(
            dl,
            Rect::new(sr.x + pad_l, sub_y, (sr.w - pad_l - pad_r).max(14.0), sub_h),
            summary,
            sub_sz,
            false,
            if node.is_illuminated {
                dom_col
            } else {
                theme.text.secondary
            },
            TextAlign::Left,
            theme,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::prelude::FontFamily;
    use cadence_app::{App, MemoryHostIo};
    use std::sync::Arc;

    #[test]
    fn starfield_canvas_co_emits_sky_nodes_ports_and_wires_in_hit_map() {
        let io = Arc::new(MemoryHostIo::default());
        let app = App::with_host_io(io);
        let tel = cadence_app::view::AudioTelemetry::default();
        let view = app.workspace_view(&tel);
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        let ui = UiMetrics::for_family(dl.viewport, 1.0, FontFamily::JetBrainsMono);
        let ws = Rect::new(
            0.0,
            ui.top_chrome_h,
            1440.0,
            900.0 - ui.top_chrome_h - ui.bottom_chrome_h,
        );

        let xform = draw_starfield_canvas(&mut dl, ws, &view.starfield, &ui, &theme);
        assert_eq!(dl.clip_depth(), 1);
        assert!(!xform.node_rects.is_empty());

        // Hero node center must hit-test as HitTarget::Node(center_id).
        let [hx, hy] = xform.hero_screen_center;
        assert_eq!(
            dl.hit_test(hx, hy),
            Some(HitTarget::Node(view.starfield.center_id))
        );
        // Far corner of canvas hits EmptySky.
        assert_eq!(
            dl.hit_test(ws.x + 2.0, ws.y + 2.0),
            Some(HitTarget::EmptySky)
        );
    }
}
