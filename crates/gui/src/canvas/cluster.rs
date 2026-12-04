//! Primary Compass Cluster canvas (`ClusterGraphView`): dynamic focus-windowed
//! sectors with mathematical corner-collision immunity, quiet `30 px` dot-matrix
//! backdrop, `Ctx › Hub › Cursor` breadcrumb header, `0.24` spring recentering,
//! staggered Hub wire ports, and `BaseFloat` Flash / Overflow / Ghost pills.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::bezier_wire::{draw_cluster_wire_pills, draw_cluster_wire_strokes, ScreenWire};
use crate::widgets::node_card::{draw_cluster_card, draw_ghost_slot};
use crate::widgets::primitives::{
    draw_mono_text, draw_pill, draw_safe_tag, measure_pill_width, mono_text_width, PillStyle,
};
use cadence_app::cluster::{
    staggered_port_fraction, CLUSTER_CANVAS_H, CLUSTER_CANVAS_W, HUB_CARD_H, HUB_CARD_W,
    SAT_CARD_GAP, SAT_CARD_H, SAT_CARD_W,
};
use cadence_app::view::prelude::ClusterEndpoint;
use cadence_app::view::{ClusterCardView, ClusterGraphView, SmartWireView};
use cadence_app::CompassDir;
use std::collections::HashMap;
use std::time::Instant;

const BREADCRUMB_H: f32 = 26.0;
const DOT_GRID_STEP: f32 = 30.0;
const CORNER_CLEARANCE_PX: f32 = 24.0;
const OVERFLOW_PILL_H: f32 = 18.0;
const MAX_VERTICAL_SLOTS: usize = 6;
const MAX_HORIZONTAL_SLOTS: usize = 4;

/// Visible card placement inside [`ClusterViewportLayout`].
#[derive(Clone, Copy, Debug)]
pub struct PlacedCard {
    pub endpoint: ClusterEndpoint,
    pub sector: Option<CompassDir>,
    pub index_in_sector: usize,
    pub rect: Rect,
}

/// Overflow indicator pill (`▲ +N`, `▼ +M`, `◀ +N`, `▶ +M`) rendered on `BaseFloat`.
#[derive(Clone, Debug)]
pub struct OverflowPill {
    pub sector: CompassDir,
    pub rect: Rect,
    pub label: String,
}

/// Complete dynamically windowed screen-space Compass Cluster layout for a concrete `cluster_rect`.
#[derive(Clone, Debug)]
pub struct ClusterViewportLayout {
    pub bounds: Rect,
    pub breadcrumb_rect: Rect,
    pub canvas_rect: Rect,
    pub hub_rect: Rect,
    pub west_col_right: f32,
    pub east_col_left: f32,
    pub placed_cards: Vec<PlacedCard>,
    pub overflow_pills: Vec<OverflowPill>,
    pub ghost_rects: [(CompassDir, Rect); 4],
}

