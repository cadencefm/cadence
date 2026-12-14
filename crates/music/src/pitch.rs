//! A pitch as a note names it: a degree of whatever scale holds where it sounds, or a
//! fixed MIDI note.

use crate::scale::Scale;
use cadence_notation::note::MidiNote;

/// A degree of a scale, raised or lowered by some semitones. Degrees count from 1 at
/// the root and run on through the octaves either way, so 0 is the note below the root.
/// The range reaches every MIDI note from any root in any scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Degree {
    number: i16,
    accidental: i8,
}

impl Degree {
    pub const LOWEST: i16 = -127;
    pub const HIGHEST: i16 = 128;
    /// The most semitones a degree is raised or lowered by.
    pub const MOST_ACCIDENTAL: i8 = 6;
    pub const ROOT: Self = Self {
        number: 1,
        accidental: 0,
    };

    pub const fn new(number: i16, accidental: i8) -> Option<Self> {
        let in_range = Self::LOWEST <= number && number <= Self::HIGHEST;
        if in_range && accidental.unsigned_abs() <= Self::MOST_ACCIDENTAL.unsigned_abs() {
            Some(Self { number, accidental })
        } else {
            None
        }
    }

    /// The degree nearest a number that may be off either end, neither raised nor
    /// lowered.
    pub const fn nearest(number: i32) -> Self {
        Self::ROOT.placed(number.saturating_sub(1))
    }

    /// This degree moved to a place in the scale, counted from 0 at the root.
    const fn placed(self, place: i32) -> Self {
        let number = place.saturating_add(1);
        let number = if number < Self::LOWEST as i32 {
            Self::LOWEST
        } else if number > Self::HIGHEST as i32 {
            Self::HIGHEST
        } else {
            number as i16
        };
        Self {
            number,
            accidental: self.accidental,
        }
    }

    pub const fn number(self) -> i16 {
        self.number
    }

    /// Semitones it is raised by, or lowered by when below zero.
    pub const fn accidental(self) -> i8 {
        self.accidental
    }

    /// Its place in the scale, counted from 0 at the root.
    pub const fn place(self) -> i32 {
        self.number as i32 - 1
    }

    /// The degree so many degrees up, stopping at either end.
    pub const fn shifted(self, degrees: i32) -> Self {
        self.placed(self.place().saturating_add(degrees))
    }
}

/// How a note names its pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pitch {
    /// A degree of the scale. It follows the key, the harmony and transposition.
    Degree(Degree),
    /// A fixed MIDI note, as a drum pattern uses. It is never re-pitched: the key, the
    /// harmony, transposition and range folding leave it as written.
    Midi(MidiNote),
}

impl Default for Pitch {
    fn default() -> Self {
        Self::Degree(Degree::ROOT)
    }
}

impl From<Degree> for Pitch {
    fn from(degree: Degree) -> Self {
        Self::Degree(degree)
    }
}

impl From<MidiNote> for Pitch {
    fn from(note: MidiNote) -> Self {
        Self::Midi(note)
    }
}

impl Pitch {
    /// The degree nearest a number, neither raised nor lowered.
    pub const fn degree(number: i16) -> Self {
        Self::Degree(Degree::nearest(number as i32))
    }

    /// The pitch so many scale degrees up. A fixed note stays as written.
    pub const fn shifted(self, degrees: i32) -> Self {
        match self {
            Self::Degree(degree) => Self::Degree(degree.shifted(degrees)),
            Self::Midi(_) => self,
        }
    }

    /// The pitch so many of its own steps up, as a hand moves it: scale degrees for a
    /// degree, semitones for a fixed note.
    pub const fn stepped(self, steps: i32) -> Self {
        match self {
            Self::Degree(degree) => Self::Degree(degree.shifted(steps)),
            Self::Midi(note) => Self::Midi(note.up(steps)),
        }
    }

    /// How many of its own steps make an octave in a scale.
    pub const fn octave(self, scale: Scale) -> i32 {
        match self {
            Self::Degree(_) => scale.degrees() as i32,
            Self::Midi(_) => 12,
        }
    }

