//! Unified Sound Rack domain model: Voice, Bus, Return, and Master Racks, terminal `Out` strips,
//! parallel sends, sidechain ducks, and compiled mixer automation targets.

use super::validate::validate_name;
use super::{EffectDevice, EffectParam, MAX_SENDS};
use crate::control::{Control, Undrivable};
use crate::param::{ParamError, Unfit};
use crate::rack::modules::Settings;
use crate::rack::{EnvModule, LfoModule, ModuleKind, ModuleKindTag, ModuleParam, RackPatch};
use crate::steps::HUNDREDTHS;
use anyhow::{bail, ensure, Context, Result};
use cadence_notation::spec::{Refusal, Spec, Step};
use cadence_notation::unit;
use std::collections::HashSet;
use std::fmt;

/// Stable reference to any Sound Rack in a project: a user Rack (`Voice`, `Bus`, or `Return`)
/// by nonzero ID, or the singular terminal `Master` Rack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RackRef {
    Rack(u64),
    Master,
}

impl fmt::Display for RackRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rack(id) => write!(f, "rack:{id}"),
            Self::Master => write!(f, "master"),
        }
    }
}

impl RackRef {
    /// Whether this reference targets the Master Rack.
    #[inline]
    pub const fn is_master(self) -> bool {
        matches!(self, Self::Master)
    }

    /// Return the nonzero Rack ID if this targets a non-Master Rack.
    #[inline]
    pub const fn id(self) -> Option<u64> {
        match self {
            Self::Rack(id) => Some(id),
            Self::Master => None,
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        let input = input.trim().to_ascii_lowercase();
        if input == "master" {
            return Some(Self::Master);
        }
        let (kind, id) = input.split_once(':')?;
        let id = id.parse().ok()?;
        match kind {
            "rack" => Some(Self::Rack(id)),
            _ => None,
        }
    }
}

cadence_notation::define_choice_enum! {
    /// Signal role of a unified Sound [`Rack`].
    pub enum RackRole {
        Voice => ("voice", "Voice", ["instrument", "inst"]),
        Bus => ("bus", "Bus", ["group"]),
        Return => ("return", "Return", ["aux", "fx"]),
        Master => ("master", "Master"),
    }
}

impl RackRole {
    /// User-creatable Rack roles (excludes the singular `Master` Rack).
    pub const CREATABLE: &'static [Self] = &[Self::Voice, Self::Bus, Self::Return];

    #[inline]
    pub const fn is_voice(self) -> bool {
        matches!(self, Self::Voice)
    }

    #[inline]
    pub const fn is_bus(self) -> bool {
        matches!(self, Self::Bus)
    }

    #[inline]
    pub const fn is_return(self) -> bool {
        matches!(self, Self::Return)
    }

    #[inline]
    pub const fn is_master(self) -> bool {
        matches!(self, Self::Master)
    }

    /// Whether this Rack role may hold outgoing sends to `Return` Racks.
    #[inline]
    pub const fn can_send(self) -> bool {
        matches!(self, Self::Voice | Self::Bus)
    }

    /// Whether this Rack role may route its output to a `Bus` Rack (or `Master`).
    #[inline]
    pub const fn can_route_to_bus(self) -> bool {
        matches!(self, Self::Voice | Self::Bus)
    }

    /// Whether this Rack role can be soloed on the console.
    #[inline]
    pub const fn can_solo(self) -> bool {
        !matches!(self, Self::Master)
    }
}

/// One parallel send tap from a `Voice` or `Bus` Rack to a `Return` Rack.
///
/// Its target is never rack zero and its level is always one [`RackSend::LEVEL`] accepts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackSend {
    target: u64,
    amount: f32,
}

impl RackSend {
    /// What a send's level may be.
    pub const LEVEL: Spec<'static> = Spec::linear(0.0, 1.0, &unit::Percent::PLAIN, HUNDREDTHS);

    pub fn new(target: u64, amount: f32) -> Result<Self> {
        ensure!(target > 0, "Send target rack ID must be nonzero");
        Self::LEVEL.check(amount).context("Send level")?;
        Ok(Self { target, amount })
    }

    #[inline]
    pub const fn target(&self) -> u64 {
        self.target
    }

    #[inline]
    pub const fn amount(&self) -> f32 {
        self.amount
    }

