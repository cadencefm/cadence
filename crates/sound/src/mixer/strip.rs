//! The strip a rack's sound leaves through, and the one in front of the output.

use super::{
    EffectDevice, Limit, MixerName, ModLink, ModTarget, Modulator, RackSend, Refused,
    MAX_CHAIN_EFFECTS, MAX_MODULATORS, MAX_MOD_LINKS,
};
use crate::param::Unfit;
use crate::steps::HUNDREDTH_OR_TENTH;
use cadence_id::{EffectId, LinkId, ModulatorId, RackId};
use cadence_notation::name;
use cadence_notation::spec::{Param, Refusal, Spec, Step};
use cadence_notation::unit;
use std::fmt;

/// Names a strip: the one in front of the output, or the one a rack ends in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StripRef {
    Rack(RackId),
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
    pub const fn rack(self) -> Option<RackId> {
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
        let id = RackId::new(id.parse().ok()?)?;
        match kind {
            "rack" => Some(Self::Rack(id)),
            _ => None,
        }
    }
}

cadence_notation::define_choice_enum! {
    /// A parameter every [`Strip`] has.
    #[derive(PartialOrd, Ord)]
    pub enum StripParam {
        Gain => ("gain", "Gain", ["level", "trim"]),
        Pan => ("pan", "Pan"),
    }
}

impl Param for StripParam {
    fn spec(self) -> &'static Spec<'static> {
        StripParam::spec(self)
    }
}

impl StripParam {
    /// What this parameter of a strip may be.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Gain => {
                const { &Spec::fader(&unit::Gain, Step::decibels(1.0, 3.0)).resting_at(1.0) }
            }
            Self::Pan => {
                const { &Spec::linear(-1.0, 1.0, &unit::Pan, HUNDREDTH_OR_TENTH).resting_at(0.0) }
            }
        }
    }
}

/// Effects in order, then a fader and a pan, with the modulators that move them.
///
/// Every rack ends in one, and the master is one and nothing more: it has nowhere to
/// send its sound and nothing to play, because a strip has no fields to say so with.
///
/// Its gain and pan are values [`StripParam::spec`] accepts. It has at most
/// [`MAX_CHAIN_EFFECTS`] effects and [`MAX_MODULATORS`] modulators, no two with one
/// identity, and at most [`MAX_MOD_LINKS`] links, no two with one identity and no two
/// from one modulator to one thing. Every link runs from a modulator that is here to
/// the strip itself, to a parameter of an effect that is here, or to a send. Whether
/// that send is there is for the strip's rack to say, which is told to the strip with
/// every link put on it; the master has none.
///
/// A rack has an output, and the master is a strip:
///
/// ```
/// use cadence_id::{id, RackId};
/// use cadence_notation::name;
/// use cadence_sound::mixer::{Mixer, Rack, StripRef};
/// let bass = id!(RackId(1));
/// let mut mixer = Mixer::default();
/// mixer.add_rack(Rack::empty(bass, name!("Bass"))).unwrap();
/// assert_eq!(mixer.rack(bass).unwrap().output(), StripRef::Master);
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
/// use cadence_id::{id, RackId};
/// use cadence_sound::mixer::{MixerParam, StripRef};
/// let from_master = MixerParam::Send { rack: StripRef::Master, target: id!(RackId(1)) };
/// ```
///
/// and a strip in a mixer changes only through the mixer:
///
/// ```compile_fail
/// use cadence_sound::mixer::Mixer;
/// let mut mixer = Mixer::default();
/// mixer.master().name = cadence_notation::name!("Main");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    name: MixerName,
    chain: Vec<EffectDevice>,
    modulators: Vec<Modulator>,
    links: Vec<ModLink>,
    gain: f32,
    pan: f32,
}

/// Whether what a link would move is on a strip with this chain. A send is on the
/// strip's rack, which answers for it.
fn on_strip(chain: &[EffectDevice], target: ModTarget) -> bool {
    match target {
        ModTarget::Strip { .. } | ModTarget::Send { .. } => true,
        ModTarget::Effect { device, param } => {
            let effect = chain.iter().find(|effect| effect.id() == device);
            effect.is_some_and(|effect| effect.param(param).is_some())
        }
    }
}

/// Whether what a link would move, if it is a send, is among `sends`.
fn among(sends: &[RackSend], target: ModTarget) -> bool {
    match target {
        ModTarget::Send { target } => sends.iter().any(|send| send.target() == target),
        ModTarget::Strip { .. } | ModTarget::Effect { .. } => true,
    }
}

