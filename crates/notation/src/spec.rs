//! What a parameter's value may be: its range, how it lies along a dial, how it
//! is written and read, and how far a nudge moves it.
//!
//! A parameter is described once, as a [`Spec`]. Every operation on its value is
//! implemented here, so no parameter carries its own arithmetic or its own text.

use crate::choice::ChoiceEnum;
use crate::unit::{Choice, Kept, Listed, NoteValue, Toggle, Unit};
use cadence_dsp::gain::{
    channel_gain_to_norm, norm_to_channel_gain, nudge_channel_gain_db, MAX_CHANNEL_GAIN,
};
use cadence_dsp::taper::{log_to_norm, norm_to_log};
use std::fmt;
use std::num::NonZeroUsize;

pub mod laws;

/// How close to a whole number a value on a [`Scale::Whole`] must be.
const WHOLE_TOLERANCE: f32 = 1e-4;

/// How close to an entry a value on a [`Scale::Listed`] must be.
pub(crate) const LISTED_TOLERANCE: f32 = 1e-4;

/// An inclusive range of native values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub low: f32,
    pub high: f32,
}

impl Span {
    pub const fn new(low: f32, high: f32) -> Self {
        Self { low, high }
    }

    pub fn contains(self, value: f32) -> bool {
        (self.low..=self.high).contains(&value)
    }

    pub fn clamp(self, value: f32) -> f32 {
        value.clamp(self.low, self.high)
    }

    pub fn width(self) -> f32 {
        self.high - self.low
    }

    /// The largest distance from zero the range reaches.
    pub fn reach(self) -> f32 {
        self.low.abs().max(self.high.abs())
    }
}

/// How native values lie along a dial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale<'a> {
    /// Evenly.
    Linear,
    /// By ratio: equal turns multiply the value by equal amounts.
    Logarithmic,
    /// Evenly, and only on whole numbers.
    Whole,
    /// Evenly, and only on a grid of `per_unit` places to one.
    Grid { per_unit: f32 },
    /// Only these values, evenly spaced.
    Listed(&'a [f32]),
    /// By the channel fader law, from silence to the fader's ceiling.
    Fader,
}

/// How a multiplied value is tidied after a [`Step::Ratio`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snap {
    /// Left as it is.
    None,
    /// To the nearest whole number.
    Whole,
    /// To a tenth below ten, to a whole number from ten up.
    TenthsBelowTen,
}

impl Snap {
    fn apply(self, value: f32) -> f32 {
        match self {
            Self::None => value,
            Self::Whole => value.round(),
            Self::TenthsBelowTen if value < 10.0 => (value * 10.0).round() / 10.0,
            Self::TenthsBelowTen => value.round(),
        }
    }
}

/// A parameter: one of the closed set its owner's table names, with the one
/// specification of the values it takes. Whatever writes, reads, checks or nudges a
/// value of it asks here and nowhere else.
///
/// The specification is lent for as long as the program runs, so a table can only
/// hand out one made when the program was built: nothing is made, and nothing is
/// checked, when it is asked for. One made as it is asked for does not compile:
///
/// ```compile_fail,E0515
/// use cadence_notation::spec::{Spec, Step};
/// use cadence_notation::unit::Decibels;
/// fn trim() -> &'static Spec<'static> {
///     &Spec::linear(-24.0, 12.0, &Decibels, Step::HUNDREDTHS)
/// }
/// ```
///
/// The same specification made when the program is built does:
///
/// ```
/// use cadence_notation::spec::{Spec, Step};
/// use cadence_notation::unit::Decibels;
/// fn trim() -> &'static Spec<'static> {
///     const { &Spec::linear(-24.0, 12.0, &Decibels, Step::HUNDREDTHS) }
/// }
/// assert_eq!(trim().default(), -24.0);
/// ```
pub trait Param: ChoiceEnum {
    fn spec(self) -> &'static Spec<'static>;
}

/// An order of values that someone else keeps, such as a catalog.
pub trait Sequence: fmt::Debug {
    /// The entry `by` places after `from`, stopping at either end.
    fn step(&self, from: f32, by: i32) -> f32;
}

/// How far one nudge moves a value. Each rule has a fine and a coarse amount.
#[derive(Clone, Copy, Debug)]
pub enum Step<'a> {
    /// Snap to a grid of `per_unit` cells to one, then move by a count of cells.
    Quanta {
        per_unit: f32,
        fine: f32,
        coarse: f32,
    },
    /// Snap to the grid of the amount itself, then move by one amount.
    Grid { fine: f32, coarse: f32 },
    /// Add the amount.
    Add { fine: f32, coarse: f32 },
    /// Add this fraction of the whole range.
    Fraction { fine: f32, coarse: f32 },
    /// Multiply or divide by the amount.
    Ratio { fine: f32, coarse: f32, snap: Snap },
    /// Move a linear gain by this many decibels.
    Decibels { fine: f32, coarse: f32 },
    /// Move this many places along an order kept elsewhere.
    Along {
        order: &'a dyn Sequence,
        fine: i32,
        coarse: i32,
    },
}

