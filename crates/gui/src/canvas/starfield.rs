//! Stationary Derived 4-Quadrant Causal Starfield Canvas (`StarfieldView`):
//! - Open obsidian night sky with subtle world-locked dots and floating region watermarks (zero column slabs)
//! - Depth-of-Field dimming: active Living Hero + 1-hop causal neighborhood glow at `1.0` alpha while
//!   distant unrelated nodes & cables recede calmly into the sky
//! - Commanding Living Hero faceplate (`~270 × 140 px` at `1.00×`) with soft radial ambient halo,
//!   real embedded mini faceplate graphic (Bode curve, stereo L/R bars, ADSR, scope, waveform, piano strip),
//!   double-rim amber focus reticle, and floating `↵ Lens · e Sculpt` capsule
//! - Generous rounded obsidian-glass resting cards (`radius: 9.5 px`) with inline micro-graphic sparks
//! - Smart Bezier cables (`CausalBezier`, vertical modulator stems, `WestMarginArc`, `ScoreRoadmap`,
//!   `CollapsedBroadcast` stubs) and co-emitted [`HitMap`] targets (`EmptySky`, `Wire`, `Node`, `Port`)

use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::bezier_wire::eval_cubic_bezier;
use crate::widgets::primitives::{draw_mono_text, draw_pill_ui, measure_pill_width_ui, PillStyle};
use cadence_app::view::prelude::{
    CausalRank, ClusterEndpoint, LensKind, PortCoercion, SignalKind, WireRouteKind,
};
use cadence_app::view::{
    param_value_carries_label, StarfieldNodeView, StarfieldView, StarfieldWireView,
};
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};

/// Minimum continuous zoom clamped during projection.
const STARFIELD_ZOOM_MIN: f32 = 0.35;
/// Maximum continuous zoom clamped during projection.
const STARFIELD_ZOOM_MAX: f32 = 2.20;
/// World-space pitch between subtle Starfield backdrop grid dots.
const DOT_GRID_WORLD_STEP_PX: f32 = 56.0;
/// Minimum screen-space dot pitch before doubling world stride (avoids aliasing at Fit zoom).
const DOT_GRID_MIN_SCREEN_STEP_PX: f32 = 26.0;
/// Subtle backdrop dot diameter in logical pixels.
const DOT_SIZE_PX: f32 = 1.4;
/// Number of faint deterministic ambient sky starlight specks.
const AMBIENT_STAR_COUNT: usize = 42;
/// Number of polyline samples along each cubic Bezier Starfield cable.
const WIRE_BEZIER_STEPS: usize = 24;
/// Half-width hit tolerance (`<= 9 px`) for clickable Bezier wires.
pub const WIRE_HIT_HALF_TOL_PX: f32 = 9.0;
/// Dash cadence for modulation (`SignalKind::Control`) and `"z-1"` feedback wires.
const DASH_LEN_PX: f32 = 6.0;
const DASH_GAP_PX: f32 = 5.0;
/// Staggered parallel wire bow offset (logical px).
const PARALLEL_WIRE_BOW_PX: f32 = 18.0;
/// Maximum self-loop arc expansion per stacked loop (logical px).
const SELF_LOOP_STEP_PX: f32 = 12.0;
/// Endpoint stub length for collapsed large-graph broadcast wires.
const COLLAPSED_STUB_LEN_PX: f32 = 18.0;
/// Port socket diameter at `1.0x` zoom.
const PORT_DOT_DIAMETER_PX: f32 = 7.0;
/// Clickable port hit radius in logical pixels.
const PORT_HIT_RADIUS_PX: f32 = 10.0;
/// Arrowhead chevron size along destination ports.
const ARROW_HEAD_LEN_PX: f32 = 6.5;
const ARROW_HEAD_HALF_W_PX: f32 = 3.4;
/// Zoom threshold below which resting cards switch to ultra-clean single-line labels.
const LOW_ZOOM_THRESHOLD: f32 = 0.56;
/// Zoom threshold above which inline micro-graphic sparks render on resting cards.
const MICRO_SPARK_MIN_ZOOM: f32 = 0.66;
/// Minimum screen height to render the Hero's embedded graphic viewport.
const HERO_GRAPHIC_MIN_H_PX: f32 = 68.0;
/// Resting card corner radius at `1.0x` zoom.
const RESTING_CARD_RADIUS_PX: f32 = 9.5;
/// Living Hero card corner radius at `1.0x` zoom.
const HERO_CARD_RADIUS_PX: f32 = 11.5;
/// Depth-of-Field resting alpha for distant non-1-hop nodes in dark themes.
const DOF_DISTANT_NODE_ALPHA_DARK: f32 = 0.36;
/// Depth-of-Field resting alpha for distant non-1-hop nodes in light themes.
const DOF_DISTANT_NODE_ALPHA_LIGHT: f32 = 0.52;
/// Depth-of-Field resting alpha for distant non-1-hop wires in dark themes.
const DOF_DISTANT_WIRE_ALPHA_DARK: f32 = 0.24;
/// Depth-of-Field resting alpha for distant non-1-hop wires in light themes.
const DOF_DISTANT_WIRE_ALPHA_LIGHT: f32 = 0.34;
/// Alpha for 1-hop causal neighbors of the Hero.
const DOF_ONE_HOP_ALPHA: f32 = 0.96;
/// Alpha for Hero-connected or focused wires.
const DOF_ACTIVE_WIRE_ALPHA: f32 = 0.92;
/// Tolerance treating an uninitialized `(0, 0)` camera pan as auto-centered.
const DEFAULT_PAN_EPS: f32 = 1e-4;
/// Zoom threshold above which an uninitialized pan auto-centers on the Hero instead of bounds.
const AUTO_CENTER_HERO_MIN_ZOOM: f32 = 0.85;
/// Single-quad analytical radial ambient glow skirt around the Living Hero (logical px at `1.0x`).
const HERO_AMBIENT_HALO_EXPAND_PX: f32 = 76.0;
/// Inner soft transition distance hidden inside the Hero card perimeter for `C²` smooth glow skirt.
const HERO_AMBIENT_HALO_INNER_SOFT_PX: f32 = 42.0;
/// Zoom threshold below which the Living Hero card/halo/action-pill gently compact for dense columns.
const HERO_LOW_ZOOM_THRESHOLD: f32 = 0.78;
/// Reference zoom divisor for smooth low-zoom Hero compaction (`(cam_zoom / 0.85).clamp(0.68, 1.0)`).
const HERO_LOW_ZOOM_REF: f32 = 0.85;
/// Floor compaction factor at `0 Fit` zoom so Hero never overlaps neighbors in dense columns.
const HERO_LOW_ZOOM_MIN_FACTOR: f32 = 0.68;
/// Foreground active wire soft under-glow extra stroke width (logical px).
const WIRE_UNDERGLOW_EXTRA_W_PX: f32 = 4.5;
/// World-space vertical clearance above a region's top card for its floating sky watermark.
const REGION_WATERMARK_OFFSET_Y_PX: f32 = 22.0;

