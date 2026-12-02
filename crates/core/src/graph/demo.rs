//! Canonical 100% synthetic open-graph demonstration project exercising every core
//! architectural capability of Cadence without external or private sample assets.

use crate::graph::{
    ArpMode, BusSpec, ChordVoicing, CombineMode, CurveClock, CurveDomain, CurvePoint, CurveSpec,
    EuclidSpec, EventRoute, GroupScope, InPort, MacroSpec, NodeBody, NoteSpan, NotesSpec, OutPort,
    ParamId, ParamTarget, PitchSpec, Project, ScaleSpec, ScoreEdge, SectionDelta, SectionSpec,
    SegmentShape, SplitSpec, TransformOp, TransposeMode, WireCurve, WirePayload,
};
use crate::mixer::{CompressorPatch, ReverbPatch};
use crate::music::{EndRule, TimeSignature};
use crate::rack::{
    DriveMode, DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor,
    NoiseModule, ResonatorModule, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;

/// Build the canonical deterministic 100% synthetic open-graph project:
/// - `NodeBody::Split` 1:1 drum kit with cross-choke (`choke_group = 1`) + per-zone FX (`Drive`)
/// - `GroupScope::Poly` polyphonic modular synth (`Vco -> Filter -> Vca -> Synth Bus`) with
///   `Env`/`Lfo`, `TransformOp::{Arp, Transpose}`, and per-hit `NoteSpan.locks`
/// - Cross-port modal rig (`Noise -> Resonator` driven independently on `PitchCv` + `TrigIn`,
///   feeding a `BusRole::Return` `Reverb`)
/// - Multi-section `Score` graph with 5-dimension `Section Δ` inheritance
///   (`Intro -> Groove (LoopBack) -> Bridge (VoltaPass + BPM/Key/pin/mute Δ) -> Outro`)
/// - Project `Macro` fan-out (`Macro -> Filter.Cutoff` & `Reverb.Mix`) and
///   `BusRole::{Group, Return, Master}` console routing with kick-to-synth sidechain ducking.
pub fn canonical_open_graph_project() -> Project {
    let mut project = Project::new("Canonical Open-Graph Studio");
    project.meta.bpm = 122.0;
    project.meta.time_signature = TimeSignature::COMMON;
    project.meta.scale = ScaleSpec::minor(60);
    project.meta.swing = 0.08;
    project.meta.end_rule = EndRule::Stop;

    let intro = project.start_section;
    let master = project
        .graph
        .master_bus_id()
        .expect("new project contains Master bus");
    if let Some(NodeBody::Bus(mb)) = project.graph.node_mut(master).map(|n| &mut n.body) {
        mb.gain = 0.72;
    }
    if let Some(sec_node) = project.graph.node_mut(intro) {
        sec_node.name = "Intro".into();
        if let NodeBody::Section(sec) = &mut sec_node.body {
            sec.bars = 1;
        }
    }

    let g = &mut project.graph;

    // -------------------------------------------------------------------------
    // 1. Console Buses (`Group`, `Return`, `Master`)
    // -------------------------------------------------------------------------
    let drums_bus = g
        .insert_node(
            "Drums Bus",
            NodeBody::Bus(BusSpec {
                gain: 0.78,
                ..BusSpec::group()
            }),
        )
        .expect("insert drums bus");
    let synth_bus = g
        .insert_node(
            "Synth Bus",
            NodeBody::Bus(BusSpec {
                gain: 0.62,
                ..BusSpec::group()
            }),
        )
        .expect("insert synth bus");
    let modal_bus = g
        .insert_node(
            "Modal Bus",
            NodeBody::Bus(BusSpec {
                gain: 0.58,
                ..BusSpec::group()
            }),
        )
        .expect("insert modal bus");
    let hall_return = g
        .insert_node(
            "Hall Return",
            NodeBody::Bus(BusSpec {
                gain: 0.48,
                ..BusSpec::aux_return()
            }),
        )
        .expect("insert return bus");
    let hall_reverb = g
        .insert_node(
            "Hall Reverb",
            NodeBody::Reverb(ReverbPatch {
                mix: 0.85,
                decay_seconds: 2.2,
                ..ReverbPatch::default()
            }),
        )
        .expect("insert hall reverb");
    let synth_comp = g
        .insert_node(
            "Synth Duck",
            NodeBody::Compressor(CompressorPatch {
                threshold_db: -14.0,
                ratio: 4.0,
                release_ms: 140.0,
                ..CompressorPatch::default()
            }),
        )
        .expect("insert synth comp");

    g.connect_wire(
        (drums_bus, OutPort::Out),
        (master, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("drums -> master");
    g.connect_wire(
        (synth_bus, OutPort::Out),
        (synth_comp, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("synth bus -> comp");
    g.connect_wire(
        (synth_comp, OutPort::Out),
        (master, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("comp -> master");
    g.connect_wire(
        (modal_bus, OutPort::Out),
        (master, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("modal -> master");
    g.connect_wire(
        (modal_bus, OutPort::Out),
        (hall_return, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.35,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("modal send -> return");
    g.connect_wire(
        (hall_return, OutPort::Out),
        (hall_reverb, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("return -> reverb");
    g.connect_wire(
        (hall_reverb, OutPort::Out),
        (master, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("reverb -> master");

    // -------------------------------------------------------------------------
    // 2. `NodeBody::Split` 1:1 Drum Kit + Cross-Choke (Group 1) + Per-Zone FX
    // -------------------------------------------------------------------------
    let kit_pat = g
        .insert_node(
            "Kit Pattern",
            NodeBody::Notes(NotesSpec {
                length_steps: 16,
                step_div: 4,
                events: vec![
                    NoteSpan {
                        gate: 0.75,
                        velocity: 0.95,
                        ..NoteSpan::new(0, PitchSpec::Midi(36))
                    },
                    NoteSpan {
                        gate: 0.5,
                        velocity: 0.65,
                        ..NoteSpan::new(2, PitchSpec::Midi(42))
                    },
                    NoteSpan {
                        gate: 0.75,
                        velocity: 0.90,
                        ..NoteSpan::new(4, PitchSpec::Midi(38))
                    },
                    NoteSpan {
                        gate: 1.5,
                        velocity: 0.75,
                        ..NoteSpan::new(6, PitchSpec::Midi(46))
                    },
                    NoteSpan {
                        gate: 0.75,
                        velocity: 0.95,
                        ..NoteSpan::new(8, PitchSpec::Midi(36))
                    },
                    NoteSpan {
                        gate: 0.5,
                        velocity: 0.70,
                        ..NoteSpan::new(10, PitchSpec::Midi(42))
                    },
                    NoteSpan {
                        gate: 0.75,
                        velocity: 0.92,
                        ..NoteSpan::new(12, PitchSpec::Midi(38))
                    },
                    NoteSpan {
                        gate: 1.5,
                        velocity: 0.72,
                        ..NoteSpan::new(14, PitchSpec::Midi(46))
                    },
                ],
            }),
        )
        .expect("insert kit pattern");

    let kit_split = g
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .expect("insert kit split");
    g.connect_wire(
        (kit_pat, OutPort::Out),
        (kit_split, InPort::Events),
        WirePayload::events_default(),
    )
    .expect("kit pat -> split");

    // Kick pad (C1 = 36) with dedicated per-zone Drive FX
    let kick_vco = g
        .insert_node(
            "Kick Body",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                tune_semitones: -12.0,
                level: 0.9,
                ..VcoModule::default()
            }),
        )
        .expect("kick vco");
    let kick_env = g
        .insert_node(
            "Kick Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 140.0,
                sustain: 0.0,
                release_ms: 40.0,
                ..EnvModule::default()
            }),
        )
        .expect("kick env");
    let kick_vca = g
        .insert_node("Kick VCA", NodeBody::Vca(VcaModule::default()))
        .expect("kick vca");
    let kick_drive = g
        .insert_node(
            "Kick Drive",
            NodeBody::Drive(DriveModule {
                mode: DriveMode::Tape,
                drive: 0.45,
                mix: 0.65,
                ..DriveModule::default()
            }),
        )
        .expect("kick drive");

    g.connect_wire(
        (kit_split, OutPort::Out),
        (kick_vco, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(36).with_root_override(Some(36))),
    )
    .expect("split -> kick");
    g.connect_wire(
        (kit_split, OutPort::Out),
        (synth_comp, InPort::SidechainTrig),
        WirePayload::Events(EventRoute::single_pad(36)),
    )
    .expect("split kick -> synth comp sidechain");
    g.connect_wire(
        (kick_vco, OutPort::Out),
        (kick_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("kick vco -> vca");
    g.connect_wire(
        (kick_env, OutPort::Out),
        (kick_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("kick env -> vca");
    g.connect_wire(
        (kick_vca, OutPort::Out),
        (kick_drive, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("kick vca -> drive");
    g.connect_wire(
        (kick_drive, OutPort::Out),
        (drums_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("kick drive -> drums bus");

    // Snare pad (D1 = 38)
    let sn_noise = g
        .insert_node(
            "Snare Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                level: 0.75,
                ..NoiseModule::default()
            }),
        )
        .expect("snare noise");
    let sn_flt = g
        .insert_node(
            "Snare Band",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::BandPass,
                cutoff_hz: 1_800.0,
                resonance: 0.25,
                ..FilterModule::default()
            }),
        )
        .expect("snare flt");
    let sn_env = g
        .insert_node(
            "Snare Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 130.0,
                sustain: 0.0,
                release_ms: 35.0,
                ..EnvModule::default()
            }),
        )
        .expect("snare env");
    let sn_vca = g
        .insert_node("Snare VCA", NodeBody::Vca(VcaModule::default()))
        .expect("snare vca");
    g.connect_wire(
        (kit_split, OutPort::Out),
        (sn_noise, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(38)),
    )
    .expect("split -> snare");
    g.connect_wire(
        (sn_noise, OutPort::Out),
        (sn_flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("sn noise -> flt");
    g.connect_wire(
        (sn_flt, OutPort::Out),
        (sn_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("sn flt -> vca");
    g.connect_wire(
        (sn_env, OutPort::Out),
        (sn_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("sn env -> vca");
    g.connect_wire(
        (sn_vca, OutPort::Out),
        (drums_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("sn vca -> drums bus");

    // Closed Hat (F#1 = 42, choke group 1) & Open Hat (A#1 = 46, choke group 1)
    let ch_noise = g
        .insert_node(
            "CH Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                level: 0.5,
                ..NoiseModule::default()
            }),
        )
        .expect("ch noise");
    let ch_flt = g
        .insert_node(
            "CH HPF",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::HighPass,
                cutoff_hz: 6_800.0,
                resonance: 0.15,
                ..FilterModule::default()
            }),
        )
        .expect("ch flt");
    let ch_env = g
        .insert_node(
            "CH Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 42.0,
                sustain: 0.0,
                release_ms: 15.0,
                ..EnvModule::default()
            }),
        )
        .expect("ch env");
    let ch_vca = g
        .insert_node("CH VCA", NodeBody::Vca(VcaModule::default()))
        .expect("ch vca");
    g.connect_wire(
        (kit_split, OutPort::Out),
        (ch_noise, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(42).with_choke_group(Some(1))),
    )
    .expect("split -> ch");
    g.connect_wire(
        (ch_noise, OutPort::Out),
        (ch_flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("ch noise -> flt");
    g.connect_wire(
        (ch_flt, OutPort::Out),
        (ch_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("ch flt -> vca");
    g.connect_wire(
        (ch_env, OutPort::Out),
        (ch_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("ch env -> vca");
    g.connect_wire(
        (ch_vca, OutPort::Out),
        (drums_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("ch vca -> drums bus");

    let oh_noise = g
        .insert_node(
            "OH Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                level: 0.45,
                ..NoiseModule::default()
            }),
        )
        .expect("oh noise");
    let oh_flt = g
        .insert_node(
            "OH HPF",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::HighPass,
                cutoff_hz: 6_000.0,
                resonance: 0.2,
                ..FilterModule::default()
            }),
        )
        .expect("oh flt");
    let oh_env = g
        .insert_node(
            "OH Env",
            NodeBody::Env(EnvModule {
                attack_ms: 2.0,
                decay_ms: 320.0,
                sustain: 0.0,
                release_ms: 60.0,
                ..EnvModule::default()
            }),
        )
        .expect("oh env");
    let oh_vca = g
        .insert_node("OH VCA", NodeBody::Vca(VcaModule::default()))
        .expect("oh vca");
    g.connect_wire(
        (kit_split, OutPort::Out),
        (oh_noise, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(46).with_choke_group(Some(1))),
    )
    .expect("split -> oh");
    g.connect_wire(
        (oh_noise, OutPort::Out),
        (oh_flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("oh noise -> flt");
    g.connect_wire(
        (oh_flt, OutPort::Out),
        (oh_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("oh flt -> vca");
    g.connect_wire(
        (oh_env, OutPort::Out),
        (oh_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("oh env -> vca");
    g.connect_wire(
        (oh_vca, OutPort::Out),
        (drums_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("oh vca -> drums bus");

    g.create_group(
        "Drum Kit",
        GroupScope::Visual,
        BTreeSet::from([
            kit_split, kick_vco, kick_env, kick_vca, kick_drive, sn_noise, sn_flt, sn_env, sn_vca,
            ch_noise, ch_flt, ch_env, ch_vca, oh_noise, oh_flt, oh_env, oh_vca, drums_bus,
        ]),
    )
    .expect("wrap visual drum kit group");

    // -------------------------------------------------------------------------
    // 3. `GroupScope::Poly` Polyphonic Modular Synth + `Env`/`Lfo` + `TransformOp`
    // -------------------------------------------------------------------------
    let synth_vco = g
        .insert_node(
            "Poly VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 0.65,
                ..VcoModule::default()
            }),
        )
        .expect("poly vco");
    let synth_flt = g
        .insert_node(
            "Poly Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 1_400.0,
                resonance: 0.30,
                ..FilterModule::default()
            }),
        )
        .expect("poly flt");
    let synth_env = g
        .insert_node(
            "Poly Env",
            NodeBody::Env(EnvModule {
                attack_ms: 8.0,
                decay_ms: 220.0,
                sustain: 0.45,
                release_ms: 160.0,
                ..EnvModule::default()
            }),
        )
        .expect("poly env");
    let synth_lfo = g
        .insert_node(
            "Poly LFO",
            NodeBody::Lfo(LfoModule {
                shape: LfoShape::Sine,
                rate_hz: 3.5,
                sync: true,
                division_steps: 8.0,
                bipolar: true,
                retrigger: false,
            }),
        )
        .expect("poly lfo");
    let synth_vca = g
        .insert_node("Poly VCA", NodeBody::Vca(VcaModule::default()))
        .expect("poly vca");

    g.connect_wire(
        (synth_vco, OutPort::Out),
        (synth_flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vco -> flt");
    g.connect_wire(
        (synth_flt, OutPort::Out),
        (synth_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (synth_env, OutPort::Out),
        (synth_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");
    g.connect_wire(
        (synth_env, OutPort::Out),
        (synth_flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.40,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("env -> flt cv");
    g.connect_wire(
        (synth_lfo, OutPort::Out),
        (synth_flt, InPort::Param(ParamId(1))),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.14,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("lfo -> flt cutoff");
    g.connect_wire(
        (synth_vca, OutPort::Out),
        (synth_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vca -> synth bus");

    g.create_group(
        "Poly Synth",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([synth_vco, synth_flt, synth_env, synth_lfo, synth_vca]),
    )
    .expect("wrap poly synth group");

    let chord_pat = g
        .insert_node(
            "Chord Pattern",
            NodeBody::Notes(NotesSpec {
                length_steps: 16,
                step_div: 4,
                events: vec![
                    NoteSpan {
                        gate: 3.5,
                        velocity: 0.80,
                        locks: vec![(ParamTarget::node(synth_flt, ParamId(1)), 0.72)],
                        ..NoteSpan::new(
                            0,
                            PitchSpec::Degree {
                                degree: 1,
                                accidental: 0,
                                octave: 0,
                                chord: ChordVoicing::Triad,
                            },
                        )
                    },
                    NoteSpan {
                        gate: 3.5,
                        velocity: 0.78,
                        locks: vec![(ParamTarget::node(synth_flt, ParamId(1)), 0.55)],
                        ..NoteSpan::new(
                            8,
                            PitchSpec::Degree {
                                degree: 6,
                                accidental: 0,
                                octave: -1,
                                chord: ChordVoicing::Triad,
                            },
                        )
                    },
                ],
            }),
        )
        .expect("chord pat");
    let arp_tx = g
        .insert_node(
            "Chord Arp",
            NodeBody::Transform(TransformOp::Arp {
                mode: ArpMode::UpDown,
                rate_div: 2,
                octaves: 1,
                gate: 0.75,
            }),
        )
        .expect("arp tx");
    let tr_tx = g
        .insert_node(
            "Octave Shift",
            NodeBody::Transform(TransformOp::Transpose {
                amount: 0,
                mode: TransposeMode::Semitones,
            }),
        )
        .expect("transpose tx");
    g.connect_wire(
        (chord_pat, OutPort::Out),
        (arp_tx, InPort::MainIn),
        WirePayload::events_default(),
    )
    .expect("chords -> arp");
    g.connect_wire(
        (arp_tx, OutPort::Out),
        (tr_tx, InPort::MainIn),
        WirePayload::events_default(),
    )
    .expect("arp -> transpose");
    g.connect_wire(
        (tr_tx, OutPort::Out),
        (synth_vco, InPort::Events),
        WirePayload::events_default(),
    )
    .expect("transpose -> poly synth");

    // -------------------------------------------------------------------------
    // 4. Cross-Port Modal Rig (`Noise -> Resonator` with separate `PitchCv` + `TrigIn`)
    // -------------------------------------------------------------------------
    let modal_pitch = g
        .insert_node(
            "Modal Pitch",
            NodeBody::Notes(NotesSpec {
                length_steps: 16,
                step_div: 4,
                events: vec![
                    NoteSpan::new(0, PitchSpec::degree(1)),
                    NoteSpan::new(4, PitchSpec::degree(3)),
                    NoteSpan::new(8, PitchSpec::degree(5)),
                    NoteSpan::new(12, PitchSpec::degree(4)),
                ],
            }),
        )
        .expect("modal pitch");
    let modal_euclid = g
        .insert_node(
            "Modal Euclid",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 5,
                steps: 16,
                rotate: 1,
                pitch: PitchSpec::Trigger,
                velocity: 0.80,
                accent: 0.25,
                gate: 0.5,
            }),
        )
        .expect("modal euclid");
    let modal_exciter = g
        .insert_node(
            "Modal Exciter",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::Pink,
                level: 0.55,
                ..NoiseModule::default()
            }),
        )
        .expect("modal exciter");
    let modal_res = g
        .insert_node(
            "Modal Resonator",
            NodeBody::Resonator(ResonatorModule {
                decay_ms: 420.0,
                brightness: 0.65,
                mix: 1.0,
                ..ResonatorModule::default()
            }),
        )
        .expect("modal resonator");
    g.connect_wire(
        (modal_pitch, OutPort::Out),
        (modal_res, InPort::PitchCv),
        WirePayload::signal_default(),
    )
    .expect("modal pitch -> res PitchCv");
    g.connect_wire(
        (modal_euclid, OutPort::Out),
        (modal_res, InPort::TrigIn),
        WirePayload::signal_default(),
    )
    .expect("modal euclid -> res TrigIn");
    g.connect_wire(
        (modal_exciter, OutPort::Out),
        (modal_res, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("exciter -> res AudioIn");
    g.connect_wire(
        (modal_res, OutPort::Out),
        (modal_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("res -> modal bus");

    // -------------------------------------------------------------------------
    // 5. Project `Macro` Fan-Out + Automation `Curve`
    // -------------------------------------------------------------------------
    let tone_macro = g
        .insert_node(
            "Tone Macro",
            NodeBody::Macro(MacroSpec {
                value: 0.52,
                bipolar: false,
            }),
        )
        .expect("tone macro");
    let sweep_curve = g
        .insert_node(
            "Rise Curve",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.25,
                        shape: SegmentShape::Linear,
                    },
                    CurvePoint {
                        step_pos: 16.0,
                        value: 0.85,
                        shape: SegmentShape::Smooth,
                    },
                ],
            }),
        )
        .expect("sweep curve");
    g.connect_wire(
        (sweep_curve, OutPort::Out),
        (tone_macro, InPort::Param(MacroSpec::PARAM_VALUE)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.20,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("curve -> macro");
    g.connect_wire(
        (tone_macro, OutPort::Out),
        (synth_flt, InPort::Param(ParamId(1))),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.28,
            range: None,
            curve: WireCurve::SCurve,
        },
    )
    .expect("macro -> flt cutoff");
    g.connect_wire(
        (tone_macro, OutPort::Out),
        (hall_reverb, InPort::Param(ParamId(0))),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.15,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("macro -> reverb mix");

    // -------------------------------------------------------------------------
    // 6. Multi-Section `Score` Graph with 5-Dimension `Section Δ` Inheritance
    //    Intro -> Groove (LoopBack self-loop ×2) -> Bridge (VoltaPass 2 + Δ) -> Outro
    // -------------------------------------------------------------------------
    g.connect_wire(
        (intro, OutPort::Activate),
        (chord_pat, InPort::ScoreActivate),
        WirePayload::Activate,
    )
    .expect("intro activates chords");
    g.connect_wire(
        (intro, OutPort::Activate),
        (modal_pitch, InPort::ScoreActivate),
        WirePayload::Activate,
    )
    .expect("intro activates modal pitch");
    g.connect_wire(
        (intro, OutPort::Activate),
        (modal_euclid, InPort::ScoreActivate),
        WirePayload::Activate,
    )
    .expect("intro activates modal euclid");
    g.connect_wire(
        (intro, OutPort::Activate),
        (sweep_curve, InPort::ScoreActivate),
        WirePayload::Activate,
    )
    .expect("intro activates sweep curve");

    let groove = g
        .insert_node(
            "Groove",
            NodeBody::Section(SectionSpec {
                bars: 1,
                bpm: None,
                time_signature: None,
                scale: None,
                swing: None,
                base_section: Some(intro),
                deltas: vec![SectionDelta::activate(kit_pat)],
            }),
        )
        .expect("insert groove section");

    let bridge = g
        .insert_node(
            "Bridge",
            NodeBody::Section(SectionSpec {
                bars: 1,
                bpm: Some(128.0),
                time_signature: Some(TimeSignature {
                    numerator: 3,
                    denominator: 4,
                }),
                scale: Some(
                    ScaleSpec::from_named(62, "dorian").unwrap_or_else(|| ScaleSpec::major(62)),
                ),
                swing: Some(0.14),
                base_section: Some(groove),
                deltas: vec![
                    SectionDelta::pin(ParamTarget::node(tone_macro, MacroSpec::PARAM_VALUE), 0.85),
                    SectionDelta::mute_override(modal_euclid, true),
                ],
            }),
        )
        .expect("insert bridge section");

    let outro = g
        .insert_node(
            "Outro",
            NodeBody::Section(SectionSpec {
                bars: 1,
                bpm: None,
                time_signature: None,
                scale: None,
                swing: None,
                base_section: Some(intro),
                deltas: vec![SectionDelta::suppress(modal_euclid)],
            }),
        )
        .expect("insert outro section");

    g.connect_wire(
        (intro, OutPort::Out),
        (groove, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )
    .expect("intro -> groove");
    g.connect_wire(
        (groove, OutPort::Out),
        (groove, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::loop_back(1)),
    )
    .expect("groove self-loop");
    g.connect_wire(
        (groove, OutPort::Out),
        (bridge, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::volta(2)),
    )
    .expect("groove -> bridge on pass 2");
    g.connect_wire(
        (bridge, OutPort::Out),
        (outro, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )
    .expect("bridge -> outro");

    project
        .validate()
        .expect("canonical_open_graph_project must validate cleanly");
    project
}
