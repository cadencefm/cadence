//! Song-level deck verb helpers (`Take`, `Graph`, `Bank` launchpad) dispatched from `keymap.rs`.
use super::*;

impl App {
    pub(crate) fn sync_take_visual_marks(&mut self) {
        if let Some(anchor) = self.takes.visual_anchor {
            self.takes.mark_start = Some(anchor.min(self.takes.cursor_bar));
            self.takes.mark_end = Some(anchor.max(self.takes.cursor_bar));
        }
    }

    pub(crate) fn keep_take_selection(&mut self) -> Result<Outcome> {
        let (a, b) = match (self.takes.mark_start, self.takes.mark_end) {
            (Some(s), Some(e)) => (s.min(e) + 1, s.max(e) + 1),
            (Some(s), None) => (
                s.min(self.takes.cursor_bar) + 1,
                s.max(self.takes.cursor_bar) + 1,
            ),
            (None, Some(e)) => (
                e.min(self.takes.cursor_bar) + 1,
                e.max(self.takes.cursor_bar) + 1,
            ),
            (None, None) => (self.takes.cursor_bar + 1, self.takes.cursor_bar + 1),
        };
        let out = self.keep_take_range(a, b)?;
        self.takes.visual_anchor = None;
        Ok(out)
    }

    pub(super) fn take_step_bar(&mut self, delta: isize) {
        let total_bars = self
            .current_take()
            .map_or(0, |t| t.steps().div_ceil(16).max(1) as usize);
        if delta < 0 {
            self.takes.cursor_bar = self.takes.cursor_bar.saturating_sub(delta.unsigned_abs());
        } else if total_bars > 0 {
            self.takes.cursor_bar = self
                .takes
                .cursor_bar
                .saturating_add(delta as usize)
                .min(total_bars.saturating_sub(1));
        }
        self.sync_take_visual_marks();
    }

    pub(super) fn take_toggle_visual_mark(&mut self) {
        let total_bars = self
            .current_take()
            .map_or(0, |t| t.steps().div_ceil(16).max(1) as usize);
        if total_bars == 0 {
            self.status = "No take to mark · tr arms take recording".into();
            return;
        }
        if self.takes.visual_anchor.take().is_some() {
            if let (Some(a), Some(b)) = (self.takes.mark_start, self.takes.mark_end) {
                self.status = format!(
                    "Locked take range B{:02}–{:02} · Enter / Alt+c keep · x clear",
                    a.min(b) + 1,
                    a.max(b) + 1
                );
            }
        } else {
            let bar = self.takes.cursor_bar.min(total_bars.saturating_sub(1));
            self.takes.cursor_bar = bar;
            self.takes.visual_anchor = Some(bar);
            self.takes.mark_start = Some(bar);
            self.takes.mark_end = Some(bar);
            self.status = format!(
                "VISUAL mark from bar {} · h/l extend · v lock · Enter / Alt+c keep · Esc clear",
                bar + 1
            );
        }
    }

    pub(super) fn take_clear_marks(&mut self) {
        self.takes.visual_anchor = None;
        self.takes.mark_start = None;
        self.takes.mark_end = None;
        self.status = "Cleared take range marks".into();
    }

    /// How many nodes each column of the shown graph holds.
    pub(crate) fn graph_column_lengths(&self) -> Vec<usize> {
        match self.view_state.graph_mode {
            GraphMode::Signal => self.graph_target_columns().iter().map(Vec::len).collect(),
            GraphMode::Composition => self.composition_columns().iter().map(Vec::len).collect(),
        }
    }

    /// The shown graph's cursor, as `(column, row)`.
    pub(crate) fn graph_cursor(&mut self) -> (&mut usize, &mut usize) {
        let view = &mut self.view_state;
        match view.graph_mode {
            GraphMode::Signal => (&mut view.graph_col, &mut view.graph_row),
            GraphMode::Composition => (&mut view.composition_col, &mut view.composition_row),
        }
    }

    pub(super) fn graph_toggle_mode(&mut self) {
        self.view_state.graph_mode = match self.view_state.graph_mode {
            GraphMode::Signal => GraphMode::Composition,
            GraphMode::Composition => GraphMode::Signal,
        };
        self.status = match self.view_state.graph_mode {
            GraphMode::Signal => "Signal Graph · sound from parts to the master",
            GraphMode::Composition => {
                "Composition Graph · music from sources through transforms to lanes"
            }
        }
        .into();
    }

