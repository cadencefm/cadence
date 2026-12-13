//! Deterministic offline WAV rendering and signal telemetry.
use super::engine::Engine;
use super::shared::*;
use super::*;
use cadence_core::assets::ensure_sample_bank_ready;
use cadence_core::dsp::{
    apply_stereo_edge_fades, linear_fade_out_gain, quantize_pcm_i16, quantize_pcm_i24,
    sanitize_sample, StereoSignalMeter, AUDIO_SUB_BLOCK_FRAMES, PCM_24_MAX,
};
use cadence_core::filter_patterns::{CompiledFilterPattern, FilterGrooveCatalog};
use cadence_core::material::{BarMap, Project};
use cadence_core::mixer::{EffectKind, LiveFlags, RackRef, RackRole, MAX_RACKS};
use cadence_core::runtime::{
    sort_sample_bank, RackActivityTelemetry, SampleBank, MAX_AUDIO_SAMPLE_RATE,
    MIN_AUDIO_SAMPLE_RATE,
};
use cadence_core::score::ScoreWindow;
use cadence_core::store::{publish_directory, publish_named_temp_file, WriteMode};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub fn render_wav_with_samples(
    project: &ScoreWindow,
    samples: SampleBank,
    path: impl AsRef<Path>,
    bars: u32,
    sample_rate: u32,
) -> Result<()> {
    render_wav_with_samples_report(project, samples, path, bars, sample_rate).map(|_| ())
}

/// Whole-render observations from actual Rack processing, before WAV fading.
/// `hot` latches when a 32-bit float bus exceeds 0 dBFS (`> 1.0`) on input or output
/// (informational headroom, not audible clipping). `clipped` latches strictly on
/// non-finite samples anywhere OR Master post-chain post-fader output `> 1.0`.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRackReport {
    pub rack: RackRef,
    pub role: RackRole,
    pub name: String,
    pub input_peak_hold: [f32; 2],
    pub output_peak_hold: [f32; 2],
    pub output_rms: [f32; 2],
    pub stereo_correlation: f32,
    pub hot: bool,
    pub non_finite: bool,
    pub clipped: bool,
}

/// Whole-render dynamics telemetry for an active Compressor or Limiter chain effect device.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderEffectReport {
    pub device_id: u64,
    pub rack: RackRef,
    pub kind: EffectKind,
    pub max_gr_db: f32,
    pub avg_gr_db: f32,
}

/// Measurements of written 16-bit PCM, normalized by i16::MAX. RMS and DC
/// include silence; these are sample statistics, not perceptual loudness.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderSignalReport {
    pub frames: u64,
    pub peak: [f64; 2],
    pub rms: [f64; 2],
    pub dc: [f64; 2],
    pub full_scale_samples: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderReport {
    pub bars: u32,
    pub sample_rate: u32,
    pub frames: u64,
    pub racks: Vec<RenderRackReport>,
    pub effects: Vec<RenderEffectReport>,
    pub output: RenderSignalReport,
    /// Last 500 ms, excluding the final 10 ms so the exporter fade cannot hide
    /// an unfinished effect/release tail. Frame bounds are half-open.
    pub tail: RenderSignalReport,
    pub tail_start_frame: u64,
    pub tail_end_frame: u64,
}

impl RenderSignalReport {
    fn from_pcm(meter: StereoSignalMeter) -> Self {
        Self {
            frames: meter.frames(),
            peak: meter.peak(),
            rms: meter.rms(),
            dc: meter.dc(),
            full_scale_samples: meter.full_scale_samples(),
        }
    }
}

fn score_steps_for_bars(project: &ScoreWindow, bars: u32) -> u64 {
    if usize::try_from(bars).ok() == Some(project.bars()) {
        project.arrangement_steps() as u64
    } else {
        u64::from(bars) * project.time_signature.steps_per_bar() as u64
    }
}

/// Render through the production engine and report pre-protection channel
/// overloads plus exact PCM statistics. No normalization or corrective audio
/// processing is added. Preparation and report allocation stay off the callback.
pub fn render_wav_with_samples_report(
    project: &ScoreWindow,
    samples: SampleBank,
    path: impl AsRef<Path>,
    bars: u32,
    sample_rate: u32,
) -> Result<RenderReport> {
    if !(1..=1_024).contains(&bars) {
        bail!("WAV length must be between 1 and 1024 bars");
    }
    render_schedule_report(
        &[(0, project)],
        0,
        score_steps_for_bars(project, bars),
        samples,
        path,
        sample_rate,
        WriteMode::Replace,
    )
}

/// Render through the production engine and report pre-protection channel
/// overloads plus exact PCM statistics without creating a WAV file.
pub fn render_measure_report(
    project: &ScoreWindow,
    samples: SampleBank,
    bars: u32,
    sample_rate: u32,
) -> Result<RenderReport> {
    if !(1..=1_024).contains(&bars) {
        bail!("WAV length must be between 1 and 1024 bars");
    }
    render_schedule_measure(
        &[(0, project)],
        0,
        score_steps_for_bars(project, bars),
        samples,
        sample_rate,
    )
}

