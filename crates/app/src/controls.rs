//! Sound Rack, effect, lane, and placement control descriptors and edits.
use super::*;
use cadence_core::params::{resolve_control_for_rack, ControlResolveError};
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub enum ControlTarget {
    Param(ParamRef),
    Mute(RackRef),
    Solo(RackRef),
    Effect(Id),
    EffectRack(Id),
    EffectSlot(Id),
    Bypass(Id),
    FilterEnvSource(Id),
    Rack(RackRef),
    Node(Id),
    Lane(Id),
    LaneMute(Id),
    LaneSolo(Id),
    Macro(u8),
    ModulationLink {
        id: Id,
        node: Id,
    },
    /// A per-note `TransformOp::Control` chain stage targeting a Voice Rack.
    ControlStage {
        stage: Id,
        curve: Id,
    },
    MacroBinding {
        index: u8,
        binding: usize,
    },
    Placement(Id),
    PlacementScope(Id),
    SectionLength(Id),
    SectionRepeat {
        instance: Id,
        section: Id,
    },
    SectionKey(Id),
    SectionTimeSignature(Id),
    PlacementContext(Id),
    PlacementStart(Id),
    PlacementLength(Id),
    PlacementPhase(Id),
    PlacementOffset(Id),
    SectionValue {
        section: Id,
        address: ParamRef,
    },
    InstanceValue {
        instance: Id,
        address: ParamRef,
    },
    /// The song harmony a lane or placement follows.
    SongHarmony(Id),
    /// One node in a placement or lane's chain, and its immediate wrap site.
    Chain {
        node: Id,
        site: crate::ChainSite,
    },
    RackOutput(Id),
    Duck(Id),
    DuckDepth(Id),
    DuckRecovery(Id),
    SamplerSource {
        rack: Id,
        zone: u16,
        module: u16,
    },
    Zone {
        rack: Id,
        field: ZoneControl,
    },
    Text,
}

#[derive(Clone, Debug)]
pub struct Control {
    pub group: &'static str,
    pub label: String,
    pub display: String,
    pub normalized: Option<f32>,
    pub target: ControlTarget,
    pub controlled: bool,
}

impl App {
    pub fn rack_name(&self, rack: RackRef) -> &str {
        self.doc.project().rack_name(rack).unwrap_or("Missing")
    }

    /// Sound Racks in canonical console order: `Voice → Bus → Return → Master`.
    pub fn all_racks(&self) -> Vec<RackRef> {
        let racks = &self.doc.project().racks;
        let mut out = Vec::with_capacity(racks.len() + 1);
        for role in [RackRole::Voice, RackRole::Bus, RackRole::Return] {
            out.extend(
                racks
                    .iter()
                    .filter(|r| r.role == role)
                    .map(|r| RackRef::Rack(r.id)),
            );
        }
        out.push(RackRef::Master);
        out
    }

    /// Single point of truth for all active/linked send targets on `rack_id` in canonical order:
    /// explicit `rack.out.sends` first (`Some(amount)`), followed by synthetic Macro-bound and
    /// Modulation-only sends targeting existing Return Racks (`None` → implicit `0%` base).
    pub(crate) fn rack_send_targets(&self, rack_id: Id) -> Vec<(Id, Option<f32>)> {
        let Some(r) = self.rack(rack_id) else {
            return Vec::new();
        };
        if !r.role.can_send() {
            return Vec::new();
        }
        let rack_ref = RackRef::Rack(rack_id);
        let project = self.doc.project();
        let mut out: Vec<(Id, Option<f32>)> = r
            .out
            .sends
            .iter()
            .map(|s| (s.target, Some(s.amount)))
            .collect();
        for mac in &project.macros {
            for binding in &mac.bindings {
                if let ParamRef::Send { rack, target } = binding.target {
                    if rack == rack_ref
                        && !out.iter().any(|&(t, _)| t == target)
                        && self
                            .rack(target)
                            .is_some_and(|dst| dst.role == RackRole::Return)
                    {
                        out.push((target, None));
                    }
                }
            }
        }
        for m in &project.modulations {
            if let ParamRef::Send { rack, target } = m.target {
                if rack == rack_ref
                    && !out.iter().any(|&(t, _)| t == target)
                    && self
                        .rack(target)
                        .is_some_and(|dst| dst.role == RackRole::Return)
                {
                    out.push((target, None));
                }
            }
        }
        out
    }

    /// Available interactive vertical strip rows for `rack` in top-to-bottom visual order:
    /// `Chain FX → Sends → Output → Ducks → Fader → Pan` (with `MixerSlot::Fader` as default).
    pub fn mixer_slots_for(&self, rack: RackRef) -> Vec<MixerSlot> {
        let mut slots = Vec::new();
        let chain_len = self.rack_chain(rack).len();
        for i in 0..chain_len {
            slots.push(MixerSlot::Insert(i));
        }
        if let RackRef::Rack(id) = rack {
            if let Some(r) = self.rack(id) {
                for i in 0..self.rack_send_targets(id).len() {
                    slots.push(MixerSlot::Send(i));
                }
                if r.role.can_route_to_bus() {
                    slots.push(MixerSlot::Output);
                }
            }
        }
        let duck_count = self
            .doc
            .project()
            .ducks
            .iter()
            .filter(|d| d.target == rack)
            .count();
        for i in 0..duck_count {
            slots.push(MixerSlot::Duck(i));
        }
        slots.push(MixerSlot::Fader);
        slots.push(MixerSlot::Pan);
        slots
    }

    /// Clamp `self.view_state.mixer_slot` cleanly to `self.selected_rack`'s available rows.
    pub(crate) fn clamp_mixer_slot(&mut self) {
        let slots = self.mixer_slots_for(self.selected_rack);
        if slots.contains(&self.view_state.mixer_slot) {
            return;
        }
        self.view_state.mixer_slot = match self.view_state.mixer_slot {
            MixerSlot::Insert(_) => slots
                .iter()
                .rev()
                .copied()
                .find(|s| matches!(s, MixerSlot::Insert(_)))
                .unwrap_or(MixerSlot::Fader),
            MixerSlot::Send(_) => slots
                .iter()
                .rev()
                .copied()
                .find(|s| matches!(s, MixerSlot::Send(_)))
                .unwrap_or(MixerSlot::Fader),
            MixerSlot::Duck(_) => slots
                .iter()
                .rev()
                .copied()
                .find(|s| matches!(s, MixerSlot::Duck(_)))
                .unwrap_or(MixerSlot::Fader),
            _ => MixerSlot::Fader,
        };
    }

    /// Human-readable status readout for the currently focused Mixer strip row.
    pub(crate) fn mixer_slot_status(&self) -> String {
        let rack_ref = self.selected_rack;
        let name = self.rack_name(rack_ref);
        match self.view_state.mixer_slot {
            MixerSlot::Fader => {
                let db = self.out_strip(rack_ref).map_or_else(
                    || "0.0 dB".into(),
                    |s| cadence_core::dsp::format_gain_db(s.gain),
                );
                format!("{name} · Fader {db}")
            }
            MixerSlot::Pan => {
                let pan = self
                    .out_strip(rack_ref)
                    .map_or_else(|| "C".into(), |s| cadence_core::params::format_pan(s.pan));
                format!("{name} · Pan {pan}")
            }
            MixerSlot::Insert(idx) => {
                if let Some(dev) = self.rack_chain(rack_ref).get(idx) {
                    format!(
                        "{name} · FX {}: {}{}",
                        idx + 1,
                        dev.name,
                        if dev.bypassed { " (bypassed)" } else { "" }
                    )
                } else {
                    format!("{name} · FX {}", idx + 1)
                }
            }
            MixerSlot::Send(idx) => {
                if let RackRef::Rack(id) = rack_ref {
                    if let Some((target, explicit)) = self.rack_send_targets(id).get(idx).copied() {
                        let dst = self.rack_name(RackRef::Rack(target));
                        let amt = explicit.unwrap_or(0.0);
                        let suffix = if explicit.is_none() { " (auto)" } else { "" };
                        return format!("{name} · Send → {dst} {:.0}%{suffix}", amt * 100.0);
                    }
                }
                format!("{name} · Send {}", idx + 1)
            }
            MixerSlot::Output => {
                let dst: String = match rack_ref {
                    RackRef::Master => "DAC / WAV".into(),
                    RackRef::Rack(id) => self
                        .rack(id)
                        .map_or_else(|| "Master".into(), |r| self.rack_name(r.out.output).into()),
                };
                format!("{name} · Output → {dst}")
            }
            MixerSlot::Duck(idx) => {
                if let Some(duck) = self
                    .doc
                    .project()
                    .ducks
                    .iter()
                    .filter(|d| d.target == rack_ref)
                    .nth(idx)
                {
                    format!(
                        "{name} · Duck {} {:.0}% / {:.0}ms",
                        duck.name,
                        duck.depth * 100.0,
                        duck.recovery_ms
                    )
                } else {
                    format!("{name} · Duck {}", idx + 1)
                }
            }
        }
    }

    pub(crate) fn rack_chain(&self, rack: RackRef) -> &[EffectDevice] {
        self.doc.project().rack_chain(rack).unwrap_or(&[])
    }

    /// Return the Effect device ID at `slot` inside `rack`'s post-fader FX chain, if present.
    pub fn rack_effect_id(&self, rack: RackRef, slot: usize) -> Option<Id> {
        self.rack_chain(rack).get(slot).map(|d| d.id)
    }

    pub(crate) fn mixer_focused_insert(&self, idx: usize) -> Option<Id> {
        self.rack_chain(self.selected_rack).get(idx).map(|d| d.id)
    }

    pub(crate) fn mixer_focused_send(&self, idx: usize) -> Option<(Id, Id)> {
        let RackRef::Rack(rack_id) = self.selected_rack else {
            return None;
        };
        let (target, _) = self.rack_send_targets(rack_id).get(idx).copied()?;
        Some((rack_id, target))
    }

    pub(crate) fn mixer_focused_duck(&self, idx: usize) -> Option<Id> {
        self.doc
            .project()
            .ducks
            .iter()
            .filter(|d| d.target == self.selected_rack)
            .nth(idx)
            .map(|d| d.id)
    }

    /// All project nodes eligible as a Filter rhythmic envelope trigger source,
    /// matching `Project::validate()` and `Action::SetFilterEnvSource` (all non-Degree nodes).
    pub(crate) fn filter_env_node_candidates(&self) -> Vec<Id> {
        let project = self.doc.project();
        let counts = project.pointer_counts();
        project
            .nodes
            .iter()
            .filter(|n| n.is_named() || counts.get(&n.id).copied().unwrap_or(0) >= 2)
            .filter(|node| {
                project
                    .node_type(node.id)
                    .is_ok_and(|nt| !matches!(nt, NodeType::Values(ValueUnit::Degrees)))
            })
            .map(|node| node.id)
            .collect()
    }

