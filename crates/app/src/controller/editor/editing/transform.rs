//! Plan a material transformation against an immutable project. Only the
//! session coordinates the resulting replacement or graph insertion.
use crate::{
    Id, Node, NodeBody, NodeType, NoteEvent, PatternQuickTransform, Pitch, Project, TransformOp,
    ValuePoint, ValueUnit,
};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::material::MAX_LITERAL_STEPS;
use cadence_core::music::{MAX_DEGREE, MIN_DEGREE};

const OCTAVE: i16 = 12;

pub(in crate::controller) enum Change {
    Replace { node: Node, label: String },
    Wrap(TransformOp),
}

/// A writable literal with its own time axis. Derived stages stay connected
/// to their sources and can instead receive a new transform at the output.
enum Literal<'a> {
    Notes {
        length_steps: &'a mut u32,
        events: &'a mut Vec<NoteEvent>,
    },
    Rhythm {
        steps: &'a mut Vec<bool>,
    },
    Values {
        period: &'a mut u32,
        points: &'a mut Vec<ValuePoint>,
        unit: ValueUnit,
    },
}

impl<'a> TryFrom<&'a mut NodeBody> for Literal<'a> {
    type Error = anyhow::Error;
    fn try_from(body: &'a mut NodeBody) -> Result<Self> {
        Ok(match body {
            NodeBody::Notes {
                length_steps,
                events,
            } => Self::Notes {
                length_steps,
                events,
            },
            NodeBody::Rhythm { steps } => Self::Rhythm { steps },
            NodeBody::Values {
                period,
                points,
                unit,
                ..
            } => Self::Values {
                period,
                points,
                unit: *unit,
            },
            NodeBody::Apply { .. }
            | NodeBody::Variation { .. }
            | NodeBody::Euclidean { .. }
            | NodeBody::SeededValues { .. } => {
                bail!("Quick transform requires literal notes, rhythm or values")
            }
        })
    }
}

