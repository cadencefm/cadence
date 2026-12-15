//! The voice as a whole: the order its modules run in, starting a note and taking one
//! over, what a note holds, following a zone, how long a voice lives, modules passed
//! by, loops, and playing without the heap.

use super::fixture::{
    acid_zone, adjust, body_and_noise_zone, build_zone, c, cable, default_synth_zone,
    gliding_mono_note, held_voice_following_an_edited_zone, lfo_swept_filter_zone, m, module, of,
    panned, sample_key, sampler, sounding, spec, start, synthetic_sample, tuned,
};
use super::*;
use crate::heap_probe::assert_no_heap_operations;
use cadence_dsp::env::{EnvMode, TriggerMode};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::resonator::ResonatorMode;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_dsp::saturate::{DriveMode, VOICE_GUARD_CEILING, VOICE_GUARD_KNEE};
use cadence_dsp::tempo::Bpm;
use cadence_sound::instrument::{
    DriveModule, EnvModule, FilterModule, Graph, LfoModule, LfoShape, LoFiModule, Module,
    ModuleKind, NoiseModule, OutModule, PitchTracking, ResonatorModule, SamplerParams, VcaModule,
    VcoModule, VoiceMode,
};

/// A VCO through a filter, a long resonator and a drive into a VCA an envelope closes.
fn gated_chain_zone() -> Zone {
    build_zone(
        vec![
            module(1, "Osc", ModuleKind::Vco(VcoModule::default())),
            module(
                2,
                "LPF",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 2400.0,
                    resonance: 0.4,
                    drive: 0.25,
                    ..FilterModule::default()
                }),
            ),
            module(
                3,
                "Res",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Bar,
                    decay_ms: 4000.0,
                    mix: 0.35,
                    ..ResonatorModule::default()
                }),
            ),
            module(
                4,
                "Drv",
                ModuleKind::Drive(DriveModule {
                    mode: DriveMode::Tape,
                    drive: 0.45,
                    asymmetry: 0.15,
                    ..DriveModule::default()
                }),
            ),
            module(5, "AmpVca", ModuleKind::Vca(VcaModule::default())),
            module(
                6,
                "AmpEnv",
                ModuleKind::Env(EnvModule {
                    attack_ms: 1.0,
                    decay_ms: 20.0,
                    sustain: 0.8,
                    release_ms: 25.0,
                    ..EnvModule::default()
                }),
            ),
            module(7, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
            cable(3, 3, 4, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
            cable(5, 6, 5, InPort::Cv, 1.0),
            cable(6, 5, 7, InPort::In, 1.0),
        ],
    )
}

/// A burst of noise through a VCA that closes in ten milliseconds, into a plate.
fn struck_plate(decay_ms: f32, brightness: f32) -> Zone {
    build_zone(
        vec![
            module(1, "Strike", ModuleKind::Noise(NoiseModule::default())),
            module(2, "StrikeVca", ModuleKind::Vca(VcaModule::default())),
            module(
                3,
                "StrikeEnv",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.5,
                    hold_ms: 0.0,
                    decay_ms: 10.0,
                    sustain: 0.0,
                    release_ms: 10.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(
                4,
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms,
                    brightness,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
        ],
    )
}

/// A burst of noise into a plate, put out 36 dB down.
fn quiet_struck_plate() -> Zone {
    build_zone(
        vec![
            module(1, "Noise", ModuleKind::Noise(NoiseModule::default())),
            module(2, "StrikeVca", ModuleKind::Vca(VcaModule::default())),
            module(
                3,
                "StrikeEnv",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.5,
                    decay_ms: 10.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(
                4,
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 1200.0,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(
                5,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: -36.0,
                    ..OutModule::default()
                }),
            ),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
        ],
    )
}

/// A sine into a VCA of gain two that feeds itself twice over.
fn runaway_zone(out_gain_db: f32, out_pan: f32) -> Zone {
    build_zone(
        vec![
            module(
                1,
                "Sine",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "LoopVCA",
                ModuleKind::Vca(VcaModule {
                    gain: 2.0,
                    bias: 0.0,
                }),
            ),
            module(
                3,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: out_gain_db,
                    pan: out_pan,
                    spread: 0.0,
                }),
            ),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 2, InPort::In, 2.0), // z-1 +200% self-feedback (4x loop gain)
            cable(3, 2, 3, InPort::In, 1.0),
        ],
    )
}

/// A saw through a lowpass at 45 Hz and a VCA an envelope opens.
fn saw_through_a_closed_filter() -> Zone {
    build_zone(
        vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    level: 0.9,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "Env",
                ModuleKind::Env(EnvModule {
                    attack_ms: 1.0,
                    decay_ms: 50.0,
                    sustain: 1.0,
                    release_ms: 20.0,
                    ..EnvModule::default()
                }),
            ),
            module(
                3,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 45.0,
                    resonance: 0.0,
                    ..FilterModule::default()
                }),
            ),
            module(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 3, InPort::In, 1.0),
            cable(2, 3, 4, InPort::In, 1.0),
            cable(3, 2, 4, InPort::Cv, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
        ],
    )
}

/// A zone that sounds through a module of this kind, set away from its defaults.
fn zone_around(tag: ModuleKindTag) -> Zone {
    let fast_env = || EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        hold_ms: 0.0,
        decay_ms: 40.0,
        sustain: 0.65,
        release_ms: 20.0,
        trigger_mode: TriggerMode::Gate,
        delay_ms: 0.0,
        bursts: 1,
        burst_spacing_ms: 10.0,
    };
    let base_vco = || VcoModule {
        waveform: Waveform::Saw,
        unison_voices: 3,
        unison_detune_cents: 14.0,
        unison_width: 0.8,
        level: 0.75,
        ..VcoModule::default()
    };
    match tag {
        ModuleKindTag::Vco => build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(base_vco())),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(3, "Env", ModuleKind::Env(fast_env())),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Sampler => build_zone(
            vec![
                module(
                    1,
                    "Sampler",
                    sampler(
                        Some("./test.wav"),
                        SamplerParams {
                            sample_start: 0,
                            sample_end: 2048,
                            loop_mode: SampleLoopMode::Forward,
                            loop_start: 128,
                            loop_end: 1800,
                            one_shot: false,
                            ..SamplerParams::default()
                        },
                    ),
                ),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(3, "Env", ModuleKind::Env(fast_env())),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Noise => build_zone(
            vec![
                module(
                    1,
                    "Noise",
                    ModuleKind::Noise(NoiseModule {
                        color: NoiseColor::Pink,
                        highpass_hz: 120.0,
                        lowpass_hz: 9_000.0,
                        level: 0.7,
                    }),
                ),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(3, "Env", ModuleKind::Env(fast_env())),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Env => build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(base_vco())),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(
                    3,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::HoldDecay,
                        hold_ms: 4.0,
                        decay_ms: 45.0,
                        delay_ms: 2.0,
                        bursts: 3,
                        burst_spacing_ms: 8.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..fast_env()
                    }),
                ),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Lfo => build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(base_vco())),
                module(
                    2,
                    "LFO",
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::SampleHold,
                        rate_hz: 9.0,
                        sync: false,
                        retrigger: true,
                        ..LfoModule::default()
                    }),
                ),
                module(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(4, "Env", ModuleKind::Env(fast_env())),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 3, InPort::In, 1.0),
                cable(2, 2, 1, InPort::PitchCv, 0.35),
                cable(3, 4, 3, InPort::Cv, 1.0),
                cable(4, 3, 5, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Filter => build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(base_vco())),
                module(
                    2,
                    "Filter",
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::AcidLowPass,
                        cutoff_hz: 700.0,
                        resonance: 0.65,
                        drive: 0.4,
                        vel_amount: 2.5,
                        ..FilterModule::default()
                    }),
                ),
                module(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(4, "Env", ModuleKind::Env(fast_env())),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 4, 2, InPort::Cv, 2.0),
                cable(3, 2, 3, InPort::In, 1.0),
                cable(4, 4, 3, InPort::Cv, 1.0),
                cable(5, 3, 5, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Vca => build_zone(
            vec![
                module(1, "Carrier", ModuleKind::Vco(base_vco())),
                module(
                    2,
                    "Mod",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        tune_semitones: 7.0,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    3,
                    "Ring",
                    ModuleKind::Vca(VcaModule {
                        bias: 0.15,
                        ..VcaModule::default()
                    }),
                ),
                module(4, "Amp", ModuleKind::Vca(VcaModule::default())),
                module(5, "Env", ModuleKind::Env(fast_env())),
                module(6, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 3, InPort::In, 1.0),
                cable(2, 2, 3, InPort::Cv, 1.0),
                cable(3, 3, 4, InPort::In, 1.0),
                cable(4, 5, 4, InPort::Cv, 1.0),
                cable(5, 4, 6, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Drive => build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(base_vco())),
                module(
                    2,
                    "Drive",
                    ModuleKind::Drive(DriveModule {
                        mode: DriveMode::Fold,
                        drive: 0.72,
                        asymmetry: 0.4,
                        tone_hz: 6_500.0,
                        output_db: -2.0,
                        mix: 0.8,
                    }),
                ),
                module(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(4, "Env", ModuleKind::Env(fast_env())),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 2, 3, InPort::In, 1.0),
                cable(3, 4, 3, InPort::Cv, 1.0),
                cable(4, 3, 5, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::LoFi => build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(base_vco())),
                module(
                    2,
                    "LoFi",
                    ModuleKind::LoFi(LoFiModule {
                        bits: 6.5,
                        rate_hz: 5_400.0,
                        mix: 0.85,
                    }),
                ),
                module(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(4, "Env", ModuleKind::Env(fast_env())),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 2, 3, InPort::In, 1.0),
                cable(3, 4, 3, InPort::Cv, 1.0),
                cable(4, 3, 5, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Resonator => build_zone(
            vec![
                module(1, "Noise", ModuleKind::Noise(NoiseModule::default())),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(
                    3,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        attack_ms: 0.5,
                        decay_ms: 12.0,
                        sustain: 0.0,
                        release_ms: 10.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..fast_env()
                    }),
                ),
                module(
                    4,
                    "Resonator",
                    ModuleKind::Resonator(ResonatorModule {
                        mode: ResonatorMode::Plate,
                        decay_ms: 90.0,
                        brightness: 0.65,
                        structure: 0.45,
                        position: 0.3,
                        mix: 1.0,
                        ..ResonatorModule::default()
                    }),
                ),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        ),
        ModuleKindTag::Out => build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(base_vco())),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(3, "Env", ModuleKind::Env(fast_env())),
                module(
                    4,
                    "Out",
                    ModuleKind::Out(OutModule {
                        gain_db: 3.0,
                        pan: -0.35,
                        spread: 0.6,
                    }),
                ),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
            ],
        ),
    }
}

