//! Zero-allocation stereo [`DelayLine`] (integer, linear, and cubic Hermite reads)
//! and Cadence's multi-mode [`Delay`] insert processor (`PingPong` & `Stereo`).
//!
//! Supports mono-seeded L→R→L ping-pong bounce, independent stereo dual-delay mode
//! with smooth click-free feedback-matrix blending, crossfaded time changes without
//! pitch chirp, a time in steps of a tempo held by [`Bpm`], a [`HighCut`] on its
//! repeats that is none unless it is set, and click-free bypass crossfade.

use crate::bounds;
use crate::fade::{
    crossed, BypassFader, BypassStep, Crossing, Crossover, DRAIN_MARGIN_FRAMES, TAIL_SILENCE_FLOOR,
};
use crate::finite::{flush_denormal, sanitize_clamp, sanitize_frame};
use crate::float::Float;
use crate::gain::mix_stereo;
use crate::gain::stereo_mid;
use crate::high_cut::HighCut;
use crate::interp::hermite4;
use crate::rate::sanitize_sample_rate;
use crate::smooth::{Pace, Smoother, GLIDE_MS};
use crate::tempo::Bpm;

modes! {
    /// How the delay's two lines are fed: one mono-summed line bouncing left to right, or two independent lines.
    #[derive(Default)]
    pub enum DelayMode {
        #[default]
        PingPong,
        Stereo,
    }
}

/// The longest delay time a line is built to hold.
pub const MAX_DELAY_SECONDS: f64 = 12.0;

/// The least a delay is built to hold, in seconds, however little it is asked for: more
/// than the shortest time its settings ask for, half a step at the fastest tempo
/// (25 ms).
const MIN_DELAY_SECONDS: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DelayPatch {
    pub mode: DelayMode,
    pub steps: f32,
    pub feedback: f32,
    /// The high cut each repeat passes through once more, in hertz. At the top of
    /// [`bounds::HIGH_CUT_HZ`] there is none, and every repeat is the sound it repeats.
    pub high_cut_hz: f32,
    pub mix: f32,
}

impl DelayPatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        mode: DelayMode::PingPong,
        steps: 3.0,
        feedback: 0.30,
        high_cut_hz: *bounds::HIGH_CUT_HZ.end(),
        mix: 1.0,
    };
}

impl Default for DelayPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Heap-allocated mono circular delay line with O(1) validity reset, integer &
/// linear interpolation reads, and exact integer-delay Schroeder allpass filtering.
pub struct MonoDelayLine {
    data: Box<[f32]>,
    write: usize,
    valid: usize,
}

impl MonoDelayLine {
    /// Allocate a mono delay buffer supporting up to `capacity_frames` of delay.
    pub fn new(capacity_frames: usize) -> Self {
        Self {
            data: vec![0.0; capacity_frames.max(8) + 2].into_boxed_slice(),
            write: 0,
            valid: 0,
        }
    }

    /// Maximum usable delay length in frames.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.data.len().saturating_sub(2)
    }

    /// O(1) reset: marks historical frames unreadable without zeroing the buffer on the RT thread.
    #[inline]
    pub fn reset(&mut self) {
        self.write = 0;
        self.valid = 0;
    }

    /// Exact integer delay read (`distance >= 1` frames behind the write cursor).
    #[inline]
    pub fn read_integer(&self, distance: usize) -> f32 {
        let len = self.data.len();
        if distance == 0 || self.valid < distance || distance >= len {
            return 0.0;
        }
        let idx = if self.write >= distance {
            self.write - distance
        } else {
            self.write + len - distance
        };
        self.data.get(idx).copied().unwrap_or(0.0)
    }

    /// Linearly interpolated fractional delay read (`distance >= 1.0`).
    #[inline]
    pub fn read_linear(&self, distance: f64) -> f32 {
        let d = sanitize_clamp(distance, 1.0, self.capacity().max(1) as f64, 1.0);
        let whole = d.floor() as usize;
        let frac = (d - whole as f64) as f32;
        let a = self.read_integer(whole);
        let b = self.read_integer(whole + 1);
        a + (b - a) * frac
    }

    /// Write one mono sample, sanitizing non-finite values and flushing subnormals.
    #[inline]
    pub fn write(&mut self, value: f32) {
        let len = self.data.len();
        if let Some(slot) = self.data.get_mut(self.write) {
            *slot = flush_denormal(value);
        }
        self.write += 1;
        if self.write >= len {
            self.write = 0;
        }
        if self.valid < len - 1 {
            self.valid += 1;
        }
    }

    /// Exact integer-delay Schroeder allpass: `H(z) = (z^{-d} - g) / (1 - g z^{-d})`,
    /// guaranteeing exact unity magnitude `|H(e^{jω})| == 1.0` at every frequency.
    #[inline]
    pub fn allpass_integer(&mut self, input: f32, distance: usize, gain: f32) -> f32 {
        let delayed = self.read_integer(distance);
        let output = delayed - input * gain;
        self.write(input + output * gain);
        output
    }
}

/// Heap-allocated stereo circular delay buffer with O(1) validity reset and
/// integer / linear / cubic Hermite interpolation reads. Zero RT allocations.
pub struct DelayLine {
    data: Box<[[f32; 2]]>,
    write: usize,
    valid: usize,
}

impl DelayLine {
    /// Allocate a stereo delay buffer supporting up to `capacity_frames` of delay.
    pub fn new(capacity_frames: usize) -> Self {
        // Extra 4 frames of headroom ensure cubic Hermite taps never alias write head.
        let len = capacity_frames.max(4).saturating_add(4);
        Self {
            data: vec![[0.0; 2]; len].into_boxed_slice(),
            write: 0,
            valid: 0,
        }
    }

