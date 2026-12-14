//! A note as it is written: pitch, velocity, gate, conditions and the changes a step can carry.
use crate::pitch::{midi_to_degree, pitch_midi, MAX_DEGREE, MIN_DEGREE};
use anyhow::{ensure, Result};
use cadence_dsp::math::sanitize_clamp_f32;
use std::fmt;

pub const MAX_CHORD_TONES: usize = 5;
pub const MIN_GATE_STEPS: f32 = 0.05;
pub const MAX_GATE_STEPS: f32 = 64.0;
pub const MAX_RETRIGGER: u8 = 8;
pub const DEFAULT_VELOCITY: f32 = 0.8;
pub const DEFAULT_GATE: f32 = 0.75;

/// Validated normalized note velocity (`0.0..=1.0`, strictly finite).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Velocity(f32);

impl Default for Velocity {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Velocity {
    pub const MIN: Self = Self(0.0);
    pub const MAX: Self = Self(1.0);
    pub const DEFAULT: Self = Self(DEFAULT_VELOCITY);

    /// Construct a validated velocity, rejecting non-finite or out-of-range values.
    pub fn new(velocity: f32) -> Result<Self> {
        ensure!(
            velocity.is_finite() && (0.0..=1.0).contains(&velocity),
            "Velocity must be between 0 and 1"
        );
        Ok(Self(velocity))
    }

    /// Construct a valid velocity by sanitizing non-finite values to [`Self::DEFAULT`] and clamping
    /// into `0.0..=1.0`.
    #[inline]
    pub fn clamped(velocity: f32) -> Self {
        Self(sanitize_clamp_f32(velocity, 0.0, 1.0, DEFAULT_VELOCITY))
    }

    /// Convert a 7-bit MIDI velocity (`0..=127`) into a normalized [`Velocity`].
    #[inline]
    pub fn from_midi_u7(vel: u8) -> Self {
        Self((f32::from(vel.min(127)) / 127.0).clamp(0.0, 1.0))
    }

    /// Quantize into a 7-bit MIDI velocity (`0..=127`).
    #[inline]
    pub fn to_midi_u7(self) -> u8 {
        (self.0 * 127.0).round().clamp(0.0, 127.0) as u8
    }

    #[inline]
    pub const fn as_f32(self) -> f32 {
        self.0
    }

    /// Scale this velocity by a finite multiplier, clamping cleanly into `0.0..=1.0`.
    #[inline]
    pub fn scaled(self, factor: f32) -> Self {
        Self::clamped(self.0 * factor)
    }
}

impl TryFrom<f32> for Velocity {
    type Error = anyhow::Error;

    fn try_from(value: f32) -> Result<Self> {
        Self::new(value)
    }
}

impl From<Velocity> for f32 {
    #[inline]
    fn from(velocity: Velocity) -> Self {
        velocity.0
    }
}

impl fmt::Display for Velocity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.0}%", self.0 * 100.0)
    }
}

/// Validated authored note gate length in 16th-note steps (`0.05..=64.0`, strictly finite).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct NoteGate(f32);

impl Default for NoteGate {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl NoteGate {
    pub const MIN: Self = Self(MIN_GATE_STEPS);
    pub const MAX: Self = Self(MAX_GATE_STEPS);
    pub const DEFAULT: Self = Self(DEFAULT_GATE);

    /// Construct a validated authored gate length, rejecting non-finite or out-of-range values.
    pub fn new(steps: f32) -> Result<Self> {
        ensure!(
            steps.is_finite() && (MIN_GATE_STEPS..=MAX_GATE_STEPS).contains(&steps),
            "Gate length must be between {MIN_GATE_STEPS} and {MAX_GATE_STEPS} steps"
        );
        Ok(Self(steps))
    }

    /// Construct a valid gate length by sanitizing non-finite values to [`Self::DEFAULT`] and
    /// clamping into [`MIN_GATE_STEPS`]`..=`[`MAX_GATE_STEPS`].
    #[inline]
    pub fn clamped(steps: f32) -> Self {
        Self(sanitize_clamp_f32(
            steps,
            MIN_GATE_STEPS,
            MAX_GATE_STEPS,
            DEFAULT_GATE,
        ))
    }

    #[inline]
    pub const fn as_f32(self) -> f32 {
        self.0
    }

    /// Scale this gate by a finite multiplier, clamping cleanly into valid authored bounds.
    #[inline]
    pub fn scaled(self, factor: f32) -> Self {
        Self::clamped(self.0 * factor)
    }
}

impl TryFrom<f32> for NoteGate {
    type Error = anyhow::Error;

    fn try_from(value: f32) -> Result<Self> {
        Self::new(value)
    }
}

impl From<NoteGate> for f32 {
    #[inline]
    fn from(gate: NoteGate) -> Self {
        gate.0
    }
}

impl fmt::Display for NoteGate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2} stp", self.0)
    }
}

/// Step pass condition (`1 <= turn <= every <= MAX_EVERY`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepCondition {
    turn: u8,
    every: u8,
}

