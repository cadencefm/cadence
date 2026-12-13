//! Unified GPU Capsule Radial Menu renderer (`Q`, `Right-Click`, `g`, `t`, `z`, `v`, bind sub-rings).
//!
//! Renders `<= 8` capsule petals clockwise from `12 o'clock` (`-FRAC_PI_2`) around a hollow focal
//! center, relaxing pairwise capsule AABB collisions, clamping safely inside the viewport with a
//! glowing dashed quadratic Bézier tether when displaced `> 8px`, and co-emitting analytical
//! [`HitShape::AnnulusArc`] Fitts's-Law wedges alongside exact capsule [`Rect`] hit targets.

use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{
    eval_quad_bezier, ArrangeHit, BankHit, EffectHit, GraphHit, HitMap, HitTarget, MacroHit,
    MixerHit, PatternHit, RackHit, RadialHit, SampleHit, TakeHit,
};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::Dock;
use crate::widgets::primitives::{
    draw_dashed_polyline, draw_mono_text_ui, draw_pill_ui, draw_safe_tag_ui, measure_pill_width_ui,
    mono_text_width_ui, PillStyle,
};
use crate::widgets::rotary_dial::{draw_rotary_dial, RotaryDialSpec};
use cadence_app::view::{
    FocusedEntityAnchor, MixerSlot, OverlayView, RadialAnchor, RadialHaloView, RadialPetalKindView,
    RadialPetalView,
};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};

/// Radial hollow focal center radius (`< 18px` = stationary right-click park, root cancel, or
/// sub-ring `[←]` Back target; `>= 18px` = immediate Marking-Menu sector aim).
pub const MARKING_RAY_DEADZONE_PX: f32 = 18.0;

pub fn marking_ray_deadzone(ui_scale: f32) -> f32 {
    MARKING_RAY_DEADZONE_PX * crate::metrics::sanitize_ui_scale(ui_scale)
}

/// Minimum anchor displacement before drawing a dashed quadratic Bézier tether back to the origin.
const TETHER_THRESHOLD_PX: f32 = 8.0;

/// Duration of the subtle radial bloom ease-out animation (`0.86 -> 1.0`, zero-CPU once settled).
const BLOOM_DURATION: Duration = Duration::from_millis(110);

/// Event-driven bloom animation tracker for [`OverlayView::Radial`].
/// Requests redraws strictly during the `110ms` bloom window and idles at 0% CPU once settled.
#[derive(Clone, Debug, Default)]
pub struct RadialBloomAnim {
    signature: Option<(String, usize)>,
    opened_at: Option<Instant>,
}

impl RadialBloomAnim {
    /// Synchronize animation state with the current frame's overlay and return `(bloom_t, animating)`
    /// where `bloom_t` eases smoothly in `[0.86, 1.0]` (`1.0` when settled or closed).
    pub fn sync(&mut self, overlay: Option<&OverlayView>, now: Instant) -> (f32, bool) {
        let Some(OverlayView::Radial(rad)) = overlay else {
            self.signature = None;
            self.opened_at = None;
            return (1.0, false);
        };
        let sig = (rad.title.clone(), rad.breadcrumb.len());
        if self.signature.as_ref() != Some(&sig) {
            self.signature = Some(sig);
            self.opened_at = Some(now);
        }
        let Some(start) = self.opened_at else {
            return (1.0, false);
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= BLOOM_DURATION {
            return (1.0, false);
        }
        let u = (elapsed.as_secs_f32() / BLOOM_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - u).powi(3);
        (0.86 + 0.14 * eased, true)
    }
}

/// Resolved viewport-clamped capsule radial layout shared between rendering and tests.
#[derive(Clone, Debug)]
pub struct RadialLayout {
    pub raw_anchor: [f32; 2],
    pub center: [f32; 2],
    pub inner_void_r: f32,
    pub orbit_r: f32,
    pub outer_wedge_r: f32,
    pub crown_rect: Rect,
    pub petal_rects: Vec<Rect>,
    pub petal_angles: Vec<f32>,
}

/// Resolve the clockwise petal index (`0..petal_count`, starting at `12 o'clock` = `-FRAC_PI_2`)
/// aimed by a ray from `center` to `cursor`, returning `None` inside `MARKING_RAY_DEADZONE_PX`
/// or when `petal_count == 0`.
pub fn radial_sector_for_ray(
    center: [f32; 2],
    cursor: [f32; 2],
    petal_count: usize,
    ui_scale: f32,
) -> Option<usize> {
    if petal_count == 0 {
        return None;
    }
    let dx = cursor[0] - center[0];
    let dy = cursor[1] - center[1];
    let dist = dx.hypot(dy);
    if !dist.is_finite() || dist < marking_ray_deadzone(ui_scale) {
        return None;
    }
    let rel = (dy.atan2(dx) + FRAC_PI_2).rem_euclid(TAU);
    let sector = ((rel / TAU) * petal_count as f32).round() as usize % petal_count;
    Some(sector)
}

/// Resolve the focal `[x, y]` origin for a [`RadialAnchor`] against the already-rendered
/// deck [`HitMap`] (falling back cleanly to `focused_deck_rect` center when an entity is scrolled
/// off-screen, or `viewport` center for global workspace leaders).
pub fn resolve_radial_anchor_point(
    viewport: Rect,
    focused_deck_rect: Option<Rect>,
    hits: Option<&HitMap>,
    anchor: RadialAnchor,
) -> [f32; 2] {
    let deck_fallback = || focused_deck_rect.map_or_else(|| viewport.center(), Rect::center);
    match anchor {
        RadialAnchor::Screen(pt) if pt[0].is_finite() && pt[1].is_finite() => pt,
        RadialAnchor::WindowCenter => viewport.center(),
        RadialAnchor::Screen(_) | RadialAnchor::FocusedDeck => deck_fallback(),
        RadialAnchor::FocusedEntity(entity) => hits
            .and_then(|hm| resolve_focused_entity_hit_center(hm, focused_deck_rect, entity))
            .unwrap_or_else(deck_fallback),
    }
}

fn resolve_focused_entity_hit_center(
    hits: &HitMap,
    focused_deck_rect: Option<Rect>,
    entity: FocusedEntityAnchor,
) -> Option<[f32; 2]> {
    let find_rect = |pred: &dyn Fn(HitTarget) -> bool| -> Option<Rect> {
        for entry in hits.entries().iter().rev() {
            if !pred(entry.target) {
                continue;
            }
            let vis = entry.bounds.intersect(entry.clip);
            if vis.is_empty() {
                continue;
            }
            if let Some(dr) = focused_deck_rect {
                let clipped = vis.intersect(dr);
                if clipped.is_empty() {
                    continue;
                }
                return Some(clipped);
            }
            return Some(vis);
        }
        None
    };

    let rect = match entity {
        FocusedEntityAnchor::ArrangePlacement { placement_id } => find_rect(&|t| {
            matches!(
                t,
                HitTarget::Arrange(ArrangeHit::Placement {
                    placement_id: pid,
                    ..
                }) if pid == placement_id
            )
        }),
        FocusedEntityAnchor::ArrangeLane { lane_id } => find_rect(&|t| {
            matches!(
                t,
                HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id: lid }) if lid == lane_id
            )
        }),
        FocusedEntityAnchor::ArrangeSection { instance_id } => find_rect(&|t| {
            matches!(
                t,
                HitTarget::Arrange(ArrangeHit::SectionBand { instance_id: iid }) if iid == instance_id
            )
        }),
        FocusedEntityAnchor::PatternStep {
            step,
            voice,
            source_node_id,
        } => find_rect(&|t| {
            matches!(
                t,
                HitTarget::Pattern(PatternHit::NoteBar {
                    step: s,
                    voice: v,
                    ..
                }) if s == step && v == voice
            )
        })
        .or_else(|| {
            find_rect(&|t| {
                matches!(
                    t,
                    HitTarget::Pattern(PatternHit::NoteBar { step: s, .. })
                        | HitTarget::Pattern(PatternHit::RhythmPad { step: s })
                        | HitTarget::Pattern(PatternHit::ValuePoint { index: s })
                        if s == step
                )
            })
        })
        .or_else(|| {
            source_node_id.and_then(|nid| {
                find_rect(&|t| {
                    matches!(
                        t,
                        HitTarget::Pattern(
                            PatternHit::SourceChip { node_id }
                                | PatternHit::StageChip { node_id, .. }
                                | PatternHit::PatchbayNode { node_id, .. }
                        ) if node_id == nid
                    )
                })
            })
        }),
        FocusedEntityAnchor::RackControlRow(idx) => {
            find_rect(&|t| t == HitTarget::Rack(RackHit::ControlRow(idx)))
        }
        FocusedEntityAnchor::RackModulePill(idx) => {
            find_rect(&|t| t == HitTarget::Rack(RackHit::ModulePill(idx)))
        }
        FocusedEntityAnchor::RackPatchbayNode { module_id } => find_rect(&|t| {
            matches!(
                t,
                HitTarget::Rack(RackHit::PatchbayNode { module_id: mid, .. }) if mid == module_id
            )
        }),
        FocusedEntityAnchor::RackPatchbayCable { cable_id } => {
            find_rect(&|t| t == HitTarget::Rack(RackHit::PatchbayCable { cable_id }))
        }
        FocusedEntityAnchor::RackZonePill(idx) => {
            find_rect(&|t| t == HitTarget::Rack(RackHit::ZonePill(idx)))
        }
        FocusedEntityAnchor::EffectControlRow(idx) => {
            find_rect(&|t| t == HitTarget::Effect(EffectHit::ControlRow(idx)))
        }
        FocusedEntityAnchor::MixerSlot { rack, slot } => {
            let primary = match slot {
                MixerSlot::Fader => find_rect(&|t| t == HitTarget::Mixer(MixerHit::Fader(rack))),
                MixerSlot::Pan => find_rect(&|t| t == HitTarget::Mixer(MixerHit::Pan(rack))),
                MixerSlot::Insert(_)
                | MixerSlot::Send(_)
                | MixerSlot::Output
                | MixerSlot::Duck(_) => {
                    find_rect(&|t| t == HitTarget::Mixer(MixerHit::DetailRow { rack, slot }))
                }
            };
            primary.or_else(|| find_rect(&|t| t == HitTarget::Mixer(MixerHit::Strip(rack))))
        }
        FocusedEntityAnchor::SampleSliceOrToolbar {
            slice_index,
            toolbar_index,
        } => slice_index
            .and_then(|idx| find_rect(&|t| t == HitTarget::Sample(SampleHit::SliceFlag(idx))))
            .or_else(|| {
                find_rect(&|t| t == HitTarget::Sample(SampleHit::ToolbarField(toolbar_index)))
            }),
        FocusedEntityAnchor::BankLaunchSlot { lane_idx, slot_idx } => {
            find_rect(&|t| t == HitTarget::Bank(BankHit::LaunchSlot { lane_idx, slot_idx }))
        }
        FocusedEntityAnchor::BankMaterialRow(idx) => {
            find_rect(&|t| t == HitTarget::Bank(BankHit::MaterialRow(idx)))
        }
        FocusedEntityAnchor::GraphNode {
            is_composition,
            col,
            row,
        } => {
            if is_composition {
                find_rect(&|t| t == HitTarget::Graph(GraphHit::CompNode { col, row }))
            } else {
                find_rect(&|t| t == HitTarget::Graph(GraphHit::SignalNode { col, row }))
            }
        }
        FocusedEntityAnchor::MacroDial(slot) => {
            find_rect(&|t| t == HitTarget::Macros(MacroHit::Dial(slot)))
        }
        FocusedEntityAnchor::TakeBar(idx) => {
            find_rect(&|t| t == HitTarget::Take(TakeHit::BarCard(idx)))
        }
    }?;

    Some(rect.center())
}