    pub(crate) fn set_filter_env_source(
        &mut self,
        device: Id,
        next: Option<Id>,
    ) -> Result<Outcome> {
        self.apply(Action::SetFilterEnvSource { device, node: next })
    }

    pub fn effect(&self, id: Id) -> Option<(RackRef, &EffectDevice)> {
        self.doc.project().device(id)
    }

    pub(super) fn out_strip(&self, rack: RackRef) -> Option<&cadence_core::mixer::OutStrip> {
        self.doc.project().rack_out(rack)
    }
    pub(super) fn effect_edit(
        &self,
        id: Id,
        edit: impl FnOnce(&mut EffectDevice) -> Result<()>,
    ) -> Result<Edit> {
        let (_, prev) = self.effect(id).context("Effect missing")?;
        let mut next = prev.clone();
        edit(&mut next)?;
        Ok(Edit::UpdateEffect {
            device: id,
            name: (next.name != prev.name).then_some(next.name),
            bypassed: (next.bypassed != prev.bypassed).then_some(next.bypassed),
            kind: (next.kind != prev.kind).then_some(next.kind),
        })
    }

    /// Resolve the representative `(outer_site, root_node)` chain for a `Detail::Lane(lane_id)`.
    pub(crate) fn lane_representative_chain(&self, lane_id: Id) -> Option<(ChainSite, Id)> {
        if let Some(pid) = self
            .selected_placement
            .filter(|&pid| self.placement(pid).is_some_and(|(l, _)| l.id == lane_id))
        {
            if let Some((_, pl)) = self.placement(pid) {
                return Some((ChainSite::Placement(pid), pl.node));
            }
        }
        let lane = self.lane(lane_id)?;
        if let Some(entry) = lane.launch.first() {
            return Some((
                ChainSite::Launch {
                    lane: lane_id,
                    slot: 0,
                },
                entry.node,
            ));
        }
        if let Some(pl) = lane.placements.first() {
            return Some((ChainSite::Placement(pl.id), pl.node));
        }
        for item in self.doc.project().sheet_items() {
            if item.lane() == lane_id {
                if let Some(pl) = item.as_play() {
                    return Some((ChainSite::Placement(pl.id), pl.node));
                }
            }
        }
        None
    }

    /// Outer chain site for the currently focused object deck (`Detail::Placement` or `Detail::Lane`).
    pub(crate) fn outer_chain_site_for_detail(&self) -> Option<ChainSite> {
        match self.detail {
            Detail::Placement(id) => self.placement(id).map(|_| ChainSite::Placement(id)),
            Detail::Lane(id) => self.lane_representative_chain(id).map(|(site, _)| site),
            _ => None,
        }
    }
}

/// Walk reachable `TransformOp::Control` stages in main-before-side DFS order from `roots`.
/// When `include_bypassed` is `false`, bypassed bypassable stages are skipped cleanly while
/// traversing into their `main` input (matching compiler evaluation semantics).
pub(crate) fn walk_chain_control_stages(
    project: &Project,
    roots: impl IntoIterator<Item = Id>,
    include_bypassed: bool,
    mut on_control: impl FnMut(Id, &str, Id, bool),
) {
    let mut pending: Vec<Id> = roots.into_iter().collect();
    pending.reverse();
    let mut seen = HashSet::new();
    while let Some(node_id) = pending.pop() {
        if !seen.insert(node_id) {
            continue;
        }
        let Some(node) = project.node(node_id) else {
            continue;
        };
        match &node.body {
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                if *bypassed && op.can_bypass() && !include_bypassed {
                    pending.push(*main);
                    continue;
                }
                if let TransformOp::Control { target } = op {
                    if let Some(&curve) = side.first() {
                        on_control(node.id, target.as_str(), curve, *bypassed);
                    }
                }
                if matches!(
                    op,
                    TransformOp::Every { .. } | TransformOp::Concat | TransformOp::Stack
                ) {
                    // Push side before main so LIFO pop visits main before side branches.
                    for &s in side.iter().rev() {
                        pending.push(s);
                    }
                }
                pending.push(*main);
            }
            NodeBody::Variation { base, .. } => pending.push(*base),
            _ => {}
        }
    }
}

/// Descendant `TransformOp::Control` stage reachable from lanes naming a Voice Rack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RackControlStage {
    pub stage_id: Id,
    pub target_name: String,
    pub curve_id: Id,
    pub bypassed: bool,
    /// Ordered unique lane names that route through this control stage.
    pub lane_names: Vec<String>,
}

impl App {
    /// Collect all `TransformOp::Control` stages reachable from lanes naming `rack_id`,
    /// recording lane provenance so duplicate `Control · <target>` rows can be disambiguated.
    pub(crate) fn rack_control_stages(&self, rack_id: Id) -> Vec<RackControlStage> {
        let project = self.doc.project();
        let mut by_stage: std::collections::BTreeMap<Id, RackControlStage> =
            std::collections::BTreeMap::new();
        for lane in project.lanes.iter().filter(|l| l.rack == rack_id) {
            let roots = lane
                .placements
                .iter()
                .map(|p| p.node)
                .chain(lane.launch.iter().map(|l| l.node))
                .chain(
                    project
                        .sheet_items()
                        .filter(|item| item.lane() == lane.id)
                        .filter_map(|item| item.as_play().map(|p| p.node)),
                );
            walk_chain_control_stages(
                project,
                roots,
                true,
                |stage_id, target, curve_id, bypassed| {
                    let entry = by_stage
                        .entry(stage_id)
                        .or_insert_with(|| RackControlStage {
                            stage_id,
                            target_name: target.to_string(),
                            curve_id,
                            bypassed,
                            lane_names: Vec::new(),
                        });
                    if !entry.lane_names.contains(&lane.name) {
                        entry.lane_names.push(lane.name.clone());
                    }
                },
            );
        }
        by_stage.into_values().collect()
    }

    fn push_chain_controls(
        &self,
        result: &mut Vec<Control>,
        root_node: Id,
        outer_site: ChainSite,
        rack_id: Id,
    ) {
        let project = self.doc.project();
        let counts = project.pointer_counts();
        let patch = self.voice_patch(rack_id);
        let chain = project.chain(root_node);
        let mut resolved_targets: Vec<InstrumentParam> = Vec::new();
        for (index, &stage_id) in chain.iter().enumerate() {
            let Some(link) = project.node(stage_id) else {
                continue;
            };
            let pointers = counts.get(&stage_id).copied().unwrap_or(0);
            let mut display = match &link.body {
                NodeBody::Apply {
                    op: TransformOp::Control { target },
                    side,
                    ..
                } => {
                    let curve = side
                        .first()
                        .and_then(|&cid| project.node(cid))
                        .map(Node::display_name);
                    match (link.name.is_some(), curve) {
                        (true, Some(curve)) => format!("Control {target} ← {curve}"),
                        (false, Some(curve)) => format!("← {curve}"),
                        _ => link.body.summary(),
                    }
                }
                NodeBody::Apply {
                    op: TransformOp::Every { interval },
                    side,
                    ..
                } => {
                    let alt = side
                        .first()
                        .and_then(|&aid| project.node(aid))
                        .map(Node::display_name);
                    match (link.name.is_some(), alt) {
                        (true, Some(alt)) => format!("Every {interval} · alt {alt}"),
                        (false, Some(alt)) => format!("alt {alt}"),
                        _ => link.body.summary(),
                    }
                }
                _ => link.body.summary(),
            };
            if link.body.is_bypassed() {
                display.push_str(" · bypassed");
            }
            if pointers >= 2 {
                display.push_str(&format!(" · {pointers} pointers"));
            }
            if let NodeBody::Apply {
                op: TransformOp::Control { target },
                bypassed: false,
                ..
            } = &link.body
            {
                if let Some(patch) = patch {
                    match resolve_control_for_rack(target, patch) {
                        Ok(param) => {
                            if resolved_targets.contains(&param) {
                                display.push_str(" · ⚠ duplicate");
                            } else {
                                resolved_targets.push(param);
                                if resolved_targets.len() > cadence_core::material::MAX_LINKS {
                                    display.push_str(" · ⚠ limit");
                                }
                            }
                        }
                        Err(ControlResolveError::NotFound) => {
                            display.push_str(" · ⚠ unresolved");
                        }
                        Err(ControlResolveError::Ambiguous(_)) => {
                            display.push_str(" · ⚠ ambiguous");
                        }
                    }
                }
            }
            let site = chain
                .get(index + 1)
                .map_or(outer_site, |&reader| ChainSite::Node(reader));
            let controlled = link.body.primary_node_param().is_some_and(|param| {
                self.param_is_controlled(ParamRef::Node {
                    node: stage_id,
                    param,
                })
            });
            let normalized = link.body.primary_node_param().and_then(|param| {
                self.read_param_normalized(ParamRef::Node {
                    node: stage_id,
                    param,
                })
            });
            result.push(Control {
                group: "CHAIN",
                label: link.display_name(),
                display,
                normalized,
                target: ControlTarget::Chain {
                    node: stage_id,
                    site,
                },
                controlled,
            });
        }
    }

