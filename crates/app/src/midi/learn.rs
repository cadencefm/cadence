//! 1-key MIDI Learn (`M`): focus target extraction, arm/cancel/unlearn, and mapping binding.
use crate::*;
use cadence_core::midi_map::{
    MidiFeedback, MidiMapping, MidiSource, MidiTarget, MidiTransportAction, MidiValueMode,
};

impl App {
    pub fn is_param_learning(&self, address: ParamRef) -> bool {
        self.midi().learn_target() == Some(MidiTarget::Param { address })
    }

    pub fn is_macro_learning(&self, slot: usize) -> bool {
        self.midi().learn_target() == Some(MidiTarget::ProjectMacro { slot })
    }

    /// Determine the most natural `MidiTarget` for 1-key MIDI Learn (`M`) based on current UI focus.
    pub fn learn_target_from_focus(&self) -> Option<(MidiTarget, String)> {
        if let Some(sp) = self.overlays.song_props() {
            let row = crate::song_props::SongPropRow::from_index(sp.cursor);
            let slot = match row {
                crate::song_props::SongPropRow::Tempo => Some(ConductorSlotParam::Tempo),
                crate::song_props::SongPropRow::Feel => Some(ConductorSlotParam::Feel),
                _ => None,
            };
            if let Some(slot) = slot {
                let address = ParamRef::Song { slot };
                return Some((MidiTarget::Param { address }, self.param_label(address)));
            }
        }
        if self.macros_focused() {
            let slot = self
                .workspace
                .view()
                .macro_cursor
                .min(cadence_core::macros::MAX_PROJECT_MACROS - 1);
            let name = self.doc.project().macro_control(slot as u8).map_or_else(
                || cadence_core::macros::MacroControl::default_name(slot as u8),
                |m| m.name.clone(),
            );
            return Some((
                MidiTarget::ProjectMacro { slot },
                format!("M{} · {name}", slot + 1),
            ));
        }
        if self.devices_focused() {
            if self.capture.devices().tab == DevicesTab::Midi {
                let mappings = self.effective_midi_mappings();
                if let Some(map_idx) = self.midi().cursor().checked_sub(super::MidiDeckRow::COUNT) {
                    if let Some((m, _)) = mappings.get(map_idx) {
                        return Some((m.target, m.label.clone()));
                    }
                }
            }
            return None;
        }
        if self.deck_focused() {
            if let Detail::Rack(RackRef::Rack(rack_id)) = self.detail() {
                let ui = self.rack_ui_for(rack_id);
                if ui.tab == RackTab::Patchbay {
                    if let (Some(zone), Some(cable)) =
                        (self.active_rack_zone(rack_id), ui.patchbay_cable_id)
                    {
                        let address = ParamRef::Cable {
                            rack: rack_id,
                            zone: zone.id,
                            cable,
                        };
                        return Some((MidiTarget::Param { address }, self.param_label(address)));
                    }
                }
            }
            if let Some(ctrl) = self
                .control_descriptors()
                .get(self.workspace.control_cursor())
            {
                if let Some(address) = ctrl.target.parameter() {
                    return address.is_automatable().then(|| {
                        (
                            MidiTarget::Param { address },
                            format!("{} · {}", ctrl.group, ctrl.label),
                        )
                    });
                }
                if let ControlTarget::Chain { node, .. } = ctrl.target {
                    if let Some(param) = self.node(node).and_then(|n| n.body.primary_node_param()) {
                        let address = ParamRef::Node { node, param };
                        return Some((MidiTarget::Param { address }, self.param_label(address)));
                    }
                }
            }
        }
        if self.pattern_canvas_focused() {
            if let Some(node) = self.selected_node_object() {
                if let Some(param) = node.body.primary_node_param() {
                    let address = ParamRef::Node {
                        node: node.id,
                        param,
                    };
                    return Some((MidiTarget::Param { address }, self.param_label(address)));
                }
            }
        }
        if self.graph_focused() && self.workspace.graph().mode() == GraphMode::Composition {
            if let Some(crate::view::CompositionTarget::Node(node_id)) =
                self.selected_composition_target()
            {
                if let Some(param) = self.node(node_id).and_then(|n| n.body.primary_node_param()) {
                    let address = ParamRef::Node {
                        node: node_id,
                        param,
                    };
                    return Some((MidiTarget::Param { address }, self.param_label(address)));
                }
            }
        }
        if self.mixer_canvas_focused() {
            let rack = self.selected_rack();
            match self.workspace.view().mixer_slot {
                MixerSlot::Pan => {
                    return Some((
                        MidiTarget::Param {
                            address: ParamRef::Out {
                                rack,
                                param: OutParam::Pan,
                            },
                        },
                        format!("{} Pan", self.rack_name(rack)),
                    ));
                }
                MixerSlot::Send(idx) => {
                    if let Some((rack_id, target)) = self.mixer_focused_send(idx) {
                        return Some((
                            MidiTarget::Param {
                                address: ParamRef::Send {
                                    rack: RackRef::Rack(rack_id),
                                    target,
                                },
                            },
                            format!(
                                "{} → {}",
                                self.rack_name(rack),
                                self.rack_name(RackRef::Rack(target))
                            ),
                        ));
                    }
                }
                _ => {}
            }
            return Some((
                MidiTarget::Param {
                    address: ParamRef::Out {
                        rack,
                        param: OutParam::Gain,
                    },
                },
                format!("{} Gain", self.rack_name(rack)),
            ));
        }
        if self.sample_deck_focused() {
            if let Some((rack, zone, module)) = self
                .focused_sample_target()
                .or_else(|| self.resolve_sample_deck_target())
            {
                let param = if self.workspace.sample().toolbar_field
                    == crate::state::SampleToolbarField::LoopXfade
                {
                    cadence_core::rack::ModuleParam::LoopXfade
                } else {
                    cadence_core::rack::ModuleParam::SampleStart
                };
                let address = ParamRef::Module {
                    rack,
                    zone,
                    module,
                    param,
                };
                return Some((MidiTarget::Param { address }, self.param_label(address)));
            }
        }
        if self.bank_focused() && !self.bank_target_is_material() {
            let lane_index = self
                .workspace
                .view()
                .bank_lane_idx
                .min(self.doc.project().lanes.len().saturating_sub(1));
            if let Some(lane) = self.doc.project().lanes.get(lane_index) {
                if !lane.launch.is_empty() {
                    let slot_index = self
                        .workspace
                        .view()
                        .bank_launch_idx
                        .min(lane.launch.len() - 1);
                    let node_name = self
                        .node(lane.launch[slot_index].node)
                        .map_or_else(|| "Node".to_string(), |n| n.display_name());
                    return Some((
                        MidiTarget::LaunchLaneSlot {
                            lane_index,
                            slot_index,
                        },
                        format!("{} · {node_name}", lane.name),
                    ));
                }
            }
        }
        // Fallback: learn active Voice Rack's first pinned control, first Filter cutoff, or Rack Cutoff.
        if let Some(id) = self.selected_voice_rack_id() {
            if let Some(rack_obj) = self.rack(id) {
                if let Some(voice) = rack_obj.voice_patch() {
                    if let Some(pin) = voice
                        .panel_pins
                        .iter()
                        .find(|p| voice.supports_automatable_param(p.target))
                    {
                        return Some((
                            MidiTarget::Param {
                                address: ParamRef::from_voice(id, pin.target),
                            },
                            format!("{} · {}", rack_obj.name, pin.display_label()),
                        ));
                    }
                    return Some((
                        MidiTarget::Param {
                            address: ParamRef::Rack {
                                rack: id,
                                param: RackParam::Cutoff,
                            },
                        },
                        format!("{} · Cutoff", rack_obj.name),
                    ));
                }
            }
        }
        None
    }

