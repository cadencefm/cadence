//! Zero-disk-I/O bare neutral engine templates (`default_synth`, `default_sampler`,
//! `default_kit`, `blank_modular`) and canonical modular Rack builders (`acid_303`,
//! and self-contained demo voices).

use super::range::{ChokeGroup, KeyRange};
use crate::instrument::modules::{
    EnvModule, FilterModule, LfoModule, ModuleKind, NoiseModule, OutModule, SamplerModule,
    VcaModule, VcoModule,
};
use crate::instrument::params::ModuleParam;
use crate::instrument::types::{
    InPort, LfoShape, PanelPin, PartName, PatchCable, PitchTracking, RackModule, RackPatch,
    RackPatchSpec, RackTemplate, RackZone, RackZoneSpec, VoiceMode, VoiceSettings,
};
use crate::instrument::ZoneParam;
use cadence_dsp::env::{EnvMode, TriggerMode};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;

use cadence_id::ZoneId;
use cadence_notation::name;

fn build_zone(spec: RackZoneSpec) -> RackZone {
    RackZone::from_spec(spec).expect("built-in template zone must be valid")
}

fn build_patch(spec: RackPatchSpec) -> RackPatch {
    RackPatch::from_spec(spec).expect("built-in template patch must be valid")
}

/// The group a kit's hats choke one another in.
const HATS: ChokeGroup = match ChokeGroup::new(1) {
    Some(group) => group,
    None => panic!("there is a first choke group"),
};

impl RackPatch {
    /// Construct the bare neutral engine template for `template` (zero disk I/O).
    pub fn from_template(template: RackTemplate) -> Self {
        match template {
            RackTemplate::Synth => Self::default_synth(),
            RackTemplate::Sampler => Self::default_sampler(),
            RackTemplate::Kit => Self::default_kit(),
            RackTemplate::SynthKit => Self::default_synth_kit(),
            RackTemplate::Modular => Self::blank_modular(),
        }
    }

