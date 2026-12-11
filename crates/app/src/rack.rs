//! Eurorack Modular Rack controller: 3-tab Instrument Deck state (`Panel`, `Patchbay`, `Zones`),
//! 2D Patchbay navigation, and module/cable/pin workflows.
use super::*;
use crate::layout::{DeckKind, Target};
use cadence_core::rack::{
    cable_default_amount, compile_zone_graph, format_cable_amount, InPort, ModuleKindTag, PanelPin,
    PatchCable, RackModule, RackPatch, RackZone, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE,
    MAX_PANEL_PINS, MAX_RESONATORS_PER_ZONE, PATCHBAY_COLUMNS,
};

cadence_core::define_choice_enum! {
    /// Active tab of the Eurorack Instrument Deck (`H`/`L` cycles).
    #[derive(Default)]
    pub enum RackTab [array] {
        #[default]
        Panel => ("panel", "Panel", ["quick", "faceplate", "controls"]),
        Patchbay => ("patchbay", "Patchbay", ["patch", "cables", "graph", "modular"]),
        Zones => ("zones", "Zones", ["zone", "map", "kit", "layers"]),
    }
}

/// Focused stage along a Sound Rack's stereo chain (`Overview`, inline `Effect`,
/// inline `Modulator`, or full `Out` strip).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RackChainFocus {
    #[default]
    Overview,
    Effect(Id),
    Modulator(u16),
    Out,
}

/// Entry in the horizontal Panel module strip (`None` = `"Quick"` / `"Rack"` overview pill).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RackPanelPill {
    pub module_id: Option<u16>,
    pub name: String,
    pub badge: &'static str,
}

/// Build the 4-column module ID layout (`SOURCES | MODULATORS | PROCESSORS | VCA / OUT`)
/// matching `CompiledZoneGraph::column_layout` (or module declaration order if graph is empty).
pub(crate) fn patchbay_columns(zone: &RackZone) -> [Vec<u16>; 4] {
    let mut cols: [Vec<u16>; 4] = Default::default();
    if let Ok(compiled) = compile_zone_graph(zone) {
        for (op, &col) in compiled.ops.iter().zip(compiled.column_layout.iter()) {
            let c = usize::from(col).min(3);
            cols[c].push(op.module_id);
        }
        return cols;
    }
    for m in &zone.modules {
        let c = usize::from(m.kind.tag().column()).min(3);
        cols[c].push(m.id);
    }
    cols
}

/// Build the ordered horizontal Panel pills for `(rack, zone)`.
/// Pill `0` is always the Rack/Quick overview (`module_id: None`, labeled `"Quick"` when pins
/// exist and `"Rack"` when empty) so all 5 Rack-level parameters stay accessible at all times;
/// subsequent pills correspond to every module in `zone.modules`.
pub(crate) fn rack_panel_pills(rack: &RackPatch, zone: &RackZone) -> Vec<RackPanelPill> {
    let mut pills = Vec::with_capacity(zone.modules.len() + 1);
    pills.push(RackPanelPill {
        module_id: None,
        name: if rack.panel_pins.is_empty() {
            "Rack".into()
        } else {
            "Quick".into()
        },
        badge: if rack.panel_pins.is_empty() {
            "RACK"
        } else {
            "PIN"
        },
    });
    for m in &zone.modules {
        pills.push(RackPanelPill {
            module_id: Some(m.id),
            name: m.name.clone(),
            badge: m.kind.tag().short_badge(),
        });
    }
    pills
}

/// All cables touching `module_id` (outgoing first, then incoming) in declaration order.
pub(crate) fn module_attached_cables(zone: &RackZone, module_id: u16) -> Vec<u16> {
    let mut out: Vec<u16> = zone
        .cables
        .iter()
        .filter(|c| c.from_module == module_id)
        .map(|c| c.id)
        .collect();
    for c in &zone.cables {
        if c.to_module == module_id && !out.contains(&c.id) {
            out.push(c.id);
        }
    }
    out
}

/// Unique human-friendly module name inside `zone` (e.g. `VCO`, `VCO 2`, `Filter 2`).
pub(crate) fn next_module_name(zone: &RackZone, kind: ModuleKindTag) -> String {
    let base = kind.default_name();
    if !zone
        .modules
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(base))
    {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !zone
            .modules
            .iter()
            .any(|m| m.name.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        n += 1;
    }
}

/// Unique human-friendly rack-level modulator name (e.g. `LFO`, `LFO 2`, `Env`, `Env 2`).
pub(crate) fn next_rack_modulator_name(
    rack: &cadence_core::mixer::Rack,
    kind: cadence_core::mixer::RackModKindTag,
) -> String {
    let base = kind.default_name();
    if !rack
        .modulators
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(base))
    {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !rack
            .modulators
            .iter()
            .any(|m| m.name.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        n += 1;
    }
}

impl App {
    /// Active stereo-chain focus for `rack`, falling back cleanly to `Overview` if the
    /// referenced effect or rack modulator no longer exists.
    pub fn rack_chain_focus(&self, rack: RackRef) -> RackChainFocus {
        let focus = self
            .view_state
            .rack_chain_focus
            .get(&rack)
            .copied()
            .unwrap_or_default();
        let Some(rack_obj) = self.rack_ref(rack) else {
            return RackChainFocus::Overview;
        };
        match focus {
            RackChainFocus::Overview | RackChainFocus::Out => focus,
            RackChainFocus::Effect(dev_id) => {
                if rack_obj.chain.iter().any(|d| d.id == dev_id) {
                    focus
                } else {
                    RackChainFocus::Overview
                }
            }
            RackChainFocus::Modulator(mod_id) => {
                if rack_obj.modulator(mod_id).is_some() {
                    focus
                } else {
                    RackChainFocus::Overview
                }
            }
        }
    }

    /// Focus a stereo-chain stage (`Overview`, inline `Effect`, inline `Modulator`, or `Out`)
    /// inside `rack`'s Sound Rack Lens without leaving the Rack deck.
    pub(crate) fn set_rack_chain_focus(&mut self, rack: RackRef, focus: RackChainFocus) {
        if focus == RackChainFocus::Overview {
            self.view_state.rack_chain_focus.remove(&rack);
        } else {
            self.view_state.rack_chain_focus.insert(rack, focus);
        }
        if self.detail == Detail::Rack(rack) {
            let len = self.control_descriptors().len();
            self.workspace
                .set_control_cursor(self.workspace.control_cursor().min(len.saturating_sub(1)));
        }
    }

    /// Active zone index for `rack`, clamped cleanly to `0..rack.zones.len()`.
    pub(crate) fn active_zone_index(&self, rack: &RackPatch) -> usize {
        if rack.zones.is_empty() {
            0
        } else {
            self.workspace
                .rack_ui()
                .zone_cursor
                .min(rack.zones.len() - 1)
        }
    }

    /// Currently visible Eurorack Patchbay target `(rack_id, zone_id)` when a
    /// Voice Sound Rack Lens is shown on its `Patchbay` tab, or `None` otherwise.
    pub fn active_patchbay_target(&self) -> Option<(u64, u16)> {
        if self.workspace.rack_ui().tab != RackTab::Patchbay {
            return None;
        }
        let focused_rack = self
            .workspace
            .layout
            .focused()
            .and_then(|d| match (d.kind, d.target) {
                (DeckKind::Rack, Target::Rack(RackRef::Rack(id))) => Some(id),
                _ => None,
            });
        let rack_id = focused_rack.or_else(|| {
            self.workspace
                .layout
                .visible()
                .into_iter()
                .find_map(|spot| {
                    self.workspace
                        .layout
                        .deck(spot)
                        .and_then(|d| match (d.kind, d.target) {
                            (DeckKind::Rack, Target::Rack(RackRef::Rack(id))) => Some(id),
                            _ => None,
                        })
                })
        })?;
        let patch = self.voice_patch(rack_id)?;
        let zone = patch.zones.get(self.active_zone_index(patch))?;
        Some((rack_id, zone.id))
    }

    /// Active zone reference for Voice Rack `rack_id`.
    pub(crate) fn active_rack_zone(&self, rack_id: Id) -> Option<&RackZone> {
        let patch = self.voice_patch(rack_id)?;
        let idx = self.active_zone_index(patch);
        patch.zones.get(idx)
    }

    /// Currently active Panel pill `(pill_index, Option<module_id>)` for Voice Rack `rack_id`
    /// using an explicit [`RackUiState`].
    pub(crate) fn active_panel_pill_for(
        &self,
        rack_id: Id,
        rack_ui: &RackUiState,
    ) -> Option<(usize, Option<u16>)> {
        let patch = self.voice_patch(rack_id)?;
        let zone_idx = patch.clamp_zone_index(rack_ui.zone_cursor);
        let zone = patch.zones.get(zone_idx)?;
        let pills = rack_panel_pills(patch, zone);
        if pills.is_empty() {
            return None;
        }
        let idx = rack_ui.panel_slot.min(pills.len() - 1);
        Some((idx, pills[idx].module_id))
    }

    /// Currently active Panel pill `(pill_index, Option<module_id>)` for Voice Rack `rack_id`.
    pub(crate) fn active_panel_pill(&self, rack_id: Id) -> Option<(usize, Option<u16>)> {
        self.active_panel_pill_for(rack_id, self.rack_ui_for(rack_id))
    }

    /// Select the Panel pill showing `module_id` (switching to `RackTab::Panel`).
    pub(crate) fn focus_rack_module_panel(&mut self, rack_id: Id, module_id: u16) {
        let Some(patch) = self.voice_patch(rack_id) else {
            return;
        };
        let Some(zone) = patch.zones.get(self.active_zone_index(patch)) else {
            return;
        };
        let pills = rack_panel_pills(patch, zone);
        if let Some(pos) = pills.iter().position(|p| p.module_id == Some(module_id)) {
            self.workspace.rack_ui_mut().panel_slot = pos;
            self.workspace.rack_ui_mut().tab = RackTab::Panel;
            self.workspace.set_control_cursor(0);
            self.workspace.rack_ui_mut().patchbay_cable_id = None;
            let name = pills[pos].name.clone();
            self.status =
                format!("Panel · {name} · Drag knobs · E exact · 0 reset · Q/R-Click pie");
        }
    }

    /// Clamp `zone_cursor`, `rack_panel_slot`, and Patchbay selection against `rack`.
    pub(crate) fn clamp_rack_state(&mut self, rack: &RackPatch) {
        self.workspace.rack_ui_mut().zone_cursor =
            rack.clamp_zone_index(self.workspace.rack_ui().zone_cursor);
        if let Some(zone) = rack.zones.get(self.workspace.rack_ui().zone_cursor) {
            let pills = rack_panel_pills(rack, zone);
            self.workspace.rack_ui_mut().panel_slot = self
                .workspace
                .rack_ui()
                .panel_slot
                .min(pills.len().saturating_sub(1));
            self.clamp_patchbay_state(zone);
        } else {
            self.workspace.rack_ui_mut().panel_slot = 0;
            self.workspace.rack_ui_mut().patchbay_col = 0;
            self.workspace.rack_ui_mut().patchbay_row = 0;
            self.workspace.rack_ui_mut().patchbay_cable_id = None;
        }
    }

    /// Return the currently focused module ID in `rack`'s active zone (from Panel or Patchbay).
    pub(crate) fn focused_rack_module_id(&self, rack: &RackPatch) -> Option<u16> {
        let zone = rack.zones.get(self.active_zone_index(rack))?;
        match self.workspace.rack_ui().tab {
            RackTab::Panel => {
                let pills = rack_panel_pills(rack, zone);
                pills
                    .get(
                        self.workspace
                            .rack_ui()
                            .panel_slot
                            .min(pills.len().saturating_sub(1)),
                    )
                    .and_then(|p| p.module_id)
            }
            RackTab::Patchbay => {
                let cols = patchbay_columns(zone);
                let col = self.workspace.rack_ui().patchbay_col.min(3);
                cols[col]
                    .get(
                        self.workspace
                            .rack_ui()
                            .patchbay_row
                            .min(cols[col].len().saturating_sub(1)),
                    )
                    .copied()
            }
            RackTab::Zones => None,
        }
    }