/// Renders `steps` steps from `start_step` in memory and returns its report.
pub fn render_schedule_measure(
    schedule: &[(u64, &ScoreWindow)],
    start_step: u64,
    steps: u64,
    samples: SampleBank,
    sample_rate: u32,
) -> Result<RenderReport> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Shared(samples),
        sample_rate,
    )?
    .render(|_, _| Ok(()))
}

/// Renders `steps` steps from `start_step` into memory, returning both the
/// report and raw stereo 16-bit PCM frames for exact diffing.
pub fn render_schedule_pcm(
    schedule: &[(u64, &ScoreWindow)],
    start_step: u64,
    steps: u64,
    samples: SampleBank,
    sample_rate: u32,
) -> Result<(RenderReport, Vec<[i16; 2]>)> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Shared(samples),
        sample_rate,
    )?
    .collect_frames(|_, pcm| pcm)
}

/// Renders `steps` steps from `start_step` into memory, returning both the
/// report and raw sanitized 32-bit float stereo frames directly from the
/// production engine (before final WAV fade/quantization).
pub fn render_schedule_f32(
    schedule: &[(u64, &ScoreWindow)],
    start_step: u64,
    steps: u64,
    samples: SampleBank,
    sample_rate: u32,
) -> Result<(RenderReport, Vec<[f32; 2]>)> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Shared(samples),
        sample_rate,
    )?
    .collect_frames(|stereo, _| stereo)
}

/// Render `steps` steps from `start_step` through the production engine while watching
/// one Modular Rack `(instrument_id, zone_id)`, returning the live [`RackActivityTelemetry`]
/// captured at the end of the rendered window.
pub fn render_rack_activity_snapshot(
    project: &ScoreWindow,
    samples: SampleBank,
    sample_rate: u32,
    start_step: u64,
    steps: u64,
    instrument_id: u64,
    zone_id: u16,
) -> Result<RackActivityTelemetry> {
    let schedule = [(0u64, project)];
    let plan = RenderPlan::prepare(
        &schedule,
        start_step,
        steps,
        RenderBanks::Shared(samples),
        sample_rate,
    )?;
    let shared = Shared::new_arc();
    shared.rack_watch_zone_id.store(zone_id, Ordering::Release);
    shared.rack_watch_id.store(instrument_id, Ordering::Release);
    let frames = plan.frames;
    let mut engine = plan.start(shared);
    let mut block = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    let mut index = 0u64;
    while index < frames {
        let chunk = (frames - index).min(AUDIO_SUB_BLOCK_FRAMES as u64) as usize;
        engine.render_block(&mut block[..chunk]);
        index += chunk as u64;
    }
    Ok(engine.rack_activity_snapshot())
}

/// Renders `steps` steps from `start_step` in memory with per-segment sample banks
/// (preserving mid-schedule WAV swaps on the same sampler module) and returns its report.
pub fn render_schedule_segments_measure(
    schedule: &[(u64, &ScoreWindow)],
    segment_samples: Vec<SampleBank>,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<RenderReport> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Segments(segment_samples),
        sample_rate,
    )?
    .render(|_, _| Ok(()))
}

/// Renders `steps` steps from `start_step` into memory with per-segment sample banks,
/// returning both the report and raw stereo 16-bit PCM frames.
pub fn render_schedule_segments_pcm(
    schedule: &[(u64, &ScoreWindow)],
    segment_samples: Vec<SampleBank>,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<(RenderReport, Vec<[i16; 2]>)> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Segments(segment_samples),
        sample_rate,
    )?
    .collect_frames(|_, pcm| pcm)
}

/// Renders `steps` steps from `start_step` into memory with per-segment sample banks,
/// returning both the report and raw sanitized 32-bit float stereo frames.
pub fn render_schedule_segments_f32(
    schedule: &[(u64, &ScoreWindow)],
    segment_samples: Vec<SampleBank>,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<(RenderReport, Vec<[f32; 2]>)> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Segments(segment_samples),
        sample_rate,
    )?
    .collect_frames(|stereo, _| stereo)
}

/// Renders `steps` steps from `start_step`, adopting each scheduled score
/// and its corresponding per-segment [`SampleBank`] at its scheduled step.
pub fn render_schedule_segments_report(
    schedule: &[(u64, &ScoreWindow)],
    segment_samples: Vec<SampleBank>,
    start_step: u64,
    steps: u64,
    path: impl AsRef<Path>,
    sample_rate: u32,
    mode: WriteMode,
) -> Result<RenderReport> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Segments(segment_samples),
        sample_rate,
    )?
    .write_wav(WavDestination::new(path.as_ref(), mode))
}

/// Renders `steps` steps from `start_step`, adopting each scheduled score
/// exactly when the transport reaches its step. The first score plays from
/// the start; later ones carry tempo, patch or mixer changes.
pub fn render_schedule_report(
    schedule: &[(u64, &ScoreWindow)],
    start_step: u64,
    steps: u64,
    samples: SampleBank,
    path: impl AsRef<Path>,
    sample_rate: u32,
    mode: WriteMode,
) -> Result<RenderReport> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Shared(samples),
        sample_rate,
    )?
    .write_wav(WavDestination::new(path.as_ref(), mode))
}

