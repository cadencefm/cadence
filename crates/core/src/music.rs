//! Core musical primitives shared across material definitions, evaluation, and playback.
//!
//! Pure types only: notes, chord tones, step conditions, scales, pitch helpers, and end rules.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub const MAX_STEPS_PER_BAR: usize = 64;
pub const MAX_CHORD_TONES: usize = 5;
pub const MIN_GATE_STEPS: f32 = 0.05;
pub const MAX_GATE_STEPS: f32 = 64.0;
pub const MAX_RETRIGGER: u8 = 8;
pub const DEFAULT_VELOCITY: f32 = 0.8;
pub const DEFAULT_GATE: f32 = 0.75;
/// Inclusive bounds on scale degree values (`-127..=128` covers full MIDI `0..=127`
/// across any `root_midi` and any scale including 12-tone chromatic without clamping).
pub const MIN_DEGREE: i16 = -127;
pub const MAX_DEGREE: i16 = 128;

/// Musical meter in 16th-note step units (`denominator ∈ {2, 4, 8, 16}`,
/// `1 <= numerator <= 32`, `steps_per_bar <= MAX_STEPS_PER_BAR`).
///
/// Compound `/8` meters (`6/8`, `9/8`, `12/8`, ...) group beats by dotted quarter
/// (`6` sixteenth steps per beat); simple meters and odd `/8` meters (`3/8`, `5/8`, `7/8`)
/// group beats by `16 / denominator` steps per beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeSignature {
    pub numerator: u8,
    pub denominator: u8,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self::COMMON
    }
}

impl TimeSignature {
    pub const COMMON: Self = Self {
        numerator: 4,
        denominator: 4,
    };

    pub const PRESETS: [Self; 14] = [
        Self {
            numerator: 2,
            denominator: 4,
        },
        Self {
            numerator: 3,
            denominator: 4,
        },
        Self {
            numerator: 4,
            denominator: 4,
        },
        Self {
            numerator: 5,
            denominator: 4,
        },
        Self {
            numerator: 6,
            denominator: 4,
        },
        Self {
            numerator: 7,
            denominator: 4,
        },
        Self {
            numerator: 3,
            denominator: 8,
        },
        Self {
            numerator: 5,
            denominator: 8,
        },
        Self {
            numerator: 6,
            denominator: 8,
        },
        Self {
            numerator: 7,
            denominator: 8,
        },
        Self {
            numerator: 9,
            denominator: 8,
        },
        Self {
            numerator: 12,
            denominator: 8,
        },
        Self {
            numerator: 7,
            denominator: 16,
        },
        Self {
            numerator: 11,
            denominator: 16,
        },
    ];

    pub fn new(numerator: u8, denominator: u8) -> Result<Self> {
        let ts = Self {
            numerator,
            denominator,
        };
        ts.validate()?;
        Ok(ts)
    }

    pub fn validate(self) -> Result<()> {
        ensure!(
            matches!(self.denominator, 2 | 4 | 8 | 16),
            "Time signature denominator must be 2, 4, 8, or 16, got {}",
            self.denominator
        );
        ensure!(
            (1..=32).contains(&self.numerator),
            "Time signature numerator must be 1..=32, got {}",
            self.numerator
        );
        let spb = self.steps_per_bar();
        ensure!(
            (1..=MAX_STEPS_PER_BAR).contains(&spb),
            "Time signature {}/{} has {} steps/bar (max {})",
            self.numerator,
            self.denominator,
            spb,
            MAX_STEPS_PER_BAR
        );
        Ok(())
    }

    /// Number of 16th-note steps in one full bar.
    #[inline]
    pub const fn steps_per_bar(self) -> usize {
        let unit = match self.denominator {
            2 => 8,
            4 => 4,
            8 => 2,
            16 => 1,
            _ => 4,
        };
        let n = if self.numerator == 0 {
            4
        } else {
            self.numerator as usize
        };
        n * unit
    }

    /// True for compound `/8` meters (`6/8`, `9/8`, `12/8`, ...).
    #[inline]
    pub const fn is_compound(self) -> bool {
        self.denominator == 8 && self.numerator >= 6 && self.numerator.is_multiple_of(3)
    }

    /// Number of 16th-note steps per musical beat (`6` for compound `/8`, else `16 / denominator`).
    #[inline]
    pub const fn steps_per_beat(self) -> usize {
        if self.is_compound() {
            6
        } else {
            match self.denominator {
                2 => 8,
                4 => 4,
                8 => 2,
                16 => 1,
                _ => 4,
            }
        }
    }

    /// Number of musical beats in one full bar (`steps_per_bar / steps_per_beat`).
    #[inline]
    pub const fn beats_per_bar(self) -> usize {
        self.steps_per_bar() / self.steps_per_beat()
    }

