//! Core musical primitives shared across material definitions, evaluation, and playback.
//!
//! Pure types only: notes, chord tones, step conditions, scales, pitch helpers, and end rules.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// Exact rational quarter-note pulse resolution (`960 PPQ`: divisible by 2, 3, 4, 5, 6, 8, 10, 12, 16, 24, 32).
pub const TICKS_PER_BEAT: u32 = 960;
/// Exact rational ticks per 16th-note step (`TICKS_PER_BEAT / 4 = 240`).
pub const TICKS_PER_STEP: u32 = TICKS_PER_BEAT / 4;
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

/// Format an exact `960 PPQ` tick duration as a concise musical note-value badge
/// (e.g. `"1/4"`, `"3/16"`, `"1/12T"`, `"1/20Q"`, or `"{ticks}t"`).
pub fn format_tick_duration(ticks: u32) -> String {
    const WHOLE: u32 = TICKS_PER_BEAT * 4;
    const DOTTED_HALF: u32 = TICKS_PER_BEAT * 3;
    const HALF: u32 = TICKS_PER_BEAT * 2;
    const DOTTED_QUARTER: u32 = (TICKS_PER_BEAT * 3) / 2;
    const QUARTER: u32 = TICKS_PER_BEAT;
    const DOTTED_EIGHTH: u32 = TICKS_PER_STEP * 3;
    const QUARTER_TRIPLET: u32 = (TICKS_PER_BEAT * 2) / 3;
    const EIGHTH: u32 = TICKS_PER_STEP * 2;
    const DOTTED_SIXTEENTH: u32 = (TICKS_PER_STEP * 3) / 2;
    const EIGHTH_TRIPLET: u32 = TICKS_PER_BEAT / 3;
    const SIXTEENTH: u32 = TICKS_PER_STEP;
    const QUINTUPLET_20: u32 = TICKS_PER_BEAT / 5;
    const SIXTEENTH_TRIPLET: u32 = TICKS_PER_BEAT / 6;
    const THIRTY_SECOND: u32 = TICKS_PER_STEP / 2;
    const QUINTUPLET_40: u32 = TICKS_PER_BEAT / 10;

    match ticks {
        WHOLE => "1/1".to_string(),
        DOTTED_HALF => "3/4".to_string(),
        HALF => "1/2".to_string(),
        DOTTED_QUARTER => "3/8".to_string(),
        QUARTER => "1/4".to_string(),
        DOTTED_EIGHTH => "3/16".to_string(),
        QUARTER_TRIPLET => "1/6T".to_string(),
        EIGHTH => "1/8".to_string(),
        DOTTED_SIXTEENTH => "3/32".to_string(),
        EIGHTH_TRIPLET => "1/12T".to_string(),
        SIXTEENTH => "1/16".to_string(),
        QUINTUPLET_20 => "1/20Q".to_string(),
        SIXTEENTH_TRIPLET => "1/24T".to_string(),
        THIRTY_SECOND => "1/32".to_string(),
        QUINTUPLET_40 => "1/40Q".to_string(),
        other => format!("{other}t"),
    }
}

/// Musical meter in 16th-note step units (`denominator ∈ {2, 4, 8, 16}`,
/// `1 <= numerator <= 32`, `steps_per_bar <= MAX_STEPS_PER_BAR`).
///
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TimeSignatureWire {
    numerator: u8,
    denominator: u8,
}

impl TryFrom<TimeSignatureWire> for TimeSignature {
    type Error = anyhow::Error;

    fn try_from(raw: TimeSignatureWire) -> Result<Self> {
        Self::new(raw.numerator, raw.denominator)
    }
}

impl From<TimeSignature> for TimeSignatureWire {
    #[inline]
    fn from(ts: TimeSignature) -> Self {
        Self {
            numerator: ts.numerator,
            denominator: ts.denominator,
        }
    }
}

