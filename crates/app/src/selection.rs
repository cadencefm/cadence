//! Multi-item marquee / box selection state and atomic multi-note, step-span, and
//! multi-placement mutations across the Pattern and Arrange decks.
use super::*;
use crate::editing::{
    insert_voice_into_step_events, remove_midis_from_step_events, step_voices_sorted_in_key,
};
use cadence_core::material::{PlayedKind, MAX_BARS};
use std::collections::{BTreeMap, BTreeSet, HashSet};

fn apply_sheet_edit_to_staging(staging: &mut Project, edit: &Edit) -> Result<()> {
    match edit {
        Edit::SetBars { bars } => staging.bars = (*bars).try_into()?,
        Edit::PutSection { section } => {
            if let Some(slot) = staging.sections.iter_mut().find(|s| s.id == section.id) {
                *slot = section.clone();
            }
        }
        Edit::PutInstance { instance } => {
            if let Some(slot) = staging.instances.iter_mut().find(|i| i.id == instance.id) {
                *slot = instance.clone();
            }
        }
        Edit::PutPlacement { lane, placement } => {
            for l in &mut staging.lanes {
                l.placements.retain(|p| p.id != placement.id);
            }
            if let Some(target) = staging.lanes.iter_mut().find(|l| l.id == *lane) {
                target.placements.push(placement.clone());
            }
        }
        _ => {}
    }
    Ok(())
}

/// One copied note voice relative to the selection's `(start_step, anchor_midi)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CopiedNoteVoice {
    pub rel_step: usize,
    pub midi: u8,
    pub offset: f32,
    pub velocity: f32,
    pub gate: f32,
    pub probability: f32,
    pub retrigger: u8,
}

/// One copied placement relative to the Arrange selection's `(anchor_lane_idx, anchor_step)`.
#[derive(Clone, Debug)]
pub(crate) struct CopiedPlacementItem {
    pub rel_lane_offset: isize,
    pub rel_step_offset: u32,
    pub placement: Placement,
}

/// Active multi-item / box selection state on the Pattern deck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatternSelection {
    pub node_id: Option<Id>,
    pub scope: Option<EditScope>,
    /// Selected `(step_index, midi)` pairs on Pattern `Notes`.
    pub selected_notes: BTreeSet<(usize, u8)>,
    /// Active 2D `(start_step..=end_step, min_midi..=max_midi)` box on Pattern `Notes`.
    pub note_box: Option<((usize, usize), (u8, u8))>,
    /// Anchor `(step_index, midi)` for `Shift + Left-Click` range extension on Pattern `Notes`.
    pub note_anchor: Option<(usize, u8)>,
    /// Target MIDI pitch from the most recent piano-roll cell click (or copied `anchor_midi`),
    /// driving pitch-transposing `Cmd/Ctrl+V` pastes (`target_midi - anchor_midi`).
    pub target_midi: Option<u8>,
    /// Active 1D `(start_step, end_step)` inclusive step range on `Rhythm`, `Values`, or `Notes`.
    pub step_range: Option<(usize, usize)>,
    /// Anchor step index for `Shift + Left-Click` range extension on `Rhythm` and `Values`.
    pub step_anchor: Option<usize>,
}

impl PatternSelection {
    #[inline]
    pub fn matches_context(&self, node_id: Option<Id>, scope: EditScope) -> bool {
        node_id.is_some() && self.node_id == node_id && self.scope == Some(scope)
    }

    #[inline]
    pub fn has_multi_selection(&self, node_id: Option<Id>, scope: EditScope) -> bool {
        self.matches_context(node_id, scope)
            && (!self.selected_notes.is_empty()
                || self.note_box.is_some()
                || self.step_range.is_some())
    }

    pub fn clear_multi(&mut self) {
        self.selected_notes.clear();
        self.note_box = None;
        self.step_range = None;
    }

    pub fn sync_context(&mut self, node_id: Option<Id>, scope: EditScope) {
        if !self.matches_context(node_id, scope) {
            self.node_id = node_id;
            self.scope = Some(scope);
            self.selected_notes.clear();
            self.note_box = None;
            self.note_anchor = None;
            self.target_midi = None;
            self.step_range = None;
            self.step_anchor = None;
        }
    }
}

/// Active multi-placement / cell box selection state on the Arrange deck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArrangeSelection {
    /// Selected playable/silence block IDs across lanes.
    pub selected_placements: BTreeSet<Id>,
    /// Active visible-row range `(start_row, end_row)` inclusive in `ArrangeDeckView.lanes`.
    pub box_rows: Option<(usize, usize)>,
    /// Active song-step range `(start_step, end_step)` inclusive.
    pub box_steps: Option<(u32, u32)>,
    /// Anchor `(row_idx, step)` for `Shift + Left-Click` range extension.
    pub anchor: Option<(usize, u32)>,
}

impl ArrangeSelection {
    #[inline]
    pub fn has_multi_selection(&self) -> bool {
        !self.selected_placements.is_empty() || self.box_rows.is_some() || self.box_steps.is_some()
    }

    pub fn clear_multi(&mut self) {
        self.selected_placements.clear();
        self.box_rows = None;
        self.box_steps = None;
    }
}

impl App {
    #[inline]
    pub fn has_pattern_multi_selection(&self) -> bool {
        self.view_state
            .pattern_selection
            .has_multi_selection(self.selected_node, self.workspace.pattern_scope())
    }

    #[inline]
    pub fn has_pattern_notes_multi_selection(&self) -> bool {
        self.view_state
            .pattern_selection
            .matches_context(self.selected_node, self.workspace.pattern_scope())
            && (!self.view_state.pattern_selection.selected_notes.is_empty()
                || self.view_state.pattern_selection.note_box.is_some())
    }

    #[inline]
    pub fn has_arrange_multi_selection(&self) -> bool {
        self.view_state.arrange_selection.has_multi_selection()
    }

    pub fn clear_pattern_multi_selection(&mut self) {
        self.view_state.pattern_selection.clear_multi();
    }

    pub fn clear_arrange_multi_selection(&mut self) {
        self.view_state.arrange_selection.clear_multi();
    }

