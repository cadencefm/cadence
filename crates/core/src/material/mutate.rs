//! Atomic transaction application, `Edit` mutation, unnamed-node garbage collection,
//! parameter writes, and stale reference pruning.

use super::{
    Block, BlockKind, ContextMode, Edit, Home, Id, LiveFlags, MacroControl, Node, NodeBody,
    NodeType, Placement, Project, ValuePoint, MAX_LITERAL_STEPS, MAX_PROJECT_MACROS,
    MAX_TRANSACTION_EDITS,
};
use crate::mixer::{EffectDevice, OutParam, Rack, RackRef, RackSend};
use crate::music::{StepChange, StepCondition};
use crate::params::{ConductorSlotParam, ParamRef};
use crate::rack::{
    ModuleKind, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE, MAX_PANEL_PINS, MAX_ZONES,
};
use crate::score::ScoreWindow;
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashSet;

/// Build one multi-placement transaction. Later writes see earlier changes
/// to a section or visit without exposing an intermediate song to playback.
pub struct SheetEdits {
    candidate: Project,
    edits: Vec<Edit>,
}

impl SheetEdits {
    pub fn new(project: &Project) -> Self {
        Self {
            candidate: project.clone(),
            edits: Vec::new(),
        }
    }

    fn push(&mut self, edit: Edit) -> Result<()> {
        self.candidate.mutate(&edit)?;
        self.edits.push(edit);
        Ok(())
    }

    pub fn extend_to(&mut self, bars: usize) -> Result<()> {
        if bars > self.candidate.bars.get() {
            self.push(Edit::SetBars { bars })?;
        }
        Ok(())
    }

    /// Paste onto the winning sheet, including a visit that begins with a pickup.
    pub fn paste(&mut self, lane: Id, placement: Placement) -> Result<()> {
        let step = u64::try_from(placement.start_step).context("Paste target is before bar 1")?;
        let home = self
            .candidate
            .sheets()
            .at(lane, step)
            .and_then(|played| {
                self.candidate
                    .block(played.id(), played.instance.map(|visit| visit.id))
            })
            .map_or(Home::Song, |block| block.home);
        let edit = self
            .candidate
            .put_block(home, lane, placement)
            .context("The section this block belongs to is gone")?;
        self.push(edit)
    }

    /// Move within the original sheet, retaining its timing and ownership.
    pub fn move_block(&mut self, block: Block, lane: Id, start_step: i32) -> Result<()> {
        let edit = match block.kind {
            BlockKind::Play { mut placement, .. } => {
                placement.start_step = start_step;
                self.candidate.put_block(block.home, lane, placement)
            }
            BlockKind::Silence {
                id, length_steps, ..
            } => self
                .candidate
                .put_silence(block.home, id, lane, start_step, length_steps),
        }
        .context("The section this block belongs to is gone")?;
        self.push(edit)
    }

    pub fn into_edits(self) -> Vec<Edit> {
        self.edits
    }
}

