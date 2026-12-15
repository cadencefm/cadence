//! The ranges the settings of this crate's effects are held to.
//!
//! Each effect's kernel clamps what it is given to its ranges here, and the effect's
//! parameter table reads the same constants, so the two cannot disagree about where a
//! control stops. A voice's module table reads some of them too, for a setting it shares
//! with an effect, and [`NOISE_HIGHPASS_HZ`] for a noise source's high-pass, which no
//! kernel here holds.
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
/// A noise source's high-pass, as its module's table describes it. No kernel holds a
/// high-pass to it: a voice's noise takes its high-pass out of the path at
/// [`crate::biquad::HIGH_PASS_OFF_HZ`], half a hertz above the bottom of [`HPF_HZ`].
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
