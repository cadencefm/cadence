//! Synthesized fallback TR-808 & TR-909 drum pad builders (`NodeBody::Split` pad chains).

use super::zone_ops::DrumZoneHandles;
use anyhow::Result;
use cadence_core::dsp::env::EnvMode;
use cadence_core::graph::{
    CombineMode, EventRoute, InPort, NodeBody, NodeId, OutPort, ProjectGraph, WireCurve,
    WirePayload,
};
use cadence_core::rack::{
    drum_midi, EnvModule, FilterMode, FilterModule, NoiseColor, NoiseModule, PitchTracking,
    TriggerMode, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum SynthDrumRecipe {
    Kick {
        hz: f32,
        decay_ms: f32,
        click_noise: Option<f32>,
    },
    Snare {
        hz1: f32,
        hz2: f32,
        decay_ms: f32,
        cutoff_hz: f32,
        noise_lvl: f32,
    },
    TomOrConga {
        hz: f32,
        decay_ms: f32,
        pitch_amt: f32,
    },
    RimOrClaves {
        hz: f32,
        wf: Waveform,
        decay_ms: f32,
    },
    ClapOrMaracas {
        hp_hz: f32,
        bp_hz: f32,
        decay_ms: f32,
        bursts: u8,
    },
    Cowbell {
        hz1: f32,
        hz2: f32,
        decay_ms: f32,
    },
    Metallic {
        hz1: f32,
        hz2: f32,
        cutoff_hz: f32,
        decay_ms: f32,
    },
}

fn drum_recipe(is_909: bool, midi: u8) -> SynthDrumRecipe {
    match (is_909, midi) {
        (false, drum_midi::BD) => SynthDrumRecipe::Kick {
            hz: 49.65,
            decay_ms: 360.0,
            click_noise: None,
        },
        (true, drum_midi::BD) => SynthDrumRecipe::Kick {
            hz: 55.0,
            decay_ms: 240.0,
            click_noise: Some(0.18),
        },
        (false, drum_midi::SD) => SynthDrumRecipe::Snare {
            hz1: 180.0,
            hz2: 330.0,
            decay_ms: 165.0,
            cutoff_hz: 6800.0,
            noise_lvl: 0.55,
        },
        (true, drum_midi::SD) => SynthDrumRecipe::Snare {
            hz1: 195.0,
            hz2: 348.0,
            decay_ms: 190.0,
            cutoff_hz: 8200.0,
            noise_lvl: 0.62,
        },
        (_, drum_midi::LT) => SynthDrumRecipe::TomOrConga {
            hz: 96.0,
            decay_ms: 210.0,
            pitch_amt: 0.45,
        },
        (_, drum_midi::MT) => SynthDrumRecipe::TomOrConga {
            hz: 138.0,
            decay_ms: 185.0,
            pitch_amt: 0.45,
        },
        (_, drum_midi::HT) => SynthDrumRecipe::TomOrConga {
            hz: 188.0,
            decay_ms: 160.0,
            pitch_amt: 0.45,
        },
        (_, drum_midi::LC) => SynthDrumRecipe::TomOrConga {
            hz: 168.0,
            decay_ms: 155.0,
            pitch_amt: 0.22,
        },
        (_, drum_midi::MC) => SynthDrumRecipe::TomOrConga {
            hz: 232.0,
            decay_ms: 135.0,
            pitch_amt: 0.22,
        },
        (_, drum_midi::HC) => SynthDrumRecipe::TomOrConga {
            hz: 312.0,
            decay_ms: 115.0,
            pitch_amt: 0.22,
        },
        (_, drum_midi::RS) => SynthDrumRecipe::RimOrClaves {
            hz: 495.0,
            wf: Waveform::Triangle,
            decay_ms: 42.0,
        },
        (_, drum_midi::CL) => SynthDrumRecipe::RimOrClaves {
            hz: 2480.0,
            wf: Waveform::Sine,
            decay_ms: 36.0,
        },
        (_, drum_midi::CP) => SynthDrumRecipe::ClapOrMaracas {
            hp_hz: 950.0,
            bp_hz: 1350.0,
            decay_ms: 160.0,
            bursts: 4,
        },
        (_, drum_midi::MA) => SynthDrumRecipe::ClapOrMaracas {
            hp_hz: 4800.0,
            bp_hz: 6800.0,
            decay_ms: 45.0,
            bursts: 1,
        },
        (false, drum_midi::CB_OR_CR) => SynthDrumRecipe::Cowbell {
            hz1: 540.0,
            hz2: 800.0,
            decay_ms: 150.0,
        },
        (true, drum_midi::CB_OR_CR) => SynthDrumRecipe::Metallic {
            hz1: 420.0,
            hz2: 675.0,
            cutoff_hz: 9500.0,
            decay_ms: 680.0,
        },
        (false, drum_midi::CY_OR_RD) => SynthDrumRecipe::Metallic {
            hz1: 486.2,
            hz2: 630.6,
            cutoff_hz: 6800.0,
            decay_ms: 620.0,
        },
        (true, drum_midi::CY_OR_RD) => SynthDrumRecipe::Metallic {
            hz1: 512.0,
            hz2: 785.0,
            cutoff_hz: 8400.0,
            decay_ms: 740.0,
        },
        (_, drum_midi::OH) => SynthDrumRecipe::Metallic {
            hz1: 540.0,
            hz2: 800.0,
            cutoff_hz: 11_000.0,
            decay_ms: 260.0,
        },
        _ => SynthDrumRecipe::Metallic {
            hz1: 540.0,
            hz2: 800.0,
            cutoff_hz: 11_500.0,
            decay_ms: 52.0,
        },
    }
}

fn fixed_vco(wf: Waveform, hz: f32, level: f32) -> NodeBody {
    NodeBody::Vco(VcoModule {
        waveform: wf,
        tune_semitones: 0.0,
        fine_cents: 0.0,
        pulse_width: 0.48,
        phase_deg: 0.0,
        level,
        pitch_tracking: PitchTracking::Fixed,
        fixed_hz: hz,
        unison_voices: 1,
        unison_detune_cents: 0.0,
        unison_width: 0.0,
    })
}

pub(super) fn oneshot_env(decay_ms: f32, bursts: u8) -> NodeBody {
    NodeBody::Env(EnvModule {
        mode: EnvMode::Adsr,
        attack_ms: 0.15,
        hold_ms: 0.0,
        decay_ms,
        sustain: 0.0,
        release_ms: 18.0,
        trigger_mode: TriggerMode::OneShot,
        delay_ms: 0.0,
        bursts,
        burst_spacing_ms: 11.0,
    })
}

pub(super) fn build_synth_drum_pad(
    graph: &mut ProjectGraph,
    kit_prefix: &str,
    label: &str,
    midi: u8,
    is_909: bool,
    split_id: NodeId,
    bus_id: NodeId,
) -> Result<DrumZoneHandles> {
    let recipe = drum_recipe(is_909, midi);
    let mut nodes = BTreeSet::new();
    let mut vco_ids = Vec::new();
    let mut noise_id = None;
    let mut filter_id = None;

    let out_vca_id = graph.insert_node(
        format!("{kit_prefix} {label} VCA"),
        NodeBody::Vca(VcaModule {
            gain: 0.65,
            bias: 0.0,
        }),
    )?;
    nodes.insert(out_vca_id);

    let primary_env_id = match recipe {
        SynthDrumRecipe::Kick {
            hz,
            decay_ms,
            click_noise,
        } => {
            let vco = graph.insert_node(
                format!("{kit_prefix} {label} Osc"),
                fixed_vco(Waveform::Sine, hz, 1.0),
            )?;
            let p_env =
                graph.insert_node(format!("{kit_prefix} {label} Punch"), oneshot_env(28.0, 1))?;
            let a_env = graph.insert_node(
                format!("{kit_prefix} {label} Env"),
                oneshot_env(decay_ms, 1),
            )?;
            let flt = graph.insert_node(
                format!("{kit_prefix} {label} Filter"),
                NodeBody::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 3800.0,
                    resonance: 0.08,
                    drive: 0.18,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                    ..FilterModule::default()
                }),
            )?;
            nodes.extend([vco, p_env, a_env, flt]);
            vco_ids.push(vco);
            filter_id = Some(flt);
            graph.connect_wire(
                (p_env, OutPort::Out),
                (vco, InPort::PitchCv),
                WirePayload::Signal {
                    mode: CombineMode::Add,
                    amount: 0.85,
                    range: None,
                    curve: WireCurve::Exp,
                },
            )?;
            graph.connect_wire(
                (vco, OutPort::Out),
                (flt, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            if let Some(nlvl) = click_noise {
                let ns = graph.insert_node(
                    format!("{kit_prefix} {label} Click"),
                    NodeBody::Noise(NoiseModule {
                        color: NoiseColor::White,
                        highpass_hz: 800.0,
                        lowpass_hz: 9000.0,
                        level: nlvl,
                    }),
                )?;
                nodes.insert(ns);
                noise_id = Some(ns);
                graph.connect_wire(
                    (ns, OutPort::Out),
                    (flt, InPort::AudioIn),
                    WirePayload::Signal {
                        mode: CombineMode::Add,
                        amount: 0.35,
                        range: None,
                        curve: WireCurve::Linear,
                    },
                )?;
            }
            graph.connect_wire(
                (flt, OutPort::Out),
                (out_vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (a_env, OutPort::Out),
                (out_vca_id, InPort::Cv),
                WirePayload::signal_default(),
            )?;
            a_env
        }
        SynthDrumRecipe::Snare {
            hz1,
            hz2,
            decay_ms,
            cutoff_hz,
            noise_lvl,
        } => {
            let vco1 = graph.insert_node(
                format!("{kit_prefix} {label} Body 1"),
                fixed_vco(Waveform::Sine, hz1, 0.72),
            )?;
            let vco2 = graph.insert_node(
                format!("{kit_prefix} {label} Body 2"),
                fixed_vco(Waveform::Triangle, hz2, 0.48),
            )?;
            let ns = graph.insert_node(
                format!("{kit_prefix} {label} Snappy"),
                NodeBody::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 1200.0,
                    lowpass_hz: 18_000.0,
                    level: noise_lvl,
                }),
            )?;
            let flt = graph.insert_node(
                format!("{kit_prefix} {label} Tone"),
                NodeBody::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz,
                    resonance: 0.12,
                    drive: 0.12,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                    ..FilterModule::default()
                }),
            )?;
            let env = graph.insert_node(
                format!("{kit_prefix} {label} Env"),
                oneshot_env(decay_ms, 1),
            )?;
            nodes.extend([vco1, vco2, ns, flt, env]);
            vco_ids.extend([vco1, vco2]);
            noise_id = Some(ns);
            filter_id = Some(flt);
            for src in [vco1, vco2, ns] {
                graph.connect_wire(
                    (src, OutPort::Out),
                    (flt, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
            }
            graph.connect_wire(
                (flt, OutPort::Out),
                (out_vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (env, OutPort::Out),
                (out_vca_id, InPort::Cv),
                WirePayload::signal_default(),
            )?;
            env
        }
        SynthDrumRecipe::TomOrConga {
            hz,
            decay_ms,
            pitch_amt,
        } => {
            let vco = graph.insert_node(
                format!("{kit_prefix} {label} Osc"),
                fixed_vco(Waveform::Sine, hz, 0.95),
            )?;
            let p_env =
                graph.insert_node(format!("{kit_prefix} {label} Pitch"), oneshot_env(42.0, 1))?;
            let a_env = graph.insert_node(
                format!("{kit_prefix} {label} Env"),
                oneshot_env(decay_ms, 1),
            )?;
            nodes.extend([vco, p_env, a_env]);
            vco_ids.push(vco);
            graph.connect_wire(
                (p_env, OutPort::Out),
                (vco, InPort::PitchCv),
                WirePayload::Signal {
                    mode: CombineMode::Add,
                    amount: pitch_amt,
                    range: None,
                    curve: WireCurve::Linear,
                },
            )?;
            graph.connect_wire(
                (vco, OutPort::Out),
                (out_vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (a_env, OutPort::Out),
                (out_vca_id, InPort::Cv),
                WirePayload::signal_default(),
            )?;
            a_env
        }
        SynthDrumRecipe::RimOrClaves { hz, wf, decay_ms } => {
            let vco =
                graph.insert_node(format!("{kit_prefix} {label} Osc"), fixed_vco(wf, hz, 0.90))?;
            let env = graph.insert_node(
                format!("{kit_prefix} {label} Env"),
                oneshot_env(decay_ms, 1),
            )?;
            nodes.extend([vco, env]);
            vco_ids.push(vco);
            graph.connect_wire(
                (vco, OutPort::Out),
                (out_vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (env, OutPort::Out),
                (out_vca_id, InPort::Cv),
                WirePayload::signal_default(),
            )?;
            env
        }
        SynthDrumRecipe::ClapOrMaracas {
            hp_hz,
            bp_hz,
            decay_ms,
            bursts,
        } => {
            let ns = graph.insert_node(
                format!("{kit_prefix} {label} Noise"),
                NodeBody::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: hp_hz,
                    lowpass_hz: 16_000.0,
                    level: 0.90,
                }),
            )?;
            let flt = graph.insert_node(
                format!("{kit_prefix} {label} Filter"),
                NodeBody::Filter(FilterModule {
                    mode: FilterMode::BandPass,
                    cutoff_hz: bp_hz,
                    resonance: 0.28,
                    drive: 0.10,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                    ..FilterModule::default()
                }),
            )?;
            let env = graph.insert_node(
                format!("{kit_prefix} {label} Env"),
                oneshot_env(decay_ms, bursts),
            )?;
            nodes.extend([ns, flt, env]);
            noise_id = Some(ns);
            filter_id = Some(flt);
            graph.connect_wire(
                (ns, OutPort::Out),
                (flt, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (flt, OutPort::Out),
                (out_vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (env, OutPort::Out),
                (out_vca_id, InPort::Cv),
                WirePayload::signal_default(),
            )?;
            env
        }
        SynthDrumRecipe::Cowbell { hz1, hz2, decay_ms } => {
            let vco1 = graph.insert_node(
                format!("{kit_prefix} {label} Osc 1"),
                fixed_vco(Waveform::Pulse, hz1, 0.65),
            )?;
            let vco2 = graph.insert_node(
                format!("{kit_prefix} {label} Osc 2"),
                fixed_vco(Waveform::Pulse, hz2, 0.65),
            )?;
            let flt = graph.insert_node(
                format!("{kit_prefix} {label} Band"),
                NodeBody::Filter(FilterModule {
                    mode: FilterMode::BandPass,
                    cutoff_hz: 980.0,
                    resonance: 0.30,
                    drive: 0.08,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                    ..FilterModule::default()
                }),
            )?;
            let env = graph.insert_node(
                format!("{kit_prefix} {label} Env"),
                oneshot_env(decay_ms, 1),
            )?;
            nodes.extend([vco1, vco2, flt, env]);
            vco_ids.extend([vco1, vco2]);
            filter_id = Some(flt);
            for src in [vco1, vco2] {
                graph.connect_wire(
                    (src, OutPort::Out),
                    (flt, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
            }
            graph.connect_wire(
                (flt, OutPort::Out),
                (out_vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (env, OutPort::Out),
                (out_vca_id, InPort::Cv),
                WirePayload::signal_default(),
            )?;
            env
        }
        SynthDrumRecipe::Metallic {
            hz1,
            hz2,
            cutoff_hz,
            decay_ms,
        } => {
            let vco1 = graph.insert_node(
                format!("{kit_prefix} {label} Metal 1"),
                fixed_vco(Waveform::Pulse, hz1, 0.45),
            )?;
            let vco2 = graph.insert_node(
                format!("{kit_prefix} {label} Metal 2"),
                fixed_vco(Waveform::Pulse, hz2, 0.45),
            )?;
            let ns = graph.insert_node(
                format!("{kit_prefix} {label} Shimmer"),
                NodeBody::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 5200.0,
                    lowpass_hz: 19_000.0,
                    level: 0.68,
                }),
            )?;
            let flt = graph.insert_node(
                format!("{kit_prefix} {label} Tone"),
                NodeBody::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz,
                    resonance: 0.14,
                    drive: 0.06,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                    ..FilterModule::default()
                }),
            )?;
            let env = graph.insert_node(
                format!("{kit_prefix} {label} Env"),
                oneshot_env(decay_ms, 1),
            )?;
            nodes.extend([vco1, vco2, ns, flt, env]);
            vco_ids.extend([vco1, vco2]);
            noise_id = Some(ns);
            filter_id = Some(flt);
            for src in [vco1, vco2, ns] {
                graph.connect_wire(
                    (src, OutPort::Out),
                    (flt, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
            }
            graph.connect_wire(
                (flt, OutPort::Out),
                (out_vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            graph.connect_wire(
                (env, OutPort::Out),
                (out_vca_id, InPort::Cv),
                WirePayload::signal_default(),
            )?;
            env
        }
    };

    let mut route = EventRoute::single_pad(midi);
    if matches!(midi, drum_midi::CH | drum_midi::OH) {
        route = route.with_choke_group(Some(1));
    }
    let split_wire = graph.connect_wire(
        (split_id, OutPort::Out),
        (primary_env_id, InPort::Events),
        WirePayload::Events(route),
    )?;
    graph.connect_wire(
        (out_vca_id, OutPort::Out),
        (bus_id, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;

    let base_vco_tunes = vec![0.0; vco_ids.len()];
    Ok(DrumZoneHandles {
        midi,
        is_sample: false,
        nodes,
        split_wires: vec![split_wire],
        sampler_id: None,
        vco_ids,
        base_vco_tunes,
        noise_id,
        filter_id,
        primary_env_id: Some(primary_env_id),
        noise_env_id: None,
        out_vca_id,
    })
}
