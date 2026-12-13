//! Sound Rack lifecycle, stereo effect chains, routing, and safe-delete action handlers.
use crate::*;
use crate::{document::SongEdit, workspace::RackEdit};
use cadence_core::mixer::EffectKindTag;

use crate::live_session::{MixFlag, SwitchIntent};

/// Only these subjects own mute and solo switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixTarget {
    Lane(Id),
    Rack(RackRef),
    Zone { rack: Id, zone: u16 },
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

pub(super) enum Bypass {
    MuteRack(Id),
    Edit(Box<SongEdit>),
}

impl BypassTarget {
    pub(super) fn plan(self, document: &Document, intent: SwitchIntent) -> Result<Bypass> {
        let edit = match self {
            Self::Node(id) => document.apply_set_node_bypass(id, intent)?,
            Self::Module { rack, zone, module } => {
                let module_ref = document
                    .authored_project()
                    .voice_patch(rack)
                    .context("Sound Rack missing")?
                    .zone(zone)
                    .context("Zone missing")?
                    .module(module)
                    .context("Module missing")?;
                if matches!(intent, SwitchIntent::Toggle) && !module_ref.kind.tag().is_bypassable()
                {
                    return Ok(Bypass::MuteRack(rack));
                }
                document.apply_rack_set_module_bypass(rack, zone, module, intent)?
            }
            Self::Effect(id) => document.apply_set_effect_bypass(id, intent)?,
            Self::RackMod { rack, modulator } => {
                document.apply_rack_set_modulator_bypass(rack, modulator, intent)?
            }
        };
        Ok(Bypass::Edit(Box::new(edit)))
    }
}

impl Document {
    pub(super) fn apply_set_node_bypass(
        &self,
        node: Id,
        intent: crate::live_session::SwitchIntent,
    ) -> Result<crate::document::SongEdit> {
        let target = self.authored_project().node(node).context("Node missing")?;
        let name = target.display_name();
        let NodeBody::Apply { op, bypassed, .. } = &target.body else {
            bail!("'{name}' is not a transform stage");
        };
        ensure!(op.can_bypass(), "{} cannot be bypassed", op.label());
        let bypassed = intent.resolve(|| *bypassed);
        let state = if bypassed { "bypassed" } else { "active" };
        let edit = crate::document::SongEdit::new(
            vec![Edit::SetNodeBypass { node, bypassed }],
            format!("Node '{name}' {state}"),
        );
        Ok(match intent {
            crate::live_session::SwitchIntent::Toggle => edit.material(),
            crate::live_session::SwitchIntent::Set(_) => edit,
        })
    }

