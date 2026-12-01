//! Mixed-meter and mixed-tempo [`BarMap`] mapping between `(bar, beat, step)`, fractional
//! 16th-note song steps, seconds, and audio sample frames across an unrolled [`super::ScoreTimeline`].

use crate::dsp::sanitize_sample_rate;
use crate::music::TimeSignature;

/// Duration in seconds of one 16th-note step at `bpm` quarter-note beats per minute.
#[inline]
pub fn step_seconds_at_bpm(bpm: f64) -> f64 {
    let safe_bpm = if bpm.is_finite() { bpm.max(1.0) } else { 120.0 };
    60.0 / (safe_bpm * 4.0)
}

/// One contiguous musical bar on the unrolled score timeline with its active meter, tempo,
/// step bounds, and cumulative elapsed time in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSpan {
    /// Zero-based bar index (`0` = Bar 1).
    pub bar: usize,
    /// Inclusive starting 16th-note song step.
    pub start_step: u64,
    /// Number of 16th-note steps in this bar (`meter.steps_per_bar()`).
    pub length_steps: u32,
    /// Active time signature of this bar.
    pub meter: TimeSignature,
    /// Effective tempo (BPM) of this bar.
    pub bpm: f64,
    /// Exact elapsed time in seconds at `start_step`.
    pub start_seconds: f64,
    /// Duration of this bar in seconds (`length_steps * step_seconds_at_bpm(bpm)`).
    pub duration_seconds: f64,
}

impl BarSpan {
    /// Exclusive ending song step (`start_step + length_steps`).
    #[inline]
    pub const fn end_step(self) -> u64 {
        self.start_step + self.length_steps as u64
    }

    /// Exact elapsed time in seconds at `end_step()`.
    #[inline]
    pub fn end_seconds(self) -> f64 {
        self.start_seconds + self.duration_seconds
    }

    /// Duration in seconds of one 16th-note step inside this bar.
    #[inline]
    pub fn step_seconds(self) -> f64 {
        step_seconds_at_bpm(self.bpm)
    }
}

/// Authoritative mixed-meter, mixed-tempo bar and frame coordinate map for a [`crate::graph::Project`].
#[derive(Clone, Debug, PartialEq)]
pub struct BarMap {
    bars: Vec<BarSpan>,
    default_meter: TimeSignature,
    default_bpm: f64,
    total_steps: u64,
    total_seconds: f64,
}

impl BarMap {
    /// Build a [`BarMap`] from an ordered sequence of `(TimeSignature, bpm)` per bar.
    pub fn from_bar_specs(
        specs: impl IntoIterator<Item = (TimeSignature, f64)>,
        default_meter: TimeSignature,
        default_bpm: f64,
    ) -> Self {
        let safe_default_bpm = if default_bpm.is_finite() {
            default_bpm.clamp(20.0, 300.0)
        } else {
            120.0
        };
        let mut bars = Vec::new();
        let mut step_cursor = 0u64;
        let mut sec_cursor = 0.0_f64;

        for (bar_idx, (meter, raw_bpm)) in specs.into_iter().enumerate() {
            let bpm = if raw_bpm.is_finite() {
                raw_bpm.clamp(20.0, 300.0)
            } else {
                safe_default_bpm
            };
            let len = meter.steps_per_bar().max(1) as u32;
            let dur = f64::from(len) * step_seconds_at_bpm(bpm);
            bars.push(BarSpan {
                bar: bar_idx,
                start_step: step_cursor,
                length_steps: len,
                meter,
                bpm,
                start_seconds: sec_cursor,
                duration_seconds: dur,
            });
            step_cursor += u64::from(len);
            sec_cursor += dur;
        }

        Self {
            bars,
            default_meter,
            default_bpm: safe_default_bpm,
            total_steps: step_cursor,
            total_seconds: sec_cursor,
        }
    }

