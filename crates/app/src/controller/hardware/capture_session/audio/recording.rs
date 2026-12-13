//! One capture owns its gate, progress and any audio awaiting durable publication.
//! Only the host drains the device. A sealed buffer no longer depends on it.
use super::progress::RecordingProgress;
use super::CaptureSession;
use crate::{
    generation::Generation, App, ConfirmAction, Outcome, RecordingHostCommand, RecordingMode,
    RecordingRequest,
};
use anyhow::{ensure, Context, Result};
use cadence_core::runtime::{AudioInputTelemetry, CaptureClock, CapturePhase};
use cadence_core::sampler::RecordedWavStats;
use std::path::Path;
use std::sync::Arc;

/// Off-thread handoff from a sealed device ring. The buffer moves into the
/// session exactly once and remains there through any number of failed writes.
pub struct CapturedAudio {
    pub frames: Vec<[f32; 2]>,
    pub clock: CaptureClock,
    pub dropped_frames: u64,
    pub start_step: u64,
    pub end_step: u64,
    pub interrupted: bool,
}

/// Identifies one publication attempt, even when the name is unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingWrite(Generation);

struct Active {
    request: Arc<RecordingRequest>,
    dispatched: bool,
    progress: RecordingProgress,
    peaks: Vec<(f32, f32)>,
}

struct Retained {
    request: Arc<RecordingRequest>,
    audio: CapturedAudio,
    ticket: RecordingWrite,
    failure: Option<String>,
}

#[derive(Default)]
enum Recording {
    #[default]
    Idle,
    Active(Active),
    Retained(Box<Retained>),
    Failed(String),
}

#[derive(Default)]
pub struct RecordingState {
    state: Recording,
}

impl RecordingState {
    fn active(&self) -> Option<&Active> {
        match &self.state {
            Recording::Active(active) => Some(active),
            _ => None,
        }
    }

    pub(super) fn progress(&self) -> RecordingProgress {
        self.active()
            .map(|active| active.progress)
            .unwrap_or_default()
    }

    pub fn phase(&self) -> CapturePhase {
        self.progress().phase()
    }

    pub fn active_request(&self) -> Option<&RecordingRequest> {
        self.active().map(|active| active.request.as_ref())
    }

    pub fn captured_frames(&self) -> u64 {
        self.progress().captured_frames()
    }

    pub fn dropped_frames(&self) -> u64 {
        self.progress().dropped_frames()
    }

    pub fn input_sample_rate(&self) -> u32 {
        self.progress().sample_rate()
    }

    pub fn live_peaks(&self) -> &[(f32, f32)] {
        self.active().map_or(&[], |active| &active.peaks)
    }

    pub fn owns(&self, request: &Arc<RecordingRequest>) -> bool {
        self.active()
            .is_some_and(|active| Arc::ptr_eq(&active.request, request))
    }

    pub fn is_active(&self) -> bool {
        self.active().is_some()
    }

    pub fn needs_recovery(&self) -> bool {
        matches!(self.state, Recording::Retained(_))
    }

    pub(crate) fn require_inactive(&self) -> Result<()> {
        ensure!(
            !self.is_active(),
            "Finish or cancel the audio recording first"
        );
        Ok(())
    }

    pub(crate) fn require_released(&self) -> Result<()> {
        self.require_inactive()?;
        ensure!(
            !self.needs_recovery(),
            "Unsaved recording · retry saving or discard the recording first"
        );
        Ok(())
    }

    pub(super) fn failure(&self) -> Option<&str> {
        match &self.state {
            Recording::Failed(message) => Some(message),
            Recording::Retained(held) => held.failure.as_deref(),
            _ => None,
        }
    }

    fn retained(&self, ticket: &RecordingWrite) -> Result<&Retained> {
        match &self.state {
            Recording::Retained(held) if held.ticket == *ticket => Ok(held),
            _ => anyhow::bail!("Recording request expired"),
        }
    }

