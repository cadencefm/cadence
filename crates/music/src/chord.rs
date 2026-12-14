//! Chords: triads and their transformations, chord qualities, and naming a set of notes.
use crate::pitch::pitch_class_name_in_key;
use cadence_notation::note::pitch_class_name;

/// Consonant triad quality for Neo-Riemannian Tonnetz transformations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TriadQuality {
    Major,
    Minor,
}

impl TriadQuality {
    #[inline]
    pub const fn third_interval(self) -> u8 {
        match self {
            Self::Major => 4,
            Self::Minor => 3,
        }
    }

    #[inline]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Major => "",
            Self::Minor => "m",
        }
    }
}

/// Atomic Neo-Riemannian Tonnetz involution (`P`, `L`, `R`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NeoRiemannianOp {
    /// Parallel: preserves root & 5th, moves 3rd by ±1 semitone (`C <-> Cm`).
    Parallel,
    /// Leittonwechsel (Leading-Tone Exchange): preserves minor 3rd, moves remaining voice by ±1 semitone (`C <-> Em`).
    Leittonwechsel,
    /// Relative: preserves major 3rd, moves remaining voice by ±2 semitones (`C <-> Am`).
    Relative,
}

impl NeoRiemannianOp {
    #[inline]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Parallel => "P",
            Self::Leittonwechsel => "L",
            Self::Relative => "R",
        }
    }
}

/// Pitch-class Major or Minor triad (`root_pc ∈ 0..12`) supporting exact Neo-Riemannian
/// `P`, `L`, `R` involutions and parsimonious voice-leading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Triad {
    pub root_pc: u8,
    pub quality: TriadQuality,
}

impl Triad {
    #[inline]
    pub const fn new(root_pc: u8, quality: TriadQuality) -> Self {
        Self {
            root_pc: root_pc % 12,
            quality,
        }
    }

    #[inline]
    pub const fn major(root_pc: u8) -> Self {
        Self::new(root_pc, TriadQuality::Major)
    }

    #[inline]
    pub const fn minor(root_pc: u8) -> Self {
        Self::new(root_pc, TriadQuality::Minor)
    }

    #[inline]
    pub const fn pitch_classes(self) -> [u8; 3] {
        let r = self.root_pc % 12;
        [r, (r + self.quality.third_interval()) % 12, (r + 7) % 12]
    }

    #[inline]
    pub const fn pitch_class_mask(self) -> u16 {
        let [a, b, c] = self.pitch_classes();
        (1_u16 << a) | (1_u16 << b) | (1_u16 << c)
    }

    #[inline]
    pub const fn parallel(self) -> Self {
        let r = self.root_pc % 12;
        match self.quality {
            TriadQuality::Major => Self::minor(r),
            TriadQuality::Minor => Self::major(r),
        }
    }

    #[inline]
    pub const fn leittonwechsel(self) -> Self {
        let r = self.root_pc % 12;
        match self.quality {
            TriadQuality::Major => Self::minor((r + 4) % 12),
            TriadQuality::Minor => Self::major((r + 8) % 12),
        }
    }

    #[inline]
    pub const fn relative(self) -> Self {
        let r = self.root_pc % 12;
        match self.quality {
            TriadQuality::Major => Self::minor((r + 9) % 12),
            TriadQuality::Minor => Self::major((r + 3) % 12),
        }
    }

    #[inline]
    pub const fn transform(self, op: NeoRiemannianOp) -> Self {
        match op {
            NeoRiemannianOp::Parallel => self.parallel(),
            NeoRiemannianOp::Leittonwechsel => self.leittonwechsel(),
            NeoRiemannianOp::Relative => self.relative(),
        }
    }

    #[inline]
    pub const fn voice_motion(self, op: NeoRiemannianOp) -> (u8, i8) {
        let r = self.root_pc % 12;
        match (self.quality, op) {
            (TriadQuality::Major, NeoRiemannianOp::Parallel) => ((r + 4) % 12, -1),
            (TriadQuality::Minor, NeoRiemannianOp::Parallel) => ((r + 3) % 12, 1),
            (TriadQuality::Major, NeoRiemannianOp::Leittonwechsel) => (r, -1),
            (TriadQuality::Minor, NeoRiemannianOp::Leittonwechsel) => ((r + 7) % 12, 1),
            (TriadQuality::Major, NeoRiemannianOp::Relative) => ((r + 7) % 12, 2),
            (TriadQuality::Minor, NeoRiemannianOp::Relative) => (r, -2),
        }
    }

