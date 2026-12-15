//! Addresses: one way to name any parameter of a project, and anything a macro or a
//! modulation moves.
//!
//! Every owner names its own parameters: an instrument, the mixer, a node, the
//! arrangement, the song, a macro. An [`Address`] is one of those names with what finds
//! its owner, and [`Parts`] answers for an address by asking that owner.

use crate::arrangement::context::ConductorParam;
use crate::arrangement::param::ContextParam;
use crate::arrangement::Contents;
use crate::macros::{Macro, MacroSlot};
use crate::material::transform::NodeParam;
use crate::project::{Driver, Parts};
use cadence_id::{NodeId, RackId};
use cadence_notation::spec::Spec;
use cadence_sound::control::{self, Control, InstrumentParam, MarkerRef};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::mixer::MixerParam;
use cadence_sound::param::ParamError;
use std::ops::Deref;

/// One parameter somewhere in a project: something with a value and a specification
/// that the project answers for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Address {
    /// A parameter of a rack's instrument.
    Instrument {
        rack: RackId,
        param: InstrumentParam,
    },
    /// A parameter of a strip, a send, an effect, a modulator or a modulation link.
    Mixer(MixerParam),
    /// A setting of a node's transform.
    Node { node: NodeId, param: NodeParam },
    /// What a lane or an item plays with, or what a section or an instance sets.
    Arrangement(ContextParam),
    /// The song's tempo or feel.
    Song(ConductorParam),
    /// How far a macro is turned.
    Macro(MacroSlot),
}

impl From<MixerParam> for Address {
    fn from(param: MixerParam) -> Self {
        Self::Mixer(param)
    }
}

impl From<ContextParam> for Address {
    fn from(param: ContextParam) -> Self {
        Self::Arrangement(param)
    }
}

/// Something a macro or a modulation moves along its dial: a parameter, or a marker of
/// a sampler, which is measured against a sample the project only names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Param(Address),
    Marker { rack: RackId, at: MarkerRef },
}

impl From<Address> for Target {
    fn from(address: Address) -> Self {
        Self::Param(address)
    }
}

/// Why nothing may move a target while the song plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undrivable {
    /// Nothing in the project has this address.
    Absent,
    /// A new value changes what is built, not only what it is given: an instrument's
    /// voice, or how long a node is.
    Structural,
}

impl From<control::Undrivable> for Undrivable {
    fn from(why: control::Undrivable) -> Self {
        match why {
            control::Undrivable::Absent => Self::Absent,
            control::Undrivable::Structural => Self::Structural,
        }
    }
}

impl<'a, A: Deref<Target = Contents>> Parts<'a, A> {
    /// What the parameter at `address` may be, when there is one. `grooves` names the
    /// patterns a filter's groove is chosen from.
    pub fn spec<'g>(&self, address: Address, grooves: &'g GrooveBank) -> Option<Spec<'g>> {
        match address {
            Address::Instrument { rack, param } => self.mixer.instrument(rack)?.spec(param),
            Address::Mixer(param) => self.mixer.spec(param, grooves),
            Address::Node { node, param } => {
                let held = self.nodes.get(node)?.param(param);
                held.map(|_| *param.spec())
            }
            Address::Arrangement(param) => self.arrangement.spec(param),
            Address::Song(param) => Some(*param.spec()),
            Address::Macro(slot) => self.macros.get(slot).map(|_| Macro::VALUE),
        }
    }

    /// What is written at `address`: nothing when the parameter is unset, and nothing
    /// when it is not there.
    pub fn written(&self, address: Address) -> Option<f32> {
        match address {
            Address::Instrument { rack, param } => self.mixer.instrument(rack)?.param(param),
            Address::Mixer(param) => self.mixer.param(param),
            Address::Node { node, param } => self.nodes.get(node)?.param(param),
            Address::Arrangement(param) => self.arrangement.written(param),
            Address::Song(param) => self.song.param(param),
            Address::Macro(slot) => self.macros.get(slot).map(Macro::value),
        }
    }

    /// Whether the parameter at `address` would take `value`.
    pub fn check(&self, address: Address, value: f32) -> Result<(), ParamError> {
        let fixed = match address {
            Address::Instrument { rack, param } => {
                let instrument = self.mixer.instrument(rack).ok_or(ParamError::Absent)?;
                return instrument.check(param, value);
            }
            Address::Mixer(param) => return self.mixer.check(param, value),
            Address::Node { node, param } => {
                let held = self.nodes.get(node).and_then(|node| node.param(param));
                held.map(|_| *param.spec())
            }
            Address::Arrangement(param) => self.arrangement.spec(param),
            Address::Song(param) => Some(*param.spec()),
            Address::Macro(slot) => self.macros.get(slot).map(|_| Macro::VALUE),
        };
        fixed.ok_or(ParamError::Absent)?.check(value)?;
        Ok(())
    }

    /// Whether `target` names something here.
    pub fn contains(&self, target: Target) -> bool {
        let on_rack = |rack: RackId, control: Control| {
            let instrument = self.mixer.instrument(rack);
            instrument.is_some_and(|instrument| instrument.contains(control))
        };
        match target {
            Target::Marker { rack, at } => on_rack(rack, at.into()),
            Target::Param(Address::Instrument { rack, param }) => on_rack(rack, param.into()),
            Target::Param(Address::Mixer(param)) => self.mixer.contains(param),
            Target::Param(Address::Node { node, param }) => {
                let node = self.nodes.get(node);
                node.is_some_and(|node| node.param(param).is_some())
            }
            Target::Param(Address::Arrangement(param)) => self.arrangement.spec(param).is_some(),
            Target::Param(Address::Song(_)) => true,
            Target::Param(Address::Macro(slot)) => self.macros.get(slot).is_some(),
        }
    }

    /// What moves or holds `target`: a modulation, a macro, and each section or
    /// instance that pins it. Which of them is heard at a step is for whoever plays the
    /// song to say.
    pub fn drivers(&self, target: Target) -> impl Iterator<Item = Driver> + 'a {
        let driving = self.driven().filter(move |(_, driven)| *driven == target);
        driving.map(|(by, _)| by)
    }

    /// Whether a macro or a modulation may move `target`, or a section hold it: it is
    /// here, and a new value for it builds nothing. A send never raised is not there to
    /// move, a voice's structure is rebuilt to change, and so is how long a node is.
    pub fn drivable(&self, target: Target) -> Result<(), Undrivable> {
        let on_rack = |rack: RackId, control: Control| {
            let rack = self.mixer.rack(rack).ok_or(Undrivable::Absent)?;
            Ok(rack.drivable(control)?)
        };
        match target {
            Target::Marker { rack, at } => on_rack(rack, at.into()),
            Target::Param(Address::Instrument { rack, param }) => on_rack(rack, param.into()),
            Target::Param(Address::Mixer(param)) if !self.mixer.drivable(param) => {
                Err(Undrivable::Absent)
            }
            _ if !self.contains(target) => Err(Undrivable::Absent),
            Target::Param(Address::Node { param, .. }) if param.is_structural() => {
                Err(Undrivable::Structural)
            }
            _ => Ok(()),
        }
    }
}
