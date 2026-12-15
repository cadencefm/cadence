//! The arrangement as a project file writes it: the lanes, the song's own sheet, the
//! sections and where each is placed.

use super::address::AddressDto;
use super::notes::{self, StepDto};
use super::song::KeyDto;
use crate::params::{Params, Value};
use crate::place::{At, Placed};
use crate::text::{Choice, Id, Text, Written};
use cadence_id::{InstanceId, ItemId, LaneId, NodeId, RackId, SectionId};
use cadence_model::arrangement::context::{
    ConductorContext, ConductorParam, VoiceContext, VoiceParam,
};
use cadence_model::arrangement::item::{ContextMode, Item, Phase, Play, What};
use cadence_model::arrangement::lane::{Lane, Launch};
use cadence_model::arrangement::section::{Instance, Section, Settings};
use cadence_model::arrangement::sheet::Sheet;
use cadence_model::arrangement::Arrangement;
use cadence_model::project::Parts;
use cadence_model::store::{Fault, Why};
use cadence_music::time::TimeSignature;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::param::ParamError;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArrangementDto {
    lanes: Vec<LaneDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sheet: Vec<ItemDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sections: Vec<SectionDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    instances: Vec<InstanceDto>,
}

/// A lane: the rack it plays, what it sets for its own notes, and its launch slots.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LaneDto {
    id: Id<LaneId>,
    name: Text<120>,
    rack: Id<RackId>,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    params: Params,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    launch: Vec<LaunchDto>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchDto {
    node: Id<NodeId>,
    phase: Choice<Phase>,
    #[serde(default, skip_serializing_if = "is_unshifted")]
    offset: i32,
}

/// An item: a stretch of a lane, and what it does with it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemDto {
    id: Id<ItemId>,
    lane: Id<LaneId>,
    start: i32,
    length: u32,
    what: WhatDto,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WhatDto {
    Play(PlayDto),
    Silence,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayDto {
    node: Id<NodeId>,
    phase: Choice<Phase>,
    #[serde(default, skip_serializing_if = "is_unshifted")]
    offset: i32,
    context: ContextDto,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    params: Params,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    exceptions: Vec<StepDto>,
}

/// Where an item reads the conductor: where each note sounds, in the instance it lies
/// in, or in one named instance.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ContextDto {
    Follow,
    Own,
    Instance(Id<InstanceId>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionDto {
    id: Id<SectionId>,
    name: Text<120>,
    length: u32,
    #[serde(default, skip_serializing_if = "SettingsDto::is_empty")]
    settings: SettingsDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sheet: Vec<ItemDto>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceDto {
    id: Id<InstanceId>,
    section: Id<SectionId>,
    start: u32,
    #[serde(default, skip_serializing_if = "SettingsDto::is_empty")]
    settings: SettingsDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sheet: Vec<ItemDto>,
}

/// What a section or an instance sets. Whatever it leaves out is left to what lies
/// beneath.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<KeyDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    harmony: Option<Id<NodeId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    meter: Option<Written<TimeSignature>>,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    params: Params,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stand_ins: Vec<StandInDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pins: Vec<PinDto>,
}

/// A node read in place of another. A node read as itself is written as no stand-in.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StandInDto {
    node: Id<NodeId>,
    stand_in: Id<NodeId>,
}

/// A parameter held at a value, the value in the form its parameter keeps it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinDto {
    address: AddressDto,
    value: Value,
}

fn is_unshifted(offset: &i32) -> bool {
    *offset == 0
}

/// The patterns a filter's groove is chosen from are in a file of their own, which a
/// project names. A groove is kept as its slot's number whatever that file holds.
fn no_grooves() -> GrooveBank {
    GrooveBank::empty()
}

impl ArrangementDto {
    /// The arrangement as a file writes it. `parts` are the project's, which say what
    /// form each pinned parameter keeps its value in.
    pub(crate) fn write(arrangement: &Arrangement, parts: &Parts<'_>) -> Self {
        let items = |sheet: &Sheet| sheet.iter().map(ItemDto::from).collect();
        let section = |section: &Section| {
            let Section {
                id,
                name,
                length,
                settings,
                sheet,
            } = section;
            SectionDto {
                id: Id::from(*id),
                name: Text::from(name),
                length: *length,
                settings: SettingsDto::write(settings, parts),
                sheet: items(sheet),
            }
        };
        let instance = |instance: &Instance| {
            let Instance {
                id,
                section,
                start,
                settings,
                sheet,
            } = instance;
            InstanceDto {
                id: Id::from(*id),
                section: Id::from(*section),
                start: *start,
                settings: SettingsDto::write(settings, parts),
                sheet: items(sheet),
            }
        };
        Self {
            lanes: arrangement.lanes().iter().map(LaneDto::from).collect(),
            sheet: items(arrangement.song()),
            sections: arrangement.sections().iter().map(section).collect(),
            instances: arrangement.instances().iter().map(instance).collect(),
        }
    }

