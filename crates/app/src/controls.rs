//! Sound Rack, effect, lane, and placement control descriptors and edits.
mod focus;
use super::*;
use crate::live_session::{MixFlag, SwitchIntent};
use cadence_core::mixer::{normalize_duck_recovery_ms, DUCK_RECOVERY_MAX_MS, DUCK_RECOVERY_MIN_MS};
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
    Score(ScoreControl),
    /// The song harmony a lane or placement follows.
    SongHarmony(Id),
    /// One node in a placement or lane's chain, and its immediate wrap site.
    Chain {
        node: Id,
        site: crate::ChainSite,
    },
    RackOutput(Id),
    Duck {
        id: Id,
        field: Option<DuckField>,
    },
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

/// A duck is a structural mixer connection. Only its depth and recovery
/// have continuous controls, each addressed by the connection's stable ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DuckField {
    Depth,
    Recovery,
}

#[derive(Clone, Copy)]
pub(crate) enum DuckEdit {
    Set(f32),
    Reset,
    Nudge {
        direction: i8,
        coarse: bool,
        coalesce: bool,
    },
}

impl DuckField {
    const ALL: [Self; 2] = [Self::Depth, Self::Recovery];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Depth => "Depth",
            Self::Recovery => "Recovery",
        }
    }

    fn read(self, duck: &Duck) -> f32 {
        match self {
            Self::Depth => duck.depth,
            Self::Recovery => duck.recovery_ms,
        }
    }

    pub(crate) fn format(self, value: f32) -> String {
        match self {
            Self::Depth => format!("{:.0}%", value * 100.0),
            Self::Recovery => format!("{value:.0}ms"),
        }
    }

    pub(crate) fn validate(self, value: f32) -> Result<()> {
        match self {
            Self::Depth => ensure!((0.0..=1.0).contains(&value), "Duck depth must be 0..1"),
            Self::Recovery => ensure!(
                (DUCK_RECOVERY_MIN_MS..=DUCK_RECOVERY_MAX_MS).contains(&value),
                "Duck recovery must be {DUCK_RECOVERY_MIN_MS}..{DUCK_RECOVERY_MAX_MS} ms"
            ),
        }
        Ok(())
    }

    pub(crate) fn parse(self, text: &str) -> Result<f32> {
        let value = match self {
            Self::Depth => cadence_core::params::parse_percent(text)?,
            Self::Recovery => cadence_core::params::parse_ms(text)?,
        };
        self.validate(value)?;
        Ok(value)
    }

    fn nudge(self, current: f32, direction: i8, coarse: bool) -> f32 {
        let direction = f32::from(direction);
        match self {
            Self::Depth => {
                let percent = if coarse { 10.0 } else { 1.0 };
                (((current * 100.0).round() + direction * percent) / 100.0).clamp(0.0, 1.0)
            }
            Self::Recovery => {
                let ms = if coarse { 50.0 } else { 5.0 };
                (current.round() + direction * ms).clamp(DUCK_RECOVERY_MIN_MS, DUCK_RECOVERY_MAX_MS)
            }
        }
    }

    fn control(self, duck: &Duck) -> Control {
        let value = self.read(duck);
        let normalized = match self {
            Self::Depth => value,
            Self::Recovery => normalize_duck_recovery_ms(value),
        };
        Control {
            group: "DUCK",
            label: format!("{} {}", duck.name, self.label()),
            display: self.format(value),
            normalized: Some(normalized),
            target: ControlTarget::Duck {
                id: duck.id,
                field: Some(self),
            },
            controlled: false,
        }
    }

    fn summary(duck: &Duck) -> String {
        format!(
            "{} / {}",
            Self::Depth.format(duck.depth),
            Self::Recovery.format(duck.recovery_ms)
        )
    }
}

impl ControlTarget {
    /// A scoped pin and its base parameter share MIDI, links and radial address identity.
    pub(crate) fn parameter(&self) -> Option<ParamRef> {
        match self {
            Self::Param(address) | Self::Score(ScoreControl::Pin(ScorePin { address, .. })) => {
                Some(*address)
            }
            _ => None,
        }
    }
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

impl Control {
    fn text(group: &'static str, label: &str, display: String, target: ControlTarget) -> Self {
        Self {
            group,
            label: label.into(),
            display,
            normalized: None,
            target,
            controlled: false,
        }
    }

