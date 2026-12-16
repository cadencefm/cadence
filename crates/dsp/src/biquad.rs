//! RBJ Audio EQ Cookbook biquads, bilinear/TPT 1-pole LPF & HPF filters,
//! normalized stereo DC blocker, and Cadence's 4-band studio `Eq` insert.
//!
//! Analytical frequency responses (`BiquadCoeffs::magnitude_db`,
//! `TptOnePoleLpf::magnitude_db`, `TptOnePoleHpf::magnitude_db`, `eq_response_db`)
//! share the exact same formulas as the real-time DSP processors so UI plots
//! never drift from heard audio.

use crate::bounds::{self, at_end_stop, End};
use crate::fade::{BypassFader, BypassStep, TAIL_SILENCE_FLOOR};
use crate::finite::{
    flush_denormal, sanitize_at_least, sanitize_clamp, sanitize_frame, sanitize_sample,
};
use crate::float::Float;
use crate::gain::mix_stereo;
use crate::level::{db_to_lin, lin_to_db};
use crate::rate::{clamp_freq_hz, sanitize_sample_rate};
use crate::smooth::{one_pole_coeff_ms, ramp_delta, Pace, GLIDE_MS};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqPatch {
    pub hpf_hz: f32,
    pub low_db: f32,
    pub mid_db: f32,
    pub mid_hz: f32,
    pub mid_q: f32,
    pub high_db: f32,
}

impl EqPatch {
    /// The settings a new one starts with.
    pub const DEFAULT: Self = Self {
        hpf_hz: 20.0,
        low_db: 0.0,
        mid_db: 0.0,
        mid_hz: 1000.0,
        mid_q: 0.8,
        high_db: 0.0,
    };
}

impl Default for EqPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Maximum boost/cut magnitude (dB) accepted by RBJ shelf and peaking helpers so
/// `10^(gain_db / 40)` stays strictly bounded and finite.
pub const RBJ_MAX_GAIN_DB: f64 = 48.0;

/// Fixed low-shelf corner frequency (Hz) for Cadence's 4-band studio [`struct@Eq`].
pub const EQ_LOW_SHELF_HZ: f64 = 120.0;

/// Fixed high-shelf corner frequency (Hz) for Cadence's 4-band studio [`struct@Eq`].
pub const EQ_HIGH_SHELF_HZ: f64 = 6_000.0;

/// Bilinear-prewarped normalized frequency ratio `tan(pi * f / sr) / tan(pi * fc / sr)`
/// shared by TPT 1-pole filters, SVF, and Acid Ladder analytical frequency responses.
#[inline]
pub(crate) fn prewarped_freq_ratio(
    cutoff_hz: f64,
    freq_hz: f64,
    min_fc_hz: f64,
    default_fc_hz: f64,
    sample_rate: f64,
) -> f64 {
    let sr = sanitize_sample_rate(sample_rate);
    let fc = clamp_freq_hz(cutoff_hz, min_fc_hz, sr, default_fc_hz);
    let f = sanitize_clamp(freq_hz, 0.0, sr * 0.499_999, 0.0);
    (PI * f / sr).tan() / (PI * fc / sr).tan().max(1e-12)
}

/// Geometric half-gain bandwidth edges `(f_lo, f_hi)` (Hz) of a peaking EQ band centered
/// at `center_hz` with quality factor `q`, clamped into `20..=20_000 Hz`.
#[inline]
pub fn eq_band_half_gain_edges(center_hz: f32, q: f32) -> (f32, f32) {
    let fc = sanitize_clamp(f64::from(center_hz), 20.0, 20_000.0, 1_000.0);
    let q = sanitize_clamp(f64::from(q), 0.1, 32.0, 1.0);
    let inv_2q = 0.5 / q;
    let rad = (1.0 + inv_2q * inv_2q).sqrt();
    let f_lo = (fc * (rad - inv_2q)).clamp(20.0, 20_000.0) as f32;
    let f_hi = (fc * (rad + inv_2q)).clamp(20.0, 20_000.0) as f32;
    (f_lo, f_hi)
}

/// Normalized second-order biquad coefficients (`a0 == 1.0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    pub active: bool,
}

impl Default for BiquadCoeffs {
    fn default() -> Self {
        Self::bypass()
    }
}

