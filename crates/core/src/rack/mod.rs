//! Compiled backend IR for Eurorack-style Modular Rack instruments: 11 orthogonal
//! DSP-backed modules, parameter metadata, topological DAG compiler, and neutral
//! engine templates targeted by [`crate::eval`]. Authoring lives solely in [`crate::graph`].

pub mod compile;
pub mod modules;
pub mod params;
pub mod templates;
pub mod types;

#[cfg(test)]
mod tests;

pub use crate::dsp::env::EnvMode;
pub use crate::dsp::osc::ideal_waveform;
pub use crate::mixer::DriveMode;
pub use crate::sampler::SampleLoopMode;

pub use compile::{
    compile_zone_graph, CompiledCable, CompiledOp, CompiledZoneGraph, PATCHBAY_COLUMNS,
};
pub use modules::{
    cable_amount_range, cable_default_amount, cable_signal_level, denormalize_cable_amount,
    normalize_cable_amount, scale_wire_to_cable_amount, DriveModule, EnvModule, FilterModule,
    LfoModule, LoFiModule, ModuleKind, ModuleKindTag, NoiseModule, OutModule, ResonatorModule,
    SamplerModule, SamplerParams, VcaModule, VcoModule, OUT_MAX_GAIN_DB, OUT_MIN_GAIN_DB,
};
pub use params::{
    InstrumentParam, ModuleParam, RackParam, ZoneParam, LFO_DIVISIONS, LFO_DIVISION_LABELS,
};
pub use types::{
    drum_midi, module_sample_key, FilterMode, InPort, LfoShape, NoiseColor, OutPort, PatchCable,
    PitchTracking, RackModule, RackPatch, RackZone, ResonatorMode, TriggerMode, UpdatePolicy,
    VoiceMode, VoiceSettings, Waveform, MAX_CABLES_PER_ZONE, MAX_CHOKE_GROUPS,
    MAX_MODULES_PER_ZONE, MAX_RESONATORS_PER_ZONE, MAX_ZONES, MAX_ZONE_MEMBERS,
};
