//! Scales: the pitch classes a key is built from, and the ones that have names.

use cadence_notation::choice::normalize_choice_token;

/// A scale: the root and up to eleven other pitch classes above it, counted in
/// semitones from the root.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale {
    /// One bit for each semitone above the root that is in the scale. The root's is
    /// always set.
    classes: u16,
}

/// Steps that are no scale: none, more than twelve, the first not the root, one a
/// semitone count outside `0..12`, or out of rising order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAScale;

impl std::fmt::Display for NotAScale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a scale is one to twelve rising pitch classes from 0")
    }
}

impl std::error::Error for NotAScale {}

/// A scale that has a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    pub id: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    /// What else it is written as.
    pub aliases: &'static [&'static str],
    pub scale: Scale,
}

const fn named(
    id: &'static str,
    label: &'static str,
    short_label: &'static str,
    aliases: &'static [&'static str],
    semitones: &[i8],
) -> Named {
    let Some(scale) = Scale::rising(semitones) else {
        panic!("a named scale rises from its root");
    };
    Named {
        id,
        label,
        short_label,
        aliases,
        scale,
    }
}

/// Every scale that has a name, in the order they are stepped through.
pub const NAMED: &[Named] = &[
    named(
        "major",
        "Major",
        "Maj",
        &["maj", "ionian"],
        &[0, 2, 4, 5, 7, 9, 11],
    ),
    named(
        "minor",
        "Minor",
        "Min",
        &["min", "aeolian", "natural_minor"],
        &[0, 2, 3, 5, 7, 8, 10],
    ),
    named("dorian", "Dorian", "Dor", &["dor"], &[0, 2, 3, 5, 7, 9, 10]),
    named(
        "phrygian",
        "Phrygian",
        "Phr",
        &["phr"],
        &[0, 1, 3, 5, 7, 8, 10],
    ),
    named("lydian", "Lydian", "Lyd", &["lyd"], &[0, 2, 4, 6, 7, 9, 11]),
    named(
        "mixolydian",
        "Mixolydian",
        "Mix",
        &["mix"],
        &[0, 2, 4, 5, 7, 9, 10],
    ),
    named(
        "harmonic_minor",
        "Harmonic Minor",
        "HMn",
        &["harm", "harmonic"],
        &[0, 2, 3, 5, 7, 8, 11],
    ),
    named(
        "melodic_minor",
        "Melodic Minor",
        "MMn",
        &["melodic", "mel"],
        &[0, 2, 3, 5, 7, 9, 11],
    ),
    named(
        "major_pentatonic",
        "Pentatonic Major",
        "PMj",
        &["pentatonic_major", "majpent"],
        &[0, 2, 4, 7, 9],
    ),
    named(
        "pentatonic",
        "Pentatonic Minor",
        "PMn",
        &["minor_pentatonic", "pentatonic_minor", "pent"],
        &[0, 3, 5, 7, 10],
    ),
    named("blues", "Blues", "Blu", &[], &[0, 3, 5, 6, 7, 10]),
    named(
        "whole_tone",
        "Whole Tone",
        "WT",
        &["wholetone", "whole"],
        &[0, 2, 4, 6, 8, 10],
    ),
    named(
        "chromatic",
        "Chromatic",
        "Chr",
        &["chrom"],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    ),
];

impl Scale {
    pub const MAJOR: Self = NAMED[0].scale;
    pub const MINOR: Self = NAMED[1].scale;
    pub const CHROMATIC: Self = NAMED[NAMED.len() - 1].scale;

    const fn rising(semitones: &[i8]) -> Option<Self> {
        if semitones.is_empty() || semitones[0] != 0 {
            return None;
        }
        let mut classes = 1;
        let mut at = 1;
        while at < semitones.len() {
            let (below, here) = (semitones[at - 1], semitones[at]);
            if here <= below || here > 11 {
                return None;
            }
            classes |= 1 << here;
            at += 1;
        }
        Some(Self { classes })
    }

    /// The scale with these semitones above its root, which is the first of them.
    pub const fn new(semitones: &[i8]) -> Result<Self, NotAScale> {
        match Self::rising(semitones) {
            Some(scale) => Ok(scale),
            None => Err(NotAScale),
        }
    }

    /// How many degrees it has in an octave.
    pub const fn degrees(self) -> u32 {
        self.classes.count_ones()
    }

    /// Whether the note so many semitones above the root is in the scale.
    pub const fn contains(self, semitones: i32) -> bool {
        self.classes & (1 << semitones.rem_euclid(12)) != 0
    }

    /// The semitones above the root of each note, rising from the root's own 0.
    pub fn semitones(self) -> impl DoubleEndedIterator<Item = i32> + Clone {
        (0..12).filter(move |&semitones| self.contains(semitones))
    }

