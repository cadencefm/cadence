//! What holds of every specification, whatever its range, scale, unit and step. A
//! parameter table's tests ask it of each parameter the table names, so a table is
//! held to the rules and not to a list of the texts it once wrote.
//!
//! Each rule is tried at both ends of the range, at the resting value, at evenly
//! spaced places along the dial and at the values just inside each end. The rules,
//! each with the [`Broken`] reason that names it:
//!
//! 1. It rests at a value it holds ([`Broken::Rest`]).
//! 2. The ends of its range are the ends of its dial ([`Broken::Ends`]).
//! 3. An order it is nudged along has its first entry no further up than its last
//!    ([`Broken::Reversed`]).
//! 4. The number next above and next below each entry of a list is refused or held as
//!    that entry, so what is held of it is written as the entry is
//!    ([`Broken::Beside`]).
//! 5. A nudge from a value it holds lands on a value it holds ([`Broken::NudgedOut`]).
//!    A nudge from no number is one from the rest ([`Spec::nudge`]), which is tried.
//! 6. A nudge from a value it holds never goes against the way it is given, so one
//!    given toward an end of the range the value is at leaves it there
//!    ([`Broken::NudgedBack`]).
//! 7. A nudge from a value it holds moves the value, unless it is given toward an end
//!    the value is at or past ([`Broken::Stuck`]).
//! 8. What is written of a value it holds reads back as a value written the same way,
//!    and no further from the value than a nudge ([`Broken::ReadBack`]).
//! 9. What is kept of a value it holds is given back as that value exactly
//!    ([`Broken::Kept`]).
//! 10. A nudge that moves a value changes what is written of it, unless the nudge comes
//!     to rest at an end of the range ([`Broken::Unseen`]).
//!
//! The end a nudge goes no further than is an end of the range, or for a step along
//! an order kept elsewhere ([`Step::Along`]), the order's first or last entry, as
//! [`Sequence::ends`](super::Sequence::ends) gives them, where it lies inside the
//! range, and the end of the range where it does not.

use super::{Direction, Param, Refusal, Scale, Span, Spec, Step, Stride};

/// How many places along the dial a specification is tried at.
const PLACES: u16 = 400;

/// How far inside an end, as a share of the dial, the value just inside it is tried
/// at, beside the next number inside the end.
const EDGE: f32 = 1.0 / (10.0 * PLACES as f32);

/// Every nudge there is.
const NUDGES: [(Direction, Stride); 4] = [
    (Direction::Down, Stride::Fine),
    (Direction::Up, Stride::Fine),
    (Direction::Down, Stride::Coarse),
    (Direction::Up, Stride::Coarse),
];

/// A rule a specification broke, with what showed it.
#[derive(Clone, Debug, PartialEq)]
pub enum Broken {
    /// It rests at a value it does not hold.
    Rest { rest: f32, refusal: Refusal },
    /// An end of its range is not an end of its dial.
    Ends { low: f32, high: f32 },
    /// An order it is nudged along gives its first entry as further up than its last.
    Reversed { low: f32, high: f32 },
    /// The number next to an entry of its list is held as another value than that
    /// entry.
    Beside { entry: f32, beside: f32, held: f32 },
    /// A nudge left the values it holds.
    NudgedOut {
        from: f32,
        to: f32,
        refusal: Refusal,
    },
    /// A nudge moved against the direction it was given.
    NudgedBack {
        from: f32,
        direction: Direction,
        stride: Stride,
        to: f32,
    },
    /// A nudge left a value where it was, with room to move the way it was given: the
    /// value was not at or past the end that way.
    Stuck {
        from: f32,
        direction: Direction,
        stride: Stride,
    },
    /// A value it holds is written as a text that is not read, that reads as a value
    /// written another way, or that reads as a value further from it than a nudge.
    ///
    /// No further than a nudge is between where that nudge takes the value down and
    /// where it takes it up, both included, so the bound is the step's own: a ratio's
    /// at any size, a fader's in decibels, a grid's in its cells. The value in full
    /// ([`Spec::write`]) is held to a fine nudge, and the value inside a dial
    /// ([`Spec::write_short`]) to a coarse one. A parameter that holds only some
    /// values, whole numbers, listed entries or a switch, reads its value in full back
    /// exactly.
    ///
    /// A fine nudge is the least a person changes a value by, so it is the finest the
    /// parameter is set to. Text that stands for a value further off than that loses a
    /// setting a person made, and one that reads back within it loses less than any
    /// change they could make by hand. A dial is read at a glance and turned by the
    /// coarse stride, and what it shows is held to that.
    ReadBack {
        value: f32,
        text: String,
        read: Result<f32, Refusal>,
    },
    /// A value it holds is not kept and given back as itself.
    Kept {
        value: f32,
        kept: Result<f32, Refusal>,
    },
    /// A nudge moved a value and left what is written of it as it was: a person who
    /// nudged it saw nothing move. The value in full is held to change with every
    /// nudge, and the value inside a dial with every coarse one, the stride a dial is
    /// turned by. A nudge that comes to rest at an end of the range may leave the text
    /// as it was, since the value was already written as that end.
    Unseen { from: f32, to: f32, text: String },
}

