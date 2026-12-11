//! Universal `&` Links/Modulation/Macro/Control-Transform controller, fuzzy Macro target picker,
//! exact parameter deck jump, and downstream `Values` consumer projection.
use super::*;
use crate::drafts::WorkflowContext;
use crate::view::PatternConsumerChip;
use cadence_core::macros::{MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};
use cadence_core::mixer::EffectKind;
use cadence_core::params::resolve_control_for_rack;

/// Action executed when the user chooses an item inside the unified `&` Links menu picker.
#[derive(Clone, Debug)]
pub(crate) enum LinkMenuAction {
    JumpToMacro {
        index: u8,
        binding: Option<usize>,
    },
    JumpToNode(Id),
    JumpToParam(ParamAddress),
    JumpToEffect(Id),
    BindParamToMacroSlot {
        target: ParamAddress,
        slot: u8,
    },
    PickMacroSlotForParam(ParamAddress),
    UnbindMacro {
        index: u8,
        binding: usize,
    },
    AttachModulation {
        target: ParamAddress,
        node: Option<Id>,
    },
    EditModulation(Id),
    UnlinkModulation(Id),
    ToggleControlBypass(Id),
    UnwrapControlStage {
        site: ChainSite,
        stage: Id,
    },
    PickSiteForControlTransform {
        rack: Id,
        target_name: String,
    },
    WrapControlAtSite {
        site: ChainSite,
        target_name: String,
        curve: Option<Id>,
    },
    PickControlCurveForSite {
        site: ChainSite,
        target_name: String,
    },
    PinSectionValue {
        section: Id,
        address: ParamAddress,
    },
    PinInstanceValue {
        instance: Id,
        address: ParamAddress,
    },
    ClearSectionValue {
        section: Id,
        address: ParamAddress,
    },
    ClearInstanceValue {
        instance: Id,
        address: ParamAddress,
    },
    UnlinkFilterEnv {
        device: Id,
    },
    OpenSongHarmony,
    UnlinkSongHarmony,
    EditSectionHarmony(Id),
    UnlinkSectionHarmony(Id),
    AttachNodeAsModulation(Id),
    PickSiteForCurveControl(Id),
    PickTargetForCurveControl {
        site: ChainSite,
        curve: Id,
    },
}

/// Single source of truth for human-readable short Voice Rack parameter labels
/// using actual zone/module/cable names instead of raw IDs.
pub(crate) fn format_voice_param_short(
    project: &Project,
    rack: Id,
    param: InstrumentParam,
) -> String {
    let patch = project.voice_rack(rack).and_then(|r| r.voice_patch());
    let multi_zone = patch.is_some_and(|p| p.zones.len() > 1);
    match param {
        InstrumentParam::Rack { param } => format!("Rack {}", param.label()),
        InstrumentParam::Zone { zone, param } => {
            if multi_zone {
                let zname = patch
                    .and_then(|p| p.zone(zone))
                    .map_or_else(|| format!("z{zone}"), |z| z.name.clone());
                format!("{zname} {}", param.label())
            } else {
                format!("Zone {}", param.label())
            }
        }
        InstrumentParam::Module {
            zone,
            module,
            param,
        } => {
            let z = patch.and_then(|p| p.zone(zone));
            let mname = z
                .and_then(|z| z.module(module))
                .map_or_else(|| format!("m{module}"), |m| m.name.clone());
            if multi_zone {
                let zname = z.map_or_else(|| format!("z{zone}"), |z| z.name.clone());
                format!("{zname}.{mname} {}", param.label())
            } else {
                format!("{mname} {}", param.label())
            }
        }
        InstrumentParam::Cable { zone, cable } => {
            if let Some(z) = patch.and_then(|p| p.zone(zone)) {
                if let Some(c) = z.cable(cable) {
                    let from = z
                        .module(c.from_module)
                        .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
                    let to = z
                        .module(c.to_module)
                        .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
                    return format!("{from}→{to}.{}", c.to_port.slug());
                }
            }
            format!("Cable c{cable}")
        }
    }
}

/// Pick the shortest unambiguous `TransformOp::Control { target }` string for `param` on `rack`
/// that round-trips cleanly through `resolve_control_for_rack`.
pub(crate) fn canonical_control_target_name(rack: &RackPatch, param: InstrumentParam) -> String {
    if let Some(pin) = rack.panel_pins.iter().find(|p| p.target == param) {
        let label = pin.display_label();
        if resolve_control_for_rack(label, rack).ok() == Some(param) {
            return label.to_string();
        }
    }
    match param {
        InstrumentParam::Rack { param } => param.name().to_string(),
        InstrumentParam::Module {
            zone,
            module,
            param: mp,
        } => {
            if resolve_control_for_rack(mp.name(), rack).ok() == Some(param) {
                return mp.name().to_string();
            }
            if let Some(z) = rack.zone(zone) {
                if let Some(m) = z.module(module) {
                    let mod_qual = format!("{}.{}", m.name, mp.name());
                    if resolve_control_for_rack(&mod_qual, rack).ok() == Some(param) {
                        return mod_qual;
                    }
                    return format!("z{zone}.{}.{}", m.name, mp.name());
                }
            }
            mp.name().to_string()
        }
        InstrumentParam::Zone { zone, param: zp } => {
            if let Some(z) = rack.zone(zone) {
                let named = format!("{}.{}", z.name, zp.name());
                if resolve_control_for_rack(&named, rack).ok() == Some(param) {
                    return named;
                }
            }
            format!("z{zone}.{}", zp.name())
        }
        InstrumentParam::Cable { zone, cable } => {
            if rack.zones.len() == 1 {
                format!("c{cable}")
            } else {
                format!("z{zone}.c{cable}")
            }
        }
    }
}

fn rack_label(project: &Project, rack: RackRef) -> String {
    match rack {
        RackRef::Master => "Master".into(),
        RackRef::Rack(id) => project
            .rack(id)
            .map_or_else(|| format!("Rack #{id}"), |r| r.name.clone()),
    }
}

/// Human-readable short label for a [`cadence_core::mixer::RackModTarget`] on `rack`.
pub(crate) fn format_rack_mod_target(
    project: &Project,
    rack: RackRef,
    target: cadence_core::mixer::RackModTarget,
) -> String {
    use cadence_core::mixer::RackModTarget;
    match target {
        RackModTarget::Out { param } => format!("Out · {}", param.label()),
        RackModTarget::Send { target: dst } => {
            format!("Send → {}", rack_label(project, RackRef::Rack(dst)))
        }
        RackModTarget::Effect { device, param } => {
            let dev_name = project
                .rack_ref(rack)
                .and_then(|r| r.chain.iter().find(|d| d.id == device))
                .map_or_else(|| format!("FX #{device}"), |d| d.name.clone());
            format!("{dev_name} · {}", param.label())
        }
    }
}

/// Single source of truth for human-readable `ParamAddress` target labels across
/// links menus, node consumer chips, action palette, and modulation workflows.
pub(crate) fn format_modulation_target(project: &Project, target: ParamAddress) -> String {
    if let Some((rack, vp)) = target.as_voice() {
        let rname = rack_label(project, RackRef::Rack(rack));
        return format!("{rname} · {}", format_voice_param_short(project, rack, vp));
    }
    match target {
        ParamAddress::Macro { index } => {
            let mname = project
                .macro_control(index)
                .map_or_else(|| MacroControl::default_name(index), |m| m.name.clone());
            format!("M{} {mname}", usize::from(index) + 1)
        }
        ParamAddress::Effect { device, param } => {
            let dev_lbl = project.device(device).map_or_else(
                || format!("FX #{device}"),
                |(owner, d)| format!("{} · {}", rack_label(project, owner), d.name),
            );
            format!("{dev_lbl} · {}", param.label())
        }
        ParamAddress::Out { rack, param } => {
            format!("{} · {}", rack_label(project, rack), param.label())
        }
        ParamAddress::Send { rack, target } => format!(
            "{} · Send → {}",
            rack_label(project, rack),
            rack_label(project, RackRef::Rack(target))
        ),
        ParamAddress::RackMod {
            rack,
            modulator,
            param,
        } => {
            let mname = project
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone());
            format!(
                "{} · {mname} · {}",
                rack_label(project, rack),
                param.label()
            )
        }
        ParamAddress::RackModLink { rack, link } => {
            let rname = rack_label(project, rack);
            let detail = project
                .rack_ref(rack)
                .and_then(|r| {
                    let l = r.mod_link(link)?;
                    let mname = r
                        .modulator(l.from_mod)
                        .map_or_else(|| format!("Mod #{}", l.from_mod), |m| m.name.clone());
                    Some(format!(
                        "{mname} → {}",
                        format_rack_mod_target(project, rack, l.target)
                    ))
                })
                .unwrap_or_else(|| format!("Link #{link}"));
            format!("{rname} · {detail}")
        }
        ParamAddress::Node { node, param } => {
            let name = project
                .node(node)
                .map_or_else(|| format!("Node #{node}"), Node::display_name);
            format!("{name} · {}", param.label())
        }
        ParamAddress::Lane { lane, slot } => {
            let name = project
                .lane(lane)
                .map_or_else(|| format!("Lane #{lane}"), |l| l.name.clone());
            format!("{name} · {}", slot.label())
        }
        ParamAddress::Placement { placement, slot } => {
            let label = project.any_placement(placement).map_or_else(
                || format!("Placement #{placement}"),
                |(lane_id, pl)| {
                    let lname = project
                        .lane(lane_id)
                        .map_or_else(|| format!("Lane #{lane_id}"), |l| l.name.clone());
                    let nname = project
                        .node(pl.node)
                        .map_or_else(|| format!("Node #{}", pl.node), Node::display_name);
                    format!("{lname} · {nname} #{placement}")
                },
            );
            format!("{label} · {}", slot.label())
        }
        ParamAddress::Song { slot } => format!("Song · {}", slot.label()),
        ParamAddress::Section { section, slot } => {
            let name = project
                .section(section)
                .map_or_else(|| format!("Section #{section}"), |s| s.name.clone());
            format!("{name} · {}", slot.label())
        }
        ParamAddress::Rack { .. }
        | ParamAddress::Zone { .. }
        | ParamAddress::Module { .. }
        | ParamAddress::Cable { .. } => unreachable!(),
    }
}

