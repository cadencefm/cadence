//! Rational `960 PPQ` musical event phrase & Euclidean generators (`NotesSpec`, `EuclidSpec`,
//! `NoteSpan`, `TupletGroup`, `PitchSpec`, `ChordVoicing`).

use super::{lin, param_table, NodeSpec, PCT};
use crate::graph::ids::{ParamId, ParamTarget};
use crate::graph::params::{ChoiceEnum, ParamSpec, ValueScale};
use crate::music::{
    euclidean_hit, steps_to_ticks, ticks_to_steps_f32, StepCondition, TimeSignature, DEFAULT_GATE,
    DEFAULT_VELOCITY, MAX_GATE_STEPS, MAX_TICKS_PER_BAR, MIN_GATE_STEPS,
};
pub use crate::music::{MAX_CHORD_TONES, TICKS_PER_BEAT, TICKS_PER_STEP};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub const MAX_BARS_PER_PATTERN: u16 = 32;
pub const MAX_RATCHET: u8 = 8;
pub const MIN_DUR_TICKS: u32 = 12;
pub const DEFAULT_DUR_TICKS: u32 = 180;
pub const MAX_DUR_TICKS: u32 = (MAX_GATE_STEPS as u32) * TICKS_PER_STEP;
pub const MAX_LOCKS_PER_NOTE: usize = 32;
pub const MAX_PATTERN_TICKS: u32 = (MAX_BARS_PER_PATTERN as u32) * MAX_TICKS_PER_BAR;
pub const MIN_MICRO_PERCENT: i8 = -45;
pub const MAX_MICRO_PERCENT: i8 = 45;
pub const MIN_TUPLET_ACTUAL: u8 = 2;
pub const MAX_TUPLET_ACTUAL: u8 = 16;
pub const MIN_TUPLET_NORMAL: u8 = 1;
pub const MAX_TUPLET_NORMAL: u8 = 16;
const MAX_PATTERN_EVENTS: usize = 4_096;

fn default_one() -> f32 {
    1.0
}
fn default_length_bars() -> u16 {
    1
}
fn default_dur_tick() -> u32 {
    DEFAULT_DUR_TICKS
}
fn default_velocity() -> f32 {
    DEFAULT_VELOCITY
}
fn default_gate() -> f32 {
    DEFAULT_GATE
}
fn default_one_u8() -> u8 {
    1
}

crate::define_choice_enum! {
    /// Phase clock domain driving a [`NotesSpec`] or [`EuclidSpec`] generator.
    #[derive(Default)]
    pub enum PhraseClock [array] {
        #[default]
        Section => ("section", "Section", ["0", "sec"]),
        Song => ("song", "Song", ["1"]),
    }
}

/// Diatonic chord stacking voicing for [`PitchSpec::Degree`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChordVoicing {
    #[default]
    Single,
    Fifth,
    Triad,
    TriadInv1,
    TriadInv2,
    Seventh,
    Ninth,
    Spread,
}

impl ChordVoicing {
    pub const ALL: [Self; 8] = [
        Self::Single,
        Self::Fifth,
        Self::Triad,
        Self::TriadInv1,
        Self::TriadInv2,
        Self::Seventh,
        Self::Ninth,
        Self::Spread,
    ];

    pub const fn degree_offsets(self) -> &'static [i8] {
        match self {
            Self::Single => &[0],
            Self::Fifth => &[0, 4],
            Self::Triad => &[0, 2, 4],
            Self::TriadInv1 => &[2, 4, 7],
            Self::TriadInv2 => &[4, 7, 9],
            Self::Seventh => &[0, 2, 4, 6],
            Self::Ninth => &[0, 2, 4, 6, 8],
            Self::Spread => &[0, 4, 9],
        }
    }

    #[inline]
    pub const fn voice_count(self) -> usize {
        self.degree_offsets().len()
    }
}

/// Unified event pitch representation across percussion triggers, fixed MIDI notes, and scale degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PitchSpec {
    #[default]
    Trigger,
    Midi(u8),
    Degree {
        degree: i8,
        #[serde(default)]
        accidental: i8,
        #[serde(default)]
        octave: i8,
        #[serde(default)]
        chord: ChordVoicing,
    },
}

