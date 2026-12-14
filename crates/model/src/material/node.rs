//! A node of the material graph: something that yields notes, a rhythm or a curve, either
//! written out or made from other nodes.

use super::kind::{Sides, ValueUnit};
use super::transform::{lcm, NodeParam, Transform, Unfit};
use cadence_id::NodeId;
use cadence_music::curve::ValueMode;
use cadence_music::event::{validate_note_event, NoteEvent, StepChange};
use cadence_music::tempo::MAX_SONG_STEPS;
use cadence_notation::name::Name;
use cadence_sound::param::ParamError;
use std::collections::HashSet;

/// The most steps a written-out node has.
pub const MAX_LITERAL_STEPS: u32 = 1024;

/// What a node is called, when it has a name.
pub type NodeName = Name<120>;

/// One point of a curve: the step it is at and its value there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValuePoint {
    pub step: u32,
    pub value: f32,
}

/// What a node is made of.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// Notes written out over `length_steps` steps.
    Notes {
        length_steps: u32,
        events: Vec<NoteEvent>,
    },
    /// Hits and rests written out, one a step.
    Rhythm { steps: Vec<bool> },
    /// A curve through points, held or ramped between them, over `period` steps.
    Values {
        unit: ValueUnit,
        period: u32,
        mode: ValueMode,
        points: Vec<ValuePoint>,
    },
    /// A curve of values drawn between `min` and `max`, the same every time for one seed.
    SeededValues {
        unit: ValueUnit,
        period: u32,
        seed: u64,
        min: f32,
        max: f32,
    },
    /// `pulses` hits spread as evenly as they go over `steps` steps, turned by `rotation`.
    Euclidean {
        pulses: u16,
        steps: u16,
        rotation: i16,
    },
    /// A transform of a main input and its side inputs.
    Apply {
        transform: Transform,
        bypassed: bool,
        main: NodeId,
        sides: Vec<NodeId>,
    },
    /// The notes of `base` with some steps replaced.
    Variation {
        base: NodeId,
        changes: Vec<StepChange>,
    },
}

/// What is wrong with a node's own definition, whatever the rest of the graph holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Malformed {
    /// A length or a period outside `1..=most`.
    Length { most: u32 },
    /// A note at or past the end of its node, or one whose pitch cannot be played.
    Note { step: u32 },
    /// A curve with no points, more points than steps, or points out of order or past
    /// its period.
    Points,
    /// A curve holding a value its unit does not allow.
    Value { unit: ValueUnit, value: f32 },
    /// A degree curve that ramps. Degrees are held.
    DegreesRamp,
    /// A seeded curve whose least value is above its greatest.
    SeedRange,
    /// More pulses than steps.
    Pulses,
    /// A transform with a setting that is not allowed.
    Setting(Unfit),
    /// A transform given a number of side inputs it does not take.
    SideCount { sides: Sides },
    /// A transform switched off that may not be.
    Bypassed,
    /// A variation that changes one step twice.
    RepeatedStep { step: u32 },
}

