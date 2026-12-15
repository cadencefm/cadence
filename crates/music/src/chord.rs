//! Chords: triads and their transformations, chord qualities, and naming a set of notes.

use cadence_notation::note::{MidiNote, PitchClass, Spelling};

/// Whether a triad's third is major or minor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TriadQuality {
    Major,
    Minor,
}

impl TriadQuality {
    /// Semitones from the root to the third.
    pub const fn third(self) -> i32 {
        match self {
            Self::Major => 4,
            Self::Minor => 3,
        }
    }

    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Major => "",
            Self::Minor => "m",
        }
    }

    const fn other(self) -> Self {
        match self {
            Self::Major => Self::Minor,
            Self::Minor => Self::Major,
        }
    }
}

/// One of the three moves between triads that keep two notes and move the third by a
/// step. Each undoes itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NeoRiemannianOp {
    /// Parallel: the root and fifth stay and the third moves a semitone (`C <-> Cm`).
    Parallel,
    /// Leading-tone exchange: the minor third stays and the other note moves a semitone
    /// (`C <-> Em`).
    Leittonwechsel,
    /// Relative: the major third stays and the other note moves a whole tone
    /// (`C <-> Am`).
    Relative,
}

impl NeoRiemannianOp {
    pub const ALL: [Self; 3] = [Self::Parallel, Self::Leittonwechsel, Self::Relative];

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Parallel => "P",
            Self::Leittonwechsel => "L",
            Self::Relative => "R",
        }
    }
}

/// A set of pitch classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Classes(u16);

impl Classes {
    const NONE: Self = Self(0);

    const fn with(self, class: PitchClass) -> Self {
        Self(self.0 | 1 << class.get())
    }

    /// The classes so many semitones above a root, which is its own 0.
    const fn above_root(semitones: &[i32]) -> Self {
        let mut classes = Self::NONE;
        let mut at = 0;
        while at < semitones.len() {
            classes = classes.with(PitchClass::new(semitones[at]));
            at += 1;
        }
        classes
    }

    fn of(notes: &[MidiNote]) -> Self {
        let classes = notes.iter().map(|note| note.class());
        classes.fold(Self::NONE, Self::with)
    }

    const fn count(self) -> u32 {
        self.0.count_ones()
    }

    const fn has(self, class: PitchClass) -> bool {
        self.0 & (1 << class.get()) != 0
    }

    const fn has_all(self, others: Self) -> bool {
        self.0 & others.0 == others.0
    }

    /// The same classes counted from a root instead of from C.
    const fn seen_from(self, root: PitchClass) -> Self {
        let root = root.get() as u32;
        Self((self.0 >> root | self.0 << (12 - root)) & 0xFFF)
    }
}

/// A major or minor triad on a root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Triad {
    pub root: PitchClass,
    pub quality: TriadQuality,
}

impl Triad {
    pub const fn major(root: PitchClass) -> Self {
        let quality = TriadQuality::Major;
        Self { root, quality }
    }

    pub const fn minor(root: PitchClass) -> Self {
        let quality = TriadQuality::Minor;
        Self { root, quality }
    }

    /// Its root, third and fifth.
    pub const fn classes(self) -> [PitchClass; 3] {
        [
            self.root,
            self.root.up(self.quality.third()),
            self.root.up(7),
        ]
    }

    const fn sounding(self) -> Classes {
        let [root, third, fifth] = self.classes();
        Classes::NONE.with(root).with(third).with(fifth)
    }

    /// The triad a move leads to.
    pub const fn transform(self, op: NeoRiemannianOp) -> Self {
        let up = match (op, self.quality) {
            (NeoRiemannianOp::Parallel, _) => 0,
            (NeoRiemannianOp::Leittonwechsel, TriadQuality::Major) => 4,
            (NeoRiemannianOp::Leittonwechsel, TriadQuality::Minor) => 8,
            (NeoRiemannianOp::Relative, TriadQuality::Major) => 9,
            (NeoRiemannianOp::Relative, TriadQuality::Minor) => 3,
        };
        Self {
            root: self.root.up(up),
            quality: self.quality.other(),
        }
    }