    /// Record a plain piano-roll click at `(step, midi)`, collapsing any prior multi-selection
    /// and updating `(cursor, note_anchor, target_midi)` for transposing pastes.
    pub(crate) fn set_pattern_note_click_target(&mut self, step: usize, midi: u8) {
        let len = self.current_length().max(1);
        let clamped_step = step.min(len - 1);
        let clamped_midi = midi.min(127);
        self.view_state
            .pattern_selection
            .sync_context(self.selected_node, self.workspace.pattern_scope());
        self.view_state.pattern_selection.clear_multi();
        self.view_state.pattern_selection.note_anchor = Some((clamped_step, clamped_midi));
        self.view_state.pattern_selection.step_anchor = Some(clamped_step);
        self.view_state.pattern_selection.target_midi = Some(clamped_midi);
    }

    /// Record a plain step click on Pattern `Rhythm` or `Values`, collapsing any prior span selection.
    pub(crate) fn set_pattern_step_click_target(&mut self, step: usize) {
        let len = self.current_length().max(1);
        let clamped_step = step.min(len - 1);
        self.view_state
            .pattern_selection
            .sync_context(self.selected_node, self.workspace.pattern_scope());
        self.view_state.pattern_selection.clear_multi();
        self.view_state.pattern_selection.step_anchor = Some(clamped_step);
    }

    /// Record a plain cell/placement click on Arrange, collapsing any prior multi-selection.
    pub(crate) fn set_arrange_click_target(&mut self, lane_id: Option<Id>, step: u32) {
        self.view_state.arrange_selection.clear_multi();
        let groups = self.arrange_visible_groups();
        let row_idx = lane_id
            .or(self.selected_lane)
            .and_then(|lid| groups.iter().position(|g| g.lane_ids.contains(&lid)))
            .unwrap_or(0);
        self.view_state.arrange_selection.anchor = Some((row_idx, step));
    }

    /// Select all notes inside `(start_step..=end_step, min_midi..=max_midi)` on Pattern `Notes`.
    pub(crate) fn select_pattern_notes_box(
        &mut self,
        start_step: usize,
        end_step: usize,
        min_midi: u8,
        max_midi: u8,
    ) {
        let Some(node_id) = self.selected_node else {
            return;
        };
        let len = self.current_length().max(1);
        let s0 = start_step.min(end_step).min(len - 1);
        let s1 = start_step.max(end_step).min(len - 1);
        let m0 = min_midi.min(max_midi).min(127);
        let m1 = min_midi.max(max_midi).min(127);

        let (root_midi, scale_vec) = {
            let (r, s) = self.editing_key();
            (r, s.to_vec())
        };
        let mut notes = BTreeSet::new();
        for step in s0..=s1 {
            if let Ok(NodeValue::Notes(events)) =
                self.value_of(Some(node_id), self.workspace.pattern_scope(), step)
            {
                for v in step_voices_sorted_in_key(root_midi, &scale_vec, &events) {
                    if v.midi >= m0 && v.midi <= m1 {
                        notes.insert((step, v.midi));
                    }
                }
            }
        }

        let count = notes.len();
        self.view_state
            .pattern_selection
            .sync_context(Some(node_id), self.workspace.pattern_scope());
        self.view_state.pattern_selection.selected_notes = notes;
        self.view_state.pattern_selection.note_box = Some(((s0, s1), (m0, m1)));
        self.view_state.pattern_selection.step_range = Some((s0, s1));
        self.workspace.pattern_state_mut().cursor = s0;
        self.clamp_note_voice();
        self.status = format!(
            "Selected {count} note{} (steps {}–{})",
            if count == 1 { "" } else { "s" },
            s0 + 1,
            s1 + 1
        );
    }

    /// Extend Pattern `Notes` box selection from the current anchor/cursor to `(step, midi)`.
    pub(crate) fn extend_pattern_note_selection(&mut self, step: usize, midi: u8) {
        self.view_state
            .pattern_selection
            .sync_context(self.selected_node, self.workspace.pattern_scope());
        let fallback_midi = self
            .current_notes()
            .ok()
            .and_then(|evs| {
                let (r, s) = self.editing_key();
                let voices = step_voices_sorted_in_key(r, s, &evs);
                voices
                    .get(self.note_voice)
                    .or_else(|| voices.first())
                    .map(|v| v.midi)
            })
            .unwrap_or(midi);
        let anchor = self
            .view_state
            .pattern_selection
            .note_anchor
            .unwrap_or((self.workspace.pattern_state().cursor, fallback_midi));
        self.view_state.pattern_selection.note_anchor = Some(anchor);
        self.select_pattern_notes_box(anchor.0, step, anchor.1, midi);
    }

    /// Select a 1D step span `start_step..=end_step` on Pattern `Rhythm` or `Values`.
    pub(crate) fn select_pattern_step_range(&mut self, start_step: usize, end_step: usize) {
        let Some(node_id) = self.selected_node else {
            return;
        };
        let len = self.current_length().max(1);
        let s0 = start_step.min(end_step).min(len - 1);
        let s1 = start_step.max(end_step).min(len - 1);
        self.view_state
            .pattern_selection
            .sync_context(Some(node_id), self.workspace.pattern_scope());
        self.view_state.pattern_selection.selected_notes.clear();
        self.view_state.pattern_selection.note_box = None;
        self.view_state.pattern_selection.step_range = Some((s0, s1));
        self.workspace.pattern_state_mut().cursor = s0;
        let span = s1 - s0 + 1;
        self.status = format!(
            "Selected {span} step{} ({}–{})",
            if span == 1 { "" } else { "s" },
            s0 + 1,
            s1 + 1
        );
    }

    /// Extend Pattern 1D step selection from the current anchor/cursor to `step`.
    pub(crate) fn extend_pattern_step_selection(&mut self, step: usize) {
        self.view_state
            .pattern_selection
            .sync_context(self.selected_node, self.workspace.pattern_scope());
        let anchor = self
            .view_state
            .pattern_selection
            .step_anchor
            .unwrap_or(self.workspace.pattern_state().cursor);
        self.view_state.pattern_selection.step_anchor = Some(anchor);
        self.select_pattern_step_range(anchor, step);
    }