    pub fn label(self) -> String {
        format!("{}/{}", self.numerator, self.denominator)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        let (num_str, den_str) = trimmed.split_once('/').ok_or_else(|| {
            anyhow::anyhow!("Time signature must look like N/D (e.g. 4/4, 3/4, 6/8, 7/8)")
        })?;
        let numerator: u8 = num_str
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid time signature numerator '{num_str}'"))?;
        let denominator: u8 = den_str
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid time signature denominator '{den_str}'"))?;
        Self::new(numerator, denominator)
    }

    /// Step through common musical meter presets (`delta = -1` or `+1`).
    pub fn cycle(self, delta: i8) -> Self {
        let pos = Self::PRESETS
            .iter()
            .position(|&ts| ts == self)
            .map(|i| i as isize)
            .unwrap_or_else(|| {
                let spb = self.steps_per_bar();
                Self::PRESETS
                    .iter()
                    .position(|ts| ts.steps_per_bar() >= spb)
                    .unwrap_or(0) as isize
            });
        let next = (pos + isize::from(delta)).rem_euclid(Self::PRESETS.len() as isize) as usize;
        Self::PRESETS[next]
    }
}

impl std::fmt::Display for TimeSignature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
    }
}

/// What song playback does at the end of the arrangement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndRule {
    /// Return to the start.
    #[default]
    Loop,
    /// Stop and return to the start.
    Stop,
    /// Keep the clock running past the end; nothing authored plays there.
    Continue,
}

impl EndRule {
    pub fn is_loop(&self) -> bool {
        *self == EndRule::Loop
    }

