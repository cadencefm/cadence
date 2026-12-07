//! Pure deterministic Stationary 6-Column Causal Starfield layout solver
//! (`solve_starfield`) with zero persisted world coordinates, Column 0 West
//! `§ SCORE` (Top -> Bottom + staggered West-margin return/volta arches),
//! split `MaterialSource -> MaterialTransform` columns, transitive `PostBusFx`,
//! tucked modulator envelopes, dedicated Bus -> Return aux gutter, local
//! `±X`/`±Y` Hero breathing, and large-graph (`> 64` nodes) broadcast wire collapsing.

use super::{StarfieldState, CAM_FIT_PADDING_PX, CAM_ZOOM_MAX, CAM_ZOOM_MIN};
use crate::keys::CompassDir;
use crate::nav::{body_kind_rank, endpoint_domain, LayoutRect};
use crate::score_walk::{walk_score, ScoreTimeline};
use cadence_core::graph::{
    coerce_port, out_port_signal, BusRole, ClusterEndpoint, GroupId, InPort, NodeBody, NodeId,
    PortCoercion, Project, ProjectGraph, ScoreTransition, SignalKind, SmartWire, WireId,
    WirePayload,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// World-space card width for resting Starfield nodes (logical px).
pub const STARFIELD_CARD_W: f32 = 184.0;
/// World-space card height for resting Starfield nodes (logical px).
pub const STARFIELD_CARD_H: f32 = 54.0;
/// World-space card width for the active Living Hero faceplate (logical px).
pub const STARFIELD_HERO_W: f32 = 270.0;
/// World-space card height for the active Living Hero faceplate (logical px).
pub const STARFIELD_HERO_H: f32 = 140.0;
/// Horizontal column pitch between adjacent topological signal columns (logical px).
/// Baseline corridor = `228 - 184 = 44 px`; with `HERO_BREATH_X_PX = 80` and Hero expansion
/// `(270 - 184)/2 = 43 px`, Hero flanking corridors are guaranteed `>= 81 px` (`>= 80 px`).
pub const RANK_COL_STEP_X: f32 = 228.0;
/// Extra horizontal offset separating `Master Out` to the East of `Group`/`Return` buses
/// (retained as a named spacing constant for direct bus columns).
pub const MASTER_SUBCOL_OFFSET_X: f32 = 228.0;
/// Vertical lane pitch between stacked resting cards in the same column (logical px).
pub const LANE_STEP_Y: f32 = 72.0;
/// Compact vertical offset placing a tucked `Env` modulator directly beneath its target (logical px).
pub const ENV_TUCK_OFFSET_Y: f32 = 66.0;
/// Extra vertical gap separating distinct voice Rig Groups (logical px).
pub const RIG_GROUP_GAP_Y: f32 = 48.0;
/// Intra-group vertical gap between adjacent parallel Rig Rows (e.g. drum kit lanes, logical px).
pub const RIG_ROW_GAP_Y: f32 = 18.0;
/// Vertical pitch between stacked `Section` cards in Column 0 West `§ SCORE` (logical px).
pub const SCORE_ROW_STEP_Y: f32 = 82.0;
/// Extra horizontal breathing width between Column 0 `§ SCORE` and Column 1 `MaterialSource`
/// so West -> East `Activate` wire corridor pills sit cleanly clear of Source cards.
pub const SCORE_EAST_CORRIDOR_EXTRA_X: f32 = 34.0;
/// Base Westward apex offset from Column 0's left edge for the innermost Score return/volta arch.
pub const SCORE_WEST_APEX_BASE_PX: f32 = 38.0;
/// Outward horizontal stagger between concentric West-margin Score roadmap arches.
pub const SCORE_WEST_APEX_STAGGER_PX: f32 = 30.0;
/// Local `±X` Hero breathing offset opening `>= 80 px` clickable wire corridors around the Hero.
pub const HERO_BREATH_X_PX: f32 = 80.0;
/// Local `±Y` Hero breathing offset clearing vertical neighbors (including tucked Envs) around Hero.
pub const HERO_BREATH_Y_PX: f32 = 48.0;
/// Guaranteed minimum clickable horizontal wire corridor flanking the active Living Hero.
pub const HERO_WIRE_CORRIDOR_MIN_PX: f32 = 80.0;
/// Horizontal bow scale factor for standard Left -> Right causal Bezier wires.
pub const CAUSAL_BEZIER_TANGENT_FACTOR: f32 = 0.42;
/// Minimum horizontal tangent handle length for causal Bezier wires.
pub const CAUSAL_BEZIER_MIN_TANGENT_PX: f32 = 44.0;
/// Horizontal corridor `t` parameter for `Activate` wire pills (Col 0 <-> Col 1 open corridor).
pub const ACTIVATE_WIRE_LABEL_T: f32 = 0.28;
/// Base West gutter offset for same-column `Group Bus -> Return Bus` aux send cables.
pub const BUS_AUX_GUTTER_BASE_PX: f32 = 34.0;
/// Horizontal stagger between parallel `Group Bus -> Return Bus` aux send cables.
pub const BUS_AUX_GUTTER_STAGGER_PX: f32 = 12.0;
/// Graph node count threshold above which distant non-1-hop broadcast wires collapse automatically.
pub const BROADCAST_COLLAPSE_NODE_THRESHOLD: usize = 64;
/// Minimum causal rank span required for a non-1-hop broadcast wire to collapse on large graphs.
pub const BROADCAST_COLLAPSE_MIN_RANK_SPAN: u8 = 3;
/// Directional cone off-axis penalty weight for 2D `hjkl` roaming across the Starfield.
const ROAM_OFF_AXIS_WEIGHT: f32 = 2.4;
/// Minimum primary-axis displacement (px) to consider a candidate in a compass direction.
const ROAM_MIN_PRIMARY_DELTA_PX: f32 = 8.0;
/// Maximum topological column bump depth inside pre-bus `Processing` chains.
const MAX_PRE_BUS_PROC_STAGE: u8 = 2;
/// Maximum topological column bump depth inside `MaterialTransform` chains.
const MAX_MATERIAL_TRANSFORM_DEPTH: u8 = 2;
/// Maximum topological column bump depth inside `PostBusFx` chains.
const MAX_POST_BUS_FX_DEPTH: u8 = 2;
/// Threshold in world X below which two endpoints are considered vertically stacked in one column.
const SAME_COLUMN_EPS_X: f32 = 1.0;

/// Five strictly West -> East causal ranks (starting with Column 0 West `§ SCORE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CausalRank {
    /// Rank 0 (Far West): `Section` nodes and `Score` roadmap transitions.
    Score = 0,
    /// Rank 1 (West): Material sources (`Notes`, `Euclidean`, `Curve`, `Lfo`, `Macro`) and transforms (`Transform`, `Variation`).
    Material = 1,
    /// Rank 2 (Center-Left): Audio voice sources, splitters, and hardware input.
    Voices = 2,
    /// Rank 3 (Center-Right): Tone shaping, dynamics, time/space FX, and envelopes.
    Processing = 3,
    /// Rank 4 (East): Console `Group`/`Return` buses feeding `Master Out`.
    Buses = 4,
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
        | NodeBody::Variation(_)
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

/// Fine-grained West -> East horizontal stage key compacted into contiguous columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum ColumnStage {
    Score,
    MaterialSource,
    MaterialTransform(u8),
    VoiceSplitter,
    VoiceSource,
    ToneFilter,
    DynamicsVca,
    PostVoiceFx,
    GroupReturnBus,
    PostBusFx(u8),
    MasterBus,
}

