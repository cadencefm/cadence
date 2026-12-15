//! Moving a value to where it is going over time: how long each kind of change takes,
//! one-pole coefficients, and the smoothers built on them.

use crate::finite::{sanitize_at_least, sanitize_clamp, sanitize_sample};
use crate::float::Float;
use crate::rate::sanitize_sample_rate;

/// Natural logarithm of `1000` (`ln(1000)`), yielding `-60 dB` (`1e-3`) attenuation at stage end.
pub const DECAY_LN_60DB: f64 = 6.907_755_278_982_137;
/// Natural logarithm of `100` (`ln(100)`), yielding 99% (`-40 dB`) settling at stage end.
pub const LN_100: f64 = 4.605_170_185_988_092;

/// How long a setting takes to reach where it is set, where nothing says otherwise: the
/// time constant, in milliseconds, of the one-pole glide it moves along. Short enough to
/// be heard as made at once, and long enough that the change does not click.
pub const GLIDE_MS: f32 = 4.0;

/// How long an effect takes to come into the path or leave it when its bypass is
/// changed: the time constant, in milliseconds, of the glide of its share of what is
/// heard. A bypass is a switch, so it is quicker than a setting's glide, what it leaves
/// being 60 dB down in about ten milliseconds, and still long enough not to click.
pub(crate) const BYPASS_FADE_MS: f32 = 1.5;

/// How quickly a level pressed down at once, as a duck presses a strip, follows the
/// curve it is pressed along: the time constant, in milliseconds, of the one-pole glide
/// it moves along. A press is meant to be heard at once, so it is quicker than a
/// setting's glide, and still long enough that it does not click.
pub const PRESS_MS: f32 = 1.0;

/// How long one thing takes to give way to another, in milliseconds, where both are
/// heard for a while along a raised cosine: a filter's mode, a drive's mode, a delay's
/// time, a reverb's size. Long enough that the change does not click, and short enough
/// to be heard as made at once.
pub(crate) const CROSS_MS: f64 = 10.0;

/// One-pole exponential step weight `alpha = 1 - exp(-1 / (tau * sr))` for time constant `ms` ms.
///
/// Used as `state += (target - state) * alpha`. Returns `1.0` (instant snap) when `ms <= 0.0`.
#[inline]
pub fn one_pole_coeff_ms(ms: f32, sample_rate: f64) -> f64 {
    let sr = sanitize_sample_rate(sample_rate);
    if !ms.is_finite() || ms <= 0.0 {
        return 1.0;
    }
    let tau_samples = f64::from(ms) * 0.001 * sr;
    (1.0 - (-1.0 / tau_samples).exp()).clamp(0.0, 1.0)
}

/// One-pole exponential decay multiplier `exp(-1 / (tau * sr))` for time constant `ms` ms.
///
/// Used as `state = decay * state + (1 - decay) * target`. Returns `0.0` when `ms <= 0.0`.
#[inline]
pub fn one_pole_decay_ms(ms: f32, sample_rate: f64) -> f64 {
    let sr = sanitize_sample_rate(sample_rate);
    if !ms.is_finite() || ms <= 0.0 {
        return 0.0;
    }
    let tau_samples = f64::from(ms) * 0.001 * sr;
    (-1.0 / tau_samples).exp().clamp(0.0, 1.0)
}

/// Exponential portamento/glide step coefficient settling 99% (`-40 dB`, `ln(100)`) in `ms` ms.
///
/// Used as `pitch += (target - pitch) * coeff`. Returns `1.0` (instant snap) when `ms <= 0.0`.
#[inline]
pub fn glide_coeff_ms(ms: f32, sample_rate: f64) -> f64 {
    let sr = sanitize_sample_rate(sample_rate);
    if !ms.is_finite() || ms <= 0.0 {
        return 1.0;
    }
    let frames = f64::from(ms) * 0.001 * sr;
    (1.0 - (-LN_100 / frames).exp()).clamp(0.0, 1.0)
}

/// The shortest time a decay to `-60 dB` takes, in milliseconds.
pub const SHORTEST_DECAY_MS: f64 = 0.1;

