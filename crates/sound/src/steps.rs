//! The nudge steps that more than one parameter of this crate moves by, each named
//! once by what it moves at a fine stride and at a coarse one, and read by every table
//! that nudges by it. A step only one parameter moves by is written beside it.

use cadence_notation::spec::Step;

/// One at either stride: a count.
pub(crate) const ONE: Step<'static> = Step::whole(1.0);
/// One, ten at a coarse step: cents, or milliseconds of a predelay.
pub(crate) const ONE_OR_TEN: Step<'static> = Step::whole(10.0);
/// One, twelve at a coarse step: a semitone, or an octave.
pub(crate) const ONE_OR_TWELVE: Step<'static> = Step::whole(12.0);
/// Five, fifty at a coarse step: milliseconds.
pub(crate) const FIVE_OR_FIFTY: Step<'static> = Step::quanta(1.0, 5.0, 50.0);
/// A half, two at a coarse step: decibels, or bits.
pub(crate) const HALF_OR_TWO: Step<'static> = Step::quanta(2.0, 1.0, 4.0);
/// A half, five at a coarse step: milliseconds of a short time.
pub(crate) const HALF_OR_FIVE: Step<'static> = Step::quanta(2.0, 1.0, 10.0);
/// A tenth, a half at a coarse step.
pub(crate) const TENTH_OR_HALF: Step<'static> = Step::quanta(10.0, 1.0, 5.0);
/// A twentieth, a half at a coarse step: octaves a filter is swept by.
pub(crate) const TWENTIETH_OR_HALF: Step<'static> = Step::quanta(20.0, 1.0, 10.0);
/// A fiftieth, a tenth at a coarse step: a place between left and right.
pub(crate) const FIFTIETH_OR_TENTH: Step<'static> = Step::quanta(50.0, 1.0, 5.0);
/// A hundredth, a tenth at a coarse step.
pub(crate) const HUNDREDTH_OR_TENTH: Step<'static> = Step::quanta(100.0, 1.0, 10.0);
/// Two hundredths, a tenth at a coarse step: what a cable carries.
pub(crate) const TWO_HUNDREDTHS_OR_TENTH: Step<'static> = Step::quanta(100.0, 2.0, 10.0);
/// A tenth more, or a half more at a coarse step: a frequency or a time of a module,
/// spread by ratio.
pub(crate) const TENTH_OR_HALF_MORE: Step<'static> = Step::ratio(1.10, 1.5);

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_notation::spec::{Direction, Spec, Stride};
    use cadence_notation::unit;

    /// Where `step` moves a value of 3 up to, at a fine stride and at a coarse one.
    fn from_three(step: Step<'static>) -> (f32, f32) {
        let spec = Spec::linear(-1_000.0, 1_000.0, &unit::Milliseconds, step);
        let to = |stride| spec.nudge(3.0, Direction::Up, stride);
        (to(Stride::Fine), to(Stride::Coarse))
    }

    #[test]
    fn each_step_moves_by_the_figures_it_is_named_for() {
        assert_eq!(from_three(ONE), (4.0, 4.0));
        assert_eq!(from_three(ONE_OR_TEN), (4.0, 13.0));
        assert_eq!(from_three(ONE_OR_TWELVE), (4.0, 15.0));
        assert_eq!(from_three(FIVE_OR_FIFTY), (8.0, 53.0));
        assert_eq!(from_three(HALF_OR_TWO), (3.5, 5.0));
        assert_eq!(from_three(HALF_OR_FIVE), (3.5, 8.0));
        assert_eq!(from_three(TENTH_OR_HALF), (3.1, 3.5));
        assert_eq!(from_three(TWENTIETH_OR_HALF), (3.05, 3.5));
        assert_eq!(from_three(FIFTIETH_OR_TENTH), (3.02, 3.1));
        assert_eq!(from_three(HUNDREDTH_OR_TENTH), (3.01, 3.1));
        assert_eq!(from_three(TWO_HUNDREDTHS_OR_TENTH), (3.02, 3.1));
        let more = Spec::logarithmic(1.0, 1_000.0, &unit::Hertz, TENTH_OR_HALF_MORE);
        let to = |stride| more.nudge(100.0, Direction::Up, stride);
        let (fine, coarse) = (to(Stride::Fine), to(Stride::Coarse));
        let near = |to: f32, figure: f32| (to - figure).abs() < 1e-3;
        assert!(near(fine, 110.0) && near(coarse, 150.0), "{fine} {coarse}");
    }
}
