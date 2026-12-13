//! Sound Rack, effect, lane, and placement control descriptors and edits.
mod focus;
use super::*;
use cadence_core::mixer::{normalize_duck_recovery_ms, DUCK_RECOVERY_MAX_MS, DUCK_RECOVERY_MIN_MS};
use cadence_core::params::{resolve_control_for_rack, ControlResolveError};

#[derive(Clone, Debug, PartialEq)]
pub enum ControlTarget {
    Param(ParamRef),
    Mute(RackRef),
    Solo(RackRef),
    Effect(Id),
    EffectRack(Id),
    EffectSlot(Id),
    Bypass(Id),
    FilterEnvSource(Id),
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
        zone: u16,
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
    pub(crate) fn steppable(&self) -> bool {
        self.parameter().is_some()
            || matches!(
                self,
                Self::Mute(_)
                    | Self::Solo(_)
                    | Self::Bypass(_)
                    | Self::FilterEnvSource(_)
                    | Self::RackOutput(_)
                    | Self::EffectRack(_)
                    | Self::EffectSlot(_)
                    | Self::Duck { field: Some(_), .. }
            )
            || matches!(
                self,
                Self::Zone { field, .. }
                    if !matches!(
                        field,
                        crate::ZoneControl::Name | crate::ZoneControl::SamplePath
                    )
            )
    }
    pub(crate) fn is_chain_item(&self) -> bool {
        matches!(
            self,
            Self::ControlStage { .. }
                | Self::Effect(_)
                | Self::Duck { field: None, .. }
                | Self::ModulationLink { .. }
                | Self::MacroBinding { .. }
                | Self::Param(ParamRef::Song {
                    slot: crate::ConductorSlotParam::Feel,
                })
        )
    }
    pub(crate) fn parameter(&self) -> Option<ParamRef> {
        match self {
            Self::Param(address) => Some(*address),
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

    pub(crate) fn parameter(
        parameters: &Parameters<'_>,
        address: ParamRef,
        group: &'static str,
        label: impl Into<String>,
    ) -> Self {
        let (display, normalized) = parameters.parameter_readout(address);
        Self {
            group,
            label: label.into(),
            display,
            normalized,
            target: ControlTarget::Param(address),
            controlled: parameters.param_is_controlled(address),
        }
    }
}

/// An immutable view of the current control surface. Selection and rendering
/// read the same descriptors. There is no access to a controller or publisher.
#[derive(Clone, Copy)]
pub struct Controls<'a> {
    workspace: &'a workspace::Workspace,
    parameters: Parameters<'a>,
    flags: &'a LiveFlags,
}

impl<'a> Controls<'a> {
    pub(crate) fn new(
        workspace: &'a workspace::Workspace,
        parameters: Parameters<'a>,
        flags: &'a LiveFlags,
    ) -> Self {
        Self {
            workspace,
            parameters,
            flags,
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
    fn label(
        self,
        controls: &Controls<'_>,
        address: ParamRef,
        modulation: Option<&str>,
    ) -> Option<String> {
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
                return Some(format!(
                    "Send → {}",
                    workspace::mixer::label(controls.parameters.project(), RackRef::Rack(target))
                ));
            }
            (Self::Rack(owner), address) => {
                let (rack, param) = address
                    .as_voice()
                    .filter(|(rack, _)| owner.id() == Some(*rack))?;
                crate::links_ui::format_voice_param_short(
                    controls.parameters.project(),
                    rack,
                    param,
                )
            }
            (Self::Effect(_), _) => return None,
        };
        Some(match modulation {
            Some(name) => format!("Mod · {name} · {label}"),
            None => label,
        })
    }

    fn push_modulations(self, controls: &Controls<'_>, result: &mut Vec<Control>) {
        for link in &controls.parameters.project().modulations {
            if let Some(label) = self.label(controls, link.target, Some(link.name.as_str())) {
                result.push(Control::text(
                    "LINKS",
                    &label,
                    controls
                        .parameters
                        .project()
                        .node(link.node)
                        .map_or_else(|| "Missing".into(), Node::display_name),
                    ControlTarget::ModulationLink {
                        id: link.id,
                        node: link.node,
                    },
                ));
            }
        }
    }