impl Step<'static> {
    /// Hundredths, five at a coarse step: how a share is nudged.
    pub const HUNDREDTHS: Self = Self::quanta(100.0, 1.0, 5.0);

    pub const fn quanta(per_unit: f32, fine: f32, coarse: f32) -> Self {
        Self::Quanta {
            per_unit,
            fine,
            coarse,
        }
    }

    /// One whole number at a time, or `coarse` of them.
    pub const fn whole(coarse: f32) -> Self {
        Self::quanta(1.0, 1.0, coarse)
    }

    pub const fn grid(fine: f32, coarse: f32) -> Self {
        Self::Grid { fine, coarse }
    }

    pub const fn add(fine: f32, coarse: f32) -> Self {
        Self::Add { fine, coarse }
    }

    pub const fn fraction(fine: f32, coarse: f32) -> Self {
        Self::Fraction { fine, coarse }
    }

    pub const fn ratio(fine: f32, coarse: f32) -> Self {
        Self::Ratio {
            fine,
            coarse,
            snap: Snap::None,
        }
    }

    pub const fn snapped_ratio(fine: f32, coarse: f32, snap: Snap) -> Self {
        Self::Ratio { fine, coarse, snap }
    }

    pub const fn decibels(fine: f32, coarse: f32) -> Self {
        Self::Decibels { fine, coarse }
    }
}

/// Which way a nudge moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
}

impl Direction {
    const fn sign(self) -> f32 {
        match self {
            Self::Down => -1.0,
            Self::Up => 1.0,
        }
    }
}

/// How far a nudge moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stride {
    Fine,
    Coarse,
}

impl Stride {
    fn pick<T>(self, fine: T, coarse: T) -> T {
        match self {
            Self::Fine => fine,
            Self::Coarse => coarse,
        }
    }
}

/// Why a value or a typed text was not accepted. It carries the facts; whoever
/// shows it to a person chooses the words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    /// Nothing was typed.
    Empty,
    /// The text is not a value in this unit.
    Unreadable,
    /// The text names a unit this parameter is not measured in.
    WrongUnit,
    /// The value is not a finite number.
    NotFinite,
    /// The value lies outside the range.
    OutOfRange(Span),
    /// The value is not a whole number.
    NotWhole,
    /// The value is not one of the listed values.
    NotListed,
    /// The value lies between two places of the grid it is held on.
    NotOnGrid,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("no value given"),
            Self::Unreadable => f.write_str("not a value in this unit"),
            Self::WrongUnit => f.write_str("a different unit"),
            Self::NotFinite => f.write_str("not a finite number"),
            Self::OutOfRange(span) => write!(f, "outside {}..={}", span.low, span.high),
            Self::NotWhole => f.write_str("not a whole number"),
            Self::NotListed => f.write_str("not one of the listed values"),
            Self::NotOnGrid => f.write_str("between two of the values it holds"),
        }
    }
}

impl std::error::Error for Refusal {}

/// Everything about a parameter's value.
///
/// A specification that cannot hold is refused where it is made: a range that does
/// not run from a lower finite value to a higher one, so a choice of one member; a
/// value spread by ratio that reaches zero; a whole range whose ends are not whole;
/// a range on a grid whose ends are not on it; and a rest that is not a value the
/// parameter can hold. The constructors are
/// `const`, so a table written as a constant does not compile with such an entry,
/// and one made while the program runs panics where it is made.
///
/// ```
/// use cadence_notation::spec::{Spec, Step};
/// use cadence_notation::unit::Decibels;
/// const TRIM: Spec<'static> =
///     Spec::linear(-24.0, 12.0, &Decibels, Step::whole(1.0)).resting_at(0.0);
/// assert_eq!(TRIM.default(), 0.0);
/// ```
///
/// ```compile_fail
/// use cadence_notation::spec::{Spec, Step};
/// use cadence_notation::unit::Decibels;
/// const TRIM: Spec<'static> =
///     Spec::linear(12.0, -24.0, &Decibels, Step::whole(1.0)).resting_at(0.0);
/// assert_eq!(TRIM.default(), 0.0);
/// ```
///
/// ```compile_fail
/// use cadence_notation::spec::{Spec, Step};
/// use cadence_notation::unit::Decibels;
/// const TRIM: Spec<'static> =
///     Spec::linear(-24.0, 12.0, &Decibels, Step::whole(1.0)).resting_at(18.0);
/// assert_eq!(TRIM.default(), 0.0);
/// ```
///
/// ```compile_fail
/// use cadence_notation::spec::Spec;
/// cadence_notation::define_choice_enum! {
///     pub enum Alone {
///         Only => ("only", "Only"),
///     }
/// }
/// const ALONE: Spec<'static> = Spec::choice::<Alone>();
/// assert_eq!(ALONE.default(), 0.0);
/// ```
///
/// ```compile_fail
/// use cadence_notation::spec::Spec;
/// const SYNCED: Spec<'static> = Spec::note_values(0.1, 32.0);
/// assert_eq!(SYNCED.default(), 0.1);
/// ```
///
/// ```compile_fail
/// use cadence_notation::spec::Spec;
/// use cadence_notation::unit::Listed;
/// const FALLING: Listed = Listed::new(&[2.0, 1.0], &cadence_notation::unit::Plain::COUNT);
/// const DIVISION: Spec<'static> = Spec::listed(&FALLING);
/// assert_eq!(DIVISION.default(), 2.0);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Spec<'a> {
    span: Span,
    default: f32,
    scale: Scale<'a>,
    unit: &'a dyn Unit,
    step: Step<'a>,
}

