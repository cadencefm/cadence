//! Single-Point-of-Truth parameter metadata ([`ParamSpec`], [`UpdatePolicy`], [`ValueScale`])
//! composing [`crate::dsp::gain`] and [`crate::dsp::math`] for normalization, nudging,
//! formatting, and string parsing.

use crate::dsp::gain::{
    channel_gain_to_norm, format_db_value, norm_to_channel_gain, nudge_channel_gain_db,
    MAX_CHANNEL_GAIN, MAX_CHANNEL_GAIN_CEILING_DB,
};
use crate::dsp::math::{db_to_lin, log_to_norm, norm_to_log};
use crate::graph::ids::{NodeId, ParamId, SafeTag, WireId};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// Real-time parameter update semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePolicy {
    /// Smoothed continuously on real-time control ticks; freely modulatable.
    Continuous,
    /// Latched on note/trigger onset; modulatable per voice/event.
    OnTrigger,
    /// Alters structural topology or mode; edit-only (not modulatable via `Control` wires).
    Structural,
}

impl UpdatePolicy {
    #[inline]
    pub const fn is_modulatable(self) -> bool {
        !matches!(self, Self::Structural)
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Continuous => "LIVE",
            Self::OnTrigger => "TRIG",
            Self::Structural => "VOICE",
        }
    }
}

/// Authoritative descriptor for one node or smart-wire parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec {
    pub id: ParamId,
    pub tag: SafeTag,
    pub name: &'static str,
    pub scale: ValueScale,
    pub default_norm: f32,
    pub policy: UpdatePolicy,
}

impl ParamSpec {
    #[inline]
    pub const fn new(
        id: u16,
        tag: SafeTag,
        name: &'static str,
        scale: ValueScale,
        default_norm: f32,
        policy: UpdatePolicy,
    ) -> Self {
        Self {
            id: ParamId(id),
            tag,
            name,
            scale,
            default_norm,
            policy,
        }
    }

    #[inline]
    pub const fn is_modulatable(&self) -> bool {
        self.policy.is_modulatable()
    }

    #[inline]
    pub fn normalize(&self, native: f32) -> f32 {
        self.scale.normalize(native)
    }

    #[inline]
    pub fn denormalize(&self, norm: f32) -> f32 {
        self.scale.denormalize(norm)
    }

    #[inline]
    pub fn nudge(&self, norm: f32, steps: i32, coarse: bool) -> f32 {
        self.scale.nudge(norm, steps, coarse)
    }

    #[inline]
    pub fn format(&self, norm: f32) -> String {
        self.scale.format(norm)
    }

    #[inline]
    pub fn parse(&self, input: &str) -> Result<f32> {
        self.scale.parse(input)
    }

    /// Canonical normalized semantic parameter slug (`"cutoff"`, `"decay"`, `"mid_freq"`, etc.).
    #[inline]
    pub fn slug(&self) -> String {
        normalize_choice_token(self.name)
    }
}

/// Human-readable semantic parameter address resolving to a [`crate::graph::ParamTarget`] via
/// [`crate::graph::ProjectGraph::resolve_param_key`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
pub enum ParamKey {
    Node { node: NodeId, slug: String },
    Wire { wire: WireId, slug: String },
}

impl ParamKey {
    #[inline]
    pub fn node(node: NodeId, slug: impl Into<String>) -> Self {
        Self::Node {
            node,
            slug: normalize_choice_token(&slug.into()),
        }
    }

    #[inline]
    pub fn wire(wire: WireId, slug: impl Into<String>) -> Self {
        Self::Wire {
            wire,
            slug: normalize_choice_token(&slug.into()),
        }
    }
}

