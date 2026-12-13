//! Resolve the address at the focused lens before applying command-specific eligibility.
use super::*;
use crate::state::SampleToolbarField;
use crate::view::CompositionTarget;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Inspect,
    Automate,
    Learn,
}

pub(crate) enum PatchbaySelection {
    Module,
    Cable(ParamRef),
    Missing,
}

impl PatchbaySelection {
    pub(crate) fn cable(&self) -> Option<ParamRef> {
        match self {
            Self::Cable(addr) => Some(*addr),
            Self::Module | Self::Missing => None,
        }
    }

    fn resolve(project: &Project, rack: Id, ui: &RackUiState) -> Self {
        let Some(cable) = ui.patchbay_cable_id else {
            return Self::Module;
        };
        let Some(zone) = project
            .voice_patch(rack)
            .and_then(|voice| voice.zones.get(ui.zone_cursor))
            .filter(|zone| zone.cable(cable).is_some())
        else {
            return Self::Missing;
        };
        Self::Cable(ParamRef::Cable {
            rack,
            zone: zone.id,
            cable,
        })
    }
}

struct Parameter {
    address: ParamRef,
    label: Option<String>,
}

impl Parameter {
    fn direct(address: ParamRef) -> Self {
        Self {
            address,
            label: None,
        }
    }
}

impl App {
    pub(crate) fn focused_patchbay(&self) -> Option<PatchbaySelection> {
        let id = self.detail_voice_rack_id()?;
        let ui = self.rack_ui_for(id);
        (ui.tab == RackTab::Patchbay && ui.chain_focus() == RackChainFocus::Overview)
            .then(|| PatchbaySelection::resolve(self.project(), id, ui))
    }

    pub(crate) fn primary_node_address(&self, id: Id) -> Option<ParamRef> {
        let param = self.node(id)?.body.primary_node_param()?;
        Some(ParamRef::Node { node: id, param })
    }

    pub(crate) fn focused_mixer_parameter(&self) -> Option<ParamRef> {
        self.mixer_parameter(Intent::Inspect)
    }