impl BiquadCoeffs {
    /// Unity pass-through coefficients.
    #[inline]
    pub const fn bypass() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            active: false,
        }
    }

    /// Whether all five normalized biquad coefficients are finite.
    #[inline]
    pub fn is_finite(&self) -> bool {
        self.b0.is_finite()
            && self.b1.is_finite()
            && self.b2.is_finite()
            && self.a1.is_finite()
            && self.a2.is_finite()
    }

    #[inline]
    fn validated(self) -> Self {
        if self.is_finite() {
            self
        } else {
            Self::bypass()
        }
    }

    /// 12 dB/oct RBJ Cookbook high-pass filter.
    pub fn highpass(sample_rate: f64, freq_hz: f64, q: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let f = clamp_freq_hz(freq_hz, 10.0, sr, 10.0);
        let q = sanitize_at_least(q, 0.1);
        let w0 = TAU * f / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w0) * 0.5) / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: ((1.0 + cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            active: true,
        }
        .validated()
    }

    /// RBJ Cookbook low-shelf filter (`S = 1.0` Butterworth shelf slope).
    pub fn low_shelf(sample_rate: f64, freq_hz: f64, gain_db: f64) -> Self {
        let gain_db = sanitize_clamp(gain_db, -RBJ_MAX_GAIN_DB, RBJ_MAX_GAIN_DB, 0.0);
        if gain_db.abs() < 0.01 {
            return Self::bypass();
        }
        let sr = sanitize_sample_rate(sample_rate);
        let a = db_to_lin(gain_db * 0.5);
        let f = clamp_freq_hz(freq_hz, 20.0, sr, 20.0);
        let w0 = TAU * f / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() * 0.5 * 2.0_f64.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
            active: true,
        }
        .validated()
    }

    /// RBJ Cookbook peaking EQ filter.
    pub fn peaking(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        let gain_db = sanitize_clamp(gain_db, -RBJ_MAX_GAIN_DB, RBJ_MAX_GAIN_DB, 0.0);
        if gain_db.abs() < 0.01 {
            return Self::bypass();
        }
        let sr = sanitize_sample_rate(sample_rate);
        let a = db_to_lin(gain_db * 0.5);
        let f = clamp_freq_hz(freq_hz, 20.0, sr, 20.0);
        let q = sanitize_at_least(q, 0.1);
        let w0 = TAU * f / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
            active: true,
        }
        .validated()
    }

    /// RBJ Cookbook high-shelf filter (`S = 1.0` Butterworth shelf slope).
    pub fn high_shelf(sample_rate: f64, freq_hz: f64, gain_db: f64) -> Self {
        let gain_db = sanitize_clamp(gain_db, -RBJ_MAX_GAIN_DB, RBJ_MAX_GAIN_DB, 0.0);
        if gain_db.abs() < 0.01 {
            return Self::bypass();
        }
        let sr = sanitize_sample_rate(sample_rate);
        let a = db_to_lin(gain_db * 0.5);
        let f = clamp_freq_hz(freq_hz, 20.0, sr, 20.0);
        let w0 = TAU * f / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() * 0.5 * 2.0_f64.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (-2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (2.0 * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
            active: true,
        }
        .validated()
    }

    /// Exact linear magnitude `|H(e^{jω})|` at `freq_hz` for `sample_rate`.
    #[inline]
    pub fn magnitude(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        if !self.active {
            return 1.0;
        }
        let sr = sanitize_sample_rate(sample_rate);
        let w = TAU * sanitize_clamp(freq_hz, 0.0, sr * 0.5, 0.0) / sr;
        let cw = w.cos();
        let sw = w.sin();
        let c2w = (2.0 * w).cos();
        let s2w = (2.0 * w).sin();
        let nr = self.b0 + self.b1 * cw + self.b2 * c2w;
        let ni = -self.b1 * sw - self.b2 * s2w;
        let dr = 1.0 + self.a1 * cw + self.a2 * c2w;
        let di = -self.a1 * sw - self.a2 * s2w;
        nr.hypot(ni) / dr.hypot(di).max(1e-12)
    }

    /// Exact magnitude response in decibels (`-120 dB` floor).
    #[inline]
    pub fn magnitude_db(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        lin_to_db(self.magnitude(freq_hz, sample_rate))
    }

    #[inline]
    fn max_diff(self, other: Self) -> f64 {
        (self.b0 - other.b0)
            .abs()
            .max((self.b1 - other.b1).abs())
            .max((self.b2 - other.b2).abs())
            .max((self.a1 - other.a1).abs())
            .max((self.a2 - other.a2).abs())
    }
}

/// Stereo Transposed Direct-Form II biquad with smooth coefficient interpolation,
/// NaN protection, denormal flushing, and clean bypass state reset.
#[derive(Clone, Copy, Debug)]
pub struct StereoBiquad {
    current: BiquadCoeffs,
    target: BiquadCoeffs,
    smooth_coeff: f64,
    ramp_step: [f64; 5],
    ramp_remaining: usize,
    z1: [f64; 2],
    z2: [f64; 2],
}

impl Default for StereoBiquad {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl StereoBiquad {
    /// Construct a bypassed stereo biquad whose coefficients glide in [`GLIDE_MS`].
    pub fn new(sample_rate: f64) -> Self {
        Self {
            current: BiquadCoeffs::bypass(),
            target: BiquadCoeffs::bypass(),
            smooth_coeff: one_pole_coeff_ms(GLIDE_MS, sample_rate),
            ramp_step: [0.0; 5],
            ramp_remaining: 0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }

    /// Reset delay registers and snap coefficients to target immediately.
    pub fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
        self.current = self.target;
        self.ramp_step = [0.0; 5];
        self.ramp_remaining = 0;
    }

    /// Whether both stereo biquad delay registers have decayed below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.z1
            .iter()
            .chain(self.z2.iter())
            .all(|v| v.abs() < TAIL_SILENCE_FLOOR)
    }

    /// Snap coefficients immediately (for initialization or reset). Non-finite
    /// coefficient sets fall back cleanly to [`BiquadCoeffs::bypass`].
    pub fn snap_coeffs(&mut self, coeffs: BiquadCoeffs) {
        let safe = coeffs.validated();
        self.current = safe;
        self.target = safe;
        self.ramp_step = [0.0; 5];
        self.ramp_remaining = 0;
        if !safe.active {
            self.z1 = [0.0; 2];
            self.z2 = [0.0; 2];
        }
    }

    /// Set new target coefficients to interpolate smoothly (convex combination of
    /// stable 2nd-order denominators preserves strict BIBO stability). Non-finite
    /// coefficient sets fall back cleanly to [`BiquadCoeffs::bypass`].
    pub fn set_coeffs(&mut self, target: BiquadCoeffs) {
        self.aim_coeffs(target, Pace::Glide);
    }

