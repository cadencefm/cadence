//! Project structural validation, node type/period signature checks, and dependency queries.

use super::{
    ArpMode, ConductorSlots, ContextMode, Id, Item, Lane, LiveFlags, NodeBody, NodeOverrideScope,
    NodeType, PhaseMode, Project, TransformOp, ValueUnit, VoiceSlots, ARP_RATE, CHANCE_PROBABILITY,
    DEGREE_OFFSET, EVERY_INTERVAL, MAX_BARS, MAX_DEPTH, MAX_DERIVED_OFFSET, MAX_GLOBAL_MODULATIONS,
    MAX_LANES, MAX_LITERAL_STEPS, MAX_NODES, MAX_PLACEMENTS, MAX_PROJECT_MACROS, MAX_SECTIONS,
    MAX_SECTION_INSTANCES, MAX_STEPS_PER_BAR, RATCHET_COUNT, SHIFT_STEPS, SWING_AMOUNT,
    TIME_SCALE_FACTOR, TRANSPOSE_SEMITONES, VELOCITY_SCALE, VERSION,
};
use crate::mixer::{validate_rack_graph, EffectKind, OutParam, Rack, RackRef, RackRole, MAX_RACKS};
use crate::music::{self, StepChange, StepCondition};
use crate::params::{ParamAddress, ValueMode};
use anyhow::{ensure, Context, Result};
use std::collections::{HashMap, HashSet};

const MAX_COMBINE_INPUTS: usize = 16;
const MAX_NAME_LEN: usize = 120;

