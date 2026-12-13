//! Drain input off the audio thread, then transfer the sealed buffer to the session.
use anyhow::{ensure, Context, Result};
use cadence_app::{
    App, CapturedAudio, Outcome, RecordingHostCommand, RecordingRequest, RecordingWrite,
};
use cadence_core::dsp::LivePeakRecorder;
use cadence_core::runtime::{AudioInputStatus, AudioInputTelemetry, CapturePhase};
use cadence_engine::audio::{finalize_recording_wav, AudioRuntime};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_RECORDING_SECONDS: usize = 15 * 60;
const FINISHING_TIMEOUT: Duration = Duration::from_millis(450);
const LIVE_PEAK_BINS: usize = 512;
const INITIAL_PEAK_FRAMES_PER_BIN: usize = 128;

struct ActiveRecording {
    request: Arc<RecordingRequest>,
    frames: Vec<[f32; 2]>,
    peak_tracker: LivePeakRecorder,
    dropped_frames: u64,
    finishing_since: Option<Instant>,
    interrupted: bool,
}

impl ActiveRecording {
    fn drain(&mut self, audio: &AudioRuntime, input: AudioInputTelemetry) -> usize {
        // The producer publishes its clock before any frames. A racing first
        // block can wait for the next drain without guessing its sample rate.
        let Some(clock) = input.capture_clock else {
            return 0;
        };
        let limit = (clock.sample_rate() as usize).saturating_mul(MAX_RECORDING_SECONDS);
        let before = self.frames.len();
        let remaining = limit.saturating_sub(before);
        let (count, dropped) = audio.drain_capture_frames(&mut self.frames, remaining);
        self.dropped_frames = self.dropped_frames.saturating_add(dropped);
        if self.frames.len() >= limit && input.capture_phase != CapturePhase::Idle {
            self.interrupted = true;
            audio.force_seal_capture();
        }
        if count != 0 {
            self.peak_tracker.push_stereo(&self.frames[before..]);
        }
        count
    }

    fn should_seal(&mut self, audio: &AudioRuntime, input: AudioInputTelemetry) -> bool {
        if input.capture_phase == CapturePhase::Idle {
            return false;
        }
        if audio.is_failed() || input.status == AudioInputStatus::Failed {
            self.interrupted = true;
            return true;
        }
        if input.capture_phase != CapturePhase::Finishing {
            return false;
        }
        let started = self.finishing_since.get_or_insert_with(Instant::now);
        if input.status != AudioInputStatus::Running || started.elapsed() >= FINISHING_TIMEOUT {
            self.interrupted = true;
            return true;
        }
        false
    }

    fn seal(
        mut self,
        app: &mut App,
        audio: &mut AudioRuntime,
        input: AudioInputTelemetry,
    ) -> Result<RecordingWrite> {
        self.drain(audio, input);
        self.dropped_frames = self
            .dropped_frames
            .saturating_add(audio.discard_capture_remainder());
        let interrupted = self.interrupted || input.capture_interrupted;
        ensure!(
            !self.frames.is_empty(),
            if interrupted {
                "Audio input interrupted before capture"
            } else {
                "No audio frames captured. Check the input in Devices."
            }
        );
        let clock = input
            .capture_clock
            .context("Captured audio has no input clock")?;
        app.recording_input().seal(
            self.request,
            CapturedAudio {
                frames: self.frames,
                clock,
                dropped_frames: self.dropped_frames,
                start_step: input.capture_start_step,
                end_step: input.capture_end_step,
                interrupted,
            },
        )
    }
}

pub(super) fn publish(app: &mut App, ticket: &RecordingWrite) -> Result<Outcome> {
    app.publish_recording(ticket, |capture, path| {
        finalize_recording_wav(
            &capture.frames,
            capture.clock.sample_rate(),
            capture.clock.trim_frames(),
            path,
        )
    })
}