    fn mixer_parameter(&self, intent: Intent) -> Option<ParamRef> {
        let rack = self.selected_rack();
        self.rack_ref(rack)?;
        match self.mixer_ui().slot() {
            MixerSlot::Fader => Some(ParamRef::Out {
                rack,
                param: OutParam::Gain,
            }),
            MixerSlot::Pan => Some(ParamRef::Out {
                rack,
                param: OutParam::Pan,
            }),
            MixerSlot::Send(index) => {
                let (_, target) = self.mixer_focused_send(index)?;
                Some(ParamRef::Send { rack, target })
            }
            MixerSlot::Insert(_) | MixerSlot::Duck(_) | MixerSlot::Output => {
                (intent == Intent::Learn).then_some(ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                })
            }
        }
    }

    pub(crate) fn focused_param_address(&self) -> Option<ParamRef> {
        self.resolve_parameter(Intent::Inspect).map(|p| p.address)
    }

    pub fn focused_automatable_control_param(&self) -> Option<ParamRef> {
        self.resolve_parameter(Intent::Automate)
            .map(|p| p.address)
            .filter(|p| p.is_automatable())
    }

    pub(crate) fn focused_learn_param(&self) -> Option<(ParamRef, String)> {
        let Parameter { address, label } = self.resolve_parameter(Intent::Learn)?;
        if !address.is_automatable() || self.project().validate_address(address).is_err() {
            return None;
        }
        Some((
            address,
            label.unwrap_or_else(|| match address {
                ParamRef::Out { rack, param } => {
                    format!("{} {}", self.rack_name(rack), param.label())
                }
                ParamRef::Send { rack, target } => format!(
                    "{} → {}",
                    self.rack_name(rack),
                    self.rack_name(RackRef::Rack(target))
                ),
                _ => self.param_label(address),
            }),
        ))
    }

    /// A missing addressed target ends resolution. Only an unbound musical
    /// context can use the voice rack's default Learn destination.
    fn resolve_parameter(&self, intent: Intent) -> Option<Parameter> {
        match self.focused_deck_kind()? {
            DeckKind::Mixer => return self.mixer_parameter(intent).map(Parameter::direct),
            DeckKind::Macros => {
                if intent != Intent::Inspect {
                    return None;
                }
                let index = self.macro_ui().slot();
                let address = match self.macro_ui().binding() {
                    Some(row) => {
                        self.project()
                            .macro_control(index)?
                            .bindings
                            .get(row)?
                            .target
                    }
                    None => ParamRef::Macro { index },
                };
                return Some(Parameter::direct(address));
            }
            DeckKind::Rack | DeckKind::Effect | DeckKind::Orbit => {
                match self.focused_patchbay() {
                    Some(PatchbaySelection::Module) if intent != Intent::Automate => {}
                    Some(selection) => return selection.cable().map(Parameter::direct),
                    None => {}
                }
                if let Some(row) = self.selected_control() {
                    if let Some(address) = row.target.parameter() {
                        return Some(Parameter {
                            address,
                            label: (intent == Intent::Learn)
                                .then(|| format!("{} · {}", row.group, row.label)),
                        });
                    }
                    if let ControlTarget::Chain { node, .. } = row.target {
                        if intent != Intent::Automate {
                            if let Some(address) = self.primary_node_address(node) {
                                return Some(Parameter::direct(address));
                            }
                        }
                    }
                }
            }
            DeckKind::Pattern => {
                if intent == Intent::Automate
                    && (self.scope() != EditScope::Definition
                        || self.value_canvas()
                        || self.can_edit_current_node_notes())
                {
                    return None;
                }
                if let Some(address) = self
                    .selected_node()
                    .and_then(|node| self.primary_node_address(node))
                {
                    return Some(Parameter::direct(address));
                }
            }
            DeckKind::Graph => {
                if intent != Intent::Inspect && self.graph_mode() == GraphMode::Composition {
                    if let Some(CompositionTarget::Node(node)) = self.selected_composition_target()
                    {
                        if let Some(address) = self.primary_node_address(node) {
                            return Some(Parameter::direct(address));
                        }
                    }
                }
            }
            DeckKind::Sample => {
                if intent == Intent::Inspect {
                    return None;
                }
                let (rack, zone, module) = self.focused_sample_target()?;
                let param = if self.sample_ui().toolbar_field() == SampleToolbarField::LoopXfade {
                    ModuleParam::LoopXfade
                } else if intent == Intent::Learn {
                    ModuleParam::SampleStart
                } else {
                    return None;
                };
                return Some(Parameter::direct(ParamRef::Module {
                    rack,
                    zone,
                    module,
                    param,
                }));
            }
            DeckKind::Midi => return None,
            DeckKind::Bank | DeckKind::Arrange | DeckKind::Output | DeckKind::Take => {}
        }
        if intent != Intent::Learn {
            return None;
        }
        self.default_learn_parameter()
    }

    /// A pinned material occurrence can feed a different rack than the selected lane.
    fn default_learn_parameter(&self) -> Option<Parameter> {
        let RackRef::Rack(id) = self.active_track_rack()? else {
            return None;
        };
        let rack = self.rack(id)?;
        let voice = rack.voice_patch()?;
        let (address, name) = match voice
            .panel_pins
            .iter()
            .find(|p| voice.supports_automatable_param(p.target))
        {
            Some(pin) => (ParamRef::from_voice(id, pin.target), pin.display_label()),
            None => (
                ParamRef::Rack {
                    rack: id,
                    param: RackParam::Cutoff,
                },
                RackParam::Cutoff.label(),
            ),
        };
        Some(Parameter {
            address,
            label: Some(format!("{} · {name}", rack.name)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::midi_map::MidiTarget;

    #[test]
    fn sample_learn_uses_start_but_excludes_structural_crossfade() {
        let mut project = Project::empty();
        project
            .racks
            .push(Rack::voice(7, "Sampler", RackPatch::default_sampler()));
        let mut app = App::new_in_memory(project, "sample-focus.json".into()).unwrap();
        app.apply(StudioCommand::GoDeck(DeckKind::Sample)).unwrap();
        let (rack, zone, module) = app.focused_sample_target().unwrap();
        assert_eq!(
            app.learn_target_from_focus().map(|(target, _)| target),
            Some(MidiTarget::Param {
                address: ParamRef::Module {
                    rack,
                    zone,
                    module,
                    param: ModuleParam::SampleStart
                }
            })
        );
        app.apply_pointer_op(crate::pointer::focused_test_source(&app).sample(
            crate::pointer::SampleOp::SelectSampleToolbar(SampleToolbarField::LoopXfade.index()),
        ))
        .unwrap();
        assert!(app.learn_target_from_focus().is_none());
        assert!(app.focused_automatable_control_param().is_none());
    }

    #[test]
    fn a_missing_cable_cannot_target_a_module_or_another_zone() {
        let project = Project::demo();
        let rack = project.voice_racks().next().unwrap().id;
        let mut ui = RackUiState::default();
        let zone = &project.voice_patch(rack).unwrap().zones[0];
        ui.patchbay_cable_id = Some(zone.cables[0].id);
        let valid = PatchbaySelection::resolve(&project, rack, &ui);
        assert_eq!(
            valid.cable(),
            Some(ParamRef::Cable {
                rack,
                zone: zone.id,
                cable: zone.cables[0].id
            })
        );
        ui.patchbay_cable_id = Some(zone.next_cable_id());
        assert!(matches!(
            PatchbaySelection::resolve(&project, rack, &ui),
            PatchbaySelection::Missing
        ));
        ui.patchbay_cable_id = Some(zone.cables[0].id);
        ui.zone_cursor = usize::MAX;
        assert!(matches!(
            PatchbaySelection::resolve(&project, rack, &ui),
            PatchbaySelection::Missing
        ));
    }
}