impl PitchSpec {
    #[inline]
    pub const fn degree(degree: i8) -> Self {
        Self::Degree {
            degree,
            accidental: 0,
            octave: 0,
            chord: ChordVoicing::Single,
        }
    }

    pub fn validate(self) -> Result<()> {
        match self {
            Self::Trigger => Ok(()),
            Self::Midi(note) => {
                ensure!(note <= 127, "MIDI note must be 0..=127, got {note}");
                Ok(())
            }
            Self::Degree {
                degree,
                accidental,
                octave,
                chord,
            } => {
                ensure!(
                    (-64..=64).contains(&degree) && degree != 0,
                    "Scale degree must be nonzero within -64..=64, got {degree}"
                );
                ensure!(
                    (-6..=6).contains(&accidental) && (-5..=5).contains(&octave),
                    "Accidental ({accidental}) or octave ({octave}) out of range"
                );
                ensure!(
                    chord.voice_count() <= MAX_CHORD_TONES,
                    "Chord voicing exceeds {MAX_CHORD_TONES} tones"
                );
                Ok(())
            }
        }
    }
}

/// Rational tuplet subdivision metadata attached to a [`NoteSpan`] (e.g. `3:2` triplets = `320`
/// ticks per beat subdivision, `5:4` quintuplets = `192` ticks per beat subdivision).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TupletGroup {
    /// Number of equal notes packed into the tuplet bracket (`2..=16`, e.g. `3` or `5`).
    pub actual: u8,
    /// Number of normal grid units spanned by the bracket (`1..=16`, e.g. `2` for 3:2, `4` for 5:4).
    pub normal: u8,
    /// Zero-based position of this span inside the tuplet bracket (`0..actual`).
    #[serde(default)]
    pub index: u8,
}

impl TupletGroup {
    #[inline]
    pub const fn new(actual: u8, normal: u8, index: u8) -> Self {
        Self {
            actual,
            normal,
            index,
        }
    }

    #[inline]
    pub const fn duplet(index: u8) -> Self {
        Self::new(2, 3, index)
    }

    #[inline]
    pub const fn triplet(index: u8) -> Self {
        Self::new(3, 2, index)
    }

    #[inline]
    pub const fn quintuplet(index: u8) -> Self {
        Self::new(5, 4, index)
    }

    /// Exact integer tick duration of one tuplet slot when `span_ticks` divides evenly by `actual`.
    #[inline]
    pub const fn slot_ticks(self, span_ticks: u32) -> Option<u32> {
        let a = self.actual as u32;
        if a == 0 || !span_ticks.is_multiple_of(a) {
            return None;
        }
        Some(span_ticks / a)
    }

    pub fn validate(self) -> Result<()> {
        ensure!(
            (MIN_TUPLET_ACTUAL..=MAX_TUPLET_ACTUAL).contains(&self.actual),
            "TupletGroup actual must be {MIN_TUPLET_ACTUAL}..={MAX_TUPLET_ACTUAL}, got {}",
            self.actual
        );
        ensure!(
            (MIN_TUPLET_NORMAL..=MAX_TUPLET_NORMAL).contains(&self.normal),
            "TupletGroup normal must be {MIN_TUPLET_NORMAL}..={MAX_TUPLET_NORMAL}, got {}",
            self.normal
        );
        ensure!(
            self.index < self.actual,
            "TupletGroup index ({}) must be < actual ({})",
            self.index,
            self.actual
        );
        Ok(())
    }
}

/// Authored rational `960 PPQ` note, polyphonic chord, tuplet, or trigger span inside [`NotesSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteSpan {
    /// Exact rational onset in `960 PPQ` ticks from the start of the pattern.
    pub start_tick: u32,
    /// Exact rational duration in `960 PPQ` ticks (`MIN_DUR_TICKS..=MAX_DUR_TICKS`).
    #[serde(default = "default_dur_tick")]
    pub dur_tick: u32,
    /// Simultaneous pitches (`1..=MAX_CHORD_TONES`) supporting triggers, MIDI, scale degrees, and chords.
    pub notes: Vec<PitchSpec>,
    #[serde(default = "default_velocity")]
    pub velocity: f32,
    #[serde(default = "default_one")]
    pub probability: f32,
    #[serde(default = "default_one_u8")]
    pub ratchet: u8,
    #[serde(default)]
    pub slide: bool,
    /// When `true`, ties seamlessly into an immediately contiguous span at `start_tick + dur_tick`
    /// carrying matching pitches without retriggering.
    #[serde(default)]
    pub tie_next: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuplet_group: Option<TupletGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<StepCondition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<(ParamTarget, f32)>,
}

