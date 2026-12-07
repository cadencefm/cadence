//! Reproducible builder for Cadence's generative ambient / IDM showcase: **"Glass Cathedral"**.
//!
//! 32 bars · 108 BPM · 4/4 · D Dorian (~1:11) on the Unified Musical Graph:
//! - Six pure-synthesis `GroupScope::Poly` instruments matching studio gain-staging:
//!   `Cathedral Pad`, `Glass Marimba`, `Crystal Chime`, `Warm Cello` (mono legato),
//!   `Soft Pulse` (fixed-pitch D2 pitch-swept sine + transient click), and `Micro Click`
//! - Generative polymetric 7-step `CurveSeed` melody sampled over `Euclidean(5, 11)` with
//!   `Every(3, Reverse)`, `Arp(Random)` -> `TimeScale(3/2)` triplet rain, sub-step `960 PPQ`
//!   chime flourishes, `Follow` + `Fold(36..48)` cello drone, and swung `Degrade` micro-percussion
//! - Four playable `Macro`s (`M1..M4`), song-clock `Curve` automation on `M1` & spatial sends,
//!   polymetric `5/16` ping-pong `Tap` delay, `5.8 s` `Cathedral` vault reverb, and 4-stage `Master`.
//!
//! Run from the repository root:
//! ```bash
//! cargo run --release --example build-glass-cathedral
//! ```

use anyhow::{ensure, Context, Result};
use cadence_core::assets::load_graph_samples;
use cadence_core::dsp::{channel_gain_to_norm, db_to_lin, env::EnvMode, lin_to_db_f64};
use cadence_core::eval::{compile_execution_plan, walk_score};
use cadence_core::graph::{
    load_project, save_project, ActivationSpec, ArpMode, BusSpec, ChordVoicing, CombineMode,
    CurveClock, CurveDomain, CurvePoint, CurveSeed, CurveSpec, EuclidSpec, GroupOutputStage,
    GroupScope, InPort, MacroSpec, NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamId,
    PhraseClock, PitchSpec, Project, ProjectGraph, SafeTag, ScaleSpec, ScoreEdge, SectionSpec,
    SegmentShape, TransformOp, TransposeMode, WireCurve, WireId, WirePayload, TICKS_PER_STEP,
    WIRE_AMOUNT_MAX, WIRE_AMOUNT_MIN, WIRE_PARAM_AMOUNT,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, EqPatch, LimiterPatch,
    ReverbPatch,
};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor, NoiseModule,
    PitchTracking, TriggerMode, VcaModule, VcoModule, Waveform,
};
use cadence_core::sampler::SampleLibrary;
use cadence_engine::audio::render_graph_project_f32;
use std::collections::BTreeSet;
use std::path::PathBuf;

fn workspace_root() -> Result<PathBuf> {
    let m = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if m.join("examples").is_dir() {
        Ok(m)
    } else {
        Ok(std::env::current_dir()?)
    }
}

fn norm_param(g: &ProjectGraph, nid: NodeId, pid: ParamId, native: f32) -> f32 {
    g.node(nid)
        .and_then(|n| n.body.param_spec(pid))
        .map_or(0.0, |spec| spec.normalize(native))
}

fn wire_amt_norm(native: f32) -> f32 {
    ((native - WIRE_AMOUNT_MIN) / (WIRE_AMOUNT_MAX - WIRE_AMOUNT_MIN)).clamp(0.0, 1.0)
}

fn connect_audio(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<WireId> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::AudioIn),
        WirePayload::signal_default(),
    )
}

fn connect_send(g: &mut ProjectGraph, src: NodeId, dst: NodeId, amount: f32) -> Result<WireId> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount,
            range: None,
            curve: WireCurve::Linear,
        },
    )
}

fn pipe_main(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::MainIn),
        WirePayload::events_default(),
    )?;
    Ok(())
}

fn pipe_side_ctl(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::SideIn),
        WirePayload::signal_default(),
    )?;
    Ok(())
}

fn bind_set_param(
    g: &mut ProjectGraph,
    src: NodeId,
    dst: NodeId,
    pid: ParamId,
    min_native: f32,
    max_native: f32,
) -> Result<()> {
    let lo_n = norm_param(g, dst, pid, min_native);
    let hi_n = norm_param(g, dst, pid, max_native);
    let (range, amount) = if lo_n <= hi_n {
        ((lo_n, hi_n), 1.0)
    } else {
        ((hi_n, lo_n), -1.0)
    };
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::Param(pid)),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount,
            range: Some(range),
            curve: WireCurve::Linear,
        },
    )?;
    Ok(())
}

fn bind_set_norm_param(
    g: &mut ProjectGraph,
    src: NodeId,
    dst: NodeId,
    pid: ParamId,
    min_norm: f32,
    max_norm: f32,
) -> Result<()> {
    let (range, amount) = if min_norm <= max_norm {
        ((min_norm, max_norm), 1.0)
    } else {
        ((max_norm, min_norm), -1.0)
    };
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::Param(pid)),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount,
            range: Some(range),
            curve: WireCurve::Linear,
        },
    )?;
    Ok(())
}

fn bind_set_wire_amt(
    g: &mut ProjectGraph,
    src: NodeId,
    dst: NodeId,
    wire: WireId,
    min_amt: f32,
    max_amt: f32,
) -> Result<()> {
    let lo_n = wire_amt_norm(min_amt);
    let hi_n = wire_amt_norm(max_amt);
    let (range, amount) = if lo_n <= hi_n {
        ((lo_n, hi_n), 1.0)
    } else {
        ((hi_n, lo_n), -1.0)
    };
    g.connect_wire(
        (src, OutPort::Out),
        (
            dst,
            InPort::WireParam {
                wire,
                param: WIRE_PARAM_AMOUNT,
            },
        ),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount,
            range: Some(range),
            curve: WireCurve::Linear,
        },
    )?;
    Ok(())
}

fn activate(g: &mut ProjectGraph, sec: NodeId, target: NodeId) -> Result<()> {
    g.connect_wire(
        (sec, OutPort::Activate),
        (target, InPort::ScoreActivate),
        WirePayload::activate_default(),
    )?;
    Ok(())
}

