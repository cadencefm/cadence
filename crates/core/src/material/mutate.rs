//! Atomic transaction application, `Edit` mutation, unnamed-node garbage collection,
//! parameter writes, and stale reference pruning.

use super::{
    ContextMode, Edit, Id, LiveFlags, MacroControl, Node, NodeBody, NodeType, Project, ValuePoint,
    MAX_BARS, MAX_LITERAL_STEPS, MAX_PROJECT_MACROS, MAX_STEPS_PER_BAR, MAX_TRANSACTION_EDITS,
};
use crate::mixer::{Channel, ChannelParam, ChannelRef, EffectDevice};
use crate::music::{StepChange, StepCondition};
use crate::params::{ConductorSlotParam, ParamAddress};
use crate::rack::{
    ModuleKind, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE, MAX_PANEL_PINS, MAX_ZONES,
};
use crate::score::ScoreWindow;
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashSet;

impl Project {
    fn prune_address_refs(&mut self, mut remove_addr: impl FnMut(ParamAddress) -> bool) {
        self.modulations.retain(|m| !remove_addr(m.target));
        for sec in &mut self.sections {
            sec.values.retain(|(addr, _)| !remove_addr(*addr));
        }
        for inst in &mut self.instances {
            inst.values.retain(|(addr, _)| !remove_addr(*addr));
        }
        for mac in &mut self.macros {
            mac.bindings.retain(|b| !remove_addr(b.target));
        }
    }

    fn prune_stale_instrument_refs(&mut self, inst_id: Id) {
        if let Some(inst) = self.instrument_mut(inst_id) {
            inst.rack.prune_invalid_pins();
        }
        let Some(rack) = self.instrument(inst_id).map(|inst| inst.rack.clone()) else {
            return;
        };
        self.prune_address_refs(|addr| {
            matches!(
                addr.as_instrument(),
                Some((instrument, param))
                    if instrument == inst_id && !rack.supports_automatable_param(param)
            )
        });
    }

    fn prune_macro_bindings(&mut self) {
        if self.macros.is_empty() {
            return;
        }
        let valid_targets: Vec<Vec<ParamAddress>> = self
            .macros
            .iter()
            .map(|m| {
                m.bindings
                    .iter()
                    .filter(|b| {
                        !matches!(b.target, ParamAddress::Macro { .. })
                            && self.validate_address(b.target).is_ok()
                    })
                    .map(|b| b.target)
                    .collect()
            })
            .collect();
        for (mac, keep) in self.macros.iter_mut().zip(valid_targets) {
            mac.bindings.retain(|b| keep.contains(&b.target));
        }
    }

    fn reset_instance_context_refs(&mut self, inst_id: Id) {
        let reset = |context: &mut ContextMode| {
            if *context == ContextMode::Instance(inst_id) {
                *context = ContextMode::Follow;
            }
        };
        for lane in &mut self.lanes {
            for placement in &mut lane.placements {
                reset(&mut placement.context);
            }
        }
        for section in &mut self.sections {
            for item in &mut section.items {
                if let Some(placement) = item.as_play_mut() {
                    reset(&mut placement.context);
                }
            }
        }
        for instance in &mut self.instances {
            for item in &mut instance.overrides {
                if let Some(placement) = item.as_play_mut() {
                    reset(&mut placement.context);
                }
            }
        }
    }

    /// Fixed-point collection of unnamed nodes with zero incoming pointers.
    pub fn gc_unnamed_nodes(&mut self) {
        let collected = self.gc_unnamed_nodes_collecting();
        if !collected.is_empty() {
            let dead: HashSet<Id> = collected.into_iter().collect();
            self.prune_address_refs(
                |addr| matches!(addr, ParamAddress::Node { node, .. } if dead.contains(&node)),
            );
        }
    }

    fn gc_unnamed_nodes_collecting(&mut self) -> Vec<Id> {
        let mut removed = Vec::new();
        loop {
            let counts = self.pointer_counts();
            let before = self.nodes.len();
            self.nodes.retain(|node| {
                let keep = node.is_named() || counts.get(&node.id).copied().unwrap_or(0) > 0;
                if !keep {
                    removed.push(node.id);
                }
                keep
            });
            if self.nodes.len() == before {
                break;
            }
        }
        removed
    }

    pub fn apply(&mut self, edit: Edit) -> Result<ScoreWindow> {
        self.apply_transaction(&[edit])
    }

    pub fn apply_transaction(&mut self, edits: &[Edit]) -> Result<ScoreWindow> {
        self.apply_transaction_with_flags(edits, &LiveFlags::default())
    }

    fn check_channel_kind_invariance(&self, channel: &Channel) -> Result<()> {
        if let Some(existing) = self.channel(channel.id) {
            ensure!(
                existing.kind == channel.kind,
                "Cannot change channel '{}' (#{}) kind from {} to {}",
                existing.name,
                channel.id,
                existing.kind.label(),
                channel.kind.label()
            );
        }
        Ok(())
    }

    fn check_effect_kind_invariance(&self, inserts: &[EffectDevice]) -> Result<()> {
        for incoming in inserts {
            if let Some((_, existing)) = self.device(incoming.id) {
                ensure!(
                    std::mem::discriminant(&existing.kind)
                        == std::mem::discriminant(&incoming.kind),
                    "Cannot change effect '{}' (#{}) kind from {} to {}",
                    existing.name,
                    incoming.id,
                    existing.kind.label(),
                    incoming.kind.label()
                );
            }
        }
        Ok(())
    }

