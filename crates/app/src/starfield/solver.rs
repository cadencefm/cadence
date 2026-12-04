//! Pure deterministic Stationary 4-Quadrant Causal Starfield layout solver
//! (`solve_starfield`) with zero persisted world coordinates, local `±X`/`±Y`
//! Hero breathing, West-margin Rank-0 Material routing, South `Score` subgraph,
//! and large-graph (`> 50` nodes) broadcast wire collapsing.

use super::{StarfieldState, CAM_FIT_PADDING_PX, CAM_ZOOM_MAX, CAM_ZOOM_MIN};
use crate::cluster::{body_kind_rank, endpoint_domain, LayoutRect};
use crate::keys::CompassDir;
use crate::score_walk::{walk_score, ScoreTimeline};
use cadence_core::graph::{
    coerce_port, out_port_signal, BusRole, ClusterEndpoint, GroupId, NodeBody, NodeId,
    PortCoercion, Project, ProjectGraph, ScoreTransition, SignalKind, SmartWire, WireId,
    WirePayload,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// World-space card width for resting Starfield nodes (logical px).
pub const STARFIELD_CARD_W: f32 = 204.0;
/// World-space card height for resting Starfield nodes (logical px).
pub const STARFIELD_CARD_H: f32 = 56.0;
/// World-space card width for the active Living Hero faceplate (logical px).
pub const STARFIELD_HERO_W: f32 = 244.0;
/// World-space card height for the active Living Hero faceplate (logical px).
pub const STARFIELD_HERO_H: f32 = 84.0;
/// Horizontal column pitch between adjacent causal ranks (logical px).
/// Guarantees `>= 116 px` baseline corridor (`320 - 204`) before Hero breathing.
pub const RANK_COL_STEP_X: f32 = 320.0;
/// Extra horizontal offset separating `Master Out` to the East of `Group`/`Return` buses.
pub const MASTER_SUBCOL_OFFSET_X: f32 = 296.0;
/// Vertical lane pitch between cards in the same causal rank (logical px).
pub const LANE_STEP_Y: f32 = 96.0;
/// Vertical separation between the causal signal field and the dedicated South `Score` subgraph.
pub const SCORE_BAND_GAP_Y: f32 = 128.0;
/// Horizontal spacing between `Section` cards along the South `Score` subgraph.
pub const SCORE_COL_STEP_X: f32 = 264.0;
/// Local `±X` Hero breathing offset opening `>= 80 px` clickable wire corridors around the Hero.
pub const HERO_BREATH_X_PX: f32 = 48.0;
/// Local `±Y` Hero breathing offset clearing vertical neighbors around the Hero.
pub const HERO_BREATH_Y_PX: f32 = 26.0;
/// Guaranteed minimum clickable horizontal wire corridor flanking the active Living Hero.
pub const HERO_WIRE_CORRIDOR_MIN_PX: f32 = 80.0;
/// Outward bow offset along the West margin for Rank-0 internal Material-to-Material links.
pub const WEST_MARGIN_ARC_OFFSET_PX: f32 = 64.0;
/// Horizontal bow scale factor for standard Left -> Right causal Bezier wires.
pub const CAUSAL_BEZIER_TANGENT_FACTOR: f32 = 0.42;
/// Minimum horizontal tangent handle length for causal Bezier wires.
pub const CAUSAL_BEZIER_MIN_TANGENT_PX: f32 = 44.0;
/// Vertical arch offset for South `Score` roadmap transitions (Volta North / LoopBack South).
pub const SCORE_WIRE_ARCH_PX: f32 = 52.0;
/// Graph node count threshold above which distant non-1-hop broadcast wires collapse automatically.
pub const BROADCAST_COLLAPSE_NODE_THRESHOLD: usize = 50;
/// Minimum causal rank span required for a non-1-hop broadcast wire to collapse on large graphs.
pub const BROADCAST_COLLAPSE_MIN_RANK_SPAN: u8 = 3;
/// Directional cone off-axis penalty weight for 2D `hjkl` roaming across the Starfield.
const ROAM_OFF_AXIS_WEIGHT: f32 = 2.4;
/// Minimum primary-axis displacement (px) to consider a candidate in a compass direction.
const ROAM_MIN_PRIMARY_DELTA_PX: f32 = 8.0;

/// Four causal West -> East signal ranks plus the dedicated South `Score` subgraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CausalRank {
    /// Rank 0 (West): Material generators, transforms, and modulators.
    Material = 0,
    /// Rank 1 (Center-Left): Audio voice sources, splitters, and hardware input.
    Voices = 1,
    /// Rank 2 (Center-Right): Tone shaping, dynamics, time/space FX, and envelopes.
    Processing = 2,
    /// Rank 3 (East): Console `Group`/`Return` buses feeding `Master Out`.
    Buses = 3,
    /// Dedicated South subgraph: `Section` nodes and `Score` roadmap transitions.
    Score = 4,
}