#[inline]
fn hero_zoom_factor(zoom: f32) -> f32 {
    if zoom < HERO_LOW_ZOOM_THRESHOLD {
        (zoom / HERO_LOW_ZOOM_REF).clamp(HERO_LOW_ZOOM_MIN_FACTOR, 1.0)
    } else {
        1.0
    }
}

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
    hero_endpoint: Option<ClusterEndpoint>,
    hero_compact_factor: f32,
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
        let hero_center = starfield
            .nodes
            .iter()
            .find(|n| n.is_hero)
            .map(|n| [n.rect.x + n.rect.w * 0.5, n.rect.y + n.rect.h * 0.5]);
        let uninitialized_pan =
            starfield.pan_x.abs() < DEFAULT_PAN_EPS && starfield.pan_y.abs() < DEFAULT_PAN_EPS;

        let (pan_x, pan_y) = if uninitialized_pan && starfield.bounds.width() > 1.0 {
            if zoom >= AUTO_CENTER_HERO_MIN_ZOOM {
                if let Some([hx, hy]) = hero_center {
                    (hx, hy)
                } else {
                    (bounds_center[0], bounds_center[1])
                }
            } else {
                (bounds_center[0], bounds_center[1])
            }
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

        let hero_compact_factor = hero_zoom_factor(zoom);
        let mut xform = Self {
            canvas_rect,
            zoom,
            pan_x,
            pan_y,
            node_rects: HashMap::with_capacity(starfield.nodes.len()),
            hero_screen_center: canvas_rect.center(),
            focus_screen_center: canvas_rect.center(),
            hero_endpoint: None,
            hero_compact_factor,
        };

        for node in &starfield.nodes {
            let raw_sr = xform.world_rect_to_screen(Rect::new(
                node.rect.x,
                node.rect.y,
                node.rect.w,
                node.rect.h,
            ));
            let sr = if node.is_hero && hero_compact_factor < 1.0 {
                let [cx, cy] = raw_sr.center();
                let w = raw_sr.w * hero_compact_factor;
                let h = raw_sr.h * hero_compact_factor;
                Rect::new(cx - w * 0.5, cy - h * 0.5, w, h)
            } else {
                raw_sr
            };
            xform.node_rects.insert(node.endpoint, sr);
            if node.is_hero {
                xform.hero_endpoint = Some(node.endpoint);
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

/// Derived Depth-of-Field causal neighborhood around the active Living Hero.
struct DofContext {
    hero_ep: Option<ClusterEndpoint>,
    one_hop: HashMap<ClusterEndpoint, &'static str>,
    has_ribbon_hover: bool,
    is_light: bool,
}

impl DofContext {
    fn build(starfield: &StarfieldView, theme: &Theme) -> Self {
        let hero_node = starfield.nodes.iter().find(|n| n.is_hero);
        let hero_ep = hero_node.map(|n| n.endpoint);
        let mut one_hop: HashMap<ClusterEndpoint, &'static str> = HashMap::new();

        if let (Some(hep), Some(hn)) = (hero_ep, hero_node) {
            let hcx = hn.rect.x + hn.rect.w * 0.5;
            let hcy = hn.rect.y + hn.rect.h * 0.5;
            let mut peer_eps: HashSet<ClusterEndpoint> = HashSet::new();
            for w in &starfield.wires {
                if w.from == hep && w.to != hep {
                    peer_eps.insert(w.to);
                } else if w.to == hep && w.from != hep {
                    peer_eps.insert(w.from);
                }
            }
            for node in &starfield.nodes {
                if peer_eps.contains(&node.endpoint) {
                    let dx = (node.rect.x + node.rect.w * 0.5) - hcx;
                    let dy = (node.rect.y + node.rect.h * 0.5) - hcy;
                    let badge = if dx.abs() >= dy.abs() {
                        if dx < 0.0 {
                            "W ←"
                        } else {
                            "→ E"
                        }
                    } else if dy < 0.0 {
                        "↑ N"
                    } else {
                        "↓ S"
                    };
                    one_hop.insert(node.endpoint, badge);
                }
            }
        }

        let has_ribbon_hover = starfield.nodes.iter().any(|n| n.is_illuminated);
        let is_light = theme.surface.canvas.luma() > 0.5;
        Self {
            hero_ep,
            one_hop,
            has_ribbon_hover,
            is_light,
        }
    }

    #[inline]
    fn node_alpha(&self, node: &StarfieldNodeView) -> f32 {
        if node.is_hero || node.is_focused {
            return 1.0;
        }
        if self.has_ribbon_hover && node.is_illuminated {
            return DOF_ONE_HOP_ALPHA;
        }
        if self.one_hop.contains_key(&node.endpoint) {
            return DOF_ONE_HOP_ALPHA;
        }
        let distant = if self.is_light {
            DOF_DISTANT_NODE_ALPHA_LIGHT
        } else {
            DOF_DISTANT_NODE_ALPHA_DARK
        };
        if node.is_active_context {
            (distant + 0.08).min(0.65)
        } else {
            distant
        }
    }

    #[inline]
    fn is_wire_foreground(&self, wire: &StarfieldWireView) -> bool {
        wire.is_focused
            || wire.is_illuminated
            || self
                .hero_ep
                .is_some_and(|hep| wire.from == hep || wire.to == hep)
    }

    #[inline]
    fn wire_alpha(&self, wire: &StarfieldWireView) -> f32 {
        if wire.muted {
            return 0.20;
        }
        if self.is_wire_foreground(wire) {
            DOF_ACTIVE_WIRE_ALPHA
        } else if self.is_light {
            DOF_DISTANT_WIRE_ALPHA_LIGHT
        } else {
            DOF_DISTANT_WIRE_ALPHA_DARK
        }
    }
}

/// Render the Causal Starfield `Base` layer (open obsidian sky, floating region watermarks,
/// depth-of-field Bezier cables, resting glass cards, and commanding Living Hero faceplate),
/// returning [`StarfieldTransform`].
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

    let dof = DofContext::build(starfield, theme);

    dl.with_clip(canvas_rect, |dl| {
        // 1. Empty sky hit target + open obsidian night sky + floating astronomical watermarks.
        dl.push_hit(HitTarget::EmptySky, HitShape::Rect(canvas_rect));
        draw_starfield_backdrop(dl, canvas_rect, starfield, &xform, ui, theme, dof.is_light);

        // 2. Soft single-quad analytical radial ambient glow halo behind the Living Hero.
        if let Some(hero) = starfield.nodes.iter().find(|n| n.is_hero) {
            if let Some(hr) = xform.screen_rect_for(hero.endpoint) {
                draw_hero_ambient_halo(
                    dl,
                    hr,
                    theme.domain_color(hero.domain),
                    xform.zoom,
                    dof.is_light,
                );
            }
        }

        // 3. Smart Bezier cables in two depth passes: calm distant wires first, foreground Hero/1-hop wires on top.
        draw_starfield_wires(dl, starfield, &xform, &dof, ui, theme);

        // 4. Node cards in painter's order: distant siblings -> 1-hop neighbors -> roaming focus -> Living Hero.
        for node in &starfield.nodes {
            if !node.is_hero && !node.is_focused && !dof.one_hop.contains_key(&node.endpoint) {
                draw_starfield_node(dl, node, &xform, &dof, ui, theme);
            }
        }
        for node in &starfield.nodes {
            if !node.is_hero && !node.is_focused && dof.one_hop.contains_key(&node.endpoint) {
                draw_starfield_node(dl, node, &xform, &dof, ui, theme);
            }
        }
        for node in &starfield.nodes {
            if node.is_focused && !node.is_hero {
                draw_starfield_node(dl, node, &xform, &dof, ui, theme);
            }
        }
        for node in &starfield.nodes {
            if node.is_hero {
                draw_starfield_node(dl, node, &xform, &dof, ui, theme);
            }
        }
    });

    xform
}

/// Render floating Starfield badges in `BaseFloat` (floating `↵ Lens · e Sculpt` reticle tag above
/// focused card, crisp foreground wire modifier pills, `f` Flash pills, and broadcast counter).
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
    let dof = DofContext::build(starfield, theme);

    dl.with_clip(canvas_rect, |dl| {
        // 1. Wire summary / coercion pills strictly on foreground Hero/focused/self-loop/Score wires.
        let mut placed_pills: Vec<Rect> = Vec::new();
        for (idx, wire) in starfield.wires.iter().enumerate() {
            if wire.collapsed {
                continue;
            }
            let is_score = wire.route_kind == WireRouteKind::ScoreRoadmap;
            let show_label = dof.is_wire_foreground(wire) || wire.from == wire.to || is_score;
            if !show_label {
                continue;
            }
            let Some(label) = wire_pill_label(wire) else {
                continue;
            };
            let geom = resolve_wire_screen_geom(starfield, idx, xform);
            let mut st = if wire.from == wire.to || dof.is_wire_foreground(wire) {
                PillStyle::badge(theme.domain_color(wire.domain), theme)
            } else {
                PillStyle::subtle(theme)
            };
            st.font_size = (ui.font.micro * xform.zoom.clamp(0.82, 1.02)).clamp(8.5, 10.5);
            st.pad_x = 5.5;
            st.radius = 7.5;
            st.fill = theme.starfield.card_fill;
            let pw = measure_pill_width_ui(&label, st, ui);
            let ph = (st.font_size + 6.0).clamp(15.0, 18.5);
            let mut pr = Rect::new(
                geom.midpoint[0] - pw * 0.5,
                geom.midpoint[1] - ph * 0.5,
                pw,
                ph,
            );
            for _ in 0..4 {
                if placed_pills.iter().any(|p| rects_intersect(*p, pr)) {
                    pr.y += ph + 3.0;
                } else {
                    break;
                }
            }
            let hits_node = xform.node_rects.values().any(|nr| rects_intersect(*nr, pr));
            if !hits_node && rects_intersect(canvas_rect, pr) {
                draw_pill_ui(dl, pr, &label, st, ui);
                placed_pills.push(pr);
            }
        }

        // 2. Floating Action Tag (`↵ Lens · e Sculpt` / `↵ Activate · e Sculpt`) centered above focused card.
        if let Some(foc) = starfield.nodes.iter().find(|n| n.is_focused) {
            if let Some(fr) = xform.screen_rect_for(foc.endpoint) {
                draw_floating_focus_action_tag(dl, canvas_rect, foc, fr, xform, ui, theme);
            }
        }

        // 3. Inline `f` Flash 1/2-char lowercase pills stamped cleanly on card top-right edges.
        if starfield.flash_active {
            let prefix = starfield.flash_prefix;
            for node in &starfield.nodes {
                let Some(tag) = node.flash_tag.as_deref() else {
                    continue;
                };
                if let Some(ch) = prefix {
                    if !tag.starts_with(ch) {
                        continue;
                    }
                }
                let Some(nr) = xform.screen_rect_for(node.endpoint) else {
                    continue;
                };
                if !rects_intersect(canvas_rect, nr) {
                    continue;
                }
                let mut pill_style = PillStyle::solid_accent(theme.accent.edit, 0.0, theme);
                pill_style.font_size = ui.font.small.clamp(10.0, 12.5);
                pill_style.pad_x = 5.5;
                pill_style.radius = 6.0;
                pill_style.fill = theme.accent.edit;
                pill_style.text_color = theme.text.inverted;
                pill_style.border = theme.starfield.sky_void;
                pill_style.emissive = 0.0;
                let pw = measure_pill_width_ui(tag, pill_style, ui).max(20.0);
                let ph = (pill_style.font_size + 6.0).clamp(17.0, 22.0);
                let pr = Rect::new(
                    (nr.right() - pw + 4.0)
                        .clamp(canvas_rect.x + 4.0, canvas_rect.right() - pw - 4.0),
                    (nr.y - ph * 0.40).clamp(canvas_rect.y + 4.0, canvas_rect.bottom() - ph - 4.0),
                    pw,
                    ph,
                );
                draw_pill_ui(dl, pr, tag, pill_style, ui);
            }
        }

        // 4. Broadcast wire collapse indicator badge on large graphs (`> 64` nodes).
        if starfield.broadcast_collapsed_count > 0 {
            let label = format!(
                "{} distant wires collapsed (hover/focus to reveal)",
                starfield.broadcast_collapsed_count
            );
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.micro;
            st.radius = 9.0;
            st.fill = theme.starfield.card_fill;
            let pw = measure_pill_width_ui(&label, st, ui);
            let ph = (ui.font.micro + 8.0).clamp(18.0, 22.0);
            let pr = Rect::new(
                canvas_rect.center()[0] - pw * 0.5,
                canvas_rect.bottom() - ph - ui.pad_sm,
                pw,
                ph,
            );
            draw_pill_ui(dl, pr, &label, st, ui);
        }
    });
}

fn draw_floating_focus_action_tag(
    dl: &mut DisplayList,
    canvas_rect: Rect,
    node: &StarfieldNodeView,
    fr: Rect,
    xform: &StarfieldTransform,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let tag_txt = if node.is_hero {
        if node.rank == CausalRank::Score {
            "↵ Conduct · e Sculpt"
        } else {
            "↵ Lens · e Sculpt"
        }
    } else {
        "↵ Activate · e Sculpt"
    };
    let hf = xform.hero_compact_factor;
    let mut st = PillStyle::subtle(theme);
    st.font_size = (ui.font.micro * hf).clamp(7.4, 10.5);
    st.pad_x = (8.0 * hf).max(5.0);
    st.radius = (9.0 * hf).max(6.5);
    st.fill = theme.starfield.action_tag_fill;
    st.border = theme.accent.edit.with_alpha(0.88);
    st.text_color = if theme.surface.canvas.luma() > 0.5 {
        theme.accent.edit
    } else {
        theme.accent.warning_key
    };
    st.bold = true;
    let pw = measure_pill_width_ui(tag_txt, st, ui);
    let ph = (st.font_size + 7.0 * hf).clamp(13.0, 20.0);
    let gap_y = (8.5 * hf).max(3.5);
    let tx =
        (fr.center()[0] - pw * 0.5).clamp(canvas_rect.x + 12.0, canvas_rect.right() - pw - 12.0);
    let above_y = fr.y - ph - gap_y;
    let below_y = (fr.bottom() + gap_y).min(canvas_rect.bottom() - ph - 8.0);
    let hits_neighbor = |cand: Rect| {
        xform
            .node_rects
            .iter()
            .any(|(&ep, &nr)| ep != node.endpoint && rects_intersect(nr, cand))
    };
    let above_rect = Rect::new(tx, above_y, pw, ph);
    let below_rect = Rect::new(tx, below_y, pw, ph);
    let chosen = if above_y >= canvas_rect.y + 42.0 && !hits_neighbor(above_rect) {
        above_rect
    } else if !hits_neighbor(below_rect) {
        below_rect
    } else if above_y >= canvas_rect.y + 42.0 {
        Rect::new(tx, fr.y - ph - 2.5, pw, ph)
    } else {
        below_rect
    };
    draw_pill_ui(dl, chosen, tag_txt, st, ui);
}

fn draw_hero_ambient_halo(
    dl: &mut DisplayList,
    hr: Rect,
    accent: Color,
    zoom: f32,
    is_light: bool,
) {
    let hf = hero_zoom_factor(zoom);
    let scale = zoom.clamp(0.55, 1.35) * hf;
    let expand = HERO_AMBIENT_HALO_EXPAND_PX * scale;
    let halo_rect = hr.expand(expand);
    let min_half = (halo_rect.w.min(halo_rect.h) * 0.5).max(2.0);
    let inner_soft = (HERO_AMBIENT_HALO_INNER_SOFT_PX * scale).min(hr.h * 0.44);
    let falloff_r = (expand + inner_soft).min(min_half * 0.95);
    let alpha = if is_light { 0.22 } else { 0.30 };
    let emissive = if is_light { 0.06 } else { 0.24 };
    dl.quad(
        halo_rect,
        QuadStyle::radial_glow(accent.with_alpha(alpha), falloff_r, emissive),
    );
}

fn draw_starfield_backdrop(
    dl: &mut DisplayList,
    canvas_rect: Rect,
    starfield: &StarfieldView,
    xform: &StarfieldTransform,
    ui: &UiMetrics,
    theme: &Theme,
    is_light: bool,
) {
    // 1. 2-stop deep open obsidian night sky (or airy studio daylight sky) + soft radial nebula vignette.
    dl.quad(
        canvas_rect,
        QuadStyle::gradient(theme.starfield.sky_void, theme.starfield.sky_horizon),
    );
    let vig_rect = Rect::new(
        canvas_rect.x + canvas_rect.w * 0.04,
        canvas_rect.y + canvas_rect.h * 0.03,
        canvas_rect.w * 0.92,
        canvas_rect.h * 0.94,
    );
    let vig_r = vig_rect.w.min(vig_rect.h) * 0.5;
    dl.quad(
        vig_rect,
        QuadStyle::radial_glow(theme.starfield.sky_vignette, vig_r, 0.0),
    );
    if let Some(hero) = starfield.nodes.iter().find(|n| n.is_hero) {
        let [hcx, hcy] = xform.hero_screen_center;
        let neb_r = 250.0 * xform.zoom.clamp(0.65, 1.15);
        let neb_col =
            theme
                .domain_color(hero.domain)
                .with_alpha(if is_light { 0.035 } else { 0.065 });
        dl.quad(
            Rect::new(hcx - neb_r, hcy - neb_r * 0.78, neb_r * 2.0, neb_r * 1.56),
            QuadStyle::radial_glow(neb_col, neb_r * 0.78, 0.0),
        );
    }

    // 2. Subtle deterministic world-locked dot lattice.
    let mut world_step = DOT_GRID_WORLD_STEP_PX;
    while world_step * xform.zoom < DOT_GRID_MIN_SCREEN_STEP_PX {
        world_step *= 2.0;
    }
    let [cx, cy] = canvas_rect.center();
    let min_wx = xform.pan_x - (cx - canvas_rect.x) / xform.zoom;
    let max_wx = xform.pan_x + (canvas_rect.right() - cx) / xform.zoom;
    let min_wy = xform.pan_y - (cy - canvas_rect.y) / xform.zoom;
    let max_wy = xform.pan_y + (canvas_rect.bottom() - cy) / xform.zoom;

    let start_ix = (min_wx / world_step).floor() as i32;
    let end_ix = (max_wx / world_step).ceil() as i32;
    let start_iy = (min_wy / world_step).floor() as i32;
    let end_iy = (max_wy / world_step).ceil() as i32;

    let dot_col = theme.starfield.backdrop_dot;
    let half_dot = DOT_SIZE_PX * 0.5;
    if (end_ix - start_ix) * (end_iy - start_iy) <= 3_000 {
        for iy in start_iy..=end_iy {
            let wy = (iy as f32) * world_step;
            for ix in start_ix..=end_ix {
                let wx = (ix as f32) * world_step;
                let [sx, sy] = xform.world_to_screen([wx, wy]);
                if sx >= canvas_rect.x
                    && sx <= canvas_rect.right()
                    && sy >= canvas_rect.y
                    && sy <= canvas_rect.bottom()
                {
                    dl.quad(
                        Rect::new(sx - half_dot, sy - half_dot, DOT_SIZE_PX, DOT_SIZE_PX),
                        QuadStyle::solid(dot_col).with_radius(half_dot),
                    );
                }
            }
        }
    }

    // 3. Faint astronomical ambient starlight specks in dark themes (screen-space, zero distraction).
    if !is_light {
        for i in 0..AMBIENT_STAR_COUNT {
            let h1 = (((i as u32).wrapping_mul(2_654_435_761)) >> 16) as f32 / 65535.0;
            let h2 =
                (((i as u32).wrapping_mul(2_246_822_519).wrapping_add(17)) >> 16) as f32 / 65535.0;
            let sx = canvas_rect.x + h1 * canvas_rect.w;
            let sy = canvas_rect.y + h2 * canvas_rect.h;
            let sz = if i % 5 == 0 { 2.0 } else { 1.3 };
            let alpha = if i % 5 == 0 { 0.22 } else { 0.11 };
            dl.quad(
                Rect::new(sx, sy, sz, sz),
                QuadStyle::solid(theme.text.secondary.with_alpha(alpha)).with_radius(sz * 0.5),
            );
        }
    }

    // 4. Whisper-faint floating world-space region watermarks (ZERO boxes or column walls!).
    draw_floating_region_watermarks(dl, canvas_rect, starfield, xform, ui, theme);
}

fn draw_floating_region_watermarks(
    dl: &mut DisplayList,
    canvas_rect: Rect,
    starfield: &StarfieldView,
    xform: &StarfieldTransform,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let wm_font = (ui.font.micro * xform.zoom.clamp(0.80, 1.05)).clamp(8.5, 10.5);
    let mut drawn_rects: Vec<Rect> = Vec::new();
    let mut emit_watermark = |wx: f32, wy: f32, label: &str, col: Color| {
        let [sx, sy] = xform.world_to_screen([wx, wy]);
        let w = (ui.text_width(label, wm_font) + 8.0).ceil();
        let h = wm_font + 4.0;
        let r = Rect::new(sx, sy - h, w, h);
        if !rects_intersect(canvas_rect, r)
            || drawn_rects.iter().any(|p| rects_intersect(*p, r))
            || xform.node_rects.values().any(|nr| rects_intersect(*nr, r))
        {
            return;
        }
        draw_mono_text(dl, r, label, wm_font, true, col, TextAlign::Left, theme);
        drawn_rects.push(r);
    };

    // Derive Rig Group watermarks cleanly from actual `group_badge` metadata on voice cards!
    let mut group_anchors: HashMap<String, (f32, f32, SignalKind)> = HashMap::new();
    for node in &starfield.nodes {
        let Some(raw) = node.group_badge.as_deref() else {
            continue;
        };
        let clean = raw.trim_start_matches('⊞').trim();
        if clean.is_empty() || clean == "GRP" {
            continue;
        }
        let key = clean.to_ascii_uppercase();
        group_anchors
            .entry(key)
            .and_modify(|(min_x, min_y, _)| {
                if node.rect.y < *min_y {
                    *min_y = node.rect.y;
                }
                if node.rect.x < *min_x && node.rank == CausalRank::Voices {
                    *min_x = node.rect.x;
                }
            })
            .or_insert((node.rect.x, node.rect.y, node.domain));
    }
    let mut sorted_groups: Vec<(String, f32, f32, SignalKind)> = group_anchors
        .into_iter()
        .map(|(k, (x, y, d))| (k, x, y, d))
        .collect();
    sorted_groups.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
    for (label, wx, wy, dom) in sorted_groups {
        let col = theme.domain_color(dom).with_alpha(0.32);
        emit_watermark(wx + 4.0, wy - REGION_WATERMARK_OFFSET_Y_PX, &label, col);
    }

    // Subtle Material, Buses & Master, and Score horizon watermarks (pure text, zero slabs).
    for (rank, title) in [
        (CausalRank::Material, "◆ MATERIAL"),
        (CausalRank::Buses, "MIX & RETURNS"),
        (CausalRank::Score, "§ SCORE ROADMAP"),
    ] {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        for node in starfield.nodes.iter().filter(|n| n.rank == rank) {
            min_x = min_x.min(node.rect.x);
            min_y = min_y.min(node.rect.y);
        }
        if min_x.is_finite() && min_y.is_finite() {
            let col = theme.starfield.rank_header_text.with_alpha(0.45);
            emit_watermark(
                min_x + 4.0,
                min_y - REGION_WATERMARK_OFFSET_Y_PX,
                title,
                col,
            );
        }
    }
}

struct WireScreenGeom {
    p0: [f32; 2],
    c1: [f32; 2],
    c2: [f32; 2],
    p3: [f32; 2],
    midpoint: [f32; 2],
}

fn resolve_wire_screen_geom(
    starfield: &StarfieldView,
    wire_idx: usize,
    xform: &StarfieldTransform,
) -> WireScreenGeom {
    let wire = &starfield.wires[wire_idx];
    let mut p0 = xform.world_to_screen(wire.p0);
    let mut c1 = xform.world_to_screen(wire.ctrl1);
    let mut c2 = xform.world_to_screen(wire.ctrl2);
    let mut p3 = xform.world_to_screen(wire.p3);

    // Keep wire sockets flush on the Hero card perimeter when compacted at low Fit zoom.
    if xform.hero_compact_factor < 1.0 {
        let hf = xform.hero_compact_factor;
        let [hcx, hcy] = xform.hero_screen_center;
        if Some(wire.from) == xform.hero_endpoint {
            p0 = [hcx + (p0[0] - hcx) * hf, hcy + (p0[1] - hcy) * hf];
        }
        if Some(wire.to) == xform.hero_endpoint {
            p3 = [hcx + (p3[0] - hcx) * hf, hcy + (p3[1] - hcy) * hf];
        }
    }

    // Separate parallel wires between the same endpoint pair cleanly without hiding either cable.
    let mut peer_index = 0_usize;
    let mut peer_total = 0_usize;
    for (i, other) in starfield.wires.iter().enumerate() {
        if other.from == wire.from && other.to == wire.to && !other.collapsed {
            if i == wire_idx {
                peer_index = peer_total;
            }
            peer_total += 1;
        }
    }
    if peer_total > 1 {
        let offset = (peer_index as f32 - (peer_total as f32 - 1.0) * 0.5)
            * PARALLEL_WIRE_BOW_PX
            * xform.zoom.clamp(0.6, 1.2);
        if wire.from == wire.to {
            c1[1] += offset.abs() + (peer_index as f32) * SELF_LOOP_STEP_PX * xform.zoom;
            c2[1] += offset.abs() + (peer_index as f32) * SELF_LOOP_STEP_PX * xform.zoom;
        } else {
            p0[1] += offset * 0.35;
            p3[1] += offset * 0.35;
            c1[1] += offset;
            c2[1] += offset;
        }
    }

    let midpoint = eval_cubic_bezier(p0, c1, c2, p3, 0.5);
    WireScreenGeom {
        p0,
        c1,
        c2,
        p3,
        midpoint,
    }
}

fn draw_starfield_wires(
    dl: &mut DisplayList,
    starfield: &StarfieldView,
    xform: &StarfieldTransform,
    dof: &DofContext,
    ui: &UiMetrics,
    theme: &Theme,
) {
    // Pass 1: Distant background cables; Pass 2: Hero / 1-hop / focused / illuminated cables on top.
    for foreground_pass in [false, true] {
        for (idx, wire) in starfield.wires.iter().enumerate() {
            let is_fg = dof.is_wire_foreground(wire);
            if is_fg != foreground_pass {
                continue;
            }
            let base_col = theme.domain_color(wire.domain);
            let alpha = dof.wire_alpha(wire);
            let col = if wire.muted {
                theme.starfield.wire_dim.with_alpha(alpha)
            } else {
                base_col.with_alpha(alpha)
            };

            if wire.collapsed {
                draw_collapsed_broadcast_wire(dl, wire, xform, col, ui, theme);
                continue;
            }

            let geom = resolve_wire_screen_geom(starfield, idx, xform);
            let is_dashed = matches!(wire.domain, SignalKind::Control)
                || wire.muted
                || matches!(wire.coercion, Some(PortCoercion::AudioToModulation));
            let base_w = if is_fg {
                (2.1 * xform.zoom.clamp(0.75, 1.25)).clamp(1.6, 2.8)
            } else {
                (1.3 * xform.zoom.clamp(0.75, 1.15)).clamp(1.0, 1.6)
            };
            let emissive = if is_fg && !wire.muted {
                0.28 + wire.pulse.clamp(0.0, 1.0) * 0.38
            } else {
                0.0
            };

            // Sample cubic Bezier polyline cleanly.
            let mut pts = Vec::with_capacity(WIRE_BEZIER_STEPS + 1);
            for step in 0..=WIRE_BEZIER_STEPS {
                let t = step as f32 / WIRE_BEZIER_STEPS as f32;
                pts.push(eval_cubic_bezier(geom.p0, geom.c1, geom.c2, geom.p3, t));
            }

            if is_fg && !wire.muted {
                let under_alpha = if dof.is_light { 0.10 } else { 0.16 };
                let under_emissive = if dof.is_light { 0.0 } else { 0.22 };
                dl.stroke_pts(
                    &pts,
                    base_w + WIRE_UNDERGLOW_EXTRA_W_PX,
                    base_col.with_alpha(under_alpha),
                    under_emissive,
                );
            }
            if is_dashed {
                draw_dashed_polyline(dl, &pts, base_w, col, emissive);
            } else {
                dl.stroke_pts(&pts, base_w, col, emissive);
            }

            // Crisp destination directional chevron on foreground wires (or Score roadmap).
            if is_fg || wire.route_kind == WireRouteKind::ScoreRoadmap {
                let prev = pts[pts.len().saturating_sub(2)];
                draw_wire_arrowhead(dl, prev, geom.p3, col, xform.zoom.clamp(0.65, 1.2));
            }

            // Dual staggered glowing signal particles along active foreground Event, Score, Control,
            // and Audio wires whenever transport is playing (not gated solely on high audio peak!).
            if starfield.transport_active && !wire.muted && is_fg {
                let base_phase = (starfield.beat_phase + (idx as f32 * 0.17)).fract();
                let pulse_boost = wire.pulse.clamp(0.0, 1.0);
                for offset in [0.0_f32, 0.5_f32] {
                    let t = (base_phase + offset).fract();
                    let pos = eval_cubic_bezier(geom.p0, geom.c1, geom.c2, geom.p3, t);
                    let size_mul = if offset > 0.0 { 0.86 } else { 1.0 };
                    let core_r =
                        (2.4 + pulse_boost * 1.5) * xform.zoom.clamp(0.70, 1.20) * size_mul;
                    let halo_r = core_r * 2.6;
                    dl.quad(
                        Rect::new(pos[0] - halo_r, pos[1] - halo_r, halo_r * 2.0, halo_r * 2.0),
                        QuadStyle::radial_glow(
                            base_col.with_alpha(if dof.is_light { 0.26 } else { 0.40 }),
                            halo_r,
                            if dof.is_light { 0.08 } else { 0.42 },
                        ),
                    );
                    dl.quad(
                        Rect::new(pos[0] - core_r, pos[1] - core_r, core_r * 2.0, core_r * 2.0),
                        QuadStyle::solid(base_col.brighten(if dof.is_light { 0.12 } else { 0.34 }))
                            .with_radius(core_r)
                            .with_emissive(if dof.is_light { 0.16 } else { 0.72 }),
                    );
                }
            }

            // Co-emit cubic Bezier hit curve split cleanly into two quadratic halves (`<= 9 px` tol).
            let wire_id_raw = wire.wire_id.get();
            let q1_ctrl = [
                (geom.p0[0] + geom.c1[0]) * 0.5,
                (geom.p0[1] + geom.c1[1]) * 0.5,
            ];
            let q2_ctrl = [
                (geom.c2[0] + geom.p3[0]) * 0.5,
                (geom.c2[1] + geom.p3[1]) * 0.5,
            ];
            dl.push_hit(
                HitTarget::Wire(wire_id_raw),
                HitShape::QuadBezier {
                    p0: geom.p0,
                    p1: q1_ctrl,
                    p2: geom.midpoint,
                    half_tol: WIRE_HIT_HALF_TOL_PX,
                },
            );
            dl.push_hit(
                HitTarget::Wire(wire_id_raw),
                HitShape::QuadBezier {
                    p0: geom.midpoint,
                    p1: q2_ctrl,
                    p2: geom.p3,
                    half_tol: WIRE_HIT_HALF_TOL_PX,
                },
            );
        }
    }
}

fn draw_collapsed_broadcast_wire(
    dl: &mut DisplayList,
    wire: &StarfieldWireView,
    xform: &StarfieldTransform,
    col: Color,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let p0 = xform.world_to_screen(wire.p0);
    let p3 = xform.world_to_screen(wire.p3);
    let stub = COLLAPSED_STUB_LEN_PX * xform.zoom.clamp(0.6, 1.1);
    let stub_out = [p0[0] + stub, p0[1]];
    let stub_in = [p3[0] - stub, p3[1]];

    dl.stroke_pts(&[p0, stub_out], 1.5, col.with_alpha(0.55), 0.0);
    dl.stroke_pts(&[stub_in, p3], 1.5, col.with_alpha(0.55), 0.0);

    let badge_r = 4.2 * xform.zoom.clamp(0.7, 1.1);
    for pt in [stub_out, stub_in] {
        dl.quad(
            Rect::new(
                pt[0] - badge_r,
                pt[1] - badge_r,
                badge_r * 2.0,
                badge_r * 2.0,
            ),
            QuadStyle::solid(theme.starfield.card_fill)
                .with_radius(badge_r)
                .with_border(col.with_alpha(0.75), 1.2),
        );
    }

    let wire_id_raw = wire.wire_id.get();
    dl.push_hit(
        HitTarget::Wire(wire_id_raw),
        HitShape::Circle {
            center: stub_out,
            radius: PORT_HIT_RADIUS_PX,
        },
    );
    dl.push_hit(
        HitTarget::Wire(wire_id_raw),
        HitShape::Circle {
            center: stub_in,
            radius: PORT_HIT_RADIUS_PX,
        },
    );

    if xform.zoom >= 0.72 {
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.micro * 0.90;
        st.pad_x = 3.5;
        let tag = "⋯";
        let pw = measure_pill_width_ui(tag, st, ui);
        let ph = (st.font_size + 4.0).max(12.0);
        draw_pill_ui(
            dl,
            Rect::new(stub_out[0] + 2.0, stub_out[1] - ph * 0.5, pw, ph),
            tag,
            st,
            ui,
        );
    }
}

fn draw_starfield_node(
    dl: &mut DisplayList,
    node: &StarfieldNodeView,
    xform: &StarfieldTransform,
    dof: &DofContext,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let Some(sr) = xform.screen_rect_for(node.endpoint) else {
        return;
    };
    if !rects_intersect(xform.canvas_rect.expand(48.0), sr) {
        return;
    }

    let accent = theme.domain_color(node.domain);
    let alpha = dof.node_alpha(node);
    let is_one_hop = dof.one_hop.contains_key(&node.endpoint);
    let base_scale = xform.zoom.clamp(0.42, 1.35);
    let scale = if node.is_hero {
        base_scale * xform.hero_compact_factor
    } else {
        base_scale
    };

    if node.is_hero {
        draw_living_hero_card(dl, node, sr, accent, scale, ui, theme);
    } else {
        draw_resting_glass_card(
            dl,
            node,
            sr,
            accent,
            alpha,
            is_one_hop,
            dof.one_hop.get(&node.endpoint).copied(),
            scale,
            xform.zoom,
            ui,
            theme,
        );
    }

    // Crisp double-rim amber Focus Reticle when `focus_id` sits on this card.
    if node.is_focused {
        let hf = if node.is_hero {
            xform.hero_compact_factor
        } else {
            1.0
        };
        let base_r = if node.is_hero {
            HERO_CARD_RADIUS_PX * scale.clamp(0.65, 1.15)
        } else {
            RESTING_CARD_RADIUS_PX * scale.clamp(0.68, 1.12)
        };
        let inner_exp = 2.0 * hf;
        let outer_exp = 5.2 * hf;
        // Inner high-contrast focus rim
        dl.quad(
            sr.expand(inner_exp),
            QuadStyle::solid(Color::TRANSPARENT)
                .with_radius(base_r + inner_exp)
                .with_border(theme.accent.edit, if node.is_hero { 2.0 } else { 2.2 })
                .with_emissive(0.18),
        );
        // Outer soft glowing double-rim reticle (dashed around Hero, solid around roaming focus)
        let outer = sr.expand(outer_exp);
        if node.is_hero {
            draw_dashed_rect_outline(
                dl,
                outer,
                1.2,
                theme.accent.edit.with_alpha(0.54),
                6.0 * hf,
                5.0 * hf,
            );
        } else {
            dl.quad(
                outer,
                QuadStyle::solid(Color::TRANSPARENT)
                    .with_radius(base_r + outer_exp)
                    .with_border(theme.accent.edit.with_alpha(0.72), 1.25),
            );
        }
    }

    // Glowing East output port dot (and subtle West input dot for 1-hop / Hero cards).
    let port_d = (PORT_DOT_DIAMETER_PX * scale.clamp(0.68, 1.15)).clamp(4.8, 8.5);
    let port_r = port_d * 0.5;
    let out_pos = [sr.right(), sr.center()[1]];
    let in_pos = [sr.x, sr.center()[1]];

    let port_alpha = (alpha * 1.05).clamp(0.28, 1.0);
    dl.quad(
        Rect::new(out_pos[0] - port_r, out_pos[1] - port_r, port_d, port_d),
        QuadStyle::solid(accent.with_alpha(port_alpha))
            .with_radius(port_r)
            .with_border(theme.starfield.sky_void, 1.2),
    );
    if node.is_hero || is_one_hop || node.is_focused {
        let in_r = port_r * 0.78;
        dl.quad(
            Rect::new(in_pos[0] - in_r, in_pos[1] - in_r, in_r * 2.0, in_r * 2.0),
            QuadStyle::solid(theme.starfield.port_fill)
                .with_radius(in_r)
                .with_border(accent.with_alpha(port_alpha * 0.85), 1.15),
        );
    }

    // Co-emit HitMap targets for node body and input/output port sockets.
    if let Some(nid) = node.endpoint.as_node() {
        dl.push_hit(HitTarget::Node(nid), HitShape::Rect(sr));
        dl.push_hit(
            HitTarget::Port {
                node: nid,
                port_index: 0,
                is_output: false,
            },
            HitShape::Circle {
                center: in_pos,
                radius: PORT_HIT_RADIUS_PX,
            },
        );
        dl.push_hit(
            HitTarget::Port {
                node: nid,
                port_index: 0,
                is_output: true,
            },
            HitShape::Circle {
                center: out_pos,
                radius: PORT_HIT_RADIUS_PX,
            },
        );
    }
}

/// Commanding Living Hero Faceplate (`~270 × 140 px` at `1.00×`) with 2-stop glass gradient
/// and real embedded mini faceplate graphic.
fn draw_living_hero_card(
    dl: &mut DisplayList,
    node: &StarfieldNodeView,
    sr: Rect,
    accent: Color,
    scale: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let radius = (HERO_CARD_RADIUS_PX * scale.clamp(0.65, 1.15)).max(5.5);
    let shadow = Rect::new(
        sr.x - 1.0,
        sr.y + 4.0 * scale.clamp(0.65, 1.10),
        sr.w + 2.0,
        sr.h + 2.0,
    );
    dl.rounded(shadow, theme.scrim(0.32), radius + 1.0);

    let tint_mix = if theme.is_light() { 0.05 } else { 0.09 };
    let raw_top = theme.starfield.hero_fill_top.mix(accent, tint_mix);
    let raw_bot = theme.starfield.hero_fill_bottom;
    let alpha_mul = if node.muted { 0.74 } else { 1.0 };
    dl.quad(
        sr,
        QuadStyle::gradient(
            theme.dimmed(raw_top, alpha_mul),
            theme.dimmed(raw_bot, alpha_mul),
        )
        .with_radius(radius)
        .with_border(accent.with_alpha(0.92), 1.8),
    );
    // Subtle inner top specular hairline sheen
    let sheen_inset = (radius * 0.85).max(7.0);
    let sheen = Rect::new(
        sr.x + sheen_inset,
        sr.y + 1.2,
        (sr.w - sheen_inset * 2.0).max(0.0),
        1.0,
    );
    if sheen.w > 4.0 {
        let sheen_col = theme
            .starfield
            .card_sheen
            .mix(accent.with_alpha(theme.starfield.card_sheen.a), 0.22);
        dl.quad(sheen, QuadStyle::solid(sheen_col));
    }

    // Left vertical studio domain accent rail
    let bar_w = (3.4 * scale).clamp(2.2, 4.2);
    let bar_inset_y = (7.0 * scale).clamp(4.0, 9.0);
    dl.quad(
        Rect::new(
            sr.x + 4.0 * scale,
            sr.y + bar_inset_y,
            bar_w,
            (sr.h - bar_inset_y * 2.0).max(6.0),
        ),
        QuadStyle::solid(accent).with_radius(bar_w * 0.5),
    );

    let pad_x = (11.0 * scale).clamp(6.5, 14.0);
    let pad_y = (6.0 * scale).clamp(3.5, 8.0);
    let header_h = (19.0 * scale).clamp(13.0, 24.0);

    // Compact Fit-zoom layout when `sr.h < HERO_GRAPHIC_MIN_H_PX`: render crisp untruncated
    // 2-line Hero title + primary parameter + micro-spark without crowding the header row!
    if sr.h < HERO_GRAPHIC_MIN_H_PX {
        let show_spark = sr.w >= 90.0 && sr.h >= 34.0;
        let spark_w = if show_spark {
            (22.0 * scale.clamp(0.75, 1.0)).clamp(16.0, 24.0)
        } else {
            0.0
        };
        let text_w = (sr.right() - (sr.x + pad_x + 1.0) - spark_w - 6.0).max(20.0);
        let title_fz = (ui.font.small * scale.clamp(0.84, 1.05)).clamp(8.8, 12.0);
        let sub_fz = (ui.font.micro * scale.clamp(0.82, 1.02)).clamp(7.8, 10.0);
        draw_mono_text(
            dl,
            Rect::new(sr.x + pad_x + 1.0, sr.y + sr.h * 0.14, text_w, sr.h * 0.40),
            &node.title,
            title_fz,
            true,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );
        let sub_text = format_card_subtitle(node);
        draw_mono_text(
            dl,
            Rect::new(sr.x + pad_x + 1.0, sr.y + sr.h * 0.54, text_w, sr.h * 0.36),
            &sub_text,
            sub_fz,
            false,
            theme.text.secondary,
            TextAlign::Left,
            theme,
        );
        if show_spark {
            let spark_rect = Rect::new(
                sr.right() - spark_w - 5.0,
                sr.y + sr.h * 0.28,
                spark_w - 2.0,
                sr.h * 0.44,
            );
            draw_inline_micro_spark(dl, node, spark_rect, accent, theme);
        }
        return;
    }

    // Top-right KIND badge pill (soft domain-tinted glass)
    let kind_badge = if node.rank == CausalRank::Score {
        "§ SECTION".to_string()
    } else {
        node.kind_label.to_ascii_uppercase()
    };
    let mut k_st = PillStyle::badge(accent, theme);
    k_st.font_size = (ui.font.micro * scale.clamp(0.76, 1.04)).clamp(7.4, 10.2);
    k_st.pad_x = (5.0 * scale).clamp(3.5, 6.5);
    k_st.radius = 4.0;
    k_st.fill = accent.with_alpha(0.16);
    k_st.border = accent.with_alpha(0.38);
    let kw = measure_pill_width_ui(&kind_badge, k_st, ui).min(sr.w * 0.38);
    let kh = (k_st.font_size + 5.0).clamp(11.5, 16.5);
    let badge_rect = Rect::new(
        sr.right() - kw - 8.0 * scale,
        sr.y + pad_y + (header_h - kh) * 0.5,
        kw,
        kh,
    );
    draw_pill_ui(dl, badge_rect, &kind_badge, k_st, ui);

    // Optional unhydrated Sampler `[NO SAMPLE]` amber pill
    let is_unhydrated_sampler = node.lens_kind == Some(LensKind::WaveformSlice)
        && node.summary_line.to_ascii_lowercase().contains("empty");
    let mut title_right = badge_rect.x - 6.0 * scale;
    if is_unhydrated_sampler {
        let mut ns = PillStyle::solid_accent(theme.starfield.no_sample_pill, 0.0, theme);
        ns.font_size = k_st.font_size;
        ns.pad_x = 4.0;
        let nw = measure_pill_width_ui("NO SAMPLE", ns, ui);
        if title_right - nw > sr.x + pad_x + 48.0 {
            let nr = Rect::new(title_right - nw, badge_rect.y, nw, kh);
            draw_pill_ui(dl, nr, "NO SAMPLE", ns, ui);
            title_right = nr.x - 4.0;
        }
    }

    // Commanding Hero Title (`ui.font.title` hierarchy)
    let title_font = (ui.font.title * scale.clamp(0.72, 1.08)).clamp(9.4, 15.2);
    let title_rect = Rect::new(
        sr.x + pad_x + 2.0,
        sr.y + pad_y,
        (title_right - (sr.x + pad_x + 2.0)).max(24.0),
        header_h,
    );
    draw_mono_text(
        dl,
        title_rect,
        &node.title,
        title_font,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    // Embedded Living Mini Faceplate Graphic Viewport!
    let foot_h = (17.0 * scale).clamp(11.0, 20.0);
    let plot_y = sr.y + pad_y + header_h + 3.0 * scale;
    let plot_h = (sr.bottom() - foot_h - 4.0 * scale - plot_y).max(0.0);
    if sr.h >= HERO_GRAPHIC_MIN_H_PX && plot_h >= 24.0 {
        let plot_rect = Rect::new(sr.x + pad_x, plot_y, (sr.w - pad_x * 2.0).max(24.0), plot_h);
        draw_hero_living_graphic(dl, node, plot_rect, accent, scale, ui, theme);
    }

    // Bottom live parameter readout + optional M/S status flags
    let foot_font = (ui.font.micro * scale.clamp(0.76, 1.02)).clamp(7.6, 10.5);
    let mut foot_right = sr.right() - pad_x;
    if node.muted || node.solo {
        let mut tag_x = foot_right;
        let tag_h = (foot_font + 4.0).clamp(12.0, 15.0);
        let tag_y = sr.bottom() - foot_h + (foot_h - tag_h) * 0.5;
        if node.muted {
            let tw = 16.0 * scale.clamp(0.85, 1.05);
            tag_x -= tw;
            let mut ms = PillStyle::solid_accent(theme.accent.alert, 0.0, theme);
            ms.font_size = foot_font * 0.90;
            ms.pad_x = 3.0;
            ms.radius = 3.5;
            draw_pill_ui(dl, Rect::new(tag_x, tag_y, tw, tag_h), "M", ms, ui);
            tag_x -= 3.0;
        }
        if node.solo {
            let tw = 16.0 * scale.clamp(0.85, 1.05);
            tag_x -= tw;
            let mut ss = PillStyle::solid_accent(theme.accent.warning_key, 0.0, theme);
            ss.font_size = foot_font * 0.90;
            ss.pad_x = 3.0;
            ss.radius = 3.5;
            draw_pill_ui(dl, Rect::new(tag_x, tag_y, tw, tag_h), "S", ss, ui);
            tag_x -= 3.0;
        }
        foot_right = tag_x;
    }

    let footer_text = format_hero_footer(node);
    let foot_rect = Rect::new(
        sr.x + pad_x,
        sr.bottom() - foot_h - 2.0 * scale,
        (foot_right - (sr.x + pad_x)).max(16.0),
        foot_h,
    );
    draw_mono_text(
        dl,
        foot_rect,
        &footer_text,
        foot_font,
        false,
        theme.text.secondary,
        TextAlign::Left,
        theme,
    );
}

fn format_card_subtitle(node: &StarfieldNodeView) -> String {
    if node.rank == CausalRank::Score {
        return node.summary_line.clone();
    }
    node.params.first().map_or_else(
        || node.kind_label.clone(),
        |p| {
            if param_value_carries_label(&p.label, &p.value_text) {
                p.value_text.clone()
            } else {
                format!("{} {}", p.label, p.value_text)
            }
        },
    )
}

fn format_hero_footer(node: &StarfieldNodeView) -> String {
    if node.rank == CausalRank::Score || node.params.is_empty() {
        return node.summary_line.clone();
    }
    let parts: Vec<String> = node
        .params
        .iter()
        .take(2)
        .map(|p| {
            if param_value_carries_label(&p.label, &p.value_text) {
                p.value_text.clone()
            } else {
                format!("{}: {}", p.label, p.value_text)
            }
        })
        .collect();
    parts.join(" · ")
}

/// Real embedded analytical faceplate graphic inside the Living Hero card.
fn draw_hero_living_graphic(
    dl: &mut DisplayList,
    node: &StarfieldNodeView,
    plot: Rect,
    accent: Color,
    scale: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    // Recessed dark faceplate screen with subtle hairline grid
    dl.quad(
        plot,
        QuadStyle::solid(theme.starfield.hero_plot_bg)
            .with_radius(6.0 * scale.clamp(0.7, 1.1))
            .with_border(theme.border.subtle.with_alpha(0.65), 1.0),
    );
    let grid_col = theme.border.grid_step.with_alpha(0.42);
    for frac in [0.33_f32, 0.67] {
        let gy = plot.y + plot.h * frac;
        dl.stroke_pts(
            &[[plot.x + 2.0, gy], [plot.right() - 2.0, gy]],
            0.8,
            grid_col,
            0.0,
        );
    }
    for frac in [0.25_f32, 0.50, 0.75] {
        let gx = plot.x + plot.w * frac;
        dl.stroke_pts(
            &[[gx, plot.y + 2.0], [gx, plot.bottom() - 2.0]],
            0.8,
            grid_col,
            0.0,
        );
    }

    let pad = 6.0 * scale.clamp(0.7, 1.1);
    let inner = plot.inset(pad, pad);
    if inner.w < 12.0 || inner.h < 10.0 {
        return;
    }

    let p0 = node.params.first().map_or(0.55, |p| p.effective_norm);
    let p1 = node.params.get(1).map_or(0.35, |p| p.effective_norm);
    let p2 = node.params.get(2).map_or(0.45, |p| p.effective_norm);
    let kind = node.lens_kind.unwrap_or(LensKind::BodeEq);

    match kind {
        LensKind::BodeEq => {
            // Smooth resonant Bode curve driven by Cutoff/Freq and Resonance/Q parameters!
            let cut_norm = node
                .params
                .iter()
                .find(|p| {
                    let l = p.label.to_ascii_lowercase();
                    l.contains("cut") || l.contains("freq")
                })
                .map_or(p1, |p| p.effective_norm);
            let res_norm = node
                .params
                .iter()
                .find(|p| {
                    let l = p.label.to_ascii_lowercase();
                    l.contains("res") || l == "q"
                })
                .map_or(p2, |p| p.effective_norm);
            let cut = cut_norm.clamp(0.22, 0.82);
            let res = res_norm.clamp(0.08, 0.92);
            let steps = 32;
            let mut pts = Vec::with_capacity(steps + 1);
            let baseline_y = inner.y + inner.h * 0.44;
            let floor_y = inner.bottom() - 2.0;
            let peak_boost = res * inner.h * 0.40;
            let mut peak_pt = [inner.x + cut * inner.w, baseline_y];
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let x = inner.x + u * inner.w;
                let slope = 1.0 / (1.0 + ((u / cut).powf(5.5)));
                let bump = (-((u - cut) / 0.075).powi(2)).exp() * peak_boost;
                let y =
                    (floor_y - slope * (floor_y - baseline_y) - bump).clamp(inner.y + 3.0, floor_y);
                pts.push([x, y]);
                if (u - cut).abs() < 0.5 / steps as f32 {
                    peak_pt = [x, y];
                }
            }
            // Translucent fill strips underneath Bode curve
            let step_w = (inner.w / steps as f32).ceil() + 0.5;
            for pt in &pts {
                let fh = (floor_y - pt[1]).max(0.0);
                if fh > 1.0 {
                    dl.quad(
                        Rect::new(pt[0] - step_w * 0.5, pt[1], step_w, fh),
                        QuadStyle::solid(accent.with_alpha(0.14)),
                    );
                }
            }
            // Subtle vertical cutoff line
            dl.stroke_pts(
                &[[peak_pt[0], inner.y + 2.0], [peak_pt[0], floor_y]],
                1.0,
                accent.with_alpha(0.32),
                0.0,
            );
            dl.stroke_pts(&pts, 2.0, accent, 0.40);
            // Glowing white-rimmed cutoff handle dot
            let hr = 3.6 * scale.clamp(0.8, 1.15);
            dl.quad(
                Rect::new(peak_pt[0] - hr, peak_pt[1] - hr, hr * 2.0, hr * 2.0),
                QuadStyle::solid(theme.text.primary)
                    .with_radius(hr)
                    .with_border(accent, 1.4)
                    .with_emissive(0.55),
            );
        }
        LensKind::SoundstageMacro => {
            // Stereo L / R level bars (Bus) or macro fan-out bars (Macro) matching `final_step_498.png`!
            let level = (0.34 + node.activity.clamp(0.0, 0.62).max(p0 * 0.48)).clamp(0.18, 0.94);
            let bar_h = (inner.h * 0.24).clamp(6.0, 12.0);
            let gap = (bar_h * 0.45).max(4.0);
            let top_y = inner.center()[1] - bar_h - gap * 0.5;
            let lbl_w = 14.0 * scale.clamp(0.8, 1.1);
            let track_x = inner.x + lbl_w;
            let track_w = (inner.right() - track_x).max(20.0);
            let lbl_font = (ui.font.micro * 0.92).clamp(8.0, 10.0);
            for (idx, (ch_lbl, frac, col)) in [
                ("L", level, theme.meter.mid),
                ("R", (level * 0.92).clamp(0.14, 0.90), theme.meter.low),
            ]
            .into_iter()
            .enumerate()
            {
                let by = top_y + (idx as f32) * (bar_h + gap);
                draw_mono_text(
                    dl,
                    Rect::new(inner.x, by, lbl_w - 2.0, bar_h),
                    ch_lbl,
                    lbl_font,
                    true,
                    theme.text.secondary,
                    TextAlign::Left,
                    theme,
                );
                dl.quad(
                    Rect::new(track_x, by, track_w, bar_h),
                    QuadStyle::solid(theme.meter.track_bg).with_radius(2.5),
                );
                dl.quad(
                    Rect::new(track_x, by, (track_w * frac).max(3.0), bar_h),
                    QuadStyle::solid(col).with_radius(2.5).with_emissive(0.22),
                );
            }
        }
        LensKind::AdsrCurve => {
            // Smooth shaded ADSR envelope or LFO curve
            let a = (0.08 + p0 * 0.22).clamp(0.06, 0.30);
            let d = (a + 0.16 + p1 * 0.24).clamp(a + 0.12, 0.62);
            let s_level = p2.clamp(0.12, 0.88);
            let r_start = 0.78_f32;
            let floor_y = inner.bottom() - 2.0;
            let peak_y = inner.y + 4.0;
            let sus_y = floor_y - s_level * (floor_y - peak_y);
            let pts = [
                [inner.x, floor_y],
                [inner.x + a * inner.w, peak_y],
                [inner.x + d * inner.w, sus_y],
                [inner.x + r_start * inner.w, sus_y],
                [inner.right(), floor_y],
            ];
            dl.stroke_pts(&pts, 2.0, accent, 0.35);
            for pt in &pts[1..4] {
                let dr = 3.0;
                dl.quad(
                    Rect::new(pt[0] - dr, pt[1] - dr, dr * 2.0, dr * 2.0),
                    QuadStyle::solid(theme.text.primary)
                        .with_radius(dr)
                        .with_border(accent, 1.2),
                );
            }
        }
        LensKind::Oscilloscope => {
            // Trigger-locked synth saw/sine wave with glowing phosphor stroke
            let steps = 40;
            let mut pts = Vec::with_capacity(steps + 1);
            let mid_y = inner.center()[1];
            let amp = inner.h * 0.38;
            let is_noise = node.kind_label.eq_ignore_ascii_case("Noise");
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let x = inner.x + u * inner.w;
                let v = if is_noise {
                    (((i * 37 + 13) % 19) as f32 / 9.5 - 1.0) * 0.85
                } else {
                    let phase = (u * 3.0).fract();
                    (1.0 - 2.0 * phase) * 0.72 + (u * 3.0 * TAU).sin() * 0.28
                };
                pts.push([x, mid_y - v * amp]);
            }
            dl.stroke_pts(&pts, 1.9, accent, 0.40);
        }
        LensKind::WaveformSlice => {
            // Symmetric peak waveform bars with slice ticks
            let bars = 28;
            let mid_y = inner.center()[1];
            let max_amp = inner.h * 0.44;
            let step_x = inner.w / bars as f32;
            for i in 0..bars {
                let u = i as f32 / bars as f32;
                let env =
                    (1.0 - (u * 3.0).fract()).powf(1.6) * (0.45 + 0.55 * (u * 13.0).sin().abs());
                let h = (env * max_amp).max(2.0);
                let x = inner.x + (i as f32) * step_x;
                dl.quad(
                    Rect::new(x, mid_y - h, (step_x - 1.5).max(1.5), h * 2.0),
                    QuadStyle::solid(accent.with_alpha(0.84)).with_radius(1.0),
                );
            }
            for frac in [0.33_f32, 0.66] {
                let sx = inner.x + inner.w * frac;
                dl.stroke_pts(
                    &[[sx, inner.y], [sx, inner.bottom()]],
                    1.0,
                    theme.accent.edit.with_alpha(0.65),
                    0.0,
                );
            }
        }
        LensKind::PhraseBloom => {
            // Mini polyphonic rounded-pill piano roll preview
            let notes: [(f32, f32, f32); 6] = [
                (0.02, 0.24, 0.72),
                (0.02, 0.24, 0.42),
                (0.28, 0.16, 0.56),
                (0.46, 0.20, 0.24),
                (0.68, 0.28, 0.36),
                (0.68, 0.28, 0.66),
            ];
            let nh = (inner.h * 0.16).clamp(4.0, 7.5);
            for (u0, uw, py) in notes {
                let nr = Rect::new(
                    inner.x + u0 * inner.w,
                    inner.y + py * (inner.h - nh),
                    (uw * inner.w).max(6.0),
                    nh,
                );
                dl.quad(
                    nr,
                    QuadStyle::solid(accent.with_alpha(0.86))
                        .with_radius(nh * 0.5)
                        .with_emissive(0.22),
                );
            }
        }
        LensKind::PolyrhythmMatrix | LensKind::ConductorOrbit => {
            // Concentric orbital rings with active step/beat dots
            let [cx, cy] = inner.center();
            let r_outer = (inner.w.min(inner.h) * 0.44).max(8.0);
            draw_circle_outline(dl, [cx, cy], r_outer, 1.3, accent.with_alpha(0.58), 28);
            draw_circle_outline(
                dl,
                [cx, cy],
                r_outer * 0.62,
                1.2,
                theme.accent.focus.with_alpha(0.45),
                22,
            );
            let hits = 5;
            for k in 0..hits {
                let ang = -PI * 0.5 + (k as f32 / hits as f32) * TAU;
                let px = cx + ang.cos() * r_outer;
                let py = cy + ang.sin() * r_outer;
                let dr = 2.6;
                dl.quad(
                    Rect::new(px - dr, py - dr, dr * 2.0, dr * 2.0),
                    QuadStyle::solid(accent).with_radius(dr).with_emissive(0.4),
                );
            }
        }
        LensKind::TransferGr => {
            // Smooth waveshaper / compressor transfer curve with unity diagonal
            dl.stroke_pts(
                &[[inner.x, inner.bottom()], [inner.right(), inner.y]],
                0.9,
                theme.border.hairline.with_alpha(0.55),
                0.0,
            );
            let drive = 1.4 + p0 * 3.2;
            let steps = 24;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let x = inner.x + u * inner.w;
                let s = (u * 2.0 - 1.0) * drive;
                let y_norm = (s.tanh() / drive.tanh()) * 0.5 + 0.5;
                let y = inner.bottom() - y_norm * inner.h;
                pts.push([x, y]);
            }
            dl.stroke_pts(&pts, 2.0, accent, 0.35);
        }
        LensKind::SpaceTapModal => {
            // Decaying stereo tap / RT60 tail bars
            let taps = 12;
            let gap = 2.5;
            let bw = ((inner.w - gap * (taps - 1) as f32) / taps as f32).max(2.0);
            for i in 0..taps {
                let u = i as f32 / (taps - 1) as f32;
                let amp = (-u * (2.6 - p0 * 1.4)).exp();
                let h = (amp * inner.h * 0.90).max(2.0);
                let x = inner.x + (i as f32) * (bw + gap);
                dl.quad(
                    Rect::new(x, inner.bottom() - h, bw, h),
                    QuadStyle::solid(accent.with_alpha(0.42 + amp * 0.50)).with_radius(1.5),
                );
            }
        }
        LensKind::TransformDiff => {
            // Stepped arpeggio/transform staircase
            let steps = 6;
            let sw = inner.w / steps as f32;
            let mut pts = Vec::with_capacity(steps * 2);
            for i in 0..steps {
                let lvl = ((i % 4) as f32 + 0.5) / 4.0;
                let y = inner.bottom() - lvl * inner.h * 0.85;
                pts.push([inner.x + (i as f32) * sw, y]);
                pts.push([inner.x + ((i + 1) as f32) * sw, y]);
            }
            dl.stroke_pts(&pts, 1.8, accent, 0.32);
        }
    }
}

