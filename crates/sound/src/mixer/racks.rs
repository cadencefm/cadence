//! Every rack of a song as one value.

use super::validate;
use super::{
    Duck, EffectDevice, MixerAutomation, MixerParam, ModLink, Rack, RackSend, Strip, StripRef,
    MAX_SENDS,
};
use crate::filter_grooves::GrooveBank;
use crate::instrument::Instrument;
use crate::param::ParamError;
use anyhow::Result;
use cadence_id::{DuckId, EffectId, RackId};
use cadence_notation::spec::Spec;

/// The racks of a song, the master strip they all end in, and the ducks between them.
///
/// It is whole when made, and stays whole through its own operations, which are the
/// only way to change it: every rack feeds racks that are here, nothing feeds what
/// feeds it, every effect has an identity of its own, and every duck presses on a strip that
/// is here.
#[derive(Clone, Debug, PartialEq)]
pub struct Mixer {
    pub(super) racks: Vec<Rack>,
    pub(super) master: Strip,
    pub(super) ducks: Vec<Duck>,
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
    pub fn new(master: Strip, racks: Vec<Rack>, ducks: Vec<Duck>) -> Result<Self> {
        let mixer = Self {
            racks,
            master,
            ducks,
        };
        validate::whole(&mixer)?;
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

    pub fn ducks(&self) -> &[Duck] {
        &self.ducks
    }

    pub fn rack(&self, id: RackId) -> Option<&Rack> {
        self.racks.iter().find(|rack| rack.id == id)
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

    /// A rack's instrument, to change. It keeps itself whole.
    pub fn instrument_mut(&mut self, rack: RackId) -> Option<&mut Instrument> {
        self.rack_mut(rack)?.instrument.as_mut()
    }

    /// An effect by its ID, with the strip whose chain holds it.
    pub fn effect(&self, device: EffectId) -> Option<(StripRef, &EffectDevice)> {
        self.strips()
            .find_map(|(at, strip)| Some((at, strip.effect(device)?)))
    }

    pub fn duck(&self, id: DuckId) -> Option<&Duck> {
        self.ducks.iter().find(|duck| duck.id() == id)
    }

    /// Every strip with its name, the master last.
    pub(super) fn strips(&self) -> impl Iterator<Item = (StripRef, &Strip)> {
        let racks = self
            .racks
            .iter()
            .map(|rack| (rack.strip_ref(), &rack.strip));
        racks.chain(std::iter::once((StripRef::Master, &self.master)))
    }

    pub(super) fn rack_mut(&mut self, id: RackId) -> Option<&mut Rack> {
        self.racks.iter_mut().find(|rack| rack.id == id)
    }

    pub(super) fn strip_mut(&mut self, strip: StripRef) -> Option<&mut Strip> {
        match strip {
            StripRef::Master => Some(&mut self.master),
            StripRef::Rack(id) => self.rack_mut(id).map(|rack| &mut rack.strip),
        }
    }

    pub(super) fn effect_mut(&mut self, device: EffectId) -> Option<&mut EffectDevice> {
        let racks = self.racks.iter_mut().map(|rack| &mut rack.strip);
        racks
            .chain(std::iter::once(&mut self.master))
            .find_map(|strip| strip.effect_mut(device))
    }

    /// The rack a send leaves, when there is a send from it to `target` or there may
    /// be one: both racks are here, sending closes no loop, and the rack has room.
    fn sender(&self, rack: RackId, target: RackId) -> Option<&Rack> {
        let from = self.rack(rack)?;
        let open = from.send(target).is_some()
            || (from.sends.len() < MAX_SENDS && self.may_feed(rack, target));
        open.then_some(from)
    }

    /// What the parameter at `param` may be, if there is such a parameter here.
    /// `grooves` names the patterns a filter's groove is chosen from.
    pub fn spec<'a>(&self, param: MixerParam, grooves: &'a GrooveBank) -> Option<Spec<'a>> {
        match param {
            MixerParam::Strip { strip, param } => self.strip(strip).map(|_| param.spec()),
            MixerParam::Send { rack, target } => self.sender(rack, target).map(|_| RackSend::LEVEL),
            MixerParam::Effect { device, param } => {
                self.effect(device)?.1.kind.tag().spec(param, grooves)
            }
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => self.strip(strip)?.modulator(modulator)?.kind.spec(param),
            MixerParam::ModLink { strip, link } => {
                self.strip(strip)?.link(link).map(|_| ModLink::DEPTH)
            }
        }
    }