impl CausalRank {
    #[inline]
    pub const fn index(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Material => "Material",
            Self::Voices => "Voices",
            Self::Processing => "Processing",
            Self::Buses => "Buses & Master",
            Self::Score => "Score",
        }
    }
}

/// Authoritative SPOT mapping every [`NodeBody`] variant onto its deterministic [`CausalRank`].
#[inline]
pub const fn classify_causal_rank(body: &NodeBody) -> CausalRank {
    match body {
        NodeBody::Notes(_)
        | NodeBody::Euclidean(_)
        | NodeBody::Transform(_)
        | NodeBody::Curve(_)
        | NodeBody::Lfo(_)
        | NodeBody::Macro(_) => CausalRank::Material,

        NodeBody::Vco(_)
        | NodeBody::Sampler(_)
        | NodeBody::Noise(_)
        | NodeBody::Resonator(_)
        | NodeBody::Split(_)
        | NodeBody::AudioIn(_) => CausalRank::Voices,

        NodeBody::Filter(_)
        | NodeBody::Vca(_)
        | NodeBody::Drive(_)
        | NodeBody::Eq(_)
        | NodeBody::Delay(_)
        | NodeBody::Reverb(_)
        | NodeBody::Chorus(_)
        | NodeBody::Compressor(_)
        | NodeBody::Limiter(_)
        | NodeBody::LoFi(_)
        | NodeBody::Env(_) => CausalRank::Processing,

        NodeBody::Bus(_) => CausalRank::Buses,

        NodeBody::Section(_) => CausalRank::Score,
    }
}

/// Routing geometry strategy applied to a [`StarfieldWire`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireRouteKind {
    /// Standard West -> East cubic Bezier wire between causal ranks.
    CausalBezier,
    /// Rank-0 internal Material link routed smoothly along the West margin.
    WestMarginArc,
    /// South `Score` roadmap transition wire (`Next`, `VoltaPass`, `LoopBack`, `D.S.`, `D.C.`, `Coda`).
    ScoreRoadmap,
    /// Distant non-1-hop broadcast wire (`> 50` nodes, rank span `>= 3`) collapsed to endpoint badges.
    CollapsedBroadcast,
}

/// Deterministic Starfield placement for one node or folded-group proxy card.
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldNode {
    pub endpoint: ClusterEndpoint,
    pub rank: CausalRank,
    pub sub_col: u8,
    pub lane: usize,
    /// Canonical stationary world X coordinate (strictly invariant under Hero breathing).
    pub world_x: f32,
    /// Canonical stationary world Y coordinate (strictly invariant under Hero breathing).
    pub world_y: f32,
    /// Ephemeral local Hero breathing X projection offset.
    pub breath_dx: f32,
    /// Ephemeral local Hero breathing Y projection offset.
    pub breath_dy: f32,
    pub width: f32,
    pub height: f32,
    pub domain: SignalKind,
    pub is_hero: bool,
    pub is_focused: bool,
    pub is_active_context: bool,
}

impl StarfieldNode {
    /// Canonical stationary world rectangle (strictly invariant under Hero expansion/breathing).
    #[inline]
    pub const fn canonical_rect(&self) -> LayoutRect {
        LayoutRect {
            x: self.world_x,
            y: self.world_y,
            w: STARFIELD_CARD_W,
            h: STARFIELD_CARD_H,
        }
    }

    /// Projected display rectangle applying ephemeral local Hero breathing `(breath_dx, breath_dy)`.
    #[inline]
    pub const fn projected_rect(&self) -> LayoutRect {
        LayoutRect {
            x: self.world_x + self.breath_dx,
            y: self.world_y + self.breath_dy,
            w: self.width,
            h: self.height,
        }
    }
}