    /// Move the shown graph's cursor horizontally (`col_delta`) or vertically (`row_delta`).
    /// Empty columns are stepped over.
    pub(super) fn graph_move_cursor(&mut self, col_delta: isize, row_delta: isize) {
        let lengths = self.graph_column_lengths();
        let last = lengths.len().saturating_sub(1);
        let step_column = |from: usize, direction: isize| -> usize {
            let mut column = from.min(last) as isize;
            loop {
                let next = column + direction;
                if next < 0 || next > last as isize {
                    return from.min(last);
                }
                column = next;
                if lengths[column as usize] > 0 {
                    return column as usize;
                }
            }
        };
        let (col, row) = self.graph_cursor();
        if col_delta < 0 {
            for _ in 0..col_delta.unsigned_abs() {
                *col = step_column(*col, -1);
            }
        } else if col_delta > 0 {
            for _ in 0..col_delta as usize {
                *col = step_column(*col, 1);
            }
        }
        if row_delta < 0 {
            *row = row.saturating_sub(row_delta.unsigned_abs());
        } else if row_delta > 0 {
            *row = row.saturating_add(row_delta as usize);
        }
        *col = (*col).min(last);
        *row = (*row).min(lengths.get(*col).map_or(0, |len| len.saturating_sub(1)));
    }