    fn parameter(
        app: &App,
        address: ParamRef,
        group: &'static str,
        label: impl Into<String>,
    ) -> Self {
        let (display, normalized) = app.parameter_readout(address);
        Self {
            group,
            label: label.into(),
            display,
            normalized,
            target: ControlTarget::Param(address),
            controlled: app.param_is_controlled(address),
        }
    }
}

#[derive(Clone, Copy)]
enum LinkOwner {
    Rack(RackRef),
    Effect(Id),
}

impl LinkOwner {
    /// Macro and modulation links agree on which rack or insert owns a target.
    fn label(self, app: &App, address: ParamRef, modulation: Option<&str>) -> Option<String> {
        let label = match (self, address) {
            (Self::Effect(id), ParamRef::Effect { device, param }) if id == device => {
                param.label().into()
            }
            (Self::Rack(owner), ParamRef::Out { rack, param }) if owner == rack => {
                return Some(match modulation {
                    None => format!("Out {}", param.label()),
                    Some(_) => match param {
                        OutParam::Pan => "Pan shape".into(),
                        OutParam::Gain => "Level shape".into(),
                    },
                });
            }
            (Self::Rack(owner), ParamRef::Send { rack, target }) if owner == rack => {
                return Some(format!("Send → {}", app.rack_name(RackRef::Rack(target))));
            }
            (Self::Rack(owner), address) => {
                let (rack, param) = address
                    .as_voice()
                    .filter(|(rack, _)| owner.id() == Some(*rack))?;
                app.format_voice_param_short(rack, param)
            }
            (Self::Effect(_), _) => return None,
        };
        Some(match modulation {
            Some(name) => format!("Mod · {name} · {label}"),
            None => label,
        })
    }

    fn push_modulations(self, app: &App, result: &mut Vec<Control>) {
        for link in &app.project().modulations {
            if let Some(label) = self.label(app, link.target, Some(link.name.as_str())) {
                result.push(Control::text(
                    "LINKS",
                    &label,
                    app.node(link.node)
                        .map_or_else(|| "Missing".into(), Node::display_name),
                    ControlTarget::ModulationLink {
                        id: link.id,
                        node: link.node,
                    },
                ));
            }
        }
    }

    fn push_macros(self, app: &App, result: &mut Vec<Control>) {
        let mut macros: Vec<_> = app.project().macros.iter().collect();
        macros.sort_by_key(|m| m.index);
        for mac in macros {
            for (index, binding) in mac.bindings.iter().enumerate() {
                if let Some(label) = self.label(app, binding.target, None) {
                    result.push(app.macro_binding_link_control(mac, index, binding, &label));
                }
            }
        }
    }
}

impl App {
    pub fn rack_name(&self, rack: RackRef) -> &str {
        self.project().rack_name(rack).unwrap_or("Missing")
    }

    pub fn all_racks(&self) -> Vec<RackRef> {
        workspace::mixer::strips(self.project())
            .map(|rack| rack.rack_ref())
            .collect()
    }

    pub(crate) fn rack_send_targets(&self, id: Id) -> Vec<(Id, Option<f32>)> {
        workspace::mixer::send_targets(self.project(), id)
    }

    pub fn mixer_slots_for(&self, rack: RackRef) -> Vec<MixerSlot> {
        workspace::mixer::slots(self.project(), rack)
    }

    /// Human-readable status readout for the currently focused Mixer strip row.
    pub(crate) fn mixer_slot_status(&self) -> String {
        let rack_ref = self.selected_rack();
        let name = self.rack_name(rack_ref);
        match self.mixer_ui().slot() {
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
                    .project()
                    .ducks
                    .iter()
                    .filter(|d| d.target == rack_ref)
                    .nth(idx)
                {
                    format!("{name} · Duck {} {}", duck.name, DuckField::summary(duck))
                } else {
                    format!("{name} · Duck {}", idx + 1)
                }
            }
        }
    }

    pub(crate) fn rack_chain(&self, rack: RackRef) -> &[EffectDevice] {
        self.project().rack_chain(rack).unwrap_or(&[])
    }

    /// Return the Effect device ID at `slot` inside `rack`'s post-fader FX chain, if present.
    pub fn rack_effect_id(&self, rack: RackRef, slot: usize) -> Option<Id> {
        self.rack_chain(rack).get(slot).map(|d| d.id)
    }

