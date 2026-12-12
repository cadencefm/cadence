//! Pure live audio input recording controller (`t a` / `t A` / `t i`).
//!
//! `cadence-app` stays strictly pure (no `cadence-engine` or OS audio I/O):
//! `start_audio_recording` emits `Outcome::recording_command` (`RecordingHostCommand::Arm`)
//! with transport-quantized or free-time capture bounds, the host drains the lock-free
//! capture ring and writes an atomic 24-bit stereo WAV with latency compensation, and
//! `App::complete_recording` lands the WAV cleanly into a `Sampler` Rack + arranged
//! `Placement` or target `RackZone` via the shared `land_recorded_sample` pipeline.
use crate::bounce::{BounceTarget, SampleLandingSpec};
use crate::*;
use cadence_core::music::note_name;
use cadence_core::runtime::{AudioInputStatus, AudioSnapshot, CaptureArmSpec, CapturePhase};

cadence_core::define_choice_enum! {
    /// Timing strategy for live audio input capture.
    #[derive(Default)]
    pub enum RecordingMode [array] {
        #[default]
        Quantized => ("quantized", "Quantized (Transport)", ["sync", "transport"]),
        CountIn => ("count_in", "1-Bar Count-in", ["countin", "1bar", "count-in"]),
        Free => ("free", "Free (No Transport)", ["manual", "unquantized"]),
    }
}

/// Pure recording specification emitted to the host on `Outcome::recording_command`.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordingRequest {
    pub mode: RecordingMode,
    pub target: BounceTarget,
    /// When `true` and `target == NewSampler`, also create a trigger `Part` and arranged
    /// `Placement` at `punch_in_song_step`.
    pub place_in_arrange: bool,
    /// Optional fixed recording length in bars (when `None`, loop bounds or manual stop applies).
    pub bars: Option<usize>,
    /// Display name for the created Sampler Voice Rack / lane (or zone label).
    pub rack_name: String,
    /// Portable project-relative WAV path stored on the Sampler (`"samples/recordings/<slug>.wav"`).
    pub relative_path: String,
    /// Absolute disk path where the host writes the atomic 24-bit stereo WAV.
    pub output_path: PathBuf,
    /// Absolute transport step where quantized capture begins.
    pub punch_in_abs_step: u64,
    /// Song-timeline step (`0..arrangement_steps`) where an arranged `Placement` lands.
    pub punch_in_song_step: u32,
    /// Optional absolute transport step for automatic punch-out (loop end or fixed bar count).
    pub punch_out_abs_step: Option<u64>,
    /// Manual latency compensation trim in milliseconds copied from `UserConfig`.
    pub latency_trim_ms: f32,
    /// Lock-free capture gate specification handed to `AudioRuntime::arm_capture`.
    pub arm_spec: CaptureArmSpec,
}

/// Command emitted on `Outcome::recording_command` for the host recorder + engine.
#[derive(Clone, Debug, PartialEq)]
pub enum RecordingHostCommand {
    Arm { request: Box<RecordingRequest> },
    Stop,
    Cancel,
}

/// Completed 24-bit WAV recording handed back to `App::complete_recording` by the host.
#[derive(Clone, Debug, PartialEq)]
pub struct CompletedRecording {
    pub request: RecordingRequest,
    pub frames: u64,
    pub sample_rate: u32,
    pub duration_sec: f64,
    pub peak_left_db: f64,
    pub peak_right_db: f64,
    pub full_scale_samples: u64,
    pub dropped_frames: u64,
    pub actual_start_abs_step: u64,
    pub actual_end_abs_step: u64,
}

/// Options accepted by [`App::start_audio_recording`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartRecordingOpts {
    pub mode: Option<RecordingMode>,
    pub target: Option<BounceTarget>,
    pub place_in_arrange: Option<bool>,
    pub bars: Option<usize>,
    pub name: Option<String>,
}

/// Live session state tracking hardware audio recording arming, capture progress, and errors.
#[derive(Clone, Debug, Default)]
pub struct RecordingState {
    pub phase: CapturePhase,
    pub active_request: Option<RecordingRequest>,
    pub captured_frames: u64,
    pub dropped_frames: u64,
    pub input_sample_rate: u32,
    pub last_input_failed: bool,
    /// Bounded live waveform peaks accumulated during an active recording for the Sample deck monitor.
    pub live_peaks: Vec<(f32, f32)>,
}

