//! Composition Graph: the Graph deck's second view (`v`).
//!
//! Where the Signal Graph follows sound from lanes to the master, this view follows music
//! from where it is written to where it is played. Columns run left to right: `SOURCES`,
//! one `STAGE` per level of visible transforms, `LANES`, and `INSTRUMENTS`. Named or shared
//! (`>= 2` pointers) nodes occupy first-class cards, while unnamed single-consumer nodes
//! collapse compactly inline inside their consumer while preserving both main and side wires.
use super::graph::connected_path;
use crate::{App, ChainSite};
use cadence_core::material::{
    ContextMode, Id, InstanceAt, Lane, Node, NodeBody, Project, Sheet, Sheets, TransformOp,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompositionTarget {
    Node(Id),
    Lane(Id),
    Instrument(Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompositionEdgeKind {
    /// What a transform passes through as its main input.
    Main,
    /// A side input: a harmony (including song/section harmony), a mask, a shape, an alternative.
    Side,
    /// A per-note control curve (`TransformOp::Control`).
    Control,
    /// A node placed on a lane, or launchable from it.
    Placed,
    /// An instrument that a lane plays.
    Sound,
}

/// One compact inline stage pill collapsed inside a `CompositionNode`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineChainPill {
    pub label: String,
    pub bypassed: bool,
}

#[derive(Clone, Debug)]
pub struct CompositionNode {
    pub target: CompositionTarget,
    pub name: String,
    pub badge: String,
    pub detail: String,
    /// Compact inline unnamed single-consumer steps collapsed into this consumer (source -> consumer).
    pub inline_chain: Vec<String>,
    /// Pre-flattened typed stage pills corresponding to `inline_chain`.
    pub inline_pills: Vec<InlineChainPill>,
    pub color_index: usize,
    /// True while the node is part of what is sounding at the playhead.
    pub sounding: bool,
    /// True for named material with 0 pointers or instruments on no lane.
    pub unused: bool,
    /// True for a bypassed `NodeBody::Apply` transform card.
    pub bypassed: bool,
    pub selected: bool,
    pub in_path: bool,
}

#[derive(Clone, Debug)]
pub struct CompositionColumn {
    pub title: String,
    pub nodes: Vec<CompositionNode>,
}

#[derive(Clone, Copy, Debug)]
pub struct CompositionEdge {
    pub from_col: usize,
    pub from_row: usize,
    pub to_col: usize,
    pub to_row: usize,
    pub kind: CompositionEdgeKind,
    pub highlighted: bool,
    pub color_index: usize,
}

#[derive(Clone, Debug)]
pub struct CompositionDeckView {
    pub columns: Vec<CompositionColumn>,
    pub edges: Vec<CompositionEdge>,
    pub selected_col: usize,
    pub selected_row: usize,
    pub selected_summary: String,
}

/// Pre-flatten `inline_chain` entries (`"A |> B (byp)"`) into typed stage pills so `cadence-gui`
/// never splits `" |> "` or parses `"(byp)"` suffixes.
pub fn build_inline_chain_pills(inline_chain: &[String]) -> Vec<InlineChainPill> {
    let mut pills = Vec::new();
    for entry in inline_chain {
        for step in entry.split(" |> ").map(str::trim).filter(|s| !s.is_empty()) {
            pills.push(InlineChainPill {
                label: step.to_owned(),
                bypassed: step.contains("(byp)"),
            });
        }
    }
    pills
}

/// First-class visibility rule: named nodes or shared nodes with `>= 2` pointers.
pub(super) fn is_visible_node(project: &Project, pointers: &HashMap<Id, usize>, id: Id) -> bool {
    project
        .node(id)
        .is_some_and(|node| node.is_named() || pointers.get(&id).copied().unwrap_or(0) >= 2)
}

/// Compact label for one unnamed single-consumer node collapsed inline.
fn inline_node_label(node: &Node) -> String {
    match &node.body {
        NodeBody::Apply { op, bypassed, .. } => {
            if *bypassed && op.can_bypass() {
                format!("{} (byp)", op.summary())
            } else {
                op.summary()
            }
        }
        NodeBody::Variation { changes, .. } => {
            if changes.is_empty() {
                "Variation".into()
            } else {
                format!("Variation ({} Δ)", changes.len())
            }
        }
        _ => node.body.summary(),
    }
}

/// Result of resolving an input `start_id` through any unnamed single-consumer inline chain.
#[derive(Default)]
pub(super) struct InlineWalk {
    /// Nearest visible main-chain ancestor reached through inline `main`/`base` links.
    pub(super) main_visible: Option<Id>,
    /// Visible side/control inputs encountered on inline nodes along the chain: `(visible_id, is_control)`.
    pub(super) side_visible: Vec<(Id, bool)>,
    /// Compact labels for inline nodes along the main chain, ordered upstream -> downstream.
    pub(super) inline_steps: Vec<String>,
}

/// Collect every visible node reachable through an unnamed side subtree.
fn collect_visible_in_subtree(
    project: &Project,
    pointers: &HashMap<Id, usize>,
    id: Id,
    is_control: bool,
    seen: &mut HashSet<Id>,
    out: &mut Vec<(Id, bool)>,
) {
    if !seen.insert(id) {
        return;
    }
    if is_visible_node(project, pointers, id) {
        if !out.contains(&(id, is_control)) {
            out.push((id, is_control));
        }
        return;
    }
    let Some(node) = project.node(id) else {
        return;
    };
    match &node.body {
        NodeBody::Apply { op, main, side, .. } => {
            collect_visible_in_subtree(project, pointers, *main, is_control, seen, out);
            let child_ctrl = is_control || matches!(op, TransformOp::Control { .. });
            for &s in side {
                collect_visible_in_subtree(project, pointers, s, child_ctrl, seen, out);
            }
        }
        NodeBody::Variation { base, .. } => {
            collect_visible_in_subtree(project, pointers, *base, is_control, seen, out);
        }
        _ => {}
    }
}

pub(super) fn walk_inline_input(
    project: &Project,
    pointers: &HashMap<Id, usize>,
    start_id: Id,
) -> InlineWalk {
    let mut walk = InlineWalk::default();
    if is_visible_node(project, pointers, start_id) {
        walk.main_visible = Some(start_id);
        return walk;
    }

    let mut visited = HashSet::new();
    let mut reversed_steps: Vec<String> = Vec::new();
    let mut current = Some(start_id);
    while let Some(id) = current {
        if !visited.insert(id) {
            break;
        }
        if is_visible_node(project, pointers, id) {
            walk.main_visible = Some(id);
            break;
        }
        let Some(node) = project.node(id) else {
            break;
        };
        reversed_steps.push(inline_node_label(node));
        match &node.body {
            NodeBody::Apply { op, main, side, .. } => {
                let is_control = matches!(op, TransformOp::Control { .. });
                for &s in side {
                    let mut sub_seen = HashSet::new();
                    collect_visible_in_subtree(
                        project,
                        pointers,
                        s,
                        is_control,
                        &mut sub_seen,
                        &mut walk.side_visible,
                    );
                }
                current = Some(*main);
            }
            NodeBody::Variation { base, .. } => {
                current = Some(*base);
            }
            _ => {
                current = None;
            }
        }
    }
    reversed_steps.reverse();
    walk.inline_steps = reversed_steps;
    walk
}

/// All visible upstream node inputs of a visible node `id`, collapsing any intervening inline nodes.
pub(super) fn visible_upstream_inputs(
    project: &Project,
    pointers: &HashMap<Id, usize>,
    id: Id,
) -> (Vec<(Id, CompositionEdgeKind)>, Vec<String>) {
    let Some(node) = project.node(id) else {
        return (Vec::new(), Vec::new());
    };
    let mut inputs: Vec<(Id, CompositionEdgeKind)> = Vec::new();
    let mut inline_steps: Vec<String> = Vec::new();
    let mut push_input = |src: Id, kind: CompositionEdgeKind| {
        if src != id && !inputs.contains(&(src, kind)) {
            inputs.push((src, kind));
        }
    };
    match &node.body {
        NodeBody::Apply { op, main, side, .. } => {
            let main_walk = walk_inline_input(project, pointers, *main);
            if let Some(src) = main_walk.main_visible {
                push_input(src, CompositionEdgeKind::Main);
            }
            for (s, is_ctrl) in main_walk.side_visible {
                push_input(
                    s,
                    if is_ctrl {
                        CompositionEdgeKind::Control
                    } else {
                        CompositionEdgeKind::Side
                    },
                );
            }
            inline_steps.extend(main_walk.inline_steps);

            let is_ctrl = matches!(op, TransformOp::Control { .. });
            let side_kind = if is_ctrl {
                CompositionEdgeKind::Control
            } else {
                CompositionEdgeKind::Side
            };
            for &s in side {
                let side_walk = walk_inline_input(project, pointers, s);
                if let Some(src) = side_walk.main_visible {
                    push_input(src, side_kind);
                }
                for (nested, nested_ctrl) in side_walk.side_visible {
                    push_input(
                        nested,
                        if is_ctrl || nested_ctrl {
                            CompositionEdgeKind::Control
                        } else {
                            CompositionEdgeKind::Side
                        },
                    );
                }
            }
        }
        NodeBody::Variation { base, .. } => {
            let main_walk = walk_inline_input(project, pointers, *base);
            if let Some(src) = main_walk.main_visible {
                push_input(src, CompositionEdgeKind::Main);
            }
            for (s, is_ctrl) in main_walk.side_visible {
                push_input(
                    s,
                    if is_ctrl {
                        CompositionEdgeKind::Control
                    } else {
                        CompositionEdgeKind::Side
                    },
                );
            }
            inline_steps.extend(main_walk.inline_steps);
        }
        _ => {}
    }
    (inputs, inline_steps)
}

/// All distinct nodes a lane plays on the song (in time order across sheets), followed by any
/// other nodes placed on its sheets or launchable from it.
pub(super) fn lane_nodes(project: &Project, sheets: &Sheets<'_>, lane: &Lane) -> Vec<Id> {
    let mut nodes = Vec::new();
    let mut push = |id: Id| {
        if !nodes.contains(&id) {
            nodes.push(id);
        }
    };
    for played in sheets.lane(lane.id) {
        if let Some(placement) = played.as_play() {
            push(placement.node);
        }
    }
    for placement in &lane.placements {
        push(placement.node);
    }
    for item in project.sheet_items() {
        if item.lane() == lane.id {
            if let Some(placement) = item.as_play() {
                push(placement.node);
            }
        }
    }
    for entry in &lane.launch {
        push(entry.node);
    }
    nodes
}

/// Number of distinct audible placements (Song placements and Section/Instance `Play` items)
/// sounding on `lane_id` across the arrangement sheets.
fn lane_placed_count(sheets: &Sheets<'_>, lane_id: Id) -> usize {
    let mut seen = HashSet::new();
    for played in sheets.lane(lane_id) {
        let Some(placement) = played.as_play() else {
            continue;
        };
        let sheet_tag = match played.sheet {
            Sheet::Song => 0u8,
            Sheet::Section => 1,
            Sheet::Instance => 2,
        };
        seen.insert((sheet_tag, played.instance.map(|i| i.id), placement.id));
    }
    seen.len()
}

/// Stage depth of a visible node: 0 when it has no visible upstream inputs, otherwise one more
/// than its deepest visible upstream input so every cable runs left to right with no empty stages.
fn visible_stage(
    project: &Project,
    pointers: &HashMap<Id, usize>,
    id: Id,
    memo: &mut HashMap<Id, usize>,
    guard: &mut Vec<Id>,
) -> usize {
    if let Some(&known) = memo.get(&id) {
        return known;
    }
    if guard.contains(&id) {
        return 0;
    }
    guard.push(id);
    let (inputs, _) = visible_upstream_inputs(project, pointers, id);
    let depth = inputs
        .into_iter()
        .map(|(src, _)| visible_stage(project, pointers, src, memo, guard) + 1)
        .max()
        .unwrap_or(0);
    guard.pop();
    memo.insert(id, depth);
    depth
}

/// What is sounding on each lane at `step`: its live override, otherwise what plays on
/// the lane's sheets (`Instance > Section > Song`), along with its `ContextMode` and owning
/// section instance when the sounding block belongs to a section or instance sheet.
fn sounding_lanes(
    app: &App,
    sheets: &Sheets<'_>,
    step: u64,
) -> Vec<(Id, Id, Id, ContextMode, Option<InstanceAt>)> {
    let project = app.project();
    project
        .lanes
        .iter()
        .filter_map(|lane| {
            let (node, context, owner) = app
                .live
                .lane_state(lane.id)
                .map(|state| (state.entry.node, ContextMode::Follow, None))
                .or_else(|| {
                    let played = sheets.at(lane.id, step)?;
                    let placement = played.as_play()?;
                    Some((placement.node, placement.context, played.instance))
                })?;
            Some((lane.id, lane.instrument, node, context, owner))
        })
        .collect()
}

/// Collect the harmony curves (song, section, and/or instance) governing `lane` across all of its
/// audible degree-note placements (including uncaptured Song placements overlapping sections) and
/// launchable nodes.
fn lane_harmony_sources(project: &Project, sheets: &Sheets<'_>, lane: &Lane) -> Vec<Id> {
    let mut harmonies = Vec::new();
    let mut push = |id: Id| {
        if !harmonies.contains(&id) {
            harmonies.push(id);
        }
    };

    let mut any_audible_placement = false;
    for played in sheets.lane(lane.id) {
        let Some(placement) = played.as_play() else {
            continue;
        };
        any_audible_placement = true;
        if !(project.inheritance(placement.node).harmony
            && project.plays_degree_notes(placement.node))
        {
            continue;
        }
        let from = played.from;
        let until = played.until;
        if until <= from {
            continue;
        }
        match placement.context {
            ContextMode::Own if played.instance.is_some() => {
                let at = played.instance.unwrap();
                let conductor_harm = project
                    .instance(at.id)
                    .and_then(|i| i.conductor.harmony)
                    .or_else(|| {
                        project
                            .section(at.section)
                            .and_then(|s| s.conductor.harmony)
                    });
                if let Some(h) = conductor_harm.or(project.harmony) {
                    push(h);
                }
            }
            ContextMode::Instance(inst_id) if project.instance(inst_id).is_some() => {
                let inst = project.instance(inst_id).unwrap();
                let conductor_harm = inst.conductor.harmony.or_else(|| {
                    project
                        .section(inst.section)
                        .and_then(|s| s.conductor.harmony)
                });
                if let Some(h) = conductor_harm.or(project.harmony) {
                    push(h);
                }
            }
            _ => {
                // Follow by time (also applies to Song-sheet Own or dangling Instance anchor):
                // wire every overlapping section/instance harmony AND fall through to song harmony
                // if any step of `[from, until)` is not covered by a section/instance harmony.
                let mut covered_by_section_harmony = 0u32;
                for (inst, sec) in project.placed_sections() {
                    let inst_start = inst.start_step;
                    let inst_end = inst_start.saturating_add(sec.length_steps);
                    let ov_start = from.max(inst_start);
                    let ov_end = until.min(inst_end);
                    if ov_start >= ov_end {
                        continue;
                    }
                    if let Some(h) = inst.conductor.harmony.or(sec.conductor.harmony) {
                        push(h);
                        covered_by_section_harmony =
                            covered_by_section_harmony.saturating_add(ov_end - ov_start);
                    }
                }
                if covered_by_section_harmony < (until - from) {
                    if let Some(h) = project.harmony {
                        push(h);
                    }
                }
            }
        }
    }

    // Launchable degree-note nodes on lanes with no placements (or when song harmony is exposed
    // on parts of the timeline) can inherit song harmony when launched live.
    if let Some(song_harm) = project.harmony {
        if !any_audible_placement
            && lane.launch.iter().any(|entry| {
                project.inheritance(entry.node).harmony && project.plays_degree_notes(entry.node)
            })
        {
            let song_steps = project.arrangement_steps() as u32;
            let section_harm_steps: u32 = project
                .placed_sections()
                .filter(|(inst, sec)| inst.conductor.harmony.or(sec.conductor.harmony).is_some())
                .map(|(inst, sec)| {
                    let end = inst.start_step.saturating_add(sec.length_steps);
                    end.min(song_steps).saturating_sub(inst.start_step)
                })
                .sum();
            if section_harm_steps < song_steps {
                push(song_harm);
            }
        }
    }

    harmonies
}

impl App {
    /// The Composition Graph's columns: visible sources (`SOURCES`), one column per stage of
    /// visible transforms (`STAGE 1..N`), `LANES`, and `INSTRUMENTS`. Rows follow lane order;
    /// what no lane reaches comes last.
    pub(crate) fn composition_columns(&self) -> Vec<Vec<CompositionTarget>> {
        let sheets = self.project().sheets();
        let pointers = self.project().pointer_counts();
        self.composition_columns_with(&sheets, &pointers)
    }

    fn composition_columns_with(
        &self,
        sheets: &Sheets<'_>,
        pointers: &HashMap<Id, usize>,
    ) -> Vec<Vec<CompositionTarget>> {
        let project = self.project();
        let visible_ids: Vec<Id> = project
            .nodes
            .iter()
            .filter(|n| is_visible_node(project, pointers, n.id))
            .map(|n| n.id)
            .collect();

        let mut memo = HashMap::new();
        let stages = visible_ids
            .iter()
            .map(|&id| visible_stage(project, pointers, id, &mut memo, &mut Vec::new()))
            .max()
            .unwrap_or(0);
        let mut node_cols: Vec<Vec<CompositionTarget>> = vec![Vec::new(); stages + 1];
        let mut seen = HashSet::new();

        // Depth-first from each visible node, main input first, so a lane's chain lines up.
        fn visit_visible(
            project: &Project,
            pointers: &HashMap<Id, usize>,
            id: Id,
            memo: &HashMap<Id, usize>,
            seen: &mut HashSet<Id>,
            out: &mut [Vec<CompositionTarget>],
        ) {
            if !is_visible_node(project, pointers, id) || !seen.insert(id) {
                return;
            }
            out[memo.get(&id).copied().unwrap_or(0)].push(CompositionTarget::Node(id));
            let (inputs, _) = visible_upstream_inputs(project, pointers, id);
            for (src, _) in inputs {
                visit_visible(project, pointers, src, memo, seen, out);
            }
        }

        let mut instruments = Vec::new();
        for lane in &project.lanes {
            for node_id in lane_nodes(project, sheets, lane) {
                let walk = walk_inline_input(project, pointers, node_id);
                if let Some(src) = walk.main_visible {
                    visit_visible(project, pointers, src, &memo, &mut seen, &mut node_cols);
                }
                for (side_src, _) in walk.side_visible {
                    visit_visible(
                        project,
                        pointers,
                        side_src,
                        &memo,
                        &mut seen,
                        &mut node_cols,
                    );
                }
            }
            for harm in lane_harmony_sources(project, sheets, lane) {
                let walk = walk_inline_input(project, pointers, harm);
                if let Some(src) = walk.main_visible {
                    visit_visible(project, pointers, src, &memo, &mut seen, &mut node_cols);
                }
            }
            let inst_target = CompositionTarget::Instrument(lane.instrument);
            if project.instrument(lane.instrument).is_some() && !instruments.contains(&inst_target)
            {
                instruments.push(inst_target);
            }
        }
        for &id in &visible_ids {
            visit_visible(project, pointers, id, &memo, &mut seen, &mut node_cols);
        }
        for instrument in &project.instruments {
            let target = CompositionTarget::Instrument(instrument.id);
            if !instruments.contains(&target) {
                instruments.push(target);
            }
        }
        let lanes: Vec<CompositionTarget> = project
            .lanes
            .iter()
            .map(|lane| CompositionTarget::Lane(lane.id))
            .collect();

        let mut columns = node_cols;
        columns.extend([lanes, instruments]);
        columns
    }

    /// The node under the Composition Graph's cursor.
    pub(crate) fn selected_composition_target(&self) -> Option<CompositionTarget> {
        let columns = self.composition_columns();
        let col = self
            .view_state
            .composition_col
            .min(columns.len().saturating_sub(1));
        let rows = columns.get(col)?;
        if rows.is_empty() {
            return columns.iter().find_map(|column| column.first().copied());
        }
        Some(rows[self.view_state.composition_row.min(rows.len() - 1)])
    }

    /// Where a transform can be added above `node`, or the transform removed: the one
    /// placement, launch slot, or node that reads it as its main input. `Err` says why there
    /// is no single place.
    pub(crate) fn sole_reader_site(&self, node: Id) -> Result<ChainSite, String> {
        let project = self.project();
        let name = project
            .node(node)
            .map_or_else(|| format!("node {node}"), Node::display_name);
        let mut sites: Vec<ChainSite> = Vec::new();
        for lane in &project.lanes {
            for placement in &lane.placements {
                if placement.node == node {
                    sites.push(ChainSite::Placement(placement.id));
                }
            }
            for (slot, entry) in lane.launch.iter().enumerate() {
                if entry.node == node {
                    sites.push(ChainSite::Launch {
                        lane: lane.id,
                        slot,
                    });
                }
            }
        }
        for item in project.sheet_items() {
            if let Some(placement) = item.as_play() {
                if placement.node == node {
                    sites.push(ChainSite::Placement(placement.id));
                }
            }
        }
        for reader in &project.nodes {
            if reader.body.main_source() == Some(node) {
                sites.push(ChainSite::Node(reader.id));
            }
        }
        match sites.as_slice() {
            [site] => Ok(*site),
            [] if project.consumers(node).is_empty() => Err(format!("Nothing reads {name} yet")),
            [] => Err(format!(
                "{name} is only a side input; change it from the transform that reads it"
            )),
            many => Err(format!(
                "{} things read {name}; do this from the placement, launch slot, or node that should change",
                many.len()
            )),
        }
    }

    pub(super) fn resolve_composition_follow_cell(
        &self,
        raw_columns: &[Vec<CompositionTarget>],
    ) -> Option<(usize, usize)> {
        let find_target = |needle: CompositionTarget| -> Option<(usize, usize)> {
            raw_columns
                .iter()
                .enumerate()
                .find_map(|(c, col)| col.iter().position(|&t| t == needle).map(|r| (c, r)))
        };
        let focused_kind = self.layout.focused().map(|d| d.kind);
        let primary = match focused_kind {
            Some(crate::layout::DeckKind::Pattern) => self
                .selected_node
                .and_then(|id| find_target(CompositionTarget::Node(id))),
            Some(crate::layout::DeckKind::Instrument) => self
                .selected_instrument
                .and_then(|id| find_target(CompositionTarget::Instrument(id))),
            Some(crate::layout::DeckKind::Arrange) => self
                .selected_lane
                .and_then(|id| find_target(CompositionTarget::Lane(id))),
            _ => None,
        };
        primary
            .or_else(|| {
                self.selected_node
                    .and_then(|id| find_target(CompositionTarget::Node(id)))
            })
            .or_else(|| {
                self.selected_lane
                    .and_then(|id| find_target(CompositionTarget::Lane(id)))
            })
            .or_else(|| {
                self.selected_instrument
                    .and_then(|id| find_target(CompositionTarget::Instrument(id)))
            })
    }

    pub(super) fn build_composition_view(&self, follow_selection: bool) -> CompositionDeckView {
        let project = self.project();
        let sheets = project.sheets();
        let pointers = project.pointer_counts();
        let raw_columns = self.composition_columns_with(&sheets, &pointers);
        let stages = raw_columns.len().saturating_sub(3);
        let mut titles = vec!["SOURCES".to_string()];
        titles.extend((1..=stages).map(|n| format!("STAGE {n}")));
        titles.extend(["LANES".into(), "INSTRUMENTS".into()]);

        let (selected_col, selected_row) = if follow_selection {
            if let Some(cell) = self.resolve_composition_follow_cell(&raw_columns) {
                cell
            } else {
                let mut c = self
                    .view_state
                    .composition_col
                    .min(raw_columns.len().saturating_sub(1));
                if raw_columns[c].is_empty() {
                    c = raw_columns
                        .iter()
                        .position(|column| !column.is_empty())
                        .unwrap_or(0);
                }
                let r = self
                    .view_state
                    .composition_row
                    .min(raw_columns[c].len().saturating_sub(1));
                (c, r)
            }
        } else {
            let mut c = self
                .view_state
                .composition_col
                .min(raw_columns.len().saturating_sub(1));
            if raw_columns[c].is_empty() {
                c = raw_columns
                    .iter()
                    .position(|column| !column.is_empty())
                    .unwrap_or(0);
            }
            let r = self
                .view_state
                .composition_row
                .min(raw_columns[c].len().saturating_sub(1));
            (c, r)
        };
        let selected = raw_columns[selected_col].get(selected_row).copied();

        let position: HashMap<CompositionTarget, (usize, usize)> = raw_columns
            .iter()
            .enumerate()
            .flat_map(|(col, column)| {
                column
                    .iter()
                    .enumerate()
                    .map(move |(row, &target)| (target, (col, row)))
            })
            .collect();

        let mut raw_edges: Vec<(CompositionTarget, CompositionTarget, CompositionEdgeKind)> =
            Vec::new();
        let mut seen_edges: HashSet<(CompositionTarget, CompositionTarget, CompositionEdgeKind)> =
            HashSet::new();
        let mut push_edge =
            |from: CompositionTarget, to: CompositionTarget, kind: CompositionEdgeKind| {
                if seen_edges.insert((from, to, kind)) {
                    raw_edges.push((from, to, kind));
                }
            };

        let mut inline_chains: HashMap<CompositionTarget, Vec<String>> = HashMap::new();

        // Visible node -> visible node wires (collapsing any inline unnamed transforms between them).
        for node in &project.nodes {
            if !is_visible_node(project, &pointers, node.id) {
                continue;
            }
            let to = CompositionTarget::Node(node.id);
            let (inputs, inline_steps) = visible_upstream_inputs(project, &pointers, node.id);
            for (src, kind) in inputs {
                push_edge(CompositionTarget::Node(src), to, kind);
            }
            if !inline_steps.is_empty() {
                inline_chains.insert(to, inline_steps);
            }
        }

        // Visible nodes & harmony -> lanes -> instruments.
        for lane in &project.lanes {
            let to = CompositionTarget::Lane(lane.id);
            let mut lane_inline: Vec<String> = Vec::new();
            for node_id in lane_nodes(project, &sheets, lane) {
                let walk = walk_inline_input(project, &pointers, node_id);
                if let Some(src) = walk.main_visible {
                    push_edge(
                        CompositionTarget::Node(src),
                        to,
                        CompositionEdgeKind::Placed,
                    );
                }
                for (side_src, is_ctrl) in walk.side_visible {
                    push_edge(
                        CompositionTarget::Node(side_src),
                        to,
                        if is_ctrl {
                            CompositionEdgeKind::Control
                        } else {
                            CompositionEdgeKind::Side
                        },
                    );
                }
                if !walk.inline_steps.is_empty() {
                    let summary = walk.inline_steps.join(" |> ");
                    if !lane_inline.contains(&summary) {
                        lane_inline.push(summary);
                    }
                }
            }
            if !lane_inline.is_empty() {
                inline_chains.insert(to, lane_inline);
            }

            // Song, section, and instance harmonies reach every lane whose audible placements
            // inherit harmony (including uncaptured Song placements running under a section).
            for harm_id in lane_harmony_sources(project, &sheets, lane) {
                let walk = walk_inline_input(project, &pointers, harm_id);
                if let Some(src) = walk.main_visible {
                    push_edge(CompositionTarget::Node(src), to, CompositionEdgeKind::Side);
                }
                for (side_src, _) in walk.side_visible {
                    push_edge(
                        CompositionTarget::Node(side_src),
                        to,
                        CompositionEdgeKind::Side,
                    );
                }
            }

            if project.instrument(lane.instrument).is_some() {
                push_edge(
                    to,
                    CompositionTarget::Instrument(lane.instrument),
                    CompositionEdgeKind::Sound,
                );
            }
        }

        let colors = self.composition_colors(&sheets);
        let unreached = project.lanes.len();
        let color = |target: CompositionTarget| colors.get(&target).copied().unwrap_or(unreached);
        let pairs: Vec<_> = raw_edges.iter().map(|&(from, to, _)| (from, to)).collect();
        let path = selected.map_or_else(HashSet::new, |target| connected_path(target, &pairs));

        // What is sounding at the playhead, traced back through every active input (walking
        // through inline unnamed chains and respecting bypassed transforms and ContextMode).
        let mut sounding: HashSet<CompositionTarget> = HashSet::new();
        if self.live.playing {
            let heard = self.song_step_heard();
            for (lane_id, inst_id, node_id, context, owner) in sounding_lanes(self, &sheets, heard)
            {
                sounding.insert(CompositionTarget::Lane(lane_id));
                sounding.insert(CompositionTarget::Instrument(inst_id));

                let mut pending = vec![node_id];
                if project.inheritance(node_id).harmony && project.plays_degree_notes(node_id) {
                    let conductor_owner = project.conductor_owner(heard, context, owner);
                    if let Some((harmony, _)) = project.harmony_for(heard, conductor_owner) {
                        pending.push(harmony);
                    }
                }
                let mut seen_nodes = HashSet::new();
                while let Some(curr) = pending.pop() {
                    if !seen_nodes.insert(curr) {
                        continue;
                    }
                    sounding.insert(CompositionTarget::Node(curr));
                    if let Some(node) = project.node(curr) {
                        match &node.body {
                            NodeBody::Apply {
                                op,
                                bypassed,
                                main,
                                side,
                            } => {
                                pending.push(*main);
                                if !(*bypassed && op.can_bypass()) {
                                    pending.extend_from_slice(side);
                                }
                            }
                            NodeBody::Variation { base, .. } => pending.push(*base),
                            _ => {}
                        }
                    }
                }
            }
        }

        let edges = raw_edges
            .iter()
            .filter_map(|&(from, to, kind)| {
                let (&(from_col, from_row), &(to_col, to_row)) =
                    (position.get(&from)?, position.get(&to)?);
                Some(CompositionEdge {
                    from_col,
                    from_row,
                    to_col,
                    to_row,
                    kind,
                    highlighted: path.contains(&from) && path.contains(&to),
                    color_index: color(from),
                })
            })
            .collect();

        let columns = raw_columns
            .iter()
            .zip(titles)
            .enumerate()
            .map(|(col, (targets, title))| CompositionColumn {
                title,
                nodes: targets
                    .iter()
                    .enumerate()
                    .map(|(row, &target)| {
                        let inline = inline_chains.get(&target).cloned().unwrap_or_default();
                        let inline_pills = build_inline_chain_pills(&inline);
                        let (name, badge, detail, unused, bypassed) =
                            self.describe_composition_node(target, &pointers, &sheets);
                        CompositionNode {
                            target,
                            name,
                            badge,
                            detail,
                            inline_chain: inline,
                            inline_pills,
                            color_index: color(target),
                            sounding: sounding.contains(&target),
                            unused,
                            bypassed,
                            selected: col == selected_col && row == selected_row,
                            in_path: path.contains(&target),
                        }
                    })
                    .collect(),
            })
            .collect();

        CompositionDeckView {
            columns,
            edges,
            selected_col,
            selected_row,
            selected_summary: selected.map_or_else(String::new, |target| {
                let inline = inline_chains.get(&target).cloned().unwrap_or_default();
                self.composition_summary(target, &pointers, &sheets, &inline)
            }),
        }
    }

    /// The colour of every node: the lane it first appears on, walking lanes top to bottom
    /// and each lane's chains through all inputs (including inline nodes), so a lane's chain
    /// reads as one colour across the deck. What no lane reaches takes the colour after the last lane.
    fn composition_colors(&self, sheets: &Sheets<'_>) -> HashMap<CompositionTarget, usize> {
        let project = self.project();
        let mut colors = HashMap::new();
        for (index, lane) in project.lanes.iter().enumerate() {
            colors.insert(CompositionTarget::Lane(lane.id), index);
            colors
                .entry(CompositionTarget::Instrument(lane.instrument))
                .or_insert(index);
            let mut pending = lane_nodes(project, sheets, lane);
            let mut visited = HashSet::new();
            while let Some(node_id) = pending.pop() {
                if !visited.insert(node_id) {
                    continue;
                }
                colors
                    .entry(CompositionTarget::Node(node_id))
                    .or_insert(index);
                if let Some(found) = project.node(node_id) {
                    pending.extend(found.body.sources());
                }
            }
        }
        colors
    }

    /// A node's name, badge, detail line, unused state, and bypassed flag.
    fn describe_composition_node(
        &self,
        target: CompositionTarget,
        pointers: &HashMap<Id, usize>,
        sheets: &Sheets<'_>,
    ) -> (String, String, String, bool, bool) {
        let project = self.project();
        match target {
            CompositionTarget::Node(id) => {
                let Some(node) = project.node(id) else {
                    return (
                        format!("Node {id}"),
                        String::new(),
                        String::new(),
                        true,
                        false,
                    );
                };
                let ptrs = pointers.get(&id).copied().unwrap_or(0);
                let bypassed = matches!(
                    &node.body,
                    NodeBody::Apply {
                        op,
                        bypassed: true,
                        ..
                    } if op.can_bypass()
                );
                let mut badge = node.body.label().to_uppercase();
                if bypassed {
                    badge.push_str(" · BYP");
                }
                let detail = node_detail(self, node, ptrs, bypassed);
                (node.display_name(), badge, detail, ptrs == 0, bypassed)
            }
            CompositionTarget::Lane(id) => {
                let Some(lane) = project.lane(id) else {
                    return (
                        format!("Lane {id}"),
                        String::new(),
                        String::new(),
                        true,
                        false,
                    );
                };
                let live = self.live.lane_state(id).is_some();
                let badge = if self.flags().lane_muted(id) {
                    "MUTED"
                } else if live {
                    "LIVE"
                } else {
                    "LANE"
                };
                let placed = lane_placed_count(sheets, id);
                let detail = format!("{placed} placed · {} launch", lane.launch.len());
                (lane.name.clone(), badge.into(), detail, false, false)
            }
            CompositionTarget::Instrument(id) => {
                let Some(instrument) = project.instrument(id) else {
                    return (
                        format!("Instrument {id}"),
                        String::new(),
                        String::new(),
                        true,
                        false,
                    );
                };
                let lanes = project
                    .lanes
                    .iter()
                    .filter(|lane| lane.instrument == id)
                    .count();
                (
                    instrument.name.clone(),
                    if instrument.rack.is_kit() {
                        "KIT"
                    } else {
                        "RACK"
                    }
                    .into(),
                    match lanes {
                        0 => "no lane".into(),
                        1 => "1 lane".into(),
                        n => format!("{n} lanes"),
                    },
                    lanes == 0,
                    false,
                )
            }
        }
    }

    fn composition_summary(
        &self,
        target: CompositionTarget,
        pointers: &HashMap<Id, usize>,
        sheets: &Sheets<'_>,
        inline_chain: &[String],
    ) -> String {
        let project = self.project();
        let (name, _, detail, _, bypassed) =
            self.describe_composition_node(target, pointers, sheets);
        match target {
            CompositionTarget::Node(id) => project.node(id).map_or(name.clone(), |node| {
                let byp = if bypassed { " · bypassed" } else { "" };
                let inline = if inline_chain.is_empty() {
                    String::new()
                } else {
                    format!(" · via {}", inline_chain.join(" |> "))
                };
                format!(
                    "{name} · {} · {} steps{byp}{inline}",
                    node.body.summary(),
                    self.node_period(id)
                )
            }),
            CompositionTarget::Lane(_) => {
                if inline_chain.is_empty() {
                    format!("{name} · {detail}")
                } else {
                    format!("{name} · {detail} · {}", inline_chain.join(" · "))
                }
            }
            CompositionTarget::Instrument(_) => format!("{name} · {detail}"),
        }
    }
}

/// A visible node card's detail line: transform settings or source length, harmony roles,
/// bypassed indicator, and pointer count when != 1. Collapsed inline stages are exposed
/// separately via `CompositionNode.inline_chain`.
fn node_detail(app: &App, node: &Node, pointers: usize, bypassed: bool) -> String {
    let settings = node.body.summary();
    let label = node.body.label();
    let mut detail = match settings.strip_prefix(label).map(str::trim) {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => format!("{} steps", app.node_period(node.id)),
    };
    if bypassed {
        detail.push_str(" · bypassed");
    }
    let project = app.project();
    if project.harmony == Some(node.id) {
        detail.push_str(" · song harmony");
    }
    for section in &project.sections {
        if section.conductor.harmony == Some(node.id) {
            detail.push_str(&format!(" · {} harmony", section.name));
        }
    }
    for instance in &project.instances {
        if instance.conductor.harmony == Some(node.id) {
            let sec_name = project
                .section(instance.section)
                .map_or("instance", |s| s.name.as_str());
            detail.push_str(&format!(" · {sec_name}‡ harmony"));
        }
    }
    match pointers {
        0 => detail.push_str(" · unused"),
        1 => {}
        n => detail.push_str(&format!(" · {n} pointers")),
    }
    detail
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;
    use cadence_core::material::{
        InstrumentInstance, Item, Launchable, PhaseMode, Placement, Section, SectionInstance,
        ValuePoint, ValueUnit,
    };
    use cadence_core::mixer::{Channel, ChannelKind};
    use cadence_core::music::NoteEvent;
    use cadence_core::params::ValueMode;
    use cadence_core::rack::RackPatch;

    fn degree_events(degrees: &[Option<i16>]) -> Vec<NoteEvent> {
        degrees
            .iter()
            .enumerate()
            .filter_map(|(step, deg)| deg.map(|d| NoteEvent::degree(step as u32, d)))
            .collect()
    }

    fn midi_events(notes: &[Option<u8>]) -> Vec<NoteEvent> {
        notes
            .iter()
            .enumerate()
            .filter_map(|(step, midi)| midi.map(|m| NoteEvent::midi(step as u32, m)))
            .collect()
    }

    fn side_targets_from<'a>(
        view: &'a CompositionDeckView,
        source_name: &str,
    ) -> Vec<&'a CompositionNode> {
        let (from_col, from_row) = view
            .columns
            .iter()
            .enumerate()
            .find_map(|(col, column)| {
                column
                    .nodes
                    .iter()
                    .position(|n| n.name == source_name)
                    .map(|row| (col, row))
            })
            .unwrap_or_else(|| panic!("missing node '{source_name}'"));
        view.edges
            .iter()
            .filter(|e| {
                e.from_col == from_col
                    && e.from_row == from_row
                    && e.kind == CompositionEdgeKind::Side
            })
            .map(|e| &view.columns[e.to_col].nodes[e.to_row])
            .collect()
    }

    fn add_lane_with_inst(project: &mut Project, alloc: &mut impl FnMut() -> Id, name: &str) -> Id {
        let ch_id = alloc();
        project
            .mixer
            .channels
            .push(Channel::new(ch_id, ChannelKind::Audio, name));
        let inst_id = alloc();
        project.instruments.push(InstrumentInstance {
            id: inst_id,
            name: format!("{name} Inst"),
            rack: RackPatch::default_synth(),
            channel: ch_id,
        });
        let lane_id = alloc();
        project.lanes.push(Lane::new(lane_id, name, inst_id));
        lane_id
    }

    #[test]
    fn composition_graph_folds_inline_nodes_and_marks_bypassed_stages() {
        let mut project = Project::empty();
        project.bars = 8;
        let mut next_id = 1u64;
        let mut alloc = || {
            let id = next_id;
            next_id += 1;
            id
        };

        let lead_lane = add_lane_with_inst(&mut project, &mut alloc, "Lead");
        let bass_lane = add_lane_with_inst(&mut project, &mut alloc, "Bass");

        // Named source `Motif` -> unnamed 1-pointer `Transpose +5` -> unnamed 1-pointer `Control cutoff`
        // (with named side curve `Sweep`) -> placed on `Lead`.
        let motif_id = alloc();
        project.nodes.push(Node::named(
            motif_id,
            "Motif",
            NodeBody::Notes {
                length_steps: 4,
                events: degree_events(&[Some(1), None, Some(3), None]),
            },
        ));
        let sweep_id = alloc();
        project.nodes.push(Node::named(
            sweep_id,
            "Sweep",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.5,
                }],
            },
        ));
        let inline_shift_id = alloc();
        project.nodes.push(Node::new(
            inline_shift_id,
            NodeBody::Apply {
                op: TransformOp::Transpose { semitones: 5 },
                bypassed: false,
                main: motif_id,
                side: Vec::new(),
            },
        ));
        let inline_ctrl_id = alloc();
        project.nodes.push(Node::new(
            inline_ctrl_id,
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: inline_shift_id,
                side: vec![sweep_id],
            },
        ));
        project.lanes[0]
            .placements
            .push(Placement::new(alloc(), inline_ctrl_id, 0, 64));

        // Named bypassed transform `MutedShift` wrapping an unnamed inline `Velocity 80%` on `Bass`.
        let bass_src_id = alloc();
        project.nodes.push(Node::named(
            bass_src_id,
            "BassCell",
            NodeBody::Notes {
                length_steps: 4,
                events: degree_events(&[Some(1), None, None, None]),
            },
        ));
        let inline_vel_id = alloc();
        project.nodes.push(Node::new(
            inline_vel_id,
            NodeBody::Apply {
                op: TransformOp::Velocity { scale: 0.8 },
                bypassed: false,
                main: bass_src_id,
                side: Vec::new(),
            },
        ));
        let bypassed_id = alloc();
        project.nodes.push(Node::named(
            bypassed_id,
            "MutedShift",
            NodeBody::Apply {
                op: TransformOp::Transpose { semitones: -12 },
                bypassed: true,
                main: inline_vel_id,
                side: Vec::new(),
            },
        ));
        project.lanes[1]
            .placements
            .push(Placement::new(alloc(), bypassed_id, 0, 64));

        let app = App::new_in_memory(project, "comp-inline.json".into()).unwrap();
        let view = app.build_composition_view(false);

        let titles: Vec<&str> = view.columns.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, vec!["SOURCES", "STAGE 1", "LANES", "INSTRUMENTS"]);

        // Unnamed 1-pointer transforms must NOT appear as top-level graph cards.
        let all_targets: Vec<CompositionTarget> = view
            .columns
            .iter()
            .flat_map(|c| c.nodes.iter().map(|n| n.target))
            .collect();
        assert!(!all_targets.contains(&CompositionTarget::Node(inline_shift_id)));
        assert!(!all_targets.contains(&CompositionTarget::Node(inline_ctrl_id)));
        assert!(all_targets.contains(&CompositionTarget::Node(motif_id)));
        assert!(all_targets.contains(&CompositionTarget::Node(sweep_id)));

        // Lead lane surfaces its collapsed inline chain and receives BOTH Motif (Placed) and Sweep (Control).
        let lanes_col = view.columns.iter().find(|c| c.title == "LANES").unwrap();
        let lead_node = lanes_col
            .nodes
            .iter()
            .find(|n| n.target == CompositionTarget::Lane(lead_lane))
            .unwrap();
        assert!(
            lead_node
                .inline_chain
                .iter()
                .any(|s| s.contains("Transpose +5 st") && s.contains("Control cutoff")),
            "expected inline chain summary on Lead lane, got: {:?}",
            lead_node.inline_chain
        );
        assert_eq!(
            lead_node.detail, "1 placed · 0 launch",
            "lane card detail must not duplicate inline_chain stages"
        );
        let has_edge =
            |from: CompositionTarget, to: CompositionTarget, kind: CompositionEdgeKind| {
                view.edges.iter().any(|e| {
                    view.columns[e.from_col].nodes[e.from_row].target == from
                        && view.columns[e.to_col].nodes[e.to_row].target == to
                        && e.kind == kind
                })
            };
        assert!(has_edge(
            CompositionTarget::Node(motif_id),
            CompositionTarget::Lane(lead_lane),
            CompositionEdgeKind::Placed
        ));
        assert!(has_edge(
            CompositionTarget::Node(sweep_id),
            CompositionTarget::Lane(lead_lane),
            CompositionEdgeKind::Control
        ));

        // Bypassed named transform surfaces `bypassed = true` and bypass indicators in badge/detail.
        let stage1 = view.columns.iter().find(|c| c.title == "STAGE 1").unwrap();
        let byp_node = stage1
            .nodes
            .iter()
            .find(|n| n.target == CompositionTarget::Node(bypassed_id))
            .unwrap();
        assert!(byp_node.bypassed);
        assert!(byp_node.badge.contains("BYP"));
        assert!(byp_node.detail.contains("bypassed"));
        assert!(
            !byp_node.detail.contains(" · via "),
            "node card detail must not bake ' · via ...' when inline_chain holds stages: {}",
            byp_node.detail
        );
        assert!(
            byp_node
                .inline_chain
                .iter()
                .any(|s| s.contains("Velocity 80%")),
            "expected collapsed inline stage in inline_chain, got: {:?}",
            byp_node.inline_chain
        );
        assert!(has_edge(
            CompositionTarget::Node(bypassed_id),
            CompositionTarget::Lane(bass_lane),
            CompositionEdgeKind::Placed
        ));
    }

    #[test]
    fn composition_graph_wires_section_harmony_for_captured_and_uncaptured_song_placements() {
        let mut project = Project::empty();
        project.bars = 12;
        let mut next_id = 1u64;
        let mut alloc = || {
            let id = next_id;
            next_id += 1;
            id
        };

        let song_harm = alloc();
        project.nodes.push(Node::named(
            song_harm,
            "SongHarm",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 32,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.0,
                }],
            },
        ));
        project.harmony = Some(song_harm);

        let sec_harm = alloc();
        project.nodes.push(Node::named(
            sec_harm,
            "SecHarm",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 32,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 3.0,
                }],
            },
        ));

        let lead_lane = add_lane_with_inst(&mut project, &mut alloc, "Lead");
        let arp_lane = add_lane_with_inst(&mut project, &mut alloc, "Arp");
        let kick_lane = add_lane_with_inst(&mut project, &mut alloc, "Kick");
        let solo_lane = add_lane_with_inst(&mut project, &mut alloc, "Solo");

        let lead_a = alloc();
        project.nodes.push(Node::named(
            lead_a,
            "LeadA",
            NodeBody::Notes {
                length_steps: 4,
                events: degree_events(&[Some(1), None, Some(3), None]),
            },
        ));
        let lead_b = alloc();
        project.nodes.push(Node::named(
            lead_b,
            "LeadB",
            NodeBody::Notes {
                length_steps: 4,
                events: degree_events(&[Some(5), None, Some(7), None]),
            },
        ));
        let arp_motif = alloc();
        project.nodes.push(Node::named(
            arp_motif,
            "ArpMotif",
            NodeBody::Notes {
                length_steps: 4,
                events: degree_events(&[Some(1), Some(3), Some(5), Some(7)]),
            },
        ));
        let kick_motif = alloc();
        project.nodes.push(Node::named(
            kick_motif,
            "KickMotif",
            NodeBody::Notes {
                length_steps: 4,
                events: midi_events(&[Some(36), None, None, None]),
            },
        ));
        let own_harm_src = alloc();
        project.nodes.push(Node::named(
            own_harm_src,
            "OwnHarm",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 2.0,
                }],
            },
        ));
        let solo_notes = alloc();
        project.nodes.push(Node::named(
            solo_notes,
            "SoloNotes",
            NodeBody::Notes {
                length_steps: 4,
                events: degree_events(&[Some(1), Some(2), Some(3), Some(5)]),
            },
        ));
        let solo_follow = alloc();
        project.nodes.push(Node::named(
            solo_follow,
            "SoloFollow",
            NodeBody::Apply {
                op: TransformOp::Follow,
                bypassed: false,
                main: solo_notes,
                side: vec![own_harm_src],
            },
        ));

        // Lead has 1 Song placement (0..32) + 1 launchable.
        project.lanes[0]
            .placements
            .push(Placement::new(alloc(), lead_a, 0, 32));
        project.lanes[0].launch.push(Launchable::new(lead_a));

        // Arp has an UNCAPTURED Song placement (0..64) spanning into Chorus (32..64)!
        project.lanes[1]
            .placements
            .push(Placement::new(alloc(), arp_motif, 0, 64));

        // Kick has a Song placement (0..64) with fixed MIDI notes — never inherits harmony.
        project.lanes[2]
            .placements
            .push(Placement::new(alloc(), kick_motif, 0, 64));

        // Section `Chorus` (32 steps, conductor.harmony = SecHarm): plays LeadA, Kick, and SoloFollow.
        let chorus_id = alloc();
        let mut chorus = Section::new(chorus_id, "Chorus", 32);
        chorus.conductor.harmony = Some(sec_harm);
        chorus.items.push(Item::Play {
            lane: lead_lane,
            placement: Placement {
                id: alloc(),
                node: lead_a,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                context: ContextMode::Follow,
                voice: Default::default(),
                exceptions: Vec::new(),
            },
        });
        chorus.items.push(Item::Play {
            lane: kick_lane,
            placement: Placement {
                id: alloc(),
                node: kick_motif,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                context: ContextMode::Follow,
                voice: Default::default(),
                exceptions: Vec::new(),
            },
        });
        chorus.items.push(Item::Play {
            lane: solo_lane,
            placement: Placement {
                id: alloc(),
                node: solo_follow,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                context: ContextMode::Follow,
                voice: Default::default(),
                exceptions: Vec::new(),
            },
        });
        project.sections.push(chorus);

        // Two instances of Chorus: instance 1 @ step 32 (LeadA + uncaptured Arp), instance 2 @ step 64
        // (overrides Lead lane with LeadB).
        project
            .instances
            .push(SectionInstance::new(alloc(), chorus_id, 32));
        let mut chorus_inst_2 = SectionInstance::new(alloc(), chorus_id, 64);
        chorus_inst_2.overrides.push(Item::Play {
            lane: lead_lane,
            placement: Placement {
                id: alloc(),
                node: lead_b,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                context: ContextMode::Follow,
                voice: Default::default(),
                exceptions: Vec::new(),
            },
        });
        project.instances.push(chorus_inst_2);

        // Section `Break` @ step 96: silences Lead lane.
        let break_id = alloc();
        let mut brk = Section::new(break_id, "Break", 32);
        brk.items.push(Item::Silence {
            id: alloc(),
            lane: lead_lane,
            start_step: 0,
            length_steps: 32,
        });
        project.sections.push(brk);
        project
            .instances
            .push(SectionInstance::new(alloc(), break_id, 96));

        let mut app = App::new_in_memory(project, "comp-sheets.json".into()).unwrap();
        let view = app.build_composition_view(false);

        let lead_lane_node = view
            .columns
            .iter()
            .find(|c| c.title == "LANES")
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.target == CompositionTarget::Lane(lead_lane))
            .unwrap();
        assert_eq!(lead_lane_node.detail, "3 placed · 1 launch");

        // SecHarm connects via `Side` wires to BOTH captured `Lead` AND uncaptured Song-sheet `Arp`
        // running under Chorus, excluding fixed-MIDI `Kick` and Follow-overridden `Solo`!
        let sec_targets: Vec<&str> = side_targets_from(&view, "SecHarm")
            .into_iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(sec_targets, vec!["Lead", "Arp"]);
        let _ = arp_lane;

        // SongHarm reaches Lead (bars 1-2) and Arp (bars 1-2), excluding Kick and Solo.
        let song_targets: Vec<&str> = side_targets_from(&view, "SongHarm")
            .into_iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(song_targets, vec!["Lead", "Arp"]);

        // Verify live `sounding` highlighting across Song -> Chorus -> Override -> Silence.
        let is_sounding = |app: &App, target: CompositionTarget| -> bool {
            app.build_composition_view(false)
                .columns
                .iter()
                .flat_map(|c| &c.nodes)
                .find(|n| n.target == target)
                .unwrap()
                .sounding
        };

        app.apply(Action::Play { playing: true }).unwrap();
        // Step 0: Song placement (LeadA + SongHarm sounding; SecHarm & LeadB quiet).
        assert!(is_sounding(&app, CompositionTarget::Node(lead_a)));
        assert!(is_sounding(&app, CompositionTarget::Node(song_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Node(sec_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Node(lead_b)));

        // Step 32 (`advance(33)` sets heard step = 32): Chorus instance 1 (LeadA + Arp + SecHarm).
        app.advance(33);
        assert_eq!(app.song_step_heard(), 32);
        assert!(is_sounding(&app, CompositionTarget::Node(lead_a)));
        assert!(is_sounding(&app, CompositionTarget::Node(arp_motif)));
        assert!(is_sounding(&app, CompositionTarget::Node(sec_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Node(song_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Node(lead_b)));

        // Step 64: Chorus instance 2 override (LeadB + SecHarm; LeadA quiet).
        app.advance(32);
        assert_eq!(app.song_step_heard(), 64);
        assert!(is_sounding(&app, CompositionTarget::Node(lead_b)));
        assert!(is_sounding(&app, CompositionTarget::Node(sec_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Node(lead_a)));

        // Step 96: Break (Item::Silence on Lead lane — Lead lane & nodes quiet).
        app.advance(32);
        assert_eq!(app.song_step_heard(), 96);
        assert!(!is_sounding(&app, CompositionTarget::Lane(lead_lane)));
        assert!(!is_sounding(&app, CompositionTarget::Node(lead_a)));
        assert!(!is_sounding(&app, CompositionTarget::Node(lead_b)));
    }
}
