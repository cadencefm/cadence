//! Pure `1×`-sample-rate cubic algebraic and Hardy-space VCO oscillators,
//! automatic `C^∞` pitch-aware Nyquist reach guarding, unified M/S quadrature
//! stereo encoding, dedicated LFO shape evaluation, constant-power unison
//! helpers, and `1×` through-zero linear FM.
//!
//! All oscillator waveforms compose stateless closed-form unit-circle exciters
//! from [`crate::dsp::cubic::exciter`] with zero oversampling, zero wavetables,
//! and zero heap allocations.

use crate::dsp::cubic::exciter::{
    bare_cubic_exciter, dipole_analytic, hardy_saw_exciter, mobius_exciter_coeffs, mobius_pwm,
    pitch_guard_rho, poisson_analytic, szego_analytic, CubicWaveform, HardyCoeffs, MobiusCoeffs,
};
use crate::dsp::gain::pan_mono_equal_power_f64;
use crate::dsp::math::{
    sanitize_sample_f64, sanitize_sample_rate, semitones_to_ratio_f64, NYQUIST_SAFE_RATIO,
};
use crate::rack::{LfoShape, Waveform};
use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2, TAU};

/// Maximum unison voices supported per oscillator in `VcoModule`.
pub const MAX_UNISON: usize = 7;

/// Maximum spectral reach radius supported by `VcoModule`.
pub const VCO_MAX_REACH: f64 = 0.995;

/// Upper bound of the cubic curvature parameter `k = cubic_curvature(shape)`
/// for `MobiusJet`, `MobiusPwm`, and `BareCubic`.
pub const CUBIC_MAX_CURVATURE: f64 = 12.0;

/// Perceptually uniform quintic curvature taper `k(shape) = 12 * shape^5` in `[0, 12]`.
///
/// Maps `shape = 0.0` to the pure rational Blaschke limit (`k = 0.0`), centers the classic
/// analog sawtooth (`k = 0.375`, `rms ≈ 0.58`, `H2 ≈ -4.8 dB`) at `shape = 0.5`, and morphs
/// smoothly into a rounded odd-harmonic square (`k = 12.0`) at `shape = 1.0`.
#[inline]
pub fn cubic_curvature(shape: f64) -> f64 {
    let s = sanitize_sample_f64(shape).clamp(0.0, 1.0);
    let s2 = s * s;
    CUBIC_MAX_CURVATURE * s2 * s2 * s
}

/// Wrap phase into `[0.0, 1.0)`.
#[inline]
pub fn phase_wrap(phase: f64) -> f64 {
    let p = sanitize_sample_f64(phase);
    let wrapped = p.rem_euclid(1.0);
    if wrapped >= 1.0 {
        0.0
    } else {
        wrapped
    }
}

