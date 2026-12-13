//! Selected material and Score groups are planned against the authored
//! document. Selection changes follow successful publication.
use crate::editing::{
    insert_voice_into_step_events, remove_midis_from_step_events, step_voices_sorted_in_key,
};
use crate::selection::{pitch_bounds, CopiedNoteVoice, CopiedPlacementItem};
use crate::workspace::MaterialRange;
use crate::*;
use cadence_core::material::{SheetEdits, MAX_BARS};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Copy)]
pub(crate) enum GroupOperation {
    Move,
    Duplicate,
}

pub(crate) enum SelectionEdit {
    DeleteMaterial,
    DeletePlacements,
    DuplicateMaterial,
    DuplicatePlacements,
    Notes {
        delta_step: isize,
        delta_midi: i16,
        operation: GroupOperation,
    },
    Placements {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
        operation: GroupOperation,
    },
}

impl SelectionEdit {
    pub(super) fn execute(self, app: &mut App) -> Result<Outcome> {
        app.on_authored_song(|app| match self {
            Self::DeleteMaterial => app.delete_pattern_multi_selection(),
            Self::DeletePlacements => app.delete_arrange_multi_selection(),
            Self::DuplicateMaterial => app.duplicate_pattern_multi_selection(),
            Self::DuplicatePlacements => app.duplicate_arrange_multi_selection(),
            Self::Notes {
                delta_step,
                delta_midi,
                operation,
            } => app.shift_notes(delta_step, delta_midi, operation),
            Self::Placements {
                items,
                delta_lane,
                delta_steps,
                operation,
            } => app.shift_placements(&items, delta_lane, delta_steps, operation),
        })
    }
}

