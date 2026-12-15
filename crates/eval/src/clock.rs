//! Where each stage that changes time reads its input.
//!
//! Five stages change when their input is read: a shift, a stretch, a reversal, an
//! alternation and a join. What each does to time is stated here once. A curve is read
//! at a point of time and a stream of hits or notes a step at a time, so each stage is
//! given for a point and for a step, and the readers, the playhead and the trace all
//! take it from here.

use cadence_music::note::Offset;
use std::ops::RangeInclusive;

/// How many times a node of `period` steps has come round by `step`.
pub fn pass(step: i64, period: i64) -> i64 {
    step.div_euclid(period.max(1))
}

/// Whether an alternation plays its other input at `step`: the last of every
/// `interval` passes of its main input.
pub fn alternates(step: i64, period: i64, interval: u16) -> bool {
    let interval = i64::from(interval.max(1));
    pass(step, period).rem_euclid(interval) == interval - 1
}

/// Which of the inputs joined end to end is playing at `step`, and how far into the
/// input `step` falls. `lengths` are the inputs' periods in order. Nothing when the
/// join is longer than a step counts.
pub fn joined(step: i64, lengths: &[i64]) -> Option<(usize, i64)> {
    let total = lengths
        .iter()
        .try_fold(0_i64, |total, &length| total.checked_add(length.max(0)))?;
    let within = step.rem_euclid(total.max(1));
    let mut began = 0_i64;
    for (index, &length) in lengths.iter().enumerate() {
        let ends = began + length.max(0);
        if within < ends || index + 1 == lengths.len() {
            return Some((index, within - began));
        }
        began = ends;
    }
    Some((0, within))
}

/// The time a stretched input is read at when its output is at `time`.
pub fn stretched(time: f64, num: u32, den: u32) -> f64 {
    time * f64::from(num.max(1)) / f64::from(den.max(1))
}

/// The most input steps one output step of a stretch reads: `num / den` rounded up,
/// or one more where the stretch does not divide evenly and a step can begin partway
/// into one input step and end partway into another. Exactly: an output step begins a
/// whole number of `gcd(num, den)`-ths of `den` into an input step, at most
/// `den - gcd` of them, and reads every input step it reaches from there.
pub fn most_steps(num: u32, den: u32) -> u64 {
    let (num, den) = (u64::from(num.max(1)), u64::from(den.max(1)));
    // At most a `u32`, as the two are.
    let shared = gcd(num.into(), den.into()) as u64;
    (den - shared + num - 1) / den + 1
}

/// The greatest whole number both divide by: `one` where `other` is nought.
pub(crate) fn gcd(mut one: u128, mut other: u128) -> u128 {
    while other != 0 {
        (one, other) = (other, one % other);
    }
    one
}

/// The stretch of its input that one step of a stretched stream draws on: output step
/// `step` reads its input from `step * num / den` up to `(step + 1) * num / den`, and
/// what falls on the end belongs to the next step. It is counted exactly, in `den`ths
/// of an input step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    num: u32,
    den: u32,
    /// Where the output step begins, in `den`ths of an input step.
    from: i128,
}

impl Stretch {
    pub fn of(step: i64, num: u32, den: u32) -> Self {
        let (num, den) = (num.max(1), den.max(1));
        let from = i128::from(step) * i128::from(num);
        Self { num, den, from }
    }

    /// How many steps of the input pass in one of the output.
    pub fn rate(&self) -> f32 {
        (f64::from(self.num) / f64::from(self.den)) as f32
    }

    /// The input steps it reaches into.
    pub fn steps(&self) -> RangeInclusive<i64> {
        let den = i128::from(self.den);
        let first = self.from.div_euclid(den);
        let last = (self.from + i128::from(self.num) - 1).div_euclid(den);
        steps(first)..=steps(last)
    }

    /// Where in the output step something at `offset` of an input step falls, when it
    /// falls in it.
    pub fn place(&self, step: i64, offset: Offset) -> Option<Offset> {
        let (num, den) = (i128::from(self.num), i128::from(self.den));
        // Where the output step begins in the input step. An offset is less than a
        // step, so outside these bounds nothing of the step falls in it, and within
        // them the count is exact as a float.
        let begins = (self.from - i128::from(step) * den).clamp(-num, den) as f64;
        let at = f64::from(offset.get()) * f64::from(self.den);
        let within = begins <= at && at < begins + f64::from(self.num);
        within.then(|| Offset::clamped(((at - begins) / f64::from(self.num)) as f32))
    }
}