    /// Select all placements intersecting visible rows `start_row..=end_row` and `start_step..=end_step`.
    pub(crate) fn select_arrange_box(
        &mut self,
        start_row: usize,
        end_row: usize,
        start_step: u32,
        end_step: u32,
    ) {
        let groups = self.arrange_visible_groups();
        if groups.is_empty() {
            return;
        }
        let max_row = groups.len() - 1;
        let r0 = start_row.min(end_row).min(max_row);
        let r1 = start_row.max(end_row).min(max_row);
        let s0 = start_step.min(end_step);
        let s1 = start_step.max(end_step);

        let sheets = self.doc.project().sheets();
        let mut selected = BTreeSet::new();
        let mut first_hit: Option<(Id, Id, u32)> = None;
        for group in &groups[r0..=r1] {
            for &lane_id in &group.lane_ids {
                for played in sheets.lane(lane_id) {
                    let block_start = played.from;
                    let block_end = played.until;
                    if block_start <= s1 && block_end > s0 {
                        let id = played.id();
                        selected.insert(id);
                        if first_hit.is_none() {
                            first_hit = Some((lane_id, id, block_start));
                        }
                    }
                }
            }
        }

        let count = selected.len();
        self.view_state.arrange_selection.selected_placements = selected;
        self.view_state.arrange_selection.box_rows = Some((r0, r1));
        self.view_state.arrange_selection.box_steps = Some((s0, s1));
        if let Some((lane_id, pid, bstart)) = first_hit {
            self.selected_lane = Some(lane_id);
            self.selected_placement = Some(pid);
            self.arrange_ui.step = bstart;
        } else if let Some(group) = groups.get(r0) {
            self.selected_lane = Some(group.primary_lane_id);
            self.arrange_ui.step = s0;
        }
        self.status = format!(
            "Selected {count} placement{}",
            if count == 1 { "" } else { "s" }
        );
    }

    /// Extend Arrange box selection from the current anchor/cursor to `(lane_id, start_step..=end_step)`.
    pub(crate) fn extend_arrange_selection(&mut self, lane_id: Id, start_step: u32, end_step: u32) {
        let groups = self.arrange_visible_groups();
        if groups.is_empty() {
            return;
        }
        let target_row = groups
            .iter()
            .position(|g| g.lane_ids.contains(&lane_id))
            .unwrap_or(0);
        let cur_row = self
            .selected_lane
            .and_then(|lid| groups.iter().position(|g| g.lane_ids.contains(&lid)))
            .unwrap_or(target_row);
        let anchor = self
            .view_state
            .arrange_selection
            .anchor
            .unwrap_or((cur_row, self.arrange_ui.step));
        self.view_state.arrange_selection.anchor = Some(anchor);
        let s0 = anchor.1.min(start_step).min(end_step);
        let s1 = anchor.1.max(start_step).max(end_step);
        self.select_arrange_box(anchor.0, target_row, s0, s1);
    }

    /// Visually select all notes/steps in the focused Pattern node (`Cmd/Ctrl+A`).
    pub(crate) fn select_all_pattern_visual(&mut self) -> Result<()> {
        let node_id = self.selected_node.context("Select a node")?;
        let len = self.current_length().max(1);
        let is_notes = matches!(self.workspace.pattern_scope(), EditScope::Placement(_))
            || matches!(self.doc.project().node_type(node_id), Ok(NodeType::Notes));
        if is_notes {
            self.select_pattern_notes_box(0, len - 1, 0, 127);
            if let Some((&(min_s, _), &(max_s, _))) = self
                .view_state
                .pattern_selection
                .selected_notes
                .first()
                .zip(self.view_state.pattern_selection.selected_notes.last())
            {
                let min_m = self
                    .view_state
                    .pattern_selection
                    .selected_notes
                    .iter()
                    .map(|(_, m)| *m)
                    .min()
                    .unwrap_or(0);
                let max_m = self
                    .view_state
                    .pattern_selection
                    .selected_notes
                    .iter()
                    .map(|(_, m)| *m)
                    .max()
                    .unwrap_or(127);
                self.view_state.pattern_selection.note_box = Some(((0, len - 1), (min_m, max_m)));
                let _ = (min_s, max_s);
            }
        } else {
            self.select_pattern_step_range(0, len - 1);
        }
        Ok(())
    }

    /// Visually select all placements in the current Arrange view (`Cmd/Ctrl+A`).
    pub(crate) fn select_all_arrange_visual(&mut self) {
        let groups = self.arrange_visible_groups();
        if groups.is_empty() {
            return;
        }
        let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
        self.select_arrange_box(0, groups.len() - 1, 0, max_step);
    }

    /// Build a 2D pitch-filtered `NotesBox` clipboard payload from the active Pattern `Notes` selection.
    pub(crate) fn build_selected_notes_box_clip(
        &mut self,
    ) -> Result<(usize, u8, Vec<CopiedNoteVoice>)> {
        let node_id = self.selected_node.context("Select a note node")?;
        let len = self.current_length().max(1);
        let selected = self.view_state.pattern_selection.selected_notes.clone();
        let (s0, s1) = self
            .view_state
            .pattern_selection
            .note_box
            .map(|(sr, _)| sr)
            .or(self.view_state.pattern_selection.step_range)
            .or_else(|| {
                let min_s = selected.iter().map(|(s, _)| *s).min()?;
                let max_s = selected.iter().map(|(s, _)| *s).max()?;
                Some((min_s, max_s))
            })
            .context("Select notes first")?;
        let s0 = s0.min(len - 1);
        let s1 = s1.max(s0).min(len - 1);
        let span = s1 - s0 + 1;

        let (root_midi, scale_vec) = {
            let (r, s) = self.editing_key();
            (r, s.to_vec())
        };
        let mut voices = Vec::new();
        for step in s0..=s1 {
            if let Ok(NodeValue::Notes(events)) =
                self.value_of(Some(node_id), self.workspace.pattern_scope(), step)
            {
                for v in step_voices_sorted_in_key(root_midi, &scale_vec, &events) {
                    if selected.contains(&(step, v.midi)) {
                        voices.push(CopiedNoteVoice {
                            rel_step: step - s0,
                            midi: v.midi,
                            offset: v.offset,
                            velocity: v.velocity,
                            gate: v.gate,
                            probability: v.probability,
                            retrigger: v.retrigger,
                        });
                    }
                }
            }
        }
        let anchor_midi = voices
            .iter()
            .map(|v| v.midi)
            .min()
            .or_else(|| {
                self.view_state
                    .pattern_selection
                    .note_box
                    .map(|(_, (m0, _))| m0)
            })
            .unwrap_or(60);
        self.view_state.pattern_selection.target_midi = Some(anchor_midi);
        Ok((span, anchor_midi, voices))
    }

