//! The voice as a whole: the order its modules run in, starting a note and taking one
//! over, what a note holds, following a zone, how long a voice lives, modules passed
//! by, loops, and playing without the heap.

use super::fixture::{
    acid_zone, adjust, apart, body_and_noise_zone, build_zone, c, cable, default_synth_zone,
    gliding_mono_note, held_voice_following_an_edited_zone, in_rack, lfo_swept_filter_zone, m,
    module, of, panned, runaway_zone, sample_key, sampler, sounding, spec, start, synthetic_sample,
    tuned,
};
use super::*;
use cadence_dsp::env::{EnvMode, TriggerMode};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::lofi::LOFI_MAX_RATE_HZ;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::resonator::ResonatorMode;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_dsp::saturate::DriveMode;
use cadence_dsp::tempo::Bpm;
use cadence_sound::instrument::{
    DriveModule, EnvModule, FilterModule, Graph, LfoModule, LfoShape, LoFiModule, Module,
    ModuleKind, NoiseModule, OutModule, PitchTracking, ResonatorModule, SamplerParams, VcaModule,
    VcoModule, VoiceMode,
};
use cadence_testkit::heap_probe::assert_no_heap_operations;
use std::f64::consts::TAU;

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
                        block_dc: false,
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
        let blk_rendered = block_voice.render_block(of(bank), &mut blk_buf[..chunk]);
        let blk_written = blk_rendered.frames;
        assert!(!blk_rendered.faulted, "{name} chunk {ci}: unexpected fault");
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
                b[0].is_finite() && b[1].is_finite(),
                "{name} chunk {ci} frame {i}: not a number {b:?}"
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
    let zspec = spec(zone, 120.0);
    let mut total = 0usize;
    let mut post_env_peak = 0.0_f32;

    assert_no_heap_operations(|| {
        voice.stage(&zspec).start(start(60, Some(240)));
        while voice.is_active() && total < max_retire_frames {
            let n = voice.render_block(of(bank), &mut blk).frames;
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

    let mut v_fwd = sounding(48_000.0, &spec(&forward, 120.0), start(60, Some(2400)));
    let mut v_rev = sounding(48_000.0, &spec(&reversed, 120.0), start(60, Some(2400)));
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
        let mut staged = voice.stage(&spec(&zone, 120.0));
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
            .stage(&spec(&zone, 128.0))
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
        let mut v = sounding(sr, &spec(&fb_zone, 120.0), start(60, None));
        for _ in 0..4096 {
            let f = v.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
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

    let mut voice = sounding(sr, &spec(&zone, 120.0), start(48, Some(100)));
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
    let bank = SampleBank::default();
    let (_, next_zone, mut voice) = gliding_mono_note();
    voice
        .stage(&spec(&next_zone, 120.0))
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
    let bank = SampleBank::default();
    let (zone, next_zone, mut voice) = gliding_mono_note();
    voice
        .stage(&spec(&next_zone, 120.0))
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
        .stage(&spec(&zone, 120.0))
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
        (voice.cables[place.unwrap()].target() - 2.0).abs() < 1e-4,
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
            sr,
            &ZoneTriggerSpec {
                common: tuned(24.0),
                ..spec(&zone, 300.0)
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
    let mut vr = sounding(48_000.0, &spec(&raw_zone, 120.0), start(60, Some(480)));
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
    let sealed = g_up.sealed_gates(g_up.lifetime_env_set(), SlotSet::EMPTY);
    assert_eq!(sealed.len(), 1);
    assert_eq!(
        g_up.audible_without(sealed),
        SlotSet::singleton(g_up.out_slot()),
        "only Out sits downstream of the closed AmpVca"
    );

    for sr in [44_100.0_f64, 48_000.0, 96_000.0] {
        let gate_frames = (sr * 0.03) as u32;
        let mut voice = sounding(
            sr,
            &spec(&upstream_zone, 136.0),
            start(69, Some(gate_frames)),
        );
        // Gate (30 ms) + release (25 ms to -60 dB => ~55 ms to -120 dB) + Out DcBlocker settle.
        // It ends well within 250 ms.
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
    let plate_slot = g_post.slot_for_module(m(4)).unwrap();
    let post_sealed = g_post.sealed_gates(g_post.lifetime_env_set(), SlotSet::EMPTY);
    assert!(
        g_post.audible_without(post_sealed).contains(plate_slot),
        "downstream Plate resonator must remain audible past the closed VCA"
    );
    let mut ring_voice = sounding(sr, &spec(&post_res_zone, 120.0), start(60, Some(480)));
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
fn a_vca_with_bias_keeps_its_voice_sounding_while_held_and_fades_out_once_let_go() {
    let bank = SampleBank::default();
    let sr = 48_000.0;
    let mut biased_zone = gated_chain_zone();
    adjust(&mut biased_zone, 5, |kind| {
        if let ModuleKind::Vca(v) = kind {
            v.bias = 0.25;
        }
    });
    adjust(&mut biased_zone, 6, |kind| {
        if let ModuleKind::Env(env) = kind {
            env.sustain = 0.0;
            env.trigger_mode = TriggerMode::OneShot;
        }
    });

    // While the key stays held after the envelope ends, the bias bleed keeps sounding.
    let mut biased_voice = sounding(sr, &spec(&biased_zone, 120.0), start(69, None));
    let mut bleed_peak = 0.0_f32;
    let mut steady_step = 0.0_f32;
    let mut prev = 0.0_f32;
    for i in 0..(sr * 0.4) as usize {
        let f = biased_voice.next_frame(of(&bank));
        if i >= (sr * 0.3) as usize {
            bleed_peak = bleed_peak.max(f[0].abs()).max(f[1].abs());
            if i > (sr * 0.3) as usize {
                steady_step = steady_step.max((f[0] - prev).abs());
            }
        }
        prev = f[0];
    }
    assert!(
        biased_voice.is_active() && bleed_peak > 1e-2,
        "non-zero VCA bias bleed must sound while key is held (active={}, bleed_peak={bleed_peak})",
        biased_voice.is_active()
    );

    // Once let go, the endless bleed fades over 10 ms with no click and retires cleanly.
    biased_voice.note_off();
    let mut fade_step = 0.0_f32;
    let mut fade_frames = 0usize;
    let mut last_nonzero = 0.0_f32;
    while biased_voice.is_active() && fade_frames < (sr * 0.2) as usize {
        let f = biased_voice.next_frame(of(&bank));
        fade_step = fade_step.max((f[0] - prev).abs());
        if f[0] != 0.0 {
            last_nonzero = f[0].abs();
        }
        prev = f[0];
        fade_frames += 1;
    }
    assert!(
        !biased_voice.is_active(),
        "biased VCA voice must retire after note_off"
    );
    assert!(
        fade_step <= steady_step * 1.25,
        "fade-out must not click: fade_step={fade_step}, steady_step={steady_step}"
    );
    assert!(
        last_nonzero < 1e-4,
        "fade-out must decay to silence before ending, last={last_nonzero}"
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
        let mut voice = sounding(sr, &spec(zone, 120.0), start(60, Some(800)));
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
    let mut v_pre = sounding(sr, &spec(&z_predelay, 120.0), start(60, Some(9600)));
    let mut post_delay_peak = 0.0_f32;
    for i in 0..(sr * 0.12) as usize {
        let f = v_pre.next_frame(of(&smp_bank));
        if i >= (sr * 0.05) as usize {
            post_delay_peak = post_delay_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        post_delay_peak > 1e-3,
        "pre-delayed Env on sampler zone must open and pass upstream Resonator tail (peak={post_delay_peak})"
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
    let mut v_chop = sounding(sr, &spec(&z_lfo_chop, 120.0), start(60, Some(480)));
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
    low_start.velocity = Struck::new(0.05);
    let mut v_quiet = sounding(sr, &spec(&z_quiet, 120.0), low_start);
    for _ in 0..(sr * 0.2) as usize {
        let _ = v_quiet.next_frame(of(&empty_bank));
    }
    assert!(
        v_quiet.is_active(),
        "quiet post-VCA resonator must remain active while modal bank is still ringing"
    );
}

#[test]
fn a_legato_take_over_onto_a_longer_resonator_rings_as_long_as_it_does() {
    let sr = 48_000.0_f64;
    let empty_bank = SampleBank::default();
    let z_quiet = quiet_struck_plate();
    // A legato take-over raising the decay of a resonator after the amp from 50 ms to
    // 4000 ms keeps the voice for as long as the resonator rings.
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

    let mut v_leg = sounding(sr, &spec(&z_legato, 120.0), start(60, Some(480)));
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
        .stage(&spec(&z_legato_long, 120.0))
        .take_over(start(64, Some(480)), true);
    for _ in 0..(sr * 2.3) as usize {
        let _ = v_leg.next_frame(of(&empty_bank));
    }
    assert!(
        v_leg.is_active(),
        "a legato take-over onto a 4000 ms resonator ended the voice while it rang"
    );
}

/// A sine of `hz` at `level`, on its own pitch whatever the note.
fn sine_of(hz: f32, level: f32) -> ModuleKind {
    ModuleKind::Vco(VcoModule {
        waveform: Waveform::Sine,
        pitch_tracking: PitchTracking::Fixed,
        fixed_hz: hz,
        level,
        ..VcoModule::default()
    })
}

/// These modules in a row, each into the next and the last into the output.
fn in_a_row(kinds: Vec<ModuleKind>) -> Zone {
    let count = kinds.len() as u16;
    let mut modules: Vec<Module> = kinds
        .into_iter()
        .zip(1u16..)
        .map(|(kind, number)| module(number, &format!("M{number}"), kind))
        .collect();
    modules.push(module(
        count + 1,
        "Out",
        ModuleKind::Out(OutModule::default()),
    ));
    let cables = (1..=count)
        .map(|n| cable(n, n, n + 1, InPort::In, 1.0))
        .collect();
    build_zone(modules, cables)
}

/// The rack whose bank the take-over tests' samplers read.
const TAKEN_RACK: u64 = 7;

/// A tone of 1 kHz, a second long, in the bank under the first module of a zone.
fn tone_bank() -> SampleBank {
    let tone = synthetic_sample(48_000, 48_000, 1_000.0);
    SampleBank::from([(sample_key(TAKEN_RACK, 1, 1), tone)])
}

fn at(zone: &Zone) -> ZoneTriggerSpec<'_> {
    ZoneTriggerSpec {
        samples: in_rack(TAKEN_RACK),
        ..spec(zone, 120.0)
    }
}

/// How loud `cycles` cycles of a millisecond are, from where the voice is.
fn loudness(voice: &mut ModularVoice, bank: &SampleBank, cycles: usize) -> f64 {
    let power: f64 = (0..48 * cycles)
        .map(|_| f64::from(voice.next_frame(of(bank))[0]).powi(2))
        .sum();
    (power / (48 * cycles) as f64).sqrt()
}

/// Settles a voice for a tenth of a second and then says how loud it is.
fn settled(voice: &mut ModularVoice, bank: &SampleBank) -> f64 {
    loudness(voice, bank, 100);
    loudness(voice, bank, 100)
}

#[test]
fn an_amount_set_anew_glides_on_a_take_over_and_is_where_it_is_set_from_rest() {
    let (sr, bank) = (48_000.0, tone_bank());
    let down = 10f32.powf(-24.0 / 20.0);
    // A 1 kHz sine through a drive, a low-pass three octaves under it, a VCA and the
    // output, each 12 dB or more down by one amount.
    let row = |osc: f32, drive_db: f32, filter_mix: f32, vca: f32, out_db: f32| {
        let mut zone = in_a_row(vec![
            sine_of(1_000.0, osc),
            ModuleKind::Drive(DriveModule {
                drive: 0.0,
                output_db: drive_db,
                mix: 1.0,
                ..DriveModule::default()
            }),
            ModuleKind::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 125.0,
                resonance: 0.0,
                mix: filter_mix,
                ..FilterModule::default()
            }),
            ModuleKind::Vca(VcaModule {
                gain: vca,
                bias: 0.0,
            }),
        ]);
        let out = OutModule {
            gain_db: out_db,
            ..OutModule::default()
        };
        let mut modules = zone.graph().modules().to_vec();
        if let Some(last) = modules.last_mut() {
            last.kind = ModuleKind::Out(out);
        }
        *zone.graph_mut() = Graph::new(modules, zone.graph().cables().to_vec()).unwrap();
        zone
    };
    let noise = |level: f32, lowpass_hz: f32| {
        in_a_row(vec![ModuleKind::Noise(NoiseModule {
            level,
            lowpass_hz,
            ..NoiseModule::default()
        })])
    };
    // A low tone through a lo-fi into a high-pass far over it: what is heard is what
    // the lo-fi's steps add.
    let stepped = |rate_hz: f32, mix: f32| {
        in_a_row(vec![
            sine_of(125.0, 1.0),
            ModuleKind::LoFi(LoFiModule {
                bits: 16.0,
                rate_hz,
                mix,
            }),
            ModuleKind::Filter(FilterModule {
                mode: FilterMode::HighPass,
                cutoff_hz: 4_000.0,
                resonance: 0.0,
                ..FilterModule::default()
            }),
        ])
    };
    // A 1 kHz sine through a resonator on it or two octaves over it, heard as far as
    // its mix says.
    let rung = |fixed_hz: f32, mix: f32, decay_ms: f32| {
        in_a_row(vec![
            sine_of(1_000.0, 0.1),
            ModuleKind::Resonator(ResonatorModule {
                pitch_tracking: PitchTracking::Fixed,
                fixed_hz,
                decay_ms,
                mix,
                ..ResonatorModule::default()
            }),
        ])
    };
    let sampled = |level: f32| {
        in_a_row(vec![sampler(
            Some("./tone.wav"),
            SamplerParams {
                root_midi: 60,
                loop_mode: SampleLoopMode::Forward,
                level,
                ..SamplerParams::default()
            },
        )])
    };
    // Each loud, and quiet by one amount, and how near it comes to where it is set.
    let cases = [
        (
            "oscillator",
            row(1.0, 0.0, 0.0, 1.0, 0.0),
            row(down, 0.0, 0.0, 1.0, 0.0),
            0.02,
        ),
        (
            "drive",
            row(1.0, 0.0, 0.0, 1.0, 0.0),
            row(1.0, -12.0, 0.0, 1.0, 0.0),
            0.02,
        ),
        (
            "filter",
            row(1.0, 0.0, 0.0, 1.0, 0.0),
            row(1.0, 0.0, 1.0, 1.0, 0.0),
            0.02,
        ),
        (
            "vca",
            row(1.0, 0.0, 0.0, 1.0, 0.0),
            row(1.0, 0.0, 0.0, down, 0.0),
            0.02,
        ),
        (
            "out",
            row(1.0, 0.0, 0.0, 1.0, 0.0),
            row(1.0, 0.0, 0.0, 1.0, -24.0),
            0.02,
        ),
        (
            "noise level",
            noise(1.0, 18_000.0),
            noise(down, 18_000.0),
            0.25,
        ),
        (
            "noise low-pass",
            noise(1.0, 18_000.0),
            noise(1.0, 300.0),
            0.25,
        ),
        (
            "lo-fi mix",
            stepped(1_000.0, 1.0),
            stepped(1_000.0, 0.0),
            0.05,
        ),
        (
            "lo-fi rate",
            stepped(1_000.0, 1.0),
            stepped(LOFI_MAX_RATE_HZ, 1.0),
            0.05,
        ),
        (
            "resonator mix",
            rung(4_000.0, 0.0, 200.0),
            rung(4_000.0, 1.0, 200.0),
            0.05,
        ),
        (
            "resonator pitch",
            rung(1_000.0, 1.0, 40.0),
            rung(4_000.0, 1.0, 40.0),
            0.05,
        ),
        ("sampler", sampled(1.0), sampled(down), 0.02),
    ];
    for (which, loud, quiet, near) in &cases {
        let full = settled(&mut sounding(sr, &at(loud), start(60, None)), &bank);
        let rest = settled(&mut sounding(sr, &at(quiet), start(60, None)), &bank);
        assert!(rest < full * 0.3, "{which}: {rest} against {full}");
        // Taking over a sounding voice, carrying on or struck again, it glides there:
        // within 6 dB of where it was a millisecond on, and there a tenth of a second on.
        for legato in [false, true] {
            let mut voice = sounding(sr, &at(loud), start(60, None));
            settled(&mut voice, &bank);
            voice.stage(&at(quiet)).take_over(start(60, None), legato);
            let first = loudness(&mut voice, &bank, 1);
            assert!(
                first > full * 0.5,
                "{which}: {first} against {full}, legato {legato}"
            );
            let there = settled(&mut voice, &bank);
            assert!(
                (there / rest - 1.0).abs() < *near,
                "{which}: {there} against {rest}, legato {legato}"
            );
        }
    }
}

/// The power at 1 kHz and at 2 kHz of the first millisecond a voice gives from where it
/// is, which holds a whole number of cycles of each.
fn first_cycle(voice: &mut ModularVoice, bank: &SampleBank) -> (f64, f64) {
    let heard: Vec<f64> = (0..48)
        .map(|_| f64::from(voice.next_frame(of(bank))[0]))
        .collect();
    let power = |hz: f64| {
        let (re, im) = heard
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (n, x)| {
                let phase = TAU * hz * n as f64 / 48_000.0;
                (re + x * phase.cos(), im + x * phase.sin())
            });
        (re * re + im * im) / (48.0 * 48.0)
    };
    (power(1_000.0), power(2_000.0))
}

#[test]
fn a_pitch_set_anew_glides_on_a_take_over_and_is_where_it_is_set_from_rest() {
    let (sr, bank) = (48_000.0, SampleBank::default());
    let (low, high) = (sine_of(1_000.0, 1.0), sine_of(2_000.0, 1.0));
    let (low, high) = (in_a_row(vec![low]), in_a_row(vec![high]));
    for legato in [false, true] {
        let mut voice = sounding(sr, &at(&low), start(60, None));
        settled(&mut voice, &bank);
        voice.stage(&at(&high)).take_over(start(60, None), legato);
        // A millisecond on, it is nearer where it was than where it goes.
        let (was, goes) = first_cycle(&mut voice, &bank);
        assert!(
            was > goes,
            "legato {legato}: {was} at 1 kHz, {goes} at 2 kHz"
        );
        settled(&mut voice, &bank);
        let (was, goes) = first_cycle(&mut voice, &bank);
        assert!(
            goes > was * 1e4,
            "legato {legato}: {was} at 1 kHz, {goes} at 2 kHz"
        );
    }
    let mut voice = sounding(sr, &at(&high), start(60, None));
    let (was, goes) = first_cycle(&mut voice, &bank);
    assert!(
        goes > was * 100.0,
        "from rest: {was} at 1 kHz, {goes} at 2 kHz"
    );
}

#[test]
fn an_lfos_rate_set_anew_glides_on_a_take_over_and_a_note_carried_on_keeps_its_phase() {
    let (sr, bank) = (48_000.0, SampleBank::default());
    let lfo = |rate_hz: f32| {
        in_a_row(vec![ModuleKind::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz,
            retrigger: true,
            bipolar: true,
            ..LfoModule::default()
        })])
    };
    let (slow, fast) = (lfo(0.01), lfo(40.0));
    // How far the LFO moves over a millisecond, from where it is.
    let moves = |voice: &mut ModularVoice| {
        let heard: Vec<f32> = (0..48).map(|_| voice.next_frame(of(&bank))[0]).collect();
        let (low, high) = heard.iter().fold((f32::MAX, f32::MIN), |(low, high), &x| {
            (low.min(x), high.max(x))
        });
        high - low
    };
    for legato in [false, true] {
        let mut voice = sounding(sr, &at(&slow), start(60, None));
        settled(&mut voice, &bank);
        voice.stage(&at(&fast)).take_over(start(60, None), legato);
        // At 40 Hz an LFO moves a quarter of its swing in a millisecond; gliding there
        // from a hundredth of a hertz, it moves a small part of that.
        let first = moves(&mut voice);
        assert!(first < 0.05, "legato {legato}: {first}");
        settled(&mut voice, &bank);
        let there = moves(&mut voice);
        assert!(there > 0.1, "legato {legato}: {there}");
    }
    // An LFO a quarter of the way round, taken over by a note that carries on, carries
    // on from there; one struck again starts again from the top of its swing's middle.
    for (legato, near) in [(true, 1.0_f32), (false, 0.0)] {
        let mut voice = sounding(sr, &at(&fast), start(60, None));
        for _ in 0..299 {
            voice.next_frame(of(&bank));
        }
        let before = voice.next_frame(of(&bank))[0];
        voice.stage(&at(&fast)).take_over(start(60, None), legato);
        let after = voice.next_frame(of(&bank))[0];
        let peak = before.abs();
        assert!(peak > 0.1, "{peak}");
        assert!(
            (after / peak - near).abs() < 0.05,
            "legato {legato}: {before} then {after}"
        );
    }
}

#[test]
fn an_oscillator_struck_again_starts_its_phase_again_and_one_carried_on_keeps_it() {
    let (sr, bank) = (48_000.0, SampleBank::default());
    // A sine a quarter of the way round at its start.
    let zone = in_a_row(vec![ModuleKind::Vco(VcoModule {
        waveform: Waveform::Sine,
        pitch_tracking: PitchTracking::Fixed,
        fixed_hz: 100.0,
        level: 1.0,
        phase_deg: 90.0,
        ..VcoModule::default()
    })]);
    let first = sounding(sr, &at(&zone), start(60, None)).next_frame(of(&bank))[0];
    assert!(first > 0.1, "{first}");
    for legato in [false, true] {
        let mut voice = sounding(sr, &at(&zone), start(60, None));
        // A quarter of a cycle on, it is at the middle of its swing.
        for _ in 0..119 {
            voice.next_frame(of(&bank));
        }
        let before = voice.next_frame(of(&bank))[0];
        assert!(before.abs() < 0.01, "{before}");
        voice.stage(&at(&zone)).take_over(start(60, None), legato);
        let after = voice.next_frame(of(&bank))[0];
        if legato {
            assert!(after.abs() < 0.02, "carried on: {after}");
        } else {
            assert!(
                (after - first).abs() < 1e-4,
                "struck again: {after} against {first}"
            );
        }
    }
}

#[test]
fn a_waveform_is_taken_at_once_by_a_note_that_takes_over_a_sounding_voice() {
    let (sr, bank) = (48_000.0, SampleBank::default());
    let shaped = |waveform| {
        in_a_row(vec![ModuleKind::Vco(VcoModule {
            waveform,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: 1_000.0,
            level: 1.0,
            ..VcoModule::default()
        })])
    };
    let (sine, saw) = (shaped(Waveform::Sine), shaped(Waveform::Saw));
    for legato in [false, true] {
        let mut voice = sounding(sr, &at(&sine), start(60, None));
        settled(&mut voice, &bank);
        voice.stage(&at(&saw)).take_over(start(60, None), legato);
        // A saw's second harmonic is half its first; a sine has none.
        let (first, second) = first_cycle(&mut voice, &bank);
        assert!(second > first * 0.1, "legato {legato}: {first}, {second}");
    }
}

#[test]
fn a_voice_plays_its_pitch_at_the_rate_it_is_made_at_however_slow() {
    let bank = SampleBank::default();
    let zone = build_zone(
        vec![
            module(
                1,
                "Osc",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 100.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    // A second of a 100 Hz sine crosses upwards a hundred times, at any rate.
    for sr in [1_000.0, 4_000.0, 48_000.0] {
        let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
        let heard: Vec<f32> = (0..sr as usize)
            .map(|_| voice.next_frame(of(&bank))[0])
            .collect();
        let rising = heard
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((99..=101).contains(&rising), "{rising} at {sr}");
    }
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

        let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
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
}

#[test]
fn raising_a_resonators_decay_under_a_note_lets_it_ring_on() {
    let bank = SampleBank::default();
    let short_zone = struck_plate(50.0, 0.85);
    let norm_4000 = ModuleParam::ResonatorDecay.spec().normalize(4_000.0);

    for sr in [44_100.0_f64, 48_000.0, 96_000.0, 192_000.0] {
        let ring = |raised: bool| {
            let mut voice = sounding(sr, &spec(&short_zone, 120.0), start(60, Some(480)));
            let mut late_peak = 0.0_f32;
            assert_no_heap_operations(|| {
                for frame in 0..sr as usize {
                    if raised && frame == (sr * 0.002) as usize {
                        voice.dial(m(4), ModuleParam::ResonatorDecay, norm_4000);
                    }
                    let f = voice.next_frame(of(&bank));
                    assert!(f[0].is_finite() && f[1].is_finite());
                    if frame >= (sr * 0.9) as usize {
                        late_peak = late_peak.max(f[0].abs()).max(f[1].abs());
                    }
                }
            });
            (voice.is_active(), late_peak)
        };
        assert_eq!(
            ring(false),
            (false, 0.0),
            "sr={sr}: a 50 ms resonator rang a second on"
        );
        let (active, late_peak) = ring(true);
        assert!(
            active && late_peak > 1e-4,
            "sr={sr}: a resonator raised to 4000 ms under its note stopped ringing (active={active}, late_peak={late_peak})"
        );
    }
}

#[test]
fn raising_a_resonators_decay_after_the_tail_began_lets_it_ring_on() {
    let bank = SampleBank::default();
    let short_zone = struck_plate(50.0, 0.85);
    // The strike's envelope is over 10 ms in, and the resonator rings on alone.
    let sr = 48_000.0_f64;
    let mut long_zone = short_zone.clone();
    adjust(&mut long_zone, 4, |kind| {
        if let ModuleKind::Resonator(res) = kind {
            res.decay_ms = 5_000.0;
        }
    });

    let mut voice_after_tail = sounding(sr, &spec(&short_zone, 120.0), start(60, Some(480)));
    let mut late_peak = 0.0_f32;
    assert_no_heap_operations(|| {
        for _ in 0..(sr * 0.025) as usize {
            let f = voice_after_tail.next_frame(of(&bank));
            assert!(f[0].is_finite() && f[1].is_finite());
        }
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
        "a resonator raised to 5000 ms in its tail stopped ringing (active={}, late_peak={late_peak})",
        voice_after_tail.is_active()
    );
}

#[test]
fn a_loop_that_runs_away_ends_its_voice_on_the_first_frame_it_is_not_a_level() {
    // Nothing bounds a cable that feeds back but what is patched into the loop. A loop
    // that gains with nothing in it grows past any level, and its voice ends on the first
    // frame a module gives, or the voice gives out, what is not a number or has no end,
    // which is silence; it gives nothing more.
    let bank = SampleBank::default();
    let full_vel = VoiceStart {
        velocity: Struck::new(1.0),
        ..start(60, None)
    };
    // The frame each run ends on, having been heard until then.
    let run = |zone: &Zone, sr: f64| {
        let mut voice = sounding(sr, &spec(zone, 120.0), full_vel);
        let mut ended = None;
        let mut loudest = 0.0_f32;
        assert_no_heap_operations(|| {
            for frame in 0..4_096 {
                let f = voice.next_frame(of(&bank));
                match ended {
                    None if !voice.is_active() => {
                        assert_eq!(f, [0.0; 2], "sr={sr}: {frame}");
                        ended = Some(frame);
                    }
                    None => {
                        assert!(f[0].is_finite() && f[1].is_finite(), "sr={sr}: {frame}");
                        loudest = f[0].abs().max(f[1].abs());
                    }
                    Some(_) => assert_eq!(f, [0.0; 2], "sr={sr}: {frame}"),
                }
            }
        });
        (ended, loudest)
    };
    // A sine into the output, and the loop beside it, heard or not.
    let unheard = build_zone(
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
                "Loop",
                ModuleKind::Vca(VcaModule {
                    gain: 2.0,
                    bias: 0.0,
                }),
            ),
            module(3, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 2, InPort::In, 2.0),
            cable(3, 1, 3, InPort::In, 1.0),
        ],
    );
    for sr in [8_000.0_f64, 44_100.0, 48_000.0, 96_000.0] {
        // What goes round the loop is four times as loud each frame from under a unit:
        // heard, it passes the most a frame holds, 2^128, in under seventy frames.
        let heard = runaway_zone(0.0, 0.0);
        assert!(heard.graph().compiled().has_feedback());
        let (ended, loudest) = run(&heard, sr);
        assert!(
            ended.is_some_and(|at| (40..70).contains(&at)),
            "sr={sr}: {ended:?}"
        );
        assert!(loudest > 1e37, "sr={sr}: {loudest}");
        // Unheard, it passes the most a module's level holds, 2^1024, in under five
        // hundred and thirty, and the voice ends with it.
        let (ended, loudest) = run(&unheard, sr);
        assert!(
            ended.is_some_and(|at| (480..530).contains(&at)),
            "sr={sr}: {ended:?}"
        );
        assert!(loudest > 0.1 && loudest < 2.0, "sr={sr}: {loudest}");
    }
}

#[test]
fn a_runaway_feedback_loop_into_a_sanitising_module_still_ends_its_voice() {
    // A feedback wire that overflows into a filter, resonator or lo-fi overflows before
    // the module sanitises its input, so the voice ends on that frame even when the loop
    // does not reach the output directly or passes through a saturating drive.
    let bank = SampleBank::default();
    let full_vel = VoiceStart {
        velocity: Struck::new(1.0),
        ..start(60, None)
    };
    let sine = || {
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
        )
    };
    let unheard_loop = |kind: ModuleKind| {
        build_zone(
            vec![
                sine(),
                module(2, "Loop", kind),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 2, 2, InPort::In, 2.0),
                cable(3, 1, 3, InPort::In, 1.0),
            ],
        )
    };
    let lp = FilterModule {
        mode: FilterMode::LowPass,
        cutoff_hz: 10_000.0,
        resonance: 0.0,
        ..FilterModule::default()
    };
    let lp6 = FilterModule {
        mode: FilterMode::LowPass6,
        cutoff_hz: 10_000.0,
        resonance: 0.0,
        ..FilterModule::default()
    };
    let resonator = ResonatorModule {
        mode: ResonatorMode::Plate,
        decay_ms: 200.0,
        mix: 1.0,
        ..ResonatorModule::default()
    };
    let lofi = LoFiModule {
        bits: 24.0,
        rate_hz: 48_000.0,
        ..LoFiModule::default()
    };
    let lp_via_vca = build_zone(
        vec![
            sine(),
            module(2, "Filter", ModuleKind::Filter(lp)),
            module(
                3,
                "VCA",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
            cable(3, 3, 2, InPort::In, 2.0),
            cable(4, 1, 4, InPort::In, 1.0),
        ],
    );
    let lofi_via_drive = build_zone(
        vec![
            sine(),
            module(2, "LoFi", ModuleKind::LoFi(lofi)),
            module(3, "Drive", ModuleKind::Drive(DriveModule::default())),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 2, InPort::In, 2.0),
            cable(3, 2, 3, InPort::In, 1.0),
            cable(4, 3, 4, InPort::In, 1.0),
        ],
    );

    let cases: [(&str, Zone); 6] = [
        ("Filter::LowPass", unheard_loop(ModuleKind::Filter(lp))),
        ("Filter::LowPass6", unheard_loop(ModuleKind::Filter(lp6))),
        ("Resonator", unheard_loop(ModuleKind::Resonator(resonator))),
        ("LoFi", unheard_loop(ModuleKind::LoFi(lofi))),
        ("Filter::LowPass->VCA", lp_via_vca),
        ("LoFi->Drive->Out", lofi_via_drive),
    ];

    for (name, zone) in &cases {
        assert!(zone.graph().compiled().has_feedback(), "{name}");
        let mut voice = sounding(48_000.0, &spec(zone, 120.0), full_vel);
        let mut blk = [[0.0_f32; 2]; 64];
        let mut fault_frame = None;
        let mut total = 0usize;
        assert_no_heap_operations(|| {
            for _ in 0..80 {
                let rendered = voice.render_block(of(&bank), &mut blk);
                for &frame in &blk[..rendered.frames] {
                    assert!(
                        frame[0].is_finite() && frame[1].is_finite(),
                        "{name} frame {total}: non-finite {frame:?}"
                    );
                    total += 1;
                }
                if rendered.faulted {
                    assert_eq!(blk[rendered.frames - 1], [0.0; 2], "{name}");
                    assert!(!voice.is_active(), "{name}");
                    fault_frame = Some(total - 1);
                    break;
                }
                assert!(voice.is_active(), "{name}: ended without faulting");
            }
        });
        assert!(
            fault_frame.is_some(),
            "{name}: runaway loop did not fault within 5,120 frames"
        );
        // Once ended, the voice stays silent.
        assert_eq!(voice.next_frame(of(&bank)), [0.0; 2], "{name}");
    }

    // A CV wire that overflows into a filter (which clamps octave modulation internally)
    // faults on the exact frame the CV wire overflows, strictly earlier than the slower
    // driving VCA loop overflows its own output.
    let cv_driver = |with_cv: bool| {
        let mut modules = vec![
            sine(),
            module(
                2,
                "Loop",
                ModuleKind::Vca(VcaModule {
                    gain: 1.5,
                    bias: 0.0,
                }),
            ),
            module(3, "Out", ModuleKind::Out(OutModule::default())),
        ];
        let mut cables = vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 2, InPort::In, 1.0),
            cable(3, 1, 3, InPort::In, 1.0),
        ];
        if with_cv {
            modules.push(module(4, "Filter", ModuleKind::Filter(lp)));
            cables.push(cable(4, 2, 4, InPort::Cv, 6.0));
        }
        build_zone(modules, cables)
    };
    let fault_at = |zone: &Zone| {
        let mut voice = sounding(48_000.0, &spec(zone, 120.0), full_vel);
        let mut blk = [[0.0_f32; 2]; 64];
        let mut total = 0usize;
        for _ in 0..80 {
            let rendered = voice.render_block(of(&bank), &mut blk);
            total += rendered.frames;
            if rendered.faulted {
                assert_eq!(blk[rendered.frames - 1], [0.0; 2]);
                assert!(!voice.is_active());
                return total - 1;
            }
        }
        panic!("CV runaway loop did not fault within 5,120 frames");
    };
    let base_fault = fault_at(&cv_driver(false));
    let cv_fault = fault_at(&cv_driver(true));
    assert!(
        cv_fault < base_fault,
        "overflowing Filter InPort::Cv wire must fault earlier than driver output ({cv_fault} vs {base_fault})"
    );
}

#[test]
fn every_kind_and_mode_renders_the_same_by_the_frame_as_by_the_block() {
    let sr = 48_000.0;
    let sample = synthetic_sample(2048, sr as u32, 330.0);
    let bank = SampleBank::from([(sample_key(1, 1, 1), sample)]);
    let mut frame_voice = ModularVoice::idle(sr);
    let mut block_voice = ModularVoice::idle(sr);

    for (name, zone, test_legato) in &every_kind_and_mode() {
        let zspec = spec(zone, 124.0);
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
        let zspec = spec(zone, 124.0);
        let (legato, frame, block) = (*test_legato, &mut frame_voice, &mut block_voice);
        assert_no_heap_operations(|| {
            played_both_ways(name, &zspec, legato, frame, block, &bank);
        });
    }
}

#[test]
fn a_zone_of_as_many_modules_as_a_zone_holds_plays_without_the_heap() {
    // An oscillator through as many drives as there is room for beside it and its Out.
    let mut kinds = vec![ModuleKind::Vco(VcoModule::default())];
    kinds.extend((2..MAX_MODULES_PER_ZONE).map(|_| ModuleKind::Drive(DriveModule::default())));
    let zone = in_a_row(kinds);
    assert_eq!(zone.graph().modules().len(), MAX_MODULES_PER_ZONE);
    let bank = SampleBank::default();
    let mut voice = ModularVoice::idle(48_000.0);
    let mut loudest = 0.0_f32;
    assert_no_heap_operations(|| {
        voice.stage(&at(&zone)).start(start(60, None));
        for _ in 0..480 {
            loudest = loudest.max(voice.next_frame(of(&bank))[0].abs());
        }
    });
    assert!(loudest > 0.01, "{loudest}");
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

    // Neither Sampler nor VCO feeding a VCA driven by Env + LFO is sealed by the
    // lifetime envelope alone.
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
            g.sealed_gates(g.lifetime_env_set(), SlotSet::EMPTY)
                .is_empty(),
            "{label}: expected non-strict VCA graph"
        );
        let mut voice = sounding(sr, &spec(zone, 120.0), start(60, None));
        assert!(
            voice.has_endless(g, SealMode::AfterEnvs, true),
            "{label}: LFO-opened VCA must keep source endless past the envelope"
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
    let mut voice_active = sounding(sr, &spec(&zone, 120.0), start(84, Some(4_800)));
    let mut active_energy = 0.0_f64;
    for _ in 0..2_400 {
        let f = voice_active.next_frame(of(&bank));
        active_energy += f64::from(f[0]) * f64::from(f[0]);
    }
    let active_rms = (active_energy / 2_400.0).sqrt();

    zone.graph_mut().set_bypass(m(3), true).unwrap(); // Bypass Filter
    let mut voice_byp = sounding(sr, &spec(&zone, 120.0), start(84, Some(4_800)));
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
    let mut voice_active = sounding(sr, &spec(&zone, 120.0), start(84, Some(4_800)));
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
    let mut live_voice = sounding(sr, &spec(&zone, 120.0), start(84, Some(9_600)));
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
    let mut silent_voice = sounding(sr, &spec(&silent_zone, 120.0), start(84, Some(2_400)));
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
    let mut byp_vca_voice = sounding(sr, &spec(&byp_vca_zone, 120.0), start(60, Some(240)));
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

#[test]
fn noise_struck_again_starts_from_its_notes_seed_and_carried_on_plays_on() {
    let bank = SampleBank::default();
    // Noise with both its filters at the ends of their ranges, out of the path.
    let zone = in_a_row(vec![ModuleKind::Noise(NoiseModule {
        highpass_hz: 20.0,
        lowpass_hz: 20_000.0,
        ..NoiseModule::default()
    })]);
    let heard = |voice: &mut ModularVoice, frames: usize| -> Vec<f32> {
        (0..frames)
            .map(|_| voice.next_frame(of(&bank))[0])
            .collect()
    };
    let seeded = |seed: u32| VoiceStart {
        seed,
        ..start(60, None)
    };
    for (legato, seed) in [(false, 9), (true, 9), (false, 10)] {
        let mut voice = sounding(48_000.0, &at(&zone), seeded(9));
        heard(&mut voice, 4_800);
        voice.stage(&at(&zone)).take_over(seeded(seed), legato);
        let after = heard(&mut voice, 480);
        if legato {
            // It plays on where the noise had got to.
            let mut on = sounding(48_000.0, &at(&zone), seeded(9));
            heard(&mut on, 4_800);
            assert!(after == heard(&mut on, 480));
        } else {
            // It plays what a note with its seed plays from rest.
            let mut fresh = sounding(48_000.0, &at(&zone), seeded(seed));
            assert!(after == heard(&mut fresh, 480), "seed {seed}");
        }
    }
}

/// A voice taken over to `to` and one taken over to `from`, each sounding `from` for a
/// fifth of a second first: what they give over the next half millisecond, and then
/// how the first sounds over the millisecond after.
fn taken_over_beside(
    from: &Zone,
    to: &Zone,
    legato: bool,
    bank: &SampleBank,
) -> (Vec<f32>, Vec<f32>, (f64, f64)) {
    let (sr, note) = (48_000.0, start(60, None));
    let (mut taken, mut kept) = (sounding(sr, &at(from), note), sounding(sr, &at(from), note));
    settled(&mut taken, bank);
    settled(&mut kept, bank);
    taken.stage(&at(to)).take_over(note, legato);
    kept.stage(&at(from)).take_over(note, legato);
    let heard = |voice: &mut ModularVoice| -> Vec<f32> {
        (0..24).map(|_| voice.next_frame(of(bank))[0]).collect()
    };
    let (moved, stayed) = (heard(&mut taken), heard(&mut kept));
    (moved, stayed, first_cycle(&mut taken, bank))
}

/// How far apart two stretches of sound are, as a share of how loud the second is.
fn share_apart(one: &[f32], other: &[f32]) -> f32 {
    let off: f32 = one.iter().zip(other).map(|(a, b)| (a - b).abs()).sum();
    off / other.iter().map(|b| b.abs()).sum::<f32>()
}

#[test]
fn a_resonator_glides_its_pitch_and_its_decay_on_any_take_over() {
    let bank = SampleBank::default();
    // A 1 kHz sine through a resonator heard alone.
    let rung = |fixed_hz: f32, decay_ms: f32| {
        in_a_row(vec![
            sine_of(1_000.0, 0.1),
            ModuleKind::Resonator(ResonatorModule {
                pitch_tracking: PitchTracking::Fixed,
                fixed_hz,
                decay_ms,
                mix: 1.0,
                ..ResonatorModule::default()
            }),
        ])
    };
    for legato in [false, true] {
        // Sent an octave up, it still rings nearer where it was than where it goes over
        // the millisecond after the first half.
        let (_, _, (was, goes)) =
            taken_over_beside(&rung(1_000.0, 400.0), &rung(2_000.0, 400.0), legato, &bank);
        assert!(
            was > goes * 2.0,
            "legato {legato}: {was} at 1 kHz, {goes} at 2 kHz"
        );
        // Its decay sent ten times shorter, it is within a fiftieth of where it was over
        // that first half millisecond.
        let (moved, stayed, _) =
            taken_over_beside(&rung(1_000.0, 400.0), &rung(1_000.0, 40.0), legato, &bank);
        let off = share_apart(&moved, &stayed);
        assert!(off < 0.02, "legato {legato}: {off}");
    }
}

#[test]
fn a_lo_fi_glides_its_settings_on_a_take_over_from_where_they_were() {
    let bank = SampleBank::default();
    // A low sine through a lo-fi, with nothing after it, at 137 Hz so that a fifth of a
    // second on it is not at the start of a cycle.
    let crushed = |bits: f32, rate_hz: f32, mix: f32| {
        in_a_row(vec![
            sine_of(137.0, 1.0),
            ModuleKind::LoFi(LoFiModule { bits, rate_hz, mix }),
        ])
    };
    let from = crushed(4.0, 1_000.0, 1.0);
    // Its depth is left out: the levels it rounds to move with it, so any move in it
    // moves a frame by up to one level.
    let cases = [
        ("rate", crushed(4.0, LOFI_MAX_RATE_HZ, 1.0)),
        ("mix", crushed(4.0, 1_000.0, 0.0)),
    ];
    for (which, to) in &cases {
        // Carried on, its first half millisecond has gone a small part of the way from
        // where it was to where it goes, which is a long way.
        let (moved, stayed, _) = taken_over_beside(&from, to, true, &bank);
        let mut there = sounding(48_000.0, &at(to), start(60, None));
        settled(&mut there, &bank);
        let mut was = sounding(48_000.0, &at(&from), start(60, None));
        settled(&mut was, &bank);
        let heard = |voice: &mut ModularVoice| -> Vec<f32> {
            (0..24).map(|_| voice.next_frame(of(&bank))[0]).collect()
        };
        let (goes, stays) = (heard(&mut there), heard(&mut was));
        let (gone, whole) = (share_apart(&moved, &stayed), share_apart(&goes, &stays));
        assert!(whole > 0.02, "{which}: {whole}");
        assert!(gone < whole * 0.25, "{which}: {gone} of {whole}");
    }
}

#[test]
fn a_resonator_follows_its_pitch_to_within_a_ten_thousandth_of_it() {
    // A resonator rung at 1 kHz, its pitch then moved under it by a sounding note: by
    // two ten-thousandths it is heard to move, and by half of one it rings as it was.
    let bank = SampleBank::default();
    let rung = |fixed_hz: f32| {
        in_a_row(vec![
            sine_of(1_000.0, 0.1),
            ModuleKind::Resonator(ResonatorModule {
                pitch_tracking: PitchTracking::Fixed,
                fixed_hz,
                decay_ms: 2_000.0,
                mix: 1.0,
                ..ResonatorModule::default()
            }),
        ])
    };
    let moved_to = |fixed_hz: f32| {
        let mut voice = sounding(48_000.0, &spec(&rung(1_000.0), 120.0), start(60, None));
        for _ in 0..4_800 {
            voice.next_frame(of(&bank));
        }
        voice
            .stage(&spec(&rung(fixed_hz), 120.0))
            .take_over(start(60, None), true);
        (0..9_600)
            .map(|_| voice.next_frame(of(&bank))[0])
            .collect::<Vec<_>>()
    };
    let still = moved_to(1_000.0);
    assert!(moved_to(1_000.05) == still);
    assert!(moved_to(1_000.2) != still);
}

#[test]
fn a_note_glides_in_from_no_further_than_the_ends_of_the_keys_and_not_at_all_from_what_is_not_a_number(
) {
    // A zone played one note at a time, gliding over 200 ms, struck on key 60 as if its
    // last note had reached `from`: from past the top key, 127, it is heard as from 127;
    // from past the bottom, 0, as from 0; and from what is not a number as from 60.
    let mut zone = default_synth_zone();
    zone.set_voice(
        zone.playing()
            .voice()
            .with_voice_mode(VoiceMode::Mono)
            .with_glide_ms(200.0)
            .unwrap(),
    );
    let gliding_from = |from: f64| {
        let begun = VoiceStart {
            glide_from_pitch: Some(from),
            ..start(60, None)
        };
        sounding(48_000.0, &spec(&zone, 120.0), begun)
    };
    let glide = apart(&mut gliding_from(127.0), &mut gliding_from(60.0));
    assert!(glide > 0.1, "a glide from 127 is heard: {glide}");
    for (from, heard_as) in [(200.0, 127.0), (-50.0, 0.0), (f64::NAN, 60.0)] {
        let (mut moved, mut held) = (gliding_from(from), gliding_from(heard_as));
        let apart = apart(&mut moved, &mut held);
        assert!(apart < 1e-9, "from {from}: {apart}");
    }
}

#[test]
fn a_module_passed_by_under_a_note_crosses_over_with_no_step() {
    let bank = SampleBank::default();
    // A 1 kHz sine under a low-pass at 45 Hz, which leaves almost none of it.
    let zone = in_a_row(vec![
        sine_of(1_000.0, 1.0),
        ModuleKind::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 45.0,
            resonance: 0.0,
            ..FilterModule::default()
        }),
    ]);
    let mut passed = zone.clone();
    passed.graph_mut().set_bypass(m(2), true).unwrap();
    // The most a frame moves from the one before, over a tenth of a second.
    let largest_step = |voice: &mut ModularVoice, mut last: f32| {
        (0..4_800).fold(0.0_f32, |largest, _| {
            let now = voice.next_frame(of(&bank))[0];
            let step = (now - last).abs();
            last = now;
            largest.max(step)
        })
    };
    let mut sine = sounding(48_000.0, &spec(&passed, 120.0), start(60, None));
    let first = sine.next_frame(of(&bank))[0];
    let sine_step = largest_step(&mut sine, first);
    // Passed by, or brought back, it moves by no more than the sine alone does.
    for (from, to) in [(&zone, &passed), (&passed, &zone)] {
        let mut voice = sounding(48_000.0, &spec(from, 120.0), start(60, None));
        let mut last = 0.0;
        for _ in 0..4_800 {
            last = voice.next_frame(of(&bank))[0];
        }
        voice.follow_zone(to, to.playing(), Common::default());
        let crossing = largest_step(&mut voice, last);
        assert!(
            crossing < sine_step * 1.05,
            "{crossing} against {sine_step}"
        );
    }
}