impl Spec<'static> {
    /// A share from nothing to all, read as a percentage.
    pub const SHARE: Self = Self::linear(0.0, 1.0, &crate::unit::Percent::PLAIN, Step::HUNDREDTHS);

    /// A length locked to the tempo, from `low` to `high` steps: only the places of
    /// [`NoteValue`]'s grid, every 64th note and every triplet down to a triplet 64th,
    /// written as their note values. A fine nudge moves it a 64th note and a coarse one
    /// a step, from wherever on the grid it is, triplets included.
    pub const fn note_values(low: f32, high: f32) -> Self {
        let places = NoteValue::PLACES_PER_STEP;
        // A step is four 64th notes.
        let step = Step::quanta(places, places / 4.0, places);
        let grid = Scale::Grid { per_unit: places };
        Self::new(Span::new(low, high), grid, &NoteValue, step)
    }
}

impl<'a> Spec<'a> {
    /// A value spread evenly from `low` to `high`.
    pub const fn linear(low: f32, high: f32, unit: &'a dyn Unit, step: Step<'a>) -> Self {
        Self::new(Span::new(low, high), Scale::Linear, unit, step)
    }

    /// A positive value spread by ratio from `low` to `high`.
    pub const fn logarithmic(low: f32, high: f32, unit: &'a dyn Unit, step: Step<'a>) -> Self {
        Self::new(Span::new(low, high), Scale::Logarithmic, unit, step)
    }

    /// A whole number from `low` to `high`.
    pub const fn whole(low: f32, high: f32, unit: &'a dyn Unit, step: Step<'a>) -> Self {
        Self::new(Span::new(low, high), Scale::Whole, unit, step)
    }

    /// One of a list of values, written and read by the list's unit.
    pub const fn listed(list: &'a Listed) -> Self {
        let values = list.values();
        Self::new(
            Span::new(values[0], values[values.len() - 1]),
            Scale::Listed(values),
            list,
            Step::Along {
                order: list,
                fine: 1,
                coarse: 1,
            },
        )
    }

    /// A linear channel gain on the fader law.
    pub const fn fader(unit: &'a dyn Unit, step: Step<'a>) -> Self {
        Self::new(Span::new(0.0, MAX_CHANNEL_GAIN), Scale::Fader, unit, step)
    }

    const fn new(span: Span, scale: Scale<'a>, unit: &'a dyn Unit, step: Step<'a>) -> Self {
        let Span { low, high } = span;
        assert!(
            low.is_finite() && high.is_finite() && low < high,
            "a parameter's range runs from a lower number to a higher one"
        );
        match scale {
            Scale::Logarithmic => assert!(low > 0.0, "a value spread by ratio stays above zero"),
            Scale::Whole => assert!(
                is_whole(low) && is_whole(high),
                "a range of whole numbers has whole ends"
            ),
            Scale::Grid { per_unit } => assert!(
                per_unit.is_finite()
                    && per_unit > 0.0
                    && is_whole(low * per_unit)
                    && is_whole(high * per_unit),
                "a range on a grid has its ends on the grid"
            ),
            Scale::Linear | Scale::Listed(_) | Scale::Fader => {}
        }
        Self {
            span,
            default: low,
            scale,
            unit,
            step,
        }
    }

    /// The same parameter resting at `default` instead of at the bottom of its range.
    /// It is for a constant, where a value the parameter cannot hold stops the build;
    /// a resting value known only as the program runs goes to
    /// [`Self::try_resting_at`].
    ///
    /// # Panics
    ///
    /// When the parameter cannot hold `default`.
    pub const fn resting_at(mut self, default: f32) -> Self {
        let rest = self.settled(default);
        assert!(rest.is_ok(), "a parameter rests at a value it can hold");
        if let Ok(rest) = rest {
            self.default = rest;
        }
        self
    }

    /// The same parameter resting at `default`, when `default` is known only as the
    /// program runs, such as where a new module of some kind has the parameter.
    pub fn try_resting_at(mut self, default: f32) -> Result<Self, Refusal> {
        self.default = self.settled(default)?;
        Ok(self)
    }

    /// The same values written, read and stepped by a `unit` and a `step` known only
    /// as the program runs, such as the names in a catalog.
    pub fn with_unit<'b>(self, unit: &'b dyn Unit, step: Step<'b>) -> Spec<'b>
    where
        'a: 'b,
    {
        Spec {
            span: self.span,
            default: self.default,
            scale: self.scale,
            unit,
            step,
        }
    }