impl App {
    pub(super) fn delete_pattern_multi_selection(&mut self) -> Result<Outcome> {
        let node_id = self.selected_node().context("Select a node")?;
        if self.has_pattern_notes_multi_selection() {
            ensure!(
                self.can_edit_current_node_notes(),
                "Open a literal note source, variation, or local occurrence first"
            );
            let selected = self.pattern_selection().selected_notes.clone();
            if selected.is_empty() {
                self.clear_pattern_multi_selection();
                self.set_status("Cleared empty note selection");
                return Ok(Outcome::default());
            }
            let mut by_step: BTreeMap<usize, BTreeSet<u8>> = BTreeMap::new();
            for (step, midi) in selected {
                by_step.entry(step).or_default().insert(midi);
            }
            let mut edits = Vec::new();
            let mut removed_count = 0usize;
            for (step, midis) in by_step {
                let mut events = self.notes_at_step_for_edit(step)?;
                let (root_midi, scale) = self.editing_key_at(step);
                let removed = remove_midis_from_step_events(root_midi, scale, &mut events, &midis);
                if !removed.is_empty() {
                    removed_count += removed.len();
                    edits.push(self.edits_for_notes_at_step(step, events)?);
                }
            }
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
            self.clear_pattern_multi_selection();
            self.clamp_note_voice();
            return Ok(out);
        }

        let Some((s0, s1)) = self.pattern_selection().step_range else {
            return Ok(Outcome::default());
        };
        ensure!(
            self.scope() == EditScope::Definition,
            "Switch to Definition scope to clear rhythm/value spans"
        );
        let node = self.node(node_id).context("Node missing")?.clone();
        let result = match &node.body {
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
                if edits.is_empty() {
                    self.set_status("Selected rhythm steps already clear");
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
                if edits.is_empty() {
                    self.set_status("No value breakpoints inside selected span");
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
        }?;
        self.clear_pattern_multi_selection();
        Ok(result)
    }

    /// Duplicate the active Pattern multi-selection immediately after `end_step + 1`
    /// and advance selection to the duplicate in 1 atomic undo commit (`D`).
    fn duplicate_pattern_multi_selection(&mut self) -> Result<Outcome> {
        let node_id = self.selected_node().context("Select a node")?;
        let len = self.current_length().max(1);

        if self.has_pattern_notes_multi_selection() {
            ensure!(
                self.can_edit_current_node_notes(),
                "Open a literal note source, variation, or local occurrence first"
            );
            let (span, _, voices) = self.build_selected_notes_box_clip()?;
            ensure!(!voices.is_empty(), "No selected notes to duplicate");
            let (_, s1) = self
                .pattern_selection()
                .note_box
                .map(|(sr, _)| sr)
                .or(self.pattern_selection().step_range)
                .unwrap_or((self.cursor(), self.cursor() + span.saturating_sub(1)));
            let dest_start = s1 + 1;
            ensure!(
                dest_start < len,
                "Selection reaches the end of the {len}-step pattern"
            );
            return self.paste_notes_box_at(dest_start, 0, span, &voices, "Duplicated");
        }

        let Some((s0, s1)) = self.pattern_selection().step_range else {
            return Ok(Outcome::default());
        };
        ensure!(
            self.scope() == EditScope::Definition,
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
                self.select_material_range(MaterialRange::Steps(dest_start, dest_end));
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
                self.select_material_range(MaterialRange::Steps(dest_start, dest_end));
                Ok(out)
            }
            _ => bail!("Select a literal Rhythm or Values node to duplicate span"),
        }
    }

    /// Shared atomic writer for pasting or duplicating a `NotesBox` at `dest_start`
    /// with semitone transposition `delta_midi` (clamped to `0..=127`).
    pub(super) fn paste_notes_box_at(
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
            let (step_root, step_scale) = self.editing_key_at(dst_step);
            for (dst_midi, v) in step_voices {
                let new_pitch = self.pitch_for_midi_at(dst_step, dst_midi);

                let resolved_midi = insert_voice_into_step_events(
                    step_root,
                    step_scale,
                    &mut dst_events,
                    dst_step,
                    new_pitch,
                    v.properties,
                );
                new_selected.insert((dst_step, resolved_midi));
            }
            edits.push(self.edits_for_notes_at_step(dst_step, dst_events)?);
        }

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
        self.editor.select_written_notes(
            self.playback.project(),
            new_selected,
            (start, end_step),
            None,
        );
        Ok(out)
    }

