//! Verbs on object decks. A placement or lane deck is a verb sheet: its properties
//! open with Enter, and single keys act on the placement, lane, or chain. Every verb is one
//! undoable edit with explicit scope.
use super::*;

/// What the replace picker swaps on a placement or lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Replace {
    Node,
    Instrument,
}

impl App {
    pub(super) fn placement_replace(&mut self, id: Id) -> Result<Outcome> {
        match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Instrument(_)) => self.open_replace(id, Replace::Instrument),
            Some(ControlTarget::Chain { node, .. }) => {
                Draft::edit(self.doc.project(), node).and_then(|d| self.begin_authoring(d))
            }
            Some(ControlTarget::SongHarmony(_)) => {
                self.open_song_properties(crate::song_props::SongPropRow::Harmony, false);
                Ok(Outcome::default())
            }
            Some(ControlTarget::SongFeel) => {
                self.open_song_properties(crate::song_props::SongPropRow::Feel, false);
                Ok(Outcome::default())
            }
            _ => self.open_replace(id, Replace::Node),
        }
    }

    pub(super) fn placement_audition(&mut self, id: Id) -> Result<Outcome> {
        let Some((lane, placement)) = self.placement(id) else {
            return Ok(Outcome::default());
        };
        let node = placement.node;
        let instrument = lane.instrument;
        if self.audition_node() == Some(node) {
            self.stop_audition()
        } else {
            self.start_audition_on(node, instrument, None)
        }
    }

    pub(super) fn lane_replace_or_rename(&mut self, id: Id) -> Result<Outcome> {
        match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Instrument(_)) => self.open_replace_lane_instrument(id),
            Some(ControlTarget::Chain { node, .. }) => {
                Draft::edit(self.doc.project(), node).and_then(|d| self.begin_authoring(d))
            }
            Some(ControlTarget::SongHarmony(_)) => {
                self.open_song_properties(crate::song_props::SongPropRow::Harmony, false);
                Ok(Outcome::default())
            }
            Some(ControlTarget::SongFeel) => {
                self.open_song_properties(crate::song_props::SongPropRow::Feel, false);
                Ok(Outcome::default())
            }
            _ => self.begin_workflow(WorkflowKind::RenameLane(id)),
        }
    }

    pub(super) fn placement_add_transform(&mut self, id: Id) -> Result<Outcome> {
        let site = match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Chain { site, .. }) => site,
            _ => ChainSite::Placement(id),
        };
        self.begin_wrap(site)
    }

    pub(super) fn lane_add_transform(&mut self, id: Id) -> Result<Outcome> {
        if let Some(ControlTarget::Chain { site, .. }) = self.selected_control().map(|c| c.target) {
            return self.begin_wrap(site);
        }
        if let Some(pid) = self
            .selected_placement
            .filter(|&pid| self.placement(pid).is_some_and(|(l, _)| l.id == id))
        {
            return self.begin_wrap(ChainSite::Placement(pid));
        }
        if self.lane(id).is_some_and(|l| !l.launch.is_empty()) {
            return self.begin_wrap(ChainSite::Launch { lane: id, slot: 0 });
        }
        if let Some(pl) = self.lane(id).and_then(|l| l.placements.first()) {
            return self.begin_wrap(ChainSite::Placement(pl.id));
        }
        bail!("Place or add a launchable node on this lane before wrapping a transform")
    }

    pub(super) fn detail_unwrap_selected(&mut self) -> Option<Result<Outcome>> {
        match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Chain { node, site }) => {
                Some(self.apply(Action::Unwrap { site, stage: node }))
            }
            _ => None,
        }
    }

    pub(super) fn detail_toggle_chain_bypass(&mut self) -> Option<Result<Outcome>> {
        let Some(ControlTarget::Chain { node, .. }) = self.selected_control().map(|c| c.target)
        else {
            return None;
        };
        let node_obj = self.node(node)?;
        if let NodeBody::Apply { op, bypassed, .. } = &node_obj.body {
            if !op.can_bypass() {
                self.status = format!("{} cannot be bypassed", op.label());
                return Some(Ok(Outcome::default()));
            }
            return Some(self.apply(Action::SetNodeBypass {
                node,
                bypassed: !bypassed,
            }));
        }
        None
    }

    /// Resolve `(input_node_id, reader_display_label)` for `site`.
    pub(super) fn chain_site_input_and_reader(&self, site: ChainSite) -> Result<(Id, String)> {
        match site {
            ChainSite::Placement(id) => {
                let (lane, pl) = self.placement(id).context("Placement missing")?;
                Ok((pl.node, lane.name.clone()))
            }
            ChainSite::Node(id) => {
                let node = self.node(id).context("Node missing")?;
                let input = node
                    .body
                    .main_source()
                    .context("Node has no main input to wrap")?;
                Ok((input, node.display_name()))
            }
            ChainSite::Launch { lane, slot } => {
                let lane_obj = self.lane(lane).context("Lane missing")?;
                let entry = lane_obj.launch.get(slot).context("Launch slot missing")?;
                Ok((entry.node, lane_obj.name.clone()))
            }
        }
    }

    /// Open the transform form for `site`: choose what to add between it and what it reads.
    pub(super) fn begin_wrap(&mut self, site: ChainSite) -> Result<Outcome> {
        let (input, reader) = self.chain_site_input_and_reader(site)?;
        self.begin_authoring(Draft::wrap(self.doc.project(), site, input, reader))
    }

    /// Open the transform wrap form pre-selected to `TransformOp::Velocity`.
    pub(super) fn begin_wrap_velocity(&mut self, site: ChainSite) -> Result<Outcome> {
        let (input, reader) = self.chain_site_input_and_reader(site)?;
        self.begin_authoring(Draft::wrap_velocity(
            self.doc.project(),
            site,
            input,
            reader,
        ))
    }

    /// Open the transform wrap form pre-selected to `TransformOp::Control`.
    pub(super) fn begin_wrap_control(
        &mut self,
        site: ChainSite,
        target: Option<String>,
    ) -> Result<Outcome> {
        let (input, reader) = self.chain_site_input_and_reader(site)?;
        self.begin_authoring(Draft::wrap_control(
            self.doc.project(),
            site,
            input,
            reader,
            target,
        ))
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

    /// Rebind an existing `Lane`'s instrument in-place.
    pub(super) fn replace_lane_instrument(
        &mut self,
        lane_id: Id,
        instrument_id: Id,
    ) -> Result<Outcome> {
        let lane = self.lane(lane_id).context("Lane missing")?;
        if lane.instrument == instrument_id {
            self.status = "Lane already uses that instrument".into();
            return Ok(Outcome::default());
        }
        let out = self.apply(Action::UpdateLane {
            lane: lane_id,
            instrument: Some(instrument_id),
            voice: None,
        })?;
        self.selected_instrument = Some(instrument_id);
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

    /// Active meter stride (in 16th-note steps) for nudging a placement horizontally:
    /// one bar on `coarse`, one musical beat otherwise.
    pub(super) fn placement_nudge_stride(&self, id: Id, coarse: bool) -> i64 {
        let project = self.doc.project();
        let meter = self
            .block(id)
            .map(|b| {
                let step = b.start_step().max(0) as u64;
                project.bar_map().bar_at_step(step).meter
            })
            .unwrap_or(project.time_signature);
        if coarse {
            meter.steps_per_bar() as i64
        } else {
            meter.steps_per_beat() as i64
        }
    }

    /// Move or resize a placement (or explicit silence block) to absolute song coordinates
    /// `(start, length)`, preserving pickup/tail bounds and song expansion cleanly.
    pub(super) fn set_placement_span(
        &mut self,
        id: Id,
        start: i64,
        length: i64,
        moved_start: bool,
        allow_negative_pickup: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.set_placement_span_with_lane_and_key(
            id,
            None,
            start,
            length,
            moved_start,
            allow_negative_pickup,
            document::CoalesceKey::PlacementShape(id),
            coalesce,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_placement_span_with_lane_and_key(
        &mut self,
        id: Id,
        target_lane: Option<Id>,
        start: i64,
        length: i64,
        moved_start: bool,
        allow_negative_pickup: bool,
        key: document::CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        let block = self.block(id).context("Placement missing")?;
        let lane = target_lane
            .filter(|&lid| self.lane(lid).is_some())
            .unwrap_or(block.lane);
        let home = block.home;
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
        if home == Home::Song {
            ensure!(start >= 0, "Song placements cannot start before bar 1");
        } else if !allow_negative_pickup && moved_start && start < i64::from(block.start_step()) {
            ensure!(start >= 0, "The placement already starts at bar 1");
        }
        ensure!(end_step > 0, "Placement must end after bar 1");
        let start_i32 = i32::try_from(start).context("Placement start exceeds step bounds")?;
        let length_u32 = u32::try_from(length).context("Placement length exceeds step bounds")?;
        let bar_map = self.doc.project().bar_map();
        let end_bar = bar_map.bars_covering(end_step as u64);
        ensure!(
            end_bar <= cadence_core::material::MAX_BARS,
            "Placement cannot extend past the {}-bar arrangement limit",
            cadence_core::material::MAX_BARS
        );
        let within = self.placed_section_of(home);
        if let Some(placed) = &within {
            let local = start - i64::from(placed.start_step);
            ensure!(
                local.unsigned_abs()
                    <= (cadence_core::material::MAX_BARS * cadence_core::music::MAX_STEPS_PER_BAR)
                        as u64,
                "Placement start exceeds arrangement bounds"
            );
        }
        let mut edits = Vec::new();
        if home == Home::Song && end_bar > self.doc.project().bars {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let what = self.block_label(&block);
        let label = match (&within, moved_start) {
            (None, true) => {
                let span = bar_map.bar_at_step(start as u64);
                format!(
                    "Moved {what} → bar {} · step {}",
                    span.bar + 1,
                    start as u64 - span.start_step + 1
                )
            }
            (Some(placed), true) => {
                let local = start - i64::from(placed.start_step);
                if local < 0 {
                    format!("Moved {what} → pickup {local} steps before {}", placed.name)
                } else {
                    let sec_spb = self
                        .doc
                        .project()
                        .section(placed.section)
                        .and_then(|s| s.conductor.time_signature)
                        .unwrap_or(self.doc.project().time_signature)
                        .steps_per_bar() as i64;
                    format!(
                        "Moved {what} → its bar {} · step {}",
                        local / sec_spb + 1,
                        local % sec_spb + 1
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
        let out = self.commit_coalesced(edits, label, key, coalesce)?;
        let audible_start = start.max(0) as u32;
        let audible_last = (end_step - 1).max(0) as u32;
        if moved_start {
            self.arrange_ui.step = audible_start;
        } else {
            self.arrange_ui.step = self.arrange_ui.step.clamp(audible_start, audible_last);
        }
        self.selected_lane = Some(lane);
        self.selected_placement = Some(id);
        Ok(out)
    }

    /// Move a placement (or explicit silence block) or change its length, in steps
    /// (coalesced on repeat). Section and instance blocks may slide or resize into pickup
    /// or tail territory across `(0, song_steps)`.
    pub(super) fn reshape_placement(
        &mut self,
        id: Id,
        shift: i64,
        resize: i64,
        coalesce: bool,
    ) -> Result<Outcome> {
        let block = self.block(id).context("Placement missing")?;
        let start = i64::from(block.start_step()) + shift;
        let length = i64::from(block.length_steps()) + resize;
        self.set_placement_span(id, start, length, shift != 0, false, coalesce)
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
            BlockKind::Play { placement, .. } => self.node_name(placement.node),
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
            self.status = "No placement under cursor · Enter places material".into();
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
        let bar_map = self.doc.project().bar_map();
        let end_bar = bar_map.bars_covering(u64::from(end_step));
        ensure!(
            end_bar <= cadence_core::material::MAX_BARS,
            "Cannot duplicate placement past the {}-bar arrangement limit",
            cadence_core::material::MAX_BARS
        );
        duplicated.id = self.doc.fresh_ids(1)?[0];
        duplicated.start_step = start_step as i32;
        let node_name = self.node_name(duplicated.node);
        let mut edits = Vec::new();
        if end_bar > self.doc.project().bars {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let label = match self.placed_section_of(home) {
            None => format!(
                "Duplicated '{node_name}' at bar {}",
                bar_map.bar_at_step(u64::from(start_step)).bar + 1
            ),
            Some(_) => format!("Duplicated {}", self.block_name(home, duplicated.node)),
        };
        edits.push(self.put_placement_in(home, lane_id, duplicated)?);
        let out = self.commit(edits, label)?;
        self.arrange_ui.step = start_step;
        self.selected_lane = Some(lane_id);
        self.select_at_cursor();
        Ok(out)
    }

    /// Point a placement at a different node, or switch its lane's instrument.
    pub(super) fn replace_on_placement(
        &mut self,
        id: Id,
        what: Replace,
        with: Id,
    ) -> Result<Outcome> {
        let (lane, placement) = self.placement(id).context("Placement missing")?;
        let lane_id = lane.id;
        match what {
            Replace::Node => {
                if placement.node == with {
                    self.status = "Already playing that".into();
                    return Ok(Outcome::default());
                }
                let node_name = self.node_name(with);
                let mut updated = placement.clone();
                updated.node = with;
                let out = self.commit(
                    vec![self.put_placement(lane_id, updated)?],
                    format!("Placement → {node_name}"),
                )?;
                self.selected_node = Some(with);
                self.sync_view();
                Ok(out)
            }
            Replace::Instrument => self.replace_lane_instrument(lane_id, with),
        }
    }

    /// Give one placement its own Variation node following its current node (unnamed inline
    /// 1-pointer node; later edits to the base still reach untouched steps).
    pub(super) fn vary_for_placement(&mut self, id: Id) -> Result<Outcome> {
        let (lane, placement) = self.placement(id).context("Placement missing")?;
        let lane_id = lane.id;
        let base = placement.node;
        let base_name = self.node_name(base);
        let var_id = self.doc.fresh_ids(1)?[0];
        let mut updated = placement.clone();
        updated.node = var_id;
        let var_node = Node::new(
            var_id,
            NodeBody::Variation {
                base,
                changes: Vec::new(),
            },
        );
        let out = self.commit(
            vec![
                Edit::PutNode { node: var_node },
                self.put_placement(lane_id, updated)?,
            ],
            format!("Varied '{base_name}' for this placement"),
        )?;
        self.selected_node = Some(var_id);
        self.sync_view();
        Ok(out)
    }

    /// Give one placement its own fork of its node. The fork keeps its upstream inputs,
    /// so edits to them still reach it.
    pub(super) fn fork_for_placement(&mut self, id: Id) -> Result<Outcome> {
        let (lane, placement) = self.placement(id).context("Placement missing")?;
        let lane_id = lane.id;
        let mut placement = placement.clone();
        let source = self.node(placement.node).context("Node missing")?;
        let name = source.name_str().map(|orig| {
            crate::unique_name_in(
                &format!("{orig} fork"),
                self.doc.project().nodes.iter().filter_map(Node::name_str),
            )
        });
        let fork = self.doc.fresh_ids(1)?[0];
        placement.node = fork;
        let label = match &name {
            Some(n) => format!("This placement now plays {n}, a fork that keeps its inputs"),
            None => "Forked this placement's node · keeps its inputs".into(),
        };
        let out = self.commit(
            vec![
                Edit::ForkNode {
                    source: source.id,
                    id: fork,
                    name,
                },
                self.put_placement(lane_id, placement)?,
            ],
            label,
        )?;
        self.selected_node = Some(fork);
        self.sync_view();
        Ok(out)
    }
}