/// Deterministic routed Bezier wire inside [`StarfieldLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldWire {
    pub wire_id: WireId,
    pub from: ClusterEndpoint,
    pub to: ClusterEndpoint,
    pub domain: SignalKind,
    pub coercion: Option<PortCoercion>,
    pub route_kind: WireRouteKind,
    pub p0: [f32; 2],
    pub ctrl1: [f32; 2],
    pub ctrl2: [f32; 2],
    pub p3: [f32; 2],
    pub midpoint: [f32; 2],
    pub corridor_px: f32,
    pub collapsed: bool,
    pub rank_span: u8,
    pub muted: bool,
    pub summary: Option<String>,
}

/// Axis-aligned bounding box of the entire solved Starfield in canonical world coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StarfieldBounds {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl StarfieldBounds {
    #[inline]
    pub const fn width(self) -> f32 {
        (self.max_x - self.min_x).max(0.0)
    }

    #[inline]
    pub const fn height(self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }

    #[inline]
    pub const fn center(self) -> [f32; 2] {
        [
            (self.min_x + self.max_x) * 0.5,
            (self.min_y + self.max_y) * 0.5,
        ]
    }
}

/// Complete pure deterministic Stationary 4-Quadrant Causal Starfield layout.
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldLayout {
    pub active_section: NodeId,
    pub center_id: NodeId,
    pub focus_id: ClusterEndpoint,
    pub nodes: Vec<StarfieldNode>,
    pub wires: Vec<StarfieldWire>,
    pub bounds: StarfieldBounds,
    pub broadcast_collapsed_count: usize,
}

impl StarfieldLayout {
    #[inline]
    pub fn node_for(&self, ep: ClusterEndpoint) -> Option<&StarfieldNode> {
        self.nodes.iter().find(|n| n.endpoint == ep)
    }

    /// Compute the Fit camera zoom factor placing all nodes inside `(viewport_w, viewport_h)`.
    pub fn fit_zoom(&self, viewport_w: f32, viewport_h: f32) -> f32 {
        let span_w = (self.bounds.width() + CAM_FIT_PADDING_PX * 2.0).max(1.0);
        let span_h = (self.bounds.height() + CAM_FIT_PADDING_PX * 2.0).max(1.0);
        let zx = viewport_w.max(1.0) / span_w;
        let zy = viewport_h.max(1.0) / span_h;
        zx.min(zy).clamp(CAM_ZOOM_MIN, CAM_ZOOM_MAX)
    }

    /// Pure 2D spatial directional roaming across canonical `(world_x, world_y)` coordinates.
    pub fn roam_direction(
        &self,
        from: ClusterEndpoint,
        dir: CompassDir,
    ) -> Option<ClusterEndpoint> {
        let origin = self.node_for(from)?;
        let [ox, oy] = origin.canonical_rect().center();
        let mut best: Option<(f32, ClusterEndpoint)> = None;

        for cand in &self.nodes {
            if cand.endpoint == from {
                continue;
            }
            let [cx, cy] = cand.canonical_rect().center();
            let dx = cx - ox;
            let dy = cy - oy;
            let (primary, off_axis) = match dir {
                CompassDir::West => (-dx, dy.abs()),
                CompassDir::East => (dx, dy.abs()),
                CompassDir::North => (-dy, dx.abs()),
                CompassDir::South => (dy, dx.abs()),
            };
            if primary < ROAM_MIN_PRIMARY_DELTA_PX {
                continue;
            }
            let score = primary + off_axis * ROAM_OFF_AXIS_WEIGHT;
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, cand.endpoint));
            }
        }
        best.map(|(_, ep)| ep)
    }

    /// Collect the clockwise-ordered 1-hop wired neighborhood ring around `center` for `[`/`]` cycling.
    pub fn one_hop_ring(&self, center: ClusterEndpoint) -> Vec<ClusterEndpoint> {
        let Some(hero) = self.node_for(center) else {
            return Vec::new();
        };
        let [hx, hy] = hero.canonical_rect().center();
        let mut neighbors: BTreeSet<ClusterEndpoint> = BTreeSet::new();
        for w in &self.wires {
            if w.from == center && w.to != center {
                neighbors.insert(w.to);
            } else if w.to == center && w.from != center {
                neighbors.insert(w.from);
            }
        }
        let mut ordered: Vec<(f32, ClusterEndpoint)> = neighbors
            .into_iter()
            .filter_map(|ep| {
                let n = self.node_for(ep)?;
                let [nx, ny] = n.canonical_rect().center();
                let angle = (ny - hy).atan2(nx - hx);
                Some((angle, ep))
            })
            .collect();
        ordered.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        ordered.into_iter().map(|(_, ep)| ep).collect()
    }

    /// Cycle `focus` forward (`delta = +1`, `]`) or backward (`delta = -1`, `[`) around `center`'s
    /// 1-hop neighborhood ring, falling back to rank-order siblings when `center` has no wires.
    pub fn cycle_sibling(
        &self,
        center: ClusterEndpoint,
        focus: ClusterEndpoint,
        delta: isize,
    ) -> Option<ClusterEndpoint> {
        let mut ring = self.one_hop_ring(center);
        if ring.is_empty() {
            let hero_rank = self.node_for(center)?.rank;
            ring = self
                .nodes
                .iter()
                .filter(|n| n.rank == hero_rank && n.endpoint != center)
                .map(|n| n.endpoint)
                .collect();
        }
        if ring.is_empty() {
            return None;
        }
        if let Some(pos) = ring.iter().position(|&ep| ep == focus) {
            let next = (pos as isize + delta).rem_euclid(ring.len() as isize) as usize;
            Some(ring[next])
        } else if delta >= 0 {
            ring.first().copied()
        } else {
            ring.last().copied()
        }
    }
}

