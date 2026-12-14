//! MIDI notes and pitch classes, and the names they are written with.

/// One of the twelve pitch classes, counted in semitones up from C.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PitchClass(u8);

/// Which name a note between two letters is written with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Spelling {
    /// The usual name of each where no key says otherwise: C♯, E♭, F♯, A♭, B♭.
    #[default]
    Common,
    Sharps,
    Flats,
}

impl Spelling {
    const fn classes(self) -> &'static [&'static str; 12] {
        match self {
            Self::Common => &[
                "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
            ],
            Self::Sharps => &[
                "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
            ],
            Self::Flats => &[
                "C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B",
            ],
        }
    }

    const fn notes(self) -> &'static [Written; 128] {
        const COMMON: [Written; 128] = Written::all(Spelling::Common);
        const SHARPS: [Written; 128] = Written::all(Spelling::Sharps);
        const FLATS: [Written; 128] = Written::all(Spelling::Flats);
        match self {
            Self::Common => &COMMON,
            Self::Sharps => &SHARPS,
            Self::Flats => &FLATS,
        }
    }
}

impl PitchClass {
    pub const C: Self = Self(0);

    /// The pitch class so many semitones up from C, coming round at the octave.
    pub const fn new(semitones: i32) -> Self {
        Self(semitones.rem_euclid(12) as u8)
    }

    /// Semitones up from C, `0..12`.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The pitch class so many semitones above this one.
    pub const fn up(self, semitones: i32) -> Self {
        Self::new(self.0 as i32 + semitones)
    }

    pub const fn name(self, spelling: Spelling) -> &'static str {
        spelling.classes()[self.0 as usize]
    }
}

/// The name of one note, kept as bytes so that all of them are made by one rule
/// when the crate is built.
#[derive(Clone, Copy)]
struct Written {
    bytes: [u8; Self::LONGEST],
    len: u8,
}

impl Written {
    /// A letter, an accidental of three bytes and an octave of two characters.
    const LONGEST: usize = 6;

    const fn of(note: MidiNote, spelling: Spelling) -> Self {
        let class = note.class().name(spelling).as_bytes();
        let mut bytes = [0; Self::LONGEST];
        let mut len = 0;
        while len < class.len() {
            bytes[len] = class[len];
            len += 1;
        }
        let octave = note.octave();
        if octave < 0 {
            bytes[len] = b'-';
            len += 1;
        }
        bytes[len] = b'0' + octave.unsigned_abs();
        Self {
            bytes,
            len: len as u8 + 1,
        }
    }

    const fn all(spelling: Spelling) -> [Self; 128] {
        let mut names = [Self {
            bytes: [0; Self::LONGEST],
            len: 0,
        }; 128];
        let mut number = 0;
        while number < 128 {
            names[number] = Self::of(MidiNote(number as u8), spelling);
            number += 1;
        }
        names
    }

    const fn as_str(&self) -> &str {
        match std::str::from_utf8(self.bytes.split_at(self.len as usize).0) {
            Ok(name) => name,
            Err(_) => "",
        }
    }
}

/// A MIDI note: a number from 0 to 127, middle C at 60.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MidiNote(u8);

impl MidiNote {
    pub const LOWEST: Self = Self(0);
    pub const HIGHEST: Self = Self(127);
    pub const MIDDLE_C: Self = Self(60);

    pub const fn new(number: u8) -> Option<Self> {
        if number <= Self::HIGHEST.0 {
            Some(Self(number))
        } else {
            None
        }
    }