/// Compound `/8` meters (`6/8`, `9/8`, `12/8`, ...) group beats by dotted quarter
/// (`6` sixteenth steps per beat); simple meters and odd `/8` meters (`3/8`, `5/8`, `7/8`)
/// group beats by `16 / denominator` steps per beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "TimeSignatureWire", into = "TimeSignatureWire")]
pub struct TimeSignature {
    numerator: u8,
    denominator: u8,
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
        ensure!(
            matches!(denominator, 2 | 4 | 8 | 16),
            "Time signature denominator must be 2, 4, 8, or 16, got {denominator}"
        );
        ensure!(
            (1..=32).contains(&numerator),
            "Time signature numerator must be 1..=32, got {numerator}"
        );
        let ts = Self {
            numerator,
            denominator,
        };
        let spb = ts.steps_per_bar();
        ensure!(
            (1..=MAX_STEPS_PER_BAR).contains(&spb),
            "Time signature {numerator}/{denominator} has {spb} steps/bar (max {MAX_STEPS_PER_BAR})"
        );
        Ok(ts)
    }

    #[inline]
    pub const fn numerator(self) -> u8 {
        self.numerator
    }

    #[inline]
    pub const fn denominator(self) -> u8 {
        self.denominator
    }

    pub fn validate(self) -> Result<()> {
        Self::new(self.numerator, self.denominator).map(|_| ())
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
        (self.numerator as usize) * unit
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

crate::define_choice_enum! {
    /// What song playback does at the end of the arrangement.
    ///
    /// Note on `EndRule::Stop`: when song transport reaches the end of the arrangement,
    /// transport halts (`playing = false`) and active sequencer/one-shot voices enter a
    /// click-free fast release rather than ringing unboundedly past the stopped transport.
    #[derive(Default)]
    pub enum EndRule [array] {
        /// Return to the start.
        #[default]
        Loop => ("loop", "loop"),
        /// Stop and return to the start.
        Stop => ("stop", "stop"),
        /// Keep the clock running past the end; nothing authored plays there.
        Continue => ("continue", "continue"),
    }
}

impl EndRule {
    pub fn is_loop(&self) -> bool {
        *self == EndRule::Loop
    }

    /// The next rule, for a key that cycles them.
    pub fn next(self) -> Self {
        self.cycle(1)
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
                accidental: (accidental != 0).then_some(accidental),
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

/// Authoritative diatonic scale-stepping SPOT: steps `midi` by `degree_delta` scale degrees
/// in `(root_midi, scale)` and clamps cleanly to `0..=127`.
///
/// When `midi` already lies in the scale, advances by exact `degree_delta` scale degrees.
/// When `midi` is chromatic (between two adjacent scale tones), `+1` resolves to the
/// immediately higher scale tone and `-1` resolves to the immediately lower scale tone.
pub fn step_midi_in_scale(midi: u8, degree_delta: i16, root_midi: u8, scale: &[i8]) -> u8 {
    let clamped_midi = midi.min(127);
    if degree_delta == 0 {
        return clamped_midi;
    }
    if scale.is_empty() {
        return (i32::from(clamped_midi) + i32::from(degree_delta)).clamp(0, 127) as u8;
    }

    let root_pc = i32::from(root_midi % 12);
    let m = i32::from(clamped_midi);
    let rel = m - root_pc;
    let oct = rel.div_euclid(12);
    let pc = rel.rem_euclid(12);
    let len = scale.len() as i32;

    let target_idx = if let Some(exact_deg) = scale.iter().position(|&iv| i32::from(iv) == pc) {
        oct * len + exact_deg as i32 + i32::from(degree_delta)
    } else {
        let hi_idx = match scale.iter().position(|&iv| i32::from(iv) > pc) {
            Some(hi_deg) => oct * len + hi_deg as i32,
            None => (oct + 1) * len,
        };
        let lo_idx = hi_idx - 1;
        if degree_delta > 0 {
            lo_idx + i32::from(degree_delta)
        } else {
            hi_idx + i32::from(degree_delta)
        }
    };

    let out_oct = target_idx.div_euclid(len);
    let out_deg = target_idx.rem_euclid(len) as usize;
    let out_midi = out_oct * 12 + root_pc + i32::from(scale[out_deg]);
    out_midi.clamp(0, 127) as u8
}

/// Key-neutral chromatic pitch-class display name (`0 = "C"` .. `11 = "B"`).
#[inline]
pub const fn pitch_class_name(pc: u8) -> &'static str {
    const NEUTRAL_NAMES: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
    ];
    NEUTRAL_NAMES[(pc % 12) as usize]
}

/// Key-aware enharmonic pitch-class display name (consistent flats `D♭`/`E♭`/`G♭`/`A♭`/`B♭` when
/// `prefers_flats` is true; consistent sharps `C♯`/`D♯`/`F♯`/`G♯`/`A♯` when `prefers_flats` is false).
#[inline]
pub const fn pitch_class_name_in_key(pc: u8, prefers_flats: bool) -> &'static str {
    const SHARP_NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    const FLAT_NAMES: [&str; 12] = [
        "C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B",
    ];
    if prefers_flats {
        FLAT_NAMES[(pc % 12) as usize]
    } else {
        SHARP_NAMES[(pc % 12) as usize]
    }
}