    /// Batch-move (`duplicate = false`, coalesced) or batch-duplicate (`duplicate = true`)
    /// all currently multi-selected Pattern notes by `(delta_step, delta_midi)`.
    fn shift_notes(
        &mut self,
        delta_step: isize,
        delta_midi: i16,
        operation: GroupOperation,
    ) -> Result<Outcome> {
        let duplicate = matches!(operation, GroupOperation::Duplicate);
        let coalesce_key = (!duplicate).then(|| self.input().drag().group_key());
        self.suspend_follow();
        if !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        let selected = self.pattern_selection().selected_notes.clone();
        let len = self.current_length().max(1);
        let Some((&(min_s, _), &(max_s, _))) = selected.first().zip(selected.last()) else {
            return Ok(Outcome::default());
        };
        ensure!(max_s < len, "The selection extends beyond the material");
        let (min_s, max_s) = (min_s as isize, max_s as isize);
        let (low, high) = pitch_bounds(&selected).context("Select notes first")?;
        let (min_m, max_m) = (i16::from(low), i16::from(high));
        let clamped_ds = delta_step.clamp(-min_s, (len as isize - 1) - max_s);
        let clamped_dm = delta_midi.clamp(-min_m, 127 - max_m);
        if clamped_ds == 0 && clamped_dm == 0 {
            return Ok(Outcome::default());
        }

        let mut src_by_step: BTreeMap<usize, BTreeSet<u8>> = BTreeMap::new();
        for &(s, m) in &selected {
            src_by_step.entry(s).or_default().insert(m);
        }

        let mut step_buffers: BTreeMap<usize, Vec<NoteEvent>> = BTreeMap::new();
        let mut extracted: Vec<(usize, u8, editing::StepVoiceInfo)> = Vec::new();
        for (src_step, midis) in src_by_step {
            let mut events = self.notes_at_step_for_edit(src_step)?;
            let (root_midi, scale) = self.editing_key_at(src_step);
            if duplicate {
                for v in step_voices_sorted_in_key(root_midi, scale, &events) {
                    if midis.contains(&v.midi) {
                        let dst_step = (src_step as isize + clamped_ds) as usize;
                        let dst_midi = (i16::from(v.midi) + clamped_dm) as u8;
                        extracted.push((dst_step, dst_midi, v));
                    }
                }
            } else {
                let removed = remove_midis_from_step_events(root_midi, scale, &mut events, &midis);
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

        let mut new_selected = BTreeSet::new();
        for (dst_step, dst_midi, v) in extracted {
            let (step_root, step_scale) = self.editing_key_at(dst_step);
            let new_pitch = self.pitch_for_midi_at(dst_step, dst_midi);
            let dst_events = match step_buffers.entry(dst_step) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(self.notes_at_step_for_edit(dst_step)?)
                }
            };
            // Only departures have been removed from the buffers. If one new cell
            // is occupied, keep the whole selection at its last valid position.
            if !duplicate
                && !new_selected.contains(&(dst_step, dst_midi))
                && dst_events.iter().any(|event| {
                    editing::event_contains_midi(event, step_root, step_scale, dst_midi)
                })
            {
                return Ok(Outcome::default());
            }
            let resolved_midi = insert_voice_into_step_events(
                step_root,
                step_scale,
                dst_events,
                dst_step,
                new_pitch,
                v.properties,
            );
            new_selected.insert((dst_step, resolved_midi));
        }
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

        if let Some((&(first, _), &(last, _))) = new_selected.first().zip(new_selected.last()) {
            self.editor.select_written_notes(
                self.playback.project(),
                new_selected,
                (first, last),
                None,
            );
        }
        Ok(out)
    }

