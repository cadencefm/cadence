//! Stereo 8×8 Hadamard FDN + 4-stage Schroeder diffuser [`Reverb`] insert processor
//! and exact `-60 dB` RT60 envelope math.
//!
//! All diffuser and FDN delay lengths are quantized to distinct prime (pairwise
//! coprime) integer frame counts for the active sample rate, preserving flat
//! allpass magnitude and clean HF response across all sample rates.
//! Automated `size` changes smoothly crossfade between coprime delay sets with zero
//! clicks. All storage is allocated once in `Reverb::new`; zero RT allocations.

use crate::biquad::TptOnePoleLpf;
use crate::bounds;
use crate::delay::MonoDelayLine;
use crate::fade::{
    crossed, BypassFader, BypassStep, Crossing, Crossover, DRAIN_MARGIN_FRAMES, TAIL_SILENCE_FLOOR,
};
use crate::finite::{sanitize_clamp, sanitize_frame};
use crate::float::Float;
use crate::gain::mix_stereo;
use crate::gain::stereo_ms_width_uncorrelated;
use crate::rate::{
    clamp_freq_hz, control_stride_last_tick, control_stride_mask, sanitize_sample_rate,
    NYQUIST_SAFE_RATIO,
};
use crate::smooth::{one_pole_coeff_ms, LogSmoother, Pace, Smoother, GLIDE_MS};
use crate::taper::log_to_norm;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbPatch {
    pub size: f32,
    pub decay_seconds: f32,
    pub damping_hz: f32,
    pub predelay_ms: f32,
    pub mix: f32,
    pub width: f32,
}

impl ReverbPatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        size: 0.55,
        decay_seconds: 2.4,
        damping_hz: 6000.0,
        predelay_ms: 12.0,
        mix: 0.25,
        width: 0.8,
    };
}

impl Default for ReverbPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

const LINES: usize = 8;
/// How long a line of the network is built to be, in seconds: room for the longest
/// line at the largest size (about 101 ms) and the prime length it is moved to.
const LINE_CAP_SECONDS: f64 = 0.115;
/// How long the predelay is built to be, in seconds: room for the longest predelay
/// ([`bounds::PREDELAY_MS`]) and the frame a reading between two frames reaches.
const PREDELAY_CAP_SECONDS: f64 = 0.125;
/// How long a diffuser is built to be, in seconds: room for the longest (about 6 ms)
/// at any rate and the prime length it is moved to.
const DIFFUSER_CAP_SECONDS: f64 = 0.008;
/// How often the damping's cutoff is worked out again as it glides, in hertz.
const CONTROL_RATE_HZ: f64 = 3_000.0;
/// The most a line feeds back into the network: under unity, so a tail always dies
/// away. At the longest decay the shortest line feeds back about 0.99, under it.
const MOST_FEEDBACK: f64 = 0.9995;
const BASE_FDN_48K: [f64; LINES] = [
    1493.0, 1601.0, 1747.0, 1867.0, 1999.0, 2137.0, 2281.0, 2417.0,
];
const BASE_DIFFUSER_48K: [f64; 4] = [149.0, 263.0, 163.0, 293.0];
const LEFT: [f32; LINES] = [1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0];
const RIGHT: [f32; LINES] = [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0];
const NORM: f32 = std::f32::consts::FRAC_1_SQRT_2 * 0.5;
const ALLPASS_GAIN: f32 = 0.6;

/// Exact perceptual RT60 decay amplitude envelope (`10^(-3 * t / decay_seconds)`),
/// reaching `-60 dB` (`0.001`) at `t_sec == decay_seconds`.
#[inline]
pub fn reverb_rt60_envelope(decay_seconds: f32, t_sec: f32) -> f32 {
    if !t_sec.is_finite() || t_sec <= 0.0 {
        return 1.0;
    }
    let (dec_lo, dec_hi) = bounds::DECAY_SECONDS.into_inner();
    let decay = sanitize_clamp(
        f64::from(decay_seconds),
        f64::from(dec_lo),
        f64::from(dec_hi),
        f64::from(ReverbPatch::default().decay_seconds),
    );
    10.0_f64
        .powf(-3.0 * f64::from(t_sec) / decay)
        .clamp(0.0, 1.0) as f32
}

/// High-frequency damped RT60 envelope for UI reverb tail curves.
#[inline]
pub fn reverb_hf_rt60_envelope(decay_seconds: f32, damping_hz: f32, t_sec: f32) -> f32 {
    if !t_sec.is_finite() || t_sec <= 0.0 {
        return 1.0;
    }
    let (damp_lo, damp_hi) = bounds::DAMPING_HZ.into_inner();
    let (dec_lo, dec_hi) = bounds::DECAY_SECONDS.into_inner();
    let damp_norm = f64::from(log_to_norm(damping_hz, damp_lo, damp_hi));
    let hf_mult = 1.0 + 3.0 * (1.0 - damp_norm);
    let decay = sanitize_clamp(
        f64::from(decay_seconds),
        f64::from(dec_lo),
        f64::from(dec_hi),
        f64::from(ReverbPatch::default().decay_seconds),
    );
    10.0_f64
        .powf(-3.0 * hf_mult * f64::from(t_sec) / decay)
        .clamp(0.0, 1.0) as f32
}