impl ClusterViewportLayout {
    /// Compute dynamically windowed sector placements strictly within `cluster_rect`,
    /// guaranteeing mathematical corner-collision immunity (`North`/`South` strictly inside
    /// `[west_col_right + 24, east_col_left - 24]`).
    pub fn compute(cluster_rect: Rect, cluster: &ClusterGraphView) -> Self {
        let breadcrumb_h = if cluster_rect.h >= 220.0 {
            BREADCRUMB_H
        } else {
            0.0
        };
        let (breadcrumb_rect, canvas_rect) = cluster_rect.split_top(breadcrumb_h);
        if canvas_rect.is_empty() {
            return Self {
                bounds: cluster_rect,
                breadcrumb_rect,
                canvas_rect,
                hub_rect: Rect::default(),
                west_col_right: 0.0,
                east_col_left: 0.0,
                placed_cards: Vec::new(),
                overflow_pills: Vec::new(),
                ghost_rects: [
                    (CompassDir::North, Rect::default()),
                    (CompassDir::West, Rect::default()),
                    (CompassDir::East, Rect::default()),
                    (CompassDir::South, Rect::default()),
                ],
            };
        }

        let [cx, cy] = canvas_rect.center();

        // Scale card footprint gently only on narrow/short windows; preserve exact 260×92 & 204×52 at standard studio sizes.
        let hub_w = HUB_CARD_W.min((canvas_rect.w * 0.28).max(168.0));
        let hub_h = HUB_CARD_H.min((canvas_rect.h * 0.28).max(64.0));
        let sat_w = SAT_CARD_W.min((canvas_rect.w * 0.23).max(138.0));
        let sat_h = SAT_CARD_H.min((canvas_rect.h * 0.17).max(40.0));
        let gap = SAT_CARD_GAP.min((sat_h * 0.24).max(6.0));

        let hub_rect = Rect::new(cx - hub_w * 0.5, cy - hub_h * 0.5, hub_w, hub_h);

        let margin_x = 24.0_f32.min(canvas_rect.w * 0.03);
        let corridor_x =
            ((canvas_rect.w - hub_w - 2.0 * sat_w - 2.0 * margin_x) * 0.5).clamp(44.0, 220.0);
        let west_x = (hub_rect.x - corridor_x - sat_w).max(canvas_rect.x + margin_x);
        let east_x = (hub_rect.right() + corridor_x).min(canvas_rect.right() - margin_x - sat_w);
        let west_col_right = west_x + sat_w;
        let east_col_left = east_x;

        // Horizontal safe band strictly between West & East columns (`>= 24 px` hard clearance).
        let ns_min_x = west_col_right + CORNER_CLEARANCE_PX;
        let ns_max_x = east_col_left - CORNER_CLEARANCE_PX;
        let ns_avail_w = (ns_max_x - ns_min_x).max(0.0);
        let h_sat_w = sat_w.min(ns_avail_w.max(96.0));

        // Vertical positioning of North & South rows cleanly clear of the Hero Hub.
        let margin_y = 14.0_f32.min(canvas_rect.h * 0.04);
        let corridor_y =
            ((canvas_rect.h - hub_h - 2.0 * sat_h - 2.0 * margin_y) * 0.5).clamp(20.0, 148.0);
        let north_y = (hub_rect.y - corridor_y - sat_h).max(canvas_rect.y + margin_y);
        let south_y = (hub_rect.bottom() + corridor_y).min(canvas_rect.bottom() - sat_h - margin_y);

        let mut placed_cards = Vec::with_capacity(
            1 + cluster.north.len() + cluster.west.len() + cluster.east.len() + cluster.south.len(),
        );
        let mut overflow_pills = Vec::new();

        placed_cards.push(PlacedCard {
            endpoint: cluster.hub.endpoint,
            sector: None,
            index_in_sector: 0,
            rect: hub_rect,
        });

        // 1. Vertical columns (`West`, `East`) with dynamic height-based windowing.
        let v_pad = 18.0_f32.min(canvas_rect.h * 0.05);
        let v_avail_raw = (canvas_rect.h - 2.0 * v_pad).max(sat_h);
        let max_v_raw =
            (((v_avail_raw + gap) / (sat_h + gap)).floor() as usize).clamp(1, MAX_VERTICAL_SLOTS);
        let v_avail_overflow = (canvas_rect.h - 2.0 * (v_pad + OVERFLOW_PILL_H + 6.0)).max(sat_h);
        let max_v_overflow = (((v_avail_overflow + gap) / (sat_h + gap)).floor() as usize)
            .clamp(1, MAX_VERTICAL_SLOTS);

        for (sector, cards, col_x) in [
            (CompassDir::West, &cluster.west, west_x),
            (CompassDir::East, &cluster.east, east_x),
        ] {
            if cards.is_empty() {
                continue;
            }
            let cap = if cards.len() > max_v_raw {
                max_v_overflow
            } else {
                max_v_raw
            };
            let focused_idx = cards.iter().position(|c| c.is_focused);
            let (start, end) = compute_window(cards.len(), cap, focused_idx);
            let vis_count = end - start;
            let total_h = vis_count as f32 * sat_h + vis_count.saturating_sub(1) as f32 * gap;
            let min_start_y = canvas_rect.y
                + if start > 0 {
                    v_pad + OVERFLOW_PILL_H + 4.0
                } else {
                    v_pad
                };
            let max_start_y = (canvas_rect.bottom()
                - total_h
                - if end < cards.len() {
                    v_pad + OVERFLOW_PILL_H + 4.0
                } else {
                    v_pad
                })
            .max(min_start_y);
            let start_y = (cy - total_h * 0.5).clamp(min_start_y, max_start_y);

            for (vis_i, idx) in (start..end).enumerate() {
                let y = start_y + vis_i as f32 * (sat_h + gap);
                placed_cards.push(PlacedCard {
                    endpoint: cards[idx].endpoint,
                    sector: Some(sector),
                    index_in_sector: idx,
                    rect: Rect::new(col_x, y, sat_w, sat_h),
                });
            }

            let pill_w = 56.0_f32.min(sat_w);
            let pill_x = col_x + (sat_w - pill_w) * 0.5;
            if start > 0 {
                let py = (start_y - OVERFLOW_PILL_H - 5.0).max(canvas_rect.y + 4.0);
                overflow_pills.push(OverflowPill {
                    sector,
                    rect: Rect::new(pill_x, py, pill_w, OVERFLOW_PILL_H),
                    label: format!("▲ +{start}"),
                });
            }
            if end < cards.len() {
                let rem = cards.len() - end;
                let py =
                    (start_y + total_h + 5.0).min(canvas_rect.bottom() - OVERFLOW_PILL_H - 4.0);
                overflow_pills.push(OverflowPill {
                    sector,
                    rect: Rect::new(pill_x, py, pill_w, OVERFLOW_PILL_H),
                    label: format!("▼ +{rem}"),
                });
            }
        }

        // 2. Horizontal rows (`North`, `South`) strictly constrained inside `[ns_min_x, ns_max_x]`.
        let h_pill_reserve = 58.0;
        let max_h_raw = if ns_avail_w >= h_sat_w {
            (((ns_avail_w + gap) / (h_sat_w + gap)).floor() as usize).clamp(1, MAX_HORIZONTAL_SLOTS)
        } else {
            1
        };
        let max_h_overflow = if ns_avail_w >= h_sat_w + h_pill_reserve * 2.0 {
            (((ns_avail_w - h_pill_reserve * 2.0 + gap) / (h_sat_w + gap)).floor() as usize)
                .clamp(1, MAX_HORIZONTAL_SLOTS)
        } else {
            1
        };

        for (sector, cards, row_y) in [
            (CompassDir::North, &cluster.north, north_y),
            (CompassDir::South, &cluster.south, south_y),
        ] {
            if cards.is_empty() {
                continue;
            }
            let cap = if cards.len() > max_h_raw {
                max_h_overflow
            } else {
                max_h_raw
            };
            let focused_idx = cards.iter().position(|c| c.is_focused);
            let (start, end) = compute_window(cards.len(), cap, focused_idx);
            let vis_count = end - start;
            let total_w = vis_count as f32 * h_sat_w + vis_count.saturating_sub(1) as f32 * gap;
            let band_mid = (ns_min_x + ns_max_x) * 0.5;
            let start_x = if ns_avail_w >= total_w {
                (band_mid - total_w * 0.5).clamp(ns_min_x, (ns_max_x - total_w).max(ns_min_x))
            } else {
                band_mid - total_w * 0.5
            };

            for (vis_i, idx) in (start..end).enumerate() {
                let x = start_x + vis_i as f32 * (h_sat_w + gap);
                placed_cards.push(PlacedCard {
                    endpoint: cards[idx].endpoint,
                    sector: Some(sector),
                    index_in_sector: idx,
                    rect: Rect::new(x, row_y, h_sat_w, sat_h),
                });
            }

            let pill_w = 50.0;
            let pill_y = row_y + (sat_h - OVERFLOW_PILL_H) * 0.5;
            if start > 0 {
                let px = (start_x - pill_w - 6.0).max(ns_min_x);
                overflow_pills.push(OverflowPill {
                    sector,
                    rect: Rect::new(px, pill_y, pill_w, OVERFLOW_PILL_H),
                    label: format!("◀ +{start}"),
                });
            }
            if end < cards.len() {
                let rem = cards.len() - end;
                let px = (start_x + total_w + 6.0).min((ns_max_x - pill_w).max(ns_min_x));
                overflow_pills.push(OverflowPill {
                    sector,
                    rect: Rect::new(px, pill_y, pill_w, OVERFLOW_PILL_H),
                    label: format!("▶ +{rem}"),
                });
            }
        }

        // 3. On-demand `a` Attach ghost slots positioned cleanly around the sectors.
        let ghost_h = 30.0;
        let ghost_w_h = 156.0_f32.min(ns_avail_w.max(120.0));
        let ghost_w_v = sat_w.min(168.0);
        let north_ghost_y = if cluster.north.is_empty() {
            north_y + (sat_h - ghost_h) * 0.5
        } else {
            (north_y - ghost_h - 6.0).max(canvas_rect.y + 4.0)
        };
        let south_ghost_y = if cluster.south.is_empty() {
            south_y + (sat_h - ghost_h) * 0.5
        } else {
            (south_y + sat_h + 6.0).min(canvas_rect.bottom() - ghost_h - 4.0)
        };
        let west_last_y = placed_cards
            .iter()
            .filter(|c| c.sector == Some(CompassDir::West))
            .map(|c| c.rect.bottom())
            .fold(None, |acc: Option<f32>, b| {
                Some(acc.map_or(b, |a| a.max(b)))
            });
        let east_last_y = placed_cards
            .iter()
            .filter(|c| c.sector == Some(CompassDir::East))
            .map(|c| c.rect.bottom())
            .fold(None, |acc: Option<f32>, b| {
                Some(acc.map_or(b, |a| a.max(b)))
            });
        let west_ghost_y = west_last_y.map_or(cy - ghost_h * 0.5, |b| {
            (b + 8.0).min(canvas_rect.bottom() - ghost_h - 6.0)
        });
        let east_ghost_y = east_last_y.map_or(cy - ghost_h * 0.5, |b| {
            (b + 8.0).min(canvas_rect.bottom() - ghost_h - 6.0)
        });

        let ghost_rects = [
            (
                CompassDir::North,
                Rect::new(cx - ghost_w_h * 0.5, north_ghost_y, ghost_w_h, ghost_h),
            ),
            (
                CompassDir::West,
                Rect::new(
                    west_x + (sat_w - ghost_w_v) * 0.5,
                    west_ghost_y,
                    ghost_w_v,
                    ghost_h,
                ),
            ),
            (
                CompassDir::East,
                Rect::new(
                    east_x + (sat_w - ghost_w_v) * 0.5,
                    east_ghost_y,
                    ghost_w_v,
                    ghost_h,
                ),
            ),
            (
                CompassDir::South,
                Rect::new(cx - ghost_w_h * 0.5, south_ghost_y, ghost_w_h, ghost_h),
            ),
        ];

        Self {
            bounds: cluster_rect,
            breadcrumb_rect,
            canvas_rect,
            hub_rect,
            west_col_right,
            east_col_left,
            placed_cards,
            overflow_pills,
            ghost_rects,
        }
    }