/// Render a half-open range of zero-based song bars, optionally to WAV. Measure each
/// float interval before the export fade and quantization, in the same pass
/// that measures the encoded PCM. Only the per-bar meters stay in memory.
pub fn render_bar_range_report(
    score: &ScoreWindow,
    bar_map: &BarMap,
    bars: std::ops::Range<usize>,
    samples: SampleBank,
    path: Option<&Path>,
    sample_rate: u32,
) -> Result<(RenderReport, Vec<StereoSignalMeter>)> {
    ensure!(!bars.is_empty(), "An audition needs at least one bar");
    let start = bar_map.bar_start(bars.start);
    let end = bar_map.bar_start(bars.end);
    let plan = RenderPlan::prepare(
        &[(0, score)],
        start,
        end.saturating_sub(start),
        RenderBanks::Shared(samples),
        sample_rate,
    )?;
    // Round cumulative times, so fractional frames carry across bar boundaries.
    let mut elapsed = 0.0;
    let mut boundaries = bars.clone().map(|bar| {
        elapsed += step_range_seconds(score, bar_map.bar_start(bar), bar_map.bar_end(bar));
        (elapsed * f64::from(sample_rate)).round() as u64
    });
    let mut next = boundaries.next().unwrap_or(plan.frames);
    let mut meters = vec![StereoSignalMeter::default(); bars.len()];
    let mut current = 0;
    let mut frame = 0;
    let mut observe = |stereo| {
        if frame >= next && current + 1 < meters.len() {
            current += 1;
            next = boundaries.next().unwrap_or(u64::MAX);
        }
        meters[current].observe_frame(stereo);
        frame += 1;
    };
    let report = match path {
        Some(path) => {
            plan.write_wav_observing(WavDestination::new(path, WriteMode::Replace), observe)?
        }
        None => plan.render(|stereo, _| {
            observe(stereo);
            Ok(())
        })?,
    };
    Ok((report, meters))
}

fn ensure_riff_wav_stereo_size(frames: u64, bits_per_sample: u16) -> Result<()> {
    let bytes_per_frame = u64::from(bits_per_sample / 8).saturating_mul(2);
    if frames.saturating_mul(bytes_per_frame) > u64::from(u32::MAX) - 64 {
        bail!("WAV would exceed the 4 GiB RIFF limit; reduce duration or sample rate");
    }
    Ok(())
}

/// Hold the destination and its write authority together through finalization.
#[derive(Clone, Copy)]
struct WavDestination<'a> {
    path: &'a Path,
    mode: WriteMode,
}

impl<'a> WavDestination<'a> {
    fn new(path: &'a Path, mode: WriteMode) -> Self {
        Self { path, mode }
    }

    fn publish(self, file: tempfile::NamedTempFile) -> Result<()> {
        publish_named_temp_file(file, self.path, self.mode)
            .with_context(|| format!("Saving WAV {}", self.path.display()))
    }
}

/// Stream, finalize and sync a sibling file before publishing it under the
/// destination policy. Dropping the temporary file cleans up every error path.
fn write_stereo_wav_atomic<T>(
    destination: WavDestination<'_>,
    sample_rate: u32,
    bits_per_sample: u16,
    expected_frames: u64,
    write_samples: impl FnOnce(
        &mut hound::WavWriter<std::io::BufWriter<&mut std::fs::File>>,
    ) -> Result<T>,
) -> Result<T> {
    ensure!(
        (MIN_AUDIO_SAMPLE_RATE..=MAX_AUDIO_SAMPLE_RATE).contains(&sample_rate),
        "WAV sample rate must be between {MIN_AUDIO_SAMPLE_RATE} and {MAX_AUDIO_SAMPLE_RATE} Hz"
    );
    ensure!(
        bits_per_sample == 16 || bits_per_sample == 24,
        "WAV bit depth must be 16 or 24 bits"
    );
    ensure_riff_wav_stereo_size(expected_frames, bits_per_sample)?;
    let dest = destination.path;
    dest.file_name()
        .context("WAV destination needs a filename")?;
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .with_context(|| format!("Creating WAV directory {}", parent.display()))?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Match regular output files, subject to the caller's umask.
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let mut temp = builder
        .prefix(".cadence-")
        .suffix(".wav.tmp")
        .tempfile_in(parent)
        .with_context(|| format!("Creating temporary WAV for {}", dest.display()))?;
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(std::io::BufWriter::new(temp.as_file_mut()), spec)
        .with_context(|| format!("Creating WAV {}", dest.display()))?;
    let value = write_samples(&mut writer)?;
    writer.finalize().context("Finishing WAV file")?;
    temp.as_file()
        .sync_all()
        .with_context(|| format!("Syncing WAV {}", dest.display()))?;
    destination.publish(temp)?;
    Ok(value)
}

