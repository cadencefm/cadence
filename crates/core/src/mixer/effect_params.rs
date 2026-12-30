//! Effect parameter metadata, units, normalization, formatting, and value parsing.

use super::{DelayMode, DriveMode, EffectKind};
use crate::dsp::{
    DRIVE_MAX_OUTPUT_DB, DRIVE_MIN_OUTPUT_DB, OPEN_LOW_PASS_HZ, TONE_MAX_HZ, TONE_MIN_HZ,
};
use crate::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog, FILTER_ENV_PATTERN_COUNT};
use crate::params::{
    format_choice_index, format_compact_db, format_compact_hz, format_compact_ms,
    format_compact_octaves, format_compact_ratio, format_compact_seconds, format_compact_steps,
    format_db, format_hz, format_switch, log_to_norm, norm_to_log, normalize_choice_token,
    nudge_log, nudge_quantized, parse_choice_index, parse_db, parse_hz, parse_ms,
    parse_percent_or_unit, parse_switch,
};
use crate::rack::FilterMode;
use anyhow::{bail, ensure, Context, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterUnit {
    SixteenthSteps,
    Ratio,
    BipolarRatio,
    Seconds,
    Milliseconds,
    Hertz,
    Decibels,
    FilterMode,
    DelayMode,
    DriveMode,
    CompressionRatio,
    Octaves,
    FilterPattern,
    QFactor,
    Switch,
}

#[derive(Clone, Copy)]
struct EffectParamSpec {
    name: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    unit: ParameterUnit,
    log: bool,
}

macro_rules! define_effect_params {
    (
        $(
            $variant:ident => (
                $name:literal,
                $label:literal,
                $min:expr,
                $max:expr,
                $unit:ident,
                $scale:ident
                $(, [ $($alias:literal),* $(,)? ])?
            )
        ),+ $(,)?
    ) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
                    unit: ParameterUnit::$unit,
                    log: define_effect_params!(@is_log $scale),
                },
            )+
        ];

        impl EffectParam {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [
                $( Self::$variant, )+
            ];

            pub fn parse(input: &str) -> Option<Self> {
                match normalize_choice_token(input).as_str() {
                    $(
                        $name $( $( | $alias )* )? => Some(Self::$variant),
                    )+
                    _ => None,
                }
            }
        }
    };
    (@is_log lin) => { false };
    (@is_log log) => { true };
}

