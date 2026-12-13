//! Unified Element & Per-Parameter Bind Radial builders across all domain entities.

use super::{
    dynamic_petal_tag, BranchPatternPreset, NoteSculptField, PatternNoteTweak,
    PatternQuickTransform, PlacementQuickWrap, QuantizeMode, RadialCommand, RadialPetal,
    RadialRing, RadialTarget, RootMaterialKind, SculptRole,
};
use crate::layout::{DeckKind, TileId};
use crate::view::{CompositionTarget, GraphTarget};
use crate::StudioCommand;
use crate::{ControlTarget, Detail, DevicesTab, EditScope, MixerSlot, RackTab, SampleEditOp};
use cadence_core::macros::{MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};
use cadence_core::material::{Id, Node, NodeBody, NodeType, ValueUnit};
use cadence_core::mixer::{EffectKind, OutParam, RackRef, RackRole};
use cadence_core::params::{
    ConductorSlotParam, EntityRef, InstrumentParam, ParamRef, ValueMode, VoiceSlotParam,
};
use cadence_core::rack::{ModuleKindTag, ModuleParam, RackParam, ZoneParam};

const fn module_kind_tag_char(kind: ModuleKindTag) -> char {
    match kind {
        ModuleKindTag::Vco => 'v',
        ModuleKindTag::Sampler => 's',
        ModuleKindTag::Noise => 'w',
        ModuleKindTag::Env => 'e',
        ModuleKindTag::Lfo => 't',
        ModuleKindTag::Filter => 'f',
        ModuleKindTag::Vca => 'a',
        ModuleKindTag::Drive => 'd',
        ModuleKindTag::LoFi => 'g',
        ModuleKindTag::Resonator => 'r',
        ModuleKindTag::Out => 'q',
    }
}

fn add_rack_modulator_petals(rack: RackRef) -> Vec<RadialPetal> {
    use cadence_core::mixer::RackModKindTag;
    vec![
        RadialPetal::action_with_badge(
            '1',
            "LFO (Auto-Pan / Sweep)",
            RadialCommand::AddRackModulator {
                rack,
                kind: RackModKindTag::Lfo,
            },
            Some("LFO".into()),
        ),
        RadialPetal::action_with_badge(
            '2',
            "Envelope (Triggered Pump)",
            RadialCommand::AddRackModulator {
                rack,
                kind: RackModKindTag::Env,
            },
            Some("ENV".into()),
        ),
    ]
}

fn add_effect_petals(rack: RackRef) -> Vec<RadialPetal> {
    crate::commands::Insert::radial()
        .map(|(key, kind)| {
            RadialPetal::action_with_badge(
                key,
                kind.label(),
                StudioCommand::AddEffect { rack, kind },
                Some(kind.short_tag().into()),
            )
        })
        .collect()
}

fn add_module_petals(rack_id: Id, zone_id: u16) -> Vec<RadialPetal> {
    ModuleKindTag::ADDABLE
        .iter()
        .copied()
        .map(|kind| {
            RadialPetal::action_with_badge(
                module_kind_tag_char(kind),
                kind.label(),
                RadialCommand::RackAddModule {
                    rack_id,
                    zone_id,
                    kind,
                },
                Some(kind.short_badge().into()),
            )
        })
        .collect()
}