fn step_range_seconds(score: &ScoreWindow, from: u64, until: u64) -> f64 {
    if until <= from {
        return 0.0;
    }
    if score.step_bpm.is_empty() {
        return (until - from) as f64 * score.step_seconds();
    }
    let len = score.step_ranges.len();
    if len == 0 {
        return (until - from) as f64 * score.step_seconds();
    }
    if let Some(window) = score.live_window {
        let in_start = from.max(window.start);
        let in_end = until.min(window.end);
        let in_count = in_end.saturating_sub(in_start);
        let outside = (until - from) - in_count;
        let mut secs = if outside > 0 {
            outside as f64 * score.step_seconds()
        } else {
            0.0
        };
        let win_len = window.length();
        if in_count > 0 {
            if win_len == len as u64 {
                let full_cycles = in_count / win_len;
                let rem = (in_count % win_len) as usize;
                if full_cycles > 0 {
                    let cycle_sec: f64 = (0..len)
                        .map(|slot| step_seconds_for_bpm(score.bpm_at(slot)))
                        .sum();
                    secs += full_cycles as f64 * cycle_sec;
                }
                for i in 0..rem {
                    let slot = window.slot(in_start + i as u64).min(len - 1);
                    secs += step_seconds_for_bpm(score.bpm_at(slot));
                }
            } else {
                for step in in_start..in_end {
                    let slot = window.slot(step).min(len - 1);
                    secs += step_seconds_for_bpm(score.bpm_at(slot));
                }
            }
        }
        return secs;
    }
    let len_u64 = len as u64;
    if score.end_rule == EndRule::Continue {
        let mut secs = 0.0;
        let in_end = until.min(len_u64);
        if from < in_end {
            for step in from..in_end {
                secs += step_seconds_for_bpm(score.bpm_at(step as usize));
            }
        }
        let after = until.saturating_sub(from.max(len_u64));
        if after > 0 {
            secs += after as f64 * score.step_seconds();
        }
        return secs;
    }
    let count = until - from;
    let full_cycles = count / len_u64;
    let rem = (count % len_u64) as usize;
    let mut secs = 0.0;
    if full_cycles > 0 {
        let cycle_sec: f64 = (0..len)
            .map(|slot| step_seconds_for_bpm(score.bpm_at(slot)))
            .sum();
        secs += full_cycles as f64 * cycle_sec;
    }
    let start_slot = (from % len_u64) as usize;
    for i in 0..rem {
        let slot = (start_slot + i) % len;
        secs += step_seconds_for_bpm(score.bpm_at(slot));
    }
    secs
}

/// A replay can share one bank or switch banks atomically with each published score.
enum RenderBanks {
    Shared(SampleBank),
    Segments(Vec<SampleBank>),
}

/// Prepared off the audio thread. The initial controls, sample bank and reported duration
/// all refer to the same half-open slice of the schedule.
struct RenderPlan<'a> {
    initial: &'a ScoreWindow,
    samples: SampleBank,
    changes: Vec<(u64, &'a ScoreWindow, Option<SampleBank>)>,
    sample_rate: u32,
    start_step: u64,
    steps: u64,
    frames: u64,
}