impl RecordingState {
    pub fn is_active(&self) -> bool {
        self.phase != CapturePhase::Idle || self.active_request.is_some()
    }

    pub fn reset(&mut self) {
        self.phase = CapturePhase::Idle;
        self.active_request = None;
        self.captured_frames = 0;
        self.dropped_frames = 0;
        self.live_peaks.clear();
    }
}

impl App {
    /// Publish bounded growing recording peaks from the off-RT host drainer (`HostRecorder`)
    /// so `DeckKind::Sample` renders the captured waveform in real time while recording.
    pub fn set_recording_preview_peaks(&mut self, peaks: Vec<(f32, f32)>) {
        self.capture.recording.live_peaks = peaks;
    }

    /// Default recording destination matching `default_bounce_target()` 1:1:
    /// active Sample deck target when focused on `DeckKind::Sample`, active Rack zone when
    /// focused on a multi-zone Rack or the `Zones` tab, otherwise a brand-new Sampler Rack.
    pub(crate) fn default_record_target(&self) -> BounceTarget {
        self.default_bounce_target().unwrap_or_default()
    }

    /// Open the pre-filled `WorkflowKind::Record` dialog (`t A`). Pressing `Enter` immediately
    /// arms/starts with smart defaults (`t A → Enter`).
    pub(crate) fn open_record_dialog(&mut self) -> Result<Outcome> {
        let target = self.default_record_target();
        let bar_map = self.doc.project().bar_map();
        let default_bars = self.playing_loop().filter(|(s, e)| e > s).map(|(s, e)| {
            let b0 = bar_map.bar_at_step(u64::from(s)).bar;
            let b1 = bar_map.bars_covering(u64::from(e)).max(b0 + 1);
            b1 - b0
        });
        self.clear_entry_state();
        let origin = Some(self.navigation());
        let ctx = self.workflow_context();
        let draft = drafts::WorkflowDraft::record(
            self.doc.project(),
            ctx,
            RecordingMode::Quantized,
            default_bars,
            target,
            &self.assets.presets,
        );
        self.open_workflow_draft(draft, origin);
        Ok(self.release_held())
    }

    /// Direct toggle (`t a`):
    /// - `Idle` → arm/start immediately with smart defaults
    /// - `Armed` → disarm cleanly
    /// - `Recording` → stop & finalize into a 24-bit WAV
    pub(crate) fn toggle_audio_recording(&mut self) -> Result<Outcome> {
        match self.capture.recording.phase {
            CapturePhase::Idle => {
                if self.config.audio_input_device.is_none() {
                    self.status =
                        "No audio input selected · open Devices · Audio (Ctrl+d) to choose an input"
                            .into();
                    return Ok(Outcome::default());
                }
                self.start_audio_recording(StartRecordingOpts::default())
            }
            CapturePhase::Armed => self.cancel_audio_recording(),
            CapturePhase::Recording => self.stop_audio_recording(),
            CapturePhase::Finishing => {
                self.status = "Finalizing audio recording…".into();
                Ok(Outcome::default())
            }
        }
    }

