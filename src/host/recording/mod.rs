//! Off-RT host audio input capture (`HostRecorder`) and `.take.jsonl` performance
//! journal tracker (`HostTakeRecorder`) bridging `AudioRuntime` and `cadence_app::App`.

mod takes;

pub use takes::{replay_take_into_app, HostTakeRecorder};

use anyhow::{Context, Result};
use cadence_app::{Action, App, AppOutcome};
use cadence_core::dsp::LivePeakRecorder;
use cadence_core::graph::{InPort, NodeBody, OutPort, WirePayload};
use cadence_core::rack::SamplerModule;
use cadence_core::runtime::{
    AudioInputStatus, CaptureArmSpec, CapturePhase, MIN_AUDIO_SAMPLE_RATE_HZ,
};
use cadence_core::sampler::PEAK_BINS;
use cadence_engine::audio::{finalize_recording_wav, AudioRuntime};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Upper bound on in-memory recording capture length (15 minutes at any sample rate).
const MAX_RECORDING_SECONDS: usize = 15 * 60;
/// Initial pre-allocated recording buffer duration in seconds.
const INITIAL_RECORDING_BUFFER_SECONDS: usize = 4;
/// Maximum time to wait in `CapturePhase::Finishing` for post-punch-out tail frames
/// before force-sealing (guards against disconnected or silent input streams).
const FINISHING_TIMEOUT: Duration = Duration::from_millis(450);
const INITIAL_PEAK_FRAMES_PER_BIN: usize = 128;

static RECORDING_COUNTER: AtomicU64 = AtomicU64::new(0);

struct ActiveRecording {
    output_path: PathBuf,
    locator: String,
    quantized: bool,
    frames: Vec<[f32; 2]>,
    peak_tracker: LivePeakRecorder,
    dropped_frames: u64,
    sample_rate: u32,
    seen_recording: bool,
    finishing_since: Option<Instant>,
}

/// Host-side session audio recorder draining `AudioRuntime`'s lock-free SPSC capture ring
/// off-RT, applying round-trip latency compensation, writing atomic 24-bit WAV files, and
/// attaching recorded clips into [`App`] via typed [`Action`]s.
#[derive(Default)]
pub struct HostRecorder {
    session_dir: Option<PathBuf>,
    active: Option<ActiveRecording>,
    last_preview_peaks: Vec<(f32, f32)>,
}

impl HostRecorder {
    pub fn with_session_dir(session_dir: Option<PathBuf>) -> Self {
        Self {
            session_dir,
            active: None,
            last_preview_peaks: Vec::new(),
        }
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[inline]
    pub fn preview_peaks(&self) -> &[(f32, f32)] {
        &self.last_preview_peaks
    }

    fn allocate_recording_target(&self, app: &App) -> (PathBuf, String) {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let seq = RECORDING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let filename = format!("rec-{ms}-{seq:04}.wav");

        if let Some(proj_dir) = app
            .project_path()
            .and_then(Path::parent)
            .filter(|p| !p.as_os_str().is_empty())
        {
            let full = proj_dir.join("recordings").join(&filename);
            let locator = format!("./recordings/{filename}");
            return (full, locator);
        }
        let base = self
            .session_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("cadence-recordings"));
        let full = base.join("recordings").join(&filename);
        let locator = full.to_string_lossy().into_owned();
        (full, locator)
    }