/// Per-sample exponential decay multiplier reaching `-60 dB` (`1e-3`) in `ms` milliseconds.
///
/// Used as `level *= coeff` (or `level = target + (level - target) * coeff`).
/// A time under [`SHORTEST_DECAY_MS`], or one that is not a number, is that shortest,
/// and the stage is at least one frame long at `sanitize_sample_rate(sr)`. A time with
/// no end never decays: the multiplier is one.
#[inline]
pub fn decay_coeff_60db_ms(ms: f64, sr: f64) -> f64 {
    let sr = sanitize_sample_rate(sr);
    let clamped_ms = if ms.is_nan() {
        SHORTEST_DECAY_MS
    } else {
        ms.max(SHORTEST_DECAY_MS)
    };
    let frames = (clamped_ms * 0.001 * sr).round().max(1.0);
    (-DECAY_LN_60DB / frames).exp()
}

/// Zero-allocation 1-pole exponential parameter smoother (`f64`).
#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    current: f64,
    target: f64,
    coeff: f64,
}

/// Moves `current` towards `target` by the share `coeff` of what is left, and lands on
/// the target exactly once it is within [`Float::SETTLED`] of it or a step would no
/// longer move it.
///
/// So a smoothed value never stalls short of where it is going, never lingers as a
/// subnormal on the way to zero, and reads the same every time once it has arrived.
#[inline]
pub fn smooth_step<F: Float>(current: &mut F, target: F, coeff: F) {
    let target = sanitize_sample(target);
    if *current == target {
        return;
    }
    let diff = target - *current;
    if !diff.is_finite() || diff.abs() <= F::SETTLED * target.abs().max(F::ONE) {
        *current = target;
        return;
    }
    let c = if coeff.is_finite() {
        coeff.clamp(F::ZERO, F::ONE)
    } else {
        F::ONE
    };
    let next = *current + diff * c;
    *current = if c > F::ZERO && next == *current {
        target
    } else {
        next
    };
}

impl Smoother {
    const SETTLE_EPS: f64 = f64::SETTLED;

    /// Create a smoother initialized at `initial` with time constant `time_ms` ms at `sample_rate`.
    #[inline]
    pub fn new(initial: f64, time_ms: f32, sample_rate: f64) -> Self {
        let init = sanitize_sample(initial);
        Self {
            current: init,
            target: init,
            coeff: one_pole_coeff_ms(time_ms, sample_rate),
        }
    }

    /// Snap both current and target values immediately (click-free init/reset).
    #[inline]
    pub fn snap(&mut self, value: f64) {
        let v = sanitize_sample(value);
        self.current = v;
        self.target = v;
    }

    /// Set a new target value to approach exponentially.
    #[inline]
    pub fn set_target(&mut self, value: f64) {
        self.target = sanitize_sample(value);
    }

    /// Read the configured target value.
    #[inline]
    pub fn target(&self) -> f64 {
        self.target
    }

    #[inline]
    fn settle_tol(&self) -> f64 {
        Self::SETTLE_EPS * self.target.abs().max(1.0)
    }

    /// Advance by one sample and return the smoothed value.
    #[allow(clippy::should_implement_trait)]
    #[inline]
    pub fn next(&mut self) -> f64 {
        if self.current == self.target {
            return self.current;
        }
        let diff = self.target - self.current;
        if diff.abs() <= self.settle_tol() {
            self.current = self.target;
        } else {
            let next = self.current + diff * self.coeff;
            self.current = if self.coeff > 0.0 && next == self.current {
                self.target
            } else {
                next
            };
        }
        self.current
    }

    /// Current smoothed value without advancing state.
    #[inline]
    pub fn current(&self) -> f64 {
        self.current
    }

    /// Whether the smoother has converged to its target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.target - self.current).abs() <= self.settle_tol()
    }

    /// Advance smoother state across `frames` silent or idle-bypassed samples.
    ///
    /// Costs O(1) once converged (`current == target`) and steps identically to
    /// `frames` calls to [`Smoother::next`] while slewing, stopping early upon
    /// settling to `target`.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        if self.current == self.target || frames == 0 {
            return;
        }
        for _ in 0..frames {
            self.next();
            if self.current == self.target {
                break;
            }
        }
    }
}

