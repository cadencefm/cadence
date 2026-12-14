//! Where each stage that changes time reads its input.
//!
//! Five stages change when their input is read: a shift, a stretch, a reversal, an
//! alternation and a join. What each does to time is stated here once. A curve is read
//! at a point of time and a stream of hits or notes a step at a time, so each stage is
//! given for a point and for a step, and the readers, the playhead and the trace all
//! take it from here.

use cadence_music::note::Offset;
use std::ops::RangeInclusive;

/// How near the edge of a step a time may fall and still be counted on the far side:
/// what two stretches that should meet exactly may miss by.
pub const EDGE: f64 = 1e-6;

/// How many times a node of `period` steps has come round by `step`.
pub fn pass(step: i64, period: u64) -> i64 {
    step.div_euclid(period.max(1) as i64)
}

/// Whether an alternation plays its other input at `step`: the last of every
/// `interval` passes of its main input.
pub fn alternates(step: i64, period: u64, interval: u16) -> bool {
    let interval = i64::from(interval.max(1));
    pass(step, period).rem_euclid(interval) == interval - 1
}

/// Which of the inputs joined end to end is playing at `step`, and the step of the
/// join that input began at. `lengths` are the inputs' periods in order.
pub fn joined(step: i64, lengths: &[u64]) -> (usize, i64) {
    let total: u64 = lengths.iter().sum();
    let total = total.max(1) as i64;
    let within = step.rem_euclid(total);
    let mut began = 0_i64;
    for (index, &length) in lengths.iter().enumerate() {
        let ends = began + length as i64;
        if within < ends || index + 1 == lengths.len() {
            return (index, step - within + began);
        }
        began = ends;
    }
    (0, step - within)
}

/// The time a stretched input is read at when its output is at `time`.
pub fn stretched(time: f64, num: u16, den: u16) -> f64 {
    time * f64::from(num.max(1)) / f64::from(den.max(1))
}

/// The stretch of its input that one step of a stretched stream draws on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    rate: f64,
    from: f64,
    until: f64,
}

impl Stretch {
    pub fn of(step: i64, num: u16, den: u16) -> Self {
        let rate = f64::from(num.max(1)) / f64::from(den.max(1));
        Self {
            rate,
            from: stretched(step as f64, num, den),
            until: stretched((step + 1) as f64, num, den),
        }
    }

    /// How many steps of the input pass in one of the output.
    pub fn rate(&self) -> f32 {
        self.rate as f32
    }

    /// The input steps it reaches into.
    pub fn steps(&self) -> RangeInclusive<i64> {
        // Nothing in a step before the one `from` falls in is late enough to reach it.
        let last = (self.until - EDGE).floor() as i64;
        self.from.floor() as i64..=last
    }

    /// Where in the output step something at `offset` of an input step falls, when it
    /// falls in it.
    pub fn place(&self, step: i64, offset: Offset) -> Option<Offset> {
        let at = step as f64 + f64::from(offset.get());
        let within = at >= self.from - EDGE && at < self.until - EDGE;
        within.then(|| Offset::clamped(((at - self.from) / self.rate) as f32))
    }
}

/// The time a reversed input is read at when its output is at `time`. A curve that
/// moves between its points is mirrored about its steps; one that holds has its steps
/// put in the other order, each still read from its start.
pub fn reversed(time: f64, period: u64, moving: bool) -> f64 {
    let period = period.max(1) as f64;
    let pass = (time / period).floor();
    let within = time.rem_euclid(period);
    let turned = if moving {
        (period - 1.0 - within).rem_euclid(period)
    } else {
        let step = within.floor();
        (period - 1.0 - step).rem_euclid(period) + (within - step)
    };
    pass * period + turned
}

/// Where something lands when it is played late.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Landed {
    /// Still in its own step.
    Here(Offset),
    /// Past the end of its step, in the next.
    Next(Offset),
}

/// Where something at `offset` of a step lands played `by` of a step late.
pub fn late(offset: Offset, by: f64) -> Landed {
    let at = f64::from(offset.get()) + by;
    if at < 1.0 {
        Landed::Here(Offset::clamped(at as f32))
    } else {
        Landed::Next(Offset::clamped((at - 1.0) as f32))
    }
}

/// The input steps that one step of a reversed stream draws on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mirror {
    /// The step whose start lands on the start of the output step.
    pub start: i64,
    /// The step whose later part lands in the output step, last first. It is the step
    /// before `start`, round the same pass.
    pub rest: i64,
}