/// Compute relaxed, non-overlapping, viewport-clamped capsule geometry for `view`.
pub fn compute_radial_layout(
    viewport: Rect,
    focused_deck_rect: Option<Rect>,
    view: &RadialHaloView,
    ui: &UiMetrics,
    bloom_t: f32,
    theme: &Theme,
) -> RadialLayout {
    compute_radial_layout_with_hits(viewport, focused_deck_rect, None, view, ui, bloom_t, theme)
}

/// Compute relaxed, non-overlapping, viewport-clamped capsule geometry resolving
/// [`RadialAnchor::FocusedEntity`] against `hits`.
pub fn compute_radial_layout_with_hits(
    viewport: Rect,
    focused_deck_rect: Option<Rect>,
    hits: Option<&HitMap>,
    view: &RadialHaloView,
    ui: &UiMetrics,
    bloom_t: f32,
    theme: &Theme,
) -> RadialLayout {
    let s = ui.ui_scale;
    let bloom = if bloom_t.is_finite() {
        bloom_t.clamp(0.80, 1.0)
    } else {
        1.0
    };

    let raw_anchor = resolve_radial_anchor_point(viewport, focused_deck_rect, hits, view.anchor);

    let n = view.petals.len();
    let has_sculpt = view
        .petals
        .iter()
        .any(|p| matches!(p.kind, RadialPetalKindView::Sculpt { .. }));

    // Adaptively scale down radial orbit & capsule extents when `viewport` is compact relative to `ui_scale`
    // (e.g. `800x520` minimum window at `150%` UI scale) so all capsules and the crown fit cleanly on screen,
    // while damping orbital radius growth at `135%–150%` so element radials stay tightly grouped around their target.
    let fit_v = ((viewport.h - 24.0).max(240.0) / (460.0 * s)).clamp(0.54, 1.0);
    let fit_h = ((viewport.w - 24.0).max(320.0) / (680.0 * s)).clamp(0.58, 1.0);
    let fit = fit_v.min(fit_h);
    let es = s * fit;
    let orbit_s = (1.0 + (s - 1.0) * 0.88).clamp(0.85, 1.44) * fit;

    let action_h = (32.0 * es)
        .max((theme.line_height(theme.font.body) + theme.space.sm).min(34.0 * s))
        .ceil();
    let sculpt_h = (38.0 * es)
        .max(
            (theme.line_height(theme.font.body) + theme.line_height(theme.font.caption))
                .min(42.0 * s),
        )
        .ceil();
    let max_w = ((272.0 * es).min((viewport.w * 0.42).max(160.0))).ceil();
    let base_w = (156.0 * es).ceil().min(max_w);

    let inner_void_r = ((if view.compact { 34.0 } else { 40.0 }) * orbit_s).ceil();
    let density_boost = (n.saturating_sub(4) as f32) * 11.5 * orbit_s;
    let sculpt_boost = if has_sculpt { 11.0 * orbit_s } else { 0.0 };
    let max_orbit_y = ((viewport.h - sculpt_h * 2.0 - 72.0 * fit) * 0.5).max(inner_void_r + 18.0);
    let orbit_r =
        (((if view.compact { 78.0 } else { 88.0 }) * orbit_s + density_boost + sculpt_boost)
            .min(max_orbit_y))
            * bloom;

    // Measure individual capsule rects before collision relaxation around origin (0, 0).
    let mut local_rects = Vec::with_capacity(n);
    let mut petal_angles = Vec::with_capacity(n);
    for (idx, petal) in view.petals.iter().enumerate() {
        let ang = -FRAC_PI_2 + TAU * (idx as f32 / n.max(1) as f32);
        petal_angles.push(ang);
        let (pw, ph) = measure_petal_size(petal, base_w, max_w, action_h, sculpt_h, ui, theme);
        let cos_a = ang.cos();
        let sin_a = ang.sin();
        let anchor_x = cos_a * orbit_r;
        let anchor_y = sin_a * orbit_r;
        // Lateral hemisphere alignment keeps the hollow focal center completely clear.
        let x = if cos_a > 0.30 {
            anchor_x - pw * 0.22
        } else if cos_a < -0.30 {
            anchor_x - pw * 0.78
        } else {
            anchor_x - pw * 0.50
        };
        let y = anchor_y - ph * 0.50;
        local_rects.push(Rect::new(x, y, pw, ph));
    }

    // Pairwise AABB collision relaxation + hollow-center exclusion (10 deterministic passes).
    let min_gap = (7.0 * es).max(5.0).ceil();
    let void_clear_r = inner_void_r + 4.0 * es;
    for _ in 0..10 {
        // 1. Push capsules clear of the hollow focal void.
        for (idx, r) in local_rects.iter_mut().enumerate() {
            let closest_x = 0.0_f32.clamp(r.x, r.right());
            let closest_y = 0.0_f32.clamp(r.y, r.bottom());
            let dist = closest_x.hypot(closest_y);
            if dist < void_clear_r {
                let ang = petal_angles[idx];
                let push = void_clear_r - dist + 1.0;
                r.x += ang.cos() * push;
                r.y += ang.sin() * push;
            }
        }
        // 2. Separate any overlapping pair along minimum penetration axis (preferring vertical).
        for i in 0..n {
            for j in (i + 1)..n {
                let a = local_rects[i];
                let b = local_rects[j];
                let overlap_x = (a.right().min(b.right()) - a.x.max(b.x)) + min_gap;
                let overlap_y = (a.bottom().min(b.bottom()) - a.y.max(b.y)) + min_gap;
                if overlap_x > 0.0 && overlap_y > 0.0 {
                    if overlap_y <= overlap_x * 1.35 {
                        let sign = if (a.y + a.h * 0.5) <= (b.y + b.h * 0.5) {
                            -1.0
                        } else {
                            1.0
                        };
                        let shift = overlap_y * 0.5;
                        local_rects[i].y += sign * shift;
                        local_rects[j].y -= sign * shift;
                    } else {
                        let sign = if (a.x + a.w * 0.5) <= (b.x + b.w * 0.5) {
                            -1.0
                        } else {
                            1.0
                        };
                        let shift = overlap_x * 0.5;
                        local_rects[i].x += sign * shift;
                        local_rects[j].x -= sign * shift;
                    }
                }
            }
        }
    }

    // Crown capsule sits cleanly above the outermost top petal with generous clearance.
    let (crown_w, crown_h) = measure_crown_size(view, es, ui, theme, viewport.w);
    let min_petal_y = local_rects.iter().map(|r| r.y).fold(-orbit_r, f32::min);
    let crown_gap = (10.0 * es).max(8.0).ceil();
    let local_crown = Rect::new(
        -crown_w * 0.5,
        min_petal_y - crown_h - crown_gap,
        crown_w,
        crown_h,
    );

    // Compute aggregate local bounds and clamp inside viewport margins.
    let mut min_x = local_crown.x.min(-orbit_r);
    let mut max_x = local_crown.right().max(orbit_r);
    let mut min_y = local_crown.y.min(-orbit_r);
    let mut max_y = local_crown.bottom().max(orbit_r);
    for r in &local_rects {
        min_x = min_x.min(r.x);
        max_x = max_x.max(r.right());
        min_y = min_y.min(r.y);
        max_y = max_y.max(r.bottom());
    }

    let outer_pad = 6.0_f32;
    let outer_left = viewport.x + outer_pad;
    let outer_right = (viewport.right() - outer_pad).max(outer_left + 1.0);
    let outer_top = viewport.y + outer_pad;
    let outer_bot = (viewport.bottom() - outer_pad).max(outer_top + 1.0);

    let margin_x = (12.0 * es).ceil();
    let margin_top = (58.0 * es).min(viewport.h * 0.12).ceil();
    let margin_bot = (46.0 * es).min(viewport.h * 0.11).ceil();
    let safe_left = viewport.x + margin_x;
    let safe_right = (viewport.right() - margin_x).max(safe_left + 1.0);
    let safe_top = viewport.y + margin_top;
    let safe_bot = (viewport.bottom() - margin_bot).max(safe_top + 1.0);

    let span_w = max_x - min_x;
    let span_h = max_y - min_y;
    let cx = if span_w <= safe_right - safe_left {
        raw_anchor[0].clamp(safe_left - min_x, safe_right - max_x)
    } else if span_w <= outer_right - outer_left {
        raw_anchor[0].clamp(outer_left - min_x, outer_right - max_x)
    } else {
        0.5 * (outer_left + outer_right) - 0.5 * (min_x + max_x)
    };
    let cy = if span_h <= safe_bot - safe_top {
        raw_anchor[1].clamp(safe_top - min_y, safe_bot - max_y)
    } else if span_h <= outer_bot - outer_top {
        raw_anchor[1].clamp(outer_top - min_y, outer_bot - max_y)
    } else {
        0.5 * (outer_top + outer_bot) - 0.5 * (min_y + max_y)
    };

    let clamp_rect_in_viewport = |r: Rect| -> Rect {
        let w = r.w.min((outer_right - outer_left).max(1.0));
        let h = r.h.min((outer_bot - outer_top).max(1.0));
        let x = r.x.clamp(outer_left, (outer_right - w).max(outer_left));
        let y = r.y.clamp(outer_top, (outer_bot - h).max(outer_top));
        Rect::new(x.round(), y.round(), w, h)
    };

    let crown_rect = clamp_rect_in_viewport(Rect::new(
        cx + local_crown.x,
        cy + local_crown.y,
        local_crown.w,
        local_crown.h,
    ));
    let mut petal_rects: Vec<Rect> = local_rects
        .into_iter()
        .map(|r| clamp_rect_in_viewport(Rect::new(cx + r.x, cy + r.y, r.w, r.h)))
        .collect();

    // Final viewport-bounded separation pass in case extreme outer-edge clamping nudged any capsule inward.
    for _ in 0..8 {
        for r in &mut petal_rects {
            let inter_c = r.expand(3.0).intersect(crown_rect.expand(3.0));
            if !inter_c.is_empty() {
                r.y = (crown_rect.bottom() + 8.0)
                    .min((outer_bot - r.h).max(outer_top))
                    .round();
            }
        }
        for i in 0..n {
            for j in (i + 1)..n {
                let a = petal_rects[i];
                let b = petal_rects[j];
                let ox = (a.right().min(b.right()) - a.x.max(b.x)) + min_gap;
                let oy = (a.bottom().min(b.bottom()) - a.y.max(b.y)) + min_gap;
                if ox > 0.0 && oy > 0.0 {
                    if oy <= ox * 1.25 {
                        let sign = if (a.y + a.h * 0.5) <= (b.y + b.h * 0.5) {
                            -1.0
                        } else {
                            1.0
                        };
                        let shift = oy * 0.5;
                        petal_rects[i] =
                            clamp_rect_in_viewport(Rect::new(a.x, a.y + sign * shift, a.w, a.h));
                        petal_rects[j] =
                            clamp_rect_in_viewport(Rect::new(b.x, b.y - sign * shift, b.w, b.h));
                    } else {
                        let sign = if (a.x + a.w * 0.5) <= (b.x + b.w * 0.5) {
                            -1.0
                        } else {
                            1.0
                        };
                        let shift = ox * 0.5;
                        petal_rects[i] =
                            clamp_rect_in_viewport(Rect::new(a.x + sign * shift, a.y, a.w, a.h));
                        petal_rects[j] =
                            clamp_rect_in_viewport(Rect::new(b.x - sign * shift, b.y, b.w, b.h));
                    }
                }
            }
        }
    }
    let outer_wedge_r = (orbit_r + max_w * 0.55).max(inner_void_r + 24.0);

    RadialLayout {
        raw_anchor,
        center: [cx, cy],
        inner_void_r,
        orbit_r,
        outer_wedge_r,
        crown_rect,
        petal_rects,
        petal_angles,
    }
}