    pub fn label(self) -> &'static str {
        match self {
            EndRule::Loop => "loop",
            EndRule::Stop => "stop",
            EndRule::Continue => "continue",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "loop" => Some(EndRule::Loop),
            "stop" => Some(EndRule::Stop),
            "continue" => Some(EndRule::Continue),
            _ => None,
        }
    }

    /// The next rule, for a key that cycles them.
    pub fn next(self) -> Self {
        match self {
            EndRule::Loop => EndRule::Stop,
            EndRule::Stop => EndRule::Continue,
            EndRule::Continue => EndRule::Loop,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepCondition {
    pub turn: u8,
    pub every: u8,
}

impl Default for StepCondition {
    fn default() -> Self {
        Self { turn: 1, every: 1 }
    }
}

impl StepCondition {
    pub const ALWAYS: Self = Self { turn: 1, every: 1 };

    pub fn is_always(&self) -> bool {
        *self == Self::ALWAYS
    }

    pub fn matches(self, pass_one_based: u64) -> bool {
        if self.every <= 1 {
            return true;
        }
        let every = u64::from(self.every);
        let turn = u64::from(self.turn.clamp(1, self.every));
        (pass_one_based.saturating_sub(1) % every) + 1 == turn
    }

    pub fn label(self) -> String {
        format!("{}:{}", self.turn, self.every)
    }

    pub fn cycle(self, delta: i8) -> Self {
        const PRESETS: [(u8, u8); 12] = [
            (1, 1),
            (1, 2),
            (2, 2),
            (1, 3),
            (2, 3),
            (3, 3),
            (1, 4),
            (2, 4),
            (3, 4),
            (4, 4),
            (4, 8),
            (8, 8),
        ];
        let pos = PRESETS
            .iter()
            .position(|&(t, e)| t == self.turn && e == self.every)
            .unwrap_or(0) as isize;
        let next = (pos + isize::from(delta)).rem_euclid(PRESETS.len() as isize) as usize;
        let (turn, every) = PRESETS[next];
        Self { turn, every }
    }
}

/// How a note names its pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pitch {
    /// A scale degree (one-based) with a chromatic offset. It follows the key, the harmony
    /// and transposition.
    Degree { degree: i16, accidental: i8 },
    /// A fixed MIDI note, as a drum pattern uses. It is never re-pitched: the key, the
    /// harmony, transposition and range folding leave it as written.
    Midi(u8),
}

impl Default for Pitch {
    fn default() -> Self {
        Self::degree(1)
    }
}

impl Pitch {
    /// The natural scale degree `degree`.
    pub const fn degree(degree: i16) -> Self {
        Self::Degree {
            degree,
            accidental: 0,
        }
    }

    /// True for a fixed MIDI note.
    pub const fn is_absolute(self) -> bool {
        matches!(self, Self::Midi(_))
    }

    /// The MIDI note this pitch sounds in a key.
    pub fn midi(self, root_midi: u8, scale: &[i8]) -> u8 {
        match self {
            Self::Degree { degree, accidental } => {
                pitch_midi(root_midi, scale, degree, accidental, 0)
            }
            Self::Midi(midi) => midi,
        }
    }

    /// The pitch a number of scale degrees away. An absolute note is left as written.
    pub fn shifted_degrees(self, offset: i16) -> Self {
        match self {
            Self::Degree { degree, accidental } => Self::Degree {
                degree: (i32::from(degree) + i32::from(offset))
                    .clamp(i32::from(MIN_DEGREE), i32::from(MAX_DEGREE))
                    as i16,
                accidental,
            },
            Self::Midi(_) => self,
        }
    }

    /// The pitch a number of semitones away in a key, spelled as the nearest scale degree.
    /// An absolute note is left as written.
    pub fn transposed(self, semitones: i32, root_midi: u8, scale: &[i8]) -> Self {
        match self {
            Self::Degree { degree, accidental } => Self::from_midi_in_key(
                pitch_midi(root_midi, scale, degree, accidental, semitones),
                root_midi,
                scale,
            ),
            Self::Midi(_) => self,
        }
    }

    /// The scale degree and accidental that sound `midi` in a key.
    pub fn from_midi_in_key(midi: u8, root_midi: u8, scale: &[i8]) -> Self {
        let (degree, accidental) = midi_to_degree(root_midi, scale, midi, 0);
        Self::Degree { degree, accidental }
    }

    /// The pitch one editing step away: a scale degree for a degree note (seven when
    /// `coarse`), a semitone for an absolute note (an octave when `coarse`).
    pub fn nudged(self, direction: i16, coarse: bool) -> Self {
        match self {
            Self::Degree { .. } => {
                self.shifted_degrees(direction.saturating_mul(if coarse { 7 } else { 1 }))
            }
            Self::Midi(midi) => {
                let span = if coarse { 12 } else { 1 };
                Self::Midi((i32::from(midi) + i32::from(direction) * span).clamp(0, 127) as u8)
            }
        }
    }

    /// The pitch a chromatic step away: the accidental of a degree note, held to one flat or
    /// sharp, or a semitone for an absolute note.
    pub fn inflected(self, delta: i8) -> Self {
        match self {
            Self::Degree { degree, accidental } => Self::Degree {
                degree,
                accidental: accidental.saturating_add(delta).clamp(-1, 1),
            },
            Self::Midi(_) => self.nudged(i16::from(delta), false),
        }
    }

    fn validate(self, what: &str) -> Result<()> {
        match self {
            Self::Degree { degree, accidental } => {
                ensure!(
                    (MIN_DEGREE..=MAX_DEGREE).contains(&degree),
                    "{what} scale degree must be between {MIN_DEGREE} and {MAX_DEGREE}"
                );
                ensure!(
                    (-6..=6).contains(&accidental),
                    "{what} accidental must be between −6 and 6 semitones"
                );
            }
            Self::Midi(midi) => ensure!(midi <= 127, "{what} MIDI note must be 0 to 127"),
        }
        Ok(())
    }
}

/// How a pitch is written in a project file, flat beside the note's other fields: a `degree`
/// with an optional `accidental`, or a `midi` note.
struct PitchFields {
    degree: Option<i16>,
    accidental: Option<i8>,
    midi: Option<u8>,
}

impl From<Pitch> for PitchFields {
    fn from(pitch: Pitch) -> Self {
        match pitch {
            Pitch::Degree { degree, accidental } => Self {
                degree: Some(degree),
                accidental: Some(accidental),
                midi: None,
            },
            Pitch::Midi(midi) => Self {
                degree: None,
                accidental: None,
                midi: Some(midi),
            },
        }
    }
}

impl TryFrom<PitchFields> for Pitch {
    type Error = String;
    fn try_from(fields: PitchFields) -> std::result::Result<Self, String> {
        match (fields.degree, fields.accidental, fields.midi) {
            (Some(degree), accidental, None) => Ok(Self::Degree {
                degree,
                accidental: accidental.unwrap_or(0),
            }),
            (None, None, Some(midi)) => Ok(Self::Midi(midi)),
            (None, _, None) => Err("a note needs a `degree` or a `midi` note".into()),
            _ => Err("a note has either a `degree` or a `midi` note, not both".into()),
        }
    }
}

/// Additional stacked chord voice on a polyphonic [`NoteEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ChordToneFile", into = "ChordToneFile")]
pub struct ChordTone {
    pub pitch: Pitch,
    pub velocity: f32,
    pub gate: f32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChordToneFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    degree: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    accidental: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    midi: Option<u8>,
    velocity: f32,
    gate: f32,
}

impl From<ChordTone> for ChordToneFile {
    fn from(tone: ChordTone) -> Self {
        let PitchFields {
            degree,
            accidental,
            midi,
        } = tone.pitch.into();
        Self {
            degree,
            accidental,
            midi,
            velocity: tone.velocity,
            gate: tone.gate,
        }
    }
}

impl TryFrom<ChordToneFile> for ChordTone {
    type Error = String;
    fn try_from(file: ChordToneFile) -> std::result::Result<Self, String> {
        Ok(Self {
            pitch: PitchFields {
                degree: file.degree,
                accidental: file.accidental,
                midi: file.midi,
            }
            .try_into()?,
            velocity: file.velocity,
            gate: file.gate,
        })
    }
}

fn offset_is_default(offset: &f32) -> bool {
    *offset == 0.0
}

fn default_velocity() -> f32 {
    DEFAULT_VELOCITY
}

fn default_gate() -> f32 {
    DEFAULT_GATE
}

fn default_probability() -> f32 {
    1.0
}

fn probability_is_default(probability: &f32) -> bool {
    *probability == 1.0
}

fn default_retrigger() -> u8 {
    1
}

fn retrigger_is_default(retrigger: &u8) -> bool {
    *retrigger == 1
}

/// One authored musical note event inside a `Notes` node, a `Variation` step change,
/// or a placement exception.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "NoteEventFile", into = "NoteEventFile")]
pub struct NoteEvent {
    pub step: u32,
    /// Sub-step position inside the 16th-note slot (`0.0 <= offset < 1.0`).
    pub offset: f32,
    pub pitch: Pitch,
    /// Normalized note velocity (`0.0..=1.0`, default `0.8`).
    pub velocity: f32,
    /// Gate duration in 16th-note steps (`MIN_GATE_STEPS..=MAX_GATE_STEPS`, default `0.75`).
    pub gate: f32,
    /// Pass condition (`turn:every`, default `StepCondition::ALWAYS`).
    pub condition: StepCondition,
    /// Deterministic trigger probability (`0.0..=1.0`, default `1.0`).
    pub probability: f32,
    /// Evenly spaced sub-span retriggers (`1..=8`, default `1`).
    pub retrigger: u8,
    pub chord: Vec<ChordTone>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteEventFile {
    step: u32,
    #[serde(default, skip_serializing_if = "offset_is_default")]
    offset: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    degree: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    accidental: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    midi: Option<u8>,
    #[serde(default = "default_velocity")]
    velocity: f32,
    #[serde(default = "default_gate")]
    gate: f32,
    #[serde(default, skip_serializing_if = "StepCondition::is_always")]
    condition: StepCondition,
    #[serde(
        default = "default_probability",
        skip_serializing_if = "probability_is_default"
    )]
    probability: f32,
    #[serde(
        default = "default_retrigger",
        skip_serializing_if = "retrigger_is_default"
    )]
    retrigger: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chord: Vec<ChordTone>,
}

