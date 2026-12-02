//! Stateless Compass Cluster solver (`ClusterSolver`) enforcing canonical sector
//! ordering, `effective_cluster_node` fold proxying, and `>= 100 px` Bezier wire corridors.

use super::{
    LayoutRect, SolvedCard, SolvedCluster, SolvedGhostSlot, SolvedWire, CARD_GAP, CARD_H, CARD_W,
    CLUSTER_CANVAS_H, CLUSTER_CANVAS_W,
};
use crate::keys::CompassDir;
use crate::score_walk::walk_score;
use cadence_core::graph::{
    coerce_port, effective_cluster_node, out_port_signal, BusRole, ClusterEndpoint, GroupId,
    GroupScope, InPort, NodeBody, NodeId, Project, ProjectGraph, ScoreTransition, SignalKind,
    SmartWire, WireCurve, WireId, WirePayload,
};
use std::collections::{BTreeMap, BTreeSet};

/// Pure, stateless Compass Cluster layout solver.
pub struct ClusterSolver;

impl ClusterSolver {
    pub fn solve(project: &Project, center_id: NodeId, active_section: NodeId) -> SolvedCluster {
        let graph = &project.graph;
        let timeline = walk_score(project);
        let mut score_order: BTreeMap<NodeId, u32> = BTreeMap::new();
        for sp in &timeline.spans {
            score_order.entry(sp.section_id).or_insert(sp.index as u32);
        }

        let hub_rect = LayoutRect {
            x: (CLUSTER_CANVAS_W - CARD_W) * 0.5,
            y: (CLUSTER_CANVAS_H - CARD_H) * 0.5,
            w: CARD_W,
            h: CARD_H,
        };
        let hub_ep = ClusterEndpoint::Node(center_id);
        let hub = SolvedCard {
            endpoint: hub_ep,
            sector: None,
            rect: hub_rect,
            domain: endpoint_domain(graph, hub_ep),
            is_active_context: center_id == active_section,
        };

        let mut sector_map: BTreeMap<ClusterEndpoint, CompassDir> = BTreeMap::new();
        let mut edge_bundles: BTreeMap<ClusterEndpoint, (Vec<SmartWire>, bool)> = BTreeMap::new();

        let mut assign = |ep: ClusterEndpoint, dir: CompassDir| {
            if ep == hub_ep {
                return;
            }
            sector_map
                .entry(ep)
                .and_modify(|cur| {
                    if sector_priority(dir) < sector_priority(*cur) {
                        *cur = dir;
                    }
                })
                .or_insert(dir);
        };

        if let Some(center_node) = graph.node(center_id) {
            if let Some(gid) = center_node.group {
                if graph.group(gid).is_some_and(|g| !g.folded) {
                    assign(ClusterEndpoint::FoldedGroup(gid), CompassDir::North);
                }
            }
            if let NodeBody::Section(sec) = &center_node.body {
                if let Some(base) = sec.base_section {
                    assign(
                        effective_cluster_node(graph, base, Some(center_id)),
                        CompassDir::North,
                    );
                }
                if let Ok(res) = project.resolve_section(center_id) {
                    for active_nid in res.active_nodes {
                        assign(
                            effective_cluster_node(graph, active_nid, Some(center_id)),
                            CompassDir::East,
                        );
                    }
                }
            }
        }

        for (&sid, snode) in graph.nodes() {
            if sid != center_id && matches!(snode.body, NodeBody::Section(_)) {
                if let Ok(res) = project.resolve_section(sid) {
                    if res.active_nodes.contains(&center_id) {
                        assign(ClusterEndpoint::Node(sid), CompassDir::North);
                    }
                }
            }
        }

        for wire in graph.wires().values() {
            if wire.from.0 == center_id && wire.to.0 != center_id {
                let ep = effective_cluster_node(graph, wire.to.0, Some(center_id));
                let dir = classify_outgoing_wire(graph, center_id, wire);
                assign(ep, dir);
                let bundle = edge_bundles.entry(ep).or_insert_with(|| (Vec::new(), true));
                bundle.0.push(*wire);
                bundle.1 = true;
            } else if wire.to.0 == center_id && wire.from.0 != center_id {
                let ep = effective_cluster_node(graph, wire.from.0, Some(center_id));
                let dir = classify_incoming_wire(graph, wire);
                assign(ep, dir);
                let bundle = edge_bundles
                    .entry(ep)
                    .or_insert_with(|| (Vec::new(), false));
                bundle.0.push(*wire);
            }
        }

        let (mut n_eps, mut w_eps, mut e_eps, mut s_eps) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (&ep, &dir) in &sector_map {
            match dir {
                CompassDir::North => n_eps.push(ep),
                CompassDir::West => w_eps.push(ep),
                CompassDir::East => e_eps.push(ep),
                CompassDir::South => s_eps.push(ep),
            }
        }

        for eps in [&mut n_eps, &mut w_eps, &mut e_eps, &mut s_eps] {
            eps.sort_by_key(|&ep| canonical_sort_key(graph, ep, &score_order));
        }

        let north = layout_horizontal_row(graph, &n_eps, CompassDir::North, 64.0, active_section);
        let south = layout_horizontal_row(
            graph,
            &s_eps,
            CompassDir::South,
            CLUSTER_CANVAS_H - 64.0 - CARD_H,
            active_section,
        );
        let west = layout_vertical_col(graph, &w_eps, CompassDir::West, 120.0, active_section);
        let east = layout_vertical_col(
            graph,
            &e_eps,
            CompassDir::East,
            CLUSTER_CANVAS_W - 120.0 - CARD_W,
            active_section,
        );

        let mut card_rects: BTreeMap<ClusterEndpoint, (CompassDir, LayoutRect)> = BTreeMap::new();
        for card in north.iter().chain(&west).chain(&east).chain(&south) {
            if let Some(sec) = card.sector {
                card_rects.insert(card.endpoint, (sec, card.rect));
            }
        }

        let mut wires = Vec::new();
        for (&ep, &(sector, neighbor_rect)) in &card_rects {
            let Some((bundle, hub_is_source)) = edge_bundles.get(&ep) else {
                continue;
            };
            if bundle.is_empty() {
                continue;
            }
            let primary = bundle[0];
            let wire_ids: Vec<WireId> = bundle.iter().map(|w| w.id).collect();
            let from_body = graph.node(primary.from.0).map(|n| &n.body);
            let to_body = graph.node(primary.to.0).map(|n| &n.body);
            let domain = from_body
                .and_then(|b| out_port_signal(b, primary.from.1))
                .unwrap_or(SignalKind::Audio);
            let coercion = from_body
                .zip(to_body)
                .and_then(|(fb, tb)| coerce_port(fb, primary.from.1, tb, primary.to.1));

            let (hub_anchor, neighbor_anchor, corridor_px) =
                compute_corridor_anchors(hub_rect, neighbor_rect, sector);
            let (p0, p3) = if *hub_is_source {
                (hub_anchor, neighbor_anchor)
            } else {
                (neighbor_anchor, hub_anchor)
            };
            let (ctrl1, ctrl2) = compute_bezier_controls(p0, p3, sector);
            let midpoint = [
                0.125 * p0[0] + 0.375 * ctrl1[0] + 0.375 * ctrl2[0] + 0.125 * p3[0],
                0.125 * p0[1] + 0.375 * ctrl1[1] + 0.375 * ctrl2[1] + 0.125 * p3[1],
            ];
            wires.push(SolvedWire {
                wire_ids,
                primary_wire: primary.id,
                from: if *hub_is_source { hub_ep } else { ep },
                to: if *hub_is_source { ep } else { hub_ep },
                sector,
                domain,
                coercion,
                p0,
                ctrl1,
                ctrl2,
                p3,
                midpoint,
                corridor_px,
                summary: format_wire_summary(&primary, bundle.len()),
                muted: bundle.iter().all(|w| w.muted),
            });
        }

        let ghosts = [
            SolvedGhostSlot {
                dir: CompassDir::North,
                rect: LayoutRect {
                    x: hub_rect.x + 30.0,
                    y: 12.0,
                    w: CARD_W - 60.0,
                    h: 34.0,
                },
                label: "+ Context (ak)",
            },
            SolvedGhostSlot {
                dir: CompassDir::West,
                rect: LayoutRect {
                    x: 16.0,
                    y: hub_rect.y + 25.0,
                    w: 88.0,
                    h: 34.0,
                },
                label: "+ Input (ah)",
            },
            SolvedGhostSlot {
                dir: CompassDir::East,
                rect: LayoutRect {
                    x: CLUSTER_CANVAS_W - 104.0,
                    y: hub_rect.y + 25.0,
                    w: 88.0,
                    h: 34.0,
                },
                label: "+ Out (al)",
            },
            SolvedGhostSlot {
                dir: CompassDir::South,
                rect: LayoutRect {
                    x: hub_rect.x + 30.0,
                    y: CLUSTER_CANVAS_H - 46.0,
                    w: CARD_W - 60.0,
                    h: 34.0,
                },
                label: "+ Mod (aj)",
            },
        ];

        SolvedCluster {
            center_id,
            active_section,
            hub,
            north,
            west,
            east,
            south,
            wires,
            ghosts,
        }
    }

