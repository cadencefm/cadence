//! Every rack of a song as one value, and every change made to it.

use super::{
    Duck, EffectDevice, Limit, MixerName, MixerParam, ModLink, Modulator, Rack, RackSend, Refused,
    Strip, StripRef, MAX_DUCKS, MAX_EFFECT_DEVICES, MAX_INSTRUMENTS, MAX_RACKS,
};
use crate::filter_grooves::GrooveBank;
use crate::instrument::Instrument;
use crate::param::ParamError;
use crate::sample::ModuleSampleKey;
use cadence_id::{DuckId, EffectId, LaneId, LinkId, ModulatorId, NodeId, RackId};
use cadence_notation::spec::Spec;

/// The racks of a song, the master strip they all end in, and the ducks between them.
///
/// It holds at most [`MAX_RACKS`] racks, no two with one identity, at most
/// [`MAX_INSTRUMENTS`] of them with an instrument. Every rack feeds racks that are
/// here, and nothing feeds what feeds it. Its strips hold at most
/// [`MAX_EFFECT_DEVICES`] effects between them, no two with one identity. It holds at
/// most [`MAX_DUCKS`] ducks, no two with one identity, each pressing on a strip that
/// is here.
///
/// Every change keeps all of this or is refused, and a refused change changes
/// nothing. Each rule is stated once, where the operation it guards asks it, and
/// making a mixer of parts asks them all.
///
/// An effect or a modulator it holds is changed through the mixer, and never lent out
/// to be replaced by another:
///
/// ```compile_fail
/// use cadence_id::EffectId;
/// use cadence_sound::mixer::Mixer;
/// let mut mixer = Mixer::default();
/// let _ = mixer.effect_mut(EffectId::FIRST);
/// ```
///
/// ```compile_fail
/// use cadence_id::ModulatorId;
/// use cadence_sound::mixer::{Mixer, StripRef};
/// let mut mixer = Mixer::default();
/// let _ = mixer.modulator_mut(StripRef::Master, ModulatorId::FIRST);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Mixer {
    racks: Vec<Rack>,
    master: Strip,
    ducks: Vec<Duck>,
}

impl Default for Mixer {
    /// A master and nothing feeding it.
    fn default() -> Self {
        Self {
            racks: Vec::new(),
            master: Strip::master(),
            ducks: Vec::new(),
        }
    }
}

impl Mixer {
    /// A mixer of these parts, when they are one.
    pub fn new(master: Strip, racks: Vec<Rack>, ducks: Vec<Duck>) -> Result<Self, Refused> {
        master.moves_only(&[])?;
        let mut mixer = Self {
            racks: Vec::new(),
            master,
            ducks: Vec::new(),
        };
        for rack in racks {
            mixer.takes_rack(&rack)?;
            mixer.racks.push(rack);
        }
        let mut racks = mixer.racks.iter();
        racks.try_for_each(|rack| mixer.routed(rack))?;
        for duck in ducks {
            if mixer.duck(duck.id()).is_some() {
                return Err(Refused::DuckTwice(duck.id()));
            }
            mixer.put_duck(duck)?;
        }
        Ok(mixer)
    }

    /// The strip in front of the output.
    pub fn master(&self) -> &Strip {
        &self.master
    }

    /// The racks, in their order.
    pub fn racks(&self) -> &[Rack] {
        &self.racks
    }