    /// Arm or start live audio input recording with explicit or smart-default options.
    pub(crate) fn start_audio_recording(&mut self, opts: StartRecordingOpts) -> Result<Outcome> {
        ensure!(
            self.capture.recording.phase == CapturePhase::Idle
                && self.capture.recording.active_request.is_none(),
            "Audio recording is already {} · stop or cancel it first",
            self.capture.recording.phase.label()
        );
        ensure!(
            self.config.audio_input_device.is_some(),
            "No audio input selected · open Devices · Audio (Ctrl+d) to select an input"
        );
        if let Some(bars) = opts.bars {
            ensure!(
                (1..=64).contains(&bars),
                "Recording length must be between 1 and 64 bars"
            );
        }

        let target = opts.target.unwrap_or_else(|| self.default_record_target());
        self.validate_bounce_target(&target)?;

        let mode = opts.mode.unwrap_or(RecordingMode::Quantized);
        let place_in_arrange = opts.place_in_arrange.unwrap_or_else(|| {
            matches!(target, BounceTarget::NewSampler) && mode != RecordingMode::Free
        });

        let mut out = Outcome::default();
        let (punch_in_abs_step, punch_in_song_step, punch_out_abs_step, quantized) = match mode {
            RecordingMode::Free => {
                let song_step = self.workspace.arrange().step;
                (self.session.perf.next_step, song_step, None, false)
            }
            RecordingMode::Quantized | RecordingMode::CountIn => {
                let bar_map = self.doc.project().bar_map();
                let loop_region = self.playing_loop().filter(|(s, e)| e > s);
                if self.session.perf.playing {
                    let base_punch_in =
                        if let Some((ls, _)) = loop_region.filter(|_| opts.bars.is_none()) {
                            self.next_abs_step_at_song_step(u64::from(ls))
                        } else {
                            self.session
                                .perf
                                .boundary(self.doc.project(), self.doc.project().timing.launch)?
                        };
                    let count_in_steps: u64 = if mode == RecordingMode::CountIn {
                        let base_song = self
                            .song_position_opt(base_punch_in)
                            .unwrap_or(u64::from(self.workspace.arrange().step));
                        let bar_idx = bar_map.bar_at_step(base_song).bar;
                        u64::from(bar_map.bar_span(bar_idx).length_steps)
                    } else {
                        0
                    };
                    let punch_in = base_punch_in + count_in_steps;
                    let punch_in_song = self
                        .song_position_opt(punch_in)
                        .unwrap_or(u64::from(self.workspace.arrange().step))
                        as u32;
                    let punch_out = if let Some(bars) = opts.bars {
                        let start_bar = bar_map.bar_at_step(u64::from(punch_in_song)).bar;
                        let span_steps = bar_map
                            .bar_start(start_bar + bars)
                            .saturating_sub(bar_map.bar_start(start_bar));
                        Some(punch_in + span_steps.max(1))
                    } else {
                        loop_region.map(|(ls, le)| punch_in + u64::from(le - ls))
                    };
                    (punch_in, punch_in_song, punch_out, true)
                } else {
                    // Stopped: cue to loop start or snapped cursor bar while preserving any active
                    // loop region, start transport, and punch in cleanly (with optional 1-bar count-in).
                    let preserve_region =
                        loop_region.map(|(ls, le)| (u64::from(ls), u64::from(le - ls)));
                    let target_song_step = if let Some((ls, _)) = loop_region {
                        ls
                    } else {
                        bar_map.snap_bar_down(u64::from(self.workspace.arrange().step)) as u32
                    };
                    let target_bar = bar_map.bar_at_step(u64::from(target_song_step)).bar;
                    let lead_in_steps = if mode == RecordingMode::CountIn {
                        if target_bar > 0 {
                            let prev_span = bar_map.bar_span(target_bar - 1);
                            u64::from(prev_span.length_steps)
                        } else {
                            u64::from(bar_map.bar_span(0).length_steps)
                        }
                    } else {
                        0
                    };
                    let cue_step = if lead_in_steps > 0 {
                        if target_bar > 0 {
                            bar_map.bar_start(target_bar - 1) as u32
                        } else if let Some((ls, le)) = loop_region {
                            let lead = lead_in_steps as u32;
                            if le - ls >= lead {
                                le - lead
                            } else {
                                ls
                            }
                        } else {
                            target_song_step
                        }
                    } else {
                        target_song_step
                    };
                    let cue_out =
                        self.cue_song_with_region(cue_step as usize, true, preserve_region)?;
                    out.merge(cue_out);
                    let start_abs = self.session.perf.next_step;
                    let punch_in = start_abs + lead_in_steps;
                    let punch_in_song =
                        self.song_position_opt(punch_in)
                            .unwrap_or(u64::from(target_song_step)) as u32;
                    let punch_out = if let Some(bars) = opts.bars {
                        let start_bar = bar_map.bar_at_step(u64::from(punch_in_song)).bar;
                        let span_steps = bar_map
                            .bar_start(start_bar + bars)
                            .saturating_sub(bar_map.bar_start(start_bar));
                        Some(punch_in + span_steps.max(1))
                    } else {
                        loop_region.map(|(ls, le)| punch_in + u64::from(le - ls))
                    };
                    (punch_in, punch_in_song, punch_out, true)
                }
            }
        };

        let requested_name = opts
            .name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Audio Rec".into());
        let (rack_name, file_slug_base) = match &target {
            BounceTarget::NewSampler => {
                let base = if requested_name.trim().is_empty() {
                    "Audio Rec"
                } else {
                    requested_name.as_str()
                };
                let unique = crate::unique_name_in(base, self.existing_entity_names());
                (unique.clone(), unique)
            }
            BounceTarget::RackZone {
                rack,
                zone_index,
                midi,
                zone_name,
            } => {
                let r = self.voice_rack(*rack).context("Sound Rack missing")?;
                let patch = r.voice_patch().context("Sound Rack missing voice")?;
                let zlabel = match *zone_index {
                    Some(idx) => patch
                        .zones
                        .get(idx)
                        .map_or_else(|| format!("z{}", idx + 1), |z| z.name.clone()),
                    None => zone_name
                        .clone()
                        .unwrap_or_else(|| note_name(midi.unwrap_or(60))),
                };
                (
                    format!("{} [{}]", r.name, zlabel),
                    format!("{}-{}-{}", r.name, zlabel, requested_name),
                )
            }
        };
        let (relative_path, output_path) =
            self.unique_sample_paths("samples/recordings", &file_slug_base, "rec");

        let inv = &self.capture.devices.inventory;
        let in_sr = inv
            .active_input_sample_rate
            .max(self.capture.recording.input_sample_rate)
            .max(self.effective_audio_sample_rate(0));
        let in_ms = if inv.active_input_buffer_frames > 0 && in_sr > 0 {
            inv.active_input_buffer_frames as f32 * 1000.0 / in_sr as f32
        } else {
            0.0
        };
        let out_sr = self.effective_audio_sample_rate(0);
        let out_ms = if inv.active_buffer_frames > 0 && out_sr > 0 {
            inv.active_buffer_frames as f32 * 1000.0 / out_sr as f32
        } else {
            0.0
        };
        let total_lat_ms = (in_ms + out_ms + self.config.audio_input_latency_ms).max(0.0);
        let tail_frames =
            ((f64::from(total_lat_ms) * f64::from(in_sr) / 1000.0).round() as u32).min(in_sr);

        let arm_spec = CaptureArmSpec {
            quantized,
            punch_in_step: punch_in_abs_step,
            punch_out_step: punch_out_abs_step,
            tail_frames,
        };
        let request = RecordingRequest {
            mode,
            target,
            place_in_arrange,
            bars: opts.bars,
            rack_name: rack_name.clone(),
            relative_path: relative_path.clone(),
            output_path,
            punch_in_abs_step,
            punch_in_song_step,
            punch_out_abs_step,
            latency_trim_ms: self.config.audio_input_latency_ms,
            arm_spec,
        };

        self.capture.recording.phase = if quantized {
            CapturePhase::Armed
        } else {
            CapturePhase::Recording
        };
        self.capture.recording.captured_frames = 0;
        self.capture.recording.dropped_frames = 0;
        self.capture.recording.live_peaks.clear();
        self.capture.recording.active_request = Some(request.clone());

        self.status = match mode {
            RecordingMode::Free => {
                format!("● Recording {rack_name} (free) · T → R → R finishes")
            }
            RecordingMode::CountIn => format!(
                "○ Count-in armed for {rack_name} · punches in at {} · T → R → R cancels",
                self.transport_step_position_label(punch_in_abs_step)
            ),
            RecordingMode::Quantized => {
                if let Some(end) = punch_out_abs_step {
                    let bars = if let Some(b) = opts.bars {
                        b as u64
                    } else {
                        let bar_map = self.doc.project().bar_map();
                        let start_bar = bar_map.bar_at_step(u64::from(punch_in_song_step)).bar;
                        let span = end.saturating_sub(punch_in_abs_step).max(1);
                        let end_song = u64::from(punch_in_song_step).saturating_add(span);
                        let end_bar = bar_map.bar_at_step(end_song.saturating_sub(1)).bar;
                        ((end_bar.saturating_sub(start_bar)) + 1) as u64
                    };
                    format!(
                        "○ Armed {rack_name} ({bars} bar{}) · punches in at {} · T → R → R cancels",
                        if bars == 1 { "" } else { "s" },
                        self.transport_step_position_label(punch_in_abs_step)
                    )
                } else {
                    format!(
                        "○ Armed {rack_name} · punches in at {} · T → R → R cancels",
                        self.transport_step_position_label(punch_in_abs_step)
                    )
                }
            }
        };

        out.recording_command = Some(RecordingHostCommand::Arm {
            request: Box::new(request),
        });
        Ok(out)
    }