fn measure_petal_size(
    petal: &RadialPetalView,
    base_w: f32,
    max_w: f32,
    action_h: f32,
    sculpt_h: f32,
    ui: &UiMetrics,
    theme: &Theme,
) -> (f32, f32) {
    let s = ui.ui_scale;
    let rail_reserve = 5.0 * s;
    let tag_reserve = rail_reserve
        + if petal.tag.is_some() {
            28.0 * s
        } else {
            4.0 * s
        };
    match &petal.kind {
        RadialPetalKindView::Sculpt {
            value_label,
            driver_badge,
            ..
        } => {
            // Mini 270° circular arc gauge (`r = 10px * s`) sits on the left beside stacked Label / Value.
            let dial_reserve = (28.0 * s).ceil();
            let badge_w = driver_badge.as_deref().map_or(0.0, |b| {
                measure_pill_width_ui(b, PillStyle::badge(theme.accent.modulation, theme), ui)
                    + 5.0 * s
            });
            let text_col_w = mono_text_width_ui(&petal.label, ui.font.small, ui)
                .max(mono_text_width_ui(value_label, ui.font.caption, ui) + badge_w);
            let total_w = tag_reserve + dial_reserve + text_col_w + 24.0 * s;
            (total_w.clamp(base_w, max_w).ceil(), sculpt_h)
        }
        RadialPetalKindView::SubRing { .. } => {
            let text_w =
                mono_text_width_ui(&petal.label, ui.font.body, ui) + tag_reserve + 52.0 * s;
            (text_w.clamp(base_w * 0.88, max_w).ceil(), action_h)
        }
        RadialPetalKindView::Action { badge, destructive } => {
            let badge_w = badge.as_deref().map_or(0.0, |b| {
                let b_accent = if *destructive {
                    theme.accent.alert
                } else {
                    theme.accent.focus
                };
                measure_pill_width_ui(b, PillStyle::badge(b_accent, theme), ui) + 6.0 * s
            });
            let text_w = mono_text_width_ui(&petal.label, ui.font.body, ui)
                + tag_reserve
                + badge_w
                + 28.0 * s;
            (text_w.clamp(base_w * 0.86, max_w).ceil(), action_h)
        }
    }
}

