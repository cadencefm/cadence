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