impl ColumnStage {
    #[inline]
    const fn sub_col(self) -> u8 {
        match self {
            Self::Score
            | Self::MaterialSource
            | Self::VoiceSplitter
            | Self::ToneFilter
            | Self::GroupReturnBus => 0,
            Self::MaterialTransform(d) => 1 + d,
            Self::VoiceSource | Self::DynamicsVca | Self::MasterBus => 1,
            Self::PostVoiceFx => 2,
            Self::PostBusFx(d) => 3 + d,
        }
    }
}

/// Routing geometry strategy applied to a [`StarfieldWire`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireRouteKind {
    /// Standard West -> East cubic Bezier wire between causal columns.
    CausalBezier,
    /// Column 0 `Section` -> Material/Transform West -> East activation wire (pill at `t = 0.28`).
    Activate,
    /// Column 0 `Score` roadmap transition wire (downward `Next` spine + staggered West-margin arches).
    ScoreRoadmap,
    /// Same-column `Group Bus -> Return Bus` aux send routed cleanly along the Bus West gutter.
    BusAuxGutter,
    /// Distant non-1-hop broadcast wire (`> 64` nodes, rank span `>= 3`) collapsed to endpoint badges.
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
    /// Parametric `t` along the cubic Bezier where summary pills anchor (`0.28` for `Activate`, `0.50` default).
    pub label_t: f32,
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
    let hero_ep = state.effective_endpoint(graph, center_id);

    let active_nodes_in_sec: BTreeSet<NodeId> = project
        .resolve_section(active_section)
        .map(|r| r.active_nodes)
        .unwrap_or_default();

    let mut score_order: BTreeMap<NodeId, u32> = BTreeMap::new();
    for sp in &timeline.spans {
        score_order.entry(sp.section_id).or_insert(sp.index as u32);
    }

    // 1. Collect unique visible endpoints honoring ephemeral fold peeks and build adjacency maps.
    let mut visible_endpoints: BTreeSet<ClusterEndpoint> = BTreeSet::new();
    for &nid in graph.nodes().keys() {
        visible_endpoints.insert(state.effective_endpoint(graph, nid));
    }

    let mut rank_of: BTreeMap<ClusterEndpoint, CausalRank> = BTreeMap::new();
    let mut score_bucket: Vec<ClusterEndpoint> = Vec::new();
    let mut causal_endpoints: Vec<ClusterEndpoint> = Vec::new();

    for ep in visible_endpoints {
        let rank = classify_endpoint_rank(graph, ep);
        rank_of.insert(ep, rank);
        if rank == CausalRank::Score {
            score_bucket.push(ep);
        } else {
            causal_endpoints.push(ep);
        }
    }

    // Directed endpoint adjacency for topological stage & Rig Row derivation (ignoring Score/self).
    let mut out_audio: BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>> = BTreeMap::new();
    let mut in_audio: BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>> = BTreeMap::new();
    let mut out_all: BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>> = BTreeMap::new();
    let mut in_all: BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>> = BTreeMap::new();

    for wire in graph.wires().values() {
        if matches!(
            wire.payload,
            WirePayload::Score(_) | WirePayload::Activate(_)
        ) {
            continue;
        }
        let from_ep = state.effective_endpoint(graph, wire.from.0);
        let to_ep = state.effective_endpoint(graph, wire.to.0);
        if from_ep == to_ep {
            continue;
        }
        if rank_of.get(&from_ep) == Some(&CausalRank::Score)
            || rank_of.get(&to_ep) == Some(&CausalRank::Score)
        {
            continue;
        }
        push_unique(&mut out_all, from_ep, to_ep);
        push_unique(&mut in_all, to_ep, from_ep);
        if matches!(wire.to.1, InPort::AudioIn | InPort::MainIn) {
            push_unique(&mut out_audio, from_ep, to_ep);
            push_unique(&mut in_audio, to_ep, from_ep);
        }
    }

    // 2. Classify every endpoint (including Column 0 West `Score`) into a horizontal `ColumnStage`.
    let mut stage_of: BTreeMap<ClusterEndpoint, ColumnStage> = BTreeMap::new();
    let mut env_endpoints: Vec<ClusterEndpoint> = Vec::new();

    for &ep in &score_bucket {
        stage_of.insert(ep, ColumnStage::Score);
    }

    // Seed `GroupReturnBus` / `MasterBus` first so transitive `PostBusFx` BFS can start from them.
    let mut group_return_buses: Vec<ClusterEndpoint> = Vec::new();
    for &ep in &causal_endpoints {
        if rank_of[&ep] == CausalRank::Buses {
            let is_master = matches!(
                ep.as_node().and_then(|nid| graph.node(nid)).map(|n| &n.body),
                Some(NodeBody::Bus(b)) if b.role == BusRole::Master
            );
            if is_master {
                stage_of.insert(ep, ColumnStage::MasterBus);
            } else {
                stage_of.insert(ep, ColumnStage::GroupReturnBus);
                group_return_buses.push(ep);
            }
        }
    }

    // Transitive BFS along outgoing audio edges from every `Group`/`Return` bus so multi-stage
    // post-bus FX chains (`Bus -> Comp -> Limiter -> Master`) stay strictly East of their Bus.
    let mut post_bus_depth: BTreeMap<ClusterEndpoint, u8> = BTreeMap::new();
    {
        let mut queue: std::collections::VecDeque<(ClusterEndpoint, u8)> =
            std::collections::VecDeque::new();
        for &bus_ep in &group_return_buses {
            queue.push_back((bus_ep, 0));
        }
        while let Some((cur, depth)) = queue.pop_front() {
            let Some(outs) = out_audio.get(&cur) else {
                continue;
            };
            for &dst in outs {
                if rank_of.get(&dst) != Some(&CausalRank::Processing) {
                    continue;
                }
                let is_env = matches!(
                    dst.as_node()
                        .and_then(|nid| graph.node(nid))
                        .map(|n| &n.body),
                    Some(NodeBody::Env(_))
                );
                if is_env {
                    continue;
                }
                let next_depth = (depth + 1).min(MAX_POST_BUS_FX_DEPTH + 1);
                let prev = post_bus_depth.get(&dst).copied().unwrap_or(0);
                if next_depth > prev {
                    post_bus_depth.insert(dst, next_depth);
                    if depth <= MAX_POST_BUS_FX_DEPTH {
                        queue.push_back((dst, next_depth));
                    }
                }
            }
        }
    }

    for &ep in &causal_endpoints {
        let rank = rank_of[&ep];
        match rank {
            CausalRank::Material => {
                let is_transform = matches!(
                    ep.as_node()
                        .and_then(|nid| graph.node(nid))
                        .map(|n| &n.body),
                    Some(NodeBody::Transform(_) | NodeBody::Variation(_))
                );
                stage_of.insert(
                    ep,
                    if is_transform {
                        ColumnStage::MaterialTransform(0)
                    } else {
                        ColumnStage::MaterialSource
                    },
                );
            }
            CausalRank::Voices => {
                let is_split = matches!(
                    ep.as_node()
                        .and_then(|nid| graph.node(nid))
                        .map(|n| &n.body),
                    Some(NodeBody::Split(_))
                );
                let feeds_another_voice = out_all.get(&ep).is_some_and(|outs| {
                    outs.iter()
                        .any(|dst| rank_of.get(dst) == Some(&CausalRank::Voices))
                });
                let st = if is_split || feeds_another_voice {
                    ColumnStage::VoiceSplitter
                } else {
                    ColumnStage::VoiceSource
                };
                stage_of.insert(ep, st);
            }
            CausalRank::Processing => {
                let body = ep
                    .as_node()
                    .and_then(|nid| graph.node(nid))
                    .map(|n| &n.body);
                if matches!(body, Some(NodeBody::Env(_))) {
                    env_endpoints.push(ep);
                    // Provisional stage until tucked onto its modulated target's exact column.
                    stage_of.insert(ep, ColumnStage::DynamicsVca);
                } else if let Some(&pb_depth) = post_bus_depth.get(&ep) {
                    let sub = pb_depth.saturating_sub(1).min(MAX_POST_BUS_FX_DEPTH);
                    stage_of.insert(ep, ColumnStage::PostBusFx(sub));
                } else if matches!(body, Some(NodeBody::Filter(_) | NodeBody::Eq(_))) {
                    stage_of.insert(ep, ColumnStage::ToneFilter);
                } else {
                    stage_of.insert(ep, ColumnStage::DynamicsVca);
                }
            }
            CausalRank::Buses | CausalRank::Score => {}
        }
    }

    // Promote downstream Material nodes (`Notes -> Transform -> Transform`, `Curve -> Macro`)
    // strictly West -> East across `MaterialSource -> MaterialTransform(0..=2)`.
    for _pass in 0..=MAX_MATERIAL_TRANSFORM_DEPTH {
        let mut changed = false;
        for &ep in &causal_endpoints {
            if rank_of[&ep] != CausalRank::Material {
                continue;
            }
            let Some(ins) = in_all.get(&ep) else {
                continue;
            };
            let mut cur_idx = match stage_of.get(&ep) {
                Some(ColumnStage::MaterialSource) => 0_u8,
                Some(ColumnStage::MaterialTransform(d)) => 1 + *d,
                _ => continue,
            };
            let orig_idx = cur_idx;
            for src in ins {
                if rank_of.get(src) != Some(&CausalRank::Material) {
                    continue;
                }
                let src_idx = match stage_of.get(src) {
                    Some(ColumnStage::MaterialSource) => 0_u8,
                    Some(ColumnStage::MaterialTransform(d)) => 1 + *d,
                    _ => continue,
                };
                cur_idx = cur_idx.max((src_idx + 1).min(MAX_MATERIAL_TRANSFORM_DEPTH + 1));
            }
            if cur_idx != orig_idx {
                stage_of.insert(ep, ColumnStage::MaterialTransform(cur_idx - 1));
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Promote 2nd-stage pre-bus processing nodes fed by a peer `DynamicsVca` (e.g. `VCA -> Drive`)
    // into `ColumnStage::PostVoiceFx` so horizontal voice chains never fold back onto one column.
    for _pass in 0..MAX_PRE_BUS_PROC_STAGE {
        let mut changed = false;
        for &ep in &causal_endpoints {
            let Some(&cur_st) = stage_of.get(&ep) else {
                continue;
            };
            if !matches!(
                cur_st,
                ColumnStage::ToneFilter | ColumnStage::DynamicsVca | ColumnStage::PostVoiceFx
            ) || env_endpoints.contains(&ep)
            {
                continue;
            }
            let Some(ins) = in_audio.get(&ep) else {
                continue;
            };
            let mut min_stage_idx = match cur_st {
                ColumnStage::ToneFilter => 0_u8,
                ColumnStage::DynamicsVca => 1_u8,
                ColumnStage::PostVoiceFx => 2_u8,
                _ => 1_u8,
            };
            for src in ins {
                let Some(&src_st) = stage_of.get(src) else {
                    continue;
                };
                if env_endpoints.contains(src) {
                    continue;
                }
                let src_idx = match src_st {
                    ColumnStage::ToneFilter => 0_u8,
                    ColumnStage::DynamicsVca => 1_u8,
                    ColumnStage::PostVoiceFx => 2_u8,
                    _ => continue,
                };
                min_stage_idx = min_stage_idx.max((src_idx + 1).min(MAX_PRE_BUS_PROC_STAGE));
            }
            let next_st = match min_stage_idx {
                0 => ColumnStage::ToneFilter,
                1 => ColumnStage::DynamicsVca,
                _ => ColumnStage::PostVoiceFx,
            };
            if next_st != cur_st {
                stage_of.insert(ep, next_st);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Resolve each `Env` modulator's tucked target (preferring West-most modulated target in
    // Processing/Voices so every secondary modulation wire flows strictly forward East).
    let mut env_tuck_target: BTreeMap<ClusterEndpoint, ClusterEndpoint> = BTreeMap::new();
    let mut tucked_envs_of: BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>> = BTreeMap::new();
    for &env_ep in &env_endpoints {
        let best_target = out_all.get(&env_ep).and_then(|targets| {
            targets
                .iter()
                .copied()
                .filter(|t| {
                    matches!(
                        rank_of.get(t),
                        Some(CausalRank::Processing | CausalRank::Voices)
                    ) && !env_endpoints.contains(t)
                })
                .min_by_key(|t| (stage_of.get(t).copied(), endpoint_sort_id(*t)))
        });
        if let Some(target) = best_target {
            if let Some(&target_stage) = stage_of.get(&target) {
                stage_of.insert(env_ep, target_stage);
            }
            env_tuck_target.insert(env_ep, target);
            tucked_envs_of.entry(target).or_default().push(env_ep);
        }
    }

    // Compact occupied `ColumnStage`s into contiguous horizontal columns `0..num_cols`,
    // with Column 0 (`Score`) on the far West + extra corridor clearance into Material.
    let occupied_stages: BTreeSet<ColumnStage> = stage_of.values().copied().collect();
    let mut col_index_of_stage: BTreeMap<ColumnStage, usize> = BTreeMap::new();
    let mut col_x_of_index: BTreeMap<usize, f32> = BTreeMap::new();
    let mut running_x = 0.0_f32;
    for (idx, st) in occupied_stages.into_iter().enumerate() {
        col_index_of_stage.insert(st, idx);
        col_x_of_index.insert(idx, running_x);
        running_x += RANK_COL_STEP_X;
        if st == ColumnStage::Score {
            running_x += SCORE_EAST_CORRIDOR_EXTRA_X;
        }
    }

    // 3. Organize Voice Chains into clean horizontal Rig Rows (Poly Synth, Sub Bass, Modal, Percussion Kit).
    let mut y_of: BTreeMap<ClusterEndpoint, f32> = BTreeMap::new();
    let voice_sources: Vec<ClusterEndpoint> = causal_endpoints
        .iter()
        .copied()
        .filter(|ep| stage_of.get(ep) == Some(&ColumnStage::VoiceSource))
        .collect();

    // Group voice sources by Rig cluster (`GroupId` if present, else downstream `Group` bus, else self).
    let mut rig_clusters: BTreeMap<(u8, u64), Vec<ClusterEndpoint>> = BTreeMap::new();
    for &vs in &voice_sources {
        let cluster_key = rig_cluster_key(graph, vs, &out_audio, &rank_of);
        rig_clusters.entry(cluster_key).or_default().push(vs);
    }

    // Order clusters deterministically: single-voice melodic/poly rigs first, multi-voice kits below.
    let mut ordered_clusters: Vec<((u8, u64), Vec<ClusterEndpoint>)> =
        rig_clusters.into_iter().collect();
    for (_, members) in &mut ordered_clusters {
        members.sort_by_key(|&ep| endpoint_sort_id(ep));
    }
    ordered_clusters.sort_by_key(|(key, members)| {
        let multi_voice = u8::from(members.len() > 1);
        let first_id = members.first().map_or((0, 0), |&ep| endpoint_sort_id(ep));
        (multi_voice, key.0, first_id, key.1)
    });

    let mut cursor_y = 0.0_f32;
    let mut first_cluster = true;
    for (_, members) in ordered_clusters {
        if !first_cluster {
            cursor_y += RIG_GROUP_GAP_Y;
        }
        first_cluster = false;

        for (m_idx, vs) in members.into_iter().enumerate() {
            if m_idx > 0 {
                cursor_y += RIG_ROW_GAP_Y;
            }
            let row_y = cursor_y;
            let mut row_chain: Vec<ClusterEndpoint> = Vec::new();
            let mut cur = vs;
            let mut visited: BTreeSet<ClusterEndpoint> = BTreeSet::new();
            while visited.insert(cur) {
                row_chain.push(cur);
                // Follow unique/primary forward audio edge while it stays in pre-Master voice chain
                // and doesn't jump into a shared fan-in Bus (`in_audio >= 2`).
                let next = out_audio.get(&cur).and_then(|outs| {
                    outs.iter()
                        .copied()
                        .filter(|dst| {
                            let st = stage_of.get(dst).copied();
                            let is_master = st == Some(ColumnStage::MasterBus);
                            let is_fan_in_downstream =
                                matches!(
                                    st,
                                    Some(ColumnStage::GroupReturnBus | ColumnStage::PostBusFx(_))
                                ) && in_audio.get(dst).is_some_and(|ins| ins.len() > 1);
                            !is_master && !is_fan_in_downstream && !y_of.contains_key(dst)
                        })
                        .min_by_key(|dst| (stage_of.get(dst).copied(), endpoint_sort_id(*dst)))
                });
                let Some(nxt) = next else {
                    break;
                };
                cur = nxt;
            }

            // Pull a 1-to-1 voice exciter directly upstream (e.g. `Modal Exciter -> Modal Resonator`).
            if let Some(ins) = in_audio.get(&vs) {
                for &src in ins {
                    if stage_of.get(&src) == Some(&ColumnStage::VoiceSplitter)
                        && !y_of.contains_key(&src)
                        && out_all.get(&src).is_some_and(|o| o.len() <= 1)
                    {
                        y_of.insert(src, row_y);
                    }
                }
            }

            let mut max_env_depth = 0_usize;
            for ep in &row_chain {
                y_of.entry(*ep).or_insert(row_y);
                if let Some(envs) = tucked_envs_of.get(ep) {
                    max_env_depth = max_env_depth.max(envs.len());
                    for (e_idx, &env_ep) in envs.iter().enumerate() {
                        let ey = row_y + ENV_TUCK_OFFSET_Y * ((e_idx + 1) as f32);
                        y_of.entry(env_ep).or_insert(ey);
                    }
                }
            }

            let row_bottom = row_y
                + if max_env_depth > 0 {
                    ENV_TUCK_OFFSET_Y * (max_env_depth as f32) + STARFIELD_CARD_H
                } else {
                    STARFIELD_CARD_H
                };
            cursor_y = row_bottom;
        }
    }

    // Place remaining VoiceSplitters (e.g. `Kit Split`) at the vertical midpoint of their targets.
    for &ep in &causal_endpoints {
        if stage_of.get(&ep) == Some(&ColumnStage::VoiceSplitter) && !y_of.contains_key(&ep) {
            let mid = avg_placed_y(out_all.get(&ep), &y_of).unwrap_or(cursor_y);
            y_of.insert(ep, mid);
        }
    }

    // Place remaining Group/Return Buses at the vertical midpoint of their audio feeders.
    let mut unplaced_buses: Vec<ClusterEndpoint> = causal_endpoints
        .iter()
        .copied()
        .filter(|ep| {
            stage_of.get(ep) == Some(&ColumnStage::GroupReturnBus) && !y_of.contains_key(ep)
        })
        .collect();
    unplaced_buses.sort_by_key(|&ep| {
        let is_return = matches!(
            ep.as_node().and_then(|nid| graph.node(nid)).map(|n| &n.body),
            Some(NodeBody::Bus(b)) if b.role == BusRole::Return
        );
        (is_return, endpoint_sort_id(ep))
    });
    for ep in unplaced_buses {
        let is_return = matches!(
            ep.as_node().and_then(|nid| graph.node(nid)).map(|n| &n.body),
            Some(NodeBody::Bus(b)) if b.role == BusRole::Return
        );
        let y = if is_return {
            // Place Return buses cleanly below existing Group buses so Return FX forms its own clear lane.
            let max_bus_y = causal_endpoints
                .iter()
                .filter(|o| stage_of.get(o) == Some(&ColumnStage::GroupReturnBus))
                .filter_map(|o| y_of.get(o).copied())
                .fold(0.0_f32, f32::max);
            (max_bus_y + LANE_STEP_Y + RIG_ROW_GAP_Y)
                .max(avg_placed_y(in_audio.get(&ep), &y_of).unwrap_or(0.0))
        } else {
            avg_placed_y(in_audio.get(&ep), &y_of).unwrap_or(cursor_y)
        };
        y_of.insert(ep, y);
    }

    // Place remaining Post-Bus FX stages in depth order (`0..=MAX`) aligned with feeding Bus/FX.
    for pb_sub in 0..=MAX_POST_BUS_FX_DEPTH {
        for &ep in &causal_endpoints {
            if stage_of.get(&ep) == Some(&ColumnStage::PostBusFx(pb_sub)) && !y_of.contains_key(&ep)
            {
                let y = avg_placed_y(in_audio.get(&ep), &y_of)
                    .or_else(|| avg_placed_y(in_all.get(&ep), &y_of))
                    .unwrap_or(cursor_y);
                y_of.insert(ep, y);
            }
        }
    }

    // Place Master Bus at the vertical midpoint of all its incoming buses/FX.
    for &ep in &causal_endpoints {
        if stage_of.get(&ep) == Some(&ColumnStage::MasterBus) && !y_of.contains_key(&ep) {
            let y = avg_placed_y(in_audio.get(&ep), &y_of)
                .or_else(|| avg_placed_y(in_all.get(&ep), &y_of))
                .unwrap_or((cursor_y - STARFIELD_CARD_H).max(0.0) * 0.5);
            y_of.insert(ep, y);
        }
    }

    // Place any standalone Processing / untucked Env nodes by neighbor barycenter.
    for &ep in &causal_endpoints {
        if !y_of.contains_key(&ep) && rank_of[&ep] != CausalRank::Material {
            let y = avg_placed_y(in_all.get(&ep), &y_of)
                .or_else(|| avg_placed_y(out_all.get(&ep), &y_of))
                .unwrap_or_else(|| {
                    let y = cursor_y;
                    cursor_y += LANE_STEP_Y;
                    y
                });
            y_of.insert(ep, y);
        }
    }

    // Place Material endpoints right-to-left (`MaterialTransform(MAX..=0)` then `MaterialSource`)
    // aligned with their downstream target barycenters so `Source -> Transform -> Voice` forms
    // clean horizontal sightlines with zero backward arcs.
    let mut material_stages: Vec<ColumnStage> = (0..=MAX_MATERIAL_TRANSFORM_DEPTH)
        .rev()
        .map(ColumnStage::MaterialTransform)
        .collect();
    material_stages.push(ColumnStage::MaterialSource);

    for mat_stage in material_stages {
        let mut mat_eps: Vec<ClusterEndpoint> = causal_endpoints
            .iter()
            .copied()
            .filter(|ep| stage_of.get(ep) == Some(&mat_stage))
            .collect();
        let mut mat_bary: BTreeMap<ClusterEndpoint, f32> = BTreeMap::new();
        for &ep in &mat_eps {
            if let Some(y) = resolve_downstream_barycenter_y(ep, &out_all, &y_of, 4) {
                mat_bary.insert(ep, y);
            }
        }
        mat_eps.sort_by(|&a, &b| {
            let ya = mat_bary.get(&a).copied().unwrap_or(f32::INFINITY);
            let yb = mat_bary.get(&b).copied().unwrap_or(f32::INFINITY);
            ya.total_cmp(&yb)
                .then_with(|| {
                    let aa = is_endpoint_active(graph, a, &active_nodes_in_sec);
                    let ab = is_endpoint_active(graph, b, &active_nodes_in_sec);
                    ab.cmp(&aa)
                })
                .then_with(|| endpoint_kind_rank(graph, a).cmp(&endpoint_kind_rank(graph, b)))
                .then_with(|| endpoint_sort_id(a).cmp(&endpoint_sort_id(b)))
        });
        for (idx, ep) in mat_eps.into_iter().enumerate() {
            let target_y = mat_bary
                .get(&ep)
                .copied()
                .unwrap_or((idx as f32) * LANE_STEP_Y);
            y_of.insert(ep, target_y);
        }
    }

    // Place Column 0 West `§ SCORE` sections Top -> Bottom in canonical score visit order.
    score_bucket.sort_by_key(|&ep| {
        let ord = ep
            .as_node()
            .and_then(|nid| score_order.get(&nid).copied())
            .unwrap_or(u32::MAX);
        (ord, endpoint_sort_id(ep))
    });
    for (idx, &ep) in score_bucket.iter().enumerate() {
        y_of.insert(ep, (idx as f32) * SCORE_ROW_STEP_Y);
    }

    // 4. Enforce guaranteed non-overlapping vertical separation inside every horizontal column.
    let mut col_members: BTreeMap<usize, Vec<ClusterEndpoint>> = BTreeMap::new();
    for &ep in score_bucket.iter().chain(causal_endpoints.iter()) {
        let st = stage_of[&ep];
        let col = col_index_of_stage[&st];
        col_members.entry(col).or_default().push(ep);
    }
    for members in col_members.values_mut() {
        members.sort_by(|&a, &b| {
            let ya = y_of.get(&a).copied().unwrap_or(0.0);
            let yb = y_of.get(&b).copied().unwrap_or(0.0);
            ya.total_cmp(&yb)
                .then_with(|| endpoint_sort_id(a).cmp(&endpoint_sort_id(b)))
        });
        let mut prev_y: Option<f32> = None;
        for &ep in members.iter() {
            let mut y = y_of.get(&ep).copied().unwrap_or(0.0).max(0.0);
            if let Some(py) = prev_y {
                let min_step = if stage_of.get(&ep) == Some(&ColumnStage::Score) {
                    SCORE_ROW_STEP_Y
                } else if env_tuck_target.contains_key(&ep) {
                    ENV_TUCK_OFFSET_Y
                } else {
                    LANE_STEP_Y
                };
                if y < py + min_step {
                    y = py + min_step;
                }
            }
            y_of.insert(ep, y);
            prev_y = Some(y);
        }
    }

    // 5. Materialize canonical `StarfieldNode`s across all 6 West -> East columns.
    let mut nodes: Vec<StarfieldNode> =
        Vec::with_capacity(causal_endpoints.len() + score_bucket.len());

    for (col_idx, members) in col_members {
        let world_x = col_x_of_index.get(&col_idx).copied().unwrap_or(0.0);
        for (lane, ep) in members.into_iter().enumerate() {
            let rank = rank_of[&ep];
            let stage = stage_of[&ep];
            let world_y = y_of.get(&ep).copied().unwrap_or(0.0);
            let is_hero = ep == hero_ep;
            let (width, height) = if is_hero {
                (STARFIELD_HERO_W, STARFIELD_HERO_H)
            } else {
                (STARFIELD_CARD_W, STARFIELD_CARD_H)
            };
            let breath_dx = -(width - STARFIELD_CARD_W) * 0.5;
            let breath_dy = -(height - STARFIELD_CARD_H) * 0.5;

            let is_active_context = if rank == CausalRank::Score {
                ep == ClusterEndpoint::Node(active_section)
            } else {
                ep.as_node()
                    .is_some_and(|n| n == active_section || active_nodes_in_sec.contains(&n))
            };

            nodes.push(StarfieldNode {
                endpoint: ep,
                rank,
                sub_col: stage.sub_col(),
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

    // 6. Compute uniform local `±X` and `±Y` Hero breathing WITHOUT mutating `world_x`/`world_y`.
    if let Some(hero_pos) = nodes.iter().position(|n| n.is_hero) {
        let hero_wx = nodes[hero_pos].world_x;
        let hero_cy = nodes[hero_pos].canonical_rect().center()[1];
        for (idx, node) in nodes.iter_mut().enumerate() {
            if idx == hero_pos {
                continue;
            }
            let [_, cy] = node.canonical_rect().center();
            let same_column = (node.world_x - hero_wx).abs() < SAME_COLUMN_EPS_X;
            if same_column {
                if cy < hero_cy {
                    node.breath_dy = -HERO_BREATH_Y_PX;
                } else if cy > hero_cy {
                    node.breath_dy = HERO_BREATH_Y_PX;
                }
            } else if node.world_x < hero_wx {
                node.breath_dx = -HERO_BREATH_X_PX;
            } else if node.world_x > hero_wx {
                node.breath_dx = HERO_BREATH_X_PX;
            }
        }
    }

    // 7. Build node lookup map, compute base bounds, and pre-assign staggered arch/gutter slots.
    let node_index: BTreeMap<ClusterEndpoint, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.endpoint, i))
        .collect();
    let mut bounds = compute_bounds(&nodes);
    let score_col_left_x = nodes
        .iter()
        .filter(|n| n.rank == CausalRank::Score)
        .map(|n| n.projected_rect().x)
        .fold(f32::INFINITY, f32::min);
    let score_col_left_x = if score_col_left_x.is_finite() {
        score_col_left_x
    } else {
        0.0
    };

    // Assign deterministic outward stagger slots to nonlinear Column 0 Score arches (shorter spans inside).
    let mut west_score_arches: Vec<(usize, WireId)> = Vec::new();
    let mut bus_aux_slots: BTreeMap<WireId, usize> = BTreeMap::new();
    let mut bus_aux_list: Vec<(usize, WireId)> = Vec::new();
    for wire in graph.wires().values() {
        let from_ep = state.effective_endpoint(graph, wire.from.0);
        let to_ep = state.effective_endpoint(graph, wire.to.0);
        let (Some(&fi), Some(&ti)) = (node_index.get(&from_ep), node_index.get(&to_ep)) else {
            continue;
        };
        let fn_node = &nodes[fi];
        let tn_node = &nodes[ti];
        let is_score = matches!(wire.payload, WirePayload::Score(_))
            || (fn_node.rank == CausalRank::Score && tn_node.rank == CausalRank::Score);
        if is_score {
            if !is_adjacent_downward_next(wire, fn_node, tn_node) {
                let span = fn_node.lane.abs_diff(tn_node.lane);
                west_score_arches.push((span, wire.id));
            }
        } else if from_ep != to_ep
            && stage_of.get(&from_ep) == Some(&ColumnStage::GroupReturnBus)
            && stage_of.get(&to_ep) == Some(&ColumnStage::GroupReturnBus)
        {
            let span = fn_node.lane.abs_diff(tn_node.lane);
            bus_aux_list.push((span, wire.id));
        }
    }
    west_score_arches.sort_by_key(|&(span, wid)| (span, wid));
    let west_score_slot: BTreeMap<WireId, usize> = west_score_arches
        .into_iter()
        .enumerate()
        .map(|(slot, (_, wid))| (wid, slot))
        .collect();
    bus_aux_list.sort_by_key(|&(span, wid)| (span, wid));
    for (slot, (_, wid)) in bus_aux_list.into_iter().enumerate() {
        bus_aux_slots.insert(wid, slot);
    }

    // 8. Route wires: Column 0 Score spine + staggered West arches, DoF Activate wires (`t = 0.28`),
    //    same-column Bus -> Return West gutter, tucked vertical Env stems, and causal West -> East cables.
    let large_graph = graph.nodes().len() > BROADCAST_COLLAPSE_NODE_THRESHOLD;
    let mut wires: Vec<StarfieldWire> = Vec::new();
    let mut broadcast_collapsed_count = 0_usize;

    for wire in graph.wires().values() {
        let from_ep = state.effective_endpoint(graph, wire.from.0);
        let to_ep = state.effective_endpoint(graph, wire.to.0);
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
        let is_activate = matches!(wire.payload, WirePayload::Activate(_));

        let collapsed = large_graph
            && !is_score
            && !is_activate
            && !is_one_hop_hero_or_focus
            && !is_hovered
            && rank_span >= BROADCAST_COLLAPSE_MIN_RANK_SPAN;

        if collapsed {
            broadcast_collapsed_count += 1;
        }

        let (route_kind, p0, ctrl1, ctrl2, p3, corridor_px, label_t) = if collapsed {
            let p0 = from_rect.port_anchor(CompassDir::East);
            let p3 = to_rect.port_anchor(CompassDir::West);
            let dx = (p3[0] - p0[0]).abs();
            (WireRouteKind::CollapsedBroadcast, p0, p0, p3, p3, dx, 0.5)
        } else if is_score {
            let (rk, p0, c1, c2, p3, corr) = route_score_wire(
                wire,
                from_node,
                to_node,
                score_col_left_x,
                west_score_slot.get(&wire.id).copied(),
            );
            let apex = cubic_midpoint(p0, c1, c2, p3);
            if apex[0] < score_col_left_x {
                bounds.min_x = bounds.min_x.min(apex[0] - 40.0);
            }
            (rk, p0, c1, c2, p3, corr, 0.5)
        } else if is_activate {
            let (_, p0, c1, c2, p3, corr) = route_causal_wire(from_rect, to_rect);
            (
                WireRouteKind::Activate,
                p0,
                c1,
                c2,
                p3,
                corr,
                ACTIVATE_WIRE_LABEL_T,
            )
        } else if let Some(&slot) = bus_aux_slots.get(&wire.id) {
            let (rk, p0, c1, c2, p3, corr) = route_bus_aux_gutter_wire(from_rect, to_rect, slot);
            (rk, p0, c1, c2, p3, corr, 0.5)
        } else if (from_node.world_x - to_node.world_x).abs() < SAME_COLUMN_EPS_X {
            let (rk, p0, c1, c2, p3, corr) = route_vertical_column_wire(from_rect, to_rect);
            (rk, p0, c1, c2, p3, corr, 0.5)
        } else {
            let (rk, p0, c1, c2, p3, corr) = route_causal_wire(from_rect, to_rect);
            (rk, p0, c1, c2, p3, corr, 0.5)
        };

        let midpoint = cubic_point(p0, ctrl1, ctrl2, p3, label_t);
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
            label_t,
            corridor_px,
            collapsed,
            rank_span,
            muted: wire.muted,
            summary: format_starfield_wire_summary(project, wire),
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

fn push_unique(
    map: &mut BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>>,
    key: ClusterEndpoint,
    val: ClusterEndpoint,
) {
    let entry = map.entry(key).or_default();
    if !entry.contains(&val) {
        entry.push(val);
    }
}

fn rig_cluster_key(
    graph: &ProjectGraph,
    ep: ClusterEndpoint,
    out_audio: &BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>>,
    rank_of: &BTreeMap<ClusterEndpoint, CausalRank>,
) -> (u8, u64) {
    if let ClusterEndpoint::Node(nid) = ep {
        if let Some(gid) = graph.node(nid).and_then(|n| n.group) {
            return (0, gid.get());
        }
    } else if let ClusterEndpoint::FoldedGroup(gid) = ep {
        return (0, gid.get());
    }
    // Walk downstream audio edges to find the first Group Bus for ungrouped voices.
    let mut cur = ep;
    let mut seen: BTreeSet<ClusterEndpoint> = BTreeSet::new();
    while seen.insert(cur) {
        if rank_of.get(&cur) == Some(&CausalRank::Buses) {
            let is_group = matches!(
                cur.as_node().and_then(|nid| graph.node(nid)).map(|n| &n.body),
                Some(NodeBody::Bus(b)) if b.role == BusRole::Group
            );
            if is_group {
                return (1, endpoint_sort_id(cur).1);
            }
            break;
        }
        let Some(next) = out_audio.get(&cur).and_then(|outs| outs.first().copied()) else {
            break;
        };
        cur = next;
    }
    (2, endpoint_sort_id(ep).1)
}

fn avg_placed_y(
    peers: Option<&Vec<ClusterEndpoint>>,
    y_of: &BTreeMap<ClusterEndpoint, f32>,
) -> Option<f32> {
    let peers = peers?;
    let mut sum = 0.0_f32;
    let mut count = 0_usize;
    for ep in peers {
        if let Some(&y) = y_of.get(ep) {
            sum += y;
            count += 1;
        }
    }
    (count > 0).then(|| sum / (count as f32))
}

fn resolve_downstream_barycenter_y(
    ep: ClusterEndpoint,
    out_all: &BTreeMap<ClusterEndpoint, Vec<ClusterEndpoint>>,
    y_of: &BTreeMap<ClusterEndpoint, f32>,
    max_depth: usize,
) -> Option<f32> {
    let mut frontier: Vec<ClusterEndpoint> = vec![ep];
    let mut visited: BTreeSet<ClusterEndpoint> = BTreeSet::from([ep]);
    for _ in 0..max_depth {
        let mut next_frontier = Vec::new();
        let mut sum = 0.0_f32;
        let mut count = 0_usize;
        for cur in frontier {
            if let Some(outs) = out_all.get(&cur) {
                for &dst in outs {
                    if let Some(&y) = y_of.get(&dst) {
                        sum += y;
                        count += 1;
                    } else if visited.insert(dst) {
                        next_frontier.push(dst);
                    }
                }
            }
        }
        if count > 0 {
            return Some(sum / (count as f32));
        }
        if next_frontier.is_empty() {
            break;
        }
        frontier = next_frontier;
    }
    None
}

fn is_endpoint_active(
    graph: &ProjectGraph,
    ep: ClusterEndpoint,
    active_nodes: &BTreeSet<NodeId>,
) -> bool {
    match ep {
        ClusterEndpoint::Node(nid) => active_nodes.contains(&nid),
        ClusterEndpoint::FoldedGroup(gid) => graph
            .group(gid)
            .is_some_and(|g| g.members.iter().any(|m| active_nodes.contains(m))),
    }
}

fn endpoint_kind_rank(graph: &ProjectGraph, ep: ClusterEndpoint) -> u8 {
    match ep {
        ClusterEndpoint::Node(nid) => graph.node(nid).map_or(255, |n| body_kind_rank(&n.body)),
        ClusterEndpoint::FoldedGroup(_) => 15,
    }
}

fn classify_endpoint_rank(graph: &ProjectGraph, ep: ClusterEndpoint) -> CausalRank {
    match ep {
        ClusterEndpoint::Node(nid) => graph
            .node(nid)
            .map_or(CausalRank::Processing, |n| classify_causal_rank(&n.body)),
        ClusterEndpoint::FoldedGroup(gid) => classify_group_rank(graph, gid),
    }
}

fn classify_group_rank(graph: &ProjectGraph, gid: GroupId) -> CausalRank {
    let Some(group) = graph.group(gid) else {
        return CausalRank::Voices;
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
        CausalRank::Voices
    } else {
        best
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

/// Route a vertical stem connecting a tucked modulator (e.g. `Env` directly beneath its `Filter`
/// or `VCA`) cleanly from `North -> South` (or `South -> North`) with zero horizontal card crossings.
fn route_vertical_column_wire(
    from_rect: LayoutRect,
    to_rect: LayoutRect,
) -> (WireRouteKind, [f32; 2], [f32; 2], [f32; 2], [f32; 2], f32) {
    let (p0, p3) = if from_rect.y >= to_rect.y {
        (
            from_rect.port_anchor(CompassDir::North),
            to_rect.port_anchor(CompassDir::South),
        )
    } else {
        (
            from_rect.port_anchor(CompassDir::South),
            to_rect.port_anchor(CompassDir::North),
        )
    };
    let dy = p3[1] - p0[1];
    let tangent_y = dy * 0.45;
    let ctrl1 = [p0[0], p0[1] + tangent_y];
    let ctrl2 = [p3[0], p3[1] - tangent_y];
    let corridor_px = dy.abs();
    (
        WireRouteKind::CausalBezier,
        p0,
        ctrl1,
        ctrl2,
        p3,
        corridor_px,
    )
}

/// Route a same-column `Group Bus -> Return Bus` aux send cleanly along a dedicated West vertical
/// gutter so aux sends never slice diagonally behind sibling Group bus cards.
fn route_bus_aux_gutter_wire(
    from_rect: LayoutRect,
    to_rect: LayoutRect,
    slot: usize,
) -> (WireRouteKind, [f32; 2], [f32; 2], [f32; 2], [f32; 2], f32) {
    let p0 = [from_rect.x + 18.0, from_rect.bottom()];
    let p3 = to_rect.port_anchor(CompassDir::West);
    let gutter_x = from_rect.x.min(to_rect.x)
        - BUS_AUX_GUTTER_BASE_PX
        - (slot as f32) * BUS_AUX_GUTTER_STAGGER_PX;
    let ctrl1 = [gutter_x, p0[1] + 22.0];
    let ctrl2 = [gutter_x, p3[1]];
    let corridor_px = (from_rect.x - gutter_x).abs();
    (
        WireRouteKind::BusAuxGutter,
        p0,
        ctrl1,
        ctrl2,
        p3,
        corridor_px,
    )
}

#[inline]
fn is_adjacent_downward_next(
    wire: &SmartWire,
    from_node: &StarfieldNode,
    to_node: &StarfieldNode,
) -> bool {
    wire.from.0 != wire.to.0
        && matches!(
            wire.payload,
            WirePayload::Score(e) if matches!(e.transition, ScoreTransition::Next)
        )
        && to_node.lane == from_node.lane + 1
}

/// Route Column 0 West `§ SCORE` wires:
/// - Adjacent downward `Next` transitions flow along the center spine (`South -> North`).
/// - All nonlinear roadmap jumps (`LoopBack`, `D.S.`, `D.C.`, `VoltaPass`, `ToCoda`, `Fine`,
///   self-loops, and non-adjacent skips) route along the **West margin** staggered outward by span
///   so return arches and their opaque pills never cross or crowd Column 0's East `Activate` face.
fn route_score_wire(
    wire: &SmartWire,
    from_node: &StarfieldNode,
    to_node: &StarfieldNode,
    score_col_left_x: f32,
    west_slot: Option<usize>,
) -> (WireRouteKind, [f32; 2], [f32; 2], [f32; 2], [f32; 2], f32) {
    let from_rect = from_node.projected_rect();
    let to_rect = to_node.projected_rect();
    if is_adjacent_downward_next(wire, from_node, to_node) {
        let p0 = from_rect.port_anchor(CompassDir::South);
        let p3 = to_rect.port_anchor(CompassDir::North);
        let dy = (p3[1] - p0[1]).max(1.0);
        let ctrl1 = [p0[0], p0[1] + dy * 0.45];
        let ctrl2 = [p3[0], p3[1] - dy * 0.45];
        return (WireRouteKind::ScoreRoadmap, p0, ctrl1, ctrl2, p3, dy);
    }

    let slot = west_slot.unwrap_or(0) as f32;
    let apex_offset = SCORE_WEST_APEX_BASE_PX + slot * SCORE_WEST_APEX_STAGGER_PX;
    // Cubic midpoint X for West-to-West endpoints at `p0.x == p3.x == col_left` is
    // `0.25 * col_left + 0.75 * ctrl_x`, so dividing by 0.75 hits exact visual apex spacing.
    let ctrl_x = score_col_left_x - apex_offset / 0.75;

    let (p0, p3) = if wire.from.0 == wire.to.0 {
        (
            [from_rect.x, from_rect.y + from_rect.h * 0.74],
            [from_rect.x, from_rect.y + from_rect.h * 0.26],
        )
    } else {
        (
            from_rect.port_anchor(CompassDir::West),
            to_rect.port_anchor(CompassDir::West),
        )
    };
    let ctrl1 = [ctrl_x, p0[1]];
    let ctrl2 = [ctrl_x, p3[1]];
    (
        WireRouteKind::ScoreRoadmap,
        p0,
        ctrl1,
        ctrl2,
        p3,
        apex_offset,
    )
}

#[inline]
fn cubic_midpoint(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p3: [f32; 2]) -> [f32; 2] {
    cubic_point(p0, c1, c2, p3, 0.5)
}

#[inline]
fn cubic_point(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    let w0 = u * u * u;
    let w1 = 3.0 * u * u * t;
    let w2 = 3.0 * u * t * t;
    let w3 = t * t * t;
    [
        w0 * p0[0] + w1 * c1[0] + w2 * c2[0] + w3 * p3[0],
        w0 * p0[1] + w1 * c1[1] + w2 * c2[1] + w3 * p3[1],
    ]
}

fn format_starfield_wire_summary(project: &Project, wire: &SmartWire) -> Option<String> {
    match wire.payload {
        WirePayload::Score(edge) => match edge.transition {
            ScoreTransition::Next => {
                (edge.pickup_steps != 0).then(|| format!("pickup {:+}", edge.pickup_steps))
            }
            ScoreTransition::VoltaPass { pass } => Some(format!("Volta {pass}")),
            ScoreTransition::LoopBack { repeats } => {
                Some(format!("×{} ↩", repeats.saturating_add(1)))
            }
            ScoreTransition::DalSegno => Some("D.S. ↩".into()),
            ScoreTransition::DaCapo => Some("D.C. ↩".into()),
            ScoreTransition::ToCoda => Some("⊕ Coda".into()),
            ScoreTransition::Fine => Some("Fine ◆".into()),
        },
        WirePayload::Activate(act) => {
            let mut parts: Vec<String> = Vec::new();
            if act.suppress {
                parts.push("×".into());
            }
            if let Some((start, end)) = act.window {
                let sec_steps = project
                    .resolve_section(wire.from.0)
                    .map(|r| {
                        u32::from(r.bars.max(1)) * (r.time_signature.steps_per_bar().max(1) as u32)
                    })
                    .unwrap_or(16)
                    .max(1) as f32;
                let p0 = ((f32::from(start) / sec_steps) * 100.0).round() as u16;
                let p1 = ((f32::from(end) / sec_steps) * 100.0).round().min(100.0) as u16;
                parts.push(format!("{p0}–{p1}%"));
            }
            if act.transpose_semitones != 0 {
                parts.push(format!("{:+}st", act.transpose_semitones));
            }
            if act.phase_offset_steps != 0 {
                parts.push(format!("↔{:+}st", act.phase_offset_steps));
            }
            if let Some(pass) = act.pass {
                parts.push(format!("p{pass}"));
            }
            (!parts.is_empty()).then(|| parts.join(" · "))
        }
        WirePayload::Signal { amount, .. } if (amount - 1.0).abs() > 1e-3 => {
            Some(format!("{:+.0}%", amount * 100.0))
        }
        WirePayload::Events(route) if route.low_midi == route.high_midi => {
            Some(cadence_core::music::note_name(route.low_midi))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::graph::demo::canonical_open_graph_project;

    #[test]
    fn canonical_open_graph_solves_as_widescreen_constellation_with_zero_card_overlaps() {
        let project = canonical_open_graph_project();
        let start = project.start_section;

        // Verify zero card overlaps when Hero sits on a Filter, Bus, Voice, Material, and Section.
        let sample_heroes: Vec<NodeId> = project
            .graph
            .nodes()
            .iter()
            .filter(|(_, n)| {
                matches!(
                    n.body,
                    NodeBody::Filter(_)
                        | NodeBody::Bus(_)
                        | NodeBody::Vco(_)
                        | NodeBody::Notes(_)
                        | NodeBody::Section(_)
                )
            })
            .take(8)
            .map(|(&id, _)| id)
            .collect();

        for hero in sample_heroes {
            let mut st = StarfieldState::new(start, &project);
            st.promote_center(hero);
            let layout = solve_starfield(&project, start, &st);

            // True widescreen bounding aspect ratio (wider than tall!).
            assert!(
                layout.bounds.width() > layout.bounds.height() * 1.4,
                "Expected widescreen aspect ratio, got {:.1} x {:.1}",
                layout.bounds.width(),
                layout.bounds.height()
            );

            // Fit zoom at 1440x820 across the full unfolded 11-column constellation stays crisp (`>= 0.45x`).
            let fit = layout.fit_zoom(1440.0, 820.0);
            assert!(
                fit >= 0.45,
                "Expected comfortable widescreen Fit zoom >= 0.45x, got {fit:.3}x"
            );

            // Zero projected rectangle overlap across ALL pairs of nodes.
            for (i, a) in layout.nodes.iter().enumerate() {
                let ra = a.projected_rect();
                for b in &layout.nodes[i + 1..] {
                    let rb = b.projected_rect();
                    let overlaps = ra.x < rb.right()
                        && ra.right() > rb.x
                        && ra.y < rb.bottom()
                        && ra.bottom() > rb.y;
                    assert!(
                        !overlaps,
                        "Hero {hero:?}: {:?} ({ra:?}) overlaps {:?} ({rb:?})",
                        a.endpoint, b.endpoint
                    );
                }
            }
        }
    }

    #[test]
    fn transitive_post_bus_fx_and_bus_aux_gutter_preserve_west_to_east_order() {
        use cadence_core::graph::{BusSpec, InPort, OutPort};
        use cadence_core::mixer::{CompressorPatch, LimiterPatch};

        let mut project = Project::new("PostBus Chain");
        let master = project.graph.master_bus_id().expect("master bus");
        let grp = project
            .graph
            .insert_node("Synth Bus", NodeBody::Bus(BusSpec::group()))
            .unwrap();
        let ret = project
            .graph
            .insert_node("Hall Return", NodeBody::Bus(BusSpec::aux_return()))
            .unwrap();
        let comp = project
            .graph
            .insert_node("Bus Comp", NodeBody::Compressor(CompressorPatch::default()))
            .unwrap();
        let lim = project
            .graph
            .insert_node("Bus Limiter", NodeBody::Limiter(LimiterPatch::default()))
            .unwrap();

        project
            .graph
            .connect_wire(
                (grp, OutPort::Out),
                (comp, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        project
            .graph
            .connect_wire(
                (comp, OutPort::Out),
                (lim, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        project
            .graph
            .connect_wire(
                (lim, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        project
            .graph
            .connect_wire(
                (grp, OutPort::Out),
                (ret, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        project
            .graph
            .connect_wire(
                (ret, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();

        let st = StarfieldState::new(project.start_section, &project);
        let layout = solve_starfield(&project, project.start_section, &st);
        let x_of = |nid| {
            layout
                .node_for(ClusterEndpoint::Node(nid))
                .expect("node placed")
                .world_x
        };
        assert!(x_of(grp) < x_of(comp));
        assert!(x_of(comp) < x_of(lim));
        assert!(x_of(lim) < x_of(master));

        let aux_wire = layout
            .wires
            .iter()
            .find(|w| w.from == ClusterEndpoint::Node(grp) && w.to == ClusterEndpoint::Node(ret))
            .expect("Group -> Return aux wire present");
        assert_eq!(aux_wire.route_kind, WireRouteKind::BusAuxGutter);
    }
}
