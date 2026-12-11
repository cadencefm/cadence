//! Unified Element & Per-Parameter Bind Radial builders across all domain entities.

use super::{
    dynamic_petal_tag, BranchPatternPreset, NoteSculptField, PatternNoteTweak,
    PatternQuickTransform, PlacementQuickWrap, QuantizeMode, RadialCommand, RadialPetal,
    RadialRing, RadialTarget, RootMaterialKind,
};
use crate::layout::{DeckKind, TileId};
use crate::sample_deck::{active_slice_index_for_cursor, effective_sampler_bounds};
use crate::view::{CompositionTarget, GraphTarget};
use crate::{App, ControlTarget, Detail, DevicesTab, EditScope, MixerSlot, RackTab, SampleEditOp};
use cadence_core::macros::{MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};
use cadence_core::material::{Id, Node, NodeBody, NodeType, ValueUnit};
use cadence_core::mixer::{EffectKind, EffectKindTag, OutParam, RackRef, RackRole};
use cadence_core::params::{
    ConductorSlotParam, EntityRef, InstrumentParam, ParamRef, ValueMode, VoiceSlotParam,
};
use cadence_core::rack::{ModuleKindTag, ModuleParam, RackParam, ZoneParam};

const EFFECT_MENU_ORDER: [EffectKindTag; 8] = [
    EffectKindTag::Eq,
    EffectKindTag::Filter,
    EffectKindTag::Compressor,
    EffectKindTag::Drive,
    EffectKindTag::Chorus,
    EffectKindTag::Delay,
    EffectKindTag::Reverb,
    EffectKindTag::Limiter,
];

const fn effect_kind_tag_char(kind: EffectKindTag) -> char {
    match kind {
        EffectKindTag::Eq => 'e',
        EffectKindTag::Filter => 'f',
        EffectKindTag::Compressor => 'c',
        EffectKindTag::Drive => 'd',
        EffectKindTag::Chorus => 'w',
        EffectKindTag::Delay => 't',
        EffectKindTag::Reverb => 'r',
        EffectKindTag::Limiter => 's',
    }
}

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
        RadialPetal::action(
            '1',
            "LFO (Auto-Pan / Sweep)",
            RadialCommand::AddRackModulator {
                rack,
                kind: RackModKindTag::Lfo,
            },
            Some("LFO".into()),
            false,
        ),
        RadialPetal::action(
            '2',
            "Envelope (Triggered Pump)",
            RadialCommand::AddRackModulator {
                rack,
                kind: RackModKindTag::Env,
            },
            Some("ENV".into()),
            false,
        ),
    ]
}

fn add_effect_petals(rack: RackRef) -> Vec<RadialPetal> {
    EFFECT_MENU_ORDER
        .into_iter()
        .map(|kind| {
            RadialPetal::action(
                effect_kind_tag_char(kind),
                kind.label(),
                RadialCommand::AddEffect { rack, kind },
                Some(kind.short_tag().into()),
                false,
            )
        })
        .collect()
}

fn add_module_petals(rack_id: Id, zone_id: u16) -> Vec<RadialPetal> {
    ModuleKindTag::ADDABLE
        .iter()
        .copied()
        .map(|kind| {
            RadialPetal::action(
                module_kind_tag_char(kind),
                kind.label(),
                RadialCommand::RackAddModule {
                    rack_id,
                    zone_id,
                    kind,
                },
                Some(kind.short_badge().into()),
                false,
            )
        })
        .collect()
}