impl Default for StepCondition {
    fn default() -> Self {
        Self::ALWAYS
    }
}

impl StepCondition {
    pub const MAX_EVERY: u8 = 16;
    pub const ALWAYS: Self = Self { turn: 1, every: 1 };

    pub fn new(turn: u8, every: u8) -> Result<Self> {
        ensure!(
            (1..=Self::MAX_EVERY).contains(&every) && (1..=every).contains(&turn),
            "Step condition {turn}:{every} must satisfy 1 <= turn <= every <= {}",
            Self::MAX_EVERY
        );
        Ok(Self { turn, every })
    }

    #[inline]
    pub const fn turn(self) -> u8 {
        self.turn
    }

    #[inline]
    pub const fn every(self) -> u8 {
        self.every
    }

    #[inline]
    pub const fn is_always(self) -> bool {
        self.turn == 1 && self.every == 1
    }

    #[inline]
    pub fn matches(self, pass_one_based: u64) -> bool {
        let every = u64::from(self.every);
        let turn = u64::from(self.turn);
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

/// Additional stacked chord voice on a polyphonic [`NoteEvent`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChordTone {
    pub pitch: Pitch,
    pub velocity: Velocity,
    pub gate: NoteGate,
}

/// Unvalidated raw fields for checked [`NoteEvent::from_spec`] construction.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteEventSpec {
    pub step: u32,
    pub offset: f32,
    pub pitch: Pitch,
    pub velocity: Velocity,
    pub gate: NoteGate,
    pub condition: StepCondition,
    pub probability: f32,
    pub retrigger: u8,
    pub chord: Vec<ChordTone>,
}

impl Default for NoteEventSpec {
    fn default() -> Self {
        Self {
            step: 0,
            offset: 0.0,
            pitch: Pitch::degree(1),
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
            condition: StepCondition::ALWAYS,
            probability: 1.0,
            retrigger: 1,
            chord: Vec::new(),
        }
    }
}

/// One authored musical note event inside a `Notes` node, a `Variation` step change,
/// or a placement exception.
///
/// Sub-step offset (`[0.0, 1.0)`), probability (`0.0..=1.0`), retrigger count
/// (`1..=MAX_RETRIGGER`), pass condition, velocity, gate, and stacked chord count
/// (`<= MAX_CHORD_TONES`) are enforced at construction and on every mutator.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteEvent {
    pub step: u32,
    /// Sub-step position inside the 16th-note slot (`0.0 <= offset < 1.0`).
    offset: f32,
    pub pitch: Pitch,
    /// Normalized note velocity (`0.0..=1.0`, default `0.8`).
    pub velocity: Velocity,
    /// Gate duration in 16th-note steps (`MIN_GATE_STEPS..=MAX_GATE_STEPS`, default `0.75`).
    pub gate: NoteGate,
    /// Pass condition (`turn:every`, default `StepCondition::ALWAYS`).
    pub condition: StepCondition,
    /// Deterministic trigger probability (`0.0..=1.0`, default `1.0`).
    probability: f32,
    /// Evenly spaced sub-span retriggers (`1..=8`, default `1`).
    retrigger: u8,
    chord: Vec<ChordTone>,
}

impl Default for NoteEvent {
    fn default() -> Self {
        Self {
            step: 0,
            offset: 0.0,
            pitch: Pitch::degree(1),
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
            condition: StepCondition::ALWAYS,
            probability: 1.0,
            retrigger: 1,
            chord: Vec::new(),
        }
    }
}

impl NoteEvent {
    pub fn from_spec(spec: NoteEventSpec) -> Result<Self> {
        Self::validate_offset(spec.offset)?;
        spec.pitch.validate("Note")?;
        Self::validate_probability(spec.probability)?;
        Self::validate_retrigger(spec.retrigger)?;
        Self::validate_chord(&spec.chord)?;
        Ok(Self {
            step: spec.step,
            offset: spec.offset,
            pitch: spec.pitch,
            velocity: spec.velocity,
            gate: spec.gate,
            condition: spec.condition,
            probability: spec.probability,
            retrigger: spec.retrigger,
            chord: spec.chord,
        })
    }

    pub fn into_spec(self) -> NoteEventSpec {
        NoteEventSpec {
            step: self.step,
            offset: self.offset,
            pitch: self.pitch,
            velocity: self.velocity,
            gate: self.gate,
            condition: self.condition,
            probability: self.probability,
            retrigger: self.retrigger,
            chord: self.chord,
        }
    }

    pub fn validate_offset(offset: f32) -> Result<()> {
        ensure!(
            offset.is_finite() && (0.0..1.0).contains(&offset),
            "Note sub-step offset must be finite and within [0.0, 1.0)"
        );
        Ok(())
    }

    pub fn validate_probability(probability: f32) -> Result<()> {
        ensure!(
            probability.is_finite() && (0.0..=1.0).contains(&probability),
            "Note probability must be between 0 and 1"
        );
        Ok(())
    }

