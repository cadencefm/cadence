//! A node of the material graph: something that yields notes, a rhythm or a curve, either
//! written out or made from other nodes.

use super::kind::{Side, Sides, ValueUnit};
use super::transform::{lcm, NodeParam, Transform, Unfit};
use cadence_id::NodeId;
use cadence_music::curve::{self, Point, ValueMode};
use cadence_music::event::{validate_note_event, NoteEvent, StepChange};
use cadence_music::tempo::MAX_SONG_STEPS;
use cadence_notation::name::Name;
use cadence_sound::param::ParamError;
use std::collections::HashSet;

/// The most steps a written-out node has.
pub const MAX_LITERAL_STEPS: u32 = 1024;

/// What a node is called, when it has a name.
pub type NodeName = Name<120>;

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
        points: Vec<Point>,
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
    /// The most steps a definition of this kind is written over. None for a transform
    /// and a variation, which are as long as what they read.
    pub fn longest(&self) -> Option<u32> {
        match self {
            Self::Notes { .. } | Self::Rhythm { .. } | Self::Euclidean { .. } => {
                Some(MAX_LITERAL_STEPS)
            }
            Self::Values { .. } | Self::SeededValues { .. } => Some(MAX_SONG_STEPS as u32),
            Self::Apply { .. } | Self::Variation { .. } => None,
        }
    }

    /// The first thing wrong with this definition on its own.
    pub fn malformed(&self) -> Option<Malformed> {
        let length = |length: u32| {
            let most = self.longest()?;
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
            } => length(*length_steps)
                .or_else(|| {
                    let outside = events.iter().find(|event| event.step >= *length_steps)?;
                    Some(Malformed::Note { step: outside.step })
                })
                .or_else(|| unplayable(events)),
            Self::Rhythm { steps } => length(steps.len() as u32),
            Self::Values {
                unit,
                period,
                mode,
                points,
            } => length(*period).or_else(|| {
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
            } => length(*period).or_else(|| {
                if let Some(&value) = [min, max].into_iter().find(|value| !unit.holds(**value)) {
                    return Some(Malformed::Value { unit: *unit, value });
                }
                (min > max).then_some(Malformed::SeedRange)
            }),
            Self::Euclidean { pulses, steps, .. } => {
                length(u32::from(*steps)).or_else(|| (pulses > steps).then_some(Malformed::Pulses))
            }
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

    /// The node this one is a stage after: its main input.
    pub fn main(&self) -> Option<NodeId> {
        self.inputs().next()
    }

    /// Whether this node is written out or generated, reading no other node.
    pub fn is_source(&self) -> bool {
        self.inputs().next().is_none()
    }

    /// Whether this is a transform that is switched off.
    pub fn is_bypassed(&self) -> bool {
        matches!(self, Self::Apply { bypassed: true, .. })
    }

    /// The nodes this one reads, in the same order, to have it read others.
    fn inputs_mut(&mut self) -> impl Iterator<Item = &mut NodeId> + '_ {
        let (main, sides): (Option<&mut NodeId>, &mut [NodeId]) = match self {
            Self::Apply { main, sides, .. } => (Some(main), sides),
            Self::Variation { base, .. } => (Some(base), &mut []),
            Self::Notes { .. }
            | Self::Rhythm { .. }
            | Self::Values { .. }
            | Self::SeededValues { .. }
            | Self::Euclidean { .. } => (None, &mut []),
        };
        main.into_iter().chain(sides.iter_mut())
    }

    /// The same definition reading other nodes: each input is replaced by what `to`
    /// gives for it.
    pub fn reading(mut self, mut to: impl FnMut(NodeId) -> NodeId) -> Self {
        self.inputs_mut().for_each(|input| *input = to(*input));
        self
    }

    /// The inputs whose notes, hits or values this node passes on, changed or not: the
    /// main input of a transform that yields what it is given, with any sides that are
    /// of the same kind, and what a variation varies. A transform switched off passes on
    /// its main input alone.
    pub fn carried(&self) -> impl Iterator<Item = NodeId> + '_ {
        let (main, sides): (Option<NodeId>, &[NodeId]) = match self {
            Self::Apply {
                transform,
                bypassed,
                main,
                sides,
            } => {
                let kind = transform.kind();
                let alike = !*bypassed && kind.sides().each == Side::Same;
                let main = (*bypassed || kind.passes_on()).then_some(*main);
                (main, if alike { sides } else { &[] })
            }
            Self::Variation { base, .. } => (Some(*base), &[]),
            Self::Notes { .. }
            | Self::Rhythm { .. }
            | Self::Values { .. }
            | Self::SeededValues { .. }
            | Self::Euclidean { .. } => (None, &[]),
        };
        main.into_iter().chain(sides.iter().copied())
    }

    /// Whether none of these notes is left to chance.
    pub(super) fn certain<'a>(mut events: impl Iterator<Item = &'a NoteEvent>) -> bool {
        events.all(|event| event.probability() >= 1.0)
    }

    /// How many times a node goes round before notes that sound only on some turns have
    /// all had theirs.
    pub(super) fn turns<'a>(events: impl Iterator<Item = &'a NoteEvent>) -> Option<u64> {
        events
            .map(|event| u64::from(event.condition.every()))
            .try_fold(1, lcm)
    }
}

