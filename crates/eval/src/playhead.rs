//! Where a node's clock is.
//!
//! A node read for its clock yields nothing. Reading it leaves, in a trail, each node
//! reached from it and when on that node's own clock. The reading goes through
//! `Walk::read` as notes and curves do: a shift, an alternation and a join send it on as
//! they send those on, a stage switched off passes it to its main input alone, and a
//! stretch and a reversal mean here what they mean for what the input yields. So a
//! playhead drawn from it is where the walk reads, with no map of its own to keep.
//!
//! A stage that also reads its main input at other steps, an arpeggio the steps of its
//! chord and a swing and a ratchet the step before, has its playhead at its own time:
//! the trail of the notes it yields holds the other readings.

use crate::clock;
use crate::trail::{Read, Seen};
use crate::walk::{Place, Reading, Seat, Stage, Unread, Walk, Yield};
use cadence_id::NodeId;
use cadence_model::material::kind::Kind;
use cadence_model::material::node::Body;
use cadence_music::curve::ValueMode;

/// A node read for where its clock is.
struct Clocked;

impl<'a> Yield<'a> for Clocked {
    type When = f64;

    fn step(when: f64) -> i64 {
        when.floor() as i64
    }

    fn moved(when: f64, steps: i64) -> f64 {
        when + steps as f64
    }

    fn moved_to(when: f64, step: i64) -> f64 {
        step as f64 + (when - when.floor())
    }

    fn time(when: f64) -> f64 {
        when
    }

    fn seen(&self) -> Seen<'a> {
        Seen::Clock
    }

    fn written(
        walk: &mut Walk<'a>,
        _id: NodeId,
        body: &'a Body,
        when: f64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        // The notes laid over a node run on its clock, wherever they replace a step.
        if let Body::Variation { base, .. } = body {
            walk.read::<Self>(*base, when, seat, depth)?;
        }
        Ok(Self)
    }

    /// A stage reads every input for where its clock is, so a node reached by many
    /// ways is read for each.
    fn paced(walk: &mut Walk<'a>, id: NodeId, place: &Place<'a>) -> Result<(), Unread> {
        walk.pace(id, place, Reading::Clock).map(drop)
    }

    fn stretched(
        walk: &mut Walk<'a>,
        main: NodeId,
        (num, den): (u16, u16),
        when: f64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        let (num, den) = (u32::from(num), u32::from(den));
        let seat = seat.stretched(num, den);
        walk.read(main, clock::stretched(when, num, den), &seat, depth)
    }

    fn reversed(
        walk: &mut Walk<'a>,
        main: NodeId,
        period: i64,
        when: f64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        // A curve that holds has its steps put in the other order and each read
        // forwards. Everything else is mirrored: notes and hits are played backwards
        // within a step as well.
        let curve = matches!(walk.resolved(main, &seat.place)?.kind, Kind::Values(_));
        let held = curve && walk.mode(main, &seat.place)? == ValueMode::Hold;
        walk.read(main, clock::reversed(when, period, !held), seat, depth)
    }

    fn staged(
        walk: &mut Walk<'a>,
        stage: Stage<'a>,
        when: f64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread> {
        for &input in std::iter::once(&stage.main).chain(stage.sides) {
            walk.read::<Self>(input, when, seat, depth)?;
        }
        Ok(Self)
    }
}

impl<'a> Walk<'a> {
    /// Where the clock of each node is that reading `node` at `time` reaches, in a
    /// seat: the node itself first, then what it reads, as far as written nodes. A node
    /// reached by more than one way is there once for each.
    pub fn clocks(
        &mut self,
        node: NodeId,
        time: f64,
        seat: &Seat<'a>,
    ) -> Result<Vec<Read<'a>>, Unread> {
        let (read, trail) = self.traced(|walk| walk.read::<Clocked>(node, time, seat, 0));
        read.map(|_| trail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{curve, degree, n, notes, rhythm, song, stage};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::transform::Transform;
    use cadence_model::project::Project;
    use cadence_sound::filter_grooves::GrooveBank;

    /// Each node reached and where its clock is.
    fn clocks(project: &Project, node: u64, time: f64) -> Vec<(u64, f64)> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let reached = walk.clocks(n(node), time, &seat).expect("the node is read");
        let reached = reached.iter().map(|read| (read.node.get(), read.when));
        reached.collect()
    }

    fn four() -> Body {
        let written = [1, 2, 3, 4].map(degree);
        let written: Vec<_> = (0..).zip(written).collect();
        notes(4, &written)
    }

