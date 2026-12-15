//! A key: a root note and the scale built on it, and what a pitch sounds as there.

use crate::pitch::{Degree, Pitch};
use crate::scale::Scale;
use cadence_notation::note::{MidiNote, Spelling};

/// A root note and the scale built on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub root: MidiNote,
    pub scale: Scale,
}

impl Key {
    pub const fn new(root: MidiNote, scale: Scale) -> Self {
        Self { root, scale }
    }

    /// Its name as it is written: its root, spelt as the key spells, then its scale.
    pub fn name(&self) -> String {
        let root = self.root.class().name(self.spelling());
        format!("{root} {}", self.scale.label())
    }

    /// The number of the MIDI note a degree sounds, which may be off either end.
    fn number(&self, degree: Degree) -> i32 {
        i32::from(self.root.get())
            .saturating_add(self.scale.semitones_at(degree.place()))
            .saturating_add(i32::from(degree.accidental()))
    }

    /// The note a pitch sounds.
    pub fn note(&self, pitch: Pitch) -> MidiNote {
        match pitch {
            Pitch::Degree(degree) => MidiNote::nearest(self.number(degree)),
            Pitch::Midi(note) => note,
        }
    }

    /// The degree so many semitones above the root: the nearest note of the scale,
    /// raised or lowered to reach it. A note of the scale is itself; between two, the
    /// nearer, and of two as near the lower one raised.
    fn spelled(&self, semitones: i32) -> Degree {
        let (octave, within) = (semitones.div_euclid(12), semitones.rem_euclid(12));
        let mut best = (0, 0, i32::MAX);
        for octaves in -1..=1 {
            for (place, tone) in self.scale.semitones().enumerate() {
                let accidental = within - (tone + octaves * 12);
                let (near, nearest) = (accidental.unsigned_abs(), best.2.unsigned_abs());
                if near < nearest || (near == nearest && accidental > best.2) {
                    best = (octaves, place as i32, accidental);
                }
            }
        }
        let (octaves, place, accidental) = best;
        let most = i32::from(Degree::MOST_ACCIDENTAL);
        let place = (octave + octaves)
            .saturating_mul(self.scale.degrees() as i32)
            .saturating_add(place + 1);
        let degree = Degree::nearest(place);
        Degree::new(degree.number(), accidental.clamp(-most, most) as i8).unwrap_or(degree)
    }

    /// The degree that sounds a note.
    pub fn spell(&self, note: MidiNote) -> Degree {
        self.spell_under(note, 0)
    }

    /// The degree that sounds a note once it is transposed by so many semitones.
    pub fn spell_under(&self, note: MidiNote, transposed: i32) -> Degree {
        let above = i32::from(note.get()) - i32::from(self.root.get());
        self.spelled(above.saturating_sub(transposed))
    }

    /// The pitch so many semitones up, spelled as the nearest degree. A fixed note
    /// stays as written.
    pub fn transposed(&self, pitch: Pitch, semitones: i32) -> Pitch {
        match pitch {
            Pitch::Degree(degree) => {
                let sounding = MidiNote::nearest(self.number(degree).saturating_add(semitones));
                Pitch::Degree(self.spell(sounding))
            }
            Pitch::Midi(_) => pitch,
        }
    }

    /// The note so many notes of the scale up. A note between two of the scale's goes
    /// to the nearest one in the direction asked for its first step.
    pub fn stepped(&self, note: MidiNote, degrees: i32) -> MidiNote {
        if degrees == 0 {
            return note;
        }
        let root = i32::from(self.root.class().get());
        let above = i32::from(note.get()) - root;
        let (octave, within) = (above.div_euclid(12), above.rem_euclid(12));
        let len = self.scale.degrees() as i32;
        let mut tones = self.scale.semitones();
        let place = match tones.clone().position(|tone| tone == within) {
            Some(exact) => (octave * len + exact as i32).saturating_add(degrees),
            None => {
                let over = tones.position(|tone| tone > within);
                let over = over.map_or((octave + 1) * len, |over| octave * len + over as i32);
                if degrees > 0 {
                    (over - 1).saturating_add(degrees)
                } else {
                    over.saturating_add(degrees)
                }
            }
        };
        MidiNote::nearest(root.saturating_add(self.scale.semitones_at(place)))
    }