/// Zero-allocation 1-pole smoother operating in the natural-logarithm domain (`f64`).
///
/// Ideal for perceptual frequency and time parameters (Hz, ms) where exponential
/// glides move linearly in pitch/octaves. Clamps inputs to `[min_val, max_val]`
/// (with `min_val > 0.0`) before taking `ln()`, preventing `-Inf`/`NaN` states,
/// and caches the linear value so settled reads cost zero `exp()` calls. Once it has
/// arrived it is exactly the value it was set to.
#[derive(Clone, Copy, Debug)]
pub struct LogSmoother {
    current_log: f64,
    target_log: f64,
    current_val: f64,
    /// The value it was set to, held to its range.
    target_val: f64,
    min_val: f64,
    max_val: f64,
}

impl LogSmoother {
    const SETTLE_EPS: f64 = f64::SETTLED;

    /// Create a log-domain smoother with lower bound `min_val > 0` and no upper cap.
    #[inline]
    pub fn new(initial: f64, min_val: f64) -> Self {
        Self::new_clamped(initial, min_val, f64::INFINITY)
    }

    /// Create a log-domain smoother clamped strictly inside `[min_val, max_val]`.
    #[inline]
    pub fn new_clamped(initial: f64, min_val: f64, max_val: f64) -> Self {
        let min_v = sanitize_at_least(min_val, f64::MIN_POSITIVE);
        let max_v = if max_val.is_nan() {
            f64::INFINITY
        } else {
            max_val.max(min_v)
        };
        let mut s = Self {
            current_log: 0.0,
            target_log: 0.0,
            current_val: min_v,
            target_val: min_v,
            min_val: min_v,
            max_val: max_v,
        };
        s.snap(initial);
        s
    }

    /// A value held to its range, by [`sanitize_clamp`] where it has a top and by
    /// [`sanitize_at_least`] where it has none; one that is not a number is the lowest.
    #[inline]
    fn clamp_val(&self, value: f64) -> f64 {
        if self.max_val.is_finite() {
            sanitize_clamp(value, self.min_val, self.max_val, self.min_val)
        } else {
            sanitize_at_least(value, self.min_val)
        }
    }

    /// Set a new target value (linear domain) to approach exponentially in log space.
    #[inline]
    pub fn set_target(&mut self, value: f64) {
        self.target_val = self.clamp_val(value);
        self.target_log = self.target_val.ln();
    }

    /// Snap both current and target values immediately (click-free init/reset).
    #[inline]
    pub fn snap(&mut self, value: f64) {
        let clamped = self.clamp_val(value);
        let lg = clamped.ln();
        self.current_log = lg;
        self.target_log = lg;
        self.current_val = clamped;
        self.target_val = clamped;
    }

    /// Snap current state directly to the already-configured target without recomputing `ln()`.
    #[inline]
    pub fn snap_to_target(&mut self) {
        if self.current_log != self.target_log {
            self.current_log = self.target_log;
            self.current_val = self.target_val;
        }
    }

    /// Advance by one sample using one-pole step coefficient `coeff` (`0.0..=1.0`)
    /// and return the current linear-domain value.
    #[inline]
    pub fn step(&mut self, coeff: f64) -> f64 {
        if self.current_log == self.target_log {
            return self.current_val;
        }
        let diff = self.target_log - self.current_log;
        let tol = Self::SETTLE_EPS * self.target_log.abs().max(1.0);
        if diff.abs() <= tol {
            self.current_log = self.target_log;
        } else {
            let c = if coeff.is_finite() {
                coeff.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let next = self.current_log + diff * c;
            self.current_log = if c > 0.0 && next == self.current_log {
                self.target_log
            } else {
                next
            };
        }
        self.current_val = self.at_log();
        self.current_val
    }

    /// The linear value where it is: exactly the value it was set to once there.
    #[inline]
    fn at_log(&self) -> f64 {
        if self.current_log == self.target_log {
            self.target_val
        } else {
            self.current_log.exp()
        }
    }

    /// Current linear-domain smoothed value without advancing state.
    #[inline]
    pub const fn current(&self) -> f64 {
        self.current_val
    }

    /// Configured target value in the linear domain.
    #[inline]
    pub fn target(&self) -> f64 {
        self.target_val
    }

    /// Whether the smoother has converged to its target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.target_log - self.current_log).abs()
            <= Self::SETTLE_EPS * self.target_log.abs().max(1.0)
    }