    /// The one note a move moves, and by how many semitones.
    pub const fn voice_motion(self, op: NeoRiemannianOp) -> (PitchClass, i32) {
        let (up, by) = match (self.quality, op) {
            (TriadQuality::Major, NeoRiemannianOp::Parallel) => (4, -1),
            (TriadQuality::Minor, NeoRiemannianOp::Parallel) => (3, 1),
            (TriadQuality::Major, NeoRiemannianOp::Leittonwechsel) => (0, -1),
            (TriadQuality::Minor, NeoRiemannianOp::Leittonwechsel) => (7, 1),
            (TriadQuality::Major, NeoRiemannianOp::Relative) => (7, 2),
            (TriadQuality::Minor, NeoRiemannianOp::Relative) => (0, -2),
        };
        (self.root.up(up), by)
    }

    /// The triad in close position with its root in an octave, when all three of its
    /// notes are MIDI notes there.
    pub const fn notes(self, octave: i8) -> Option<[MidiNote; 3]> {
        let root = (octave as i32 + 1) * 12 + self.root.get() as i32;
        if root < 0 || root + 7 > MidiNote::HIGHEST.get() as i32 {
            return None;
        }
        Some([
            MidiNote::nearest(root),
            MidiNote::nearest(root + self.quality.third()),
            MidiNote::nearest(root + 7),
        ])
    }

    /// The triad these notes sound, in any octaves and any order, if they sound one.
    pub fn of(notes: &[MidiNote]) -> Option<Self> {
        let sounding = Classes::of(notes);
        let roots = (0..12).map(PitchClass::new);
        let mut triads = roots.flat_map(|root| [Self::major(root), Self::minor(root)]);
        triads.find(|triad| triad.sounding() == sounding)
    }

    pub fn name(self, spelling: Spelling) -> String {
        format!("{}{}", self.root.name(spelling), self.quality.suffix())
    }
}

/// A root with room for a triad above it: an octave down from the very top.
const fn seated(root: MidiNote) -> MidiNote {
    if root.get() > 118 {
        root.up(-12)
    } else {
        root
    }
}

fn tidy(mut notes: Vec<MidiNote>) -> Vec<MidiNote> {
    notes.sort_unstable();
    notes.dedup();
    notes
}

/// A voicing of a triad taken through a move: the one note that moves does, in every
/// octave it is sounded, and the rest stay where they are.
pub fn transform_triad(notes: &[MidiNote], op: NeoRiemannianOp) -> Option<Vec<MidiNote>> {
    let (moving, by) = Triad::of(notes)?.voice_motion(op);
    Some(transform_voice(notes, moving, by))
}

/// These notes with every one of a pitch class moved by so many semitones.
fn transform_voice(notes: &[MidiNote], moving: PitchClass, by: i32) -> Vec<MidiNote> {
    let moved = |&note: &MidiNote| {
        if note.class() == moving {
            note.up(by)
        } else {
            note
        }
    };
    notes.iter().map(moved).collect()
}

