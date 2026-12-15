//! The mixer as a project file writes it: the output strip, the racks and the ducks.

use super::instrument::InstrumentDto;
use crate::params::Params;
use crate::place::{At, Placed};
use crate::text::{Choice, Id, Text};
use cadence_id::{DuckId, EffectId, LaneId, LinkId, ModulatorId, NodeId, RackId};
use cadence_model::store::{Fault, Why};
use cadence_sound::instrument::ModuleParam;
use cadence_sound::mixer::{
    Duck, DuckParam, EffectDevice, EffectKind, EffectKindTag, EffectParam, Mixer, MixerParam,
    ModKindTag, ModLink, ModTarget, Modulator, Rack, RackSend, Strip, StripParam, StripRef,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MixerDto {
    master: StripDto,
    racks: Vec<RackDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ducks: Vec<DuckDto>,
}

/// A strip: its fader and pan, the effects sound passes through in order, and what
/// moves them.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StripDto {
    name: Text<80>,
    params: Params,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chain: Vec<EffectDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    modulators: Vec<ModulatorDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<LinkDto>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EffectDto {
    id: Id<EffectId>,
    name: Text<80>,
    kind: Choice<EffectKindTag>,
    #[serde(default, skip_serializing_if = "is_false")]
    bypassed: bool,
    params: Params,
    /// The node a filter's envelope follows. No other kind follows one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    follows: Option<Id<NodeId>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModulatorDto {
    id: Id<ModulatorId>,
    name: Text<80>,
    kind: Choice<ModKindTag>,
    #[serde(default, skip_serializing_if = "is_false")]
    bypassed: bool,
    params: Params,
    /// The lane whose notes start it over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trigger_lane: Option<Id<LaneId>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkDto {
    id: Id<LinkId>,
    from: Id<ModulatorId>,
    target: ModTargetDto,
    amount: f32,
}

/// What a link moves, on the strip the link is on.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ModTargetDto {
    Strip {
        param: Choice<StripParam>,
    },
    Send {
        target: Id<RackId>,
    },
    Effect {
        device: Id<EffectId>,
        param: Choice<EffectParam>,
    },
}

/// A rack: its strip, what it plays notes with if anything, where its sound goes,
/// and how much of it is sent elsewhere.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RackDto {
    id: Id<RackId>,
    strip: StripDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instrument: Option<InstrumentDto>,
    output: StripRefDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sends: Vec<SendDto>,
}

/// A strip of the mixer: the output strip, or a rack's.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StripRefDto {
    Master,
    Rack(Id<RackId>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SendDto {
    target: Id<RackId>,
    amount: f32,
}

/// A duck: the notes of a lane pressing a strip down.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DuckDto {
    id: Id<DuckId>,
    name: Text<80>,
    source_lane: Id<LaneId>,
    target: StripRefDto,
    params: Params,
}

/// One parameter of the mixer, by where it is.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum MixerParamDto {
    Strip {
        strip: StripRefDto,
        param: Choice<StripParam>,
    },
    Send {
        rack: Id<RackId>,
        target: Id<RackId>,
    },
    Effect {
        device: Id<EffectId>,
        param: Choice<EffectParam>,
    },
    Modulator {
        strip: StripRefDto,
        modulator: Id<ModulatorId>,
        param: Choice<ModuleParam>,
    },
    ModLink {
        strip: StripRefDto,
        link: Id<LinkId>,
    },
}

fn is_false(flag: &bool) -> bool {
    !flag
}

impl From<&Mixer> for MixerDto {
    fn from(mixer: &Mixer) -> Self {
        Self {
            master: StripDto::from(mixer.master()),
            racks: mixer.racks().iter().map(RackDto::from).collect(),
            ducks: mixer.ducks().iter().map(DuckDto::from).collect(),
        }
    }
}

impl MixerDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Mixer, Fault> {
        let master = self.master.read(&at.key("master"))?;
        let racks = at.key("racks").each(&self.racks, RackDto::read)?;
        let ducks = at.key("ducks").each(&self.ducks, DuckDto::read)?;
        Mixer::new(master, racks, ducks).at(at)
    }
}