impl Project {
    /// Validate that `address` names an existing entity and an automatable parameter
    /// across all Sound (`Rack`, `Zone`, `Module`, `Cable`, `Out`, `Send`, `Effect`),
    /// Score (`Node`, `Lane`, `Song`, `Section`), and `Macro` addresses.
    pub fn validate_address(&self, address: ParamAddress) -> Result<()> {
        if let Some((rack_id, param)) = address.as_voice() {
            let rack = self
                .voice_rack(rack_id)
                .context("Target voice rack is missing")?;
            return rack.validate_voice_param(param);
        }
        match address {
            ParamAddress::Out { rack, .. } => {
                ensure!(self.rack_ref(rack).is_some(), "Target rack is missing");
            }
            ParamAddress::Send { rack, target } => {
                ensure!(
                    matches!(
                        rack,
                        RackRef::Rack(id)
                            if self.rack(id).is_some_and(|r| r.role.can_send())
                    ),
                    "Send source rack must be an existing Voice or Bus Rack"
                );
                ensure!(
                    self.rack(target)
                        .is_some_and(|r| r.role == RackRole::Return),
                    "Send target must be an existing Return Rack"
                );
            }
            ParamAddress::Effect { device, param } => {
                ensure!(
                    self.device(device)
                        .is_some_and(|(_, d)| d.read_normalized(param).is_some()),
                    "Target effect device or parameter is missing"
                );
            }
            ParamAddress::RackMod {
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
            ParamAddress::RackModLink { rack, link } => {
                ensure!(
                    self.rack_ref(rack).and_then(|r| r.mod_link(link)).is_some(),
                    "Target rack mod link is missing"
                );
            }
            ParamAddress::Macro { index } => {
                ensure!(
                    usize::from(index) < MAX_PROJECT_MACROS && self.macro_control(index).is_some(),
                    "Target Macro {} does not exist",
                    usize::from(index) + 1
                );
            }
            ParamAddress::Node { node, param } => {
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
            ParamAddress::Lane { lane, .. } => {
                ensure!(self.lane(lane).is_some(), "Target lane {lane} is missing");
            }
            ParamAddress::Placement { placement, .. } => {
                ensure!(
                    self.any_placement(placement).is_some(),
                    "Target placement {placement} is missing"
                );
            }
            ParamAddress::Song { .. } => {}
            ParamAddress::Section { section, .. } => {
                ensure!(
                    self.section(section).is_some(),
                    "Target section {section} is missing"
                );
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        }
        Ok(())
    }

    /// Validate that `value` is finite and within the native domain of `address`.
    pub(super) fn validate_param_native_value(
        &self,
        address: ParamAddress,
        value: f32,
    ) -> Result<()> {
        match address {
            ParamAddress::Rack { param, .. } => {
                let (lo, hi) = param.range();
                ensure!(
                    value.is_finite() && (lo..=hi).contains(&value),
                    "Rack {} must be finite and within {lo}..={hi}",
                    param.label()
                );
            }
            ParamAddress::Zone { param, .. } => {
                let (lo, hi) = param.range();
                ensure!(
                    value.is_finite() && (lo..=hi).contains(&value),
                    "Zone {} must be finite and within {lo}..={hi}",
                    param.label()
                );
            }
            ParamAddress::Module { param, .. } => param.validate_native(value)?,
            ParamAddress::Cable { rack, zone, cable } => {
                let r = self
                    .voice_rack(rack)
                    .context("Cable voice rack is missing")?;
                let z = r
                    .voice
                    .as_ref()
                    .and_then(|v| v.zone(zone))
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let c = z
                    .cable(cable)
                    .with_context(|| format!("Cable c{cable} does not exist"))?;
                let to_kind = z
                    .module(c.to_module)
                    .context("Cable target module is missing")?
                    .kind
                    .tag();
                let (lo, hi) = crate::rack::modules::cable_amount_range(to_kind, c.to_port);
                ensure!(
                    value.is_finite() && (lo..=hi).contains(&value),
                    "Cable c{cable} amount must be finite and within {lo}..={hi}"
                );
            }
            ParamAddress::Out { param, .. } => match param {
                OutParam::Gain => ensure!(
                    value.is_finite() && (0.0..=crate::dsp::MAX_CHANNEL_GAIN).contains(&value),
                    "Out gain must be finite and within 0..={}",
                    crate::dsp::MAX_CHANNEL_GAIN
                ),
                OutParam::Pan => ensure!(
                    value.is_finite() && (-1.0..=1.0).contains(&value),
                    "Out pan must be finite and within -1..=1"
                ),
            },
            ParamAddress::Send { .. } => ensure!(
                value.is_finite() && (0.0..=1.0).contains(&value),
                "Send amount must be finite and within 0..=1"
            ),
            ParamAddress::Effect { param, .. } => {
                let (lo, hi) = param.range();
                ensure!(
                    value.is_finite() && (lo..=hi).contains(&value),
                    "Effect {} must be finite and within {lo}..={hi}",
                    param.label()
                );
            }
            ParamAddress::RackMod { param, .. } => param.validate_native(value)?,
            ParamAddress::RackModLink { .. } => ensure!(
                value.is_finite() && (-1.0..=1.0).contains(&value),
                "Rack mod link depth must be finite and within -1..=1"
            ),
            ParamAddress::Macro { .. } => ensure!(
                value.is_finite() && (0.0..=1.0).contains(&value),
                "Macro value must be finite and within 0..=1"
            ),
            ParamAddress::Node { param, .. } => param.validate_native(value)?,
            ParamAddress::Lane { slot, .. } | ParamAddress::Placement { slot, .. } => {
                slot.validate_native(value)?
            }
            ParamAddress::Song { slot } | ParamAddress::Section { slot, .. } => {
                slot.validate_native(value)?
            }
        }
        Ok(())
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
        let mut pending = vec![node_id];
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let node = self.node(id)?;
            match &node.body {
                NodeBody::Notes { events, .. } => {
                    if events.iter().any(|ev| ev.probability < 1.0) {
                        return None;
                    }
                }
                NodeBody::Variation { base, changes } => {
                    if changes
                        .iter()
                        .any(|c| c.events.iter().any(|ev| ev.probability < 1.0))
                    {
                        return None;
                    }
                    pending.push(*base);
                }
                NodeBody::Apply {
                    op,
                    bypassed,
                    main,
                    side,
                } => {
                    if *bypassed && op.can_bypass() {
                        pending.push(*main);
                        continue;
                    }
                    if matches!(
                        op,
                        TransformOp::Chance { .. }
                            | TransformOp::Arp {
                                mode: ArpMode::Random,
                                ..
                            }
                    ) {
                        return None;
                    }
                    pending.push(*main);
                    pending.extend_from_slice(side);
                }
                _ => {}
            }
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

    pub(super) fn signature_in(
        &self,
        id: Id,
        scope: Option<NodeOverrideScope>,
        depth: usize,
        visiting: &mut HashSet<Id>,
        memo: &mut HashMap<(Id, usize), (NodeType, u64)>,
    ) -> Result<(NodeType, u64)> {
        ensure!(
            depth < MAX_DEPTH,
            "Node dependency depth exceeds {MAX_DEPTH}"
        );
        // Depth is part of the key: a shared subtree reached farther down must still respect
        // the root-to-leaf bound. Memoization prevents a compact DAG from blowing up validation.
        if let Some(result) = memo.get(&(id, depth)) {
            return Ok(*result);
        }
        ensure!(visiting.insert(id), "Node dependency cycle at {id}");
        if let Some((replacement, _)) = self.direct_node_override(scope, id) {
            ensure!(
                visiting.len() <= MAX_DEPTH,
                "Node override chain exceeds {MAX_DEPTH}"
            );
            let result = self.signature_in(replacement, scope, depth, visiting, memo);
            visiting.remove(&id);
            let result = result?;
            memo.insert((id, depth), result);
            return Ok(result);
        }
        let node = self
            .node(id)
            .with_context(|| format!("Missing node {id}"))?;
        let result = match &node.body {
            NodeBody::Notes {
                length_steps,
                events,
            } => {
                let turns = events.iter().try_fold(1u64, |turns, ev| {
                    lcm(turns, u64::from(ev.condition.every.max(1)))
                })?;
                let period = u64::from(*length_steps)
                    .checked_mul(turns)
                    .context("Conditional node period exceeds clock range")?;
                (NodeType::Notes, period)
            }
            NodeBody::Rhythm { steps } => (NodeType::Rhythm, steps.len() as u64),
            NodeBody::Values { unit, period, .. } | NodeBody::SeededValues { unit, period, .. } => {
                (NodeType::Values(*unit), u64::from(*period))
            }
            NodeBody::Euclidean { steps, .. } => (NodeType::Rhythm, u64::from(*steps)),
            NodeBody::Variation { base, changes } => {
                let (kind, base_period) =
                    self.signature_in(*base, scope, depth + 1, visiting, memo)?;
                ensure!(
                    kind == NodeType::Notes,
                    "Variation base must be a Notes node"
                );
                let turns = changes
                    .iter()
                    .flat_map(|c| c.events.iter())
                    .try_fold(1u64, |turns, ev| {
                        lcm(turns, u64::from(ev.condition.every.max(1)))
                    })?;
                let period = base_period
                    .checked_mul(turns)
                    .context("Variation period exceeds clock range")?;
                (NodeType::Notes, period)
            }
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                ensure!(
                    !*bypassed || op.can_bypass(),
                    "Transform '{}' cannot be bypassed",
                    op.label()
                );
                let (main_type, main_period) =
                    self.signature_in(*main, scope, depth + 1, visiting, memo)?;
                match op {
                    TransformOp::Follow => {
                        ensure!(
                            side.len() == 1,
                            "Follow requires exactly one degree curve side input"
                        );
                        let (side_type, side_period) =
                            self.signature_in(side[0], scope, depth + 1, visiting, memo)?;
                        ensure!(
                            main_type == NodeType::Notes
                                && side_type == NodeType::Values(ValueUnit::Degrees),
                            "Follow requires Notes and a degree Values curve"
                        );
                        let period = if *bypassed {
                            main_period
                        } else {
                            lcm(main_period, side_period)?
                        };
                        (NodeType::Notes, period)
                    }
                    TransformOp::Mask => {
                        ensure!(
                            side.len() == 1,
                            "Mask requires exactly one Rhythm or Notes side input"
                        );
                        let (side_type, side_period) =
                            self.signature_in(side[0], scope, depth + 1, visiting, memo)?;
                        ensure!(
                            main_type == NodeType::Notes
                                && matches!(side_type, NodeType::Rhythm | NodeType::Notes),
                            "Mask requires Notes and a Rhythm/Notes side input"
                        );
                        let period = if *bypassed {
                            main_period
                        } else {
                            lcm(main_period, side_period)?
                        };
                        (NodeType::Notes, period)
                    }
                    TransformOp::Transpose { .. }
                    | TransformOp::Velocity { .. }
                    | TransformOp::Ratchet { .. }
                    | TransformOp::Arp { .. }
                    | TransformOp::RangeFold { .. } => {
                        ensure!(side.is_empty(), "{} does not take side inputs", op.label());
                        ensure!(
                            main_type == NodeType::Notes,
                            "{} requires a Notes main input",
                            op.label()
                        );
                        (NodeType::Notes, main_period)
                    }
                    TransformOp::Shape => {
                        ensure!(
                            (1..=2).contains(&side.len()),
                            "Shape requires 1 or 2 normalized Values side inputs"
                        );
                        ensure!(main_type == NodeType::Notes, "Shape requires Notes");
                        let (kv, pv) =
                            self.signature_in(side[0], scope, depth + 1, visiting, memo)?;
                        ensure!(
                            kv == NodeType::Values(ValueUnit::Normalized),
                            "Shape velocity input must be normalized Values"
                        );
                        let mut period = lcm(main_period, pv)?;
                        if let Some(&gate_id) = side.get(1) {
                            let (kg, pg) =
                                self.signature_in(gate_id, scope, depth + 1, visiting, memo)?;
                            ensure!(
                                kg == NodeType::Values(ValueUnit::Normalized),
                                "Shape gate input must be normalized Values"
                            );
                            period = lcm(period, pg)?;
                        }
                        let final_period = if *bypassed { main_period } else { period };
                        (NodeType::Notes, final_period)
                    }
                    TransformOp::Control { .. } => {
                        ensure!(
                            side.len() == 1,
                            "Control requires exactly one normalized Values side input"
                        );
                        ensure!(main_type == NodeType::Notes, "Control requires Notes");
                        let (kc, pc) =
                            self.signature_in(side[0], scope, depth + 1, visiting, memo)?;
                        ensure!(
                            kc == NodeType::Values(ValueUnit::Normalized),
                            "Control side input must be normalized Values"
                        );
                        let period = if *bypassed {
                            main_period
                        } else {
                            lcm(main_period, pc)?
                        };
                        (NodeType::Notes, period)
                    }
                    TransformOp::NotesFromValues { .. } => {
                        ensure!(
                            side.len() == 1,
                            "Notes from values requires one Rhythm or Notes side input"
                        );
                        let (side_type, side_period) =
                            self.signature_in(side[0], scope, depth + 1, visiting, memo)?;
                        ensure!(
                            main_type == NodeType::Values(ValueUnit::Degrees)
                                && matches!(side_type, NodeType::Rhythm | NodeType::Notes),
                            "Notes from values requires degree Values and Rhythm/Notes"
                        );
                        (NodeType::Notes, lcm(main_period, side_period)?)
                    }
                    TransformOp::TimeScale { num, den } => {
                        ensure!(side.is_empty(), "Time scale does not take side inputs");
                        let n = u64::from((*num).max(1));
                        let d = u64::from((*den).max(1));
                        let scaled = (lcm(main_period.saturating_mul(d), n)? / n).max(1);
                        (main_type, scaled)
                    }
                    TransformOp::Swing { .. } => {
                        ensure!(side.is_empty(), "Swing does not take side inputs");
                        ensure!(main_type == NodeType::Notes, "Swing requires Notes");
                        let period = if *bypassed {
                            main_period
                        } else {
                            lcm(main_period, 2)?
                        };
                        (NodeType::Notes, period)
                    }
                    TransformOp::Shift { .. } | TransformOp::Reverse => {
                        ensure!(side.is_empty(), "{} does not take side inputs", op.label());
                        (main_type, main_period)
                    }
                    TransformOp::Chance { .. } => {
                        ensure!(side.is_empty(), "Chance does not take side inputs");
                        ensure!(
                            matches!(main_type, NodeType::Notes | NodeType::Rhythm),
                            "Chance requires Notes or Rhythm"
                        );
                        (main_type, main_period)
                    }
                    TransformOp::Every { interval } => {
                        ensure!(
                            side.len() == 1,
                            "Every requires exactly one alternative side input"
                        );
                        let (kb, pb) =
                            self.signature_in(side[0], scope, depth + 1, visiting, memo)?;
                        ensure!(
                            main_type == kb,
                            "Every requires main and alternative inputs of the same type"
                        );
                        let base_span = main_period
                            .checked_mul(u64::from((*interval).max(1)))
                            .context("Every period overflow")?;
                        (main_type, lcm(base_span, pb)?)
                    }
                    TransformOp::Concat => {
                        ensure!(
                            side.len() < MAX_COMBINE_INPUTS,
                            "Concat accepts at most {MAX_COMBINE_INPUTS} inputs in total"
                        );
                        let mut total = main_period;
                        for &s in side {
                            let (k, p) = self.signature_in(s, scope, depth + 1, visiting, memo)?;
                            ensure!(k == main_type, "Concat inputs must share the same type");
                            total = total.checked_add(p).context("Concat period overflow")?;
                        }
                        (main_type, total)
                    }
                    TransformOp::Stack => {
                        ensure!(
                            side.len() < MAX_COMBINE_INPUTS,
                            "Stack accepts at most {MAX_COMBINE_INPUTS} inputs in total"
                        );
                        ensure!(
                            matches!(main_type, NodeType::Notes | NodeType::Rhythm),
                            "Stack requires Notes or Rhythm inputs"
                        );
                        let mut period = main_period;
                        for &s in side {
                            let (k, p) = self.signature_in(s, scope, depth + 1, visiting, memo)?;
                            ensure!(k == main_type, "Stack inputs must share the same type");
                            period = lcm(period, p)?;
                        }
                        (main_type, period)
                    }
                }
            }
        };
        visiting.remove(&id);
        ensure!(result.1 > 0, "Node periods must be positive");
        memo.insert((id, depth), result);
        Ok(result)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == VERSION,
            "Unsupported authoring project version {}; expected {VERSION}",
            self.version
        );
        valid_name(&self.title)?;
        crate::domain::Bpm::new(self.bpm)?;
        self.time_signature
            .validate()
            .context("Invalid song time signature")?;
        valid_key(self.root_midi, &self.scale)?;
        ensure!(
            (1..=MAX_BARS).contains(&self.bars),
            "Arrangement must have 1..={MAX_BARS} bars"
        );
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

        // Node IDs are unique; named nodes have valid unique names while unnamed nodes carry `None`.
        {
            let mut ids = HashSet::with_capacity(self.nodes.len());
            let mut names = HashSet::new();
            for node in &self.nodes {
                ensure!(node.id > 0, "Node ID must be nonzero");
                ensure!(ids.insert(node.id), "Duplicate node ID {}", node.id);
                if let Some(name) = &node.name {
                    valid_name(name)?;
                    ensure!(names.insert(name.as_str()), "Duplicate node name {name}");
                }
            }
        }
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

        // Validate every Node body and static signature (DAG acyclicity, depth, types, periods).
        let max_value_period = (MAX_BARS * MAX_STEPS_PER_BAR) as u32;
        for node in &self.nodes {
            match &node.body {
                NodeBody::Notes {
                    length_steps,
                    events,
                } => {
                    ensure!(
                        (1..=(MAX_LITERAL_STEPS as u32)).contains(length_steps),
                        "Notes must have 1..={MAX_LITERAL_STEPS} steps"
                    );
                    for ev in events {
                        ensure!(
                            ev.step < *length_steps,
                            "Note event step {} exceeds node length {length_steps}",
                            ev.step
                        );
                        music::validate_note_event(ev)?;
                    }
                }
                NodeBody::Rhythm { steps } => ensure!(
                    !steps.is_empty() && steps.len() <= MAX_LITERAL_STEPS,
                    "Rhythm must have 1..={MAX_LITERAL_STEPS} steps"
                ),
                NodeBody::Values {
                    unit,
                    period,
                    mode,
                    points,
                } => {
                    ensure!(
                        (1..=max_value_period).contains(period),
                        "Value period must be 1..={max_value_period}"
                    );
                    ensure!(
                        !points.is_empty() && points.len() <= *period as usize,
                        "Values require bounded nonempty points"
                    );
                    ensure!(
                        *mode == ValueMode::Hold || *unit == ValueUnit::Normalized,
                        "Degree values are held; normalized values may Hold or Ramp"
                    );
                    let mut previous = None;
                    for point in points {
                        ensure!(
                            point.step < *period && previous.is_none_or(|v| point.step > v),
                            "Value points must be sorted, unique and inside their period"
                        );
                        valid_value(*unit, point.value)?;
                        previous = Some(point.step);
                    }
                }
                NodeBody::SeededValues {
                    unit,
                    period,
                    min,
                    max,
                    ..
                } => {
                    ensure!(
                        (1..=max_value_period).contains(period),
                        "Seed period must be 1..={max_value_period}"
                    );
                    valid_value(*unit, *min)?;
                    valid_value(*unit, *max)?;
                    ensure!(min <= max, "Seeded minimum exceeds maximum");
                }
                NodeBody::Euclidean { pulses, steps, .. } => {
                    ensure!(
                        (1..=(MAX_LITERAL_STEPS as u16)).contains(steps) && pulses <= steps,
                        "Euclidean requires 0 <= pulses <= steps <= {MAX_LITERAL_STEPS}"
                    );
                }
                NodeBody::Apply {
                    op, bypassed, side, ..
                } => {
                    ensure!(
                        !*bypassed || op.can_bypass(),
                        "Transform '{}' cannot be bypassed",
                        op.label()
                    );
                    validate_transform_op(op, side.len())?;
                }
                NodeBody::Variation { base, changes } => {
                    let base_period = self.node_period(*base).with_context(|| {
                        format!("Variation '{}' base node is invalid", node.display_name())
                    })?;
                    let mut seen_steps = HashSet::with_capacity(changes.len());
                    for change in changes {
                        ensure!(
                            u64::from(change.step) < base_period && seen_steps.insert(change.step),
                            "Variation step changes must have unique steps inside base period {base_period}"
                        );
                        for ev in &change.events {
                            music::validate_note_event(ev)?;
                        }
                    }
                }
            }
            self.node_type(node.id)
                .with_context(|| format!("Node '{}'", node.display_name()))?;
        }

        // Validate Voice Rack sample paths (full Sound Rack topology validated below).
        for rack in &self.racks {
            if let Some(voice) = &rack.voice {
                for (_, zone, _, smp) in voice.sampler_modules() {
                    if let Some(path) = &smp.path {
                        ensure!(
                            !std::path::Path::new(path).is_absolute(),
                            "Rack {} zone {} sample path must be project-relative or a catalog label, not absolute ({path})",
                            rack.name,
                            zone.name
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
                    ensure!(
                        !matches!(binding.target, ParamAddress::Macro { .. }),
                        "Macro {} cannot bind to another Macro",
                        mac.index + 1
                    );
                    self.validate_address(binding.target)
                        .with_context(|| format!("Macro {} binding", mac.index + 1))?;
                }
            }
        }

        // Validate sidechain ducks.
        for duck in &self.ducks {
            ensure!(
                self.lane(duck.source_lane).is_some(),
                "Duck source lane {} is missing",
                duck.source_lane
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
        if let Some(key) = &conductor.key {
            valid_key(key.root_midi, &key.scale)
                .with_context(|| format!("Conductor key of {owner}"))?;
        }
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
            crate::domain::Bpm::new(tempo).with_context(|| format!("Invalid tempo of {owner}"))?;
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

    fn validate_pinned_values(&self, values: &[(ParamAddress, f32)], owner: &str) -> Result<()> {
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
        let max_steps = (MAX_BARS * MAX_STEPS_PER_BAR) as u32;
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

fn validate_transform_op(op: &TransformOp, side_len: usize) -> Result<()> {
    match op {
        TransformOp::Transpose { semitones } => ensure!(
            TRANSPOSE_SEMITONES.contains(semitones),
            "Transpose must be within {}..={} semitones",
            *TRANSPOSE_SEMITONES.start(),
            *TRANSPOSE_SEMITONES.end()
        ),
        TransformOp::Velocity { scale } => ensure!(
            scale.is_finite() && VELOCITY_SCALE.contains(scale),
            "Velocity scale must be finite and within {}..={}",
            *VELOCITY_SCALE.start(),
            *VELOCITY_SCALE.end()
        ),
        TransformOp::Control { target } => {
            crate::params::validate_entity_name(target, MAX_NAME_LEN, "Control target")?;
        }
        TransformOp::NotesFromValues {
            degree_offset,
            velocity,
            gate,
        } => {
            ensure!(
                DEGREE_OFFSET.contains(degree_offset),
                "Degree offset must be within {}..={}",
                *DEGREE_OFFSET.start(),
                *DEGREE_OFFSET.end()
            );
            crate::domain::Velocity::new(*velocity)
                .context("Notes from values velocity invalid")?;
            crate::domain::NoteGate::new(*gate).context("Notes from values gate invalid")?;
        }
        TransformOp::TimeScale { num, den } => ensure!(
            TIME_SCALE_FACTOR.contains(num) && TIME_SCALE_FACTOR.contains(den),
            "Time scale ratio num/den must be {}..={}",
            *TIME_SCALE_FACTOR.start(),
            *TIME_SCALE_FACTOR.end()
        ),
        TransformOp::Swing { amount } => ensure!(
            amount.is_finite() && SWING_AMOUNT.contains(amount),
            "Swing amount must be finite and within {}..={}",
            *SWING_AMOUNT.start(),
            *SWING_AMOUNT.end()
        ),
        TransformOp::Ratchet { count } => ensure!(
            RATCHET_COUNT.contains(count),
            "Ratchet count must be {}..={}",
            *RATCHET_COUNT.start(),
            *RATCHET_COUNT.end()
        ),
        TransformOp::Shift { steps } => ensure!(
            SHIFT_STEPS.contains(steps),
            "Shift steps must be within {}..={}",
            *SHIFT_STEPS.start(),
            *SHIFT_STEPS.end()
        ),
        TransformOp::Chance { probability, .. } => ensure!(
            probability.is_finite() && CHANCE_PROBABILITY.contains(probability),
            "Chance probability must be finite and within {}..={}",
            *CHANCE_PROBABILITY.start(),
            *CHANCE_PROBABILITY.end()
        ),
        TransformOp::Every { interval } => ensure!(
            EVERY_INTERVAL.contains(interval),
            "Every interval must be {}..={}",
            *EVERY_INTERVAL.start(),
            *EVERY_INTERVAL.end()
        ),
        TransformOp::Arp { rate, .. } => ensure!(
            ARP_RATE.contains(rate),
            "Arp rate must be {}..={} notes per step",
            *ARP_RATE.start(),
            *ARP_RATE.end()
        ),
        TransformOp::RangeFold {
            low_midi,
            high_midi,
        } => ensure!(
            *low_midi <= *high_midi && *high_midi <= 127 && (*high_midi - *low_midi) >= 11,
            "Range fold requires at least one octave within 0..=127"
        ),
        TransformOp::Concat | TransformOp::Stack => ensure!(
            side_len < MAX_COMBINE_INPUTS,
            "{} accepts at most {MAX_COMBINE_INPUTS} inputs in total",
            op.label()
        ),
        TransformOp::Follow | TransformOp::Mask | TransformOp::Shape | TransformOp::Reverse => {}
    }
    Ok(())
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
    crate::params::validate_entity_name(name, MAX_NAME_LEN, "Entity")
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

fn valid_value(unit: ValueUnit, value: f32) -> Result<()> {
    ensure!(value.is_finite(), "Value must be finite");
    match unit {
        ValueUnit::Degrees => {
            let lo = f32::from(*DEGREE_OFFSET.start());
            let hi = f32::from(*DEGREE_OFFSET.end());
            ensure!(
                value.fract() == 0.0 && (lo..=hi).contains(&value),
                "Degree values must be integral and within {lo}..={hi}"
            );
        }
        ValueUnit::Normalized => ensure!(
            (0.0..=1.0).contains(&value),
            "Normalized values must be within 0..=1"
        ),
    };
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
            music::validate_note_event(ev)?;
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

fn lcm(a: u64, b: u64) -> Result<u64> {
    ensure!(a > 0 && b > 0, "Node periods must be positive");
    let (mut x, mut y) = (a, b);
    while y != 0 {
        let r = x % y;
        x = y;
        y = r;
    }
    (a / x)
        .checked_mul(b)
        .context("Combined node period exceeds clock range")
}

/// A key is a MIDI root and a scale of 1 to 12 strictly ascending offsets starting at 0.
fn valid_key(root_midi: u8, scale: &[i8]) -> Result<()> {
    ensure!(
        root_midi <= 127
            && !scale.is_empty()
            && scale.len() <= 12
            && scale[0] == 0
            && scale.iter().all(|v| (0..=11).contains(v))
            && scale.windows(2).all(|v| v[0] < v[1]),
        "Invalid musical key/scale"
    );
    Ok(())
}