    #[inline]
    pub fn to_midi(self, octave: i8) -> [u8; 3] {
        let base = (i16::from(octave) + 1) * 12 + i16::from(self.root_pc % 12);
        let third = base + i16::from(self.quality.third_interval());
        let fifth = base + 7;
        [
            base.clamp(0, 127) as u8,
            third.clamp(0, 127) as u8,
            fifth.clamp(0, 127) as u8,
        ]
    }

    pub fn from_midi_notes(notes: &[u8]) -> Option<Self> {
        let mask = pitch_class_mask(notes);
        if mask.count_ones() != 3 {
            return None;
        }
        for root in 0..12_u8 {
            let maj = Self::major(root);
            if maj.pitch_class_mask() == mask {
                return Some(maj);
            }
            let min = Self::minor(root);
            if min.pitch_class_mask() == mask {
                return Some(min);
            }
        }
        None
    }

    pub fn label(self) -> String {
        format!(
            "{}{}",
            pitch_class_name(self.root_pc),
            self.quality.suffix()
        )
    }
}

/// Apply a parsimonious Neo-Riemannian `P`/`L`/`R` transformation directly to a MIDI voicing.
pub fn transform_midi_triad(notes: &[u8], op: NeoRiemannianOp) -> Option<Vec<u8>> {
    let triad = Triad::from_midi_notes(notes)?;
    let (moving_pc, delta) = triad.voice_motion(op);
    let transformed: Vec<u8> = notes
        .iter()
        .map(|&m| {
            if m % 12 == moving_pc {
                (i16::from(m) + i16::from(delta)).clamp(0, 127) as u8
            } else {
                m.min(127)
            }
        })
        .collect();
    Some(transformed)
}

/// Apply a Neo-Riemannian `P`/`L`/`R` transformation across single pitches, consonant triads,
/// dyads, and 4+ note extended chords (`7th`, `9th`, `11th`, `13th`, `add9`, `6th`).
pub fn transform_midi_chord_plr(notes: &[u8], op: NeoRiemannianOp) -> Option<Vec<u8>> {
    if notes.is_empty() {
        return None;
    }

    let mut sorted: Vec<u8> = notes.iter().map(|&m| m.min(127)).collect();
    sorted.sort_unstable();
    sorted.dedup();

    if let Some(mut out) = transform_midi_triad(&sorted, op) {
        out.sort_unstable();
        out.dedup();
        return Some(out);
    }

    let mask = pitch_class_mask(&sorted);
    let bass = sorted[0];

    if mask.count_ones() == 1 {
        let root_midi = if bass > 118 { bass - 12 } else { bass };
        let seed = [root_midi, root_midi + 4, root_midi + 7];
        let mut out = transform_midi_triad(&seed, op)?;
        out.sort_unstable();
        out.dedup();
        return Some(out);
    }

    let core_triad = analyze_chord(&sorted)
        .and_then(ChordAnalysis::as_triad)
        .or_else(|| {
            for offset in 0..12_u8 {
                let cand = (bass % 12 + offset) % 12;
                let maj = Triad::major(cand);
                if (mask & maj.pitch_class_mask()) == maj.pitch_class_mask() {
                    return Some(maj);
                }
                let min = Triad::minor(cand);
                if (mask & min.pitch_class_mask()) == min.pitch_class_mask() {
                    return Some(min);
                }
            }
            None
        });

    if let Some(triad) = core_triad {
        let (moving_pc, delta) = triad.voice_motion(op);
        if sorted.iter().any(|&m| m % 12 == moving_pc) {
            let mut out: Vec<u8> = sorted
                .iter()
                .map(|&m| {
                    if m % 12 == moving_pc {
                        (i16::from(m) + i16::from(delta)).clamp(0, 127) as u8
                    } else {
                        m
                    }
                })
                .collect();
            out.sort_unstable();
            out.dedup();
            return Some(out);
        }

        let root_anchor = sorted
            .iter()
            .copied()
            .find(|&m| m % 12 == triad.root_pc)
            .unwrap_or(bass);
        let root_midi = if root_anchor > 118 {
            root_anchor - 12
        } else {
            root_anchor
        };
        let next_triad = triad.transform(op);
        let triad_pcs = triad.pitch_classes();
        let mut out: Vec<u8> = sorted
            .into_iter()
            .filter(|&m| !triad_pcs.contains(&(m % 12)))
            .collect();
        out.push(root_midi);
        out.push(
            (i16::from(root_midi) + i16::from(next_triad.quality.third_interval())).clamp(0, 127)
                as u8,
        );
        out.push((i16::from(root_midi) + 7).clamp(0, 127) as u8);
        out.sort_unstable();
        out.dedup();
        return Some(out);
    }

    let root_midi = if bass > 118 { bass - 12 } else { bass };
    let base_quality = if (mask & (1_u16 << ((bass + 3) % 12))) != 0 {
        TriadQuality::Minor
    } else {
        TriadQuality::Major
    };
    let seed = [
        root_midi,
        root_midi + base_quality.third_interval(),
        root_midi + 7,
    ];
    let mut out = transform_midi_triad(&seed, op)?;
    for &m in &sorted {
        if m >= root_midi.saturating_add(10) {
            out.push(m);
        }
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}

/// Recognized chord quality returned by [`analyze_chord`].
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

    #[inline]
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

/// Structured chord-name analysis produced by [`analyze_chord`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChordAnalysis {
    pub root_pc: u8,
    pub bass_pc: Option<u8>,
    pub quality: ChordQuality,
}