/// A zone for every kind of module and every mode a module or a zone has, and one with
/// loops, each by name. The flag says to take the note over halfway.
fn every_kind_and_mode() -> Vec<(String, Zone, bool)> {
    let mut cases: Vec<(String, Zone, bool)> = Vec::new();
    // Exhaustive ModuleKindTag::ALL.
    for &tag in ModuleKindTag::ALL {
        cases.push((format!("ModuleKind::{tag:?}"), zone_around(tag), false));
    }
    // Exhaustive FilterMode::ALL.
    for mode in FilterMode::ALL {
        let mut z = zone_around(ModuleKindTag::Filter);
        adjust(&mut z, 2, |kind| {
            if let ModuleKind::Filter(flt) = kind {
                flt.mode = mode;
            }
        });

        cases.push((format!("FilterMode::{mode:?}"), z, false));
    }
    // Exhaustive DriveMode::ALL.
    for mode in DriveMode::ALL {
        let mut z = zone_around(ModuleKindTag::Drive);
        adjust(&mut z, 2, |kind| {
            if let ModuleKind::Drive(drv) = kind {
                drv.mode = mode;
            }
        });

        cases.push((format!("DriveMode::{mode:?}"), z, false));
    }
    // Exhaustive SampleLoopMode::ALL.
    for loop_mode in SampleLoopMode::ALL {
        let mut z = zone_around(ModuleKindTag::Sampler);
        adjust(&mut z, 1, |kind| {
            if let ModuleKind::Sampler(smp) = kind {
                smp.params.loop_mode = loop_mode;
                smp.params.one_shot = loop_mode == SampleLoopMode::Off;
            }
        });
        cases.push((format!("SampleLoopMode::{loop_mode:?}"), z, false));
    }
    // Exhaustive VoiceMode::ALL (including Mono legato glide).
    for &voice_mode in VoiceMode::ALL {
        let mut z = zone_around(ModuleKindTag::Filter);
        let glide_ms = if voice_mode == VoiceMode::Mono {
            24.0
        } else {
            0.0
        };
        z.set_voice(
            z.playing()
                .voice()
                .with_voice_mode(voice_mode)
                .with_glide_ms(glide_ms)
                .unwrap(),
        );
        cases.push((
            format!("VoiceMode::{voice_mode:?}"),
            z,
            voice_mode == VoiceMode::Mono,
        ));
    }
    // Exhaustive ResonatorMode::ALL.
    for res_mode in ResonatorMode::ALL {
        let mut z = zone_around(ModuleKindTag::Resonator);
        adjust(&mut z, 4, |kind| {
            if let ModuleKind::Resonator(res) = kind {
                res.mode = res_mode;
            }
        });

        cases.push((format!("ResonatorMode::{res_mode:?}"), z, false));
    }
    // Feedback z^-1 loop topology (VCO self-FM + Filter -> Drive -> Filter.In).
    let fb_zone = build_zone(
        vec![
            module(1, "VCO", ModuleKind::Vco(VcoModule::default())),
            module(
                2,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    cutoff_hz: 1_100.0,
                    resonance: 0.72,
                    ..FilterModule::default()
                }),
            ),
            module(
                3,
                "Drive",
                ModuleKind::Drive(DriveModule {
                    mode: DriveMode::Tape,
                    drive: 0.7,
                    ..DriveModule::default()
                }),
            ),
            module(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            module(5, "Env", ModuleKind::Env(EnvModule::default())),
            module(6, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 1, InPort::FmIn, 0.3),
            cable(2, 1, 2, InPort::In, 1.0),
            cable(3, 2, 3, InPort::In, 1.0),
            cable(4, 3, 2, InPort::In, 0.8),
            cable(5, 3, 4, InPort::In, 1.0),
            cable(6, 5, 4, InPort::Cv, 1.0),
            cable(7, 4, 6, InPort::In, 1.0),
        ],
    );
    cases.push(("FeedbackTopology".into(), fb_zone, false));
    cases
}

