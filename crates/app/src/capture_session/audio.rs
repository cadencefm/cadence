//! Device focus, edge-triggered health alerts and hardware recording transitions.
use super::CaptureSession;
use crate::{
    AudioDeckRow, AudioDevicesState, DevicesTab, RecordingHostCommand, RecordingMode,
    RecordingRequest, RecordingState,
};
use cadence_core::runtime::{
    AudioHealth, AudioInputStatus, AudioInputTelemetry, AudioInventory, CapturePhase,
};
use std::sync::Arc;

const OUTPUT_FAILURE: &str =
    "Audio stream error — open Devices · Audio to restart or switch output";
const INPUT_FAILURE: &str = "check microphone permissions or reconnect device";

impl CaptureSession {
    pub(crate) fn fail_recording(&mut self, message: String) {
        self.reset_recording();
        self.recording_failure = Some(format!("Audio recording failed: {message}"));
    }

    pub(crate) fn active_fault(&self) -> Option<&str> {
        let devices = &self.devices;
        self.recording_failure
            .as_deref()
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
                self.recording.last_input_failed.then_some(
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
        self.recording.last_input_failed = false;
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
        self.recording.is_active().then(|| {
            self.recording.reset();
            RecordingHostCommand::Cancel
        })
    }

    pub(crate) fn update_recording_peaks(&mut self, peaks: Vec<(f32, f32)>) {
        self.recording.live_peaks = peaks;
    }

    pub(crate) fn begin_recording(&mut self, request: RecordingRequest) -> RecordingHostCommand {
        self.recording_failure = None;
        self.recording.reset();
        self.recording.phase = if request.arm_spec.quantized {
            CapturePhase::Armed
        } else {
            CapturePhase::Recording
        };
        let request = Arc::new(request);
        self.recording.active_request = Some(Arc::clone(&request));
        RecordingHostCommand::Arm { request }
    }

    pub(crate) fn complete_recording(
        &mut self,
        request: &Arc<RecordingRequest>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.recording.owns(request),
            "Recording is no longer active"
        );
        self.reset_recording();
        Ok(())
    }

    pub(crate) fn finish_recording(&mut self) -> RecordingHostCommand {
        self.recording.phase = CapturePhase::Finishing;
        RecordingHostCommand::Stop
    }

    pub(crate) fn reset_recording(&mut self) {
        self.recording.reset();
    }

    pub(crate) fn stop_synced_recording(&mut self) -> Option<RecordingHostCommand> {
        if self.recording.active_request.as_ref()?.mode == RecordingMode::Free {
            return None;
        }
        match self.recording.phase {
            CapturePhase::Armed => {
                self.recording.reset();
                Some(RecordingHostCommand::Cancel)
            }
            CapturePhase::Recording => Some(self.finish_recording()),
            CapturePhase::Idle | CapturePhase::Finishing => None,
        }
    }

    /// The rate the input runs at: what it reports now, or else what it last reported.
    /// The output can run at another rate, so it never stands in for this one.
    pub(crate) fn input_sample_rate(&self, input: AudioInputTelemetry) -> u32 {
        [
            input.sample_rate,
            self.recording.input_sample_rate,
            self.devices.inventory.active_input_sample_rate,
        ]
        .into_iter()
        .find(|&rate| rate > 0)
        .unwrap_or(0)
    }

    /// How long the recording under way has run, counted in the input's own frames.
    pub(crate) fn recorded_seconds(&self, input: AudioInputTelemetry) -> f64 {
        match self.input_sample_rate(input) {
            0 => 0.0,
            rate => {
                let frames = self.recording.captured_frames.max(input.captured_frames);
                frames as f64 / f64::from(rate)
            }
        }
    }

    pub(crate) fn observe_input(&mut self, input: AudioInputTelemetry) -> Option<String> {
        let rec = &mut self.recording;
        if input.sample_rate > 0 {
            rec.input_sample_rate = input.sample_rate;
        }
        let failed = input.status == AudioInputStatus::Failed;
        let alert = (failed && !rec.last_input_failed).then(|| {
            let err = self
                .devices
                .inventory
                .input_last_error
                .as_deref()
                .unwrap_or(INPUT_FAILURE);
            format!("Audio input error: {err} · check Devices → Audio")
        });
        rec.last_input_failed = failed;
        let Some(request) = &rec.active_request else {
            rec.phase = CapturePhase::Idle;
            return alert;
        };
        rec.captured_frames = input.captured_frames;
        rec.dropped_frames = input.dropped_frames;
        match (rec.phase, input.capture_phase) {
            (CapturePhase::Armed, CapturePhase::Recording) => {
                rec.phase = CapturePhase::Recording;
                Some(format!(
                    "● Recording {}… · stop transport to finish",
                    request.rack_name
                ))
            }
            (CapturePhase::Recording, CapturePhase::Finishing) => {
                rec.phase = CapturePhase::Finishing;
                Some("Finalizing audio recording…".into())
            }
            _ => alert,
        }
    }
}