/// Evaluate a deterministic [`LfoShape`] at wrapped phase `phase ∈ [0, 1)` in `f64`.
///
/// `Sine` and `Triangle` share `sin(2πφ)` zero-crossing alignment: `Triangle`
/// starts click-free at `0.0` (`phase = 0.0`), peaks at `+1.0` (`0.25`), crosses
/// `0.0` (`0.5`), and troughs at `-1.0` (`0.75`). `SampleHold` returns `0.0`
/// because stateful random stepping is owned by the voice LFO node.
#[inline]
pub fn lfo_shape_sample_f64(shape: LfoShape, phase: f64) -> f64 {
    let p = phase_wrap(phase);
    match shape {
        LfoShape::Sine => (TAU * p).sin(),
        LfoShape::Triangle => {
            let t = phase_wrap(p + 0.25);
            1.0 - 4.0 * (t - 0.5).abs()
        }
        LfoShape::Saw => 2.0 * p - 1.0,
        LfoShape::Square => {
            if p < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        LfoShape::SampleHold => 0.0,
    }
}

/// Evaluate a deterministic [`LfoShape`] in `f32` for UI LFO waveform plots.
///
/// Re-exported by `crate::rack::lfo_shape_sample`.
#[inline]
pub fn lfo_shape_sample(shape: LfoShape, phase: f32) -> f32 {
    lfo_shape_sample_f64(shape, f64::from(phase)) as f32
}

/// Unified Mid/Side quadrature stereo encoder with constant stereo RMS power across
/// `chirality ∈ [-1.0, 1.0]` and algebraically zero-comb mono collapse
/// (`0.5 * (L + R) == re / sqrt(1 + chi²)`).
///
/// At `chirality == 0.0`, returns `[re, re]` identically without touching `im`.
#[inline]
pub fn ms_quadrature_encode(re: f64, im: f64, chirality: f64) -> [f64; 2] {
    let re = sanitize_sample_f64(re);
    let chi = sanitize_sample_f64(chirality).clamp(-1.0, 1.0);
    if chi == 0.0 {
        return [re, re];
    }
    let im = sanitize_sample_f64(im);
    let inv = 1.0 / (1.0 + chi * chi).sqrt();
    let re_s = re * inv;
    let im_s = (chi * im) * inv;
    [re_s + im_s, re_s - im_s]
}

/// Advance phase in `[0.0, 1.0)` by `dt` without `rem_euclid` on normal steps (`|dt| < 1.0`).
#[inline]
fn phase_advance_fast(phase: f64, dt: f64) -> f64 {
    let next = phase + dt;
    if (0.0..1.0).contains(&next) {
        next
    } else if (1.0..2.0).contains(&next) {
        let w = next - 1.0;
        if w >= 1.0 {
            0.0
        } else {
            w
        }
    } else if (-1.0..0.0).contains(&next) {
        let w = next + 1.0;
        if w >= 1.0 {
            0.0
        } else {
            w
        }
    } else {
        phase_wrap(next)
    }
}

/// Exact algebraic unit-circle power `(c + i * s)^m` for integer `m in 1..=6`
/// using zero trigonometric calls.
#[inline]
fn unit_phasor_pow(c: f64, s: f64, m: u8) -> (f64, f64) {
    match m {
        1 => (c, s),
        2 => (c * c - s * s, 2.0 * s * c),
        3 => {
            let c2 = c * c - s * s;
            let s2 = 2.0 * s * c;
            (c2 * c - s2 * s, s2 * c + c2 * s)
        }
        4 => {
            let c2 = c * c - s * s;
            let s2 = 2.0 * s * c;
            (c2 * c2 - s2 * s2, 2.0 * s2 * c2)
        }
        5 => {
            let c2 = c * c - s * s;
            let s2 = 2.0 * s * c;
            let c4 = c2 * c2 - s2 * s2;
            let s4 = 2.0 * s2 * c2;
            (c4 * c - s4 * s, s4 * c + c4 * s)
        }
        _ => {
            let c2 = c * c - s * s;
            let s2 = 2.0 * s * c;
            let c3 = c2 * c - s2 * s;
            let s3 = s2 * c + c2 * s;
            (c3 * c3 - s3 * s3, 2.0 * s3 * c3)
        }
    }
}

/// Precomputed Mid/Side quadrature chirality scale factors shared by real and analytic exciters.
#[derive(Clone, Copy, Debug)]
struct QuadScales {
    chi_zero: bool,
    re_scale: f64,
    im_scale: f64,
    re_scale_analytic: f64,
    im_scale_analytic: f64,
}

impl QuadScales {
    #[inline]
    fn new(chirality: f64) -> Self {
        let chi = sanitize_sample_f64(chirality).clamp(-1.0, 1.0);
        if chi == 0.0 {
            Self {
                chi_zero: true,
                re_scale: 1.0,
                im_scale: 0.0,
                re_scale_analytic: SQRT_2,
                im_scale_analytic: 0.0,
            }
        } else {
            let inv = 1.0 / (1.0 + chi * chi).sqrt();
            let inv_a = SQRT_2 * inv;
            Self {
                chi_zero: false,
                re_scale: inv,
                im_scale: chi * inv,
                re_scale_analytic: inv_a,
                im_scale_analytic: chi * inv_a,
            }
        }
    }

    #[inline]
    fn encode_real(self, re: f64, im: f64) -> [f64; 2] {
        let re = sanitize_sample_f64(re);
        if self.chi_zero {
            return [re, re];
        }
        let im = sanitize_sample_f64(im);
        let re_s = re * self.re_scale;
        let im_s = im * self.im_scale;
        [re_s + im_s, re_s - im_s]
    }

    #[inline]
    fn encode_analytic(self, re: f64, im: f64) -> [f64; 2] {
        let re = sanitize_sample_f64(re);
        if self.chi_zero {
            let mono = re * SQRT_2;
            return [mono, mono];
        }
        let im = sanitize_sample_f64(im);
        let re_s = re * self.re_scale_analytic;
        let im_s = im * self.im_scale_analytic;
        [re_s + im_s, re_s - im_s]
    }
}

/// Precomputed stack-only coefficients for a single waveform evaluation or unison voice.
#[derive(Clone, Copy, Debug)]
enum PreparedOsc {
    MobiusJet(MobiusCoeffs),
    MobiusPwm {
        coeffs: MobiusCoeffs,
        width_c: f64,
        width_s: f64,
    },
    BareCubic(MobiusCoeffs),
    HardySaw(MobiusCoeffs),
    Sine,
    Szego(HardyCoeffs),
    Dipole(HardyCoeffs),
    Poisson {
        coeffs: HardyCoeffs,
        m0: u8,
        w0: f64,
        w1: f64,
    },
}

/// Pulse-width specification for [`PreparedOsc::new`], allowing VCO banks
/// to hoist `(cos(2π·pw), sin(2π·pw))` once outside the unison voice loop.
#[derive(Clone, Copy)]
enum WidthSpec {
    Pw(f64),
    CosSin(f64, f64),
}

impl PreparedOsc {
    #[inline]
    fn new(
        waveform: Waveform,
        reach: f64,
        shape: f64,
        width: WidthSpec,
        freq_hz: f64,
        sample_rate: f64,
        pitch_guard: bool,
    ) -> Self {
        let reach = sanitize_sample_f64(reach).clamp(0.0, VCO_MAX_REACH);
        let shape = sanitize_sample_f64(shape).clamp(0.0, 1.0);
        let sr = sanitize_sample_rate(sample_rate);
        let freq = sanitize_sample_f64(freq_hz).abs();
        let guard = pitch_guard && freq > 0.0;
        let rho = if guard {
            pitch_guard_rho(reach, freq, sr)
        } else {
            reach
        };

        match waveform {
            Waveform::MobiusJet => {
                Self::MobiusJet(MobiusCoeffs::new_mobius(rho, cubic_curvature(shape)))
            }
            Waveform::MobiusPwm => {
                let (width_c, width_s) = match width {
                    WidthSpec::CosSin(wc, ws) => (wc, ws),
                    WidthSpec::Pw(pulse_width) => {
                        let pw = sanitize_sample_f64(pulse_width).clamp(0.02, 0.98);
                        let (ws, wc) = (TAU * pw).sin_cos();
                        (wc, ws)
                    }
                };
                Self::MobiusPwm {
                    coeffs: MobiusCoeffs::new_mobius(rho, cubic_curvature(shape)),
                    width_c,
                    width_s,
                }
            }
            Waveform::BareCubic => {
                Self::BareCubic(MobiusCoeffs::new_bare(rho, cubic_curvature(shape)))
            }
            Waveform::HardySaw => Self::HardySaw(MobiusCoeffs::new_hardy_saw(rho)),
            Waveform::Sine => Self::Sine,
            Waveform::Szego => Self::Szego(HardyCoeffs::new(
                CubicWaveform::Szego,
                rho,
                shape,
                freq,
                sr,
                guard,
            )),
            Waveform::Dipole => Self::Dipole(HardyCoeffs::new(
                CubicWaveform::Dipole,
                rho,
                shape,
                freq,
                sr,
                guard,
            )),
            Waveform::Poisson => {
                // Continuous harmonic ratio `m = 1 + 5 * shape`, capped continuously below
                // Nyquist when guarded so blended integer harmonics `(m0, m0 + 1)` never fold.
                let m_raw = 1.0 + 5.0 * shape;
                let m_eff = if guard {
                    let m_max = (sr * NYQUIST_SAFE_RATIO / freq - 1.0).max(1.0);
                    m_raw.min(m_max)
                } else {
                    m_raw
                };
                let geom_eff = ((m_eff - 1.0) / 5.0).clamp(0.0, 1.0);
                let coeffs =
                    HardyCoeffs::new(CubicWaveform::Poisson, rho, geom_eff, freq, sr, guard);
                let m0_f = m_eff.floor();
                let frac = (m_eff - m0_f).clamp(0.0, 1.0);
                let m0 = (m0_f as u8).clamp(1, 6);
                let (w0, w1) = if frac == 0.0 {
                    (1.0, 0.0)
                } else {
                    // Exact L² normalization of the periodic adjacent-harmonic blend
                    // `(1 - frac) e^{i m0 θ} + frac e^{i (m0 + 1) θ}` under the Poisson kernel:
                    //   E[P_r² · |w0 + w1 e^{iθ}|²] / E[P_r²] = 1 - 2 f (1 - f) (1 - r)² / (1 + r²).
                    let r = coeffs.r;
                    let omr = 1.0 - r;
                    let blend_power = 1.0 - 2.0 * frac * (1.0 - frac) * (omr * omr) / (1.0 + r * r);
                    let inv = 1.0 / blend_power.max(1e-12).sqrt();
                    ((1.0 - frac) * inv, frac * inv)
                };
                Self::Poisson { coeffs, m0, w0, w1 }
            }
        }
    }

    #[inline]
    fn eval_poisson_analytic_cs(
        coeffs: &HardyCoeffs,
        m0: u8,
        w0: f64,
        w1: f64,
        c: f64,
        s: f64,
    ) -> (f64, f64) {
        // Rotating the formant carrier by +π/4 aligns `cos²(mθ + π/4)` and `sin²(mθ + π/4)`
        // symmetrically across the even Poisson spike so `E[re²] == E[im²] == 0.5` identically.
        let (cm, sm) = unit_phasor_pow(c, s, m0);
        let c0 = (cm - sm) * FRAC_1_SQRT_2;
        let s0 = (cm + sm) * FRAC_1_SQRT_2;
        let (fc, fs) = if w1 == 0.0 {
            (c0, s0)
        } else {
            let c1 = c0 * c - s0 * s;
            let s1 = s0 * c + c0 * s;
            (w0 * c0 + w1 * c1, w0 * s0 + w1 * s1)
        };
        poisson_analytic(c, fc, fs, coeffs.r, coeffs.poisson_norm)
    }

    /// Evaluate the real component `re` on wrapped `phase ∈ [0, 1)`.
    #[inline]
    fn eval_re(&self, phase: f64) -> f64 {
        let theta = TAU * phase_wrap(phase);
        let (s, c) = theta.sin_cos();
        match *self {
            Self::MobiusJet(ref coeffs) => mobius_exciter_coeffs(c, s, coeffs),
            Self::MobiusPwm {
                ref coeffs,
                width_c,
                width_s,
            } => mobius_pwm(c, s, width_c, width_s, coeffs),
            Self::BareCubic(ref coeffs) => {
                bare_cubic_exciter(c, s, coeffs.r, coeffs.k, coeffs.bare_gain)
            }
            Self::HardySaw(ref coeffs) => hardy_saw_exciter(c, s, coeffs.rho, coeffs.hardy_gain),
            Self::Sine => s,
            Self::Szego(ref coeffs) => szego_analytic(c, s, coeffs.r, coeffs.szego_norm).0,
            Self::Dipole(ref coeffs) => dipole_analytic(c, s, coeffs).0,
            Self::Poisson {
                ref coeffs,
                m0,
                w0,
                w1,
            } => Self::eval_poisson_analytic_cs(coeffs, m0, w0, w1, c, s).0,
        }
    }

    /// Evaluate M/S quadrature stereo `[L, R]` directly from unit-circle phasor `(c, s)`
    /// and precomputed [`QuadScales`] with zero trigonometric calls across all 8 waveforms.
    #[inline]
    fn eval_stereo_cs(&self, c: f64, s: f64, scales: QuadScales) -> [f64; 2] {
        match *self {
            Self::MobiusJet(ref coeffs) => {
                let re = mobius_exciter_coeffs(c, s, coeffs);
                if scales.chi_zero {
                    let re = sanitize_sample_f64(re);
                    [re, re]
                } else {
                    let im = mobius_exciter_coeffs(-s, c, coeffs);
                    scales.encode_real(re, im)
                }
            }
            Self::MobiusPwm {
                ref coeffs,
                width_c,
                width_s,
            } => {
                let re = mobius_pwm(c, s, width_c, width_s, coeffs);
                if scales.chi_zero {
                    let re = sanitize_sample_f64(re);
                    [re, re]
                } else {
                    let im = mobius_pwm(-s, c, width_c, width_s, coeffs);
                    scales.encode_real(re, im)
                }
            }
            Self::BareCubic(ref coeffs) => {
                let re = bare_cubic_exciter(c, s, coeffs.r, coeffs.k, coeffs.bare_gain);
                if scales.chi_zero {
                    let re = sanitize_sample_f64(re);
                    [re, re]
                } else {
                    let im = bare_cubic_exciter(-s, c, coeffs.r, coeffs.k, coeffs.bare_gain);
                    scales.encode_real(re, im)
                }
            }
            Self::HardySaw(ref coeffs) => {
                let re = hardy_saw_exciter(c, s, coeffs.rho, coeffs.hardy_gain);
                if scales.chi_zero {
                    let re = sanitize_sample_f64(re);
                    [re, re]
                } else {
                    let im = hardy_saw_exciter(-s, c, coeffs.rho, coeffs.hardy_gain);
                    scales.encode_real(re, im)
                }
            }
            Self::Sine => scales.encode_real(s, c),
            Self::Szego(ref coeffs) => {
                let (re, im) = szego_analytic(c, s, coeffs.r, coeffs.szego_norm);
                scales.encode_analytic(re, im)
            }
            Self::Dipole(ref coeffs) => {
                let (re, im) = dipole_analytic(c, s, coeffs);
                scales.encode_analytic(re, im)
            }
            Self::Poisson {
                ref coeffs,
                m0,
                w0,
                w1,
            } => {
                let (re, im) = Self::eval_poisson_analytic_cs(coeffs, m0, w0, w1, c, s);
                scales.encode_analytic(re, im)
            }
        }
    }

    /// Evaluate M/S quadrature stereo `[L, R]` on wrapped `phase ∈ [0, 1)`.
    #[inline]
    fn eval_stereo(&self, phase: f64, chirality: f64) -> [f64; 2] {
        let theta = TAU * phase_wrap(phase);
        let (s, c) = theta.sin_cos();
        self.eval_stereo_cs(c, s, QuadScales::new(chirality))
    }
}

/// Pure `1×`-sample-rate stereo cubic/Hardy oscillator with automatic `C^∞`
/// pitch-aware Nyquist reach guarding and unified M/S quadrature `chirality ∈ [-1, 1]`.
///
/// When `freq_hz == 0.0`, the reach guard falls back cleanly to unguarded `reach`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn cubic_oscillator_stereo(
    waveform: Waveform,
    phase: f64,
    freq_hz: f64,
    sample_rate: f64,
    reach: f64,
    shape: f64,
    pulse_width: f64,
    chirality: f64,
) -> [f64; 2] {
    let prep = PreparedOsc::new(
        waveform,
        reach,
        shape,
        WidthSpec::Pw(pulse_width),
        freq_hz,
        sample_rate,
        true,
    );
    prep.eval_stereo(phase, chirality)
}