    /// Aim coefficients toward `target` at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    ///
    /// Both glides and straight ramps form convex combinations of stable 2nd-order
    /// denominators, preserving strict BIBO stability on every frame.
    pub fn aim_coeffs(&mut self, target: BiquadCoeffs, pace: Pace) {
        let safe = target.validated();
        match pace {
            Pace::Glide => {
                self.target = safe;
                self.ramp_step = [0.0; 5];
                self.ramp_remaining = 0;
            }
            Pace::Ramp(frames) => {
                if safe == self.target {
                    return;
                }
                self.target = safe;
                if self.current == safe {
                    self.ramp_step = [0.0; 5];
                    self.ramp_remaining = 0;
                    return;
                }
                let n = frames.get();
                self.ramp_step = [
                    ramp_delta(self.current.b0, safe.b0, n),
                    ramp_delta(self.current.b1, safe.b1, n),
                    ramp_delta(self.current.b2, safe.b2, n),
                    ramp_delta(self.current.a1, safe.a1, n),
                    ramp_delta(self.current.a2, safe.a2, n),
                ];
                self.ramp_remaining = n;
            }
        }
    }

    /// Advance coefficient interpolation across `frames` silent or idle-bypassed samples.
    ///
    /// Costs O(1) for active ramps and when coefficients are already settled, and
    /// matches per-frame coefficient interpolation identically while gliding.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        if frames == 0 {
            return;
        }
        if !self.current.is_finite() {
            self.current = self.target.validated();
            self.ramp_step = [0.0; 5];
            self.ramp_remaining = 0;
            self.z1 = [0.0; 2];
            self.z2 = [0.0; 2];
        }
        if self.ramp_remaining > 0 {
            if frames >= self.ramp_remaining {
                self.current = self.target;
                self.ramp_step = [0.0; 5];
                self.ramp_remaining = 0;
                if !self.current.active {
                    self.z1 = [0.0; 2];
                    self.z2 = [0.0; 2];
                }
            } else {
                self.ramp_remaining -= frames;
                let k = frames as f64;
                self.current.b0 += self.ramp_step[0] * k;
                self.current.b1 += self.ramp_step[1] * k;
                self.current.b2 += self.ramp_step[2] * k;
                self.current.a1 += self.ramp_step[3] * k;
                self.current.a2 += self.ramp_step[4] * k;
                self.current.active = true;
            }
            return;
        }
        if self.current == self.target {
            if !self.current.active {
                self.z1 = [0.0; 2];
                self.z2 = [0.0; 2];
            }
            return;
        }
        let a = self.smooth_coeff;
        for _ in 0..frames {
            let diff = self.current.max_diff(self.target);
            if !diff.is_finite() || diff <= f64::SETTLED {
                if !diff.is_finite() {
                    self.z1 = [0.0; 2];
                    self.z2 = [0.0; 2];
                }
                self.current = self.target;
                if !self.current.active {
                    self.z1 = [0.0; 2];
                    self.z2 = [0.0; 2];
                }
                break;
            }
            self.current.b0 += (self.target.b0 - self.current.b0) * a;
            self.current.b1 += (self.target.b1 - self.current.b1) * a;
            self.current.b2 += (self.target.b2 - self.current.b2) * a;
            self.current.a1 += (self.target.a1 - self.current.a1) * a;
            self.current.a2 += (self.target.a2 - self.current.a2) * a;
            self.current.active = true;
        }
    }

    #[inline]
    fn step_channel(x: f64, z1: &mut f64, z2: &mut f64, c: BiquadCoeffs) -> f64 {
        let y = c.b0 * x + *z1;
        let next_z1 = c.b1 * x - c.a1 * y + *z2;
        let next_z2 = c.b2 * x - c.a2 * y;
        *z1 = flush_denormal(next_z1);
        *z2 = flush_denormal(next_z2);
        sanitize_sample(y)
    }

    /// Process one stereo `f64` frame.
    #[inline]
    pub fn process(&mut self, input: [f64; 2]) -> [f64; 2] {
        let x = [sanitize_sample(input[0]), sanitize_sample(input[1])];
        if !self.current.is_finite() {
            self.z1 = [0.0; 2];
            self.z2 = [0.0; 2];
            self.current = self.target.validated();
            self.ramp_step = [0.0; 5];
            self.ramp_remaining = 0;
            if !self.current.active {
                return x;
            }
        } else if self.ramp_remaining > 0 {
            self.ramp_remaining -= 1;
            if self.ramp_remaining == 0 {
                self.current = self.target;
                self.ramp_step = [0.0; 5];
                if !self.current.active {
                    self.z1 = [0.0; 2];
                    self.z2 = [0.0; 2];
                    return x;
                }
            } else {
                self.current.b0 += self.ramp_step[0];
                self.current.b1 += self.ramp_step[1];
                self.current.b2 += self.ramp_step[2];
                self.current.a1 += self.ramp_step[3];
                self.current.a2 += self.ramp_step[4];
                self.current.active = true;
            }
        } else {
            let diff = self.current.max_diff(self.target);
            if !diff.is_finite() || diff <= f64::SETTLED {
                if !diff.is_finite() {
                    self.z1 = [0.0; 2];
                    self.z2 = [0.0; 2];
                }
                self.current = self.target;
                if !self.current.active {
                    self.z1 = [0.0; 2];
                    self.z2 = [0.0; 2];
                    return x;
                }
            } else {
                let a = self.smooth_coeff;
                self.current.b0 += (self.target.b0 - self.current.b0) * a;
                self.current.b1 += (self.target.b1 - self.current.b1) * a;
                self.current.b2 += (self.target.b2 - self.current.b2) * a;
                self.current.a1 += (self.target.a1 - self.current.a1) * a;
                self.current.a2 += (self.target.a2 - self.current.a2) * a;
                self.current.active = true;
            }
        }

        let c = self.current;
        let ([z1_l, z1_r], [z2_l, z2_r]) = (&mut self.z1, &mut self.z2);
        [
            Self::step_channel(x[0], z1_l, z2_l, c),
            Self::step_channel(x[1], z1_r, z2_r, c),
        ]
    }
}