    pub fn set_amount(&mut self, amount: f32) -> Result<(), Refusal> {
        Self::LEVEL.check(amount)?;
        self.amount = amount;
        Ok(())
    }

    /// Moves the level to a place along its dial, from `0.0` to `1.0`.
    pub fn set_position(&mut self, position: f32) {
        self.amount = Self::LEVEL.denormalize(position);
    }
}

cadence_notation::define_choice_enum! {
    /// Discriminant tag for rack-level control-rate modulators (`Lfo` or `Env`).
    pub enum RackModKindTag {
        Lfo => ("lfo", "LFO", ["osc", "mod"]),
        Env => ("env", "Envelope", ["envelope", "adsr"]),
    }
}

impl RackModKindTag {
    #[inline]
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::Lfo => "LFO",
            Self::Env => "Env",
        }
    }

    #[inline]
    pub fn default_kind(self) -> RackModKind {
        match self {
            Self::Lfo => RackModKind::Lfo(LfoModule::default()),
            Self::Env => RackModKind::Env(EnvModule::default()),
        }
    }
}

/// Rack-level control-rate modulator kind (`Lfo` or `Env`) running on any Sound [`Rack`]
/// (`Voice`, `Bus`, `Return`, or `Master`) to modulate stereo `chain` effects, `OutStrip`, or sends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RackModKind {
    Lfo(LfoModule),
    Env(EnvModule),
}

impl RackModKind {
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
    pub const fn kind_tag(&self) -> RackModKindTag {
        match self {
            Self::Lfo(_) => RackModKindTag::Lfo,
            Self::Env(_) => RackModKindTag::Env,
        }
    }
}

/// One rack-level modulation generator (`Lfo` or `Env`) owned by any Sound [`Rack`].
#[derive(Clone, Debug, PartialEq)]
pub struct RackModulator {
    pub id: u16,
    pub name: String,
    pub kind: RackModKind,
    pub bypassed: bool,
    /// Optional trigger Lane ID (drives `Env` note-on / retrigger, or phase-retriggers `Lfo`).
    /// When `None`, triggers from any note entering this Rack (or routed into this Bus/Return).
    pub trigger_lane: Option<u64>,
}

impl RackModulator {
    pub fn lfo(id: u16, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            kind: RackModKind::Lfo(LfoModule::default()),
            bypassed: false,
            trigger_lane: None,
        }
    }

    pub fn env(id: u16, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            kind: RackModKind::Env(EnvModule::default()),
            bypassed: false,
            trigger_lane: None,
        }
    }
}

/// Destination parameter on the same Sound [`Rack`] driven by a [`RackModLink`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RackModTarget {
    Out { param: OutParam },
    Send { target: u64 },
    Effect { device: u64, param: EffectParam },
}

impl RackModTarget {
    pub fn label(self) -> String {
        match self {
            Self::Out { param } => format!("Out · {}", param.label()),
            Self::Send { target } => format!("Send → rack:{target}"),
            Self::Effect { device, param } => format!("FX #{device} · {}", param.label()),
        }
    }
}

/// One bipolar modulation link from a [`RackModulator`] to a parameter on the same [`Rack`].
///
/// Its IDs are never zero and its depth is always one [`RackModLink::DEPTH`] accepts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackModLink {
    id: u16,
    from_mod: u16,
    target: RackModTarget,
    /// Bipolar normalized modulation depth (`-1.0..=1.0`).
    amount: f32,
}

impl RackModLink {
    /// What a link's depth may be, to either side of none.
    pub const DEPTH: Spec<'static> =
        Spec::linear(-1.0, 1.0, &unit::Percent::BIPOLAR, HUNDREDTHS).resting_at(0.0);

    pub fn new(id: u16, from_mod: u16, target: RackModTarget, amount: f32) -> Result<Self> {
        ensure!(id > 0, "Rack mod link ID must be nonzero");
        ensure!(
            from_mod > 0,
            "Rack mod link source modulator ID must be nonzero"
        );
        Self::DEPTH
            .check(amount)
            .with_context(|| format!("Rack mod link {id} depth"))?;
        Ok(Self {
            id,
            from_mod,
            target,
            amount,
        })
    }

    #[inline]
    pub const fn id(&self) -> u16 {
        self.id
    }