/// A step counted wider than a stream counts, held at the furthest it counts.
fn steps(wide: i128) -> i64 {
    let held = wide.clamp(i128::from(i64::MIN), i128::from(i64::MAX));
    i64::try_from(held).unwrap_or_default()
}

/// The time a reversed input is read at when its output is at `time`. A curve that
/// moves between its points is mirrored about its steps; one that holds has its steps
/// put in the other order, each still read from its start.
pub fn reversed(time: f64, period: i64, moving: bool) -> f64 {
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

/// The input steps that one step of a reversed stream draws on. A pass is mirrored on
/// itself as a curve's is: the start of each step lands on the start of the mirrored
/// step, what falls later in a step lands in the step before that, and what falls later
/// in the last step of a pass lands at the end of the same pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mirror {
    /// The step whose start lands on the start of the output step.
    pub start: i64,
    /// The step whose later part lands in the output step, last first. It is the step
    /// before `start`, round the same pass.
    pub rest: i64,
}

impl Mirror {
    pub fn of(step: i64, period: i64) -> Self {
        let period = period.max(1);
        let pass = step.div_euclid(period) * period;
        let within = step.rem_euclid(period);
        Self {
            start: pass + (period - 1 - within),
            rest: pass + (period - 2 - within).rem_euclid(period),
        }
    }

    /// Whether something at `offset` of an input step starts it: whatever falls later,
    /// however little, is mirrored into the step before.
    pub fn starts(offset: Offset) -> bool {
        offset == Offset::START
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
        assert_eq!(joined(0, &lengths), Some((0, 0)));
        assert_eq!(joined(3, &lengths), Some((0, 3)));
        assert_eq!(joined(4, &lengths), Some((1, 0)));
        assert_eq!(joined(6, &lengths), Some((2, 0)));
        assert_eq!(joined(9, &lengths), Some((0, 0)));
        assert_eq!(joined(-1, &lengths), Some((2, 2)));
        // A join longer than a step counts is not read.
        assert_eq!(joined(0, &[i64::MAX, 1]), None);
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
    fn a_stretch_keeps_everything_up_to_the_end_of_its_step_and_gives_the_end_to_the_next() {
        let neutral = Stretch::of(3, 1, 1);
        assert_eq!(neutral.steps(), 3..=3);
        assert_eq!(neutral.place(3, Offset::LATEST), Some(Offset::LATEST));
        // Three steps of the input over two of the output: the second output step
        // begins halfway through input step 1 and ends where input step 3 begins.
        let (first, second) = (Stretch::of(0, 3, 2), Stretch::of(1, 3, 2));
        assert_eq!((first.steps(), second.steps()), (0..=1, 1..=2));
        assert_eq!(first.place(1, offset(0.5)), None);
        assert_eq!(second.place(1, offset(0.5)), Some(Offset::START));
        assert!(second.place(2, Offset::LATEST).is_some());
        assert_eq!(second.place(3, Offset::START), None);
        assert_eq!(
            Stretch::of(2, 3, 2).place(3, Offset::START),
            Some(Offset::START)
        );
        // Two thirds of a step of the input in each of the output: the third output
        // step ends on the end of input step 1.
        let third = Stretch::of(2, 2, 3);
        assert_eq!(third.steps(), 1..=1);
        assert!(third.place(1, Offset::LATEST).is_some());
        assert_eq!(
            Stretch::of(3, 2, 3).place(2, Offset::START),
            Some(Offset::START)
        );
    }

    #[test]
    fn the_most_steps_a_stretch_reads_is_what_any_of_its_steps_reads_at_most() {
        let stretches = [
            (1, 1),
            (16, 1),
            (1, 16),
            (3, 2),
            (5, 3),
            (4, 2),
            (6, 4),
            (7, 5),
            (8193, 2),
        ];
        for (num, den) in stretches {
            let read = |step| Stretch::of(step, num, den).steps().count() as u64;
            let most = (-20..40).map(read).max();
            assert_eq!(most, Some(most_steps(num, den)), "{num}/{den}");
        }
        assert_eq!(most_steps(3, 2), 2);
        assert_eq!(most_steps(5, 3), 3);
        assert_eq!(most_steps(8193, 2), 4097);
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
        assert!(!Mirror::starts(offset(1e-7)));
        assert_eq!(Mirror::turned(offset(0.25)), offset(0.75));
    }
}