#[test]
fn every_module_that_draws_on_a_notes_seed_sounds_at_seed_zero_and_apart_from_seed_one() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let free = |vco: VcoModule| {
        let mut zone = build_zone(
            vec![
                module(1, "Osc", ModuleKind::Vco(vco)),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let voice = zone.playing().voice();
        zone.set_voice(voice.with_phase_reset(false));
        zone
    };
    let into_out = |kind: ModuleKind| {
        build_zone(
            vec![
                module(1, "Source", kind),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        )
    };
    let users = [
        ("noise", into_out(ModuleKind::Noise(NoiseModule::default()))),
        (
            "a random LFO",
            into_out(ModuleKind::Lfo(LfoModule {
                shape: LfoShape::SampleHold,
                rate_hz: 40.0,
                ..LfoModule::default()
            })),
        ),
        ("a free-running oscillator", free(VcoModule::default())),
        (
            "a free-running oscillator's copies",
            free(VcoModule {
                unison_voices: 5,
                ..VcoModule::default()
            }),
        ),
    ];
    for (user, zone) in users {
        let heard = |seed| {
            let note = VoiceStart {
                seed,
                ..start(60, None)
            };
            let mut voice = sounding(sr, &spec(&zone, 120.0), note);
            (0..2_400)
                .map(|_| voice.next_frame(of(&bank))[0])
                .collect::<Vec<_>>()
        };
        let (zero, one) = (heard(0), heard(1));
        let loudest = zero.iter().fold(0.0_f32, |most, x| most.max(x.abs()));
        assert!(loudest > 0.05, "{user}: {loudest} at seed 0");
        assert!(zero != one, "{user}");
    }
}

/// A level held still for fifty seconds: a square LFO a hundredth of a hertz slow into
/// the output, with no envelope, so the voice's own gate is all that closes it.
fn held_level() -> Zone {
    build_zone(
        vec![
            module(
                1,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Square,
                    rate_hz: 0.01,
                    retrigger: true,
                    ..LfoModule::default()
                }),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    )
}

/// A looped sample of one steady level, played by a sampler alone.
fn held_sample() -> (Zone, SampleBank) {
    let params = SamplerParams {
        loop_mode: SampleLoopMode::Forward,
        ..SamplerParams::default()
    };
    let zone = build_zone(
        vec![
            module(1, "Sampler", sampler(None, params)),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let level = crate::modular_voice::fixture::sample(48_000, vec![0.5; 4_800].into(), None);
    (
        zone,
        SampleBank::from([(sample_key(TAKEN_RACK, 1, 1), level)]),
    )
}

/// What a voice gives over `frames`, against what it gave on the frame before `end`
/// ended its note, frame by frame from the frame after.
fn falling(
    zone: &Zone,
    bank: &SampleBank,
    mut end: impl FnMut(&mut ModularVoice, usize),
    frames: usize,
) -> (Vec<f64>, Box<ModularVoice>) {
    let mut voice = sounding(48_000.0, &at(zone), start(60, None));
    let mut before = 0.0;
    for _ in 0..480 {
        before = f64::from(voice.next_frame(of(bank))[0]);
    }
    assert!(before > 0.1, "{before}");
    let heard = (0..frames)
        .map(|n| {
            end(&mut voice, n);
            f64::from(voice.next_frame(of(bank))[0]) / before
        })
        .collect();
    (heard, voice)
}

#[test]
fn a_note_ended_falls_sixty_decibels_in_its_own_time_from_its_next_frame() {
    // A choke in 3.5 ms, and a note let go or forced to end in 10 ms, at 48 kHz:
    // both through the voice's gate and through a sampler's own release, once and not
    // twice.
    let bank = SampleBank::default();
    let (sample, sample_bank) = held_sample();
    type End = fn(&mut ModularVoice);
    let ends: [(&str, End, usize); 3] = [
        ("choked", ModularVoice::choke, 168),
        ("let go", ModularVoice::note_off, 480),
        ("forced", ModularVoice::force_release, 480),
    ];
    for (how, end, frames) in ends {
        let once = |voice: &mut ModularVoice, n: usize| {
            if n == 0 {
                end(voice);
            }
        };
        let step = 10f64.powf(-3.0 / frames as f64);

        let (heard, _) = falling(&held_level(), &bank, once, frames);
        // The frame after it ends is the first step down, and the last of its time is
        // 60 dB down.
        assert!(
            (heard[0] / step - 1.0).abs() < 1e-3,
            "gate {how}: {}",
            heard[0]
        );
        let down = heard[frames - 1];
        assert!((down / 1e-3 - 1.0).abs() < 0.05, "gate {how}: {down}");

        // A sampler zone falls along its own release once (60 dB down in its time, not
        // squared by a second output fade).
        let (heard_smp, _) = falling(&sample, &sample_bank, once, frames + 1);
        assert!(
            (heard_smp[0] - 1.0).abs() < 1e-3,
            "sampler {how} [0]: {}",
            heard_smp[0]
        );
        assert!(
            (heard_smp[1] / step - 1.0).abs() < 1e-3,
            "sampler {how} [1]: {}",
            heard_smp[1]
        );
        let down_smp = heard_smp[frames];
        assert!(
            (down_smp / 1e-3 - 1.0).abs() < 0.05,
            "sampler {how} [{frames}]: {down_smp}"
        );
    }
}

#[test]
fn a_note_let_go_again_as_it_falls_goes_on_falling_as_it_was() {
    // Through the voice's gate, and through a sampler's own release.
    let (sample, sample_bank) = held_sample();
    for (zone, bank) in [(held_level(), SampleBank::default()), (sample, sample_bank)] {
        let once = |voice: &mut ModularVoice, n: usize| {
            if n == 0 {
                voice.note_off();
            }
        };
        let again = |voice: &mut ModularVoice, _: usize| voice.note_off();
        let (falls, _) = falling(&zone, &bank, once, 480);
        let (let_go_again, _) = falling(&zone, &bank, again, 480);
        assert!(falls[479] < 1e-2, "{}", falls[479]);
        assert!(let_go_again == falls);
    }
}

#[test]
fn a_note_choked_and_then_let_go_goes_on_falling_in_the_chokes_time() {
    // Through the voice's gate, and through a sampler's own release.
    let (sample, sample_bank) = held_sample();
    for (zone, bank) in [(held_level(), SampleBank::default()), (sample, sample_bank)] {
        let choked = |voice: &mut ModularVoice, n: usize| {
            if n == 0 {
                voice.choke();
            }
        };
        let then_let_go = |voice: &mut ModularVoice, n: usize| match n {
            0 => voice.choke(),
            _ => voice.note_off(),
        };
        let (falls, _) = falling(&zone, &bank, choked, 168);
        let (let_go, _) = falling(&zone, &bank, then_let_go, 168);
        assert!(falls[167] < 2e-3, "{}", falls[167]);
        assert!(let_go == falls);
    }
}

#[test]
fn a_looped_sample_let_go_ends_its_voice_once_it_has_fallen_below_what_is_heard() {
    // 140 dB down, where nothing is heard, is seven-thirds of 10 ms on.
    let (zone, bank) = held_sample();
    let once = |voice: &mut ModularVoice, n: usize| {
        if n == 0 {
            voice.note_off();
        }
    };
    let (_, mut voice) = falling(&zone, &bank, once, 1_100);
    assert!(voice.is_active(), "it ended early");
    for _ in 0..40 {
        voice.next_frame(of(&bank));
    }
    assert!(!voice.is_active(), "it never ended");
}

#[test]
fn a_free_running_lfo_is_where_the_frames_handed_to_its_note_put_it_at_any_rate() {
    let bank = SampleBank::default();
    let zone = build_zone(
        vec![
            module(
                1,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    rate_hz: 3.0,
                    retrigger: false,
                    ..LfoModule::default()
                }),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    for sr in [24_000.0, 48_000.0, 96_000.0] {
        let heard = |clock: u64, frames: usize| {
            let note = VoiceStart {
                clock,
                ..start(60, None)
            };
            let mut voice = sounding(sr, &spec(&zone, 120.0), note);
            (0..frames)
                .map(|_| voice.next_frame(of(&bank))[0])
                .collect::<Vec<_>>()
        };
        // Struck 5 000 frames in, it is where one struck at the start has got to by
        // then: at 24 kHz, a quarter of a turn and more.
        let from_start = heard(0, 6_000);
        let later = heard(5_000, 1_000);
        assert!(from_start[0].abs() < 1e-6, "at {sr}");
        for (n, (a, b)) in later.iter().zip(&from_start[5_000..]).enumerate() {
            assert!((a - b).abs() < 1e-4, "at {sr}, frame {n}: {a} against {b}");
        }
    }
}

#[test]
fn unbypassing_a_gating_vca_before_a_forced_release_keeps_the_envelopes_release() {
    // A gating VCA that is unbypassed live already aims to gate the voice, even while
    // its bypass crossfade is still gliding back in: a forced release right away follows
    // the envelope's release rather than cutting off on the fallback gate.
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let vco = module(
        1,
        "VCO",
        ModuleKind::Vco(VcoModule {
            waveform: Waveform::Sine,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: 220.0,
            level: 1.0,
            ..VcoModule::default()
        }),
    );
    let env = module(
        2,
        "Env",
        ModuleKind::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.0,
            decay_ms: 10.0,
            sustain: 1.0,
            release_ms: 500.0,
            trigger_mode: TriggerMode::Gate,
            ..EnvModule::default()
        }),
    );
    let mut vca_bypassed = module(
        3,
        "VCA",
        ModuleKind::Vca(VcaModule {
            gain: 1.0,
            bias: 0.0,
        }),
    );
    vca_bypassed.bypassed = true;
    let vca_active = module(
        3,
        "VCA",
        ModuleKind::Vca(VcaModule {
            gain: 1.0,
            bias: 0.0,
        }),
    );
    let out = module(4, "Out", ModuleKind::Out(OutModule::default()));
    let cables = vec![
        cable(1, 1, 3, InPort::In, 1.0),
        cable(2, 2, 3, InPort::Cv, 1.0),
        cable(3, 3, 4, InPort::In, 1.0),
    ];
    let bypassed_zone = build_zone(
        vec![vco.clone(), env.clone(), vca_bypassed, out.clone()],
        cables.clone(),
    );
    let active_zone = build_zone(vec![vco, env, vca_active, out], cables);

    let mut voice = sounding(sr, &spec(&active_zone, 120.0), start(60, None));
    for _ in 0..64 {
        let _ = voice.next_frame(of(&bank));
    }
    voice.follow_zone(&bypassed_zone, bypassed_zone.playing(), Common::default());
    for _ in 0..480 {
        let _ = voice.next_frame(of(&bank));
    }
    voice.follow_zone(&active_zone, active_zone.playing(), Common::default());
    voice.force_release();

    let mut tail = Vec::with_capacity(2_000);
    for _ in 0..2_000 {
        tail.push(voice.next_frame(of(&bank))[0]);
    }
    assert!(
        voice.is_active(),
        "voice must follow the 500 ms envelope release instead of closing on the fallback gate"
    );
    let rms = (tail[1_200..1_600]
        .iter()
        .map(|&s| f64::from(s) * f64::from(s))
        .sum::<f64>()
        / 400.0)
        .sqrt();
    assert!(
        rms > 0.1,
        "expected audible envelope release tail after unbypassing VCA, got rms={rms}"
    );
}

#[test]
fn reusing_a_larger_voice_for_a_one_shot_sampler_zone_ignores_note_off() {
    // Reusing a voice from a zone with more modules drops the extra node slots so a
    // stale oscillator past the new graph's end cannot clear one-shot sampler handling.
    let sr = 48_000.0;
    let key = sample_key(1, 1, 1);
    let sample = synthetic_sample(4_800, sr as u32, 440.0);
    let bank = SampleBank::from([(key, sample)]);

    let big_zone = build_zone(
        vec![
            module(1, "VCO1", ModuleKind::Vco(VcoModule::default())),
            module(2, "VCO2", ModuleKind::Vco(VcoModule::default())),
            module(3, "VCO3", ModuleKind::Vco(VcoModule::default())),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 4, InPort::In, 0.3),
            cable(2, 2, 4, InPort::In, 0.3),
            cable(3, 3, 4, InPort::In, 0.3),
        ],
    );
    let one_shot_zone = build_zone(
        vec![
            module(
                1,
                "Smp",
                sampler(
                    Some("./hit.wav"),
                    SamplerParams {
                        root_midi: 60,
                        sample_end: 4_800,
                        one_shot: true,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );

    let mut voice = ModularVoice::idle(sr);
    voice.stage(&spec(&big_zone, 120.0)).start(start(60, None));
    for _ in 0..64 {
        let _ = voice.next_frame(of(&bank));
    }

    voice
        .stage(&spec(&one_shot_zone, 120.0))
        .start(start(60, Some(100)));
    let mut frames = 0usize;
    while voice.is_active() && frames < 6_000 {
        let _ = voice.next_frame(of(&bank));
        frames += 1;
    }
    assert!(
        !voice.is_active(),
        "one-shot sample must finish once it reaches sample_end"
    );
    assert!(
        frames >= 4_700,
        "one-shot sampler must ignore note_off at frame 100 and play through (got {frames} frames)"
    );
}

/// A 220 Hz sine through an amplifier opened by an envelope, at `bias` and `release_ms`.
fn biased_vca_zone(bias: f32, env: EnvModule) -> Zone {
    build_zone(
        vec![
            module(1, "VCO", sine_of(220.0, 0.8)),
            module(2, "VCA", ModuleKind::Vca(VcaModule { gain: 1.0, bias })),
            module(3, "Env", ModuleKind::Env(env)),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
        ],
    )
}

/// A 220 Hz sine through an enveloped zero-bias VCA alongside a second 330 Hz sine
/// cabled straight to the output.
fn parallel_ungated_vco_zone(env: EnvModule) -> Zone {
    build_zone(
        vec![
            module(1, "Gated", sine_of(220.0, 0.8)),
            module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
            module(3, "Env", ModuleKind::Env(env)),
            module(4, "Direct", sine_of(330.0, 0.8)),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 5, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
        ],
    )
}

/// Maximum frame-to-frame step across a mono sample slice.
fn max_step(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0_f32, f32::max)
}

#[test]
fn a_biased_vca_fades_out_smoothly_over_ten_milliseconds_after_release_and_envelope_end() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.5,
        release_ms: 25.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };
    // Release at 100 ms, envelope ends at 125 ms: output at 125 ms is ~0.23 and fades
    // cleanly over 10 ms to -60 dB instead of hard-cutting.
    let zone = biased_vca_zone(0.5, gate_env);
    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, Some(4_800)));
    let mut out = Vec::with_capacity(9_600);
    while voice.is_active() && out.len() < 9_600 {
        out.push(voice.next_frame(of(&bank))[0]);
    }
    assert!(!voice.is_active(), "voice must retire cleanly");
    // Must not cut at 125 ms (frame 6_000): 10 ms to -60 dB takes ~1_120 frames to -140 dB.
    assert!(
        out.len() > 6_900 && out.len() < 7_400,
        "expected ~23 ms fade after 125 ms envelope end, retired at frame {}",
        out.len()
    );
    let steady = max_step(&out[2_000..4_000]);
    let at_env_end = out[5_950..6_050]
        .iter()
        .map(|s| s.abs())
        .fold(0.0_f32, f32::max);
    let after_10ms = out[6_480..6_600]
        .iter()
        .map(|s| s.abs())
        .fold(0.0_f32, f32::max);
    assert!(
        at_env_end > 0.15,
        "bias bleed must be audible at env end: {at_env_end}"
    );
    assert!(
        after_10ms < at_env_end * 5e-3,
        "bias bleed must fall ~60 dB in 10 ms: at_env_end={at_env_end}, after_10ms={after_10ms}"
    );
    let fade_step = max_step(&out[5_900..]);
    assert!(
        fade_step <= steady * 1.15,
        "biased VCA fade-out must not click: fade_step={fade_step}, steady={steady}"
    );
    let last_nonzero = out
        .iter()
        .rev()
        .find(|&&s| s != 0.0)
        .copied()
        .unwrap_or(0.0);
    assert!(
        last_nonzero.abs() < 1e-5,
        "voice must fade to silence before retiring: last_nonzero={last_nonzero}"
    );

    // Opposite ordering: short one-shot envelope finishes at ~20 ms while key stays held
    // until 150 ms; bias bleed sounds until key-up and then fades smoothly over 10 ms.
    let short_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 20.0,
        sustain: 0.0,
        release_ms: 10.0,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    };
    let held_zone = biased_vca_zone(0.5, short_env);
    let mut held_voice = sounding(sr, &spec(&held_zone, 120.0), start(60, Some(7_200)));
    let mut held_out = Vec::with_capacity(10_000);
    while held_voice.is_active() && held_out.len() < 10_000 {
        held_out.push(held_voice.next_frame(of(&bank))[0]);
    }
    assert!(
        !held_voice.is_active(),
        "held biased voice must retire after key-up"
    );
    assert!(
        held_out.len() > 8_100 && held_out.len() < 8_600,
        "expected ~23 ms fade after 150 ms key-up, retired at frame {}",
        held_out.len()
    );
    let held_peak = held_out[4_800..7_000]
        .iter()
        .map(|s| s.abs())
        .fold(0.0_f32, f32::max);
    let held_steady = max_step(&held_out[4_800..7_000]);
    let held_fade_step = max_step(&held_out[7_100..]);
    assert!(
        held_peak > 0.15,
        "bias bleed must continue while key is held: {held_peak}"
    );
    assert!(
        held_fade_step <= held_steady * 1.15,
        "key-up fade after env end must not click: fade_step={held_fade_step}, steady={held_steady}"
    );
}

