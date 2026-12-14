//! What a node yields, and what a transform may need of it.
//!
//! A transform is defined once, against what it needs of its input: a place in time,
//! separate occurrences, a pitch, a level. A kind of yield offers some of those. Whether
//! a transform applies to a kind is then a fact about the two, read from
//! [`Kind::offers`], and no transform lists the kinds it accepts.

use super::node::MAX_LITERAL_STEPS;
use cadence_music::tempo::MAX_SONG_STEPS;
use std::ops::RangeInclusive;

/// How far a degree may sit from the root, to either side.
pub const DEGREES: RangeInclusive<i16> = -63..=63;

/// What the numbers of a curve are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueUnit {
    /// Whole scale degrees, added to the degree of a note.
    Degrees,
    /// A share from nothing to all.
    Normalized,
}

impl ValueUnit {
    /// Whether a curve in this unit may hold `value`.
    pub fn holds(self, value: f32) -> bool {
        match self {
            Self::Degrees => {
                value.fract() == 0.0
                    && (f32::from(*DEGREES.start())..=f32::from(*DEGREES.end())).contains(&value)
            }
            Self::Normalized => (0.0..=1.0).contains(&value),
        }
    }
}

/// What a node yields over a span of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Notes for a rack's voices.
    Notes,
    /// Hits and rests on the step grid.
    Rhythm,
    /// A curve of numbers.
    Values(ValueUnit),
}

impl Kind {
    /// The most steps something of this kind is written out over.
    pub const fn longest(self) -> u32 {
        match self {
            Self::Notes | Self::Rhythm => MAX_LITERAL_STEPS,
            Self::Values(_) => MAX_SONG_STEPS as u32,
        }
    }
}

/// What a transform needs of its main input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// To be placed in time. Every kind is.
    Time,
    /// To be made of occurrences that can each be kept or dropped.
    Occurrences,
    /// To have a pitch that moves by semitones.
    Pitch,
    /// To have a level.
    Level,
    /// To be notes: a place within the step, a gate, a chord, a degree.
    Notes,
    /// To be a curve in this unit.
    Curve(ValueUnit),
}

impl Kind {
    /// The one table of what each kind offers.
    pub const fn offers(self, need: Need) -> bool {
        match (need, self) {
            (Need::Time, _) => true,
            (Need::Occurrences, Kind::Notes | Kind::Rhythm) => true,
            (Need::Pitch | Need::Level | Need::Notes, Kind::Notes) => true,
            (Need::Curve(want), Kind::Values(unit)) => want as u8 == unit as u8,
            _ => false,
        }
    }

    /// Whether this kind says when: notes and a rhythm do, a curve does not.
    pub const fn marks_time(self) -> bool {
        matches!(self, Kind::Notes | Kind::Rhythm)
    }
}

/// What a side input must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// A curve in this unit.
    Curve(ValueUnit),
    /// Anything that says when: a rhythm or notes.
    Gate,
    /// The same kind as the main input.
    Same,
}

impl Side {
    /// Whether a side input of kind `side` will do beside a main input of kind `main`.
    pub fn accepts(self, side: Kind, main: Kind) -> bool {
        match self {
            Self::Curve(unit) => side == Kind::Values(unit),
            Self::Gate => side.marks_time(),
            Self::Same => side == main,
        }
    }
}

/// How many side inputs a transform takes, and what each must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub each: Side,
    pub at_least: usize,
    pub at_most: usize,
}

impl Sides {
    /// No side inputs.
    pub const NONE: Self = Self {
        each: Side::Same,
        at_least: 0,
        at_most: 0,
    };

    /// Exactly one side input.
    pub const fn one(each: Side) -> Self {
        Self {
            each,
            at_least: 1,
            at_most: 1,
        }
    }

    /// Whether `count` side inputs is a number this transform takes.
    pub const fn takes(self, count: usize) -> bool {
        self.at_least <= count && count <= self.at_most
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_offers_what_it_has_and_nothing_else() {
        let (notes, rhythm) = (Kind::Notes, Kind::Rhythm);
        let degrees = Kind::Values(ValueUnit::Degrees);
        for kind in [notes, rhythm, degrees] {
            assert!(kind.offers(Need::Time));
        }
        assert!(notes.offers(Need::Occurrences) && rhythm.offers(Need::Occurrences));
        assert!(!degrees.offers(Need::Occurrences));
        for need in [Need::Pitch, Need::Level, Need::Notes] {
            assert!(notes.offers(need) && !rhythm.offers(need) && !degrees.offers(need));
        }
        assert!(degrees.offers(Need::Curve(ValueUnit::Degrees)));
        assert!(!degrees.offers(Need::Curve(ValueUnit::Normalized)));
        assert!(!notes.offers(Need::Curve(ValueUnit::Degrees)));
    }

    #[test]
    fn a_side_input_is_judged_against_the_main_one() {
        let curve = Kind::Values(ValueUnit::Normalized);
        assert!(Side::Gate.accepts(Kind::Rhythm, Kind::Notes));
        assert!(Side::Gate.accepts(Kind::Notes, curve));
        assert!(!Side::Gate.accepts(curve, Kind::Notes));
        assert!(Side::Same.accepts(curve, curve) && !Side::Same.accepts(Kind::Rhythm, Kind::Notes));
        assert!(Side::Curve(ValueUnit::Normalized).accepts(curve, Kind::Notes));
        assert!(!Side::Curve(ValueUnit::Degrees).accepts(curve, Kind::Notes));
        assert!(Sides::one(Side::Gate).takes(1) && !Sides::one(Side::Gate).takes(2));
        assert!(Sides::NONE.takes(0) && !Sides::NONE.takes(1));
    }

    #[test]
    fn a_curve_holds_only_what_its_unit_allows() {
        assert!(ValueUnit::Degrees.holds(-63.0) && ValueUnit::Degrees.holds(7.0));
        assert!(!ValueUnit::Degrees.holds(0.5) && !ValueUnit::Degrees.holds(64.0));
        assert!(ValueUnit::Normalized.holds(0.0) && ValueUnit::Normalized.holds(1.0));
        assert!(!ValueUnit::Normalized.holds(1.01));
        for unit in [ValueUnit::Degrees, ValueUnit::Normalized] {
            assert!(!unit.holds(f32::NAN) && !unit.holds(f32::INFINITY));
        }
    }
}
