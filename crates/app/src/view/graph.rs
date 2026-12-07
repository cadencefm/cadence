//! Semantic Relationship / Patchbay Graph deck view (`gG`).
//!
//! Organizes the live project signal web into 5 left-to-right columns (6 when macros exist):
//! `SOURCES` → `DERIVED` → `LANES` → `[MACROS]` → `INSTRUMENTS` → `MIXER / FX`,
//! computing upstream + downstream signal path highlighting for the selected node
//! and mapping `Enter` directly to the corresponding Pattern, Lane, Instrument, or Mixer deck.
use super::composition::{
    is_visible_node, lane_nodes, visible_upstream_inputs, walk_inline_input, CompositionEdgeKind,
};
use crate::{kind_label, Action, App, Outcome};
use anyhow::Result;
use cadence_core::material::{Edit, Id, Node, NodeBody, Project};
use cadence_core::mixer::{ChannelKind, ChannelRef, EffectKind};
use cadence_core::params::ParamAddress;
use cadence_core::runtime::AudioSnapshot;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphTarget {
    Node(Id),
    Lane(Id),
    Macro(u8),
    Instrument(Id),
    Channel(ChannelRef),
    Effect(Id),
}

/// Interactive mutable cable touching a Signal Graph node (for edit / unlink operations).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum GraphCable {
    Send { source: Id, target: Id, amount: f32 },
    Modulation(Id),
    Duck(Id),
    FilterEnv { device: Id, node: Id },
    BusRoute { channel: Id, output: ChannelRef },
    MacroBinding { index: u8, binding: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphEdgeKind {
    /// Node algebra / source dependency (`Node -> Derived Node` or `Node -> Lane`).
    Pattern,
    /// Audio/musical flow (`Lane -> Instrument`, `Instrument -> Channel`, channel -> insert).
    Signal,
    /// Bus routing / sends (`Channel -> Group/Master` or `Channel -> Return`).
    Routing,
    /// Continuous or per-note modulation (`Values Node -> Node/Lane/Macro/Instrument/Channel/Effect`).
    Modulation,
    /// Project Macro fan-out routing (`Macro -> Instrument/Effect/Channel/Node/Lane`).
    Macro,
    /// Sidechain ducking (`Source Lane -> Target Channel`).
    Sidechain,
}

impl GraphEdgeKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pattern => "Pattern",
            Self::Signal => "Signal",
            Self::Routing => "Routing",
            Self::Modulation => "Modulation",
            Self::Macro => "Macro",
            Self::Sidechain => "Sidechain",
        }
    }
}

struct SignalGraphEdgeRecord {
    from: GraphTarget,
    to: GraphTarget,
    from_col: usize,
    from_row: usize,
    to_col: usize,
    to_row: usize,
    kind: GraphEdgeKind,
    color_index: usize,
}

struct SignalGraphTopology {
    cols: Vec<Vec<GraphTarget>>,
    raw_edges: Vec<(GraphTarget, GraphTarget, GraphEdgeKind)>,
    edges: Vec<SignalGraphEdgeRecord>,
}

#[derive(Clone, Debug)]
pub struct GraphNode {
    pub col: usize,
    pub row: usize,
    pub target: GraphTarget,
    pub name: String,
    pub badge: String,
    pub detail: String,
    pub color_index: usize,
    /// Linear unclamped 32-bit float peak for audio nodes (`Instrument`/`Channel`/`Master`),
    /// or normalized `0.0..=1.0` activity ratio for non-audio nodes (`Lane`/`Macro`/`Effect`).
    pub activity: f32,
    /// Informational 32-bit float headroom flag (`> 0 dBFS` on an internal bus or pre-limiter Master).
    pub hot: bool,
    /// True digital clipping flag (Master post-fader `> 1.0` or non-finite sample anywhere).
    pub clipped: bool,
    pub selected: bool,
    pub in_path: bool,
    pub is_master: bool,
    pub is_effect: bool,
    pub is_bypassed: bool,
}

#[derive(Clone, Debug)]
pub struct GraphColumn {
    pub title: &'static str,
    pub nodes: Vec<GraphNode>,
}

#[derive(Clone, Copy, Debug)]
pub struct GraphEdge {
    pub from_col: usize,
    pub from_row: usize,
    pub to_col: usize,
    pub to_row: usize,
    pub kind: GraphEdgeKind,
    pub highlighted: bool,
    pub color_index: usize,
}

#[derive(Clone, Debug)]
pub struct GraphDeckView {
    pub columns: Vec<GraphColumn>,
    pub edges: Vec<GraphEdge>,
    pub selected_col: usize,
    pub selected_row: usize,
    pub selected_summary: String,
    pub selected_cables: String,
}

/// Everything upstream of `selected` and everything downstream of it, with `selected`
/// itself, over directed `(from, to)` edges. The Graph deck lights this path.
pub(super) fn connected_path<T: Copy + Eq + std::hash::Hash>(
    selected: T,
    edges: &[(T, T)],
) -> HashSet<T> {
    let mut path = HashSet::from([selected]);
    let mut queue = VecDeque::from([selected]);
    while let Some(current) = queue.pop_front() {
        for &(from, to) in edges {
            if to == current && path.insert(from) {
                queue.push_back(from);
            }
        }
    }
    let mut queue = VecDeque::from([selected]);
    let mut seen_down = HashSet::from([selected]);
    while let Some(current) = queue.pop_front() {
        for &(from, to) in edges {
            if from == current && seen_down.insert(to) {
                path.insert(to);
                queue.push_back(to);
            }
        }
    }
    path
}

fn effect_tag(kind: &EffectKind) -> &'static str {
    kind.short_tag()
}