#[test]
fn a_parallel_ungated_oscillator_beside_an_enveloped_vca_fades_out_smoothly() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.5,
        release_ms: 25.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };
    let zone = parallel_ungated_vco_zone(gate_env);
    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, Some(4_800)));
    let mut out = Vec::with_capacity(9_600);
    while voice.is_active() && out.len() < 9_600 {
        out.push(voice.next_frame(of(&bank))[0]);
    }
    assert!(
        !voice.is_active(),
        "parallel ungated voice must retire cleanly"
    );
    assert!(
        out.len() > 6_900 && out.len() < 7_400,
        "expected smooth ~23 ms fade past 125 ms env end, got frame {}",
        out.len()
    );
    let steady = max_step(&out[2_000..4_000]);
    let at_env_end = out[5_950..6_050]
        .iter()
        .map(|s| s.abs())
        .fold(0.0_f32, f32::max);
    assert!(
        at_env_end > 0.3,
        "direct oscillator must still sound at env end: {at_env_end}"
    );
    let fade_step = max_step(&out[5_900..]);
    assert!(
        fade_step <= steady * 1.15,
        "parallel ungated fade must not click: fade_step={fade_step}, steady={steady}"
    );
}

#[test]
fn live_vca_bias_modulation_and_live_vca_bypass_end_smoothly_without_cutting() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.6,
        release_ms: 25.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };

    // 1. Bias starts at 0.0 and is raised to 0.5 mid-note: must fade smoothly over 10 ms
    //    after release and envelope end instead of hard-cutting.
    let zero_bias = biased_vca_zone(0.0, gate_env);
    let mut raised = sounding(sr, &spec(&zero_bias, 120.0), start(60, Some(4_800)));
    let mut raised_out = Vec::with_capacity(9_600);
    let pos_half = ModuleParam::VcaBias.spec().normalize(0.5);
    while raised.is_active() && raised_out.len() < 9_600 {
        if raised_out.len() == 2_400 {
            raised.dial(m(2), ModuleParam::VcaBias, pos_half);
        }
        raised_out.push(raised.next_frame(of(&bank))[0]);
    }
    assert!(!raised.is_active());
    assert!(
        raised_out.len() > 6_900 && raised_out.len() < 7_400,
        "raised bias must fade over ~23 ms past 125 ms env end, got {}",
        raised_out.len()
    );
    let raised_steady = max_step(&raised_out[3_600..4_800]);
    assert!(
        max_step(&raised_out[5_900..]) <= raised_steady * 1.15,
        "raised bias fade must not click"
    );

    // 2. Bias starts at 0.5 and is dropped to 0.0 early enough to settle before env ends:
    //    VCA seals cleanly and voice ends right when the envelope ends.
    let half_bias = biased_vca_zone(0.5, gate_env);
    let mut dropped_early = sounding(sr, &spec(&half_bias, 120.0), start(60, Some(4_800)));
    let mut early_out = Vec::with_capacity(9_600);
    let pos_zero = ModuleParam::VcaBias.spec().normalize(0.0);
    while dropped_early.is_active() && early_out.len() < 9_600 {
        if early_out.len() == 1_200 {
            dropped_early.dial(m(2), ModuleParam::VcaBias, pos_zero);
        }
        early_out.push(dropped_early.next_frame(of(&bank))[0]);
    }
    assert!(!dropped_early.is_active());
    assert!(
        (5_980..=6_050).contains(&early_out.len()),
        "bias settled to zero before env end must retire with the envelope at ~6000, got {}",
        early_out.len()
    );

    // 3. Bias dropped to 0.0 just 1 ms before env ends (still gliding when env finishes):
    //    must not hard-cut while bias is still non-zero; glides smoothly to exact zero.
    let mut dropped_late = sounding(sr, &spec(&half_bias, 120.0), start(60, Some(4_800)));
    let mut late_out = Vec::with_capacity(12_000);
    while dropped_late.is_active() && late_out.len() < 12_000 {
        if late_out.len() == 5_952 {
            dropped_late.dial(m(2), ModuleParam::VcaBias, pos_zero);
        }
        late_out.push(dropped_late.next_frame(of(&bank))[0]);
    }
    assert!(!dropped_late.is_active());
    assert!(
        late_out.len() > 7_800,
        "late bias drop must keep voice alive through the 4 ms bias glide (~8400 frames) rather than slamming the 10 ms output gate (~7120), got {}",
        late_out.len()
    );
    let late_steady = max_step(&late_out[2_000..4_000]);
    assert!(
        max_step(&late_out[5_900..]) <= late_steady * 1.15,
        "late bias drop glide must not click"
    );

    // 4. Gating VCA bypassed while sounding: once key is up and env ends, fades over 10 ms.
    let mut bypassed = zero_bias.clone();
    bypassed.graph_mut().set_bypass(m(2), true).unwrap();
    let mut byp_voice = sounding(sr, &spec(&zero_bias, 120.0), start(60, Some(4_800)));
    let mut byp_out = Vec::with_capacity(9_600);
    while byp_voice.is_active() && byp_out.len() < 9_600 {
        if byp_out.len() == 2_400 {
            byp_voice.follow_zone(&bypassed, bypassed.playing(), Common::default());
        }
        byp_out.push(byp_voice.next_frame(of(&bank))[0]);
    }
    assert!(!byp_voice.is_active());
    assert!(
        byp_out.len() > 6_900 && byp_out.len() < 7_400,
        "live-bypassed gating VCA must fade smoothly past 125 ms env end, got {}",
        byp_out.len()
    );
    let byp_steady = max_step(&byp_out[3_600..4_800]);
    assert!(
        max_step(&byp_out[5_900..]) <= byp_steady * 1.15,
        "live-bypassed VCA fade must not click"
    );
}

