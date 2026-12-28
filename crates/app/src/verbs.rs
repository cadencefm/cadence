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

/// What a direct key, the target menu or the palette can ask of any object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectVerb {
    /// Mutes a lane, rack or zone. Bypasses a processor or stage.
    Switch,
    Solo,
    /// Plays a phrase, or a test note where there is no phrase. Again stops it.
    Audition,
    Rename,
    Delete,
    /// Deletes the object that owns this one, after asking.
    DeleteContainer,
}

impl ObjectVerb {
    pub(crate) const fn on(self, object: EntityRef) -> ObjectCommand {
        ObjectCommand { verb: self, object }
    }
}

/// One verb on one object. Every input that offers the verb builds this value, and
/// [`App::run_object_command`] is where it takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectCommand {
    verb: ObjectVerb,
    object: EntityRef,
}

impl ObjectCommand {
    pub(crate) fn object(self) -> EntityRef {
        self.object
    }

    /// The Material stage the verb acts on, when it acts on one.
    pub(crate) fn stage_mut(&mut self) -> Option<&mut cadence_core::material::Id> {
        match &mut self.object {
            EntityRef::Node(id) => Some(id),
            _ => None,
        }
    }
}

impl App {
    pub(crate) fn run_object_command(&mut self, command: ObjectCommand) -> Result<Outcome> {
        let ObjectCommand { verb, object } = command;
        match verb {
            ObjectVerb::Switch => self.toggle_entity_switch(object),
            ObjectVerb::Solo => self.toggle_entity_solo(object),
            ObjectVerb::Audition => self.audition_entity(object),
            ObjectVerb::Rename => self.request_rename_entity(object),
            ObjectVerb::Delete => self.request_delete_entity(object),
            ObjectVerb::DeleteContainer => self.request_delete_container(object),
        }
    }

