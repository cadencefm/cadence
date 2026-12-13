//! Song-level deck verb helpers (`Take`, `Graph`, `Bank` launchpad) dispatched from `keymap.rs`.
use super::*;
use crate::live_session::MixFlag;
use crate::workspace::{BankSlot, BankTarget};

impl App {
    /// Add a transform above the focused Composition Graph node (`d` in Normal/Edit).
    pub(super) fn comp_graph_add_transform(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Lane(id) => self.lane_add_transform(id),
            CompositionTarget::Node(id) => match self.sole_reader_site(id) {
                Ok(site) => self.begin_wrap(site),
                Err(why) => {
                    self.set_status(why);
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.set_status("Add a transform on a lane or a node");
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
                Ok(site) => self.apply(Action::Unwrap { site, stage: id }),
                Err(why) => {
                    self.set_status(why);
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.set_status("Select a transform node to unwrap");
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
                Draft::edit(self.project(), id).and_then(|draft| self.begin_authoring(draft))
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
                self.editor.workspace.focus_macro(
                    self.playback.project(),
                    usize::from(index),
                    None,
                );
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
                    self.set_status("Master chain effects route directly to Master output");
                    Ok(Outcome::default())
                }
            },
            crate::view::GraphTarget::Rack(RackRef::Master) => {
                self.set_status("Master is the final output Rack");
                Ok(Outcome::default())
            }
            _ => {
                self.set_status("Select a rack or effect to route its output");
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
            self.set_status("No removable cables attached to selected node");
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
            self.set_status("No editable cables on this node · add a connection first");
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
        let selected = self
            .editor
            .workspace
            .focus_bank_slot(self.playback.project(), target)?;
        self.sync_mixer_scroll();
        if selected.entry.is_some() {
            self.sync_pattern_pitch_for_switched_node(previous, EditScope::Definition);
        }
        self.sync_view();
        Some(selected)
    }

    fn bank_parts_active_lane(&mut self) -> Option<BankSlot> {
        self.bank_slot().or_else(|| {
            self.set_status("Create a lane first");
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
            self.apply(Action::Launch {
                lane: lane_id,
                entry,
                at,
            })
        } else {
            self.set_status("No launch slots on this lane");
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
            self.set_status("No launch slot on this lane");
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
            let res = self.apply(Action::DropLaunchable {
                lane: lane_id,
                node: entry.node,
            });
            if res.is_ok() {
                self.focus_bank_part(BankTarget::Current);
            }
            res
        } else {
            self.set_status("No launch slot selected on this lane to drop");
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
            return self.apply(AuditionRequest::ToggleNode {
                node: entry.node,
                rack: Some(rack_id),
            });
        }
        Ok(Outcome::default())
    }

    pub(super) fn bank_parts_release_lane(&mut self) -> Result<Outcome> {
        let Some(BankSlot { lane: lane_id, .. }) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.apply(Action::Release {
            lane: lane_id,
            at: None,
        })
    }

    pub(super) fn bank_parts_toggle_flag(&mut self, flag: MixFlag) -> Result<Outcome> {
        let Some(BankSlot { lane, .. }) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.apply(MixTarget::Lane(lane).toggle(flag))
    }
}
