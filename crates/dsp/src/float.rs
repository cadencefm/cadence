//! The two widths a kernel works in.

use std::ops::{Add, Div, Mul, Neg, Sub};

mod sealed {
    pub trait Sealed {}
    impl Sealed for f32 {}
    impl Sealed for f64 {}
}

/// A sample, a coefficient or a setting, as `f32` or as `f64`.
///
/// The crate's helpers are written once over this, so the two widths cannot come to
/// disagree about a floor or a rule.
pub trait Float:
    sealed::Sealed
    + Copy
    + PartialOrd
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
{
    const ZERO: Self;
    const ONE: Self;
    /// The largest finite value of this width.
    const MAX: Self;
    /// A magnitude below this is taken for zero before it can become subnormal.
    const DENORMAL_FLOOR: Self;
    /// How near its target, as a share of the target, a smoothed value has arrived.
    const SETTLED: Self;

    /// The nearest value of this width.
    fn of(value: f64) -> Self;
    fn is_finite(self) -> bool;
    fn is_nan(self) -> bool;
    fn abs(self) -> Self;
    fn powf(self, exponent: Self) -> Self;
    fn log10(self) -> Self;
    fn sqrt(self) -> Self;
    fn sin(self) -> Self;
    fn cos(self) -> Self;
    fn tan(self) -> Self;
    fn round(self) -> Self;
    /// What is left of the value after taking out as many whole `divisor`s as fit, so
    /// that it lies from zero up to `divisor`. A value a hair under a whole number of
    /// them leaves what rounds to `divisor` itself, at either width.
    fn rem_euclid(self, divisor: Self) -> Self;
    fn max(self, other: Self) -> Self;
    fn min(self, other: Self) -> Self;
    fn clamp(self, low: Self, high: Self) -> Self;
}

macro_rules! float {
    ($width:ty, settled: $settled:literal) => {
        impl Float for $width {
            const ZERO: Self = 0.0;
            const ONE: Self = 1.0;
            const MAX: Self = <$width>::MAX;
            const DENORMAL_FLOOR: Self = 1e-24;
            const SETTLED: Self = $settled;

            #[inline]
            fn of(value: f64) -> Self {
                value as $width
            }
            #[inline]
            fn is_finite(self) -> bool {
                <$width>::is_finite(self)
            }
            #[inline]
            fn is_nan(self) -> bool {
                <$width>::is_nan(self)
            }
            #[inline]
            fn abs(self) -> Self {
                <$width>::abs(self)
            }
            #[inline]
            fn powf(self, exponent: Self) -> Self {
                <$width>::powf(self, exponent)
            }
            #[inline]
            fn log10(self) -> Self {
                <$width>::log10(self)
            }
            #[inline]
            fn sqrt(self) -> Self {
                <$width>::sqrt(self)
            }
            #[inline]
            fn sin(self) -> Self {
                <$width>::sin(self)
            }
            #[inline]
            fn cos(self) -> Self {
                <$width>::cos(self)
            }
            #[inline]
            fn tan(self) -> Self {
                <$width>::tan(self)
            }
            #[inline]
            fn round(self) -> Self {
                <$width>::round(self)
            }
            #[inline]
            fn rem_euclid(self, divisor: Self) -> Self {
                <$width>::rem_euclid(self, divisor)
            }
            #[inline]
            fn max(self, other: Self) -> Self {
                <$width>::max(self, other)
            }
            #[inline]
            fn min(self, other: Self) -> Self {
                <$width>::min(self, other)
            }
            #[inline]
            fn clamp(self, low: Self, high: Self) -> Self {
                <$width>::clamp(self, low, high)
            }
        }
    };
}

float!(f32, settled: 1e-6);
float!(f64, settled: 1e-12);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_written_once_is_the_same_number_at_either_width() {
        for (wide, narrow) in [(1e-6, 1e-6_f32), (1e-7, 1e-7_f32), (0.001, 0.001_f32)] {
            assert_eq!(f32::of(wide).to_bits(), narrow.to_bits());
        }
        assert_eq!(f64::of(1e-6), 1e-6);
    }
}