/// Physical domain, taper, stepping, formatting, and parsing law for a parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ValueScale {
    Linear {
        min: f32,
        max: f32,
        step: f32,
        unit: &'static str,
    },
    /// Perceptual logarithmic taper over `[min, max]` (`min > 0`) for wide-range non-Hz
    /// parameters (`ms` envelope/compressor/resonator times, compression ratios, `Q` factors)
    /// composing [`crate::dsp::math::log_to_norm`] and [`crate::dsp::math::norm_to_log`].
    Log {
        min: f32,
        max: f32,
        unit: &'static str,
    },
    LogHz {
        min_hz: f32,
        max_hz: f32,
    },
    /// Studio console fader taper (`-inf..+6 dB`, `0.75 -> 0.0 dB` unity) composing `dsp::gain`.
    DbFader,
    DbLinear {
        min_db: f32,
        max_db: f32,
        step_db: f32,
    },
    Semitones {
        min: i16,
        max: i16,
    },
    Percent {
        bipolar: bool,
    },
    Choice(&'static [&'static str]),
    Bool,
}

#[inline]
fn sanitize_norm(norm: f32) -> f32 {
    if norm.is_finite() {
        norm.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn clean_zero(v: f32) -> f32 {
    if v.abs() < 1e-6 {
        0.0
    } else {
        v
    }
}

#[inline]
fn format_value_with_unit(v: f32, prec: usize, unit: &str) -> String {
    if unit.is_empty() {
        format!("{v:.prec$}")
    } else if unit == ":1" || unit == "%" {
        format!("{v:.prec$}{unit}")
    } else if prec == 0 && unit == "bars" && (v.round().abs() - 1.0).abs() < 1e-4 {
        format!("{v:.0} bar")
    } else if prec == 0 && unit == "steps" && (v.round().abs() - 1.0).abs() < 1e-4 {
        format!("{v:.0} step")
    } else {
        format!("{v:.prec$} {unit}")
    }
}

/// Normalize a user-entered choice or parameter token for case- and separator-insensitive matching.
#[inline]
pub fn normalize_choice_token(input: &str) -> String {
    input
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '-', '/'], "_")
}

/// Shared contract for closed discrete choice enums (filter modes, drive circuits,
/// oscillator waveforms, routing topologies, UI tabs, etc.) with canonical slugs,
/// human-readable labels, clamping index conversion, case-insensitive parsing,
/// and wrapping cycle navigation.
pub trait ChoiceEnum: Copy + Eq + Sized + 'static {
    const ALL: &'static [Self];
    const LABELS: &'static [&'static str];

    fn slug(self) -> &'static str;
    fn label(self) -> &'static str;

    #[inline]
    fn to_index(self) -> usize {
        Self::ALL.iter().position(|&v| v == self).unwrap_or(0)
    }

    #[inline]
    fn from_index(index: usize) -> Self {
        Self::ALL[index.min(Self::ALL.len() - 1)]
    }

    fn parse(s: &str) -> Option<Self>;

    #[inline]
    fn cycle(self, delta: i32) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = self.to_index() as isize;
        Self::ALL[(idx + delta as isize).rem_euclid(len) as usize]
    }
}