    /// Maximum usable delay length in frames.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.data.len().saturating_sub(4)
    }

    /// O(1) reset: marks historical frames unreadable without zeroing megabytes on the RT thread.
    #[inline]
    pub fn reset(&mut self) {
        self.write = 0;
        self.valid = 0;
    }

    /// Write one stereo frame, sanitizing NaNs and flushing subnormals.
    #[inline]
    pub fn write(&mut self, frame: [f32; 2]) {
        let len = self.data.len();
        if len == 0 {
            return;
        }
        if let Some(slot) = self.data.get_mut(self.write) {
            *slot = [flush_denormal(frame[0]), flush_denormal(frame[1])];
        }
        self.write += 1;
        if self.write >= len {
            self.write = 0;
        }
        if self.valid < len - 1 {
            self.valid += 1;
        }
    }

    /// Exact integer delay read (`distance >= 1` frames behind the write cursor).
    #[inline]
    pub fn read_integer(&self, distance: usize) -> [f32; 2] {
        let len = self.data.len();
        if len == 0 || distance == 0 || self.valid < distance || distance >= len {
            return [0.0; 2];
        }
        let idx = if self.write >= distance {
            self.write - distance
        } else {
            self.write + len - distance
        };
        self.data.get(idx).copied().unwrap_or([0.0; 2])
    }

    /// Linearly interpolated fractional delay read.
    #[inline]
    pub fn read_linear(&self, delay_samples: f64) -> [f32; 2] {
        let max_d = self.capacity();
        if max_d == 0 {
            return [0.0; 2];
        }
        let d = sanitize_clamp(delay_samples, 1.0, max_d as f64, 1.0);
        let whole = d.floor() as usize;
        let frac = (d - whole as f64) as f32;
        let a = self.read_integer(whole);
        let b = self.read_integer(whole + 1);
        [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac]
    }

    /// 4-point Catmull-Rom cubic Hermite interpolated fractional delay read
    /// (preserves high-frequency clarity during modulated chorus/delay reads).
    #[inline]
    pub fn read_cubic(&self, delay_samples: f64) -> [f32; 2] {
        let max_d = self.capacity();
        if max_d == 0 {
            return [0.0; 2];
        }
        let d = sanitize_clamp(delay_samples, 1.0, max_d as f64, 1.0);
        let whole = d.floor() as usize;
        let t = (d - whole as f64) as f32;
        if t.abs() < 1e-6 {
            return self.read_integer(whole);
        }
        if whole < 2 || whole + 2 >= self.data.len() {
            return self.read_linear(d);
        }
        let y0 = self.read_integer(whole - 1);
        let y1 = self.read_integer(whole);
        let y2 = self.read_integer(whole + 1);
        let y3 = self.read_integer(whole + 2);
        [
            hermite4(y0[0], y1[0], y2[0], y3[0], t),
            hermite4(y0[1], y1[1], y2[1], y3[1], t),
        ]
    }

    /// 4-point Catmull-Rom cubic Hermite interpolated fractional delay read for a single
    /// stereo channel (`ch = 0` Left, `ch = 1` Right; returns `0.0` if `ch >= 2`).
    #[inline]
    pub fn read_cubic_channel(&self, delay_samples: f64, ch: usize) -> f32 {
        if ch >= 2 {
            return 0.0;
        }
        let max_d = self.capacity();
        if max_d == 0 {
            return 0.0;
        }
        let read = |distance: usize| {
            let [l, r] = self.read_integer(distance);
            if ch == 0 {
                l
            } else {
                r
            }
        };
        let d = sanitize_clamp(delay_samples, 1.0, max_d as f64, 1.0);
        let whole = d.floor() as usize;
        let t = (d - whole as f64) as f32;
        if t.abs() < 1e-6 {
            return read(whole);
        }
        if whole < 2 || whole + 2 >= self.data.len() {
            let a = read(whole);
            let b = read(whole + 1);
            return a + (b - a) * t;
        }
        let y0 = read(whole - 1);
        let y1 = read(whole);
        let y2 = read(whole + 1);
        let y3 = read(whole + 2);
        hermite4(y0, y1, y2, y3, t)
    }
}

/// Multi-mode stereo delay insert processor supporting [`DelayMode::PingPong`]
/// (mono-summed Left injection bouncing L → R → L) and [`DelayMode::Stereo`]
/// (independent stereo dual-delay preserving input & Return panning symmetrically),
/// with smooth click-free mode blending, crossfaded delay-time transitions
/// (zero Doppler chirp), TPT feedback damping, and click-free bypass crossfade.
pub struct Delay {
    line: DelayLine,
    sample_rate: f64,
    /// How far back the line is read, in frames: a change of time crosses from one
    /// reading to the other, so the pitch of what is repeated never bends.
    time: Crossover<f64>,
    feedback: Smoother,
    mix: Smoother,
    ping_pong_blend: Smoother,
    bypass: BypassFader,
    high_cut: HighCut,
    last_params: Option<(DelayPatch, Bpm)>,
    last_pace: Pace,
    tail_silent_frames: u32,
    tail_quiet: bool,
    has_processed: bool,
}

impl Delay {
    /// Construct an eagerly allocated delay buffer supporting [`MAX_DELAY_SECONDS`] (12 s).
    pub fn new(sample_rate: f64) -> Self {
        Self::with_max_seconds(sample_rate, MAX_DELAY_SECONDS)
    }

