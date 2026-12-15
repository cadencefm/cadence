//! A node of the material graph: something that yields notes, a rhythm or a curve, either
//! written out or made from other nodes.

use super::kind::{Kind, Side, Sides, ValueUnit};
use super::transform::{lcm, NodeParam, Transform, Unfit};
use cadence_id::NodeId;
use cadence_music::curve::{Curve, NotACurve, Point, ValueMode};
use cadence_music::note::{Note, StepCondition, Written};
use cadence_notation::name::Name;
use cadence_sound::param::ParamError;

/// The most steps a written-out node has.
pub const MAX_LITERAL_STEPS: u32 = 1024;

/// What a node is called, when it has a name.
pub type NodeName = Name<120>;

/// What a node is made of.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// Notes written out over `length_steps` steps.
    Notes { length_steps: u32, written: Written },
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
    /// `pulses` hits spread as evenly as they go over `steps` steps, turned by `rotation`
    /// steps, less than a whole turn either way.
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
    /// The notes of `base` with some steps replaced: by the notes written for the step,
    /// or by a rest.
    Variation { base: NodeId, changes: Written },
}

/// What is wrong with a node's own definition, whatever the rest of the graph holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Malformed {
    /// A length or a period outside `1..=most`.
    Length { most: u32 },
    /// Something written at or past the end of its node.
    Note { step: u32 },
    /// A step of written-out notes written as a rest, which is for what is laid over
    /// other notes. A step of a node's own notes with none is not written.
    Rest { step: u32 },
    /// Points that are no curve over the node's period, with the rule they break.
    Points(NotACurve),
    /// A curve holding a value its unit does not allow.
    Value { unit: ValueUnit, value: f32 },
    /// A degree curve that ramps. Degrees are held.
    DegreesRamp,
    /// A seeded curve whose least value is above its greatest.
    SeedRange,
    /// More pulses than steps.
    Pulses,
    /// A rhythm turned a whole turn or more.
    Rotation,
    /// A transform with a setting that is not allowed.
    Setting(Unfit),
    /// A transform given a number of side inputs it does not take.
    SideCount { sides: Sides },
    /// A transform switched off that may not be.
    Bypassed,
}

impl Body {
    /// The most steps a definition of this kind is written over. None for a transform
    /// and a variation, which are as long as what they read.
    pub fn longest(&self) -> Option<u32> {
        match self {
            Self::Notes { .. } => Some(Kind::Notes.longest()),
            Self::Rhythm { .. } | Self::Euclidean { .. } => Some(Kind::Rhythm.longest()),
            Self::Values { unit, .. } | Self::SeededValues { unit, .. } => {
                Some(Kind::Values(*unit).longest())
            }
            Self::Apply { .. } | Self::Variation { .. } => None,
        }
    }