    /// Push all parameter, bypass, modulation link, macro binding, and routing descriptors for
    /// stereo insert effect `id` (shared by standalone `Detail::Effect` and inline Sound Rack FX).
    pub(crate) fn push_effect_controls(&self, id: Id, result: &mut Vec<Control>) {
        let text = |group: &'static str, label: &str, display: String, target| Control {
            group,
            label: label.into(),
            display,
            normalized: None,
            target,
            controlled: false,
        };
        let Some((owner, device)) = self.effect(id) else {
            return;
        };
        let is_filter = matches!(device.kind, cadence_core::mixer::EffectKind::Filter(_));
        let custom_node_id = match device.kind {
            cadence_core::mixer::EffectKind::Filter(p) => p.env_node_id,
            _ => None,
        };
        for p in device.parameter_descriptors_with(&self.assets.filter_grooves) {
            let is_env_param = matches!(
                p.param,
                EffectParam::EnvPattern | EffectParam::EnvAmount | EffectParam::EnvDecay
            );
            if is_filter && p.param == EffectParam::EnvPattern {
                let src_display = match custom_node_id {
                    Some(nid) => self.node(nid).map_or_else(
                        || format!("Node #{nid}"),
                        |node| format!("Node: {}", node.display_name()),
                    ),
                    None => "Groove Bank".into(),
                };
                result.push(text(
                    "ENVELOPE",
                    "Source",
                    src_display,
                    ControlTarget::FilterEnvSource(id),
                ));
            }
            let group = if is_env_param {
                "ENVELOPE"
            } else if is_filter {
                "FILTER"
            } else {
                "EFFECT"
            };
            let label = p.param.label();
            let formatted = self.format_effect_param_native(p.param, p.native_value);
            let display = if p.param == EffectParam::EnvPattern && custom_node_id.is_some() {
                format!("{formatted} (bank)")
            } else {
                formatted
            };
            let addr = ParamRef::Effect {
                device: id,
                param: p.param,
            };
            result.push(Control {
                group,
                label: label.into(),
                display,
                normalized: Some(p.normalized),
                target: ControlTarget::Param(addr),
                controlled: self.param_is_controlled(addr),
            });
        }
        result.push(text(
            "STATE",
            "Bypass",
            if device.bypassed {
                "Bypassed"
            } else {
                "Active"
            }
            .into(),
            ControlTarget::Bypass(id),
        ));
        for modulation in self
            .doc
            .project()
            .modulations
            .iter()
            .filter(|m| matches!(m.target, ParamRef::Effect { device, .. } if device == id))
        {
            let param_label = match modulation.target {
                ParamRef::Effect { param, .. } => param.label(),
                _ => modulation.name.as_str(),
            };
            result.push(text(
                "LINKS",
                &format!("Mod · {} · {param_label}", modulation.name),
                self.node(modulation.node)
                    .map_or_else(|| "Missing".into(), Node::display_name),
                ControlTarget::ModulationLink {
                    id: modulation.id,
                    node: modulation.node,
                },
            ));
        }
        let mut fx_macros: Vec<&cadence_core::macros::MacroControl> =
            self.doc.project().macros.iter().collect();
        fx_macros.sort_by_key(|m| m.index);
        for mac in fx_macros {
            for (b_idx, binding) in mac.bindings.iter().enumerate() {
                if let ParamRef::Effect { device, param } = binding.target {
                    if device == id {
                        result.push(self.macro_binding_link_control(
                            mac,
                            b_idx,
                            binding,
                            param.label(),
                        ));
                    }
                }
            }
        }
        let owner_chain = self.rack_chain(owner);
        let slot = owner_chain.iter().position(|d| d.id == id).unwrap_or(0);
        result.push(text(
            "ROUTING",
            "Rack",
            self.rack_name(owner).into(),
            ControlTarget::EffectRack(id),
        ));
        result.push(text(
            "ROUTING",
            "Slot",
            format!("{}/{}", slot + 1, owner_chain.len().max(1)),
            ControlTarget::EffectSlot(id),
        ));
    }

    /// Push all parameter and outgoing modulation link depth descriptors for rack-level
    /// modulator `mod_id` on `rack_ref`.
    pub(crate) fn push_rack_modulator_controls(
        &self,
        rack_ref: RackRef,
        mod_id: u16,
        result: &mut Vec<Control>,
    ) {
        let Some(rack_obj) = self.rack_ref(rack_ref) else {
            return;
        };
        let Some(m) = rack_obj.modulator(mod_id) else {
            return;
        };
        let group = m.kind.tag().short_badge();
        for &param in m.kind.params() {
            let Some(norm) = m.kind.read_normalized(param) else {
                continue;
            };
            let addr = ParamRef::RackMod {
                rack: rack_ref,
                modulator: mod_id,
                param,
            };
            result.push(Control {
                group,
                label: param.label().into(),
                display: param.format_normalized(norm, 0),
                normalized: Some(norm),
                target: ControlTarget::Param(addr),
                controlled: self.param_is_controlled(addr),
            });
        }
        for link in rack_obj.mod_links.iter().filter(|l| l.from_mod == mod_id) {
            let addr = ParamRef::RackModLink {
                rack: rack_ref,
                link: link.id,
            };
            result.push(Control {
                group: "LINKS",
                label: crate::links_ui::format_rack_mod_target(
                    self.project(),
                    rack_ref,
                    link.target,
                ),
                display: format!("{:+.0}%", link.amount * 100.0),
                normalized: Some(cadence_core::mixer::RackModLink::normalize_amount(
                    link.amount,
                )),
                target: ControlTarget::Param(addr),
                controlled: self.param_is_controlled(addr),
            });
        }
    }

    pub fn control_descriptors(&self) -> Vec<Control> {
        self.control_descriptors_for(self.detail)
    }

    /// The controls an object deck shows for its target.
    pub fn control_descriptors_for(&self, detail: Detail) -> Vec<Control> {
        let text = |group: &'static str, label: &str, display: String, target| Control {
            group,
            label: label.into(),
            display,
            normalized: None,
            target,
            controlled: false,
        };
        let mut result = Vec::new();
        match detail {
            Detail::Rack(rack_ref) => {
                match self.rack_chain_focus(rack_ref) {
                    RackChainFocus::Effect(dev_id) => {
                        self.push_effect_controls(dev_id, &mut result);
                        return result;
                    }
                    RackChainFocus::Modulator(mod_id) => {
                        self.push_rack_modulator_controls(rack_ref, mod_id, &mut result);
                        return result;
                    }
                    RackChainFocus::Overview | RackChainFocus::Out => {}
                }
                if let Some(rack_obj) = self.rack_ref(rack_ref) {
                    if let (RackRef::Rack(id), Some(patch)) = (rack_ref, rack_obj.voice_patch()) {
                        let rack_ui = self.rack_ui_for(id);
                        let zone_idx = patch.clamp_zone_index(rack_ui.zone_cursor);
                        let push_param =
                            |result: &mut Vec<Control>,
                             group: &'static str,
                             label: String,
                             target: InstrumentParam| {
                                let addr = ParamRef::from_voice(id, target);
                                let frames = match target {
                                    InstrumentParam::Module { zone, module, .. } => {
                                        self.module_sample_frames(id, zone, module)
                                    }
                                    _ => 0,
                                };
                                let display = patch
                                    .format_param(target, frames)
                                    .unwrap_or_else(|| "—".into());
                                let normalized = patch.read_param_normalized(target, frames);
                                result.push(Control {
                                    group,
                                    label,
                                    display,
                                    normalized,
                                    target: ControlTarget::Param(addr),
                                    controlled: self.param_is_controlled(addr),
                                });
                            };
                        let push_module_controls =
                            |result: &mut Vec<Control>, zone: &RackZone, module_id: u16| {
                                let Some(m) = zone.module(module_id) else {
                                    return;
                                };
                                let group = m.kind.tag().short_badge();
                                if let ModuleKind::Sampler(smp) = &m.kind {
                                    let sample_display = smp
                                        .path
                                        .as_deref()
                                        .filter(|p| !p.trim().is_empty())
                                        .map(|p| {
                                            Path::new(p)
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or(p)
                                                .to_string()
                                        })
                                        .unwrap_or_else(|| "(Click Browse…)".into());
                                    result.push(text(
                                        "SOURCE",
                                        "Sample",
                                        sample_display,
                                        ControlTarget::SamplerSource {
                                            rack: id,
                                            zone: zone.id,
                                            module: m.id,
                                        },
                                    ));
                                }
                                for &param in m.kind.tag().params() {
                                    push_param(
                                        result,
                                        group,
                                        param.label().into(),
                                        InstrumentParam::Module {
                                            zone: zone.id,
                                            module: m.id,
                                            param,
                                        },
                                    );
                                }
                                for cid in crate::rack::module_attached_cables(zone, m.id) {
                                    if let Some(c) = zone.cable(cid) {
                                        let from_name = zone.module(c.from_module).map_or_else(
                                            || format!("m{}", c.from_module),
                                            |x| x.name.clone(),
                                        );
                                        let to_name = zone.module(c.to_module).map_or_else(
                                            || format!("m{}", c.to_module),
                                            |x| x.name.clone(),
                                        );
                                        push_param(
                                            result,
                                            "PATCH",
                                            format!("{from_name} → {to_name}.{}", c.to_port.slug()),
                                            InstrumentParam::Cable {
                                                zone: zone.id,
                                                cable: cid,
                                            },
                                        );
                                    }
                                }
                                if m.kind.tag() == ModuleKindTag::Out {
                                    for param in ZoneParam::ALL {
                                        push_param(
                                            result,
                                            "VOICE",
                                            param.label().into(),
                                            InstrumentParam::Zone {
                                                zone: zone.id,
                                                param,
                                            },
                                        );
                                    }
                                }
                            };

                        match rack_ui.tab {
                            RackTab::Panel => {
                                if let Some(zone) = patch.zones.get(zone_idx) {
                                    match self.active_panel_pill_for(id, rack_ui) {
                                        Some((_, None)) => {
                                            for pin in &patch.panel_pins {
                                                if patch.contains_param(pin.target) {
                                                    push_param(
                                                        &mut result,
                                                        "QUICK",
                                                        pin.display_label().into(),
                                                        pin.target,
                                                    );
                                                }
                                            }
                                            for param in RackParam::ALL {
                                                let target = InstrumentParam::Rack { param };
                                                if !patch
                                                    .panel_pins
                                                    .iter()
                                                    .any(|p| p.target == target)
                                                {
                                                    push_param(
                                                        &mut result,
                                                        "RACK",
                                                        param.label().into(),
                                                        target,
                                                    );
                                                }
                                            }
                                            for target in
                                                crate::view::rack_quick_fallback_params(patch, zone)
                                            {
                                                if patch.contains_param(target) {
                                                    push_param(
                                                        &mut result,
                                                        "CARD",
                                                        target.short_label().into(),
                                                        target,
                                                    );
                                                }
                                            }
                                        }
                                        Some((_, Some(mod_id))) => {
                                            push_module_controls(&mut result, zone, mod_id);
                                        }
                                        None => {}
                                    }
                                }
                            }
                            RackTab::Patchbay => {
                                if let Some(zone) = patch.zones.get(zone_idx) {
                                    if let Some(cid) = rack_ui.patchbay_cable_id {
                                        if let Some(c) = zone.cable(cid) {
                                            let from_name = zone.module(c.from_module).map_or_else(
                                                || format!("m{}", c.from_module),
                                                |x| x.name.clone(),
                                            );
                                            let to_name = zone.module(c.to_module).map_or_else(
                                                || format!("m{}", c.to_module),
                                                |x| x.name.clone(),
                                            );
                                            push_param(
                                                &mut result,
                                                "CABLE",
                                                format!(
                                                    "{from_name} → {to_name}.{}",
                                                    c.to_port.slug()
                                                ),
                                                InstrumentParam::Cable {
                                                    zone: zone.id,
                                                    cable: cid,
                                                },
                                            );
                                        }
                                    }
                                    if let Some(mod_id) =
                                        self.focused_patchbay_module_in_for(zone, rack_ui)
                                    {
                                        push_module_controls(&mut result, zone, mod_id);
                                    }
                                }
                            }
                            RackTab::Zones => {
                                result.extend(self.zone_control_descriptors(id, patch));
                                for param in RackParam::ALL {
                                    push_param(
                                        &mut result,
                                        "RACK",
                                        param.label().into(),
                                        InstrumentParam::Rack { param },
                                    );
                                }
                            }
                        }

                        // Voice-level control stages (`TransformOp::Control` targeting this rack).
                        let stages = self.rack_control_stages(id);
                        for stage in &stages {
                            let dup_count = stages
                                .iter()
                                .filter(|s| s.target_name.eq_ignore_ascii_case(&stage.target_name))
                                .count();
                            let warn = match resolve_control_for_rack(&stage.target_name, patch) {
                                Ok(_) => "",
                                Err(ControlResolveError::NotFound) => " ⚠",
                                Err(ControlResolveError::Ambiguous(_)) => " ⚠?",
                            };
                            let origin_suffix = if dup_count > 1 {
                                if let Some(stage_name) =
                                    self.node(stage.stage_id).and_then(Node::name_str)
                                {
                                    format!(" · {stage_name}")
                                } else if !stage.lane_names.is_empty() {
                                    format!(" · {}", stage.lane_names.join("/"))
                                } else {
                                    format!(" · #{}", stage.stage_id)
                                }
                            } else {
                                String::new()
                            };
                            let label = format!(
                                "Control · {}{origin_suffix}{warn}{}",
                                stage.target_name,
                                if stage.bypassed { " (bypassed)" } else { "" }
                            );
                            result.push(text(
                                "LINKS",
                                &label,
                                self.node(stage.curve_id)
                                    .map_or_else(|| "Missing".into(), Node::display_name),
                                ControlTarget::ControlStage {
                                    stage: stage.stage_id,
                                    curve: stage.curve_id,
                                },
                            ));
                        }
                    }

                    // Unified terminal Out strip, stereo FX chain, routing, sends, links, and ducks
                    // shared across all Sound Rack roles (Voice, Bus, Return, Master).
                    let out_strip = &rack_obj.out;
                    for (param, label, display, norm) in [
                        (
                            OutParam::Gain,
                            "Gain",
                            cadence_core::dsp::format_gain_db(out_strip.gain),
                            OutParam::Gain.normalize(out_strip.gain),
                        ),
                        (
                            OutParam::Pan,
                            "Pan",
                            cadence_core::params::format_pan(out_strip.pan),
                            OutParam::Pan.normalize(out_strip.pan),
                        ),
                    ] {
                        let addr = ParamRef::Out {
                            rack: rack_ref,
                            param,
                        };
                        result.push(Control {
                            group: "OUT",
                            label: label.into(),
                            display,
                            normalized: Some(norm),
                            target: ControlTarget::Param(addr),
                            controlled: self.param_is_controlled(addr),
                        });
                    }
                    result.push(text(
                        "OUT",
                        "Mute",
                        if self.doc.flags().rack_muted(rack_ref) {
                            "Muted"
                        } else {
                            "Off"
                        }
                        .into(),
                        ControlTarget::Mute(rack_ref),
                    ));
                    if rack_obj.role.can_solo() {
                        result.push(text(
                            "OUT",
                            "Solo",
                            if self.doc.flags().rack_solo(rack_ref) {
                                "Solo"
                            } else {
                                "Off"
                            }
                            .into(),
                            ControlTarget::Solo(rack_ref),
                        ));
                    }
                    if let RackRef::Rack(id) = rack_ref {
                        let output_target = if rack_obj.role.can_route_to_bus() {
                            ControlTarget::RackOutput(id)
                        } else {
                            ControlTarget::Text
                        };
                        result.push(text(
                            "ROUTING",
                            "Output",
                            self.rack_name(out_strip.output).into(),
                            output_target,
                        ));
                        for (target, explicit) in self.rack_send_targets(id) {
                            let addr = ParamRef::Send {
                                rack: rack_ref,
                                target,
                            };
                            let amt = explicit.unwrap_or(0.0);
                            result.push(Control {
                                group: "SENDS",
                                label: format!("Send → {}", self.rack_name(RackRef::Rack(target))),
                                display: format!("{:.0}%", amt * 100.0),
                                normalized: Some(amt),
                                target: ControlTarget::Param(addr),
                                controlled: self.param_is_controlled(addr),
                            });
                        }
                    }
                    for (slot, d) in rack_obj.chain.iter().enumerate() {
                        result.push(text(
                            "CHAIN",
                            &format!("Slot {} · #{}", slot + 1, d.id),
                            format!("{}{}", d.name, if d.bypassed { " · bypassed" } else { "" }),
                            ControlTarget::Effect(d.id),
                        ));
                    }

                    // Macro bindings & modulations targeting this Rack's voice, Out strip, or sends.
                    let mut sorted_macros: Vec<&cadence_core::macros::MacroControl> =
                        self.doc.project().macros.iter().collect();
                    sorted_macros.sort_by_key(|m| m.index);
                    for mac in sorted_macros {
                        for (b_idx, binding) in mac.bindings.iter().enumerate() {
                            let param_label = match binding.target {
                                addr if rack_ref.id().is_some_and(|id| {
                                    addr.as_voice().is_some_and(|(r, _)| r == id)
                                }) =>
                                {
                                    let (rid, ip) = addr.as_voice().unwrap();
                                    Some(self.format_voice_param_short(rid, ip))
                                }
                                ParamRef::Out { rack: r, param } if r == rack_ref => {
                                    Some(format!("Out {}", param.label()))
                                }
                                ParamRef::Send { rack: r, target } if r == rack_ref => Some(
                                    format!("Send → {}", self.rack_name(RackRef::Rack(target))),
                                ),
                                _ => None,
                            };
                            if let Some(param_label) = param_label {
                                result.push(self.macro_binding_link_control(
                                    mac,
                                    b_idx,
                                    binding,
                                    &param_label,
                                ));
                            }
                        }
                    }
                    for m in &self.doc.project().modulations {
                        let label = match m.target {
                            addr if rack_ref.id().is_some_and(|id| {
                                addr.as_voice().is_some_and(|(r, _)| r == id)
                            }) =>
                            {
                                let (rid, ip) = addr.as_voice().unwrap();
                                Some(format!(
                                    "Mod · {} · {}",
                                    m.name,
                                    self.format_voice_param_short(rid, ip)
                                ))
                            }
                            ParamRef::Out {
                                rack: r,
                                param: OutParam::Pan,
                            } if r == rack_ref => Some("Pan shape".to_string()),
                            ParamRef::Out {
                                rack: r,
                                param: OutParam::Gain,
                            } if r == rack_ref => Some("Level shape".to_string()),
                            ParamRef::Send { rack: r, target } if r == rack_ref => {
                                Some(format!("Send → {}", self.rack_name(RackRef::Rack(target))))
                            }
                            _ => None,
                        };
                        if let Some(label) = label {
                            result.push(text(
                                "LINKS",
                                &label,
                                self.node(m.node)
                                    .map_or_else(|| "Missing".into(), Node::display_name),
                                ControlTarget::ModulationLink {
                                    id: m.id,
                                    node: m.node,
                                },
                            ));
                        }
                    }
                    for d in self
                        .doc
                        .project()
                        .ducks
                        .iter()
                        .filter(|d| d.target == rack_ref)
                    {
                        let src_name = self
                            .lane(d.source_lane)
                            .map_or("Missing", |l| l.name.as_str());
                        result.push(text(
                            "DUCK",
                            &format!("{} ← {src_name}", d.name),
                            format!("{:.0}% / {:.0}ms", d.depth * 100.0, d.recovery_ms),
                            ControlTarget::Duck(d.id),
                        ));
                        result.push(Control {
                            group: "DUCK",
                            label: format!("{} Depth", d.name),
                            display: format!("{:.0}%", d.depth * 100.0),
                            normalized: Some(d.depth.clamp(0.0, 1.0)),
                            target: ControlTarget::DuckDepth(d.id),
                            controlled: false,
                        });
                        result.push(Control {
                            group: "DUCK",
                            label: format!("{} Recovery", d.name),
                            display: format!("{:.0}ms", d.recovery_ms),
                            normalized: Some(cadence_core::mixer::normalize_duck_recovery_ms(
                                d.recovery_ms,
                            )),
                            target: ControlTarget::DuckRecovery(d.id),
                            controlled: false,
                        });
                    }
                }
            }
            Detail::Effect(id) => {
                self.push_effect_controls(id, &mut result);
            }
            Detail::Lane(id) => {
                if let Some(lane) = self.lane(id) {
                    result.push(text(
                        "LANE",
                        "Rack",
                        self.rack(lane.rack)
                            .map_or("Missing", |r| r.name.as_str())
                            .into(),
                        ControlTarget::Rack(RackRef::Rack(lane.rack)),
                    ));
                    for &slot in VoiceSlotParam::ALL {
                        let addr = ParamRef::Lane { lane: id, slot };
                        let display = match lane.voice.get_slot(slot) {
                            Some(v) => slot.format_native(v),
                            None => match slot {
                                VoiceSlotParam::Transpose => "+0 st".into(),
                                VoiceSlotParam::Dynamics => "100%".into(),
                                VoiceSlotParam::Feel => "Inherited".into(),
                            },
                        };
                        let normalized = self.read_param_normalized(addr);
                        result.push(Control {
                            group: "VOICE",
                            label: slot.label().into(),
                            display,
                            normalized,
                            target: ControlTarget::Param(addr),
                            controlled: self.param_is_controlled(addr),
                        });
                    }
                    let rack_ref = RackRef::Rack(lane.rack);
                    if self.rack(lane.rack).is_some() {
                        for (label, param) in [("Gain", OutParam::Gain), ("Pan", OutParam::Pan)] {
                            let addr = ParamRef::Out {
                                rack: rack_ref,
                                param,
                            };
                            let display = self
                                .read_param_native(addr)
                                .map_or_else(|| "—".into(), |v| self.format_param(addr, v));
                            result.push(Control {
                                group: "MIX",
                                label: label.into(),
                                display,
                                normalized: self.read_param_normalized(addr),
                                target: ControlTarget::Param(addr),
                                controlled: self.param_is_controlled(addr),
                            });
                        }
                    }
                    result.push(text(
                        "MIX",
                        "Mute",
                        if self.effective_lane_muted(id) {
                            "Muted".into()
                        } else {
                            "Active".into()
                        },
                        ControlTarget::LaneMute(id),
                    ));
                    result.push(text(
                        "MIX",
                        "Solo",
                        if self.effective_lane_solo(id) {
                            "Solo".into()
                        } else {
                            "Off".into()
                        },
                        ControlTarget::LaneSolo(id),
                    ));
                    for (idx, entry) in lane.launch.iter().enumerate() {
                        let node_name = self
                            .node(entry.node)
                            .map_or_else(|| "Missing".into(), Node::display_name);
                        result.push(text(
                            "LAUNCH",
                            &format!("Slot {}", idx + 1),
                            format!("{node_name} ({})", entry.phase.label()),
                            ControlTarget::Node(entry.node),
                        ));
                    }
                    let project = self.doc.project();
                    if let Some((outer_site, root_node)) = self.lane_representative_chain(id) {
                        let inherits = project.inheritance(root_node);
                        if let Some(harmony) = project
                            .harmony
                            .filter(|_| inherits.harmony && project.plays_degree_notes(root_node))
                        {
                            result.push(text(
                                "FROM THE SONG",
                                "Harmony",
                                project
                                    .node(harmony)
                                    .map_or_else(|| "Missing".into(), Node::display_name),
                                ControlTarget::SongHarmony(harmony),
                            ));
                        }
                        if lane.voice.feel.is_none() {
                            if let Some(feel) = project.feel.filter(|_| inherits.feel) {
                                result.push(text(
                                    "FROM THE SONG",
                                    "Feel",
                                    format!("swing {:.0}%", feel * 100.0),
                                    ControlTarget::Param(ParamRef::Song {
                                        slot: ConductorSlotParam::Feel,
                                    }),
                                ));
                            }
                        }
                        self.push_chain_controls(&mut result, root_node, outer_site, lane.rack);
                    }
                    for m in project
                        .modulations
                        .iter()
                        .filter(|m| matches!(m.target, ParamRef::Lane { lane: l, .. } if l == id))
                    {
                        let slot_lbl = match m.target {
                            ParamRef::Lane { slot, .. } => slot.label(),
                            _ => m.name.as_str(),
                        };
                        result.push(text(
                            "LINKS",
                            &format!("Mod · {} · {slot_lbl}", m.name),
                            self.node(m.node)
                                .map_or_else(|| "Missing".into(), Node::display_name),
                            ControlTarget::ModulationLink {
                                id: m.id,
                                node: m.node,
                            },
                        ));
                    }
                    let mut lane_macros: Vec<&cadence_core::macros::MacroControl> =
                        project.macros.iter().collect();
                    lane_macros.sort_by_key(|m| m.index);
                    for mac in lane_macros {
                        for (b_idx, binding) in mac.bindings.iter().enumerate() {
                            if let ParamRef::Lane { lane: l, slot } = binding.target {
                                if l == id {
                                    result.push(self.macro_binding_link_control(
                                        mac,
                                        b_idx,
                                        binding,
                                        slot.label(),
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            Detail::Placement(id) => {
                if let Some(block) = self.block(id) {
                    let project = self.doc.project();
                    if let Some(lane) = self.lane(block.lane) {
                        result.push(text(
                            "LINKS",
                            "Lane",
                            lane.name.clone(),
                            ControlTarget::Lane(lane.id),
                        ));
                        if let BlockKind::Play { placement: p, .. } = &block.kind {
                            result.push(text(
                                "LINKS",
                                "Node",
                                self.node(p.node)
                                    .map_or_else(|| "Missing".into(), Node::display_name),
                                ControlTarget::Node(p.node),
                            ));
                        }
                        result.push(text(
                            "LINKS",
                            "Rack",
                            self.rack(lane.rack)
                                .map_or("Missing", |r| r.name.as_str())
                                .into(),
                            ControlTarget::Rack(RackRef::Rack(lane.rack)),
                        ));
                    }
                    if let Some(placed) = self.placed_section_of(block.home) {
                        let scope_label = match block.home {
                            Home::Instance(_) => format!("this {} (‡)", placed.name),
                            Home::Section(_) => format!("every {} (§)", placed.name),
                            Home::Song => String::new(),
                        };
                        result.push(text(
                            "SECTION",
                            "Scope",
                            scope_label,
                            ControlTarget::PlacementScope(id),
                        ));
                        for &slot in ConductorSlotParam::ALL {
                            let addr = ParamRef::Section {
                                section: placed.section,
                                slot,
                            };
                            let display = project
                                .section(placed.section)
                                .and_then(|s| s.conductor.get_slot(slot))
                                .map_or_else(|| "Inherited".into(), |v| slot.format_native(v));
                            let normalized = self.read_param_normalized(addr);
                            result.push(Control {
                                group: "SECTION",
                                label: format!("{} {}", placed.name, slot.label()),
                                display,
                                normalized,
                                target: ControlTarget::Param(addr),
                                controlled: self.param_is_controlled(addr),
                            });
                        }
                        let meter_display = project
                            .section(placed.section)
                            .and_then(|s| s.conductor.time_signature)
                            .map_or_else(|| "Inherited".into(), |ts| ts.label());
                        result.push(text(
                            "SECTION",
                            &format!("{} Meter", placed.name),
                            meter_display,
                            ControlTarget::SectionTimeSignature(placed.section),
                        ));
                        if let Some(sec) = project.section(placed.section) {
                            for &(addr, val) in &sec.values {
                                result.push(text(
                                    "SECTION",
                                    &format!("Pin · {}", self.param_label(addr)),
                                    self.format_param(addr, val),
                                    ControlTarget::SectionValue {
                                        section: sec.id,
                                        address: addr,
                                    },
                                ));
                            }
                        }
                        if let Some(inst) = project.instance(placed.instance) {
                            for &(addr, val) in &inst.values {
                                result.push(text(
                                    "SECTION",
                                    &format!("Instance pin · {}", self.param_label(addr)),
                                    self.format_param(addr, val),
                                    ControlTarget::InstanceValue {
                                        instance: inst.id,
                                        address: addr,
                                    },
                                ));
                            }
                        }
                    }
                    if let BlockKind::Play { placement: p, .. } = &block.kind {
                        result.push(text(
                            "CONTEXT",
                            "Context",
                            self.format_context_mode(p.context),
                            ControlTarget::PlacementContext(id),
                        ));
                        let inherits = project.inheritance(p.node);
                        if let Some(harmony) = project
                            .harmony
                            .filter(|_| inherits.harmony && project.plays_degree_notes(p.node))
                        {
                            result.push(text(
                                "CONTEXT",
                                "Song harmony",
                                project
                                    .node(harmony)
                                    .map_or_else(|| "Missing".into(), Node::display_name),
                                ControlTarget::SongHarmony(harmony),
                            ));
                        }
                        let lane_feel = self.lane(block.lane).and_then(|l| l.voice.feel);
                        if p.voice.feel.is_none() && lane_feel.is_none() {
                            if let Some(feel) = project.feel.filter(|_| inherits.feel) {
                                result.push(text(
                                    "CONTEXT",
                                    "Song feel",
                                    format!("swing {:.0}%", feel * 100.0),
                                    ControlTarget::Param(ParamRef::Song {
                                        slot: ConductorSlotParam::Feel,
                                    }),
                                ));
                            }
                        }
                        for &slot in VoiceSlotParam::ALL {
                            let display = match p.voice.get_slot(slot) {
                                Some(v) => slot.format_native(v),
                                None => match slot {
                                    VoiceSlotParam::Transpose => "+0 st".into(),
                                    VoiceSlotParam::Dynamics => "100%".into(),
                                    VoiceSlotParam::Feel => "Inherited".into(),
                                },
                            };
                            let addr = ParamRef::Placement {
                                placement: id,
                                slot,
                            };
                            let normalized = self.read_param_normalized(addr);
                            result.push(Control {
                                group: "VOICE",
                                label: slot.label().into(),
                                display,
                                normalized,
                                target: ControlTarget::Param(addr),
                                controlled: self.param_is_controlled(addr),
                            });
                        }
                    }
                    result.push(text(
                        "TIMING",
                        "Starts",
                        self.format_placement_starts(block.start_step(), block.home),
                        ControlTarget::PlacementStart(id),
                    ));
                    result.push(text(
                        "TIMING",
                        "Length",
                        format!("{} steps", block.length_steps()),
                        ControlTarget::PlacementLength(id),
                    ));
                    if let BlockKind::Play {
                        placement: p,
                        phase,
                        offset_steps,
                    } = &block.kind
                    {
                        result.push(text(
                            "TIMING",
                            "Phase",
                            phase.label().into(),
                            ControlTarget::PlacementPhase(id),
                        ));
                        let displayed_offset = if *phase == PhaseMode::Section {
                            project
                                .strictly_periodic_period(p.node)
                                .filter(|&period| i64::from(*offset_steps).abs() >= period as i64)
                                .map_or(*offset_steps, |period| {
                                    i64::from(*offset_steps).rem_euclid(period as i64) as i32
                                })
                        } else {
                            *offset_steps
                        };
                        result.push(text(
                            "TIMING",
                            "Offset",
                            format!("{displayed_offset:+} steps"),
                            ControlTarget::PlacementOffset(id),
                        ));
                        result.push(text(
                            "TIMING",
                            "Exceptions",
                            p.exceptions.len().to_string(),
                            ControlTarget::Placement(id),
                        ));
                        if let Some(lane) = self.lane(block.lane) {
                            self.push_chain_controls(
                                &mut result,
                                p.node,
                                ChainSite::Placement(id),
                                lane.rack,
                            );
                        }
                    }
                }
            }
            Detail::Section(id) => {
                if let Some(placed) = self.resolve_placed_section_for_id(id) {
                    let project = self.doc.project();
                    if let Some(sec) = project.section(placed.section) {
                        let spb = sec
                            .conductor
                            .time_signature
                            .unwrap_or(project.time_signature)
                            .steps_per_bar()
                            .max(1) as u32;
                        let length_display = if sec.length_steps % spb == 0 {
                            let bars = sec.length_steps / spb;
                            format!("{bars} bar{}", if bars == 1 { "" } else { "s" })
                        } else {
                            format!("{} steps", sec.length_steps)
                        };
                        result.push(text(
                            "SECTION",
                            "Length",
                            length_display,
                            ControlTarget::SectionLength(sec.id),
                        ));
                        let repeat_count = project
                            .instances
                            .iter()
                            .filter(|i| i.section == sec.id)
                            .count()
                            .max(1);
                        result.push(text(
                            "SECTION",
                            "Repeat",
                            format!("×{repeat_count}"),
                            ControlTarget::SectionRepeat {
                                instance: placed.instance,
                                section: sec.id,
                            },
                        ));
                        for &slot in ConductorSlotParam::ALL {
                            let addr = ParamRef::Section {
                                section: sec.id,
                                slot,
                            };
                            let display = sec
                                .conductor
                                .get_slot(slot)
                                .map_or_else(|| "Inherited".into(), |v| slot.format_native(v));
                            result.push(Control {
                                group: "CONDUCTOR",
                                label: slot.label().into(),
                                display,
                                normalized: self.read_param_normalized(addr),
                                target: ControlTarget::Param(addr),
                                controlled: self.param_is_controlled(addr),
                            });
                        }
                        let meter_display = sec
                            .conductor
                            .time_signature
                            .map_or_else(|| "Inherited".into(), |ts| ts.label());
                        result.push(text(
                            "CONDUCTOR",
                            "Meter",
                            meter_display,
                            ControlTarget::SectionTimeSignature(sec.id),
                        ));
                        let key_display = sec.conductor.key.as_ref().map_or_else(
                            || "Inherited".into(),
                            |k| {
                                let flats =
                                    cadence_core::music::key_prefers_flats(k.root_midi, &k.scale);
                                format!(
                                    "{} {}",
                                    cadence_core::music::note_name_in_key(k.root_midi, flats),
                                    cadence_core::music::scale_label(&k.scale)
                                )
                            },
                        );
                        result.push(text(
                            "CONDUCTOR",
                            "Key",
                            key_display,
                            ControlTarget::SectionKey(sec.id),
                        ));
                        for &(addr, val) in &sec.values {
                            result.push(text(
                                "PINS",
                                &format!("Pin · {}", self.param_label(addr)),
                                self.format_param(addr, val),
                                ControlTarget::SectionValue {
                                    section: sec.id,
                                    address: addr,
                                },
                            ));
                        }
                        if let Some(inst) = project.instance(placed.instance) {
                            for &(addr, val) in &inst.values {
                                result.push(text(
                                    "PINS",
                                    &format!("Instance pin · {}", self.param_label(addr)),
                                    self.format_param(addr, val),
                                    ControlTarget::InstanceValue {
                                        instance: inst.id,
                                        address: addr,
                                    },
                                ));
                            }
                        }
                    }
                }
            }
            Detail::None => {}
        }
        result
    }

    pub(crate) fn format_context_mode(&self, context: ContextMode) -> String {
        match context {
            ContextMode::Follow => "Follow (by time)".into(),
            ContextMode::Own => "Own (section)".into(),
            ContextMode::Instance(inst_id) => {
                let project = self.doc.project();
                match project
                    .instance(inst_id)
                    .and_then(|i| Some((i, project.section(i.section)?)))
                {
                    Some((inst, sec)) => {
                        let bar = project
                            .bar_map()
                            .bar_at_step(u64::from(inst.start_step))
                            .bar
                            + 1;
                        format!("Instance · {} (B{bar})", sec.name)
                    }
                    None => format!("Instance #{inst_id} (missing → Follow)"),
                }
            }
        }
    }

    pub(crate) fn context_mode_candidates(&self, home: Home) -> Vec<ContextMode> {
        let mut out = Vec::new();
        out.push(ContextMode::Follow);
        if home != Home::Song {
            out.push(ContextMode::Own);
        }
        let mut instances: Vec<&SectionInstance> = self.doc.project().instances.iter().collect();
        instances.sort_by_key(|i| i.start_step);
        for inst in instances {
            out.push(ContextMode::Instance(inst.id));
        }
        out
    }

    pub(crate) fn format_placement_starts(&self, start_step: i32, home: Home) -> String {
        let project = self.doc.project();
        let bar_map = project.bar_map();
        let song_pos = if start_step < 0 {
            let steps = -start_step;
            format!(
                "{steps} step{} before bar 1",
                if steps == 1 { "" } else { "s" }
            )
        } else {
            let span = bar_map.bar_at_step(start_step as u64);
            let step_in_bar = (start_step as u64 - span.start_step) + 1;
            format!("bar {} · step {step_in_bar}", span.bar + 1)
        };
        let Some(placed) = self.placed_section_of(home) else {
            return song_pos;
        };
        let local = i64::from(start_step) - i64::from(placed.start_step);
        if local < 0 {
            let steps = -local;
            let suffix = if steps == 1 { "" } else { "s" };
            format!("{song_pos} (-{steps} step{suffix} before {})", placed.name)
        } else {
            let sec_spb = project
                .section(placed.section)
                .and_then(|s| s.conductor.time_signature)
                .unwrap_or(project.time_signature)
                .steps_per_bar() as i64;
            let sec_bar = local / sec_spb + 1;
            let sec_step = local % sec_spb + 1;
            if sec_step == 1 {
                format!("{song_pos} ({} bar {sec_bar})", placed.name)
            } else {
                format!(
                    "{song_pos} ({} bar {sec_bar} · step {sec_step})",
                    placed.name
                )
            }
        }
    }

    fn macro_binding_link_control(
        &self,
        mac: &cadence_core::macros::MacroControl,
        binding_idx: usize,
        binding: &cadence_core::macros::MacroBinding,
        param_label: &str,
    ) -> Control {
        let arrow = if binding.is_inverted() { "↓" } else { "→" };
        let min_s = self.format_param_normalized_value(binding.target, binding.min);
        let max_s = self.format_param_normalized_value(binding.target, binding.max);
        Control {
            group: "LINKS",
            label: format!(
                "M{} {} · {param_label}",
                usize::from(mac.index) + 1,
                mac.name
            ),
            display: format!("{min_s} {arrow} {max_s}"),
            normalized: None,
            target: ControlTarget::MacroBinding {
                index: mac.index,
                binding: binding_idx,
            },
            controlled: false,
        }
    }

    pub(crate) fn selected_control(&self) -> Option<Control> {
        self.control_descriptors().get(self.control_cursor).cloned()
    }
    pub(crate) fn nudge_control(
        &mut self,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        let Some(control) = self.control_descriptors().get(self.control_cursor).cloned() else {
            return Ok(Outcome::default());
        };
        match control.target {
            ControlTarget::Param(address) => self.nudge_param(address, direction, coarse, coalesce),
            ControlTarget::Chain { node, .. } => {
                self.nudge_node_parameter(node, direction, coarse, coalesce)
            }
            ControlTarget::ControlStage { stage, .. } => {
                let bypassed = self.node(stage).is_some_and(|n| n.body.is_bypassed());
                self.apply(Action::SetNodeBypass {
                    node: stage,
                    bypassed: !bypassed,
                })
            }
            ControlTarget::PlacementContext(id) => {
                let block = self.block(id).context("Placement missing")?;
                let pl = block.as_play().context("Silence block has no context")?;
                let candidates = self.context_mode_candidates(block.home);
                let pos = candidates
                    .iter()
                    .position(|&c| c == pl.context)
                    .unwrap_or(0) as isize;
                let step = if direction >= 0 { 1 } else { -1 };
                let next = candidates[(pos + step).rem_euclid(candidates.len() as isize) as usize];
                let mut updated = pl.clone();
                updated.context = next;
                let label = format!("Updated {}", self.block_name(block.home, pl.node));
                let edit = self.put_placement(block.lane, updated)?;
                self.commit_coalesced(
                    vec![edit],
                    label,
                    document::CoalesceKey::PlacementContext(id),
                    coalesce,
                )
            }
            ControlTarget::SectionValue { section, address } => {
                let cur = self
                    .doc
                    .project()
                    .section(section)
                    .and_then(|s| {
                        s.values
                            .iter()
                            .find(|(a, _)| *a == address)
                            .map(|(_, v)| *v)
                    })
                    .or_else(|| self.read_param_native(address))
                    .unwrap_or(0.0);
                let norm0 = self.normalized_for_native(address, cur).unwrap_or(0.0);
                let norm1 = self.param_native_nudge_normalized(
                    address,
                    norm0,
                    i32::from(direction),
                    coarse,
                );
                let (native, _, _) = self.resolve_param_normalized_display(address, norm1)?;
                self.apply_set_section_value_with_coalesce(
                    section,
                    address,
                    Some(native),
                    Some(coalesce),
                )
            }
            ControlTarget::InstanceValue { instance, address } => {
                let cur = self
                    .doc
                    .project()
                    .instance(instance)
                    .and_then(|i| {
                        i.values
                            .iter()
                            .find(|(a, _)| *a == address)
                            .map(|(_, v)| *v)
                    })
                    .or_else(|| self.read_param_native(address))
                    .unwrap_or(0.0);
                let norm0 = self.normalized_for_native(address, cur).unwrap_or(0.0);
                let norm1 = self.param_native_nudge_normalized(
                    address,
                    norm0,
                    i32::from(direction),
                    coarse,
                );
                let (native, _, _) = self.resolve_param_normalized_display(address, norm1)?;
                self.apply_set_instance_value_with_coalesce(
                    instance,
                    address,
                    Some(native),
                    Some(coalesce),
                )
            }
            ControlTarget::Mute(rack) => self.apply(Action::SetRackMuted {
                rack,
                muted: !self.doc.flags().rack_muted(rack),
            }),
            ControlTarget::Solo(rack) => self.apply(Action::SetRackSolo {
                rack,
                solo: !self.doc.flags().rack_solo(rack),
            }),
            ControlTarget::LaneMute(lane) => self.apply(Action::SetLaneMuted {
                lane,
                muted: !self.effective_lane_muted(lane),
            }),
            ControlTarget::LaneSolo(lane) => self.apply(Action::SetLaneSolo {
                lane,
                solo: !self.effective_lane_solo(lane),
            }),
            ControlTarget::SectionLength(section_id) => {
                let project = self.doc.project();
                let sec = project.section(section_id).context("Section missing")?;
                let spb = sec
                    .conductor
                    .time_signature
                    .unwrap_or(project.time_signature)
                    .steps_per_bar()
                    .max(1) as i64;
                let step_bars = if coarse { 4 } else { 1 } * i64::from(direction.signum());
                let next_steps =
                    (i64::from(sec.length_steps) + step_bars * spb).clamp(spb, 4096) as u32;
                self.apply_resize_section_with_coalesce(section_id, next_steps, Some(coalesce))
            }
            ControlTarget::SectionRepeat { section, .. } => {
                if direction >= 0 {
                    let project = self.doc.project();
                    let len = project
                        .section(section)
                        .map_or(16, |s| s.length_steps.max(1));
                    let next_start = project
                        .instances
                        .iter()
                        .filter(|i| i.section == section)
                        .map(|i| i.start_step.saturating_add(len))
                        .max()
                        .unwrap_or(0);
                    self.apply(Action::PlaceSection {
                        section,
                        start_step: next_start,
                    })
                } else {
                    let mut instances: Vec<SectionInstance> = self
                        .doc
                        .project()
                        .instances
                        .iter()
                        .filter(|i| i.section == section)
                        .cloned()
                        .collect();
                    if instances.len() <= 1 {
                        return Ok(Outcome::default());
                    }
                    instances.sort_by_key(|i| i.start_step);
                    let last = instances.last().context("Instance missing")?.id;
                    self.apply(Action::UnplaceSection { instance: last })
                }
            }
            ControlTarget::SectionKey(section_id) => {
                let project = self.doc.project();
                let sec = project.section(section_id).context("Section missing")?;
                let cur_root = sec.conductor.key.as_ref().map(|k| k.root_midi);
                let base_scale = sec
                    .conductor
                    .key
                    .as_ref()
                    .map(|k| k.scale.clone())
                    .unwrap_or_else(|| project.scale.clone());
                let next_key = match cur_root {
                    None => Some(cadence_core::material::Key {
                        root_midi: project.root_midi,
                        scale: base_scale,
                    }),
                    Some(root) => {
                        let next_root =
                            (i16::from(root) + i16::from(direction.signum())).clamp(48, 71) as u8;
                        Some(cadence_core::material::Key {
                            root_midi: next_root,
                            scale: base_scale,
                        })
                    }
                };
                self.apply_set_section_key_with_coalesce(section_id, next_key, Some(coalesce))
            }
            ControlTarget::Bypass(id) | ControlTarget::Effect(id) => {
                self.apply(Action::SetEffectBypass {
                    device: id,
                    bypassed: !self.effect(id).context("Effect missing")?.1.bypassed,
                })
            }
            ControlTarget::FilterEnvSource(id) => {
                let current = match self.effect(id).context("Effect missing")?.1.kind {
                    cadence_core::mixer::EffectKind::Filter(p) => p.env_node_id,
                    _ => return Ok(Outcome::default()),
                };
                let mut candidates: Vec<Option<Id>> = vec![None];
                candidates.extend(self.filter_env_node_candidates().into_iter().map(Some));
                if let Some(cur) = current {
                    if !candidates.contains(&Some(cur)) {
                        candidates.push(Some(cur));
                    }
                }
                let pos = candidates.iter().position(|&c| c == current).unwrap_or(0) as isize;
                let step = if direction >= 0 { 1 } else { -1 };
                let next_idx = (pos + step).rem_euclid(candidates.len() as isize) as usize;
                self.set_filter_env_source(id, candidates[next_idx])
            }
            ControlTarget::RackOutput(id) => self.cycle_rack_output(id, direction),
            ControlTarget::Zone { rack, field } => {
                self.nudge_zone_control(rack, field, direction, coarse, coalesce)
            }
            ControlTarget::PlacementScope(id) => {
                let block = self.block(id).context("Placement missing")?;
                match block.home {
                    Home::Section(_) => self.apply(Action::OwnSectionBlock {
                        placement: Some(id),
                    }),
                    Home::Instance(_) => self.apply(Action::RevertSectionBlock { placement: id }),
                    Home::Song => Ok(Outcome::default()),
                }
            }
            ControlTarget::SectionTimeSignature(section_id) => {
                let cur = self
                    .doc
                    .project()
                    .section(section_id)
                    .context("Section missing")?
                    .conductor
                    .time_signature;
                let mut choices: Vec<Option<cadence_core::music::TimeSignature>> = vec![None];
                choices.extend(
                    cadence_core::music::TimeSignature::PRESETS
                        .iter()
                        .copied()
                        .map(Some),
                );
                let idx = choices.iter().position(|&c| c == cur).unwrap_or(0) as isize;
                let step = if coarse { 3 } else { 1 } * isize::from(direction.signum());
                let next = (idx + step).rem_euclid(choices.len() as isize) as usize;
                self.apply_set_section_time_signature_coalesced(section_id, choices[next], coalesce)
            }
            ControlTarget::PlacementStart(id) => {
                let shift = i64::from(direction) * self.placement_nudge_stride(id, coarse);
                self.reshape_placement(id, shift, 0, coalesce)
            }
            ControlTarget::PlacementLength(id) => {
                let resize = i64::from(direction) * self.placement_nudge_stride(id, coarse);
                self.reshape_placement(id, 0, resize, coalesce)
            }
            ControlTarget::PlacementPhase(id) => {
                let block = self.block(id).context("Placement missing")?;
                let cur_phase = block.phase().context("Silence block has no phase")?;
                let cur_offset = block.offset_steps().unwrap_or(0);
                let phases = block.home.phases();
                let at = phases.iter().position(|phase| *phase == cur_phase);
                let next = phases[at.map_or(0, |at| {
                    (at as i64 + i64::from(direction)).rem_euclid(phases.len() as i64) as usize
                })];
                self.commit_coalesced(
                    vec![self.put_placement_clock(id, next, cur_offset)?],
                    format!("Placement phase → {}", next.label()),
                    document::CoalesceKey::PlacementPhase(id),
                    coalesce,
                )
            }
            ControlTarget::PlacementOffset(id) => {
                let block = self.block(id).context("Placement missing")?;
                let cur_phase = block.phase().context("Silence block has no offset")?;
                let cur_offset = block.offset_steps().unwrap_or(0);
                let step = i32::from(direction)
                    * if coarse {
                        self.placement_nudge_stride(id, true) as i32
                    } else {
                        1
                    };
                let offset = (cur_offset + step).clamp(-1_048_576, 1_048_576);
                self.commit_coalesced(
                    vec![self.put_placement_clock(id, cur_phase, offset)?],
                    format!("Placement offset → {offset:+} steps"),
                    document::CoalesceKey::PlacementOffset(id),
                    coalesce,
                )
            }
            ControlTarget::EffectRack(id) => {
                let (owner, _) = self.effect(id).context("Effect missing")?;
                let candidates: Vec<RackRef> = self
                    .all_racks()
                    .into_iter()
                    .filter(|&r| {
                        r == owner
                            || self.rack_chain(r).len() < cadence_core::mixer::MAX_CHAIN_EFFECTS
                    })
                    .collect();
                if candidates.len() <= 1 {
                    return Ok(Outcome::default());
                }
                let pos = candidates.iter().position(|&r| r == owner).unwrap_or(0) as isize;
                let step = if direction >= 0 { 1 } else { -1 };
                let next_rack =
                    candidates[(pos + step).rem_euclid(candidates.len() as isize) as usize];
                let position = self.rack_chain(next_rack).len();
                let out = self.apply(Action::MoveEffect {
                    device: id,
                    rack: next_rack,
                    position,
                })?;
                self.selected_rack = next_rack;
                Ok(out)
            }
            ControlTarget::EffectSlot(id) => {
                self.reorder_effect_in_rack(id, if direction >= 0 { 1 } else { -1 })
            }
            ControlTarget::DuckDepth(id) => self.nudge_duck_depth(id, direction, coarse, coalesce),
            ControlTarget::DuckRecovery(id) => {
                let mut duck = self
                    .doc
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == id)
                    .context("Duck missing")?
                    .clone();
                let step_ms = if coarse { 50.0 } else { 5.0 };
                duck.recovery_ms = (duck.recovery_ms.round() + f32::from(direction) * step_ms)
                    .clamp(
                        cadence_core::mixer::DUCK_RECOVERY_MIN_MS,
                        cadence_core::mixer::DUCK_RECOVERY_MAX_MS,
                    );
                let label = format!("{} recovery → {:.0}ms", duck.name, duck.recovery_ms);
                self.commit_coalesced(
                    vec![Edit::PutDuck { duck }],
                    label,
                    document::CoalesceKey::DuckRecovery(id),
                    coalesce,
                )
            }
            _ => Ok(Outcome::default()),
        }
    }

    pub(crate) fn reorder_effect_in_rack(&mut self, device: Id, delta: isize) -> Result<Outcome> {
        let (owner, _) = self.effect(device).context("Effect missing")?;
        let chain = self.rack_chain(owner);
        let Some(pos) = chain.iter().position(|d| d.id == device) else {
            return Ok(Outcome::default());
        };
        let max_idx = chain.len().saturating_sub(1) as isize;
        let next = (pos as isize + delta).clamp(0, max_idx) as usize;
        if next == pos {
            self.status = if delta < 0 {
                "Effect is already first in chain".into()
            } else {
                "Effect is already last in chain".into()
            };
            return Ok(Outcome::default());
        }
        let out = self.apply(Action::MoveEffect {
            device,
            rack: owner,
            position: next,
        })?;
        if matches!(self.detail, Detail::Rack(_)) {
            if let Some(new_idx) = self
                .control_descriptors()
                .iter()
                .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == device))
            {
                self.control_cursor = new_idx;
            }
        }
        if self.mixer_canvas_focused() && self.selected_rack == owner {
            self.view_state.mixer_slot = MixerSlot::Insert(next);
        }
        Ok(out)
    }

    pub(super) fn cycle_rack_output(&mut self, id: Id, direction: i8) -> Result<Outcome> {
        let Some(r) = self.rack(id) else {
            return Ok(Outcome::default());
        };
        let current = r.out.output;
        let targets = cadence_core::mixer::valid_output_targets(&self.doc.project().racks, id);
        if targets.len() <= 1 {
            return Ok(Outcome::default());
        }
        let pos = targets.iter().position(|&t| t == current).unwrap_or(0) as isize;
        let step = if direction >= 0 { 1 } else { -1 };
        let next_idx = (pos + step).rem_euclid(targets.len() as isize) as usize;
        let output = targets[next_idx];
        self.apply(Action::SetRackOutput { rack: id, output })
    }

    pub(super) fn nudge_duck_depth(
        &mut self,
        id: Id,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        let mut duck = self
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == id)
            .context("Duck missing")?
            .clone();
        let step_pct = if coarse { 10.0 } else { 1.0 };
        duck.depth = (((duck.depth * 100.0).round() + f32::from(direction) * step_pct) / 100.0)
            .clamp(0.0, 1.0);
        let label = format!("{} depth → {:.0}%", duck.name, duck.depth * 100.0);
        self.commit_coalesced(
            vec![Edit::PutDuck { duck }],
            label,
            document::CoalesceKey::DuckDepth(id),
            coalesce,
        )
    }

    /// Reset the currently focused object-deck control to its default value (`0` or `Alt+Click`).
    pub(crate) fn reset_focused_control(&mut self) -> Result<Outcome> {
        let Some(control) = self.control_descriptors().get(self.control_cursor).cloned() else {
            return Ok(Outcome::default());
        };
        match control.target {
            ControlTarget::Param(address) => self.reset_param_default(address),
            ControlTarget::Chain { node, .. } => {
                if let Some(param) = self.node(node).and_then(|n| n.body.primary_node_param()) {
                    return self.reset_param_default(ParamRef::Node { node, param });
                }
                Ok(Outcome::default())
            }
            ControlTarget::ControlStage { stage, .. } => self.apply(Action::SetNodeBypass {
                node: stage,
                bypassed: false,
            }),
            ControlTarget::PlacementContext(id) => {
                let block = self.block(id).context("Placement missing")?;
                let default_ctx = if block.home == Home::Song {
                    ContextMode::Follow
                } else {
                    ContextMode::Own
                };
                self.apply(Action::UpdatePlacement {
                    placement: id,
                    node: None,
                    start_step: None,
                    length_steps: None,
                    phase: None,
                    offset_steps: None,
                    context: Some(default_ctx),
                    voice: None,
                })
            }
            ControlTarget::SectionValue { section, address } => {
                self.apply(Action::SetSectionValue {
                    section,
                    address,
                    value: None,
                })
            }
            ControlTarget::InstanceValue { instance, address } => {
                self.apply(Action::SetInstanceValue {
                    instance,
                    address,
                    value: None,
                })
            }
            ControlTarget::PlacementScope(id) => {
                let block = self.block(id).context("Placement missing")?;
                match block.home {
                    Home::Instance(_) => self.apply(Action::RevertSectionBlock { placement: id }),
                    Home::Section(_) | Home::Song => Ok(Outcome::default()),
                }
            }
            ControlTarget::SectionTimeSignature(section_id) => {
                self.apply(Action::SetSectionTimeSignature {
                    section: section_id,
                    time_signature: None,
                })
            }
            ControlTarget::SectionKey(section_id) => self.apply(Action::SetSectionKey {
                section: section_id,
                key: None,
            }),
            ControlTarget::LaneMute(lane) => {
                self.apply(Action::SetLaneMuted { lane, muted: false })
            }
            ControlTarget::LaneSolo(lane) => self.apply(Action::SetLaneSolo { lane, solo: false }),
            ControlTarget::PlacementOffset(id) => {
                let block = self.block(id).context("Placement missing")?;
                let cur_phase = block.phase().context("Silence block has no offset")?;
                self.commit(
                    vec![self.put_placement_clock(id, cur_phase, 0)?],
                    "Reset placement offset → 0 steps".into(),
                )
            }
            ControlTarget::PlacementPhase(id) => {
                let block = self.block(id).context("Placement missing")?;
                let cur_offset = block.offset_steps().unwrap_or(0);
                let phase = block.home.phases()[0];
                self.commit(
                    vec![self.put_placement_clock(id, phase, cur_offset)?],
                    format!("Reset placement phase → {}", phase.label()),
                )
            }
            ControlTarget::Mute(rack) => self.apply(Action::SetRackMuted { rack, muted: false }),
            ControlTarget::Solo(rack) => self.apply(Action::SetRackSolo { rack, solo: false }),
            ControlTarget::Bypass(id) | ControlTarget::Effect(id) => {
                self.apply(Action::SetEffectBypass {
                    device: id,
                    bypassed: false,
                })
            }
            ControlTarget::DuckDepth(id) => {
                let mut duck = self
                    .doc
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == id)
                    .context("Duck missing")?
                    .clone();
                duck.depth = 0.0;
                let label = format!("Reset {} depth → 0%", duck.name);
                self.commit(vec![Edit::PutDuck { duck }], label)
            }
            ControlTarget::DuckRecovery(id) => {
                let mut duck = self
                    .doc
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == id)
                    .context("Duck missing")?
                    .clone();
                duck.recovery_ms = 120.0;
                let label = format!("Reset {} recovery → 120ms", duck.name);
                self.commit(vec![Edit::PutDuck { duck }], label)
            }
            ControlTarget::Zone { rack, field } => {
                let mut voice = self
                    .voice_patch(rack)
                    .context("Voice Rack missing")?
                    .clone();
                if voice.zones.is_empty() {
                    return Ok(Outcome::default());
                }
                let zone_idx = voice.clamp_zone_index(self.rack_ui.zone_cursor);
                let zone = &mut voice.zones[zone_idx];
                let label = match field {
                    ZoneControl::LowMidi => {
                        zone.set_low_midi(0);
                        format!("Reset {} low key → C-1", zone.name)
                    }
                    ZoneControl::HighMidi => {
                        zone.set_high_midi(127);
                        format!("Reset {} high key → G9", zone.name)
                    }
                    ZoneControl::LowVel => {
                        zone.set_low_vel(0.0);
                        format!("Reset {} low vel → 0%", zone.name)
                    }
                    ZoneControl::HighVel => {
                        zone.set_high_vel(1.0);
                        format!("Reset {} high vel → 100%", zone.name)
                    }
                    ZoneControl::ChokeGroup => {
                        zone.set_choke_group(None)?;
                        format!("Reset {} choke group → None", zone.name)
                    }
                    ZoneControl::Name | ZoneControl::SamplePath => {
                        return Ok(Outcome::default());
                    }
                };
                self.commit(vec![Edit::UpdateRackVoice { id: rack, voice }], label)
            }
            ControlTarget::FilterEnvSource(id) => self.apply(Action::SetFilterEnvSource {
                device: id,
                node: None,
            }),
            ControlTarget::RackOutput(id) => self.apply(Action::SetRackOutput {
                rack: id,
                output: RackRef::Master,
            }),
            _ => Ok(Outcome::default()),
        }
    }

    /// Reorder the currently focused chain stage on `Detail::Placement` or `Detail::Lane`
    /// (`direction < 0` moves earlier toward source; `direction > 0` moves later toward output)
    /// while keeping `control_cursor` anchored on the moved stage.
    pub fn reorder_focused_chain_stage(&mut self, direction: i32) -> Result<Outcome> {
        let Some(ControlTarget::Chain { node, .. }) = self.selected_control().map(|c| c.target)
        else {
            bail!("Focus a transform stage in the chain ribbon to reorder it");
        };
        let site = self
            .outer_chain_site_for_detail()
            .context("Open a Placement or Lane detail deck to reorder its chain")?;
        self.apply(Action::ReorderChain {
            site,
            stage: node,
            direction: direction.clamp(-1, 1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudge_control_coalesces_section_value_instance_value_length_and_key() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("coalesce.json")).unwrap();
        let inst = app
            .project()
            .instances
            .iter()
            .max_by_key(|i| i.start_step)
            .expect("demo section instance")
            .clone();
        let sec_id = inst.section;
        let rack0 = RackRef::Rack(app.project().racks[0].id);
        let gain_addr = ParamRef::Out {
            rack: rack0,
            param: OutParam::Gain,
        };
        let pan_addr = ParamRef::Out {
            rack: rack0,
            param: OutParam::Pan,
        };
        app.apply(Action::SetSectionValue {
            section: sec_id,
            address: gain_addr,
            value: Some(0.5),
        })
        .unwrap();
        app.apply(Action::SetInstanceValue {
            instance: inst.id,
            address: pan_addr,
            value: Some(0.0),
        })
        .unwrap();
        app.open_section_detail(inst.id, true);

        let focus_target = |app: &mut App, pred: &dyn Fn(&ControlTarget) -> bool| {
            let idx = app
                .control_descriptors()
                .iter()
                .position(|c| pred(&c.target))
                .expect("expected section control target");
            app.control_cursor = idx;
        };

        // 1. SectionLength: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let orig_len = app.project().section(sec_id).unwrap().length_steps;
        focus_target(
            &mut app,
            &|t| matches!(t, ControlTarget::SectionLength(id) if *id == sec_id),
        );
        app.nudge_control(1, false, false).unwrap();
        app.nudge_control(1, false, true).unwrap();
        app.nudge_control(1, false, true).unwrap();
        assert!(app.project().section(sec_id).unwrap().length_steps > orig_len);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.project().section(sec_id).unwrap().length_steps,
            orig_len,
            "one Undo must revert all coalesced SectionLength nudges"
        );

        // 2. SectionKey: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let orig_key = app.project().section(sec_id).unwrap().conductor.key.clone();
        focus_target(
            &mut app,
            &|t| matches!(t, ControlTarget::SectionKey(id) if *id == sec_id),
        );
        app.nudge_control(1, false, false).unwrap();
        app.nudge_control(1, false, true).unwrap();
        app.nudge_control(1, false, true).unwrap();
        assert_ne!(
            app.project().section(sec_id).unwrap().conductor.key,
            orig_key
        );
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.project().section(sec_id).unwrap().conductor.key,
            orig_key,
            "one Undo must revert all coalesced SectionKey nudges"
        );

        // 3. SectionValue: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let read_sec_val = |app: &App| {
            app.project()
                .section(sec_id)
                .unwrap()
                .values
                .iter()
                .find(|(a, _)| *a == gain_addr)
                .map(|(_, v)| *v)
        };
        let orig_sec_val = read_sec_val(&app);
        focus_target(
            &mut app,
            &|t| matches!(t, ControlTarget::SectionValue { section, address } if *section == sec_id && *address == gain_addr),
        );
        app.nudge_control(1, false, false).unwrap();
        app.nudge_control(1, false, true).unwrap();
        app.nudge_control(1, false, true).unwrap();
        assert_ne!(read_sec_val(&app), orig_sec_val);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            read_sec_val(&app),
            orig_sec_val,
            "one Undo must revert all coalesced SectionValue nudges"
        );

        // 4. InstanceValue: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let read_inst_val = |app: &App| {
            app.project()
                .instance(inst.id)
                .unwrap()
                .values
                .iter()
                .find(|(a, _)| *a == pan_addr)
                .map(|(_, v)| *v)
        };
        let orig_inst_val = read_inst_val(&app);
        focus_target(
            &mut app,
            &|t| matches!(t, ControlTarget::InstanceValue { instance, address } if *instance == inst.id && *address == pan_addr),
        );
        app.nudge_control(1, false, false).unwrap();
        app.nudge_control(1, false, true).unwrap();
        app.nudge_control(1, false, true).unwrap();
        assert_ne!(read_inst_val(&app), orig_inst_val);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            read_inst_val(&app),
            orig_inst_val,
            "one Undo must revert all coalesced InstanceValue nudges"
        );
    }

    #[test]
    fn discrete_cycler_controls_coalesce_held_key_nudges_into_single_undo() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("cycler-coalesce.json")).unwrap();
        let inst = app
            .project()
            .instances
            .iter()
            .max_by_key(|i| i.start_step)
            .expect("demo section instance")
            .clone();
        let sec_id = inst.section;
        let pl_id = app
            .project()
            .section(sec_id)
            .and_then(|s| s.items.iter().find_map(|item| item.as_play().map(|p| p.id)))
            .unwrap_or_else(|| app.project().lanes[0].placements[0].id);

        let focus_target = |app: &mut App, pred: &dyn Fn(&ControlTarget) -> bool| {
            let idx = app
                .control_descriptors()
                .iter()
                .position(|c| pred(&c.target))
                .expect("expected control target");
            app.control_cursor = idx;
        };

        // 1. SectionTimeSignature: held-key repeats coalesce into 1 Undo step.
        app.open_section_detail(inst.id, true);
        let orig_ts = app
            .project()
            .section(sec_id)
            .unwrap()
            .conductor
            .time_signature;
        focus_target(
            &mut app,
            &|t| matches!(t, ControlTarget::SectionTimeSignature(id) if *id == sec_id),
        );
        app.nudge_control(1, false, false).unwrap();
        app.nudge_control(1, false, true).unwrap();
        app.nudge_control(1, false, true).unwrap();
        assert_ne!(
            app.project()
                .section(sec_id)
                .unwrap()
                .conductor
                .time_signature,
            orig_ts
        );
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.project()
                .section(sec_id)
                .unwrap()
                .conductor
                .time_signature,
            orig_ts,
            "one Undo must revert all coalesced SectionTimeSignature nudges"
        );

        // 2. PlacementContext & PlacementPhase: held-key repeats coalesce into 1 Undo step.
        app.open_placement(pl_id).unwrap();
        let orig_ctx = app.block(pl_id).unwrap().as_play().unwrap().context;
        focus_target(
            &mut app,
            &|t| matches!(t, ControlTarget::PlacementContext(id) if *id == pl_id),
        );
        app.nudge_control(1, false, false).unwrap();
        app.nudge_control(1, false, true).unwrap();
        let after_ctx = app.block(pl_id).unwrap().as_play().unwrap().context;
        assert_ne!(after_ctx, orig_ctx);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.block(pl_id).unwrap().as_play().unwrap().context,
            orig_ctx,
            "one Undo must revert coalesced PlacementContext nudges"
        );

        let orig_phase = app.block(pl_id).unwrap().phase().unwrap();
        focus_target(
            &mut app,
            &|t| matches!(t, ControlTarget::PlacementPhase(id) if *id == pl_id),
        );
        app.nudge_control(1, false, false).unwrap();
        app.nudge_control(1, false, true).unwrap();
        app.nudge_control(1, false, true).unwrap();
        assert_ne!(app.block(pl_id).unwrap().phase().unwrap(), orig_phase);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.block(pl_id).unwrap().phase().unwrap(),
            orig_phase,
            "one Undo must revert coalesced PlacementPhase nudges"
        );
    }
}
