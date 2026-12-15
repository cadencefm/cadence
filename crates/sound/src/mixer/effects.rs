//! The effects a mixer channel can hold, and the settings of each.

use super::{EffectParam, MixerName, Refused};
use crate::filter_grooves::{GrooveBank, GrooveSlot};
use crate::param::{held_as_written, listed_once, ParamError, Unfit};
use cadence_dsp::biquad::EqPatch;
use cadence_dsp::chorus::ChorusPatch;
use cadence_dsp::delay::{DelayMode, DelayPatch};
use cadence_dsp::dynamics::{CompressorPatch, LimiterPatch};
use cadence_dsp::filter::{FilterMode, FilterPatch};
use cadence_dsp::reverb::ReverbPatch;
use cadence_dsp::saturate::{DriveMode, DrivePatch};
use cadence_id::{EffectId, NodeId};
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
    /// What one of this kind's parameters may be: where a new effect of this
    /// kind has it, and a filter's pattern named from `grooves`. Nothing when
    /// this kind has no such parameter.
    pub fn spec(self, param: EffectParam, grooves: &GrooveBank) -> Option<Spec<'_>> {
        let dial = *self.dial(param)?;
        Some(match param {
            EffectParam::EnvPattern => {
                grooves.pattern_spec().try_resting_at(dial.default()).ok()?
            }
            _ => dial,
        })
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterEffect {
    pub patch: FilterPatch,
    /// The slot of the groove bank the envelope follows, unless a node drives it.
    pub env_pattern: GrooveSlot,
    /// A project node (`Notes`, `Rhythm`, `Euclidean`, normalized `Values`, or a
    /// transform of one) that drives the envelope directly from authored material.
    pub env_node_id: Option<NodeId>,
}

impl FilterEffect {
    /// The settings a new one starts with: the kernel's own, following the first slot.
    const DEFAULT: Self = Self {
        patch: FilterPatch::DEFAULT,
        env_pattern: GrooveSlot::FIRST,
        env_node_id: None,
    };
}