/// Resolve the Signal Graph destination node for a unified `ParamAddress`.
fn param_graph_target(project: &Project, address: ParamAddress) -> Option<GraphTarget> {
    match address {
        ParamAddress::Rack { instrument, .. }
        | ParamAddress::Zone { instrument, .. }
        | ParamAddress::Module { instrument, .. }
        | ParamAddress::Cable { instrument, .. } => Some(GraphTarget::Instrument(instrument)),
        ParamAddress::Channel { channel, .. } | ParamAddress::Send { channel, .. } => {
            Some(GraphTarget::Channel(channel))
        }
        ParamAddress::Effect { device, .. } => {
            project.device(device).map(|_| GraphTarget::Effect(device))
        }
        ParamAddress::Macro { index } => project
            .macro_control(index)
            .map(|_| GraphTarget::Macro(index)),
        ParamAddress::Node { node, .. } => project.node(node).map(|_| GraphTarget::Node(node)),
        ParamAddress::Lane { lane, .. } => project.lane(lane).map(|_| GraphTarget::Lane(lane)),
        ParamAddress::Song { .. } | ParamAddress::Section { .. } => None,
    }
}

/// Check whether `target` touches the destination of `address` (including Return buses on Send).
fn target_matches_param_dst(target: GraphTarget, address: ParamAddress) -> bool {
    match (target, address) {
        (
            GraphTarget::Instrument(id),
            ParamAddress::Rack { instrument, .. }
            | ParamAddress::Zone { instrument, .. }
            | ParamAddress::Module { instrument, .. }
            | ParamAddress::Cable { instrument, .. },
        ) => id == instrument,
        (GraphTarget::Effect(id), ParamAddress::Effect { device, .. }) => id == device,
        (GraphTarget::Channel(ch), ParamAddress::Channel { channel, .. }) => ch == channel,
        (
            GraphTarget::Channel(ch),
            ParamAddress::Send {
                channel,
                target: ret_id,
            },
        ) => ch == channel || ch == ChannelRef::Channel(ret_id),
        (GraphTarget::Macro(idx), ParamAddress::Macro { index }) => idx == index,
        (GraphTarget::Node(id), ParamAddress::Node { node, .. }) => id == node,
        (GraphTarget::Lane(id), ParamAddress::Lane { lane, .. }) => id == lane,
        _ => false,
    }
}

impl App {
    /// Return the ordered columns of `GraphTarget`s (5 columns normally, 6 with `MACROS` when configured).
    pub(crate) fn graph_target_columns(&self) -> Vec<Vec<GraphTarget>> {
        let project = self.project();
        let pointers = project.pointer_counts();
        let mut sources = Vec::new();
        let mut derived = Vec::new();
        for node in &project.nodes {
            if !is_visible_node(project, &pointers, node.id) {
                continue;
            }
            let (visible_inputs, _) = visible_upstream_inputs(project, &pointers, node.id);
            if visible_inputs.is_empty() && node.body.sources().is_empty() {
                sources.push(GraphTarget::Node(node.id));
            } else {
                derived.push(GraphTarget::Node(node.id));
            }
        }
        let lanes = project
            .lanes
            .iter()
            .map(|l| GraphTarget::Lane(l.id))
            .collect();
        let instruments = project
            .instruments
            .iter()
            .map(|i| GraphTarget::Instrument(i.id))
            .collect();
        let mut mixer: Vec<GraphTarget> = Vec::new();
        for ch in &project.mixer.channels {
            mixer.push(GraphTarget::Channel(ChannelRef::Channel(ch.id)));
            for dev in &ch.inserts {
                mixer.push(GraphTarget::Effect(dev.id));
            }
        }
        mixer.push(GraphTarget::Channel(ChannelRef::Master));
        for dev in &project.mixer.master.inserts {
            mixer.push(GraphTarget::Effect(dev.id));
        }
        if project.macros.is_empty() {
            vec![sources, derived, lanes, instruments, mixer]
        } else {
            let macros = project
                .macros
                .iter()
                .map(|m| GraphTarget::Macro(m.index))
                .collect();
            vec![sources, derived, lanes, macros, instruments, mixer]
        }
    }

    pub(crate) fn selected_graph_target(&self) -> Option<GraphTarget> {
        let cols = self.graph_target_columns();
        let col = self.view_state.graph_col.min(cols.len().saturating_sub(1));
        let list = &cols[col];
        if list.is_empty() {
            return cols.iter().find_map(|c| c.first().copied());
        }
        Some(list[self.view_state.graph_row.min(list.len() - 1)])
    }

    fn graph_target_label(&self, target: GraphTarget) -> String {
        let project = self.project();
        match target {
            GraphTarget::Node(id) => project
                .node(id)
                .map_or_else(|| format!("Node {id}"), Node::display_name),
            GraphTarget::Lane(id) => project
                .lane(id)
                .map_or_else(|| format!("Lane {id}"), |l| l.name.clone()),
            GraphTarget::Macro(index) => project.macro_control(index).map_or_else(
                || format!("M{}", usize::from(index) + 1),
                |m| format!("M{} {}", usize::from(index) + 1, m.name),
            ),
            GraphTarget::Instrument(id) => project
                .instrument(id)
                .map_or_else(|| format!("Inst {id}"), |i| i.name.clone()),
            GraphTarget::Channel(ch) => self.channel_name(ch).to_string(),
            GraphTarget::Effect(id) => project
                .device(id)
                .map_or_else(|| format!("FX {id}"), |(_, d)| d.name.clone()),
        }
    }