impl ChordAnalysis {
    pub fn name(self) -> String {
        self.name_in_key(false)
    }

    pub fn name_in_key(self, prefers_flats: bool) -> String {
        let base = format!(
            "{}{}",
            pitch_class_name_in_key(self.root_pc, prefers_flats),
            self.quality.suffix()
        );
        match self.bass_pc {
            Some(b_pc)
                if self.quality != ChordQuality::Single && b_pc % 12 != self.root_pc % 12 =>
            {
                format!("{base}/{}", pitch_class_name_in_key(b_pc, prefers_flats))
            }
            _ => base,
        }
    }

    #[inline]
    pub const fn as_triad(self) -> Option<Triad> {
        match self.quality.triad_quality() {
            Some(q) => Some(Triad::new(self.root_pc, q)),
            None => None,
        }
    }
}

const PITCH_CLASS_MASK_ALL: u16 = (1_u16 << 12) - 1;
const INVERSION_SCORE_PENALTY: u8 = 3;

#[inline]
fn pitch_class_mask(notes: &[u8]) -> u16 {
    let mut mask = 0_u16;
    for &m in notes {
        mask |= 1_u16 << (m % 12);
    }
    mask
}

#[inline]
const fn interval_mask(intervals: &[u8]) -> u16 {
    let mut mask = 0_u16;
    let mut i = 0;
    while i < intervals.len() {
        mask |= 1_u16 << (intervals[i] % 12);
        i += 1;
    }
    mask
}

#[inline]
const fn rotate_mask_to_root(mask: u16, root_pc: u8) -> u16 {
    let r = (root_pc % 12) as u32;
    let low = mask >> r;
    let high = (mask << (12 - r)) & PITCH_CLASS_MASK_ALL;
    (low | high) & PITCH_CLASS_MASK_ALL
}