    /// Resolve a placed card's screen rectangle by endpoint.
    pub fn rect_for(&self, ep: ClusterEndpoint) -> Option<Rect> {
        self.placed_cards
            .iter()
            .find(|c| c.endpoint == ep)
            .map(|c| c.rect)
    }
}

/// Pure focus-centered sliding window formula: when `total > max_slots`, guarantees
/// `focused_idx` is always inside `[start, end)`.
#[inline]
pub fn compute_window(
    total: usize,
    max_slots: usize,
    focused_idx: Option<usize>,
) -> (usize, usize) {
    if total <= max_slots {
        return (0, total);
    }
    let win = max_slots.max(1);
    let Some(fidx) = focused_idx else {
        return (0, win);
    };
    let half = win / 2;
    let start = fidx.saturating_sub(half).min(total - win);
    (start, start + win)
}

/// Spring-interpolated screen rectangle for one card during smooth recenter transitions.
#[derive(Clone, Copy, Debug)]
struct AnimatedCardRect {
    rect: Rect,
}

/// Smooth `0.24` spring animation state for Compass Cluster recentering and Radial Halo bloom.
///
/// Settles cleanly to `is_active() == false` within ~200 ms so the GUI event loop returns
/// to zero-CPU idle with no spinning redraw loop.
#[derive(Clone, Debug)]
pub struct ClusterAnimState {
    cards: HashMap<ClusterEndpoint, AnimatedCardRect>,
    last_center: Option<ClusterEndpoint>,
    radial_bloom: f32,
    radial_was_open: bool,
    last_tick: Option<Instant>,
    active: bool,
}

