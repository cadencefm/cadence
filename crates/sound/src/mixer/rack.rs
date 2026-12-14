//! Unified Sound Rack domain model: Voice, Bus, Return, and Master Racks, terminal `Out` strips,
//! parallel sends, sidechain ducks, and compiled mixer automation targets.

use super::validate::validate_name;
use super::{
    channel_gain_to_norm, norm_to_channel_gain, EffectDevice, EffectParam, MAX_CHANNEL_GAIN,
    MAX_SENDS,
};
use crate::filter_patterns::FilterGrooveCatalog;
use crate::params::{InstrumentParam, ValueMode};
use crate::rack::{EnvModule, LfoModule, ModuleKind, ModuleKindTag, ModuleParam, RackPatch};
use anyhow::{bail, ensure, Context, Result};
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

crate::define_choice_enum! {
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
/// Target ID positivity and finite `0.0..=1.0` send level are enforced at construction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackSend {
    target: u64,
    amount: f32,
}

impl RackSend {
    pub fn new(target: u64, amount: f32) -> Result<Self> {
        ensure!(target > 0, "Send target rack ID must be nonzero");
        Self::validate_amount(amount)?;
        Ok(Self { target, amount })
    }

    pub fn validate_amount(amount: f32) -> Result<()> {
        ensure!(
            amount.is_finite() && (0.0..=1.0).contains(&amount),
            "Send amount must be within 0..1"
        );
        Ok(())
    }

    #[inline]
    pub const fn target(&self) -> u64 {
        self.target
    }

    #[inline]
    pub const fn amount(&self) -> f32 {
        self.amount
    }

    pub fn set_amount(&mut self, amount: f32) -> Result<()> {
        Self::validate_amount(amount)?;
        self.amount = amount;
        Ok(())
    }
}