    /// Delete all placements in the active Arrange multi-selection in 1 atomic undo commit.
    pub(super) fn delete_arrange_multi_selection(&mut self) -> Result<Outcome> {
        let ids: Vec<Id> = self
            .arrange_selection()
            .blocks(self.project())
            .map(|block| block.id())
            .collect();
        if ids.is_empty() {
            self.set_status("Cleared empty arrangement selection");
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
        self.clear_arrange_multi_selection();
        self.select_at_cursor();
        Ok(out)
    }

    /// Duplicate all placements in the active Arrange multi-selection immediately after
    /// the selection's bounding span in 1 atomic undo commit (`D`).
    fn duplicate_arrange_multi_selection(&mut self) -> Result<Outcome> {
        let (span_steps, items) = self.build_selected_placements_clip()?;
        let project = self.project();
        let mut min_lane = usize::MAX;
        let mut min_step = u32::MAX;
        for block in self
            .arrange_selection()
            .blocks(project)
            .filter(|b| b.as_play().is_some())
        {
            if let Some(li) = project.lanes.iter().position(|l| l.id == block.lane) {
                min_lane = min_lane.min(li);
                min_step = min_step.min(block.start_step().max(0) as u32);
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
    pub(super) fn paste_placements_group_at(
        &mut self,
        target_lane_idx: usize,
        target_step: u32,
        items: &[CopiedPlacementItem],
        verb: &str,
    ) -> Result<Outcome> {
        let lane_ids: Vec<Id> = self.project().lanes.iter().map(|l| l.id).collect();
        ensure!(!lane_ids.is_empty(), "Create a lane first");
        let bar_map = self.project().bar_map();

        let mut planned: Vec<(Id, Placement)> = Vec::new();
        let mut max_end_bar = self.project().bars.get();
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

        let fresh = self.document().fresh_ids(planned.len())?;
        let mut plan = SheetEdits::new(self.project());
        plan.extend_to(max_end_bar)?;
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
            plan.paste(lane_id, pl)?;
        }
        let edits = plan.into_edits();

        let count = new_selected.len();
        let out = self.commit(
            edits,
            format!(
                "{verb} {count} placement{}",
                if count == 1 { "" } else { "s" }
            ),
        )?;

        self.editor.focus_written_range(
            self.playback.project(),
            Some(new_selected),
            (min_step, max_step),
            first_pair,
        );
        Ok(out)
    }

    /// Move (`duplicate = false`, coalesced) or duplicate (`duplicate = true`) a multi-selected
    /// group of Arrange placements `(placement_id, orig_lane_idx, orig_start_step)` by `(delta_lane, delta_steps)`.
    fn shift_placements(
        &mut self,
        items: &[(Id, usize, u32)],
        delta_lane: isize,
        delta_steps: i64,
        operation: GroupOperation,
    ) -> Result<Outcome> {
        let duplicate = matches!(operation, GroupOperation::Duplicate);
        let coalesce_key = (!duplicate).then(|| self.input().drag().group_key());
        if items.is_empty() {
            return Ok(Outcome::default());
        }
        self.suspend_follow();
        let lane_ids: Vec<Id> = self.project().lanes.iter().map(|l| l.id).collect();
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
        ensure!(
            max_l < lane_ids.len() as isize,
            "The selected lane is no longer available"
        );
        let clamped_dl = delta_lane.clamp(-min_l, (lane_ids.len() as isize - 1) - max_l);
        let clamped_ds = delta_steps.max(-min_s);

        if duplicate {
            let anchor_lane = min_l as usize;
            let anchor_step = min_s as u32;
            let mut copied = Vec::with_capacity(items.len());
            for &(pid, orig_lane, orig_step) in items {
                if let Some(block) =
                    self.arrange_selection()
                        .block_at(self.project(), pid, orig_step)
                {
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
            let dst_step = u32::try_from(i64::from(anchor_step).saturating_add(clamped_ds))
                .context("Placement start out of bounds")?;
            return self.paste_placements_group_at(dst_lane, dst_step, &copied, "Duplicated");
        }

        let bar_map = self.project().bar_map();
        let mut plan = SheetEdits::new(self.project());
        let mut max_end_bar = self.project().bars.get();
        let mut first_moved: Option<(Id, Id, u32)> = None;
        let mut min_dst_step = u32::MAX;
        let mut max_dst_end = 0u32;

        for &(pid, orig_lane, orig_step) in items {
            let block = self
                .arrange_selection()
                .block_at(self.project(), pid, orig_step)
                .context("The selected occurrence is no longer available")?;
            let dst_lane_idx = (orig_lane as isize + clamped_dl) as usize;
            let dst_lane = lane_ids[dst_lane_idx];
            let dst_start = i64::from(orig_step)
                .checked_add(clamped_ds)
                .context("Placement start out of bounds")?
                .max(0);
            let length = i64::from(block.length_steps());
            let end_step = dst_start
                .checked_add(length)
                .context("Placement end out of bounds")?;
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
            plan.move_block(block, dst_lane, start_i32)?;
        }
        let mut edits = plan.into_edits();
        if edits.is_empty() {
            return Ok(Outcome::default());
        }
        let moved_count = edits.len();
        if max_end_bar > self.project().bars.get() {
            edits.insert(0, Edit::SetBars { bars: max_end_bar });
        }
        let label = format!(
            "Moved {moved_count} placement{}",
            if moved_count == 1 { "" } else { "s" }
        );
        let out = self.commit_score_group(edits, label, coalesce_key)?;
        self.editor.focus_written_range(
            self.playback.project(),
            None,
            (min_dst_step, max_dst_end),
            first_moved,
        );
        Ok(out)
    }
}