    /// Clamp `patchbay_col`, `patchbay_row`, and `patchbay_cable_id` to `zone`.
    pub(crate) fn clamp_patchbay_state(&mut self, zone: &RackZone) -> Option<u16> {
        let cols = patchbay_columns(zone);
        let mut col = self.workspace.rack_ui().patchbay_col.min(3);
        if cols[col].is_empty() {
            if let Some(first) = cols.iter().position(|c| !c.is_empty()) {
                col = first;
            } else {
                self.workspace.rack_ui_mut().patchbay_col = 0;
                self.workspace.rack_ui_mut().patchbay_row = 0;
                self.workspace.rack_ui_mut().patchbay_cable_id = None;
                return None;
            }
        }
        let row = self
            .workspace
            .rack_ui()
            .patchbay_row
            .min(cols[col].len().saturating_sub(1));
        self.workspace.rack_ui_mut().patchbay_col = col;
        self.workspace.rack_ui_mut().patchbay_row = row;
        if let Some(cid) = self.workspace.rack_ui().patchbay_cable_id {
            if zone.cable(cid).is_none() {
                self.workspace.rack_ui_mut().patchbay_cable_id = None;
            }
        }
        cols[col].get(row).copied()
    }

    /// Move Patchbay cursor onto a specific module ID if present in `zone`, clearing any
    /// previously selected cable so subsequent actions target the newly focused module.
    pub(crate) fn focus_patchbay_module(&mut self, zone: &RackZone, module_id: u16) {
        let cols = patchbay_columns(zone);
        for (c, col) in cols.iter().enumerate() {
            if let Some(r) = col.iter().position(|&id| id == module_id) {
                self.workspace.rack_ui_mut().patchbay_col = c;
                self.workspace.rack_ui_mut().patchbay_row = r;
                self.workspace.rack_ui_mut().patchbay_cable_id = None;
                return;
            }
        }
    }

    /// Read-only lookup of the focused Patchbay module ID for `zone` under an explicit [`RackUiState`].
    pub(crate) fn focused_patchbay_module_in_for(
        &self,
        zone: &RackZone,
        rack_ui: &RackUiState,
    ) -> Option<u16> {
        let cols = patchbay_columns(zone);
        let mut col = rack_ui.patchbay_col.min(3);
        if cols[col].is_empty() {
            col = cols.iter().position(|c| !c.is_empty())?;
        }
        let row = rack_ui.patchbay_row.min(cols[col].len().saturating_sub(1));
        cols[col].get(row).copied()
    }

    /// Read-only lookup of the focused Patchbay module ID for `zone`.
    pub(crate) fn focused_patchbay_module_in(&self, zone: &RackZone) -> Option<u16> {
        self.focused_patchbay_module_in_for(zone, self.workspace.rack_ui())
    }

    /// Cycle between `RackTab::{Panel, Patchbay, Zones}` (`H`/`L`).
    pub fn step_rack_tab(&mut self, delta: i8) {
        self.workspace.rack_ui_mut().tab = self.workspace.rack_ui().tab.cycle(i32::from(delta));
        self.workspace.set_control_cursor(0);
        self.workspace.rack_ui_mut().patchbay_cable_id = None;
        if let Detail::Rack(RackRef::Rack(id)) = self.detail {
            if let Some(zone) = self.active_rack_zone(id).cloned() {
                if self.workspace.rack_ui().tab == RackTab::Patchbay {
                    self.clamp_patchbay_state(&zone);
                }
            }
        }
        self.status = match self.workspace.rack_ui().tab {
            RackTab::Panel => {
                "Rack · Panel · Drag knobs · E exact · 0 reset · C add module · Q/R-Click pie"
                    .into()
            }
            RackTab::Patchbay => {
                "Rack · Patchbay · Drag port→port patch · C add module · X cut · Q/R-Click pie"
                    .into()
            }
            RackTab::Zones => {
                "Rack · Zones · Drag knobs · C add · D dup · X remove · Q/R-Click pie".into()
            }
        };
    }

    pub(crate) fn patchbay_cable_summary(&self, zone: &RackZone, cable_id: u16) -> String {
        let Some(c) = zone.cable(cable_id) else {
            return format!("Cable c{cable_id}");
        };
        let from_name = zone
            .module(c.from_module)
            .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
        let (to_name, to_kind) = zone.module(c.to_module).map_or_else(
            || (format!("m{}", c.to_module), ModuleKindTag::Out),
            |m| (m.name.clone(), m.kind.tag()),
        );
        let amt = format_cable_amount(to_kind, c.to_port, c.amount);
        let is_fb = compile_zone_graph(zone)
            .ok()
            .and_then(|g| g.cable_index_for_id(cable_id).map(|i| g.cables[i].feedback))
            .unwrap_or(false);
        let fb = if is_fb { " [z-1]" } else { "" };
        format!(
            "Cable c{cable_id} · {from_name} → {to_name}.{} ({amt}){fb}",
            c.to_port.slug()
        )
    }

    pub(crate) fn describe_patchbay_cable(&self, zone: &RackZone, cable_id: u16) -> String {
        let summary = self.patchbay_cable_summary(zone, cable_id);
        if zone.cable(cable_id).is_some() {
            format!("{summary} · E/Dbl-Click amt · X cut · Q/R-Click pie")
        } else {
            summary
        }
    }

    /// Open the Sample / Waveform deck for a Sampler module inside `rack_id` (`W`).
    pub(crate) fn rack_open_waveform(&mut self, rack_id: Id) -> Result<Outcome> {
        if let Some((rack, zone, module)) = self.sampler_target_for_rack(rack_id) {
            self.open_sample_deck_for(rack, zone, module)
        } else {
            self.status = "Add a Sampler module first (press a or B) to open Waveform deck".into();
            Ok(Outcome::default())
        }
    }

    pub(crate) fn rename_focused_rack_item(&mut self, rack_id: Id) -> Result<Outcome> {
        if self.voice_patch(rack_id).is_none() {
            return self.begin_rename_entity(EntityRef::Rack(RackRef::Rack(rack_id)));
        }
        match self.workspace.rack_ui().tab {
            RackTab::Patchbay => {
                if let Some(zone) = self.active_rack_zone(rack_id).cloned() {
                    if let Some(mod_id) = self.focused_patchbay_module_in(&zone) {
                        return self.begin_rack_rename_module(rack_id, zone.id, mod_id);
                    }
                }
                self.begin_rename_entity(EntityRef::Rack(RackRef::Rack(rack_id)))
            }
            RackTab::Panel => {
                if let Some(ctrl) = self.selected_control() {
                    match ctrl.target {
                        ControlTarget::Effect(device) => {
                            return self.begin_rename_entity(EntityRef::Effect(device));
                        }
                        ControlTarget::Duck(id)
                        | ControlTarget::DuckDepth(id)
                        | ControlTarget::DuckRecovery(id) => {
                            return self.begin_workflow(WorkflowKind::EditDuck(id));
                        }
                        _ if matches!(
                            ctrl.group,
                            "OUT" | "ROUTING" | "SENDS" | "CHAIN" | "DUCK"
                        ) =>
                        {
                            return self
                                .begin_rename_entity(EntityRef::Rack(RackRef::Rack(rack_id)));
                        }
                        _ => {}
                    }
                }
                if let Some((_, Some(mod_id))) = self.active_panel_pill(rack_id) {
                    if let Some(zone_id) = self.active_rack_zone(rack_id).map(|z| z.id) {
                        return self.begin_rack_rename_module(rack_id, zone_id, mod_id);
                    }
                }
                if let Some(ctrl) = self.selected_control() {
                    if ctrl.group == "QUICK" {
                        if let ControlTarget::Param(addr) = ctrl.target {
                            if let Some((r_id, target)) = addr.as_voice() {
                                if r_id == rack_id {
                                    if let Some(pin_idx) = self.voice_patch(rack_id).and_then(|p| {
                                        p.panel_pins.iter().position(|pin| pin.target == target)
                                    }) {
                                        return self.begin_rack_rename_pin(rack_id, pin_idx);
                                    }
                                }
                            }
                        }
                    }
                }
                self.begin_rename_entity(EntityRef::Rack(RackRef::Rack(rack_id)))
            }
            RackTab::Zones => {
                if let Some(ctrl) = self.selected_control() {
                    if matches!(ctrl.group, "ZONE" | "VOICE") {
                        return self.begin_zone_field_value_input(
                            rack_id,
                            ZoneControl::Name,
                            String::new(),
                        );
                    }
                }
                self.begin_rename_entity(EntityRef::Rack(RackRef::Rack(rack_id)))
            }
        }
    }

    pub(crate) fn rack_patchbay_navigate_edge(&mut self, zone: &RackZone, end: bool) {
        let cols = patchbay_columns(zone);
        let _ = self.clamp_patchbay_state(zone);
        let len = cols[self.workspace.rack_ui().patchbay_col].len();
        if len > 0 {
            self.workspace.rack_ui_mut().patchbay_row = if end { len - 1 } else { 0 };
            self.workspace.rack_ui_mut().patchbay_cable_id = None;
        }
        self.update_patchbay_status(zone);
    }

    pub(crate) fn rack_patchbay_connect(&mut self, rack_id: Id) -> Option<Result<Outcome>> {
        let zone = self.active_rack_zone(rack_id)?.clone();
        let focused_mod = self.clamp_patchbay_state(&zone);
        if let Some(cid) = self.workspace.rack_ui().patchbay_cable_id {
            return Some(self.open_rack_repatch_cable_picker(rack_id, zone.id, cid));
        }
        let Some(mod_id) = focused_mod else {
            return Some(Ok(Outcome::default()));
        };
        Some(self.open_rack_connect_cable_picker(rack_id, zone.id, mod_id))
    }

    pub(crate) fn rack_patchbay_edit_cable_amount(
        &mut self,
        rack_id: Id,
    ) -> Option<Result<Outcome>> {
        let zone = self.active_rack_zone(rack_id)?.clone();
        let focused_mod = self.clamp_patchbay_state(&zone);
        if let Some(cid) = self.workspace.rack_ui().patchbay_cable_id {
            let addr = ParamRef::Cable {
                rack: rack_id,
                zone: zone.id,
                cable: cid,
            };
            return Some(self.begin_param_value_input(addr, String::new()));
        }
        let Some(mod_id) = focused_mod else {
            return Some(Ok(Outcome::default()));
        };
        let attached = module_attached_cables(&zone, mod_id);
        if attached.is_empty() {
            self.status = "No cables attached to this module · press c to patch".into();
            return Some(Ok(Outcome::default()));
        }
        if attached.len() == 1 {
            let cid = attached[0];
            self.workspace.rack_ui_mut().patchbay_cable_id = Some(cid);
            let addr = ParamRef::Cable {
                rack: rack_id,
                zone: zone.id,
                cable: cid,
            };
            return Some(self.begin_param_value_input(addr, String::new()));
        }
        Some(self.open_rack_select_cable_picker(rack_id, zone.id, &attached))
    }

    pub(crate) fn rack_patchbay_delete_focused(&mut self, rack_id: Id) -> Option<Result<Outcome>> {
        let zone = self.active_rack_zone(rack_id)?.clone();
        let focused_mod = self.clamp_patchbay_state(&zone);
        if let Some(cid) = self.workspace.rack_ui().patchbay_cable_id {
            self.workspace.rack_ui_mut().patchbay_cable_id = None;
            return Some(self.apply_rack_disconnect_cable(rack_id, zone.id, cid));
        }
        let Some(mod_id) = focused_mod else {
            return Some(Ok(Outcome::default()));
        };
        Some(self.apply_rack_remove_module(rack_id, zone.id, mod_id))
    }

    pub(crate) fn rack_patchbay_enter(&mut self, rack_id: Id) -> Option<Result<Outcome>> {
        let zone = self.active_rack_zone(rack_id)?.clone();
        let focused_mod = self.clamp_patchbay_state(&zone);
        if let Some(cid) = self.workspace.rack_ui().patchbay_cable_id {
            let addr = ParamRef::Cable {
                rack: rack_id,
                zone: zone.id,
                cable: cid,
            };
            return Some(self.begin_param_value_input(addr, String::new()));
        }
        if let Some(mod_id) = focused_mod {
            self.focus_rack_module_panel(rack_id, mod_id);
        }
        Some(Ok(Outcome::default()))
    }