    #[inline]
    pub const fn from_mod(&self) -> u16 {
        self.from_mod
    }

    #[inline]
    pub const fn target(&self) -> RackModTarget {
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

/// Mandatory terminal output strip on every Sound [`Rack`].
///
/// Its gain and pan are always values [`OutParam::spec`] accepts, and it never holds more
/// than [`MAX_SENDS`] sends or two to the same rack. Which racks it may route and send to
/// depends on its rack's role, which [`Rack`] decides.
#[derive(Clone, Debug, PartialEq)]
pub struct OutStrip {
    gain: f32,
    pan: f32,
    output: RackRef,
    sends: Vec<RackSend>,
}

impl Default for OutStrip {
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            output: RackRef::Master,
            sends: Vec::new(),
        }
    }
}

impl OutStrip {
    pub fn new(gain: f32, pan: f32, output: RackRef, sends: Vec<RackSend>) -> Result<Self> {
        let out = Self {
            gain,
            pan,
            output,
            sends,
        };
        out.validate()?;
        Ok(out)
    }

    fn validate_sends_list(sends: &[RackSend]) -> Result<()> {
        ensure!(
            sends.len() <= MAX_SENDS,
            "At most {MAX_SENDS} sends per rack are supported"
        );
        let mut seen = HashSet::with_capacity(sends.len());
        for send in sends {
            ensure!(seen.insert(send.target()), "Duplicate send destination");
        }
        Ok(())
    }

    #[inline]
    pub const fn gain(&self) -> f32 {
        self.gain
    }

    #[inline]
    pub const fn pan(&self) -> f32 {
        self.pan
    }

    #[inline]
    pub const fn output(&self) -> RackRef {
        self.output
    }

    #[inline]
    pub fn sends(&self) -> &[RackSend] {
        &self.sends
    }

    #[inline]
    pub fn send(&self, target: u64) -> Option<&RackSend> {
        self.sends.iter().find(|s| s.target() == target)
    }

    #[inline]
    pub fn send_amount(&self, target: u64) -> Option<f32> {
        self.send(target).map(RackSend::amount)
    }

    /// The value of one of the strip's parameters.
    pub const fn param(&self, param: OutParam) -> f32 {
        match param {
            OutParam::Gain => self.gain,
            OutParam::Pan => self.pan,
        }
    }

    /// Sets one of the strip's parameters to a value its specification accepts.
    pub fn set_param(&mut self, param: OutParam, value: f32) -> Result<(), Refusal> {
        param.spec().check(value)?;
        self.store(param, value);
        Ok(())
    }

    /// Moves one of the strip's parameters to a place along its dial, from
    /// `0.0` to `1.0`. Nothing is allocated.
    pub fn set_position(&mut self, param: OutParam, position: f32) {
        self.store(param, param.spec().denormalize(position));
    }

    fn store(&mut self, param: OutParam, value: f32) {
        match param {
            OutParam::Gain => self.gain = value,
            OutParam::Pan => self.pan = value,
        }
    }

    pub fn validate(&self) -> Result<()> {
        for &param in OutParam::ALL {
            param
                .spec()
                .check(self.param(param))
                .with_context(|| format!("Out {}", param.label()))?;
        }
        Self::validate_sends_list(&self.sends)
    }
}

/// Only a voice rack can allocate voices. Its patch and its role change together.
#[derive(Clone, Debug, PartialEq)]
enum RackKind {
    Voice(RackPatch),
    Bus,
    Return,
    Master,
}

/// Unified Sound Rack: every voice instrument, submix bus, parallel FX return, and the
/// terminal Master strip shares one signal architecture terminating in [`OutStrip`].
#[derive(Clone, Debug, PartialEq)]
pub struct Rack {
    pub id: u64,
    pub name: String,
    kind: RackKind,
    /// Ordered rack-level stereo studio processors running pre-`out`.
    pub chain: Vec<EffectDevice>,
    /// Rack-level control-rate modulators (`Lfo` / `Env`) animating `chain`, `out`, or `sends`.
    pub modulators: Vec<RackModulator>,
    /// Bipolar links routing [`Self::modulators`] to same-Rack parameters.
    pub mod_links: Vec<RackModLink>,
    /// Mandatory terminal output strip (console fader, stereo balance, routing target, sends).
    out: OutStrip,
}