/// Generous rounded obsidian-glass resting card (`~184 × 54 px` at `1.00×`) with inline micro-graphic spark.
#[allow(clippy::too_many_arguments)]
fn draw_resting_glass_card(
    dl: &mut DisplayList,
    node: &StarfieldNodeView,
    sr: Rect,
    accent: Color,
    alpha: f32,
    is_one_hop: bool,
    quadrant_badge: Option<&'static str>,
    scale: f32,
    zoom: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let radius = (RESTING_CARD_RADIUS_PX * scale.clamp(0.68, 1.12)).max(5.0);
    let fill_alpha = if node.muted { alpha * 0.65 } else { alpha };
    let border_alpha = if node.is_illuminated || is_one_hop || node.is_focused {
        (0.74 * alpha).clamp(0.32, 0.95)
    } else {
        (0.42 * alpha).clamp(0.20, 0.58)
    };
    let border_w = if is_one_hop || node.is_illuminated {
        1.35
    } else {
        1.0
    };

    if is_one_hop || node.is_focused {
        let shadow = Rect::new(sr.x - 0.5, sr.y + 2.5 * scale, sr.w + 1.0, sr.h + 1.0);
        dl.rounded(shadow, theme.scrim(0.20 * fill_alpha), radius + 0.5);
    }

    let tint_mix = if is_one_hop || node.is_illuminated {
        if theme.is_light() {
            0.05
        } else {
            0.08
        }
    } else {
        0.0
    };
    let top_col = theme.dimmed(
        theme.starfield.card_fill_top.mix(accent, tint_mix),
        fill_alpha,
    );
    let bot_col = theme.dimmed(theme.starfield.card_fill_bottom, fill_alpha);

    dl.quad(
        sr,
        QuadStyle::gradient(top_col, bot_col)
            .with_radius(radius)
            .with_border(accent.with_alpha(border_alpha), border_w),
    );

    // Subtle inner top specular glass sheen
    let sheen_inset = (radius * 0.85).max(5.5);
    if sr.w > sheen_inset * 2.0 + 4.0 {
        let sheen_weight = fill_alpha
            * if is_one_hop || node.is_focused {
                0.95
            } else {
                0.55
            };
        dl.quad(
            Rect::new(
                sr.x + sheen_inset,
                sr.y + 1.0,
                sr.w - sheen_inset * 2.0,
                1.0,
            ),
            QuadStyle::solid(theme.dimmed(theme.starfield.card_sheen, sheen_weight)),
        );
    }

    // Slim left studio domain accent rail
    let bar_w = (2.6 * scale).clamp(2.0, 3.2);
    let bar_inset = (6.0 * scale).clamp(4.0, 8.0);
    dl.quad(
        Rect::new(
            sr.x + 3.5 * scale,
            sr.y + bar_inset,
            bar_w,
            (sr.h - bar_inset * 2.0).max(6.0),
        ),
        QuadStyle::solid(accent.with_alpha(alpha)).with_radius(bar_w * 0.5),
    );

    let text_x = sr.x + (10.5 * scale).clamp(6.5, 13.0);
    let title_col = theme.text.primary.with_alpha(alpha);
    let sub_col = theme.text.secondary.with_alpha(alpha * 0.88);
    let display_title = if node.rank == CausalRank::Score {
        format!("§ {}", node.title)
    } else {
        node.title.clone()
    };

    if zoom < LOW_ZOOM_THRESHOLD {
        // Ultra-clean single-line Fit-zoom label so every node reads crisply with zero truncation!
        let fz = (ui.font.small * scale.clamp(0.78, 1.0)).clamp(8.5, 11.0);
        draw_mono_text(
            dl,
            Rect::new(
                text_x,
                sr.y + 2.0,
                (sr.right() - text_x - 6.0).max(12.0),
                sr.h - 4.0,
            ),
            &display_title,
            fz,
            true,
            title_col,
            TextAlign::Left,
            theme,
        );
        return;
    }

    // Inline miniature graphic spark on right when zoomed comfortably (`>= 0.66×`)
    let show_spark = zoom >= MICRO_SPARK_MIN_ZOOM && sr.w >= 112.0 && sr.h >= 34.0;
    let spark_w = if show_spark {
        (30.0 * scale).clamp(22.0, 34.0)
    } else {
        0.0
    };
    let text_right = sr.right() - (8.0 * scale) - spark_w;
    let text_w = (text_right - text_x).max(24.0);

    let title_fz = (ui.font.small * scale.clamp(0.84, 1.05)).clamp(9.2, 12.2);
    let sub_fz = (ui.font.micro * scale.clamp(0.82, 1.02)).clamp(8.0, 10.2);

    // Top row: Crisp node title
    draw_mono_text(
        dl,
        Rect::new(text_x, sr.y + sr.h * 0.14, text_w, sr.h * 0.40),
        &display_title,
        title_fz,
        true,
        title_col,
        TextAlign::Left,
        theme,
    );

    // Bottom row: Primary live parameter readout (or kind label)
    let sub_text = format_card_subtitle(node);
    draw_mono_text(
        dl,
        Rect::new(text_x, sr.y + sr.h * 0.54, text_w, sr.h * 0.36),
        &sub_text,
        sub_fz,
        false,
        sub_col,
        TextAlign::Left,
        theme,
    );

    // Miniature inline graphic spark on right matching `final_step_498.png` & `step_518_shot_1`!
    if show_spark {
        let spark_rect = Rect::new(
            sr.right() - spark_w - 6.0 * scale,
            sr.y + sr.h * 0.28,
            spark_w - 3.0 * scale,
            sr.h * 0.44,
        );
        draw_inline_micro_spark(dl, node, spark_rect, accent.with_alpha(alpha * 0.90), theme);
    }

    // Subtle Quadrant Port Badge (`W ←`, `→ E`, `↑ N`, `↓ S`) on 1-hop wired neighbors!
    if is_one_hop && zoom >= MICRO_SPARK_MIN_ZOOM {
        if let Some(q_lbl) = quadrant_badge {
            let mut q_st = PillStyle::subtle(theme);
            q_st.font_size = (ui.font.micro * 0.80 * scale.clamp(0.85, 1.05)).clamp(7.0, 8.6);
            q_st.pad_x = 3.5;
            q_st.radius = 4.0;
            q_st.fill = theme.starfield.sky_void.with_alpha(0.90);
            q_st.border = accent.with_alpha(0.55);
            q_st.text_color = theme.text.secondary;
            let qw = measure_pill_width_ui(q_lbl, q_st, ui);
            let qh = (q_st.font_size + 4.0).clamp(11.0, 14.0);
            draw_pill_ui(
                dl,
                Rect::new(sr.right() - qw - 5.0 * scale, sr.y + 3.5 * scale, qw, qh),
                q_lbl,
                q_st,
                ui,
            );
        }
    }

    // Compact M/S indicator dots on muted/soloed resting cards
    if node.muted {
        draw_mono_text(
            dl,
            Rect::new(sr.right() - 16.0, sr.y + 2.0, 12.0, 12.0),
            "M",
            8.5,
            true,
            theme.accent.alert.with_alpha(alpha),
            TextAlign::Right,
            theme,
        );
    }
}