/// Plays one note of a zone on two voices, one a frame at a time and one in blocks,
/// with the zone followed, the note taken over if asked and then let go on the way. The
/// two agree on every frame and on when they end. Gives the loudest frame.
fn played_both_ways(
    name: &str,
    zspec: &ZoneTriggerSpec<'_>,
    test_legato: bool,
    frame_voice: &mut ModularVoice,
    block_voice: &mut ModularVoice,
    bank: &SampleBank,
) -> f32 {
    let zone = zspec.zone;
    let mut peak = 0.0_f32;
    let mut blk_buf = [[0.0_f32; 2]; 64];
    let mut ref_buf = [[0.0_f32; 2]; 64];
    let onset = start(60, Some(640));
    frame_voice.stage(zspec).start(onset);
    block_voice.stage(zspec).start(onset);

    let chunks = [1usize, 7, 13, 64, 31, 64, 19, 64, 64, 64];
    for (ci, &chunk) in chunks.iter().enumerate() {
        if ci == 3 {
            frame_voice.set_bpm(Bpm::clamped(128.0));
            block_voice.set_bpm(Bpm::clamped(128.0));
            frame_voice.follow_zone(zone, panned(zone, 0.1), Common::default());
            block_voice.follow_zone(zone, panned(zone, 0.1), Common::default());
        }
        if ci == 5 && test_legato {
            let next_note = start(67, Some(320));
            frame_voice.stage(zspec).take_over(next_note, true);
            block_voice.stage(zspec).take_over(next_note, true);
        }
        if ci == 7 {
            frame_voice.note_off();
            block_voice.note_off();
        }

        let mut ref_written = 0usize;
        for slot in ref_buf.iter_mut().take(chunk) {
            if !frame_voice.is_active() {
                break;
            }
            *slot = frame_voice.next_frame(of(bank));
            ref_written += 1;
        }
        let blk_written = block_voice.render_block(of(bank), &mut blk_buf[..chunk]);
        assert_eq!(
            blk_written, ref_written,
            "{name} chunk {ci} ({chunk}): written mismatch {blk_written} vs {ref_written}"
        );
        assert_eq!(
            block_voice.is_active(),
            frame_voice.is_active(),
            "{name} chunk {ci}: active flag mismatch"
        );
        for i in 0..blk_written {
            let b = blk_buf[i];
            let r = ref_buf[i];
            assert!(
                b[0].is_finite()
                    && b[1].is_finite()
                    && b[0].abs() < VOICE_GUARD_CEILING as f32 * 2.0
                    && b[1].abs() < VOICE_GUARD_CEILING as f32 * 2.0,
                "{name} chunk {ci} frame {i}: non-finite or unbounded {b:?}"
            );
            assert_eq!(
                [b[0].to_bits(), b[1].to_bits()],
                [r[0].to_bits(), r[1].to_bits()],
                "{name} chunk {ci} frame {i}: render_block {b:?} != next_frame {r:?}"
            );
            peak = peak.max(b[0].abs()).max(b[1].abs());
        }
    }
    peak
}

/// A short burst through a VCA into each mode of resonator, of filter and of drive, each
/// by name. The flag says the module rings on after the burst.
fn closed_vca_into_each_processor() -> Vec<(String, Zone, bool)> {
    let short_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 0.5,
        decay_ms: 8.0,
        sustain: 0.0,
        release_ms: 5.0,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    };

    let mut post_vca_zones: Vec<(String, Zone, bool)> = Vec::new();
    // Post-VCA Resonator across every ResonatorMode::ALL.
    for mode in ResonatorMode::ALL {
        let z = build_zone(
            vec![
                module(1, "Noise", ModuleKind::Noise(NoiseModule::default())),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(3, "Env", ModuleKind::Env(short_env)),
                module(
                    4,
                    "Resonator",
                    ModuleKind::Resonator(ResonatorModule {
                        mode,
                        decay_ms: 140.0,
                        brightness: 0.5,
                        structure: 0.4,
                        mix: 1.0,
                        ..ResonatorModule::default()
                    }),
                ),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        );
        post_vca_zones.push((format!("PostVca::Resonator::{mode:?}"), z, true));
    }
    // Post-VCA resonant Filter across every FilterMode::ALL.
    for mode in FilterMode::ALL {
        let z = build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(VcoModule::default())),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(3, "Env", ModuleKind::Env(short_env)),
                module(
                    4,
                    "Filter",
                    ModuleKind::Filter(FilterModule {
                        mode,
                        cutoff_hz: 600.0,
                        resonance: 0.88,
                        ..FilterModule::default()
                    }),
                ),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        );
        let expect_ring = mode != FilterMode::LowPass6;
        post_vca_zones.push((format!("PostVca::Filter::{mode:?}"), z, expect_ring));
    }
    // Post-VCA Drive across every DriveMode::ALL + LoFi.
    for mode in DriveMode::ALL {
        let z = build_zone(
            vec![
                module(1, "VCO", ModuleKind::Vco(VcoModule::default())),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(3, "Env", ModuleKind::Env(short_env)),
                module(
                    4,
                    "Drive",
                    ModuleKind::Drive(DriveModule {
                        mode,
                        drive: 0.6,
                        ..DriveModule::default()
                    }),
                ),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        );
        post_vca_zones.push((format!("PostVca::Drive::{mode:?}"), z, false));
    }
    post_vca_zones
}

/// Plays a short note of a zone in blocks, without the heap, until the voice ends or a
/// second and a half has gone by. Gives the loudest frame after the envelope is done.
fn rung_out(voice: &mut ModularVoice, zone: &Zone, bank: &SampleBank) -> f32 {
    let sr = 48_000.0;
    let mut blk = [[0.0_f32; 2]; 64];
    let env_done_frames = (sr * 0.012) as usize;
    let max_retire_frames = (sr * 1.5) as usize;
    let zspec = spec(zone, sr, 120.0);
    let mut total = 0usize;
    let mut post_env_peak = 0.0_f32;

    assert_no_heap_operations(|| {
        voice.stage(&zspec).start(start(60, Some(240)));
        while voice.is_active() && total < max_retire_frames {
            let n = voice.render_block(of(bank), &mut blk);
            for frame in &blk[..n] {
                assert!(frame[0].is_finite() && frame[1].is_finite());
                if total >= env_done_frames {
                    post_env_peak = post_env_peak.max(frame[0].abs()).max(frame[1].abs());
                }
                total += 1;
            }
        }
    });
    post_env_peak
}

#[test]
fn the_order_modules_run_in_does_not_depend_on_the_order_they_were_added() {
    let forward = default_synth_zone();
    let mut modules = forward.graph().modules().to_vec();
    let mut cables = forward.graph().cables().to_vec();
    modules.reverse();
    cables.reverse();
    let mut reversed = forward.clone();
    *reversed.graph_mut() = Graph::new(modules, cables).unwrap();

    let g_fwd = forward.graph().compiled();
    let g_rev = reversed.graph().compiled();
    assert_eq!(g_fwd.ops().len(), g_rev.ops().len());
    for (a, b) in g_fwd.ops().iter().zip(g_rev.ops().iter()) {
        assert_eq!(a.module_id, b.module_id);
        assert_eq!(a.kind, b.kind);
    }

    let mut v_fwd = sounding(&spec(&forward, 48_000.0, 120.0), start(60, Some(2400)));
    let mut v_rev = sounding(&spec(&reversed, 48_000.0, 120.0), start(60, Some(2400)));
    let bank = SampleBank::default();
    let mut energy = 0.0;
    for _ in 0..8000 {
        let a = v_fwd.next_frame(of(&bank));
        let b = v_rev.next_frame(of(&bank));
        assert_eq!(a, b);
        energy += f64::from(a[0] * a[0]);
    }
    assert!(energy > 1.0);
}

#[test]
fn a_note_is_played_from_its_start_to_a_choke_without_the_heap() {
    let zone = acid_zone();
    let mut voice = ModularVoice::idle(48_000.0);
    let bank = SampleBank::default();

    assert_no_heap_operations(|| {
        let onset = start(48, Some(4800));
        let mut staged = voice.stage(&spec(&zone, 48_000.0, 120.0));
        staged.dial(m(2), ModuleParam::Cutoff, 0.4, true);
        staged.cable(c(5), 0.75, true);
        staged.start(onset);
        for _ in 0..1024 {
            let f = voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
        }
        voice.set_bpm(Bpm::clamped(128.0));
        voice.follow_zone(&zone, zone.playing(), Common::default());
        voice
            .stage(&spec(&zone, 48_000.0, 128.0))
            .take_over(start(55, None), true);
        for _ in 0..1024 {
            let f = voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
        }
        voice.note_off();
        voice.choke();
        for _ in 0..512 {
            let f = voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
        }
    });
}

