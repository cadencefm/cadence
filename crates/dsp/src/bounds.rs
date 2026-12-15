//! The ranges the settings of this crate's effects are held to.
//!
//! Each effect's kernel clamps what it is given to its ranges here, and the effect's
//! parameter table reads the same constants, so the two cannot disagree about where a
//! control stops. A voice's module table reads some of them too, for a setting it shares
//! with an effect, and [`NOISE_HIGHPASS_HZ`] for a noise source's high-pass, a filter of
//! this crate that the engine's noise source runs and takes out of the path at the
//! bottom of that range.
//!
//! The other ranges a voice's modules are held to, which no effect shares, are not here:
//! they are beside the kernels that hold them, in [`crate::osc`], [`crate::lofi`],
//! [`crate::resonator`] and [`crate::filter`].

use crate::filter::LOWEST_CUTOFF_HZ;
use crate::saturate::{
    DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB, DRIVE_MIN_TONE_HZ,
};
use std::ops::RangeInclusive;

pub const TIME_STEPS: RangeInclusive<f32> = 0.5..=32.0;
pub const FEEDBACK: RangeInclusive<f32> = 0.0..=0.88;
pub const MIX: RangeInclusive<f32> = 0.0..=1.0;
pub const SIZE: RangeInclusive<f32> = 0.0..=1.0;
pub const DECAY_SECONDS: RangeInclusive<f32> = 0.2..=12.0;
pub const DAMPING_HZ: RangeInclusive<f32> = 500.0..=18000.0;
pub const PREDELAY_MS: RangeInclusive<f32> = 0.0..=120.0;
/// A delay's and a chorus's high cut. Its top asks for no filter.
pub const HIGH_CUT_HZ: RangeInclusive<f32> = 500.0..=20_000.0;
pub const WIDTH: RangeInclusive<f32> = 0.0..=1.0;
/// An equaliser's high-pass.
pub const HPF_HZ: RangeInclusive<f32> = 20.0..=600.0;
/// A noise source's high-pass, as its module's table describes it. A voice's noise takes
/// its high-pass out of the path where its setting is at the bottom of this range
/// ([`at_end_stop`]).
pub const NOISE_HIGHPASS_HZ: RangeInclusive<f32> = 20.0..=18_000.0;
pub const LOW_DB: RangeInclusive<f32> = -12.0..=12.0;
pub const MID_DB: RangeInclusive<f32> = -12.0..=12.0;
pub const HIGH_DB: RangeInclusive<f32> = -12.0..=12.0;
pub const RATE_HZ: RangeInclusive<f32> = 0.05..=6.0;
pub const DEPTH: RangeInclusive<f32> = 0.0..=1.0;
pub const DRIVE: RangeInclusive<f32> = 0.0..=1.0;
pub const TONE_HZ: RangeInclusive<f32> = DRIVE_MIN_TONE_HZ..=DRIVE_MAX_TONE_HZ;
pub const OUTPUT_DB: RangeInclusive<f32> = DRIVE_MIN_OUTPUT_DB..=DRIVE_MAX_OUTPUT_DB;
pub const CUTOFF_HZ: RangeInclusive<f32> = LOWEST_CUTOFF_HZ as f32..=18000.0;
pub const RESONANCE: RangeInclusive<f32> = 0.0..=0.95;
pub const THRESHOLD_DB: RangeInclusive<f32> = -48.0..=0.0;
pub const RATIO: RangeInclusive<f32> = 1.0..=20.0;
pub const ATTACK_MS: RangeInclusive<f32> = 0.5..=100.0;
pub const RELEASE_MS: RangeInclusive<f32> = 10.0..=1000.0;
pub const MAKEUP_DB: RangeInclusive<f32> = -6.0..=24.0;
pub const ENV_AMOUNT_OCTAVES: RangeInclusive<f32> = -4.0..=4.0;
pub const ENV_DECAY_MS: RangeInclusive<f32> = 15.0..=1500.0;
pub const MID_HZ: RangeInclusive<f32> = 160.0..=6000.0;
pub const MID_Q: RangeInclusive<f32> = 0.3..=8.0;
pub const CEILING_DB: RangeInclusive<f32> = -18.0..=-0.1;
pub const INPUT_DRIVE_DB: RangeInclusive<f32> = 0.0..=24.0;
pub const ASYMMETRY: RangeInclusive<f32> = -1.0..=1.0;

/// The end of a setting's range at which a cut asks for nothing: the top of a low-pass's
/// or a high cut's cutoff, the bottom of a high-pass's or of a resonance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Top,
    Bottom,
}

/// Whether `setting` stands at `end` of `range`, or past it. A setting that is not a
/// number stands at neither end.
///
/// This is the one rule that takes a cut out of the path: a filter stage, a high cut,
/// the equaliser's high-pass and a noise's filters each ask it of their settings as they
/// are asked for, never of where something that moves them has taken them.
#[inline]
pub fn at_end_stop(range: &RangeInclusive<f32>, end: End, setting: f64) -> bool {
    match end {
        End::Top => setting >= f64::from(*range.end()),
        End::Bottom => setting <= f64::from(*range.start()),
    }
}

#[cfg(test)]
mod tests {
    use super::{at_end_stop, End};

    #[test]
    fn a_setting_is_at_an_end_stop_exactly_at_that_end_and_past_it() {
        let range = 20.0..=20_000.0;
        assert!(at_end_stop(&range, End::Top, 20_000.0));
        assert!(at_end_stop(&range, End::Top, 1e9));
        assert!(!at_end_stop(&range, End::Top, 19_999.999));
        assert!(at_end_stop(&range, End::Bottom, 20.0));
        assert!(at_end_stop(&range, End::Bottom, -1.0));
        assert!(!at_end_stop(&range, End::Bottom, 20.000_001));
        let resonance = 0.0..=0.95;
        assert!(at_end_stop(&resonance, End::Bottom, 0.0));
        assert!(!at_end_stop(&resonance, End::Bottom, 1e-9));
        for end in [End::Top, End::Bottom] {
            assert!(!at_end_stop(&range, end, f64::NAN));
        }
    }
}