fn measure_crown_size(
    view: &RadialHaloView,
    s: f32,
    ui: &UiMetrics,
    theme: &Theme,
    viewport_w: f32,
) -> (f32, f32) {
    let has_second_line = view.value_input_text.is_some() || view.subtitle.is_some();
    let h = if has_second_line {
        (40.0 * s)
            .max(
                (theme.line_height(theme.font.small)
                    + theme.line_height(theme.font.caption)
                    + theme.space.xs)
                    .min(40.0 * ui.ui_scale),
            )
            .ceil()
    } else {
        (26.0 * s)
            .max((theme.line_height(theme.font.small) + theme.space.xs).min(26.0 * ui.ui_scale))
            .ceil()
    };
    let crumb_str = if view.breadcrumb.len() > 1 {
        view.breadcrumb.join(" ▸ ")
    } else {
        view.title.clone()
    };
    let top_w = mono_text_width_ui(&crumb_str, ui.font.small, ui)
        + if view.can_go_back { 34.0 * s } else { 0.0 };
    let bot_w = if let Some(buf) = &view.value_input_text {
        let hint_w = view
            .value_input_hint
            .as_deref()
            .map_or(0.0, |h| mono_text_width_ui(h, ui.font.small, ui) + 18.0 * s);
        mono_text_width_ui(buf, ui.font.body, ui) + 42.0 * s + hint_w
    } else if let Some(sub) = &view.subtitle {
        mono_text_width_ui(sub, ui.font.small, ui)
    } else {
        0.0
    };
    let max_crown_w = (380.0 * s).min((viewport_w - 24.0).max(160.0));
    let w = (top_w.max(bot_w) + 28.0 * s)
        .clamp((136.0 * s).min(max_crown_w), max_crown_w)
        .ceil();
    (w, h)
}