    /// Build a multi-lane `Placements` clipboard payload from the active Arrange selection.
    pub(crate) fn build_selected_placements_clip(&self) -> Result<(u32, Vec<CopiedPlacementItem>)> {
        let project = self.doc.project();
        let selected = &self.view_state.arrange_selection.selected_placements;
        ensure!(!selected.is_empty(), "Select one or more placements first");

        let mut raw: Vec<(usize, u32, Placement)> = Vec::new();
        let sheets = project.sheets();
        let mut seen = HashSet::new();
        for (lane_idx, lane) in project.lanes.iter().enumerate() {
            for played in sheets.lane(lane.id) {
                if let PlayedKind::Play(p) = &played.kind {
                    if selected.contains(&p.id) && seen.insert(p.id) {
                        let mut cloned = p.as_ref().clone();
                        cloned.start_step = played.from as i32;
                        cloned.length_steps = played.until.saturating_sub(played.from);
                        raw.push((lane_idx, played.from, cloned));
                    }
                }
            }
        }
        if raw.is_empty() {
            for &id in selected {
                if let Some(block) = self.block(id) {
                    if let (Some(lane_idx), Some(play)) = (
                        project.lanes.iter().position(|l| l.id == block.lane),
                        block.as_play(),
                    ) {
                        let mut cloned = play.clone();
                        let bstart = block.start_step().max(0) as u32;
                        cloned.start_step = block.start_step();
                        cloned.length_steps = block.length_steps();
                        raw.push((lane_idx, bstart, cloned));
                    }
                }
            }
        }
        ensure!(
            !raw.is_empty(),
            "Select at least one playable placement to copy"
        );

        let anchor_lane = raw.iter().map(|(l, _, _)| *l).min().unwrap_or(0);
        let anchor_step = raw.iter().map(|(_, s, _)| *s).min().unwrap_or(0);
        let max_end = raw
            .iter()
            .map(|(_, s, p)| s.saturating_add(p.length_steps))
            .max()
            .unwrap_or(anchor_step);
        let span_steps = max_end.saturating_sub(anchor_step).max(1);

        let items = raw
            .into_iter()
            .map(|(lane_idx, start_step, placement)| CopiedPlacementItem {
                rel_lane_offset: lane_idx as isize - anchor_lane as isize,
                rel_step_offset: start_step.saturating_sub(anchor_step),
                placement,
            })
            .collect();
        Ok((span_steps, items))
    }

    /// Delete all selected items in the active Pattern multi-selection in 1 atomic undo commit.
    pub(crate) fn delete_pattern_multi_selection(&mut self) -> Result<Outcome> {
        let node_id = self.selected_node.context("Select a node")?;
        if self.has_pattern_notes_multi_selection() {
            ensure!(
                self.can_edit_current_node_notes(),
                "Open a literal note source, variation, or local occurrence first"
            );
            let selected = self.view_state.pattern_selection.selected_notes.clone();
            if selected.is_empty() {
                self.clear_pattern_multi_selection();
                self.status = "Cleared empty note selection".into();
                return Ok(Outcome::default());
            }
            let mut by_step: BTreeMap<usize, BTreeSet<u8>> = BTreeMap::new();
            for (step, midi) in selected {
                by_step.entry(step).or_default().insert(midi);
            }
            let (root_midi, scale_vec) = {
                let (r, s) = self.editing_key();
                (r, s.to_vec())
            };
            let mut edits = Vec::new();
            let mut removed_count = 0usize;
            for (step, midis) in by_step {
                let mut events = self.notes_at_step_for_edit(step)?;
                let removed =
                    remove_midis_from_step_events(root_midi, &scale_vec, &mut events, &midis);
                if !removed.is_empty() {
                    removed_count += removed.len();
                    edits.push(self.edits_for_notes_at_step(step, events)?);
                }
            }
            self.clear_pattern_multi_selection();
            if edits.is_empty() {
                return Ok(Outcome::default());
            }
            let out = self.commit_material(
                edits,
                format!(
                    "Deleted {removed_count} selected note{}",
                    if removed_count == 1 { "" } else { "s" }
                ),
            )?;
            self.clamp_note_voice();
            return Ok(out);
        }

        let Some((s0, s1)) = self.view_state.pattern_selection.step_range else {
            return Ok(Outcome::default());
        };
        ensure!(
            self.workspace.pattern_scope() == EditScope::Definition,
            "Switch to Definition scope to clear rhythm/value spans"
        );
        let node = self.node(node_id).context("Node missing")?.clone();
        match &node.body {
            NodeBody::Rhythm { steps } => {
                let len = steps.len().max(1);
                let start = s0.min(len - 1);
                let end = s1.min(len - 1).max(start);
                let edits: Vec<Edit> = (start..=end)
                    .filter(|&st| steps.get(st).copied().unwrap_or(false))
                    .map(|step| Edit::SetRhythm {
                        node: node_id,
                        step,
                        active: false,
                    })
                    .collect();
                self.clear_pattern_multi_selection();
                if edits.is_empty() {
                    self.status = "Selected rhythm steps already clear".into();
                    return Ok(Outcome::default());
                }
                let cleared = edits.len();
                self.commit_material(
                    edits,
                    format!(
                        "Cleared {cleared} rhythm hit{}",
                        if cleared == 1 { "" } else { "s" }
                    ),
                )
            }
            NodeBody::Values { points, period, .. } => {
                let len = (*period as usize).max(1);
                let start = s0.min(len - 1) as u32;
                let end = s1.min(len - 1).max(start as usize) as u32;
                let edits: Vec<Edit> = points
                    .iter()
                    .filter(|p| p.step >= start && p.step <= end)
                    .map(|p| Edit::SetValue {
                        node: node_id,
                        step: p.step,
                        value: None,
                    })
                    .collect();
                self.clear_pattern_multi_selection();
                if edits.is_empty() {
                    self.status = "No value breakpoints inside selected span".into();
                    return Ok(Outcome::default());
                }
                let cleared = edits.len();
                self.commit_material(
                    edits,
                    format!(
                        "Deleted {cleared} value point{}",
                        if cleared == 1 { "" } else { "s" }
                    ),
                )
            }
            _ => bail!("Select a literal Notes, Rhythm, or Values node to delete span"),
        }
    }

