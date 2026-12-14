//! The nudge steps that parameters of the same kind share.

use cadence_notation::spec::Step;

/// A gain or a bit depth in half units, two units at a coarse step.
pub(crate) const HALVES: Step<'static> = Step::quanta(2.0, 1.0, 4.0);
/// A share in hundredths, five at a coarse step.
pub(crate) const HUNDREDTHS: Step<'static> = Step::quanta(100.0, 1.0, 5.0);
/// A pan position in fiftieths, five at a coarse step.
pub(crate) const FIFTIETHS: Step<'static> = Step::quanta(50.0, 1.0, 5.0);