    /// Single source of truth for Signal Graph columns and indexed cables, shared by
    /// `build_graph_view` and `PointerOp::SelectSignalCable`.
    fn collect_signal_graph_topology(&self) -> SignalGraphTopology {
        let project = self.project();
        let sheets = project.sheets();
        let pointers = project.pointer_counts();
        let raw_cols = self.graph_target_columns();

        // Map every GraphTarget -> (col, row, color_index).
        let mut pos_map: HashMap<GraphTarget, (usize, usize, usize)> = HashMap::new();
        for (c, targets) in raw_cols.iter().enumerate() {
            for (r, &t) in targets.iter().enumerate() {
                let color_index = match t {
                    GraphTarget::Node(id) | GraphTarget::Lane(id) | GraphTarget::Instrument(id) => {
                        id as usize
                    }
                    GraphTarget::Macro(idx) => usize::from(idx),
                    GraphTarget::Channel(ChannelRef::Channel(id)) => id as usize,
                    GraphTarget::Channel(ChannelRef::Master) => 0,
                    GraphTarget::Effect(dev_id) => match project.device(dev_id) {
                        Some((ChannelRef::Channel(ch_id), _)) => ch_id as usize,
                        _ => 0,
                    },
                };
                pos_map.insert(t, (c, r, color_index));
            }
        }

        // Collect all directed edges (from -> to, kind), deduplicated cleanly.
        let mut raw_edges: Vec<(GraphTarget, GraphTarget, GraphEdgeKind)> = Vec::new();
        let mut seen_edges: HashSet<(GraphTarget, GraphTarget, GraphEdgeKind)> = HashSet::new();
        let mut push_edge = |from: GraphTarget, to: GraphTarget, kind: GraphEdgeKind| {
            if from != to && seen_edges.insert((from, to, kind)) {
                raw_edges.push((from, to, kind));
            }
        };

        // 1. Visible Node -> Visible Node (collapsing inline unnamed single-consumer chains).
        for node in &project.nodes {
            if !is_visible_node(project, &pointers, node.id) {
                continue;
            }
            let dst = GraphTarget::Node(node.id);
            let (inputs, _) = visible_upstream_inputs(project, &pointers, node.id);
            for (src_id, edge_kind) in inputs {
                let kind = if edge_kind == CompositionEdgeKind::Control {
                    GraphEdgeKind::Modulation
                } else {
                    GraphEdgeKind::Pattern
                };
                push_edge(GraphTarget::Node(src_id), dst, kind);
            }
        }

        // 2. Visible Node -> Lane -> Instrument.
        for lane in &project.lanes {
            let dst = GraphTarget::Lane(lane.id);
            for node_id in lane_nodes(project, &sheets, lane) {
                let walk = walk_inline_input(project, &pointers, node_id);
                if let Some(src_id) = walk.main_visible {
                    push_edge(GraphTarget::Node(src_id), dst, GraphEdgeKind::Pattern);
                }
                for (side_id, is_ctrl) in walk.side_visible {
                    let kind = if is_ctrl {
                        GraphEdgeKind::Modulation
                    } else {
                        GraphEdgeKind::Pattern
                    };
                    push_edge(GraphTarget::Node(side_id), dst, kind);
                }
            }
            push_edge(
                dst,
                GraphTarget::Instrument(lane.instrument),
                GraphEdgeKind::Signal,
            );
        }

        // 3. Instrument -> Channel -> Inserts -> Output / Sends.
        for inst in &project.instruments {
            push_edge(
                GraphTarget::Instrument(inst.id),
                GraphTarget::Channel(ChannelRef::Channel(inst.channel)),
                GraphEdgeKind::Signal,
            );
        }
        let mut routed_sends: HashSet<(ChannelRef, Id)> = HashSet::new();
        for ch in &project.mixer.channels {
            let src_ref = ChannelRef::Channel(ch.id);
            let mut chain_tail = GraphTarget::Channel(src_ref);
            for dev in &ch.inserts {
                let dev_node = GraphTarget::Effect(dev.id);
                push_edge(chain_tail, dev_node, GraphEdgeKind::Signal);
                if let EffectKind::Filter(fp) = dev.kind {
                    if let Some(node_id) = fp.env_node_id {
                        let walk = walk_inline_input(project, &pointers, node_id);
                        if let Some(vis) = walk.main_visible {
                            push_edge(GraphTarget::Node(vis), dev_node, GraphEdgeKind::Modulation);
                        }
                    }
                }
                chain_tail = dev_node;
            }
            let dst = GraphTarget::Channel(ch.output);
            push_edge(chain_tail, dst, GraphEdgeKind::Routing);
            for send in &ch.sends {
                if routed_sends.insert((src_ref, send.target)) {
                    push_edge(
                        chain_tail,
                        GraphTarget::Channel(ChannelRef::Channel(send.target)),
                        GraphEdgeKind::Routing,
                    );
                }
            }
        }
        let mut master_tail = GraphTarget::Channel(ChannelRef::Master);
        for dev in &project.mixer.master.inserts {
            let dev_node = GraphTarget::Effect(dev.id);
            push_edge(master_tail, dev_node, GraphEdgeKind::Signal);
            if let EffectKind::Filter(fp) = dev.kind {
                if let Some(node_id) = fp.env_node_id {
                    let walk = walk_inline_input(project, &pointers, node_id);
                    if let Some(vis) = walk.main_visible {
                        push_edge(GraphTarget::Node(vis), dev_node, GraphEdgeKind::Modulation);
                    }
                }
            }
            master_tail = dev_node;
        }

        // 4. Modulations (`Values Node -> ParamAddress target`).
        for m in &project.modulations {
            if let ParamAddress::Send { channel, target } = m.target {
                if routed_sends.insert((channel, target)) {
                    let send_origin = match channel {
                        ChannelRef::Channel(cid) => project
                            .channel(cid)
                            .and_then(|c| c.inserts.last())
                            .map_or(GraphTarget::Channel(channel), |d| GraphTarget::Effect(d.id)),
                        ChannelRef::Master => GraphTarget::Channel(channel),
                    };
                    push_edge(
                        send_origin,
                        GraphTarget::Channel(ChannelRef::Channel(target)),
                        GraphEdgeKind::Routing,
                    );
                }
            }
            let Some(dst) = param_graph_target(project, m.target) else {
                continue;
            };
            let walk = walk_inline_input(project, &pointers, m.node);
            if let Some(vis) = walk.main_visible {
                push_edge(GraphTarget::Node(vis), dst, GraphEdgeKind::Modulation);
            }
            for (side_vis, _) in walk.side_visible {
                push_edge(GraphTarget::Node(side_vis), dst, GraphEdgeKind::Modulation);
            }
        }

        // 5. Macros (`Macro -> ParamAddress target`).
        for mac in &project.macros {
            let src = GraphTarget::Macro(mac.index);
            for binding in &mac.bindings {
                if let Some(dst) = param_graph_target(project, binding.target) {
                    push_edge(src, dst, GraphEdgeKind::Macro);
                }
            }
        }

        // 6. Sidechain Ducks (`Source Lane -> Target Channel`).
        for d in &project.ducks {
            push_edge(
                GraphTarget::Lane(d.source_lane),
                GraphTarget::Channel(d.target),
                GraphEdgeKind::Sidechain,
            );
        }

        let mut resolved = Vec::with_capacity(raw_edges.len());
        for &(from, to, kind) in &raw_edges {
            let (Some(&(from_col, from_row, color_index)), Some(&(to_col, to_row, _))) =
                (pos_map.get(&from), pos_map.get(&to))
            else {
                continue;
            };
            resolved.push(SignalGraphEdgeRecord {
                from,
                to,
                from_col,
                from_row,
                to_col,
                to_row,
                kind,
                color_index,
            });
        }
        SignalGraphTopology {
            cols: raw_cols,
            raw_edges,
            edges: resolved,
        }
    }

