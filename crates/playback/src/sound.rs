//! What a score is played with: the mixer as it stands, and how every parameter that
//! moves does. Each zone of each instrument carries the order its own graph runs in.

use crate::moving::Moving;
use cadence_dsp::env::CompiledFilterPattern;
use cadence_id::{EffectId, ModuleId, NodeId, RackId, ZoneId};
use cadence_sound::control::{InstrumentParam, MarkerRef, Undrivable};
use cadence_sound::filter_grooves::GrooveSlot;
use cadence_sound::instrument::{FrameControls, FrameValue};
use cadence_sound::mixer::{FilterEffect, Heard, LiveFlags, Mixer, MixerParam, Rack, StripRef};
use std::sync::Arc;

/// A rack's place among the racks of a sound, counted from the first. A sound gives
/// the slot of each of its racks, and a slot is read against the sound that gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(u8);

impl Slot {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Something on one rack of a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OnRack<C> {
    pub rack: Slot,
    pub control: C,
}

/// What of the mixer a lane moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixerTarget {
    Param(MixerParam),
    /// A strip's level shaped from nothing to all of what its fader gives. Only a
    /// compiled sound has it: a strip's gain driven directly rides this, and leaves the
    /// fader where it is.
    GainScale(StripRef),
}

impl From<MixerParam> for MixerTarget {
    fn from(param: MixerParam) -> Self {
        Self::Param(param)
    }
}

/// One thing moving over the steps of a score.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane<At, T = f32> {
    pub at: At,
    pub moving: Moving<T>,
}

/// Why a sound does not take a lane or a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undriven {
    /// The sound has no such rack.
    NoRack(RackId),
    /// The rack's instrument does not take it while a voice sounds.
    Control(Undrivable),
    /// Nothing in the mixer takes it while the song plays.
    Mixer,
    /// It is driven already.
    Twice,
    /// The lane is written over a different number of steps than the sound.
    Steps { lane: usize, sound: usize },
}

impl From<Undrivable> for Undriven {
    fn from(why: Undrivable) -> Self {
        Self::Control(why)
    }
}

/// What a score is played with.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    mixer: Mixer,
    flags: LiveFlags,
    /// What of the mixer is heard under the flags.
    heard: Heard,
    /// How many steps every lane is written over.
    steps: usize,
    params: Vec<Lane<OnRack<InstrumentParam>>>,
    /// In the order of rack, zone and sampler, so one sampler's markers lie together.
    markers: Vec<Lane<OnRack<MarkerRef>, FrameValue>>,
    mixed: Vec<Lane<MixerTarget>>,
    /// The pattern each effect that follows a node is triggered by: one for every such
    /// effect of the mixer, and for no other.
    triggers: Vec<(EffectId, CompiledFilterPattern)>,
    grooves: Arc<[CompiledFilterPattern]>,
}

impl Sound {
    /// A mixer as it stands, with nothing moving, for a score of so many steps. Each
    /// effect of the mixer that follows a node is triggered by the pattern `follow`
    /// gives for the node, asked once for each node however many effects follow it,
    /// and a pattern `follow` cannot give refuses the sound.
    pub fn new<E>(
        mixer: Mixer,
        flags: LiveFlags,
        grooves: Arc<[CompiledFilterPattern]>,
        steps: usize,
        mut follow: impl FnMut(NodeId) -> Result<CompiledFilterPattern, E>,
    ) -> Result<Self, E> {
        let mut made: Vec<(NodeId, CompiledFilterPattern)> = Vec::new();
        let mut triggers = Vec::new();
        for (effect, node) in mixer.followed() {
            let known = made.iter().find(|(made, _)| *made == node);
            let pattern = match known {
                Some(&(_, pattern)) => pattern,
                None => {
                    let pattern = follow(node)?;
                    made.push((node, pattern));
                    pattern
                }
            };
            triggers.push((effect, pattern));
        }
        Ok(Self {
            heard: mixer.heard(&flags),
            mixer,
            flags,
            steps,
            params: Vec::new(),
            markers: Vec::new(),
            mixed: Vec::new(),
            triggers,
            grooves,
        })
    }