/// True when `(root_midi, scale)` belongs to a flat key signature on the circle of fifths
/// (e.g., `F Major`, `B♭ Major`, `E♭ Major`, `A♭ Major`, `D♭ Major`, `D Minor`, `G Minor`,
/// `C Minor`, `F Minor`, `B♭ Minor`, `E♭ Minor`, `C Phrygian`, `C Dorian`, etc.), so accidentals
/// spell enharmonically with flats (`D♭`, `G♭`) instead of sharps (`C♯`, `F♯`).
pub fn key_prefers_flats(root_midi: u8, scale: &[i8]) -> bool {
    const MAJOR_FIFTHS: [i8; 12] = [0, -5, 2, -3, 4, -1, 6, 1, -4, 3, -2, 5];
    let root_pc = root_midi % 12;
    if matches!(root_pc, 3 | 8 | 10) {
        return true;
    }
    let mut iv_mask = 0_u16;
    for &iv in scale {
        iv_mask |= 1_u16 << (i16::from(iv).rem_euclid(12) as u8);
    }
    let has = |semi: u8| (iv_mask & (1_u16 << semi)) != 0;
    let parent_offset: u8 = if has(3) && !has(4) {
        if has(1) && has(6) && !has(7) {
            1 // Locrian -> relative Major +1 semitone
        } else if has(1) {
            8 // Phrygian -> relative Major +8 semitones
        } else if has(9) && !has(8) {
            10 // Dorian -> relative Major +10 semitones
        } else {
            3 // Aeolian / Harmonic / Melodic / Minor Pentatonic / Blues -> +3 semitones
        }
    } else if has(1) && has(4) {
        8 // Phrygian Dominant -> flat signature family
    } else if has(6) && !has(5) {
        7 // Lydian -> relative Major +7 semitones
    } else if has(10) && !has(11) {
        5 // Mixolydian -> relative Major +5 semitones
    } else {
        0 // Ionian / Major Pentatonic / Chromatic
    };
    let parent_pc = (root_pc + parent_offset) % 12;
    MAJOR_FIFTHS[parent_pc as usize] < 0
}

/// Authoritative static display names for all 128 MIDI note numbers (`0..=127`, `C-1..=G9`).
pub const MIDI_NOTE_NAMES: [&str; 128] = [
    "C-1", "C♯-1", "D-1", "E♭-1", "E-1", "F-1", "F♯-1", "G-1", "A♭-1", "A-1", "B♭-1", "B-1", "C0",
    "C♯0", "D0", "E♭0", "E0", "F0", "F♯0", "G0", "A♭0", "A0", "B♭0", "B0", "C1", "C♯1", "D1",
    "E♭1", "E1", "F1", "F♯1", "G1", "A♭1", "A1", "B♭1", "B1", "C2", "C♯2", "D2", "E♭2", "E2", "F2",
    "F♯2", "G2", "A♭2", "A2", "B♭2", "B2", "C3", "C♯3", "D3", "E♭3", "E3", "F3", "F♯3", "G3",
    "A♭3", "A3", "B♭3", "B3", "C4", "C♯4", "D4", "E♭4", "E4", "F4", "F♯4", "G4", "A♭4", "A4",
    "B♭4", "B4", "C5", "C♯5", "D5", "E♭5", "E5", "F5", "F♯5", "G5", "A♭5", "A5", "B♭5", "B5", "C6",
    "C♯6", "D6", "E♭6", "E6", "F6", "F♯6", "G6", "A♭6", "A6", "B♭6", "B6", "C7", "C♯7", "D7",
    "E♭7", "E7", "F7", "F♯7", "G7", "A♭7", "A7", "B♭7", "B7", "C8", "C♯8", "D8", "E♭8", "E8", "F8",
    "F♯8", "G8", "A♭8", "A8", "B♭8", "B8", "C9", "C♯9", "D9", "E♭9", "E9", "F9", "F♯9", "G9",
];