    /// Focus the Signal Graph on the cable at `index` (matching `GraphDeckView::edges` order),
    /// lighting its connected signal path and updating status with its source → target summary.
    pub(crate) fn select_signal_graph_cable(&mut self, index: usize) {
        self.view_state.graph_mode = crate::GraphMode::Signal;
        let topology = self.collect_signal_graph_topology();
        let Some(edge) = topology.edges.get(index) else {
            return;
        };
        self.view_state.graph_col = edge.from_col;
        self.view_state.graph_row = edge.from_row;
        let from_name = self.graph_target_label(edge.from);
        let to_name = self.graph_target_label(edge.to);
        self.status = format!("{} cable · {from_name} → {to_name}", edge.kind.label());
    }

    pub(super) fn build_graph_view(&self, snapshot: &AudioSnapshot) -> GraphDeckView {
        let project = self.project();
        let SignalGraphTopology {
            cols: raw_cols,
            raw_edges,
            edges: resolved_edges,
        } = self.collect_signal_graph_topology();
        let titles: Vec<&'static str> = if project.macros.is_empty() {
            vec!["SOURCES", "DERIVED", "LANES", "INSTRUMENTS", "MIXER / FX"]
        } else {
            vec![
                "SOURCES",
                "DERIVED",
                "LANES",
                "MACROS",
                "INSTRUMENTS",
                "MIXER / FX",
            ]
        };

        // Resolve valid clamped selection.
        let mut sel_col = self
            .view_state
            .graph_col
            .min(raw_cols.len().saturating_sub(1));
        if raw_cols[sel_col].is_empty() {
            sel_col = raw_cols.iter().position(|c| !c.is_empty()).unwrap_or(0);
        }
        let sel_row = if raw_cols[sel_col].is_empty() {
            0
        } else {
            self.view_state.graph_row.min(raw_cols[sel_col].len() - 1)
        };
        let selected_target = raw_cols[sel_col].get(sel_row).copied();

        // The selected node's transitive upstream and downstream signal path.
        let path_nodes: HashSet<GraphTarget> = selected_target.map_or_else(HashSet::new, |sel| {
            let pairs: Vec<_> = raw_edges.iter().map(|&(a, b, _)| (a, b)).collect();
            connected_path(sel, &pairs)
        });

        // Build final edge structs.
        let edges: Vec<GraphEdge> = resolved_edges
            .into_iter()
            .map(|e| GraphEdge {
                from_col: e.from_col,
                from_row: e.from_row,
                to_col: e.to_col,
                to_row: e.to_row,
                kind: e.kind,
                highlighted: path_nodes.contains(&e.from) && path_nodes.contains(&e.to),
                color_index: e.color_index,
            })
            .collect();

