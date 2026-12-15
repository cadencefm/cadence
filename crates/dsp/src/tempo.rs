//! Tempo: a checked value, and how long a step lasts at it.
//!
//! It is defined here because a delay, a filter pattern and an LFO keep time with the
//! song, and nothing lies below this crate.

use crate::finite::sanitize_clamp;

/// A tempo in beats a minute, from [`Bpm::MIN`] to [`Bpm::MAX`].
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Bpm(f64);

impl Default for Bpm {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Bpm {
    pub const MIN: Self = Self(20.0);
    pub const MAX: Self = Self(300.0);
    pub const DEFAULT: Self = Self(120.0);

    pub fn new(bpm: f64) -> Option<Self> {
        (Self::MIN.0..=Self::MAX.0)
            .contains(&bpm)
            .then_some(Self(bpm))
    }

    /// The tempo nearest a number: one out of range stops at the end it is past, however
    /// far past it, and one that is not a number is the default.
    pub fn clamped(bpm: f64) -> Self {
        Self(sanitize_clamp(
            bpm,
            Self::MIN.0,
            Self::MAX.0,
            Self::DEFAULT.0,
        ))
    }

    pub const fn as_f64(self) -> f64 {
        self.0
    }

    pub const fn as_f32(self) -> f32 {
        self.0 as f32
    }

    /// How many seconds a sixteenth-note step lasts.
    pub fn step_seconds(self) -> f64 {
        15.0 / self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tempo_is_a_number_in_range() {
        assert_eq!(Bpm::new(20.0), Some(Bpm::MIN));
        assert_eq!(Bpm::new(300.0), Some(Bpm::MAX));
        for not_one in [19.9, 300.1, f64::NAN, f64::INFINITY] {
            assert_eq!(Bpm::new(not_one), None);
        }
        assert_eq!(Bpm::clamped(1000.0), Bpm::MAX);
        assert_eq!(Bpm::clamped(0.0), Bpm::MIN);
        assert_eq!(Bpm::clamped(f64::NAN), Bpm::DEFAULT);
        assert_eq!(Bpm::clamped(f64::INFINITY), Bpm::MAX);
        assert_eq!(Bpm::clamped(f64::NEG_INFINITY), Bpm::MIN);
        assert_eq!(
            (Bpm::clamped(124.5).as_f64(), Bpm::clamped(124.5).as_f32()),
            (124.5, 124.5)
        );
        assert_eq!(Bpm::clamped(120.0).step_seconds(), 0.125);
    }
}