#[test]
fn a_finite_tail_behind_a_biased_vca_rings_out_naturally_after_the_envelopes() {
    let sr = 48_000.0;
    let empty_bank = SampleBank::default();
    let strike_env = EnvModule {
        mode: EnvMode::HoldDecay,
        attack_ms: 0.5,
        hold_ms: 0.0,
        decay_ms: 10.0,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    };
    let amp_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 15.0,
        sustain: 0.5,
        release_ms: 20.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };

    // 1. Series VCAs: Noise -> StrikeVca(bias=0) -> Plate(1200ms) -> AmpVca(bias=0.25) -> Out.
    //    No continuous source reaches Out once StrikeVca seals, so Plate rings out through
    //    the biased outer VCA without 10 ms truncation.
    let series_zone = build_zone(
        vec![
            module(1, "Noise", ModuleKind::Noise(NoiseModule::default())),
            module(2, "StrikeVca", ModuleKind::Vca(VcaModule::default())),
            module(3, "StrikeEnv", ModuleKind::Env(strike_env)),
            module(
                4,
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 1_200.0,
                    brightness: 0.75,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(
                5,
                "AmpVca",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.25,
                }),
            ),
            module(6, "AmpEnv", ModuleKind::Env(amp_env)),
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
    let mut series_voice = sounding(sr, &spec(&series_zone, 120.0), start(60, Some(1_440)));
    let mut late_peak = 0.0_f32;
    for i in 0..(sr * 0.45) as usize {
        let f = series_voice.next_frame(of(&empty_bank));
        if i >= (sr * 0.25) as usize {
            late_peak = late_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        series_voice.is_active() && late_peak > 1e-3,
        "resonator behind biased outer VCA with sealed exciter must ring past 450 ms (active={}, late_peak={late_peak})",
        series_voice.is_active()
    );
    for _ in 0..(sr * 6.0) as usize {
        if !series_voice.is_active() {
            break;
        }
        let _ = series_voice.next_frame(of(&empty_bank));
    }
    assert!(
        !series_voice.is_active(),
        "resonator behind biased outer VCA must retire once quiet"
    );

    // 2. One-shot sampler -> Plate(1200ms) -> AmpVca(bias=0.25) -> Out: finite sample ends,
    //    then Plate rings out naturally through the biased VCA without 10 ms truncation.
    let short_hit = synthetic_sample(480, sr as u32, 440.0);
    let bank = SampleBank::from([(sample_key(1, 1, 1), short_hit)]);
    let smp_tail_zone = build_zone(
        vec![
            module(
                1,
                "Hit",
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
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 1_200.0,
                    brightness: 0.75,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(
                3,
                "AmpVca",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.25,
                }),
            ),
            module(4, "AmpEnv", ModuleKind::Env(amp_env)),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
            cable(3, 4, 3, InPort::Cv, 1.0),
            cable(4, 3, 5, InPort::In, 1.0),
        ],
    );
    let mut smp_voice = sounding(sr, &spec(&smp_tail_zone, 120.0), start(60, Some(1_440)));
    let mut smp_late_peak = 0.0_f32;
    for i in 0..(sr * 0.45) as usize {
        let f = smp_voice.next_frame(of(&bank));
        if i >= (sr * 0.25) as usize {
            smp_late_peak = smp_late_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        smp_voice.is_active() && smp_late_peak > 1e-3,
        "one-shot sample tail behind biased VCA must ring past 450 ms (active={}, peak={smp_late_peak})",
        smp_voice.is_active()
    );

    // 3. Key-held looping sampler -> Plate(1200ms) -> Out (no env): on note-off the sampler
    //    fades itself out over 10 ms and lets the downstream resonator ring out naturally.
    let loop_tone = synthetic_sample(4_800, sr as u32, 330.0);
    let loop_bank = SampleBank::from([(sample_key(1, 1, 1), loop_tone)]);
    let loop_tail_zone = build_zone(
        vec![
            module(
                1,
                "Loop",
                sampler(
                    None,
                    SamplerParams {
                        one_shot: false,
                        loop_mode: SampleLoopMode::Forward,
                        loop_start: 0,
                        loop_end: 4_800,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(
                2,
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 1_200.0,
                    brightness: 0.75,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(3, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
        ],
    );
    let mut loop_voice = sounding(sr, &spec(&loop_tail_zone, 120.0), start(60, Some(2_400)));
    let mut loop_late_peak = 0.0_f32;
    for i in 0..(sr * 0.45) as usize {
        let f = loop_voice.next_frame(of(&loop_bank));
        if i >= (sr * 0.25) as usize {
            loop_late_peak = loop_late_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        loop_voice.is_active() && loop_late_peak > 1e-3,
        "looping sampler feeding resonator must let resonator ring past 450 ms after note-off (active={}, peak={loop_late_peak})",
        loop_voice.is_active()
    );
}

#[test]
fn a_looping_sampler_behind_a_biased_vca_fades_out_smoothly_and_retires() {
    let sr = 48_000.0;
    let loop_tone = synthetic_sample(4_800, sr as u32, 220.0);
    let bank = SampleBank::from([(sample_key(1, 1, 1), loop_tone)]);
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.5,
        release_ms: 25.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };
    let zone = build_zone(
        vec![
            module(
                1,
                "Loop",
                sampler(
                    None,
                    SamplerParams {
                        one_shot: false,
                        loop_mode: SampleLoopMode::Forward,
                        loop_start: 0,
                        loop_end: 4_800,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(
                2,
                "VCA",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.5,
                }),
            ),
            module(3, "Env", ModuleKind::Env(gate_env)),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
        ],
    );
    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, Some(4_800)));
    let mut out = Vec::with_capacity(9_600);
    while voice.is_active() && out.len() < 9_600 {
        out.push(voice.next_frame(of(&bank))[0]);
    }
    assert!(!voice.is_active());
    assert!(
        out.len() > 6_900 && out.len() < 7_400,
        "looping sampler behind biased VCA must fade over ~23 ms past 125 ms env end, got {}",
        out.len()
    );
    let steady = max_step(&out[2_000..4_000]);
    assert!(
        max_step(&out[5_900..]) <= steady * 1.15,
        "looping sampler behind biased VCA fade must not click"
    );
}

#[test]
fn endless_voice_end_fades_and_live_bias_or_bypass_transitions_allocate_nothing() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.5,
        release_ms: 20.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };
    let biased = biased_vca_zone(0.5, gate_env);
    let parallel = parallel_ungated_vco_zone(gate_env);
    let zero_bias = biased_vca_zone(0.0, gate_env);
    let mut bypassed = zero_bias.clone();
    bypassed.graph_mut().set_bypass(m(2), true).unwrap();
    let pos_half = ModuleParam::VcaBias.spec().normalize(0.5);
    let pos_zero = ModuleParam::VcaBias.spec().normalize(0.0);

    let mut voice = ModularVoice::idle(sr);
    let mut blk = [[0.0_f32; 2]; 64];

    assert_no_heap_operations(|| {
        // Biased VCA fade-out.
        voice
            .stage(&spec(&biased, 120.0))
            .start(start(60, Some(960)));
        while voice.is_active() {
            voice.render_block(of(&bank), &mut blk);
        }

        // Parallel ungated VCO fade-out.
        voice
            .stage(&spec(&parallel, 120.0))
            .start(start(60, Some(960)));
        while voice.is_active() {
            voice.render_block(of(&bank), &mut blk);
        }

        // Live bias 0.0 -> 0.5 -> fade-out.
        voice
            .stage(&spec(&zero_bias, 120.0))
            .start(start(60, Some(960)));
        voice.render_block(of(&bank), &mut blk);
        voice.dial(m(2), ModuleParam::VcaBias, pos_half);
        while voice.is_active() {
            voice.render_block(of(&bank), &mut blk);
        }

        // Live bias 0.5 -> 0.0 -> clean seal.
        voice
            .stage(&spec(&biased, 120.0))
            .start(start(60, Some(2_400)));
        voice.render_block(of(&bank), &mut blk);
        voice.dial(m(2), ModuleParam::VcaBias, pos_zero);
        while voice.is_active() {
            voice.render_block(of(&bank), &mut blk);
        }

        // Live VCA bypass -> fade-out.
        voice
            .stage(&spec(&zero_bias, 120.0))
            .start(start(60, Some(960)));
        voice.render_block(of(&bank), &mut blk);
        voice.follow_zone(&bypassed, bypassed.playing(), Common::default());
        while voice.is_active() {
            voice.render_block(of(&bank), &mut blk);
        }
    });
}

#[test]
fn a_vca_or_bypassed_processor_feedback_loop_behind_a_sealed_gate_rings_out_without_cutting() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 1.0,
        release_ms: 25.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };

    // 1. VCO -> VCA1(Env, bias=0) -> VCA2(gain=0.995) -> Out with VCA2 -> VCA2.In (1.0).
    let vca_fb = build_zone(
        vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 120.0,
                    level: 0.25,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "GateVca",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(3, "Env", ModuleKind::Env(gate_env)),
            module(
                4,
                "LoopVca",
                ModuleKind::Vca(VcaModule {
                    gain: 0.995,
                    bias: 1.0,
                }),
            ),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
            cable(4, 4, 4, InPort::In, 1.0),
            cable(5, 4, 5, InPort::In, 1.0),
        ],
    );

    // 2. VCO -> VCA1(Env, bias=0) -> Filter(bypassed) -> Out with Filter -> Filter.In (0.995).
    let mut flt_byp = module(4, "Flt", ModuleKind::Filter(FilterModule::default()));
    flt_byp.bypassed = true;
    let bypassed_fb = build_zone(
        vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 120.0,
                    level: 0.25,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "GateVca",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(3, "Env", ModuleKind::Env(gate_env)),
            flt_byp,
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 4, InPort::In, 1.0),
            cable(4, 4, 4, InPort::In, 0.995),
            cable(5, 4, 5, InPort::In, 1.0),
        ],
    );

    for (label, zone) in [
        ("vca_feedback", vca_fb),
        ("bypassed_filter_feedback", bypassed_fb),
    ] {
        let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, Some(4_800)));
        let mut out = Vec::with_capacity(20_000);
        while voice.is_active() && out.len() < 20_000 {
            out.push(voice.next_frame(of(&bank))[0]);
        }
        assert!(
            !voice.is_active(),
            "{label}: decaying feedback loop must retire"
        );
        assert!(
            out.len() > 7_500,
            "{label}: feedback loop must ring past env end (~6000), got {} frames",
            out.len()
        );
        let last = out.last().copied().unwrap_or(1.0).abs();
        assert!(
            last < 1e-4,
            "{label}: feedback loop must ring down to silence rather than hard-cutting (last={last})"
        );
        let steady = max_step(&out[2_000..4_000]);
        let post_step = max_step(&out[5_900..]);
        assert!(
            post_step <= steady * 1.15,
            "{label}: feedback tail must not click at env end (post_step={post_step}, steady={steady})"
        );
    }
}