    /// Construct a delay buffer with an explicit maximum duration in seconds.
    pub fn with_max_seconds(sample_rate: f64, max_seconds: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let secs = sanitize_clamp(
            max_seconds,
            MIN_DELAY_SECONDS,
            MAX_DELAY_SECONDS,
            MAX_DELAY_SECONDS,
        );
        let cap = (sr * secs).ceil() as usize;
        Self {
            line: DelayLine::new(cap),
            sample_rate: sr,
            time: Crossover::new(1.0, sr),
            feedback: Smoother::new(0.0, GLIDE_MS, sr),
            mix: Smoother::new(1.0, GLIDE_MS, sr),
            ping_pong_blend: Smoother::new(1.0, GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            high_cut: HighCut::new(sr, bounds::HIGH_CUT_HZ, *bounds::HIGH_CUT_HZ.end()),
            last_params: None,
            last_pace: Pace::Glide,
            tail_silent_frames: 0,
            tail_quiet: true,
            has_processed: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.bypass.is_idle()
    }

    pub fn reset(&mut self) {
        self.line.reset();
        self.high_cut.reset();
        self.time.settle();
        self.feedback.snap(self.feedback.target());
        self.mix.snap(self.mix.target());
        self.ping_pong_blend.snap(self.ping_pong_blend.target());
        self.bypass.reset();
        self.tail_silent_frames = 0;
        self.tail_quiet = true;
        self.last_pace = Pace::Glide;
        self.has_processed = false;
    }

    /// Update parameters, gliding continuous parameters over [`GLIDE_MS`].
    pub fn set_parameters(&mut self, patch: DelayPatch, bpm: Bpm) {
        self.set_parameters_paced(patch, bpm, Pace::Glide);
    }

    /// Snap all parameters directly to `patch` at `bpm` and mark initialized so
    /// subsequent paced updates ramp or glide from these settings.
    pub fn snap_parameters(&mut self, patch: DelayPatch, bpm: Bpm) {
        self.apply_parameters(patch, bpm, Pace::Glide, true);
    }

    /// Update parameters at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    ///
    /// Delay time and mode keep their own crossfades/glides.
    pub fn set_parameters_paced(&mut self, patch: DelayPatch, bpm: Bpm, pace: Pace) {
        self.apply_parameters(patch, bpm, pace, false);
    }

    fn apply_parameters(&mut self, patch: DelayPatch, bpm: Bpm, pace: Pace, force_snap: bool) {
        let def = DelayPatch::default();
        let max_d = self.line.capacity().max(1) as f64;
        let (steps_lo, steps_hi) = bounds::TIME_STEPS.into_inner();
        let (fb_lo, fb_hi) = bounds::FEEDBACK.into_inner();
        let (mix_lo, mix_hi) = bounds::MIX.into_inner();
        let steps = sanitize_clamp(
            f64::from(patch.steps),
            f64::from(steps_lo),
            f64::from(steps_hi),
            f64::from(def.steps),
        );
        let target_time = (self.sample_rate * bpm.step_seconds() * steps).clamp(1.0, max_d);
        let fb = sanitize_clamp(
            f64::from(patch.feedback),
            f64::from(fb_lo),
            f64::from(fb_hi),
            f64::from(def.feedback),
        );
        let mix = sanitize_clamp(
            f64::from(patch.mix),
            f64::from(mix_lo),
            f64::from(mix_hi),
            f64::from(def.mix),
        );
        let (cut_lo, cut_hi) = bounds::HIGH_CUT_HZ.into_inner();
        let high_cut = sanitize_clamp(patch.high_cut_hz, cut_lo, cut_hi, def.high_cut_hz);
        let sanitized = DelayPatch {
            mode: patch.mode,
            steps: steps as f32,
            feedback: fb as f32,
            high_cut_hz: high_cut,
            mix: mix as f32,
        };
        if !force_snap
            && self.has_processed
            && self.last_params == Some((sanitized, bpm))
            && (matches!(pace, Pace::Ramp(_)) || self.last_pace == Pace::Glide)
        {
            return;
        }
        self.last_params = Some((sanitized, bpm));
        self.last_pace = if force_snap || !self.has_processed {
            Pace::Glide
        } else {
            pace
        };
        let pp = match patch.mode {
            DelayMode::PingPong => 1.0,
            DelayMode::Stereo => 0.0,
        };

        self.time.set(target_time);
        if force_snap || !self.has_processed {
            self.feedback.snap(fb);
            self.high_cut.snap(high_cut);
            self.mix.snap(mix);
            self.ping_pong_blend.snap(pp);
            self.time.settle();
            if force_snap {
                self.has_processed = true;
            }
        } else {
            self.feedback.aim(fb, pace);
            self.high_cut.aim(high_cut, pace);
            self.mix.aim(mix, pace);
            self.ping_pong_blend.set_target(pp);
            // A line that holds nothing sounds the same read anywhere.
            if self.tail_quiet {
                self.time.settle();
            }
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        self.feedback.advance_silent(frames);
        self.high_cut.advance_silent(frames);
        self.mix.advance_silent(frames);
        self.ping_pong_blend.advance_silent(frames);
        self.time.advance_silent(frames);
    }

    pub fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        self.has_processed = true;
        let dry = sanitize_frame(input);

        let (bypass_w, bypass_settled) = match self.bypass.step(bypassed) {
            BypassStep::Idle => {
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::SettledBypass => (0.0, true),
            BypassStep::Active(w) => (w, false),
        };

        let fb = self.feedback.next();
        let mix = self.mix.next();
        let pp = self.ping_pong_blend.next();
        let st = 1.0 - pp;

        // How far back is read, and the longest of the readings heard.
        let (delayed, longest) = match self.time.step() {
            Crossing::One(at) => (self.line.read_cubic(at), at),
            Crossing::Two { from, to, share } => {
                let (left, reached) = (self.line.read_cubic(from), self.line.read_cubic(to));
                let share = share as f32;
                let heard = [
                    crossed(left[0], reached[0], share),
                    crossed(left[1], reached[1], share),
                ];
                (heard, from.max(to))
            }
        };

        // Feed [0, 0] while bypassed so the delay tail ages out cleanly and never resurfaces.
        let feed = if bypassed { [0.0; 2] } else { dry };
        let floor = f32::of(TAIL_SILENCE_FLOOR);
        let feed_silent = feed[0].abs() < floor && feed[1].abs() < floor;
        if !feed_silent {
            self.tail_quiet = false;
            self.tail_silent_frames = 0;
        }
        let damped = self
            .high_cut
            .process_stereo([f64::from(delayed[0]), f64::from(delayed[1])]);

        // Smooth convex blend between Stereo (independent dual-channel feedback) and
        // PingPong (mono-summed Left injection bouncing L -> R -> L). Provably BIBO-stable
        // for every blend weight in [0, 1] because row L1 norm == fb <= 0.95.
        let ping_in = stereo_mid([f64::from(feed[0]), f64::from(feed[1])]);
        let pp_l = ping_in + damped[1] * fb;
        let pp_r = damped[0] * fb;
        let st_l = f64::from(feed[0]) + damped[0] * fb;
        let st_r = f64::from(feed[1]) + damped[1] * fb;
        let next_l = (st * st_l + pp * pp_l) as f32;
        let next_r = (st * st_r + pp * pp_r) as f32;
        self.line.write([next_l, next_r]);

        if !self.tail_quiet && feed_silent {
            let tail_peak = delayed[0]
                .abs()
                .max(delayed[1].abs())
                .max(next_l.abs())
                .max(next_r.abs());
            if tail_peak < floor && self.high_cut.quiet() {
                self.tail_silent_frames = self.tail_silent_frames.saturating_add(1);
                let active_delay = longest.max(self.time.target());
                let drain_frames = (active_delay.ceil() as u32).saturating_add(DRAIN_MARGIN_FRAMES);
                if self.tail_silent_frames >= drain_frames {
                    // O(1) validity reset (zero memset on RT thread) clears any longer stale history.
                    self.line.reset();
                    self.high_cut.clear();
                    self.time.settle();
                    self.tail_silent_frames = 0;
                    self.tail_quiet = true;
                }
            } else {
                self.tail_silent_frames = 0;
            }
        }
        if bypass_settled {
            if self.tail_quiet {
                self.time.settle();
                self.bypass.mark_idle();
            }
            return dry;
        }
        mix_stereo(dry, delayed, (mix * bypass_w) as f32)
    }
}

impl crate::effect::StereoEffect for Delay {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Delay::process(self, input, bypassed)
    }

    #[inline]
    fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        self.has_processed = true;
        self.bypass.check_idle_bypass(bypassed)
    }

    #[inline]
    fn reset(&mut self) {
        Delay::reset(self);
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.tail_quiet && self.bypass.is_settled_for(bypassed)
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Delay::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biquad::TptOnePoleLpf;
    use std::f64::consts::{PI, TAU};

    const RATE: f64 = 48_000.0;

    /// How many frames a change of time takes: ten milliseconds at 48 kHz.
    fn crossing() -> usize {
        480
    }

    /// What a delay repeating a tone and nothing else gives for `frames`, set to each
    /// number of steps in `changes` before the frame given with it.
    fn repeated(changes: &[(usize, f32)], frames: usize) -> Vec<[f32; 2]> {
        heard(changes, frames, |n| {
            let x = (TAU * 330.0 * n as f64 / RATE).sin() as f32 * 0.5;
            [x, -x]
        })
    }

    /// What a delay repeating one frame of level, then silence, gives for `frames`.
    fn clicked(changes: &[(usize, f32)], frames: usize) -> Vec<[f32; 2]> {
        heard(
            changes,
            frames,
            |n| if n == 0 { [0.5, -0.5] } else { [0.0; 2] },
        )
    }

    fn heard(
        changes: &[(usize, f32)],
        frames: usize,
        input: impl Fn(usize) -> [f32; 2],
    ) -> Vec<[f32; 2]> {
        let bpm = Bpm::clamped(120.0);
        let mut delay = Delay::with_max_seconds(RATE, 1.0);
        let mut changes = changes.iter().peekable();
        (0..frames)
            .map(|n| {
                while let Some(&(_, steps)) = changes.next_if(|(at, _)| *at == n) {
                    let patch = DelayPatch {
                        mode: DelayMode::Stereo,
                        steps,
                        feedback: 0.0,
                        mix: 1.0,
                        ..DelayPatch::default()
                    };
                    delay.set_parameters(patch, bpm);
                }
                delay.process(input(n), false)
            })
            .collect()
    }

    /// The first frame something is heard in.
    fn first_heard(heard: &[[f32; 2]]) -> usize {
        heard
            .iter()
            .position(|f| *f != [0.0; 2])
            .unwrap_or(heard.len())
    }

    #[test]
    fn a_delay_keeps_what_a_reading_it_crosses_from_can_still_reach() {
        // A step back, then half a step asked for 400 frames before the step's reading
        // reaches the click: the crossing hears the click by the share still left of it.
        let held = clicked(&[(0, 1.0)], 6_100);
        let at = first_heard(&held);
        assert!(at < held.len());
        let changed = clicked(&[(0, 1.0), (at - 400, 0.5)], 6_100);
        let share = 0.5 - 0.5 * (PI * 401.0 / 480.0).cos();
        for ch in 0..2 {
            let expected = f64::from(held[at][ch]) * (1.0 - share);
            assert!(
                (f64::from(changed[at][ch]) - expected).abs() < 1e-6,
                "{changed:?}"
            );
        }
    }

    #[test]
    fn a_delay_keeps_what_a_reading_waiting_to_be_crossed_to_can_still_reach() {
        // From a step back to half a step, and two steps asked for while that crossing
        // runs: once the crossings are over, the two steps' reading hears the click.
        let held = clicked(&[(0, 2.0)], 12_100);
        let at = first_heard(&held);
        assert!(at < held.len());
        let changed = clicked(&[(0, 1.0), (4_000, 0.5), (4_100, 2.0)], 12_100);
        assert_eq!(changed[at], held[at]);
    }

    /// The most what is heard moves from one frame to the next across `frames`.
    fn most_step(heard: &[[f32; 2]]) -> f32 {
        heard
            .windows(2)
            .map(|w| (w[1][0] - w[0][0]).abs().max((w[1][1] - w[0][1]).abs()))
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_change_of_time_crosses_from_one_reading_to_the_other_in_one_crossing() {
        // Half a step is 3,000 frames back, a step 6,000; the line holds both by `at`.
        let (at, n) = (8_000, crossing());
        let frames = at + 3 * n;
        let short = repeated(&[(0, 0.5)], frames);
        let long = repeated(&[(0, 1.0)], frames);
        let changed = repeated(&[(0, 0.5), (at, 1.0)], frames);
        // Before the change it is the one reading, and once the crossing is over the
        // other, sample for sample; in between it is neither.
        assert_eq!(changed[..at], short[..at]);
        assert_eq!(changed[at + n - 1..], long[at + n - 1..]);
        assert_ne!(changed[at], short[at]);
        assert_ne!(changed[at + n - 2], long[at + n - 2]);
        // Over 480 frames one reading gives way to the other along half a cosine.
        for k in 0..479 {
            let share = 0.5 - 0.5 * (PI * (k + 1) as f64 / 480.0).cos();
            for ch in 0..2 {
                let (from, to) = (f64::from(short[at + k][ch]), f64::from(long[at + k][ch]));
                let expected = from + (to - from) * share;
                let heard = f64::from(changed[at + k][ch]);
                assert!(
                    (heard - expected).abs() <= 1e-6,
                    "frame {k}: {heard} against {expected}"
                );
            }
        }
        // No frame moves by more than the tone does, and the most the raised cosine
        // moves in a frame times how far apart the two readings can be.
        let tone = most_step(&short[at - 2_000..at]);
        let allowed = tone + (PI / (2.0 * n as f64)) as f32 * 1.0 + 1e-6;
        let step = most_step(&changed[at - 1..at + n]);
        assert!(step <= allowed, "{step} against {allowed}");
    }

    #[test]
    fn a_change_of_time_asked_for_during_a_crossing_is_heard_a_crossing_later() {
        let (at, n) = (8_000, crossing());
        let frames = at + 4 * n;
        let once = repeated(&[(0, 0.5), (at, 1.0)], frames);
        // Asked for halfway through, a third time waits for the crossing under way to
        // end, and is then heard as if it were asked for as it ended.
        let waited = repeated(&[(0, 0.5), (at, 1.0), (at + n / 2, 0.75)], frames);
        let as_it_ended = repeated(&[(0, 0.5), (at, 1.0), (at + n, 0.75)], frames);
        let after_it_ended = repeated(&[(0, 0.5), (at, 1.0), (at + n + 1, 0.75)], frames);
        assert_eq!(waited, as_it_ended);
        assert_eq!(waited[..at + n], once[..at + n]);
        assert_ne!(waited[at + n], once[at + n]);
        assert_ne!(after_it_ended[at + n], as_it_ended[at + n]);
        let third = repeated(&[(0, 0.75)], frames);
        assert_eq!(waited[at + 2 * n - 1..], third[at + 2 * n - 1..]);

        // Asked back to the time being left, it turns round from where it has got to.
        let short = repeated(&[(0, 0.5)], frames);
        let back = repeated(&[(0, 0.5), (at, 1.0), (at + n / 2, 0.5)], frames);
        assert_eq!(back[at + n - 1..], short[at + n - 1..]);
        assert_ne!(back[at + n - 2], short[at + n - 2]);
        let tone = most_step(&short[at - 2_000..at]);
        let allowed = tone + (PI / (2.0 * n as f64)) as f32 + 1e-6;
        for heard in [&waited, &back] {
            let step = most_step(&heard[at - 1..at + 3 * n]);
            assert!(step <= allowed, "{step} against {allowed}");
        }
    }

    #[test]
    fn centered_mono_impulse_bounces_asymmetrically_left_right_left() {
        for sr in [44_100.0_f64, 48_000.0, 96_000.0] {
            let mut delay = Delay::with_max_seconds(sr, 2.0);
            let bpm = 120.0; // 1 sixteenth = 0.125 s
            let steps = 1.0_f32;
            let tap_frames = (sr * 15.0 / bpm * f64::from(steps)).round() as usize;
            delay.set_parameters(
                DelayPatch {
                    mode: DelayMode::PingPong,
                    steps,
                    feedback: 0.6,
                    mix: 1.0,
                    ..DelayPatch::default()
                },
                Bpm::clamped(bpm),
            );

            // Inject centered mono impulse [1.0, 1.0].
            let mut out = Vec::with_capacity(tap_frames * 4);
            for i in 0..(tap_frames * 4) {
                let x = if i == 0 { [1.0, 1.0] } else { [0.0, 0.0] };
                out.push(delay.process(x, false));
            }

            let window_sum = |center: usize, ch: usize| -> f64 {
                let lo = center.saturating_sub(32);
                let hi = (center + 128).min(out.len());
                out[lo..hi].iter().map(|f| f64::from(f[ch])).sum::<f64>()
            };
            let window_peak = |center: usize, ch: usize| -> f32 {
                let lo = center.saturating_sub(32);
                let hi = (center + 128).min(out.len());
                out[lo..hi]
                    .iter()
                    .map(|f| f[ch].abs())
                    .fold(0.0_f32, f32::max)
            };

            // Tap 1: pure Left with unit impulse area (~1.0) and zero Right bleed!
            let t1_l = window_sum(tap_frames, 0);
            let t1_r = window_peak(tap_frames, 1);
            assert!(
                (t1_l - 1.0).abs() < 0.05 && t1_r < 1e-4,
                "sr={sr} tap 1 expected Left (~1.0): L_sum={t1_l}, R_peak={t1_r}"
            );

            // Tap 2: pure Right with feedback area (~0.6) and zero Left bleed!
            let t2_l = window_peak(tap_frames * 2, 0);
            let t2_r = window_sum(tap_frames * 2, 1);
            assert!(
                (t2_r - 0.6).abs() < 0.05 && t2_l < 1e-4,
                "sr={sr} tap 2 expected Right (~0.6): L_peak={t2_l}, R_sum={t2_r}"
            );

            // Tap 3: pure Left bounce with feedback^2 area (~0.36) and zero Right bleed!
            let t3_l = window_sum(tap_frames * 3, 0);
            let t3_r = window_peak(tap_frames * 3, 1);
            assert!(
                (t3_l - 0.36).abs() < 0.05 && t3_r < 1e-4,
                "sr={sr} tap 3 expected Left (~0.36): L_sum={t3_l}, R_peak={t3_r}"
            );
        }
    }

    #[test]
    fn delay_time_change_crossfades_without_nan_and_reset_clears_history() {
        let mut delay = Delay::with_max_seconds(48_000.0, 2.0);
        delay.set_parameters(
            DelayPatch {
                mode: DelayMode::PingPong,
                steps: 2.0,
                feedback: 0.5,
                mix: 1.0,
                ..DelayPatch::default()
            },
            Bpm::clamped(120.0),
        );
        for i in 0..4800 {
            if i == 2400 {
                delay.set_parameters(
                    DelayPatch {
                        mode: DelayMode::PingPong,
                        steps: 6.0,
                        feedback: 0.5,
                        mix: 1.0,
                        ..DelayPatch::default()
                    },
                    Bpm::clamped(120.0),
                );
            }
            let x = if i < 200 { [0.5, 0.5] } else { [0.0, 0.0] };
            let y = delay.process(x, false);
            assert!(y[0].is_finite() && y[1].is_finite() && y[0].abs() < 2.0);
        }
        delay.reset();
        for _ in 0..10_000 {
            assert_eq!(delay.process([0.0, 0.0], false), [0.0, 0.0]);
        }
    }

    #[test]
    fn delay_supports_32_steps_up_to_max_delay_seconds_ceiling() {
        // 32 sixteenth steps = 480 / BPM seconds.
        // At 120 BPM: 4.0 s (< 12.0 s MAX_DELAY_SECONDS).
        // At 40 BPM: 12.0 s (exact MAX_DELAY_SECONDS ceiling).
        // Below 40 BPM (e.g. 20 BPM): clamped cleanly to MAX_DELAY_SECONDS (12.0 s).
        let sr = 8_000.0_f64; // compact sample rate for fast exact impulse verification
        let mut delay = Delay::new(sr);
        let bpm = 120.0;
        let expected_tap = (sr * 15.0 / bpm * 32.0).round() as usize; // 32_000 frames (4.0 s)
        delay.set_parameters(
            DelayPatch {
                mode: DelayMode::PingPong,
                steps: 32.0,
                feedback: 0.0,
                mix: 1.0,
                ..DelayPatch::default()
            },
            Bpm::clamped(bpm),
        );
        let mut peak_before = 0.0_f32;
        let mut tap_sum = 0.0_f64;
        for i in 0..(expected_tap + 256) {
            let x = if i == 0 { [1.0, 1.0] } else { [0.0, 0.0] };
            let y = delay.process(x, false);
            if i + 64 < expected_tap {
                peak_before = peak_before.max(y[0].abs()).max(y[1].abs());
            }
            if i >= expected_tap.saturating_sub(32) && i < expected_tap + 128 {
                tap_sum += f64::from(y[0]);
            }
        }
        assert!(
            peak_before < 1e-4,
            "32-step delay must stay silent before 4.0 s, got {peak_before}"
        );
        assert!(
            (tap_sum - 1.0).abs() < 0.05,
            "32-step delay tap at 120 BPM expected unit Left impulse at 4.0 s, got sum {tap_sum}"
        );

        // Verify exact 12.0 s ceiling at 40 BPM and finite clamp at 20 BPM.
        delay.reset();
        delay.set_parameters(
            DelayPatch {
                mode: DelayMode::PingPong,
                steps: 32.0,
                feedback: 0.25,
                mix: 1.0,
                ..DelayPatch::default()
            },
            Bpm::clamped(40.0),
        );
        assert!(
            (delay.time.target() - sr * MAX_DELAY_SECONDS).abs() < 1.5,
            "32 steps at 40 BPM should hit exact MAX_DELAY_SECONDS ceiling ({})",
            delay.time.target()
        );
        delay.set_parameters(
            DelayPatch {
                mode: DelayMode::PingPong,
                steps: 32.0,
                feedback: 0.25,
                mix: 1.0,
                ..DelayPatch::default()
            },
            Bpm::clamped(20.0),
        );
        assert!(delay.time.target() <= delay.line.capacity() as f64 + 1e-6);
        let out = delay.process([0.5, 0.5], false);
        assert!(out[0].is_finite() && out[1].is_finite());
    }

    #[test]
    fn stereo_mode_preserves_panning_with_zero_cross_bleed_and_symmetric_return_pan() {
        use crate::gain::pan_stereo_balance;

        for sr in [44_100.0_f64, 48_000.0, 96_000.0] {
            let bpm = 120.0;
            let steps = 1.0_f32;
            let tap_frames = (sr * 15.0 / bpm * f64::from(steps)).round() as usize;
            let patch = DelayPatch {
                mode: DelayMode::Stereo,
                steps,
                feedback: 0.6,
                mix: 1.0,
                ..DelayPatch::default()
            };

            let run_impulse = |imp: [f32; 2]| -> Vec<[f32; 2]> {
                let mut delay = Delay::with_max_seconds(sr, 2.0);
                delay.set_parameters(patch, Bpm::clamped(bpm));
                let mut out = Vec::with_capacity(tap_frames * 4);
                for i in 0..(tap_frames * 4) {
                    let x = if i == 0 { imp } else { [0.0, 0.0] };
                    out.push(delay.process(x, false));
                }
                out
            };

            let window_sum = |buf: &[[f32; 2]], center: usize, ch: usize| -> f64 {
                let lo = center.saturating_sub(32);
                let hi = (center + 128).min(buf.len());
                buf[lo..hi].iter().map(|f| f64::from(f[ch])).sum::<f64>()
            };
            let window_peak = |buf: &[[f32; 2]], center: usize, ch: usize| -> f32 {
                let lo = center.saturating_sub(32);
                let hi = (center + 128).min(buf.len());
                buf[lo..hi]
                    .iter()
                    .map(|f| f[ch].abs())
                    .fold(0.0_f32, f32::max)
            };

            // 1. Right-panned impulse [0.0, 1.0] stays strictly on Right with zero Left bleed.
            let right_out = run_impulse([0.0, 1.0]);
            for (k, expected) in [(1usize, 1.0_f64), (2, 0.6), (3, 0.36)] {
                let l_peak = window_peak(&right_out, tap_frames * k, 0);
                let r_sum = window_sum(&right_out, tap_frames * k, 1);
                assert!(
                    l_peak < 1e-6 && (r_sum - expected).abs() < 0.05,
                    "sr={sr} right tap {k}: L_peak={l_peak}, R_sum={r_sum} (expected {expected})"
                );
            }

            // 2. Left-panned impulse [1.0, 0.0] stays strictly on Left with zero Right bleed.
            let left_out = run_impulse([1.0, 0.0]);
            for (k, expected) in [(1usize, 1.0_f64), (2, 0.6), (3, 0.36)] {
                let l_sum = window_sum(&left_out, tap_frames * k, 0);
                let r_peak = window_peak(&left_out, tap_frames * k, 1);
                assert!(
                    r_peak < 1e-6 && (l_sum - expected).abs() < 0.05,
                    "sr={sr} left tap {k}: L_sum={l_sum} (expected {expected}), R_peak={r_peak}"
                );
            }

            // 3. Centered impulse [1.0, 1.0] stays perfectly symmetric so Return strip panning L/R is symmetric.
            let center_out = run_impulse([1.0, 1.0]);
            let mut pan_l_energy = [0.0_f64; 2];
            let mut pan_r_energy = [0.0_f64; 2];
            for &frame in &center_out {
                assert!(
                    (frame[0] - frame[1]).abs() < 1e-6,
                    "sr={sr} centered Stereo delay must keep L == R, got {frame:?}"
                );
                let [gl_l, gl_r] = pan_stereo_balance(-1.0);
                pan_l_energy[0] += f64::from(frame[0] * gl_l).powi(2);
                pan_l_energy[1] += f64::from(frame[1] * gl_r).powi(2);
                let [gr_l, gr_r] = pan_stereo_balance(1.0);
                pan_r_energy[0] += f64::from(frame[0] * gr_l).powi(2);
                pan_r_energy[1] += f64::from(frame[1] * gr_r).powi(2);
            }
            assert!(pan_l_energy[0] > 0.5 && pan_l_energy[1] < 1e-9);
            assert!(pan_r_energy[1] > 0.5 && pan_r_energy[0] < 1e-9);
            assert!((pan_l_energy[0] - pan_r_energy[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn delay_mode_switches_smoothly_without_clicks_or_instability() {
        let sr = 48_000.0_f64;
        let mut delay = Delay::with_max_seconds(sr, 2.0);
        let bpm = 120.0;
        let pp = DelayPatch {
            mode: DelayMode::PingPong,
            steps: 1.0,
            feedback: 0.75,
            mix: 1.0,
            ..DelayPatch::default()
        };
        let st = DelayPatch {
            mode: DelayMode::Stereo,
            ..pp
        };
        delay.set_parameters(pp, Bpm::clamped(bpm));

        let mut prev = [0.0_f32; 2];
        let mut max_step_jump = 0.0_f32;
        for i in 0..24_000 {
            if i == 8_000 {
                delay.set_parameters(st, Bpm::clamped(bpm));
            } else if i == 16_000 {
                delay.set_parameters(pp, Bpm::clamped(bpm));
            }
            let phase = std::f64::consts::TAU * 220.0 * i as f64 / sr;
            let x = [(phase.sin() * 0.25) as f32, (phase.sin() * 0.12) as f32];
            let y = delay.process(x, false);
            assert!(y[0].is_finite() && y[1].is_finite());
            assert!(y[0].abs() < 2.5 && y[1].abs() < 2.5);
            if i > 100 {
                max_step_jump = max_step_jump
                    .max((y[0] - prev[0]).abs())
                    .max((y[1] - prev[1]).abs());
            }
            prev = y;
        }
        assert!(
            max_step_jump < 0.25,
            "mode switch must stay smooth without clicks, max_step_jump={max_step_jump}"
        );
    }

    #[test]
    fn delay_bypass_drains_to_idle_prevents_stale_bursts_and_sanitizes_nan() {
        for sr in [44_100.0_f64, 48_000.0, 96_000.0, 192_000.0] {
            let mut delay = Delay::with_max_seconds(sr, 0.5);
            delay.set_parameters(
                DelayPatch {
                    mode: DelayMode::Stereo,
                    steps: 0.25,
                    feedback: 0.2,
                    mix: 1.0,
                    ..DelayPatch::default()
                },
                Bpm::clamped(240.0), // 1/16 = 62.5 ms -> 0.25 step = ~15.6 ms
            );
            // Seed audible history into the delay line.
            for _ in 0..64 {
                let _ = delay.process([0.8, -0.8], false);
            }
            assert!(!delay.is_idle());

            // Bypass and run until tail ages out cleanly and delay returns to idle.
            let drain_limit = (sr * 0.5) as usize;
            for _ in 0..drain_limit {
                let out = delay.process([0.3, -0.3], true);
                assert!(out[0].is_finite() && out[1].is_finite());
                if delay.is_idle() {
                    break;
                }
            }
            assert!(
                delay.is_idle(),
                "sr={sr}: bypassed delay must drain to idle"
            );

            // Lengthen delay time while idle, then un-bypass with silence: zero stale audio may resurface!
            delay.set_parameters(
                DelayPatch {
                    mode: DelayMode::Stereo,
                    steps: 2.0,
                    feedback: 0.5,
                    mix: 1.0,
                    ..DelayPatch::default()
                },
                Bpm::clamped(240.0),
            );
            let check_frames = (sr * 0.15) as usize;
            for _ in 0..check_frames {
                assert_eq!(delay.process([0.0, 0.0], false), [0.0, 0.0]);
            }

            // NaN parameters sanitize cleanly.
            delay.set_parameters(
                DelayPatch {
                    mode: DelayMode::PingPong,
                    steps: f32::NAN,
                    feedback: f32::NAN,
                    mix: f32::NAN,
                    ..DelayPatch::default()
                },
                Bpm::DEFAULT,
            );
            let y = delay.process([0.5, -0.5], false);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
    }

    #[test]
    fn delay_line_read_cubic_channel_matches_read_cubic_across_sample_rates() {
        use std::f64::consts::TAU;

        let fresh = DelayLine::new(16);
        assert_eq!(fresh.read_cubic_channel(4.5, 0), 0.0);
        assert_eq!(fresh.read_cubic_channel(4.5, 1), 0.0);
        assert_eq!(fresh.read_cubic_channel(4.5, 2), 0.0);

        for sr in [44_100.0_f64, 48_000.0, 96_000.0, 192_000.0] {
            let cap = (sr * 0.02).ceil() as usize;
            let mut line = DelayLine::new(cap);
            for i in 0..(cap + 16) {
                let t = i as f64 / sr;
                let l = (TAU * 317.0 * t).sin() as f32 * 0.8;
                let r = ((TAU * 523.0 * t).cos() * 0.6 + (TAU * 131.0 * t).sin() * 0.3) as f32;
                line.write([l, r]);
            }

            let cap_f = line.capacity() as f64;
            let test_delays = [
                -5.0,
                0.0,
                0.5,
                1.0,
                1.25,
                1.999_999_9,
                2.0,
                2.37,
                15.5,
                sr * 0.0075 + 0.333,
                cap_f - 1.5,
                cap_f - 0.25,
                cap_f,
                cap_f + 10.0,
                f64::NAN,
                f64::INFINITY,
            ];
            for &d in &test_delays {
                let stereo = line.read_cubic(d);
                assert_eq!(
                    line.read_cubic_channel(d, 0),
                    stereo[0],
                    "sr={sr} delay={d}: Left channel mismatch"
                );
                assert_eq!(
                    line.read_cubic_channel(d, 1),
                    stereo[1],
                    "sr={sr} delay={d}: Right channel mismatch"
                );
                assert_eq!(line.read_cubic_channel(d, 2), 0.0);
                assert_eq!(line.read_cubic_channel(d, 99), 0.0);
            }
        }
    }

    #[test]
    fn a_repeat_is_the_sound_it_repeats_unless_the_high_cut_is_set() {
        let sr = 48_000.0;
        let bpm = Bpm::clamped(120.0);
        let step = (sr * bpm.step_seconds()) as usize;
        // The power of the first repeat of a burst of a 12 kHz tone, and of the second,
        // which has been round once more.
        let repeats = |high_cut_hz: f32| {
            let mut delay = Delay::new(sr);
            let patch = DelayPatch {
                mode: DelayMode::Stereo,
                steps: 1.0,
                feedback: 0.5,
                high_cut_hz,
                mix: 1.0,
            };
            delay.set_parameters(patch, bpm);
            let mut power = [0.0_f64; 3];
            for n in 0..3 * step {
                let turn = std::f64::consts::TAU * 12_000.0 * n as f64 / sr;
                let x = if n < step / 2 {
                    (turn.sin() * 0.5) as f32
                } else {
                    0.0
                };
                let heard = delay.process([x, x], false);
                power[n / step] += f64::from(heard[0]) * f64::from(heard[0]);
            }
            (power[1], power[2])
        };
        // Open, the second is the first turned down by the feedback and nothing else.
        let (first, second) = repeats(*bounds::HIGH_CUT_HZ.end());
        assert!((second / first - 0.25).abs() < 1e-4, "{}", second / first);
        // Set, each time round takes off what a one-pole low-pass there does, and the
        // first repeat, which has not been round, is as it was.
        let (cut_first, cut_second) = repeats(2_000.0);
        assert_eq!(cut_first, first);
        let left = cut_second / cut_first / 0.25;
        let law = TptOnePoleLpf::magnitude(2_000.0, 12_000.0, sr).powi(2);
        assert!((left / law - 1.0).abs() < 0.02, "{left} against {law}");
    }
}
