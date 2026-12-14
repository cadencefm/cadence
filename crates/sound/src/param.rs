//! What goes wrong between a parameter and the value offered for it.

use cadence_notation::choice::ChoiceEnum;
use cadence_notation::spec::Refusal;
use std::fmt;

/// Why an owner did not take a value for one of a family of parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamError {
    /// The owner has no such parameter: a filter has no feedback, an
    /// oscillator has no cutoff.
    Absent,
    /// The parameter's specification refused the value.
    Refused(Refusal),
}

impl From<Refusal> for ParamError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("no such parameter here"),
            Self::Refused(refusal) => refusal.fmt(f),
        }
    }
}

impl std::error::Error for ParamError {}

/// A parameter found holding a value its specification refuses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unfit<P> {
    pub param: P,
    pub refusal: Refusal,
}

impl<P: ChoiceEnum> fmt::Display for Unfit<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.param.label(), self.refusal)
    }
}

impl<P: ChoiceEnum + fmt::Debug> std::error::Error for Unfit<P> {}