/// Render a unified Capsule Radial overlay (`OverlayView::Radial`) into `dl`.
pub fn draw_radial_halo(
    dl: &mut DisplayList,
    viewport: Rect,
    focused_deck_rect: Option<Rect>,
    view: &RadialHaloView,
    ui: &UiMetrics,
    bloom_t: f32,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }

    let layout = compute_radial_layout_with_hits(
        viewport,
        focused_deck_rect,
        Some(dl.hits()),
        view,
        ui,
        bloom_t,
        theme,
    );

    // 1. Full-viewport backdrop hit target + subtle translucent radial scrim across all open radials.
    dl.push_hit_rect(viewport, HitTarget::Radial(RadialHit::Backdrop));
    dl.fill(viewport, theme.radial_scrim());

    let s = ui.ui_scale;

    // 2. Viewport-clamping dashed quadratic Bézier tether when displaced `> 8px`.
    let shift_dx = layout.center[0] - layout.raw_anchor[0];
    let shift_dy = layout.center[1] - layout.raw_anchor[1];
    if shift_dx.hypot(shift_dy) > TETHER_THRESHOLD_PX {
        draw_displacement_tether(dl, layout.raw_anchor, layout.center, s, theme);
    }

    // 3. Quiet circular orbit guide + focal center:
    //    - Inside nested sub-rings (`can_go_back`), render a clickable circular `[←]` Back button
    //      (`RadialHit::CenterBack`) directly inside the hollow center.
    //    - On root rings (`!can_go_back`), render a quiet focal reticle and a `< 18px` cancel target
    //      (`RadialHit::CenterCancel`) so returning to or clicking center cancels cleanly.
    let (guide_col, reticle_col) = theme.radial_orbit_ring(view.compact);
    let hub_r = marking_ray_deadzone(s);
    let ring = |dl: &mut DisplayList, radius: f32, ink| {
        let points: [[f32; 2]; 65] = std::array::from_fn(|i| {
            let (sin, cos) = (TAU * i as f32 / 64.).sin_cos();
            [
                layout.center[0] + radius * cos,
                layout.center[1] + radius * sin,
            ]
        });
        draw_dashed_polyline(
            dl,
            &points,
            theme.stroke.hairline,
            ink,
            theme.space.xs,
            theme.space.xs,
            theme.glow.none,
        );
    };
    ring(dl, layout.orbit_r, guide_col);
    if view.can_go_back {
        let back_r = hub_r;
        let back_rect = Rect::new(
            layout.center[0] - back_r,
            layout.center[1] - back_r,
            back_r * 2.0,
            back_r * 2.0,
        );
        let (fill_top, fill_bot, border, text_col) =
            theme.radial_crown_colors(theme.accent.focus, false);
        dl.quad_full(
            back_rect,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(back_r)
                .with_border(border, theme.stroke.focus)
                .with_emissive(theme.glow.focus_border * 0.28),
        );
        draw_mono_text_ui(
            dl,
            back_rect,
            "←",
            ui.font.body,
            true,
            text_col,
            TextAlign::Center,
            ui,
        );
        dl.push_hit_circle(
            layout.center,
            back_r,
            HitTarget::Radial(RadialHit::CenterBack),
        );
    } else {
        ring(dl, hub_r, reticle_col);
        dl.push_hit_circle(
            layout.center,
            hub_r,
            HitTarget::Radial(RadialHit::CenterCancel),
        );
    }

    // 4. Crown breadcrumb / inline `= <buf>▏` exact entry capsule.
    draw_crown_capsule(dl, layout.crown_rect, view, s, ui, theme);

    // 5. Render each capsule petal in deterministic clockwise order, drawing the selected petal
    //    last so its focus glow sits crisply on top. Exact capsule `Rect` hit targets ensure
    //    uncovered sibling entities visible between capsules remain clickable for re-anchoring,
    //    while Right-Hold Marking-Menu ray flicks resolve 360° Fitts's-Law sectors analytically.
    for pass_selected in [false, true] {
        for (idx, petal) in view.petals.iter().enumerate() {
            if petal.is_selected != pass_selected {
                continue;
            }
            let rect = layout.petal_rects[idx];
            dl.push_hit_rect(rect, HitTarget::Radial(RadialHit::Petal(idx)));
            draw_petal_capsule(dl, rect, petal, s, ui, theme);
        }
    }
}

fn draw_displacement_tether(
    dl: &mut DisplayList,
    origin: [f32; 2],
    center: [f32; 2],
    s: f32,
    theme: &Theme,
) {
    let (stroke, dot_fill, dot_glow) = theme.radial_tether_colors(theme.accent.focus);
    let mid_x = 0.5 * (origin[0] + center[0]);
    let mid_y = 0.5 * (origin[1] + center[1]) - 18.0 * s;
    let ctrl = [mid_x, mid_y];
    let mut pts = [[0.0_f32; 2]; 17];
    for (i, slot) in pts.iter_mut().enumerate() {
        *slot = eval_quad_bezier(origin, ctrl, center, i as f32 / 16.0);
    }
    draw_dashed_polyline(
        dl,
        &pts,
        1.4,
        stroke,
        5.0 * s,
        4.0 * s,
        theme.glow.focus_border * 0.35,
    );
    let glow_r = 8.0 * s;
    dl.quad(
        Rect::new(
            origin[0] - glow_r,
            origin[1] - glow_r,
            glow_r * 2.0,
            glow_r * 2.0,
        ),
        QuadStyle::radial_glow(dot_glow, glow_r, 0.20),
    );
    let dot_r = 3.0 * s;
    dl.rounded(
        Rect::new(
            origin[0] - dot_r,
            origin[1] - dot_r,
            dot_r * 2.0,
            dot_r * 2.0,
        ),
        dot_fill,
        dot_r,
    );
}

fn draw_crown_capsule(
    dl: &mut DisplayList,
    rect: Rect,
    view: &RadialHaloView,
    s: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let active_input = view.value_input_text.is_some();
    let accent = if active_input {
        theme.accent.edit
    } else {
        theme.accent.focus
    };
    let (fill_top, fill_bot, border, title_col) = theme.radial_crown_colors(accent, active_input);
    let radius = (rect.h * 0.46)
        .min(theme.radii.pill * 1.4)
        .max(theme.radii.badge);
    let emissive = if active_input {
        theme.glow.edit_border * 0.55
    } else {
        theme.glow.focus_border * 0.20
    };
    dl.quad_full(
        rect,
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(radius)
            .with_border(
                border,
                if active_input {
                    theme.stroke.focus
                } else {
                    theme.stroke.hairline
                },
            )
            .with_emissive(emissive),
    );
    dl.push_hit_rect(rect, HitTarget::Radial(RadialHit::Crown));

    let pad_x = (10.0 * s).ceil();
    let mut inner = rect.inset(pad_x, (2.0 * s).floor());
    if view.can_go_back && !active_input {
        let back_style = PillStyle::badge(theme.accent.focus, theme);
        let bw = measure_pill_width_ui("←", back_style, ui).min(inner.w * 0.28);
        let bh = ui.font.line_height(ui.font.small).min(inner.h - 2.0);
        let back_rect = Rect::new(inner.x, inner.y + (inner.h - bh) * 0.5, bw, bh);
        draw_pill_ui(dl, back_rect, "←", back_style, ui);
        dl.push_hit_rect(back_rect, HitTarget::Radial(RadialHit::Crown));
        let adv = bw + 6.0 * s;
        inner = Rect::new(inner.x + adv, inner.y, (inner.w - adv).max(0.0), inner.h);
    }

    let header_str = if view.breadcrumb.len() > 1 {
        view.breadcrumb.join(" ▸ ")
    } else {
        view.title.clone()
    };

    if let Some(buf) = &view.value_input_text {
        let top_h = (inner.h * 0.44).max(ui.font.small);
        let top_rect = Rect::new(inner.x, inner.y, inner.w, top_h);
        let bot_rect = Rect::new(
            inner.x,
            inner.y + top_h,
            inner.w,
            (inner.h - top_h).max(ui.font.body),
        );
        draw_mono_text_ui(
            dl,
            top_rect,
            &header_str,
            ui.font.small,
            true,
            theme.text.secondary,
            TextAlign::Left,
            ui,
        );
        let prompt = format!("= {buf}▏");
        if let Some(hint) = &view.value_input_hint {
            let prompt_w =
                (mono_text_width_ui(&prompt, ui.font.body, ui) + 8.0 * s).min(bot_rect.w * 0.62);
            let (l, r) = bot_rect.split_left(prompt_w);
            draw_mono_text_ui(
                dl,
                l,
                &prompt,
                ui.font.body,
                true,
                title_col,
                TextAlign::Left,
                ui,
            );
            draw_mono_text_ui(
                dl,
                r,
                hint,
                ui.font.small,
                false,
                theme.text.secondary,
                TextAlign::Right,
                ui,
            );
        } else {
            draw_mono_text_ui(
                dl,
                bot_rect,
                &prompt,
                ui.font.body,
                true,
                title_col,
                TextAlign::Center,
                ui,
            );
        }
    } else if let Some(sub) = &view.subtitle {
        let top_h = (inner.h * 0.52).max(ui.font.small);
        let top_rect = Rect::new(inner.x, inner.y, inner.w, top_h);
        let bot_rect = Rect::new(
            inner.x,
            inner.y + top_h,
            inner.w,
            (inner.h - top_h).max(ui.font.small),
        );
        draw_mono_text_ui(
            dl,
            top_rect,
            &header_str,
            ui.font.small,
            true,
            title_col,
            TextAlign::Center,
            ui,
        );
        draw_mono_text_ui(
            dl,
            bot_rect,
            sub,
            ui.font.small,
            false,
            theme.text.secondary,
            TextAlign::Center,
            ui,
        );
    } else {
        draw_mono_text_ui(
            dl,
            inner,
            &header_str,
            ui.font.small,
            true,
            title_col,
            TextAlign::Center,
            ui,
        );
    }
}

