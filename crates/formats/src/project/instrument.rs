//! An instrument as a project file writes it: its zones, each a graph of modules and
//! cables, the parameters of the whole, and the controls pinned to its panel.

use crate::params::Params;
use crate::place::{a, At, Placed};
use crate::text::{Choice, Id, Text};
use cadence_id::{CableId, ModuleId, ZoneId};
use cadence_model::store::{Fault, Kind, Why};
use cadence_sound::control::{Control, InstrumentParam, MarkerRef};
use cadence_sound::instrument::{
    Cable, ChokeGroup, Graph, InPort, Instrument, KeyRange, Module, ModuleKind, ModuleKindTag,
    ModuleParam, PanelPin, Playing, RackParam, SampleMarker, SamplerModule, VelocityRange, Zone,
    ZoneParam,
};
use cadence_sound::sample::{SampleSlice, Slices};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InstrumentDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kit_name: Option<Text<64>>,
    params: Params,
    zones: Vec<ZoneDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    panel: Vec<PinDto>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ZoneDto {
    id: Id<ZoneId>,
    name: Text<32>,
    keys: RangeDto<u8>,
    velocities: RangeDto<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choke_group: Option<u8>,
    #[serde(default, skip_serializing_if = "is_false")]
    muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    solo: bool,
    params: Params,
    modules: Vec<ModuleDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cables: Vec<CableDto>,
}

/// A range from its low end up to its high one, both in it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RangeDto<T> {
    low: T,
    high: T,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModuleDto {
    id: Id<ModuleId>,
    name: Text<32>,
    kind: Choice<ModuleKindTag>,
    #[serde(default, skip_serializing_if = "is_false")]
    bypassed: bool,
    params: Params,
    /// What a sampler plays, beside its parameters. No other kind has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sample: Option<SampleDto>,
}

/// The file a sampler plays, the frames of it that it plays and loops, and the slices
/// marked in it. A frame of zero leaves that edge where the sample has it.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "is_open")]
    start: usize,
    #[serde(default, skip_serializing_if = "is_open")]
    end: usize,
    #[serde(default, skip_serializing_if = "is_open")]
    loop_start: usize,
    #[serde(default, skip_serializing_if = "is_open")]
    loop_end: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    slices: Vec<SliceDto>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SliceDto {
    frame: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<Text<48>>,
}

/// A cable from one module's output to an input of another.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CableDto {
    id: Id<CableId>,
    from: Id<ModuleId>,
    to: Id<ModuleId>,
    port: Choice<InPort>,
    amount: f32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinDto {
    control: ControlDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<Text<32>>,
}

/// Something of an instrument that can be driven: a parameter, or an edge of a
/// sampler's window or loop.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ControlDto {
    Param(InstrumentParamDto),
    Marker(MarkerDto),
}

/// One parameter of an instrument, by where it is.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum InstrumentParamDto {
    Rack {
        param: Choice<RackParam>,
    },
    Zone {
        zone: Id<ZoneId>,
        param: Choice<ZoneParam>,
    },
    Module {
        zone: Id<ZoneId>,
        module: Id<ModuleId>,
        param: Choice<ModuleParam>,
    },
    Cable {
        zone: Id<ZoneId>,
        cable: Id<CableId>,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MarkerDto {
    zone: Id<ZoneId>,
    module: Id<ModuleId>,
    marker: Choice<SampleMarker>,
}

fn is_false(flag: &bool) -> bool {
    !flag
}

fn is_open(frame: &usize) -> bool {
    *frame == 0
}

impl From<&Instrument> for InstrumentDto {
    fn from(instrument: &Instrument) -> Self {
        let common = instrument.common();
        let pin = |pin: &PanelPin| PinDto {
            control: ControlDto::from(pin.target),
            label: pin.label.as_ref().map(Text::from),
        };
        Self {
            kit_name: instrument.kit_name().map(Text::from),
            params: Params::keep(&RackParam::ALL, |param| Some(common.param(param))),
            zones: instrument.zones().iter().map(ZoneDto::from).collect(),
            panel: instrument.panel_pins().iter().map(pin).collect(),
        }
    }
}

impl InstrumentDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Instrument, Fault> {
        let zones_at = at.key("zones");
        let zones = zones_at.each(&self.zones, |zone, at| Ok((zone.id.0, zone.read(at)?)))?;
        let kit_name = self.kit_name.as_ref().map(|name| name.0.clone());
        let mut instrument = Instrument::new(kit_name, zones).at(&zones_at)?;
        self.params
            .read(&RackParam::ALL, &at.key("params"), |param, value| {
                instrument.set_param(InstrumentParam::Rack { param }, value)
            })?;
        let pin = |pin: &PinDto| PanelPin {
            target: Control::from(pin.control),
            label: pin.label.as_ref().map(|label| label.0.clone()),
        };
        let pins = self.panel.iter().map(pin).collect();
        instrument.set_pins(pins).at(&at.key("panel"))?;
        Ok(instrument)
    }
}