define_effect_params! {
    Time       => ("time",        "Time",       0.5,    32.0,                               SixteenthSteps,   lin, ["steps"]),
    Feedback   => ("feedback",    "Feedback",   0.0,    0.88,                               Ratio,            lin, ["fb"]),
    Mix        => ("mix",         "Mix",        0.0,    1.0,                                Ratio,            lin, ["wet"]),
    Size       => ("size",        "Size",       0.0,    1.0,                                Ratio,            lin, ["room"]),
    Decay      => ("decay",       "Decay",      0.2,    12.0,                               Seconds,          lin),
    Damping    => ("damping",     "Damping",    500.0,  18000.0,                            Hertz,            log),
    Predelay   => ("predelay",    "Predelay",   0.0,    120.0,                              Milliseconds,     lin),
    Width      => ("width",       "Width",      0.0,    1.0,                                Ratio,            lin),
    Hpf        => ("hpf",         "HPF",        20.0,   600.0,                              Hertz,            log),
    Low        => ("low",         "Low",        -12.0,  12.0,                               Decibels,         lin),
    Mid        => ("mid",         "Mid",        -12.0,  12.0,                               Decibels,         lin),
    High       => ("high",        "High",       -12.0,  12.0,                               Decibels,         lin),
    Rate       => ("rate",        "Rate",       0.05,   6.0,                                Hertz,            log),
    Depth      => ("depth",       "Depth",      0.0,    1.0,                                Ratio,            lin),
    Drive      => ("drive",       "Drive",      0.0,    1.0,                                Ratio,            lin),
    Tone       => ("tone",        "Tone",       TONE_MIN_HZ, TONE_MAX_HZ,                          Hertz,            log),
    Output     => ("output",      "Output",     DRIVE_MIN_OUTPUT_DB, DRIVE_MAX_OUTPUT_DB,                Decibels,         lin),
    FilterMode => ("filter_mode", "Mode",      0.0,    (FilterMode::ALL.len() - 1) as f32, FilterMode,       lin, ["filtermode"]),
    Cutoff     => ("cutoff",      "Cutoff",     20.0,   OPEN_LOW_PASS_HZ,                          Hertz,            log, ["freq", "frequency"]),
    Resonance  => ("resonance",   "Resonance",  0.0,    0.95,                               Ratio,            lin, ["res", "q"]),
    Threshold  => ("threshold",   "Threshold",  -48.0,  0.0,                                Decibels,         lin, ["thresh"]),
    Ratio      => ("ratio",       "Ratio",      1.0,    20.0,                               CompressionRatio, log),
    Attack     => ("attack",      "Attack",     0.5,    100.0,                              Milliseconds,     log),
    Release    => ("release",     "Release",    10.0,   1000.0,                             Milliseconds,     log),
    Makeup     => ("makeup",      "Makeup",     -6.0,   24.0,                               Decibels,         lin, ["gain"]),
    EnvPattern => ("env_pattern", "Pattern",    0.0,    (FILTER_ENV_PATTERN_COUNT - 1) as f32, FilterPattern, lin, ["pattern", "pat", "wave", "groove"]),
    EnvAmount  => ("env_amount",  "Env Amount", -4.0,   4.0,                                Octaves,          lin, ["amount", "amt", "env", "env_amt"]),
    EnvDecay   => ("env_decay",   "Env Decay",  15.0,   1500.0,                             Milliseconds,     log, ["env_dec", "decay_ms"]),
    MidFreq    => ("mid_hz",      "Mid Freq",   160.0,  6000.0,                             Hertz,            log, ["mid_freq", "midfreq"]),
    MidQ       => ("mid_q",       "Mid Q",      0.3,    8.0,                                QFactor,          log, ["midq"]),
    Ceiling    => ("ceiling",     "Ceiling",    -18.0,  -0.1,                               Decibels,         lin, ["ceil"]),
    InputDrive => ("input_drive", "In Drive",   0.0,    24.0,                               Decibels,         lin, ["in_drive", "indrive"]),
    DelayMode  => ("delay_mode",  "Mode",       0.0,    (DelayMode::ALL.len() - 1) as f32,  DelayMode,        lin, ["delaymode"]),
    DriveMode  => ("drive_mode",  "Mode",       0.0,    (DriveMode::ALL.len() - 1) as f32,  DriveMode,        lin, ["drivemode"]),
    Asymmetry  => ("asymmetry",   "Asym",       -1.0,   1.0,                                BipolarRatio,     lin, ["asym", "bias", "symmetry", "sym"]),
    DcBlock    => ("dc_block",    "DC Block",   0.0,    1.0,                                Switch,           lin, ["dcblock", "dc"]),
}

impl EffectParam {
    pub const DELAY: [Self; 5] = [
        Self::DelayMode,
        Self::Time,
        Self::Feedback,
        Self::Tone,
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
    pub const CHORUS: [Self; 5] = [Self::Rate, Self::Depth, Self::Width, Self::Tone, Self::Mix];
    pub const DRIVE: [Self; 7] = [
        Self::DriveMode,
        Self::Drive,
        Self::Asymmetry,
        Self::Tone,
        Self::Output,
        Self::Mix,
        Self::DcBlock,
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

    #[inline]
    pub fn is_logarithmic(self) -> bool {
        self.spec().log
    }

    pub fn is_discrete(self) -> bool {
        matches!(
            self.unit(),
            ParameterUnit::FilterMode
                | ParameterUnit::DelayMode
                | ParameterUnit::DriveMode
                | ParameterUnit::FilterPattern
                | ParameterUnit::Switch
        )
    }

    pub fn validate_native(self, value: f32) -> Result<()> {
        let (lo, hi) = self.range();
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "{} must be within {lo}..{hi}",
            self.label()
        );
        if self.is_discrete() {
            ensure!(
                (value - value.round()).abs() <= 1e-4,
                "{} expects a whole discrete value",
                self.label()
            );
        }
        Ok(())
    }

    pub fn parse_for_kind(kind: &EffectKind, input: &str) -> Option<Self> {
        let key = normalize_choice_token(input);
        if key == "mode" {
            return match kind {
                EffectKind::Filter(_) => Some(Self::FilterMode),
                EffectKind::Delay(_) => Some(Self::DelayMode),
                EffectKind::Drive(_) => Some(Self::DriveMode),
                _ => None,
            };
        }
        Self::parse(&key)
    }

    pub fn range(self) -> (f32, f32) {
        let s = self.spec();
        (s.min, s.max)
    }

    pub fn unit(self) -> ParameterUnit {
        self.spec().unit
    }

    /// Human-readable accepted units hint for exact text entry.
    pub fn units_hint(self) -> &'static str {
        match self.unit() {
            ParameterUnit::SixteenthSteps => {
                "16th-note steps or fractions (e.g. 3, 1.5, 3/16, 1/8)"
            }
            ParameterUnit::Ratio => "0..1 or 0%..100% (e.g. 0.5, 50%)",
            ParameterUnit::BipolarRatio => "-1..+1 or -100%..+100% (e.g. +25%, -0.5, sym)",
            ParameterUnit::Seconds => "s or ms (e.g. 2.5s, 400ms)",
            ParameterUnit::Milliseconds => "ms or s (e.g. 25ms, 0.2s)",
            ParameterUnit::Hertz => "Hz or kHz (e.g. 1200hz, 1.8khz)",
            ParameterUnit::Decibels => "dB (e.g. -6db, +3db, 0db)",
            ParameterUnit::FilterMode => "lp / bp / hp / acid / lp6 (or index)",
            ParameterUnit::DelayMode => "ping_pong / stereo (or index)",
            ParameterUnit::DriveMode => "tape / hard_clip / fold (or index)",
            ParameterUnit::CompressionRatio => "ratio (e.g. 4, 8:1)",
            ParameterUnit::Octaves => "octaves (e.g. +2.5, -1.5, off)",
            ParameterUnit::FilterPattern => "groove ID 0–127 or groove name",
            ParameterUnit::QFactor => "Q factor (e.g. 0.7, 2.5, 6.0)",
            ParameterUnit::Switch => "on / off",
        }
    }