    /// Arm (`armed = true`) or stop (`armed = false`) lock-free audio input capture.
    pub fn set_armed(&mut self, armed: bool, app: &App, audio: &mut AudioRuntime) -> Result<()> {
        if armed {
            let snap = audio.snapshot();
            let inp = snap.input;
            let sr = if inp.sample_rate > 0 {
                inp.sample_rate
            } else {
                audio.sample_rate()
            };
            let tail_frames = inp
                .round_trip_latency_frames(
                    snap.health,
                    snap.sample_rate,
                    app.config().audio_input_latency_ms,
                )
                .max(0) as u32;
            let quantized = snap.playing;
            audio.arm_capture(CaptureArmSpec {
                quantized,
                punch_in_step: snap.next_step,
                punch_out_step: None,
                tail_frames,
            })?;
            let (output_path, locator) = self.allocate_recording_target(app);
            self.last_preview_peaks.clear();
            self.active = Some(ActiveRecording {
                output_path,
                locator,
                quantized,
                frames: Vec::with_capacity(
                    (sr as usize).saturating_mul(INITIAL_RECORDING_BUFFER_SECONDS),
                ),
                peak_tracker: LivePeakRecorder::new(PEAK_BINS, INITIAL_PEAK_FRAMES_PER_BIN),
                dropped_frames: 0,
                sample_rate: sr,
                seen_recording: !quantized && inp.status == AudioInputStatus::Running,
                finishing_since: None,
            });
            Ok(())
        } else {
            let next_phase = audio.stop_capture();
            if let Some(rec) = self.active.as_mut() {
                if next_phase == CapturePhase::Idle
                    && !rec.seen_recording
                    && rec.frames.is_empty()
                    && audio.input_telemetry().captured_frames == 0
                {
                    self.active = None;
                } else if rec.finishing_since.is_none() {
                    rec.finishing_since = Some(Instant::now());
                }
            }
            Ok(())
        }
    }

    /// Cancel any armed or active audio capture immediately without writing to disk.
    pub fn cancel(&mut self, audio: &mut AudioRuntime) {
        audio.cancel_capture();
        self.active = None;
    }

    /// Drain newly captured audio frames off-RT and, once capture seals, write the
    /// latency-compensated 24-bit WAV and attach it to `app` via typed [`Action`]s.
    pub fn poll(&mut self, app: &mut App, audio: &mut AudioRuntime) -> Result<Option<AppOutcome>> {
        let Some(rec) = self.active.as_mut() else {
            return Ok(None);
        };

        let snap = audio.snapshot();
        let inp = snap.input;
        if inp.sample_rate > 0 {
            rec.sample_rate = inp.sample_rate;
        }
        let sr = rec.sample_rate.max(MIN_AUDIO_SAMPLE_RATE_HZ);
        let max_frames = (sr as usize).saturating_mul(MAX_RECORDING_SECONDS);
        let prev_len = rec.frames.len();
        let remaining_cap = max_frames.saturating_sub(prev_len);
        let (drained, dropped) = if remaining_cap > 0 {
            audio.drain_capture_frames(&mut rec.frames, remaining_cap)
        } else {
            (0, 0)
        };
        rec.dropped_frames = rec.dropped_frames.saturating_add(dropped);
        if drained > 0 {
            rec.peak_tracker.push_stereo(&rec.frames[prev_len..]);
            self.last_preview_peaks = rec.peak_tracker.snapshot_peaks();
            rec.seen_recording = true;
        } else if matches!(
            inp.capture_phase,
            CapturePhase::Recording | CapturePhase::Finishing
        ) && inp.status == AudioInputStatus::Running
        {
            rec.seen_recording = true;
        }

        if rec.frames.len() >= max_frames
            && matches!(
                inp.capture_phase,
                CapturePhase::Recording | CapturePhase::Finishing
            )
        {
            audio.force_seal_capture();
        }

        let phase_now = if inp.capture_phase == CapturePhase::Finishing {
            let started = *rec.finishing_since.get_or_insert_with(Instant::now);
            if inp.status != AudioInputStatus::Running || started.elapsed() >= FINISHING_TIMEOUT {
                audio.force_seal_capture();
                CapturePhase::Idle
            } else {
                CapturePhase::Finishing
            }
        } else {
            inp.capture_phase
        };

        let should_finalize = phase_now == CapturePhase::Idle
            && (rec.seen_recording || rec.finishing_since.is_some() || !rec.frames.is_empty());
        if !should_finalize {
            return Ok(None);
        }

        let rem = max_frames.saturating_sub(rec.frames.len());
        if rem > 0 {
            let (_, more_dropped) = audio.drain_capture_frames(&mut rec.frames, rem);
            rec.dropped_frames = rec.dropped_frames.saturating_add(more_dropped);
        }
        let Some(finished) = self.active.take() else {
            return Ok(None);
        };
        let final_snap = audio.snapshot();
        let final_inp = final_snap.input;

        if finished.frames.is_empty() {
            app.set_record_armed_from_host(false);
            if final_inp.status == AudioInputStatus::Running {
                app.set_status(
                    "Recording stopped with zero audio frames (check Audio Input in Settings)",
                );
            }
            return Ok(None);
        }

        let final_sr = finished.sample_rate.max(MIN_AUDIO_SAMPLE_RATE_HZ);
        let trim_frames = if finished.quantized {
            final_inp.round_trip_latency_frames(
                final_snap.health,
                final_snap.sample_rate,
                app.config().audio_input_latency_ms,
            )
        } else {
            0
        };

        let stats = finalize_recording_wav(
            &finished.frames,
            final_sr,
            trim_frames,
            &finished.output_path,
        )
        .with_context(|| format!("Finalizing recorded WAV {}", finished.output_path.display()))?;

        app.set_record_armed_from_host(false);
        let outcome = attach_recorded_sample_to_app(app, &finished.locator)?;
        let peak_db = stats.peak_left_db.max(stats.peak_right_db);
        app.set_status(format!(
            "Recorded {:.2}s ({peak_db:.1} dBFS) -> {}",
            stats.duration_sec,
            finished.output_path.display()
        ));
        Ok(Some(outcome))
    }
}