impl From<&Strip> for StripDto {
    fn from(strip: &Strip) -> Self {
        Self {
            name: Text::from(strip.name()),
            params: Params::keep(StripParam::ALL, |param| Some(strip.param(param))),
            chain: strip.chain().iter().map(EffectDto::from).collect(),
            modulators: strip.modulators().iter().map(ModulatorDto::from).collect(),
            links: strip.links().iter().map(LinkDto::from).collect(),
        }
    }
}

impl StripDto {
    fn read(&self, at: &At<'_>) -> Result<Strip, Fault> {
        let value = self.params.all(&at.key("params"))?;
        let chain = at.key("chain").each(&self.chain, EffectDto::read)?;
        let modulators = at
            .key("modulators")
            .each(&self.modulators, ModulatorDto::read)?;
        let links = at.key("links").each(&self.links, LinkDto::read)?;
        let (gain, pan) = (value(StripParam::Gain), value(StripParam::Pan));
        Strip::new(self.name.0.clone(), chain, modulators, links, gain, pan).at(at)
    }
}

impl From<&EffectDevice> for EffectDto {
    fn from(effect: &EffectDevice) -> Self {
        let kind = effect.kind();
        Self {
            id: Id(effect.id()),
            name: Text::from(effect.name()),
            kind: Choice(kind.tag()),
            bypassed: effect.bypassed(),
            params: Params::keep(kind.params(), |param| kind.param(param)),
            follows: effect.follows().map(Id),
        }
    }
}

impl EffectDto {
    fn read(&self, at: &At<'_>) -> Result<EffectDevice, Fault> {
        let mut kind = self.kind.0.default_kind();
        let table = kind.params();
        let set = |param, value| kind.set_param(param, value);
        self.params.read(table, &at.key("params"), set)?;
        match (&mut kind, self.follows) {
            (EffectKind::Filter(filter), follows) => {
                filter.env_node_id = follows.map(|node| node.0)
            }
            (_, Some(_)) => return Err(at.fault(Why::NoSuch("follows".into()))),
            (_, None) => {}
        }
        EffectDevice::new(self.id.0, self.name.0.clone(), self.bypassed, kind).at(at)
    }
}

impl From<&Modulator> for ModulatorDto {
    fn from(modulator: &Modulator) -> Self {
        let kind = modulator.kind();
        Self {
            id: Id(modulator.id()),
            name: Text::from(modulator.name()),
            kind: Choice(kind.tag()),
            bypassed: modulator.bypassed(),
            params: Params::keep(kind.params(), |param| kind.param(param)),
            trigger_lane: modulator.trigger_lane().map(Id),
        }
    }
}

impl ModulatorDto {
    fn read(&self, at: &At<'_>) -> Result<Modulator, Fault> {
        let mut kind = self.kind.0.default_kind();
        let table = kind.params();
        let set = |param, value| kind.set_param(param, value);
        self.params.read(table, &at.key("params"), set)?;
        let trigger_lane = self.trigger_lane.map(|lane| lane.0);
        let name = self.name.0.clone();
        Modulator::new(self.id.0, name, kind, self.bypassed, trigger_lane).at(at)
    }
}

impl From<&ModLink> for LinkDto {
    fn from(link: &ModLink) -> Self {
        let target = match link.target() {
            ModTarget::Strip { param } => ModTargetDto::Strip {
                param: Choice(param),
            },
            ModTarget::Send { target } => ModTargetDto::Send { target: Id(target) },
            ModTarget::Effect { device, param } => ModTargetDto::Effect {
                device: Id(device),
                param: Choice(param),
            },
        };
        Self {
            id: Id(link.id()),
            from: Id(link.from_mod()),
            target,
            amount: link.amount(),
        }
    }
}

impl LinkDto {
    fn read(&self, at: &At<'_>) -> Result<ModLink, Fault> {
        let target = match self.target {
            ModTargetDto::Strip { param } => ModTarget::Strip { param: param.0 },
            ModTargetDto::Send { target } => ModTarget::Send { target: target.0 },
            ModTargetDto::Effect { device, param } => ModTarget::Effect {
                device: device.0,
                param: param.0,
            },
        };
        ModLink::new(self.id.0, self.from.0, target, self.amount).at(&at.key("amount"))
    }
}