fn activate_window(
    g: &mut ProjectGraph,
    sec: NodeId,
    target: NodeId,
    start_step: u16,
    end_step: u16,
) -> Result<()> {
    g.connect_wire(
        (sec, OutPort::Activate),
        (target, InPort::ScoreActivate),
        WirePayload::activate(ActivationSpec::full().with_window(start_step, end_step)),
    )?;
    Ok(())
}

fn deg_span(step: u16, deg: i8, chord: ChordVoicing, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(
        step,
        PitchSpec::Degree {
            degree: deg,
            accidental: 0,
            octave: 0,
            chord,
        },
    )
    .with_velocity(vel)
    .with_gate_steps(gate)
}

fn deg_span_ticks(step: u16, sub_ticks: u32, deg: i8, vel: f32, gate: f32) -> NoteSpan {
    let mut s = deg_span(step, deg, ChordVoicing::Single, vel, gate);
    s.start_tick = u32::from(step) * TICKS_PER_STEP + sub_ticks;
    s
}

fn ramp_curve(length_steps: u16, pts: &[(u16, f32)]) -> CurveSpec {
    CurveSpec {
        length_steps,
        clock: CurveClock::Song,
        domain: CurveDomain::Unipolar,
        points: pts
            .iter()
            .map(|&(step, value)| CurvePoint {
                step_pos: f32::from(step),
                value,
                shape: SegmentShape::Linear,
            })
            .collect(),
        seed: None,
    }
}