impl Body {
    /// The first thing wrong with this definition on its own.
    pub fn malformed(&self) -> Option<Malformed> {
        let length = |length: u32, most: u32| {
            (!(1..=most).contains(&length)).then_some(Malformed::Length { most })
        };
        let unplayable = |events: &[NoteEvent]| {
            events
                .iter()
                .find(|event| validate_note_event(event).is_err())
                .map(|event| Malformed::Note { step: event.step })
        };
        match self {
            Self::Notes {
                length_steps,
                events,
            } => length(*length_steps, MAX_LITERAL_STEPS)
                .or_else(|| {
                    let outside = events.iter().find(|event| event.step >= *length_steps)?;
                    Some(Malformed::Note { step: outside.step })
                })
                .or_else(|| unplayable(events)),
            Self::Rhythm { steps } => length(steps.len() as u32, MAX_LITERAL_STEPS),
            Self::Values {
                unit,
                period,
                mode,
                points,
            } => length(*period, MAX_SONG_STEPS as u32).or_else(|| {
                let in_order = points.windows(2).all(|pair| pair[0].step < pair[1].step);
                let inside = points.last().is_some_and(|last| last.step < *period);
                if !in_order || !inside || points.len() > *period as usize {
                    return Some(Malformed::Points);
                }
                if *mode == ValueMode::Ramp && *unit == ValueUnit::Degrees {
                    return Some(Malformed::DegreesRamp);
                }
                let bad = points.iter().find(|point| !unit.holds(point.value))?;
                Some(Malformed::Value {
                    unit: *unit,
                    value: bad.value,
                })
            }),
            Self::SeededValues {
                unit,
                period,
                min,
                max,
                ..
            } => length(*period, MAX_SONG_STEPS as u32).or_else(|| {
                if let Some(&value) = [min, max].into_iter().find(|value| !unit.holds(**value)) {
                    return Some(Malformed::Value { unit: *unit, value });
                }
                (min > max).then_some(Malformed::SeedRange)
            }),
            Self::Euclidean { pulses, steps, .. } => length(u32::from(*steps), MAX_LITERAL_STEPS)
                .or_else(|| (pulses > steps).then_some(Malformed::Pulses)),
            Self::Apply {
                transform,
                bypassed,
                sides,
                ..
            } => {
                let kind = transform.kind();
                if *bypassed && !kind.bypassable() {
                    return Some(Malformed::Bypassed);
                }
                if !kind.sides().takes(sides.len()) {
                    return Some(Malformed::SideCount {
                        sides: kind.sides(),
                    });
                }
                transform.unfit().map(Malformed::Setting)
            }
            Self::Variation { changes, .. } => {
                let mut seen = HashSet::with_capacity(changes.len());
                changes
                    .iter()
                    .find(|change| !seen.insert(change.step))
                    .map(|change| Malformed::RepeatedStep { step: change.step })
                    .or_else(|| changes.iter().find_map(|change| unplayable(&change.events)))
            }
        }
    }

    /// The nodes this one reads: its main input, then its side inputs in order.
    pub fn inputs(&self) -> impl Iterator<Item = NodeId> + '_ {
        let (main, sides): (Option<NodeId>, &[NodeId]) = match self {
            Self::Apply { main, sides, .. } => (Some(*main), sides),
            Self::Variation { base, .. } => (Some(*base), &[]),
            Self::Notes { .. }
            | Self::Rhythm { .. }
            | Self::Values { .. }
            | Self::SeededValues { .. }
            | Self::Euclidean { .. } => (None, &[]),
        };
        main.into_iter().chain(sides.iter().copied())
    }

    /// Whether this node is written out or generated, reading no other node.
    pub fn is_source(&self) -> bool {
        self.inputs().next().is_none()
    }

    /// Whether this is a transform that is switched off.
    pub fn is_bypassed(&self) -> bool {
        matches!(self, Self::Apply { bypassed: true, .. })
    }

    /// The same definition reading other nodes: each input is replaced by what `to`
    /// gives for it.
    pub fn reading(mut self, mut to: impl FnMut(NodeId) -> NodeId) -> Self {
        match &mut self {
            Self::Apply { main, sides, .. } => {
                *main = to(*main);
                sides.iter_mut().for_each(|side| *side = to(*side));
            }
            Self::Variation { base, .. } => *base = to(*base),
            Self::Notes { .. }
            | Self::Rhythm { .. }
            | Self::Values { .. }
            | Self::SeededValues { .. }
            | Self::Euclidean { .. } => {}
        }
        self
    }

    /// How many times a node goes round before notes that sound only on some turns have
    /// all had theirs.
    pub(super) fn turns<'a>(events: impl Iterator<Item = &'a NoteEvent>) -> Option<u64> {
        events
            .map(|event| u64::from(event.condition.every()))
            .try_fold(1, lcm)
    }
}

/// A node: an identity, a name if it has one, and a definition that is well formed.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    id: NodeId,
    name: Option<NodeName>,
    body: Body,
}

impl Node {
    /// A node, when its definition is well formed.
    pub fn new(id: NodeId, name: Option<NodeName>, body: Body) -> Result<Self, Malformed> {
        match body.malformed() {
            Some(wrong) => Err(wrong),
            None => Ok(Self { id, name, body }),
        }
    }

    pub fn id(&self) -> NodeId {
        self.id
    }