    /// Stop an active recording cleanly (finalizing into WAV) or disarm if armed.
    pub(crate) fn stop_audio_recording(&mut self) -> Result<Outcome> {
        match self.capture.recording.phase {
            CapturePhase::Idle => {
                self.status = "No audio recording is active".into();
                Ok(Outcome::default())
            }
            CapturePhase::Armed => self.cancel_audio_recording(),
            CapturePhase::Recording | CapturePhase::Finishing => {
                self.capture.recording.phase = CapturePhase::Finishing;
                self.status = "Finalizing audio recording…".into();
                Ok(Outcome {
                    recording_command: Some(RecordingHostCommand::Stop),
                    ..Outcome::default()
                })
            }
        }
    }

    /// Cancel an armed or active recording immediately without writing a WAV.
    pub(crate) fn cancel_audio_recording(&mut self) -> Result<Outcome> {
        let was_active = self.capture.recording.is_active();
        self.capture.recording.reset();
        self.status = if was_active {
            "Audio recording cancelled".into()
        } else {
            "No audio recording to cancel".into()
        };
        Ok(Outcome {
            recording_command: was_active.then_some(RecordingHostCommand::Cancel),
            ..Outcome::default()
        })
    }

    /// Hook called by `apply_stop` and `apply_play(false)` so stopping transport cleanly
    /// finalizes an active recording (or disarms an armed quantized recording).
    pub(crate) fn handle_recording_on_transport_stop(&mut self, out: &mut Outcome) {
        let Some(req) = &self.capture.recording.active_request else {
            return;
        };
        if req.mode == RecordingMode::Free {
            return;
        }
        match self.capture.recording.phase {
            CapturePhase::Armed => {
                self.capture.recording.reset();
                out.recording_command = Some(RecordingHostCommand::Cancel);
            }
            CapturePhase::Recording => {
                self.capture.recording.phase = CapturePhase::Finishing;
                out.recording_command = Some(RecordingHostCommand::Stop);
            }
            CapturePhase::Idle | CapturePhase::Finishing => {}
        }
    }