    /// Duplicate the active Pattern multi-selection immediately after `end_step + 1`
    /// and advance selection to the duplicate in 1 atomic undo commit (`D`).
    pub(crate) fn duplicate_pattern_multi_selection(&mut self) -> Result<Outcome> {
        let node_id = self.selected_node.context("Select a node")?;
        let len = self.current_length().max(1);

        if self.has_pattern_notes_multi_selection() {
            ensure!(
                self.can_edit_current_node_notes(),
                "Open a literal note source, variation, or local occurrence first"
            );
            let (span, _, voices) = self.build_selected_notes_box_clip()?;
            ensure!(!voices.is_empty(), "No selected notes to duplicate");
            let (_, s1) = self
                .view_state
                .pattern_selection
                .note_box
                .map(|(sr, _)| sr)
                .or(self.view_state.pattern_selection.step_range)
                .unwrap_or((
                    self.workspace.pattern_state().cursor,
                    self.workspace.pattern_state().cursor + span.saturating_sub(1),
                ));
            let dest_start = s1 + 1;
            ensure!(
                dest_start < len,
                "Selection reaches the end of the {len}-step pattern"
            );
            return self.paste_notes_box_at(dest_start, 0, span, &voices, "Duplicated");
        }

        let Some((s0, s1)) = self.view_state.pattern_selection.step_range else {
            return Ok(Outcome::default());
        };
        ensure!(
            self.workspace.pattern_scope() == EditScope::Definition,
            "Switch to Definition scope to duplicate rhythm/value spans"
        );
        let start = s0.min(len - 1);
        let end = s1.min(len - 1).max(start);
        let span = end - start + 1;
        let dest_start = end + 1;
        ensure!(
            dest_start < len,
            "Selection reaches the end of the {len}-step pattern"
        );
        let dest_end = (dest_start + span - 1).min(len - 1);

        let node = self.node(node_id).context("Node missing")?.clone();
        match &node.body {
            NodeBody::Rhythm { steps } => {
                let edits: Vec<Edit> = (0..=(dest_end - dest_start))
                    .map(|off| Edit::SetRhythm {
                        node: node_id,
                        step: dest_start + off,
                        active: steps.get(start + off).copied().unwrap_or(false),
                    })
                    .collect();
                let count = edits.len();
                let out = self.commit_material(
                    edits,
                    format!("Duplicated {count} rhythm steps → step {}", dest_start + 1),
                )?;
                self.select_pattern_step_range(dest_start, dest_end);
                Ok(out)
            }
            NodeBody::Values { points, period, .. } => {
                let start_u32 = start as u32;
                let end_u32 = end as u32;
                let dest_start_u32 = dest_start as u32;
                let dest_end_u32 = dest_end as u32;
                let mut edits = Vec::new();
                let mut written = HashSet::new();
                for p in points
                    .iter()
                    .filter(|p| p.step >= start_u32 && p.step <= end_u32)
                {
                    let dst = dest_start_u32 + (p.step - start_u32);
                    if dst < *period {
                        written.insert(dst);
                        edits.push(Edit::SetValue {
                            node: node_id,
                            step: dst,
                            value: Some(p.value),
                        });
                    }
                }
                if written.is_empty() {
                    let NodeValue::Value(val) = self.resolve_node(node_id, start as i64)? else {
                        bail!("Expected scalar value");
                    };
                    written.insert(dest_start_u32);
                    edits.push(Edit::SetValue {
                        node: node_id,
                        step: dest_start_u32,
                        value: Some(val),
                    });
                }
                for old in points {
                    if old.step >= dest_start_u32
                        && old.step <= dest_end_u32
                        && !written.contains(&old.step)
                    {
                        edits.push(Edit::SetValue {
                            node: node_id,
                            step: old.step,
                            value: None,
                        });
                    }
                }
                let out = self.commit_material(
                    edits,
                    format!(
                        "Duplicated {} value point{} → step {}",
                        written.len(),
                        if written.len() == 1 { "" } else { "s" },
                        dest_start + 1
                    ),
                )?;
                self.select_pattern_step_range(dest_start, dest_end);
                Ok(out)
            }
            _ => bail!("Select a literal Rhythm or Values node to duplicate span"),
        }
    }