/// Authoritative sharp-key static display names for all 128 MIDI note numbers (`0..=127`, `C♯`/`D♯`/`F♯`/`G♯`/`A♯`).
pub const MIDI_NOTE_NAMES_SHARP: [&str; 128] = [
    "C-1", "C♯-1", "D-1", "D♯-1", "E-1", "F-1", "F♯-1", "G-1", "G♯-1", "A-1", "A♯-1", "B-1", "C0",
    "C♯0", "D0", "D♯0", "E0", "F0", "F♯0", "G0", "G♯0", "A0", "A♯0", "B0", "C1", "C♯1", "D1",
    "D♯1", "E1", "F1", "F♯1", "G1", "G♯1", "A1", "A♯1", "B1", "C2", "C♯2", "D2", "D♯2", "E2", "F2",
    "F♯2", "G2", "G♯2", "A2", "A♯2", "B2", "C3", "C♯3", "D3", "D♯3", "E3", "F3", "F♯3", "G3",
    "G♯3", "A3", "A♯3", "B3", "C4", "C♯4", "D4", "D♯4", "E4", "F4", "F♯4", "G4", "G♯4", "A4",
    "A♯4", "B4", "C5", "C♯5", "D5", "D♯5", "E5", "F5", "F♯5", "G5", "G♯5", "A5", "A♯5", "B5", "C6",
    "C♯6", "D6", "D♯6", "E6", "F6", "F♯6", "G6", "G♯6", "A6", "A♯6", "B6", "C7", "C♯7", "D7",
    "D♯7", "E7", "F7", "F♯7", "G7", "G♯7", "A7", "A♯7", "B7", "C8", "C♯8", "D8", "D♯8", "E8", "F8",
    "F♯8", "G8", "G♯8", "A8", "A♯8", "B8", "C9", "C♯9", "D9", "D♯9", "E9", "F9", "F♯9", "G9",
];

/// Authoritative flat-key static display names for all 128 MIDI note numbers (`0..=127`, `D♭`/`E♭`/`G♭`/`A♭`/`B♭`).
pub const MIDI_NOTE_NAMES_FLAT: [&str; 128] = [
    "C-1", "D♭-1", "D-1", "E♭-1", "E-1", "F-1", "G♭-1", "G-1", "A♭-1", "A-1", "B♭-1", "B-1", "C0",
    "D♭0", "D0", "E♭0", "E0", "F0", "G♭0", "G0", "A♭0", "A0", "B♭0", "B0", "C1", "D♭1", "D1",
    "E♭1", "E1", "F1", "G♭1", "G1", "A♭1", "A1", "B♭1", "B1", "C2", "D♭2", "D2", "E♭2", "E2", "F2",
    "G♭2", "G2", "A♭2", "A2", "B♭2", "B2", "C3", "D♭3", "D3", "E♭3", "E3", "F3", "G♭3", "G3",
    "A♭3", "A3", "B♭3", "B3", "C4", "D♭4", "D4", "E♭4", "E4", "F4", "G♭4", "G4", "A♭4", "A4",
    "B♭4", "B4", "C5", "D♭5", "D5", "E♭5", "E5", "F5", "G♭5", "G5", "A♭5", "A5", "B♭5", "B5", "C6",
    "D♭6", "D6", "E♭6", "E6", "F6", "G♭6", "G6", "A♭6", "A6", "B♭6", "B6", "C7", "D♭7", "D7",
    "E♭7", "E7", "F7", "G♭7", "G7", "A♭7", "A7", "B♭7", "B7", "C8", "D♭8", "D8", "E♭8", "E8", "F8",
    "G♭8", "G8", "A♭8", "A8", "B♭8", "B8", "C9", "D♭9", "D9", "E♭9", "E9", "F9", "G♭9", "G9",
];