    fn push_macros(self, controls: &Controls<'_>, result: &mut Vec<Control>) {
        let mut macros: Vec<_> = controls.parameters.project().macros.iter().collect();
        macros.sort_by_key(|m| m.index);
        for mac in macros {
            for (index, binding) in mac.bindings.iter().enumerate() {
                if let Some(label) = self.label(controls, binding.target, None) {
                    result.push(controls.macro_binding_link_control(mac, index, binding, &label));
                }
            }
        }
    }
}

pub(crate) fn context_mode_candidates(project: &Project, home: Home) -> Vec<ContextMode> {
    let mut out = Vec::new();
    out.push(ContextMode::Follow);
    if home != Home::Song {
        out.push(ContextMode::Own);
    }
    let mut instances: Vec<&SectionInstance> = project.instances.iter().collect();
    instances.sort_by_key(|i| i.start_step);
    for inst in instances {
        out.push(ContextMode::Instance(inst.id));
    }
    out
}

impl crate::workspace::Workspace {
    /// Human-readable status readout for the currently focused Mixer strip row.
    pub(crate) fn mixer_slot_status(&self, project: &Project) -> String {
        let rack_name = |rack| workspace::mixer::label(project, rack);
        let rack_ref = self.selection().rack();
        let name = rack_name(rack_ref);
        match self.mixer().slot() {
            MixerSlot::Fader => {
                let db = project.rack_out(rack_ref).map_or_else(
                    || "0.0 dB".into(),
                    |s| cadence_core::dsp::format_gain_db(s.gain),
                );
                format!("{name} · Fader {db}")
            }
            MixerSlot::Pan => {
                let pan = project
                    .rack_out(rack_ref)
                    .map_or_else(|| "C".into(), |s| cadence_core::params::format_pan(s.pan));
                format!("{name} · Pan {pan}")
            }
            MixerSlot::Insert(idx) => {
                if let Some(dev) = project
                    .rack_chain(rack_ref)
                    .and_then(|chain| chain.get(idx))
                {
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
                    if let Some((target, explicit)) = workspace::mixer::send_targets(project, id)
                        .get(idx)
                        .copied()
                    {
                        let dst = rack_name(RackRef::Rack(target));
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
                    RackRef::Rack(id) => project
                        .rack(id)
                        .map_or_else(|| "Master".into(), |r| rack_name(r.out.output).into()),
                };
                format!("{name} · Output → {dst}")
            }
            MixerSlot::Duck(idx) => {
                if let Some(duck) = project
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

    pub(crate) fn mixer_focused_insert(&self, project: &Project, idx: usize) -> Option<Id> {
        project
            .rack_chain(self.selection().rack())?
            .get(idx)
            .map(|device| device.id)
    }

    pub(crate) fn mixer_focused_send(&self, project: &Project, idx: usize) -> Option<(Id, Id)> {
        let rack = self.selection().rack().id()?;
        let (target, _) = workspace::mixer::send_targets(project, rack)
            .get(idx)
            .copied()?;
        Some((rack, target))
    }

    pub(crate) fn mixer_focused_duck(&self, project: &Project, idx: usize) -> Option<Id> {
        project
            .ducks
            .iter()
            .filter(|d| d.target == self.selection().rack())
            .nth(idx)
            .map(|d| d.id)
    }
}

impl Document {
    /// All project nodes eligible as a Filter rhythmic envelope trigger source,
    /// matching `Project::validate()` and `RackOp::SetFilterEnvSource` (all non-Degree nodes).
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

    pub(super) fn effect_edit(
        &self,
        id: Id,
        edit: impl FnOnce(&mut EffectDevice) -> Result<()>,
    ) -> Result<Edit> {
        let (_, prev) = self
            .authored_project()
            .device(id)
            .context("Effect missing")?;
        let mut next = prev.clone();
        edit(&mut next)?;
        Ok(Edit::UpdateEffect {
            device: id,
            name: (next.name != prev.name).then_some(next.name),
            bypassed: (next.bypassed != prev.bypassed).then_some(next.bypassed),
            kind: (next.kind != prev.kind).then_some(next.kind),
        })
    }
}

impl workspace::Workspace {
    pub(crate) fn lane_representative_chain(
        &self,
        project: &Project,
        lane_id: Id,
    ) -> Option<(ChainSite, Id)> {
        if let Some((_, place)) = self
            .selection()
            .placement()
            .and_then(|id| project.any_placement(id))
            .filter(|(owner, _)| *owner == lane_id)
        {
            return Some((ChainSite::Placement(place.id), place.node));
        }
        let lane = project.lane(lane_id)?;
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
        for item in project.sheet_items() {
            if item.lane() == lane_id {
                if let Some(pl) = item.as_play() {
                    return Some((ChainSite::Placement(pl.id), pl.node));
                }
            }
        }
        None
    }

    /// Outer chain site for the currently selected placement or lane.
    pub(crate) fn outer_chain_site_for_detail(&self, project: &Project) -> Option<ChainSite> {
        if let Some(pid) = self
            .selection()
            .placement()
            .filter(|&id| project.any_placement(id).is_some())
        {
            return Some(ChainSite::Placement(pid));
        }
        self.selection().lane().and_then(|id| {
            self.lane_representative_chain(project, id)
                .map(|(site, _)| site)
        })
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

/// Collect all `TransformOp::Control` stages reachable from lanes naming `rack_id`
/// (across base definitions and active scoped `node_overrides`), recording lane provenance
/// so duplicate `Control · <target>` rows can be disambiguated.
pub(crate) fn rack_control_stages(project: &Project, rack_id: Id) -> Vec<RackControlStage> {
    let mut by_stage: std::collections::BTreeMap<Id, RackControlStage> =
        std::collections::BTreeMap::new();
    let scopes = project.active_override_scopes();
    let options = cadence_core::material::DagWalkOptions {
        include_bypassed: true,
        follow_all_sides: false,
    };
    for lane in project.lanes.iter().filter(|l| l.rack == rack_id) {
        let roots = project.lane_root_nodes(lane);
        for &scope in &scopes {
            project.visit_note_dag_in(roots.iter().copied(), scope, options, |node| {
                if let NodeBody::Apply {
                    op: TransformOp::Control { target },
                    bypassed,
                    side,
                    ..
                } = &node.body
                {
                    if let Some(&curve_id) = side.first() {
                        let entry = by_stage.entry(node.id).or_insert_with(|| RackControlStage {
                            stage_id: node.id,
                            target_name: target.clone(),
                            curve_id,
                            bypassed: *bypassed,
                            lane_names: Vec::new(),
                        });
                        if !entry.lane_names.contains(&lane.name) {
                            entry.lane_names.push(lane.name.clone());
                        }
                    }
                }
                std::ops::ControlFlow::Continue(())
            });
        }
    }
    by_stage.into_values().collect()
}

/// Push all parameter, bypass, modulation link, macro binding, and routing descriptors for
/// stereo insert effect `id` (shared by standalone `Detail::Effect` and inline Sound Rack FX).
impl Controls<'_> {
    pub(crate) fn push_effect_controls(&self, id: Id, result: &mut Vec<Control>) {
        let text = Control::text;
        let Some((owner, device)) = self.parameters.project().device(id) else {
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
                    Some(id) => self.parameters.project().node(id).map_or_else(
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
            let mut control = Control::parameter(&self.parameters, address, group, param.label());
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
        let owner_chain = self
            .parameters
            .project()
            .rack_chain(owner)
            .unwrap_or_default();
        let slot = owner_chain.iter().position(|d| d.id == id).unwrap_or(0);
        result.push(text(
            "ROUTING",
            "Rack",
            workspace::mixer::label(self.parameters.project(), owner).into(),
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
        let Some(rack_obj) = self.parameters.project().rack_ref(rack_ref) else {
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
            result.push(Control::parameter(
                &self.parameters,
                address,
                group,
                param.label(),
            ));
        }
        for link in rack_obj.mod_links.iter().filter(|l| l.from_mod == mod_id) {
            let address = ParamRef::RackModLink {
                rack: rack_ref,
                link: link.id,
            };
            let label = crate::links_ui::format_rack_mod_target(
                self.parameters.project(),
                rack_ref,
                link.target,
            );
            result.push(Control::parameter(
                &self.parameters,
                address,
                "LINKS",
                label,
            ));
        }
    }

    pub fn rows(&self) -> Vec<Control> {
        self.for_detail(self.workspace.detail())
    }

    /// The controls an object deck shows for its target.
    pub fn for_detail(&self, detail: Detail) -> Vec<Control> {
        self.for_rack_ui(detail, None)
    }

    pub(crate) fn for_rack_ui(
        &self,
        detail: Detail,
        tile_ui: Option<&crate::RackUiState>,
    ) -> Vec<Control> {
        let text = Control::text;
        let mut result = Vec::new();
        match detail {
            Detail::Rack(rack_ref) => {
                let chain_focus = tile_ui.map_or_else(
                    || self.workspace.rack_chain_focus(rack_ref),
                    RackUiState::chain_focus,
                );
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
                if let Some(rack_obj) = self.parameters.project().rack_ref(rack_ref) {
                    if let (RackRef::Rack(id), Some(patch)) = (rack_ref, rack_obj.voice_patch()) {
                        let rack_ui =
                            tile_ui.unwrap_or_else(|| self.workspace.rack_ui_for_rack(id));
                        let zone_idx = patch.clamp_zone_index(rack_ui.zone_cursor);
                        let push_param =
                            |result: &mut Vec<Control>,
                             group: &'static str,
                             label: String,
                             target: InstrumentParam| {
                                result.push(Control::parameter(
                                    &self.parameters,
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
                                    match rack_ui.focused_module(zone) {
                                        None => {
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
                                        Some(mod_id) => {
                                            push_module_controls(&mut result, zone, mod_id);
                                        }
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
                                    result
                                        .extend(self.parameters.zone_control_descriptors(id, zone));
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
                        let stages = rack_control_stages(self.parameters.project(), id);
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
                                if let Some(stage_name) = self
                                    .parameters
                                    .project()
                                    .node(stage.stage_id)
                                    .and_then(Node::name_str)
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
                                self.parameters
                                    .project()
                                    .node(stage.curve_id)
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
                        result.push(Control::parameter(
                            &self.parameters,
                            address,
                            "OUT",
                            param.label(),
                        ));
                    }
                    result.push(text(
                        "OUT",
                        "Mute",
                        if self.flags.rack_muted(rack_ref) {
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
                            if self.flags.rack_solo(rack_ref) {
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
                            workspace::mixer::label(self.parameters.project(), out_strip.output)
                                .into(),
                            output_target,
                        ));
                        for (target, _) in
                            workspace::mixer::send_targets(self.parameters.project(), id)
                        {
                            let address = ParamRef::Send {
                                rack: rack_ref,
                                target,
                            };
                            let label = format!(
                                "Send → {}",
                                workspace::mixer::label(
                                    self.parameters.project(),
                                    RackRef::Rack(target)
                                )
                            );
                            result.push(Control::parameter(
                                &self.parameters,
                                address,
                                "SENDS",
                                label,
                            ));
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
                    for d in self
                        .parameters
                        .project()
                        .ducks
                        .iter()
                        .filter(|d| d.target == rack_ref)
                    {
                        let src_name = self
                            .parameters
                            .project()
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
}

impl Document {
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
}
impl Controls<'_> {
    fn macro_binding_link_control(
        &self,
        mac: &cadence_core::macros::MacroControl,
        binding_idx: usize,
        binding: &cadence_core::macros::MacroBinding,
        param_label: &str,
    ) -> Control {
        let arrow = if binding.is_inverted() { "↓" } else { "→" };
        let min_s = self
            .parameters
            .format_param_normalized_value(binding.target, binding.min);
        let max_s = self
            .parameters
            .format_param_normalized_value(binding.target, binding.max);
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

    pub fn focus_context(&self) -> crate::workspace::FocusContext {
        self.workspace.focus_context(
            self.parameters.project(),
            self.focused_automatable_control_param(),
        )
    }

    pub fn selected(&self) -> Option<Control> {
        self.rows().into_iter().nth(self.workspace.control_cursor())
    }
}

impl Document {
    pub(crate) fn duck(&self, id: Id) -> Result<&Duck> {
        self.project()
            .ducks
            .iter()
            .find(|duck| duck.id == id)
            .context("Duck missing")
    }

    pub(crate) fn duck_control(&self, id: Id, field: DuckField) -> Result<Control> {
        Ok(field.control(self.duck(id)?))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Adjustment {
    Reset,
    Nudge {
        direction: i8,
        coarse: bool,
        repeat: bool,
    },
}

impl DuckField {
    pub(crate) fn resolve(self, duck: &Duck, edit: DuckEdit) -> Result<f32> {
        let value = match edit {
            DuckEdit::Set(value) => value,
            DuckEdit::Reset => match self {
                Self::Depth => 0.0,
                Self::Recovery => 120.0,
            },
            DuckEdit::Nudge {
                direction, coarse, ..
            } => self.nudge(self.read(duck), direction, coarse),
        };
        self.validate(value)?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudge_control_coalesces_section_value_instance_value_length_and_key() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("coalesce.json")).unwrap();
        let inst = app
            .document()
            .project()
            .instances
            .iter()
            .max_by_key(|i| i.start_step)
            .expect("demo section instance")
            .clone();
        let sec_id = inst.section;
        let rack0 = RackRef::Rack(app.document().project().racks[0].id);
        let gain_addr = ParamRef::Out {
            rack: rack0,
            param: OutParam::Gain,
        };
        let pan_addr = ParamRef::Out {
            rack: rack0,
            param: OutParam::Pan,
        };
        app.author(crate::ScoreEdit::SetSectionValue {
            section: sec_id,
            address: gain_addr,
            value: Some(0.5),
        })
        .unwrap();
        app.author(crate::ScoreEdit::SetInstanceValue {
            instance: inst.id,
            address: pan_addr,
            value: Some(0.0),
        })
        .unwrap();
        // 1. SectionLength: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let orig_len = app
            .document()
            .project()
            .section(sec_id)
            .unwrap()
            .length_steps;
        let len_target = ScoreControl::SectionLength(sec_id);
        app.author(ScoreGesture::Nudge {
            target: len_target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: len_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: len_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        assert!(
            app.document()
                .project()
                .section(sec_id)
                .unwrap()
                .length_steps
                > orig_len
        );
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            app.document()
                .project()
                .section(sec_id)
                .unwrap()
                .length_steps,
            orig_len,
            "one Undo must revert all coalesced SectionLength nudges"
        );

        // 2. SectionKey: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let orig_key = app
            .document()
            .project()
            .section(sec_id)
            .unwrap()
            .conductor
            .key
            .clone();
        let key_target = ScoreControl::SectionKey(sec_id);
        app.author(ScoreGesture::Nudge {
            target: key_target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: key_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: key_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        assert_ne!(
            app.document()
                .project()
                .section(sec_id)
                .unwrap()
                .conductor
                .key,
            orig_key
        );
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            app.document()
                .project()
                .section(sec_id)
                .unwrap()
                .conductor
                .key,
            orig_key,
            "one Undo must revert all coalesced SectionKey nudges"
        );

        // 3. SectionValue: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let read_sec_val = |app: &App| {
            app.document()
                .project()
                .section(sec_id)
                .unwrap()
                .values
                .iter()
                .find(|(a, _)| *a == gain_addr)
                .map(|(_, v)| *v)
        };
        let orig_sec_val = read_sec_val(&app);
        let sec_val_target = ScoreControl::Pin(ScorePin::section(sec_id, gain_addr));
        app.author(ScoreGesture::Nudge {
            target: sec_val_target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: sec_val_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: sec_val_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        assert_ne!(read_sec_val(&app), orig_sec_val);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            read_sec_val(&app),
            orig_sec_val,
            "one Undo must revert all coalesced SectionValue nudges"
        );

        // 4. InstanceValue: 3 consecutive coalesced nudges collapse into 1 undo entry.
        let read_inst_val = |app: &App| {
            app.document()
                .project()
                .instance(inst.id)
                .unwrap()
                .values
                .iter()
                .find(|(a, _)| *a == pan_addr)
                .map(|(_, v)| *v)
        };
        let orig_inst_val = read_inst_val(&app);
        let inst_val_target = ScoreControl::Pin(ScorePin::instance(inst.id, pan_addr));
        app.author(ScoreGesture::Nudge {
            target: inst_val_target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: inst_val_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: inst_val_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        assert_ne!(read_inst_val(&app), orig_inst_val);
        app.author(crate::HistoryStep::Undo).unwrap();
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
            .document()
            .project()
            .instances
            .iter()
            .max_by_key(|i| i.start_step)
            .expect("demo section instance")
            .clone();
        let sec_id = inst.section;
        let pl_id = app
            .document()
            .project()
            .section(sec_id)
            .and_then(|s| s.items.iter().find_map(|item| item.as_play().map(|p| p.id)))
            .unwrap_or_else(|| app.document().project().lanes[0].placements[0].id);

        // 1. SectionTimeSignature: held-key repeats coalesce into 1 Undo step.
        let orig_ts = app
            .document()
            .project()
            .section(sec_id)
            .unwrap()
            .conductor
            .time_signature;
        let ts_target = ScoreControl::SectionTimeSignature(sec_id);
        app.author(ScoreGesture::Nudge {
            target: ts_target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: ts_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: ts_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        assert_ne!(
            app.document()
                .project()
                .section(sec_id)
                .unwrap()
                .conductor
                .time_signature,
            orig_ts
        );
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            app.document()
                .project()
                .section(sec_id)
                .unwrap()
                .conductor
                .time_signature,
            orig_ts,
            "one Undo must revert all coalesced SectionTimeSignature nudges"
        );

        // 2. PlacementContext & PlacementPhase: held-key repeats coalesce into 1 Undo step.
        let orig_ctx = app
            .editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap()
            .as_play()
            .unwrap()
            .context;
        let ctx_target = ScoreControl::PlacementContext(pl_id);
        app.author(ScoreGesture::Nudge {
            target: ctx_target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: ctx_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        let after_ctx = app
            .editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap()
            .as_play()
            .unwrap()
            .context;
        assert_ne!(after_ctx, orig_ctx);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), pl_id)
                .unwrap()
                .as_play()
                .unwrap()
                .context,
            orig_ctx,
            "one Undo must revert coalesced PlacementContext nudges"
        );

        let orig_phase = app
            .editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap()
            .phase()
            .unwrap();
        let phase_target = ScoreControl::PlacementPhase(pl_id);
        app.author(ScoreGesture::Nudge {
            target: phase_target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: phase_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        app.author(ScoreGesture::Nudge {
            target: phase_target,
            direction: 1,
            coarse: false,
            repeat: true,
        })
        .unwrap();
        assert_ne!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), pl_id)
                .unwrap()
                .phase()
                .unwrap(),
            orig_phase
        );
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), pl_id)
                .unwrap()
                .phase()
                .unwrap(),
            orig_phase,
            "one Undo must revert coalesced PlacementPhase nudges"
        );
    }

    #[test]
    fn rack_control_stages_discovers_controls_introduced_by_section_node_overrides() {
        let mut p = Project::empty();
        p.bars = cadence_core::domain::BarCount::new(1).unwrap();
        p.racks.push(cadence_core::mixer::Rack::voice(
            10,
            "Lead",
            cadence_core::rack::RackPatch::default_synth(),
        ));
        p.nodes.push(cadence_core::material::Node::named(
            1,
            "Base",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![cadence_core::music::NoteEvent::degree(0, 1)],
            },
        ));
        p.nodes.push(cadence_core::material::Node::named(
            2,
            "Sweep",
            NodeBody::Values {
                period: 4,
                unit: ValueUnit::Normalized,
                mode: cadence_core::params::ValueMode::Hold,
                points: vec![cadence_core::material::ValuePoint {
                    step: 0,
                    value: 0.75,
                }],
            },
        ));
        p.nodes.push(cadence_core::material::Node::named(
            4,
            "AltBase",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![cadence_core::music::NoteEvent::degree(0, 5)],
            },
        ));
        p.nodes.push(cadence_core::material::Node::named(
            3,
            "OverrideCtrl",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: 4,
                side: vec![2],
            },
        ));
        let mut lane = cadence_core::material::Lane::new(20, "Lead", 10);
        lane.placements.push(Placement::new(100, 1, 0, 16));
        p.lanes.push(lane);

        let mut sec = cadence_core::material::Section::new(30, "Drop", 16);
        sec.node_overrides.push((1, 3));
        p.sections.push(sec);
        p.instances
            .push(cadence_core::material::SectionInstance::new(40, 30, 0));
        p.validate().unwrap();

        let stages = rack_control_stages(&p, 10);
        assert!(
            stages
                .iter()
                .any(|s| s.stage_id == 3 && s.target_name == "cutoff" && s.curve_id == 2),
            "rack_control_stages must include TransformOp::Control introduced via section override: {stages:?}"
        );
    }
}