    /// The note nearest a number that may be off either end.
    pub const fn nearest(number: i32) -> Self {
        if number < 0 {
            Self::LOWEST
        } else if number > Self::HIGHEST.0 as i32 {
            Self::HIGHEST
        } else {
            Self(number as u8)
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    /// The note so many semitones up, stopping at either end.
    pub const fn up(self, semitones: i32) -> Self {
        Self::nearest((self.0 as i32).saturating_add(semitones))
    }

    pub const fn class(self) -> PitchClass {
        PitchClass(self.0 % 12)
    }

    /// The octave the note is written in: middle C is in the fourth, the lowest note in
    /// the one below zero.
    pub const fn octave(self) -> i8 {
        (self.0 / 12) as i8 - 1
    }

    /// The note as it is written: `C4`, `F♯3`, `B♭-1`.
    pub const fn name(self, spelling: Spelling) -> &'static str {
        spelling.notes()[self.0 as usize].as_str()
    }

    /// The note a name stands for: a letter, a sharp or flat if any (`#`, `♯`, `b`,
    /// `♭`), and an octave from -1 to 9. Nothing else is a name, so a word that starts
    /// with a note's letter is not read as one.
    pub fn parse(name: &str) -> Option<Self> {
        Self::read(name, None)
    }

    /// The same, with a name that gives no octave read in `octave`.
    pub fn parse_in_octave(name: &str, octave: i8) -> Option<Self> {
        Self::read(name, Some(octave))
    }

    fn read(name: &str, assumed: Option<i8>) -> Option<Self> {
        let mut rest = name.trim().chars();
        let letter = match rest.next()?.to_ascii_uppercase() {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let written = rest.as_str();
        let (accidental, octave) = match written.chars().next() {
            Some(sharp @ ('#' | '♯')) => (1, &written[sharp.len_utf8()..]),
            Some(flat @ ('b' | '♭')) => (-1, &written[flat.len_utf8()..]),
            _ => (0, written),
        };
        let octave = match octave.as_bytes() {
            [] => i32::from(assumed?),
            b"-1" => -1,
            [digit @ b'0'..=b'9'] => i32::from(digit - b'0'),
            _ => return None,
        };
        let number = (octave + 1) * 12 + letter + accidental;
        u8::try_from(number).ok().and_then(Self::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pitch_class_comes_round_at_the_octave() {
        assert_eq!(PitchClass::new(0), PitchClass::C);
        assert_eq!(PitchClass::new(12), PitchClass::C);
        assert_eq!(PitchClass::new(-1).get(), 11);
        assert_eq!(PitchClass::new(9).up(5).get(), 2);
        assert_eq!(PitchClass::new(1).up(-3).get(), 10);
    }

    #[test]
    fn a_note_between_two_letters_takes_its_name_from_the_spelling() {
        let names = |spelling| [1, 3, 6, 8, 10].map(|class| PitchClass::new(class).name(spelling));
        assert_eq!(names(Spelling::Common), ["C♯", "E♭", "F♯", "A♭", "B♭"]);
        assert_eq!(names(Spelling::Sharps), ["C♯", "D♯", "F♯", "G♯", "A♯"]);
        assert_eq!(names(Spelling::Flats), ["D♭", "E♭", "G♭", "A♭", "B♭"]);
        for spelling in [Spelling::Common, Spelling::Sharps, Spelling::Flats] {
            assert_eq!(PitchClass::new(4).name(spelling), "E");
        }
    }

    #[test]
    fn a_midi_note_is_a_number_to_127_written_with_its_octave() {
        assert_eq!(MidiNote::new(127), Some(MidiNote::HIGHEST));
        assert_eq!(MidiNote::new(128), None);
        assert_eq!(MidiNote::nearest(-4), MidiNote::LOWEST);
        assert_eq!(MidiNote::nearest(300), MidiNote::HIGHEST);
        assert_eq!(MidiNote::HIGHEST.up(i32::MAX), MidiNote::HIGHEST);
        assert_eq!(MidiNote::MIDDLE_C.up(-13).get(), 47);
        assert_eq!(
            (MidiNote::LOWEST.octave(), MidiNote::MIDDLE_C.octave()),
            (-1, 4)
        );
        assert_eq!(MidiNote::MIDDLE_C.class(), PitchClass::C);

        let name = |number, spelling| MidiNote::nearest(number).name(spelling);
        assert_eq!(name(0, Spelling::Common), "C-1");
        assert_eq!(name(1, Spelling::Flats), "D♭-1");
        assert_eq!(name(60, Spelling::Common), "C4");
        assert_eq!(name(61, Spelling::Sharps), "C♯4");
        assert_eq!(name(61, Spelling::Flats), "D♭4");
        assert_eq!(name(70, Spelling::Common), "B♭4");
        assert_eq!(name(70, Spelling::Sharps), "A♯4");
        assert_eq!(name(127, Spelling::Common), "G9");
    }

    #[test]
    fn every_name_reads_back_as_its_note() {
        for number in 0..=127 {
            let note = MidiNote::new(number).unwrap();
            for spelling in [Spelling::Common, Spelling::Sharps, Spelling::Flats] {
                assert_eq!(MidiNote::parse(note.name(spelling)), Some(note));
            }
        }
    }

    #[test]
    fn a_name_is_a_letter_an_accidental_and_an_octave_and_nothing_else() {
        let number = |name| MidiNote::parse(name).map(MidiNote::get);
        assert_eq!(number("c4"), Some(60));
        assert_eq!(number(" F#3 "), Some(54));
        assert_eq!(number("Db5"), Some(73));
        assert_eq!(number("C-1"), Some(0));
        assert_eq!(number("G9"), Some(127));
        for not_a_name in [
            "", "C", "H2", "A440", "Cello", "Brass", "G#9", "C10", "B♭-2", "C+4",
        ] {
            assert_eq!(number(not_a_name), None, "{not_a_name}");
        }
        let assumed = |name| MidiNote::parse_in_octave(name, 4).map(MidiNote::get);
        assert_eq!(assumed("C"), Some(60));
        assert_eq!(assumed("bb"), Some(70));
        assert_eq!(assumed("A2"), Some(45));
        assert_eq!(assumed("Cello"), None);
        assert_eq!(MidiNote::parse_in_octave("A", 9), None);
    }
}
