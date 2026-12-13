//! Resolve a selected controller row into a typed interaction.
use super::MidiDeckRow as Row;
use crate::devices::{DeviceChoice, MappingEdit};
use crate::*;
use cadence_core::midi_map::MidiPadMode;

impl MidiState {
    pub(in crate::controller) fn selected_mapping(&self) -> Option<usize> {
        self.cursor().checked_sub(Row::COUNT)
    }

    pub(in crate::controller) fn selected_row(&self) -> Option<Row> {
        Row::from_index(self.cursor())
    }

    pub(in crate::controller) fn reset_choice(&self) -> DeviceChoice {
        match self.selected_row() {
            Some(Row::In) => DeviceChoice::MidiIn(None),
            Some(Row::Out) => DeviceChoice::MidiOut(None),
            Some(Row::Profile) => DeviceChoice::Profile("generic".into()),
            Some(Row::Pads) => DeviceChoice::PadMode(MidiPadMode::Notes),
            Some(Row::Pickup) => DeviceChoice::Pickup(true),
            None => DeviceChoice::Mapping(MappingEdit::Reset),
        }
    }
}

impl Hardware {
    pub(in crate::controller::hardware) fn selected_device_label(&self) -> (String, String) {
        if self.capture().devices().tab == DevicesTab::Audio {
            return (
                "Audio Device".into(),
                self.capture().selected_audio_row().label().into(),
            );
        }
        let midi = self.capture().midi();
        match midi.selected_row() {
            Some(Row::In) => ("MIDI IN".into(), midi.input_port().unwrap_or("Off").into()),
            Some(Row::Out) => (
                "MIDI OUT".into(),
                midi.output_port().unwrap_or("Off").into(),
            ),
            Some(Row::Profile) => ("Profile".into(), self.active_midi_profile().name),
            Some(Row::Pads) => (
                "Pad Mode".into(),
                self.config().midi_pad_mode.label().into(),
            ),
            Some(Row::Pickup) => (
                "Soft Pickup".into(),
                if self.config().midi_pickup {
                    "On"
                } else {
                    "Off"
                }
                .into(),
            ),
            None => midi
                .selected_mapping()
                .and_then(|i| self.effective_midi_mappings().into_iter().nth(i))
                .map(|(m, _)| (m.source.short_badge(), m.label))
                .unwrap_or_else(|| ("MIDI".into(), String::new())),
        }
    }
}
