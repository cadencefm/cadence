//! The same strip order and row list drive selection, panning and frame projection.
use super::Workspace;
use crate::view::{mixer_bank_scroll_window, mixer_detail_scroll_window};
use crate::{Id, MixerSlot, ParamRef, Project, RackRef, RackRole};

pub(crate) fn racks(project: &Project) -> Vec<RackRef> {
    let mut out = Vec::with_capacity(project.racks.len() + 1);
    for role in [RackRole::Voice, RackRole::Bus, RackRole::Return] {
        out.extend(
            project
                .racks
                .iter()
                .filter(|r| r.role() == role)
                .map(|r| RackRef::Rack(r.id)),
        );
    }
    out.push(RackRef::Master);
    out
}

/// Explicit sends precede the implicit zero-amount sends referenced by controllers.
pub(crate) fn send_targets(project: &Project, id: Id) -> Vec<(Id, Option<f32>)> {
    let Some(rack) = project.rack(id).filter(|r| r.role().can_send()) else {
        return Vec::new();
    };
    let mut sends: Vec<_> = rack
        .out
        .sends
        .iter()
        .map(|s| (s.target, Some(s.amount)))
        .collect();
    let macros = project
        .macros
        .iter()
        .flat_map(|m| m.bindings.iter().map(|b| b.target));
    let curves = project.modulations.iter().map(|m| m.target);
    for address in macros.chain(curves) {
        let ParamRef::Send { rack, target } = address else {
            continue;
        };
        if rack == RackRef::Rack(id)
            && !sends.iter().any(|&(existing, _)| existing == target)
            && project
                .rack(target)
                .is_some_and(|r| r.role() == RackRole::Return)
        {
            sends.push((target, None));
        }
    }
    sends
}

fn details(project: &Project, rack: RackRef) -> Vec<MixerSlot> {
    let mut rows: Vec<_> = project
        .rack_chain(rack)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(i, _)| MixerSlot::Insert(i))
        .collect();
    if let RackRef::Rack(id) = rack {
        rows.extend((0..send_targets(project, id).len()).map(MixerSlot::Send));
        if project
            .rack(id)
            .is_some_and(|r| r.role().can_route_to_bus())
        {
            rows.push(MixerSlot::Output);
        }
    }
    let count = project.ducks.iter().filter(|d| d.target == rack).count();
    rows.extend((0..count).map(MixerSlot::Duck));
    rows
}

pub(crate) fn slots(project: &Project, rack: RackRef) -> Vec<MixerSlot> {
    let mut rows = details(project, rack);
    rows.extend([MixerSlot::Fader, MixerSlot::Pan]);
    rows
}

fn resolve_slot(wanted: MixerSlot, rows: &[MixerSlot]) -> MixerSlot {
    match wanted {
        MixerSlot::Fader | MixerSlot::Pan => wanted,
        _ if rows.contains(&wanted) => wanted,
        MixerSlot::Insert(_) | MixerSlot::Duck(_) | MixerSlot::Send(_) | MixerSlot::Output => rows
            .iter()
            .rev()
            .copied()
            .find(|slot| std::mem::discriminant(slot) == std::mem::discriminant(&wanted))
            .unwrap_or_default(),
    }
}

pub(crate) struct MixerWindow {
    pub selected_index: usize,
    pub slot: MixerSlot,
    pub bank_scroll: usize,
    pub detail_scroll: usize,
}

impl Workspace {
    pub(crate) fn select_mixer_slot(&mut self, project: &Project, slot: MixerSlot) {
        self.view.mixer_slot = resolve_slot(slot, &details(project, self.subject.rack()));
        self.view.mixer_detail_follow_selection = true;
    }

    pub(crate) fn repair_mixer_slot(&mut self, project: &Project) {
        self.view.mixer_slot =
            resolve_slot(self.view.mixer_slot, &details(project, self.subject.rack()));
    }

    pub(crate) fn mixer_window(&self, project: &Project, all: &[RackRef]) -> MixerWindow {
        let rack = self.subject.rack();
        let selected_index = all.iter().position(|&r| r == rack).unwrap_or(0);
        let bank_len = project.racks.len();
        let bank = (self.view.mixer_bank_follow_selection && selected_index < bank_len)
            .then_some(selected_index);
        let bank_scroll = mixer_bank_scroll_window(
            bank,
            bank_len,
            self.view.mixer_page_size.max(1),
            self.view.mixer_scroll,
        );
        let rows = details(project, rack);
        let slot = resolve_slot(self.view.mixer_slot, &rows);
        let changed = self.view.mixer_detail_rack != Some(rack);
        let previous = if changed {
            0
        } else {
            self.view.mixer_detail_scroll
        };
        let focused = if changed || self.view.mixer_detail_follow_selection {
            rows.iter().position(|&r| r == slot)
        } else {
            None
        };
        let detail_scroll = mixer_detail_scroll_window(
            focused,
            rows.len(),
            self.view.mixer_detail_rows.max(1),
            previous,
        );
        MixerWindow {
            selected_index,
            slot,
            bank_scroll,
            detail_scroll,
        }
    }

    pub(crate) fn sync_mixer(&mut self, project: &Project) {
        let window = self.mixer_window(project, &racks(project));
        if self.view.mixer_detail_rack != Some(self.subject.rack()) {
            self.view.mixer_detail_follow_selection = true;
        }
        self.view.mixer_detail_rack = Some(self.subject.rack());
        self.view.mixer_scroll = window.bank_scroll;
        self.view.mixer_detail_scroll = window.detail_scroll;
    }

    pub(crate) fn reset_mixer_scroll(&mut self) {
        self.view.mixer_scroll = 0;
        self.view.mixer_detail_scroll = 0;
        self.view.mixer_hovered_chip_scroll = None;
    }

    pub(crate) fn pan_mixer(&mut self, project: &Project, dx: isize, dy: isize) {
        let pan = |current: usize, delta: isize, limit: usize| {
            current.min(limit).saturating_add_signed(delta).min(limit)
        };
        if dx != 0 && !project.racks.is_empty() {
            let limit = project
                .racks
                .len()
                .saturating_sub(self.view.mixer_page_size.max(1));
            self.view.mixer_bank_follow_selection = false;
            self.view.mixer_scroll = pan(self.view.mixer_scroll, dx, limit);
        }
        if dy == 0 {
            return;
        }
        let target = match self.view.hovered.as_ref().and_then(|h| h.entity) {
            Some(crate::pointer::HoveredEntity::MixerRack { rack, .. }) => rack,
            _ => self.subject.rack(),
        };
        if project.rack_ref(target).is_none() {
            return;
        }
        let limit = details(project, target)
            .len()
            .saturating_sub(self.view.mixer_detail_rows.max(1));
        if target == self.subject.rack() {
            self.view.mixer_detail_follow_selection = false;
            self.view.mixer_detail_scroll = pan(self.view.mixer_detail_scroll, dy, limit);
        } else {
            let previous = self
                .view
                .mixer_hovered_chip_scroll
                .filter(|&(rack, _)| rack == target)
                .map_or(0, |(_, row)| row);
            self.view.mixer_hovered_chip_scroll = Some((target, pan(previous, dy, limit)));
        }
    }
}
