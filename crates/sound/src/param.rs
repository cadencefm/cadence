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
    use cadence_notation::spec::{laws, Direction, Spec, Stride};

    /// Where a parameter's range runs from and to.
    fn ends(spec: &Spec<'_>) -> (f32, f32) {
        (spec.span().low, spec.span().high)
    }

    #[test]
    fn each_range_a_table_reads_from_the_signal_crate_runs_between_its_figures() {
        // Every range an effect's table reads from the signal crate's bounds.
        let effect = [
            (EffectParam::Time, 0.5, 32.0),
            (EffectParam::Feedback, 0.0, 0.88),
            (EffectParam::Mix, 0.0, 1.0),
            (EffectParam::Size, 0.0, 1.0),
            (EffectParam::Width, 0.0, 1.0),
            (EffectParam::Depth, 0.0, 1.0),
            (EffectParam::Drive, 0.0, 1.0),
            (EffectParam::Decay, 0.2, 12.0),
            (EffectParam::Damping, 500.0, 18_000.0),
            (EffectParam::Predelay, 0.0, 120.0),
            (EffectParam::Hpf, 20.0, 600.0),
            (EffectParam::Low, -12.0, 12.0),
            (EffectParam::Mid, -12.0, 12.0),
            (EffectParam::High, -12.0, 12.0),
            (EffectParam::Rate, 0.05, 6.0),
            (EffectParam::Tone, 600.0, 18_000.0),
            (EffectParam::Output, -12.0, 6.0),
            (EffectParam::Cutoff, 20.0, 18_000.0),
            (EffectParam::Resonance, 0.0, 0.95),
            (EffectParam::Threshold, -48.0, 0.0),
            (EffectParam::Ratio, 1.0, 20.0),
            (EffectParam::Attack, 0.5, 100.0),
            (EffectParam::Release, 10.0, 1_000.0),
            (EffectParam::Makeup, -6.0, 24.0),
            (EffectParam::EnvAmount, -4.0, 4.0),
            (EffectParam::EnvDecay, 15.0, 1_500.0),
            (EffectParam::MidFreq, 160.0, 6_000.0),
            (EffectParam::MidQ, 0.3, 8.0),
            (EffectParam::Ceiling, -18.0, -0.1),
            (EffectParam::InputDrive, 0.0, 24.0),
            (EffectParam::Asymmetry, -1.0, 1.0),
            (EffectParam::HighCut, 500.0, 20_000.0),
        ];
        for (param, low, high) in effect {
            assert_eq!(ends(param.spec()), (low, high), "{param:?}");
        }
        // Every range a module's table reads from the signal crate: from its bounds, and
        // from what its filter, its drive, its lo-fi, its resonator and its oscillator
        // hold.
        let module = [
            (ModuleParam::Cutoff, 20.0, 20_000.0),
            (ModuleParam::Resonance, 0.0, 0.95),
            (ModuleParam::Drive, 0.0, 1.0),
            (ModuleParam::Mix, 0.0, 1.0),
            (ModuleParam::VelAmount, 0.0, 4.0),
            (ModuleParam::Asymmetry, -1.0, 1.0),
            (ModuleParam::ToneHz, 600.0, 18_000.0),
            (ModuleParam::OutputDb, -12.0, 6.0),
            (ModuleParam::Bits, 2.0, 24.0),
            (ModuleParam::SampleRateHz, 500.0, 48_000.0),
            (ModuleParam::ResonatorDecay, 15.0, 8_000.0),
            (ModuleParam::UnisonVoices, 1.0, 7.0),
            (ModuleParam::HighpassHz, 20.0, 18_000.0),
        ];
        for (param, low, high) in module {
            assert_eq!(ends(param.spec()), (low, high), "{param:?}");
        }
        // An instrument's own filter.
        assert_eq!(ends(RackParam::Resonance.spec()), (0.0, 0.95));
        // The keys a zone's root and a sampler's lie on.
        assert_eq!(ends(ZoneParam::RootMidi.spec()), (0.0, 127.0));
        assert_eq!(ends(ModuleParam::RootMidi.spec()), (0.0, 127.0));
    }

    #[test]
    fn a_parameter_is_nudged_by_the_figures_of_its_step() {
        let nudged = |spec: &Spec<'_>, from: f32| {
            let to = |stride| spec.nudge(from, Direction::Up, stride);
            (to(Stride::Fine), to(Stride::Coarse))
        };
        // A module's fine tune by a cent, or ten.
        assert_eq!(nudged(ModuleParam::Fine.spec(), 0.0), (1.0, 10.0));
        // A strip's pan by a hundredth, or a tenth.
        assert_eq!(nudged(StripParam::Pan.spec(), 0.0), (0.01, 0.1));
        // A share by a hundredth, or a twentieth.
        assert_eq!(nudged(ModuleParam::Resonance.spec(), 0.5), (0.51, 0.55));
        assert_eq!(nudged(EffectParam::Feedback.spec(), 0.5), (0.51, 0.55));
    }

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
    fn every_logarithmic_parameter_spec_reaches_both_endpoints_exactly() {
        use cadence_notation::spec::{Param, Scale};

        fn check_log_ends<P: Param + std::fmt::Debug>() -> usize {
            let mut count = 0;
            for &param in P::ALL {
                let spec = param.spec();
                if spec.scale() == Scale::Logarithmic {
                    let span = spec.span();
                    assert_eq!(
                        spec.denormalize(0.0),
                        span.low,
                        "{param:?}: denormalize(0.0) did not reach low {}",
                        span.low
                    );
                    assert_eq!(
                        spec.denormalize(1.0),
                        span.high,
                        "{param:?}: denormalize(1.0) did not reach high {}",
                        span.high
                    );
                    count += 1;
                }
            }
            count
        }

        let total = check_log_ends::<RackParam>()
            + check_log_ends::<ZoneParam>()
            + check_log_ends::<ModuleParam>()
            + check_log_ends::<StripParam>()
            + check_log_ends::<EffectParam>()
            + check_log_ends::<DuckParam>();
        assert!(
            total >= 15,
            "expected logarithmic specs across tables, saw {total}"
        );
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