    /// The values the parameter at `param` takes, however they are named and wherever
    /// a new one rests.
    fn range(&self, param: MixerParam) -> Option<Spec<'static>> {
        match param {
            MixerParam::Strip { strip, param } => self.strip(strip).map(|_| param.spec()),
            MixerParam::Send { rack, target } => self.sender(rack, target).map(|_| RackSend::LEVEL),
            MixerParam::Effect { device, param } => {
                let held = self.effect(device)?.1.kind.param(param);
                held.map(|_| param.spec())
            }
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => self.strip(strip)?.modulator(modulator)?.kind.spec(param),
            MixerParam::ModLink { strip, link } => {
                self.strip(strip)?.link(link).map(|_| ModLink::DEPTH)
            }
        }
    }

    /// Whether the parameter at `param` would take `value`.
    pub fn check(&self, param: MixerParam, value: f32) -> Result<(), ParamError> {
        let range = self.range(param).ok_or(ParamError::Absent)?;
        Ok(range.check(value)?)
    }

    /// The value at `param`. A send that has never been raised is silent.
    pub fn param(&self, param: MixerParam) -> Option<f32> {
        match param {
            MixerParam::Strip { strip, param } => Some(self.strip(strip)?.param(param)),
            MixerParam::Send { rack, target } => {
                let from = self.sender(rack, target)?;
                Some(from.send(target).map_or(0.0, RackSend::amount))
            }
            MixerParam::Effect { device, param } => self.effect(device)?.1.kind.param(param),
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => self.strip(strip)?.modulator(modulator)?.kind.param(param),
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
    /// Raising a send that was never raised makes it.
    pub fn set_param(&mut self, param: MixerParam, value: f32) -> Result<(), ParamError> {
        match param {
            MixerParam::Strip { strip, param } => self
                .strip_mut(strip)
                .ok_or(ParamError::Absent)?
                .set_param(param, value)?,
            MixerParam::Send { rack, target } => {
                self.sender(rack, target).ok_or(ParamError::Absent)?;
                RackSend::LEVEL.check(value)?;
                let from = self.rack_mut(rack).ok_or(ParamError::Absent)?;
                if from.send(target).is_none() {
                    from.sends.push(RackSend::silent(target));
                }
                if let Some(send) = from.send_mut(target) {
                    send.set_amount(value)?;
                }
            }
            MixerParam::Effect { device, param } => self
                .effect_mut(device)
                .ok_or(ParamError::Absent)?
                .kind
                .set_param(param, value)?,
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => self
                .strip_mut(strip)
                .and_then(|strip| strip.modulator_mut(modulator))
                .ok_or(ParamError::Absent)?
                .kind
                .set_param(param, value)?,
            MixerParam::ModLink { strip, link } => self
                .strip_mut(strip)
                .and_then(|strip| strip.link_mut(link))
                .ok_or(ParamError::Absent)?
                .set_amount(value)?,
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
                    effect.kind.set_position(param, position);
                }
            }
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => {
                if let Some(modulator) = self
                    .strip_mut(strip)
                    .and_then(|strip| strip.modulator_mut(modulator))
                {
                    modulator.kind.set_position(param, position);
                }
            }
            MixerParam::ModLink { strip, link } => {
                if let Some(link) = self.strip_mut(strip).and_then(|strip| strip.link_mut(link)) {
                    link.set_position(position);
                }
            }
        }
    }

    /// Checks automation compiled for this mixer: each lane drives something that is
    /// here, and its points lie in order inside the song.
    pub fn check_automations(
        &self,
        automations: &[MixerAutomation],
        song_steps: u32,
    ) -> Result<()> {
        validate::automations(self, automations, song_steps)
    }
}