/// Pure deterministic Stationary 4-Quadrant Causal Starfield solver with ZERO persisted
/// pixel coordinates.
pub fn solve_starfield(
    project: &Project,
    active_section: NodeId,
    state: &StarfieldState,
) -> StarfieldLayout {
    let timeline = walk_score(project);
    solve_starfield_with_timeline(project, active_section, state, &timeline)
}

/// Deterministic Starfield solver reusing a precomputed [`ScoreTimeline`] (60 Hz cache path).
pub fn solve_starfield_with_timeline(
    project: &Project,
    active_section: NodeId,
    state: &StarfieldState,
    timeline: &ScoreTimeline,
) -> StarfieldLayout {
    let graph = &project.graph;
    let center_id = if graph.node(state.center_id).is_some() {
        state.center_id
    } else {
        project.start_section
    };
    let focus_id = match state.focus_id {
        ClusterEndpoint::Node(nid) if graph.node(nid).is_some() => ClusterEndpoint::Node(nid),
        ClusterEndpoint::FoldedGroup(gid)
            if graph
                .group(gid)
                .is_some_and(|g| state.is_group_folded_in_view(g)) =>
        {
            ClusterEndpoint::FoldedGroup(gid)
        }
        _ => ClusterEndpoint::Node(center_id),
    };
    let hero_ep = effective_starfield_endpoint(graph, center_id, state);

    let active_nodes_in_sec: BTreeSet<NodeId> = project
        .resolve_section(active_section)
        .map(|r| r.active_nodes)
        .unwrap_or_default();

    let mut score_order: BTreeMap<NodeId, u32> = BTreeMap::new();
    for sp in &timeline.spans {
        score_order.entry(sp.section_id).or_insert(sp.index as u32);
    }

    // 1. Collect unique visible endpoints honoring ephemeral fold peeks.
    let mut visible_endpoints: BTreeSet<ClusterEndpoint> = BTreeSet::new();
    for &nid in graph.nodes().keys() {
        visible_endpoints.insert(effective_starfield_endpoint(graph, nid, state));
    }

    // 2. Partition endpoints into causal ranks (0..=3) + South Score subgraph.
    let mut rank_buckets: [Vec<(u8, ClusterEndpoint)>; 4] = Default::default();
    let mut score_bucket: Vec<ClusterEndpoint> = Vec::new();

    for ep in visible_endpoints {
        let (rank, sub_col) = classify_endpoint_rank(graph, ep);
        match rank {
            CausalRank::Score => score_bucket.push(ep),
            r => rank_buckets[usize::from(r.index())].push((sub_col, ep)),
        }
    }

    // Sort causal lanes deterministically: active-in-section first, then kind_rank, then ID.
    for bucket in &mut rank_buckets {
        bucket.sort_by_key(|&(sub_col, ep)| {
            let is_active = match ep {
                ClusterEndpoint::Node(nid) => active_nodes_in_sec.contains(&nid),
                ClusterEndpoint::FoldedGroup(gid) => graph
                    .group(gid)
                    .is_some_and(|g| g.members.iter().any(|m| active_nodes_in_sec.contains(m))),
            };
            let kind_rk = match ep {
                ClusterEndpoint::Node(nid) => {
                    graph.node(nid).map_or(255, |n| body_kind_rank(&n.body))
                }
                ClusterEndpoint::FoldedGroup(_) => 15,
            };
            (sub_col, !is_active, kind_rk, endpoint_sort_id(ep))
        });
    }

    // Sort South Score sections by deterministic timeline visit order then NodeId.
    score_bucket.sort_by_key(|&ep| {
        let ord = ep
            .as_node()
            .and_then(|nid| score_order.get(&nid).copied())
            .unwrap_or(u32::MAX);
        (ord, endpoint_sort_id(ep))
    });

    // 3. Place canonical stationary `(world_x, world_y)` coordinates.
    let mut nodes: Vec<StarfieldNode> = Vec::new();
    let mut max_causal_bottom = 0.0_f32;

    for (r_idx, bucket) in rank_buckets.iter().enumerate() {
        let rank = match r_idx {
            0 => CausalRank::Material,
            1 => CausalRank::Voices,
            2 => CausalRank::Processing,
            _ => CausalRank::Buses,
        };
        let mut sub_lane_counters = [0_usize; 2];
        for &(sub_col, ep) in bucket {
            let sc = usize::from(sub_col.min(1));
            let lane = sub_lane_counters[sc];
            sub_lane_counters[sc] += 1;

            let is_hero = ep == hero_ep;
            let (width, height) = if is_hero {
                (STARFIELD_HERO_W, STARFIELD_HERO_H)
            } else {
                (STARFIELD_CARD_W, STARFIELD_CARD_H)
            };
            let base_x = (r_idx as f32) * RANK_COL_STEP_X
                + if rank == CausalRank::Buses && sub_col == 1 {
                    MASTER_SUBCOL_OFFSET_X
                } else {
                    0.0
                };
            let world_x = base_x;
            let world_y = (lane as f32) * LANE_STEP_Y;
            let breath_dx = -(width - STARFIELD_CARD_W) * 0.5;
            let breath_dy = -(height - STARFIELD_CARD_H) * 0.5;
            max_causal_bottom = max_causal_bottom.max(world_y + STARFIELD_CARD_H);

            let is_active_context = ep
                .as_node()
                .is_some_and(|n| n == active_section || active_nodes_in_sec.contains(&n));

            nodes.push(StarfieldNode {
                endpoint: ep,
                rank,
                sub_col,
                lane,
                world_x,
                world_y,
                breath_dx,
                breath_dy,
                width,
                height,
                domain: endpoint_domain(graph, ep),
                is_hero,
                is_focused: ep == focus_id,
                is_active_context,
            });
        }
    }

    // Place dedicated South `Score` subgraph horizontally Left -> Right below causal ranks.
    let score_band_y = max_causal_bottom + SCORE_BAND_GAP_Y;
    for (idx, ep) in score_bucket.into_iter().enumerate() {
        let is_hero = ep == hero_ep;
        let (width, height) = if is_hero {
            (STARFIELD_HERO_W, STARFIELD_HERO_H)
        } else {
            (STARFIELD_CARD_W, STARFIELD_CARD_H)
        };
        let world_x = (idx as f32) * SCORE_COL_STEP_X;
        let world_y = score_band_y;
        let breath_dx = -(width - STARFIELD_CARD_W) * 0.5;
        let breath_dy = -(height - STARFIELD_CARD_H) * 0.5;
        nodes.push(StarfieldNode {
            endpoint: ep,
            rank: CausalRank::Score,
            sub_col: 0,
            lane: idx,
            world_x,
            world_y,
            breath_dx,
            breath_dy,
            width,
            height,
            domain: SignalKind::Score,
            is_hero,
            is_focused: ep == focus_id,
            is_active_context: ep == ClusterEndpoint::Node(active_section),
        });
    }

    // 4. Compute ephemeral local `±X` and `±Y` Hero breathing WITHOUT mutating `world_x`/`world_y`.
    if let Some(hero_pos) = nodes.iter().position(|n| n.is_hero) {
        let hero_cx = nodes[hero_pos].canonical_rect().center()[0];
        let hero_cy = nodes[hero_pos].canonical_rect().center()[1];
        let hero_rank = nodes[hero_pos].rank;
        let hero_sub_col = nodes[hero_pos].sub_col;
        for (idx, node) in nodes.iter_mut().enumerate() {
            if idx == hero_pos {
                continue;
            }
            let [cx, cy] = node.canonical_rect().center();
            let same_column = node.rank == hero_rank && node.sub_col == hero_sub_col;
            if !same_column && node.rank != CausalRank::Score && hero_rank != CausalRank::Score {
                if cx < hero_cx {
                    node.breath_dx = -HERO_BREATH_X_PX;
                } else if cx > hero_cx {
                    node.breath_dx = HERO_BREATH_X_PX;
                }
            } else if same_column {
                if cy < hero_cy {
                    node.breath_dy = -HERO_BREATH_Y_PX;
                } else if cy > hero_cy {
                    node.breath_dy = HERO_BREATH_Y_PX;
                }
            }
        }
    }

    // 5. Build node lookup map and compute canonical bounds.
    let node_index: BTreeMap<ClusterEndpoint, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.endpoint, i))
        .collect();
    let bounds = compute_bounds(&nodes);
    let west_margin_x = nodes
        .iter()
        .filter(|n| n.rank == CausalRank::Material)
        .map(|n| n.projected_rect().x)
        .fold(f32::INFINITY, f32::min);
    let west_margin_x = if west_margin_x.is_finite() {
        west_margin_x - WEST_MARGIN_ARC_OFFSET_PX
    } else {
        -WEST_MARGIN_ARC_OFFSET_PX
    };

    // 6. Route wires with West-margin Rank-0 arcs, South Score roadmap curves,
    //    and large-graph (`> 50` nodes) broadcast wire collapsing.
    let large_graph = graph.nodes().len() > BROADCAST_COLLAPSE_NODE_THRESHOLD;
    let mut wires: Vec<StarfieldWire> = Vec::new();
    let mut broadcast_collapsed_count = 0_usize;

    for wire in graph.wires().values() {
        let from_ep = effective_starfield_endpoint(graph, wire.from.0, state);
        let to_ep = effective_starfield_endpoint(graph, wire.to.0, state);
        if from_ep == to_ep && !matches!(wire.payload, WirePayload::Score(_)) {
            continue;
        }
        let (Some(&fi), Some(&ti)) = (node_index.get(&from_ep), node_index.get(&to_ep)) else {
            continue;
        };
        let from_node = &nodes[fi];
        let to_node = &nodes[ti];
        let from_rect = from_node.projected_rect();
        let to_rect = to_node.projected_rect();

        let from_body = graph.node(wire.from.0).map(|n| &n.body);
        let to_body = graph.node(wire.to.0).map(|n| &n.body);
        let domain = from_body
            .and_then(|b| out_port_signal(b, wire.from.1))
            .unwrap_or(from_node.domain);
        let coercion = from_body
            .zip(to_body)
            .and_then(|(fb, tb)| coerce_port(fb, wire.from.1, tb, wire.to.1));

        let rank_span = from_node.rank.index().abs_diff(to_node.rank.index());
        let is_one_hop_hero_or_focus =
            from_ep == hero_ep || to_ep == hero_ep || from_ep == focus_id || to_ep == focus_id;
        let is_hovered = state.hovered_wire == Some(wire.id);
        let is_score = matches!(wire.payload, WirePayload::Score(_))
            || (from_node.rank == CausalRank::Score && to_node.rank == CausalRank::Score);

        let collapsed = large_graph
            && !is_score
            && !is_one_hop_hero_or_focus
            && !is_hovered
            && rank_span >= BROADCAST_COLLAPSE_MIN_RANK_SPAN;

        if collapsed {
            broadcast_collapsed_count += 1;
        }

        let (route_kind, p0, ctrl1, ctrl2, p3, corridor_px) = if collapsed {
            let p0 = from_rect.port_anchor(CompassDir::East);
            let p3 = to_rect.port_anchor(CompassDir::West);
            let dx = (p3[0] - p0[0]).abs();
            (WireRouteKind::CollapsedBroadcast, p0, p0, p3, p3, dx)
        } else if is_score {
            route_score_wire(wire, from_rect, to_rect)
        } else if from_node.rank == CausalRank::Material && to_node.rank == CausalRank::Material {
            route_west_margin_material_wire(from_rect, to_rect, west_margin_x)
        } else {
            route_causal_wire(from_rect, to_rect)
        };

        let midpoint = cubic_midpoint(p0, ctrl1, ctrl2, p3);
        wires.push(StarfieldWire {
            wire_id: wire.id,
            from: from_ep,
            to: to_ep,
            domain,
            coercion,
            route_kind,
            p0,
            ctrl1,
            ctrl2,
            p3,
            midpoint,
            corridor_px,
            collapsed,
            rank_span,
            muted: wire.muted,
            summary: format_starfield_wire_summary(wire),
        });
    }

    StarfieldLayout {
        active_section,
        center_id,
        focus_id,
        nodes,
        wires,
        bounds,
        broadcast_collapsed_count,
    }
}

