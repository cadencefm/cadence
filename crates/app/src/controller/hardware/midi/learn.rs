//! Derive MIDI Learn targets from the same control addresses shown by the editor.
use crate::*;
use cadence_core::midi_map::{MidiSource, MidiTarget, MidiTransportAction, MidiValueMode};

impl MidiState {
    pub fn is_param_learning(&self, address: ParamRef) -> bool {
        self.learn_target() == Some(MidiTarget::Param { address })
    }
    pub fn is_macro_learning(&self, slot: usize) -> bool {
        self.learn_target() == Some(MidiTarget::ProjectMacro { slot })
    }
}

impl super::Surface<'_> {
    /// Determine the most natural `MidiTarget` for 1-key MIDI Learn (`M`) based on current UI focus.
    pub fn learn_target_from_focus(&self) -> Option<(MidiTarget, String)> {
        if let Some(sp) = self.editor.overlays().song_props() {
            let row = sp.row();
            let slot = match row {
                crate::song_props::SongPropRow::Tempo => Some(ConductorSlotParam::Tempo),
                crate::song_props::SongPropRow::Feel => Some(ConductorSlotParam::Feel),
                _ => None,
            };
            if let Some(slot) = slot {
                let address = ParamRef::Song { slot };
                return Some((
                    MidiTarget::Param { address },
                    self.parameters.param_label(address),
                ));
            }
        }
        if self.editor.macros_focused() {
            let slot = self.workspace.macros().slot();
            let name = self.project.macro_control(slot).map_or_else(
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
        if self.editor.devices_focused() {
            if self.hardware.capture().devices().tab == DevicesTab::Midi {
                let mappings = self.mappings();
                if let Some(map_idx) = self.hardware.capture().midi().selected_mapping() {
                    if let Some((m, _)) = mappings.get(map_idx) {
                        return Some((m.target, m.label.clone()));
                    }
                }
            }
            return None;
        }
        if self.workspace.bank_focused() && !self.workspace.bank_target_is_material() {
            if let Some(crate::workspace::BankSlot {
                lane,
                lane_index,
                slot_index,
                entry: Some(entry),
                ..
            }) = self.workspace.bank_slot(self.project)
            {
                let node_name = self
                    .project
                    .node(entry.node)
                    .map_or_else(|| "Node".to_string(), Node::display_name);
                let lane = self.project.lane(lane)?;
                return Some((
                    MidiTarget::LaunchLaneSlot {
                        lane_index,
                        slot_index,
                    },
                    format!("{} · {node_name}", lane.name),
                ));
            }
        }
        self.controls()
            .focused_learn_param()
            .map(|(address, label)| (MidiTarget::Param { address }, label))
    }

    /// A macro slot can learn a controller before its first binding exists.
    /// Other controls must still be present when the gesture lands.
    pub(crate) fn learning_parameter(&self, address: ParamRef) -> Result<(MidiTarget, String)> {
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
                self.project.validate_address(address)?;
                ensure!(
                    address.is_automatable(),
                    "Choose an automatable control for MIDI Learn"
                );
                MidiTarget::Param { address }
            }
        };
        Ok((target, self.parameters.param_label(address)))
    }
}

pub(in crate::controller::hardware) fn mode(
    source: MidiSource,
    target: MidiTarget,
) -> MidiValueMode {
    match (source, target) {
        (MidiSource::Note { .. }, MidiTarget::MuteLane { .. } | MidiTarget::SoloLane { .. }) => {
            MidiValueMode::Toggle
        }
        (
            MidiSource::Note { .. },
            MidiTarget::LaunchSection { .. }
            | MidiTarget::LaunchLaneSlot { .. }
            | MidiTarget::Transport { .. },
        ) => MidiValueMode::Trigger,
        (MidiSource::Cc { .. }, MidiTarget::Transport { action })
            if action != MidiTransportAction::NavigateControl =>
        {
            MidiValueMode::Trigger
        }
        _ => MidiValueMode::Absolute,
    }
}
