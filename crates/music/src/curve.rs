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

/// What a curve reads at a time counted in steps. The curve comes round every `period`
/// steps: before its first point it reads on from its last, and a ramp runs from the
/// last point round to the first. `points` are in step order, no two at one step.
/// Nothing when there are no points, no period, or no finite time to read at.
pub fn value_at(period: u32, mode: ValueMode, points: &[Point], time: f64) -> Option<f32> {
    if period == 0 || !time.is_finite() {
        return None;
    }
    let last = points.len().checked_sub(1)?;
    let round = f64::from(period);
    let at = time.rem_euclid(round);
    let before = points.iter().rposition(|point| f64::from(point.step) <= at);
    let before = before.unwrap_or(last);
    let from = points[before];
    if mode == ValueMode::Hold || last == 0 {
        return Some(from.value);
    }
    let to = points[(before + 1) % points.len()];
    let apart = (f64::from(to.step) - f64::from(from.step)).rem_euclid(round);
    let gone = (at - f64::from(from.step)).rem_euclid(round);
    let along = (gone / apart.max(1.0)).clamp(0.0, 1.0);
    Some(from.value + (to.value - from.value) * along as f32)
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

    #[test]
    fn a_curve_reads_round_its_period_from_the_point_before() {
        let point = |step, value| Point { step, value };
        let points = [point(4, 0.0), point(8, 1.0), point(12, 0.5)];
        let held = |time| value_at(16, ValueMode::Hold, &points, time);
        let ramped = |time| value_at(16, ValueMode::Ramp, &points, time);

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
        assert_eq!(value_at(8, ValueMode::Ramp, &alone, 6.5), Some(0.7));

        for time in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!((held(time), ramped(time)), (None, None));
        }
        assert_eq!(value_at(0, ValueMode::Hold, &points, 1.0), None);
        assert_eq!(value_at(16, ValueMode::Ramp, &[], 1.0), None);
    }
}
