//! Semantic Relationship / Patchbay Graph deck view.
//!
//! Organizes the live project signal web into 5 left-to-right columns (6 when macros exist):
//! `SOURCES` → `DERIVED` → `LANES` → `[MACROS]` → `VOICE RACKS` → `BUSES & MASTER`,
//! computing upstream + downstream signal path highlighting for the selected node
//! and mapping `Enter` directly to the corresponding Pattern, Lane, Sound Rack, or Effect deck.
use super::composition::{
    is_visible_node, lane_nodes, visible_upstream_inputs, walk_inline_input, CompositionEdgeKind,
};
use crate::{kind_label, App};
use cadence_core::material::{Id, NodeBody, Project};
use cadence_core::mixer::{EffectKind, RackRef, RackRole};
use cadence_core::params::ParamRef;
use cadence_core::runtime::AudioSnapshot;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphTarget {
    Node(Id),
    Lane(Id),
    Macro(u8),
    Rack(RackRef),
    Effect(Id),
}

impl From<GraphTarget> for cadence_core::params::EntityRef {
    fn from(target: GraphTarget) -> Self {
        match target {
            GraphTarget::Node(id) => Self::Node(id),
            GraphTarget::Lane(id) => Self::Lane(id),
            GraphTarget::Macro(index) => Self::Macro(index),
            GraphTarget::Rack(rack) => Self::Rack(rack),
            GraphTarget::Effect(id) => Self::Effect(id),
        }
    }
}

impl From<super::CompositionTarget> for GraphTarget {
    fn from(target: super::CompositionTarget) -> Self {
        use super::CompositionTarget;
        match target {
            CompositionTarget::Node(id) => Self::Node(id),
            CompositionTarget::Lane(id) => Self::Lane(id),
            CompositionTarget::Rack(id) => Self::Rack(RackRef::Rack(id)),
        }
    }
}

