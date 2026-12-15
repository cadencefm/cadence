//! A curve read at a point of time.

use crate::clock;
use crate::draw;
use crate::trail::Seen;
use crate::walk::{Seat, Stage, Unread, Walk, Yield};
use cadence_id::NodeId;
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::Body;
use cadence_music::curve::{Curve, ValueMode};

impl<'a> Yield<'a> for f32 {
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
        Seen::Value(*self)
    }

    fn written(
        _walk: &mut Walk<'a>,
        id: NodeId,
        body: &'a Body,
        when: f64,
        _seat: &Seat<'a>,
        _depth: usize,
    ) -> Result<Self, Unread> {
        match body {
            // A curve of degrees is written whole and held between its points.
            Body::Values {
                period,
                mode,
                points,
                ..
            } => Curve::new(*period, points)
                .ok()
                .and_then(|curve| curve.value_at(*mode, when))
                .ok_or(Unread::Kind(id)),
            Body::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => {
                let step = when.floor().rem_euclid(f64::from((*period).max(1))) as u64;
                let value = *min + (*max - *min) * draw::held(*seed, step);
                // A curve of degrees reads whole, the nearest to what is drawn.
                Ok(match unit {
                    ValueUnit::Degrees => value.round(),
                    ValueUnit::Normalized => value,
                })
            }
            Body::Notes { .. }
            | Body::Rhythm { .. }
            | Body::Euclidean { .. }
            | Body::Variation { .. }
            | Body::Apply { .. } => Err(Unread::Kind(id)),
        }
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
        let moving = walk.mode(main, &seat.place)? == ValueMode::Ramp;
        walk.read(main, clock::reversed(when, period, moving), seat, depth)
    }

    fn staged(
        _walk: &mut Walk<'a>,
        stage: Stage<'a>,
        _when: f64,
        _seat: &Seat<'a>,
        _depth: usize,
    ) -> Result<Self, Unread> {
        // No stage that does more than change time takes a curve for its main input and
        // yields one.
        Err(Unread::Kind(stage.id))
    }
}

impl<'a> Walk<'a> {
    /// What a curve reads at a time, in a seat.
    pub fn curve(&mut self, node: NodeId, time: f64, seat: &Seat<'a>) -> Result<f32, Unread> {
        self.read(node, time, seat, 0)
    }
}

#[cfg(test)]
mod tests {
    use crate::fixture::{curve, n, song, stage};
    use crate::walk::Walk;
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::node::Body;
    use cadence_model::material::transform::Transform;
    use cadence_model::project::Project;
    use cadence_music::curve::ValueMode;
    use cadence_sound::filter_grooves::GrooveBank;

    fn read(project: &Project, node: u64, times: &[f64]) -> Vec<f32> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let read = times.iter().map(|&time| walk.curve(n(node), time, &seat));
        read.map(|value| value.expect("the curve reads")).collect()
    }

    fn stairs(mode: ValueMode) -> Body {
        let points = [(0, 0.0), (1, 0.25), (2, 0.5), (3, 1.0)];
        curve(ValueUnit::Normalized, mode, 4, &points)
    }

    #[test]
    fn the_stages_that_change_time_read_a_curve_where_they_send_it() {
        let shifted = stage(Transform::Shift { steps: 1 }, 1, &[]);
        let double = stage(Transform::TimeScale { num: 2, den: 1 }, 1, &[]);
        let other = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.75)]);
        let alternated = stage(Transform::Every { interval: 2 }, 1, &[5]);
        let joined = stage(Transform::Concat, 1, &[5]);
        let nodes = [
            (1, stairs(ValueMode::Hold)),
            (2, shifted),
            (3, double),
            (5, other),
        ];
        let project = song(nodes.into_iter().chain([(6, alternated), (7, joined)]));
        assert_eq!(read(&project, 2, &[0.0, 1.0, 2.5]), [1.0, 0.0, 0.25]);
        assert_eq!(
            read(&project, 3, &[0.0, 0.5, 1.0, 1.5]),
            [0.0, 0.25, 0.5, 1.0]
        );
        assert_eq!(read(&project, 6, &[1.0, 5.0, 9.0]), [0.25, 0.75, 0.25]);
        assert_eq!(read(&project, 7, &[3.5, 4.5, 8.0]), [1.0, 0.75, 0.0]);
    }

    #[test]
    fn a_join_reads_each_curve_it_joins_as_far_into_a_step_as_it_is_read() {
        let nodes = [
            (1, stairs(ValueMode::Ramp)),
            (2, stage(Transform::Concat, 1, &[1])),
        ];
        let project = song(nodes);
        assert_eq!(
            read(&project, 2, &[1.5, 2.25, 5.5, 6.25]),
            [0.375, 0.625, 0.375, 0.625]
        );
    }

    #[test]
    fn a_held_curve_reverses_step_by_step_and_a_moving_one_is_mirrored() {
        let reverse = |main| stage(Transform::Reverse, main, &[]);
        let nodes = [(1, stairs(ValueMode::Hold)), (2, stairs(ValueMode::Ramp))];
        let project = song(nodes.into_iter().chain([(3, reverse(1)), (4, reverse(2))]));
        assert_eq!(
            read(&project, 3, &[0.0, 0.5, 1.0, 3.5]),
            [1.0, 1.0, 0.5, 0.0]
        );
        assert_eq!(read(&project, 4, &[0.0, 0.5, 1.0]), [1.0, 0.75, 0.5]);
    }

    #[test]
    fn a_moving_curve_reversed_moves_round_its_end_and_reversed_twice_is_itself() {
        let reverse = |main| stage(Transform::Reverse, main, &[]);
        let points = [(0, 0.0), (3, 1.0)];
        let ramp = curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &points);
        let project = song([(1, ramp), (2, reverse(1)), (3, reverse(2))]);
        // The curve falls from its last point back to its first over its last step, and
        // backwards that step is still half way down at its middle.
        assert_eq!(read(&project, 2, &[0.0, 3.0, 3.5]), [1.0, 0.0, 0.5]);
        let times = [0.0, 0.25, 1.5, 2.75, 3.5];
        assert_eq!(read(&project, 3, &times), read(&project, 1, &times));
    }

    #[test]
    fn a_seeded_curve_holds_one_value_a_step_between_its_ends_and_degrees_are_whole() {
        let seeded = |unit, min, max| Body::SeededValues {
            unit,
            period: 4,
            seed: 771,
            min,
            max,
        };
        let shares = seeded(ValueUnit::Normalized, 0.25, 0.75);
        let degrees = seeded(ValueUnit::Degrees, -7.0, 7.0);
        let project = song([(1, shares), (2, degrees)]);
        let read_shares = read(&project, 1, &[0.0, 0.5, 1.0, 4.0]);
        assert!(read_shares
            .iter()
            .all(|share| (0.25..=0.75).contains(share)));
        assert_eq!(read_shares[0], read_shares[1]);
        assert_eq!(read_shares[0], read_shares[3]);
        assert_ne!(read_shares[0], read_shares[2]);
        assert!(read(&project, 2, &[0.0, 1.0, 2.0])
            .iter()
            .all(|degree| degree.fract() == 0.0));
    }

    #[test]
    fn a_node_that_is_no_curve_is_not_read_as_one() {
        let project = song([(1, crate::fixture::rhythm("x."))]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        assert_eq!(
            walk.curve(n(1), 0.0, &seat),
            Err(crate::walk::Unread::Kind(n(1)))
        );
    }
}