impl Default for ClusterAnimState {
    fn default() -> Self {
        Self {
            cards: HashMap::new(),
            last_center: None,
            radial_bloom: 1.0,
            radial_was_open: false,
            last_tick: None,
            active: false,
        }
    }
}

impl ClusterAnimState {
    /// True while any card spring or radial bloom transition is still in flight.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Current eased radial bloom factor in `[0.0, 1.0]`.
    #[inline]
    pub fn radial_bloom(&self) -> f32 {
        self.radial_bloom
    }

    /// Advance radial-halo bloom animation without running legacy cluster card springs.
    pub fn step_radial(&mut self, now: Instant, radial_open: bool) {
        let dt_secs = self.last_tick.map_or(1.0 / 60.0, |prev| {
            now.saturating_duration_since(prev)
                .as_secs_f32()
                .clamp(0.001, 0.05)
        });
        self.last_tick = Some(now);
        let mut moving = false;
        if radial_open {
            if !self.radial_was_open {
                self.radial_bloom = 0.0;
                self.radial_was_open = true;
                moving = true;
            } else if self.radial_bloom < 0.995 {
                let kr = 1.0 - (1.0 - 0.34_f32).powf(dt_secs * 60.0);
                let nb = self.radial_bloom + (1.0 - self.radial_bloom) * kr;
                if 1.0 - nb < 0.015 {
                    self.radial_bloom = 1.0;
                } else {
                    self.radial_bloom = nb;
                    moving = true;
                }
            }
        } else {
            self.radial_was_open = false;
            self.radial_bloom = 1.0;
        }
        self.active = moving;
    }

    /// Advance spring interpolation toward `layout`'s target rectangles and update radial bloom.
    pub fn step(
        &mut self,
        now: Instant,
        layout: &ClusterViewportLayout,
        hub_ep: ClusterEndpoint,
        radial_open: bool,
    ) -> ClusterViewportLayout {
        let dt_secs = self.last_tick.map_or(1.0 / 60.0, |prev| {
            now.saturating_duration_since(prev)
                .as_secs_f32()
                .clamp(0.001, 0.05)
        });
        self.last_tick = Some(now);

        let recentered = self.last_center.is_some_and(|prev| prev != hub_ep);
        let first_frame = self.last_center.is_none();
        self.last_center = Some(hub_ep);

        // Frame-rate-independent `0.24` spring calibrated to 60 Hz (~200 ms settle).
        let k = 1.0 - (1.0 - 0.24_f32).powf(dt_secs * 60.0);
        let [hub_cx, hub_cy] = layout.hub_rect.center();

        let mut any_moving = false;
        let mut next_cards: HashMap<ClusterEndpoint, AnimatedCardRect> =
            HashMap::with_capacity(layout.placed_cards.len());
        let mut animated_layout = layout.clone();

        for slot in &mut animated_layout.placed_cards {
            let target = slot.rect;
            let cur = if first_frame {
                target
            } else if let Some(prev) = self.cards.get(&slot.endpoint) {
                prev.rect
            } else if recentered {
                // Newly arriving neighbor smoothly glides out from 28% toward Hub center.
                let [tx, ty] = target.center();
                let sx = tx + (hub_cx - tx) * 0.28;
                let sy = ty + (hub_cy - ty) * 0.28;
                Rect::new(sx - target.w * 0.5, sy - target.h * 0.5, target.w, target.h)
            } else {
                target
            };

            let nx = cur.x + (target.x - cur.x) * k;
            let ny = cur.y + (target.y - cur.y) * k;
            let nw = cur.w + (target.w - cur.w) * k;
            let nh = cur.h + (target.h - cur.h) * k;

            let settled = (nx - target.x).abs() < 0.35
                && (ny - target.y).abs() < 0.35
                && (nw - target.w).abs() < 0.35
                && (nh - target.h).abs() < 0.35;
            let resolved = if settled {
                target
            } else {
                any_moving = true;
                Rect::new(nx, ny, nw, nh)
            };

            slot.rect = resolved;
            if slot.sector.is_none() {
                animated_layout.hub_rect = resolved;
            }
            next_cards.insert(slot.endpoint, AnimatedCardRect { rect: resolved });
        }
        self.cards = next_cards;

        // Radial Halo bloom easing (`0.22 -> 1.0` over ~180 ms on open).
        if radial_open {
            if !self.radial_was_open {
                self.radial_bloom = 0.22;
                self.radial_was_open = true;
                any_moving = true;
            } else if self.radial_bloom < 1.0 {
                let rk = 1.0 - (1.0 - 0.30_f32).powf(dt_secs * 60.0);
                let nb = self.radial_bloom + (1.0 - self.radial_bloom) * rk;
                if 1.0 - nb < 0.015 {
                    self.radial_bloom = 1.0;
                } else {
                    self.radial_bloom = nb;
                    any_moving = true;
                }
            }
        } else {
            self.radial_was_open = false;
            self.radial_bloom = 1.0;
        }

        self.active = any_moving;
        animated_layout
    }
}

