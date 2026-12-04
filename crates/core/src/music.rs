//! Core musical primitives shared across material definitions, evaluation, and playback.
//!
//! Pure types only: notes, chord tones, step conditions, scales, pitch helpers, and end rules.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// Exact rational quarter-note pulse resolution (`960 PPQ`: divisible by 2, 3, 4, 5, 6, 8, 10, 12, 16, 24, 32).
pub const TICKS_PER_BEAT: u32 = 960;
/// Exact rational ticks per 16th-note step (`TICKS_PER_BEAT / 4 = 240`).
pub const TICKS_PER_STEP: u32 = TICKS_PER_BEAT / 4;
pub const MAX_STEPS_PER_BAR: usize = 64;
/// Upper tick bound for one bar under any valid [`TimeSignature`] (`MAX_STEPS_PER_BAR * TICKS_PER_STEP`).
pub const MAX_TICKS_PER_BAR: u32 = (MAX_STEPS_PER_BAR as u32) * TICKS_PER_STEP;
/// Maximum simultaneous chord tones per polyphonic note span or resolved score event.
pub const MAX_CHORD_TONES: usize = 8;
pub const MIN_GATE_STEPS: f32 = 0.05;
pub const MAX_GATE_STEPS: f32 = 64.0;
pub const MAX_RETRIGGER: u8 = 8;
pub const DEFAULT_VELOCITY: f32 = 0.8;
pub const DEFAULT_GATE: f32 = 0.75;
/// Inclusive bounds on scale degree values (`-127..=128` covers full MIDI `0..=127`
/// across any `root_midi` and any scale including 12-tone chromatic without clamping).
pub const MIN_DEGREE: i16 = -127;
pub const MAX_DEGREE: i16 = 128;

/// Convert exact `960 PPQ` rational ticks to continuous 16th-note steps.
#[inline]
pub const fn ticks_to_steps(ticks: u32) -> f64 {
    (ticks as f64) / (TICKS_PER_STEP as f64)
}

/// Convert exact `960 PPQ` rational ticks to `f32` 16th-note steps.
#[inline]
pub const fn ticks_to_steps_f32(ticks: u32) -> f32 {
    (ticks as f32) / (TICKS_PER_STEP as f32)
}

/// Convert continuous 16th-note steps to nearest `960 PPQ` rational ticks.
#[inline]
pub fn steps_to_ticks(steps: f64) -> u32 {
    if !steps.is_finite() || steps <= 0.0 {
        return 0;
    }
    (steps * f64::from(TICKS_PER_STEP))
        .round()
        .clamp(0.0, u32::MAX as f64) as u32
}

/// Format an exact `960 PPQ` tick duration as a concise musical note-value badge
/// (e.g. `"1/4"`, `"3/16"`, `"1/12T"`, `"1/20Q"`, or `"{ticks}t"`).
pub fn format_tick_duration(ticks: u32) -> String {
    match ticks {
        3_840 => "1/1".to_string(),
        2_880 => "3/4".to_string(),
        1_920 => "1/2".to_string(),
        1_440 => "3/8".to_string(),
        960 => "1/4".to_string(),
        720 => "3/16".to_string(),
        640 => "1/6T".to_string(),
        480 => "1/8".to_string(),
        360 => "3/32".to_string(),
        320 => "1/12T".to_string(),
        240 => "1/16".to_string(),
        192 => "1/20Q".to_string(),
        160 => "1/24T".to_string(),
        120 => "1/32".to_string(),
        96 => "1/40Q".to_string(),
        other => format!("{other}t"),
    }
}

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

    /// Exact rational `960 PPQ` tick length of one full bar derived dynamically from this meter:
    /// `numerator * TICKS_PER_BEAT * 4 / denominator`.
    #[inline]
    pub const fn ticks_per_bar(self) -> u32 {
        let num = if self.numerator == 0 {
            4
        } else {
            self.numerator as u32
        };
        let den = match self.denominator {
            2 | 4 | 8 | 16 => self.denominator as u32,
            _ => 4,
        };
        (num * TICKS_PER_BEAT * 4) / den
    }

    /// Exact rational `960 PPQ` tick length of one musical beat in this meter.
    #[inline]
    pub const fn ticks_per_beat(self) -> u32 {
        (self.steps_per_beat() as u32) * TICKS_PER_STEP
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
                accidental: (accidental + delta).clamp(-1, 1),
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

/// Canonical chromatic pitch-class display name (`0 = "C"` .. `11 = "B"`).
#[inline]
pub const fn pitch_class_name(pc: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
    ];
    NAMES[(pc % 12) as usize]
}