/// Miniature inline vector graphic glyph inside resting Starfield cards.
fn draw_inline_micro_spark(
    dl: &mut DisplayList,
    node: &StarfieldNodeView,
    r: Rect,
    col: Color,
    theme: &Theme,
) {
    if r.w < 10.0 || r.h < 8.0 {
        return;
    }
    let kind = node.lens_kind.unwrap_or(LensKind::SoundstageMacro);
    match kind {
        LensKind::BodeEq => {
            let pts = [
                [r.x, r.y + r.h * 0.45],
                [r.x + r.w * 0.42, r.y + r.h * 0.42],
                [r.x + r.w * 0.56, r.y + r.h * 0.14],
                [r.x + r.w * 0.72, r.bottom() - 1.0],
                [r.right(), r.bottom() - 1.0],
            ];
            dl.stroke_pts(&pts, 1.35, col, 0.18);
        }
        LensKind::AdsrCurve => {
            let pts = [
                [r.x, r.bottom() - 1.0],
                [r.x + r.w * 0.22, r.y + 1.5],
                [r.x + r.w * 0.48, r.y + r.h * 0.50],
                [r.x + r.w * 0.76, r.y + r.h * 0.50],
                [r.right(), r.bottom() - 1.0],
            ];
            dl.stroke_pts(&pts, 1.35, col, 0.18);
        }
        LensKind::Oscilloscope | LensKind::WaveformSlice => {
            let steps = 12;
            let mid_y = r.center()[1];
            let amp = r.h * 0.42;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                pts.push([r.x + u * r.w, mid_y - (u * TAU * 1.5).sin() * amp]);
            }
            dl.stroke_pts(&pts, 1.35, col, 0.18);
        }
        LensKind::TransferGr => {
            let pts = [
                [r.x, r.bottom() - 1.0],
                [r.x + r.w * 0.30, r.y + r.h * 0.65],
                [r.x + r.w * 0.70, r.y + r.h * 0.30],
                [r.right(), r.y + 1.5],
            ];
            dl.stroke_pts(&pts, 1.35, col, 0.18);
        }
        LensKind::PhraseBloom | LensKind::TransformDiff => {
            for (u0, uw, py) in [
                (0.0, 0.35, 0.25_f32),
                (0.38, 0.28, 0.58),
                (0.68, 0.32, 0.36),
            ] {
                dl.quad(
                    Rect::new(r.x + u0 * r.w, r.y + py * r.h, (uw * r.w).max(3.0), 2.2),
                    QuadStyle::solid(col).with_radius(1.1),
                );
            }
        }
        _ => {
            // Clean circular radial arc gauge (Buses, Sections, Space FX, Polyrhythm)
            let [cx, cy] = r.center();
            let rad = (r.w.min(r.h) * 0.42).clamp(4.5, 8.0);
            draw_circle_outline(
                dl,
                [cx, cy],
                rad,
                1.4,
                theme.border.hairline.with_alpha(0.35),
                16,
            );
            let norm = node
                .params
                .first()
                .map_or(0.55, |p| p.effective_norm)
                .clamp(0.15, 0.95);
            draw_arc_polyline(
                dl,
                [cx, cy],
                rad,
                [-PI * 0.5, -PI * 0.5 + norm * TAU],
                1.6,
                col,
                14,
            );
        }
    }
}