impl From<&Rack> for RackDto {
    fn from(rack: &Rack) -> Self {
        let send = |send: &RackSend| SendDto {
            target: Id(send.target()),
            amount: send.amount(),
        };
        Self {
            id: Id(rack.id()),
            strip: StripDto::from(rack.strip()),
            instrument: rack.instrument().map(InstrumentDto::from),
            output: StripRefDto::from(rack.output()),
            sends: rack.sends().iter().map(send).collect(),
        }
    }
}

impl RackDto {
    fn read(&self, at: &At<'_>) -> Result<Rack, Fault> {
        let strip = self.strip.read(&at.key("strip"))?;
        let instrument = match &self.instrument {
            Some(instrument) => Some(instrument.read(&at.key("instrument"))?),
            None => None,
        };
        let sends = at.key("sends").each(&self.sends, |send, at| {
            RackSend::new(send.target.0, send.amount).at(&at.key("amount"))
        })?;
        Rack::new(self.id.0, strip, instrument, self.output.into(), sends).at(at)
    }
}

impl From<&Duck> for DuckDto {
    fn from(duck: &Duck) -> Self {
        Self {
            id: Id(duck.id()),
            name: Text::from(duck.name()),
            source_lane: Id(duck.source_lane()),
            target: StripRefDto::from(duck.target()),
            params: Params::keep(DuckParam::ALL, |param| Some(duck.param(param))),
        }
    }
}

impl DuckDto {
    fn read(&self, at: &At<'_>) -> Result<Duck, Fault> {
        let params_at = at.key("params");
        let value = self.params.all(&params_at)?;
        let (depth, recovery) = (value(DuckParam::Depth), value(DuckParam::Recovery));
        let (name, lane) = (self.name.0.clone(), self.source_lane.0);
        Duck::new(self.id.0, name, lane, self.target.into(), depth, recovery).at(&params_at)
    }
}

impl From<StripRef> for StripRefDto {
    fn from(strip: StripRef) -> Self {
        match strip {
            StripRef::Master => Self::Master,
            StripRef::Rack(rack) => Self::Rack(Id(rack)),
        }
    }
}

impl From<StripRefDto> for StripRef {
    fn from(strip: StripRefDto) -> Self {
        match strip {
            StripRefDto::Master => Self::Master,
            StripRefDto::Rack(rack) => Self::Rack(rack.0),
        }
    }
}

impl From<MixerParam> for MixerParamDto {
    fn from(param: MixerParam) -> Self {
        match param {
            MixerParam::Strip { strip, param } => Self::Strip {
                strip: strip.into(),
                param: Choice(param),
            },
            MixerParam::Send { rack, target } => Self::Send {
                rack: Id(rack),
                target: Id(target),
            },
            MixerParam::Effect { device, param } => Self::Effect {
                device: Id(device),
                param: Choice(param),
            },
            MixerParam::Modulator {
                strip,
                modulator,
                param,
            } => Self::Modulator {
                strip: strip.into(),
                modulator: Id(modulator),
                param: Choice(param),
            },
            MixerParam::ModLink { strip, link } => Self::ModLink {
                strip: strip.into(),
                link: Id(link),
            },
        }
    }
}

impl From<MixerParamDto> for MixerParam {
    fn from(param: MixerParamDto) -> Self {
        match param {
            MixerParamDto::Strip { strip, param } => Self::Strip {
                strip: strip.into(),
                param: param.0,
            },
            MixerParamDto::Send { rack, target } => Self::Send {
                rack: rack.0,
                target: target.0,
            },
            MixerParamDto::Effect { device, param } => Self::Effect {
                device: device.0,
                param: param.0,
            },
            MixerParamDto::Modulator {
                strip,
                modulator,
                param,
            } => Self::Modulator {
                strip: strip.into(),
                modulator: modulator.0,
                param: param.0,
            },
            MixerParamDto::ModLink { strip, link } => Self::ModLink {
                strip: strip.into(),
                link: link.0,
            },
        }
    }
}
