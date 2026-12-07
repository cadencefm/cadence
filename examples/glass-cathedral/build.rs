//! Reproducible builder for Cadence's generative ambient / modal showcase: **"Glass Cathedral"**.
//!
//! 32 bars · 108 BPM · D Dorian (`4/4` + mixed-meter `5/4` `Resonance` bridge) on the Unified Musical Graph:
//! - True **cross-port modal synthesis**: a 7-step `Glass Pitch Canon` (`Every(3, Reverse)`) drives
//!   `Modal Harp.PitchCv` while an independent `Euclidean(5, 11)` stream drives `Modal Harp.TrigIn`,
//!   creating a 77-step evolving modal canon with zero-alloc `PortMask::{PitchOnly, TrigOnly}` routing
//! - `Cathedral Pad` (`GroupScope::Poly`, voice-led `ChordVoicing::Ninth` chords), `Crystal Chime`
//!   (`Arp(Random)` -> `TimeScale(3/2)` triplet rain), and `Warm Cello` (`Fold(38..50)` mono legato)
//! - 4 playable & section-pinned `Macro`s (`M1 Vault Bloom` .. `M4 Cello Depth`), `WireParam` send swells,
//!   polymetric `5/16` `Delay`, `5.8 s` `Vault Hall` `Reverb`, and `Master Limiter` (`-1.2 dBFS`).
//!
//! Run from the repository root:
//! ```bash
//! cargo run --release --example build-glass-cathedral
//! ```

use anyhow::{ensure, Context, Result};
use cadence_core::assets::load_graph_samples;
use cadence_core::dsp::{env::EnvMode, lin_to_db_f64};
use cadence_core::eval::{compile_execution_plan, walk_score};
use cadence_core::graph::{
    load_project, save_project, ActivationSpec, ArpMode, BusSpec, ChordVoicing, CombineMode,
    CurveClock, CurveDomain, CurvePoint, CurveSpec, EuclidSpec, GroupScope, InPort, MacroSpec,
    NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamId, ParamTarget, PitchSpec, Project,
    ProjectGraph, SafeTag, ScaleSpec, ScoreEdge, SectionDelta, SectionSpec, SegmentShape,
    TransformOp, TransposeMode, WireCurve, WirePayload, WIRE_PARAM_AMOUNT,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, EqPatch, LimiterPatch,
    ReverbPatch,
};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor, NoiseModule,
    PitchTracking, ResonatorMode, ResonatorModule, VcaModule, VcoModule, Waveform,
};
use cadence_core::sampler::SampleLibrary;
use cadence_engine::audio::render_graph_project_f32;
use std::collections::BTreeSet;
use std::path::PathBuf;

const FILTER_CUTOFF: ParamId = ParamId(1);
const VCO_LEVEL: ParamId = ParamId(5);
const RESONATOR_DECAY: ParamId = ParamId(6);
const RESONATOR_BRIGHT: ParamId = ParamId(7);
const DELAY_FEEDBACK: ParamId = ParamId(2);
const REVERB_DAMPING: ParamId = ParamId(2);
const EQ_LOW: ParamId = ParamId(1);
const EQ_HIGH: ParamId = ParamId(5);
const MACRO_VAL: ParamId = MacroSpec::PARAM_VALUE;

fn workspace_root() -> Result<PathBuf> {
    let m = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if m.join("examples").is_dir() {
        Ok(m)
    } else {
        Ok(std::env::current_dir()?)
    }
}

fn deg_span(step: u16, deg: i8, oct: i8, chord: ChordVoicing, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(
        step,
        PitchSpec::Degree {
            degree: deg,
            accidental: 0,
            octave: oct,
            chord,
        },
    )
    .with_velocity(vel)
    .with_gate_steps(gate)
}

fn connect_audio(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::AudioIn),
        WirePayload::signal_default(),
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