impl From<NoteEvent> for NoteEventFile {
    fn from(event: NoteEvent) -> Self {
        let PitchFields {
            degree,
            accidental,
            midi,
        } = event.pitch.into();
        Self {
            step: event.step,
            offset: event.offset,
            degree,
            accidental,
            midi,
            velocity: event.velocity,
            gate: event.gate,
            condition: event.condition,
            probability: event.probability,
            retrigger: event.retrigger,
            chord: event.chord,
        }
    }
}

impl TryFrom<NoteEventFile> for NoteEvent {
    type Error = String;
    fn try_from(file: NoteEventFile) -> std::result::Result<Self, String> {
        Ok(Self {
            step: file.step,
            offset: file.offset,
            pitch: PitchFields {
                degree: file.degree,
                accidental: file.accidental,
                midi: file.midi,
            }
            .try_into()?,
            velocity: file.velocity,
            gate: file.gate,
            condition: file.condition,
            probability: file.probability,
            retrigger: file.retrigger,
            chord: file.chord,
        })
    }
}

impl Default for NoteEvent {
    fn default() -> Self {
        Self {
            step: 0,
            offset: 0.0,
            pitch: Pitch::degree(1),
            velocity: DEFAULT_VELOCITY,
            gate: DEFAULT_GATE,
            condition: StepCondition::ALWAYS,
            probability: 1.0,
            retrigger: 1,
            chord: Vec::new(),
        }
    }
}

impl NoteEvent {
    pub fn note(step: u32, pitch: Pitch) -> Self {
        Self {
            step,
            pitch,
            ..Self::default()
        }
    }

    pub fn degree(step: u32, degree: i16) -> Self {
        Self::note(step, Pitch::degree(degree))
    }

    pub fn midi(step: u32, midi: u8) -> Self {
        Self::note(step, Pitch::Midi(midi))
    }

    pub fn with_velocity(mut self, velocity: f32) -> Self {
        self.velocity = velocity;
        self
    }

    pub fn with_gate(mut self, gate: f32) -> Self {
        self.gate = gate;
        self
    }

    pub fn with_offset(mut self, offset: f32) -> Self {
        self.offset = offset;
        self
    }

    pub fn with_chord(mut self, chord: Vec<ChordTone>) -> Self {
        self.chord = chord;
        self
    }

    pub fn with_condition(mut self, condition: StepCondition) -> Self {
        self.condition = condition;
        self
    }

