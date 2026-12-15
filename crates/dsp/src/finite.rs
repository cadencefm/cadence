//! Keeping a value a number, and in range.

use crate::float::Float;

/// The value, or zero if it is not a number or has no end.
#[inline]
pub fn sanitize_sample<F: Float>(x: F) -> F {
    if x.is_finite() {
        x
    } else {
        F::ZERO
    }
}

/// A stereo frame with whatever is not a number, or has no end, replaced by zero.
#[inline]
pub fn sanitize_frame<F: Float>(frame: [F; 2]) -> [F; 2] {
    [sanitize_sample(frame[0]), sanitize_sample(frame[1])]
}

/// A value held to `0.0..=1.0`; one that is not a number reads as zero, and one with no
/// end as the end it is past.
#[inline]
pub fn sanitize_unit<F: Float>(x: F) -> F {
    sanitize_clamp(x, F::ZERO, F::ONE, F::ZERO)
}

/// A value held to `lo..=hi`: one past either end is that end, however far past it, and
/// one that is not a number reads as `fallback`, held to the same range, where a fallback
/// that is not a number is the lower end. A range given with its ends the wrong way round
/// is its lower end alone. It never stops, whatever it is given.
#[inline]
pub fn sanitize_clamp<F: Float>(x: F, lo: F, hi: F, fallback: F) -> F {
    let hi = hi.max(lo);
    // One comparison holds a number: what fails both is not one.
    if x >= lo {
        x.min(hi)
    } else if x < lo {
        lo
    } else {
        fallback.max(lo).min(hi)
    }
}

/// A level, which may be any finite value: one with no end is the largest finite value
/// on its side, and one that is not a number is silence.
#[inline]
pub fn sanitize_level<F: Float>(x: F) -> F {
    sanitize_clamp(x, -F::MAX, F::MAX, F::ZERO)
}

/// A stereo frame of levels, each held as [`sanitize_level`] holds one.
#[inline]
pub fn sanitize_level_frame<F: Float>(frame: [F; 2]) -> [F; 2] {
    [sanitize_level(frame[0]), sanitize_level(frame[1])]
}

/// A value held to `lo` and above, for a setting with a bottom and no top, where a value
/// with no end cannot be used: one under the bottom, one that is not a number, and one
/// with no end are each the bottom, there being no top for one with no end to be at.
///
/// It is for a filter's Q, a compressor's knee, a loop's crossfade, a recovery time, the
/// bottom of a gliding range, a song position and a clock's rate. Where the path a
/// setting feeds has a top, as an oscillator's frequency has the highest the rate holds,
/// the setting is held to it with [`sanitize_clamp`] instead, so one with no end is the
/// top.
#[inline]
pub fn sanitize_at_least<F: Float>(x: F, lo: F) -> F {
    if x.is_finite() && x > lo {
        x
    } else {
        lo
    }
}