/// Pitch-guarded mono Mid sample of a pure `1×` cubic/Hardy oscillator (`chirality = 0.0`).
#[inline]
pub fn oscillator_sample(
    waveform: Waveform,
    phase: f64,
    freq_hz: f64,
    sample_rate: f64,
    reach: f64,
    shape: f64,
    pulse_width: f64,
) -> f64 {
    cubic_oscillator_stereo(
        waveform,
        phase,
        freq_hz,
        sample_rate,
        reach,
        shape,
        pulse_width,
        0.0,
    )[0]
}

/// Exact un-guarded single-cycle real curve `re` in `f64` — single point of truth
/// shared by UI waveform plots ([`ideal_waveform`]).
#[inline]
pub fn ideal_waveform_f64(
    waveform: Waveform,
    phase: f64,
    reach: f64,
    shape: f64,
    pulse_width: f64,
) -> f64 {
    let prep = PreparedOsc::new(
        waveform,
        reach,
        shape,
        WidthSpec::Pw(pulse_width),
        0.0,
        48_000.0,
        false,
    );
    prep.eval_re(phase)
}

/// Exact un-guarded single-cycle real curve `re` in `f32` for UI waveform plots.
///
/// Re-exported by `crate::rack::ideal_waveform`.
#[inline]
pub fn ideal_waveform(
    waveform: Waveform,
    phase: f32,
    reach: f32,
    shape: f32,
    pulse_width: f32,
) -> f32 {
    ideal_waveform_f64(
        waveform,
        f64::from(phase),
        f64::from(reach),
        f64::from(shape),
        f64::from(pulse_width),
    ) as f32
}

/// Convert a detune offset in cents to a frequency multiplier (`2^(cents / 1200)`).
#[inline]
pub fn unison_detune_ratio(cents: f64) -> f64 {
    semitones_to_ratio_f64(sanitize_sample_f64(cents) / 100.0)
}

/// Loudness compensation for `count` uncorrelated detuned unison voices (`1 / sqrt(N)`),
/// preserving perceived RMS loudness across 1..=7 unison voices.
#[inline]
pub fn unison_gain_comp(count: usize) -> f64 {
    1.0 / (count.max(1) as f64).sqrt()
}

/// Per-voice detune ratio and pan data returned by [`unison_offsets`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnisonVoiceOffset {
    /// Frequency ratio (`2^(cents / 1200)`).
    pub detune_ratio: f64,
    /// Normalized stereo pan position in `[-1.0, 1.0]`.
    pub pan_pos: f32,
    /// Unity-centered equal-power stereo gains (`center == [1.0, 1.0]`, `L² + R² == 2.0`).
    pub pan: [f64; 2],
}

impl Default for UnisonVoiceOffset {
    fn default() -> Self {
        Self {
            detune_ratio: 1.0,
            pan_pos: 0.0,
            pan: [1.0, 1.0],
        }
    }
}