    /// Complete a finalized 24-bit WAV recording: incrementally register the file in
    /// `SampleLibrary`, load into `SampleBank`, land into a `Sampler` Rack (+ optional
    /// arranged `Placement`) or target `RackZone` in ONE atomic undoable commit.
    pub fn complete_recording(&mut self, completed: CompletedRecording) -> Result<Outcome> {
        self.capture.recording.reset();

        let req = &completed.request;
        let step_secs = self.doc.compiled().step_seconds().max(0.01);
        let recorded_steps = if let Some(end) = req.punch_out_abs_step {
            end.saturating_sub(req.punch_in_abs_step).max(1)
        } else if completed.actual_end_abs_step > completed.actual_start_abs_step {
            completed
                .actual_end_abs_step
                .saturating_sub(completed.actual_start_abs_step)
                .max(1)
        } else {
            ((completed.duration_sec / step_secs).ceil() as u64).max(1)
        }
        .clamp(1, material::MAX_LITERAL_STEPS as u64);

        let peak_db = completed.peak_left_db.max(completed.peak_right_db);
        let all_zero = !(peak_db.is_finite() && peak_db > -120.0);
        let peak_str = if !all_zero {
            format!("{peak_db:+.1} dBFS")
        } else {
            "-∞ dBFS".into()
        };
        let mut warnings = Vec::new();
        if all_zero {
            if cfg!(target_os = "macos") {
                warnings.push("all zeros — check Privacy & Security → Microphone".into());
            } else {
                warnings.push("all zeros — check OS Microphone permission".into());
            }
        }
        if completed.full_scale_samples > 0 {
            warnings.push(format!("{} clipped", completed.full_scale_samples));
        }
        if completed.dropped_frames > 0 {
            warnings.push(format!("{} dropped", completed.dropped_frames));
        }
        let warn_suffix = if warnings.is_empty() {
            String::new()
        } else {
            format!(" · !{}", warnings.join(", "))
        };
        let status_summary = match &req.target {
            BounceTarget::RackZone { .. } => format!(
                "Recorded → {} ({}, {:.2}s · {peak_str}{warn_suffix})",
                req.rack_name, req.relative_path, completed.duration_sec
            ),
            BounceTarget::NewSampler => format!(
                "Recorded {} → {} ({:.2}s · {peak_str}{warn_suffix})",
                req.rack_name, req.relative_path, completed.duration_sec
            ),
        };

        let place_at = (req.place_in_arrange && matches!(req.target, BounceTarget::NewSampler))
            .then_some(req.punch_in_song_step);

        self.land_recorded_sample(SampleLandingSpec {
            target: req.target.clone(),
            relative_path: req.relative_path.clone(),
            output_path: req.output_path.clone(),
            rack_name: req.rack_name.clone(),
            steps: recorded_steps,
            create_lane: req.place_in_arrange,
            place_in_arrange_at: place_at,
            status_summary,
        })
    }