#[test]
fn a_resonant_filter_fed_back_through_a_drive_stays_bounded_until_it_is_released() {
    let bank = SampleBank::default();
    // Extreme positive feedback loop (`Filter -> Drive -> Filter.In` at +2.0 gain, res 0.95)
    // must never blow up to NaN/Inf across sample rates and must silence on force_release().
    let fb_zone = build_zone(
        vec![
            module(1, "VCO", ModuleKind::Vco(VcoModule::default())),
            module(
                2,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 1_200.0,
                    resonance: 0.95,
                    drive: 0.6,
                    ..FilterModule::default()
                }),
            ),
            module(
                3,
                "Drive",
                ModuleKind::Drive(DriveModule {
                    mode: DriveMode::Fold,
                    drive: 0.9,
                    asymmetry: 0.4,
                    output_db: 6.0,
                    ..DriveModule::default()
                }),
            ),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
            cable(3, 3, 2, InPort::In, 2.0), // z-1 +200% feedback!
            cable(4, 3, 4, InPort::In, 1.0),
        ],
    );
    let g_fb = fb_zone.graph().compiled();
    assert!(g_fb.has_feedback());
    for sr in [8_000.0, 44_100.0, 48_000.0, 96_000.0] {
        let mut v = sounding(&spec(&fb_zone, sr, 120.0), start(60, None));
        for _ in 0..4096 {
            let f = v.next_frame(of(&bank));
            assert!(
                f[0].is_finite()
                    && f[1].is_finite()
                    && f[0].abs() < VOICE_GUARD_CEILING as f32
                    && f[1].abs() < VOICE_GUARD_CEILING as f32
            );
        }
        v.force_release();
        for _ in 0..(sr * 2.1) as usize {
            let f = v.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            if !v.is_active() {
                break;
            }
        }
        assert!(
            !v.is_active(),
            "feedback voice must terminate after force_release at sr={sr}"
        );
    }
}

#[test]
fn a_voice_sounds_until_the_last_envelope_that_decides_its_length_is_done() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let zone = body_and_noise_zone();
    let g = zone.graph().compiled();
    assert_eq!(
        g.lifetime_envs().len(),
        2,
        "both BodyEnv and NoiseEnv gate lifetime"
    );

    let mut voice = sounding(&spec(&zone, sr, 120.0), start(48, Some(100)));
    // Advance 100 ms (4800 frames): BodyEnv (5 ms) is done, NoiseEnv (300 ms) is still active!
    for _ in 0..4800 {
        voice.next_frame(of(&bank));
    }
    assert!(
        voice.is_active(),
        "post-filter NoiseEnv must keep voice alive"
    );
}

#[test]
fn a_legato_take_over_glides_from_the_pitch_the_voice_was_at() {
    let (sr, bank) = (48_000.0, SampleBank::default());
    let (_, next_zone, mut voice) = gliding_mono_note();
    voice
        .stage(&spec(&next_zone, sr, 120.0))
        .take_over(start(50, None), true);
    assert_eq!(voice.current_note_pitch(), 38.0);
    voice.next_frame(of(&bank));
    assert!(voice.current_note_pitch() > 38.0 && voice.current_note_pitch() < 50.0);
    for _ in 0..7199 {
        voice.next_frame(of(&bank));
    }
    assert!((voice.current_note_pitch() - 50.0).abs() < 0.1);
}

#[test]
fn a_take_over_of_a_releasing_voice_sounds_again_and_glides_on() {
    let (sr, bank) = (48_000.0, SampleBank::default());
    let (zone, next_zone, mut voice) = gliding_mono_note();
    voice
        .stage(&spec(&next_zone, sr, 120.0))
        .take_over(start(50, None), true);
    for _ in 0..7200 {
        voice.next_frame(of(&bank));
    }
    // Let the note go, then take over while it releases: the glide carries on and the
    // envelope attacks from the level it is at.
    voice.note_off();
    for _ in 0..200 {
        voice.next_frame(of(&bank));
    }
    assert!(voice.is_releasing());
    voice
        .stage(&spec(&zone, sr, 120.0))
        .take_over(start(38, None), true);
    assert!(!voice.is_releasing());
    assert!(voice.current_note_pitch() > 49.0);
    voice.next_frame(of(&bank));
    assert!(voice.current_note_pitch() < 50.0 && voice.current_note_pitch() > 38.0);
}

#[test]
fn a_cable_amount_a_note_holds_stays_while_the_zone_moves() {
    let voice = held_voice_following_an_edited_zone();
    let place = voice
        .graph()
        .and_then(|graph| graph.cable_index_for_id(c(5)));
    assert!(
        (voice.cable_target[place.unwrap()] - 2.0).abs() < 1e-4,
        "a held cable amount must stay while the voice follows the zone"
    );
}

#[test]
fn extreme_settings_stay_within_full_scale_at_every_rate_until_released() {
    let bank = SampleBank::default();
    let mut zone = acid_zone();
    adjust(&mut zone, 1, |kind| {
        if let ModuleKind::Vco(vco) = kind {
            vco.unison_voices = 7;
            vco.unison_detune_cents = 50.0;
            vco.unison_width = 1.0;
        }
    });

    adjust(&mut zone, 2, |kind| {
        if let ModuleKind::Filter(flt) = kind {
            flt.resonance = 0.95;
            flt.drive = 1.0;
            flt.vel_amount = 4.0;
        }
    });

    adjust(&mut zone, 4, |kind| {
        if let ModuleKind::Env(amp) = kind {
            amp.release_ms = 10.0;
        }
    });

    for sr in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0, 384_000.0] {
        let mut voice = sounding(
            &ZoneTriggerSpec {
                common: tuned(24.0),
                ..spec(&zone, sr, 300.0)
            },
            start(127, None),
        );
        for _ in 0..1000 {
            let f = voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite() && f[0].abs() <= 1.0 && f[1].abs() <= 1.0);
        }
        voice.force_release();
        for _ in 0..(sr * 2.1) as usize {
            let f = voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            if !voice.is_active() {
                break;
            }
        }
        assert!(!voice.is_active(), "voice latched at sr={sr}");
    }
}

