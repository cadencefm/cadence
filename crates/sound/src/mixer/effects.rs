//! Effect mode enums, insert patch structs, `EffectKind`, `EffectDevice`, and `dispatch_effect_kind!`.

use super::validate::validate_name;
use super::{EffectParam, EffectParamDescriptor};
use crate::choice::ChoiceEnum;
use crate::filter_patterns::{FilterGrooveCatalog, FILTER_ENV_PATTERN_COUNT};
use anyhow::{ensure, Context, Result};
use cadence_dsp::biquad::EqPatch;
use cadence_dsp::chorus::ChorusPatch;
use cadence_dsp::delay::DelayMode;
use cadence_dsp::delay::DelayPatch;
use cadence_dsp::dynamics::CompressorPatch;
use cadence_dsp::dynamics::LimiterPatch;
use cadence_dsp::filter::FilterMode;
use cadence_dsp::filter::FilterPatch;
use cadence_dsp::reverb::ReverbPatch;
use cadence_dsp::saturate::DriveMode;
use cadence_dsp::saturate::DrivePatch;

crate::describe_choice! {
    cadence_dsp::delay::DelayMode {
        PingPong => ("ping_pong", "Ping-Pong", ["0", "pingpong", "pp", "ping"]),
        Stereo => ("stereo", "Stereo", ["1", "dual", "st"]),
    }
}

crate::describe_choice! {
    cadence_dsp::saturate::DriveMode {
        Tape => ("tape", "Tape", ["0", "tube", "warm", "soft", "analog"]),
        HardClip => ("hard_clip", "Hard Clip", ["1", "hardclip", "hard", "clip", "dist", "diode", "fuzz"]),
        Fold => ("fold", "Fold", ["2", "wavefold", "wave_fold", "west", "west_coast"]),
    }
}

crate::define_choice_enum! {
    /// Fieldless discriminant tag for all 8 native [`EffectKind`] insert devices.
    pub enum EffectKindTag {
        Delay => ("delay", "Delay"),
        Reverb => ("reverb", "Reverb"),
        Eq => ("eq", "EQ"),
        Chorus => ("chorus", "Chorus"),
        Drive => ("drive", "Drive", ["sat", "saturator"]),
        Filter => ("filter", "Filter"),
        Compressor => ("compressor", "Compressor", ["comp"]),
        Limiter => ("limiter", "Limiter", ["lim"]),
    }
}

impl EffectKindTag {
    /// Short 2–3 character badge for compact UI nodes (e.g. Signal Graph).
    pub fn short_tag(self) -> &'static str {
        match self {
            Self::Delay => "DLY",
            Self::Reverb => "RVB",
            Self::Eq => "EQ",
            Self::Chorus => "CHR",
            Self::Drive => "DRV",
            Self::Filter => "FLT",
            Self::Compressor => "CMP",
            Self::Limiter => "LIM",
        }
    }

    /// Ordered native parameter list for this effect kind.
    pub fn params(self) -> &'static [EffectParam] {
        match self {
            Self::Delay => &EffectParam::DELAY,
            Self::Reverb => &EffectParam::REVERB,
            Self::Eq => &EffectParam::EQ,
            Self::Chorus => &EffectParam::CHORUS,
            Self::Drive => &EffectParam::DRIVE,
            Self::Filter => &EffectParam::FILTER,
            Self::Compressor => &EffectParam::COMPRESSOR,
            Self::Limiter => &EffectParam::LIMITER,
        }
    }

    pub fn default_kind(self) -> EffectKind {
        match self {
            Self::Delay => EffectKind::Delay(DelayPatch::default()),
            Self::Reverb => EffectKind::Reverb(ReverbPatch::default()),
            Self::Eq => EffectKind::Eq(EqPatch::default()),
            Self::Chorus => EffectKind::Chorus(ChorusPatch::default()),
            Self::Drive => EffectKind::Drive(DrivePatch::default()),
            Self::Filter => EffectKind::Filter(FilterEffect::default()),
            Self::Compressor => EffectKind::Compressor(CompressorPatch::default()),
            Self::Limiter => EffectKind::Limiter(LimiterPatch::default()),
        }
    }

    pub fn default_device(self, id: u64) -> EffectDevice {
        EffectDevice {
            id,
            name: self.label().into(),
            bypassed: false,
            kind: self.default_kind(),
        }
    }
}

