//! Co-emitted immediate-mode pointer hit-testing map (`HitMap`).
//!
//! Recorded directly alongside [`crate::display::DisplayList`] commands in the exact same
//! logical coordinate space, scissor clip stack, and 3-layer Z ordering (`Overlay > BaseFloat > Base`),
//! guaranteeing zero geometric drift between what is rendered and what pointer events hit.

use crate::display::Rect;
use cadence_app::view::prelude::{ChromeSlot, GroupId, LensHandle, NodeId, ProvenanceAction};
use cadence_app::ConfirmButton;
use std::f32::consts::TAU;

/// Angular comparison epsilon for annulus sweep checks.
const ANNULUS_ANGLE_EPS: f32 = 1e-5;
/// Coarse sample count bracketing all local minima along a quadratic Bézier distance curve.
const BEZIER_COARSE_SAMPLES: usize = 16;
/// Golden-section refinement iterations narrowing quadratic Bézier closest point to `< 1e-5` px.
const BEZIER_GOLDEN_ITERS: usize = 14;
/// Inverse golden ratio `(sqrt(5) - 1) / 2`.
const INV_PHI: f32 = 0.618_034;

/// Painter's-order Z layer for hit-testing (`Overlay > BaseFloat > Base`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HitLayer {
    Base = 0,
    BaseFloat = 1,
    Overlay = 2,
}

/// Typed interactive controls inside floating `Sheet` dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SheetControl {
    Card,
    Close,
    Tab(usize),
    Search,
    ScopeTab(usize),
    AuditionToggle,
    FilterRow(usize),
    FormRow(usize),
}

/// Typed interactive target emitted alongside visual geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitTarget {
    /// Workspace or Starfield node card.
    Node(NodeId),
    /// Collapsed Starfield voice/visual Group proxy card.
    FoldedGroup(GroupId),
    /// Clickable `− <Group>` fold chip on an unfolded translucent Group halo.
    GroupHaloFold(GroupId),
    /// Node input/output port dot (`is_output == true` for output port).
    Port {
        node: NodeId,
        port_index: u32,
        is_output: bool,
    },
    /// Bezier connection wire between two ports (stable wire identifier).
    Wire(u64),
    /// Floating unrolled arrangement ribbon pass span (`stage_index`).
    RibbonStage(usize),
    /// Corner moon satellite (`quadrant`: `0..4`, `index` within quadrant arc).
    CornerMoon { quadrant: u8, index: usize },
    /// Radial halo / sub-ring menu petal (`index` in active ring).
    RadialPetal(usize),
    /// Interactive handle or control inside the active Lens.
    LensHandle(LensHandle),
    /// Active Lens stage backdrop (absorbs pointer/wheel events so input never leaks to Starfield).
    LensStage,
    /// Sheet tab, list row, form control, or button.
    SheetControl(SheetControl),
    /// Confirm dialog button (`Accept`, `SaveAndContinue`, or `Cancel`).
    ConfirmAction(ConfirmButton),
    /// Anchored Inline Event Provenance card action (`Catch ⇧C`).
    ProvenanceAction(ProvenanceAction),
    /// Top or bottom chrome bar control.
    ChromeControl(ChromeSlot),
    /// Modal overlay backdrop scrim.
    ModalBackdrop,
    /// Open workspace / Starfield background sky.
    EmptySky,
}

/// Analytical 2D hit-test shape in logical viewport coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HitShape {
    Rect(Rect),
    Circle {
        center: [f32; 2],
        radius: f32,
    },
    AnnulusArc {
        center: [f32; 2],
        inner_r: f32,
        outer_r: f32,
        /// Start angle in radians (`atan2(dy, dx)` in screen-space Y-down coordinates).
        start_rad: f32,
        /// Positive angular sweep in radians (`>= TAU` covers the full annulus ring).
        sweep_rad: f32,
    },
    QuadBezier {
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        /// Half-width hit tolerance in logical pixels (`<= 0` never hits).
        half_tol: f32,
    },
}