    /// Construct a uniform constant-meter, constant-tempo [`BarMap`] of `bar_count` bars.
    pub fn uniform(bar_count: usize, meter: TimeSignature, bpm: f64) -> Self {
        Self::from_bar_specs((0..bar_count).map(|_| (meter, bpm)), meter, bpm)
    }

    #[inline]
    pub fn bars(&self) -> &[BarSpan] {
        &self.bars
    }

    #[inline]
    pub fn total_bars(&self) -> usize {
        self.bars.len()
    }

    #[inline]
    pub const fn total_steps(&self) -> u64 {
        self.total_steps
    }

    #[inline]
    pub const fn total_seconds(&self) -> f64 {
        self.total_seconds
    }

    /// Total rendered audio frames across `[0, total_steps)` at `sample_rate` Hz.
    #[inline]
    pub fn total_frames(&self, sample_rate: u32) -> u64 {
        self.step_to_frame(self.total_steps as f64, sample_rate)
    }

    /// True if every bar shares the same time signature and tempo.
    pub fn is_uniform(&self) -> bool {
        let Some(first) = self.bars.first() else {
            return true;
        };
        self.bars
            .iter()
            .all(|b| b.meter == first.meter && (b.bpm - first.bpm).abs() < 1e-9)
    }

    /// Return the [`BarSpan`] for zero-based `bar` (extrapolating with `default_meter` and
    /// `default_bpm` when `bar >= total_bars()`).
    pub fn bar_span(&self, bar: usize) -> BarSpan {
        if let Some(&span) = self.bars.get(bar) {
            return span;
        }
        let spb = self.default_meter.steps_per_bar().max(1) as u32;
        let extra = bar.saturating_sub(self.bars.len());
        let step_sec = step_seconds_at_bpm(self.default_bpm);
        let dur = f64::from(spb) * step_sec;
        BarSpan {
            bar,
            start_step: self.total_steps + (extra as u64) * u64::from(spb),
            length_steps: spb,
            meter: self.default_meter,
            bpm: self.default_bpm,
            start_seconds: self.total_seconds + (extra as f64) * dur,
            duration_seconds: dur,
        }
    }

    #[inline]
    pub fn bar_start(&self, bar: usize) -> u64 {
        self.bar_span(bar).start_step
    }

    #[inline]
    pub fn bar_end(&self, bar: usize) -> u64 {
        self.bar_span(bar).end_step()
    }

    /// Return the [`BarSpan`] containing integer 16th-note `step`.
    pub fn bar_at_step(&self, step: u64) -> BarSpan {
        if step < self.total_steps && !self.bars.is_empty() {
            let idx = self
                .bars
                .partition_point(|b| b.start_step <= step)
                .saturating_sub(1);
            return self.bars[idx];
        }
        let spb = self.default_meter.steps_per_bar().max(1) as u64;
        let extra = (step.saturating_sub(self.total_steps) / spb) as usize;
        self.bar_span(self.bars.len() + extra)
    }

    /// Minimum number of bars covering `[0, end_step)`.
    pub fn bars_covering(&self, end_step: u64) -> usize {
        if end_step == 0 {
            0
        } else {
            self.bar_at_step(end_step - 1).bar + 1
        }
    }

    /// Convert integer song `step` to 1-based `(bar, beat, step_in_beat)`.
    pub fn step_to_bar_beat_step(&self, step: u64) -> (usize, usize, usize) {
        let span = self.bar_at_step(step);
        let rel = (step - span.start_step) as usize;
        let sp_beat = span.meter.steps_per_beat().max(1);
        (span.bar + 1, rel / sp_beat + 1, rel % sp_beat + 1)
    }

    /// Canonical `BBB.B.S` readout (e.g. `"001.1.1"`).
    pub fn format_pos(&self, step: u64) -> String {
        let (bar, beat, sub) = self.step_to_bar_beat_step(step);
        format!("{bar:03}.{beat}.{sub}")
    }