    /// The first thing wrong with this definition on its own.
    pub fn malformed(&self) -> Option<Malformed> {
        let length = |length: u32| {
            let most = self.longest()?;
            (!(1..=most).contains(&length)).then_some(Malformed::Length { most })
        };
        match self {
            Self::Notes {
                length_steps,
                written,
            } => length(*length_steps).or_else(|| {
                let past_end = written.last_step().filter(|last| last >= length_steps);
                let outside = past_end.map(|step| Malformed::Note { step });
                let rest = written.rests().next();
                outside.or(rest.map(|step| Malformed::Rest { step }))
            }),
            Self::Rhythm { steps } => length(steps.len() as u32),
            Self::Values {
                unit,
                period,
                mode,
                points,
            } => length(*period).or_else(|| {
                if let Err(broken) = Curve::new(*period, points) {
                    return Some(Malformed::Points(broken));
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
            Self::Euclidean {
                pulses,
                steps,
                rotation,
            } => length(u32::from(*steps)).or_else(|| {
                if pulses > steps {
                    return Some(Malformed::Pulses);
                }
                (rotation.unsigned_abs() >= *steps).then_some(Malformed::Rotation)
            }),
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
            Self::Variation { .. } => None,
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

    /// The notes it writes of its own: written-out notes, or what a variation writes
    /// over what it varies.
    fn own_notes(&self) -> Option<&Written> {
        match self {
            Self::Notes { written, .. } => Some(written),
            Self::Variation { changes, .. } => Some(changes),
            Self::Rhythm { .. }
            | Self::Values { .. }
            | Self::SeededValues { .. }
            | Self::Euclidean { .. }
            | Self::Apply { .. } => None,
        }
    }
}

/// What a node's own notes say of how it comes round, kept with them as they are
/// written, so that reading the node looks at none of them: how many are left to chance,
/// and how many sound once in every so many turns, for each count of turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Turning {
    by_chance: usize,
    /// The notes that sound once in every so many turns, by that count, from 1 up to
    /// [`StepCondition::MAX_EVERY`]. None is counted at 0, which no note is.
    every: [usize; StepCondition::MAX_EVERY as usize + 1],
}

impl Turning {
    /// What the notes a definition writes of its own say.
    fn of(body: &Body) -> Self {
        let mut turning = Self::default();
        let written = body.own_notes().into_iter();
        turning.write(written.flat_map(|written| written.notes().map(|(_, note)| note)));
        turning
    }

    /// Counts these notes as written.
    fn write<'a>(&mut self, notes: impl IntoIterator<Item = &'a Note>) {
        for note in notes {
            looked_at();
            self.every[usize::from(note.condition.every())] += 1;
            self.by_chance += usize::from(!note.probability.is_certain());
        }
    }

    /// Counts these notes, each counted as written before, as taken away.
    fn take<'a>(&mut self, notes: impl IntoIterator<Item = &'a Note>) {
        for note in notes {
            looked_at();
            self.every[usize::from(note.condition.every())] -= 1;
            self.by_chance -= usize::from(!note.probability.is_certain());
        }
    }

    /// How many times the node goes round before the notes that sound only on some turns
    /// have all had theirs.
    fn turns(&self) -> Option<u64> {
        let held = self.every.iter().enumerate();
        let every = held.filter(|(_, held)| **held > 0);
        every.map(|(every, _)| every as u64).try_fold(1, lcm)
    }
}

#[cfg(test)]
thread_local! {
    /// How many notes have been looked at to say how their nodes come round.
    static LOOKED_AT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts one note looked at to say how its node comes round.
fn looked_at() {
    #[cfg(test)]
    LOOKED_AT.with(|looked| looked.set(looked.get() + 1));
}

/// What `during` gives, and how many notes it looked at to say how their nodes come
/// round.
#[cfg(test)]
pub(crate) fn notes_looked_at<T>(during: impl FnOnce() -> T) -> (T, usize) {
    let before = LOOKED_AT.with(std::cell::Cell::get);
    let given = during();
    (given, LOOKED_AT.with(std::cell::Cell::get) - before)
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
    Notes { step: u32, notes: Vec<Note> },
    /// Writes a hit or a rest at one step of a rhythm.
    Hit { step: u32, on: bool },
    /// Writes the point of a curve at a step, or takes the point there away.
    Point { step: u32, value: Option<f32> },
    /// Has a variation replace one step of what it varies, or with `None` leave that
    /// step as it is. Replaced by no notes, the step rests.
    Vary { step: u32, notes: Option<Vec<Note>> },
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
    /// What its own notes say of how it comes round, kept as they are written.
    turning: Turning,
}

impl Node {
    /// A node, when its definition is well formed.
    pub fn new(id: NodeId, name: Option<NodeName>, body: Body) -> Result<Self, Malformed> {
        match body.malformed() {
            Some(wrong) => Err(wrong),
            None => Ok(Self {
                id,
                name,
                turning: Turning::of(&body),
                body,
            }),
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

    /// How many times it goes round before the notes of its own that sound only on some
    /// turns have all had theirs: once, with none.
    pub(super) fn turns(&self) -> Option<u64> {
        self.turning.turns()
    }

    /// Whether none of its own notes is left to chance.
    pub(super) fn certain(&self) -> bool {
        self.turning.by_chance == 0
    }

    pub fn rename(&mut self, name: Option<NodeName>) {
        self.name = name;
    }

    /// A copy of this node under another identity and name.
    pub fn copy_as(&self, id: NodeId, name: Option<NodeName>) -> Self {
        let body = self.body.clone();
        let turning = self.turning;
        Self {
            id,
            name,
            body,
            turning,
        }
    }

    /// Gives the node another definition, when that one is well formed.
    pub fn redefine(&mut self, body: Body) -> Result<(), Malformed> {
        match body.malformed() {
            Some(wrong) => Err(wrong),
            None => {
                self.turning = Turning::of(&body);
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
    pub fn write_notes(&mut self, step: u32, notes: &[Note]) -> Result<(), Refused> {
        let Self { body, turning, .. } = self;
        let Body::Notes {
            length_steps,
            written,
        } = body
        else {
            return Err(Refused::NotThat);
        };
        if step >= *length_steps {
            return Err(Refused::PastEnd { step });
        }
        turning.take(written.at(step).into_iter().flatten());
        turning.write(notes);
        written.write(step, Some(notes).filter(|notes| !notes.is_empty()));
        Ok(())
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
            Body::Notes { written, .. } => Body::Notes {
                length_steps: length,
                written: written.window(0..length),
            },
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
                    let curve = Curve::new(*period, points).ok();
                    let at_start = curve.and_then(|curve| curve.value_at(*mode, 0.0));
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
                // No longer than `MAX_LITERAL_STEPS`, so its length is a `u16` and an
                // `i32`. It turns as far round the new length as it did round the old.
                let steps = length as u16;
                let turned = i32::from(*rotation) % i32::from(steps);
                Body::Euclidean {
                    pulses: (*pulses).min(steps),
                    steps,
                    rotation: turned as i16,
                }
            }
            Body::Apply { .. } | Body::Variation { .. } => return Err(Refused::NotThat),
        };
        Ok(self.redefine(resized)?)
    }

    /// Has a variation replace one step of what it varies with these notes, or with
    /// `None` leave that step as it is. Whether the step is one of what it varies is for
    /// the graph to say.
    pub fn vary(&mut self, step: u32, notes: Option<&[Note]>) -> Result<(), Refused> {
        let Self { body, turning, .. } = self;
        let Body::Variation { changes, .. } = body else {
            return Err(Refused::NotThat);
        };
        turning.take(changes.at(step).into_iter().flatten());
        turning.write(notes.into_iter().flatten());
        changes.write(step, notes);
        Ok(())
    }

    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::Rename(name) => self.rename(name),
            Edit::Redefine(body) => self.redefine(body)?,
            Edit::Bypass(bypassed) => self.set_bypassed(bypassed)?,
            Edit::Set { param, value } => self.set_param(param, value)?,
            Edit::Resize(length) => self.resize(length)?,
            Edit::Notes { step, notes } => self.write_notes(step, &notes)?,
            Edit::Hit { step, on } => self.write_hit(step, on)?,
            Edit::Point { step, value } => self.write_point(step, value)?,
            Edit::Vary { step, notes } => self.vary(step, notes.as_deref())?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;
    use cadence_music::note::Probability;
    use cadence_notation::name;

    const A: NodeId = id!(NodeId(1));
    const B: NodeId = id!(NodeId(2));

    fn notes(length_steps: u32, steps: &[u32]) -> Body {
        let root = steps.iter().map(|&step| (step, Note::degree(0)));
        Body::Notes {
            length_steps,
            written: root.collect(),
        }
    }

    /// Written-out notes with one more note.
    fn with_note(mut body: Body, step: u32, note: Note) -> Body {
        if let Body::Notes { written, .. } = &mut body {
            written.extend([(step, note)]);
        }
        body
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
        let rested = Body::Notes {
            length_steps: 16,
            written: [(4, &[][..])].into_iter().collect(),
        };
        assert_eq!(rested.malformed(), Some(Malformed::Rest { step: 4 }));
        // Notes written out are as many as 1,024 steps long.
        let most = 1024;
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
        // A rhythm turns less than a whole turn either way.
        let turned = |rotation| Body::Euclidean {
            pulses: 3,
            steps: 8,
            rotation,
        };
        assert_eq!(turned(7).malformed(), None);
        assert_eq!(turned(-7).malformed(), None);
        assert_eq!(turned(8).malformed(), Some(Malformed::Rotation));
        assert_eq!(turned(-8).malformed(), Some(Malformed::Rotation));
        assert_eq!(turned(i16::MIN).malformed(), Some(Malformed::Rotation));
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
        assert_eq!(
            curve(share, hold, &[]).malformed(),
            Some(Malformed::Points(NotACurve::NoPoints))
        );
        assert_eq!(
            curve(share, hold, &[(8, 0.0), (8, 1.0)]).malformed(),
            Some(Malformed::Points(NotACurve::SharedStep { step: 8 }))
        );
        assert_eq!(
            curve(share, hold, &[(16, 0.0)]).malformed(),
            Some(Malformed::Points(NotACurve::PastEnd {
                step: 16,
                period: 16
            }))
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
            Body::Notes { written, .. } => written.notes().map(|(step, _)| step).collect(),
            _ => Vec::new(),
        };

        // Notes replace the ones at their step and are kept in step order. Writing no
        // notes leaves the step with nothing written.
        let mut written = made(notes(8, &[0, 4]));
        let chord = [Note::degree(2), Note::degree(4)];
        assert_eq!(written.write_notes(2, &chord), Ok(()));
        assert_eq!(steps(&written), [0, 2, 2, 4]);
        assert_eq!(written.write_notes(2, &[Note::degree(6)]), Ok(()));
        assert_eq!(steps(&written), [0, 2, 4]);
        assert_eq!(written.write_notes(0, &[]), Ok(()));
        assert_eq!(steps(&written), [2, 4]);
        assert_eq!(
            written.body(),
            &with_note(notes(8, &[4]), 2, Note::degree(6))
        );
        let before = written.clone();
        assert_eq!(
            written.write_notes(8, &[]),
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
        assert_eq!(rhythm.write_notes(0, &[]), Err(Refused::NotThat));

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
            Err(Refused::Malformed(Malformed::Points(NotACurve::NoPoints)))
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
        let most = 1024;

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
        // A curve is as long as the longest song, 131,072 steps.
        assert_eq!(line.resize(131_072), Ok(()));
        let longest = Malformed::Length { most: 131_072 };
        assert_eq!(line.resize(131_073), Err(Refused::Malformed(longest)));

        // A generated rhythm keeps the pulses that fit, and turns as far round its new
        // length as round its old.
        let euclid = |pulses, steps, rotation| Body::Euclidean {
            pulses,
            steps,
            rotation,
        };
        let mut turned = made(euclid(5, 8, -7));
        assert_eq!(turned.resize(4), Ok(()));
        assert_eq!(turned.body(), &euclid(4, 4, -3));
        let mut turned = made(euclid(3, 8, 6));
        assert_eq!(turned.resize(4), Ok(()));
        assert_eq!(turned.body(), &euclid(3, 4, 2));
        assert_eq!(turned.resize(4), Ok(()));
        assert_eq!(turned.body(), &euclid(3, 4, 2));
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
            notes: vec![Note::degree(3)],
        };
        assert_eq!(node.apply(note), Ok(()));
        assert_eq!(node.body(), &with_note(notes(8, &[0]), 6, Note::degree(3)));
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
        let variation = |changes: &[(u32, &[Note])]| Body::Variation {
            base: A,
            changes: changes.iter().copied().collect(),
        };
        let mut varied = Node::new(B, None, variation(&[(4, &[])])).unwrap();
        let fill = [Note::degree(2)];
        let filled = Edit::Vary {
            step: 2,
            notes: Some(fill.to_vec()),
        };
        assert_eq!(varied.apply(filled), Ok(()));
        assert_eq!(varied.body(), &variation(&[(2, &fill), (4, &[])]));
        assert_eq!(varied.vary(4, None), Ok(()));
        assert_eq!(varied.body(), &variation(&[(2, &fill)]));
        assert_eq!(varied.vary(2, Some(&[])), Ok(()));
        assert_eq!(varied.body(), &variation(&[(2, &[])]));
        assert_eq!(varied.write_notes(2, &[]), Err(Refused::NotThat));
    }

    /// A note on the `turn`th pass of every `every`, as likely to sound as `chance`.
    fn sometimes(turn: u8, every: u8, chance: f32) -> Note {
        Note {
            condition: StepCondition::new(turn, every).unwrap(),
            probability: Probability::new(chance).unwrap(),
            ..Note::degree(0)
        }
    }

    /// The node its own identity, name and definition make afresh.
    fn afresh(node: &Node) -> Result<Node, Malformed> {
        Node::new(node.id(), node.name().cloned(), node.body().clone())
    }

    /// Makes each change to `node`, which is then the node its definition makes afresh,
    /// and gives how often it goes round and whether it is certain after each.
    fn came_round(node: &mut Node, edits: Vec<Edit>) -> Vec<(Option<u64>, bool)> {
        let mut came_round = Vec::new();
        for edit in edits {
            assert_eq!(node.apply(edit), Ok(()));
            assert_eq!(afresh(node).as_ref(), Ok(&*node));
            came_round.push((node.turns(), node.certain()));
        }
        came_round
    }

    #[test]
    fn written_out_notes_come_round_as_they_say_whatever_wrote_them() {
        let mut phrase = Node::new(A, None, notes(16, &[0])).unwrap();
        let edits = vec![
            Edit::Notes {
                step: 1,
                notes: vec![sometimes(1, 3, 1.0)],
            },
            Edit::Notes {
                step: 2,
                notes: vec![sometimes(2, 4, 1.0), sometimes(1, 1, 0.5)],
            },
            Edit::Notes {
                step: 1,
                notes: vec![sometimes(3, 3, 1.0), sometimes(1, 3, 0.25)],
            },
            Edit::Notes {
                step: 2,
                notes: vec![],
            },
            Edit::Resize(1),
            Edit::Redefine(with_note(notes(8, &[]), 7, sometimes(5, 16, 1.0))),
            Edit::Resize(7),
        ];
        assert_eq!(
            came_round(&mut phrase, edits),
            [
                (Some(3), true),
                (Some(12), false),
                (Some(12), false),
                (Some(3), false),
                (Some(1), true),
                (Some(16), true),
                (Some(1), true),
            ]
        );
        let past_end = Edit::Notes {
            step: 7,
            notes: vec![sometimes(1, 2, 0.5)],
        };
        assert_eq!(phrase.apply(past_end), Err(Refused::PastEnd { step: 7 }));
        assert_eq!((phrase.turns(), phrase.certain()), (Some(1), true));
    }

    #[test]
    fn a_variation_comes_round_as_what_it_writes_says_whatever_wrote_it() {
        let variation = Body::Variation {
            base: A,
            changes: [(9, sometimes(1, 6, 1.0))].into_iter().collect(),
        };
        let mut varied = Node::new(B, None, variation).unwrap();
        assert_eq!((varied.turns(), varied.certain()), (Some(6), true));
        let copy = varied.copy_as(A, None);
        assert_eq!(afresh(&copy).as_ref(), Ok(&copy));
        let edits = vec![
            Edit::Vary {
                step: 3,
                notes: Some(vec![sometimes(2, 2, 1.0)]),
            },
            Edit::Vary {
                step: 5,
                notes: Some(vec![]),
            },
            Edit::Vary {
                step: 9,
                notes: Some(vec![sometimes(1, 5, 0.5)]),
            },
            Edit::Vary {
                step: 3,
                notes: None,
            },
            Edit::Redefine(Body::Rhythm { steps: vec![true] }),
        ];
        assert_eq!(
            came_round(&mut varied, edits),
            [
                (Some(6), true),
                (Some(6), true),
                (Some(10), false),
                (Some(5), false),
                (Some(1), true),
            ]
        );
    }
}