impl App {
    /// Human-readable short parameter label for a Voice Rack's `InstrumentParam`
    /// using actual zone/module/cable names instead of raw IDs.
    pub(crate) fn format_voice_param_short(&self, rack: Id, param: InstrumentParam) -> String {
        format_voice_param_short(self.doc.project(), rack, param)
    }

    /// Enumerate every automatable `ParamAddress` across Sound and Score addresses
    /// (`Rack`, `Zone`, `Module`, `Cable`, `Out`, `Send`, `Effect`, `Node`, `Lane`, `Song`,
    /// `Section`) for fuzzy Macro/Section-Value binding pickers.
    pub(crate) fn all_bindable_macro_targets(&self) -> Vec<(ParamAddress, String, String)> {
        let project = self.project();
        let mut out = Vec::new();
        let mut push_addr = |addr: ParamAddress| {
            let (kind, label) = self.format_macro_target(addr);
            let cur = self
                .read_param_normalized(addr)
                .map(|n| self.format_param_normalized_value(addr, n))
                .unwrap_or_else(|| match addr {
                    ParamAddress::Lane {
                        slot: VoiceSlotParam::Feel,
                        ..
                    }
                    | ParamAddress::Placement {
                        slot: VoiceSlotParam::Feel,
                        ..
                    }
                    | ParamAddress::Section { .. } => "Inherited".into(),
                    _ => "0%".into(),
                });
            out.push((addr, format!("[{}] {label}", kind.badge()), cur));
        };

        // 1–4. Rack, Zone, Module, Cable parameters across every Voice Rack.
        for r in project.voice_racks() {
            let Some(patch) = r.voice_patch() else {
                continue;
            };
            for p in RackParam::ALL {
                if p.is_automatable() {
                    push_addr(ParamAddress::Rack {
                        rack: r.id,
                        param: p,
                    });
                }
            }
            for zone in &patch.zones {
                for zp in ZoneParam::ALL
                    .iter()
                    .copied()
                    .filter(|p| p.is_automatable())
                {
                    push_addr(ParamAddress::Zone {
                        rack: r.id,
                        zone: zone.id,
                        param: zp,
                    });
                }
                for m in &zone.modules {
                    for &mp in m.kind.tag().params() {
                        if mp.is_automatable() {
                            push_addr(ParamAddress::Module {
                                rack: r.id,
                                zone: zone.id,
                                module: m.id,
                                param: mp,
                            });
                        }
                    }
                }
                for c in &zone.cables {
                    push_addr(ParamAddress::Cable {
                        rack: r.id,
                        zone: zone.id,
                        cable: c.id,
                    });
                }
            }
        }

        // 5. Out Gain & Pan across all Racks + Master.
        for rack_ref in self.all_racks() {
            push_addr(ParamAddress::Out {
                rack: rack_ref,
                param: OutParam::Gain,
            });
            push_addr(ParamAddress::Out {
                rack: rack_ref,
                param: OutParam::Pan,
            });
        }

        // 6. Rack → Return Sends (all valid Voice/Bus source × Return target pairs).
        let returns: Vec<Id> = project
            .racks
            .iter()
            .filter(|r| r.role == RackRole::Return)
            .map(|r| r.id)
            .collect();
        for r in &project.racks {
            if r.role.can_send() {
                for &ret_id in &returns {
                    push_addr(ParamAddress::Send {
                        rack: r.rack_ref(),
                        target: ret_id,
                    });
                }
            }
        }

        // 7. Effect parameters across all Rack chains + Master chain.
        for dev in project.all_effects() {
            for &ep in dev.params() {
                if dev.read_normalized(ep).is_some() {
                    push_addr(ParamAddress::Effect {
                        device: dev.id,
                        param: ep,
                    });
                }
            }
        }

        // 7b. Rack-level modulator parameters & modulation link depths.
        for r in project.racks.iter().chain(std::iter::once(&project.master)) {
            let rref = r.rack_ref();
            for m in &r.modulators {
                for &param in m.kind.params() {
                    if m.kind.read_normalized(param).is_some() {
                        push_addr(ParamAddress::RackMod {
                            rack: rref,
                            modulator: m.id,
                            param,
                        });
                    }
                }
            }
            for link in &r.mod_links {
                push_addr(ParamAddress::RackModLink {
                    rack: rref,
                    link: link.id,
                });
            }
        }

        // 8. Score-level Node parameters across transform nodes.
        for node in &project.nodes {
            for &param in node.body.supported_params() {
                push_addr(ParamAddress::Node {
                    node: node.id,
                    param,
                });
            }
        }

        // 9. Lane & Placement voice slots (Transpose, Dynamics, Feel).
        for lane in &project.lanes {
            for &slot in VoiceSlotParam::ALL {
                push_addr(ParamAddress::Lane {
                    lane: lane.id,
                    slot,
                });
            }
            for pl in &lane.placements {
                for &slot in VoiceSlotParam::ALL {
                    push_addr(ParamAddress::Placement {
                        placement: pl.id,
                        slot,
                    });
                }
            }
        }
        for item in project.sheet_items() {
            if let Some(pl) = item.as_play() {
                for &slot in VoiceSlotParam::ALL {
                    push_addr(ParamAddress::Placement {
                        placement: pl.id,
                        slot,
                    });
                }
            }
        }

        // 10. Song & Section conductor slots (Tempo, Feel).
        for &slot in ConductorSlotParam::ALL {
            push_addr(ParamAddress::Song { slot });
        }
        for sec in &project.sections {
            for &slot in ConductorSlotParam::ALL {
                push_addr(ParamAddress::Section {
                    section: sec.id,
                    slot,
                });
            }
        }

        out
    }

