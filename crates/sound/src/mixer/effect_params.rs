//! The parameters of the mixer's effects: what each is called and what its
//! value may be.

use super::EffectKindTag;
use crate::filter_grooves::GrooveSlot;
use crate::steps::HALVES;
use cadence_dsp::bounds::{HIGH_CUT_HZ, TIME_STEPS};
use cadence_dsp::delay::DelayMode;
use cadence_dsp::filter::FilterMode;
use cadence_dsp::saturate::{
    DriveMode, DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB, DRIVE_MIN_TONE_HZ,
};
use cadence_notation::choice::normalize_choice_token;
use cadence_notation::spec::{Param, Snap, Spec, Step};
use cadence_notation::unit::{self, Listed};

cadence_notation::define_choice_enum! {
    /// A parameter of an effect. Each kind of effect has some of these.
    pub enum EffectParam [array] {
        Time => ("time", "Time", ["steps"]),
        Feedback => ("feedback", "Feedback", ["fb"]),
        Mix => ("mix", "Mix", ["wet"]),
        Size => ("size", "Size", ["room"]),
        Decay => ("decay", "Decay"),
        Damping => ("damping", "Damping"),
        Predelay => ("predelay", "Predelay"),
        Width => ("width", "Width"),
        Hpf => ("hpf", "HPF"),
        Low => ("low", "Low"),
        Mid => ("mid", "Mid"),
        High => ("high", "High"),
        Rate => ("rate", "Rate"),
        Depth => ("depth", "Depth"),
        Drive => ("drive", "Drive"),
        Tone => ("tone", "Tone"),
        Output => ("output", "Output"),
        FilterMode => ("filter_mode", "Mode", ["filtermode"]),
        Cutoff => ("cutoff", "Cutoff", ["freq", "frequency"]),
        Resonance => ("resonance", "Resonance", ["res", "q"]),
        Threshold => ("threshold", "Threshold", ["thresh"]),
        Ratio => ("ratio", "Ratio"),
        Attack => ("attack", "Attack"),
        Release => ("release", "Release"),
        Makeup => ("makeup", "Makeup", ["gain"]),
        EnvPattern => ("env_pattern", "Pattern", ["pattern", "pat", "wave", "groove"]),
        EnvAmount => ("env_amount", "Env Amount", ["amount", "amt", "env", "env_amt"]),
        EnvDecay => ("env_decay", "Env Decay", ["env_dec", "decay_ms"]),
        MidFreq => ("mid_hz", "Mid Freq", ["mid_freq", "midfreq"]),
        MidQ => ("mid_q", "Mid Q", ["midq"]),
        Ceiling => ("ceiling", "Ceiling", ["ceil"]),
        InputDrive => ("input_drive", "In Drive", ["in_drive", "indrive"]),
        DelayMode => ("delay_mode", "Mode", ["delaymode"]),
        DriveMode => ("drive_mode", "Mode", ["drivemode"]),
        Asymmetry => ("asymmetry", "Asym", ["asym", "bias", "symmetry", "sym"]),
        HighCut => ("high_cut", "High Cut", ["highcut", "hicut", "hi_cut", "lpf"]),
        BlockDc => ("dc_block", "DC Block", ["dc", "block_dc", "dcblock"]),
    }
}

/// The note lengths a delay's time can be, in sixteenth-note steps, from the shortest
/// its kernel holds to the longest: every whole count of steps, the thirty-second, the
/// dotted thirty-second and sixteenth, and the triplets from a sixteenth to a double
/// whole note.
const DELAY_LENGTHS: &[f32] = &[
    *TIME_STEPS.start(),
    2.0 / 3.0,
    0.75,
    1.0,
    4.0 / 3.0,
    1.5,
    2.0,
    8.0 / 3.0,
    3.0,
    4.0,
    5.0,
    16.0 / 3.0,
    6.0,
    7.0,
    8.0,
    9.0,
    10.0,
    32.0 / 3.0,
    11.0,
    12.0,
    13.0,
    14.0,
    15.0,
    16.0,
    17.0,
    18.0,
    19.0,
    20.0,
    21.0,
    64.0 / 3.0,
    22.0,
    23.0,
    24.0,
    25.0,
    26.0,
    27.0,
    28.0,
    29.0,
    30.0,
    31.0,
    *TIME_STEPS.end(),
];

/// A delay's time: one of [`DELAY_LENGTHS`], written as a note value.
static DELAY_TIME: Listed = Listed::new(DELAY_LENGTHS, &unit::NoteValue);

/// A time or an amount in tenths, five at a coarse step.
const TENTHS: Step<'static> = Step::quanta(10.0, 1.0, 5.0);

/// A frequency spread by ratio.
const fn frequency(low: f32, high: f32) -> Spec<'static> {
    Spec::logarithmic(low, high, &unit::Hertz, Step::ratio(1.08, 1.35))
}

/// A band gain or level in decibels.
const fn level(low: f32, high: f32) -> Spec<'static> {
    Spec::linear(low, high, &unit::Decibels, HALVES)
}

/// A time spread by ratio, kept to round numbers as it is nudged.
const fn time(low: f32, high: f32, snap: Snap) -> Spec<'static> {
    Spec::logarithmic(
        low,
        high,
        &unit::Milliseconds,
        Step::snapped_ratio(1.12, 1.4, snap),
    )
}

impl Param for EffectParam {
    fn spec(self) -> &'static Spec<'static> {
        EffectParam::spec(self)
    }
}