/// Identify a chord from arbitrary MIDI note numbers (handling inversions, octave doublings,
/// triads, power chords, 6th/7th/add9/9th/11th/13th chords, shell voicings, and slash-bass notation).
pub fn analyze_chord(notes: &[u8]) -> Option<ChordAnalysis> {
    if notes.is_empty() {
        return None;
    }
    let bass_midi = *notes.iter().min()?;
    let lowest_pc = bass_midi % 12;
    let mask = pitch_class_mask(notes);
    let unique_pcs = mask.count_ones();
    if unique_pcs == 1 {
        return Some(ChordAnalysis {
            root_pc: lowest_pc,
            bass_pc: None,
            quality: ChordQuality::Single,
        });
    }

    const TEMPLATES: &[(ChordQuality, u16, u8)] = &[
        (ChordQuality::Power, interval_mask(&[0, 7]), 0),
        (ChordQuality::Major, interval_mask(&[0, 4, 7]), 0),
        (ChordQuality::Minor, interval_mask(&[0, 3, 7]), 0),
        (ChordQuality::Diminished, interval_mask(&[0, 3, 6]), 1),
        (ChordQuality::Augmented, interval_mask(&[0, 4, 8]), 2),
        (ChordQuality::Sus4, interval_mask(&[0, 5, 7]), 2),
        (ChordQuality::Sus2, interval_mask(&[0, 2, 7]), 3),
        (ChordQuality::Major7, interval_mask(&[0, 4, 7, 11]), 0),
        (ChordQuality::Minor7, interval_mask(&[0, 3, 7, 10]), 0),
        (ChordQuality::Dominant7, interval_mask(&[0, 4, 7, 10]), 0),
        (ChordQuality::Dominant7, interval_mask(&[0, 4, 10]), 2),
        (ChordQuality::Major7, interval_mask(&[0, 4, 11]), 2),
        (
            ChordQuality::HalfDiminished7,
            interval_mask(&[0, 3, 6, 10]),
            1,
        ),
        (ChordQuality::Diminished7, interval_mask(&[0, 3, 6, 9]), 2),
        (ChordQuality::MinorMajor7, interval_mask(&[0, 3, 7, 11]), 1),
        (
            ChordQuality::AugmentedMajor7,
            interval_mask(&[0, 4, 8, 11]),
            2,
        ),
        (ChordQuality::Add9, interval_mask(&[0, 2, 4, 7]), 1),
        (ChordQuality::MinorAdd9, interval_mask(&[0, 2, 3, 7]), 1),
        (ChordQuality::Major6, interval_mask(&[0, 4, 7, 9]), 1),
        (ChordQuality::Minor6, interval_mask(&[0, 3, 7, 9]), 1),
        (ChordQuality::Major9, interval_mask(&[0, 2, 4, 7, 11]), 0),
        (ChordQuality::Minor9, interval_mask(&[0, 2, 3, 7, 10]), 0),
        (ChordQuality::Dominant9, interval_mask(&[0, 2, 4, 7, 10]), 0),
        (ChordQuality::Major9, interval_mask(&[0, 2, 4, 11]), 1),
        (ChordQuality::Minor9, interval_mask(&[0, 2, 3, 10]), 1),
        (ChordQuality::Dominant9, interval_mask(&[0, 2, 4, 10]), 1),
        (
            ChordQuality::Major11,
            interval_mask(&[0, 2, 4, 5, 7, 11]),
            0,
        ),
        (
            ChordQuality::Minor11,
            interval_mask(&[0, 2, 3, 5, 7, 10]),
            0,
        ),
        (
            ChordQuality::Dominant11,
            interval_mask(&[0, 2, 4, 5, 7, 10]),
            0,
        ),
        (ChordQuality::Major11, interval_mask(&[0, 4, 5, 7, 11]), 1),
        (ChordQuality::Minor11, interval_mask(&[0, 3, 5, 7, 10]), 1),
        (
            ChordQuality::Dominant11,
            interval_mask(&[0, 2, 5, 7, 10]),
            1,
        ),
        (ChordQuality::Minor11, interval_mask(&[0, 2, 3, 5, 10]), 1),
        (
            ChordQuality::Major13,
            interval_mask(&[0, 2, 4, 7, 9, 11]),
            0,
        ),
        (
            ChordQuality::Minor13,
            interval_mask(&[0, 2, 3, 7, 9, 10]),
            0,
        ),
        (
            ChordQuality::Dominant13,
            interval_mask(&[0, 2, 4, 7, 9, 10]),
            0,
        ),
        (ChordQuality::Major13, interval_mask(&[0, 4, 7, 9, 11]), 0),
        (ChordQuality::Minor13, interval_mask(&[0, 3, 7, 9, 10]), 0),
        (
            ChordQuality::Dominant13,
            interval_mask(&[0, 4, 7, 9, 10]),
            0,
        ),
        (ChordQuality::Major13, interval_mask(&[0, 4, 9, 11]), 1),
        (ChordQuality::Dominant13, interval_mask(&[0, 4, 9, 10]), 1),
        (
            ChordQuality::Dominant13,
            interval_mask(&[0, 2, 4, 9, 10]),
            1,
        ),
        (ChordQuality::Major13, interval_mask(&[0, 2, 4, 9, 11]), 1),
        (ChordQuality::Minor13, interval_mask(&[0, 2, 3, 9, 10]), 1),
    ];

    let mut best: Option<(u8, ChordAnalysis)> = None;
    for offset in 0..12_u8 {
        let root_pc = (lowest_pc + offset) % 12;
        if (mask & (1_u16 << root_pc)) == 0 {
            continue;
        }
        let rel = rotate_mask_to_root(mask, root_pc);
        for &(quality, tmpl, rank) in TEMPLATES {
            if rel == tmpl {
                let is_inverted = root_pc != lowest_pc;
                let inversion_penalty = u8::from(is_inverted) * INVERSION_SCORE_PENALTY;
                let score = rank.saturating_add(inversion_penalty);
                let cand = ChordAnalysis {
                    root_pc,
                    bass_pc: is_inverted.then_some(lowest_pc),
                    quality,
                };
                if best.is_none_or(|(best_score, _)| score < best_score) {
                    best = Some((score, cand));
                }
            }
        }
    }
    best.map(|(_, analysis)| analysis)
}
