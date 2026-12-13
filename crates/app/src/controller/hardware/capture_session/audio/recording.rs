//! One capture owns its gate, progress and any audio awaiting durable publication.
//! Only the host drains the device. A sealed buffer no longer depends on it.
use super::progress::RecordingProgress;
use super::CaptureSession;
use crate::{generation::Generation, RecordingHostCommand, RecordingMode, RecordingRequest};
use anyhow::{ensure, Result};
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

    fn retained_mut(&mut self, ticket: &RecordingWrite) -> Result<&mut Retained> {
        match &mut self.state {
            Recording::Retained(held) if held.ticket == *ticket => Ok(held),
            _ => anyhow::bail!("Recording request expired"),
        }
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
    pub(in crate::controller::hardware) fn reserve_recording(&mut self) -> Result<Arm<'_>> {
        self.recording.require_released()?;
        Ok(Arm(&mut self.recording))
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
}

/// Host access to one capture. An input driver can acknowledge an arm,
/// report peaks and seal a buffer. Only the session can create another arm,
/// publish the sealed audio, retry it or authorize discard.
pub struct RecordingInput<'a> {
    recording: &'a mut RecordingState,
}

impl<'a> RecordingInput<'a> {
    pub(in crate::controller::hardware) fn bind(capture: &'a mut CaptureSession) -> Self {
        Self {
            recording: &mut capture.recording,
        }
    }

    pub fn claim(&mut self, request: &Arc<RecordingRequest>) -> Result<()> {
        let Recording::Active(active) = &mut self.recording.state else {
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

    pub fn update_peaks(&mut self, request: &Arc<RecordingRequest>, peaks: Vec<(f32, f32)>) {
        if let Recording::Active(active) = &mut self.recording.state {
            if active.dispatched && Arc::ptr_eq(request, &active.request) {
                active.peaks = peaks;
            }
        }
    }

    pub fn seal(
        &mut self,
        request: Arc<RecordingRequest>,
        audio: CapturedAudio,
    ) -> Result<RecordingWrite> {
        ensure!(
            self.recording
                .active()
                .is_some_and(|active| active.dispatched && Arc::ptr_eq(&active.request, &request)),
            "Recording is no longer active"
        );
        ensure!(!audio.frames.is_empty(), "No audio frames captured");
        let ticket = RecordingWrite(Generation::default());
        self.recording.state = Recording::Retained(Box::new(Retained {
            request,
            audio,
            ticket: ticket.clone(),
            failure: None,
        }));
        Ok(ticket)
    }

    pub(in crate::controller) fn disarm(&mut self, request: &Arc<RecordingRequest>) -> bool {
        if !self.recording.owns(request) {
            return false;
        }
        self.recording.state = Recording::Idle;
        true
    }

    pub(in crate::controller) fn fail(&mut self, message: String) -> bool {
        if self.recording.is_active() || self.recording.needs_recovery() {
            return false;
        }
        self.recording.state = Recording::Failed(format!("Audio recording failed: {message}"));
        true
    }

    pub(in crate::controller) fn retry(
        &mut self,
        ticket: &RecordingWrite,
        document: &crate::DurableDocument<'_>,
    ) -> Result<RecordingWrite> {
        let request = &self.recording.retained(ticket)?.request;
        let destination =
            document.retry_recording_path(&request.output_path, &request.rack_name)?;
        let held = self.recording.retained_mut(ticket)?;
        if let Some((relative, absolute)) = destination {
            let request = Arc::make_mut(&mut held.request);
            request.relative_path = relative;
            request.output_path = absolute;
        }
        held.failure = None;
        held.ticket.0.invalidate();
        Ok(held.ticket.clone())
    }

    pub(in crate::controller) fn discard(
        &mut self,
        approved: crate::confirmation::ApprovedReplacement<RecordingWrite>,
    ) -> Result<()> {
        self.recording.retained(approved.plan())?;
        self.recording.state = Recording::Idle;
        Ok(())
    }

    /// Hand off an immutable buffer. No host callback receives a session or
    /// decides which recording to release after publication.
    pub(in crate::controller) fn publish(
        &mut self,
        ticket: &RecordingWrite,
        document: &crate::DurableDocument<'_>,
        write: impl FnOnce(&CapturedAudio, &Path) -> Result<RecordedWavStats>,
    ) -> Result<crate::bounce::SampleLandingSpec> {
        let held = self.recording.retained_mut(ticket)?;
        ensure!(
            held.failure.is_none(),
            "This recording write has already been attempted"
        );
        let path = &held.request.output_path;
        let stats = document
            .check_generated_output(path)
            .and_then(|()| write(&held.audio, path))
            .inspect_err(|error| held.failure = Some(format!("{error:#}")))?;
        let landing = held
            .request
            .landing(document.score().step_seconds(), &held.audio, stats);
        self.recording.state = Recording::Idle;
        Ok(landing)
    }
}

pub(in crate::controller) struct Arm<'a>(&'a mut RecordingState);

impl Arm<'_> {
    /// The exclusive reservation prevents a second arm between validation
    /// and a successful transport cue. Dropping it leaves the input idle.
    pub(in crate::controller) fn commit(self, request: RecordingRequest) -> RecordingHostCommand {
        let request = Arc::new(request);
        self.0.state = Recording::Active(Active {
            request: Arc::clone(&request),
            dispatched: false,
            progress: RecordingProgress::start(request.arm_spec.quantized),
            peaks: Vec::new(),
        });
        RecordingHostCommand::Arm { request }
    }
}
