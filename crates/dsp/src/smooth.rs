//! Moving a value to where it is going over time: how long each kind of change takes,
//! one-pole coefficients, and the smoothers built on them.

use crate::finite::{sanitize_at_least, sanitize_clamp, sanitize_sample};
use crate::float::Float;
use crate::rate::sanitize_sample_rate;
use std::num::NonZeroUsize;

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

/// How a smoothed parameter moves toward a new target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Approach exponentially along the one-pole time constant ([`GLIDE_MS`]).
    Glide,
    /// Move in a straight line (linear or log-linear) from the current value to the
    /// target, landing exact on the target on the final frame.
    Ramp(NonZeroUsize),
}

/// Per-frame linear increment from `from` to `to` over `frames` samples, guarding
/// against overflow on huge finite endpoints.
#[inline]
pub(crate) fn ramp_delta<F: Float>(from: F, to: F, frames: usize) -> F {
    if frames <= 1 {
        return F::ZERO;
    }
    let diff = to - from;
    if diff.is_finite() {
        diff / F::of(frames as f64)
    } else {
        let half = F::of(0.5);
        (to * half - from * half) * F::of(2.0 / frames as f64)
    }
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
    let c = if coeff.is_finite() {
        coeff.clamp(F::ZERO, F::ONE)
    } else {
        F::ONE
    };
    let diff = target - *current;
    if !diff.is_finite() {
        if c >= F::ONE {
            *current = target;
            return;
        }
        let half = F::of(0.5);
        let step = (target * half - *current * half) * c;
        let next = (*current + step) + step;
        *current = if c > F::ZERO && next == *current {
            target
        } else {
            next
        };
        return;
    }
    if diff.abs() <= F::SETTLED * target.abs().max(F::ONE) {
        *current = target;
        return;
    }
    let next = *current + diff * c;
    *current = if c > F::ZERO && next == *current {
        target
    } else {
        next
    };
}

/// Zero-allocation parameter smoother (`f32` or `f64`) supporting both one-pole
/// exponential glides ([`Pace::Glide`]) and exact straight ramps ([`Pace::Ramp`]).
///
/// The one-pole step coefficient is supplied to [`Self::step`] so many parameters
/// sharing one glide time need not each store a copy of it.
#[derive(Clone, Copy, Debug)]
pub struct Smooth<F: Float> {
    current: F,
    target: F,
    ramp_step: F,
    ramp_remaining: usize,
}

impl<F: Float> Smooth<F> {
    /// A settled smoother resting at zero.
    pub const ZERO: Self = Self {
        current: F::ZERO,
        target: F::ZERO,
        ramp_step: F::ZERO,
        ramp_remaining: 0,
    };

    /// Create a smoother settled at `initial`.
    #[inline]
    pub fn new(initial: F) -> Self {
        let init = sanitize_sample(initial);
        Self {
            current: init,
            target: init,
            ramp_step: F::ZERO,
            ramp_remaining: 0,
        }
    }

    /// Snap both current and target values immediately, cancelling any active ramp.
    #[inline]
    pub fn snap(&mut self, value: F) {
        let v = sanitize_sample(value);
        self.current = v;
        self.target = v;
        self.ramp_step = F::ZERO;
        self.ramp_remaining = 0;
    }

    /// Snap current directly to the already-configured target, cancelling any active ramp.
    #[inline]
    pub fn snap_to_target(&mut self) {
        self.current = self.target;
        self.ramp_step = F::ZERO;
        self.ramp_remaining = 0;
    }

    /// Set a new target value to approach exponentially ([`Pace::Glide`]).
    #[inline]
    pub fn set_target(&mut self, value: F) {
        self.aim(value, Pace::Glide);
    }

