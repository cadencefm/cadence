//! Bandlimited PolyBLEP/PolyBLAMP oscillators (with signed `dt` support for
//! through-zero FM), ideal UI waveform evaluation, constant-power unison helpers,
//! and 2× polyphase-halfband oversampled through-zero linear FM.

use crate::finite::{sanitize_at_least, sanitize_clamp, sanitize_sample};
use crate::float::Float;
use crate::gain::pan_mono_equal_power;
use crate::pitch::semitones_to_ratio;
use crate::rate::{sanitize_sample_rate, NYQUIST_SAFE_RATIO};
use crate::saturate::Halfband2x;
use std::f64::consts::{SQRT_2, TAU};
use std::ops::RangeInclusive;

/// How narrow and how wide a pulse can be, as the share of a cycle it is high. A pulse
/// width is held to it, so a pulse never thins to nothing or fills its cycle, where it
/// would be silence; one that is not a number is the narrowest.
pub const PULSE_WIDTH: RangeInclusive<f64> = 0.02..=0.98;

modes! {
    /// The shape an oscillator draws.
    #[derive(Default)]
    pub enum Waveform {
        Sine,
        Triangle,
        #[default]
        Saw,
        Pulse,
    }
}

/// Maximum unison voices supported per oscillator in `VcoModule`.
pub const MAX_UNISON: usize = 7;

/// Wrap phase into `[0.0, 1.0)`.
#[inline]
pub fn phase_wrap<F: Float>(phase: F) -> F {
    let wrapped = sanitize_sample(phase).rem_euclid(F::ONE);
    if wrapped >= F::ONE {
        F::ZERO
    } else {
        wrapped
    }
}

/// A phase clock for control-rate oscillators. While the rate is constant,
/// compute phase from the total elapsed sample count, independent of block boundaries.
#[derive(Clone, Copy, Debug, Default)]
pub struct PhaseClock {
    anchor: f64,
    cycles_per_frame: f64,
    frames: u64,
}

impl PhaseClock {
    #[inline]
    fn cycles(self) -> f64 {
        self.anchor + self.frames as f64 * self.cycles_per_frame
    }

    #[inline]
    pub fn phase(self) -> f64 {
        phase_wrap(self.cycles())
    }

    /// Return the number of completed cycles, including sample-and-hold transitions.
    ///
    /// A rate has no top here: one under nothing, one that is not a number and one with no
    /// end are each none, and hold the clock still.
    #[inline]
    pub fn advance(&mut self, frames: usize, hz: f64, sample_rate: f64) -> u32 {
        let rate = sanitize_at_least(hz, 0.0) / sample_rate.max(1.0);
        if rate != self.cycles_per_frame {
            self.anchor = self.phase();
            self.frames = 0;
            self.cycles_per_frame = rate;
        }
        let before = self.cycles().floor();
        self.frames = self.frames.saturating_add(frames as u64);
        (self.cycles().floor() - before) as u32
    }
}