    /// Convert 1-based `(bar, beat, step_in_beat)` (where `step_in_beat >= 1.0`) to fractional song step.
    pub fn bar_beat_step_to_step(&self, bar: usize, beat: usize, step_in_beat: f64) -> f64 {
        let bar_idx = bar.saturating_sub(1);
        let span = self.bar_span(bar_idx);
        let sp_beat = span.meter.steps_per_beat().max(1) as f64;
        let beat_idx = beat.saturating_sub(1) as f64;
        let sub = if step_in_beat.is_finite() {
            (step_in_beat - 1.0).max(0.0)
        } else {
            0.0
        };
        span.start_step as f64 + beat_idx * sp_beat + sub
    }

    /// Convert fractional song `step` (`>= 0.0`) to exact elapsed time in seconds.
    pub fn step_to_seconds(&self, step: f64) -> f64 {
        if !step.is_finite() || step <= 0.0 {
            return 0.0;
        }
        let whole = step.floor() as u64;
        let frac = step - (whole as f64);
        let span = self.bar_at_step(whole);
        let rel = (whole - span.start_step) as f64 + frac;
        span.start_seconds + rel * span.step_seconds()
    }

    /// Convert elapsed time in `seconds` (`>= 0.0`) to fractional song step.
    pub fn seconds_to_step(&self, seconds: f64) -> f64 {
        if !seconds.is_finite() || seconds <= 0.0 {
            return 0.0;
        }
        if seconds < self.total_seconds && !self.bars.is_empty() {
            let idx = self
                .bars
                .partition_point(|b| b.start_seconds <= seconds)
                .saturating_sub(1);
            let span = self.bars[idx];
            let step_sec = span.step_seconds();
            let rel_steps = ((seconds - span.start_seconds) / step_sec)
                .clamp(0.0, f64::from(span.length_steps));
            return span.start_step as f64 + rel_steps;
        }
        let tail_sec = (seconds - self.total_seconds).max(0.0);
        self.total_steps as f64 + tail_sec / step_seconds_at_bpm(self.default_bpm)
    }

    /// Convert fractional song `step` to nearest audio sample frame at `sample_rate` Hz.
    #[inline]
    pub fn step_to_frame(&self, step: f64, sample_rate: u32) -> u64 {
        let sr = sanitize_sample_rate(f64::from(sample_rate));
        (self.step_to_seconds(step) * sr).round().max(0.0) as u64
    }

    /// Convert audio sample `frame` at `sample_rate` Hz to fractional song step.
    #[inline]
    pub fn frame_to_step(&self, frame: u64, sample_rate: u32) -> f64 {
        let sr = sanitize_sample_rate(f64::from(sample_rate));
        self.seconds_to_step(frame as f64 / sr)
    }

    /// Convert 1-based `(bar, beat, step_in_beat)` directly to audio sample frame at `sample_rate` Hz.
    #[inline]
    pub fn bar_beat_step_to_frame(
        &self,
        bar: usize,
        beat: usize,
        step_in_beat: f64,
        sample_rate: u32,
    ) -> u64 {
        let step = self.bar_beat_step_to_step(bar, beat, step_in_beat);
        self.step_to_frame(step, sample_rate)
    }

    /// Convert audio sample `frame` at `sample_rate` Hz to 1-based `(bar, beat, step_in_beat)`.
    pub fn frame_to_bar_beat_step(&self, frame: u64, sample_rate: u32) -> (usize, usize, f64) {
        let step = self.frame_to_step(frame, sample_rate);
        let whole = step.floor() as u64;
        let frac = step - (whole as f64);
        let span = self.bar_at_step(whole);
        let rel = (whole - span.start_step) as usize;
        let sp_beat = span.meter.steps_per_beat().max(1);
        (
            span.bar + 1,
            rel / sp_beat + 1,
            (rel % sp_beat) as f64 + 1.0 + frac,
        )
    }
}