    pub fn with_probability(mut self, probability: f32) -> Self {
        self.probability = probability;
        self
    }

    pub fn with_retrigger(mut self, retrigger: u8) -> Self {
        self.retrigger = retrigger;
        self
    }

    pub fn validate(&self) -> Result<()> {
        validate_note_event(self)
    }
}

/// Explicit replacement for one step in a `Variation` node or `Placement.exceptions`.
/// An empty `events` vector represents an explicit rest on that step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepChange {
    pub step: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<NoteEvent>,
}

impl StepChange {
    pub fn rest(step: u32) -> Self {
        Self {
            step,
            events: Vec::new(),
        }
    }

    pub fn events(step: u32, events: Vec<NoteEvent>) -> Self {
        Self { step, events }
    }

    pub fn is_rest(&self) -> bool {
        self.events.is_empty()
    }
}

/// Bjorklund / Bresenham Euclidean rhythm predicate: true when `step` carries a pulse.
#[inline]
pub fn euclidean_hit(pulses: u16, steps: u16, rotation: i16, step: i64) -> bool {
    if steps == 0 || pulses == 0 {
        return false;
    }
    let k = pulses.min(steps) as i64;
    let n = steps as i64;
    let idx = (step - i64::from(rotation)).rem_euclid(n);
    ((idx * k) % n) < k
}

pub fn pitch_midi(root_midi: u8, scale: &[i8], degree: i16, accidental: i8, semitones: i32) -> u8 {
    if scale.is_empty() {
        return 60;
    }
    let degree_zero = i32::from(degree) - 1;
    let scale_length = scale.len() as i32;
    let octave = degree_zero.div_euclid(scale_length);
    let offset = i32::from(scale[degree_zero.rem_euclid(scale_length) as usize]);
    let pitch = i32::from(root_midi) + offset + i32::from(accidental) + octave * 12 + semitones;
    pitch.clamp(0, 127) as u8
}

pub fn midi_to_degree(
    root_midi: u8,
    scale: &[i8],
    target_midi: u8,
    transpose_semitones: i32,
) -> (i16, i8) {
    if scale.is_empty() {
        return (1, 0);
    }
    let rel = i32::from(target_midi) - i32::from(root_midi) - transpose_semitones;
    let octave = rel.div_euclid(12);
    let pc = rel.rem_euclid(12);
    let scale_len = scale.len() as i32;

    // Pick the nearest unclamped scale tone (checking adjacent octaves for sparse scales),
    // preferring exact matches (`acc == 0`), then smallest |acc|, then sharps over flats.
    let mut best_oct_delta = 0i32;
    let mut best_idx = 0usize;
    let mut best_acc = i32::MAX;
    for oct_delta in -1..=1 {
        for (idx, &s) in scale.iter().enumerate() {
            let acc = pc - (i32::from(s) + oct_delta * 12);
            let better =
                acc.abs() < best_acc.abs() || (acc.abs() == best_acc.abs() && acc > best_acc);
            if better {
                best_oct_delta = oct_delta;
                best_idx = idx;
                best_acc = acc;
            }
        }
    }
    let degree = ((octave + best_oct_delta) * scale_len + best_idx as i32 + 1)
        .clamp(i32::from(MIN_DEGREE), i32::from(MAX_DEGREE)) as i16;
    let accidental = best_acc.clamp(-6, 6) as i8;
    (degree, accidental)
}

pub fn note_name(midi: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
    ];
    format!(
        "{}{}",
        NAMES[usize::from(midi % 12)],
        i16::from(midi) / 12 - 1
    )
}

/// Authoritative musical scale definition shared by `scale_name`, `scale_label`,
/// `named_scale`, `cycle_scale`, `Action::SetKey`, and the Song Properties modal (`gP`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub aliases: &'static [&'static str],
    pub intervals: &'static [i8],
}