impl Rack {
    fn new(id: u64, name: String, kind: RackKind) -> Self {
        Self {
            id,
            name,
            kind,
            chain: Vec::new(),
            modulators: Vec::new(),
            mod_links: Vec::new(),
            out: OutStrip::default(),
        }
    }

    /// A polyphonic or monophonic instrument.
    pub fn voice(id: u64, name: impl Into<String>, voice: RackPatch) -> Self {
        Self::new(id, name.into(), RackKind::Voice(voice))
    }

    /// A stereo submix for routed child racks.
    pub fn bus(id: u64, name: impl Into<String>) -> Self {
        Self::new(id, name.into(), RackKind::Bus)
    }

    /// A stereo destination for parallel sends.
    pub fn return_rack(id: u64, name: impl Into<String>) -> Self {
        Self::new(id, name.into(), RackKind::Return)
    }

    /// The singular terminal rack with a default headroom fader.
    pub fn master() -> Self {
        let mut rack = Self::new(0, "Master".into(), RackKind::Master);
        rack.out.gain = 0.72;
        rack
    }

    #[inline]
    pub fn out(&self) -> &OutStrip {
        &self.out
    }

    fn validate_output_for_role(&self, output: RackRef) -> Result<()> {
        match (self.role(), output) {
            (_, RackRef::Master) => Ok(()),
            (RackRole::Master, _) => bail!("Master rack must output to Master"),
            (RackRole::Return, _) => {
                bail!("Return Racks output to Master; routing a Return to another rack is unsupported")
            }
            (RackRole::Voice | RackRole::Bus, RackRef::Rack(target)) => {
                ensure!(
                    target > 0,
                    "Output target rack ID on '{}' must be nonzero",
                    self.name
                );
                ensure!(
                    target != self.id,
                    "Rack '{}' cannot output to itself",
                    self.name
                );
                Ok(())
            }
        }
    }

    fn validate_sends_for_role(&self, sends: &[RackSend]) -> Result<()> {
        if !sends.is_empty() {
            match self.role() {
                RackRole::Master => bail!("Master rack cannot hold outgoing sends"),
                RackRole::Return => {
                    bail!("Return Rack '{}' cannot send to other racks", self.name)
                }
                RackRole::Voice | RackRole::Bus => {}
            }
        }
        OutStrip::validate_sends_list(sends)
    }

    pub fn set_out(&mut self, out: OutStrip) -> Result<()> {
        out.validate()?;
        self.validate_output_for_role(out.output())?;
        self.validate_sends_for_role(out.sends())?;
        self.out = out;
        Ok(())
    }

    /// Sets one of the output strip's parameters to a value its specification accepts.
    pub fn set_out_param(&mut self, param: OutParam, value: f32) -> Result<(), Refusal> {
        self.out.set_param(param, value)
    }

    /// Moves one of the output strip's parameters to a place along its dial,
    /// from `0.0` to `1.0`. Nothing is allocated.
    pub fn set_out_position(&mut self, param: OutParam, position: f32) {
        self.out.set_position(param, position);
    }

    /// Whether this rack's role lets it send its sound there. Whether doing
    /// so would close a loop is the [`super::Mixer`]'s to say.
    pub(super) fn set_output(&mut self, output: RackRef) -> Result<()> {
        self.validate_output_for_role(output)?;
        self.out.output = output;
        Ok(())
    }

    pub(super) fn send_mut(&mut self, target: u64) -> Option<&mut RackSend> {
        self.out.sends.iter_mut().find(|send| send.target == target)
    }

    /// The send to `target`, made silent first if it was never raised.
    pub(super) fn send_or_silent(&mut self, target: u64) -> &mut RackSend {
        let at = match self.out.sends.iter().position(|send| send.target == target) {
            Some(at) => at,
            None => {
                self.out.sends.push(RackSend {
                    target,
                    amount: 0.0,
                });
                self.out.sends.len() - 1
            }
        };
        &mut self.out.sends[at]
    }

