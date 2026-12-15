//! Notes as a project file writes them: the steps that are written, each with its
//! notes.

use crate::place::{a, At};
use cadence_model::store::{Fault, Kind, Why};
use cadence_music::note::{
    Note, NoteGate, Offset, Probability, Retrigger, StepCondition, Tone, Tones, Velocity, Written,
};
use cadence_music::pitch::{Degree, Pitch};
use cadence_notation::note::MidiNote;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// One written step. With no notes it is a rest, written over what would sound there.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StepDto {
    step: u32,
    notes: Vec<NoteDto>,
}

/// One note. What it leaves out is what a note is when nothing is said: on its step,
/// on every turn, certain, struck once.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteDto {
    tones: Vec<ToneDto>,
    #[serde(default, skip_serializing_if = "is_zero")]
    offset: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    condition: Option<ConditionDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    probability: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retrigger: Option<u8>,
}

/// One tone of a note. Its pitch is named one way: as a degree of the scale, raised or
/// lowered by an accidental or by none, or as a key of the keyboard.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToneDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    degree: Option<i16>,
    #[serde(default, skip_serializing_if = "is_natural")]
    accidental: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<u8>,
    velocity: f32,
    gate: f32,
}

/// The turns a note sounds on: the `turn`-th of every `every`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionDto {
    turn: u8,
    every: u8,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_natural(accidental: &i8) -> bool {
    *accidental == 0
}

/// What is written, step by step.
pub(crate) fn write(written: &Written) -> Vec<StepDto> {
    let step = |(step, notes): (u32, &[Note])| StepDto {
        step,
        notes: notes.iter().map(NoteDto::from).collect(),
    };
    written.steps().map(step).collect()
}

/// The notes the steps of a file write. A step written twice is a fault.
pub(crate) fn read(steps: &[StepDto], at: &At<'_>) -> Result<Written, Fault> {
    let mut read = at.each(steps, |written, at| {
        let notes = at.key("notes");
        Ok((written.step, notes.each(&written.notes, NoteDto::read)?))
    })?;
    let mut written = HashSet::with_capacity(read.len());
    if let Some(twice) = read.iter().position(|(step, _)| !written.insert(*step)) {
        return Err(at.index(twice).fault(Why::Twice));
    }
    // Written in the order of their steps, each goes after all the others.
    read.sort_unstable_by_key(|(step, _)| *step);
    let steps = read.iter().map(|(step, notes)| (*step, notes.as_slice()));
    Ok(steps.collect())
}

impl From<&Note> for NoteDto {
    fn from(note: &Note) -> Self {
        let Note {
            tones,
            offset,
            condition,
            probability,
            retrigger,
        } = note;
        let condition = (!condition.is_always()).then(|| ConditionDto {
            turn: condition.turn(),
            every: condition.every(),
        });
        Self {
            tones: tones.iter().map(ToneDto::from).collect(),
            offset: offset.get(),
            condition,
            probability: (!probability.is_certain()).then(|| probability.get()),
            retrigger: (*retrigger != Retrigger::ONCE).then(|| retrigger.count()),
        }
    }
}

impl NoteDto {
    fn read(&self, at: &At<'_>) -> Result<Note, Fault> {
        let tones = at.key("tones");
        let read = tones.each(&self.tones, ToneDto::read)?;
        let condition = match &self.condition {
            Some(written) => {
                let condition = StepCondition::new(written.turn, written.every);
                a(Kind::Condition, condition, &at.key("condition"))?
            }
            None => StepCondition::ALWAYS,
        };
        let probability = match self.probability {
            Some(written) => {
                let probability = Probability::new(written);
                a(Kind::Probability, probability, &at.key("probability"))?
            }
            None => Probability::CERTAIN,
        };
        let retrigger = match self.retrigger {
            Some(written) => a(
                Kind::Retrigger,
                Retrigger::new(written),
                &at.key("retrigger"),
            )?,
            None => Retrigger::ONCE,
        };
        Ok(Note {
            offset: a(Kind::Offset, Offset::new(self.offset), &at.key("offset"))?,
            tones: a(Kind::Tones, Tones::new(&read), &tones)?,
            condition,
            probability,
            retrigger,
        })
    }
}

impl From<&Tone> for ToneDto {
    fn from(tone: &Tone) -> Self {
        let Tone {
            pitch,
            velocity,
            gate,
        } = *tone;
        let (degree, accidental, key) = match pitch {
            Pitch::Degree(degree) => (Some(degree.number()), degree.accidental(), None),
            Pitch::Midi(key) => (None, 0, Some(key.get())),
        };
        Self {
            degree,
            accidental,
            key,
            velocity: velocity.as_f32(),
            gate: gate.as_f32(),
        }
    }
}

impl ToneDto {
    fn read(&self, at: &At<'_>) -> Result<Tone, Fault> {
        let pitch = match (self.degree, self.key, self.accidental) {
            (Some(number), None, accidental) => {
                Pitch::Degree(a(Kind::Degree, Degree::new(number, accidental), at)?)
            }
            (None, Some(key), 0) => Pitch::Midi(a(Kind::Key, MidiNote::new(key), &at.key("key"))?),
            _ => return Err(at.fault(Kind::Pitch)),
        };
        Ok(Tone {
            pitch,
            velocity: velocity(self.velocity, &at.key("velocity"))?,
            gate: gate(self.gate, &at.key("gate"))?,
        })
    }
}

/// How hard a note is played, when the number is one.
pub(crate) fn velocity(written: f32, at: &At<'_>) -> Result<Velocity, Fault> {
    a(Kind::Velocity, Velocity::new(written), at)
}

/// How long a note is held, when the number is one.
pub(crate) fn gate(written: f32, at: &At<'_>) -> Result<NoteGate, Fault> {
    a(Kind::Gate, NoteGate::new(written), at)
}