#[derive(Default)]
pub struct HostRecorder {
    active: Option<ActiveRecording>,
}

impl HostRecorder {
    /// Only hardware work needs polling. Failed writes wait for an explicit decision.
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    fn current(&mut self, request: &Arc<RecordingRequest>) -> Result<&mut ActiveRecording> {
        self.active
            .as_mut()
            .filter(|active| Arc::ptr_eq(&active.request, request))
            .context("Recording command expired")
    }

    pub fn handle_command(
        &mut self,
        cmd: &RecordingHostCommand,
        audio: &mut AudioRuntime,
    ) -> Result<()> {
        match cmd {
            RecordingHostCommand::Arm { request } => {
                ensure!(!self.is_active(), "A capture already owns the audio input");
                audio.arm_capture(request.arm_spec)?;
                self.active = Some(ActiveRecording {
                    request: Arc::clone(request),
                    frames: Vec::new(),
                    peak_tracker: LivePeakRecorder::new(
                        LIVE_PEAK_BINS,
                        INITIAL_PEAK_FRAMES_PER_BIN,
                    ),
                    dropped_frames: 0,
                    finishing_since: None,
                    interrupted: false,
                });
            }
            RecordingHostCommand::Stop { request } => {
                let active = self.current(request)?;
                if audio.stop_capture() == CapturePhase::Finishing {
                    active.finishing_since.get_or_insert_with(Instant::now);
                }
            }
            RecordingHostCommand::Cancel { request } => {
                self.current(request)?;
                audio.cancel_capture();
                self.active = None;
            }
        }
        Ok(())
    }

    /// The engine may still be publishing its final callback after a stop.
    /// Observe Idle before the last drain and transfer ownership exactly once.
    pub fn poll(&mut self, app: &mut App, audio: &mut AudioRuntime) -> (bool, Option<Outcome>) {
        let Some(active) = self.active.as_mut() else {
            return (false, None);
        };
        if !app.recording().owns(&active.request) {
            audio.cancel_capture();
            self.active = None;
            return (true, None);
        }
        let input = audio.input_telemetry();
        let drained = active.drain(audio, input);
        if drained != 0 {
            app.recording_input()
                .update_peaks(&active.request, active.peak_tracker.snapshot_peaks());
        }
        if active.should_seal(audio, input) {
            audio.force_seal_capture();
        }
        let final_input = audio.input_telemetry();
        if final_input.capture_phase != CapturePhase::Idle {
            return (drained != 0, None);
        }
        let Some(finished) = self.active.take() else {
            return (false, None);
        };
        let request = Arc::clone(&finished.request);
        if final_input.capture_clock.is_none()
            && !final_input.capture_interrupted
            && !finished.interrupted
        {
            app.disarm_recording(&request);
            return (true, None);
        }
        match finished.seal(app, audio, final_input) {
            Ok(ticket) => (
                true,
                Some(Outcome {
                    recording_write: Some(ticket),
                    ..Outcome::default()
                }),
            ),
            Err(err) => {
                app.reject_capture(&request, format!("{err:#}"));
                (true, None)
            }
        }
    }

