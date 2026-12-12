//! Song-level deck verb helpers (`Take`, `Graph`, `Bank` launchpad) dispatched from `keymap.rs`.
use super::*;
use crate::workspace::{BankSlot, BankTarget};

impl App {
    pub(crate) fn keep_take_selection(&mut self) -> Result<Outcome> {
        let (a, b) = match (
            self.session.takes().mark_start,
            self.session.takes().mark_end,
        ) {
            (Some(s), Some(e)) => (s.min(e) + 1, s.max(e) + 1),
            (Some(s), None) => (
                s.min(self.session.takes().cursor_bar) + 1,
                s.max(self.session.takes().cursor_bar) + 1,
            ),
            (None, Some(e)) => (
                e.min(self.session.takes().cursor_bar) + 1,
                e.max(self.session.takes().cursor_bar) + 1,
            ),
            (None, None) => (
                self.session.takes().cursor_bar + 1,
                self.session.takes().cursor_bar + 1,
            ),
        };
        let out = self.keep_take_range(a, b)?;
        self.session.finish_take_selection();
        Ok(out)
    }

    pub(super) fn take_clear_marks(&mut self) {
        self.session.clear_take_marks();
        self.feedback.show("Cleared take range marks".into());
    }

    /// Add a transform above the focused Composition Graph node (`d` in Normal/Edit).
    pub(super) fn comp_graph_add_transform(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Lane(id) => self.lane_add_transform(id),
            CompositionTarget::Node(id) => match self.sole_reader_site(id) {
                Ok(site) => self.begin_wrap(site),
                Err(why) => {
                    self.feedback.show(why);
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.feedback
                    .show("Add a transform on a lane or a node".into());
                Ok(Outcome::default())
            }
        })
    }

    /// Remove the transform at the focused Composition Graph node (`x` in Normal/Edit).
    pub(super) fn comp_graph_remove_transform(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Node(id) => match self.sole_reader_site(id) {
                Ok(site) => self.apply_unwrap(site, id),
                Err(why) => {
                    self.feedback.show(why);
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.feedback
                    .show("Select a transform node to unwrap".into());
                Ok(Outcome::default())
            }
        })
    }

    /// Edit or rename the focused Composition Graph node (`r` in Normal/Edit).
    pub(super) fn comp_graph_edit_node(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Node(id) => {
                Draft::edit(self.doc.project(), id).and_then(|draft| self.begin_authoring(draft))
            }
            CompositionTarget::Lane(id) => self.begin_rename_entity(EntityRef::Lane(id)),
            _ => return None,
        })
    }

    /// A graph hit already resolves its target against the displayed page.
    pub(crate) fn open_graph_target(
        &mut self,
        target: crate::view::GraphTarget,
    ) -> Result<Outcome> {
        use crate::view::GraphTarget;
        match target {
            GraphTarget::Node(id) => self.select_node(id)?,
            GraphTarget::Lane(id) => self.open_lane(id)?,
            GraphTarget::Macro(index) => {
                self.workspace
                    .focus_macro(self.doc.project(), usize::from(index), None);
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros))?;
            }
            GraphTarget::Rack(rack) => self.open_rack(rack)?,
            GraphTarget::Effect(id) => self.open_effect(id)?,
        }
        Ok(Outcome::default())
    }

    /// Route output of the focused Signal Graph node (`o` / `r`).
    pub(super) fn signal_graph_route_output(&mut self) -> Option<Result<Outcome>> {
        let target = self.selected_graph_target()?;
        let res = match target {
            crate::view::GraphTarget::Rack(RackRef::Rack(rack_id)) => {
                self.open_graph_route_rack_picker(rack_id)
            }
            crate::view::GraphTarget::Effect(dev_id) => match self.effect(dev_id) {
                Some((RackRef::Rack(rack_id), _)) => self.open_graph_route_rack_picker(rack_id),
                _ => {
                    self.feedback
                        .show("Master chain effects route directly to Master output".into());
                    Ok(Outcome::default())
                }
            },
            crate::view::GraphTarget::Rack(RackRef::Master) => {
                self.feedback.show("Master is the final output Rack".into());
                Ok(Outcome::default())
            }
            _ => {
                self.feedback
                    .show("Select a rack or effect to route its output".into());
                Ok(Outcome::default())
            }
        };
        Some(res)
    }

    /// Unlink one removable cable attached to the focused Signal Graph node (`x`).
    pub(super) fn signal_graph_unlink_cable(&mut self) -> Option<Result<Outcome>> {
        let target = self.selected_graph_target()?;
        let removable = self.graph_removable_cables(target);
        let res = if removable.is_empty() {
            self.feedback
                .show("No removable cables attached to selected node".into());
            Ok(Outcome::default())
        } else if removable.len() == 1 {
            self.unlink_graph_cable(removable[0].0)
        } else {
            self.open_graph_cable_picker("UNLINK GRAPH CABLE".into(), removable, true)
        };
        Some(res)
    }

    /// Unlink all removable cables attached to the focused Signal Graph node (`X`).
    pub(super) fn signal_graph_unlink_all(&mut self) -> Option<Result<Outcome>> {
        let target = self.selected_graph_target()?;
        Some(self.unlink_all_graph_cables(target))
    }

    /// Open the editable cable (or cable picker) for the focused Signal Graph node (`e`).
    pub(super) fn edit_signal_graph_cable(&mut self) -> Result<Outcome> {
        let Some(target) = self.selected_graph_target() else {
            return Ok(Outcome::default());
        };
        let editable = self.graph_editable_cables(target);
        if editable.is_empty() {
            self.feedback
                .show("No editable cables on this node · add a connection first".into());
            Ok(Outcome::default())
        } else if editable.len() == 1 {
            self.edit_graph_cable(editable[0].0)
        } else {
            self.open_graph_cable_picker("EDIT GRAPH CABLE".into(), editable, false)
        }
    }

    pub fn select_bank_slot(&mut self, lane: usize, slot: usize) {
        self.focus_bank_part(BankTarget::Slot { lane, slot });
    }

    pub(crate) fn focus_bank_part(&mut self, target: BankTarget) -> Option<BankSlot> {
        let previous = self.selected_node();
        let selected = self.workspace.focus_bank_slot(self.doc.project(), target)?;
        self.sync_mixer_scroll();
        if selected.entry.is_some() {
            self.sync_pattern_pitch_for_switched_node(previous, EditScope::Definition);
        }
        self.sync_view();
        Some(selected)
    }

    fn bank_parts_active_lane(&mut self) -> Option<BankSlot> {
        self.bank_slot().or_else(|| {
            self.feedback.show("Create a lane first".into());
            None
        })
    }

    pub(super) fn bank_parts_launch(&mut self, immediate: bool) -> Result<Outcome> {
        let Some(BankSlot {
            lane: lane_id,
            entry: slot,
            ..
        }) = self.bank_parts_active_lane()
        else {
            return Ok(Outcome::default());
        };
        if let Some(entry) = slot {
            let at = immediate.then_some(cadence_core::material::Boundary::Now);
            self.launch(lane_id, entry, at)
        } else {
            self.feedback.show("No launch slots on this lane".into());
            Ok(Outcome::default())
        }
    }

    pub(super) fn bank_parts_add(&mut self) -> Result<Outcome> {
        let Some(slot) = self.bank_slot() else {
            return self.quick_add_lane();
        };
        self.open_bank_add_launchable_picker(slot.lane)
    }

    pub(super) fn bank_parts_edit_part(&mut self) -> Result<Outcome> {
        let Some(BankSlot {
            lane: lane_id,
            entry: slot,
            ..
        }) = self.bank_parts_active_lane()
        else {
            return Ok(Outcome::default());
        };
        if let Some(entry) = slot {
            self.begin_workflow(WorkflowKind::EditLaunchable {
                lane: lane_id,
                node: entry.node,
            })
        } else {
            self.feedback.show("No launch slot on this lane".into());
            Ok(Outcome::default())
        }
    }

    pub(super) fn bank_parts_drop_part(&mut self) -> Result<Outcome> {
        let Some(BankSlot {
            lane: lane_id,
            entry: slot,
            ..
        }) = self.bank_parts_active_lane()
        else {
            return Ok(Outcome::default());
        };
        if let Some(entry) = slot {
            let res = self.drop_launchable(lane_id, entry.node);
            if res.is_ok() {
                self.focus_bank_part(BankTarget::Current);
            }
            res
        } else {
            self.feedback
                .show("No launch slot selected on this lane to drop".into());
            Ok(Outcome::default())
        }
    }

    pub(crate) fn bank_parts_audition_part(&mut self) -> Result<Outcome> {
        let Some(BankSlot {
            rack: rack_id,
            entry: slot,
            ..
        }) = self.bank_parts_active_lane()
        else {
            return Ok(Outcome::default());
        };
        if let Some(entry) = slot {
            let node = entry.node;
            if self.audition_node() == Some(node) {
                return self.stop_audition();
            }
            return self.start_audition_on(node, rack_id, None);
        }
        Ok(Outcome::default())
    }

    pub(super) fn bank_parts_release_lane(&mut self) -> Result<Outcome> {
        let Some(BankSlot { lane: lane_id, .. }) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.release_lane(lane_id, None)
    }

    pub(super) fn bank_parts_toggle_mute(&mut self) -> Result<Outcome> {
        let Some(BankSlot { lane: lane_id, .. }) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.set_lane_muted(lane_id, !self.effective_lane_muted(lane_id))
    }

    pub(super) fn bank_parts_toggle_solo(&mut self) -> Result<Outcome> {
        let Some(BankSlot { lane: lane_id, .. }) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.set_lane_solo(lane_id, !self.effective_lane_solo(lane_id))
    }
}