#[test]
fn choking_or_forcing_a_mid_glide_bias_or_bypass_fades_in_its_own_time() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.5,
        release_ms: 25.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };
    let half_bias = biased_vca_zone(0.5, gate_env);
    let pos_zero = ModuleParam::VcaBias.spec().normalize(0.0);

    // 1. VCA bias mid-glide (0.5 -> 0.0, 1 ms in): choke fades in 3.5 ms, force_release in 10 ms.
    for (label, end, max_frames, check_5ms_peak) in [
        (
            "bias_choke",
            ModularVoice::choke as fn(&mut ModularVoice),
            600usize,
            true,
        ),
        (
            "bias_force",
            ModularVoice::force_release as fn(&mut ModularVoice),
            1_600usize,
            false,
        ),
    ] {
        let mut voice = sounding(sr, &spec(&half_bias, 120.0), start(60, None));
        for _ in 0..1_200 {
            let _ = voice.next_frame(of(&bank));
        }
        voice.dial(m(2), ModuleParam::VcaBias, pos_zero);
        for _ in 0..48 {
            let _ = voice.next_frame(of(&bank));
        }
        end(&mut voice);
        let mut frames = 0usize;
        let mut peak_5_to_10ms = 0.0_f32;
        while voice.is_active() && frames < 4_800 {
            let f = voice.next_frame(of(&bank));
            if (240..480).contains(&frames) {
                peak_5_to_10ms = peak_5_to_10ms.max(f[0].abs());
            }
            frames += 1;
        }
        assert!(!voice.is_active(), "{label}: must retire");
        assert!(
            frames < max_frames,
            "{label}: expected retirement under {max_frames} frames, got {frames}"
        );
        if check_5ms_peak {
            assert!(
                peak_5_to_10ms < 0.01,
                "{label}: 5..10 ms peak must already be near silent, got {peak_5_to_10ms}"
            );
        }
    }

    // 2. VCO -> Out mid-bypass-glide (0.0 -> 1.0, 1 ms in): choke in 3.5 ms, force_release in 10 ms.
    let vco_zone = build_zone(
        vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let mut vco_byp = vco_zone.clone();
    vco_byp.graph_mut().set_bypass(m(1), true).unwrap();
    for (label, end, max_frames, check_5ms_peak) in [
        (
            "vco_choke",
            ModularVoice::choke as fn(&mut ModularVoice),
            600usize,
            true,
        ),
        (
            "vco_force",
            ModularVoice::force_release as fn(&mut ModularVoice),
            1_600usize,
            false,
        ),
    ] {
        let mut voice = sounding(sr, &spec(&vco_zone, 120.0), start(60, None));
        for _ in 0..1_200 {
            let _ = voice.next_frame(of(&bank));
        }
        voice.follow_zone(&vco_byp, vco_byp.playing(), Common::default());
        for _ in 0..48 {
            let _ = voice.next_frame(of(&bank));
        }
        end(&mut voice);
        let mut frames = 0usize;
        let mut peak_5_to_10ms = 0.0_f32;
        while voice.is_active() && frames < 4_800 {
            let f = voice.next_frame(of(&bank));
            if (240..480).contains(&frames) {
                peak_5_to_10ms = peak_5_to_10ms.max(f[0].abs());
            }
            frames += 1;
        }
        assert!(!voice.is_active(), "{label}: must retire");
        assert!(
            frames < max_frames,
            "{label}: expected retirement under {max_frames} frames, got {frames}"
        );
        if check_5ms_peak {
            assert!(
                peak_5_to_10ms < 0.01,
                "{label}: 5..10 ms peak must already be near silent, got {peak_5_to_10ms}"
            );
        }
    }
}