/// One change to a node.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Gives the node a name, or takes its name away.
    Rename(Option<NodeName>),
    /// Gives the node another definition.
    Redefine(Body),
    /// Switches the node's transform off or on.
    Bypass(bool),
    /// Sets one setting of the node's transform.
    Set { param: NodeParam, value: f32 },
    /// Has written-out notes, a rhythm, a curve or a generated rhythm be so many steps
    /// long. What lay past the new end is gone; a curve left with no point keeps the
    /// value it read at its first step.
    Resize(u32),
    /// Writes the notes of one step of written-out notes, in place of the ones there.
    Notes { step: u32, events: Vec<NoteEvent> },
    /// Writes a hit or a rest at one step of a rhythm.
    Hit { step: u32, on: bool },
    /// Writes the point of a curve at a step, or takes the point there away.
    Point { step: u32, value: Option<f32> },
    /// Has a variation replace one step of what it varies, or with `None` leave that
    /// step as it is. Replaced by no notes, the step rests.
    Vary {
        step: u32,
        events: Option<Vec<NoteEvent>>,
    },
}

/// Why a node did not take a change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// The change is for a node made of something else: a note for a rhythm, a length
    /// for a transform.
    NotThat,
    /// A step at or past the node's end.
    PastEnd { step: u32 },
    /// The definition the node would have is malformed.
    Malformed(Malformed),
    /// The node has no such setting, or the setting refuses the value.
    Param(ParamError),
}

impl From<Malformed> for Refused {
    fn from(malformed: Malformed) -> Self {
        Self::Malformed(malformed)
    }
}