    /// A whole position from zero up to `top`, resting at `rest`, or at the top when
    /// `rest` is past it. It is for a length known only as the program runs, such as
    /// a sample's: a length that is not zero is always a range, so nothing here can
    /// be refused.
    pub fn positions(top: NonZeroUsize, rest: usize, unit: &'a dyn Unit, step: Step<'a>) -> Self {
        let high = top.get() as f32;
        Self {
            span: Span::new(0.0, high),
            default: (rest as f32).min(high),
            scale: Scale::Whole,
            unit,
            step,
        }
    }

    pub const fn span(&self) -> Span {
        self.span
    }

    pub const fn default(&self) -> f32 {
        self.default
    }

    pub const fn scale(&self) -> Scale<'a> {
        self.scale
    }

    pub const fn step(&self) -> Step<'a> {
        self.step
    }

    /// Whether the value moves in steps instead of continuously.
    pub const fn is_discrete(&self) -> bool {
        matches!(
            self.scale,
            Scale::Whole | Scale::Grid { .. } | Scale::Listed(_)
        )
    }

    /// Whether the range extends to both sides of zero.
    pub fn is_bipolar(&self) -> bool {
        self.span.low < 0.0 && self.span.high > 0.0
    }

    /// Where `value` sits along the dial, from `0.0` to `1.0`. A value that is
    /// not a finite number sits where the parameter rests.
    pub fn normalize(&self, value: f32) -> f32 {
        let value = if value.is_finite() {
            value
        } else {
            self.default
        };
        let Span { low, high } = self.span;
        match self.scale {
            Scale::Linear | Scale::Whole | Scale::Grid { .. } => {
                ((value - low) / (high - low)).clamp(0.0, 1.0)
            }
            Scale::Logarithmic => log_to_norm(value, low, high),
            Scale::Listed(values) => entry_index(values, value) as f32 / (values.len() - 1) as f32,
            Scale::Fader => channel_gain_to_norm(value),
        }
    }

    /// The value at `position` along the dial. A position that is not a
    /// finite number gives the value the parameter rests at.
    pub fn denormalize(&self, position: f32) -> f32 {
        if !position.is_finite() {
            return self.default;
        }
        let n = position.clamp(0.0, 1.0);
        let Span { low, high } = self.span;
        match self.scale {
            Scale::Linear => (low + n * (high - low)).clamp(low, high),
            Scale::Whole => (low + n * (high - low)).round().clamp(low, high),
            Scale::Grid { per_unit } => {
                let places = ((low + n * (high - low)) * per_unit).round();
                (places / per_unit).clamp(low, high)
            }
            Scale::Logarithmic => norm_to_log(n, low, high),
            Scale::Listed(values) => values[(n * (values.len() - 1) as f32).round() as usize],
            Scale::Fader => norm_to_channel_gain(n),
        }
    }

    /// Whether `value` is one this parameter can hold.
    pub const fn check(&self, value: f32) -> Result<(), Refusal> {
        match self.settled(value) {
            Ok(_) => Ok(()),
            Err(refusal) => Err(refusal),
        }
    }

    /// The value this parameter holds for `value`, or why it holds none: the whole
    /// number of a whole one, the place of one on a grid, the listed entry of a listed
    /// one, and zero without a sign.
    const fn settled(&self, value: f32) -> Result<f32, Refusal> {
        if !value.is_finite() {
            return Err(Refusal::NotFinite);
        }
        if !(self.span.low <= value && value <= self.span.high) {
            return Err(Refusal::OutOfRange(self.span));
        }
        let held = match self.scale {
            Scale::Whole if is_whole(value) => value.round(),
            Scale::Whole => return Err(Refusal::NotWhole),
            Scale::Grid { per_unit } if is_whole(value * per_unit) => {
                (value * per_unit).round() / per_unit
            }
            Scale::Grid { .. } => return Err(Refusal::NotOnGrid),
            Scale::Listed(values) => match listed_at(values, value) {
                Some(at) => values[at],
                None => return Err(Refusal::NotListed),
            },
            Scale::Linear | Scale::Logarithmic | Scale::Fader => value,
        };
        Ok(positive_zero(held))
    }

    /// The value in full.
    pub fn write(&self, value: f32) -> String {
        self.unit.write(value, self.span)
    }

    /// The value as it fits inside a dial.
    pub fn write_short(&self, value: f32) -> String {
        self.unit.write_short(value, self.span)
    }

    /// What may be typed for this parameter, by example.
    pub fn hint(&self) -> &'static str {
        self.unit.hint()
    }

    /// The value a typed text stands for, checked against this parameter.
    pub fn read(&self, text: &str) -> Result<f32, Refusal> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Refusal::Empty);
        }
        self.settled(self.unit.read(text, self.span)?)
    }

    /// The value in the form it is kept in: see [`Kept`].
    pub fn keep(&self, value: f32) -> Kept<'static> {
        self.unit.keep(value)
    }

    /// The value something kept stands for, checked against this parameter. What is
    /// kept in another form than this parameter keeps is refused: a choice is not
    /// read from a number, nor a number from a name.
    pub fn kept(&self, kept: Kept<'_>) -> Result<f32, Refusal> {
        self.settled(self.unit.kept(kept)?)
    }

    /// The value one nudge away, kept inside the range. A value that is not a
    /// finite number is nudged from the default.
    pub fn nudge(&self, value: f32, direction: Direction, stride: Stride) -> f32 {
        let current = if value.is_finite() {
            value
        } else {
            self.default
        };
        let sign = direction.sign();
        let next = match self.step {
            Step::Quanta {
                per_unit,
                fine,
                coarse,
            } => ((current * per_unit).round() + sign * stride.pick(fine, coarse)) / per_unit,
            Step::Grid { fine, coarse } => {
                let amount = stride.pick(fine, coarse);
                (current / amount).round() * amount + sign * amount
            }
            Step::Add { fine, coarse } => current + sign * stride.pick(fine, coarse),
            Step::Fraction { fine, coarse } => {
                current + sign * (self.span.width() * stride.pick(fine, coarse))
            }
            Step::Ratio { fine, coarse, snap } => {
                let factor = stride.pick(fine, coarse);
                snap.apply(match direction {
                    Direction::Up => current * factor,
                    Direction::Down => current / factor,
                })
            }
            Step::Decibels { fine, coarse } => {
                nudge_channel_gain_db(current, sign * stride.pick(fine, coarse))
            }
            Step::Along {
                order,
                fine,
                coarse,
            } => {
                let places = stride.pick(fine, coarse);
                order.step(
                    current,
                    match direction {
                        Direction::Up => places,
                        Direction::Down => -places,
                    },
                )
            }
        };
        positive_zero(self.span.clamp(next))
    }
}