    /// The arrangement a file writes. A pin is read once the rest of the project is
    /// there to say what its parameter is: with `parts` every pin is read against
    /// them, and with none the arrangement is the one written less its pins.
    pub(crate) fn read(
        &self,
        at: &At<'_>,
        parts: Option<&Parts<'_>>,
    ) -> Result<Arrangement, Fault> {
        let lanes = at.key("lanes").each(&self.lanes, LaneDto::read)?;
        let song = sheet(&self.sheet, &at.key("sheet"))?;
        let sections = at.key("sections").each(&self.sections, |section, at| {
            Ok(Section {
                id: section.id.read(&at.key("id"))?,
                name: section.name.read(&at.key("name"))?,
                length: section.length,
                settings: section.settings.read(&at.key("settings"), parts)?,
                sheet: sheet(&section.sheet, &at.key("sheet"))?,
            })
        })?;
        let instances = at.key("instances").each(&self.instances, |instance, at| {
            Ok(Instance {
                id: instance.id.read(&at.key("id"))?,
                section: instance.section.read(&at.key("section"))?,
                start: instance.start,
                settings: instance.settings.read(&at.key("settings"), parts)?,
                sheet: sheet(&instance.sheet, &at.key("sheet"))?,
            })
        })?;
        Arrangement::new(lanes, song, sections, instances).at(at)
    }
}

/// The sheet the items of a file make.
fn sheet(items: &[ItemDto], at: &At<'_>) -> Result<Sheet, Fault> {
    let items = at.each(items, ItemDto::read)?;
    Sheet::new(items).map_err(|clash| {
        at.fault(Why::Project(
            cadence_model::arrangement::Refused::from(clash).into(),
        ))
    })
}

/// What a lane or an item sets for its own notes, each setting under its name.
fn voice(context: &VoiceContext) -> Params {
    Params::keep(&VoiceParam::ALL, |param| context.get(param))
}

fn read_voice(params: &Params, at: &At<'_>) -> Result<VoiceContext, Fault> {
    let mut context = VoiceContext::default();
    let set = |param, value| context.set(param, Some(value));
    params.read(&VoiceParam::ALL, at, set)?;
    Ok(context)
}

impl From<&Lane> for LaneDto {
    fn from(lane: &Lane) -> Self {
        let Lane {
            id,
            name,
            rack,
            voice: context,
            launch: launches,
        } = lane;
        let launch = |launch: &Launch| {
            let Launch {
                node,
                phase,
                offset,
            } = *launch;
            LaunchDto {
                node: Id::from(node),
                phase: Choice::from(phase),
                offset,
            }
        };
        Self {
            id: Id::from(*id),
            name: Text::from(name),
            rack: Id::from(*rack),
            params: voice(context),
            launch: launches.iter().map(launch).collect(),
        }
    }
}

impl LaneDto {
    fn read(&self, at: &At<'_>) -> Result<Lane, Fault> {
        let launch = at.key("launch").each(&self.launch, |launch, at| {
            Ok(Launch {
                node: launch.node.read(&at.key("node"))?,
                phase: launch.phase.read(&at.key("phase"))?,
                offset: launch.offset,
            })
        })?;
        Ok(Lane {
            id: self.id.read(&at.key("id"))?,
            name: self.name.read(&at.key("name"))?,
            rack: self.rack.read(&at.key("rack"))?,
            voice: read_voice(&self.params, &at.key("params"))?,
            launch,
        })
    }
}

impl From<&Item> for ItemDto {
    fn from(item: &Item) -> Self {
        let what = match item.what() {
            What::Play(Play {
                node,
                phase,
                offset,
                context,
                voice: own,
                exceptions,
            }) => WhatDto::Play(PlayDto {
                node: Id::from(*node),
                phase: Choice::from(*phase),
                offset: *offset,
                context: match *context {
                    ContextMode::Follow => ContextDto::Follow,
                    ContextMode::Own => ContextDto::Own,
                    ContextMode::Instance(instance) => ContextDto::Instance(Id::from(instance)),
                },
                params: voice(own),
                exceptions: notes::write(exceptions),
            }),
            What::Silence => WhatDto::Silence,
        };
        Self {
            id: Id::from(item.id()),
            lane: Id::from(item.lane()),
            start: item.start(),
            length: item.length(),
            what,
        }
    }
}