pub const NAMED_SCALES: &[ScaleSpec] = &[
    ScaleSpec {
        id: "major",
        label: "Major",
        aliases: &["major", "maj", "ionian"],
        intervals: &[0, 2, 4, 5, 7, 9, 11],
    },
    ScaleSpec {
        id: "minor",
        label: "Minor",
        aliases: &["minor", "min", "aeolian", "natural_minor"],
        intervals: &[0, 2, 3, 5, 7, 8, 10],
    },
    ScaleSpec {
        id: "dorian",
        label: "Dorian",
        aliases: &["dorian", "dor"],
        intervals: &[0, 2, 3, 5, 7, 9, 10],
    },
    ScaleSpec {
        id: "phrygian",
        label: "Phrygian",
        aliases: &["phrygian", "phr"],
        intervals: &[0, 1, 3, 5, 7, 8, 10],
    },
    ScaleSpec {
        id: "lydian",
        label: "Lydian",
        aliases: &["lydian", "lyd"],
        intervals: &[0, 2, 4, 6, 7, 9, 11],
    },
    ScaleSpec {
        id: "mixolydian",
        label: "Mixolydian",
        aliases: &["mixolydian", "mix"],
        intervals: &[0, 2, 4, 5, 7, 9, 10],
    },
    ScaleSpec {
        id: "harmonic_minor",
        label: "Harmonic Minor",
        aliases: &["harmonic_minor", "harm", "harmonic"],
        intervals: &[0, 2, 3, 5, 7, 8, 11],
    },
    ScaleSpec {
        id: "melodic_minor",
        label: "Melodic Minor",
        aliases: &["melodic_minor", "melodic", "mel"],
        intervals: &[0, 2, 3, 5, 7, 9, 11],
    },
    ScaleSpec {
        id: "major_pentatonic",
        label: "Pentatonic Major",
        aliases: &["major_pentatonic", "pentatonic_major", "majpent"],
        intervals: &[0, 2, 4, 7, 9],
    },
    ScaleSpec {
        id: "pentatonic",
        label: "Pentatonic Minor",
        aliases: &["pentatonic", "minor_pentatonic", "pentatonic_minor", "pent"],
        intervals: &[0, 3, 5, 7, 10],
    },
    ScaleSpec {
        id: "blues",
        label: "Blues",
        aliases: &["blues"],
        intervals: &[0, 3, 5, 6, 7, 10],
    },
    ScaleSpec {
        id: "whole_tone",
        label: "Whole Tone",
        aliases: &["whole_tone", "wholetone", "whole"],
        intervals: &[0, 2, 4, 6, 8, 10],
    },
    ScaleSpec {
        id: "chromatic",
        label: "Chromatic",
        aliases: &["chromatic", "chrom"],
        intervals: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
];

pub fn scale_spec(scale: &[i8]) -> Option<&'static ScaleSpec> {
    NAMED_SCALES.iter().find(|s| s.intervals == scale)
}

pub fn scale_name(scale: &[i8]) -> &'static str {
    scale_spec(scale).map_or("custom", |s| s.id)
}

pub fn scale_label(scale: &[i8]) -> &'static str {
    scale_spec(scale).map_or("Custom", |s| s.label)
}

pub fn named_scale(name: &str) -> Option<Vec<i8>> {
    let norm = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    NAMED_SCALES
        .iter()
        .find(|spec| spec.aliases.contains(&norm.as_str()))
        .map(|spec| spec.intervals.to_vec())
}

pub fn cycle_scale(scale: &[i8], direction: i8) -> &'static ScaleSpec {
    let len = NAMED_SCALES.len() as isize;
    let cur = NAMED_SCALES
        .iter()
        .position(|s| s.intervals == scale)
        .map(|i| i as isize);
    let next = match cur {
        Some(idx) => {
            let step = if direction >= 0 { 1 } else { -1 };
            (idx + step).rem_euclid(len) as usize
        }
        None => {
            if direction >= 0 {
                0
            } else {
                NAMED_SCALES.len() - 1
            }
        }
    };
    &NAMED_SCALES[next]
}

/// Default unit assumed when a musical duration string contains only a bare integer (e.g. `"4"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultUnit {
    Bars,
    Steps,
}

/// Parse a musical duration such as `"4"`, `"16s"`, `"16 steps"`, `"2b"`, `"2 bars"`,
/// or `"3 beats"` into 16th-note steps using `steps_per_bar` (using 4 steps per beat
/// when `beats` is specified; use [`parse_duration_in_meter`] for compound meters).
pub fn parse_duration_in(text: &str, steps_per_bar: u32, default_unit: DefaultUnit) -> Result<u64> {
    parse_duration_with_units(text, u64::from(steps_per_bar.max(1)), 4, default_unit)
}

/// Parse a musical duration against an explicit [`TimeSignature`] (supporting compound
/// beat lengths such as 6/8 alongside `steps` and `bars`).
pub fn parse_duration_in_meter(
    text: &str,
    meter: TimeSignature,
    default_unit: DefaultUnit,
) -> Result<u64> {
    parse_duration_with_units(
        text,
        meter.steps_per_bar() as u64,
        meter.steps_per_beat() as u64,
        default_unit,
    )
}

