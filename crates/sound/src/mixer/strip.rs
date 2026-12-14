//! The strip a rack's sound leaves through, and the one in front of the output.

use super::validate::validate_name;
use super::{
    EffectDevice, ModLink, ModTarget, Modulator, RackSend, MAX_CHAIN_EFFECTS, MAX_MODULATORS,
    MAX_MOD_LINKS,
};
use anyhow::{ensure, Context, Result};
use cadence_notation::spec::{Refusal, Spec, Step};
use cadence_notation::unit;
use std::collections::HashSet;
use std::fmt;

/// Names a strip: the one in front of the output, or the one a rack ends in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StripRef {
    Rack(u64),
    Master,
}

impl fmt::Display for StripRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rack(id) => write!(f, "rack:{id}"),
            Self::Master => write!(f, "master"),
        }
    }
}

impl StripRef {
    #[inline]
    pub const fn is_master(self) -> bool {
        matches!(self, Self::Master)
    }

    /// The rack this strip ends, unless it is the master.
    #[inline]
    pub const fn rack(self) -> Option<u64> {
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
    /// A parameter every [`Strip`] has.
    pub enum StripParam {
        Gain => ("gain", "Gain", ["level", "trim"]),
        Pan => ("pan", "Pan"),
    }
}

impl StripParam {
    /// What this parameter of a strip may be.
    pub const fn spec(self) -> Spec<'static> {
        match self {
            Self::Gain => Spec::fader(&unit::Gain, Step::decibels(1.0, 3.0)).resting_at(1.0),
            Self::Pan => {
                Spec::linear(-1.0, 1.0, &unit::Pan, Step::quanta(100.0, 1.0, 10.0)).resting_at(0.0)
            }
        }
    }
}

/// Where the master's fader sits in a new song, leaving headroom above the racks.
const MASTER_HEADROOM: f32 = 0.72;

/// Effects in order, then a fader and a pan, with the modulators that move them.
///
/// Every rack ends in one, and the master is one and nothing more: it has nowhere to
/// send its sound and nothing to play, because a strip has no fields to say so with.
///
/// Its name is a valid mixer name, its gain and pan are values [`StripParam::spec`]
/// accepts, its chain and modulators stay within their limits, and every link runs
/// from a modulator that is here to an effect that is here or to the strip itself. A
/// link may also move a send; whether that send is there is for the strip's rack to
/// say, and the master has none.
///
/// A rack has an output, and the master is a strip:
///
/// ```
/// use cadence_sound::mixer::{Mixer, Rack, StripRef};
/// let mut mixer = Mixer::default();
/// mixer.add_rack(Rack::empty(1, "Bass").unwrap()).unwrap();
/// assert_eq!(mixer.rack(1).unwrap().output(), StripRef::Master);
/// assert_eq!(mixer.master().name(), "Master");
/// ```
///
/// The master has no output to ask for:
///
/// ```compile_fail
/// use cadence_sound::mixer::Mixer;
/// let mixer = Mixer::default();
/// mixer.master().output();
/// ```
///
/// no send can be said to leave it:
///
/// ```compile_fail
/// use cadence_sound::mixer::{MixerParam, StripRef};
/// let from_master = MixerParam::Send { rack: StripRef::Master, target: 1 };
/// ```
///
/// and a strip in a mixer changes only through the mixer:
///
/// ```compile_fail
/// use cadence_sound::mixer::Mixer;
/// let mut mixer = Mixer::default();
/// mixer.master().name = "Main".into();
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub(super) name: String,
    pub(super) chain: Vec<EffectDevice>,
    pub(super) modulators: Vec<Modulator>,
    pub(super) links: Vec<ModLink>,
    pub(super) gain: f32,
    pub(super) pan: f32,
}

impl Strip {
    /// A strip with nothing on it, at unity and centred.
    pub fn named(name: impl Into<String>) -> Result<Self> {
        Self::new(name, Vec::new(), Vec::new(), Vec::new(), 1.0, 0.0)
    }

    /// The strip in front of the output as a new song has it.
    pub fn master() -> Self {
        Self {
            name: "Master".into(),
            chain: Vec::new(),
            modulators: Vec::new(),
            links: Vec::new(),
            gain: MASTER_HEADROOM,
            pan: 0.0,
        }
    }