    pub fn outer_ring_endpoints(
        project: &Project,
        cluster: &SolvedCluster,
    ) -> Vec<ClusterEndpoint> {
        let mut seen: BTreeSet<ClusterEndpoint> = cluster
            .all_cards()
            .into_iter()
            .map(|c| c.endpoint)
            .collect();
        let mut outer = Vec::new();
        for card in cluster.all_cards() {
            if card.endpoint == cluster.hub.endpoint {
                continue;
            }
            match card.endpoint {
                ClusterEndpoint::Node(nid) => {
                    let hop = Self::solve(project, nid, cluster.active_section);
                    for hop_card in hop.all_cards() {
                        let mapped = match hop_card.endpoint {
                            ClusterEndpoint::Node(hn) => {
                                effective_cluster_node(&project.graph, hn, Some(cluster.center_id))
                            }
                            fg @ ClusterEndpoint::FoldedGroup(_) => fg,
                        };
                        if seen.insert(mapped) {
                            outer.push(mapped);
                        }
                    }
                }
                ClusterEndpoint::FoldedGroup(gid) => {
                    let Some(group) = project.graph.group(gid) else {
                        continue;
                    };
                    for w in project.graph.wires().values() {
                        if w.muted {
                            continue;
                        }
                        let from_in = group.members.contains(&w.from.0);
                        let to_in = group.members.contains(&w.to.0);
                        let ext_nid = if from_in && !to_in {
                            Some(w.to.0)
                        } else if to_in && !from_in {
                            Some(w.from.0)
                        } else {
                            None
                        };
                        if let Some(ext) = ext_nid.filter(|&id| id != cluster.center_id) {
                            let ep = effective_cluster_node(
                                &project.graph,
                                ext,
                                Some(cluster.center_id),
                            );
                            if seen.insert(ep) {
                                outer.push(ep);
                            }
                        }
                    }
                }
            }
        }
        outer
    }

