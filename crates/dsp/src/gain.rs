//! Single-source-of-truth pan laws, Mid/Side & mono summation helpers, channel fader
//! headroom/taper, dB nudging, dB formatting, and channel strip gain staging.
//!
//! There are two ways to place sound, as a mixing console has, and one use of each:
//! - **A voice is panned** ([`pan_mono_equal_power`]) at constant power: each side is
//!   3 dB down at the centre and the voice is all on one side at an end, so it is as loud
//!   wherever it sits. A zone's output pans with it. The unison voices inside an
//!   oscillator ([`crate::osc::unison_offsets`]) use the same law times `SQRT_2`, so that
//!   one voice and several leave the oscillator as loud as each other.
//! - **A stereo signal is balanced** ([`pan_stereo_balance`]): at the centre both sides
//!   pass as they came, and moving to one side turns the other down by the ratio the pan
//!   law has there. An instrument and every strip balance with it, so stages one after
//!   another do not each take 3 dB at their centres.
//!
//! Voltage-average Mid/Side and mono downmix helpers ([`stereo_mid`],
//! [`stereo_ms_encode`], [`stereo_ms_decode`]) preserve exact
//! unity (`[x, x] -> x`) for mono CV/FM modulation, oscilloscope display, and mono DAC
//! downmixes paired with unity-centered stereo buses.

use crate::fade::TAIL_SILENCE_FLOOR;
use crate::finite::{sanitize_at_least, sanitize_clamp, sanitize_sample};
use crate::float::Float;
use crate::level::{db_to_lin, lin_to_db, LIN_FLOOR};
use std::f64::consts::FRAC_PI_4;

/// The top of a channel fader: a gain of `2.0`, which is `+6.02 dB` and `200%`. It is
/// the one ceiling, whether the fader is moved along its dial, nudged in decibels or
/// typed.
pub const MAX_CHANNEL_GAIN: f32 = 2.0;

/// Normalized `0.0..=1.0` fader position corresponding to exact unity (`1.0` / `0.0 dB`),
/// matching a studio console 3/4-throw unity detent.
pub const CHANNEL_GAIN_UNITY_NORM: f32 = 0.75;

/// Power-taper exponent `p = ln(2.0) / ln(4.0 / 3.0)` so `MAX_CHANNEL_GAIN * 0.75^p == 1.0`.
const CHANNEL_GAIN_TAPER_EXP: f64 = 2.409_420_839_653_209;

/// Map a normalized `0.0..=1.0` control position to linear channel strip gain
/// `0.0..=MAX_CHANNEL_GAIN` (`2.0`).
///
/// Exact smooth console power taper (`C∞` on `(0, 1]`):
/// - `0.0` -> `0.0` (`-inf dB`)
/// - `0.75` -> `1.0` (`0.0 dB` exact unity detent)
/// - `1.0` -> `2.0` (`+6.02 dB` exact maximum headroom)
#[inline]
pub fn norm_to_channel_gain(norm: f32) -> f32 {
    if !norm.is_finite() || norm <= 0.0 {
        return 0.0;
    }
    if norm >= 1.0 {
        return MAX_CHANNEL_GAIN;
    }
    let gain = f64::from(MAX_CHANNEL_GAIN) * f64::from(norm).powf(CHANNEL_GAIN_TAPER_EXP);
    (gain as f32).clamp(0.0, MAX_CHANNEL_GAIN)
}

/// Map a linear channel strip gain `0.0..=MAX_CHANNEL_GAIN` (`2.0`) back to normalized `0.0..=1.0`.
///
/// Exact inverse of [`norm_to_channel_gain`][]: `0.0 -> 0.0`, `1.0 -> 0.75`, `2.0 -> 1.0`.
#[inline]
pub fn channel_gain_to_norm(gain: f32) -> f32 {
    if !gain.is_finite() || gain <= 0.0 {
        return 0.0;
    }
    if gain >= MAX_CHANNEL_GAIN {
        return 1.0;
    }
    let norm = (f64::from(gain) / f64::from(MAX_CHANNEL_GAIN)).powf(1.0 / CHANNEL_GAIN_TAPER_EXP);
    (norm as f32).clamp(0.0, 1.0)
}

/// Step a linear channel strip gain by `delta_db` decibels, from silence through
/// `-60 dB` up to [`MAX_CHANNEL_GAIN`].
///
/// Single point of truth composed by both Mixer deck `j`/`k` and `Detail::Channel` nudging:
/// - Preserves `-60 dB` floor stepping (`<= 0.001000001` or `< -60 dB` snaps down to `0.0`).
/// - Stepping up from `0.0` by `delta_db > 0` enters at `-60.0 + (delta_db - 1.0).max(0.0)` dB.
/// - Snaps `|db| < 1e-4` to exact `1.0` (`0.0 dB` unity).
/// - Stops at [`MAX_CHANNEL_GAIN`], so a step up never lowers the gain.
#[inline]
pub fn nudge_channel_gain_db(gain: f32, delta_db: f32) -> f32 {
    let gain = sanitize_clamp(gain, 0.0, MAX_CHANNEL_GAIN, 0.0);
    if !delta_db.is_finite() || delta_db == 0.0 {
        return gain;
    }
    let db = if delta_db > 0.0 {
        if gain <= 0.0 {
            -60.0 + (delta_db - 1.0).max(0.0)
        } else {
            lin_to_db(gain).max(-60.0) + delta_db
        }
    } else if gain <= 0.001_000_001 {
        return 0.0;
    } else {
        let db = lin_to_db(gain) + delta_db;
        if db < -60.0 {
            return 0.0;
        }
        db
    };
    if db.abs() < 1e-4 {
        1.0
    } else {
        db_to_lin(db).clamp(0.0, MAX_CHANNEL_GAIN)
    }
}