    /// Clear active recording state and report an actionable status if the host fails
    /// to finalize or write the recorded WAV.
    pub fn fail_recording(&mut self, message: impl Into<String>) {
        self.capture.recording.reset();
        self.status = format!("Audio recording failed: {}", message.into());
    }

    /// Sync live `RecordingState` with [`AudioSnapshot::input`] each frame.
    pub fn observe_audio_recording(&mut self, snapshot: &AudioSnapshot) {
        let inp = snapshot.input;
        if inp.sample_rate > 0 {
            self.capture.recording.input_sample_rate = inp.sample_rate;
        }
        let failed = inp.status == AudioInputStatus::Failed;
        if failed && !self.capture.recording.last_input_failed {
            let err = self
                .capture
                .devices
                .inventory
                .input_last_error
                .as_deref()
                .unwrap_or("check microphone permissions or reconnect device");
            self.status = format!("Audio input error: {err} · Ctrl+d (Audio) to reconfigure");
        }
        self.capture.recording.last_input_failed = failed;

        if self.capture.recording.active_request.is_some() {
            let prev = self.capture.recording.phase;
            self.capture.recording.captured_frames = inp.captured_frames;
            self.capture.recording.dropped_frames = inp.dropped_frames;
            if prev == CapturePhase::Armed && inp.capture_phase == CapturePhase::Recording {
                self.capture.recording.phase = CapturePhase::Recording;
                if let Some(req) = &self.capture.recording.active_request {
                    self.status =
                        format!("● Recording {}… · T → R → R or Space stops", req.rack_name);
                }
            } else if prev == CapturePhase::Recording
                && inp.capture_phase == CapturePhase::Finishing
            {
                self.capture.recording.phase = CapturePhase::Finishing;
                self.status = "Finalizing audio recording…".into();
            }
        } else {
            self.capture.recording.phase = CapturePhase::Idle;
        }
    }

    /// Cycle software input monitoring (`Off` → `Auto (Armed)` → `On` → `Off`) via `t i`.
    pub(crate) fn cycle_input_monitor(&mut self) -> Result<Outcome> {
        let next = self.config.audio_input_monitor.cycle(1);
        Ok(self.set_audio_input_monitor_choice(next))
    }