    /// Jump directly to the deck, tab, zone, module/cable, and exact `control_cursor` of `target`.
    pub(crate) fn jump_to_param_address(&mut self, target: ParamAddress) -> Result<()> {
        match target {
            ParamAddress::Rack { rack, .. } => {
                self.open_rack(RackRef::Rack(rack))?;
                self.rack_ui.tab = RackTab::Panel;
                self.rack_ui.panel_slot = 0;
                self.rack_ui.patchbay_cable_id = None;
                self.focus_control_for_param(target);
            }
            ParamAddress::Zone { rack, zone, .. } => {
                self.open_rack(RackRef::Rack(rack))?;
                if let Some(z_idx) = self
                    .voice_patch(rack)
                    .and_then(|p| p.zones.iter().position(|z| z.id == zone))
                {
                    self.rack_ui.zone_cursor = z_idx;
                }
                self.rack_ui.tab = RackTab::Zones;
                self.rack_ui.patchbay_cable_id = None;
                if !self.focus_control_for_param(target) {
                    let out_mod = self
                        .voice_patch(rack)
                        .and_then(|p| p.zone(zone))
                        .and_then(|z| {
                            z.modules
                                .iter()
                                .find(|m| m.kind.tag() == ModuleKindTag::Out)
                                .map(|m| m.id)
                        });
                    if let Some(mid) = out_mod {
                        self.focus_rack_module_panel(rack, mid);
                        self.focus_control_for_param(target);
                    }
                }
            }
            ParamAddress::Module {
                rack, zone, module, ..
            } => {
                self.open_rack(RackRef::Rack(rack))?;
                if let Some(z_idx) = self
                    .voice_patch(rack)
                    .and_then(|p| p.zones.iter().position(|z| z.id == zone))
                {
                    self.rack_ui.zone_cursor = z_idx;
                }
                self.focus_rack_module_panel(rack, module);
                self.focus_control_for_param(target);
            }
            ParamAddress::Cable { rack, zone, cable } => {
                self.open_rack(RackRef::Rack(rack))?;
                let focus_mod = self.voice_patch(rack).and_then(|p| {
                    let z_idx = p.zones.iter().position(|z| z.id == zone)?;
                    let from_mod = p.zones[z_idx].cable(cable).map(|c| c.from_module);
                    Some((z_idx, p.zones[z_idx].clone(), from_mod))
                });
                if let Some((z_idx, z_clone, from_mod)) = focus_mod {
                    self.rack_ui.zone_cursor = z_idx;
                    self.rack_ui.tab = RackTab::Patchbay;
                    if let Some(mid) = from_mod {
                        self.focus_patchbay_module(&z_clone, mid);
                    }
                    self.rack_ui.patchbay_cable_id = Some(cable);
                    self.status = self.describe_patchbay_cable(&z_clone, cable);
                }
            }
            ParamAddress::Effect { device, .. } => {
                self.open_effect(device)?;
                self.focus_control_for_param(target);
            }
            ParamAddress::Out { rack, .. } | ParamAddress::Send { rack, .. } => {
                self.open_rack(rack)?;
                self.focus_control_for_param(target);
            }
            ParamAddress::RackMod {
                rack, modulator, ..
            } => {
                self.open_rack(rack)?;
                self.set_rack_chain_focus(rack, crate::RackChainFocus::Modulator(modulator));
                self.focus_control_for_param(target);
            }
            ParamAddress::RackModLink { rack, link } => {
                let from_mod = self
                    .rack_ref(rack)
                    .and_then(|r| r.mod_link(link))
                    .map(|l| l.from_mod);
                self.open_rack(rack)?;
                if let Some(mid) = from_mod {
                    self.set_rack_chain_focus(rack, crate::RackChainFocus::Modulator(mid));
                }
                self.focus_control_for_param(target);
            }
            ParamAddress::Macro { index } => {
                self.push_back();
                self.view_state.macro_cursor = usize::from(index).min(MAX_PROJECT_MACROS - 1);
                self.view_state.macro_binding_cursor = None;
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
            }
            ParamAddress::Node { node, .. } => {
                self.select_node(node)?;
            }
            ParamAddress::Lane { lane, .. } => {
                self.open_lane(lane)?;
                self.focus_control_for_param(target);
            }
            ParamAddress::Placement { placement, .. } => {
                self.select_placement(placement)?;
                self.focus_control_for_param(target);
            }
            ParamAddress::Song { slot } => {
                let row = match slot {
                    ConductorSlotParam::Tempo => crate::song_props::SongPropRow::Tempo,
                    ConductorSlotParam::Feel => crate::song_props::SongPropRow::Feel,
                };
                self.open_song_properties(row, false);
            }
            ParamAddress::Section { section, .. } => {
                if self.resolve_placed_section_for_id(section).is_some() {
                    self.open_section_detail(section, true);
                    self.focus_control_for_param(target);
                } else {
                    let _ = self.begin_workflow(WorkflowKind::EditSection(section))?;
                }
            }
        }
        Ok(())
    }

    fn focus_control_for_param(&mut self, target: ParamAddress) -> bool {
        if let Some(pos) = self
            .control_descriptors()
            .iter()
            .position(|c| matches!(c.target, ControlTarget::Param(a) if a == target))
        {
            self.control_cursor = pos;
            return true;
        }
        false
    }

    /// Downstream consumer chips rendered on `Values` nodes in the Pattern deck.
    pub(crate) fn values_node_consumers(&self, node_id: Id) -> Vec<PatternConsumerChip> {
        let project = self.project();
        let mut chips = Vec::new();
        for m in project.modulations.iter().filter(|m| m.node == node_id) {
            let label = format!("Drives {}", format_modulation_target(project, m.target));
            chips.push(PatternConsumerChip {
                label,
                detail: m.name.clone(),
            });
        }
        if project.harmony == Some(node_id) {
            chips.push(PatternConsumerChip {
                label: "Song Harmony".into(),
                detail: "Conductor".into(),
            });
        }
        for sec in &project.sections {
            if sec.conductor.harmony == Some(node_id) {
                chips.push(PatternConsumerChip {
                    label: format!("Section {} Harmony", sec.name),
                    detail: "Conductor".into(),
                });
            }
        }
        for (owner, dev) in project.all_effects_with_owner() {
            if matches!(dev.kind, EffectKind::Filter(fp) if fp.env_node_id == Some(node_id)) {
                chips.push(PatternConsumerChip {
                    label: format!("Filter Env · {}", dev.name),
                    detail: rack_label(project, owner),
                });
            }
        }
        for n in &project.nodes {
            if n.body.sources().contains(&node_id) {
                let label = match &n.body {
                    NodeBody::Apply {
                        op: TransformOp::Control { target },
                        ..
                    } => format!("Control {target}"),
                    _ => format!("Feeds {}", n.display_name()),
                };
                chips.push(PatternConsumerChip {
                    label,
                    detail: kind_label(&n.body).into(),
                });
            }
        }
        chips
    }

    /// Collect candidate chain sites (placements / launch slots) on lanes targeting `rack_id`
    /// (or across all lanes if `rack_id` is `None`).
    fn candidate_control_sites(&self, rack_id: Option<Id>) -> Vec<(ChainSite, String, String)> {
        let project = self.project();
        let mut out = Vec::new();
        for lane in &project.lanes {
            if rack_id.is_some_and(|id| lane.rack != id) {
                continue;
            }
            let rack_name = self.rack(lane.rack).map_or("?", |r| r.name.as_str());
            for (slot, entry) in lane.launch.iter().enumerate() {
                let nname = self.node_name(entry.node);
                out.push((
                    ChainSite::Launch {
                        lane: lane.id,
                        slot,
                    },
                    format!("{} · Launch {}: {nname}", lane.name, slot + 1),
                    rack_name.into(),
                ));
            }
            let bar_map = project.bar_map();
            for pl in &lane.placements {
                let nname = self.node_name(pl.node);
                let bar = bar_map.bar_at_step(pl.start_step.max(0) as u64).bar + 1;
                out.push((
                    ChainSite::Placement(pl.id),
                    format!("{} · B{bar} {nname}", lane.name),
                    rack_name.into(),
                ));
            }
            for item in project.sheet_items() {
                if item.lane() == lane.id {
                    if let Some(pl) = item.as_play() {
                        let nname = self.node_name(pl.node);
                        out.push((
                            ChainSite::Placement(pl.id),
                            format!("{} · § {nname}", lane.name),
                            rack_name.into(),
                        ));
                    }
                }
            }
        }
        out
    }

    /// Resolve the focused `ParamAddress` across Macros, Mixer, Patchbay, Pattern, and detail
    /// decks when the current focus points at an addressable parameter.
    pub(crate) fn focused_param_address(&self) -> Option<ParamAddress> {
        if self.macros_focused() {
            let slot = self.view_state.macro_cursor as u8;
            if let Some(b_idx) = self.view_state.macro_binding_cursor {
                if let Some(target) = self
                    .project()
                    .macro_control(slot)
                    .and_then(|m| m.bindings.get(b_idx))
                    .map(|b| b.target)
                {
                    return Some(target);
                }
            }
            return Some(ParamAddress::Macro { index: slot });
        }
        if self.mixer_canvas_focused() {
            return match self.view_state.mixer_slot {
                MixerSlot::Fader => Some(ParamAddress::Out {
                    rack: self.selected_rack,
                    param: OutParam::Gain,
                }),
                MixerSlot::Pan => Some(ParamAddress::Out {
                    rack: self.selected_rack,
                    param: OutParam::Pan,
                }),
                MixerSlot::Send(idx) => {
                    self.mixer_focused_send(idx)
                        .map(|(r, target)| ParamAddress::Send {
                            rack: RackRef::Rack(r),
                            target,
                        })
                }
                _ => None,
            };
        }
        if self.deck_focused() {
            if let Detail::Rack(RackRef::Rack(rack_id)) = self.detail {
                if self.voice_rack(rack_id).is_some() && self.rack_ui.tab == RackTab::Patchbay {
                    if let (Some(zone), Some(cable)) = (
                        self.active_rack_zone(rack_id),
                        self.rack_ui.patchbay_cable_id,
                    ) {
                        return Some(ParamAddress::Cable {
                            rack: rack_id,
                            zone: zone.id,
                            cable,
                        });
                    }
                }
            }
            if let Some(ctrl) = self.selected_control() {
                match ctrl.target {
                    ControlTarget::Param(addr)
                    | ControlTarget::SectionValue { address: addr, .. }
                    | ControlTarget::InstanceValue { address: addr, .. } => return Some(addr),
                    ControlTarget::Chain { node, .. } => {
                        if let Some(param) =
                            self.node(node).and_then(|n| n.body.primary_node_param())
                        {
                            return Some(ParamAddress::Node { node, param });
                        }
                    }
                    _ => {}
                }
            }
        }
        if self.pattern_canvas_focused() {
            if let Some(node) = self.selected_node_object() {
                if let Some(param) = node.body.primary_node_param() {
                    return Some(ParamAddress::Node {
                        node: node.id,
                        param,
                    });
                }
            }
        }
        None
    }