    pub(crate) fn recovery_notice(&self) -> Option<&'static str> {
        matches!(&self.state, Recording::Retained(held) if held.failure.is_some())
            .then_some("Recording held in memory · use Record Audio to retry")
    }

    fn seal(
        &mut self,
        request: Arc<RecordingRequest>,
        audio: CapturedAudio,
    ) -> Result<RecordingWrite> {
        ensure!(
            self.active()
                .is_some_and(|active| active.dispatched && Arc::ptr_eq(&active.request, &request)),
            "Recording is no longer active"
        );
        ensure!(!audio.frames.is_empty(), "No audio frames captured");
        let ticket = RecordingWrite(Generation::default());
        self.state = Recording::Retained(Box::new(Retained {
            request,
            audio,
            ticket: ticket.clone(),
            failure: None,
        }));
        Ok(ticket)
    }

    fn publish(
        &mut self,
        ticket: &RecordingWrite,
        step_secs: f64,
        write: impl FnOnce(&CapturedAudio, &Path) -> Result<RecordedWavStats>,
    ) -> Result<crate::bounce::SampleLandingSpec> {
        let held = self.retained_mut(ticket)?;
        ensure!(
            held.failure.is_none(),
            "This recording write has already been attempted"
        );
        let stats = write(&held.audio, &held.request.output_path).inspect_err(|error| {
            held.failure = Some(format!("{error:#}"));
        })?;
        let landing = held.request.landing(step_secs, &held.audio, stats);
        // The WAV is durable. Release the buffer before decoding the file for playback.
        self.state = Recording::Idle;
        Ok(landing)
    }

    fn retained_mut(&mut self, ticket: &RecordingWrite) -> Result<&mut Retained> {
        match &mut self.state {
            Recording::Retained(held) if held.ticket == *ticket => Ok(held),
            _ => anyhow::bail!("Recording request expired"),
        }
    }
    fn retry(
        &mut self,
        ticket: &RecordingWrite,
        destination: Option<(String, std::path::PathBuf)>,
    ) -> Result<RecordingWrite> {
        let held = self.retained_mut(ticket)?;
        if let Some((relative, absolute)) = destination {
            let request = Arc::make_mut(&mut held.request);
            request.relative_path = relative;
            request.output_path = absolute;
        }
        held.failure = None;
        held.ticket.0.invalidate();
        Ok(held.ticket.clone())
    }

    fn discard(
        &mut self,
        approved: crate::confirmation::ApprovedReplacement<RecordingWrite>,
    ) -> Result<()> {
        self.retained(approved.plan())?;
        self.state = Recording::Idle;
        Ok(())
    }
    pub(crate) fn pending_write(&self) -> Option<RecordingWrite> {
        match &self.state {
            Recording::Retained(held) => Some(held.ticket.clone()),
            _ => None,
        }
    }

    pub(super) fn stop(&mut self) -> Option<RecordingHostCommand> {
        let Recording::Active(active) = &mut self.state else {
            return None;
        };
        if !active.dispatched {
            self.state = Recording::Idle;
            return None;
        }
        if !active.progress.finish() {
            return None;
        }
        Some(RecordingHostCommand::Stop {
            request: Arc::clone(&active.request),
        })
    }

    pub(super) fn observe(&mut self, input: AudioInputTelemetry) -> Option<String> {
        let Recording::Active(active) = &mut self.state else {
            return None;
        };
        if !active.dispatched {
            return None;
        }
        let before = active.progress.phase();
        active.progress = active.progress.including(input);
        match (before, active.progress.phase()) {
            (CapturePhase::Armed, CapturePhase::Recording) => Some(format!(
                "● Recording {}… · stop transport to finish",
                active.request.rack_name
            )),
            (CapturePhase::Armed | CapturePhase::Recording, CapturePhase::Finishing) => {
                Some("Finalizing audio recording…".into())
            }
            _ => None,
        }
    }
}

impl CaptureSession {
    pub(crate) fn begin_recording(
        &mut self,
        request: RecordingRequest,
    ) -> Result<RecordingHostCommand> {
        self.recording.require_released()?;
        let request = Arc::new(request);
        self.recording.state = Recording::Active(Active {
            request: Arc::clone(&request),
            dispatched: false,
            progress: RecordingProgress::start(request.arm_spec.quantized),
            peaks: Vec::new(),
        });
        Ok(RecordingHostCommand::Arm { request })
    }

    pub(crate) fn stop_recording(&mut self) -> Option<RecordingHostCommand> {
        self.recording.stop()
    }

    pub(crate) fn stop_synced_recording(&mut self) -> Option<RecordingHostCommand> {
        if self.recording.active_request()?.mode == RecordingMode::Free {
            return None;
        }
        self.recording.stop()
    }

    pub(crate) fn cancel_recording(&mut self) -> Option<RecordingHostCommand> {
        let active = self.recording.active()?;
        let command = active.dispatched.then(|| RecordingHostCommand::Cancel {
            request: Arc::clone(&active.request),
        });
        self.recording.state = Recording::Idle;
        command
    }

    fn complete_recording(&mut self, request: &Arc<RecordingRequest>) -> Result<()> {
        ensure!(
            self.recording.owns(request),
            "Recording is no longer active"
        );
        self.recording.state = Recording::Idle;
        Ok(())
    }
}

impl RecordingState {
    fn claim_arm(&mut self, request: &Arc<RecordingRequest>) -> Result<()> {
        let Recording::Active(active) = &mut self.state else {
            anyhow::bail!("Recording request expired")
        };
        ensure!(
            Arc::ptr_eq(request, &active.request)
                && !active.dispatched
                && active.progress.phase() != CapturePhase::Finishing,
            "Recording arm expired or already dispatched"
        );
        active.dispatched = true;
        Ok(())
    }

