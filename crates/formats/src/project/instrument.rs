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
    ModuleParam, OutPort, PanelPin, Playing, RackParam, SampleMarker, SamplerModule, SamplerParams,
    VelocityRange, Zone, ZoneParam,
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
    #[serde(default, skip_serializing_if = "crate::json::is_false")]
    muted: bool,
    #[serde(default, skip_serializing_if = "crate::json::is_false")]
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
    #[serde(default, skip_serializing_if = "crate::json::is_false")]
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
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ControlDto {
    Param(InstrumentParamDto),
    Marker(MarkerDto),
}

/// One parameter of an instrument, by where it is.
#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MarkerDto {
    zone: Id<ZoneId>,
    module: Id<ModuleId>,
    marker: Choice<SampleMarker>,
}

fn is_open(frame: &usize) -> bool {
    *frame == 0
}

impl From<&Instrument> for InstrumentDto {
    fn from(instrument: &Instrument) -> Self {
        let common = instrument.common();
        let pin = |pin: &PanelPin| {
            let PanelPin { target, label } = pin;
            PinDto {
                control: ControlDto::from(*target),
                label: label.as_ref().map(Text::from),
            }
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
        let kit_name = match &self.kit_name {
            Some(name) => Some(name.read(&at.key("kit_name"))?),
            None => None,
        };
        let zones_at = at.key("zones");
        let zones = zones_at.each(&self.zones, |zone, at| {
            Ok((zone.id.read(&at.key("id"))?, zone.read(at)?))
        })?;
        let mut instrument = Instrument::new(kit_name, zones).at(&zones_at)?;
        self.params
            .read(&RackParam::ALL, &at.key("params"), |param, value| {
                instrument.set_param(InstrumentParam::Rack { param }, value)
            })?;
        let panel = at.key("panel");
        let pins = panel.each(&self.panel, |pin, at| {
            let label = match &pin.label {
                Some(label) => Some(label.read(&at.key("label"))?),
                None => None,
            };
            let target = pin.control.read(&at.key("control"))?;
            Ok(PanelPin { target, label })
        })?;
        instrument.set_pins(pins).at(&panel)?;
        Ok(instrument)
    }
}

impl From<&(ZoneId, Zone)> for ZoneDto {
    fn from((id, zone): &(ZoneId, Zone)) -> Self {
        let (keys, velocities, playing) = (zone.keys(), zone.velocities(), zone.playing());
        let graph = zone.graph();
        Self {
            id: Id::from(*id),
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
        let name = self.name.read(&at.key("name"))?;
        let modules = at.key("modules").each(&self.modules, ModuleDto::read)?;
        let cables = at.key("cables").each(&self.cables, CableDto::read)?;
        let graph = Graph::new(modules, cables).at(at)?;

        let params_at = at.key("params");
        let value = self.params.all(&params_at)?;
        let playing = Playing::with(value).at(&params_at)?;

        let mut zone = Zone::played(name, graph, playing);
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
        let Module {
            id,
            name,
            kind,
            bypassed,
        } = module;
        let sample = match kind {
            ModuleKind::Sampler(sampler) => Some(SampleDto::from(sampler)),
            _ => None,
        };
        Self {
            id: Id::from(*id),
            name: Text::from(name),
            kind: Choice::from(kind.tag()),
            bypassed: *bypassed,
            params: Params::keep(kind.params(), |param| kind.param(param)),
            sample,
        }
    }
}

impl ModuleDto {
    fn read(&self, at: &At<'_>) -> Result<Module, Fault> {
        let id = self.id.read(&at.key("id"))?;
        let name = self.name.read(&at.key("name"))?;
        let mut kind = self.kind.read(&at.key("kind"))?.default_kind();
        let table = kind.params();
        let set = |param, value| kind.set_param(param, value);
        self.params.read(table, &at.key("params"), set)?;
        match (&mut kind, &self.sample) {
            (ModuleKind::Sampler(sampler), Some(sample)) => {
                sample.read(sampler, &at.key("sample"))?
            }
            (_, Some(_)) => return Err(at.key("sample").fault(Why::Unknown)),
            (_, None) => {}
        }
        Ok(Module {
            id,
            name,
            kind,
            bypassed: self.bypassed,
        })
    }
}

impl From<&SamplerModule> for SampleDto {
    fn from(sampler: &SamplerModule) -> Self {
        let SamplerModule {
            path,
            params,
            slices,
        } = sampler;
        // The rest of how a sampler plays are parameters of its module, written with
        // them.
        let SamplerParams {
            sample_start,
            sample_end,
            loop_start,
            loop_end,
            root_midi: _,
            coarse_semitones: _,
            fine_cents: _,
            loop_mode: _,
            loop_xfade_ms: _,
            one_shot: _,
            level: _,
        } = *params;
        let slice = |slice: &SampleSlice| {
            let SampleSlice { frame, label } = slice;
            SliceDto {
                frame: *frame,
                label: label.as_ref().map(Text::from),
            }
        };
        Self {
            path: path.clone(),
            start: sample_start,
            end: sample_end,
            loop_start,
            loop_end,
            slices: slices.iter().map(slice).collect(),
        }
    }
}

impl SampleDto {
    /// Has `sampler` play what this says. Slices that are not in order of frame, each
    /// at a frame of its own, and no more than a sample may have, are a fault.
    fn read(&self, sampler: &mut SamplerModule, at: &At<'_>) -> Result<(), Fault> {
        let slices_at = at.key("slices");
        let written = slices_at.each(&self.slices, |slice, at| {
            let label = match &slice.label {
                Some(label) => Some(label.read(&at.key("label"))?),
                None => None,
            };
            Ok(SampleSlice {
                frame: slice.frame,
                label,
            })
        })?;
        let slices: Slices = written.iter().cloned().collect();
        if *slices != *written {
            return Err(slices_at.fault(Kind::Slices));
        }
        // The rest of how it plays are its module's parameters, read before it.
        let SamplerParams {
            root_midi,
            coarse_semitones,
            fine_cents,
            loop_mode,
            loop_xfade_ms,
            one_shot,
            level,
            sample_start: _,
            sample_end: _,
            loop_start: _,
            loop_end: _,
        } = sampler.params;
        *sampler = SamplerModule {
            path: self.path.clone(),
            params: SamplerParams {
                root_midi,
                coarse_semitones,
                fine_cents,
                sample_start: self.start,
                sample_end: self.end,
                loop_mode,
                loop_start: self.loop_start,
                loop_end: self.loop_end,
                loop_xfade_ms,
                one_shot,
                level,
            },
            slices,
        };
        Ok(())
    }
}

impl From<&Cable> for CableDto {
    fn from(cable: &Cable) -> Self {
        // A module has one output, so a cable is written by where it goes.
        let Cable {
            id,
            from_module,
            from_port: OutPort::Out,
            to_module,
            to_port,
            amount,
        } = *cable;
        Self {
            id: Id::from(id),
            from: Id::from(from_module),
            to: Id::from(to_module),
            port: Choice::from(to_port),
            amount,
        }
    }
}

impl CableDto {
    fn read(&self, at: &At<'_>) -> Result<Cable, Fault> {
        Ok(Cable {
            id: self.id.read(&at.key("id"))?,
            from_module: self.from.read(&at.key("from"))?,
            from_port: OutPort::Out,
            to_module: self.to.read(&at.key("to"))?,
            to_port: self.port.read(&at.key("port"))?,
            amount: self.amount,
        })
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

impl ControlDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Control, Fault> {
        Ok(match self {
            Self::Param(param) => Control::Param(param.read(&at.key("param"))?),
            Self::Marker(marker) => Control::Marker(marker.read(&at.key("marker"))?),
        })
    }
}

impl From<InstrumentParam> for InstrumentParamDto {
    fn from(param: InstrumentParam) -> Self {
        match param {
            InstrumentParam::Rack { param } => Self::Rack {
                param: Choice::from(param),
            },
            InstrumentParam::Zone { zone, param } => Self::Zone {
                zone: Id::from(zone),
                param: Choice::from(param),
            },
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => Self::Module {
                zone: Id::from(zone),
                module: Id::from(module),
                param: Choice::from(param),
            },
            InstrumentParam::Cable { zone, cable } => Self::Cable {
                zone: Id::from(zone),
                cable: Id::from(cable),
            },
        }
    }
}

impl InstrumentParamDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<InstrumentParam, Fault> {
        Ok(match self {
            Self::Rack { param } => InstrumentParam::Rack {
                param: at.under(&["rack", "param"], |at| param.read(at))?,
            },
            Self::Zone { zone, param } => InstrumentParam::Zone {
                zone: at.under(&["zone", "zone"], |at| zone.read(at))?,
                param: at.under(&["zone", "param"], |at| param.read(at))?,
            },
            Self::Module {
                zone,
                module,
                param,
            } => InstrumentParam::Module {
                zone: at.under(&["module", "zone"], |at| zone.read(at))?,
                module: at.under(&["module", "module"], |at| module.read(at))?,
                param: at.under(&["module", "param"], |at| param.read(at))?,
            },
            Self::Cable { zone, cable } => InstrumentParam::Cable {
                zone: at.under(&["cable", "zone"], |at| zone.read(at))?,
                cable: at.under(&["cable", "cable"], |at| cable.read(at))?,
            },
        })
    }
}

impl From<MarkerRef> for MarkerDto {
    fn from(marker: MarkerRef) -> Self {
        let MarkerRef {
            zone,
            module,
            marker,
        } = marker;
        Self {
            zone: Id::from(zone),
            module: Id::from(module),
            marker: Choice::from(marker),
        }
    }
}

impl MarkerDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<MarkerRef, Fault> {
        Ok(MarkerRef {
            zone: self.zone.read(&at.key("zone"))?,
            module: self.module.read(&at.key("module"))?,
            marker: self.marker.read(&at.key("marker"))?,
        })
    }
}