impl Strip {
    /// A strip with nothing on it, at unity and centred.
    pub fn named(name: MixerName) -> Self {
        Self {
            name,
            chain: Vec::new(),
            modulators: Vec::new(),
            links: Vec::new(),
            gain: 1.0,
            pan: 0.0,
        }
    }

    /// The strip in front of the output as a new song has it: nothing on it, at unity
    /// and centred, where every strip rests.
    pub fn master() -> Self {
        Self::named(name!("Master"))
    }

    /// A strip of these parts, when they are one: what putting each on in turn would
    /// have made. A link that moves a send is taken as it is, since a strip alone has
    /// no rack: the rack or the mixer it goes into says whether the send is there.
    pub fn new(
        name: MixerName,
        chain: Vec<EffectDevice>,
        modulators: Vec<Modulator>,
        links: Vec<ModLink>,
        gain: f32,
        pan: f32,
    ) -> Result<Self, Refused> {
        let mut strip = Self {
            gain,
            pan,
            ..Self::named(name)
        };
        for &param in StripParam::ALL {
            let held = param.spec().check(strip.param(param));
            let held = held.map_err(|refusal| Refused::Strip(Unfit { param, refusal }))?;
            strip.store(param, held);
        }
        for effect in chain {
            strip.add_effect(effect, None)?;
        }
        for modulator in modulators {
            strip.add_modulator(modulator)?;
        }
        for link in links {
            strip.link_from(link)?;
        }
        Ok(strip)
    }

    #[inline]
    pub fn name(&self) -> &MixerName {
        &self.name
    }

    /// The effects the sound passes through, first to last, before the fader.
    #[inline]
    pub fn chain(&self) -> &[EffectDevice] {
        &self.chain
    }

    pub fn effect(&self, device: EffectId) -> Option<&EffectDevice> {
        self.chain.iter().find(|effect| effect.id() == device)
    }

    #[inline]
    pub fn modulators(&self) -> &[Modulator] {
        &self.modulators
    }

    pub fn modulator(&self, id: ModulatorId) -> Option<&Modulator> {
        self.modulators
            .iter()
            .find(|modulator| modulator.id() == id)
    }

    #[inline]
    pub fn links(&self) -> &[ModLink] {
        &self.links
    }

    pub fn link(&self, id: LinkId) -> Option<&ModLink> {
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

    /// An identity no modulator here has yet, unless there are none left.
    pub fn next_modulator_id(&self) -> Option<ModulatorId> {
        ModulatorId::after(self.modulators.iter().map(Modulator::id))
    }

    /// An identity no link here has yet, unless there are none left.
    pub fn next_link_id(&self) -> Option<LinkId> {
        LinkId::after(self.links.iter().map(ModLink::id))
    }

    pub(super) fn rename(&mut self, name: MixerName) {
        self.name = name;
    }

    /// Sets one of the strip's parameters to the value its specification holds for
    /// `value`.
    pub(super) fn set_param(&mut self, param: StripParam, value: f32) -> Result<(), Refusal> {
        let held = param.spec().check(value)?;
        self.store(param, held);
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

    pub(super) fn effect_mut(&mut self, device: EffectId) -> Option<&mut EffectDevice> {
        self.chain.iter_mut().find(|effect| effect.id() == device)
    }

    pub(super) fn modulator_mut(&mut self, id: ModulatorId) -> Option<&mut Modulator> {
        self.modulators
            .iter_mut()
            .find(|modulator| modulator.id() == id)
    }

    pub(super) fn chain_mut(&mut self) -> impl Iterator<Item = &mut EffectDevice> + '_ {
        self.chain.iter_mut()
    }

    pub(super) fn modulators_mut(&mut self) -> impl Iterator<Item = &mut Modulator> + '_ {
        self.modulators.iter_mut()
    }

    pub(super) fn link_mut(&mut self, id: LinkId) -> Option<&mut ModLink> {
        self.links.iter_mut().find(|link| link.id() == id)
    }

    /// Whether the chain has room for one more effect, at `slot` or after the others.
    /// Gives the place it would go.
    pub(super) fn slot_for(&self, slot: Option<usize>) -> Result<usize, Refused> {
        if self.chain.len() >= MAX_CHAIN_EFFECTS {
            return Err(Refused::Full(Limit::ChainEffects));
        }
        match slot {
            Some(at) if at > self.chain.len() => Err(Refused::NoSlot(at)),
            at => Ok(at.unwrap_or(self.chain.len())),
        }
    }