fn effective_starfield_endpoint(
    graph: &ProjectGraph,
    nid: NodeId,
    state: &StarfieldState,
) -> ClusterEndpoint {
    if let Some(gid) = graph.node(nid).and_then(|n| n.group) {
        if let Some(group) = graph.group(gid) {
            if state.is_group_folded_in_view(group) {
                return ClusterEndpoint::FoldedGroup(gid);
            }
        }
    }
    ClusterEndpoint::Node(nid)
}

fn classify_endpoint_rank(graph: &ProjectGraph, ep: ClusterEndpoint) -> (CausalRank, u8) {
    match ep {
        ClusterEndpoint::Node(nid) => {
            let Some(node) = graph.node(nid) else {
                return (CausalRank::Processing, 0);
            };
            let rank = classify_causal_rank(&node.body);
            let sub_col = match &node.body {
                NodeBody::Bus(b) if b.role == BusRole::Master => 1,
                _ => 0,
            };
            (rank, sub_col)
        }
        ClusterEndpoint::FoldedGroup(gid) => classify_group_rank(graph, gid),
    }
}

fn classify_group_rank(graph: &ProjectGraph, gid: GroupId) -> (CausalRank, u8) {
    let Some(group) = graph.group(gid) else {
        return (CausalRank::Voices, 0);
    };
    let mut best = CausalRank::Processing;
    let mut found_voice = false;
    for &mid in &group.members {
        if let Some(n) = graph.node(mid) {
            let r = classify_causal_rank(&n.body);
            if r == CausalRank::Voices {
                found_voice = true;
            }
            if r.index() < best.index() {
                best = r;
            }
        }
    }
    if found_voice {
        (CausalRank::Voices, 0)
    } else {
        (best, 0)
    }
}

