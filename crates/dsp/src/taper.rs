//! A control's travel laid over a range by ratio, so equal moves are equal ratios.

use crate::finite::{sanitize_clamp, sanitize_unit};

/// Map a value in `[lo, hi]` logarithmically onto normalized `[0.0, 1.0]`. A value past
/// either end is that end, and one that is not a number is the bottom.
#[inline]
pub fn log_to_norm(val: f32, lo: f32, hi: f32) -> f32 {
    let lo = lo.max(f32::MIN_POSITIVE);
    let hi = hi.max(lo);
    if (hi - lo).abs() <= f32::EPSILON {
        return 0.0;
    }
    let clamped = sanitize_clamp(val, lo, hi, lo);
    ((clamped.ln() - lo.ln()) / (hi.ln() - lo.ln())).clamp(0.0, 1.0)
}

/// Map a normalized `[0.0, 1.0]` coordinate logarithmically onto `[lo, hi]`.
#[inline]
pub fn norm_to_log(norm: f32, lo: f32, hi: f32) -> f32 {
    let lo = lo.max(f32::MIN_POSITIVE);
    let hi = hi.max(lo);
    let n = sanitize_unit(norm);
    (lo.ln() + n * (hi.ln() - lo.ln())).exp().clamp(lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_norm_roundtrip_across_bounds() {
        let lo = 20.0_f32;
        let hi = 20_000.0_f32;
        for n in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
            let v = norm_to_log(n, lo, hi);
            let rt = log_to_norm(v, lo, hi);
            assert!((rt - n).abs() < 1e-5, "n={n}, v={v}, rt={rt}");
        }
        assert!((norm_to_log(0.5, 100.0, 10_000.0) - 1000.0).abs() < 1e-3);
        assert_eq!(log_to_norm(f32::NAN, lo, hi), 0.0);
        assert_eq!(log_to_norm(f32::NEG_INFINITY, lo, hi), 0.0);
        assert_eq!(log_to_norm(f32::INFINITY, lo, hi), 1.0);
        assert_eq!(log_to_norm(hi * 2.0, lo, hi), 1.0);
        assert_eq!(norm_to_log(f32::NAN, lo, hi), lo);
    }
}