impl HitShape {
    /// True when logical point `(x, y)` lies within this analytical shape.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        match *self {
            HitShape::Rect(r) => {
                !r.is_empty() && x >= r.x && x <= r.right() && y >= r.y && y <= r.bottom()
            }
            HitShape::Circle { center, radius } => {
                if !radius.is_finite() || radius <= 0.0 {
                    return false;
                }
                let dx = x - center[0];
                let dy = y - center[1];
                dx * dx + dy * dy <= radius * radius
            }
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => {
                if !inner_r.is_finite()
                    || !outer_r.is_finite()
                    || !start_rad.is_finite()
                    || !sweep_rad.is_finite()
                    || outer_r <= inner_r
                    || outer_r <= 0.0
                    || sweep_rad <= 0.0
                {
                    return false;
                }
                let dx = x - center[0];
                let dy = y - center[1];
                let dist_sq = dx * dx + dy * dy;
                let inner = inner_r.max(0.0);
                if dist_sq < inner * inner || dist_sq > outer_r * outer_r {
                    return false;
                }
                if sweep_rad >= TAU - ANNULUS_ANGLE_EPS {
                    return true;
                }
                let angle = dy.atan2(dx);
                let delta = (angle - start_rad).rem_euclid(TAU);
                delta <= sweep_rad + ANNULUS_ANGLE_EPS
            }
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            } => {
                if !half_tol.is_finite() || half_tol <= 0.0 {
                    return false;
                }
                // Fast convex-hull AABB reject padded by `half_tol`.
                let min_x = p0[0].min(p1[0]).min(p2[0]) - half_tol;
                let max_x = p0[0].max(p1[0]).max(p2[0]) + half_tol;
                let min_y = p0[1].min(p1[1]).min(p2[1]) - half_tol;
                let max_y = p0[1].max(p1[1]).max(p2[1]) + half_tol;
                if x < min_x || x > max_x || y < min_y || y > max_y {
                    return false;
                }
                quad_bezier_min_dist_sq(p0, p1, p2, [x, y]) <= half_tol * half_tol
            }
        }
    }

    /// Representative screen anchor `[x, y]` for this shape (center for rects/circles, midpoint for curves/arcs).
    pub fn anchor_point(&self) -> [f32; 2] {
        match *self {
            HitShape::Rect(r) => r.center(),
            HitShape::Circle { center, .. } => center,
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => {
                let r = (inner_r + outer_r) * 0.5;
                let mid_a = start_rad + sweep_rad * 0.5;
                [center[0] + r * mid_a.cos(), center[1] + r * mid_a.sin()]
            }
            HitShape::QuadBezier { p0, p1, p2, .. } => eval_quad_bezier(p0, p1, p2, 0.5),
        }
    }

    /// Minimum Euclidean distance (`>= 0.0`) from logical point `(x, y)` to this shape (`0.0` when inside).
    pub fn distance_to_point(&self, x: f32, y: f32) -> f32 {
        if !x.is_finite() || !y.is_finite() {
            return f32::INFINITY;
        }
        match *self {
            HitShape::Rect(r) => {
                if r.is_empty() {
                    return f32::INFINITY;
                }
                let dx = (r.x - x).max(0.0).max(x - r.right());
                let dy = (r.y - y).max(0.0).max(y - r.bottom());
                dx.hypot(dy)
            }
            HitShape::Circle { center, radius } => {
                if !radius.is_finite() || radius <= 0.0 {
                    return f32::INFINITY;
                }
                ((x - center[0]).hypot(y - center[1]) - radius).max(0.0)
            }
            HitShape::AnnulusArc { .. } => {
                if self.contains(x, y) {
                    0.0
                } else {
                    f32::INFINITY
                }
            }
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            } => {
                if !half_tol.is_finite() || half_tol <= 0.0 {
                    return f32::INFINITY;
                }
                (quad_bezier_min_dist_sq(p0, p1, p2, [x, y]).sqrt() - half_tol).max(0.0)
            }
        }
    }
}

/// Recorded hit region bound to its active scissor clip and painter's-order layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitRegion {
    pub target: HitTarget,
    pub shape: HitShape,
    pub clip: Rect,
    pub layer: HitLayer,
}