    /// Advance smoother state across `frames` silent or idle-bypassed samples.
    ///
    /// Costs O(1) once converged (`current_log == target_log`) and refreshes
    /// `current_val` with a single `exp()` after advancing `current_log` identically
    /// to `frames` calls to [`LogSmoother::step`].
    #[inline]
    pub fn advance_silent(&mut self, coeff: f64, frames: usize) {
        if self.current_log == self.target_log || frames == 0 {
            return;
        }
        let tol = Self::SETTLE_EPS * self.target_log.abs().max(1.0);
        let c = if coeff.is_finite() {
            coeff.clamp(0.0, 1.0)
        } else {
            1.0
        };
        for _ in 0..frames {
            let diff = self.target_log - self.current_log;
            if diff.abs() <= tol {
                self.current_log = self.target_log;
                break;
            }
            let next = self.current_log + diff * c;
            if c > 0.0 && next == self.current_log {
                self.current_log = self.target_log;
                break;
            }
            self.current_log = next;
        }
        self.current_val = self.at_log();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effects_mix_glides_in_the_one_glide_time() {
        use crate::chorus::{Chorus, ChorusPatch};
        use crate::delay::{Delay, DelayMode, DelayPatch};
        use crate::reverb::{Reverb, ReverbPatch};
        use crate::tempo::Bpm;

        const RATE: f64 = 48_000.0;
        // Each effect, set to `mix`, and given a frame of a steady level before what it
        // makes of it can be heard, so all that is heard is the dry part of the mix.
        type Effect = Box<dyn FnMut(Option<f32>) -> f32>;
        let chorus: Effect = {
            let mut chorus = Chorus::new(RATE);
            Box::new(move |mix| {
                if let Some(mix) = mix {
                    let patch = ChorusPatch {
                        depth: 0.0,
                        mix,
                        ..ChorusPatch::default()
                    };
                    chorus.set_parameters(patch);
                }
                chorus.process([1.0, 1.0], false)[0]
            })
        };
        let delay: Effect = {
            let mut delay = Delay::new(RATE);
            Box::new(move |mix| {
                if let Some(mix) = mix {
                    let patch = DelayPatch {
                        mode: DelayMode::Stereo,
                        steps: 1.0,
                        mix,
                        ..DelayPatch::default()
                    };
                    delay.set_parameters(patch, Bpm::clamped(120.0));
                }
                delay.process([1.0, 1.0], false)[0]
            })
        };
        let reverb: Effect = {
            let mut reverb = Reverb::new(RATE);
            Box::new(move |mix| {
                if let Some(mix) = mix {
                    let patch = ReverbPatch {
                        predelay_ms: 120.0,
                        mix,
                        ..ReverbPatch::default()
                    };
                    reverb.set_parameters(patch);
                }
                reverb.process([1.0, 1.0], false)[0]
            })
        };
        // The time constant of a glide, four milliseconds, in frames at 48 kHz.
        let constant = 192;
        for (name, mut effect) in [("chorus", chorus), ("delay", delay), ("reverb", reverb)] {
            assert_eq!(effect(Some(0.2)), 0.8, "{name}");
            // The frame it is set on is the first of the glide, and this the last.
            effect(Some(0.8));
            for _ in 2..constant {
                effect(None);
            }
            let mix = 1.0 - f64::from(effect(None));
            // After one time constant, what is left of the way is a share of 1/e.
            let left = (mix - 0.8) / (0.2 - 0.8);
            assert!(
                (left - (-1.0_f64).exp()).abs() < 1e-3,
                "{name}: {left} of the way left"
            );
        }
    }

    #[test]
    fn smoother_converges_with_sample_rate_invariant_time_constant() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let mut sm = Smoother::new(0.0, 10.0, sr);
            assert!(sm.is_settled());
            sm.set_target(1.0);
            assert!(!sm.is_settled());
            let tau_samples = (0.010 * sr).round() as usize;
            let mut val = 0.0;
            for _ in 0..tau_samples {
                val = sm.next();
            }
            // After 1 time constant, exponential step reaches 1 - 1/e ~= 0.6321.
            let expected = 1.0 - (-1.0_f64).exp();
            assert!(
                (val - expected).abs() < 0.005,
                "sr={sr}: val={val}, expected={expected}"
            );
            // After 30 time constants it settles completely.
            for _ in 0..(tau_samples * 30) {
                sm.next();
            }
            assert!(sm.is_settled());
            assert_eq!(sm.current(), 1.0);

            sm.snap(0.25);
            assert!(sm.is_settled());
            assert_eq!(sm.current(), 0.25);
        }
    }

    #[test]
    fn decay_coeff_60db_reaches_minus_60db_and_clamps_invalid_inputs() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for ms in [3.5, 10.0, 120.0] {
                let coeff = decay_coeff_60db_ms(ms, sr);
                assert!(
                    coeff > 0.0 && coeff < 1.0,
                    "ms={ms}, sr={sr}, coeff={coeff}"
                );
                let frames = (ms * 0.001 * sr).round().max(1.0) as i32;
                let end_level = coeff.powi(frames);
                assert!(
                    (end_level - 1e-3).abs() < 1e-12,
                    "ms={ms}, sr={sr}: expected 1e-3 (-60 dB), got {end_level}"
                );
            }
        }
        // A time under a tenth of a millisecond, or one that is not a number, is a tenth
        // of a millisecond; a time with no end never decays; a rate that is not a number
        // is 48 kHz.
        let min_48k = decay_coeff_60db_ms(SHORTEST_DECAY_MS, 48_000.0);
        assert_eq!(decay_coeff_60db_ms(f64::NEG_INFINITY, 48_000.0), min_48k);
        assert_eq!(decay_coeff_60db_ms(f64::INFINITY, 48_000.0), 1.0);
        assert_eq!(decay_coeff_60db_ms(0.0, 48_000.0), min_48k);
        assert_eq!(decay_coeff_60db_ms(-5.0, 48_000.0), min_48k);
        assert_eq!(decay_coeff_60db_ms(f64::NAN, 48_000.0), min_48k);
        assert_eq!(
            decay_coeff_60db_ms(10.0, f64::NAN),
            decay_coeff_60db_ms(10.0, 48_000.0)
        );
    }

    #[test]
    fn log_smoother_glides_geometrically_clamps_bounds_and_settles() {
        let mut sm = LogSmoother::new_clamped(100.0, 20.0, 10_000.0);
        assert!(sm.is_settled());
        assert_eq!(sm.current(), 100.0);

        // Moving 50% of the way in log-space from 100 Hz to 10_000 Hz lands on geometric mean 1_000 Hz.
        sm.set_target(10_000.0);
        assert!(!sm.is_settled());
        let mid = sm.step(0.5);
        assert!(
            (mid - 1_000.0).abs() < 1e-9,
            "expected geometric mean 1000.0, got {mid}"
        );
        assert_eq!(sm.current(), mid);

        // Converges cleanly to target.
        let coeff = one_pole_coeff_ms(5.0, 48_000.0);
        for _ in 0..20_000 {
            sm.step(coeff);
        }
        assert!(sm.is_settled());
        assert!((sm.current() - 10_000.0).abs() < 1e-6);

        // Enforces min/max clamps and NaN safety.
        sm.snap(1.0);
        assert_eq!(sm.current(), 20.0);
        sm.set_target(50_000.0);
        sm.snap_to_target();
        assert!((sm.current() - 10_000.0).abs() < 1e-9);
        sm.snap(f64::NAN);
        assert_eq!(sm.current(), 20.0);
    }

    #[test]
    fn smoothers_settle_cleanly_without_subnormal_or_ulp_stalls() {
        // Smoother targeting high-magnitude values (e.g. 18 kHz) settles cleanly across sample rates.
        for sr in [44_100.0_f64, 48_000.0, 192_000.0] {
            let mut sm = Smoother::new(600.0, 4.0, sr);
            sm.set_target(18_000.0);
            let max_frames = (sr * 0.25) as usize;
            for _ in 0..max_frames {
                sm.next();
            }
            assert!(
                sm.is_settled() && sm.current() == 18_000.0,
                "Smoother stalled at sr={sr}: current={} target={}",
                sm.current(),
                sm.target()
            );
        }

        // LogSmoother settles cleanly even at 384 kHz.
        let mut lsm = LogSmoother::new_clamped(600.0, 20.0, 20_000.0);
        lsm.set_target(18_000.0);
        let coeff_384 = one_pole_coeff_ms(5.0, 384_000.0);
        for _ in 0..(384_000 / 2) {
            lsm.step(coeff_384);
        }
        assert!(lsm.is_settled());

        // smooth_step snaps cleanly to 0.0 (no subnormal tail) and 1.0 (no ULP stall).
        for sr in [48_000.0_f64, 192_000.0] {
            let s64 = one_pole_coeff_ms(5.0, sr);
            let s32 = s64 as f32;
            let frames = (sr * 0.2) as usize;

            let mut to_zero = 1.0_f32;
            for _ in 0..frames {
                smooth_step(&mut to_zero, 0.0, s32);
            }
            assert_eq!(to_zero, 0.0, "smooth_step stalled toward 0 at sr={sr}");

            let mut to_one = 0.5_f32;
            for _ in 0..frames {
                smooth_step(&mut to_one, 1.0, s32);
            }
            assert_eq!(to_one, 1.0, "smooth_step stalled toward 1 at sr={sr}");

            let mut d_zero = 1.0_f64;
            let mut d_hi = 600.0_f64;
            for _ in 0..frames {
                smooth_step(&mut d_zero, 0.0, s64);
                smooth_step(&mut d_hi, 18_000.0, s64);
            }
            assert_eq!(d_zero, 0.0, "smooth_step stalled toward 0 at sr={sr}");
            assert_eq!(
                d_hi, 18_000.0,
                "smooth_step stalled toward 18000 at sr={sr}"
            );
        }
    }

    #[test]
    fn a_log_smoother_glided_to_a_value_arrives_at_exactly_that_value() {
        for value in [20_000.0, 18_000.0, 19.999, 0.37, 1e6, 440.0] {
            let mut stepped = LogSmoother::new(1.0, 1e-3);
            stepped.set_target(value);
            let mut silent = stepped;
            // A glide of a hundredth a frame is there well within ten thousand frames.
            let mut frames = 0;
            while !stepped.is_settled() || stepped.current() != stepped.target() {
                stepped.step(0.01);
                frames += 1;
                assert!(frames < 10_000, "{value}: {}", stepped.current());
            }
            assert_eq!(stepped.current().to_bits(), f64::to_bits(value), "{value}");
            assert_eq!(stepped.target().to_bits(), f64::to_bits(value), "{value}");
            silent.advance_silent(0.01, 1_000_000);
            assert_eq!(silent.current().to_bits(), f64::to_bits(value), "{value}");
            let mut snapped = LogSmoother::new(1.0, 1e-3);
            snapped.set_target(value);
            snapped.snap_to_target();
            assert_eq!(snapped.current().to_bits(), f64::to_bits(value), "{value}");
        }
    }

    #[test]
    fn a_log_smoother_set_past_an_end_goes_to_that_end() {
        let at = |smoother: &mut LogSmoother, value: f64| {
            smoother.snap(value);
            smoother.current()
        };
        let mut capped = LogSmoother::new_clamped(1_000.0, 20.0, 20_000.0);
        assert_eq!(at(&mut capped, f64::INFINITY), 20_000.0);
        assert_eq!(at(&mut capped, 1e30), 20_000.0);
        assert_eq!(at(&mut capped, f64::NEG_INFINITY), 20.0);
        assert_eq!(at(&mut capped, -3.0), 20.0);
        assert_eq!(at(&mut capped, f64::NAN), 20.0);
        // With no top, there is no end to go to, and what has none is the lowest.
        let mut open = LogSmoother::new(1_000.0, 20.0);
        assert_eq!(at(&mut open, 1e30), 1e30);
        assert_eq!(at(&mut open, f64::MAX), f64::MAX);
        assert_eq!(at(&mut open, f64::INFINITY), 20.0);
        assert_eq!(at(&mut open, f64::NAN), 20.0);
        assert_eq!(at(&mut open, 3.0), 20.0);
    }

    #[test]
    fn a_log_smoothers_lowest_under_nothing_with_no_end_or_no_number_is_the_least_above_nothing() {
        for lowest in [0.0, -3.0, f64::NEG_INFINITY, f64::INFINITY, f64::NAN] {
            let mut smoother = LogSmoother::new(1.0, lowest);
            assert_eq!(smoother.current(), 1.0, "{lowest}");
            smoother.snap(0.0);
            assert_eq!(smoother.current(), f64::MIN_POSITIVE, "{lowest}");
        }
        let mut largest = LogSmoother::new(1.0, f64::MAX);
        assert_eq!(largest.current(), f64::MAX);
        largest.snap(f64::INFINITY);
        assert_eq!(largest.current(), f64::MAX);
    }
}