impl App {
    /// Resolve the authoritative [`RadialTarget`] for `Q` (Target/Context Pie):
    /// hover-first against whatever parameter or entity is under the cursor,
    /// falling back cleanly to the focused deck's selected entity.
    pub fn radial_target_from_hover_or_focus(&self) -> (RadialTarget, super::RadialOrigin) {
        if let Some(hov) = self.hovered_context() {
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
    /// without mutating `self.control_cursor` during hover inspection.
    pub fn radial_target_for_object_control(&self, row: usize) -> Option<RadialTarget> {
        let ctrl = self.control_descriptors().into_iter().nth(row)?;
        match ctrl.target {
            ControlTarget::Chain { node, site } => Some(RadialTarget::ChainStage {
                site,
                node_id: node,
                curve_id: None,
            }),
            ControlTarget::ControlStage { stage, curve } => self
                .sole_reader_site(stage)
                .ok()
                .or_else(|| self.outer_chain_site_for_detail())
                .map(|site| RadialTarget::ChainStage {
                    site,
                    node_id: stage,
                    curve_id: Some(curve),
                }),
            ControlTarget::Effect(device_id) => self
                .effect(device_id)
                .map(|(rack, _)| RadialTarget::Effect { rack, device_id }),
            ControlTarget::Param(address)
            | ControlTarget::SectionValue { address, .. }
            | ControlTarget::InstanceValue { address, .. }
                if address.is_automatable() =>
            {
                Some(RadialTarget::FocusedParam { address })
            }
            ControlTarget::Lane(lane_id)
            | ControlTarget::LaneMute(lane_id)
            | ControlTarget::LaneSolo(lane_id) => Some(RadialTarget::ArrangeLane { lane_id }),
            ControlTarget::Placement(placement_id) => {
                self.block(placement_id)
                    .map(|b| RadialTarget::ArrangePlacement {
                        lane_id: b.lane,
                        placement_id,
                        start_step: b.start_step().max(0) as u32,
                    })
            }
            ControlTarget::Macro(index) | ControlTarget::MacroBinding { index, .. } => {
                Some(RadialTarget::MacroSlot { index })
            }
            ControlTarget::Rack(rack_ref) => match rack_ref {
                RackRef::Rack(rack_id) => self
                    .voice_patch(rack_id)
                    .and_then(|p| p.zones.first())
                    .map(|z| RadialTarget::RackZone {
                        rack_id,
                        zone_id: z.id,
                    })
                    .or(Some(RadialTarget::MixerRack { rack: rack_ref })),
                RackRef::Master => Some(RadialTarget::MixerRack { rack: rack_ref }),
            },
            ControlTarget::Node(node_id)
            | ControlTarget::SongHarmony(node_id)
            | ControlTarget::ModulationLink { node: node_id, .. } => {
                Some(RadialTarget::MaterialNode { node_id })
            }
            _ => None,
        }
    }

    /// Resolve the authoritative [`RadialTarget`] for `BankHit::MaterialRow(index)` by row index.
    pub fn radial_target_for_bank_material(&self, index: usize) -> Option<RadialTarget> {
        self.visible_nodes()
            .get(index)
            .map(|n| RadialTarget::MaterialNode { node_id: n.id })
    }

    /// Resolve the authoritative [`RadialTarget`] for `BankHit::SectionPill(index)` by pill index.
    pub fn radial_target_for_bank_section(&self, index: usize) -> Option<RadialTarget> {
        let section_id = self.effective_bank_sections().get(index).copied()?;
        self.resolve_placed_section_for_id(section_id)
            .map(|placed| RadialTarget::ArrangeSection {
                instance_id: placed.instance,
            })
    }

    /// Resolve the authoritative [`RadialTarget`] for whichever deck and cursor currently own focus.
    pub fn radial_target_from_focus(&self) -> RadialTarget {
        use crate::commands::NormalScope;
        let scope = self.normal_scope();
        match scope {
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if let Some(pid) = self.selected_placement {
                    if let Some(block) = self.block(pid) {
                        return RadialTarget::ArrangePlacement {
                            lane_id: block.lane,
                            placement_id: pid,
                            start_step: block.start_step().max(0) as u32,
                        };
                    }
                }
                if let Some(lane_id) = self.selected_lane.filter(|&id| self.lane(id).is_some()) {
                    return RadialTarget::ArrangeLane { lane_id };
                }
                if let Some(sec) = self.section_at_cursor() {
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
                if let Some(node_id) = self.selected_node.filter(|&id| self.node(id).is_some()) {
                    RadialTarget::PatternStep {
                        node_id,
                        step: self.cursor,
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
                let rack_id = self
                    .detail_voice_rack_id()
                    .or_else(|| self.selected_voice_rack_id());
                if let Some(rack_id) = rack_id {
                    if let Some(patch) = self.voice_patch(rack_id) {
                        let z_idx = self.active_zone_index(patch);
                        if let Some(zone) = patch.zones.get(z_idx) {
                            let zone_id = zone.id;
                            match self.rack_ui.tab {
                                RackTab::Zones => {
                                    return RadialTarget::RackZone { rack_id, zone_id };
                                }
                                RackTab::Patchbay => {
                                    if let Some(cable_id) = self
                                        .rack_ui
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
                                        .focused_patchbay_module_in(zone)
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
                                        self.control_descriptors().get(self.control_cursor)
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
                                        .focused_rack_module_id(patch)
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
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                if let Detail::Effect(device_id) = self.detail {
                    if let Some((rack, _)) = self.effect(device_id) {
                        return RadialTarget::Effect { rack, device_id };
                    }
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Effect,
                }
            }
            NormalScope::Mixer => {
                if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                    if let Some(device_id) = self.mixer_focused_insert(idx) {
                        return RadialTarget::Effect {
                            rack: self.selected_rack,
                            device_id,
                        };
                    }
                }
                RadialTarget::MixerRack {
                    rack: self.selected_rack,
                }
            }
            NormalScope::DetailRackBus => {
                let rack = self.detail_rack().unwrap_or(self.selected_rack);
                match self.rack_chain_focus(rack) {
                    crate::RackChainFocus::Effect(device_id) => {
                        return RadialTarget::Effect { rack, device_id };
                    }
                    crate::RackChainFocus::Modulator(modulator) => {
                        return RadialTarget::RackModulator { rack, modulator };
                    }
                    crate::RackChainFocus::Overview | crate::RackChainFocus::Out => {}
                }
                if let Some(&ControlTarget::Effect(device_id)) = self
                    .control_descriptors()
                    .get(self.control_cursor)
                    .map(|c| &c.target)
                {
                    return RadialTarget::Effect { rack, device_id };
                }
                RadialTarget::MixerRack { rack }
            }
            NormalScope::DetailPlacement => {
                match self
                    .control_descriptors()
                    .get(self.control_cursor)
                    .map(|c| c.target.clone())
                {
                    Some(ControlTarget::Chain { node, site }) => {
                        return RadialTarget::ChainStage {
                            site,
                            node_id: node,
                            curve_id: None,
                        };
                    }
                    Some(ControlTarget::ControlStage { stage, curve }) => {
                        if let Some(site) = self
                            .sole_reader_site(stage)
                            .ok()
                            .or_else(|| self.outer_chain_site_for_detail())
                        {
                            return RadialTarget::ChainStage {
                                site,
                                node_id: stage,
                                curve_id: Some(curve),
                            };
                        }
                    }
                    _ => {}
                }
                if let Detail::Placement(placement_id) = self.detail {
                    if let Some(block) = self.block(placement_id) {
                        return RadialTarget::ArrangePlacement {
                            lane_id: block.lane,
                            placement_id,
                            start_step: block.start_step().max(0) as u32,
                        };
                    }
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Placement,
                }
            }
            NormalScope::DetailSection => {
                if let Detail::Section(id) = self.detail {
                    if let Some(placed) = self.resolve_placed_section_for_id(id) {
                        return RadialTarget::ArrangeSection {
                            instance_id: placed.instance,
                        };
                    }
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Section,
                }
            }
            NormalScope::DetailLane => {
                match self
                    .control_descriptors()
                    .get(self.control_cursor)
                    .map(|c| c.target.clone())
                {
                    Some(ControlTarget::Chain { node, site }) => {
                        return RadialTarget::ChainStage {
                            site,
                            node_id: node,
                            curve_id: None,
                        };
                    }
                    Some(ControlTarget::ControlStage { stage, curve }) => {
                        if let Some(site) = self
                            .sole_reader_site(stage)
                            .ok()
                            .or_else(|| self.outer_chain_site_for_detail())
                        {
                            return RadialTarget::ChainStage {
                                site,
                                node_id: stage,
                                curve_id: Some(curve),
                            };
                        }
                    }
                    _ => {}
                }
                if let Detail::Lane(lane_id) = self.detail {
                    return RadialTarget::ArrangeLane { lane_id };
                }
                RadialTarget::DeckGeneric {
                    deck: DeckKind::Lane,
                }
            }
            NormalScope::Sample => {
                if let Some((rack_id, zone_id, module_id)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                {
                    let slice_index = self
                        .sampler_module_at(rack_id, zone_id, module_id)
                        .and_then(|smp| {
                            let frames = self.module_sample_frames(rack_id, zone_id, module_id);
                            let (start, end) = effective_sampler_bounds(smp, frames);
                            let regions = cadence_core::dsp::slice_regions(&smp.slices, start, end);
                            active_slice_index_for_cursor(&regions, self.sample_ui.cursor_frame)
                        });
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
                if self.bank_target_is_material() {
                    if let Some(node_id) = self.selected_node.filter(|&id| self.node(id).is_some())
                    {
                        RadialTarget::MaterialNode { node_id }
                    } else {
                        RadialTarget::Bank {
                            lane_idx: self.view_state.bank_lane_idx,
                            slot_idx: None,
                        }
                    }
                } else {
                    RadialTarget::Bank {
                        lane_idx: self.view_state.bank_lane_idx,
                        slot_idx: Some(self.view_state.bank_launch_idx),
                    }
                }
            }
            NormalScope::GraphSignal => RadialTarget::GraphNode {
                is_composition: false,
                col: self.view_state.graph_col,
                row: self.view_state.graph_row,
            },
            NormalScope::GraphComposition => RadialTarget::GraphNode {
                is_composition: true,
                col: self.view_state.composition_col,
                row: self.view_state.composition_row,
            },
            NormalScope::Macros => RadialTarget::MacroSlot {
                index: self
                    .view_state
                    .macro_cursor
                    .min(MAX_PROJECT_MACROS.saturating_sub(1)) as u8,
            },
            NormalScope::Take => RadialTarget::DeckGeneric {
                deck: DeckKind::Take,
            },
            NormalScope::DevicesAudio | NormalScope::DevicesMidi => RadialTarget::DeckGeneric {
                deck: DeckKind::Midi,
            },
            NormalScope::Global => {
                let deck = self
                    .layout
                    .deck(self.layout.focus())
                    .map_or(DeckKind::Arrange, |d| d.kind);
                RadialTarget::DeckGeneric { deck }
            }
        }
    }

    pub fn focused_automatable_control_param(&self) -> Option<ParamRef> {
        if self.deck_focused() {
            if let Some(rack_id) = self.detail_voice_rack_id() {
                if self.rack_ui.tab == RackTab::Patchbay {
                    return self
                        .active_rack_zone(rack_id)
                        .zip(self.rack_ui.patchbay_cable_id)
                        .filter(|(zone, cid)| zone.cable(*cid).is_some())
                        .map(|(zone, cable)| ParamRef::Cable {
                            rack: rack_id,
                            zone: zone.id,
                            cable,
                        });
                }
            }
            let controls = self.control_descriptors();
            return controls
                .get(self.control_cursor)
                .and_then(|c| match c.target {
                    ControlTarget::Param(addr)
                    | ControlTarget::SectionValue { address: addr, .. }
                    | ControlTarget::InstanceValue { address: addr, .. }
                        if addr.is_automatable() =>
                    {
                        Some(addr)
                    }
                    _ => None,
                });
        }
        if self.mixer_canvas_focused() {
            let rack = self.selected_rack;
            return match self.view_state.mixer_slot {
                MixerSlot::Fader => Some(ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                }),
                MixerSlot::Pan => Some(ParamRef::Out {
                    rack,
                    param: OutParam::Pan,
                }),
                MixerSlot::Send(idx) => {
                    self.mixer_focused_send(idx)
                        .map(|(rack_id, target)| ParamRef::Send {
                            rack: RackRef::Rack(rack_id),
                            target,
                        })
                }
                MixerSlot::Insert(_) | MixerSlot::Output | MixerSlot::Duck(_) => None,
            };
        }
        if self.sample_deck_focused() {
            if self.sample_ui.toolbar_field == crate::state::SampleToolbarField::LoopXfade {
                if let Some((rack, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                {
                    return Some(ParamRef::Module {
                        rack,
                        zone,
                        module,
                        param: ModuleParam::LoopXfade,
                    });
                }
            }
            return None;
        }
        if self.pattern_canvas_focused()
            && self.scope == EditScope::Definition
            && !self.value_canvas()
            && !self.can_edit_current_node_notes()
        {
            if let Some(node) = self.selected_node_object() {
                if let Some(param) = node.body.primary_node_param() {
                    return Some(ParamRef::Node {
                        node: node.id,
                        param,
                    });
                }
            }
        }
        if self.graph_focused() && self.view_state.graph_mode == crate::GraphMode::Composition {
            if let Some(crate::view::CompositionTarget::Node(node_id)) =
                self.selected_composition_target()
            {
                if let Some(param) = self.node(node_id).and_then(|n| n.body.primary_node_param()) {
                    return Some(ParamRef::Node {
                        node: node_id,
                        param,
                    });
                }
            }
        }
        None
    }

    pub(crate) fn param_is_disabled_in_ui(&self, address: ParamRef) -> bool {
        match address {
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } if param.is_frame_based() => self.module_sample_frames(rack, zone, module) == 0,
            _ => false,
        }
    }

    /// Build the per-parameter `;` bind & actions sub-ring (`Assign Macro ▸`, `MIDI Learn`,
    /// `Modulation Curve ▸`, `Unlink Modulations`, `Reset Default`, `Exact Value…`).
    pub fn build_param_bind_ring(&self, address: ParamRef, param_label: &str) -> RadialRing {
        let disabled = self.param_is_disabled_in_ui(address);
        let mut petals = vec![RadialPetal::sculpt(
            Some('1'),
            param_label,
            address,
            Some(param_label.into()),
            disabled,
        )];

        if address.is_automatable() {
            // 1. Assign Macro ▸ (`M1..M8` = 8 petals `1..8`, exact 8-petal ring fit!).
            let macro_petals: Vec<RadialPetal> = (0..MAX_PROJECT_MACROS)
                .map(|i| {
                    let slot = i as u8;
                    let tag = char::from_digit((i + 1) as u32, 10).unwrap_or('1');
                    let (label, badge) = if let Some(mac) = self.doc.project().macro_control(slot) {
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
                    RadialPetal::action(
                        tag,
                        label,
                        RadialCommand::BindParamToMacro { address, slot },
                        badge,
                        false,
                    )
                })
                .collect();
            petals.push(RadialPetal::subring(
                'w',
                "Assign Macro",
                format!("{param_label} · ASSIGN MACRO"),
                macro_petals,
            ));

            // 2. MIDI Learn (`MidiTarget::Param` or `ProjectMacro`).
            let learn_cmd = match address {
                ParamRef::Macro { index } => RadialCommand::MidiLearnMacro { index },
                _ => RadialCommand::MidiLearnParam { address },
            };
            petals.push(RadialPetal::action(
                't',
                "MIDI Learn",
                learn_cmd,
                Some("CC".into()),
                false,
            ));

            // 3. Modulation Curve ▸ (existing `Values` nodes + `New Modulation…`).
            let mut curve_petals: Vec<RadialPetal> = Vec::new();
            curve_petals.push(RadialPetal::action(
                'c',
                "New Modulation…",
                RadialCommand::AttachModulation {
                    address,
                    node: None,
                },
                Some("CURVE".into()),
                false,
            ));
            for (idx, node) in self
                .doc
                .project()
                .nodes
                .iter()
                .filter(|n| {
                    self.doc.project().node_type(n.id).ok()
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
                    None,
                    false,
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
                .doc
                .project()
                .modulations
                .iter()
                .filter(|m| m.target == address)
                .count();
            if mod_count > 0 {
                petals.push(RadialPetal::action(
                    'x',
                    "Unlink Modulations",
                    RadialCommand::UnlinkAllModulations { address },
                    Some(format!("{mod_count}")),
                    true,
                ));
            }
        }

        if !disabled {
            if let Some((rack_id, target)) = address.as_voice() {
                let is_pinned = self
                    .voice_patch(rack_id)
                    .is_some_and(|p| p.panel_pins.iter().any(|pin| pin.target == target));
                petals.push(RadialPetal::action(
                    'q',
                    if is_pinned {
                        "Unpin Quick"
                    } else {
                        "Pin to Quick"
                    },
                    RadialCommand::ToggleRackPin { address },
                    Some(if is_pinned { "PINNED" } else { "QUICK" }.into()),
                    false,
                ));
            }
            petals.push(RadialPetal::action(
                'r',
                "Reset Default",
                RadialCommand::ResetParamDefault { address },
                Some("0".into()),
                false,
            ));
            petals.push(RadialPetal::action(
                'e',
                "Exact Value…",
                RadialCommand::ExactParamInput { address },
                Some("=".into()),
                false,
            ));
        }

        RadialRing::new(
            format!("BIND · {param_label}"),
            Some(self.param_label(address)),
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
                format!("ADD FX · {}", self.rack_name(rack)),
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
        let project = self.doc.project();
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
                    format!("BIND · {}", primary.label()),
                    bind_ring.petals,
                ));
            }
        }

        petals.push(RadialPetal::action(
            'e',
            "Open Pattern",
            RadialCommand::OpenChainStage { node_id: open_id },
            Some("EDIT".into()),
            false,
        ));

        if let Some(NodeBody::Apply { op, bypassed, .. }) = stage_node.map(|n| &n.body) {
            if op.can_bypass() {
                petals.push(RadialPetal::action(
                    'w',
                    if *bypassed {
                        "Enable Stage"
                    } else {
                        "Bypass Stage"
                    },
                    RadialCommand::ToggleEntityBypass(EntityRef::Node(node_id)),
                    Some(if *bypassed { "BYP" } else { "OFF" }.into()),
                    false,
                ));
            }
        }

        petals.push(RadialPetal::action(
            'c',
            "Wrap Transform…",
            RadialCommand::WrapChainStage { site },
            Some("WRAP".into()),
            false,
        ));

        if stage_node.is_some_and(|n| matches!(n.body, NodeBody::Apply { .. })) {
            petals.push(RadialPetal::action(
                'x',
                "Unwrap Stage",
                RadialCommand::UnwrapChainStage { site, node_id },
                None,
                true,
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
        let project = self.doc.project();
        let clicked_instance = project
            .instance_at(u64::from(start_step))
            .map(|(inst, _)| inst.id);
        let block = project
            .block(placement_id, clicked_instance)
            .or_else(|| self.block(placement_id));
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
        let lane = self.lane(lane_id);
        let lane_name = lane.map_or_else(|| "Lane".to_string(), |l| l.name.clone());
        let block_label = if is_silence {
            "Silence".to_string()
        } else {
            play_item
                .map(|p| self.node_name(p.node))
                .unwrap_or_else(|| "Placement".to_string())
        };
        let bar = project.bar_map().bar_at_step(u64::from(start_step)).bar + 1;

        let mut petals = Vec::new();
        let max_inline_sculpt = if pass_fork_mode.is_some() { 1 } else { 2 };

        // Primary Sculpt capsules directly on the root ring (Node transform params if present,
        // plus Lane Transpose / Dynamics in `Sculpt Voice & Tone ▸`).
        if let Some(play) = play_item {
            if let Some(node) = self.node(play.node) {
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
            if self.voice_rack(l.rack).is_some() {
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
            if let Some(node) = self.node(play.node) {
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
            petals.push(RadialPetal::action(
                'e',
                "Open Pattern",
                RadialCommand::OpenArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                },
                Some("ENTER".into()),
                false,
            ));

            let transform_petals = vec![
                RadialPetal::action(
                    'w',
                    "Octave Up",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::TransposeUpOctave,
                    },
                    Some("+1 OCT".into()),
                    false,
                ),
                RadialPetal::action(
                    'a',
                    "Octave Down",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::TransposeDownOctave,
                    },
                    Some("-1 OCT".into()),
                    false,
                ),
                RadialPetal::action(
                    'r',
                    "Reverse",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::Reverse,
                    },
                    Some("MIRROR".into()),
                    false,
                ),
                RadialPetal::action(
                    's',
                    "Swing 18%",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::Swing,
                    },
                    Some("GROOVE".into()),
                    false,
                ),
                RadialPetal::action(
                    'c',
                    "Chance 75%",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::Chance,
                    },
                    Some("PROB".into()),
                    false,
                ),
                RadialPetal::action(
                    '2',
                    "Ratchet ×2",
                    RadialCommand::WrapPlacement {
                        placement_id,
                        wrap: PlacementQuickWrap::RatchetDouble,
                    },
                    Some("SUBDIV".into()),
                    false,
                ),
                RadialPetal::action(
                    'f',
                    "Custom Transform…",
                    RadialCommand::OpenWrapPlacementForm { placement_id },
                    Some("WRAP".into()),
                    false,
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
                petals.push(RadialPetal::action(
                    'v',
                    "Fork Pass",
                    RadialCommand::OwnSectionBlock {
                        placement_id,
                        start_step,
                    },
                    Some("Δ PASS".into()),
                    false,
                ));
            } else {
                petals.push(RadialPetal::action(
                    'v',
                    "Revert Shared",
                    RadialCommand::RevertSectionBlock { placement_id },
                    Some("§ SYNC".into()),
                    false,
                ));
            }
        }

        petals.push(RadialPetal::action(
            'g',
            "Inspect",
            RadialCommand::InspectPlacement { placement_id },
            Some("DECK".into()),
            false,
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
                    None,
                    false,
                ),
                RadialPetal::action(
                    'f',
                    "Fork Node",
                    RadialCommand::ForkPlacement { placement_id },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'w',
                    "Bounce Lane",
                    RadialCommand::BounceLane { lane_id },
                    Some("WAV".into()),
                    false,
                ),
                RadialPetal::action(
                    'z',
                    "Reset Zoom",
                    RadialCommand::ResetDeckZoom {
                        deck: DeckKind::Arrange,
                    },
                    None,
                    false,
                ),
            ];
            if self
                .placement(placement_id)
                .is_some_and(|(_, p)| !p.exceptions.is_empty())
            {
                more_actions.push(RadialPetal::action(
                    'x',
                    "Clear Exceptions",
                    RadialCommand::ClearPlacementExceptions { placement_id },
                    Some("LOCAL".into()),
                    true,
                ));
            }
            petals.push(RadialPetal::subring(
                'f',
                "Fork & Actions",
                "PLACEMENT · ACTIONS",
                more_actions,
            ));
        } else {
            petals.push(RadialPetal::action(
                'z',
                "Reset Zoom",
                RadialCommand::ResetDeckZoom {
                    deck: DeckKind::Arrange,
                },
                None,
                false,
            ));
        }

        petals.push(RadialPetal::action(
            'x',
            "Delete Placement",
            RadialCommand::DeleteEntity(EntityRef::Placement(placement_id)),
            None,
            true,
        ));

        RadialRing::new(
            format!("PLACEMENT · {block_label}"),
            Some(format!("{lane_name} · Bar {bar}")),
            petals,
        )
    }

    fn build_arrange_lane_ring(&self, lane_id: Id) -> RadialRing {
        let lane = self.lane(lane_id);
        let lane_name = lane.map_or_else(|| format!("Lane #{lane_id}"), |l| l.name.clone());
        let rack_id = lane.map(|l| l.rack);
        let rack_name = rack_id.and_then(|id| self.rack(id)).map(|r| r.name.clone());
        let muted = self.effective_lane_muted(lane_id);
        let solo = self.effective_lane_solo(lane_id);

        let mut petals = Vec::new();
        let mut voice_sends = Vec::new();
        let mut p_idx = 0usize;

        if let Some(rid) = rack_id.filter(|&id| self.rack(id).is_some()) {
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
            if let Some(r) = self.rack(rid) {
                for send in &r.out.sends {
                    let dst = self.rack_name(RackRef::Rack(send.target));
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

        petals.push(RadialPetal::action(
            'c',
            "New Pattern Here",
            RadialCommand::CreateAndPlacePatternOnLane { lane_id },
            Some("NEW".into()),
            false,
        ));
        petals.push(RadialPetal::action(
            'd',
            "Place Existing…",
            RadialCommand::PlaceExistingOnLane { lane_id },
            Some("PICK".into()),
            false,
        ));
        petals.push(RadialPetal::action(
            'w',
            "Toggle Mute",
            RadialCommand::ToggleEntityMute(EntityRef::Lane(lane_id)),
            Some(if muted { "MUTED" } else { "OFF" }.into()),
            false,
        ));
        petals.push(RadialPetal::action(
            's',
            "Toggle Solo",
            RadialCommand::ToggleEntitySolo(EntityRef::Lane(lane_id)),
            Some(if solo { "SOLO" } else { "OFF" }.into()),
            false,
        ));
        if let Some(rid) = rack_id {
            petals.push(RadialPetal::action(
                'e',
                "Sound Rack",
                RadialCommand::OpenRack {
                    rack: RackRef::Rack(rid),
                },
                rack_name.clone(),
                false,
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
            RadialPetal::action(
                'a',
                "Audition",
                RadialCommand::AuditionLane { lane_id },
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Bounce Lane",
                RadialCommand::BounceLane { lane_id },
                Some("WAV".into()),
                false,
            ),
            RadialPetal::action(
                'r',
                "Rename Lane",
                RadialCommand::RenameEntity(EntityRef::Lane(lane_id)),
                None,
                false,
            ),
            RadialPetal::action(
                'f',
                "Fold Shared Lanes",
                RadialCommand::ToggleFoldSharedLanes,
                None,
                false,
            ),
            RadialPetal::action(
                'z',
                "Reset Zoom",
                RadialCommand::ResetDeckZoom {
                    deck: DeckKind::Arrange,
                },
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Delete Lane",
                RadialCommand::DeleteEntity(EntityRef::Lane(lane_id)),
                None,
                true,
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
        let project = self.doc.project();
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
            RadialPetal::action(
                'w',
                "Conductor Orbit",
                RadialCommand::OpenSectionDetail { instance_id },
                Some("STAGE".into()),
                false,
            ),
            RadialPetal::subring('s', "Song Conductor", "SONG · CONDUCTOR", song_conductor),
            RadialPetal::action(
                'r',
                "Edit Section",
                RadialCommand::EditSection { section_id },
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "Duplicate Section",
                RadialCommand::DuplicateSection { instance_id },
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Delete Section",
                RadialCommand::DeleteEntity(EntityRef::Section(section_id)),
                None,
                true,
            ),
        ]);

        RadialRing::new(format!("SECTION · {sec_name}"), subtitle, petals)
    }

    fn build_pattern_ring(&self, node_id: Id, step: usize) -> RadialRing {
        let node = self.node(node_id);
        let name = node.map_or_else(|| "Pattern".to_string(), Node::display_name);
        let subtitle = Some(format!("Step {}", step + 1));
        let node_ty = self.doc.project().node_type(node_id).ok();
        let is_literal = node.is_some_and(|n| {
            matches!(
                n.body,
                NodeBody::Notes { .. } | NodeBody::Rhythm { .. } | NodeBody::Values { .. }
            )
        });
        let is_editable_notes = node_ty == Some(NodeType::Notes)
            && (matches!(self.scope, EditScope::Placement(_))
                || node.is_some_and(|n| {
                    matches!(n.body, NodeBody::Notes { .. } | NodeBody::Variation { .. })
                }));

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
            transform_petals.push(RadialPetal::action(
                'e',
                "Octave Up",
                RadialCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Transpose(12),
                },
                Some("+1 OCT".into()),
                false,
            ));
            transform_petals.push(RadialPetal::action(
                's',
                "Octave Down",
                RadialCommand::PatternTransform {
                    node_id,
                    op: PatternQuickTransform::Transpose(-12),
                },
                Some("-1 OCT".into()),
                false,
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
                    None,
                    false,
                ),
                RadialPetal::action(
                    'f',
                    "Invert",
                    RadialCommand::PatternTransform {
                        node_id,
                        op: PatternQuickTransform::Invert,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'd',
                    "Double Length",
                    RadialCommand::PatternTransform {
                        node_id,
                        op: PatternQuickTransform::DoubleLength,
                    },
                    Some("×2".into()),
                    false,
                ),
                RadialPetal::action(
                    'v',
                    "Halve Length",
                    RadialCommand::PatternTransform {
                        node_id,
                        op: PatternQuickTransform::HalveLength,
                    },
                    Some("÷2".into()),
                    false,
                ),
            ]);
        }
        if !is_editable_notes {
            transform_petals.push(RadialPetal::action(
                'w',
                "Add Transform…",
                RadialCommand::DerivePattern { node_id },
                Some("DERIVE".into()),
                false,
            ));
        }

        if is_editable_notes {
            use crate::phrase_bloom::PhraseVoicingOp;
            use cadence_core::material::NodeValue;
            use cadence_core::music::NeoRiemannianOp;

            let has_step_note = matches!(
                self.value_of(Some(node_id), self.scope, step),
                Ok(NodeValue::Notes(ref evs)) if !evs.is_empty()
            );

            let voicing_petals = vec![
                RadialPetal::action(
                    '1',
                    "Single Note",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Single,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    '3',
                    "Triad (1-3-5)",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Triad,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    '4',
                    "7th Chord",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Seventh,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    '5',
                    "9th Chord",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::Ninth,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'e',
                    "Invert Voicing ↑",
                    RadialCommand::PatternVoicing {
                        op: PhraseVoicingOp::InvertUp,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    's',
                    "Stack Voice (+1)",
                    RadialCommand::PatternStackVoice,
                    None,
                    false,
                ),
                RadialPetal::action(
                    'w',
                    "Parallel (P)",
                    RadialCommand::PatternTonnetz {
                        op: NeoRiemannianOp::Parallel,
                    },
                    Some("C↔Cm".into()),
                    false,
                ),
                RadialPetal::action(
                    'v',
                    "Relative (R)",
                    RadialCommand::PatternTonnetz {
                        op: NeoRiemannianOp::Relative,
                    },
                    Some("C↔Am".into()),
                    false,
                ),
            ];
            let quantize_petals = vec![
                RadialPetal::action(
                    'q',
                    "Quantize Both",
                    RadialCommand::QuantizePatternNotes {
                        node_id,
                        step,
                        mode: QuantizeMode::Both,
                    },
                    Some("START+GATE".into()),
                    false,
                ),
                RadialPetal::action(
                    's',
                    "Snap Start",
                    RadialCommand::QuantizePatternNotes {
                        node_id,
                        step,
                        mode: QuantizeMode::Start,
                    },
                    Some("OFFSET 0".into()),
                    false,
                ),
                RadialPetal::action(
                    'g',
                    "Snap Gate",
                    RadialCommand::QuantizePatternNotes {
                        node_id,
                        step,
                        mode: QuantizeMode::Gate,
                    },
                    Some("GRID".into()),
                    false,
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
                    None,
                    false,
                ),
                RadialPetal::action(
                    'w',
                    "Condition Prev",
                    RadialCommand::PatternNoteTweak {
                        step,
                        tweak: PatternNoteTweak::CycleConditionPrev,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'r',
                    "Retrigger +1",
                    RadialCommand::PatternNoteTweak {
                        step,
                        tweak: PatternNoteTweak::RetriggerUp,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'e',
                    "Offset +0.05s",
                    RadialCommand::PatternNoteTweak {
                        step,
                        tweak: PatternNoteTweak::OffsetFineUp,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'f',
                    "Tie Merge Next",
                    RadialCommand::PatternTieMerge,
                    Some("SPAN".into()),
                    false,
                ),
                RadialPetal::action(
                    '2',
                    "Split ÷2",
                    RadialCommand::PatternTupletSplit { divisor: 2 },
                    None,
                    false,
                ),
                RadialPetal::action(
                    '3',
                    "Split ÷3 ╰3╯",
                    RadialCommand::PatternTupletSplit { divisor: 3 },
                    None,
                    false,
                ),
            ];
            let mut tools_sub = vec![
                RadialPetal::subring(
                    'q',
                    "+ Branch Child",
                    format!("BRANCH · {name}"),
                    self.branch_pattern_petals(None, node_id),
                ),
                RadialPetal::action(
                    'f',
                    "Fork Pattern",
                    RadialCommand::ForkNode { node_id },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'g',
                    "Ghost Notes",
                    RadialCommand::TogglePatternGhosts,
                    Some(
                        if self.view_state.pattern_compose.ghosts_visible {
                            "ON"
                        } else {
                            "OFF"
                        }
                        .into(),
                    ),
                    false,
                ),
                RadialPetal::action(
                    'a',
                    "Audition",
                    RadialCommand::AuditionNode { node_id },
                    None,
                    false,
                ),
                RadialPetal::action(
                    'e',
                    "Edit Def…",
                    RadialCommand::EditNodeDefinition { node_id },
                    Some("FORM".into()),
                    false,
                ),
            ];
            if matches!(self.scope, EditScope::Definition)
                && (is_literal
                    || node.is_some_and(|n| matches!(n.body, NodeBody::Variation { .. })))
            {
                if let Ok(cadence_core::material::NodeValue::Notes(ref evs)) =
                    self.value_of(Some(node_id), self.scope, step)
                {
                    let (root_midi, scale) = self.editing_key();
                    let voices = crate::editing::step_voices_sorted_in_key(root_midi, scale, evs);
                    if let Some(v) = voices.get(self.note_voice).or_else(|| voices.first()) {
                        let prefers_flats =
                            cadence_core::music::key_prefers_flats(root_midi, scale);
                        let row_name = cadence_core::music::note_name_in_key(v.midi, prefers_flats);
                        tools_sub.push(RadialPetal::action(
                            'd',
                            format!("Clear {row_name} Row"),
                            RadialCommand::ClearPatternPitchRow {
                                node_id,
                                midi: v.midi,
                            },
                            Some("ROW".into()),
                            true,
                        ));
                    }
                }
                tools_sub.push(RadialPetal::action(
                    'c',
                    "Clear Pattern",
                    RadialCommand::ClearPattern { node_id },
                    Some("EMPTY".into()),
                    true,
                ));
            }
            if matches!(self.scope, EditScope::Definition) {
                tools_sub.push(RadialPetal::action(
                    'x',
                    "Delete Pattern",
                    RadialCommand::DeleteEntity(EntityRef::Node(node_id)),
                    None,
                    true,
                ));
            }
            transform_petals.push(RadialPetal::action(
                'q',
                "Quantize Grid",
                RadialCommand::QuantizePatternNotes {
                    node_id,
                    step,
                    mode: QuantizeMode::Both,
                },
                Some("SNAP".into()),
                false,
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
                    RadialPetal::action(
                        'e',
                        "Phrase Bloom",
                        RadialCommand::TogglePhraseBloom,
                        Some(
                            if self.is_compose_halo_active() {
                                "ON"
                            } else {
                                "OFF"
                            }
                            .into(),
                        ),
                        false,
                    ),
                    RadialPetal::subring('s', "Note Expression", "EXPRESSION", note_expr_petals),
                    RadialPetal::subring('c', "Chord & Triad", "CHORD VOICING", voicing_petals),
                    RadialPetal::subring('t', "Transform", "TRANSFORM", transform_petals),
                    RadialPetal::action(
                        'x',
                        "Delete Note",
                        RadialCommand::DeletePatternNote { step },
                        None,
                        true,
                    ),
                ];
                return RadialRing::new(format!("NOTE · {name}"), subtitle, note_petals);
            }

            petals.push(RadialPetal::action(
                'a',
                "Insert Note",
                RadialCommand::InsertPatternNote { step },
                Some("NOTE".into()),
                false,
            ));
            petals.push(RadialPetal::action(
                'e',
                "Phrase Bloom",
                RadialCommand::TogglePhraseBloom,
                Some(
                    if self.is_compose_halo_active() {
                        "ON"
                    } else {
                        "OFF"
                    }
                    .into(),
                ),
                false,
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
            petals.push(RadialPetal::action(
                'g',
                "Ghost Notes",
                RadialCommand::TogglePatternGhosts,
                Some(
                    if self.view_state.pattern_compose.ghosts_visible {
                        "ON"
                    } else {
                        "OFF"
                    }
                    .into(),
                ),
                false,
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
                None,
                false,
            ));

            return RadialRing::new(format!("NOTES · {name}"), subtitle, petals);
        }

        if node_ty == Some(NodeType::Rhythm) {
            if let Some(NodeBody::Rhythm { steps }) = node.map(|n| &n.body) {
                let hit = !steps.is_empty() && steps[step % steps.len()];
                petals.push(RadialPetal::action(
                    'a',
                    "Toggle Hit",
                    RadialCommand::ToggleRhythmStep { node_id, step },
                    Some(if hit { "ON" } else { "OFF" }.into()),
                    false,
                ));
                petals.push(RadialPetal::action(
                    'd',
                    "Clear Step",
                    RadialCommand::ClearRhythmStep { node_id, step },
                    None,
                    false,
                ));
            }
            petals.push(RadialPetal::action(
                'e',
                "Euclidean…",
                RadialCommand::NewEuclideanNode,
                Some("GEN".into()),
                false,
            ));
        } else if matches!(node_ty, Some(NodeType::Values(_))) {
            if let Some(NodeBody::Values { unit, mode, .. }) = node.map(|n| &n.body) {
                if *unit == ValueUnit::Normalized {
                    petals.push(RadialPetal::action(
                        '1',
                        "Hold Steps",
                        RadialCommand::SetNodeValueMode {
                            node_id,
                            mode: ValueMode::Hold,
                        },
                        (*mode == ValueMode::Hold).then(|| "ACTIVE".into()),
                        false,
                    ));
                    petals.push(RadialPetal::action(
                        '2',
                        "Linear Ramp",
                        RadialCommand::SetNodeValueMode {
                            node_id,
                            mode: ValueMode::Ramp,
                        },
                        (*mode == ValueMode::Ramp).then(|| "ACTIVE".into()),
                        false,
                    ));
                }
            }
            petals.push(RadialPetal::action(
                'a',
                "Assign to Param…",
                RadialCommand::AssignValueToParam { node_id },
                Some("MOD".into()),
                false,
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
        petals.push(RadialPetal::action(
            'r',
            "Edit Def…",
            RadialCommand::EditNodeDefinition { node_id },
            Some("FORM".into()),
            false,
        ));
        let mut node_tools = vec![
            RadialPetal::action(
                'f',
                "Fork Pattern",
                RadialCommand::ForkNode { node_id },
                None,
                false,
            ),
            RadialPetal::action(
                'g',
                "Inspect Pattern",
                RadialCommand::InspectNode { node_id },
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Edit Def…",
                RadialCommand::EditNodeDefinition { node_id },
                Some("FORM".into()),
                false,
            ),
            RadialPetal::action(
                'z',
                "Reset Zoom",
                RadialCommand::ResetDeckZoom {
                    deck: DeckKind::Pattern,
                },
                None,
                false,
            ),
        ];
        if !is_literal {
            node_tools.push(RadialPetal::action(
                'e',
                "Freeze to Literal",
                RadialCommand::FreezeNode { node_id },
                Some("BAKE".into()),
                false,
            ));
        } else {
            node_tools.push(RadialPetal::action(
                'c',
                "Clear Pattern",
                RadialCommand::ClearPattern { node_id },
                Some("EMPTY".into()),
                true,
            ));
        }
        node_tools.push(RadialPetal::action(
            'x',
            "Delete Pattern",
            RadialCommand::DeleteEntity(EntityRef::Node(node_id)),
            None,
            true,
        ));
        if node_ty == Some(NodeType::Notes) {
            petals.push(RadialPetal::action(
                'a',
                "Audition",
                RadialCommand::AuditionNode { node_id },
                None,
                false,
            ));
        }
        petals.push(RadialPetal::subring(
            'f',
            "Pattern Tools",
            "TOOLS",
            node_tools,
        ));
        if matches!(node.map(|n| &n.body), Some(NodeBody::Values { .. })) {
            petals.push(RadialPetal::action(
                'x',
                "Delete Point",
                RadialCommand::DeleteValuePoint { node_id, step },
                None,
                true,
            ));
        }

        RadialRing::new(format!("PATTERN · {name}"), subtitle, petals)
    }

    fn build_material_node_ring(&self, node_id: Id) -> RadialRing {
        let node = self.node(node_id);
        let name = node.map_or_else(|| "Material".to_string(), Node::display_name);
        let subtitle = node.map(|n| n.body.summary());
        let node_ty = self.doc.project().node_type(node_id).ok();
        let mut petals = Vec::new();

        petals.push(RadialPetal::action(
            'e',
            "Open Pattern",
            RadialCommand::OpenMaterialInPattern { node_id },
            Some("EDIT".into()),
            false,
        ));
        if node_ty == Some(NodeType::Notes) {
            petals.push(RadialPetal::action(
                'a',
                "Audition",
                RadialCommand::AuditionNode { node_id },
                None,
                false,
            ));
            if self.selected_lane.is_some() || !self.doc.project().lanes.is_empty() {
                petals.push(RadialPetal::action(
                    'd',
                    "Place Lane",
                    RadialCommand::PlaceMaterialOnSelectedLane { node_id },
                    Some("ARRANGE".into()),
                    false,
                ));
                petals.push(RadialPetal::action(
                    's',
                    "Add to Launch",
                    RadialCommand::AddMaterialToLaunch { node_id },
                    Some("SLOT".into()),
                    false,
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
            RadialCommand::RenameEntity(EntityRef::Node(node_id)),
            None,
            false,
        ));
        petals.push(RadialPetal::action(
            'x',
            "Delete Material",
            RadialCommand::DeleteEntity(EntityRef::Node(node_id)),
            None,
            true,
        ));

        RadialRing::new(format!("MATERIAL · {name}"), subtitle, petals)
    }

    fn build_new_material_ring(&self, tile: Option<TileId>) -> RadialRing {
        let petals = vec![
            RadialPetal::action(
                'q',
                "New Notes",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Notes,
                },
                Some("PIANO ROLL".into()),
                false,
            ),
            RadialPetal::action(
                'w',
                "New Rhythm",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Rhythm,
                },
                Some("STEPS".into()),
                false,
            ),
            RadialPetal::action(
                'e',
                "New Values",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Values,
                },
                Some("CURVE".into()),
                false,
            ),
            RadialPetal::action(
                'a',
                "Generator…",
                RadialCommand::OpenCreateChooser,
                Some("ALGEBRA".into()),
                false,
            ),
        ];
        RadialRing::new(
            "NEW MATERIAL",
            Some("Standalone root material".into()),
            petals,
        )
    }

    fn build_rack_module_ring(&self, rack_id: Id, zone_id: u16, module_id: u16) -> RadialRing {
        let rack = self.rack(rack_id);
        let patch = rack.and_then(|r| r.voice.as_ref());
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
                let disabled = self.param_is_disabled_in_ui(addr);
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
            RadialPetal::action(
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
                false,
            ),
            RadialPetal::action(
                'r',
                "Rename Module",
                RadialCommand::RenameEntity(EntityRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                }),
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Preset Browser",
                RadialCommand::OpenPresetBrowser { rack_id },
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Sample Browser",
                RadialCommand::BrowseSamples,
                Some("WAV".into()),
                false,
            ),
            RadialPetal::action(
                'v',
                "Open Sample Deck",
                RadialCommand::RackOpenWaveform { rack_id },
                Some("WAVE".into()),
                false,
            ),
            RadialPetal::action('d', "Mod Links", RadialCommand::ShowModLinks, None, false),
            RadialPetal::action(
                'g',
                "Route Output",
                RadialCommand::RouteRack { rack_id },
                None,
                false,
            ),
            RadialPetal::action(
                'a',
                "Audition",
                RadialCommand::AuditionRack { rack_id },
                None,
                false,
            ),
        ];
        petals.push(RadialPetal::subring(
            'f',
            "Patch & Routing",
            format!("RACK · {rack_name}"),
            patch_actions,
        ));

        if tag != Some(ModuleKindTag::Out) {
            let is_bypassed = module.is_some_and(|m| m.bypassed);
            petals.push(RadialPetal::action(
                'w',
                if is_bypassed {
                    "Enable Module"
                } else {
                    "Bypass Module"
                },
                RadialCommand::ToggleEntityBypass(EntityRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                }),
                Some(if is_bypassed { "BYP" } else { "ON" }.into()),
                false,
            ));
            petals.push(RadialPetal::action(
                'x',
                "Delete Module",
                RadialCommand::DeleteEntity(EntityRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                }),
                None,
                true,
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
            .voice_patch(rack_id)
            .and_then(|p| p.zone(zone_id))
            .map(|z| self.patchbay_cable_summary(z, cable_id))
            .unwrap_or_else(|| format!("Cable #{cable_id}"));

        let petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Cable Amount",
                addr,
                Some("Cable Amount".into()),
                false,
            ),
            RadialPetal::action(
                't',
                "MIDI Learn",
                RadialCommand::MidiLearnParam { address: addr },
                Some("CC".into()),
                false,
            ),
            RadialPetal::action(
                'x',
                "Cut Cable",
                RadialCommand::DeleteEntity(EntityRef::Cable {
                    rack: rack_id,
                    zone: zone_id,
                    cable: cable_id,
                }),
                None,
                true,
            ),
        ];

        RadialRing::new("PATCH CABLE", Some(detail), petals)
    }

    fn build_rack_zone_ring(&self, rack_id: Id, zone_id: u16) -> RadialRing {
        let rack = self.rack(rack_id);
        let patch = rack.and_then(|r| r.voice.as_ref());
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
                'e',
                "Preset Browser",
                RadialCommand::OpenPresetBrowser { rack_id },
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Sample Browser",
                RadialCommand::BrowseSamples,
                Some("WAV".into()),
                false,
            ),
            RadialPetal::action(
                'v',
                "Open Sample Deck",
                RadialCommand::RackOpenWaveform { rack_id },
                Some("WAVE".into()),
                false,
            ),
            RadialPetal::action('d', "Mod Links", RadialCommand::ShowModLinks, None, false),
            RadialPetal::action(
                'g',
                "Route Output",
                RadialCommand::RouteRack { rack_id },
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Delete Rack",
                RadialCommand::DeleteEntity(EntityRef::Rack(RackRef::Rack(rack_id))),
                None,
                true,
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
            RadialPetal::action(
                'w',
                if zone_muted {
                    "Unmute Zone"
                } else {
                    "Mute Zone"
                },
                RadialCommand::ToggleEntityMute(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                }),
                Some(if zone_muted { "MUTED" } else { "M" }.into()),
                false,
            ),
            RadialPetal::action(
                's',
                if zone_solo {
                    "Unsolo Zone"
                } else {
                    "Solo Zone"
                },
                RadialCommand::ToggleEntitySolo(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                }),
                Some(if zone_solo { "SOLO" } else { "S" }.into()),
                false,
            ),
            RadialPetal::subring('t', "Rack Tone", format!("TONE · {rack_name}"), rack_tone),
            RadialPetal::action(
                'a',
                "Add Zone",
                RadialCommand::RackAddZone { rack_id },
                None,
                false,
            ),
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
                RadialCommand::DeleteEntity(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                }),
                None,
                true,
            ));
        }

        RadialRing::new(format!("ZONE · {zone_name}"), Some(rack_name), petals)
    }

    fn build_effect_ring(&self, rack: RackRef, device_id: Id) -> RadialRing {
        let dev = self.effect(device_id).map(|(_, d)| d);
        let dev_name = dev.map_or_else(|| format!("FX #{device_id}"), |d| d.name.clone());
        let bypassed = dev.is_some_and(|d| d.bypassed);
        let is_filter = dev.is_some_and(|d| matches!(d.kind, EffectKind::Filter(_)));
        let rack_name = self.rack_name(rack).to_string();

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

        petals.push(RadialPetal::action(
            'w',
            "Toggle Bypass",
            RadialCommand::ToggleEntityBypass(EntityRef::Effect(device_id)),
            Some(if bypassed { "BYP" } else { "OFF" }.into()),
            false,
        ));
        if is_filter {
            petals.push(RadialPetal::action(
                'g',
                "Groove Browser",
                RadialCommand::OpenGrooveBrowser { device_id },
                Some("GROOVE".into()),
                false,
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
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "Move Effect Down",
                RadialCommand::MoveEffect {
                    device_id,
                    delta: 1,
                },
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Move to Rack…",
                RadialCommand::MoveEffectRack { device_id },
                Some("RACK".into()),
                false,
            ),
            RadialPetal::action('e', "Mod Links", RadialCommand::ShowModLinks, None, false),
        ];
        if is_filter {
            chain_petals.push(RadialPetal::action(
                'f',
                "Fork Groove Pattern",
                RadialCommand::ForkGroove { device_id },
                None,
                false,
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
            RadialCommand::DeleteEntity(EntityRef::Effect(device_id)),
            None,
            true,
        ));

        RadialRing::new(format!("EFFECT · {dev_name}"), Some(rack_name), petals)
    }

    fn build_add_rack_modulator_ring(&self, rack: RackRef) -> RadialRing {
        RadialRing::new(
            format!("ADD MODULATOR · {}", self.rack_name(rack)),
            Some("Control-rate modulation on this Rack".into()),
            add_rack_modulator_petals(rack),
        )
    }

    fn available_rack_mod_link_petals(&self, rack: RackRef, modulator: u16) -> Vec<RadialPetal> {
        use cadence_core::mixer::{OutParam, RackModTarget};
        let Some(rack_obj) = self.rack_ref(rack) else {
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
            petals.push(RadialPetal::action(
                tag,
                label,
                RadialCommand::AddRackModLink {
                    rack,
                    from_mod: modulator,
                    target,
                },
                Some(badge),
                false,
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
            let dst = self.rack_name(RackRef::Rack(send.target));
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
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone());
        let petals = self.available_rack_mod_link_petals(rack, modulator);
        RadialRing::new(
            format!("BIND TARGET · {mname}"),
            Some(self.rack_name(rack).to_string()),
            petals,
        )
    }

    fn build_rack_modulator_ring(&self, rack: RackRef, modulator: u16) -> RadialRing {
        let Some(rack_obj) = self.rack_ref(rack) else {
            return RadialRing::new("MODULATOR", None, Vec::new());
        };
        let Some(m) = rack_obj.modulator(modulator) else {
            return RadialRing::new("MODULATOR", None, Vec::new());
        };
        let rack_name = self.rack_name(rack).to_string();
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
        petals.push(RadialPetal::action(
            'w',
            if m.bypassed { "Enable" } else { "Bypass" },
            RadialCommand::ToggleEntityBypass(EntityRef::RackMod { rack, modulator }),
            Some(if m.bypassed { "BYP" } else { "ON" }.into()),
            false,
        ));
        let trig_label = m
            .trigger_lane
            .and_then(|lid| self.lane(lid).map(|l| l.name.clone()))
            .unwrap_or_else(|| "Any".into());
        petals.push(RadialPetal::action(
            't',
            "Trigger Lane",
            RadialCommand::CycleRackModulatorTriggerLane { rack, modulator },
            Some(trig_label),
            false,
        ));
        petals.push(RadialPetal::action(
            'x',
            "Delete Modulator",
            RadialCommand::DeleteEntity(EntityRef::RackMod { rack, modulator }),
            None,
            true,
        ));
        RadialRing::new(
            format!("{} · {}", m.kind.label(), m.name),
            Some(rack_name),
            petals,
        )
    }

    fn build_mixer_rack_ring(&self, rack: RackRef) -> RadialRing {
        let rack_name = self.rack_name(rack).to_string();
        let muted = self.doc.flags().rack_muted(rack);
        let solo = self.doc.flags().rack_solo(rack);
        let is_master = rack == RackRef::Master;
        let can_send = matches!(
            rack,
            RackRef::Rack(id)
                if self.rack(id).is_some_and(|r| r.role.can_send())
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
            if let Some(r) = self.rack(id) {
                for (i, send) in r.out.sends.iter().enumerate() {
                    let dst_name = self.rack_name(RackRef::Rack(send.target));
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

        petals.push(RadialPetal::action(
            'w',
            "Toggle Mute",
            RadialCommand::ToggleEntityMute(EntityRef::Rack(rack)),
            Some(if muted { "MUTED" } else { "OFF" }.into()),
            false,
        ));
        if !is_master {
            petals.push(RadialPetal::action(
                's',
                "Toggle Solo",
                RadialCommand::ToggleEntitySolo(EntityRef::Rack(rack)),
                Some(if solo { "SOLO" } else { "OFF" }.into()),
                false,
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
                None,
                false,
            ));
        }
        if let RackRef::Rack(id) = rack {
            bus_petals.push(RadialPetal::action(
                'r',
                "Route Output",
                RadialCommand::RouteRack { rack_id: id },
                None,
                false,
            ));
        }
        bus_petals.push(RadialPetal::action(
            'a',
            "Add Bus / Return",
            RadialCommand::AddBusRack,
            None,
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'd',
            "Add Sidechain Duck",
            RadialCommand::AddDuck { target: rack },
            None,
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'e',
            "Open Sound Rack",
            RadialCommand::OpenRack { rack },
            Some("RACK".into()),
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'g',
            "Mod Links",
            RadialCommand::ShowModLinks,
            None,
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'c',
            "Clear Clips",
            RadialCommand::ClearRackMeters { rack },
            None,
            false,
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
                RadialCommand::DeleteEntity(EntityRef::Rack(RackRef::Rack(id))),
                None,
                true,
            ));
        }

        let role = match rack {
            RackRef::Master => "Master Rack",
            RackRef::Rack(id) => match self.rack(id).map(|r| r.role) {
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
            .rack(rack_id)
            .map_or_else(|| "Sampler".to_string(), |r| r.name.clone());
        let total_frames = self.module_sample_frames(rack_id, zone_id, module_id);
        let empty = total_frames == 0;
        let subtitle = match slice_index {
            Some(idx) => Some(format!("{rack_name} · Slice #{}", idx + 1)),
            None if empty => Some(format!("{rack_name} · No sample loaded")),
            None => Some(rack_name),
        };

        let mut petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Start Frame",
                ParamRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                    param: ModuleParam::SampleStart,
                },
                Some("Start".into()),
                empty,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "End Frame",
                ParamRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                    param: ModuleParam::SampleEnd,
                },
                Some("End".into()),
                empty,
            ),
            RadialPetal::action(
                'w',
                "Sample Browser",
                RadialCommand::SampleBrowseAssign,
                Some("WAV".into()),
                false,
            ),
        ];

        if !empty {
            let edit_wav_petals = vec![
                RadialPetal::action(
                    '1',
                    "Normalize (-0.5 dBFS)",
                    RadialCommand::SampleProcess {
                        rack_id,
                        zone_id,
                        module_id,
                        op: SampleEditOp::Normalize { target_dbfs: -0.5 },
                    },
                    Some("WAV".into()),
                    false,
                ),
                RadialPetal::action(
                    '2',
                    "Trim to Crop Range",
                    RadialCommand::SampleProcess {
                        rack_id,
                        zone_id,
                        module_id,
                        op: SampleEditOp::Trim,
                    },
                    Some("WAV".into()),
                    false,
                ),
                RadialPetal::action(
                    '3',
                    "Reverse Sample",
                    RadialCommand::SampleProcess {
                        rack_id,
                        zone_id,
                        module_id,
                        op: SampleEditOp::Reverse,
                    },
                    Some("WAV".into()),
                    false,
                ),
                RadialPetal::action(
                    '4',
                    "Fade In",
                    RadialCommand::SampleProcess {
                        rack_id,
                        zone_id,
                        module_id,
                        op: SampleEditOp::FadeIn { duration_ms: None },
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    '5',
                    "Fade Out",
                    RadialCommand::SampleProcess {
                        rack_id,
                        zone_id,
                        module_id,
                        op: SampleEditOp::FadeOut { duration_ms: None },
                    },
                    None,
                    false,
                ),
            ];

            let mut kit_petals = Vec::new();
            if let Some(slice_idx) = slice_index {
                kit_petals.push(RadialPetal::action(
                    'r',
                    "Rename Slice",
                    RadialCommand::SampleRenameSlice {
                        rack_id,
                        zone_id,
                        module_id,
                        slice_index: slice_idx,
                    },
                    None,
                    false,
                ));
            }
            kit_petals.extend([
                RadialPetal::action(
                    'e',
                    "Build Pad Kit",
                    RadialCommand::SampleBuildPadKit {
                        rack_id,
                        zone_id,
                        module_id,
                    },
                    Some("KIT".into()),
                    false,
                ),
                RadialPetal::action(
                    'w',
                    "Write RIFF Metadata",
                    RadialCommand::SampleWriteRiff {
                        rack_id,
                        zone_id,
                        module_id,
                    },
                    Some("RIFF".into()),
                    false,
                ),
                RadialPetal::action(
                    'x',
                    "Clear All Slices",
                    RadialCommand::SampleClearSlices {
                        rack_id,
                        zone_id,
                        module_id,
                    },
                    None,
                    true,
                ),
                RadialPetal::action(
                    'z',
                    "Reset Zoom",
                    RadialCommand::ResetDeckZoom {
                        deck: DeckKind::Sample,
                    },
                    None,
                    false,
                ),
            ]);

            petals.extend([
                RadialPetal::action(
                    'a',
                    "Audition Sample",
                    RadialCommand::SampleAudition {
                        rack_id,
                        zone_id,
                        module_id,
                    },
                    None,
                    false,
                ),
                RadialPetal::action(
                    't',
                    "Detect Hits",
                    RadialCommand::SampleDetectTransients {
                        rack_id,
                        zone_id,
                        module_id,
                    },
                    Some("AUTO".into()),
                    false,
                ),
                RadialPetal::action(
                    'g',
                    "Equal Grid Slice",
                    RadialCommand::SampleEqualGridSlice {
                        rack_id,
                        zone_id,
                        module_id,
                    },
                    Some(format!("{}×", self.sample_ui.grid_divisions)),
                    false,
                ),
                RadialPetal::subring('e', "Process WAV", "SAMPLE · PROCESS WAV", edit_wav_petals),
                RadialPetal::subring('f', "Kit & RIFF", "SAMPLE · KIT & RIFF", kit_petals),
            ]);
        }

        RadialRing::new("SAMPLE / SLICE", subtitle, petals)
    }

    fn build_bank_ring(&self, lane_idx: usize, slot_idx: Option<usize>) -> RadialRing {
        let project_lanes = &self.doc.project().lanes;
        let lane = project_lanes.get(lane_idx).or_else(|| project_lanes.last());
        let lane_name = lane.map_or_else(|| "Bank".to_string(), |l| l.name.clone());
        let muted = lane.is_some_and(|l| self.effective_lane_muted(l.id));
        let solo = lane.is_some_and(|l| self.effective_lane_solo(l.id));
        let subtitle = match slot_idx {
            Some(s) => Some(format!("Slot {}", s + 1)),
            None => Some("Launchpad".into()),
        };

        let mut petals = vec![RadialPetal::action(
            'e',
            "Open Pattern",
            RadialCommand::BankOpenPattern { lane_idx, slot_idx },
            None,
            false,
        )];
        if let Some(lane) = lane {
            petals.push(RadialPetal::action(
                'w',
                "Lane Mute",
                RadialCommand::ToggleEntityMute(EntityRef::Lane(lane.id)),
                Some(if muted { "MUTED" } else { "OFF" }.into()),
                false,
            ));
            petals.push(RadialPetal::action(
                's',
                "Lane Solo",
                RadialCommand::ToggleEntitySolo(EntityRef::Lane(lane.id)),
                Some(if solo { "SOLO" } else { "OFF" }.into()),
                false,
            ));
        }
        petals.push(RadialPetal::action(
            'a',
            "Audition",
            RadialCommand::BankAudition { lane_idx, slot_idx },
            None,
            false,
        ));

        RadialRing::new(format!("BANK · {lane_name}"), subtitle, petals)
    }

    fn build_graph_ring(&self, is_composition: bool, col: usize, row: usize) -> RadialRing {
        let mut toggle_petal: Option<RadialPetal> = None;
        let (title, subtitle) = if is_composition {
            let target = self
                .composition_columns()
                .get(col)
                .and_then(|c| c.get(row))
                .copied();
            match target {
                Some(CompositionTarget::Node(id)) => {
                    let name = self
                        .node(id)
                        .map_or_else(|| format!("Node {id}"), Node::display_name);
                    let kind = self.node(id).map_or("Material", |n| n.body.label());
                    if let Some(NodeBody::Apply { op, bypassed, .. }) =
                        self.node(id).map(|n| &n.body)
                    {
                        if op.can_bypass() {
                            toggle_petal = Some(RadialPetal::action(
                                'w',
                                if *bypassed { "Enable" } else { "Toggle Bypass" },
                                RadialCommand::ToggleEntityBypass(EntityRef::Node(id)),
                                Some(if *bypassed { "BYP" } else { "ON" }.into()),
                                false,
                            ));
                        }
                    }
                    (format!("NODE · {name}"), Some(kind.to_string()))
                }
                Some(CompositionTarget::Lane(id)) => {
                    let name = self
                        .lane(id)
                        .map_or_else(|| format!("Lane {id}"), |l| l.name.clone());
                    let muted = self.effective_lane_muted(id);
                    toggle_petal = Some(RadialPetal::action(
                        'w',
                        "Toggle Mute",
                        RadialCommand::ToggleEntityMute(EntityRef::Lane(id)),
                        Some(if muted { "MUTED" } else { "OFF" }.into()),
                        false,
                    ));
                    (format!("LANE · {name}"), Some("Composition Lane".into()))
                }
                Some(CompositionTarget::Rack(id)) => {
                    let name = self
                        .rack(id)
                        .map_or_else(|| format!("Rack {id}"), |r| r.name.clone());
                    let rack = RackRef::Rack(id);
                    let muted = self.doc.flags().rack_muted(rack);
                    toggle_petal = Some(RadialPetal::action(
                        'w',
                        "Toggle Mute",
                        RadialCommand::ToggleEntityMute(EntityRef::Rack(rack)),
                        Some(if muted { "MUTED" } else { "OFF" }.into()),
                        false,
                    ));
                    (format!("RACK · {name}"), Some("Voice Rack".into()))
                }
                None => ("COMPOSITION NODE".into(), Some("Composition Graph".into())),
            }
        } else {
            let target = self
                .graph_target_columns()
                .get(col)
                .and_then(|c| c.get(row))
                .copied();
            match target {
                Some(t) => {
                    let name = self.graph_target_label(t);
                    match t {
                        GraphTarget::Effect(id) => {
                            let bypassed = self.effect(id).is_some_and(|(_, d)| d.bypassed);
                            toggle_petal = Some(RadialPetal::action(
                                'w',
                                "Toggle Bypass",
                                RadialCommand::ToggleEntityBypass(EntityRef::Effect(id)),
                                Some(if bypassed { "BYP" } else { "ON" }.into()),
                                false,
                            ));
                        }
                        GraphTarget::Rack(rack) => {
                            let muted = self.doc.flags().rack_muted(rack);
                            toggle_petal = Some(RadialPetal::action(
                                'w',
                                "Toggle Mute",
                                RadialCommand::ToggleEntityMute(EntityRef::Rack(rack)),
                                Some(if muted { "MUTED" } else { "OFF" }.into()),
                                false,
                            ));
                        }
                        GraphTarget::Lane(id) => {
                            let muted = self.effective_lane_muted(id);
                            toggle_petal = Some(RadialPetal::action(
                                'w',
                                "Toggle Mute",
                                RadialCommand::ToggleEntityMute(EntityRef::Lane(id)),
                                Some(if muted { "MUTED" } else { "OFF" }.into()),
                                false,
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
                            match self.rack(id).map(|r| r.role) {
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
        let mut petals = vec![RadialPetal::action(
            'e',
            "Open Node",
            RadialCommand::GraphOpenNode {
                is_composition,
                col,
                row,
            },
            Some("ENTER".into()),
            false,
        )];
        if let Some(toggle) = toggle_petal {
            petals.push(toggle);
        }
        petals.push(RadialPetal::action(
            'z',
            "Reset Zoom",
            RadialCommand::ResetDeckZoom {
                deck: DeckKind::Graph,
            },
            None,
            false,
        ));

        RadialRing::new(title, subtitle, petals)
    }

    fn build_macro_ring(&self, index: u8) -> RadialRing {
        let slot_num = usize::from(index) + 1;
        let mac_name = self.doc.project().macro_control(index).map_or_else(
            || format!("M{slot_num}"),
            |m| format!("M{slot_num} {}", m.name),
        );
        let addr = ParamRef::Macro { index };

        let mut petals = vec![
            RadialPetal::sculpt(Some('1'), "Value", addr, Some("Value".into()), false),
            RadialPetal::action(
                'a',
                "Add Binding",
                RadialCommand::MacroAddBinding { index },
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Rename Macro",
                RadialCommand::RenameEntity(EntityRef::Macro(index)),
                None,
                false,
            ),
            RadialPetal::action(
                't',
                "MIDI Learn",
                RadialCommand::MidiLearnMacro { index },
                Some("CC".into()),
                false,
            ),
            RadialPetal::action(
                'd',
                "Mod Links",
                RadialCommand::ShowModLinks,
                Some("MOD".into()),
                false,
            ),
        ];
        if let Some(binding) = self.view_state.macro_binding_cursor {
            let has_binding = self
                .doc
                .project()
                .macro_control(index)
                .is_some_and(|m| binding < m.bindings.len());
            if has_binding {
                petals.push(RadialPetal::action(
                    'w',
                    "Invert Binding",
                    RadialCommand::InvertMacroBinding { index, binding },
                    Some("INV".into()),
                    false,
                ));
            }
        }
        petals.push(RadialPetal::action(
            'x',
            "Clear Macro",
            RadialCommand::ClearMacro { index },
            None,
            true,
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
                RadialPetal::action(
                    'c',
                    "Clear Clips",
                    RadialCommand::TransportClearMeters,
                    Some("T".into()),
                    false,
                ),
                RadialPetal::action(
                    'w',
                    "Hide Output Monitor",
                    RadialCommand::GoDeck(DeckKind::Output),
                    Some("G".into()),
                    false,
                ),
                RadialPetal::action(
                    'q',
                    "Action Palette",
                    RadialCommand::OpenPalette,
                    Some("`".into()),
                    false,
                ),
                RadialPetal::action(
                    'g',
                    "Open Guide",
                    RadialCommand::OpenHelp,
                    Some("HELP".into()),
                    false,
                ),
            ];
            return RadialRing::new(
                "OUTPUT RADIAL",
                Some("Master Output Monitor".into()),
                petals,
            );
        }

        if deck == DeckKind::Take {
            let petals = vec![
                RadialPetal::action(
                    't',
                    if self.session.takes.armed {
                        "Disarm Take"
                    } else {
                        "Arm Take"
                    },
                    RadialCommand::TransportToggleTakeArmed,
                    Some(
                        if self.session.takes.armed {
                            "ARMED"
                        } else {
                            "OFF"
                        }
                        .into(),
                    ),
                    false,
                ),
                RadialPetal::action(
                    'e',
                    "Commit Take",
                    RadialCommand::KeepTakeSelection,
                    Some("KEEP".into()),
                    false,
                ),
                RadialPetal::action('x', "Discard Take", RadialCommand::DiscardTake, None, true),
                RadialPetal::action(
                    'r',
                    "Record Audio",
                    RadialCommand::TransportToggleAudioRecord,
                    Some(
                        if self.capture.recording.is_active() {
                            "REC"
                        } else {
                            "OFF"
                        }
                        .into(),
                    ),
                    false,
                ),
                RadialPetal::action(
                    'f',
                    if self.layout.zoomed() {
                        "Restore Split Layout"
                    } else {
                        "Maximize Tile"
                    },
                    RadialCommand::ToggleDeckZoom,
                    Some("Z".into()),
                    false,
                ),
                RadialPetal::action(
                    'q',
                    "Action Palette",
                    RadialCommand::OpenPalette,
                    Some("`".into()),
                    false,
                ),
                RadialPetal::action(
                    'g',
                    "Open Guide",
                    RadialCommand::OpenHelp,
                    Some("HELP".into()),
                    false,
                ),
            ];
            return RadialRing::new("TAKE", Some("Live Takes & Recording".into()), petals);
        }

        if deck == DeckKind::Midi {
            let cur = self.capture.devices.tab;
            let petals = vec![
                RadialPetal::action(
                    '1',
                    "Audio I/O",
                    RadialCommand::SetDevicesTab(DevicesTab::Audio),
                    (cur == DevicesTab::Audio).then(|| "ACTIVE".into()),
                    false,
                ),
                RadialPetal::action(
                    '2',
                    "MIDI Setup",
                    RadialCommand::SetDevicesTab(DevicesTab::Midi),
                    (cur == DevicesTab::Midi).then(|| "ACTIVE".into()),
                    false,
                ),
                RadialPetal::action(
                    'r',
                    "Rescan Devices",
                    RadialCommand::DevicesRescan,
                    Some("OS".into()),
                    false,
                ),
                RadialPetal::action(
                    'w',
                    "Restart Audio",
                    RadialCommand::DevicesRestartAudio,
                    Some("STREAM".into()),
                    false,
                ),
                RadialPetal::action(
                    'x',
                    "Audio Panic",
                    RadialCommand::DevicesAudioPanic,
                    Some("MUTE".into()),
                    true,
                ),
                RadialPetal::action(
                    's',
                    "Save Config",
                    RadialCommand::DevicesSaveConfig,
                    Some("DISK".into()),
                    false,
                ),
                RadialPetal::action(
                    'f',
                    if self.layout.zoomed() {
                        "Restore Split Layout"
                    } else {
                        "Maximize Tile"
                    },
                    RadialCommand::ToggleDeckZoom,
                    Some("Z".into()),
                    false,
                ),
                RadialPetal::action(
                    'g',
                    "Open Guide",
                    RadialCommand::OpenHelp,
                    Some("HELP".into()),
                    false,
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
        let is_focused_deck = deck.focusable() && self.focused_deck_kind() == Some(deck);
        if deck == DeckKind::Pattern && self.can_edit_current_node_notes() {
            petals.push(RadialPetal::action(
                'c',
                "Toggle Phrase Bloom",
                RadialCommand::TogglePhraseBloom,
                Some(
                    if self.is_compose_halo_active() {
                        "ON"
                    } else {
                        "OFF"
                    }
                    .into(),
                ),
                false,
            ));
        }
        petals.push(RadialPetal::action(
            'q',
            "Action Palette",
            RadialCommand::OpenPalette,
            Some("`".into()),
            false,
        ));
        if matches!(
            deck,
            DeckKind::Arrange | DeckKind::Pattern | DeckKind::Sample | DeckKind::Graph
        ) || (deck == DeckKind::Rack && self.rack_ui.tab == RackTab::Patchbay)
        {
            petals.push(RadialPetal::action(
                'z',
                "Reset Zoom",
                RadialCommand::ResetDeckZoom { deck },
                None,
                false,
            ));
        }
        if is_focused_deck {
            if let Some(address) = self.focused_automatable_control_param() {
                petals.push(RadialPetal::action(
                    't',
                    "MIDI Learn",
                    RadialCommand::MidiLearnParam { address },
                    Some("CC".into()),
                    false,
                ));
            }
        }
        if deck.focusable() {
            petals.push(RadialPetal::action(
                'f',
                if self.layout.zoomed() {
                    "Restore Split Layout"
                } else {
                    "Maximize Tile"
                },
                RadialCommand::ToggleDeckZoom,
                Some("Z".into()),
                false,
            ));
        }
        petals.push(RadialPetal::action(
            'g',
            "Open Guide",
            RadialCommand::OpenHelp,
            Some("HELP".into()),
            false,
        ));

        RadialRing::new(
            format!("{} RADIAL", deck.label().to_ascii_uppercase()),
            None,
            petals,
        )
    }

    fn build_lens_picker_petals(&self, target_tile: Option<TileId>) -> Vec<RadialPetal> {
        let current = target_tile.and_then(|t| self.layout.deck(t).map(|d| d.kind));
        let is_open = |kind: DeckKind| {
            self.layout
                .visible()
                .into_iter()
                .any(|id| self.layout.deck(id).is_some_and(|d| d.kind == kind))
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
            RadialPetal::action(tag, label, cmd, badge, false)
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
        let current = self.layout.deck(tile).map(|d| d.kind);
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
        let node_ty = self.doc.project().node_type(node_id).ok();
        let specs: Vec<(char, &str, BranchPatternPreset, Option<&str>)> = match node_ty {
            Some(NodeType::Rhythm) => vec![
                (
                    '1',
                    "Variation (Δ)",
                    BranchPatternPreset::Variation,
                    Some("EDIT"),
                ),
                (
                    '2',
                    "Shift +2 Steps",
                    BranchPatternPreset::Shift,
                    Some("ROT"),
                ),
                ('3', "Swing 18%", BranchPatternPreset::Swing, Some("GROOVE")),
                ('4', "Ratchet ×2", BranchPatternPreset::Ratchet, Some("SUB")),
                ('5', "Chance 75%", BranchPatternPreset::Chance, Some("PROB")),
                ('w', "Reverse", BranchPatternPreset::Reverse, Some("FLIP")),
            ],
            Some(NodeType::Values(_)) => vec![
                (
                    '1',
                    "Variation (Δ)",
                    BranchPatternPreset::Variation,
                    Some("EDIT"),
                ),
                (
                    '2',
                    "Shift +2 Steps",
                    BranchPatternPreset::Shift,
                    Some("ROT"),
                ),
                ('w', "Reverse", BranchPatternPreset::Reverse, Some("FLIP")),
            ],
            _ => vec![
                (
                    '1',
                    "Variation (Δ)",
                    BranchPatternPreset::Variation,
                    Some("EDIT"),
                ),
                (
                    '2',
                    "Octave Up",
                    BranchPatternPreset::TransposeUpOctave,
                    Some("+1 OCT"),
                ),
                (
                    '3',
                    "Octave Down",
                    BranchPatternPreset::TransposeDownOctave,
                    Some("-1 OCT"),
                ),
                ('4', "Arp ×2", BranchPatternPreset::Arp, Some("ARP")),
                (
                    '5',
                    "Shift +2 Steps",
                    BranchPatternPreset::Shift,
                    Some("ROT"),
                ),
                ('w', "Swing 18%", BranchPatternPreset::Swing, Some("GROOVE")),
                ('e', "Chance 75%", BranchPatternPreset::Chance, Some("PROB")),
                ('r', "Reverse", BranchPatternPreset::Reverse, Some("FLIP")),
            ],
        };
        specs
            .into_iter()
            .map(|(tag, label, preset, badge)| {
                RadialPetal::action(
                    tag,
                    label,
                    RadialCommand::BranchPattern {
                        tile,
                        node_id,
                        preset,
                    },
                    badge.map(str::to_owned),
                    false,
                )
            })
            .collect()
    }

    fn build_branch_pattern_ring(&self, tile: Option<TileId>, node_id: Id) -> RadialRing {
        let name = self
            .node(node_id)
            .map_or_else(|| "Pattern".into(), Node::display_name);
        RadialRing::new(
            format!("+ BRANCH FROM {name}"),
            Some("Non-destructive child · parent stays linked".into()),
            self.branch_pattern_petals(tile, node_id),
        )
    }
}
