//! Where automation lanes are read on the transport.

use cadence_playback::moving::{Moving, Ramp};
use cadence_playback::score::Score;

/// A place where automation lanes are evaluated: either at a floating-point step
/// position on the transport, or at a clamped fraction `0.0..=1.0` within a single
/// step (so held lanes never peek into the next step even at `frac == 1.0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LanePos {
    At(f64),
    WithinStep { step: u64, frac: f32 },
}

impl LanePos {
    /// Resolve this place against `score`'s end rule (holding the last step on songs
    /// that end, wrapping on looping songs and live windows).
    #[inline]
    pub(crate) fn for_score(self, score: &Score) -> Self {
        match self {
            Self::At(position) => Self::At(score.lanes_at(position)),
            Self::WithinStep { step, frac } => {
                let (step, frac) = score.lanes_within_step(step, frac);
                Self::WithinStep { step, frac }
            }
        }
    }

    /// Evaluate `moving` at this place.
    #[inline]
    pub(crate) fn read<T: Ramp>(self, moving: &Moving<T>) -> T {
        match self {
            Self::At(position) => moving.at(position),
            Self::WithinStep { step, frac } => moving.at_within_step(step, frac),
        }
    }
}