    pub fn name(&self) -> Option<&NodeName> {
        self.name.as_ref()
    }

    pub fn body(&self) -> &Body {
        &self.body
    }

    pub fn into_body(self) -> Body {
        self.body
    }

    pub fn rename(&mut self, name: Option<NodeName>) {
        self.name = name;
    }

    /// Gives the node another definition, when that one is well formed.
    pub fn redefine(&mut self, body: Body) -> Result<(), Malformed> {
        match body.malformed() {
            Some(wrong) => Err(wrong),
            None => {
                self.body = body;
                Ok(())
            }
        }
    }

    /// The transform this node applies, when it applies one.
    pub fn transform(&self) -> Option<&Transform> {
        match &self.body {
            Body::Apply { transform, .. } => Some(transform),
            _ => None,
        }
    }

    /// The value of one of its transform's settings.
    pub fn param(&self, param: NodeParam) -> Option<f32> {
        self.transform()?.param(param)
    }

    /// Sets one of its transform's settings.
    pub fn set_param(&mut self, param: NodeParam, value: f32) -> Result<(), ParamError> {
        match &mut self.body {
            Body::Apply { transform, .. } => transform.set_param(param, value),
            _ => Err(ParamError::Absent),
        }
    }

    /// Switches its transform off or on. A node that is not a transform, or whose
    /// transform may not be switched off, refuses.
    pub fn set_bypassed(&mut self, bypassed: bool) -> Result<(), Malformed> {
        match &mut self.body {
            Body::Apply {
                transform,
                bypassed: now,
                ..
            } if transform.kind().bypassable() => {
                *now = bypassed;
                Ok(())
            }
            _ => Err(Malformed::Bypassed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;
    use cadence_notation::name;

    const A: NodeId = id!(NodeId(1));
    const B: NodeId = id!(NodeId(2));

    fn notes(length_steps: u32, steps: &[u32]) -> Body {
        Body::Notes {
            length_steps,
            events: steps
                .iter()
                .map(|&step| NoteEvent::degree(step, 0))
                .collect(),
        }
    }

    fn curve(unit: ValueUnit, mode: ValueMode, points: &[(u32, f32)]) -> Body {
        Body::Values {
            unit,
            period: 16,
            mode,
            points: points
                .iter()
                .map(|&(step, value)| ValuePoint { step, value })
                .collect(),
        }
    }

    fn apply(transform: Transform, bypassed: bool, sides: &[NodeId]) -> Body {
        Body::Apply {
            transform,
            bypassed,
            main: A,
            sides: sides.to_vec(),
        }
    }

    #[test]
    fn a_written_out_node_keeps_inside_its_length() {
        assert_eq!(notes(16, &[0, 15]).malformed(), None);
        assert_eq!(
            notes(16, &[16]).malformed(),
            Some(Malformed::Note { step: 16 })
        );
        let most = MAX_LITERAL_STEPS;
        assert_eq!(notes(0, &[]).malformed(), Some(Malformed::Length { most }));
        assert_eq!(
            notes(most + 1, &[]).malformed(),
            Some(Malformed::Length { most })
        );
        assert_eq!(
            Body::Rhythm { steps: Vec::new() }.malformed(),
            Some(Malformed::Length { most })
        );
        assert_eq!(
            Body::Rhythm {
                steps: vec![true, false]
            }
            .malformed(),
            None
        );
        let euclid = |pulses, steps| Body::Euclidean {
            pulses,
            steps,
            rotation: 0,
        };
        assert_eq!(euclid(3, 8).malformed(), None);
        assert_eq!(euclid(9, 8).malformed(), Some(Malformed::Pulses));
        assert_eq!(euclid(0, 0).malformed(), Some(Malformed::Length { most }));
    }

    #[test]
    fn a_curve_has_ordered_points_of_its_unit_inside_its_period() {
        let (degrees, share) = (ValueUnit::Degrees, ValueUnit::Normalized);
        let (hold, ramp) = (ValueMode::Hold, ValueMode::Ramp);
        assert_eq!(curve(share, ramp, &[(0, 0.0), (8, 1.0)]).malformed(), None);
        assert_eq!(
            curve(degrees, hold, &[(0, 0.0), (8, 4.0)]).malformed(),
            None
        );
        assert_eq!(curve(share, hold, &[]).malformed(), Some(Malformed::Points));
        assert_eq!(
            curve(share, hold, &[(8, 0.0), (8, 1.0)]).malformed(),
            Some(Malformed::Points)
        );
        assert_eq!(
            curve(share, hold, &[(16, 0.0)]).malformed(),
            Some(Malformed::Points)
        );
        assert_eq!(
            curve(degrees, ramp, &[(0, 0.0)]).malformed(),
            Some(Malformed::DegreesRamp)
        );
        assert_eq!(
            curve(share, hold, &[(0, 1.5)]).malformed(),
            Some(Malformed::Value {
                unit: share,
                value: 1.5
            })
        );
        let seeded = |min, max| Body::SeededValues {
            unit: share,
            period: 8,
            seed: 1,
            min,
            max,
        };
        assert_eq!(seeded(0.2, 0.8).malformed(), None);
        assert_eq!(seeded(0.8, 0.2).malformed(), Some(Malformed::SeedRange));
        assert_eq!(
            seeded(0.2, 2.0).malformed(),
            Some(Malformed::Value {
                unit: share,
                value: 2.0
            })
        );
    }

    #[test]
    fn a_transform_is_given_the_sides_it_takes_and_settings_it_allows() {
        assert_eq!(apply(Transform::Mask, false, &[B]).malformed(), None);
        assert!(matches!(
            apply(Transform::Mask, false, &[]).malformed(),
            Some(Malformed::SideCount { .. })
        ));
        assert!(matches!(
            apply(Transform::Reverse, false, &[B]).malformed(),
            Some(Malformed::SideCount { .. })
        ));
        assert_eq!(apply(Transform::Reverse, true, &[]).malformed(), None);
        assert_eq!(
            apply(Transform::Concat, true, &[B]).malformed(),
            Some(Malformed::Bypassed)
        );
        assert!(matches!(
            apply(Transform::Ratchet { count: 9 }, false, &[]).malformed(),
            Some(Malformed::Setting(Unfit::Setting {
                param: NodeParam::RatchetCount,
                ..
            }))
        ));
    }

    #[test]
    fn a_node_is_well_formed_or_is_not_made_and_stays_so() {
        assert!(Node::new(A, None, notes(16, &[16])).is_err());
        let mut node = Node::new(
            B,
            Some(name!("Lift")),
            apply(Transform::Transpose { semitones: 0 }, false, &[]),
        )
        .unwrap();
        assert_eq!(node.name().map(NodeName::as_str), Some("Lift"));
        assert_eq!(node.set_param(NodeParam::Transpose, 12.0), Ok(()));
        assert_eq!(node.param(NodeParam::Transpose), Some(12.0));
        assert!(node.set_param(NodeParam::Transpose, 200.0).is_err());
        assert_eq!(
            node.set_param(NodeParam::SwingAmount, 0.1),
            Err(ParamError::Absent)
        );
        assert_eq!(node.set_bypassed(true), Ok(()));
        assert!(node.body().is_bypassed());
        assert!(node.redefine(apply(Transform::Stack, true, &[])).is_err());
        assert!(node.body().is_bypassed());
        assert_eq!(node.body().inputs().collect::<Vec<_>>(), [A]);

        let mut source = Node::new(A, None, notes(16, &[0])).unwrap();
        assert!(source.body().is_source());
        assert_eq!(source.set_bypassed(true), Err(Malformed::Bypassed));
        assert_eq!(
            source.set_param(NodeParam::Transpose, 1.0),
            Err(ParamError::Absent)
        );

        let moved = node.into_body().reading(|_| B);
        assert_eq!(moved.inputs().collect::<Vec<_>>(), [B]);
    }

    #[test]
    fn a_variation_changes_each_step_once() {
        let variation = |steps: &[u32]| Body::Variation {
            base: A,
            changes: steps.iter().map(|&step| StepChange::rest(step)).collect(),
        };
        assert_eq!(variation(&[0, 4]).malformed(), None);
        assert_eq!(
            variation(&[4, 4]).malformed(),
            Some(Malformed::RepeatedStep { step: 4 })
        );
    }
}