#[inline]
pub const fn midi_note_str(midi: u8) -> &'static str {
    MIDI_NOTE_NAMES[(midi & 0x7F) as usize]
}

#[inline]
pub const fn midi_note_str_in_key(midi: u8, prefers_flats: bool) -> &'static str {
    let idx = (midi & 0x7F) as usize;
    if prefers_flats {
        MIDI_NOTE_NAMES_FLAT[idx]
    } else {
        MIDI_NOTE_NAMES_SHARP[idx]
    }
}

pub fn note_name(midi: u8) -> String {
    let idx = usize::from(midi);
    if idx < 128 {
        return midi_note_str(midi).to_owned();
    }
    format!(
        "{}{}",
        pitch_class_name(midi % 12),
        i16::from(midi) / 12 - 1
    )
}

pub fn note_name_in_key(midi: u8, prefers_flats: bool) -> String {
    let idx = usize::from(midi);
    if idx < 128 {
        return midi_note_str_in_key(midi, prefers_flats).to_owned();
    }
    format!(
        "{}{}",
        pitch_class_name_in_key(midi % 12, prefers_flats),
        i16::from(midi) / 12 - 1
    )
}

/// Consonant triad quality for Neo-Riemannian Tonnetz transformations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// Authoritative musical scale definition shared by `scale_name`, `scale_label`,
/// `named_scale`, `cycle_scale`, `Action::SetKey`, and the Song Properties modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    pub aliases: &'static [&'static str],
    pub intervals: &'static [i8],
}

pub const NAMED_SCALES: &[ScaleSpec] = &[
    ScaleSpec {
        id: "major",
        label: "Major",
        short_label: "Maj",
        aliases: &["major", "maj", "ionian"],
        intervals: &[0, 2, 4, 5, 7, 9, 11],
    },
    ScaleSpec {
        id: "minor",
        label: "Minor",
        short_label: "Min",
        aliases: &["minor", "min", "aeolian", "natural_minor"],
        intervals: &[0, 2, 3, 5, 7, 8, 10],
    },
    ScaleSpec {
        id: "dorian",
        label: "Dorian",
        short_label: "Dor",
        aliases: &["dorian", "dor"],
        intervals: &[0, 2, 3, 5, 7, 9, 10],
    },
    ScaleSpec {
        id: "phrygian",
        label: "Phrygian",
        short_label: "Phr",
        aliases: &["phrygian", "phr"],
        intervals: &[0, 1, 3, 5, 7, 8, 10],
    },
    ScaleSpec {
        id: "lydian",
        label: "Lydian",
        short_label: "Lyd",
        aliases: &["lydian", "lyd"],
        intervals: &[0, 2, 4, 6, 7, 9, 11],
    },
    ScaleSpec {
        id: "mixolydian",
        label: "Mixolydian",
        short_label: "Mix",
        aliases: &["mixolydian", "mix"],
        intervals: &[0, 2, 4, 5, 7, 9, 10],
    },
    ScaleSpec {
        id: "harmonic_minor",
        label: "Harmonic Minor",
        short_label: "HMn",
        aliases: &["harmonic_minor", "harm", "harmonic"],
        intervals: &[0, 2, 3, 5, 7, 8, 11],
    },
    ScaleSpec {
        id: "melodic_minor",
        label: "Melodic Minor",
        short_label: "MMn",
        aliases: &["melodic_minor", "melodic", "mel"],
        intervals: &[0, 2, 3, 5, 7, 9, 11],
    },
    ScaleSpec {
        id: "major_pentatonic",
        label: "Pentatonic Major",
        short_label: "PMj",
        aliases: &["major_pentatonic", "pentatonic_major", "majpent"],
        intervals: &[0, 2, 4, 7, 9],
    },
    ScaleSpec {
        id: "pentatonic",
        label: "Pentatonic Minor",
        short_label: "PMn",
        aliases: &["pentatonic", "minor_pentatonic", "pentatonic_minor", "pent"],
        intervals: &[0, 3, 5, 7, 10],
    },
    ScaleSpec {
        id: "blues",
        label: "Blues",
        short_label: "Blu",
        aliases: &["blues"],
        intervals: &[0, 3, 5, 6, 7, 10],
    },
    ScaleSpec {
        id: "whole_tone",
        label: "Whole Tone",
        short_label: "WT",
        aliases: &["whole_tone", "wholetone", "whole"],
        intervals: &[0, 2, 4, 6, 8, 10],
    },
    ScaleSpec {
        id: "chromatic",
        label: "Chromatic",
        short_label: "Chr",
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

pub fn scale_short_label(scale: &[i8]) -> &'static str {
    scale_spec(scale).map_or("Cst", |s| s.short_label)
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

/// Parse a scientific pitch token (`C4`, `F#3`, `Db5`, `C-1`, or bare `C` when `!require_octave`)
/// into a MIDI note number (`0..=127`).
///
/// When `require_octave` is `true`, only explicit scientific octaves (`-1` or single-digit `0..=9`)
/// are accepted so filenames/words like `Cello`, `Brass`, or `A440` never produce false matches.
pub fn parse_scientific_pitch(input: &str, require_octave: bool) -> Option<u8> {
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
        if require_octave {
            return None;
        }
        4
    } else if require_octave {
        if rest == "-1" {
            -1
        } else if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            i32::from(rest.as_bytes()[0] - b'0')
        } else {
            return None;
        }
    } else {
        rest.parse().ok()?
    };
    let midi = (octave + 1) * 12 + base + accidental;
    (0..=127).contains(&midi).then_some(midi as u8)
}

