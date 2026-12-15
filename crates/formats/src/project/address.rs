//! How a project file names a parameter, and anything a macro or a modulation moves.

use super::instrument::{InstrumentParamDto, MarkerDto};
use super::mixer::MixerParamDto;
use crate::place::{a, At};
use crate::text::{Choice, Id};
use cadence_id::{InstanceId, ItemId, LaneId, NodeId, RackId, SectionId};
use cadence_model::address::{Address, Target};
use cadence_model::arrangement::context::{ConductorParam, VoiceParam};
use cadence_model::arrangement::param::ContextParam;
use cadence_model::arrangement::section::SettingsRef;
use cadence_model::macros::MacroSlot;
use cadence_model::material::transform::NodeParam;
use cadence_model::store::{Fault, Kind};
use serde::{Deserialize, Serialize};

/// One parameter somewhere in a project, by whose it is.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum AddressDto {
    Instrument {
        rack: Id<RackId>,
        param: InstrumentParamDto,
    },
    Mixer(MixerParamDto),
    Node {
        node: Id<NodeId>,
        param: Choice<NodeParam>,
    },
    Lane {
        lane: Id<LaneId>,
        param: Choice<VoiceParam>,
    },
    Item {
        item: Id<ItemId>,
        param: Choice<VoiceParam>,
    },
    Section {
        section: Id<SectionId>,
        param: Choice<ConductorParam>,
    },
    Instance {
        instance: Id<InstanceId>,
        param: Choice<ConductorParam>,
    },
    Song(Choice<ConductorParam>),
    /// How far the macro in a slot is turned, by the slot's number.
    Macro(u8),
}

/// Something a macro or a modulation moves: a parameter, or an edge of a sampler's
/// window or loop.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum TargetDto {
    Param(AddressDto),
    Marker { rack: Id<RackId>, at: MarkerDto },
}

/// The slot with a number, when a song has one.
pub(crate) fn slot(number: u8, at: &At<'_>) -> Result<MacroSlot, Fault> {
    a(Kind::MacroSlot, MacroSlot::new(number), at)
}

impl From<Address> for AddressDto {
    fn from(address: Address) -> Self {
        match address {
            Address::Instrument { rack, param } => Self::Instrument {
                rack: Id(rack),
                param: param.into(),
            },
            Address::Mixer(param) => Self::Mixer(param.into()),
            Address::Node { node, param } => Self::Node {
                node: Id(node),
                param: Choice(param),
            },
            Address::Arrangement(ContextParam::Lane { lane, param }) => Self::Lane {
                lane: Id(lane),
                param: Choice(param),
            },
            Address::Arrangement(ContextParam::Item { item, param }) => Self::Item {
                item: Id(item),
                param: Choice(param),
            },
            Address::Arrangement(ContextParam::Conductor { at, param }) => match at {
                SettingsRef::Section(section) => Self::Section {
                    section: Id(section),
                    param: Choice(param),
                },
                SettingsRef::Instance(instance) => Self::Instance {
                    instance: Id(instance),
                    param: Choice(param),
                },
            },
            Address::Song(param) => Self::Song(Choice(param)),
            Address::Macro(slot) => Self::Macro(slot.number()),
        }
    }
}

impl AddressDto {
    pub(crate) fn read(self, at: &At<'_>) -> Result<Address, Fault> {
        Ok(match self {
            Self::Instrument { rack, param } => Address::Instrument {
                rack: rack.0,
                param: param.into(),
            },
            Self::Mixer(param) => Address::Mixer(param.into()),
            Self::Node { node, param } => Address::Node {
                node: node.0,
                param: param.0,
            },
            Self::Lane { lane, param } => Address::Arrangement(ContextParam::Lane {
                lane: lane.0,
                param: param.0,
            }),
            Self::Item { item, param } => Address::Arrangement(ContextParam::Item {
                item: item.0,
                param: param.0,
            }),
            Self::Section { section, param } => Address::Arrangement(ContextParam::Conductor {
                at: SettingsRef::Section(section.0),
                param: param.0,
            }),
            Self::Instance { instance, param } => Address::Arrangement(ContextParam::Conductor {
                at: SettingsRef::Instance(instance.0),
                param: param.0,
            }),
            Self::Song(param) => Address::Song(param.0),
            Self::Macro(number) => Address::Macro(slot(number, &at.key("macro"))?),
        })
    }
}

impl From<Target> for TargetDto {
    fn from(target: Target) -> Self {
        match target {
            Target::Param(address) => Self::Param(address.into()),
            Target::Marker { rack, at } => Self::Marker {
                rack: Id(rack),
                at: at.into(),
            },
        }
    }
}

impl TargetDto {
    pub(crate) fn read(self, at: &At<'_>) -> Result<Target, Fault> {
        Ok(match self {
            Self::Param(address) => Target::Param(address.read(&at.key("param"))?),
            Self::Marker { rack, at } => Target::Marker {
                rack: rack.0,
                at: at.into(),
            },
        })
    }
}
