//! Song-level deck verb helpers (`Take`, `Graph`, `Bank` launchpad) dispatched from `keymap.rs`.
use super::*;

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
        self.status = "Cleared take range marks".into();
    }

    /// How many nodes each column of the shown graph holds.
    pub(crate) fn graph_column_lengths(&self, mode: GraphMode) -> Vec<usize> {
        match mode {
            GraphMode::Signal => self.graph_target_columns().iter().map(Vec::len).collect(),
            GraphMode::Composition => self.composition_columns().iter().map(Vec::len).collect(),
        }
    }

    /// Open the focused Composition Graph node (`Enter`).
    pub(crate) fn comp_graph_open_target(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Node(id) => self.select_node(id).map(|()| Outcome::default()),
            CompositionTarget::Lane(id) => self.open_lane(id).map(|()| Outcome::default()),
            CompositionTarget::Rack(id) => self
                .open_rack(RackRef::Rack(id))
                .map(|()| Outcome::default()),
        })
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
                    self.status = why;
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.status = "Add a transform on a lane or a node".into();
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
                    self.status = why;
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.status = "Select a transform node to unwrap".into();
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

    /// Open the focused Signal Graph node (`Enter`).
    pub(crate) fn signal_graph_open_target(&mut self) -> Option<Result<Outcome>> {
        let target = self.selected_graph_target()?;
        let res = match target {
            crate::view::GraphTarget::Node(id) => self.select_node(id).map(|()| Outcome::default()),
            crate::view::GraphTarget::Lane(id) => self.open_lane(id).map(|()| Outcome::default()),
            crate::view::GraphTarget::Macro(index) => {
                self.workspace.view_mut().macro_cursor = usize::from(index);
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
                Ok(Outcome::default())
            }
            crate::view::GraphTarget::Rack(rack) => {
                self.open_rack(rack).map(|()| Outcome::default())
            }
            crate::view::GraphTarget::Effect(id) => {
                self.open_effect(id).map(|()| Outcome::default())
            }
        };
        Some(res)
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
                    self.status = "Master chain effects route directly to Master output".into();
                    Ok(Outcome::default())
                }
            },
            crate::view::GraphTarget::Rack(RackRef::Master) => {
                self.status = "Master is the final output Rack".into();
                Ok(Outcome::default())
            }
            _ => {
                self.status = "Select a Rack or Effect node to route output (o/r)".into();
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
            self.status = "No removable cables attached to selected node".into();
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
            self.status = "No editable cables on node · s send · m mod · d duck · o route".into();
            Ok(Outcome::default())
        } else if editable.len() == 1 {
            self.edit_graph_cable(editable[0].0)
        } else {
            self.open_graph_cable_picker("EDIT GRAPH CABLE".into(), editable, false)
        }
    }

    /// Focus a launch slot without starting playback. Hover, audition and
    /// launch all select the same lane, rack and material through this path.
    pub fn select_bank_slot(&mut self, lane_idx: usize, slot_idx: usize) {
        if self.project().lanes.get(lane_idx).is_none() {
            return;
        }
        let view = self.workspace.view_mut();
        view.bank_material_active = false;
        view.bank_lane_idx = lane_idx;
        view.bank_launch_idx = slot_idx;
        self.sync_bank_part_selection();
    }

    pub(crate) fn sync_bank_part_selection(&mut self) {
        let (lane_id, rack_id, launch_entry) = {
            let lanes = &self.doc.project().lanes;
            if lanes.is_empty() {
                return;
            }
            self.workspace.view_mut().bank_lane_idx =
                self.workspace.view().bank_lane_idx.min(lanes.len() - 1);
            let lane = &lanes[self.workspace.view().bank_lane_idx];
            let entry = if lane.launch.is_empty() {
                self.workspace.view_mut().bank_launch_idx = 0;
                None
            } else {
                self.workspace.view_mut().bank_launch_idx = self
                    .workspace
                    .view()
                    .bank_launch_idx
                    .min(lane.launch.len() - 1);
                Some(lane.launch[self.workspace.view().bank_launch_idx])
            };
            (lane.id, lane.rack, entry)
        };
        self.workspace.select_lane(Some(lane_id));
        self.set_selected_rack(RackRef::Rack(rack_id));
        if let Some(entry) = launch_entry {
            let prev_node = self.selected_node();
            self.workspace.select_node(Some(entry.node));
            if self.workspace.pattern_scope() != EditScope::Definition {
                self.workspace.set_pattern_scope(EditScope::Definition);
            }
            self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        }
        self.sync_view();
    }

    pub(super) fn bank_parts_empty_notice(&mut self) -> bool {
        if self.doc.project().lanes.is_empty() {
            self.status = "No lanes yet · press C or Cmd/Ctrl+N to create a lane".into();
            true
        } else {
            false
        }
    }

    fn bank_parts_active_lane(&mut self) -> Option<(Id, Id, Option<Launchable>)> {
        if self.bank_parts_empty_notice() {
            return None;
        }
        let lane_count = self.doc.project().lanes.len();
        self.workspace.view_mut().bank_lane_idx =
            self.workspace.view().bank_lane_idx.min(lane_count - 1);
        let lane = &self.doc.project().lanes[self.workspace.view().bank_lane_idx];
        let slot = self
            .workspace
            .view()
            .bank_launch_idx
            .min(lane.launch.len().saturating_sub(1));
        Some((lane.id, lane.rack, lane.launch.get(slot).cloned()))
    }

    pub(super) fn bank_parts_launch(&mut self, immediate: bool) -> Result<Outcome> {
        let Some((lane_id, _, slot)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        if let Some(entry) = slot {
            let at = immediate.then_some(cadence_core::material::Boundary::Now);
            self.launch(lane_id, entry, at)
        } else {
            self.status = "No launch slots on this lane · press C to add".into();
            Ok(Outcome::default())
        }
    }

    pub(super) fn bank_parts_add(&mut self) -> Result<Outcome> {
        if self.doc.project().lanes.is_empty() {
            return self.quick_add_lane();
        }
        let lane_count = self.doc.project().lanes.len();
        self.workspace.view_mut().bank_lane_idx =
            self.workspace.view().bank_lane_idx.min(lane_count - 1);
        let lane_id = self.doc.project().lanes[self.workspace.view().bank_lane_idx].id;
        self.open_bank_add_launchable_picker(lane_id)
    }

    pub(super) fn bank_parts_edit_part(&mut self) -> Result<Outcome> {
        let Some((lane_id, _, slot)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        if let Some(entry) = slot {
            self.begin_workflow(WorkflowKind::EditLaunchable {
                lane: lane_id,
                node: entry.node,
            })
        } else {
            self.status = "No launch slot on this lane · press C to add".into();
            Ok(Outcome::default())
        }
    }

    pub(super) fn bank_parts_drop_part(&mut self) -> Result<Outcome> {
        let Some((lane_id, _, slot)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        if let Some(entry) = slot {
            let res = self.drop_launchable(lane_id, entry.node);
            if res.is_ok() {
                self.sync_bank_part_selection();
            }
            res
        } else {
            self.status = "No launch slot selected on this lane to drop".into();
            Ok(Outcome::default())
        }
    }

    pub(crate) fn bank_parts_audition_part(&mut self) -> Result<Outcome> {
        let Some((_, rack_id, slot)) = self.bank_parts_active_lane() else {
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
        let Some((lane_id, _, _)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.release_lane(lane_id, None)
    }

    pub(super) fn bank_parts_toggle_mute(&mut self) -> Result<Outcome> {
        let Some((lane_id, _, _)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.set_lane_muted(lane_id, !self.effective_lane_muted(lane_id))
    }

    pub(super) fn bank_parts_toggle_solo(&mut self) -> Result<Outcome> {
        let Some((lane_id, _, _)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.set_lane_solo(lane_id, !self.effective_lane_solo(lane_id))
    }
}