/// Any notes taken through a move. A triad moves as one. One note is the root of a
/// major triad. A larger chord moves the triad at its core and keeps what it adds. Two
/// notes are a triad on the lower, minor if the other is its minor third.
pub fn transform_chord(notes: &[MidiNote], op: NeoRiemannianOp) -> Option<Vec<MidiNote>> {
    let sounded = tidy(notes.to_vec());
    let bass = *sounded.first()?;
    if let Some(moved) = transform_triad(&sounded, op) {
        return Some(tidy(moved));
    }
    let close =
        |root: MidiNote, quality: TriadQuality| [root, root.up(quality.third()), root.up(7)];
    let classes = Classes::of(&sounded);
    if classes.count() == 1 {
        return transform_triad(&close(seated(bass), TriadQuality::Major), op).map(tidy);
    }

    let core = Chord::of(&sounded).and_then(Chord::as_triad).or_else(|| {
        let roots = (0..12).map(|up| bass.class().up(up));
        let mut triads = roots.flat_map(|root| [Triad::major(root), Triad::minor(root)]);
        triads.find(|triad| classes.has_all(triad.sounding()))
    });
    if let Some(triad) = core {
        let (moving, by) = triad.voice_motion(op);
        if classes.has(moving) {
            let moved = transform_voice(&sounded, moving, by);
            return Some(tidy(moved));
        }
        let root = sounded.iter().find(|note| note.class() == triad.root);
        let root = seated(root.copied().unwrap_or(bass));
        let held = triad.classes();
        let added = sounded.iter().filter(|note| !held.contains(&note.class()));
        let moved = close(root, triad.transform(op).quality);
        return Some(tidy(added.copied().chain(moved).collect()));
    }

    let root = seated(bass);
    let quality = if classes.has(bass.class().up(3)) {
        TriadQuality::Minor
    } else {
        TriadQuality::Major
    };
    let moved = transform_triad(&close(root, quality), op)?;
    let above = sounded.iter().filter(|note| note.get() >= root.get() + 10);
    Some(tidy(moved.into_iter().chain(above.copied()).collect()))
}

/// What kind of chord a set of notes is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChordQuality {
    Single,
    Power,
    Major,
    Minor,
    Diminished,
    Augmented,
    Sus2,
    Sus4,
    Major7,
    Minor7,
    Dominant7,
    HalfDiminished7,
    Diminished7,
    MinorMajor7,
    AugmentedMajor7,
    Major6,
    Minor6,
    Add9,
    MinorAdd9,
    Major9,
    Minor9,
    Dominant9,
    Major11,
    Minor11,
    Dominant11,
    Major13,
    Minor13,
    Dominant13,
}

impl ChordQuality {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Single => "",
            Self::Power => "5",
            Self::Major => "",
            Self::Minor => "m",
            Self::Diminished => "dim",
            Self::Augmented => "aug",
            Self::Sus2 => "sus2",
            Self::Sus4 => "sus4",
            Self::Major7 => "maj7",
            Self::Minor7 => "m7",
            Self::Dominant7 => "7",
            Self::HalfDiminished7 => "m7♭5",
            Self::Diminished7 => "dim7",
            Self::MinorMajor7 => "m(maj7)",
            Self::AugmentedMajor7 => "maj7♯5",
            Self::Major6 => "6",
            Self::Minor6 => "m6",
            Self::Add9 => "add9",
            Self::MinorAdd9 => "m(add9)",
            Self::Major9 => "maj9",
            Self::Minor9 => "m9",
            Self::Dominant9 => "9",
            Self::Major11 => "maj11",
            Self::Minor11 => "m11",
            Self::Dominant11 => "11",
            Self::Major13 => "maj13",
            Self::Minor13 => "m13",
            Self::Dominant13 => "13",
        }
    }

    pub const fn triad_quality(self) -> Option<TriadQuality> {
        match self {
            Self::Major
            | Self::Major7
            | Self::Dominant7
            | Self::Major6
            | Self::Add9
            | Self::Major9
            | Self::Dominant9
            | Self::Major11
            | Self::Dominant11
            | Self::Major13
            | Self::Dominant13 => Some(TriadQuality::Major),
            Self::Minor
            | Self::Minor7
            | Self::MinorMajor7
            | Self::Minor6
            | Self::MinorAdd9
            | Self::Minor9
            | Self::Minor11
            | Self::Minor13 => Some(TriadQuality::Minor),
            _ => None,
        }
    }
}

/// What a set of notes is as a chord: its root, its kind, and the note in the bass when
/// that is not the root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub root: PitchClass,
    pub bass: Option<PitchClass>,
    pub quality: ChordQuality,
}

/// How much less likely a reading is that does not have its root in the bass.
const INVERSION_PENALTY: u8 = 3;