fn draw_dashed_rect_outline(
    dl: &mut DisplayList,
    r: Rect,
    width: f32,
    color: Color,
    dash: f32,
    gap: f32,
) {
    let edges = [
        ([r.x, r.y], [r.right(), r.y]),
        ([r.right(), r.y], [r.right(), r.bottom()]),
        ([r.right(), r.bottom()], [r.x, r.bottom()]),
        ([r.x, r.bottom()], [r.x, r.y]),
    ];
    for (a, b) in edges {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy);
        if len < 1.0 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let mut d = 0.0;
        while d < len {
            let d1 = (d + dash).min(len);
            dl.stroke_pts(
                &[
                    [a[0] + ux * d, a[1] + uy * d],
                    [a[0] + ux * d1, a[1] + uy * d1],
                ],
                width,
                color,
                0.0,
            );
            d += dash + gap;
        }
    }
}

fn draw_circle_outline(
    dl: &mut DisplayList,
    center: [f32; 2],
    radius: f32,
    width: f32,
    color: Color,
    steps: usize,
) {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let ang = (i as f32 / steps as f32) * TAU;
        pts.push([
            center[0] + ang.cos() * radius,
            center[1] + ang.sin() * radius,
        ]);
    }
    dl.stroke_pts(&pts, width, color, 0.0);
}