impl NoteSpan {
    /// Construct a single-pitch span at exact rational `(start_tick, dur_tick)`.
    pub fn new(start_tick: u32, dur_tick: u32, pitch: PitchSpec) -> Self {
        Self {
            start_tick,
            dur_tick,
            notes: vec![pitch],
            velocity: DEFAULT_VELOCITY,
            probability: 1.0,
            ratchet: 1,
            slide: false,
            tie_next: false,
            tuplet_group: None,
            condition: None,
            locks: Vec::new(),
        }
    }

    /// Construct a polyphonic chord span at exact rational `(start_tick, dur_tick)`.
    pub fn chord(start_tick: u32, dur_tick: u32, notes: Vec<PitchSpec>) -> Self {
        Self {
            start_tick,
            dur_tick,
            notes,
            velocity: DEFAULT_VELOCITY,
            probability: 1.0,
            ratchet: 1,
            slide: false,
            tie_next: false,
            tuplet_group: None,
            condition: None,
            locks: Vec::new(),
        }
    }

    /// Construct a single-pitch span quantized onto 16th-note step index `step` (`step * 240` ticks)
    /// with default gate (`DEFAULT_DUR_TICKS = 180` = 0.75 steps).
    pub fn at_step(step: u16, pitch: PitchSpec) -> Self {
        Self::new(u32::from(step) * TICKS_PER_STEP, DEFAULT_DUR_TICKS, pitch)
    }

    #[inline]
    pub fn with_gate_steps(mut self, gate_steps: f32) -> Self {
        self.dur_tick = steps_to_ticks(f64::from(gate_steps)).clamp(MIN_DUR_TICKS, MAX_DUR_TICKS);
        self
    }

    #[inline]
    pub fn with_velocity(mut self, velocity: f32) -> Self {
        self.velocity = velocity;
        self
    }

    #[inline]
    pub fn with_tuplet(mut self, group: TupletGroup) -> Self {
        self.tuplet_group = Some(group);
        self
    }

    #[inline]
    pub fn with_condition(mut self, condition: StepCondition) -> Self {
        self.condition = Some(condition);
        self
    }

    #[inline]
    pub fn with_tie(mut self, tie_next: bool) -> Self {
        self.tie_next = tie_next;
        self
    }

    #[inline]
    pub fn primary_pitch(&self) -> PitchSpec {
        self.notes.first().copied().unwrap_or(PitchSpec::Trigger)
    }

    /// Replace the primary pitch slot (`notes[0]`), preserving any additional chord tones.
    #[inline]
    pub fn set_primary_pitch(&mut self, pitch: PitchSpec) {
        if let Some(first) = self.notes.first_mut() {
            *first = pitch;
        } else {
            self.notes.push(pitch);
        }
    }

    /// Nearest 16th-note step slot index for step-oriented authoring views.
    #[inline]
    pub const fn step_index(&self) -> u16 {
        (self.start_tick / TICKS_PER_STEP) as u16
    }

    /// Sub-step micro-timing offset percentage (`0..=99` within the current 16th-note slot,
    /// or signed `-45..=+45` relative to nearest step for compact UI readouts).
    #[inline]
    pub const fn micro_percent(&self) -> i8 {
        let rem = (self.start_tick % TICKS_PER_STEP) as i32;
        let pct = (rem * 100 + (TICKS_PER_STEP as i32 / 2)) / (TICKS_PER_STEP as i32);
        if pct > 50 {
            (pct - 100) as i8
        } else {
            pct as i8
        }
    }

