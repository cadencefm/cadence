//! The instruments that are built in: the one a new rack of each kind starts with, the
//! 303, and the voices of the demo song. None reads a file.

use super::cable::{Cable, InPort};
use super::graph::Graph;
use super::modules::{
    EnvModule, FilterModule, LfoModule, LfoShape, Module, ModuleKind, NoiseModule, OutModule,
    SamplerModule, VcaModule, VcoModule,
};
use super::params::{ModuleParam, ZoneParam};
use super::range::{ChokeGroup, KeyRange};
use super::voice::{PitchTracking, VoiceMode, VoiceSettings};
use super::{Instrument, KitName, PanelPin, PartName, Zone};
use cadence_dsp::env::{EnvMode, TriggerMode};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_id::ZoneId;
use cadence_notation::name;

cadence_notation::define_choice_enum! {
    /// The instrument a new rack starts with.
    pub enum RackTemplate {
        Synth => ("synth", "Synth", ["syn", "init", "init_synth"]),
        Sampler => ("sampler", "Sampler", ["smp", "sample", "blank_sampler"]),
        Kit => ("kit", "Kit", ["drums", "blank_kit"]),
        SynthKit => ("synth_kit", "Synth Kit", ["blank_synth_kit", "synth-kit", "drum_synth_kit"]),
        Modular => ("modular", "Modular", ["mod", "blank", "blank_modular", "rack"]),
    }
}

/// The graph of a built-in zone. Each is written out here in full, and is whole.
fn graph(modules: Vec<Module>, cables: Vec<Cable>) -> Graph {
    Graph::new(modules, cables).expect("a built-in graph is whole")
}

/// A built-in instrument of these zones, with these pins on its panel. Each names
/// its zones once and pins only what they have.
fn instrument(
    kit_name: Option<KitName>,
    zones: Vec<(ZoneId, Zone)>,
    pins: Vec<PanelPin>,
) -> Instrument {
    let mut instrument =
        Instrument::new(kit_name, zones).expect("a built-in instrument has its zones");
    instrument
        .set_pins(pins)
        .expect("a built-in panel pins what its instrument has");
    instrument
}

/// The group a kit's hats choke one another in.
const HATS: ChokeGroup = match ChokeGroup::new(1) {
    Some(group) => group,
    None => panic!("there is a first choke group"),
};