fn endpoint_sort_id(ep: ClusterEndpoint) -> (u8, u64) {
    match ep {
        ClusterEndpoint::Node(nid) => (0, nid.get()),
        ClusterEndpoint::FoldedGroup(gid) => (1, gid.get()),
    }
}

fn compute_bounds(nodes: &[StarfieldNode]) -> StarfieldBounds {
    if nodes.is_empty() {
        return StarfieldBounds::default();
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for n in nodes {
        let r = n.projected_rect();
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.right());
        max_y = max_y.max(r.bottom());
    }
    StarfieldBounds {
        min_x,
        min_y,
        max_x,
        max_y,
    }
}

fn route_causal_wire(
    from_rect: LayoutRect,
    to_rect: LayoutRect,
) -> (WireRouteKind, [f32; 2], [f32; 2], [f32; 2], [f32; 2], f32) {
    let p0 = from_rect.port_anchor(CompassDir::East);
    let p3 = to_rect.port_anchor(CompassDir::West);
    let dx = p3[0] - p0[0];
    let corridor_px = if dx >= 0.0 {
        dx
    } else {
        ((p3[0] - p0[0]).powi(2) + (p3[1] - p0[1]).powi(2)).sqrt()
    };
    let tangent = (dx.abs() * CAUSAL_BEZIER_TANGENT_FACTOR).max(CAUSAL_BEZIER_MIN_TANGENT_PX);
    let ctrl1 = [p0[0] + tangent, p0[1]];
    let ctrl2 = [p3[0] - tangent, p3[1]];
    (
        WireRouteKind::CausalBezier,
        p0,
        ctrl1,
        ctrl2,
        p3,
        corridor_px,
    )
}