    /// Compute the next monotonic absolute step at or after `live.next_step` whose song
    /// position aligns with `target_song_step` (used for Loop Region punch-in).
    fn next_abs_step_at_song_step(&self, target_song_step: u64) -> u64 {
        let now = self.session.perf.next_step;
        let seg = self.session.perf.heard_segment();
        if let Some((_, loop_len)) = seg.region {
            if loop_len > 0 {
                let cur_song = self.song_position_opt(now).unwrap_or(0);
                if cur_song == target_song_step {
                    return now;
                }
                let delta = if target_song_step > cur_song {
                    target_song_step - cur_song
                } else {
                    loop_len.saturating_sub(cur_song.saturating_sub(target_song_step))
                };
                return now.saturating_add(delta);
            }
        }
        let song_len = (self.doc.project().arrangement_steps().max(1)) as u64;
        let cur_song = self.song_position_opt(now).unwrap_or(0);
        if cur_song == target_song_step {
            now
        } else if target_song_step > cur_song {
            now.saturating_add(target_song_step - cur_song)
        } else {
            now.saturating_add(song_len.saturating_sub(cur_song) + target_song_step)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Boundary;

    #[test]
    fn armed_recording_status_and_sample_monitor_report_song_position_after_cue() {
        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(32).unwrap();
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 0;
        let mut app = App::new_in_memory(project, "recording-song-bar.json".into()).unwrap();
        app.apply(Action::CreateRack {
            name: "Rec".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Sampler)),
        })
        .unwrap();
        app.config.audio_input_device = Some("Built-in Mic".into());

        // Cue to song bar 17 (step 256) and advance 4 steps while raw transport is in bar 1.
        app.apply(Action::CueSong {
            step: 16 * 16,
            play: true,
        })
        .unwrap();
        app.advance(4);

        // Quantized (fixed 2 bars): punches in at song bar 18.1.1 (not raw 2.1.1).
        app.start_audio_recording(StartRecordingOpts {
            mode: Some(RecordingMode::Quantized),
            bars: Some(2),
            ..StartRecordingOpts::default()
        })
        .unwrap();
        assert!(
            app.status.contains("punches in at 018.1.1"),
            "quantized armed status must report song position 018.1.1, got: {}",
            app.status
        );
        app.open_deck(DeckKind::Sample).unwrap();
        let frame = app.frame_view(&AudioSnapshot::default(), "ready");
        let punch_label = frame.decks.iter().find_map(|d| match &d.view {
            crate::view::DeckView::Sample(v) => v
                .record_monitor
                .as_ref()
                .and_then(|m| m.punch_in_label.clone()),
            _ => None,
        });
        assert_eq!(
            punch_label.as_deref(),
            Some("018.1.1"),
            "Sample deck armed punch-in label must match song position 018.1.1"
        );
        app.cancel_audio_recording().unwrap();

        // Count-in (1 bar after next boundary): punches in at song bar 019.1.1 (not raw 003.1.1).
        app.start_audio_recording(StartRecordingOpts {
            mode: Some(RecordingMode::CountIn),
            ..StartRecordingOpts::default()
        })
        .unwrap();
        assert!(
            app.status.contains("punches in at 019.1.1"),
            "count-in armed status must report song position 019.1.1, got: {}",
            app.status
        );
    }

    #[test]
    fn mixed_meter_count_in_uses_active_bar_length_from_bar_map() {
        use cadence_core::material::{Section, SectionInstance};
        use cadence_core::music::TimeSignature;

        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(4).unwrap();
        let mut sec = Section::new(500, "SevenEight", 56); // 4 bars of 7/8 (14 steps each)
        sec.conductor.time_signature = Some(TimeSignature::new(7, 8).unwrap());
        project.sections.push(sec);
        project.instances.push(SectionInstance {
            id: 501,
            section: 500,
            start_step: 0,
            overrides: Vec::new(),
            conductor: Default::default(),
            values: Vec::new(),
            node_overrides: Vec::new(),
        });

        let mut app = App::new_in_memory(project, "mixed-meter-countin.json".into()).unwrap();
        app.config.audio_input_device = Some("Virtual In".into());
        app.apply(Action::Play { playing: true }).unwrap();
        let out = app
            .start_audio_recording(StartRecordingOpts {
                mode: Some(RecordingMode::CountIn),
                bars: Some(2),
                ..StartRecordingOpts::default()
            })
            .unwrap();
        let Some(RecordingHostCommand::Arm { request }) = out.recording_command else {
            panic!("expected Arm recording command");
        };
        assert_eq!(
            request.punch_in_abs_step % 14,
            0,
            "mixed-meter CountIn must align to 7/8 bar length (14 steps), got {}",
            request.punch_in_abs_step
        );
        assert_eq!(
            request.punch_out_abs_step.unwrap() - request.punch_in_abs_step,
            28,
            "2-bar 7/8 capture must span 28 steps"
        );
    }
}