    fn update_peaks(&mut self, request: &Arc<RecordingRequest>, peaks: Vec<(f32, f32)>) {
        if let Recording::Active(active) = &mut self.state {
            if active.dispatched && Arc::ptr_eq(request, &active.request) {
                active.peaks = peaks;
            }
        }
    }
}

impl App {
    /// The hardware gate may be opened only once for each arm.
    pub fn claim_recording_arm(&mut self, request: &Arc<RecordingRequest>) -> Result<()> {
        self.hardware.capture.recording.claim_arm(request)
    }

    pub fn set_recording_preview_peaks(
        &mut self,
        request: &Arc<RecordingRequest>,
        peaks: Vec<(f32, f32)>,
    ) {
        self.hardware.capture.recording.update_peaks(request, peaks);
    }

    pub fn disarm_recording(&mut self, request: &Arc<RecordingRequest>) {
        if self.hardware.capture.complete_recording(request).is_ok() {
            self.set_status("Recording stopped before input began");
        }
    }

    pub fn recording_for_exit(&mut self) -> Result<Option<RecordingWrite>> {
        let Some(ticket) = self.recording().pending_write() else {
            return Ok(None);
        };
        if self.recording().retained(&ticket)?.failure.is_some() {
            return Ok(self.retry_recording(&ticket)?.recording_write);
        }
        Ok(Some(ticket))
    }

    /// Hand off drained input before attempting any fallible file operation.
    pub fn seal_recording(
        &mut self,
        request: Arc<RecordingRequest>,
        audio: CapturedAudio,
    ) -> Result<RecordingWrite> {
        self.hardware.capture.recording.seal(request, audio)
    }
    /// The host borrows samples only during a current, exclusive publication.
    /// No file error or delayed response can consume a different performance.
    pub fn publish_recording(
        &mut self,
        ticket: &RecordingWrite,
        write: impl FnOnce(&CapturedAudio, &Path) -> Result<RecordedWavStats>,
    ) -> Result<Outcome> {
        let io = self.io.as_ref();
        let project = self.playback.document().current_save_path();
        let result = self.hardware.capture.recording.publish(
            ticket,
            self.document().compiled().step_seconds(),
            |audio, path| {
                io.check_generated_output(path, project)?;
                write(audio, path)
            },
        );
        let landing = match result {
            Ok(written) => written,
            Err(error) => {
                if self.recording().pending_write().as_ref() == Some(ticket) {
                    self.clear_status();
                    self.offer_recording_recovery();
                }
                return Err(error);
            }
        };
        let path = landing.output_path.clone();
        let result = self
            .land_recorded_sample(landing)
            .with_context(|| format!("WAV saved at {}", path.display()));
        if let Err(error) = &result {
            self.report_recording_error(format!("{error:#}"));
        }
        result
    }

    pub(crate) fn offer_recording_recovery(&mut self) -> bool {
        let Some(ticket) = self.recording().pending_write() else {
            return false;
        };
        self.open_confirm_overlay(ConfirmAction::RecoverRecording(ticket));
        true
    }

    pub(crate) fn discard_recording(
        &mut self,
        approved: crate::confirmation::ApprovedReplacement<RecordingWrite>,
    ) -> Result<Outcome> {
        self.hardware.capture.recording.discard(approved)?;
        self.set_status("Discarded unsaved audio recording");
        Ok(Outcome::default())
    }

    pub(crate) fn retry_recording(&mut self, ticket: &RecordingWrite) -> Result<Outcome> {
        let held = self.recording().retained(ticket)?;
        let request = &held.request;
        let destination = if self.io.exists(&request.output_path) {
            Some(self.recording_paths(&request.rack_name)?)
        } else {
            None
        };
        let retry = self.hardware.capture.recording.retry(ticket, destination)?;
        if matches!(self.overlays().confirm(), Some(ConfirmAction::RecoverRecording(previous)) if previous == ticket)
        {
            self.cancel_confirmation();
        }
        self.set_status("Saving retained recording…");
        Ok(Outcome {
            recording_write: Some(retry),
            ..Outcome::default()
        })
    }

    pub fn reject_capture(&mut self, request: &Arc<RecordingRequest>, reason: impl Into<String>) {
        if self.recording().owns(request) {
            self.hardware.capture.recording.state = Recording::Idle;
            self.report_recording_error(reason.into());
        }
    }

    pub(crate) fn report_recording_error(&mut self, message: String) {
        if !self.recording().is_active() && !self.recording().needs_recovery() {
            self.hardware.capture.recording.state =
                Recording::Failed(format!("Audio recording failed: {message}"));
            self.clear_status();
        }
    }
}
