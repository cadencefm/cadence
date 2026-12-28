//! Bank focus, launch selection and scrolling. The launch grid and Material
//! list remain independently pannable while sharing the song's transport.
use super::{zoom::ListZoomChange, ListZoom, Workspace};
use crate::input::MaterialQuery;
use crate::layout::{DeckKind, TileId};
use crate::pointer::{BankPane, HoveredEntity};
use crate::view::BankCapacity;
use crate::{App, EditScope, EntityRef, Id, Launchable, Project, RackRef};
use cadence_core::material::Node;
use std::collections::HashMap;

/// Named and shared stages are addressable in the Bank. Other stages are inline.
pub(crate) fn is_bank_material(node: &Node, pointers: &HashMap<Id, usize>) -> bool {
    node.is_named() || pointers.get(&node.id).is_some_and(|&count| count >= 2)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Window {
    first: usize,
    panned: bool,
}

impl Window {
    fn pan(&mut self, delta: isize, total: usize, rows: Option<usize>, selected: Option<usize>) {
        if delta == 0 || total == 0 {
            return;
        }
        self.hold(total, rows, selected);
        let limit = total.saturating_sub(rows.unwrap_or(1));
        self.first = self.first.saturating_add_signed(delta).min(limit);
    }

    /// Stay where the list is drawn now, so the row under the pointer is still there afterwards.
    fn hold(&mut self, total: usize, rows: Option<usize>, selected: Option<usize>) {
        if let (false, Some(rows)) = (self.panned, rows) {
            self.first = crate::view::mixer_detail_scroll_window(selected, total, rows, self.first);
        }
        self.first = self.first.min(total.saturating_sub(rows.unwrap_or(1)));
        self.panned = true;
    }

    fn edge(&mut self, end: bool, count: usize, rows: Option<usize>) {
        self.first = if end {
            count.saturating_sub(rows.unwrap_or(1))
        } else {
            0
        };
        self.panned = false;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LaunchPosition {
    lane: usize,
    slot: usize,
}

/// A bounded selection and its current destinations are resolved together.
#[derive(Clone, Copy)]
pub(crate) struct BankSlot {
    pub(crate) lane: Id,
    pub(crate) rack: Id,
    pub(crate) entry: Option<Launchable>,
    pub(crate) lane_index: usize,
    pub(crate) slot_index: usize,
}

impl LaunchPosition {
    fn resolve(self, project: &Project) -> Option<BankSlot> {
        let lane = project.lanes.get(self.lane)?;
        let slot = self.slot.min(lane.launch.len().saturating_sub(1));
        Some(BankSlot {
            lane: lane.id,
            rack: lane.rack,
            entry: lane.launch.get(slot).copied(),
            lane_index: self.lane,
            slot_index: slot,
        })
    }

    fn bounded(self, project: &Project) -> Self {
        let lane = self.lane.min(project.lanes.len().saturating_sub(1));
        Self { lane, ..self }
            .resolve(project)
            .map_or_else(Self::default, BankSlot::position)
    }
}

impl BankSlot {
    fn position(self) -> LaunchPosition {
        LaunchPosition {
            lane: self.lane_index,
            slot: self.slot_index,
        }
    }
}

pub(crate) enum BankTarget {
    Slot { lane: usize, slot: usize },
    Click { lane: usize, slot: usize },
    Added { lane: Id, node: Id },
    Edge { end: bool },
    Current,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BankUiState {
    launch: LaunchPosition,
    /// Retain a chosen lane when song rows reorder. A fresh Bank has no explicit choice.
    launch_lane: Option<Id>,
    material_active: bool,
    material_node: Option<Id>,
    query: MaterialQuery,
    zoom: ListZoom,
    capacity: Option<BankCapacity>,
    sections: Window,
    lanes: Window,
    parts: Window,
    material: Window,
}

impl BankUiState {
    pub(super) fn new(material_node: Option<Id>) -> Self {
        Self {
            material_node,
            ..Self::default()
        }
    }

    pub fn zoom(&self) -> ListZoom {
        self.zoom
    }

    pub(crate) fn query(&self) -> &MaterialQuery {
        &self.query
    }

    pub(crate) fn selected_node(&self) -> Option<Id> {
        self.material_node
    }

    pub(crate) fn projected_slots(&self) -> usize {
        self.capacity.map_or(0, |c| c.slots)
    }

    pub fn lane_index(&self) -> usize {
        self.launch.lane
    }
    pub fn slot_index(&self) -> usize {
        self.launch.slot
    }
    pub fn section_scroll(&self) -> usize {
        self.sections.first
    }
    pub fn lane_scroll(&self) -> usize {
        self.lanes.first
    }
    pub fn part_scroll(&self) -> usize {
        self.parts.first
    }
    pub fn material_scroll(&self) -> usize {
        self.material.first
    }

    pub(crate) fn follows_sections(&self) -> bool {
        !self.sections.panned
    }
    pub(crate) fn follows_lanes(&self) -> bool {
        !self.lanes.panned
    }
    pub(crate) fn follows_parts(&self) -> bool {
        !self.parts.panned
    }
    pub(crate) fn follows_material(&self) -> bool {
        !self.material.panned
    }

    pub(super) fn current(&self, project: &Project) -> Option<BankSlot> {
        self.launch.resolve(project)
    }

    fn position(&mut self, project: &Project, target: BankTarget) -> Option<BankSlot> {
        let position = match target {
            BankTarget::Slot { lane, slot } | BankTarget::Click { lane, slot } => {
                LaunchPosition { lane, slot }
            }
            BankTarget::Edge { end } => LaunchPosition {
                lane: if end {
                    project.lanes.len().checked_sub(1)?
                } else {
                    0
                },
                slot: self.launch.slot,
            },
            BankTarget::Current => self.launch.bounded(project),
            BankTarget::Added { lane, node } => {
                let (index, lane) = project
                    .lanes
                    .iter()
                    .enumerate()
                    .find(|(_, l)| l.id == lane)?;
                let slot = lane.launch.iter().position(|e| e.node == node)?;
                LaunchPosition { lane: index, slot }
            }
        };
        let resolved = position.resolve(project)?;
        match target {
            BankTarget::Click { slot, .. } => {
                if slot != resolved.slot_index {
                    return None;
                }
                self.hold_lanes(project);
            }
            BankTarget::Slot { .. } => self.hold_lanes(project),
            BankTarget::Edge { end } => {
                self.lanes
                    .edge(end, project.lanes.len(), self.capacity.map(|c| c.lanes))
            }
            BankTarget::Current | BankTarget::Added { .. } => {}
        }
        self.set_position(resolved.position(), Some(resolved.lane));
        Some(resolved)
    }

    fn hold_lanes(&mut self, project: &Project) {
        self.material_active = false;
        let rows = self.capacity.map(|c| c.lanes);
        self.lanes
            .hold(project.lanes.len(), rows, Some(self.launch.lane));
    }

    fn set_position(&mut self, next: LaunchPosition, lane: Option<Id>) {
        if self.launch.slot != next.slot {
            self.parts.panned = false;
        }
        self.launch = next;
        self.launch_lane = lane;
    }

    fn repair(&mut self, project: &Project, node: Option<Id>) {
        let lane = self
            .launch_lane
            .and_then(|id| project.lanes.iter().position(|lane| lane.id == id))
            .unwrap_or(self.launch.lane);
        let next = LaunchPosition {
            lane,
            ..self.launch
        }
        .bounded(project);
        let chosen = self
            .launch_lane
            .and_then(|_| project.lanes.get(next.lane).map(|l| l.id));
        self.set_position(next, chosen);
        if self
            .material_node
            .is_none_or(|id| project.node(id).is_none())
        {
            self.material_node = node;
        }
    }

    pub(super) fn reset_for_document(&self, node: Option<Id>) -> Self {
        Self {
            capacity: self.capacity,
            ..Self::new(node)
        }
    }
}

impl App {
    pub fn bank_ui(&self) -> &BankUiState {
        self.workspace().bank()
    }
    pub fn bank_viewport_context(&self, tile: TileId) -> Option<crate::view::BankViewportContext> {
        let bank = &self
            .workspace()
            .lens_at(DeckKind::Bank, Some(tile))?
            .state
            .bank;
        let project = self.project();
        Some(crate::view::BankViewportContext {
            zoom: bank.zoom(),
            lanes: project.lanes.len(),
            slots: project
                .lanes
                .iter()
                .map(|l| l.launch.len())
                .max()
                .unwrap_or_default(),
            has_material: project.nodes.iter().any(Node::is_named) || {
                let pointers = project.pointer_counts();
                project
                    .nodes
                    .iter()
                    .any(|node| is_bank_material(node, &pointers))
            },
            section_scroll: (!bank.follows_sections()).then_some(bank.section_scroll()),
        })
    }

    pub fn set_bank_viewport(&mut self, tile: TileId, capacity: BankCapacity) {
        self.workspace_mut()
            .update_bank_viewport(Some(tile), capacity);
    }

    /// Pick the phrase in a Bank row and leave the list where it is.
    pub(crate) fn pick_bank_material(&mut self, index: usize) -> Option<Id> {
        let shown: Vec<Id> = self.visible_nodes().iter().map(|node| node.id).collect();
        let picked = *shown.get(index)?;
        let selected = self.selected_node();
        let row = shown.iter().position(|&id| Some(id) == selected);
        self.workspace_mut().hold_bank_material(shown.len(), row);
        Some(picked)
    }

    pub(crate) fn bank_slot(&self) -> Option<BankSlot> {
        self.bank_ui().current(self.project())
    }
    pub(crate) fn bank_target_is_material(&self) -> bool {
        self.workspace().bank_pane() == BankPane::Material
    }
    /// Whether the Bank's keys act on its launch grid, and not on a section or the Material list.
    pub(crate) fn bank_slot_addressed(&self) -> bool {
        !self.bank_target_is_material()
            && !matches!(self.addressed_object(), Some(EntityRef::Section(_)))
    }
}

impl Workspace {
    pub(super) fn bank(&self) -> &BankUiState {
        self.lens_at(DeckKind::Bank, None)
            .map_or(&self.fallback_bank, |d| &d.state.bank)
    }

    fn bank_mut(&mut self) -> &mut BankUiState {
        self.lens_id(DeckKind::Bank, None)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_bank, |d| &mut d.state.bank)
    }

    fn bank_at_mut(&mut self, tile: Option<TileId>) -> Option<&mut BankUiState> {
        match tile {
            Some(id) => self
                .layout
                .deck_mut(id)
                .filter(|deck| deck.kind == DeckKind::Bank)
                .map(|d| &mut d.state.bank),
            None => Some(self.bank_mut()),
        }
    }

    pub(super) fn follow_bank_material(&mut self, node: Option<Id>) {
        if self
            .layout
            .focused()
            .is_some_and(|d| d.kind == DeckKind::Bank)
        {
            self.bank_mut().material_node = node;
        } else {
            self.fallback_bank.material_node = node;
            self.layout.for_each_bank_mut(|bank, pinned| {
                if !pinned {
                    bank.material_node = node;
                }
            });
        }
    }

    pub(super) fn activate_bank(&mut self, project: &Project) {
        let bank = self.bank();
        let node = bank.material_node;
        if !bank.material_active && bank.launch_lane.is_some() {
            if let Some(slot) = bank.current(project) {
                self.select_lane(Some(slot.lane));
                self.select_rack(RackRef::Rack(slot.rack));
            }
        }
        self.select_node(node);
    }

    pub(crate) fn accept_material_query(&mut self, query: MaterialQuery) {
        let bank = self.bank_mut();
        if bank.query != query {
            bank.query = query;
            bank.material = Window::default();
        }
    }

    pub(crate) fn clear_material_query(&mut self) {
        if self.layout.find_kind(DeckKind::Bank).is_none() {
            self.accept_material_query(MaterialQuery::default());
        }
    }

    pub(super) fn repair_bank(&mut self, project: &Project) {
        let node = self.subject.node();
        self.fallback_bank.repair(project, node);
        self.layout
            .for_each_bank_mut(|bank, _| bank.repair(project, node));
    }

    pub(crate) fn focus_bank_slot(
        &mut self,
        project: &Project,
        target: BankTarget,
    ) -> Option<BankSlot> {
        let selected = self.bank_mut().position(project, target)?;
        self.select_lane(Some(selected.lane));
        self.select_rack(RackRef::Rack(selected.rack));
        if let Some(entry) = selected.entry {
            self.select_node(Some(entry.node));
            self.set_pattern_scope(EditScope::Definition);
        }
        Some(selected)
    }

    /// A document reorder names a surviving lane. Deletion keeps the nearest row.
    pub(crate) fn bank_lane_reordered(&mut self, project: &Project, lane: Id) {
        if let Some(index) = project.lanes.iter().position(|l| l.id == lane) {
            self.bank_lane_at(project, index);
        }
    }

    pub(crate) fn bank_lane_at(&mut self, project: &Project, index: usize) {
        let next = LaunchPosition {
            lane: index,
            slot: self.bank().launch.slot,
        }
        .bounded(project);
        let lane = project.lanes.get(next.lane).map(|l| l.id);
        self.bank_mut().set_position(next, lane);
        self.select_lane(lane);
    }

    pub(crate) fn bank_pane(&self) -> BankPane {
        self.bank_pane_at(None)
    }

    pub(crate) fn bank_pane_at(&self, tile: Option<TileId>) -> BankPane {
        let id = self.lens_id(DeckKind::Bank, tile);
        let hovered = self
            .hovered_context()
            .filter(|h| h.tile.is_none() || h.tile == id);
        match hovered.and_then(|h| h.entity) {
            Some(HoveredEntity::BankPane(pane)) => pane,
            Some(HoveredEntity::BankSection { .. }) => BankPane::Sections,
            Some(HoveredEntity::BankSlot { .. }) => BankPane::Launch,
            Some(HoveredEntity::BankMaterial { .. }) => BankPane::Material,
            _ if self
                .lens_at(DeckKind::Bank, tile)
                .map_or(&self.fallback_bank, |d| &d.state.bank)
                .material_active =>
            {
                BankPane::Material
            }
            _ => BankPane::Launch,
        }
    }

    pub(crate) fn focus_bank_pane(&mut self, pane: BankPane) {
        self.bank_mut().material_active = pane == BankPane::Material;
    }

    fn hold_bank_material(&mut self, count: usize, selected: Option<usize>) {
        self.focus_bank_pane(BankPane::Material);
        let bank = self.bank_mut();
        let rows = bank.capacity.map(|c| c.material);
        bank.material.hold(count, rows, selected);
    }

    pub(crate) fn reset_bank_pan(&mut self) {
        let bank = self.bank_mut();
        bank.sections = Window::default();
        bank.lanes = Window::default();
        bank.parts = Window::default();
        bank.material = Window::default();
    }

    pub(crate) fn reset_bank_filter(&mut self) {
        self.bank_mut().material = Window::default();
    }

    pub(super) fn zoom_bank(
        &mut self,
        tile: Option<TileId>,
        change: ListZoomChange,
    ) -> Option<f32> {
        Some(self.bank_at_mut(tile)?.zoom.apply(change))
    }

    pub(super) fn update_bank_viewport(&mut self, tile: Option<TileId>, capacity: BankCapacity) {
        if let Some(bank) = self.bank_at_mut(tile) {
            bank.capacity = Some(capacity);
        }
    }

    pub(crate) fn pan_bank_sections(&mut self, tile: Option<TileId>, count: usize, delta: isize) {
        if let Some(bank) = self.bank_at_mut(tile) {
            if let Some(c) = bank.capacity {
                if !bank.sections.panned {
                    bank.sections.first = c.section_start;
                }
                bank.sections
                    .pan(delta, c.section_rows, Some(c.visible_sections), None);
            } else {
                bank.sections.pan(delta, count, None, None);
            }
        }
    }

    pub(crate) fn pan_bank_launch(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        dx: isize,
        dy: isize,
    ) {
        let Some(b) = self.bank_at_mut(tile) else {
            return;
        };
        b.lanes.pan(
            dy,
            project.lanes.len(),
            b.capacity.map(|c| c.lanes),
            Some(b.launch.lane),
        );
        if dx != 0 {
            let slots = project
                .lanes
                .iter()
                .map(|l| l.launch.len())
                .max()
                .unwrap_or_default();
            if !b.parts.panned {
                b.parts.first = b
                    .launch
                    .slot
                    .saturating_sub(b.capacity.map_or(0, |c| c.slots / 2));
            }
            b.parts.pan(dx, slots, b.capacity.map(|c| c.slots), None);
        }
    }

    pub(crate) fn pan_bank_material(
        &mut self,
        tile: Option<TileId>,
        count: usize,
        selected: Option<usize>,
        delta: isize,
    ) {
        if let Some(b) = self.bank_at_mut(tile) {
            b.material
                .pan(delta, count, b.capacity.map(|c| c.material), selected);
        }
    }

    pub(crate) fn bank_material_edge(&mut self, count: usize, end: bool) {
        let b = self.bank_mut();
        b.material.edge(end, count, b.capacity.map(|c| c.material));
    }

    pub(crate) fn step_bank_material(&mut self, nodes: &[Id], delta: isize) -> Option<Id> {
        let selected = self.subject.node();
        let last = nodes.len().checked_sub(1)?;
        let current = nodes
            .iter()
            .position(|n| Some(*n) == selected)
            .unwrap_or_default();
        let next = current.saturating_add_signed(delta).min(last);
        let b = self.bank_mut();
        b.material.panned = false;
        if let Some(rows) = b.capacity.map(|c| c.material) {
            b.material.first = crate::view::mixer_detail_scroll_window(
                Some(next),
                nodes.len(),
                rows,
                b.material.first,
            );
        }
        Some(nodes[next])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_launch_card_preserves_the_selected_lane_and_material() {
        let mut app = App::new_in_memory(Project::demo(), "launch.json".into()).unwrap();
        app.select_bank_slot(0, 0);
        let before = (
            app.selected_lane(),
            app.selected_node(),
            app.bank_ui().lane_index(),
            app.bank_ui().slot_index(),
        );
        let result = app
            .apply_pointer_op(crate::pointer::PerformanceOp::LaunchBankSlot {
                lane_idx: 1,
                slot_idx: usize::MAX,
            })
            .unwrap();
        assert!(result.transport.is_empty());
        assert_eq!(
            before,
            (
                app.selected_lane(),
                app.selected_node(),
                app.bank_ui().lane_index(),
                app.bank_ui().slot_index()
            )
        );
    }
}
