//! What holds of every specification, whatever its range, scale, unit and step. A
//! parameter table's tests ask it of each parameter the table names, so a table is
//! held to the rules and not to a list of the texts it once wrote.

use super::{Direction, Param, Refusal, Span, Spec, Stride};

/// How many places along the dial a specification is tried at.
const PLACES: u16 = 400;

/// A rule a specification broke, with what showed it.
#[derive(Clone, Debug, PartialEq)]
pub enum Broken {
    /// It rests at a value it does not hold.
    Rest { rest: f32, refusal: Refusal },
    /// An end of its range is not an end of its dial.
    Ends { low: f32, high: f32 },
    /// A value it holds is written as a text that is not read, or that reads as a
    /// value written another way.
    ReadBack {
        value: f32,
        text: String,
        read: Result<f32, Refusal>,
    },
    /// A value it holds is not kept and given back as a value written the same way.
    Kept {
        value: f32,
        kept: Result<f32, Refusal>,
    },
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
        to: f32,
    },
}

/// Whether `spec` keeps every rule. The first one it breaks is handed back.
pub fn check(spec: &Spec<'_>) -> Result<(), Broken> {
    let Span { low, high } = spec.span();
    let rest = spec.default();
    spec.check(rest)
        .map_err(|refusal| Broken::Rest { rest, refusal })?;
    if spec.normalize(low) != 0.0 || spec.normalize(high) != 1.0 {
        return Err(Broken::Ends { low, high });
    }
    let along = (0..=PLACES).map(|at| spec.denormalize(f32::from(at) / f32::from(PLACES)));
    for value in along.chain([low, high, rest]) {
        if spec.check(value).is_ok() {
            reads_back(spec, value)?;
            keeps(spec, value)?;
        }
        nudges(spec, value)?;
    }
    nudges(spec, f32::NAN)
}

/// Whether every parameter of a table keeps every rule. The first that breaks one is
/// handed back with the rule.
pub fn check_table<P: Param>() -> Result<(), (P, Broken)> {
    P::ALL
        .iter()
        .try_for_each(|&param| check(param.spec()).map_err(|broken| (param, broken)))
}

fn reads_back<'a>(spec: &Spec<'a>, value: f32) -> Result<(), Broken> {
    let forms: [fn(&Spec<'a>, f32) -> String; 2] = [Spec::write, Spec::write_short];
    for form in forms {
        let text = form(spec, value);
        let read = spec.read(&text);
        if !read.is_ok_and(|read| form(spec, read) == text) {
            return Err(Broken::ReadBack { value, text, read });
        }
    }
    Ok(())
}

fn keeps(spec: &Spec<'_>, value: f32) -> Result<(), Broken> {
    let kept = spec.kept(spec.keep(value));
    if kept.is_ok_and(|kept| spec.write(kept) == spec.write(value)) {
        Ok(())
    } else {
        Err(Broken::Kept { value, kept })
    }
}

fn nudges(spec: &Spec<'_>, from: f32) -> Result<(), Broken> {
    for direction in [Direction::Down, Direction::Up] {
        for stride in [Stride::Fine, Stride::Coarse] {
            let to = spec.nudge(from, direction, stride);
            spec.check(to)
                .map_err(|refusal| Broken::NudgedOut { from, to, refusal })?;
            let back = match direction {
                Direction::Up => to < from,
                Direction::Down => to > from,
            };
            if back {
                return Err(Broken::NudgedBack {
                    from,
                    direction,
                    to,
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Sequence, Step};
    use crate::unit::{Decibels, Hertz, Kept, Note, Plain, Unit};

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

    /// Writes and reads a plain number, and keeps every value as a switch.
    #[derive(Debug)]
    struct Forgetful;

    impl Unit for Forgetful {
        fn write(&self, value: f32, span: Span) -> String {
            Plain::COUNT.write(value, span)
        }

        fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
            Plain::COUNT.read(text, span)
        }

        fn hint(&self) -> &'static str {
            "0"
        }

        fn keep(&self, _: f32) -> Kept<'static> {
            Kept::Switch(true)
        }
    }

    /// Steps the opposite way to the one asked for.
    #[derive(Debug)]
    struct Contrary;

    impl Sequence for Contrary {
        fn step(&self, from: f32, by: i32) -> f32 {
            (from - by as f32).clamp(0.0, 8.0)
        }
    }

    /// Steps half a place at a time.
    #[derive(Debug)]
    struct Halfway;

    impl Sequence for Halfway {
        fn step(&self, from: f32, by: i32) -> f32 {
            from + 0.5 * by as f32
        }
    }

    #[test]
    fn a_specification_of_each_scale_keeps_every_rule() {
        const CUTOFF: Spec<'static> =
            Spec::logarithmic(30.0, 20_000.0, &Hertz, Step::ratio(1.1, 1.4)).resting_at(20_000.0);
        const TRIM: Spec<'static> =
            Spec::linear(-24.0, 12.0, &Decibels, Step::quanta(2.0, 1.0, 4.0)).resting_at(0.0);
        const ROOT: Spec<'static> =
            Spec::whole(0.0, 127.0, &Note, Step::whole(12.0)).resting_at(60.0);
        for spec in [CUTOFF, TRIM, ROOT, Spec::SHARE, Spec::toggle()] {
            assert_eq!(check(&spec), Ok(()), "{spec:?}");
        }
    }

    #[test]
    fn a_text_that_does_not_read_back_is_found() {
        let mute = Spec::linear(0.0, 8.0, &Mute, Step::whole(1.0));
        assert!(matches!(
            check(&mute),
            Err(Broken::ReadBack { value, read: Err(Refusal::Unreadable), .. }) if value == 0.0
        ));
    }

    #[test]
    fn a_value_that_is_not_kept_as_itself_is_found() {
        let forgetful = Spec::whole(0.0, 8.0, &Forgetful, Step::whole(1.0));
        assert!(matches!(
            check(&forgetful),
            Err(Broken::Kept { value, kept: Err(Refusal::Unreadable) }) if value == 0.0
        ));
    }

    #[test]
    fn a_nudge_the_wrong_way_or_onto_a_value_that_is_not_held_is_found() {
        let along = |order| Step::Along {
            order,
            fine: 1,
            coarse: 2,
        };
        let contrary = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Contrary));
        assert_eq!(
            check(&contrary),
            Err(Broken::NudgedBack {
                from: 0.0,
                direction: Direction::Down,
                to: 1.0
            })
        );
        // A nudge is held to the range, and has still to land on a value that is held.
        let halfway = Spec::whole(0.0, 8.0, &Plain::COUNT, along(&Halfway));
        assert_eq!(
            check(&halfway),
            Err(Broken::NudgedOut {
                from: 0.0,
                to: 0.5,
                refusal: Refusal::NotWhole,
            })
        );
    }
}