impl Instrument {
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
        let zone = Zone::new(
            name!("Synth"),
            graph(
                vec![
                    Module::new(m!(1), name!("VCO 1"), ModuleKind::Vco(VcoModule::default())),
                    Module::new(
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
                    Module::new(m!(3), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                    Module::new(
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
                    Module::new(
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
                    Module::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                    Cable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                    Cable::new(c!(3), m!(3), m!(6), InPort::In, 1.0),
                    Cable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
                    Cable::new(c!(5), m!(5), m!(2), InPort::Cv, 0.0),
                ],
            ),
        );
        instrument(
            None,
            vec![(z!(1), zone)],
            vec![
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
        )
    }

    /// Bare neutral single-zone Sampler Rack:
    /// `Sampler -> Filter (LP12 @ 18.5 kHz) -> VCA -> Out`, `Amp Env -> VCA.Cv`.
    pub fn default_sampler() -> Self {
        let zone = Zone::new(
            name!("Sampler"),
            graph(
                vec![
                    Module::new(
                        m!(1),
                        name!("Sampler"),
                        ModuleKind::Sampler(SamplerModule::default()),
                    ),
                    Module::new(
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
                    Module::new(m!(3), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                    Module::new(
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
                    Module::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                    Cable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                    Cable::new(c!(3), m!(3), m!(5), InPort::In, 1.0),
                    Cable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
                ],
            ),
        );
        instrument(
            None,
            vec![(z!(1), zone)],
            vec![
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
        )
    }

    /// Bare neutral Kit / Multisample Rack with 1 full-range `[Sampler -> Out]` zone
    /// ready for Sample Browser (`B`), `:zone add`, or `:zone import`.
    pub fn default_kit() -> Self {
        instrument(
            Some(name!("Kit")),
            vec![(z!(1), Zone::sample_player(name!("Zone 1")))],
            Vec::new(),
        )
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

        let mut bd = Zone::new(
            name!("BD"),
            graph(
                vec![
                    Module::new(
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
                    Module::new(
                        m!(2),
                        name!("Pitch Env"),
                        one_shot_env(EnvMode::HoldDecay, 0.1, 4.0, 80.0),
                    ),
                    Module::new(
                        m!(3),
                        name!("Body Env"),
                        one_shot_env(EnvMode::Adsr, 0.2, 0.0, 380.0),
                    ),
                    Module::new(
                        m!(4),
                        name!("Body VCA"),
                        ModuleKind::Vca(VcaModule::default()),
                    ),
                    Module::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    Cable::new(c!(1), m!(2), m!(1), InPort::PitchCv, 24.0),
                    Cable::new(c!(2), m!(1), m!(4), InPort::In, 1.0),
                    Cable::new(c!(3), m!(3), m!(4), InPort::Cv, 1.0),
                    Cable::new(c!(4), m!(4), m!(5), InPort::In, 0.90),
                ],
            ),
        );
        bd.set_keys(KeyRange::nearest(36));
        bd.move_root(36);
        bd.set_voice(fixed_voice);

        let mut sd = Zone::new(
            name!("SD"),
            graph(
                vec![
                    Module::new(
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
                    Module::new(
                        m!(2),
                        name!("Snap Pitch"),
                        one_shot_env(EnvMode::HoldDecay, 0.1, 2.0, 26.0),
                    ),
                    Module::new(
                        m!(3),
                        name!("Snappy Wire"),
                        ModuleKind::Noise(NoiseModule {
                            color: NoiseColor::White,
                            highpass_hz: 1_450.0,
                            lowpass_hz: 11_500.0,
                            level: 0.90,
                        }),
                    ),
                    Module::new(
                        m!(4),
                        name!("Snare Env"),
                        one_shot_env(EnvMode::Adsr, 0.2, 0.0, 195.0),
                    ),
                    Module::new(
                        m!(5),
                        name!("Snare VCA"),
                        ModuleKind::Vca(VcaModule::default()),
                    ),
                    Module::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    Cable::new(c!(1), m!(2), m!(1), InPort::PitchCv, 10.0),
                    Cable::new(c!(2), m!(1), m!(5), InPort::In, 0.72),
                    Cable::new(c!(3), m!(3), m!(5), InPort::In, 0.78),
                    Cable::new(c!(4), m!(4), m!(5), InPort::Cv, 1.0),
                    Cable::new(c!(5), m!(5), m!(6), InPort::In, 0.88),
                ],
            ),
        );
        sd.set_keys(KeyRange::nearest(37));
        sd.move_root(37);
        sd.set_voice(fixed_voice);

        let make_hat = |name: PartName, midi: u8, cutoff_hz: f32, decay_ms: f32| {
            let mut zone = Zone::new(
                name,
                graph(
                    vec![
                        Module::new(
                            m!(1),
                            name!("Hat Metal"),
                            ModuleKind::Noise(NoiseModule {
                                color: NoiseColor::White,
                                highpass_hz: 4_800.0,
                                lowpass_hz: 17_200.0,
                                level: 1.0,
                            }),
                        ),
                        Module::new(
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
                        Module::new(
                            m!(3),
                            name!("Hat Env"),
                            one_shot_env(EnvMode::HoldDecay, 0.2, 4.0, decay_ms),
                        ),
                        Module::new(
                            m!(4),
                            name!("Hat VCA"),
                            ModuleKind::Vca(VcaModule::default()),
                        ),
                        Module::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
                    ],
                    vec![
                        Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                        Cable::new(c!(2), m!(2), m!(4), InPort::In, 1.0),
                        Cable::new(c!(3), m!(3), m!(4), InPort::Cv, 1.0),
                        Cable::new(c!(4), m!(4), m!(5), InPort::In, 0.85),
                    ],
                ),
            );
            zone.set_keys(KeyRange::nearest(midi));
            zone.move_root(midi);
            zone.set_choke_group(Some(HATS));
            zone.set_voice(fixed_voice);
            zone
        };

        let ch = make_hat(name!("CH"), 42, 3_600.0, 82.0);
        let oh = make_hat(name!("OH"), 46, 3_000.0, 460.0);

        instrument(
            Some(name!("Synth Kit")),
            vec![(z!(1), bd), (z!(2), sd), (z!(3), ch), (z!(4), oh)],
            vec![
                PanelPin::module(z!(1), m!(1), ModuleParam::FixedHz, Some(name!("BD Tune"))),
                PanelPin::module(z!(1), m!(3), ModuleParam::Decay, Some(name!("BD Decay"))),
                PanelPin::module(z!(2), m!(1), ModuleParam::FixedHz, Some(name!("SD Tune"))),
                PanelPin::module(z!(2), m!(4), ModuleParam::Decay, Some(name!("SD Decay"))),
                PanelPin::module(z!(3), m!(2), ModuleParam::Cutoff, Some(name!("CH Tone"))),
                PanelPin::module(z!(3), m!(3), ModuleParam::Decay, Some(name!("CH Decay"))),
                PanelPin::module(z!(4), m!(2), ModuleParam::Cutoff, Some(name!("OH Tone"))),
                PanelPin::module(z!(4), m!(3), ModuleParam::Decay, Some(name!("OH Decay"))),
            ],
        )
    }

    /// Minimal empty Eurorack canvas (`[Out]`) ready for modular patching from scratch.
    pub fn blank_modular() -> Self {
        let zone = Zone::new(
            name!("Main"),
            graph(
                vec![Module::new(
                    m!(1),
                    name!("Out"),
                    ModuleKind::Out(OutModule::default()),
                )],
                Vec::new(),
            ),
        );
        instrument(None, vec![(z!(1), zone)], Vec::new())
    }

    /// Canonical 6-module Acid TB-303 Rack (`VCO -> AcidFilter -> VCA -> Out`,
    /// `Amp Env -> VCA.Cv`, `Filter Env -> AcidFilter.Cv`) with curated 303 `panel_pins`.
    pub fn acid_303() -> Self {
        let mut zone = Zone::new(
            name!("Acid 303"),
            graph(
                vec![
                    Module::new(
                        m!(1),
                        name!("VCO"),
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Saw,
                            level: 0.85,
                            ..VcoModule::default()
                        }),
                    ),
                    Module::new(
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
                    Module::new(m!(3), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                    Module::new(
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
                    Module::new(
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
                    Module::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                    Cable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                    Cable::new(c!(3), m!(3), m!(6), InPort::In, 1.0),
                    Cable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
                    Cable::new(c!(5), m!(5), m!(2), InPort::Cv, 3.2),
                ],
            ),
        );
        zone.set_voice(
            VoiceSettings::default()
                .with_voice_mode(VoiceMode::Mono)
                .with_legato(true)
                .with_glide_ms(55.0)
                .expect("valid template glide"),
        );
        instrument(
            None,
            vec![(z!(1), zone)],
            vec![
                PanelPin::module(z!(1), m!(1), ModuleParam::Waveform, Some(name!("Wave"))),
                PanelPin::module(z!(1), m!(1), ModuleParam::Tune, Some(name!("Tune"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Resonance, Some(name!("Res"))),
                PanelPin::cable(z!(1), c!(5), Some(name!("Env Mod"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::VelAmount, Some(name!("Accent"))),
                PanelPin::zone(z!(1), ZoneParam::Glide, Some(name!("Glide"))),
            ],
        )
    }

    /// Self-contained dual-VCO mono lead Rack used by `Project::demo()`.
    pub fn demo_lead() -> Self {
        let mut zone = Zone::new(
            name!("Lead"),
            graph(
                vec![
                    Module::new(
                        m!(1),
                        name!("VCO A"),
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Pulse,
                            pulse_width: 0.42,
                            level: 0.65,
                            ..VcoModule::default()
                        }),
                    ),
                    Module::new(
                        m!(2),
                        name!("VCO B"),
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Saw,
                            fine_cents: 5.0,
                            level: 0.30,
                            ..VcoModule::default()
                        }),
                    ),
                    Module::new(
                        m!(3),
                        name!("Sub"),
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            tune_semitones: -12.0,
                            level: 0.05,
                            ..VcoModule::default()
                        }),
                    ),
                    Module::new(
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
                    Module::new(m!(5), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                    Module::new(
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
                    Module::new(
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
                    Module::new(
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
                    Module::new(
                        m!(9),
                        name!("Out"),
                        ModuleKind::Out(OutModule {
                            gain_db: 0.0,
                            pan: 0.0,
                            spread: 0.2,
                        }),
                    ),
                ],
                vec![
                    Cable::new(c!(1), m!(1), m!(4), InPort::In, 1.0),
                    Cable::new(c!(2), m!(2), m!(4), InPort::In, 1.0),
                    Cable::new(c!(3), m!(3), m!(4), InPort::In, 1.0),
                    Cable::new(c!(4), m!(4), m!(5), InPort::In, 1.0),
                    Cable::new(c!(5), m!(5), m!(9), InPort::In, 1.0),
                    Cable::new(c!(6), m!(6), m!(5), InPort::Cv, 1.0),
                    Cable::new(c!(7), m!(7), m!(4), InPort::Cv, 1.0),
                    Cable::new(c!(8), m!(8), m!(1), InPort::PitchCv, 0.07),
                    Cable::new(c!(9), m!(8), m!(1), InPort::PwCv, 0.08),
                ],
            ),
        );
        zone.set_voice(
            VoiceSettings::default()
                .with_voice_mode(VoiceMode::Mono)
                .with_legato(true)
                .with_glide_ms(45.0)
                .expect("valid template glide"),
        );
        instrument(
            None,
            vec![(z!(1), zone)],
            vec![
                PanelPin::module(z!(1), m!(1), ModuleParam::Waveform, Some(name!("Wave"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(4), ModuleParam::Resonance, Some(name!("Res"))),
                PanelPin::cable(z!(1), c!(7), Some(name!("Env Mod"))),
                PanelPin::module(z!(1), m!(6), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(6), ModuleParam::Release, Some(name!("Release"))),
                PanelPin::module(z!(1), m!(9), ModuleParam::Pan, Some(name!("Pan"))),
            ],
        )
    }

    /// Self-contained warm mono bass Rack used by `Project::demo()`.
    pub fn demo_bass() -> Self {
        let mut zone = Zone::new(
            name!("Bass"),
            graph(
                vec![
                    Module::new(
                        m!(1),
                        name!("VCO"),
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            level: 0.90,
                            ..VcoModule::default()
                        }),
                    ),
                    Module::new(
                        m!(2),
                        name!("Sub"),
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            tune_semitones: -12.0,
                            level: 0.18,
                            ..VcoModule::default()
                        }),
                    ),
                    Module::new(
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
                    Module::new(m!(4), name!("VCA"), ModuleKind::Vca(VcaModule::default())),
                    Module::new(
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
                    Module::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    Cable::new(c!(1), m!(1), m!(3), InPort::In, 1.0),
                    Cable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
                    Cable::new(c!(3), m!(3), m!(4), InPort::In, 1.0),
                    Cable::new(c!(4), m!(4), m!(6), InPort::In, 1.0),
                    Cable::new(c!(5), m!(5), m!(4), InPort::Cv, 1.0),
                ],
            ),
        );
        zone.set_voice(
            VoiceSettings::default()
                .with_voice_mode(VoiceMode::Mono)
                .with_legato(true)
                .with_glide_ms(35.0)
                .expect("valid template glide"),
        );
        instrument(
            None,
            vec![(z!(1), zone)],
            vec![
                PanelPin::module(z!(1), m!(3), ModuleParam::Cutoff, Some(name!("Cutoff"))),
                PanelPin::module(z!(1), m!(3), ModuleParam::Drive, Some(name!("Drive"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Decay, Some(name!("Decay"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Release, Some(name!("Release"))),
            ],
        )
    }

    /// Self-contained modular analog kick Rack (Sine VCO + HoldDecay pitch sweep + parallel
    /// post-filter transient click Noise branch) used by `Project::demo()`.
    pub fn demo_kick() -> Self {
        let mut zone = Zone::new(
            name!("Kick"),
            graph(
                vec![
                    Module::new(
                        m!(1),
                        name!("Body VCO"),
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            level: 0.98,
                            ..VcoModule::default()
                        }),
                    ),
                    Module::new(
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
                    Module::new(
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
                    Module::new(
                        m!(4),
                        name!("Body VCA"),
                        ModuleKind::Vca(VcaModule::default()),
                    ),
                    Module::new(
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
                    Module::new(
                        m!(6),
                        name!("Click Noise"),
                        ModuleKind::Noise(NoiseModule {
                            color: NoiseColor::White,
                            highpass_hz: 2_800.0,
                            lowpass_hz: 16_000.0,
                            level: 0.12,
                        }),
                    ),
                    Module::new(
                        m!(7),
                        name!("Click VCA"),
                        ModuleKind::Vca(VcaModule::default()),
                    ),
                    Module::new(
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
                    Module::new(m!(9), name!("Out"), ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    Cable::new(c!(1), m!(2), m!(1), InPort::PitchCv, 31.0),
                    Cable::new(c!(2), m!(1), m!(3), InPort::In, 1.0),
                    Cable::new(c!(3), m!(3), m!(4), InPort::In, 1.0),
                    Cable::new(c!(4), m!(5), m!(4), InPort::Cv, 1.0),
                    Cable::new(c!(5), m!(4), m!(9), InPort::In, 1.0),
                    Cable::new(c!(6), m!(6), m!(7), InPort::In, 1.0),
                    Cable::new(c!(7), m!(8), m!(7), InPort::Cv, 1.0),
                    Cable::new(c!(8), m!(7), m!(9), InPort::In, 1.0),
                ],
            ),
        );
        zone.move_root(33);
        zone.set_voice(VoiceSettings::default().with_pitch_tracking(PitchTracking::Fixed));
        instrument(
            None,
            vec![(z!(1), zone)],
            vec![
                PanelPin::cable(z!(1), c!(1), Some(name!("Sweep"))),
                PanelPin::module(z!(1), m!(2), ModuleParam::Decay, Some(name!("Pitch Dec"))),
                PanelPin::module(z!(1), m!(5), ModuleParam::Decay, Some(name!("Body Dec"))),
                PanelPin::module(z!(1), m!(6), ModuleParam::Level, Some(name!("Click"))),
                PanelPin::module(z!(1), m!(3), ModuleParam::Drive, Some(name!("Drive"))),
            ],
        )
    }
}
