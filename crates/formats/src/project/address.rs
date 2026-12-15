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
#[derive(Debug, Serialize, Deserialize)]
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
#[derive(Debug, Serialize, Deserialize)]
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
                rack: Id::from(rack),
                param: param.into(),
            },
            Address::Mixer(param) => Self::Mixer(param.into()),
            Address::Node { node, param } => Self::Node {
                node: Id::from(node),
                param: Choice::from(param),
            },
            Address::Arrangement(ContextParam::Lane { lane, param }) => Self::Lane {
                lane: Id::from(lane),
                param: Choice::from(param),
            },
            Address::Arrangement(ContextParam::Item { item, param }) => Self::Item {
                item: Id::from(item),
                param: Choice::from(param),
            },
            Address::Arrangement(ContextParam::Conductor { at, param }) => match at {
                SettingsRef::Section(section) => Self::Section {
                    section: Id::from(section),
                    param: Choice::from(param),
                },
                SettingsRef::Instance(instance) => Self::Instance {
                    instance: Id::from(instance),
                    param: Choice::from(param),
                },
            },
            Address::Song(param) => Self::Song(Choice::from(param)),
            Address::Macro(slot) => Self::Macro(slot.number()),
        }
    }
}

impl AddressDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Address, Fault> {
        Ok(match self {
            Self::Instrument { rack, param } => Address::Instrument {
                rack: at.under(&["instrument", "rack"], |at| rack.read(at))?,
                param: at.under(&["instrument", "param"], |at| param.read(at))?,
            },
            Self::Mixer(param) => Address::Mixer(param.read(&at.key("mixer"))?),
            Self::Node { node, param } => Address::Node {
                node: at.under(&["node", "node"], |at| node.read(at))?,
                param: at.under(&["node", "param"], |at| param.read(at))?,
            },
            Self::Lane { lane, param } => Address::Arrangement(ContextParam::Lane {
                lane: at.under(&["lane", "lane"], |at| lane.read(at))?,
                param: at.under(&["lane", "param"], |at| param.read(at))?,
            }),
            Self::Item { item, param } => Address::Arrangement(ContextParam::Item {
                item: at.under(&["item", "item"], |at| item.read(at))?,
                param: at.under(&["item", "param"], |at| param.read(at))?,
            }),
            Self::Section { section, param } => Address::Arrangement(ContextParam::Conductor {
                at: SettingsRef::Section(at.under(&["section", "section"], |at| section.read(at))?),
                param: at.under(&["section", "param"], |at| param.read(at))?,
            }),
            Self::Instance { instance, param } => Address::Arrangement(ContextParam::Conductor {
                at: SettingsRef::Instance(
                    at.under(&["instance", "instance"], |at| instance.read(at))?,
                ),
                param: at.under(&["instance", "param"], |at| param.read(at))?,
            }),
            Self::Song(param) => Address::Song(param.read(&at.key("song"))?),
            Self::Macro(number) => Address::Macro(slot(*number, &at.key("macro"))?),
        })
    }
}

impl From<Target> for TargetDto {
    fn from(target: Target) -> Self {
        match target {
            Target::Param(address) => Self::Param(address.into()),
            Target::Marker { rack, at } => Self::Marker {
                rack: Id::from(rack),
                at: at.into(),
            },
        }
    }
}

impl TargetDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Target, Fault> {
        Ok(match self {
            Self::Param(address) => Target::Param(address.read(&at.key("param"))?),
            Self::Marker { rack, at: marker } => Target::Marker {
                rack: at.under(&["marker", "rack"], |at| rack.read(at))?,
                at: at.under(&["marker", "at"], |at| marker.read(at))?,
            },
        })
    }
}