    fn require_channel_inserts_mut(
        &mut self,
        channel: ChannelRef,
    ) -> Result<&mut Vec<EffectDevice>> {
        self.channel_inserts_mut(channel)
            .with_context(|| match channel {
                ChannelRef::Master => "Master channel does not exist".to_string(),
                ChannelRef::Channel(id) => format!("Channel #{id} does not exist"),
            })
    }

    fn remove_device_owned(&mut self, device: Id) -> Option<EffectDevice> {
        for ch in &mut self.mixer.channels {
            if let Some(pos) = ch.inserts.iter().position(|d| d.id == device) {
                return Some(ch.inserts.remove(pos));
            }
        }
        if let Some(pos) = self
            .mixer
            .master
            .inserts
            .iter()
            .position(|d| d.id == device)
        {
            return Some(self.mixer.master.inserts.remove(pos));
        }
        None
    }

    fn build_validated_candidate(&self, edits: &[Edit]) -> Result<Project> {
        ensure!(
            edits.len() <= MAX_TRANSACTION_EDITS,
            "Transaction exceeds {MAX_TRANSACTION_EDITS} operations"
        );
        let mut candidate = self.clone();
        let mut needs_mixer_check = false;
        let mut needs_macro_prune = false;
        for edit in edits {
            if matches!(
                edit,
                Edit::CreateChannel { .. }
                    | Edit::RemoveChannel { .. }
                    | Edit::AddEffect { .. }
                    | Edit::RemoveEffect { .. }
                    | Edit::UpdateEffect { .. }
            ) {
                needs_mixer_check = true;
                needs_macro_prune = true;
            } else if matches!(
                edit,
                Edit::PutNode { .. }
                    | Edit::RemoveNode { .. }
                    | Edit::UpdateRackPatch { .. }
                    | Edit::RemoveRackZone { .. }
                    | Edit::RemoveRackModule { .. }
                    | Edit::DisconnectCable { .. }
                    | Edit::RemoveInstrument { .. }
                    | Edit::RemoveLane { .. }
                    | Edit::RemoveSection { .. }
            ) {
                needs_macro_prune = true;
            }
            candidate.mutate(edit)?;
        }
        let collected = candidate.gc_unnamed_nodes_collecting();
        if !collected.is_empty() {
            let dead: HashSet<Id> = collected.into_iter().collect();
            candidate.prune_address_refs(
                |addr| matches!(addr, ParamAddress::Node { node, .. } if dead.contains(&node)),
            );
            needs_macro_prune = true;
        }
        if needs_mixer_check {
            for ch in &candidate.mixer.channels {
                self.check_channel_kind_invariance(ch)?;
                self.check_effect_kind_invariance(&ch.inserts)?;
            }
            self.check_effect_kind_invariance(&candidate.mixer.master.inserts)?;
        }
        if needs_macro_prune {
            candidate.prune_macro_bindings();
        }
        candidate.validate()?;
        Ok(candidate)
    }

    /// Apply an atomic transaction, collect unreachable unnamed nodes, and validate the
    /// resulting project without compiling a full score.
    pub fn apply_transaction_validated(&mut self, edits: &[Edit]) -> Result<()> {
        let candidate = self.build_validated_candidate(edits)?;
        *self = candidate;
        Ok(())
    }

    pub fn apply_transaction_with_flags(
        &mut self,
        edits: &[Edit],
        flags: &LiveFlags,
    ) -> Result<ScoreWindow> {
        self.apply_transaction_with_grooves(
            edits,
            flags,
            crate::filter_patterns::FilterGrooveCatalog::empty_compiled(),
        )
    }