    pub fn primary_group_member(graph: &ProjectGraph, group_id: GroupId) -> Option<NodeId> {
        let group = graph.group(group_id)?;
        let is_voice_group = matches!(group.scope, GroupScope::Poly { .. });
        group.members.iter().copied().min_by_key(|&nid| {
            graph.node(nid).map_or((99, nid), |n| {
                let rank = if is_voice_group {
                    voice_group_member_rank(&n.body)
                } else {
                    body_kind_rank(&n.body)
                };
                (rank, nid)
            })
        })
    }
}

fn voice_group_member_rank(body: &NodeBody) -> u8 {
    match body {
        NodeBody::Vco(_) => 1,
        NodeBody::Sampler(_) => 2,
        NodeBody::Resonator(_) => 3,
        NodeBody::Noise(_) => 4,
        NodeBody::AudioIn(_) => 5,
        NodeBody::Filter(_) => 6,
        NodeBody::Drive(_) => 7,
        NodeBody::LoFi(_) => 8,
        NodeBody::Vca(_) => 9,
        other => 10 + body_kind_rank(other),
    }
}

fn sector_priority(dir: CompassDir) -> u8 {
    match dir {
        CompassDir::West => 0,
        CompassDir::East => 1,
        CompassDir::North => 2,
        CompassDir::South => 3,
    }
}

fn classify_incoming_wire(graph: &ProjectGraph, wire: &SmartWire) -> CompassDir {
    let from_sig = graph
        .node(wire.from.0)
        .and_then(|n| out_port_signal(&n.body, wire.from.1));
    match (from_sig, wire.to.1) {
        (_, InPort::ScoreActivate) => CompassDir::North,
        (_, InPort::ScoreIn | InPort::MainIn | InPort::Events | InPort::AudioIn) => {
            CompassDir::West
        }
        (Some(SignalKind::Events), InPort::PitchCv | InPort::TrigIn | InPort::Choke) => {
            CompassDir::West
        }
        _ => CompassDir::South,
    }
}

