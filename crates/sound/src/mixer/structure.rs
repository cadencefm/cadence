//! Putting things into a mixer and taking them out.

use super::validate;
use super::{
    Duck, EffectDevice, EffectKind, Mixer, MixerName, ModLink, Modulator, Rack, Strip, StripRef,
};
use crate::instrument::Instrument;
use anyhow::{ensure, Context, Result};
use cadence_id::{DuckId, EffectId, LaneId, LinkId, ModulatorId, RackId};

impl Mixer {
    /// Makes a change to a copy and keeps it only if the mixer is still whole. What
    /// makes it whole is stated once, in [`validate::whole`], and holds after every
    /// change whatever the change was.
    fn change<T>(&mut self, change: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut next = self.clone();
        let made = change(&mut next)?;
        validate::whole(&next)?;
        *self = next;
        Ok(made)
    }

    fn strip_in(&mut self, strip: StripRef) -> Result<&mut Strip> {
        self.strip_mut(strip)
            .with_context(|| format!("There is no strip {strip}"))
    }

    fn rack_in(&mut self, rack: RackId) -> Result<&mut Rack> {
        self.rack_mut(rack)
            .with_context(|| format!("Rack {rack} does not exist"))
    }

    fn effect_in(&mut self, device: EffectId) -> Result<&mut EffectDevice> {
        self.effect_mut(device)
            .with_context(|| format!("Effect device {device} does not exist"))
    }

    /// Takes an effect out of whichever chain holds it, with the links that moved its
    /// parameters.
    fn take_effect(&mut self, device: EffectId) -> Result<EffectDevice> {
        let holder = self.effect(device).map(|(strip, _)| strip);
        let holder = holder.with_context(|| format!("Effect device {device} does not exist"))?;
        let chain = &mut self.strip_in(holder)?.chain;
        let at = chain.iter().position(|effect| effect.id == device);
        let taken = at.map(|at| chain.remove(at));
        self.prune_links(holder);
        taken.with_context(|| format!("Effect device {device} does not exist"))
    }

    fn insert_effect(
        &mut self,
        strip: StripRef,
        device: EffectDevice,
        index: Option<usize>,
    ) -> Result<()> {
        let chain = &mut self.strip_in(strip)?.chain;
        let at = index.unwrap_or(chain.len());
        ensure!(
            at <= chain.len(),
            "Effect slot {at} is out of range (0..={})",
            chain.len()
        );
        chain.insert(at, device);
        Ok(())
    }

    /// Drops the links of `strip` that have lost their modulator, effect or send.
    fn prune_links(&mut self, strip: StripRef) {
        match strip {
            StripRef::Master => self.master.prune_links(&[]),
            StripRef::Rack(id) => {
                if let Some(rack) = self.rack_mut(id) {
                    rack.strip.prune_links(&rack.sends);
                }
            }
        }
    }

    /// Adds a rack after the others.
    pub fn add_rack(&mut self, rack: Rack) -> Result<()> {
        self.change(|mixer| {
            mixer.racks.push(rack);
            Ok(())
        })
    }

    /// Takes a rack out. What fed it by output now goes where it went; sends to it
    /// end, with the links that moved them; ducks pressing on it go.
    pub fn remove_rack(&mut self, id: RackId) -> Result<Rack> {
        self.change(|mixer| {
            let at = mixer.racks.iter().position(|rack| rack.id == id);
            let at = at.with_context(|| format!("Rack {id} does not exist"))?;
            let removed = mixer.racks.remove(at);
            for rack in &mut mixer.racks {
                if rack.output == StripRef::Rack(id) {
                    rack.output = removed.output;
                }
                rack.sends.retain(|send| send.target() != id);
                rack.strip.prune_links(&rack.sends);
            }
            mixer
                .ducks
                .retain(|duck| duck.target() != StripRef::Rack(id));
            Ok(removed)
        })
    }

    /// Gives a rack something to play notes with, or takes it away. Returns what it
    /// had.
    pub fn set_instrument(
        &mut self,
        rack: RackId,
        instrument: Option<Instrument>,
    ) -> Result<Option<Instrument>> {
        self.change(|mixer| {
            let rack = mixer.rack_in(rack)?;
            Ok(std::mem::replace(&mut rack.instrument, instrument))
        })
    }

    pub fn rename(&mut self, strip: StripRef, name: MixerName) -> Result<()> {
        self.strip_in(strip)?.name = name;
        Ok(())
    }

    /// Puts an effect in a strip's chain: at `index`, or after the others.
    pub fn add_effect(
        &mut self,
        strip: StripRef,
        device: EffectDevice,
        index: Option<usize>,
    ) -> Result<()> {
        self.change(|mixer| mixer.insert_effect(strip, device, index))
    }

    /// Takes an effect out, with the links that moved its parameters.
    pub fn remove_effect(&mut self, device: EffectId) -> Result<EffectDevice> {
        self.change(|mixer| mixer.take_effect(device))
    }

