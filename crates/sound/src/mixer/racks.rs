//! Every Sound Rack of a song as one value.

use super::validate;
use super::{
    Duck, EffectDevice, MixerAutomation, MixerParam, OutStrip, Rack, RackModLink, RackRef,
    RackRole, RackSend,
};
use crate::filter_patterns::FilterGrooveCatalog;
use crate::param::ParamError;
use crate::rack::RackPatch;
use anyhow::{ensure, Result};
use cadence_notation::spec::Spec;

/// The racks of a song and how they feed one another: the voice, bus and
/// return racks, the master they all end in, and the ducks between them.
///
/// It is whole when made, and stays whole through its own operations: every
/// rack plays a role its routing allows, no bus feeds itself through others,
/// every send arrives at a return, every duck presses on a rack that is here.
#[derive(Clone, Debug, PartialEq)]
pub struct Mixer {
    master: Rack,
    racks: Vec<Rack>,
    ducks: Vec<Duck>,
}

impl Default for Mixer {
    /// A master and nothing feeding it.
    fn default() -> Self {
        Self {
            master: Rack::master(),
            racks: Vec::new(),
            ducks: Vec::new(),
        }
    }
}

impl Mixer {
    pub fn new(master: Rack, racks: Vec<Rack>, ducks: Vec<Duck>) -> Result<Self> {
        let mixer = Self {
            master,
            racks,
            ducks,
        };
        validate::whole(&mixer)?;
        Ok(mixer)
    }

    pub fn master(&self) -> &Rack {
        &self.master
    }

    /// The voice, bus and return racks, in their order.
    pub fn racks(&self) -> &[Rack] {
        &self.racks
    }

    pub fn ducks(&self) -> &[Duck] {
        &self.ducks
    }

    pub fn rack(&self, rack: RackRef) -> Option<&Rack> {
        match rack {
            RackRef::Master => Some(&self.master),
            RackRef::Rack(id) => self.racks.iter().find(|rack| rack.id == id),
        }
    }

    /// The rack itself, for changes that concern it alone: its name, its
    /// chain, its modulators. Where it sends its sound is the mixer's to
    /// change, since that depends on the racks around it.
    pub fn rack_mut(&mut self, rack: RackRef) -> Option<&mut Rack> {
        match rack {
            RackRef::Master => Some(&mut self.master),
            RackRef::Rack(id) => self.racks.iter_mut().find(|rack| rack.id == id),
        }
    }

    pub fn voice_racks(&self) -> impl Iterator<Item = &Rack> {
        self.racks.iter().filter(|rack| rack.is_voice())
    }

    /// The patch of the voice rack with this id.
    pub fn voice_patch(&self, rack: u64) -> Option<&RackPatch> {
        self.rack(RackRef::Rack(rack))?.voice_patch()
    }

    pub fn voice_patch_mut(&mut self, rack: u64) -> Option<&mut RackPatch> {
        self.rack_mut(RackRef::Rack(rack))?.voice_patch_mut()
    }

    pub fn out(&self, rack: RackRef) -> Option<&OutStrip> {
        self.rack(rack).map(Rack::out)
    }

