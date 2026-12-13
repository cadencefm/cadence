//! Sound Rack lifecycle, stereo effect chains, routing, and safe-delete action handlers.
use crate::*;
use cadence_core::mixer::EffectKindTag;

use crate::live_session::{MixFlag, SwitchIntent};

/// Only these subjects own mute and solo switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixTarget {
    Lane(Id),
    Rack(RackRef),
    Zone { rack: Id, zone: u16 },
}

impl MixTarget {
    pub(crate) fn toggle(self, flag: MixFlag) -> Request {
        Request::Switch(self, flag, SwitchIntent::Toggle)
    }

    pub(super) fn change(
        self,
        app: &mut App,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<Outcome> {
        match self {
            Self::Lane(lane) => app.switch_lane(lane, flag, intent),
            Self::Rack(rack) => app.switch_rack(rack, flag, intent),
            Self::Zone { rack, zone } => {
                let target = app
                    .voice_patch(rack)
                    .context("Sound Rack missing")?
                    .zone(zone)
                    .with_context(|| format!("Zone z{zone} missing"))?;
                let (edit, verb) = match flag {
                    MixFlag::Mute => {
                        let muted = intent.resolve(|| target.muted);
                        (
                            Edit::SetRackZoneMuted { rack, zone, muted },
                            if muted { "Muted" } else { "Unmuted" },
                        )
                    }
                    MixFlag::Solo => {
                        let solo = intent.resolve(|| target.solo);
                        (
                            Edit::SetRackZoneSolo { rack, zone, solo },
                            if solo { "Soloed" } else { "Unsoloed" },
                        )
                    }
                };
                let label = format!("{verb} zone {}", target.name);
                app.commit(vec![edit], label)
            }
        }
    }
}

/// A material toggle follows the initiating lens scope. An explicit project edit
/// addresses the named definition directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypassTarget {
    Node(Id),
    Module { rack: Id, zone: u16, module: u16 },
    Effect(Id),
    RackMod { rack: RackRef, modulator: u16 },
}

impl BypassTarget {
    pub(crate) fn toggle(self) -> Request {
        Request::Bypass(self, SwitchIntent::Toggle)
    }

    pub(super) fn change(self, app: &mut App, intent: SwitchIntent) -> Result<Outcome> {
        match self {
            Self::Node(id) => app.apply_set_node_bypass(id, intent),
            Self::Module { rack, zone, module } => {
                app.apply_rack_set_module_bypass(rack, zone, module, intent)
            }
            Self::Effect(id) => app.apply_set_effect_bypass(id, intent),
            Self::RackMod { rack, modulator } => {
                app.apply_rack_set_modulator_bypass(rack, modulator, intent)
            }
        }
    }
}