        // Build columns with rich live metadata & meters.
        let query_time = self.live_query_time(snapshot);
        let mut columns = Vec::with_capacity(raw_cols.len());
        for (c, targets) in raw_cols.iter().enumerate() {
            let mut nodes = Vec::with_capacity(targets.len());
            for (r, &target) in targets.iter().enumerate() {
                let selected = c == sel_col && r == sel_row;
                let in_path = path_nodes.contains(&target);
                let (
                    name,
                    badge,
                    detail,
                    color_index,
                    activity,
                    hot,
                    clipped,
                    is_master,
                    is_effect,
                    is_bypassed,
                ) = match target {
                    GraphTarget::Node(id) => {
                        let node = project.node(id);
                        let name = node.map_or_else(|| format!("Node {id}"), Node::display_name);
                        let bypassed = node.is_some_and(|n| {
                            matches!(
                                &n.body,
                                NodeBody::Apply {
                                    op,
                                    bypassed: true,
                                    ..
                                } if op.can_bypass()
                            )
                        });
                        let mut badge = node.map_or("", |n| kind_label(&n.body)).to_string();
                        if bypassed {
                            badge.push_str(" · BYP");
                        }
                        let period = self.node_period(id);
                        let detail = if bypassed {
                            format!("{period} steps · bypassed")
                        } else {
                            format!("{period} steps")
                        };
                        (
                            name,
                            badge,
                            detail,
                            id as usize,
                            0.0,
                            false,
                            false,
                            false,
                            false,
                            bypassed,
                        )
                    }
                    GraphTarget::Lane(id) => {
                        let lane = project.lane(id);
                        let name = lane.map_or_else(|| format!("Lane {id}"), |x| x.name.clone());
                        let muted = self.flags().lane_muted(id);
                        let active = self.live.lane_state(id).is_some();
                        let badge = if muted {
                            "MUTED"
                        } else if active {
                            "LIVE"
                        } else {
                            "LANE"
                        }
                        .to_string();
                        let detail = lane
                            .and_then(|l| project.instrument(l.instrument))
                            .map_or_else(String::new, |inst| inst.name.clone());
                        (
                            name,
                            badge,
                            detail,
                            id as usize,
                            if active { 0.85 } else { 0.0 },
                            false,
                            false,
                            false,
                            false,
                            muted,
                        )
                    }
                    GraphTarget::Macro(index) => {
                        let mac = project.macro_control(index);
                        let name = mac.map_or_else(
                            || format!("Macro {}", usize::from(index) + 1),
                            |m| m.name.clone(),
                        );
                        let live = self.live_macro_modulation_at(index, query_time);
                        let eff = live
                            .as_ref()
                            .map_or_else(|| mac.map_or(0.0, |m| m.value), |driven| driven.value);
                        let badge = match &live {
                            Some(driven) if driven.live => {
                                format!("M{}·LIVE", usize::from(index) + 1)
                            }
                            Some(_) => format!("M{}·MOD", usize::from(index) + 1),
                            None => format!("M{}", usize::from(index) + 1),
                        };
                        let binds = mac.map_or(0, |m| m.bindings.len());
                        let detail = format!("{:.0}% · {binds}t", eff * 100.0);
                        (
                            name,
                            badge,
                            detail,
                            usize::from(index),
                            eff,
                            false,
                            false,
                            false,
                            false,
                            false,
                        )
                    }
                    GraphTarget::Instrument(id) => {
                        let inst = project.instrument(id);
                        let name = inst.map_or_else(|| format!("Inst {id}"), |x| x.name.clone());
                        let (badge, detail) = match inst.map(|i| &i.rack) {
                            Some(rack) => {
                                let zones = rack.zones.len();
                                let mods: usize = rack.zones.iter().map(|z| z.modules.len()).sum();
                                let detail = if zones > 1 && !rack.kit_name.is_empty() {
                                    format!("{} · {zones}z/{mods}m", rack.kit_name)
                                } else {
                                    format!("{zones}z · {mods}m")
                                };
                                ("RACK".into(), detail)
                            }
                            None => (String::new(), String::new()),
                        };
                        let mut peak = 0.0_f32;
                        let mut non_finite = false;
                        for &s in snapshot.track_waveform(id) {
                            if s.is_finite() {
                                peak = peak.max(s.abs());
                            } else {
                                non_finite = true;
                            }
                        }
                        let hot = peak > 1.0;
                        let clipped = non_finite;
                        (
                            name,
                            badge,
                            detail,
                            id as usize,
                            peak,
                            hot,
                            clipped,
                            false,
                            false,
                            false,
                        )
                    }
                    GraphTarget::Channel(ChannelRef::Channel(id)) => {
                        let ch = project.channel(id);
                        let name = ch.map_or_else(|| format!("Ch {id}"), |x| x.name.clone());
                        let badge = match ch.map(|x| x.kind) {
                            Some(ChannelKind::Audio) => "AUDIO",
                            Some(ChannelKind::Group) => "GROUP",
                            Some(ChannelKind::Return) => "RETURN",
                            None => "CH",
                        }
                        .to_string();
                        let send_cnt = ch.map_or(0, |x| x.sends.len());
                        let base_gain = ch.map_or(1.0, |x| x.strip.gain);
                        let (eff_gain, _, _) = self.evaluate_effective_channel_gain_at(
                            ChannelRef::Channel(id),
                            base_gain,
                            query_time,
                        );
                        let gain_str = cadence_core::dsp::format_gain_db(eff_gain);
                        let detail = if send_cnt > 0 {
                            format!("{gain_str} · {send_cnt}s")
                        } else {
                            gain_str
                        };
                        let meter = snapshot.channel_meter(ChannelRef::Channel(id));
                        let peak = meter.map_or(0.0, |m| {
                            let l = if m.output_peak[0].is_finite() {
                                m.output_peak[0].max(0.0)
                            } else {
                                0.0
                            };
                            let r = if m.output_peak[1].is_finite() {
                                m.output_peak[1].max(0.0)
                            } else {
                                0.0
                            };
                            l.max(r)
                        });
                        let hot = meter.is_some_and(|m| m.hot) || peak > 1.0;
                        let clipped = meter.is_some_and(|m| m.clipped);
                        (
                            name,
                            badge,
                            detail,
                            id as usize,
                            peak,
                            hot,
                            clipped,
                            false,
                            false,
                            false,
                        )
                    }
                    GraphTarget::Channel(ChannelRef::Master) => {
                        let (eff_gain, _, _) = self.evaluate_effective_channel_gain_at(
                            ChannelRef::Master,
                            project.mixer.master.strip.gain,
                            query_time,
                        );
                        let detail = cadence_core::dsp::format_gain_db(eff_gain);
                        let meter = snapshot.channel_meter(ChannelRef::Master);
                        let meter_peak = meter.map_or(0.0, |m| {
                            let l = if m.output_peak[0].is_finite() {
                                m.output_peak[0].max(0.0)
                            } else {
                                0.0
                            };
                            let r = if m.output_peak[1].is_finite() {
                                m.output_peak[1].max(0.0)
                            } else {
                                0.0
                            };
                            l.max(r)
                        });
                        let snap_peak = if snapshot.peak.is_finite() {
                            snapshot.peak.max(0.0)
                        } else {
                            0.0
                        };
                        let peak = meter_peak.max(snap_peak);
                        let hot = meter.is_some_and(|m| m.hot) || peak > 1.0;
                        let clipped = meter.is_some_and(|m| m.clipped)
                            || !snapshot.peak.is_finite()
                            || peak > 1.0;
                        (
                            "MASTER".into(),
                            "OUT".into(),
                            detail,
                            0,
                            peak,
                            hot,
                            clipped,
                            true,
                            false,
                            false,
                        )
                    }
                    GraphTarget::Effect(dev_id) => {
                        if let Some((owner, dev)) = project.device(dev_id) {
                            let tag = effect_tag(&dev.kind);
                            let badge = if dev.bypassed {
                                format!("FX·{tag} BYP")
                            } else {
                                format!("FX·{tag}")
                            };
                            let gr = snapshot.effect_gain_reduction_db(dev_id);
                            let owner_name = self.channel_name(owner);
                            let detail = if gr > 0.25 {
                                format!("{owner_name} · -{gr:.1} dB")
                            } else if dev.bypassed {
                                format!("{owner_name} · bypassed")
                            } else {
                                owner_name.to_string()
                            };
                            let cidx = match owner {
                                ChannelRef::Channel(cid) => cid as usize,
                                ChannelRef::Master => 0,
                            };
                            let act = (gr / 18.0).clamp(0.0, 1.0);
                            (
                                dev.name.clone(),
                                badge,
                                detail,
                                cidx,
                                act,
                                false,
                                false,
                                owner == ChannelRef::Master,
                                true,
                                dev.bypassed,
                            )
                        } else {
                            (
                                format!("FX {dev_id}"),
                                "FX".into(),
                                String::new(),
                                0,
                                0.0,
                                false,
                                false,
                                false,
                                true,
                                false,
                            )
                        }
                    }
                };
                nodes.push(GraphNode {
                    col: c,
                    row: r,
                    target,
                    name,
                    badge,
                    detail,
                    color_index,
                    activity,
                    hot,
                    clipped,
                    selected,
                    in_path,
                    is_master,
                    is_effect,
                    is_bypassed,
                });
            }
            columns.push(GraphColumn {
                title: titles[c],
                nodes,
            });
        }

