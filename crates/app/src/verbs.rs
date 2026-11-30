//! Verbs on object decks. A placement's deck is a verb sheet: its properties
//! open with Enter, and single keys act on the placement. Every verb is one
//! undoable edit that changes only this placement; other uses of its pattern,
//! part and sound stay as they are.
use super::*;

/// What the replace picker swaps on a placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Replace {
    Pattern,
    Instrument,
}

impl App {
    pub(super) fn placement_replace(&mut self, id: Id) -> Result<Outcome> {
        let what = if matches!(
            self.selected_control().map(|c| c.target),
            Some(ControlTarget::Instrument(_))
        ) {
            Replace::Instrument
        } else {
            Replace::Pattern
        };
        self.open_replace(id, what)
    }

    pub(super) fn placement_audition(&mut self, id: Id) -> Result<Outcome> {
        let Some((_, placement)) = self.placement(id) else {
            return Ok(Outcome::default());
        };
        let Some(part) = self.part(placement.part) else {
            return Ok(Outcome::default());
        };
        let pattern = part.pattern;
        if self.audition_pattern() == Some(pattern) {
            self.stop_audition()
        } else {
            self.start_audition(pattern, None)
        }
    }

    pub(super) fn part_replace_or_rename(&mut self, id: Id) -> Result<Outcome> {
        match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Pattern(_)) => self.open_replace_part(id, Replace::Pattern),
            Some(ControlTarget::Instrument(_)) => self.open_replace_part(id, Replace::Instrument),
            Some(ControlTarget::Chain { pattern, .. }) => {
                Draft::edit(self.doc.project(), pattern).and_then(|d| self.begin_authoring(d))
            }
            // What the song sets is changed on the song.
            Some(ControlTarget::SongHarmony(_)) => {
                self.open_song_properties(crate::song_props::SongPropRow::Harmony, false);
                Ok(Outcome::default())
            }
            Some(ControlTarget::SongFeel) => {
                self.open_song_properties(crate::song_props::SongPropRow::Feel, false);
                Ok(Outcome::default())
            }
            _ => self.begin_workflow(WorkflowKind::RenamePart(id)),
        }
    }

    pub(super) fn part_add_transform(&mut self, id: Id) -> Result<Outcome> {
        let site = match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Chain { site, .. }) => site,
            _ => ChainSite::Part(id),
        };
        self.begin_wrap(site)
    }

    pub(super) fn part_unwrap_selected(&mut self) -> Option<Result<Outcome>> {
        match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Chain { site, .. }) => Some(self.apply(Action::Unwrap { site })),
            _ => None,
        }
    }

    /// Open the transform form for `site`: choose what to add between it and what it reads.
    pub(super) fn begin_wrap(&mut self, site: ChainSite) -> Result<Outcome> {
        let input = match site {
            ChainSite::Part(id) => self.part(id).context("Part missing")?.pattern,
            ChainSite::Pattern(id) => self
                .pattern(id)
                .and_then(|p| p.kind.main_source())
                .context("Pattern has no input")?,
        };
        let reader = match site {
            ChainSite::Part(id) => self.part(id).map(|p| p.name.clone()),
            ChainSite::Pattern(id) => self.pattern(id).map(|p| p.name.clone()),
        }
        .unwrap_or_default();
        self.begin_authoring(Draft::wrap(self.doc.project(), site, input, reader))
    }

    pub(super) fn clear_all_placement_exceptions(&mut self, id: Id) -> Result<Outcome> {
        let (lane, placement) = self.placement(id).context("Placement missing")?;
        if placement.exceptions.is_empty() {
            self.status = "Placement has no local exceptions to clear".into();
            return Ok(Outcome::default());
        }
        let lane_id = lane.id;
        let count = placement.exceptions.len();
        let mut updated = placement.clone();
        updated.exceptions.clear();
        self.commit(
            vec![self.put_placement(lane_id, updated)?],
            format!(
                "Cleared {count} local exception{} · u restores",
                if count == 1 { "" } else { "s" }
            ),
        )
    }

    /// Rebind an existing `Part`'s pattern or instrument in-place.
    pub(super) fn replace_on_part(
        &mut self,
        part_id: Id,
        what: Replace,
        with: Id,
    ) -> Result<Outcome> {
        let mut updated = self.part(part_id).context("Part missing")?.clone();
        let unchanged = match what {
            Replace::Pattern => updated.pattern == with,
            Replace::Instrument => updated.instrument == with,
        };
        if unchanged {
            self.status = "Part is already bound to that".into();
            return Ok(Outcome::default());
        }
        let label = match what {
            Replace::Pattern => {
                let pat_name = self.pattern(with).context("Pattern missing")?.name.clone();
                updated.pattern = with;
                format!("Rebound '{}' pattern → '{pat_name}'", updated.name)
            }
            Replace::Instrument => {
                let inst_name = self
                    .instrument(with)
                    .context("Instrument missing")?
                    .name
                    .clone();
                updated.instrument = with;
                format!("Rebound '{}' sound → '{inst_name}'", updated.name)
            }
        };
        let pat = updated.pattern;
        let inst = updated.instrument;
        let out = self.commit(vec![Edit::PutPart { part: updated }], label)?;
        self.selected_pattern = Some(pat);
        self.selected_instrument = Some(inst);
        self.sync_view();
        Ok(out)
    }

    /// Reorder an arrangement lane vertically by `delta` (`-1` up, `+1` down).
    pub(super) fn reorder_lane_by(&mut self, lane: Id, delta: isize) -> Result<Outcome> {
        let lanes = &self.doc.project().lanes;
        let Some(cur_idx) = lanes.iter().position(|l| l.id == lane) else {
            return Ok(Outcome::default());
        };
        let target_index =
            (cur_idx as isize + delta).clamp(0, lanes.len().saturating_sub(1) as isize) as usize;
        if target_index == cur_idx {
            return Ok(Outcome::default());
        }
        self.apply(Action::ReorderLane { lane, target_index })
    }

    /// Move a placement (or explicit silence block) or change its length, in steps
    /// (coalesced on repeat). Section and instance blocks may slide or resize into pickup
    /// or tail territory across `(0, song_steps)` (lifted from section-boundary clamping).
    pub(super) fn reshape_placement(
        &mut self,
        id: Id,
        shift: i64,
        resize: i64,
        coalesce: bool,
    ) -> Result<Outcome> {
        let block = self.block(id).context("Placement missing")?;
        let lane = block.lane;
        let home = block.home;
        let start = i64::from(block.start_step()) + shift;
        let length = i64::from(block.length_steps()) + resize;
        ensure!(
            length >= 4,
            "A placement is at least one beat (4 steps) long"
        );
        if let Some(placement) = block.as_play() {
            ensure!(
                placement.exceptions.iter().all(|e| e.step < length as u32),
                "Local exception lies past the shortened end"
            );
        }
        let end_step = start
            .checked_add(length)
            .context("Placement extends past arrangement bounds")?;
        if home == Home::Song || shift < 0 {
            ensure!(start >= 0, "The placement already starts at bar 1");
        }
        ensure!(end_step > 0, "Placement must end after bar 1");
        let start_i32 = i32::try_from(start).context("Placement start exceeds step bounds")?;
        let length_u32 = u32::try_from(length).context("Placement length exceeds step bounds")?;
        let end_bar = (end_step as usize).div_ceil(16).max(1);
        ensure!(
            end_bar <= cadence_core::material::MAX_BARS,
            "Placement cannot extend past the {}-bar arrangement limit",
            cadence_core::material::MAX_BARS
        );
        let within = self.placed_section_of(home);
        if let Some(placed) = &within {
            let local = start - i64::from(placed.start_step);
            ensure!(
                local.unsigned_abs() <= (cadence_core::material::MAX_BARS * 16) as u64,
                "Placement start exceeds arrangement bounds"
            );
        }
        let mut edits = Vec::new();
        if home == Home::Song && end_bar > self.doc.project().bars {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let what = self.block_label(&block);
        let label = match (&within, shift != 0) {
            (None, true) => format!(
                "Moved {what} → bar {} · step {}",
                start / 16 + 1,
                start % 16 + 1
            ),
            (Some(placed), true) => {
                let local = start - i64::from(placed.start_step);
                if local < 0 {
                    format!("Moved {what} → pickup {local} steps before {}", placed.name)
                } else {
                    format!(
                        "Moved {what} → its bar {} · step {}",
                        local / 16 + 1,
                        local % 16 + 1
                    )
                }
            }
            (_, false) => format!("Resized {what} → {length} steps"),
        };
        let edit = match block.kind {
            BlockKind::Play { mut placement, .. } => {
                placement.start_step = start_i32;
                placement.length_steps = length_u32;
                self.put_placement_in(home, lane, placement)?
            }
            BlockKind::Silence { id, .. } => self
                .doc
                .project()
                .put_silence(home, id, lane, start_i32, length_u32)
                .context("The section this silence block belongs to is gone")?,
        };
        edits.push(edit);
        let out = self.commit_coalesced(
            edits,
            label,
            document::CoalesceKey::PlacementShape(id),
            coalesce,
        )?;
        let audible_start = start.max(0) as u32;
        let audible_last = (end_step - 1).max(0) as u32;
        if shift != 0 {
            self.arrange_ui.step = audible_start;
        } else {
            self.arrange_ui.step = self.arrange_ui.step.clamp(audible_start, audible_last);
        }
        self.selected_placement = Some(id);
        Ok(out)
    }

    /// Move a placement vertically across arrangement lanes (`j`/`k` in `Mode::Edit`).
    pub(super) fn move_placement_lane(
        &mut self,
        id: Id,
        delta: isize,
        coalesce: bool,
    ) -> Result<Outcome> {
        let block = self.block(id).context("Placement missing")?;
        let cur_lane_id = block.lane;
        let lanes = &self.doc.project().lanes;
        let Some(cur_idx) = lanes.iter().position(|l| l.id == cur_lane_id) else {
            return Ok(Outcome::default());
        };
        let next_idx =
            (cur_idx as isize + delta).clamp(0, lanes.len().saturating_sub(1) as isize) as usize;
        if next_idx == cur_idx {
            return Ok(Outcome::default());
        }
        let target_lane_id = lanes[next_idx].id;
        let target_lane_name = lanes[next_idx].name.clone();
        let what = self.block_label(&block);
        let edit = match block.kind {
            BlockKind::Play { placement, .. } => self.put_placement(target_lane_id, placement)?,
            BlockKind::Silence {
                id,
                start_step,
                length_steps,
            } => self
                .doc
                .project()
                .put_silence(block.home, id, target_lane_id, start_step, length_steps)
                .context("The section this silence block belongs to is gone")?,
        };
        let out = self.commit_coalesced(
            vec![edit],
            format!("Moved {what} → {target_lane_name}"),
            document::CoalesceKey::PlacementShape(id),
            coalesce,
        )?;
        self.selected_lane = Some(target_lane_id);
        self.selected_placement = Some(id);
        Ok(out)
    }

    pub(super) fn delete_placement(&mut self, id: Id) -> Result<Outcome> {
        let block = self.block(id).context("Placement missing")?;
        let subject = match &block.kind {
            BlockKind::Play { placement, .. } => self.part_name(placement.part),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let status = match (block.home, self.placed_section_of(block.home)) {
            (Home::Instance(_), Some(placed)) => format!(
                "Removed this {}'s own {subject} · the section's plays here again · u restores it",
                placed.name
            ),
            (_, Some(placed)) => format!(
                "Removed {subject} from every {} · u restores it",
                placed.name
            ),
            (_, None) => "Deleted the placement · u restores it".into(),
        };
        let out = self.apply(Action::Edit {
            edit: Edit::RemovePlacement { id },
        })?;
        self.select_at_cursor();
        self.status = status;
        Ok(out)
    }

    /// Duplicate the focused Arrange placement immediately after its end bar on the same lane.
    pub(super) fn duplicate_selected_placement(&mut self) -> Result<Outcome> {
        let Some(id) = self.selected_placement else {
            self.status = "No placement under cursor · Enter places a part".into();
            return Ok(Outcome::default());
        };
        let block = self.block(id).context("Placement missing")?;
        let lane_id = block.lane;
        let home = block.home;
        let mut duplicated = block
            .as_play()
            .context("Cannot duplicate a silence block")?
            .clone();
        let start_step_i64 = i64::from(duplicated.start_step) + i64::from(duplicated.length_steps);
        let start_step = u32::try_from(start_step_i64)
            .ok()
            .context("Duplicated placement start is outside song bounds")?;
        let end_step = start_step
            .checked_add(duplicated.length_steps)
            .context("Duplicated placement extends past arrangement bounds")?;
        let end_bar = (end_step as usize).div_ceil(16).max(1);
        ensure!(
            end_bar <= cadence_core::material::MAX_BARS,
            "Cannot duplicate placement past the {}-bar arrangement limit",
            cadence_core::material::MAX_BARS
        );
        duplicated.id = self.doc.fresh_ids(1)?[0];
        duplicated.start_step = start_step as i32;
        let part_name = self
            .part(duplicated.part)
            .map_or("part", |p| p.name.as_str())
            .to_string();
        let mut edits = Vec::new();
        if end_bar > self.doc.project().bars {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let label = match self.placed_section_of(home) {
            None => format!("Duplicated '{part_name}' at bar {}", start_step / 16 + 1),
            Some(_) => format!("Duplicated {}", self.block_name(home, duplicated.part)),
        };
        edits.push(self.put_placement_in(home, lane_id, duplicated)?);
        let out = self.commit(edits, label)?;
        self.arrange_ui.step = start_step;
        self.selected_lane = Some(lane_id);
        self.select_at_cursor();
        Ok(out)
    }

    /// Point a placement at a part with a different pattern or sound,
    /// reusing a matching part or creating one.
    pub(super) fn replace_on_placement(
        &mut self,
        id: Id,
        what: Replace,
        with: Id,
    ) -> Result<Outcome> {
        let (lane, placement) = self.placement(id).context("Placement missing")?;
        let lane = lane.id;
        let mut placement = placement.clone();
        let current = self.part(placement.part).context("Part missing")?.clone();
        let mut wanted = current.clone();
        match what {
            Replace::Pattern => wanted.pattern = with,
            Replace::Instrument => wanted.instrument = with,
        }
        let existing = self.doc.project().parts.iter().find(|b| {
            b.pattern == wanted.pattern
                && b.instrument == wanted.instrument
                && b.transpose == wanted.transpose
                && b.velocity_scale == wanted.velocity_scale
                && b.parameter_links == wanted.parameter_links
        });
        let mut edits = Vec::new();
        placement.part = match existing {
            Some(part) => part.id,
            None => {
                wanted.id = self.doc.fresh_ids(1)?[0];
                let pattern = self
                    .pattern(wanted.pattern)
                    .map_or("Part", |p| p.name.as_str());
                let instrument = self
                    .instrument(wanted.instrument)
                    .map_or("sound", |i| i.name.as_str());
                wanted.name = crate::unique_name(
                    &format!("{pattern} · {instrument}"),
                    self.doc.project().parts.iter().map(|b| b.name.as_str()),
                    None,
                );
                let id = wanted.id;
                edits.push(Edit::PutPart { part: wanted });
                id
            }
        };
        if placement.part == current.id {
            self.status = "Already playing that".into();
            return Ok(Outcome::default());
        }
        edits.push(self.put_placement(lane, placement)?);
        self.apply(Action::Transaction { edits })
    }

    /// Give one placement its own fork of its pattern. The fork keeps its
    /// inputs, so edits to them still reach it.
    pub(super) fn fork_for_placement(&mut self, id: Id) -> Result<Outcome> {
        let (lane, placement) = self.placement(id).context("Placement missing")?;
        let lane = lane.id;
        let mut placement = placement.clone();
        let part = self.part(placement.part).context("Part missing")?.clone();
        let source = self.pattern(part.pattern).context("Pattern missing")?;
        let name = crate::unique_name(
            &format!("{} fork", source.name),
            self.doc.project().patterns.iter().map(|p| p.name.as_str()),
            None,
        );
        let ids = self.doc.fresh_ids(2)?;
        let (fork, bound) = (ids[0], ids[1]);
        let mut forked = part.clone();
        forked.id = bound;
        forked.pattern = fork;
        forked.name = crate::unique_name(
            &format!("{} fork", part.name),
            self.doc.project().parts.iter().map(|b| b.name.as_str()),
            None,
        );
        placement.part = bound;
        let out = self.apply(Action::Transaction {
            edits: vec![
                Edit::ForkPattern {
                    source: part.pattern,
                    id: fork,
                    name: name.clone(),
                },
                Edit::PutPart { part: forked },
                self.put_placement(lane, placement)?,
            ],
        })?;
        self.status = format!("This placement now plays {name}, a fork that keeps its inputs");
        Ok(out)
    }
}
