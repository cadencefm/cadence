//! Sound Rack lifecycle, stereo effect chains, routing, and safe-delete action handlers.
use crate::*;

impl App {
    pub(super) fn apply_create_rack(
        &mut self,
        name: String,
        role: RackRole,
        sound: Option<workflow::SoundChoice>,
    ) -> Result<Outcome> {
        ensure!(
            role != RackRole::Master,
            "Master Rack already exists and cannot be duplicated"
        );
        match role {
            RackRole::Voice => {
                let choice = sound.unwrap_or(workflow::SoundChoice::Template(RackTemplate::Synth));
                let patch = self.materialize_sound_choice(&choice, false)?;
                self.create_voice_rack(name, patch)
            }
            RackRole::Bus => {
                let id = self.doc.fresh_ids(1)?[0];
                let out = self.commit(
                    vec![Edit::CreateRack {
                        rack: Rack::bus(id, name),
                    }],
                    format!("Created Bus Rack {id}"),
                )?;
                self.open_rack(RackRef::Rack(id))?;
                Ok(out)
            }
            RackRole::Return => {
                let id = self.doc.fresh_ids(1)?[0];
                let out = self.commit(
                    vec![Edit::CreateRack {
                        rack: Rack::return_rack(id, name),
                    }],
                    format!("Created Return Rack {id}"),
                )?;
                self.open_rack(RackRef::Rack(id))?;
                Ok(out)
            }
            RackRole::Master => unreachable!(),
        }
    }

    pub(super) fn apply_rename_rack(&mut self, rack: Id, name: String) -> Result<Outcome> {
        let trimmed = drafts::form::validate_printable_name("Rack", &name, 80)?;
        ensure!(
            !trimmed.eq_ignore_ascii_case("Master"),
            "Rack name 'Master' is reserved"
        );
        ensure!(
            !self
                .doc
                .project()
                .racks
                .iter()
                .any(|r| r.id != rack && r.name.eq_ignore_ascii_case(&trimmed)),
            "A Rack named '{trimmed}' already exists"
        );
        let old_name = self.rack(rack).context("Rack missing")?.name.clone();
        self.commit(
            vec![Edit::UpdateRackMeta {
                id: rack,
                name: Some(trimmed.clone()),
                output: None,
                sends: None,
            }],
            format!("Renamed Rack '{old_name}' → '{trimmed}'"),
        )
    }