    #[test]
    fn a_clock_is_sent_on_as_a_shift_a_stretch_and_a_reversal_send_notes_on() {
        let nodes = [
            (1, four()),
            (2, stage(Transform::Reverse, 1, &[])),
            (3, stage(Transform::TimeScale { num: 2, den: 1 }, 2, &[])),
            (4, stage(Transform::Shift { steps: 1 }, 3, &[])),
        ];
        // A step back, twice as fast, then mirrored over four steps.
        let expected = [(4, 2.25), (3, 1.25), (2, 2.5), (1, 0.5)];
        assert_eq!(clocks(&song(nodes), 4, 2.25), expected);
    }

    #[test]
    fn a_join_and_an_alternation_reach_only_the_input_playing() {
        let nodes = [
            (1, notes(2, &[(0, degree(1))])),
            (2, notes(3, &[(0, degree(2))])),
            (3, stage(Transform::Concat, 1, &[2])),
            (4, stage(Transform::Every { interval: 2 }, 1, &[2])),
        ];
        let project = song(nodes);
        // The second of the joined inputs began at step 2.
        assert_eq!(clocks(&project, 3, 3.5), [(3, 3.5), (2, 1.5)]);
        assert_eq!(clocks(&project, 3, 5.0), [(3, 5.0), (1, 0.0)]);
        // The other input plays on the last of every two passes of the first.
        assert_eq!(clocks(&project, 4, 1.0), [(4, 1.0), (1, 1.0)]);
        assert_eq!(clocks(&project, 4, 2.0), [(4, 2.0), (2, 2.0)]);
    }

    #[test]
    fn a_stage_reaches_its_sides_at_its_own_time_and_none_when_switched_off() {
        let off = Body::Apply {
            transform: Transform::Mask,
            bypassed: true,
            main: n(1),
            sides: vec![n(2)],
        };
        let nodes = [
            (1, four()),
            (2, rhythm("x.")),
            (3, stage(Transform::Mask, 1, &[2])),
            (4, off),
            (5, stage(Transform::Stack, 3, &[3])),
        ];
        let project = song(nodes);
        assert_eq!(clocks(&project, 3, 1.5), [(3, 1.5), (1, 1.5), (2, 1.5)]);
        assert_eq!(clocks(&project, 4, 1.5), [(4, 1.5), (1, 1.5)]);
        // A node reached by two ways is there for each.
        let twice = clocks(&project, 5, 0.0);
        assert_eq!(twice.iter().filter(|(node, _)| *node == 1).count(), 2);
    }

    #[test]
    fn a_node_reached_by_more_ways_than_the_fastest_reads_is_refused() {
        // Each stack plays the one before it twice: the notes under twelve are reached
        // by 4096 ways, and under thirteen by more.
        let mut nodes = vec![(1, four())];
        for node in 2..=14 {
            nodes.push((node, stage(Transform::Stack, node - 1, &[node - 1])));
        }
        let project = song(nodes);
        let reached = clocks(&project, 13, 0.0);
        let ways = reached.iter().filter(|(node, _)| *node == 1).count();
        assert_eq!(ways as u64, crate::walk::FASTEST);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        assert_eq!(walk.clocks(n(14), 0.0, &seat), Err(Unread::TooFast(n(14))));
    }

    #[test]
    fn notes_laid_over_a_node_run_on_its_clock() {
        let laid = Body::Variation {
            base: n(1),
            changes: [(1, degree(7))].into_iter().collect(),
        };
        let project = song([(1, four()), (2, laid)]);
        assert_eq!(clocks(&project, 2, 1.5), [(2, 1.5), (1, 1.5)]);
    }

    #[test]
    fn a_held_curve_reversed_runs_forwards_within_its_step_and_a_moving_one_backwards() {
        let unit = ValueUnit::Normalized;
        let points = [(0, 0.0), (2, 1.0)];
        let nodes = [
            (1, curve(unit, ValueMode::Hold, 4, &points)),
            (2, curve(unit, ValueMode::Ramp, 4, &points)),
            (3, stage(Transform::Reverse, 1, &[])),
            (4, stage(Transform::Reverse, 2, &[])),
        ];
        let project = song(nodes);
        assert_eq!(clocks(&project, 3, 0.25), [(3, 0.25), (1, 3.25)]);
        assert_eq!(clocks(&project, 4, 0.25), [(4, 0.25), (2, 2.75)]);
    }
}