/// Bilinear / Topology-Preserving Transform (TPT) 1-pole low-pass filter (`-3.01 dB` at `fc`,
/// unity DC gain, zero Nyquist passband distortion across all sample rates).
#[derive(Clone, Copy, Debug)]
pub struct TptOnePoleLpf {
    g_coeff: f64,
    s: [f64; 2],
}

impl Default for TptOnePoleLpf {
    fn default() -> Self {
        Self::new(48_000.0, 8_000.0)
    }
}

impl TptOnePoleLpf {
    pub fn new(sample_rate: f64, cutoff_hz: f64) -> Self {
        let mut f = Self {
            g_coeff: 0.5,
            s: [0.0; 2],
        };
        f.set_cutoff(sample_rate, cutoff_hz);
        f
    }

    #[inline]
    pub fn set_cutoff(&mut self, sample_rate: f64, cutoff_hz: f64) {
        let sr = sanitize_sample_rate(sample_rate);
        let fc = clamp_freq_hz(cutoff_hz, 5.0, sr, 5.0);
        let g = (PI * fc / sr).tan();
        self.g_coeff = g / (1.0 + g);
    }

    #[inline]
    pub fn reset(&mut self) {
        self.s = [0.0; 2];
    }

    /// Whether both channel integrator states have decayed below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.s.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR)
    }

    #[inline]
    fn step_channel(g_coeff: f64, s: &mut f64, input: f64) -> f64 {
        let x = sanitize_sample(input);
        let v = g_coeff * (x - *s);
        let y = v + *s;
        *s = flush_denormal(y + v);
        y
    }

    #[inline]
    pub fn process_mono(&mut self, input: f64) -> f64 {
        Self::step_channel(self.g_coeff, &mut self.s[0], input)
    }

    #[inline]
    pub fn process_stereo(&mut self, input: [f64; 2]) -> [f64; 2] {
        let [s_l, s_r] = &mut self.s;
        [
            Self::step_channel(self.g_coeff, s_l, input[0]),
            Self::step_channel(self.g_coeff, s_r, input[1]),
        ]
    }

    /// Exact complex transfer function `H_LP(jw) = (re, im)` at `freq_hz` for `cutoff_hz`.
    #[inline]
    pub fn transfer(cutoff_hz: f64, freq_hz: f64, sample_rate: f64) -> (f64, f64) {
        let u = prewarped_freq_ratio(cutoff_hz, freq_hz, 5.0, 5.0, sample_rate);
        let denom = (1.0 + u * u).max(1e-24);
        (1.0 / denom, -u / denom)
    }

    /// Exact linear magnitude `|H_LP(jw)|` at `freq_hz` for `cutoff_hz` and `sample_rate`.
    #[inline]
    pub fn magnitude(cutoff_hz: f64, freq_hz: f64, sample_rate: f64) -> f64 {
        let u = prewarped_freq_ratio(cutoff_hz, freq_hz, 5.0, 5.0, sample_rate);
        1.0 / (1.0 + u * u).sqrt()
    }

    /// Exact magnitude response in decibels (`-3.01 dB` at `fc`, `0.0 dB` at DC).
    #[inline]
    pub fn magnitude_db(cutoff_hz: f64, freq_hz: f64, sample_rate: f64) -> f64 {
        lin_to_db(Self::magnitude(cutoff_hz, freq_hz, sample_rate))
    }
}

/// Bilinear / Topology-Preserving Transform (TPT) 1-pole high-pass filter (`-3.01 dB` at `fc`,
/// flat `0.0 dB` unity passband up to Nyquist across 44.1 / 48 / 96 kHz).
#[derive(Clone, Copy, Debug)]
pub struct TptOnePoleHpf {
    lpf: TptOnePoleLpf,
}

impl Default for TptOnePoleHpf {
    fn default() -> Self {
        Self::new(48_000.0, 100.0)
    }
}

impl TptOnePoleHpf {
    pub fn new(sample_rate: f64, cutoff_hz: f64) -> Self {
        Self {
            lpf: TptOnePoleLpf::new(sample_rate, cutoff_hz),
        }
    }

    #[inline]
    pub fn set_cutoff(&mut self, sample_rate: f64, cutoff_hz: f64) {
        self.lpf.set_cutoff(sample_rate, cutoff_hz);
    }

    #[inline]
    pub fn reset(&mut self) {
        self.lpf.reset();
    }

    /// Whether both channel integrator states have decayed below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.lpf.quiet()
    }

    #[inline]
    pub fn process_mono(&mut self, input: f64) -> f64 {
        let x = sanitize_sample(input);
        x - self.lpf.process_mono(x)
    }

    #[inline]
    pub fn process_stereo(&mut self, input: [f64; 2]) -> [f64; 2] {
        let x = [sanitize_sample(input[0]), sanitize_sample(input[1])];
        let lp = self.lpf.process_stereo(x);
        [x[0] - lp[0], x[1] - lp[1]]
    }

    /// Exact linear magnitude `|H_HP(jw)|` at `freq_hz` for `cutoff_hz` and `sample_rate`.
    #[inline]
    pub fn magnitude(cutoff_hz: f64, freq_hz: f64, sample_rate: f64) -> f64 {
        let u = prewarped_freq_ratio(cutoff_hz, freq_hz, 5.0, 5.0, sample_rate);
        u / (1.0 + u * u).sqrt()
    }

    /// Exact magnitude response in decibels (`-3.01 dB` at `fc`, `0.0 dB` at Nyquist).
    #[inline]
    pub fn magnitude_db(cutoff_hz: f64, freq_hz: f64, sample_rate: f64) -> f64 {
        lin_to_db(Self::magnitude(cutoff_hz, freq_hz, sample_rate))
    }
}

