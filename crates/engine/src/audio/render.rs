//! Deterministic offline WAV rendering and signal telemetry.
use super::engine::Engine;
use super::shared::*;
use super::*;
use cadence_core::assets::ensure_sample_bank_ready;
use cadence_core::dsp::{
    apply_stereo_edge_fades, linear_fade_out_gain, pcm_i16_level, quantize_pcm_i16,
    sanitize_sample, StereoSignalMeter, AUDIO_SUB_BLOCK_FRAMES,
};
use cadence_core::filter_patterns::{CompiledFilterPattern, FilterGrooveCatalog};
use cadence_core::material::{BarMap, Project};
use cadence_core::mixer::{EffectKind, LiveFlags};
use cadence_core::runtime::{
    sort_sample_bank, RackActivityTelemetry, SampleBank, MAX_AUDIO_SAMPLE_RATE,
    MIN_AUDIO_SAMPLE_RATE,
};
use cadence_core::score::ScoreWindow;
use cadence_core::stems::StemFiles;
use cadence_core::store::Destination;
use cadence_core::wav::{WavFormat, WavSpec, WavWriter};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The WAV file, or folder of them, that a render leaves behind.
#[derive(Clone, Copy, Debug)]
pub struct WavOutput<'a> {
    pub destination: &'a Destination,
    pub format: WavFormat,
    pub sample_rate: u32,
}

pub fn render_wav_with_samples(
    project: &ScoreWindow,
    samples: SampleBank,
    output: WavOutput<'_>,
    bars: u32,
) -> Result<()> {
    render_wav_with_samples_report(project, samples, output, bars).map(|_| ())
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

/// Measurements of one stretch of audio, where 1.0 is full scale. RMS and DC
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
    /// The mix as it reaches the file, with its true peaks.
    pub mix: RenderSignalReport,
    /// The samples as the file stores them. A render that writes no file measures them at 16 bits.
    pub output: RenderSignalReport,
    /// Last 500 ms, excluding the final 10 ms so the exporter fade cannot hide
    /// an unfinished effect/release tail. Frame bounds are half-open.
    pub tail: RenderSignalReport,
    pub tail_start_frame: u64,
    pub tail_end_frame: u64,
}

impl From<StereoSignalMeter> for RenderSignalReport {
    fn from(meter: StereoSignalMeter) -> Self {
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
    output: WavOutput<'_>,
    bars: u32,
) -> Result<RenderReport> {
    if !(1..=1_024).contains(&bars) {
        bail!("WAV length must be between 1 and 1024 bars");
    }
    render_schedule_report(
        &[(0, project)],
        0,
        score_steps_for_bars(project, bars),
        samples,
        output,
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
    .measure(|_| ())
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
    .measure(|_| ())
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
    output: WavOutput<'_>,
) -> Result<RenderReport> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Segments(segment_samples),
        output.sample_rate,
    )?
    .write_wav(output, SONG_DITHER)
}

/// Renders `steps` steps from `start_step`, adopting each scheduled score
/// exactly when the transport reaches its step. The first score plays from
/// the start; later ones carry tempo, patch or mixer changes.
pub fn render_schedule_report(
    schedule: &[(u64, &ScoreWindow)],
    start_step: u64,
    steps: u64,
    samples: SampleBank,
    output: WavOutput<'_>,
) -> Result<RenderReport> {
    render_one_of_several(schedule, start_step, steps, samples, output, SONG_DITHER)
}

/// [`render_schedule_report`] for a file that will be mixed with others, whose dither needs a
/// stream of its own.
fn render_one_of_several(
    schedule: &[(u64, &ScoreWindow)],
    start_step: u64,
    steps: u64,
    samples: SampleBank,
    output: WavOutput<'_>,
    dither_stream: u32,
) -> Result<RenderReport> {
    RenderPlan::prepare(
        schedule,
        start_step,
        steps,
        RenderBanks::Shared(samples),
        output.sample_rate,
    )?
    .write_wav(output, dither_stream)
}