    pub fn add_send(&mut self, send: RackSend) -> Result<()> {
        self.validate_sends_for_role(&[send])?;
        ensure!(
            self.out.send(send.target()).is_none(),
            "Duplicate send destination"
        );
        ensure!(
            self.out.sends.len() < MAX_SENDS,
            "At most {MAX_SENDS} sends per rack are supported"
        );
        self.out.sends.push(send);
        Ok(())
    }

    pub fn upsert_send(&mut self, send: RackSend) -> Result<()> {
        self.validate_sends_for_role(&[send])?;
        if let Some(existing) = self
            .out
            .sends
            .iter_mut()
            .find(|s| s.target() == send.target())
        {
            existing.set_amount(send.amount())?;
        } else {
            ensure!(
                self.out.sends.len() < MAX_SENDS,
                "At most {MAX_SENDS} sends per rack are supported"
            );
            self.out.sends.push(send);
        }
        Ok(())
    }

    pub fn set_send_amount(&mut self, target: u64, amount: f32) -> Result<()> {
        self.upsert_send(RackSend::new(target, amount)?)
    }

    /// Remove any outgoing send to `target`, pruning now-dangling send mod links.
    pub fn remove_send(&mut self, target: u64) -> (Option<RackSend>, Vec<u16>) {
        let Some(pos) = self.out.sends.iter().position(|s| s.target() == target) else {
            return (None, Vec::new());
        };
        let removed = self.out.sends.remove(pos);
        let pruned = self.prune_mod_links();
        (Some(removed), pruned)
    }

    /// Replace all outgoing sends (validated against role, cap, and uniqueness),
    /// returning IDs of any now-dangling send mod links that were pruned.
    pub fn replace_sends(&mut self, sends: Vec<RackSend>) -> Result<Vec<u16>> {
        self.validate_sends_for_role(&sends)?;
        self.out.sends = sends;
        Ok(self.prune_mod_links())
    }

    /// Clear all outgoing sends, returning IDs of any pruned send mod links.
    pub fn clear_sends(&mut self) -> Vec<u16> {
        self.out.sends.clear();
        self.prune_mod_links()
    }

    pub fn with_out_param(mut self, param: OutParam, value: f32) -> Result<Self, Refusal> {
        self.set_out_param(param, value)?;
        Ok(self)
    }

    pub fn with_output(mut self, output: RackRef) -> Result<Self> {
        self.set_output(output)?;
        Ok(self)
    }

    pub fn with_send(mut self, target: u64, amount: f32) -> Result<Self> {
        self.add_send(RackSend::new(target, amount)?)?;
        Ok(self)
    }

    pub fn with_sends(mut self, sends: Vec<RackSend>) -> Result<Self> {
        self.replace_sends(sends)?;
        Ok(self)
    }

    pub const fn role(&self) -> RackRole {
        match self.kind {
            RackKind::Voice(_) => RackRole::Voice,
            RackKind::Bus => RackRole::Bus,
            RackKind::Return => RackRole::Return,
            RackKind::Master => RackRole::Master,
        }
    }

    #[inline]
    pub fn modulator(&self, id: u16) -> Option<&RackModulator> {
        self.modulators.iter().find(|m| m.id == id)
    }

    #[inline]
    pub fn modulator_mut(&mut self, id: u16) -> Option<&mut RackModulator> {
        self.modulators.iter_mut().find(|m| m.id == id)
    }

    #[inline]
    pub fn mod_link(&self, id: u16) -> Option<&RackModLink> {
        self.mod_links.iter().find(|l| l.id() == id)
    }

    #[inline]
    pub fn mod_link_mut(&mut self, id: u16) -> Option<&mut RackModLink> {
        self.mod_links.iter_mut().find(|l| l.id() == id)
    }