#[test]
fn choking_or_forcing_a_post_gate_feedback_loop_fades_it_out_and_retires() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let zone = build_zone(
        vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    decay_ms: 15.0,
                    sustain: 0.0,
                    release_ms: 20.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(
                3,
                "VCA",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(
                4,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::BandPass,
                    cutoff_hz: 440.0,
                    resonance: 0.85,
                    ..FilterModule::default()
                }),
            ),
            module(
                5,
                "Drive",
                ModuleKind::Drive(DriveModule {
                    drive: 0.5,
                    mix: 1.0,
                    ..DriveModule::default()
                }),
            ),
            module(6, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 3, InPort::In, 1.0),
            cable(2, 2, 3, InPort::Cv, 1.0),
            cable(3, 3, 4, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
            cable(5, 5, 4, InPort::In, 1.5),
            cable(6, 5, 6, InPort::In, 1.0),
        ],
    );

    // On plain note_off, the post-gate feedback loop rings on past 500 ms.
    let mut ring = sounding(sr, &spec(&zone, 120.0), start(60, Some(1_200)));
    let mut ring_late_peak = 0.0_f32;
    for i in 0..24_000 {
        let f = ring.next_frame(of(&bank));
        if i >= 20_000 {
            ring_late_peak = ring_late_peak.max(f[0].abs());
        }
    }
    assert!(
        ring.is_active() && ring_late_peak > 0.05,
        "self-sustaining post-gate feedback loop must ring on after note_off (active={}, peak={ring_late_peak})",
        ring.is_active()
    );

    // On choke or force_release, the output gate fades it out and retires it cleanly.
    for (label, end, max_frames) in [
        (
            "choke",
            ModularVoice::choke as fn(&mut ModularVoice),
            600usize,
        ),
        (
            "force_release",
            ModularVoice::force_release as fn(&mut ModularVoice),
            1_600usize,
        ),
    ] {
        let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
        for _ in 0..4_800 {
            let _ = voice.next_frame(of(&bank));
        }
        end(&mut voice);
        let mut frames = 0usize;
        while voice.is_active() && frames < 4_800 {
            let _ = voice.next_frame(of(&bank));
            frames += 1;
        }
        assert!(
            !voice.is_active() && frames < max_frames,
            "{label}: feedback loop must retire under {max_frames} frames (active={}, frames={frames})",
            voice.is_active()
        );
    }
}

