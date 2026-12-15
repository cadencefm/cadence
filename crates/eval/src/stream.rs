//! A stream read a step at a time: whatever is struck within the step, in the order it
//! is struck.
//!
//! Hits and notes are both streams. What a stretch, a reversal, a chance and a stack do
//! to a stream is the same whatever is struck, and is written here once against
//! `Struck`.

use crate::clock::{late, Landed, Mirror, Stretch};
use crate::draw::draw;
use crate::memory::Kept;
use crate::notes::Sounding;
use crate::trail::Seen;
use crate::walk::{remembered, Seat, Stage, Unread, Walk, Yield, MOST_STRUCK};
use cadence_id::NodeId;
use cadence_model::material::node::Body;
use cadence_model::material::transform::{NodeParam, Transform};
use cadence_music::note::{Offset, Velocity};
use cadence_music::rhythm::euclidean_hit;

/// Something at a point within a step.
pub(crate) trait Timed: Sized {
    fn offset(&self) -> Offset;

    /// The same elsewhere in a step.
    fn at(self, offset: Offset) -> Self;
}

/// Something struck at a point within a step, as the walk reads it.
pub(crate) trait Struck<'a>: Timed + Clone {
    /// The same where time runs `rate` times as fast: what lasts, lasts that much less.
    fn squeezed(self, rate: f32) -> Self;

    /// What was read of a node at a step before, when that is kept.
    fn recalled(walk: &Walk<'a>, id: NodeId, step: i64, seat: &Seat<'a>)
        -> Option<Kept<Vec<Self>>>;

    /// Keeps what was read of a node at a step, with what it cost and how deep it
    /// reached.
    fn kept(
        read: &[Self],
        walk: &mut Walk<'a>,
        id: NodeId,
        step: i64,
        seat: &Seat<'a>,
        cost: (u64, usize),
    );

    /// What a trail of readings shows of what was struck in a step.
    fn seen(read: &[Self]) -> Seen<'a>;

    /// What a node that is no transform strikes in a step.
    fn written(
        walk: &mut Walk<'a>,
        id: NodeId,
        body: &'a Body,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Vec<Self>, Unread>;

    /// A stage only this kind of stream passes.
    fn staged(
        walk: &mut Walk<'a>,
        stage: Stage<'a>,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Vec<Self>, Unread>;
}

impl<'a, S: Struck<'a>> Yield<'a> for Vec<S> {
    type When = i64;

    fn step(when: i64) -> i64 {
        when
    }

    fn moved(when: i64, steps: i64) -> i64 {
        when.saturating_add(steps)
    }

    fn moved_to(_when: i64, step: i64) -> i64 {
        step
    }

    fn time(when: i64) -> f64 {
        when as f64
    }

    fn seen(&self) -> Seen<'a> {
        S::seen(self)
    }

    fn crowded(&self) -> bool {
        self.len() > MOST_STRUCK
    }

    fn struck(&self) -> u64 {
        self.len() as u64
    }

    fn recalled(walk: &Walk<'a>, (id, step): (NodeId, i64), seat: &Seat<'a>) -> Option<Kept<Self>> {
        S::recalled(walk, id, step, seat)
    }

    fn kept(
        &self,
        walk: &mut Walk<'a>,
        (id, step): (NodeId, i64),
        seat: &Seat<'a>,
        cost: (u64, usize),
    ) {
        S::kept(self, walk, id, step, seat, cost);
    }

    /// What a step strikes comes in the order it starts, and what starts together in
    /// the order it was made.
    fn ordered(mut self) -> Self {
        self.sort_by(|one, other| one.offset().get().total_cmp(&other.offset().get()));
        self
    }

    fn written(
        walk: &mut Walk<'a>,
        id: NodeId,
        body: &'a Body,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        S::written(walk, id, body, step, seat, depth)
    }

    /// Stretches one directly inside another are read as the one stretch they come to,
    /// so a slow one outside fast ones reads no more than the two come to; the
    /// stretches between are not read.
    fn stretched(
        walk: &mut Walk<'a>,
        main: NodeId,
        by: (u16, u16),
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        let through = walk.stretch_through(main, by, &seat.place, depth)?;
        let seat = seat.stretched(through.num, through.den);
        let stretch = Stretch::of(step, through.num, through.den);
        let mut struck = Vec::new();
        for input in stretch.steps() {
            let read: Vec<S> = walk.read(through.read, input, &seat, through.depth)?;
            struck.extend(read.into_iter().filter_map(|one| {
                let offset = stretch.place(input, one.offset())?;
                Some(one.at(offset).squeezed(stretch.rate()))
            }));
        }
        Ok(struck)
    }

    fn reversed(
        walk: &mut Walk<'a>,
        main: NodeId,
        period: i64,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        let mirror = Mirror::of(step, period);
        let starts: Vec<S> = walk.read(main, mirror.start, seat, depth)?;
        let rest: Vec<S> = walk.read(main, mirror.rest, seat, depth)?;
        let starts = starts
            .into_iter()
            .filter(|one| Mirror::starts(one.offset()));
        let rest = rest.into_iter().filter(|one| !Mirror::starts(one.offset()));
        let starts = starts.map(|one| one.at(Offset::START));
        let rest = rest.map(|one| {
            let turned = Mirror::turned(one.offset());
            one.at(turned)
        });
        Ok(starts.chain(rest).collect())
    }

    fn staged(
        walk: &mut Walk<'a>,
        stage: Stage<'a>,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        match stage.transform {
            Transform::Chance { seed, .. } => {
                let share = walk.setting(stage.id, NodeParam::ChanceProb, seat, depth)?;
                let mut struck: Vec<S> = walk.read(stage.main, step, seat, depth)?;
                let mut place = 0_u32;
                struck.retain(|_| {
                    let kept = draw(*seed, stage.id, step, place) < share;
                    place += 1;
                    kept
                });
                Ok(struck)
            }
            Transform::Stack => {
                let mut struck = Vec::new();
                for &input in std::iter::once(&stage.main).chain(stage.sides) {
                    let read: Vec<S> = walk.read(input, step, seat, depth)?;
                    struck.extend(read);
                    if struck.crowded() {
                        return Err(Unread::Crowded(stage.id));
                    }
                }
                Ok(struck)
            }
            Transform::Follow
            | Transform::Mask
            | Transform::Transpose { .. }
            | Transform::Velocity { .. }
            | Transform::Shape
            | Transform::Control { .. }
            | Transform::NotesFromValues { .. }
            | Transform::Swing { .. }
            | Transform::Ratchet { .. }
            | Transform::Arp { .. }
            | Transform::RangeFold { .. }
            | Transform::TimeScale { .. }
            | Transform::Shift { .. }
            | Transform::Reverse
            | Transform::Every { .. }
            | Transform::Concat => S::staged(walk, stage, step, seat, depth),
        }
    }
}