    /// Shift `start_tick` by signed micro-timing percentage (`MIN_MICRO_PERCENT..=MAX_MICRO_PERCENT`)
    /// relative to the current step anchor, clamped to `[0, max_start_tick - 1]`.
    #[inline]
    pub fn set_micro_percent(&mut self, micro: i8, max_start_tick: u32) {
        let anchor_step = ((self.start_tick + (TICKS_PER_STEP / 2)) / TICKS_PER_STEP) as i64;
        let clamped_micro = i64::from(micro.clamp(MIN_MICRO_PERCENT, MAX_MICRO_PERCENT));
        let delta_ticks = (clamped_micro * i64::from(TICKS_PER_STEP) + 50) / 100;
        let next = (anchor_step * i64::from(TICKS_PER_STEP) + delta_ticks)
            .clamp(0, i64::from(max_start_tick.saturating_sub(1)));
        self.start_tick = next as u32;
    }

    /// Duration converted to continuous 16th-note steps.
    #[inline]
    pub const fn gate_steps(&self) -> f32 {
        ticks_to_steps_f32(self.dur_tick)
    }

    /// Update `dur_tick` from a continuous 16th-note gate length (clamped to `[MIN_DUR_TICKS, MAX_DUR_TICKS]`).
    #[inline]
    pub fn set_gate_steps(&mut self, gate: f32) {
        let clamped = gate.clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
        self.dur_tick = steps_to_ticks(f64::from(clamped)).clamp(MIN_DUR_TICKS, MAX_DUR_TICKS);
    }

    /// Validate all invariants of this note span against an upper tick bound `max_start_tick`.
    pub fn validate(&self, max_start_tick: u32) -> Result<()> {
        ensure!(
            !self.notes.is_empty() && self.notes.len() <= MAX_CHORD_TONES,
            "NoteSpan at tick {} must contain 1..={MAX_CHORD_TONES} pitches, got {}",
            self.start_tick,
            self.notes.len()
        );
        let mut total_voices = 0usize;
        for &pitch in &self.notes {
            pitch.validate()?;
            total_voices = total_voices.saturating_add(match pitch {
                PitchSpec::Degree { chord, .. } => chord.voice_count(),
                PitchSpec::Midi(_) | PitchSpec::Trigger => 1,
            });
        }
        ensure!(
            total_voices <= MAX_CHORD_TONES,
            "NoteSpan at tick {} expands to {total_voices} voices (max {MAX_CHORD_TONES})",
            self.start_tick
        );
        if let Some(tg) = self.tuplet_group {
            tg.validate()?;
        }
        if let Some(cond) = self.condition {
            cond.validate()?;
        }
        ensure!(
            self.start_tick < max_start_tick
                && (MIN_DUR_TICKS..=MAX_DUR_TICKS).contains(&self.dur_tick)
                && self.velocity.is_finite()
                && (0.0..=1.0).contains(&self.velocity)
                && self.probability.is_finite()
                && (0.0..=1.0).contains(&self.probability)
                && (1..=MAX_RATCHET).contains(&self.ratchet)
                && self.locks.len() <= MAX_LOCKS_PER_NOTE
                && self
                    .locks
                    .iter()
                    .all(|&(_, x)| x.is_finite() && (0.0..=1.0).contains(&x)),
            "NoteSpan fields out of bounds at tick {}",
            self.start_tick
        );
        Ok(())
    }
}

/// Rational `960 PPQ` meter-aware note, polyphonic chord, tuplet, and trigger phrase generator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotesSpec {
    #[serde(default = "default_length_bars")]
    pub length_bars: u16,
    #[serde(default)]
    pub clock: PhraseClock,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<NoteSpan>,
}

impl Default for NotesSpec {
    fn default() -> Self {
        Self {
            length_bars: 1,
            clock: PhraseClock::Section,
            events: Vec::new(),
        }
    }
}

impl NotesSpec {
    pub const PARAM_LENGTH_BARS: ParamId = ParamId(0);
    pub const PARAM_CLOCK: ParamId = ParamId(1);

    /// Dynamic rational tick span of this phrase under `time_signature`:
    /// `length_bars * time_signature.ticks_per_bar()`.
    #[inline]
    pub const fn total_ticks(&self, time_signature: TimeSignature) -> u32 {
        let bars = if self.length_bars == 0 {
            1
        } else {
            self.length_bars as u32
        };
        bars.saturating_mul(time_signature.ticks_per_bar())
    }