/// Render a half-open range of zero-based song bars, optionally to WAV. Measure each
/// float interval before the export fade and quantization, in the same pass
/// that measures the encoded PCM. Only the per-bar meters stay in memory.
pub fn render_bar_range_report(
    score: &ScoreWindow,
    bar_map: &BarMap,
    bars: std::ops::Range<usize>,
    samples: SampleBank,
    destination: Option<&Destination>,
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
    let observe = |stereo| {
        if frame >= next && current + 1 < meters.len() {
            current += 1;
            next = boundaries.next().unwrap_or(u64::MAX);
        }
        meters[current].observe_frame(stereo);
        frame += 1;
    };
    let report = match destination {
        Some(destination) => {
            let output = WavOutput {
                destination,
                format: PLAIN_PCM16,
                sample_rate,
            };
            plan.write_wav_observing(output, SONG_DITHER, observe)?
        }
        None => plan.measure(observe)?,
    };
    Ok((report, meters))
}

/// A stereo WAV being written to disk.
type StereoWav<'a> = WavWriter<std::io::BufWriter<&'a mut std::fs::File>, 2>;

/// 16 bits rounded to the nearest step, for files that are measured rather than released.
const PLAIN_PCM16: WavFormat = WavFormat::Pcm16 { dither: false };

/// The most stereo frames a WAV can hold, at its smallest depth.
const MAX_RENDER_FRAMES: f64 = (u32::MAX / 4) as f64;

/// The dither of a file that stands alone. Stems count up from here.
const SONG_DITHER: u32 = 0;