fn classify_outgoing_wire(graph: &ProjectGraph, center_id: NodeId, wire: &SmartWire) -> CompassDir {
    if matches!(
        graph.node(center_id).map(|n| &n.body),
        Some(NodeBody::Section(_))
    ) && wire.to.1 == InPort::ScoreIn
    {
        return CompassDir::South;
    }
    CompassDir::East
}

pub fn endpoint_domain(graph: &ProjectGraph, ep: ClusterEndpoint) -> SignalKind {
    match ep {
        ClusterEndpoint::Node(nid) => graph
            .node(nid)
            .map_or(SignalKind::Audio, |n| body_domain(&n.body)),
        ClusterEndpoint::FoldedGroup(gid) => match graph.group(gid).map(|g| &g.scope) {
            Some(GroupScope::Poly { .. }) => SignalKind::Audio,
            Some(GroupScope::Visual) => ClusterSolver::primary_group_member(graph, gid)
                .and_then(|nid| graph.node(nid))
                .map_or(SignalKind::Audio, |n| body_domain(&n.body)),
            None => SignalKind::Audio,
        },
    }
}

pub fn body_domain(body: &NodeBody) -> SignalKind {
    match body {
        NodeBody::Section(_) => SignalKind::Score,
        NodeBody::Notes(_)
        | NodeBody::Euclidean(_)
        | NodeBody::Transform(_)
        | NodeBody::Split(_) => SignalKind::Events,
        NodeBody::Curve(_) | NodeBody::Macro(_) | NodeBody::Env(_) | NodeBody::Lfo(_) => {
            SignalKind::Control
        }
        _ => SignalKind::Audio,
    }
}

pub fn body_kind_rank(body: &NodeBody) -> u8 {
    match body {
        NodeBody::Section(_) => 1,
        NodeBody::Notes(_) => 2,
        NodeBody::Euclidean(_) => 3,
        NodeBody::Transform(_) => 4,
        NodeBody::Split(_) => 5,
        NodeBody::Macro(_) => 6,
        NodeBody::Curve(_) => 7,
        NodeBody::Lfo(_) => 8,
        NodeBody::Env(_) => 9,
        NodeBody::Vco(_) => 10,
        NodeBody::Sampler(_) => 11,
        NodeBody::Noise(_) => 12,
        NodeBody::AudioIn(_) => 13,
        NodeBody::Resonator(_) => 14,
        NodeBody::Filter(_) => 15,
        NodeBody::Drive(_) => 16,
        NodeBody::LoFi(_) => 17,
        NodeBody::Vca(_) => 18,
        NodeBody::Eq(_) => 19,
        NodeBody::Compressor(_) => 20,
        NodeBody::Chorus(_) => 21,
        NodeBody::Delay(_) => 22,
        NodeBody::Reverb(_) => 23,
        NodeBody::Limiter(_) => 24,
        NodeBody::Bus(b) => match b.role {
            BusRole::Group => 25,
            BusRole::Return => 26,
            BusRole::Master => 27,
        },
    }
}

fn canonical_sort_key(
    graph: &ProjectGraph,
    ep: ClusterEndpoint,
    score_order: &BTreeMap<NodeId, u32>,
) -> (u8, u32, u64) {
    match ep {
        ClusterEndpoint::FoldedGroup(gid) => (0, 0, gid.get()),
        ClusterEndpoint::Node(nid) => {
            let rank = graph.node(nid).map_or(99, |n| body_kind_rank(&n.body));
            let s_ord = score_order.get(&nid).copied().unwrap_or(u32::MAX);
            (rank, s_ord, nid.get())
        }
    }
}

fn layout_horizontal_row(
    graph: &ProjectGraph,
    eps: &[ClusterEndpoint],
    sector: CompassDir,
    y: f32,
    active_section: NodeId,
) -> Vec<SolvedCard> {
    if eps.is_empty() {
        return Vec::new();
    }
    let count = eps.len() as f32;
    let start_x =
        ((CLUSTER_CANVAS_W - (count * CARD_W + (count - 1.0) * CARD_GAP)) * 0.5).max(24.0);
    eps.iter()
        .enumerate()
        .map(|(i, &ep)| SolvedCard {
            endpoint: ep,
            sector: Some(sector),
            rect: LayoutRect {
                x: start_x + (i as f32) * (CARD_W + CARD_GAP),
                y,
                w: CARD_W,
                h: CARD_H,
            },
            domain: endpoint_domain(graph, ep),
            is_active_context: ep == ClusterEndpoint::Node(active_section),
        })
        .collect()
}