fn route_west_margin_material_wire(
    from_rect: LayoutRect,
    to_rect: LayoutRect,
    west_margin_x: f32,
) -> (WireRouteKind, [f32; 2], [f32; 2], [f32; 2], [f32; 2], f32) {
    let p0 = from_rect.port_anchor(CompassDir::West);
    let p3 = to_rect.port_anchor(CompassDir::West);
    let ctrl1 = [west_margin_x, p0[1]];
    let ctrl2 = [west_margin_x, p3[1]];
    let corridor_px = (p0[0] - west_margin_x).abs();
    (
        WireRouteKind::WestMarginArc,
        p0,
        ctrl1,
        ctrl2,
        p3,
        corridor_px,
    )
}

fn route_score_wire(
    wire: &SmartWire,
    from_rect: LayoutRect,
    to_rect: LayoutRect,
) -> (WireRouteKind, [f32; 2], [f32; 2], [f32; 2], [f32; 2], f32) {
    let is_self = wire.from.0 == wire.to.0;
    let is_volta = matches!(
        wire.payload,
        WirePayload::Score(e) if matches!(e.transition, ScoreTransition::VoltaPass { .. })
    );
    let is_backward = matches!(
        wire.payload,
        WirePayload::Score(e)
            if matches!(
                e.transition,
                ScoreTransition::LoopBack { .. }
                    | ScoreTransition::DalSegno
                    | ScoreTransition::DaCapo
            )
    ) || to_rect.x < from_rect.x;

    if is_self {
        let p0 = [from_rect.right() - 24.0, from_rect.bottom()];
        let p3 = [from_rect.x + 24.0, from_rect.bottom()];
        let ctrl1 = [from_rect.right(), from_rect.bottom() + SCORE_WIRE_ARCH_PX];
        let ctrl2 = [from_rect.x, from_rect.bottom() + SCORE_WIRE_ARCH_PX];
        return (
            WireRouteKind::ScoreRoadmap,
            p0,
            ctrl1,
            ctrl2,
            p3,
            SCORE_WIRE_ARCH_PX,
        );
    }

    if is_volta {
        let p0 = from_rect.port_anchor(CompassDir::North);
        let p3 = to_rect.port_anchor(CompassDir::North);
        let arch_y = p0[1].min(p3[1]) - SCORE_WIRE_ARCH_PX;
        let ctrl1 = [p0[0], arch_y];
        let ctrl2 = [p3[0], arch_y];
        return (
            WireRouteKind::ScoreRoadmap,
            p0,
            ctrl1,
            ctrl2,
            p3,
            (p3[0] - p0[0]).abs(),
        );
    }

    if is_backward {
        let p0 = from_rect.port_anchor(CompassDir::South);
        let p3 = to_rect.port_anchor(CompassDir::South);
        let arch_y = p0[1].max(p3[1]) + SCORE_WIRE_ARCH_PX;
        let ctrl1 = [p0[0], arch_y];
        let ctrl2 = [p3[0], arch_y];
        return (
            WireRouteKind::ScoreRoadmap,
            p0,
            ctrl1,
            ctrl2,
            p3,
            (p3[0] - p0[0]).abs(),
        );
    }

    let p0 = from_rect.port_anchor(CompassDir::East);
    let p3 = to_rect.port_anchor(CompassDir::West);
    let dx = (p3[0] - p0[0]).abs();
    let tangent = (dx * CAUSAL_BEZIER_TANGENT_FACTOR).max(CAUSAL_BEZIER_MIN_TANGENT_PX);
    (
        WireRouteKind::ScoreRoadmap,
        p0,
        [p0[0] + tangent, p0[1]],
        [p3[0] - tangent, p3[1]],
        p3,
        dx,
    )
}