impl ItemDto {
    fn read(&self, at: &At<'_>) -> Result<Item, Fault> {
        let id = self.id.read(&at.key("id"))?;
        let lane = self.lane.read(&at.key("lane"))?;
        let what = match &self.what {
            WhatDto::Play(play) => at.under(&["what", "play"], |at| play.read(at))?,
            WhatDto::Silence => What::Silence,
        };
        Item::new(id, lane, self.start, self.length, what).at(at)
    }
}

impl PlayDto {
    fn read(&self, at: &At<'_>) -> Result<What, Fault> {
        let context = match &self.context {
            ContextDto::Follow => ContextMode::Follow,
            ContextDto::Own => ContextMode::Own,
            ContextDto::Instance(instance) => {
                ContextMode::Instance(at.under(&["context", "instance"], |at| instance.read(at))?)
            }
        };
        Ok(What::Play(Play {
            node: self.node.read(&at.key("node"))?,
            phase: self.phase.read(&at.key("phase"))?,
            offset: self.offset,
            context,
            voice: read_voice(&self.params, &at.key("params"))?,
            exceptions: notes::read(&self.exceptions, &at.key("exceptions"))?,
        }))
    }
}

impl SettingsDto {
    fn is_empty(&self) -> bool {
        let Self {
            key,
            harmony,
            meter,
            params,
            stand_ins,
            pins,
        } = self;
        key.is_none()
            && harmony.is_none()
            && meter.is_none()
            && params.is_empty()
            && stand_ins.is_empty()
            && pins.is_empty()
    }

    fn write(settings: &Settings, parts: &Parts<'_>) -> Self {
        let Settings {
            conductor,
            stand_ins,
            pins,
        } = settings;
        let stand_in = |(node, stand_in)| StandInDto {
            node: Id::from(node),
            stand_in: Id::from(stand_in),
        };
        let grooves = no_grooves();
        let pin = |(address, value)| {
            // A whole project pins only what it has. A value is its number all the same.
            let kept = parts.spec(address, &grooves);
            PinDto {
                address: AddressDto::from(address),
                value: kept.map_or(Value::Number(value), |spec| Value::keep(&spec, value)),
            }
        };
        Self {
            key: conductor.key.as_ref().map(KeyDto::from),
            harmony: conductor.harmony.map(Id::from),
            meter: conductor.time_signature.map(Written::from),
            params: Params::keep(&ConductorParam::ALL, |param| conductor.get(param)),
            stand_ins: stand_ins.iter().map(stand_in).collect(),
            pins: pins.iter().map(pin).collect(),
        }
    }

    fn read(&self, at: &At<'_>, parts: Option<&Parts<'_>>) -> Result<Settings, Fault> {
        let mut conductor = ConductorContext::default();
        if let Some(key) = &self.key {
            conductor.key = Some(key.read(&at.key("key"))?);
        }
        if let Some(harmony) = &self.harmony {
            conductor.harmony = Some(harmony.read(&at.key("harmony"))?);
        }
        if let Some(meter) = &self.meter {
            conductor.time_signature = Some(meter.read(&at.key("meter"))?);
        }
        let set = |param, value| conductor.set(param, Some(value));
        self.params
            .read(&ConductorParam::ALL, &at.key("params"), set)?;

        let mut stood_in = HashSet::with_capacity(self.stand_ins.len());
        let stand_ins = at.key("stand_ins").each(&self.stand_ins, |written, at| {
            let node = written.node.read(&at.key("node"))?;
            if !stood_in.insert(node) {
                return Err(at.fault(Why::Twice));
            }
            let stand_in = written.stand_in.read(&at.key("stand_in"))?;
            if stand_in == node {
                return Err(at.fault(Why::Unknown));
            }
            Ok((node, stand_in))
        })?;

        let pins = match parts {
            Some(parts) => {
                let grooves = no_grooves();
                let mut pinned = HashSet::with_capacity(self.pins.len());
                at.key("pins").each(&self.pins, |written, at| {
                    let address = written.address.read(&at.key("address"))?;
                    if !pinned.insert(address) {
                        return Err(at.fault(Why::Twice));
                    }
                    let spec = parts.spec(address, &grooves);
                    let spec = spec.ok_or_else(|| at.key("address").fault(ParamError::Absent))?;
                    Ok((address, written.value.read(&spec, &at.key("value"))?))
                })?
            }
            None => Vec::new(),
        };
        Ok(Settings {
            conductor,
            stand_ins: stand_ins.into_iter().collect(),
            pins: pins.into_iter().collect(),
        })
    }
}