impl super::Menu<'_> {
    /// Resolve the authoritative [`RadialTarget`] for `Q` (Target/Context Pie):
    /// hover-first against whatever parameter or entity is under the cursor,
    /// falling back cleanly to the focused deck's selected entity.
    pub fn radial_target_from_hover_or_focus(&self) -> (RadialTarget, super::RadialOrigin) {
        if let Some(hov) = self.workspace.hovered_context() {
            let origin = super::RadialOrigin::Pointer {
                x: hov.cursor_pos[0],
                y: hov.cursor_pos[1],
            };
            if let Some(address) = hov.param {
                let target = match address {
                    ParamRef::Macro { index } => RadialTarget::MacroSlot { index },
                    _ => RadialTarget::FocusedParam { address },
                };
                return (target, origin);
            }
            if let Some(target) = hov.radial_target {
                return (target, origin);
            }
        }
        let origin = self
            .workspace
            .hovered_context()
            .map_or(super::RadialOrigin::Keyboard, |h| {
                super::RadialOrigin::Pointer {
                    x: h.cursor_pos[0],
                    y: h.cursor_pos[1],
                }
            });
        (self.radial_target_from_focus(), origin)
    }

    /// Resolve the authoritative [`RadialTarget`] for a specific `ObjectHit::ControlRow(row)`
    /// without mutating `self.workspace.control_cursor()` during hover inspection.
    pub fn radial_target_for_object_control(&self, row: usize) -> Option<RadialTarget> {
        let ctrl = self.controls().rows().into_iter().nth(row)?;
        if let Some(address) = ctrl.target.parameter().filter(|a| a.is_automatable()) {
            return Some(RadialTarget::FocusedParam { address });
        }
        match ctrl.target {
            ControlTarget::ControlStage { stage, curve } => self
                .playback
                .document()
                .sole_reader_site(stage)
                .ok()
                .or_else(|| self.workspace.outer_chain_site_for_detail(self.project))
                .map(|site| RadialTarget::ChainStage {
                    site,
                    node_id: stage,
                    curve_id: Some(curve),
                }),
            ControlTarget::Effect(device_id) => self
                .project
                .device(device_id)
                .map(|(rack, _)| RadialTarget::Effect { rack, device_id }),
            ControlTarget::MacroBinding { index, .. } => Some(RadialTarget::MacroSlot { index }),
            ControlTarget::ModulationLink { node: node_id, .. } => {
                Some(RadialTarget::MaterialNode { node_id })
            }
            _ => None,
        }
    }

    /// Resolve the authoritative [`RadialTarget`] for `BankHit::MaterialRow(index)` by row index.
    pub fn radial_target_for_bank_material(&self, index: usize) -> Option<RadialTarget> {
        self.workspace
            .bank()
            .query()
            .visible_nodes(self.project)
            .nth(index)
            .map(|n| RadialTarget::MaterialNode { node_id: n.id })
    }

    /// Resolve the authoritative [`RadialTarget`] for `BankHit::SectionPill(index)` by pill index.
    pub fn radial_target_for_bank_section(&self, index: usize) -> Option<RadialTarget> {
        let section_id = self.bank.sections().nth(index)?;
        self.playback
            .document()
            .resolve_placed_section_for_id(section_id)
            .map(|placed| RadialTarget::ArrangeSection {
                instance_id: placed.instance,
            })
    }

    /// Resolve the authoritative [`RadialTarget`] for whichever deck and cursor currently own focus.
    pub fn radial_target_from_focus(&self) -> RadialTarget {
        use crate::commands::NormalScope;
        let scope = self.bindings.scope;
        match scope {
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if let Some(pid) = self.workspace.selection().placement() {
                    if let Some(block) = self.workspace.arrange().block(self.project, pid) {
                        return RadialTarget::ArrangePlacement {
                            lane_id: block.lane,
                            placement_id: pid,
                            start_step: block.start_step().max(0) as u32,
                        };
                    }
                }
                if let Some(lane_id) = self
                    .workspace
                    .selection()
                    .lane()
                    .filter(|&id| self.project.lane(id).is_some())
                {
                    return RadialTarget::ArrangeLane { lane_id };
                }
                if let Some(sec) = self
                    .playback
                    .document()
                    .placed_section_at(self.workspace.arrange().step)
                {
                    return RadialTarget::ArrangeSection {
                        instance_id: sec.instance,
                    };
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Arrange,
                }
            }
            NormalScope::PatternNotes
            | NormalScope::PatternValues
            | NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => {
                if let Some(node_id) = self
                    .workspace
                    .selection()
                    .node()
                    .filter(|&id| self.project.node(id).is_some())
                {
                    RadialTarget::PatternStep {
                        node_id,
                        step: self.workspace.pattern_state().position.step(),
                    }
                } else {
                    RadialTarget::DeckGeneric {
                        deck: DeckKind::Pattern,
                    }
                }
            }
            NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => {
                let rack_id = (match self.workspace.detail() {
                    Detail::Rack(RackRef::Rack(id)) => Some(id),
                    _ => None,
                })
                .or_else(|| self.workspace.active_voice_rack(self.project));
                if let Some(rack_id) = rack_id {
                    if let Some(patch) = self.project.voice_patch(rack_id) {
                        let z_idx = self.workspace.active_zone_index(rack_id, patch);
                        if let Some(zone) = patch.zones.get(z_idx) {
                            let zone_id = zone.id;
                            match self.workspace.rack_ui().tab {
                                RackTab::Zones => {
                                    return RadialTarget::RackZone { rack_id, zone_id };
                                }
                                RackTab::Patchbay => {
                                    if let Some(cable_id) = self
                                        .workspace
                                        .rack_ui()
                                        .patchbay_cable_id
                                        .filter(|&cid| zone.cable(cid).is_some())
                                    {
                                        return RadialTarget::RackCable {
                                            rack_id,
                                            zone_id,
                                            cable_id,
                                        };
                                    }
                                    if let Some(module_id) = self
                                        .workspace
                                        .rack_ui()
                                        .patchbay_module(zone)
                                        .or_else(|| zone.modules.first().map(|m| m.id))
                                    {
                                        return RadialTarget::RackModule {
                                            rack_id,
                                            zone_id,
                                            module_id,
                                        };
                                    }
                                }
                                RackTab::Panel => {
                                    if let Some(ctrl) =
                                        self.controls().rows().get(self.workspace.control_cursor())
                                    {
                                        if let ControlTarget::Effect(device_id) = ctrl.target {
                                            return RadialTarget::Effect {
                                                rack: RackRef::Rack(rack_id),
                                                device_id,
                                            };
                                        }
                                        if matches!(
                                            ctrl.group,
                                            "OUT" | "ROUTING" | "SENDS" | "CHAIN" | "DUCK"
                                        ) {
                                            return RadialTarget::MixerRack {
                                                rack: RackRef::Rack(rack_id),
                                            };
                                        }
                                    }
                                    if let Some(module_id) = self
                                        .workspace
                                        .rack_ui_for_rack(rack_id)
                                        .focused_module(zone)
                                        .or_else(|| zone.modules.first().map(|m| m.id))
                                    {
                                        return RadialTarget::RackModule {
                                            rack_id,
                                            zone_id,
                                            module_id,
                                        };
                                    }
                                }
                            }
                            return RadialTarget::RackZone { rack_id, zone_id };
                        }
                    }
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Rack,
                }
            }
            NormalScope::Orbit => {
                if let Some(pid) = self.workspace.selection().placement() {
                    if let Some(block) = self.workspace.arrange().block(self.project, pid) {
                        return RadialTarget::ArrangePlacement {
                            lane_id: block.lane,
                            placement_id: pid,
                            start_step: block.start_step().max(0) as u32,
                        };
                    }
                }
                if let Detail::Orbit(Some(inst_id)) = self.workspace.detail() {
                    if let Some(p) = self
                        .playback
                        .document()
                        .resolve_placed_section_for_id(inst_id)
                    {
                        return RadialTarget::ArrangeSection {
                            instance_id: p.instance,
                        };
                    }
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Orbit,
                }
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                if let Detail::Effect(device_id) = self.workspace.detail() {
                    if let Some((rack, _)) = self.project.device(device_id) {
                        return RadialTarget::Effect { rack, device_id };
                    }
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Effect,
                }
            }
            NormalScope::Mixer => {
                if let MixerSlot::Insert(idx) = self.workspace.mixer().slot() {
                    if let Some(device_id) = self.workspace.mixer_focused_insert(self.project, idx)
                    {
                        return RadialTarget::Effect {
                            rack: self.workspace.selection().rack(),
                            device_id,
                        };
                    }
                }
                RadialTarget::MixerRack {
                    rack: self.workspace.selection().rack(),
                }
            }
            NormalScope::DetailRackBus => {
                let rack = (match self.workspace.detail() {
                    Detail::Rack(r) => Some(r),
                    _ => None,
                })
                .unwrap_or(self.workspace.selection().rack());
                match self.workspace.rack_chain_focus(rack) {
                    crate::RackChainFocus::Effect(device_id) => {
                        return RadialTarget::Effect { rack, device_id };
                    }
                    crate::RackChainFocus::Modulator(modulator) => {
                        return RadialTarget::RackModulator { rack, modulator };
                    }
                    crate::RackChainFocus::Overview | crate::RackChainFocus::Out => {}
                }
                if let Some(&ControlTarget::Effect(device_id)) = self
                    .controls()
                    .rows()
                    .get(self.workspace.control_cursor())
                    .map(|c| &c.target)
                {
                    return RadialTarget::Effect { rack, device_id };
                }
                RadialTarget::MixerRack { rack }
            }
            NormalScope::Sample => {
                if let Some((rack_id, zone_id, module_id)) =
                    self.workspace.resolve_sample_deck_target(self.project)
                {
                    let slice_index = self.workspace.active_sample_marker(
                        self.parameters,
                        crate::module_sample_key(rack_id, zone_id, module_id),
                    );
                    return RadialTarget::Sample {
                        rack_id,
                        zone_id,
                        module_id,
                        slice_index,
                    };
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Sample,
                }
            }
            NormalScope::Bank => {
                if self.workspace.bank_target_is_material() {
                    if let Some(node_id) = self
                        .workspace
                        .selection()
                        .node()
                        .filter(|&id| self.project.node(id).is_some())
                    {
                        RadialTarget::MaterialNode { node_id }
                    } else {
                        RadialTarget::Bank {
                            lane_idx: self.workspace.bank().lane_index(),
                            slot_idx: None,
                        }
                    }
                } else {
                    RadialTarget::Bank {
                        lane_idx: self.workspace.bank().lane_index(),
                        slot_idx: Some(self.workspace.bank().slot_index()),
                    }
                }
            }
            NormalScope::GraphSignal => RadialTarget::GraphNode {
                is_composition: false,
                col: self.workspace.graph().signal().position().0,
                row: self.workspace.graph().signal().position().1,
            },
            NormalScope::GraphComposition => RadialTarget::GraphNode {
                is_composition: true,
                col: self.workspace.graph().composition().position().0,
                row: self.workspace.graph().composition().position().1,
            },
            NormalScope::Macros => RadialTarget::MacroSlot {
                index: self.workspace.macros().slot(),
            },
            NormalScope::Take => RadialTarget::DeckGeneric {
                deck: DeckKind::Take,
            },
            NormalScope::DevicesAudio | NormalScope::DevicesMidi => RadialTarget::DeckGeneric {
                deck: DeckKind::Midi,
            },
            NormalScope::Global => {
                let deck = self
                    .workspace
                    .layout()
                    .deck(self.workspace.layout().focus())
                    .map_or(DeckKind::Arrange, |d| d.kind);
                RadialTarget::DeckGeneric { deck }
            }
        }
    }

    /// Build the per-parameter `;` bind & actions sub-ring (`Assign Macro ▸`, `MIDI Learn`,
    /// `Modulation Curve ▸`, `Unlink Modulations`, `Reset Default`, `Exact Value…`).
    pub fn build_param_bind_ring(&self, address: ParamRef, param_label: &str) -> RadialRing {
        let disabled = self.parameters.param_is_disabled_in_ui(address);
        let mut petals = vec![RadialPetal::parameter(
            Some('1'),
            param_label,
            address,
            Some(param_label.into()),
            disabled,
            SculptRole::BindingTarget,
        )];

        if address.is_automatable() {
            if cadence_core::macros::MacroBinding::accepts(address) {
                let macro_petals: Vec<RadialPetal> = (0..MAX_PROJECT_MACROS)
                    .map(|i| {
                        let slot = i as u8;
                        let tag = char::from_digit((i + 1) as u32, 10).unwrap_or('1');
                        let (label, badge) = if let Some(mac) = self.project.macro_control(slot) {
                            let bound = mac.bindings.iter().any(|b| b.target == address);
                            let b = if bound {
                                Some("BOUND".into())
                            } else if mac.bindings.len() >= MAX_MACRO_BINDINGS {
                                Some("FULL".into())
                            } else {
                                None
                            };
                            (format!("M{} · {}", i + 1, mac.name), b)
                        } else {
                            (
                                format!("M{} · {}", i + 1, MacroControl::default_name(slot)),
                                None,
                            )
                        };
                        RadialPetal::action_with_badge(
                            tag,
                            label,
                            RadialCommand::BindParamToMacro { address, slot },
                            badge,
                        )
                    })
                    .collect();
                petals.push(RadialPetal::subring(
                    'w',
                    "Assign Macro",
                    format!("{param_label} · ASSIGN MACRO"),
                    macro_petals,
                ));
            }
            // 2. MIDI Learn (`MidiTarget::Param` or `ProjectMacro`).
            petals.push(RadialPetal::action_with_badge(
                't',
                "MIDI Learn",
                RadialCommand::MidiLearnParam { address },
                Some("CC".into()),
            ));

            // 3. Modulation Curve ▸ (existing `Values` nodes + `New Modulation…`).
            let mut curve_petals: Vec<RadialPetal> = Vec::new();
            curve_petals.push(RadialPetal::action_with_badge(
                'c',
                "New Modulation…",
                RadialCommand::AttachModulation {
                    address,
                    node: None,
                },
                Some("CURVE".into()),
            ));
            for (idx, node) in self
                .project
                .nodes
                .iter()
                .filter(|n| {
                    self.project.node_type(n.id).ok()
                        == Some(NodeType::Values(
                            cadence_core::material::ValueUnit::Normalized,
                        ))
                })
                .enumerate()
            {
                curve_petals.push(RadialPetal::action(
                    dynamic_petal_tag(idx).unwrap_or('v'),
                    node.display_name(),
                    RadialCommand::AttachModulation {
                        address,
                        node: Some(node.id),
                    },
                ));
            }
            petals.push(RadialPetal::subring(
                'c',
                "Modulation Curve",
                format!("{param_label} · MODULATION"),
                curve_petals,
            ));

            // 4. Unlink Modulations (when active modulations target `address`).
            let mod_count = self
                .project
                .modulations
                .iter()
                .filter(|m| m.target == address)
                .count();
            if mod_count > 0 {
                petals.push(RadialPetal::action_with_badge(
                    'x',
                    "Unlink Modulations",
                    RadialCommand::UnlinkAllModulations { address },
                    Some(format!("{mod_count}")),
                ));
            }
        }

        if !disabled {
            if let Some((rack_id, target)) = address.as_voice() {
                let is_pinned = self
                    .project
                    .voice_patch(rack_id)
                    .is_some_and(|p| p.panel_pins.iter().any(|pin| pin.target == target));
                petals.push(RadialPetal::action_with_badge(
                    'q',
                    if is_pinned {
                        "Unpin Quick"
                    } else {
                        "Pin to Quick"
                    },
                    RadialCommand::ToggleRackPin { address },
                    Some(if is_pinned { "PINNED" } else { "QUICK" }.into()),
                ));
            }
            petals.push(RadialPetal::action_with_badge(
                'r',
                "Reset Default",
                RadialCommand::ResetParamDefault { address },
                Some("0".into()),
            ));
            petals.push(RadialPetal::action_with_badge(
                'e',
                "Exact Value…",
                RadialCommand::ExactParamInput { address },
                Some("=".into()),
            ));
        }

        RadialRing::new(
            format!("BIND · {param_label}"),
            Some(self.parameters.param_label(address)),
            petals,
        )
    }

    /// Build the root [`RadialRing`] (`<= 8` capsule petals) for any [`RadialTarget`].
    pub fn build_radial_ring(&self, target: RadialTarget) -> RadialRing {
        match target {
            RadialTarget::Leader(leader) => self.build_leader_radial_ring(leader),
            RadialTarget::FocusedParam { address } => {
                let short = address.short_label();
                self.build_param_bind_ring(address, short)
            }
            RadialTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => self.build_arrange_placement_ring(lane_id, placement_id, start_step),
            RadialTarget::ArrangeLane { lane_id } => self.build_arrange_lane_ring(lane_id),
            RadialTarget::ArrangeSection { instance_id } => {
                self.build_arrange_section_ring(instance_id)
            }
            RadialTarget::PatternStep { node_id, step } => self.build_pattern_ring(node_id, step),
            RadialTarget::MaterialNode { node_id } => self.build_material_node_ring(node_id),
            RadialTarget::NewMaterial { tile } => self.build_new_material_ring(tile),
            RadialTarget::RackModule {
                rack_id,
                zone_id,
                module_id,
            } => self.build_rack_module_ring(rack_id, zone_id, module_id),
            RadialTarget::RackCable {
                rack_id,
                zone_id,
                cable_id,
            } => self.build_rack_cable_ring(rack_id, zone_id, cable_id),
            RadialTarget::RackZone { rack_id, zone_id } => {
                self.build_rack_zone_ring(rack_id, zone_id)
            }
            RadialTarget::Effect { rack, device_id } => self.build_effect_ring(rack, device_id),
            RadialTarget::AddRackEffect { rack } => RadialRing::new(
                format!(
                    "ADD FX · {}",
                    crate::workspace::mixer::label(self.project, rack)
                ),
                None,
                add_effect_petals(rack),
            ),
            RadialTarget::AddRackModulator { rack } => self.build_add_rack_modulator_ring(rack),
            RadialTarget::RackModulator { rack, modulator } => {
                self.build_rack_modulator_ring(rack, modulator)
            }
            RadialTarget::AddRackModLink { rack, modulator } => {
                self.build_add_rack_mod_link_ring(rack, modulator)
            }
            RadialTarget::MixerRack { rack } => self.build_mixer_rack_ring(rack),
            RadialTarget::Sample {
                rack_id,
                zone_id,
                module_id,
                slice_index,
            } => self.build_sample_ring(rack_id, zone_id, module_id, slice_index),
            RadialTarget::Bank { lane_idx, slot_idx } => self.build_bank_ring(lane_idx, slot_idx),
            RadialTarget::GraphNode {
                is_composition,
                col,
                row,
            } => self.build_graph_ring(is_composition, col, row),
            RadialTarget::MacroSlot { index } => self.build_macro_ring(index),
            RadialTarget::ChainStage {
                site,
                node_id,
                curve_id,
            } => self.build_chain_stage_ring(site, node_id, curve_id),
            RadialTarget::TileLens { tile } => self.build_tile_lens_ring(tile),
            RadialTarget::AddTile => self.build_add_tile_ring(),
            RadialTarget::BranchPattern { tile, node_id } => {
                self.build_branch_pattern_ring(tile, node_id)
            }
            RadialTarget::DeckGeneric { deck } => self.build_deck_generic_ring(deck),
        }
    }

    fn build_chain_stage_ring(
        &self,
        site: crate::ChainSite,
        node_id: Id,
        curve_id: Option<Id>,
    ) -> RadialRing {
        let project = self.project;
        let stage_node = project.node(node_id);
        let open_id = curve_id.unwrap_or(node_id);
        let param_node = project.node(open_id);
        let stage_name = stage_node.map_or_else(|| "Stage".to_string(), Node::display_name);
        let subtitle = stage_node.map(|n| n.body.summary());

        let mut petals = Vec::new();
        if let Some(pn) = param_node {
            for (i, &param) in pn.body.supported_params().iter().take(2).enumerate() {
                petals.push(RadialPetal::sculpt(
                    dynamic_petal_tag(i),
                    param.label(),
                    ParamRef::Node { node: pn.id, param },
                    Some(param.label().into()),
                    false,
                ));
            }
            if let Some(primary) = pn.body.primary_node_param() {
                let bind_addr = ParamRef::Node {
                    node: pn.id,
                    param: primary,
                };
                let bind_ring = self.build_param_bind_ring(bind_addr, primary.label());
                petals.push(RadialPetal::subring(
                    't',
                    "Bind Param",
                    bind_ring.title,
                    bind_ring.petals,
                ));
            }
        }

        petals.push(RadialPetal::action_with_badge(
            'e',
            "Open Material",
            StudioCommand::OpenNode(open_id),
            Some("EDIT".into()),
        ));

        if let Some(NodeBody::Apply { op, bypassed, .. }) = stage_node.map(|n| &n.body) {
            if op.can_bypass() {
                petals.push(RadialPetal::action_with_badge(
                    'w',
                    if *bypassed {
                        "Enable Stage"
                    } else {
                        "Bypass Stage"
                    },
                    RadialCommand::ToggleBypass(crate::BypassTarget::Node(node_id)),
                    Some(if *bypassed { "BYP" } else { "OFF" }.into()),
                ));
            }
        }

        petals.push(RadialPetal::action_with_badge(
            'c',
            "Wrap Transform…",
            RadialCommand::WrapChainStage { site },
            Some("WRAP".into()),
        ));

        if stage_node.is_some_and(|n| matches!(n.body, NodeBody::Apply { .. })) {
            petals.push(RadialPetal::action(
                'x',
                "Unwrap Stage",
                RadialCommand::UnwrapChainStage { site, node_id },
            ));
        }

        RadialRing::new(format!("STAGE · {stage_name}"), subtitle, petals)
    }

    fn build_arrange_placement_ring(
        &self,
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    ) -> RadialRing {
        let project = self.project;
        let clicked_instance = project
            .instance_at(u64::from(start_step))
            .map(|(inst, _)| inst.id);
        let block = project
            .block(placement_id, clicked_instance)
            .or_else(|| self.workspace.arrange().block(self.project, placement_id));
        let play_item = block.as_ref().and_then(|b| b.as_play());
        let is_silence = block.is_some() && play_item.is_none();
        let pass_fork_mode = block.as_ref().and_then(|b| match b.home {
            cadence_core::material::Home::Section(at) => {
                let passes = project
                    .instances
                    .iter()
                    .filter(|i| i.section == at.section)
                    .count();
                (passes > 1).then_some(true)
            }
            cadence_core::material::Home::Instance(_) => Some(false),
            cadence_core::material::Home::Song => None,
        });
        let lane = self.project.lane(lane_id);
        let lane_name = lane.map_or_else(|| "Lane".to_string(), |l| l.name.clone());
        let block_label = if is_silence {
            "Silence".to_string()
        } else {
            play_item
                .map(|p| {
                    self.project
                        .node(p.node)
                        .map_or_else(|| format!("Node {}", p.node), Node::display_name)
                })
                .unwrap_or_else(|| "Placement".to_string())
        };
        let bar = project.bar_map().bar_at_step(u64::from(start_step)).bar + 1;

        let mut petals = Vec::new();
        let max_inline_sculpt = if pass_fork_mode.is_some() { 1 } else { 2 };

        // Primary Sculpt capsules directly on the root ring (Node transform params if present,
        // plus Lane Transpose / Dynamics in `Sculpt Voice & Tone ▸`).
        if let Some(play) = play_item {
            if let Some(node) = self.project.node(play.node) {
                for (i, &param) in node
                    .body
                    .supported_params()
                    .iter()
                    .take(max_inline_sculpt)
                    .enumerate()
                {
                    let addr = ParamRef::Node {
                        node: node.id,
                        param,
                    };
                    petals.push(RadialPetal::sculpt(
                        dynamic_petal_tag(i),
                        param.label(),
                        addr,
                        Some(param.label().into()),
                        false,
                    ));
                }
            }
        }

        let mut sculpt_sub = Vec::new();
        let mut p_idx = 0usize;
        if play_item.is_some() {
            for &slot in VoiceSlotParam::ALL {
                let addr = ParamRef::Placement {
                    placement: placement_id,
                    slot,
                };
                sculpt_sub.push(RadialPetal::sculpt(
                    dynamic_petal_tag(p_idx),
                    format!("Placement {}", slot.label()),
                    addr,
                    Some(format!("Clip {}", slot.label())),
                    false,
                ));
                p_idx += 1;
            }
        }
        if let Some(l) = lane {
            for &slot in VoiceSlotParam::ALL {
                let addr = ParamRef::Lane { lane: l.id, slot };
                sculpt_sub.push(RadialPetal::sculpt(
                    dynamic_petal_tag(p_idx),
                    format!("Lane {}", slot.label()),
                    addr,
                    Some(format!("Lane {}", slot.label())),
                    false,
                ));
                p_idx += 1;
            }
            if self.project.voice_rack(l.rack).is_some() {
                for param in [
                    RackParam::Cutoff,
                    RackParam::Resonance,
                    RackParam::Gain,
                    RackParam::Pan,
                ] {
                    let addr = ParamRef::Rack {
                        rack: l.rack,
                        param,
                    };
                    sculpt_sub.push(RadialPetal::sculpt(
                        dynamic_petal_tag(p_idx),
                        format!("Rack {}", param.label()),
                        addr,
                        Some(format!("Rack {}", param.label())),
                        false,
                    ));
                    p_idx += 1;
                }
            }
        }
        if let Some(play) = play_item {
            if let Some(node) = self.project.node(play.node) {
                for &param in node.body.supported_params() {
                    let addr = ParamRef::Node {
                        node: node.id,
                        param,
                    };
                    sculpt_sub.push(RadialPetal::sculpt(
                        dynamic_petal_tag(p_idx),
                        format!("Node {}", param.label()),
                        addr,
                        Some(format!("Node {}", param.label())),
                        false,
                    ));
                    p_idx += 1;
                }
            }
        }

        if !is_silence {
            petals.push(RadialPetal::action_with_badge(
                'e',
                "Open Material",
                RadialCommand::OpenArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                },
                Some("ENTER".into()),
            ));

            let transform_petals = vec![
                RadialPetal::action_with_badge(
                    'w',
                    "Octave Up",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::TransposeUpOctave,
                    },
                    Some("+1 OCT".into()),
                ),
                RadialPetal::action_with_badge(
                    'a',
                    "Octave Down",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::TransposeDownOctave,
                    },
                    Some("-1 OCT".into()),
                ),
                RadialPetal::action_with_badge(
                    'r',
                    "Reverse",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::Reverse,
                    },
                    Some("MIRROR".into()),
                ),
                RadialPetal::action_with_badge(
                    's',
                    "Swing 18%",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::Swing,
                    },
                    Some("GROOVE".into()),
                ),
                RadialPetal::action_with_badge(
                    'c',
                    "Chance 75%",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::Chance,
                    },
                    Some("PROB".into()),
                ),
                RadialPetal::action_with_badge(
                    '2',
                    "Ratchet ×2",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::RatchetDouble,
                    },
                    Some("SUBDIV".into()),
                ),
                RadialPetal::action_with_badge(
                    'f',
                    "Custom Transform…",
                    RadialCommand::OpenWrapPlacementForm { placement_id },
                    Some("WRAP".into()),
                ),
            ];
            petals.push(RadialPetal::subring(
                't',
                "Add Transform",
                "PLACEMENT · TRANSFORM",
                transform_petals,
            ));
        }

        if let Some(can_fork_pass) = pass_fork_mode {
            if can_fork_pass {
                petals.push(RadialPetal::action_with_badge(
                    'v',
                    "Fork Pass",
                    RadialCommand::OwnSectionBlock {
                        placement_id,
                        start_step,
                    },
                    Some("Δ PASS".into()),
                ));
            } else {
                petals.push(RadialPetal::action_with_badge(
                    'v',
                    "Revert Shared",
                    StudioCommand::RevertSectionBlock(placement_id),
                    Some("§ SYNC".into()),
                ));
            }
        }

        petals.push(RadialPetal::action_with_badge(
            'g',
            "Inspect",
            StudioCommand::OpenPlacement(placement_id),
            Some("DECK".into()),
        ));

        if !sculpt_sub.is_empty() && !is_silence {
            petals.push(RadialPetal::subring(
                's',
                "Sculpt Params",
                "PLACEMENT · SCULPT",
                sculpt_sub,
            ));
        }

        if !is_silence {
            let mut more_actions = vec![
                RadialPetal::action(
                    'd',
                    "Duplicate",
                    RadialCommand::DuplicatePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    },
                ),
                RadialPetal::action(
                    'f',
                    "Fork Node",
                    RadialCommand::ForkPlacement { placement_id },
                ),
                RadialPetal::action_with_badge(
                    'w',
                    "Bounce Lane",
                    RadialCommand::BounceLane { lane_id },
                    Some("WAV".into()),
                ),
                self.reset_zoom_petal('z', DeckKind::Arrange),
            ];
            if self
                .project
                .placement(placement_id)
                .is_some_and(|(_, p)| !p.exceptions.is_empty())
            {
                more_actions.push(RadialPetal::action_with_badge(
                    'x',
                    "Clear Exceptions",
                    RadialCommand::ClearPlacementExceptions { placement_id },
                    Some("LOCAL".into()),
                ));
            }
            petals.push(RadialPetal::subring(
                'f',
                "Fork & Actions",
                "PLACEMENT · ACTIONS",
                more_actions,
            ));
        } else {
            petals.push(self.reset_zoom_petal('z', DeckKind::Arrange));
        }

        petals.push(RadialPetal::action(
            'x',
            "Delete Placement",
            StudioCommand::DeleteEntity(EntityRef::Placement(placement_id)),
        ));

        RadialRing::new(
            format!("PLACEMENT · {block_label}"),
            Some(format!("{lane_name} · Bar {bar}")),
            petals,
        )
    }

    fn build_arrange_lane_ring(&self, lane_id: Id) -> RadialRing {
        let lane = self.project.lane(lane_id);
        let lane_name = lane.map_or_else(|| format!("Lane #{lane_id}"), |l| l.name.clone());
        let rack_id = lane.map(|l| l.rack);
        let rack_name = rack_id
            .and_then(|id| self.project.rack(id))
            .map(|r| r.name.clone());
        let muted = self.playback.stage().effective_lane_flag(
            self.playback.document(),
            lane_id,
            crate::live_session::MixFlag::Mute,
        );
        let solo = self.playback.stage().effective_lane_flag(
            self.playback.document(),
            lane_id,
            crate::live_session::MixFlag::Solo,
        );

        let mut petals = Vec::new();
        let mut voice_sends = Vec::new();
        let mut p_idx = 0usize;

        if let Some(rid) = rack_id.filter(|&id| self.project.rack(id).is_some()) {
            let rack_ref = RackRef::Rack(rid);
            petals.push(RadialPetal::sculpt(
                Some('1'),
                "Fader",
                ParamRef::Out {
                    rack: rack_ref,
                    param: OutParam::Gain,
                },
                Some("Fader".into()),
                false,
            ));
            voice_sends.push(RadialPetal::sculpt(
                dynamic_petal_tag(p_idx),
                "Pan",
                ParamRef::Out {
                    rack: rack_ref,
                    param: OutParam::Pan,
                },
                Some("Pan".into()),
                false,
            ));
            p_idx += 1;
            if let Some(r) = self.project.rack(rid) {
                for send in &r.out.sends {
                    let dst =
                        crate::workspace::mixer::label(self.project, RackRef::Rack(send.target));
                    voice_sends.push(RadialPetal::sculpt(
                        dynamic_petal_tag(p_idx),
                        format!("Send → {dst}"),
                        ParamRef::Send {
                            rack: rack_ref,
                            target: send.target,
                        },
                        Some(format!("Send → {dst}")),
                        false,
                    ));
                    p_idx += 1;
                }
            }
        }
        if lane.is_some() {
            for &slot in VoiceSlotParam::ALL {
                voice_sends.push(RadialPetal::sculpt(
                    dynamic_petal_tag(p_idx),
                    format!("Lane {}", slot.label()),
                    ParamRef::Lane {
                        lane: lane_id,
                        slot,
                    },
                    Some(format!("Lane {}", slot.label())),
                    false,
                ));
                p_idx += 1;
            }
        }

        petals.push(RadialPetal::action_with_badge(
            'c',
            "New Pattern Here",
            RadialCommand::CreateAndPlacePatternOnLane { lane_id },
            Some("NEW".into()),
        ));
        petals.push(RadialPetal::action_with_badge(
            'd',
            "Place Existing…",
            RadialCommand::PlaceExistingOnLane { lane_id },
            Some("PICK".into()),
        ));
        petals.push(RadialPetal::action_with_badge(
            'w',
            "Toggle Mute",
            RadialCommand::ToggleMute(crate::MixTarget::Lane(lane_id)),
            Some(if muted { "MUTED" } else { "OFF" }.into()),
        ));
        petals.push(RadialPetal::action_with_badge(
            's',
            "Toggle Solo",
            RadialCommand::ToggleSolo(crate::MixTarget::Lane(lane_id)),
            Some(if solo { "SOLO" } else { "OFF" }.into()),
        ));
        if let Some(rid) = rack_id {
            petals.push(RadialPetal::action_with_badge(
                'e',
                "Sound Rack",
                StudioCommand::OpenRack(RackRef::Rack(rid)),
                rack_name.clone(),
            ));
        }
        if !voice_sends.is_empty() {
            petals.push(RadialPetal::subring(
                'v',
                "Pan & Sends",
                format!("LANE · {lane_name}"),
                voice_sends,
            ));
        }
        let util_petals = vec![
            RadialPetal::action('a', "Audition", RadialCommand::AuditionLane { lane_id }),
            RadialPetal::action_with_badge(
                'w',
                "Bounce Lane",
                RadialCommand::BounceLane { lane_id },
                Some("WAV".into()),
            ),
            RadialPetal::action(
                'r',
                "Rename Lane",
                StudioCommand::RenameEntity(EntityRef::Lane(lane_id)),
            ),
            RadialPetal::action(
                'f',
                "Fold Shared Lanes",
                StudioCommand::ToggleFoldSharedLanes,
            ),
            self.reset_zoom_petal('z', DeckKind::Arrange),
            RadialPetal::action(
                'x',
                "Delete Lane",
                StudioCommand::DeleteEntity(EntityRef::Lane(lane_id)),
            ),
        ];
        petals.push(RadialPetal::subring(
            'f',
            "Lane Tools",
            format!("LANE · {lane_name}"),
            util_petals,
        ));

        RadialRing::new(
            format!("LANE · {lane_name}"),
            rack_name.map(|n| format!("Rack: {n}")),
            petals,
        )
    }

    fn build_arrange_section_ring(&self, instance_id: Id) -> RadialRing {
        let project = self.project;
        let inst = project.instance(instance_id);
        let section_id = inst.map(|i| i.section).unwrap_or(0);
        let sec = project.section(section_id);
        let sec_name = sec.map_or_else(|| "Section".to_string(), |s| s.name.clone());
        let subtitle = inst.map(|i| {
            let bar = project.bar_map().bar_at_step(u64::from(i.start_step)).bar + 1;
            format!("Instance @ Bar {bar}")
        });

        let mut petals = Vec::new();
        if sec.is_some() {
            petals.push(RadialPetal::sculpt(
                Some('1'),
                "Section Tempo",
                ParamRef::Section {
                    section: section_id,
                    slot: ConductorSlotParam::Tempo,
                },
                Some("Section Tempo".into()),
                false,
            ));
            petals.push(RadialPetal::sculpt(
                Some('2'),
                "Section Feel",
                ParamRef::Section {
                    section: section_id,
                    slot: ConductorSlotParam::Feel,
                },
                Some("Section Feel".into()),
                false,
            ));
        }

        let song_conductor = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Song Tempo",
                ParamRef::Song {
                    slot: ConductorSlotParam::Tempo,
                },
                Some("Song Tempo".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "Song Feel",
                ParamRef::Song {
                    slot: ConductorSlotParam::Feel,
                },
                Some("Song Feel".into()),
                false,
            ),
        ];

        petals.extend([
            RadialPetal::action_with_badge(
                'w',
                "Conductor Orbit",
                StudioCommand::OpenSection(instance_id),
                Some("STAGE".into()),
            ),
            RadialPetal::subring('s', "Song Conductor", "SONG · CONDUCTOR", song_conductor),
            RadialPetal::action(
                'r',
                "Edit Section",
                RadialCommand::EditSection { section_id },
            ),
            RadialPetal::action(
                'd',
                "Append Pass",
                RadialCommand::AppendSectionPass { section_id },
            ),
            RadialPetal::action(
                'x',
                "Delete Section",
                StudioCommand::DeleteEntity(EntityRef::Section(section_id)),
            ),
        ]);

        RadialRing::new(format!("SECTION · {sec_name}"), subtitle, petals)
    }

    fn build_pattern_ring(&self, node_id: Id, step: usize) -> RadialRing {
        let node = self.project.node(node_id);
        let name = node.map_or_else(|| "Pattern".to_string(), Node::display_name);
        let subtitle = Some(format!("Step {}", step + 1));
        let node_ty = self.project.node_type(node_id).ok();
        let is_literal = node.is_some_and(|n| {
            matches!(
                n.body,
                NodeBody::Notes { .. } | NodeBody::Rhythm { .. } | NodeBody::Values { .. }
            )
        });
        let is_editable_notes = node_ty == Some(NodeType::Notes)
            && (matches!(self.workspace.pattern_scope(), EditScope::Placement(_))
                || node.is_some_and(|n| {
                    matches!(n.body, NodeBody::Notes { .. } | NodeBody::Variation { .. })
                }));

        let clear_pattern = || {
            if self.workspace.pattern_scope() != EditScope::Definition {
                return None;
            }
            crate::editing::cleared_pattern_body(&node?.body)?;
            Some(RadialPetal::action_with_badge(
                'c',
                "Clear Pattern",
                RadialCommand::ClearPattern { node_id },
                Some("EMPTY".into()),
            ))
        };

        let mut petals = Vec::new();
        if let Some(n) = node {
            let params = n.body.supported_params();
            for (i, &param) in params.iter().take(3).enumerate() {
                petals.push(RadialPetal::sculpt(
                    dynamic_petal_tag(i),
                    param.label(),
                    ParamRef::Node { node: n.id, param },
                    Some(param.label().into()),
                    false,
                ));
            }
            if params.len() > 3 {
                let more_params = params[3..]
                    .iter()
                    .enumerate()
                    .map(|(i, &param)| {
                        RadialPetal::sculpt(
                            dynamic_petal_tag(i),
                            param.label(),
                            ParamRef::Node { node: n.id, param },
                            Some(param.label().into()),
                            false,
                        )
                    })
                    .collect();
                petals.push(RadialPetal::subring(
                    's',
                    "More Params",
                    format!("SCULPT · {name}"),
                    more_params,
                ));
            }
        }

        let mut transform_petals = Vec::new();
        if node_ty == Some(NodeType::Notes) {
            transform_petals.push(RadialPetal::action_with_badge(
                'e',
                "Octave Up",
                RadialCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Transpose(12),
                },
                Some("+1 OCT".into()),
            ));
            transform_petals.push(RadialPetal::action_with_badge(
                's',
                "Octave Down",
                RadialCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Transpose(-12),
                },
                Some("-1 OCT".into()),
            ));
        }
        if is_literal {
            transform_petals.extend([
                RadialPetal::action(
                    'r',
                    "Reverse",
                    RadialCommand::PatternTransform {
                        node_id,
                        op: PatternQuickTransform::Reverse,
                    },
                ),
                RadialPetal::action(
                    'f',
                    "Invert",
                    RadialCommand::PatternTransform {
                        node_id,
                        op: PatternQuickTransform::Invert,
                    },
                ),
            ]);
            if let Ok(length) = self.project.editor_period(node_id) {
                for (tag, label, op, badge) in [
                    (
                        'd',
                        "Double Length",
                        PatternQuickTransform::DoubleLength,
                        "×2",
                    ),
                    (
                        'v',
                        "Halve Length",
                        PatternQuickTransform::HalveLength,
                        "÷2",
                    ),
                ] {
                    if op.resized_length(length).is_ok() {
                        transform_petals.push(RadialPetal::action_with_badge(
                            tag,
                            label,
                            RadialCommand::PatternTransform { node_id, op },
                            Some(badge.into()),
                        ));
                    }
                }
            }
        }
        if !is_editable_notes {
            transform_petals.push(RadialPetal::action_with_badge(
                'w',
                "Add Transform…",
                RadialCommand::DerivePattern { node_id },
                Some("DERIVE".into()),
            ));
        }

        if is_editable_notes {
            use crate::phrase_bloom::PhraseVoicingOp;
            use cadence_core::material::NodeValue;
            use cadence_core::music::NeoRiemannianOp;

            let has_step_note = matches!(
                self.workspace.material_context(self.project).value_of(Some(node_id), self.workspace.pattern_scope(), step),
                Ok(NodeValue::Notes(ref evs)) if !evs.is_empty()
            );

            let voicing_petals = vec![
                RadialPetal::action(
                    '1',
                    "Single Note",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Single,
                    },
                ),
                RadialPetal::action(
                    '3',
                    "Triad (1-3-5)",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Triad,
                    },
                ),
                RadialPetal::action(
                    '4',
                    "7th Chord",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Seventh,
                    },
                ),
                RadialPetal::action(
                    '5',
                    "9th Chord",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Ninth,
                    },
                ),
                RadialPetal::action(
                    'e',
                    "Invert Voicing ↑",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::InvertUp,
                    },
                ),
                RadialPetal::action('s', "Stack Voice (+1)", RadialCommand::PatternStackVoice),
                RadialPetal::action_with_badge(
                    'w',
                    "Parallel (P)",
                    RadialCommand::PatternTonnetz {
                        op: NeoRiemannianOp::Parallel,
                    },
                    Some("C↔Cm".into()),
                ),
                RadialPetal::action_with_badge(
                    'v',
                    "Relative (R)",
                    RadialCommand::PatternTonnetz {
                        op: NeoRiemannianOp::Relative,
                    },
                    Some("C↔Am".into()),
                ),
            ];
            let quantize_petals = vec![
                RadialPetal::action_with_badge(
                    'q',
                    "Quantize Both",
                    RadialCommand::QuantizePatternNotes {
                        node_id,
                        step,
                        mode: QuantizeMode::Both,
                    },
                    Some("START+GATE".into()),
                ),
                RadialPetal::action_with_badge(
                    's',
                    "Snap Start",
                    RadialCommand::QuantizePatternNotes {
                        node_id,
                        step,
                        mode: QuantizeMode::Start,
                    },
                    Some("OFFSET 0".into()),
                ),
                RadialPetal::action_with_badge(
                    'g',
                    "Snap Gate",
                    RadialCommand::QuantizePatternNotes {
                        node_id,
                        step,
                        mode: QuantizeMode::Gate,
                    },
                    Some("GRID".into()),
                ),
            ];
            let note_expr_petals = vec![
                RadialPetal::subring(
                    'q',
                    "Quantize",
                    format!("QUANTIZE · {name}"),
                    quantize_petals.clone(),
                ),
                RadialPetal::action(
                    'c',
                    "Condition Next",
                    RadialCommand::PatternNoteTweak {
                        step,
                        tweak: PatternNoteTweak::CycleCondition,
                    },
                ),
                RadialPetal::action(
                    'w',
                    "Condition Prev",
                    RadialCommand::PatternNoteTweak {
                        step,
                        tweak: PatternNoteTweak::CycleConditionPrev,
                    },
                ),
                RadialPetal::action(
                    'r',
                    "Retrigger +1",
                    RadialCommand::PatternNoteTweak {
                        step,
                        tweak: PatternNoteTweak::RetriggerUp,
                    },
                ),
                RadialPetal::action(
                    'e',
                    "Offset +0.05s",
                    RadialCommand::PatternNoteTweak {
                        step,
                        tweak: PatternNoteTweak::OffsetFineUp,
                    },
                ),
                RadialPetal::action_with_badge(
                    'f',
                    "Tie Merge Next",
                    RadialCommand::PatternTieMerge,
                    Some("SPAN".into()),
                ),
                RadialPetal::action(
                    '2',
                    "Split ÷2",
                    RadialCommand::PatternTupletSplit { divisor: 2 },
                ),
                RadialPetal::action(
                    '3',
                    "Split ÷3 ╰3╯",
                    RadialCommand::PatternTupletSplit { divisor: 3 },
                ),
            ];
            let mut tools_sub = vec![
                RadialPetal::subring(
                    'q',
                    "+ Branch Child",
                    format!("BRANCH · {name}"),
                    self.branch_pattern_petals(None, node_id),
                ),
                RadialPetal::action('f', "Fork Pattern", RadialCommand::ForkNode { node_id }),
                RadialPetal::action_with_badge(
                    'g',
                    "Ghost Notes",
                    RadialCommand::TogglePatternGhosts,
                    Some(
                        if self.workspace.bloom().ghosts_visible() {
                            "ON"
                        } else {
                            "OFF"
                        }
                        .into(),
                    ),
                ),
                RadialPetal::action('a', "Audition", RadialCommand::AuditionNode { node_id }),
                RadialPetal::action_with_badge(
                    'e',
                    "Edit Def…",
                    RadialCommand::EditNodeDefinition { node_id },
                    Some("FORM".into()),
                ),
            ];
            if matches!(self.workspace.pattern_scope(), EditScope::Definition) && is_literal {
                if let Ok(cadence_core::material::NodeValue::Notes(ref evs)) = self
                    .workspace
                    .material_context(self.project)
                    .value_of(Some(node_id), self.workspace.pattern_scope(), step)
                {
                    let (root_midi, scale) =
                        self.workspace.material_context(self.project).key_at(step);
                    let voices = crate::editing::step_voices_sorted_in_key(root_midi, scale, evs);
                    if let Some(v) = voices
                        .get(self.workspace.pattern_state().position.voice())
                        .or_else(|| voices.first())
                    {
                        let prefers_flats =
                            cadence_core::music::key_prefers_flats(root_midi, scale);
                        let row_name = cadence_core::music::note_name_in_key(v.midi, prefers_flats);
                        tools_sub.push(RadialPetal::action_with_badge(
                            'd',
                            format!("Clear {row_name} Row"),
                            RadialCommand::ClearPatternPitchRow {
                                node_id,
                                midi: v.midi,
                            },
                            Some("ROW".into()),
                        ));
                    }
                }
            }
            tools_sub.extend(clear_pattern());
            if matches!(self.workspace.pattern_scope(), EditScope::Definition) {
                tools_sub.push(RadialPetal::action(
                    'x',
                    "Delete Pattern",
                    StudioCommand::DeleteEntity(EntityRef::Node(node_id)),
                ));
            }
            transform_petals.push(RadialPetal::action_with_badge(
                'q',
                "Quantize Grid",
                RadialCommand::QuantizePatternNotes {
                    node_id,
                    step,
                    mode: QuantizeMode::Both,
                },
                Some("SNAP".into()),
            ));
            transform_petals.push(RadialPetal::subring(
                'c',
                "Pattern Tools",
                "TOOLS",
                tools_sub,
            ));

            if has_step_note {
                // Top-ring immediate Note Sculpt sliders (`Velocity`, `Gate`, `Probability`)
                // when a Note exists at `(node_id, step)` (`<= 8` petals total).
                let note_petals = vec![
                    RadialPetal::note_sculpt('1', node_id, step, NoteSculptField::Velocity),
                    RadialPetal::note_sculpt('2', node_id, step, NoteSculptField::Gate),
                    RadialPetal::note_sculpt('3', node_id, step, NoteSculptField::Probability),
                    RadialPetal::action_with_badge(
                        'e',
                        "Phrase Bloom",
                        RadialCommand::TogglePhraseBloom,
                        Some(
                            if self.bindings.composing() {
                                "ON"
                            } else {
                                "OFF"
                            }
                            .into(),
                        ),
                    ),
                    RadialPetal::subring('s', "Note Expression", "EXPRESSION", note_expr_petals),
                    RadialPetal::subring('c', "Chord & Triad", "CHORD VOICING", voicing_petals),
                    RadialPetal::subring('t', "Transform", "TRANSFORM", transform_petals),
                    RadialPetal::action(
                        'x',
                        "Delete Note",
                        RadialCommand::DeletePatternNote { step },
                    ),
                ];
                return RadialRing::new(format!("NOTE · {name}"), subtitle, note_petals);
            }

            petals.push(RadialPetal::action_with_badge(
                'a',
                "Insert Note",
                RadialCommand::InsertPatternNote { step },
                Some("NOTE".into()),
            ));
            petals.push(RadialPetal::action_with_badge(
                'e',
                "Phrase Bloom",
                RadialCommand::TogglePhraseBloom,
                Some(
                    if self.bindings.composing() {
                        "ON"
                    } else {
                        "OFF"
                    }
                    .into(),
                ),
            ));
            petals.push(RadialPetal::subring(
                'c',
                "Chord & Triad",
                "CHORD VOICING",
                voicing_petals,
            ));
            petals.push(RadialPetal::subring(
                's',
                "Note Expression",
                "EXPRESSION",
                note_expr_petals,
            ));
            petals.push(RadialPetal::subring(
                't',
                "Transform",
                "TRANSFORM",
                transform_petals,
            ));
            petals.push(RadialPetal::action_with_badge(
                'g',
                "Ghost Notes",
                RadialCommand::TogglePatternGhosts,
                Some(
                    if self.workspace.bloom().ghosts_visible() {
                        "ON"
                    } else {
                        "OFF"
                    }
                    .into(),
                ),
            ));
            petals.push(RadialPetal::subring(
                'q',
                "Quantize",
                format!("QUANTIZE · {name}"),
                quantize_petals,
            ));
            petals.push(RadialPetal::action(
                'f',
                "Audition",
                RadialCommand::AuditionNode { node_id },
            ));

            return RadialRing::new(format!("NOTES · {name}"), subtitle, petals);
        }

        if node_ty == Some(NodeType::Rhythm) {
            if let Some(NodeBody::Rhythm { steps }) = node.map(|n| &n.body) {
                let hit = !steps.is_empty() && steps[step % steps.len()];
                petals.push(RadialPetal::action_with_badge(
                    'a',
                    "Toggle Hit",
                    RadialCommand::ToggleRhythmStep { node_id, step },
                    Some(if hit { "ON" } else { "OFF" }.into()),
                ));
                if hit {
                    petals.push(RadialPetal::action(
                        'd',
                        "Clear Step",
                        RadialCommand::ClearRhythmStep { node_id, step },
                    ));
                }
            }
            petals.push(RadialPetal::action_with_badge(
                'e',
                "Euclidean…",
                RadialCommand::NewEuclideanNode,
                Some("GEN".into()),
            ));
        } else if node_ty == Some(NodeType::Values(ValueUnit::Normalized)) {
            if let Some(current) =
                node.and_then(|n| crate::value_editor::editable_value_mode(&n.body))
            {
                for (tag, label, mode) in [
                    ('1', "Hold Steps", ValueMode::Hold),
                    ('2', "Linear Ramp", ValueMode::Ramp),
                ] {
                    petals.push(RadialPetal::action_with_badge(
                        tag,
                        label,
                        RadialCommand::SetNodeValueMode { node_id, mode },
                        (mode == current).then(|| "ACTIVE".into()),
                    ));
                }
            }
            petals.push(RadialPetal::action_with_badge(
                'a',
                "Assign to Param…",
                RadialCommand::AssignValueToParam { node_id },
                Some("MOD".into()),
            ));
        }

        petals.push(RadialPetal::subring(
            'c',
            "+ Branch Child",
            format!("BRANCH · {name}"),
            self.branch_pattern_petals(None, node_id),
        ));
        petals.push(RadialPetal::subring(
            't',
            "Transform",
            "TRANSFORM",
            transform_petals,
        ));
        petals.push(RadialPetal::action_with_badge(
            'r',
            "Edit Def…",
            RadialCommand::EditNodeDefinition { node_id },
            Some("FORM".into()),
        ));
        let mut node_tools = vec![
            RadialPetal::action('f', "Fork Pattern", RadialCommand::ForkNode { node_id }),
            RadialPetal::action(
                'g',
                "Inspect Pattern",
                RadialCommand::InspectNode { node_id },
            ),
            RadialPetal::action_with_badge(
                'r',
                "Edit Def…",
                RadialCommand::EditNodeDefinition { node_id },
                Some("FORM".into()),
            ),
            self.reset_zoom_petal('z', DeckKind::Pattern),
        ];
        if !is_literal {
            node_tools.push(RadialPetal::action_with_badge(
                'e',
                "Freeze to Literal",
                StudioCommand::FreezeNode(node_id),
                Some("BAKE".into()),
            ));
        }
        node_tools.extend(clear_pattern());
        node_tools.push(RadialPetal::action(
            'x',
            "Delete Pattern",
            StudioCommand::DeleteEntity(EntityRef::Node(node_id)),
        ));
        if node_ty == Some(NodeType::Notes) {
            petals.push(RadialPetal::action(
                'a',
                "Audition",
                RadialCommand::AuditionNode { node_id },
            ));
        }
        petals.push(RadialPetal::subring(
            'f',
            "Pattern Tools",
            "TOOLS",
            node_tools,
        ));
        if self
            .workspace
            .value_cursor_at(self.project, node_id, step)
            .is_some_and(|p| p.deletable())
        {
            petals.push(RadialPetal::action(
                'x',
                "Delete Point",
                RadialCommand::DeleteValuePoint { node_id, step },
            ));
        }

        RadialRing::new(format!("PATTERN · {name}"), subtitle, petals)
    }

    fn build_material_node_ring(&self, node_id: Id) -> RadialRing {
        let node = self.project.node(node_id);
        let name = node.map_or_else(|| "Material".to_string(), Node::display_name);
        let subtitle = node.map(|n| n.body.summary());
        let node_ty = self.project.node_type(node_id).ok();
        let mut petals = Vec::new();

        petals.push(RadialPetal::action_with_badge(
            'e',
            "Open Material",
            StudioCommand::OpenNode(node_id),
            Some("EDIT".into()),
        ));
        if node_ty == Some(NodeType::Notes) {
            petals.push(RadialPetal::action(
                'a',
                "Audition",
                RadialCommand::AuditionNode { node_id },
            ));
            if self.workspace.selection().lane().is_some() || !self.project.lanes.is_empty() {
                petals.push(RadialPetal::action_with_badge(
                    'd',
                    "Place Lane",
                    RadialCommand::PlaceMaterialOnSelectedLane { node_id },
                    Some("ARRANGE".into()),
                ));
                petals.push(RadialPetal::action_with_badge(
                    's',
                    "Add to Launch",
                    RadialCommand::AddMaterialToLaunch { node_id },
                    Some("SLOT".into()),
                ));
            }
        }
        petals.push(RadialPetal::subring(
            'c',
            "+ Branch Child",
            format!("BRANCH · {name}"),
            self.branch_pattern_petals(None, node_id),
        ));
        if let Some(n) = node {
            let params = n.body.supported_params();
            if let Some(&param) = params.first() {
                petals.push(RadialPetal::sculpt(
                    Some('1'),
                    param.label(),
                    ParamRef::Node { node: n.id, param },
                    Some(param.label().into()),
                    false,
                ));
            }
        }
        petals.push(RadialPetal::action(
            'r',
            "Rename",
            StudioCommand::RenameEntity(EntityRef::Node(node_id)),
        ));
        petals.push(RadialPetal::action(
            'x',
            "Delete Material",
            StudioCommand::DeleteEntity(EntityRef::Node(node_id)),
        ));

        RadialRing::new(format!("MATERIAL · {name}"), subtitle, petals)
    }

    fn build_new_material_ring(&self, tile: Option<TileId>) -> RadialRing {
        let petals = vec![
            RadialPetal::action_with_badge(
                'q',
                "New Notes",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Notes,
                },
                Some("PIANO ROLL".into()),
            ),
            RadialPetal::action_with_badge(
                'w',
                "New Rhythm",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Rhythm,
                },
                Some("STEPS".into()),
            ),
            RadialPetal::action_with_badge(
                'e',
                "New Values",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Values,
                },
                Some("CURVE".into()),
            ),
            RadialPetal::action_with_badge(
                'a',
                "Generator…",
                StudioCommand::CreateNode,
                Some("ALGEBRA".into()),
            ),
        ];
        RadialRing::new(
            "NEW MATERIAL",
            Some("Standalone root material".into()),
            petals,
        )
    }

    fn build_rack_module_ring(&self, rack_id: Id, zone_id: u16, module_id: u16) -> RadialRing {
        let rack = self.project.rack(rack_id);
        let patch = rack.and_then(|r| r.voice_patch());
        let zone = patch.and_then(|p| p.zone(zone_id));
        let module = zone.and_then(|z| z.module(module_id));
        let rack_name = rack.map_or_else(|| "Rack".to_string(), |r| r.name.clone());
        let mod_name = module.map_or_else(|| format!("Module #{module_id}"), |m| m.name.clone());
        let tag = module.map(|m| m.kind.tag());

        let mut all_sculpt = Vec::new();
        if let Some(kind_tag) = tag {
            for (i, &param) in kind_tag
                .params()
                .iter()
                .filter(|p| p.is_automatable())
                .enumerate()
            {
                let addr = ParamRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                    param,
                };
                let disabled = self.parameters.param_is_disabled_in_ui(addr);
                all_sculpt.push(RadialPetal::sculpt(
                    dynamic_petal_tag(i),
                    param.label(),
                    addr,
                    Some(param.label().into()),
                    disabled,
                ));
            }
        }

        let is_pinned = patch.is_some_and(|p| {
            p.panel_pins.iter().any(|pin| {
                matches!(
                    pin.target,
                    InstrumentParam::Module {
                        zone: z,
                        module: m,
                        ..
                    } if z == zone_id && m == module_id
                )
            })
        });

        let mut petals = Vec::new();
        let inline_cap = if tag == Some(ModuleKindTag::Out) {
            5
        } else {
            4
        };
        if all_sculpt.len() <= inline_cap {
            petals.extend(all_sculpt);
        } else {
            let overflow: Vec<RadialPetal> = all_sculpt
                .split_off(inline_cap - 1)
                .into_iter()
                .enumerate()
                .map(|(i, mut p)| {
                    p.tag = dynamic_petal_tag(i);
                    p
                })
                .collect();
            petals.extend(all_sculpt);
            petals.push(RadialPetal::subring(
                's',
                "More Params",
                format!("SCULPT · {mod_name}"),
                overflow,
            ));
        }

        petals.push(RadialPetal::subring(
            'a',
            "Add Module",
            "ADD RACK MODULE",
            add_module_petals(rack_id, zone_id),
        ));

        let patch_actions = vec![
            RadialPetal::action_with_badge(
                'q',
                if is_pinned {
                    "Unpin Quick Panel"
                } else {
                    "Pin Quick Panel"
                },
                RadialCommand::RackTogglePinModule {
                    rack_id,
                    zone_id,
                    module_id,
                },
                Some(if is_pinned { "PINNED" } else { "PIN" }.into()),
            ),
            RadialPetal::action(
                'r',
                "Rename Module",
                StudioCommand::RenameEntity(EntityRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                }),
            ),
            RadialPetal::action(
                'e',
                "Preset Browser",
                StudioCommand::BrowsePresets(Some(rack_id)),
            ),
            RadialPetal::action_with_badge(
                'w',
                "Sample Browser",
                StudioCommand::BrowseSamples,
                Some("WAV".into()),
            ),
            RadialPetal::action_with_badge(
                'v',
                "Open Sample Deck",
                RadialCommand::RackOpenWaveform { rack_id },
                Some("WAVE".into()),
            ),
            RadialPetal::action('d', "Mod Links", RadialCommand::ShowModLinks),
            RadialPetal::action('g', "Route Output", RadialCommand::RouteRack { rack_id }),
            RadialPetal::action('a', "Audition", RadialCommand::AuditionRack { rack_id }),
        ];
        petals.push(RadialPetal::subring(
            'f',
            "Patch & Routing",
            format!("RACK · {rack_name}"),
            patch_actions,
        ));

        if tag != Some(ModuleKindTag::Out) {
            let is_bypassed = module.is_some_and(|m| m.bypassed);
            petals.push(RadialPetal::action_with_badge(
                'w',
                if is_bypassed {
                    "Enable Module"
                } else {
                    "Bypass Module"
                },
                RadialCommand::ToggleBypass(crate::BypassTarget::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                }),
                Some(if is_bypassed { "BYP" } else { "ON" }.into()),
            ));
            petals.push(RadialPetal::action(
                'x',
                "Delete Module",
                StudioCommand::DeleteEntity(EntityRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                }),
            ));
        }

        RadialRing::new(
            format!("MODULE · {mod_name}"),
            Some(match tag {
                Some(t) => format!("{rack_name} · {}", t.short_badge()),
                None => rack_name,
            }),
            petals,
        )
    }

    fn build_rack_cable_ring(&self, rack_id: Id, zone_id: u16, cable_id: u16) -> RadialRing {
        let addr = ParamRef::Cable {
            rack: rack_id,
            zone: zone_id,
            cable: cable_id,
        };
        let detail = self
            .project
            .voice_patch(rack_id)
            .and_then(|p| p.zone(zone_id))
            .map(|z| self.workspace.patchbay_cable_summary(z, cable_id))
            .unwrap_or_else(|| format!("Cable #{cable_id}"));

        let petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Cable Amount",
                addr,
                Some("Cable Amount".into()),
                false,
            ),
            RadialPetal::action_with_badge(
                't',
                "MIDI Learn",
                RadialCommand::MidiLearnParam { address: addr },
                Some("CC".into()),
            ),
            RadialPetal::action(
                'x',
                "Cut Cable",
                StudioCommand::DeleteEntity(EntityRef::Cable {
                    rack: rack_id,
                    zone: zone_id,
                    cable: cable_id,
                }),
            ),
        ];

        RadialRing::new("PATCH CABLE", Some(detail), petals)
    }

    fn build_rack_zone_ring(&self, rack_id: Id, zone_id: u16) -> RadialRing {
        let rack = self.project.rack(rack_id);
        let patch = rack.and_then(|r| r.voice_patch());
        let zone = patch.and_then(|p| p.zone(zone_id));
        let rack_name = rack.map_or_else(|| "Rack".to_string(), |r| r.name.clone());
        let zone_name = zone.map_or_else(|| format!("Zone #{zone_id}"), |z| z.name.clone());
        let can_delete = patch.is_some_and(|p| p.zones.len() > 1);

        let zone_muted = zone.is_some_and(|z| z.muted);
        let zone_solo = zone.is_some_and(|z| z.solo);
        let rack_tone = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Rack Cutoff",
                ParamRef::Rack {
                    rack: rack_id,
                    param: RackParam::Cutoff,
                },
                Some("Rack Cutoff".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "Rack Resonance",
                ParamRef::Rack {
                    rack: rack_id,
                    param: RackParam::Resonance,
                },
                Some("Rack Reso".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('3'),
                "Glide",
                ParamRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                    param: ZoneParam::Glide,
                },
                Some("Glide".into()),
                false,
            ),
        ];

        let sample_actions = vec![
            RadialPetal::action(
                'r',
                "Rename Zone",
                StudioCommand::RenameEntity(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                }),
            ),
            RadialPetal::action(
                'e',
                "Preset Browser",
                StudioCommand::BrowsePresets(Some(rack_id)),
            ),
            RadialPetal::action_with_badge(
                'w',
                "Sample Browser",
                StudioCommand::BrowseSamples,
                Some("WAV".into()),
            ),
            RadialPetal::action_with_badge(
                'v',
                "Open Sample Deck",
                RadialCommand::RackOpenWaveform { rack_id },
                Some("WAVE".into()),
            ),
            RadialPetal::action('d', "Mod Links", RadialCommand::ShowModLinks),
            RadialPetal::action('g', "Route Output", RadialCommand::RouteRack { rack_id }),
            RadialPetal::action(
                'x',
                "Delete Rack",
                StudioCommand::DeleteEntity(EntityRef::Rack(RackRef::Rack(rack_id))),
            ),
        ];

        let mut petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Zone Gain",
                ParamRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                    param: ZoneParam::Gain,
                },
                Some("Gain".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "Zone Pan",
                ParamRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                    param: ZoneParam::Pan,
                },
                Some("Pan".into()),
                false,
            ),
            RadialPetal::action_with_badge(
                'w',
                if zone_muted {
                    "Unmute Zone"
                } else {
                    "Mute Zone"
                },
                RadialCommand::ToggleMute(crate::MixTarget::Zone {
                    rack: rack_id,
                    zone: zone_id,
                }),
                Some(if zone_muted { "MUTED" } else { "M" }.into()),
            ),
            RadialPetal::action_with_badge(
                's',
                if zone_solo {
                    "Unsolo Zone"
                } else {
                    "Solo Zone"
                },
                RadialCommand::ToggleSolo(crate::MixTarget::Zone {
                    rack: rack_id,
                    zone: zone_id,
                }),
                Some(if zone_solo { "SOLO" } else { "S" }.into()),
            ),
            RadialPetal::subring('t', "Rack Tone", format!("TONE · {rack_name}"), rack_tone),
            RadialPetal::action('a', "Add Zone", RadialCommand::RackAddZone { rack_id }),
            RadialPetal::subring(
                'f',
                "Patch & Routing",
                format!("RACK · {rack_name}"),
                sample_actions,
            ),
        ];
        if can_delete {
            petals.push(RadialPetal::action(
                'x',
                "Delete Zone",
                StudioCommand::DeleteEntity(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                }),
            ));
        }

        RadialRing::new(format!("ZONE · {zone_name}"), Some(rack_name), petals)
    }

    fn build_effect_ring(&self, rack: RackRef, device_id: Id) -> RadialRing {
        let dev = self.project.device(device_id).map(|(_, d)| d);
        let dev_name = dev.map_or_else(|| format!("FX #{device_id}"), |d| d.name.clone());
        let bypassed = dev.is_some_and(|d| d.bypassed);
        let is_filter = dev.is_some_and(|d| matches!(d.kind, EffectKind::Filter(_)));
        let rack_name = crate::workspace::mixer::label(self.project, rack).to_string();

        let mut all_sculpt = Vec::new();
        if let Some(d) = dev {
            for (i, &param) in d.kind.tag().params().iter().enumerate() {
                let addr = ParamRef::Effect {
                    device: device_id,
                    param,
                };
                if !addr.is_automatable() {
                    continue;
                }
                all_sculpt.push(RadialPetal::sculpt(
                    dynamic_petal_tag(i),
                    param.label(),
                    addr,
                    Some(param.label().into()),
                    false,
                ));
            }
        }

        let mut petals = Vec::new();
        let inline_cap = if is_filter { 3 } else { 4 };
        if all_sculpt.len() <= inline_cap {
            petals.extend(all_sculpt);
        } else {
            let overflow: Vec<RadialPetal> = all_sculpt
                .split_off(inline_cap - 1)
                .into_iter()
                .enumerate()
                .map(|(i, mut p)| {
                    p.tag = dynamic_petal_tag(i);
                    p
                })
                .collect();
            petals.extend(all_sculpt);
            petals.push(RadialPetal::subring(
                's',
                "More Params",
                format!("SCULPT · {dev_name}"),
                overflow,
            ));
        }

        petals.push(RadialPetal::action_with_badge(
            'w',
            "Toggle Bypass",
            RadialCommand::ToggleBypass(crate::BypassTarget::Effect(device_id)),
            Some(if bypassed { "BYP" } else { "OFF" }.into()),
        ));
        if is_filter {
            petals.push(RadialPetal::action_with_badge(
                'g',
                "Groove Browser",
                StudioCommand::BrowseFilterGrooves(Some(device_id)),
                Some("GROOVE".into()),
            ));
        }
        petals.push(RadialPetal::subring(
            'a',
            "Add Effect",
            format!("ADD FX · {rack_name}"),
            add_effect_petals(rack),
        ));
        let mut chain_petals = vec![
            RadialPetal::action(
                'w',
                "Move Effect Up",
                RadialCommand::MoveEffect {
                    device_id,
                    delta: -1,
                },
            ),
            RadialPetal::action(
                'd',
                "Move Effect Down",
                RadialCommand::MoveEffect {
                    device_id,
                    delta: 1,
                },
            ),
            RadialPetal::action_with_badge(
                'r',
                "Move to Rack…",
                RadialCommand::MoveEffectRack { device_id },
                Some("RACK".into()),
            ),
            RadialPetal::action('e', "Mod Links", RadialCommand::ShowModLinks),
        ];
        if is_filter {
            chain_petals.push(RadialPetal::action(
                'f',
                "Fork Groove Pattern",
                RadialCommand::ForkGroove { device_id },
            ));
        }
        petals.push(RadialPetal::subring(
            'c',
            "Chain & Links",
            format!("CHAIN · {dev_name}"),
            chain_petals,
        ));
        petals.push(RadialPetal::action(
            'x',
            "Delete Effect",
            StudioCommand::DeleteEntity(EntityRef::Effect(device_id)),
        ));

        RadialRing::new(format!("EFFECT · {dev_name}"), Some(rack_name), petals)
    }

    fn build_add_rack_modulator_ring(&self, rack: RackRef) -> RadialRing {
        RadialRing::new(
            format!(
                "ADD MODULATOR · {}",
                crate::workspace::mixer::label(self.project, rack)
            ),
            Some("Control-rate modulation on this Rack".into()),
            add_rack_modulator_petals(rack),
        )
    }

    fn available_rack_mod_link_petals(&self, rack: RackRef, modulator: u16) -> Vec<RadialPetal> {
        use cadence_core::mixer::{OutParam, RackModTarget};
        let Some(rack_obj) = self.project.rack_ref(rack) else {
            return Vec::new();
        };
        let already_linked = |target: RackModTarget| {
            rack_obj
                .mod_links
                .iter()
                .any(|l| l.from_mod == modulator && l.target == target)
        };
        let mut petals = Vec::new();
        let mut idx = 0usize;
        let mut push_target = |label: String, badge: String, target: RackModTarget| {
            if already_linked(target) {
                return;
            }
            let tag = dynamic_petal_tag(idx).unwrap_or('v');
            idx += 1;
            petals.push(RadialPetal::action_with_badge(
                tag,
                label,
                RadialCommand::AddRackModLink {
                    rack,
                    from_mod: modulator,
                    target,
                },
                Some(badge),
            ));
        };

        for param in [OutParam::Pan, OutParam::Gain] {
            push_target(
                format!("Out · {}", param.label()),
                "OUT".into(),
                RackModTarget::Out { param },
            );
        }
        for send in &rack_obj.out.sends {
            let dst = crate::workspace::mixer::label(self.project, RackRef::Rack(send.target));
            push_target(
                format!("Send → {dst}"),
                "SEND".into(),
                RackModTarget::Send {
                    target: send.target,
                },
            );
        }
        for dev in &rack_obj.chain {
            let hero = crate::view::effect::curated_effect_hero_params(&dev.kind);
            for &param in hero {
                push_target(
                    format!("{} · {}", dev.name, param.label()),
                    dev.kind.short_tag().into(),
                    RackModTarget::Effect {
                        device: dev.id,
                        param,
                    },
                );
            }
        }
        petals
    }

    fn build_add_rack_mod_link_ring(&self, rack: RackRef, modulator: u16) -> RadialRing {
        let mname = self
            .project
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone());
        let petals = self.available_rack_mod_link_petals(rack, modulator);
        RadialRing::new(
            format!("BIND TARGET · {mname}"),
            Some(crate::workspace::mixer::label(self.project, rack).to_string()),
            petals,
        )
    }

    fn build_rack_modulator_ring(&self, rack: RackRef, modulator: u16) -> RadialRing {
        let Some(rack_obj) = self.project.rack_ref(rack) else {
            return RadialRing::new("MODULATOR", None, Vec::new());
        };
        let Some(m) = rack_obj.modulator(modulator) else {
            return RadialRing::new("MODULATOR", None, Vec::new());
        };
        let rack_name = crate::workspace::mixer::label(self.project, rack).to_string();
        let mut petals = Vec::new();
        let sculpt_params: &[ModuleParam] = match m.kind {
            cadence_core::mixer::RackModKind::Lfo(_) => {
                &[ModuleParam::LfoRate, ModuleParam::LfoShape]
            }
            cadence_core::mixer::RackModKind::Env(_) => &[ModuleParam::Attack, ModuleParam::Decay],
        };
        for (i, &param) in sculpt_params.iter().enumerate() {
            petals.push(RadialPetal::sculpt(
                dynamic_petal_tag(i),
                param.label(),
                ParamRef::RackMod {
                    rack,
                    modulator,
                    param,
                },
                Some(param.label().into()),
                false,
            ));
        }
        let bind_petals = self.available_rack_mod_link_petals(rack, modulator);
        if !bind_petals.is_empty() {
            petals.push(RadialPetal::subring(
                'e',
                "Bind Target",
                format!("BIND TARGET · {}", m.name),
                bind_petals,
            ));
        }
        petals.push(RadialPetal::action_with_badge(
            'w',
            if m.bypassed { "Enable" } else { "Bypass" },
            RadialCommand::ToggleBypass(crate::BypassTarget::RackMod { rack, modulator }),
            Some(if m.bypassed { "BYP" } else { "ON" }.into()),
        ));
        petals.push(RadialPetal::action(
            'r',
            "Rename Modulator",
            StudioCommand::RenameEntity(EntityRef::RackMod { rack, modulator }),
        ));
        let trig_label = m
            .trigger_lane
            .and_then(|lid| self.project.lane(lid).map(|l| l.name.clone()))
            .unwrap_or_else(|| "Any".into());
        petals.push(RadialPetal::action_with_badge(
            't',
            "Trigger Lane",
            RadialCommand::CycleRackModulatorTriggerLane { rack, modulator },
            Some(trig_label),
        ));
        petals.push(RadialPetal::action(
            'x',
            "Delete Modulator",
            StudioCommand::DeleteEntity(EntityRef::RackMod { rack, modulator }),
        ));
        RadialRing::new(
            format!("{} · {}", m.kind.label(), m.name),
            Some(rack_name),
            petals,
        )
    }

    fn build_mixer_rack_ring(&self, rack: RackRef) -> RadialRing {
        let rack_name = crate::workspace::mixer::label(self.project, rack).to_string();
        let muted = self.playback.document().flags().rack_muted(rack);
        let solo = self.playback.document().flags().rack_solo(rack);
        let is_master = rack == RackRef::Master;
        let can_send = matches!(
            rack,
            RackRef::Rack(id)
                if self.project.rack(id).is_some_and(|r| r.role().can_send())
        );

        let mut petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Fader",
                ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                },
                Some("Fader".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "Pan",
                ParamRef::Out {
                    rack,
                    param: OutParam::Pan,
                },
                Some("Pan".into()),
                false,
            ),
        ];

        let mut send_petals = Vec::new();
        if let RackRef::Rack(id) = rack {
            if let Some(r) = self.project.rack(id) {
                for (i, send) in r.out.sends.iter().enumerate() {
                    let dst_name =
                        crate::workspace::mixer::label(self.project, RackRef::Rack(send.target));
                    send_petals.push(RadialPetal::sculpt(
                        dynamic_petal_tag(i),
                        format!("Send → {dst_name}"),
                        ParamRef::Send {
                            rack,
                            target: send.target,
                        },
                        Some(format!("Send → {dst_name}")),
                        false,
                    ));
                }
            }
        }
        if !send_petals.is_empty() {
            petals.push(RadialPetal::subring(
                'e',
                "Send Levels",
                format!("SENDS · {rack_name}"),
                send_petals,
            ));
        }

        petals.push(RadialPetal::action_with_badge(
            'w',
            "Toggle Mute",
            RadialCommand::ToggleMute(crate::MixTarget::Rack(rack)),
            Some(if muted { "MUTED" } else { "OFF" }.into()),
        ));
        if !is_master {
            petals.push(RadialPetal::action_with_badge(
                's',
                "Toggle Solo",
                RadialCommand::ToggleSolo(crate::MixTarget::Rack(rack)),
                Some(if solo { "SOLO" } else { "OFF" }.into()),
            ));
        }
        petals.push(RadialPetal::subring(
            'f',
            "Add Chain FX",
            format!("ADD FX · {rack_name}"),
            add_effect_petals(rack),
        ));

        let mut bus_petals = Vec::new();
        if can_send {
            bus_petals.push(RadialPetal::action(
                'w',
                "Add Send",
                RadialCommand::CreateSend { rack },
            ));
        }
        if let RackRef::Rack(id) = rack {
            bus_petals.push(RadialPetal::action(
                'r',
                "Route Output",
                RadialCommand::RouteRack { rack_id: id },
            ));
        }
        bus_petals.push(RadialPetal::action(
            'a',
            "Add Bus / Return",
            RadialCommand::AddBusRack,
        ));
        bus_petals.push(RadialPetal::action(
            'd',
            "Add Sidechain Duck",
            RadialCommand::AddDuck { target: rack },
        ));
        bus_petals.push(RadialPetal::action_with_badge(
            'e',
            "Open Sound Rack",
            StudioCommand::OpenRack(rack),
            Some("RACK".into()),
        ));
        bus_petals.push(RadialPetal::action(
            'g',
            "Mod Links",
            RadialCommand::ShowModLinks,
        ));
        bus_petals.push(RadialPetal::action(
            'c',
            "Clear Clips",
            RadialCommand::ClearRackMeters { rack },
        ));
        bus_petals.push(RadialPetal::subring(
            't',
            "Add Modulator",
            format!("ADD MOD · {rack_name}"),
            add_rack_modulator_petals(rack),
        ));
        petals.push(RadialPetal::subring(
            'r',
            "Routing & Sends",
            format!("ROUTING · {rack_name}"),
            bus_petals,
        ));

        if let RackRef::Rack(id) = rack {
            petals.push(RadialPetal::action(
                'x',
                "Delete Rack",
                StudioCommand::DeleteEntity(EntityRef::Rack(RackRef::Rack(id))),
            ));
        }

        let role = match rack {
            RackRef::Master => "Master Rack",
            RackRef::Rack(id) => match self.project.rack(id).map(|r| r.role()) {
                Some(RackRole::Voice) => "Voice Rack",
                Some(RackRole::Bus) => "Group Bus",
                Some(RackRole::Return) => "Return Bus",
                Some(RackRole::Master) => "Master Rack",
                None => "Rack",
            },
        };

        RadialRing::new(format!("MIXER · {rack_name}"), Some(role.into()), petals)
    }

    fn build_sample_ring(
        &self,
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        slice_index: Option<usize>,
    ) -> RadialRing {
        let rack_name = self
            .project
            .rack(rack_id)
            .map_or_else(|| "Sampler".to_string(), |r| r.name.clone());
        let total_frames = self
            .parameters
            .module_sample_frames(rack_id, zone_id, module_id);
        let empty = total_frames == 0;
        let subtitle = match slice_index {
            Some(idx) => Some(format!("{rack_name} · Slice #{}", idx + 1)),
            None if empty => Some(format!("{rack_name} · No sample loaded")),
            None => Some(rack_name),
        };

        use crate::SampleCommand as Sample;
        let target = cadence_core::rack::module_sample_key(rack_id, zone_id, module_id);
        let action = |tag, label: &str, command, badge| {
            RadialPetal::action_with_badge(
                tag,
                label,
                StudioCommand::Sample { target, command },
                badge,
            )
        };
        let bound = |tag, label: &str, param| {
            RadialPetal::sculpt(
                Some(tag),
                format!("{label} Frame"),
                ParamRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                    param,
                },
                Some(label.into()),
                empty,
            )
        };
        let mut petals = vec![
            bound('1', "Start", ModuleParam::SampleStart),
            bound('2', "End", ModuleParam::SampleEnd),
            RadialPetal::action_with_badge(
                'w',
                "Sample Browser",
                StudioCommand::BrowseSamples,
                Some("WAV".into()),
            ),
        ];
        if !empty {
            let cropped = crate::param_ops::sampler_module(
                self.project,
                crate::module_sample_key(rack_id, zone_id, module_id),
            )
            .is_some_and(|sampler| sampler.is_cropped(total_frames));
            let edits = SampleEditOp::MENU
                .iter()
                .filter(|(_, _, edit)| cropped || *edit != SampleEditOp::Trim)
                .map(|&(tag, label, edit)| {
                    let badge = match edit {
                        SampleEditOp::FadeIn { .. } | SampleEditOp::FadeOut { .. } => None,
                        _ => Some("WAV".into()),
                    };
                    action(
                        tag,
                        &edit.command_label(label),
                        Sample::Process(edit),
                        badge,
                    )
                })
                .collect();
            let mut kit = Vec::new();
            if let Some(index) = slice_index {
                kit.push(action(
                    'r',
                    "Rename Slice",
                    Sample::RenameSlice(index),
                    None,
                ));
            }
            if self
                .workspace
                .active_sample_marker(
                    self.parameters,
                    crate::module_sample_key(rack_id, zone_id, module_id),
                )
                .is_some()
            {
                kit.push(action(
                    'e',
                    "Build Pad Kit",
                    Sample::BuildKit,
                    Some("KIT".into()),
                ));
            }
            kit.extend([
                action(
                    'w',
                    "Write RIFF Metadata",
                    Sample::WriteMetadata,
                    Some("RIFF".into()),
                ),
                action('x', "Clear All Slices", Sample::ClearSlices, None),
                self.reset_zoom_petal('z', DeckKind::Sample),
            ]);
            petals.extend([
                action('a', "Audition Sample", Sample::Audition, None),
                action('t', "Detect Hits", Sample::DetectHits, Some("AUTO".into())),
                action(
                    'g',
                    "Equal Grid Slice",
                    Sample::Grid,
                    Some(format!("{}×", self.workspace.sample().grid_divisions())),
                ),
                RadialPetal::subring('e', "Process WAV", "SAMPLE · PROCESS WAV", edits),
                RadialPetal::subring('f', "Kit & RIFF", "SAMPLE · KIT & RIFF", kit),
            ]);
        }

        RadialRing::new("SAMPLE / SLICE", subtitle, petals)
    }

    fn build_bank_ring(&self, lane_idx: usize, slot_idx: Option<usize>) -> RadialRing {
        let project_lanes = &self.project.lanes;
        let lane = project_lanes.get(lane_idx).or_else(|| project_lanes.last());
        let lane_name = lane.map_or_else(|| "Bank".to_string(), |l| l.name.clone());
        let muted = lane.is_some_and(|l| {
            self.playback.stage().effective_lane_flag(
                self.playback.document(),
                l.id,
                crate::live_session::MixFlag::Mute,
            )
        });
        let solo = lane.is_some_and(|l| {
            self.playback.stage().effective_lane_flag(
                self.playback.document(),
                l.id,
                crate::live_session::MixFlag::Solo,
            )
        });
        let subtitle = match slot_idx {
            Some(s) => Some(format!("Slot {}", s + 1)),
            None => Some("Launchpad".into()),
        };

        let mut petals = vec![RadialPetal::action(
            'e',
            "Open Material",
            RadialCommand::BankOpenPattern { lane_idx, slot_idx },
        )];
        if let Some(lane) = lane {
            petals.push(RadialPetal::action_with_badge(
                'w',
                "Lane Mute",
                RadialCommand::ToggleMute(crate::MixTarget::Lane(lane.id)),
                Some(if muted { "MUTED" } else { "OFF" }.into()),
            ));
            petals.push(RadialPetal::action_with_badge(
                's',
                "Lane Solo",
                RadialCommand::ToggleSolo(crate::MixTarget::Lane(lane.id)),
                Some(if solo { "SOLO" } else { "OFF" }.into()),
            ));
        }
        petals.push(RadialPetal::action(
            'a',
            "Audition",
            RadialCommand::BankAudition { lane_idx, slot_idx },
        ));

        RadialRing::new(format!("BANK · {lane_name}"), subtitle, petals)
    }

    fn build_graph_ring(&self, is_composition: bool, col: usize, row: usize) -> RadialRing {
        let open_target;
        let mut toggle_petal: Option<RadialPetal> = None;
        let (title, subtitle) = if is_composition {
            let target = CompositionTarget::columns(self.project)
                .get(col)
                .and_then(|c| c.get(row))
                .copied();
            open_target = target.map(GraphTarget::from);
            match target {
                Some(CompositionTarget::Node(id)) => {
                    let name = self
                        .project
                        .node(id)
                        .map_or_else(|| format!("Node {id}"), Node::display_name);
                    let kind = self.project.node(id).map_or("Material", |n| n.body.label());
                    if let Some(NodeBody::Apply { op, bypassed, .. }) =
                        self.project.node(id).map(|n| &n.body)
                    {
                        if op.can_bypass() {
                            toggle_petal = Some(RadialPetal::action_with_badge(
                                'w',
                                if *bypassed { "Enable" } else { "Toggle Bypass" },
                                RadialCommand::ToggleBypass(crate::BypassTarget::Node(id)),
                                Some(if *bypassed { "BYP" } else { "ON" }.into()),
                            ));
                        }
                    }
                    (format!("NODE · {name}"), Some(kind.to_string()))
                }
                Some(CompositionTarget::Lane(id)) => {
                    let name = self
                        .project
                        .lane(id)
                        .map_or_else(|| format!("Lane {id}"), |l| l.name.clone());
                    let muted = self.playback.stage().effective_lane_flag(
                        self.playback.document(),
                        id,
                        crate::live_session::MixFlag::Mute,
                    );
                    toggle_petal = Some(RadialPetal::action_with_badge(
                        'w',
                        "Toggle Mute",
                        RadialCommand::ToggleMute(crate::MixTarget::Lane(id)),
                        Some(if muted { "MUTED" } else { "OFF" }.into()),
                    ));
                    (format!("LANE · {name}"), Some("Composition Lane".into()))
                }
                Some(CompositionTarget::Rack(id)) => {
                    let name = self
                        .project
                        .rack(id)
                        .map_or_else(|| format!("Rack {id}"), |r| r.name.clone());
                    let rack = RackRef::Rack(id);
                    let muted = self.playback.document().flags().rack_muted(rack);
                    toggle_petal = Some(RadialPetal::action_with_badge(
                        'w',
                        "Toggle Mute",
                        RadialCommand::ToggleMute(crate::MixTarget::Rack(rack)),
                        Some(if muted { "MUTED" } else { "OFF" }.into()),
                    ));
                    (format!("RACK · {name}"), Some("Voice Rack".into()))
                }
                None => ("COMPOSITION NODE".into(), Some("Composition Graph".into())),
            }
        } else {
            let target = GraphTarget::columns(self.project)
                .get(col)
                .and_then(|c| c.get(row))
                .copied();
            open_target = target;
            match target {
                Some(t) => {
                    let name = self.playback.document().graph_target_label(t);
                    match t {
                        GraphTarget::Effect(id) => {
                            let bypassed = self.project.device(id).is_some_and(|(_, d)| d.bypassed);
                            toggle_petal = Some(RadialPetal::action_with_badge(
                                'w',
                                "Toggle Bypass",
                                RadialCommand::ToggleBypass(crate::BypassTarget::Effect(id)),
                                Some(if bypassed { "BYP" } else { "ON" }.into()),
                            ));
                        }
                        GraphTarget::Rack(rack) => {
                            let muted = self.playback.document().flags().rack_muted(rack);
                            toggle_petal = Some(RadialPetal::action_with_badge(
                                'w',
                                "Toggle Mute",
                                RadialCommand::ToggleMute(crate::MixTarget::Rack(rack)),
                                Some(if muted { "MUTED" } else { "OFF" }.into()),
                            ));
                        }
                        GraphTarget::Lane(id) => {
                            let muted = self.playback.stage().effective_lane_flag(
                                self.playback.document(),
                                id,
                                crate::live_session::MixFlag::Mute,
                            );
                            toggle_petal = Some(RadialPetal::action_with_badge(
                                'w',
                                "Toggle Mute",
                                RadialCommand::ToggleMute(crate::MixTarget::Lane(id)),
                                Some(if muted { "MUTED" } else { "OFF" }.into()),
                            ));
                        }
                        GraphTarget::Node(_) | GraphTarget::Macro(_) => {}
                    }
                    let role = match t {
                        GraphTarget::Node(_) => "Material Node",
                        GraphTarget::Lane(_) => "Lane",
                        GraphTarget::Macro(_) => "Project Macro",
                        GraphTarget::Rack(RackRef::Master) => "Master Rack",
                        GraphTarget::Rack(RackRef::Rack(id)) => {
                            match self.project.rack(id).map(|r| r.role()) {
                                Some(RackRole::Voice) => "Voice Rack",
                                Some(RackRole::Bus) => "Group Bus",
                                Some(RackRole::Return) => "Return Bus",
                                Some(RackRole::Master) => "Master Rack",
                                None => "Rack",
                            }
                        }
                        GraphTarget::Effect(_) => "Rack Effect",
                    };
                    (format!("SIGNAL · {name}"), Some(role.into()))
                }
                None => ("SIGNAL NODE".into(), Some("Signal Graph".into())),
            }
        };
        let mut petals = Vec::new();
        if let Some(target) = open_target {
            petals.push(RadialPetal::action_with_badge(
                'e',
                "Open Node",
                StudioCommand::from(target),
                Some("ENTER".into()),
            ));
        }
        if let Some(toggle) = toggle_petal {
            petals.push(toggle);
        }
        petals.push(self.reset_zoom_petal('z', DeckKind::Graph));

        RadialRing::new(title, subtitle, petals)
    }

    fn build_macro_ring(&self, index: u8) -> RadialRing {
        let slot_num = usize::from(index) + 1;
        let mac_name = self.project.macro_control(index).map_or_else(
            || format!("M{slot_num}"),
            |m| format!("M{slot_num} {}", m.name),
        );
        let addr = ParamRef::Macro { index };

        let mut petals = vec![
            RadialPetal::sculpt(Some('1'), "Value", addr, Some("Value".into()), false),
            RadialPetal::action('a', "Add Binding", RadialCommand::MacroAddBinding { index }),
            RadialPetal::action(
                'r',
                "Rename Macro",
                StudioCommand::RenameEntity(EntityRef::Macro(index)),
            ),
            RadialPetal::action_with_badge(
                't',
                "MIDI Learn",
                RadialCommand::MidiLearnParam { address: addr },
                Some("CC".into()),
            ),
            RadialPetal::action_with_badge(
                'd',
                "Mod Links",
                RadialCommand::ShowModLinks,
                Some("MOD".into()),
            ),
        ];
        if let Some(binding) = self.workspace.macros().binding() {
            let has_binding = self
                .project
                .macro_control(index)
                .is_some_and(|m| binding < m.bindings.len());
            if has_binding {
                petals.push(RadialPetal::action_with_badge(
                    'w',
                    "Invert Binding",
                    RadialCommand::InvertMacroBinding { index, binding },
                    Some("INV".into()),
                ));
            }
        }
        petals.push(RadialPetal::action(
            'x',
            "Clear Macro",
            RadialCommand::ClearMacro { index },
        ));

        RadialRing::new(
            format!("MACRO · {mac_name}"),
            Some("Project Macro".into()),
            petals,
        )
    }

    fn build_deck_generic_ring(&self, deck: DeckKind) -> RadialRing {
        if deck == DeckKind::Output {
            let petals = vec![
                self.tile_zoom_petal('f'),
                RadialPetal::action_with_badge(
                    'c',
                    "Clear Clips",
                    StudioCommand::Transport(crate::TransportCommand::ClearMeters),
                    Some("T".into()),
                ),
                RadialPetal::action_with_badge(
                    'w',
                    "Hide Output Monitor",
                    StudioCommand::ToggleOutputMonitor,
                    Some("G".into()),
                ),
                RadialPetal::action_with_badge(
                    'q',
                    "Action Palette",
                    StudioCommand::OpenPalette,
                    Some("`".into()),
                ),
                RadialPetal::action_with_badge(
                    'g',
                    "Open Guide",
                    StudioCommand::HELP,
                    Some("HELP".into()),
                ),
            ];
            return RadialRing::new(
                "OUTPUT RADIAL",
                Some("Master Output Monitor".into()),
                petals,
            );
        }

        if deck == DeckKind::Take {
            let mut petals = vec![RadialPetal::action_with_badge(
                't',
                if self.playback.takes().is_armed() {
                    "Disarm Take"
                } else {
                    "Arm Take"
                },
                StudioCommand::Transport(crate::TransportCommand::ToggleTakeArmed),
                Some(
                    if self.playback.takes().is_armed() {
                        "ARMED"
                    } else {
                        "OFF"
                    }
                    .into(),
                ),
            )];
            if self.playback.takes().has_material() {
                petals.extend([
                    RadialPetal::action_with_badge(
                        'e',
                        "Commit Take",
                        RadialCommand::KeepTakeSelection,
                        Some("KEEP".into()),
                    ),
                    RadialPetal::action('x', "Discard Take", StudioCommand::DiscardTake),
                ]);
            }
            petals.extend([
                RadialPetal::action_with_badge(
                    'r',
                    "Record Audio",
                    StudioCommand::Transport(crate::TransportCommand::ToggleAudioRecord),
                    Some(
                        if self.capture.recording().is_active() {
                            "REC"
                        } else {
                            "OFF"
                        }
                        .into(),
                    ),
                ),
                self.tile_zoom_petal('f'),
                RadialPetal::action_with_badge(
                    'q',
                    "Action Palette",
                    StudioCommand::OpenPalette,
                    Some("`".into()),
                ),
                RadialPetal::action_with_badge(
                    'g',
                    "Open Guide",
                    StudioCommand::HELP,
                    Some("HELP".into()),
                ),
            ]);
            return RadialRing::new("TAKE", Some("Live Takes & Recording".into()), petals);
        }

        if deck == DeckKind::Midi {
            let cur = self.capture.devices().tab;
            let petals = vec![
                RadialPetal::action_with_badge(
                    '1',
                    "Audio I/O",
                    StudioCommand::SetDevicesTab(DevicesTab::Audio),
                    (cur == DevicesTab::Audio).then(|| "ACTIVE".into()),
                ),
                RadialPetal::action_with_badge(
                    '2',
                    "MIDI Setup",
                    StudioCommand::SetDevicesTab(DevicesTab::Midi),
                    (cur == DevicesTab::Midi).then(|| "ACTIVE".into()),
                ),
                RadialPetal::action_with_badge(
                    'r',
                    "Rescan Devices",
                    StudioCommand::RescanAudio,
                    Some("OS".into()),
                ),
                RadialPetal::action_with_badge(
                    'w',
                    "Restart Audio",
                    StudioCommand::RestartAudio,
                    Some("STREAM".into()),
                ),
                RadialPetal::action_with_badge(
                    'x',
                    "Audio Panic",
                    StudioCommand::AudioPanic,
                    Some("MUTE".into()),
                ),
                RadialPetal::action_with_badge(
                    's',
                    "Save Config",
                    StudioCommand::SaveConfig,
                    Some("DISK".into()),
                ),
                self.tile_zoom_petal('f'),
                RadialPetal::action_with_badge(
                    'g',
                    "Open Guide",
                    StudioCommand::HELP,
                    Some("HELP".into()),
                ),
            ];
            return RadialRing::new(
                "DEVICES",
                Some(match cur {
                    DevicesTab::Audio => "Audio I/O".into(),
                    DevicesTab::Midi => "MIDI & Controllers".into(),
                }),
                petals,
            );
        }

        let mut petals = Vec::new();
        let is_focused_deck = self.workspace.focused_deck_kind() == Some(deck);
        if deck == DeckKind::Pattern
            && self
                .workspace
                .material_context(self.project)
                .can_edit_current_node_notes()
        {
            petals.push(RadialPetal::action_with_badge(
                'c',
                "Toggle Phrase Bloom",
                RadialCommand::TogglePhraseBloom,
                Some(
                    if self.bindings.composing() {
                        "ON"
                    } else {
                        "OFF"
                    }
                    .into(),
                ),
            ));
        }
        petals.push(RadialPetal::action_with_badge(
            'q',
            "Action Palette",
            StudioCommand::OpenPalette,
            Some("`".into()),
        ));
        if matches!(
            deck,
            DeckKind::Arrange | DeckKind::Pattern | DeckKind::Sample | DeckKind::Graph
        ) || (deck == DeckKind::Rack && self.workspace.rack_ui().tab == RackTab::Patchbay)
        {
            petals.push(self.reset_zoom_petal('z', deck));
        }
        if is_focused_deck {
            if let Some(address) = self.controls().focused_automatable_control_param() {
                petals.push(RadialPetal::action_with_badge(
                    't',
                    "MIDI Learn",
                    RadialCommand::MidiLearnParam { address },
                    Some("CC".into()),
                ));
            }
        }
        petals.push(self.tile_zoom_petal('f'));
        petals.push(RadialPetal::action_with_badge(
            'g',
            "Open Guide",
            StudioCommand::HELP,
            Some("HELP".into()),
        ));

        RadialRing::new(
            format!("{} RADIAL", deck.label().to_ascii_uppercase()),
            None,
            petals,
        )
    }

    fn build_lens_picker_petals(&self, target_tile: Option<TileId>) -> Vec<RadialPetal> {
        let current = target_tile.and_then(|t| self.workspace.layout().deck(t).map(|d| d.kind));
        let is_open = |kind: DeckKind| {
            self.workspace.layout().visible().into_iter().any(|id| {
                self.workspace
                    .layout()
                    .deck(id)
                    .is_some_and(|d| d.kind == kind)
            })
        };
        let make_petal = |tag: char, kind: DeckKind, label: &str| {
            let badge = if target_tile.is_some() {
                (current == Some(kind)).then(|| "ACTIVE".into())
            } else {
                is_open(kind).then(|| "OPEN".into())
            };
            let cmd = match target_tile {
                Some(tile) => RadialCommand::SetTileKind { tile, kind },
                None => RadialCommand::AddTileKind(kind),
            };
            RadialPetal::action_with_badge(tag, label, cmd, badge)
        };
        let more_petals = vec![
            make_petal('1', DeckKind::Macros, "Macros"),
            make_petal('2', DeckKind::Take, "Take"),
            make_petal('3', DeckKind::Midi, "Devices"),
            make_petal('4', DeckKind::Effect, "Effect"),
            make_petal('5', DeckKind::Output, "Output"),
        ];
        vec![
            make_petal('1', DeckKind::Arrange, "Arrange"),
            make_petal('2', DeckKind::Pattern, "Pattern"),
            make_petal('3', DeckKind::Rack, "Rack"),
            make_petal('4', DeckKind::Mixer, "Mixer"),
            make_petal('5', DeckKind::Sample, "Sample"),
            make_petal('w', DeckKind::Bank, "Bank"),
            make_petal('e', DeckKind::Graph, "Graph"),
            RadialPetal::subring('r', "More Lenses", "MORE LENSES", more_petals),
        ]
    }

    fn build_tile_lens_ring(&self, tile: TileId) -> RadialRing {
        let current = self.workspace.layout().deck(tile).map(|d| d.kind);
        RadialRing::new(
            "SWITCH TILE LENS",
            current.map(|k| format!("Current: {}", k.label())),
            self.build_lens_picker_petals(Some(tile)),
        )
    }

    fn build_add_tile_ring(&self) -> RadialRing {
        RadialRing::new(
            "ADD TILE",
            Some("Split workspace with lens".into()),
            self.build_lens_picker_petals(None),
        )
    }

    fn branch_pattern_petals(&self, tile: Option<TileId>, node_id: Id) -> Vec<RadialPetal> {
        use BranchPatternPreset::*;
        let Ok(kind) = self.project.node_type(node_id) else {
            return Vec::new();
        };
        let notes = kind == NodeType::Notes;
        [
            ('1', "Variation (Δ)", Variation, "EDIT"),
            ('2', "Octave Up", TransposeUpOctave, "+1 OCT"),
            ('3', "Octave Down", TransposeDownOctave, "-1 OCT"),
            ('4', "Arp ×2", Arp, "ARP"),
            (
                if notes { '5' } else { '2' },
                "Shift +2 Steps",
                Shift,
                "ROT",
            ),
            ('w', "Swing 18%", Swing, "GROOVE"),
            (if notes { 'e' } else { '5' }, "Chance 75%", Chance, "PROB"),
            (if notes { 'r' } else { 'w' }, "Reverse", Reverse, "FLIP"),
        ]
        .into_iter()
        .filter(|(_, _, preset, _)| preset.branch(node_id, kind).is_some())
        .map(|(tag, label, preset, badge)| {
            RadialPetal::action_with_badge(
                tag,
                label,
                RadialCommand::BranchPattern {
                    tile,
                    node_id,
                    preset,
                },
                Some(badge.to_owned()),
            )
        })
        .collect()
    }

    fn build_branch_pattern_ring(&self, tile: Option<TileId>, node_id: Id) -> RadialRing {
        let name = self
            .project
            .node(node_id)
            .map_or_else(|| "Pattern".into(), Node::display_name);
        RadialRing::new(
            format!("+ BRANCH FROM {name}"),
            Some("Non-destructive child · parent stays linked".into()),
            self.branch_pattern_petals(tile, node_id),
        )
    }
}
