//! Unified Eurorack-style Modular Rack instrument domain model, 11 orthogonal
//! DSP-backed modules, parameter metadata, topological DAG compiler, and bare
//! neutral engine templates.

pub(crate) mod compile;
pub(crate) mod modules;
pub(crate) mod params;
pub(crate) mod templates;
pub(crate) mod types;

#[cfg(test)]
mod tests;

pub use compile::{
    compile_zone_graph, CompiledCable, CompiledOp, CompiledZoneGraph, PATCHBAY_COLUMNS,
};
pub use modules::{
    cable_amount_spec, cable_signal_level, DriveModule, EnvModule, FilterModule, FrameControls,
    FrameValue, LfoModule, LoFiModule, Marker, ModuleKind, ModuleKindTag, NoiseModule, OutModule,
    ResonatorModule, SamplerModule, SamplerParams, VcaModule, VcoModule, OUT_MAX_GAIN_DB,
    OUT_MIN_GAIN_DB,
};
pub use params::{ModuleParam, RackParam, SampleMarker, UpdatePolicy, ZoneParam, LFO_DIVISION};
pub use types::{
    drum_midi, module_sample_key, InPort, LfoShape, ModuleSampleKey, OutPort, PanelPin, PatchCable,
    PitchTracking, RackModule, RackPatch, RackPatchSpec, RackTemplate, RackZone, RackZoneSpec,
    VoiceMode, VoiceSettings, ZoneIds, MAX_CABLES_PER_ZONE, MAX_CHOKE_GROUPS, MAX_MODULES_PER_ZONE,
    MAX_PANEL_PINS, MAX_RESONATORS_PER_ZONE, MAX_ZONES,
};