    /// Dynamic length of this phrase in 16th-note steps under `time_signature`.
    #[inline]
    pub const fn total_steps(&self, time_signature: TimeSignature) -> u16 {
        let bars = if self.length_bars == 0 {
            1
        } else {
            self.length_bars
        };
        bars.saturating_mul(time_signature.steps_per_bar() as u16)
    }
}

param_table!(
    NOTES_SPECS = [
        (
            0,
            N,
            "Bars",
            lin(1.0, MAX_BARS_PER_PATTERN as f32, 1.0, "bars"),
            0.0,
            Structural
        ),
        (
            1,
            C,
            "Clock",
            ValueScale::Choice(<PhraseClock as ChoiceEnum>::LABELS),
            0.0,
            Structural
        ),
    ]
);

impl NodeSpec for NotesSpec {
    fn kind_label(&self) -> &'static str {
        "Notes"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        NOTES_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(f32::from(self.length_bars)),
            1 => Some(self.clock.to_index() as f32),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => {
                self.length_bars = v.round().clamp(1.0, MAX_BARS_PER_PATTERN as f32) as u16;
                let max_ticks = u32::from(self.length_bars).saturating_mul(MAX_TICKS_PER_BAR);
                self.events.retain(|ev| ev.start_tick < max_ticks);
            }
            1 => self.clock = PhraseClock::from_index(v.round().max(0.0) as usize),
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        ensure!(
            (1..=MAX_BARS_PER_PATTERN).contains(&self.length_bars)
                && self.events.len() <= MAX_PATTERN_EVENTS,
            "Notes phrase length_bars ({}) or event count ({}) out of bounds",
            self.length_bars,
            self.events.len()
        );
        let max_ticks = u32::from(self.length_bars).saturating_mul(MAX_TICKS_PER_BAR);
        for ev in &self.events {
            ev.validate(max_ticks)?;
        }
        Ok(())
    }
}

/// Bjorklund / Bresenham Euclidean rhythm & note generator.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EuclidSpec {
    pub pulses: u8,
    pub steps: u8,
    #[serde(default)]
    pub rotate: i8,
    #[serde(default)]
    pub pitch: PitchSpec,
    #[serde(default = "default_velocity")]
    pub velocity: f32,
    #[serde(default)]
    pub accent: f32,
    #[serde(default = "default_gate")]
    pub gate: f32,
    #[serde(default)]
    pub clock: PhraseClock,
}

impl Default for EuclidSpec {
    fn default() -> Self {
        Self {
            pulses: 4,
            steps: 16,
            rotate: 0,
            pitch: PitchSpec::Trigger,
            velocity: DEFAULT_VELOCITY,
            accent: 0.0,
            gate: 0.5,
            clock: PhraseClock::Section,
        }
    }
}

impl EuclidSpec {
    pub const PARAM_PULSES: ParamId = ParamId(0);
    pub const PARAM_STEPS: ParamId = ParamId(1);
    pub const PARAM_ROTATE: ParamId = ParamId(2);
    pub const PARAM_VELOCITY: ParamId = ParamId(3);
    pub const PARAM_ACCENT: ParamId = ParamId(4);
    pub const PARAM_GATE: ParamId = ParamId(5);
    pub const PARAM_PITCH_MODE: ParamId = ParamId(6);
    pub const PARAM_PITCH_VALUE: ParamId = ParamId(7);
    pub const PARAM_CLOCK: ParamId = ParamId(8);

    #[inline]
    pub fn hit(&self, step: i64) -> bool {
        euclidean_hit(
            u16::from(self.pulses),
            u16::from(self.steps),
            i16::from(self.rotate),
            step,
        )
    }
}