impl HitRegion {
    #[inline]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || self.clip.is_empty() {
            return false;
        }
        x >= self.clip.x
            && x <= self.clip.right()
            && y >= self.clip.y
            && y <= self.clip.bottom()
            && self.shape.contains(x, y)
    }
}

/// Immediate-mode hit-testing catalog cleared and populated alongside [`crate::display::DisplayList`].
#[derive(Clone, Debug, Default)]
pub struct HitMap {
    regions: Vec<HitRegion>,
}

impl HitMap {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            regions: Vec::with_capacity(cap),
        }
    }

    /// Clear all recorded hit regions while retaining allocated capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.regions.clear();
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.regions.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    #[inline]
    pub fn regions(&self) -> &[HitRegion] {
        &self.regions
    }

    /// Record a hit region clipped by `clip` on `layer`. Regions with an empty clip are ignored.
    pub fn push(&mut self, target: HitTarget, shape: HitShape, clip: Rect, layer: HitLayer) {
        if clip.is_empty() {
            return;
        }
        self.regions.push(HitRegion {
            target,
            shape,
            clip,
            layer,
        });
    }

    /// Deterministic top-most hit region query at logical coordinates `(x, y)`.
    pub fn hit_region(&self, x: f32, y: f32) -> Option<&HitRegion> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        for layer in [HitLayer::Overlay, HitLayer::BaseFloat, HitLayer::Base] {
            for region in self.regions.iter().rev() {
                if region.layer == layer && region.contains(x, y) {
                    return Some(region);
                }
            }
        }
        None
    }

    /// Deterministic top-most hit query at logical coordinates `(x, y)`.
    ///
    /// Layers resolve strictly `Overlay > BaseFloat > Base`; within the same layer, later
    /// recorded regions (topmost painter's order) win cleanly.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<HitTarget> {
        self.hit_region(x, y).map(|r| r.target)
    }

    /// Look up the topmost recorded [`HitRegion`] matching `target`.
    pub fn find_region(&self, target: HitTarget) -> Option<&HitRegion> {
        for layer in [HitLayer::Overlay, HitLayer::BaseFloat, HitLayer::Base] {
            for region in self.regions.iter().rev() {
                if region.layer == layer && region.target == target {
                    return Some(region);
                }
            }
        }
        None
    }

    /// Resolve the screen anchor `[x, y]` of `node`'s output (`is_output == true`) or input
    /// (`is_output == false`) port socket, falling back to the East/West edge of `HitTarget::Node(node)`.
    pub fn port_center(&self, node: NodeId, is_output: bool) -> Option<[f32; 2]> {
        for region in self.regions.iter().rev() {
            if let HitTarget::Port {
                node: nid,
                is_output: out,
                ..
            } = region.target
            {
                if nid == node && out == is_output {
                    return Some(region.shape.anchor_point());
                }
            }
        }
        self.find_region(HitTarget::Node(node))
            .map(|r| match r.shape {
                HitShape::Rect(rc) => {
                    if is_output {
                        [rc.right(), rc.center()[1]]
                    } else {
                        [rc.x, rc.center()[1]]
                    }
                }
                other => other.anchor_point(),
            })
    }

    /// Magnetic port/node snap query within `snap_radius_px` (`+18.0 px`) of `(x, y)` for
    /// drag-to-patch cable authoring, excluding `source_node` and returning `(target_node, snap_anchor)`.
    pub fn find_magnetic_patch_target(
        &self,
        source_node: NodeId,
        source_is_output: bool,
        x: f32,
        y: f32,
        snap_radius_px: f32,
    ) -> Option<(NodeId, [f32; 2])> {
        if !x.is_finite() || !y.is_finite() || !snap_radius_px.is_finite() || snap_radius_px < 0.0 {
            return None;
        }
        let mut best: Option<(f32, f32, NodeId)> = None;
        for region in self.regions.iter().rev() {
            if region.layer == HitLayer::Overlay || region.clip.is_empty() {
                continue;
            }
            let padded_clip = region.clip.expand(snap_radius_px);
            if x < padded_clip.x
                || x > padded_clip.right()
                || y < padded_clip.y
                || y > padded_clip.bottom()
            {
                continue;
            }
            let cand_node = match region.target {
                HitTarget::Port { node, .. } if node != source_node => node,
                HitTarget::Node(node) if node != source_node => node,
                _ => continue,
            };
            let shape_dist = region.shape.distance_to_point(x, y);
            if shape_dist > snap_radius_px {
                continue;
            }
            let jack_dist = self
                .port_center(cand_node, !source_is_output)
                .map_or(shape_dist, |[jx, jy]| (x - jx).hypot(y - jy));
            let is_better = match best {
                None => true,
                Some((best_shape, best_jack, _)) => {
                    (shape_dist + 1e-4 < best_shape)
                        || ((shape_dist - best_shape).abs() <= 1e-4 && jack_dist < best_jack)
                }
            };
            if is_better {
                best = Some((shape_dist, jack_dist, cand_node));
            }
        }
        let (_, _, target_node) = best?;
        let anchor = self
            .port_center(target_node, !source_is_output)
            .unwrap_or([x, y]);
        Some((target_node, anchor))
    }

    /// Return all matching targets at `(x, y)` ordered strictly top-to-bottom (`Overlay > BaseFloat > Base`,
    /// reverse emission order within each layer).
    pub fn hit_test_all(&self, x: f32, y: f32) -> Vec<HitTarget> {
        if !x.is_finite() || !y.is_finite() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for layer in [HitLayer::Overlay, HitLayer::BaseFloat, HitLayer::Base] {
            for region in self.regions.iter().rev() {
                if region.layer == layer && region.contains(x, y) {
                    out.push(region.target);
                }
            }
        }
        out
    }
}