    /// Aim toward `value` at `pace`.
    ///
    /// On [`Pace::Ramp`], an unchanged target leaves any in-progress glide or ramp
    /// undisturbed; a changed target arms an exact straight ramp from the current
    /// value, landing bit-for-bit on the target on the final sample.
    #[inline]
    pub fn aim(&mut self, value: F, pace: Pace) {
        let target = sanitize_sample(value);
        match pace {
            Pace::Glide => {
                self.target = target;
                self.ramp_step = F::ZERO;
                self.ramp_remaining = 0;
            }
            Pace::Ramp(frames) => {
                if target == self.target {
                    return;
                }
                self.target = target;
                if target == self.current {
                    self.ramp_step = F::ZERO;
                    self.ramp_remaining = 0;
                    return;
                }
                let n = frames.get();
                self.ramp_step = ramp_delta(self.current, target, n);
                self.ramp_remaining = n;
            }
        }
    }

    /// Advance by one sample (using `coeff` when gliding) and return the new value.
    #[inline]
    pub fn step(&mut self, coeff: F) -> F {
        if self.ramp_remaining == 0 {
            if self.current != self.target {
                smooth_step(&mut self.current, self.target, coeff);
            }
            return self.current;
        }
        self.ramp_remaining -= 1;
        if self.ramp_remaining == 0 {
            self.current = self.target;
            self.ramp_step = F::ZERO;
        } else {
            self.current = self.current + self.ramp_step;
        }
        self.current
    }

    /// Current smoothed value without advancing state.
    #[inline]
    pub const fn current(&self) -> F {
        self.current
    }

    /// Configured target value.
    #[inline]
    pub const fn target(&self) -> F {
        self.target
    }

    /// Whether no ramp is active and the current value has reached its target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        self.ramp_remaining == 0 && self.current == self.target
    }

    /// Advance across `frames` silent samples: O(1) for active ramps and settled state.
    #[inline]
    pub fn advance_silent(&mut self, coeff: F, frames: usize) {
        if frames == 0 {
            return;
        }
        if self.ramp_remaining > 0 {
            if frames >= self.ramp_remaining {
                self.current = self.target;
                self.ramp_step = F::ZERO;
                self.ramp_remaining = 0;
            } else {
                self.ramp_remaining -= frames;
                let delta = self.ramp_step * F::of(frames as f64);
                let next = self.current + delta;
                if delta.is_finite() && next.is_finite() {
                    self.current = next;
                } else {
                    let half = frames / 2;
                    let a = self.ramp_step * F::of(half as f64);
                    let b = self.ramp_step * F::of((frames - half) as f64);
                    self.current = (self.current + a) + b;
                }
            }
            return;
        }
        if self.current == self.target {
            return;
        }
        for _ in 0..frames {
            smooth_step(&mut self.current, self.target, coeff);
            if self.current == self.target {
                break;
            }
        }
    }
}

/// Zero-allocation parameter smoother (`f64`) supporting both 1-pole exponential glides
/// and exact straight ramps.
#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    inner: Smooth<f64>,
    coeff: f64,
}

impl Smoother {
    const SETTLE_EPS: f64 = f64::SETTLED;

    /// Create a smoother initialized at `initial` with time constant `time_ms` ms at `sample_rate`.
    #[inline]
    pub fn new(initial: f64, time_ms: f32, sample_rate: f64) -> Self {
        Self {
            inner: Smooth::new(initial),
            coeff: one_pole_coeff_ms(time_ms, sample_rate),
        }
    }

    /// Snap both current and target values immediately (click-free init/reset).
    #[inline]
    pub fn snap(&mut self, value: f64) {
        self.inner.snap(value);
    }

    /// Set a new target value to approach exponentially ([`Pace::Glide`]).
    #[inline]
    pub fn set_target(&mut self, value: f64) {
        self.aim(value, Pace::Glide);
    }

    /// Aim toward `value` at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    #[inline]
    pub fn aim(&mut self, value: f64, pace: Pace) {
        self.inner.aim(value, pace);
    }

    /// Read the configured target value.
    #[inline]
    pub fn target(&self) -> f64 {
        self.inner.target()
    }