impl PatternQuickTransform {
    pub(crate) fn resized_length(self, old: usize) -> Result<(&'static str, usize)> {
        match self {
            Self::DoubleLength => {
                ensure!(
                    old <= MAX_LITERAL_STEPS / 2,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                Ok(("Doubled", old * 2))
            }
            Self::HalveLength => {
                ensure!(old > 1, "A pattern needs at least one step");
                Ok(("Halved", old / 2))
            }
            _ => bail!("Choose a length transform"),
        }
    }

    pub(in crate::controller) fn prepare(
        self,
        project: &Project,
        id: Id,
        (root, scale): (u8, &[i8]),
    ) -> Result<Change> {
        let source = project.node(id).context("Pattern node missing")?;
        if let Self::Transpose(semitones) = self {
            if !matches!(source.body, NodeBody::Notes { .. })
                && project.node_type(id)? == NodeType::Notes
            {
                return Ok(Change::Wrap(TransformOp::Transpose {
                    semitones: semitones.into(),
                }));
            }
        }
        let mut node = source.clone();
        let literal = Literal::try_from(&mut node.body)?;
        let name = source.display_name();
        let label = match self {
            Self::Transpose(semitones) => {
                let Literal::Notes { events, .. } = literal else {
                    bail!("Transpose requires note material")
                };
                let shift = i16::from(semitones);
                map_pitches(events, |p| match p {
                    Pitch::Midi(_) => p.nudged(shift, false),
                    // Spelling and accidentals survive octave moves, even outside MIDI range.
                    Pitch::Degree { .. } if shift % OCTAVE == 0 => {
                        p.shifted_degrees(shift / OCTAVE * scale.len() as i16)
                    }
                    Pitch::Degree { .. } => p.transposed(i32::from(shift), root, scale),
                });
                format!("Transposed '{name}' {semitones:+} st")
            }
            Self::Reverse => {
                match literal {
                    Literal::Notes {
                        length_steps,
                        events,
                    } => {
                        for event in events.iter_mut() {
                            event.step = *length_steps - 1 - event.step;
                        }
                        events.sort_by(|a, b| {
                            a.step
                                .cmp(&b.step)
                                .then_with(|| a.offset().total_cmp(&b.offset()))
                        });
                    }
                    Literal::Rhythm { steps } => steps.reverse(),
                    Literal::Values { period, points, .. } => {
                        for point in points.iter_mut() {
                            point.step = *period - 1 - point.step;
                        }
                        points.sort_by_key(|p| p.step);
                    }
                }
                format!("Reversed '{name}'")
            }
            Self::Invert => {
                match literal {
                    Literal::Notes { events, .. } => {
                        if let Some(pivot) = events.first().map(|e| e.pitch) {
                            map_pitches(events, |pitch| match (pitch, pivot) {
                                (
                                    Pitch::Degree { degree, accidental },
                                    Pitch::Degree { degree: center, .. },
                                ) => Pitch::Degree {
                                    degree: (2 * center - degree).clamp(MIN_DEGREE, MAX_DEGREE),
                                    accidental: -accidental,
                                },
                                _ => {
                                    let mirrored = 2 * i16::from(pivot.midi(root, scale))
                                        - i16::from(pitch.midi(root, scale));
                                    Pitch::Midi(mirrored.clamp(0, 127) as u8)
                                }
                            })
                        }
                    }
                    Literal::Rhythm { steps } => steps.iter_mut().for_each(|hit| *hit = !*hit),
                    Literal::Values { points, unit, .. } => {
                        for point in points {
                            point.value = match unit {
                                ValueUnit::Normalized => 1.0 - point.value,
                                ValueUnit::Degrees => -point.value,
                            }
                        }
                    }
                }
                format!("Inverted '{name}'")
            }
            Self::DoubleLength | Self::HalveLength => {
                let old = project.editor_period(id)?;
                let (verb, len) = self.resized_length(old)?;
                match literal {
                    Literal::Rhythm { steps } => {
                        if len > old {
                            steps.extend_from_within(..)
                        } else {
                            steps.truncate(len)
                        }
                    }
                    Literal::Notes {
                        length_steps,
                        events,
                    } => resize_points(length_steps, events, len as u32, |e| &mut e.step),
                    Literal::Values { period, points, .. } => {
                        resize_points(period, points, len as u32, |p| &mut p.step);
                        if points.is_empty() {
                            points.push(ValuePoint {
                                step: 0,
                                value: 0.0,
                            })
                        }
                    }
                }
                format!("{verb} '{name}' to {len} steps")
            }
        };
        Ok(Change::Replace { node, label })
    }
}

fn map_pitches(events: &mut [NoteEvent], map: impl Fn(Pitch) -> Pitch) {
    for event in events {
        event.pitch = map(event.pitch);
        for tone in event.chord_tones_mut() {
            tone.pitch = map(tone.pitch);
        }
    }
}

fn resize_points<T: Clone>(
    period: &mut u32,
    points: &mut Vec<T>,
    length: u32,
    step: impl Fn(&mut T) -> &mut u32,
) {
    if length > *period {
        let count = points.len();
        points.extend_from_within(..);
        for item in &mut points[count..] {
            *step(item) += *period;
        }
    } else {
        points.retain_mut(|item| *step(item) < length);
    }
    *period = length;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    #[test]
    fn doubling_then_halving_preserves_literal_data_and_undo() {
        for body in [
            NodeBody::Notes {
                length_steps: 3,
                events: vec![NoteEvent::degree(2, 1).with_offset(0.5).unwrap()],
            },
            NodeBody::Rhythm {
                steps: vec![true, false, true],
            },
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                mode: crate::ValueMode::Hold,
                period: 3,
                points: vec![ValuePoint {
                    step: 0,
                    value: -3.0,
                }],
            },
        ] {
            let mut app = App::new_in_memory(Project::empty(), "motif.json".into()).unwrap();
            app.author(crate::MaterialEdit::CreateNode {
                name: Some("Motif".into()),
                body: body.clone(),
            })
            .unwrap();
            let node = app.editor().workspace().selection().node().unwrap();
            crate::pointer::choose_petal(
                &mut app,
                crate::RadialTarget::PatternStep {
                    node_id: node,
                    step: 0,
                },
                |cmd| {
                    matches!(
                        cmd,
                        crate::RadialCommand::PatternTransform {
                            op: PatternQuickTransform::DoubleLength,
                            ..
                        }
                    )
                },
            );
            assert_eq!(app.document().project().node_period(node).unwrap(), 6);
            app.view(crate::Cursor::Step(5)).unwrap();
            crate::pointer::choose_petal(
                &mut app,
                crate::RadialTarget::PatternStep {
                    node_id: node,
                    step: 5,
                },
                |cmd| {
                    matches!(
                        cmd,
                        crate::RadialCommand::PatternTransform {
                            op: PatternQuickTransform::HalveLength,
                            ..
                        }
                    )
                },
            );
            assert_eq!(app.editor().workspace().material_position().step(), 2);
            assert_eq!(app.document().project().node(node).unwrap().body, body);
            app.author(crate::HistoryStep::Undo).unwrap();
            assert_eq!(app.document().project().node_period(node).unwrap(), 6);
        }
    }
}
