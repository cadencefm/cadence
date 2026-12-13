//! Discover connections to the current subject and follow them as typed visits.
use super::*;
use crate::links_ui::{
    canonical_control_target_name, format_modulation_target, format_voice_param_short,
};
use cadence_core::macros::{MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};
use cadence_core::mixer::EffectKind;
use cadence_core::params::resolve_control_for_rack;
/// Action executed when the user chooses an item inside the Links menu.
#[derive(Clone, Debug)]
pub(crate) enum LinkMenuAction {
    JumpToMacro {
        index: u8,
        binding: Option<usize>,
    },
    JumpToNode(Id),
    JumpToParam(ParamRef),
    JumpToEffect(Id),
    BindParamToMacroSlot {
        target: ParamRef,
        slot: u8,
    },
    PickMacroSlotForParam(ParamRef),
    UnbindMacro {
        index: u8,
        binding: usize,
    },
    AttachModulation {
        target: ParamRef,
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
        target: InstrumentParam,
    },
    WrapControlAtSite {
        site: ChainSite,
        rack: Id,
        target: InstrumentParam,
        curve: Option<Id>,
    },
    PickControlCurveForSite {
        site: ChainSite,
        rack: Id,
        target: InstrumentParam,
    },
    PinValue(ScorePin),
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

/// Narrow navigation target resolved when following a parameter link.
pub(in crate::controller) enum ParamFollow {
    SongProperties(SongPropRow),
    EditSection(Id),
    OpenSection(Id),
    OpenMacro { index: u8, binding: Option<usize> },
    OpenNode(Id),
    InspectLane(Id),
    OpenPlacement(Id),
    ControlVisit(workspace::Visit, ParamRef),
}

/// Narrow outcome of opening a focused links menu.
pub(in crate::controller) enum LinkMenuStart {
    Done,
    Message(String),
    Offer(Box<picker::Picker>),
    EditDuck(Id),
}

/// Narrow outcome of activating a links menu item.
pub(in crate::controller) enum LinkChooseOutcome {
    Message(String),
    Offer(Box<picker::Picker>),
    PresentSheet(Box<PropertySheet>),
    Prompt(value_editor::ValuePrompt),
    Follow(ParamFollow),
    OpenMacro { index: u8, binding: Option<usize> },
    OpenNode(Id),
    OpenEffect(Id),
    SongProperties(SongPropRow),
    EditSection(Id),
    EditModulation(Id),
    Author(SongOp),
    ToggleBypass(BypassTarget),
    Select(SelectionEdit),
}

pub(in crate::controller) fn follow_parameter(
    doc: &Document,
    target: ParamRef,
) -> Result<ParamFollow> {
    use ParamRef::*;
    doc.project().validate_address(target)?;
    Ok(match target {
        Song { slot } => ParamFollow::SongProperties(match slot {
            ConductorSlotParam::Tempo => SongPropRow::Tempo,
            ConductorSlotParam::Feel => SongPropRow::Feel,
        }),
        Section { section, .. } if doc.resolve_placed_section_for_id(section).is_none() => {
            ParamFollow::EditSection(section)
        }
        Section { section, .. } => ParamFollow::OpenSection(section),
        Macro { index } => ParamFollow::OpenMacro {
            index,
            binding: None,
        },
        Node { node, .. } => ParamFollow::OpenNode(node),
        Lane { lane, .. } => ParamFollow::InspectLane(lane),
        Placement { placement, .. } => ParamFollow::OpenPlacement(placement),
        Effect { device, .. } => {
            ParamFollow::ControlVisit(workspace::Visit::Effect(device), target)
        }
        Rack { rack, .. } | Zone { rack, .. } | Module { rack, .. } | Cable { rack, .. } => {
            ParamFollow::ControlVisit(workspace::Visit::Rack(RackRef::Rack(rack)), target)
        }
        RackMod { rack, .. } | RackModLink { rack, .. } | Out { rack, .. } | Send { rack, .. } => {
            ParamFollow::ControlVisit(workspace::Visit::Rack(rack), target)
        }
    })
}

impl workspace::Workspace {
    pub(super) fn reveal_parameter(
        &mut self,
        doc: &Document,
        parameters: Parameters<'_>,
        target: ParamRef,
    ) {
        let project = doc.project();
        let focus = |w: &mut Self| {
            let rows = Controls::new(w, parameters, doc.flags()).rows();
            if let Some(index) = rows
                .iter()
                .position(|c| c.target.parameter() == Some(target))
            {
                w.focus_control(&rows, index);
                return true;
            }
            false
        };
        match target {
            ParamRef::Rack { rack, .. } => {
                self.show_rack_tab(project, RackTab::Panel);
                self.select_panel_slot(project, rack, 0)
            }
            ParamRef::Zone { rack, zone, .. } => {
                self.select_zone(
                    project,
                    rack,
                    workspace::ZoneChoice::Id(zone),
                    Some(RackTab::Zones),
                );
                if focus(self) {
                    return;
                }
                if let Some(module) = self.active_rack_zone(project, rack).and_then(|z| {
                    z.modules
                        .iter()
                        .find(|m| m.kind.tag() == ModuleKindTag::Out)
                }) {
                    self.focus_panel_module(project, rack, module.id);
                }
            }
            ParamRef::Module {
                rack, zone, module, ..
            } => {
                self.select_zone(project, rack, workspace::ZoneChoice::Id(zone), None);
                self.focus_panel_module(project, rack, module);
            }
            ParamRef::Cable { rack, zone, cable } => {
                self.reveal_cable(project, rack, zone, cable);
                return;
            }
            ParamRef::RackMod {
                rack, modulator, ..
            } => {
                self.select_rack_chain_stage(project, rack, RackChainFocus::Modulator(modulator));
            }
            ParamRef::RackModLink { rack, link } => {
                if let Some(source) = project.rack_ref(rack).and_then(|r| r.mod_link(link)) {
                    self.select_rack_chain_stage(
                        project,
                        rack,
                        RackChainFocus::Modulator(source.from_mod),
                    );
                }
            }
            _ => {}
        }
        focus(self);
    }
}

struct Links<'a> {
    doc: &'a Document,
    project: &'a Project,
    workspace: &'a workspace::Workspace,
    parameters: Parameters<'a>,
}