/// Define a closed `#[repr(u8)]` choice enum with `serde(rename_all = "snake_case")`,
/// a [`crate::ChoiceEnum`] implementation, and idiomatic inherent methods
/// (`ALL`, `LABELS`, `slug`, `label`, `to_index`, `from_index`, `parse`, `cycle`).
#[macro_export]
macro_rules! define_choice_enum {
    (@enum
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$var_meta:meta])*
                $variant:ident
            ),+
        }
    ) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[repr(u8)]
        $(#[$enum_meta])*
        $vis enum $name {
            $(
                $(#[$var_meta])*
                $variant,
            )+
        }
    };

    (@inherent) => {
        #[inline]
        pub fn slug(self) -> &'static str {
            <Self as $crate::ChoiceEnum>::slug(self)
        }

        #[inline]
        pub fn label(self) -> &'static str {
            <Self as $crate::ChoiceEnum>::label(self)
        }

        #[inline]
        pub fn to_index(self) -> usize {
            <Self as $crate::ChoiceEnum>::to_index(self)
        }

        #[inline]
        pub fn from_index(index: usize) -> Self {
            <Self as $crate::ChoiceEnum>::from_index(index)
        }

        pub fn parse(input: &str) -> Option<Self> {
            <Self as $crate::ChoiceEnum>::parse(input)
        }

        #[inline]
        pub fn cycle(self, delta: i32) -> Self {
            <Self as $crate::ChoiceEnum>::cycle(self, delta)
        }
    };

    (@trait_body {
        $(
            $variant:ident => ($slug:literal, $label:literal, [ $($alias:literal),* ])
        ),+
    }) => {
        #[inline]
        fn slug(self) -> &'static str {
            match self {
                $( Self::$variant => $slug, )+
            }
        }

        #[inline]
        fn label(self) -> &'static str {
            match self {
                $( Self::$variant => $label, )+
            }
        }

        #[inline]
        fn to_index(self) -> usize {
            self as usize
        }

        fn parse(input: &str) -> Option<Self> {
            let key = $crate::normalize_choice_token(input);
            match key.as_str() {
                $(
                    $slug $( | $alias )* => Some(Self::$variant),
                )+
                _ => <Self as $crate::ChoiceEnum>::ALL
                    .iter()
                    .copied()
                    .find(|v| $crate::normalize_choice_token(v.label()) == key),
            }
        }
    };

    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident [array] {
            $(
                $(#[$var_meta:meta])*
                $variant:ident => ($slug:literal, $label:literal $(, [ $($alias:literal),* $(,)? ])? )
            ),+ $(,)?
        }
    ) => {
        $crate::define_choice_enum! {
            @enum
            $(#[$enum_meta])*
            $vis enum $name {
                $(
                    $(#[$var_meta])*
                    $variant
                ),+
            }
        }

        impl $name {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [ $( Self::$variant ),+ ];
            pub const LABELS: [&'static str; [ $( Self::$variant ),+ ].len()] = [ $( $label ),+ ];
            $crate::define_choice_enum!(@inherent);
        }

        impl $crate::ChoiceEnum for $name {
            const ALL: &'static [Self] = &Self::ALL;
            const LABELS: &'static [&'static str] = &Self::LABELS;
            $crate::define_choice_enum! {
                @trait_body {
                    $(
                        $variant => ($slug, $label, [ $( $($alias),* )? ])
                    ),+
                }
            }
        }
    };

    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$var_meta:meta])*
                $variant:ident => ($slug:literal, $label:literal $(, [ $($alias:literal),* $(,)? ])? )
            ),+ $(,)?
        }
    ) => {
        $crate::define_choice_enum! {
            @enum
            $(#[$enum_meta])*
            $vis enum $name {
                $(
                    $(#[$var_meta])*
                    $variant
                ),+
            }
        }

        impl $name {
            pub const ALL: &'static [Self] = &[ $( Self::$variant ),+ ];
            pub const LABELS: &'static [&'static str] = &[ $( $label ),+ ];
            $crate::define_choice_enum!(@inherent);
        }

        impl $crate::ChoiceEnum for $name {
            const ALL: &'static [Self] = Self::ALL;
            const LABELS: &'static [&'static str] = Self::LABELS;
            $crate::define_choice_enum! {
                @trait_body {
                    $(
                        $variant => ($slug, $label, [ $( $($alias),* )? ])
                    ),+
                }
            }
        }
    };
}

#[inline]
fn normalize_token(raw: &str) -> String {
    normalize_choice_token(raw)
}

impl ValueScale {
    /// True when the scale is centered symmetrically around zero (bipolar pan, detune, gain cut/boost, etc.).
    #[inline]
    pub fn is_bipolar(&self) -> bool {
        match *self {
            Self::Percent { bipolar } => bipolar,
            Self::Linear { min, max, .. } => min < 0.0 && max > 0.0 && (min + max).abs() < 1e-3,
            Self::DbLinear { min_db, max_db, .. } => {
                min_db < 0.0 && max_db > 0.0 && (min_db + max_db).abs() < 1e-3
            }
            Self::Semitones { min, max } => min < 0 && max > 0 && min == -max,
            _ => false,
        }
    }

