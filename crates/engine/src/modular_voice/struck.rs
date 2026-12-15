//! How hard a note is struck.

use cadence_dsp::finite::sanitize_sample;

/// How hard a note is struck, from nothing to all.
///
/// Made where a note enters the engine, by whichever way it is played, and in range
/// from then on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Struck(f32);

impl Struck {
    pub const NOT_AT_ALL: Self = Self(0.0);

    /// How hard a note is struck at `velocity`: past either end of the range, as
    /// hard as that end, and not at all when it is no number.
    pub fn new(velocity: f32) -> Self {
        Self(sanitize_sample(velocity).clamp(0.0, 1.0))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::Struck;

    #[test]
    fn a_velocity_past_its_range_is_struck_as_hard_as_the_end_it_is_past() {
        assert_eq!(Struck::new(0.4).get(), 0.4);
        assert_eq!(Struck::new(3.0).get(), 1.0);
        assert_eq!(Struck::new(-1.0).get(), 0.0);
        assert_eq!(Struck::new(f32::NAN), Struck::NOT_AT_ALL);
        assert_eq!(Struck::new(f32::INFINITY), Struck::NOT_AT_ALL);
    }
}