fn layout_vertical_col(
    graph: &ProjectGraph,
    eps: &[ClusterEndpoint],
    sector: CompassDir,
    x: f32,
    active_section: NodeId,
) -> Vec<SolvedCard> {
    if eps.is_empty() {
        return Vec::new();
    }
    let count = eps.len() as f32;
    let start_y =
        ((CLUSTER_CANVAS_H - (count * CARD_H + (count - 1.0) * CARD_GAP)) * 0.5).max(64.0);
    eps.iter()
        .enumerate()
        .map(|(i, &ep)| SolvedCard {
            endpoint: ep,
            sector: Some(sector),
            rect: LayoutRect {
                x,
                y: start_y + (i as f32) * (CARD_H + CARD_GAP),
                w: CARD_W,
                h: CARD_H,
            },
            domain: endpoint_domain(graph, ep),
            is_active_context: ep == ClusterEndpoint::Node(active_section),
        })
        .collect()
}

fn compute_corridor_anchors(
    hub: LayoutRect,
    neighbor: LayoutRect,
    sector: CompassDir,
) -> ([f32; 2], [f32; 2], f32) {
    match sector {
        CompassDir::North => {
            let (h, n) = (
                hub.port_anchor(CompassDir::North),
                neighbor.port_anchor(CompassDir::South),
            );
            (h, n, (h[1] - n[1]).abs())
        }
        CompassDir::South => {
            let (h, n) = (
                hub.port_anchor(CompassDir::South),
                neighbor.port_anchor(CompassDir::North),
            );
            (h, n, (n[1] - h[1]).abs())
        }
        CompassDir::West => {
            let (h, n) = (
                hub.port_anchor(CompassDir::West),
                neighbor.port_anchor(CompassDir::East),
            );
            (h, n, (h[0] - n[0]).abs())
        }
        CompassDir::East => {
            let (h, n) = (
                hub.port_anchor(CompassDir::East),
                neighbor.port_anchor(CompassDir::West),
            );
            (h, n, (n[0] - h[0]).abs())
        }
    }
}

fn compute_bezier_controls(p0: [f32; 2], p3: [f32; 2], sector: CompassDir) -> ([f32; 2], [f32; 2]) {
    match sector {
        CompassDir::West | CompassDir::East => {
            let mid_x = (p0[0] + p3[0]) * 0.5;
            ([mid_x, p0[1]], [mid_x, p3[1]])
        }
        CompassDir::North | CompassDir::South => {
            let mid_y = (p0[1] + p3[1]) * 0.5;
            ([p0[0], mid_y], [p3[0], mid_y])
        }
    }
}

fn format_wire_summary(wire: &SmartWire, bundle_len: usize) -> Option<String> {
    let base = match wire.payload {
        WirePayload::Signal {
            mode,
            amount,
            curve,
            ..
        } => {
            let pct = (amount * 100.0).round() as i32;
            let curve_lbl = match curve {
                WireCurve::Linear => "",
                WireCurve::Exp => " · Exp",
                WireCurve::SCurve => " · S",
            };
            format!("{mode:?} {pct:+}%{curve_lbl}")
        }
        WirePayload::Events(route) => {
            let key = if route.low_midi == route.high_midi {
                format!("M{}", route.low_midi)
            } else {
                format!("M{}-{}", route.low_midi, route.high_midi)
            };
            match route.choke_group {
                Some(cg) => format!("{key} · C{cg}"),
                None => key,
            }
        }
        WirePayload::Score(edge) => match edge.transition {
            ScoreTransition::Next => "Next".into(),
            ScoreTransition::VoltaPass { pass } => format!("Pass {pass}"),
            ScoreTransition::LoopBack { repeats } => format!("Loop ×{repeats}"),
        },
        WirePayload::Activate => "Activate".into(),
    };
    if bundle_len > 1 {
        Some(format!("{base} (+{})", bundle_len - 1))
    } else {
        Some(base)
    }
}