impl Default for FilterEffect {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The one statement of which parameters each kind of effect has: its parameters in the
/// order its faceplate shows them, and the field of its settings that holds each, read
/// and stored as its sort says, with the settings it holds within its own and any field
/// that is no parameter named apart. From it come each kind's list of parameters, its
/// settings as a new effect has them, the reading and the storing of each parameter,
/// and each one's dial resting where a new effect of the kind has it, made when the
/// program is built. A table that lists a parameter twice, names no entry for a field,
/// or starts a new effect at a setting its parameter does not hold as it is, does not
/// build, and says which kind and which parameter.
macro_rules! effect_tables {
    ($(
        $kind:ident($patch:ident $( within $nested:ident : $nested_ty:ident )?) {
            $( $sort:ident $param:ident => $($field:ident).+ $( : $ty:ty )? ),+ $(,)?
        } $( apart { $( $apart:ident ),+ $(,)? } )?
    ),+ $(,)?) => {
        impl EffectKindTag {
            /// This kind's parameters, in the order its faceplate shows them.
            pub fn params(self) -> &'static [EffectParam] {
                match self {
                    $( Self::$kind => &[$( EffectParam::$param ),+], )+
                }
            }

            /// The settings a new effect of this kind starts with.
            pub fn default_kind(self) -> EffectKind {
                match self {
                    $( Self::$kind => EffectKind::$kind($patch::DEFAULT), )+
                }
            }

            /// [`Self::spec`] with a filter's pattern a bare slot number, which is all
            /// that placing a value along the dial needs. It is lent from the kind's
            /// table, made when the program was built: nothing is made or allocated to
            /// answer it.
            const fn dial(self, param: EffectParam) -> Option<&'static Spec<'static>> {
                match self {
                    $(
                        Self::$kind => match param {
                            $(
                                EffectParam::$param => Some(const {
                                    let rest =
                                        effect_tables!(@read $sort, $patch::DEFAULT.$($field).+);
                                    &EffectParam::$param.spec().resting_at(rest)
                                }),
                            )+
                            _ => None,
                        },
                    )+
                }
            }
        }

        $(
            const _: () = {
                effect_tables!(
                    @fields $kind $patch [$( $nested : $nested_ty )?] [] [] [$( $( $apart )+ )?]
                    $( $param $($field).+ ; )+
                );
                let listed = [$( EffectParam::$param as usize ),+];
                $(
                    assert!(
                        listed_once(&listed, EffectParam::$param as usize),
                        concat!(
                            "the effect table lists ", stringify!($param), " of ",
                            stringify!($kind), " more than once",
                        ),
                    );
                    assert!(
                        held_as_written(
                            EffectParam::$param.spec(),
                            effect_tables!(@read $sort, $patch::DEFAULT.$($field).+),
                        ),
                        concat!(
                            "the effect table: a new ", stringify!($kind), " starts its ",
                            stringify!($param), " at a value its specification does not hold as it is",
                        ),
                    );
                )+
            };

            impl EffectPatch for $patch {
                fn param(&self, param: EffectParam) -> Option<f32> {
                    match param {
                        $( EffectParam::$param => Some(effect_tables!(@read $sort, self.$($field).+)), )+
                        _ => None,
                    }
                }

                fn store(&mut self, param: EffectParam, value: f32) {
                    match param {
                        $( EffectParam::$param => effect_tables!(@write $sort $param, self.$($field).+, value $(, $ty)?), )+
                        _ => {}
                    }
                }
            }
        )+
    };
    // Every field of the settings, and of those they hold within them, is a parameter's
    // or is named apart, each once: the fields the entries name are gathered, a field of
    // the settings itself or one of those within, and settings are made of them all.
    (@fields $kind:ident $patch:ident [$($nest:tt)*] [$($top:ident)*] [$($inner:ident)*] [$($apart:ident)*]
        $param:ident $field:ident ; $($rest:tt)*) => {
        effect_tables!(@fields $kind $patch [$($nest)*] [$($top)* $field] [$($inner)*] [$($apart)*] $($rest)*);
    };
    (@fields $kind:ident $patch:ident [] [$($top:ident)*] [$($inner:ident)*] [$($apart:ident)*]
        $param:ident $within:ident . $field:ident ; $($rest:tt)*) => {
        compile_error!(concat!(
            "the effect table: ", stringify!($param), " of ", stringify!($kind), " is stored in ",
            stringify!($within.$field), ", within the settings, so the kind names the settings it",
            " holds within, as `", stringify!($kind), "(", stringify!($patch), " within ",
            stringify!($within), ": Type)`",
        ));
    };
    (@fields $kind:ident $patch:ident [$($nest:tt)*] [$($top:ident)*] [$($inner:ident)*] [$($apart:ident)*]
        $param:ident $within:ident . $field:ident ; $($rest:tt)*) => {
        effect_tables!(@fields $kind $patch [$($nest)*] [$($top)*] [$($inner)* $field] [$($apart)*] $($rest)*);
    };
    (@fields $kind:ident $patch:ident [] [$($top:ident)*] [] [$($apart:ident)*]) => {
        let _ = $patch {
            $( $top: $patch::DEFAULT.$top, )*
            $( $apart: $patch::DEFAULT.$apart, )*
        };
    };
    (@fields $kind:ident $patch:ident [$nested:ident : $nested_ty:ident] [$($top:ident)*] [$($inner:ident)*] [$($apart:ident)*]) => {
        let _ = $patch {
            $( $top: $patch::DEFAULT.$top, )*
            $( $apart: $patch::DEFAULT.$apart, )*
            $nested: $nested_ty { $( $inner: $patch::DEFAULT.$nested.$inner, )* },
        };
    };

    (@read f32, $field:expr) => { $field };
    (@read bool, $field:expr) => { if $field { 1.0 } else { 0.0 } };
    (@read choice, $field:expr) => { $field as usize as f32 };
    (@read groove, $field:expr) => { $field.value() };