param_table!(
    EUCLID_SPECS = [
        (
            0,
            P,
            "Pulses",
            lin(0.0, 64.0, 1.0, ""),
            4.0 / 64.0,
            Continuous
        ),
        (
            1,
            S,
            "Steps",
            lin(1.0, 64.0, 1.0, "steps"),
            15.0 / 63.0,
            Structural
        ),
        (
            2,
            R,
            "Rotate",
            lin(-64.0, 64.0, 1.0, "steps"),
            0.5,
            Continuous
        ),
        (3, V, "Velocity", PCT, DEFAULT_VELOCITY, Continuous),
        (4, A, "Accent", PCT, 0.0, Continuous),
        (
            5,
            G,
            "Gate",
            lin(MIN_GATE_STEPS, MAX_GATE_STEPS, 0.05, "steps"),
            (0.5 - MIN_GATE_STEPS) / (MAX_GATE_STEPS - MIN_GATE_STEPS),
            Continuous
        ),
        (
            6,
            M,
            "Pitch Mode",
            ValueScale::Choice(&["Trigger", "MIDI", "Degree"]),
            0.0,
            OnTrigger
        ),
        (
            7,
            N,
            "Pitch Note",
            lin(0.0, 127.0, 1.0, ""),
            60.0 / 127.0,
            OnTrigger
        ),
        (
            8,
            C,
            "Clock",
            ValueScale::Choice(<PhraseClock as ChoiceEnum>::LABELS),
            0.0,
            Structural
        ),
    ]
);

impl NodeSpec for EuclidSpec {
    fn kind_label(&self) -> &'static str {
        "Euclidean"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        EUCLID_SPECS
    }

    fn read_native_param(&self, id: u16) -> Option<f32> {
        match id {
            0 => Some(f32::from(self.pulses)),
            1 => Some(f32::from(self.steps)),
            2 => Some(f32::from(self.rotate)),
            3 => Some(self.velocity),
            4 => Some(self.accent),
            5 => Some(self.gate),
            6 => Some(match self.pitch {
                PitchSpec::Trigger => 0.0,
                PitchSpec::Midi(_) => 1.0,
                PitchSpec::Degree { .. } => 2.0,
            }),
            7 => Some(match self.pitch {
                PitchSpec::Trigger => 60.0,
                PitchSpec::Midi(m) => f32::from(m),
                PitchSpec::Degree { degree, .. } => {
                    f32::from((60 + i16::from(degree)).clamp(0, 127) as u8)
                }
            }),
            8 => Some(self.clock.to_index() as f32),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => self.pulses = (v.round().max(0.0) as u8).min(self.steps),
            1 => {
                self.steps = v.round().clamp(1.0, 64.0) as u8;
                self.pulses = self.pulses.min(self.steps);
            }
            2 => self.rotate = v.round().clamp(-64.0, 64.0) as i8,
            3 => self.velocity = v,
            4 => self.accent = v,
            5 => self.gate = v,
            6 => {
                let idx = v.round().max(0.0) as usize;
                self.pitch = match idx {
                    1 => match self.pitch {
                        PitchSpec::Midi(m) => PitchSpec::Midi(m),
                        _ => PitchSpec::Midi(60),
                    },
                    2 => match self.pitch {
                        d @ PitchSpec::Degree { .. } => d,
                        _ => PitchSpec::degree(1),
                    },
                    _ => PitchSpec::Trigger,
                };
            }
            7 => {
                let n = v.round().clamp(0.0, 127.0) as u8;
                self.pitch = match self.pitch {
                    PitchSpec::Degree {
                        accidental,
                        octave,
                        chord,
                        ..
                    } => {
                        let raw = i16::from(n) - 60;
                        let deg = if raw == 0 { 1 } else { raw.clamp(-64, 64) } as i8;
                        PitchSpec::Degree {
                            degree: deg,
                            accidental,
                            octave,
                            chord,
                        }
                    }
                    PitchSpec::Midi(_) | PitchSpec::Trigger => PitchSpec::Midi(n),
                };
            }
            8 => self.clock = PhraseClock::from_index(v.round().max(0.0) as usize),
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        self.pitch.validate()?;
        ensure!(
            (1..=64).contains(&self.steps)
                && self.pulses <= self.steps
                && (-64..=64).contains(&self.rotate)
                && self.velocity.is_finite()
                && (0.0..=1.0).contains(&self.velocity)
                && self.accent.is_finite()
                && (0.0..=1.0).contains(&self.accent)
                && self.gate.is_finite()
                && (MIN_GATE_STEPS..=MAX_GATE_STEPS).contains(&self.gate),
            "Euclidean generator parameters out of bounds (pulses={}, steps={}, rotate={})",
            self.pulses,
            self.steps,
            self.rotate
        );
        Ok(())
    }
}