/// Single clean 12 Hz normalized stereo DC blocker (unity passband gain `(1 + r) / 2`).
#[derive(Clone, Copy, Debug)]
pub struct DcBlocker {
    r: f64,
    norm: f64,
    x1: [f64; 2],
    y1: [f64; 2],
}

impl Default for DcBlocker {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl DcBlocker {
    pub const CUTOFF_HZ: f64 = 12.0;

    pub fn new(sample_rate: f64) -> Self {
        let mut blocker = Self {
            r: 0.0,
            norm: 0.5,
            x1: [0.0; 2],
            y1: [0.0; 2],
        };
        blocker.set_sample_rate(sample_rate);
        blocker
    }

    /// Update DC-blocker pole coefficient for `sample_rate` (Hz) without clearing state.
    #[inline]
    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let sr = sanitize_sample_rate(sample_rate);
        let r = (-TAU * Self::CUTOFF_HZ / sr).exp();
        self.r = r;
        self.norm = (1.0 + r) * 0.5;
    }

    #[inline]
    pub fn reset(&mut self) {
        self.x1 = [0.0; 2];
        self.y1 = [0.0; 2];
    }

    #[inline]
    fn step_channel(r: f64, norm: f64, x1: &mut f64, y1: &mut f64, input: f64) -> f64 {
        let x = sanitize_sample(input);
        let y = x - *x1 + r * *y1;
        *x1 = x;
        *y1 = flush_denormal(y);
        *y1 * norm
    }

    #[inline]
    pub fn process_mono(&mut self, input: f64) -> f64 {
        Self::step_channel(self.r, self.norm, &mut self.x1[0], &mut self.y1[0], input)
    }

    #[inline]
    pub fn process_stereo(&mut self, input: [f64; 2]) -> [f64; 2] {
        let ([x1_l, x1_r], [y1_l, y1_r]) = (&mut self.x1, &mut self.y1);
        [
            Self::step_channel(self.r, self.norm, x1_l, y1_l, input[0]),
            Self::step_channel(self.r, self.norm, x1_r, y1_r, input[1]),
        ]
    }

    /// Whether both channels have settled below silence (`1e-7`).
    #[inline]
    pub fn quiet(&self) -> bool {
        self.x1.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR)
            && self.y1.iter().all(|v| v.abs() < TAIL_SILENCE_FLOOR)
    }
}

#[inline]
fn sanitize_eq_patch(patch: &EqPatch) -> EqPatch {
    let def = EqPatch::default();
    let (hpf_lo, hpf_hi) = bounds::HPF_HZ.into_inner();
    let (low_lo, low_hi) = bounds::LOW_DB.into_inner();
    let (mid_lo, mid_hi) = bounds::MID_DB.into_inner();
    let (mid_f_lo, mid_f_hi) = bounds::MID_HZ.into_inner();
    let (mid_q_lo, mid_q_hi) = bounds::MID_Q.into_inner();
    let (high_lo, high_hi) = bounds::HIGH_DB.into_inner();
    EqPatch {
        hpf_hz: sanitize_clamp(patch.hpf_hz, hpf_lo, hpf_hi, def.hpf_hz),
        low_db: sanitize_clamp(patch.low_db, low_lo, low_hi, def.low_db),
        mid_db: sanitize_clamp(patch.mid_db, mid_lo, mid_hi, def.mid_db),
        mid_hz: sanitize_clamp(patch.mid_hz, mid_f_lo, mid_f_hi, def.mid_hz),
        mid_q: sanitize_clamp(patch.mid_q, mid_q_lo, mid_q_hi, def.mid_q),
        high_db: sanitize_clamp(patch.high_db, high_lo, high_hi, def.high_db),
    }
}

/// Compute the 4 RBJ biquad stages for an `EqPatch` at `sample_rate`.
#[inline]
pub(crate) fn eq_stage_coeffs(patch: &EqPatch, sample_rate: f64) -> [BiquadCoeffs; 4] {
    let sr = sanitize_sample_rate(sample_rate);
    let p = sanitize_eq_patch(patch);
    // A high-pass set to the bottom of its range asks for no filter, and is out of the
    // path.
    let hpf = if at_end_stop(&bounds::HPF_HZ, End::Bottom, f64::from(p.hpf_hz)) {
        BiquadCoeffs::bypass()
    } else {
        BiquadCoeffs::highpass(sr, f64::from(p.hpf_hz), FRAC_1_SQRT_2)
    };
    let low = BiquadCoeffs::low_shelf(sr, EQ_LOW_SHELF_HZ, f64::from(p.low_db));
    let mid = BiquadCoeffs::peaking(
        sr,
        f64::from(p.mid_hz),
        f64::from(p.mid_q),
        f64::from(p.mid_db),
    );
    let high = BiquadCoeffs::high_shelf(sr, EQ_HIGH_SHELF_HZ, f64::from(p.high_db));
    [hpf, low, mid, high]
}

/// Exact analytical magnitude response in dB of Cadence's 4-band studio `Eq` at `freq_hz`.
///
/// Single source of truth for both the `Eq` kernel and anything that draws its response.
pub fn eq_response_db(patch: &EqPatch, freq_hz: f64, sample_rate: f64) -> f64 {
    let sr = sanitize_sample_rate(sample_rate);
    let stages = eq_stage_coeffs(patch, sr);
    let mag = stages
        .iter()
        .fold(1.0_f64, |acc, c| acc * c.magnitude(freq_hz, sr));
    lin_to_db(mag)
}

