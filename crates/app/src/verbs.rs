//! Verbs on object decks. A placement or lane deck is a verb sheet: its properties
//! open with Enter, and single keys act on the placement, lane, or chain. Every verb is one
//! undoable edit with explicit scope.
use super::*;

/// What the replace picker swaps on a placement or lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Replace {
    Node,
    Rack,
}

impl App {
    /// Unified entity-addressed deletion SPOT across radial menus, command palette, and shortcuts.
    /// Entities with downstream dependencies route through confirmation overlays; leaf entities
    /// delete directly with single-step Undo.
    pub(crate) fn request_delete_entity(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Placement(id) => self.apply_delete_placement(id),
            EntityRef::Lane(id) => self.request_delete_lane(id),
            EntityRef::Section(id) => self.request_delete_section(id),
            EntityRef::Node(id) => self.request_delete_node(id),
            EntityRef::Rack(RackRef::Rack(id)) => self.request_delete_rack(id),
            EntityRef::Rack(RackRef::Master) => bail!("Master rack cannot be deleted"),
            EntityRef::Effect(id) => self.request_delete_effect(id),
            EntityRef::Zone { rack, zone } => {
                if let Some(idx) = self
                    .voice_patch(rack)
                    .and_then(|p| p.zones.iter().position(|z| z.id == zone))
                {
                    self.rack_ui.zone_cursor = idx;
                }
                self.delete_active_rack_zone(rack)
            }
            EntityRef::Module { rack, zone, module } => {
                self.apply_rack_remove_module(rack, zone, module)
            }
            EntityRef::Cable { rack, zone, cable } => {
                if self.rack_ui.patchbay_cable_id == Some(cable) {
                    self.rack_ui.patchbay_cable_id = None;
                }
                self.apply_rack_disconnect_cable(rack, zone, cable)
            }
            EntityRef::RackMod { rack, modulator } => {
                self.apply_rack_remove_modulator(rack, modulator)
            }
            EntityRef::RackModLink { rack, link } => self.apply_rack_remove_mod_link(rack, link),
            EntityRef::Modulation(id) => self.apply_delete_modulation(id),
            EntityRef::Duck(id) => self.apply_delete_duck(id),
            other => bail!("{} entities cannot be deleted here", other.badge()),
        }
    }

    /// Unified entity-addressed bypass toggle SPOT across radial menus, palette, and pointer ops.
    pub(crate) fn toggle_entity_bypass(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Node(id) => {
                let node = self.node(id).context("Node missing")?;
                let NodeBody::Apply { op, bypassed, .. } = &node.body else {
                    bail!("'{}' is not a transform stage", node.display_name());
                };
                ensure!(op.can_bypass(), "{} cannot be bypassed", op.label());
                self.apply_set_node_bypass(id, !bypassed)
            }
            EntityRef::Module { rack, zone, module } => {
                let bypassed = self
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone)?.module(module))
                    .is_some_and(|m| m.bypassed);
                self.apply_rack_set_module_bypass(rack, zone, module, !bypassed)
            }
            EntityRef::Effect(id) => self.toggle_effect_bypass(id),
            EntityRef::RackMod { rack, modulator } => {
                let Some(bypassed) = self
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .map(|m| m.bypassed)
                else {
                    return Ok(Outcome::default());
                };
                self.apply_rack_set_modulator_bypass(rack, modulator, !bypassed)
            }
            other => bail!("{} entities cannot be bypassed", other.badge()),
        }
    }

    /// Unified entity-addressed mute toggle SPOT across lanes, racks, and zones.
    pub(crate) fn toggle_entity_mute(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Lane(id) => self.set_lane_muted(id, !self.effective_lane_muted(id)),
            EntityRef::Rack(rack) => self.set_rack_muted(rack, !self.doc.flags().rack_muted(rack)),
            EntityRef::Zone { rack, zone } => {
                let muted = self
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .is_some_and(|z| z.muted);
                self.apply_rack_set_zone_muted(rack, zone, !muted)
            }
            other => bail!("{} entities cannot be muted", other.badge()),
        }
    }

    /// Unified entity-addressed solo toggle SPOT across lanes, racks, and zones.
    pub(crate) fn toggle_entity_solo(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Lane(id) => self.set_lane_solo(id, !self.effective_lane_solo(id)),
            EntityRef::Rack(RackRef::Master) => Ok(Outcome::default()),
            EntityRef::Rack(rack) => self.set_rack_solo(rack, !self.doc.flags().rack_solo(rack)),
            EntityRef::Zone { rack, zone } => {
                let solo = self
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .is_some_and(|z| z.solo);
                self.apply_rack_set_zone_solo(rack, zone, !solo)
            }
            other => bail!("{} entities cannot be soloed", other.badge()),
        }
    }

    pub(super) fn placement_replace(&mut self, id: Id) -> Result<Outcome> {
        match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Rack(_)) => self.open_replace(id, Replace::Rack),
            Some(ControlTarget::Chain { node, .. }) => {
                Draft::edit(self.doc.project(), node).and_then(|d| self.begin_authoring(d))
            }
            Some(ControlTarget::SongHarmony(_)) => {
                self.open_song_properties(crate::song_props::SongPropRow::Harmony, false);
                Ok(Outcome::default())
            }
            Some(ControlTarget::Param(ParamRef::Song {
                slot: ConductorSlotParam::Feel,
            })) => {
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
        let rack = lane.rack;
        if self.audition_node() == Some(node) {
            self.stop_audition()
        } else {
            self.start_audition_on(node, rack, None)
        }
    }

    pub(super) fn lane_replace_or_rename(&mut self, id: Id) -> Result<Outcome> {
        match self.selected_control().map(|c| c.target) {
            Some(ControlTarget::Rack(_)) => self.open_replace_lane_rack(id),
            Some(ControlTarget::Chain { node, .. }) => {
                Draft::edit(self.doc.project(), node).and_then(|d| self.begin_authoring(d))
            }
            Some(ControlTarget::SongHarmony(_)) => {
                self.open_song_properties(crate::song_props::SongPropRow::Harmony, false);
                Ok(Outcome::default())
            }
            Some(ControlTarget::Param(ParamRef::Song {
                slot: ConductorSlotParam::Feel,
            })) => {
                self.open_song_properties(crate::song_props::SongPropRow::Feel, false);
                Ok(Outcome::default())
            }
            _ => self.begin_rename_entity(EntityRef::Lane(id)),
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
            Some(ControlTarget::Chain { node, site }) => Some(self.apply_unwrap(site, node)),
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
            return Some(self.apply_set_node_bypass(node, !bypassed));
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
                "Cleared {count} local exception{} · Cmd/Ctrl+Z undoes",
                if count == 1 { "" } else { "s" }
            ),
        )
    }

    /// Rebind an existing `Lane`'s Voice Rack in-place.
    pub(super) fn replace_lane_rack(&mut self, lane_id: Id, rack_id: Id) -> Result<Outcome> {
        let lane = self.lane(lane_id).context("Lane missing")?;
        if lane.rack == rack_id {
            self.status = "Lane already uses that rack".into();
            return Ok(Outcome::default());
        }
        let out = self.apply_update_lane(lane_id, Some(rack_id), None)?;
        self.set_selected_rack(RackRef::Rack(rack_id));
        self.sync_view();
        Ok(out)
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

    pub(super) fn delete_placement(&mut self, id: Id) -> Result<Outcome> {
        let block = self.block(id).context("Placement missing")?;
        let subject = match &block.kind {
            BlockKind::Play { placement, .. } => self.node_name(placement.node),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let status = match (block.home, self.placed_section_of(block.home)) {
            (Home::Instance(_), Some(placed)) => format!(
                "Removed this {}'s own {subject} · the section's plays here again · Cmd/Ctrl+Z undoes",
                placed.name
            ),
            (_, Some(placed)) => format!(
                "Removed {subject} from every {} · Cmd/Ctrl+Z undoes",
                placed.name
            ),
            (_, None) => "Deleted the placement · Cmd/Ctrl+Z undoes".into(),
        };
        let out = self.commit_edit(Edit::RemovePlacement { id })?;
        self.select_at_cursor();
        self.status = status;
        Ok(out)
    }

    /// Duplicate the focused Arrange placement immediately after its end bar on the same lane.
    pub(crate) fn duplicate_selected_placement(&mut self) -> Result<Outcome> {
        let Some(id) = self.selected_placement else {
            self.status = "No placement under cursor · press C to place material".into();
            return Ok(Outcome::default());
        };
        self.duplicate_placement_to(id, None, None)
    }

    /// Duplicate `id` onto `target_lane` (defaulting to its current lane) at `target_start_step`
    /// (defaulting to immediately after `id`).
    pub(crate) fn duplicate_placement_to(
        &mut self,
        id: Id,
        target_lane: Option<Id>,
        target_start_step: Option<u32>,
    ) -> Result<Outcome> {
        let block = self.block(id).context("Placement missing")?;
        let lane_id = target_lane
            .filter(|&l| self.lane(l).is_some())
            .unwrap_or(block.lane);
        let mut duplicated = block
            .as_play()
            .context("Cannot duplicate a silence block")?
            .clone();
        let start_step = match target_start_step {
            Some(s) => s,
            None => {
                let start_step_i64 =
                    i64::from(duplicated.start_step) + i64::from(duplicated.length_steps);
                u32::try_from(start_step_i64)
                    .ok()
                    .context("Duplicated placement start is outside song bounds")?
            }
        };
        let home = if target_start_step.is_some() {
            match self.doc.project().instance_at(u64::from(start_step)) {
                Some((inst_at, _)) if block.home != Home::Song => Home::Section(inst_at.into()),
                _ => Home::Song,
            }
        } else {
            block.home
        };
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
        let new_id = self.doc.fresh_ids(1)?[0];
        duplicated.id = new_id;
        duplicated.start_step = start_step as i32;
        let node_name = self.node_name(duplicated.node);
        let mut edits = Vec::new();
        if end_bar > self.doc.project().bars {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let label = match self.placed_section_of(home) {
            None => {
                let span = bar_map.bar_at_step(u64::from(start_step));
                let rel = start_step.saturating_sub(span.start_step as u32);
                let sp_beat = span.meter.steps_per_beat().max(1) as u32;
                let bar = span.bar + 1;
                if rel == 0 {
                    format!("Duplicated '{node_name}' at bar {bar}")
                } else if rel.is_multiple_of(sp_beat) {
                    format!(
                        "Duplicated '{node_name}' at bar {bar}.{}",
                        rel / sp_beat + 1
                    )
                } else {
                    format!(
                        "Duplicated '{node_name}' at bar {bar}.{}.{}",
                        rel / sp_beat + 1,
                        rel % sp_beat + 1
                    )
                }
            }
            Some(_) => format!("Duplicated {}", self.block_name(home, duplicated.node)),
        };
        edits.push(self.put_placement_in(home, lane_id, duplicated)?);
        let out = self.commit(edits, label)?;
        self.arrange_ui.step = start_step;
        self.selected_lane = Some(lane_id);
        self.select_at_cursor();
        self.selected_placement = Some(new_id);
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
            Replace::Rack => self.replace_lane_rack(lane_id, with),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_ref_verbs_mute_solo_rename_and_guard_master_consistently() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/virtual/demo.json"))
            .expect("in-memory app");
        let lane_id = app.project().lanes[0].id;
        let rack_id = app.project().voice_racks().next().unwrap().id;
        let section_id = app.project().sections[0].id;

        // Mute & solo via EntityRef on both Lane and Rack.
        assert!(!app.effective_lane_muted(lane_id));
        app.toggle_entity_mute(EntityRef::Lane(lane_id)).unwrap();
        assert!(app.effective_lane_muted(lane_id));
        app.toggle_entity_mute(EntityRef::Lane(lane_id)).unwrap();
        assert!(!app.effective_lane_muted(lane_id));

        assert!(!app.doc.flags().rack_solo(RackRef::Rack(rack_id)));
        app.toggle_entity_solo(EntityRef::Rack(RackRef::Rack(rack_id)))
            .unwrap();
        assert!(app.doc.flags().rack_solo(RackRef::Rack(rack_id)));

        // Master delete and rename are uniformly guarded.
        assert!(app
            .request_delete_entity(EntityRef::Rack(RackRef::Master))
            .is_err());
        assert!(app
            .begin_rename_entity(EntityRef::Rack(RackRef::Master))
            .is_err());

        // Section rename flows through the unified EntityRef rename prompt.
        app.begin_rename_entity(EntityRef::Section(section_id))
            .unwrap();
        app.press_keys([KeyStep::text("Intro Prime"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.project().section(section_id).unwrap().name,
            "Intro Prime"
        );
    }
}