#[test]
fn a_zone_with_no_envelope_ends_when_its_gate_does() {
    let bank = SampleBank::default();
    // Raw un-enveloped [VCO -> Out] zone must release cleanly via fallback gate on note_off().
    let raw_zone = build_zone(
        vec![
            module(1, "VCO", ModuleKind::Vco(VcoModule::default())),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let mut vr = sounding(&spec(&raw_zone, 48_000.0, 120.0), start(60, Some(480)));
    for _ in 0..24_000 {
        let f = vr.next_frame(of(&bank));
        assert!(f[0].is_finite() && f[1].is_finite());
    }
    assert!(
        !vr.is_active(),
        "un-enveloped [VCO -> Out] must terminate after gate expires"
    );
}

#[test]
fn what_runs_before_a_closed_vca_does_not_keep_a_voice_alive() {
    let bank = SampleBank::default();

    // Subtractive voice with Filter + Resonator + Drive upstream of an envelope-gated VCA:
    //    VCO keeps driving upstream modules forever, yet voice must retire promptly after Env ends.
    let upstream_zone = gated_chain_zone();
    let g_up = upstream_zone.graph().compiled();
    assert_eq!(g_up.env_gated_vcas().len(), 1);
    assert_eq!(
        g_up.post_gate_tail_slots(),
        &[g_up.out_slot() as u8],
        "only Out sits downstream of the closed AmpVca"
    );

    for sr in [44_100.0_f64, 48_000.0, 96_000.0] {
        let gate_frames = (sr * 0.03) as u32;
        let mut voice = sounding(
            &spec(&upstream_zone, sr, 136.0),
            start(69, Some(gate_frames)),
        );
        // Gate (30 ms) + release (25 ms to -60 dB => ~55 ms to -120 dB) + Out DcBlocker settle.
        // Must retire well under 250 ms — never waiting for the 2 s / 12 s timeout!
        let max_frames = (sr * 0.25) as usize;
        let mut active_frames = 0usize;
        let mut peak = 0.0_f32;
        for _ in 0..max_frames {
            if !voice.is_active() {
                break;
            }
            let f = voice.next_frame(of(&bank));
            peak = peak.max(f[0].abs()).max(f[1].abs());
            active_frames += 1;
        }
        assert!(peak > 0.1, "voice must produce audible audio at sr={sr}");
        assert!(
            !voice.is_active(),
            "upstream stateful modules behind closed VCA must not trap voice alive at sr={sr} (still active after {active_frames} frames)"
        );
    }
}

#[test]
fn a_resonator_after_the_vca_rings_on_when_the_envelope_is_done() {
    let bank = SampleBank::default();
    // Post-VCA Resonator tail MUST ring out naturally long after the short strike envelope ends.
    let sr = 48_000.0;
    let post_res_zone = struck_plate(1200.0, 0.75);
    let g_post = post_res_zone.graph().compiled();
    let plate_slot = g_post.slot_for_module(m(4)).unwrap() as u8;
    assert!(
        g_post.post_gate_tail_slots().contains(&plate_slot),
        "downstream Plate resonator must remain in post_gate_tail_slots"
    );
    let mut ring_voice = sounding(&spec(&post_res_zone, sr, 120.0), start(60, Some(480)));
    let mut late_peak = 0.0_f32;
    for i in 0..(sr * 0.45) as usize {
        let f = ring_voice.next_frame(of(&bank));
        if i >= (sr * 0.25) as usize {
            late_peak = late_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        ring_voice.is_active() && late_peak > 1e-3,
        "post-VCA plate resonator must continue ringing past 450 ms (active={}, late_peak={late_peak})",
        ring_voice.is_active()
    );
}

#[test]
fn a_vca_with_bias_keeps_its_voice_sounding_after_the_envelope() {
    let bank = SampleBank::default();
    let sr = 48_000.0;
    let upstream_zone = gated_chain_zone();
    // Env-gated VCA with non-zero DC bias bleeds audible audio and must NOT retire prematurely.
    let mut biased_zone = upstream_zone.clone();
    adjust(&mut biased_zone, 5, |kind| {
        if let ModuleKind::Vca(v) = kind {
            v.bias = 0.25;
        }
    });

    let mut biased_voice = sounding(&spec(&biased_zone, sr, 120.0), start(69, Some(1440)));
    let mut bleed_peak = 0.0_f32;
    for i in 0..(sr * 0.4) as usize {
        let f = biased_voice.next_frame(of(&bank));
        if i >= (sr * 0.3) as usize {
            bleed_peak = bleed_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        biased_voice.is_active() && bleed_peak > 1e-2,
        "non-zero VCA bias bleed must not be prematurely cut off (active={}, bleed_peak={bleed_peak})",
        biased_voice.is_active()
    );
}

#[test]
fn a_sampler_that_plays_once_plays_to_its_samples_end_however_short_its_note() {
    // Fourteen seconds of sample under a note a tenth of a second long.
    let sr = 8_000.0_f64;
    let zone_whose_sampler = |one_shot: bool| {
        let params = SamplerParams {
            one_shot,
            ..SamplerParams::default()
        };
        build_zone(
            vec![
                module(1, "Smp", sampler(None, params)),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        )
    };
    let bank = SampleBank::from([(
        sample_key(1, 1, 1),
        synthetic_sample(8_000 * 14, 8_000, 110.0),
    )]);
    // The loudest in the tenth of a second from each frame asked, and whether the
    // voice still sounds fifteen seconds in.
    let heard = |zone: &Zone, from: [usize; 2]| {
        let mut voice = sounding(&spec(zone, sr, 120.0), start(60, Some(800)));
        let frames: Vec<f32> = (0..8_000 * 15)
            .map(|_| voice.next_frame(of(&bank))[0].abs())
            .collect();
        let loudest = from.map(|at| frames[at..at + 800].iter().fold(0.0_f32, |a, &x| a.max(x)));
        (loudest, voice.is_active())
    };

    let ([at_thirteen, past_its_end], sounds) =
        heard(&zone_whose_sampler(true), [104_000, 116_000]);
    assert!(at_thirteen > 0.1, "{at_thirteen}");
    assert_eq!((past_its_end, sounds), (0.0, false));

    // One that does not play once ends with its note.
    let ([at_one, _], sounds) = heard(&zone_whose_sampler(false), [8_000, 116_000]);
    assert_eq!((at_one, sounds), (0.0, false));
}

#[test]
fn a_sample_that_ends_inside_an_envelopes_delay_does_not_end_the_voice() {
    let sr = 48_000.0_f64;
    // Sampler + upstream Resonator + pre-delayed Env: short sample finishes while Env is still
    //    in pre-delay; voice must stay alive so the delayed Env opens and plays the Resonator tail.
    let short_sample = synthetic_sample(480, 48_000, 440.0); // 10 ms impulse
    let z_predelay = build_zone(
        vec![
            module(
                1,
                "Smp",
                sampler(
                    None,
                    SamplerParams {
                        one_shot: true,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(
                2,
                "Res",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 1200.0,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(3, "Vca", ModuleKind::Vca(VcaModule::default())),
            module(
                4,
                "DelayEnv",
                ModuleKind::Env(EnvModule {
                    delay_ms: 40.0,
                    attack_ms: 2.0,
                    decay_ms: 150.0,
                    sustain: 0.0,
                    release_ms: 50.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
            cable(3, 4, 3, InPort::Cv, 1.0),
            cable(4, 3, 5, InPort::In, 1.0),
        ],
    );
    let smp_bank = SampleBank::from([(sample_key(1, 1, 1), short_sample)]);
    let mut v_pre = sounding(&spec(&z_predelay, sr, 120.0), start(60, Some(9600)));
    let mut post_delay_peak = 0.0_f32;
    for i in 0..(sr * 0.12) as usize {
        let f = v_pre.next_frame(of(&smp_bank));
        if i >= (sr * 0.05) as usize {
            post_delay_peak = post_delay_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        post_delay_peak > 1e-3,
        "pre-delayed Env on sampler_only zone must open and pass upstream Resonator tail (peak={post_delay_peak})"
    );
}

#[test]
fn a_resonator_chopped_by_an_lfo_lives_through_the_silences() {
    let sr = 48_000.0_f64;
    let empty_bank = SampleBank::default();
    // LFO-chopped post-VCA Plate resonator: voice must survive >20 ms LFO-off silent gaps.
    let z_lfo_chop = build_zone(
        vec![
            module(1, "Noise", ModuleKind::Noise(NoiseModule::default())),
            module(2, "StrikeVca", ModuleKind::Vca(VcaModule::default())),
            module(
                3,
                "StrikeEnv",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.5,
                    decay_ms: 10.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(
                4,
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 1500.0,
                    brightness: 0.75,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(5, "GateVca", ModuleKind::Vca(VcaModule::default())),
            module(
                6,
                "ChopLfo",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Square,
                    rate_hz: 10.0, // 50 ms high, 50 ms exact zero
                    sync: false,
                    retrigger: true,
                    bipolar: false,
                    ..LfoModule::default()
                }),
            ),
            module(7, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
            cable(5, 6, 5, InPort::Cv, 1.0),
            cable(6, 5, 7, InPort::In, 1.0),
        ],
    );
    let mut v_chop = sounding(&spec(&z_lfo_chop, sr, 120.0), start(60, Some(480)));
    let mut second_pulse_peak = 0.0_f32;
    for i in 0..(sr * 0.25) as usize {
        let f = v_chop.next_frame(of(&empty_bank));
        if i >= (sr * 0.12) as usize {
            second_pulse_peak = second_pulse_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        v_chop.is_active() && second_pulse_peak > 1e-3,
        "LFO-chopped post-VCA resonator must survive 50 ms LFO-off gaps (active={}, peak={second_pulse_peak})",
        v_chop.is_active()
    );
}

#[test]
fn a_quiet_resonator_is_not_cut_off_while_it_rings() {
    let sr = 48_000.0_f64;
    let empty_bank = SampleBank::default();
    // Quiet post-VCA resonator (Out.gain_db = -36 dB, velocity = 0.05) must not cut off while ringing.
    let z_quiet = quiet_struck_plate();
    let mut low_start = start(60, Some(480));
    low_start.velocity = 0.05;
    let mut v_quiet = sounding(&spec(&z_quiet, sr, 120.0), low_start);
    for _ in 0..(sr * 0.2) as usize {
        let _ = v_quiet.next_frame(of(&empty_bank));
    }
    assert!(
        v_quiet.is_active(),
        "quiet post-VCA resonator must remain active while modal bank is still ringing"
    );
}

#[test]
fn a_legato_take_over_onto_a_longer_resonator_outlives_the_default_tail() {
    let sr = 48_000.0_f64;
    let empty_bank = SampleBank::default();
    let z_quiet = quiet_struck_plate();
    // A legato take-over raising post-VCA resonator decay from 50 ms to 4000 ms must extend tail_frames.
    let mut z_legato = z_quiet.clone();
    adjust(&mut z_legato, 4, |kind| {
        if let ModuleKind::Resonator(r) = kind {
            r.decay_ms = 50.0;
        }
    });

    adjust(&mut z_legato, 5, |kind| {
        if let ModuleKind::Out(o) = kind {
            o.gain_db = 0.0;
        }
    });

    let mut v_leg = sounding(&spec(&z_legato, sr, 120.0), start(60, Some(480)));
    for _ in 0..128 {
        let _ = v_leg.next_frame(of(&empty_bank));
    }
    let mut z_legato_long = z_legato.clone();
    adjust(&mut z_legato_long, 4, |kind| {
        if let ModuleKind::Resonator(r) = kind {
            r.decay_ms = 4000.0;
        }
    });

    v_leg
        .stage(&spec(&z_legato_long, sr, 120.0))
        .take_over(start(64, Some(480)), true);
    for _ in 0..(sr * 2.3) as usize {
        let _ = v_leg.next_frame(of(&empty_bank));
    }
    assert!(
        v_leg.is_active(),
        "legato take-over increasing post-VCA resonator decay to 4000 ms must outlive 2.0 s default tail cap"
    );
}

#[test]
fn the_control_stride_follows_the_sample_rate() {
    let bank = SampleBank::default();
    let zone = lfo_swept_filter_zone();

    let expected_cases = [
        (8_000.0_f64, 1_u32),
        (44_100.0, 15),
        (48_000.0, 15),
        (96_000.0, 31),
        (192_000.0, 63),
    ];

    for (sr, exp_ctrl_mask) in expected_cases {
        let idle = ModularVoice::idle(sr);
        assert_eq!(
            idle.control_mask, exp_ctrl_mask,
            "sr={sr}: unexpected idle control_mask"
        );

        let mut voice = sounding(&spec(&zone, sr, 120.0), start(60, None));
        assert_eq!(
            voice.control_mask, exp_ctrl_mask,
            "sr={sr}: unexpected triggered control_mask"
        );

        // Stepping one full control stride wraps control_counter back to 0 cleanly.
        let stride = (exp_ctrl_mask + 1) as usize;
        for step in 0..(stride * 2) {
            assert_eq!(
                voice.control_counter,
                (step as u32) & exp_ctrl_mask,
                "sr={sr} step={step}: control_counter cadence mismatch"
            );
            let f = voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
        }
    }

    // Taking a note over at another sample rate sets the voice's mask again, without the heap.
    let mut voice = sounding(&spec(&zone, 48_000.0, 120.0), start(60, None));
    assert_no_heap_operations(|| {
        for (sr, exp_ctrl_mask) in [
            (96_000.0, 31_u32),
            (192_000.0, 63),
            (44_100.0, 15),
            (48_000.0, 15),
        ] {
            voice
                .stage(&spec(&zone, sr, 120.0))
                .take_over(start(64, None), true);
            assert_eq!(voice.control_mask, exp_ctrl_mask);
            for _ in 0..128 {
                let f = voice.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite());
            }
        }
    });
}

#[test]
fn a_voice_played_again_sizes_its_tail_for_the_resonator_it_now_has() {
    let bank = SampleBank::default();
    let long_zone = struck_plate(8_000.0, 1.0);
    let short_zone = struck_plate(50.0, 0.5);

    for sr in [44_100.0_f64, 48_000.0, 96_000.0, 192_000.0] {
        let mut voice = ModularVoice::idle(sr);
        let default_tail = (sr * DEFAULT_TAIL_TIMEOUT_SEC) as u32;
        let max_tail = (sr * MAX_RESONATOR_TAIL_SEC) as u32;

        assert_no_heap_operations(|| {
            // Trigger 8000 ms bright Plate resonator: tail_frames must cover bright RT60 (> 20 s).
            voice
                .stage(&spec(&long_zone, sr, 120.0))
                .start(start(60, Some(480)));
            assert!(
                voice.tail_frames > (sr * 20.0) as u32 && voice.tail_frames <= max_tail,
                "sr={sr}: 8000 ms resonator expected > 20 s tail budget, got {}",
                voice.tail_frames
            );
            for _ in 0..256 {
                let f = voice.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite());
            }

            // Play the silent voice again with a 50 ms resonator: it must not keep the 8000 ms tail.
            voice.deactivate();
            voice
                .stage(&spec(&short_zone, sr, 120.0))
                .start(start(60, Some(480)));
            assert_eq!(
                voice.tail_frames, default_tail,
                "sr={sr}: a voice played again at 50 ms kept the long tail_frames"
            );

            // Start at 8000 ms again, then take over without legato at 50 ms: the tail must snap.
            voice
                .stage(&spec(&long_zone, sr, 120.0))
                .start(start(60, Some(480)));
            assert!(voice.tail_frames > (sr * 20.0) as u32);
            voice
                .stage(&spec(&short_zone, sr, 120.0))
                .take_over(start(62, Some(480)), false);
            assert_eq!(
                voice.tail_frames, default_tail,
                "sr={sr}: a take-over without legato to 50 ms kept the long tail_frames"
            );
        });
    }
}

#[test]
fn raising_a_resonators_decay_under_a_note_lengthens_the_tail() {
    let bank = SampleBank::default();
    let short_zone = struck_plate(50.0, 0.85);
    let norm_4000 = ModuleParam::ResonatorDecay.spec().normalize(4_000.0);

    // Across 44.1 / 48 / 96 / 192 kHz, raising ResonatorDecay post-trigger extends tail_frames
    //    when entering tail countdown, with zero heap allocations.
    for sr in [44_100.0_f64, 48_000.0, 96_000.0, 192_000.0] {
        let mut voice = sounding(&spec(&short_zone, sr, 120.0), start(60, Some(480)));
        let default_tail = (sr * DEFAULT_TAIL_TIMEOUT_SEC) as u32;
        assert_eq!(voice.tail_frames, default_tail);

        assert_no_heap_operations(|| {
            // Run 2 ms (StrikeEnv still active), then raise ResonatorDecay to 4000 ms.
            let pre_frames = (sr * 0.002) as usize;
            for _ in 0..pre_frames {
                let f = voice.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite());
            }
            voice.dial(m(4), ModuleParam::ResonatorDecay, norm_4000);

            // Run 50 ms so StrikeEnv completes and enters tail countdown.
            let enter_frames = (sr * 0.050) as usize;
            for _ in 0..enter_frames {
                let f = voice.next_frame(of(&bank));
                assert!(f[0].is_finite() && f[1].is_finite());
            }
        });
        assert!(
            voice.is_active(),
            "sr={sr}: voice should remain active during modulated 4000 ms tail"
        );
        assert!(
            voice.tail_frames > (sr * 10.0) as u32,
            "sr={sr}: tail_frames did not extend for post-trigger 4000 ms decay (got {})",
            voice.tail_frames
        );
    }
}

#[test]
fn raising_a_resonators_decay_after_the_tail_began_lets_it_ring_on() {
    let bank = SampleBank::default();
    let short_zone = struck_plate(50.0, 0.85);
    // End-to-end ringout check past 2.3 s (exceeding 2.0 s default cap) when decay is raised
    //    BOTH before and AFTER StrikeEnv finishes!
    let sr = 48_000.0_f64;
    let mut long_zone = short_zone.clone();
    adjust(&mut long_zone, 4, |kind| {
        if let ModuleKind::Resonator(res) = kind {
            res.decay_ms = 5_000.0;
        }
    });

    let mut voice_after_tail = sounding(&spec(&short_zone, sr, 120.0), start(60, Some(480)));
    let mut late_peak = 0.0_f32;
    assert_no_heap_operations(|| {
        // Run 25 ms so StrikeEnv (10 ms) is already Done and tail countdown has begun.
        for _ in 0..(sr * 0.025) as usize {
            let f = voice_after_tail.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
        }
        assert!(
            voice_after_tail.tail_elapsed_frames > 0,
            "expected voice to have entered tail countdown before modulation"
        );
        voice_after_tail.follow_zone(&long_zone, long_zone.playing(), Common::default());

        let total = (sr * 2.3) as usize;
        let window_start = (sr * 2.1) as usize;
        for i in 0..total {
            let f = voice_after_tail.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            if i >= window_start {
                late_peak = late_peak.max(f[0].abs()).max(f[1].abs());
            }
        }
    });
    assert!(
        voice_after_tail.is_active() && late_peak > 1e-4,
        "post-tail upward ResonatorDecay modulation must outlive 2.0 s cap (active={}, late_peak={late_peak})",
        voice_after_tail.is_active()
    );
}

#[test]
fn a_resonator_feeding_itself_ends_by_the_longest_tail_however_its_decay_moves() {
    let bank = SampleBank::default();
    // Even if continuous modulation repeatedly wiggles ResonatorDecay on a stuck feedback loop,
    //    tail_elapsed_frames caps total tail duration cleanly at MAX_RESONATOR_TAIL_SEC.
    let stuck_sr = 8_000.0_f64;
    let stuck_zone = build_zone(
        vec![
            module(1, "Strike", ModuleKind::Noise(NoiseModule::default())),
            module(2, "StrikeVca", ModuleKind::Vca(VcaModule::default())),
            module(
                3,
                "StrikeEnv",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.5,
                    hold_ms: 0.0,
                    decay_ms: 10.0,
                    sustain: 0.0,
                    release_ms: 10.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(
                4,
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 8_000.0,
                    brightness: 1.0,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
            cable(4, 4, 4, InPort::In, 2.0), // Ungated self-oscillating feedback!
            cable(5, 4, 5, InPort::In, 1.0),
        ],
    );
    let mut v_stuck = sounding(&spec(&stuck_zone, stuck_sr, 120.0), start(60, Some(80)));
    let norm_8000 = ModuleParam::ResonatorDecay.spec().normalize(8_000.0);
    let norm_7500 = ModuleParam::ResonatorDecay.spec().normalize(7_500.0);
    let max_frames = (stuck_sr * (MAX_RESONATOR_TAIL_SEC + 0.5)) as usize;
    for i in 0..max_frames {
        if !v_stuck.is_active() {
            break;
        }
        if i % 256 == 0 {
            let norm = if (i / 256) % 2 == 0 {
                norm_8000
            } else {
                norm_7500
            };
            v_stuck.dial(m(4), ModuleParam::ResonatorDecay, norm);
        }
        let f = v_stuck.next_frame(of(&bank));
        assert!(f[0].is_finite() && f[1].is_finite());
    }
    assert!(
        !v_stuck.is_active(),
        "ungated feedback resonator with continuous decay modulation must terminate by MAX_RESONATOR_TAIL_SEC"
    );
}

#[test]
fn a_runaway_loop_is_held_under_the_guard_ceiling_until_it_is_released() {
    let bank = SampleBank::default();
    let full_vel = VoiceStart {
        velocity: 1.0,
        ..start(60, None)
    };
    let knee_f32 = VOICE_GUARD_KNEE as f32;
    let ceiling_f32 = VOICE_GUARD_CEILING as f32;

    // Runaway 4x self-feedback into unity centered Out hits soft knee (> 4.0) and stays strictly inside (-8.0, 8.0).
    let zone = runaway_zone(0.0, 0.0);
    let graph = zone.graph().compiled();
    assert!(graph.has_feedback());
    for sr in [8_000.0_f64, 44_100.0, 48_000.0, 96_000.0] {
        let mut voice = sounding(&spec(&zone, sr, 120.0), full_vel);
        let mut peak = 0.0_f32;
        assert_no_heap_operations(|| {
            for _ in 0..4_096 {
                let f = voice.next_frame(of(&bank));
                assert!(
                    f[0].is_finite()
                        && f[1].is_finite()
                        && f[0].abs() < ceiling_f32
                        && f[1].abs() < ceiling_f32,
                    "sr={sr}: runaway feedback exceeded strict (-{ceiling_f32}, {ceiling_f32}) bound: {f:?}"
                );
                peak = peak.max(f[0].abs()).max(f[1].abs());
            }
        });
        assert!(
            peak > knee_f32,
            "sr={sr}: expected runaway patch to engage voice_guard_f64 above knee {knee_f32}, got peak={peak}"
        );
        voice.force_release();
        for _ in 0..(sr * 2.1) as usize {
            let f = voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            if !voice.is_active() {
                break;
            }
        }
        assert!(
            !voice.is_active(),
            "sr={sr}: runaway voice failed to retire"
        );
    }
}

#[test]
fn a_runaway_loop_boosted_at_the_output_stays_within_the_guard_ceiling() {
    let bank = SampleBank::default();
    let full_vel = VoiceStart {
        velocity: 1.0,
        ..start(60, None)
    };
    let knee_f32 = VOICE_GUARD_KNEE as f32;
    let ceiling_f32 = VOICE_GUARD_CEILING as f32;
    // Extreme +12 dB hard-panned runaway feedback still stays strictly finite and <= VOICE_GUARD_CEILING.
    let extreme_zone = runaway_zone(12.0, -1.0);
    let mut extreme_voice = sounding(&spec(&extreme_zone, 48_000.0, 120.0), full_vel);
    let mut extreme_peak = 0.0_f32;
    for _ in 0..4_096 {
        let f = extreme_voice.next_frame(of(&bank));
        assert!(
            f[0].is_finite()
                && f[1].is_finite()
                && f[0].abs() <= ceiling_f32
                && f[1].abs() <= ceiling_f32,
            "extreme runaway exceeded ceiling {ceiling_f32}: {f:?}"
        );
        extreme_peak = extreme_peak.max(f[0].abs());
    }
    assert!(extreme_peak > knee_f32);
}

#[test]
fn every_kind_and_mode_renders_the_same_by_the_frame_as_by_the_block() {
    let sr = 48_000.0;
    let sample = synthetic_sample(2048, sr as u32, 330.0);
    let bank = SampleBank::from([(sample_key(1, 1, 1), sample)]);
    let mut frame_voice = ModularVoice::idle(sr);
    let mut block_voice = ModularVoice::idle(sr);

    for (name, zone, test_legato) in &every_kind_and_mode() {
        let zspec = spec(zone, sr, 124.0);
        let (legato, frame, block) = (*test_legato, &mut frame_voice, &mut block_voice);
        let peak = played_both_ways(name, &zspec, legato, frame, block, &bank);
        assert!(
            peak > 1e-4,
            "{name}: synthetic rack produced silent output (peak={peak})"
        );
    }
}

#[test]
fn every_kind_and_mode_plays_without_the_heap() {
    let sr = 48_000.0;
    let sample = synthetic_sample(2048, sr as u32, 330.0);
    let bank = SampleBank::from([(sample_key(1, 1, 1), sample)]);
    let mut frame_voice = ModularVoice::idle(sr);
    let mut block_voice = ModularVoice::idle(sr);

    for (name, zone, test_legato) in &every_kind_and_mode() {
        let zspec = spec(zone, sr, 124.0);
        let (legato, frame, block) = (*test_legato, &mut frame_voice, &mut block_voice);
        assert_no_heap_operations(|| {
            played_both_ways(name, &zspec, legato, frame, block, &bank);
        });
    }
}

#[test]
fn whatever_follows_a_closed_vca_ends_within_a_second_and_a_half() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let mut voice = ModularVoice::idle(sr);
    let max_retire_frames = (sr * 1.5) as usize;

    for (name, zone, _) in &closed_vca_into_each_processor() {
        rung_out(&mut voice, zone, &bank);
        assert!(
            !voice.is_active(),
            "{name}: voice failed to retire within {max_retire_frames} frames"
        );
    }
}

#[test]
fn a_resonator_or_a_resonant_filter_after_a_closed_vca_rings_past_the_envelope() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let mut voice = ModularVoice::idle(sr);

    for (name, zone, expect_post_env_ring) in &closed_vca_into_each_processor() {
        let post_env_peak = rung_out(&mut voice, zone, &bank);
        if *expect_post_env_ring {
            assert!(
                post_env_peak > 1e-4,
                "{name}: expected audible post-VCA tail past envelope end, got {post_env_peak}"
            );
        }
    }
}

#[test]
fn a_forced_release_fades_out_a_voice_whose_vca_an_lfo_also_opens() {
    let sr = 24_000.0;
    let key = sample_key(1, 1, 1);
    let long_sample = synthetic_sample(48_000, sr as u32, 330.0);
    let bank = SampleBank::from([(key, long_sample)]);

    // Both Sampler and VCO feeding a non-strict VCA (Cv = Env + LFO) -> Out have
    // `out_env_gated == false` and `env_gated_vcas == []`.
    let make_zone = |source: Module| {
        build_zone(
            vec![
                source,
                module(
                    2,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 1.0,
                        decay_ms: 20.0,
                        sustain: 0.8,
                        release_ms: 30.0,
                        trigger_mode: TriggerMode::Gate,
                        ..EnvModule::default()
                    }),
                ),
                module(
                    3,
                    "Trem",
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::Sine,
                        rate_hz: 8.0,
                        retrigger: true,
                        bipolar: false,
                        ..LfoModule::default()
                    }),
                ),
                module(4, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 4, InPort::In, 1.0),
                cable(2, 2, 4, InPort::Cv, 1.0),
                cable(3, 3, 4, InPort::Cv, 0.8),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        )
    };

    let zones = [
        (
            "Sampler+LFO-VCA",
            make_zone(module(
                1,
                "Smp",
                sampler(
                    Some("./pad.wav"),
                    SamplerParams {
                        root_midi: 60,
                        sample_end: 48_000,
                        one_shot: false,
                        ..SamplerParams::default()
                    },
                ),
            )),
        ),
        (
            "VCO+LFO-VCA",
            make_zone(module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 0.9,
                    ..VcoModule::default()
                }),
            )),
        ),
    ];

    for (label, zone) in &zones {
        let g = zone.graph().compiled();
        assert!(
            !g.out_env_gated() && g.env_gated_vcas().is_empty(),
            "{label}: expected non-strict VCA graph"
        );
        let mut voice = sounding(&spec(zone, sr, 120.0), start(60, None));
        assert!(
            !voice.all_env_gates_closed(),
            "{label}: all_env_gates_closed must be false when !out_env_gated && env_gated_vcas is empty"
        );
        for _ in 0..1_200 {
            let _ = voice.next_frame(of(&bank));
        }
        voice.force_release();
        let mut frames_after = 0usize;
        let mut peak_after_60ms = 0.0_f32;
        let check_after = (sr * 0.060) as usize;
        let max_frames = (sr * 0.45) as usize;
        while voice.is_active() && frames_after < max_frames {
            let f = voice.next_frame(of(&bank));
            if frames_after >= check_after {
                peak_after_60ms = peak_after_60ms.max(f[0].abs()).max(f[1].abs());
            }
            frames_after += 1;
        }
        assert!(
            peak_after_60ms < 1e-3,
            "{label}: force_release must silence non-strict LFO-modulated VCA promptly (got {peak_after_60ms})"
        );
        assert!(
            !voice.is_active(),
            "{label}: force_release must retire non-strict VCA voice well before 0.45 s (elapsed={frames_after})"
        );
    }
}

#[test]
fn a_bypassed_filter_passes_what_comes_into_it() {
    let bank = SampleBank::default();
    let sr = 48_000.0_f64;

    // Heavily closed LP Filter (45 Hz) on high note C6 (MIDI 84, ~1046 Hz):
    //    active filter heavily attenuates audio; bypassed filter passes dry VCO cleanly.
    let mut zone = saw_through_a_closed_filter();
    let mut voice_active = sounding(&spec(&zone, sr, 120.0), start(84, Some(4_800)));
    let mut active_energy = 0.0_f64;
    for _ in 0..2_400 {
        let f = voice_active.next_frame(of(&bank));
        active_energy += f64::from(f[0]) * f64::from(f[0]);
    }
    let active_rms = (active_energy / 2_400.0).sqrt();

    zone.graph_mut().set_bypass(m(3), true).unwrap(); // Bypass Filter
    let mut voice_byp = sounding(&spec(&zone, sr, 120.0), start(84, Some(4_800)));
    let mut byp_energy = 0.0_f64;
    for _ in 0..2_400 {
        let f = voice_byp.next_frame(of(&bank));
        byp_energy += f64::from(f[0]) * f64::from(f[0]);
    }
    let byp_rms = (byp_energy / 2_400.0).sqrt();
    assert!(
        byp_rms > active_rms * 8.0 && byp_rms > 0.25,
        "bypassing 45 Hz LP filter must pass bright VCO audio directly (active={active_rms}, bypassed={byp_rms})"
    );
}

#[test]
fn bypassing_a_filter_under_a_note_fades_to_its_input_without_the_heap() {
    let bank = SampleBank::default();
    let sr = 48_000.0_f64;
    let zone = saw_through_a_closed_filter();
    let mut voice_active = sounding(&spec(&zone, sr, 120.0), start(84, Some(4_800)));
    let mut active_energy = 0.0_f64;
    for _ in 0..2_400 {
        let f = voice_active.next_frame(of(&bank));
        active_energy += f64::from(f[0]) * f64::from(f[0]);
    }
    let active_rms = (active_energy / 2_400.0).sqrt();
    // The zone is written with its filter passed by where zones are written, which is
    // not where voices render. A sounding voice then follows it and crossfades without
    // the heap, every sample finite.
    let mut bypassed = zone.clone();
    bypassed.graph_mut().set_bypass(m(3), true).unwrap();
    let mut live_voice = sounding(&spec(&zone, sr, 120.0), start(84, Some(9_600)));
    let mut post_energy = 0.0_f64;
    assert_no_heap_operations(|| {
        for _ in 0..1_200 {
            let f = live_voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
        }
        live_voice.follow_zone(&bypassed, bypassed.playing(), Common::default());
        for i in 0..2_400 {
            let f = live_voice.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
            if i >= 1_200 {
                post_energy += f64::from(f[0]) * f64::from(f[0]);
            }
        }
    });
    let post_rms = (post_energy / 1_200.0).sqrt();
    assert!(
        post_rms > active_rms * 8.0,
        "live Filter bypass crossfade must reach dry VCO level (post_rms={post_rms}, active_rms={active_rms})"
    );
}

#[test]
fn a_bypassed_source_is_silent() {
    let bank = SampleBank::default();
    let sr = 48_000.0_f64;
    let mut zone = saw_through_a_closed_filter();
    zone.graph_mut().set_bypass(m(3), true).unwrap();
    // Bypassing a source (VCO) produces exact silence.
    let mut silent_zone = zone.clone();
    silent_zone.graph_mut().set_bypass(m(1), true).unwrap();
    let mut silent_voice = sounding(&spec(&silent_zone, sr, 120.0), start(84, Some(2_400)));
    let mut silent_peak = 0.0_f32;
    for _ in 0..1_200 {
        let f = silent_voice.next_frame(of(&bank));
        silent_peak = silent_peak.max(f[0].abs().max(f[1].abs()));
    }
    assert!(
        silent_peak < 1e-6,
        "bypassing sole VCO source must output silence, got peak {silent_peak}"
    );
}

#[test]
fn a_voice_whose_gating_vca_is_bypassed_still_ends() {
    let bank = SampleBank::default();
    let sr = 48_000.0_f64;
    let mut zone = saw_through_a_closed_filter();
    zone.graph_mut().set_bypass(m(3), true).unwrap();
    // Bypassing the gating VCA still retires the voice cleanly via fallback release after note_off.
    let mut byp_vca_zone = zone.clone();
    byp_vca_zone.graph_mut().set_bypass(m(4), true).unwrap();
    let mut byp_vca_voice = sounding(&spec(&byp_vca_zone, sr, 120.0), start(60, Some(240)));
    let mut frames = 0usize;
    while byp_vca_voice.is_active() && frames < 24_000 {
        let _ = byp_vca_voice.next_frame(of(&bank));
        frames += 1;
    }
    assert!(
        !byp_vca_voice.is_active(),
        "voice with bypassed VCA must still retire cleanly after note gate ends"
    );
}