#[inline]
fn is_prime(n: usize) -> bool {
    if n < 2 {
        return false;
    }
    if n == 2 || n == 3 {
        return true;
    }
    if n.is_multiple_of(2) || n.is_multiple_of(3) {
        return false;
    }
    let mut d = 5usize;
    while d * d <= n {
        if n.is_multiple_of(d) || n.is_multiple_of(d + 2) {
            return false;
        }
        d += 6;
    }
    true
}

/// Find the closest prime integer in `[min_val, max_val]` not already present in `used`.
/// Distinct primes are guaranteed pairwise coprime, maximizing FDN modal density.
fn nearest_distinct_prime(target: usize, used: &[usize], min_val: usize, max_val: usize) -> usize {
    let lo = min_val.max(2);
    let hi = max_val.max(lo);
    let center = target.clamp(lo, hi);
    let max_span = center.saturating_sub(lo).max(hi.saturating_sub(center));
    for offset in 0..=max_span {
        if let Some(up) = center.checked_add(offset) {
            if up <= hi && is_prime(up) && !used.contains(&up) {
                return up;
            }
        }
        if offset > 0 {
            if let Some(dn) = center.checked_sub(offset) {
                if dn >= lo && is_prime(dn) && !used.contains(&dn) {
                    return dn;
                }
            }
        }
    }
    center
}

fn coprime_scaled_lengths<const N: usize>(
    base_48k: [f64; N],
    scale: f64,
    sample_rate: f64,
    max_len: usize,
) -> [usize; N] {
    let mut out = [2usize; N];
    for (i, base) in base_48k.into_iter().enumerate() {
        let target = (base * scale * sample_rate / 48_000.0).round() as usize;
        let prime = nearest_distinct_prime(target, out.get(..i).unwrap_or(&[]), 5, max_len);
        if let Some(slot) = out.get_mut(i) {
            *slot = prime;
        }
    }
    out
}

/// Stereo 8×8 Hadamard FDN reverb with 4 integer-prime Schroeder diffusers,
/// coprime-integer FDN delay lengths, [`TptOnePoleLpf`] damping, smooth
/// predelay/mix/width/size transitions, and click-free bypass crossfade.
pub struct Reverb {
    sample_rate: f64,
    lines: [MonoDelayLine; LINES],
    predelay: [MonoDelayLine; 2],
    diffuser: [MonoDelayLine; 4],
    diffuser_lengths: [usize; 4],
    damping_lpf: [TptOnePoleLpf; LINES],
    /// How long each line is, in frames: a change of size crosses from one set of
    /// readings to the other.
    lengths: Crossover<[usize; LINES]>,
    feedback: [Smoother; LINES],
    damping_hz: LogSmoother,
    damping_coeff: f64,
    cached_damping_bits: u64,
    predelay_frames: Smoother,
    mix: Smoother,
    width: Smoother,
    bypass: BypassFader,
    target: ReverbPatch,
    ctrl_count: u32,
    ctrl_mask: u32,
    tail_silent_frames: u32,
    tail_quiet: bool,
    last_pace: Pace,
    has_processed: bool,
}

/// How many times its length at 48 kHz's base a line is at `size`, from `0.0` to `1.0`:
/// from 0.65 to twice as long.
#[inline]
fn line_scale(size: f64) -> f64 {
    0.65 + 1.35 * size
}

/// The longest of a set of line lengths.
#[inline]
fn longest(lengths: [usize; LINES]) -> usize {
    lengths.into_iter().max().unwrap_or(0)
}