    /// Universal `&` entry point across Sound Rack (`Panel`/`Patchbay`/`Zones` and Bus/Return/Master),
    /// `Detail::Effect`, `Detail::Lane`, `Detail::Placement`, `Mixer` slots, `Macros`, and `Values` nodes.
    pub(crate) fn open_focused_links_menu(&mut self) -> Result<Outcome> {
        if self.macros_focused() {
            self.clamp_macro_binding_cursor();
            let slot = self.view_state.macro_cursor as u8;
            if let Some(b_idx) = self.view_state.macro_binding_cursor {
                if let Some(target) = self
                    .project()
                    .macro_control(slot)
                    .and_then(|m| m.bindings.get(b_idx))
                    .map(|b| b.target)
                {
                    return self.open_param_links_menu(target);
                }
            }
            return self.open_macro_slot_links_menu(slot);
        }

        if self.deck_focused() {
            match self.detail {
                Detail::Rack(rack_ref) => {
                    if let RackRef::Rack(rack_id) = rack_ref {
                        if self.voice_rack(rack_id).is_some()
                            && self.rack_ui.tab == RackTab::Patchbay
                        {
                            if let Some(cid) = self.rack_ui.patchbay_cable_id {
                                if let Some(z) = self.active_rack_zone(rack_id) {
                                    return self.open_param_links_menu(ParamAddress::Cable {
                                        rack: rack_id,
                                        zone: z.id,
                                        cable: cid,
                                    });
                                }
                            }
                            self.status =
                                "Click a cable or open a module Panel to manage links".into();
                            return Ok(Outcome::default());
                        }
                    }
                    if let Some(ctrl) = self.selected_control() {
                        return self.open_control_target_links_menu(ctrl.target);
                    }
                }
                Detail::Effect(_) | Detail::Lane(_) | Detail::Placement(_) | Detail::Section(_) => {
                    if let Some(ctrl) = self.selected_control() {
                        return self.open_control_target_links_menu(ctrl.target);
                    }
                }
                Detail::None => {}
            }
        }

        if self.mixer_canvas_focused() {
            self.clamp_mixer_slot();
            return match self.view_state.mixer_slot {
                MixerSlot::Fader => self.open_param_links_menu(ParamAddress::Out {
                    rack: self.selected_rack,
                    param: OutParam::Gain,
                }),
                MixerSlot::Pan => self.open_param_links_menu(ParamAddress::Out {
                    rack: self.selected_rack,
                    param: OutParam::Pan,
                }),
                MixerSlot::Send(idx) => {
                    if let Some((r, target)) = self.mixer_focused_send(idx) {
                        self.open_param_links_menu(ParamAddress::Send {
                            rack: RackRef::Rack(r),
                            target,
                        })
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Insert(idx) => {
                    if let Some(dev_id) = self.mixer_focused_insert(idx) {
                        self.open_effect_links_overview_menu(dev_id)
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Duck(idx) => {
                    if let Some(id) = self.mixer_focused_duck(idx) {
                        self.begin_workflow(WorkflowKind::EditDuck(id))
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Output => {
                    self.status =
                        "Output bus route · Enter opens bus picker · focus Fader/Pan/Send/FX for links (&)"
                            .into();
                    Ok(Outcome::default())
                }
            };
        }

        if self.pattern_canvas_focused() || (self.bank_focused() && self.bank_target_is_material())
        {
            if let Some(node_id) = self.selected_node {
                if matches!(self.project().node_type(node_id), Ok(NodeType::Values(_))) {
                    return self.open_node_consumers_menu(node_id);
                }
                if let Some(param) = self.node(node_id).and_then(|n| n.body.primary_node_param()) {
                    return self.open_param_links_menu(ParamAddress::Node {
                        node: node_id,
                        param,
                    });
                }
            }
        }

        self.status =
            "Focus a continuous parameter, transform, Macro slot, or Values node · press & for links"
                .into();
        Ok(Outcome::default())
    }

    fn open_control_target_links_menu(&mut self, target: ControlTarget) -> Result<Outcome> {
        match target {
            ControlTarget::Param(addr) => self.open_param_links_menu(addr),
            ControlTarget::ModulationLink { id, .. } => self.open_modulation_item_menu(id),
            ControlTarget::ControlStage { stage, curve } => {
                self.open_control_stage_menu(stage, curve)
            }
            ControlTarget::Chain { node, .. } => {
                if let Some(Node {
                    body:
                        NodeBody::Apply {
                            op: TransformOp::Control { .. },
                            side,
                            ..
                        },
                    ..
                }) = self.node(node)
                {
                    if let Some(&curve) = side.first() {
                        return self.open_control_stage_menu(node, curve);
                    }
                }
                if let Some(param) = self.node(node).and_then(|n| n.body.primary_node_param()) {
                    return self.open_param_links_menu(ParamAddress::Node { node, param });
                }
                if let Some(site) = self.outer_chain_site_for_detail() {
                    return self.begin_wrap_control(site, None);
                }
                self.status =
                    "This chain stage has no automatable parameter · press C to wrap".into();
                Ok(Outcome::default())
            }
            ControlTarget::SectionValue { section, address } => {
                let lbl = self.param_label(address);
                let entries = vec![
                    (
                        LinkMenuAction::JumpToParam(address),
                        format!("Jump to {lbl}"),
                        "open target parameter".into(),
                    ),
                    (
                        LinkMenuAction::ClearSectionValue { section, address },
                        format!("Unpin {lbl} from section"),
                        "revert to inherited/written value".into(),
                    ),
                ];
                self.open_link_menu_picker(format!("SECTION PIN · {lbl}"), entries)
            }
            ControlTarget::InstanceValue { instance, address } => {
                let lbl = self.param_label(address);
                let entries = vec![
                    (
                        LinkMenuAction::JumpToParam(address),
                        format!("Jump to {lbl}"),
                        "open target parameter".into(),
                    ),
                    (
                        LinkMenuAction::ClearInstanceValue { instance, address },
                        format!("Unpin {lbl} from instance"),
                        "revert to section/written value".into(),
                    ),
                ];
                self.open_link_menu_picker(format!("INSTANCE PIN · {lbl}"), entries)
            }
            ControlTarget::MacroBinding { index, binding } => {
                if let Some(addr) = self
                    .project()
                    .macro_control(index)
                    .and_then(|m| m.bindings.get(binding))
                    .map(|b| b.target)
                {
                    self.open_param_links_menu(addr)
                } else {
                    Ok(Outcome::default())
                }
            }
            ControlTarget::FilterEnvSource(dev_id) => self.open_filter_env_links_menu(dev_id),
            ControlTarget::Duck(id)
            | ControlTarget::DuckDepth(id)
            | ControlTarget::DuckRecovery(id) => self.begin_workflow(WorkflowKind::EditDuck(id)),
            ControlTarget::Effect(dev_id) => self.open_effect_links_overview_menu(dev_id),
            _ => {
                self.status =
                    "Focus a continuous parameter or link row · press & to manage Macro/Mod/Control links"
                        .into();
                Ok(Outcome::default())
            }
        }
    }

    fn open_control_stage_menu(&mut self, stage: Id, curve: Id) -> Result<Outcome> {
        let Some(node) = self.node(stage) else {
            bail!("Control transform missing");
        };
        let (target_name, bypassed) = match &node.body {
            NodeBody::Apply {
                op: TransformOp::Control { target },
                bypassed,
                ..
            } => (target.clone(), *bypassed),
            _ => bail!("Node is not a Control transform"),
        };
        let curve_name = self.node_name(curve);
        let mut entries = vec![
            (
                LinkMenuAction::JumpToNode(curve),
                format!("Jump to curve: {curve_name}"),
                "open per-note Values curve".into(),
            ),
            (
                LinkMenuAction::ToggleControlBypass(stage),
                if bypassed {
                    format!("Enable Control {target_name}")
                } else {
                    format!("Bypass Control {target_name}")
                },
                "toggle transform bypass".into(),
            ),
        ];
        if let Ok(site) = self.sole_reader_site(stage) {
            entries.push((
                LinkMenuAction::UnwrapControlStage { site, stage },
                format!("Unwrap Control {target_name}"),
                "remove per-note control stage".into(),
            ));
        }
        self.open_link_menu_picker(format!("CONTROL · {target_name}"), entries)
    }

    /// `&` on Macros Dial header (`M1..M8`): attach / edit / unlink / jump to driving Modulation.
    pub(crate) fn open_macro_slot_links_menu(&mut self, slot: u8) -> Result<Outcome> {
        let project = self.project();
        let slot1 = usize::from(slot) + 1;
        let mname = project
            .macro_control(slot)
            .map_or_else(|| MacroControl::default_name(slot), |m| m.name.clone());
        let addr = ParamAddress::Macro { index: slot };
        let mut entries: Vec<(LinkMenuAction, String, String)> = Vec::new();
        let drivers: Vec<(Id, String, Id, String)> = project
            .modulations
            .iter()
            .filter(|m| m.target == addr)
            .map(|m| {
                let nname = project
                    .node(m.node)
                    .map_or_else(|| format!("Node #{}", m.node), Node::display_name);
                (m.id, m.name.clone(), m.node, nname)
            })
            .collect();
        if drivers.is_empty() {
            entries.push((
                LinkMenuAction::AttachModulation {
                    target: addr,
                    node: None,
                },
                format!("+ Attach song-clock Modulation to M{slot1}…"),
                "Values node → automate macro dial".into(),
            ));
        } else {
            for (mod_id, mod_name, node_id, node_name) in drivers {
                entries.push((
                    LinkMenuAction::JumpToNode(node_id),
                    format!("Jump to node: {node_name}"),
                    format!("MOD {mod_name} · open Values"),
                ));
                entries.push((
                    LinkMenuAction::EditModulation(mod_id),
                    format!("Edit modulation: {mod_name}"),
                    "change source node or name".into(),
                ));
                entries.push((
                    LinkMenuAction::UnlinkModulation(mod_id),
                    format!("Unlink modulation: {mod_name}"),
                    "remove driving modulation".into(),
                ));
            }
        }
        self.open_link_menu_picker(format!("LINKS · M{slot1} {mname}"), entries)
    }

    /// `&` on any continuous `ParamAddress`: inspect/jump/edit/unlink active Macros, Modulations,
    /// Section pins, and per-note Control transforms, or add new links.
    pub(crate) fn open_param_links_menu(&mut self, address: ParamAddress) -> Result<Outcome> {
        let (_, label) = self.format_macro_target(address);
        if !address.is_automatable() {
            self.status = format!(
                "{label} is a discrete/structural parameter and cannot be modulated or macro-bound"
            );
            return Ok(Outcome::default());
        }

        let project = self.project();
        let mut entries: Vec<(LinkMenuAction, String, String)> = Vec::new();

        // 1. Active Macro bindings targeting `address`.
        let mut macros: Vec<&MacroControl> = project.macros.iter().collect();
        macros.sort_by_key(|m| m.index);
        for mac in macros {
            for (b_idx, b) in mac.bindings.iter().enumerate() {
                if b.target == address {
                    let arrow = if b.is_inverted() { "↓" } else { "→" };
                    let min_s = self.format_param_normalized_value(address, b.min);
                    let max_s = self.format_param_normalized_value(address, b.max);
                    entries.push((
                        LinkMenuAction::JumpToMacro {
                            index: mac.index,
                            binding: Some(b_idx),
                        },
                        format!("Jump to M{} {}", usize::from(mac.index) + 1, mac.name),
                        format!("{min_s} {arrow} {max_s} · open Macros"),
                    ));
                    entries.push((
                        LinkMenuAction::UnbindMacro {
                            index: mac.index,
                            binding: b_idx,
                        },
                        format!("Unbind from M{} {}", usize::from(mac.index) + 1, mac.name),
                        "remove macro binding".into(),
                    ));
                }
            }
        }

        // 2. Active song-clock Modulation targeting `address`.
        let mut has_direct_mod = false;
        for m in project.modulations.iter().filter(|m| m.target == address) {
            has_direct_mod = true;
            let nname = project
                .node(m.node)
                .map_or_else(|| format!("Node #{}", m.node), Node::display_name);
            entries.push((
                LinkMenuAction::JumpToNode(m.node),
                format!("Jump to Mod node: {nname}"),
                format!("MOD {} · open Values", m.name),
            ));
            entries.push((
                LinkMenuAction::EditModulation(m.id),
                format!("Edit modulation: {}", m.name),
                "change source node or target".into(),
            ));
            entries.push((
                LinkMenuAction::UnlinkModulation(m.id),
                format!("Unlink modulation: {}", m.name),
                "remove modulation".into(),
            ));
        }

        // 3. Active per-note `TransformOp::Control` stages resolving to this Voice Rack param.
        if let Some((rack_id, voice_param)) = address.as_voice() {
            if let Some(patch) = self.voice_patch(rack_id) {
                for stage in self.rack_control_stages(rack_id) {
                    let stage_id = stage.stage_id;
                    let target_name = stage.target_name;
                    let curve_id = stage.curve_id;
                    let bypassed = stage.bypassed;
                    if resolve_control_for_rack(&target_name, patch).ok() == Some(voice_param) {
                        let cname = self.node_name(curve_id);
                        entries.push((
                            LinkMenuAction::JumpToNode(curve_id),
                            format!("Jump to Control curve: {cname}"),
                            format!(
                                "per-note {target_name}{}",
                                if bypassed { " (bypassed)" } else { "" }
                            ),
                        ));
                        entries.push((
                            LinkMenuAction::ToggleControlBypass(stage_id),
                            if bypassed {
                                format!("Enable Control {target_name}")
                            } else {
                                format!("Bypass Control {target_name}")
                            },
                            "toggle transform bypass".into(),
                        ));
                        if let Ok(site) = self.sole_reader_site(stage_id) {
                            entries.push((
                                LinkMenuAction::UnwrapControlStage {
                                    site,
                                    stage: stage_id,
                                },
                                format!("Unwrap Control {target_name}"),
                                "remove per-note control stage".into(),
                            ));
                        }
                    }
                }
            }
        }

        // 4. Add / Bind / Pin actions.
        if !matches!(address, ParamAddress::Macro { .. }) {
            entries.push((
                LinkMenuAction::PickMacroSlotForParam(address),
                "+ Bind to Macro M1–M8…".into(),
                "map onto a Project Macro slot (0% → 100%)".into(),
            ));
        }
        if !has_direct_mod {
            entries.push((
                LinkMenuAction::AttachModulation {
                    target: address,
                    node: None,
                },
                "+ Attach song-clock Modulation…".into(),
                "Values node → continuous modulation".into(),
            ));
        }
        if let Some(sec) = self.section_at_cursor() {
            let already_sec = project
                .section(sec.section)
                .is_some_and(|s| s.values.iter().any(|(a, _)| *a == address));
            entries.push((
                LinkMenuAction::PinSectionValue {
                    section: sec.section,
                    address,
                },
                if already_sec {
                    format!("Update pin on every {}…", sec.name)
                } else {
                    format!("+ Pin value on every {}…", sec.name)
                },
                "section value override".into(),
            ));
            let sec_bar = self
                .doc
                .project()
                .bar_map()
                .bar_at_step(u64::from(sec.start_step))
                .bar
                + 1;
            entries.push((
                LinkMenuAction::PinInstanceValue {
                    instance: sec.instance,
                    address,
                },
                format!("+ Pin value on this {} (B{sec_bar})…", sec.name),
                "instance value override".into(),
            ));
        }
        if let Some((rack_id, voice_param)) = address.as_voice() {
            if let Some(patch) = self.voice_patch(rack_id) {
                let target_name = canonical_control_target_name(patch, voice_param);
                if resolve_control_for_rack(&target_name, patch).is_ok() {
                    let sites = self.candidate_control_sites(Some(rack_id));
                    if sites.len() == 1 {
                        entries.push((
                            LinkMenuAction::PickControlCurveForSite {
                                site: sites[0].0,
                                target_name: target_name.clone(),
                            },
                            format!("+ Add per-note Control '{target_name}'…"),
                            sites[0].1.clone(),
                        ));
                    } else if sites.len() > 1 {
                        entries.push((
                            LinkMenuAction::PickSiteForControlTransform {
                                rack: rack_id,
                                target_name: target_name.clone(),
                            },
                            format!("+ Add per-note Control '{target_name}'…"),
                            format!("choose from {} chains", sites.len()),
                        ));
                    }
                }
            }
        }

        self.open_link_menu_picker(format!("LINKS · {label}"), entries)
    }

    fn open_modulation_item_menu(&mut self, mod_id: Id) -> Result<Outcome> {
        let m = self
            .project()
            .modulations
            .iter()
            .find(|m| m.id == mod_id)
            .context("Modulation missing")?
            .clone();
        let nname = self.node_name(m.node);
        let entries = vec![
            (
                LinkMenuAction::JumpToNode(m.node),
                format!("Jump to node: {nname}"),
                "open Values source".into(),
            ),
            (
                LinkMenuAction::EditModulation(m.id),
                format!("Edit modulation: {}", m.name),
                "change source node or target".into(),
            ),
            (
                LinkMenuAction::UnlinkModulation(m.id),
                format!("Unlink modulation: {}", m.name),
                "remove modulation".into(),
            ),
        ];
        self.open_link_menu_picker(format!("MODULATION · {}", m.name), entries)
    }

    fn open_filter_env_links_menu(&mut self, device: Id) -> Result<Outcome> {
        let (_, dev) = self.effect(device).context("Effect missing")?;
        let dev_name = dev.name.clone();
        let env_node = match dev.kind {
            EffectKind::Filter(fp) => fp.env_node_id,
            _ => None,
        };
        let mut entries = Vec::new();
        if let Some(nid) = env_node {
            let nname = self.node_name(nid);
            entries.push((
                LinkMenuAction::JumpToNode(nid),
                format!("Jump to Filter Env node: {nname}"),
                "open linked node".into(),
            ));
            entries.push((
                LinkMenuAction::UnlinkFilterEnv { device },
                format!("Unlink Filter Env node ({nname})"),
                "revert to Groove Bank".into(),
            ));
        } else {
            self.status =
                "Filter Env uses Groove Bank · Q/R-Click opens Filter Grooves or drag Env Pattern"
                    .into();
            return Ok(Outcome::default());
        }
        self.open_link_menu_picker(format!("FILTER ENV · {dev_name}"), entries)
    }

    fn open_effect_links_overview_menu(&mut self, device: Id) -> Result<Outcome> {
        let project = self.project();
        let Some((_, dev)) = project.device(device) else {
            return Ok(Outcome::default());
        };
        let dev_name = dev.name.clone();
        let mut entries = Vec::new();
        for mac in &project.macros {
            for (b_idx, b) in mac.bindings.iter().enumerate() {
                if matches!(b.target, ParamAddress::Effect { device: d, .. } if d == device) {
                    let (_, tname) = self.format_macro_target(b.target);
                    entries.push((
                        LinkMenuAction::JumpToMacro {
                            index: mac.index,
                            binding: Some(b_idx),
                        },
                        format!(
                            "Jump to M{} {} ({tname})",
                            usize::from(mac.index) + 1,
                            mac.name
                        ),
                        "open Macros deck".into(),
                    ));
                    entries.push((
                        LinkMenuAction::UnbindMacro {
                            index: mac.index,
                            binding: b_idx,
                        },
                        format!("Unbind {tname} from M{}", usize::from(mac.index) + 1),
                        "remove macro binding".into(),
                    ));
                }
            }
        }
        for m in project
            .modulations
            .iter()
            .filter(|m| matches!(m.target, ParamAddress::Effect { device: d, .. } if d == device))
        {
            let nname = self.node_name(m.node);
            entries.push((
                LinkMenuAction::JumpToNode(m.node),
                format!("Jump to Mod node: {nname}"),
                format!("MOD {}", m.name),
            ));
            entries.push((
                LinkMenuAction::EditModulation(m.id),
                format!("Edit modulation: {}", m.name),
                "change source node or parameter".into(),
            ));
            entries.push((
                LinkMenuAction::UnlinkModulation(m.id),
                format!("Unlink modulation: {}", m.name),
                "remove modulation".into(),
            ));
        }
        if let EffectKind::Filter(fp) = dev.kind {
            if let Some(nid) = fp.env_node_id {
                let nname = self.node_name(nid);
                entries.push((
                    LinkMenuAction::JumpToNode(nid),
                    format!("Jump to Filter Env: {nname}"),
                    "open linked node".into(),
                ));
                entries.push((
                    LinkMenuAction::UnlinkFilterEnv { device },
                    format!("Unlink Filter Env ({nname})"),
                    "revert to Groove Bank".into(),
                ));
            }
        }
        if let Some(&first_param) = dev.params().first() {
            entries.push((
                LinkMenuAction::AttachModulation {
                    target: ParamAddress::Effect {
                        device,
                        param: first_param,
                    },
                    node: None,
                },
                format!("+ Attach song-clock Modulation to {dev_name}…"),
                "Values node → effect parameter".into(),
            ));
        }
        entries.push((
            LinkMenuAction::JumpToEffect(device),
            format!("Open {dev_name} Effect deck"),
            "focus individual parameters to bind/mod".into(),
        ));
        self.open_link_menu_picker(format!("LINKS · FX {dev_name}"), entries)
    }

    /// Inspect/jump/edit/unlink consumers on a `Values` node or attach new ones.
    pub(crate) fn open_node_consumers_menu(&mut self, node_id: Id) -> Result<Outcome> {
        let project = self.project();
        let node = self.node(node_id).context("Node missing")?;
        let node_name = node.display_name();
        let is_norm_values =
            project.node_type(node_id).ok() == Some(NodeType::Values(ValueUnit::Normalized));

        let mut entries: Vec<(LinkMenuAction, String, String)> = Vec::new();

        // 1. Song-clock Modulations driven by this node.
        for m in project.modulations.iter().filter(|m| m.node == node_id) {
            let target_label = format_modulation_target(project, m.target);
            entries.push((
                LinkMenuAction::JumpToParam(m.target),
                format!("Jump to {target_label}"),
                format!("MOD {}", m.name),
            ));
            entries.push((
                LinkMenuAction::EditModulation(m.id),
                format!("Edit modulation: {}", m.name),
                "change target or name".into(),
            ));
            entries.push((
                LinkMenuAction::UnlinkModulation(m.id),
                format!("Unlink modulation: {}", m.name),
                "remove modulation".into(),
            ));
        }

        // 1b. Song & Section Conductor Harmony consumers.
        if project.harmony == Some(node_id) {
            entries.push((
                LinkMenuAction::OpenSongHarmony,
                "Jump to Song Harmony".into(),
                "Conductor".into(),
            ));
            entries.push((
                LinkMenuAction::UnlinkSongHarmony,
                "Unlink Song Harmony".into(),
                "clear song-wide harmony".into(),
            ));
        }
        for sec in &project.sections {
            if sec.conductor.harmony == Some(node_id) {
                entries.push((
                    LinkMenuAction::EditSectionHarmony(sec.id),
                    format!("Edit Section {} Harmony", sec.name),
                    "Conductor".into(),
                ));
                entries.push((
                    LinkMenuAction::UnlinkSectionHarmony(sec.id),
                    format!("Unlink Section {} Harmony", sec.name),
                    "inherit song harmony".into(),
                ));
            }
        }

        // 2. Filter FX envelope triggers using this node.
        for (owner, dev) in project.all_effects_with_owner() {
            if matches!(dev.kind, EffectKind::Filter(fp) if fp.env_node_id == Some(node_id)) {
                entries.push((
                    LinkMenuAction::JumpToEffect(dev.id),
                    format!(
                        "Jump to Filter FX: {} ({})",
                        dev.name,
                        rack_label(project, owner)
                    ),
                    "Filter Env consumer".into(),
                ));
                entries.push((
                    LinkMenuAction::UnlinkFilterEnv { device: dev.id },
                    format!("Unlink Filter Env from {}", dev.name),
                    "revert to Groove Bank".into(),
                ));
            }
        }

        // 3. Downstream transform nodes consuming this node (including `Control`).
        for n in &project.nodes {
            if n.body.sources().contains(&node_id) {
                entries.push((
                    LinkMenuAction::JumpToNode(n.id),
                    format!("Jump to derived: {}", n.display_name()),
                    kind_label(&n.body).into(),
                ));
            }
        }

        // 4. Attach as new Modulation or per-note Control transform (when normalized Values).
        if is_norm_values {
            entries.push((
                LinkMenuAction::AttachNodeAsModulation(node_id),
                format!("+ Attach '{node_name}' as song-clock Modulation…"),
                "modulate Sound or Score parameter".into(),
            ));
            if !self.candidate_control_sites(None).is_empty() {
                entries.push((
                    LinkMenuAction::PickSiteForCurveControl(node_id),
                    format!("+ Attach '{node_name}' as per-note Control…"),
                    "wrap a placement or launch chain".into(),
                ));
            }
        }

        if entries.is_empty() {
            self.status = format!("'{node_name}' has no downstream consumers");
            return Ok(Outcome::default());
        }
        self.open_link_menu_picker(format!("CONSUMERS · {node_name}"), entries)
    }

    /// Execute the selected `LinkMenuAction` from `Purpose::LinkMenu`.
    pub(crate) fn execute_link_menu_action(&mut self, action: LinkMenuAction) -> Result<Outcome> {
        match action {
            LinkMenuAction::JumpToMacro { index, binding } => {
                self.push_back();
                self.view_state.macro_cursor = usize::from(index);
                self.view_state.macro_binding_cursor = binding;
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
                Ok(Outcome::default())
            }
            LinkMenuAction::JumpToNode(id) => {
                self.select_node(id)?;
                Ok(Outcome::default())
            }
            LinkMenuAction::JumpToParam(addr) => {
                self.jump_to_param_address(addr)?;
                Ok(Outcome::default())
            }
            LinkMenuAction::JumpToEffect(device) => {
                self.open_effect(device)?;
                Ok(Outcome::default())
            }
            LinkMenuAction::PickMacroSlotForParam(target) => {
                let (_, tname) = self.format_macro_target(target);
                let mut entries = Vec::with_capacity(MAX_PROJECT_MACROS);
                for i in 0..MAX_PROJECT_MACROS {
                    let slot = i as u8;
                    let (name, detail) = if let Some(mac) = self.project().macro_control(slot) {
                        let already = mac.bindings.iter().any(|b| b.target == target);
                        let det = if already {
                            format!("{} bindings · [already bound]", mac.bindings.len())
                        } else {
                            format!("{} / {MAX_MACRO_BINDINGS} bindings", mac.bindings.len())
                        };
                        (format!("M{} · {}", i + 1, mac.name), det)
                    } else {
                        (
                            format!("M{} · {}", i + 1, MacroControl::default_name(slot)),
                            "unassigned".into(),
                        )
                    };
                    entries.push((
                        LinkMenuAction::BindParamToMacroSlot { target, slot },
                        name,
                        detail,
                    ));
                }
                self.open_link_menu_picker(format!("BIND TO MACRO · {tname}"), entries)
            }
            LinkMenuAction::BindParamToMacroSlot { target, slot } => {
                self.apply(Action::BindMacro {
                    index: slot,
                    target,
                    min: 0.0,
                    max: 1.0,
                })
            }
            LinkMenuAction::UnbindMacro { index, binding } => self.apply(Action::UnbindMacro {
                index,
                binding: Some(binding),
            }),
            LinkMenuAction::AttachModulation { target, node } => {
                let mut ctx = self.workflow_context();
                ctx.mod_target = Some(target);
                if let Some(nid) = node {
                    ctx.node = Some(nid);
                }
                if let ParamAddress::Macro { index } = target {
                    ctx.macro_slot = Some(index);
                }
                self.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            LinkMenuAction::EditModulation(id) => {
                self.begin_workflow(WorkflowKind::EditModulation(id))
            }
            LinkMenuAction::UnlinkModulation(id) => {
                self.apply(Action::DeleteModulation { modulation: id })
            }
            LinkMenuAction::ToggleControlBypass(stage) => {
                let bypassed = self.node(stage).is_some_and(|n| n.body.is_bypassed());
                self.apply(Action::SetNodeBypass {
                    node: stage,
                    bypassed: !bypassed,
                })
            }
            LinkMenuAction::UnwrapControlStage { site, stage } => {
                self.apply(Action::Unwrap { site, stage })
            }
            LinkMenuAction::PickSiteForControlTransform { rack, target_name } => {
                let sites = self.candidate_control_sites(Some(rack));
                let entries: Vec<_> = sites
                    .into_iter()
                    .map(|(site, name, detail)| {
                        (
                            LinkMenuAction::PickControlCurveForSite {
                                site,
                                target_name: target_name.clone(),
                            },
                            name,
                            detail,
                        )
                    })
                    .collect();
                self.open_link_menu_picker(format!("CONTROL CHAIN · {target_name}"), entries)
            }
            LinkMenuAction::PickControlCurveForSite { site, target_name } => {
                let project = self.project();
                let counts = project.pointer_counts();
                let mut entries: Vec<(LinkMenuAction, String, String)> = project
                    .nodes
                    .iter()
                    .filter(|n| n.is_named() || counts.get(&n.id).copied().unwrap_or(0) >= 2)
                    .filter(|n| {
                        project.node_type(n.id).ok()
                            == Some(NodeType::Values(ValueUnit::Normalized))
                    })
                    .map(|n| {
                        (
                            LinkMenuAction::WrapControlAtSite {
                                site,
                                target_name: target_name.clone(),
                                curve: Some(n.id),
                            },
                            n.display_name(),
                            format!("Values · {} steps", self.node_period(n.id)),
                        )
                    })
                    .collect();
                entries.push((
                    LinkMenuAction::WrapControlAtSite {
                        site,
                        target_name: target_name.clone(),
                        curve: None,
                    },
                    "+ New inline Values curve".into(),
                    "16-step normalized Ramp curve (unnamed)".into(),
                ));
                self.open_link_menu_picker(format!("CONTROL CURVE · {target_name}"), entries)
            }
            LinkMenuAction::WrapControlAtSite {
                site,
                target_name,
                curve,
            } => {
                let curve_id = match curve {
                    Some(cid) => cid,
                    None => {
                        // Create a new unnamed 16-step Ramp Values curve + wrap atomically via WrapControl.
                        let (input, _reader) = self.chain_site_input_and_reader(site)?;
                        let ids = self.doc.fresh_ids(2)?;
                        let (curve_id, stage_id) = (ids[0], ids[1]);
                        let curve_node = Node::new(
                            curve_id,
                            NodeBody::Values {
                                unit: ValueUnit::Normalized,
                                period: 16,
                                mode: ValueMode::Ramp,
                                points: vec![ValuePoint {
                                    step: 0,
                                    value: 0.5,
                                }],
                            },
                        );
                        let stage_node = Node::new(
                            stage_id,
                            NodeBody::Apply {
                                op: TransformOp::Control {
                                    target: target_name.clone(),
                                },
                                bypassed: false,
                                main: input,
                                side: vec![curve_id],
                            },
                        );
                        let redirect = self.chain_site_redirect_edit(site, stage_id)?;
                        let out = self.commit(
                            vec![
                                Edit::PutNode { node: curve_node },
                                Edit::PutNode { node: stage_node },
                                redirect,
                            ],
                            format!("Added per-note Control '{target_name}' with inline curve"),
                        )?;
                        self.select_node(curve_id)?;
                        return Ok(out);
                    }
                };
                self.apply(Action::Wrap {
                    site,
                    transform: TransformOp::Control {
                        target: target_name,
                    },
                    side: vec![curve_id],
                    name: None,
                })
            }
            LinkMenuAction::PinSectionValue { section, address } => {
                self.begin_section_value_input(section, address, String::new())
            }
            LinkMenuAction::PinInstanceValue { instance, address } => {
                self.begin_instance_value_input(instance, address, String::new())
            }
            LinkMenuAction::ClearSectionValue { section, address } => {
                self.apply(Action::SetSectionValue {
                    section,
                    address,
                    value: None,
                })
            }
            LinkMenuAction::ClearInstanceValue { instance, address } => {
                self.apply(Action::SetInstanceValue {
                    instance,
                    address,
                    value: None,
                })
            }
            LinkMenuAction::UnlinkFilterEnv { device } => self.set_filter_env_source(device, None),
            LinkMenuAction::OpenSongHarmony => {
                self.open_song_properties(crate::song_props::SongPropRow::Harmony, false);
                Ok(Outcome::default())
            }
            LinkMenuAction::UnlinkSongHarmony => self.set_song_harmony(None),
            LinkMenuAction::EditSectionHarmony(section) => {
                self.begin_workflow(WorkflowKind::EditSection(section))
            }
            LinkMenuAction::UnlinkSectionHarmony(section) => {
                let mut updated = self
                    .doc
                    .project()
                    .section(section)
                    .context("Section missing")?
                    .clone();
                let sec_name = updated.name.clone();
                updated.conductor.harmony = None;
                self.commit(
                    vec![Edit::PutSection { section: updated }],
                    format!("Section '{sec_name}' harmony → Inherited"),
                )
            }
            LinkMenuAction::AttachNodeAsModulation(node_id) => {
                let ctx = WorkflowContext {
                    node: Some(node_id),
                    ..self.workflow_context()
                };
                self.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            LinkMenuAction::PickSiteForCurveControl(curve_id) => {
                let sites = self.candidate_control_sites(None);
                let cname = self.node_name(curve_id);
                let entries: Vec<_> = sites
                    .into_iter()
                    .map(|(site, name, detail)| {
                        (
                            LinkMenuAction::PickTargetForCurveControl {
                                site,
                                curve: curve_id,
                            },
                            name,
                            detail,
                        )
                    })
                    .collect();
                self.open_link_menu_picker(format!("CONTROL CHAIN · {cname}"), entries)
            }
            LinkMenuAction::PickTargetForCurveControl { site, curve } => {
                let cname = self.node_name(curve);
                let rack_id = match site {
                    ChainSite::Launch { lane, .. } => self.lane(lane).map(|l| l.rack),
                    ChainSite::Placement(id) => self.placement(id).map(|(l, _)| l.rack),
                    ChainSite::Node(id) => self.node_rack_id(id, EditScope::Definition),
                };
                let mut entries: Vec<(LinkMenuAction, String, String)> = Vec::new();
                if let Some((rid, patch)) =
                    rack_id.and_then(|id| self.voice_patch(id).map(|p| (id, p)))
                {
                    let mut seen: Vec<InstrumentParam> = Vec::new();
                    let mut push_param = |vp: InstrumentParam, group: &str| {
                        if !seen.contains(&vp) && patch.supports_automatable_param(vp) {
                            seen.push(vp);
                            let target_name = canonical_control_target_name(patch, vp);
                            let label = format_voice_param_short(self.doc.project(), rid, vp);
                            entries.push((
                                LinkMenuAction::WrapControlAtSite {
                                    site,
                                    target_name: target_name.clone(),
                                    curve: Some(curve),
                                },
                                label,
                                format!("{group} · Control {target_name}"),
                            ));
                        }
                    };
                    for pin in &patch.panel_pins {
                        push_param(pin.target, "Pinned");
                    }
                    for p in RackParam::ALL {
                        push_param(InstrumentParam::Rack { param: p }, "Rack");
                    }
                    for zone in &patch.zones {
                        for zp in ZoneParam::ALL {
                            push_param(
                                InstrumentParam::Zone {
                                    zone: zone.id,
                                    param: zp,
                                },
                                &zone.name,
                            );
                        }
                        for m in &zone.modules {
                            for &mp in m.kind.tag().params() {
                                push_param(
                                    InstrumentParam::Module {
                                        zone: zone.id,
                                        module: m.id,
                                        param: mp,
                                    },
                                    &m.name,
                                );
                            }
                        }
                        for c in &zone.cables {
                            push_param(
                                InstrumentParam::Cable {
                                    zone: zone.id,
                                    cable: c.id,
                                },
                                "Cable",
                            );
                        }
                    }
                }
                if entries.is_empty() {
                    entries.push((
                        LinkMenuAction::WrapControlAtSite {
                            site,
                            target_name: "cutoff".into(),
                            curve: Some(curve),
                        },
                        "Cutoff".into(),
                        "Control cutoff".into(),
                    ));
                }
                self.open_link_menu_picker(format!("CONTROL TARGET · {cname}"), entries)
            }
        }
    }

    fn chain_site_redirect_edit(&self, site: ChainSite, new_node: Id) -> Result<Edit> {
        match site {
            ChainSite::Placement(id) => {
                let (lane, mut pl) = self.placement(id).context("Placement missing")?;
                let lane_id = lane.id;
                pl.node = new_node;
                self.put_placement(lane_id, pl)
            }
            ChainSite::Node(id) => {
                let mut node = self.node(id).context("Node missing")?.clone();
                node.body = node
                    .body
                    .with_main_source(new_node)
                    .context("Target node has no main input")?;
                Ok(Edit::PutNode { node })
            }
            ChainSite::Launch { lane, slot } => {
                let mut lane_obj = self.lane(lane).context("Lane missing")?.clone();
                let entry = lane_obj
                    .launch
                    .get_mut(slot)
                    .context("Launch slot missing")?;
                entry.node = new_node;
                Ok(Edit::PutLane { lane: lane_obj })
            }
        }
    }

    /// Unlink the focused link control row (`ModulationLink`, `ControlStage`, `SectionValue`,
    /// `InstanceValue`, `MacroBinding`, or `FilterEnvSource`).
    pub(crate) fn unlink_focused_control_link(&mut self) -> Option<Result<Outcome>> {
        let target = self.selected_control().map(|c| c.target)?;
        match target {
            ControlTarget::ModulationLink { id, .. } => {
                Some(self.apply(Action::DeleteModulation { modulation: id }))
            }
            ControlTarget::ControlStage { stage, .. } => self
                .sole_reader_site(stage)
                .ok()
                .map(|site| self.apply(Action::Unwrap { site, stage })),
            ControlTarget::SectionValue { section, address } => {
                Some(self.apply(Action::SetSectionValue {
                    section,
                    address,
                    value: None,
                }))
            }
            ControlTarget::InstanceValue { instance, address } => {
                Some(self.apply(Action::SetInstanceValue {
                    instance,
                    address,
                    value: None,
                }))
            }
            ControlTarget::MacroBinding { index, binding } => {
                Some(self.apply(Action::UnbindMacro {
                    index,
                    binding: Some(binding),
                }))
            }
            ControlTarget::FilterEnvSource(device) => {
                let has_custom = self.effect(device).is_some_and(
                    |(_, d)| matches!(d.kind, EffectKind::Filter(fp) if fp.env_node_id.is_some()),
                );
                if has_custom {
                    Some(self.set_filter_env_source(device, None))
                } else {
                    self.status = "Filter already uses Groove Bank · Enter picks a node".into();
                    Some(Ok(Outcome::default()))
                }
            }
            _ => None,
        }
    }

    /// Focus the Signal Graph on the cable at `index` (matching `GraphDeckView::edges` order),
    /// lighting its connected signal path and updating status with its source → target summary.
    pub(crate) fn select_signal_graph_cable(&mut self, index: usize) {
        self.view_state.graph_mode = crate::GraphMode::Signal;
        let topology = self.collect_signal_graph_topology();
        let Some(edge) = topology.edges.get(index) else {
            return;
        };
        self.view_state.graph_col = edge.from_col;
        self.view_state.graph_row = edge.from_row;
        let from_name = self.graph_target_label(edge.from);
        let to_name = self.graph_target_label(edge.to);
        self.status = format!("{} cable · {from_name} → {to_name}", edge.kind.label());
    }

    pub(crate) fn unlink_graph_cable(&mut self, cable: crate::view::GraphCable) -> Result<Outcome> {
        use crate::view::GraphCable;
        match cable {
            GraphCable::Send { source, target, .. } => self.apply(Action::SetRackSend {
                rack: source,
                target,
                amount: None,
            }),
            GraphCable::Modulation(id) => {
                let name = self
                    .project()
                    .modulations
                    .iter()
                    .find(|m| m.id == id)
                    .map_or_else(|| format!("#{id}"), |m| m.name.clone());
                self.commit(
                    vec![Edit::RemoveModulation { id }],
                    format!("Unlinked modulation '{name}' · Cmd/Ctrl+Z undoes"),
                )
            }
            GraphCable::Duck(id) => {
                let name = self
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == id)
                    .map_or_else(|| format!("#{id}"), |d| d.name.clone());
                self.commit(
                    vec![Edit::RemoveDuck { id }],
                    format!("Unlinked duck '{name}' · Cmd/Ctrl+Z undoes"),
                )
            }
            GraphCable::FilterEnv { device, .. } => {
                let edit = self.effect_edit(device, |d| {
                    if let EffectKind::Filter(fp) = &mut d.kind {
                        fp.env_node_id = None;
                    }
                    Ok(())
                })?;
                self.commit(
                    vec![edit],
                    "Unlinked filter envelope trigger node · Cmd/Ctrl+Z undoes".into(),
                )
            }
            GraphCable::BusRoute { rack, .. } => self.apply(Action::SetRackOutput {
                rack,
                output: RackRef::Master,
            }),
            GraphCable::MacroBinding { index, binding } => self.apply(Action::UnbindMacro {
                index,
                binding: Some(binding),
            }),
        }
    }

    pub(crate) fn unlink_all_graph_cables(
        &mut self,
        target: crate::view::GraphTarget,
    ) -> Result<Outcome> {
        use crate::view::GraphCable;
        use std::collections::{HashMap, HashSet};

        let cables = self.graph_removable_cables(target);
        if cables.is_empty() {
            self.status = "No removable cables attached to selected node".into();
            return Ok(Outcome::default());
        }
        if cables.len() == 1 {
            return self.unlink_graph_cable(cables[0].0);
        }
        let mut edits: Vec<Edit> = Vec::new();
        let mut mod_ids: HashSet<Id> = HashSet::new();
        let mut duck_ids: HashSet<Id> = HashSet::new();
        let mut send_removals: HashMap<Id, HashSet<Id>> = HashMap::new();
        let mut bus_resets: HashSet<Id> = HashSet::new();
        let mut filter_env_devs: HashSet<Id> = HashSet::new();
        let mut macro_binding_removals: HashMap<u8, Vec<usize>> = HashMap::new();

        for (cable, _, _) in &cables {
            match *cable {
                GraphCable::Modulation(id) => {
                    mod_ids.insert(id);
                }
                GraphCable::Duck(id) => {
                    duck_ids.insert(id);
                }
                GraphCable::Send { source, target, .. } => {
                    send_removals.entry(source).or_default().insert(target);
                    for m in &self.project().modulations {
                        if matches!(
                            m.target,
                            ParamAddress::Send {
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
        let mut touched_racks: HashSet<Id> = send_removals.keys().copied().collect();
        touched_racks.extend(bus_resets.iter().copied());
        for rack_id in touched_racks {
            if let Some(r) = self.rack(rack_id) {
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
            edits.push(self.effect_edit(dev_id, |d| {
                if let EffectKind::Filter(fp) = &mut d.kind {
                    fp.env_node_id = None;
                }
                Ok(())
            })?);
        }
        for (index, mut bindings) in macro_binding_removals {
            if let Some(mut mac) = self.project().macro_control(index).cloned() {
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
        self.commit(edits, format!("Unlinked {n} cables · Cmd/Ctrl+Z undoes"))
    }
}
