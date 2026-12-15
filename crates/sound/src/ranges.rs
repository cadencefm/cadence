//! Specifications made from a range held by a constant, so that a table names the
//! range and never writes its ends again.

use cadence_notation::spec::{Spec, Step};
use cadence_notation::unit::{self, Unit};
use std::ops::RangeInclusive;

/// A value of `unit` anywhere along `range`, moving evenly, nudged by `step`.
pub(crate) const fn linear(
    range: RangeInclusive<f32>,
    unit: &'static dyn Unit,
    step: Step<'static>,
) -> Spec<'static> {
    Spec::linear(*range.start(), *range.end(), unit, step)
}

/// A value of `unit` anywhere along `range`, moving by ratio, nudged by `step`.
pub(crate) const fn logarithmic(
    range: RangeInclusive<f32>,
    unit: &'static dyn Unit,
    step: Step<'static>,
) -> Spec<'static> {
    Spec::logarithmic(*range.start(), *range.end(), unit, step)
}

/// A whole number of `unit` along `range`, nudged by `step`.
pub(crate) const fn whole(
    range: RangeInclusive<f32>,
    unit: &'static dyn Unit,
    step: Step<'static>,
) -> Spec<'static> {
    Spec::whole(*range.start(), *range.end(), unit, step)
}

/// A share held to `range`, read as a percentage and nudged as [`Spec::SHARE`] is.
pub(crate) const fn share(range: RangeInclusive<f32>) -> Spec<'static> {
    linear(range, &unit::Percent::PLAIN, Step::HUNDREDTHS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_notation::spec::{Direction, Refusal, Stride};

    /// Where a specification's range runs from and to.
    fn ends(spec: &Spec<'_>) -> (f32, f32) {
        (spec.span().low, spec.span().high)
    }

    #[test]
    fn a_linear_range_moves_evenly_between_its_ends() {
        let spec = linear(-24.0..=12.0, &unit::Decibels, Step::HUNDREDTHS);
        assert_eq!(ends(&spec), (-24.0, 12.0));
        assert_eq!(spec.denormalize(0.5), -6.0);
        assert_eq!(spec.denormalize(0.25), -15.0);
    }

    #[test]
    fn a_logarithmic_range_moves_by_ratio_so_halfway_is_the_geometric_mean() {
        let spec = logarithmic(20.0..=20_000.0, &unit::Hertz, Step::ratio(1.1, 1.5));
        assert_eq!(ends(&spec), (20.0, 20_000.0));
        // Halfway along 20 Hz to 20 kHz is the square root of 400,000: 632.46 Hz.
        let half = spec.denormalize(0.5);
        assert!((half - 632.456).abs() < 0.01, "{half}");
        // A quarter of the way is where 20 Hz has been multiplied by 1000 to the quarter.
        let quarter = spec.denormalize(0.25);
        assert!((quarter - 112.468).abs() < 0.01, "{quarter}");
    }

    #[test]
    fn a_whole_range_holds_whole_numbers_only() {
        let spec = whole(0.0..=10.0, &unit::Note, Step::whole(4.0));
        assert_eq!(ends(&spec), (0.0, 10.0));
        assert_eq!(spec.check(3.0), Ok(3.0));
        assert_eq!(spec.check(3.5), Err(Refusal::NotWhole));
        assert_eq!(spec.denormalize(0.44), 4.0);
        assert_eq!(spec.nudge(3.0, Direction::Up, Stride::Fine), 4.0);
        assert_eq!(spec.nudge(3.0, Direction::Up, Stride::Coarse), 7.0);
    }

    #[test]
    fn a_share_reads_as_a_percentage_and_moves_by_a_hundredth_or_a_twentieth() {
        let spec = share(0.0..=0.88);
        assert_eq!(ends(&spec), (0.0, 0.88));
        assert_eq!(spec.write(0.5), "50%");
        assert_eq!(spec.nudge(0.5, Direction::Up, Stride::Fine), 0.51);
        assert_eq!(spec.nudge(0.5, Direction::Up, Stride::Coarse), 0.55);
        assert_eq!(spec.nudge(0.5, Direction::Down, Stride::Coarse), 0.45);
    }
}