pub fn build_glass_cathedral() -> Result<Project> {
    let mut project = Project::new("Glass Cathedral");
    project.meta.bpm = 108.0;
    project.meta.time_signature = TimeSignature::COMMON;
    project.meta.scale = ScaleSpec::new(50, vec![0, 2, 3, 5, 7, 9, 10])?; // D3 Dorian
    project.meta.swing = 0.0;
    project.meta.end_rule = EndRule::Loop;

    let master_bus = project
        .graph
        .master_bus_id()
        .context("missing Master bus")?;
    let g = &mut project.graph;

    // -------------------------------------------------------------------------
    // 1. Studio Master Chain (`BusSpec::inserts`) & Spatial Returns (`Tap`, `Cathedral`)
    // -------------------------------------------------------------------------
    let master_tape = g.insert_node(
        "Tape Warmth",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.14,
            asymmetry: 0.0,
            tone_hz: 12_000.0,
            output_db: 0.0,
            mix: 0.55,
        }),
    )?;
    let master_comp = g.insert_node(
        "Cathedral Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -15.5,
            ratio: 1.75,
            attack_ms: 30.0,
            release_ms: 240.0,
            makeup_db: 1.4,
            mix: 0.80,
        }),
    )?;
    let master_eq = g.insert_node(
        "Master Tone",
        NodeBody::Eq(EqPatch {
            hpf_hz: 26.0,
            low_db: 0.8,
            mid_hz: 3_200.0,
            mid_q: 0.75,
            mid_db: -0.8,
            high_db: 0.5,
        }),
    )?;
    let master_lim = g.insert_node(
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -1.5,
            input_drive_db: 1.6,
            release_ms: 150.0,
            mix: 1.0,
        }),
    )?;
    g.attach_bus_insert(master_bus, master_tape, None)?;
    g.attach_bus_insert(master_bus, master_comp, None)?;
    g.attach_bus_insert(master_bus, master_eq, None)?;
    g.attach_bus_insert(master_bus, master_lim, None)?;

    let mut tap_spec = BusSpec::aux_return();
    tap_spec.gain = 0.64;
    let tap_bus = g.insert_node("Tap", NodeBody::Bus(tap_spec))?;
    let tap_delay = g.insert_node(
        "Tap 5/16",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 5.0,
            feedback: 0.47,
            mix: 1.0,
        }),
    )?;
    let tap_eq = g.insert_node(
        "Tap HPF",
        NodeBody::Eq(EqPatch {
            hpf_hz: 260.0,
            low_db: -2.0,
            mid_hz: 3_200.0,
            mid_q: 1.0,
            mid_db: -1.5,
            high_db: -2.0,
        }),
    )?;
    g.attach_bus_insert(tap_bus, tap_delay, None)?;
    g.attach_bus_insert(tap_bus, tap_eq, None)?;
    connect_audio(g, tap_bus, master_bus)?;

    let mut hall_spec = BusSpec::aux_return();
    hall_spec.gain = 0.76;
    let hall_bus = g.insert_node("Cathedral", NodeBody::Bus(hall_spec))?;
    let vault_verb = g.insert_node(
        "Vault Verb",
        NodeBody::Reverb(ReverbPatch {
            size: 0.92,
            decay_seconds: 5.8,
            damping_hz: 3_200.0,
            predelay_ms: 28.0,
            width: 0.96,
            mix: 1.0,
        }),
    )?;
    let hall_eq = g.insert_node(
        "Vault HPF",
        NodeBody::Eq(EqPatch {
            hpf_hz: 190.0,
            low_db: -3.0,
            mid_hz: 3_000.0,
            mid_q: 0.9,
            mid_db: -1.5,
            high_db: -0.5,
        }),
    )?;
    g.attach_bus_insert(hall_bus, vault_verb, None)?;
    g.attach_bus_insert(hall_bus, hall_eq, None)?;
    connect_audio(g, hall_bus, master_bus)?;

    // Shared `Micro` percussion bus for `Soft Pulse` + `Micro Click`
    let mut micro_spec = BusSpec::group();
    micro_spec.gain = 0.64;
    let micro_bus = g.insert_node("Micro", NodeBody::Bus(micro_spec))?;
    connect_audio(g, micro_bus, master_bus)?;
    connect_send(g, micro_bus, tap_bus, 0.25)?;
    connect_send(g, micro_bus, hall_bus, 0.14)?;

    // -------------------------------------------------------------------------
    // 2. Six Pure-Synthesis Instruments (`GroupScope::Poly` + `GroupOutputStage`)
    // -------------------------------------------------------------------------

    // 2a. Cathedral Pad (`gain: 0.94, pan: 0.0`, zone `-4.0 dB` via VCA gain)
    let pad_a = g.insert_node(
        "Pad VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -8.0,
            level: 0.42,
            ..VcoModule::default()
        }),
    )?;
    let pad_b = g.insert_node(
        "Pad VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            fine_cents: 8.0,
            level: 0.46,
            ..VcoModule::default()
        }),
    )?;
    let pad_noise = g.insert_node(
        "Pad Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 3_400.0,
            lowpass_hz: 20_000.0,
            level: 0.015,
        }),
    )?;
    let pad_flt = g.insert_node(
        "Pad Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 1_250.0,
            resonance: 0.20,
            drive: 0.05,
            key_tracking: 0.35,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let pad_vca = g.insert_node(
        "Pad VCA",
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(-4.0),
            bias: 0.0,
        }),
    )?;
    let pad_amp_env = g.insert_node(
        "Pad Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 400.0,
            decay_ms: 1_200.0,
            sustain: 0.78,
            release_ms: 2_100.0,
            ..EnvModule::default()
        }),
    )?;
    let pad_flt_env = g.insert_node(
        "Pad Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 750.0,
            decay_ms: 1_800.0,
            sustain: 0.45,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;
    let pad_lfo = g.insert_node(
        "Pad LFO",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 0.14,
            retrigger: false,
            ..LfoModule::default()
        }),
    )?;
    for src in [pad_a, pad_b, pad_noise] {
        connect_audio(g, src, pad_flt)?;
    }
    connect_audio(g, pad_flt, pad_vca)?;
    g.connect_wire(
        (pad_amp_env, OutPort::Out),
        (pad_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (pad_flt_env, OutPort::Out),
        (pad_flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 1.0 / 2.0, // Scales via cable_default_amount(Filter, Cv)=2.0 -> 1.0 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (pad_lfo, OutPort::Out),
        (pad_flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.28 / 2.0, // Scales to 0.28 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    let pad_grp = g.create_group(
        "Cathedral Pad",
        GroupScope::Poly {
            voices: 16,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            pad_a,
            pad_b,
            pad_noise,
            pad_flt,
            pad_vca,
            pad_amp_env,
            pad_flt_env,
            pad_lfo,
        ]),
    )?;
    if let Some(grp) = g.group_mut(pad_grp) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.94,
            pan: 0.0,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(
        pad_grp,
        Some(SafeTag::C),
        "Cutoff",
        pad_flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        pad_grp,
        Some(SafeTag::R),
        "Res",
        pad_flt,
        FilterModule::PARAM_RESONANCE,
    );
    let _ = g.pin_group_macro(
        pad_grp,
        Some(SafeTag::A),
        "Attack",
        pad_amp_env,
        EnvModule::PARAM_ATTACK,
    );
    let _ = g.pin_group_macro(
        pad_grp,
        Some(SafeTag::E),
        "Release",
        pad_amp_env,
        EnvModule::PARAM_RELEASE,
    );

    let pad_chorus = g.insert_node(
        "Pad Chorus",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 0.30,
            depth: 0.56,
            width: 0.95,
            mix: 0.46,
        }),
    )?;
    let pad_eq = g.insert_node(
        "Pad Air",
        NodeBody::Eq(EqPatch {
            hpf_hz: 130.0,
            low_db: -0.8,
            mid_hz: 2_800.0,
            mid_q: 0.9,
            mid_db: -1.0,
            high_db: 1.2,
        }),
    )?;
    connect_audio(g, pad_vca, pad_chorus)?;
    connect_audio(g, pad_chorus, pad_eq)?;
    connect_audio(g, pad_eq, master_bus)?;
    let pad_hall_send = connect_send(g, pad_eq, hall_bus, 0.54)?;

    // 2b. Glass Marimba (`gain: 0.80, pan: -0.20`, sine + octave triangle + mallet click burst)
    let glass_a = g.insert_node(
        "Glass VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.78,
            ..VcoModule::default()
        }),
    )?;
    let glass_b = g.insert_node(
        "Glass VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            tune_semitones: 12.0,
            fine_cents: 3.0,
            level: 0.30,
            ..VcoModule::default()
        }),
    )?;
    let glass_flt = g.insert_node(
        "Glass Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_300.0,
            resonance: 0.17,
            drive: 0.05,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let glass_vca = g.insert_node("Glass VCA", NodeBody::Vca(VcaModule::default()))?;
    let glass_amp_env = g.insert_node(
        "Glass Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            decay_ms: 490.0,
            sustain: 0.0,
            release_ms: 340.0,
            ..EnvModule::default()
        }),
    )?;
    let glass_flt_env = g.insert_node(
        "Glass Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 175.0,
            sustain: 0.0,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;
    let glass_noise = g.insert_node(
        "Glass Mallet",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 5_600.0,
            lowpass_hz: (2_300.0 * 2.0_f32.powf(1.60)).clamp(20.0, 20_000.0),
            level: 0.025,
        }),
    )?;
    let glass_noise_vca = g.insert_node("Glass Mallet VCA", NodeBody::Vca(VcaModule::default()))?;
    let glass_noise_env = g.insert_node(
        "Glass Mallet Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 10.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let glass_sum = g.insert_node("Glass Sum", NodeBody::Vca(VcaModule::default()))?;
    connect_audio(g, glass_a, glass_flt)?;
    connect_audio(g, glass_b, glass_flt)?;
    connect_audio(g, glass_flt, glass_vca)?;
    g.connect_wire(
        (glass_amp_env, OutPort::Out),
        (glass_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (glass_flt_env, OutPort::Out),
        (glass_flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 1.60 / 2.0, // Scales to 1.60 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    connect_audio(g, glass_noise, glass_noise_vca)?;
    g.connect_wire(
        (glass_noise_env, OutPort::Out),
        (glass_noise_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    connect_audio(g, glass_vca, glass_sum)?;
    connect_audio(g, glass_noise_vca, glass_sum)?;
    let glass_grp = g.create_group(
        "Glass Marimba",
        GroupScope::Poly {
            voices: 16,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            glass_a,
            glass_b,
            glass_flt,
            glass_vca,
            glass_amp_env,
            glass_flt_env,
            glass_noise,
            glass_noise_vca,
            glass_noise_env,
            glass_sum,
        ]),
    )?;
    if let Some(grp) = g.group_mut(glass_grp) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.80,
            pan: -0.20,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(
        glass_grp,
        Some(SafeTag::C),
        "Cutoff",
        glass_flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        glass_grp,
        Some(SafeTag::R),
        "Res",
        glass_flt,
        FilterModule::PARAM_RESONANCE,
    );
    let _ = g.pin_group_macro(
        glass_grp,
        Some(SafeTag::D),
        "Decay",
        glass_amp_env,
        EnvModule::PARAM_DECAY,
    );

    let glass_eq = g.insert_node(
        "Glass Silk",
        NodeBody::Eq(EqPatch {
            hpf_hz: 180.0,
            low_db: 0.0,
            mid_hz: 3_200.0,
            mid_q: 1.1,
            mid_db: -2.8,
            high_db: -1.0,
        }),
    )?;
    connect_audio(g, glass_sum, glass_eq)?;
    connect_audio(g, glass_eq, master_bus)?;
    let glass_tap_send = connect_send(g, glass_eq, tap_bus, 0.44)?;
    let glass_hall_send = connect_send(g, glass_eq, hall_bus, 0.48)?;

    // 2c. Crystal Chime (`gain: 0.72, pan: 0.38`, sine + octave triangle + crystalline ping burst)
    let chime_a = g.insert_node(
        "Chime VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.80,
            ..VcoModule::default()
        }),
    )?;
    let chime_b = g.insert_node(
        "Chime VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            tune_semitones: 12.0,
            fine_cents: -4.0,
            level: 0.24,
            ..VcoModule::default()
        }),
    )?;
    let chime_flt = g.insert_node(
        "Chime Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_100.0,
            resonance: 0.14,
            drive: 0.05,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let chime_vca = g.insert_node("Chime VCA", NodeBody::Vca(VcaModule::default()))?;
    let chime_amp_env = g.insert_node(
        "Chime Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.8,
            decay_ms: 620.0,
            sustain: 0.0,
            release_ms: 520.0,
            ..EnvModule::default()
        }),
    )?;
    let chime_flt_env = g.insert_node(
        "Chime Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 210.0,
            sustain: 0.0,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;
    let chime_noise = g.insert_node(
        "Chime Spark",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 6_400.0,
            lowpass_hz: (2_100.0 * 2.0_f32.powf(1.40)).clamp(20.0, 20_000.0),
            level: 0.018,
        }),
    )?;
    let chime_noise_vca = g.insert_node("Chime Spark VCA", NodeBody::Vca(VcaModule::default()))?;
    let chime_noise_env = g.insert_node(
        "Chime Spark Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 9.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let chime_sum = g.insert_node("Chime Sum", NodeBody::Vca(VcaModule::default()))?;
    connect_audio(g, chime_a, chime_flt)?;
    connect_audio(g, chime_b, chime_flt)?;
    connect_audio(g, chime_flt, chime_vca)?;
    g.connect_wire(
        (chime_amp_env, OutPort::Out),
        (chime_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (chime_flt_env, OutPort::Out),
        (chime_flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 1.40 / 2.0, // Scales to 1.40 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    connect_audio(g, chime_noise, chime_noise_vca)?;
    g.connect_wire(
        (chime_noise_env, OutPort::Out),
        (chime_noise_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    connect_audio(g, chime_vca, chime_sum)?;
    connect_audio(g, chime_noise_vca, chime_sum)?;
    let chime_grp = g.create_group(
        "Crystal Chime",
        GroupScope::Poly {
            voices: 16,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            chime_a,
            chime_b,
            chime_flt,
            chime_vca,
            chime_amp_env,
            chime_flt_env,
            chime_noise,
            chime_noise_vca,
            chime_noise_env,
            chime_sum,
        ]),
    )?;
    if let Some(grp) = g.group_mut(chime_grp) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.72,
            pan: 0.38,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(
        chime_grp,
        Some(SafeTag::C),
        "Cutoff",
        chime_flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        chime_grp,
        Some(SafeTag::D),
        "Decay",
        chime_amp_env,
        EnvModule::PARAM_DECAY,
    );

    let chime_eq = g.insert_node(
        "Chime Silk",
        NodeBody::Eq(EqPatch {
            hpf_hz: 240.0,
            low_db: -1.0,
            mid_hz: 3_800.0,
            mid_q: 1.2,
            mid_db: -3.2,
            high_db: -1.2,
        }),
    )?;
    connect_audio(g, chime_sum, chime_eq)?;
    connect_audio(g, chime_eq, master_bus)?;
    let _chime_tap_send = connect_send(g, chime_eq, tap_bus, 0.50)?;
    let chime_hall_send = connect_send(g, chime_eq, hall_bus, 0.56)?;

    // 2d. Warm Cello (`gain: 0.84, pan: 0.0`, mono legato 75 ms, Saw + Sine + -12st Sub Sine)
    let cello_a = g.insert_node(
        "Cello VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.58,
            ..VcoModule::default()
        }),
    )?;
    let cello_b = g.insert_node(
        "Cello VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.54,
            ..VcoModule::default()
        }),
    )?;
    let cello_sub = g.insert_node(
        "Cello Sub",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: -12.0,
            level: 0.42,
            ..VcoModule::default()
        }),
    )?;
    let cello_flt = g.insert_node(
        "Cello Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 580.0,
            resonance: 0.14,
            drive: 0.14,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let cello_vca = g.insert_node("Cello VCA", NodeBody::Vca(VcaModule::default()))?;
    let cello_amp_env = g.insert_node(
        "Cello Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 42.0,
            decay_ms: 520.0,
            sustain: 0.86,
            release_ms: 500.0,
            ..EnvModule::default()
        }),
    )?;
    let cello_flt_env = g.insert_node(
        "Cello Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 420.0,
            sustain: 0.0,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;
    for src in [cello_a, cello_b, cello_sub] {
        connect_audio(g, src, cello_flt)?;
    }
    connect_audio(g, cello_flt, cello_vca)?;
    g.connect_wire(
        (cello_amp_env, OutPort::Out),
        (cello_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (cello_flt_env, OutPort::Out),
        (cello_flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.95 / 2.0, // Scales to 0.95 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    let cello_grp = g.create_group(
        "Warm Cello",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 75.0,
        },
        BTreeSet::from([
            cello_a,
            cello_b,
            cello_sub,
            cello_flt,
            cello_vca,
            cello_amp_env,
            cello_flt_env,
        ]),
    )?;
    if let Some(grp) = g.group_mut(cello_grp) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.84,
            pan: 0.0,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(
        cello_grp,
        Some(SafeTag::C),
        "Cutoff",
        cello_flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        cello_grp,
        Some(SafeTag::S),
        "Sub Level",
        cello_sub,
        VcoModule::PARAM_LEVEL,
    );

    let cello_eq = g.insert_node(
        "Cello Warm",
        NodeBody::Eq(EqPatch {
            hpf_hz: 30.0,
            low_db: 1.5,
            mid_hz: 650.0,
            mid_q: 0.8,
            mid_db: -1.5,
            high_db: 0.0,
        }),
    )?;
    connect_audio(g, cello_vca, cello_eq)?;
    connect_audio(g, cello_eq, master_bus)?;

    // 2e. Soft Pulse (fixed D2 = MIDI 38 = 73.41619 Hz warm thump + 20 st pitch sweep + click)
    let d2_hz = 440.0 * 2.0_f32.powf((38.0 - 69.0) / 12.0);
    let pulse_vco = g.insert_node(
        "Pulse VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: d2_hz,
            level: 0.92,
            ..VcoModule::default()
        }),
    )?;
    let pulse_pitch_env = g.insert_node(
        "Pulse Pitch Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::HoldDecay,
            attack_ms: 0.1,
            decay_ms: 32.0,
            sustain: 0.0,
            release_ms: 20.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let pulse_flt = g.insert_node(
        "Pulse Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 4_200.0,
            resonance: 0.12,
            drive: 0.05,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let pulse_vca = g.insert_node("Pulse VCA", NodeBody::Vca(VcaModule::default()))?;
    let pulse_amp_env = g.insert_node(
        "Pulse Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.2,
            decay_ms: 210.0,
            sustain: 0.0,
            release_ms: 55.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let pulse_noise = g.insert_node(
        "Pulse Click",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 2_200.0,
            lowpass_hz: 4_200.0,
            level: 0.05,
        }),
    )?;
    let pulse_noise_vca = g.insert_node("Pulse Click VCA", NodeBody::Vca(VcaModule::default()))?;
    let pulse_noise_env = g.insert_node(
        "Pulse Click Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 7.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let pulse_sum = g.insert_node("Pulse Sum", NodeBody::Vca(VcaModule::default()))?;
    g.connect_wire(
        (pulse_pitch_env, OutPort::Out),
        (pulse_vco, InPort::PitchCv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 20.0 / 12.0, // Scales via cable_default_amount(_, PitchCv)=12.0 -> 20.0 st
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    connect_audio(g, pulse_vco, pulse_flt)?;
    connect_audio(g, pulse_flt, pulse_vca)?;
    g.connect_wire(
        (pulse_amp_env, OutPort::Out),
        (pulse_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    connect_audio(g, pulse_noise, pulse_noise_vca)?;
    g.connect_wire(
        (pulse_noise_env, OutPort::Out),
        (pulse_noise_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    connect_audio(g, pulse_vca, pulse_sum)?;
    connect_audio(g, pulse_noise_vca, pulse_sum)?;
    let pulse_grp = g.create_group(
        "Soft Pulse",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            pulse_vco,
            pulse_pitch_env,
            pulse_flt,
            pulse_vca,
            pulse_amp_env,
            pulse_noise,
            pulse_noise_vca,
            pulse_noise_env,
            pulse_sum,
        ]),
    )?;
    if let Some(grp) = g.group_mut(pulse_grp) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        pulse_grp,
        Some(SafeTag::D),
        "Body Dec",
        pulse_amp_env,
        EnvModule::PARAM_DECAY,
    );
    let _ = g.pin_group_macro(
        pulse_grp,
        Some(SafeTag::C),
        "Cutoff",
        pulse_flt,
        FilterModule::PARAM_CUTOFF,
    );
    connect_audio(g, pulse_sum, micro_bus)?;

    // 2f. Micro Click (high-passed white noise -> 6.2 kHz BandPass -> snappy 36 ms one-shot env)
    let click_noise = g.insert_node(
        "Click Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 5_400.0,
            lowpass_hz: 20_000.0,
            level: 0.78,
        }),
    )?;
    let click_flt = g.insert_node(
        "Click BandPass",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::BandPass,
            cutoff_hz: 6_200.0,
            resonance: 0.32,
            drive: 0.05,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let click_vca = g.insert_node("Click VCA", NodeBody::Vca(VcaModule::default()))?;
    let click_env = g.insert_node(
        "Click Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 36.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    connect_audio(g, click_noise, click_flt)?;
    connect_audio(g, click_flt, click_vca)?;
    g.connect_wire(
        (click_env, OutPort::Out),
        (click_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    let click_grp = g.create_group(
        "Micro Click",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([click_noise, click_flt, click_vca, click_env]),
    )?;
    if let Some(grp) = g.group_mut(click_grp) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        click_grp,
        Some(SafeTag::C),
        "Cutoff",
        click_flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        click_grp,
        Some(SafeTag::D),
        "Decay",
        click_env,
        EnvModule::PARAM_DECAY,
    );
    connect_audio(g, click_vca, micro_bus)?;

    // -------------------------------------------------------------------------
    // 3. Generative Musical Patterns
    // -------------------------------------------------------------------------

    // 8-bar (128-step) Dorian modal drift: Dm9 (0) -> G13 (+3) -> Cmaj7 (-1) -> Am7 (+4)
    let harmony = g.insert_node(
        "Dorian Drift",
        NodeBody::Curve(CurveSpec {
            length_steps: 128,
            clock: CurveClock::Song,
            domain: CurveDomain::Degrees,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 32.0,
                    value: 3.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 64.0,
                    value: -1.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 96.0,
                    value: 4.0,
                    shape: SegmentShape::Hold,
                },
            ],
            seed: None,
        }),
    )?;

    // Pad chords: 2-bar cell of held D-Dorian 9ths (`[1, 3, 5, 7, 9]`) -> Follow -> Velocity(0.72)
    let chord_cell = g.insert_node(
        "Chord Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            clock: PhraseClock::Song,
            events: vec![
                deg_span(0, 1, ChordVoicing::Ninth, 0.78, 15.8),
                deg_span(16, 1, ChordVoicing::Ninth, 0.68, 15.8),
            ],
        }),
    )?;
    let cathedral_chords = g.insert_node(
        "Cathedral Chords",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, chord_cell, cathedral_chords)?;
    pipe_side_ctl(g, harmony, cathedral_chords)?;

    let pad_dyn = g.insert_node(
        "Pad Dynamics",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.72 }),
    )?;
    pipe_main(g, cathedral_chords, pad_dyn)?;
    g.connect_wire(
        (pad_dyn, OutPort::Out),
        (pad_a, InPort::Events),
        WirePayload::events_default(),
    )?;

    // Glass Marimba Pattern A: polymetric 7-step CurveSeed melody gated by Euclidean(5, 11, rot 1)
    // + Reverse every 3rd cycle + Velocity(0.80)
    let seed_mel = g.insert_node(
        "Glass Seed Melody",
        NodeBody::Curve(CurveSpec {
            length_steps: 7,
            clock: CurveClock::Song,
            domain: CurveDomain::Degrees,
            points: Vec::new(),
            seed: Some(CurveSeed {
                seed: 2026,
                min: 0.0,
                max: 11.0,
            }),
        }),
    )?;
    let euc_11 = g.insert_node(
        "Glass Euclid 5/11",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 5,
            steps: 11,
            rotate: 1,
            pitch: PitchSpec::Trigger,
            velocity: 0.74,
            accent: 0.0,
            gate: 2.2,
            clock: PhraseClock::Song,
        }),
    )?;
    let glass_stream = g.insert_node(
        "Glass Stream",
        NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 7 }),
    )?;
    pipe_main(g, euc_11, glass_stream)?;
    pipe_side_ctl(g, seed_mel, glass_stream)?;

    let glass_every = g.insert_node(
        "Glass Reverse Every 3",
        NodeBody::Transform(TransformOp::Every {
            period: 3,
            cycle_hit: 3,
            op: Box::new(TransformOp::Reverse),
        }),
    )?;
    pipe_main(g, glass_stream, glass_every)?;

    let glass_phasing = g.insert_node(
        "Glass Phasing",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.80 }),
    )?;
    pipe_main(g, glass_every, glass_phasing)?;
    g.connect_wire(
        (glass_phasing, OutPort::Out),
        (glass_a, InPort::Events),
        WirePayload::events_default(),
    )?;

    // Glass Marimba Pattern B: Triplet Rain (`Cathedral Chords -> Arp(Random) -> TimeScale(3/2) -> +12st -> Vel(0.52)`)
    let rain_arp = g.insert_node(
        "Rain Arp",
        NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::Random,
            rate_div: 1,
            octaves: 1,
            gate: 0.72,
        }),
    )?;
    pipe_main(g, cathedral_chords, rain_arp)?;
    let rain_triplets = g.insert_node(
        "Rain Triplets",
        NodeBody::Transform(TransformOp::TimeScale { num: 3, den: 2 }),
    )?;
    pipe_main(g, rain_arp, rain_triplets)?;
    let rain_oct = g.insert_node(
        "Rain Octave",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    )?;
    pipe_main(g, rain_triplets, rain_oct)?;
    let triplet_rain = g.insert_node(
        "Triplet Rain",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.52 }),
    )?;
    pipe_main(g, rain_oct, triplet_rain)?;
    g.connect_wire(
        (triplet_rain, OutPort::Out),
        (glass_a, InPort::Events),
        WirePayload::events_default(),
    )?;

    // Crystal Chime: Cathedral Bells (12 exact sub-step 960 PPQ chimes -> Velocity(0.72))
    let bells_raw = g.insert_node(
        "Cathedral Bells Raw",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                deg_span_ticks(0, 0, 15, 0.80, 0.85),
                deg_span_ticks(2, 0, 19, 0.80, 0.425),
                deg_span_ticks(2, 120, 21, 0.80, 0.425), // +0.5 step
                deg_span_ticks(5, 0, 17, 0.80, 0.85),
                deg_span_ticks(6, 0, 16, 0.80, 0.425),
                deg_span_ticks(6, 120, 15, 0.80, 0.425), // +0.5 step
                deg_span_ticks(8, 0, 12, 0.80, 0.85),
                deg_span_ticks(10, 0, 14, 0.80, 0.85 / 3.0),
                deg_span_ticks(10, 80, 16, 0.80, 0.85 / 3.0), // +1/3 step
                deg_span_ticks(10, 160, 18, 0.80, 0.85 / 3.0), // +2/3 step
                deg_span_ticks(13, 0, 17, 0.80, 0.425),
                deg_span_ticks(13, 120, 19, 0.80, 0.425), // +0.5 step
            ],
        }),
    )?;
    let cathedral_bells = g.insert_node(
        "Cathedral Bells",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.72 }),
    )?;
    pipe_main(g, bells_raw, cathedral_bells)?;
    g.connect_wire(
        (cathedral_bells, OutPort::Out),
        (chime_a, InPort::Events),
        WirePayload::events_default(),
    )?;

    // Warm Cello: 1-bar sustained root -> Follow(Dorian Drift) -> Fold(36..48) -> Velocity(0.84)
    let cello_cell = g.insert_node(
        "Cello Root Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![deg_span(0, 1, ChordVoicing::Single, 0.78, 15.5)],
        }),
    )?;
    let cello_follow = g.insert_node(
        "Cello Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, cello_cell, cello_follow)?;
    pipe_side_ctl(g, harmony, cello_follow)?;
    let cello_fold = g.insert_node(
        "Cello Fold",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 36,
            high_midi: 48,
        }),
    )?;
    pipe_main(g, cello_follow, cello_fold)?;
    let cello_drone = g.insert_node(
        "Cello Drone",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.84 }),
    )?;
    pipe_main(g, cello_fold, cello_drone)?;
    g.connect_wire(
        (cello_drone, OutPort::Out),
        (cello_a, InPort::Events),
        WirePayload::events_default(),
    )?;

    // Soft Pulse: Euclidean(5, 16) -> Velocity(0.82)
    let pulse_euc = g.insert_node(
        "IDM Pulse Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 5,
            steps: 16,
            rotate: 0,
            pitch: PitchSpec::Trigger,
            velocity: 0.72,
            accent: 0.0,
            gate: 0.8,
            clock: PhraseClock::Song,
        }),
    )?;
    let idm_pulse = g.insert_node(
        "IDM Pulse",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.82 }),
    )?;
    pipe_main(g, pulse_euc, idm_pulse)?;
    g.connect_wire(
        (idm_pulse, OutPort::Out),
        (pulse_vco, InPort::Events),
        WirePayload::events_default(),
    )?;

    // Micro Click: 16th stream -> Swing(0.22) -> Degrade(0.36, seed 909) -> Velocity(0.72)
    let click_base = g.insert_node(
        "Click 16ths",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: (0..16_u16)
                .map(|s| {
                    NoteSpan::at_step(s, PitchSpec::Trigger)
                        .with_velocity(0.56)
                        .with_gate_steps(0.4)
                })
                .collect(),
        }),
    )?;
    let click_swung = g.insert_node(
        "Click Swing",
        NodeBody::Transform(TransformOp::Swing { amount: 0.22 }),
    )?;
    pipe_main(g, click_base, click_swung)?;
    let click_chance = g.insert_node(
        "Click Chance",
        NodeBody::Transform(TransformOp::Degrade {
            prob: 0.36,
            seed: 909,
        }),
    )?;
    pipe_main(g, click_swung, click_chance)?;
    let micro_dust = g.insert_node(
        "Micro Dust",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.72 }),
    )?;
    pipe_main(g, click_chance, micro_dust)?;
    g.connect_wire(
        (micro_dust, OutPort::Out),
        (click_noise, InPort::Events),
        WirePayload::events_default(),
    )?;

    // -------------------------------------------------------------------------
    // 4. Four Playable Project Macros (`M1..M4`) & Song-Clock Automation Curves
    // -------------------------------------------------------------------------
    let m1_bloom = g.insert_node(
        "M1 Vault Bloom",
        NodeBody::Macro(MacroSpec {
            value: 0.45,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m1_bloom,
        pad_flt,
        FilterModule::PARAM_CUTOFF,
        340.0,
        3_200.0,
    )?;
    bind_set_wire_amt(g, m1_bloom, hall_bus, chime_hall_send, 0.36, 0.78)?;
    bind_set_wire_amt(g, m1_bloom, hall_bus, glass_hall_send, 0.32, 0.68)?;
    bind_set_param(
        g,
        m1_bloom,
        vault_verb,
        ReverbPatch::PARAM_DAMPING,
        2_100.0,
        3_900.0,
    )?;

    let m2_shimmer = g.insert_node(
        "M2 Glass Shimmer",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m2_shimmer,
        glass_flt,
        FilterModule::PARAM_CUTOFF,
        1_150.0,
        4_600.0,
    )?;
    bind_set_param(
        g,
        m2_shimmer,
        chime_flt,
        FilterModule::PARAM_CUTOFF,
        1_050.0,
        4_200.0,
    )?;
    bind_set_param(g, m2_shimmer, glass_eq, EqPatch::PARAM_HIGH, -3.5, 1.5)?;
    bind_set_param(g, m2_shimmer, chime_eq, EqPatch::PARAM_HIGH, -4.0, 1.6)?;

    let m3_orbit = g.insert_node(
        "M3 Echo Orbit",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    let tap_gain_center = channel_gain_to_norm(0.64);
    bind_set_param(
        g,
        m3_orbit,
        tap_delay,
        DelayPatch::PARAM_FEEDBACK,
        0.22,
        0.72,
    )?;
    bind_set_norm_param(
        g,
        m3_orbit,
        tap_bus,
        BusSpec::PARAM_GAIN,
        (tap_gain_center - 0.18).clamp(0.0, 1.0),
        (tap_gain_center + 0.18).clamp(0.0, 1.0),
    )?;
    bind_set_param(g, m3_orbit, tap_eq, EqPatch::PARAM_HIGH, -4.0, 0.0)?;

    let m4_cello = g.insert_node(
        "M4 Cello Depth",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m4_cello,
        cello_flt,
        FilterModule::PARAM_CUTOFF,
        240.0,
        1_400.0,
    )?;
    bind_set_param(g, m4_cello, cello_sub, VcoModule::PARAM_LEVEL, 0.18, 0.66)?;
    bind_set_param(g, m4_cello, cello_eq, EqPatch::PARAM_LOW, -1.0, 4.0)?;

    // Song-clock automation curves (`Vault Bloom Arc`, `Tap Phrasing Swell`, `Cathedral Halo Swell`)
    let vault_bloom_curve = g.insert_node(
        "Vault Bloom Arc",
        NodeBody::Curve(ramp_curve(
            512,
            &[
                (0, 0.24),
                (64, 0.38),
                (128, 0.50),
                (192, 0.62),
                (256, 0.74),
                (336, 0.86),
                (384, 0.72),
                (448, 0.40),
                (496, 0.16),
                (511, 0.10),
            ],
        )),
    )?;
    bind_set_norm_param(
        g,
        vault_bloom_curve,
        m1_bloom,
        MacroSpec::PARAM_VALUE,
        0.0,
        1.0,
    )?;

    let tap_swell_curve = g.insert_node(
        "Tap Phrasing Swell",
        NodeBody::Curve(ramp_curve(
            128,
            &[(0, 0.34), (48, 0.58), (64, 0.38), (112, 0.66), (127, 0.36)],
        )),
    )?;
    bind_set_wire_amt(g, tap_swell_curve, tap_bus, glass_tap_send, 0.0, 1.0)?;

    let pad_halo_curve = g.insert_node(
        "Cathedral Halo Swell",
        NodeBody::Curve(ramp_curve(
            512,
            &[
                (0, 0.50),
                (128, 0.58),
                (256, 0.66),
                (384, 0.62),
                (480, 0.74),
                (511, 0.54),
            ],
        )),
    )?;
    bind_set_wire_amt(g, pad_halo_curve, hall_bus, pad_hall_send, 0.0, 1.0)?;

    // -------------------------------------------------------------------------
    // 5. Score Roadmap: 4 × 8-Bar 4/4 Sections (`Nave`, `Refraction`, `Resonance`, `Stillness`)
    // -------------------------------------------------------------------------
    let sec_nave = project.start_section;
    g.node_mut(sec_nave).unwrap().name = "Nave".into();
    g.node_mut(sec_nave).unwrap().body = NodeBody::Section(SectionSpec {
        bars: 8,
        ..SectionSpec::default()
    });
    // Bars 1..8 (steps 0..128): Pad (bars 1..8), Glass Phasing (bars 5..8), Cello (bars 5..8)
    activate(g, sec_nave, pad_dyn)?;
    activate_window(g, sec_nave, glass_phasing, 64, 128)?;
    activate_window(g, sec_nave, cello_drone, 64, 128)?;

    let sec_refraction = g.insert_node(
        "Refraction",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 9..16: Pad, Glass Phasing, Chimes, Cello (full); Pulse & Dust enter at bar 13 (64..128)
    activate(g, sec_refraction, pad_dyn)?;
    activate(g, sec_refraction, glass_phasing)?;
    activate(g, sec_refraction, cathedral_bells)?;
    activate(g, sec_refraction, cello_drone)?;
    activate_window(g, sec_refraction, idm_pulse, 64, 128)?;
    activate_window(g, sec_refraction, micro_dust, 64, 128)?;

    let sec_resonance = g.insert_node(
        "Resonance",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 17..24: Pad, Triplet Rain, Chimes, Cello, Pulse, Dust (all full)
    for nid in [
        pad_dyn,
        triplet_rain,
        cathedral_bells,
        cello_drone,
        idm_pulse,
        micro_dust,
    ] {
        activate(g, sec_resonance, nid)?;
    }

    let sec_stillness = g.insert_node(
        "Stillness",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 25..32: Pad (bars 25..31 -> 0..112), Cello (bars 25..30 -> 0..96),
    // Triplet Rain / Chimes / Pulse / Dust (bars 25..28 -> 0..64); bar 32 dissolves into reverb tail
    activate_window(g, sec_stillness, pad_dyn, 0, 112)?;
    activate_window(g, sec_stillness, cello_drone, 0, 96)?;
    activate_window(g, sec_stillness, triplet_rain, 0, 64)?;
    activate_window(g, sec_stillness, cathedral_bells, 0, 64)?;
    activate_window(g, sec_stillness, idm_pulse, 0, 64)?;
    activate_window(g, sec_stillness, micro_dust, 0, 64)?;

    g.connect_wire(
        (sec_nave, OutPort::Out),
        (sec_refraction, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )?;
    g.connect_wire(
        (sec_refraction, OutPort::Out),
        (sec_resonance, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )?;
    g.connect_wire(
        (sec_resonance, OutPort::Out),
        (sec_stillness, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )?;

    project.validate()?;
    Ok(project)
}

fn main() -> Result<()> {
    let root = workspace_root()?;
    let out_path = root.join("examples/glass-cathedral/project.json");
    let project = build_glass_cathedral()?;
    save_project(&out_path, &project)?;

    let reloaded = load_project(&out_path)?;
    ensure!(
        reloaded == project,
        "Glass Cathedral project.json round-trip mismatch"
    );

    let timeline = walk_score(&reloaded)?;
    ensure!(
        timeline.total_bars == 32 && timeline.total_steps == 512,
        "Expected 32 bars / 512 steps in Glass Cathedral, got {} bars / {} steps",
        timeline.total_bars,
        timeline.total_steps
    );
    let plan = compile_execution_plan(&reloaded, 48_000)?;
    let bytes = std::fs::metadata(&out_path)?.len();
    println!(
        "Wrote {} ({} bytes · {} nodes · {} wires · {} groups · {} bars / {} steps)",
        out_path.display(),
        bytes,
        reloaded.graph.nodes().len(),
        reloaded.graph.wires().len(),
        reloaded.graph.groups().len(),
        timeline.total_bars,
        timeline.total_steps,
    );

    if !std::env::args().any(|a| a == "--skip-render") {
        let mut library = SampleLibrary::from_roots(&[], Some(&out_path));
        let loaded = load_graph_samples(&reloaded, &mut library);
        loaded.ensure_ready()?;

        let sr = 48_000_u32;
        let (rep, frames) = render_graph_project_f32(&reloaded, loaded.bank, sr)?;
        ensure!(!frames.is_empty(), "Rendered zero frames");
        ensure!(
            frames.iter().all(|s| s[0].is_finite() && s[1].is_finite()),
            "Non-finite audio frame in Glass Cathedral"
        );
        let mut peak = 0.0_f64;
        let mut sq = 0.0_f64;
        for &[l, r] in &frames {
            let (lf, rf) = (f64::from(l), f64::from(r));
            peak = peak.max(lf.abs()).max(rf.abs());
            sq += 0.5 * (lf * lf + rf * rf);
        }
        let rms = (sq / frames.len() as f64).sqrt();
        let dc = rep.output.dc[0].abs().max(rep.output.dc[1].abs());
        let any_clipped = rep.channels.iter().any(|c| c.clipped);

        println!(
            "Glass Cathedral 48 kHz ({:.1}s, {} fr, PDC={} fr): peak={:+.2} dBFS ({:.4})  RMS={:+.2} dBFS  dc={:.6}  clipped={}",
            frames.len() as f64 / f64::from(sr),
            frames.len(),
            plan.master_pdc_frames,
            lin_to_db_f64(peak),
            peak,
            lin_to_db_f64(rms),
            dc,
            any_clipped,
        );
        ensure!(
            peak > 0.10 && peak < 1.0 && !any_clipped && dc < 0.005,
            "Glass Cathedral signal hygiene failed: peak={peak:.4}, clipped={any_clipped}, dc={dc:.6}"
        );
        ensure!(
            (-28.0..=-6.0).contains(&lin_to_db_f64(rms)),
            "Glass Cathedral RMS {:.2} dBFS outside [-28, -6] dBFS",
            lin_to_db_f64(rms)
        );
    }

    Ok(())
}