pub fn note_name(midi: u8) -> String {
    format!(
        "{}{}",
        pitch_class_name(midi % 12),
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

    /// Three ascending pitch classes `[root, third, fifth]` modulo 12.
    #[inline]
    pub const fn pitch_classes(self) -> [u8; 3] {
        let r = self.root_pc % 12;
        [r, (r + self.quality.third_interval()) % 12, (r + 7) % 12]
    }

    /// 12-bit pitch-class bitmask for this triad.
    #[inline]
    pub const fn pitch_class_mask(self) -> u16 {
        let [a, b, c] = self.pitch_classes();
        (1_u16 << a) | (1_u16 << b) | (1_u16 << c)
    }

    /// Apply Neo-Riemannian **P** (Parallel): `(r, Maj) <-> (r, Min)`.
    #[inline]
    pub const fn parallel(self) -> Self {
        let r = self.root_pc % 12;
        match self.quality {
            TriadQuality::Major => Self::minor(r),
            TriadQuality::Minor => Self::major(r),
        }
    }

    /// Apply Neo-Riemannian **L** (Leittonwechsel): `(r, Maj) -> (r+4, Min)`, `(r, Min) -> (r+8, Maj)`.
    #[inline]
    pub const fn leittonwechsel(self) -> Self {
        let r = self.root_pc % 12;
        match self.quality {
            TriadQuality::Major => Self::minor((r + 4) % 12),
            TriadQuality::Minor => Self::major((r + 8) % 12),
        }
    }

    /// Apply Neo-Riemannian **R** (Relative): `(r, Maj) -> (r+9, Min)`, `(r, Min) -> (r+3, Maj)`.
    #[inline]
    pub const fn relative(self) -> Self {
        let r = self.root_pc % 12;
        match self.quality {
            TriadQuality::Major => Self::minor((r + 9) % 12),
            TriadQuality::Minor => Self::major((r + 3) % 12),
        }
    }

    /// Apply a [`NeoRiemannianOp`] (`P`, `L`, or `R`) to this triad.
    #[inline]
    pub const fn transform(self, op: NeoRiemannianOp) -> Self {
        match op {
            NeoRiemannianOp::Parallel => self.parallel(),
            NeoRiemannianOp::Leittonwechsel => self.leittonwechsel(),
            NeoRiemannianOp::Relative => self.relative(),
        }
    }

    /// Exact parsimonious single-voice motion `(moving_pitch_class, signed_semitone_delta)`
    /// induced by `op`. The other two pitch classes remain stationary common tones.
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

    /// Root-position MIDI voicing in `octave` (where `octave = 4` puts `C` at MIDI 60).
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

    /// Detect a consonant Major or Minor triad from arbitrary MIDI notes (ignoring octaves/duplicates).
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

    /// Human-readable chord symbol (e.g. `"C"`, `"Cm"`, `"E♭"`, `"F♯m"`).
    pub fn label(self) -> String {
        format!(
            "{}{}",
            pitch_class_name(self.root_pc),
            self.quality.suffix()
        )
    }
}

/// Apply a parsimonious Neo-Riemannian `P`/`L`/`R` transformation directly to a MIDI voicing.
/// Keeps common tones at their exact octaves and moves only the single displaced pitch class
/// by `±1` or `±2` semitones. Returns `None` when `notes` does not form a consonant Major/Minor triad.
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
///
/// - **3-note triads:** exact parsimonious single-voice `P`/`L`/`R` motion.
/// - **4+ note extended chords:** transforms the foundational Major/Minor triad tones while
///   preserving upper `7th`/`9th`/`11th`/`13th` extensions, sorted and deduplicated in `0..=127`.
/// - **1-note pitches (or unison octaves):** seeds a root-position Major triad at the note's
///   register and applies `op` so subsequent `P`/`L`/`R` presses form exact involutions.
pub fn transform_midi_chord_plr(notes: &[u8], op: NeoRiemannianOp) -> Option<Vec<u8>> {
    if notes.is_empty() {
        return None;
    }

    let mut sorted: Vec<u8> = notes.iter().map(|&m| m.min(127)).collect();
    sorted.sort_unstable();
    sorted.dedup();

    // 1. Exact 3-pitch-class Major/Minor triad (with or without octave doublings).
    if let Some(mut out) = transform_midi_triad(&sorted, op) {
        out.sort_unstable();
        out.dedup();
        return Some(out);
    }

    let mask = pitch_class_mask(&sorted);
    let bass = sorted[0];

    // 2. Single pitch class: seed a root Major triad in register and apply `op`.
    if mask.count_ones() == 1 {
        let root_midi = if bass > 118 { bass - 12 } else { bass };
        let seed = [root_midi, root_midi + 4, root_midi + 7];
        let mut out = transform_midi_triad(&seed, op)?;
        out.sort_unstable();
        out.dedup();
        return Some(out);
    }

    // 3. Extended 4+ note chords (or dyads): locate foundational consonant triad.
    let core_triad = analyze_chord(&sorted)
        .and_then(ChordAnalysis::as_triad)
        .or_else(|| {
            for offset in 0..SEMITONES_PER_OCTAVE {
                let cand = (bass % SEMITONES_PER_OCTAVE + offset) % SEMITONES_PER_OCTAVE;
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

        // Shell voicing where the moving triad voice (e.g. 5th) was omitted:
        // materialize the transformed triad in the bass register while keeping upper extensions.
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

    // 4. Fallback for suspended/diminished/augmented clusters or bare dyads:
    //    complete a consonant triad on the bass pitch class, apply `op`, and preserve upper extensions.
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

    /// Underlying Major/Minor triad quality when this chord contains a consonant triad core.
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
    /// Present strictly when the lowest sounding pitch class differs from `root_pc` (slash inversion).
    pub bass_pc: Option<u8>,
    pub quality: ChordQuality,
}

impl ChordAnalysis {
    /// Formatted chord symbol including slash bass for inversions (e.g. `"Dm9"`, `"Cmaj9"`, `"G13"`, `"C/E"`).
    pub fn name(self) -> String {
        let base = format!(
            "{}{}",
            pitch_class_name(self.root_pc),
            self.quality.suffix()
        );
        match self.bass_pc {
            Some(b_pc)
                if self.quality != ChordQuality::Single && b_pc % 12 != self.root_pc % 12 =>
            {
                format!("{base}/{}", pitch_class_name(b_pc))
            }
            _ => base,
        }
    }

    /// Extract the core consonant [`Triad`] for Tonnetz `P`/`L`/`R` navigation when present.
    #[inline]
    pub const fn as_triad(self) -> Option<Triad> {
        match self.quality.triad_quality() {
            Some(q) => Some(Triad::new(self.root_pc, q)),
            None => None,
        }
    }
}

const SEMITONES_PER_OCTAVE: u8 = 12;
const PITCH_CLASS_MASK_ALL: u16 = (1_u16 << SEMITONES_PER_OCTAVE) - 1;
const INVERSION_SCORE_PENALTY: u8 = 3;

#[inline]
fn pitch_class_mask(notes: &[u8]) -> u16 {
    let mut mask = 0_u16;
    for &m in notes {
        mask |= 1_u16 << (m % SEMITONES_PER_OCTAVE);
    }
    mask
}

#[inline]
const fn interval_mask(intervals: &[u8]) -> u16 {
    let mut mask = 0_u16;
    let mut i = 0;
    while i < intervals.len() {
        mask |= 1_u16 << (intervals[i] % SEMITONES_PER_OCTAVE);
        i += 1;
    }
    mask
}

#[inline]
const fn rotate_mask_to_root(mask: u16, root_pc: u8) -> u16 {
    let r = (root_pc % SEMITONES_PER_OCTAVE) as u32;
    let low = mask >> r;
    let high = (mask << ((SEMITONES_PER_OCTAVE as u32) - r)) & PITCH_CLASS_MASK_ALL;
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

    // Priority-ordered templates: higher priority (lower rank) wins on enharmonic ties;
    // root-position matches (`root == lowest_pc`) receive a strong tie-breaking bonus.
    const TEMPLATES: &[(ChordQuality, u16, u8)] = &[
        (ChordQuality::Power, interval_mask(&[0, 7]), 0),
        (ChordQuality::Major, interval_mask(&[0, 4, 7]), 0),
        (ChordQuality::Minor, interval_mask(&[0, 3, 7]), 0),
        (ChordQuality::Diminished, interval_mask(&[0, 3, 6]), 1),
        (ChordQuality::Augmented, interval_mask(&[0, 4, 8]), 2),
        (ChordQuality::Sus4, interval_mask(&[0, 5, 7]), 2),
        (ChordQuality::Sus2, interval_mask(&[0, 2, 7]), 3),
        // 7th chords (full + 5th-omitted shells)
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
        // Add9 & 6th chords
        (ChordQuality::Add9, interval_mask(&[0, 2, 4, 7]), 1),
        (ChordQuality::MinorAdd9, interval_mask(&[0, 2, 3, 7]), 1),
        (ChordQuality::Major6, interval_mask(&[0, 4, 7, 9]), 1),
        (ChordQuality::Minor6, interval_mask(&[0, 3, 7, 9]), 1),
        // 9th chords (full + 5th-omitted shells)
        (ChordQuality::Major9, interval_mask(&[0, 2, 4, 7, 11]), 0),
        (ChordQuality::Minor9, interval_mask(&[0, 2, 3, 7, 10]), 0),
        (ChordQuality::Dominant9, interval_mask(&[0, 2, 4, 7, 10]), 0),
        (ChordQuality::Major9, interval_mask(&[0, 2, 4, 11]), 1),
        (ChordQuality::Minor9, interval_mask(&[0, 2, 3, 10]), 1),
        (ChordQuality::Dominant9, interval_mask(&[0, 2, 4, 10]), 1),
        // 11th chords (full + common 5th/9th-omitted voicings)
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
        // 13th chords (full + classic jazz/studio shells)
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
    // Visit `lowest_pc` first so root-position interpretations naturally win symmetrical chords
    // (such as Augmented triads and Diminished 7ths).
    for offset in 0..SEMITONES_PER_OCTAVE {
        let root_pc = (lowest_pc + offset) % SEMITONES_PER_OCTAVE;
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
    fn rational_960_ppq_meter_ticks_derive_dynamically_for_all_time_signatures() {
        assert_eq!(TICKS_PER_BEAT, 960);
        assert_eq!(TICKS_PER_STEP, 240);
        assert_eq!(TICKS_PER_BEAT % 2, 0);
        assert_eq!(TICKS_PER_BEAT / 3, 320);
        assert_eq!(TICKS_PER_BEAT / 4, 240);
        assert_eq!(TICKS_PER_BEAT / 5, 192);

        assert_eq!(TimeSignature::new(4, 4).unwrap().ticks_per_bar(), 3_840);
        assert_eq!(TimeSignature::new(3, 4).unwrap().ticks_per_bar(), 2_880);
        assert_eq!(TimeSignature::new(5, 4).unwrap().ticks_per_bar(), 4_800);
        assert_eq!(TimeSignature::new(7, 8).unwrap().ticks_per_bar(), 3_360);
        assert_eq!(TimeSignature::new(6, 8).unwrap().ticks_per_bar(), 2_880);
        assert_eq!(TimeSignature::new(12, 8).unwrap().ticks_per_bar(), 5_760);
        assert_eq!(TimeSignature::new(7, 16).unwrap().ticks_per_bar(), 1_680);

        for ts in TimeSignature::PRESETS {
            assert_eq!(
                ts.ticks_per_bar(),
                (ts.steps_per_bar() as u32) * TICKS_PER_STEP
            );
            assert_eq!(
                ts.ticks_per_beat() * (ts.beats_per_bar() as u32),
                ts.ticks_per_bar()
            );
        }
    }

    #[test]
    fn neo_riemannian_plr_are_exact_involutions_with_parsimonious_voice_leading() {
        // Exhaustively verify all 24 Major & Minor triads across P, L, and R.
        for root in 0..12_u8 {
            for quality in [TriadQuality::Major, TriadQuality::Minor] {
                let t = Triad::new(root, quality);
                for op in [
                    NeoRiemannianOp::Parallel,
                    NeoRiemannianOp::Leittonwechsel,
                    NeoRiemannianOp::Relative,
                ] {
                    let next = t.transform(op);
                    assert_ne!(next, t, "{op:?} must move triad {t:?}");
                    assert_eq!(
                        next.transform(op),
                        t,
                        "{op:?} must be an involution on {t:?}"
                    );

                    // Exactly two pitch classes stay shared; one moves by 1 or 2 semitones.
                    let shared = (t.pitch_class_mask() & next.pitch_class_mask()).count_ones();
                    assert_eq!(shared, 2, "{op:?} on {t:?} -> {next:?} must share 2 tones");

                    let midi = t.to_midi(4);
                    let moved = transform_midi_triad(&midi, op).expect("valid triad");
                    assert_eq!(Triad::from_midi_notes(&moved), Some(next));
                    let total_motion: i32 = midi
                        .iter()
                        .zip(&moved)
                        .map(|(&a, &b)| (i32::from(a) - i32::from(b)).abs())
                        .sum();
                    let expected_motion = match op {
                        NeoRiemannianOp::Parallel | NeoRiemannianOp::Leittonwechsel => 1,
                        NeoRiemannianOp::Relative => 2,
                    };
                    assert_eq!(
                        total_motion, expected_motion,
                        "parsimonious total voice motion for {op:?} on {t:?}"
                    );
                }
            }
        }

        // Textbook hexatonic cycle (PLPLPL returns to C Major in 6 steps).
        let c_maj = Triad::major(0);
        assert_eq!(c_maj.parallel(), Triad::minor(0)); // Cm
        assert_eq!(c_maj.leittonwechsel(), Triad::minor(4)); // Em
        assert_eq!(c_maj.relative(), Triad::minor(9)); // Am
        let hex = c_maj
            .parallel()
            .leittonwechsel()
            .parallel()
            .leittonwechsel()
            .parallel()
            .leittonwechsel();
        assert_eq!(hex, c_maj);

        // Parsimonious MIDI voicing examples on C4-E4-G4 ([60, 64, 67]).
        assert_eq!(
            transform_midi_triad(&[60, 64, 67], NeoRiemannianOp::Parallel),
            Some(vec![60, 63, 67])
        );
        assert_eq!(
            transform_midi_triad(&[60, 64, 67], NeoRiemannianOp::Leittonwechsel),
            Some(vec![59, 64, 67])
        );
        assert_eq!(
            transform_midi_triad(&[60, 64, 67], NeoRiemannianOp::Relative),
            Some(vec![60, 64, 69])
        );
    }

    #[test]
    fn chord_analysis_spot_identifies_triads_sevenths_inversions_and_extensions() {
        assert_eq!(analyze_chord(&[]), None);
        assert_eq!(analyze_chord(&[60]).unwrap().name(), "C");
        assert_eq!(analyze_chord(&[60, 67]).unwrap().name(), "C5");
        assert_eq!(analyze_chord(&[60, 64, 67]).unwrap().name(), "C");
        assert_eq!(analyze_chord(&[60, 63, 67]).unwrap().name(), "Cm");
        assert_eq!(analyze_chord(&[64, 67, 72]).unwrap().name(), "C/E");
        assert_eq!(analyze_chord(&[67, 72, 76]).unwrap().name(), "C/G");
        assert_eq!(analyze_chord(&[60, 64, 67, 71]).unwrap().name(), "Cmaj7");
        assert_eq!(analyze_chord(&[60, 63, 67, 70]).unwrap().name(), "Cm7");
        assert_eq!(analyze_chord(&[60, 64, 67, 70]).unwrap().name(), "C7");
        assert_eq!(analyze_chord(&[66, 69, 72, 76]).unwrap().name(), "F♯m7♭5");
        assert_eq!(analyze_chord(&[60, 63, 66, 69]).unwrap().name(), "Cdim7");
        assert_eq!(analyze_chord(&[60, 62, 67]).unwrap().name(), "Csus2");
        assert_eq!(analyze_chord(&[60, 65, 67]).unwrap().name(), "Csus4");
        assert_eq!(
            analyze_chord(&[60, 64, 67, 71, 74]).unwrap().name(),
            "Cmaj9"
        );
        assert_eq!(analyze_chord(&[60, 63, 67, 70, 74]).unwrap().name(), "Cm9");
        assert_eq!(analyze_chord(&[62, 65, 69, 72, 76]).unwrap().name(), "Dm9");
        assert_eq!(analyze_chord(&[55, 59, 62, 65, 69]).unwrap().name(), "G9");
        assert_eq!(
            analyze_chord(&[60, 64, 65, 67, 71, 74]).unwrap().name(),
            "Cmaj11"
        );
        assert_eq!(
            analyze_chord(&[62, 65, 67, 69, 72, 76]).unwrap().name(),
            "Dm11"
        );
        assert_eq!(analyze_chord(&[55, 59, 64, 65]).unwrap().name(), "G13");
        assert_eq!(
            analyze_chord(&[55, 59, 62, 64, 65, 69]).unwrap().name(),
            "G13"
        );
        assert_eq!(
            analyze_chord(&[60, 64, 67, 69, 71, 74]).unwrap().name(),
            "Cmaj13"
        );
        assert_eq!(analyze_chord(&[60, 62, 64, 67]).unwrap().name(), "Cadd9");
        assert_eq!(analyze_chord(&[60, 64, 67, 69]).unwrap().name(), "C6");
        assert_eq!(analyze_chord(&[60, 63, 67, 69]).unwrap().name(), "Cm6");

        // Slash-bass `Option<u8>` is `None` in root position and `Some(pc)` on inversions.
        assert_eq!(analyze_chord(&[60, 64, 67]).unwrap().bass_pc, None);
        let first_inv = analyze_chord(&[64, 67, 72]).unwrap();
        assert_eq!(first_inv.bass_pc, Some(4));
        assert_eq!(first_inv.name(), "C/E");
        let maj7_inv = analyze_chord(&[64, 67, 71, 72]).unwrap();
        assert_eq!(maj7_inv.bass_pc, Some(4));
        assert_eq!(maj7_inv.name(), "Cmaj7/E");

        assert_eq!(
            analyze_chord(&[60, 64, 67, 71]).unwrap().as_triad(),
            Some(Triad::major(0))
        );
        assert_eq!(
            analyze_chord(&[60, 63, 67, 70]).unwrap().as_triad(),
            Some(Triad::minor(0))
        );
        assert_eq!(
            analyze_chord(&[55, 59, 64, 65]).unwrap().as_triad(),
            Some(Triad::major(7))
        );
    }

    #[test]
    fn transform_midi_chord_plr_handles_single_notes_triads_and_extended_chords() {
        assert_eq!(
            transform_midi_chord_plr(&[], NeoRiemannianOp::Parallel),
            None
        );

        // 1-note pitch seeds a triad and applies `op`, then flips back cleanly as a triad.
        let seeded_cm =
            transform_midi_chord_plr(&[60], NeoRiemannianOp::Parallel).expect("1-note P");
        assert_eq!(seeded_cm, vec![60, 63, 67]);
        let back_to_c =
            transform_midi_chord_plr(&seeded_cm, NeoRiemannianOp::Parallel).expect("triad P");
        assert_eq!(back_to_c, vec![60, 64, 67]);

        // 4+ note extended chords preserve upper 7th/9th/13th extensions sorted & deduplicated.
        let dm9 = [62, 65, 69, 72, 76]; // D4, F4, A4, C5, E5
        let d9 = transform_midi_chord_plr(&dm9, NeoRiemannianOp::Parallel).expect("Dm9 -> D9");
        assert_eq!(d9, vec![62, 66, 69, 72, 76]);
        assert_eq!(analyze_chord(&d9).unwrap().name(), "D9");
        let dm9_again =
            transform_midi_chord_plr(&d9, NeoRiemannianOp::Parallel).expect("D9 -> Dm9");
        assert_eq!(dm9_again, dm9);

        let cmaj9 = [60, 64, 67, 71, 74]; // C4, E4, G4, B4, D5
        let rel = transform_midi_chord_plr(&cmaj9, NeoRiemannianOp::Relative).expect("Cmaj9 R");
        assert_eq!(rel, vec![60, 64, 69, 71, 74]);
        assert!(rel.windows(2).all(|w| w[0] < w[1]));

        // High-MIDI boundary stays strictly sorted, deduplicated, and within 0..=127.
        let top = transform_midi_chord_plr(&[126], NeoRiemannianOp::Relative).expect("high note");
        assert!(top.iter().all(|&m| m <= 127));
        assert!(top.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn step_midi_in_scale_steps_diatonically_and_resolves_chromatic_neighbors() {
        let c_major = &[0, 2, 4, 5, 7, 9, 11];
        assert_eq!(step_midi_in_scale(60, 0, 60, c_major), 60);
        assert_eq!(step_midi_in_scale(60, 1, 60, c_major), 62); // C4 -> D4
        assert_eq!(step_midi_in_scale(60, 2, 60, c_major), 64); // C4 -> E4
        assert_eq!(step_midi_in_scale(60, 4, 60, c_major), 67); // C4 -> G4
        assert_eq!(step_midi_in_scale(60, 7, 60, c_major), 72); // C4 -> C5
        assert_eq!(step_midi_in_scale(60, -1, 60, c_major), 59); // C4 -> B3
        assert_eq!(step_midi_in_scale(60, -2, 60, c_major), 57); // C4 -> A3
        assert_eq!(step_midi_in_scale(60, -4, 60, c_major), 53); // C4 -> F3
        assert_eq!(step_midi_in_scale(60, -7, 60, c_major), 48); // C4 -> C3

        // Chromatic note C#4 (61) between C4 (60) and D4 (62) steps cleanly in both directions.
        assert_eq!(step_midi_in_scale(61, 1, 60, c_major), 62);
        assert_eq!(step_midi_in_scale(61, -1, 60, c_major), 60);

        // Bounds clamp safely at 0..=127.
        assert_eq!(step_midi_in_scale(125, 7, 60, c_major), 127);
        assert_eq!(step_midi_in_scale(2, -7, 60, c_major), 0);
    }
}
