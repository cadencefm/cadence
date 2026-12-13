//! Device focus, edge-triggered health alerts and hardware recording transitions.
mod progress;
mod recording;
use super::CaptureSession;
use crate::{AudioDeckRow, AudioDevicesState, DevicesTab, RecordingHostCommand};
use cadence_core::runtime::{AudioHealth, AudioInputStatus, AudioInputTelemetry, AudioInventory};
pub use recording::{CapturedAudio, RecordingState, RecordingWrite};

const OUTPUT_FAILURE: &str =
    "Audio stream error — open Devices · Audio to restart or switch output";
const INPUT_FAILURE: &str = "check microphone permissions or reconnect device";

impl CaptureSession {
    pub(crate) fn active_fault(&self) -> Option<&str> {
        let devices = &self.devices;
        self.recording
            .failure()
            .or_else(|| {
                devices.last_failed.then_some(
                    devices
                        .inventory
                        .last_error
                        .as_deref()
                        .unwrap_or(OUTPUT_FAILURE),
                )
            })
            .or_else(|| {
                self.last_input_failed.then_some(
                    devices
                        .inventory
                        .input_last_error
                        .as_deref()
                        .unwrap_or(INPUT_FAILURE),
                )
            })
            .or(devices.midi_out_error.as_deref())
            .or_else(|| self.midi.recording_warning())
    }

    pub(crate) fn devices(&self) -> &AudioDevicesState {
        &self.devices
    }
    pub(crate) fn recording(&self) -> &RecordingState {
        &self.recording
    }

    pub(crate) fn update_inventory(&mut self, inventory: AudioInventory) {
        self.devices.inventory = inventory;
    }

    pub(crate) fn report_midi_out_error(&mut self, error: Option<String>) {
        self.devices.midi_out_error = error;
    }

    pub(crate) fn select_devices_tab(&mut self, tab: DevicesTab) {
        self.devices.tab = tab;
    }

    pub(crate) fn select_audio_row(&mut self, row: usize) {
        self.devices.cursor = row.min(AudioDeckRow::ALL.len() - 1);
    }

    pub(crate) fn step_audio_row(&mut self, down: bool, steps: usize) -> AudioDeckRow {
        let current = self.devices.cursor;
        self.select_audio_row(if down {
            current.saturating_add(steps)
        } else {
            current.saturating_sub(steps)
        });
        self.selected_audio_row()
    }

    pub(crate) fn selected_audio_row(&self) -> AudioDeckRow {
        AudioDeckRow::ALL[self.devices.cursor]
    }

    pub(crate) fn scroll_audio_rows(&mut self, delta: isize) {
        let current = self.devices.scroll_offset.unwrap_or(self.devices.cursor);
        self.devices.scroll_offset = Some(
            current
                .saturating_add_signed(delta)
                .min(AudioDeckRow::ALL.len() - 1),
        );
    }

    pub(crate) fn follow_audio_row(&mut self, previous: usize) {
        if self.devices.cursor != previous {
            self.devices.scroll_offset = None;
        }
    }

    pub(crate) fn output_changed(&mut self) {
        self.devices.last_failed = false;
    }
    pub(crate) fn input_changed(&mut self) {
        self.last_input_failed = false;
    }
    pub(crate) fn restart_audio(&mut self) {
        self.output_changed();
        self.devices.last_overloaded = false;
    }

    pub(crate) fn health_changed(&self, health: &AudioHealth) -> bool {
        health.overloaded != self.devices.last_overloaded
            || health.failed != self.devices.last_failed
    }

    pub(crate) fn observe_health(&mut self, health: &AudioHealth) -> Option<&'static str> {
        let alert = if health.failed && !self.devices.last_failed {
            Some(OUTPUT_FAILURE)
        } else if health.overloaded && !self.devices.last_overloaded {
            Some(if cfg!(debug_assertions) {
                "Audio overload — paused safely · raise Buffer Size in Devices · Audio or run --release"
            } else {
                "Audio overload — paused safely · raise Buffer Size in Devices · Audio"
            })
        } else {
            None
        };
        self.devices.last_overloaded = health.overloaded;
        self.devices.last_failed = health.failed;
        alert
    }

    pub(crate) fn audio_panic(&mut self) -> Option<RecordingHostCommand> {
        self.devices.last_overloaded = false;
        self.recording.stop()
    }

    pub(crate) fn observe_input(&mut self, input: AudioInputTelemetry) -> Option<String> {
        let failed = input.status == AudioInputStatus::Failed;
        let alert = (failed && !self.last_input_failed).then(|| {
            let err = self
                .devices
                .inventory
                .input_last_error
                .as_deref()
                .unwrap_or(INPUT_FAILURE);
            format!("Audio input error: {err} · check Devices → Audio")
        });
        self.last_input_failed = failed;
        self.recording.observe(input).or(alert)
    }
}
