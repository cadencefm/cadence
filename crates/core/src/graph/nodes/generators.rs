//! Discrete musical event pattern & Euclidean generators (`NotesSpec`, `EuclidSpec`,
//! `NoteSpan`, `PitchSpec`, `ChordVoicing`).

use super::{lin, param_table, NodeSpec, PCT};
use crate::graph::ids::{ParamId, ParamTarget};
use crate::graph::params::{ParamSpec, ValueScale};
use crate::music::{euclidean_hit, DEFAULT_GATE, DEFAULT_VELOCITY, MAX_GATE_STEPS, MIN_GATE_STEPS};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub const MAX_STEPS_PER_PATTERN: u16 = 512;
pub const MAX_CHORD_TONES: usize = 8;
pub const MAX_RATCHET: u8 = 8;
const MAX_PATTERN_EVENTS: usize = 4_096;

fn default_one() -> f32 {
    1.0
}
fn default_step_div() -> u8 {
    4
}
fn default_length_steps() -> u16 {
    16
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

/// Authored note, chord, or trigger span inside [`NotesSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteSpan {
    pub step: u16,
    #[serde(default)]
    pub micro: i8,
    #[serde(default = "default_gate")]
    pub gate: f32,
    #[serde(default)]
    pub pitch: PitchSpec,
    #[serde(default = "default_velocity")]
    pub velocity: f32,
    #[serde(default = "default_one")]
    pub probability: f32,
    #[serde(default = "default_one_u8")]
    pub ratchet: u8,
    #[serde(default)]
    pub slide: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<(ParamTarget, f32)>,
}

impl NoteSpan {
    pub fn new(step: u16, pitch: PitchSpec) -> Self {
        Self {
            step,
            micro: 0,
            gate: DEFAULT_GATE,
            pitch,
            velocity: DEFAULT_VELOCITY,
            probability: 1.0,
            ratchet: 1,
            slide: false,
            locks: Vec::new(),
        }
    }
}

/// Step-based note/chord/trigger pattern generator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotesSpec {
    #[serde(default = "default_length_steps")]
    pub length_steps: u16,
    #[serde(default = "default_step_div")]
    pub step_div: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<NoteSpan>,
}

impl Default for NotesSpec {
    fn default() -> Self {
        Self {
            length_steps: 16,
            step_div: 4,
            events: Vec::new(),
        }
    }
}

param_table!(
    NOTES_SPECS = [
        (
            0,
            N,
            "Length",
            lin(1.0, MAX_STEPS_PER_PATTERN as f32, 1.0, "steps"),
            15.0 / 511.0,
            Structural
        ),
        (
            1,
            D,
            "Step Div",
            lin(1.0, 16.0, 1.0, "/beat"),
            3.0 / 15.0,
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
            0 => Some(f32::from(self.length_steps)),
            1 => Some(f32::from(self.step_div)),
            _ => None,
        }
    }

    fn write_denorm_param(&mut self, id: u16, v: f32) -> bool {
        match id {
            0 => {
                self.length_steps = v.round().clamp(1.0, MAX_STEPS_PER_PATTERN as f32) as u16;
                self.events.retain(|ev| ev.step < self.length_steps);
            }
            1 => self.step_div = v.round().clamp(1.0, 16.0) as u8,
            _ => return false,
        }
        true
    }

    fn validate_spec(&self) -> Result<()> {
        ensure!(
            (1..=MAX_STEPS_PER_PATTERN).contains(&self.length_steps)
                && (1..=16).contains(&self.step_div)
                && self.events.len() <= MAX_PATTERN_EVENTS,
            "Notes pattern length ({}), step_div ({}), or event count ({}) out of bounds",
            self.length_steps,
            self.step_div,
            self.events.len()
        );
        for ev in &self.events {
            ev.pitch.validate()?;
            ensure!(
                ev.step < self.length_steps
                    && (-45..=45).contains(&ev.micro)
                    && ev.gate.is_finite()
                    && (MIN_GATE_STEPS..=MAX_GATE_STEPS).contains(&ev.gate)
                    && ev.velocity.is_finite()
                    && (0.0..=1.0).contains(&ev.velocity)
                    && ev.probability.is_finite()
                    && (0.0..=1.0).contains(&ev.probability)
                    && (1..=MAX_RATCHET).contains(&ev.ratchet)
                    && ev.locks.len() <= 32
                    && ev
                        .locks
                        .iter()
                        .all(|&(_, x)| x.is_finite() && (0.0..=1.0).contains(&x)),
                "NoteSpan fields out of bounds at step {}",
                ev.step
            );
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
        }
    }
}

impl EuclidSpec {
    pub const PARAM_PITCH_MODE: ParamId = ParamId(6);
    pub const PARAM_PITCH_VALUE: ParamId = ParamId(7);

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