impl Chord {
    /// The chord these notes sound, in any octaves, whichever of them is lowest: a
    /// triad, a power chord, a sixth, seventh, ninth, eleventh or thirteenth, with or
    /// without its fifth. Of several readings the plainest wins, and one with its root
    /// in the bass over one without.
    pub fn of(notes: &[MidiNote]) -> Option<Self> {
        let bass = notes.iter().min()?.class();
        let classes = Classes::of(notes);
        if classes.count() == 1 {
            return Some(Self {
                root: bass,
                bass: None,
                quality: ChordQuality::Single,
            });
        }

        /// Each kind of chord by the classes above its root, and how plain a reading
        /// it is: the lower the plainer.
        const TEMPLATES: &[(ChordQuality, Classes, u8)] = &[
            (ChordQuality::Power, Classes::above_root(&[0, 7]), 0),
            (ChordQuality::Major, Classes::above_root(&[0, 4, 7]), 0),
            (ChordQuality::Minor, Classes::above_root(&[0, 3, 7]), 0),
            (ChordQuality::Diminished, Classes::above_root(&[0, 3, 6]), 1),
            (ChordQuality::Augmented, Classes::above_root(&[0, 4, 8]), 2),
            (ChordQuality::Sus4, Classes::above_root(&[0, 5, 7]), 2),
            (ChordQuality::Sus2, Classes::above_root(&[0, 2, 7]), 3),
            (ChordQuality::Major7, Classes::above_root(&[0, 4, 7, 11]), 0),
            (ChordQuality::Minor7, Classes::above_root(&[0, 3, 7, 10]), 0),
            (
                ChordQuality::Dominant7,
                Classes::above_root(&[0, 4, 7, 10]),
                0,
            ),
            (ChordQuality::Dominant7, Classes::above_root(&[0, 4, 10]), 2),
            (ChordQuality::Major7, Classes::above_root(&[0, 4, 11]), 2),
            (
                ChordQuality::HalfDiminished7,
                Classes::above_root(&[0, 3, 6, 10]),
                1,
            ),
            (
                ChordQuality::Diminished7,
                Classes::above_root(&[0, 3, 6, 9]),
                2,
            ),
            (
                ChordQuality::MinorMajor7,
                Classes::above_root(&[0, 3, 7, 11]),
                1,
            ),
            (
                ChordQuality::AugmentedMajor7,
                Classes::above_root(&[0, 4, 8, 11]),
                2,
            ),
            (ChordQuality::Add9, Classes::above_root(&[0, 2, 4, 7]), 1),
            (
                ChordQuality::MinorAdd9,
                Classes::above_root(&[0, 2, 3, 7]),
                1,
            ),
            (ChordQuality::Major6, Classes::above_root(&[0, 4, 7, 9]), 1),
            (ChordQuality::Minor6, Classes::above_root(&[0, 3, 7, 9]), 1),
            (
                ChordQuality::Major9,
                Classes::above_root(&[0, 2, 4, 7, 11]),
                0,
            ),
            (
                ChordQuality::Minor9,
                Classes::above_root(&[0, 2, 3, 7, 10]),
                0,
            ),
            (
                ChordQuality::Dominant9,
                Classes::above_root(&[0, 2, 4, 7, 10]),
                0,
            ),
            (ChordQuality::Major9, Classes::above_root(&[0, 2, 4, 11]), 1),
            (ChordQuality::Minor9, Classes::above_root(&[0, 2, 3, 10]), 1),
            (
                ChordQuality::Dominant9,
                Classes::above_root(&[0, 2, 4, 10]),
                1,
            ),
            (
                ChordQuality::Major11,
                Classes::above_root(&[0, 2, 4, 5, 7, 11]),
                0,
            ),
            (
                ChordQuality::Minor11,
                Classes::above_root(&[0, 2, 3, 5, 7, 10]),
                0,
            ),
            (
                ChordQuality::Dominant11,
                Classes::above_root(&[0, 2, 4, 5, 7, 10]),
                0,
            ),
            (
                ChordQuality::Major11,
                Classes::above_root(&[0, 4, 5, 7, 11]),
                1,
            ),
            (
                ChordQuality::Minor11,
                Classes::above_root(&[0, 3, 5, 7, 10]),
                1,
            ),
            (
                ChordQuality::Dominant11,
                Classes::above_root(&[0, 2, 5, 7, 10]),
                1,
            ),
            (
                ChordQuality::Minor11,
                Classes::above_root(&[0, 2, 3, 5, 10]),
                1,
            ),
            (
                ChordQuality::Major13,
                Classes::above_root(&[0, 2, 4, 7, 9, 11]),
                0,
            ),
            (
                ChordQuality::Minor13,
                Classes::above_root(&[0, 2, 3, 7, 9, 10]),
                0,
            ),
            (
                ChordQuality::Dominant13,
                Classes::above_root(&[0, 2, 4, 7, 9, 10]),
                0,
            ),
            (
                ChordQuality::Major13,
                Classes::above_root(&[0, 4, 7, 9, 11]),
                0,
            ),
            (
                ChordQuality::Minor13,
                Classes::above_root(&[0, 3, 7, 9, 10]),
                0,
            ),
            (
                ChordQuality::Dominant13,
                Classes::above_root(&[0, 4, 7, 9, 10]),
                0,
            ),
            (
                ChordQuality::Major13,
                Classes::above_root(&[0, 4, 9, 11]),
                1,
            ),
            (
                ChordQuality::Dominant13,
                Classes::above_root(&[0, 4, 9, 10]),
                1,
            ),
            (
                ChordQuality::Dominant13,
                Classes::above_root(&[0, 2, 4, 9, 10]),
                1,
            ),
            (
                ChordQuality::Major13,
                Classes::above_root(&[0, 2, 4, 9, 11]),
                1,
            ),
            (
                ChordQuality::Minor13,
                Classes::above_root(&[0, 2, 3, 9, 10]),
                1,
            ),
        ];

        let mut best: Option<(u8, Self)> = None;
        for root in (0..12)
            .map(|up| bass.up(up))
            .filter(|&root| classes.has(root))
        {
            let above = classes.seen_from(root);
            let inverted = root != bass;
            for &(quality, template, plainness) in TEMPLATES {
                let score = plainness + u8::from(inverted) * INVERSION_PENALTY;
                if above == template && best.is_none_or(|(least, _)| score < least) {
                    let bass = inverted.then_some(bass);
                    best = Some((
                        score,
                        Self {
                            root,
                            bass,
                            quality,
                        },
                    ));
                }
            }
        }
        best.map(|(_, chord)| chord)
    }