    /// Puts an effect in the chain: at `slot`, or after the others.
    pub(super) fn add_effect(
        &mut self,
        effect: EffectDevice,
        slot: Option<usize>,
    ) -> Result<(), Refused> {
        if self.effect(effect.id()).is_some() {
            return Err(Refused::EffectTwice(effect.id()));
        }
        let at = self.slot_for(slot)?;
        self.chain.insert(at, effect);
        Ok(())
    }

    /// Moves an effect to `slot` of this chain, counted without it, or after the others.
    /// What moved its parameters still does.
    pub(super) fn move_effect(
        &mut self,
        device: EffectId,
        slot: Option<usize>,
    ) -> Result<(), Refused> {
        let from = self.chain.iter().position(|effect| effect.id() == device);
        let from = from.ok_or(Refused::NoEffect(device))?;
        let last = self.chain.len() - 1;
        let to = slot.unwrap_or(last);
        if to > last {
            return Err(Refused::NoSlot(to));
        }
        let effect = self.chain.remove(from);
        self.chain.insert(to, effect);
        Ok(())
    }

    /// Takes an effect out of the chain, with the links that moved its parameters.
    pub(super) fn take_effect(&mut self, device: EffectId) -> Option<EffectDevice> {
        let at = self.chain.iter().position(|effect| effect.id() == device)?;
        let moved = |link: &ModLink| matches!(link.target(), ModTarget::Effect { device: of, .. } if of == device);
        self.links.retain(|link| !moved(link));
        Some(self.chain.remove(at))
    }

    pub(super) fn add_modulator(&mut self, modulator: Modulator) -> Result<(), Refused> {
        if self.modulator(modulator.id()).is_some() {
            return Err(Refused::ModulatorTwice(modulator.id()));
        }
        if self.modulators.len() >= MAX_MODULATORS {
            return Err(Refused::Full(Limit::Modulators));
        }
        self.modulators.push(modulator);
        Ok(())
    }

    /// Takes a modulator away, with the links that ran from it.
    pub(super) fn take_modulator(&mut self, id: ModulatorId) -> Option<Modulator> {
        let at = self.modulators.iter().position(|held| held.id() == id)?;
        self.links.retain(|link| link.from_mod() != id);
        Some(self.modulators.remove(at))
    }

    /// Adds a link from a modulator that is here to something on this strip, or to one
    /// of `sends`, those of the strip's rack. The master has none.
    pub(super) fn add_link(&mut self, link: ModLink, sends: &[RackSend]) -> Result<(), Refused> {
        moves(&link, sends)?;
        self.link_from(link)
    }

    /// Adds a link from a modulator that is here to something on this strip, or to a
    /// send, whichever sends the strip's rack has.
    fn link_from(&mut self, link: ModLink) -> Result<(), Refused> {
        let (id, modulator, target) = (link.id(), link.from_mod(), link.target());
        if self.link(id).is_some() {
            return Err(Refused::LinkTwice(id));
        }
        if self.links.len() >= MAX_MOD_LINKS {
            return Err(Refused::Full(Limit::Links));
        }
        if self.modulator(modulator).is_none() {
            return Err(Refused::LinkFromNothing {
                link: id,
                modulator,
            });
        }
        if !on_strip(&self.chain, target) {
            return Err(Refused::LinkMovesNothing { link: id, target });
        }
        let same = |held: &&ModLink| held.from_mod() == modulator && held.target() == target;
        if let Some(with) = self.links.iter().find(same) {
            return Err(Refused::MovedTwice {
                link: id,
                with: with.id(),
            });
        }
        self.links.push(link);
        Ok(())
    }

    pub(super) fn take_link(&mut self, id: LinkId) -> Option<ModLink> {
        let at = self.links.iter().position(|link| link.id() == id);
        at.map(|at| self.links.remove(at))
    }

    /// Whether every link that moves a send moves one of `sends`, those of the strip's
    /// rack. The master has none.
    pub(super) fn moves_only(&self, sends: &[RackSend]) -> Result<(), Refused> {
        self.links.iter().try_for_each(|link| moves(link, sends))
    }

    /// The send to `target` has ended. The links that moved it end with it.
    pub(super) fn forget_send(&mut self, target: RackId) {
        let moved = ModTarget::Send { target };
        self.links.retain(|link| link.target() != moved);
    }
}

/// Whether the send a link moves, if it moves one, is among `sends`.
fn moves(link: &ModLink, sends: &[RackSend]) -> Result<(), Refused> {
    if among(sends, link.target()) {
        return Ok(());
    }
    Err(Refused::LinkMovesNothing {
        link: link.id(),
        target: link.target(),
    })
}