/// Exhaustively dispatch over all 8 [`crate::mixer::EffectKind`] variants without
/// duplicating 8-arm match boilerplate across `cadence-core` and `cadence-engine`.
///
/// Forms:
/// - Uniform inner-patch dispatch: `dispatch_effect_kind!(kind_expr, patch => body)`
/// - Discriminant projection: `dispatch_effect_kind!(kind_expr, @tag TargetEnum)`
#[macro_export]
macro_rules! dispatch_effect_kind {
    ($kind:expr, @tag $tag:ty) => {
        match $kind {
            $crate::mixer::EffectKind::Delay(_) => <$tag>::Delay,
            $crate::mixer::EffectKind::Reverb(_) => <$tag>::Reverb,
            $crate::mixer::EffectKind::Eq(_) => <$tag>::Eq,
            $crate::mixer::EffectKind::Chorus(_) => <$tag>::Chorus,
            $crate::mixer::EffectKind::Drive(_) => <$tag>::Drive,
            $crate::mixer::EffectKind::Filter(_) => <$tag>::Filter,
            $crate::mixer::EffectKind::Compressor(_) => <$tag>::Compressor,
            $crate::mixer::EffectKind::Limiter(_) => <$tag>::Limiter,
        }
    };
    ($kind:expr, $patch:pat => $body:expr) => {
        match $kind {
            $crate::mixer::EffectKind::Delay($patch) => $body,
            $crate::mixer::EffectKind::Reverb($patch) => $body,
            $crate::mixer::EffectKind::Eq($patch) => $body,
            $crate::mixer::EffectKind::Chorus($patch) => $body,
            $crate::mixer::EffectKind::Drive($patch) => $body,
            $crate::mixer::EffectKind::Filter($patch) => $body,
            $crate::mixer::EffectKind::Compressor($patch) => $body,
            $crate::mixer::EffectKind::Limiter($patch) => $body,
        }
    };
}

fn validate_patch_params(kind: &str, entries: &[(EffectParam, f32)]) -> Result<()> {
    for &(param, value) in entries {
        let (lo, hi) = param.range();
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "{kind} {} must be finite and within {lo}..{hi}",
            param.name()
        );
    }
    Ok(())
}

/// What the parameter tables ask of an effect's settings: whether every value
/// is in range, and each value by the parameter that names it.
pub trait EffectPatch {
    fn validate(&self) -> Result<()>;
    fn native_value(&self, param: EffectParam) -> Option<f32>;
    fn write_native(&mut self, param: EffectParam, value: f32);
}

/// A filter effect as authored: the kernel's settings, and where its rhythmic
/// envelope comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FilterEffect {
    pub patch: FilterPatch,
    /// Groove in the external bank (`0..=127`), used when `env_node_id` is `None`.
    pub env_pattern: u8,
    /// A project node (`Notes`, `Rhythm`, `Euclidean`, normalized `Values`, or a
    /// transform of one) that drives the envelope directly from authored material.
    pub env_node_id: Option<u64>,
}

/// Generate `validate`, `native_value`, and `write_native` for an effect patch struct
/// from a single authoritative parameter-to-field table.
macro_rules! impl_effect_patch {
    ($patch:ident, $label:literal, {
        $( $kind:ident $param:ident => $($field:ident).+ $( : $ty:ty )? ),+ $(,)?
    }) => {
        impl EffectPatch for $patch {
            fn validate(&self) -> Result<()> {
                validate_patch_params(
                    $label,
                    &[ $( (EffectParam::$param, impl_effect_patch!(@read $kind, self.$($field).+)) ),+ ],
                )
            }

            fn native_value(&self, param: EffectParam) -> Option<f32> {
                match param {
                    $( EffectParam::$param => Some(impl_effect_patch!(@read $kind, self.$($field).+)), )+
                    _ => None,
                }
            }

            fn write_native(&mut self, param: EffectParam, value: f32) {
                match param {
                    $( EffectParam::$param => impl_effect_patch!(@write $kind, self.$($field).+, value $(, $ty)?), )+
                    _ => {}
                }
            }
        }
    };
    (@read f32, $field:expr) => { $field };
    (@read choice, $field:expr) => { $field.to_index() as f32 };
    (@read groove_u8, $field:expr) => { f32::from($field) };

    (@write f32, $field:expr, $val:expr) => { $field = $val };
    (@write choice, $field:expr, $val:expr, $ty:ty) => {
        $field = <$ty>::from_index($val.round().max(0.0) as usize)
    };
    (@write groove_u8, $field:expr, $val:expr) => {
        $field = $val
            .round()
            .clamp(0.0, (FILTER_ENV_PATTERN_COUNT - 1) as f32) as u8
    };
}