    pub(crate) fn update_patchbay_status(&mut self, zone: &RackZone) {
        if let Some(cid) = self.workspace.rack_ui().patchbay_cable_id {
            self.status = self.describe_patchbay_cable(zone, cid);
            return;
        }
        let col_title = PATCHBAY_COLUMNS[self.workspace.rack_ui().patchbay_col.min(3)];
        if let Some(mid) = self.focused_patchbay_module_in(zone) {
            if let Some(m) = zone.module(mid) {
                let attached = module_attached_cables(zone, mid).len();
                self.status = format!(
                    "Patchbay · {col_title} · {} ({}) · {attached} cable{} · Drag port to patch · Enter panel",
                    m.name,
                    m.kind.tag().short_badge(),
                    if attached == 1 { "" } else { "s" }
                );
                return;
            }
        }
        self.status = format!("Patchbay · {col_title}");
    }

    pub(crate) fn update_zone_tab_status(&mut self, rack_id: Id) {
        if let Some(patch) = self.voice_patch(rack_id) {
            let idx = self.active_zone_index(patch);
            if let Some(z) = patch.zones.get(idx) {
                self.status = format!(
                    "Zone {}/{}: {} ({}–{}, root {}) · Drag knobs · C add · D dup · X del · Q/R-Click pie",
                    idx + 1,
                    patch.zones.len(),
                    z.name,
                    cadence_core::music::note_name(z.low_midi),
                    cadence_core::music::note_name(z.high_midi),
                    cadence_core::music::note_name(z.root_midi),
                );
            }
        }
    }

    /// Reset the currently selected Patchbay cable back to its port default (`0` / `Alt+Left-Click`).
    pub(crate) fn reset_patchbay_cable(&mut self, rack_id: Id) -> Result<Outcome> {
        let Some(cable_id) = self.workspace.rack_ui().patchbay_cable_id else {
            return Ok(Outcome::default());
        };
        let Some(zone_id) = self.active_rack_zone(rack_id).map(|z| z.id) else {
            return Ok(Outcome::default());
        };
        self.reset_param_default(ParamRef::Cable {
            rack: rack_id,
            zone: zone_id,
            cable: cable_id,
        })
    }

    /// Reorder the active Quick Panel pin.
    #[cfg(test)]
    pub(crate) fn reorder_panel_pin(&mut self, rack_id: Id, delta: isize) -> Result<Outcome> {
        let Some((_, None)) = self.active_panel_pill(rack_id) else {
            return Ok(Outcome::default());
        };
        let Some(ControlTarget::Param(addr)) = self.selected_control().map(|c| c.target) else {
            return Ok(Outcome::default());
        };
        let Some((r_id, target)) = addr.as_voice() else {
            return Ok(Outcome::default());
        };
        if r_id != rack_id {
            return Ok(Outcome::default());
        }
        let patch = self.voice_patch(rack_id).context("Sound Rack missing")?;
        let Some(pos) = patch.panel_pins.iter().position(|pin| pin.target == target) else {
            return Ok(Outcome::default());
        };
        let len = patch.panel_pins.len();
        let next = (pos as isize + delta).clamp(0, len.saturating_sub(1) as isize) as usize;
        if next == pos {
            return Ok(Outcome::default());
        }
        let pin = patch.panel_pins[pos].clone();
        let label = format!("Moved pin '{}' → #{}", pin.label, next + 1);
        let out = self.commit(
            vec![Edit::PinPanelControl {
                rack: rack_id,
                pin,
                index: Some(next),
            }],
            label,
        )?;
        // Track the moved pin in `control_cursor`.
        if let Some(new_idx) = self
            .control_descriptors()
            .iter()
            .position(|c| matches!(c.target, ControlTarget::Param(a) if a == addr))
        {
            self.workspace.set_control_cursor(new_idx);
        }
        Ok(out)
    }

    /// Reorder the active Rack zone.
    #[cfg(test)]
    pub(crate) fn reorder_rack_zone(&mut self, rack_id: Id, delta: isize) -> Result<Outcome> {
        let patch = self.voice_patch(rack_id).context("Sound Rack missing")?;
        let len = patch.zones.len();
        if len <= 1 {
            return Ok(Outcome::default());
        }
        let cur = self.active_zone_index(patch);
        let next = (cur as isize + delta).clamp(0, len.saturating_sub(1) as isize) as usize;
        if next == cur {
            return Ok(Outcome::default());
        }
        let zone_id = patch.zones[cur].id;
        let zname = patch.zones[cur].name.clone();
        let out = self.commit(
            vec![Edit::ReorderRackZone {
                rack: rack_id,
                zone: zone_id,
                target_index: next,
            }],
            format!("Moved zone '{zname}' → #{}", next + 1),
        )?;
        self.workspace.rack_ui_mut().zone_cursor = next;
        Ok(out)
    }

    pub(crate) fn delete_focused_panel_module(&mut self, rack_id: Id) -> Result<Outcome> {
        let Some((_, module_opt)) = self.active_panel_pill(rack_id) else {
            return Ok(Outcome::default());
        };
        let Some(module_id) = module_opt else {
            self.status = "Select a module pill to delete a module · Q / Right-Click unpins".into();
            return Ok(Outcome::default());
        };
        let zone_id = self
            .active_rack_zone(rack_id)
            .context("Active zone missing")?
            .id;
        self.apply_rack_remove_module(rack_id, zone_id, module_id)
    }

    /// Pin or unpin any Rack/Zone/Module/Cable `ParamRef` on its owning Rack Quick Panel.
    pub(crate) fn rack_toggle_pin_address(&mut self, addr: ParamRef) -> Result<Outcome> {
        let Some((rack_id, target)) = addr.as_voice() else {
            bail!("Only Rack, Zone, Module, or Cable parameters can be pinned to Quick Panel");
        };
        let patch = self.voice_patch(rack_id).context("Sound Rack missing")?;
        if let Some(pin_idx) = patch.panel_pins.iter().position(|pin| pin.target == target) {
            return self.apply_rack_unpin_control(rack_id, pin_idx);
        }
        ensure!(
            patch.panel_pins.len() < MAX_PANEL_PINS,
            "Quick Panel already has the maximum {MAX_PANEL_PINS} pins"
        );
        let label = self.default_pin_label(patch, target);
        self.apply_rack_pin_control(rack_id, PanelPin { target, label })
    }

    pub(crate) fn default_pin_label(&self, rack: &RackPatch, target: InstrumentParam) -> String {
        match target {
            InstrumentParam::Rack { param } => format!("Rack {}", param.label()),
            InstrumentParam::Zone { zone, param } => {
                if rack.zones.len() > 1 {
                    let zname = rack
                        .zone(zone)
                        .map_or_else(|| format!("z{zone}"), |z| z.name.clone());
                    format!("{zname} {}", param.label())
                } else {
                    param.label().into()
                }
            }
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => {
                let mname = rack
                    .zone(zone)
                    .and_then(|z| z.module(module))
                    .map_or_else(|| format!("m{module}"), |m| m.name.clone());
                format!("{mname} {}", param.label())
            }
            InstrumentParam::Cable { zone, cable } => {
                if let Some(z) = rack.zone(zone) {
                    if let Some(c) = z.cable(cable) {
                        let from = z
                            .module(c.from_module)
                            .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
                        let to = z
                            .module(c.to_module)
                            .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
                        return format!("{from}→{to}.{}", c.to_port.short_label());
                    }
                }
                format!("Cable c{cable}")
            }
        }
    }

    pub(crate) fn delete_active_rack_zone(&mut self, rack_id: Id) -> Result<Outcome> {
        let patch = self.voice_patch(rack_id).context("Sound Rack missing")?;
        ensure!(
            patch.zones.len() > 1,
            "Cannot remove the last zone in a Rack"
        );
        let idx = self.active_zone_index(patch);
        let zone = &patch.zones[idx];
        let zone_id = zone.id;
        let zname = zone.name.clone();
        let out = self.commit(
            vec![Edit::RemoveRackZone {
                rack: rack_id,
                zone: zone_id,
            }],
            format!("Removed zone '{zname}' (z{zone_id}) · Cmd/Ctrl+Z undoes"),
        )?;
        let new_len = self.voice_patch(rack_id).map_or(1, |p| p.zones.len());
        self.workspace.rack_ui_mut().zone_cursor = idx.min(new_len.saturating_sub(1));
        self.workspace.rack_ui_mut().panel_slot = 0;
        self.workspace.rack_ui_mut().patchbay_cable_id = None;
        Ok(out)
    }

    // --- Action handlers for modular authoring ---

