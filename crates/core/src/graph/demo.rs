//! Canonical 100% synthetic open-graph demonstration project exercising every core
//! architectural capability of Cadence without external or private sample assets.

use crate::graph::{
    ActivationSpec, ArpMode, BusSpec, ChordVoicing, CombineMode, CurveClock, CurveDomain,
    CurvePoint, CurveSpec, EuclidSpec, EventRoute, GroupScope, InPort, MacroSpec, NodeBody,
    NoteSpan, NotesSpec, OutPort, ParamTarget, PitchSpec, Project, ScaleSpec, ScoreEdge,
    SectionDelta, SectionSpec, SegmentShape, SplitSpec, TransformOp, TupletGroup, WireCurve,
    WirePayload, TICKS_PER_BEAT, TICKS_PER_STEP,
};
use crate::mixer::{CompressorPatch, ReverbPatch};
use crate::music::{EndRule, TimeSignature};
use crate::rack::{
    DriveMode, DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor,
    NoiseModule, ResonatorModule, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;

/// Half-note tick span in `960 PPQ` (`2 * TICKS_PER_BEAT = 1920`).
const HALF_NOTE_TICKS: u32 = TICKS_PER_BEAT * 2;
/// Quarter-note tick span in `960 PPQ` (`960`).
const QUARTER_NOTE_TICKS: u32 = TICKS_PER_BEAT;
/// Eighth-note tick span in `960 PPQ` (`480`).
const EIGHTH_NOTE_TICKS: u32 = TICKS_PER_BEAT / 2;
/// Quarter-note triplet step (`960 / 3 = 320` ticks, exact rational integer).
const TRIPLET_EIGHTH_TICKS: u32 = TICKS_PER_BEAT / 3;
/// Master headroom gain keeping all simultaneous layers cleanly unclipped (`<= 1.0`).
const DEMO_MASTER_GAIN: f32 = 0.62;
/// Section capo shift (+3 semitones) applied in the `Bridge Delta` section.
const BRIDGE_CAPO_SEMITONES: i8 = 3;

/// Build the canonical deterministic 100% synthetic open-graph project:
/// - Decoupled shared musical material (`Chord Harmony`, `Seed Motif`, `Chorus Hook`,
///   `Sub Rolling`, `Pocket Swing`, `Kit Groove`, `Euclid Hats`, `Motif Xform`, `Rise Curve`)
///   wired across four synthetic rigs (`Drum Kit`, `Poly Synth`, `Sub Bass`, `Modal Resonator`)
/// - Exact rational `960 PPQ` polyphonic chords, triplets (`320t`), ties, ratchets, and `locks`
/// - Nonlinear 6-section roadmap unrolling to 9 spans:
///   `Intro -> Verse (Segno) -> Turnaround (Volta 1 / LoopBack) -> Chorus (Volta 2 / To Coda)
///   -> Bridge Delta (Capo +3st / 3/4 / D.S.) -> Coda (Fine)`
/// - Project `Macro` fan-out (`Tone Macro -> Poly Filter.Cutoff & Hall Reverb.Mix`) and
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
        mb.gain = DEMO_MASTER_GAIN;
    }
    if let Some(sec_node) = project.graph.node_mut(intro) {
        sec_node.name = "Intro".into();
        if let NodeBody::Section(sec) = &mut sec_node.body {
            sec.bars = 1;
        }
    }

    let g = &mut project.graph;

    // -------------------------------------------------------------------------
    // 1. Console Buses (`Group`, `Return`, `Master`) & Dynamics/Space
    // -------------------------------------------------------------------------
    let drums_bus = g
        .insert_node(
            "Drums Bus",
            NodeBody::Bus(BusSpec {
                gain: 0.72,
                pan: -0.06,
                width: 1.08,
                ..BusSpec::group()
            }),
        )
        .expect("insert drums bus");
    let synth_bus = g
        .insert_node(
            "Synth Bus",
            NodeBody::Bus(BusSpec {
                gain: 0.54,
                pan: -0.34,
                width: 1.26,
                ..BusSpec::group()
            }),
        )
        .expect("insert synth bus");
    let bass_bus = g
        .insert_node(
            "Bass Bus",
            NodeBody::Bus(BusSpec {
                gain: 0.56,
                pan: 0.0,
                width: 0.62,
                ..BusSpec::group()
            }),
        )
        .expect("insert bass bus");
    let modal_bus = g
        .insert_node(
            "Modal Bus",
            NodeBody::Bus(BusSpec {
                gain: 0.52,
                pan: 0.36,
                width: 1.22,
                ..BusSpec::group()
            }),
        )
        .expect("insert modal bus");
    let hall_return = g
        .insert_node(
            "Hall Return",
            NodeBody::Bus(BusSpec {
                gain: 0.44,
                pan: 0.16,
                width: 1.45,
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
        (bass_bus, OutPort::Out),
        (master, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("bass -> master");
    g.connect_wire(
        (modal_bus, OutPort::Out),
        (master, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("modal -> master");
    g.connect_wire(
        (synth_bus, OutPort::Out),
        (hall_return, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.22,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("synth send -> return");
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
    // 2. `Drum Kit` (`NodeBody::Split` + Cross-Choke Group 1 + Per-Zone Drive)
    // -------------------------------------------------------------------------
    let kit_split = g
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .expect("insert kit split");

    let kick_vco = g
        .insert_node(
            "Kick Body",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                tune_semitones: -12.0,
                level: 0.86,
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

    let sn_noise = g
        .insert_node(
            "Snare Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                level: 0.72,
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

    let ch_noise = g
        .insert_node(
            "CH Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                level: 0.48,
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
                level: 0.42,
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
                decay_ms: 300.0,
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
    // 3. `Poly Synth` (`GroupScope::Poly`) & `Sub Bass` (`GroupScope::Poly` Legato)
    // -------------------------------------------------------------------------
    let synth_vco = g
        .insert_node(
            "Poly VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 0.60,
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
        (synth_flt, InPort::Param(FilterModule::PARAM_CUTOFF)),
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

    let sub_vco = g
        .insert_node(
            "Sub VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Triangle,
                tune_semitones: -12.0,
                level: 0.72,
                ..VcoModule::default()
            }),
        )
        .expect("sub vco");
    let sub_flt = g
        .insert_node(
            "Sub Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 540.0,
                resonance: 0.18,
                ..FilterModule::default()
            }),
        )
        .expect("sub flt");
    let sub_env = g
        .insert_node(
            "Sub Env",
            NodeBody::Env(EnvModule {
                attack_ms: 4.0,
                decay_ms: 180.0,
                sustain: 0.60,
                release_ms: 110.0,
                ..EnvModule::default()
            }),
        )
        .expect("sub env");
    let sub_vca = g
        .insert_node("Sub VCA", NodeBody::Vca(VcaModule::default()))
        .expect("sub vca");

    g.connect_wire(
        (sub_vco, OutPort::Out),
        (sub_flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("sub vco -> flt");
    g.connect_wire(
        (sub_flt, OutPort::Out),
        (sub_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("sub flt -> vca");
    g.connect_wire(
        (sub_env, OutPort::Out),
        (sub_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("sub env -> vca");
    g.connect_wire(
        (sub_vca, OutPort::Out),
        (bass_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("sub vca -> bass bus");

    g.create_group(
        "Sub Bass",
        GroupScope::Poly {
            voices: 2,
            legato: true,
            glide_ms: 35.0,
        },
        BTreeSet::from([sub_vco, sub_flt, sub_env, sub_vca]),
    )
    .expect("wrap sub bass group");

    // -------------------------------------------------------------------------
    // 4. Cross-Port Modal Rig (`Noise -> Resonator` with separate `PitchCv` + `TrigIn`)
    // -------------------------------------------------------------------------
    let modal_exciter = g
        .insert_node(
            "Modal Exciter",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::Pink,
                level: 0.52,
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
    // 5. Decoupled Shared Musical Material (`960 PPQ` polyphonic, tuplets, ties)
    //    `Chord Harmony`, `Seed Motif`, `Chorus Hook`, `Sub Rolling`,
    //    `Pocket Swing`, `Kit Groove`, `Euclid Hats`, `Motif Xform`, `Rise Curve`
    // -------------------------------------------------------------------------
    let mut chord_ev_1 = NoteSpan::chord(
        0,
        HALF_NOTE_TICKS - TICKS_PER_STEP,
        vec![
            PitchSpec::Degree {
                degree: 1,
                accidental: 0,
                octave: 0,
                chord: ChordVoicing::Single,
            },
            PitchSpec::Degree {
                degree: 3,
                accidental: 0,
                octave: 0,
                chord: ChordVoicing::Single,
            },
            PitchSpec::Degree {
                degree: 5,
                accidental: 0,
                octave: 0,
                chord: ChordVoicing::Single,
            },
        ],
    )
    .with_velocity(0.78);
    chord_ev_1.locks = vec![(
        ParamTarget::node(synth_flt, FilterModule::PARAM_CUTOFF),
        0.72,
    )];

    let mut chord_ev_2 = NoteSpan::new(
        HALF_NOTE_TICKS,
        QUARTER_NOTE_TICKS,
        PitchSpec::Degree {
            degree: 6,
            accidental: 0,
            octave: -1,
            chord: ChordVoicing::Triad,
        },
    )
    .with_velocity(0.74)
    .with_tie(true);
    chord_ev_2.locks = vec![(
        ParamTarget::node(synth_flt, FilterModule::PARAM_CUTOFF),
        0.56,
    )];

    let chord_ev_2_tie = NoteSpan::new(
        HALF_NOTE_TICKS + QUARTER_NOTE_TICKS,
        QUARTER_NOTE_TICKS - TICKS_PER_STEP,
        PitchSpec::Degree {
            degree: 6,
            accidental: 0,
            octave: -1,
            chord: ChordVoicing::Triad,
        },
    )
    .with_velocity(0.74);

    let chord_harmony = g
        .insert_node(
            "Chord Harmony",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![chord_ev_1, chord_ev_2, chord_ev_2_tie],
                ..NotesSpec::default()
            }),
        )
        .expect("chord harmony");

    // Exact rational quarter-note triplet (`320t` spacing = `960 / 3`) melodic seed motif
    let seed_motif = g
        .insert_node(
            "Seed Motif",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::new(0, TRIPLET_EIGHTH_TICKS, PitchSpec::degree(1))
                        .with_velocity(0.76)
                        .with_tuplet(TupletGroup::triplet(0)),
                    NoteSpan::new(
                        TRIPLET_EIGHTH_TICKS,
                        TRIPLET_EIGHTH_TICKS,
                        PitchSpec::degree(3),
                    )
                    .with_velocity(0.70)
                    .with_tuplet(TupletGroup::triplet(1)),
                    NoteSpan::new(
                        TRIPLET_EIGHTH_TICKS * 2,
                        TRIPLET_EIGHTH_TICKS,
                        PitchSpec::degree(5),
                    )
                    .with_velocity(0.74)
                    .with_tuplet(TupletGroup::triplet(2)),
                    NoteSpan::new(HALF_NOTE_TICKS, EIGHTH_NOTE_TICKS, PitchSpec::degree(4))
                        .with_velocity(0.78),
                    NoteSpan::new(
                        HALF_NOTE_TICKS + QUARTER_NOTE_TICKS,
                        TICKS_PER_STEP + TICKS_PER_STEP / 2,
                        PitchSpec::degree(2),
                    )
                    .with_velocity(0.72),
                ],
                ..NotesSpec::default()
            }),
        )
        .expect("seed motif");

    let mut hook_ornament = NoteSpan::new(
        HALF_NOTE_TICKS + QUARTER_NOTE_TICKS,
        EIGHTH_NOTE_TICKS,
        PitchSpec::degree(7),
    )
    .with_velocity(0.84);
    hook_ornament.ratchet = 2;
    hook_ornament.slide = true;

    let chorus_hook = g
        .insert_node(
            "Chorus Hook",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::new(
                        0,
                        EIGHTH_NOTE_TICKS + TICKS_PER_STEP / 2,
                        PitchSpec::degree(5),
                    )
                    .with_velocity(0.86),
                    NoteSpan::new(
                        QUARTER_NOTE_TICKS,
                        TICKS_PER_STEP + TICKS_PER_STEP / 2,
                        PitchSpec::degree(6),
                    )
                    .with_velocity(0.80),
                    NoteSpan::new(
                        HALF_NOTE_TICKS,
                        EIGHTH_NOTE_TICKS + TICKS_PER_STEP,
                        PitchSpec::degree(8),
                    )
                    .with_velocity(0.88),
                    hook_ornament,
                ],
                ..NotesSpec::default()
            }),
        )
        .expect("chorus hook");

    let motif_xform = g
        .insert_node(
            "Motif Xform",
            NodeBody::Transform(TransformOp::Arp {
                mode: ArpMode::UpDown,
                rate_div: 2,
                octaves: 1,
                gate: 0.75,
            }),
        )
        .expect("motif xform");

    let mut sub_slide = NoteSpan::new(
        HALF_NOTE_TICKS + EIGHTH_NOTE_TICKS,
        EIGHTH_NOTE_TICKS,
        PitchSpec::Degree {
            degree: 5,
            accidental: 0,
            octave: -1,
            chord: ChordVoicing::Single,
        },
    )
    .with_velocity(0.84);
    sub_slide.slide = true;

    let sub_rolling = g
        .insert_node(
            "Sub Rolling",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::new(
                        0,
                        EIGHTH_NOTE_TICKS + TICKS_PER_STEP,
                        PitchSpec::Degree {
                            degree: 1,
                            accidental: 0,
                            octave: -1,
                            chord: ChordVoicing::Single,
                        },
                    )
                    .with_velocity(0.88),
                    NoteSpan::new(
                        QUARTER_NOTE_TICKS + EIGHTH_NOTE_TICKS,
                        TICKS_PER_STEP + TICKS_PER_STEP / 2,
                        PitchSpec::Degree {
                            degree: 1,
                            accidental: 0,
                            octave: -1,
                            chord: ChordVoicing::Single,
                        },
                    )
                    .with_velocity(0.78),
                    NoteSpan::new(
                        HALF_NOTE_TICKS,
                        EIGHTH_NOTE_TICKS,
                        PitchSpec::Degree {
                            degree: 6,
                            accidental: 0,
                            octave: -2,
                            chord: ChordVoicing::Single,
                        },
                    )
                    .with_velocity(0.86),
                    sub_slide,
                ],
                ..NotesSpec::default()
            }),
        )
        .expect("sub rolling");

    let kit_groove = g
        .insert_node(
            "Kit Groove",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(36))
                        .with_gate_steps(0.75)
                        .with_velocity(0.95),
                    NoteSpan::at_step(4, PitchSpec::Midi(38))
                        .with_gate_steps(0.75)
                        .with_velocity(0.90),
                    NoteSpan::at_step(6, PitchSpec::Midi(46))
                        .with_gate_steps(1.5)
                        .with_velocity(0.72),
                    NoteSpan::at_step(8, PitchSpec::Midi(36))
                        .with_gate_steps(0.75)
                        .with_velocity(0.95),
                    NoteSpan::at_step(12, PitchSpec::Midi(38))
                        .with_gate_steps(0.75)
                        .with_velocity(0.92),
                    NoteSpan::at_step(14, PitchSpec::Midi(46))
                        .with_gate_steps(1.5)
                        .with_velocity(0.70),
                ],
                ..NotesSpec::default()
            }),
        )
        .expect("kit groove");

    let pocket_swing = g
        .insert_node(
            "Pocket Swing",
            NodeBody::Transform(TransformOp::Swing { amount: 0.14 }),
        )
        .expect("pocket swing");

    let euclid_hats = g
        .insert_node(
            "Euclid Hats",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 7,
                steps: 16,
                rotate: 1,
                pitch: PitchSpec::Midi(42),
                velocity: 0.68,
                accent: 0.24,
                gate: 0.5,
                ..EuclidSpec::default()
            }),
        )
        .expect("euclid hats");

    // Wire decoupled musical material across instruments
    g.connect_wire(
        (chord_harmony, OutPort::Out),
        (synth_vco, InPort::Events),
        WirePayload::events_default(),
    )
    .expect("chord harmony -> poly synth");
    g.connect_wire(
        (seed_motif, OutPort::Out),
        (motif_xform, InPort::MainIn),
        WirePayload::events_default(),
    )
    .expect("seed motif -> motif xform");
    g.connect_wire(
        (chorus_hook, OutPort::Out),
        (motif_xform, InPort::MainIn),
        WirePayload::events_default(),
    )
    .expect("chorus hook -> motif xform");
    g.connect_wire(
        (motif_xform, OutPort::Out),
        (modal_res, InPort::PitchCv),
        WirePayload::signal_default(),
    )
    .expect("motif xform -> modal PitchCv");
    g.connect_wire(
        (sub_rolling, OutPort::Out),
        (sub_vco, InPort::Events),
        WirePayload::events_default(),
    )
    .expect("sub rolling -> sub bass");
    g.connect_wire(
        (kit_groove, OutPort::Out),
        (pocket_swing, InPort::MainIn),
        WirePayload::events_default(),
    )
    .expect("kit groove -> pocket swing");
    g.connect_wire(
        (pocket_swing, OutPort::Out),
        (kit_split, InPort::Events),
        WirePayload::events_default(),
    )
    .expect("pocket swing -> kit split");
    g.connect_wire(
        (euclid_hats, OutPort::Out),
        (kit_split, InPort::Events),
        WirePayload::events_default(),
    )
    .expect("euclid hats -> kit split");
    g.connect_wire(
        (euclid_hats, OutPort::Out),
        (modal_res, InPort::TrigIn),
        WirePayload::signal_default(),
    )
    .expect("euclid hats -> modal TrigIn");

    // -------------------------------------------------------------------------
    // 6. Project `Macro` Fan-Out + Automation `Rise Curve`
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
    let rise_curve = g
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
                ..CurveSpec::default()
            }),
        )
        .expect("rise curve");

    g.connect_wire(
        (rise_curve, OutPort::Out),
        (tone_macro, InPort::Param(MacroSpec::PARAM_VALUE)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.20,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("rise curve -> macro");
    g.connect_wire(
        (tone_macro, OutPort::Out),
        (synth_flt, InPort::Param(FilterModule::PARAM_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.26,
            range: None,
            curve: WireCurve::SCurve,
        },
    )
    .expect("macro -> flt cutoff");
    g.connect_wire(
        (tone_macro, OutPort::Out),
        (hall_reverb, InPort::Param(ReverbPatch::PARAM_MIX)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.15,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .expect("macro -> reverb mix");

    // -------------------------------------------------------------------------
    // 7. Nonlinear Musical Roadmap (6 Sections -> 9 Unrolled Spans)
    //    Intro -> Verse (Segno) -> Turnaround (Volta 1 / LoopBack)
    //    -> Chorus (Volta 2 / To Coda) -> Bridge Delta (Capo +3st / 3/4 / D.S.)
    //    -> Coda (Fine)
    // -------------------------------------------------------------------------
    for target in [chord_harmony, seed_motif, motif_xform, rise_curve] {
        g.connect_wire(
            (intro, OutPort::Activate),
            (target, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .expect("intro activates material");
    }

    let verse = g
        .insert_node(
            "Verse",
            NodeBody::Section(SectionSpec {
                bars: 1,
                is_segno: true,
                base_section: Some(intro),
                ..SectionSpec::default()
            }),
        )
        .expect("insert verse section");
    for target in [kit_groove, pocket_swing, sub_rolling, euclid_hats] {
        g.connect_wire(
            (verse, OutPort::Activate),
            (target, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .expect("verse activates rhythm and bass");
    }

    let turnaround = g
        .insert_node(
            "Turnaround",
            NodeBody::Section(SectionSpec {
                bars: 1,
                base_section: Some(verse),
                deltas: vec![SectionDelta::pin(
                    ParamTarget::node(tone_macro, MacroSpec::PARAM_VALUE),
                    0.72,
                )],
                ..SectionSpec::default()
            }),
        )
        .expect("insert turnaround section");
    g.connect_wire(
        (turnaround, OutPort::Activate),
        (euclid_hats, InPort::ScoreActivate),
        WirePayload::activate(ActivationSpec::full().with_phase(2)),
    )
    .expect("turnaround offsets euclid hats phase");

    let chorus = g
        .insert_node(
            "Chorus",
            NodeBody::Section(SectionSpec {
                bars: 1,
                base_section: Some(verse),
                deltas: vec![SectionDelta::pin(
                    ParamTarget::node(tone_macro, MacroSpec::PARAM_VALUE),
                    0.80,
                )],
                ..SectionSpec::default()
            }),
        )
        .expect("insert chorus section");
    g.connect_wire(
        (chorus, OutPort::Activate),
        (seed_motif, InPort::ScoreActivate),
        WirePayload::activate(ActivationSpec::suppressed()),
    )
    .expect("chorus suppresses seed motif");
    g.connect_wire(
        (chorus, OutPort::Activate),
        (chorus_hook, InPort::ScoreActivate),
        WirePayload::activate_default(),
    )
    .expect("chorus activates chorus hook");

    let bridge_delta = g
        .insert_node(
            "Bridge Delta",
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
                capo: Some(BRIDGE_CAPO_SEMITONES),
                base_section: Some(chorus),
                deltas: vec![
                    SectionDelta::pin(ParamTarget::node(tone_macro, MacroSpec::PARAM_VALUE), 0.88),
                    SectionDelta::mute_override(euclid_hats, true),
                ],
                ..SectionSpec::default()
            }),
        )
        .expect("insert bridge delta section");
    g.connect_wire(
        (bridge_delta, OutPort::Activate),
        (sub_rolling, InPort::ScoreActivate),
        WirePayload::activate(ActivationSpec::full().with_phase(2)),
    )
    .expect("bridge offsets sub rolling phase");
    g.connect_wire(
        (bridge_delta, OutPort::Activate),
        (chorus_hook, InPort::ScoreActivate),
        WirePayload::activate(ActivationSpec::full().with_transpose(5)),
    )
    .expect("bridge transposes chorus hook");

    let coda = g
        .insert_node(
            "Coda",
            NodeBody::Section(SectionSpec {
                bars: 1,
                is_coda: true,
                is_fine: true,
                base_section: Some(intro),
                ..SectionSpec::default()
            }),
        )
        .expect("insert coda section");
    g.connect_wire(
        (coda, OutPort::Activate),
        (sub_rolling, InPort::ScoreActivate),
        WirePayload::activate_default(),
    )
    .expect("coda activates sub rolling");
    g.connect_wire(
        (coda, OutPort::Activate),
        (euclid_hats, InPort::ScoreActivate),
        WirePayload::activate(ActivationSpec::suppressed()),
    )
    .expect("coda suppresses euclid hats");

    g.connect_wire(
        (intro, OutPort::Out),
        (verse, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )
    .expect("intro -> verse");
    g.connect_wire(
        (verse, OutPort::Out),
        (turnaround, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::volta(1)),
    )
    .expect("verse -> turnaround (volta 1)");
    g.connect_wire(
        (turnaround, OutPort::Out),
        (verse, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::loop_back(1)),
    )
    .expect("turnaround -> verse (loop back 1)");
    g.connect_wire(
        (verse, OutPort::Out),
        (chorus, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::volta(2)),
    )
    .expect("verse -> chorus (volta 2)");
    g.connect_wire(
        (chorus, OutPort::Out),
        (bridge_delta, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )
    .expect("chorus -> bridge delta");
    g.connect_wire(
        (bridge_delta, OutPort::Out),
        (verse, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::dal_segno()),
    )
    .expect("bridge delta -> verse (D.S.)");
    g.connect_wire(
        (chorus, OutPort::Out),
        (coda, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::to_coda()),
    )
    .expect("chorus -> coda (To Coda)");

    project
        .validate()
        .expect("canonical_open_graph_project must validate cleanly");
    project
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_demo_buses_span_balanced_stereo_soundstage() {
        let project = canonical_open_graph_project();
        let bus_by_name = |name: &str| -> BusSpec {
            project
                .graph
                .nodes()
                .values()
                .find_map(|n| match &n.body {
                    NodeBody::Bus(b) if n.name == name => Some(b.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing bus '{name}'"))
        };

        let master = project
            .graph
            .master_bus_id()
            .and_then(|id| match &project.graph.node(id)?.body {
                NodeBody::Bus(b) => Some(b.clone()),
                _ => None,
            })
            .expect("master bus");
        assert!((master.pan - 0.0).abs() < 1e-6);
        assert!((master.width - 1.0).abs() < 1e-6);

        let expected = [
            ("Drums Bus", -0.06_f32, 1.08_f32),
            ("Bass Bus", 0.0_f32, 0.62_f32),
            ("Synth Bus", -0.34_f32, 1.26_f32),
            ("Modal Bus", 0.36_f32, 1.22_f32),
            ("Hall Return", 0.16_f32, 1.45_f32),
        ];
        for (name, pan, width) in expected {
            let bus = bus_by_name(name);
            assert!(
                (bus.pan - pan).abs() < 1e-6,
                "{name} pan mismatch: expected {pan}, got {}",
                bus.pan
            );
            assert!(
                (bus.width - width).abs() < 1e-6,
                "{name} width mismatch: expected {width}, got {}",
                bus.width
            );
        }
    }
}