    pub fn nudge_native(self, current: f32, direction: i8, coarse: bool) -> f32 {
        self.nudge_native_inner(
            current,
            direction,
            coarse,
            FilterGrooveCatalog::step_slot_id,
        )
    }

    pub fn nudge_native_with(
        self,
        current: f32,
        direction: i8,
        coarse: bool,
        grooves: &FilterGrooveCatalog,
    ) -> f32 {
        self.nudge_native_inner(current, direction, coarse, |cur, step| {
            grooves.step_id(cur, step)
        })
    }

    fn nudge_native_inner(
        self,
        current: f32,
        direction: i8,
        coarse: bool,
        step_groove: impl FnOnce(u8, isize) -> u8,
    ) -> f32 {
        let (min, max) = self.range();
        let next = match self.unit() {
            ParameterUnit::Ratio | ParameterUnit::BipolarRatio => {
                nudge_quantized(current, direction, 100.0, 1.0, 5.0, coarse)
            }
            ParameterUnit::SixteenthSteps => {
                nudge_quantized(current, direction, 4.0, 1.0, 4.0, coarse)
            }
            ParameterUnit::Seconds | ParameterUnit::Octaves => {
                nudge_quantized(current, direction, 10.0, 1.0, 5.0, coarse)
            }
            ParameterUnit::Milliseconds => {
                if self == Self::EnvDecay {
                    nudge_log(current, direction, 1.12, 1.4, coarse).round()
                } else if self.is_logarithmic() {
                    let raw = nudge_log(current, direction, 1.12, 1.4, coarse);
                    if raw < 10.0 {
                        (raw * 10.0).round() / 10.0
                    } else {
                        raw.round()
                    }
                } else {
                    nudge_quantized(current, direction, 1.0, 1.0, 10.0, coarse)
                }
            }
            ParameterUnit::Hertz => nudge_log(current, direction, 1.08, 1.35, coarse),
            ParameterUnit::Decibels => {
                if self == Self::Ceiling {
                    nudge_quantized(current, direction, 10.0, 1.0, 10.0, coarse)
                } else {
                    nudge_quantized(current, direction, 2.0, 1.0, 4.0, coarse)
                }
            }
            ParameterUnit::FilterMode
            | ParameterUnit::DelayMode
            | ParameterUnit::DriveMode
            | ParameterUnit::Switch => current.round() + f32::from(direction),
            ParameterUnit::CompressionRatio => {
                nudge_quantized(current, direction, 2.0, 1.0, 4.0, coarse)
            }
            ParameterUnit::FilterPattern => {
                let step = isize::from(direction) * if coarse { 5 } else { 1 };
                let cur = current
                    .round()
                    .clamp(0.0, (FILTER_ENV_PATTERN_COUNT - 1) as f32)
                    as u8;
                f32::from(step_groove(cur, step))
            }
            ParameterUnit::QFactor => nudge_log(current, direction, 1.10, 1.45, coarse),
        };
        next.clamp(min, max)
    }