/// Constant-power mono panner (`-3.01 dB` center, `L² + R² == 1.0` across `-1.0..=1.0`).
///
/// `pan = -1.0` -> `[1.0, 0.0]`, `pan = 0.0` -> `[0.7071, 0.7071]`, `pan = +1.0` -> `[0.0, 1.0]`.
#[inline]
pub fn pan_mono_equal_power<F: Float>(pan: F) -> [F; 2] {
    let p = sanitize_clamp(pan, -F::ONE, F::ONE, F::ZERO);
    if p <= -F::ONE {
        return [F::ONE, F::ZERO];
    }
    if p >= F::ONE {
        return [F::ZERO, F::ONE];
    }
    let theta = (p + F::ONE) * F::of(FRAC_PI_4);
    [theta.cos(), theta.sin()]
}

/// Unity-normalized equal-power stereo balance panner preserving centered stereo buses at `[1.0, 1.0]`.
///
/// - `pan = 0.0`: `[1.0, 1.0]` (exact unity pass-through for centered stereo buses).
/// - `pan > 0.0`: `[tan((1 - pan) * pi/4), 1.0]` (matches `cos(theta) / sin(theta)` of [`pan_mono_equal_power`]).
/// - `pan < 0.0`: `[1.0, tan((1 + pan) * pi/4)]` (matches `sin(theta) / cos(theta)` of [`pan_mono_equal_power`]).
/// - `pan <= -1.0`: `[1.0, 0.0]`, `pan >= +1.0`: `[0.0, 1.0]`.
///
/// Strictly bounded in `[0.0, 1.0]` (never boosts an already-full-scale stereo bus) while
/// delivering crisp, analog-console stereo positioning (`-3.5 dB` at `p = 0.25`, `-6.0 dB`
/// at `p = 0.41`, `-7.66 dB` at `p = 0.50`).
#[inline]
pub fn pan_stereo_balance<F: Float>(pan: F) -> [F; 2] {
    let p = sanitize_clamp(pan, -F::ONE, F::ONE, F::ZERO);
    if p <= -F::ONE {
        return [F::ONE, F::ZERO];
    }
    if p >= F::ONE {
        return [F::ZERO, F::ONE];
    }
    if p > F::ZERO {
        [((F::ONE - p) * F::of(FRAC_PI_4)).tan(), F::ONE]
    } else if p < F::ZERO {
        [F::ONE, ((F::ONE + p) * F::of(FRAC_PI_4)).tan()]
    } else {
        [F::ONE, F::ONE]
    }
}

/// Apply post-fader linear channel gain (`gain * scale * duck`) without strip panning.
/// Used to tap standard console post-fader, pre-pan stereo aux sends.
#[inline]
pub fn apply_fader_gain(input: [f32; 2], gain: f32, scale: f32, duck: f32) -> [f32; 2] {
    let g = sanitize_sample(gain) * sanitize_sample(scale) * sanitize_sample(duck);
    [sanitize_sample(input[0]) * g, sanitize_sample(input[1]) * g]
}

/// Apply stereo strip balance panning ([`pan_stereo_balance`]) to a frame.
#[inline]
pub fn apply_pan_balance(input: [f32; 2], pan: f32) -> [f32; 2] {
    let [pl, pr] = pan_stereo_balance(pan);
    [
        sanitize_sample(input[0]) * pl,
        sanitize_sample(input[1]) * pr,
    ]
}

/// Apply combined channel strip gain (`gain * scale * duck`) and stereo balance pan.
#[inline]
pub fn apply_strip_gain(input: [f32; 2], gain: f32, scale: f32, duck: f32, pan: f32) -> [f32; 2] {
    apply_pan_balance(apply_fader_gain(input, gain, scale, duck), pan)
}

/// The mid of a stereo pair, `0.5 * (L + R)`: a signal that is the same on both sides
/// comes through at its own level. What is not a number counts as zero.
#[inline]
pub fn stereo_mid<F: Float>(stereo: [F; 2]) -> F {
    F::of(0.5) * (sanitize_sample(stereo[0]) + sanitize_sample(stereo[1]))
}

/// A dry and a wet stereo pair blended by `mix`. A mix within a millionth of either end
/// is that end exactly, and one that is not a number is all wet.
#[inline]
pub fn mix_stereo<F: Float>(dry: [F; 2], wet: [F; 2], mix: F) -> [F; 2] {
    let m = sanitize_clamp(mix, F::ZERO, F::ONE, F::ONE);
    let end = F::of(LIN_FLOOR);
    if m >= F::ONE - end {
        wet
    } else if m <= end {
        dry
    } else {
        let inv = F::ONE - m;
        [dry[0] * inv + wet[0] * m, dry[1] * inv + wet[1] * m]
    }
}