/// Interactive mutable cable touching a Signal Graph node (for edit / unlink operations).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum GraphCable {
    Send { source: Id, target: Id, amount: f32 },
    Modulation(Id),
    Duck(Id),
    FilterEnv { device: Id, node: Id },
    BusRoute { rack: Id, output: RackRef },
    MacroBinding { index: u8, binding: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphEdgeKind {
    /// Node algebra / source dependency (`Node -> Derived Node` or `Node -> Lane`).
    Pattern,
    /// Audio/musical flow (`Lane -> Voice Rack`, `Rack -> chain FX`).
    Signal,
    /// Bus routing / sends (`Rack -> Bus/Master` or `Rack -> Return`).
    Routing,
    /// Continuous or per-note modulation (`Values Node -> Node/Lane/Macro/Rack/Effect`).
    Modulation,
    /// Project Macro fan-out routing (`Macro -> Rack/Effect/Node/Lane`).
    Macro,
    /// Sidechain ducking (`Source Lane -> Target Rack`).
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

pub(crate) struct SignalGraphEdgeRecord {
    pub(crate) from: GraphTarget,
    pub(crate) to: GraphTarget,
    pub(crate) from_col: usize,
    pub(crate) from_row: usize,
    pub(crate) to_col: usize,
    pub(crate) to_row: usize,
    pub(crate) kind: GraphEdgeKind,
    pub(crate) color_index: usize,
}

pub(crate) struct SignalGraphTopology {
    pub(crate) cols: Vec<Vec<GraphTarget>>,
    pub(crate) raw_edges: Vec<(GraphTarget, GraphTarget, GraphEdgeKind)>,
    pub(crate) edges: Vec<SignalGraphEdgeRecord>,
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
    /// Linear unclamped 32-bit float peak for audio nodes (`Voice`/`Bus`/`Return`/`Master` Racks),
    /// or normalized `0.0..=1.0` activity ratio for non-audio nodes (`Lane`/`Macro`/`Effect`).
    pub activity: f32,
    /// Pre-normalized `[0.0, 1.0]` calibrated `-60..+6 dBFS` meter position for audio nodes.
    pub meter_norm: f32,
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
    pub viewport: crate::layout::GraphViewport,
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

/// Resolve the Signal Graph destination node for a unified `ParamRef`.
fn param_graph_target(project: &Project, address: ParamRef) -> Option<GraphTarget> {
    match address {
        ParamRef::Rack { rack, .. }
        | ParamRef::Zone { rack, .. }
        | ParamRef::Module { rack, .. }
        | ParamRef::Cable { rack, .. } => Some(GraphTarget::Rack(RackRef::Rack(rack))),
        ParamRef::Out { rack, .. }
        | ParamRef::Send { rack, .. }
        | ParamRef::RackMod { rack, .. }
        | ParamRef::RackModLink { rack, .. } => Some(GraphTarget::Rack(rack)),
        ParamRef::Effect { device, .. } => {
            project.device(device).map(|_| GraphTarget::Effect(device))
        }
        ParamRef::Macro { index } => project
            .macro_control(index)
            .map(|_| GraphTarget::Macro(index)),
        ParamRef::Node { node, .. } => project.node(node).map(|_| GraphTarget::Node(node)),
        ParamRef::Lane { lane, .. } => project.lane(lane).map(|_| GraphTarget::Lane(lane)),
        ParamRef::Placement { placement, .. } => project
            .any_placement(placement)
            .and_then(|(lane, _)| project.lane(lane).map(|_| GraphTarget::Lane(lane))),
        ParamRef::Song { .. } | ParamRef::Section { .. } => None,
    }
}

/// Check whether `target` touches the destination of `address` (including Return Racks on Send).
fn target_matches_param_dst(project: &Project, target: GraphTarget, address: ParamRef) -> bool {
    match (target, address) {
        (
            GraphTarget::Rack(RackRef::Rack(id)),
            ParamRef::Rack { rack, .. }
            | ParamRef::Zone { rack, .. }
            | ParamRef::Module { rack, .. }
            | ParamRef::Cable { rack, .. },
        ) => id == rack,
        (GraphTarget::Effect(id), ParamRef::Effect { device, .. }) => id == device,
        (
            GraphTarget::Rack(r),
            ParamRef::Out { rack, .. }
            | ParamRef::RackMod { rack, .. }
            | ParamRef::RackModLink { rack, .. },
        ) => r == rack,
        (
            GraphTarget::Rack(r),
            ParamRef::Send {
                rack,
                target: ret_id,
            },
        ) => r == rack || r == RackRef::Rack(ret_id),
        (GraphTarget::Macro(idx), ParamRef::Macro { index }) => idx == index,
        (GraphTarget::Node(id), ParamRef::Node { node, .. }) => id == node,
        (GraphTarget::Lane(id), ParamRef::Lane { lane, .. }) => id == lane,
        (GraphTarget::Lane(id), ParamRef::Placement { placement, .. }) => project
            .any_placement(placement)
            .is_some_and(|(lane, _)| lane == id),
        _ => false,
    }
}

impl GraphTarget {
    /// Return the ordered columns of `GraphTarget`s (5 columns normally, 6 with `MACROS` when configured).
    pub(crate) fn columns(project: &Project) -> Vec<Vec<Self>> {
        Self::columns_with(project, &project.pointer_counts())
    }

    fn columns_with(project: &Project, pointers: &HashMap<Id, usize>) -> Vec<Vec<Self>> {
        let mut sources = Vec::new();
        let mut derived = Vec::new();
        for node in &project.nodes {
            if !is_visible_node(project, pointers, node.id) {
                continue;
            }
            if node.body.main_source().is_none() {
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
        let mut voice_racks: Vec<GraphTarget> = Vec::new();
        let mut buses_master: Vec<GraphTarget> = Vec::new();
        for rack in &project.racks {
            let bucket = if rack.role() == RackRole::Voice {
                &mut voice_racks
            } else {
                &mut buses_master
            };
            bucket.push(GraphTarget::Rack(RackRef::Rack(rack.id)));
            for dev in &rack.chain {
                bucket.push(GraphTarget::Effect(dev.id));
            }
        }
        buses_master.push(GraphTarget::Rack(RackRef::Master));
        for dev in &project.master.chain {
            buses_master.push(GraphTarget::Effect(dev.id));
        }
        if project.macros.is_empty() {
            vec![sources, derived, lanes, voice_racks, buses_master]
        } else {
            let macros = project
                .macros
                .iter()
                .map(|m| GraphTarget::Macro(m.index))
                .collect();
            vec![sources, derived, lanes, macros, voice_racks, buses_master]
        }
    }
}

impl App {
    pub(crate) fn selected_graph_target(&self) -> Option<GraphTarget> {
        let cols = GraphTarget::columns(self.project());
        let (col, row) = self.workspace().graph().signal().resolve(&cols);
        cols.get(col)?.get(row).copied()
    }

    pub(crate) fn graph_target_label(&self, target: GraphTarget) -> String {
        let project = self.project();
        match target {
            GraphTarget::Node(id) => project.node_name(id),
            GraphTarget::Lane(id) => project
                .lane(id)
                .map_or_else(|| format!("Lane {id}"), |l| l.name.clone()),
            GraphTarget::Macro(index) => project.macro_control(index).map_or_else(
                || format!("M{}", usize::from(index) + 1),
                |m| format!("M{} {}", usize::from(index) + 1, m.name),
            ),
            GraphTarget::Rack(r) => self.rack_name(r).to_string(),
            GraphTarget::Effect(id) => project
                .device(id)
                .map_or_else(|| format!("FX {id}"), |(_, d)| d.name.clone()),
        }
    }

    /// Single source of truth for Signal Graph columns and indexed cables, shared by
    /// `build_graph_view` and `crate::pointer::GraphOp::SelectSignalCable`.
    pub(crate) fn collect_signal_graph_topology(&self) -> SignalGraphTopology {
        let project = self.project();
        let sheets = project.sheets();
        let pointers = project.pointer_counts();
        let raw_cols = GraphTarget::columns_with(project, &pointers);

        // Map every GraphTarget -> (col, row, color_index).
        let mut pos_map: HashMap<GraphTarget, (usize, usize, usize)> = HashMap::new();
        for (c, targets) in raw_cols.iter().enumerate() {
            for (r, &t) in targets.iter().enumerate() {
                let color_index = match t {
                    GraphTarget::Node(id) | GraphTarget::Lane(id) => id as usize,
                    GraphTarget::Macro(idx) => usize::from(idx),
                    GraphTarget::Rack(RackRef::Rack(id)) => id as usize,
                    GraphTarget::Rack(RackRef::Master) => 0,
                    GraphTarget::Effect(dev_id) => match project.device(dev_id) {
                        Some((RackRef::Rack(rid), _)) => rid as usize,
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

        // 2. Visible Node -> Lane -> Voice Rack.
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
                GraphTarget::Rack(RackRef::Rack(lane.rack)),
                GraphEdgeKind::Signal,
            );
        }

        // 3. Rack -> Chain Effects -> Output / Sends.
        let mut routed_sends: HashSet<(RackRef, Id)> = HashSet::new();
        for rack in &project.racks {
            let src_ref = RackRef::Rack(rack.id);
            let mut chain_tail = GraphTarget::Rack(src_ref);
            for dev in &rack.chain {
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
            let dst = GraphTarget::Rack(rack.out.output);
            push_edge(chain_tail, dst, GraphEdgeKind::Routing);
            for send in &rack.out.sends {
                if routed_sends.insert((src_ref, send.target)) {
                    push_edge(
                        chain_tail,
                        GraphTarget::Rack(RackRef::Rack(send.target)),
                        GraphEdgeKind::Routing,
                    );
                }
            }
        }
        let mut master_tail = GraphTarget::Rack(RackRef::Master);
        for dev in &project.master.chain {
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

        // 4. Modulations (`Values Node -> ParamRef target`).
        for m in &project.modulations {
            if let ParamRef::Send { rack, target } = m.target {
                if routed_sends.insert((rack, target)) {
                    let send_origin = match rack {
                        RackRef::Rack(rid) => project
                            .rack(rid)
                            .and_then(|r| r.chain.last())
                            .map_or(GraphTarget::Rack(rack), |d| GraphTarget::Effect(d.id)),
                        RackRef::Master => GraphTarget::Rack(rack),
                    };
                    push_edge(
                        send_origin,
                        GraphTarget::Rack(RackRef::Rack(target)),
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

        // 5. Macros (`Macro -> ParamRef target`).
        for mac in &project.macros {
            let src = GraphTarget::Macro(mac.index);
            for binding in &mac.bindings {
                if let Some(dst) = param_graph_target(project, binding.target) {
                    push_edge(src, dst, GraphEdgeKind::Macro);
                }
            }
        }

        // 6. Sidechain Ducks (`Source Lane -> Target Rack`).
        for d in &project.ducks {
            push_edge(
                GraphTarget::Lane(d.source_lane),
                GraphTarget::Rack(d.target),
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

    /// Seed both Signal Graph and Composition Graph cursors from the currently active global selection
    /// (so entering `Song Map` immediately illuminates the active signal/material chain).
    pub(crate) fn sync_graph_cursors_from_selection(&mut self, tile: crate::layout::TileId) {
        let signal = self.resolve_signal_follow_cell(&GraphTarget::columns(self.project()));
        let composition = self
            .resolve_composition_follow_cell(&super::CompositionTarget::columns(self.project()));
        self.workspace_mut()
            .seed_graph_cursors(tile, signal, composition);
    }

    /// Start the graph an unpinned tile shows from the cell it draws. Its other graph keeps
    /// the cursor it was left with.
    pub(crate) fn adopt_followed_graph_cell(&mut self, tile: crate::layout::TileId) {
        let project = self.project();
        let Some(deck) = self.layout().deck(tile) else {
            return;
        };
        let (signal, composition) = match deck.state.graph.mode() {
            crate::GraphMode::Signal => (
                self.resolve_signal_follow_cell(&GraphTarget::columns(project)),
                None,
            ),
            crate::GraphMode::Composition => (
                None,
                self.resolve_composition_follow_cell(&super::CompositionTarget::columns(project)),
            ),
        };
        self.workspace_mut()
            .seed_graph_cursors(tile, signal, composition);
    }

    fn resolve_signal_follow_cell(&self, raw_cols: &[Vec<GraphTarget>]) -> Option<(usize, usize)> {
        let find_target = |needle| crate::workspace::GraphPage::locate(raw_cols, needle);
        let focused_kind = self.layout().focused().map(|d| d.kind);
        let primary = match focused_kind {
            Some(crate::layout::DeckKind::Pattern) => self
                .selected_node()
                .and_then(|id| find_target(GraphTarget::Node(id))),
            Some(crate::layout::DeckKind::Rack | crate::layout::DeckKind::Mixer) => {
                find_target(GraphTarget::Rack(self.selected_rack()))
            }
            Some(crate::layout::DeckKind::Effect) => match self.detail() {
                crate::Detail::Effect(dev_id) => find_target(GraphTarget::Effect(dev_id)),
                _ => None,
            },
            Some(crate::layout::DeckKind::Macros) => {
                find_target(GraphTarget::Macro(self.macro_ui().slot()))
            }
            Some(crate::layout::DeckKind::Arrange) => self
                .selected_lane()
                .and_then(|id| find_target(GraphTarget::Lane(id))),
            _ => None,
        };
        primary
            .or_else(|| {
                self.selected_node()
                    .and_then(|id| find_target(GraphTarget::Node(id)))
            })
            .or_else(|| {
                self.selected_lane()
                    .and_then(|id| find_target(GraphTarget::Lane(id)))
            })
            .or_else(|| find_target(GraphTarget::Rack(self.selected_rack())))
    }

    pub(super) fn build_graph_view(
        &self,
        snapshot: &AudioSnapshot,
        follow_selection: bool,
        page: &crate::workspace::GraphPage,
    ) -> GraphDeckView {
        let project = self.project();
        let SignalGraphTopology {
            cols: raw_cols,
            raw_edges,
            edges: resolved_edges,
        } = self.collect_signal_graph_topology();
        let titles: Vec<&'static str> = if project.macros.is_empty() {
            vec![
                "SOURCES",
                "DERIVED",
                "LANES",
                "VOICE RACKS",
                "BUSES & MASTER",
            ]
        } else {
            vec![
                "SOURCES",
                "DERIVED",
                "LANES",
                "MACROS",
                "VOICE RACKS",
                "BUSES & MASTER",
            ]
        };

        // Resolve valid clamped selection (syncing live with global selection when unpinned in Follow mode).
        let (sel_col, sel_row) = follow_selection
            .then(|| self.resolve_signal_follow_cell(&raw_cols))
            .flatten()
            .unwrap_or_else(|| page.resolve(&raw_cols));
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
        let mut live_cache = super::live_params::LiveParamCache::for_snapshot(snapshot);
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
                        let name = project.node_name(id);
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
                        let active = self.session().performance().lane_state(id).is_some();
                        let badge = if muted {
                            "MUTED"
                        } else if active {
                            "LIVE"
                        } else {
                            "LANE"
                        }
                        .to_string();
                        let detail = lane
                            .and_then(|l| project.rack(l.rack))
                            .map_or_else(String::new, |r| r.name.clone());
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
                    GraphTarget::Rack(RackRef::Rack(id)) => {
                        let rack = project.rack(id);
                        let name = rack.map_or_else(|| format!("Rack {id}"), |r| r.name.clone());
                        let badge = match rack.map(|r| r.role()) {
                            Some(RackRole::Voice) => "RACK",
                            Some(RackRole::Bus) => "BUS",
                            Some(RackRole::Return) => "RETURN",
                            Some(RackRole::Master) => "MASTER",
                            None => "RACK",
                        }
                        .to_string();
                        let send_cnt = rack.map_or(0, |r| r.out.sends.len());
                        let base_gain = rack.map_or(1.0, |r| r.out.gain);
                        let (eff_gain, _, _) = self.evaluate_effective_rack_gain_at(
                            RackRef::Rack(id),
                            base_gain,
                            query_time,
                            &mut live_cache,
                        );
                        let gain_str = cadence_core::dsp::format_gain_db(eff_gain);
                        let detail = match rack.and_then(|r| r.voice_patch()) {
                            Some(patch) => {
                                let zones = patch.zones.len();
                                let mods: usize = patch.zones.iter().map(|z| z.modules.len()).sum();
                                if send_cnt > 0 {
                                    format!("{gain_str} · {zones}z/{mods}m · {send_cnt}s")
                                } else {
                                    format!("{gain_str} · {zones}z · {mods}m")
                                }
                            }
                            None if send_cnt > 0 => format!("{gain_str} · {send_cnt}s"),
                            None => gain_str,
                        };
                        let meter = snapshot.rack_meter(RackRef::Rack(id));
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
                        let mut wave_peak = 0.0_f32;
                        let mut non_finite = false;
                        for &s in snapshot.track_waveform(id) {
                            if s.is_finite() {
                                wave_peak = wave_peak.max(s.abs());
                            } else {
                                non_finite = true;
                            }
                        }
                        let peak = meter_peak.max(wave_peak);
                        let hot = meter.is_some_and(|m| m.hot) || peak > 1.0;
                        let clipped = meter.is_some_and(|m| m.clipped) || non_finite;
                        let muted = self.flags().rack_muted(RackRef::Rack(id));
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
                            muted,
                        )
                    }
                    GraphTarget::Rack(RackRef::Master) => {
                        let (eff_gain, _, _) = self.evaluate_effective_rack_gain_at(
                            RackRef::Master,
                            project.master.out.gain,
                            query_time,
                            &mut live_cache,
                        );
                        let detail = cadence_core::dsp::format_gain_db(eff_gain);
                        let meter = snapshot.rack_meter(RackRef::Master);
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
                            self.flags().rack_muted(RackRef::Master),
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
                            let owner_name = self.rack_name(owner);
                            let detail = if gr > 0.25 {
                                format!("{owner_name} · -{gr:.1} dB")
                            } else if dev.bypassed {
                                format!("{owner_name} · bypassed")
                            } else {
                                owner_name.to_string()
                            };
                            let cidx = match owner {
                                RackRef::Rack(rid) => rid as usize,
                                RackRef::Master => 0,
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
                                owner == RackRef::Master,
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
                    meter_norm: cadence_core::dsp::lin_to_meter_norm(activity),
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
            viewport: if follow_selection {
                page.viewport_following((sel_col, sel_row))
            } else {
                page.viewport_showing((sel_col, sel_row))
            },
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
        // 1. Return sends directly touching this Rack (outgoing sends, or incoming on a Return).
        let rack_focus = match target {
            GraphTarget::Rack(RackRef::Rack(rid)) => Some(rid),
            _ => None,
        };
        if let Some(rid) = rack_focus {
            if let Some(rack) = project.rack(rid) {
                for send in &rack.out.sends {
                    out.push((
                        GraphCable::Send {
                            source: rack.id,
                            target: send.target,
                            amount: send.amount,
                        },
                        format!(
                            "SEND {} → {}",
                            rack.name,
                            self.rack_name(RackRef::Rack(send.target))
                        ),
                        format!("{:.0}%", send.amount * 100.0),
                    ));
                }
                if rack.role() == RackRole::Return {
                    for src in &project.racks {
                        for send in &src.out.sends {
                            if send.target == rack.id {
                                out.push((
                                    GraphCable::Send {
                                        source: src.id,
                                        target: rack.id,
                                        amount: send.amount,
                                    },
                                    format!("SEND {} → {}", src.name, rack.name),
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
            let dst_hit = target_matches_param_dst(project, target, m.target);
            if src_hit || dst_hit {
                let node_name = project.node_name(m.node);
                out.push((
                    GraphCable::Modulation(m.id),
                    format!("MOD {}", m.name),
                    format!("from {node_name}"),
                ));
            }
        }
        // 3. Sidechain Ducks touching this Lane or Rack.
        for d in &project.ducks {
            let hit = match target {
                GraphTarget::Lane(lid) => d.source_lane == lid,
                GraphTarget::Rack(r) => d.target == r,
                _ => false,
            };
            if hit {
                let src_name = project.lane(d.source_lane).map_or("?", |l| l.name.as_str());
                let dst_name = self.rack_name(d.target);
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
            let node_name = project.node_name(node_id);
            out.push((
                GraphCable::FilterEnv {
                    device: dev_id,
                    node: node_id,
                },
                format!("FILTER ENV {dev_name}"),
                format!("from {node_name}"),
            ));
        };
        for rack in &project.racks {
            for dev in &rack.chain {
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
        for dev in &project.master.chain {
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
        // 5. Non-Master Bus output route (editable via bus picker / resettable to Master).
        if let GraphTarget::Rack(RackRef::Rack(rid)) = target {
            if let Some(rack) = project.rack(rid) {
                if rack.role().can_route_to_bus() && rack.out.output != RackRef::Master {
                    out.push((
                        GraphCable::BusRoute {
                            rack: rack.id,
                            output: rack.out.output,
                        },
                        format!("ROUTE {} → {}", rack.name, self.rack_name(rack.out.output)),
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
                let dst_hit = target_matches_param_dst(project, target, binding.target);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;
    use cadence_core::runtime::RackMeter;

    #[test]
    fn graph_nodes_format_gain_db_and_preserve_unclamped_float_headroom_and_flags() {
        let mut proj = Project::demo();
        let r0_idx = proj.racks.iter().position(|r| r.is_voice()).unwrap();
        let r0_id = proj.racks[r0_idx].id;
        proj.racks[r0_idx].out.gain = 0.0;
        proj.master.out.gain = 2.0; // +6.0 dB
        let r0_patch = proj.racks[r0_idx].voice_patch().unwrap();
        let r0_zones = r0_patch.zones.len();
        let r0_mods: usize = r0_patch.zones.iter().map(|z| z.modules.len()).sum();
        let duck_info = proj
            .ducks
            .first()
            .map(|d| (d.source_lane, d.target))
            .expect("demo duck");
        let app = App::new_in_memory(proj, "graph-unit.json".into()).unwrap();

        let mut snap = AudioSnapshot {
            peak: 1.5,
            track_count: 1,
            track_waveforms: vec![vec![0.2, 1.35, -0.5]],
            rack_meters: vec![
                RackMeter {
                    rack: RackRef::Rack(r0_id),
                    output_peak: [1.4, 0.9],
                    hot: true,
                    clipped: false,
                    ..RackMeter::default()
                },
                RackMeter {
                    rack: RackRef::Master,
                    output_peak: [1.5, 1.2],
                    hot: true,
                    clipped: true,
                    ..RackMeter::default()
                },
            ],
            ..AudioSnapshot::default()
        };
        snap.track_ids[0] = r0_id;

        let view = app.build_graph_view(&snap, false, app.workspace().graph().signal());
        let find_node = |target: GraphTarget| {
            view.columns
                .iter()
                .flat_map(|c| c.nodes.iter())
                .find(|n| n.target == target)
                .unwrap()
        };
        let rack_node = find_node(GraphTarget::Rack(RackRef::Rack(r0_id)));
        assert_eq!(rack_node.badge, "RACK");
        assert!(
            rack_node.detail.starts_with("-inf dB")
                && rack_node.detail.contains(&format!("{r0_zones}z"))
                && rack_node.detail.contains(&format!("{r0_mods}m")),
            "expected gain + Rack zone/module detail, got {:?}",
            rack_node.detail
        );
        assert!((rack_node.activity - 1.4).abs() < 1e-5);
        assert!(rack_node.hot);
        assert!(!rack_node.clipped);

        let master_node = find_node(GraphTarget::Rack(RackRef::Master));
        assert_eq!(master_node.detail, "+6.0 dB");
        assert!((master_node.activity - 1.5).abs() < 1e-5);
        assert!(master_node.hot);
        assert!(master_node.clipped);

        // Demo project's sidechain duck wires Source Lane -> Target Rack as Sidechain.
        let has_duck = view.edges.iter().any(|e| {
            view.columns[e.from_col].nodes[e.from_row].target == GraphTarget::Lane(duck_info.0)
                && view.columns[e.to_col].nodes[e.to_row].target == GraphTarget::Rack(duck_info.1)
                && e.kind == GraphEdgeKind::Sidechain
        });
        assert!(has_duck, "demo duck must wire source lane to target rack");
    }
}