impl Editor {
    pub(in crate::controller) fn open_focused_links_menu(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<LinkMenuStart> {
        Links::new(self.workspace(), playback, assets).focused()
    }
    pub(super) fn execute_link_menu_action(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        action: LinkMenuAction,
    ) -> Result<LinkChooseOutcome> {
        Links::new(self.workspace(), playback, assets).choose(self, playback, assets, action)
    }
}

impl<'a> Links<'a> {
    fn new(
        workspace: &'a workspace::Workspace,
        playback: &'a Playback,
        assets: &'a AssetCatalogs,
    ) -> Self {
        let doc = playback.document();
        Self {
            doc,
            project: doc.project(),
            workspace,
            parameters: Parameters::for_edit(playback, assets, workspace.arrange().step),
        }
    }
    /// Collect candidate chain sites (placements / launch slots) on lanes targeting `rack_id`
    /// (or across all lanes if `rack_id` is `None`).
    fn candidate_control_sites(&self, rack_id: Option<Id>) -> Vec<(ChainSite, String, String)> {
        let project = self.project;
        let mut out = Vec::new();
        for lane in &project.lanes {
            if rack_id.is_some_and(|id| lane.rack != id) {
                continue;
            }
            let rack_name = self
                .project
                .rack(lane.rack)
                .map_or("?", |r| r.name.as_str());
            for (slot, entry) in lane.launch.iter().enumerate() {
                let nname = self.doc.node_name(entry.node);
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
                let nname = self.doc.node_name(pl.node);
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
                        let nname = self.doc.node_name(pl.node);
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

    /// Inspect or change links for a focused control, macro, mixer slot or material stage.
    fn focused(&self) -> Result<LinkMenuStart> {
        let w = self.workspace;
        if w.focused_deck_kind() == Some(DeckKind::Macros) {
            let slot = w.macros().slot();
            if let Some(address) = w
                .macros()
                .binding()
                .and_then(|i| self.project.macro_control(slot)?.bindings.get(i))
                .map(|b| b.target)
            {
                return self.open_param_links_menu(address);
            }
            return self.open_macro_slot_links_menu(slot);
        }
        let controls = Controls::new(w, self.parameters, self.doc.flags());
        if let Some(patchbay) = controls.focused_patchbay() {
            return match patchbay.cable() {
                Some(address) => self.open_param_links_menu(address),
                None => Ok(LinkMenuStart::Message(
                    "Click a cable or open a module Panel to manage links".into(),
                )),
            };
        }
        if w.mixer_canvas_focused()
            || w.layout()
                .focused()
                .is_some_and(|deck| deck.kind.is_object())
        {
            if let Some(row) = controls.selected_target() {
                return self.open_control_target_links_menu(row);
            }
        }
        if w.pattern_canvas_focused() || (w.bank_focused() && w.bank_target_is_material()) {
            if let Some(id) = w.selection().node() {
                if matches!(self.project.node_type(id), Ok(NodeType::Values(_))) {
                    return self.open_node_consumers_menu(id);
                }
                if let Some(address) = controls.primary_node_address(id) {
                    return self.open_param_links_menu(address);
                }
            }
        }
        Ok(LinkMenuStart::Message(
            "Select a continuous parameter, transform, macro slot or Values node to manage links"
                .into(),
        ))
    }

    fn open_control_target_links_menu(&self, target: ControlTarget) -> Result<LinkMenuStart> {
        match target {
            ControlTarget::Param(addr) => self.open_param_links_menu(addr),
            ControlTarget::ModulationLink { id, .. } => self.open_modulation_item_menu(id),
            ControlTarget::ControlStage { stage, curve } => {
                self.open_control_stage_menu(stage, curve)
            }
            ControlTarget::MacroBinding { index, binding } => {
                if let Some(addr) = self
                    .project
                    .macro_control(index)
                    .and_then(|m| m.bindings.get(binding))
                    .map(|b| b.target)
                {
                    self.open_param_links_menu(addr)
                } else {
                    Ok(LinkMenuStart::Done)
                }
            }
            ControlTarget::FilterEnvSource(dev_id) => self.open_filter_env_links_menu(dev_id),
            ControlTarget::Duck { id, .. } => Ok(LinkMenuStart::EditDuck(id)),
            ControlTarget::Effect(dev_id) => self.open_effect_links_overview_menu(dev_id),
            _ => Ok(LinkMenuStart::Message(
                "Select a continuous parameter or link row to manage links".into(),
            )),
        }
    }

    fn open_control_stage_menu(&self, stage: Id, curve: Id) -> Result<LinkMenuStart> {
        let Some(node) = self.project.node(stage) else {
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
        let curve_name = self.doc.node_name(curve);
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
        if let Ok(site) = self.doc.sole_reader_site(stage) {
            entries.push((
                LinkMenuAction::UnwrapControlStage { site, stage },
                format!("Unwrap Control {target_name}"),
                "remove per-note control stage".into(),
            ));
        }
        Ok(LinkMenuStart::Offer(Box::new(picker::Picker::links(
            format!("CONTROL · {target_name}"),
            entries,
        ))))
    }

    /// Manage modulation driving the selected macro slot.
    pub(crate) fn open_macro_slot_links_menu(&self, slot: u8) -> Result<LinkMenuStart> {
        let project = self.project;
        let slot1 = usize::from(slot) + 1;
        let mname = project
            .macro_control(slot)
            .map_or_else(|| MacroControl::default_name(slot), |m| m.name.clone());
        let addr = ParamRef::Macro { index: slot };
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
        Ok(LinkMenuStart::Offer(Box::new(picker::Picker::links(
            format!("LINKS · M{slot1} {mname}"),
            entries,
        ))))
    }

    /// Inspect, navigate or edit the active macros, modulations,
    /// Section pins, and per-note Control transforms, or add new links.
    pub(crate) fn open_param_links_menu(&self, address: ParamRef) -> Result<LinkMenuStart> {
        let (_, label) = self.parameters.format_macro_target(address);
        if !address.is_automatable() {
            return Ok(LinkMenuStart::Message(format!(
                "{label} is a discrete/structural parameter and cannot be modulated or macro-bound"
            )));
        }

        let project = self.project;
        let mut entries: Vec<(LinkMenuAction, String, String)> = Vec::new();

        // 1. Active Macro bindings targeting `address`.
        let mut macros: Vec<&MacroControl> = project.macros.iter().collect();
        macros.sort_by_key(|m| m.index);
        for mac in macros {
            for (b_idx, b) in mac.bindings.iter().enumerate() {
                if b.target == address {
                    let arrow = if b.is_inverted() { "↓" } else { "→" };
                    let min_s = self
                        .parameters
                        .format_param_normalized_value(address, b.min);
                    let max_s = self
                        .parameters
                        .format_param_normalized_value(address, b.max);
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
            if let Some(patch) = self.project.voice_patch(rack_id) {
                for stage in crate::controls::rack_control_stages(self.project, rack_id) {
                    let stage_id = stage.stage_id;
                    let target_name = stage.target_name;
                    let curve_id = stage.curve_id;
                    let bypassed = stage.bypassed;
                    if resolve_control_for_rack(&target_name, patch).ok() == Some(voice_param) {
                        let cname = self.doc.node_name(curve_id);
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
                        if let Ok(site) = self.doc.sole_reader_site(stage_id) {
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
        if !matches!(address, ParamRef::Macro { .. }) {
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
        if let Some(sec) = self.doc.placed_section_at(self.workspace.arrange().step) {
            let already_sec = project
                .section(sec.section)
                .is_some_and(|s| s.values.iter().any(|(a, _)| *a == address));
            entries.push((
                LinkMenuAction::PinValue(ScorePin::section(sec.section, address)),
                if already_sec {
                    format!("Update pin on every {}…", sec.name)
                } else {
                    format!("+ Pin value on every {}…", sec.name)
                },
                "section value override".into(),
            ));
            let sec_bar = self
                .project
                .bar_map()
                .bar_at_step(u64::from(sec.start_step))
                .bar
                + 1;
            entries.push((
                LinkMenuAction::PinValue(ScorePin::instance(sec.instance, address)),
                format!("+ Pin value on this {} (B{sec_bar})…", sec.name),
                "instance value override".into(),
            ));
        }
        if let Some((rack_id, voice_param)) = address.as_voice() {
            if let Some(patch) = self.project.voice_patch(rack_id) {
                let target_name = canonical_control_target_name(patch, voice_param);
                if resolve_control_for_rack(&target_name, patch).is_ok() {
                    let sites = self.candidate_control_sites(Some(rack_id));
                    if sites.len() == 1 {
                        entries.push((
                            LinkMenuAction::PickControlCurveForSite {
                                site: sites[0].0,
                                rack: rack_id,
                                target: voice_param,
                            },
                            format!("+ Add per-note Control '{target_name}'…"),
                            sites[0].1.clone(),
                        ));
                    } else if sites.len() > 1 {
                        entries.push((
                            LinkMenuAction::PickSiteForControlTransform {
                                rack: rack_id,
                                target: voice_param,
                            },
                            format!("+ Add per-note Control '{target_name}'…"),
                            format!("choose from {} chains", sites.len()),
                        ));
                    }
                }
            }
        }

        Ok(LinkMenuStart::Offer(Box::new(picker::Picker::links(
            format!("LINKS · {label}"),
            entries,
        ))))
    }

    fn open_modulation_item_menu(&self, mod_id: Id) -> Result<LinkMenuStart> {
        let m = self
            .project
            .modulations
            .iter()
            .find(|m| m.id == mod_id)
            .context("Modulation missing")?
            .clone();
        let nname = self.doc.node_name(m.node);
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
        Ok(LinkMenuStart::Offer(Box::new(picker::Picker::links(
            format!("MODULATION · {}", m.name),
            entries,
        ))))
    }

    fn open_filter_env_links_menu(&self, device: Id) -> Result<LinkMenuStart> {
        let (_, dev) = self.project.device(device).context("Effect missing")?;
        let dev_name = dev.name.clone();
        let env_node = match dev.kind {
            EffectKind::Filter(fp) => fp.env_node_id,
            _ => None,
        };
        let mut entries = Vec::new();
        if let Some(nid) = env_node {
            let nname = self.doc.node_name(nid);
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
            return Ok(LinkMenuStart::Message("Filter Env uses Groove Bank".into()));
        }
        Ok(LinkMenuStart::Offer(Box::new(picker::Picker::links(
            format!("FILTER ENV · {dev_name}"),
            entries,
        ))))
    }

    fn open_effect_links_overview_menu(&self, device: Id) -> Result<LinkMenuStart> {
        let project = self.project;
        let Some((_, dev)) = project.device(device) else {
            return Ok(LinkMenuStart::Done);
        };
        let dev_name = dev.name.clone();
        let mut entries = Vec::new();
        for mac in &project.macros {
            for (b_idx, b) in mac.bindings.iter().enumerate() {
                if matches!(b.target, ParamRef::Effect { device: d, .. } if d == device) {
                    let (_, tname) = self.parameters.format_macro_target(b.target);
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
            .filter(|m| matches!(m.target, ParamRef::Effect { device: d, .. } if d == device))
        {
            let nname = self.doc.node_name(m.node);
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
                let nname = self.doc.node_name(nid);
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
                    target: ParamRef::Effect {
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
        Ok(LinkMenuStart::Offer(Box::new(picker::Picker::links(
            format!("LINKS · FX {dev_name}"),
            entries,
        ))))
    }

    /// Inspect/jump/edit/unlink consumers on a `Values` node or attach new ones.
    pub(crate) fn open_node_consumers_menu(&self, node_id: Id) -> Result<LinkMenuStart> {
        let project = self.project;
        let node = self.project.node(node_id).context("Node missing")?;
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
                        project.entity_name(EntityRef::Rack(owner))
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
            return Ok(LinkMenuStart::Message(format!(
                "'{node_name}' has no downstream consumers"
            )));
        }
        Ok(LinkMenuStart::Offer(Box::new(picker::Picker::links(
            format!("CONSUMERS · {node_name}"),
            entries,
        ))))
    }

    fn choose(
        &self,
        editor: &Editor,
        playback: &Playback,
        assets: &AssetCatalogs,
        action: LinkMenuAction,
    ) -> Result<LinkChooseOutcome> {
        match action {
            LinkMenuAction::JumpToMacro { index, binding } => {
                Ok(LinkChooseOutcome::OpenMacro { index, binding })
            }
            LinkMenuAction::JumpToNode(id) => Ok(LinkChooseOutcome::OpenNode(id)),
            LinkMenuAction::JumpToEffect(id) => Ok(LinkChooseOutcome::OpenEffect(id)),
            LinkMenuAction::JumpToParam(target) => {
                follow_parameter(self.doc, target).map(LinkChooseOutcome::Follow)
            }
            LinkMenuAction::PickMacroSlotForParam(target) => {
                let (_, tname) = self.parameters.format_macro_target(target);
                let mut entries = Vec::with_capacity(MAX_PROJECT_MACROS);
                for i in 0..MAX_PROJECT_MACROS {
                    let slot = i as u8;
                    let (name, detail) = if let Some(mac) = self.project.macro_control(slot) {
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
                Ok(LinkChooseOutcome::Offer(Box::new(picker::Picker::links(
                    format!("BIND TO MACRO · {tname}"),
                    entries,
                ))))
            }
            LinkMenuAction::BindParamToMacroSlot { target, slot } => Ok(LinkChooseOutcome::Author(
                ParamOp::BindMacro {
                    index: slot,
                    target,
                    min: 0.,
                    max: 1.,
                }
                .into(),
            )),
            LinkMenuAction::UnbindMacro { index, binding } => Ok(LinkChooseOutcome::Author(
                ParamOp::UnbindMacro {
                    index,
                    binding: Some(binding),
                }
                .into(),
            )),
            LinkMenuAction::AttachModulation { target, node } => editor
                .modulation_form(playback, assets, node, Some(target))
                .map(LinkChooseOutcome::PresentSheet),
            LinkMenuAction::EditModulation(id) => Ok(LinkChooseOutcome::EditModulation(id)),
            LinkMenuAction::UnlinkModulation(modulation) => Ok(LinkChooseOutcome::Author(
                ParamOp::DeleteModulation { modulation }.into(),
            )),
            LinkMenuAction::ToggleControlBypass(stage) => {
                Ok(LinkChooseOutcome::ToggleBypass(BypassTarget::Node(stage)))
            }
            LinkMenuAction::UnwrapControlStage { site, stage } => Ok(LinkChooseOutcome::Author(
                MaterialEdit::Unwrap { site, stage }.into(),
            )),
            LinkMenuAction::PickSiteForControlTransform { rack, target } => {
                let target_name = canonical_control_target_name(
                    self.project
                        .voice_patch(rack)
                        .context("Voice Rack missing")?,
                    target,
                );
                let entries = self
                    .candidate_control_sites(Some(rack))
                    .into_iter()
                    .map(|(site, name, detail)| {
                        (
                            LinkMenuAction::PickControlCurveForSite { site, rack, target },
                            name,
                            detail,
                        )
                    })
                    .collect();
                Ok(LinkChooseOutcome::Offer(Box::new(picker::Picker::links(
                    format!("CONTROL CHAIN · {target_name}"),
                    entries,
                ))))
            }
            LinkMenuAction::PickControlCurveForSite { site, rack, target } => {
                let target_name = canonical_control_target_name(
                    self.project
                        .voice_patch(rack)
                        .context("Voice Rack missing")?,
                    target,
                );
                let project = self.project;
                let counts = project.pointer_counts();
                let mut entries: Vec<(LinkMenuAction, String, String)> = project
                    .nodes
                    .iter()
                    .filter(|n| crate::workspace::is_bank_material(n, &counts))
                    .filter(|n| {
                        project.node_type(n.id).ok()
                            == Some(NodeType::Values(ValueUnit::Normalized))
                    })
                    .map(|n| {
                        (
                            LinkMenuAction::WrapControlAtSite {
                                site,
                                rack,
                                target,
                                curve: Some(n.id),
                            },
                            n.display_name(),
                            format!(
                                "Values · {} steps",
                                self.workspace
                                    .material_context(self.project)
                                    .for_definition(n.id)
                                    .length()
                            ),
                        )
                    })
                    .collect();
                entries.push((
                    LinkMenuAction::WrapControlAtSite {
                        site,
                        rack,
                        target,
                        curve: None,
                    },
                    "+ New inline Values curve".into(),
                    "16-step normalized Ramp curve (unnamed)".into(),
                ));
                Ok(LinkChooseOutcome::Offer(Box::new(picker::Picker::links(
                    format!("CONTROL CURVE · {target_name}"),
                    entries,
                ))))
            }
            LinkMenuAction::WrapControlAtSite {
                site,
                rack,
                target,
                curve,
            } => Ok(LinkChooseOutcome::Select(SelectionEdit::ControlTransform {
                site,
                rack,
                target,
                curve,
            })),
            LinkMenuAction::PinValue(pin) => {
                value_editor::Fields::new(playback, self.workspace, assets)
                    .begin_pin_value_input(pin)
                    .map(LinkChooseOutcome::Prompt)
            }
            LinkMenuAction::UnlinkFilterEnv { device } => Ok(LinkChooseOutcome::Author(
                RackOp::SetFilterEnvSource { device, node: None }.into(),
            )),
            LinkMenuAction::OpenSongHarmony => {
                Ok(LinkChooseOutcome::SongProperties(SongPropRow::Harmony))
            }
            LinkMenuAction::UnlinkSongHarmony => Ok(LinkChooseOutcome::Author(
                ScoreEdit::SetSongHarmony { node: None }.into(),
            )),
            LinkMenuAction::EditSectionHarmony(id) => Ok(LinkChooseOutcome::EditSection(id)),
            LinkMenuAction::UnlinkSectionHarmony(section) => Ok(LinkChooseOutcome::Author(
                ScoreEdit::SetSectionHarmony {
                    section,
                    harmony: None,
                }
                .into(),
            )),
            LinkMenuAction::AttachNodeAsModulation(id) => editor
                .modulation_form(playback, assets, Some(id), None)
                .map(LinkChooseOutcome::PresentSheet),
            LinkMenuAction::PickSiteForCurveControl(curve_id) => {
                let sites = self.candidate_control_sites(None);
                let cname = self.doc.node_name(curve_id);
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
                Ok(LinkChooseOutcome::Offer(Box::new(picker::Picker::links(
                    format!("CONTROL CHAIN · {cname}"),
                    entries,
                ))))
            }
            LinkMenuAction::PickTargetForCurveControl { site, curve } => {
                let cname = self.doc.node_name(curve);
                let rack_id = match site {
                    ChainSite::Launch { lane, .. } => self.project.lane(lane).map(|l| l.rack),
                    ChainSite::Placement(id) => self.project.placement(id).map(|(l, _)| l.rack),
                    ChainSite::Node(id) => self
                        .workspace
                        .material_context(self.project)
                        .for_definition(id)
                        .destination()?,
                };
                let mut entries: Vec<(LinkMenuAction, String, String)> = Vec::new();
                if let Some((rid, patch)) =
                    rack_id.and_then(|id| self.project.voice_patch(id).map(|p| (id, p)))
                {
                    let mut seen: Vec<InstrumentParam> = Vec::new();
                    let mut push_param = |vp: InstrumentParam, group: &str| {
                        if !seen.contains(&vp) && patch.supports_automatable_param(vp) {
                            seen.push(vp);
                            let target_name = canonical_control_target_name(patch, vp);
                            let label = format_voice_param_short(self.project, rid, vp);
                            entries.push((
                                LinkMenuAction::WrapControlAtSite {
                                    site,
                                    rack: rid,
                                    target: vp,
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
                    return Ok(LinkChooseOutcome::Message(
                        "This chain has no available per-note control targets".into(),
                    ));
                }
                Ok(LinkChooseOutcome::Offer(Box::new(picker::Picker::links(
                    format!("CONTROL TARGET · {cname}"),
                    entries,
                ))))
            }
        }
    }
}
