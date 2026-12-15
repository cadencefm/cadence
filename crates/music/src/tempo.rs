//! Song length as a checked value.

use crate::time::MAX_STEPS_PER_BAR;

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
}