/// Polynomial Band-Limited Step (PolyBLEP) residual at wrapped phase `t ∈ [0, 1)`
/// for signed phase increment `dt` (supports reverse phase crossings during through-zero FM).
///
/// Because the ideal bandlimiting sinc kernel is even-symmetric in time, the step
/// residual depends on `|dt|` so both forward (`dt > 0`) and reverse (`dt < 0`)
/// traversals of the discontinuity receive exact width and polarity suppression.
#[inline]
pub fn poly_blep(t: f64, dt: f64) -> f64 {
    let adt = sanitize_clamp(dt.abs(), 0.0, 0.49, 0.0);
    if adt < 1e-12 {
        return 0.0;
    }
    if t < adt {
        let x = t / adt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - adt {
        let x = (t - 1.0) / adt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

/// Polynomial Band-Limited Ramp (PolyBLAMP) corner residual at wrapped phase `t ∈ [0, 1)`
/// for signed phase increment `dt` (triangle slope discontinuities, including reverse crossings).
#[inline]
pub fn poly_blamp(t: f64, dt: f64) -> f64 {
    let adt = sanitize_clamp(dt.abs(), 0.0, 0.49, 0.0);
    if adt < 1e-12 {
        return 0.0;
    }
    if t < adt {
        let x = 1.0 - t / adt;
        adt * x * x * x / 3.0
    } else if t > 1.0 - adt {
        let x = 1.0 + (t - 1.0) / adt;
        adt * x * x * x / 3.0
    } else {
        0.0
    }
}

/// Ideal (non-bandlimited) single-cycle oscillator sample — single point of truth
/// shared by waveform plots and LFO evaluation.
///
/// `Sine`, `Triangle`, and `Pulse` (`pw = 0.5`) share `sin(2πφ)` fundamental phase:
/// `Triangle` starts click-free at `0.0` (`phase = 0.0`), peaks at `+1.0` (`0.25`),
/// crosses `0.0` (`0.5`), and troughs at `-1.0` (`0.75`).
#[inline]
pub fn ideal_waveform<F: Float>(waveform: Waveform, phase: F, pulse_width: F) -> F {
    let phase = phase_wrap(phase);
    let two = F::of(2.0);
    match waveform {
        Waveform::Sine => (F::of(TAU) * phase).sin(),
        Waveform::Triangle => {
            let t = phase_wrap(phase + F::of(0.25));
            F::ONE - F::of(4.0) * (t - F::of(0.5)).abs()
        }
        Waveform::Saw => two * phase - F::ONE,
        Waveform::Pulse => {
            let (narrowest, widest) = (F::of(*PULSE_WIDTH.start()), F::of(*PULSE_WIDTH.end()));
            let width = sanitize_clamp(pulse_width, narrowest, widest, narrowest);
            let bipolar = if phase < width { F::ONE } else { -F::ONE };
            bipolar - (two * width - F::ONE)
        }
    }
}

/// Bandlimited oscillator sample with PolyBLEP/PolyBLAMP alias suppression and
/// exact DC compensation on variable-width Pulse waves. Supports signed `dt`.
#[inline]
pub fn oscillator_sample(waveform: Waveform, phase: f64, dt: f64, pulse_width: f64) -> f64 {
    let phase = phase_wrap(phase);
    match waveform {
        Waveform::Sine => (TAU * phase).sin(),
        Waveform::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
        Waveform::Pulse => {
            let (narrowest, widest) = PULSE_WIDTH.into_inner();
            let pw = sanitize_clamp(pulse_width, narrowest, widest, narrowest);
            (if phase < pw { 1.0 } else { -1.0 }) - (2.0 * pw - 1.0) + poly_blep(phase, dt)
                - poly_blep(phase_wrap(phase - pw), dt)
        }
        Waveform::Triangle => {
            let t = phase_wrap(phase + 0.25);
            1.0 - 4.0 * (t - 0.5).abs() + 4.0 * poly_blamp(t, dt)
                - 4.0 * poly_blamp(phase_wrap(t + 0.5), dt)
        }
    }
}

/// Convert a detune offset in cents to a frequency multiplier (`2^(cents / 1200)`).
#[inline]
pub fn unison_detune_ratio(cents: f64) -> f64 {
    semitones_to_ratio(sanitize_sample(cents) / 100.0)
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
    let w = crate::finite::sanitize_unit(width);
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
            let [pl, pr] = pan_mono_equal_power(f64::from(pan_pos));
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

/// Map normalized `osc_b_fm ∈ [0.0, 1.0]` to linear phase-modulation depth in cycles.
#[inline]
pub fn fm_depth_from_amount(fm_amount: f32) -> f64 {
    let f = f64::from(crate::finite::sanitize_unit(fm_amount));
    f * f * 2.5
}

/// Parameters for one base-rate stereo frame of a PolyBLEP/PolyBLAMP VCO bank (`1..=MAX_UNISON`).
///
/// The frequency is held to `0.0..=sample_rate * NYQUIST_SAFE_RATIO`: one past either end
/// is that end, so one with no end is the highest, and one that is not a number is none,
/// which holds the bank still. A unison copy's ratio past either end of `0.0..=f64::MAX`
/// is that end, and one that is not a number holds that copy still; what the copy plays
/// is held to the same highest frequency.
#[derive(Clone, Copy, Debug)]
pub struct VcoStepParams {
    pub waveform: Waveform,
    pub unison_count: usize,
    pub base_hz: f64,
    pub sample_rate: f64,
    pub pw: f64,
    pub level: f64,
}

/// Evaluate one stereo frame of a `1..=MAX_UNISON` VCO bank directly at base rate
/// (zero delay, zero oversampling overhead when `FmIn` is unpatched).
#[inline]
pub fn step_vco_bank(
    params: VcoStepParams,
    phases: &mut [f64; MAX_UNISON],
    unison_ratios: &[f64; MAX_UNISON],
    unison_pan: &[[f64; 2]; MAX_UNISON],
) -> [f64; 2] {
    let count = params.unison_count.clamp(1, MAX_UNISON);
    let sr = sanitize_sample_rate(params.sample_rate);
    let level = sanitize_sample(params.level);
    let nyq_cap = sr * NYQUIST_SAFE_RATIO;
    let base_hz = sanitize_clamp(params.base_hz, 0.0, nyq_cap, 0.0);
    if count == 1 {
        let dt = base_hz / sr;
        let val = oscillator_sample(params.waveform, phases[0], dt, params.pw) * level;
        phases[0] = phase_wrap(phases[0] + dt);
        return [val, val];
    }
    let mut acc = [0.0_f64; 2];
    for ((phase, &ratio), &pan) in phases
        .iter_mut()
        .zip(unison_ratios)
        .zip(unison_pan)
        .take(count)
    {
        let ratio = sanitize_clamp(ratio, 0.0, f64::MAX, 0.0);
        let dt = (base_hz * ratio).min(nyq_cap) / sr;
        let val = oscillator_sample(params.waveform, *phase, dt, params.pw) * level;
        *phase = phase_wrap(*phase + dt);
        acc[0] += val * sanitize_sample(pan[0]);
        acc[1] += val * sanitize_sample(pan[1]);
    }
    acc
}

/// Evaluate one stereo frame of a `1..=MAX_UNISON` VCO bank with 2× polyphase-halfband
/// oversampled through-zero linear phase modulation (`FmIn` patched).
///
/// Upsamples `fm_cycles` cleanly via [`Halfband2x::upsample_mono`], evaluates every active
/// unison copy with exact signed instantaneous phase increment `half_dt + Δfm` at both
/// chronological half-steps (`even` at `t`, `odd` at `t + 0.5`), and decimates the stereo
/// sum via [`Halfband2x::downsample_stereo`] (`< 0.01 dB` passband ripple to `19 kHz`,
/// `> 40 dB` foldback sideband suppression).
#[inline]
pub fn step_vco_bank_fm_2x(
    params: VcoStepParams,
    os: &mut Halfband2x,
    phases: &mut [f64; MAX_UNISON],
    prev_fm_2x: &mut f64,
    unison_ratios: &[f64; MAX_UNISON],
    unison_pan: &[[f64; 2]; MAX_UNISON],
    fm_cycles: f64,
) -> [f64; 2] {
    let count = params.unison_count.clamp(1, MAX_UNISON);
    let sr = sanitize_sample_rate(params.sample_rate);
    let level = sanitize_sample(params.level);
    let fm_cycles = sanitize_sample(fm_cycles);
    let nyq_cap = sr * NYQUIST_SAFE_RATIO;
    let base_hz = sanitize_clamp(params.base_hz, 0.0, nyq_cap, 0.0);
    let prev_fm = sanitize_sample(*prev_fm_2x);
    let (fm_even, fm_odd) = os.upsample_mono(fm_cycles);
    let dfm0 = fm_even - prev_fm;
    let dfm1 = fm_odd - fm_even;
    *prev_fm_2x = fm_odd;

    let (even_out, odd_out) = if count == 1 {
        let half_dt = (base_hz / sr) * 0.5;
        let s0 = oscillator_sample(
            params.waveform,
            phase_wrap(phases[0] + fm_even),
            half_dt + dfm0,
            params.pw,
        ) * level;
        phases[0] = phase_wrap(phases[0] + half_dt);
        let s1 = oscillator_sample(
            params.waveform,
            phase_wrap(phases[0] + fm_odd),
            half_dt + dfm1,
            params.pw,
        ) * level;
        phases[0] = phase_wrap(phases[0] + half_dt);
        ([s0, s0], [s1, s1])
    } else {
        let mut acc0 = [0.0_f64; 2];
        let mut acc1 = [0.0_f64; 2];
        for ((phase, &ratio), &pan) in phases
            .iter_mut()
            .zip(unison_ratios)
            .zip(unison_pan)
            .take(count)
        {
            let ratio = sanitize_clamp(ratio, 0.0, f64::MAX, 0.0);
            let half_dt = ((base_hz * ratio).min(nyq_cap) / sr) * 0.5;
            let s0 = oscillator_sample(
                params.waveform,
                phase_wrap(*phase + fm_even),
                half_dt + dfm0,
                params.pw,
            ) * level;
            *phase = phase_wrap(*phase + half_dt);
            let s1 = oscillator_sample(
                params.waveform,
                phase_wrap(*phase + fm_odd),
                half_dt + dfm1,
                params.pw,
            ) * level;
            *phase = phase_wrap(*phase + half_dt);
            let pan_l = sanitize_sample(pan[0]);
            let pan_r = sanitize_sample(pan[1]);
            acc0[0] += s0 * pan_l;
            acc0[1] += s0 * pan_r;
            acc1[0] += s1 * pan_l;
            acc1[1] += s1 * pan_r;
        }
        (acc0, acc1)
    };
    os.downsample_stereo(even_out, odd_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a two-copy bank plays for some frames, and where each copy's phase ends,
    /// with or without phase modulation.
    fn bank(base_hz: f64, ratios: [f64; MAX_UNISON], modulated: bool) -> (Vec<u64>, [f64; 2]) {
        let mut phases = [0.1; MAX_UNISON];
        let pan = [[1.0, 1.0]; MAX_UNISON];
        let mut os = Halfband2x::new();
        let mut prev_fm = 0.0;
        let params = VcoStepParams {
            waveform: Waveform::Saw,
            unison_count: 2,
            base_hz,
            sample_rate: 48_000.0,
            pw: 0.5,
            level: 1.0,
        };
        let heard = (0..64)
            .flat_map(|_| {
                let y = if modulated {
                    step_vco_bank_fm_2x(
                        params,
                        &mut os,
                        &mut phases,
                        &mut prev_fm,
                        &ratios,
                        &pan,
                        0.0,
                    )
                } else {
                    step_vco_bank(params, &mut phases, &ratios, &pan)
                };
                y.map(f64::to_bits)
            })
            .collect();
        (heard, [phases[0], phases[1]])
    }

    #[test]
    fn a_frequency_past_the_highest_is_the_highest_and_one_with_no_number_is_still() {
        let highest = 48_000.0 * 0.45;
        for modulated in [false, true] {
            let top = bank(highest, [1.0; MAX_UNISON], modulated);
            for past in [highest * 2.0, f64::MAX, f64::INFINITY] {
                assert_eq!(bank(past, [1.0; MAX_UNISON], modulated), top, "{past}");
            }
            assert_ne!(bank(highest * 0.5, [1.0; MAX_UNISON], modulated), top);
            for still in [f64::NAN, f64::NEG_INFINITY, -220.0, 0.0] {
                let (heard, phases) = bank(still, [1.0; MAX_UNISON], modulated);
                assert_eq!(phases, [0.1, 0.1], "{still}");
                assert!(
                    heard.iter().all(|&y| f64::from_bits(y).is_finite()),
                    "{still}"
                );
            }
        }
    }

    #[test]
    fn a_unison_ratio_with_no_end_plays_as_the_largest_and_one_with_no_number_is_still() {
        for modulated in [false, true] {
            let ratios = |second: f64| {
                let mut ratios = [1.0; MAX_UNISON];
                ratios[1] = second;
                ratios
            };
            assert_eq!(
                bank(220.0, ratios(f64::INFINITY), modulated),
                bank(220.0, ratios(f64::MAX), modulated)
            );
            // As far as the highest frequency the rate holds, and no further.
            assert_eq!(
                bank(220.0, ratios(f64::MAX), modulated),
                bank(220.0, ratios(48_000.0 * 0.45 / 220.0), modulated)
            );
            // With no frequency, no ratio moves a copy, however large.
            assert_eq!(bank(0.0, ratios(f64::INFINITY), modulated).1, [0.1, 0.1]);
            for still in [f64::NAN, f64::NEG_INFINITY, -1.5, 0.0] {
                let (heard, phases) = bank(220.0, ratios(still), modulated);
                assert_ne!(phases[0], 0.1, "{still}");
                assert_eq!(phases[1], 0.1, "{still}");
                assert!(
                    heard.iter().all(|&y| f64::from_bits(y).is_finite()),
                    "{still}"
                );
            }
        }
    }

    #[test]
    fn a_clock_with_no_rate_stands_still() {
        for hz in [0.0, -3.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut clock = PhaseClock::default();
            clock.advance(100, 2.0, 48_000.0);
            let at = clock.phase();
            assert_eq!(clock.advance(48_000, hz, 48_000.0), 0, "{hz}");
            assert_eq!(clock.phase(), at, "{hz}");
        }
        let mut clock = PhaseClock::default();
        assert_eq!(clock.advance(48_000, 3.0, 48_000.0), 3);
        // The largest rate there is completes as many cycles as the count holds.
        let mut clock = PhaseClock::default();
        assert_eq!(clock.advance(1, f64::MAX, 48_000.0), u32::MAX);
        assert!((0.0..1.0).contains(&clock.phase()));
    }

    #[test]
    fn poly_blep_and_blamp_handle_signed_dt_symmetrically() {
        for &t in &[0.001, 0.01, 0.5, 0.99, 0.999] {
            let dt = 0.02;
            assert_eq!(poly_blep(t, dt), poly_blep(t, -dt));
            assert_eq!(poly_blamp(t, dt), poly_blamp(t, -dt));
        }
        assert_eq!(poly_blep(0.5, 0.01), 0.0);
        assert_eq!(poly_blep(0.005, 0.0), 0.0);
        assert!(poly_blep(0.005, -0.02) < 0.0);
        assert!(poly_blep(0.995, -0.02) > 0.0);
    }

    #[test]
    fn pulse_oscillator_is_dc_compensated_across_pulse_widths() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let freq = 200.0;
            let dt = freq / sr;
            let frames = (sr * 0.5) as usize; // exact integer cycles at 200 Hz
            for pw in [0.15, 0.5, 0.85] {
                let mut phase = 0.0;
                let mut sum = 0.0;
                for _ in 0..frames {
                    sum += oscillator_sample(Waveform::Pulse, phase, dt, pw);
                    phase = phase_wrap(phase + dt);
                }
                let dc = (sum / frames as f64).abs();
                assert!(dc < 0.01, "sr={sr} pw={pw}: dc={dc}");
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
            let gain = unison_gain_comp(count);
            let mut phases = [0.071, 0.223, 0.467, 0.823, 0.619];
            let mut energy = 0.0;
            for _ in 0..frames {
                let mut s = 0.0;
                for (i, off) in offsets.iter().take(count).enumerate() {
                    let dt = (base_hz * off.detune_ratio) / sr;
                    s += oscillator_sample(Waveform::Saw, phases[i], dt, 0.5) * gain;
                    phases[i] = phase_wrap(phases[i] + dt);
                }
                energy += s * s;
            }
            (energy / frames as f64).sqrt()
        };

        let rms1 = measure_rms(1, 0.0);
        let rms5 = measure_rms(5, 18.0);
        let diff_db = crate::level::lin_to_db(rms5 / rms1);
        assert!(
            diff_db.abs() < 1.0,
            "5 detuned unison voices should match 1-voice RMS within 1 dB: rms1={rms1:.4}, rms5={rms5:.4}, diff={diff_db:+.2} dB"
        );
    }

    #[test]
    fn triangle_aligns_with_sine_zero_crossing_phase_and_rounds_corners() {
        let dt = 0.01;
        // Ideal Triangle matches sin(2πφ) phase: 0°→0, 90°→+1, 180°→0, 270°→-1.
        assert!(ideal_waveform(Waveform::Triangle, 0.0, 0.5).abs() < 1e-12);
        assert!((ideal_waveform(Waveform::Triangle, 0.25, 0.5) - 1.0).abs() < 1e-12);
        assert!(ideal_waveform(Waveform::Triangle, 0.5, 0.5).abs() < 1e-12);
        assert!((ideal_waveform(Waveform::Triangle, 0.75, 0.5) + 1.0).abs() < 1e-12);

        // Bandlimited Triangle is click-free at zero crossings and PolyBLAMP-rounded at peaks/troughs.
        assert!(oscillator_sample(Waveform::Triangle, 0.0, dt, 0.5).abs() < 1e-12);
        assert!(oscillator_sample(Waveform::Triangle, 0.5, dt, 0.5).abs() < 1e-12);
        let peak = oscillator_sample(Waveform::Triangle, 0.25, dt, 0.5);
        let trough = oscillator_sample(Waveform::Triangle, 0.75, dt, 0.5);
        assert!(
            peak < 1.0 && peak > 0.98,
            "expected rounded peak, got {peak}"
        );
        assert!(
            trough > -1.0 && trough < -0.98,
            "expected rounded trough, got {trough}"
        );
        assert!((peak + trough).abs() < 1e-12);
    }

    #[test]
    fn through_zero_fm_2x_halfband_preserves_high_sidebands_and_crushes_foldback() {
        // 1. Bounded & finite across sample rates, discontinuous Saw carrier, and multi-voice unison.
        let offsets = unison_offsets(3, 12.0, 0.5);
        let mut ratios = [1.0; MAX_UNISON];
        let mut pan = [[1.0, 1.0]; MAX_UNISON];
        for i in 0..3 {
            ratios[i] = offsets[i].detune_ratio;
            pan[i] = offsets[i].pan;
        }
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let params = VcoStepParams {
                waveform: Waveform::Saw,
                unison_count: 3,
                base_hz: 440.0,
                sample_rate: sr,
                pw: 0.5,
                level: unison_gain_comp(3),
            };
            let mut os = Halfband2x::new();
            let mut phases = [0.0; MAX_UNISON];
            let mut prev_fm = 0.0;
            let depth = fm_depth_from_amount(0.85);
            for i in 0..2048 {
                let mod_sig = oscillator_sample(
                    Waveform::Pulse,
                    phase_wrap(i as f64 * 880.0 / sr),
                    880.0 / sr,
                    0.35,
                );
                let out = step_vco_bank_fm_2x(
                    params,
                    &mut os,
                    &mut phases,
                    &mut prev_fm,
                    &ratios,
                    &pan,
                    mod_sig * depth,
                );
                assert!(
                    out[0].is_finite() && out[0].abs() <= 3.5,
                    "sr={sr} i={i}: out[0]={}",
                    out[0]
                );
                assert!(
                    out[1].is_finite() && out[1].abs() <= 3.5,
                    "sr={sr} i={i}: out[1]={}",
                    out[1]
                );
            }
        }

        // 2. Analytical passband flatness + >35 dB foldback rejection vs 1x FM:
        //    6000 Hz Sine carrier modulated by 3700 Hz Sine at beta = 0.45 cycles (2.8274 rad):
        //    - True k=+3 passband sideband at 17100 Hz must match 1x within < 0.05 dB (boxcar droops -1.7 dB!).
        //    - Folded k=+7 alias (6000 + 7*3700 = 31900 -> 16100 Hz) must be crushed > 35 dB vs 1x!
        let sr = 48_000.0;
        let fc = 6_000.0;
        let fm = 3_700.0;
        let beta_cycles = 0.45;
        let warmup = 2_048;
        let measure = 8_192;
        let params = VcoStepParams {
            waveform: Waveform::Sine,
            unison_count: 1,
            base_hz: fc,
            sample_rate: sr,
            pw: 0.5,
            level: 1.0,
        };
        let mut os = Halfband2x::new();
        let mut phases_hb = [0.0; MAX_UNISON];
        let mut prev_fm = 0.0;
        let mut phase_1x = 0.0;
        let mut buf_hb = Vec::with_capacity(measure);
        let mut buf_1x = Vec::with_capacity(measure);
        for n in 0..(warmup + measure) {
            let mod_cycles = beta_cycles * (TAU * fm * n as f64 / sr).sin();
            let y_hb = step_vco_bank_fm_2x(
                params,
                &mut os,
                &mut phases_hb,
                &mut prev_fm,
                &ratios,
                &pan,
                mod_cycles,
            )[0];
            let y_1x = (TAU * (phase_1x + mod_cycles)).sin();
            phase_1x = phase_wrap(phase_1x + fc / sr);
            if n >= warmup {
                buf_hb.push(y_hb);
                buf_1x.push(y_1x);
            }
        }
        let dft_mag = |buf: &[f64], target_hz: f64| -> f64 {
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
        };
        let true_hb = dft_mag(&buf_hb, 17_100.0);
        let true_1x = dft_mag(&buf_1x, 17_100.0);
        let passband_err_db = crate::level::lin_to_db(true_hb / true_1x);
        assert!(
            passband_err_db.abs() < 0.05,
            "2x Halfband FM must preserve 17.1 kHz sideband flatly: err={passband_err_db:+.4} dB"
        );
        let alias_hb = dft_mag(&buf_hb, 16_100.0);
        let alias_1x = dft_mag(&buf_1x, 16_100.0);
        let reject_db = crate::level::lin_to_db((alias_hb + 1e-12) / alias_1x);
        assert!(
            reject_db < -35.0,
            "2x Halfband FM must crush 16.1 kHz foldback alias by >35 dB vs 1x: {reject_db:+.1} dB (hb={alias_hb:.6}, 1x={alias_1x:.6})"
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

        // What is not a number is no detune and no width.
        let nan_offsets = unison_offsets(5, f32::NAN, f32::NAN);
        for off in &nan_offsets[..5] {
            assert_eq!(off.detune_ratio, 1.0);
            assert_eq!(off.pan_pos, 0.0);
            assert_eq!(off.pan, [1.0, 1.0]);
        }
        // A width with no end is the widest there is.
        let widest = unison_offsets(5, 20.0, 1.0);
        let endless = unison_offsets(5, 20.0, f32::INFINITY);
        for (off, wide) in endless.iter().zip(&widest) {
            assert_eq!(off.pan, wide.pan);
        }

        // Exact parity with unison_voices == 1 when width == 0.0 in step_vco_bank.
        let sr = 48_000.0;
        let base_hz = 330.0;
        let single_params = VcoStepParams {
            waveform: Waveform::Saw,
            unison_count: 1,
            base_hz,
            sample_rate: sr,
            pw: 0.5,
            level: 1.0,
        };
        let unit_ratios = [1.0; MAX_UNISON];
        let unit_pan = [[1.0, 1.0]; MAX_UNISON];

        for count in 2..=MAX_UNISON {
            let offsets = unison_offsets(count, 0.0, 0.0);
            let mut ratios = [1.0; MAX_UNISON];
            let mut pan = [[1.0, 1.0]; MAX_UNISON];
            for i in 0..count {
                ratios[i] = offsets[i].detune_ratio;
                pan[i] = offsets[i].pan;
            }
            let multi_params = VcoStepParams {
                unison_count: count,
                level: 1.0 / count as f64,
                ..single_params
            };
            let mut p1 = [0.125; MAX_UNISON];
            let mut pm = [0.125; MAX_UNISON];
            for frame in 0..256 {
                let y1 = step_vco_bank(single_params, &mut p1, &unit_ratios, &unit_pan);
                let ym = step_vco_bank(multi_params, &mut pm, &ratios, &pan);
                assert_eq!(
                    ym[0], ym[1],
                    "count={count} frame={frame}: width=0 must keep L == R"
                );
                assert!(
                    (ym[0] - y1[0]).abs() < 1e-12 && (ym[1] - y1[1]).abs() < 1e-12,
                    "count={count} frame={frame}: width=0 unison drifted from single voice: ym={ym:?} vs y1={y1:?}"
                );
            }
        }
    }

    #[test]
    fn step_vco_bank_sanitizes_zero_negative_and_non_finite_sample_rates() {
        let ratios = [1.0, 1.01, f64::NAN, 1.0, 1.0, 1.0, 1.0];
        let pan = [[1.0, 1.0]; MAX_UNISON];
        for &bad_sr in &[0.0, -48_000.0, f64::NAN, f64::INFINITY] {
            for count in [1usize, 3] {
                let params = VcoStepParams {
                    waveform: Waveform::Saw,
                    unison_count: count,
                    base_hz: 440.0,
                    sample_rate: bad_sr,
                    pw: 0.5,
                    level: 1.0,
                };
                let mut phases = [0.25; MAX_UNISON];
                let out = step_vco_bank(params, &mut phases, &ratios, &pan);
                assert!(
                    out[0].is_finite() && out[1].is_finite(),
                    "step_vco_bank produced non-finite output for sr={bad_sr}, count={count}: {out:?}"
                );
                assert!(phases.iter().all(|p| p.is_finite()));

                let mut os = Halfband2x::default();
                let mut prev_fm = f64::NAN;
                let mut fm_phases = [0.25; MAX_UNISON];
                let fm_out = step_vco_bank_fm_2x(
                    params,
                    &mut os,
                    &mut fm_phases,
                    &mut prev_fm,
                    &ratios,
                    &pan,
                    f64::NAN,
                );
                assert!(
                    fm_out[0].is_finite() && fm_out[1].is_finite(),
                    "step_vco_bank_fm_2x produced non-finite output for sr={bad_sr}, count={count}: {fm_out:?}"
                );
                assert!(prev_fm.is_finite());
                assert!(fm_phases.iter().all(|p| p.is_finite()));
            }
        }
    }

    /// Each waveform at named points of its cycle, as `(phase, pulse width, value)`.
    const NAMED_POINTS: [(Waveform, f64, f64, f64); 17] = [
        (Waveform::Sine, 0.0, 0.5, 0.0),
        (Waveform::Sine, 0.25, 0.5, 1.0),
        (Waveform::Sine, 0.75, 0.5, -1.0),
        (Waveform::Triangle, 0.0, 0.5, 0.0),
        (Waveform::Triangle, 0.25, 0.5, 1.0),
        (Waveform::Triangle, 0.5, 0.5, 0.0),
        (Waveform::Triangle, 0.75, 0.5, -1.0),
        (Waveform::Saw, 0.0, 0.5, -1.0),
        (Waveform::Saw, 0.5, 0.5, 0.0),
        (Waveform::Saw, 0.75, 0.5, 0.5),
        // A pulse is high before its width and low from it on, about a level that
        // leaves it with no offset: a square swings a full step either side of nothing.
        (Waveform::Pulse, 0.0, 0.5, 1.0),
        (Waveform::Pulse, 0.49, 0.5, 1.0),
        (Waveform::Pulse, 0.5, 0.5, -1.0),
        (Waveform::Pulse, 0.99, 0.5, -1.0),
        // A quarter-wide pulse is high a quarter of its cycle, from half a step up.
        (Waveform::Pulse, 0.1, 0.25, 1.5),
        (Waveform::Pulse, 0.25, 0.25, -0.5),
        (Waveform::Pulse, 0.9, 0.25, -0.5),
    ];

    #[test]
    fn a_waveform_has_its_value_at_named_points_of_its_cycle_at_either_width() {
        for (waveform, phase, width, value) in NAMED_POINTS {
            let wide = ideal_waveform(waveform, phase, width);
            assert!(
                (wide - value).abs() < 1e-12,
                "{waveform:?} at {phase}: {wide}"
            );
            let narrow = ideal_waveform(waveform, phase as f32, width as f32);
            assert!(
                (f64::from(narrow) - value).abs() < 1e-6,
                "{waveform:?} at {phase}: {narrow}"
            );
            // A whole number of cycles on or back is the same point.
            for cycles in [-3.0, 1.0, 2.0] {
                let wide = ideal_waveform(waveform, phase + cycles, width);
                assert!(
                    (wide - value).abs() < 1e-12,
                    "{waveform:?} at {phase}+{cycles}"
                );
                let narrow = ideal_waveform(waveform, (phase + cycles) as f32, width as f32);
                assert!((f64::from(narrow) - value).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn a_wrapped_phase_is_from_zero_up_to_one_at_either_width() {
        for (phase, wrapped) in [
            (-2.75, 0.25),
            (-0.25, 0.75),
            (0.0, 0.0),
            (1.0, 0.0),
            (3.5, 0.5),
        ] {
            assert_eq!(phase_wrap(phase), wrapped);
            assert_eq!(phase_wrap(phase as f32), wrapped as f32);
        }
        // A hair under a whole cycle back is under one, however near.
        for hair in [1e-20, 1e-12, 1e-9] {
            let wide = phase_wrap(-hair);
            assert!((0.0..1.0).contains(&wide), "{hair}: {wide}");
            let narrow = phase_wrap(-hair as f32);
            assert!((0.0..1.0).contains(&narrow), "{hair}: {narrow}");
        }
        assert_eq!(phase_wrap(f64::NAN), 0.0);
        assert_eq!(phase_wrap(f32::INFINITY), 0.0);
    }

    #[test]
    fn a_pulse_is_from_two_hundredths_to_ninety_eight_hundredths_of_its_cycle_high() {
        // Past either end is that end, and one that is not a number is the narrowest.
        for phase in [0.01, 0.3, 0.6, 0.99] {
            for (given, held) in [
                (f64::INFINITY, 0.98),
                (1.0, 0.98),
                (0.99, 0.98),
                (f64::NEG_INFINITY, 0.02),
                (0.0, 0.02),
                (0.01, 0.02),
                (f64::NAN, 0.02),
            ] {
                assert_eq!(
                    ideal_waveform(Waveform::Pulse, phase, given),
                    ideal_waveform(Waveform::Pulse, phase, held),
                    "{phase} {given}"
                );
                assert_eq!(
                    oscillator_sample(Waveform::Pulse, phase, 0.01, given),
                    oscillator_sample(Waveform::Pulse, phase, 0.01, held),
                    "{phase} {given}"
                );
            }
        }
        // Within the range a width is the width asked for, up to each end of it.
        for (phase, inside, end) in [(0.022, 0.024, 0.02), (0.978, 0.976, 0.98)] {
            assert_ne!(
                ideal_waveform(Waveform::Pulse, phase, inside),
                ideal_waveform(Waveform::Pulse, phase, end)
            );
            assert_ne!(
                oscillator_sample(Waveform::Pulse, phase, 1e-4, inside),
                oscillator_sample(Waveform::Pulse, phase, 1e-4, end)
            );
        }
        assert_eq!(PULSE_WIDTH, 0.02..=0.98);
    }

    #[test]
    fn a_step_past_what_a_cycle_can_take_is_the_most_it_can() {
        for residual in [poly_blep, poly_blamp] {
            for phase in [0.0, 0.1, 0.3, 0.7, 0.95] {
                for endless in [f64::INFINITY, f64::NEG_INFINITY, 7.0, -7.0] {
                    assert_eq!(residual(phase, endless), residual(phase, 0.49));
                }
                assert_eq!(residual(phase, f64::NAN), 0.0);
            }
            assert_ne!(residual(0.1, 0.49), 0.0);
        }
    }
}