    /// A macro slot can learn a controller before its first binding exists.
    /// Other controls must still be present when the gesture lands.
    pub(crate) fn arm_midi_learn_param(&mut self, address: ParamRef) -> Result<Outcome> {
        let target = match address {
            ParamRef::Macro { index } => {
                let slot = usize::from(index);
                ensure!(
                    slot < cadence_core::macros::MAX_PROJECT_MACROS,
                    "Macro slot missing"
                );
                MidiTarget::ProjectMacro { slot }
            }
            _ => {
                self.doc.project().validate_address(address)?;
                ensure!(
                    address.is_automatable(),
                    "Choose an automatable control for MIDI Learn"
                );
                MidiTarget::Param { address }
            }
        };
        Ok(self.arm_midi_learn_target(target, self.param_label(address)))
    }

    /// Arm MIDI Learn for an explicit `(target, label)` pair and emit controller OLED feedback.
    pub(crate) fn arm_midi_learn_target(&mut self, target: MidiTarget, label: String) -> Outcome {
        let mut out = Outcome::default();
        self.capture.arm_midi_learn(target);
        self.status =
            format!("MIDI LEARN armed → {label} · move a knob/fader/pad · x unlearn · Esc cancel");
        out.midi_feedback.push(MidiFeedback::Display {
            line1: "MIDI LEARN".into(),
            line2: label,
            value_bar: None,
        });
        out
    }