    /// Entities with downstream dependencies route through confirmation overlays; leaf entities
    /// delete directly with single-step Undo.
    fn request_delete_entity(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Placement(id) => self.delete_placement(id),
            EntityRef::Lane(id) => self.request_delete_lane(id),
            EntityRef::Section(id) => self.request_delete_section(id),
            EntityRef::Node(id) => self.request_delete_node(id),
            EntityRef::Rack(RackRef::Rack(id)) => self.request_delete_rack(id),
            EntityRef::Rack(RackRef::Master) => bail!("Master rack cannot be deleted"),
            EntityRef::Effect(id) => self.request_delete_effect(id),
            EntityRef::Zone { rack, zone } => self.remove_rack_zone(rack, zone),
            EntityRef::Module { rack, zone, module } => {
                self.apply_rack_remove_module(rack, zone, module)
            }
            EntityRef::Cable { rack, zone, cable } => {
                self.apply_rack_disconnect_cable(rack, zone, cable)
            }
            EntityRef::RackMod { rack, modulator } => {
                self.apply_rack_remove_modulator(rack, modulator)
            }
            EntityRef::RackModLink { rack, link } => self.apply_rack_remove_mod_link(rack, link),
            EntityRef::Modulation(id) => self.apply_delete_modulation(id),
            EntityRef::Duck(id) => self.apply_delete_duck(id),
            EntityRef::Send {
                rack: RackRef::Rack(rack),
                target,
            } => self.apply_set_rack_send(rack, target, None),
            other => bail!("{} entities cannot be deleted here", other.badge()),
        }
    }

    /// Asks before removing `entity`, or the object that owns it when it is not a
    /// container itself.
    fn request_delete_container(&mut self, entity: EntityRef) -> Result<Outcome> {
        let container = match entity {
            EntityRef::Effect(id) => return self.confirm_delete_effect(id),
            EntityRef::Placement(id) => {
                let block = self.block(id).context("Placement missing")?;
                match block.home.instance() {
                    Some(at) => EntityRef::Section(at.section),
                    None => EntityRef::Lane(block.lane),
                }
            }
            other => other,
        };
        self.request_delete_entity(container)
    }

    /// Edits what `entity` is called. A duck has no name of its own and opens its properties.
    /// A send goes by the rack it leaves.
    fn request_rename_entity(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Duck(id) => self.begin_workflow(WorkflowKind::EditDuck(id)),
            EntityRef::Send { rack, .. } => self.begin_rename_entity(EntityRef::Rack(rack)),
            other => self.begin_rename_entity(other),
        }
    }

    fn begin_rename_entity(&mut self, entity: EntityRef) -> Result<Outcome> {
        let project = self.doc().project();
        let (kind_label, subtitle, current_name, units_hint) = match entity {
            EntityRef::Placement(id) => {
                let block = self.block(id).context("Placement missing")?;
                let phrase = block.as_play().context("Silence has no name")?.node;
                return self.begin_rename_entity(EntityRef::Node(phrase));
            }
            EntityRef::Rack(RackRef::Rack(id)) => {
                let rack = project.rack(id).context("Rack missing")?;
                (
                    "Rack",
                    format!(
                        "{} RACK  ·  {}",
                        rack.role().label().to_ascii_uppercase(),
                        rack.name
                    ),
                    rack.name.clone(),
                    "1–80 printable characters (unique rack name)",
                )
            }
            EntityRef::Rack(RackRef::Master) => bail!("Master rack cannot be renamed"),
            EntityRef::Lane(id) => {
                let lane = project.lane(id).context("Lane missing")?;
                (
                    "Lane",
                    format!("ARRANGEMENT LANE  ·  {}", lane.name),
                    lane.name.clone(),
                    "1–120 printable characters (unique lane name)",
                )
            }
            EntityRef::Effect(id) => {
                let (owner, dev) = project.device(id).context("Effect device missing")?;
                (
                    "Effect",
                    format!("{}  ·  {}", self.rack_name(owner), dev.kind.label()),
                    dev.name.clone(),
                    "1–80 printable characters",
                )
            }
            EntityRef::Macro(index) => {
                let owners = self.owners();
                owners
                    .workspace
                    .focus_macro(owners.doc.project(), usize::from(index), None);
                let cur = owners
                    .doc
                    .project()
                    .macro_control(index)
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| cadence_core::macros::MacroControl::default_name(index));
                (
                    "Macro",
                    format!("PROJECT MACRO M{}", usize::from(index) + 1),
                    cur,
                    "1–32 printable characters",
                )
            }
            EntityRef::Section(id) => {
                let sec = project.section(id).context("Section missing")?;
                (
                    "Section",
                    format!("SONG SECTION  ·  {}", sec.name),
                    sec.name.clone(),
                    "1–120 printable characters (unique section name)",
                )
            }
            EntityRef::Node(id) => {
                self.workspace().phrase_scope().ensure_stage_editable()?;
                let node = project.node(id).context("Material node missing")?;
                let uses = match project.pointer_counts().get(&id).copied().unwrap_or(0) {
                    1 => "1 use".into(),
                    uses => format!("{uses} uses"),
                };
                (
                    "Material",
                    format!("MATERIAL  ·  {}  ·  {uses}", node.body.summary()),
                    node.display_name(),
                    "1–120 printable characters",
                )
            }
            EntityRef::Zone { rack, zone } => {
                let item = project
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .context("Rack zone missing")?;
                (
                    "Zone",
                    format!("{} · z{zone}", self.rack_name(RackRef::Rack(rack))),
                    item.name.clone(),
                    "1–32 printable characters",
                )
            }
            EntityRef::RackMod { rack, modulator } => {
                let item = project
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .context("Rack modulator missing")?;
                (
                    "Modulator",
                    format!("{} · {}", self.rack_name(rack), item.kind.label()),
                    item.name.clone(),
                    "1–80 printable characters",
                )
            }
            EntityRef::Module { rack, zone, module } => {
                let rack_obj = project.rack(rack).context("Rack missing")?;
                let voice = rack_obj.voice_patch().context("Rack has no voice stage")?;
                let z = voice.zone(zone).context("Rack zone missing")?;
                let m = z.module(module).context("Rack module missing")?;
                (
                    "Module",
                    format!("{} · {} ({})", rack_obj.name, z.name, m.kind.tag().label()),
                    m.name.clone(),
                    "1–32 printable characters",
                )
            }
            other => bail!("{} entities cannot be renamed here", other.badge()),
        };
        self.open_name_input(entity, kind_label, subtitle, current_name, units_hint)
    }

    /// Removes an insert at once, or asks when anything linked to it would go too.
    fn request_delete_effect(&mut self, device: Id) -> Result<Outcome> {
        if self.effect_dependents(device).is_some() {
            return self.confirm_delete_effect(device);
        }
        self.apply_delete_effect(device)
    }

    fn confirm_delete_effect(&mut self, device: Id) -> Result<Outcome> {
        let msg = self.effect_delete_summary(device)?;
        self.open_confirm_overlay(ConfirmAction::DeleteEffect(device));
        self.set_status(msg);
        Ok(Outcome::default())
    }

    /// Turns `entity` on or off. Lanes, racks and zones mute. Processors and stages bypass.
    fn toggle_entity_switch(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Lane(_) | EntityRef::Rack(_) | EntityRef::Zone { .. } => {
                self.toggle_entity_mute(entity)
            }
            other => self.toggle_entity_bypass(other),
        }
    }

    fn toggle_entity_bypass(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Node(id) => {
                let id = self.stage_in_scope(id);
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

    fn toggle_effect_bypass(&mut self, device: Id) -> Result<Outcome> {
        let bypassed = !self.effect(device).context("Effect missing")?.1.bypassed;
        self.apply_set_effect_bypass(device, bypassed)
    }

    fn toggle_entity_mute(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Lane(id) => self.set_lane_muted(id, !self.effective_lane_muted(id)),
            EntityRef::Rack(rack) => {
                self.set_rack_muted(rack, !self.doc().flags().rack_muted(rack))
            }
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

    fn toggle_entity_solo(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Lane(id) => self.set_lane_solo(id, !self.effective_lane_solo(id)),
            EntityRef::Rack(RackRef::Master) => bail!("Master cannot be soloed"),
            EntityRef::Rack(rack) => self.set_rack_solo(rack, !self.doc().flags().rack_solo(rack)),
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

    fn audition_entity(&mut self, entity: EntityRef) -> Result<Outcome> {
        match entity {
            EntityRef::Node(id) if self.audition_node() == Some(id) => self.stop_audition(),
            EntityRef::Node(id) => match self.rack_that_plays(id) {
                Some(rack) => self.start_audition_on(id, rack, None),
                None => self.start_audition(id, None),
            },
            EntityRef::Placement(id) => {
                let block = self.block(id).context("Placement missing")?;
                let node = block.as_play().context("Silence has nothing to play")?.node;
                let rack = self.lane(block.lane).context("Lane missing")?.rack;
                self.audition_on_rack(node, rack)
            }
            EntityRef::Lane(id) => {
                let lane = self.lane(id).context("Lane missing")?;
                let selected = self.selected_placement().and_then(|id| self.placement(id));
                let phrase = selected
                    .filter(|(owner, _)| owner.id == id)
                    .map(|(_, placement)| placement.node)
                    .or_else(|| lane.placements.first().map(|placement| placement.node))
                    .or_else(|| lane.launch.first().map(|entry| entry.node))
                    .or_else(|| {
                        let written = self.project().sheet_items();
                        let mut played = written.filter(|item| item.lane() == id);
                        played.find_map(|item| item.as_play().map(|placement| placement.node))
                    });
                let rack = lane.rack;
                match phrase {
                    Some(node) => self.audition_on_rack(node, rack),
                    None => self.audition_rack_preview(rack),
                }
            }
            EntityRef::Rack(rack) => {
                // A bus and Master have no notes of their own, so the selected instrument plays.
                let voice = match rack {
                    RackRef::Rack(id) if self.voice_rack(id).is_some() => Some(id),
                    _ => self.active_voice_rack_id(),
                };
                let Some(voice) = voice else {
                    self.set_status("Add an instrument to audition");
                    return Ok(Outcome::default());
                };
                self.audition_rack_preview(voice)
            }
            other => bail!("{} entities cannot be auditioned", other.badge()),
        }
    }

    pub(crate) fn audition_on_rack(&mut self, node: Id, rack: Id) -> Result<Outcome> {
        if self.audition_node() == Some(node) {
            self.stop_audition()
        } else {
            self.start_audition_on(node, rack, None)
        }
    }

    pub(super) fn lane_add_transform(&mut self, id: Id) -> Result<Outcome> {
        if let Some(ControlTarget::Chain { site, .. }) = self.selected_control().map(|c| c.target) {
            return self.begin_wrap(site);
        }
        if let Some(pid) = self
            .selected_placement()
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

    /// The transform stage on the selected row of a lane or placement sheet.
    pub(super) fn selected_chain_stage(&self) -> Option<Id> {
        let ControlTarget::Chain { node, .. } = self.selected_control()?.target else {
            return None;
        };
        matches!(self.node(node)?.body, NodeBody::Apply { .. }).then_some(node)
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
        self.begin_authoring(Draft::wrap(self.doc().project(), site, input, reader))
    }

    /// Open the transform wrap form pre-selected to `TransformOp::Velocity`.
    pub(super) fn begin_wrap_velocity(&mut self, site: ChainSite) -> Result<Outcome> {
        let (input, reader) = self.chain_site_input_and_reader(site)?;
        self.begin_authoring(Draft::wrap_velocity(
            self.doc().project(),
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
            self.doc().project(),
            site,
            input,
            reader,
            target,
        ))
    }

    pub(super) fn clear_all_placement_exceptions(&mut self, id: Id) -> Result<Outcome> {
        let (lane, placement) = self.placement(id).context("Placement missing")?;
        if placement.exceptions.is_empty() {
            self.set_status("Placement has no local exceptions to clear");
            return Ok(Outcome::default());
        }
        let lane_id = lane.id;
        let count = placement.exceptions.len();
        let mut updated = placement.clone();
        updated.exceptions.clear();
        self.commit(
            vec![self.put_placement(lane_id, updated)?],
            format!(
                "Cleared {count} local exception{}",
                if count == 1 { "" } else { "s" }
            ),
        )
    }

    /// Rebind an existing `Lane`'s Voice Rack in-place.
    pub(super) fn replace_lane_rack(&mut self, lane_id: Id, rack_id: Id) -> Result<Outcome> {
        let lane = self.lane(lane_id).context("Lane missing")?;
        if lane.rack == rack_id {
            self.set_status("Lane already uses that rack");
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
        let project = self.doc().project();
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
        let bar_map = self.doc().project().bar_map();
        let end_bar = bar_map.bars_covering(end_step as u64);
        ensure!(
            end_bar <= cadence_core::material::MAX_BARS,
            "Placement cannot extend past the {}-bar arrangement limit",
            cadence_core::material::MAX_BARS
        );
        let within = self.song_form().placed_in(home);
        if let Some(placed) = &within {
            let local = start - i64::from(placed.start_step);
            ensure!(
                local.unsigned_abs() <= cadence_core::material::MAX_SONG_STEPS as u64,
                "Placement start exceeds arrangement bounds"
            );
        }
        let mut edits = Vec::new();
        if home == Home::Song && end_bar > self.doc().project().bars.get() {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let what = self.song_form().block_label(&block);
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
                        .doc()
                        .project()
                        .section(placed.section)
                        .and_then(|s| s.conductor.time_signature)
                        .unwrap_or(self.doc().project().time_signature)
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
                .doc()
                .project()
                .put_silence(home, id, lane, start_i32, length_u32)
                .context("The section this silence block belongs to is gone")?,
        };
        edits.push(edit);
        let out = self.commit_coalesced(edits, label, key, coalesce)?;
        let audible_start = start.max(0) as u32;
        let audible_last = (end_step - 1).max(0) as u32;
        let step = if moved_start {
            audible_start
        } else {
            self.arrange_ui().step.clamp(audible_start, audible_last)
        };
        let owners = self.owners();
        owners
            .workspace
            .focus_score_block(owners.doc.project(), id, step)?;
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
            BlockKind::Play { placement, .. } => self.project().node_name(placement.node),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let status = match (block.home, self.song_form().placed_in(block.home)) {
            (Home::Instance(_), Some(placed)) => format!(
                "Removed this {}'s own {subject} · the section's plays here again",
                placed.name
            ),
            (_, Some(placed)) => format!("Removed {subject} from every {}", placed.name),
            (_, None) => "Deleted the placement".into(),
        };
        let out = self.commit_edit(Edit::RemovePlacement { id })?;
        self.normalize_focus();
        self.select_at_cursor();
        self.set_status(status);
        Ok(out)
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
            match self.doc().project().instance_at(u64::from(start_step)) {
                Some((inst_at, _)) if block.home != Home::Song => Home::Section(inst_at.into()),
                _ => Home::Song,
            }
        } else {
            block.home
        };
        let end_step = start_step
            .checked_add(duplicated.length_steps)
            .context("Duplicated placement extends past arrangement bounds")?;
        let bar_map = self.doc().project().bar_map();
        let end_bar = bar_map.bars_covering(u64::from(end_step));
        ensure!(
            end_bar <= cadence_core::material::MAX_BARS,
            "Cannot duplicate placement past the {}-bar arrangement limit",
            cadence_core::material::MAX_BARS
        );
        let new_id = self.doc().fresh_ids(1)?[0];
        duplicated.id = new_id;
        duplicated.start_step = start_step as i32;
        let node_name = self.project().node_name(duplicated.node);
        let mut edits = Vec::new();
        if end_bar > self.doc().project().bars.get() {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let label = match self.song_form().placed_in(home) {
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
            Some(_) => format!(
                "Duplicated {}",
                self.song_form().block_name(home, duplicated.node)
            ),
        };
        edits.push(self.put_placement_in(home, lane_id, duplicated)?);
        let out = self.commit(edits, label)?;
        self.move_score_cursor(Some(lane_id), start_step);
        let owners = self.owners();
        owners
            .workspace
            .focus_score_block(owners.doc.project(), new_id, start_step)?;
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
                    self.set_status("Already playing that");
                    return Ok(Outcome::default());
                }
                let node_name = self.project().node_name(with);
                let mut updated = placement.clone();
                updated.node = with;
                let out = self.commit(
                    vec![self.put_placement(lane_id, updated)?],
                    format!("Placement → {node_name}"),
                )?;
                self.workspace_mut().select_node(Some(with));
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
        let base_name = self.project().node_name(base);
        let var_id = self.doc().fresh_ids(1)?[0];
        let mut updated = placement.clone();
        updated.node = var_id;
        let var_node = Node::new(
            var_id,
            NodeBody::Variation {
                base,
                changes: Vec::new(),
            },
        );
        let out = self.commit_by_id(
            vec![
                Edit::PutNode { node: var_node },
                self.put_placement(lane_id, updated)?,
            ],
            format!("Varied '{base_name}' for this placement"),
        )?;
        self.workspace_mut().select_node(Some(var_id));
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
                self.doc().project().nodes.iter().filter_map(Node::name_str),
            )
        });
        let fork = self.doc().fresh_ids(1)?[0];
        placement.node = fork;
        let label = match &name {
            Some(n) => format!("This placement now plays {n}, a fork that keeps its inputs"),
            None => "Forked this placement's node · keeps its inputs".into(),
        };
        let out = self.commit_by_id(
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
        self.workspace_mut().select_node(Some(fork));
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

        assert!(!app.doc().flags().rack_solo(RackRef::Rack(rack_id)));
        app.toggle_entity_solo(EntityRef::Rack(RackRef::Rack(rack_id)))
            .unwrap();
        assert!(app.doc().flags().rack_solo(RackRef::Rack(rack_id)));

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