    pub(super) fn apply_rack_add_module(
        &mut self,
        rack: Id,
        zone_id: u16,
        kind: ModuleKindTag,
        name: Option<String>,
    ) -> Result<Outcome> {
        ensure!(
            kind != ModuleKindTag::Out,
            "Each Rack zone already has a single mandatory Out module"
        );
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        ensure!(
            zone.modules.len() < MAX_MODULES_PER_ZONE,
            "Zone '{}' already has the maximum {MAX_MODULES_PER_ZONE} modules",
            zone.name
        );
        if kind == ModuleKindTag::Resonator {
            let res_count = zone
                .modules
                .iter()
                .filter(|m| m.kind.tag() == ModuleKindTag::Resonator)
                .count();
            ensure!(
                res_count < MAX_RESONATORS_PER_ZONE,
                "Zone '{}' already has the maximum {MAX_RESONATORS_PER_ZONE} Resonator modules",
                zone.name
            );
        }
        let mod_id = zone.next_module_id();
        let resolved_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| next_module_name(zone, kind));
        let module = RackModule::new(mod_id, resolved_name.clone(), kind.default_kind());
        let label = format!("Added {} '{}' (m{mod_id})", kind.label(), resolved_name);
        let out = self.commit(
            vec![Edit::AddRackModule {
                rack,
                zone: zone_id,
                module,
            }],
            label,
        )?;
        if let Some(updated_zone) = self
            .voice_patch(rack)
            .and_then(|p| p.zone(zone_id))
            .cloned()
        {
            self.focus_patchbay_module(&updated_zone, mod_id);
            if self.workspace.rack_ui().tab == RackTab::Panel {
                let patch = self.voice_patch(rack).context("Sound Rack missing")?;
                let pills = rack_panel_pills(patch, &updated_zone);
                if let Some(pos) = pills.iter().position(|p| p.module_id == Some(mod_id)) {
                    self.workspace.rack_ui_mut().panel_slot = pos;
                    self.workspace.set_control_cursor(0);
                }
            }
        }
        Ok(out)
    }

    pub(super) fn apply_rack_remove_module(
        &mut self,
        rack: Id,
        zone_id: u16,
        module_id: u16,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let m = zone
            .module(module_id)
            .with_context(|| format!("Module m{module_id} missing"))?;
        ensure!(
            m.kind.tag() != ModuleKindTag::Out,
            "Cannot delete the mandatory Out module"
        );
        let name = m.name.clone();
        let out = self.commit(
            vec![Edit::RemoveRackModule {
                rack,
                zone: zone_id,
                module: module_id,
            }],
            format!("Removed module '{name}' (m{module_id}) · Cmd/Ctrl+Z undoes"),
        )?;
        if let Some(updated_zone) = self
            .voice_patch(rack)
            .and_then(|p| p.zone(zone_id))
            .cloned()
        {
            self.clamp_patchbay_state(&updated_zone);
            let patch = self.voice_patch(rack).context("Sound Rack missing")?;
            let pills = rack_panel_pills(patch, &updated_zone);
            self.workspace.rack_ui_mut().panel_slot = self
                .workspace
                .rack_ui()
                .panel_slot
                .min(pills.len().saturating_sub(1));
            self.workspace.set_control_cursor(0);
        }
        Ok(out)
    }

    pub(super) fn apply_rack_rename_module(
        &mut self,
        rack: Id,
        zone_id: u16,
        module_id: u16,
        name: String,
    ) -> Result<Outcome> {
        let trimmed = name.trim().to_string();
        ensure!(!trimmed.is_empty(), "Module name cannot be empty");
        let label = format!("Renamed module m{module_id} → '{trimmed}'");
        self.commit(
            vec![Edit::RenameRackModule {
                rack,
                zone: zone_id,
                module: module_id,
                name: trimmed,
            }],
            label,
        )
    }

    pub(super) fn apply_rack_set_module_bypass(
        &mut self,
        rack: Id,
        zone_id: u16,
        module_id: u16,
        bypassed: bool,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let module = zone
            .module(module_id)
            .with_context(|| format!("Module m{module_id} missing"))?;
        ensure!(
            !(bypassed && !module.kind.tag().is_bypassable()),
            "Mandatory Out module '{}' cannot be bypassed",
            module.name
        );
        let name = module.name.clone();
        let verb = if bypassed { "Bypassed" } else { "Active" };
        self.commit(
            vec![Edit::SetRackModuleBypass {
                rack,
                zone: zone_id,
                module: module_id,
                bypassed,
            }],
            format!("{verb} {name}"),
        )
    }

    pub(super) fn apply_rack_set_zone_muted(
        &mut self,
        rack: Id,
        zone_id: u16,
        muted: bool,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let name = zone.name.clone();
        let verb = if muted { "Muted" } else { "Unmuted" };
        self.commit(
            vec![Edit::SetRackZoneMuted {
                rack,
                zone: zone_id,
                muted,
            }],
            format!("{verb} zone {name}"),
        )
    }

    pub(super) fn apply_rack_set_zone_solo(
        &mut self,
        rack: Id,
        zone_id: u16,
        solo: bool,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let name = zone.name.clone();
        let verb = if solo { "Soloed" } else { "Unsoloed" };
        self.commit(
            vec![Edit::SetRackZoneSolo {
                rack,
                zone: zone_id,
                solo,
            }],
            format!("{verb} zone {name}"),
        )
    }

    pub(super) fn apply_rack_connect_cable(
        &mut self,
        rack: Id,
        zone_id: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        amount: f32,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        ensure!(
            zone.cables.len() < MAX_CABLES_PER_ZONE,
            "Zone '{}' already has the maximum {MAX_CABLES_PER_ZONE} cables",
            zone.name
        );
        let from_m = zone
            .module(from_module)
            .with_context(|| format!("Source module m{from_module} missing"))?;
        ensure!(
            from_m.kind.tag().has_output(),
            "Module '{}' ({}) has no patchable output",
            from_m.name,
            from_m.kind.tag().label()
        );
        let to_m = zone
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?;
        ensure!(
            to_m.kind.tag().accepts_in_port(to_port),
            "Module '{}' ({}) does not accept port '{}'",
            to_m.name,
            to_m.kind.tag().label(),
            to_port.slug()
        );
        let cable_id = zone.next_cable_id();
        let cable = PatchCable::new(cable_id, from_module, to_module, to_port, amount);
        let amt_str = format_cable_amount(to_m.kind.tag(), to_port, amount);
        let label = format!(
            "Patched {} → {}.{} ({amt_str})",
            from_m.name,
            to_m.name,
            to_port.slug()
        );
        let out = self.commit(
            vec![Edit::ConnectCable {
                rack,
                zone: zone_id,
                cable,
            }],
            label,
        )?;
        self.workspace.rack_ui_mut().patchbay_cable_id = Some(cable_id);
        Ok(out)
    }

    pub(super) fn apply_rack_disconnect_cable(
        &mut self,
        rack: Id,
        zone_id: u16,
        cable_id: u16,
    ) -> Result<Outcome> {
        let out = self.commit(
            vec![Edit::DisconnectCable {
                rack,
                zone: zone_id,
                cable: cable_id,
            }],
            format!("Cut cable c{cable_id} · Cmd/Ctrl+Z undoes"),
        )?;
        if self.workspace.rack_ui().patchbay_cable_id == Some(cable_id) {
            self.workspace.rack_ui_mut().patchbay_cable_id = None;
        }
        Ok(out)
    }

    /// Re-patch an existing cable's destination `(to_module, to_port)` in place, preserving its
    /// `cable_id` and every Quick Panel pin, Modulation, Control link, and Macro binding targeting it.
    pub(crate) fn apply_rack_repatch_cable(
        &mut self,
        rack_id: Id,
        zone_id: u16,
        cable_id: u16,
        to_module: u16,
        to_port: InPort,
    ) -> Result<Outcome> {
        let mut voice = self
            .voice_patch(rack_id)
            .context("Sound Rack missing")?
            .clone();
        let zone = voice
            .zone_mut(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let existing = *zone
            .cable(cable_id)
            .with_context(|| format!("Cable c{cable_id} missing"))?;
        let from_module = existing.from_module;
        ensure!(
            !zone.cables.iter().any(|c| {
                c.id != cable_id
                    && c.from_module == from_module
                    && c.to_module == to_module
                    && c.to_port == to_port
            }),
            "Cable from m{from_module} → m{to_module}.{} already exists",
            to_port.slug()
        );
        let to_kind = zone
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?
            .kind
            .tag();
        let old_to_kind = zone.module(existing.to_module).map(|m| m.kind.tag());
        let (lo, hi) = cadence_core::rack::cable_amount_range(to_kind, to_port);
        let next_amount = if (lo..=hi).contains(&existing.amount)
            && ((existing.to_port == to_port && old_to_kind == Some(to_kind))
                || (existing.to_port == InPort::In) == (to_port == InPort::In))
        {
            existing.amount
        } else {
            cable_default_amount(to_kind, to_port)
        };
        let from_name = zone
            .module(from_module)
            .map_or_else(|| format!("m{from_module}"), |m| m.name.clone());
        let to_name = zone
            .module(to_module)
            .map_or_else(|| format!("m{to_module}"), |m| m.name.clone());
        if let Some(c) = zone.cable_mut(cable_id) {
            c.to_module = to_module;
            c.to_port = to_port;
            c.amount = next_amount;
        }
        voice.validate()?;
        let out = self.commit(
            vec![Edit::UpdateRackVoice { id: rack_id, voice }],
            format!(
                "Re-patched c{cable_id} · {from_name} → {to_name}.{} ({})",
                to_port.slug(),
                format_cable_amount(to_kind, to_port, next_amount)
            ),
        )?;
        self.workspace.rack_ui_mut().patchbay_cable_id = Some(cable_id);
        Ok(out)
    }

    pub(super) fn apply_rack_pin_control(&mut self, rack: Id, pin: PanelPin) -> Result<Outcome> {
        let display = pin.label.clone();
        self.commit(
            vec![Edit::PinPanelControl {
                rack,
                pin,
                index: None,
            }],
            format!("Pinned '{display}' to Quick Panel"),
        )
    }

    pub(super) fn apply_rack_unpin_control(&mut self, rack: Id, index: usize) -> Result<Outcome> {
        let out = self.commit(
            vec![Edit::UnpinPanelControl { rack, index }],
            format!(
                "Unpinned control #{} from Quick Panel · Cmd/Ctrl+Z undoes",
                index + 1
            ),
        )?;
        if let Some(patch) = self.voice_patch(rack) {
            if let Some(zone) = patch.zones.get(self.active_zone_index(patch)) {
                let pills = rack_panel_pills(patch, zone);
                self.workspace.rack_ui_mut().panel_slot = self
                    .workspace
                    .rack_ui()
                    .panel_slot
                    .min(pills.len().saturating_sub(1));
                self.workspace.set_control_cursor(0);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounce::{BounceScope, BounceTarget};
    use crate::view::{DeckView, ModuleVisualView, RackLensVisualView};
    use cadence_core::presets::RackPreset;
    use cadence_core::rack::{
        module_sample_key, DriveModule, EnvModule, FilterModule, InPort, LfoModule, LoFiModule,
        ModuleKind, NoiseModule, OutModule, PanelPin, PatchCable, RackModule, RackPatch,
        RackTemplate, ResonatorModule, SamplerModule, VcaModule, VcoModule,
    };
    use cadence_core::runtime::AudioSnapshot;
    use cadence_core::sampler::SampleLoopMode;

    /// Build a minimal valid 16-bit mono PCM WAV with embedded RIFF `smpl` and `inst` chunks
    /// via the authoritative `cadence_core::sampler::write_wav_with_metadata` SPOT codec.
    fn write_synthetic_wav_with_riff_meta(
        path: &Path,
        frames: usize,
        root_midi: u8,
        low_midi: u8,
        high_midi: u8,
        loop_start: u32,
        loop_end: u32,
    ) {
        let samples: Vec<f32> = (0..frames)
            .map(|i| (i as f32 * 0.05).sin() * 0.36)
            .collect();
        let meta = cadence_core::sampler::SampleMetadata {
            root_midi,
            has_root: true,
            low_midi: Some(low_midi),
            high_midi: Some(high_midi),
            low_vel: Some(1),
            high_vel: Some(127),
            loop_mode: SampleLoopMode::Forward,
            loop_start: loop_start as usize,
            loop_end: loop_end as usize,
            ..Default::default()
        };
        cadence_core::sampler::write_wav_with_metadata(path, &samples, None, 48_000, &meta)
            .unwrap();
    }

    fn voice_rack_view(app: &App) -> crate::view::VoiceRackView {
        let snap = AudioSnapshot {
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, "silent");
        fv.decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Rack(r) => match r.visual {
                    RackLensVisualView::Voice(v) => Some(*v),
                    RackLensVisualView::Bus(_) | RackLensVisualView::Missing => None,
                },
                _ => None,
            })
            .expect("VoiceRackView must be visible")
    }

    #[test]
    fn rack_creation_and_modular_actions_roundtrip_with_undo() {
        let mut app = App::new_in_memory(Project::demo(), "rack-actions.json".into()).unwrap();

        // 1. Creating unified Voice Racks from each template.
        for (expected_name, tmpl) in [
            ("LeadX", RackTemplate::Synth),
            ("SmpX", RackTemplate::Sampler),
            ("KitX", RackTemplate::Kit),
            ("RackX", RackTemplate::Modular),
        ] {
            app.apply(Action::CreateRack {
                name: expected_name.into(),
                role: RackRole::Voice,
                sound: Some(workflow::SoundChoice::Template(tmpl)),
            })
            .unwrap();
            let r = app
                .project()
                .racks
                .iter()
                .find(|r| r.name == expected_name)
                .expect("created Sound Rack");
            assert_eq!(r.voice_patch(), Some(&RackPatch::from_template(tmpl)));
        }

        // Focus `LeadX` for modular authoring actions.
        let lead_id = app
            .project()
            .racks
            .iter()
            .find(|r| r.name == "LeadX")
            .unwrap()
            .id;
        app.open_rack(RackRef::Rack(lead_id)).unwrap();
        let zone0_id = app.voice_patch(lead_id).unwrap().zones[0].id;
        let initial_mods = app.voice_patch(lead_id).unwrap().zones[0].modules.len();

        // 2. Module add / rename / remove + Undo.
        app.apply(Action::RackAddModule {
            rack: lead_id,
            zone: zone0_id,
            kind: ModuleKindTag::Vco,
            name: Some("Sub Osc".into()),
        })
        .unwrap();
        assert_eq!(
            app.voice_patch(lead_id).unwrap().zones[0].modules.len(),
            initial_mods + 1
        );
        let sub_osc_id = app.voice_patch(lead_id).unwrap().zones[0]
            .modules
            .iter()
            .find(|m| m.name == "Sub Osc")
            .unwrap()
            .id;
        app.apply(Action::RackRenameModule {
            rack: lead_id,
            zone: zone0_id,
            module: sub_osc_id,
            name: "Harm Osc".into(),
        })
        .unwrap();
        assert!(app.voice_patch(lead_id).unwrap().zones[0]
            .modules
            .iter()
            .any(|m| m.name == "Harm Osc"));
        app.apply(Action::RackAddModule {
            rack: lead_id,
            zone: zone0_id,
            kind: ModuleKindTag::Drive,
            name: None,
        })
        .unwrap();
        app.apply(Action::RackAddModule {
            rack: lead_id,
            zone: zone0_id,
            kind: ModuleKindTag::LoFi,
            name: None,
        })
        .unwrap();
        app.apply(Action::RackRemoveModule {
            rack: lead_id,
            zone: zone0_id,
            module: sub_osc_id,
        })
        .unwrap();
        assert!(!app.voice_patch(lead_id).unwrap().zones[0]
            .modules
            .iter()
            .any(|m| m.name == "Harm Osc"));
        app.apply(Action::Undo).unwrap();
        assert!(app.voice_patch(lead_id).unwrap().zones[0]
            .modules
            .iter()
            .any(|m| m.name == "Harm Osc"));

        // 3. Patch & unpatch including feedback cable using ASCII `"z-1"` (never `"z⁻¹"`).
        // Default Synth zone has VCO (#1) -> Filter (#2). Patching Filter -> VCO.fm_in creates feedback.
        app.apply(Action::RackConnectCable {
            rack: lead_id,
            zone: zone0_id,
            from_module: 2,
            to_module: 1,
            to_port: InPort::FmIn,
            amount: 0.5,
        })
        .unwrap();
        app.workspace.rack_ui_mut().tab = RackTab::Patchbay;
        let rv = voice_rack_view(&app);
        assert!(rv.patchbay.has_feedback);
        assert_eq!(rv.patchbay.feedback_badge, "z-1");
        let fb_cable = rv
            .patchbay
            .cables
            .iter()
            .find(|c| c.from_module == 2 && c.to_module == 1 && c.to_port == InPort::FmIn)
            .expect("feedback cable must appear in PatchbayDeckView");
        assert!(fb_cable.feedback);
        assert!(
            fb_cable.label.contains("z-1"),
            "feedback label must use ASCII z-1, got {:?}",
            fb_cable.label
        );
        assert!(!fb_cable.label.contains("z⁻¹"));
        let fb_id = fb_cable.cable_id;

        app.apply(Action::RackDisconnectCable {
            rack: lead_id,
            zone: zone0_id,
            cable: fb_id,
        })
        .unwrap();
        assert!(app.voice_patch(lead_id).unwrap().zones[0]
            .cable(fb_id)
            .is_none());
        assert!(!voice_rack_view(&app).patchbay.has_feedback);
        app.workspace.rack_ui_mut().tab = RackTab::Panel;

        // 4. Pin & unpin controls.
        let before_pins = app.voice_patch(lead_id).unwrap().panel_pins.len();
        app.apply(Action::RackPinControl {
            rack: lead_id,
            pin: PanelPin {
                target: InstrumentParam::Module {
                    zone: zone0_id,
                    module: 1,
                    param: ModuleParam::Tune,
                },
                label: "Osc Pitch".into(),
            },
        })
        .unwrap();
        assert_eq!(
            app.voice_patch(lead_id).unwrap().panel_pins.len(),
            before_pins + 1
        );
        let pin_idx = app
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins
            .iter()
            .position(|p| p.label == "Osc Pitch")
            .unwrap();
        app.apply(Action::RackUnpinControl {
            rack: lead_id,
            index: pin_idx,
        })
        .unwrap();
        assert_eq!(
            app.voice_patch(lead_id).unwrap().panel_pins.len(),
            before_pins
        );

        // 5. Zone CRUD & continuous parameter actions on any Sound Rack.
        app.apply(Action::ZoneAdd {
            rack: Some(lead_id),
            name: Some("Kick".into()),
            midi: Some(36),
            sample_path: None,
        })
        .unwrap();
        assert_eq!(app.voice_patch(lead_id).unwrap().zones.len(), 2);
        app.apply(Action::ZoneSetRange {
            rack: Some(lead_id),
            low_midi: 36,
            high_midi: 40,
            root_midi: Some(36),
        })
        .unwrap();
        app.apply(Action::ZoneSetVelocity {
            rack: Some(lead_id),
            low_vel: 0.1,
            high_vel: 0.9,
        })
        .unwrap();
        app.apply(Action::ZoneSetChoke {
            rack: Some(lead_id),
            choke_group: Some(1),
        })
        .unwrap();
        app.apply(Action::ZoneRename {
            rack: Some(lead_id),
            name: "Sub Kick".into(),
        })
        .unwrap();
        let z1_id = app.voice_patch(lead_id).unwrap().zones[1].id;
        app.apply(Action::SetParam {
            address: ParamRef::Zone {
                rack: lead_id,
                zone: z1_id,
                param: ZoneParam::Gain,
            },
            value: -3.0,
        })
        .unwrap();
        app.apply(Action::SetParam {
            address: ParamRef::Zone {
                rack: lead_id,
                zone: z1_id,
                param: ZoneParam::Pan,
            },
            value: 0.25,
        })
        .unwrap();
        let z = &app.voice_patch(lead_id).unwrap().zones[1];
        assert_eq!(z.name, "Sub Kick");
        assert_eq!((z.low_midi, z.high_midi, z.root_midi), (36, 40, 36));
        assert!((z.low_vel - 0.1).abs() < 1e-3 && (z.high_vel - 0.9).abs() < 1e-3);
        assert_eq!(z.choke_group, Some(1));
        assert!((z.gain_db - (-3.0)).abs() < 0.05);
        assert!((z.pan - 0.25).abs() < 0.02);

        app.apply(Action::ZoneDuplicate {
            rack: Some(lead_id),
            name: Some("Snare".into()),
        })
        .unwrap();
        assert_eq!(app.voice_patch(lead_id).unwrap().zones.len(), 3);
        app.apply(Action::ZoneRemove {
            rack: Some(lead_id),
        })
        .unwrap();
        assert_eq!(app.voice_patch(lead_id).unwrap().zones.len(), 2);
    }

    #[test]
    fn rack_deck_three_tab_keyboard_ux_panel_patchbay_zones() {
        let mut app = App::new_in_memory(Project::demo(), "rack-ux.json".into()).unwrap();
        let rack_id = app.project().voice_racks().next().unwrap().id;
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Panel);

        // `V` Lens Pie switches tabs: Panel (`w`) -> Patchbay (`e`) -> Zones (`r`) -> Panel (`w`).
        app.press_keys(["v", "e"]).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Patchbay);
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Zones);
        app.press_keys(["v", "e"]).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Patchbay);
        app.press_keys(["v", "w"]).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Panel);

        // Panel tab: SelectRackModule selects VCO pill; Radial `ToggleRackPin` toggles Quick pin; `C` opens Add Module picker.
        let slot0 = app.workspace.rack_ui().panel_slot;
        app.apply_pointer_op(crate::PointerOp::SelectRackModule(slot0 + 1))
            .unwrap();
        assert_eq!(app.workspace.rack_ui().panel_slot, slot0 + 1);
        let rv_panel = voice_rack_view(&app);
        assert!(matches!(rv_panel.visual, ModuleVisualView::Vco { .. }));

        // Toggle Quick pin on focused VCO control via Parameter Bind Pie (`ToggleRackPin`).
        let pins_before = app.voice_patch(rack_id).unwrap().panel_pins.len();
        let focused_addr = app.focused_automatable_control_param().unwrap();
        app.open_radial(
            crate::RadialTarget::FocusedParam {
                address: focused_addr,
            },
            crate::RadialOrigin::Keyboard,
        );
        app.press_keys(["q"]).unwrap();
        let pins_after = app.voice_patch(rack_id).unwrap().panel_pins.len();
        assert_ne!(pins_before, pins_after);

        // `c` opens Add Module picker -> pick item 1 (VCO) with Enter!
        let mods_before = app.voice_patch(rack_id).unwrap().zones[0].modules.len();
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(
            app.voice_patch(rack_id).unwrap().zones[0].modules.len(),
            mods_before + 1
        );

        // Switch to Patchbay with `V -> E`: select column 0 (SOURCES), patch with `d` -> picker -> ValueInput -> Enter.
        app.press_keys(["v", "e"]).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Patchbay);
        app.apply_pointer_op(crate::PointerOp::SelectPatchbayNode {
            col: 0,
            row: 0,
            open: false,
        })
        .unwrap();
        let cables_before = app.voice_patch(rack_id).unwrap().zones[0].cables.len();
        let rev_before_cancel = app.doc.revision();

        // Cancel cable workflow at ValueInput step with Esc -> ZERO undo / revision change!
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "VALUE ENTRY");
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(app.doc.revision(), rev_before_cancel);
        assert_eq!(
            app.voice_patch(rack_id).unwrap().zones[0].cables.len(),
            cables_before
        );

        // Commit cable workflow: `d` -> Enter (choose target) -> type "75%" -> Enter!
        app.press_keys(["d"]).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "VALUE ENTRY");
        app.press_keys(["7", "5", "%"]).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(
            app.voice_patch(rack_id).unwrap().zones[0].cables.len(),
            cables_before + 1
        );

        // Newly patched cable is automatically selected; adjust its amount via `e` Exact Value Entry and cut via `x`!
        let new_cid = app
            .workspace
            .rack_ui()
            .patchbay_cable_id
            .expect("newly patched cable selected");
        assert!(app.voice_patch(rack_id).unwrap().zones[0]
            .cable(new_cid)
            .is_some());
        let amt_before = app.voice_patch(rack_id).unwrap().zones[0]
            .cable(new_cid)
            .unwrap()
            .amount;
        app.press_keys(["e", "4", "0", "%", "Enter"]).unwrap();
        let amt_after = app.voice_patch(rack_id).unwrap().zones[0]
            .cable(new_cid)
            .unwrap()
            .amount;
        assert_ne!(amt_before, amt_after);
        app.press_keys(["x"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.voice_patch(rack_id).unwrap().zones[0]
            .cable(new_cid)
            .is_none());

        // Enter on focused module in Patchbay (no cable selected) jumps straight to its Panel!
        app.workspace.rack_ui_mut().patchbay_cable_id = None;
        let focused_pb_mod = voice_rack_view(&app).patchbay.selected_module.unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Panel);
        let rv_after_jump = voice_rack_view(&app);
        assert!(rv_after_jump
            .modules
            .iter()
            .any(|p| p.active && p.module_id == Some(focused_pb_mod)));

        // Zones tab: `c` opens `"Add Zone…"` picker (`Enter` adds Blank Sampler), `SelectRackZone` selects active zone, `x` deletes zone.
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Zones);
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.voice_patch(rack_id).unwrap().zones.len(), 2);
        let z2_id = app.voice_patch(rack_id).unwrap().zones[1].id;
        assert_eq!(voice_rack_view(&app).active_zone_id, z2_id);
        app.apply_pointer_op(crate::PointerOp::SelectRackZone(0))
            .unwrap();
        let z1_id = app.voice_patch(rack_id).unwrap().zones[0].id;
        assert_eq!(voice_rack_view(&app).active_zone_id, z1_id);
        app.apply_pointer_op(crate::PointerOp::SelectRackZone(1))
            .unwrap();
        assert_eq!(voice_rack_view(&app).active_zone_id, z2_id);
        app.press_keys(["x"]).unwrap();
        assert_eq!(app.voice_patch(rack_id).unwrap().zones.len(), 1);
    }

    #[test]
    fn sample_browser_loads_wav_with_riff_metadata_and_auto_adds_sampler_module() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let samples_dir = root.join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        let wav_path = samples_dir.join("pad_c3.wav");
        write_synthetic_wav_with_riff_meta(&wav_path, 1024, 48, 44, 52, 100, 400);

        let proj_path = root.join("demo.json");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        io.insert_file(&wav_path, std::fs::read(&wav_path).unwrap());
        let mut app =
            App::with_host_io(Project::demo(), LiveFlags::default(), proj_path, lib, io).unwrap();
        // Start with a fresh Synth Rack (zero Sampler modules!).
        app.apply(Action::CreateRack {
            name: "SynthToSample".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Synth)),
        })
        .unwrap();
        let rack_id = app.active_voice_rack_id().unwrap();
        assert!(app.voice_patch(rack_id).unwrap().zones[0]
            .modules
            .iter()
            .all(|m| !matches!(m.kind, ModuleKind::Sampler(_))));

        // Assign via Action::ZoneSetSample (shared SPOT with Sample Browser `B`!)
        app.apply(Action::ZoneSetSample {
            rack: Some(rack_id),
            path: "samples/pad_c3.wav".into(),
        })
        .unwrap();

        let patch = app.voice_patch(rack_id).unwrap();
        let zone = &patch.zones[0];
        let smp_mod = zone
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .expect("Sampler module must be auto-added");
        let ModuleKind::Sampler(s) = &smp_mod.kind else {
            unreachable!()
        };
        assert_eq!(s.path.as_deref(), Some("samples/pad_c3.wav"));
        assert_eq!(zone.root_midi, 48);
        assert_eq!(zone.low_midi, 44);
        assert_eq!(zone.high_midi, 52);
        assert_eq!(s.loop_mode, SampleLoopMode::Forward);
        assert_eq!(s.loop_start, 100);
        assert_eq!(s.loop_end, 400);
        assert!(app
            .assets
            .samples
            .contains_key(&module_sample_key(rack_id, zone.id, smp_mod.id)));
        // Auto-wired Sampler -> Out.In
        let out_id = zone.out_module().unwrap().id;
        assert!(zone.cables.iter().any(|c| c.from_module == smp_mod.id
            && c.to_module == out_id
            && c.to_port == InPort::In));

        // Focus Sampler module in Panel -> ModuleVisualView::Sampler has non-empty peaks & loop!
        app.focus_rack_module_panel(rack_id, smp_mod.id);
        let rv = voice_rack_view(&app);
        match rv.visual {
            ModuleVisualView::Sampler {
                peaks,
                loop_mode,
                frames,
                ..
            } => {
                assert_eq!(frames, 1024);
                assert!(!peaks.is_empty());
                assert_eq!(loop_mode, SampleLoopMode::Forward);
            }
            other => panic!("expected Sampler visual, got {other:?}"),
        }
    }

    #[test]
    fn preset_browser_unified_rack_categories_bare_defaults_and_zero_undo_cancel() {
        let io = Arc::new(crate::host_io::MemoryHostIo::new("/virtual/studio"));
        io.insert_preset(
            "/virtual/studio/presets/acid-modular.preset.json",
            RackPreset::new(
                "Acid Modular",
                Some("Modular".into()),
                RackPatch::acid_303(),
            ),
        );
        io.insert_preset(
            "/virtual/studio/presets/test-kit.preset.json",
            RackPreset::new("Test Kit", Some("Kit".into()), RackPatch::default_kit()),
        );

        let proj_path = PathBuf::from("/virtual/studio/demo.json");
        let mut app = App::new_with_host_io(Project::demo(), proj_path, io).unwrap();
        let rack_id = app.project().voice_racks().next().unwrap().id;
        let orig_rack = app.voice_patch(rack_id).unwrap().clone();
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        assert!(!app.dirty());
        let orig_rev = app.doc.revision();

        // Open Preset Browser via Module Radial (`Q -> F -> E`).
        app.press_keys(["q", "f", "e"]).unwrap();
        let pb = app.preset_browser_view().expect("PresetBrowserView open");
        assert_eq!(pb.engine_label, "RACK");
        assert_eq!(pb.active_category, "All");
        assert_eq!(pb.categories.len(), 6);
        for bare_name in [
            "Init Synth",
            "Blank Sampler",
            "Blank Kit",
            "Blank Synth Kit",
            "Blank Modular",
        ] {
            assert!(
                pb.items.iter().any(|i| i.name == bare_name),
                "missing bare default '{bare_name}'"
            );
        }

        // Cycle category right with `Right` -> Synth -> Sampler -> Drums -> Kit -> Modular.
        app.press_keys(["Right", "Right", "Right", "Right"])
            .unwrap();
        let pb_kit = app.preset_browser_view().unwrap();
        assert_eq!(pb_kit.active_category, "Kit");
        assert!(pb_kit.items.iter().any(|i| i.name == "Test Kit"));

        app.press_keys(["Right"]).unwrap();
        let pb_mod = app.preset_browser_view().unwrap();
        assert_eq!(pb_mod.active_category, "Modular");
        assert!(pb_mod.items.iter().any(|i| i.name == "Acid Modular"));

        // Move to Acid Modular (live preview updates active Rack voice) then Esc cancels cleanly!
        let target_idx = pb_mod
            .items
            .iter()
            .position(|i| i.name == "Acid Modular")
            .unwrap();
        app.press_keys(["Home"]).unwrap();
        for _ in 0..target_idx {
            app.press_keys(["Down"]).unwrap();
        }
        assert_eq!(app.voice_patch(rack_id).unwrap(), &RackPatch::acid_303());

        // Esc restores exact original patch with ZERO undo entries and clean dirty flag!
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(app.voice_patch(rack_id).unwrap(), &orig_rack);
        assert!(!app.dirty());
        assert_eq!(app.doc.revision(), orig_rev);

        // Re-open Preset Browser, filter to Modular, commit Acid Modular with Enter -> ONE undo restores orig!
        app.press_keys(["q", "f", "e", "Right", "Right", "Right", "Right", "Right"])
            .unwrap();
        let pb2 = app.preset_browser_view().unwrap();
        let idx2 = pb2
            .items
            .iter()
            .position(|i| i.name == "Acid Modular")
            .unwrap();
        app.press_keys(["Home"]).unwrap();
        for _ in 0..idx2 {
            app.press_keys(["Down"]).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.voice_patch(rack_id).unwrap(), &RackPatch::acid_303());
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.voice_patch(rack_id).unwrap(), &orig_rack);
    }

    #[test]
    fn bounce_into_rack_zone_and_new_sampler_rack() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let proj_path = root.join("bounce.json");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        let mut app = App::with_host_io(
            Project::demo(),
            LiveFlags::default(),
            proj_path,
            lib,
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();
        let rack_id = app.project().voice_racks().next().unwrap().id;

        // 1. Bounce into existing Rack zone (auto-adds Sampler module!)
        let out = app
            .apply(Action::Bounce {
                scope: Some(BounceScope::Range {
                    start_bar: 1,
                    end_bar: 1,
                }),
                name: Some("Lead Resample".into()),
                create_lane: false,
                target: Some(BounceTarget::RackZone {
                    rack: rack_id,
                    zone_index: Some(0),
                    midi: None,
                    zone_name: None,
                }),
            })
            .unwrap();
        let req = out.bounce.expect("BounceRequest emitted");
        std::fs::create_dir_all(req.output_path.parent().unwrap()).unwrap();
        write_synthetic_wav_with_riff_meta(&req.output_path, 512, 60, 0, 127, 0, 0);
        io.insert_file(&req.output_path, std::fs::read(&req.output_path).unwrap());
        app.complete_bounce(&req, 0.25).unwrap();
        let z0 = &app.voice_patch(rack_id).unwrap().zones[0];
        let smp_mod = z0
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .expect("Sampler added to target Rack zone");
        assert!(app
            .assets
            .samples
            .contains_key(&module_sample_key(rack_id, z0.id, smp_mod.id)));

        // 2. Bounce into brand-new Sampler Rack (`BounceTarget::NewSampler`).
        let before_count = app.project().voice_racks().count();
        let out2 = app
            .apply(Action::Bounce {
                scope: Some(BounceScope::Range {
                    start_bar: 1,
                    end_bar: 1,
                }),
                name: Some("Fresh Loop".into()),
                create_lane: false,
                target: Some(BounceTarget::NewSampler),
            })
            .unwrap();
        let req2 = out2.bounce.expect("BounceRequest for NewSampler");
        write_synthetic_wav_with_riff_meta(&req2.output_path, 512, 60, 0, 127, 0, 0);
        io.insert_file(&req2.output_path, std::fs::read(&req2.output_path).unwrap());
        app.complete_bounce(&req2, 0.25).unwrap();
        assert_eq!(app.project().voice_racks().count(), before_count + 1);
        let new_rack = app.project().voice_racks().last().unwrap();
        let new_z = &new_rack.voice_patch().unwrap().zones[0];
        let new_smp = new_z
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .unwrap();
        assert!(app.assets.samples.contains_key(&module_sample_key(
            new_rack.id,
            new_z.id,
            new_smp.id
        )));
    }

    #[test]
    fn all_twelve_module_visual_views_produce_finite_dsp_curves() {
        let mut rack = RackPatch::default_synth();
        let z = &mut rack.zones[0];
        z.modules = vec![
            RackModule::new(1, "VCO", ModuleKind::Vco(VcoModule::default())),
            RackModule::new(2, "Sampler", ModuleKind::Sampler(SamplerModule::default())),
            RackModule::new(3, "Noise", ModuleKind::Noise(NoiseModule::default())),
            RackModule::new(4, "Env", ModuleKind::Env(EnvModule::default())),
            RackModule::new(5, "LFO", ModuleKind::Lfo(LfoModule::default())),
            RackModule::new(6, "Filter", ModuleKind::Filter(FilterModule::default())),
            RackModule::new(7, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(8, "Drive", ModuleKind::Drive(DriveModule::default())),
            RackModule::new(9, "LoFi", ModuleKind::LoFi(LoFiModule::default())),
            RackModule::new(
                10,
                "Resonator",
                ModuleKind::Resonator(ResonatorModule::default()),
            ),
            RackModule::new(11, "Out", ModuleKind::Out(OutModule::default())),
        ];
        z.cables = vec![
            PatchCable::new(1, 1, 6, InPort::In, 1.0),
            PatchCable::new(2, 6, 7, InPort::In, 1.0),
            PatchCable::new(3, 1, 7, InPort::Cv, 0.8), // Audio-rate RingMod CV!
            PatchCable::new(4, 7, 11, InPort::In, 1.0),
        ];
        rack.panel_pins = vec![PanelPin::module(1, 6, ModuleParam::Cutoff, "Cutoff")];

        let mut proj = Project::demo();
        let rack_id = proj.voice_racks().next().unwrap().id;
        proj.apply(Edit::UpdateRackVoice {
            id: rack_id,
            voice: rack,
        })
        .unwrap();
        let mut app = App::new_in_memory(proj, "all-vis.json".into()).unwrap();
        app.open_rack(RackRef::Rack(rack_id)).unwrap();

        let mut seen = [false; 12];
        for slot in 0..12 {
            app.workspace.rack_ui_mut().panel_slot = slot;
            let rv = voice_rack_view(&app);
            match rv.visual {
                ModuleVisualView::PinnedOverview {
                    osc_curve,
                    filter_curve,
                    env_curve,
                    ..
                } => {
                    assert!(
                        !osc_curve.is_empty() && !filter_curve.is_empty() && !env_curve.is_empty()
                    );
                    seen[0] = true;
                }
                ModuleVisualView::Vco { curve, .. } => {
                    assert!(curve.iter().all(|v| v.is_finite()));
                    seen[1] = true;
                }
                ModuleVisualView::Sampler { .. } => {
                    seen[2] = true;
                }
                ModuleVisualView::Noise { band_curve, .. } => {
                    assert!(!band_curve.is_empty() && band_curve.iter().all(|v| v.is_finite()));
                    seen[3] = true;
                }
                ModuleVisualView::Env { curve, .. } => {
                    assert!(!curve.is_empty());
                    seen[4] = true;
                }
                ModuleVisualView::Lfo { curve, .. } => {
                    assert!(!curve.is_empty() && curve.iter().all(|v| v.is_finite()));
                    seen[5] = true;
                }
                ModuleVisualView::Filter { curve, .. } => {
                    assert!(!curve.is_empty() && curve.iter().all(|v| v.is_finite()));
                    seen[6] = true;
                }
                ModuleVisualView::Vca {
                    ring_mod,
                    transfer_curve,
                    ..
                } => {
                    assert!(ring_mod);
                    assert!(
                        !transfer_curve.is_empty() && transfer_curve.iter().all(|v| v.is_finite())
                    );
                    seen[7] = true;
                }
                ModuleVisualView::Drive { transfer_curve, .. } => {
                    assert!(
                        !transfer_curve.is_empty() && transfer_curve.iter().all(|v| v.is_finite())
                    );
                    seen[8] = true;
                }
                ModuleVisualView::LoFi { transfer_curve, .. } => {
                    assert!(
                        !transfer_curve.is_empty() && transfer_curve.iter().all(|v| v.is_finite())
                    );
                    seen[9] = true;
                }
                ModuleVisualView::Resonator { modes, .. } => {
                    assert!(
                        !modes.is_empty()
                            && modes
                                .iter()
                                .all(|(x, h, d)| x.is_finite() && h.is_finite() && d.is_finite())
                    );
                    seen[10] = true;
                }
                ModuleVisualView::Out { voice_summary, .. } => {
                    assert!(!voice_summary.is_empty());
                    seen[11] = true;
                }
            }
        }
        assert!(
            seen.iter().all(|&s| s),
            "all 12 ModuleVisualView variants must be covered: {seen:?}"
        );
    }

    #[test]
    fn zones_tab_enter_opens_sample_name_output_and_l_switches_to_panel() {
        let mut app = App::new_in_memory(Project::demo(), "zones-enter.json".into()).unwrap();
        let rack_id = app.project().voice_racks().next().unwrap().id;
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        app.workspace.rack_ui_mut().tab = RackTab::Zones;

        // 1. Activating ZoneControl::SamplePath opens Sample Browser (`+ Add`).
        let sample_idx = app
            .control_descriptors()
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Zone {
                        field: ZoneControl::SamplePath,
                        ..
                    }
                )
            })
            .expect("SamplePath control present on Zones tab");
        app.workspace.set_control_cursor(sample_idx);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(
            app.mode_name(),
            "SAMPLES",
            "Enter on SamplePath must open Sample Browser"
        );
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Zones);
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");

        // 2. Enter on ZoneControl::Name opens inline ValueInput rename and commits cleanly.
        let name_idx = app
            .control_descriptors()
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Zone {
                        field: ZoneControl::Name,
                        ..
                    }
                )
            })
            .expect("Name control present on Zones tab");
        app.workspace.set_control_cursor(name_idx);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(
            app.mode_name(),
            "VALUE ENTRY",
            "Enter on ZoneControl::Name must open inline rename"
        );
        app.press_keys([crate::KeyStep::text("LeadZone")]).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Zones);
        assert_eq!(app.voice_patch(rack_id).unwrap().zones[0].name, "LeadZone");

        // 3. Zones tab opens directly on Zone Name (zone selection lives on the horizontal pill
        //    strip via h/l), and V -> W switches cleanly from Zones back to Panel.
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        app.workspace.rack_ui_mut().tab = RackTab::Zones;
        let first_ctrl = app.control_descriptors();
        assert!(
            matches!(
                first_ctrl.first().map(|c| &c.target),
                Some(ControlTarget::Zone {
                    field: ZoneControl::Name,
                    ..
                })
            ),
            "Zones tab must start directly on Zone Name without a redundant Zone selector row"
        );
        app.press_keys(["v", "w"]).unwrap();
        assert_eq!(
            app.workspace.rack_ui().tab,
            RackTab::Panel,
            "V -> W from Zones tab must switch to Panel tab"
        );
    }

    #[test]
    fn rack_zones_crud_add_picker_voice_params_root_param_and_reorder() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let samples_dir = root.join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        let kick_wav = samples_dir.join("kick_c2.wav");
        let hat_wav = samples_dir.join("hat_f#2.wav");
        write_synthetic_wav_with_riff_meta(&kick_wav, 512, 36, 36, 36, 0, 0);
        write_synthetic_wav_with_riff_meta(&hat_wav, 512, 42, 42, 42, 0, 0);

        let proj_path = root.join("zones.json");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(
            std::slice::from_ref(&samples_dir),
            Some(&proj_path),
        );
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        io.insert_file(&kick_wav, std::fs::read(&kick_wav).unwrap());
        io.insert_file(&hat_wav, std::fs::read(&hat_wav).unwrap());
        io.insert_preset(
            root.join("presets/acid-lead.preset.json"),
            RackPreset::new("Acid Lead", Some("Synth".into()), RackPatch::acid_303()),
        );
        let mut app =
            App::with_host_io(Project::demo(), LiveFlags::default(), proj_path, lib, io).unwrap();
        let rack_id = app.doc.project().voice_racks().next().unwrap().id;
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        app.set_rack_tab(RackTab::Zones);
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Zones);

        // 1. VOICE params + Root Note are exposed directly as first-class ControlTarget::Param!
        let ctrls = app.control_descriptors();
        for expected_param in [
            ZoneParam::RootMidi,
            ZoneParam::VoiceMode,
            ZoneParam::Legato,
            ZoneParam::Glide,
            ZoneParam::PitchTracking,
            ZoneParam::PhaseReset,
        ] {
            assert!(
                ctrls.iter().any(|c| matches!(
                    c.target,
                    ControlTarget::Param(ParamRef::Zone { param, .. }) if param == expected_param
                )),
                "Zones tab must expose ZoneParam::{expected_param:?} as ControlTarget::Param"
            );
        }
        // Nudge RootMidi via PointerOp::NudgeControlRow and reset via `0`.
        let root_idx = ctrls
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Param(ParamRef::Zone {
                        param: ZoneParam::RootMidi,
                        ..
                    })
                )
            })
            .unwrap();
        app.workspace.set_control_cursor(root_idx);
        let orig_root = app.voice_patch(rack_id).unwrap().zones[0].root_midi;
        app.apply_pointer_op(crate::PointerOp::NudgeControlRow {
            row: root_idx,
            delta: 1,
        })
        .unwrap();
        assert_eq!(
            app.voice_patch(rack_id).unwrap().zones[0].root_midi,
            orig_root + 1
        );
        app.press_keys(["0"]).unwrap();
        assert_eq!(app.voice_patch(rack_id).unwrap().zones[0].root_midi, 60);

        // 2. `c` opens `"Add Zone…"` picker supporting Blank Sampler (1), Synth Pad (2), Blank Modular (3),
        //    Sample Browser (4), From Preset (5), Load Preset into Active Zone (6), Import Folder (7), Blank Synth Kit (8).
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        assert_eq!(app.picker_view().unwrap().items.len(), 8);
        app.press_keys(["2"]).unwrap(); // Synth Pad
        assert_eq!(app.voice_patch(rack_id).unwrap().zones.len(), 2);
        app.press_keys(["c", "3"]).unwrap(); // Blank Modular
        assert_eq!(app.voice_patch(rack_id).unwrap().zones.len(), 3);
        assert_eq!(
            app.voice_patch(rack_id).unwrap().zones[2].modules.len(),
            1,
            "Blank Modular zone starts with only Out module"
        );

        // From Preset (New Zone) via option 5
        app.press_keys(["c", "5", "Enter"]).unwrap();
        assert_eq!(app.voice_patch(rack_id).unwrap().zones.len(), 4);

        // Sample Browser via option 4 adds a sample-loaded zone
        app.press_keys(["c", "4"]).unwrap();
        assert_eq!(app.mode_name(), "SAMPLES");
        app.press_keys(["Enter"]).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.mode_name() == "SAMPLES" && std::time::Instant::now() < deadline {
            app.poll_browser_updates().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(app.voice_patch(rack_id).unwrap().zones.len(), 5);

        // 3. `d` duplicates active zone right next to it, and `Action::ZoneMove` reorders zones.
        let z_before_dup =
            app.voice_patch(rack_id).unwrap().zones[app.workspace.rack_ui().zone_cursor].id;
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.voice_patch(rack_id).unwrap().zones.len(), 6);
        let dup_idx = app.workspace.rack_ui().zone_cursor;
        let dup_id = app.voice_patch(rack_id).unwrap().zones[dup_idx].id;
        assert_ne!(dup_id, z_before_dup);
        app.reorder_rack_zone(rack_id, -1).unwrap();
        assert_eq!(app.workspace.rack_ui().zone_cursor, dup_idx - 1);
        assert_eq!(
            app.voice_patch(rack_id).unwrap().zones[dup_idx - 1].id,
            dup_id
        );

        // 4. Import Sample Folder via option 7 + `apply_workflow_sample_folder` + `Ctrl+f` shortcut.
        app.press_keys(["c", "7"]).unwrap();
        assert_eq!(app.mode_name(), "WORKFLOW");
        // Bare 'F' types cleanly into the folder path (e.g. `Funk/`), while `Ctrl+f` opens Finder.
        app.press_keys(["F"]).unwrap();
        assert_eq!(app.authoring_view().unwrap().text, "F");
        let dlg_out = app
            .handle_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL))
            .unwrap();
        assert_eq!(
            dlg_out.file_dialog,
            Some(FileDialogRequest::PickWorkflowSampleFolder)
        );
        app.apply_workflow_sample_folder(samples_dir.clone())
            .unwrap();
        assert_eq!(
            app.authoring_view().unwrap().text,
            samples_dir.to_string_lossy()
        );
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(
            app.voice_patch(rack_id).unwrap().zones.len(),
            2,
            "Importing folder of 2 synthetic WAVs replaces zones with 2 key-mapped zones"
        );
    }

    #[test]
    fn rack_panel_empty_pins_renames_pin_reorder_cable_repatch_resonator_hotkey_route_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let samples_dir = root.join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        write_synthetic_wav_with_riff_meta(&samples_dir.join("tone_a.wav"), 512, 60, 0, 127, 0, 0);
        write_synthetic_wav_with_riff_meta(&samples_dir.join("tone_b.wav"), 512, 60, 0, 127, 0, 0);

        let proj_path = root.join("rack_lifecycle.json");
        let tone_a = samples_dir.join("tone_a.wav");
        let tone_b = samples_dir.join("tone_b.wav");
        let lib =
            cadence_core::sampler::SampleLibrary::from_roots(&[samples_dir], Some(&proj_path));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        io.insert_file(&tone_a, std::fs::read(&tone_a).unwrap());
        io.insert_file(&tone_b, std::fs::read(&tone_b).unwrap());
        let mut app =
            App::with_host_io(Project::demo(), LiveFlags::default(), proj_path, lib, io).unwrap();

        // 1. Blank Modular has empty panel_pins, yet pill 0 ("Rack") keeps all 5 RackParam controls accessible!
        app.apply(Action::CreateRack {
            name: "ModBlank".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Modular)),
        })
        .unwrap();
        let mod_id = app.selected_voice_rack_id().unwrap();
        let mod_zone_id = app.voice_patch(mod_id).unwrap().zones[0].id;
        app.open_rack(RackRef::Rack(mod_id)).unwrap();
        assert!(app.voice_patch(mod_id).unwrap().panel_pins.is_empty());
        let rv = voice_rack_view(&app);
        assert_eq!(rv.modules[0].module_id, None);
        assert_eq!(rv.modules[0].label, "Rack");
        assert_eq!(rv.modules[0].tag, "RACK");
        let ctrls = app.control_descriptors();
        for p in RackParam::ALL {
            assert!(
                ctrls.iter().any(|c| matches!(
                    c.target,
                    ControlTarget::Param(ParamRef::Rack { param, .. }) if param == p
                )),
                "Empty panel_pins must still expose RackParam::{p:?} on pill 0"
            );
        }

        // 2. Add Module picker (`c`) hotkey `0` selects #10 (`Resonator`) directly!
        app.press_keys(["c", "0"]).unwrap();
        assert!(
            app.voice_patch(mod_id).unwrap().zones[0]
                .modules
                .iter()
                .any(|m| m.kind.tag() == ModuleKindTag::Resonator),
            "Pressing `c` then `0` must add Resonator (#10)"
        );

        // 3. `Ctrl+b` targets the currently focused Sampler module on Panel (when 2 Sampler modules exist)!
        app.apply(Action::RackAddModule {
            rack: mod_id,
            zone: mod_zone_id,
            kind: ModuleKindTag::Sampler,
            name: Some("SampA".into()),
        })
        .unwrap();
        app.apply(Action::RackAddModule {
            rack: mod_id,
            zone: mod_zone_id,
            kind: ModuleKindTag::Sampler,
            name: Some("SampB".into()),
        })
        .unwrap();
        let samp_b_id = app.voice_patch(mod_id).unwrap().zones[0]
            .modules
            .iter()
            .find(|m| m.name == "SampB")
            .unwrap()
            .id;
        app.focus_rack_module_panel(mod_id, samp_b_id);
        app.press_keys(["Ctrl+b"]).unwrap();
        assert_eq!(app.mode_name(), "SAMPLES");
        assert!(
            app.browser_view().unwrap().destination.contains("SampB"),
            "B on Panel must target the focused Sampler module (SampB), got: {}",
            app.browser_view().unwrap().destination
        );
        app.press_keys(["Esc"]).unwrap();

        // 4. Contextual `r` rename on Panel module pill, Quick Pin label, pin reorder, and pinned badge!
        let lead_id = app.doc.project().voice_racks().next().unwrap().id;
        app.open_rack(RackRef::Rack(lead_id)).unwrap();
        app.workspace.rack_ui_mut().panel_slot = 0;
        app.workspace.set_control_cursor(0);
        assert!(!app.voice_patch(lead_id).unwrap().panel_pins.is_empty());
        // Row 0 on Quick pill is a QUICK pin → `r` renames the pin label!
        let pin0_target = app.voice_patch(lead_id).unwrap().panel_pins[0].target;
        app.press_keys([
            crate::KeyStep::text("rMagicCut"),
            crate::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert_eq!(
            app.voice_patch(lead_id).unwrap().panel_pins[0].label,
            "MagicCut"
        );
        assert_eq!(
            app.voice_patch(lead_id).unwrap().panel_pins[0].target,
            pin0_target
        );
        // `Action::RackMovePin` reorders Quick pin 0 -> index 1!
        app.reorder_panel_pin(lead_id, 1).unwrap();
        assert_eq!(
            app.voice_patch(lead_id).unwrap().panel_pins[1].label,
            "MagicCut"
        );
        assert_eq!(app.workspace.control_cursor(), 1);

        // Select a module pill (`SelectRackModule(1)`): pinned controls carry `ControlView.pinned == true`, and `r` renames module!
        app.apply_pointer_op(crate::PointerOp::SelectRackModule(1))
            .unwrap();
        let rv_mod = voice_rack_view(&app);
        let focused_mid = rv_mod
            .modules
            .iter()
            .find(|p| p.active)
            .unwrap()
            .module_id
            .unwrap();
        app.press_keys([
            crate::KeyStep::text("rMainOsc"),
            crate::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert_eq!(
            app.voice_patch(lead_id).unwrap().zones[0]
                .module(focused_mid)
                .unwrap()
                .name,
            "MainOsc"
        );
        // Check ControlView.pinned marks pinned params cleanly on a module that has a pinned param.
        let pin_mod = app
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins
            .iter()
            .find_map(|p| match p.target {
                InstrumentParam::Module { module, .. } => Some(module),
                _ => None,
            });
        if let Some(pm) = pin_mod {
            app.focus_rack_module_panel(lead_id, pm);
            let fv = app.frame_view(&AudioSnapshot::default(), "test");
            let rv = fv
                .decks
                .iter()
                .find_map(|d| match &d.view {
                    crate::view::DeckView::Rack(rv) => Some(rv),
                    _ => None,
                })
                .expect("Sound Rack deck view");
            assert!(
                rv.controls.iter().any(|c| c.pinned),
                "Module pill with a pinned parameter must set ControlView.pinned = true"
            );
        }

        // 5. Patchbay: duplicate cables filtered out of `c` connect picker, AND `c` on a selected cable
        //    re-patches destination preserving exact cable ID, Quick Panel pins, and Macro bindings!
        app.set_rack_tab(RackTab::Patchbay);
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Patchbay);
        let z0 = app.voice_patch(lead_id).unwrap().zones[0].clone();
        let existing_cable = z0.cables[0];
        // Focus cable's source module and open connect picker (`d`): existing (from -> to.port) must be filtered out!
        app.focus_patchbay_module(&z0, existing_cable.from_module);
        app.workspace.rack_ui_mut().patchbay_cable_id = None;
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        let existing_dst_name = format!(
            "{}.{}",
            z0.module(existing_cable.to_module).unwrap().name,
            existing_cable.to_port.short_label()
        );
        assert!(
            !app.picker_view()
                .unwrap()
                .items
                .iter()
                .any(|(name, _, _)| name == &existing_dst_name),
            "Connect-cable picker must filter out already-connected target '{existing_dst_name}'"
        );
        app.press_keys(["Esc"]).unwrap();

        // Pin `existing_cable` and bind it to Macro 1, then select it and press `d` to re-patch!
        let cable_param = InstrumentParam::Cable {
            zone: z0.id,
            cable: existing_cable.id,
        };
        app.apply(Action::RackPinControl {
            rack: lead_id,
            pin: PanelPin {
                target: cable_param,
                label: "SendDepth".into(),
            },
        })
        .unwrap();
        app.workspace.rack_ui_mut().patchbay_cable_id = Some(existing_cable.id);
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        assert!(app.picker_view().unwrap().title.starts_with("RE-PATCH"));
        // Pick item #2 (a different destination port than current item #1).
        app.press_keys(["2"]).unwrap();
        let z0_after = &app.voice_patch(lead_id).unwrap().zones[0];
        let repatched = z0_after
            .cable(existing_cable.id)
            .expect("Cable ID must be preserved after re-patch");
        assert!(
            (repatched.to_module, repatched.to_port)
                != (existing_cable.to_module, existing_cable.to_port),
            "Re-patched cable must point to the newly chosen destination"
        );
        assert!(
            app.voice_patch(lead_id)
                .unwrap()
                .panel_pins
                .iter()
                .any(|p| p.target == cable_param && p.label == "SendDepth"),
            "Re-patching cable must preserve Quick Panel pin targeting cable ID"
        );

        // 6. Bus route picker routes the Voice Rack to a Bus Rack directly!
        app.apply(Action::CreateRack {
            name: "AltBus".into(),
            role: RackRole::Bus,
            sound: None,
        })
        .unwrap();
        let alt_bus_id = app
            .doc
            .project()
            .racks
            .iter()
            .find(|r| r.name == "AltBus")
            .unwrap()
            .id;
        app.open_rack(RackRef::Rack(lead_id)).unwrap();
        app.set_rack_tab(RackTab::Panel);
        app.press_keys(["q", "f", "g"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        let alt_pos = app
            .picker_view()
            .unwrap()
            .items
            .iter()
            .position(|(n, _, _)| n == "AltBus")
            .unwrap();
        for _ in 0..alt_pos {
            app.press_keys(["Down"]).unwrap();
        }
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(
            app.rack(lead_id).unwrap().out.output,
            RackRef::Rack(alt_bus_id)
        );

        // 7. `Shift+X` on Rack opens Confirm with dependent summary and deletes Rack + dependents atomically!
        let lane_count_before = app.doc.project().lanes.len();
        app.press_keys(["X"]).unwrap();
        assert_eq!(app.mode_name(), "CONFIRM");
        let detail = app.confirm_detail().expect("Confirm detail for DeleteRack");
        assert!(
            detail.contains("Delete"),
            "Confirm detail must describe Rack deletion: {detail}"
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(app.status, "Cancelled");
        assert!(app.rack(lead_id).is_some());

        app.press_keys(["X", "y"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.rack(lead_id).is_none());
        assert!(app.doc.project().lanes.len() <= lane_count_before);
        // Single `Ctrl+z` restores the deleted Rack and all dependent lanes cleanly!
        app.press_keys(["Ctrl+z"]).unwrap();
        assert!(app.rack(lead_id).is_some());
        assert_eq!(app.doc.project().lanes.len(), lane_count_before);
    }

    #[test]
    fn patchbay_view_projects_live_rack_activity_and_watch_target() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/tmp/patchbay.json"))
            .expect("init app");
        let rack_id = app.doc.project().voice_racks().next().unwrap().id;
        let zone = &app.voice_patch(rack_id).unwrap().zones[0];
        let zone_id = zone.id;
        let vco_id = zone.modules[0].id;
        let cable_id = zone.cables[0].id;

        // Not viewing Patchbay yet -> watch target is None.
        assert_eq!(app.active_patchbay_target(), None);

        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Panel);
        assert_eq!(app.active_patchbay_target(), None);

        app.workspace.rack_ui_mut().tab = RackTab::Patchbay;
        assert_eq!(app.active_patchbay_target(), Some((rack_id, zone_id)));

        let mut tel = cadence_core::runtime::RackActivityTelemetry::for_zone(rack_id, zone_id);
        tel.set_module_peak(vco_id, 1.25);
        tel.set_cable_peak(cable_id, 0.72);
        let mut snap = AudioSnapshot::default();
        snap.set_rack_activity(tel);

        let fv = app.frame_view(&snap, "test");
        let pb = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => match &rv.visual {
                    RackLensVisualView::Voice(v) => Some(&v.patchbay),
                    _ => None,
                },
                _ => None,
            })
            .expect("Patchbay deck view");
        let node = pb
            .nodes
            .iter()
            .find(|n| n.module_id == vco_id)
            .expect("module node");
        assert!((node.activity - 1.25).abs() < 1e-6);
        assert!(node.hot, "audio module peak > 1.0 must flag hot headroom");
        let cable = pb
            .cables
            .iter()
            .find(|c| c.cable_id == cable_id)
            .expect("cable view");
        assert!((cable.activity - 0.72).abs() < 1e-6);

        // Switching away to Panel disables watch target cleanly.
        app.workspace.rack_ui_mut().tab = RackTab::Panel;
        assert_eq!(app.active_patchbay_target(), None);
    }

    #[test]
    fn patchbay_add_module_clears_selected_cable_before_connect() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/tmp/patchbay-add.json"))
            .expect("init app");
        let rack_id = app.doc.project().voice_racks().next().unwrap().id;
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        app.workspace.rack_ui_mut().tab = RackTab::Patchbay;

        // Select an existing cable so `patchbay_cable_id` is populated.
        let cable_id = app.voice_patch(rack_id).unwrap().zones[0].cables[0].id;
        app.workspace.rack_ui_mut().patchbay_cable_id = Some(cable_id);
        let mod_ids_before: Vec<u16> = app.voice_patch(rack_id).unwrap().zones[0]
            .modules
            .iter()
            .map(|m| m.id)
            .collect();

        // Add a new module (`c` -> item `5`, Lfo) and confirm the stale cable selection clears.
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.workspace.rack_ui().patchbay_cable_id, None);

        let zone = &app.voice_patch(rack_id).unwrap().zones[0];
        let added = zone
            .modules
            .iter()
            .find(|m| !mod_ids_before.contains(&m.id))
            .expect("new module added");
        assert_eq!(app.focused_patchbay_module_in(zone), Some(added.id));

        // Pressing `d` immediately patches from the newly added module rather than re-patching the old cable.
        let added_name = added.name.clone();
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        let picker = app.picker_view().expect("connect picker");
        assert!(
            picker
                .title
                .starts_with(&format!("PATCH FROM {added_name}")),
            "expected PATCH FROM {added_name}, got: {}",
            picker.title
        );
    }

    #[test]
    fn patchbay_tab_and_cable_status_advertise_node_navigation_and_amount_shortcut() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("/tmp/patchbay-status.json"))
                .expect("init app");
        let rack_id = app.doc.project().voice_racks().next().unwrap().id;
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        app.workspace.rack_ui_mut().tab = RackTab::Panel;

        app.step_rack_tab(1);
        assert_eq!(app.workspace.rack_ui().tab, RackTab::Patchbay);
        assert!(
            app.status.contains("Drag port→port patch") && !app.status.contains("hjkl"),
            "Patchbay tab status must advertise direct drag patching, got: {}",
            app.status
        );
        assert!(
            app.status.contains("C add module") && app.status.contains("X cut"),
            "Patchbay tab status must advertise C add module and X cut, got: {}",
            app.status
        );

        let zone = app.active_rack_zone(rack_id).unwrap().clone();
        let cable_id = zone.cables[0].id;
        let summary = app.describe_patchbay_cable(&zone, cable_id);
        assert!(
            summary.contains("E/Dbl-Click amt") && !summary.contains("hjkl"),
            "Patchbay cable summary must include 'E/Dbl-Click amt' for direct value entry, got: {summary}"
        );
    }
}
