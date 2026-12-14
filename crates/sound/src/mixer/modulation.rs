//! What moves a strip's parameters by itself: its modulators, and the links from them.

use super::{EffectParam, MixerName, StripParam};
use crate::param::{ParamError, Unfit};
use crate::rack::modules::Settings;
use crate::rack::{EnvModule, LfoModule, ModuleKind, ModuleKindTag, ModuleParam};
use crate::steps::HUNDREDTHS;
use anyhow::{Context, Result};
use cadence_id::{EffectId, LaneId, LinkId, ModulatorId, RackId};
use cadence_notation::spec::{Refusal, Spec};
use cadence_notation::unit;

cadence_notation::define_choice_enum! {
    /// Which kind of modulator a strip holds.
    pub enum ModKindTag {
        Lfo => ("lfo", "LFO", ["osc", "mod"]),
        Env => ("env", "Envelope", ["envelope", "adsr"]),
    }
}

impl ModKindTag {
    #[inline]
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::Lfo => "LFO",
            Self::Env => "Env",
        }
    }

    #[inline]
    pub fn default_kind(self) -> ModKind {
        match self {
            Self::Lfo => ModKind::Lfo(LfoModule::default()),
            Self::Env => ModKind::Env(EnvModule::default()),
        }
    }
}

/// What a strip's modulator is and how it is set: an LFO or an envelope, running at
/// control rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModKind {
    Lfo(LfoModule),
    Env(EnvModule),
}

impl ModKind {
    #[inline]
    pub const fn to_module_kind(self) -> ModuleKind {
        match self {
            Self::Lfo(lfo) => ModuleKind::Lfo(lfo),
            Self::Env(env) => ModuleKind::Env(env),
        }
    }

    #[inline]
    pub const fn tag(self) -> ModuleKindTag {
        match self {
            Self::Lfo(_) => ModuleKindTag::Lfo,
            Self::Env(_) => ModuleKindTag::Env,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lfo(_) => "LFO",
            Self::Env(_) => "Env",
        }
    }

    #[inline]
    pub fn params(self) -> &'static [ModuleParam] {
        self.tag().params()
    }

    /// What one of this kind's parameters may be, resting where a new
    /// modulator of this kind has it. Nothing when this kind has no such
    /// parameter.
    pub fn spec(self, param: ModuleParam) -> Option<Spec<'static>> {
        self.tag().spec(param)
    }

    fn settings(&self) -> &dyn Settings {
        match self {
            Self::Lfo(m) => m,
            Self::Env(m) => m,
        }
    }

    fn settings_mut(&mut self) -> &mut dyn Settings {
        match self {
            Self::Lfo(m) => m,
            Self::Env(m) => m,
        }
    }

    /// The value of a parameter, or nothing when this kind of modulator has
    /// no such parameter.
    pub fn param(&self, param: ModuleParam) -> Option<f32> {
        self.settings().param(param)
    }

    /// Sets a parameter to a value its specification accepts.
    pub fn set_param(&mut self, param: ModuleParam, value: f32) -> Result<(), ParamError> {
        self.settings_mut().set_param(param, value)
    }

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`. A
    /// parameter this kind does not have is left alone. Nothing is allocated.
    pub fn set_position(&mut self, param: ModuleParam, position: f32) {
        self.settings_mut().set_position(param, position);
    }

    /// Whether every parameter holds a value its specification accepts.
    pub fn check(&self) -> Result<(), Unfit<ModuleParam>> {
        self.settings().check(self.params())
    }

    #[inline]
    pub const fn kind_tag(&self) -> ModKindTag {
        match self {
            Self::Lfo(_) => ModKindTag::Lfo,
            Self::Env(_) => ModKindTag::Env,
        }
    }
}

/// One modulator on a strip. Its ID is never zero and its name is a valid mixer name.
#[derive(Clone, Debug, PartialEq)]
pub struct Modulator {
    pub(super) id: ModulatorId,
    pub(super) name: MixerName,
    pub(super) kind: ModKind,
    pub(super) bypassed: bool,
    pub(super) trigger_lane: Option<LaneId>,
}

impl Modulator {
    pub fn new(
        id: ModulatorId,
        name: MixerName,
        kind: ModKind,
        bypassed: bool,
        trigger_lane: Option<LaneId>,
    ) -> Result<Self> {
        kind.check()
            .with_context(|| format!("Modulator '{name}'"))?;
        Ok(Self {
            id,
            name,
            kind,
            bypassed,
            trigger_lane,
        })
    }

    /// A new modulator of `kind`, set as that kind starts out.
    pub fn of(id: ModulatorId, name: MixerName, kind: ModKindTag) -> Self {
        Self {
            id,
            name,
            kind: kind.default_kind(),
            bypassed: false,
            trigger_lane: None,
        }
    }

    #[inline]
    pub const fn id(&self) -> ModulatorId {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[inline]
    pub const fn kind(&self) -> &ModKind {
        &self.kind
    }

    #[inline]
    pub const fn bypassed(&self) -> bool {
        self.bypassed
    }

    /// The lane whose notes start this modulator over. With none, any note arriving at
    /// its strip does.
    #[inline]
    pub const fn trigger_lane(&self) -> Option<LaneId> {
        self.trigger_lane
    }
}

/// What a [`ModLink`] moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModTarget {
    /// The strip's own fader or pan.
    Strip { param: StripParam },
    /// The level of a send the strip's rack holds.
    Send { target: RackId },
    /// A parameter of an effect in the strip's chain.
    Effect {
        device: EffectId,
        param: EffectParam,
    },
}

impl ModTarget {
    pub fn label(self) -> String {
        match self {
            Self::Strip { param } => format!("Out · {}", param.label()),
            Self::Send { target } => format!("Send → rack:{target}"),
            Self::Effect { device, param } => format!("FX #{device} · {}", param.label()),
        }
    }
}

/// One modulator of a strip moving one parameter of the same strip, or of the rack it
/// ends.
///
/// Its depth is always one [`ModLink::DEPTH`] accepts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModLink {
    id: LinkId,
    from_mod: ModulatorId,
    target: ModTarget,
    /// Bipolar normalized modulation depth (`-1.0..=1.0`).
    amount: f32,
}

impl ModLink {
    /// What a link's depth may be, to either side of none.
    pub const DEPTH: Spec<'static> =
        Spec::linear(-1.0, 1.0, &unit::Percent::BIPOLAR, HUNDREDTHS).resting_at(0.0);

    pub fn new(id: LinkId, from_mod: ModulatorId, target: ModTarget, amount: f32) -> Result<Self> {
        Self::DEPTH
            .check(amount)
            .with_context(|| format!("Modulation link {id} depth"))?;
        Ok(Self {
            id,
            from_mod,
            target,
            amount,
        })
    }

    #[inline]
    pub const fn id(&self) -> LinkId {
        self.id
    }

    #[inline]
    pub const fn from_mod(&self) -> ModulatorId {
        self.from_mod
    }

    #[inline]
    pub const fn target(&self) -> ModTarget {
        self.target
    }

    #[inline]
    pub const fn amount(&self) -> f32 {
        self.amount
    }

    pub fn set_amount(&mut self, amount: f32) -> Result<(), Refusal> {
        Self::DEPTH.check(amount)?;
        self.amount = amount;
        Ok(())
    }

    /// Moves the depth to a place along its dial, from `0.0` to `1.0`.
    /// Nothing is allocated.
    pub fn set_position(&mut self, position: f32) {
        self.amount = Self::DEPTH.denormalize(position);
    }
}