    /// Shared atomic writer for pasting or duplicating a `NotesBox` at `dest_start`
    /// with semitone transposition `delta_midi` (clamped to `0..=127`).
    pub(crate) fn paste_notes_box_at(
        &mut self,
        dest_start: usize,
        delta_midi: i16,
        span: usize,
        voices: &[CopiedNoteVoice],
        verb: &str,
    ) -> Result<Outcome> {
        ensure!(
            self.can_edit_current_node_notes(),
            "Open a literal note source, variation, or local occurrence first"
        );
        let len = self.current_length().max(1);
        let start = dest_start.min(len - 1);
        let mut by_step: BTreeMap<usize, Vec<(u8, CopiedNoteVoice)>> = BTreeMap::new();
        for &v in voices {
            let dst_step = start + v.rel_step;
            if dst_step >= len {
                continue;
            }
            let dst_midi = (i16::from(v.midi) + delta_midi).clamp(0, 127) as u8;
            by_step.entry(dst_step).or_default().push((dst_midi, v));
        }
        ensure!(!by_step.is_empty(), "Nothing fits at step {}", start + 1);

        let mut edits = Vec::new();
        let mut new_selected = BTreeSet::new();
        for (dst_step, step_voices) in by_step {
            let mut dst_events = self.notes_at_step_for_edit(dst_step)?;
            self.workspace.pattern_state_mut().cursor = dst_step;
            let (step_root, step_scale) = {
                let (r, s) = self.editing_key();
                (r, s.to_vec())
            };
            for (dst_midi, v) in step_voices {
                let new_pitch = self.pitch_for_midi(dst_midi);
                let resolved_midi = new_pitch.midi(step_root, &step_scale);
                let _ = insert_voice_into_step_events(
                    step_root,
                    &step_scale,
                    &mut dst_events,
                    dst_step,
                    new_pitch,
                    resolved_midi,
                    v.offset,
                    v.velocity,
                    v.gate,
                    v.probability,
                    v.retrigger,
                );
                new_selected.insert((dst_step, resolved_midi));
            }
            edits.push(self.edits_for_notes_at_step(dst_step, dst_events)?);
        }
        self.workspace.pattern_state_mut().cursor = start;

        let written_count = new_selected.len();
        let out = self.commit_material(
            edits,
            format!(
                "{verb} {written_count} note{} at step {}",
                if written_count == 1 { "" } else { "s" },
                start + 1
            ),
        )?;

        let end_step = (start + span.saturating_sub(1)).min(len - 1);
        let min_m = new_selected.iter().map(|(_, m)| *m).min().unwrap_or(0);
        let max_m = new_selected.iter().map(|(_, m)| *m).max().unwrap_or(127);
        self.view_state
            .pattern_selection
            .sync_context(self.selected_node, self.workspace.pattern_scope());
        self.view_state.pattern_selection.selected_notes = new_selected;
        self.view_state.pattern_selection.note_box = Some(((start, end_step), (min_m, max_m)));
        self.view_state.pattern_selection.step_range = Some((start, end_step));
        self.clamp_note_voice();
        Ok(out)
    }