    pub fn apply_transaction_with_grooves(
        &mut self,
        edits: &[Edit],
        flags: &LiveFlags,
        filter_grooves: std::sync::Arc<[crate::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<ScoreWindow> {
        let candidate = self.build_validated_candidate(edits)?;
        let compiled = candidate.compile_validated_with_grooves(flags, &[], filter_grooves)?;
        *self = candidate;
        Ok(compiled)
    }

    #[cfg(test)]
    pub(crate) fn apply_edit_only(&mut self, edit: &Edit) -> Result<()> {
        self.mutate(edit)
    }

    fn mutate(&mut self, edit: &Edit) -> Result<()> {
        match edit {
            Edit::PutNode { node } => {
                let node_id = node.id;
                let next_body = node.body.clone();
                upsert(&mut self.nodes, node.clone(), |n| n.id);
                self.prune_address_refs(|addr| {
                    matches!(addr, ParamAddress::Node { node: n, param } if n == node_id && next_body.read_param(param).is_none())
                });
            }
            Edit::RemoveNode { id } => {
                remove(&mut self.nodes, *id, |n| n.id, "Node")?;
                self.prune_address_refs(
                    |addr| matches!(addr, ParamAddress::Node { node, .. } if node == *id),
                );
            }
            Edit::RenameNode { id, name } => {
                let node = self.node_mut(*id).context("Node is missing")?;
                node.name = normalized_opt_name(name);
            }
            Edit::SetNote { node, step, events } => {
                let NodeBody::Notes {
                    length_steps,
                    events: stored,
                } = &mut self.node_mut(*node).context("Node is missing")?.body
                else {
                    bail!("Edit a literal Notes definition, vary the node, add a placement exception, or freeze a range")
                };
                ensure!(*step < *length_steps, "Note step is out of range");
                stored.retain(|ev| ev.step != *step);
                for ev in events {
                    let mut next = ev.clone();
                    next.step = *step;
                    stored.push(next);
                }
                stored.sort_by(|a, b| {
                    a.step
                        .cmp(&b.step)
                        .then_with(|| a.offset.total_cmp(&b.offset))
                });
            }
            Edit::SetRhythm { node, step, active } => {
                let NodeBody::Rhythm { steps } =
                    &mut self.node_mut(*node).context("Node is missing")?.body
                else {
                    bail!("Expected a literal Rhythm node")
                };
                *steps
                    .get_mut(*step)
                    .context("Rhythm step is out of range")? = *active;
            }
            Edit::SetValue { node, step, value } => {
                let NodeBody::Values { period, points, .. } =
                    &mut self.node_mut(*node).context("Node is missing")?.body
                else {
                    bail!("Expected literal Values; freeze a seeded source before editing individual points")
                };
                ensure!(*step < *period, "Value point is out of range");
                points.retain(|p| p.step != *step);
                if let Some(value) = value {
                    points.push(ValuePoint {
                        step: *step,
                        value: *value,
                    });
                    points.sort_by_key(|p| p.step);
                }
            }
            Edit::ResizeNode { node, length } => {
                let target = self.node_mut(*node).context("Node is missing")?;
                let max_len = match target.body {
                    NodeBody::Values { .. } | NodeBody::SeededValues { .. } => {
                        MAX_BARS * MAX_STEPS_PER_BAR
                    }
                    _ => MAX_LITERAL_STEPS,
                };
                ensure!(
                    (1..=max_len).contains(length),
                    "Node length must be 1..={max_len}"
                );
                match &mut target.body {
                    NodeBody::Notes {
                        length_steps,
                        events,
                    } => {
                        *length_steps = *length as u32;
                        events.retain(|ev| ev.step < *length_steps);
                    }
                    NodeBody::Rhythm { steps } => steps.resize(*length, false),
                    NodeBody::Values {
                        period,
                        mode,
                        points,
                        ..
                    } => {
                        let fallback_val = super::eval_value_points(*period, *mode, points, 0.0)
                            .or_else(|| points.first().map(|p| p.value))
                            .unwrap_or(0.0);
                        *period = *length as u32;
                        points.retain(|p| p.step < *period);
                        if points.is_empty() {
                            points.push(ValuePoint {
                                step: 0,
                                value: fallback_val,
                            });
                        }
                    }
                    NodeBody::SeededValues { period, .. } => {
                        *period = *length as u32;
                    }
                    NodeBody::Euclidean {
                        pulses,
                        steps,
                        rotation,
                    } => {
                        let next_steps = *length as u16;
                        let max_rot = next_steps.saturating_sub(1) as i16;
                        *steps = next_steps;
                        *pulses = (*pulses).min(next_steps);
                        *rotation = (*rotation).clamp(-max_rot, max_rot);
                    }
                    _ => bail!(
                        "Derived periods follow their sources; edit the source or freeze a range"
                    ),
                }
            }
            Edit::ForkNode { source, id, name } => {
                ensure!(
                    self.node(*id).is_none(),
                    "New node identity is already used"
                );
                let mut copy = self
                    .node(*source)
                    .context("Source node is missing")?
                    .clone();
                copy.id = *id;
                copy.name = normalized_opt_name(name);
                self.nodes.push(copy);
            }
            Edit::FreezeNode {
                source,
                id,
                name,
                start,
                length,
            } => {
                ensure!(
                    self.node(*id).is_none(),
                    "New node identity is already used"
                );
                ensure!(
                    (1..=MAX_LITERAL_STEPS).contains(length),
                    "Freeze range must have 1..={MAX_LITERAL_STEPS} steps"
                );
                let body = match self.node_type(*source)? {
                    NodeType::Notes => {
                        let mut events = Vec::new();
                        let mut buf = Vec::with_capacity(4);
                        for i in 0..*length {
                            buf.clear();
                            let time = start
                                .checked_add(i as i64)
                                .context("Freeze clock overflow")?;
                            crate::evaluate::evaluate_notes_into(self, *source, time, &mut buf)?;
                            for eval_ev in buf.drain(..) {
                                let mut ev = eval_ev.event;
                                ev.step = i as u32;
                                ev.offset = eval_ev.offset.clamp(0.0, 0.9999);
                                ev.condition = StepCondition::ALWAYS;
                                ev.probability = 1.0;
                                ev.retrigger = 1;
                                events.push(ev);
                            }
                        }
                        NodeBody::Notes {
                            length_steps: *length as u32,
                            events,
                        }
                    }
                    NodeType::Rhythm => NodeBody::Rhythm {
                        steps: self
                            .preview_node(*source, *start, *length)?
                            .into_iter()
                            .map(|p| p.value.active())
                            .collect(),
                    },
                    NodeType::Values(unit) => {
                        let mode = self.value_mode(*source)?;
                        NodeBody::Values {
                            unit,
                            period: *length as u32,
                            mode,
                            points: (0..*length)
                                .map(|i| {
                                    Ok(ValuePoint {
                                        step: i as u32,
                                        value: self.value_at(*source, *start as f64 + i as f64)?,
                                    })
                                })
                                .collect::<Result<_>>()?,
                        }
                    }
                };
                self.nodes.push(Node {
                    id: *id,
                    name: normalized_opt_name(name),
                    body,
                });
            }
            Edit::SetVariationStep { node, step, events } => {
                let base_id = match &self.node(*node).context("Node is missing")?.body {
                    NodeBody::Variation { base, .. } => *base,
                    _ => bail!("Expected a Variation node"),
                };
                let base_period = self.node_period(base_id)?;
                ensure!(
                    u64::from(*step) < base_period,
                    "Variation step {} is outside base node period {base_period}",
                    step
                );
                let NodeBody::Variation { changes, .. } =
                    &mut self.node_mut(*node).context("Node is missing")?.body
                else {
                    unreachable!();
                };
                changes.retain(|c| c.step != *step);
                if let Some(evs) = events {
                    let normalized = evs
                        .iter()
                        .cloned()
                        .map(|mut ev| {
                            ev.step = *step;
                            ev
                        })
                        .collect();
                    changes.push(StepChange {
                        step: *step,
                        events: normalized,
                    });
                    changes.sort_by_key(|c| c.step);
                }
            }
            Edit::SetNodeBypass { node, bypassed } => {
                let target = self.node_mut(*node).context("Node is missing")?;
                let NodeBody::Apply {
                    op, bypassed: flag, ..
                } = &mut target.body
                else {
                    bail!("Only transform nodes can be bypassed");
                };
                ensure!(
                    !*bypassed || op.can_bypass(),
                    "Transform '{}' cannot be bypassed",
                    op.label()
                );
                *flag = *bypassed;
            }
            Edit::CreateInstrument { instrument } => {
                ensure!(
                    self.instrument(instrument.id).is_none(),
                    "Instrument #{} already exists",
                    instrument.id
                );
                self.instruments.push(instrument.clone());
            }
            Edit::UpdateInstrumentMeta { id, name, channel } => {
                let inst = self
                    .instrument_mut(*id)
                    .with_context(|| format!("Instrument #{id} does not exist"))?;
                if let Some(next_name) = name {
                    inst.name = next_name.trim().into();
                }
                if let Some(next_channel) = channel {
                    inst.channel = *next_channel;
                }
            }
            Edit::UpdateRackPatch { id, rack } => {
                let inst = self
                    .instrument_mut(*id)
                    .with_context(|| format!("Instrument #{id} does not exist"))?;
                inst.rack = rack.clone();
                self.prune_stale_instrument_refs(*id);
            }
            Edit::AddRackZone {
                instrument,
                zone,
                index,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                ensure!(
                    inst.rack.zone(zone.id).is_none(),
                    "Zone z{} already exists on '{}'",
                    zone.id,
                    inst.name
                );
                ensure!(
                    inst.rack.zones.len() < MAX_ZONES,
                    "Rack '{}' already has the maximum {MAX_ZONES} zones",
                    inst.name
                );
                match index {
                    Some(at) => {
                        ensure!(
                            *at <= inst.rack.zones.len(),
                            "Zone index {at} is out of range (0..={})",
                            inst.rack.zones.len()
                        );
                        inst.rack.zones.insert(*at, zone.clone());
                    }
                    None => inst.rack.zones.push(zone.clone()),
                }
            }
            Edit::RemoveRackZone { instrument, zone } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                ensure!(
                    inst.rack.zones.len() > 1,
                    "Cannot remove the last zone from '{}'",
                    inst.name
                );
                let pos = inst
                    .rack
                    .zone_index(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist on '{}'", inst.name))?;
                inst.rack.zones.remove(pos);
                self.prune_stale_instrument_refs(*instrument);
            }
            Edit::ReorderRackZone {
                instrument,
                zone,
                target_index,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let pos = inst
                    .rack
                    .zone_index(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist on '{}'", inst.name))?;
                ensure!(
                    *target_index < inst.rack.zones.len(),
                    "Target zone index {target_index} is out of range (0..{})",
                    inst.rack.zones.len()
                );
                let item = inst.rack.zones.remove(pos);
                inst.rack.zones.insert(*target_index, item);
            }
            Edit::AddRackModule {
                instrument,
                zone,
                module,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                ensure!(
                    z.module(module.id).is_none(),
                    "Module m{} already exists in zone '{}'",
                    module.id,
                    z.name
                );
                ensure!(
                    z.modules.len() < MAX_MODULES_PER_ZONE,
                    "Zone '{}' already has the maximum {MAX_MODULES_PER_ZONE} modules",
                    z.name
                );
                ensure!(
                    !matches!(module.kind, ModuleKind::Out(_)),
                    "Zone '{}' already has a mandatory Out module",
                    z.name
                );
                z.modules.push(module.clone());
            }
            Edit::RemoveRackModule {
                instrument,
                zone,
                module,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let pos = z
                    .modules
                    .iter()
                    .position(|m| m.id == *module)
                    .with_context(|| {
                        format!("Module m{module} does not exist in zone '{}'", z.name)
                    })?;
                ensure!(
                    !matches!(z.modules[pos].kind, ModuleKind::Out(_)),
                    "Cannot remove the mandatory Out module from zone '{}'",
                    z.name
                );
                z.modules.remove(pos);
                z.cables
                    .retain(|c| c.from_module != *module && c.to_module != *module);
                self.prune_stale_instrument_refs(*instrument);
            }
            Edit::RenameRackModule {
                instrument,
                zone,
                module,
                name,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let m = z
                    .module_mut(*module)
                    .with_context(|| format!("Module m{module} does not exist"))?;
                m.name = name.trim().into();
            }
            Edit::SetRackModuleBypass {
                instrument,
                zone,
                module,
                bypassed,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let m = z
                    .module_mut(*module)
                    .with_context(|| format!("Module m{module} does not exist"))?;
                ensure!(
                    !(*bypassed && !m.kind.tag().is_bypassable()),
                    "Mandatory Out module '{}' cannot be bypassed",
                    m.name
                );
                m.bypassed = *bypassed;
            }
            Edit::SetRackZoneMuted {
                instrument,
                zone,
                muted,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                z.muted = *muted;
            }
            Edit::SetRackZoneSolo {
                instrument,
                zone,
                solo,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                z.solo = *solo;
            }
            Edit::ConnectCable {
                instrument,
                zone,
                cable,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                ensure!(
                    z.cable(cable.id).is_none(),
                    "Cable c{} already exists in zone '{}'",
                    cable.id,
                    z.name
                );
                ensure!(
                    z.cables.len() < MAX_CABLES_PER_ZONE,
                    "Zone '{}' already has the maximum {MAX_CABLES_PER_ZONE} patch cables",
                    z.name
                );
                z.cables.push(*cable);
            }
            Edit::DisconnectCable {
                instrument,
                zone,
                cable,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                let z = inst
                    .rack
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let pos = z
                    .cables
                    .iter()
                    .position(|c| c.id == *cable)
                    .with_context(|| {
                        format!("Cable c{cable} does not exist in zone '{}'", z.name)
                    })?;
                z.cables.remove(pos);
                self.prune_stale_instrument_refs(*instrument);
            }
            Edit::PinPanelControl {
                instrument,
                pin,
                index,
            } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                ensure!(
                    inst.rack.contains_param(pin.target),
                    "Panel pin target does not exist on '{}'",
                    inst.name
                );
                let mut clean = pin.clone();
                clean.label = clean.label.trim().into();
                if let Some(existing) = inst
                    .rack
                    .panel_pins
                    .iter()
                    .position(|p| p.target == clean.target)
                {
                    inst.rack.panel_pins.remove(existing);
                }
                ensure!(
                    inst.rack.panel_pins.len() < MAX_PANEL_PINS,
                    "Rack '{}' already has the maximum {MAX_PANEL_PINS} panel pins",
                    inst.name
                );
                match index {
                    Some(at) => {
                        ensure!(
                            *at <= inst.rack.panel_pins.len(),
                            "Panel pin index {at} is out of range (0..={})",
                            inst.rack.panel_pins.len()
                        );
                        inst.rack.panel_pins.insert(*at, clean);
                    }
                    None => inst.rack.panel_pins.push(clean),
                }
            }
            Edit::UnpinPanelControl { instrument, index } => {
                let inst = self
                    .instrument_mut(*instrument)
                    .with_context(|| format!("Instrument #{instrument} does not exist"))?;
                ensure!(
                    *index < inst.rack.panel_pins.len(),
                    "Panel pin index {index} is out of range"
                );
                inst.rack.panel_pins.remove(*index);
            }
            Edit::RemoveInstrument { id } => {
                remove(&mut self.instruments, *id, |p| p.id, "Instrument")?;
                self.prune_address_refs(|addr| {
                    addr.as_instrument().is_some_and(|(inst, _)| inst == *id)
                });
            }
            Edit::PutLane { lane } => {
                upsert(&mut self.lanes, lane.clone(), |p| p.id);
                self.prune_missing_placement_refs();
            }
            Edit::RemoveLane { id } => {
                remove(&mut self.lanes, *id, |p| p.id, "Lane")?;
                self.ducks.retain(|d| d.source_lane != *id);
                for section in &mut self.sections {
                    section.items.retain(|item| item.lane() != *id);
                }
                for instance in &mut self.instances {
                    instance.overrides.retain(|item| item.lane() != *id);
                }
                self.prune_address_refs(
                    |addr| matches!(addr, ParamAddress::Lane { lane, .. } if lane == *id),
                );
                self.prune_missing_placement_refs();
            }
            Edit::ReorderLane { lane, target_index } => {
                let pos = self
                    .lanes
                    .iter()
                    .position(|l| l.id == *lane)
                    .with_context(|| format!("Lane #{lane} does not exist"))?;
                ensure!(
                    *target_index < self.lanes.len(),
                    "Target lane index {target_index} is out of range (0..{})",
                    self.lanes.len()
                );
                let item = self.lanes.remove(pos);
                self.lanes.insert(*target_index, item);
            }
            Edit::AddLaunchable { lane, entry } => {
                let target = self.lane_mut(*lane).context("Lane is missing")?;
                if let Some(existing) = target.launch.iter_mut().find(|e| e.node == entry.node) {
                    *existing = *entry;
                } else {
                    target.launch.push(*entry);
                }
            }
            Edit::DropLaunchable { lane, node } => {
                let target = self.lane_mut(*lane).context("Lane is missing")?;
                let before = target.launch.len();
                target.launch.retain(|e| e.node != *node);
                ensure!(
                    target.launch.len() != before,
                    "Node is not listed as launchable on this lane"
                );
            }
            Edit::PutPlacement { lane, placement } => {
                ensure!(self.lane(*lane).is_some(), "Lane is missing");
                for l in &mut self.lanes {
                    l.placements.retain(|p| p.id != placement.id);
                }
                let target = self.lane_mut(*lane).context("Lane is missing")?;
                target.placements.push(placement.clone());
                target.placements.sort_by_key(|p| (p.start_step, p.id));
            }
            Edit::RemovePlacement { id } => {
                ensure!(
                    self.placement(*id).is_some()
                        || self.sheet_items().any(|item| item.id() == *id),
                    "Placement is missing"
                );
                for lane in &mut self.lanes {
                    lane.placements.retain(|p| p.id != *id);
                }
                for section in &mut self.sections {
                    section.items.retain(|item| item.id() != *id);
                }
                for instance in &mut self.instances {
                    instance.overrides.retain(|item| item.id() != *id);
                }
                self.prune_address_refs(
                    |addr| matches!(addr, ParamAddress::Placement { placement, .. } if placement == *id),
                );
            }
            Edit::SetException {
                placement,
                step,
                events,
            } => {
                let (length, exceptions) = self
                    .exceptions_mut(*placement)
                    .context("Placement is missing")?;
                ensure!(*step < length, "Exception is outside placement");
                exceptions.retain(|o| o.step != *step);
                if let Some(evs) = events {
                    let normalized = evs
                        .iter()
                        .cloned()
                        .map(|mut ev| {
                            ev.step = *step;
                            ev
                        })
                        .collect();
                    exceptions.push(StepChange {
                        step: *step,
                        events: normalized,
                    });
                    exceptions.sort_by_key(|o| o.step);
                }
            }
            Edit::PutSection { section } => {
                upsert(&mut self.sections, section.clone(), |p| p.id);
                self.prune_missing_placement_refs();
            }
            Edit::RemoveSection { id } => {
                remove(&mut self.sections, *id, |p| p.id, "Section")?;
                let removed_instances: Vec<Id> = self
                    .instances
                    .iter()
                    .filter(|instance| instance.section == *id)
                    .map(|instance| instance.id)
                    .collect();
                self.instances.retain(|instance| instance.section != *id);
                for inst_id in removed_instances {
                    self.reset_instance_context_refs(inst_id);
                }
                self.prune_address_refs(
                    |addr| matches!(addr, ParamAddress::Section { section, .. } if section == *id),
                );
                self.prune_missing_placement_refs();
            }
            Edit::PutInstance { instance } => {
                upsert(&mut self.instances, instance.clone(), |p| p.id);
                self.prune_missing_placement_refs();
            }
            Edit::RemoveInstance { id } => {
                remove(&mut self.instances, *id, |p| p.id, "Section instance")?;
                self.reset_instance_context_refs(*id);
                self.prune_missing_placement_refs();
            }
            Edit::SetSectionValue {
                section,
                address,
                value,
            } => {
                let sec = self
                    .section_mut(*section)
                    .with_context(|| format!("Section #{section} does not exist"))?;
                sec.values.retain(|(addr, _)| addr != address);
                if let Some(v) = value {
                    sec.values.push((*address, *v));
                }
            }
            Edit::SetInstanceValue {
                instance,
                address,
                value,
            } => {
                let inst = self
                    .instance_mut(*instance)
                    .with_context(|| format!("Section instance #{instance} does not exist"))?;
                inst.values.retain(|(addr, _)| addr != address);
                if let Some(v) = value {
                    inst.values.push((*address, *v));
                }
            }
            Edit::CreateChannel { channel } => {
                ensure!(
                    self.channel(channel.id).is_none(),
                    "Channel #{} already exists",
                    channel.id
                );
                let mut seen_devices = HashSet::with_capacity(channel.inserts.len());
                for dev in &channel.inserts {
                    ensure!(
                        self.device(dev.id).is_none() && seen_devices.insert(dev.id),
                        "Effect device #{} already exists",
                        dev.id
                    );
                }
                self.mixer.channels.push(channel.clone());
            }
            Edit::UpdateChannelMeta {
                id,
                name,
                output,
                sends,
            } => {
                let ch = self
                    .mixer
                    .channels
                    .iter_mut()
                    .find(|c| c.id == *id)
                    .with_context(|| format!("Channel #{id} does not exist"))?;
                if let Some(next_name) = name {
                    ch.name = next_name.trim().into();
                }
                if let Some(next_output) = output {
                    ch.output = *next_output;
                }
                if let Some(next_sends) = sends {
                    ch.sends = next_sends.clone();
                    let remaining: Vec<Id> = next_sends.iter().map(|s| s.target).collect();
                    self.prune_address_refs(|addr| {
                        matches!(addr, ParamAddress::Send { channel, target } if channel == ChannelRef::Channel(*id) && !remaining.contains(&target))
                    });
                }
            }
            Edit::RemoveChannel { id } => {
                let removed_effects: Vec<Id> = self
                    .channel(*id)
                    .map(|ch| ch.inserts.iter().map(|d| d.id).collect())
                    .unwrap_or_default();
                remove(&mut self.mixer.channels, *id, |p| p.id, "Channel")?;
                self.ducks.retain(|d| d.target != ChannelRef::Channel(*id));
                for ch in &mut self.mixer.channels {
                    ch.sends.retain(|s| s.target != *id);
                    if ch.output == ChannelRef::Channel(*id) {
                        ch.output = ChannelRef::Master;
                    }
                }
                self.prune_address_refs(|addr| match addr {
                    ParamAddress::Channel { channel, .. } => channel == ChannelRef::Channel(*id),
                    ParamAddress::Send { channel, target } => {
                        channel == ChannelRef::Channel(*id) || target == *id
                    }
                    ParamAddress::Effect { device, .. } => removed_effects.contains(&device),
                    _ => false,
                });
            }
            Edit::AddEffect {
                channel,
                device,
                index,
            } => {
                ensure!(
                    self.device(device.id).is_none(),
                    "Effect device #{} already exists",
                    device.id
                );
                let inserts = self.require_channel_inserts_mut(*channel)?;
                match index {
                    Some(at) => {
                        ensure!(
                            *at <= inserts.len(),
                            "Effect slot index {at} is out of range (0..={})",
                            inserts.len()
                        );
                        inserts.insert(*at, device.clone());
                    }
                    None => inserts.push(device.clone()),
                }
            }
            Edit::RemoveEffect { device } => {
                ensure!(
                    self.remove_device_owned(*device).is_some(),
                    "Effect device #{device} does not exist"
                );
                self.prune_address_refs(
                    |addr| matches!(addr, ParamAddress::Effect { device: d, .. } if d == *device),
                );
            }
            Edit::MoveEffect {
                device,
                target_channel,
                target_slot,
            } => {
                let dev = self
                    .remove_device_owned(*device)
                    .with_context(|| format!("Effect device #{device} does not exist"))?;
                let inserts = self.require_channel_inserts_mut(*target_channel)?;
                match target_slot {
                    Some(slot) => {
                        ensure!(
                            *slot <= inserts.len(),
                            "Effect slot index {slot} is out of range (0..={})",
                            inserts.len()
                        );
                        inserts.insert(*slot, dev);
                    }
                    None => inserts.push(dev),
                }
            }
            Edit::UpdateEffect {
                device,
                name,
                bypassed,
                kind,
            } => {
                let existing = self
                    .device_mut(*device)
                    .with_context(|| format!("Effect device #{device} does not exist"))?;
                if let Some(next_name) = name {
                    existing.name = next_name.trim().into();
                }
                if let Some(next_bypassed) = bypassed {
                    existing.bypassed = *next_bypassed;
                }
                if let Some(incoming_kind) = kind {
                    ensure!(
                        std::mem::discriminant(&existing.kind)
                            == std::mem::discriminant(incoming_kind),
                        "Cannot change effect '{}' (#{}) kind from {} to {}",
                        existing.name,
                        device,
                        existing.kind.label(),
                        incoming_kind.label()
                    );
                    existing.kind = *incoming_kind;
                }
            }
            Edit::SetParam { address, value } => self.set_param(*address, *value)?,
            Edit::PutModulation { modulation } => {
                upsert(&mut self.modulations, modulation.clone(), |p| p.id)
            }
            Edit::RemoveModulation { id } => {
                remove(&mut self.modulations, *id, |p| p.id, "Modulation")?
            }
            Edit::PutDuck { duck } => upsert(&mut self.ducks, duck.clone(), |p| p.id),
            Edit::RemoveDuck { id } => remove(&mut self.ducks, *id, |p| p.id, "Duck")?,
            Edit::SetTempo { bpm } => self.bpm = *bpm,
            Edit::SetTimeSignature { time_signature } => self.time_signature = *time_signature,
            Edit::SetKey { root_midi, scale } => {
                self.root_midi = *root_midi;
                self.scale = scale.clone();
            }
            Edit::SetHarmony { node } => self.harmony = *node,
            Edit::SetFeel { amount } => self.feel = *amount,
            Edit::SetBars { bars } => self.bars = *bars,
            Edit::SetEndRule { end } => self.end = *end,
            Edit::RenameProject { title } => self.title = title.trim().into(),
            Edit::SetLiveTiming { timing } => self.timing = *timing,
            Edit::SetMacroValue { index, value } => self.set_macro_value(*index, *value)?,
            Edit::PutMacro { macro_control } => {
                let mut mc = macro_control.clone();
                mc.name = mc.name.trim().into();
                if let Some(at) = self.macros.iter().position(|m| m.index == mc.index) {
                    self.macros[at] = mc;
                } else {
                    self.macros.push(mc);
                    self.macros.sort_by_key(|m| m.index);
                }
            }
            Edit::RemoveMacro { index } => {
                ensure!(
                    !self
                        .modulations
                        .iter()
                        .any(|m| m.target == ParamAddress::Macro { index: *index }),
                    "Macro {} is driven by a modulation; remove the modulation first",
                    usize::from(*index) + 1
                );
                let before = self.macros.len();
                self.macros.retain(|m| m.index != *index);
                ensure!(
                    self.macros.len() != before,
                    "Macro {} does not exist",
                    usize::from(*index) + 1
                );
                self.prune_address_refs(
                    |addr| matches!(addr, ParamAddress::Macro { index: i } if i == *index),
                );
            }
        }
        Ok(())
    }

    fn set_macro_value(&mut self, index: u8, value: f32) -> Result<()> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro index {} exceeds 0..{MAX_PROJECT_MACROS}",
            index
        );
        ensure!(
            value.is_finite() && (0.0..=1.0).contains(&value),
            "Macro value must be finite and within 0..=1"
        );
        if let Some(mac) = self.macro_control_mut(index) {
            mac.value = value;
        } else {
            let mut mac = MacroControl::new(index, MacroControl::default_name(index));
            mac.value = value;
            self.macros.push(mac);
            self.macros.sort_by_key(|m| m.index);
        }
        Ok(())
    }