impl_effect_patch!(DelayPatch, "Delay", {
    choice DelayMode => mode: DelayMode,
    f32    Time      => steps,
    f32    Feedback  => feedback,
    f32    Mix       => mix,
});

impl_effect_patch!(EqPatch, "EQ", {
    f32 Hpf     => hpf_hz,
    f32 Low     => low_db,
    f32 Mid     => mid_db,
    f32 MidFreq => mid_hz,
    f32 MidQ    => mid_q,
    f32 High    => high_db,
});

impl_effect_patch!(ChorusPatch, "Chorus", {
    f32 Rate  => rate_hz,
    f32 Depth => depth,
    f32 Width => width,
    f32 Mix   => mix,
});

impl_effect_patch!(DrivePatch, "Drive", {
    choice DriveMode => mode: DriveMode,
    f32    Drive     => drive,
    f32    Asymmetry => asymmetry,
    f32    Tone      => tone_hz,
    f32    Output    => output_db,
    f32    Mix       => mix,
});

impl_effect_patch!(ReverbPatch, "Reverb", {
    f32 Size     => size,
    f32 Decay    => decay_seconds,
    f32 Damping  => damping_hz,
    f32 Predelay => predelay_ms,
    f32 Mix      => mix,
    f32 Width    => width,
});

impl_effect_patch!(FilterEffect, "Filter", {
    choice    FilterMode => patch.mode: FilterMode,
    f32       Cutoff     => patch.cutoff_hz,
    f32       Resonance  => patch.resonance,
    f32       Drive      => patch.drive,
    groove_u8 EnvPattern => env_pattern,
    f32       EnvAmount  => patch.env_amount,
    f32       EnvDecay   => patch.env_decay_ms,
    f32       Mix        => patch.mix,
});

impl_effect_patch!(CompressorPatch, "Compressor", {
    f32 Threshold => threshold_db,
    f32 Ratio     => ratio,
    f32 Attack    => attack_ms,
    f32 Release   => release_ms,
    f32 Makeup    => makeup_db,
    f32 Mix       => mix,
});

impl_effect_patch!(LimiterPatch, "Limiter", {
    f32 Ceiling    => ceiling_db,
    f32 InputDrive => input_drive_db,
    f32 Release    => release_ms,
    f32 Mix        => mix,
});

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectKind {
    Delay(DelayPatch),
    Reverb(ReverbPatch),
    Eq(EqPatch),
    Chorus(ChorusPatch),
    Drive(DrivePatch),
    Filter(FilterEffect),
    Compressor(CompressorPatch),
    Limiter(LimiterPatch),
}

impl EffectKind {
    /// Fieldless discriminant tag for this effect kind.
    #[inline]
    pub fn tag(&self) -> EffectKindTag {
        crate::dispatch_effect_kind!(self, @tag EffectKindTag)
    }

    /// Human-readable display label for this effect kind.
    pub fn label(&self) -> &'static str {
        self.tag().label()
    }

    /// Short 2–3 character badge for compact UI nodes (e.g. Signal Graph).
    pub fn short_tag(&self) -> &'static str {
        self.tag().short_tag()
    }

    /// Ordered native parameter list for this effect kind.
    pub fn params(&self) -> &'static [EffectParam] {
        self.tag().params()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectDevice {
    pub id: u64,
    pub name: String,
    pub bypassed: bool,
    pub kind: EffectKind,
}

