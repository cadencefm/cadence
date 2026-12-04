//! Zero-disk-I/O bare neutral engine templates (`default_synth`, `default_sampler`,
//! `default_kit`, `blank_modular`) and canonical modular Rack builders (`acid_303`).

use crate::dsp::env::EnvMode;
use crate::rack::modules::{
    EnvModule, FilterModule, ModuleKind, OutModule, SamplerModule, VcaModule, VcoModule,
};
use crate::rack::types::{
    FilterMode, InPort, PatchCable, PitchTracking, RackModule, RackPatch, RackZone, TriggerMode,
    VoiceMode, VoiceSettings, Waveform,
};

impl RackPatch {
    /// Bare neutral subtractive synth Rack:
    /// `VCO 1 (Saw) -> Filter (LP12) -> VCA -> Out`, `Amp Env -> VCA.Cv`, `Filter Env -> Filter.Cv`.
    pub fn default_synth() -> Self {
        let zone = RackZone {
            id: 1,
            name: "Synth".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            choke_scope_id: None,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(1, "VCO 1", ModuleKind::Vco(VcoModule::default())),
                RackModule::new(
                    2,
                    "Filter",
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 7_000.0,
                        resonance: 0.12,
                        drive: 0.05,
                        key_tracking: 0.0,
                        vel_amount: 0.0,
                        mix: 1.0,
                        ..FilterModule::default()
                    }),
                ),
                RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    4,
                    "Amp Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 4.0,
                        hold_ms: 0.0,
                        decay_ms: 250.0,
                        sustain: 0.7,
                        release_ms: 180.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(
                    5,
                    "Filter Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 2.0,
                        hold_ms: 0.0,
                        decay_ms: 300.0,
                        sustain: 0.0,
                        release_ms: 150.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(6, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 3, InPort::In, 1.0),
                PatchCable::new(3, 3, 6, InPort::In, 1.0),
                PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
                PatchCable::new(5, 5, 2, InPort::Cv, 0.0),
            ],
        };
        Self {
            kit_name: String::new(),
            zones: vec![zone],
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
        }
    }

    /// Bare neutral single-zone Sampler Rack:
    /// `Sampler -> Filter (LP12 @ 18.5 kHz) -> VCA -> Out`, `Amp Env -> VCA.Cv`.
    pub fn default_sampler() -> Self {
        let zone = RackZone {
            id: 1,
            name: "Sampler".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            choke_scope_id: None,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(1, "Sampler", ModuleKind::Sampler(SamplerModule::default())),
                RackModule::new(
                    2,
                    "Filter",
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 18_500.0,
                        resonance: 0.08,
                        drive: 0.0,
                        key_tracking: 0.0,
                        vel_amount: 0.0,
                        mix: 1.0,
                        ..FilterModule::default()
                    }),
                ),
                RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    4,
                    "Amp Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 1.5,
                        hold_ms: 0.0,
                        decay_ms: 350.0,
                        sustain: 0.85,
                        release_ms: 140.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 3, InPort::In, 1.0),
                PatchCable::new(3, 3, 5, InPort::In, 1.0),
                PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
            ],
        };
        Self {
            kit_name: String::new(),
            zones: vec![zone],
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
        }
    }

    /// Bare neutral Kit / Multisample Rack with 1 full-range `[Sampler -> Out]` zone.
    pub fn default_kit() -> Self {
        Self {
            kit_name: "Kit".into(),
            zones: vec![RackZone::blank_sample(1, "Zone 1")],
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
        }
    }

    /// Minimal empty Eurorack canvas (`[Out]`) ready for modular patching from scratch.
    pub fn blank_modular() -> Self {
        let zone = RackZone {
            id: 1,
            name: "Main".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            choke_scope_id: None,
            voice: VoiceSettings::default(),
            modules: vec![RackModule::new(
                1,
                "Out",
                ModuleKind::Out(OutModule::default()),
            )],
            cables: Vec::new(),
        };
        Self {
            kit_name: String::new(),
            zones: vec![zone],
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
        }
    }

    /// Canonical 6-module Acid TB-303 Rack (`VCO -> AcidFilter -> VCA -> Out`,
    /// `Amp Env -> VCA.Cv`, `Filter Env -> AcidFilter.Cv`).
    pub fn acid_303() -> Self {
        let zone = RackZone {
            id: 1,
            name: "Acid 303".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            choke_scope_id: None,
            voice: VoiceSettings {
                voice_mode: VoiceMode::Mono,
                legato: true,
                glide_ms: 55.0,
                pitch_tracking: PitchTracking::Chromatic,
                phase_reset: true,
            },
            modules: vec![
                RackModule::new(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Saw,
                        level: 0.85,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    2,
                    "Acid Filter",
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::AcidLowPass,
                        cutoff_hz: 320.0,
                        resonance: 0.68,
                        drive: 0.25,
                        key_tracking: 0.15,
                        vel_amount: 2.2,
                        mix: 1.0,
                        ..FilterModule::default()
                    }),
                ),
                RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    4,
                    "Amp Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 1.5,
                        hold_ms: 0.0,
                        decay_ms: 360.0,
                        sustain: 0.45,
                        release_ms: 55.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(
                    5,
                    "Filter Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 1.0,
                        hold_ms: 0.0,
                        decay_ms: 260.0,
                        sustain: 0.0,
                        release_ms: 60.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(6, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 3, InPort::In, 1.0),
                PatchCable::new(3, 3, 6, InPort::In, 1.0),
                PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
                PatchCable::new(5, 5, 2, InPort::Cv, 3.2),
            ],
        };
        Self {
            kit_name: String::new(),
            zones: vec![zone],
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
        }
    }
}