    /// Moves an effect to `slot` of a strip's chain, or after the others. Links that
    /// moved its parameters belong to the strip it leaves, and end.
    pub fn move_effect(
        &mut self,
        device: EffectId,
        strip: StripRef,
        slot: Option<usize>,
    ) -> Result<()> {
        self.change(|mixer| {
            let effect = mixer.take_effect(device)?;
            mixer.insert_effect(strip, effect, slot)
        })
    }

    pub fn rename_effect(&mut self, device: EffectId, name: MixerName) -> Result<()> {
        self.effect_in(device)?.name = name;
        Ok(())
    }

    pub fn set_effect_bypassed(&mut self, device: EffectId, bypassed: bool) -> Result<()> {
        self.effect_in(device)?.bypassed = bypassed;
        Ok(())
    }

    /// Replaces every setting of an effect at once. The effect stays the kind it is.
    pub fn replace_effect_settings(
        &mut self,
        device: EffectId,
        settings: EffectKind,
    ) -> Result<()> {
        settings.check().context("Effect settings")?;
        let effect = self.effect_in(device)?;
        ensure!(
            effect.kind.tag() == settings.tag(),
            "Effect '{}' is a {} and cannot become a {}",
            effect.name,
            effect.kind.label(),
            settings.label()
        );
        effect.kind = settings;
        Ok(())
    }

    pub fn add_modulator(&mut self, strip: StripRef, modulator: Modulator) -> Result<()> {
        self.change(|mixer| {
            mixer.strip_in(strip)?.modulators.push(modulator);
            Ok(())
        })
    }

    /// Takes a modulator out, with the links that ran from it.
    pub fn remove_modulator(&mut self, strip: StripRef, id: ModulatorId) -> Result<Modulator> {
        self.change(|mixer| {
            let modulators = &mut mixer.strip_in(strip)?.modulators;
            let at = modulators.iter().position(|modulator| modulator.id == id);
            let at = at.with_context(|| format!("Modulator {id} does not exist on {strip}"))?;
            let removed = modulators.remove(at);
            mixer.prune_links(strip);
            Ok(removed)
        })
    }

    fn modulator_in(&mut self, strip: StripRef, id: ModulatorId) -> Result<&mut Modulator> {
        self.strip_in(strip)?
            .modulator_mut(id)
            .with_context(|| format!("Modulator {id} does not exist on {strip}"))
    }

    pub fn rename_modulator(
        &mut self,
        strip: StripRef,
        id: ModulatorId,
        name: MixerName,
    ) -> Result<()> {
        self.modulator_in(strip, id)?.name = name;
        Ok(())
    }

    pub fn set_modulator_bypassed(
        &mut self,
        strip: StripRef,
        id: ModulatorId,
        bypassed: bool,
    ) -> Result<()> {
        self.modulator_in(strip, id)?.bypassed = bypassed;
        Ok(())
    }

    /// Names the lane whose notes start a modulator over, or none, for any note
    /// arriving at its strip.
    pub fn set_modulator_trigger(
        &mut self,
        strip: StripRef,
        id: ModulatorId,
        lane: Option<LaneId>,
    ) -> Result<()> {
        self.modulator_in(strip, id)?.trigger_lane = lane;
        Ok(())
    }

    pub fn add_link(&mut self, strip: StripRef, link: ModLink) -> Result<()> {
        self.change(|mixer| {
            mixer.strip_in(strip)?.links.push(link);
            Ok(())
        })
    }

    pub fn remove_link(&mut self, strip: StripRef, id: LinkId) -> Result<ModLink> {
        let links = &mut self.strip_in(strip)?.links;
        let at = links.iter().position(|link| link.id() == id);
        let at = at.with_context(|| format!("Modulation link {id} does not exist on {strip}"))?;
        Ok(links.remove(at))
    }

    /// Adds a duck, or replaces the one with its ID.
    pub fn put_duck(&mut self, duck: Duck) -> Result<()> {
        self.change(|mixer| {
            match mixer.ducks.iter_mut().find(|held| held.id() == duck.id()) {
                Some(held) => *held = duck,
                None => mixer.ducks.push(duck),
            }
            Ok(())
        })
    }

    pub fn remove_duck(&mut self, id: DuckId) -> Result<Duck> {
        let at = self.ducks.iter().position(|duck| duck.id() == id);
        let at = at.with_context(|| format!("Duck {id} does not exist"))?;
        Ok(self.ducks.remove(at))
    }

    /// A lane is gone from the song. The ducks its notes drove go with it, and the
    /// modulators it started over are started by any note arriving at their strip.
    pub fn forget_lane(&mut self, lane: LaneId) {
        self.ducks.retain(|duck| duck.source_lane() != lane);
        let racks = self.racks.iter_mut().map(|rack| &mut rack.strip);
        for strip in racks.chain(std::iter::once(&mut self.master)) {
            for modulator in &mut strip.modulators {
                if modulator.trigger_lane == Some(lane) {
                    modulator.trigger_lane = None;
                }
            }
        }
    }
}