    /// How notes between two letters are written in this key: with flats where its key
    /// signature has them, and with sharps otherwise.
    pub fn spelling(&self) -> Spelling {
        /// Where each major key sits on the circle of fifths: sharps above zero, flats
        /// below.
        const FIFTHS: [i8; 12] = [0, -5, 2, -3, 4, -1, 6, 1, -4, 3, -2, 5];
        let root = self.root.class();
        let has = |semitones| self.scale.contains(semitones);
        // The major key with the same notes is this many semitones above the root.
        let to_major = if has(3) && !has(4) {
            if has(1) && has(6) && !has(7) {
                1 // Locrian
            } else if has(1) {
                8 // Phrygian
            } else if has(9) && !has(8) {
                10 // Dorian
            } else {
                3 // The minors, minor pentatonic and blues
            }
        } else if has(1) && has(4) {
            8 // Phrygian dominant
        } else if has(6) && !has(5) {
            7 // Lydian
        } else if has(10) && !has(11) {
            5 // Mixolydian
        } else {
            0 // Major, major pentatonic and chromatic
        };
        let flats =
            matches!(root.get(), 3 | 8 | 10) || FIFTHS[usize::from(root.up(to_major).get())] < 0;
        if flats {
            Spelling::Flats
        } else {
            Spelling::Sharps
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(number: i32) -> MidiNote {
        MidiNote::nearest(number)
    }

    fn key(root: i32, scale: Scale) -> Key {
        Key::new(note(root), scale)
    }

    #[test]
    fn a_key_is_named_by_its_root_as_it_spells_it_and_then_its_scale() {
        assert_eq!(key(60, Scale::MAJOR).name(), "C Major");
        assert_eq!(key(63, Scale::MINOR).name(), "E\u{266d} Minor");
        assert_eq!(key(66, Scale::MAJOR).name(), "F\u{266f} Major");
    }

    fn degree(number: i16, accidental: i8) -> Degree {
        Degree::new(number, accidental).unwrap()
    }

    #[test]
    fn a_degree_sounds_the_note_of_the_scale_it_counts_to() {
        let c_major = key(60, Scale::MAJOR);
        let sounds = |number| c_major.note(Pitch::degree(number)).get();
        assert_eq!(
            [1, 2, 3, 5, 8, 0, -6].map(sounds),
            [60, 62, 64, 67, 72, 59, 48]
        );
        assert_eq!(c_major.note(degree(3, -1).into()).get(), 63);
        assert_eq!(sounds(Degree::HIGHEST), 127);
        assert_eq!(sounds(Degree::LOWEST), 0);
        let kick = Pitch::Midi(note(36));
        assert_eq!(key(62, Scale::MINOR).note(kick), note(36));
        let a_pentatonic = key(57, Scale::new(&[0, 3, 5, 7, 10]).unwrap());
        assert_eq!(a_pentatonic.note(Pitch::degree(6)).get(), 69);
    }

    #[test]
    fn a_note_is_spelled_as_the_nearest_degree() {
        let c_major = key(60, Scale::MAJOR);
        let spell = |number| c_major.spell(note(number));
        assert_eq!(spell(60), degree(1, 0));
        assert_eq!(spell(71), degree(7, 0));
        assert_eq!(spell(48), degree(-6, 0));
        // Between two notes of the scale as near, the lower one is raised.
        assert_eq!(spell(61), degree(1, 1));
        assert_eq!(spell(70), degree(6, 1));
        for number in 0..=127 {
            assert_eq!(c_major.note(spell(number).into()), note(number));
        }
        // In a sparse scale the nearest note may be in the octave next door.
        let sparse = key(60, Scale::new(&[0, 1]).unwrap());
        assert_eq!(sparse.spell(note(71)), degree(3, -1));
        assert_eq!(sparse.spell(note(66)), degree(2, 5));
        // What sounds a note once it is transposed is spelled that much the other way.
        assert_eq!(c_major.spell_under(note(67), 7), degree(1, 0));
        assert_eq!(c_major.spell_under(note(60), -12), degree(8, 0));
    }

    #[test]
    fn every_note_is_spelled_as_a_degree_that_sounds_it_in_any_scale_from_any_root() {
        let scales: [&[i8]; 5] = [
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            &[0, 2, 4, 5, 7, 9, 11],
            &[0, 2, 3, 5, 7, 8, 10],
            &[0, 3, 5, 7, 10],
            // A scale of its root alone: every other note is the root raised or lowered.
            &[0],
        ];
        for semitones in scales {
            let scale = Scale::new(semitones).unwrap();
            for root in [0, 36, 42, 60, 62, 127] {
                let key = key(root, scale);
                for number in 0..=127 {
                    let spelled = key.spell(note(number));
                    assert_eq!(
                        key.note(spelled.into()),
                        note(number),
                        "{number} from {root} in {semitones:?} is spelled {spelled:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn transposing_respells_a_degree_and_leaves_a_fixed_note() {
        let c_major = key(60, Scale::MAJOR);
        let up = |semitones| c_major.transposed(Pitch::degree(1), semitones);
        assert_eq!(up(7), Pitch::degree(5));
        assert_eq!(up(-12), Pitch::degree(-6));
        assert_eq!(up(1), Pitch::Degree(degree(1, 1)));
        // A degree past the top of the range comes back by as much as it is brought.
        let top = c_major.transposed(Pitch::degree(Degree::HIGHEST), -5);
        assert_eq!(c_major.note(top), note(127));
        let kick = Pitch::Midi(note(36));
        assert_eq!(c_major.transposed(kick, 5), kick);
    }

    #[test]
    fn stepping_a_note_goes_by_the_notes_of_the_scale() {
        let c_major = key(60, Scale::MAJOR);
        let stepped = |from, degrees| c_major.stepped(note(from), degrees).get();
        assert_eq!(
            [1, 2, 4, 7, -1, 0].map(|by| stepped(60, by)),
            [62, 64, 67, 72, 59, 60]
        );
        // From between two notes of the scale, the first step is to the next one.
        assert_eq!(
            (stepped(61, 1), stepped(61, -1), stepped(61, 2)),
            (62, 60, 64)
        );
        assert_eq!((stepped(127, 3), stepped(0, -3)), (127, 0));
        // Only the root's pitch class places the scale.
        assert_eq!(key(72, Scale::MAJOR).stepped(note(60), 1).get(), 62);
    }

    #[test]
    fn stepping_and_spelling_stop_at_the_ends_of_what_a_number_holds() {
        let c_major = key(60, Scale::MAJOR);
        let alone = key(60, Scale::new(&[0]).unwrap());
        for key in [c_major, alone] {
            assert_eq!(key.stepped(note(127), i32::MAX), note(127));
            assert_eq!(key.stepped(note(0), i32::MIN), note(0));
            assert_eq!(key.stepped(note(61), i32::MIN), note(0));
            assert_eq!(key.stepped(note(60), 400_000_000), note(127));
            let top = key.spell_under(note(127), i32::MIN);
            assert_eq!(top.number(), Degree::HIGHEST);
            let bottom = key.spell_under(note(0), i32::MAX);
            assert_eq!(bottom.number(), Degree::LOWEST);
            assert_eq!(
                key.note(key.transposed(Pitch::degree(1), i32::MAX)),
                note(127)
            );
        }
        assert_eq!(Scale::MAJOR.semitones_at(i32::MAX), i32::MAX);
        assert_eq!(Scale::new(&[0]).unwrap().semitones_at(i32::MIN), i32::MIN);
    }

    #[test]
    fn a_key_with_flats_in_its_signature_is_spelled_with_flats() {
        let phrygian = Scale::parse("phrygian").unwrap();
        for (root, scale) in [
            (65, Scale::MINOR),
            (65, Scale::MAJOR),
            (60, Scale::MINOR),
            (62, Scale::MINOR),
            (60, phrygian),
            (63, Scale::MAJOR),
        ] {
            assert_eq!(key(root, scale).spelling(), Spelling::Flats, "{root}");
        }
        for (root, scale) in [
            (60, Scale::MAJOR),
            (64, Scale::MAJOR),
            (69, Scale::MINOR),
            (66, Scale::MINOR),
        ] {
            assert_eq!(key(root, scale).spelling(), Spelling::Sharps, "{root}");
        }
    }
}