fn attach_recorded_sample_to_app(app: &mut App, locator: &str) -> Result<AppOutcome> {
    let existing_sampler = app
        .nav()
        .focus
        .as_node()
        .filter(|&nid| {
            matches!(
                app.project().graph.node(nid).map(|n| &n.body),
                Some(NodeBody::Sampler(_))
            )
        })
        .or_else(|| {
            let cid = app.nav().center_id;
            matches!(
                app.project().graph.node(cid).map(|n| &n.body),
                Some(NodeBody::Sampler(_))
            )
            .then_some(cid)
        });

    if let Some(smp_nid) = existing_sampler {
        return app.apply(Action::LoadSample {
            node: smp_nid,
            path: locator.to_string(),
        });
    }

    let master_id = app
        .project()
        .graph
        .master_bus_id()
        .context("Project missing Master bus for recorded Sampler")?;
    let mut created = app.apply(Action::CreateNode {
        name: "Recorded Audio".into(),
        body: NodeBody::Sampler(SamplerModule::default()),
        group: None,
    })?;
    if let Some(smp_nid) = created.created_node {
        let wired = app.apply(Action::ConnectWire {
            from: (smp_nid, OutPort::Out),
            to: (master_id, InPort::AudioIn),
            payload: WirePayload::signal_default(),
        })?;
        created.merge(wired);
        let loaded = app.apply(Action::LoadSample {
            node: smp_nid,
            path: locator.to_string(),
        })?;
        created.merge(loaded);
        app.commit_center(smp_nid);
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::CoreHostIo;
    use cadence_core::graph::Project;
    use std::sync::Arc;

    #[test]
    fn host_recorder_captures_injected_input_and_attaches_sampler_via_action() {
        let dir = tempfile::tempdir().unwrap();
        let proj_path = dir.path().join("session.json");
        let mut app = App::from_project(Project::new("Rec Test"), Arc::new(CoreHostIo));
        app.set_project_path(Some(proj_path));
        let mut audio = AudioRuntime::start_graph(app.project(), true).unwrap();
        let mut recorder = HostRecorder::default();

        recorder.set_armed(true, &app, &mut audio).unwrap();
        assert!(recorder.is_active());

        let frames: Vec<[f32; 2]> = (0..1200)
            .map(|i| {
                let s = ((i as f32) * 0.1).sin() * 0.5;
                [s, -s]
            })
            .collect();
        audio.inject_input_frames(&frames, 48_000);
        assert!(recorder.poll(&mut app, &mut audio).unwrap().is_none());

        recorder.set_armed(false, &app, &mut audio).unwrap();
        let out = recorder
            .poll(&mut app, &mut audio)
            .unwrap()
            .expect("recording must finalize and attach Sampler");
        let smp_nid = out.created_node.expect("created Sampler node");
        assert!(app.sample_buffer(smp_nid).is_some());
        assert!(!app.transport().record_armed);
    }
}
