//! 1-key MIDI Learn (`M`): focus target extraction, arm/cancel/unlearn, and mapping binding.
use crate::*;
use cadence_core::midi_map::{
    MidiFeedback, MidiSource, MidiTarget, MidiTransportAction, MidiValueMode,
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
            let slot = self.macro_ui().slot();
            let name = self.doc.project().macro_control(slot).map_or_else(
                || cadence_core::macros::MacroControl::default_name(slot),
                |m| m.name.clone(),
            );
            return Some((
                MidiTarget::ProjectMacro {
                    slot: usize::from(slot),
                },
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
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(crate::workspace::BankSlot {
                lane,
                lane_index,
                slot_index,
                entry: Some(entry),
                ..
            }) = self.bank_slot()
            {
                let node_name = self
                    .node(entry.node)
                    .map_or_else(|| "Node".to_string(), Node::display_name);
                let lane = self.lane(lane)?;
                return Some((
                    MidiTarget::LaunchLaneSlot {
                        lane_index,
                        slot_index,
                    },
                    format!("{} · {node_name}", lane.name),
                ));
            }
        }
        self.focused_learn_param()
            .map(|(address, label)| (MidiTarget::Param { address }, label))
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
        self.feedback.show(format!(
            "MIDI LEARN armed → {label} · move a control or play a note"
        ));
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
            self.feedback.show("MIDI Learn cancelled".into());
            out.midi_feedback.push(MidiFeedback::Display {
                line1: "Cadence".into(),
                line2: "Learn cancelled".into(),
                value_bar: None,
            });
            return out;
        }
        let Some((target, label)) = self.learn_target_from_focus() else {
            self.feedback.show(
                if self.devices_focused() && self.capture.devices().tab == DevicesTab::Audio {
                    "Switch to the MIDI tab or focus a parameter for MIDI Learn".into()
                } else if self.devices_focused() {
                    "Select a MIDI mapping to re-learn or add one with C".into()
                } else {
                    "Focus a parameter, mixer strip, or bank launch slot to MIDI Learn".into()
                },
            );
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
            self.feedback
                .show("No MIDI target selected to unlearn".into());
            return out;
        };
        if self.preferences.unlearn(target) {
            self.midi_bindings_changed();
            self.feedback.show(format!(
                "Unlearned MIDI mapping for {}",
                target.default_label()
            ));
            out.midi_feedback.push(MidiFeedback::Display {
                line1: "MIDI Unlearned".into(),
                line2: target.default_label(),
                value_bar: None,
            });
        } else {
            self.feedback.show(format!(
                "No user MIDI mapping on {}",
                target.default_label()
            ));
        }
        out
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
        let label = match self.preferences.learn(source, mode, target) {
            Ok(label) => label,
            Err(error) => {
                self.feedback.show(error.to_string());
                return Outcome::default();
            }
        };
        self.midi_bindings_changed();
        self.feedback
            .show(format!("Learned {} → {label}", source.display_label()));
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