/// 4-band studio parametric EQ (`HPF` + `Low Shelf` + sweepable `Mid Peak` + `High Shelf`)
/// with smooth click-free coefficient interpolation and clean bypass crossfade/reset.
pub struct Eq {
    sample_rate: f64,
    last: EqPatch,
    has_processed: bool,
    hpf: StereoBiquad,
    low: StereoBiquad,
    mid: StereoBiquad,
    high: StereoBiquad,
    bypass: BypassFader,
}

impl Eq {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let mut eq = Self {
            sample_rate: sr,
            last: EqPatch::default(),
            has_processed: false,
            hpf: StereoBiquad::new(sr),
            low: StereoBiquad::new(sr),
            mid: StereoBiquad::new(sr),
            high: StereoBiquad::new(sr),
            bypass: BypassFader::new(sr),
        };
        eq.set_parameters(EqPatch::default());
        eq
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.bypass.is_idle()
    }

    pub fn reset(&mut self) {
        self.hpf.reset();
        self.low.reset();
        self.mid.reset();
        self.high.reset();
        self.bypass.reset();
        self.has_processed = false;
    }

    /// Update parameters, gliding toward them over [`GLIDE_MS`].
    pub fn set_parameters(&mut self, patch: EqPatch) {
        self.set_parameters_paced(patch, Pace::Glide);
    }

    /// Snap all bands directly to `patch` and mark the effect initialized so
    /// subsequent paced updates ramp or glide from these settings.
    pub fn snap_parameters(&mut self, patch: EqPatch) {
        self.apply_parameters(patch, Pace::Glide, true);
    }

    /// Update parameters at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    pub fn set_parameters_paced(&mut self, patch: EqPatch, pace: Pace) {
        self.apply_parameters(patch, pace, false);
    }

    fn apply_parameters(&mut self, patch: EqPatch, pace: Pace, force_snap: bool) {
        let sanitized = sanitize_eq_patch(&patch);
        if !force_snap && self.has_processed && sanitized == self.last {
            return;
        }
        self.last = sanitized;
        let [hpf, low, mid, high] = eq_stage_coeffs(&sanitized, self.sample_rate);
        if force_snap || !self.has_processed {
            self.hpf.snap_coeffs(hpf);
            self.low.snap_coeffs(low);
            self.mid.snap_coeffs(mid);
            self.high.snap_coeffs(high);
            if force_snap {
                self.has_processed = true;
            }
        } else {
            self.hpf.aim_coeffs(hpf, pace);
            self.low.aim_coeffs(low, pace);
            self.mid.aim_coeffs(mid, pace);
            self.high.aim_coeffs(high, pace);
        }
    }

    #[inline]
    pub fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        if frames == 0 {
            return;
        }
        self.has_processed = true;
        self.bypass.advance_silent(bypassed, frames);
        self.hpf.advance_silent(frames);
        self.low.advance_silent(frames);
        self.mid.advance_silent(frames);
        self.high.advance_silent(frames);
    }

    pub fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        self.has_processed = true;
        let dry = sanitize_frame(input);
        let wet_mix = match self.bypass.step(bypassed) {
            BypassStep::Idle => {
                self.advance_silent_frames(1, true);
                return dry;
            }
            BypassStep::SettledBypass => {
                self.hpf.reset();
                self.low.reset();
                self.mid.reset();
                self.high.reset();
                self.bypass.mark_idle();
                return dry;
            }
            BypassStep::Active(w) => w,
        };

        let dry64 = [f64::from(dry[0]), f64::from(dry[1])];
        let mut s = dry64;
        s = self.hpf.process(s);
        s = self.low.process(s);
        s = self.mid.process(s);
        s = self.high.process(s);

        let out = mix_stereo(dry64, s, wet_mix);
        [out[0] as f32, out[1] as f32]
    }
}