#[test]
fn a_key_held_sampler_beside_an_enveloped_layer_closes_itself_and_lets_its_tail_ring() {
    let sr = 48_000.0;
    let loop_tone = synthetic_sample(4_800, sr as u32, 330.0);
    let bank = SampleBank::from([(sample_key(1, 1, 4), loop_tone)]);
    let zone = build_zone(
        vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 0.5,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "VCA",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(
                3,
                "Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    decay_ms: 10.0,
                    sustain: 0.8,
                    release_ms: 25.0,
                    trigger_mode: TriggerMode::Gate,
                    ..EnvModule::default()
                }),
            ),
            module(
                4,
                "Loop",
                sampler(
                    None,
                    SamplerParams {
                        one_shot: false,
                        loop_mode: SampleLoopMode::Forward,
                        loop_start: 0,
                        loop_end: 4_800,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(
                5,
                "Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    decay_ms: 1_200.0,
                    brightness: 0.75,
                    mix: 1.0,
                    ..ResonatorModule::default()
                }),
            ),
            module(6, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 2, 6, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
            cable(5, 5, 6, InPort::In, 1.0),
        ],
    );

    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, Some(2_400)));
    let mut late_peak = 0.0_f32;
    for i in 0..(sr * 0.45) as usize {
        let f = voice.next_frame(of(&bank));
        if i >= (sr * 0.25) as usize {
            late_peak = late_peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    assert!(
        voice.is_active() && late_peak > 1e-3,
        "key-held sampler beside an enveloped layer must close itself and let Plate ring past 450 ms (active={}, peak={late_peak})",
        voice.is_active()
    );
    let mut drain = 0usize;
    while voice.is_active() && drain < (sr * 6.0) as usize {
        let _ = voice.next_frame(of(&bank));
        drain += 1;
    }
    assert!(
        !voice.is_active(),
        "Plate tail must eventually retire cleanly"
    );
}

#[test]
fn releasing_state_and_level_follow_held_endless_paths_and_closing_gate() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let short_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 15.0,
        sustain: 0.0,
        release_ms: 10.0,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    };
    let zone = biased_vca_zone(0.5, short_env);
    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));

    // Advance past the 16 ms OneShot envelope while the key is still held.
    for _ in 0..2_400 {
        let _ = voice.next_frame(of(&bank));
    }
    assert!(voice.is_active());
    assert!(
        !voice.is_releasing(),
        "biased VCA with key still held must not report releasing after envelope ends"
    );
    assert!(
        voice.current_level() > 0.5,
        "biased VCA still sounding after envelope ends must report its gate level, got {}",
        voice.current_level()
    );

    // Letting the key go starts the 10 ms output gate fade.
    voice.note_off();
    assert!(
        voice.is_releasing(),
        "closing output gate must report releasing"
    );
    for _ in 0..480 {
        let _ = voice.next_frame(of(&bank));
    }
    let level_at_10ms = voice.current_level();
    assert!(
        level_at_10ms > 1e-4 && level_at_10ms < 1e-2,
        "current_level must track closing output gate (~1e-3 at 10 ms), got {level_at_10ms}"
    );
}

#[test]
fn a_looping_sampler_with_a_parallel_oscillator_fades_once_on_note_off() {
    let sr = 48_000.0;
    let dc = crate::modular_voice::fixture::sample(sr as u32, vec![1.0_f32; 4_800].into(), None);
    let bank = SampleBank::from([(sample_key(1, 1, 1), dc)]);
    let zone = build_zone(
        vec![
            module(
                1,
                "Loop",
                sampler(
                    None,
                    SamplerParams {
                        one_shot: false,
                        loop_mode: SampleLoopMode::Forward,
                        loop_start: 0,
                        loop_end: 4_800,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(
                2,
                "SilentVco",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 0.0,
                    ..VcoModule::default()
                }),
            ),
            module(3, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 3, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
        ],
    );

    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
    let mut steady = 0.0_f64;
    for _ in 0..64 {
        steady = f64::from(voice.next_frame(of(&bank))[0]);
    }
    assert!(steady > 0.5);
    voice.note_off();
    let mut at_10ms = 0.0_f64;
    for _ in 0..480 {
        at_10ms = f64::from(voice.next_frame(of(&bank))[0]) / steady;
    }
    // Single 10 ms fade reaches ~1e-3 (60 dB down); double fade would be ~1e-6 (120 dB down).
    assert!(
        (at_10ms / 1e-3 - 1.0).abs() < 0.05,
        "sampler beside another endless source must fade once via output gate (~1e-3), got {at_10ms}"
    );
}

#[test]
fn unbypassing_a_gating_vca_after_its_envelope_ended_crossfades_cleanly_to_silence() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let short_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 15.0,
        sustain: 0.0,
        release_ms: 10.0,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    };
    let active_zone = biased_vca_zone(0.0, short_env);
    let mut byp_zone = active_zone.clone();
    byp_zone.graph_mut().set_bypass(m(2), true).unwrap();

    let mut voice = sounding(sr, &spec(&active_zone, 120.0), start(60, None));
    for _ in 0..48 {
        let _ = voice.next_frame(of(&bank));
    }
    // Bypass VCA so bypass settles to 1.0 while the OneShot env finishes.
    voice.follow_zone(&byp_zone, byp_zone.playing(), Common::default());
    let mut steady_buf = Vec::with_capacity(3_840);
    for _ in 0..3_840 {
        steady_buf.push(voice.next_frame(of(&bank))[0]);
    }
    assert!(voice.is_active());
    let steady = max_step(&steady_buf[2_000..3_800]);

    // Unbypass VCA and release key: VCA must stay unsealed until its bypass crossfade reaches 0.0.
    voice.follow_zone(&active_zone, active_zone.playing(), Common::default());
    voice.note_off();
    let mut tail = Vec::with_capacity(6_000);
    while voice.is_active() && tail.len() < 6_000 {
        tail.push(voice.next_frame(of(&bank))[0]);
    }
    assert!(!voice.is_active());
    assert!(
        tail.len() > 500,
        "unbypassing gating VCA must crossfade to silence instead of cutting immediately, got {} frames",
        tail.len()
    );
    assert!(
        max_step(&tail) <= steady * 1.15,
        "unbypass crossfade must not click (step={}, steady={steady})",
        max_step(&tail)
    );
}

