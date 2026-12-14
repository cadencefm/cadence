//! Project structural validation, node type/period signature checks, and dependency queries.

use super::{
    ConductorSlots, ContextMode, Id, Item, Lane, NodeBody, NodeOverrideScope, NodeType, Project,
    TransformOp, ValueUnit, VoiceSlots, ARP_RATE, CHANCE_PROBABILITY, DEGREE_OFFSET,
    EVERY_INTERVAL, MAX_COMBINE_INPUTS, MAX_DEPTH, MAX_DERIVED_OFFSET, MAX_GLOBAL_MODULATIONS,
    MAX_LANES, MAX_LITERAL_STEPS, MAX_NAME_LEN, MAX_NODES, MAX_PLACEMENTS, MAX_SECTIONS,
    MAX_SECTION_INSTANCES, RATCHET_COUNT, SHIFT_STEPS, SWING_AMOUNT, TIME_SCALE_FACTOR,
    TRANSPOSE_SEMITONES, VELOCITY_SCALE, VERSION,
};
use crate::macros::MAX_PROJECT_MACROS;
use crate::material::{ArpMode, PhaseMode};
use crate::params::ParamRef;
use anyhow::{ensure, Context, Result};
use cadence_music::event::{StepChange, StepCondition};
use cadence_sound::mixer::LiveFlags;
use cadence_sound::mixer::ValueMode;
use cadence_sound::mixer::{validate_rack_graph, EffectKind, Rack, RackRef, RackRole, MAX_RACKS};
use std::collections::{HashMap, HashSet};

impl Project {
    /// Validate that `address` names an existing entity and an automatable parameter
    /// across all Sound (`Rack`, `Zone`, `Module`, `Cable`, `Out`, `Send`, `Effect`),
    /// Score (`Node`, `Lane`, `Song`, `Section`), and `Macro` addresses.
    pub fn validate_address(&self, address: ParamRef) -> Result<()> {
        if let Some((rack_id, param)) = address.as_voice() {
            let rack = self
                .voice_rack(rack_id)
                .context("Target voice rack is missing")?;
            return rack.validate_voice_param(param);
        }
        match address {
            ParamRef::Out { rack, .. } => {
                ensure!(self.rack_ref(rack).is_some(), "Target rack is missing");
            }
            ParamRef::Send { rack, target } => {
                ensure!(
                    matches!(
                        rack,
                        RackRef::Rack(id)
                            if self.rack(id).is_some_and(|r| r.role().can_send())
                    ),
                    "Send source rack must be an existing Voice or Bus Rack"
                );
                ensure!(
                    self.rack(target)
                        .is_some_and(|r| r.role() == RackRole::Return),
                    "Send target must be an existing Return Rack"
                );
            }
            ParamRef::Effect { device, param } => {
                ensure!(
                    self.device(device)
                        .is_some_and(|(_, d)| d.read_normalized(param).is_some()),
                    "Target effect device or parameter is missing"
                );
            }
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => {
                let m = self
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .context("Target rack modulator is missing")?;
                ensure!(
                    m.kind.supports_param(param),
                    "Rack modulator '{}' does not support parameter {}",
                    m.name,
                    param.label()
                );
            }
            ParamRef::RackModLink { rack, link } => {
                ensure!(
                    self.rack_ref(rack).and_then(|r| r.mod_link(link)).is_some(),
                    "Target rack mod link is missing"
                );
            }
            ParamRef::Macro { index } => {
                ensure!(
                    usize::from(index) < MAX_PROJECT_MACROS && self.macro_control(index).is_some(),
                    "Target Macro {} does not exist",
                    usize::from(index) + 1
                );
            }
            ParamRef::Node { node, param } => {
                let target = self
                    .node(node)
                    .with_context(|| format!("Target node {node} is missing"))?;
                ensure!(
                    target.body.supported_params().contains(&param),
                    "Node '{}' does not support parameter {}",
                    target.display_name(),
                    param.label()
                );
            }
            ParamRef::Lane { lane, .. } => {
                ensure!(self.lane(lane).is_some(), "Target lane {lane} is missing");
            }
            ParamRef::Placement { placement, .. } => {
                ensure!(
                    self.any_placement(placement).is_some(),
                    "Target placement {placement} is missing"
                );
            }
            ParamRef::Song { .. } => {}
            ParamRef::Section { section, .. } => {
                ensure!(
                    self.section(section).is_some(),
                    "Target section {section} is missing"
                );
            }
            ParamRef::Rack { .. }
            | ParamRef::Zone { .. }
            | ParamRef::Module { .. }
            | ParamRef::Cable { .. } => unreachable!(),
        }
        Ok(())
    }