impl Reverb {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let line_cap = (sr * LINE_CAP_SECONDS).ceil() as usize;
        let predelay_cap = (sr * PREDELAY_CAP_SECONDS).ceil() as usize;
        let diff_cap = (sr * DIFFUSER_CAP_SECONDS).ceil() as usize;
        let diffuser_lengths = coprime_scaled_lengths(BASE_DIFFUSER_48K, 1.0, sr, diff_cap);
        let default = ReverbPatch::default();
        let (damp_lo, damp_hi) = bounds::DAMPING_HZ.into_inner();
        let init_damp = clamp_freq_hz(
            sanitize_clamp(
                f64::from(default.damping_hz),
                f64::from(damp_lo),
                f64::from(damp_hi),
                f64::from(default.damping_hz),
            ),
            f64::from(damp_lo),
            sr,
            f64::from(default.damping_hz),
        );
        let initial_lengths = coprime_scaled_lengths(
            BASE_FDN_48K,
            line_scale(f64::from(default.size)),
            sr,
            line_cap,
        );
        let mut effect = Self {
            sample_rate: sr,
            lines: std::array::from_fn(|_| MonoDelayLine::new(line_cap)),
            predelay: std::array::from_fn(|_| MonoDelayLine::new(predelay_cap)),
            diffuser: std::array::from_fn(|_| MonoDelayLine::new(diff_cap)),
            diffuser_lengths,
            damping_lpf: std::array::from_fn(|_| TptOnePoleLpf::new(sr, init_damp)),
            lengths: Crossover::new(initial_lengths, sr),
            feedback: std::array::from_fn(|_| Smoother::new(0.0, GLIDE_MS, sr)),
            damping_hz: LogSmoother::new_clamped(
                init_damp,
                f64::from(damp_lo),
                (sr * NYQUIST_SAFE_RATIO).min(f64::from(damp_hi)),
            ),
            damping_coeff: one_pole_coeff_ms(GLIDE_MS, sr),
            cached_damping_bits: init_damp.to_bits(),
            predelay_frames: Smoother::new(0.0, GLIDE_MS, sr),
            mix: Smoother::new(f64::from(default.mix), GLIDE_MS, sr),
            width: Smoother::new(f64::from(default.width), GLIDE_MS, sr),
            bypass: BypassFader::new(sr),
            target: default,
            ctrl_count: 0,
            ctrl_mask: control_stride_mask(sr, CONTROL_RATE_HZ),
            tail_silent_frames: 0,
            tail_quiet: true,
            last_pace: Pace::Glide,
            has_processed: false,
        };
        effect.set_parameters(default);
        effect
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.bypass.is_idle()
    }

    #[cfg(test)]
    pub(crate) fn damping_hz_current(&self) -> f64 {
        self.damping_hz.current()
    }

    /// Integer-prime Schroeder diffuser delay lengths in frames at the active sample rate.
    #[inline]
    pub fn diffuser_lengths(&self) -> [usize; 4] {
        self.diffuser_lengths
    }

    /// Active integer-prime FDN delay lengths in frames at the active sample rate.
    #[inline]
    pub fn fdn_lengths(&self) -> [usize; LINES] {
        self.lengths.target()
    }

    pub fn reset(&mut self) {
        for ring in self
            .lines
            .iter_mut()
            .chain(self.predelay.iter_mut())
            .chain(self.diffuser.iter_mut())
        {
            ring.reset();
        }
        for lpf in &mut self.damping_lpf {
            lpf.reset();
        }
        self.lengths.settle();
        for fb in &mut self.feedback {
            fb.snap(fb.target());
        }
        self.damping_hz.snap_to_target();
        let damp = self.damping_hz.current();
        self.cached_damping_bits = damp.to_bits();
        for lpf in &mut self.damping_lpf {
            lpf.set_cutoff(self.sample_rate, damp);
        }
        self.predelay_frames.snap(self.predelay_frames.target());
        self.mix.snap(self.mix.target());
        self.width.snap(self.width.target());
        self.bypass.reset();
        self.ctrl_count = 0;
        self.tail_silent_frames = 0;
        self.tail_quiet = true;
        self.last_pace = Pace::Glide;
        self.has_processed = false;
    }

    /// Update parameters, gliding continuous parameters over [`GLIDE_MS`].
    pub fn set_parameters(&mut self, patch: ReverbPatch) {
        self.set_parameters_paced(patch, Pace::Glide);
    }

    /// Snap all parameters directly to `patch` and mark initialized so subsequent
    /// paced updates ramp or glide from these settings.
    pub fn snap_parameters(&mut self, patch: ReverbPatch) {
        self.apply_parameters(patch, Pace::Glide, true);
    }

    /// Update parameters at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    ///
    /// Room size keeps its crossfade between coprime delay sets.
    pub fn set_parameters_paced(&mut self, patch: ReverbPatch, pace: Pace) {
        self.apply_parameters(patch, pace, false);
    }

    fn apply_parameters(&mut self, patch: ReverbPatch, pace: Pace, force_snap: bool) {
        let def = ReverbPatch::default();
        let (size_lo, size_hi) = bounds::SIZE.into_inner();
        let (dec_lo, dec_hi) = bounds::DECAY_SECONDS.into_inner();
        let (damp_lo, damp_hi) = bounds::DAMPING_HZ.into_inner();
        let (pre_lo, pre_hi) = bounds::PREDELAY_MS.into_inner();
        let (mix_lo, mix_hi) = bounds::MIX.into_inner();
        let (width_lo, width_hi) = bounds::WIDTH.into_inner();
        let size = sanitize_clamp(
            f64::from(patch.size),
            f64::from(size_lo),
            f64::from(size_hi),
            f64::from(def.size),
        );
        let decay = sanitize_clamp(
            f64::from(patch.decay_seconds),
            f64::from(dec_lo),
            f64::from(dec_hi),
            f64::from(def.decay_seconds),
        );
        let damp_hz = clamp_freq_hz(
            sanitize_clamp(
                f64::from(patch.damping_hz),
                f64::from(damp_lo),
                f64::from(damp_hi),
                f64::from(def.damping_hz),
            ),
            f64::from(damp_lo),
            self.sample_rate,
            f64::from(def.damping_hz),
        );
        let predelay_ms = sanitize_clamp(
            f64::from(patch.predelay_ms),
            f64::from(pre_lo),
            f64::from(pre_hi),
            f64::from(def.predelay_ms),
        );
        let mix = sanitize_clamp(
            f64::from(patch.mix),
            f64::from(mix_lo),
            f64::from(mix_hi),
            f64::from(def.mix),
        );
        let width = sanitize_clamp(
            f64::from(patch.width),
            f64::from(width_lo),
            f64::from(width_hi),
            f64::from(def.width),
        );

        let sanitized = ReverbPatch {
            size: size as f32,
            decay_seconds: decay as f32,
            damping_hz: damp_hz as f32,
            predelay_ms: predelay_ms as f32,
            mix: mix as f32,
            width: width as f32,
        };
        if !force_snap
            && self.has_processed
            && self.target == sanitized
            && (matches!(pace, Pace::Ramp(_)) || self.last_pace == Pace::Glide)
        {
            return;
        }
        self.target = sanitized;
        self.last_pace = if force_snap || !self.has_processed {
            Pace::Glide
        } else {
            pace
        };

        let line_cap = self.lines[0].capacity();
        let new_lengths =
            coprime_scaled_lengths(BASE_FDN_48K, line_scale(size), self.sample_rate, line_cap);
        self.lengths.set(new_lengths);
        // Lines that hold nothing sound the same at any length.
        if force_snap || !self.has_processed || self.tail_quiet {
            self.lengths.settle();
        }

        let target_fb = new_lengths.map(|len| {
            let delay_sec = len as f64 / self.sample_rate;
            10.0_f64.powf(-3.0 * delay_sec / decay).min(MOST_FEEDBACK)
        });

        let predelay_frames =
            (predelay_ms * 0.001 * self.sample_rate).clamp(0.0, self.predelay[0].capacity() as f64);

        if force_snap || !self.has_processed {
            for (fb, val) in self.feedback.iter_mut().zip(target_fb) {
                fb.snap(val);
            }
            self.damping_hz.snap(damp_hz);
            self.cached_damping_bits = self.damping_hz.current().to_bits();
            for lpf in &mut self.damping_lpf {
                lpf.set_cutoff(self.sample_rate, damp_hz);
            }
            self.predelay_frames.snap(predelay_frames);
            self.mix.snap(mix);
            self.width.snap(width);
            if force_snap {
                self.has_processed = true;
            }
        } else {
            for (fb, val) in self.feedback.iter_mut().zip(target_fb) {
                fb.aim(val, pace);
            }
            self.damping_hz.aim(damp_hz, pace);
            self.predelay_frames.aim(predelay_frames, pace);
            self.mix.aim(mix, pace);
            self.width.aim(width, pace);
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        if let Some(last_tick) = control_stride_last_tick(self.ctrl_count, self.ctrl_mask, frames) {
            self.damping_hz
                .advance_silent(self.damping_coeff, last_tick + 1);
            let damp = self.damping_hz.current();
            let damp_bits = damp.to_bits();
            if damp_bits != self.cached_damping_bits {
                self.cached_damping_bits = damp_bits;
                for lpf in &mut self.damping_lpf {
                    lpf.set_cutoff(self.sample_rate, damp);
                }
            }
            let rem = frames - 1 - last_tick;
            if rem > 0 {
                self.damping_hz.advance_silent(self.damping_coeff, rem);
            }
        } else {
            self.damping_hz.advance_silent(self.damping_coeff, frames);
        }
        self.ctrl_count = self.ctrl_count.wrapping_add(frames as u32) & self.ctrl_mask;
        self.predelay_frames.advance_silent(frames);
        self.mix.advance_silent(frames);
        self.width.advance_silent(frames);
        for fb in &mut self.feedback {
            fb.advance_silent(frames);
        }
        self.lengths.advance_silent(frames);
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

        let damp = self.damping_hz.step(self.damping_coeff);
        if self.ctrl_count == 0 {
            let damp_bits = damp.to_bits();
            if damp_bits != self.cached_damping_bits {
                self.cached_damping_bits = damp_bits;
                for lpf in &mut self.damping_lpf {
                    lpf.set_cutoff(self.sample_rate, damp);
                }
            }
        }
        self.ctrl_count = self.ctrl_count.wrapping_add(1) & self.ctrl_mask;

        let predelay_frames = self.predelay_frames.next();
        let mix = self.mix.next();
        let width = self.width.next() as f32;

        // Age reverb tails naturally when bypassed by feeding silence into the network.
        let feed = if bypassed { [0.0; 2] } else { dry };
        let floor = f32::of(TAIL_SILENCE_FLOOR);
        let feed_silent = feed[0].abs() < floor && feed[1].abs() < floor;
        if !feed_silent {
            self.tail_quiet = false;
            self.tail_silent_frames = 0;
        }
        let [pre_l, pre_r] = &mut self.predelay;
        let [diff_l0, diff_l1, diff_r0, diff_r1] = &mut self.diffuser;
        let [dl0, dl1, dr0, dr1] = self.diffuser_lengths;
        let diffuse_ch = |input: f32,
                          predelay: &mut MonoDelayLine,
                          d0: &mut MonoDelayLine,
                          d1: &mut MonoDelayLine,
                          len0: usize,
                          len1: usize| {
            let predelayed = if predelay_frames <= 0.0 {
                input
            } else if predelay_frames < 1.0 {
                let prev = predelay.read_integer(1);
                input + (prev - input) * (predelay_frames as f32)
            } else {
                predelay.read_linear(predelay_frames)
            };
            predelay.write(input);
            let v0 = d0.allpass_integer(predelayed, len0, ALLPASS_GAIN);
            d1.allpass_integer(v0, len1, ALLPASS_GAIN)
        };
        let diffuse = [
            diffuse_ch(feed[0], pre_l, diff_l0, diff_l1, dl0, dl1),
            diffuse_ch(feed[1], pre_r, diff_r0, diff_r1, dr0, dr1),
        ];

        let reading = self.lengths.step();
        let mut read = [0.0_f32; LINES];
        match reading {
            Crossing::One(at) => {
                for ((read, line), at) in read.iter_mut().zip(&self.lines).zip(at) {
                    *read = line.read_integer(at);
                }
            }
            Crossing::Two { from, to, share } => {
                let share = share as f32;
                for (((read, line), from), to) in read.iter_mut().zip(&self.lines).zip(from).zip(to)
                {
                    *read = crossed(line.read_integer(from), line.read_integer(to), share);
                }
            }
        }
        let mut values = [0.0_f32; LINES];
        let mut wet = [0.0_f32; 2];
        let mut max_tail_abs = diffuse[0].abs().max(diffuse[1].abs());
        for ((((value, delayed), lpf), left_sign), right_sign) in values
            .iter_mut()
            .zip(read)
            .zip(&mut self.damping_lpf)
            .zip(LEFT)
            .zip(RIGHT)
        {
            max_tail_abs = max_tail_abs.max(delayed.abs());
            let damped = lpf.process_mono(f64::from(delayed)) as f32;
            *value = damped;
            wet[0] += delayed * left_sign * NORM;
            wet[1] += delayed * right_sign * NORM;
        }

        // Fast Walsh-Hadamard 8×8 orthogonal mixing matrix.
        let [v0, v1, v2, v3, v4, v5, v6, v7] = values;
        let (a0, a1, a2, a3, a4, a5, a6, a7) = (
            v0 + v1,
            v0 - v1,
            v2 + v3,
            v2 - v3,
            v4 + v5,
            v4 - v5,
            v6 + v7,
            v6 - v7,
        );
        let (b0, b1, b2, b3, b4, b5, b6, b7) = (
            a0 + a2,
            a1 + a3,
            a0 - a2,
            a1 - a3,
            a4 + a6,
            a5 + a7,
            a4 - a6,
            a5 - a7,
        );
        let values = [
            b0 + b4,
            b1 + b5,
            b2 + b6,
            b3 + b7,
            b0 - b4,
            b1 - b5,
            b2 - b6,
            b3 - b7,
        ];

        for ((((value, fb), line), left_sign), right_sign) in values
            .into_iter()
            .zip(&mut self.feedback)
            .zip(&mut self.lines)
            .zip(LEFT)
            .zip(RIGHT)
        {
            let fb = fb.next() as f32;
            let inject = (diffuse[0] * left_sign + diffuse[1] * right_sign) * NORM;
            let written = inject + value * NORM * fb;
            max_tail_abs = max_tail_abs.max(written.abs());
            line.write(written);
        }

        if !self.tail_quiet && feed_silent {
            if max_tail_abs < floor && self.damping_lpf.iter().all(TptOnePoleLpf::quiet) {
                self.tail_silent_frames = self.tail_silent_frames.saturating_add(1);
                let max_predelay = predelay_frames.max(self.predelay_frames.target());
                let max_diff = (self.diffuser_lengths[0] + self.diffuser_lengths[1])
                    .max(self.diffuser_lengths[2] + self.diffuser_lengths[3]);
                let read = match reading {
                    Crossing::One(at) => longest(at),
                    Crossing::Two { from, to, .. } => longest(from).max(longest(to)),
                };
                let max_fdn = read.max(longest(self.lengths.target()));
                let drain_frames = (max_predelay.ceil() as usize)
                    .saturating_add(max_diff)
                    .saturating_add(max_fdn)
                    .saturating_add(DRAIN_MARGIN_FRAMES as usize)
                    as u32;
                if self.tail_silent_frames >= drain_frames {
                    // O(1) ring resets (zero memset on RT thread) guarantee zero stale tails.
                    for ring in self
                        .lines
                        .iter_mut()
                        .chain(self.predelay.iter_mut())
                        .chain(self.diffuser.iter_mut())
                    {
                        ring.reset();
                    }
                    for lpf in &mut self.damping_lpf {
                        lpf.reset();
                    }
                    self.lengths.settle();
                    self.tail_silent_frames = 0;
                    self.tail_quiet = true;
                }
            } else {
                self.tail_silent_frames = 0;
            }
        }
        if bypass_settled {
            if self.tail_quiet {
                self.lengths.settle();
                self.bypass.mark_idle();
            }
            return dry;
        }

        wet = stereo_ms_width_uncorrelated(wet, width);
        mix_stereo(dry, wet, (mix * bypass_w) as f32)
    }
}

