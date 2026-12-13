//! Resolve the target, output filename and absolute punch window before arming.
use crate::bounce::{BounceTarget, SampleDestination, SampleLandingSpec};
use crate::*;
use cadence_core::runtime::CaptureArmSpec;

pub(crate) const MAX_RECORDING_BARS: usize = 64;

pub(crate) fn validate_recording_length(bars: usize) -> Result<()> {
    ensure!(
        (1..=MAX_RECORDING_BARS).contains(&bars),
        "Recording length must be 1..={MAX_RECORDING_BARS} bars"
    );
    Ok(())
}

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
    destination: SampleDestination,
    /// This request cued a stopped transport for a synchronized punch-in.
    starts_transport: bool,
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
    /// Lock-free capture gate specification handed to `AudioRuntime::arm_capture`.
    pub arm_spec: CaptureArmSpec,
}

impl RecordingRequest {
    pub(crate) fn landing(
        &self,
        step_secs: f64,
        audio: &CapturedAudio,
        completed: cadence_core::sampler::RecordedWavStats,
    ) -> SampleLandingSpec {
        let elapsed = audio.end_step.saturating_sub(audio.start_step);
        let recorded_steps = if elapsed > 0 {
            elapsed
        } else {
            (completed.duration_sec / step_secs).ceil() as u64
        }
        .clamp(1, material::MAX_LITERAL_STEPS as u64);
        let peak_db = completed.peak_left_db.max(completed.peak_right_db);
        const SILENCE_DB: f64 = -120.0;
        let all_zero = !(peak_db.is_finite() && peak_db > SILENCE_DB);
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
        if audio.dropped_frames > 0 {
            warnings.push(format!("{} dropped", audio.dropped_frames));
        }
        if audio.interrupted {
            warnings.push("Input interrupted, recorded audio preserved".into());
        }
        let warn_suffix = if warnings.is_empty() {
            String::new()
        } else {
            format!(" · !{}", warnings.join(", "))
        };
        let status_summary = match self.target() {
            BounceTarget::ReplaceZone { .. } | BounceTarget::NewZone { .. } => format!(
                "Recorded → {} ({}, {:.2}s · {peak_str}{warn_suffix})",
                self.rack_name, self.relative_path, completed.duration_sec
            ),
            BounceTarget::NewSampler => format!(
                "Recorded {} → {} ({:.2}s · {peak_str}{warn_suffix})",
                self.rack_name, self.relative_path, completed.duration_sec
            ),
        };

        let place_at = (self.place_in_arrange && matches!(self.target(), BounceTarget::NewSampler))
            .then_some(self.punch_in_song_step);

        SampleLandingSpec {
            destination: self.destination.clone(),
            relative_path: self.relative_path.clone(),
            output_path: self.output_path.clone(),
            rack_name: self.rack_name.clone(),
            steps: recorded_steps,
            create_lane: self.place_in_arrange,
            place_in_arrange_at: place_at,
            status_summary,
        }
    }

    pub fn target(&self) -> &BounceTarget {
        self.destination.target()
    }
}

/// Command emitted on `Outcome::recording_command` for the host recorder + engine.
#[derive(Clone, Debug, PartialEq)]
pub enum RecordingHostCommand {
    Arm { request: Arc<RecordingRequest> },
    Stop { request: Arc<RecordingRequest> },
    Cancel { request: Arc<RecordingRequest> },
}

/// Options for a typed audio recording request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartRecordingOpts {
    pub mode: Option<RecordingMode>,
    pub target: Option<BounceTarget>,
    pub place_in_arrange: Option<bool>,
    pub bars: Option<usize>,
    pub name: Option<String>,
}

pub(in crate::controller) const INPUT_REQUIRED: &str =
    "Select an Audio Input in Devices → Audio before recording";

/// A synchronized capture prepared while stopped also requests a transport cue.
pub(super) struct RecordingPlan {
    pub(super) request: RecordingRequest,
    pub(super) cue: Option<Cue>,
}

pub(super) struct Cue {
    pub(super) step: usize,
    pub(super) region: Option<(u64, u64)>,
}