    /// Every rack, the master last.
    fn all(&self) -> impl Iterator<Item = &Rack> {
        self.racks.iter().chain(std::iter::once(&self.master))
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Rack> {
        self.racks
            .iter_mut()
            .chain(std::iter::once(&mut self.master))
    }

    /// An effect by its id, with the rack whose chain holds it.
    pub fn effect(&self, device: u64) -> Option<(RackRef, &EffectDevice)> {
        self.all().find_map(|rack| {
            let effect = rack.chain.iter().find(|effect| effect.id == device)?;
            Some((rack.rack_ref(), effect))
        })
    }

    pub fn effect_mut(&mut self, device: u64) -> Option<&mut EffectDevice> {
        self.all_mut()
            .flat_map(|rack| rack.chain.iter_mut())
            .find(|effect| effect.id == device)
    }

    pub fn duck(&self, id: u64) -> Option<&Duck> {
        self.ducks.iter().find(|duck| duck.id() == id)
    }

    /// The rack a send leaves, when it is one that may send and the send
    /// would arrive at a return.
    fn sender(&self, rack: RackRef, target: u64) -> Option<&Rack> {
        let from = self.rack(rack)?;
        let to = self.rack(RackRef::Rack(target))?;
        (from.role().can_send() && to.role() == RackRole::Return).then_some(from)
    }

    /// What the parameter at `param` may be, if there is such a parameter
    /// here. `grooves` names the patterns a filter's groove is chosen from.
    pub fn spec<'a>(
        &self,
        param: MixerParam,
        grooves: &'a FilterGrooveCatalog,
    ) -> Option<Spec<'a>> {
        match param {
            MixerParam::Out { rack, param } => self.rack(rack).map(|_| param.spec()),
            MixerParam::Send { rack, target } => self.sender(rack, target).map(|_| RackSend::LEVEL),
            MixerParam::Effect { device, param } => {
                self.effect(device)?.1.kind.tag().spec(param, grooves)
            }
            MixerParam::RackMod {
                rack,
                modulator,
                param,
            } => self.rack(rack)?.modulator(modulator)?.kind.spec(param),
            MixerParam::RackModLink { rack, link } => {
                self.rack(rack)?.mod_link(link).map(|_| RackModLink::DEPTH)
            }
        }
    }

    /// The value at `param`. A send that has never been raised is silent.
    pub fn param(&self, param: MixerParam) -> Option<f32> {
        match param {
            MixerParam::Out { rack, param } => Some(self.rack(rack)?.out().param(param)),
            MixerParam::Send { rack, target } => {
                let from = self.sender(rack, target)?;
                Some(from.out().send_amount(target).unwrap_or(0.0))
            }
            MixerParam::Effect { device, param } => self.effect(device)?.1.kind.param(param),
            MixerParam::RackMod {
                rack,
                modulator,
                param,
            } => self.rack(rack)?.modulator(modulator)?.kind.param(param),
            MixerParam::RackModLink { rack, link } => {
                Some(self.rack(rack)?.mod_link(link)?.amount())
            }
        }
    }

    /// Whether there is a parameter at `param`.
    pub fn contains(&self, param: MixerParam) -> bool {
        self.param(param).is_some()
    }

    /// Sets the parameter at `param` to a value its specification accepts.
    /// Raising a send that was never raised makes it.
    pub fn set_param(&mut self, param: MixerParam, value: f32) -> Result<(), ParamError> {
        match param {
            MixerParam::Out { rack, param } => self
                .rack_mut(rack)
                .ok_or(ParamError::Absent)?
                .set_out_param(param, value)?,
            MixerParam::Send { rack, target } => {
                self.sender(rack, target).ok_or(ParamError::Absent)?;
                RackSend::LEVEL.check(value)?;
                self.rack_mut(rack)
                    .ok_or(ParamError::Absent)?
                    .send_or_silent(target)
                    .set_amount(value)?;
            }
            MixerParam::Effect { device, param } => self
                .effect_mut(device)
                .ok_or(ParamError::Absent)?
                .kind
                .set_param(param, value)?,
            MixerParam::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_mut(rack)
                .and_then(|rack| rack.modulator_mut(modulator))
                .ok_or(ParamError::Absent)?
                .kind
                .set_param(param, value)?,
            MixerParam::RackModLink { rack, link } => self
                .rack_mut(rack)
                .and_then(|rack| rack.mod_link_mut(link))
                .ok_or(ParamError::Absent)?
                .set_amount(value)?,
        }
        Ok(())
    }

    /// Moves the parameter at `param` to a place along its dial, from `0.0`
    /// to `1.0`. Nothing is allocated: a parameter that is not here is left
    /// alone, and so is a send that was never raised.
    pub fn set_position(&mut self, param: MixerParam, position: f32) {
        match param {
            MixerParam::Out { rack, param } => {
                if let Some(rack) = self.rack_mut(rack) {
                    rack.set_out_position(param, position);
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
            MixerParam::RackMod {
                rack,
                modulator,
                param,
            } => {
                if let Some(modulator) = self
                    .rack_mut(rack)
                    .and_then(|rack| rack.modulator_mut(modulator))
                {
                    modulator.kind.set_position(param, position);
                }
            }
            MixerParam::RackModLink { rack, link } => {
                if let Some(link) = self.rack_mut(rack).and_then(|rack| rack.mod_link_mut(link)) {
                    link.set_position(position);
                }
            }
        }
    }

    /// Where the rack with this id may send its sound: the master, and each
    /// bus that would not come back round to it. A voice rack may feed any
    /// bus; a return feeds the master alone.
    pub fn output_targets(&self, rack: u64) -> Vec<RackRef> {
        validate::output_targets(&self.racks, rack)
    }

    /// Sends a rack's sound to one of its [`Self::output_targets`].
    pub fn set_output(&mut self, rack: u64, output: RackRef) -> Result<()> {
        let allowed =
            self.rack(RackRef::Rack(rack)).is_some() && self.output_targets(rack).contains(&output);
        ensure!(
            allowed,
            "{output} is not somewhere rack {rack} may send its sound"
        );
        match self.rack_mut(RackRef::Rack(rack)) {
            Some(rack) => rack.set_output(output),
            None => Ok(()),
        }
    }

    /// Checks automation compiled for this mixer: each lane drives something
    /// that is here, and its points lie in order inside the song.
    pub fn check_automations(
        &self,
        automations: &[MixerAutomation],
        song_steps: u32,
    ) -> Result<()> {
        validate::automations(self, automations, song_steps)
    }
}