/// Shared descriptions keep the same searchable vocabulary on both insert menus.
pub(crate) fn effect_description(kind: EffectKindTag) -> &'static str {
    match kind {
        EffectKindTag::Eq => {
            "3-band parametric equalizer with high-pass filter and sweepable mid Q"
        }
        EffectKindTag::Filter => "Resonant SVF / Acid 303 filter with rhythmic envelope",
        EffectKindTag::Compressor => "Feed-forward bus compressor with gain reduction metering",
        EffectKindTag::Limiter => "Lookahead brickwall peak limiter",
        EffectKindTag::Drive => "Waveshaper distortion, saturation and overdrive with tone filter",
        EffectKindTag::Delay => "Tempo-synced ping-pong stereo delay",
        EffectKindTag::Chorus => "Modulated stereo BBD-style chorus widener",
        EffectKindTag::Reverb => "Algorithmic stereo reverb with coprime FDN delays",
    }
}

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
                let id = self.document().fresh_ids(1)?[0];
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
                let id = self.document().fresh_ids(1)?[0];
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

    pub(super) fn apply_add_effect(
        &mut self,
        rack: RackRef,
        kind: EffectKindTag,
    ) -> Result<Outcome> {
        let id = self.document().fresh_ids(1)?[0];
        let mut device = kind.default_device(id);
        if device.supports_param(EffectParam::Mix) {
            if self
                .rack_ref(rack)
                .is_some_and(|r| r.role() == RackRole::Return)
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
            format!("Added {} device {id}", kind.label()),
        )?;
        self.set_selected_rack(rack);
        if in_same_rack {
            self.set_rack_chain_focus(rack, RackChainFocus::Effect(id));
        } else {
            self.push_back();
            self.show_detail(Detail::Effect(id));
        }
        Ok(out)
    }

    pub(crate) fn effect_delete_summary(&self, device: Id) -> Result<String> {
        let (owner, dev) = self.effect(device).context("Effect missing")?;
        let owner_name = self.rack_name(owner);
        let project = self.project();
        let mods = project
            .modulations
            .iter()
            .filter(|m| {
                matches!(
                    m.target,
                    ParamRef::Effect { device: d, .. } if d == device
                )
            })
            .count();
        let macro_bindings: usize = project
            .macros
            .iter()
            .map(|mac| {
                mac.bindings
                    .iter()
                    .filter(
                        |b| matches!(b.target, ParamRef::Effect { device: d, .. } if d == device),
                    )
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
        self.set_status(msg);
        Ok(Outcome::default())
    }

    pub(super) fn apply_delete_effect(&mut self, device: Id) -> Result<Outcome> {
        let (owner, dev) = self.effect(device).context("Effect missing")?;
        let name = dev.name.clone();
        let project = self.project();
        let pruned_link_ids: Vec<u16> = project
            .rack_ref(owner)
            .map(|r| {
                r.mod_links
                    .iter()
                    .filter(|l| {
                        matches!(
                            l.target,
                            cadence_core::mixer::RackModTarget::Effect { device: d, .. }
                                if d == device
                        )
                    })
                    .map(|l| l.id)
                    .collect()
            })
            .unwrap_or_default();
        let matches_dev = |addr: ParamRef| {
            matches!(addr, ParamRef::Effect { device: target_dev, .. } if target_dev == device)
                || matches!(addr, ParamRef::RackModLink { rack: r, link } if r == owner && pruned_link_ids.contains(&link))
        };
        let mut edits: Vec<Edit> = project
            .modulations
            .iter()
            .filter(|m| matches_dev(m.target))
            .map(|m| Edit::RemoveModulation { id: m.id })
            .collect();
        push_clear_pinned_values(project, matches_dev, &mut edits);
        edits.push(Edit::RemoveEffect { device });
        let out = self.commit(edits, format!("Deleted effect {name}"))?;
        if self.detail() == Detail::Effect(device) {
            self.set_selected_rack(owner);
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
        intent: SwitchIntent,
    ) -> Result<Outcome> {
        let effect = self.effect(device).context("Effect missing")?.1;
        let bypassed = intent.resolve(|| effect.bypassed);
        let name = effect.name.clone();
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
        let mut edits = Vec::new();
        push_rack_send(self.project(), rack, target, amount, &mut edits)?;
        self.commit(edits, "Updated Rack send".into())
    }

    pub(super) fn apply_rack_add_modulator(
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

    pub(super) fn apply_rack_remove_modulator(
        &mut self,
        rack: RackRef,
        modulator: u16,
    ) -> Result<Outcome> {
        let project = self.project();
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

    pub(super) fn apply_rack_set_modulator_bypass(
        &mut self,
        rack: RackRef,
        modulator: u16,
        intent: SwitchIntent,
    ) -> Result<Outcome> {
        let m = self
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .context("Rack modulator missing")?;
        let bypassed = intent.resolve(|| m.bypassed);
        let mod_name = m.name.clone();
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

    pub(super) fn apply_rack_set_modulator_trigger_lane(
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

    pub(super) fn apply_rack_add_mod_link(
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

    pub(super) fn apply_rack_remove_mod_link(
        &mut self,
        rack: RackRef,
        link: u16,
    ) -> Result<Outcome> {
        let project = self.project();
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

    fn param_targets_rack(addr: ParamRef, id: Id, chain_ids: &[Id], lane_ids: &[Id]) -> bool {
        match addr {
            _ if addr.as_voice().is_some_and(|(rid, _)| rid == id) => true,
            ParamRef::Out { rack, .. }
            | ParamRef::RackMod { rack, .. }
            | ParamRef::RackModLink { rack, .. } => rack == RackRef::Rack(id),
            ParamRef::Send { rack, target } => rack == RackRef::Rack(id) || target == id,
            ParamRef::Effect { device, .. } => chain_ids.contains(&device),
            ParamRef::Lane { lane, .. } => lane_ids.contains(&lane),
            ParamRef::Rack { .. }
            | ParamRef::Zone { .. }
            | ParamRef::Module { .. }
            | ParamRef::Cable { .. }
            | ParamRef::Macro { .. }
            | ParamRef::Node { .. }
            | ParamRef::Placement { .. }
            | ParamRef::Song { .. }
            | ParamRef::Section { .. } => false,
        }
    }

    pub(crate) fn rack_delete_summary(&self, id: Id) -> Result<String> {
        let project = self.project();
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
        let role_label = rack.role().label();
        let detail = if deps.is_empty() {
            format!(
                "Delete {role_label} Rack '{}'?\nNo dependent lanes or routing.",
                rack.name
            )
        } else {
            format!(
                "Delete {role_label} Rack '{}'?\nAlso cleans up/reroutes {}.",
                rack.name,
                deps.join(", ")
            )
        };
        Ok(detail)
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
            Some(nid) => format!(
                "Env Source → Node: {}",
                self.node(nid)
                    .map_or_else(|| "?".to_string(), |n| n.display_name())
            ),
        };
        let out = self.commit(vec![edit], label.clone())?;
        self.set_status(label);
        Ok(out)
    }

    pub(crate) fn request_delete_rack(&mut self, id: Id) -> Result<Outcome> {
        let detail = self.rack_delete_summary(id)?;
        let single_line = detail.replace('\n', " · ");
        self.open_confirm_overlay(ConfirmAction::DeleteRack(id));
        self.set_status(single_line);
        Ok(Outcome::default())
    }

    pub(super) fn delete_rack_safe(&mut self, id: Id) -> Result<Outcome> {
        let project = self.project();
        let rack = project.rack(id).context("Rack missing")?;
        let rack_name = rack.name.clone();
        let was_voice = rack.role() == RackRole::Voice;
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
                "Deleted Rack '{rack_name}' ({} lane{} removed)",
                lane_ids.len(),
                if lane_ids.len() == 1 { "" } else { "s" }
            )
        } else if rerouted > 0 {
            format!("Deleted Rack '{rack_name}' ({rerouted} rerouted)")
        } else {
            format!("Deleted Rack '{rack_name}'")
        };

        let was_viewing_deleted = self.detail() == Detail::Rack(RackRef::Rack(id))
            || matches!(self.detail(), Detail::Effect(dev) if chain_ids.contains(&dev));

        let out = self.commit(edits, label)?;
        if self
            .selected_lane()
            .is_some_and(|lid| lane_ids.contains(&lid))
        {
            self.select_lane(self.project().lanes.first().map(|l| l.id));
        }
        let next_rack = if was_voice {
            self.project()
                .voice_racks()
                .next()
                .map_or(RackRef::Master, |r| RackRef::Rack(r.id))
        } else {
            RackRef::Master
        };
        if self.selected_rack() == RackRef::Rack(id) {
            self.set_selected_rack(next_rack);
        }
        if was_viewing_deleted {
            self.set_selected_rack(next_rack);
            self.show_detail(Detail::Rack(next_rack));
        }
        self.normalize_focus();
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