fn draw_arc_polyline(
    dl: &mut DisplayList,
    center: [f32; 2],
    radius: f32,
    angles: [f32; 2],
    width: f32,
    color: Color,
    steps: usize,
) {
    let [start_ang, end_ang] = angles;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let u = i as f32 / steps as f32;
        let ang = start_ang + (end_ang - start_ang) * u;
        pts.push([
            center[0] + ang.cos() * radius,
            center[1] + ang.sin() * radius,
        ]);
    }
    dl.stroke_pts(&pts, width, color, 0.16);
}

fn draw_dashed_polyline(
    dl: &mut DisplayList,
    pts: &[[f32; 2]],
    width: f32,
    color: Color,
    emissive: f32,
) {
    if pts.len() < 2 {
        return;
    }
    let period = DASH_LEN_PX + DASH_GAP_PX;
    let mut dist_acc = 0.0_f32;
    for seg in pts.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let seg_len = dx.hypot(dy);
        if seg_len <= 1e-3 {
            continue;
        }
        let ux = dx / seg_len;
        let uy = dy / seg_len;
        let mut cursor = 0.0_f32;
        while cursor < seg_len {
            let phase = (dist_acc + cursor) % period;
            if phase < DASH_LEN_PX {
                let take = (DASH_LEN_PX - phase).min(seg_len - cursor);
                let p0 = [a[0] + ux * cursor, a[1] + uy * cursor];
                let p1 = [a[0] + ux * (cursor + take), a[1] + uy * (cursor + take)];
                dl.stroke_pts(&[p0, p1], width, color, emissive);
                cursor += take;
            } else {
                let skip = (period - phase).min(seg_len - cursor);
                cursor += skip;
            }
        }
        dist_acc += seg_len;
    }
}

