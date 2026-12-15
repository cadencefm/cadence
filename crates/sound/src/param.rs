//! What goes wrong between a parameter and the value offered for it.

use cadence_notation::choice::ChoiceEnum;
use cadence_notation::spec::{Refusal, Spec};
use std::fmt;

/// Whether `value` is one `spec` holds as it is, so that holding it leaves it unchanged.
/// A table of parameters asks it of every setting a new module or effect starts with,
/// when the program is built.
pub(crate) const fn held_as_written(spec: &Spec<'_>, value: f32) -> bool {
    matches!(spec.check(value), Ok(held) if held == value)
}

/// Whether `number` is among `numbers` once, and not again: a table of parameters asks
/// it of the number of each parameter it lists for a kind, when the program is built.
pub(crate) const fn listed_once(numbers: &[usize], number: usize) -> bool {
    let mut found = 0;
    let mut at = 0;
    while at < numbers.len() {
        if numbers[at] == number {
            found += 1;
        }
        at += 1;
    }
    found == 1
}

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

#[cfg(test)]
mod tests {
    use crate::filter_grooves::GrooveBank;
    use crate::instrument::{
        cable_amount_spec, InPort, ModuleKindTag, ModuleParam, RackParam, SampleMarker,
        SamplerParams, ZoneParam,
    };
    use crate::mixer::{
        DuckParam, EffectKindTag, EffectParam, ModKindTag, ModLink, RackSend, StripParam,
    };
    use cadence_notation::spec::laws;

    #[test]
    fn every_parameter_of_every_table_keeps_the_rules_of_a_specification() {
        assert_eq!(laws::check_table::<RackParam>(), Ok(()));
        assert_eq!(laws::check_table::<ZoneParam>(), Ok(()));
        assert_eq!(laws::check_table::<ModuleParam>(), Ok(()));
        assert_eq!(laws::check_table::<StripParam>(), Ok(()));
        assert_eq!(laws::check_table::<EffectParam>(), Ok(()));
        assert_eq!(laws::check_table::<DuckParam>(), Ok(()));
        assert_eq!(laws::check(&RackSend::LEVEL), Ok(()));
        assert_eq!(laws::check(&ModLink::DEPTH), Ok(()));
    }

    #[test]
    fn a_parameter_keeps_the_rules_resting_where_each_kind_that_has_it_rests_it() {
        let grooves = GrooveBank::empty();
        for &kind in ModuleKindTag::ALL {
            for &param in kind.params() {
                let kept = kind.spec(param).map(|spec| laws::check(&spec));
                assert_eq!(kept, Some(Ok(())), "{kind:?} {param:?}");
            }
        }
        for &kind in EffectKindTag::ALL {
            for &param in kind.params() {
                let kept = kind.spec(param, &grooves).map(|spec| laws::check(&spec));
                assert_eq!(kept, Some(Ok(())), "{kind:?} {param:?}");
            }
        }
        for &kind in ModKindTag::ALL {
            let new = kind.default_kind();
            for &param in new.params() {
                let kept = new.spec(param).map(|spec| laws::check(&spec));
                assert_eq!(kept, Some(Ok(())), "{kind:?} {param:?}");
            }
        }
    }

    #[test]
    fn a_cable_into_any_input_of_any_kind_of_module_keeps_the_rules() {
        for &kind in ModuleKindTag::ALL {
            for &port in InPort::ALL {
                let amount = cable_amount_spec(kind, port);
                assert_eq!(laws::check(amount), Ok(()), "{kind:?} {port:?}");
            }
        }
    }

    #[test]
    fn a_marker_keeps_the_rules_along_a_sample_of_any_length() {
        let window = SamplerParams {
            sample_start: 10,
            sample_end: 60,
            loop_start: 20,
            loop_end: 0,
            ..SamplerParams::default()
        };
        for frames in [1, 2, 100, 4_000, 480_000] {
            for marker in SampleMarker::ALL {
                for sampler in [SamplerParams::default(), window] {
                    let kept = sampler.marker(marker, frames);
                    let kept = kept.map(|marker| laws::check(&marker.spec()));
                    assert_eq!(kept, Some(Ok(())), "{marker:?} of {frames}");
                }
            }
        }
    }

    #[test]
    fn a_number_is_listed_once_where_it_is_there_and_not_again() {
        for number in [1, 2, 3] {
            assert!(super::listed_once(&[1, 2, 3], number), "{number}");
        }
        assert!(!super::listed_once(&[4, 2, 4], 4));
        assert!(super::listed_once(&[4, 2, 4], 2));
        assert!(!super::listed_once(&[1, 1], 1));
        assert!(!super::listed_once(&[], 1));
        assert!(super::listed_once(&[7], 7));
        assert!(!super::listed_once(&[7], 1));
    }
}