    /// A forced window shutdown may bypass the ordinary session quit guard.
    /// Preserve any completed sound even when there is no editor left to refresh.
    pub fn finish_on_exit(&mut self, app: &mut App, audio: &mut AudioRuntime) -> Result<()> {
        if self.is_active() {
            audio.force_seal_capture();
            let deadline = Instant::now() + FINISHING_TIMEOUT;
            while self.is_active() {
                let (_, outcome) = self.poll(app, audio);
                if let Some(ticket) = outcome.and_then(|out| out.recording_write) {
                    publish(app, &ticket)?;
                    return Ok(());
                }
                ensure!(
                    Instant::now() < deadline,
                    "Timed out waiting for the recording input to seal"
                );
                std::thread::yield_now();
            }
        }
        if let Some(ticket) = app.recording_for_exit()? {
            publish(app, &ticket)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{apply_outcome_with_hooks, OutcomeHooks};
    use cadence_core::material::Project;
    use cadence_core::sampler::SampleLibrary;
    use std::time::{Duration, Instant};

    struct TestRecorderHooks {
        recorder: HostRecorder,
    }

    impl OutcomeHooks for TestRecorderHooks {
        fn handle_recording(
            &mut self,
            audio: &mut AudioRuntime,
            cmd: &RecordingHostCommand,
        ) -> Result<()> {
            self.recorder.handle_command(cmd, audio)
        }
    }

    #[test]
    fn host_recorder_preserves_step_zero_bar_one_beat_one_punch_in_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let project_path = dir.path().join("step0.json");
        let mut project = Project::empty();
        project.bpm = cadence_core::domain::Bpm::new(240.0).unwrap();
        let lib = SampleLibrary::from_roots(&[], Some(&project_path));
        let mut app = App::with_host_io(
            project,
            cadence_core::mixer::LiveFlags::default(),
            cadence_app::DocumentPath::Opened(project_path),
            lib,
            crate::host::FormatsHostIo::default_os(),
        )
        .unwrap();
        let mut engine = AudioRuntime::start_with_samples(
            app.playback().audio_score().clone(),
            app.assets().resolved().bank(),
            true,
        )
        .unwrap();
        let mut hooks = TestRecorderHooks {
            recorder: HostRecorder::default(),
        };

        let cfg_out = app
            .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
                device: cadence_app::AudioInputDeviceChoice::Named("Synthetic Mic".into()),
                mode: None,
                latency_ms: Some(0.0),
                monitor: None,
            })
            .unwrap();
        apply_outcome_with_hooks(&mut app, Some(&mut engine), &cfg_out, &mut hooks).unwrap();

        let chunk = vec![[0.35_f32, -0.35_f32]; 512];
        engine.inject_input_frames(&chunk, 48_000);
        let _ = app.observe_snapshot(&engine.snapshot());

        // Seek explicitly to step 0 (Bar 1 Beat 1) while stopped, then arm quantized 1-bar capture.
        let arm_out = app
            .hardware(cadence_app::HardwareOp::StartAudioRecord(
                cadence_app::StartRecordingOpts {
                    mode: None,
                    target: None,
                    place_in_arrange: Some(true),
                    bars: Some(1),
                    name: Some("StepZeroClip".into()),
                },
            ))
            .unwrap();
        if let Some(RecordingHostCommand::Arm { request }) = &arm_out.recording_command {
            assert_eq!(request.punch_in_abs_step, 0);
            assert_eq!(request.punch_in_song_step, 0);
        } else {
            panic!("expected Arm command");
        }
        apply_outcome_with_hooks(&mut app, Some(&mut engine), &arm_out, &mut hooks).unwrap();
        assert!(hooks.recorder.is_active());

        let deadline = Instant::now() + Duration::from_secs(4);
        while hooks.recorder.is_active() && Instant::now() < deadline {
            engine.inject_input_frames(&chunk, 48_000);
            let _ = app.observe_snapshot(&engine.snapshot());
            if let (_, Some(follow_up)) = hooks.recorder.poll(&mut app, &mut engine) {
                apply_outcome_with_hooks(&mut app, Some(&mut engine), &follow_up, &mut hooks)
                    .unwrap();
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        engine.shutdown();

        assert!(
            !hooks.recorder.is_active(),
            "step-0 capture must finalize within timeout"
        );
        let lane = app
            .document()
            .project()
            .lanes
            .iter()
            .find(|l| l.name == "StepZeroClip")
            .expect("StepZeroClip lane created");
        assert_eq!(lane.placements.len(), 1);
        assert_eq!(
            lane.placements[0].start_step, 0,
            "step-0 punch-in placement must land at step 0 (Bar 1 Beat 1)"
        );
    }
}