impl From<ParamError> for Refused {
    fn from(error: ParamError) -> Self {
        Self::Param(error)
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

    /// A copy of this node under another identity and name.
    pub fn copy_as(&self, id: NodeId, name: Option<NodeName>) -> Self {
        let body = self.body.clone();
        Self { id, name, body }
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

    /// Reads `to` wherever it read `from`.
    pub(super) fn read_instead(&mut self, from: NodeId, to: NodeId) {
        let inputs = self.body.inputs_mut();
        inputs
            .filter(|input| **input == from)
            .for_each(|input| *input = to);
    }

    /// Writes these notes at one step of written-out notes, in place of the ones there.
    /// Each is written at that step, whatever step it carries.
    pub fn write_notes(&mut self, step: u32, events: Vec<NoteEvent>) -> Result<(), Refused> {
        let Body::Notes {
            length_steps,
            events: held,
        } = &self.body
        else {
            return Err(Refused::NotThat);
        };
        if step >= *length_steps {
            return Err(Refused::PastEnd { step });
        }
        let elsewhere = held.iter().filter(|event| event.step != step).cloned();
        let here = events.into_iter().map(|mut event| {
            event.step = step;
            event
        });
        let mut events: Vec<_> = elsewhere.chain(here).collect();
        events.sort_by(|a, b| {
            let by_step = a.step.cmp(&b.step);
            by_step.then_with(|| a.offset().total_cmp(&b.offset()))
        });
        let length_steps = *length_steps;
        Ok(self.redefine(Body::Notes {
            length_steps,
            events,
        })?)
    }

    /// Writes a hit or a rest at one step of a rhythm.
    pub fn write_hit(&mut self, step: u32, on: bool) -> Result<(), Refused> {
        let Body::Rhythm { steps } = &mut self.body else {
            return Err(Refused::NotThat);
        };
        let held = steps.get_mut(step as usize);
        *held.ok_or(Refused::PastEnd { step })? = on;
        Ok(())
    }

    /// Writes the point of a curve at a step, or with `None` takes the point there
    /// away. A curve keeps a point.
    pub fn write_point(&mut self, step: u32, value: Option<f32>) -> Result<(), Refused> {
        let Body::Values {
            unit,
            period,
            mode,
            points,
        } = &self.body
        else {
            return Err(Refused::NotThat);
        };
        if step >= *period {
            return Err(Refused::PastEnd { step });
        }
        let elsewhere = points.iter().filter(|point| point.step != step);
        let mut points: Vec<_> = elsewhere.copied().collect();
        if let Some(value) = value {
            let at = points.partition_point(|point| point.step < step);
            points.insert(at, Point { step, value });
        }
        let (unit, period, mode) = (*unit, *period, *mode);
        Ok(self.redefine(Body::Values {
            unit,
            period,
            mode,
            points,
        })?)
    }

    /// Has the node be `length` steps long. Notes and points past the new end are gone,
    /// and a curve left with none keeps the value it read at its first step. A rhythm
    /// grows by rests; a generated one keeps as many pulses as fit and turns no further
    /// than its length. A transform and a variation are as long as what they read.
    pub fn resize(&mut self, length: u32) -> Result<(), Refused> {
        let most = self.body.longest().ok_or(Refused::NotThat)?;
        if !(1..=most).contains(&length) {
            return Err(Malformed::Length { most }.into());
        }
        let resized = match &self.body {
            Body::Notes { events, .. } => {
                let inside = events.iter().filter(|event| event.step < length);
                Body::Notes {
                    length_steps: length,
                    events: inside.cloned().collect(),
                }
            }
            Body::Rhythm { steps } => {
                let mut steps = steps.clone();
                steps.resize(length as usize, false);
                Body::Rhythm { steps }
            }
            Body::Values {
                unit,
                period,
                mode,
                points,
            } => {
                let inside = points.iter().filter(|point| point.step < length);
                let mut inside: Vec<_> = inside.copied().collect();
                if inside.is_empty() {
                    let at_start = curve::value_at(*period, *mode, points, 0.0);
                    inside.extend(at_start.map(|value| Point { step: 0, value }));
                }
                Body::Values {
                    unit: *unit,
                    period: length,
                    mode: *mode,
                    points: inside,
                }
            }
            Body::SeededValues {
                unit,
                seed,
                min,
                max,
                ..
            } => Body::SeededValues {
                unit: *unit,
                period: length,
                seed: *seed,
                min: *min,
                max: *max,
            },
            Body::Euclidean {
                pulses, rotation, ..
            } => {
                // No longer than `MAX_LITERAL_STEPS`, so its length is a `u16` and one
                // less is an `i16`.
                let steps = length as u16;
                let furthest = (steps - 1) as i16;
                Body::Euclidean {
                    pulses: (*pulses).min(steps),
                    steps,
                    rotation: (*rotation).clamp(-furthest, furthest),
                }
            }
            Body::Apply { .. } | Body::Variation { .. } => return Err(Refused::NotThat),
        };
        Ok(self.redefine(resized)?)
    }

    /// Has a variation replace one step of what it varies with these notes, or with
    /// `None` leave that step as it is. Each note is written at that step. Whether the
    /// step is one of what it varies is for the graph to say.
    pub fn vary(&mut self, step: u32, events: Option<Vec<NoteEvent>>) -> Result<(), Refused> {
        let Body::Variation { base, changes } = &self.body else {
            return Err(Refused::NotThat);
        };
        let (base, mut changes) = (*base, changes.clone());
        StepChange::write(&mut changes, step, events);
        Ok(self.redefine(Body::Variation { base, changes })?)
    }

    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::Rename(name) => self.rename(name),
            Edit::Redefine(body) => self.redefine(body)?,
            Edit::Bypass(bypassed) => self.set_bypassed(bypassed)?,
            Edit::Set { param, value } => self.set_param(param, value)?,
            Edit::Resize(length) => self.resize(length)?,
            Edit::Notes { step, events } => self.write_notes(step, events)?,
            Edit::Hit { step, on } => self.write_hit(step, on)?,
            Edit::Point { step, value } => self.write_point(step, value)?,
            Edit::Vary { step, events } => self.vary(step, events)?,
        }
        Ok(())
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
                .map(|&(step, value)| Point { step, value })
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
    fn notes_a_hit_and_a_point_are_written_at_a_step_inside_the_node() {
        let made = |body: Body| Node::new(A, None, body).unwrap();
        let steps = |node: &Node| match node.body() {
            Body::Notes { events, .. } => events.iter().map(|event| event.step).collect(),
            _ => Vec::new(),
        };

        // Notes replace the ones at their step, are written there whatever step they
        // carry, and are kept in step order.
        let mut written = made(notes(8, &[0, 4]));
        let chord = vec![NoteEvent::degree(7, 2), NoteEvent::degree(7, 4)];
        assert_eq!(written.write_notes(2, chord), Ok(()));
        assert_eq!(steps(&written), [0, 2, 2, 4]);
        assert_eq!(
            written.write_notes(2, vec![NoteEvent::degree(2, 6)]),
            Ok(())
        );
        assert_eq!(steps(&written), [0, 2, 4]);
        assert_eq!(written.write_notes(0, Vec::new()), Ok(()));
        assert_eq!(steps(&written), [2, 4]);
        let before = written.clone();
        assert_eq!(
            written.write_notes(8, Vec::new()),
            Err(Refused::PastEnd { step: 8 })
        );
        assert_eq!(written.write_hit(0, true), Err(Refused::NotThat));
        assert_eq!(written.write_point(0, Some(0.5)), Err(Refused::NotThat));
        assert_eq!(written.vary(0, None), Err(Refused::NotThat));
        assert_eq!(written, before);

        let mut rhythm = made(Body::Rhythm {
            steps: vec![false; 4],
        });
        assert_eq!(rhythm.write_hit(3, true), Ok(()));
        assert_eq!(
            rhythm.body(),
            &Body::Rhythm {
                steps: vec![false, false, false, true]
            }
        );
        assert_eq!(rhythm.write_hit(4, true), Err(Refused::PastEnd { step: 4 }));
        assert_eq!(rhythm.write_notes(0, Vec::new()), Err(Refused::NotThat));

        // A point replaces the one at its step. A curve keeps a point, and its values
        // are its unit's.
        let share = ValueUnit::Normalized;
        let mut line = made(curve(share, ValueMode::Ramp, &[(0, 0.0), (8, 1.0)]));
        assert_eq!(line.write_point(4, Some(0.5)), Ok(()));
        assert_eq!(line.write_point(8, Some(0.75)), Ok(()));
        let now = curve(share, ValueMode::Ramp, &[(0, 0.0), (4, 0.5), (8, 0.75)]);
        assert_eq!(line.body(), &now);
        assert_eq!(line.write_point(4, None), Ok(()));
        assert_eq!(line.write_point(8, None), Ok(()));
        assert_eq!(
            line.write_point(0, None),
            Err(Refused::Malformed(Malformed::Points))
        );
        let loud = Malformed::Value {
            unit: share,
            value: 1.5,
        };
        assert_eq!(
            line.write_point(2, Some(1.5)),
            Err(Refused::Malformed(loud))
        );
        assert_eq!(
            line.write_point(16, Some(0.5)),
            Err(Refused::PastEnd { step: 16 })
        );
        assert_eq!(line.body(), &curve(share, ValueMode::Ramp, &[(0, 0.0)]));
    }

    #[test]
    fn a_node_that_is_written_out_or_generated_is_as_long_as_it_is_made() {
        let made = |body: Body| Node::new(A, None, body).unwrap();
        let most = MAX_LITERAL_STEPS;

        let mut written = made(notes(16, &[0, 7, 8, 15]));
        assert_eq!(written.resize(8), Ok(()));
        assert_eq!(written.body(), &notes(8, &[0, 7]));
        assert_eq!(written.resize(32), Ok(()));
        assert_eq!(written.body(), &notes(32, &[0, 7]));
        for length in [0, most + 1] {
            let refused = Refused::Malformed(Malformed::Length { most });
            assert_eq!(written.resize(length), Err(refused));
        }

        let mut rhythm = made(Body::Rhythm {
            steps: vec![true, true, true],
        });
        assert_eq!(rhythm.resize(5), Ok(()));
        assert_eq!(rhythm.resize(4), Ok(()));
        assert_eq!(
            rhythm.body(),
            &Body::Rhythm {
                steps: vec![true, true, true, false]
            }
        );

        // A curve cut short of all its points keeps what it read at its first step:
        // held, the last point come round; ramped, the way from the last to the first.
        let share = ValueUnit::Normalized;
        let cut = |mode| {
            let mut line = made(curve(share, mode, &[(4, 0.0), (12, 1.0)]));
            line.resize(4).map(|()| line.into_body())
        };
        let at_start = |mode, value| Body::Values {
            unit: share,
            period: 4,
            mode,
            points: vec![Point { step: 0, value }],
        };
        assert_eq!(cut(ValueMode::Hold), Ok(at_start(ValueMode::Hold, 1.0)));
        assert_eq!(cut(ValueMode::Ramp), Ok(at_start(ValueMode::Ramp, 0.5)));
        let mut line = made(curve(share, ValueMode::Hold, &[(4, 0.0), (12, 1.0)]));
        assert_eq!(line.resize(MAX_SONG_STEPS as u32), Ok(()));
        let longest = Malformed::Length {
            most: MAX_SONG_STEPS as u32,
        };
        assert_eq!(
            line.resize(MAX_SONG_STEPS as u32 + 1),
            Err(Refused::Malformed(longest))
        );

        // A generated rhythm keeps the pulses that fit, and turns no further than it
        // is long.
        let euclid = |pulses, steps, rotation| Body::Euclidean {
            pulses,
            steps,
            rotation,
        };
        let mut turned = made(euclid(5, 8, -7));
        assert_eq!(turned.resize(4), Ok(()));
        assert_eq!(turned.body(), &euclid(4, 4, -3));
        assert_eq!(turned.resize(1), Ok(()));
        assert_eq!(turned.body(), &euclid(1, 1, 0));
        assert_eq!(turned.resize(16), Ok(()));
        assert_eq!(turned.body(), &euclid(1, 16, 0));

        let mut seeded = made(Body::SeededValues {
            unit: share,
            period: 8,
            seed: 3,
            min: 0.0,
            max: 1.0,
        });
        assert_eq!(seeded.resize(12), Ok(()));
        assert!(matches!(
            seeded.body(),
            Body::SeededValues {
                period: 12,
                seed: 3,
                ..
            }
        ));

        // A transform and a variation are as long as what they read.
        let mut reversed = made(apply(Transform::Reverse, false, &[]));
        assert_eq!(reversed.resize(8), Err(Refused::NotThat));
        assert_eq!(reversed.body().longest(), None);
    }

    #[test]
    fn a_change_is_made_or_refused_as_the_operation_it_names_is() {
        let mut node = Node::new(
            B,
            None,
            apply(Transform::Transpose { semitones: 0 }, false, &[]),
        )
        .unwrap();
        assert_eq!(node.apply(Edit::Rename(Some(name!("Lift")))), Ok(()));
        assert_eq!(node.apply(Edit::Bypass(true)), Ok(()));
        let up = Edit::Set {
            param: NodeParam::Transpose,
            value: 7.0,
        };
        assert_eq!(node.apply(up), Ok(()));
        assert_eq!(
            (node.name(), node.body().is_bypassed()),
            (Some(&name!("Lift")), true)
        );
        assert_eq!(node.param(NodeParam::Transpose), Some(7.0));
        let swing = Edit::Set {
            param: NodeParam::SwingAmount,
            value: 0.1,
        };
        assert_eq!(node.apply(swing), Err(Refused::Param(ParamError::Absent)));
        assert_eq!(node.apply(Edit::Resize(8)), Err(Refused::NotThat));
        let stacked = Edit::Redefine(apply(Transform::Stack, true, &[]));
        assert!(matches!(node.apply(stacked), Err(Refused::Malformed(_))));
        assert!(node.body().is_bypassed());

        let copy = node.copy_as(A, None);
        assert_eq!((copy.id(), copy.name()), (A, None));
        assert_eq!(copy.body(), node.body());
        assert_eq!(copy.body().main(), Some(A));

        assert_eq!(node.apply(Edit::Redefine(notes(4, &[0]))), Ok(()));
        assert_eq!(
            node.apply(Edit::Bypass(true)),
            Err(Refused::Malformed(Malformed::Bypassed))
        );
        assert_eq!(node.apply(Edit::Resize(8)), Ok(()));
        let note = Edit::Notes {
            step: 6,
            events: vec![NoteEvent::degree(0, 3)],
        };
        assert_eq!(node.apply(note), Ok(()));
        assert_eq!(
            node.body(),
            &Body::Notes {
                length_steps: 8,
                events: vec![NoteEvent::degree(0, 0), NoteEvent::degree(6, 3)],
            }
        );
        assert_eq!(node.body().main(), None);

        let mut rhythm = Node::new(
            A,
            None,
            Body::Rhythm {
                steps: vec![false; 2],
            },
        )
        .unwrap();
        assert_eq!(rhythm.apply(Edit::Hit { step: 1, on: true }), Ok(()));
        assert_eq!(
            rhythm.body(),
            &Body::Rhythm {
                steps: vec![false, true]
            }
        );
        let mut line = Node::new(
            A,
            None,
            curve(ValueUnit::Normalized, ValueMode::Hold, &[(0, 0.0)]),
        )
        .unwrap();
        let point = Edit::Point {
            step: 8,
            value: Some(1.0),
        };
        assert_eq!(line.apply(point), Ok(()));
        let now = curve(
            ValueUnit::Normalized,
            ValueMode::Hold,
            &[(0, 0.0), (8, 1.0)],
        );
        assert_eq!(line.body(), &now);
    }

    #[test]
    fn a_variation_replaces_a_step_or_leaves_it_as_it_is() {
        let variation = |changes: Vec<StepChange>| Body::Variation { base: A, changes };
        let mut varied = Node::new(B, None, variation(vec![StepChange::rest(4)])).unwrap();
        let fill = vec![NoteEvent::degree(0, 2)];
        assert_eq!(
            varied.apply(Edit::Vary {
                step: 2,
                events: Some(fill)
            }),
            Ok(())
        );
        let filled = StepChange::events(2, vec![NoteEvent::degree(2, 2)]);
        assert_eq!(
            varied.body(),
            &variation(vec![filled.clone(), StepChange::rest(4)])
        );
        assert_eq!(varied.vary(4, None), Ok(()));
        assert_eq!(varied.body(), &variation(vec![filled]));
        assert_eq!(varied.vary(2, Some(Vec::new())), Ok(()));
        assert_eq!(varied.body(), &variation(vec![StepChange::rest(2)]));
        assert_eq!(varied.write_notes(2, Vec::new()), Err(Refused::NotThat));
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