impl crate::effect::StereoEffect for Eq {
    #[inline]
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2] {
        Eq::process(self, input, bypassed)
    }

    #[inline]
    fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        self.has_processed = true;
        self.bypass.check_idle_bypass(bypassed)
    }

    #[inline]
    fn reset(&mut self) {
        Eq::reset(self);
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        self.bypass.is_settled_for(bypassed)
            && (bypassed
                || (self.hpf.quiet() && self.low.quiet() && self.mid.quiet() && self.high.quiet()))
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        Eq::advance_silent_frames(self, frames, bypassed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_eqs_coefficients_glide_in_the_one_glide_time() {
        // After silence, a single frame of level: with nothing held from before, the
        // first frame through each stage is the frame times where that stage's leading
        // coefficient has got to, so what is heard is where the coefficients are.
        let heard = |first: EqPatch, then: EqPatch| {
            let mut eq = Eq::new(48_000.0);
            eq.set_parameters(first);
            for _ in 0..4_800 {
                eq.process([0.0; 2], false);
            }
            eq.set_parameters(then);
            // One time constant of four milliseconds at 48 kHz, the last frame heard.
            for _ in 1..192 {
                eq.process([0.0; 2], false);
            }
            f64::from(eq.process([1.0; 2], false)[0])
        };
        let flat = EqPatch::default();
        let bright = EqPatch {
            high_db: 12.0,
            ..flat
        };
        let (start, end) = (heard(flat, flat), heard(bright, bright));
        assert!((start - end).abs() > 0.5);
        let left = (heard(flat, bright) - end) / (start - end);
        assert!((left - (-1.0_f64).exp()).abs() < 1e-3, "{left}");
    }

    #[test]
    fn a_q_under_its_bottom_with_no_end_or_no_number_is_its_bottom() {
        for q in [
            0.05,
            0.01,
            0.0,
            -2.0,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NAN,
        ] {
            assert_eq!(
                BiquadCoeffs::highpass(48_000.0, 1_000.0, q),
                BiquadCoeffs::highpass(48_000.0, 1_000.0, 0.1),
                "{q}"
            );
            assert_eq!(
                BiquadCoeffs::peaking(48_000.0, 1_000.0, q, 6.0),
                BiquadCoeffs::peaking(48_000.0, 1_000.0, 0.1, 6.0),
                "{q}"
            );
        }
        // Above it, a Q is itself.
        assert_ne!(
            BiquadCoeffs::highpass(48_000.0, 1_000.0, 0.2),
            BiquadCoeffs::highpass(48_000.0, 1_000.0, 0.1)
        );
        assert_ne!(
            BiquadCoeffs::peaking(48_000.0, 1_000.0, 0.2, 6.0),
            BiquadCoeffs::peaking(48_000.0, 1_000.0, 0.1, 6.0)
        );
    }

    fn measure_eq_db(patch: EqPatch, freq: f64, sr: f64) -> f64 {
        let mut eq = Eq::new(sr);
        eq.set_parameters(patch);
        eq.reset();
        let warmup = (sr * 0.15) as usize;
        let measure = (sr * 0.10) as usize;
        let mut out_sq = 0.0_f64;
        let mut in_sq = 0.0_f64;
        for i in 0..(warmup + measure) {
            let x = (TAU * freq * i as f64 / sr).sin() as f32 * 0.5;
            let y = eq.process([x, x], false);
            if i >= warmup {
                in_sq += f64::from(x) * f64::from(x);
                out_sq += f64::from(y[0]) * f64::from(y[0]);
            }
        }
        lin_to_db((out_sq / in_sq.max(1e-18)).sqrt())
    }

    #[test]
    fn a_high_pass_set_to_the_bottom_of_its_range_is_out_of_the_path() {
        let at = |hpf_hz: f32| {
            let patch = EqPatch {
                hpf_hz,
                ..EqPatch::default()
            };
            eq_stage_coeffs(&patch, 48_000.0)[0]
        };
        // Off at the bottom of its range, and below it, which is held to the bottom.
        let bottom = *bounds::HPF_HZ.start();
        for hpf_hz in [bottom, bottom - 1.0, f32::NEG_INFINITY] {
            assert_eq!(at(hpf_hz), BiquadCoeffs::bypass(), "{hpf_hz}");
        }
        // The least step above it there is a high-pass, which takes off what is below it.
        let on = at(bottom.next_up());
        assert_ne!(on, BiquadCoeffs::bypass());
        assert!(on.magnitude(5.0, 48_000.0) < 0.1);
        assert!((on.magnitude(1_000.0, 48_000.0) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn eq_analytical_response_matches_dsp_across_sample_rates() {
        let patch = EqPatch {
            hpf_hz: 120.0,
            low_db: 4.5,
            mid_db: -6.0,
            mid_hz: 1450.0,
            mid_q: 2.2,
            high_db: 5.0,
        };
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for freq in [60.0, 120.0, 350.0, 1450.0, 4000.0, 10_000.0] {
                let predicted = eq_response_db(&patch, freq, sr);
                let measured = measure_eq_db(patch, freq, sr);
                assert!(
                    (predicted - measured).abs() < 0.35,
                    "sr={sr} freq={freq}: predicted={predicted:.2} dB vs measured={measured:.2} dB"
                );
            }
        }
    }

    #[test]
    fn tpt_one_pole_hpf_has_flat_unity_nyquist_passband_across_sample_rates() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let fc = 6_000.0;
            // Analytical check at fc (-3.01 dB) and near Nyquist (0.0 dB).
            let at_fc = TptOnePoleHpf::magnitude_db(fc, fc, sr);
            assert!(
                (at_fc + 3.0103).abs() < 0.02,
                "sr={sr}: HPF at fc = {at_fc} dB"
            );
            let near_nyquist = TptOnePoleHpf::magnitude_db(fc, sr * 0.48, sr);
            assert!(
                near_nyquist.abs() < 0.05,
                "sr={sr}: HPF near Nyquist = {near_nyquist} dB (expected ~0 dB)"
            );

            // Sine-sweep DSP verification at fc and 0.44 * sr.
            for (freq, tol) in [(fc, 0.25), (sr * 0.44, 0.25)] {
                let mut hpf = TptOnePoleHpf::new(sr, fc);
                let warmup = (sr * 0.05) as usize;
                let measure = (sr * 0.05) as usize;
                let mut in_sq = 0.0;
                let mut out_sq = 0.0;
                for i in 0..(warmup + measure) {
                    let x = (TAU * freq * i as f64 / sr).sin();
                    let y = hpf.process_mono(x);
                    if i >= warmup {
                        in_sq += x * x;
                        out_sq += y * y;
                    }
                }
                let measured_db = lin_to_db((out_sq / in_sq).sqrt());
                let predicted_db = TptOnePoleHpf::magnitude_db(fc, freq, sr);
                assert!(
                    (measured_db - predicted_db).abs() < tol,
                    "sr={sr} freq={freq}: measured={measured_db:.2} vs predicted={predicted_db:.2}"
                );
            }
        }
    }

    #[test]
    fn eq_sweeps_and_bypass_remain_finite_and_reset_cleanly() {
        let sr = 48_000.0;
        let mut eq = Eq::new(sr);
        // Flat EQ is bit-transparent.
        assert_eq!(eq.process([0.5, -0.25], false), [0.5, -0.25]);

        // Rapid automated mid_hz / mid_q / hpf_hz sweep stays strictly bounded.
        for i in 0..4800 {
            if i % 32 == 0 {
                let t = i as f32 / 4800.0;
                eq.set_parameters(EqPatch {
                    hpf_hz: 20.0 + t * 500.0,
                    low_db: -6.0 + t * 12.0,
                    mid_db: 9.0,
                    mid_hz: 200.0 + t * 4000.0,
                    mid_q: 0.5 + t * 6.0,
                    high_db: 6.0 - t * 12.0,
                });
            }
            let x = (TAU * 440.0 * i as f64 / sr).sin() as f32 * 0.3;
            let y = eq.process([x, -x], false);
            assert!(y[0].is_finite() && y[0].abs() < 4.0);
        }

        // Bypass settles cleanly and resets stale IIR state.
        assert!(!eq.is_idle());
        for _ in 0..1000 {
            let y = eq.process([0.0, 0.0], true);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
        assert!(eq.is_idle());
        assert_eq!(eq.process([0.4, -0.4], true), [0.4, -0.4]);
        assert!(eq.is_idle());

        // NaN parameters sanitize cleanly: HPF stays bypassed and response remains flat/finite.
        let nan_patch = EqPatch {
            hpf_hz: f32::NAN,
            low_db: f32::NAN,
            mid_db: f32::NAN,
            mid_hz: f32::NAN,
            mid_q: f32::NAN,
            high_db: f32::NAN,
        };
        let stages = eq_stage_coeffs(&nan_patch, sr);
        assert!(stages.iter().all(|c| !c.active));
        eq.set_parameters(nan_patch);
        let y = eq.process([0.5, -0.25], false);
        assert!(y[0].is_finite() && y[1].is_finite());
    }

    #[test]
    fn dc_blocker_set_sample_rate_updates_pole_without_clearing_state() {
        let mut dc = DcBlocker::new(48_000.0);
        let r48 = dc.r;
        let _ = dc.process_stereo([0.5, -0.25]);
        assert!(!dc.quiet());
        dc.set_sample_rate(96_000.0);
        assert!(
            dc.r > r48 && dc.r < 1.0,
            "96 kHz DC blocker pole must move closer to unity"
        );
        assert!(
            !dc.quiet(),
            "set_sample_rate must preserve live filter state"
        );
        let y = dc.process_stereo([0.5, -0.25]);
        assert!(y[0].is_finite() && y[1].is_finite());
    }

    #[test]
    fn rbj_gain_clamp_and_stereo_biquad_nan_recovery_prevent_poisoning() {
        let sr = 48_000.0;
        for huge in [10_000.0, -10_000.0, 1e12, -1e12, f64::NAN, f64::INFINITY] {
            let ls = BiquadCoeffs::low_shelf(sr, 120.0, huge);
            let pk = BiquadCoeffs::peaking(sr, 1_000.0, 1.5, huge);
            let hs = BiquadCoeffs::high_shelf(sr, 6_000.0, huge);
            assert!(ls.is_finite(), "low_shelf non-finite for {huge}");
            assert!(pk.is_finite(), "peaking non-finite for {huge}");
            assert!(hs.is_finite(), "high_shelf non-finite for {huge}");
        }

        // sanitize_eq_patch clamps huge finite gains to EffectParam range.
        let extreme = EqPatch {
            hpf_hz: 5_000.0,
            low_db: 1e20,
            mid_db: -1e20,
            mid_hz: 99_999.0,
            mid_q: 99.0,
            high_db: 1e20,
        };
        for c in eq_stage_coeffs(&extreme, sr) {
            assert!(c.is_finite());
        }

        // Non-finite set_coeffs / snap_coeffs reject poisoned coefficients cleanly.
        let poison = BiquadCoeffs {
            b0: f64::NAN,
            b1: f64::INFINITY,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            active: true,
        };
        let mut biq = StereoBiquad::new(sr);
        biq.snap_coeffs(poison);
        assert_eq!(biq.current, BiquadCoeffs::bypass());
        biq.set_coeffs(poison);
        assert_eq!(biq.target, BiquadCoeffs::bypass());

        // Even if internal current coeffs were corrupted to NaN, process() and advance_silent()
        // snap cleanly to valid target coefficients instead of latching NaN permanently.
        let valid = BiquadCoeffs::peaking(sr, 1_000.0, 1.0, 6.0);
        biq.current = poison;
        biq.set_coeffs(valid);
        let y = biq.process([0.25, -0.25]);
        assert!(y[0].is_finite() && y[1].is_finite());
        assert_eq!(biq.current, valid);

        biq.current = poison;
        biq.set_coeffs(valid);
        biq.advance_silent(4);
        assert_eq!(biq.current, valid);

        // TptOnePoleHpf::quiet reflects settled vs excited state cleanly.
        let mut hpf = TptOnePoleHpf::new(sr, 120.0);
        assert!(hpf.quiet());
        let _ = hpf.process_stereo([0.5, -0.5]);
        assert!(!hpf.quiet());
        hpf.reset();
        assert!(hpf.quiet());
    }

    #[test]
    fn a_response_asked_for_past_what_the_rate_carries_is_the_one_at_its_top() {
        let bell = BiquadCoeffs::peaking(48_000.0, 3_000.0, 1.0, 9.0);
        let top = bell.magnitude(24_000.0, 48_000.0);
        assert_eq!(bell.magnitude(f64::INFINITY, 48_000.0), top);
        assert_eq!(bell.magnitude(1e12, 48_000.0), top);
        let bottom = bell.magnitude(0.0, 48_000.0);
        assert_eq!(bell.magnitude(f64::NEG_INFINITY, 48_000.0), bottom);
        assert_eq!(bell.magnitude(f64::NAN, 48_000.0), bottom);
        // A high shelf is not what it is at the bottom when asked for at the top.
        let shelf = BiquadCoeffs::high_shelf(48_000.0, 3_000.0, 9.0);
        assert!(shelf.magnitude(f64::INFINITY, 48_000.0) > 2.0);
        assert!((shelf.magnitude(f64::NEG_INFINITY, 48_000.0) - 1.0).abs() < 1e-6);
    }
}