fn parse_duration_with_units(
    text: &str,
    steps_per_bar: u64,
    steps_per_beat: u64,
    default_unit: DefaultUnit,
) -> Result<u64> {
    let trimmed = text.trim().to_ascii_lowercase();
    ensure!(
        !trimmed.is_empty(),
        "Duration cannot be empty; use N steps, beats, or bars"
    );
    let (number, unit) = match trimmed.split_once(char::is_whitespace) {
        Some((n, u)) => (n, u.trim()),
        None => match trimmed.find(|c: char| !c.is_ascii_digit()) {
            Some(at) if at > 0 => (&trimmed[..at], &trimmed[at..]),
            _ => (trimmed.as_str(), ""),
        },
    };
    let count: u64 = number
        .parse()
        .with_context(|| format!("{text} is not a duration; use N steps, beats, or bars"))?;
    let per = match unit {
        "" => match default_unit {
            DefaultUnit::Bars => steps_per_bar,
            DefaultUnit::Steps => 1,
        },
        "s" | "step" | "steps" => 1,
        "beat" | "beats" => steps_per_beat,
        "b" | "bar" | "bars" => steps_per_bar,
        other => bail!("Unknown duration unit '{other}'; use steps, beats, or bars"),
    };
    count.checked_mul(per).context("Duration overflow")
}

pub fn parse_root_midi(input: &str) -> Option<u8> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.chars().peekable();
    let letter = chars.next()?.to_ascii_uppercase();
    let base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let accidental: i32 = match chars.peek().copied() {
        Some('#' | '♯') => {
            chars.next();
            1
        }
        Some('b' | '♭') => {
            chars.next();
            -1
        }
        _ => 0,
    };
    let rest: String = chars.collect();
    let octave: i32 = if rest.is_empty() {
        4
    } else {
        rest.parse().ok()?
    };
    let midi = (octave + 1) * 12 + base + accidental;
    (0..=127).contains(&midi).then_some(midi as u8)
}