/// Stream a WAV to `destination`, where it appears once it is finished.
fn write_stereo_wav<T>(
    destination: &Destination,
    spec: WavSpec,
    write_samples: impl FnOnce(&mut StereoWav<'_>) -> Result<T>,
) -> Result<T> {
    spec.check(2)?;
    destination.write_with(|file| {
        let mut wav = WavWriter::new(std::io::BufWriter::new(file), spec, &[])
            .context("Starting WAV file")?;
        let value = write_samples(&mut wav)?;
        wav.finish().context("Finishing WAV file")?;
        Ok(value)
    })
}

fn step_range_seconds(score: &ScoreWindow, from: u64, until: u64) -> f64 {
    if until <= from {
        return 0.0;
    }
    if score.step_bpm.is_empty() {
        return (until - from) as f64 * score.step_seconds();
    }
    let len = score.arrangement_steps();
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
            "Render sample rate must be between {MIN_AUDIO_SAMPLE_RATE} and {MAX_AUDIO_SAMPLE_RATE} Hz"
        );
        ensure!(steps > 0, "Render needs at least one step");
        let end = start_step
            .checked_add(steps)
            .context("Render step range overflowed u64")?;
        // Reject impossible spans before traversing a variable-tempo ring.
        let min_frames = steps as f64
            * step_seconds_for_bpm(cadence_core::dsp::MAX_TEMPO_BPM)
            * f64::from(sample_rate);
        ensure!(
            min_frames <= MAX_RENDER_FRAMES,
            "Render is longer than a WAV can hold; reduce duration or sample rate"
        );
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

    /// Render to memory, keeping what `select` takes from each frame and its 16-bit rounding.
    fn collect_frames<T>(
        self,
        select: impl Fn([f32; 2], [i16; 2]) -> T,
    ) -> Result<(RenderReport, Vec<T>)> {
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(usize::try_from(self.frames)?)
            .context("Allocating render frames")?;
        let report = self.render(|stereo, faded| {
            let pcm = faded.map(quantize_pcm_i16);
            frames.push(select(stereo, pcm));
            Ok(pcm.map(pcm_i16_level))
        })?;
        Ok((report, frames))
    }

    /// Render without keeping the audio, showing each float frame to `observe`.
    fn measure(self, mut observe: impl FnMut([f32; 2])) -> Result<RenderReport> {
        self.render(|stereo, faded| {
            observe(stereo);
            Ok(faded.map(|sample| pcm_i16_level(quantize_pcm_i16(sample))))
        })
    }

    fn write_wav(self, output: WavOutput<'_>, dither_stream: u32) -> Result<RenderReport> {
        self.write_wav_observing(output, dither_stream, |_| {})
    }

    fn write_wav_observing(
        self,
        output: WavOutput<'_>,
        dither_stream: u32,
        mut observe: impl FnMut([f32; 2]),
    ) -> Result<RenderReport> {
        let spec = WavSpec {
            format: output.format,
            sample_rate: self.sample_rate,
            frames: self.frames,
            dither_stream,
        };
        write_stereo_wav(output.destination, spec, |wav| {
            self.render(|stereo, faded| {
                observe(stereo);
                wav.write_frame(faded)
            })
        })
    }

    /// Run the engine over the plan. `store` receives each float frame and the same frame with
    /// the end fade, and returns what it stored.
    fn render(
        mut self,
        mut store: impl FnMut([f32; 2], [f32; 2]) -> Result<[f64; 2]>,
    ) -> Result<RenderReport> {
        let Self {
            initial: first,
            start_step,
            steps,
            frames,
            sample_rate,
            ..
        } = self;
        let changes = std::mem::take(&mut self.changes);
        let engine = self.start(Shared::new_arc());
        let fade_frames = end_fade_frames(sample_rate);
        let tail_start_frame = frames.saturating_sub(u64::from(sample_rate) / 2);
        let tail_end_frame = frames.saturating_sub(u64::from(sample_rate) / 100);
        let mut mix = StereoSignalMeter::default();
        let mut output = StereoSignalMeter::default();
        let mut tail = StereoSignalMeter::default();
        let mut index = 0u64;
        let (racks, effects) = engine.render_interval(frames, changes, |raw| {
            let stereo = raw.map(sanitize_sample);
            let fade = end_fade_gain(index, frames, fade_frames);
            let faded = stereo.map(|sample| sample * fade);
            let stored = store(stereo, faded)?;
            mix.observe_frame(faded);
            output.observe_stored(stored);
            if (tail_start_frame..tail_end_frame).contains(&index) {
                tail.observe_stored(stored);
            }
            index += 1;
            Ok(())
        })?;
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
            mix: mix.into(),
            output: output.into(),
            tail: tail.into(),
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

/// Render an exact step span `[start_step, start_step + steps)` from `score` to a stereo WAV
/// sample, creating parent directories and refusing to overwrite an existing file. It comes back
/// into the song as an instrument, so it keeps the float mix as it is.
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
    .write_wav(
        WavOutput {
            destination: &Destination::unused(path.as_ref()),
            format: WavFormat::Float32,
            sample_rate,
        },
        SONG_DITHER,
    )
}

/// Output paths and master telemetry from a multi-track stem export.
#[derive(Clone, Debug)]
pub struct StemExportSummary {
    pub master: RenderedFile,
    pub stems: Vec<RenderedFile>,
}

/// One file of an export, and what it holds.
#[derive(Clone, Debug)]
pub struct RenderedFile {
    pub path: std::path::PathBuf,
    pub report: RenderReport,
}

/// Export `00-Master.wav` plus one isolated stereo WAV per active `Audio` channel
/// (`01-<Name>.wav`, `02-<Name>.wav`, ...) using an explicit compiled filter groove bank.
pub fn render_stems_with_grooves_and_samples_report(
    project: &Project,
    flags: &LiveFlags,
    grooves: &Arc<[CompiledFilterPattern]>,
    samples: SampleBank,
    output: WavOutput<'_>,
    start_step: u64,
    steps: u64,
) -> Result<StemExportSummary> {
    render_stems_inner(project, flags, grooves, samples, output, start_step, steps)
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
    output: WavOutput<'_>,
    start_step: u64,
    steps: u64,
) -> Result<StemExportSummary> {
    let grooves = FilterGrooveCatalog::empty_compiled();
    render_stems_inner(project, flags, &grooves, samples, output, start_step, steps)
}

fn render_stems_inner(
    project: &Project,
    flags: &LiveFlags,
    grooves: &Arc<[CompiledFilterPattern]>,
    samples: SampleBank,
    output: WavOutput<'_>,
    start_step: u64,
    steps: u64,
) -> Result<StemExportSummary> {
    use std::sync::atomic::AtomicUsize;

    let folder = output.destination;
    let files = StemFiles::new(project, flags, folder.path());
    if !folder.replaces() {
        // Refuse before rendering any of them, rather than partway through.
        for path in files.paths() {
            ensure!(!path.exists(), "{} already exists", path.display());
        }
    }
    let at = |path: &Path| folder.with_path(path);

    let master_score = project.compile_with_grooves(flags, &[], Arc::clone(grooves))?;
    let mut jobs = vec![(master_score, at(&files.master))];
    for stem in &files.stems {
        let mut solo_flags = flags.clone();
        solo_flags.solo_racks.clear();
        solo_flags.solo_racks.insert(stem.rack);
        let score = project.compile_with_grooves(&solo_flags, &[], Arc::clone(grooves))?;
        jobs.push((score, at(&stem.path)));
    }

    let worker_count = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .clamp(1, jobs.len());

    let render_job = |idx: usize, (score, destination): &(ScoreWindow, Destination)| {
        render_one_of_several(
            &[(0, score)],
            start_step,
            steps,
            samples.clone(),
            WavOutput {
                destination,
                ..output
            },
            SONG_DITHER + idx as u32,
        )
    };
    let mut outcomes: Vec<Option<Result<RenderReport>>> = (0..jobs.len()).map(|_| None).collect();
    if worker_count <= 1 {
        for (idx, job) in jobs.iter().enumerate() {
            outcomes[idx] = Some(render_job(idx, job));
        }
    } else {
        type StemJobOutcome = (usize, Result<RenderReport>);
        let next_job = AtomicUsize::new(0);
        let jobs_ref = &jobs;
        let render_job = &render_job;
        let batches: Vec<Result<Vec<StemJobOutcome>>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..worker_count)
                .map(|_| {
                    let next_job = &next_job;
                    scope.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = next_job.fetch_add(1, Ordering::Relaxed);
                            let Some(job) = jobs_ref.get(idx) else {
                                break;
                            };
                            local.push((idx, render_job(idx, job)));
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

    let mut reports = outcomes.into_iter().enumerate().map(|(idx, outcome)| {
        outcome.with_context(|| format!("Missing render result for stem job {idx}"))?
    });
    let mut rendered = |path| {
        let report = reports.next().context("Missing render report")??;
        Ok::<_, anyhow::Error>(RenderedFile { path, report })
    };
    Ok(StemExportSummary {
        master: rendered(files.master)?,
        stems: files
            .stems
            .into_iter()
            .map(|stem| rendered(stem.path))
            .collect::<Result<_>>()?,
    })
}

/// Write captured frames as a 16-bit WAV to measure, with the same short fade at the end as a
/// render.
pub fn write_stereo_wav_16bit(
    destination: &Destination,
    sample_rate: u32,
    frames: &[[f32; 2]],
) -> Result<RenderSignalReport> {
    let total = frames.len() as u64;
    let fade_frames = end_fade_frames(sample_rate);
    let faded = frames.iter().enumerate().map(|(index, &stereo)| {
        let fade = end_fade_gain(index as u64, total, fade_frames);
        stereo.map(|sample| sample * fade)
    });
    Ok(write_frames(destination, PLAIN_PCM16, sample_rate, faded)?.into())
}

/// Write `frames` and measure them as the file stores them.
fn write_frames(
    destination: &Destination,
    format: WavFormat,
    sample_rate: u32,
    frames: impl ExactSizeIterator<Item = [f32; 2]>,
) -> Result<StereoSignalMeter> {
    let spec = WavSpec {
        format,
        sample_rate,
        frames: frames.len() as u64,
        dither_stream: SONG_DITHER,
    };
    write_stereo_wav(destination, spec, |wav| {
        let mut stored = StereoSignalMeter::default();
        for frame in frames {
            stored.observe_stored(wav.write_frame(frame)?);
        }
        Ok(stored)
    })
}

/// What a finished recording holds.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedWavStats {
    pub frames: u64,
    pub sample_rate: u32,
    pub duration_sec: f64,
    pub peak_left_db: f64,
    pub peak_right_db: f64,
    pub full_scale_samples: u64,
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
    let stored = write_frames(
        &Destination::unused(dest.as_ref()),
        WavFormat::Pcm24,
        sample_rate,
        processed.iter().copied(),
    )?;
    let [peak_left_db, peak_right_db] = stored.peak().map(cadence_core::dsp::lin_to_db_f64);
    Ok(RecordedWavStats {
        frames: stored.frames(),
        sample_rate,
        duration_sec: stored.frames() as f64 / f64::from(sample_rate.max(1)),
        peak_left_db,
        peak_right_db,
        full_scale_samples: stored.full_scale_samples(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(destination: &Destination) -> WavOutput<'_> {
        WavOutput {
            destination,
            format: PLAIN_PCM16,
            sample_rate: 8_000,
        }
    }

    /// The start of a WAV one frame long.
    fn one_frame() -> WavSpec {
        WavSpec {
            format: PLAIN_PCM16,
            sample_rate: 8_000,
            frames: 1,
            dither_stream: SONG_DITHER,
        }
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
            assert!(err.to_string().contains("already exists"), "{err:#}");
            assert_eq!(std::fs::read(&dest).unwrap(), recorded);
            assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        }

        let replace = Destination::replacing(&dest);
        render_schedule_report(&[(0, &fx.score)], 0, 1, fx.samples, plain(&replace)).unwrap();
        assert_eq!(
            hound::WavReader::open(&dest)
                .unwrap()
                .spec()
                .bits_per_sample,
            16
        );
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn a_mix_over_full_scale_is_reported_and_only_float_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let fx = crate::test_fixtures::kitchen_sink_fixture(24_000);
        let mut project = fx.project;
        project.master.out.gain = 2.0;
        for rack in &mut project.racks {
            rack.out.gain = 2.0;
        }
        let score = project.compile().unwrap();
        let render = |format, name: &str| {
            let path = dir.path().join(name);
            let destination = Destination::unused(&path);
            let output = WavOutput {
                destination: &destination,
                format,
                sample_rate: 24_000,
            };
            let samples = fx.samples.clone();
            let report = render_schedule_report(&[(0, &score)], 0, 16, samples, output).unwrap();
            let bits = hound::WavReader::open(path).unwrap().spec().bits_per_sample;
            (report, bits)
        };
        let (float, bits) = render(WavFormat::Float32, "float.wav");
        assert_eq!(bits, 32);
        assert!(float.mix.peak[0] > 1.0, "{:?}", float.mix);
        assert_eq!(float.output.peak, float.mix.peak);
        let (pcm, bits) = render(WavFormat::Pcm24, "pcm.wav");
        assert_eq!(bits, 24);
        assert_eq!(pcm.mix, float.mix);
        assert_eq!(pcm.output.peak[0], 1.0);
    }

    #[test]
    fn a_name_claimed_mid_render_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("bounce.wav");
        let err = write_stereo_wav(&Destination::unused(&dest), one_frame(), |wav| {
            wav.write_frame([0.5, -0.5])?;
            assert!(!dest.exists());
            std::fs::write(&dest, b"another recording")?;
            Ok(())
        })
        .unwrap_err();
        assert!(err.to_string().contains("already exists"), "{err:#}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"another recording");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn exporting_over_a_link_updates_the_file_it_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let (mix, link) = (dir.path().join("mix.wav"), dir.path().join("latest.wav"));
        std::fs::write(&mix, b"last week").unwrap();
        std::os::unix::fs::symlink("mix.wav", &link).unwrap();
        write_stereo_wav(&Destination::replacing(&link), one_frame(), |wav| {
            wav.write_frame([0.5, -0.5])
        })
        .unwrap();
        assert!(link.is_symlink());
        assert_eq!(hound::WavReader::open(&mix).unwrap().duration(), 1);
    }

    #[test]
    fn interrupted_wav_writes_drop_the_temporary_file_before_returning() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("interrupted.wav");
        for destination in [Destination::unused(&dest), Destination::replacing(&dest)] {
            let result: Result<()> = write_stereo_wav(&destination, one_frame(), |wav| {
                wav.write_frame([0.5, -0.5])?;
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
            plain(&Destination::unused(&nested_wav)),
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