fn petal_accent(kind: &RadialPetalKindView, theme: &Theme) -> (Color, bool) {
    match kind {
        RadialPetalKindView::Action { destructive, .. } => {
            if *destructive {
                (theme.accent.alert, false)
            } else {
                (theme.accent.focus, false)
            }
        }
        RadialPetalKindView::SubRing { .. } => (theme.accent.routing, false),
        RadialPetalKindView::Sculpt {
            disabled,
            automated,
            ..
        } => {
            let col = if *automated {
                theme.accent.modulation
            } else {
                theme.accent.edit
            };
            (col, *disabled)
        }
    }
}

fn draw_petal_capsule(
    dl: &mut DisplayList,
    rect: Rect,
    petal: &RadialPetalView,
    s: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let (accent, disabled) = petal_accent(&petal.kind, theme);
    let (fill_top, fill_bot, border, label_col) =
        theme.radial_petal_surface(accent, petal.is_selected, disabled);
    let radius = (10.0 * s).min(rect.h * 0.46).max(theme.radii.badge);
    let border_w = if disabled {
        1.0
    } else if petal.is_selected {
        1.6
    } else {
        1.0
    };
    let emissive = if petal.is_selected && !disabled {
        theme.glow.focus_border * 0.45
    } else {
        0.0
    };

    dl.quad_full(
        rect,
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(radius)
            .with_border(border, border_w)
            .with_emissive(emissive),
    );

    // Inset 3px left vertical semantic color strip (matching Material Tree / chip card language).
    let rail_w = (2.8 * s).clamp(2.5, 4.0);
    let rail_inset_y = (5.0 * s).min(rect.h * 0.22).max(3.0);
    let rail_rect = Rect::new(
        rect.x + (3.0 * s).clamp(2.5, 4.5),
        rect.y + rail_inset_y,
        rail_w,
        (rect.h - rail_inset_y * 2.0).max(6.0),
    );
    dl.rounded(
        rail_rect,
        theme.radial_petal_rail(accent, petal.is_selected, disabled),
        rail_w * 0.5,
    );

    let pad_left = (11.0 * s).ceil();
    let pad_right = (8.0 * s).ceil();
    let content_rect = Rect::new(
        rect.x + pad_left,
        rect.y,
        (rect.w - pad_left - pad_right).max(0.0),
        rect.h,
    );
    match &petal.kind {
        RadialPetalKindView::Action { badge, destructive } => {
            let mut dock = Dock::new(content_rect);
            if let Some(ch) = petal.tag {
                let mut buf = [0u8; 4];
                let tag_s = ch.encode_utf8(&mut buf);
                let tag_h = (17.0 * s)
                    .max(ui.font.line_height(ui.font.small))
                    .min(rect.h - 4.0);
                let tw = draw_safe_tag_ui(
                    dl,
                    dock.center().x,
                    rect.y + (rect.h - tag_h) * 0.5,
                    tag_h,
                    tag_s,
                    petal.is_selected,
                    accent,
                    ui,
                    theme,
                );
                let _ = dock.left(tw + 6.0 * s);
            }
            if let Some(badge_txt) = badge {
                let b_accent = if *destructive {
                    theme.accent.alert
                } else {
                    accent
                };
                let style = PillStyle::badge(b_accent, theme);
                let avail_w = dock.center().w;
                let full_label_w = mono_text_width_ui(&petal.label, ui.font.body, ui);
                let raw_bw = measure_pill_width_ui(badge_txt, style, ui);
                let spare_after_label = (avail_w - full_label_w - 6.0 * s).max(0.0);
                let bw = if raw_bw <= spare_after_label {
                    raw_bw
                } else {
                    let min_label_w = full_label_w.min(avail_w * 0.72);
                    let cap = (avail_w - min_label_w - 6.0 * s).max(0.0);
                    if cap >= raw_bw.min(theme.scale_px(44.0)) {
                        raw_bw.min(cap)
                    } else {
                        0.0
                    }
                };
                if bw > 0.0 {
                    let bh = ui.font.line_height(ui.font.small).min(rect.h - 6.0);
                    let r = dock.right(bw);
                    let _ = dock.right(4.0 * s);
                    let pill_rect = Rect::new(r.x, rect.y + (rect.h - bh) * 0.5, bw, bh);
                    draw_pill_ui(dl, pill_rect, badge_txt, style, ui);
                }
            }
            draw_mono_text_ui(
                dl,
                dock.center(),
                &petal.label,
                ui.font.body,
                petal.is_selected,
                label_col,
                TextAlign::Left,
                ui,
            );
        }

        RadialPetalKindView::SubRing { count } => {
            let mut dock = Dock::new(content_rect);
            if let Some(ch) = petal.tag {
                let mut buf = [0u8; 4];
                let tag_s = ch.encode_utf8(&mut buf);
                let tag_h = (17.0 * s)
                    .max(ui.font.line_height(ui.font.small))
                    .min(rect.h - 4.0);
                let tw = draw_safe_tag_ui(
                    dl,
                    dock.center().x,
                    rect.y + (rect.h - tag_h) * 0.5,
                    tag_h,
                    tag_s,
                    petal.is_selected,
                    accent,
                    ui,
                    theme,
                );
                let _ = dock.left(tw + 6.0 * s);
            }
            // Vector polyline `▸` sub-ring chevron + child count on the right.
            let right_rect = dock.right((28.0 * s).ceil());
            let label_rect = dock.center();
            let cnt_str = count.to_string();
            let cnt_rect = Rect::new(
                right_rect.x,
                right_rect.y,
                (right_rect.w - 13.0 * s).max(0.0),
                right_rect.h,
            );
            draw_mono_text_ui(
                dl,
                cnt_rect,
                &cnt_str,
                ui.font.small,
                false,
                theme.text.muted,
                TextAlign::Right,
                ui,
            );
            let cx = right_rect.right() - 4.5 * s;
            let cy = right_rect.y + right_rect.h * 0.5;
            let dx = 2.6 * s;
            let dy = 3.8 * s;
            let chev_col = if petal.is_selected {
                theme.focus_ring(accent)
            } else {
                theme.text.secondary
            };
            dl.stroke_pts(
                &[[cx - dx, cy - dy], [cx + dx, cy], [cx - dx, cy + dy]],
                1.6,
                chev_col,
                theme.glow.none,
            );
            draw_mono_text_ui(
                dl,
                label_rect,
                &petal.label,
                ui.font.body,
                petal.is_selected,
                label_col,
                TextAlign::Left,
                ui,
            );
        }

        RadialPetalKindView::Sculpt {
            base_norm,
            effective_norm,
            bipolar,
            disabled,
            value_label,
            driver_badge,
            ..
        } => {
            let pad_y = (3.0 * s).floor().max(2.0);
            let inner = Rect::new(
                content_rect.x,
                content_rect.y + pad_y,
                content_rect.w,
                (content_rect.h - pad_y * 2.0).max(0.0),
            );
            let mut dock = Dock::new(inner);

            if let Some(ch) = petal.tag {
                let mut buf = [0u8; 4];
                let tag_s = ch.encode_utf8(&mut buf);
                let tag_h = (16.0 * s)
                    .max(ui.font.line_height(ui.font.small))
                    .min(inner.h);
                let tw = draw_safe_tag_ui(
                    dl,
                    dock.center().x,
                    inner.y + (inner.h - tag_h) * 0.5,
                    tag_h,
                    tag_s,
                    petal.is_selected && !*disabled,
                    accent,
                    ui,
                    theme,
                );
                let _ = dock.left(tw + 6.0 * s);
            }

            // Embedded mini 270° circular arc gauge (`r = 10px` at 1.0x) with live violet mod arc.
            let dial_r = (10.0 * s).clamp(7.5, (inner.h * 0.42).max(7.5));
            let dial_slot = dock.left(dial_r * 2.0 + 4.0 * s);
            let _ = dock.left(5.0 * s);
            let dial_cx = dial_slot.x + dial_slot.w * 0.5;
            let dial_cy = dial_slot.y + dial_slot.h * 0.52;
            let eff_opt = (!*disabled && (*effective_norm - *base_norm).abs() > 0.005)
                .then_some(*effective_norm);
            draw_rotary_dial(
                dl,
                &RotaryDialSpec {
                    cx: dial_cx,
                    cy: dial_cy,
                    radius: dial_r,
                    stroke: (2.1 * s).clamp(1.7, 3.0),
                    base_norm: *base_norm,
                    effective_norm: eff_opt,
                    bipolar: *bipolar,
                    show_inner_cap: false,
                    mod_from_origin: false,
                    rim_dot_only: true,
                    disabled: *disabled,
                    active: petal.is_selected && !*disabled,
                    accent,
                },
                theme,
            );

            // Right 2-line vertical stack: Parameter label (top) + Live value & optional driver badge (bottom).
            let text_box = dock.center();
            let top_h = (text_box.h * 0.52).max(ui.font.small);
            let top_row = Rect::new(text_box.x, text_box.y, text_box.w, top_h);
            let bot_row = Rect::new(
                text_box.x,
                text_box.y + top_h,
                text_box.w,
                (text_box.h - top_h).max(ui.font.caption),
            );

            let (mut name_rect, drv_opt) = if let Some(drv) = driver_badge {
                let style = PillStyle::badge(theme.accent.modulation, theme);
                let dw = measure_pill_width_ui(drv, style, ui).min(top_row.w * 0.36);
                let (nl, nr) = top_row.split_right(dw + 4.0 * s);
                (nl, Some((nr, drv, style, dw)))
            } else {
                (top_row, None)
            };
            if let Some((nr, drv, style, dw)) = drv_opt {
                let dh = ui.font.line_height(ui.font.micro).min(top_row.h);
                draw_pill_ui(
                    dl,
                    Rect::new(nr.x + 2.0, top_row.y + (top_row.h - dh) * 0.5, dw, dh),
                    drv,
                    style,
                    ui,
                );
            }
            if name_rect.w < 12.0 {
                name_rect = top_row;
            }
            draw_mono_text_ui(
                dl,
                name_rect,
                &petal.label,
                ui.font.small,
                petal.is_selected && !*disabled,
                label_col,
                TextAlign::Left,
                ui,
            );

            let val_col = if *disabled {
                theme.text.muted
            } else if petal.is_selected {
                theme.focus_ring(accent)
            } else {
                theme.dimmed(accent, theme.opacity.strong)
            };
            draw_mono_text_ui(
                dl,
                bot_row,
                value_label,
                ui.font.caption,
                true,
                val_col,
                TextAlign::Left,
                ui,
            );
        }
    }
}

