//! The parameters of the mixer's effects: what each is called and what its
//! value may be.

use super::EffectKindTag;
use crate::filter_grooves::GrooveSlot;
use crate::ranges::{linear, logarithmic, share};
use crate::steps::{HALF_OR_TWO, ONE_OR_TEN, TENTH_OR_HALF};
use cadence_dsp::bounds::{
    ASYMMETRY, ATTACK_MS, CEILING_DB, CUTOFF_HZ, DAMPING_HZ, DECAY_SECONDS, DEPTH, DRIVE,
    ENV_AMOUNT_OCTAVES, ENV_DECAY_MS, FEEDBACK, HIGH_CUT_HZ, HIGH_DB, HPF_HZ, INPUT_DRIVE_DB,
    LOW_DB, MAKEUP_DB, MID_DB, MID_HZ, MID_Q, MIX, OUTPUT_DB, PREDELAY_MS, RATE_HZ, RATIO,
    RELEASE_MS, RESONANCE, SIZE, THRESHOLD_DB, TIME_STEPS, TONE_HZ, WIDTH,
};
use cadence_dsp::delay::DelayMode;
use cadence_dsp::filter::FilterMode;
use cadence_dsp::saturate::DriveMode;
use cadence_notation::choice::normalize_choice_token;
use cadence_notation::spec::{Param, Snap, Spec, Step};
use cadence_notation::unit::{self, Listed};
use std::ops::RangeInclusive;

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

/// A frequency along `range`, spread by ratio.
const fn frequency(range: RangeInclusive<f32>) -> Spec<'static> {
    logarithmic(range, &unit::Hertz, Step::ratio(1.08, 1.35))
}

/// A band gain or a level in decibels along `range`.
const fn level(range: RangeInclusive<f32>) -> Spec<'static> {
    linear(range, &unit::Decibels, HALF_OR_TWO)
}

/// A time along `range`, spread by ratio and kept to round numbers as it is nudged.
const fn time(range: RangeInclusive<f32>, snap: Snap) -> Spec<'static> {
    logarithmic(
        range,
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
            Self::Feedback => const { &share(FEEDBACK) },
            Self::Mix => const { &share(MIX) },
            Self::Size => const { &share(SIZE) },
            Self::Width => const { &share(WIDTH) },
            Self::Depth => const { &share(DEPTH) },
            Self::Drive => const { &share(DRIVE) },
            Self::Decay => const { &linear(DECAY_SECONDS, &unit::Seconds, TENTH_OR_HALF) },
            Self::Damping => const { &frequency(DAMPING_HZ) },
            Self::Predelay => const { &linear(PREDELAY_MS, &unit::Milliseconds, ONE_OR_TEN) },
            Self::Hpf => const { &frequency(HPF_HZ) },
            Self::Low => const { &level(LOW_DB) },
            Self::Mid => const { &level(MID_DB) },
            Self::High => const { &level(HIGH_DB) },
            Self::Rate => const { &frequency(RATE_HZ) },
            Self::Tone => const { &frequency(TONE_HZ) },
            Self::Output => const { &level(OUTPUT_DB) },
            Self::FilterMode => const { &Spec::choice::<FilterMode>() },
            Self::Cutoff => const { &frequency(CUTOFF_HZ) },
            Self::Resonance => const { &share(RESONANCE) },
            Self::Threshold => const { &level(THRESHOLD_DB) },
            Self::Ratio => const { &logarithmic(RATIO, &unit::Ratio, HALF_OR_TWO) },
            Self::Attack => const { &time(ATTACK_MS, Snap::TenthsBelowTen) },
            Self::Release => const { &time(RELEASE_MS, Snap::TenthsBelowTen) },
            Self::Makeup => const { &level(MAKEUP_DB) },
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
            Self::EnvAmount => {
                const { &linear(ENV_AMOUNT_OCTAVES, &unit::Octaves::OR_OFF, TENTH_OR_HALF) }
            }
            Self::EnvDecay => const { &time(ENV_DECAY_MS, Snap::Whole) },
            Self::MidFreq => const { &frequency(MID_HZ) },
            Self::MidQ => const { &logarithmic(MID_Q, &unit::Quality, Step::ratio(1.10, 1.45)) },
            Self::Ceiling => {
                const { &linear(CEILING_DB, &unit::Decibels, Step::quanta(10.0, 1.0, 10.0)) }
            }
            Self::InputDrive => const { &level(INPUT_DRIVE_DB) },
            Self::DelayMode => const { &Spec::choice::<DelayMode>() },
            Self::DriveMode => const { &Spec::choice::<DriveMode>() },
            Self::Asymmetry => {
                const { &linear(ASYMMETRY, &unit::Percent::BIPOLAR, Step::HUNDREDTHS) }
            }
            // At its top there is no filter: see `cadence_dsp::high_cut`.
            Self::HighCut => const { &frequency(HIGH_CUT_HZ) },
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