    pub fn new(
        name: impl Into<String>,
        chain: Vec<EffectDevice>,
        modulators: Vec<Modulator>,
        links: Vec<ModLink>,
        gain: f32,
        pan: f32,
    ) -> Result<Self> {
        let strip = Self {
            name: name.into(),
            chain,
            modulators,
            links,
            gain,
            pan,
        };
        strip.check()?;
        Ok(strip)
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The effects the sound passes through, first to last, before the fader.
    #[inline]
    pub fn chain(&self) -> &[EffectDevice] {
        &self.chain
    }

    pub fn effect(&self, device: u64) -> Option<&EffectDevice> {
        self.chain.iter().find(|effect| effect.id == device)
    }

    #[inline]
    pub fn modulators(&self) -> &[Modulator] {
        &self.modulators
    }

    pub fn modulator(&self, id: u16) -> Option<&Modulator> {
        self.modulators.iter().find(|modulator| modulator.id == id)
    }

    #[inline]
    pub fn links(&self) -> &[ModLink] {
        &self.links
    }

    pub fn link(&self, id: u16) -> Option<&ModLink> {
        self.links.iter().find(|link| link.id() == id)
    }

    #[inline]
    pub const fn gain(&self) -> f32 {
        self.gain
    }

    #[inline]
    pub const fn pan(&self) -> f32 {
        self.pan
    }

    /// The value of one of the strip's parameters.
    pub const fn param(&self, param: StripParam) -> f32 {
        match param {
            StripParam::Gain => self.gain,
            StripParam::Pan => self.pan,
        }
    }

    /// An ID no modulator here has yet.
    pub fn next_modulator_id(&self) -> u16 {
        let highest = self.modulators.iter().map(|m| m.id).max();
        highest.unwrap_or(0).saturating_add(1)
    }

    /// An ID no link here has yet.
    pub fn next_link_id(&self) -> u16 {
        let highest = self.links.iter().map(ModLink::id).max();
        highest.unwrap_or(0).saturating_add(1)
    }

    /// Sets one of the strip's parameters to a value its specification accepts.
    pub(super) fn set_param(&mut self, param: StripParam, value: f32) -> Result<(), Refusal> {
        param.spec().check(value)?;
        self.store(param, value);
        Ok(())
    }

    /// Moves one of the strip's parameters to a place along its dial, from `0.0` to
    /// `1.0`. Nothing is allocated.
    pub(super) fn set_position(&mut self, param: StripParam, position: f32) {
        self.store(param, param.spec().denormalize(position));
    }

    fn store(&mut self, param: StripParam, value: f32) {
        match param {
            StripParam::Gain => self.gain = value,
            StripParam::Pan => self.pan = value,
        }
    }

    pub(super) fn effect_mut(&mut self, device: u64) -> Option<&mut EffectDevice> {
        self.chain.iter_mut().find(|effect| effect.id == device)
    }

    pub(super) fn modulator_mut(&mut self, id: u16) -> Option<&mut Modulator> {
        self.modulators
            .iter_mut()
            .find(|modulator| modulator.id == id)
    }

    pub(super) fn link_mut(&mut self, id: u16) -> Option<&mut ModLink> {
        self.links.iter_mut().find(|link| link.id() == id)
    }

    /// Drops every link whose modulator, effect or send is gone. `sends` are those of
    /// the strip's rack.
    pub(super) fn prune_links(&mut self, sends: &[RackSend]) {
        let (chain, modulators) = (&self.chain, &self.modulators);
        self.links.retain(|link| {
            modulators.iter().any(|m| m.id == link.from_mod())
                && match link.target() {
                    ModTarget::Strip { .. } => true,
                    ModTarget::Send { target } => sends.iter().any(|s| s.target() == target),
                    ModTarget::Effect { device, param } => chain
                        .iter()
                        .find(|effect| effect.id == device)
                        .is_some_and(|effect| effect.kind.param(param).is_some()),
                }
        });
    }

    /// Whether the strip is whole in itself. Links to sends are left to
    /// [`Self::check_send_links`].
    pub(super) fn check(&self) -> Result<()> {
        validate_name(&self.name, "Strip")?;
        for &param in StripParam::ALL {
            param
                .spec()
                .check(self.param(param))
                .with_context(|| format!("{} {}", self.name, param.label()))?;
        }

        ensure!(
            self.chain.len() <= MAX_CHAIN_EFFECTS,
            "At most {MAX_CHAIN_EFFECTS} effects per strip are supported"
        );
        for effect in &self.chain {
            effect.validate()?;
        }

        ensure!(
            self.modulators.len() <= MAX_MODULATORS,
            "At most {MAX_MODULATORS} modulators per strip are supported"
        );
        let mut modulators = HashSet::with_capacity(self.modulators.len());
        for modulator in &self.modulators {
            ensure!(
                modulators.insert(modulator.id),
                "Duplicate modulator ID {} on '{}'",
                modulator.id,
                self.name
            );
        }

        ensure!(
            self.links.len() <= MAX_MOD_LINKS,
            "At most {MAX_MOD_LINKS} modulation links per strip are supported"
        );
        let mut links = HashSet::with_capacity(self.links.len());
        let mut pairs = HashSet::with_capacity(self.links.len());
        for link in &self.links {
            ensure!(
                links.insert(link.id()),
                "Duplicate modulation link ID {} on '{}'",
                link.id(),
                self.name
            );
            ensure!(
                modulators.contains(&link.from_mod()),
                "Modulation link {} on '{}' runs from modulator {}, which is not there",
                link.id(),
                self.name,
                link.from_mod()
            );
            ensure!(
                pairs.insert((link.from_mod(), link.target())),
                "Modulator {} on '{}' already moves {}",
                link.from_mod(),
                self.name,
                link.target().label()
            );
            if let ModTarget::Effect { device, param } = link.target() {
                let effect = self.effect(device).with_context(|| {
                    format!(
                        "Modulation link {} on '{}' moves effect #{device}, which is not there",
                        link.id(),
                        self.name
                    )
                })?;
                ensure!(
                    effect.kind.param(param).is_some(),
                    "Modulation link {} on '{}' moves {}, which effect '{}' does not have",
                    link.id(),
                    self.name,
                    param.label(),
                    effect.name
                );
            }
        }
        Ok(())
    }

    /// Whether every link that moves a send moves one of `sends`, those of the
    /// strip's rack. The master has none.
    pub(super) fn check_send_links(&self, sends: &[RackSend]) -> Result<()> {
        for link in &self.links {
            if let ModTarget::Send { target } = link.target() {
                ensure!(
                    sends.iter().any(|send| send.target() == target),
                    "Modulation link {} on '{}' moves a send to rack:{target}, which is not there",
                    link.id(),
                    self.name
                );
            }
        }
        Ok(())
    }
}