    /// Arm or toggle off 1-key MIDI Learn (`M`).
    pub fn toggle_midi_learn(&mut self) -> Outcome {
        let mut out = Outcome::default();
        if self.capture.take_midi_learn().is_some() {
            self.status = "MIDI Learn cancelled".into();
            out.midi_feedback.push(MidiFeedback::Display {
                line1: "Cadence".into(),
                line2: "Learn cancelled".into(),
                value_bar: None,
            });
            return out;
        }
        let Some((target, label)) = self.learn_target_from_focus() else {
            self.status =
                if self.devices_focused() && self.capture.devices().tab == DevicesTab::Audio {
                    "Switch to the MIDI tab or focus a parameter for MIDI Learn".into()
                } else if self.devices_focused() {
                    "Select a MIDI mapping to re-learn or add one with C".into()
                } else {
                    "Focus a parameter, mixer strip, or bank launch slot to MIDI Learn".into()
                };
            return out;
        };
        self.arm_midi_learn_target(target, label)
    }

    /// Unlearn any user mapping bound to `target` (or currently armed/focused target).
    pub fn unlearn_midi_target(&mut self, target: Option<MidiTarget>) -> Outcome {
        let mut out = Outcome::default();
        let target = target
            .or_else(|| self.capture.take_midi_learn())
            .or_else(|| self.learn_target_from_focus().map(|(t, _)| t));
        let Some(target) = target else {
            self.status = "No MIDI target selected to unlearn".into();
            return out;
        };
        let before = self.config.midi_mappings.len();
        self.config.midi_mappings.retain(|m| m.target != target);
        if self.config.midi_mappings.len() < before {
            self.midi_bindings_changed();
            self.status = format!("Unlearned MIDI mapping for {}", target.default_label());
            out.midi_feedback.push(MidiFeedback::Display {
                line1: "MIDI Unlearned".into(),
                line2: target.default_label(),
                value_bar: None,
            });
        } else {
            self.status = format!("No user MIDI mapping on {}", target.default_label());
        }
        out
    }

    pub(super) fn next_midi_mapping_id(&self) -> Option<u64> {
        self.config
            .midi_mappings
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(1000)
            .checked_add(1)
    }

    pub(super) fn complete_midi_learn(
        &mut self,
        target: MidiTarget,
        source: MidiSource,
    ) -> Outcome {
        let mode = match (&source, &target) {
            (
                MidiSource::Note { .. },
                MidiTarget::LaunchSection { .. }
                | MidiTarget::LaunchLaneSlot { .. }
                | MidiTarget::Transport { .. },
            ) => MidiValueMode::Trigger,
            (
                MidiSource::Note { .. },
                MidiTarget::MuteLane { .. } | MidiTarget::SoloLane { .. },
            ) => MidiValueMode::Toggle,
            (
                MidiSource::Cc { .. },
                MidiTarget::Transport {
                    action:
                        MidiTransportAction::PlayPause
                        | MidiTransportAction::Stop
                        | MidiTransportAction::Record
                        | MidiTransportAction::LoopToggle
                        | MidiTransportAction::TapTempo
                        | MidiTransportAction::PrevSection
                        | MidiTransportAction::NextSection
                        | MidiTransportAction::ConfirmControl
                        | MidiTransportAction::KeepLive,
                },
            ) => MidiValueMode::Trigger,
            _ => MidiValueMode::Absolute,
        };
        let Some(id) = self.next_midi_mapping_id() else {
            self.status = "MIDI mapping identity space exhausted".into();
            return Outcome::default();
        };
        // Replace any existing user mapping on the same target or same source so bindings stay unambiguous.
        self.config
            .midi_mappings
            .retain(|m| m.target != target && m.source != source);
        let mapping = MidiMapping::new(id, source, mode, target);
        let label = mapping.label.clone();
        self.config.midi_mappings.push(mapping);
        self.overlays.settings.mark_changed();
        self.midi_bindings_changed();
        self.status = format!("Learned {} → {label}", source.display_label());
        self.capture.push_midi_log(
            source.short_badge(),
            "LEARN".into(),
            format!("Bound → {label}"),
        );
        let mut out = Outcome::default();
        out.midi_feedback.push(MidiFeedback::Display {
            line1: format!("Bound {}", source.short_badge()),
            line2: label,
            value_bar: None,
        });
        self.sync_midi_feedback(&mut out);
        out
    }
}