impl Project {
    fn prune_address_refs(&mut self, mut remove_addr: impl FnMut(ParamRef) -> bool) {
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

    fn prune_stale_voice_refs(&mut self, rack_id: Id) {
        if let Some(voice) = self.rack_mut(rack_id).and_then(|r| r.voice_patch_mut()) {
            voice.prune_invalid_pins();
        }
        let Some(voice) = self.rack(rack_id).and_then(|r| r.voice_patch().cloned()) else {
            return;
        };
        self.prune_address_refs(|addr| {
            matches!(
                addr.as_voice(),
                Some((id, param))
                    if id == rack_id && !voice.supports_automatable_param(param)
            )
        });
    }

    fn prune_macro_bindings(&mut self) {
        if self.macros.is_empty() {
            return;
        }
        let valid_targets: Vec<Vec<ParamRef>> = self
            .macros
            .iter()
            .map(|m| {
                m.bindings
                    .iter()
                    .filter(|b| {
                        !matches!(b.target, ParamRef::Macro { .. })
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
                |addr| matches!(addr, ParamRef::Node { node, .. } if dead.contains(&node)),
            );
        }
    }

    fn prune_node_override_targets(&mut self, mut remove_target: impl FnMut(Id) -> bool) {
        for sec in &mut self.sections {
            sec.node_overrides
                .retain(|(target, _)| !remove_target(*target));
        }
        for inst in &mut self.instances {
            inst.node_overrides
                .retain(|(target, _)| !remove_target(*target));
        }
    }

    fn gc_unnamed_nodes_collecting(&mut self) -> Vec<Id> {
        let mut removed = Vec::new();
        loop {
            let counts = self.pointer_counts();
            let before = self.nodes.len();
            let mut batch = Vec::new();
            self.nodes.retain(|node| {
                let keep = node.is_named() || counts.get(&node.id).copied().unwrap_or(0) > 0;
                if !keep {
                    batch.push(node.id);
                }
                keep
            });
            if self.nodes.len() == before {
                break;
            }
            let dead: HashSet<Id> = batch.iter().copied().collect();
            self.prune_node_override_targets(|target| dead.contains(&target));
            removed.extend(batch);
        }
        removed
    }

    pub fn apply(&mut self, edit: Edit) -> Result<ScoreWindow> {
        self.apply_transaction(&[edit])
    }

    pub fn apply_transaction(&mut self, edits: &[Edit]) -> Result<ScoreWindow> {
        self.apply_transaction_with_flags(edits, &LiveFlags::default())
    }

    fn check_rack_role_invariance(&self, rack: &Rack) -> Result<()> {
        if let Some(existing) = self.rack(rack.id) {
            ensure!(
                existing.role() == rack.role(),
                "Cannot change rack '{}' (#{}) role from {} to {}",
                existing.name,
                rack.id,
                existing.role().label(),
                rack.role().label()
            );
        }
        Ok(())
    }

    fn check_effect_kind_invariance(&self, chain: &[EffectDevice]) -> Result<()> {
        for incoming in chain {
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

    fn require_rack_chain_mut(&mut self, rack: RackRef) -> Result<&mut Vec<EffectDevice>> {
        self.rack_chain_mut(rack).with_context(|| match rack {
            RackRef::Master => "Master rack does not exist".to_string(),
            RackRef::Rack(id) => format!("Rack #{id} does not exist"),
        })
    }

    fn require_voice_patch_mut(
        &mut self,
        rack_id: Id,
    ) -> Result<(&str, &mut crate::rack::RackPatch)> {
        let rack = self
            .rack_mut(rack_id)
            .with_context(|| format!("Rack #{rack_id} does not exist"))?;
        rack.require_voice_patch_mut()
    }

    fn remove_device_owned(&mut self, device: Id) -> Option<EffectDevice> {
        for rack in &mut self.racks {
            if let Some(pos) = rack.chain.iter().position(|d| d.id == device) {
                return Some(rack.chain.remove(pos));
            }
        }
        if let Some(pos) = self.master.chain.iter().position(|d| d.id == device) {
            return Some(self.master.chain.remove(pos));
        }
        None
    }

    fn build_validated_candidate(&self, edits: &[Edit]) -> Result<Project> {
        ensure!(
            edits.len() <= MAX_TRANSACTION_EDITS,
            "Transaction exceeds {MAX_TRANSACTION_EDITS} operations"
        );
        let mut candidate = self.clone();
        let mut needs_rack_check = false;
        let mut needs_macro_prune = false;
        for edit in edits {
            if matches!(
                edit,
                Edit::CreateRack { .. }
                    | Edit::RemoveRack { .. }
                    | Edit::AddEffect { .. }
                    | Edit::RemoveEffect { .. }
                    | Edit::UpdateEffect { .. }
            ) {
                needs_rack_check = true;
                needs_macro_prune = true;
            } else if matches!(
                edit,
                Edit::PutNode { .. }
                    | Edit::RemoveNode { .. }
                    | Edit::UpdateRackVoice { .. }
                    | Edit::ReplaceRackVoice { .. }
                    | Edit::RemoveRackZone { .. }
                    | Edit::RemoveRackModule { .. }
                    | Edit::DisconnectCable { .. }
                    | Edit::RemoveRackModulator { .. }
                    | Edit::RemoveRackModLink { .. }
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
                |addr| matches!(addr, ParamRef::Node { node, .. } if dead.contains(&node)),
            );
            needs_macro_prune = true;
        }
        if needs_rack_check {
            for rack in &candidate.racks {
                self.check_rack_role_invariance(rack)?;
                self.check_effect_kind_invariance(&rack.chain)?;
            }
            self.check_effect_kind_invariance(&candidate.master.chain)?;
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

    fn insert_stage(&mut self, node: &Node) -> Result<()> {
        let input = node
            .body
            .main_source()
            .context("Stage requires a main input")?;
        ensure!(self.node(input).is_some(), "Stage input missing");
        ensure!(self.node(node.id).is_none(), "Stage already exists");
        let output = node.id;
        let redirect = |id: Id| if id == input { output } else { id };
        for consumer in &mut self.nodes {
            if consumer.body.sources().contains(&input) {
                consumer.body = consumer.body.remap_sources(redirect);
            }
        }
        for lane in &mut self.lanes {
            for p in &mut lane.placements {
                p.node = redirect(p.node);
            }
            for entry in &mut lane.launch {
                entry.node = redirect(entry.node);
            }
        }
        let sections = self
            .sections
            .iter_mut()
            .map(|s| (&mut s.items, &mut s.node_overrides, &mut s.conductor));
        let visits = self
            .instances
            .iter_mut()
            .map(|v| (&mut v.overrides, &mut v.node_overrides, &mut v.conductor));
        for (items, substitutions, conductor) in sections.chain(visits) {
            for p in items.iter_mut().filter_map(super::Item::as_play_mut) {
                p.node = redirect(p.node);
            }
            // An override on the original input remains upstream of the new stage.
            for (_, replacement) in substitutions {
                *replacement = redirect(*replacement);
            }
            conductor.harmony = conductor.harmony.map(redirect);
        }
        self.harmony = self.harmony.map(redirect);
        for modulation in &mut self.modulations {
            modulation.node = redirect(modulation.node);
        }
        for effect in self.all_effects_mut() {
            if let crate::mixer::EffectKind::Filter(patch) = &mut effect.kind {
                patch.env_node_id = patch.env_node_id.map(redirect);
            }
        }
        if let super::Boundary::Cycle { node } = &mut self.timing.launch {
            *node = redirect(*node);
        }
        // Append last so the stage never reads its own output.
        self.nodes.push(node.clone());
        Ok(())
    }

    fn mutate(&mut self, edit: &Edit) -> Result<()> {
        match edit {
            Edit::InsertStage { node } => self.insert_stage(node)?,
            Edit::PutNode { node } => {
                let node_id = node.id;
                let next_body = node.body.clone();
                upsert(&mut self.nodes, node.clone(), |n| n.id);
                self.prune_address_refs(|addr| {
                    matches!(addr, ParamRef::Node { node: n, param } if n == node_id && next_body.read_param(param).is_none())
                });
            }
            Edit::RemoveNode { id } => {
                remove(&mut self.nodes, *id, |n| n.id, "Node")?;
                self.prune_node_override_targets(|target| target == *id);
                self.prune_address_refs(
                    |addr| matches!(addr, ParamRef::Node { node, .. } if node == *id),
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
                        crate::material::MAX_SONG_STEPS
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
            Edit::CreateRack { rack } => {
                ensure!(
                    self.rack(rack.id).is_none(),
                    "Rack #{} already exists",
                    rack.id
                );
                let mut seen_devices = HashSet::with_capacity(rack.chain.len());
                for dev in &rack.chain {
                    ensure!(
                        self.device(dev.id).is_none() && seen_devices.insert(dev.id),
                        "Effect device #{} already exists",
                        dev.id
                    );
                }
                self.racks.push(rack.clone());
            }
            Edit::UpdateRackMeta {
                id,
                name,
                output,
                sends,
            } => {
                let rack = self
                    .rack_mut(*id)
                    .with_context(|| format!("Rack #{id} does not exist"))?;
                if let Some(next_name) = name {
                    rack.name = next_name.trim().into();
                }
                if let Some(next_output) = output {
                    rack.out.output = *next_output;
                }
                if let Some(next_sends) = sends {
                    rack.out.sends = next_sends.clone();
                    let pruned_links = rack.prune_mod_links();
                    let remaining: Vec<Id> = next_sends.iter().map(|s| s.target).collect();
                    let rack_ref = RackRef::Rack(*id);
                    self.prune_address_refs(|addr| match addr {
                        ParamRef::Send { rack, target } => {
                            rack == rack_ref && !remaining.contains(&target)
                        }
                        ParamRef::RackModLink { rack, link } => {
                            rack == rack_ref && pruned_links.contains(&link)
                        }
                        _ => false,
                    });
                }
            }
            Edit::UpdateRackVoice { id, voice } | Edit::ReplaceRackVoice { id, voice } => {
                let (_, patch) = self.require_voice_patch_mut(*id)?;
                *patch = voice.clone();
                self.prune_stale_voice_refs(*id);
            }
            Edit::AddRackZone { rack, zone, index } => {
                let (name, patch) = self.require_voice_patch_mut(*rack)?;
                ensure!(
                    patch.zone(zone.id).is_none(),
                    "Zone z{} already exists on '{name}'",
                    zone.id
                );
                ensure!(
                    patch.zones.len() < MAX_ZONES,
                    "Rack '{name}' already has the maximum {MAX_ZONES} zones"
                );
                match index {
                    Some(at) => {
                        ensure!(
                            *at <= patch.zones.len(),
                            "Zone index {at} is out of range (0..={})",
                            patch.zones.len()
                        );
                        patch.zones.insert(*at, zone.clone());
                    }
                    None => patch.zones.push(zone.clone()),
                }
            }
            Edit::RemoveRackZone { rack, zone } => {
                let (name, patch) = self.require_voice_patch_mut(*rack)?;
                ensure!(
                    patch.zones.len() > 1,
                    "Cannot remove the last zone from '{name}'"
                );
                let pos = patch
                    .zone_index(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist on '{name}'"))?;
                patch.zones.remove(pos);
                self.prune_stale_voice_refs(*rack);
            }
            Edit::ReorderRackZone {
                rack,
                zone,
                target_index,
            } => {
                let (name, patch) = self.require_voice_patch_mut(*rack)?;
                let pos = patch
                    .zone_index(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist on '{name}'"))?;
                ensure!(
                    *target_index < patch.zones.len(),
                    "Target zone index {target_index} is out of range (0..{})",
                    patch.zones.len()
                );
                let item = patch.zones.remove(pos);
                patch.zones.insert(*target_index, item);
            }
            Edit::AddRackModule { rack, zone, module } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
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
            Edit::RemoveRackModule { rack, zone, module } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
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
                self.prune_stale_voice_refs(*rack);
            }
            Edit::RenameRackModule {
                rack,
                zone,
                module,
                name,
            } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let m = z
                    .module_mut(*module)
                    .with_context(|| format!("Module m{module} does not exist"))?;
                m.name = name.trim().into();
            }
            Edit::SetRackModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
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
            Edit::SetRackZoneMuted { rack, zone, muted } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                z.muted = *muted;
            }
            Edit::SetRackZoneSolo { rack, zone, solo } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
                    .zone_mut(*zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                z.solo = *solo;
            }
            Edit::ConnectCable { rack, zone, cable } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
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
            Edit::DisconnectCable { rack, zone, cable } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                let z = patch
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
                self.prune_stale_voice_refs(*rack);
            }
            Edit::PinPanelControl { rack, pin, index } => {
                let (name, patch) = self.require_voice_patch_mut(*rack)?;
                ensure!(
                    patch.contains_param(pin.target),
                    "Panel pin target does not exist on '{name}'"
                );
                let mut clean = pin.clone();
                clean.label = clean.label.trim().into();
                if let Some(existing) = patch
                    .panel_pins
                    .iter()
                    .position(|p| p.target == clean.target)
                {
                    patch.panel_pins.remove(existing);
                }
                ensure!(
                    patch.panel_pins.len() < MAX_PANEL_PINS,
                    "Rack '{name}' already has the maximum {MAX_PANEL_PINS} panel pins"
                );
                match index {
                    Some(at) => {
                        ensure!(
                            *at <= patch.panel_pins.len(),
                            "Panel pin index {at} is out of range (0..={})",
                            patch.panel_pins.len()
                        );
                        patch.panel_pins.insert(*at, clean);
                    }
                    None => patch.panel_pins.push(clean),
                }
            }
            Edit::UnpinPanelControl { rack, index } => {
                let (_, patch) = self.require_voice_patch_mut(*rack)?;
                ensure!(
                    *index < patch.panel_pins.len(),
                    "Panel pin index {index} is out of range"
                );
                patch.panel_pins.remove(*index);
            }
            Edit::RemoveRack { id } => {
                let removed_effects: Vec<Id> = self
                    .rack(*id)
                    .map(|r| r.chain.iter().map(|d| d.id).collect())
                    .unwrap_or_default();
                remove(&mut self.racks, *id, |r| r.id, "Rack")?;
                self.ducks.retain(|d| d.target != RackRef::Rack(*id));
                let mut pruned_other_links: Vec<(RackRef, Vec<u16>)> = Vec::new();
                for r in &mut self.racks {
                    r.out.sends.retain(|s| s.target != *id);
                    if r.out.output == RackRef::Rack(*id) {
                        r.out.output = RackRef::Master;
                    }
                    let pruned = r.prune_mod_links();
                    if !pruned.is_empty() {
                        pruned_other_links.push((RackRef::Rack(r.id), pruned));
                    }
                }
                self.prune_address_refs(|addr| match addr {
                    _ if addr.as_voice().is_some_and(|(rack_id, _)| rack_id == *id) => true,
                    ParamRef::Out { rack, .. } | ParamRef::RackMod { rack, .. } => {
                        rack == RackRef::Rack(*id)
                    }
                    ParamRef::RackModLink { rack, link } => {
                        rack == RackRef::Rack(*id)
                            || pruned_other_links
                                .iter()
                                .any(|(r, ids)| *r == rack && ids.contains(&link))
                    }
                    ParamRef::Send { rack, target } => rack == RackRef::Rack(*id) || target == *id,
                    ParamRef::Effect { device, .. } => removed_effects.contains(&device),
                    _ => false,
                });
            }
            Edit::PutLane { lane } => {
                upsert(&mut self.lanes, lane.clone(), |p| p.id);
                self.prune_missing_placement_refs();
            }
            Edit::RemoveLane { id } => {
                remove(&mut self.lanes, *id, |p| p.id, "Lane")?;
                self.ducks.retain(|d| d.source_lane != *id);
                for rack in self
                    .racks
                    .iter_mut()
                    .chain(std::iter::once(&mut self.master))
                {
                    for m in &mut rack.modulators {
                        if m.trigger_lane == Some(*id) {
                            m.trigger_lane = None;
                        }
                    }
                }
                for section in &mut self.sections {
                    section.items.retain(|item| item.lane() != *id);
                }
                for instance in &mut self.instances {
                    instance.overrides.retain(|item| item.lane() != *id);
                }
                self.prune_address_refs(
                    |addr| matches!(addr, ParamRef::Lane { lane, .. } if lane == *id),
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
                    |addr| matches!(addr, ParamRef::Placement { placement, .. } if placement == *id),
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
                    |addr| matches!(addr, ParamRef::Section { section, .. } if section == *id),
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
            Edit::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => {
                let sec = self
                    .section_mut(*section)
                    .with_context(|| format!("Section #{section} does not exist"))?;
                sec.node_overrides.retain(|(t, _)| t != target);
                if let Some(rep) = replacement {
                    sec.node_overrides.push((*target, *rep));
                }
            }
            Edit::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => {
                let inst = self
                    .instance_mut(*instance)
                    .with_context(|| format!("Section instance #{instance} does not exist"))?;
                inst.node_overrides.retain(|(t, _)| t != target);
                if let Some(rep) = replacement {
                    inst.node_overrides.push((*target, *rep));
                }
            }
            Edit::AddEffect {
                rack,
                device,
                index,
            } => {
                ensure!(
                    self.device(device.id).is_none(),
                    "Effect device #{} already exists",
                    device.id
                );
                let chain = self.require_rack_chain_mut(*rack)?;
                match index {
                    Some(at) => {
                        ensure!(
                            *at <= chain.len(),
                            "Effect slot index {at} is out of range (0..={})",
                            chain.len()
                        );
                        chain.insert(*at, device.clone());
                    }
                    None => chain.push(device.clone()),
                }
            }
            Edit::RemoveEffect { device } => {
                let owner_rack = self.device(*device).map(|(r, _)| r);
                ensure!(
                    self.remove_device_owned(*device).is_some(),
                    "Effect device #{device} does not exist"
                );
                let pruned_links = owner_rack
                    .and_then(|r| self.rack_ref_mut(r))
                    .map(crate::mixer::Rack::prune_mod_links)
                    .unwrap_or_default();
                self.prune_address_refs(|addr| match addr {
                    ParamRef::Effect { device: d, .. } => d == *device,
                    ParamRef::RackModLink { rack, link } => {
                        owner_rack == Some(rack) && pruned_links.contains(&link)
                    }
                    _ => false,
                });
            }
            Edit::MoveEffect {
                device,
                target_rack,
                target_slot,
            } => {
                let source_rack = self.device(*device).map(|(r, _)| r);
                let dev = self
                    .remove_device_owned(*device)
                    .with_context(|| format!("Effect device #{device} does not exist"))?;
                let chain = self.require_rack_chain_mut(*target_rack)?;
                match target_slot {
                    Some(slot) => {
                        ensure!(
                            *slot <= chain.len(),
                            "Effect slot index {slot} is out of range (0..={})",
                            chain.len()
                        );
                        chain.insert(*slot, dev);
                    }
                    None => chain.push(dev),
                }
                if let Some(src) = source_rack.filter(|&src| src != *target_rack) {
                    let pruned_links = self
                        .rack_ref_mut(src)
                        .map(crate::mixer::Rack::prune_mod_links)
                        .unwrap_or_default();
                    if !pruned_links.is_empty() {
                        self.prune_address_refs(|addr| {
                            matches!(
                                addr,
                                ParamRef::RackModLink { rack, link }
                                    if rack == src && pruned_links.contains(&link)
                            )
                        });
                    }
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
            Edit::AddRackModulator { rack, modulator } => {
                let target_rack = self
                    .rack_ref_mut(*rack)
                    .with_context(|| format!("Rack {rack} does not exist"))?;
                ensure!(
                    target_rack.modulator(modulator.id).is_none(),
                    "Rack modulator #{} already exists on '{}'",
                    modulator.id,
                    target_rack.name
                );
                ensure!(
                    target_rack.modulators.len() < crate::mixer::MAX_RACK_MODULATORS,
                    "Rack '{}' already has the maximum {} modulators",
                    target_rack.name,
                    crate::mixer::MAX_RACK_MODULATORS
                );
                target_rack.modulators.push(modulator.clone());
            }
            Edit::RemoveRackModulator { rack, modulator } => {
                let target_rack = self
                    .rack_ref_mut(*rack)
                    .with_context(|| format!("Rack {rack} does not exist"))?;
                let pos = target_rack
                    .modulators
                    .iter()
                    .position(|m| m.id == *modulator)
                    .with_context(|| {
                        format!(
                            "Rack modulator #{modulator} does not exist on '{}'",
                            target_rack.name
                        )
                    })?;
                target_rack.modulators.remove(pos);
                let pruned_links = target_rack.prune_mod_links();
                self.prune_address_refs(|addr| match addr {
                    ParamRef::RackMod {
                        rack: r,
                        modulator: m,
                        ..
                    } => r == *rack && m == *modulator,
                    ParamRef::RackModLink { rack: r, link } => {
                        r == *rack && pruned_links.contains(&link)
                    }
                    _ => false,
                });
            }
            Edit::UpdateRackModulator {
                rack,
                modulator,
                name,
                bypassed,
                trigger_lane,
            } => {
                let target_rack = self
                    .rack_ref_mut(*rack)
                    .with_context(|| format!("Rack {rack} does not exist"))?;
                let existing = target_rack.modulator_mut(*modulator).with_context(|| {
                    format!("Rack modulator #{modulator} does not exist on {rack}")
                })?;
                if let Some(next_name) = name {
                    existing.name = next_name.trim().into();
                }
                if let Some(next_bypassed) = bypassed {
                    existing.bypassed = *next_bypassed;
                }
                if let Some(next_lane) = trigger_lane {
                    existing.trigger_lane = *next_lane;
                }
            }
            Edit::AddRackModLink { rack, link } => {
                let target_rack = self
                    .rack_ref_mut(*rack)
                    .with_context(|| format!("Rack {rack} does not exist"))?;
                ensure!(
                    target_rack.mod_link(link.id).is_none(),
                    "Rack mod link #{} already exists on '{}'",
                    link.id,
                    target_rack.name
                );
                ensure!(
                    target_rack.mod_links.len() < crate::mixer::MAX_RACK_MOD_LINKS,
                    "Rack '{}' already has the maximum {} modulation links",
                    target_rack.name,
                    crate::mixer::MAX_RACK_MOD_LINKS
                );
                target_rack.mod_links.push(*link);
            }
            Edit::RemoveRackModLink { rack, link } => {
                let target_rack = self
                    .rack_ref_mut(*rack)
                    .with_context(|| format!("Rack {rack} does not exist"))?;
                let pos = target_rack
                    .mod_links
                    .iter()
                    .position(|l| l.id == *link)
                    .with_context(|| {
                        format!(
                            "Rack mod link #{link} does not exist on '{}'",
                            target_rack.name
                        )
                    })?;
                target_rack.mod_links.remove(pos);
                self.prune_address_refs(|addr| {
                    matches!(addr, ParamRef::RackModLink { rack: r, link: l } if r == *rack && l == *link)
                });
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
            Edit::SetTempo { bpm } => self.bpm = crate::domain::Bpm::new(*bpm)?,
            Edit::SetTimeSignature { time_signature } => self.time_signature = *time_signature,
            Edit::SetKey { root_midi, scale } => {
                self.root_midi = *root_midi;
                self.scale = scale.clone();
            }
            Edit::SetHarmony { node } => self.harmony = *node,
            Edit::SetFeel { amount } => self.feel = *amount,
            Edit::SetBars { bars } => self.bars = (*bars).try_into()?,
            Edit::SetEndRule { end } => self.end = *end,
            Edit::RenameProject { title } => {
                self.title = crate::domain::SongName::new(title.trim(), "Project")?
            }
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
                        .any(|m| m.target == ParamRef::Macro { index: *index }),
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
                    |addr| matches!(addr, ParamRef::Macro { index: i } if i == *index),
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

    fn set_param(&mut self, address: ParamRef, value: f32) -> Result<()> {
        if let Some((rack_id, param)) = address.as_voice() {
            let (_, patch) = self.require_voice_patch_mut(rack_id)?;
            return patch.write_param_native(param, value);
        }
        match address {
            ParamRef::Out { rack, param } => {
                let out = self.rack_out_mut(rack).context("Rack is missing")?;
                match param {
                    OutParam::Gain => {
                        ensure!(
                            value.is_finite()
                                && (0.0..=crate::dsp::MAX_CHANNEL_GAIN).contains(&value),
                            "Out gain must be within 0..={}",
                            crate::dsp::MAX_CHANNEL_GAIN
                        );
                        out.gain = value;
                    }
                    OutParam::Pan => {
                        ensure!(
                            value.is_finite() && (-1.0..=1.0).contains(&value),
                            "Out pan must be within -1..=1"
                        );
                        out.pan = value;
                    }
                }
            }
            ParamRef::Send { rack, target } => {
                ensure!(
                    value.is_finite() && (0.0..=1.0).contains(&value),
                    "Send amount must be within 0..=1"
                );
                let RackRef::Rack(id) = rack else {
                    bail!("Master rack cannot hold outgoing sends");
                };
                let src = self.rack_mut(id).context("Rack is missing")?;
                if let Some(send) = src.out.sends.iter_mut().find(|s| s.target == target) {
                    send.amount = value;
                } else {
                    src.out.sends.push(RackSend {
                        target,
                        amount: value,
                    });
                }
            }
            ParamRef::Effect { device, param } => {
                let target = self
                    .device_mut(device)
                    .context("Effect device is missing")?;
                target.write_native(param, value)?;
            }
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => {
                let target = self
                    .rack_ref_mut(rack)
                    .and_then(|r| r.modulator_mut(modulator))
                    .context("Rack modulator is missing")?;
                target.kind.write_native(param, value)?;
            }
            ParamRef::RackModLink { rack, link } => {
                ensure!(
                    value.is_finite() && (-1.0..=1.0).contains(&value),
                    "Rack mod link depth must be within -1..=1"
                );
                let target = self
                    .rack_ref_mut(rack)
                    .and_then(|r| r.mod_link_mut(link))
                    .context("Rack mod link is missing")?;
                target.amount = value;
            }
            ParamRef::Macro { index } => self.set_macro_value(index, value)?,
            ParamRef::Node { node, param } => {
                let target = self.node_mut(node).context("Node is missing")?;
                target.body.write_param(param, value)?;
            }
            ParamRef::Lane { lane, slot } => {
                let target = self.lane_mut(lane).context("Lane is missing")?;
                target.voice.set_slot(slot, Some(value))?;
            }
            ParamRef::Placement { placement, slot } => {
                let target = self
                    .any_placement_mut(placement)
                    .context("Placement is missing")?;
                target.voice.set_slot(slot, Some(value))?;
            }
            ParamRef::Song { slot } => {
                slot.validate_native(value)?;
                match slot {
                    ConductorSlotParam::Tempo => {
                        self.bpm = crate::domain::Bpm::new(f64::from(value))?
                    }
                    ConductorSlotParam::Feel => self.feel = Some(value),
                }
            }
            ParamRef::Section { section, slot } => {
                let target = self.section_mut(section).context("Section is missing")?;
                target.conductor.set_slot(slot, Some(value))?;
            }
            ParamRef::Rack { .. }
            | ParamRef::Zone { .. }
            | ParamRef::Module { .. }
            | ParamRef::Cable { .. } => unreachable!(),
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
            matches!(addr, ParamRef::Placement { placement, .. } if !valid.contains(&placement))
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