impl StartRecordingOpts {
    /// Resolve every fallible input, destination and timeline calculation before
    /// opening the capture gate or changing the transport.
    pub(super) fn prepare(
        self,
        playback: &Playback,
        workspace: &workspace::Workspace,
        durable: &DurableDocument<'_>,
        config: &cadence_core::config::UserConfig,
    ) -> Result<RecordingPlan> {
        if let Some(bars) = self.bars {
            validate_recording_length(bars)?;
        }
        let doc = playback.document();
        let project = doc.authored_project();
        let target = self
            .target
            .unwrap_or_else(|| workspace.default_bounce_target(project).unwrap_or_default());
        let requested = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Audio Rec");
        let (rack_name, slug) = doc.sample_destination_names(&target, requested)?;
        let mode = self.mode.unwrap_or_default();
        let place_in_arrange = self.place_in_arrange.unwrap_or_else(|| {
            matches!(target, BounceTarget::NewSampler) && mode != RecordingMode::Free
        });
        let destination = SampleDestination::bind(target, doc)?;
        let (relative_path, output_path) = durable.recording_paths(&slug)?;
        let punch = Punch::plan(playback, workspace.arrange().step, mode, self.bars)?;
        let arm_spec = CaptureArmSpec {
            quantized: mode != RecordingMode::Free,
            punch_in_step: punch.start,
            punch_out_step: punch.end,
            latency_trim_ms: config.audio_input_latency_ms,
        };
        Ok(RecordingPlan {
            request: RecordingRequest {
                mode,
                destination,
                starts_transport: punch.cue.is_some(),
                place_in_arrange,
                bars: self.bars,
                rack_name,
                relative_path,
                output_path,
                punch_in_abs_step: punch.start,
                punch_in_song_step: punch.song_step,
                punch_out_abs_step: punch.end,
                arm_spec,
            },
            cue: punch.cue,
        })
    }
}

struct Punch {
    start: u64,
    end: Option<u64>,
    song_step: u32,
    cue: Option<Cue>,
}

impl Punch {
    fn plan(
        playback: &Playback,
        cursor: u32,
        mode: RecordingMode,
        bars: Option<usize>,
    ) -> Result<Self> {
        let now = playback.transport_next();
        if mode == RecordingMode::Free {
            return Ok(Self {
                start: now,
                end: None,
                song_step: cursor,
                cue: None,
            });
        }
        let project = playback.document().authored_project();
        let map = project.bar_map();
        let region = playback.playing_loop().filter(|(start, end)| end > start);
        let count_in = mode == RecordingMode::CountIn;
        let (start, song_step, cue) = if playback.playing() {
            let boundary = match region {
                Some((start, end)) if bars.is_none() => {
                    let current = playback.song_position_opt(now).unwrap_or_default();
                    let first = u64::from(start);
                    let until = if first >= current {
                        first - current
                    } else {
                        u64::from(end).saturating_sub(current)
                    };
                    now.checked_add(until)
                        .context("Capture start exceeds clock range")?
                }
                _ => playback
                    .performance()
                    .boundary(project, project.timing.launch)?,
            };
            let song_step = playback
                .song_position_opt(boundary)
                .unwrap_or(cursor.into());
            let lead = if count_in {
                u64::from(map.bar_at_step(song_step).length_steps)
            } else {
                0
            };
            let start = boundary
                .checked_add(lead)
                .context("Capture start exceeds clock range")?;
            (
                start,
                playback.song_position_opt(start).unwrap_or(cursor.into()),
                None,
            )
        } else {
            let region = region.map(|(start, end)| (u64::from(start), u64::from(end - start)));
            let target =
                region.map_or_else(|| map.snap_bar_down(cursor.into()), |(start, _)| start);
            let bar = map.bar_at_step(target).bar;
            let lead = if count_in {
                u64::from(map.bar_span(bar.saturating_sub(1)).length_steps)
            } else {
                0
            };
            let step = if !count_in {
                target
            } else if bar > 0 {
                map.bar_start(bar - 1)
            } else {
                region.map_or(target, |(start, len)| start + len.saturating_sub(lead))
            };
            let start = now
                .checked_add(lead)
                .context("Capture start exceeds clock range")?;
            let segment = cadence_core::timeline::Segment::new(now, step, region, project.end);
            let song = segment
                .song_step(start, project.arrangement_steps() as u64)
                .unwrap_or(target);
            (
                start,
                song,
                Some(Cue {
                    step: usize::try_from(step)?,
                    region,
                }),
            )
        };
        let duration = match bars {
            Some(length) => {
                let bar = map.bar_at_step(song_step).bar;
                Some(
                    map.bar_start(bar + length)
                        .saturating_sub(map.bar_start(bar))
                        .max(1),
                )
            }
            None => region.map(|(start, end)| u64::from(end - start)),
        };
        let end = duration
            .map(|steps| {
                start
                    .checked_add(steps)
                    .context("Capture end exceeds clock range")
            })
            .transpose()?;
        Ok(Self {
            start,
            end,
            cue,
            song_step: u32::try_from(song_step)?,
        })
    }
}