/// Compute symmetric detune ratios and unity-centered equal-power stereo pan weights
/// (`center == [1.0, 1.0]`, `L² + R² == 2.0`) for `count` unison voices (`1..=MAX_UNISON`).
/// Zero heap allocation.
pub fn unison_offsets(
    count: usize,
    detune_cents: f32,
    width: f32,
) -> [UnisonVoiceOffset; MAX_UNISON] {
    let n = count.clamp(1, MAX_UNISON);
    let detune = f64::from(if detune_cents.is_finite() {
        detune_cents
    } else {
        0.0
    });
    let w = if width.is_finite() {
        width.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = [UnisonVoiceOffset::default(); MAX_UNISON];
    for (i, slot) in out.iter_mut().take(n).enumerate() {
        let norm = if n == 1 {
            0.0
        } else {
            2.0 * i as f64 / (n - 1) as f64 - 1.0
        };
        let raw_pan = (norm as f32 * w).clamp(-1.0, 1.0);
        let pan_pos = if raw_pan == 0.0 { 0.0 } else { raw_pan };
        let pan = if pan_pos == 0.0 {
            [1.0, 1.0]
        } else {
            let [pl, pr] = pan_mono_equal_power_f64(f64::from(pan_pos));
            [pl * SQRT_2, pr * SQRT_2]
        };
        *slot = UnisonVoiceOffset {
            detune_ratio: unison_detune_ratio(norm * detune),
            pan_pos,
            pan,
        };
    }
    out
}

/// Map normalized `fm_amount ∈ [0.0, 1.0]` to linear FM modulation depth.
#[inline]
pub fn fm_depth_from_amount(fm_amount: f32) -> f64 {
    let f = f64::from(if fm_amount.is_finite() {
        fm_amount.clamp(0.0, 1.0)
    } else {
        0.0
    });
    f * f * 2.5
}

/// Parameters for one pure `1×`-sample-rate stereo frame of a cubic/Hardy VCO bank
/// (`1..=MAX_UNISON`) with automatic pitch-aware Nyquist reach guarding, M/S quadrature
/// chirality, and `1×` through-zero linear FM.
#[derive(Clone, Copy, Debug)]
pub struct VcoStepParams {
    pub waveform: Waveform,
    pub base_freq_hz: f64,
    pub sample_rate: f64,
    pub reach: f64,
    pub shape: f64,
    pub chirality: f64,
    pub pw: f64,
    /// `1×` through-zero linear FM instantaneous phase increment in cycles/sample.
    pub fm_cycles: f64,
    pub level: f64,
    pub voices: usize,
}

/// Evaluate one pure `1×`-rate stereo frame of a `1..=MAX_UNISON` cubic/Hardy VCO bank.
///
/// Supports signed instantaneous phase increments (`dt ∈ [-NYQUIST_SAFE_RATIO, NYQUIST_SAFE_RATIO]`)
/// for clean `1×` through-zero linear FM, automatically guards harmonic reach against
/// `|inst_hz|` per voice, and preserves exact M/S quadrature `[L, R]` when `pan == [1.0, 1.0]`.
#[inline]
pub fn step_vco_bank(
    params: VcoStepParams,
    phases: &mut [f64; MAX_UNISON],
    ratios: &[f64; MAX_UNISON],
    pan: &[[f64; 2]; MAX_UNISON],
) -> [f64; 2] {
    let voices = params.voices.clamp(1, MAX_UNISON);
    let sr = sanitize_sample_rate(params.sample_rate);
    let base_hz = sanitize_sample_f64(params.base_freq_hz).max(0.0);
    let fm_hz = sanitize_sample_f64(params.fm_cycles) * sr;
    let level = sanitize_sample_f64(params.level);
    let width = if matches!(params.waveform, Waveform::MobiusPwm) {
        let pw = sanitize_sample_f64(params.pw).clamp(0.02, 0.98);
        let (ws, wc) = (TAU * pw).sin_cos();
        WidthSpec::CosSin(wc, ws)
    } else {
        WidthSpec::Pw(params.pw)
    };

    let scales = QuadScales::new(params.chirality);

    if voices == 1 {
        let ratio = sanitize_sample_f64(ratios[0]).max(0.0);
        let inst_hz = base_hz * ratio + fm_hz;
        let dt = (inst_hz / sr).clamp(-NYQUIST_SAFE_RATIO, NYQUIST_SAFE_RATIO);
        let prep = PreparedOsc::new(
            params.waveform,
            params.reach,
            params.shape,
            width,
            inst_hz.abs(),
            sr,
            true,
        );
        let p = phase_wrap(phases[0]);
        let (s, c) = (TAU * p).sin_cos();
        let stereo = prep.eval_stereo_cs(c, s, scales);
        phases[0] = phase_advance_fast(p, dt);
        return [stereo[0] * level * pan[0][0], stereo[1] * level * pan[0][1]];
    }

    let mut acc = [0.0_f64; 2];
    let mut cached_guard_bits = u64::MAX;
    let mut cached_prep = PreparedOsc::Sine;

    for i in 0..voices {
        let ratio = sanitize_sample_f64(ratios[i]).max(0.0);
        let inst_hz = base_hz * ratio + fm_hz;
        let dt = (inst_hz / sr).clamp(-NYQUIST_SAFE_RATIO, NYQUIST_SAFE_RATIO);
        let guard_hz = inst_hz.abs();
        let guard_bits = guard_hz.to_bits();
        if guard_bits != cached_guard_bits {
            cached_guard_bits = guard_bits;
            cached_prep = PreparedOsc::new(
                params.waveform,
                params.reach,
                params.shape,
                width,
                guard_hz,
                sr,
                true,
            );
        }
        let p = phase_wrap(phases[i]);
        let (s, c) = (TAU * p).sin_cos();
        let stereo = cached_prep.eval_stereo_cs(c, s, scales);
        phases[i] = phase_advance_fast(p, dt);
        acc[0] += stereo[0] * level * pan[i][0];
        acc[1] += stereo[1] * level * pan[i][1];
    }
    acc
}

/// Stack-only, zero-allocation cached VCO bank with algebraic unit-circle
/// phasor stepping and cached waveform, pulse-width, and chirality coefficients.
///
/// On zero-FM frames (`fm_cycles == 0.0`), evaluates all 8 waveforms with zero
/// per-sample `sin_cos()`, `sqrt()`, `powf()`, `exp()`, or `rem_euclid()` calls
/// while keeping `phases` synchronized in `[0.0, 1.0)`. On non-zero FM frames,
/// evaluates the exact pitch-guarded per-voice path and marks phasors for clean
/// resynchronization on the next zero-FM frame.
#[derive(Clone, Copy, Debug)]
pub struct VcoBankCache {
    preps: [PreparedOsc; MAX_UNISON],
    prep_valid: bool,
    cached_waveform: Waveform,
    cached_prep_base_bits: u64,
    cached_prep_sr_bits: u64,
    cached_prep_reach_bits: u64,
    cached_prep_shape_bits: u64,
    cached_prep_pw_bits: u64,
    cached_prep_voices: usize,
    cached_prep_ratios_bits: [u64; MAX_UNISON],

    pw_valid: bool,
    cached_pw_bits: u64,
    width_c: f64,
    width_s: f64,

    chi_valid: bool,
    cached_chi_bits: u64,
    quad_scales: QuadScales,

    step_valid: bool,
    cached_step_base_bits: u64,
    cached_step_sr_bits: u64,
    step_voice_valid: [bool; MAX_UNISON],
    cached_step_ratio_bits: [u64; MAX_UNISON],
    step_dt: [f64; MAX_UNISON],
    step_c: [f64; MAX_UNISON],
    step_s: [f64; MAX_UNISON],

    phasor_c: [f64; MAX_UNISON],
    phasor_s: [f64; MAX_UNISON],
    phasor_synced_voices: u8,
    renorm_counter: u8,

    #[cfg(test)]
    prep_recomputes: u64,
    #[cfg(test)]
    step_recomputes: u64,
    #[cfg(test)]
    chi_recomputes: u64,
}

impl Default for VcoBankCache {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl VcoBankCache {
    /// Construct a fresh, zero-allocation VCO bank cache whose phasors will
    /// synchronize from caller `phases` on the first zero-FM frame.
    #[inline]
    pub fn new() -> Self {
        Self {
            preps: [PreparedOsc::Sine; MAX_UNISON],
            prep_valid: false,
            cached_waveform: Waveform::Sine,
            cached_prep_base_bits: 0,
            cached_prep_sr_bits: 0,
            cached_prep_reach_bits: 0,
            cached_prep_shape_bits: 0,
            cached_prep_pw_bits: 0,
            cached_prep_voices: 0,
            cached_prep_ratios_bits: [0; MAX_UNISON],
            pw_valid: false,
            cached_pw_bits: 0,
            width_c: 1.0,
            width_s: 0.0,
            chi_valid: false,
            cached_chi_bits: 0,
            quad_scales: QuadScales::new(0.0),
            step_valid: false,
            cached_step_base_bits: 0,
            cached_step_sr_bits: 0,
            step_voice_valid: [false; MAX_UNISON],
            cached_step_ratio_bits: [0; MAX_UNISON],
            step_dt: [0.0; MAX_UNISON],
            step_c: [1.0; MAX_UNISON],
            step_s: [0.0; MAX_UNISON],
            phasor_c: [1.0; MAX_UNISON],
            phasor_s: [0.0; MAX_UNISON],
            phasor_synced_voices: 0,
            renorm_counter: 0,
            #[cfg(test)]
            prep_recomputes: 0,
            #[cfg(test)]
            step_recomputes: 0,
            #[cfg(test)]
            chi_recomputes: 0,
        }
    }

    /// Invalidate cached unit-circle phasors so they resynchronize cleanly from
    /// caller `phases` on the next zero-FM step (call on trigger or phase reset).
    #[inline]
    pub fn invalidate_phasors(&mut self) {
        self.phasor_synced_voices = 0;
        self.renorm_counter = 0;
    }

    #[inline]
    fn ensure_quad_scales(&mut self, chirality: f64) -> QuadScales {
        let chi_bits = chirality.to_bits();
        if !self.chi_valid || chi_bits != self.cached_chi_bits {
            self.chi_valid = true;
            self.cached_chi_bits = chi_bits;
            self.quad_scales = QuadScales::new(chirality);
            #[cfg(test)]
            {
                self.chi_recomputes += 1;
            }
        }
        self.quad_scales
    }

    #[inline]
    fn resolve_width(&mut self, waveform: Waveform, pw: f64) -> WidthSpec {
        if matches!(waveform, Waveform::MobiusPwm) {
            let pw_bits = pw.to_bits();
            if !self.pw_valid || pw_bits != self.cached_pw_bits {
                self.pw_valid = true;
                self.cached_pw_bits = pw_bits;
                let pw_clamped = sanitize_sample_f64(pw).clamp(0.02, 0.98);
                let (ws, wc) = (TAU * pw_clamped).sin_cos();
                self.width_c = wc;
                self.width_s = ws;
            }
            WidthSpec::CosSin(self.width_c, self.width_s)
        } else {
            WidthSpec::Pw(pw)
        }
    }

    /// Evaluate one pure `1×`-rate stereo frame of a `1..=MAX_UNISON` cubic/Hardy VCO bank,
    /// reusing cached waveform coefficients, chirality scales, and algebraic unit-circle
    /// phasors on zero-FM frames.
    #[inline]
    pub fn step(
        &mut self,
        params: VcoStepParams,
        phases: &mut [f64; MAX_UNISON],
        ratios: &[f64; MAX_UNISON],
        pan: &[[f64; 2]; MAX_UNISON],
    ) -> [f64; 2] {
        let voices = params.voices.clamp(1, MAX_UNISON);
        let level = sanitize_sample_f64(params.level);
        let scales = self.ensure_quad_scales(params.chirality);
        let fm_cycles = sanitize_sample_f64(params.fm_cycles);

        if fm_cycles != 0.0 {
            self.phasor_synced_voices = 0;
            self.renorm_counter = 0;
            let sr = sanitize_sample_rate(params.sample_rate);
            let base_hz = sanitize_sample_f64(params.base_freq_hz).max(0.0);
            let fm_hz = fm_cycles * sr;
            let width = self.resolve_width(params.waveform, params.pw);

            if voices == 1 {
                let ratio = sanitize_sample_f64(ratios[0]).max(0.0);
                let inst_hz = base_hz * ratio + fm_hz;
                let dt = (inst_hz / sr).clamp(-NYQUIST_SAFE_RATIO, NYQUIST_SAFE_RATIO);
                let prep = PreparedOsc::new(
                    params.waveform,
                    params.reach,
                    params.shape,
                    width,
                    inst_hz.abs(),
                    sr,
                    true,
                );
                let p = phase_wrap(phases[0]);
                let (s, c) = (TAU * p).sin_cos();
                let stereo = prep.eval_stereo_cs(c, s, scales);
                phases[0] = phase_advance_fast(p, dt);
                return [stereo[0] * level * pan[0][0], stereo[1] * level * pan[0][1]];
            }

            let mut acc = [0.0_f64; 2];
            let mut cached_guard_bits = u64::MAX;
            let mut cached_prep = PreparedOsc::Sine;
            for i in 0..voices {
                let ratio = sanitize_sample_f64(ratios[i]).max(0.0);
                let inst_hz = base_hz * ratio + fm_hz;
                let dt = (inst_hz / sr).clamp(-NYQUIST_SAFE_RATIO, NYQUIST_SAFE_RATIO);
                let guard_hz = inst_hz.abs();
                let guard_bits = guard_hz.to_bits();
                if guard_bits != cached_guard_bits {
                    cached_guard_bits = guard_bits;
                    cached_prep = PreparedOsc::new(
                        params.waveform,
                        params.reach,
                        params.shape,
                        width,
                        guard_hz,
                        sr,
                        true,
                    );
                }
                let p = phase_wrap(phases[i]);
                let (s, c) = (TAU * p).sin_cos();
                let stereo = cached_prep.eval_stereo_cs(c, s, scales);
                phases[i] = phase_advance_fast(p, dt);
                acc[0] += stereo[0] * level * pan[i][0];
                acc[1] += stereo[1] * level * pan[i][1];
            }
            return acc;
        }

        // Zero-FM fast path: cache PreparedOsc bank, step rotations, and algebraic phasors.
        let base_bits = params.base_freq_hz.to_bits();
        let sr_bits = params.sample_rate.to_bits();
        let reach_bits = params.reach.to_bits();
        let shape_bits = params.shape.to_bits();
        let pw_bits = if matches!(params.waveform, Waveform::MobiusPwm) {
            params.pw.to_bits()
        } else {
            0
        };

        let mut ratios_changed = !self.prep_valid || voices != self.cached_prep_voices;
        if !ratios_changed {
            for (&r, &cached) in ratios
                .iter()
                .zip(self.cached_prep_ratios_bits.iter())
                .take(voices)
            {
                if r.to_bits() != cached {
                    ratios_changed = true;
                    break;
                }
            }
        }
        let prep_dirty = ratios_changed
            || params.waveform != self.cached_waveform
            || base_bits != self.cached_prep_base_bits
            || sr_bits != self.cached_prep_sr_bits
            || reach_bits != self.cached_prep_reach_bits
            || shape_bits != self.cached_prep_shape_bits
            || pw_bits != self.cached_prep_pw_bits;

        if prep_dirty {
            self.prep_valid = true;
            self.cached_waveform = params.waveform;
            self.cached_prep_base_bits = base_bits;
            self.cached_prep_sr_bits = sr_bits;
            self.cached_prep_reach_bits = reach_bits;
            self.cached_prep_shape_bits = shape_bits;
            self.cached_prep_pw_bits = pw_bits;
            self.cached_prep_voices = voices;
            for (dst, &r) in self
                .cached_prep_ratios_bits
                .iter_mut()
                .zip(ratios.iter())
                .take(voices)
            {
                *dst = r.to_bits();
            }

            let sr = sanitize_sample_rate(params.sample_rate);
            let base_hz = sanitize_sample_f64(params.base_freq_hz).max(0.0);
            let width = self.resolve_width(params.waveform, params.pw);
            let mut cached_guard_bits = u64::MAX;
            let mut last_prep = PreparedOsc::Sine;
            for (slot, &raw_ratio) in self.preps.iter_mut().zip(ratios.iter()).take(voices) {
                let ratio = sanitize_sample_f64(raw_ratio).max(0.0);
                let guard_hz = base_hz * ratio;
                let guard_bits = guard_hz.to_bits();
                if guard_bits != cached_guard_bits {
                    cached_guard_bits = guard_bits;
                    last_prep = PreparedOsc::new(
                        params.waveform,
                        params.reach,
                        params.shape,
                        width,
                        guard_hz,
                        sr,
                        true,
                    );
                }
                *slot = last_prep;
            }
            #[cfg(test)]
            {
                self.prep_recomputes += 1;
            }
        }

        let global_step_dirty = !self.step_valid
            || base_bits != self.cached_step_base_bits
            || sr_bits != self.cached_step_sr_bits;
        if global_step_dirty {
            self.step_valid = true;
            self.cached_step_base_bits = base_bits;
            self.cached_step_sr_bits = sr_bits;
            self.step_voice_valid = [false; MAX_UNISON];
        }

        let mut step_sr = 0.0;
        let mut step_base_hz = 0.0;
        let mut step_sanitized = false;
        let mut last_ratio_bits = u64::MAX;
        let mut last_dt = 0.0;
        let mut last_sc = 1.0;
        let mut last_ss = 0.0;
        for (i, &raw_ratio) in ratios.iter().enumerate().take(voices) {
            let raw_r_bits = raw_ratio.to_bits();
            if !self.step_voice_valid[i] || raw_r_bits != self.cached_step_ratio_bits[i] {
                if !step_sanitized {
                    step_sr = sanitize_sample_rate(params.sample_rate);
                    step_base_hz = sanitize_sample_f64(params.base_freq_hz).max(0.0);
                    step_sanitized = true;
                }
                self.step_voice_valid[i] = true;
                self.cached_step_ratio_bits[i] = raw_r_bits;
                let ratio = sanitize_sample_f64(raw_ratio).max(0.0);
                let r_bits = ratio.to_bits();
                if r_bits == last_ratio_bits {
                    self.step_dt[i] = last_dt;
                    self.step_c[i] = last_sc;
                    self.step_s[i] = last_ss;
                } else {
                    let dt = ((step_base_hz * ratio) / step_sr)
                        .clamp(-NYQUIST_SAFE_RATIO, NYQUIST_SAFE_RATIO);
                    let (ss, sc) = (TAU * dt).sin_cos();
                    self.step_dt[i] = dt;
                    self.step_c[i] = sc;
                    self.step_s[i] = ss;
                    last_ratio_bits = r_bits;
                    last_dt = dt;
                    last_sc = sc;
                    last_ss = ss;
                    #[cfg(test)]
                    {
                        self.step_recomputes += 1;
                    }
                }
            }
        }

        let synced = usize::from(self.phasor_synced_voices);
        if voices > synced {
            for (i, phase) in phases.iter_mut().enumerate().take(voices).skip(synced) {
                let p = phase_wrap(*phase);
                *phase = p;
                let (s, c) = (TAU * p).sin_cos();
                self.phasor_c[i] = c;
                self.phasor_s[i] = s;
            }
            self.phasor_synced_voices = voices as u8;
        } else if voices < synced {
            self.phasor_synced_voices = voices as u8;
        }

        self.renorm_counter = self.renorm_counter.wrapping_add(1);
        let do_renorm = self.renorm_counter == 0;

        if voices == 1 {
            let c = self.phasor_c[0];
            let s = self.phasor_s[0];
            let stereo = self.preps[0].eval_stereo_cs(c, s, scales);
            let rc = self.step_c[0];
            let rs = self.step_s[0];
            let mut nc = c * rc - s * rs;
            let mut ns = s * rc + c * rs;
            if do_renorm {
                let inv = 0.5 * (3.0 - (nc * nc + ns * ns));
                nc *= inv;
                ns *= inv;
            }
            self.phasor_c[0] = nc;
            self.phasor_s[0] = ns;
            phases[0] = phase_advance_fast(phases[0], self.step_dt[0]);
            return [stereo[0] * level * pan[0][0], stereo[1] * level * pan[0][1]];
        }

        let mut acc = [0.0_f64; 2];
        for i in 0..voices {
            let c = self.phasor_c[i];
            let s = self.phasor_s[i];
            let stereo = self.preps[i].eval_stereo_cs(c, s, scales);
            let rc = self.step_c[i];
            let rs = self.step_s[i];
            let mut nc = c * rc - s * rs;
            let mut ns = s * rc + c * rs;
            if do_renorm {
                let inv = 0.5 * (3.0 - (nc * nc + ns * ns));
                nc *= inv;
                ns *= inv;
            }
            self.phasor_c[i] = nc;
            self.phasor_s[i] = ns;
            phases[i] = phase_advance_fast(phases[i], self.step_dt[i]);
            acc[0] += stereo[0] * level * pan[i][0];
            acc[1] += stereo[1] * level * pan[i][1];
        }
        acc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single_cycle_dft_mag(buf: &[f64], harmonic: usize) -> f64 {
        let n = buf.len() as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &x) in buf.iter().enumerate() {
            let ang = TAU * (harmonic as f64) * (i as f64) / n;
            re += x * ang.cos();
            im -= x * ang.sin();
        }
        2.0 * re.hypot(im) / n
    }

    fn windowed_dft_mag(buf: &[f64], target_hz: f64, sr: f64) -> f64 {
        let n = buf.len() as f64;
        let (mut re, mut im, mut wsum) = (0.0, 0.0, 0.0);
        for (i, &x) in buf.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
            let ang = TAU * target_hz * i as f64 / sr;
            re += x * w * ang.cos();
            im -= x * w * ang.sin();
            wsum += w;
        }
        2.0 * re.hypot(im) / wsum
    }

    #[test]
    fn all_eight_waveforms_are_finite_zero_dc_and_properly_normalized() {
        let steps = 4096;
        let reach = 0.88;
        let shape = 0.5;
        let pw = 0.35;

        for &wf in Waveform::ALL {
            let mut sum_re = 0.0;
            let mut sum_l = 0.0;
            let mut sum_r = 0.0;
            let mut peak_re = 0.0_f64;
            let mut energy_l = 0.0;
            let mut energy_r = 0.0;

            for i in 0..steps {
                let phase = i as f64 / steps as f64;
                let ideal = ideal_waveform_f64(wf, phase, reach, shape, pw);
                let ideal_f32 =
                    ideal_waveform(wf, phase as f32, reach as f32, shape as f32, pw as f32);
                assert!(ideal.is_finite(), "{wf:?}: non-finite ideal sample");
                assert!(ideal_f32.is_finite(), "{wf:?}: non-finite f32 ideal sample");
                assert!((ideal - f64::from(ideal_f32)).abs() < 1e-5);

                let [l, r] =
                    cubic_oscillator_stereo(wf, phase, 0.0, 48_000.0, reach, shape, pw, 0.0);
                assert!(l.is_finite() && r.is_finite(), "{wf:?}: non-finite stereo");
                assert_eq!(l, r, "{wf:?}: chirality=0 must produce exact L == R");

                sum_re += ideal;
                peak_re = peak_re.max(ideal.abs());
                sum_l += l;
                sum_r += r;
                energy_l += l * l;
                energy_r += r * r;
            }

            let mean_re = (sum_re / steps as f64).abs();
            let mean_l = (sum_l / steps as f64).abs();
            let mean_r = (sum_r / steps as f64).abs();
            let rms_l = (energy_l / steps as f64).sqrt();
            let rms_r = (energy_r / steps as f64).sqrt();

            match wf {
                Waveform::MobiusJet | Waveform::BareCubic | Waveform::HardySaw | Waveform::Sine => {
                    assert!(mean_re < 1e-3, "{wf:?}: DC bias too large: {mean_re}");
                    assert!(
                        (peak_re - 1.0).abs() < 2e-3,
                        "{wf:?}: expected unit peak, got {peak_re}"
                    );
                }
                Waveform::MobiusPwm => {
                    assert!(mean_re < 1e-3, "MobiusPwm: DC bias too large: {mean_re}");
                    assert!(
                        peak_re > 0.5 && peak_re <= 1.0 + 1e-12,
                        "MobiusPwm: expected bounded peak <= 1.0, got {peak_re}"
                    );
                }
                Waveform::Szego | Waveform::Dipole => {
                    assert!(mean_l < 1e-3 && mean_r < 1e-3, "{wf:?}: DC bias too large");
                    assert!(
                        (rms_l - 1.0).abs() < 1e-3 && (rms_r - 1.0).abs() < 1e-3,
                        "{wf:?}: expected unit L² mono RMS, got L={rms_l} R={rms_r}"
                    );
                }
                Waveform::Poisson => {
                    // Poisson formant kernel has positive envelope mean; verify exact unit L² RMS.
                    assert!(
                        (rms_l - 1.0).abs() < 1e-3 && (rms_r - 1.0).abs() < 1e-3,
                        "Poisson: expected unit L² mono RMS, got L={rms_l} R={rms_r}"
                    );
                }
            }
        }

        // Verify MobiusPwm stays zero-DC across pulse widths and sample rates.
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let freq = 200.0;
            let dt = freq / sr;
            let frames = (sr * 0.5) as usize;
            for pw in [0.15, 0.5, 0.85] {
                let mut phase = 0.0;
                let mut sum = 0.0;
                for _ in 0..frames {
                    sum += oscillator_sample(Waveform::MobiusPwm, phase, freq, sr, 0.92, 0.5, pw);
                    phase = phase_wrap(phase + dt);
                }
                let dc = (sum / frames as f64).abs();
                assert!(dc < 1e-3, "sr={sr} pw={pw}: MobiusPwm dc={dc}");
            }
        }
    }

    #[test]
    fn nyquist_reach_guard_pins_aliased_harmonics_below_minus_90_db_at_6khz() {
        let sr = 48_000.0_f64;
        let freq = 6_000.0_f64;
        let k_alias = (0.5 * sr / freq).floor() as usize + 1; // 5th harmonic (30 kHz)
        let n = 4096;

        // Every C^∞ waveform stays below -90 dB at the first aliased harmonic across shapes.
        let c_inf_waves = [
            Waveform::MobiusJet,
            Waveform::MobiusPwm,
            Waveform::HardySaw,
            Waveform::Sine,
            Waveform::Szego,
            Waveform::Dipole,
            Waveform::Poisson,
        ];

        for wf in c_inf_waves {
            for &shape in &[0.0_f64, 0.4, 0.5, 1.0] {
                let buf: Vec<f64> = (0..n)
                    .map(|i| {
                        let phase = i as f64 / n as f64;
                        oscillator_sample(wf, phase, freq, sr, VCO_MAX_REACH, shape, 0.35)
                    })
                    .collect();
                let inband_peak = (1..k_alias)
                    .map(|h| single_cycle_dft_mag(&buf, h))
                    .fold(0.0_f64, f64::max);
                let alias_mag = single_cycle_dft_mag(&buf, k_alias);
                let alias_db =
                    crate::dsp::lin_to_db_f64((alias_mag / inband_peak.max(1e-30)).max(1e-12));
                assert!(
                    alias_db < -90.0,
                    "{wf:?} shape={shape} @ 6 kHz/48 kHz: H{k_alias}/inband = {alias_db:+.1} dB (expected < -90 dB)"
                );
            }
        }

        // BareCubic at shape=0 (k=0) is C^∞ (<-90 dB); at k>0 it exhibits its bounded 1/n^3 tail.
        let bare_k0: Vec<f64> = (0..n)
            .map(|i| {
                oscillator_sample(
                    Waveform::BareCubic,
                    i as f64 / n as f64,
                    freq,
                    sr,
                    VCO_MAX_REACH,
                    0.0,
                    0.5,
                )
            })
            .collect();
        let bare_k0_db = crate::dsp::lin_to_db_f64(
            (single_cycle_dft_mag(&bare_k0, k_alias)
                / single_cycle_dft_mag(&bare_k0, 1).max(1e-30))
            .max(1e-12),
        );
        assert!(
            bare_k0_db < -90.0,
            "BareCubic k=0 @ 6 kHz/48 kHz: H{k_alias}/H1 = {bare_k0_db:+.1} dB"
        );
        let bare_k6: Vec<f64> = (0..n)
            .map(|i| {
                oscillator_sample(
                    Waveform::BareCubic,
                    i as f64 / n as f64,
                    freq,
                    sr,
                    VCO_MAX_REACH,
                    0.5,
                    0.5,
                )
            })
            .collect();
        let bare_k6_db = crate::dsp::lin_to_db_f64(
            (single_cycle_dft_mag(&bare_k6, k_alias)
                / single_cycle_dft_mag(&bare_k6, 1).max(1e-30))
            .max(1e-12),
        );
        assert!(
            bare_k6_db < -50.0,
            "BareCubic k=6 @ 6 kHz/48 kHz: H{k_alias}/H1 = {bare_k6_db:+.1} dB"
        );
    }

    #[test]
    fn chirality_preserves_constant_rms_and_exact_zero_comb_mono_sum() {
        let steps = 4096;
        let reach = 0.85;
        let shape = 0.5;
        let pw = 0.35;
        let sr = 48_000.0;
        let freq = 220.0;
        let chis = [-1.0_f64, -0.6, -0.25, 0.0, 0.25, 0.6, 1.0];

        for &wf in Waveform::ALL {
            let mut stereo_rms_list = Vec::with_capacity(chis.len());

            for &chi in &chis {
                let mut e_l = 0.0;
                let mut e_r = 0.0;
                let expected_scale = 1.0 / (1.0 + chi * chi).sqrt();

                for i in 0..steps {
                    let phase = i as f64 / steps as f64;
                    let [l, r] =
                        cubic_oscillator_stereo(wf, phase, freq, sr, reach, shape, pw, chi);
                    let [mono_l, _] =
                        cubic_oscillator_stereo(wf, phase, freq, sr, reach, shape, pw, 0.0);

                    // Exact zero-comb mono sum: Mid == 0.5 * (L + R) == mono / sqrt(1 + chi^2).
                    let mid = 0.5 * (l + r);
                    let expected_mid = mono_l * expected_scale;
                    assert!(
                        (mid - expected_mid).abs() < 1e-12,
                        "{wf:?} chi={chi} i={i}: mono collapse comb error mid={mid} vs {expected_mid}"
                    );

                    e_l += l * l;
                    e_r += r * r;
                }

                let rms_l = (e_l / steps as f64).sqrt();
                let rms_r = (e_r / steps as f64).sqrt();
                let stereo_rms = (0.5 * (e_l + e_r) / steps as f64).sqrt();
                stereo_rms_list.push(stereo_rms);

                // Analytic Hardy waves and Sine also keep individual L/R RMS exact across chirality.
                if matches!(wf, Waveform::Szego | Waveform::Dipole) {
                    assert!(
                        (rms_l - 1.0).abs() < 1e-3 && (rms_r - 1.0).abs() < 1e-3,
                        "{wf:?} chi={chi}: expected unit L/R RMS, got L={rms_l} R={rms_r}"
                    );
                }
            }

            let min_rms = stereo_rms_list
                .iter()
                .copied()
                .fold(f64::INFINITY, f64::min);
            let max_rms = stereo_rms_list.iter().copied().fold(0.0_f64, f64::max);
            let spread_db = crate::dsp::lin_to_db_f64(max_rms / min_rms);
            assert!(
                spread_db < 0.05,
                "{wf:?}: chirality stereo RMS spread = {spread_db:.5} dB (expected < 0.05 dB)"
            );
        }

        // Direct unit tests on ms_quadrature_encode cardinal points and NaN sanitization.
        assert_eq!(ms_quadrature_encode(0.75, -0.4, 0.0), [0.75, 0.75]);
        assert_eq!(
            ms_quadrature_encode(f64::NAN, f64::INFINITY, f64::NAN),
            [0.0, 0.0]
        );
        let [lp, rp] = QuadScales::new(1.0).encode_analytic(0.6, 0.3);
        assert!((0.5 * (lp + rp) - 0.6).abs() < 1e-15);
        assert!((0.5 * (lp - rp) - 0.3).abs() < 1e-15);
        let [ln, rn] = QuadScales::new(-1.0).encode_analytic(0.6, 0.3);
        assert!((0.5 * (ln + rn) - 0.6).abs() < 1e-15);
        assert!((0.5 * (ln - rn) + 0.3).abs() < 1e-15);
    }

    #[test]
    fn through_zero_linear_fm_1x_produces_symmetric_bessel_sidebands_and_stays_clean() {
        let sr = 48_000.0;
        let fc = 3_000.0;
        let fm = 700.0;
        // Peak frequency deviation exceeds carrier (3_500 Hz > 3_000 Hz) so instantaneous
        // frequency reverses smoothly through zero (`beta = 3500 / 700 = 5.0`? Use `beta = 2.0`
        // for clean non-overlapping symmetric sidebands, plus a second TZ pass with `delta_f > fc`).
        let ratios = [1.0; MAX_UNISON];
        let pan = [[1.0, 1.0]; MAX_UNISON];

        // 1. Exact symmetric Bessel sidebands at fc +/- k*fm (k = 1, 2) with fc=3000, fm=700, delta_f=1400 (beta=2.0).
        let delta_f = 1_400.0;
        let measure = 16_384;
        let mut phases = [0.0; MAX_UNISON];
        let mut buf = Vec::with_capacity(measure);
        for n in 0..measure {
            let fm_hz = delta_f * (TAU * fm * n as f64 / sr).cos();
            let out = step_vco_bank(
                VcoStepParams {
                    waveform: Waveform::Sine,
                    base_freq_hz: fc,
                    sample_rate: sr,
                    reach: 0.9,
                    shape: 0.5,
                    chirality: 0.0,
                    pw: 0.5,
                    fm_cycles: fm_hz / sr,
                    level: 1.0,
                    voices: 1,
                },
                &mut phases,
                &ratios,
                &pan,
            );
            assert!(out[0].is_finite() && out[1].is_finite());
            buf.push(out[0]);
        }

        // At beta = 2.0: |J1(2.0)| ≈ 0.5767, |J2(2.0)| ≈ 0.3528.
        let s_p1 = windowed_dft_mag(&buf, fc + fm, sr);
        let s_m1 = windowed_dft_mag(&buf, fc - fm, sr);
        let s_p2 = windowed_dft_mag(&buf, fc + 2.0 * fm, sr);
        let s_m2 = windowed_dft_mag(&buf, fc - 2.0 * fm, sr);
        let sym1_db = crate::dsp::lin_to_db_f64(s_p1 / s_m1).abs();
        let sym2_db = crate::dsp::lin_to_db_f64(s_p2 / s_m2).abs();
        assert!(
            sym1_db < 0.05 && (s_p1 - 0.5767).abs() < 0.02,
            "1x FM k=±1 sidebands must be symmetric and match |J1(2)|≈0.577: +1={s_p1:.4}, -1={s_m1:.4}, diff={sym1_db:.3} dB"
        );
        assert!(
            sym2_db < 0.05 && (s_p2 - 0.3528).abs() < 0.02,
            "1x FM k=±2 sidebands must be symmetric and match |J2(2)|≈0.353: +2={s_p2:.4}, -2={s_m2:.4}, diff={sym2_db:.3} dB"
        );

        // 2. Deep through-zero phase reversal (`inst_hz` drops to -1_500 Hz) across all 8 waveforms
        //    and multi-voice unison across sample rates: zero NaNs, zero panics, bounded output.
        let offsets = unison_offsets(3, 14.0, 0.7);
        let mut u_ratios = [1.0; MAX_UNISON];
        let mut u_pan = [[1.0, 1.0]; MAX_UNISON];
        for i in 0..3 {
            u_ratios[i] = offsets[i].detune_ratio;
            u_pan[i] = offsets[i].pan;
        }
        for &wf in Waveform::ALL {
            for &sample_rate in &[44_100.0, 48_000.0, 96_000.0] {
                let mut u_phases = [0.0, 0.23, 0.61, 0.0, 0.0, 0.0, 0.0];
                let mut saw_reverse = false;
                for n in 0..1024 {
                    let mod_hz = 2_200.0 * (TAU * 910.0 * n as f64 / sample_rate).cos();
                    if 440.0 + mod_hz < 0.0 {
                        saw_reverse = true;
                    }
                    let out = step_vco_bank(
                        VcoStepParams {
                            waveform: wf,
                            base_freq_hz: 440.0,
                            sample_rate,
                            reach: 0.95,
                            shape: 0.5,
                            chirality: 0.6,
                            pw: 0.35,
                            fm_cycles: mod_hz / sample_rate,
                            level: unison_gain_comp(3),
                            voices: 3,
                        },
                        &mut u_phases,
                        &u_ratios,
                        &u_pan,
                    );
                    assert!(
                        out[0].is_finite() && out[1].is_finite(),
                        "{wf:?} sr={sample_rate} n={n}: non-finite TZ-FM output {out:?}"
                    );
                }
                assert!(
                    saw_reverse,
                    "test must exercise negative instantaneous frequency"
                );
            }
        }
    }

    #[test]
    fn lfo_shape_sample_matches_exact_cardinal_endpoints() {
        // Sine: 0 -> 0, 0.25 -> +1, 0.5 -> 0, 0.75 -> -1.
        assert!(lfo_shape_sample_f64(LfoShape::Sine, 0.0).abs() < 1e-12);
        assert!((lfo_shape_sample_f64(LfoShape::Sine, 0.25) - 1.0).abs() < 1e-12);
        assert!(lfo_shape_sample_f64(LfoShape::Sine, 0.5).abs() < 1e-12);
        assert!((lfo_shape_sample_f64(LfoShape::Sine, 0.75) + 1.0).abs() < 1e-12);

        // Triangle: click-free 0 -> 0, 0.25 -> +1, 0.5 -> 0, 0.75 -> -1.
        assert!(lfo_shape_sample_f64(LfoShape::Triangle, 0.0).abs() < 1e-12);
        assert!((lfo_shape_sample_f64(LfoShape::Triangle, 0.25) - 1.0).abs() < 1e-12);
        assert!(lfo_shape_sample_f64(LfoShape::Triangle, 0.5).abs() < 1e-12);
        assert!((lfo_shape_sample_f64(LfoShape::Triangle, 0.75) + 1.0).abs() < 1e-12);

        // Saw: 0 -> -1, 0.5 -> 0, 0.75 -> +0.5.
        assert!((lfo_shape_sample_f64(LfoShape::Saw, 0.0) + 1.0).abs() < 1e-12);
        assert!(lfo_shape_sample_f64(LfoShape::Saw, 0.5).abs() < 1e-12);
        assert!((lfo_shape_sample_f64(LfoShape::Saw, 0.75) - 0.5).abs() < 1e-12);

        // Square: +1 for p < 0.5, -1 for p >= 0.5.
        assert_eq!(lfo_shape_sample_f64(LfoShape::Square, 0.0), 1.0);
        assert_eq!(lfo_shape_sample_f64(LfoShape::Square, 0.499), 1.0);
        assert_eq!(lfo_shape_sample_f64(LfoShape::Square, 0.5), -1.0);
        assert_eq!(lfo_shape_sample_f64(LfoShape::Square, 0.999), -1.0);

        // SampleHold stateless placeholder is 0.0.
        assert_eq!(lfo_shape_sample_f64(LfoShape::SampleHold, 0.37), 0.0);

        // f32 wrapper matches f64 SPOT cleanly.
        for shape in [
            LfoShape::Sine,
            LfoShape::Triangle,
            LfoShape::Saw,
            LfoShape::Square,
            LfoShape::SampleHold,
        ] {
            for &p in &[0.0_f32, 0.25, 0.5, 0.75] {
                let got = lfo_shape_sample(shape, p);
                let expected = lfo_shape_sample_f64(shape, f64::from(p)) as f32;
                assert!((got - expected).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn unison_gain_comp_preserves_rms_loudness_for_five_detuned_voices() {
        let sr = 48_000.0;
        let base_hz = 220.0;
        let frames = 48_000;

        let measure_rms = |count: usize, detune: f32| -> f64 {
            let offsets = unison_offsets(count, detune, 0.0);
            let mut ratios = [1.0; MAX_UNISON];
            let mut pan = [[1.0, 1.0]; MAX_UNISON];
            for i in 0..count {
                ratios[i] = offsets[i].detune_ratio;
                pan[i] = offsets[i].pan;
            }
            let mut phases = [0.071, 0.223, 0.467, 0.823, 0.619, 0.0, 0.0];
            let params = VcoStepParams {
                waveform: Waveform::MobiusJet,
                base_freq_hz: base_hz,
                sample_rate: sr,
                reach: 0.92,
                shape: 0.5,
                chirality: 0.0,
                pw: 0.5,
                fm_cycles: 0.0,
                level: unison_gain_comp(count),
                voices: count,
            };
            let mut energy = 0.0;
            for _ in 0..frames {
                let out = step_vco_bank(params, &mut phases, &ratios, &pan);
                energy += out[0] * out[0];
            }
            (energy / frames as f64).sqrt()
        };

        let rms1 = measure_rms(1, 0.0);
        let rms5 = measure_rms(5, 18.0);
        let diff_db = crate::dsp::lin_to_db_f64(rms5 / rms1);
        assert!(
            diff_db.abs() < 1.0,
            "5 detuned unison voices should match 1-voice RMS within 1 dB: rms1={rms1:.4}, rms5={rms5:.4}, diff={diff_db:+.2} dB"
        );
    }

    #[test]
    fn unison_offsets_are_unity_centered_equal_power_and_match_single_voice_at_zero_width() {
        let def = UnisonVoiceOffset::default();
        assert_eq!(def.detune_ratio, 1.0);
        assert_eq!(def.pan_pos, 0.0);
        assert_eq!(def.pan, [1.0, 1.0]);

        for count in 1..=MAX_UNISON {
            for &width in &[0.0_f32, 0.25, 0.5, 0.75, 1.0] {
                let offsets = unison_offsets(count, 20.0, width);
                for (i, off) in offsets.iter().take(count).enumerate() {
                    assert!(
                        off.pan[0] >= 0.0 && off.pan[1] >= 0.0,
                        "count={count} width={width} i={i}: negative pan {:?}",
                        off.pan
                    );
                    let power = off.pan[0] * off.pan[0] + off.pan[1] * off.pan[1];
                    assert!(
                        (power - 2.0).abs() < 1e-12,
                        "count={count} width={width} i={i}: L^2 + R^2 = {power} != 2.0 (pan={:?})",
                        off.pan
                    );
                    if off.pan_pos == 0.0 {
                        assert_eq!(
                            off.pan,
                            [1.0, 1.0],
                            "count={count} width={width} i={i}: center pan must equal exact [1.0, 1.0]"
                        );
                    }
                    let mirror = offsets[count - 1 - i];
                    assert!((off.pan[0] - mirror.pan[1]).abs() < 1e-12);
                    assert!((off.pan[1] - mirror.pan[0]).abs() < 1e-12);
                }
                for slot in &offsets[count..] {
                    assert_eq!(*slot, def);
                }
                if width == 0.0 {
                    for off in &offsets[..count] {
                        assert_eq!(off.pan_pos, 0.0);
                        assert_eq!(off.pan, [1.0, 1.0]);
                    }
                } else if width == 1.0 && count >= 2 {
                    assert_eq!(offsets[0].pan_pos, -1.0);
                    assert_eq!(offsets[0].pan, [SQRT_2, 0.0]);
                    assert_eq!(offsets[count - 1].pan_pos, 1.0);
                    assert_eq!(offsets[count - 1].pan, [0.0, SQRT_2]);
                }
            }
        }

        // Non-finite inputs sanitize cleanly to unity center.
        let nan_offsets = unison_offsets(5, f32::NAN, f32::INFINITY);
        for off in &nan_offsets[..5] {
            assert_eq!(off.detune_ratio, 1.0);
            assert_eq!(off.pan_pos, 0.0);
            assert_eq!(off.pan, [1.0, 1.0]);
        }

        // Exact parity with voices == 1 when width == 0.0 and detune == 0.0 across chirality.
        let sr = 48_000.0;
        let base_hz = 330.0;
        let unit_ratios = [1.0; MAX_UNISON];
        let unit_pan = [[1.0, 1.0]; MAX_UNISON];

        for &chirality in &[0.0_f64, 0.75] {
            let single_params = VcoStepParams {
                waveform: Waveform::MobiusJet,
                base_freq_hz: base_hz,
                sample_rate: sr,
                reach: 0.92,
                shape: 0.5,
                chirality,
                pw: 0.5,
                fm_cycles: 0.0,
                level: 1.0,
                voices: 1,
            };

            for count in 2..=MAX_UNISON {
                let offsets = unison_offsets(count, 0.0, 0.0);
                let mut ratios = [1.0; MAX_UNISON];
                let mut pan = [[1.0, 1.0]; MAX_UNISON];
                for i in 0..count {
                    ratios[i] = offsets[i].detune_ratio;
                    pan[i] = offsets[i].pan;
                }
                let multi_params = VcoStepParams {
                    voices: count,
                    level: 1.0 / count as f64,
                    ..single_params
                };
                let mut p1 = [0.125; MAX_UNISON];
                let mut pm = [0.125; MAX_UNISON];
                for frame in 0..256 {
                    let y1 = step_vco_bank(single_params, &mut p1, &unit_ratios, &unit_pan);
                    let ym = step_vco_bank(multi_params, &mut pm, &ratios, &pan);
                    if chirality == 0.0 {
                        assert_eq!(
                            ym[0], ym[1],
                            "count={count} frame={frame}: width=0, chi=0 must keep L == R"
                        );
                    }
                    assert!(
                        (ym[0] - y1[0]).abs() < 1e-12 && (ym[1] - y1[1]).abs() < 1e-12,
                        "count={count} frame={frame} chi={chirality}: width=0 unison drifted from single voice: ym={ym:?} vs y1={y1:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn vco_bank_cache_matches_step_vco_bank_across_waves_unison_chirality_glide_and_fm() {
        let sr = 48_000.0;
        let init_phases = [0.03, 0.17, 0.31, 0.47, 0.61, 0.79, 0.93];

        // 1. Steady zero-FM across all 8 waveforms, unison 1..=7, and chirality -1..1,
        //    running 600 frames to exercise multiple 256-step algebraic renormalizations.
        for &wf in Waveform::ALL {
            for voices in 1..=MAX_UNISON {
                let offsets = unison_offsets(voices, 17.5, 0.75);
                let mut ratios = [1.0; MAX_UNISON];
                let mut pan = [[1.0, 1.0]; MAX_UNISON];
                for i in 0..voices {
                    ratios[i] = offsets[i].detune_ratio;
                    pan[i] = offsets[i].pan;
                }
                for &chi in &[-1.0_f64, -0.45, 0.0, 0.5, 1.0] {
                    let mut p_ref = init_phases;
                    let mut p_opt = init_phases;
                    let mut cache = VcoBankCache::default();
                    let params = VcoStepParams {
                        waveform: wf,
                        base_freq_hz: 261.625_565,
                        sample_rate: sr,
                        reach: 0.91,
                        shape: 0.57,
                        chirality: chi,
                        pw: 0.37,
                        fm_cycles: 0.0,
                        level: unison_gain_comp(voices),
                        voices,
                    };
                    let mut max_err = 0.0_f64;
                    for frame in 0..600 {
                        let y_ref = step_vco_bank(params, &mut p_ref, &ratios, &pan);
                        let y_opt = cache.step(params, &mut p_opt, &ratios, &pan);
                        assert!(
                            y_opt[0].is_finite() && y_opt[1].is_finite(),
                            "{wf:?} v={voices} chi={chi} frame={frame}: non-finite output"
                        );
                        max_err = max_err
                            .max((y_opt[0] - y_ref[0]).abs())
                            .max((y_opt[1] - y_ref[1]).abs());
                    }
                    assert!(
                        max_err < 1e-11,
                        "{wf:?} v={voices} chi={chi}: VcoBankCache drifted from step_vco_bank (max_err={max_err:.3e})"
                    );
                    assert_eq!(cache.prep_recomputes, 1);
                    assert_eq!(cache.chi_recomputes, 1);
                    assert!(cache.step_recomputes <= voices as u64);
                }
            }
        }

        // 2. Continuous exponential pitch glide across all 8 waveforms with 5 detuned voices.
        let offsets5 = unison_offsets(5, 14.0, 0.8);
        let mut ratios5 = [1.0; MAX_UNISON];
        let mut pan5 = [[1.0, 1.0]; MAX_UNISON];
        for i in 0..5 {
            ratios5[i] = offsets5[i].detune_ratio;
            pan5[i] = offsets5[i].pan;
        }
        for &wf in Waveform::ALL {
            let mut p_ref = init_phases;
            let mut p_opt = init_phases;
            let mut cache = VcoBankCache::new();
            let mut max_err = 0.0_f64;
            for frame in 0..512 {
                let frac = frame as f64 / 511.0;
                let freq = 110.0 * (5.0 * frac).exp2();
                let params = VcoStepParams {
                    waveform: wf,
                    base_freq_hz: freq,
                    sample_rate: sr,
                    reach: 0.94,
                    shape: 0.63,
                    chirality: 0.65,
                    pw: 0.28,
                    fm_cycles: 0.0,
                    level: unison_gain_comp(5),
                    voices: 5,
                };
                let y_ref = step_vco_bank(params, &mut p_ref, &ratios5, &pan5);
                let y_opt = cache.step(params, &mut p_opt, &ratios5, &pan5);
                max_err = max_err
                    .max((y_opt[0] - y_ref[0]).abs())
                    .max((y_opt[1] - y_ref[1]).abs());
            }
            assert!(
                max_err < 1e-11,
                "{wf:?} glide: VcoBankCache drifted from step_vco_bank (max_err={max_err:.3e})"
            );
        }

        // 3. Zero-FM -> deep through-zero linear FM -> zero-FM resync transitions.
        for &wf in Waveform::ALL {
            let mut p_ref = init_phases;
            let mut p_opt = init_phases;
            let mut cache = VcoBankCache::new();
            let mut max_err = 0.0_f64;
            for frame in 0..700 {
                let fm_cycles = if (200..400).contains(&frame) {
                    (2_400.0 * (TAU * 730.0 * frame as f64 / sr).cos()) / sr
                } else {
                    0.0
                };
                let params = VcoStepParams {
                    waveform: wf,
                    base_freq_hz: 440.0,
                    sample_rate: sr,
                    reach: 0.95,
                    shape: 0.48,
                    chirality: -0.7,
                    pw: 0.42,
                    fm_cycles,
                    level: unison_gain_comp(5),
                    voices: 5,
                };
                let y_ref = step_vco_bank(params, &mut p_ref, &ratios5, &pan5);
                let y_opt = cache.step(params, &mut p_opt, &ratios5, &pan5);
                max_err = max_err
                    .max((y_opt[0] - y_ref[0]).abs())
                    .max((y_opt[1] - y_ref[1]).abs());
            }
            assert!(
                max_err < 1e-11,
                "{wf:?} FM transition: VcoBankCache drifted (max_err={max_err:.3e})"
            );
        }

        // 4. Dynamic voice count changes and invalidate_phasors() on external phase reset.
        let mut p_ref = init_phases;
        let mut p_opt = init_phases;
        let mut cache = VcoBankCache::new();
        for &(voices, reset) in &[(1, false), (5, false), (2, false), (7, true), (4, false)] {
            if reset {
                p_ref = [0.5, 0.1, 0.2, 0.3, 0.4, 0.6, 0.8];
                p_opt = p_ref;
                cache.invalidate_phasors();
            }
            let offsets = unison_offsets(voices, 12.0, 0.6);
            let mut ratios = [1.0; MAX_UNISON];
            let mut pan = [[1.0, 1.0]; MAX_UNISON];
            for i in 0..voices {
                ratios[i] = offsets[i].detune_ratio;
                pan[i] = offsets[i].pan;
            }
            let params = VcoStepParams {
                waveform: Waveform::Poisson,
                base_freq_hz: 330.0,
                sample_rate: sr,
                reach: 0.88,
                shape: 0.72,
                chirality: 0.4,
                pw: 0.5,
                fm_cycles: 0.0,
                level: unison_gain_comp(voices),
                voices,
            };
            for frame in 0..64 {
                let y_ref = step_vco_bank(params, &mut p_ref, &ratios, &pan);
                let y_opt = cache.step(params, &mut p_opt, &ratios, &pan);
                let err_l = (y_opt[0] - y_ref[0]).abs();
                let err_r = (y_opt[1] - y_ref[1]).abs();
                assert!(
                    err_l < 1e-11 && err_r < 1e-11,
                    "voices={voices} reset={reset} frame={frame}: err_l={err_l:.3e} err_r={err_r:.3e} opt={y_opt:?} ref={y_ref:?}"
                );
            }
        }

        // 5. Algebraic unit_phasor_pow + FRAC_1_SQRT_2 rotation matches direct trig across m0 = 1..=6.
        for &shape in &[0.0, 0.13, 0.2, 0.4, 0.55, 0.6, 0.8, 0.93, 1.0] {
            let prep = PreparedOsc::new(
                Waveform::Poisson,
                0.85,
                shape,
                WidthSpec::Pw(0.5),
                220.0,
                sr,
                true,
            );
            let PreparedOsc::Poisson { coeffs, m0, w0, w1 } = prep else {
                unreachable!()
            };
            for i in 0..256 {
                let theta = TAU * i as f64 / 256.0;
                let (s, c) = theta.sin_cos();
                let (got_r, got_i) =
                    PreparedOsc::eval_poisson_analytic_cs(&coeffs, m0, w0, w1, c, s);
                let (s0, c0) = (f64::from(m0) * theta + std::f64::consts::FRAC_PI_4).sin_cos();
                let (fc, fs) = if w1 == 0.0 {
                    (c0, s0)
                } else {
                    (
                        w0 * c0 + w1 * (c0 * c - s0 * s),
                        w0 * s0 + w1 * (s0 * c + c0 * s),
                    )
                };
                let (exp_r, exp_i) = poisson_analytic(c, fc, fs, coeffs.r, coeffs.poisson_norm);
                assert!(
                    (got_r - exp_r).abs() < 1e-13 && (got_i - exp_i).abs() < 1e-13,
                    "Poisson shape={shape} m0={m0} i={i}: algebraic carrier mismatch"
                );
            }
        }
    }
}