fn draw_wire_arrowhead(
    dl: &mut DisplayList,
    from: [f32; 2],
    tip: [f32; 2],
    color: Color,
    scale: f32,
) {
    let dx = tip[0] - from[0];
    let dy = tip[1] - from[1];
    let len = dx.hypot(dy);
    if len < 1e-3 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let px = -uy;
    let py = ux;
    let head_len = ARROW_HEAD_LEN_PX * scale;
    let half_w = ARROW_HEAD_HALF_W_PX * scale;
    let base = [tip[0] - ux * head_len, tip[1] - uy * head_len];
    let left = [base[0] + px * half_w, base[1] + py * half_w];
    let right = [base[0] - px * half_w, base[1] - py * half_w];
    dl.stroke_pts(&[left, tip, right], 1.5 * scale, color, 0.14);
}

fn wire_pill_label(wire: &StarfieldWireView) -> Option<String> {
    if let Some(summary) = wire.summary.as_deref().filter(|s| !s.is_empty()) {
        return Some(summary.to_string());
    }
    if wire.from == wire.to {
        return Some("×2".into());
    }
    match wire.coercion {
        Some(PortCoercion::EventsToPitchCv) => Some("Pitch".into()),
        Some(PortCoercion::EventsToTrigGate) => Some("Trig".into()),
        Some(PortCoercion::EventsToChoke) => Some("Choke".into()),
        Some(PortCoercion::EventsToSidechain) => Some("SC".into()),
        Some(PortCoercion::ControlToCv) => Some("CV".into()),
        Some(PortCoercion::AudioToModulation) => Some("z⁻¹".into()),
        Some(PortCoercion::Identity(_)) | None => None,
    }
}