    /// Validate that `value` is finite and within the native domain of `address`.
    pub(super) fn validate_param_native_value(&self, address: ParamRef, value: f32) -> Result<()> {
        self.param_spec(address)
            .context("Parameter address does not exist")?
            .validate_native(value)
    }

    pub fn dependencies(&self, id: Id) -> Result<Vec<Id>> {
        Ok(self.node(id).context("Node does not exist")?.body.sources())
    }

    /// Everything placed above the song: the items of every section and the overrides of
    /// every instance.
    pub fn sheet_items(&self) -> impl Iterator<Item = &Item> {
        self.sections
            .iter()
            .flat_map(|section| section.items.iter())
            .chain(
                self.instances
                    .iter()
                    .flat_map(|instance| instance.overrides.iter()),
            )
    }

    /// Every node `lane` plays or can launch: placed on the song, placed by a section or
    /// one of its instances, or listed in `lane.launch`.
    pub fn lane_nodes<'a>(&'a self, lane: &'a Lane) -> impl Iterator<Item = Id> + 'a {
        lane.placements
            .iter()
            .map(|placement| placement.node)
            .chain(lane.launch.iter().map(|entry| entry.node))
            .chain(
                self.sheet_items()
                    .filter(move |item| item.lane() == lane.id)
                    .filter_map(|item| item.as_play().map(|p| p.node)),
            )
    }

    /// How many items lie on `lane`, on every sheet: the song's and those of every
    /// section and instance.
    pub fn placements_on(&self, lane: &Lane) -> usize {
        lane.placements.len()
            + self
                .sheet_items()
                .filter(|item| item.lane() == lane.id)
                .count()
    }

    /// The IDs of every placement (on Song, Section, or Instance) playing a node accepted by `plays`.
    pub fn placements_playing(&self, plays: impl Fn(Id) -> bool) -> Vec<Id> {
        self.lanes
            .iter()
            .flat_map(|lane| lane.placements.iter().map(|p| (p.id, p.node)))
            .chain(
                self.sheet_items()
                    .filter_map(|item| item.as_play().map(|p| (p.id, p.node))),
            )
            .filter(|(_, node)| plays(*node))
            .map(|(id, _)| id)
            .collect()
    }

    /// Repeat period of `node_id` when every active reachable node in its subgraph is strictly
    /// periodic (no active `Chance`, `Arp(Random)`, or `NoteEvent.probability < 1.0`).
    /// Returns `None` when any active reachable node depends on unwrapped clock time or is missing.
    pub fn strictly_periodic_period(&self, node_id: Id) -> Option<u64> {
        self.node(node_id)?;
        let stopped = self.visit_note_dag_in(
            std::iter::once(node_id),
            None,
            super::graph::DagWalkOptions::ACTIVE_FULL_SUBGRAPH,
            |node| {
                let non_periodic = match &node.body {
                    NodeBody::Notes { events, .. } => {
                        events.iter().any(|ev| ev.probability() < 1.0)
                    }
                    NodeBody::Variation { base, changes } => {
                        self.node(*base).is_none()
                            || changes
                                .iter()
                                .any(|c| c.events.iter().any(|ev| ev.probability() < 1.0))
                    }
                    NodeBody::Apply { op, main, side, .. } => {
                        self.node(*main).is_none()
                            || side.iter().any(|&s| self.node(s).is_none())
                            || matches!(
                                op,
                                TransformOp::Chance { .. }
                                    | TransformOp::Arp {
                                        mode: ArpMode::Random,
                                        ..
                                    }
                            )
                    }
                    _ => false,
                };
                if non_periodic {
                    std::ops::ControlFlow::Break(())
                } else {
                    std::ops::ControlFlow::Continue(())
                }
            },
        );
        if stopped {
            return None;
        }
        let period = self.node_period(node_id).ok()?;
        (period > 0 && i64::try_from(period).is_ok()).then_some(period)
    }