    /// How far above the root the note at a place in the scale is, counting places
    /// from 0 at the root and on through the octaves either way, and stopping at the
    /// ends of what a number holds.
    pub fn semitones_at(self, place: i32) -> i32 {
        let degrees = self.degrees() as i32;
        let within = self.semitones().nth(place.rem_euclid(degrees) as usize);
        let octaves = place.div_euclid(degrees).saturating_mul(12);
        octaves.saturating_add(within.unwrap_or(0))
    }

    /// The name it has, if it has one.
    pub fn named(self) -> Option<&'static Named> {
        NAMED.iter().find(|named| named.scale == self)
    }

    /// The scale a name or one of its other spellings stands for.
    pub fn parse(name: &str) -> Option<Self> {
        let key = normalize_choice_token(name);
        let is = |written: &&str| normalize_choice_token(written) == key;
        let named = NAMED
            .iter()
            .find(|named| is(&named.id) || named.aliases.iter().any(is))?;
        Some(named.scale)
    }

    pub fn id(self) -> &'static str {
        self.named().map_or("custom", |named| named.id)
    }

    pub fn label(self) -> &'static str {
        self.named().map_or("Custom", |named| named.label)
    }

    pub fn short_label(self) -> &'static str {
        self.named().map_or("Cst", |named| named.short_label)
    }

    /// The named scale after this one, or before it when `direction` is below zero. A
    /// scale with no name steps to the first or the last.
    pub fn cycle(self, direction: i8) -> Self {
        let count = NAMED.len() as isize;
        let step = if direction >= 0 { 1 } else { -1 };
        let from = NAMED.iter().position(|named| named.scale == self);
        let from = from.map_or(if step > 0 { -1 } else { 0 }, |at| at as isize);
        NAMED[(from + step).rem_euclid(count) as usize].scale
    }
}

impl std::fmt::Debug for Scale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.semitones()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_is_rising_pitch_classes_from_its_root() {
        let major = Scale::new(&[0, 2, 4, 5, 7, 9, 11]).unwrap();
        assert_eq!(major, Scale::MAJOR);
        assert_eq!(major.degrees(), 7);
        assert_eq!(
            major.semitones().collect::<Vec<_>>(),
            [0, 2, 4, 5, 7, 9, 11]
        );
        assert!(major.contains(4) && major.contains(16) && major.contains(-1));
        assert!(!major.contains(3) && !major.contains(-2));
        assert_eq!(Scale::new(&[0]).map(Scale::degrees), Ok(1));
        assert_eq!(Scale::CHROMATIC.degrees(), 12);
        let not_scales: [&[i8]; 6] = [&[], &[2, 4], &[0, 4, 4], &[0, 7, 5], &[0, 12], &[0, -1]];
        for semitones in not_scales {
            assert_eq!(Scale::new(semitones), Err(NotAScale), "{semitones:?}");
        }
        assert_eq!(format!("{:?}", Scale::MINOR), "[0, 2, 3, 5, 7, 8, 10]");
    }

    #[test]
    fn places_in_a_scale_run_on_through_the_octaves() {
        let pentatonic = Scale::new(&[0, 3, 5, 7, 10]).unwrap();
        let at = |place| pentatonic.semitones_at(place);
        assert_eq!([0, 1, 4, 5, 9].map(at), [0, 3, 10, 12, 22]);
        assert_eq!([-1, -5, -6].map(at), [-2, -12, -14]);
    }

    #[test]
    fn the_named_scales_are_thirteen_and_read_back_by_any_spelling() {
        assert_eq!(NAMED.len(), 13);
        for named in NAMED {
            assert_eq!(named.scale.named(), Some(named));
            assert_eq!(Scale::parse(named.id), Some(named.scale));
            assert_eq!(Scale::parse(named.label), Some(named.scale));
            for alias in named.aliases {
                assert_eq!(Scale::parse(alias), Some(named.scale), "{alias}");
            }
        }
        assert_eq!(Scale::parse(" Harmonic-Minor "), Scale::parse("harm"));
        assert_eq!(Scale::parse("nonsense"), None);
        let odd = Scale::new(&[0, 1, 6]).unwrap();
        assert_eq!(
            (odd.id(), odd.label(), odd.short_label()),
            ("custom", "Custom", "Cst")
        );
        assert_eq!(Scale::MINOR.short_label(), "Min");
    }

    #[test]
    fn stepping_goes_round_the_named_scales() {
        assert_eq!(Scale::MAJOR.cycle(1), Scale::MINOR);
        assert_eq!(Scale::MAJOR.cycle(-1), Scale::CHROMATIC);
        assert_eq!(Scale::CHROMATIC.cycle(1), Scale::MAJOR);
        let odd = Scale::new(&[0, 1, 6]).unwrap();
        assert_eq!(
            (odd.cycle(1), odd.cycle(-1)),
            (Scale::MAJOR, Scale::CHROMATIC)
        );
    }
}