impl<'a> RenderPlan<'a> {
    fn prepare(
        schedule: &[(u64, &'a ScoreWindow)],
        start_step: u64,
        steps: u64,
        mut banks: RenderBanks,
        sample_rate: u32,
    ) -> Result<Self> {
        ensure!(!schedule.is_empty(), "Render needs a score");
        ensure!(
            schedule.windows(2).all(|w| w[0].0 <= w[1].0),
            "Render schedule must be ordered"
        );
        ensure!(
            (MIN_AUDIO_SAMPLE_RATE..=MAX_AUDIO_SAMPLE_RATE).contains(&sample_rate),
            "WAV sample rate must be between {MIN_AUDIO_SAMPLE_RATE} and {MAX_AUDIO_SAMPLE_RATE} Hz"
        );
        ensure!(steps > 0, "Render needs at least one step");
        let end = start_step
            .checked_add(steps)
            .context("Render step range overflowed u64")?;
        // Reject impossible spans before traversing a variable-tempo ring.
        let min_frames = steps as f64
            * step_seconds_for_bpm(cadence_core::dsp::MAX_TEMPO_BPM)
            * f64::from(sample_rate);
        ensure_riff_wav_stereo_size(min_frames.floor() as u64, 16)?;
        match &mut banks {
            RenderBanks::Shared(bank) => sort_sample_bank(bank),
            RenderBanks::Segments(segments) => {
                ensure!(
                    segments.len() == schedule.len(),
                    "Per-segment sample banks ({}) must match schedule segments ({})",
                    segments.len(),
                    schedule.len()
                );
                for bank in segments {
                    sort_sample_bank(bank);
                }
            }
        }
        for (index, (_, score)) in schedule.iter().enumerate() {
            let bank = match &banks {
                RenderBanks::Shared(bank) => bank,
                RenderBanks::Segments(segments) => &segments[index],
            };
            score.validate()?;
            ensure_sample_bank_ready(score, bank)?;
        }

        // Before the first scheduled change, the first score is already in force.
        // At a shared boundary the last publication wins, including at the render start.
        let first = schedule
            .partition_point(|(at, _)| *at <= start_step)
            .saturating_sub(1);
        let past_last = schedule.partition_point(|(at, _)| *at < end).max(first + 1);
        let active = &schedule[first..past_last];
        let initial = active[0].1;
        let samples = match &mut banks {
            RenderBanks::Shared(bank) => std::mem::take(bank),
            RenderBanks::Segments(segments) => std::mem::take(&mut segments[first]),
        };
        let mut changes = Vec::with_capacity(active.len() - 1);
        let mut duration = 0.0;
        let mut from = start_step;
        for (index, &(_, score)) in active.iter().enumerate() {
            let until = active.get(index + 1).map_or(end, |(next, _)| *next);
            if until > from {
                duration += step_range_seconds(score, from, until) * f64::from(sample_rate);
                if index > 0 {
                    let update = match &mut banks {
                        RenderBanks::Shared(_) => None,
                        RenderBanks::Segments(segments) => {
                            Some(std::mem::take(&mut segments[first + index]))
                        }
                    };
                    changes.push((from, score, update));
                }
            }
            from = until;
        }
        let frames = duration.round() as u64;
        ensure_riff_wav_stereo_size(frames, 16)?;
        Ok(Self {
            initial,
            samples,
            changes,
            sample_rate,
            start_step,
            steps,
            frames,
        })
    }

    fn start(self, shared: Arc<Shared>) -> Engine {
        shared.playing.store(true, Ordering::Release);
        Engine::new_at_step(
            self.initial.clone(),
            self.samples,
            self.sample_rate,
            self.start_step,
            shared,
        )
    }

    fn collect_frames<T>(
        self,
        select: impl Fn([f32; 2], [i16; 2]) -> T,
    ) -> Result<(RenderReport, Vec<T>)> {
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(usize::try_from(self.frames)?)
            .context("Allocating render frames")?;
        let report = self.render(|stereo, pcm| {
            frames.push(select(stereo, pcm));
            Ok(())
        })?;
        Ok((report, frames))
    }

    fn write_wav(self, destination: WavDestination<'_>) -> Result<RenderReport> {
        self.write_wav_observing(destination, |_| {})
    }

    fn write_wav_observing(
        self,
        destination: WavDestination<'_>,
        mut observe: impl FnMut([f32; 2]),
    ) -> Result<RenderReport> {
        write_stereo_wav_atomic(destination, self.sample_rate, 16, self.frames, |writer| {
            self.render(|stereo, pcm| {
                observe(stereo);
                for sample in pcm {
                    writer.write_sample(sample)?;
                }
                Ok(())
            })
        })
    }

    fn render(
        mut self,
        mut sink: impl FnMut([f32; 2], [i16; 2]) -> Result<()>,
    ) -> Result<RenderReport> {
        let Self {
            initial: first,
            start_step,
            steps,
            frames,
            sample_rate,
            ..
        } = self;
        let mut upcoming = std::mem::take(&mut self.changes).into_iter().peekable();
        let mut engine = self.start(Shared::new_arc());
        let fade_frames = end_fade_frames(sample_rate);
        let tail_start_frame = frames.saturating_sub(u64::from(sample_rate) / 2);
        let tail_end_frame = frames.saturating_sub(u64::from(sample_rate) / 100);
        let mut output = StereoSignalMeter::default();
        let mut tail = StereoSignalMeter::default();
        let mut block = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let mut index = 0u64;
        while index < frames {
            // Publish after the previous step played and before this one does;
            // the engine adopts pending scores at the start of each step.
            while let Some((_, score, seg_samples)) =
                upcoming.next_if(|(at, _, _)| engine.play_step() >= *at)
            {
                engine.publish_score_update(score.clone(), seg_samples);
            }
            let chunk = (frames - index).min(AUDIO_SUB_BLOCK_FRAMES as u64) as usize;
            let rendered = if upcoming.peek().is_some() {
                engine.render_sub_block(&mut block[..chunk])
            } else {
                engine.render_block(&mut block[..chunk]);
                chunk
            };
            for &raw in &block[..rendered] {
                let stereo = raw.map(sanitize_sample);
                let fade = end_fade_gain(index, frames, fade_frames);
                // NaN-safe clamp strictly at the final i16 WAV conversion boundary.
                let pcm = stereo.map(|sample| quantize_pcm_i16(sample.clamp(-1.0, 1.0) * fade));
                sink(stereo, pcm)?;
                output.observe_pcm16(pcm);
                if (tail_start_frame..tail_end_frame).contains(&index) {
                    tail.observe_pcm16(pcm);
                }
                index += 1;
            }
        }
        let (racks, effects) = engine.collect_render_telemetry();
        let report_bars = if start_step == 0 && steps == first.arrangement_steps() as u64 {
            first.bars() as u32
        } else {
            steps.div_ceil(first.time_signature.steps_per_bar() as u64) as u32
        };
        Ok(RenderReport {
            bars: report_bars,
            sample_rate,
            frames,
            racks,
            effects,
            output: RenderSignalReport::from_pcm(output),
            tail: RenderSignalReport::from_pcm(tail),
            tail_start_frame,
            tail_end_frame,
        })
    }
}

#[inline]
fn end_fade_frames(sample_rate: u32) -> usize {
    (sample_rate as usize / 200).max(1)
}

#[inline]
fn end_fade_gain(index: u64, total_frames: u64, fade_frames: usize) -> f32 {
    if fade_frames == 0 || total_frames.saturating_sub(index) > fade_frames as u64 {
        return 1.0;
    }
    let rem_after = total_frames.saturating_sub(index).saturating_sub(1) as usize;
    linear_fade_out_gain(fade_frames.saturating_sub(rem_after), fade_frames)
}

/// Render an exact step span `[start_step, start_step + steps)` from `score` to a stereo
/// 16-bit WAV sample, creating parent directories and refusing to overwrite an existing file.
pub fn render_bounce_wav(
    score: &ScoreWindow,
    samples: SampleBank,
    start_step: u64,
    steps: u64,
    path: impl AsRef<Path>,
    sample_rate: u32,
) -> Result<RenderReport> {
    RenderPlan::prepare(
        &[(0, score)],
        start_step,
        steps,
        RenderBanks::Shared(samples),
        sample_rate,
    )?
    .write_wav(WavDestination::new(path.as_ref(), WriteMode::CreateNew))
}

/// Output paths and master telemetry from a multi-track stem export.
#[derive(Clone, Debug)]
pub struct StemExportSummary {
    pub master_path: std::path::PathBuf,
    pub stem_paths: Vec<std::path::PathBuf>,
    pub master_report: RenderReport,
}

fn sanitize_stem_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if (ch.is_whitespace() || ch == '-' || ch == '_')
            && !out.ends_with('-')
            && !out.is_empty()
        {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "Rack".into()
    } else {
        trimmed.to_string()
    }
}

/// Export `00-Master.wav` plus one isolated stereo WAV per active `Audio` channel
/// (`01-<Name>.wav`, `02-<Name>.wav`, ...) using an explicit compiled filter groove bank.
#[allow(clippy::too_many_arguments)]
pub fn render_stems_with_grooves_and_samples_report(
    project: &Project,
    flags: &LiveFlags,
    grooves: &Arc<[CompiledFilterPattern]>,
    samples: SampleBank,
    out_dir: impl AsRef<Path>,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<StemExportSummary> {
    render_stems_inner(
        project,
        flags,
        grooves,
        samples,
        out_dir,
        start_step,
        steps,
        sample_rate,
    )
}

/// Export `00-Master.wav` plus one isolated stereo WAV per active `Audio` channel
/// (`01-<Name>.wav`, `02-<Name>.wav`, ...) through the exact production mixer & FX graph.
///
/// Compiles all stem jobs deterministically upfront and renders independent WAVs in
/// parallel across scoped worker threads capped to [`std::thread::available_parallelism`],
/// preserving deterministic filenames, `stem_paths` order, and error propagation.
pub fn render_stems_with_samples_report(
    project: &Project,
    flags: &LiveFlags,
    samples: SampleBank,
    out_dir: impl AsRef<Path>,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<StemExportSummary> {
    let grooves = FilterGrooveCatalog::empty_compiled();
    render_stems_inner(
        project,
        flags,
        &grooves,
        samples,
        out_dir,
        start_step,
        steps,
        sample_rate,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_stems_inner(
    project: &Project,
    flags: &LiveFlags,
    grooves: &Arc<[CompiledFilterPattern]>,
    samples: SampleBank,
    out_dir: impl AsRef<Path>,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<StemExportSummary> {
    let dir = out_dir.as_ref();
    let master_score = project.compile_with_grooves(flags, &[], Arc::clone(grooves))?;
    const MASTER_FILE: &str = "00-Master.wav";

    let is_ancestor_bus_muted = |mut out: RackRef| -> bool {
        for _ in 0..MAX_RACKS {
            let RackRef::Rack(bid) = out else {
                return false;
            };
            if flags.rack_muted(RackRef::Rack(bid)) {
                return true;
            }
            let Some(bus) = project.rack(bid) else {
                return false;
            };
            if bus.role() != RackRole::Bus {
                return false;
            }
            out = bus.out().output();
        }
        false
    };

    let mut jobs = vec![(master_score, MASTER_FILE.to_owned())];
    let mut stem_paths = Vec::new();
    for rack in project.voice_racks() {
        if flags.rack_muted(RackRef::Rack(rack.id)) || is_ancestor_bus_muted(rack.out().output()) {
            continue;
        }
        let mut solo_flags = flags.clone();
        solo_flags.solo_racks.clear();
        solo_flags.solo_racks.insert(rack.id);
        let stem_score = project.compile_with_grooves(&solo_flags, &[], Arc::clone(grooves))?;
        let filename = format!("{:02}-{}.wav", jobs.len(), sanitize_stem_name(&rack.name));
        stem_paths.push(dir.join(&filename));
        jobs.push((stem_score, filename));
    }

    let master_report = publish_directory(dir, |stage| {
        render_stem_jobs(&jobs, &samples, stage, start_step, steps, sample_rate)
    })?;
    Ok(StemExportSummary {
        master_path: dir.join(MASTER_FILE),
        stem_paths,
        master_report,
    })
}

fn render_stem_jobs(
    jobs: &[(ScoreWindow, String)],
    samples: &SampleBank,
    stage: &Path,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<RenderReport> {
    use std::sync::atomic::AtomicUsize;
    let render = |(score, name): &(ScoreWindow, String)| {
        render_schedule_report(
            &[(0, score)],
            start_step,
            steps,
            samples.clone(),
            stage.join(name),
            sample_rate,
            WriteMode::CreateNew,
        )
    };
    let worker_count = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .clamp(1, jobs.len());

    let mut outcomes: Vec<Option<Result<RenderReport>>> = (0..jobs.len()).map(|_| None).collect();
    if worker_count <= 1 {
        for (idx, job) in jobs.iter().enumerate() {
            outcomes[idx] = Some(render(job));
        }
    } else {
        type StemJobOutcome = (usize, Result<RenderReport>);
        let next_job = AtomicUsize::new(0);
        let batches: Vec<Result<Vec<StemJobOutcome>>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..worker_count)
                .map(|_| {
                    let next_job = &next_job;
                    scope.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = next_job.fetch_add(1, Ordering::Relaxed);
                            let Some(job) = jobs.get(idx) else {
                                break;
                            };
                            local.push((idx, render(job)));
                        }
                        local
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .map_err(|_| anyhow::anyhow!("Stem export worker panicked"))
                })
                .collect()
        });
        for batch in batches {
            for (idx, res) in batch? {
                if let Some(slot) = outcomes.get_mut(idx) {
                    *slot = Some(res);
                }
            }
        }
    }

    let mut master_report = None;
    for (idx, outcome) in outcomes.into_iter().enumerate() {
        let report =
            outcome.with_context(|| format!("Missing render result for stem job {idx}"))??;
        if idx == 0 {
            master_report = Some(report);
        }
    }
    master_report.context("Missing master render report")
}

/// Atomically write stereo 32-bit float frames to a 16-bit PCM WAV file, applying
/// NaN-safe clamping (`[-1.0, 1.0]`) strictly at the final `i16` quantization boundary.
pub fn write_stereo_wav_16bit(
    path: impl AsRef<Path>,
    sample_rate: u32,
    frames: &[[f32; 2]],
    apply_end_fade: bool,
) -> Result<RenderSignalReport> {
    let total = frames.len() as u64;
    let fade_frames = if apply_end_fade {
        end_fade_frames(sample_rate)
    } else {
        0
    };
    write_stereo_wav_atomic(
        WavDestination::new(path.as_ref(), WriteMode::Replace),
        sample_rate,
        16,
        total,
        |writer| {
            let mut stats = StereoSignalMeter::default();
            for (idx, &stereo) in frames.iter().enumerate() {
                let fade = end_fade_gain(idx as u64, total, fade_frames);
                let pcm =
                    stereo.map(|s| quantize_pcm_i16(sanitize_sample(s).clamp(-1.0, 1.0) * fade));
                writer.write_sample(pcm[0])?;
                writer.write_sample(pcm[1])?;
                stats.observe_pcm16(pcm);
            }
            Ok(RenderSignalReport::from_pcm(stats))
        },
    )
}

pub use cadence_core::sampler::RecordedWavStats;
/// Atomically write stereo 32-bit float frames to a 24-bit signed PCM WAV file,
/// clamping strictly to `[-1.0, 1.0]` at the final `i24` quantization boundary.
pub fn write_stereo_wav_24bit(
    path: impl AsRef<Path>,
    sample_rate: u32,
    frames: &[[f32; 2]],
) -> Result<RecordedWavStats> {
    write_pcm24(
        WavDestination::new(path.as_ref(), WriteMode::Replace),
        sample_rate,
        frames,
    )
}

fn write_pcm24(
    destination: WavDestination<'_>,
    sample_rate: u32,
    frames: &[[f32; 2]],
) -> Result<RecordedWavStats> {
    ensure!(
        !frames.is_empty(),
        "Cannot write an empty 24-bit WAV recording"
    );
    let total = frames.len() as u64;
    write_stereo_wav_atomic(destination, sample_rate, 24, total, |writer| {
        let mut peak = [0.0_f64; 2];
        let mut full_scale = 0_u64;
        for &stereo in frames {
            for (ch, s) in stereo.into_iter().enumerate() {
                let quant = quantize_pcm_i24(s);
                let norm = f64::from(quant).abs() / PCM_24_MAX;
                peak[ch] = peak[ch].max(norm);
                if quant.unsigned_abs() >= PCM_24_MAX as u32 {
                    full_scale += 1;
                }
                writer.write_sample(quant)?;
            }
        }
        Ok(RecordedWavStats {
            frames: total,
            sample_rate,
            duration_sec: total as f64 / f64::from(sample_rate.max(1)),
            peak_left_db: cadence_core::dsp::lin_to_db_f64(peak[0]),
            peak_right_db: cadence_core::dsp::lin_to_db_f64(peak[1]),
            full_scale_samples: full_scale,
        })
    })
}

/// Apply round-trip latency compensation (`trim_leading_frames > 0` skips leading frames,
/// `< 0` prepends bounded silence), smooth 1.5 ms edge micro-ramps to prevent clicks, and
/// atomically publish a new 24-bit stereo WAV recording without replacing an existing file.
pub fn finalize_recording_wav(
    frames: &[[f32; 2]],
    sample_rate: u32,
    trim_leading_frames: isize,
    dest: impl AsRef<Path>,
) -> Result<RecordedWavStats> {
    ensure!(
        !frames.is_empty(),
        "No audio frames were captured for recording"
    );
    let mut processed: Vec<[f32; 2]> = if trim_leading_frames > 0 {
        let skip = (trim_leading_frames as usize).min(frames.len().saturating_sub(1));
        frames[skip..].to_vec()
    } else if trim_leading_frames < 0 {
        let pad = ((-trim_leading_frames) as usize).min(sample_rate as usize);
        let mut out = Vec::with_capacity(pad + frames.len());
        out.resize(pad, [0.0, 0.0]);
        out.extend_from_slice(frames);
        out
    } else {
        frames.to_vec()
    };

    // Short 1.5 ms edge ramps eliminate start/stop clicks while keeping musical transients intact.
    let ramp = ((f64::from(sample_rate) * 0.0015).round() as usize).min(processed.len() / 4);
    apply_stereo_edge_fades(&mut processed, ramp, ramp);
    write_pcm24(
        WavDestination::new(dest.as_ref(), WriteMode::CreateNew),
        sample_rate,
        &processed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_stem_sample_keeps_the_completed_master_private() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("stems");
        let master = Project::demo().compile().unwrap();
        let missing = crate::test_fixtures::kitchen_sink_fixture(8_000).score;
        let jobs = [
            (master, "00-Master.wav".into()),
            (missing, "01-Drums.wav".into()),
        ];
        let result = publish_directory(&target, |stage| {
            let result = render_stem_jobs(&jobs, &Vec::new(), stage, 0, 1, 8_000);
            assert!(stage.join("00-Master.wav").is_file());
            result
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn generated_samples_preserve_existing_audio_and_exports_replace_it() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("take.wav");
        let frames = [[0.25, -0.25]; 64];
        let fx = crate::test_fixtures::kitchen_sink_fixture(8_000);

        finalize_recording_wav(&frames, 8_000, 0, &dest).unwrap();
        let recorded = std::fs::read(&dest).unwrap();
        for err in [
            finalize_recording_wav(&frames, 8_000, 4, &dest).unwrap_err(),
            render_bounce_wav(&fx.score, fx.samples.clone(), 0, 1, &dest, 8_000).unwrap_err(),
        ] {
            assert_eq!(
                err.downcast_ref::<std::io::Error>().unwrap().kind(),
                std::io::ErrorKind::AlreadyExists
            );
            assert_eq!(std::fs::read(&dest).unwrap(), recorded);
            assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        }

        render_schedule_report(
            &[(0, &fx.score)],
            0,
            1,
            fx.samples,
            &dest,
            8_000,
            WriteMode::Replace,
        )
        .unwrap();
        assert_eq!(
            hound::WavReader::open(&dest)
                .unwrap()
                .spec()
                .bits_per_sample,
            16
        );
        write_stereo_wav_24bit(&dest, 8_000, &frames).unwrap();
        assert_eq!(
            hound::WavReader::open(&dest)
                .unwrap()
                .spec()
                .bits_per_sample,
            24
        );
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn a_name_claimed_mid_render_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("bounce.wav");
        let err = write_stereo_wav_atomic(
            WavDestination::new(&dest, WriteMode::CreateNew),
            8_000,
            16,
            1,
            |writer| {
                writer.write_sample(1_i16)?;
                writer.write_sample(-1_i16)?;
                assert!(!dest.exists());
                std::fs::write(&dest, b"another recording")?;
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(
            err.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&dest).unwrap(), b"another recording");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn explicit_wav_replace_aborts_if_destination_changes_mid_render() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("export.wav");
        std::fs::write(&dest, b"original wav").unwrap();
        let expected = cadence_core::store::file_identity(&dest).unwrap();

        let err = write_stereo_wav_atomic(
            WavDestination::new(&dest, WriteMode::ReplaceMatching(expected)),
            8_000,
            16,
            1,
            |writer| {
                writer.write_sample(1_i16)?;
                writer.write_sample(-1_i16)?;
                // Competing writer mutates destination while render is in progress.
                std::fs::write(&dest, b"competing export")?;
                Ok(())
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("Saving WAV"));
        assert_eq!(std::fs::read(&dest).unwrap(), b"competing export");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn interrupted_wav_writes_drop_the_temporary_file_before_returning() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("interrupted.wav");
        for destination in [
            WavDestination::new(&dest, WriteMode::CreateNew),
            WavDestination::new(&dest, WriteMode::Replace),
        ] {
            let result: Result<()> = write_stereo_wav_atomic(destination, 8_000, 16, 1, |writer| {
                writer.write_sample(1_i16)?;
                bail!("interrupted")
            });
            assert!(result.is_err());
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
    }

    #[test]
    fn render_schedule_creates_parent_dirs_and_guards_step_overflow() {
        let dir = tempfile::tempdir().unwrap();
        let fx = crate::test_fixtures::kitchen_sink_fixture(8_000);

        // Missing nested parent directories are created automatically by the atomic WAV pipeline.
        let nested_wav = dir.path().join("nested/exports/out.wav");
        let report = render_schedule_report(
            &[(0, &fx.score)],
            0,
            16,
            fx.samples.clone(),
            &nested_wav,
            8_000,
            WriteMode::CreateNew,
        )
        .unwrap();
        assert!(nested_wav.is_file());
        assert_eq!(report.sample_rate, 8_000);
        assert!(report.frames > 0);

        // Overflowing `start_step + steps` returns a clean error instead of wrapping or panicking.
        let err = RenderPlan::prepare(
            &[(0, &fx.score)],
            u64::MAX - 4,
            16,
            RenderBanks::Shared(fx.samples),
            8_000,
        );
        assert!(err.is_err());
    }
}