        let selected_summary = columns
            .get(sel_col)
            .and_then(|c| c.nodes.get(sel_row))
            .map_or_else(
                || "Empty project graph".into(),
                |n| format!("{} [{}] · {}", n.name, n.badge, n.detail),
            );
        let selected_cables = selected_target.map_or_else(String::new, |sel| {
            let in_cnt = edges
                .iter()
                .filter(|e| e.to_col == sel_col && e.to_row == sel_row)
                .count();
            let out_cnt = edges
                .iter()
                .filter(|e| e.from_col == sel_col && e.from_row == sel_row)
                .count();
            let editable = self.graph_editable_cables(sel).len();
            let removable = self.graph_removable_cables(sel).len();
            if removable > 0 {
                format!("{in_cnt} IN · {out_cnt} OUT · {editable} EDIT · {removable} UNLINK")
            } else {
                format!("{in_cnt} IN · {out_cnt} OUT")
            }
        });

        GraphDeckView {
            columns,
            edges,
            selected_col: sel_col,
            selected_row: sel_row,
            selected_summary,
            selected_cables,
        }
    }

    pub(crate) fn graph_editable_cables(
        &self,
        target: GraphTarget,
    ) -> Vec<(GraphCable, String, String)> {
        let project = self.project();
        let mut out = Vec::new();
        // 1. Return sends directly touching this channel (outgoing sends, or incoming on a Return).
        let ch_focus = match target {
            GraphTarget::Channel(ChannelRef::Channel(cid)) => Some(cid),
            _ => None,
        };
        if let Some(cid) = ch_focus {
            if let Some(ch) = project.channel(cid) {
                for send in &ch.sends {
                    out.push((
                        GraphCable::Send {
                            source: ch.id,
                            target: send.target,
                            amount: send.amount,
                        },
                        format!(
                            "SEND {} → {}",
                            ch.name,
                            self.channel_name(ChannelRef::Channel(send.target))
                        ),
                        format!("{:.0}%", send.amount * 100.0),
                    ));
                }
                if ch.kind == ChannelKind::Return {
                    for src in &project.mixer.channels {
                        for send in &src.sends {
                            if send.target == ch.id {
                                out.push((
                                    GraphCable::Send {
                                        source: src.id,
                                        target: ch.id,
                                        amount: send.amount,
                                    },
                                    format!("SEND {} → {}", src.name, ch.name),
                                    format!("{:.0}%", send.amount * 100.0),
                                ));
                            }
                        }
                    }
                }
            }
        }
        // 2. Modulations touching this node (source node OR destination target).
        for m in &project.modulations {
            let src_hit = matches!(target, GraphTarget::Node(nid) if m.node == nid);
            let dst_hit = target_matches_param_dst(target, m.target);
            if src_hit || dst_hit {
                let node_name = project
                    .node(m.node)
                    .map_or_else(|| "?".into(), Node::display_name);
                out.push((
                    GraphCable::Modulation(m.id),
                    format!("MOD {}", m.name),
                    format!("from {node_name}"),
                ));
            }
        }
        // 3. Sidechain Ducks touching this Lane or Channel.
        for d in &project.ducks {
            let hit = match target {
                GraphTarget::Lane(lid) => d.source_lane == lid,
                GraphTarget::Channel(ch) => d.target == ch,
                _ => false,
            };
            if hit {
                let src_name = project.lane(d.source_lane).map_or("?", |l| l.name.as_str());
                let dst_name = self.channel_name(d.target);
                out.push((
                    GraphCable::Duck(d.id),
                    format!("DUCK {}", d.name),
                    format!("{src_name} → {dst_name} ({:.0}%)", d.depth * 100.0),
                ));
            }
        }
        // 4. Filter envelope trigger link (`FilterPatch.env_node_id`).
        let push_filter_env = |out: &mut Vec<(GraphCable, String, String)>,
                               dev_id: Id,
                               dev_name: &str,
                               node_id: Id| {
            let node_name = project
                .node(node_id)
                .map_or_else(|| "?".into(), Node::display_name);
            out.push((
                GraphCable::FilterEnv {
                    device: dev_id,
                    node: node_id,
                },
                format!("FILTER ENV {dev_name}"),
                format!("from {node_name}"),
            ));
        };
        for ch in &project.mixer.channels {
            for dev in &ch.inserts {
                if let EffectKind::Filter(fp) = dev.kind {
                    if let Some(node_id) = fp.env_node_id {
                        if matches!(target, GraphTarget::Effect(id) if id == dev.id)
                            || matches!(target, GraphTarget::Node(id) if id == node_id)
                        {
                            push_filter_env(&mut out, dev.id, &dev.name, node_id);
                        }
                    }
                }
            }
        }
        for dev in &project.mixer.master.inserts {
            if let EffectKind::Filter(fp) = dev.kind {
                if let Some(node_id) = fp.env_node_id {
                    if matches!(target, GraphTarget::Effect(id) if id == dev.id)
                        || matches!(target, GraphTarget::Node(id) if id == node_id)
                    {
                        push_filter_env(&mut out, dev.id, &dev.name, node_id);
                    }
                }
            }
        }
        // 5. Non-Master Group bus output route (editable via bus picker / resettable to Master).
        if let GraphTarget::Channel(ChannelRef::Channel(cid)) = target {
            if let Some(ch) = project.channel(cid) {
                if ch.kind != ChannelKind::Return && ch.output != ChannelRef::Master {
                    out.push((
                        GraphCable::BusRoute {
                            channel: ch.id,
                            output: ch.output,
                        },
                        format!("ROUTE {} → {}", ch.name, self.channel_name(ch.output)),
                        "output bus route".into(),
                    ));
                }
            }
        }
        // 6. Project Macro bindings touching this Macro node or destination node.
        let mut macros: Vec<_> = project.macros.iter().collect();
        macros.sort_by_key(|m| m.index);
        for mac in macros {
            for (b_idx, binding) in mac.bindings.iter().enumerate() {
                let macro_hit = matches!(target, GraphTarget::Macro(idx) if idx == mac.index);
                let dst_hit = target_matches_param_dst(target, binding.target);
                if macro_hit || dst_hit {
                    let (_, target_name) = self.format_macro_target(binding.target);
                    let arrow = if binding.is_inverted() { "↓" } else { "→" };
                    out.push((
                        GraphCable::MacroBinding {
                            index: mac.index,
                            binding: b_idx,
                        },
                        format!(
                            "MACRO M{} {} → {target_name}",
                            usize::from(mac.index) + 1,
                            mac.name
                        ),
                        format!(
                            "{:.0}% {arrow} {:.0}%",
                            binding.min * 100.0,
                            binding.max * 100.0
                        ),
                    ));
                }
            }
        }
        out
    }

    pub(crate) fn graph_removable_cables(
        &self,
        target: GraphTarget,
    ) -> Vec<(GraphCable, String, String)> {
        self.graph_editable_cables(target)
    }

    pub(crate) fn unlink_graph_cable(&mut self, cable: GraphCable) -> Result<Outcome> {
        match cable {
            GraphCable::Send { source, target, .. } => self.apply(Action::SetChannelSend {
                channel: source,
                target,
                amount: None,
            }),
            GraphCable::Modulation(id) => {
                let name = self
                    .project()
                    .modulations
                    .iter()
                    .find(|m| m.id == id)
                    .map_or_else(|| format!("#{id}"), |m| m.name.clone());
                self.commit(
                    vec![Edit::RemoveModulation { id }],
                    format!("Unlinked modulation '{name}' · u restores"),
                )
            }
            GraphCable::Duck(id) => {
                let name = self
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == id)
                    .map_or_else(|| format!("#{id}"), |d| d.name.clone());
                self.commit(
                    vec![Edit::RemoveDuck { id }],
                    format!("Unlinked duck '{name}' · u restores"),
                )
            }
            GraphCable::FilterEnv { device, .. } => {
                let edit = self.effect_edit(device, |d| {
                    if let EffectKind::Filter(fp) = &mut d.kind {
                        fp.env_node_id = None;
                    }
                    Ok(())
                })?;
                self.commit(
                    vec![edit],
                    "Unlinked filter envelope trigger node · u restores".into(),
                )
            }
            GraphCable::BusRoute { channel, .. } => self.apply(Action::SetChannelOutput {
                channel,
                output: ChannelRef::Master,
            }),
            GraphCable::MacroBinding { index, binding } => self.apply(Action::UnbindMacro {
                index,
                binding: Some(binding),
            }),
        }
    }

    pub(crate) fn unlink_all_graph_cables(&mut self, target: GraphTarget) -> Result<Outcome> {
        let cables = self.graph_removable_cables(target);
        if cables.is_empty() {
            self.status = "No removable cables attached to selected node".into();
            return Ok(Outcome::default());
        }
        if cables.len() == 1 {
            return self.unlink_graph_cable(cables[0].0);
        }
        let mut edits: Vec<Edit> = Vec::new();
        let mut mod_ids: HashSet<Id> = HashSet::new();
        let mut duck_ids: HashSet<Id> = HashSet::new();
        let mut send_removals: HashMap<Id, HashSet<Id>> = HashMap::new();
        let mut bus_resets: HashSet<Id> = HashSet::new();
        let mut filter_env_devs: HashSet<Id> = HashSet::new();
        let mut macro_binding_removals: HashMap<u8, Vec<usize>> = HashMap::new();

        for (cable, _, _) in &cables {
            match *cable {
                GraphCable::Modulation(id) => {
                    mod_ids.insert(id);
                }
                GraphCable::Duck(id) => {
                    duck_ids.insert(id);
                }
                GraphCable::Send { source, target, .. } => {
                    send_removals.entry(source).or_default().insert(target);
                    for m in &self.project().modulations {
                        if matches!(
                            m.target,
                            ParamAddress::Send {
                                channel: ChannelRef::Channel(ch),
                                target: ret,
                            } if ch == source && ret == target
                        ) {
                            mod_ids.insert(m.id);
                        }
                    }
                }
                GraphCable::BusRoute { channel, .. } => {
                    bus_resets.insert(channel);
                }
                GraphCable::FilterEnv { device, .. } => {
                    filter_env_devs.insert(device);
                }
                GraphCable::MacroBinding { index, binding } => {
                    macro_binding_removals
                        .entry(index)
                        .or_default()
                        .push(binding);
                }
            }
        }
        for id in mod_ids {
            edits.push(Edit::RemoveModulation { id });
        }
        for id in duck_ids {
            edits.push(Edit::RemoveDuck { id });
        }
        let mut touched_channels: HashSet<Id> = send_removals.keys().copied().collect();
        touched_channels.extend(bus_resets.iter().copied());
        for ch_id in touched_channels {
            if let Some(ch) = self.channel(ch_id) {
                let sends = send_removals.get(&ch_id).map(|targets| {
                    ch.sends
                        .iter()
                        .filter(|s| !targets.contains(&s.target))
                        .cloned()
                        .collect()
                });
                let output = bus_resets.contains(&ch_id).then_some(ChannelRef::Master);
                edits.push(Edit::UpdateChannelMeta {
                    id: ch_id,
                    name: None,
                    output,
                    sends,
                });
            }
        }
        for dev_id in filter_env_devs {
            edits.push(self.effect_edit(dev_id, |d| {
                if let EffectKind::Filter(fp) = &mut d.kind {
                    fp.env_node_id = None;
                }
                Ok(())
            })?);
        }
        for (index, mut bindings) in macro_binding_removals {
            if let Some(mut mac) = self.project().macro_control(index).cloned() {
                bindings.sort_unstable();
                bindings.dedup();
                for b_idx in bindings.into_iter().rev() {
                    if b_idx < mac.bindings.len() {
                        mac.bindings.remove(b_idx);
                    }
                }
                edits.push(Edit::PutMacro { macro_control: mac });
            }
        }
        let n = cables.len();
        self.commit(edits, format!("Unlinked {n} cables · u restores"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;
    use cadence_core::runtime::ChannelMeter;

    #[test]
    fn graph_nodes_format_gain_db_and_preserve_unclamped_float_headroom_and_flags() {
        let mut proj = Project::demo();
        let ch0_id = proj.mixer.channels[0].id;
        proj.mixer.channels[0].strip.gain = 0.0;
        proj.mixer.master.strip.gain = 2.0; // +6.0 dB
        let inst0_id = proj.instruments[0].id;
        let inst0_zones = proj.instruments[0].rack.zones.len();
        let inst0_mods: usize = proj.instruments[0]
            .rack
            .zones
            .iter()
            .map(|z| z.modules.len())
            .sum();
        let app = App::new_in_memory(proj, "graph-unit.json".into()).unwrap();

        let mut snap = AudioSnapshot {
            peak: 1.5,
            track_count: 1,
            track_waveforms: vec![vec![0.2, 1.35, -0.5]],
            channel_meters: vec![
                ChannelMeter {
                    channel: ChannelRef::Channel(ch0_id),
                    output_peak: [1.4, 0.9],
                    hot: true,
                    clipped: false,
                    ..ChannelMeter::default()
                },
                ChannelMeter {
                    channel: ChannelRef::Master,
                    output_peak: [1.5, 1.2],
                    hot: true,
                    clipped: true,
                    ..ChannelMeter::default()
                },
            ],
            ..AudioSnapshot::default()
        };
        snap.track_ids[0] = inst0_id;

        let view = app.build_graph_view(&snap);
        let find_node = |target: GraphTarget| {
            view.columns
                .iter()
                .flat_map(|c| c.nodes.iter())
                .find(|n| n.target == target)
                .unwrap()
        };
        let inst_node = find_node(GraphTarget::Instrument(inst0_id));
        assert_eq!(inst_node.badge, "RACK");
        assert!(
            inst_node.detail.contains(&format!("{inst0_zones}z"))
                && inst_node.detail.contains(&format!("{inst0_mods}m")),
            "expected Rack zone/module detail, got {:?}",
            inst_node.detail
        );
        assert!((inst_node.activity - 1.35).abs() < 1e-5);
        assert!(inst_node.hot);
        assert!(!inst_node.clipped);

        let ch_node = find_node(GraphTarget::Channel(ChannelRef::Channel(ch0_id)));
        assert!(
            ch_node.detail.starts_with("-inf dB"),
            "expected format_gain_db `-inf dB`, got {:?}",
            ch_node.detail
        );
        assert!((ch_node.activity - 1.4).abs() < 1e-5);
        assert!(ch_node.hot);
        assert!(!ch_node.clipped);

        let master_node = find_node(GraphTarget::Channel(ChannelRef::Master));
        assert_eq!(master_node.detail, "+6.0 dB");
        assert!((master_node.activity - 1.5).abs() < 1e-5);
        assert!(master_node.hot);
        assert!(master_node.clipped);

        // Demo project's Kick breath duck wires Lane 3 -> Channel 4 as Sidechain.
        let has_duck = view.edges.iter().any(|e| {
            view.columns[e.from_col].nodes[e.from_row].target == GraphTarget::Lane(3)
                && view.columns[e.to_col].nodes[e.to_row].target
                    == GraphTarget::Channel(ChannelRef::Channel(4))
                && e.kind == GraphEdgeKind::Sidechain
        });
        assert!(has_duck, "demo duck must wire Lane 3 -> Channel 4");
    }
}