    pub(super) fn zone_switch(
        &self,
        rack: Id,
        zone: u16,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<SongEdit> {
        let target = self
            .authored_project()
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
        Ok(SongEdit::new(vec![edit], label))
    }

    pub(super) fn create_rack(
        &self,
        name: String,
        role: RackRole,
        sound: Option<RackPatch>,
    ) -> Result<SongEdit> {
        let id = self.fresh_ids(1)?[0];
        let rack = match role {
            RackRole::Voice => Rack::voice(id, name, sound.context("Voice Rack needs a patch")?),
            RackRole::Bus => Rack::bus(id, name),
            RackRole::Return => Rack::return_rack(id, name),
            RackRole::Master => bail!("Master Rack already exists and cannot be duplicated"),
        };
        let label = format!("Created {} Rack {id}", role.label());
        Ok(SongEdit::new(vec![Edit::CreateRack { rack }], label).rack(RackEdit::Created(id)))
    }

    pub(super) fn apply_rename_rack(&self, rack: Id, name: String) -> Result<SongEdit> {
        let trimmed = drafts::form::validate_printable_name("Rack", &name, 80)?;
        ensure!(
            !trimmed.eq_ignore_ascii_case("Master"),
            "Rack name 'Master' is reserved"
        );
        ensure!(
            !self
                .authored_project()
                .racks
                .iter()
                .any(|r| r.id != rack && r.name.eq_ignore_ascii_case(&trimmed)),
            "A Rack named '{trimmed}' already exists"
        );
        let old_name = self
            .authored_project()
            .rack(rack)
            .context("Rack missing")?
            .name
            .clone();
        Ok(SongEdit::new(
            vec![Edit::UpdateRackMeta {
                id: rack,
                name: Some(trimmed.clone()),
                output: None,
                sends: None,
            }],
            format!("Renamed Rack '{old_name}' → '{trimmed}'"),
        ))
    }

    pub(super) fn apply_add_effect(&self, rack: RackRef, kind: EffectKindTag) -> Result<SongEdit> {
        let id = self.fresh_ids(1)?[0];
        let mut device = kind.default_device(id);
        if device.supports_param(EffectParam::Mix) {
            if self
                .authored_project()
                .rack_ref(rack)
                .is_some_and(|r| r.role() == RackRole::Return)
            {
                device.write_normalized(EffectParam::Mix, 1.0)?;
            } else if device.prefers_subtle_insert_mix() {
                device.write_normalized(EffectParam::Mix, 0.3)?;
            }
        }
        Ok(SongEdit::new(
            vec![Edit::AddEffect {
                rack,
                device,
                index: None,
            }],
            format!("Added {} device {id}", kind.label()),
        )
        .rack(RackEdit::AddedEffect(rack, id)))
    }

    pub(crate) fn effect_delete_summary(&self, device: Id) -> Result<String> {
        let (owner, dev) = self
            .authored_project()
            .device(device)
            .context("Effect missing")?;
        let owner_name = self
            .authored_project()
            .rack_name(owner)
            .context("Rack missing")?;
        let project = self.authored_project();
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

    pub(super) fn apply_delete_effect(&self, device: Id) -> Result<SongEdit> {
        let (owner, dev) = self
            .authored_project()
            .device(device)
            .context("Effect missing")?;
        let name = dev.name.clone();
        let project = self.authored_project();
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
        Ok(SongEdit::new(edits, format!("Deleted effect {name}")))
    }

    pub(super) fn apply_move_effect(
        &self,
        device: Id,
        rack: RackRef,
        position: usize,
    ) -> Result<SongEdit> {
        let dest_name = self
            .authored_project()
            .rack_name(rack)
            .context("Rack missing")?
            .to_string();
        Ok(SongEdit::new(
            vec![Edit::MoveEffect {
                device,
                target_rack: rack,
                target_slot: Some(position),
            }],
            format!("Moved effect {device} → {dest_name} slot {}", position + 1),
        )
        .rack(RackEdit::MovedEffect { rack, device }))
    }

    pub(super) fn apply_set_effect_bypass(
        &self,
        device: Id,
        intent: SwitchIntent,
    ) -> Result<SongEdit> {
        let effect = self
            .authored_project()
            .device(device)
            .context("Effect missing")?
            .1;
        let bypassed = intent.resolve(|| effect.bypassed);
        let name = effect.name.clone();
        Ok(SongEdit::new(
            vec![Edit::UpdateEffect {
                device,
                name: None,
                bypassed: Some(bypassed),
                kind: None,
            }],
            format!("{} {}", name, if bypassed { "bypassed" } else { "active" }),
        ))
    }

    pub(super) fn apply_rename_effect(&self, device: Id, name: String) -> Result<SongEdit> {
        let trimmed = drafts::form::validate_printable_name("Effect", &name, 80)?;
        let old_name = self
            .authored_project()
            .device(device)
            .context("Effect missing")?
            .1
            .name
            .clone();
        Ok(SongEdit::new(
            vec![Edit::UpdateEffect {
                device,
                name: Some(trimmed.clone()),
                bypassed: None,
                kind: None,
            }],
            format!("Renamed effect '{old_name}' → '{trimmed}'"),
        ))
    }

    pub(super) fn apply_set_rack_output(&self, rack: Id, output: RackRef) -> Result<SongEdit> {
        let rack_name = self
            .authored_project()
            .rack(rack)
            .context("Rack missing")?
            .name
            .clone();
        let out_name = self
            .authored_project()
            .rack_name(output)
            .context("Rack missing")?
            .to_string();
        Ok(SongEdit::new(
            vec![Edit::UpdateRackMeta {
                id: rack,
                name: None,
                output: Some(output),
                sends: None,
            }],
            format!("{rack_name} output → {out_name}"),
        ))
    }

    pub(super) fn apply_set_rack_send(
        &self,
        rack: Id,
        target: Id,
        amount: Option<f32>,
    ) -> Result<SongEdit> {
        let mut edits = Vec::new();
        push_rack_send(self.authored_project(), rack, target, amount, &mut edits)?;
        Ok(SongEdit::new(edits, "Updated Rack send".into()))
    }

    pub(super) fn apply_rack_add_modulator(
        &self,
        rack: RackRef,
        kind: cadence_core::mixer::RackModKindTag,
        name: Option<String>,
    ) -> Result<SongEdit> {
        let rack_obj = self
            .authored_project()
            .rack_ref(rack)
            .context("Rack missing")?;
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
        let rack_name = self
            .authored_project()
            .rack_name(rack)
            .context("Rack missing")?
            .to_string();
        Ok(SongEdit::new(
            vec![Edit::AddRackModulator { rack, modulator }],
            format!("Added {mod_name} to {rack_name}"),
        )
        .rack(RackEdit::AddedModulator(rack, mod_id)))
    }

    pub(super) fn apply_rack_remove_modulator(
        &self,
        rack: RackRef,
        modulator: u16,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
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
        Ok(SongEdit::new(
            edits,
            format!("Removed modulator {mod_name}"),
        ))
    }

    pub(super) fn apply_rack_set_modulator_bypass(
        &self,
        rack: RackRef,
        modulator: u16,
        intent: SwitchIntent,
    ) -> Result<SongEdit> {
        let m = self
            .authored_project()
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .context("Rack modulator missing")?;
        let bypassed = intent.resolve(|| m.bypassed);
        let mod_name = m.name.clone();
        Ok(SongEdit::new(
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
        ))
    }

    pub(super) fn apply_rack_set_modulator_trigger_lane(
        &self,
        rack: RackRef,
        modulator: u16,
        lane: Option<Id>,
    ) -> Result<SongEdit> {
        let mod_name = self
            .authored_project()
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .context("Rack modulator missing")?
            .name
            .clone();
        let lane_label = match lane {
            Some(lid) => self
                .authored_project()
                .lane(lid)
                .map(|l| l.name.clone())
                .context("Trigger lane missing")?,
            None => "Any Incoming".into(),
        };
        Ok(SongEdit::new(
            vec![Edit::UpdateRackModulator {
                rack,
                modulator,
                name: None,
                bypassed: None,
                trigger_lane: Some(lane),
            }],
            format!("{mod_name} trigger → {lane_label}"),
        ))
    }

    pub(super) fn apply_rack_add_mod_link(
        &self,
        rack: RackRef,
        from_mod: u16,
        target: cadence_core::mixer::RackModTarget,
        amount: f32,
    ) -> Result<SongEdit> {
        ensure!(amount.is_finite(), "Modulation depth must be finite");
        let rack_obj = self
            .authored_project()
            .rack_ref(rack)
            .context("Rack missing")?;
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
        Ok(SongEdit::new(
            vec![Edit::AddRackModLink { rack, link }],
            format!(
                "Linked {mod_name} → {} ({:+.0}%)",
                self.authored_project().format_rack_mod_target(rack, target),
                clamped * 100.0
            ),
        ))
    }

    pub(super) fn apply_rack_remove_mod_link(&self, rack: RackRef, link: u16) -> Result<SongEdit> {
        let project = self.authored_project();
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
        Ok(SongEdit::new(edits, "Removed rack modulation link".into()))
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
        let project = self.authored_project();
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

    pub(super) fn unlink_graph_cables(&self, cables: &[view::GraphCable]) -> Result<SongEdit> {
        use crate::view::GraphCable;
        use std::collections::{BTreeMap, BTreeSet};
        let mut edits: Vec<Edit> = Vec::new();
        let mut mod_ids: BTreeSet<Id> = BTreeSet::new();
        let mut duck_ids: BTreeSet<Id> = BTreeSet::new();
        let mut send_removals: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
        let mut bus_resets: BTreeSet<Id> = BTreeSet::new();
        let mut filter_env_devs: BTreeSet<Id> = BTreeSet::new();
        let mut macro_binding_removals: BTreeMap<u8, Vec<usize>> = BTreeMap::new();

        for cable in cables {
            match *cable {
                GraphCable::Modulation(id) => {
                    mod_ids.insert(id);
                }
                GraphCable::Duck(id) => {
                    duck_ids.insert(id);
                }
                GraphCable::Send { source, target, .. } => {
                    send_removals.entry(source).or_default().insert(target);
                    for m in &self.authored_project().modulations {
                        if matches!(
                            m.target,
                            ParamRef::Send {
                                rack: RackRef::Rack(r),
                                target: ret,
                            } if r == source && ret == target
                        ) {
                            mod_ids.insert(m.id);
                        }
                    }
                }
                GraphCable::BusRoute { rack, .. } => {
                    bus_resets.insert(rack);
                }
                GraphCable::FilterEnv { device, .. } => {
                    filter_env_devs.insert(device);
                }
                GraphCable::MacroBinding { index, binding } => {
                    macro_binding_removals
                        .entry(index)
                        .or_default()
                        .push(binding);
                }
            }
        }
        for id in mod_ids {
            edits.push(Edit::RemoveModulation { id });
        }
        for id in duck_ids {
            edits.push(Edit::RemoveDuck { id });
        }
        let mut touched_racks: BTreeSet<Id> = send_removals.keys().copied().collect();
        touched_racks.extend(bus_resets.iter().copied());
        for rack_id in touched_racks {
            if let Some(r) = self.authored_project().rack(rack_id) {
                let sends = send_removals.get(&rack_id).map(|targets| {
                    r.out
                        .sends
                        .iter()
                        .filter(|s| !targets.contains(&s.target))
                        .cloned()
                        .collect()
                });
                let output = bus_resets.contains(&rack_id).then_some(RackRef::Master);
                edits.push(Edit::UpdateRackMeta {
                    id: rack_id,
                    name: None,
                    output,
                    sends,
                });
            }
        }
        for dev_id in filter_env_devs {
            edits.push(self.filter_source_edit(dev_id, None)?);
        }
        for (index, mut bindings) in macro_binding_removals {
            if let Some(mut mac) = self.authored_project().macro_control(index).cloned() {
                bindings.sort_unstable();
                bindings.dedup();
                for b_idx in bindings.into_iter().rev() {
                    if b_idx < mac.bindings.len() {
                        mac.bindings.remove(b_idx);
                    }
                }
                edits.push(Edit::PutMacro { macro_control: mac });
            }
        }
        let n = cables.len();
        Ok(SongEdit::new(edits, format!("Unlinked {n} cables")))
    }

    fn filter_source_edit(&self, device: Id, next: Option<Id>) -> Result<Edit> {
        let (_, effect) = self
            .authored_project()
            .device(device)
            .context("Effect missing")?;
        let cadence_core::mixer::EffectKind::Filter(mut patch) = effect.kind else {
            bail!("Only Filter effects support a rhythmic envelope source");
        };
        patch.env_node_id = next;
        Ok(Edit::UpdateEffect {
            device,
            name: None,
            bypassed: None,
            kind: Some(cadence_core::mixer::EffectKind::Filter(patch)),
        })
    }

    pub(super) fn apply_set_filter_env_source(
        &self,
        device: Id,
        next: Option<Id>,
        groove_count: usize,
    ) -> Result<SongEdit> {
        let edit = self.filter_source_edit(device, next)?;
        let label = match next {
            None => {
                let count = groove_count;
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
                self.authored_project()
                    .node(nid)
                    .map_or_else(|| "?".to_string(), |n| n.display_name())
            ),
        };
        Ok(SongEdit::new(vec![edit], label))
    }

    pub(super) fn delete_rack_safe(&self, id: Id) -> Result<SongEdit> {
        let project = self.authored_project();
        let rack = project.rack(id).context("Rack missing")?;
        let rack_name = rack.name.clone();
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

        Ok(SongEdit::new(edits, label))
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

pub(super) enum RackPlan {
    Edit(Option<SongEdit>),
    DisconnectCable(SongEdit),
    Bypass(BypassTarget, SwitchIntent),
    CreateRack {
        name: String,
        role: RackRole,
        sound: Option<workflow::SoundChoice>,
    },
    LoadPreset {
        rack: Id,
        preset: String,
    },
    InstallPreset {
        rack: Id,
        preset: Box<cadence_core::presets::RackPreset>,
    },
    ZoneEdit {
        rack: Option<Id>,
        change: zones::ZoneEdit,
    },
    ZoneAddition {
        rack: Option<Id>,
        addition: zones::ZoneAddition,
    },
}

impl RackOp {
    pub(super) fn plan(self, doc: &Document, groove_count: usize) -> Result<RackPlan> {
        let one =
            |res: Result<SongEdit>| -> Result<RackPlan> { res.map(|e| RackPlan::Edit(Some(e))) };
        match self {
            Self::CreateRack { name, role, sound } => {
                Ok(RackPlan::CreateRack { name, role, sound })
            }
            Self::RenameRack { rack, name } => one(doc.apply_rename_rack(rack, name)),
            Self::DeleteRack { rack } => one(doc.delete_rack_safe(rack)),
            Self::SetRackPatch { rack, patch } => Ok(RackPlan::Edit(Some(SongEdit::new(
                vec![Edit::ReplaceRackVoice {
                    id: rack,
                    voice: patch,
                }],
                "Updated Rack patch".into(),
            )))),
            Self::SetRackOutput { rack, output } => one(doc.apply_set_rack_output(rack, output)),
            Self::SetRackSend {
                rack,
                target,
                amount,
            } => one(doc.apply_set_rack_send(rack, target, amount)),
            Self::AddModule {
                rack,
                zone,
                kind,
                name,
            } => one(doc.apply_rack_add_module(rack, zone, kind, name)),
            Self::RemoveModule { rack, zone, module } => {
                one(doc.apply_rack_remove_module(rack, zone, module))
            }
            Self::RenameModule {
                rack,
                zone,
                module,
                name,
            } => one(doc.apply_rack_rename_module(rack, zone, module, name)),
            Self::SetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => Ok(RackPlan::Bypass(
                BypassTarget::Module { rack, zone, module },
                SwitchIntent::Set(bypassed),
            )),
            Self::SetZoneSwitch {
                rack,
                zone,
                flag,
                intent,
            } => one(doc.zone_switch(rack, zone, flag, intent)),
            Self::ConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => one(doc.apply_rack_connect_cable(
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            )),
            Self::DisconnectCable { rack, zone, cable } => doc
                .apply_rack_disconnect_cable(rack, zone, cable)
                .map(RackPlan::DisconnectCable),
            Self::PinControl { rack, pin } => one(doc.apply_rack_pin_control(rack, pin)),
            Self::UnpinControl { rack, index } => one(doc.apply_rack_unpin_control(rack, index)),
            Self::AddModulator { rack, kind, name } => {
                one(doc.apply_rack_add_modulator(rack, kind, name))
            }
            Self::RemoveModulator { rack, modulator } => {
                one(doc.apply_rack_remove_modulator(rack, modulator))
            }
            Self::SetModulatorBypass {
                rack,
                modulator,
                bypassed,
            } => Ok(RackPlan::Bypass(
                BypassTarget::RackMod { rack, modulator },
                SwitchIntent::Set(bypassed),
            )),
            Self::SetModulatorTriggerLane {
                rack,
                modulator,
                lane,
            } => one(doc.apply_rack_set_modulator_trigger_lane(rack, modulator, lane)),
            Self::AddModLink {
                rack,
                from_mod,
                target,
                amount,
            } => one(doc.apply_rack_add_mod_link(rack, from_mod, target, amount)),
            Self::RemoveModLink { rack, link } => one(doc.apply_rack_remove_mod_link(rack, link)),
            Self::LoadPreset { rack, preset } => Ok(RackPlan::LoadPreset { rack, preset }),
            Self::InstallPreset { rack, preset } => Ok(RackPlan::InstallPreset { rack, preset }),
            Self::AddEffect { rack, kind } => one(doc.apply_add_effect(rack, kind)),
            Self::DeleteEffect { device } => one(doc.apply_delete_effect(device)),
            Self::MoveEffect {
                device,
                rack,
                position,
            } => one(doc.apply_move_effect(device, rack, position)),
            Self::SetEffectBypass { device, bypassed } => Ok(RackPlan::Bypass(
                BypassTarget::Effect(device),
                SwitchIntent::Set(bypassed),
            )),
            Self::RenameEffect { device, name } => one(doc.apply_rename_effect(device, name)),
            Self::SetFilterEnvSource { device, node } => {
                one(doc.apply_set_filter_env_source(device, node, groove_count))
            }
            Self::AddDuck {
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => one(doc.apply_add_duck(name, source_lane, target, depth, recovery_ms)),
            Self::UpdateDuck {
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => doc
                .apply_update_duck(duck, name, source_lane, target, depth, recovery_ms)
                .map(RackPlan::Edit),
            Self::DeleteDuck { duck } => one(doc.apply_delete_duck(duck)),
            Self::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            } => Ok(RackPlan::ZoneAddition {
                rack,
                addition: zones::ZoneAddition::Pad {
                    name,
                    midi,
                    path: sample_path,
                },
            }),
            Self::ZoneDuplicate { rack, name } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Duplicate(name),
            }),
            Self::ZoneRemove { rack } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Remove,
            }),
            Self::ZoneSetSample { rack, path } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Sample(path),
            }),
            Self::ZoneLoadPreset { rack, preset } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Preset(preset),
            }),
            Self::ZoneRename { rack, name } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Rename(name),
            }),
            Self::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Range(low_midi, high_midi, root_midi),
            }),
            Self::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Velocity(low_vel, high_vel),
            }),
            Self::ZoneSetChoke { rack, choke_group } => Ok(RackPlan::ZoneEdit {
                rack,
                change: zones::ZoneEdit::Field {
                    value: crate::zones::ParsedZoneField::ChokeGroup(choke_group),
                    repeat: None,
                },
            }),
            Self::ZoneImportFolder { rack, folder } => Ok(RackPlan::ZoneAddition {
                rack,
                addition: zones::ZoneAddition::Folder(folder),
            }),
            Self::Bypass(target, intent) => Ok(RackPlan::Bypass(target, intent)),
        }
    }
}