    #[inline]
    fn settle_tol(&self) -> f64 {
        Self::SETTLE_EPS * self.inner.target().abs().max(1.0)
    }

    /// Advance by one sample and return the smoothed value.
    #[allow(clippy::should_implement_trait)]
    #[inline]
    pub fn next(&mut self) -> f64 {
        self.inner.step(self.coeff)
    }

    /// Current smoothed value without advancing state.
    #[inline]
    pub fn current(&self) -> f64 {
        self.inner.current()
    }

    /// Whether no ramp is active and the smoother has converged to its target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        self.inner.ramp_remaining == 0
            && (self.inner.target() - self.inner.current()).abs() <= self.settle_tol()
    }

    /// Advance smoother state across `frames` silent or idle-bypassed samples.
    ///
    /// Costs O(1) for active ramps and once converged (`current == target`), and steps
    /// identically to `frames` calls to [`Smoother::next`] while gliding, stopping early
    /// upon settling to `target`.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        self.inner.advance_silent(self.coeff, frames);
    }
}

/// Zero-allocation smoother operating in the natural-logarithm domain (`f64`), supporting
/// both one-pole exponential glides and exact log-linear straight ramps.
///
/// Ideal for perceptual frequency and time parameters (Hz, ms) where glides and ramps
/// move linearly in pitch/octaves. Clamps inputs to `[min_val, max_val]`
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
    ramp_step_log: f64,
    ramp_remaining: usize,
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
            ramp_step_log: 0.0,
            ramp_remaining: 0,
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
        self.aim(value, Pace::Glide);
    }

    /// Aim toward `value` (linear domain) at `pace` ([`Pace::Glide`] or [`Pace::Ramp`]).
    ///
    /// On [`Pace::Ramp`], an unchanged clamped target leaves any in-progress glide or ramp
    /// undisturbed; a changed target arms an exact log-linear ramp from the current log
    /// position, landing bit-for-bit on the clamped target value on the final sample.
    #[inline]
    pub fn aim(&mut self, value: f64, pace: Pace) {
        let clamped = self.clamp_val(value);
        match pace {
            Pace::Glide => {
                self.target_val = clamped;
                self.target_log = clamped.ln();
                self.ramp_step_log = 0.0;
                self.ramp_remaining = 0;
            }
            Pace::Ramp(frames) => {
                if clamped == self.target_val {
                    return;
                }
                self.target_val = clamped;
                self.target_log = clamped.ln();
                if self.target_log == self.current_log {
                    self.current_val = self.target_val;
                    self.ramp_step_log = 0.0;
                    self.ramp_remaining = 0;
                    return;
                }
                let n = frames.get();
                self.ramp_step_log = ramp_delta(self.current_log, self.target_log, n);
                self.ramp_remaining = n;
            }
        }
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
        self.ramp_step_log = 0.0;
        self.ramp_remaining = 0;
    }

    /// Snap current state directly to the already-configured target without recomputing `ln()`.
    #[inline]
    pub fn snap_to_target(&mut self) {
        self.ramp_step_log = 0.0;
        self.ramp_remaining = 0;
        if self.current_log != self.target_log {
            self.current_log = self.target_log;
            self.current_val = self.target_val;
        }
    }

    /// Advance by one sample (using one-pole step coefficient `coeff` in `0.0..=1.0`
    /// when gliding) and return the current linear-domain value.
    #[inline]
    pub fn step(&mut self, coeff: f64) -> f64 {
        if self.ramp_remaining > 0 {
            self.ramp_remaining -= 1;
            if self.ramp_remaining == 0 {
                self.current_log = self.target_log;
                self.current_val = self.target_val;
                self.ramp_step_log = 0.0;
            } else {
                self.current_log += self.ramp_step_log;
                self.current_val = self.at_log();
            }
            return self.current_val;
        }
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

    /// Whether no ramp is active and the smoother has converged to its target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        self.ramp_remaining == 0
            && (self.target_log - self.current_log).abs()
                <= Self::SETTLE_EPS * self.target_log.abs().max(1.0)
    }

    /// Advance smoother state across `frames` silent or idle-bypassed samples.
    ///
    /// Costs O(1) for active ramps and once converged (`current_log == target_log`), and
    /// refreshes `current_val` with a single `exp()` after advancing `current_log`
    /// identically to `frames` calls to [`LogSmoother::step`].
    #[inline]
    pub fn advance_silent(&mut self, coeff: f64, frames: usize) {
        if frames == 0 {
            return;
        }
        if self.ramp_remaining > 0 {
            if frames >= self.ramp_remaining {
                self.current_log = self.target_log;
                self.current_val = self.target_val;
                self.ramp_step_log = 0.0;
                self.ramp_remaining = 0;
            } else {
                self.ramp_remaining -= frames;
                self.current_log += self.ramp_step_log * frames as f64;
                self.current_val = self.at_log();
            }
            return;
        }
        if self.current_log == self.target_log {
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

    #[test]
    fn smoother_ramp_steps_linearly_and_lands_exact_on_the_final_frame() {
        let mut sm = Smoother::new(0.25, GLIDE_MS, 48_000.0);
        let span = NonZeroUsize::new(64).unwrap();
        sm.aim(0.89, Pace::Ramp(span));
        assert!(!sm.is_settled());

        for frame in 1..=64 {
            let v = sm.next();
            let expected = 0.25 + (0.89 - 0.25) * (frame as f64 / 64.0);
            assert!(
                (v - expected).abs() < 1e-12,
                "frame {frame}: got {v}, expected {expected}"
            );
            if frame < 64 {
                assert!(!sm.is_settled(), "settled prematurely at frame {frame}");
            }
        }
        assert!(sm.is_settled());
        assert_eq!(sm.current().to_bits(), 0.89_f64.to_bits());

        // Single-frame ramp lands bit-for-bit on the first sample.
        sm.aim(0.125, Pace::Ramp(NonZeroUsize::new(1).unwrap()));
        assert!(!sm.is_settled());
        assert_eq!(sm.next().to_bits(), 0.125_f64.to_bits());
        assert!(sm.is_settled());
    }

    #[test]
    fn smoother_ramp_advance_silent_matches_stepping_and_survives_extreme_endpoints() {
        let span = NonZeroUsize::new(64).unwrap();
        let mut stepped = Smoother::new(0.1, GLIDE_MS, 48_000.0);
        stepped.aim(0.9, Pace::Ramp(span));
        let mut silent = stepped;

        for _ in 0..23 {
            stepped.next();
        }
        silent.advance_silent(23);
        assert!(!silent.is_settled());
        assert!((stepped.current() - silent.current()).abs() < 1e-12);

        for _ in 23..64 {
            stepped.next();
        }
        silent.advance_silent(41);
        assert!(silent.is_settled());
        assert_eq!(silent.current().to_bits(), 0.9_f64.to_bits());
        assert_eq!(stepped.current().to_bits(), 0.9_f64.to_bits());

        // Extreme finite endpoints spanning more than f64::MAX must never overflow.
        let mut wide = Smoother::new(-f64::MAX, GLIDE_MS, 48_000.0);
        wide.aim(f64::MAX, Pace::Ramp(NonZeroUsize::new(4).unwrap()));
        let mut wide_silent = wide;
        for _ in 0..3 {
            assert!(wide.next().is_finite());
        }
        wide_silent.advance_silent(3);
        assert!(wide_silent.current().is_finite());
        assert_eq!(wide.next().to_bits(), f64::MAX.to_bits());
        wide_silent.advance_silent(1);
        assert_eq!(wide_silent.current().to_bits(), f64::MAX.to_bits());
    }

    #[test]
    fn ramp_with_unchanged_target_preserves_an_active_glide() {
        let mut sm = Smoother::new(0.0, GLIDE_MS, 48_000.0);
        sm.set_target(1.0);
        let mut ref_glide = sm;

        for _ in 0..16 {
            sm.next();
            ref_glide.next();
        }
        // Re-aiming with the same target under Pace::Ramp leaves the 4 ms glide undisturbed.
        sm.aim(1.0, Pace::Ramp(NonZeroUsize::new(32).unwrap()));
        for _ in 0..64 {
            assert_eq!(sm.next().to_bits(), ref_glide.next().to_bits());
        }

        let mut lsm = LogSmoother::new_clamped(200.0, 20.0, 20_000.0);
        lsm.set_target(4_000.0);
        let mut ref_log = lsm;
        let coeff = one_pole_coeff_ms(GLIDE_MS, 48_000.0);
        for _ in 0..16 {
            lsm.step(coeff);
            ref_log.step(coeff);
        }
        lsm.aim(4_000.0, Pace::Ramp(NonZeroUsize::new(32).unwrap()));
        for _ in 0..64 {
            assert_eq!(lsm.step(coeff).to_bits(), ref_log.step(coeff).to_bits());
        }

        let mut f = Smooth::new(0.0_f32);
        f.set_target(1.0);
        let mut ref_f = f;
        let c32 = coeff as f32;
        for _ in 0..16 {
            f.step(c32);
            ref_f.step(c32);
        }
        f.aim(1.0, Pace::Ramp(NonZeroUsize::new(32).unwrap()));
        for _ in 0..64 {
            assert_eq!(f.step(c32).to_bits(), ref_f.step(c32).to_bits());
        }
    }

    #[test]
    fn log_smoother_ramp_moves_geometrically_and_lands_exact() {
        let mut lsm = LogSmoother::new_clamped(100.0, 20.0, 20_000.0);
        let span = NonZeroUsize::new(64).unwrap();
        lsm.aim(10_000.0, Pace::Ramp(span));
        let mut silent = lsm;
        let coeff = one_pole_coeff_ms(GLIDE_MS, 48_000.0);

        for frame in 1..=32 {
            let v = lsm.step(coeff);
            assert!(!lsm.is_settled());
            if frame == 32 {
                // Midpoint in natural-log space is the exact geometric mean: 1_000 Hz.
                assert!((v - 1_000.0).abs() < 1e-9, "midpoint got {v}");
            }
        }
        silent.advance_silent(coeff, 32);
        assert!((silent.current() - 1_000.0).abs() < 1e-9);

        for _ in 33..=64 {
            lsm.step(coeff);
        }
        silent.advance_silent(coeff, 32);
        assert!(lsm.is_settled());
        assert!(silent.is_settled());
        assert_eq!(lsm.current().to_bits(), 10_000.0_f64.to_bits());
        assert_eq!(silent.current().to_bits(), 10_000.0_f64.to_bits());
    }

    #[test]
    fn smooth_f32_ramp_steps_linearly_and_advances_silently() {
        let span = NonZeroUsize::new(32).unwrap();
        let mut s = Smooth::new(0.2_f32);
        s.aim(0.84, Pace::Ramp(span));
        let mut silent = s;
        let coeff = one_pole_coeff_ms(GLIDE_MS, 48_000.0) as f32;

        for frame in 1..=32 {
            let v = s.step(coeff);
            let expected = 0.2_f32 + (0.84_f32 - 0.2_f32) * (frame as f32 / 32.0);
            assert!(
                (v - expected).abs() < 1e-5,
                "frame {frame}: {v} vs {expected}"
            );
            if frame < 32 {
                assert!(!s.is_settled());
            }
        }
        assert!(s.is_settled());
        assert_eq!(s.current().to_bits(), 0.84_f32.to_bits());

        silent.advance_silent(coeff, 16);
        assert!(!silent.is_settled());
        assert!((silent.current() - 0.52).abs() < 1e-5);
        silent.advance_silent(coeff, 16);
        assert!(silent.is_settled());
        assert_eq!(silent.current().to_bits(), 0.84_f32.to_bits());

        // Extreme f32 finite endpoints do not overflow.
        let mut wide = Smooth::new(-f32::MAX);
        wide.aim(f32::MAX, Pace::Ramp(NonZeroUsize::new(4).unwrap()));
        let mut wide_silent = wide;
        for _ in 0..3 {
            assert!(wide.step(coeff).is_finite());
        }
        wide_silent.advance_silent(coeff, 3);
        assert!(wide_silent.current().is_finite());
        assert_eq!(wide.step(coeff).to_bits(), f32::MAX.to_bits());
        wide_silent.advance_silent(coeff, 1);
        assert_eq!(wide_silent.current().to_bits(), f32::MAX.to_bits());
    }

    #[test]
    fn effects_paced_with_ramp_arrive_at_the_end_of_the_span_without_glide_lag() {
        use crate::chorus::{Chorus, ChorusPatch};
        use crate::delay::{Delay, DelayMode, DelayPatch};
        use crate::dynamics::{Compressor, CompressorPatch, Limiter, LimiterPatch};
        use crate::filter::{FilterMode, FilterPatch, RhythmicFilter};
        use crate::reverb::{Reverb, ReverbPatch};
        use crate::saturate::{Drive, DrivePatch};
        use crate::tempo::Bpm;

        const RATE: f64 = 48_000.0;
        let span = NonZeroUsize::new(64).unwrap();

        // Mix ramp from 0.2 to 0.8 over 64 frames: dry output goes from 0.8 to 0.2 on frame 64.
        let mut chorus = Chorus::new(RATE);
        chorus.snap_parameters(ChorusPatch {
            depth: 0.0,
            mix: 0.2,
            ..ChorusPatch::default()
        });
        chorus.set_parameters_paced(
            ChorusPatch {
                depth: 0.0,
                mix: 0.8,
                ..ChorusPatch::default()
            },
            Pace::Ramp(span),
        );
        let mut delay = Delay::new(RATE);
        delay.snap_parameters(
            DelayPatch {
                mode: DelayMode::Stereo,
                steps: 1.0,
                mix: 0.2,
                ..DelayPatch::default()
            },
            Bpm::clamped(120.0),
        );
        delay.set_parameters_paced(
            DelayPatch {
                mode: DelayMode::Stereo,
                steps: 1.0,
                mix: 0.8,
                ..DelayPatch::default()
            },
            Bpm::clamped(120.0),
            Pace::Ramp(span),
        );
        let mut reverb = Reverb::new(RATE);
        reverb.snap_parameters(ReverbPatch {
            predelay_ms: 120.0,
            mix: 0.2,
            ..ReverbPatch::default()
        });
        reverb.set_parameters_paced(
            ReverbPatch {
                predelay_ms: 120.0,
                mix: 0.8,
                ..ReverbPatch::default()
            },
            Pace::Ramp(span),
        );

        let mut last_c = 0.0;
        let mut last_d = 0.0;
        let mut last_r = 0.0;
        for _ in 0..64 {
            last_c = chorus.process([1.0, 1.0], false)[0];
            last_d = delay.process([1.0, 1.0], false)[0];
            last_r = reverb.process([1.0, 1.0], false)[0];
        }
        for (name, dry_out) in [("chorus", last_c), ("delay", last_d), ("reverb", last_r)] {
            assert!(
                (dry_out - 0.2).abs() < 1e-6,
                "{name}: expected dry=0.2 at frame 64, got {dry_out}"
            );
        }

        // Drive output tone & mix ramp cleanly to exact target at frame 64.
        let mut drive = Drive::new(RATE);
        drive.snap_parameters(DrivePatch {
            drive: 0.0,
            tone_hz: 1_000.0,
            mix: 1.0,
            ..DrivePatch::default()
        });
        drive.set_parameters_paced(
            DrivePatch {
                drive: 0.0,
                tone_hz: 4_000.0,
                mix: 1.0,
                ..DrivePatch::default()
            },
            Pace::Ramp(span),
        );
        for _ in 0..64 {
            drive.process([0.0, 0.0], false);
        }
        assert!(
            (drive.tone_hz_current() - 4_000.0).abs() < 1e-6,
            "drive tone_hz expected 4000.0, got {}",
            drive.tone_hz_current()
        );

        // Compressor makeup gain ramps exact over 64 frames (zero compression below threshold).
        let mut comp = Compressor::new(RATE);
        comp.snap_parameters(CompressorPatch {
            threshold_db: 0.0,
            makeup_db: 0.0,
            mix: 1.0,
            ..CompressorPatch::default()
        });
        comp.set_parameters_paced(
            CompressorPatch {
                threshold_db: 0.0,
                makeup_db: 6.0,
                mix: 1.0,
                ..CompressorPatch::default()
            },
            Pace::Ramp(span),
        );
        let mut comp_out = 0.0;
        for _ in 0..64 {
            comp_out = comp.process([0.1, 0.1], false)[0];
        }
        let expected_comp = (0.1 * crate::level::db_to_lin(6.0)) as f32;
        assert!(
            (comp_out - expected_comp).abs() < 1e-5,
            "compressor expected {expected_comp}, got {comp_out}"
        );

        // Limiter & RhythmicFilter accept snap_parameters + set_parameters_paced cleanly.
        let mut lim = Limiter::new(RATE);
        lim.snap_parameters(LimiterPatch {
            ceiling_db: -0.3,
            input_drive_db: 0.0,
            mix: 1.0,
            ..LimiterPatch::default()
        });
        lim.set_parameters_paced(
            LimiterPatch {
                ceiling_db: -0.3,
                input_drive_db: 6.0,
                mix: 1.0,
                ..LimiterPatch::default()
            },
            Pace::Ramp(span),
        );
        for _ in 0..64 {
            assert!(lim.process([0.05, 0.05], false)[0].is_finite());
        }

        let mut rf = RhythmicFilter::new(RATE);
        rf.snap_parameters(FilterPatch {
            mode: FilterMode::LowPass,
            cutoff_hz: 400.0,
            resonance: 0.2,
            mix: 1.0,
            ..FilterPatch::default()
        });
        rf.set_parameters_paced(
            FilterPatch {
                mode: FilterMode::LowPass,
                cutoff_hz: 4_000.0,
                resonance: 0.2,
                mix: 1.0,
                ..FilterPatch::default()
            },
            Pace::Ramp(span),
        );
        for _ in 0..64 {
            assert!(rf.process([0.1, 0.1], false)[0].is_finite());
        }

        // Eq ramps its biquad coefficients to exact target at frame 64 without glide lag.
        use crate::biquad::{Eq, EqPatch};
        let mut eq_ramped = Eq::new(RATE);
        let mut eq_snapped = Eq::new(RATE);
        let start_eq = EqPatch {
            low_db: 0.0,
            ..EqPatch::default()
        };
        let end_eq = EqPatch {
            low_db: 9.0,
            ..EqPatch::default()
        };
        eq_ramped.snap_parameters(start_eq);
        eq_ramped.set_parameters_paced(end_eq, Pace::Ramp(span));
        eq_snapped.snap_parameters(end_eq);
        // Advance ramp silently so filter state starts identical (zero), then compare impulse!
        eq_ramped.advance_silent_frames(64, false);
        let y_ramped = eq_ramped.process([1.0, 1.0], false);
        let y_snapped = eq_snapped.process([1.0, 1.0], false);
        assert_eq!(
            y_ramped[0].to_bits(),
            y_snapped[0].to_bits(),
            "Eq ramp did not land bit-exact on frame 64: {y_ramped:?} vs {y_snapped:?}"
        );
    }
}