    /// Open the focused Composition Graph node (`Enter`).
    pub(super) fn comp_graph_open_target(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Pattern(id) => self.select_pattern(id).map(|()| Outcome::default()),
            CompositionTarget::Part(id) => {
                self.push_back();
                self.selected_part = Some(id);
                self.show_detail(Detail::Part(id));
                Ok(Outcome::default())
            }
            CompositionTarget::Lane(id) => {
                self.push_back();
                self.selected_lane = Some(id);
                self.show_workspace(Workspace::Arrange);
                self.select_at_cursor();
                Ok(Outcome::default())
            }
            CompositionTarget::Instrument(id) => {
                self.open_instrument(id).map(|()| Outcome::default())
            }
        })
    }

    /// Add a transform above the focused Composition Graph node (`d` in Normal/Edit).
    pub(super) fn comp_graph_add_transform(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Part(id) => self.begin_wrap(ChainSite::Part(id)),
            CompositionTarget::Pattern(id) => match self.sole_reader_site(id) {
                Ok(site) => self.begin_wrap(site),
                Err(why) => {
                    self.status = why;
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.status = "Add a transform on a part or a pattern".into();
                Ok(Outcome::default())
            }
        })
    }

    /// Remove the transform at the focused Composition Graph node (`x` in Normal/Edit).
    pub(super) fn comp_graph_remove_transform(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Part(id) => self.apply(Action::Unwrap {
                site: ChainSite::Part(id),
            }),
            CompositionTarget::Pattern(id) => match self.sole_reader_site(id) {
                Ok(site) => self.apply(Action::Unwrap { site }),
                Err(why) => {
                    self.status = why;
                    Ok(Outcome::default())
                }
            },
            _ => {
                self.status = "Remove a transform on a part or a pattern".into();
                Ok(Outcome::default())
            }
        })
    }

    /// Edit or rename the focused Composition Graph node (`r` in Normal/Edit).
    pub(super) fn comp_graph_edit_node(&mut self) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match target {
            CompositionTarget::Pattern(id) => {
                Draft::edit(self.doc.project(), id).and_then(|draft| self.begin_authoring(draft))
            }
            CompositionTarget::Part(id) => self.begin_workflow(WorkflowKind::RenamePart(id)),
            _ => return None,
        })
    }

    /// Open the focused Signal Graph node (`Enter`).
    pub(super) fn signal_graph_open_target(&mut self) -> Option<Result<Outcome>> {
        let target = self.selected_graph_target()?;
        let res = match target {
            crate::view::GraphTarget::Pattern(id) => {
                self.select_pattern(id).map(|()| Outcome::default())
            }
            crate::view::GraphTarget::Part(id) => {
                self.push_back();
                self.selected_part = Some(id);
                self.show_detail(Detail::Part(id));
                Ok(Outcome::default())
            }
            crate::view::GraphTarget::Macro(index) => {
                self.view_state.macro_cursor = usize::from(index);
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
                Ok(Outcome::default())
            }
            crate::view::GraphTarget::Instrument(id) => {
                self.open_instrument(id).map(|()| Outcome::default())
            }
            crate::view::GraphTarget::Channel(ch) => {
                self.open_channel(ch).map(|()| Outcome::default())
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
            crate::view::GraphTarget::Channel(ChannelRef::Channel(cid)) => {
                self.open_graph_route_channel_picker(cid)
            }
            crate::view::GraphTarget::Effect(dev_id) => match self.effect(dev_id) {
                Some((ChannelRef::Channel(cid), _)) => self.open_graph_route_channel_picker(cid),
                _ => {
                    self.status = "Master inserts route directly to Master output".into();
                    Ok(Outcome::default())
                }
            },
            crate::view::GraphTarget::Instrument(inst_id) => {
                self.open_graph_route_instrument_picker(inst_id)
            }
            crate::view::GraphTarget::Channel(ChannelRef::Master) => {
                self.status = "Master is the final output bus".into();
                Ok(Outcome::default())
            }
            _ => {
                self.status =
                    "Select an Instrument, Channel, or Effect node to route output (o/r)".into();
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

    pub(crate) fn sync_bank_part_selection(&mut self) {
        let (lane_id, part_entry) = {
            let lanes = &self.doc.project().lanes;
            if lanes.is_empty() {
                return;
            }
            self.view_state.bank_lane_idx = self.view_state.bank_lane_idx.min(lanes.len() - 1);
            let lane = &lanes[self.view_state.bank_lane_idx];
            let entry = if lane.parts.is_empty() {
                self.view_state.bank_part_idx = 0;
                None
            } else {
                self.view_state.bank_part_idx =
                    self.view_state.bank_part_idx.min(lane.parts.len() - 1);
                Some(lane.parts[self.view_state.bank_part_idx])
            };
            (lane.id, entry)
        };
        self.selected_lane = Some(lane_id);
        if let Some(lp) = part_entry {
            self.selected_part = Some(lp.part);
            if let Some((pat, inst)) = self.part(lp.part).map(|p| (p.pattern, p.instrument)) {
                self.selected_pattern = Some(pat);
                self.selected_instrument = Some(inst);
            }
            if self.scope != EditScope::Definition {
                self.scope = EditScope::Definition;
            }
        }
        self.sync_view();
    }

    pub(super) fn bank_toggle_mode(&mut self) {
        self.view_state.bank_mode = match self.view_state.bank_mode {
            BankMode::Parts => BankMode::Material,
            BankMode::Material => BankMode::Parts,
        };
        self.status = match self.view_state.bank_mode {
            BankMode::Parts => {
                "Bank · Parts launchpad (hjkl move · Enter launch · v material)".into()
            }
            BankMode::Material => {
                "Bank · Material library (j/k select · Enter open · v parts)".into()
            }
        };
    }

    pub(super) fn bank_parts_empty_notice(&mut self) -> bool {
        if self.doc.project().lanes.is_empty() {
            self.status = "No lanes yet · press a or n to create a lane".into();
            true
        } else {
            false
        }
    }

    fn bank_parts_active_lane(&mut self) -> Option<(Id, Vec<LanePart>)> {
        if self.bank_parts_empty_notice() {
            return None;
        }
        let lane_count = self.doc.project().lanes.len();
        self.view_state.bank_lane_idx = self.view_state.bank_lane_idx.min(lane_count - 1);
        let lane = &self.doc.project().lanes[self.view_state.bank_lane_idx];
        Some((lane.id, lane.parts.clone()))
    }

    pub(super) fn bank_parts_step_lane(&mut self, delta: isize) {
        if self.bank_parts_empty_notice() {
            return;
        }
        let lane_count = self.doc.project().lanes.len();
        self.view_state.bank_lane_idx = self.view_state.bank_lane_idx.min(lane_count - 1);
        if delta > 0 {
            if self.view_state.bank_lane_idx + 1 < lane_count {
                self.view_state.bank_lane_idx += 1;
            }
        } else if delta < 0 {
            self.view_state.bank_lane_idx = self.view_state.bank_lane_idx.saturating_sub(1);
        }
        self.sync_bank_part_selection();
    }

    pub(super) fn bank_parts_step_part(&mut self, delta: isize) {
        let Some((_, parts)) = self.bank_parts_active_lane() else {
            return;
        };
        if delta > 0 {
            if !parts.is_empty() && self.view_state.bank_part_idx + 1 < parts.len() {
                self.view_state.bank_part_idx += 1;
            }
        } else if delta < 0 {
            self.view_state.bank_part_idx = self.view_state.bank_part_idx.saturating_sub(1);
        }
        self.sync_bank_part_selection();
    }

    pub(super) fn bank_parts_launch(&mut self, immediate: bool) -> Result<Outcome> {
        let Some((lane_id, parts)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        if let Some(&lp) = parts.get(
            self.view_state
                .bank_part_idx
                .min(parts.len().saturating_sub(1)),
        ) {
            let at = immediate.then_some(cadence_core::material::Boundary::Now);
            self.apply(Action::Launch {
                lane: lane_id,
                part: lp,
                at,
            })
        } else {
            self.status = "No parts on this lane · press a or n to add".into();
            Ok(Outcome::default())
        }
    }

    pub(super) fn bank_parts_add(&mut self) -> Result<Outcome> {
        if self.doc.project().lanes.is_empty() {
            return self.begin_workflow(WorkflowKind::Lane);
        }
        let lane_count = self.doc.project().lanes.len();
        self.view_state.bank_lane_idx = self.view_state.bank_lane_idx.min(lane_count - 1);
        let lane_id = self.doc.project().lanes[self.view_state.bank_lane_idx].id;
        self.open_bank_add_part_picker(lane_id)
    }

    pub(super) fn bank_parts_edit_part(&mut self) -> Result<Outcome> {
        let Some((lane_id, parts)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        if let Some(&lp) = parts.get(
            self.view_state
                .bank_part_idx
                .min(parts.len().saturating_sub(1)),
        ) {
            self.begin_workflow(WorkflowKind::EditLanePart {
                lane: lane_id,
                part: lp.part,
            })
        } else {
            self.status = "No part on this lane · press a to add".into();
            Ok(Outcome::default())
        }
    }

    pub(super) fn bank_parts_drop_part(&mut self) -> Result<Outcome> {
        let Some((lane_id, parts)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        if let Some(&lp) = parts.get(
            self.view_state
                .bank_part_idx
                .min(parts.len().saturating_sub(1)),
        ) {
            let res = self.apply(Action::DropLanePart {
                lane: lane_id,
                part: lp.part,
            });
            if res.is_ok() {
                self.sync_bank_part_selection();
            }
            res
        } else {
            self.status = "No part selected on this lane to drop".into();
            Ok(Outcome::default())
        }
    }

    pub(super) fn bank_parts_audition_part(&mut self) -> Result<Outcome> {
        let Some((_, parts)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        if let Some(&lp) = parts.get(
            self.view_state
                .bank_part_idx
                .min(parts.len().saturating_sub(1)),
        ) {
            if let Some(part) = self.part(lp.part) {
                let pat = part.pattern;
                if self.audition_pattern() == Some(pat) {
                    return self.stop_audition();
                }
                return self.start_audition(pat, None);
            }
        }
        Ok(Outcome::default())
    }

    pub(super) fn bank_parts_release_lane(&mut self) -> Result<Outcome> {
        let Some((lane_id, _)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.apply(Action::Release {
            lane: lane_id,
            at: None,
        })
    }

    pub(super) fn bank_parts_toggle_mute(&mut self) -> Result<Outcome> {
        let Some((lane_id, _)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.apply(Action::SetLaneMuted {
            lane: lane_id,
            muted: !self.effective_lane_muted(lane_id),
        })
    }

    pub(super) fn bank_parts_toggle_solo(&mut self) -> Result<Outcome> {
        let Some((lane_id, _)) = self.bank_parts_active_lane() else {
            return Ok(Outcome::default());
        };
        self.apply(Action::SetLaneSolo {
            lane: lane_id,
            solo: !self.effective_lane_solo(lane_id),
        })
    }
}