impl EffectParam {
    pub const DELAY: [Self; 5] = [
        Self::DelayMode,
        Self::Time,
        Self::Feedback,
        Self::HighCut,
        Self::Mix,
    ];
    pub const REVERB: [Self; 6] = [
        Self::Size,
        Self::Decay,
        Self::Damping,
        Self::Predelay,
        Self::Mix,
        Self::Width,
    ];
    pub const EQ: [Self; 6] = [
        Self::Hpf,
        Self::Low,
        Self::Mid,
        Self::MidFreq,
        Self::MidQ,
        Self::High,
    ];
    pub const CHORUS: [Self; 5] = [
        Self::Rate,
        Self::Depth,
        Self::Width,
        Self::HighCut,
        Self::Mix,
    ];
    pub const DRIVE: [Self; 7] = [
        Self::DriveMode,
        Self::Drive,
        Self::Asymmetry,
        Self::BlockDc,
        Self::Tone,
        Self::Output,
        Self::Mix,
    ];
    pub const FILTER: [Self; 8] = [
        Self::FilterMode,
        Self::Cutoff,
        Self::Resonance,
        Self::Drive,
        Self::Mix,
        Self::EnvPattern,
        Self::EnvAmount,
        Self::EnvDecay,
    ];
    pub const COMPRESSOR: [Self; 6] = [
        Self::Threshold,
        Self::Ratio,
        Self::Attack,
        Self::Release,
        Self::Makeup,
        Self::Mix,
    ];
    pub const LIMITER: [Self; 4] = [Self::Ceiling, Self::InputDrive, Self::Release, Self::Mix];

    /// What the parameter's value may be, whichever kind of effect has it. It
    /// rests at the bottom of its range here, and a filter pattern is a bare
    /// slot number; [`EffectKindTag::spec`](super::EffectKindTag::spec) knows
    /// where a new effect has it and names the pattern from a groove catalog.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Time => const { &Spec::listed(&DELAY_TIME) },
            Self::Feedback => {
                const { &Spec::linear(0.0, 0.88, &unit::Percent::PLAIN, Step::HUNDREDTHS) }
            }
            Self::Mix | Self::Size | Self::Width | Self::Depth | Self::Drive => {
                const { &Spec::SHARE }
            }
            Self::Decay => const { &Spec::linear(0.2, 12.0, &unit::Seconds, TENTHS) },
            Self::Damping => const { &frequency(500.0, 18_000.0) },
            Self::Predelay => {
                const { &Spec::linear(0.0, 120.0, &unit::Milliseconds, Step::whole(10.0)) }
            }
            Self::Hpf => const { &frequency(20.0, 600.0) },
            Self::Low | Self::Mid | Self::High => const { &level(-12.0, 12.0) },
            Self::Rate => const { &frequency(0.05, 6.0) },
            Self::Tone => const { &frequency(DRIVE_MIN_TONE_HZ, DRIVE_MAX_TONE_HZ) },
            Self::Output => const { &level(DRIVE_MIN_OUTPUT_DB, DRIVE_MAX_OUTPUT_DB) },
            Self::FilterMode => const { &Spec::choice::<FilterMode>() },
            Self::Cutoff => const { &frequency(20.0, 18_000.0) },
            Self::Resonance => {
                const { &Spec::linear(0.0, 0.95, &unit::Percent::PLAIN, Step::HUNDREDTHS) }
            }
            Self::Threshold => const { &level(-48.0, 0.0) },
            Self::Ratio => const { &Spec::logarithmic(1.0, 20.0, &unit::Ratio, HALVES) },
            Self::Attack => const { &time(0.5, 100.0, Snap::TenthsBelowTen) },
            Self::Release => const { &time(10.0, 1_000.0, Snap::TenthsBelowTen) },
            Self::Makeup => const { &level(-6.0, 24.0) },
            Self::EnvPattern => {
                const {
                    &Spec::whole(
                        GrooveSlot::FIRST.value(),
                        GrooveSlot::LAST.value(),
                        &unit::Plain::COUNT,
                        Step::whole(5.0),
                    )
                }
            }
            Self::EnvAmount => const { &Spec::linear(-4.0, 4.0, &unit::Octaves::OR_OFF, TENTHS) },
            Self::EnvDecay => const { &time(15.0, 1_500.0, Snap::Whole) },
            Self::MidFreq => const { &frequency(160.0, 6_000.0) },
            Self::MidQ => {
                const { &Spec::logarithmic(0.3, 8.0, &unit::Quality, Step::ratio(1.10, 1.45)) }
            }
            Self::Ceiling => {
                const { &Spec::linear(-18.0, -0.1, &unit::Decibels, Step::quanta(10.0, 1.0, 10.0)) }
            }
            Self::InputDrive => const { &level(0.0, 24.0) },
            Self::DelayMode => const { &Spec::choice::<DelayMode>() },
            Self::DriveMode => const { &Spec::choice::<DriveMode>() },
            Self::Asymmetry => {
                const { &Spec::linear(-1.0, 1.0, &unit::Percent::BIPOLAR, Step::HUNDREDTHS) }
            }
            // At its top there is no filter: see `cadence_dsp::high_cut`.
            Self::HighCut => const { &frequency(*HIGH_CUT_HZ.start(), *HIGH_CUT_HZ.end()) },
            Self::BlockDc => const { &Spec::toggle() },
        }
    }

    /// The parameter of an effect of `kind` that `input` names. `mode` names
    /// whichever mode that kind has.
    pub fn parse_for_kind(input: &str, kind: EffectKindTag) -> Option<Self> {
        let key = normalize_choice_token(input);
        let named = match (key.as_str(), kind) {
            ("mode", EffectKindTag::Filter) => Self::FilterMode,
            ("mode", EffectKindTag::Delay) => Self::DelayMode,
            ("mode", EffectKindTag::Drive) => Self::DriveMode,
            _ => Self::parse(&key)?,
        };
        kind.params().contains(&named).then_some(named)
    }
}
