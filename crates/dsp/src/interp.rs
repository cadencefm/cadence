//! Reading between samples.

use crate::float::Float;

/// The value `frac` of the way from `x0` to `x1`, on the cubic through four samples
/// that passes through both (Catmull-Rom).
#[inline]
pub fn hermite4<F: Float>(xm1: F, x0: F, x1: F, x2: F, frac: F) -> F {
    let half = F::of(0.5);
    let c0 = x0;
    let c1 = half * (x1 - xm1);
    let c2 = xm1 - F::of(2.5) * x0 + F::of(2.0) * x1 - half * x2;
    let c3 = half * (x2 - xm1) + F::of(1.5) * (x0 - x1);
    ((c3 * frac + c2) * frac + c1) * frac + c0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_straight_line_is_read_exactly_and_the_ends_are_the_samples() {
        for t in [0.0_f64, 0.25, 0.5, 0.75, 1.0] {
            let wide = hermite4(-1.0, 0.0, 1.0, 2.0, t);
            assert!((wide - t).abs() < 1e-12, "t={t}: got {wide}");
            let narrow = hermite4(-1.0, 0.0, 1.0, 2.0, t as f32);
            assert!((narrow - t as f32).abs() < 1e-6, "t={t}: got {narrow}");
        }
        assert_eq!(hermite4(0.3, -0.7, 0.9, -0.2, 0.0_f64), -0.7);
        assert!((hermite4(0.3, -0.7, 0.9, -0.2, 1.0_f64) - 0.9).abs() < 1e-12);
        assert_eq!(hermite4(0.3, -0.7, 0.9, -0.2, 0.0_f32), -0.7);
        assert!((hermite4(0.3, -0.7, 0.9, -0.2, 1.0_f32) - 0.9).abs() < 1e-6);
    }
}
