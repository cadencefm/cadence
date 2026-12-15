//! Fades, the bypass every insert effect shares, and when a tail has gone quiet.

use crate::smooth::Smoother;

/// Drum-kit choke exponential fade-out duration (`3.5 ms` to `-60 dB`).
pub const CHOKE_MS: f64 = 3.5;
/// Fast forced-release duration (`10.0 ms` to `-60 dB`) used for voice stop/steal cleanup.
pub const FAST_RELEASE_MS: f64 = 10.0;
/// Click-free insert effect bypass crossfade time constant (`1.5 ms`).
const BYPASS_FADE_MS: f32 = 1.5;

/// Tail silence floor (`-140 dB`, `1e-7`) for idling bypassed time-based effects and
/// quiet filter/resonator tail detectors.
pub const TAIL_SILENCE_FLOOR_F32: f32 = 1e-7;
/// Double-precision tail silence floor (`-140 dB`, `1e-7`).
pub const TAIL_SILENCE_FLOOR_F64: f64 = 1e-7;

/// Bypass crossfade settle cutoff (`-80 dB`, `1e-4`), snapping `bypass_wet` cleanly to `0.0`.
const BYPASS_SETTLE_EPS: f64 = 1e-4;

/// Smooth half-cosine (Hann) fade-in gain for normalized `progress ∈ [0.0, 1.0]`.
///
/// Maps `0.0 -> 0.0`, `0.5 -> 0.5`, and `1.0 -> 1.0` with zero slope at both endpoints.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn hann_fade_in(progress: f32) -> f32 {
    if !progress.is_finite() {
        return 0.0;
    }
    let t = f64::from(progress.clamp(0.0, 1.0));
    (0.5 - 0.5 * (std::f64::consts::PI * t).cos()) as f32
}

/// Smooth half-cosine (Hann) fade-out gain for normalized `progress ∈ [0.0, 1.0]`.
///
/// Maps `0.0 -> 1.0`, `0.5 -> 0.5`, and `1.0 -> 0.0` with zero slope at both endpoints.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn hann_fade_out(progress: f32) -> f32 {
    if !progress.is_finite() {
        return 0.0;
    }
    let t = f64::from(progress.clamp(0.0, 1.0));
    (0.5 * (1.0 + (std::f64::consts::PI * t).cos())) as f32
}

/// Per-frame state returned by [`BypassFader::step`] for unified click-free effect bypass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BypassStep {
    /// Effect is already idle and bypassed (`0%` DSP processing needed).
    Idle,
    /// Effect is bypassed and its crossfade has settled at `0.0`:
    /// instant-reset effects clear state and call [`BypassFader::mark_idle`] immediately,
    /// while tail-draining effects (`Delay`, `Reverb`) keep feeding silence until quiet
    /// and then call `mark_idle()`.
    SettledBypass,
    /// Effect is active or crossfading with smoothed wet weight in `(0.0, 1.0]`.
    Active(f64),
}

/// Shared click-free `1.5 ms` bypass crossfader and idle state machine composed by all
/// 8 native [`crate::effect::StereoEffect`] processors.
#[derive(Clone, Copy, Debug)]
pub struct BypassFader {
    wet: Smoother,
    was_active: bool,
}

impl BypassFader {
    #[inline]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            wet: Smoother::new(1.0, BYPASS_FADE_MS, sample_rate),
            was_active: false,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.wet.snap(1.0);
        self.was_active = false;
    }

    #[inline]
    pub fn is_idle(&self) -> bool {
        !self.was_active
    }

    /// True when the bypass crossfade has fully settled for `bypassed` (either
    /// idle-bypassed or active at unity wet gain).
    #[inline]
    pub fn is_settled_for(&self, bypassed: bool) -> bool {
        if bypassed {
            !self.was_active
        } else {
            self.wet.current() == 1.0 && self.wet.target() == 1.0
        }
    }

    /// Transition cleanly to idle-bypassed state after resetting internal effect buffers.
    #[inline]
    pub fn mark_idle(&mut self) {
        self.wet.snap(0.0);
        self.was_active = false;
    }

    /// Fast block-level check for idle-bypassed state: snaps wet gain to `0.0` and
    /// returns `true` when `bypassed && !was_active` so callers can skip an entire block
    /// while preserving smooth `0.0 -> 1.0` un-bypass fade-in.
    #[inline]
    pub fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        if bypassed && !self.was_active {
            self.wet.snap(0.0);
            true
        } else {
            false
        }
    }

    /// Keep the idle/active bypass latch consistent across skipped silent frames.
    #[inline]
    pub fn advance_silent(&mut self, bypassed: bool) {
        if bypassed {
            if !self.was_active {
                self.wet.snap(0.0);
            }
        } else {
            self.was_active = true;
        }
    }

    /// Advance bypass state by one audio sample.
    #[inline]
    pub fn step(&mut self, bypassed: bool) -> BypassStep {
        if bypassed && !self.was_active {
            self.wet.snap(0.0);
            return BypassStep::Idle;
        }
        self.wet.set_target(if bypassed { 0.0 } else { 1.0 });
        let w = self.wet.next();
        if bypassed && w <= BYPASS_SETTLE_EPS {
            self.wet.snap(0.0);
            return BypassStep::SettledBypass;
        }
        self.was_active = true;
        BypassStep::Active(w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hann_fade_in_and_out_endpoints_symmetry_and_clamping() {
        assert_eq!(hann_fade_in(0.0), 0.0);
        assert!((hann_fade_in(0.5) - 0.5).abs() < 1e-6);
        assert!((hann_fade_in(1.0) - 1.0).abs() < 1e-7);
        assert_eq!(hann_fade_in(-0.5), 0.0);
        assert!((hann_fade_in(1.5) - 1.0).abs() < 1e-7);
        assert_eq!(hann_fade_in(f32::NAN), 0.0);

        assert!((hann_fade_out(0.0) - 1.0).abs() < 1e-7);
        assert!((hann_fade_out(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(hann_fade_out(1.0), 0.0);
        // Clamps out-of-range inputs and sanitizes NaN.
        assert!((hann_fade_out(-0.5) - 1.0).abs() < 1e-7);
        assert_eq!(hann_fade_out(1.5), 0.0);
        assert_eq!(hann_fade_out(f32::NAN), 0.0);
        // Symmetric around 0.5 and complementary: hann_fade_in(t) + hann_fade_out(t) == 1.0.
        for t in [0.0_f32, 0.1, 0.25, 0.37, 0.5, 0.75, 1.0] {
            assert!((hann_fade_out(t) + hann_fade_out(1.0 - t) - 1.0).abs() < 1e-6);
            assert!((hann_fade_in(t) + hann_fade_out(t) - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_bypass_starts_idle_fades_out_after_use_and_settles_at_any_rate() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut bf = BypassFader::new(sr);
            assert!(bf.is_idle());
            assert_eq!(bf.step(true), BypassStep::Idle);
            assert!(matches!(bf.step(false), BypassStep::Active(w) if w > 0.0));
            assert!(!bf.is_idle());

            let mut settled = false;
            for _ in 0..((sr * 0.03) as usize) {
                if bf.step(true) == BypassStep::SettledBypass {
                    settled = true;
                    bf.mark_idle();
                    break;
                }
            }
            assert!(settled, "sr={sr}: the bypass did not settle");
            assert!(bf.is_idle());
            assert_eq!(bf.step(true), BypassStep::Idle);
        }
    }
}