    pub(crate) fn mixer_focused_insert(&self, idx: usize) -> Option<Id> {
        self.rack_chain(self.selected_rack()).get(idx).map(|d| d.id)
    }

    pub(crate) fn mixer_focused_send(&self, idx: usize) -> Option<(Id, Id)> {
        let RackRef::Rack(rack_id) = self.selected_rack() else {
            return None;
        };
        let (target, _) = self.rack_send_targets(rack_id).get(idx).copied()?;
        Some((rack_id, target))
    }

    pub(crate) fn mixer_focused_duck(&self, idx: usize) -> Option<Id> {
        self.project()
            .ducks
            .iter()
            .filter(|d| d.target == self.selected_rack())
            .nth(idx)
            .map(|d| d.id)
    }

    /// All project nodes eligible as a Filter rhythmic envelope trigger source,
    /// matching `Project::validate()` and `Action::SetFilterEnvSource` (all non-Degree nodes).
    pub(crate) fn filter_env_node_candidates(&self) -> Vec<Id> {
        let project = self.project();
        let counts = project.pointer_counts();
        project
            .nodes
            .iter()
            .filter(|n| crate::workspace::is_bank_material(n, &counts))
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
        self.project().device(id)
    }

    pub(super) fn out_strip(&self, rack: RackRef) -> Option<&cadence_core::mixer::OutStrip> {
        self.project().rack_out(rack)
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
            .selected_placement()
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
        for item in self.project().sheet_items() {
            if item.lane() == lane_id {
                if let Some(pl) = item.as_play() {
                    return Some((ChainSite::Placement(pl.id), pl.node));
                }
            }
        }
        None
    }