    (@write f32 $param:ident, $field:expr, $val:expr) => { $field = $val };
    (@write bool $param:ident, $field:expr, $val:expr) => { $field = $val >= 0.5 };
    (@write choice $param:ident, $field:expr, $val:expr, $ty:ty) => {
        $field = <$ty>::from_index($val.round().max(0.0) as usize)
    };
    (@write choice $param:ident, $field:expr, $val:expr) => {
        compile_error!(concat!(
            "the effect table: the choice ", stringify!($param),
            " names the type it is stored as, as `choice ", stringify!($param), " => field: Type`",
        ))
    };
    (@write groove $param:ident, $field:expr, $val:expr) => {
        $field = GrooveSlot::nearest($val)
    };
}

effect_tables! {
    Delay(DelayPatch) {
        choice DelayMode => mode: DelayMode,
        f32    Time      => steps,
        f32    Feedback  => feedback,
        f32    HighCut   => high_cut_hz,
        f32    Mix       => mix,
    },
    Reverb(ReverbPatch) {
        f32 Size     => size,
        f32 Decay    => decay_seconds,
        f32 Damping  => damping_hz,
        f32 Predelay => predelay_ms,
        f32 Mix      => mix,
        f32 Width    => width,
    },
    Eq(EqPatch) {
        f32 Hpf     => hpf_hz,
        f32 Low     => low_db,
        f32 Mid     => mid_db,
        f32 MidFreq => mid_hz,
        f32 MidQ    => mid_q,
        f32 High    => high_db,
    },
    Chorus(ChorusPatch) {
        f32 Rate    => rate_hz,
        f32 Depth   => depth,
        f32 Width   => width,
        f32 HighCut => high_cut_hz,
        f32 Mix     => mix,
    },
    Drive(DrivePatch) {
        choice DriveMode => mode: DriveMode,
        f32    Drive     => drive,
        f32    Asymmetry => asymmetry,
        bool   BlockDc   => block_dc,
        f32    Tone      => tone_hz,
        f32    Output    => output_db,
        f32    Mix       => mix,
    },
    Filter(FilterEffect within patch: FilterPatch) {
        choice FilterMode => patch.mode: FilterMode,
        f32    Cutoff     => patch.cutoff_hz,
        f32    Resonance  => patch.resonance,
        f32    Drive      => patch.drive,
        f32    Mix        => patch.mix,
        groove EnvPattern => env_pattern,
        f32    EnvAmount  => patch.env_amount,
        f32    EnvDecay   => patch.env_decay_ms,
    } apart { env_node_id },
    Compressor(CompressorPatch) {
        f32 Threshold => threshold_db,
        f32 Ratio     => ratio,
        f32 Attack    => attack_ms,
        f32 Release   => release_ms,
        f32 Makeup    => makeup_db,
        f32 Mix       => mix,
    },
    Limiter(LimiterPatch) {
        f32 Ceiling    => ceiling_db,
        f32 InputDrive => input_drive_db,
        f32 Release    => release_ms,
        f32 Mix        => mix,
    },
}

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

    /// Ordered native parameter list for this effect kind.
    pub fn params(&self) -> &'static [EffectParam] {
        self.tag().params()
    }

    /// The value of a parameter, or nothing when this kind has no such parameter.
    pub fn param(&self, param: EffectParam) -> Option<f32> {
        crate::dispatch_effect_kind!(self, p => p.param(param))
    }

    /// Sets a parameter to the value its specification holds for `value`.
    pub fn set_param(&mut self, param: EffectParam, value: f32) -> Result<(), ParamError> {
        if self.param(param).is_none() {
            return Err(ParamError::Absent);
        }
        let held = param.spec().check(value)?;
        crate::dispatch_effect_kind!(self, p => p.store(param, held));
        Ok(())
    }

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`; a place that
    /// is not a number puts it where a new effect of this kind has it. A parameter
    /// this kind does not have is left alone. Nothing is allocated.
    pub fn set_position(&mut self, param: EffectParam, position: f32) {
        if let Some(dial) = self.tag().dial(param) {
            let value = dial.denormalize(position);
            crate::dispatch_effect_kind!(self, p => p.store(param, value));
        }
    }

    /// These settings with every parameter at the value its specification holds for
    /// it, or the first parameter whose specification holds none.
    pub fn check(mut self) -> Result<Self, Unfit<EffectParam>> {
        for &param in self.params() {
            if let Some(value) = self.param(param) {
                let held = param.spec().check(value);
                let held = held.map_err(|refusal| Unfit { param, refusal })?;
                crate::dispatch_effect_kind!(&mut self, p => p.store(param, held));
            }
        }
        Ok(self)
    }
}

/// One effect in a strip's chain. Every parameter of its kind holds a value its
/// specification accepts, and it stays the effect and the kind it was made: nothing
/// changes its identity, and its settings are replaced only by settings of its kind.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectDevice {
    id: EffectId,
    name: MixerName,
    bypassed: bool,
    kind: EffectKind,
}

impl EffectDevice {
    pub fn new(
        id: EffectId,
        name: MixerName,
        bypassed: bool,
        kind: EffectKind,
    ) -> Result<Self, Unfit<EffectParam>> {
        let kind = kind.check()?;
        Ok(Self {
            id,
            name,
            bypassed,
            kind,
        })
    }

    /// A new effect of `kind`, set as that kind starts out.
    pub fn of(id: EffectId, name: MixerName, kind: EffectKindTag) -> Self {
        Self {
            id,
            name,
            bypassed: false,
            kind: kind.default_kind(),
        }
    }

    #[inline]
    pub const fn id(&self) -> EffectId {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &MixerName {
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

    pub fn rename(&mut self, name: MixerName) {
        self.name = name;
    }

    pub fn set_bypassed(&mut self, bypassed: bool) {
        self.bypassed = bypassed;
    }

    /// The value of a parameter, or nothing when this kind of effect has no such
    /// parameter.
    pub fn param(&self, param: EffectParam) -> Option<f32> {
        self.kind.param(param)
    }

    /// Sets a parameter to a value its specification accepts.
    pub fn set_param(&mut self, param: EffectParam, value: f32) -> Result<(), ParamError> {
        self.kind.set_param(param, value)
    }

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`. A parameter
    /// this kind does not have is left alone. Nothing is allocated.
    pub fn set_position(&mut self, param: EffectParam, position: f32) {
        self.kind.set_position(param, position);
    }

    /// Replaces every setting at once with settings of the kind the effect is, and
    /// gives back what was there.
    pub fn replace_settings(&mut self, settings: EffectKind) -> Result<EffectKind, Refused> {
        let (device, is, offered) = (self.id, self.kind.tag(), settings.tag());
        if is != offered {
            return Err(Refused::OtherKind {
                device,
                is,
                offered,
            });
        }
        let held = settings.check();
        let held = held.map_err(|unfit| Refused::Settings(device, unfit))?;
        Ok(std::mem::replace(&mut self.kind, held))
    }

    /// The node of the song whose material drives this effect, when one does: the node
    /// a filter's envelope follows.
    pub fn follows(&self) -> Option<NodeId> {
        match &self.kind {
            EffectKind::Filter(filter) => filter.env_node_id,
            EffectKind::Delay(_)
            | EffectKind::Reverb(_)
            | EffectKind::Eq(_)
            | EffectKind::Chorus(_)
            | EffectKind::Drive(_)
            | EffectKind::Compressor(_)
            | EffectKind::Limiter(_) => None,
        }
    }

    /// Has it follow `to` if it followed `from`.
    pub(super) fn follow_instead(&mut self, from: NodeId, to: NodeId) {
        if let EffectKind::Filter(filter) = &mut self.kind {
            if filter.env_node_id == Some(from) {
                filter.env_node_id = Some(to);
            }
        }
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
}
