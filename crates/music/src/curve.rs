//! A curve: points written at steps of a period, and how it is read between them.

cadence_notation::define_choice_enum! {
    /// How a curve is read between two of its points: held at the earlier one until the
    /// later arrives, or moving evenly from one to the other.
    #[derive(Default)]
    pub enum ValueMode {
        #[default]
        Hold => ("hold", "HOLD"),
        Ramp => ("ramp", "RAMP"),
    }
}

impl ValueMode {
    /// The other way of reading.
    pub fn toggle(self) -> Self {
        self.cycle(1)
    }
}

/// One point of a curve: the step it is at and its value there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub step: u32,
    pub value: f32,
}

/// Points written at steps of a period: at least one, in step order, no two at one
/// step, and none at or past the end of the period. The curve comes round every
/// `period` steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve<'a> {
    period: u32,
    points: &'a [Point],
}

/// Points that are no curve over their period: none, two at one step, out of order, one
/// at or past the end of the period, or a period of no steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotACurve;

impl std::fmt::Display for NotACurve {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a curve is points at rising steps inside its period")
    }
}

impl std::error::Error for NotACurve {}

impl<'a> Curve<'a> {
    pub fn new(period: u32, points: &'a [Point]) -> Result<Self, NotACurve> {
        let rising = points.windows(2).all(|pair| pair[0].step < pair[1].step);
        let inside = points.last().is_some_and(|last| last.step < period);
        if rising && inside {
            Ok(Self { period, points })
        } else {
            Err(NotACurve)
        }
    }

    pub const fn period(self) -> u32 {
        self.period
    }

    pub const fn points(self) -> &'a [Point] {
        self.points
    }

    /// What the curve reads at a time counted in steps. Before its first point it reads
    /// on from its last, and a ramp runs from the last point round to the first. Nothing
    /// when the time is no finite number.
    pub fn value_at(self, mode: ValueMode, time: f64) -> Option<f32> {
        if !time.is_finite() {
            return None;
        }
        let Self { period, points } = self;
        let round = f64::from(period);
        let at = time.rem_euclid(round);
        let before = points.iter().rposition(|point| f64::from(point.step) <= at);
        let before = before.unwrap_or(points.len() - 1);
        let from = points[before];
        if mode == ValueMode::Hold || points.len() == 1 {
            return Some(from.value);
        }
        let to = points[(before + 1) % points.len()];
        let apart = (f64::from(to.step) - f64::from(from.step)).rem_euclid(round);
        let gone = (at - f64::from(from.step)).rem_euclid(round);
        Some(from.value + (to.value - from.value) * (gone / apart) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_is_held_or_ramped_and_toggles_between_the_two() {
        assert_eq!(ValueMode::default(), ValueMode::Hold);
        assert_eq!(ValueMode::Hold.toggle(), ValueMode::Ramp);
        assert_eq!(ValueMode::Ramp.toggle(), ValueMode::Hold);
        assert_eq!(ValueMode::parse("ramp"), Some(ValueMode::Ramp));
        assert_eq!(ValueMode::Hold.label(), "HOLD");
    }

    fn point(step: u32, value: f32) -> Point {
        Point { step, value }
    }

    #[test]
    fn a_curve_reads_round_its_period_from_the_point_before() {
        let points = [point(4, 0.0), point(8, 1.0), point(12, 0.5)];
        let curve = Curve::new(16, &points).unwrap();
        let held = |time| curve.value_at(ValueMode::Hold, time);
        let ramped = |time| curve.value_at(ValueMode::Ramp, time);

        // Held: each point lasts until the next, and the last comes round to the first.
        assert_eq!(
            [0.0, 4.0, 7.9, 8.0, 15.0].map(held),
            [0.5, 0.0, 0.0, 1.0, 0.5].map(Some)
        );
        assert_eq!((held(20.0), held(-4.0)), (held(4.0), held(12.0)));

        // Ramped: evenly between two points, and from the last round to the first.
        assert_eq!(
            [4.0, 6.0, 8.0, 10.0, 12.0].map(ramped),
            [0.0, 0.5, 1.0, 0.75, 0.5].map(Some)
        );
        assert_eq!((ramped(0.0), ramped(16.0)), (Some(0.25), Some(0.25)));
        let alone = [point(3, 0.7)];
        let alone = Curve::new(8, &alone).unwrap();
        assert_eq!(alone.value_at(ValueMode::Ramp, 6.5), Some(0.7));

        for time in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!((held(time), ramped(time)), (None, None));
        }
    }

    #[test]
    fn a_curve_is_points_at_rising_steps_inside_its_period() {
        let rising = [point(0, 0.0), point(4, 1.0), point(15, 0.5)];
        let curve = Curve::new(16, &rising).unwrap();
        assert_eq!((curve.period(), curve.points()), (16, &rising[..]));
        let not_curves: [(u32, &[Point]); 5] = [
            (16, &[]),
            (16, &[point(4, 0.0), point(4, 1.0)]),
            (16, &[point(8, 0.0), point(4, 1.0)]),
            (16, &[point(4, 0.0), point(16, 1.0)]),
            (0, &[point(0, 0.0)]),
        ];
        for (period, points) in not_curves {
            assert_eq!(Curve::new(period, points), Err(NotACurve), "{points:?}");
        }
    }
}