crate::define_choice_enum! {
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

    #[inline]
    pub fn supports_param(&self, param: ModuleParam) -> bool {
        self.to_module_kind().supports_param(param)
    }

    pub fn validate(&self) -> Result<()> {
        self.to_module_kind().validate()
    }

    #[inline]
    pub fn read_native(&self, param: ModuleParam) -> Option<f32> {
        self.to_module_kind().read_native(param)
    }

    pub fn write_native(&mut self, param: ModuleParam, value: f32) -> Result<()> {
        let mut kind = self.to_module_kind();
        kind.write_native(param, value)?;
        match kind {
            ModuleKind::Lfo(lfo) => *self = Self::Lfo(lfo),
            ModuleKind::Env(env) => *self = Self::Env(env),
            _ => unreachable!("RackModKind only wraps Lfo or Env"),
        }
        Ok(())
    }

    #[inline]
    pub fn read_normalized(&self, param: ModuleParam) -> Option<f32> {
        self.to_module_kind().read_normalized(param, 0)
    }

    pub fn write_normalized(&mut self, param: ModuleParam, norm: f32) -> bool {
        let mut kind = self.to_module_kind();
        if !kind.write_normalized(param, norm, 0) {
            return false;
        }
        match kind {
            ModuleKind::Lfo(lfo) => *self = Self::Lfo(lfo),
            ModuleKind::Env(env) => *self = Self::Env(env),
            _ => unreachable!("RackModKind only wraps Lfo or Env"),
        }
        true
    }

    #[inline]
    pub const fn kind_tag(&self) -> RackModKindTag {
        match self {
            Self::Lfo(_) => RackModKindTag::Lfo,
            Self::Env(_) => RackModKindTag::Env,
        }
    }

    pub fn nudge_param(&mut self, param: ModuleParam, dir: i8, coarse: bool) -> Result<f32> {
        let mut kind = self.to_module_kind();
        let next = kind.nudge_param(param, dir, coarse, 0)?;
        match kind {
            ModuleKind::Lfo(lfo) => *self = Self::Lfo(lfo),
            ModuleKind::Env(env) => *self = Self::Env(env),
            _ => unreachable!("RackModKind only wraps Lfo or Env"),
        }
        Ok(next)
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
/// Positive IDs and finite `-1.0..=1.0` depth are enforced at construction and on mutation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackModLink {
    id: u16,
    from_mod: u16,
    target: RackModTarget,
    /// Bipolar normalized modulation depth (`-1.0..=1.0`).
    amount: f32,
}

impl RackModLink {
    pub fn new(id: u16, from_mod: u16, target: RackModTarget, amount: f32) -> Result<Self> {
        ensure!(id > 0, "Rack mod link ID must be nonzero");
        ensure!(
            from_mod > 0,
            "Rack mod link source modulator ID must be nonzero"
        );
        Self::validate_amount(id, amount)?;
        Ok(Self {
            id,
            from_mod,
            target,
            amount,
        })
    }

    fn validate_amount(id: u16, amount: f32) -> Result<()> {
        ensure!(
            amount.is_finite() && (-1.0..=1.0).contains(&amount),
            "Rack mod link {id} depth must be finite and within -1..=1"
        );
        Ok(())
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

    pub fn set_amount(&mut self, amount: f32) -> Result<()> {
        Self::validate_amount(self.id, amount)?;
        self.amount = amount;
        Ok(())
    }

    /// Infallible real-time update from a normalized `0.0..=1.0` automation value.
    #[inline]
    pub fn set_amount_normalized(&mut self, norm: f32) {
        self.amount = Self::denormalize_amount(norm);
    }

    #[inline]
    pub fn normalize_amount(amount: f32) -> f32 {
        if !amount.is_finite() {
            0.5
        } else {
            ((amount + 1.0) * 0.5).clamp(0.0, 1.0)
        }
    }

    #[inline]
    pub fn denormalize_amount(norm: f32) -> f32 {
        if !norm.is_finite() {
            0.0
        } else {
            (norm.clamp(0.0, 1.0) * 2.0 - 1.0).clamp(-1.0, 1.0)
        }
    }

    /// Parse bipolar modulation depth text (`-100%..+100%` or `-1.0..+1.0`).
    pub fn parse_amount(raw: &str) -> Result<f32> {
        let s = raw.trim();
        let (num_str, is_pct) = match s.strip_suffix('%') {
            Some(prefix) => (prefix.trim(), true),
            None => (s, false),
        };
        let parsed: f32 = num_str.parse().map_err(|_| {
            anyhow::anyhow!("Invalid modulation depth '{raw}' (use -100%..+100% or -1..+1)")
        })?;
        anyhow::ensure!(parsed.is_finite(), "Modulation depth must be finite");
        let val = if is_pct || parsed.abs() > 1.0 {
            parsed / 100.0
        } else {
            parsed
        };
        Ok(val.clamp(-1.0, 1.0))
    }
}

/// Mandatory terminal output strip on every Sound [`Rack`].
///
/// Gain, pan, send count, and per-strip send target uniqueness are enforced at construction;
/// role-dependent routing and send eligibility are enforced by [`Rack`].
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
        Self::validate_gain(gain)?;
        Self::validate_pan(pan)?;
        Self::validate_sends_list(&sends)?;
        Ok(Self {
            gain,
            pan,
            output,
            sends,
        })
    }

    fn validate_gain(gain: f32) -> Result<()> {
        ensure!(
            gain.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&gain),
            "Out gain must be finite and within 0..{MAX_CHANNEL_GAIN}"
        );
        Ok(())
    }

    fn validate_pan(pan: f32) -> Result<()> {
        ensure!(
            pan.is_finite() && (-1.0..=1.0).contains(&pan),
            "Out pan must be finite and within -1..1"
        );
        Ok(())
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

    pub fn set_gain(&mut self, gain: f32) -> Result<()> {
        Self::validate_gain(gain)?;
        self.gain = gain;
        Ok(())
    }

    pub fn set_pan(&mut self, pan: f32) -> Result<()> {
        Self::validate_pan(pan)?;
        self.pan = pan;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        Self::validate_gain(self.gain)?;
        Self::validate_pan(self.pan)?;
        Self::validate_sends_list(&self.sends)?;
        Ok(())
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

    pub fn set_out_gain(&mut self, gain: f32) -> Result<()> {
        self.out.set_gain(gain)
    }

    pub fn set_out_pan(&mut self, pan: f32) -> Result<()> {
        self.out.set_pan(pan)
    }

    pub fn set_output(&mut self, output: RackRef) -> Result<()> {
        self.validate_output_for_role(output)?;
        self.out.output = output;
        Ok(())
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

    pub fn with_out_gain(mut self, gain: f32) -> Result<Self> {
        self.set_out_gain(gain)?;
        Ok(self)
    }

    pub fn with_out_pan(mut self, pan: f32) -> Result<Self> {
        self.set_out_pan(pan)?;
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
    /// Returns the removed link IDs so callers can prune dependent [`crate::params::ParamRef`] refs.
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
                    .is_some_and(|d| d.supports_param(param)),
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
    pub(crate) fn require_voice_patch_mut(&mut self) -> Result<(&str, &mut RackPatch)> {
        let role = self.role();
        let RackKind::Voice(voice) = &mut self.kind else {
            bail!("Rack '{}' ({}) has no voice patch", self.name, role.label());
        };
        Ok((&self.name, voice))
    }

    /// Validate that `target` is supported and automatable on this Voice Rack.
    pub fn validate_voice_param(&self, target: InstrumentParam) -> Result<()> {
        let Some(patch) = self.voice_patch() else {
            bail!(
                "Rack '{}' ({}) has no voice patch",
                self.name,
                self.role().label()
            );
        };
        patch
            .validate_automatable_param(target)
            .with_context(|| format!("Rack {}", self.name))
    }
}

/// Minimum and maximum sidechain [`Duck`] recovery time in milliseconds.
pub const DUCK_RECOVERY_MIN_MS: f32 = 10.0;
pub const DUCK_RECOVERY_MAX_MS: f32 = 2000.0;

/// Normalize a sidechain [`Duck`] recovery time (`DUCK_RECOVERY_MIN_MS..=DUCK_RECOVERY_MAX_MS`)
/// onto `[0.0, 1.0]`.
#[inline]
pub fn normalize_duck_recovery_ms(ms: f32) -> f32 {
    if !ms.is_finite() {
        return 0.0;
    }
    ((ms - DUCK_RECOVERY_MIN_MS) / (DUCK_RECOVERY_MAX_MS - DUCK_RECOVERY_MIN_MS)).clamp(0.0, 1.0)
}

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
        ensure!(id > 0, "Duck ID must be nonzero");
        let name = name.into();
        validate_name(&name, "Duck")?;
        Self::validate_depth(depth)?;
        Self::validate_recovery_ms(recovery_ms)?;
        Ok(Self {
            id,
            name,
            source_lane,
            target,
            depth,
            recovery_ms,
        })
    }

    pub fn validate_depth(depth: f32) -> Result<()> {
        ensure!(
            depth.is_finite() && (0.0..=1.0).contains(&depth),
            "Duck depth must be 0..1"
        );
        Ok(())
    }

    pub fn validate_recovery_ms(recovery_ms: f32) -> Result<()> {
        ensure!(
            recovery_ms.is_finite()
                && (DUCK_RECOVERY_MIN_MS..=DUCK_RECOVERY_MAX_MS).contains(&recovery_ms),
            "Duck recovery must be {DUCK_RECOVERY_MIN_MS}..{DUCK_RECOVERY_MAX_MS} ms"
        );
        Ok(())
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

    pub fn set_depth(&mut self, depth: f32) -> Result<()> {
        Self::validate_depth(depth)?;
        self.depth = depth;
        Ok(())
    }

    pub fn set_recovery_ms(&mut self, recovery_ms: f32) -> Result<()> {
        Self::validate_recovery_ms(recovery_ms)?;
        self.recovery_ms = recovery_ms;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "Duck ID must be nonzero");
        validate_name(&self.name, "Duck")?;
        Self::validate_depth(self.depth)?;
        Self::validate_recovery_ms(self.recovery_ms)?;
        Ok(())
    }
}

crate::define_choice_enum! {
    /// Terminal [`OutStrip`] console parameters on any Sound [`Rack`].
    pub enum OutParam {
        Gain => ("gain", "Gain", ["level", "trim"]),
        Pan => ("pan", "Pan"),
    }
}

impl OutParam {
    /// Normalize a native Out strip parameter value into `0.0..=1.0`.
    #[inline]
    pub fn normalize(self, native: f32) -> f32 {
        match self {
            Self::Gain => channel_gain_to_norm(native),
            Self::Pan => {
                if !native.is_finite() {
                    0.5
                } else {
                    ((native + 1.0) * 0.5).clamp(0.0, 1.0)
                }
            }
        }
    }

    /// Denormalize a `0.0..=1.0` value into native Out strip units
    /// (`0.0..=MAX_CHANNEL_GAIN` for `Gain`, `-1.0..=1.0` for `Pan`).
    #[inline]
    pub fn denormalize(self, norm: f32) -> f32 {
        match self {
            Self::Gain => norm_to_channel_gain(norm),
            Self::Pan => {
                if !norm.is_finite() {
                    0.0
                } else {
                    (norm.clamp(0.0, 1.0) * 2.0 - 1.0).clamp(-1.0, 1.0)
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixerParamTarget {
    Out {
        rack: RackRef,
        param: OutParam,
    },
    Send {
        rack: RackRef,
        target: u64,
    },
    Device {
        device_id: u64,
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

impl From<MixerParamTarget> for crate::params::ParamRef {
    #[inline]
    fn from(target: MixerParamTarget) -> Self {
        match target {
            MixerParamTarget::Out { rack, param } => Self::Out { rack, param },
            MixerParamTarget::Send { rack, target } => Self::Send { rack, target },
            MixerParamTarget::Device { device_id, param } => Self::Effect {
                device: device_id,
                param,
            },
            MixerParamTarget::RackMod {
                rack,
                modulator,
                param,
            } => Self::RackMod {
                rack,
                modulator,
                param,
            },
            MixerParamTarget::RackModLink { rack, link } => Self::RackModLink { rack, link },
        }
    }
}

impl MixerParamTarget {
    pub fn label(self) -> String {
        match self {
            Self::Out { rack, param } => format!("{rack} {}", param.label()),
            Self::Send { rack, target } => format!("{rack} send → rack:{target}"),
            Self::Device { device_id, param } => format!("device:{device_id} {}", param.label()),
            Self::RackMod {
                rack,
                modulator,
                param,
            } => format!("{rack} mod:{modulator} {}", param.label()),
            Self::RackModLink { rack, link } => format!("{rack} mod-link:{link} depth"),
        }
    }

    pub fn format_normalized(self, value: f32, grooves: &FilterGrooveCatalog) -> String {
        crate::params::ParamSpec::from_address(crate::params::ParamRef::from(self), None, None)
            .format_normalized(value, 0, grooves)
    }
}

/// Compiled-only automation target in a flat [`crate::score::ScoreWindow`] router.
/// Keeps internal multiplicative `OutGainScale` envelopes out of the public
/// serializable [`MixerParamTarget`] address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompiledMixerTarget {
    Param(MixerParamTarget),
    /// Internal multiplicative level-shape envelope (`0.0..=1.0`) driven by a direct
    /// modulation (or live ride) of `ParamRef::Out { param: OutParam::Gain, .. }`.
    OutGainScale {
        rack: RackRef,
    },
}

impl From<MixerParamTarget> for CompiledMixerTarget {
    #[inline]
    fn from(target: MixerParamTarget) -> Self {
        Self::Param(target)
    }
}

impl PartialEq<MixerParamTarget> for CompiledMixerTarget {
    #[inline]
    fn eq(&self, other: &MixerParamTarget) -> bool {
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

    pub fn format_normalized(self, value: f32, grooves: &FilterGrooveCatalog) -> String {
        match self {
            Self::Param(target) => target.format_normalized(value, grooves),
            Self::OutGainScale { .. } => {
                let sanitized = if value.is_finite() {
                    value.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                format!("{:.0}%", sanitized * 100.0)
            }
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