/// Mapping from logical cluster coordinates (and solved card/wire anchors) into exact
/// rendered screen-space coordinates for `BaseFloat` overlays and `RadialHalo` anchoring.
#[derive(Clone, Debug)]
pub struct ClusterTransform {
    pub ox: f32,
    pub oy: f32,
    pub sx: f32,
    pub sy: f32,
    pub layout: ClusterViewportLayout,
    logical_to_screen: Vec<([f32; 2], [f32; 2])>,
}

impl ClusterTransform {
    pub fn from_layout(layout: ClusterViewportLayout, cluster: &ClusterGraphView) -> Self {
        let bounds = layout.canvas_rect;
        let sx = (bounds.w / CLUSTER_CANVAS_W).clamp(0.45, 1.15);
        let sy = (bounds.h / CLUSTER_CANVAS_H).clamp(0.45, 1.15);
        let used_w = CLUSTER_CANVAS_W * sx;
        let used_h = CLUSTER_CANVAS_H * sy;
        let ox = bounds.x + (bounds.w - used_w) * 0.5;
        let oy = bounds.y + (bounds.h - used_h) * 0.5;

        let mut logical_to_screen = Vec::new();
        for slot in &layout.placed_cards {
            if let Some(card) = card_for_slot(cluster, slot) {
                logical_to_screen.push((card.rect.center(), slot.rect.center()));
            }
        }
        let wires = build_screen_wires(cluster, &layout);
        for sw in &wires {
            logical_to_screen.push((sw.view.midpoint, sw.midpoint));
        }

        Self {
            ox,
            oy,
            sx,
            sy,
            layout,
            logical_to_screen,
        }
    }

    #[inline]
    pub fn map_point(&self, pt: [f32; 2]) -> [f32; 2] {
        // Prefer exact card-center / wire-midpoint match when anchoring Radial Halos.
        let mut best: Option<(f32, [f32; 2])> = None;
        for &(src, dst) in &self.logical_to_screen {
            let dx = src[0] - pt[0];
            let dy = src[1] - pt[1];
            let d2 = dx * dx + dy * dy;
            if d2 <= 25.0 && best.is_none_or(|(bd, _)| d2 < bd) {
                best = Some((d2, dst));
            }
        }
        if let Some((_, dst)) = best {
            return dst;
        }
        [self.ox + pt[0] * self.sx, self.oy + pt[1] * self.sy]
    }
}

fn card_for_slot<'a>(
    cluster: &'a ClusterGraphView,
    slot: &PlacedCard,
) -> Option<&'a ClusterCardView> {
    match slot.sector {
        None => Some(&cluster.hub),
        Some(CompassDir::North) => cluster.north.get(slot.index_in_sector),
        Some(CompassDir::West) => cluster.west.get(slot.index_in_sector),
        Some(CompassDir::East) => cluster.east.get(slot.index_in_sector),
        Some(CompassDir::South) => cluster.south.get(slot.index_in_sector),
    }
}

/// Render the Compass Cluster base layer (`base`) and return [`ClusterTransform`] for
/// `base_float` pills and radial anchoring.
pub fn draw_cluster_canvas(
    dl: &mut DisplayList,
    rect: Rect,
    cluster: &ClusterGraphView,
    anim: Option<&mut ClusterAnimState>,
    radial_open: bool,
    theme: &Theme,
) -> ClusterTransform {
    let base_layout = ClusterViewportLayout::compute(rect, cluster);
    let layout = if let Some(state) = anim {
        state.step(
            Instant::now(),
            &base_layout,
            cluster.hub.endpoint,
            radial_open,
        )
    } else {
        base_layout
    };
    let xform = ClusterTransform::from_layout(layout.clone(), cluster);
    if rect.is_empty() {
        return xform;
    }

    dl.with_clip(rect, |dl| {
        // 1. Sleek `Ctx › Hub › Cursor` breadcrumb header bar.
        if !layout.breadcrumb_rect.is_empty() {
            draw_breadcrumb_bar(dl, layout.breadcrumb_rect, cluster, theme);
        }

        if !layout.canvas_rect.is_empty() {
            dl.with_clip(layout.canvas_rect, |dl| {
                // 2. Quiet `30 px` dot-matrix grid & subtle compass sector watermarks.
                draw_dot_matrix_backdrop(dl, &layout, theme);

                // 3. Bezier `SmartWire` curves with staggered Hub ports & beat-synced orbs (only while active).
                let screen_wires = build_screen_wires(cluster, &layout);
                draw_cluster_wire_strokes(
                    dl,
                    &screen_wires,
                    cluster.transport_active,
                    cluster.beat_phase,
                    theme,
                );

                // 4. Compact sector satellite cards + Hero Hub card on top.
                let dimmed = cluster.drawer_has_focus;
                for slot in &layout.placed_cards {
                    if slot.sector.is_some() {
                        if let Some(card) = card_for_slot(cluster, slot) {
                            draw_cluster_card(dl, slot.rect, card, dimmed, theme);
                        }
                    }
                }
                draw_cluster_card(dl, layout.hub_rect, &cluster.hub, dimmed, theme);
            });
        }
    });
    xform
}