/// One step of a stream with every second step played late. `now` is what the step
/// holds and `by` how late this step is played; an even step is played on time, and is
/// joined by whatever `before`, the step before it with how late that was played, pushed
/// past its own end. What an odd step pushes past its end is left for the next.
pub(crate) fn swung<T: Timed>(
    odd: bool,
    now: Vec<T>,
    by: f64,
    before: Option<(Vec<T>, f64)>,
) -> Vec<T> {
    if odd {
        return kept_late(now, by);
    }
    let (before, by) = before.unwrap_or_default();
    let mut carried = pushed_late(before, by);
    carried.extend(now);
    carried
}

/// What a step played `by` of a step late keeps: what still falls before its end, that
/// much later.
fn kept_late<T: Timed>(now: Vec<T>, by: f64) -> Vec<T> {
    if by <= 0.0 {
        return now;
    }
    let stays = now
        .into_iter()
        .filter_map(|one| match late(one.offset(), by) {
            Landed::Here(offset) => Some(one.at(offset)),
            Landed::Next(_) => None,
        });
    stays.collect()
}

/// What a step played `by` of a step late pushes past its end, where it lands in the
/// next step.
fn pushed_late<T: Timed>(before: Vec<T>, by: f64) -> Vec<T> {
    let before = before.into_iter().filter(|_| by > 0.0);
    let pushed = before.filter_map(|one| match late(one.offset(), by) {
        Landed::Here(_) => None,
        Landed::Next(offset) => Some(one.at(offset)),
    });
    pushed.collect()
}