    /// The chord as it is written: `Cm9`, `G13`, `C/E`.
    pub fn name(self, spelling: Spelling) -> String {
        let chord = format!("{}{}", self.root.name(spelling), self.quality.suffix());
        match self.bass {
            Some(bass) => format!("{chord}/{}", bass.name(spelling)),
            None => chord,
        }
    }

    /// The major or minor triad at its core, if it has one.
    pub const fn as_triad(self) -> Option<Triad> {
        match self.quality.triad_quality() {
            Some(quality) => Some(Triad {
                root: self.root,
                quality,
            }),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes<const N: usize>(numbers: [i32; N]) -> [MidiNote; N] {
        numbers.map(MidiNote::nearest)
    }

    fn numbers(notes: Vec<MidiNote>) -> Vec<u8> {
        notes.into_iter().map(MidiNote::get).collect()
    }

    #[test]
    fn a_set_of_notes_is_named_as_the_plainest_chord_it_sounds() {
        let name = |chord: &[MidiNote]| Chord::of(chord).map(|chord| chord.name(Spelling::Sharps));
        assert_eq!(name(&notes([60, 64, 67])).as_deref(), Some("C"));
        assert_eq!(name(&notes([64, 67, 72])).as_deref(), Some("C/E"));
        assert_eq!(name(&notes([60, 63, 67, 70, 74])).as_deref(), Some("Cm9"));
        assert_eq!(name(&notes([62, 65, 69, 72, 76])).as_deref(), Some("Dm9"));
        assert_eq!(name(&notes([55, 59, 64, 65])).as_deref(), Some("G13"));
        assert_eq!(name(&notes([60, 72])).as_deref(), Some("C"));
        assert_eq!(name(&notes([60, 61, 62])), None);
        assert_eq!(name(&[]), None);

        let d_flat = Chord::of(&notes([61, 65, 68, 72])).unwrap();
        assert_eq!(d_flat.name(Spelling::Flats), "D♭maj7");
        assert_eq!(d_flat.name(Spelling::Sharps), "C♯maj7");
        assert_eq!(d_flat.as_triad(), Some(Triad::major(PitchClass::new(1))));
        assert_eq!(Chord::of(&notes([60, 67])).unwrap().as_triad(), None);
    }

    #[test]
    fn each_move_between_triads_undoes_itself_and_moves_one_voice() {
        for root in (0..12).map(PitchClass::new) {
            for triad in [Triad::major(root), Triad::minor(root)] {
                for op in NeoRiemannianOp::ALL {
                    let next = triad.transform(op);
                    assert_eq!(next.transform(op), triad);
                    let close = triad.notes(4).unwrap();
                    let moved = transform_triad(&close, op).unwrap();
                    assert_eq!(Triad::of(&moved), Some(next));
                    let kept = moved.iter().zip(close);
                    assert_eq!(kept.filter(|(moved, was)| *moved == was).count(), 2);
                }
            }
        }
        let c = Triad::major(PitchClass::C);
        assert_eq!(
            c.transform(NeoRiemannianOp::Parallel)
                .name(Spelling::Common),
            "Cm"
        );
        assert_eq!(
            c.transform(NeoRiemannianOp::Leittonwechsel)
                .name(Spelling::Common),
            "Em"
        );
        assert_eq!(
            c.transform(NeoRiemannianOp::Relative)
                .name(Spelling::Common),
            "Am"
        );
        assert_eq!(c.notes(4), Some(notes([60, 64, 67])));
        assert_eq!(c.classes().map(PitchClass::get), [0, 4, 7]);
        assert_eq!(Triad::of(&notes([64, 72, 79, 84])), Some(c));
        assert_eq!(Triad::of(&notes([60, 64])), None);
    }

    #[test]
    fn a_triad_is_voiced_in_an_octave_only_where_all_its_notes_are() {
        let c = Triad::major(PitchClass::C);
        assert_eq!(c.notes(9), Some(notes([120, 124, 127])));
        assert_eq!(c.notes(-1), Some(notes([0, 4, 7])));
        let b = Triad::major(PitchClass::new(11));
        assert_eq!(b.notes(8), Some(notes([119, 123, 126])));
        assert_eq!(b.notes(9), None);
        assert_eq!(Triad::minor(PitchClass::new(1)).notes(9), None);
        assert_eq!(
            (c.notes(-2), c.notes(i8::MAX), c.notes(i8::MIN)),
            (None, None, None)
        );
    }

    #[test]
    fn any_notes_go_through_a_move() {
        let parallel =
            |chord: &[MidiNote]| transform_chord(chord, NeoRiemannianOp::Parallel).map(numbers);
        // One note is the root of a major triad.
        assert_eq!(parallel(&notes([60])), Some(vec![60, 63, 67]));
        assert_eq!(parallel(&notes([60, 63, 67])), Some(vec![60, 64, 67]));
        assert_eq!(parallel(&notes([127])), Some(vec![115, 118, 122]));
        // A seventh chord moves the triad at its core and keeps its seventh.
        assert_eq!(
            parallel(&notes([60, 64, 67, 70])),
            Some(vec![60, 63, 67, 70])
        );
        // Two notes are a triad on the lower: minor if the other is its minor third.
        assert_eq!(parallel(&notes([60, 63])), Some(vec![60, 64, 67]));
        assert_eq!(parallel(&notes([60, 62])), Some(vec![60, 63, 67]));
        assert_eq!(parallel(&notes([60, 62, 74])), Some(vec![60, 63, 67, 74]));
        assert_eq!(parallel(&[]), None);
    }
}