impl From<&(ZoneId, Zone)> for ZoneDto {
    fn from((id, zone): &(ZoneId, Zone)) -> Self {
        let (keys, velocities, playing) = (zone.keys(), zone.velocities(), zone.playing());
        let graph = zone.graph();
        Self {
            id: Id(*id),
            name: Text::from(zone.name()),
            keys: RangeDto {
                low: keys.low(),
                high: keys.high(),
            },
            velocities: RangeDto {
                low: velocities.low(),
                high: velocities.high(),
            },
            choke_group: zone.choke_group().map(ChokeGroup::number),
            muted: zone.muted(),
            solo: zone.solo(),
            params: Params::keep(&ZoneParam::ALL, |param| Some(playing.param(param))),
            modules: graph.modules().iter().map(ModuleDto::from).collect(),
            cables: graph.cables().iter().map(CableDto::from).collect(),
        }
    }
}

impl ZoneDto {
    fn read(&self, at: &At<'_>) -> Result<Zone, Fault> {
        let modules_at = at.key("modules");
        let modules = modules_at.each(&self.modules, ModuleDto::read)?;
        let cables = self.cables.iter().map(Cable::from).collect();
        let graph = Graph::new(modules, cables).at(at)?;

        let params_at = at.key("params");
        let value = self.params.all(&params_at)?;
        let playing = Playing::with(value).at(&params_at)?;

        let mut zone = Zone::played(self.name.0.clone(), graph, playing);
        let keys = KeyRange::new(self.keys.low, self.keys.high);
        zone.set_keys(a(Kind::Range, keys, &at.key("keys"))?);
        let velocities = VelocityRange::new(self.velocities.low, self.velocities.high);
        zone.set_velocities(a(Kind::Range, velocities, &at.key("velocities"))?);
        if let Some(group) = self.choke_group {
            let group = a(
                Kind::ChokeGroup,
                ChokeGroup::new(group),
                &at.key("choke_group"),
            )?;
            zone.set_choke_group(Some(group));
        }
        zone.set_muted(self.muted);
        zone.set_solo(self.solo);
        Ok(zone)
    }
}

impl From<&Module> for ModuleDto {
    fn from(module: &Module) -> Self {
        let kind = &module.kind;
        let sample = match kind {
            ModuleKind::Sampler(sampler) => Some(SampleDto::from(sampler)),
            _ => None,
        };
        Self {
            id: Id(module.id),
            name: Text::from(&module.name),
            kind: Choice(kind.tag()),
            bypassed: module.bypassed,
            params: Params::keep(kind.params(), |param| kind.param(param)),
            sample,
        }
    }
}

impl ModuleDto {
    fn read(&self, at: &At<'_>) -> Result<Module, Fault> {
        let mut kind = self.kind.0.default_kind();
        let table = kind.params();
        let set = |param, value| kind.set_param(param, value);
        self.params.read(table, &at.key("params"), set)?;
        match (&mut kind, &self.sample) {
            (ModuleKind::Sampler(sampler), Some(sample)) => {
                sample.read(sampler, &at.key("sample"))?
            }
            (_, Some(_)) => return Err(at.fault(Why::NoSuch("sample".into()))),
            (_, None) => {}
        }
        Ok(Module {
            id: self.id.0,
            name: self.name.0.clone(),
            kind,
            bypassed: self.bypassed,
        })
    }
}