    pub(super) fn apply_add_effect(&mut self, rack: RackRef, kind: String) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        let mut device = EffectDevice::from_kind_name(id, &kind)
            .with_context(|| format!("Effects: {}", EffectDevice::kind_names_hint()))?;
        if device.supports_param(EffectParam::Mix) {
            if matches!(rack, RackRef::Rack(rid) if self.rack(rid).is_some_and(|r| r.role == RackRole::Return))
            {
                device.write_normalized(EffectParam::Mix, 1.0)?;
            } else if device.prefers_subtle_insert_mix() {
                device.write_normalized(EffectParam::Mix, 0.3)?;
            }
        }
        let out = self.commit(
            vec![Edit::AddEffect {
                rack,
                device,
                index: None,
            }],
            format!("Added {kind} device {id}"),
        )?;
        self.push_back();
        self.selected_rack = rack;
        self.show_detail(Detail::Effect(id));
        Ok(out)
    }

    pub(crate) fn effect_delete_summary(&self, device: Id) -> Result<String> {
        let (owner, dev) = self.effect(device).context("Effect missing")?;
        let owner_name = self.rack_name(owner);
        let project = self.doc.project();
        let mods = project
            .modulations
            .iter()
            .filter(|m| {
                matches!(
                    m.target,
                    ParamAddress::Effect { device: d, .. } if d == device
                )
            })
            .count();
        let macro_bindings: usize = project
            .macros
            .iter()
            .map(|mac| {
                mac.bindings
                    .iter()
                    .filter(|b| {
                        matches!(b.target, ParamAddress::Effect { device: d, .. } if d == device)
                    })
                    .count()
            })
            .sum();
        let mut notes = Vec::new();
        if mods > 0 {
            notes.push(format!("{mods} mod{}", if mods == 1 { "" } else { "s" }));
        }
        if macro_bindings > 0 {
            notes.push(format!(
                "{macro_bindings} macro binding{}",
                if macro_bindings == 1 { "" } else { "s" }
            ));
        }
        if notes.is_empty() {
            Ok(format!("Delete effect '{}' on {owner_name}?", dev.name))
        } else {
            Ok(format!(
                "Delete effect '{}' on {owner_name} (removes {})?",
                dev.name,
                notes.join(", ")
            ))
        }
    }

    pub(crate) fn request_delete_effect(&mut self, device: Id) -> Result<Outcome> {
        let msg = self.effect_delete_summary(device)?;
        self.open_confirm_overlay(ConfirmAction::DeleteEffect(device));
        self.status = format!("{msg} y confirm · Esc cancel");
        Ok(Outcome::default())
    }

    pub(super) fn apply_delete_effect(&mut self, device: Id) -> Result<Outcome> {
        let (owner, dev) = self.effect(device).context("Effect missing")?;
        let name = dev.name.clone();
        let project = self.doc.project();
        let matches_dev = |addr: ParamAddress| matches!(addr, ParamAddress::Effect { device: target_dev, .. } if target_dev == device);
        let mut edits: Vec<Edit> = project
            .modulations
            .iter()
            .filter(|m| matches_dev(m.target))
            .map(|m| Edit::RemoveModulation { id: m.id })
            .collect();
        push_clear_pinned_values(project, matches_dev, &mut edits);
        edits.push(Edit::RemoveEffect { device });
        let out = self.commit(edits, format!("Deleted effect {name}"))?;
        if self.detail == Detail::Effect(device) {
            self.selected_rack = owner;
            self.show_detail(Detail::Rack(owner));
        }
        Ok(out)
    }

    pub(super) fn apply_move_effect(
        &mut self,
        device: Id,
        rack: RackRef,
        position: usize,
    ) -> Result<Outcome> {
        let dest_name = self.rack_name(rack).to_string();
        self.commit(
            vec![Edit::MoveEffect {
                device,
                target_rack: rack,
                target_slot: Some(position),
            }],
            format!("Moved effect {device} → {dest_name} slot {}", position + 1),
        )
    }

    pub(super) fn apply_set_effect_bypass(
        &mut self,
        device: Id,
        bypassed: bool,
    ) -> Result<Outcome> {
        let name = self
            .effect(device)
            .context("Effect missing")?
            .1
            .name
            .clone();
        self.commit(
            vec![Edit::UpdateEffect {
                device,
                name: None,
                bypassed: Some(bypassed),
                kind: None,
            }],
            format!("{} {}", name, if bypassed { "bypassed" } else { "active" }),
        )
    }

    pub(super) fn apply_rename_effect(&mut self, device: Id, name: String) -> Result<Outcome> {
        let trimmed = drafts::form::validate_printable_name("Effect", &name, 80)?;
        let old_name = self
            .effect(device)
            .context("Effect missing")?
            .1
            .name
            .clone();
        self.commit(
            vec![Edit::UpdateEffect {
                device,
                name: Some(trimmed.clone()),
                bypassed: None,
                kind: None,
            }],
            format!("Renamed effect '{old_name}' → '{trimmed}'"),
        )
    }

    pub(super) fn apply_set_rack_output(&mut self, rack: Id, output: RackRef) -> Result<Outcome> {
        let rack_name = self.rack(rack).context("Rack missing")?.name.clone();
        let out_name = self.rack_name(output).to_string();
        self.commit(
            vec![Edit::UpdateRackMeta {
                id: rack,
                name: None,
                output: Some(output),
                sends: None,
            }],
            format!("{rack_name} output → {out_name}"),
        )
    }

    pub(super) fn apply_set_rack_send(
        &mut self,
        rack: Id,
        target: Id,
        amount: Option<f32>,
    ) -> Result<Outcome> {
        let mut sends = self.rack(rack).context("Rack missing")?.out.sends.clone();
        let mut edits = Vec::new();
        if let Some(amount) = amount {
            if let Some(s) = sends.iter_mut().find(|s| s.target == target) {
                s.amount = amount;
            } else {
                sends.push(RackSend { target, amount });
            }
        } else {
            sends.retain(|s| s.target != target);
            let matches_send = |addr: ParamAddress| {
                matches!(
                    addr,
                    ParamAddress::Send {
                        rack: RackRef::Rack(r),
                        target: send_target,
                    } if r == rack && send_target == target
                )
            };
            let project = self.doc.project();
            for m in &project.modulations {
                if matches_send(m.target) {
                    edits.push(Edit::RemoveModulation { id: m.id });
                }
            }
            push_clear_pinned_values(project, matches_send, &mut edits);
        }
        edits.push(Edit::UpdateRackMeta {
            id: rack,
            name: None,
            output: None,
            sends: Some(sends),
        });
        self.commit(edits, "Updated Rack send".into())
    }

    fn param_targets_rack(addr: ParamAddress, id: Id, chain_ids: &[Id], lane_ids: &[Id]) -> bool {
        match addr {
            _ if addr.as_voice().is_some_and(|(rid, _)| rid == id) => true,
            ParamAddress::Out { rack, .. } => rack == RackRef::Rack(id),
            ParamAddress::Send { rack, target } => rack == RackRef::Rack(id) || target == id,
            ParamAddress::Effect { device, .. } => chain_ids.contains(&device),
            ParamAddress::Lane { lane, .. } => lane_ids.contains(&lane),
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. }
            | ParamAddress::Macro { .. }
            | ParamAddress::Node { .. }
            | ParamAddress::Placement { .. }
            | ParamAddress::Song { .. }
            | ParamAddress::Section { .. } => false,
        }
    }

    pub(crate) fn rack_delete_summary(&self, id: Id) -> Result<(String, String)> {
        let project = self.doc.project();
        let rack = project.rack(id).context("Rack missing")?;
        let chain_ids: Vec<Id> = rack.chain.iter().map(|d| d.id).collect();
        let lane_ids: Vec<Id> = project
            .lanes
            .iter()
            .filter(|l| l.rack == id)
            .map(|l| l.id)
            .collect();
        let placement_count: usize = project
            .lanes
            .iter()
            .filter(|l| l.rack == id)
            .map(|l| project.placements_on(l))
            .sum();
        let child_outputs = project
            .racks
            .iter()
            .filter(|r| r.id != id && r.out.output == RackRef::Rack(id))
            .count();
        let incoming_sends = project
            .racks
            .iter()
            .filter(|r| r.id != id)
            .flat_map(|r| r.out.sends.iter())
            .filter(|s| s.target == id)
            .count();
        let duck_count = project
            .ducks
            .iter()
            .filter(|d| d.target == RackRef::Rack(id) || lane_ids.contains(&d.source_lane))
            .count();
        let mod_count = project
            .modulations
            .iter()
            .filter(|m| Self::param_targets_rack(m.target, id, &chain_ids, &lane_ids))
            .count();
        let macro_count: usize = project
            .macros
            .iter()
            .flat_map(|m| &m.bindings)
            .filter(|b| Self::param_targets_rack(b.target, id, &chain_ids, &lane_ids))
            .count();

        let mut deps = Vec::new();
        if !lane_ids.is_empty() {
            deps.push(format!(
                "{} lane{}",
                lane_ids.len(),
                if lane_ids.len() == 1 { "" } else { "s" }
            ));
        }
        if placement_count > 0 {
            deps.push(format!(
                "{placement_count} placement{}",
                if placement_count == 1 { "" } else { "s" }
            ));
        }
        if child_outputs > 0 {
            deps.push(format!(
                "{child_outputs} routed output{}",
                if child_outputs == 1 { "" } else { "s" }
            ));
        }
        if incoming_sends > 0 {
            deps.push(format!(
                "{incoming_sends} incoming send{}",
                if incoming_sends == 1 { "" } else { "s" }
            ));
        }
        if !chain_ids.is_empty() {
            deps.push(format!(
                "{} effect{}",
                chain_ids.len(),
                if chain_ids.len() == 1 { "" } else { "s" }
            ));
        }
        if duck_count > 0 {
            deps.push(format!(
                "{duck_count} duck{}",
                if duck_count == 1 { "" } else { "s" }
            ));
        }
        if mod_count > 0 {
            deps.push(format!(
                "{mod_count} modulation{}",
                if mod_count == 1 { "" } else { "s" }
            ));
        }
        if macro_count > 0 {
            deps.push(format!(
                "{macro_count} macro binding{}",
                if macro_count == 1 { "" } else { "s" }
            ));
        }
        let role_label = rack.role.label();
        let detail = if deps.is_empty() {
            format!(
                "Delete {role_label} Rack '{}'?\nNo dependent lanes or routing · undoable with u.",
                rack.name
            )
        } else {
            format!(
                "Delete {role_label} Rack '{}'?\nAlso cleans up/reroutes {} · undoable with u.",
                rack.name,
                deps.join(", ")
            )
        };
        Ok((rack.name.clone(), detail))
    }

    pub(super) fn apply_set_filter_env_source(
        &mut self,
        device: Id,
        next: Option<Id>,
    ) -> Result<Outcome> {
        let edit = self.effect_edit(device, |d| match &mut d.kind {
            cadence_core::mixer::EffectKind::Filter(fp) => {
                fp.env_node_id = next;
                Ok(())
            }
            _ => bail!("Only Filter effects support a rhythmic envelope source"),
        })?;
        let label = match next {
            None => {
                let count = self.assets.filter_grooves.len();
                if count == 0 {
                    "Env Source → Groove Bank (empty · neutral pulse)".into()
                } else {
                    format!(
                        "Env Source → Groove Bank ({count} groove{})",
                        if count == 1 { "" } else { "s" }
                    )
                }
            }
            Some(nid) => format!(
                "Env Source → Node: {}",
                self.node(nid)
                    .map_or_else(|| "?".to_string(), |n| n.display_name())
            ),
        };
        let out = self.commit(vec![edit], label.clone())?;
        self.status = label;
        Ok(out)
    }

    pub(crate) fn request_delete_rack(&mut self, id: Id) -> Result<Outcome> {
        let (name, detail) = self.rack_delete_summary(id)?;
        let single_line = detail.replace('\n', " · ");
        self.open_confirm_overlay(ConfirmAction::DeleteRack(id));
        self.status = format!("{single_line} · y/Enter confirm · Esc cancel ({name})");
        Ok(Outcome::default())
    }

    pub(crate) fn delete_rack_safe(&mut self, id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let rack = project.rack(id).context("Rack missing")?;
        let rack_name = rack.name.clone();
        let was_voice = rack.role == RackRole::Voice;
        let chain_ids: Vec<Id> = rack.chain.iter().map(|d| d.id).collect();
        let lane_ids: Vec<Id> = project
            .lanes
            .iter()
            .filter(|l| l.rack == id)
            .map(|l| l.id)
            .collect();
        let mut edits = Vec::new();
        let mut rerouted = 0usize;

        for other in &project.racks {
            if other.id == id {
                continue;
            }
            let routes_here = other.out.output == RackRef::Rack(id);
            let sends_here = other.out.sends.iter().any(|s| s.target == id);
            if routes_here || sends_here {
                if routes_here {
                    rerouted += 1;
                }
                edits.push(Edit::UpdateRackMeta {
                    id: other.id,
                    name: None,
                    output: routes_here.then_some(RackRef::Master),
                    sends: sends_here.then(|| {
                        other
                            .out
                            .sends
                            .iter()
                            .filter(|s| s.target != id)
                            .cloned()
                            .collect()
                    }),
                });
            }
        }
        for d in &project.ducks {
            if d.target == RackRef::Rack(id) || lane_ids.contains(&d.source_lane) {
                edits.push(Edit::RemoveDuck { id: d.id });
            }
        }
        for &lane_id in &lane_ids {
            edits.push(Edit::RemoveLane { id: lane_id });
        }
        for m in &project.modulations {
            if Self::param_targets_rack(m.target, id, &chain_ids, &lane_ids) {
                edits.push(Edit::RemoveModulation { id: m.id });
            }
        }
        push_clear_pinned_values(
            project,
            |addr| Self::param_targets_rack(addr, id, &chain_ids, &lane_ids),
            &mut edits,
        );
        edits.push(Edit::RemoveRack { id });

        let label = if !lane_ids.is_empty() {
            format!(
                "Deleted Rack '{rack_name}' ({} lane{} removed) · Cmd/Ctrl+Z undoes",
                lane_ids.len(),
                if lane_ids.len() == 1 { "" } else { "s" }
            )
        } else if rerouted > 0 {
            format!("Deleted Rack '{rack_name}' ({rerouted} rerouted)")
        } else {
            format!("Deleted Rack '{rack_name}' · Cmd/Ctrl+Z undoes")
        };

        let was_viewing_deleted = self.detail == Detail::Rack(RackRef::Rack(id))
            || matches!(self.detail, Detail::Lane(lid) if lane_ids.contains(&lid))
            || matches!(self.detail, Detail::Effect(dev) if chain_ids.contains(&dev));

        let out = self.commit(edits, label)?;
        if self
            .selected_lane
            .is_some_and(|lid| lane_ids.contains(&lid))
        {
            self.selected_lane = self.doc.project().lanes.first().map(|l| l.id);
        }
        let next_rack = if was_voice {
            self.doc
                .project()
                .voice_racks()
                .next()
                .map_or(RackRef::Master, |r| RackRef::Rack(r.id))
        } else {
            RackRef::Master
        };
        if self.selected_rack == RackRef::Rack(id) {
            self.selected_rack = next_rack;
        }
        if was_viewing_deleted {
            self.rack_ui.zone_cursor = 0;
            self.rack_ui.panel_slot = 0;
            self.rack_ui.patchbay_cable_id = None;
            self.control_cursor = 0;
            self.selected_rack = next_rack;
            self.show_detail(Detail::Rack(next_rack));
        }
        self.normalize_focus();
        Ok(out)
    }
}

/// Emit `SetSectionValue` / `SetInstanceValue` clears for any pinned parameter matching `pred`.
pub(super) fn push_clear_pinned_values(
    project: &Project,
    pred: impl Fn(ParamAddress) -> bool,
    edits: &mut Vec<Edit>,
) {
    for section in &project.sections {
        for &(address, _) in &section.values {
            if pred(address) {
                edits.push(Edit::SetSectionValue {
                    section: section.id,
                    address,
                    value: None,
                });
            }
        }
    }
    for instance in &project.instances {
        for &(address, _) in &instance.values {
            if pred(address) {
                edits.push(Edit::SetInstanceValue {
                    instance: instance.id,
                    address,
                    value: None,
                });
            }
        }
    }
}
