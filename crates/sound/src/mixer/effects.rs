//! The effects a mixer channel can hold, and the settings of each.

use super::validate::validate_name;
use super::EffectParam;
use crate::filter_patterns::FilterGrooveCatalog;
use crate::param::{ParamError, Unfit};
use anyhow::{ensure, Context, Result};
use cadence_dsp::biquad::EqPatch;
use cadence_dsp::chorus::ChorusPatch;
use cadence_dsp::delay::{DelayMode, DelayPatch};
use cadence_dsp::dynamics::{CompressorPatch, LimiterPatch};
use cadence_dsp::filter::{FilterMode, FilterPatch};
use cadence_dsp::reverb::ReverbPatch;
use cadence_dsp::saturate::{DriveMode, DrivePatch};
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::spec::Spec;

cadence_notation::define_choice_enum! {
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

    /// What one of this kind's parameters may be: where a new effect of this
    /// kind has it, and a filter's pattern named from `grooves`. Nothing when
    /// this kind has no such parameter.
    pub fn spec(self, param: EffectParam, grooves: &FilterGrooveCatalog) -> Option<Spec<'_>> {
        let rest = self.default_kind().param(param)?;
        let spec = match param {
            EffectParam::EnvPattern => grooves.pattern_spec(),
            _ => param.spec(),
        };
        Some(spec.resting_at(rest))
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
/// repeating an 8-arm match at each use.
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

/// The settings of one kind of effect, by the parameter that names each.
trait EffectPatch {
    /// The value of a parameter, or nothing when this kind has no such parameter.
    fn param(&self, param: EffectParam) -> Option<f32>;
    /// Stores a value that the parameter's specification has accepted.
    fn store(&mut self, param: EffectParam, value: f32);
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

/// Lists which field of an effect's settings each of its parameters names.
macro_rules! impl_effect_patch {
    ($patch:ident, {
        $( $kind:ident $param:ident => $($field:ident).+ $( : $ty:ty )? ),+ $(,)?
    }) => {
        impl EffectPatch for $patch {
            fn param(&self, param: EffectParam) -> Option<f32> {
                match param {
                    $( EffectParam::$param => Some(impl_effect_patch!(@read $kind, self.$($field).+)), )+
                    _ => None,
                }
            }

            fn store(&mut self, param: EffectParam, value: f32) {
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
        $field = crate::filter_patterns::slot($val)
    };
}

impl_effect_patch!(DelayPatch, {
    choice DelayMode => mode: DelayMode,
    f32    Time      => steps,
    f32    Feedback  => feedback,
    f32    Mix       => mix,
});

impl_effect_patch!(EqPatch, {
    f32 Hpf     => hpf_hz,
    f32 Low     => low_db,
    f32 Mid     => mid_db,
    f32 MidFreq => mid_hz,
    f32 MidQ    => mid_q,
    f32 High    => high_db,
});

impl_effect_patch!(ChorusPatch, {
    f32 Rate  => rate_hz,
    f32 Depth => depth,
    f32 Width => width,
    f32 Mix   => mix,
});

impl_effect_patch!(DrivePatch, {
    choice DriveMode => mode: DriveMode,
    f32    Drive     => drive,
    f32    Asymmetry => asymmetry,
    f32    Tone      => tone_hz,
    f32    Output    => output_db,
    f32    Mix       => mix,
});

impl_effect_patch!(ReverbPatch, {
    f32 Size     => size,
    f32 Decay    => decay_seconds,
    f32 Damping  => damping_hz,
    f32 Predelay => predelay_ms,
    f32 Mix      => mix,
    f32 Width    => width,
});

impl_effect_patch!(FilterEffect, {
    choice    FilterMode => patch.mode: FilterMode,
    f32       Cutoff     => patch.cutoff_hz,
    f32       Resonance  => patch.resonance,
    f32       Drive      => patch.drive,
    groove_u8 EnvPattern => env_pattern,
    f32       EnvAmount  => patch.env_amount,
    f32       EnvDecay   => patch.env_decay_ms,
    f32       Mix        => patch.mix,
});

impl_effect_patch!(CompressorPatch, {
    f32 Threshold => threshold_db,
    f32 Ratio     => ratio,
    f32 Attack    => attack_ms,
    f32 Release   => release_ms,
    f32 Makeup    => makeup_db,
    f32 Mix       => mix,
});

impl_effect_patch!(LimiterPatch, {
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

    /// The value of a parameter, or nothing when this kind has no such parameter.
    pub fn param(&self, param: EffectParam) -> Option<f32> {
        crate::dispatch_effect_kind!(self, p => p.param(param))
    }

    /// Sets a parameter to a value its specification accepts.
    pub fn set_param(&mut self, param: EffectParam, value: f32) -> Result<(), ParamError> {
        if self.param(param).is_none() {
            return Err(ParamError::Absent);
        }
        param.spec().check(value)?;
        crate::dispatch_effect_kind!(self, p => p.store(param, value));
        Ok(())
    }

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`. A
    /// parameter this kind does not have is left alone. Nothing is allocated.
    pub fn set_position(&mut self, param: EffectParam, position: f32) {
        let value = param.spec().denormalize(position);
        crate::dispatch_effect_kind!(self, p => p.store(param, value));
    }

    /// Whether every parameter holds a value its specification accepts.
    pub fn check(&self) -> Result<(), Unfit<EffectParam>> {
        for &param in self.params() {
            if let Some(value) = self.param(param) {
                param
                    .spec()
                    .check(value)
                    .map_err(|refusal| Unfit { param, refusal })?;
            }
        }
        Ok(())
    }
}

/// One effect in a strip's chain. Its name is a valid mixer name and every parameter
/// of its kind holds a value its specification accepts.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectDevice {
    pub(super) id: u64,
    pub(super) name: String,
    pub(super) bypassed: bool,
    pub(super) kind: EffectKind,
}

impl EffectDevice {
    pub fn new(id: u64, name: impl Into<String>, bypassed: bool, kind: EffectKind) -> Result<Self> {
        let device = Self {
            id,
            name: name.into(),
            bypassed,
            kind,
        };
        device.validate()?;
        Ok(device)
    }

    #[inline]
    pub const fn id(&self) -> u64 {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[inline]
    pub const fn bypassed(&self) -> bool {
        self.bypassed
    }

    #[inline]
    pub const fn kind(&self) -> &EffectKind {
        &self.kind
    }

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

    /// Whether this device starts at a subtle 30% wet mix when it is put on a strip that
    /// carries dry sound, as opposed to one fed only by sends.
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

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "Effect device ID must be nonzero");
        validate_name(&self.name, "Device")?;
        self.kind
            .check()
            .with_context(|| format!("{} {}", self.kind.label(), self.name))
    }
}