fn suppress(g: &mut ProjectGraph, sec: NodeId, target: NodeId) -> Result<()> {
    g.connect_wire(
        (sec, OutPort::Activate),
        (target, InPort::ScoreActivate),
        WirePayload::activate(ActivationSpec::suppressed()),
    )?;
    Ok(())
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
    // 1. Studio Master Chain & Spatial Returns (`Tap 5/16` & `Vault Hall 5.8s`)
    // -------------------------------------------------------------------------
    let master_tape = g.insert_node(
        "Tape Warmth",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.10,
            asymmetry: 0.04,
            tone_hz: 15_000.0,
            output_db: 0.0,
            mix: 0.55,
        }),
    )?;
    let master_comp = g.insert_node(
        "Cathedral Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -18.0,
            ratio: 1.8,
            attack_ms: 28.0,
            release_ms: 240.0,
            makeup_db: 1.2,
            mix: 0.65,
        }),
    )?;
    let master_eq = g.insert_node(
        "Master Silk EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 26.0,
            low_db: 1.0,
            mid_db: -0.8,
            mid_hz: 3_100.0,
            mid_q: 1.1,
            high_db: 1.0,
        }),
    )?;
    let master_lim = g.insert_node(
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -1.2,
            input_drive_db: 1.5,
            release_ms: 90.0,
            mix: 1.0,
        }),
    )?;
    connect_audio(g, master_tape, master_comp)?;
    connect_audio(g, master_comp, master_eq)?;
    connect_audio(g, master_eq, master_lim)?;
    connect_audio(g, master_lim, master_bus)?;

    let mut tap_spec = BusSpec::aux_return();
    tap_spec.gain = 0.54;
    let tap_bus = g.insert_node("Tap 5/16", NodeBody::Bus(tap_spec))?;
    let tap_delay = g.insert_node(
        "Polymetric Delay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 5.0,
            feedback: 0.44,
            mix: 1.0,
        }),
    )?;
    let tap_eq = g.insert_node(
        "Tap HPF",
        NodeBody::Eq(EqPatch {
            hpf_hz: 260.0,
            low_db: -2.0,
            mid_db: -1.0,
            mid_hz: 3_200.0,
            mid_q: 1.0,
            high_db: -1.5,
        }),
    )?;
    g.attach_bus_insert(tap_bus, tap_delay, None)?;
    g.attach_bus_insert(tap_bus, tap_eq, None)?;
    connect_audio(g, tap_bus, master_tape)?;

    let mut hall_spec = BusSpec::aux_return();
    hall_spec.gain = 0.66;
    let hall_bus = g.insert_node("Cathedral", NodeBody::Bus(hall_spec))?;
    let vault_verb = g.insert_node(
        "Vault Verb",
        NodeBody::Reverb(ReverbPatch {
            size: 0.88,
            decay_seconds: 5.8,
            damping_hz: 3_400.0,
            predelay_ms: 28.0,
            width: 0.96,
            mix: 1.0,
        }),
    )?;
    let hall_eq = g.insert_node(
        "Vault Clean HPF",
        NodeBody::Eq(EqPatch {
            hpf_hz: 185.0,
            low_db: -2.0,
            mid_db: 0.0,
            mid_hz: 900.0,
            mid_q: 0.8,
            high_db: 0.8,
        }),
    )?;
    g.attach_bus_insert(hall_bus, vault_verb, None)?;
    g.attach_bus_insert(hall_bus, hall_eq, None)?;
    connect_audio(g, hall_bus, master_tape)?;

    // -------------------------------------------------------------------------
    // 2. Synthesis Rigs: Cross-Port Modal Harp + Cathedral Pad + Chime + Cello
    // -------------------------------------------------------------------------
    // Standalone continuous cross-port Modal Harp (`PitchCv` != `TrigIn`!)
    let modal_harp = g.insert_node(
        "Modal Glass Harp",
        NodeBody::Resonator(ResonatorModule {
            mode: ResonatorMode::Bar,
            pitch_tracking: PitchTracking::Chromatic,
            tune_semitones: 12.0,
            fine_cents: 0.0,
            fixed_hz: 440.0,
            structure: 0.38,
            decay_ms: 1_550.0,
            brightness: 0.68,
            position: 0.34,
            mix: 1.0,
        }),
    )?;
    let harp_vca = g.insert_node(
        "Harp Trim",
        NodeBody::Vca(VcaModule {
            gain: 0.56,
            bias: 0.0,
        }),
    )?;
    let glass_eq = g.insert_node(
        "Glass Silk EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 140.0,
            low_db: 0.0,
            mid_db: -1.2,
            mid_hz: 2_800.0,
            mid_q: 1.0,
            high_db: 0.5,
        }),
    )?;
    connect_audio(g, modal_harp, harp_vca)?;
    connect_audio(g, harp_vca, glass_eq)?;
    connect_audio(g, glass_eq, master_tape)?;
    let harp_tap_send = g.connect_wire(
        (harp_vca, OutPort::Out),
        (tap_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.42,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    let harp_hall_send = g.connect_wire(
        (harp_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.46,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    // Cathedral Pad (`GroupScope::Poly`, 8 voices)
    let pad_saw = g.insert_node(
        "Pad Saw",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -8.0,
            level: 0.40,
            unison_voices: 3,
            unison_detune_cents: 14.0,
            unison_width: 0.85,
            ..VcoModule::default()
        }),
    )?;
    let pad_tri = g.insert_node(
        "Pad Triangle",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            fine_cents: 8.0,
            level: 0.45,
            unison_voices: 2,
            unison_detune_cents: 9.0,
            unison_width: 0.75,
            ..VcoModule::default()
        }),
    )?;
    let pad_air = g.insert_node(
        "Pad Breath",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 3_400.0,
            lowpass_hz: 18_000.0,
            level: 0.02,
        }),
    )?;
    let pad_flt = g.insert_node(
        "Pad Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 1_250.0,
            resonance: 0.18,
            drive: 0.05,
            key_tracking: 0.35,
            ..FilterModule::default()
        }),
    )?;
    let pad_env = g.insert_node(
        "Pad Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 420.0,
            decay_ms: 1_300.0,
            sustain: 0.76,
            release_ms: 1_800.0,
            ..EnvModule::default()
        }),
    )?;
    let pad_lfo = g.insert_node(
        "Pad Drift LFO",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 0.14,
            retrigger: false,
            ..LfoModule::default()
        }),
    )?;
    let pad_vca = g.insert_node(
        "Pad VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.44,
            bias: 0.0,
        }),
    )?;
    for src in [pad_saw, pad_tri, pad_air] {
        connect_audio(g, src, pad_flt)?;
    }
    connect_audio(g, pad_flt, pad_vca)?;
    g.connect_wire(
        (pad_env, OutPort::Out),
        (pad_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (pad_lfo, OutPort::Out),
        (pad_flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.22,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    let pad_grp = g.create_group(
        "Cathedral Pad",
        GroupScope::Poly {
            voices: 8,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            pad_saw, pad_tri, pad_air, pad_flt, pad_env, pad_lfo, pad_vca,
        ]),
    )?;
    g.group_mut(pad_grp).unwrap().folded = true;
    let _ = g.pin_group_macro(pad_grp, Some(SafeTag::C), "Cutoff", pad_flt, FILTER_CUTOFF);

    let pad_chorus = g.insert_node(
        "Pad Ensemble Chorus",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 0.28,
            depth: 0.52,
            width: 0.94,
            mix: 0.44,
        }),
    )?;
    connect_audio(g, pad_vca, pad_chorus)?;
    connect_audio(g, pad_chorus, master_tape)?;
    let pad_hall_send = g.connect_wire(
        (pad_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.54,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    // Crystal Chime (`GroupScope::Poly`, 6 voices)
    let chime_a = g.insert_node(
        "Chime Sine",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.72,
            ..VcoModule::default()
        }),
    )?;
    let chime_b = g.insert_node(
        "Chime Overtone",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            tune_semitones: 12.0,
            fine_cents: -4.0,
            level: 0.26,
            ..VcoModule::default()
        }),
    )?;
    let chime_flt = g.insert_node(
        "Chime Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_600.0,
            resonance: 0.14,
            key_tracking: 0.45,
            ..FilterModule::default()
        }),
    )?;
    let chime_env = g.insert_node(
        "Chime Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 520.0,
            sustain: 0.0,
            release_ms: 380.0,
            ..EnvModule::default()
        }),
    )?;
    let chime_vca = g.insert_node(
        "Chime VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.36,
            bias: 0.0,
        }),
    )?;
    connect_audio(g, chime_a, chime_flt)?;
    connect_audio(g, chime_b, chime_flt)?;
    connect_audio(g, chime_flt, chime_vca)?;
    g.connect_wire(
        (chime_env, OutPort::Out),
        (chime_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    let chime_grp = g.create_group(
        "Crystal Chime",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([chime_a, chime_b, chime_flt, chime_env, chime_vca]),
    )?;
    g.group_mut(chime_grp).unwrap().folded = true;
    let _ = g.pin_group_macro(
        chime_grp,
        Some(SafeTag::C),
        "Cutoff",
        chime_flt,
        FILTER_CUTOFF,
    );

    let chime_eq = g.insert_node(
        "Chime Silk EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 220.0,
            low_db: -1.5,
            mid_db: -0.8,
            mid_hz: 3_400.0,
            mid_q: 1.0,
            high_db: 0.6,
        }),
    )?;
    connect_audio(g, chime_vca, chime_eq)?;
    connect_audio(g, chime_eq, master_tape)?;
    let chime_hall_send = g.connect_wire(
        (chime_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.52,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (chime_vca, OutPort::Out),
        (tap_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.38,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    // Warm Cello (`GroupScope::Poly`, mono legato)
    let cello_saw = g.insert_node(
        "Cello Bow Saw",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.52,
            unison_voices: 2,
            unison_detune_cents: 7.0,
            unison_width: 0.35,
            ..VcoModule::default()
        }),
    )?;
    let cello_sub = g.insert_node(
        "Cello Sub Sine",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: -12.0,
            level: 0.42,
            ..VcoModule::default()
        }),
    )?;
    let cello_flt = g.insert_node(
        "Cello Body LP",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 620.0,
            resonance: 0.16,
            drive: 0.12,
            key_tracking: 0.30,
            ..FilterModule::default()
        }),
    )?;
    let cello_env = g.insert_node(
        "Cello Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 190.0,
            decay_ms: 850.0,
            sustain: 0.82,
            release_ms: 620.0,
            ..EnvModule::default()
        }),
    )?;
    let cello_vca = g.insert_node(
        "Cello VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.50,
            bias: 0.0,
        }),
    )?;
    connect_audio(g, cello_saw, cello_flt)?;
    connect_audio(g, cello_sub, cello_flt)?;
    connect_audio(g, cello_flt, cello_vca)?;
    g.connect_wire(
        (cello_env, OutPort::Out),
        (cello_vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    let cello_grp = g.create_group(
        "Warm Cello",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 85.0,
        },
        BTreeSet::from([cello_saw, cello_sub, cello_flt, cello_env, cello_vca]),
    )?;
    g.group_mut(cello_grp).unwrap().folded = true;
    let _ = g.pin_group_macro(
        cello_grp,
        Some(SafeTag::C),
        "Cutoff",
        cello_flt,
        FILTER_CUTOFF,
    );

    let cello_eq = g.insert_node(
        "Cello Warm EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 32.0,
            low_db: 1.5,
            mid_db: -1.0,
            mid_hz: 380.0,
            mid_q: 1.1,
            high_db: -2.0,
        }),
    )?;
    connect_audio(g, cello_vca, cello_eq)?;
    connect_audio(g, cello_eq, master_tape)?;

    // -------------------------------------------------------------------------
    // 3. Generative Patterns & Cross-Port Wiring
    // -------------------------------------------------------------------------
    // D-Dorian 4-bar harmony: Dm9 (0) -> G13 (+3) -> Cmaj9 (-1) -> Am7 (+4)
    let harmony = g.insert_node(
        "Cathedral Harmony",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Section,
            domain: CurveDomain::Degrees,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 16.0,
                    value: 3.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 32.0,
                    value: -1.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 48.0,
                    value: 4.0,
                    shape: SegmentShape::Hold,
                },
            ],
            ..CurveSpec::default()
        }),
    )?;

    // Cross-Port Stream A -> `Modal Glass Harp.PitchCv`: 7-step D-Dorian motif tiled cleanly
    // across 7 bars (112 steps in 4/4, 140 steps in 5/4) with `Every(3, Reverse)`!
    const CANON_MOTIF: [(i8, i8, f32); 7] = [
        (1, 0, 0.85),
        (5, 0, 0.80),
        (6, 0, 0.78),
        (8, 0, 0.86),
        (3, 1, 0.82),
        (9, 0, 0.78),
        (5, 0, 0.80),
    ];
    let canon_events: Vec<NoteSpan> = (0..140_u16)
        .map(|step| {
            let (deg, oct, vel) = CANON_MOTIF[(step as usize) % CANON_MOTIF.len()];
            deg_span(step, deg, oct, ChordVoicing::Single, vel, 1.0)
        })
        .collect();
    let canon_notes = g.insert_node(
        "Glass Pitch Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 7,
            events: canon_events,
            ..NotesSpec::default()
        }),
    )?;
    let canon_follow = g.insert_node(
        "Canon Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    g.connect_wire(
        (canon_notes, OutPort::Out),
        (canon_follow, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (harmony, OutPort::Out),
        (canon_follow, InPort::SideIn),
        WirePayload::signal_default(),
    )?;
    let glass_pitch_canon = g.insert_node(
        "Glass Pitch Canon",
        NodeBody::Transform(TransformOp::Every {
            period: 3,
            cycle_hit: 3,
            op: Box::new(TransformOp::Reverse),
        }),
    )?;
    g.connect_wire(
        (canon_follow, OutPort::Out),
        (glass_pitch_canon, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (glass_pitch_canon, OutPort::Out),
        (modal_harp, InPort::PitchCv),
        WirePayload::signal_default(),
    )?;

    // Cross-Port Stream B -> `Modal Glass Harp.TrigIn`: independent `Euclidean(5, 11)` strike stream!
    let modal_strikes = g.insert_node(
        "Modal Strike Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 5,
            steps: 11,
            rotate: 1,
            pitch: PitchSpec::Trigger,
            velocity: 0.82,
            accent: 0.18,
            gate: 0.65,
            ..EuclidSpec::default()
        }),
    )?;
    g.connect_wire(
        (modal_strikes, OutPort::Out),
        (modal_harp, InPort::TrigIn),
        WirePayload::signal_default(),
    )?;

    // Cathedral Pad chords (`ChordVoicing::Ninth` -> `Follow`)
    let pad_cell = g.insert_node(
        "Vault Ninth Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![deg_span(0, 1, 0, ChordVoicing::Ninth, 0.74, 15.6)],
            ..NotesSpec::default()
        }),
    )?;
    let pad_phrase = g.insert_node(
        "Vault Chords",
        NodeBody::Transform(TransformOp::Follow { voice_lead: true }),
    )?;
    g.connect_wire(
        (pad_cell, OutPort::Out),
        (pad_phrase, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (harmony, OutPort::Out),
        (pad_phrase, InPort::SideIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (pad_phrase, OutPort::Out),
        (pad_saw, InPort::PitchCv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (pad_phrase, OutPort::Out),
        (pad_env, InPort::TrigIn),
        WirePayload::signal_default(),
    )?;

    // Triplet Rain (`Pad Phrase -> Arp(Random) -> TimeScale(3/2) -> Transpose(+12)`) -> Crystal Chime
    let rain_arp = g.insert_node(
        "Rain Arp",
        NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::Random,
            rate_div: 1,
            octaves: 2,
            gate: 0.70,
        }),
    )?;
    g.connect_wire(
        (pad_phrase, OutPort::Out),
        (rain_arp, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    let rain_triplets = g.insert_node(
        "Rain Triplets",
        NodeBody::Transform(TransformOp::TimeScale { num: 3, den: 2 }),
    )?;
    g.connect_wire(
        (rain_arp, OutPort::Out),
        (rain_triplets, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    let triplet_rain = g.insert_node(
        "Triplet Rain",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    )?;
    g.connect_wire(
        (rain_triplets, OutPort::Out),
        (triplet_rain, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (triplet_rain, OutPort::Out),
        (chime_a, InPort::PitchCv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (triplet_rain, OutPort::Out),
        (chime_env, InPort::TrigIn),
        WirePayload::signal_default(),
    )?;

    // Cathedral Bells (delicate sub-step celesta flourishes) -> Crystal Chime
    let mut cb1 = deg_span(2, 5, 1, ChordVoicing::Single, 0.76, 3.0);
    cb1.start_tick += 34;
    let cb2 = deg_span(10, 8, 1, ChordVoicing::Fifth, 0.72, 4.0);
    let mut cb3 = deg_span(22, 6, 1, ChordVoicing::Single, 0.78, 3.0);
    cb3.start_tick -= 29;
    let cathedral_bells = g.insert_node(
        "Cathedral Bells",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![cb1, cb2, cb3],
            ..NotesSpec::default()
        }),
    )?;
    g.connect_wire(
        (cathedral_bells, OutPort::Out),
        (chime_a, InPort::PitchCv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (cathedral_bells, OutPort::Out),
        (chime_env, InPort::TrigIn),
        WirePayload::signal_default(),
    )?;

    // Warm Cello Drone (`Follow -> Fold(38..50)`)
    let cello_cell = g.insert_node(
        "Cello Root",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                deg_span(0, 1, -1, ChordVoicing::Single, 0.82, 11.5),
                deg_span(12, 5, -1, ChordVoicing::Single, 0.76, 4.2),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let cello_follow = g.insert_node(
        "Cello Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    g.connect_wire(
        (cello_cell, OutPort::Out),
        (cello_follow, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (harmony, OutPort::Out),
        (cello_follow, InPort::SideIn),
        WirePayload::signal_default(),
    )?;
    let cello_drone = g.insert_node(
        "Cello Drone",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 38,
            high_midi: 50,
        }),
    )?;
    g.connect_wire(
        (cello_follow, OutPort::Out),
        (cello_drone, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (cello_drone, OutPort::Out),
        (cello_saw, InPort::PitchCv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (cello_drone, OutPort::Out),
        (cello_env, InPort::TrigIn),
        WirePayload::signal_default(),
    )?;

    // Tap Send Swell Curve (`Curve -> harp_tap_send WireParam`)
    let tap_swell = g.insert_node(
        "Glass Tap Swell",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.15,
                    shape: SegmentShape::Smooth,
                },
                CurvePoint {
                    step_pos: 28.0,
                    value: 0.85,
                    shape: SegmentShape::Smooth,
                },
                CurvePoint {
                    step_pos: 56.0,
                    value: 0.30,
                    shape: SegmentShape::Smooth,
                },
            ],
            ..CurveSpec::default()
        }),
    )?;
    g.connect_wire(
        (tap_swell, OutPort::Out),
        (
            tap_bus,
            InPort::WireParam {
                wire: harp_tap_send,
                param: WIRE_PARAM_AMOUNT,
            },
        ),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.12,
            range: Some((0.55, 0.88)),
            curve: WireCurve::SCurve,
        },
    )?;

    // -------------------------------------------------------------------------
    // 4. Four Playable Ambient Macros (`M1..M4`)
    // -------------------------------------------------------------------------
    let m1_bloom = g.insert_node(
        "M1 Vault Bloom",
        NodeBody::Macro(MacroSpec {
            value: 0.45,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m1_bloom, OutPort::Out),
        (pad_flt, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.32,
            range: Some((0.35, 0.88)),
            curve: WireCurve::SCurve,
        },
    )?;
    g.connect_wire(
        (m1_bloom, OutPort::Out),
        (vault_verb, InPort::Param(REVERB_DAMPING)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.24,
            range: Some((0.30, 0.80)),
            curve: WireCurve::Linear,
        },
    )?;
    for send_w in [pad_hall_send, harp_hall_send, chime_hall_send] {
        g.connect_wire(
            (m1_bloom, OutPort::Out),
            (
                hall_bus,
                InPort::WireParam {
                    wire: send_w,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.12,
                range: Some((0.55, 0.92)),
                curve: WireCurve::Linear,
            },
        )?;
    }

    let m2_shimmer = g.insert_node(
        "M2 Glass Shimmer",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m2_shimmer, OutPort::Out),
        (modal_harp, InPort::Param(RESONATOR_BRIGHT)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.26,
            range: Some((0.35, 0.92)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m2_shimmer, OutPort::Out),
        (modal_harp, InPort::Param(RESONATOR_DECAY)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.20,
            range: Some((0.40, 0.88)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m2_shimmer, OutPort::Out),
        (chime_flt, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.28,
            range: Some((0.40, 0.90)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m2_shimmer, OutPort::Out),
        (glass_eq, InPort::Param(EQ_HIGH)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.20,
            range: Some((0.35, 0.72)),
            curve: WireCurve::Linear,
        },
    )?;

    let m3_orbit = g.insert_node(
        "M3 Echo Orbit",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m3_orbit, OutPort::Out),
        (tap_delay, InPort::Param(DELAY_FEEDBACK)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.28,
            range: Some((0.25, 0.82)),
            curve: WireCurve::Linear,
        },
    )?;

    let m4_cello = g.insert_node(
        "M4 Cello Depth",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m4_cello, OutPort::Out),
        (cello_flt, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.25,
            range: Some((0.25, 0.75)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m4_cello, OutPort::Out),
        (cello_sub, InPort::Param(VCO_LEVEL)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.24,
            range: Some((0.20, 0.75)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m4_cello, OutPort::Out),
        (cello_eq, InPort::Param(EQ_LOW)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.18,
            range: Some((0.45, 0.78)),
            curve: WireCurve::Linear,
        },
    )?;

    // -------------------------------------------------------------------------
    // 5. Score Roadmap: 4 Sections × 8 Bars (including 5/4 Mixed-Meter Bridge!)
    // -------------------------------------------------------------------------
    let sec_nave = project.start_section;
    g.node_mut(sec_nave).unwrap().name = "Nave".into();
    g.node_mut(sec_nave).unwrap().body = NodeBody::Section(SectionSpec {
        bars: 8,
        deltas: vec![SectionDelta::pin(
            ParamTarget::node(m1_bloom, MACRO_VAL),
            0.30,
        )],
        ..SectionSpec::default()
    });
    g.connect_wire(
        (harmony, OutPort::Out),
        (sec_nave, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [
        pad_phrase,
        cello_drone,
        glass_pitch_canon,
        modal_strikes,
        tap_swell,
    ] {
        activate(g, sec_nave, gen_nid)?;
    }

    let sec_refraction = g.insert_node(
        "Refraction",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_nave),
            deltas: vec![SectionDelta::pin(
                ParamTarget::node(m1_bloom, MACRO_VAL),
                0.58,
            )],
            ..SectionSpec::default()
        }),
    )?;
    activate(g, sec_refraction, cathedral_bells)?;

    // Mixed-meter 5/4 climax section (`TimeSignature { numerator: 5, denominator: 4 }`)!
    let sec_resonance = g.insert_node(
        "Resonance",
        NodeBody::Section(SectionSpec {
            bars: 8,
            time_signature: Some(TimeSignature {
                numerator: 5,
                denominator: 4,
            }),
            base_section: Some(sec_refraction),
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_bloom, MACRO_VAL), 0.84),
                SectionDelta::pin(ParamTarget::node(m2_shimmer, MACRO_VAL), 0.72),
            ],
            ..SectionSpec::default()
        }),
    )?;
    activate(g, sec_resonance, triplet_rain)?;

    let sec_stillness = g.insert_node(
        "Stillness",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_nave),
            deltas: vec![SectionDelta::pin(
                ParamTarget::node(m1_bloom, MACRO_VAL),
                0.36,
            )],
            ..SectionSpec::default()
        }),
    )?;
    suppress(g, sec_stillness, modal_strikes)?;
    activate(g, sec_stillness, cathedral_bells)?;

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
            "Glass Cathedral 48 kHz ({:.1}s, PDC={} fr): peak={:+.2} dBFS ({:.4})  RMS={:+.2} dBFS  dc={:.6}  clipped={}",
            frames.len() as f64 / f64::from(sr),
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
