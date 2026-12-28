//! Sound Rack lifecycle, stereo effect chains, routing, and safe-delete action handlers.
use crate::*;

impl App {
    pub(crate) fn apply_create_rack(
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
                let id = self.doc().fresh_ids(1)?[0];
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
                let id = self.doc().fresh_ids(1)?[0];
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

    pub(crate) fn apply_rename_rack(&mut self, rack: Id, name: String) -> Result<Outcome> {
        let trimmed = drafts::form::validate_printable_name("Rack", &name, 80)?;
        ensure!(
            !trimmed.eq_ignore_ascii_case("Master"),
            "Rack name 'Master' is reserved"
        );
        ensure!(
            !self
                .doc()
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

    pub(crate) fn apply_add_effect(&mut self, rack: RackRef, kind: String) -> Result<Outcome> {
        let id = self.doc().fresh_ids(1)?[0];
        let mut device = EffectDevice::from_kind_name(id, &kind)
            .with_context(|| format!("Effects: {}", EffectDevice::kind_names_hint()))?;
        if device.supports_param(EffectParam::Mix) {
            if matches!(rack, RackRef::Rack(rid) if self.rack(rid).is_some_and(|r| r.role() == RackRole::Return))
            {
                device.write_normalized(EffectParam::Mix, 1.0)?;
            } else if device.prefers_subtle_insert_mix() {
                device.write_normalized(EffectParam::Mix, 0.3)?;
            }
        }
        let in_same_rack = self.detail() == Detail::Rack(rack);
        let out = self.commit(
            vec![Edit::AddEffect {
                rack,
                device,
                index: None,
            }],
            format!("Added {kind} device {id}"),
        )?;
        self.workspace_mut().select_rack(rack);
        if in_same_rack {
            self.set_rack_chain_focus(rack, RackChainFocus::Effect(id));
        } else {
            self.push_back();
            self.show_detail(Detail::Effect(id));
        }
        Ok(out)
    }

    pub(crate) fn apply_move_effect(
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

    pub(crate) fn apply_set_effect_bypass(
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

    pub(crate) fn apply_rename_effect(&mut self, device: Id, name: String) -> Result<Outcome> {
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

    pub(crate) fn apply_set_rack_output(&mut self, rack: Id, output: RackRef) -> Result<Outcome> {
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

    pub(crate) fn apply_set_rack_send(
        &mut self,
        rack: Id,
        target: Id,
        amount: Option<f32>,
    ) -> Result<Outcome> {
        let mut edits = Vec::new();
        push_rack_send(self.project(), rack, target, amount, &mut edits)?;
        self.commit(edits, "Updated Rack send".into())
    }

    pub(crate) fn apply_rack_add_modulator(
        &mut self,
        rack: RackRef,
        kind: cadence_core::mixer::RackModKindTag,
        name: Option<String>,
    ) -> Result<Outcome> {
        let rack_obj = self.rack_ref(rack).context("Rack missing")?;
        ensure!(
            rack_obj.modulators.len() < cadence_core::mixer::MAX_RACK_MODULATORS,
            "Rack already has the maximum {} modulators",
            cadence_core::mixer::MAX_RACK_MODULATORS
        );
        let mod_id = rack_obj.next_modulator_id();
        let mod_name = match name {
            Some(raw) => drafts::form::validate_printable_name("Modulator", &raw, 48)?,
            None => crate::rack::next_rack_modulator_name(rack_obj, kind),
        };
        let modulator = cadence_core::mixer::RackModulator {
            id: mod_id,
            name: mod_name.clone(),
            kind: kind.default_kind(),
            bypassed: false,
            trigger_lane: None,
        };
        let rack_name = self.rack_name(rack).to_string();
        let out = self.commit(
            vec![Edit::AddRackModulator { rack, modulator }],
            format!("Added {mod_name} to {rack_name}"),
        )?;
        if self.detail() == Detail::Rack(rack) {
            self.set_rack_chain_focus(rack, RackChainFocus::Modulator(mod_id));
        }
        Ok(out)
    }

    pub(crate) fn apply_rack_remove_modulator(
        &mut self,
        rack: RackRef,
        modulator: u16,
    ) -> Result<Outcome> {
        let project = self.doc().project();
        let rack_obj = project.rack_ref(rack).context("Rack missing")?;
        let mod_name = rack_obj
            .modulator(modulator)
            .context("Rack modulator missing")?
            .name
            .clone();
        let link_ids: Vec<u16> = rack_obj
            .mod_links
            .iter()
            .filter(|l| l.from_mod == modulator)
            .map(|l| l.id)
            .collect();
        let matches_mod = |addr: ParamRef| match addr {
            ParamRef::RackMod {
                rack: r,
                modulator: m,
                ..
            } => r == rack && m == modulator,
            ParamRef::RackModLink { rack: r, link } => r == rack && link_ids.contains(&link),
            _ => false,
        };
        let mut edits: Vec<Edit> = project
            .modulations
            .iter()
            .filter(|m| matches_mod(m.target))
            .map(|m| Edit::RemoveModulation { id: m.id })
            .collect();
        push_clear_pinned_values(project, matches_mod, &mut edits);
        edits.push(Edit::RemoveRackModulator { rack, modulator });
        self.commit(edits, format!("Removed modulator {mod_name}"))
    }

    pub(crate) fn apply_rack_set_modulator_bypass(
        &mut self,
        rack: RackRef,
        modulator: u16,
        bypassed: bool,
    ) -> Result<Outcome> {
        let mod_name = self
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .context("Rack modulator missing")?
            .name
            .clone();
        self.commit(
            vec![Edit::UpdateRackModulator {
                rack,
                modulator,
                name: None,
                bypassed: Some(bypassed),
                trigger_lane: None,
            }],
            format!(
                "{} {mod_name}",
                if bypassed { "Bypassed" } else { "Enabled" }
            ),
        )
    }

    pub(crate) fn apply_rack_set_modulator_trigger_lane(
        &mut self,
        rack: RackRef,
        modulator: u16,
        lane: Option<Id>,
    ) -> Result<Outcome> {
        let mod_name = self
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .context("Rack modulator missing")?
            .name
            .clone();
        let lane_label = match lane {
            Some(lid) => self
                .lane(lid)
                .map(|l| l.name.clone())
                .context("Trigger lane missing")?,
            None => "Any Incoming".into(),
        };
        self.commit(
            vec![Edit::UpdateRackModulator {
                rack,
                modulator,
                name: None,
                bypassed: None,
                trigger_lane: Some(lane),
            }],
            format!("{mod_name} trigger → {lane_label}"),
        )
    }

    pub(crate) fn apply_rack_add_mod_link(
        &mut self,
        rack: RackRef,
        from_mod: u16,
        target: cadence_core::mixer::RackModTarget,
        amount: f32,
    ) -> Result<Outcome> {
        ensure!(amount.is_finite(), "Modulation depth must be finite");
        let rack_obj = self.rack_ref(rack).context("Rack missing")?;
        let mod_name = rack_obj
            .modulator(from_mod)
            .context("Rack modulator missing")?
            .name
            .clone();
        ensure!(
            rack_obj.mod_links.len() < cadence_core::mixer::MAX_RACK_MOD_LINKS,
            "Rack already has the maximum {} modulation links",
            cadence_core::mixer::MAX_RACK_MOD_LINKS
        );
        ensure!(
            !rack_obj
                .mod_links
                .iter()
                .any(|l| l.from_mod == from_mod && l.target == target),
            "Modulator '{mod_name}' already targets that parameter"
        );
        let link_id = rack_obj.next_mod_link_id();
        let clamped = amount.clamp(-1.0, 1.0);
        let link = cadence_core::mixer::RackModLink::new(link_id, from_mod, target, clamped);
        self.commit(
            vec![Edit::AddRackModLink { rack, link }],
            format!(
                "Linked {mod_name} → {} ({:+.0}%)",
                self.project().format_rack_mod_target(rack, target),
                clamped * 100.0
            ),
        )
    }

    pub(crate) fn apply_rack_remove_mod_link(
        &mut self,
        rack: RackRef,
        link: u16,
    ) -> Result<Outcome> {
        let project = self.doc().project();
        let rack_obj = project.rack_ref(rack).context("Rack missing")?;
        ensure!(rack_obj.mod_link(link).is_some(), "Modulation link missing");
        let matches_link = |addr: ParamRef| matches!(addr, ParamRef::RackModLink { rack: r, link: l } if r == rack && l == link);
        let mut edits: Vec<Edit> = project
            .modulations
            .iter()
            .filter(|m| matches_link(m.target))
            .map(|m| Edit::RemoveModulation { id: m.id })
            .collect();
        push_clear_pinned_values(project, matches_link, &mut edits);
        edits.push(Edit::RemoveRackModLink { rack, link });
        self.commit(edits, "Removed rack modulation link".into())
    }

    pub(crate) fn apply_set_filter_env_source(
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
                let count = self.filter_grooves().len();
                if count == 0 {
                    "Env Source → Groove Bank (empty · neutral pulse)".into()
                } else {
                    format!(
                        "Env Source → Groove Bank ({count} groove{})",
                        if count == 1 { "" } else { "s" }
                    )
                }
            }
            Some(nid) => format!("Env Source → Node: {}", self.project().node_name(nid)),
        };
        let out = self.commit(vec![edit], label.clone())?;
        self.set_status(label);
        Ok(out)
    }
}

/// Emit `SetSectionValue` / `SetInstanceValue` clears for any pinned parameter matching `pred`.
pub(super) fn push_clear_pinned_values(
    project: &Project,
    pred: impl Fn(ParamRef) -> bool,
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

/// A send and its dependent values change together. The return may be
/// created earlier in the same transaction.
pub(crate) fn push_rack_send(
    project: &Project,
    rack: Id,
    target: Id,
    amount: Option<f32>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    let mut sends = project
        .rack(rack)
        .context("Rack missing")?
        .out
        .sends
        .clone();
    if let Some(amount) = amount {
        if let Some(s) = sends.iter_mut().find(|s| s.target == target) {
            s.amount = amount;
        } else {
            sends.push(RackSend { target, amount });
        }
    } else {
        sends.retain(|s| s.target != target);
        let matches_send = |addr: ParamRef| {
            matches!(
                addr,
                ParamRef::Send {
                    rack: RackRef::Rack(r),
                    target: send_target,
                } if r == rack && send_target == target
            )
        };
        for m in &project.modulations {
            if matches_send(m.target) {
                edits.push(Edit::RemoveModulation { id: m.id });
            }
        }
        push_clear_pinned_values(project, matches_send, edits);
    }
    edits.push(Edit::UpdateRackMeta {
        id: rack,
        name: None,
        output: None,
        sends: Some(sends),
    });
    Ok(())
}
