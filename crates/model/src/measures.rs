//! The measures a transform, a lane and the conductor share.
//!
//! A transposition is one thing whether a transform, a lane or a placement holds it, and
//! so is a dynamic and a swing. Each is specified here once.

use cadence_notation::spec::{Spec, Step};
use cadence_notation::unit;

/// A swing, written as a share and read from `straight` as none.
const SWING_UNIT: unit::Percent = unit::Percent {
    signed: false,
    zero_words: &["straight"],
    hint: "a ratio or % (e.g. 0.18, 18%, straight)",
};

/// Semitones up or down, an octave at a coarse step.
pub const TRANSPOSE: Spec<'static> =
    Spec::whole(-96.0, 96.0, &unit::Semitones::WHOLE, Step::whole(12.0)).resting_at(0.0);

/// How hard notes are played, as a share of how they were written.
pub const DYNAMICS: Spec<'static> = Spec::linear(
    0.0,
    2.0,
    &unit::Percent::PLAIN,
    Step::quanta(100.0, 5.0, 20.0),
)
.resting_at(1.0);

/// How late every second sixteenth falls, as a share of a step.
pub const SWING: Spec<'static> =
    Spec::linear(0.0, 0.45, &SWING_UNIT, Step::quanta(100.0, 1.0, 5.0)).resting_at(0.0);

/// The tempo a new song has, and the one a tempo setting rests at.
pub const SONG_TEMPO: f32 = 128.0;