/// Render floating Compass Cluster badges on `base_float` strictly above base text and
/// below modal overlays: inline wire pills, sector overflow pills (`▲/▼/◀/▶ +N`),
/// inline `f`/`ff` Flash `SafeTag` pills, 2-hop outer flash tray, and armed `a` ghost slots.
pub fn draw_cluster_float_layer(
    dl: &mut DisplayList,
    rect: Rect,
    cluster: &ClusterGraphView,
    xform: &ClusterTransform,
    theme: &Theme,
) {
    let canvas_rect = xform.layout.canvas_rect;
    if rect.is_empty() || canvas_rect.is_empty() {
        return;
    }
    dl.with_clip(canvas_rect, |dl| {
        // 1. Inline wire pills (focus-gated neutral suppression + `[w/i/x]` affordance on focus).
        if !cluster.wires.is_empty() {
            let card_rects: Vec<Rect> = xform.layout.placed_cards.iter().map(|c| c.rect).collect();
            let screen_wires = build_screen_wires(cluster, &xform.layout);
            draw_cluster_wire_pills(dl, &screen_wires, &card_rects, canvas_rect, theme);
        }

        // 2. Dynamic sector overflow pills (`▲ +N`, `▼ +M`, `◀ +N`, `▶ +M`).
        for pill in &xform.layout.overflow_pills {
            let mut st = PillStyle::badge(theme.accent.focus, theme);
            st.font_size = 10.0;
            st.pad_x = 5.0;
            st.fill = theme.dimmed(theme.surface.overlay, 0.94);
            let w = measure_pill_width(&pill.label, st, theme).max(pill.rect.w);
            let [cx, _] = pill.rect.center();
            let r = Rect::new(
                (cx - w * 0.5).clamp(
                    canvas_rect.x + 4.0,
                    (canvas_rect.right() - w - 4.0).max(canvas_rect.x + 4.0),
                ),
                pill.rect.y,
                w,
                pill.rect.h,
            );
            draw_pill(dl, r, &pill.label, st, theme);
        }

        // 3. Inline `f`/`ff` Flash `SafeTag` pills stamped directly on visible cards (zero Hub occlusion).
        if cluster.flash_active {
            for slot in &xform.layout.placed_cards {
                if let Some(card) = card_for_slot(cluster, slot) {
                    if let Some(ftag) = card.flash_tag {
                        let tag_s = ftag.as_char().to_string();
                        let tag_h = if card.is_hub { 18.0 } else { 16.0 };
                        let tag_y = slot.rect.y + if card.is_hub { 7.0 } else { 6.0 };
                        let tag_x = slot.rect.x + 9.0;
                        let _ = draw_safe_tag(
                            dl,
                            tag_x,
                            tag_y,
                            tag_h,
                            &tag_s,
                            true,
                            theme.accent.edit,
                            theme,
                        );
                    }
                }
            }

            // Compact non-occluding bottom tray for 2-hop (`ff`) outer targets off-canvas.
            if cluster.flash_two_hop && !cluster.flash_outer.is_empty() {
                draw_two_hop_flash_tray(dl, canvas_rect, &cluster.flash_outer, theme);
            }
        }

        // 4. On-demand `a` Attach ghost slots (strictly while `a` is armed).
        for ghost in &cluster.ghosts {
            if !ghost.armed {
                continue;
            }
            if let Some((_, gr)) = xform
                .layout
                .ghost_rects
                .iter()
                .find(|(d, _)| *d == ghost.dir)
            {
                draw_ghost_slot(dl, *gr, ghost, theme);
            }
        }
    });
}

fn draw_two_hop_flash_tray(
    dl: &mut DisplayList,
    canvas_rect: Rect,
    outer: &[(cadence_app::view::prelude::SafeTag, String)],
    theme: &Theme,
) {
    let tray_h = 26.0;
    let tray_y = (canvas_rect.bottom() - tray_h - 6.0).max(canvas_rect.y + 4.0);
    let tray_rect = Rect::new(
        canvas_rect.x + 16.0,
        tray_y,
        (canvas_rect.w - 32.0).max(0.0),
        tray_h,
    );
    if tray_rect.w < 120.0 {
        return;
    }
    dl.panel(
        tray_rect,
        theme.translucent_overlay(0.92),
        theme.subtle_border(theme.accent.edit),
        theme.radii.pill,
        1.2,
        theme.glow.edit_border * 0.25,
    );

    let mut x = tray_rect.x + 8.0;
    let limit_x = tray_rect.right() - 8.0;
    let lbl = "2-HOP";
    let lbl_w = mono_text_width(lbl, 10.0, theme) + 6.0;
    draw_mono_text(
        dl,
        Rect::new(x, tray_rect.y, lbl_w, tray_h),
        lbl,
        10.0,
        true,
        theme.accent.edit,
        TextAlign::Left,
        theme,
    );
    x += lbl_w + 6.0;

    let tag_h = 17.0;
    let tag_y = tray_rect.y + (tray_h - tag_h) * 0.5;
    for (tag, name) in outer {
        let name_w = mono_text_width(name, 10.5, theme).min(110.0);
        let needed = 22.0 + name_w + 12.0;
        if x + needed > limit_x {
            break;
        }
        let s = tag.as_char().to_string();
        let tw = draw_safe_tag(dl, x, tag_y, tag_h, &s, true, theme.accent.edit, theme);
        x += tw + 4.0;
        draw_mono_text(
            dl,
            Rect::new(x, tray_rect.y, name_w, tray_h),
            name,
            10.5,
            false,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );
        x += name_w + 10.0;
    }
}