    pub fn format_compact_dial_with(self, v: f32, grooves: &FilterGrooveCatalog) -> String {
        match self.unit() {
            ParameterUnit::SixteenthSteps => format_compact_steps(v),
            ParameterUnit::Ratio => format!("{:.0}%", v * 100.0),
            ParameterUnit::BipolarRatio => {
                if v.abs() < 0.005 {
                    "0%".into()
                } else {
                    format!("{:+.0}%", v * 100.0)
                }
            }
            ParameterUnit::Seconds => format_compact_seconds(v),
            ParameterUnit::Milliseconds => format_compact_ms(v),
            ParameterUnit::Hertz => format_compact_hz(v),
            ParameterUnit::Decibels => format_compact_db(v),
            ParameterUnit::FilterMode => format_choice_index::<FilterMode>(v).into(),
            ParameterUnit::DelayMode => format_choice_index::<DelayMode>(v).into(),
            ParameterUnit::DriveMode => format_choice_index::<DriveMode>(v).into(),
            ParameterUnit::CompressionRatio => format_compact_ratio(v),
            ParameterUnit::Octaves => {
                if v.abs() < 0.02 {
                    "Off".into()
                } else {
                    format_compact_octaves(v)
                }
            }
            ParameterUnit::FilterPattern => {
                let idx = if v.is_finite() {
                    v.round().clamp(0.0, (FILTER_ENV_PATTERN_COUNT - 1) as f32) as u8
                } else {
                    0
                };
                grooves.preset(idx).name
            }
            ParameterUnit::QFactor => format!("{v:.2}"),
            ParameterUnit::Switch => format_switch(v).into(),
        }
    }

    pub fn normalize(self, value: f32) -> f32 {
        if !value.is_finite() {
            return 0.0;
        }
        let s = self.spec();
        if s.log {
            log_to_norm(value, s.min, s.max)
        } else {
            ((value - s.min) / (s.max - s.min)).clamp(0.0, 1.0)
        }
    }