    /// Outer chain site for the currently selected placement or lane.
    pub(crate) fn outer_chain_site_for_detail(&self) -> Option<ChainSite> {
        if let Some(pid) = self
            .selected_placement()
            .filter(|&id| self.placement(id).is_some())
        {
            return Some(ChainSite::Placement(pid));
        }
        self.selected_lane()
            .and_then(|id| self.lane_representative_chain(id).map(|(site, _)| site))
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
        let project = self.project();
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

    /// Push all parameter, bypass, modulation link, macro binding, and routing descriptors for
    /// stereo insert effect `id` (shared by standalone `Detail::Effect` and inline Sound Rack FX).
    pub(crate) fn push_effect_controls(&self, id: Id, result: &mut Vec<Control>) {
        let text = Control::text;
        let Some((owner, device)) = self.effect(id) else {
            return;
        };
        let filter = match &device.kind {
            cadence_core::mixer::EffectKind::Filter(filter) => Some(filter),
            _ => None,
        };
        let custom = filter.and_then(|filter| filter.env_node_id);
        for &param in device.params() {
            if param == EffectParam::EnvPattern && filter.is_some() {
                let source = match custom {
                    Some(id) => self.node(id).map_or_else(
                        || format!("Node #{id}"),
                        |node| format!("Node: {}", node.display_name()),
                    ),
                    None => "Groove Bank".into(),
                };
                result.push(text(
                    "ENVELOPE",
                    "Source",
                    source,
                    ControlTarget::FilterEnvSource(id),
                ));
            }
            let group = match param {
                EffectParam::EnvPattern | EffectParam::EnvAmount | EffectParam::EnvDecay => {
                    "ENVELOPE"
                }
                _ if filter.is_some() => "FILTER",
                _ => "EFFECT",
            };
            let address = ParamRef::Effect { device: id, param };
            let mut control = Control::parameter(self, address, group, param.label());
            if param == EffectParam::EnvPattern && custom.is_some() {
                control.display.push_str(" (bank)");
            }
            result.push(control);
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
        let links = LinkOwner::Effect(id);
        links.push_modulations(self, result);
        links.push_macros(self, result);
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
            let address = ParamRef::RackMod {
                rack: rack_ref,
                modulator: mod_id,
                param,
            };
            result.push(Control::parameter(self, address, group, param.label()));
        }
        for link in rack_obj.mod_links.iter().filter(|l| l.from_mod == mod_id) {
            let address = ParamRef::RackModLink {
                rack: rack_ref,
                link: link.id,
            };
            let label =
                crate::links_ui::format_rack_mod_target(self.project(), rack_ref, link.target);
            result.push(Control::parameter(self, address, "LINKS", label));
        }
    }

    pub fn control_descriptors(&self) -> Vec<Control> {
        self.control_descriptors_for(self.detail())
    }

    /// The controls an object deck shows for its target.
    pub fn control_descriptors_for(&self, detail: Detail) -> Vec<Control> {
        self.control_descriptors_with_rack_ui(detail, None)
    }

    pub(crate) fn control_descriptors_with_rack_ui(
        &self,
        detail: Detail,
        tile_ui: Option<&crate::RackUiState>,
    ) -> Vec<Control> {
        let text = Control::text;
        let mut result = Vec::new();
        match detail {
            Detail::Rack(rack_ref) => {
                let chain_focus = tile_ui
                    .map_or_else(|| self.rack_chain_focus(rack_ref), RackUiState::chain_focus);
                match chain_focus {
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
                        let rack_ui = tile_ui.unwrap_or_else(|| self.rack_ui_for(id));
                        let zone_idx = patch.clamp_zone_index(rack_ui.zone_cursor);
                        let push_param =
                            |result: &mut Vec<Control>,
                             group: &'static str,
                             label: String,
                             target: InstrumentParam| {
                                result.push(Control::parameter(
                                    self,
                                    ParamRef::from_voice(id, target),
                                    group,
                                    label,
                                ));
                            };
                        let push_cable =
                            |result: &mut Vec<Control>, zone: &RackZone, cable: u16, group| {
                                if let Some(connection) = zone.cable(cable) {
                                    let name = |module| {
                                        zone.module(module).map_or_else(
                                            || format!("m{module}"),
                                            |item| item.name.clone(),
                                        )
                                    };
                                    let label = format!(
                                        "{} → {}.{}",
                                        name(connection.from_module),
                                        name(connection.to_module),
                                        connection.to_port.slug()
                                    );
                                    push_param(
                                        result,
                                        group,
                                        label,
                                        InstrumentParam::Cable {
                                            zone: zone.id,
                                            cable,
                                        },
                                    );
                                }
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
                                    push_cable(result, zone, cid, "PATCH");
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
                                        push_cable(&mut result, zone, cid, "CABLE");
                                    }
                                    if let Some(mod_id) = rack_ui.patchbay_module(zone) {
                                        push_module_controls(&mut result, zone, mod_id);
                                    }
                                }
                            }
                            RackTab::Zones => {
                                if let Some(zone) = patch.zones.get(zone_idx) {
                                    result.extend(self.zone_control_descriptors(id, zone));
                                }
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
                    for &param in OutParam::ALL {
                        let address = ParamRef::Out {
                            rack: rack_ref,
                            param,
                        };
                        result.push(Control::parameter(self, address, "OUT", param.label()));
                    }
                    result.push(text(
                        "OUT",
                        "Mute",
                        if self.flags().rack_muted(rack_ref) {
                            "Muted"
                        } else {
                            "Off"
                        }
                        .into(),
                        ControlTarget::Mute(rack_ref),
                    ));
                    if rack_obj.role().can_solo() {
                        result.push(text(
                            "OUT",
                            "Solo",
                            if self.flags().rack_solo(rack_ref) {
                                "Solo"
                            } else {
                                "Off"
                            }
                            .into(),
                            ControlTarget::Solo(rack_ref),
                        ));
                    }
                    if let RackRef::Rack(id) = rack_ref {
                        let output_target = if rack_obj.role().can_route_to_bus() {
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
                        for (target, _) in self.rack_send_targets(id) {
                            let address = ParamRef::Send {
                                rack: rack_ref,
                                target,
                            };
                            let label = format!("Send → {}", self.rack_name(RackRef::Rack(target)));
                            result.push(Control::parameter(self, address, "SENDS", label));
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

                    let links = LinkOwner::Rack(rack_ref);
                    links.push_macros(self, &mut result);
                    links.push_modulations(self, &mut result);
                    for d in self.project().ducks.iter().filter(|d| d.target == rack_ref) {
                        let src_name = self
                            .lane(d.source_lane)
                            .map_or("Missing", |l| l.name.as_str());
                        result.push(text(
                            "DUCK",
                            &format!("{} ← {src_name}", d.name),
                            DuckField::summary(d),
                            ControlTarget::Duck {
                                id: d.id,
                                field: None,
                            },
                        ));
                        result.extend(DuckField::ALL.map(|field| field.control(d)));
                    }
                }
            }
            Detail::Effect(id) => {
                self.push_effect_controls(id, &mut result);
            }
            Detail::Orbit(_) | Detail::None => {}
        }
        result
    }

    pub(crate) fn format_context_mode(&self, context: ContextMode) -> String {
        match context {
            ContextMode::Follow => "Follow (by time)".into(),
            ContextMode::Own => "Own (section)".into(),
            ContextMode::Instance(inst_id) => {
                let project = self.project();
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
        let mut instances: Vec<&SectionInstance> = self.project().instances.iter().collect();
        instances.sort_by_key(|i| i.start_step);
        for inst in instances {
            out.push(ContextMode::Instance(inst.id));
        }
        out
    }

    pub(crate) fn format_placement_starts(&self, start_step: i32, home: Home) -> String {
        let project = self.project();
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
        self.control_descriptors()
            .into_iter()
            .nth(self.control_cursor())
    }
    pub(crate) fn nudge_control(
        &mut self,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        let Some(control) = self.selected_control() else {
            return Ok(Outcome::default());
        };
        self.nudge_control_target(control.target, direction, coarse, coalesce)
    }

    pub(crate) fn nudge_control_target(
        &mut self,
        target: ControlTarget,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        match target {
            ControlTarget::Param(address) => self.nudge_param(address, direction, coarse, coalesce),
            ControlTarget::Chain { node, .. } => {
                self.nudge_node_parameter(node, direction, coarse, coalesce)
            }
            ControlTarget::ControlStage { stage, .. } => {
                let bypassed = self.node(stage).is_some_and(|n| n.body.is_bypassed());
                self.apply(Request::MaterialBypass {
                    node: stage,
                    bypassed: !bypassed,
                })
            }
            ControlTarget::Score(target) => {
                self.nudge_score_control(target, direction, coarse, coalesce)
            }
            ControlTarget::Mute(rack) => self.apply(Request::RackSwitch(
                rack,
                MixFlag::Mute,
                SwitchIntent::Toggle,
            )),
            ControlTarget::Solo(rack) => self.apply(Request::RackSwitch(
                rack,
                MixFlag::Solo,
                SwitchIntent::Toggle,
            )),
            ControlTarget::LaneMute(lane) => self.apply(Request::LaneSwitch(
                lane,
                MixFlag::Mute,
                SwitchIntent::Toggle,
            )),
            ControlTarget::LaneSolo(lane) => self.apply(Request::LaneSwitch(
                lane,
                MixFlag::Solo,
                SwitchIntent::Toggle,
            )),
            ControlTarget::Bypass(id) | ControlTarget::Effect(id) => self.toggle_effect_bypass(id),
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
                self.set_selected_rack(next_rack);
                Ok(out)
            }
            ControlTarget::EffectSlot(id) => {
                self.reorder_effect_in_rack(id, if direction >= 0 { 1 } else { -1 })
            }
            ControlTarget::Duck {
                id,
                field: Some(field),
            } => self.edit_duck_field(
                id,
                field,
                DuckEdit::Nudge {
                    direction,
                    coarse,
                    coalesce,
                },
            ),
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
            self.set_status(if delta < 0 {
                "Effect is already first in chain"
            } else {
                "Effect is already last in chain"
            });
            return Ok(Outcome::default());
        }
        let out = self.apply(Action::MoveEffect {
            device,
            rack: owner,
            position: next,
        })?;
        if matches!(self.detail(), Detail::Rack(_)) {
            if let Some(new_idx) = self
                .control_descriptors()
                .iter()
                .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == device))
            {
                self.set_control_cursor(new_idx);
            }
        }
        if self.mixer_canvas_focused() && self.selected_rack() == owner {
            self.set_mixer_slot(MixerSlot::Insert(next));
        }
        Ok(out)
    }

    pub(super) fn cycle_rack_output(&mut self, id: Id, direction: i8) -> Result<Outcome> {
        let Some(r) = self.rack(id) else {
            return Ok(Outcome::default());
        };
        let current = r.out.output;
        let targets = cadence_core::mixer::valid_output_targets(&self.project().racks, id);
        if targets.len() <= 1 {
            return Ok(Outcome::default());
        }
        let pos = targets.iter().position(|&t| t == current).unwrap_or(0) as isize;
        let step = if direction >= 0 { 1 } else { -1 };
        let next_idx = (pos + step).rem_euclid(targets.len() as isize) as usize;
        let output = targets[next_idx];
        self.apply(Action::SetRackOutput { rack: id, output })
    }

    fn duck(&self, id: Id) -> Result<&Duck> {
        self.project()
            .ducks
            .iter()
            .find(|duck| duck.id == id)
            .context("Duck missing")
    }

    pub(crate) fn duck_control(&self, id: Id, field: DuckField) -> Result<Control> {
        Ok(field.control(self.duck(id)?))
    }

    pub(crate) fn reset_duck_depth(&mut self, id: Id) -> Result<Outcome> {
        self.edit_duck_field(id, DuckField::Depth, DuckEdit::Reset)
    }

    pub(crate) fn edit_duck_field(
        &mut self,
        id: Id,
        field: DuckField,
        edit: DuckEdit,
    ) -> Result<Outcome> {
        let mut duck = self.duck(id)?.clone();
        let value = match edit {
            DuckEdit::Set(value) => value,
            DuckEdit::Reset => match field {
                DuckField::Depth => 0.0,
                DuckField::Recovery => 120.0,
            },
            DuckEdit::Nudge {
                direction, coarse, ..
            } => field.nudge(field.read(&duck), direction, coarse),
        };
        match field {
            DuckField::Depth => duck.depth = value,
            DuckField::Recovery => duck.recovery_ms = value,
        }
        let prefix = if matches!(edit, DuckEdit::Reset) {
            "Reset "
        } else {
            ""
        };
        let label = format!(
            "{prefix}{} {} → {}",
            duck.name,
            field.label().to_ascii_lowercase(),
            field.format(value)
        );
        let changes = vec![Edit::PutDuck { duck }];
        match edit {
            DuckEdit::Nudge { coalesce, .. } => self.apply(Write::Gesture(
                changes,
                label,
                document::CoalesceKey::DuckField(id, field),
                coalesce,
            )),
            DuckEdit::Set(_) | DuckEdit::Reset => self.apply(Write::Project(changes, label)),
        }
    }

    /// Reset the currently focused object-deck control to its default value (`0` or `Alt+Click`).
    pub(crate) fn reset_focused_control(&mut self) -> Result<Outcome> {
        let Some(control) = self.selected_control() else {
            return Ok(Outcome::default());
        };
        match control.target {
            ControlTarget::Param(address) => self.reset_param_default(address),
            ControlTarget::Chain { node, .. } => {
                if let Some(address) = self.primary_node_address(node) {
                    return self.reset_param_default(address);
                }
                Ok(Outcome::default())
            }
            ControlTarget::ControlStage { stage, .. } => self.apply(Request::MaterialBypass {
                node: stage,
                bypassed: false,
            }),
            ControlTarget::Score(target) => self.reset_score_control(target),
            ControlTarget::LaneMute(lane) => self.apply(Request::LaneSwitch(
                lane,
                MixFlag::Mute,
                SwitchIntent::Set(false),
            )),
            ControlTarget::LaneSolo(lane) => self.apply(Request::LaneSwitch(
                lane,
                MixFlag::Solo,
                SwitchIntent::Set(false),
            )),
            ControlTarget::Mute(rack) => self.apply(Request::RackSwitch(
                rack,
                MixFlag::Mute,
                SwitchIntent::Set(false),
            )),
            ControlTarget::Solo(rack) => self.apply(Request::RackSwitch(
                rack,
                MixFlag::Solo,
                SwitchIntent::Set(false),
            )),
            ControlTarget::Bypass(id) | ControlTarget::Effect(id) => {
                self.apply(Action::SetEffectBypass {
                    device: id,
                    bypassed: false,
                })
            }
            ControlTarget::Duck {
                id,
                field: Some(field),
            } => self.edit_duck_field(id, field, DuckEdit::Reset),
            ControlTarget::Zone { rack, field } => {
                let mut voice = self
                    .voice_patch(rack)
                    .context("Voice Rack missing")?
                    .clone();
                if voice.zones.is_empty() {
                    return Ok(Outcome::default());
                }
                let zone_idx = self.active_zone_index(rack, &voice);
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
                self.apply(Write::Project(
                    vec![Edit::UpdateRackVoice { id: rack, voice }],
                    label,
                ))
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
        let res = self.apply(Action::ReorderChain {
            site,
            stage: node,
            direction: direction.clamp(-1, 1),
        });
        self.sync_viewports();
        res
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
        // 1. SectionLength: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let orig_len = app.project().section(sec_id).unwrap().length_steps;
        let len_target = ControlTarget::Score(ScoreControl::SectionLength(sec_id));
        app.nudge_control_target(len_target.clone(), 1, false, false)
            .unwrap();
        app.nudge_control_target(len_target.clone(), 1, false, true)
            .unwrap();
        app.nudge_control_target(len_target, 1, false, true)
            .unwrap();
        assert!(app.project().section(sec_id).unwrap().length_steps > orig_len);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.project().section(sec_id).unwrap().length_steps,
            orig_len,
            "one Undo must revert all coalesced SectionLength nudges"
        );

        // 2. SectionKey: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let orig_key = app.project().section(sec_id).unwrap().conductor.key.clone();
        let key_target = ControlTarget::Score(ScoreControl::SectionKey(sec_id));
        app.nudge_control_target(key_target.clone(), 1, false, false)
            .unwrap();
        app.nudge_control_target(key_target.clone(), 1, false, true)
            .unwrap();
        app.nudge_control_target(key_target, 1, false, true)
            .unwrap();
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
        let sec_val_target =
            ControlTarget::Score(ScoreControl::Pin(ScorePin::section(sec_id, gain_addr)));
        app.nudge_control_target(sec_val_target.clone(), 1, false, false)
            .unwrap();
        app.nudge_control_target(sec_val_target.clone(), 1, false, true)
            .unwrap();
        app.nudge_control_target(sec_val_target, 1, false, true)
            .unwrap();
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
        let inst_val_target =
            ControlTarget::Score(ScoreControl::Pin(ScorePin::instance(inst.id, pan_addr)));
        app.nudge_control_target(inst_val_target.clone(), 1, false, false)
            .unwrap();
        app.nudge_control_target(inst_val_target.clone(), 1, false, true)
            .unwrap();
        app.nudge_control_target(inst_val_target, 1, false, true)
            .unwrap();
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

        // 1. SectionTimeSignature: held-key repeats coalesce into 1 Undo step.
        let orig_ts = app
            .project()
            .section(sec_id)
            .unwrap()
            .conductor
            .time_signature;
        let ts_target = ControlTarget::Score(ScoreControl::SectionTimeSignature(sec_id));
        app.nudge_control_target(ts_target.clone(), 1, false, false)
            .unwrap();
        app.nudge_control_target(ts_target.clone(), 1, false, true)
            .unwrap();
        app.nudge_control_target(ts_target, 1, false, true).unwrap();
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
        let orig_ctx = app.block(pl_id).unwrap().as_play().unwrap().context;
        let ctx_target = ControlTarget::Score(ScoreControl::PlacementContext(pl_id));
        app.nudge_control_target(ctx_target.clone(), 1, false, false)
            .unwrap();
        app.nudge_control_target(ctx_target, 1, false, true)
            .unwrap();
        let after_ctx = app.block(pl_id).unwrap().as_play().unwrap().context;
        assert_ne!(after_ctx, orig_ctx);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.block(pl_id).unwrap().as_play().unwrap().context,
            orig_ctx,
            "one Undo must revert coalesced PlacementContext nudges"
        );

        let orig_phase = app.block(pl_id).unwrap().phase().unwrap();
        let phase_target = ControlTarget::Score(ScoreControl::PlacementPhase(pl_id));
        app.nudge_control_target(phase_target.clone(), 1, false, false)
            .unwrap();
        app.nudge_control_target(phase_target.clone(), 1, false, true)
            .unwrap();
        app.nudge_control_target(phase_target, 1, false, true)
            .unwrap();
        assert_ne!(app.block(pl_id).unwrap().phase().unwrap(), orig_phase);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.block(pl_id).unwrap().phase().unwrap(),
            orig_phase,
            "one Undo must revert coalesced PlacementPhase nudges"
        );
    }
}
