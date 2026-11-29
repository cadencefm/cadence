//! Song-level deck key handlers (`Take`, `Graph`, `Bank` launchpad).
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

    pub(super) fn handle_take_key(
        &mut self,
        key: KeyEvent,
        count: usize,
    ) -> Option<Result<Outcome>> {
        let total_bars = self
            .current_take()
            .map_or(0, |t| t.steps().div_ceil(16).max(1) as usize);
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => {
                self.takes.cursor_bar = self.takes.cursor_bar.saturating_sub(count);
                self.sync_take_visual_marks();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if total_bars > 0 {
                    self.takes.cursor_bar =
                        (self.takes.cursor_bar + count).min(total_bars.saturating_sub(1));
                }
                self.sync_take_visual_marks();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('v') => {
                if total_bars == 0 {
                    self.status = "No take to mark · tr arms take recording".into();
                    return Some(Ok(Outcome::default()));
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
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('x') => {
                self.takes.visual_anchor = None;
                self.takes.mark_start = None;
                self.takes.mark_end = None;
                self.status = "Cleared take range marks".into();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('X') => Some(self.request_discard_take()),
            KeyCode::Char('o') => {
                self.open_file_hub_for_take_load();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Enter => Some(self.keep_take_selection()),
            _ => None,
        }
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

    /// Move the shown graph's cursor with `h`/`j`/`k`/`l` or the arrows. Empty columns are
    /// stepped over.
    fn move_graph_cursor(&mut self, key: KeyEvent, count: usize) -> bool {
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
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => {
                for _ in 0..count {
                    *col = step_column(*col, -1);
                }
            }
            KeyCode::Char('l') | KeyCode::Right => {
                for _ in 0..count {
                    *col = step_column(*col, 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => *row = row.saturating_sub(count),
            KeyCode::Char('j') | KeyCode::Down => *row = row.saturating_add(count),
            _ => return false,
        }
        *col = (*col).min(last);
        *row = (*row).min(lengths.get(*col).map_or(0, |len| len.saturating_sub(1)));
        true
    }

    pub(super) fn handle_graph_key(
        &mut self,
        key: KeyEvent,
        count: usize,
    ) -> Option<Result<Outcome>> {
        if key.code == KeyCode::Char('v') {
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
            return Some(Ok(Outcome::default()));
        }
        if self.move_graph_cursor(key, count) {
            return Some(Ok(Outcome::default()));
        }
        match self.view_state.graph_mode {
            GraphMode::Signal => self.handle_signal_graph_key(key),
            GraphMode::Composition => self.handle_composition_graph_key(key),
        }
    }

    /// Composition Graph verbs: open a node, add a transform above it, remove it, edit it.
    fn handle_composition_graph_key(&mut self, key: KeyEvent) -> Option<Result<Outcome>> {
        use crate::view::CompositionTarget;
        let target = self.selected_composition_target()?;
        Some(match key.code {
            KeyCode::Enter => match target {
                CompositionTarget::Pattern(id) => {
                    self.select_pattern(id).map(|()| Outcome::default())
                }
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
            },
            KeyCode::Char('d') => match target {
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
            },
            KeyCode::Char('x') => match target {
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
            },
            KeyCode::Char('r') => match target {
                CompositionTarget::Pattern(id) => Draft::edit(self.doc.project(), id)
                    .and_then(|draft| self.begin_authoring(draft)),
                CompositionTarget::Part(id) => self.begin_workflow(WorkflowKind::RenamePart(id)),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Signal Graph verbs: open a node, route it, and add, edit or unlink its cables.
    fn handle_signal_graph_key(&mut self, key: KeyEvent) -> Option<Result<Outcome>> {
        match key.code {
            KeyCode::Enter => {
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
            KeyCode::Char('o' | 'r') => {
                let target = self.selected_graph_target()?;
                let res = match target {
                    crate::view::GraphTarget::Channel(ChannelRef::Channel(cid)) => {
                        self.open_graph_route_channel_picker(cid)
                    }
                    crate::view::GraphTarget::Effect(dev_id) => match self.effect(dev_id) {
                        Some((ChannelRef::Channel(cid), _)) => {
                            self.open_graph_route_channel_picker(cid)
                        }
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
                            "Select an Instrument, Channel, or Effect node to route output (o/r)"
                                .into();
                        Ok(Outcome::default())
                    }
                };
                Some(res)
            }
            KeyCode::Char('a') => Some(self.open_graph_add_picker()),
            KeyCode::Char('s') => Some(self.begin_workflow(WorkflowKind::Send)),
            KeyCode::Char('m') => Some(self.begin_workflow(WorkflowKind::Modulation)),
            KeyCode::Char('d') => Some(self.begin_workflow(WorkflowKind::Duck)),
            KeyCode::Char('e') => {
                let target = self.selected_graph_target()?;
                let editable = self.graph_editable_cables(target);
                let res = if editable.is_empty() {
                    self.status =
                        "No editable cables on node · s send · m mod · d duck · o route".into();
                    Ok(Outcome::default())
                } else if editable.len() == 1 {
                    self.edit_graph_cable(editable[0].0)
                } else {
                    self.open_graph_cable_picker("EDIT GRAPH CABLE".into(), editable, false)
                };
                Some(res)
            }
            KeyCode::Char('x') => {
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
            KeyCode::Char('X') => {
                let target = self.selected_graph_target()?;
                Some(self.unlink_all_graph_cables(target))
            }
            _ => None,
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

    pub(super) fn handle_bank_key(
        &mut self,
        key: KeyEvent,
        _count: usize,
    ) -> Option<Result<Outcome>> {
        if key.code == KeyCode::Char('v') {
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
            return Some(Ok(Outcome::default()));
        }
        if self.view_state.bank_mode != BankMode::Parts {
            return None;
        }
        let lane_count = self.doc.project().lanes.len();
        if lane_count == 0 {
            return match key.code {
                KeyCode::Char('a') => Some(self.begin_workflow(WorkflowKind::Lane)),
                KeyCode::Char(
                    'j' | 'k' | 'h' | 'l' | '0' | '$' | 'G' | 'x' | 'X' | 'r' | 'm' | 's' | 'A',
                )
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Enter => {
                    self.status = "No lanes yet · press a or n to create a lane".into();
                    Some(Ok(Outcome::default()))
                }
                _ => None,
            };
        }
        self.view_state.bank_lane_idx = self.view_state.bank_lane_idx.min(lane_count - 1);
        let lane_id = self.doc.project().lanes[self.view_state.bank_lane_idx].id;
        let parts = self.doc.project().lanes[self.view_state.bank_lane_idx]
            .parts
            .clone();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                if self.view_state.bank_lane_idx + 1 < lane_count {
                    self.view_state.bank_lane_idx += 1;
                }
                self.sync_bank_part_selection();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.view_state.bank_lane_idx = self.view_state.bank_lane_idx.saturating_sub(1);
                self.sync_bank_part_selection();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if !parts.is_empty() && self.view_state.bank_part_idx + 1 < parts.len() {
                    self.view_state.bank_part_idx += 1;
                }
                self.sync_bank_part_selection();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.view_state.bank_part_idx = self.view_state.bank_part_idx.saturating_sub(1);
                self.sync_bank_part_selection();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Enter => {
                if let Some(&lp) = parts.get(
                    self.view_state
                        .bank_part_idx
                        .min(parts.len().saturating_sub(1)),
                ) {
                    let at = key
                        .modifiers
                        .contains(KeyModifiers::SHIFT)
                        .then_some(cadence_core::material::Boundary::Now);
                    Some(self.apply(Action::Launch {
                        lane: lane_id,
                        part: lp,
                        at,
                    }))
                } else {
                    self.status = "No parts on this lane · press a or n to add".into();
                    Some(Ok(Outcome::default()))
                }
            }
            KeyCode::Char('a') => Some(self.open_bank_add_part_picker(lane_id)),
            KeyCode::Char('r') => {
                if let Some(&lp) = parts.get(
                    self.view_state
                        .bank_part_idx
                        .min(parts.len().saturating_sub(1)),
                ) {
                    Some(self.begin_workflow(WorkflowKind::EditLanePart {
                        lane: lane_id,
                        part: lp.part,
                    }))
                } else {
                    self.status = "No part on this lane · press a to add".into();
                    Some(Ok(Outcome::default()))
                }
            }
            KeyCode::Char('X') => {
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
                    Some(res)
                } else {
                    self.status = "No part selected on this lane to drop".into();
                    Some(Ok(Outcome::default()))
                }
            }
            KeyCode::Char('A') => {
                if let Some(&lp) = parts.get(
                    self.view_state
                        .bank_part_idx
                        .min(parts.len().saturating_sub(1)),
                ) {
                    if let Some(part) = self.part(lp.part) {
                        let pat = part.pattern;
                        if self.audition_pattern() == Some(pat) {
                            return Some(self.stop_audition());
                        }
                        return Some(self.start_audition(pat, None));
                    }
                }
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char('x') => Some(self.apply(Action::Release {
                lane: lane_id,
                at: None,
            })),
            KeyCode::Char('m') => Some(self.apply(Action::SetLaneMuted {
                lane: lane_id,
                muted: !self.effective_lane_muted(lane_id),
            })),
            KeyCode::Char('s') => Some(self.apply(Action::SetLaneSolo {
                lane: lane_id,
                solo: !self.effective_lane_solo(lane_id),
            })),
            _ => None,
        }
    }
}