    /// True when `lane` names `rack`.
    pub fn lane_plays(&self, lane: &Lane, rack: Id) -> bool {
        lane.rack == rack
    }

    /// True when two lanes share the same Voice Rack.
    pub fn lanes_share_a_rack(&self, a: &Lane, b: &Lane) -> bool {
        a.rack == b.rack
    }

    /// True when at least one entity points at `node_id`.
    pub fn node_in_use(&self, id: Id) -> bool {
        self.pointer_counts().contains_key(&id)
    }

    pub fn validate_flags(&self, flags: &LiveFlags) -> Result<()> {
        for &id in flags.muted_lanes.iter().chain(&flags.solo_lanes) {
            ensure!(
                self.lane(id).is_some(),
                "Live flag references missing lane {id}"
            );
        }
        for &id in flags.muted_racks.iter().chain(&flags.solo_racks) {
            ensure!(
                self.rack(id).is_some(),
                "Live flag references missing rack {id}"
            );
        }
        Ok(())
    }

    pub fn prune_flags(&self, flags: &mut LiveFlags) {
        flags.muted_lanes.retain(|id| self.lane(*id).is_some());
        flags.solo_lanes.retain(|id| self.lane(*id).is_some());
        flags.muted_racks.retain(|id| self.rack(*id).is_some());
        flags.solo_racks.retain(|id| self.rack(*id).is_some());
    }