    /// The pitch a chromatic step away, as a hand moves it: a degree is raised or
    /// lowered, to no more than one sharp or flat, and a fixed note moves a semitone.
    pub const fn inflected(self, semitones: i8) -> Self {
        match self {
            Self::Degree(degree) => {
                let accidental = degree.accidental.saturating_add(semitones);
                let accidental = if accidental > 1 {
                    1
                } else if accidental < -1 {
                    -1
                } else {
                    accidental
                };
                Self::Degree(Degree {
                    number: degree.number,
                    accidental,
                })
            }
            Self::Midi(note) => Self::Midi(note.up(semitones as i32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_degree_is_a_number_in_reach_of_every_note_and_an_accidental() {
        let degree = Degree::new(-3, 2).unwrap();
        assert_eq!(
            (degree.number(), degree.accidental(), degree.place()),
            (-3, 2, -4)
        );
        assert_eq!(Degree::ROOT, Degree::new(1, 0).unwrap());
        assert_eq!(Degree::ROOT.place(), 0);
        assert!(Degree::new(Degree::LOWEST, -6).is_some());
        assert!(Degree::new(Degree::HIGHEST, 6).is_some());
        for (number, accidental) in [(-128, 0), (129, 0), (1, 7), (1, -7), (1, i8::MIN)] {
            assert_eq!(Degree::new(number, accidental), None);
        }
        assert_eq!(Degree::nearest(i32::MIN).number(), Degree::LOWEST);
        assert_eq!(Degree::nearest(4000).number(), Degree::HIGHEST);
    }

    #[test]
    fn shifting_moves_a_degree_and_leaves_a_fixed_note() {
        let raised = Degree::new(5, 1).unwrap();
        assert_eq!(raised.shifted(-7), Degree::new(-2, 1).unwrap());
        assert_eq!(raised.shifted(i32::MAX).number(), Degree::HIGHEST);
        assert_eq!(raised.shifted(i32::MIN).number(), Degree::LOWEST);
        assert_eq!(Pitch::degree(3).shifted(2), Pitch::degree(5));
        let kick = Pitch::Midi(MidiNote::nearest(36));
        assert_eq!(kick.shifted(5), kick);
    }

    #[test]
    fn a_hand_moves_a_degree_by_degrees_and_a_fixed_note_by_semitones() {
        let kick = Pitch::Midi(MidiNote::nearest(36));
        assert_eq!(Pitch::degree(3).stepped(-4), Pitch::degree(-1));
        assert_eq!(kick.stepped(2), Pitch::Midi(MidiNote::nearest(38)));
        assert_eq!(kick.stepped(-200), Pitch::Midi(MidiNote::LOWEST));
        let pentatonic = Scale::new(&[0, 3, 5, 7, 10]).unwrap();
        assert_eq!(Pitch::degree(1).octave(pentatonic), 5);
        assert_eq!(Pitch::degree(1).octave(Scale::MAJOR), 7);
        assert_eq!(kick.octave(pentatonic), 12);
    }

    #[test]
    fn inflecting_stops_at_one_sharp_or_flat() {
        let sharp = Pitch::Degree(Degree::new(1, 1).unwrap());
        let flat = Pitch::Degree(Degree::new(1, -1).unwrap());
        assert_eq!(Pitch::degree(1).inflected(i8::MAX).inflected(10), sharp);
        assert_eq!(Pitch::degree(1).inflected(i8::MIN).inflected(-10), flat);
        assert_eq!(sharp.inflected(-1), Pitch::degree(1));
        let far = Pitch::Degree(Degree::new(2, 5).unwrap());
        assert_eq!(far.inflected(-1), Pitch::Degree(Degree::new(2, 1).unwrap()));
        let note = Pitch::Midi(MidiNote::MIDDLE_C);
        assert_eq!(note.inflected(-1), Pitch::Midi(MidiNote::nearest(59)));
    }
}
