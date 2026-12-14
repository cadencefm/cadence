//! Tempo and song length as checked values.

use crate::time::MAX_STEPS_PER_BAR;
use cadence_dsp::math::{
    sanitize_bpm, step_seconds_at_bpm, DEFAULT_TEMPO_BPM, MAX_TEMPO_BPM, MIN_TEMPO_BPM,
};

/// The most bars a song may have.
pub const MAX_BARS: usize = 2048;
/// The most steps a song may have: every bar as long as a bar may be.
pub const MAX_SONG_STEPS: usize = MAX_BARS * MAX_STEPS_PER_BAR;

/// How many bars a song is: at least one and no more than [`MAX_BARS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BarCount(usize);

impl BarCount {
    pub const fn new(bars: usize) -> Option<Self> {
        if 1 <= bars && bars <= MAX_BARS {
            Some(Self(bars))
        } else {
            None
        }
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

impl Default for BarCount {
    fn default() -> Self {
        Self(16)
    }
}

/// A tempo in beats a minute, from [`Bpm::MIN`] to [`Bpm::MAX`].
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Bpm(f64);

impl Default for Bpm {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Bpm {
    pub const MIN: Self = Self(MIN_TEMPO_BPM);
    pub const MAX: Self = Self(MAX_TEMPO_BPM);
    pub const DEFAULT: Self = Self(DEFAULT_TEMPO_BPM);

    pub fn new(bpm: f64) -> Option<Self> {
        (Self::MIN.0..=Self::MAX.0)
            .contains(&bpm)
            .then_some(Self(bpm))
    }

    /// The tempo nearest a number: one out of range stops at the end it is past, and
    /// one that is no number is the default.
    pub fn clamped(bpm: f64) -> Self {
        Self(sanitize_bpm(bpm))
    }

    pub const fn as_f64(self) -> f64 {
        self.0
    }

    pub const fn as_f32(self) -> f32 {
        self.0 as f32
    }

    /// How many seconds a sixteenth-note step lasts.
    pub fn step_seconds(self) -> f64 {
        step_seconds_at_bpm(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_from_one_bar_to_the_most() {
        assert_eq!(BarCount::new(1).map(BarCount::get), Some(1));
        assert_eq!(BarCount::new(MAX_BARS).map(BarCount::get), Some(MAX_BARS));
        assert_eq!(
            (BarCount::new(0), BarCount::new(MAX_BARS + 1)),
            (None, None)
        );
        assert_eq!(BarCount::default().get(), 16);
    }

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
        assert_eq!(
            (Bpm::clamped(124.5).as_f64(), Bpm::clamped(124.5).as_f32()),
            (124.5, 124.5)
        );
        assert_eq!(Bpm::clamped(120.0).step_seconds(), 0.125);
    }
}