    /// Check the project identity independently of the payload's field layout.
    pub fn validate_version(version: u32) -> Result<()> {
        ensure!(
            version == VERSION,
            "Unsupported project version {version} (expected {VERSION})"
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        Self::validate_version(self.version)?;
        if let Some(bank) = &self.groove_bank {
            bank.validate()
                .context("Invalid project groove bank reference")?;
        }
        self.time_signature
            .validate()
            .context("Invalid song time signature")?;
        valid_key(self.root_midi, &self.scale)?;
        if let Some(harmony) = self.harmony {
            ensure!(
                self.node(harmony).is_some(),
                "The song harmony points at a missing node"
            );
            ensure!(
                self.node_type(harmony)? == NodeType::Values(ValueUnit::Degrees),
                "The song harmony must be a degree curve"
            );
        }
        if let Some(feel) = self.feel {
            ensure!(
                feel.is_finite() && SWING_AMOUNT.contains(&feel),
                "The song feel must be finite and within {}..={}",
                *SWING_AMOUNT.start(),
                *SWING_AMOUNT.end()
            );
        }
        ensure!(
            self.nodes.len() <= MAX_NODES
                && self.racks.len() <= MAX_RACKS
                && self.lanes.len() <= MAX_LANES
                && self.sections.len() <= MAX_SECTIONS,
            "Authoring object count exceeds workspace bounds"
        );

        unique(self.racks.iter().map(|r| (r.id, r.name.as_str())), "rack")?;
        unique(self.lanes.iter().map(|p| (p.id, p.name.as_str())), "lane")?;
        unique(
            self.sections.iter().map(|p| (p.id, p.name.as_str())),
            "section",
        )?;
        unique(
            self.modulations.iter().map(|p| (p.id, p.name.as_str())),
            "modulation",
        )?;

        // Validate Voice Rack sample paths (full Sound Rack topology validated below).
        for rack in &self.racks {
            if let Some(voice) = rack.voice_patch() {
                for (_, zone, _, smp) in voice.sampler_modules() {
                    if let Some(path) = &smp.path {
                        ensure!(
                            !std::path::Path::new(path).is_absolute(),
                            "Rack {} zone {} sample path must be project-relative or a catalog label, not absolute ({path})",
                            rack.name,
                            zone.name()
                        );
                    }
                }
            }
        }

        // Validate section instance spans & uniqueness first so placements can validate `ContextMode::Instance`.
        ensure!(
            self.instances.len() <= MAX_SECTION_INSTANCES,
            "Too many section instances (max {MAX_SECTION_INSTANCES})"
        );
        let mut instance_ids = HashSet::with_capacity(self.instances.len());
        let mut spans = Vec::with_capacity(self.instances.len());
        for instance in &self.instances {
            ensure!(instance.id > 0, "Section instance ID must be nonzero");
            ensure!(
                instance_ids.insert(instance.id),
                "Duplicate section instance ID {}",
                instance.id
            );
            let section = self
                .section(instance.section)
                .with_context(|| format!("Instance {} places a missing section", instance.id))?;
            let end = instance
                .start_step
                .checked_add(section.length_steps)
                .filter(|end| *end <= self.arrangement_steps() as u32)
                .with_context(|| {
                    format!(
                        "Section '{}' is placed past the end of the song",
                        section.name
                    )
                })?;
            spans.push((instance.start_step, end, instance.id));
        }
        nonoverlap(&mut spans, "Sections are placed over one another")?;

        // Validate lanes and song placements.
        let mut placement_ids = HashSet::new();
        for lane in &self.lanes {
            ensure!(
                self.voice_rack(lane.rack).is_some(),
                "Lane '{}' must target an existing Voice Rack",
                lane.name
            );
            validate_voice_slots(&lane.voice).with_context(|| format!("Lane '{}'", lane.name))?;
            let mut ranges = Vec::with_capacity(lane.placements.len());
            for place in &lane.placements {
                ensure!(place.id > 0, "Placement ID must be nonzero");
                ensure!(
                    placement_ids.insert(place.id),
                    "Duplicate placement ID {}",
                    place.id
                );
                ensure!(
                    placement_ids.len() <= MAX_PLACEMENTS,
                    "Too many placements (max {MAX_PLACEMENTS})"
                );
                ensure!(
                    place.start_step >= 0,
                    "Song placement {} cannot have a negative start step",
                    place.id
                );
                ensure!(
                    place.phase != PhaseMode::Section,
                    "Song placement {} cannot use Section phase; use Song or Restart",
                    place.id
                );
                let end = place.end_step().context("Placement range overflow")?;
                ensure!(
                    place.length_steps > 0 && end <= self.arrangement_steps() as i32,
                    "Placement must fit the arrangement"
                );
                ensure!(
                    place.offset_steps.unsigned_abs() <= MAX_DERIVED_OFFSET,
                    "Phase offset exceeds ±{MAX_DERIVED_OFFSET} steps"
                );
                ensure!(
                    self.node_type(place.node).with_context(|| format!(
                        "Placement {} has a missing or invalid node",
                        place.id
                    ))? == NodeType::Notes,
                    "Placement {} must point at a Notes node",
                    place.id
                );
                validate_context_mode(place.context, &instance_ids)?;
                validate_voice_slots(&place.voice)
                    .with_context(|| format!("Placement {}", place.id))?;
                ranges.push((place.start_step, end, place.id));
                valid_exceptions(&place.exceptions, place.length_steps)?;
            }
            nonoverlap(
                &mut ranges,
                &format!("Lane {} has overlapping placements", lane.name),
            )?;
        }

        // Validate sections: length, conductor slots, pinned values, node overrides, and sheet items.
        for section in &self.sections {
            let owner = format!("section '{}'", section.name);
            ensure!(
                section.length_steps > 0 && section.length_steps <= self.arrangement_steps() as u32,
                "Section '{}' length must be 1..={} steps",
                section.name,
                self.arrangement_steps()
            );
            self.validate_conductor_slots(&section.conductor, &owner)?;
            self.validate_pinned_values(&section.values, &owner)?;
            if !section.node_overrides.is_empty() {
                self.validate_node_overrides(
                    &section.node_overrides,
                    NodeOverrideScope::Section(section.id),
                    &owner,
                )?;
            }
            self.valid_sheet_items(&section.items, &owner, &instance_ids, &mut placement_ids)?;
        }

        // Validate section instances: conductor slots, pinned values, node overrides, and item overrides.
        let bar_map = self.bar_map();
        for instance in &self.instances {
            let Some(section) = self.section(instance.section) else {
                continue;
            };
            let owner = format!(
                "the instance of '{}' at bar {}",
                section.name,
                bar_map.bar_at_step(u64::from(instance.start_step)).bar + 1
            );
            self.validate_conductor_slots(&instance.conductor, &owner)?;
            self.validate_pinned_values(&instance.values, &owner)?;
            if !instance.node_overrides.is_empty() {
                self.validate_node_overrides(
                    &instance.node_overrides,
                    NodeOverrideScope::Instance(instance.id),
                    &owner,
                )?;
            }
            self.valid_sheet_items(
                &instance.overrides,
                &owner,
                &instance_ids,
                &mut placement_ids,
            )?;
        }

        // Validate global modulations.
        ensure!(
            self.modulations.len() <= MAX_GLOBAL_MODULATIONS,
            "Too many global modulations (max {MAX_GLOBAL_MODULATIONS})"
        );
        let mut global_targets = HashSet::with_capacity(self.modulations.len());
        for modulation in &self.modulations {
            ensure!(
                global_targets.insert(modulation.target),
                "A parameter has multiple global modulations; compose its source explicitly"
            );
            ensure!(
                self.node_type(modulation.node)? == NodeType::Values(ValueUnit::Normalized),
                "Modulations require normalized Values nodes"
            );
            self.validate_address(modulation.target)
                .with_context(|| format!("Modulation '{}'", modulation.name))?;
        }

        // Validate project macros.
        if !self.macros.is_empty() {
            ensure!(
                self.macros.len() <= MAX_PROJECT_MACROS,
                "At most {MAX_PROJECT_MACROS} project macros are supported"
            );
            let mut macro_indices = HashSet::with_capacity(self.macros.len());
            for mac in &self.macros {
                mac.validate_self()?;
                ensure!(
                    macro_indices.insert(mac.index),
                    "Duplicate project macro index {}",
                    mac.index + 1
                );
                for binding in &mac.bindings {
                    self.validate_address(binding.target)
                        .with_context(|| format!("Macro {} binding", mac.index + 1))?;
                }
            }
        }

        // Validate sidechain ducks.
        for duck in &self.ducks {
            ensure!(
                self.lane(duck.source_lane()).is_some(),
                "Duck source lane {} is missing",
                duck.source_lane()
            );
        }

        // Validate Rack modulator trigger lanes across all Racks + Master.
        for rack in self.racks.iter().chain(std::iter::once(&self.master)) {
            for m in &rack.modulators {
                if let Some(lane_id) = m.trigger_lane {
                    ensure!(
                        self.lane(lane_id).is_some(),
                        "Rack '{}' modulator '{}' trigger lane {lane_id} is missing",
                        rack.name,
                        m.name
                    );
                }
            }
        }

        // Validate filter envelope trigger nodes.
        for dev in self.all_effects() {
            if let EffectKind::Filter(patch) = dev.kind {
                if let Some(node_id) = patch.env_node_id {
                    let ntype = self
                        .node_type(node_id)
                        .with_context(|| format!("Filter envelope node {node_id} is missing"))?;
                    ensure!(
                        !matches!(ntype, NodeType::Values(ValueUnit::Degrees)),
                        "Filter envelope node {node_id} cannot use degree Values; use Notes, Rhythm, or normalized Values"
                    );
                }
            }
        }

        self.validate_live_setup()?;
        let rack_refs: Vec<&Rack> = self.racks.iter().collect();
        validate_rack_graph(&self.master, &rack_refs, &self.ducks)?;
        Ok(())
    }

    fn validate_conductor_slots(&self, conductor: &ConductorSlots, owner: &str) -> Result<()> {
        if let Some(harmony) = conductor.harmony {
            ensure!(
                self.node(harmony).is_some(),
                "The harmony of {owner} points at a missing node"
            );
            ensure!(
                self.node_type(harmony)? == NodeType::Values(ValueUnit::Degrees),
                "The harmony of {owner} must be a degree curve"
            );
        }
        if let Some(tempo) = conductor.tempo {
            cadence_music::tempo::Bpm::new(tempo)
                .with_context(|| format!("Invalid tempo of {owner}"))?;
        }
        if let Some(feel) = conductor.feel {
            ensure!(
                feel.is_finite() && SWING_AMOUNT.contains(&feel),
                "Feel of {owner} must be finite and within {}..={}",
                *SWING_AMOUNT.start(),
                *SWING_AMOUNT.end()
            );
        }
        if let Some(ts) = conductor.time_signature {
            ts.validate()
                .with_context(|| format!("Time signature of {owner}"))?;
        }
        Ok(())
    }

    fn validate_node_overrides(
        &self,
        overrides: &[(Id, Id)],
        scope: NodeOverrideScope,
        owner: &str,
    ) -> Result<()> {
        let mut seen_targets = HashSet::with_capacity(overrides.len());
        for &(target, replacement) in overrides {
            ensure!(
                seen_targets.insert(target),
                "Duplicate node override for node {target} on {owner}"
            );
            ensure!(
                target != replacement,
                "Node override on {owner} cannot replace node {target} with itself"
            );
            ensure!(
                self.node(target).is_some(),
                "Node override target {target} on {owner} does not exist"
            );
            ensure!(
                self.node(replacement).is_some(),
                "Node override replacement {replacement} on {owner} does not exist"
            );
            let target_type = self.node_type(target)?;
            let rep_type = self.node_type(replacement)?;
            ensure!(
                target_type == rep_type,
                "Node override on {owner} must match node types (target {target} is {target_type:?}, replacement {replacement} is {rep_type:?})"
            );
        }
        // Verify the entire substituted graph in `scope` remains strictly acyclic, well-typed,
        // within `MAX_DEPTH`, and free of period overflows.
        let mut sig_memo = HashMap::with_capacity(self.nodes.len());
        let mut visiting = HashSet::new();
        for node in &self.nodes {
            visiting.clear();
            self.signature_in(node.id, Some(scope), 0, &mut visiting, &mut sig_memo)
                .with_context(|| {
                    format!(
                        "Node override on {owner} makes node '{}' invalid",
                        node.display_name()
                    )
                })?;
        }
        Ok(())
    }

    fn validate_pinned_values(&self, values: &[(ParamRef, f32)], owner: &str) -> Result<()> {
        let mut seen = HashSet::with_capacity(values.len());
        for &(address, value) in values {
            ensure!(
                seen.insert(address),
                "Duplicate pinned value address in {owner}"
            );
            self.validate_address(address)
                .with_context(|| format!("Pinned value in {owner}"))?;
            self.validate_param_native_value(address, value)
                .with_context(|| format!("Pinned value in {owner}"))?;
        }
        Ok(())
    }

    /// Validate sheet items (`Section.items` or `SectionInstance.overrides`): lanes exist,
    /// spans are bounded, play items point at valid Notes nodes with valid context/voice/exceptions,
    /// and no two items overlap on the same lane.
    fn valid_sheet_items(
        &self,
        items: &[Item],
        owner: &str,
        instance_ids: &HashSet<Id>,
        placement_ids: &mut HashSet<Id>,
    ) -> Result<()> {
        let max_steps = cadence_music::tempo::MAX_SONG_STEPS as u32;
        let mut by_lane: HashMap<Id, Vec<(i32, i32, Id)>> = HashMap::new();
        for item in items {
            let id = item.id();
            let lane = item.lane();
            let start = item.start_step();
            let length = item.length_steps();
            ensure!(id > 0, "Placement ID must be nonzero");
            ensure!(placement_ids.insert(id), "Duplicate placement ID {id}");
            ensure!(
                placement_ids.len() <= MAX_PLACEMENTS,
                "Too many placements (max {MAX_PLACEMENTS})"
            );
            ensure!(
                self.lane(lane).is_some(),
                "A block of {owner} targets a missing lane"
            );
            ensure!(
                length > 0 && length <= max_steps,
                "A block of {owner} must have length 1..={max_steps}"
            );
            ensure!(
                start.unsigned_abs() <= max_steps,
                "A block of {owner} starts outside arrangement bounds"
            );
            let end = item
                .end_step()
                .with_context(|| format!("A block of {owner} overflows step bounds"))?;
            if let Item::Play { placement, .. } = item {
                ensure!(
                    self.node_type(placement.node)
                        .with_context(|| format!("A block of {owner} points at a missing node"))?
                        == NodeType::Notes,
                    "A block of {owner} must point at a Notes node"
                );
                ensure!(
                    placement.offset_steps.unsigned_abs() <= MAX_DERIVED_OFFSET,
                    "Phase offset exceeds ±{MAX_DERIVED_OFFSET} steps"
                );
                validate_context_mode(placement.context, instance_ids)?;
                validate_voice_slots(&placement.voice)
                    .with_context(|| format!("A block of {owner}"))?;
                valid_exceptions(&placement.exceptions, placement.length_steps)?;
            }
            by_lane.entry(lane).or_default().push((start, end, id));
        }
        for ranges in by_lane.values_mut() {
            nonoverlap(
                ranges,
                &format!("Two blocks of {owner} lie over each other on a lane"),
            )?;
        }
        Ok(())
    }
}

fn validate_voice_slots(voice: &VoiceSlots) -> Result<()> {
    if let Some(transpose) = voice.transpose {
        ensure!(
            TRANSPOSE_SEMITONES.contains(&transpose),
            "Voice transpose must be within {}..={} semitones",
            *TRANSPOSE_SEMITONES.start(),
            *TRANSPOSE_SEMITONES.end()
        );
    }
    if let Some(dynamics) = voice.dynamics {
        ensure!(
            dynamics.is_finite() && VELOCITY_SCALE.contains(&dynamics),
            "Voice dynamics must be finite and within {}..={}",
            *VELOCITY_SCALE.start(),
            *VELOCITY_SCALE.end()
        );
    }
    if let Some(feel) = voice.feel {
        ensure!(
            feel.is_finite() && SWING_AMOUNT.contains(&feel),
            "Voice feel must be finite and within {}..={}",
            *SWING_AMOUNT.start(),
            *SWING_AMOUNT.end()
        );
    }
    Ok(())
}

fn validate_context_mode(context: ContextMode, instance_ids: &HashSet<Id>) -> Result<()> {
    if let ContextMode::Instance(id) = context {
        ensure!(
            instance_ids.contains(&id),
            "Placement context references missing section instance {id}"
        );
    }
    Ok(())
}

fn valid_name(name: &str) -> Result<()> {
    cadence_notation::units::validate_entity_name(name, MAX_NAME_LEN, "Entity")
}

fn unique<'a>(items: impl Iterator<Item = (Id, &'a str)>, kind: &str) -> Result<()> {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for (id, name) in items {
        ensure!(id > 0, "{kind} ID must be nonzero");
        valid_name(name)?;
        ensure!(ids.insert(id), "Duplicate {kind} ID {id}");
        ensure!(names.insert(name), "Duplicate {kind} name {name}");
    }
    Ok(())
}

/// Exceptions address single steps of the placement that carries them.
fn valid_exceptions(exceptions: &[StepChange], length_steps: u32) -> Result<()> {
    let mut seen = HashSet::with_capacity(exceptions.len());
    for local in exceptions {
        ensure!(
            local.step < length_steps && seen.insert(local.step),
            "Placement exceptions must have unique relative positions inside their placement"
        );
        for ev in &local.events {
            cadence_music::event::validate_note_event(ev)?;
            // An exception addresses one occurrence, not another repeating source.
            ensure!(
                ev.condition == StepCondition::ALWAYS,
                "Placement-local exceptions must be unconditional; put repeating conditions on the source node"
            );
        }
    }
    Ok(())
}

fn nonoverlap<T: Ord + Copy>(ranges: &mut [(T, T, Id)], message: &str) -> Result<()> {
    ranges.sort_by_key(|r| (r.0, r.1, r.2));
    ensure!(
        ranges.windows(2).all(|pair| pair[0].1 <= pair[1].0),
        "{message}"
    );
    Ok(())
}

fn valid_key(root_midi: u8, scale: &[i8]) -> Result<()> {
    super::Key::validate_parts(root_midi, scale)
}