    pub const fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    pub const fn flags(&self) -> &LiveFlags {
        &self.flags
    }

    /// What of the mixer is heard while racks are muted and soloed as the flags say.
    pub const fn heard(&self) -> &Heard {
        &self.heard
    }

    /// How many steps every lane is written over.
    pub const fn steps(&self) -> usize {
        self.steps
    }

    /// Where a rack is among the racks.
    pub fn slot_of(&self, rack: RackId) -> Option<Slot> {
        let racks = self.mixer.racks();
        let index = racks.iter().position(|held| held.id() == rack)?;
        // A mixer holds fewer racks than a `u8` counts.
        Some(Slot(index as u8))
    }

    /// The rack in a slot this sound gave.
    pub fn rack(&self, slot: Slot) -> Option<&Rack> {
        self.mixer.racks().get(slot.index())
    }

    /// The parameters of instruments that move.
    pub fn params(&self) -> &[Lane<OnRack<InstrumentParam>>] {
        &self.params
    }

    /// What drives each marker of each sampler of one zone at a position, sampler by
    /// sampler. All of a sampler's markers are read before either end of a pair moves.
    pub fn markers(
        &self,
        rack: Slot,
        zone: ZoneId,
        position: f64,
    ) -> impl Iterator<Item = (ModuleId, FrameControls)> + '_ {
        let sampler = |lane: &Lane<OnRack<MarkerRef>, FrameValue>| {
            (lane.at.rack, lane.at.control.zone, lane.at.control.module)
        };
        let first = self
            .markers
            .partition_point(|lane| (lane.at.rack, lane.at.control.zone) < (rack, zone));
        let after = self.markers.get(first..).unwrap_or(&[]);
        let count = after
            .iter()
            .take_while(move |lane| (lane.at.rack, lane.at.control.zone) == (rack, zone))
            .count();
        let zone_lanes = after.get(..count).unwrap_or(&[]);
        zone_lanes
            .chunk_by(move |a, b| sampler(a) == sampler(b))
            .filter_map(move |lanes| {
                let module = lanes.first()?.at.control.module;
                let read = |lane: &Lane<OnRack<MarkerRef>, FrameValue>| {
                    (lane.at.control.marker, lane.moving.at(position))
                };
                Some((module, lanes.iter().map(read).collect()))
            })
    }

    /// The sampler markers that move.
    pub fn marker_lanes(&self) -> &[Lane<OnRack<MarkerRef>, FrameValue>] {
        &self.markers
    }

    /// The parameters of the mixer that move.
    pub fn mixed(&self) -> &[Lane<MixerTarget>] {
        &self.mixed
    }

    /// How one thing in the mixer moves, when it does.
    pub fn moving(&self, target: impl Into<MixerTarget>) -> Option<&Moving> {
        let target = target.into();
        let lane = self.mixed.iter().find(|lane| lane.at == target)?;
        Some(&lane.moving)
    }

    /// The pattern an effect that follows a node is triggered by. Nothing for an effect
    /// that follows none.
    fn trigger(&self, effect: EffectId) -> Option<CompiledFilterPattern> {
        let mut triggers = self.triggers.iter();
        triggers.find_map(|&(id, pattern)| (id == effect).then_some(pattern))
    }

    /// The pattern a filter of the mixer is triggered by: the one the node it follows
    /// makes, or the one in its slot of the groove bank when it follows none.
    pub fn pattern(&self, effect: EffectId, filter: &FilterEffect) -> CompiledFilterPattern {
        match self.trigger(effect) {
            Some(pattern) => pattern,
            None => self.groove(filter.env_pattern),
        }
    }

    /// The pattern a slot of the groove bank plays. An empty slot plays the neutral one.
    fn groove(&self, slot: GrooveSlot) -> CompiledFilterPattern {
        CompiledFilterPattern::from_bank(&self.grooves, slot.get())
    }

    fn fits<T: crate::moving::Ramp>(&self, moving: &Moving<T>) -> Result<(), Undriven> {
        if moving.steps() == self.steps {
            Ok(())
        } else {
            Err(Undriven::Steps {
                lane: moving.steps(),
                sound: self.steps,
            })
        }
    }

    /// Has a parameter of a rack's instrument move.
    pub fn drive(
        &mut self,
        rack: RackId,
        param: InstrumentParam,
        moving: Moving,
    ) -> Result<(), Undriven> {
        let slot = self.slot_of(rack).ok_or(Undriven::NoRack(rack))?;
        self.rack(slot)
            .ok_or(Undriven::NoRack(rack))?
            .drivable(param.into())?;
        self.fits(&moving)?;
        let at = OnRack {
            rack: slot,
            control: param,
        };
        if self.params.iter().any(|lane| lane.at == at) {
            return Err(Undriven::Twice);
        }
        self.params.push(Lane { at, moving });
        Ok(())
    }

    /// Has a marker of a sampler on a rack move.
    pub fn drive_marker(
        &mut self,
        rack: RackId,
        marker: MarkerRef,
        moving: Moving<FrameValue>,
    ) -> Result<(), Undriven> {
        let slot = self.slot_of(rack).ok_or(Undriven::NoRack(rack))?;
        self.rack(slot)
            .ok_or(Undriven::NoRack(rack))?
            .drivable(marker.into())?;
        self.fits(&moving)?;
        let key = |at: &OnRack<MarkerRef>| (at.rack, at.control.zone, at.control.module);
        let at = OnRack {
            rack: slot,
            control: marker,
        };
        if self.markers.iter().any(|lane| lane.at == at) {
            return Err(Undriven::Twice);
        }
        let after = self
            .markers
            .partition_point(|lane| key(&lane.at) <= key(&at));
        self.markers.insert(after, Lane { at, moving });
        Ok(())
    }

    /// Has something in the mixer move.
    pub fn drive_mixer(
        &mut self,
        target: impl Into<MixerTarget>,
        moving: Moving,
    ) -> Result<(), Undriven> {
        let target = target.into();
        let taken = match target {
            MixerTarget::Param(param) => self.mixer.drivable(param),
            MixerTarget::GainScale(strip) => self.mixer.strip(strip).is_some(),
        };
        if !taken {
            return Err(Undriven::Mixer);
        }
        self.fits(&moving)?;
        if self.moving(target).is_some() {
            return Err(Undriven::Twice);
        }
        self.mixed.push(Lane { at: target, moving });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::{id, NodeId};
    use cadence_music::curve::ValueMode;
    use cadence_sound::instrument::{Instrument, RackParam, RackTemplate, SampleMarker, ZoneParam};
    use cadence_sound::mixer::{
        EffectDevice, EffectKind, EffectKindTag, EffectParam, FilterEffect, MixerName, Strip,
        StripParam,
    };

    const LEAD: RackId = id!(RackId(1));
    const ROOM: RackId = id!(RackId(2));
    const PAD: RackId = id!(RackId(3));
    const NOWHERE: RackId = id!(RackId(99));
    const FILTER: EffectId = id!(EffectId(7));
    const ECHO: EffectId = id!(EffectId(8));
    const PULSE: NodeId = id!(NodeId(4));

    fn named(text: &str) -> MixerName {
        MixerName::new(text).unwrap()
    }

    /// A synth with a filter that follows a node and a delay on its strip, an empty rack
    /// beside it, and a sampler.
    fn mixer() -> Mixer {
        let sampler = Instrument::from_template(RackTemplate::Sampler);
        let racks = vec![
            Rack::playing(LEAD, named("Lead"), Instrument::default()),
            Rack::empty(ROOM, named("Room")),
            Rack::playing(PAD, named("Pad"), sampler),
        ];
        let mut mixer = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
        let lead = StripRef::Rack(LEAD);
        let following = EffectKind::Filter(FilterEffect {
            env_node_id: Some(PULSE),
            ..FilterEffect::default()
        });
        let filter = EffectDevice::new(FILTER, named("Filter"), false, following).unwrap();
        mixer.add_effect(lead, filter, None).unwrap();
        let echo = EffectDevice::of(ECHO, named("Echo"), EffectKindTag::Delay);
        mixer.add_effect(lead, echo, None).unwrap();
        mixer
    }

    /// The pattern the node the filter follows makes.
    fn pulse() -> CompiledFilterPattern {
        CompiledFilterPattern {
            length: 4,
            ..CompiledFilterPattern::neutral()
        }
    }

    fn sound(steps: usize) -> Sound {
        let follow = |node| (node == PULSE).then(pulse).ok_or(node);
        Sound::new(mixer(), LiveFlags::default(), Arc::from([]), steps, follow).unwrap()
    }

    fn held(steps: usize) -> Moving {
        Moving::new(ValueMode::Hold, vec![0.5; steps]).unwrap()
    }

    #[test]
    fn a_rack_is_found_by_the_slot_its_identity_has() {
        let sound = sound(16);
        let lead = sound.slot_of(LEAD).unwrap();
        let room = sound.slot_of(ROOM).unwrap();
        assert_eq!((lead.index(), room.index()), (0, 1));
        assert_eq!(sound.slot_of(NOWHERE), None);
        assert_eq!(sound.rack(lead).map(Rack::id), Some(LEAD));
        assert!(sound.rack(lead).unwrap().instrument().is_some());
        assert_eq!(sound.rack(room).map(Rack::id), Some(ROOM));
        assert!(sound.rack(room).unwrap().instrument().is_none());
    }

    #[test]
    fn a_parameter_moves_once_over_the_steps_of_the_sound() {
        let mut sound = sound(4);
        let gain = InstrumentParam::Rack {
            param: RackParam::Gain,
        };
        assert_eq!(sound.drive(LEAD, gain, held(4)), Ok(()));
        assert_eq!(sound.drive(LEAD, gain, held(4)), Err(Undriven::Twice));
        assert_eq!(
            sound.drive(NOWHERE, gain, held(4)),
            Err(Undriven::NoRack(NOWHERE))
        );
        assert_eq!(
            sound.drive(ROOM, gain, held(4)),
            Err(Undriven::Control(Undrivable::Absent))
        );
        let (zone, _) = sound.mixer().instrument(LEAD).unwrap().zones()[0];
        let voice_mode = InstrumentParam::Zone {
            zone,
            param: ZoneParam::VoiceMode,
        };
        assert_eq!(
            sound.drive(LEAD, voice_mode, held(4)),
            Err(Undriven::Control(Undrivable::Structural))
        );
        let pan = InstrumentParam::Rack {
            param: RackParam::Pan,
        };
        let steps = Undriven::Steps { lane: 8, sound: 4 };
        assert_eq!(sound.drive(LEAD, pan, held(8)), Err(steps));
        let lanes = sound.params();
        assert_eq!(lanes.len(), 1);
        assert_eq!((lanes[0].at.rack.index(), lanes[0].at.control), (0, gain));
    }

    #[test]
    fn what_the_mixer_holds_moves_and_a_level_is_shaped() {
        let mut sound = sound(4);
        let lead = StripRef::Rack(LEAD);
        let pan = MixerParam::Strip {
            strip: lead,
            param: StripParam::Pan,
        };
        assert_eq!(sound.drive_mixer(pan, held(4)), Ok(()));
        assert_eq!(sound.drive_mixer(pan, held(4)), Err(Undriven::Twice));
        assert_eq!(sound.moving(pan), Some(&held(4)));
        let shape = MixerTarget::GainScale(lead);
        assert_eq!(sound.drive_mixer(shape, held(4)), Ok(()));
        assert_eq!(sound.moving(MixerTarget::GainScale(StripRef::Master)), None);
        let nowhere = MixerTarget::GainScale(StripRef::Rack(NOWHERE));
        assert_eq!(sound.drive_mixer(nowhere, held(4)), Err(Undriven::Mixer));
        // A delay has no threshold, and a send has to be there before anything moves it.
        let threshold = MixerParam::Effect {
            device: ECHO,
            param: EffectParam::Threshold,
        };
        assert_eq!(sound.drive_mixer(threshold, held(4)), Err(Undriven::Mixer));
        let send = MixerParam::Send {
            rack: LEAD,
            target: ROOM,
        };
        assert_eq!(sound.drive_mixer(send, held(4)), Err(Undriven::Mixer));
        assert_eq!(sound.mixed().len(), 2);
    }

    #[test]
    fn the_markers_of_one_sampler_are_read_together() {
        let mut sound = sound(2);
        let pad = sound.slot_of(PAD).unwrap();
        let instrument = sound.mixer().instrument(PAD).unwrap();
        let (zone, _, module, _) = instrument.samplers().next().unwrap();
        let marker = |marker| MarkerRef {
            zone,
            module,
            marker,
        };
        let frames = |values: [FrameValue; 2]| Moving::new(ValueMode::Ramp, values).unwrap();
        let position = FrameValue::Normalized;
        let end = frames([position(1.0), position(0.5)]);
        let start = frames([FrameValue::Native(480), position(0.25)]);
        assert_eq!(
            sound.drive_marker(PAD, marker(SampleMarker::End), end),
            Ok(())
        );
        let start_marker = marker(SampleMarker::Start);
        assert_eq!(sound.drive_marker(PAD, start_marker, start.clone()), Ok(()));
        assert_eq!(
            sound.drive_marker(PAD, start_marker, start.clone()),
            Err(Undriven::Twice)
        );
        assert_eq!(
            sound.drive_marker(LEAD, start_marker, start),
            Err(Undriven::Control(Undrivable::Absent))
        );
        let read: Vec<_> = sound.markers(pad, zone, 0.5).collect();
        assert_eq!(read.len(), 1);
        let (sampler, controls) = read[0];
        assert_eq!(sampler, module);
        assert_eq!(controls.get(SampleMarker::Start), FrameValue::Native(480));
        assert_eq!(controls.get(SampleMarker::End), position(0.75));
        assert_eq!(controls.get(SampleMarker::LoopStart), FrameValue::Written);
        let lead = sound.slot_of(LEAD).unwrap();
        assert_eq!(sound.markers(lead, zone, 0.0).count(), 0);
        assert_eq!(sound.marker_lanes().len(), 2);
    }

    #[test]
    fn a_sound_has_the_pattern_of_every_node_its_effects_follow() {
        let sound = sound(16);
        assert_eq!(sound.trigger(FILTER), Some(pulse()));
        assert_eq!(sound.trigger(ECHO), None);
        // A filter plays what its node makes, and one that follows none its groove,
        // where an empty slot of the bank plays the neutral pattern.
        let slot = GrooveSlot::new(3).unwrap();
        let filter = FilterEffect {
            env_pattern: slot,
            ..FilterEffect::default()
        };
        assert_eq!(sound.pattern(FILTER, &filter), pulse());
        assert_eq!(
            sound.pattern(ECHO, &filter),
            CompiledFilterPattern::neutral()
        );
        // A pattern that cannot be made refuses the sound.
        let refused = Sound::new(mixer(), LiveFlags::default(), Arc::from([]), 16, Err);
        assert_eq!(refused, Err(PULSE));
    }

    #[test]
    fn the_pattern_of_a_node_two_effects_follow_is_asked_for_once() {
        let mut mixer = mixer();
        let also = EffectKind::Filter(FilterEffect {
            env_node_id: Some(PULSE),
            ..FilterEffect::default()
        });
        let also = EffectDevice::new(id!(EffectId(9)), named("Also"), false, also).unwrap();
        mixer.add_effect(StripRef::Master, also, None).unwrap();
        let mut asked = Vec::new();
        let follow = |node| {
            asked.push(node);
            Ok::<_, NodeId>(pulse())
        };
        let sound = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 16, follow).unwrap();
        assert_eq!(asked, [PULSE]);
        assert_eq!(sound.trigger(id!(EffectId(9))), Some(pulse()));
        assert_eq!(sound.trigger(FILTER), Some(pulse()));
    }
}