    /// Batch-move (`duplicate = false`, coalesced) or batch-duplicate (`duplicate = true`)
    /// all currently multi-selected Pattern notes by `(delta_step, delta_midi)`.
    pub(crate) fn move_or_duplicate_selected_pattern_notes(
        &mut self,
        delta_step: isize,
        delta_midi: i16,
        duplicate: bool,
        coalesce_key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        self.suspend_follow();
        if !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        let selected = self.view_state.pattern_selection.selected_notes.clone();
        if selected.is_empty() {
            return Ok(Outcome::default());
        }
        let len = self.current_length().max(1);
        let min_s = selected.iter().map(|(s, _)| *s).min().unwrap_or(0) as isize;
        let max_s = selected.iter().map(|(s, _)| *s).max().unwrap_or(0) as isize;
        let min_m = selected.iter().map(|(_, m)| *m).min().unwrap_or(0) as i16;
        let max_m = selected.iter().map(|(_, m)| *m).max().unwrap_or(0) as i16;

        let clamped_ds = delta_step.clamp(-min_s, (len as isize - 1) - max_s);
        let clamped_dm = delta_midi.clamp(-min_m, 127 - max_m);
        if clamped_ds == 0 && clamped_dm == 0 {
            return Ok(Outcome::default());
        }

        let (root_midi, scale_vec) = {
            let (r, s) = self.editing_key();
            (r, s.to_vec())
        };

        let mut src_by_step: BTreeMap<usize, BTreeSet<u8>> = BTreeMap::new();
        for &(s, m) in &selected {
            src_by_step.entry(s).or_default().insert(m);
        }

        let mut step_buffers: BTreeMap<usize, Vec<NoteEvent>> = BTreeMap::new();
        let mut extracted: Vec<(usize, u8, editing::StepVoiceInfo)> = Vec::new();
        for (src_step, midis) in src_by_step {
            let mut events = self.notes_at_step_for_edit(src_step)?;
            if duplicate {
                for v in step_voices_sorted_in_key(root_midi, &scale_vec, &events) {
                    if midis.contains(&v.midi) {
                        let dst_step = (src_step as isize + clamped_ds) as usize;
                        let dst_midi = (i16::from(v.midi) + clamped_dm) as u8;
                        extracted.push((dst_step, dst_midi, v));
                    }
                }
            } else {
                let removed =
                    remove_midis_from_step_events(root_midi, &scale_vec, &mut events, &midis);
                for v in removed {
                    let dst_step = (src_step as isize + clamped_ds) as usize;
                    let dst_midi = (i16::from(v.midi) + clamped_dm) as u8;
                    extracted.push((dst_step, dst_midi, v));
                }
                step_buffers.insert(src_step, events);
            }
        }

        if extracted.is_empty() {
            return Ok(Outcome::default());
        }

        let saved_cursor = self.workspace.pattern_state().cursor;
        let mut new_selected = BTreeSet::new();
        for (dst_step, dst_midi, v) in extracted {
            self.workspace.pattern_state_mut().cursor = dst_step;
            let (step_root, step_scale) = {
                let (r, s) = self.editing_key();
                (r, s.to_vec())
            };
            let new_pitch = self.pitch_for_midi(dst_midi);
            let resolved_midi = new_pitch.midi(step_root, &step_scale);
            let dst_events = match step_buffers.entry(dst_step) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(self.notes_at_step_for_edit(dst_step)?)
                }
            };
            let _ = insert_voice_into_step_events(
                step_root,
                &step_scale,
                dst_events,
                dst_step,
                new_pitch,
                resolved_midi,
                v.offset,
                v.velocity,
                v.gate,
                v.probability,
                v.retrigger,
            );
            new_selected.insert((dst_step, resolved_midi));
        }
        self.workspace.pattern_state_mut().cursor = saved_cursor;

        let mut edits = Vec::with_capacity(step_buffers.len());
        for (step, events) in step_buffers {
            edits.push(self.edits_for_notes_at_step(step, events)?);
        }

        let count = new_selected.len();
        let label = if duplicate {
            format!(
                "Duplicated {count} note{}",
                if count == 1 { "" } else { "s" }
            )
        } else {
            format!("Moved {count} note{}", if count == 1 { "" } else { "s" })
        };
        let out = match coalesce_key {
            Some(key) => self.commit_coalesced(edits, label, key, true)?,
            None => self.commit_material(edits, label)?,
        };

        let new_min_s = new_selected.iter().map(|(s, _)| *s).min().unwrap_or(0);
        let new_max_s = new_selected.iter().map(|(s, _)| *s).max().unwrap_or(0);
        let new_min_m = new_selected.iter().map(|(_, m)| *m).min().unwrap_or(0);
        let new_max_m = new_selected.iter().map(|(_, m)| *m).max().unwrap_or(127);
        self.workspace.pattern_state_mut().cursor = new_min_s;
        self.view_state.pattern_selection.selected_notes = new_selected;
        self.view_state.pattern_selection.note_box =
            Some(((new_min_s, new_max_s), (new_min_m, new_max_m)));
        self.view_state.pattern_selection.step_range = Some((new_min_s, new_max_s));
        self.clamp_note_voice();
        Ok(out)
    }

    /// Delete all placements in the active Arrange multi-selection in 1 atomic undo commit.
    pub(crate) fn delete_arrange_multi_selection(&mut self) -> Result<Outcome> {
        let ids: Vec<Id> = self
            .view_state
            .arrange_selection
            .selected_placements
            .iter()
            .copied()
            .filter(|&id| self.block(id).is_some())
            .collect();
        self.clear_arrange_multi_selection();
        if ids.is_empty() {
            self.status = "Cleared empty arrangement selection".into();
            return Ok(Outcome::default());
        }
        let count = ids.len();
        let edits: Vec<Edit> = ids
            .into_iter()
            .map(|id| Edit::RemovePlacement { id })
            .collect();
        let out = self.commit(
            edits,
            format!(
                "Deleted {count} selected placement{}",
                if count == 1 { "" } else { "s" }
            ),
        )?;
        self.select_at_cursor();
        Ok(out)
    }

    /// Duplicate all placements in the active Arrange multi-selection immediately after
    /// the selection's bounding span in 1 atomic undo commit (`D`).
    pub(crate) fn duplicate_arrange_multi_selection(&mut self) -> Result<Outcome> {
        let (span_steps, items) = self.build_selected_placements_clip()?;
        let project = self.doc.project();
        let selected = &self.view_state.arrange_selection.selected_placements;
        let mut min_lane = usize::MAX;
        let mut min_step = u32::MAX;
        for &id in selected {
            if let Some(block) = self.block(id) {
                if block.as_play().is_some() {
                    if let Some(li) = project.lanes.iter().position(|l| l.id == block.lane) {
                        min_lane = min_lane.min(li);
                        min_step = min_step.min(block.start_step().max(0) as u32);
                    }
                }
            }
        }
        ensure!(
            min_lane < usize::MAX && min_step < u32::MAX,
            "Select at least one playable placement to duplicate"
        );
        let dest_step = min_step
            .checked_add(span_steps)
            .context("Duplicated placements extend past arrangement bounds")?;
        self.paste_placements_group_at(min_lane, dest_step, &items, "Duplicated")
    }

    /// Shared atomic writer for pasting or duplicating a `Clip::Placements` group
    /// anchored at `(target_lane_idx, target_step)`.
    pub(crate) fn paste_placements_group_at(
        &mut self,
        target_lane_idx: usize,
        target_step: u32,
        items: &[CopiedPlacementItem],
        verb: &str,
    ) -> Result<Outcome> {
        let lane_ids: Vec<Id> = self.doc.project().lanes.iter().map(|l| l.id).collect();
        ensure!(!lane_ids.is_empty(), "Create a lane first");
        let bar_map = self.doc.project().bar_map();

        let mut planned: Vec<(Id, Placement)> = Vec::new();
        let mut max_end_bar = self.doc.project().bars.get();
        for item in items {
            let dst_lane_isize = target_lane_idx as isize + item.rel_lane_offset;
            if dst_lane_isize < 0 || (dst_lane_isize as usize) >= lane_ids.len() {
                continue;
            }
            let lane_id = lane_ids[dst_lane_isize as usize];
            let dst_start = target_step
                .checked_add(item.rel_step_offset)
                .context("Pasted placement extends past arrangement bounds")?;
            let dst_end = dst_start
                .checked_add(item.placement.length_steps)
                .context("Pasted placement extends past arrangement bounds")?;
            let end_bar = bar_map.bars_covering(u64::from(dst_end));
            ensure!(
                end_bar <= MAX_BARS,
                "Cannot paste placements past the {MAX_BARS}-bar arrangement limit"
            );
            max_end_bar = max_end_bar.max(end_bar);
            let mut pl = item.placement.clone();
            pl.start_step = dst_start as i32;
            planned.push((lane_id, pl));
        }
        ensure!(
            !planned.is_empty(),
            "No placements in clipboard fit on the target lanes"
        );

        let fresh = self.doc.fresh_ids(planned.len())?;
        let mut staging = self.doc.project().clone();
        let mut edits = Vec::with_capacity(planned.len() + 1);
        if max_end_bar > staging.bars.get() {
            let set_bars = Edit::SetBars { bars: max_end_bar };
            apply_sheet_edit_to_staging(&mut staging, &set_bars)?;
            edits.push(set_bars);
        }
        let mut new_selected = BTreeSet::new();
        let mut min_step = u32::MAX;
        let mut max_step = 0u32;
        let mut first_pair: Option<(Id, Id, u32)> = None;
        for ((lane_id, mut pl), new_id) in planned.into_iter().zip(fresh) {
            pl.id = new_id;
            let s = pl.start_step.max(0) as u32;
            let e = s.saturating_add(pl.length_steps);
            min_step = min_step.min(s);
            max_step = max_step.max(e);
            if first_pair.is_none() {
                first_pair = Some((lane_id, new_id, s));
            }
            new_selected.insert(new_id);
            let view_inst = staging.instance_at(u64::from(s)).map(|(inst, _)| inst.id);
            let home = staging
                .sheets()
                .at(lane_id, u64::from(s))
                .and_then(|played| staging.block(played.id(), view_inst))
                .map_or(Home::Song, |b| b.home);
            let edit = staging
                .put_block(home, lane_id, pl)
                .context("The section this block belongs to is gone")?;
            apply_sheet_edit_to_staging(&mut staging, &edit)?;
            edits.push(edit);
        }

        let count = new_selected.len();
        let out = self.commit(
            edits,
            format!(
                "{verb} {count} placement{}",
                if count == 1 { "" } else { "s" }
            ),
        )?;

        self.view_state.arrange_selection.selected_placements = new_selected;
        if min_step <= max_step {
            self.view_state.arrange_selection.box_steps =
                Some((min_step, max_step.saturating_sub(1)));
        }
        if let Some((lid, pid, s)) = first_pair {
            self.selected_lane = Some(lid);
            self.selected_placement = Some(pid);
            self.arrange_ui.step = s;
        }
        Ok(out)
    }

    /// Move (`duplicate = false`, coalesced) or duplicate (`duplicate = true`) a multi-selected
    /// group of Arrange placements `(placement_id, orig_lane_idx, orig_start_step)` by `(delta_lane, delta_steps)`.
    pub(crate) fn move_or_duplicate_arrange_group(
        &mut self,
        items: &[(Id, usize, u32)],
        delta_lane: isize,
        delta_steps: i64,
        duplicate: bool,
        coalesce_key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        if items.is_empty() {
            return Ok(Outcome::default());
        }
        self.suspend_follow();
        let lane_ids: Vec<Id> = self.doc.project().lanes.iter().map(|l| l.id).collect();
        if lane_ids.is_empty() {
            return Ok(Outcome::default());
        }

        let min_l = items.iter().map(|(_, l, _)| *l).min().unwrap_or(0) as isize;
        let max_l = items.iter().map(|(_, l, _)| *l).max().unwrap_or(0) as isize;
        let min_s = items
            .iter()
            .map(|(_, _, s)| i64::from(*s))
            .min()
            .unwrap_or(0);
        let clamped_dl = delta_lane.clamp(-min_l, (lane_ids.len() as isize - 1) - max_l);
        let clamped_ds = delta_steps.max(-min_s);

        if duplicate {
            let anchor_lane = min_l as usize;
            let anchor_step = min_s as u32;
            let mut copied = Vec::with_capacity(items.len());
            for &(pid, orig_lane, orig_step) in items {
                if let Some(block) = self.block(pid) {
                    if let Some(play) = block.as_play() {
                        let mut pl = play.clone();
                        pl.length_steps = block.length_steps();
                        copied.push(CopiedPlacementItem {
                            rel_lane_offset: orig_lane as isize - anchor_lane as isize,
                            rel_step_offset: orig_step.saturating_sub(anchor_step),
                            placement: pl,
                        });
                    }
                }
            }
            let dst_lane = (anchor_lane as isize + clamped_dl) as usize;
            let dst_step = (i64::from(anchor_step) + clamped_ds).max(0) as u32;
            return self.paste_placements_group_at(dst_lane, dst_step, &copied, "Duplicated");
        }

        let bar_map = self.doc.project().bar_map();
        let mut staging = self.doc.project().clone();
        let mut max_end_bar = staging.bars.get();
        let mut edits = Vec::new();
        let mut first_moved: Option<(Id, Id, u32)> = None;
        let mut min_dst_step = u32::MAX;
        let mut max_dst_end = 0u32;

        for &(pid, orig_lane, orig_step) in items {
            let view_inst = staging
                .instance_at(u64::from(orig_step))
                .map(|(inst, _)| inst.id);
            let Some(block) = staging.block(pid, view_inst) else {
                continue;
            };
            let dst_lane_idx = (orig_lane as isize + clamped_dl) as usize;
            let dst_lane = lane_ids[dst_lane_idx];
            let dst_start = (i64::from(orig_step) + clamped_ds).max(0);
            let length = i64::from(block.length_steps());
            let end_step = dst_start + length;
            let end_bar = bar_map.bars_covering(end_step as u64);
            ensure!(
                end_bar <= MAX_BARS,
                "Placement cannot extend past the {MAX_BARS}-bar arrangement limit"
            );
            if block.home == Home::Song {
                max_end_bar = max_end_bar.max(end_bar);
            }
            let start_i32 = i32::try_from(dst_start).context("Placement start out of bounds")?;
            let length_u32 = block.length_steps();
            let s_u32 = dst_start as u32;
            min_dst_step = min_dst_step.min(s_u32);
            max_dst_end = max_dst_end.max(s_u32.saturating_add(length_u32));
            if first_moved.is_none() {
                first_moved = Some((dst_lane, pid, s_u32));
            }
            if block.lane == dst_lane && block.start_step() == start_i32 {
                continue;
            }
            let edit = match block.kind {
                BlockKind::Play { mut placement, .. } => {
                    placement.start_step = start_i32;
                    placement.length_steps = length_u32;
                    staging
                        .put_block(block.home, dst_lane, placement)
                        .context("The section this block belongs to is gone")?
                }
                BlockKind::Silence { id, .. } => staging
                    .put_silence(block.home, id, dst_lane, start_i32, length_u32)
                    .context("Silence section missing")?,
            };
            apply_sheet_edit_to_staging(&mut staging, &edit)?;
            edits.push(edit);
        }

        if edits.is_empty() {
            return Ok(Outcome::default());
        }
        let moved_count = edits.len();
        if max_end_bar > self.doc.project().bars.get() {
            edits.insert(0, Edit::SetBars { bars: max_end_bar });
        }
        let label = format!(
            "Moved {moved_count} placement{}",
            if moved_count == 1 { "" } else { "s" }
        );
        let out = match coalesce_key {
            Some(key) => self.commit_coalesced(edits, label, key, true)?,
            None => self.commit(edits, label)?,
        };
        if min_dst_step <= max_dst_end {
            self.view_state.arrange_selection.box_steps =
                Some((min_dst_step, max_dst_end.saturating_sub(1)));
        }
        if let Some((lid, pid, s)) = first_moved {
            self.selected_lane = Some(lid);
            self.selected_placement = Some(pid);
            self.arrange_ui.step = s;
        }
        Ok(out)
    }
}
