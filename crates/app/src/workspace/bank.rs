//! Bank focus, launch selection and scrolling. The launch grid and Material
//! list remain independently pannable while sharing the song's transport.
use super::Workspace;
use crate::pointer::{BankPane, HoveredEntity};
use crate::{App, EditScope, Id, Launchable, Project, RackRef};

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
        let limit = total.saturating_sub(rows.unwrap_or(1));
        let first = match (self.panned, rows) {
            (false, Some(rows)) => {
                crate::view::mixer_detail_scroll_window(selected, total, rows, self.first)
            }
            _ => self.first,
        };
        self.first = first.min(limit).saturating_add_signed(delta).min(limit);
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

#[derive(Clone, Copy, Debug, Default)]
struct Capacity {
    lanes: Option<usize>,
    material: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default)]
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

#[derive(Clone, Debug, Default)]
pub struct BankUiState {
    launch: LaunchPosition,
    material_active: bool,
    capacity: Capacity,
    sections: Window,
    lanes: Window,
    parts: Window,
    material: Window,
}

impl BankUiState {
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
                self.material_active = false;
                self.lanes.panned = true;
            }
            BankTarget::Slot { .. } => self.material_active = false,
            BankTarget::Edge { end } => {
                self.lanes
                    .edge(end, project.lanes.len(), self.capacity.lanes)
            }
            BankTarget::Current | BankTarget::Added { .. } => {}
        }
        self.set_position(resolved.position());
        Some(resolved)
    }

    fn set_position(&mut self, next: LaunchPosition) {
        if self.launch.slot != next.slot {
            self.parts.panned = false;
        }
        self.launch = next;
    }

    pub(super) fn reset_for_document(&self) -> Self {
        Self {
            capacity: self.capacity,
            ..Default::default()
        }
    }
}

impl App {
    pub fn bank_ui(&self) -> &BankUiState {
        &self.workspace.bank
    }
    pub(crate) fn bank_slot(&self) -> Option<BankSlot> {
        self.bank_ui().current(self.project())
    }
    pub(crate) fn bank_target_is_material(&self) -> bool {
        self.workspace.bank_pane() == BankPane::Material
    }
}

impl Workspace {
    pub(super) fn repair_bank(&mut self, project: &Project) {
        self.bank.set_position(self.bank.launch.bounded(project));
    }

    pub(crate) fn focus_bank_slot(
        &mut self,
        project: &Project,
        target: BankTarget,
    ) -> Option<BankSlot> {
        let selected = self.bank.position(project, target)?;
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
            slot: self.bank.launch.slot,
        }
        .bounded(project);
        self.bank.set_position(next);
        self.select_lane(project.lanes.get(next.lane).map(|l| l.id));
    }

    pub(crate) fn bank_pane(&self) -> BankPane {
        match self.view().hovered.and_then(|h| h.entity) {
            Some(HoveredEntity::BankPane(pane)) => pane,
            Some(HoveredEntity::BankSection { .. }) => BankPane::Sections,
            Some(HoveredEntity::BankSlot { .. }) => BankPane::Launch,
            Some(HoveredEntity::BankMaterial { .. }) => BankPane::Material,
            _ if self.bank.material_active => BankPane::Material,
            _ => BankPane::Launch,
        }
    }

    pub(crate) fn focus_bank_pane(&mut self, pane: BankPane) {
        self.bank.material_active = pane == BankPane::Material;
    }

    pub(crate) fn pick_bank_material(&mut self) {
        self.focus_bank_pane(BankPane::Material);
        self.bank.material.panned = true;
    }

    pub(crate) fn reset_bank_pan(&mut self) {
        self.bank.sections = Window::default();
        self.bank.lanes = Window::default();
        self.bank.parts = Window::default();
        self.reset_bank_filter();
    }

    pub(crate) fn reset_bank_filter(&mut self) {
        self.bank.material = Window::default();
    }

    pub(crate) fn update_bank_viewport(&mut self, lane_rows: usize, material_rows: usize) {
        self.bank.capacity = Capacity {
            lanes: Some(lane_rows.max(1)),
            material: Some(material_rows.max(1)),
        };
    }

    pub(crate) fn pan_bank_sections(&mut self, count: usize, delta: isize) {
        self.bank.sections.pan(delta, count, None, None);
    }

    pub(crate) fn pan_bank_launch(&mut self, project: &Project, dx: isize, dy: isize) {
        let b = &mut self.bank;
        b.lanes.pan(
            dy,
            project.lanes.len(),
            b.capacity.lanes,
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
                b.parts.first = b.launch.slot;
            }
            b.parts.pan(dx, slots, None, None);
        }
    }

    pub(crate) fn pan_bank_material(
        &mut self,
        count: usize,
        selected: Option<usize>,
        delta: isize,
    ) {
        self.bank
            .material
            .pan(delta, count, self.bank.capacity.material, selected);
    }

    pub(crate) fn bank_material_edge(&mut self, count: usize, end: bool) {
        self.bank
            .material
            .edge(end, count, self.bank.capacity.material);
    }

    pub(crate) fn step_bank_material(&mut self, nodes: &[Id], delta: isize) -> Option<Id> {
        let selected = self.subject.node();
        let last = nodes.len().checked_sub(1)?;
        let current = nodes
            .iter()
            .position(|n| Some(*n) == selected)
            .unwrap_or_default();
        let next = current.saturating_add_signed(delta).min(last);
        let b = &mut self.bank;
        b.material.panned = false;
        if let Some(rows) = b.capacity.material {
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