    /// Bare neutral subtractive synth Rack:
    /// `VCO 1 (Saw) -> Filter (LP12) -> VCA -> Out`, `Amp Env -> VCA.Cv`, `Filter Env -> Filter.Cv`,
    /// with curated top-level `panel_pins`.
    pub fn default_synth() -> Self {
        let zone = build_zone(RackZoneSpec {
            name: name!("Synth"),
            modules: vec![
                RackModule::new(m!(1), name!("VCO 1"), ModuleKind::Vco(VcoModule::default())),
                RackModule::new(
                    m!(2),
                    name!("Filter"),
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 7_000.0,
                        resonance: 0.12,
                        drive: 0.05,
                        key_tracking: 0.0,
                        vel_amount: 0.0,
                        mix: 1.0,
                    }),
                ),
                RackModule::new(m!(3), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    m!(4),
                    name!("Amp Env"),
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
                    m!(5),
                    name!("Filter Env"),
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
                RackModule::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                PatchCable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                PatchCable::new(c!(3), m!(3), m!(6), InPort::In, 1.0),
                PatchCable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
                PatchCable::new(c!(5), m!(5), m!(2), InPort::Cv, 0.0),
            ],
            ..RackZoneSpec::default()
        });
        build_patch(RackPatchSpec {
            zones: vec![zone],
            panel_pins: vec![
                PanelPin::module(z!(1), m!(2), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Resonance, Some(name!("Res"))),
                PanelPin::cable(z!(1), c!(5), Some(name!("Env Mod"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Drive, Some(name!("Drive"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Attack, Some(name!("Attack"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Sustain, Some(name!("Sustain"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Release, Some(name!("Release"))),
                PanelPin::module(z!(1), m!(6), ModuleParam::Pan, Some(name!("Pan"))),
                PanelPin::module(z!(1), m!(1), ModuleParam::Waveform, Some(name!("Wave"))),
            ],
            ..RackPatchSpec::default()
        })
    }

    /// Bare neutral single-zone Sampler Rack:
    /// `Sampler -> Filter (LP12 @ 18.5 kHz) -> VCA -> Out`, `Amp Env -> VCA.Cv`.
    pub fn default_sampler() -> Self {
        let zone = build_zone(RackZoneSpec {
            name: name!("Sampler"),
            modules: vec![
                RackModule::new(
                    m!(1),
                    name!("Sampler"),
                    ModuleKind::Sampler(SamplerModule::default()),
                ),
                RackModule::new(
                    m!(2),
                    name!("Filter"),
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 18_500.0,
                        resonance: 0.08,
                        drive: 0.0,
                        key_tracking: 0.0,
                        vel_amount: 0.0,
                        mix: 1.0,
                    }),
                ),
                RackModule::new(m!(3), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    m!(4),
                    name!("Amp Env"),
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
                RackModule::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                PatchCable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                PatchCable::new(c!(3), m!(3), m!(5), InPort::In, 1.0),
                PatchCable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
            ],
            ..RackZoneSpec::default()
        });
        build_patch(RackPatchSpec {
            zones: vec![zone],
            panel_pins: vec![
                PanelPin::module(z!(1), m!(1), ModuleParam::RootMidi, Some(name!("Root"))),
                PanelPin::module(z!(1), m!(1), ModuleParam::CoarseTune, Some(name!("Coarse"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Resonance, Some(name!("Res"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Attack, Some(name!("Attack"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Sustain, Some(name!("Sustain"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Release, Some(name!("Release"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Pan, Some(name!("Pan"))),
            ],
            ..RackPatchSpec::default()
        })
    }

    /// Bare neutral Kit / Multisample Rack with 1 full-range `[Sampler -> Out]` zone
    /// ready for Sample Browser (`B`), `:zone add`, or `:zone import`.
    pub fn default_kit() -> Self {
        build_patch(RackPatchSpec {
            kit_name: Some(name!("Kit")),
            zones: vec![RackZone::blank_sample(z!(1), name!("Zone 1"))],
            ..RackPatchSpec::default()
        })
    }

    /// Pure-synthesis 4-zone starter Drum Kit (`BD` 36, `SD` 37, `CH` 42, `OH` 46 with
    /// `CH`/`OH` choking one another, curated `panel_pins`, and zero `Sampler` modules).
    pub fn default_synth_kit() -> Self {
        let fixed_voice = VoiceSettings::default().with_pitch_tracking(PitchTracking::Fixed);
        let one_shot_env = |mode: EnvMode, attack_ms: f32, hold_ms: f32, decay_ms: f32| {
            ModuleKind::Env(EnvModule {
                mode,
                attack_ms,
                hold_ms,
                decay_ms,
                sustain: 0.0,
                release_ms: 20.0,
                trigger_mode: TriggerMode::OneShot,
                delay_ms: 0.0,
                bursts: 1,
                burst_spacing_ms: 10.0,
            })
        };

        let bd = build_zone(RackZoneSpec {
            id: z!(1),
            name: name!("BD"),
            keys: KeyRange::nearest(36),
            root_midi: 36,
            voice: fixed_voice,
            modules: vec![
                RackModule::new(
                    m!(1),
                    name!("Kick Core"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Triangle,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 52.0,
                        level: 0.95,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(2),
                    name!("Pitch Env"),
                    one_shot_env(EnvMode::HoldDecay, 0.1, 4.0, 80.0),
                ),
                RackModule::new(
                    m!(3),
                    name!("Body Env"),
                    one_shot_env(EnvMode::Adsr, 0.2, 0.0, 380.0),
                ),
                RackModule::new(
                    m!(4),
                    name!("Body VCA"),
                    ModuleKind::Vca(VcaModule::default()),
                ),
                RackModule::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(2), m!(1), InPort::PitchCv, 24.0),
                PatchCable::new(c!(2), m!(1), m!(4), InPort::In, 1.0),
                PatchCable::new(c!(3), m!(3), m!(4), InPort::Cv, 1.0),
                PatchCable::new(c!(4), m!(4), m!(5), InPort::In, 0.90),
            ],
            ..RackZoneSpec::default()
        });

        let sd = build_zone(RackZoneSpec {
            id: z!(2),
            name: name!("SD"),
            keys: KeyRange::nearest(37),
            root_midi: 37,
            voice: fixed_voice,
            modules: vec![
                RackModule::new(
                    m!(1),
                    name!("Shell VCO"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Triangle,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 176.0,
                        level: 0.85,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(2),
                    name!("Snap Pitch"),
                    one_shot_env(EnvMode::HoldDecay, 0.1, 2.0, 26.0),
                ),
                RackModule::new(
                    m!(3),
                    name!("Snappy Wire"),
                    ModuleKind::Noise(NoiseModule {
                        color: NoiseColor::White,
                        highpass_hz: 1_450.0,
                        lowpass_hz: 11_500.0,
                        level: 0.90,
                    }),
                ),
                RackModule::new(
                    m!(4),
                    name!("Snare Env"),
                    one_shot_env(EnvMode::Adsr, 0.2, 0.0, 195.0),
                ),
                RackModule::new(
                    m!(5),
                    name!("Snare VCA"),
                    ModuleKind::Vca(VcaModule::default()),
                ),
                RackModule::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(2), m!(1), InPort::PitchCv, 10.0),
                PatchCable::new(c!(2), m!(1), m!(5), InPort::In, 0.72),
                PatchCable::new(c!(3), m!(3), m!(5), InPort::In, 0.78),
                PatchCable::new(c!(4), m!(4), m!(5), InPort::Cv, 1.0),
                PatchCable::new(c!(5), m!(5), m!(6), InPort::In, 0.88),
            ],
            ..RackZoneSpec::default()
        });

        let make_hat = |id: ZoneId, name: PartName, midi: u8, cutoff_hz: f32, decay_ms: f32| {
            build_zone(RackZoneSpec {
                id,
                name,
                keys: KeyRange::nearest(midi),
                root_midi: midi,
                choke_group: Some(HATS),
                voice: fixed_voice,
                modules: vec![
                    RackModule::new(
                        m!(1),
                        name!("Hat Metal"),
                        ModuleKind::Noise(NoiseModule {
                            color: NoiseColor::White,
                            highpass_hz: 4_800.0,
                            lowpass_hz: 17_200.0,
                            level: 1.0,
                        }),
                    ),
                    RackModule::new(
                        m!(2),
                        name!("Hat HPF"),
                        ModuleKind::Filter(FilterModule {
                            mode: FilterMode::HighPass,
                            cutoff_hz,
                            resonance: 0.16,
                            drive: 0.0,
                            key_tracking: 0.0,
                            vel_amount: 0.0,
                            mix: 1.0,
                        }),
                    ),
                    RackModule::new(
                        m!(3),
                        name!("Hat Env"),
                        one_shot_env(EnvMode::HoldDecay, 0.2, 4.0, decay_ms),
                    ),
                    RackModule::new(
                        m!(4),
                        name!("Hat VCA"),
                        ModuleKind::Vca(VcaModule::default()),
                    ),
                    RackModule::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                cables: vec![
                    PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                    PatchCable::new(c!(2), m!(2), m!(4), InPort::In, 1.0),
                    PatchCable::new(c!(3), m!(3), m!(4), InPort::Cv, 1.0),
                    PatchCable::new(c!(4), m!(4), m!(5), InPort::In, 0.85),
                ],
                ..RackZoneSpec::default()
            })
        };

        let ch = make_hat(z!(3), name!("CH"), 42, 3_600.0, 82.0);
        let oh = make_hat(z!(4), name!("OH"), 46, 3_000.0, 460.0);

        build_patch(RackPatchSpec {
            kit_name: Some(name!("Synth Kit")),
            zones: vec![bd, sd, ch, oh],
            panel_pins: vec![
                PanelPin::module(z!(1), m!(1), ModuleParam::FixedHz, Some(name!("BD Tune"))),
                PanelPin::module(z!(1), m!(3), ModuleParam::Decay, Some(name!("BD Decay"))),
                PanelPin::module(z!(2), m!(1), ModuleParam::FixedHz, Some(name!("SD Tune"))),
                PanelPin::module(z!(2), m!(4), ModuleParam::Decay, Some(name!("SD Decay"))),
                PanelPin::module(z!(3), m!(2), ModuleParam::Cutoff, Some(name!("CH Tone"))),
                PanelPin::module(z!(3), m!(3), ModuleParam::Decay, Some(name!("CH Decay"))),
                PanelPin::module(z!(4), m!(2), ModuleParam::Cutoff, Some(name!("OH Tone"))),
                PanelPin::module(z!(4), m!(3), ModuleParam::Decay, Some(name!("OH Decay"))),
            ],
            ..RackPatchSpec::default()
        })
    }

    /// Minimal empty Eurorack canvas (`[Out]`) ready for modular patching from scratch.
    pub fn blank_modular() -> Self {
        let zone = build_zone(RackZoneSpec {
            name: name!("Main"),
            modules: vec![RackModule::new(
                m!(1),
                name!("Out"),
                ModuleKind::Out(OutModule::default()),
            )],
            ..RackZoneSpec::default()
        });
        build_patch(RackPatchSpec {
            zones: vec![zone],
            ..RackPatchSpec::default()
        })
    }

    /// Canonical 6-module Acid TB-303 Rack (`VCO -> AcidFilter -> VCA -> Out`,
    /// `Amp Env -> VCA.Cv`, `Filter Env -> AcidFilter.Cv`) with curated 303 `panel_pins`.
    pub fn acid_303() -> Self {
        let zone = build_zone(RackZoneSpec {
            name: name!("Acid 303"),
            voice: VoiceSettings::default()
                .with_voice_mode(VoiceMode::Mono)
                .with_legato(true)
                .with_glide_ms(55.0)
                .expect("valid template glide"),
            modules: vec![
                RackModule::new(
                    m!(1),
                    name!("VCO"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Saw,
                        level: 0.85,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(2),
                    name!("Acid Filter"),
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::AcidLowPass,
                        cutoff_hz: 320.0,
                        resonance: 0.68,
                        drive: 0.25,
                        key_tracking: 0.15,
                        vel_amount: 2.2,
                        mix: 1.0,
                    }),
                ),
                RackModule::new(m!(3), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    m!(4),
                    name!("Amp Env"),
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
                    m!(5),
                    name!("Filter Env"),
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
                RackModule::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                PatchCable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                PatchCable::new(c!(3), m!(3), m!(6), InPort::In, 1.0),
                PatchCable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
                PatchCable::new(c!(5), m!(5), m!(2), InPort::Cv, 3.2),
            ],
            ..RackZoneSpec::default()
        });
        build_patch(RackPatchSpec {
            zones: vec![zone],
            panel_pins: vec![
                PanelPin::module(z!(1), m!(1), ModuleParam::Waveform, Some(name!("Wave"))),
                PanelPin::module(z!(1), m!(1), ModuleParam::Tune, Some(name!("Tune"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Resonance, Some(name!("Res"))),
                PanelPin::cable(z!(1), c!(5), Some(name!("Env Mod"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::VelAmount, Some(name!("Accent"))),
                PanelPin::zone(z!(1), ZoneParam::Glide, Some(name!("Glide"))),
            ],
            ..RackPatchSpec::default()
        })
    }

    /// Self-contained dual-VCO mono lead Rack used by `Project::demo()`.
    pub fn demo_lead() -> Self {
        let zone = build_zone(RackZoneSpec {
            name: name!("Lead"),
            voice: VoiceSettings::default()
                .with_voice_mode(VoiceMode::Mono)
                .with_legato(true)
                .with_glide_ms(45.0)
                .expect("valid template glide"),
            modules: vec![
                RackModule::new(
                    m!(1),
                    name!("VCO A"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Pulse,
                        pulse_width: 0.42,
                        level: 0.65,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(2),
                    name!("VCO B"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Saw,
                        fine_cents: 5.0,
                        level: 0.30,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(3),
                    name!("Sub"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        tune_semitones: -12.0,
                        level: 0.05,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(4),
                    name!("Filter"),
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 5_000.0,
                        resonance: 0.18,
                        drive: 0.05,
                        key_tracking: 0.0,
                        vel_amount: 0.0,
                        mix: 1.0,
                    }),
                ),
                RackModule::new(m!(5), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    m!(6),
                    name!("Amp Env"),
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 3.0,
                        hold_ms: 0.0,
                        decay_ms: 220.0,
                        sustain: 0.65,
                        release_ms: 240.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(
                    m!(7),
                    name!("Filter Env"),
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 2.0,
                        hold_ms: 0.0,
                        decay_ms: 250.0,
                        sustain: 0.0,
                        release_ms: 150.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(
                    m!(8),
                    name!("LFO"),
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::Sine,
                        rate_hz: 5.0,
                        sync: false,
                        division_steps: 16.0,
                        retrigger: true,
                        bipolar: true,
                    }),
                ),
                RackModule::new(
                    m!(9),
                    name!("Out"),
                    ModuleKind::Out(OutModule {
                        gain_db: 0.0,
                        pan: 0.0,
                        spread: 0.2,
                    }),
                ),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(1), m!(4), InPort::In, 1.0),
                PatchCable::new(c!(2), m!(2), m!(4), InPort::In, 1.0),
                PatchCable::new(c!(3), m!(3), m!(4), InPort::In, 1.0),
                PatchCable::new(c!(4), m!(4), m!(5), InPort::In, 1.0),
                PatchCable::new(c!(5), m!(5), m!(9), InPort::In, 1.0),
                PatchCable::new(c!(6), m!(6), m!(5), InPort::Cv, 1.0),
                PatchCable::new(c!(7), m!(7), m!(4), InPort::Cv, 1.0),
                PatchCable::new(c!(8), m!(8), m!(1), InPort::PitchCv, 0.07),
                PatchCable::new(c!(9), m!(8), m!(1), InPort::PwCv, 0.08),
            ],
            ..RackZoneSpec::default()
        });
        build_patch(RackPatchSpec {
            zones: vec![zone],
            panel_pins: vec![
                PanelPin::module(z!(1), m!(1), ModuleParam::Waveform, Some(name!("Wave"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Resonance, Some(name!("Res"))),
                PanelPin::cable(z!(1), c!(7), Some(name!("Env Mod"))),
                PanelPin::module(z!(1), m!(6), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(6), ModuleParam::Release, Some(name!("Release"))),
                PanelPin::module(z!(1), m!(9), ModuleParam::Pan, Some(name!("Pan"))),
            ],
            ..RackPatchSpec::default()
        })
    }

    /// Self-contained warm mono bass Rack used by `Project::demo()`.
    pub fn demo_bass() -> Self {
        let zone = build_zone(RackZoneSpec {
            name: name!("Bass"),
            voice: VoiceSettings::default()
                .with_voice_mode(VoiceMode::Mono)
                .with_legato(true)
                .with_glide_ms(35.0)
                .expect("valid template glide"),
            modules: vec![
                RackModule::new(
                    m!(1),
                    name!("VCO"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        level: 0.90,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(2),
                    name!("Sub"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        tune_semitones: -12.0,
                        level: 0.18,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(3),
                    name!("Filter"),
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 950.0,
                        resonance: 0.08,
                        drive: 0.16,
                        key_tracking: 0.0,
                        vel_amount: 0.0,
                        mix: 1.0,
                    }),
                ),
                RackModule::new(m!(4), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    m!(5),
                    name!("Amp Env"),
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 3.0,
                        hold_ms: 0.0,
                        decay_ms: 220.0,
                        sustain: 0.9,
                        release_ms: 120.0,
                        trigger_mode: TriggerMode::Gate,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(1), m!(3), InPort::In, 1.0),
                PatchCable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                PatchCable::new(c!(3), m!(3), m!(4), InPort::In, 1.0),
                PatchCable::new(c!(4), m!(4), m!(6), InPort::In, 1.0),
                PatchCable::new(c!(5), m!(5), m!(4), InPort::Cv, 1.0),
            ],
            ..RackZoneSpec::default()
        });
        build_patch(RackPatchSpec {
            zones: vec![zone],
            panel_pins: vec![
                PanelPin::module(z!(1), m!(3), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(3), ModuleParam::Drive, Some(name!("Drive"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Release, Some(name!("Release"))),
            ],
            ..RackPatchSpec::default()
        })
    }

    /// Self-contained modular analog kick Rack (Sine VCO + HoldDecay pitch sweep + parallel
    /// post-filter transient click Noise branch) used by `Project::demo()`.
    pub fn demo_kick() -> Self {
        let zone = build_zone(RackZoneSpec {
            name: name!("Kick"),
            root_midi: 33,
            voice: VoiceSettings::default().with_pitch_tracking(PitchTracking::Fixed),
            modules: vec![
                RackModule::new(
                    m!(1),
                    name!("Body VCO"),
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        level: 0.98,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    m!(2),
                    name!("Pitch Env"),
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::HoldDecay,
                        attack_ms: 0.1,
                        hold_ms: 0.0,
                        decay_ms: 52.0,
                        sustain: 0.0,
                        release_ms: 20.0,
                        trigger_mode: TriggerMode::OneShot,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(
                    m!(3),
                    name!("Filter"),
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 11_000.0,
                        resonance: 0.05,
                        drive: 0.12,
                        key_tracking: 0.0,
                        vel_amount: 0.0,
                        mix: 1.0,
                    }),
                ),
                RackModule::new(
                    m!(4),
                    name!("Body VCA"),
                    ModuleKind::Vca(VcaModule::default()),
                ),
                RackModule::new(
                    m!(5),
                    name!("Amp Env"),
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 0.4,
                        hold_ms: 0.0,
                        decay_ms: 340.0,
                        sustain: 0.0,
                        release_ms: 45.0,
                        trigger_mode: TriggerMode::OneShot,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(
                    m!(6),
                    name!("Click Noise"),
                    ModuleKind::Noise(NoiseModule {
                        color: NoiseColor::White,
                        highpass_hz: 2_800.0,
                        lowpass_hz: 16_000.0,
                        level: 0.12,
                    }),
                ),
                RackModule::new(
                    m!(7),
                    name!("Click VCA"),
                    ModuleKind::Vca(VcaModule::default()),
                ),
                RackModule::new(
                    m!(8),
                    name!("Click Env"),
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 0.1,
                        hold_ms: 0.0,
                        decay_ms: 7.0,
                        sustain: 0.0,
                        release_ms: 5.0,
                        trigger_mode: TriggerMode::OneShot,
                        delay_ms: 0.0,
                        bursts: 1,
                        burst_spacing_ms: 10.0,
                    }),
                ),
                RackModule::new(m!(9), name!("Out"), ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(c!(1), m!(2), m!(1), InPort::PitchCv, 31.0),
                PatchCable::new(c!(2), m!(1), m!(3), InPort::In, 1.0),
                PatchCable::new(c!(3), m!(3), m!(4), InPort::In, 1.0),
                PatchCable::new(c!(4), m!(5), m!(4), InPort::Cv, 1.0),
                PatchCable::new(c!(5), m!(4), m!(9), InPort::In, 1.0),
                PatchCable::new(c!(6), m!(6), m!(7), InPort::In, 1.0),
                PatchCable::new(c!(7), m!(8), m!(7), InPort::Cv, 1.0),
                PatchCable::new(c!(8), m!(7), m!(9), InPort::In, 1.0),
            ],
            ..RackZoneSpec::default()
        });
        build_patch(RackPatchSpec {
            zones: vec![zone],
            panel_pins: vec![
                PanelPin::cable(z!(1), c!(1), Some(name!("Sweep"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Decay, Some(name!("Pitch Dec"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Decay, Some(name!("Body Dec"))),
                PanelPin::module(z!(1), m!(6), ModuleParam::Level, Some(name!("Click"))),
                PanelPin::module(z!(1), m!(3), ModuleParam::Drive, Some(name!("Drive"))),
            ],
            ..RackPatchSpec::default()
        })
    }
}
