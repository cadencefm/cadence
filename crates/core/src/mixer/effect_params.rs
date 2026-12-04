//! Effect parameter identifiers, ranges, and `[0.0, 1.0]` normalization for
//! lowered studio [`super::EffectDevice`]s and [`super::MixerAutomation`]s.

use super::{DelayMode, DriveMode, EffectKind};
use crate::dsp::math::{log_to_norm, norm_to_log};
use crate::dsp::saturate::{
    DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB, DRIVE_MIN_TONE_HZ,
};
use crate::filter_patterns::FILTER_ENV_PATTERN_COUNT;
use crate::rack::FilterMode;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy)]
struct EffectParamSpec {
    name: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    log: bool,
    discrete: bool,
}

macro_rules! define_effect_params {
    (
        $(
            $variant:ident => (
                $name:literal,
                $label:literal,
                $min:expr,
                $max:expr,
                $scale:ident,
                $discrete:literal
            )
        ),+ $(,)?
    ) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[repr(u8)]
        pub enum EffectParam {
            $( $variant, )+
        }

        const EFFECT_SPECS: [EffectParamSpec; [ $( EffectParam::$variant ),+ ].len()] = [
            $(
                EffectParamSpec {
                    name: $name,
                    label: $label,
                    min: $min,
                    max: $max,
                    log: define_effect_params!(@is_log $scale),
                    discrete: $discrete,
                },
            )+
        ];

        impl EffectParam {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [
                $( Self::$variant, )+
            ];
        }
    };
    (@is_log lin) => { false };
    (@is_log log) => { true };
}

define_effect_params! {
    Time       => ("time",        "Time",       0.5,    32.0,                                   lin, false),
    Feedback   => ("feedback",    "Feedback",   0.0,    0.88,                                   lin, false),
    Mix        => ("mix",         "Mix",        0.0,    1.0,                                    lin, false),
    Size       => ("size",         "Size",       0.0,    1.0,                                    lin, false),
    Decay      => ("decay",       "Decay",      0.2,    12.0,                                   lin, false),
    Damping    => ("damping",     "Damping",    500.0,  18_000.0,                               log, false),
    Predelay   => ("predelay",    "Predelay",   0.0,    120.0,                                  lin, false),
    Width      => ("width",       "Width",      0.0,    1.0,                                    lin, false),
    Hpf        => ("hpf",         "HPF",        20.0,   600.0,                                  log, false),
    Low        => ("low",         "Low",        -12.0,  12.0,                                   lin, false),
    Mid        => ("mid",         "Mid",        -12.0,  12.0,                                   lin, false),
    High       => ("high",        "High",       -12.0,  12.0,                                   lin, false),
    Rate       => ("rate",        "Rate",       0.05,   6.0,                                    log, false),
    Depth      => ("depth",       "Depth",      0.0,    1.0,                                    lin, false),
    Drive      => ("drive",       "Drive",      0.0,    1.0,                                    lin, false),
    Tone       => ("tone",        "Tone",       DRIVE_MIN_TONE_HZ,   DRIVE_MAX_TONE_HZ,         log, false),
    Output     => ("output",      "Output",     DRIVE_MIN_OUTPUT_DB, DRIVE_MAX_OUTPUT_DB,       lin, false),
    FilterMode => ("mode",        "Mode",       0.0,    (FilterMode::ALL.len() - 1) as f32,     lin, true),
    Cutoff     => ("cutoff",      "Cutoff",     20.0,   20_000.0,                               log, false),
    Resonance  => ("resonance",   "Resonance",  0.0,    0.95,                                   lin, false),
    Threshold  => ("threshold",   "Threshold",  -48.0,  0.0,                                    lin, false),
    Ratio      => ("ratio",       "Ratio",      1.0,    20.0,                                   log, false),
    Attack     => ("attack",      "Attack",     0.5,    100.0,                                  log, false),
    Release    => ("release",     "Release",    10.0,   1000.0,                                 log, false),
    Makeup     => ("makeup",      "Makeup",     -6.0,   24.0,                                   lin, false),
    EnvPattern => ("env_pattern", "Pattern",    0.0,    (FILTER_ENV_PATTERN_COUNT - 1) as f32,  lin, true),
    EnvAmount  => ("env_amount",  "Env Amount", -4.0,   4.0,                                    lin, false),
    EnvDecay   => ("env_decay",   "Env Decay",  15.0,   1500.0,                                 log, false),
    MidFreq    => ("mid_hz",      "Mid Freq",   160.0,  6000.0,                                 log, false),
    MidQ       => ("mid_q",       "Mid Q",      0.3,    8.0,                                    log, false),
    Ceiling    => ("ceiling",     "Ceiling",    -18.0,  -0.1,                                   lin, false),
    InputDrive => ("input_drive", "In Drive",   0.0,    24.0,                                   lin, false),
    DelayMode  => ("delay_mode",  "Mode",       0.0,    (DelayMode::ALL.len() - 1) as f32,      lin, true),
    DriveMode  => ("drive_mode",  "Mode",       0.0,    (DriveMode::ALL.len() - 1) as f32,      lin, true),
    Asymmetry  => ("asymmetry",   "Asym",       -1.0,   1.0,                                    lin, false),
}

impl EffectParam {
    pub const DELAY: [Self; 4] = [Self::DelayMode, Self::Time, Self::Feedback, Self::Mix];
    pub const REVERB: [Self; 6] = [
        Self::Size,
        Self::Decay,
        Self::Damping,
        Self::Predelay,
        Self::Width,
        Self::Mix,
    ];
    pub const EQ: [Self; 6] = [
        Self::Hpf,
        Self::Low,
        Self::Mid,
        Self::MidFreq,
        Self::MidQ,
        Self::High,
    ];
    pub const CHORUS: [Self; 4] = [Self::Rate, Self::Depth, Self::Width, Self::Mix];
    pub const DRIVE: [Self; 6] = [
        Self::DriveMode,
        Self::Drive,
        Self::Asymmetry,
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

    #[inline]
    fn spec(self) -> &'static EffectParamSpec {
        &EFFECT_SPECS[self as usize]
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub fn label(self) -> &'static str {
        self.spec().label
    }

    pub fn is_discrete(self) -> bool {
        self.spec().discrete
    }

    pub fn range(self) -> (f32, f32) {
        let s = self.spec();
        (s.min, s.max)
    }

    pub fn normalize(self, value: f32) -> f32 {
        let s = self.spec();
        if s.log {
            log_to_norm(value, s.min, s.max)
        } else if !value.is_finite() || (s.max - s.min).abs() <= f32::EPSILON {
            0.0
        } else {
            ((value - s.min) / (s.max - s.min)).clamp(0.0, 1.0)
        }
    }

    pub fn denormalize(self, value: f32) -> f32 {
        let s = self.spec();
        let n = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if s.log {
            norm_to_log(n, s.min, s.max)
        } else {
            let v = (s.min + n * (s.max - s.min)).clamp(s.min, s.max);
            if s.discrete {
                v.round().clamp(s.min, s.max)
            } else {
                v
            }
        }
    }

    /// Allocation-free application to a prepared copy of a validated device patch.
    pub fn write_kind(self, kind: &mut EffectKind, n: f32) {
        self.write_kind_native(kind, self.denormalize(n));
    }

    pub(crate) fn write_kind_native(self, kind: &mut EffectKind, value: f32) {
        crate::dispatch_effect_kind!(kind, p => p.write_native(self, value));
    }
}
