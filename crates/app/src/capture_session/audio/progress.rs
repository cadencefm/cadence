//! The controller and frame projections advance the same input clock. A frame
//! can arrive before the corresponding observation reaches the controller.
use super::CaptureSession;
use cadence_core::runtime::{input_duration_seconds, AudioInputTelemetry, CapturePhase};

#[derive(Clone, Copy, Default)]
pub(crate) struct RecordingProgress {
    phase: CapturePhase,
    sample_rate: u32,
    captured_frames: u64,
    dropped_frames: u64,
}

impl RecordingProgress {
    pub(super) fn start(quantized: bool) -> Self {
        Self {
            phase: if quantized {
                CapturePhase::Armed
            } else {
                CapturePhase::Recording
            },
            ..Self::default()
        }
    }

    pub(super) fn finish(&mut self) -> bool {
        if self.phase == CapturePhase::Finishing {
            return false;
        }
        self.phase = CapturePhase::Finishing;
        true
    }

    pub(super) fn including(mut self, input: AudioInputTelemetry) -> Self {
        use CapturePhase::*;
        // Only the recording owner can retire a request. In particular, an
        // earlier callback cannot reopen a gate the musician already stopped.
        self.phase = match (self.phase, input.capture_phase) {
            (Finishing, _) | (_, Finishing) => Finishing,
            (Recording, _) | (_, Recording) => Recording,
            (Armed, _) | (_, Armed) => Armed,
            (Idle, Idle) => Idle,
        };
        if matches!(input.capture_phase, Recording | Finishing) {
            let reported = input.capture_rate();
            if self.sample_rate == 0 && (input.capture_clock.is_some() || input.captured_frames > 0)
            {
                self.sample_rate = reported;
            }
            if reported == 0 || reported == self.sample_rate {
                self.captured_frames = self.captured_frames.max(input.captured_frames);
                self.dropped_frames = self.dropped_frames.max(input.dropped_frames);
            }
        }
        self
    }

    pub(crate) fn phase(self) -> CapturePhase {
        self.phase
    }

    pub(crate) fn sample_rate(self) -> u32 {
        self.sample_rate
    }

    pub(crate) fn captured_frames(self) -> u64 {
        self.captured_frames
    }

    pub(crate) fn dropped_frames(self) -> u64 {
        self.dropped_frames
    }

    pub(crate) fn elapsed_seconds(self) -> f64 {
        input_duration_seconds(self.captured_frames, self.sample_rate)
    }
}

impl CaptureSession {
    /// Fill sparse stream metadata only from an inventory at the same rate.
    pub(crate) fn observed_input(&self, mut input: AudioInputTelemetry) -> AudioInputTelemetry {
        let inventory = &self.devices().inventory;
        if input.sample_rate == 0 {
            input.sample_rate = inventory.active_input_sample_rate;
        }
        if inventory.active_input_sample_rate == input.sample_rate {
            if input.channels == 0 {
                input.channels = inventory.active_input_channels;
            }
            if input.buffer_frames == 0 {
                input.buffer_frames = inventory.active_input_buffer_frames;
            }
        }
        input
    }

    pub(crate) fn recording_progress(&self, input: AudioInputTelemetry) -> RecordingProgress {
        let recording = self.recording();
        let mut progress = if recording.needs_recovery() {
            RecordingProgress::default()
        } else {
            recording.progress().including(input)
        };
        if progress.sample_rate == 0 {
            progress.sample_rate = self.observed_input(input).sample_rate;
        }
        progress
    }
}