    fn set_param(&mut self, address: ParamAddress, value: f32) -> Result<()> {
        if let Some((instrument, param)) = address.as_instrument() {
            let inst = self
                .instrument_mut(instrument)
                .context("Instrument is missing")?;
            return inst.rack.write_param_native(param, value);
        }
        match address {
            ParamAddress::Channel { channel, param } => {
                let strip = match channel {
                    ChannelRef::Master => &mut self.mixer.master.strip,
                    ChannelRef::Channel(id) => {
                        &mut self
                            .mixer
                            .channels
                            .iter_mut()
                            .find(|c| c.id == id)
                            .context("Channel is missing")?
                            .strip
                    }
                };
                match param {
                    ChannelParam::Gain => {
                        ensure!(
                            value.is_finite()
                                && (0.0..=crate::dsp::MAX_CHANNEL_GAIN).contains(&value),
                            "Channel gain must be within 0..={}",
                            crate::dsp::MAX_CHANNEL_GAIN
                        );
                        strip.gain = value;
                    }
                    ChannelParam::Pan => {
                        ensure!(
                            value.is_finite() && (-1.0..=1.0).contains(&value),
                            "Channel pan must be within -1..=1"
                        );
                        strip.pan = value;
                    }
                }
            }
            ParamAddress::Send { channel, target } => {
                ensure!(
                    value.is_finite() && (0.0..=1.0).contains(&value),
                    "Send amount must be within 0..=1"
                );
                let ChannelRef::Channel(id) = channel else {
                    bail!("Only channels have sends");
                };
                let bus = self
                    .mixer
                    .channels
                    .iter_mut()
                    .find(|c| c.id == id)
                    .context("Channel is missing")?;
                if let Some(send) = bus.sends.iter_mut().find(|s| s.target == target) {
                    send.amount = value;
                } else {
                    bus.sends.push(crate::mixer::ChannelSend {
                        target,
                        amount: value,
                    });
                }
            }
            ParamAddress::Effect { device, param } => {
                let target = self
                    .device_mut(device)
                    .context("Effect device is missing")?;
                target.write_native(param, value)?;
            }
            ParamAddress::Macro { index } => self.set_macro_value(index, value)?,
            ParamAddress::Node { node, param } => {
                let target = self.node_mut(node).context("Node is missing")?;
                target.body.write_param(param, value)?;
            }
            ParamAddress::Lane { lane, slot } => {
                let target = self.lane_mut(lane).context("Lane is missing")?;
                target.voice.set_slot(slot, Some(value))?;
            }
            ParamAddress::Placement { placement, slot } => {
                let target = self
                    .any_placement_mut(placement)
                    .context("Placement is missing")?;
                target.voice.set_slot(slot, Some(value))?;
            }
            ParamAddress::Song { slot } => {
                slot.validate_native(value)?;
                match slot {
                    ConductorSlotParam::Tempo => self.bpm = f64::from(value),
                    ConductorSlotParam::Feel => self.feel = Some(value),
                }
            }
            ParamAddress::Section { section, slot } => {
                let target = self.section_mut(section).context("Section is missing")?;
                target.conductor.set_slot(slot, Some(value))?;
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        }
        Ok(())
    }

    fn prune_missing_placement_refs(&mut self) {
        let valid: HashSet<Id> = self
            .lanes
            .iter()
            .flat_map(|l| l.placements.iter().map(|p| p.id))
            .chain(self.sheet_items().filter_map(|i| i.as_play().map(|p| p.id)))
            .collect();
        self.prune_address_refs(|addr| {
            matches!(addr, ParamAddress::Placement { placement, .. } if !valid.contains(&placement))
        });
    }
}

fn normalized_opt_name(name: &Option<String>) -> Option<String> {
    name.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn upsert<T>(items: &mut Vec<T>, value: T, id: impl Fn(&T) -> Id) {
    if let Some(at) = items.iter().position(|item| id(item) == id(&value)) {
        items[at] = value;
    } else {
        items.push(value);
    }
}

fn remove<T>(items: &mut Vec<T>, value: Id, id: impl Fn(&T) -> Id, kind: &str) -> Result<()> {
    let before = items.len();
    items.retain(|item| id(item) != value);
    ensure!(items.len() != before, "{kind} does not exist");
    Ok(())
}