/// The value, or zero if it is not a number, has no end, or is smaller in size than
/// [`Float::DENORMAL_FLOOR`], where it is taken for zero before it can become subnormal.
///
/// A recursive kernel's state is passed through this, so state decaying towards zero is
/// zero once it is below the floor, and never runs subnormal.
#[inline]
pub fn flush_denormal<F: Float>(x: F) -> F {
    if !x.is_finite() || x.abs() < F::DENORMAL_FLOOR {
        F::ZERO
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_with_no_end_is_the_largest_there_is_and_one_that_is_not_a_number_is_silence() {
        assert_eq!(sanitize_level(f32::INFINITY), f32::MAX);
        assert_eq!(sanitize_level(f32::NEG_INFINITY), -f32::MAX);
        assert_eq!(sanitize_level(f64::INFINITY), f64::MAX);
        assert_eq!(sanitize_level(f32::NAN), 0.0);
        for level in [f32::MAX, -f32::MAX, 1e30, -0.25, 0.0, f32::MIN_POSITIVE] {
            assert_eq!(sanitize_level(level), level);
        }
        assert_eq!(
            sanitize_level_frame([f32::INFINITY, f32::NAN]),
            [f32::MAX, 0.0]
        );
    }

    #[test]
    fn what_is_not_a_number_reads_as_zero() {
        assert_eq!(sanitize_sample(f32::NAN), 0.0);
        assert_eq!(sanitize_sample(f32::INFINITY), 0.0);
        assert_eq!(sanitize_sample(f64::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_sample(0.25_f32), 0.25);
        assert_eq!(sanitize_frame([f32::NAN, 0.5]), [0.0, 0.5]);
    }

    #[test]
    fn what_is_too_small_to_stay_normal_reads_as_zero() {
        assert_eq!(flush_denormal(1e-25_f32), 0.0);
        assert_eq!(flush_denormal(-1e-30_f32), 0.0);
        assert_eq!(flush_denormal(f32::NAN), 0.0);
        assert_eq!(flush_denormal(1e-10_f32), 1e-10);
        assert_eq!(flush_denormal(1e-25_f64), 0.0);
        assert_eq!(flush_denormal(f64::INFINITY), 0.0);
        assert_eq!(flush_denormal(1e-18_f64), 1e-18);
    }

    #[test]
    fn sanitize_clamp_guards_non_finite_and_out_of_range_inputs() {
        assert_eq!(sanitize_clamp(0.5, 0.0, 1.0, 0.25), 0.5);
        assert_eq!(sanitize_clamp(-5.0, 0.0, 1.0, 0.25), 0.0);
        assert_eq!(sanitize_clamp(5.0, 0.0, 1.0, 0.25), 1.0);
        assert_eq!(sanitize_clamp(f32::NAN, 0.0, 1.0, 0.25), 0.25);
        assert_eq!(sanitize_clamp(f32::INFINITY, 0.0, 1.0, 2.0), 1.0);
        assert_eq!(sanitize_clamp(f32::NEG_INFINITY, 0.0, 1.0, -2.0), 0.0);

        assert_eq!(sanitize_clamp(440.0, 20.0, 20_000.0, 1_000.0), 440.0);
        assert_eq!(sanitize_clamp(f64::NAN, 20.0, 20_000.0, 1_000.0), 1_000.0);
        // What has no end is past the end, and only what is not a number falls back.
        assert_eq!(
            sanitize_clamp(f64::INFINITY, 20.0, 20_000.0, 1_000.0),
            20_000.0
        );
        assert_eq!(sanitize_unit(f32::INFINITY), 1.0);
        assert_eq!(sanitize_unit(f32::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_unit(f32::NAN), 0.0);
        assert_eq!(sanitize_clamp(f64::NEG_INFINITY, 20.0, 20_000.0, 5.0), 20.0);
    }

    #[test]
    fn a_fallback_is_held_to_the_range_and_a_range_given_backwards_is_its_lower_end() {
        assert_eq!(sanitize_clamp(f64::NAN, 0.0, 1.0, 5.0), 1.0);
        assert_eq!(sanitize_clamp(f64::NAN, 0.0, 1.0, -5.0), 0.0);
        for value in [-1.0, 5.0, 20.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(sanitize_clamp(value, 10.0, 0.0, 3.0), 10.0, "{value}");
        }
        // A fallback that is not a number is the lower end, at either width.
        assert_eq!(sanitize_clamp(f64::NAN, 2.0, 4.0, f64::NAN), 2.0);
        assert_eq!(sanitize_clamp(f32::NAN, 2.0, 4.0, f32::NAN), 2.0);
        // A value at either end, or one with no sign of its nothing, is itself.
        assert_eq!(sanitize_clamp(2.0_f32, 2.0, 4.0, 3.0), 2.0);
        assert_eq!(sanitize_clamp(4.0_f64, 2.0, 4.0, 3.0), 4.0);
        assert_eq!(
            sanitize_clamp(-0.0_f64, 0.0, 1.0, 0.5).to_bits(),
            (-0.0_f64).to_bits()
        );
    }

    #[test]
    fn a_range_whose_ends_are_not_numbers_never_stops() {
        for x in [0.5, f64::NAN, f64::INFINITY] {
            assert!(!sanitize_clamp(x, f64::NAN, 1.0, 0.5).is_infinite());
            assert!(!sanitize_clamp(x, f64::NAN, f64::NAN, 0.5).is_infinite());
            let _ = sanitize_clamp(x as f32, f32::NAN, f32::NAN, f32::NAN);
        }
    }

    #[test]
    fn a_setting_with_no_top_is_its_bottom_when_under_it_not_a_number_or_endless() {
        for lo in [0.0, 0.1, 1.0] {
            assert_eq!(sanitize_at_least(lo + 2.5, lo), lo + 2.5);
            assert_eq!(sanitize_at_least(lo, lo), lo);
            assert_eq!(sanitize_at_least(lo - 0.05, lo), lo);
            assert_eq!(sanitize_at_least(-1e9, lo), lo);
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                assert_eq!(sanitize_at_least(value, lo), lo, "{value} over {lo}");
            }
        }
        // However far above the bottom, a number is itself, at either width.
        assert_eq!(sanitize_at_least(f64::MAX, 0.0), f64::MAX);
        assert_eq!(sanitize_at_least(f32::MAX, 0.0), f32::MAX);
        assert_eq!(sanitize_at_least(f32::INFINITY, 0.5), 0.5);
        assert_eq!(
            sanitize_at_least(-0.0_f32, 0.0).to_bits(),
            0.0_f32.to_bits()
        );
    }

    #[test]
    fn what_is_not_a_number_or_has_no_end_is_no_sample() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(sanitize_sample(value), 0.0);
            assert_eq!(sanitize_frame([value, 0.5]), [0.0, 0.5]);
            assert_eq!(flush_denormal(value), 0.0);
        }
        assert_eq!(sanitize_sample(-0.25), -0.25);
        assert_eq!(flush_denormal(1e-310_f64), 0.0);
        assert_eq!(flush_denormal(0.25_f64), 0.25);
    }
}