    /// Each sampler that names a file, with the file it names: the samples the song is
    /// played with, wherever they are kept.
    pub fn sampled(&self) -> impl Iterator<Item = (ModuleSampleKey, &str)> + '_ {
        self.racks.iter().flat_map(|rack| {
            let samplers = rack.instrument().into_iter();
            let samplers = samplers.flat_map(Instrument::samplers);
            samplers.filter_map(move |(zone, _, module, sampler)| {
                let sampler_key = ModuleSampleKey {
                    rack: rack.id(),
                    zone,
                    module,
                };
                Some((sampler_key, sampler.path.as_deref()?))
            })
        })
    }

    pub fn ducks(&self) -> &[Duck] {
        &self.ducks
    }

    pub fn rack(&self, id: RackId) -> Option<&Rack> {
        self.racks.iter().find(|rack| rack.id() == id)
    }

    pub fn strip(&self, strip: StripRef) -> Option<&Strip> {
        match strip {
            StripRef::Master => Some(&self.master),
            StripRef::Rack(id) => self.rack(id).map(Rack::strip),
        }
    }

    /// The instrument of a rack that has one.
    pub fn instrument(&self, rack: RackId) -> Option<&Instrument> {
        self.rack(rack)?.instrument()
    }

    /// An effect by its ID, with the strip whose chain holds it.
    pub fn effect(&self, device: EffectId) -> Option<(StripRef, &EffectDevice)> {
        self.strips()
            .find_map(|(at, strip)| Some((at, strip.effect(device)?)))
    }

    pub fn duck(&self, id: DuckId) -> Option<&Duck> {
        self.ducks.iter().find(|duck| duck.id() == id)
    }

    /// An identity no rack here has yet, unless there are none left.
    pub fn next_rack_id(&self) -> Option<RackId> {
        RackId::after(self.racks.iter().map(Rack::id))
    }

    /// An identity no effect here has yet, on any strip, unless there are none left.
    pub fn next_effect_id(&self) -> Option<EffectId> {
        let chains = self.strips().flat_map(|(_, strip)| strip.chain());
        EffectId::after(chains.map(EffectDevice::id))
    }

    /// An identity no duck here has yet, unless there are none left.
    pub fn next_duck_id(&self) -> Option<DuckId> {
        DuckId::after(self.ducks.iter().map(Duck::id))
    }

    /// Every strip with its name, the master last.
    pub fn strips(&self) -> impl Iterator<Item = (StripRef, &Strip)> {
        let racks = self.racks.iter();
        let racks = racks.map(|rack| (rack.strip_ref(), rack.strip()));
        racks.chain(std::iter::once((StripRef::Master, &self.master)))
    }

    fn rack_mut(&mut self, id: RackId) -> Option<&mut Rack> {
        self.racks.iter_mut().find(|rack| rack.id() == id)
    }

    fn strip_mut(&mut self, strip: StripRef) -> Option<&mut Strip> {
        match strip {
            StripRef::Master => Some(&mut self.master),
            StripRef::Rack(id) => self.rack_mut(id).map(Rack::strip_mut),
        }
    }

    fn rack_in(&mut self, rack: RackId) -> Result<&mut Rack, Refused> {
        self.rack_mut(rack).ok_or(Refused::NoRack(rack))
    }

    fn strip_in(&mut self, strip: StripRef) -> Result<&mut Strip, Refused> {
        match strip {
            StripRef::Master => Ok(&mut self.master),
            StripRef::Rack(id) => self.rack_in(id).map(Rack::strip_mut),
        }
    }

    /// Whether `rack` may join the racks here, leaving aside what it feeds, which
    /// [`Self::routed`] answers.
    fn takes_rack(&self, rack: &Rack) -> Result<(), Refused> {
        if self.rack(rack.id()).is_some() {
            return Err(Refused::RackTwice(rack.id()));
        }
        if self.racks.len() >= MAX_RACKS {
            return Err(Refused::Full(Limit::Racks));
        }
        if rack.instrument().is_some() {
            self.takes_instrument()?;
        }
        self.takes_effects(rack.strip().chain())
    }

    /// Whether one more rack here may have an instrument.
    fn takes_instrument(&self) -> Result<(), Refused> {
        let playing = |rack: &&Rack| rack.instrument().is_some();
        if self.racks.iter().filter(playing).count() >= MAX_INSTRUMENTS {
            return Err(Refused::Full(Limit::Instruments));
        }
        Ok(())
    }

    /// Whether `effects` may go on a strip here: none has an identity that is taken,
    /// and the strips have room for them between them.
    fn takes_effects(&self, effects: &[EffectDevice]) -> Result<(), Refused> {
        if let Some(taken) = effects.iter().find(|e| self.effect(e.id()).is_some()) {
            return Err(Refused::EffectTwice(taken.id()));
        }
        let held: usize = self.strips().map(|(_, strip)| strip.chain().len()).sum();
        if held + effects.len() > MAX_EFFECT_DEVICES {
            return Err(Refused::Full(Limit::Effects));
        }
        Ok(())
    }

    /// Adds a rack after the others. What it feeds is here already.
    pub fn add_rack(&mut self, rack: Rack) -> Result<(), Refused> {
        self.takes_rack(&rack)?;
        self.routed(&rack)?;
        self.racks.push(rack);
        Ok(())
    }

    /// Takes a rack out. What fed it by output now goes where it went; sends to it
    /// end, with the links that moved them; ducks pressing on it go.
    pub fn remove_rack(&mut self, id: RackId) -> Result<Rack, Refused> {
        let at = self.racks.iter().position(|rack| rack.id() == id);
        let removed = self.racks.remove(at.ok_or(Refused::NoRack(id))?);
        for rack in &mut self.racks {
            rack.forget_rack(id, removed.output());
        }
        self.ducks
            .retain(|duck| duck.target() != StripRef::Rack(id));
        Ok(removed)
    }

    /// Gives a rack something to play notes with, or takes it away. Returns what it
    /// had.
    pub fn set_instrument(
        &mut self,
        rack: RackId,
        instrument: Option<Instrument>,
    ) -> Result<Option<Instrument>, Refused> {
        let held = self.rack(rack).ok_or(Refused::NoRack(rack))?.instrument();
        if held.is_none() && instrument.is_some() {
            self.takes_instrument()?;
        }
        Ok(self.rack_in(rack)?.set_instrument(instrument))
    }

    /// A rack's instrument, to change. An instrument keeps itself whole.
    pub fn instrument_mut(&mut self, rack: RackId) -> Option<&mut Instrument> {
        self.rack_mut(rack)?.instrument_mut()
    }

    /// An effect, to rename, bypass or set. It stays the effect and the kind it is,
    /// which is all the mixer asks of it. It is lent within the mixer alone, since a
    /// holder of the reference could put another effect in its place.
    pub(super) fn effect_mut(&mut self, device: EffectId) -> Option<&mut EffectDevice> {
        let racks = self.racks.iter_mut().map(Rack::strip_mut);
        let mut strips = racks.chain(std::iter::once(&mut self.master));
        strips.find_map(|strip| strip.effect_mut(device))
    }

    /// A modulator on a strip, to rename, bypass, set or have a lane start over. It is
    /// lent within the mixer alone, as an effect is.
    pub(super) fn modulator_mut(
        &mut self,
        strip: StripRef,
        id: ModulatorId,
    ) -> Option<&mut Modulator> {
        self.strip_mut(strip)?.modulator_mut(id)
    }

    pub fn rename(&mut self, strip: StripRef, name: MixerName) -> Result<(), Refused> {
        self.strip_in(strip)?.rename(name);
        Ok(())
    }

    /// Sends a rack's sound to the master, or to a rack it
    /// [may feed](Self::may_feed_any).
    pub fn set_output(&mut self, rack: RackId, output: StripRef) -> Result<(), Refused> {
        if self.rack(rack).is_none() {
            return Err(Refused::NoRack(rack));
        }
        if let StripRef::Rack(to) = output {
            self.feeding(rack, to)?;
        }
        self.rack_in(rack)?.route(output)
    }

    /// Ends the send from `rack` to `target`, with any modulation link that moved it.
    pub fn remove_send(&mut self, rack: RackId, target: RackId) -> Result<RackSend, Refused> {
        let dropped = self.rack_in(rack)?.drop_send(target);
        dropped.ok_or(Refused::NoSend { rack, target })
    }

    /// Puts an effect in a strip's chain: at `slot`, or after the others.
    pub fn add_effect(
        &mut self,
        strip: StripRef,
        device: EffectDevice,
        slot: Option<usize>,
    ) -> Result<(), Refused> {
        self.takes_effects(std::slice::from_ref(&device))?;
        self.strip_in(strip)?.add_effect(device, slot)
    }

    /// Takes an effect out, with the links that moved its parameters.
    pub fn remove_effect(&mut self, device: EffectId) -> Result<EffectDevice, Refused> {
        let absent = Refused::NoEffect(device);
        let (holder, _) = self.effect(device).ok_or(absent)?;
        let taken = self.strip_in(holder)?.take_effect(device);
        taken.ok_or(absent)
    }

    /// Moves an effect to `slot` of a strip's chain, or after the others. Within its
    /// own chain, `slot` counts the others. Moved to another strip, the links that
    /// moved its parameters stay with the strip it leaves, and end.
    pub fn move_effect(
        &mut self,
        device: EffectId,
        strip: StripRef,
        slot: Option<usize>,
    ) -> Result<(), Refused> {
        let absent = Refused::NoEffect(device);
        let (holder, _) = self.effect(device).ok_or(absent)?;
        if holder == strip {
            return self.strip_in(strip)?.move_effect(device, slot);
        }
        let at = self.strip_in(strip)?.slot_for(slot)?;
        let effect = self.strip_in(holder)?.take_effect(device).ok_or(absent)?;
        // The chain has room at `at` and no effect by this identity: both were asked.
        self.strip_in(strip)?.add_effect(effect, Some(at))
    }

    pub fn add_modulator(&mut self, strip: StripRef, modulator: Modulator) -> Result<(), Refused> {
        self.strip_in(strip)?.add_modulator(modulator)
    }

    /// Takes a modulator out, with the links that ran from it.
    pub fn remove_modulator(
        &mut self,
        strip: StripRef,
        id: ModulatorId,
    ) -> Result<Modulator, Refused> {
        let taken = self.strip_in(strip)?.take_modulator(id);
        taken.ok_or(Refused::NoModulator(id))
    }

    /// Has a modulator of a strip move something on that strip, or a send its rack
    /// holds. The master holds none.
    pub fn add_link(&mut self, strip: StripRef, link: ModLink) -> Result<(), Refused> {
        match strip {
            StripRef::Rack(id) => self.rack_in(id)?.add_link(link),
            StripRef::Master => self.master.add_link(link, &[]),
        }
    }

    pub fn remove_link(&mut self, strip: StripRef, id: LinkId) -> Result<ModLink, Refused> {
        let taken = self.strip_in(strip)?.take_link(id);
        taken.ok_or(Refused::NoLink(id))
    }

    /// Adds a duck, or puts one in place of the duck with its identity.
    pub fn put_duck(&mut self, duck: Duck) -> Result<(), Refused> {
        if let Some(rack) = duck.target().rack().filter(|&id| self.rack(id).is_none()) {
            let duck = duck.id();
            return Err(Refused::DuckOnNothing { duck, rack });
        }
        match self.ducks.iter().position(|held| held.id() == duck.id()) {
            Some(at) => self.ducks[at] = duck,
            None if self.ducks.len() >= MAX_DUCKS => return Err(Refused::Full(Limit::Ducks)),
            None => self.ducks.push(duck),
        }
        Ok(())
    }

    pub fn remove_duck(&mut self, id: DuckId) -> Result<Duck, Refused> {
        let at = self.ducks.iter().position(|duck| duck.id() == id);
        Ok(self.ducks.remove(at.ok_or(Refused::NoDuck(id))?))
    }

    fn strips_mut(&mut self) -> impl Iterator<Item = &mut Strip> {
        let racks = self.racks.iter_mut().map(Rack::strip_mut);
        racks.chain(std::iter::once(&mut self.master))
    }

    /// Every lane of the song the mixer names, once for each naming: the lane whose
    /// notes drive each duck, and the lane each modulator starts over at.
    pub fn lanes(&self) -> impl Iterator<Item = LaneId> + '_ {
        let ducked = self.ducks.iter().map(Duck::source_lane);
        let modulators = self.strips().flat_map(|(_, strip)| strip.modulators());
        ducked.chain(modulators.filter_map(Modulator::trigger_lane))
    }

    /// A lane is gone from the song. The ducks its notes drove go with it, and the
    /// modulators it started over are started by any note arriving at their strip. The
    /// mixer does not hold the song's lanes, so whatever removes a lane calls this.
    pub fn forget_lane(&mut self, lane: LaneId) {
        self.ducks.retain(|duck| duck.source_lane() != lane);
        for strip in self.strips_mut() {
            let started = strip.modulators_mut();
            for modulator in started.filter(|held| held.trigger_lane() == Some(lane)) {
                modulator.set_trigger_lane(None);
            }
        }
    }

    /// Each effect driven by a node of the song, with that node.
    pub fn followed(&self) -> impl Iterator<Item = (EffectId, NodeId)> + '_ {
        let devices = self.strips().flat_map(|(_, strip)| strip.chain());
        devices.filter_map(|device| Some((device.id(), device.follows()?)))
    }

    /// A node of the song has another in its place. Every effect that followed `from`
    /// follows `to`.
    pub fn follow_instead(&mut self, from: NodeId, to: NodeId) {
        let devices = self.strips_mut().flat_map(Strip::chain_mut);
        devices.for_each(|device| device.follow_instead(from, to));
    }

    /// The rack a send leaves, when there is a send from it to `target` or there may
    /// be one: the rack has room, and it may feed `target`.
    fn sender(&self, rack: RackId, target: RackId) -> Option<&Rack> {
        let from = self.rack(rack)?;
        let open = from.send(target).is_some()
            || (from.takes_send(target).is_ok() && self.feeding(rack, target).is_ok());
        open.then_some(from)
    }

    /// What the parameter at `param` may be, if there is such a parameter here.
    /// `grooves` names the patterns a filter's groove is chosen from.
    pub fn spec<'a>(&self, param: MixerParam, grooves: &'a GrooveBank) -> Option<Spec<'a>> {
        match param {
            MixerParam::Effect { device, param } => {
                self.effect(device)?.1.kind().tag().spec(param, grooves)
            }
            _ => self.range(param),
        }
    }

    /// The values the parameter at `param` takes, however they are named and wherever
    /// a new one rests.
    fn range(&self, param: MixerParam) -> Option<Spec<'static>> {
        match param {
            MixerParam::Strip { strip, param } => self.strip(strip).map(|_| *param.spec()),
            MixerParam::Send { rack, target } => self.sender(rack, target).map(|_| RackSend::LEVEL),
            MixerParam::Effect { device, param } => {
                let held = self.effect(device)?.1.param(param);
                held.map(|_| *param.spec())
            }
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => self.strip(strip)?.modulator(modulator)?.kind().spec(param),
            MixerParam::ModLink { strip, link } => {
                self.strip(strip)?.link(link).map(|_| ModLink::DEPTH)
            }
        }
    }

    /// Whether the parameter at `param` would take `value`.
    pub fn check(&self, param: MixerParam, value: f32) -> Result<(), ParamError> {
        let range = self.range(param).ok_or(ParamError::Absent)?;
        range.check(value)?;
        Ok(())
    }

    /// The value at `param`. A send that has never been raised is silent.
    pub fn param(&self, param: MixerParam) -> Option<f32> {
        match param {
            MixerParam::Strip { strip, param } => Some(self.strip(strip)?.param(param)),
            MixerParam::Send { rack, target } => {
                let from = self.sender(rack, target)?;
                Some(from.send(target).map_or(0.0, RackSend::amount))
            }
            MixerParam::Effect { device, param } => self.effect(device)?.1.param(param),
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => self.strip(strip)?.modulator(modulator)?.kind().param(param),
            MixerParam::ModLink { strip, link } => Some(self.strip(strip)?.link(link)?.amount()),
        }
    }

    /// Whether there is a parameter at `param`.
    pub fn contains(&self, param: MixerParam) -> bool {
        self.param(param).is_some()
    }

    /// Whether what plays the song may move the parameter at `param`: it is here, and
    /// moving it makes nothing. A send that was never raised is not there to move.
    pub fn drivable(&self, param: MixerParam) -> bool {
        match param {
            MixerParam::Send { rack, target } => self
                .rack(rack)
                .is_some_and(|rack| rack.send(target).is_some()),
            _ => self.contains(param),
        }
    }

    /// Sets the parameter at `param` to a value its specification accepts.
    /// Setting a send that was never raised raises it, at whatever level, none included.
    pub fn set_param(&mut self, param: MixerParam, value: f32) -> Result<(), ParamError> {
        const ABSENT: ParamError = ParamError::Absent;
        match param {
            MixerParam::Strip { strip, param } => {
                let strip = self.strip_mut(strip).ok_or(ABSENT)?;
                strip.set_param(param, value)?;
            }
            MixerParam::Send { rack, target } => {
                self.sender(rack, target).ok_or(ABSENT)?;
                RackSend::LEVEL.check(value)?;
                let from = self.rack_mut(rack).ok_or(ABSENT)?;
                let send = from.raise(target).map_err(|_| ABSENT)?;
                send.set_amount(value)?;
            }
            MixerParam::Effect { device, param } => {
                let effect = self.effect_mut(device).ok_or(ABSENT)?;
                effect.set_param(param, value)?;
            }
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => {
                let held = self.modulator_mut(strip, modulator).ok_or(ABSENT)?;
                held.set_param(param, value)?;
            }
            MixerParam::ModLink { strip, link } => {
                let strip = self.strip_mut(strip);
                let link = strip.and_then(|strip| strip.link_mut(link));
                link.ok_or(ABSENT)?.set_amount(value)?;
            }
        }
        Ok(())
    }

    /// Moves the parameter at `param` to a place along its dial, from `0.0` to `1.0`.
    /// Nothing is allocated: a parameter that is not here is left alone, and so is a
    /// send that was never raised.
    pub fn set_position(&mut self, param: MixerParam, position: f32) {
        match param {
            MixerParam::Strip { strip, param } => {
                if let Some(strip) = self.strip_mut(strip) {
                    strip.set_position(param, position);
                }
            }
            MixerParam::Send { rack, target } => {
                if let Some(send) = self.rack_mut(rack).and_then(|rack| rack.send_mut(target)) {
                    send.set_position(position);
                }
            }
            MixerParam::Effect { device, param } => {
                if let Some(effect) = self.effect_mut(device) {
                    effect.set_position(param, position);
                }
            }
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => {
                if let Some(modulator) = self.modulator_mut(strip, modulator) {
                    modulator.set_position(param, position);
                }
            }
            MixerParam::ModLink { strip, link } => {
                if let Some(link) = self.strip_mut(strip).and_then(|strip| strip.link_mut(link)) {
                    link.set_position(position);
                }
            }
        }
    }
}