/// Encode stereo `[L, R]` into voltage-average Mid/Side `[mid, side]`.
///
/// Exact inverse of [`stereo_ms_decode`]: `mid = 0.5 * (L + R)`, `side = 0.5 * (L - R)`.
#[inline]
pub fn stereo_ms_encode<F: Float>(stereo: [F; 2]) -> [F; 2] {
    let l = sanitize_sample(stereo[0]);
    let r = sanitize_sample(stereo[1]);
    let half = F::of(0.5);
    [half * (l + r), half * (l - r)]
}

/// Decode Mid/Side `(mid, side)` back into stereo `[mid + side, mid - side]`.
///
/// Exact inverse of [`stereo_ms_encode`].
#[inline]
pub fn stereo_ms_decode<F: Float>(mid: F, side: F) -> [F; 2] {
    let m = sanitize_sample(mid);
    let s = sanitize_sample(side);
    [m + s, m - s]
}

/// Equal-power Mid/Side stereo width control for uncorrelated stereo fields.
///
/// Scales the Side channel by `width ∈ [0.0, 2.0]` and applies the exact uncorrelated
/// RMS normalization `sqrt(2 / (1 + width²))`:
/// - `width = 1.0` -> exact unity pass-through `[L, R]` (`0.00 dB`).
/// - `width = 0.0` -> equal-power mono sum `[(L + R) / sqrt(2), (L + R) / sqrt(2)]` (`0.00 dB` RMS).
/// - All `width ∈ [0.0, 2.0]` preserve `Var(out_L) == Var(out_R) == σ²` for uncorrelated
///   stereo sources such as FDN reverb outputs.
#[inline]
pub fn stereo_ms_width_uncorrelated<F: Float>(stereo: [F; 2], width: F) -> [F; 2] {
    let l = sanitize_sample(stereo[0]);
    let r = sanitize_sample(stereo[1]);
    let w = sanitize_clamp(width, F::ZERO, F::of(2.0), F::ONE);
    if (w - F::ONE).abs() <= F::SETTLED {
        return [l, r];
    }
    let [mid, raw_side] = stereo_ms_encode([l, r]);
    let norm = (F::of(2.0) / (F::ONE + w * w)).sqrt();
    let [out_l, out_r] = stereo_ms_decode(mid, raw_side * w);
    [out_l * norm, out_r * norm]
}

/// Quadratic sidechain-ducking target gain (`1 - depth * (1 - clamp(elapsed / recovery, 0, 1))²`).
///
/// Single source of truth shared between mixer ducking envelopes and visual curves.
#[inline]
pub fn duck_recovery_gain(depth: f32, elapsed_frames: f64, recovery_frames: f64) -> f32 {
    let depth = crate::finite::sanitize_unit(depth);
    let rec = sanitize_at_least(recovery_frames, 1.0);
    let elapsed = if elapsed_frames.is_finite() {
        elapsed_frames.max(0.0)
    } else {
        rec
    };
    let x = (elapsed / rec).clamp(0.0, 1.0) as f32;
    (1.0 - depth * (1.0 - x).powi(2)).clamp(0.0, 1.0)
}

/// Apply stereo-balance spread (`pan * width`) to a mono sample `value` (`f64`).
#[inline]
pub fn apply_stereo_spread(value: f64, pan: f64, width: f64) -> [f64; 2] {
    let v = sanitize_sample(value);
    let p = sanitize_clamp(pan, -1.0, 1.0, 0.0);
    let w = sanitize_clamp(width, 0.0, 1.0, 0.0);
    let [pl, pr] = pan_stereo_balance(p * w);
    [v * pl, v * pr]
}

/// Ballistic stereo RMS energy, phase correlation, and render-wide energy integrator:
/// the ballistic RMS, the stereo phase correlation (`[-1.0, +1.0]`) and the decay
/// through silent blocks a level meter reads. A level under
/// [`TAIL_SILENCE_FLOOR`] is silence to it, and one at or over it is shown.
#[derive(Clone, Copy, Debug, Default)]
pub struct StereoMeterBallistics {
    out_sq: [f64; 2],
    out_lr: f64,
    render_sum_sq: [f64; 2],
    render_sum_lr: f64,
    render_frames: u64,
}

impl StereoMeterBallistics {
    /// Instantaneous sample cap (`±1e6`, `+120 dBFS`) preventing overflow or multi-minute
    /// RMS pegging on extreme finite spikes.
    const SAMPLE_CAP: f64 = 1.0e6;

    #[inline]
    pub const fn new() -> Self {
        Self {
            out_sq: [0.0; 2],
            out_lr: 0.0,
            render_sum_sq: [0.0; 2],
            render_sum_lr: 0.0,
            render_frames: 0,
        }
    }

    #[inline]
    pub fn reset_render_stats(&mut self) {
        self.render_sum_sq = [0.0; 2];
        self.render_sum_lr = 0.0;
        self.render_frames = 0;
    }