impl EffectDevice {
    pub fn delay(id: u64) -> Self {
        EffectKindTag::Delay.default_device(id)
    }
    pub fn reverb(id: u64) -> Self {
        EffectKindTag::Reverb.default_device(id)
    }
    pub fn eq(id: u64) -> Self {
        EffectKindTag::Eq.default_device(id)
    }
    pub fn chorus(id: u64) -> Self {
        EffectKindTag::Chorus.default_device(id)
    }
    pub fn drive(id: u64) -> Self {
        EffectKindTag::Drive.default_device(id)
    }
    pub fn filter(id: u64) -> Self {
        EffectKindTag::Filter.default_device(id)
    }
    pub fn compressor(id: u64) -> Self {
        EffectKindTag::Compressor.default_device(id)
    }
    pub fn limiter(id: u64) -> Self {
        EffectKindTag::Limiter.default_device(id)
    }

    /// Construct a default `EffectDevice` from a canonical or alias kind name.
    pub fn from_kind_name(id: u64, kind: &str) -> Option<Self> {
        EffectKindTag::parse(kind).map(|tag| tag.default_device(id))
    }

    /// Whether `kind` is a recognized effect kind alias for `AddEffect`.
    pub fn is_kind_name(kind: &str) -> bool {
        EffectKindTag::parse(kind).is_some()
    }

    /// Usage hint listing all effect kind names.
    pub fn kind_names_hint() -> &'static str {
        "delay, reverb, eq, chorus, drive, filter, comp, limiter"
    }

    /// Whether inserting this device directly on a non-return channel defaults to a subtle 30% wet mix.
    pub fn prefers_subtle_insert_mix(&self) -> bool {
        matches!(self.kind, EffectKind::Delay(_) | EffectKind::Reverb(_))
    }

    /// Processing latency in sample frames at `sample_rate` Hz (e.g. Limiter lookahead).
    pub fn latency_frames(&self, sample_rate: u32) -> u32 {
        match self.kind {
            EffectKind::Limiter(_) => {
                cadence_dsp::dynamics::limiter_lookahead_frames(f64::from(sample_rate)) as u32
            }
            _ => 0,
        }
    }

    pub fn params(&self) -> &'static [EffectParam] {
        self.kind.params()
    }

    pub fn parse_param(&self, input: &str) -> Option<EffectParam> {
        EffectParam::parse_for_kind(&self.kind, input)
    }

    pub fn supports_param(&self, param: EffectParam) -> bool {
        self.params().contains(&param)
    }

    pub fn read_normalized(&self, param: EffectParam) -> Option<f32> {
        self.native_value(param).map(|v| param.normalize(v))
    }

    pub fn native_value(&self, param: EffectParam) -> Option<f32> {
        crate::dispatch_effect_kind!(self.kind, p => p.native_value(param))
    }

    pub fn write_native(&mut self, param: EffectParam, value: f32) -> Result<()> {
        ensure!(
            self.supports_param(param),
            "Parameter {} is unsupported by {}",
            param.name(),
            self.name
        );
        param.validate_native(value)?;
        param.write_kind_native(&mut self.kind, value);
        Ok(())
    }

    pub fn write_normalized(&mut self, param: EffectParam, n: f32) -> Result<()> {
        ensure!(
            n.is_finite() && (0.0..=1.0).contains(&n),
            "Effect value must be normalized 0..1"
        );
        self.write_native(param, param.denormalize(n))
    }

    pub fn nudge(
        &mut self,
        param: EffectParam,
        direction: i8,
        coarse: bool,
        grooves: &FilterGrooveCatalog,
    ) -> Result<()> {
        let next = self.nudge_native(param, direction, coarse, grooves)?;
        self.write_native(param, next)
    }

    pub fn nudge_native(
        &self,
        param: EffectParam,
        direction: i8,
        coarse: bool,
        grooves: &FilterGrooveCatalog,
    ) -> Result<f32> {
        let current = self
            .native_value(param)
            .context("Parameter is unsupported")?;
        Ok(param.nudge_native(current, direction, coarse, grooves))
    }

    pub fn parameter_descriptors(
        &self,
        grooves: &FilterGrooveCatalog,
    ) -> Vec<EffectParamDescriptor> {
        self.params()
            .iter()
            .filter_map(|&param| {
                let native_value = self.native_value(param)?;
                let normalized = param.normalize(native_value);
                Some(EffectParamDescriptor {
                    param,
                    native_value,
                    normalized,
                    formatted: param.format_normalized(normalized, grooves),
                })
            })
            .collect()
    }

    pub fn validate(&self) -> Result<()> {
        validate_name(&self.name, "Device")?;
        crate::dispatch_effect_kind!(self.kind, p => p.validate())
    }
}