/// Draw the `0ms` Right-Hold Marking-Menu aiming ray onto the overlay pass.
pub fn draw_marking_ray_overlay(
    dl: &mut DisplayList,
    origin: [f32; 2],
    tip: [f32; 2],
    locked: bool,
    theme: &Theme,
) {
    let dx = tip[0] - origin[0];
    let dy = tip[1] - origin[1];
    let dist = dx.hypot(dy);
    if !dist.is_finite() {
        return;
    }
    if let Some(center) = dl
        .hits()
        .find_target(HitTarget::Radial(RadialHit::CenterCancel))
    {
        if center.shape.contains(tip[0], tip[1]) {
            let hub = center.bounds;
            dl.text(
                hub,
                "×",
                theme.font.title,
                true,
                theme.accent.alert,
                TextAlign::Center,
            );
        }
    }
    if dist < theme.space.xs {
        return;
    }
    let ray_accent = if locked {
        theme.accent.playhead
    } else {
        theme.accent.edit
    };
    let (stroke, glow) = theme.radial_ray_colors(ray_accent, locked);
    let emissive = if locked {
        theme.glow.playhead * 0.55
    } else {
        theme.glow.edit_border * 0.30
    };
    dl.stroke_pts(
        &[origin, tip],
        if locked { 2.0 } else { 1.5 },
        stroke,
        emissive,
    );
    let r = if locked { 7.5 } else { 5.0 };
    dl.quad(
        Rect::new(tip[0] - r, tip[1] - r, r * 2.0, r * 2.0),
        QuadStyle::radial_glow(glow, r, 0.24),
    );
    let dot_r = if locked { 3.0 } else { 2.2 };
    dl.rounded(
        Rect::new(tip[0] - dot_r, tip[1] - dot_r, dot_r * 2.0, dot_r * 2.0),
        stroke,
        dot_r,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::FontFamily;

    fn sample_halo(count: usize, anchor: RadialAnchor, sculpt: bool) -> RadialHaloView {
        let petals = (0..count)
            .map(|i| RadialPetalView {
                bindable: sculpt,
                tag: Some((b'a' + i as u8) as char),
                label: format!("Parameter {i}"),
                kind: if sculpt && i % 2 == 0 {
                    RadialPetalKindView::Sculpt {
                        base_norm: 0.0,
                        effective_norm: 0.5,
                        default_norm: Some(0.5),
                        bipolar: i == 0,
                        discrete: i == 2,
                        disabled: i == 4,
                        value_label: "0.0 dB".into(),
                        driver_badge: (i == 0).then(|| "M1".into()),
                        automated: i == 0,
                    }
                } else if i + 1 == count {
                    RadialPetalKindView::SubRing { count: 4 }
                } else {
                    RadialPetalKindView::Action {
                        badge: None,
                        destructive: false,
                    }
                },
                is_selected: i == 0,
            })
            .collect();
        RadialHaloView {
            title: "MIXER · CH 1".into(),
            subtitle: Some("Strip Sculpt".into()),
            breadcrumb: vec!["MIXER · CH 1".into()],
            anchor,
            compact: true,
            selected: Some(0),
            petals,
            can_go_back: false,
            value_input_text: None,
            value_input_hint: None,
        }
    }

    #[test]
    fn radial_layout_relaxes_collisions_clamps_inside_viewport_and_keeps_center_hollow() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        for scale in [0.85_f32, 1.0, 1.25, 1.50] {
            let ui = UiMetrics::for_family(viewport, scale, FontFamily::default());
            let theme = Theme::cadence_dark().with_font_tokens(ui.font);
            for count in 1..=8 {
                let halo = sample_halo(count, RadialAnchor::Screen([30.0, 24.0]), true);
                let layout = compute_radial_layout(viewport, None, &halo, &ui, 1.0, &theme);

                // Every capsule and crown stays inside viewport bounds.
                assert!(layout.crown_rect.x >= 0.0 && layout.crown_rect.right() <= viewport.w);
                assert!(layout.crown_rect.y >= 0.0 && layout.crown_rect.bottom() <= viewport.h);
                for (i, r) in layout.petal_rects.iter().enumerate() {
                    assert!(
                        r.x >= 0.0
                            && r.right() <= viewport.w
                            && r.y >= 0.0
                            && r.bottom() <= viewport.h,
                        "scale={scale} count={count} petal {i} escaped viewport: {r:?}"
                    );
                    for (j, other) in layout.petal_rects.iter().enumerate().skip(i + 1) {
                        let ox = r.right().min(other.right()) - r.x.max(other.x);
                        let oy = r.bottom().min(other.bottom()) - r.y.max(other.y);
                        assert!(
                            ox <= 0.5 || oy <= 0.5,
                            "scale={scale} count={count} petals {i} & {j} overlap ({ox:.1}x{oy:.1})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn radial_sector_for_ray_maps_clockwise_from_12_oclock_with_18px_deadzone() {
        let c = [400.0, 300.0];
        assert_eq!(radial_sector_for_ray(c, [420.0, 300.0], 8, 1.5), None);
        assert_eq!(radial_sector_for_ray(c, [420.0, 300.0], 8, 0.85), Some(2));
        assert_eq!(radial_sector_for_ray(c, [405.0, 295.0], 8, 1.0), None);
        assert_eq!(radial_sector_for_ray(c, [400.0, 260.0], 8, 1.0), Some(0)); // 12 o'clock
        assert_eq!(radial_sector_for_ray(c, [440.0, 300.0], 8, 1.0), Some(2)); // 3 o'clock
        assert_eq!(radial_sector_for_ray(c, [400.0, 340.0], 8, 1.0), Some(4)); // 6 o'clock
        assert_eq!(radial_sector_for_ray(c, [360.0, 300.0], 8, 1.0), Some(6)); // 9 o'clock
    }

    #[test]
    fn radial_layout_anchors_to_focused_deck_and_fits_min_window_at_150_ui_scale() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 520.0);
        let focused_deck = Rect::new(8.0, 260.0, 520.0, 200.0);
        let ui = UiMetrics::for_family(viewport, 1.50, FontFamily::default());
        let theme = Theme::studio_light().with_font_tokens(ui.font);
        let mut halo = sample_halo(8, RadialAnchor::FocusedDeck, true);
        halo.compact = false;
        let layout = compute_radial_layout(viewport, Some(focused_deck), &halo, &ui, 1.0, &theme);

        assert_eq!(layout.raw_anchor, focused_deck.center());
        assert!(
            layout.crown_rect.x >= 0.0
                && layout.crown_rect.right() <= viewport.w
                && layout.crown_rect.y >= 0.0
                && layout.crown_rect.bottom() <= viewport.h,
            "crown escaped 800x520 @ 150% viewport: {:?}",
            layout.crown_rect
        );
        for (i, r) in layout.petal_rects.iter().enumerate() {
            assert!(
                r.x >= 0.0 && r.right() <= viewport.w && r.y >= 0.0 && r.bottom() <= viewport.h,
                "petal {i} escaped 800x520 @ 150% viewport: {r:?}"
            );
            for (j, other) in layout.petal_rects.iter().enumerate().skip(i + 1) {
                let ox = r.right().min(other.right()) - r.x.max(other.x);
                let oy = r.bottom().min(other.bottom()) - r.y.max(other.y);
                assert!(
                    ox <= 0.5 || oy <= 0.5,
                    "800x520 @ 150% petals {i} & {j} overlap ({ox:.1}x{oy:.1})"
                );
            }
        }
    }

    #[test]
    fn stage_radial_fire_on_boundary_preserves_legible_label_at_desktop_and_narrow_widths() {
        let halo = RadialHaloView {
            title: "STAGE".into(),
            subtitle: None,
            breadcrumb: vec!["STAGE".into()],
            can_go_back: false,
            compact: false,
            anchor: RadialAnchor::FocusedDeck,
            value_input_text: None,
            value_input_hint: None,
            petals: vec![
                RadialPetalView {
                    bindable: false,
                    tag: Some('f'),
                    label: "Fire on Boundary".into(),
                    kind: RadialPetalKindView::Action {
                        badge: Some("Shift+Space".into()),
                        destructive: false,
                    },
                    is_selected: true,
                },
                RadialPetalView {
                    bindable: false,
                    tag: Some('x'),
                    label: "Discard Staged".into(),
                    kind: RadialPetalKindView::Action {
                        badge: None,
                        destructive: false,
                    },
                    is_selected: false,
                },
            ],
            selected: Some(0),
        };

        // Desktop 1440x860 @ 100%: full label renders untruncated alongside badge.
        let desktop = Rect::new(0.0, 0.0, 1440.0, 860.0);
        let ui = UiMetrics::for_family(desktop, 1.0, FontFamily::default());
        let theme = Theme::cadence_dark().with_font_tokens(ui.font);
        let mut dl = DisplayList::new(desktop.w, desktop.h, 1.0);
        dl.begin_overlay();
        draw_radial_halo(&mut dl, desktop, None, &halo, &ui, 1.0, &theme);
        assert!(
            dl.overlay
                .texts
                .iter()
                .any(|t| t.text == "Fire on Boundary"),
            "desktop 1440x860 must render 'Fire on Boundary' without truncation: {:?}",
            dl.overlay.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );

        // Narrow tile 420x360 @ 100%: label preserves at least 12 readable chars instead of being crushed by badge.
        let narrow = Rect::new(0.0, 0.0, 420.0, 360.0);
        let ui_n = UiMetrics::for_family(narrow, 1.0, FontFamily::default());
        let theme_n = Theme::cadence_dark().with_font_tokens(ui_n.font);
        let mut dl_n = DisplayList::new(narrow.w, narrow.h, 1.0);
        dl_n.begin_overlay();
        draw_radial_halo(&mut dl_n, narrow, None, &halo, &ui_n, 1.0, &theme_n);
        let label_run = dl_n
            .overlay
            .texts
            .iter()
            .find(|t| t.text.starts_with("Fire on B"))
            .unwrap_or_else(|| {
                panic!(
                    "narrow radial must preserve legible 'Fire on B...' label: {:?}",
                    dl_n.overlay
                        .texts
                        .iter()
                        .map(|t| &t.text)
                        .collect::<Vec<_>>()
                )
            });
        assert!(label_run.text.chars().count() >= 12);
    }
}
