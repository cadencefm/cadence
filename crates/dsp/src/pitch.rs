//! Pitch as a ratio of frequencies.

use crate::float::Float;

/// The frequency ratio of a number of octaves; one that is not a number is no change.
#[inline]
pub fn octaves_to_ratio<F: Float>(octaves: F) -> F {
    if !octaves.is_finite() {
        return F::ONE;
    }
    F::of(2.0).powf(octaves)
}

/// The frequency ratio of a number of semitones; one that is not a number is no change.
#[inline]
pub fn semitones_to_ratio<F: Float>(semitones: F) -> F {
    if !semitones.is_finite() {
        return F::ONE;
    }
    octaves_to_ratio(semitones / F::of(12.0))
}

/// The frequency of a MIDI note number, which may fall between notes. A above middle C,
/// note 69, is 440 Hz.
#[inline]
pub fn midi_to_hz(midi: f64) -> f64 {
    440.0 * semitones_to_ratio(midi - 69.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_octave_doubles_and_twelve_semitones_are_an_octave() {
        assert!((octaves_to_ratio(0.0_f64) - 1.0).abs() < 1e-12);
        assert!((octaves_to_ratio(1.0_f64) - 2.0).abs() < 1e-12);
        assert!((octaves_to_ratio(-1.0_f64) - 0.5).abs() < 1e-12);
        assert!((octaves_to_ratio(2.0_f32) - 4.0).abs() < 1e-6);
        assert!((semitones_to_ratio(12.0_f64) - 2.0).abs() < 1e-12);
        assert!((semitones_to_ratio(-12.0_f64) - 0.5).abs() < 1e-12);
        assert!((semitones_to_ratio(7.0_f32) - 2.0_f32.powf(7.0 / 12.0)).abs() < 1e-6);
        assert!((midi_to_hz(69.0) - 440.0).abs() < 1e-12);
        assert!((midi_to_hz(81.0) - 880.0).abs() < 1e-12);
    }

    #[test]
    fn a_pitch_that_is_not_a_number_changes_nothing() {
        assert_eq!(octaves_to_ratio(f64::NAN), 1.0);
        assert_eq!(octaves_to_ratio(f32::INFINITY), 1.0);
        assert_eq!(semitones_to_ratio(f64::NEG_INFINITY), 1.0);
        assert_eq!(semitones_to_ratio(f32::NAN), 1.0);
    }
}
