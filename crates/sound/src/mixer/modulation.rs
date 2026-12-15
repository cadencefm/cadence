//! What moves a strip's parameters by itself: its modulators, and the links from them.

use super::{EffectParam, MixerName, StripParam};
use crate::instrument::modules::Settings;
use crate::instrument::{EnvModule, LfoModule, ModuleKindTag, ModuleParam};
use crate::param::{ParamError, Unfit};
use cadence_id::{EffectId, LaneId, LinkId, ModulatorId, RackId};
use cadence_notation::spec::{Refusal, Spec, Step};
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
    /// Which kind of modulator this is.
    #[inline]
    pub const fn tag(&self) -> ModKindTag {
        match self {
            Self::Lfo(_) => ModKindTag::Lfo,
            Self::Env(_) => ModKindTag::Env,
        }
    }

    /// The kind of module whose parameters this kind of modulator has.
    const fn module(&self) -> ModuleKindTag {
        match self {
            Self::Lfo(_) => ModuleKindTag::Lfo,
            Self::Env(_) => ModuleKindTag::Env,
        }
    }

    #[inline]
    pub fn params(&self) -> &'static [ModuleParam] {
        self.module().params()
    }

    /// What one of this kind's parameters may be, resting where a new
    /// modulator of this kind has it. Nothing when this kind has no such
    /// parameter.
    pub fn spec(&self, param: ModuleParam) -> Option<Spec<'static>> {
        self.module().spec(param)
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
        let kind = self.module();
        self.settings_mut().set_position(kind, param, position);
    }

    /// These settings with every parameter at the value its specification holds for
    /// it, or the first parameter whose specification holds none.
    pub fn check(mut self) -> Result<Self, Unfit<ModuleParam>> {
        let params = self.params();
        self.settings_mut().hold(params)?;
        Ok(self)
    }
}

/// One modulator on a strip. Every parameter of its kind holds a value its
/// specification accepts, and it stays the modulator and the kind it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Modulator {
    id: ModulatorId,
    name: MixerName,
    kind: ModKind,
    bypassed: bool,
    trigger_lane: Option<LaneId>,
}

impl Modulator {
    pub fn new(
        id: ModulatorId,
        name: MixerName,
        kind: ModKind,
        bypassed: bool,
        trigger_lane: Option<LaneId>,
    ) -> Result<Self, Unfit<ModuleParam>> {
        let kind = kind.check()?;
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
    pub fn name(&self) -> &MixerName {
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

    pub fn rename(&mut self, name: MixerName) {
        self.name = name;
    }

    pub fn set_bypassed(&mut self, bypassed: bool) {
        self.bypassed = bypassed;
    }

    /// Names the lane whose notes start this modulator over, or none, for any note
    /// arriving at its strip.
    pub fn set_trigger_lane(&mut self, lane: Option<LaneId>) {
        self.trigger_lane = lane;
    }

    /// Sets a parameter to a value its specification accepts.
    pub fn set_param(&mut self, param: ModuleParam, value: f32) -> Result<(), ParamError> {
        self.kind.set_param(param, value)
    }

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`. A parameter
    /// this kind does not have is left alone. Nothing is allocated.
    pub fn set_position(&mut self, param: ModuleParam, position: f32) {
        self.kind.set_position(param, position);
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
        Spec::linear(-1.0, 1.0, &unit::Percent::BIPOLAR, Step::HUNDREDTHS).resting_at(0.0);

    pub fn new(
        id: LinkId,
        from_mod: ModulatorId,
        target: ModTarget,
        amount: f32,
    ) -> Result<Self, Refusal> {
        let amount = Self::DEPTH.check(amount)?;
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

    pub(super) fn set_amount(&mut self, amount: f32) -> Result<(), Refusal> {
        self.amount = Self::DEPTH.check(amount)?;
        Ok(())
    }

    /// Moves the depth to a place along its dial, from `0.0` to `1.0`.
    /// Nothing is allocated.
    pub(super) fn set_position(&mut self, position: f32) {
        self.amount = Self::DEPTH.denormalize(position);
    }
}