impl crate::effect::StereoEffect for Reverb {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Reverb::process(self, input, bypassed)
    }

    #[inline]
    fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        self.has_processed = true;
        self.bypass.check_idle_bypass(bypassed)
    }

    #[inline]
    fn reset(&mut self) {
        Reverb::reset(self);
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.tail_quiet && self.bypass.is_settled_for(bypassed)
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Reverb::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    const RATE: f64 = 48_000.0;

    /// How many frames a change of size takes: ten milliseconds at 48 kHz.
    fn crossing() -> usize {
        480
    }

    fn room(size: f32) -> ReverbPatch {
        ReverbPatch {
            size,
            decay_seconds: 0.45,
            damping_hz: 9_000.0,
            predelay_ms: 0.0,
            mix: 1.0,
            width: 1.0,
        }
    }

    /// What a reverb hearing a low tone gives for `frames`, set to each size in `changes`
    /// before the frame given with it.
    fn heard(changes: &[(usize, f32)], frames: usize) -> Vec<[f32; 2]> {
        heard_from(0, changes, frames)
    }

    /// What a reverb hearing silence and then, from frame `begins`, a low tone gives for
    /// `frames`, set to each size in `changes` before the frame given with it.
    fn heard_from(begins: usize, changes: &[(usize, f32)], frames: usize) -> Vec<[f32; 2]> {
        let mut reverb = Reverb::new(RATE);
        let mut changes = changes.iter().peekable();
        (0..frames)
            .map(|n| {
                while let Some(&(_, size)) = changes.next_if(|(at, _)| *at == n) {
                    reverb.set_parameters(room(size));
                }
                let x = if n < begins {
                    0.0
                } else {
                    (TAU * 55.0 * n as f64 / RATE).sin() as f32 * 0.5
                };
                reverb.process([x, x * 0.5], false)
            })
            .collect()
    }

    /// Where a change of size is asked for, and where the tone it hears begins: the
    /// lines of the smallest room, at most 1,571 frames long, read the tone through a
    /// crossing, and those of the largest, at least 2,999 long, the silence before it.
    const AT: usize = 10_000;
    const BEGINS: usize = AT - 2_000;

    #[test]
    fn a_change_of_size_crosses_along_a_raised_cosine_in_ten_milliseconds() {
        let frames = AT + 1_200;
        let smallest = heard_from(BEGINS, &[(0, 0.0)], frames);
        let changed = heard_from(BEGINS, &[(0, 0.0), (AT, 1.0)], frames);
        assert_eq!(changed[..AT], smallest[..AT]);
        let peak = smallest[AT..AT + 480]
            .iter()
            .map(|f| f[0].abs().max(f[1].abs()))
            .fold(0.0, f32::max);
        assert!(peak > 0.01);
        // Over 480 frames the old reading gives way along half a cosine: what is heard
        // is the old reading less the share of the way the crossing has come.
        for k in 0..479 {
            let along = (k + 1) as f64 / 480.0;
            let share = 0.5 - 0.5 * (PI * along).cos();
            for ch in 0..2 {
                let expected = (1.0 - share) * f64::from(smallest[AT + k][ch]);
                let heard = f64::from(changed[AT + k][ch]);
                assert!(
                    (heard - expected).abs() <= 1e-6 * f64::from(peak),
                    "frame {k} of the crossing, channel {ch}: {heard} against {expected}"
                );
            }
        }
        // From the 480th frame on it reads the new lengths alone, and hears the silence.
        assert!(changed[AT + 479..AT + 990].iter().all(|f| *f == [0.0; 2]));
    }

    /// The most what is heard moves from one frame to the next.
    fn most_step(heard: &[[f32; 2]]) -> f32 {
        heard
            .windows(2)
            .map(|w| (w[1][0] - w[0][0]).abs().max((w[1][1] - w[0][1]).abs()))
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_change_of_size_carries_no_step_larger_than_its_crossing_allows() {
        let (at, n) = (48_000, crossing());
        let frames = at + 4_800;
        let steady = heard(&[(0, 0.35)], frames);
        let changed = heard(&[(0, 0.35), (at, 0.72)], frames);
        // No frame moves by more than the tone through the room does, and the most the
        // raised cosine moves in a frame times how far apart two readings of it can be.
        let tone = most_step(&steady[at - 4_800..at]);
        let peak = changed[at - 4_800..]
            .iter()
            .map(|f| f[0].abs().max(f[1].abs()))
            .fold(0.0, f32::max);
        let allowed = tone + (PI / (2.0 * n as f64)) as f32 * 2.0 * peak;
        let step = most_step(&changed[at - 1..]);
        assert!(step <= allowed, "{step} against {allowed}");
    }

    #[test]
    fn a_change_of_size_asked_for_during_a_crossing_is_heard_a_crossing_later() {
        // Asked for halfway through the crossing to the largest room, a middling one is
        // heard as if asked for when that crossing ends, 480 frames after it began.
        let frames = AT + 2_200;
        let during = heard_from(BEGINS, &[(0, 0.0), (AT, 1.0), (AT + 240, 0.5)], frames);
        let after = heard_from(BEGINS, &[(0, 0.0), (AT, 1.0), (AT + 480, 0.5)], frames);
        assert_eq!(during, after);
        // Between the two crossings the largest room's lengths read silence alone; then
        // the middling room's reach the tone.
        assert_eq!(during[AT + 479], [0.0; 2]);
        assert!(during[AT + 480..AT + 960].iter().any(|f| f[0].abs() > 1e-3));
        // Asked for at once, it is heard at once.
        let at_once = heard_from(BEGINS, &[(0, 0.0), (AT, 0.5)], frames);
        assert_ne!(during[AT..AT + 480], at_once[AT..AT + 480]);
    }

    #[test]
    fn rt60_envelope_hits_exact_minus_60_db_at_decay_seconds() {
        for decay in [0.5_f32, 2.4, 8.0] {
            assert_eq!(reverb_rt60_envelope(decay, 0.0), 1.0);
            let at_rt60 = reverb_rt60_envelope(decay, decay);
            let db = crate::level::lin_to_db(at_rt60);
            assert!(
                (db + 60.0).abs() < 0.05,
                "decay={decay}: expected -60.0 dB at t=decay, got {db:.2} dB"
            );
        }
    }

    #[test]
    fn diffusers_are_distinct_primes_with_exact_unity_magnitude_at_44k_48k_96k() {
        for sr in [44_100u32, 48_000, 96_000] {
            let verb = Reverb::new(f64::from(sr));
            let diffs = verb.diffuser_lengths();
            let fdn = verb.fdn_lengths();
            for &d in &diffs {
                assert!(is_prime(d), "sr={sr}: diffuser len {d} must be prime");
            }
            for &l in &fdn {
                assert!(is_prime(l), "sr={sr}: FDN len {l} must be prime");
            }
            // All FDN lengths pairwise distinct.
            for i in 0..LINES {
                for j in (i + 1)..LINES {
                    assert_ne!(fdn[i], fdn[j], "sr={sr}: duplicate FDN prime");
                }
            }

            // Direct Schroeder allpass magnitude verification near Nyquist (NYQUIST_SAFE_RATIO * sr) & midband.
            for &freq in &[400.0_f64, 4_000.0, f64::from(sr) * NYQUIST_SAFE_RATIO] {
                let mut ap = MonoDelayLine::new(diffs[0] + 8);
                let warmup = sr as usize / 4;
                let measure = sr as usize / 4;
                let mut in_sq = 0.0;
                let mut out_sq = 0.0;
                for i in 0..(warmup + measure) {
                    let x = (TAU * freq * i as f64 / f64::from(sr)).sin() as f32 * 0.5;
                    let y = ap.allpass_integer(x, diffs[0], ALLPASS_GAIN);
                    if i >= warmup {
                        in_sq += f64::from(x) * f64::from(x);
                        out_sq += f64::from(y) * f64::from(y);
                    }
                }
                let gain_db = crate::level::lin_to_db((out_sq / in_sq).sqrt());
                assert!(
                    gain_db.abs() < 0.15,
                    "sr={sr} freq={freq}: allpass magnitude drift {gain_db:+.3} dB (expected 0.0 dB)"
                );
            }
        }
    }

    #[test]
    fn reverb_tail_decays_cleanly_across_sample_rates_with_zero_nans() {
        for sr in [44_100u32, 48_000, 96_000] {
            let mut short = Reverb::new(f64::from(sr));
            short.set_parameters(ReverbPatch {
                decay_seconds: 0.4,
                damping_hz: 12_000.0,
                predelay_ms: 0.0,
                mix: 1.0,
                ..ReverbPatch::default()
            });
            let mut long = Reverb::new(f64::from(sr));
            long.set_parameters(ReverbPatch {
                decay_seconds: 3.0,
                damping_hz: 12_000.0,
                predelay_ms: 0.0,
                mix: 1.0,
                ..ReverbPatch::default()
            });

            let total = sr as usize; // 1 second
            let mut e_short = 0.0_f64;
            let mut e_long = 0.0_f64;
            let mut stereo_diff = 0.0_f64;
            for i in 0..total {
                let x = if i == 0 { [0.8, 0.0] } else { [0.0, 0.0] };
                let ys = short.process(x, false);
                let yl = long.process(x, false);
                assert!(ys[0].is_finite() && ys[1].is_finite());
                assert!(yl[0].is_finite() && yl[1].is_finite());
                assert!(yl[0].abs() < 2.0 && yl[1].abs() < 2.0);
                if i >= total / 2 {
                    e_short += f64::from(ys[0]).powi(2) + f64::from(ys[1]).powi(2);
                    e_long += f64::from(yl[0]).powi(2) + f64::from(yl[1]).powi(2);
                    stereo_diff += f64::from(yl[0] - yl[1]).powi(2);
                }
            }
            assert!(
                e_long > e_short * 20.0,
                "sr={sr}: long={e_long}, short={e_short}"
            );
            assert!(
                stereo_diff > 1e-5,
                "sr={sr}: reverb must produce stereo width"
            );
        }
    }

    #[test]
    fn reverb_width_preserves_wet_energy_and_bypass_drains_to_idle() {
        for sr in [44_100u32, 48_000, 96_000, 192_000] {
            // 1. Uncorrelated wet output preserves RMS across width = 0.0 .. 1.0 without -6 dB loss.
            let measure_rms = |width: f32| -> f64 {
                let mut verb = Reverb::new(f64::from(sr));
                verb.set_parameters(ReverbPatch {
                    size: 0.5,
                    decay_seconds: 1.0,
                    damping_hz: 12_000.0,
                    predelay_ms: 0.0,
                    mix: 1.0,
                    width,
                });
                let total = (f64::from(sr) * 0.25) as usize;
                let mut energy = 0.0_f64;
                for i in 0..total {
                    let x = if i == 0 { [1.0, 0.0] } else { [0.0, 0.0] };
                    let y = verb.process(x, false);
                    energy += f64::from(y[0]).powi(2) + f64::from(y[1]).powi(2);
                }
                (energy / (2.0 * total as f64)).sqrt()
            };
            let rms_wide = measure_rms(1.0);
            let rms_mono = measure_rms(0.0);
            let drift_db = crate::level::lin_to_db(rms_mono / rms_wide);
            assert!(
                drift_db.abs() < 0.75,
                "sr={sr}: width 1.0->0.0 wet RMS drifted by {drift_db:+.2} dB (wide={rms_wide:.5}, mono={rms_mono:.5})"
            );

            // 2. Bypassed reverb drains its tail naturally to idle, then un-bypasses cleanly.
            let mut verb = Reverb::new(f64::from(sr));
            verb.set_parameters(ReverbPatch {
                size: 0.2,
                decay_seconds: 0.12,
                damping_hz: 8_000.0,
                predelay_ms: 2.0,
                mix: 1.0,
                width: 1.0,
            });
            let _ = verb.process([1.0, -1.0], false);
            assert!(!verb.is_idle());
            let drain_limit = (f64::from(sr) * 1.2) as usize;
            for _ in 0..drain_limit {
                let out = verb.process([0.25, -0.25], true);
                assert!(out[0].is_finite() && out[1].is_finite());
                if verb.is_idle() {
                    break;
                }
            }
            assert!(
                verb.is_idle(),
                "sr={sr}: bypassed reverb must settle to idle after short tail drains"
            );
            // Once idle, un-bypassing with silence must produce exact zero (zero stale tail).
            for _ in 0..256 {
                assert_eq!(verb.process([0.0, 0.0], false), [0.0, 0.0]);
            }

            // 3. NaN parameters sanitize cleanly without poisoning FDN state.
            verb.set_parameters(ReverbPatch {
                size: f32::NAN,
                decay_seconds: f32::NAN,
                damping_hz: f32::NAN,
                predelay_ms: f32::NAN,
                mix: f32::NAN,
                width: f32::NAN,
            });
            let y = verb.process([0.5, -0.5], false);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
    }

    #[test]
    fn reverb_damping_smooths_logarithmically_across_sample_rates() {
        for sr in [44_100u32, 48_000, 96_000, 192_000] {
            let sr_f = f64::from(sr);
            let mut verb = Reverb::new(sr_f);
            let start_hz = 500.0_f32;
            let target_hz = 12_500.0_f32;
            verb.set_parameters(ReverbPatch {
                damping_hz: start_hz,
                mix: 1.0,
                ..ReverbPatch::default()
            });
            let _ = verb.process([0.2, -0.2], false);
            assert!((verb.damping_hz_current() - f64::from(start_hz)).abs() < 1e-6);

            verb.set_parameters(ReverbPatch {
                damping_hz: target_hz,
                mix: 1.0,
                ..ReverbPatch::default()
            });

            // At t = tau * ln(2), LogSmoother reaches geometric mean sqrt(500 * 12500) = 2500 Hz.
            // A damping glides in four milliseconds.
            let tau = 0.004;
            let half_frames = (tau * 2.0_f64.ln() * sr_f).round() as usize;
            let mut prev = verb.damping_hz_current();
            for _ in 0..half_frames {
                let y = verb.process([0.0, 0.0], false);
                assert!(y[0].is_finite() && y[1].is_finite());
                let cur = verb.damping_hz_current();
                assert!(cur >= prev - 1e-9 && cur <= f64::from(target_hz) + 1e-6);
                prev = cur;
            }
            let geo_mean = (f64::from(start_hz) * f64::from(target_hz)).sqrt();
            assert!(
                (verb.damping_hz_current() - geo_mean).abs() / geo_mean < 0.05,
                "sr={sr}: expected log midpoint ~{geo_mean:.1} Hz, got {:.1} Hz",
                verb.damping_hz_current()
            );

            for _ in 0..((sr_f * 0.20) as usize) {
                let _ = verb.process([0.0, 0.0], false);
            }
            assert!(
                (verb.damping_hz_current() - f64::from(target_hz)).abs() < 1e-2,
                "sr={sr}: damping_hz did not settle to {target_hz}, got {}",
                verb.damping_hz_current()
            );

            // Out-of-range frequency clamps cleanly to NYQUIST_SAFE_RATIO * sr.
            verb.set_parameters(ReverbPatch {
                damping_hz: 1_000_000.0,
                mix: 1.0,
                ..ReverbPatch::default()
            });
            for _ in 0..((sr_f * 0.20) as usize) {
                let _ = verb.process([0.0, 0.0], false);
            }
            assert!(
                verb.damping_hz_current() <= sr_f * NYQUIST_SAFE_RATIO + 1e-6,
                "sr={sr}: damping_hz exceeded Nyquist cap: {}",
                verb.damping_hz_current()
            );
        }
    }

    #[test]
    fn reverb_predelay_subframe_sweep_crosses_one_frame_without_click() {
        let sr = 48_000u32;
        let mut verb = Reverb::new(f64::from(sr));
        verb.set_parameters(ReverbPatch {
            predelay_ms: 0.0,
            mix: 1.0,
            size: 0.4,
            decay_seconds: 1.0,
            ..ReverbPatch::default()
        });
        // Prime steady tone then sweep predelay across the 0..2 frame boundary (0 -> 0.05 ms).
        let mut prev = [0.0_f32; 2];
        let mut max_step = 0.0_f32;
        for i in 0..2048 {
            if i == 512 {
                verb.set_parameters(ReverbPatch {
                    predelay_ms: 0.1,
                    mix: 1.0,
                    size: 0.4,
                    decay_seconds: 1.0,
                    ..ReverbPatch::default()
                });
            }
            let x = (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(sr)).sin() as f32 * 0.4;
            let y = verb.process([x, -x], false);
            assert!(y[0].is_finite() && y[1].is_finite());
            if i > 512 {
                max_step = max_step
                    .max((y[0] - prev[0]).abs())
                    .max((y[1] - prev[1]).abs());
            }
            prev = y;
        }
        assert!(
            max_step < 0.25,
            "sub-frame predelay sweep across 1.0 frames clicked: max_step={max_step}"
        );
    }
}