/// A hit: when something is struck and how hard, and nothing of what.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub offset: Offset,
    /// How hard: a note's own velocity, and the hardest there is for a hit of a rhythm.
    pub level: Velocity,
}

impl Hit {
    pub(crate) const ON_THE_STEP: Self = Self {
        offset: Offset::START,
        level: Velocity::MAX,
    };

    /// When and how hard each of some notes is struck.
    fn of(notes: Vec<Sounding<'_>>) -> Vec<Self> {
        let hit = |note: Sounding<'_>| Self {
            offset: note.offset,
            level: note.tones.lead().velocity,
        };
        notes.into_iter().map(hit).collect()
    }
}

impl Timed for Hit {
    fn offset(&self) -> Offset {
        self.offset
    }

    fn at(self, offset: Offset) -> Self {
        Self { offset, ..self }
    }
}

impl<'a> Struck<'a> for Hit {
    fn squeezed(self, _rate: f32) -> Self {
        self
    }

    fn recalled(
        walk: &Walk<'a>,
        id: NodeId,
        step: i64,
        seat: &Seat<'a>,
    ) -> Option<Kept<Vec<Self>>> {
        let kept = walk.memory.hits(&remembered(id, step, seat))?;
        Some(Kept {
            read: kept.read.to_vec(),
            cost: kept.cost,
            reach: kept.reach,
        })
    }

    fn kept(
        read: &[Self],
        walk: &mut Walk<'a>,
        id: NodeId,
        step: i64,
        seat: &Seat<'a>,
        (cost, reach): (u64, usize),
    ) {
        let read = read.into();
        let kept = Kept { read, cost, reach };
        walk.memory.keep_hits(remembered(id, step, seat), kept);
    }

    fn seen(read: &[Self]) -> Seen<'a> {
        Seen::Hits(read.to_vec())
    }

    fn written(
        walk: &mut Walk<'a>,
        id: NodeId,
        body: &'a Body,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Vec<Self>, Unread> {
        let on = match body {
            Body::Rhythm { steps } => {
                let within = step.rem_euclid(steps.len().max(1) as i64) as usize;
                steps.get(within).copied().unwrap_or(false)
            }
            Body::Euclidean {
                pulses,
                steps,
                rotation,
            } => euclidean_hit(*pulses, *steps, *rotation, step),
            Body::Notes { .. } | Body::Variation { .. } => {
                return Ok(Self::of(Struck::written(
                    walk, id, body, step, seat, depth,
                )?));
            }
            Body::Values { .. } | Body::SeededValues { .. } | Body::Apply { .. } => {
                return Err(Unread::Kind(id));
            }
        };
        Ok(if on {
            vec![Self::ON_THE_STEP]
        } else {
            Vec::new()
        })
    }

    fn staged(
        walk: &mut Walk<'a>,
        stage: Stage<'a>,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Vec<Self>, Unread> {
        // Every stage a rhythm does not pass makes or changes notes, and a hit is when
        // one of them is struck.
        Ok(Self::of(Struck::staged(walk, stage, step, seat, depth)?))
    }
}