    pub fn next_modulator_id(&self) -> u16 {
        self.modulators
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    pub fn next_mod_link_id(&self) -> u16 {
        self.mod_links
            .iter()
            .map(|l| l.id())
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// Remove any [`RackModLink`] whose source modulator or destination effect/send no longer exists.
    /// Returns the removed link IDs so callers can prune dependent parameter references.
    pub fn prune_mod_links(&mut self) -> Vec<u16> {
        let mut removed = Vec::new();
        self.mod_links.retain(|link| {
            let has_mod = self.modulators.iter().any(|m| m.id == link.from_mod());
            let has_target = match link.target() {
                RackModTarget::Out { .. } => true,
                RackModTarget::Send { target } => {
                    self.out.sends.iter().any(|s| s.target() == target)
                }
                RackModTarget::Effect { device, param } => self
                    .chain
                    .iter()
                    .find(|d| d.id == device)
                    .is_some_and(|d| d.kind.param(param).is_some()),
            };
            let keep = has_mod && has_target;
            if !keep {
                removed.push(link.id());
            }
            keep
        });
        removed
    }

    #[inline]
    pub const fn is_voice(&self) -> bool {
        self.role().is_voice()
    }

    #[inline]
    pub const fn rack_ref(&self) -> RackRef {
        if self.role().is_master() {
            RackRef::Master
        } else {
            RackRef::Rack(self.id)
        }
    }

    #[inline]
    pub fn voice_patch(&self) -> Option<&RackPatch> {
        match &self.kind {
            RackKind::Voice(voice) => Some(voice),
            RackKind::Bus | RackKind::Return | RackKind::Master => None,
        }
    }

    #[inline]
    pub fn voice_patch_mut(&mut self) -> Option<&mut RackPatch> {
        match &mut self.kind {
            RackKind::Voice(voice) => Some(voice),
            RackKind::Bus | RackKind::Return | RackKind::Master => None,
        }
    }

    /// Borrow the label and patch together for voice-only edits and diagnostics.
    pub fn require_voice_patch_mut(&mut self) -> Result<(&str, &mut RackPatch)> {
        let role = self.role();
        let RackKind::Voice(voice) = &mut self.kind else {
            bail!("Rack '{}' ({}) has no voice patch", self.name, role.label());
        };
        Ok((&self.name, voice))
    }

    /// Whether a macro, a modulation or a note's control may drive `control`
    /// on this rack's patch. A rack that plays no voices has nothing to drive.
    pub fn drivable(&self, control: Control) -> Result<(), Undrivable> {
        self.voice_patch()
            .ok_or(Undrivable::Absent)?
            .drivable(control)
    }
}

cadence_notation::define_choice_enum! {
    /// A parameter of a sidechain [`Duck`].
    pub enum DuckParam {
        Depth => ("depth", "Depth"),
        Recovery => ("recovery", "Recovery", ["recovery_ms", "release"]),
    }
}

impl DuckParam {
    /// What this parameter of a duck may be.
    pub const fn spec(self) -> Spec<'static> {
        match self {
            Self::Depth => Spec::linear(
                0.0,
                1.0,
                &unit::Percent::PLAIN,
                Step::quanta(100.0, 1.0, 10.0),
            ),
            Self::Recovery => Spec::linear(
                10.0,
                2_000.0,
                &unit::Milliseconds,
                Step::quanta(1.0, 5.0, 50.0),
            )
            .resting_at(120.0),
        }
    }
}

/// One rack pulling another's level down whenever a lane plays. Its ID is
/// never zero, its name is a valid mixer name, and its depth and recovery
/// are always values [`DuckParam::spec`] accepts.
#[derive(Clone, Debug, PartialEq)]
pub struct Duck {
    id: u64,
    name: String,
    source_lane: u64,
    target: RackRef,
    depth: f32,
    recovery_ms: f32,
}

impl Duck {
    pub fn new(
        id: u64,
        name: impl Into<String>,
        source_lane: u64,
        target: RackRef,
        depth: f32,
        recovery_ms: f32,
    ) -> Result<Self> {
        let duck = Self {
            id,
            name: name.into(),
            source_lane,
            target,
            depth,
            recovery_ms,
        };
        duck.validate()?;
        Ok(duck)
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
    pub const fn source_lane(&self) -> u64 {
        self.source_lane
    }

    #[inline]
    pub const fn target(&self) -> RackRef {
        self.target
    }

    #[inline]
    pub const fn depth(&self) -> f32 {
        self.depth
    }

    #[inline]
    pub const fn recovery_ms(&self) -> f32 {
        self.recovery_ms
    }

    pub fn set_name(&mut self, name: impl Into<String>) -> Result<()> {
        let next = name.into();
        validate_name(&next, "Duck")?;
        self.name = next;
        Ok(())
    }

    pub fn set_source_lane(&mut self, source_lane: u64) {
        self.source_lane = source_lane;
    }

    pub fn set_target(&mut self, target: RackRef) {
        self.target = target;
    }

    /// The value of one of the duck's parameters.
    pub const fn param(&self, param: DuckParam) -> f32 {
        match param {
            DuckParam::Depth => self.depth,
            DuckParam::Recovery => self.recovery_ms,
        }
    }

    /// Sets one of the duck's parameters to a value its specification accepts.
    pub fn set_param(&mut self, param: DuckParam, value: f32) -> Result<(), Refusal> {
        param.spec().check(value)?;
        match param {
            DuckParam::Depth => self.depth = value,
            DuckParam::Recovery => self.recovery_ms = value,
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "Duck ID must be nonzero");
        validate_name(&self.name, "Duck")?;
        for &param in DuckParam::ALL {
            param
                .spec()
                .check(self.param(param))
                .with_context(|| format!("Duck {}", param.label()))?;
        }
        Ok(())
    }
}

cadence_notation::define_choice_enum! {
    /// Terminal [`OutStrip`] console parameters on any Sound [`Rack`].
    pub enum OutParam {
        Gain => ("gain", "Gain", ["level", "trim"]),
        Pan => ("pan", "Pan"),
    }
}

impl OutParam {
    /// What this parameter of an output strip may be.
    pub const fn spec(self) -> Spec<'static> {
        match self {
            Self::Gain => Spec::fader(&unit::Gain, Step::decibels(1.0, 3.0)).resting_at(1.0),
            Self::Pan => {
                Spec::linear(-1.0, 1.0, &unit::Pan, Step::quanta(100.0, 1.0, 10.0)).resting_at(0.0)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixerParam {
    Out {
        rack: RackRef,
        param: OutParam,
    },
    Send {
        rack: RackRef,
        target: u64,
    },
    Effect {
        device: u64,
        param: EffectParam,
    },
    RackMod {
        rack: RackRef,
        modulator: u16,
        param: ModuleParam,
    },
    RackModLink {
        rack: RackRef,
        link: u16,
    },
}

impl MixerParam {
    pub fn label(self) -> String {
        match self {
            Self::Out { rack, param } => format!("{rack} {}", param.label()),
            Self::Send { rack, target } => format!("{rack} send → rack:{target}"),
            Self::Effect { device, param } => format!("device:{device} {}", param.label()),
            Self::RackMod {
                rack,
                modulator,
                param,
            } => format!("{rack} mod:{modulator} {}", param.label()),
            Self::RackModLink { rack, link } => format!("{rack} mod-link:{link} depth"),
        }
    }
}

/// Compiled-only automation target in a compiled score's router.
/// Keeps internal multiplicative `OutGainScale` envelopes out of the public
/// serializable [`MixerParam`] address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompiledMixerTarget {
    Param(MixerParam),
    /// Internal multiplicative level-shape envelope (`0.0..=1.0`) driven by a direct
    /// modulation (or live ride) of a rack's output gain.
    OutGainScale {
        rack: RackRef,
    },
}

impl From<MixerParam> for CompiledMixerTarget {
    #[inline]
    fn from(target: MixerParam) -> Self {
        Self::Param(target)
    }
}

impl PartialEq<MixerParam> for CompiledMixerTarget {
    #[inline]
    fn eq(&self, other: &MixerParam) -> bool {
        matches!(self, Self::Param(p) if p == other)
    }
}

impl CompiledMixerTarget {
    pub fn label(self) -> String {
        match self {
            Self::Param(target) => target.label(),
            Self::OutGainScale { rack } => format!("{rack} Level Shape"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerBreakpoint {
    pub step: u32,
    pub value: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MixerAutomation {
    pub target: CompiledMixerTarget,
    pub mode: ValueMode,
    pub points: Vec<MixerBreakpoint>,
}

cadence_notation::define_choice_enum! {
    /// Interpolation mode for `Values` nodes and compiled automation/modulation lanes:
    /// `Hold` latches each breakpoint until the next; `Ramp` interpolates linearly in
    /// normalized space across audio control blocks.
    #[derive(Default)]
    pub enum ValueMode {
        #[default]
        Hold => ("hold", "HOLD"),
        Ramp => ("ramp", "RAMP"),
    }
}

impl ValueMode {
    pub fn toggle(self) -> Self {
        self.cycle(1)
    }
}