/// Evaluate quadratic Bézier `(p0, p1, p2)` at parameter `t` in `[0.0, 1.0]`.
#[inline]
pub fn eval_quad_bezier(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    [
        u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
        u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
    ]
}

/// Minimum squared Euclidean distance from point `pt` to quadratic Bézier `(p0, p1, p2)` for `t ∈ [0, 1]`.
fn quad_bezier_min_dist_sq(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], pt: [f32; 2]) -> f32 {
    let eval_dist_sq = |t: f32| -> f32 {
        let [bx, by] = eval_quad_bezier(p0, p1, p2, t);
        let dx = bx - pt[0];
        let dy = by - pt[1];
        dx * dx + dy * dy
    };

    // Coarse bracket finds the basin of every local minimum (degree-4 polynomial has <= 2).
    let mut best_t = 0.0_f32;
    let mut best_d = eval_dist_sq(0.0);
    for i in 1..=BEZIER_COARSE_SAMPLES {
        let t = i as f32 / BEZIER_COARSE_SAMPLES as f32;
        let d = eval_dist_sq(t);
        if d < best_d {
            best_d = d;
            best_t = t;
        }
    }

    // Golden-section local refinement inside `[best_t - step, best_t + step]`.
    let step = 1.0 / BEZIER_COARSE_SAMPLES as f32;
    let mut lo = (best_t - step).max(0.0);
    let mut hi = (best_t + step).min(1.0);
    for _ in 0..BEZIER_GOLDEN_ITERS {
        let m1 = hi - (hi - lo) * INV_PHI;
        let m2 = lo + (hi - lo) * INV_PHI;
        let d1 = eval_dist_sq(m1);
        let d2 = eval_dist_sq(m2);
        if d1 < d2 {
            hi = m2;
            if d1 < best_d {
                best_d = d1;
            }
        } else {
            lo = m1;
            if d2 < best_d {
                best_d = d2;
            }
        }
    }
    best_d.min(eval_dist_sq(0.5 * (lo + hi)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    #[test]
    fn hit_map_respects_layers_reverse_painters_order_and_clips() {
        let mut map = HitMap::default();
        let full = Rect::new(0.0, 0.0, 800.0, 600.0);
        let clip_left = Rect::new(0.0, 0.0, 150.0, 600.0);

        // Two overlapping base rects: later emission wins.
        map.push(
            HitTarget::EmptySky,
            HitShape::Rect(full),
            full,
            HitLayer::Base,
        );
        map.push(
            HitTarget::RibbonStage(0),
            HitShape::Rect(Rect::new(100.0, 50.0, 120.0, 40.0)),
            clip_left, // Clipped at x = 150!
            HitLayer::Base,
        );
        // BaseFloat circle overlaps x=120..140.
        map.push(
            HitTarget::CornerMoon {
                quadrant: 0,
                index: 1,
            },
            HitShape::Circle {
                center: [130.0, 70.0],
                radius: 16.0,
            },
            full,
            HitLayer::BaseFloat,
        );
        // Overlay petal sits on top even if emitted before another Base region!
        map.push(
            HitTarget::RadialPetal(3),
            HitShape::AnnulusArc {
                center: [130.0, 70.0],
                inner_r: 4.0,
                outer_r: 30.0,
                start_rad: -FRAC_PI_2,
                sweep_rad: PI,
            },
            full,
            HitLayer::Overlay,
        );
        // Later Base rect does NOT beat BaseFloat or Overlay.
        map.push(
            HitTarget::ChromeControl(ChromeSlot::ClearClips),
            HitShape::Rect(Rect::new(100.0, 50.0, 120.0, 40.0)),
            full,
            HitLayer::Base,
        );

        // Inside Overlay arc right half (angle = 0, r = 10 -> inside [-pi/2, +pi/2]): Overlay wins!
        assert_eq!(map.hit_test(140.0, 70.0), Some(HitTarget::RadialPetal(3)));

        // Left side of circle (angle = PI, outside [-pi/2, +pi/2] arc): BaseFloat wins over Base!
        assert_eq!(
            map.hit_test(120.0, 70.0),
            Some(HitTarget::CornerMoon {
                quadrant: 0,
                index: 1
            })
        );

        // Inside clipped-out half of RibbonStage(0) (x = 180 > 150): RibbonStage(0) is clipped, ChromeControl hits.
        assert_eq!(
            map.hit_test(180.0, 70.0),
            Some(HitTarget::ChromeControl(ChromeSlot::ClearClips))
        );
        let stack = map.hit_test_all(180.0, 70.0);
        assert_eq!(
            stack,
            vec![
                HitTarget::ChromeControl(ChromeSlot::ClearClips),
                HitTarget::EmptySky
            ]
        );

        // Inside unclipped half of RibbonStage(0) (x = 105, y = 70): ChromeControl was emitted after RibbonStage(0).
        let stack_left = map.hit_test_all(105.0, 70.0);
        assert_eq!(
            stack_left,
            vec![
                HitTarget::ChromeControl(ChromeSlot::ClearClips),
                HitTarget::RibbonStage(0),
                HitTarget::EmptySky
            ]
        );

        // NaN coordinates safely return None.
        assert_eq!(map.hit_test(f32::NAN, 70.0), None);
    }

    #[test]
    fn hit_shape_quad_bezier_measures_exact_curve_tolerance() {
        // Symmetric arch from (0, 100) through control (100, 0) to (200, 100).
        // Exact midpoint at t = 0.5 is (100, 50).
        let wire = HitShape::QuadBezier {
            p0: [0.0, 100.0],
            p1: [100.0, 0.0],
            p2: [200.0, 100.0],
            half_tol: 9.0,
        };
        assert!(wire.contains(100.0, 50.0));
        assert!(wire.contains(100.0, 58.5));
        assert!(wire.contains(100.0, 41.5));
        assert!(!wire.contains(100.0, 62.0));
        assert!(!wire.contains(100.0, 35.0));
        // Control point (100, 0) is NOT on the curve (distance = 50px).
        assert!(!wire.contains(100.0, 0.0));
        // Endpoints within tolerance hit cleanly.
        assert!(wire.contains(0.0, 104.0));
        assert!(wire.contains(203.0, 100.0));
    }
}