fn draw_breadcrumb_bar(
    dl: &mut DisplayList,
    rect: Rect,
    cluster: &ClusterGraphView,
    theme: &Theme,
) {
    dl.fill(rect, theme.surface.recessed);
    dl.fill(
        Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0),
        theme.border.subtle,
    );

    let right_hint = if cluster.flash_active {
        if cluster.flash_two_hop {
            "FLASH 2-HOP · press highlighted tag · Esc cancel"
        } else {
            "FLASH · press tag · f again for 2-hop · Esc cancel"
        }
    } else if !cluster.ghosts.is_empty() {
        "ATTACH ARMED · press h (Input) · l (Out) · k (Ctx) · j (Mod) · Esc"
    } else {
        "hjkl roam · Enter recenter · f flash · a attach"
    };

    let hint_font = 10.5;
    let hint_w = mono_text_width(right_hint, hint_font, theme).min(rect.w * 0.44);
    let hint_x = rect.right() - hint_w - 12.0;
    if rect.w >= 540.0 {
        draw_mono_text(
            dl,
            Rect::new(hint_x, rect.y, hint_w, rect.h),
            right_hint,
            hint_font,
            cluster.flash_active || !cluster.ghosts.is_empty(),
            if cluster.flash_active || !cluster.ghosts.is_empty() {
                theme.accent.edit
            } else {
                theme.text.muted
            },
            TextAlign::Right,
            theme,
        );
    }

    let max_left_w = if rect.w >= 540.0 {
        (hint_x - (rect.x + 12.0) - 12.0).max(80.0)
    } else {
        (rect.w - 24.0).max(80.0)
    };
    let trail = if let Some(cur) = &cluster.breadcrumb_cursor {
        format!(
            "Ctx: {}  ›  Hub: {}  ›  Cursor: {}",
            cluster.breadcrumb_ctx, cluster.breadcrumb_hub, cur
        )
    } else {
        format!(
            "Ctx: {}  ›  Hub: {}  [{}]",
            cluster.breadcrumb_ctx, cluster.breadcrumb_hub, cluster.hub_kind_badge
        )
    };
    draw_mono_text(
        dl,
        Rect::new(rect.x + 12.0, rect.y, max_left_w, rect.h),
        &trail,
        11.0,
        false,
        theme.text.secondary,
        TextAlign::Left,
        theme,
    );
}

fn draw_dot_matrix_backdrop(dl: &mut DisplayList, layout: &ClusterViewportLayout, theme: &Theme) {
    let rect = layout.canvas_rect;
    let dot_col = theme.dimmed(
        theme.border.grid_bar,
        if theme.is_light() { 0.45 } else { 0.48 },
    );

    // Align 30 px dot matrix around canvas center so dots frame the Hub symmetrically.
    let [cx, cy] = rect.center();
    let start_x = cx - ((cx - rect.x) / DOT_GRID_STEP).floor() * DOT_GRID_STEP;
    let start_y = cy - ((cy - rect.y) / DOT_GRID_STEP).floor() * DOT_GRID_STEP;

    let mut y = start_y;
    while y < rect.bottom() - 4.0 {
        if y > rect.y + 4.0 {
            let mut x = start_x;
            while x < rect.right() - 4.0 {
                if x > rect.x + 4.0 {
                    dl.fill(Rect::new(x - 1.0, y - 1.0, 2.0, 2.0), dot_col);
                }
                x += DOT_GRID_STEP;
            }
        }
        y += DOT_GRID_STEP;
    }

    // Quiet compass sector watermarks placed strictly in the outer margins.
    if rect.h >= 340.0 {
        let lbl_col = theme.dimmed(theme.text.muted, 0.52);
        let [_, hy] = layout.hub_rect.center();
        if layout.west_col_right - SAT_CARD_W - rect.x >= 96.0 {
            draw_mono_text(
                dl,
                Rect::new(rect.x + 12.0, hy - 8.0, 96.0, 16.0),
                "W · IN [h]",
                10.0,
                false,
                lbl_col,
                TextAlign::Left,
                theme,
            );
        }
        if rect.right() - (layout.east_col_left + SAT_CARD_W) >= 96.0 {
            draw_mono_text(
                dl,
                Rect::new(rect.right() - 108.0, hy - 8.0, 96.0, 16.0),
                "E · OUT [l]",
                10.0,
                false,
                lbl_col,
                TextAlign::Right,
                theme,
            );
        }
    }
}

