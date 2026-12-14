//! Changes to a mixer, as values.
//!
//! Each names one operation of the mixer, or of an instrument, an effect or a modulator
//! it holds, with what the operation is given. Whoever holds an edit can keep it, send
//! it or make it later; [`Mixer::apply`] makes it, and is refused exactly when the
//! operation it names would be.

use super::{
    Duck, EffectDevice, EffectKind, Mixer, MixerName, MixerParam, ModLink, Modulator, Rack,
    Refused, StripRef,
};
use crate::instrument::{self, Instrument};
use cadence_id::{DuckId, EffectId, LaneId, LinkId, ModulatorId, RackId};

/// One change to an effect. What its parameters hold is set through the mixer's
/// addresses.
#[derive(Clone, Debug, PartialEq)]
pub enum EffectEdit {
    Rename(MixerName),
    /// Has the sound pass the effect by, or go through it again.
    Bypass(bool),
    /// Gives the effect other settings of the kind it is.
    Settings(EffectKind),
}

/// One change to a modulator. What its parameters hold is set through the mixer's
/// addresses.
#[derive(Clone, Debug, PartialEq)]
pub enum ModulatorEdit {
    Rename(MixerName),
    /// Has the modulator move nothing, or move what it is linked to again.
    Bypass(bool),
    /// Has the notes of a lane start the modulator over, or has it run free.
    Trigger(Option<LaneId>),
}

/// One change to a mixer.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Adds a rack after the others.
    AddRack(Rack),
    /// Takes a rack out. What fed it by output now goes where it went; sends to it
    /// end, with the links that moved them; ducks pressing on it go.
    RemoveRack(RackId),
    /// Gives a rack something to play notes with, or takes it away.
    SetInstrument {
        rack: RackId,
        instrument: Option<Instrument>,
    },
    /// Changes what a rack plays notes with.
    Instrument {
        rack: RackId,
        edit: instrument::Edit,
    },
    Rename {
        strip: StripRef,
        name: MixerName,
    },
    /// Sends a rack's sound to the master, or to a rack it may feed.
    Output {
        rack: RackId,
        to: StripRef,
    },
    /// Ends the send from one rack to another, with any link that moved it. Raising a
    /// send's amount is what makes one.
    RemoveSend {
        rack: RackId,
        target: RackId,
    },
    /// Puts an effect in a strip's chain: at a slot, or after the others.
    AddEffect {
        strip: StripRef,
        effect: EffectDevice,
        slot: Option<usize>,
    },
    /// Takes an effect out, with the links that moved its parameters.
    RemoveEffect(EffectId),
    /// Moves an effect to a slot of a strip's chain, or after the others. Within its
    /// own chain the slot counts the others, and its links stay. Moved to another
    /// strip, they end.
    MoveEffect {
        effect: EffectId,
        to: StripRef,
        slot: Option<usize>,
    },
    /// Changes one effect.
    Effect {
        effect: EffectId,
        edit: EffectEdit,
    },
    AddModulator {
        strip: StripRef,
        modulator: Modulator,
    },
    /// Takes a modulator out, with the links that ran from it.
    RemoveModulator {
        strip: StripRef,
        modulator: ModulatorId,
    },
    /// Changes one modulator of a strip.
    Modulator {
        strip: StripRef,
        modulator: ModulatorId,
        edit: ModulatorEdit,
    },
    /// Has a modulator of a strip move something on that strip, or a send its rack
    /// holds.
    AddLink {
        strip: StripRef,
        link: ModLink,
    },
    RemoveLink {
        strip: StripRef,
        link: LinkId,
    },
    /// Adds a duck, or puts it in place of the one with its identity.
    PutDuck(Duck),
    RemoveDuck(DuckId),
    /// Sets the parameter at an address to a value its specification accepts. Raising
    /// a send that was never raised makes it.
    Set {
        param: MixerParam,
        value: f32,
    },
}

impl Mixer {
    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::AddRack(rack) => self.add_rack(rack)?,
            Edit::RemoveRack(rack) => drop(self.remove_rack(rack)?),
            Edit::SetInstrument { rack, instrument } => {
                drop(self.set_instrument(rack, instrument)?);
            }
            Edit::Instrument { rack, edit } => {
                if self.rack(rack).is_none() {
                    return Err(Refused::NoRack(rack));
                }
                let instrument = self.instrument_mut(rack);
                instrument
                    .ok_or(Refused::PlaysNothing(rack))?
                    .apply(edit)
                    .map_err(|why| Refused::Instrument { rack, why })?;
            }
            Edit::Rename { strip, name } => self.rename(strip, name)?,
            Edit::Output { rack, to } => self.set_output(rack, to)?,
            Edit::RemoveSend { rack, target } => drop(self.remove_send(rack, target)?),
            Edit::AddEffect {
                strip,
                effect,
                slot,
            } => self.add_effect(strip, effect, slot)?,
            Edit::RemoveEffect(effect) => drop(self.remove_effect(effect)?),
            Edit::MoveEffect { effect, to, slot } => self.move_effect(effect, to, slot)?,
            Edit::Effect { effect, edit } => {
                let held = self.effect_mut(effect).ok_or(Refused::NoEffect(effect))?;
                match edit {
                    EffectEdit::Rename(name) => held.rename(name),
                    EffectEdit::Bypass(bypassed) => held.set_bypassed(bypassed),
                    EffectEdit::Settings(settings) => drop(held.replace_settings(settings)?),
                }
            }
            Edit::AddModulator { strip, modulator } => self.add_modulator(strip, modulator)?,
            Edit::RemoveModulator { strip, modulator } => {
                drop(self.remove_modulator(strip, modulator)?);
            }
            Edit::Modulator {
                strip,
                modulator,
                edit,
            } => {
                if let StripRef::Rack(rack) = strip {
                    self.rack(rack).ok_or(Refused::NoRack(rack))?;
                }
                let held = self.modulator_mut(strip, modulator);
                let held = held.ok_or(Refused::NoModulator(modulator))?;
                match edit {
                    ModulatorEdit::Rename(name) => held.rename(name),
                    ModulatorEdit::Bypass(bypassed) => held.set_bypassed(bypassed),
                    ModulatorEdit::Trigger(lane) => held.set_trigger_lane(lane),
                }
            }
            Edit::AddLink { strip, link } => self.add_link(strip, link)?,
            Edit::RemoveLink { strip, link } => drop(self.remove_link(strip, link)?),
            Edit::PutDuck(duck) => self.put_duck(duck)?,
            Edit::RemoveDuck(duck) => drop(self.remove_duck(duck)?),
            Edit::Set { param, value } => self
                .set_param(param, value)
                .map_err(|why| Refused::Param { param, why })?,
        }
        Ok(())
    }
}