#[inline]
fn cubic_midpoint(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p3: [f32; 2]) -> [f32; 2] {
    [
        0.125 * p0[0] + 0.375 * c1[0] + 0.375 * c2[0] + 0.125 * p3[0],
        0.125 * p0[1] + 0.375 * c1[1] + 0.375 * c2[1] + 0.125 * p3[1],
    ]
}

fn format_starfield_wire_summary(wire: &SmartWire) -> Option<String> {
    match wire.payload {
        WirePayload::Score(edge) => match edge.transition {
            ScoreTransition::Next => {
                (edge.pickup_steps != 0).then(|| format!("pickup {:+}", edge.pickup_steps))
            }
            ScoreTransition::VoltaPass { pass } => Some(format!("Volta {pass}")),
            ScoreTransition::LoopBack { repeats } => {
                Some(format!("×{}", repeats.saturating_add(1)))
            }
            ScoreTransition::DalSegno => Some("D.S.".into()),
            ScoreTransition::DaCapo => Some("D.C.".into()),
            ScoreTransition::ToCoda => Some("To Coda".into()),
            ScoreTransition::Fine => Some("Fine".into()),
        },
        WirePayload::Signal { amount, .. } if (amount - 1.0).abs() > 1e-3 => {
            Some(format!("{:+.0}%", amount * 100.0))
        }
        WirePayload::Events(route) if route.low_midi == route.high_midi => {
            Some(cadence_core::music::note_name(route.low_midi))
        }
        _ => None,
    }
}