/// Build screen-space Bezier wire geometry directly from visible card rects with
/// cleanly staggered Hub edge anchor ports per sector.
fn build_screen_wires<'a>(
    cluster: &'a ClusterGraphView,
    layout: &ClusterViewportLayout,
) -> Vec<ScreenWire<'a>> {
    let hub_ep = cluster.hub.endpoint;
    let hub_rect = layout.hub_rect;

    // Collect visible wires grouped by sector so we stagger Hub port anchors cleanly.
    let mut by_sector: [Vec<(&'a SmartWireView, Rect, usize)>; 4] = Default::default();
    for w in &cluster.wires {
        let neighbor_ep = if w.from == hub_ep { w.to } else { w.from };
        let Some(slot) = layout
            .placed_cards
            .iter()
            .find(|c| c.endpoint == neighbor_ep)
        else {
            continue;
        };
        let sec_idx = match w.sector {
            CompassDir::North => 0,
            CompassDir::West => 1,
            CompassDir::East => 2,
            CompassDir::South => 3,
        };
        by_sector[sec_idx].push((w, slot.rect, slot.index_in_sector));
    }

    let mut out = Vec::with_capacity(cluster.wires.len());
    for group in &mut by_sector {
        group.sort_by_key(|(_, _, idx)| *idx);
        let count = group.len();
        for (slot_i, &(w, neighbor_rect, _)) in group.iter().enumerate() {
            let hub_t = staggered_port_fraction(slot_i, count);
            let (hub_anchor, neighbor_anchor) = match w.sector {
                CompassDir::North => (
                    [hub_rect.x + hub_rect.w * hub_t, hub_rect.y],
                    [
                        neighbor_rect.x + neighbor_rect.w * 0.5,
                        neighbor_rect.bottom(),
                    ],
                ),
                CompassDir::South => (
                    [hub_rect.x + hub_rect.w * hub_t, hub_rect.bottom()],
                    [neighbor_rect.x + neighbor_rect.w * 0.5, neighbor_rect.y],
                ),
                CompassDir::West => (
                    [hub_rect.x, hub_rect.y + hub_rect.h * hub_t],
                    [
                        neighbor_rect.right(),
                        neighbor_rect.y + neighbor_rect.h * 0.5,
                    ],
                ),
                CompassDir::East => (
                    [hub_rect.right(), hub_rect.y + hub_rect.h * hub_t],
                    [neighbor_rect.x, neighbor_rect.y + neighbor_rect.h * 0.5],
                ),
            };
            let hub_is_source = w.from == hub_ep;
            let (p0, p3) = if hub_is_source {
                (hub_anchor, neighbor_anchor)
            } else {
                (neighbor_anchor, hub_anchor)
            };
            let (ctrl1, ctrl2) = match w.sector {
                CompassDir::West | CompassDir::East => {
                    let mx = (p0[0] + p3[0]) * 0.5;
                    ([mx, p0[1]], [mx, p3[1]])
                }
                CompassDir::North | CompassDir::South => {
                    let my = (p0[1] + p3[1]) * 0.5;
                    ([p0[0], my], [p3[0], my])
                }
            };
            let midpoint = [
                0.125 * p0[0] + 0.375 * ctrl1[0] + 0.375 * ctrl2[0] + 0.125 * p3[0],
                0.125 * p0[1] + 0.375 * ctrl1[1] + 0.375 * ctrl2[1] + 0.125 * p3[1],
            ];
            out.push(ScreenWire {
                view: w,
                p0,
                ctrl1,
                ctrl2,
                p3,
                midpoint,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::AudioTelemetry;
    use cadence_app::{App, MemoryHostIo};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn compute_window_always_keeps_focused_card_visible() {
        assert_eq!(compute_window(4, 6, Some(2)), (0, 4));
        for focus in 0..8 {
            let (s, e) = compute_window(8, 5, Some(focus));
            assert_eq!(e - s, 5);
            assert!(
                focus >= s && focus < e,
                "focus {focus} must lie inside [{s}, {e})"
            );
        }
        assert_eq!(compute_window(8, 5, None), (0, 5));
    }

    #[test]
    fn spring_animation_converges_and_settles_to_idle() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app = App::with_host_io(io);
        let master = app.project().graph.master_bus_id().unwrap();
        let start_sec = app.project().start_section;

        let tel = AudioTelemetry::default();
        let rect = Rect::new(0.0, 82.0, 1440.0, 790.0);
        let mut anim = ClusterAnimState::default();

        let v0 = app.workspace_view(&tel);
        let l0 = ClusterViewportLayout::compute(rect, &v0.cluster);
        let t0 = Instant::now();
        let _ = anim.step(t0, &l0, v0.cluster.hub.endpoint, false);
        assert!(!anim.is_active(), "first frame snaps cleanly to rest");

        // Recenter onto Master bus and step frames every 16ms (~200ms).
        app.commit_center(master);
        assert_ne!(start_sec, master);
        let v1 = app.workspace_view(&tel);
        let l1 = ClusterViewportLayout::compute(rect, &v1.cluster);
        let mut t = t0;
        let mut settled_frame = None;
        for frame in 1..=40 {
            t += Duration::from_millis(16);
            let _ = anim.step(t, &l1, v1.cluster.hub.endpoint, true);
            if frame == 1 {
                assert!(anim.is_active(), "radial bloom + recenter activates spring");
            }
            if !anim.is_active() {
                settled_frame = Some(frame);
                break;
            }
        }
        assert!(
            settled_frame.is_some_and(|f| f <= 30),
            "spring must settle cleanly to zero-CPU idle within ~400ms, got {settled_frame:?}"
        );
    }
}