#[inline]
fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::AudioTelemetry;
    use cadence_app::{Action, App, ContextRadialTarget, KeySequence, KeyStep, MemoryHostIo};
    use std::sync::Arc;

    #[test]
    fn starfield_canvas_co_emits_sky_nodes_ports_and_wires_in_hit_map() {
        let mut app = App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")));
        // Spawn a connected starter Synth Voice rig via `a -> l -> g -> v` without importing `cadence_core`.
        let seq = KeySequence::from_steps([
            KeyStep::stroke("a"),
            KeyStep::stroke("l"),
            KeyStep::stroke("g"),
            KeyStep::stroke("v"),
        ])
        .expect("valid starter rig sequence");
        app.handle_key_sequence(&seq);
        let view = app.workspace_view(&AudioTelemetry::default());
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        let ui = UiMetrics::for_family(dl.viewport, 1.0, view.font_family);
        let canvas = Rect::new(0.0, 36.0, 1440.0, 838.0);
        let xform = draw_starfield_canvas(&mut dl, canvas, &view.starfield, &ui, &theme);
        draw_starfield_float_layer(&mut dl, canvas, &view.starfield, &xform, &ui, &theme);

        assert_eq!(dl.clip_depth(), 1);
        assert!(dl
            .hits
            .regions()
            .iter()
            .any(|h| matches!(h.target, HitTarget::EmptySky)));
        assert!(dl
            .hits
            .regions()
            .iter()
            .any(|h| matches!(h.target, HitTarget::Node(_))));
        assert!(dl
            .hits
            .regions()
            .iter()
            .any(|h| matches!(h.target, HitTarget::Port { .. })));
        assert!(dl
            .hits
            .regions()
            .iter()
            .any(|h| matches!(h.target, HitTarget::Wire(_))));
        assert!(
            dl.base.quads.iter().any(|q| q.params[3] < -0.5),
            "Starfield must emit analytical single-quad radial_glow for sky vignette and Hero halo"
        );

        // Verify low-zoom Fit (`0.54x`) Hero compaction keeps dense columns overlap-free.
        assert!((hero_zoom_factor(0.54) - 0.68).abs() < 1e-5);
        assert!((hero_zoom_factor(1.00) - 1.00).abs() < 1e-5);
        let mut fit_sf = view.starfield.clone();
        fit_sf.cam_zoom = 0.54;
        let fit_xform = StarfieldTransform::compute(canvas, &fit_sf);
        let rects: Vec<(ClusterEndpoint, Rect)> =
            fit_xform.node_rects.iter().map(|(&k, &r)| (k, r)).collect();
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                assert!(
                    !rects_intersect(rects[i].1, rects[j].1),
                    "Fit-zoom Starfield cards {:?} and {:?} overlapped: {:?} vs {:?}",
                    rects[i].0,
                    rects[j].0,
                    rects[i].1,
                    rects[j].1
                );
            }
        }
    }

    #[test]
    fn section_card_and_hero_faceplate_format_pluralized_bars_and_bpm_without_repetition() {
        let mut app = App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")));
        // Default starter Section has 4 bars @ 120 BPM.
        let view_4b = app.workspace_view(&AudioTelemetry::default());
        let sec_4b = view_4b
            .starfield
            .nodes
            .iter()
            .find(|n| n.rank == CausalRank::Score)
            .expect("starter Section present on Starfield");
        assert_eq!(sec_4b.summary_line, "4 bars · 120 BPM");
        assert_eq!(format_card_subtitle(sec_4b), "4 bars · 120 BPM");
        assert_eq!(format_hero_footer(sec_4b), "4 bars · 120 BPM");

        // Focus starter Section, set project tempo to 122 BPM, and scrub Bars down to 1 bar.
        let sec_ep = sec_4b.endpoint;
        let _ = app.pointer_click_node(sec_ep, false, false);
        app.apply(Action::SetTempo { bpm: 122.0 })
            .expect("set tempo to 122 BPM");
        let _ = app.pointer_open_context_radial(ContextRadialTarget::Node {
            endpoint: sec_ep,
            anchor: [0.0, 0.0],
        });
        let _ = app.pointer_scrub_radial_petal(0, -1.0, false);
        assert!(app.pointer_pop_or_close_radial());

        let view_1b = app.workspace_view(&AudioTelemetry::default());
        let sec_1b = view_1b
            .starfield
            .nodes
            .iter()
            .find(|n| n.rank == CausalRank::Score)
            .expect("starter Section present on Starfield");
        assert_eq!(sec_1b.summary_line, "1 bar · 122 BPM");
        assert_eq!(format_card_subtitle(sec_1b), "1 bar · 122 BPM");
        assert_eq!(format_hero_footer(sec_1b), "1 bar · 122 BPM");
        assert!(
            !format_card_subtitle(sec_1b).contains("Bars")
                && !format_hero_footer(sec_1b).contains("Bars"),
            "Section subtitle and Hero footer must never repeat 'Bars'"
        );
    }
}