/// A rule: whether a specification keeps it, or what showed it does not.
type Law = fn(&Spec<'_>) -> Result<(), Broken>;

/// A form a value is written in.
type Form = fn(&Spec<'_>, f32) -> String;

/// The value in full, as [`Spec::write`] writes it.
fn full(spec: &Spec<'_>, value: f32) -> String {
    spec.write(value)
}

/// The value inside a dial, as [`Spec::write_short`] writes it.
fn short(spec: &Spec<'_>, value: f32) -> String {
    spec.write_short(value)
}

/// Each form a value is written in, with the nudge it is held to: the value in full
/// to a fine nudge, and the value inside a dial, read at a glance and turned by the
/// coarse stride, to a coarse one.
const FORMS: [(Form, Stride); 2] = [(full, Stride::Fine), (short, Stride::Coarse)];

/// The rules in the order they are asked, each named by what it holds.
const LAWS: [Law; 10] = [
    rests,
    spans_the_dial,
    orders_its_ends,
    holds_each_entry_beside_it,
    lands_on_held_values,
    goes_the_way_given,
    moves_off_each_value,
    reads_back,
    keeps,
    shows_each_nudge,
];

/// Whether `spec` keeps every rule. The first one it breaks is handed back.
pub fn check(spec: &Spec<'_>) -> Result<(), Broken> {
    LAWS.iter().try_for_each(|law| law(spec))
}

/// Whether every parameter of a table keeps every rule. The first that breaks one is
/// handed back with the rule.
pub fn check_table<P: Param>() -> Result<(), (P, Broken)> {
    P::ALL
        .iter()
        .try_for_each(|&param| check(param.spec()).map_err(|broken| (param, broken)))
}

/// The values a specification is tried at: its ends, its rest, the places along its
/// dial, and just inside each end both the next number and a tenth of a place.
fn tried<'a>(spec: &'a Spec<'_>) -> impl Iterator<Item = f32> + 'a {
    let Span { low, high } = spec.span();
    let along = (0..=PLACES).map(|at| spec.denormalize(f32::from(at) / f32::from(PLACES)));
    let inside = [
        low.next_up(),
        high.next_down(),
        spec.denormalize(EDGE),
        spec.denormalize(1.0 - EDGE),
    ];
    [low, high, spec.default()]
        .into_iter()
        .chain(along)
        .chain(inside)
}

/// What the specification holds of each value it is tried at, where it holds one.
fn held<'a>(spec: &'a Spec<'_>) -> impl Iterator<Item = f32> + 'a {
    tried(spec).filter_map(|value| spec.check(value).ok())
}

/// Whether a value is at the end a nudge in this direction goes no further than, or
/// past it. That end is the end of the range, or for a step along an order kept
/// elsewhere, the order's own first or last entry, where the order says it ends, and
/// the end of the range where the order ends beyond it.
fn at_end(spec: &Spec<'_>, value: f32, direction: Direction) -> bool {
    let Span { low, high } = match spec.step {
        Step::Along { order, .. } => {
            let Span { low, high } = order.ends();
            Span::new(spec.span.clamp(low), spec.span.clamp(high))
        }
        _ => spec.span(),
    };
    match direction {
        Direction::Down => value <= low,
        Direction::Up => value >= high,
    }
}

fn rests(spec: &Spec<'_>) -> Result<(), Broken> {
    let rest = spec.default();
    match spec.check(rest) {
        Ok(_) => Ok(()),
        Err(refusal) => Err(Broken::Rest { rest, refusal }),
    }
}

fn spans_the_dial(spec: &Spec<'_>) -> Result<(), Broken> {
    let Span { low, high } = spec.span();
    let ends_return = spec.scale() != Scale::Logarithmic
        || (spec.denormalize(0.0) == low && spec.denormalize(1.0) == high);
    if spec.normalize(low) == 0.0 && spec.normalize(high) == 1.0 && ends_return {
        Ok(())
    } else {
        Err(Broken::Ends { low, high })
    }
}

fn orders_its_ends(spec: &Spec<'_>) -> Result<(), Broken> {
    let Step::Along { order, .. } = spec.step else {
        return Ok(());
    };
    let Span { low, high } = order.ends();
    if low <= high {
        Ok(())
    } else {
        Err(Broken::Reversed { low, high })
    }
}

/// A number a hair from an entry, as arithmetic on the entry leaves one, is held as the
/// entry or not at all: a listed parameter holds no value between its entries, and
/// what it holds is written as the entry is.
fn holds_each_entry_beside_it(spec: &Spec<'_>) -> Result<(), Broken> {
    let Scale::Listed(entries) = spec.scale() else {
        return Ok(());
    };
    for &entry in entries {
        for beside in [entry.next_down(), entry.next_up()] {
            match spec.check(beside) {
                Ok(held) if held != entry => {
                    return Err(Broken::Beside {
                        entry,
                        beside,
                        held,
                    });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn lands_on_held_values(spec: &Spec<'_>) -> Result<(), Broken> {
    for from in held(spec) {
        for (direction, stride) in NUDGES {
            let to = spec.nudge(from, direction, stride);
            spec.check(to)
                .map_err(|refusal| Broken::NudgedOut { from, to, refusal })?;
        }
    }
    Ok(())
}

fn goes_the_way_given(spec: &Spec<'_>) -> Result<(), Broken> {
    for from in held(spec) {
        for (direction, stride) in NUDGES {
            let to = spec.nudge(from, direction, stride);
            let back = match direction {
                Direction::Down => to > from,
                Direction::Up => to < from,
            };
            if back {
                return Err(Broken::NudgedBack {
                    from,
                    direction,
                    stride,
                    to,
                });
            }
        }
    }
    Ok(())
}

fn moves_off_each_value(spec: &Spec<'_>) -> Result<(), Broken> {
    for from in held(spec) {
        for (direction, stride) in NUDGES {
            let room = !at_end(spec, from, direction);
            if room && spec.nudge(from, direction, stride) == from {
                return Err(Broken::Stuck {
                    from,
                    direction,
                    stride,
                });
            }
        }
    }
    Ok(())
}

/// What is written of a value reads back as a value written the same way, and no
/// further from the value than a nudge, by the bound [`Broken::ReadBack`] states.
fn reads_back(spec: &Spec<'_>) -> Result<(), Broken> {
    for value in held(spec) {
        for (form, stride) in FORMS {
            let text = form(spec, value);
            let read = spec.read(&text);
            let exact = spec.is_discrete() && stride == Stride::Fine;
            let near = |read: f32| {
                if exact {
                    read == value
                } else {
                    within_a_nudge(spec, value, read, stride)
                }
            };
            if !read.is_ok_and(|read| near(read) && form(spec, read) == text) {
                return Err(Broken::ReadBack { value, text, read });
            }
        }
    }
    Ok(())
}

/// Whether `read` lies between where a nudge of `stride` takes `value` down and where
/// it takes it up, both included. A step that goes the wrong way still reaches as far
/// as it moves, so this rule asks only how far.
fn within_a_nudge(spec: &Spec<'_>, value: f32, read: f32, stride: Stride) -> bool {
    let down = spec.nudge(value, Direction::Down, stride);
    let up = spec.nudge(value, Direction::Up, stride);
    let nearest = down.min(up).min(value);
    let furthest = down.max(up).max(value);
    (nearest..=furthest).contains(&read)
}

fn keeps(spec: &Spec<'_>) -> Result<(), Broken> {
    for value in held(spec) {
        let kept = spec.kept(spec.keep(value));
        if kept != Ok(value) {
            return Err(Broken::Kept { value, kept });
        }
    }
    Ok(())
}

/// A person who nudges a value sees it move, as [`Broken::Unseen`] states. A nudge
/// that lands on a value the parameter does not hold is another rule's.
fn shows_each_nudge(spec: &Spec<'_>) -> Result<(), Broken> {
    let Span { low, high } = spec.span();
    for from in held(spec) {
        for (direction, stride) in NUDGES {
            let to = spec.nudge(from, direction, stride);
            let at_rest = to == from || to == low || to == high;
            if at_rest || spec.check(to).is_err() {
                continue;
            }
            for (form, least) in FORMS {
                let held_to = least == Stride::Fine || stride == Stride::Coarse;
                let text = form(spec, from);
                if held_to && form(spec, to) == text {
                    return Err(Broken::Unseen { from, to, text });
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Scale, Sequence, Snap, Step};
    use crate::unit::{Decibels, Gain, Hertz, Kept, Listed, Note, Plain, Unit};

    const CUTOFF: Spec<'static> =
        Spec::logarithmic(30.0, 20_000.0, &Hertz, Step::ratio(1.1, 1.4)).resting_at(20_000.0);
    const TRIM: Spec<'static> =
        Spec::linear(-24.0, 12.0, &Decibels, Step::quanta(2.0, 1.0, 4.0)).resting_at(0.0);
    const ROOT: Spec<'static> = Spec::whole(0.0, 127.0, &Note, Step::whole(12.0)).resting_at(60.0);

    /// A plain number to four decimals.
    const FOUR: Plain = Plain {
        decimals: 4,
        signed: false,
    };

    /// A plain number to a tenth.
    const TENTHS: Plain = Plain {
        decimals: 1,
        signed: false,
    };

    /// Where in [`LAWS`] the rule that gives this reason is.
    fn rule(broken: &Broken) -> usize {
        match broken {
            Broken::Rest { .. } => 0,
            Broken::Ends { .. } => 1,
            Broken::Reversed { .. } => 2,
            Broken::Beside { .. } => 3,
            Broken::NudgedOut { .. } => 4,
            Broken::NudgedBack { .. } => 5,
            Broken::Stuck { .. } => 6,
            Broken::ReadBack { .. } => 7,
            Broken::Kept { .. } => 8,
            Broken::Unseen { .. } => 9,
        }
    }

    /// That `spec` breaks the rule `broken` names, as `broken` says, and keeps every
    /// other rule.
    #[track_caller]
    fn breaks_only(spec: &Spec<'_>, broken: Broken) {
        let own = rule(&broken);
        assert_eq!(LAWS[own](spec).as_ref(), Err(&broken), "{spec:?}");
        assert_eq!(check(spec), Err(broken), "{spec:?}");
        for (at, law) in LAWS.iter().enumerate() {
            if at != own {
                assert_eq!(law(spec), Ok(()), "rule {at} of {spec:?}");
            }
        }
    }

    /// A unit that writes and reads a number as `plain` does, with a way of its own to
    /// write it in full or inside a dial, to read it, or to keep it.
    #[derive(Debug)]
    struct Faulty {
        plain: Plain,
        full: Option<fn(f32) -> f32>,
        short: Option<fn(f32) -> f32>,
        read: Option<fn(f32) -> f32>,
        keep: Option<fn(f32) -> Kept<'static>>,
    }

    impl Faulty {
        const fn plain(plain: Plain) -> Self {
            Self {
                plain,
                full: None,
                short: None,
                read: None,
                keep: None,
            }
        }
    }

    impl Unit for Faulty {
        fn write(&self, value: f32, span: Span) -> String {
            let shown = self.full.map_or(value, |full| full(value));
            self.plain.write(shown, span)
        }

        fn write_short(&self, value: f32, span: Span) -> String {
            match self.short {
                Some(short) => self.plain.write(short(value), span),
                None => self.write(value, span),
            }
        }

        fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
            let read = self.plain.read(text, span)?;
            Ok(self.read.map_or(read, |reading| reading(read)))
        }

        fn hint(&self) -> &'static str {
            "0"
        }

        fn keep(&self, value: f32) -> Kept<'static> {
            self.keep.map_or(Kept::Number(value), |keep| keep(value))
        }
    }

    /// Writes every value as one text and reads nothing.
    #[derive(Debug)]
    struct Mute;

    impl Unit for Mute {
        fn write(&self, _: f32, _: Span) -> String {
            "?".to_owned()
        }

        fn read(&self, _: &str, _: Span) -> Result<f32, Refusal> {
            Err(Refusal::Unreadable)
        }

        fn hint(&self) -> &'static str {
            "?"
        }
    }

    /// Entries nought to eight, a place at a time.
    #[derive(Debug)]
    struct Counting;

    impl Sequence for Counting {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            (from + by as f32).clamp(0.0, 8.0)
        }
    }

    /// Entries nought to eight, a place at a time, though it gives its ends the wrong
    /// way round.
    #[derive(Debug)]
    struct BackToFront;

    impl Sequence for BackToFront {
        fn ends(&self) -> Span {
            Span::new(8.0, 0.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            Counting.step(from, by)
        }
    }

    /// Steps half a place at a time.
    #[derive(Debug)]
    struct Halfway;

    impl Sequence for Halfway {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            from + 0.5 * by as f32
        }
    }

    /// Steps the way asked for, and inward from an end it is asked past.
    #[derive(Debug)]
    struct Bouncing;

    impl Sequence for Bouncing {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            let by = by as f32;
            let outward = (from == 0.0 && by < 0.0) || (from == 8.0 && by > 0.0);
            if outward {
                from - by
            } else {
                (from + by).clamp(0.0, 8.0)
            }
        }
    }

    /// Steps inward from either end, and the opposite way to the one asked for from
    /// anywhere between.
    #[derive(Debug)]
    struct Wayward;

    impl Sequence for Wayward {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            let by = by as f32;
            let to = if from == 0.0 || from == 8.0 {
                from + by
            } else {
                from - by
            };
            to.clamp(0.0, 8.0)
        }
    }

    /// Entries two to six on a range of nought to eight, as a bank that fills a few of
    /// its slots is: from outside them a step lands on the nearest entry the way asked,
    /// and none goes past them.
    #[derive(Debug)]
    struct Inner;

    impl Sequence for Inner {
        fn ends(&self) -> Span {
            Span::new(2.0, 6.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            let by = by as f32;
            if by == 0.0 || (by > 0.0 && from >= 6.0) || (by < 0.0 && from <= 2.0) {
                from
            } else if from < 2.0 {
                (1.0 + by).min(6.0)
            } else if from > 6.0 {
                (7.0 + by).max(2.0)
            } else {
                (from + by).clamp(2.0, 6.0)
            }
        }
    }

    /// Steps one place at a time, but not up from four by one place.
    #[derive(Debug)]
    struct Sticking;

    impl Sequence for Sticking {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            if from == 4.0 && by == 1 {
                from
            } else {
                (from + by as f32).clamp(0.0, 8.0)
            }
        }
    }

    /// Entries nought to eight, though a step up goes no further than six.
    #[derive(Debug)]
    struct Stopping;

    impl Sequence for Stopping {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            let to = from + by as f32;
            if by > 0 {
                to.min(6.0).max(from)
            } else {
                to.max(0.0)
            }
        }
    }

    /// Entries nought to eight, a fine step at a time; a coarse step of two places goes
    /// one place the other way, where there is a place there.
    #[derive(Debug)]
    struct BackwardCoarse;

    impl Sequence for BackwardCoarse {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            let by = by as f32;
            if by.abs() != 2.0 {
                return (from + by).clamp(0.0, 8.0);
            }
            let back = from - by / 2.0;
            if (0.0..=8.0).contains(&back) {
                back
            } else {
                from + by / 2.0
            }
        }
    }

    /// Entries nought to eight, a fine step at a time; a coarse step stays.
    #[derive(Debug)]
    struct StillCoarse;

    impl Sequence for StillCoarse {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            if by.abs() == 2 {
                from
            } else {
                (from + by as f32).clamp(0.0, 8.0)
            }
        }
    }

    /// Entries nought to eight, a fine step at a time; a coarse step goes a place and a
    /// half.
    #[derive(Debug)]
    struct HalfCoarse;

    impl Sequence for HalfCoarse {
        fn ends(&self) -> Span {
            Span::new(0.0, 8.0)
        }

        fn step(&self, from: f32, by: i32) -> f32 {
            let by = by as f32;
            let to = if by.abs() == 2.0 {
                from + by * 0.75
            } else {
                from + by
            };
            to.clamp(0.0, 8.0)
        }
    }

    fn along(order: &dyn Sequence) -> Step<'_> {
        Step::Along {
            order,
            fine: 1,
            coarse: 2,
        }
    }

    #[test]
    fn a_specification_of_each_scale_keeps_every_rule() {
        for spec in [CUTOFF, TRIM, ROOT, Spec::SHARE, Spec::toggle()] {
            assert_eq!(check(&spec), Ok(()), "{spec:?}");
        }
    }

    #[test]
    fn a_nudge_along_an_order_goes_no_further_than_the_order() {
        // From the last entry, or past it, a nudge up stays; likewise down from the
        // first. Between them every nudge moves.
        let inner = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Inner));
        assert_eq!(check(&inner), Ok(()));
        assert_eq!(inner.nudge(6.0, Direction::Up, Stride::Fine), 6.0);
        assert_eq!(inner.nudge(1.0, Direction::Down, Stride::Fine), 1.0);
        assert_eq!(inner.nudge(1.0, Direction::Up, Stride::Fine), 2.0);
        // An order that ends past the range ends where the range does: from the top of
        // the range a nudge up stays, and from the bottom a nudge down.
        for (low, high) in [(0.0, 6.0), (2.0, 8.0), (2.0, 6.0)] {
            let narrower = Spec::whole(low, high, &Plain::COUNT, along(&Counting));
            assert_eq!(check(&narrower), Ok(()), "{low} to {high}");
        }
        // An order that says it ends at eight and stops at six sticks inside itself.
        let stopping = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Stopping));
        breaks_only(
            &stopping,
            Broken::Stuck {
                from: 6.0,
                direction: Direction::Up,
                stride: Stride::Fine,
            },
        );
    }

    #[test]
    fn a_rest_that_is_not_held_is_found() {
        // Every constructor refuses such a rest, so it is made a field at a time.
        let resting_past = Spec {
            default: 13.0,
            ..TRIM
        };
        let refusal = Refusal::OutOfRange(TRIM.span());
        breaks_only(
            &resting_past,
            Broken::Rest {
                rest: 13.0,
                refusal,
            },
        );
    }

    #[test]
    fn a_range_whose_ends_are_not_the_ends_of_its_dial_is_found() {
        // The fader's law on a range that stops at unity, which the law places three
        // quarters of the way along. Every constructor gives the law its own range.
        let short_fader = Spec {
            span: Span::new(0.0, 1.0),
            default: 1.0,
            scale: Scale::Fader,
            unit: &Gain,
            step: Step::decibels(1.0, 3.0),
        };
        let ends = Broken::Ends {
            low: 0.0,
            high: 1.0,
        };
        breaks_only(&short_fader, ends);
    }

    #[test]
    fn an_order_that_gives_its_ends_the_wrong_way_round_is_found() {
        // Every value would be at an end, and a nudge that stuck anywhere would pass.
        let back_to_front = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&BackToFront));
        breaks_only(
            &back_to_front,
            Broken::Reversed {
                low: 8.0,
                high: 0.0,
            },
        );
    }

    #[test]
    fn a_number_beside_an_entry_that_is_held_as_another_is_found() {
        // Two entries nearer each other than a number is to the entry it is held as:
        // the number below the second is held as the first.
        const PLACES: Plain = Plain {
            decimals: 6,
            signed: false,
        };
        const CROWDED: Listed = Listed::new(&[0.0, 1.0, 1.000_05, 2.0], &PLACES);
        let crowded = Spec::listed(&CROWDED);
        let entry = 1.000_05_f32;
        breaks_only(
            &crowded,
            Broken::Beside {
                entry,
                beside: entry.next_down(),
                held: 1.0,
            },
        );
    }

    #[test]
    fn a_nudge_onto_a_value_that_is_not_held_is_found() {
        // A nudge is held to the range, and has still to land on a value that is held.
        let halfway = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Halfway));
        let refusal = Refusal::NotWhole;
        breaks_only(
            &halfway,
            Broken::NudgedOut {
                from: 0.0,
                to: 0.5,
                refusal,
            },
        );
        // Coarse nudges are held to it as fine ones are.
        let half_coarse = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&HalfCoarse));
        breaks_only(
            &half_coarse,
            Broken::NudgedOut {
                from: 0.0,
                to: 1.5,
                refusal,
            },
        );
    }

    #[test]
    fn a_nudge_the_wrong_way_is_found_at_an_end_and_inside_the_range() {
        let bouncing = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Bouncing));
        breaks_only(
            &bouncing,
            Broken::NudgedBack {
                from: 0.0,
                direction: Direction::Down,
                stride: Stride::Fine,
                to: 1.0,
            },
        );
        let wayward = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Wayward));
        breaks_only(
            &wayward,
            Broken::NudgedBack {
                from: 1.0,
                direction: Direction::Down,
                stride: Stride::Fine,
                to: 2.0,
            },
        );
        let backward = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&BackwardCoarse));
        breaks_only(
            &backward,
            Broken::NudgedBack {
                from: 0.0,
                direction: Direction::Down,
                stride: Stride::Coarse,
                to: 1.0,
            },
        );
    }

    #[test]
    fn a_nudge_that_leaves_a_value_where_it_was_is_found() {
        // A ratio of whole numbers rounded back to the number it multiplied.
        let rounded = Spec::whole(
            1.0,
            16.0,
            &Plain::COUNT,
            Step::snapped_ratio(1.04, 1.4, Snap::Whole),
        );
        breaks_only(
            &rounded,
            Broken::Stuck {
                from: 1.0,
                direction: Direction::Up,
                stride: Stride::Fine,
            },
        );
        // A ratio on a range from zero never moves a value off zero.
        let from_zero = Spec::linear(0.0, 8.0, &FOUR, Step::ratio(1.1, 1.4));
        assert_eq!(
            check(&from_zero),
            Err(Broken::Stuck {
                from: 0.0,
                direction: Direction::Up,
                stride: Stride::Fine,
            })
        );
        // An order that stops short of its own last entry.
        let sticking = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Sticking));
        breaks_only(
            &sticking,
            Broken::Stuck {
                from: 4.0,
                direction: Direction::Up,
                stride: Stride::Fine,
            },
        );
        // Coarse nudges are held to it as fine ones are.
        let still = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&StillCoarse));
        breaks_only(
            &still,
            Broken::Stuck {
                from: 0.0,
                direction: Direction::Up,
                stride: Stride::Coarse,
            },
        );
    }

    #[test]
    fn a_text_that_does_not_read_back_as_its_value_is_found() {
        // A unit that writes a share as hundredths and reads them as the share.
        const UNSCALED: Faulty = Faulty {
            read: Some(|hundredths| hundredths * 100.0),
            ..Faulty::plain(FOUR)
        };
        let unscaled = Spec::linear(0.0, 1.0, &UNSCALED, Step::HUNDREDTHS);
        breaks_only(
            &unscaled,
            Broken::ReadBack {
                value: 1.0,
                text: "1.0000".to_owned(),
                read: Err(Refusal::OutOfRange(Span::new(0.0, 1.0))),
            },
        );
        // A unit that reads a little more than it writes, within a nudge: what is typed
        // as it is shown is shown another way.
        const NEARBY: Faulty = Faulty {
            read: Some(|value| value + 0.004),
            ..Faulty::plain(FOUR)
        };
        let nearby = Spec::linear(0.0, 8.0, &NEARBY, Step::add(0.01, 0.1));
        breaks_only(
            &nearby,
            Broken::ReadBack {
                value: 0.0,
                text: "0.0000".to_owned(),
                read: Ok(0.004),
            },
        );
        let mute = Spec::linear(0.0, 8.0, &Mute, Step::whole(1.0));
        let text = "?".to_owned();
        let read = Err(Refusal::Unreadable);
        let broken = Broken::ReadBack {
            value: 0.0,
            text,
            read,
        };
        assert_eq!(check(&mute), Err(broken));
    }

    #[test]
    fn a_text_that_reads_back_further_than_a_nudge_from_its_value_is_found() {
        // Each of these reads back as a value written the same way. One writes every
        // value as 1.
        const ONE: Faulty = Faulty {
            full: Some(|_| 1.0),
            ..Faulty::plain(FOUR)
        };
        let one = Spec::linear(0.0, 8.0, &ONE, Step::add(0.01, 0.1));
        assert_eq!(
            check(&one),
            Err(Broken::ReadBack {
                value: 0.0,
                text: "1.0000".to_owned(),
                read: Ok(1.0),
            })
        );
        // Tenths of a value nudged by hundredths: 0.02 is written 0.0.
        const COARSE: Faulty = Faulty::plain(TENTHS);
        let coarse = Spec::linear(0.0, 8.0, &COARSE, Step::add(0.01, 0.1));
        assert_eq!(
            check(&coarse),
            Err(Broken::ReadBack {
                value: 0.02,
                text: "0.0".to_owned(),
                read: Ok(0.0),
            })
        );
        // A dial is held to a coarse nudge: one that shows the nearest ten, turned by
        // one at a time, shows a value past a turn above nothing as nothing.
        const TENS: Faulty = Faulty {
            short: Some(|value| (value / 10.0).round() * 10.0),
            ..Faulty::plain(Plain::SIGNED)
        };
        let tens = Spec::linear(0.0, 20.0, &TENS, Step::add(0.1, 1.0));
        assert_eq!(
            check(&tens),
            Err(Broken::ReadBack {
                value: tens.denormalize(21.0 / 400.0),
                text: "0.00".to_owned(),
                read: Ok(0.0),
            })
        );
        // A whole number is read back as itself, not merely within a nudge of it: here
        // each odd number is written as the even one below it.
        const PAIRS: Faulty = Faulty {
            full: Some(|value| (value / 2.0).floor() * 2.0),
            ..Faulty::plain(Plain::COUNT)
        };
        let pairs = Spec::whole(0.0, 16.0, &PAIRS, Step::whole(4.0));
        assert_eq!(
            check(&pairs),
            Err(Broken::ReadBack {
                value: 1.0,
                text: "0".to_owned(),
                read: Ok(0.0),
            })
        );
        // Values just inside an end are tried: here only the last number below the top
        // is written as nothing.
        const TOPPLED: Faulty = Faulty {
            full: Some(|value| {
                if value > 7.999 && value < 8.0 {
                    0.0
                } else {
                    value
                }
            }),
            ..Faulty::plain(FOUR)
        };
        let toppled = Spec::linear(0.0, 8.0, &TOPPLED, Step::add(0.01, 0.1));
        let below_top = 8.0_f32.next_down();
        assert_eq!(
            check(&toppled),
            Err(Broken::ReadBack {
                value: below_top,
                text: "0.0000".to_owned(),
                read: Ok(0.0),
            })
        );
        // Likewise the first number above the bottom.
        const LIFTED: Faulty = Faulty {
            full: Some(|value| {
                if value > 0.0 && value < 1e-6 {
                    5.0
                } else {
                    value
                }
            }),
            ..Faulty::plain(FOUR)
        };
        let lifted = Spec::linear(0.0, 8.0, &LIFTED, Step::add(0.01, 0.1));
        breaks_only(
            &lifted,
            Broken::ReadBack {
                value: 0.0_f32.next_up(),
                text: "5.0000".to_owned(),
                read: Ok(5.0),
            },
        );
        // And a tenth of a place inside each end, between the next number and the
        // first place along the dial.
        const EDGED: Faulty = Faulty {
            full: Some(|value| {
                if (0.001..0.003).contains(&value) || (7.997..7.999).contains(&value) {
                    5.0
                } else {
                    value
                }
            }),
            ..Faulty::plain(FOUR)
        };
        let edged = Spec::linear(0.0, 8.0, &EDGED, Step::add(0.01, 0.1));
        breaks_only(
            &edged,
            Broken::ReadBack {
                value: edged.denormalize(EDGE),
                text: "5.0000".to_owned(),
                read: Ok(5.0),
            },
        );
        // The rest is tried, wherever it lies between the places along the dial.
        const RESTLESS: Faulty = Faulty {
            full: Some(|value| {
                if (3.305..3.315).contains(&value) {
                    5.0
                } else {
                    value
                }
            }),
            ..Faulty::plain(FOUR)
        };
        let restless = Spec::linear(0.0, 8.0, &RESTLESS, Step::add(0.01, 0.1)).resting_at(3.31);
        breaks_only(
            &restless,
            Broken::ReadBack {
                value: 3.31,
                text: "5.0000".to_owned(),
                read: Ok(5.0),
            },
        );
    }

    #[test]
    fn a_value_that_is_not_kept_as_itself_is_found() {
        const FORGETFUL: Faulty = Faulty {
            keep: Some(|_| Kept::Switch(true)),
            ..Faulty::plain(Plain::COUNT)
        };
        let forgetful = Spec::whole(0.0, 8.0, &FORGETFUL, Step::whole(1.0));
        let kept = Err(Refusal::Unreadable);
        breaks_only(&forgetful, Broken::Kept { value: 0.0, kept });
        // What is kept is compared exactly, however finely it is written.
        const SHAVED: Faulty = Faulty {
            keep: Some(|value| Kept::Number(value * (1.0 - 1e-6))),
            ..Faulty::plain(FOUR)
        };
        let shaved = Spec::linear(0.0, 8.0, &SHAVED, Step::add(0.01, 0.1));
        let kept = Ok(8.0 * (1.0 - 1e-6));
        breaks_only(&shaved, Broken::Kept { value: 8.0, kept });
    }

    #[test]
    fn a_nudge_that_leaves_what_is_written_as_it_was_is_found() {
        // A dial that shows the even number nearest the value, turned by one at a
        // time, shows a value as near as a turn, and not every turn.
        const EVENS: Faulty = Faulty {
            short: Some(|value| (value / 2.0).round() * 2.0),
            ..Faulty::plain(Plain::SIGNED)
        };
        let evens = Spec::linear(0.0, 8.0, &EVENS, Step::add(0.1, 1.0));
        breaks_only(
            &evens,
            Broken::Unseen {
                from: 8.0,
                to: 7.0,
                text: "+8.00".to_owned(),
            },
        );
        // A value written to the nearest two hundredths and nudged by one hundredth is
        // as near as a nudge, and not every nudge shows in full.
        const DOUBLES: Faulty = Faulty {
            full: Some(|value| (value * 50.0).round() / 50.0),
            ..Faulty::plain(FOUR)
        };
        let doubles = Spec::linear(0.0, 8.0, &DOUBLES, Step::add(0.01, 0.1));
        breaks_only(
            &doubles,
            Broken::Unseen {
                from: 8.0,
                to: 7.99,
                text: "8.0000".to_owned(),
            },
        );
    }
}