pub fn validate_note_event(event: &NoteEvent) -> Result<()> {
    ensure!(
        event.offset.is_finite() && (0.0..1.0).contains(&event.offset),
        "Note sub-step offset must be finite and within [0.0, 1.0)"
    );
    event.pitch.validate("Note")?;
    ensure!(
        event.velocity.is_finite() && (0.0..=1.0).contains(&event.velocity),
        "Velocity must be between 0 and 1"
    );
    ensure!(
        event.gate.is_finite() && (MIN_GATE_STEPS..=MAX_GATE_STEPS).contains(&event.gate),
        "Gate length must be between {MIN_GATE_STEPS} and {MAX_GATE_STEPS} steps"
    );
    ensure!(
        (1..=16).contains(&event.condition.every)
            && (1..=event.condition.every).contains(&event.condition.turn),
        "Step condition {}:{} must satisfy 1 <= turn <= every <= 16",
        event.condition.turn,
        event.condition.every
    );
    ensure!(
        event.probability.is_finite() && (0.0..=1.0).contains(&event.probability),
        "Note probability must be between 0 and 1"
    );
    ensure!(
        (1..=MAX_RETRIGGER).contains(&event.retrigger),
        "Note retrigger must be between 1 and {MAX_RETRIGGER}"
    );
    ensure!(
        event.chord.len() <= MAX_CHORD_TONES,
        "A note event can stack at most {MAX_CHORD_TONES} extra chord voices"
    );
    for tone in &event.chord {
        tone.pitch.validate("Chord tone")?;
        ensure!(
            tone.velocity.is_finite() && (0.0..=1.0).contains(&tone.velocity),
            "Chord tone velocity must be between 0 and 1"
        );
        ensure!(
            tone.gate.is_finite() && (MIN_GATE_STEPS..=MAX_GATE_STEPS).contains(&tone.gate),
            "Chord tone gate must be between {MIN_GATE_STEPS} and {MAX_GATE_STEPS} steps"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_scales_spot_covers_all_thirteen_scales_and_cycles_cleanly() {
        assert_eq!(NAMED_SCALES.len(), 13);
        for spec in NAMED_SCALES {
            assert_eq!(spec.intervals[0], 0);
            assert!(spec.intervals.windows(2).all(|w| w[0] < w[1]));
            assert_eq!(scale_name(spec.intervals), spec.id);
            assert_eq!(scale_label(spec.intervals), spec.label);
            assert_eq!(named_scale(spec.id).as_deref(), Some(spec.intervals));
            assert_eq!(named_scale(spec.label).as_deref(), Some(spec.intervals));
            for alias in spec.aliases {
                assert_eq!(named_scale(alias).as_deref(), Some(spec.intervals));
            }
        }
        let first = NAMED_SCALES[0].intervals;
        let last = NAMED_SCALES.last().unwrap().intervals;
        assert_eq!(cycle_scale(first, -1).intervals, last);
        assert_eq!(cycle_scale(last, 1).intervals, first);
        assert_eq!(cycle_scale(&[0, 1, 5], 1).intervals, first);
    }

    #[test]
    fn note_event_serialization_skips_defaults_and_roundtrips() {
        let plain = NoteEvent::degree(4, 3);
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("offset"));
        assert!(!json.contains("condition"));
        assert!(!json.contains("probability"));
        assert!(!json.contains("retrigger"));
        assert!(!json.contains("chord"));
        assert_eq!(serde_json::from_str::<NoteEvent>(&json).unwrap(), plain);

        let minimal_midi = r#"{"step":2,"midi":36}"#;
        let parsed: NoteEvent = serde_json::from_str(minimal_midi).unwrap();
        assert_eq!(parsed, NoteEvent::midi(2, 36));
        assert!(parsed.validate().is_ok());

        let rich = NoteEvent::note(
            7,
            Pitch::Degree {
                degree: 5,
                accidental: -1,
            },
        )
        .with_offset(0.5)
        .with_velocity(0.95)
        .with_gate(2.0)
        .with_condition(StepCondition { turn: 2, every: 4 })
        .with_probability(0.6)
        .with_retrigger(3)
        .with_chord(vec![ChordTone {
            pitch: Pitch::degree(7),
            velocity: 0.7,
            gate: 1.5,
        }]);
        let rich_json = serde_json::to_string(&rich).unwrap();
        assert_eq!(serde_json::from_str::<NoteEvent>(&rich_json).unwrap(), rich);
        assert!(rich.validate().is_ok());

        // Rejects unknown fields and conflicting pitch specs.
        assert!(
            serde_json::from_str::<NoteEvent>(r#"{"step":0,"degree":1,"extra":true}"#).is_err()
        );
        assert!(serde_json::from_str::<NoteEvent>(r#"{"step":0,"degree":1,"midi":60}"#).is_err());
        assert!(serde_json::from_str::<NoteEvent>(r#"{"step":0}"#).is_err());
    }

    #[test]
    fn note_event_validation_checks_bounds_and_step_change_roundtrips() {
        assert!(NoteEvent::degree(0, 1)
            .with_offset(-0.01)
            .validate()
            .is_err());
        assert!(NoteEvent::degree(0, 1).with_offset(1.0).validate().is_err());
        assert!(NoteEvent::degree(0, 1)
            .with_offset(f32::NAN)
            .validate()
            .is_err());
        assert!(NoteEvent::degree(0, 1)
            .with_probability(1.2)
            .validate()
            .is_err());
        assert!(NoteEvent::degree(0, 1)
            .with_retrigger(0)
            .validate()
            .is_err());
        assert!(NoteEvent::degree(0, 1)
            .with_retrigger(9)
            .validate()
            .is_err());
        assert!(NoteEvent::degree(0, 1).with_gate(0.01).validate().is_err());
        assert!(NoteEvent::midi(0, 128).validate().is_err());

        let rest = StepChange::rest(3);
        assert!(rest.is_rest());
        let rest_json = serde_json::to_string(&rest).unwrap();
        assert_eq!(rest_json, r#"{"step":3}"#);
        assert_eq!(
            serde_json::from_str::<StepChange>(&rest_json).unwrap(),
            rest
        );

        let change = StepChange::events(
            5,
            vec![
                NoteEvent::degree(5, 1),
                NoteEvent::degree(5, 3).with_offset(0.5),
            ],
        );
        assert!(!change.is_rest());
        let change_json = serde_json::to_string(&change).unwrap();
        assert_eq!(
            serde_json::from_str::<StepChange>(&change_json).unwrap(),
            change
        );
    }

    #[test]
    fn euclidean_hit_produces_classic_tresillo() {
        let hits: Vec<bool> = (0..8).map(|t| euclidean_hit(3, 8, 0, t)).collect();
        assert_eq!(hits, [true, false, false, true, false, false, true, false]);
        assert!(!euclidean_hit(0, 8, 0, 0));
        assert!(!euclidean_hit(3, 0, 0, 0));
    }

    #[test]
    fn pitch_inflected_saturates_and_parse_duration_in_respects_default_unit_and_overflow() {
        assert_eq!(
            Pitch::degree(1).inflected(i8::MAX).inflected(10),
            Pitch::Degree {
                degree: 1,
                accidental: 1
            }
        );
        assert_eq!(
            Pitch::degree(1).inflected(i8::MIN).inflected(-10),
            Pitch::Degree {
                degree: 1,
                accidental: -1
            }
        );

        assert_eq!(parse_duration_in("4", 16, DefaultUnit::Bars).unwrap(), 64);
        assert_eq!(parse_duration_in("4", 16, DefaultUnit::Steps).unwrap(), 4);
        assert_eq!(parse_duration_in("2b", 12, DefaultUnit::Steps).unwrap(), 24);
        assert_eq!(parse_duration_in("8s", 16, DefaultUnit::Bars).unwrap(), 8);
        assert_eq!(parse_duration_in("0", 16, DefaultUnit::Bars).unwrap(), 0);
        assert!(parse_duration_in("", 16, DefaultUnit::Bars).is_err());
        assert!(parse_duration_in("4widgets", 16, DefaultUnit::Bars).is_err());
        assert!(parse_duration_in("18446744073709551615b", 16, DefaultUnit::Bars).is_err());
    }
}
