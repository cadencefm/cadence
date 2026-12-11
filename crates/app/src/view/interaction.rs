//! Immutable musical coordinates and control values used by direct manipulation.
//! Only displayed controllers contribute parameters to a frame.
use super::{ControlView, DeckSlot, DeckView, FrameView, RackLensVisualView};
use crate::{App, Id, ParamRef, RadialTarget};
use cadence_core::material::BarMap;
use cadence_core::mixer::{OutParam, RackRef};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct InteractionView {
    pub hover_suppressed: bool,
    pub blocking_overlay: bool,
    pub focus: RadialTarget,
    pub selected_node: Option<Id>,
    pub lanes: Vec<Id>,
    pub selected_placements: Vec<(Id, usize, u32)>,
    pub bar_map: BarMap,
    pub effect_ids: Vec<(RackRef, Id)>,
    pub controls: HashMap<ParamRef, ControlValue>,
}

#[derive(Clone, Debug)]
pub struct ControlValue {
    pub normalized: f32,
    pub binding: crate::pointer::BindingTarget,
    pub label: String,
}

impl App {
    pub(super) fn interaction_view(&self, decks: &[DeckSlot]) -> InteractionView {
        let mut controls = HashMap::new();
        let project = self.project();
        let mut expose = |address: ParamRef| {
            if let std::collections::hash_map::Entry::Vacant(e) = controls.entry(address) {
                if let Some(normalized) = self.read_param_normalized(address) {
                    e.insert(ControlValue {
                        normalized,
                        binding: self.binding_target(address),
                        label: self.param_label(address),
                    });
                }
            }
        };
        let addresses = |controls: &[ControlView], add: &mut dyn FnMut(ParamRef)| {
            controls.iter().filter_map(|c| c.address).for_each(add);
        };
        for tile in decks {
            match &tile.view {
                DeckView::Rack(rack) => {
                    addresses(&rack.controls, &mut expose);
                    if let Some(effect) = rack.focused_effect.as_ref() {
                        addresses(&effect.controls, &mut expose);
                    }
                    for effect in &rack.chain_effects {
                        addresses(&effect.hero_controls, &mut expose);
                    }
                    for card in &rack.chain_modulators {
                        addresses(&card.hero_controls, &mut expose);
                        for pod in &card.pods {
                            addresses(&pod.controls, &mut expose);
                        }
                        for link in &card.links {
                            if let Some(a) = link.amount_control.address {
                                expose(a);
                            }
                        }
                    }
                    if let RackLensVisualView::Voice(v) = &rack.visual {
                        for c in &v.quick_cards {
                            addresses(&c.controls, &mut expose);
                        }
                        for pod in &v.core_pods {
                            addresses(&pod.controls, &mut expose);
                        }
                        addresses(&v.quick_out_controls, &mut expose);
                    }
                }
                DeckView::Effect(fx) => addresses(&fx.controls, &mut expose),
                DeckView::Pattern(p) => {
                    if let Some(t) = &p.transform_stage {
                        for ctrl in &t.controls {
                            expose(ctrl.address);
                        }
                    }
                }
                DeckView::Mixer(mixer) => {
                    for strip in &mixer.racks {
                        for param in [OutParam::Gain, OutParam::Pan] {
                            expose(ParamRef::Out {
                                rack: strip.rack,
                                param,
                            });
                        }
                        for &a in &strip.send_addresses {
                            expose(a);
                        }
                    }
                }
                DeckView::Macros(m) => {
                    for slot in &m.slots {
                        expose(ParamRef::Macro { index: slot.index });
                    }
                }
                _ => {}
            }
        }
        let lanes: Vec<_> = project.lanes.iter().map(|l| l.id).collect();
        let selected_placements = self
            .view_state
            .arrange_selection
            .selected_placements
            .iter()
            .filter_map(|&id| {
                let block = self.block(id)?;
                let index = lanes.iter().position(|&lane| lane == block.lane)?;
                Some((id, index, block.start_step().max(0) as u32))
            })
            .collect();
        let effect_ids = project
            .all_effects_with_owner()
            .map(|(rack, fx)| (rack, fx.id))
            .collect();
        InteractionView {
            hover_suppressed: self.is_hover_suppressed_until_move(),
            blocking_overlay: self.has_blocking_overlay(),
            focus: self.radial_target_from_focus(),
            selected_node: self.selected_node,
            lanes,
            selected_placements,
            bar_map: project.bar_map(),
            effect_ids,
            controls,
        }
    }
}

impl FrameView {
    pub fn control_norm(&self, addr: ParamRef) -> Option<f32> {
        self.interaction.controls.get(&addr).map(|c| c.normalized)
    }

    pub fn effect_owner(&self, id: Id) -> Option<RackRef> {
        self.interaction
            .effect_ids
            .iter()
            .find(|(_, fx)| *fx == id)
            .map(|&(rack, _)| rack)
    }
}