    pub fn denormalize(self, value: f32) -> f32 {
        let n = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let s = self.spec();
        if s.log {
            norm_to_log(n, s.min, s.max)
        } else {
            let raw = s.min + n * (s.max - s.min);
            if self.is_discrete() {
                raw.round().clamp(s.min, s.max)
            } else {
                raw.clamp(s.min, s.max)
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

    pub fn format_normalized(self, n: f32) -> String {
        self.format_native(self.denormalize(n))
    }

    pub fn format_normalized_with(self, n: f32, grooves: &FilterGrooveCatalog) -> String {
        self.format_native_with(self.denormalize(n), grooves)
    }

    pub fn format_native(self, v: f32) -> String {
        self.format_native_inner(v, |idx| FilterEnvPreset::neutral(idx).name)
    }

    pub fn format_native_with(self, v: f32, grooves: &FilterGrooveCatalog) -> String {
        self.format_native_inner(v, |idx| grooves.preset(idx).name)
    }

    fn format_native_inner(self, v: f32, lookup_groove_name: impl FnOnce(u8) -> String) -> String {
        match self.unit() {
            ParameterUnit::SixteenthSteps => format!("{v:.2} steps"),
            ParameterUnit::Ratio => format!("{:.0}%", v * 100.0),
            ParameterUnit::BipolarRatio => {
                if v.abs() < 0.005 {
                    "0%".into()
                } else {
                    format!("{:+.0}%", v * 100.0)
                }
            }
            ParameterUnit::Seconds => format!("{v:.2} s"),
            ParameterUnit::Milliseconds => format!("{v:.1} ms"),
            ParameterUnit::Hertz => format_hz(v),
            ParameterUnit::Decibels => format_db(v),
            ParameterUnit::FilterMode => format_choice_index::<FilterMode>(v).into(),
            ParameterUnit::DelayMode => format_choice_index::<DelayMode>(v).into(),
            ParameterUnit::DriveMode => format_choice_index::<DriveMode>(v).into(),
            ParameterUnit::CompressionRatio => format!("{v:.1}:1"),
            ParameterUnit::Octaves => {
                if v.abs() < 0.02 {
                    "Off".into()
                } else {
                    format!("{v:+.2} oct")
                }
            }
            ParameterUnit::FilterPattern => {
                let idx = if v.is_finite() {
                    v.round().clamp(0.0, (FILTER_ENV_PATTERN_COUNT - 1) as f32) as u8
                } else {
                    0
                };
                lookup_groove_name(idx)
            }
            ParameterUnit::QFactor => format!("{v:.2}"),
            ParameterUnit::Switch => format_switch(v).into(),
        }
    }

    pub fn parse_value_native(self, input: &str) -> Result<f32> {
        self.parse_value_native_inner(input, |_| None)
    }

    pub fn parse_value_native_with(
        self,
        input: &str,
        grooves: &FilterGrooveCatalog,
    ) -> Result<f32> {
        self.parse_value_native_inner(input, |query| grooves.find_by_name(query))
    }

    fn parse_value_native_inner(
        self,
        input: &str,
        find_groove: impl FnOnce(&str) -> Option<u8>,
    ) -> Result<f32> {
        let raw = input.trim().to_ascii_lowercase();
        let value = match self.unit() {
            ParameterUnit::SixteenthSteps => {
                if let Some((numerator, denominator)) = raw.split_once('/') {
                    let numerator = numerator
                        .trim()
                        .parse::<u32>()
                        .context("Delay fraction expects numerator/denominator, such as 3/16")?;
                    let denominator = denominator
                        .trim()
                        .parse::<u32>()
                        .context("Delay fraction expects numerator/denominator, such as 3/16")?;
                    ensure!(
                        denominator != 0,
                        "Delay fraction denominator must be positive"
                    );
                    // Fractions are note values: one whole note contains 16 steps.
                    numerator as f32 * 16.0 / denominator as f32
                } else {
                    raw.strip_suffix("steps")
                        .or_else(|| raw.strip_suffix("step"))
                        .unwrap_or(&raw)
                        .trim()
                        .parse::<f32>()
                        .context(
                            "Delay time expects sixteenth-note steps or a note fraction such as 1/8",
                        )?
                }
            }
            ParameterUnit::Ratio => parse_percent_or_unit(&raw)?,
            ParameterUnit::BipolarRatio => {
                if matches!(raw.as_str(), "sym" | "center" | "off") {
                    0.0
                } else {
                    parse_percent_or_unit(&raw)?
                }
            }
            ParameterUnit::Seconds => {
                if let Some(v) = raw.strip_suffix("ms") {
                    v.trim().parse::<f32>()? / 1000.0
                } else {
                    raw.strip_suffix('s').unwrap_or(&raw).trim().parse()?
                }
            }
            ParameterUnit::Milliseconds => parse_ms(&raw)?,
            ParameterUnit::Hertz => parse_hz(&raw)?,
            ParameterUnit::Decibels => parse_db(&raw)?,
            ParameterUnit::FilterMode => parse_choice_index::<FilterMode>(
                &raw,
                "Filter mode expects lp / bp / hp / acid / lp6",
            )?,
            ParameterUnit::DelayMode => {
                parse_choice_index::<DelayMode>(&raw, "Delay mode expects ping_pong / stereo")?
            }
            ParameterUnit::DriveMode => {
                parse_choice_index::<DriveMode>(&raw, "Drive mode expects tape / hard_clip / fold")?
            }
            ParameterUnit::CompressionRatio => {
                raw.strip_suffix(":1").unwrap_or(&raw).trim().parse()?
            }
            ParameterUnit::Octaves => {
                if matches!(raw.as_str(), "off" | "none") {
                    0.0
                } else {
                    raw.strip_suffix("oct")
                        .or_else(|| raw.strip_suffix("octaves"))
                        .unwrap_or(&raw)
                        .trim()
                        .parse()?
                }
            }
            ParameterUnit::FilterPattern => {
                if let Ok(n) = raw.parse::<u8>() {
                    f32::from(n)
                } else if let Some(id) = find_groove(&raw) {
                    f32::from(id)
                } else {
                    bail!(
                        "Filter pattern expects 0..={} or a groove name",
                        FILTER_ENV_PATTERN_COUNT - 1
                    );
                }
            }
            ParameterUnit::Switch => parse_switch(&raw, self.label())?,
            ParameterUnit::QFactor => {
                let trimmed = raw.strip_prefix('q').unwrap_or(&raw);
                trimmed
                    .strip_suffix('q')
                    .unwrap_or(trimmed)
                    .trim()
                    .parse()?
            }
        };
        let (lo, hi) = self.range();
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "{} must be within {lo}..{hi}",
            self.label()
        );
        Ok(value)
    }

    pub fn parse_value(self, input: &str) -> Result<f32> {
        Ok(self.normalize(self.parse_value_native(input)?))
    }

    pub fn parse_value_with(self, input: &str, grooves: &FilterGrooveCatalog) -> Result<f32> {
        Ok(self.normalize(self.parse_value_native_with(input, grooves)?))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectParamDescriptor {
    pub param: EffectParam,
    pub native_value: f32,
    pub normalized: f32,
    pub formatted: String,
}