#[test]
fn bypassing_a_parallel_cv_modulator_or_source_updates_voice_lifetime_live() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let gate_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.8,
        release_ms: 25.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };

    // 1. Bypassing an LFO that shares VCA.Cv with Env lets VCA seal when Env finishes.
    let mixed = build_zone(
        vec![
            module(
                1,
                "VCO",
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
                "VCA",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(3, "Env", ModuleKind::Env(gate_env)),
            module(
                4,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Square,
                    rate_hz: 2.0,
                    bipolar: false,
                    ..LfoModule::default()
                }),
            ),
            module(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.0),
            cable(3, 4, 2, InPort::Cv, 0.5),
            cable(4, 2, 5, InPort::In, 1.0),
        ],
    );
    let mut lfo_byp = mixed.clone();
    lfo_byp.graph_mut().set_bypass(m(4), true).unwrap();

    let mut active_lfo = sounding(sr, &spec(&mixed, 120.0), start(60, Some(4_800)));
    let mut active_len = 0usize;
    while active_lfo.is_active() && active_len < 12_000 {
        let _ = active_lfo.next_frame(of(&bank));
        active_len += 1;
    }

    let mut muted_lfo = sounding(sr, &spec(&mixed, 120.0), start(60, Some(4_800)));
    let mut muted_len = 0usize;
    while muted_lfo.is_active() && muted_len < 12_000 {
        if muted_len == 480 {
            muted_lfo.follow_zone(&lfo_byp, lfo_byp.playing(), Common::default());
        }
        let _ = muted_lfo.next_frame(of(&bank));
        muted_len += 1;
    }
    assert!(!active_lfo.is_active() && !muted_lfo.is_active());
    assert!(
        active_len >= muted_len + 900,
        "bypassed LFO on VCA.Cv must let voice retire at env end without 10 ms gate tail (active={active_len}, muted={muted_len})"
    );

    // 2. Live-bypassing VCO -> Out keeps the voice alive while held, and retires immediately on note_off once settled.
    let vco_only = build_zone(
        vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let mut vco_byp = vco_only.clone();
    vco_byp.graph_mut().set_bypass(m(1), true).unwrap();
    let mut vco_voice = sounding(sr, &spec(&vco_only, 120.0), start(60, None));
    vco_voice.follow_zone(&vco_byp, vco_byp.playing(), Common::default());
    for _ in 0..4_800 {
        let _ = vco_voice.next_frame(of(&bank));
    }
    assert!(
        vco_voice.is_active(),
        "bypassed VCO must stay alive while key is held"
    );
    vco_voice.note_off();
    let mut after_off = 0usize;
    while vco_voice.is_active() && after_off < 4_800 {
        let _ = vco_voice.next_frame(of(&bank));
        after_off += 1;
    }
    assert!(
        !vco_voice.is_active() && after_off <= 2,
        "settled bypassed VCO must retire immediately on note_off without 10 ms tail (after_off={after_off})"
    );

    // 3. Live-bypassing Env while key is held stays alive symmetrically so unbypassing restores sound.
    let env_zone = biased_vca_zone(0.0, gate_env);
    let mut env_byp = env_zone.clone();
    env_byp.graph_mut().set_bypass(m(3), true).unwrap();
    let mut env_voice = sounding(sr, &spec(&env_zone, 120.0), start(60, None));
    for _ in 0..480 {
        let _ = env_voice.next_frame(of(&bank));
    }
    env_voice.follow_zone(&env_byp, env_byp.playing(), Common::default());
    for _ in 0..4_800 {
        let _ = env_voice.next_frame(of(&bank));
    }
    assert!(
        env_voice.is_active(),
        "bypassed Env must stay alive while key is held"
    );
    env_voice.follow_zone(&env_zone, env_zone.playing(), Common::default());
    let mut restored_peak = 0.0_f32;
    for _ in 0..1_200 {
        restored_peak = restored_peak.max(env_voice.next_frame(of(&bank))[0].abs());
    }
    assert!(
        restored_peak > 0.1,
        "unbypassing Env while key is held must restore sound (peak={restored_peak})"
    );
    env_voice.follow_zone(&env_byp, env_byp.playing(), Common::default());
    env_voice.note_off();
    let mut drain = 0usize;
    while env_voice.is_active() && drain < 4_800 {
        let _ = env_voice.next_frame(of(&bank));
        drain += 1;
    }
    assert!(
        !env_voice.is_active(),
        "bypassed Env must retire cleanly once key is released"
    );
}

#[test]
fn opening_bias_during_forced_release_or_choke_closes_in_the_forced_time() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let long_env = EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 1.0,
        release_ms: 300.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };
    let zone = biased_vca_zone(0.0, long_env);
    let pos_half = ModuleParam::VcaBias.spec().normalize(0.5);

    // 1. force_release -> bias opened 20 frames later -> closes over FAST_RELEASE_MS (10 ms), not 300 ms.
    let mut forced = sounding(sr, &spec(&zone, 120.0), start(60, None));
    for _ in 0..480 {
        let _ = forced.next_frame(of(&bank));
    }
    forced.force_release();
    let mut forced_frames = 0usize;
    while forced.is_active() && forced_frames < 10_000 {
        if forced_frames == 20 {
            forced.dial(m(2), ModuleParam::VcaBias, pos_half);
        }
        let _ = forced.next_frame(of(&bank));
        forced_frames += 1;
    }
    assert!(
        !forced.is_active() && (900..1_600).contains(&forced_frames),
        "bias opened during force_release must close over FAST_RELEASE_MS (~1140 frames), got {forced_frames}"
    );

    // 2. choke -> bias opened 10 frames later -> closes over CHOKE_MS (3.5 ms), strictly faster than 10 ms.
    let mut choked = sounding(sr, &spec(&zone, 120.0), start(60, None));
    for _ in 0..480 {
        let _ = choked.next_frame(of(&bank));
    }
    choked.choke();
    let mut choked_frames = 0usize;
    while choked.is_active() && choked_frames < 4_800 {
        if choked_frames == 10 {
            choked.dial(m(2), ModuleParam::VcaBias, pos_half);
        }
        let _ = choked.next_frame(of(&bank));
        choked_frames += 1;
    }
    assert!(
        !choked.is_active() && (300..550).contains(&choked_frames),
        "bias opened during choke must close over CHOKE_MS (~402 frames), got {choked_frames}"
    );
}

#[test]
fn switching_a_playing_one_shot_sampler_to_loop_keeps_the_current_note_one_shot() {
    let sr = 48_000.0;
    let tone = synthetic_sample(48_000, sr as u32, 220.0);
    let bank = SampleBank::from([(sample_key(1, 1, 1), tone)]);
    let one_shot = build_zone(
        vec![
            module(
                1,
                "Sampler",
                sampler(
                    None,
                    SamplerParams {
                        one_shot: true,
                        loop_mode: SampleLoopMode::Off,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let looping = build_zone(
        vec![
            module(
                1,
                "Sampler",
                sampler(
                    None,
                    SamplerParams {
                        one_shot: false,
                        loop_mode: SampleLoopMode::Forward,
                        loop_start: 0,
                        loop_end: 48_000,
                        ..SamplerParams::default()
                    },
                ),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );

    let mut voice = sounding(sr, &spec(&one_shot, 120.0), start(60, None));
    for _ in 0..480 {
        let _ = voice.next_frame(of(&bank));
    }
    // Switching the zone to looping affects the next note, not this one-shot note.
    voice.follow_zone(&looping, looping.playing(), Common::default());
    voice.note_off();
    let mut peak_at_50ms = 0.0_f32;
    for i in 0..3_000 {
        let f = voice.next_frame(of(&bank));
        if i >= 2_400 {
            peak_at_50ms = peak_at_50ms.max(f[0].abs());
        }
    }
    assert!(
        voice.is_active() && peak_at_50ms > 0.1,
        "playing one-shot sampler must keep playing after note_off even if target changed to loop (active={}, peak={peak_at_50ms})",
        voice.is_active()
    );
}

#[test]
fn note_off_leaves_an_externally_triggered_envelope_running() {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let zone = build_zone(
        vec![
            module(
                1,
                "VCO",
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
                "VcaLife",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(
                3,
                "EnvLife",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    decay_ms: 10.0,
                    sustain: 1.0,
                    release_ms: 500.0,
                    trigger_mode: TriggerMode::Gate,
                    ..EnvModule::default()
                }),
            ),
            module(
                4,
                "VcaTrig",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            module(
                5,
                "EnvTrig",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    decay_ms: 10.0,
                    sustain: 1.0,
                    release_ms: 2.0,
                    trigger_mode: TriggerMode::Gate,
                    ..EnvModule::default()
                }),
            ),
            module(
                6,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Square,
                    rate_hz: 5.0,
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
            cable(4, 5, 4, InPort::Cv, 1.0),
            cable(5, 6, 5, InPort::TrigIn, 1.0),
            cable(6, 4, 7, InPort::In, 1.0),
        ],
    );

    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
    // LFO (5 Hz Square) stays high for 100 ms; release the key at 15 ms.
    for _ in 0..720 {
        let _ = voice.next_frame(of(&bank));
    }
    voice.note_off();
    let mut peak_30_to_50ms = 0.0_f32;
    for i in 0..2_400 {
        let f = voice.next_frame(of(&bank));
        if i >= 1_440 {
            peak_30_to_50ms = peak_30_to_50ms.max(f[0].abs());
        }
    }
    assert!(
        peak_30_to_50ms > 0.1,
        "note_off must not release a TrigIn-driven envelope while its trigger is still high (peak={peak_30_to_50ms})"
    );
}

#[test]
fn dialing_a_sibling_parameter_with_glide_preserves_an_active_ramp_on_the_same_module() {
    use cadence_dsp::smooth::Pace;
    use cadence_id::id;
    use cadence_sound::instrument::{LfoModule, LfoShape};
    use std::num::NonZeroUsize;

    let sr = 48_000.0_f64;
    let bank = SampleBank::default();
    let vca_id = id!(ModuleId(2));
    let drv_id = id!(ModuleId(3));
    let zone = build_zone(
        vec![
            module(
                1,
                "DC",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Square,
                    rate_hz: 0.05,
                    sync: false,
                    division_steps: 1.0,
                    retrigger: true,
                    bipolar: false,
                }),
            ),
            module(
                2,
                "VCA",
                ModuleKind::Vca(VcaModule {
                    gain: 0.2,
                    bias: 0.0,
                }),
            ),
            module(
                3,
                "Drive",
                ModuleKind::Drive(DriveModule {
                    drive: 0.0,
                    tone_hz: 18_000.0,
                    mix: 1.0,
                    block_dc: false,
                    ..DriveModule::default()
                }),
            ),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
            cable(3, 3, 4, InPort::In, 1.0),
        ],
    );

    let span = NonZeroUsize::new(64).unwrap();
    let gain_spec = ModuleKindTag::Vca.spec(ModuleParam::VcaGain).unwrap();
    let bias_spec = ModuleKindTag::Vca.spec(ModuleParam::VcaBias).unwrap();
    let tone_spec = ModuleKindTag::Drive.spec(ModuleParam::ToneHz).unwrap();
    let dc_spec = ModuleKindTag::Drive.spec(ModuleParam::BlockDc).unwrap();

    // 1. Direct ModularVoice::dial(Pace::Glide) on VcaBias must not cancel VcaGain's Pace::Ramp(64).
    let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
    let mut ref_voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
    voice.dial_paced(
        vca_id,
        ModuleParam::VcaGain,
        gain_spec.normalize(1.0),
        Pace::Ramp(span),
    );
    ref_voice.dial_paced(
        vca_id,
        ModuleParam::VcaGain,
        gain_spec.normalize(1.0),
        Pace::Ramp(span),
    );
    for _ in 0..10 {
        voice.next_frame(of(&bank));
        ref_voice.next_frame(of(&bank));
    }
    // Dial VcaBias (un-modulated VCA CV is 0, so bias only adds when CV cable exists)
    // and dial Drive::BlockDc (unchanged false) while ramping Drive::ToneHz identically on both.
    voice.dial(vca_id, ModuleParam::VcaBias, bias_spec.normalize(0.8));
    voice.dial_paced(
        drv_id,
        ModuleParam::ToneHz,
        tone_spec.normalize(2_000.0),
        Pace::Ramp(span),
    );
    ref_voice.dial_paced(
        drv_id,
        ModuleParam::ToneHz,
        tone_spec.normalize(2_000.0),
        Pace::Ramp(span),
    );
    voice.dial(drv_id, ModuleParam::BlockDc, dc_spec.normalize(0.0));

    let mut out = [0.0_f32; 2];
    let mut expected = [0.0_f32; 2];
    for _ in 0..54 {
        out = voice.next_frame(of(&bank));
        expected = ref_voice.next_frame(of(&bank));
    }
    assert!(
        (out[0] - expected[0]).abs() < 1e-5,
        "VcaGain ramp was cancelled by sibling VcaBias glide: got {}, expected {}",
        out[0],
        expected[0]
    );

    // 2. follow_zone_except skipping VcaGain while editing VcaBias must also preserve VcaGain's ramp.
    let mut voice2 = sounding(sr, &spec(&zone, 120.0), start(60, None));
    let mut ref_voice2 = sounding(sr, &spec(&zone, 120.0), start(60, None));
    voice2.dial_paced(
        vca_id,
        ModuleParam::VcaGain,
        gain_spec.normalize(1.0),
        Pace::Ramp(span),
    );
    ref_voice2.dial_paced(
        vca_id,
        ModuleParam::VcaGain,
        gain_spec.normalize(1.0),
        Pace::Ramp(span),
    );
    for _ in 0..10 {
        voice2.next_frame(of(&bank));
        ref_voice2.next_frame(of(&bank));
    }
    let mut edited = zone.clone();
    adjust(&mut edited, 2, |kind| {
        if let ModuleKind::Vca(v) = kind {
            v.bias = 0.8;
        }
    });
    voice2.follow_zone_except(
        &edited,
        edited.playing(),
        Common::default(),
        Pace::Glide,
        Pace::Glide,
        |m, p| m == vca_id && p == ModuleParam::VcaGain,
        |_| false,
    );
    let mut out2 = [0.0_f32; 2];
    let mut expected2 = [0.0_f32; 2];
    for _ in 0..54 {
        out2 = voice2.next_frame(of(&bank));
        expected2 = ref_voice2.next_frame(of(&bank));
    }
    assert!(
        (out2[0] - expected2[0]).abs() < 1e-5,
        "VcaGain ramp was cancelled by follow_zone_except on sibling VcaBias: got {}, expected {}",
        out2[0],
        expected2[0]
    );
}