impl DurableDocument<'_> {
    pub(crate) fn recording_paths(&self, name: &str) -> Result<(String, PathBuf)> {
        self.unique_sample_paths("samples/recordings", name, "rec")
    }
}

impl RecordingRequest {
    pub(in crate::controller) fn starts_transport(&self) -> bool {
        self.starts_transport
    }

    pub(super) fn status(&self, playback: &Playback) -> String {
        let name = &self.rack_name;
        let at = playback.transport_step_position_label(self.punch_in_abs_step);
        match self.mode {
            RecordingMode::Free => format!("● Recording {name} (free)"),
            RecordingMode::CountIn => format!("○ Count-in armed for {name} · punches in at {at}"),
            RecordingMode::Quantized => {
                let Some(end) = self.punch_out_abs_step else {
                    return format!("○ Armed {name} · punches in at {at}");
                };
                let bars = self.bars.unwrap_or_else(|| {
                    let map = playback.document().project().bar_map();
                    let start = u64::from(self.punch_in_song_step);
                    let length = end.saturating_sub(self.punch_in_abs_step).max(1);
                    let first = map.bar_at_step(start).bar;
                    let last = map.bar_at_step(start.saturating_add(length - 1)).bar;
                    last.saturating_sub(first) + 1
                });
                format!(
                    "○ Armed {name} ({bars} bar{}) · punches in at {at}",
                    if bars == 1 { "" } else { "s" }
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Boundary;
    use cadence_core::runtime::AudioSnapshot;

    #[test]
    fn armed_recording_status_and_sample_monitor_report_song_position_after_cue() {
        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(32).unwrap();
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 0;
        let mut app = App::new_in_memory(project, "recording-song-bar.json".into()).unwrap();
        app.author(crate::RackOp::CreateRack {
            name: "Rec".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Sampler)),
        })
        .unwrap();
        app.hardware(crate::HardwareOp::ConfigureAudioInput {
            device: crate::AudioInputDeviceChoice::Named("Built-in Mic".into()),
            mode: None,
            latency_ms: None,
            monitor: None,
        })
        .unwrap();

        // Cue to song bar 17 (step 256) and advance 4 steps while raw transport is in bar 1.
        app.live(crate::LiveOp::CueSong {
            step: 16 * 16,
            play: true,
        })
        .unwrap();
        app.live(crate::LiveOp::Advance { steps: 4 }).unwrap();

        // Quantized (fixed 2 bars): punches in at song bar 18.1.1 (not raw 2.1.1).
        app.hardware(crate::HardwareOp::StartAudioRecord(
            crate::StartRecordingOpts {
                mode: Some(RecordingMode::Quantized),
                bars: Some(2),
                name: None,
                target: None,
                place_in_arrange: None,
            },
        ))
        .unwrap();
        assert!(
            app.status().contains("punches in at 018.1.1"),
            "quantized armed status must report song position 018.1.1, got: {}",
            app.status()
        );
        app.studio(StudioCommand::GoDeck(DeckKind::Sample)).unwrap();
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
        app.hardware(crate::HardwareOp::CancelAudioRecord).unwrap();

        // Count-in (1 bar after next boundary): punches in at song bar 019.1.1 (not raw 003.1.1).
        app.hardware(crate::HardwareOp::StartAudioRecord(
            crate::StartRecordingOpts {
                mode: Some(RecordingMode::CountIn),
                bars: None,
                name: None,
                target: None,
                place_in_arrange: None,
            },
        ))
        .unwrap();
        assert!(
            app.status().contains("punches in at 019.1.1"),
            "count-in armed status must report song position 019.1.1, got: {}",
            app.status()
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
        app.hardware(crate::HardwareOp::ConfigureAudioInput {
            device: crate::AudioInputDeviceChoice::Named("Virtual In".into()),
            mode: None,
            latency_ms: None,
            monitor: None,
        })
        .unwrap();
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        let out = app
            .hardware(crate::HardwareOp::StartAudioRecord(
                crate::StartRecordingOpts {
                    mode: Some(RecordingMode::CountIn),
                    bars: Some(2),
                    name: None,
                    target: None,
                    place_in_arrange: None,
                },
            ))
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