    pub fn validate_retrigger(retrigger: u8) -> Result<()> {
        ensure!(
            (1..=MAX_RETRIGGER).contains(&retrigger),
            "Note retrigger must be between 1 and {MAX_RETRIGGER}"
        );
        Ok(())
    }

    fn validate_chord(chord: &[ChordTone]) -> Result<()> {
        ensure!(
            chord.len() <= MAX_CHORD_TONES,
            "A note event can stack at most {MAX_CHORD_TONES} extra chord voices"
        );
        for tone in chord {
            tone.pitch.validate("Chord tone")?;
        }
        Ok(())
    }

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

    #[inline]
    pub const fn offset(&self) -> f32 {
        self.offset
    }

    #[inline]
    pub const fn probability(&self) -> f32 {
        self.probability
    }

    #[inline]
    pub const fn retrigger(&self) -> u8 {
        self.retrigger
    }

    #[inline]
    pub fn chord(&self) -> &[ChordTone] {
        &self.chord
    }

    #[inline]
    pub fn chord_tones_mut(&mut self) -> &mut [ChordTone] {
        &mut self.chord
    }

    pub fn set_offset(&mut self, offset: f32) -> Result<()> {
        Self::validate_offset(offset)?;
        self.offset = offset;
        Ok(())
    }

    pub fn set_offset_clamped(&mut self, offset: f32) {
        self.offset = if offset.is_finite() {
            offset.clamp(0.0, 0.9999)
        } else {
            0.0
        };
    }

    pub fn set_probability(&mut self, probability: f32) -> Result<()> {
        Self::validate_probability(probability)?;
        self.probability = probability;
        Ok(())
    }

    pub fn set_retrigger(&mut self, retrigger: u8) -> Result<()> {
        Self::validate_retrigger(retrigger)?;
        self.retrigger = retrigger;
        Ok(())
    }

    pub fn set_chord(&mut self, chord: Vec<ChordTone>) -> Result<()> {
        Self::validate_chord(&chord)?;
        self.chord = chord;
        Ok(())
    }

    pub fn push_chord_tone(&mut self, tone: ChordTone) -> Result<()> {
        ensure!(
            self.chord.len() < MAX_CHORD_TONES,
            "A note event can stack at most {MAX_CHORD_TONES} extra chord voices"
        );
        tone.pitch.validate("Chord tone")?;
        self.chord.push(tone);
        Ok(())
    }

    pub fn remove_chord_tone(&mut self, index: usize) -> Option<ChordTone> {
        (index < self.chord.len()).then(|| self.chord.remove(index))
    }

    pub fn retain_chord_tones(&mut self, f: impl FnMut(&ChordTone) -> bool) {
        self.chord.retain(f);
    }

    pub fn clear_chord(&mut self) {
        self.chord.clear();
    }

    /// Reset conditional/probabilistic/retrigger modifiers on a materialized hit.
    #[inline]
    pub fn clear_triggers(&mut self) {
        self.condition = StepCondition::ALWAYS;
        self.probability = 1.0;
        self.retrigger = 1;
    }

    pub fn with_velocity(mut self, velocity: Velocity) -> Self {
        self.velocity = velocity;
        self
    }

    pub fn with_gate(mut self, gate: NoteGate) -> Self {
        self.gate = gate;
        self
    }

    pub fn with_offset(mut self, offset: f32) -> Result<Self> {
        self.set_offset(offset)?;
        Ok(self)
    }

    pub fn with_chord(mut self, chord: Vec<ChordTone>) -> Result<Self> {
        self.set_chord(chord)?;
        Ok(self)
    }

    pub fn with_condition(mut self, condition: StepCondition) -> Self {
        self.condition = condition;
        self
    }

    pub fn with_probability(mut self, probability: f32) -> Result<Self> {
        self.set_probability(probability)?;
        Ok(self)
    }

    pub fn with_retrigger(mut self, retrigger: u8) -> Result<Self> {
        self.set_retrigger(retrigger)?;
        Ok(self)
    }

    pub fn validate(&self) -> Result<()> {
        validate_note_event(self)
    }
}

/// Explicit replacement for one step in a `Variation` node or `Placement.exceptions`.
/// An empty `events` vector represents an explicit rest on that step.
#[derive(Clone, Debug, PartialEq)]
pub struct StepChange {
    pub step: u32,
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

    /// Writes what one step is replaced by into changes kept in step order, in place
    /// of what was written for that step; with `None` the step is left as it is. Each
    /// note is written at that step, whatever step it carries.
    pub fn write(changes: &mut Vec<Self>, step: u32, events: Option<Vec<NoteEvent>>) {
        changes.retain(|change| change.step != step);
        let Some(mut events) = events else {
            return;
        };
        events.iter_mut().for_each(|event| event.step = step);
        let at = changes.partition_point(|change| change.step < step);
        changes.insert(at, Self { step, events });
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

pub fn validate_note_event(event: &NoteEvent) -> Result<()> {
    event.pitch.validate("Note")?;
    for tone in &event.chord {
        tone.pitch.validate("Chord tone")?;
    }
    Ok(())
}