impl<'a> Walk<'a> {
    /// What a node strikes in one of its steps, in a seat: the hits of a rhythm, or when
    /// each note of a node of notes is struck.
    pub(crate) fn hits(
        &mut self,
        node: NodeId,
        step: i64,
        seat: &Seat<'a>,
    ) -> Result<Vec<Hit>, Unread> {
        self.read(node, step, seat, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{at, degree, n, notes, rhythm, song, stage};
    use cadence_model::project::Project;
    use cadence_sound::filter_grooves::GrooveBank;

    /// Where each hit of a node falls over some steps: the step and the hundredths of it.
    fn struck(project: &Project, node: u64, steps: std::ops::Range<i64>) -> Vec<(i64, u32)> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let mut struck = Vec::new();
        for step in steps {
            for hit in walk.hits(n(node), step, &seat).expect("the node reads") {
                struck.push((step, (hit.offset.get() * 100.0).round() as u32));
            }
        }
        struck
    }

    #[test]
    fn a_rhythm_stretches_and_reverses_as_notes_do() {
        let double = stage(Transform::TimeScale { num: 2, den: 1 }, 1, &[]);
        let half = stage(Transform::TimeScale { num: 1, den: 2 }, 1, &[]);
        let turned = stage(Transform::Reverse, 1, &[]);
        let project = song([(1, rhythm("x.xx")), (2, double), (3, half), (4, turned)]);
        assert_eq!(struck(&project, 1, 0..4), [(0, 0), (2, 0), (3, 0)]);
        assert_eq!(struck(&project, 2, 0..2), [(0, 0), (1, 0), (1, 50)]);
        assert_eq!(struck(&project, 3, 0..8), [(0, 0), (4, 0), (6, 0)]);
        assert_eq!(struck(&project, 4, 0..4), [(0, 0), (1, 0), (3, 0)]);
    }

    #[test]
    fn the_hits_of_notes_are_when_they_are_struck_and_how_hard() {
        let base = notes(2, &[(0, degree(1)), (1, at(degree(3), 0.5))]);
        let euclid = Body::Euclidean {
            pulses: 2,
            steps: 4,
            rotation: 0,
        };
        let project = song([
            (1, base),
            (2, stage(Transform::Stack, 1, &[1])),
            (3, euclid),
        ]);
        assert_eq!(struck(&project, 1, 0..2), [(0, 0), (1, 50)]);
        assert_eq!(
            struck(&project, 2, 0..2),
            [(0, 0), (0, 0), (1, 50), (1, 50)]
        );
        assert_eq!(struck(&project, 3, 0..4), [(0, 0), (2, 0)]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let note = walk.hits(n(1), 0, &seat).unwrap()[0];
        let pulse = walk.hits(n(3), 0, &seat).unwrap()[0];
        assert_eq!(
            (note.level, pulse.level),
            (Velocity::DEFAULT, Velocity::MAX)
        );
    }

    #[test]
    fn a_chance_draws_once_for_each_hit_of_a_step() {
        let chance = Transform::Chance {
            probability: 0.5,
            seed: 3,
        };
        let project = song([(1, rhythm("x")), (2, stage(chance, 1, &[]))]);
        let kept = struck(&project, 2, 0..200).len();
        assert!((70..130).contains(&kept), "{kept} of 200 kept");
        assert_eq!(struck(&project, 2, 0..200), struck(&project, 2, 0..200));
    }

    #[test]
    fn every_second_step_played_late_hands_what_it_pushes_over_to_the_next() {
        let hit = |offset: f32| Hit {
            offset: Offset::new(offset).unwrap(),
            level: Velocity::MAX,
        };
        let offsets = |hits: Vec<Hit>| hits.iter().map(|hit| hit.offset.get()).collect::<Vec<_>>();
        let odd = vec![hit(0.0), hit(0.75)];
        assert_eq!(offsets(swung(true, odd.clone(), 0.25, None)), [0.25]);
        assert_eq!(offsets(swung(true, odd.clone(), 0.0, None)), [0.0, 0.75]);
        let even = vec![hit(0.5)];
        assert_eq!(
            offsets(swung(false, even.clone(), 0.25, Some((odd, 0.25)))),
            [0.0, 0.5]
        );
        assert_eq!(offsets(swung(false, even, 0.25, None)), [0.5]);
    }
}