impl From<&SamplerModule> for SampleDto {
    fn from(sampler: &SamplerModule) -> Self {
        let slice = |slice: &SampleSlice| SliceDto {
            frame: slice.frame,
            label: slice.label.as_ref().map(Text::from),
        };
        Self {
            path: sampler.path.clone(),
            start: sampler.params.sample_start,
            end: sampler.params.sample_end,
            loop_start: sampler.params.loop_start,
            loop_end: sampler.params.loop_end,
            slices: sampler.slices.iter().map(slice).collect(),
        }
    }
}

impl SampleDto {
    /// Has `sampler` play what this says. Slices that are not in order of frame, each
    /// at a frame of its own, and no more than a sample may have, are a fault.
    fn read(&self, sampler: &mut SamplerModule, at: &At<'_>) -> Result<(), Fault> {
        let slice = |slice: &SliceDto| SampleSlice {
            frame: slice.frame,
            label: slice.label.as_ref().map(|label| label.0.clone()),
        };
        let written: Vec<SampleSlice> = self.slices.iter().map(slice).collect();
        let slices: Slices = written.iter().cloned().collect();
        if *slices != *written {
            return Err(at.key("slices").fault(Kind::Slices));
        }
        sampler.path.clone_from(&self.path);
        sampler.params.sample_start = self.start;
        sampler.params.sample_end = self.end;
        sampler.params.loop_start = self.loop_start;
        sampler.params.loop_end = self.loop_end;
        sampler.slices = slices;
        Ok(())
    }
}

impl From<&Cable> for CableDto {
    fn from(cable: &Cable) -> Self {
        Self {
            id: Id(cable.id),
            from: Id(cable.from_module),
            to: Id(cable.to_module),
            port: Choice(cable.to_port),
            amount: cable.amount,
        }
    }
}

impl From<&CableDto> for Cable {
    fn from(cable: &CableDto) -> Self {
        Self::new(
            cable.id.0,
            cable.from.0,
            cable.to.0,
            cable.port.0,
            cable.amount,
        )
    }
}

impl From<Control> for ControlDto {
    fn from(control: Control) -> Self {
        match control {
            Control::Param(param) => Self::Param(param.into()),
            Control::Marker(at) => Self::Marker(at.into()),
        }
    }
}

impl From<ControlDto> for Control {
    fn from(control: ControlDto) -> Self {
        match control {
            ControlDto::Param(param) => Self::Param(param.into()),
            ControlDto::Marker(at) => Self::Marker(at.into()),
        }
    }
}

impl From<InstrumentParam> for InstrumentParamDto {
    fn from(param: InstrumentParam) -> Self {
        match param {
            InstrumentParam::Rack { param } => Self::Rack {
                param: Choice(param),
            },
            InstrumentParam::Zone { zone, param } => Self::Zone {
                zone: Id(zone),
                param: Choice(param),
            },
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => Self::Module {
                zone: Id(zone),
                module: Id(module),
                param: Choice(param),
            },
            InstrumentParam::Cable { zone, cable } => Self::Cable {
                zone: Id(zone),
                cable: Id(cable),
            },
        }
    }
}

impl From<InstrumentParamDto> for InstrumentParam {
    fn from(param: InstrumentParamDto) -> Self {
        match param {
            InstrumentParamDto::Rack { param } => Self::Rack { param: param.0 },
            InstrumentParamDto::Zone { zone, param } => Self::Zone {
                zone: zone.0,
                param: param.0,
            },
            InstrumentParamDto::Module {
                zone,
                module,
                param,
            } => Self::Module {
                zone: zone.0,
                module: module.0,
                param: param.0,
            },
            InstrumentParamDto::Cable { zone, cable } => Self::Cable {
                zone: zone.0,
                cable: cable.0,
            },
        }
    }
}

impl From<MarkerRef> for MarkerDto {
    fn from(at: MarkerRef) -> Self {
        Self {
            zone: Id(at.zone),
            module: Id(at.module),
            marker: Choice(at.marker),
        }
    }
}

impl From<MarkerDto> for MarkerRef {
    fn from(at: MarkerDto) -> Self {
        Self {
            zone: at.zone.0,
            module: at.module.0,
            marker: at.marker.0,
        }
    }
}