pub fn parse_root_midi(input: &str) -> Option<u8> {
    parse_scientific_pitch(input, false)
}

pub fn validate_note_event(event: &NoteEvent) -> Result<()> {
    ensure!(
        event.offset.is_finite() && (0.0..1.0).contains(&event.offset),
        "Note sub-step offset must be finite and within [0.0, 1.0)"
    );
    event.pitch.validate("Note")?;
    crate::domain::Velocity::new(event.velocity)?;
    crate::domain::NoteGate::new(event.gate)?;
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
        crate::domain::Velocity::new(tone.velocity).context("Chord tone velocity invalid")?;
        crate::domain::NoteGate::new(tone.gate).context("Chord tone gate invalid")?;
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

    #[test]
    fn chord_analysis_and_neo_riemannian_plr_handle_triads_extensions_and_scale_steps() {
        assert_eq!(analyze_chord(&[60, 64, 67]).unwrap().name(), "C");
        assert_eq!(analyze_chord(&[64, 67, 72]).unwrap().name(), "C/E");
        assert_eq!(analyze_chord(&[60, 63, 67, 70, 74]).unwrap().name(), "Cm9");
        assert_eq!(analyze_chord(&[62, 65, 69, 72, 76]).unwrap().name(), "Dm9");
        assert_eq!(analyze_chord(&[55, 59, 64, 65]).unwrap().name(), "G13");

        for root in 0..12_u8 {
            for quality in [TriadQuality::Major, TriadQuality::Minor] {
                let t = Triad::new(root, quality);
                for op in [
                    NeoRiemannianOp::Parallel,
                    NeoRiemannianOp::Leittonwechsel,
                    NeoRiemannianOp::Relative,
                ] {
                    let next = t.transform(op);
                    assert_eq!(next.transform(op), t);
                    let midi = t.to_midi(4);
                    let moved = transform_midi_triad(&midi, op).unwrap();
                    assert_eq!(Triad::from_midi_notes(&moved), Some(next));
                }
            }
        }

        let seeded_cm = transform_midi_chord_plr(&[60], NeoRiemannianOp::Parallel).unwrap();
        assert_eq!(seeded_cm, vec![60, 63, 67]);
        assert_eq!(
            transform_midi_chord_plr(&seeded_cm, NeoRiemannianOp::Parallel).unwrap(),
            vec![60, 64, 67]
        );

        let c_major = &[0, 2, 4, 5, 7, 9, 11];
        assert_eq!(step_midi_in_scale(60, 1, 60, c_major), 62);
        assert_eq!(step_midi_in_scale(60, 2, 60, c_major), 64);
        assert_eq!(step_midi_in_scale(60, 4, 60, c_major), 67);
        assert_eq!(step_midi_in_scale(60, 7, 60, c_major), 72);
        assert_eq!(step_midi_in_scale(60, -1, 60, c_major), 59);
        assert_eq!(format_tick_duration(TICKS_PER_STEP), "1/16");
        assert_eq!(format_tick_duration(TICKS_PER_BEAT / 3), "1/12T");
    }

    #[test]
    fn flat_key_enharmonic_spelling_uses_db_and_gb_in_flat_signatures() {
        let major = &[0, 2, 4, 5, 7, 9, 11];
        let minor = &[0, 2, 3, 5, 7, 8, 10];
        let phrygian = &[0, 1, 3, 5, 7, 8, 10];

        // F Minor (4 flats: Bb, Eb, Ab, Db) prefers flats; E Major / A Minor / F# Minor prefer sharps.
        assert!(key_prefers_flats(65, minor)); // F Minor
        assert!(key_prefers_flats(65, major)); // F Major
        assert!(key_prefers_flats(60, minor)); // C Minor
        assert!(key_prefers_flats(62, minor)); // D Minor
        assert!(key_prefers_flats(60, phrygian)); // C Phrygian
        assert!(!key_prefers_flats(60, major)); // C Major
        assert!(!key_prefers_flats(64, major)); // E Major
        assert!(!key_prefers_flats(69, minor)); // A Minor
        assert!(!key_prefers_flats(66, minor)); // F# Minor

        assert_eq!(note_name_in_key(61, true), "D♭4");
        assert_eq!(note_name_in_key(61, false), "C♯4");
        assert_eq!(note_name_in_key(63, true), "E♭4");
        assert_eq!(note_name_in_key(63, false), "D♯4");
        assert_eq!(note_name_in_key(66, true), "G♭4");
        assert_eq!(note_name_in_key(66, false), "F♯4");
        assert_eq!(note_name_in_key(68, true), "A♭4");
        assert_eq!(note_name_in_key(68, false), "G♯4");
        assert_eq!(note_name_in_key(70, true), "B♭4");
        assert_eq!(note_name_in_key(70, false), "A♯4");
        assert_eq!(midi_note_str_in_key(61, true), "D♭4");
        assert_eq!(midi_note_str_in_key(61, false), "C♯4");
        assert_eq!(midi_note_str_in_key(68, true), "A♭4");
        assert_eq!(midi_note_str_in_key(68, false), "G♯4");

        let db_maj7 = analyze_chord(&[61, 65, 68, 72]).expect("Dbmaj7");
        assert_eq!(db_maj7.name_in_key(true), "D♭maj7");
        assert_eq!(db_maj7.name_in_key(false), "C♯maj7");
    }

    #[test]
    fn time_signature_enforces_invariants_on_construction_and_deserialization() {
        let ts = TimeSignature::new(7, 8).unwrap();
        assert_eq!(ts.numerator(), 7);
        assert_eq!(ts.denominator(), 8);
        assert_eq!(ts.steps_per_bar(), 14);
        let json = serde_json::to_string(&ts).unwrap();
        assert_eq!(serde_json::from_str::<TimeSignature>(&json).unwrap(), ts);

        // Parse-don't-validate: invalid meters and unknown fields fail at deserialization time.
        assert!(
            serde_json::from_str::<TimeSignature>(r#"{"numerator":0,"denominator":4}"#).is_err()
        );
        assert!(
            serde_json::from_str::<TimeSignature>(r#"{"numerator":4,"denominator":3}"#).is_err()
        );
        assert!(
            serde_json::from_str::<TimeSignature>(r#"{"numerator":17,"denominator":4}"#).is_err()
        );
        assert!(serde_json::from_str::<TimeSignature>(
            r#"{"numerator":4,"denominator":4,"extra":1}"#
        )
        .is_err());
    }
}