    /// Map a native physical value onto normalized `[0.0, 1.0]`.
    #[inline]
    pub fn normalize(&self, native: f32) -> f32 {
        match *self {
            Self::Linear { min, max, .. } => {
                if !native.is_finite() || (max - min).abs() <= f32::EPSILON {
                    0.0
                } else {
                    ((native - min) / (max - min)).clamp(0.0, 1.0)
                }
            }
            Self::Log { min, max, .. } => log_to_norm(native, min, max),
            Self::LogHz { min_hz, max_hz } => log_to_norm(native, min_hz, max_hz),
            Self::DbFader => channel_gain_to_norm(native),
            Self::DbLinear { min_db, max_db, .. } => {
                if !native.is_finite() || (max_db - min_db).abs() <= f32::EPSILON {
                    0.0
                } else {
                    ((native - min_db) / (max_db - min_db)).clamp(0.0, 1.0)
                }
            }
            Self::Semitones { min, max } => {
                let lo = f32::from(min);
                let hi = f32::from(max);
                if !native.is_finite() || (hi - lo).abs() <= f32::EPSILON {
                    0.0
                } else {
                    ((native - lo) / (hi - lo)).clamp(0.0, 1.0)
                }
            }
            Self::Percent { bipolar } => {
                if !native.is_finite() {
                    if bipolar {
                        0.5
                    } else {
                        0.0
                    }
                } else if bipolar {
                    ((native.clamp(-1.0, 1.0) + 1.0) * 0.5).clamp(0.0, 1.0)
                } else {
                    native.clamp(0.0, 1.0)
                }
            }
            Self::Choice(labels) => {
                let max_idx = labels.len().saturating_sub(1);
                if !native.is_finite() || max_idx == 0 {
                    0.0
                } else {
                    (native.round().clamp(0.0, max_idx as f32) / max_idx as f32).clamp(0.0, 1.0)
                }
            }
            Self::Bool => {
                if native.is_finite() && native >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    /// Map a normalized `[0.0, 1.0]` value back into its native physical domain.
    #[inline]
    pub fn denormalize(&self, norm: f32) -> f32 {
        let n = sanitize_norm(norm);
        match *self {
            Self::Linear { min, max, .. } => clean_zero((min + n * (max - min)).clamp(min, max)),
            Self::Log { min, max, .. } => norm_to_log(n, min, max),
            Self::LogHz { min_hz, max_hz } => norm_to_log(n, min_hz, max_hz),
            Self::DbFader => norm_to_channel_gain(n),
            Self::DbLinear { min_db, max_db, .. } => {
                clean_zero((min_db + n * (max_db - min_db)).clamp(min_db, max_db))
            }
            Self::Semitones { min, max } => {
                let lo = f32::from(min);
                let hi = f32::from(max);
                clean_zero((lo + n * (hi - lo)).round().clamp(lo, hi))
            }
            Self::Percent { bipolar } => {
                if bipolar {
                    clean_zero((n * 2.0 - 1.0).clamp(-1.0, 1.0))
                } else {
                    n
                }
            }
            Self::Choice(labels) => {
                let max_idx = labels.len().saturating_sub(1) as f32;
                (n * max_idx).round().clamp(0.0, max_idx)
            }
            Self::Bool => {
                if n >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    /// Step a normalized `[0.0, 1.0]` parameter by `steps` increments (`coarse` = `5x` / octave).
    pub fn nudge(&self, norm: f32, steps: i32, coarse: bool) -> f32 {
        let n = sanitize_norm(norm);
        if steps == 0 {
            return n;
        }
        match *self {
            Self::Linear { min, max, step, .. } => {
                let s = step.abs().max(1e-4);
                let mult = if coarse { 5.0 } else { 1.0 };
                let cur = self.denormalize(n);
                let snapped = (cur / s).round() * s;
                let next = (snapped + (steps as f32) * s * mult).clamp(min, max);
                self.normalize(clean_zero(next))
            }
            Self::Log { min, max, .. } => {
                let cur = self.denormalize(n);
                let factor: f32 = if coarse { 1.35 } else { 1.06 };
                let next = (cur * factor.powi(steps)).clamp(min, max);
                log_to_norm(next, min, max)
            }
            Self::LogHz { min_hz, max_hz } => {
                let cur = self.denormalize(n);
                let factor: f32 = if coarse { 1.35 } else { 1.06 };
                let next = (cur * factor.powi(steps)).clamp(min_hz, max_hz);
                log_to_norm(next, min_hz, max_hz)
            }
            Self::DbFader => {
                let step_db = if coarse { 3.0 } else { 1.0 };
                let gain = norm_to_channel_gain(n);
                let next_gain = nudge_channel_gain_db(gain, (steps as f32) * step_db);
                channel_gain_to_norm(next_gain)
            }
            Self::DbLinear {
                min_db,
                max_db,
                step_db,
            } => {
                let s = step_db.abs().max(0.05);
                let mult = if coarse { 5.0 } else { 1.0 };
                let cur = self.denormalize(n);
                let snapped = (cur / s).round() * s;
                let next = (snapped + (steps as f32) * s * mult).clamp(min_db, max_db);
                self.normalize(clean_zero(next))
            }
            Self::Semitones { min, max } => {
                let span = if coarse { 12 } else { 1 };
                let cur = self.denormalize(n).round() as i32;
                let next = (cur + steps.saturating_mul(span)).clamp(i32::from(min), i32::from(max));
                self.normalize(next as f32)
            }
            Self::Percent { bipolar } => {
                let step = if coarse { 0.05 } else { 0.01 };
                let cur = (self.denormalize(n) * 100.0).round() / 100.0;
                let (lo, hi) = if bipolar { (-1.0, 1.0) } else { (0.0, 1.0) };
                let next = clean_zero((cur + (steps as f32) * step).clamp(lo, hi));
                self.normalize(next)
            }
            Self::Choice(labels) => {
                let max_idx = labels.len().saturating_sub(1) as i32;
                let span = if coarse { 5 } else { 1 };
                let cur = self.denormalize(n).round() as i32;
                let next = (cur + steps.saturating_mul(span)).clamp(0, max_idx);
                self.normalize(next as f32)
            }
            Self::Bool => {
                if steps > 0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    /// Format a normalized `[0.0, 1.0]` value as a human-readable string with physical units.
    pub fn format(&self, norm: f32) -> String {
        match *self {
            Self::Linear { step, unit, .. } => {
                let v = self.denormalize(norm);
                if unit == "ms" && v >= 1_000.0 {
                    return format!("{:.2} s", v / 1_000.0);
                }
                let prec = if step >= 1.0 {
                    0
                } else if step >= 0.1 {
                    1
                } else {
                    2
                };
                format_value_with_unit(v, prec, unit)
            }
            Self::Log { unit, .. } => {
                let v = self.denormalize(norm);
                if unit == "ms" && v >= 1_000.0 {
                    return format!("{:.2} s", v / 1_000.0);
                }
                let prec = if v < 10.0 {
                    2
                } else if v < 100.0 {
                    1
                } else {
                    0
                };
                format_value_with_unit(v, prec, unit)
            }
            Self::LogHz { .. } => {
                let hz = self.denormalize(norm);
                if hz >= 1_000.0 {
                    format!("{:.2} kHz", hz / 1_000.0)
                } else if hz < 10.0 {
                    format!("{hz:.2} Hz")
                } else if hz < 100.0 {
                    format!("{hz:.1} Hz")
                } else {
                    format!("{hz:.0} Hz")
                }
            }
            Self::DbFader => {
                let gain = norm_to_channel_gain(norm);
                format!("{} dB", format_db_value(gain))
            }
            Self::DbLinear { .. } => {
                let db = self.denormalize(norm);
                if db.abs() < 0.05 {
                    "0.0 dB".into()
                } else {
                    format!("{db:+.1} dB")
                }
            }
            Self::Semitones { .. } => {
                let st = self.denormalize(norm).round() as i32;
                if st == 0 {
                    "0 st".into()
                } else {
                    format!("{st:+} st")
                }
            }
            Self::Percent { bipolar } => {
                let pct = self.denormalize(norm) * 100.0;
                if bipolar {
                    if pct.abs() < 0.05 {
                        "0%".into()
                    } else {
                        format!("{pct:+.0}%")
                    }
                } else {
                    format!("{:.0}%", pct.max(0.0))
                }
            }
            Self::Choice(labels) => {
                let idx = self.denormalize(norm).round().max(0.0) as usize;
                labels.get(idx).copied().unwrap_or("-").to_string()
            }
            Self::Bool => {
                if self.denormalize(norm) >= 0.5 {
                    "On".into()
                } else {
                    "Off".into()
                }
            }
        }
    }

    /// Parse a user string (with or without unit suffix) into normalized `[0.0, 1.0]`.
    pub fn parse(&self, input: &str) -> Result<f32> {
        let trimmed = input.trim();
        ensure!(!trimmed.is_empty(), "Empty parameter value");
        let lower = trimmed.to_ascii_lowercase();

        match *self {
            Self::Linear { min, max, unit, .. } | Self::Log { min, max, unit } => {
                let v = if unit == "ms" {
                    if let Some(ms) = lower.strip_suffix("ms") {
                        ms.trim().parse::<f32>()?
                    } else if let Some(sec) = lower.strip_suffix('s') {
                        sec.trim().parse::<f32>()? * 1_000.0
                    } else {
                        lower.parse::<f32>()?
                    }
                } else {
                    let unit_lower = unit.to_ascii_lowercase();
                    let stripped = if !unit_lower.is_empty() {
                        lower.strip_suffix(unit_lower.as_str()).unwrap_or(&lower)
                    } else {
                        lower.as_str()
                    };
                    let stripped = stripped
                        .strip_suffix("steps")
                        .or_else(|| stripped.strip_suffix("step"))
                        .or_else(|| stripped.strip_suffix("bars"))
                        .or_else(|| stripped.strip_suffix("bar"))
                        .unwrap_or(stripped)
                        .trim();
                    stripped
                        .parse::<f32>()
                        .with_context(|| format!("Invalid numeric value '{trimmed}'"))?
                };
                ensure!(
                    v.is_finite() && (min..=max).contains(&v),
                    "Value {v} out of range {min}..={max}"
                );
                Ok(self.normalize(v))
            }
            Self::LogHz { min_hz, max_hz } => {
                let hz = if let Some(khz) = lower.strip_suffix("khz") {
                    khz.trim().parse::<f32>()? * 1_000.0
                } else {
                    lower
                        .strip_suffix("hz")
                        .unwrap_or(&lower)
                        .trim()
                        .parse::<f32>()
                        .with_context(|| format!("Invalid frequency '{trimmed}'"))?
                };
                ensure!(
                    hz.is_finite() && (min_hz..=max_hz).contains(&hz),
                    "Frequency {hz} Hz out of range {min_hz}..={max_hz} Hz"
                );
                Ok(log_to_norm(hz, min_hz, max_hz))
            }
            Self::DbFader => {
                const ERR: &str = "Fader gain must be within -inf..+6.0 dB (or 0%..200%)";
                if let Some(pct) = trimmed.strip_suffix('%') {
                    let p: f32 = pct.trim().parse().map_err(|_| anyhow!("{ERR}"))?;
                    let lin = p / 100.0;
                    ensure!(
                        p.is_finite() && lin.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&lin),
                        "{ERR}"
                    );
                    return Ok(channel_gain_to_norm(lin));
                }
                let num = lower.strip_suffix("db").unwrap_or(&lower).trim();
                if num == "-inf" {
                    return Ok(0.0);
                }
                let db: f32 = num.parse().map_err(|_| anyhow!("{ERR}"))?;
                ensure!(db.is_finite() && db <= MAX_CHANNEL_GAIN_CEILING_DB, "{ERR}");
                let lin = if db == 0.0 { 1.0 } else { db_to_lin(db) };
                ensure!(
                    lin.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&lin),
                    "{ERR}"
                );
                Ok(channel_gain_to_norm(lin))
            }
            Self::DbLinear { min_db, max_db, .. } => {
                let db: f32 = lower
                    .strip_suffix("db")
                    .unwrap_or(&lower)
                    .trim()
                    .parse()
                    .with_context(|| format!("Invalid dB value '{trimmed}'"))?;
                ensure!(
                    db.is_finite() && (min_db..=max_db).contains(&db),
                    "Value {db} dB out of range {min_db}..={max_db} dB"
                );
                Ok(self.normalize(db))
            }
            Self::Semitones { min, max } => {
                let raw_num = lower
                    .strip_suffix("semitones")
                    .or_else(|| lower.strip_suffix("semitone"))
                    .or_else(|| lower.strip_suffix("st"))
                    .unwrap_or(&lower)
                    .trim();
                let st: f32 = raw_num
                    .parse()
                    .with_context(|| format!("Invalid semitone offset '{trimmed}'"))?;
                ensure!(
                    st.is_finite()
                        && (st - st.round()).abs() < 1e-4
                        && (f32::from(min)..=f32::from(max)).contains(&st),
                    "Semitone offset must be an integer within {min}..={max}"
                );
                Ok(self.normalize(st.round()))
            }
            Self::Percent { bipolar } => {
                if bipolar {
                    if matches!(lower.as_str(), "c" | "center") {
                        return Ok(0.5);
                    }
                    if let Some(rest) = lower.strip_prefix('l') {
                        let mag: f32 = rest
                            .trim()
                            .strip_suffix('%')
                            .unwrap_or(rest.trim())
                            .trim()
                            .parse()?;
                        ensure!(
                            mag.is_finite() && (0.0..=100.0).contains(&mag),
                            "Pan out of range"
                        );
                        return Ok(self.normalize(-(mag / 100.0)));
                    }
                    if let Some(rest) = lower.strip_prefix('r') {
                        let mag: f32 = rest
                            .trim()
                            .strip_suffix('%')
                            .unwrap_or(rest.trim())
                            .trim()
                            .parse()?;
                        ensure!(
                            mag.is_finite() && (0.0..=100.0).contains(&mag),
                            "Pan out of range"
                        );
                        return Ok(self.normalize(mag / 100.0));
                    }
                }
                let unit_val = if let Some(pct) = lower.strip_suffix('%') {
                    pct.trim().parse::<f32>()? / 100.0
                } else {
                    let parsed = lower.parse::<f32>()?;
                    if trimmed.contains('.') && parsed.abs() <= 1.0 {
                        parsed
                    } else {
                        parsed / 100.0
                    }
                };
                let (lo, hi) = if bipolar { (-1.0, 1.0) } else { (0.0, 1.0) };
                ensure!(
                    unit_val.is_finite() && (lo..=hi).contains(&unit_val),
                    "Percent value out of range"
                );
                Ok(self.normalize(unit_val))
            }
            Self::Choice(labels) => {
                ensure!(!labels.is_empty(), "Empty choice table");
                let key = normalize_token(trimmed);
                if let Some(idx) = labels.iter().position(|lbl| {
                    normalize_token(lbl) == key
                        || lbl
                            .split_once('(')
                            .is_some_and(|(head, _)| normalize_token(head) == key)
                        || lbl.split('/').any(|part| normalize_token(part) == key)
                }) {
                    return Ok(self.normalize(idx as f32));
                }
                if let Ok(idx) = trimmed.parse::<usize>() {
                    if idx < labels.len() {
                        return Ok(self.normalize(idx as f32));
                    }
                }
                bail!("Unknown choice '{trimmed}'; expected one of {labels:?}")
            }
            Self::Bool => match lower.as_str() {
                "on" | "true" | "1" | "yes" => Ok(1.0),
                "off" | "false" | "0" | "no" => Ok(0.0),
                _ => bail!("Boolean parameter expects on/off or true/false, got '{trimmed}'"),
            },
        }
    }
}