    #[inline]
    pub fn observe(&mut self, output: [f32; 2], decay: f32) {
        let l64 = if output[0].is_finite() {
            f64::from(output[0]).clamp(-Self::SAMPLE_CAP, Self::SAMPLE_CAP)
        } else {
            0.0
        };
        let r64 = if output[1].is_finite() {
            f64::from(output[1]).clamp(-Self::SAMPLE_CAP, Self::SAMPLE_CAP)
        } else {
            0.0
        };
        let decay64 = if decay.is_finite() {
            f64::from(decay).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let sq_decay = decay64 * decay64;
        let alpha = (1.0 - sq_decay).clamp(0.0, 1.0);
        let sq_floor = TAIL_SILENCE_FLOOR * TAIL_SILENCE_FLOOR;
        let prev_sq_l = if self.out_sq[0].is_finite() {
            self.out_sq[0].max(0.0)
        } else {
            0.0
        };
        let prev_sq_r = if self.out_sq[1].is_finite() {
            self.out_sq[1].max(0.0)
        } else {
            0.0
        };
        let prev_lr = if self.out_lr.is_finite() {
            self.out_lr
        } else {
            0.0
        };
        // What it holds is silence once it is under the floor and so is what comes in;
        // a level at or over the floor builds up from silence however slowly.
        let held = |next: f64, incoming: f64| {
            if !next.is_finite() || (next.abs() < sq_floor && incoming.abs() < sq_floor) {
                0.0
            } else {
                next
            }
        };
        self.out_sq[0] = held(prev_sq_l * sq_decay + l64 * l64 * alpha, l64 * l64);
        self.out_sq[1] = held(prev_sq_r * sq_decay + r64 * r64 * alpha, r64 * r64);
        self.out_lr = held(prev_lr * sq_decay + l64 * r64 * alpha, l64 * r64);
        let next_sum_l = self.render_sum_sq[0] + l64 * l64;
        let next_sum_r = self.render_sum_sq[1] + r64 * r64;
        let next_sum_lr = self.render_sum_lr + l64 * r64;
        if next_sum_l.is_finite() && next_sum_r.is_finite() && next_sum_lr.is_finite() {
            self.render_sum_sq[0] = next_sum_l;
            self.render_sum_sq[1] = next_sum_r;
            self.render_sum_lr = next_sum_lr;
        }
        self.render_frames = self.render_frames.saturating_add(1);
    }

    #[inline]
    pub fn observe_silent_frame(&mut self, decay: f32) {
        let decay64 = if decay.is_finite() {
            f64::from(decay).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let sq_decay = decay64 * decay64;
        let sq_floor = TAIL_SILENCE_FLOOR * TAIL_SILENCE_FLOOR;
        for sq in &mut self.out_sq {
            let next = *sq * sq_decay;
            *sq = if !next.is_finite() || next < sq_floor {
                0.0
            } else {
                next
            };
        }
        let next_lr = self.out_lr * sq_decay;
        self.out_lr = if !next_lr.is_finite() || next_lr.abs() < sq_floor {
            0.0
        } else {
            next_lr
        };
    }

    #[inline]
    pub fn add_silent_render_frames(&mut self, frames: usize) {
        self.render_frames = self.render_frames.saturating_add(frames as u64);
    }

    #[inline]
    pub fn is_settled_zero(&self) -> bool {
        self.out_sq[0] == 0.0 && self.out_sq[1] == 0.0 && self.out_lr == 0.0
    }

    #[inline]
    pub fn rms(&self) -> [f32; 2] {
        let sanitize_rms = |sq: f64| -> f32 {
            if !sq.is_finite() || sq <= 0.0 {
                0.0
            } else {
                sq.sqrt().min(f64::from(f32::MAX)) as f32
            }
        };
        [sanitize_rms(self.out_sq[0]), sanitize_rms(self.out_sq[1])]
    }

    #[inline]
    pub fn correlation(&self) -> f32 {
        if !self.out_sq[0].is_finite() || !self.out_sq[1].is_finite() || !self.out_lr.is_finite() {
            return 0.0;
        }
        let denom = self.out_sq[0].max(0.0).sqrt() * self.out_sq[1].max(0.0).sqrt();
        if !denom.is_finite() || denom <= 1e-12 {
            0.0
        } else {
            let corr = (self.out_lr / denom).clamp(-1.0, 1.0);
            if corr.is_finite() {
                corr as f32
            } else {
                0.0
            }
        }
    }

    #[inline]
    pub fn render_rms(&self) -> [f32; 2] {
        if self.render_frames == 0 {
            return [0.0, 0.0];
        }
        let inv = 1.0 / self.render_frames as f64;
        let sanitize_rms = |sum_sq: f64| -> f32 {
            if !sum_sq.is_finite() || sum_sq <= 0.0 {
                0.0
            } else {
                (sum_sq * inv).sqrt().min(f64::from(f32::MAX)) as f32
            }
        };
        [
            sanitize_rms(self.render_sum_sq[0]),
            sanitize_rms(self.render_sum_sq[1]),
        ]
    }

    #[inline]
    pub fn render_correlation(&self) -> f32 {
        if !self.render_sum_sq[0].is_finite()
            || !self.render_sum_sq[1].is_finite()
            || !self.render_sum_lr.is_finite()
        {
            return 0.0;
        }
        let denom = self.render_sum_sq[0].max(0.0).sqrt() * self.render_sum_sq[1].max(0.0).sqrt();
        if !denom.is_finite() || denom <= 1e-18 {
            0.0
        } else {
            let corr = (self.render_sum_lr / denom).clamp(-1.0, 1.0);
            if corr.is_finite() {
                corr as f32
            } else {
                0.0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_equal_power_preserves_unit_power_everywhere() {
        for i in -100..=100 {
            let pan = f64::from(i) / 100.0;
            let [l, r] = pan_mono_equal_power(pan);
            let power = l * l + r * r;
            assert!(
                (power - 1.0).abs() < 1e-12,
                "pan={pan}: l={l}, r={r}, L^2+R^2={power}"
            );
            assert!((0.0..=1.0).contains(&l) && (0.0..=1.0).contains(&r));
        }
        assert_eq!(pan_mono_equal_power(-1.0), [1.0, 0.0]);
        assert_eq!(pan_mono_equal_power(1.0), [0.0, 1.0]);
        let [cl, cr] = pan_mono_equal_power(0.0);
        assert!((cl - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert!((cr - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert_eq!(pan_mono_equal_power(f64::NAN), pan_mono_equal_power(0.0));
    }

    #[test]
    fn stereo_balance_matches_equal_power_lr_ratios_with_unity_center() {
        assert_eq!(pan_stereo_balance(0.0), [1.0, 1.0]);
        assert_eq!(pan_stereo_balance(-1.0), [1.0, 0.0]);
        assert_eq!(pan_stereo_balance(1.0), [0.0, 1.0]);
        assert_eq!(pan_stereo_balance(-2.5), [1.0, 0.0]);
        assert_eq!(pan_stereo_balance(2.5), [0.0, 1.0]);
        assert_eq!(pan_stereo_balance(f32::NAN), [1.0, 1.0]);
        assert_eq!(pan_stereo_balance(f32::INFINITY), [0.0, 1.0]);
        assert_eq!(pan_stereo_balance(f32::NEG_INFINITY), [1.0, 0.0]);

        // Exact L/R ratio parity with pan_mono_equal_power across (-1.0, 1.0).
        for i in -99..=99 {
            let p = i as f64 / 100.0;
            let [sl, sr] = pan_stereo_balance(p);
            let [ml, mr] = pan_mono_equal_power(p);
            assert!((0.0..=1.0).contains(&sl) && (0.0..=1.0).contains(&sr));
            assert!(
                (sl / sr - ml / mr).abs() < 1e-12,
                "p={p}: stereo L/R={} != mono L/R={}",
                sl / sr,
                ml / mr
            );
        }

        // Responsive analog console attenuation checkpoints: -3.5 dB @ 0.25, -6.0 dB @ 0.41, -7.66 dB @ 0.50.
        let db_25 = lin_to_db(pan_stereo_balance(0.25)[0]);
        let db_41 = lin_to_db(pan_stereo_balance(0.41)[0]);
        let db_50 = lin_to_db(pan_stereo_balance(0.50)[0]);
        assert!((db_25 - (-3.50)).abs() < 0.05, "p=0.25 db={db_25}");
        assert!((db_41 - (-6.02)).abs() < 0.05, "p=0.41 db={db_41}");
        assert!((db_50 - (-7.66)).abs() < 0.05, "p=0.50 db={db_50}");

        // Strict monotonic attenuation on opposite channel, unity on active channel.
        let mut prev_l = 1.0_f32;
        for i in 1..=100 {
            let p = i as f32 / 100.0;
            let [l, r] = pan_stereo_balance(p);
            assert_eq!(r, 1.0);
            assert!(l < prev_l && l >= 0.0, "p={p}: l={l}, prev={prev_l}");
            prev_l = l;
        }
        // Symmetry across 0.
        for i in 1..=100 {
            let p = i as f32 / 100.0;
            let [lp, rp] = pan_stereo_balance(p);
            let [ln, rn] = pan_stereo_balance(-p);
            assert!((lp - rn).abs() < 1e-6 && (rp - ln).abs() < 1e-6);
        }
    }

    #[test]
    fn channel_gain_taper_roundtrips_monotonically_with_exact_unity_detent() {
        assert_eq!(norm_to_channel_gain(0.0), 0.0);
        assert_eq!(norm_to_channel_gain(-0.5), 0.0);
        assert_eq!(norm_to_channel_gain(f32::NAN), 0.0);
        assert_eq!(norm_to_channel_gain(f32::INFINITY), 0.0);
        assert_eq!(norm_to_channel_gain(CHANNEL_GAIN_UNITY_NORM), 1.0);
        assert_eq!(norm_to_channel_gain(1.0), MAX_CHANNEL_GAIN);
        assert_eq!(norm_to_channel_gain(1.5), MAX_CHANNEL_GAIN);

        assert_eq!(channel_gain_to_norm(0.0), 0.0);
        assert_eq!(channel_gain_to_norm(-0.5), 0.0);
        assert_eq!(channel_gain_to_norm(f32::NAN), 0.0);
        assert_eq!(channel_gain_to_norm(1.0), CHANNEL_GAIN_UNITY_NORM);
        assert_eq!(channel_gain_to_norm(MAX_CHANNEL_GAIN), 1.0);
        assert_eq!(channel_gain_to_norm(3.0), 1.0);

        let mut prev = -1.0_f32;
        for i in 0..=200 {
            let n = i as f32 / 200.0;
            let g = norm_to_channel_gain(n);
            assert!(g > prev, "non-monotonic at n={n}: g={g}, prev={prev}");
            prev = g;
            let rt = channel_gain_to_norm(g);
            assert!(
                (rt - n).abs() < 1e-6,
                "roundtrip failed: n={n}, g={g}, rt={rt}"
            );
        }
    }

    #[test]
    fn nudge_channel_gain_db_handles_floor_unity_snap_and_headroom() {
        // Floor behavior: -60 dB -> step down snaps to 0.0; step up from 0.0 enters at -60 dB.
        assert_eq!(nudge_channel_gain_db(0.001, -1.0), 0.0);
        assert!((nudge_channel_gain_db(0.0, 1.0) - 0.001).abs() < 1e-8);
        assert!((lin_to_db(nudge_channel_gain_db(0.0, 3.0)) - (-58.0)).abs() < 1e-4);

        // Exact unity snap from below and above.
        assert_eq!(nudge_channel_gain_db(db_to_lin(-1.0), 1.0), 1.0);
        assert_eq!(nudge_channel_gain_db(db_to_lin(3.0), -3.0), 1.0);

        // Headroom up to the fader's one top, where a step up stays.
        let plus_3 = nudge_channel_gain_db(1.0, 3.0);
        assert!((lin_to_db(plus_3) - 3.0).abs() < 1e-4);
        let plus_6 = nudge_channel_gain_db(1.0, 6.0);
        assert!((lin_to_db(plus_6) - 6.0).abs() < 1e-4);
        assert_eq!(nudge_channel_gain_db(plus_6, 3.0), MAX_CHANNEL_GAIN);
        for near_the_top in [plus_6, 1.999, MAX_CHANNEL_GAIN] {
            assert_eq!(
                nudge_channel_gain_db(near_the_top, 1.0),
                MAX_CHANNEL_GAIN,
                "{near_the_top}"
            );
        }
        assert!(nudge_channel_gain_db(MAX_CHANNEL_GAIN, -1.0) < MAX_CHANNEL_GAIN);

        // Zero / non-finite deltas and NaN gain are safe.
        assert_eq!(nudge_channel_gain_db(1.25, 0.0), 1.25);
        assert_eq!(nudge_channel_gain_db(1.25, f32::NAN), 1.25);
        assert_eq!(nudge_channel_gain_db(f32::NAN, 0.0), 0.0);
    }

    #[test]
    fn apply_strip_gain_composes_factors_and_sanitizes() {
        let out = apply_strip_gain([0.5, -0.5], 0.8, 0.5, 0.5, 0.0);
        assert!((out[0] - 0.1).abs() < 1e-6);
        assert!((out[1] + 0.1).abs() < 1e-6);
        let boosted = apply_strip_gain([0.5, -0.5], 2.0, 1.0, 1.0, 0.0);
        assert!((boosted[0] - 1.0).abs() < 1e-6);
        assert!((boosted[1] + 1.0).abs() < 1e-6);
        let hard_right = apply_strip_gain([1.0, 1.0], 1.0, 1.0, 1.0, 1.0);
        assert_eq!(hard_right, [0.0, 1.0]);
        let nan_safe = apply_strip_gain([f32::NAN, 0.5], 1.0, 1.0, 1.0, 0.0);
        assert_eq!(nan_safe, [0.0, 0.5]);
    }

    #[test]
    fn stereo_ms_width_uncorrelated_preserves_rms_across_width_sweep() {
        // Exact identity at width = 1.0, exact constant-power mono at width = 0.0.
        assert_eq!(stereo_ms_width_uncorrelated([0.6, -0.2], 1.0), [0.6, -0.2]);
        let mono = stereo_ms_width_uncorrelated([1.0, 0.0], 0.0);
        assert!((mono[0] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert!((mono[1] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert_eq!(
            stereo_ms_width_uncorrelated([0.4, -0.3], f64::NAN),
            [0.4, -0.3]
        );

        // Two orthogonal unit-RMS sinusoids model uncorrelated stereo FDN taps.
        let n = 4096usize;
        for &w in &[0.0_f64, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0] {
            let mut in_e = [0.0_f64; 2];
            let mut out_e = [0.0_f64; 2];
            for i in 0..n {
                let l = (std::f64::consts::TAU * 13.0 * i as f64 / n as f64).sin();
                let r = (std::f64::consts::TAU * 29.0 * i as f64 / n as f64).cos();
                let y = stereo_ms_width_uncorrelated([l, r], w);
                in_e[0] += l * l;
                in_e[1] += r * r;
                out_e[0] += y[0] * y[0];
                out_e[1] += y[1] * y[1];
            }
            for ch in 0..2 {
                let diff_db = crate::level::lin_to_db((out_e[ch] / in_e[ch]).sqrt());
                assert!(
                    diff_db.abs() < 0.01,
                    "width={w} ch={ch}: uncorrelated RMS drifted by {diff_db:+.4} dB"
                );
            }
        }
    }

    #[test]
    fn stereo_mid_and_ms_helpers_preserve_unity_roundtrip_and_sanitize() {
        // Exact unity on mono frames (including > 1.0 headroom).
        for &v in &[-2.5_f64, -1.0, -0.25, 0.0, 0.5, 1.0, 3.5] {
            assert_eq!(stereo_mid([v, v]), v);
            assert_eq!(stereo_mid([v as f32, v as f32]), v as f32);
            assert_eq!(stereo_ms_encode([v, v]), [v, 0.0]);
            assert_eq!(stereo_ms_decode(v, 0.0), [v, v]);
            assert_eq!(stereo_ms_encode([v, -v]), [0.0, v]);
            assert_eq!(stereo_ms_decode(0.0, v), [v, -v]);
        }

        // Asymmetric stereo voltage-average mid sum.
        assert!((stereo_mid([1.0, 0.0]) - 0.5).abs() < 1e-12);
        assert!((stereo_mid([1.2, -0.4]) - 0.4).abs() < 1e-12);
        assert_eq!(stereo_mid([-1.0, 1.0]), 0.0);
        assert!((stereo_mid([1.0, 0.0]) - 0.5).abs() < 1e-6);
        assert!((stereo_mid([1.2, -0.4]) - 0.4).abs() < 1e-6);
        assert_eq!(stereo_mid([-1.0, 1.0]), 0.0);

        // Exact M/S encode <-> decode roundtrip across arbitrary stereo amplitudes.
        let vals = [-3.25_f64, -1.0, -0.3, 0.0, 0.4, 1.0, 2.75];
        for &l in &vals {
            for &r in &vals {
                let [m, s] = stereo_ms_encode([l, r]);
                assert!((m - stereo_mid([l, r])).abs() < 1e-12);
                let [rl, rr] = stereo_ms_decode(m, s);
                assert!(
                    (rl - l).abs() < 1e-12 && (rr - r).abs() < 1e-12,
                    "M/S roundtrip failed for [{l}, {r}] -> [{m}, {s}] -> [{rl}, {rr}]"
                );
            }
        }

        // Non-finite sanitization on all four helpers.
        assert_eq!(stereo_mid([f64::NAN, 0.8]), 0.4);
        assert_eq!(stereo_mid([0.8, f64::INFINITY]), 0.4);
        assert_eq!(stereo_mid([f64::NEG_INFINITY, f64::NAN]), 0.0);
        assert!((stereo_mid([f32::NAN, 0.8]) - 0.4).abs() < 1e-6);
        assert!((stereo_mid([0.8, f32::INFINITY]) - 0.4).abs() < 1e-6);
        assert_eq!(stereo_mid([f32::NEG_INFINITY, f32::NAN]), 0.0);
        assert_eq!(stereo_ms_encode([f64::NAN, 0.6]), [0.3, -0.3]);
        assert_eq!(stereo_ms_encode([0.6, f64::INFINITY]), [0.3, 0.3]);
        assert_eq!(stereo_ms_encode([f64::NAN, f64::NEG_INFINITY]), [0.0, 0.0]);
        assert_eq!(stereo_ms_decode(f64::NAN, 0.5), [0.5, -0.5]);
        assert_eq!(stereo_ms_decode(0.5, f64::INFINITY), [0.5, 0.5]);
        assert_eq!(stereo_ms_decode(f64::NEG_INFINITY, f64::NAN), [0.0, 0.0]);
    }

    #[test]
    fn duck_recovery_and_stereo_spread_behave_cleanly() {
        assert!((duck_recovery_gain(0.75, 0.0, 4800.0) - 0.25).abs() < 1e-6);
        assert!((duck_recovery_gain(0.8, 2400.0, 4800.0) - 0.8).abs() < 1e-6);
        assert_eq!(duck_recovery_gain(0.8, 4800.0, 4800.0), 1.0);
        assert_eq!(duck_recovery_gain(f32::NAN, f64::NAN, 0.0), 1.0);

        assert_eq!(apply_stereo_spread(0.5, 1.0, 0.0), [0.5, 0.5]);
        assert_eq!(apply_stereo_spread(0.5, -1.0, 1.0), [0.5, 0.0]);
        assert_eq!(apply_stereo_spread(0.5, 1.0, 1.0), [0.0, 0.5]);
        assert_eq!(
            apply_stereo_spread(f64::NAN, f64::NAN, f64::NAN),
            [0.0, 0.0]
        );
    }

    #[test]
    fn a_pan_keeps_its_power_and_its_ends_at_either_width() {
        use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4};
        for i in -40..=40 {
            let pan = f64::from(i) / 40.0;
            // A quarter turn from all left to all right, its two sides the cosine and
            // the sine of how far round it is.
            let turned = (pan + 1.0) * FRAC_PI_4;
            let [l, r] = pan_mono_equal_power(pan);
            assert!((l - turned.cos()).abs() < 1e-12 && (r - turned.sin()).abs() < 1e-12);
            assert!((l * l + r * r - 1.0).abs() < 1e-12, "{pan}");
            let [l, r] = pan_mono_equal_power(pan as f32);
            assert!((f64::from(l) - turned.cos()).abs() < 1e-6, "{pan}");
            assert!((f64::from(r) - turned.sin()).abs() < 1e-6, "{pan}");
            assert!((l * l + r * r - 1.0).abs() < 1e-6, "{pan}");
        }
        assert_eq!(pan_mono_equal_power(-1.0_f64), [1.0, 0.0]);
        assert_eq!(pan_mono_equal_power(1.0_f64), [0.0, 1.0]);
        assert_eq!(pan_mono_equal_power(-1.0_f32), [1.0, 0.0]);
        assert_eq!(pan_mono_equal_power(1.0_f32), [0.0, 1.0]);
        let [l, r] = pan_mono_equal_power(0.0_f32);
        assert!((f64::from(l) - FRAC_1_SQRT_2).abs() < 1e-7);
        assert_eq!(l, r);
    }

    #[test]
    fn a_balance_is_unity_at_its_centre_and_on_the_side_it_leans_to_at_either_width() {
        use std::f64::consts::FRAC_PI_4;
        assert_eq!(pan_stereo_balance(0.0_f64), [1.0, 1.0]);
        assert_eq!(pan_stereo_balance(0.0_f32), [1.0, 1.0]);
        for i in 1..40 {
            let pan = f64::from(i) / 40.0;
            // The side it leans from is turned down along a tangent, to nothing at the end.
            let down = ((1.0 - pan) * FRAC_PI_4).tan();
            let [l, r] = pan_stereo_balance(pan);
            assert!(r == 1.0 && (l - down).abs() < 1e-12, "{pan}");
            let [l, r] = pan_stereo_balance(-pan);
            assert!(l == 1.0 && (r - down).abs() < 1e-12, "{pan}");
            let [l, r] = pan_stereo_balance(pan as f32);
            assert!(r == 1.0 && (f64::from(l) - down).abs() < 1e-6, "{pan}");
            let [l, r] = pan_stereo_balance(-pan as f32);
            assert!(l == 1.0 && (f64::from(r) - down).abs() < 1e-6, "{pan}");
        }
        assert_eq!(pan_stereo_balance(1.0_f32), [0.0, 1.0]);
        assert_eq!(pan_stereo_balance(-1.0_f32), [1.0, 0.0]);
    }

    #[test]
    fn a_width_keeps_the_mid_and_scales_the_side_at_either_width() {
        // Mid and side are the half sum and the half difference; a width scales the side
        // by itself and both by what keeps an uncorrelated pair's power.
        let expected = |frame: [f64; 2], width: f64| {
            let (mid, side) = (0.5 * (frame[0] + frame[1]), 0.5 * (frame[0] - frame[1]));
            let keep = (2.0 / (1.0 + width * width)).sqrt();
            [(mid + side * width) * keep, (mid - side * width) * keep]
        };
        for frame in [[0.6, -0.2], [1.0, 0.0], [-0.3, 0.9]] {
            for width in [0.0, 0.25, 0.5, 0.999, 1.0005, 1.25, 1.5, 2.0] {
                let law = expected(frame, width);
                let wide = stereo_ms_width_uncorrelated(frame, width);
                for (heard, law) in wide.into_iter().zip(law) {
                    assert!((heard - law).abs() < 1e-12, "{frame:?} at {width}");
                }
                let narrow = stereo_ms_width_uncorrelated(frame.map(|x| x as f32), width as f32);
                for (heard, law) in narrow.into_iter().zip(law) {
                    assert!(
                        (f64::from(heard) - law).abs() < 1e-6,
                        "{frame:?} at {width}"
                    );
                }
            }
            // Past the widest, two, is two; at one it is the frame itself.
            assert_eq!(
                stereo_ms_width_uncorrelated(frame, 3.0),
                stereo_ms_width_uncorrelated(frame, 2.0)
            );
            assert_eq!(stereo_ms_width_uncorrelated(frame, 1.0), frame);
            let narrow = frame.map(|x| x as f32);
            assert_eq!(stereo_ms_width_uncorrelated(narrow, 1.0), narrow);
        }
    }

    #[test]
    fn a_recovery_under_a_frame_recovers_in_one_frame() {
        for recovery in [0.5, 0.0, -3.0, f64::NAN, f64::NEG_INFINITY] {
            for elapsed in [0.0, 0.25, 0.5, 1.0] {
                assert_eq!(
                    duck_recovery_gain(1.0, elapsed, recovery),
                    duck_recovery_gain(1.0, elapsed, 1.0),
                    "{recovery} at {elapsed}"
                );
            }
        }
        // Over a frame, a recovery is itself.
        assert_ne!(
            duck_recovery_gain(1.0, 0.5, 2.0),
            duck_recovery_gain(1.0, 0.5, 1.0)
        );
    }

    #[test]
    fn a_meter_holds_a_level_from_minus_one_hundred_and_forty_db_up() {
        let settled = |level: f32| {
            let mut meter = StereoMeterBallistics::new();
            for _ in 0..64 {
                meter.observe([level, level], 0.5);
            }
            meter.is_settled_zero()
        };
        for heard in [1e-5, 1e-6, 1.01e-7] {
            assert!(!settled(heard), "{heard}");
        }
        for silent in [0.99e-7, 1e-8, 0.0] {
            assert!(settled(silent), "{silent}");
        }
    }

    #[test]
    fn a_pan_or_a_gain_past_its_range_is_the_end_of_it() {
        for pan in [pan_mono_equal_power::<f64>, pan_stereo_balance::<f64>] {
            assert_eq!(pan(f64::INFINITY), pan(1.0));
            assert_eq!(pan(f64::NEG_INFINITY), pan(-1.0));
            assert_eq!(pan(f64::NAN), pan(0.0));
            assert_ne!(pan(1.0), pan(0.0));
        }
        assert_eq!(nudge_channel_gain_db(f32::INFINITY, 0.0), MAX_CHANNEL_GAIN);
        assert_eq!(nudge_channel_gain_db(f32::NEG_INFINITY, 0.0), 0.0);
        assert_eq!(nudge_channel_gain_db(f32::NAN, 0.0), 0.0);
    }
}