impl Spec<'static> {
    /// One of a closed set of named choices, held as its index.
    pub const fn choice<T: ChoiceEnum>() -> Self {
        Self::whole(
            0.0,
            (T::ALL.len() - 1) as f32,
            &Choice::<T>::UNIT,
            Step::whole(1.0),
        )
    }

    /// Off or on, held as `0.0` or `1.0`.
    pub const fn toggle() -> Self {
        Self::whole(0.0, 1.0, &Toggle, Step::whole(1.0))
    }
}

/// Whether a value is a whole number, to within [`WHOLE_TOLERANCE`].
const fn is_whole(value: f32) -> bool {
    (value - value.round()).abs() < WHOLE_TOLERANCE
}

/// The place of `value` in `values`, when it is listed there.
pub(crate) const fn listed_at(values: &[f32], value: f32) -> Option<usize> {
    let mut at = 0;
    while at < values.len() {
        if (values[at] - value).abs() < LISTED_TOLERANCE {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// The place of `value` in `values`, or the first place when it is not listed.
pub(crate) fn entry_index(values: &[f32], value: f32) -> usize {
    listed_at(values, value).unwrap_or(0)
}

/// Zero without a sign, so a value that reads `-0` is never stored or shown.
const fn positive_zero(value: f32) -> f32 {
    if value == 0.0 {
        0.0
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::{Decibels, Gain, Hertz, Milliseconds, Note, Percent, Plain};
    use Direction::{Down, Up};
    use Stride::{Coarse, Fine};

    const CUTOFF: Spec<'static> =
        Spec::logarithmic(30.0, 20_000.0, &Hertz, Step::ratio(1.1, 1.4)).resting_at(20_000.0);
    const TRIM: Spec<'static> =
        Spec::linear(-24.0, 12.0, &Decibels, Step::quanta(2.0, 1.0, 4.0)).resting_at(0.0);
    const ROOT: Spec<'static> = Spec::whole(0.0, 127.0, &Note, Step::whole(12.0)).resting_at(60.0);
    const DIVISIONS: Listed = Listed::new(&[0.25, 0.5, 1.0, 2.0], &NoteValue);
    const DIVISION: Spec<'static> = Spec::listed(&DIVISIONS);
    const FADER: Spec<'static> = Spec::fader(&Gain, Step::decibels(1.0, 3.0)).resting_at(1.0);

    #[test]
    fn a_resting_value_known_as_the_program_runs_is_taken_or_refused_and_never_stops_it() {
        assert_eq!(TRIM.try_resting_at(6.0).map(|trim| trim.default()), Ok(6.0));
        assert_eq!(
            TRIM.try_resting_at(13.0).map(|trim| trim.default()),
            Err(Refusal::OutOfRange(TRIM.span()))
        );
        assert_eq!(
            TRIM.try_resting_at(f32::NAN).map(|trim| trim.default()),
            Err(Refusal::NotFinite)
        );
        assert_eq!(
            ROOT.try_resting_at(60.5).map(|root| root.default()),
            Err(Refusal::NotWhole)
        );
        assert_eq!(
            DIVISION
                .try_resting_at(0.75)
                .map(|division| division.default()),
            Err(Refusal::NotListed)
        );
    }

    #[test]
    fn a_resting_value_is_settled_as_a_read_one_is() {
        const NEARLY: Spec<'static> = ROOT.resting_at(60.000_04);
        assert_eq!(NEARLY.default(), 60.0);
        let nearly =
            |spec: Spec<'static>, rest| spec.try_resting_at(rest).map(|spec| spec.default());
        assert_eq!(nearly(ROOT, 59.999_96), Ok(60.0));
        assert_eq!(nearly(DIVISION, 0.500_04), Ok(0.5));
        assert!(nearly(TRIM, -0.0).is_ok_and(|rest| rest.is_sign_positive()));
    }

    #[test]
    fn another_unit_writes_the_same_values_another_way() {
        let plain = ROOT.with_unit(&Plain::COUNT, Step::whole(1.0));
        assert_eq!(plain.span(), ROOT.span());
        assert_eq!(plain.default(), ROOT.default());
        assert_eq!(plain.check(60.5), ROOT.check(60.5));
        assert_eq!(ROOT.write(60.0), "C4 (60)");
        assert_eq!(plain.write(60.0), "60");
        assert_eq!(plain.read("61"), Ok(61.0));
    }

    #[test]
    fn positions_run_from_zero_to_a_length_and_rest_no_further_than_its_end() {
        let length = NonZeroUsize::new(4_000).unwrap();
        let start = Spec::positions(length, 0, &Plain::COUNT, Step::add(8.0, 64.0));
        assert_eq!(start.span(), Span::new(0.0, 4_000.0));
        assert_eq!(start.default(), 0.0);
        assert_eq!(start.check(4_000.0), Ok(()));
        assert_eq!(start.check(0.5), Err(Refusal::NotWhole));
        assert_eq!(start.check(4_001.0), Err(Refusal::OutOfRange(start.span())));

        let end = Spec::positions(length, 3_000, &Plain::COUNT, Step::add(8.0, 64.0));
        assert_eq!(end.default(), 3_000.0);
        let past = Spec::positions(length, 9_000, &Plain::COUNT, Step::add(8.0, 64.0));
        assert_eq!(past.default(), 4_000.0);

        // The shortest there is still has two ends.
        let one = Spec::positions(NonZeroUsize::MIN, 1, &Plain::COUNT, Step::add(8.0, 64.0));
        assert_eq!(one.span(), Span::new(0.0, 1.0));
        assert_eq!((one.normalize(0.0), one.normalize(1.0)), (0.0, 1.0));
    }

    #[test]
    fn each_scale_maps_its_ends_onto_the_ends_of_the_dial() {
        for spec in [CUTOFF, TRIM, ROOT, DIVISION, FADER] {
            let Span { low, high } = spec.span();
            assert_eq!(spec.normalize(low), 0.0, "{spec:?}");
            assert_eq!(spec.normalize(high), 1.0, "{spec:?}");
            // The logarithmic law reaches its ends to within rounding.
            assert!(
                (spec.denormalize(0.0) - low).abs() <= low.abs() * 1e-6,
                "{spec:?}"
            );
            assert!(
                (spec.denormalize(1.0) - high).abs() <= high.abs() * 1e-6,
                "{spec:?}"
            );
        }
    }

    #[test]
    fn a_position_off_the_dial_is_held_to_the_dial() {
        assert_eq!(TRIM.denormalize(1.5), 12.0);
        assert_eq!(TRIM.denormalize(-0.5), -24.0);
        assert_eq!(TRIM.normalize(40.0), 1.0);
    }

    #[test]
    fn what_is_not_a_number_rests_where_the_parameter_rests() {
        for broken in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(TRIM.denormalize(broken), 0.0);
            assert_eq!(TRIM.normalize(broken), TRIM.normalize(0.0));
            let unity = TRIM.resting_at(6.0);
            assert_eq!(unity.denormalize(broken), 6.0);
            assert_eq!(unity.normalize(broken), unity.normalize(6.0));
        }
    }

    #[test]
    fn whole_and_listed_scales_land_on_their_values() {
        assert_eq!(ROOT.denormalize(0.5), 64.0);
        assert_eq!(DIVISION.denormalize(0.4), 0.5);
        assert_eq!(DIVISION.normalize(1.0), 2.0 / 3.0);
        assert!(ROOT.is_discrete() && DIVISION.is_discrete() && !TRIM.is_discrete());
    }

    #[test]
    fn a_listed_value_is_written_read_and_kept_by_the_unit_of_what_it_is() {
        for (steps, text) in [(0.25, "1/64"), (0.5, "1/32"), (1.0, "1/16"), (2.0, "1/8")] {
            assert_eq!(DIVISION.write(steps), text);
            assert_eq!(DIVISION.write_short(steps), text);
            assert_eq!(DIVISION.read(text), Ok(steps));
        }
        const BANDS: Listed = Listed::new(&[100.0, 1_000.0], &Hertz);
        let band = Spec::listed(&BANDS);
        assert_eq!(band.write(1_000.0), "1.00 kHz");
        assert_eq!(band.write_short(1_000.0), "1.0k");
        assert_eq!(band.read("1k"), Ok(1_000.0));
        const SWITCH: Listed = Listed::new(&[0.0, 1.0], &Toggle);
        let switch = Spec::listed(&SWITCH);
        assert_eq!(switch.keep(1.0), Kept::Switch(true));
        assert_eq!(switch.kept(Kept::Switch(false)), Ok(0.0));
        assert_eq!(switch.kept(Kept::Number(1.0)), Err(Refusal::Unreadable));
    }

    #[test]
    fn a_value_is_refused_with_the_reason() {
        assert_eq!(TRIM.check(f32::INFINITY), Err(Refusal::NotFinite));
        assert_eq!(TRIM.check(12.5), Err(Refusal::OutOfRange(TRIM.span())));
        assert_eq!(ROOT.check(60.5), Err(Refusal::NotWhole));
        assert_eq!(DIVISION.check(0.75), Err(Refusal::NotListed));
        assert_eq!(TRIM.check(-6.0), Ok(()));
        assert_eq!(DIVISION.check(0.5), Ok(()));
    }

    #[test]
    fn reading_checks_the_range_and_settles_the_value() {
        assert_eq!(TRIM.read("  -6 dB "), Ok(-6.0));
        assert_eq!(TRIM.read("   "), Err(Refusal::Empty));
        assert_eq!(TRIM.read("+13"), Err(Refusal::OutOfRange(TRIM.span())));
        assert_eq!(TRIM.read("440hz"), Err(Refusal::WrongUnit));
        assert_eq!(ROOT.read("C4"), Ok(60.0));
        assert_eq!(DIVISION.read("1/8"), Ok(2.0));
        assert_eq!(DIVISION.read("1 step"), Ok(1.0));
        assert_eq!(DIVISION.read("3/64"), Err(Refusal::NotListed));
        assert_eq!(
            DIVISION.read("1/4"),
            Err(Refusal::OutOfRange(DIVISION.span()))
        );
        assert_eq!(DIVISION.read("1/4 bar"), Err(Refusal::Unreadable));
        assert!(TRIM.read("-0").is_ok_and(|zero| zero.is_sign_positive()));
    }

    #[test]
    fn a_nudge_snaps_to_its_grid_and_stays_inside_the_range() {
        assert_eq!(TRIM.nudge(-6.2, Up, Fine), -5.5);
        assert_eq!(TRIM.nudge(-6.2, Down, Coarse), -8.0);
        assert_eq!(TRIM.nudge(12.0, Up, Coarse), 12.0);
        assert_eq!(TRIM.nudge(f32::NAN, Up, Fine), 0.5);
        assert_eq!(ROOT.nudge(60.0, Up, Coarse), 72.0);
        assert_eq!(ROOT.nudge(120.0, Up, Coarse), 127.0);
    }

    #[test]
    fn each_step_rule_moves_as_it_says() {
        let angle = Spec::linear(0.0, 360.0, &Plain::COUNT, Step::grid(5.0, 45.0));
        assert_eq!(angle.nudge(47.0, Up, Fine), 50.0);
        assert_eq!(angle.nudge(47.0, Up, Coarse), 90.0);

        let fade = Spec::linear(0.0, 500.0, &Milliseconds, Step::add(1.0, 5.0));
        assert_eq!(fade.nudge(2.5, Down, Coarse), 0.0);

        let share = Spec::linear(0.0, 4.0, &Percent::PLAIN, Step::fraction(0.01, 0.05));
        assert_eq!(share.nudge(1.0, Up, Coarse), 1.2);

        assert_eq!(CUTOFF.nudge(1_000.0, Up, Fine), 1_100.0);
        assert_eq!(CUTOFF.nudge(1_100.0, Down, Fine), 1_100.0 / 1.1);

        let decay = Spec::logarithmic(
            1.0,
            2_000.0,
            &Milliseconds,
            Step::snapped_ratio(1.12, 1.4, Snap::TenthsBelowTen),
        );
        assert_eq!(decay.nudge(5.0, Up, Fine), 5.6);
        assert_eq!(decay.nudge(100.0, Up, Fine), 112.0);

        assert_eq!(DIVISION.nudge(0.5, Up, Fine), 1.0);
        assert_eq!(DIVISION.nudge(2.0, Up, Coarse), 2.0);
        assert_eq!(DIVISION.nudge(0.25, Down, Fine), 0.25);
    }

    #[test]
    fn a_fader_moves_in_decibels_and_leaves_silence_at_its_floor() {
        assert_eq!(FADER.write(FADER.nudge(1.0, Down, Coarse)), "-3.0 dB");
        assert_eq!(FADER.write(FADER.nudge(0.0, Up, Fine)), "-60.0 dB");
        assert_eq!(FADER.nudge(0.0, Down, Fine), 0.0);
        assert_eq!(FADER.write_short(0.0), "-inf");
        assert_eq!(FADER.read("-inf"), Ok(0.0));
    }

    #[test]
    fn a_fader_nudged_up_at_its_top_stays_there() {
        for near_the_top in [cadence_dsp::level::db_to_lin(6.0), 1.999, 2.0] {
            for stride in [Fine, Coarse] {
                assert_eq!(FADER.nudge(near_the_top, Up, stride), 2.0, "{near_the_top}");
            }
        }
        assert_eq!(FADER.denormalize(1.0), 2.0);
        assert_eq!(FADER.read("200%"), Ok(2.0));
        assert_eq!(FADER.write(2.0), "+6.0 dB");
        assert!(FADER.read("+6.03").is_err());
    }

    #[test]
    fn a_whole_or_listed_value_is_settled_alike_when_read_and_when_kept() {
        let count = Spec::whole(0.0, 16.0, &Plain::COUNT, Step::whole(4.0));
        assert_eq!(count.read("3.00005"), Ok(3.0));
        assert_eq!(count.kept(Kept::Number(3.00005)), Ok(3.0));
        assert_eq!(ROOT.kept(Kept::Number(59.99995)), Ok(60.0));
        assert_eq!(DIVISION.kept(Kept::Number(0.50005)), Ok(0.5));
        assert_eq!(DIVISION.kept(Kept::Number(1.99995)), Ok(2.0));
        assert!(TRIM
            .kept(Kept::Number(-0.0))
            .is_ok_and(|zero| zero.is_sign_positive()));
    }

    #[test]
    fn a_rest_and_the_ends_of_a_range_are_values_the_parameter_holds() {
        assert_eq!(TRIM.check(TRIM.default()), Ok(()));
        assert_eq!(ROOT.check(ROOT.default()), Ok(()));
        assert_eq!(DIVISION.check(DIVISION.default()), Ok(()));
        let made = |low: f32, high: f32, rest: f32| {
            std::panic::catch_unwind(move || {
                Spec::linear(low, high, &Decibels, Step::whole(1.0)).resting_at(rest)
            })
            .is_ok()
        };
        assert!(made(-24.0, 12.0, 0.0));
        assert!(!made(12.0, -24.0, 0.0));
        assert!(!made(0.0, 0.0, 0.0));
        assert!(!made(f32::NAN, 1.0, 0.0));
        assert!(!made(-24.0, 12.0, 13.0));
        assert!(!made(-24.0, 12.0, f32::NAN));
    }

    #[test]
    fn a_choice_and_a_toggle_are_whole_numbers_with_names() {
        let mode = Spec::choice::<cadence_dsp::filter::FilterMode>();
        assert_eq!(mode.span(), Span::new(0.0, 4.0));
        assert_eq!(mode.read("acid"), Ok(3.0));
        assert_eq!(mode.write(3.0), "Acid LP");
        assert_eq!(mode.nudge(4.0, Up, Fine), 4.0);
        assert_eq!(mode.read("nope"), Err(Refusal::Unreadable));

        let toggle = Spec::toggle();
        assert_eq!(toggle.read("on"), Ok(1.0));
        assert_eq!(toggle.denormalize(0.6), 1.0);
        assert_eq!(toggle.nudge(1.0, Down, Fine), 0.0);
    }

    #[test]
    fn a_value_is_kept_as_a_number_a_name_or_a_switch_and_read_back_from_that_alone() {
        assert_eq!(CUTOFF.keep(440.0), Kept::Number(440.0));
        assert_eq!(CUTOFF.kept(Kept::Number(440.0)), Ok(440.0));
        let past = Refusal::OutOfRange(Span::new(30.0, 20_000.0));
        assert_eq!(CUTOFF.kept(Kept::Number(5.0)), Err(past));
        assert_eq!(CUTOFF.kept(Kept::Name("low")), Err(Refusal::Unreadable));
        assert_eq!(ROOT.kept(Kept::Number(60.5)), Err(Refusal::NotWhole));

        // A choice is kept by the name that stays, not by its label, a spelling
        // someone may type, or its place in the list.
        let mode = Spec::choice::<cadence_dsp::filter::FilterMode>();
        let Kept::Name(name) = mode.keep(3.0) else {
            panic!("a choice is kept by name");
        };
        assert_eq!(mode.kept(Kept::Name(name)), Ok(3.0));
        assert_ne!(name, mode.write(3.0));
        assert_eq!(mode.kept(Kept::Name("acid")), Err(Refusal::NotListed));
        assert_eq!(mode.kept(Kept::Number(3.0)), Err(Refusal::Unreadable));

        let toggle = Spec::toggle();
        assert_eq!(toggle.keep(1.0), Kept::Switch(true));
        assert_eq!(toggle.kept(Kept::Switch(false)), Ok(0.0));
        assert_eq!(toggle.kept(Kept::Number(1.0)), Err(Refusal::Unreadable));
    }
}