impl Mirror {
    pub fn of(step: i64, period: u64) -> Self {
        let period = period.max(1) as i64;
        let pass = step.div_euclid(period) * period;
        let within = step.rem_euclid(period);
        Self {
            start: pass + (period - 1 - within),
            rest: pass + (period - 2 - within).rem_euclid(period),
        }
    }

    /// Whether something at `offset` of an input step counts as starting it.
    pub fn starts(offset: Offset) -> bool {
        f64::from(offset.get()) <= EDGE
    }

    /// Where something past the start of an input step lands in the output step.
    pub fn turned(offset: Offset) -> Offset {
        Offset::clamped(1.0 - offset.get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offset(at: f32) -> Offset {
        Offset::new(at).unwrap()
    }

    #[test]
    fn an_alternation_plays_its_other_input_on_the_last_of_every_few_passes() {
        let turns: Vec<bool> = (0..6).map(|pass| alternates(pass * 4, 4, 3)).collect();
        assert_eq!(turns, [false, false, true, false, false, true]);
        assert!(alternates(-1, 4, 3));
        assert!(!alternates(-5, 4, 3));
    }

    #[test]
    fn a_join_plays_each_input_for_its_own_length_and_comes_round() {
        let lengths = [4, 2, 3];
        assert_eq!(joined(0, &lengths), (0, 0));
        assert_eq!(joined(3, &lengths), (0, 0));
        assert_eq!(joined(4, &lengths), (1, 4));
        assert_eq!(joined(6, &lengths), (2, 6));
        assert_eq!(joined(9, &lengths), (0, 9));
        assert_eq!(joined(-1, &lengths), (2, -3));
    }

    #[test]
    fn a_stretch_twice_as_fast_draws_two_input_steps_into_each_output_step() {
        let stretch = Stretch::of(3, 2, 1);
        assert_eq!(stretch.steps(), 6..=7);
        assert_eq!(stretch.place(6, Offset::START), Some(Offset::START));
        assert_eq!(stretch.place(7, Offset::START), Some(offset(0.5)));
        assert_eq!(stretch.place(7, offset(0.5)), Some(offset(0.75)));
        assert_eq!(stretch.place(8, Offset::START), None);
        assert_eq!(stretch.rate(), 2.0);
    }

    #[test]
    fn a_stretch_half_as_fast_draws_half_an_input_step_into_each_output_step() {
        let early = Stretch::of(4, 1, 2);
        let late = Stretch::of(5, 1, 2);
        assert_eq!((early.steps(), late.steps()), (2..=2, 2..=2));
        assert_eq!(early.place(2, Offset::START), Some(Offset::START));
        assert_eq!(early.place(2, offset(0.5)), None);
        assert_eq!(late.place(2, offset(0.5)), Some(Offset::START));
        assert_eq!(late.place(2, offset(0.75)), Some(offset(0.5)));
    }

    #[test]
    fn what_is_played_late_stays_in_its_step_until_it_passes_the_end() {
        assert_eq!(late(offset(0.5), 0.25), Landed::Here(offset(0.75)));
        assert_eq!(late(offset(0.75), 0.5), Landed::Next(offset(0.25)));
        assert_eq!(late(offset(0.5), 0.5), Landed::Next(Offset::START));
        assert_eq!(late(Offset::START, 0.0), Landed::Here(Offset::START));
    }

    #[test]
    fn a_held_curve_reverses_its_steps_and_a_moving_one_is_mirrored() {
        assert_eq!(reversed(0.25, 4, false), 3.25);
        assert_eq!(reversed(3.0, 4, false), 0.0);
        assert_eq!(reversed(5.5, 4, false), 6.5);
        assert_eq!(reversed(0.25, 4, true), 2.75);
        assert_eq!(reversed(4.0, 4, true), 7.0);
    }

    #[test]
    fn a_reversed_stream_takes_starts_from_the_mirrored_step_and_the_rest_from_before_it() {
        assert_eq!(Mirror::of(0, 4), Mirror { start: 3, rest: 2 });
        assert_eq!(Mirror::of(3, 4), Mirror { start: 0, rest: 3 });
        assert_eq!(Mirror::of(5, 4), Mirror { start: 6, rest: 5 });
        assert_eq!(Mirror::of(2, 1), Mirror { start: 2, rest: 2 });
        assert!(Mirror::starts(Offset::START));
        assert!(!Mirror::starts(offset(0.25)));
        assert_eq!(Mirror::turned(offset(0.25)), offset(0.75));
    }
}
