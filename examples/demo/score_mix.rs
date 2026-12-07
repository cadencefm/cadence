//! Console mixing buses, studio FX chain, `SidechainTrig` ducking, 6 multi-target `Macro`s,
//! and the 64-bar `Section` `Δ` + `VoltaPass` + `LoopBack` score roadmap for **"Afterglow"**.

use super::patterns::AfterglowPatterns;
use super::synths::{AfterglowSynths, DRIVE_AMOUNT, FILTER_CUTOFF, FILTER_RES, RESONATOR_BRIGHT};
use anyhow::{Context, Result};
use cadence_core::graph::{
    ActivationSpec, BusSpec, CombineMode, InPort, MacroSpec, NodeBody, NodeId, OutPort, ParamId,
    ParamTarget, Project, ProjectGraph, ScoreEdge, SectionDelta, SectionSpec, WireCurve,
    WirePayload, WIRE_PARAM_AMOUNT,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, EqPatch, LimiterPatch,
    ReverbPatch,
};
use cadence_core::rack::{DriveModule, FilterMode, FilterModule};

const EQ_HIGH: ParamId = ParamId(5);
const DELAY_FEEDBACK: ParamId = ParamId(2);
const REVERB_SIZE: ParamId = ParamId(0);
const REVERB_DECAY: ParamId = ParamId(1);
const MACRO_VAL: ParamId = MacroSpec::PARAM_VALUE;
const ARP_RATE: ParamId = ParamId(1);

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

pub fn wire_console_macros_and_score(
    project: &mut Project,
    synths: &AfterglowSynths,
    pats: &AfterglowPatterns,
) -> Result<()> {
    let master_bus = project
        .graph
        .master_bus_id()
        .context("Project missing Master bus")?;
    let g = &mut project.graph;

    // -------------------------------------------------------------------------
    // 1. Studio Master Chain (owned inserts on `Master` bus)
    // -------------------------------------------------------------------------
    let master_comp = g.insert_node(
        "Master Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -14.0,
            ratio: 2.2,
            attack_ms: 18.0,
            release_ms: 140.0,
            makeup_db: 1.5,
            mix: 0.75,
        }),
    )?;
    let master_eq = g.insert_node(
        "Master Tone",
        NodeBody::Eq(EqPatch {
            hpf_hz: 26.0,
            low_db: 1.2,
            mid_db: -0.6,
            mid_hz: 420.0,
            mid_q: 1.1,
            high_db: 1.4,
        }),
    )?;
    let master_limiter = g.insert_node(
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -0.8,
            input_drive_db: 2.2,
            release_ms: 65.0,
            mix: 1.0,
        }),
    )?;
    g.attach_bus_insert(master_bus, master_comp, None)?;
    g.attach_bus_insert(master_bus, master_eq, None)?;
    g.attach_bus_insert(master_bus, master_limiter, None)?;

    // -------------------------------------------------------------------------
    // 2. Console Group & Return Buses
    // -------------------------------------------------------------------------
    let mut drums_spec = BusSpec::group();
    drums_spec.gain = 0.92;
    let drums_bus = g.insert_node("Drums", NodeBody::Bus(drums_spec))?;
    let drums_comp = g.insert_node(
        "Drum Bus Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -16.0,
            ratio: 3.2,
            attack_ms: 12.0,
            release_ms: 95.0,
            makeup_db: 2.0,
            mix: 0.65,
        }),
    )?;
    let drums_tape = g.insert_node(
        "Drum Tape",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.16,
            asymmetry: 0.05,
            tone_hz: 15_500.0,
            output_db: 0.0,
            mix: 0.60,
        }),
    )?;
    let drums_eq = g.insert_node(
        "Drum Air EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 28.0,
            low_db: 1.5,
            mid_db: -1.0,
            mid_hz: 360.0,
            mid_q: 1.2,
            high_db: 1.8,
        }),
    )?;
    connect_audio(g, drums_bus, drums_comp)?;
    connect_audio(g, drums_comp, drums_tape)?;
    connect_audio(g, drums_tape, drums_eq)?;
    connect_audio(g, drums_eq, master_bus)?;

    let mut music_spec = BusSpec::group();
    music_spec.gain = 0.88;
    music_spec.duck_release_ms = 140.0;
    let music_bus = g.insert_node("Music", NodeBody::Bus(music_spec))?;
    let music_gate_flt = g.insert_node(
        "Music Gate Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 18_000.0,
            resonance: 0.12,
            drive: 0.04,
            ..FilterModule::default()
        }),
    )?;
    let music_eq = g.insert_node(
        "Music Pocket EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 95.0,
            low_db: -1.5,
            mid_db: 0.5,
            mid_hz: 1_800.0,
            mid_q: 0.9,
            high_db: 1.2,
        }),
    )?;
    connect_audio(g, music_bus, music_gate_flt)?;
    connect_audio(g, music_gate_flt, music_eq)?;
    connect_audio(g, music_eq, master_bus)?;

    let mut echo_spec = BusSpec::aux_return();
    echo_spec.gain = 0.58;
    let echo_bus = g.insert_node("Echo", NodeBody::Bus(echo_spec))?;
    let echo_delay = g.insert_node(
        "Dotted 8th Delay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 3.0,
            feedback: 0.38,
            mix: 1.0,
        }),
    )?;
    let echo_eq = g.insert_node(
        "Echo HPF",
        NodeBody::Eq(EqPatch {
            hpf_hz: 260.0,
            low_db: -3.0,
            mid_db: 0.0,
            mid_hz: 1_200.0,
            mid_q: 0.8,
            high_db: -1.5,
        }),
    )?;
    g.attach_bus_insert(echo_bus, echo_delay, None)?;
    g.attach_bus_insert(echo_bus, echo_eq, None)?;
    connect_audio(g, echo_bus, master_bus)?;

    let mut hall_spec = BusSpec::aux_return();
    hall_spec.gain = 0.62;
    hall_spec.duck_release_ms = 180.0;
    let hall_bus = g.insert_node("Sky Hall", NodeBody::Bus(hall_spec))?;
    let hall_reverb = g.insert_node(
        "Sky Hall FDN",
        NodeBody::Reverb(ReverbPatch {
            size: 0.76,
            decay_seconds: 3.6,
            damping_hz: 5_800.0,
            predelay_ms: 22.0,
            width: 0.92,
            mix: 1.0,
        }),
    )?;
    let hall_eq = g.insert_node(
        "Hall Clean EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 210.0,
            low_db: -2.5,
            mid_db: 0.0,
            mid_hz: 1_000.0,
            mid_q: 0.8,
            high_db: 1.0,
        }),
    )?;
    g.attach_bus_insert(hall_bus, hall_reverb, None)?;
    g.attach_bus_insert(hall_bus, hall_eq, None)?;
    connect_audio(g, hall_bus, master_bus)?;

    // -------------------------------------------------------------------------
    // 3. Per-Instrument Channel Inserts, Bus Routing & Aux Sends
    // -------------------------------------------------------------------------
    let kick_eq = g.insert_node(
        "Kick Sculpt EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 28.0,
            low_db: 2.0,
            mid_db: -2.5,
            mid_hz: 280.0,
            mid_q: 1.5,
            high_db: 1.0,
        }),
    )?;
    connect_audio(g, synths.kick.out_vca, kick_eq)?;
    connect_audio(g, kick_eq, drums_bus)?;

    connect_audio(g, synths.edm_kit.out_bus, drums_bus)?;
    let kit_hall_send = g.connect_wire(
        (synths.edm_kit.sd.out_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.16,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let bass_comp = g.insert_node(
        "Bass Duck Comp",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 3.0,
            release_ms: 90.0,
            makeup_db: 1.5,
            mix: 1.0,
        }),
    )?;
    let bass_eq = g.insert_node(
        "Bass Sub EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 30.0,
            low_db: 1.8,
            mid_db: -1.5,
            mid_hz: 320.0,
            mid_q: 1.3,
            high_db: -2.0,
        }),
    )?;
    connect_audio(g, synths.bass.out_vca, bass_comp)?;
    connect_audio(g, bass_comp, bass_eq)?;
    connect_audio(g, bass_eq, master_bus)?;

    let chords_chorus = g.insert_node(
        "Supersaw Chorus",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 0.38,
            depth: 0.48,
            width: 0.92,
            mix: 0.34,
        }),
    )?;
    connect_audio(g, synths.supersaw.out_vca, chords_chorus)?;
    connect_audio(g, chords_chorus, music_bus)?;
    let chords_hall_send = g.connect_wire(
        (synths.supersaw.out_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.32,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    connect_audio(g, synths.lead.out_vca, music_bus)?;
    let lead_echo_send = g.connect_wire(
        (synths.lead.out_vca, OutPort::Out),
        (echo_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.30,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (synths.lead.out_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.26,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    connect_audio(g, synths.arp.out_vca, music_bus)?;
    g.connect_wire(
        (synths.arp.out_vca, OutPort::Out),
        (echo_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.36,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    connect_audio(g, synths.bell.out_vca, music_bus)?;
    g.connect_wire(
        (synths.bell.out_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.44,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    connect_audio(g, synths.riser.out_vca, music_bus)?;
    g.connect_wire(
        (synths.riser.out_vca, OutPort::Out),
        (hall_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.48,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (pats.riser_sweep_curve, OutPort::Out),
        (synths.riser.filter, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount: 1.0,
            range: Some((0.35, 0.92)),
            curve: WireCurve::SCurve,
        },
    )?;

    // -------------------------------------------------------------------------
    // 4. Sidechain Ducking (`Events -> SidechainTrig`)
    // -------------------------------------------------------------------------
    g.connect_wire(
        (pats.four_kick, OutPort::Out),
        (music_bus, InPort::SidechainTrig),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.78,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (pats.four_kick, OutPort::Out),
        (bass_comp, InPort::SidechainTrig),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.82,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (pats.four_kick, OutPort::Out),
        (hall_bus, InPort::SidechainTrig),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.80,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (pats.build_kick, OutPort::Out),
        (music_bus, InPort::SidechainTrig),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.46,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    // -------------------------------------------------------------------------
    // 5. Six Multi-Target Project Macros (`M1..M6`)
    // -------------------------------------------------------------------------
    let m1_lift = g.insert_node(
        "M1 Filter Lift",
        NodeBody::Macro(MacroSpec {
            value: 0.55,
            bipolar: false,
        }),
    )?;
    for (flt, amt) in [
        (synths.supersaw.filter, 0.34),
        (synths.lead.filter, 0.28),
        (synths.arp.filter, 0.30),
    ] {
        g.connect_wire(
            (m1_lift, OutPort::Out),
            (flt, InPort::Param(FILTER_CUTOFF)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: amt,
                range: Some((0.28, 0.96)),
                curve: WireCurve::SCurve,
            },
        )?;
    }

    let m2_wash = g.insert_node(
        "M2 Drop Wash",
        NodeBody::Macro(MacroSpec {
            value: 0.30,
            bipolar: false,
        }),
    )?;
    for send_wid in [chords_hall_send, lead_echo_send, kit_hall_send] {
        let dst_bus = g.wire(send_wid).unwrap().to.0;
        g.connect_wire(
            (m2_wash, OutPort::Out),
            (
                dst_bus,
                InPort::WireParam {
                    wire: send_wid,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.18,
                range: Some((0.50, 0.90)),
                curve: WireCurve::Linear,
            },
        )?;
    }
    g.connect_wire(
        (m2_wash, OutPort::Out),
        (echo_delay, InPort::Param(DELAY_FEEDBACK)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.26,
            range: Some((0.20, 0.80)),
            curve: WireCurve::Linear,
        },
    )?;

    let m3_crisp = g.insert_node(
        "M3 Kit Crisp",
        NodeBody::Macro(MacroSpec {
            value: 0.65,
            bipolar: false,
        }),
    )?;
    for pad_flt in [
        synths.edm_kit.ch.filter,
        synths.edm_kit.oh.filter,
        synths.edm_kit.sd.filter,
    ] {
        g.connect_wire(
            (m3_crisp, OutPort::Out),
            (pad_flt, InPort::Param(FILTER_CUTOFF)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.16,
                range: Some((0.55, 0.99)),
                curve: WireCurve::Linear,
            },
        )?;
    }
    g.connect_wire(
        (m3_crisp, OutPort::Out),
        (drums_eq, InPort::Param(EQ_HIGH)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.18,
            range: Some((0.40, 0.78)),
            curve: WireCurve::Linear,
        },
    )?;

    let m4_grit = g.insert_node(
        "M4 Bass Grit",
        NodeBody::Macro(MacroSpec {
            value: 0.45,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m4_grit, OutPort::Out),
        (synths.bass.filter, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.24,
            range: Some((0.25, 0.75)),
            curve: WireCurve::Exp,
        },
    )?;
    if let Some(bass_drv) = synths.bass.drive {
        g.connect_wire(
            (m4_grit, OutPort::Out),
            (bass_drv, InPort::Param(DRIVE_AMOUNT)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.35,
                range: Some((0.15, 0.75)),
                curve: WireCurve::Linear,
            },
        )?;
    }

    let m5_air = g.insert_node(
        "M5 Space Air",
        NodeBody::Macro(MacroSpec {
            value: 0.44,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m5_air, OutPort::Out),
        (hall_reverb, InPort::Param(REVERB_SIZE)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.22,
            range: Some((0.50, 0.96)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m5_air, OutPort::Out),
        (hall_reverb, InPort::Param(REVERB_DECAY)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.24,
            range: Some((0.20, 0.75)),
            curve: WireCurve::Linear,
        },
    )?;
    if let Some(fm_w) = synths.bell.extra_wire {
        g.connect_wire(
            (m5_air, OutPort::Out),
            (
                synths.bell.pitch_in,
                InPort::WireParam {
                    wire: fm_w,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.14,
                range: Some((0.52, 0.85)),
                curve: WireCurve::Linear,
            },
        )?;
    }

    // M6: Gate Pump — inverse cutoff sweep (-0.42) + simultaneous resonance lift (+0.32)!
    let m6_gate = g.insert_node(
        "M6 Gate Pump",
        NodeBody::Macro(MacroSpec {
            value: 0.0,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m6_gate, OutPort::Out),
        (music_gate_flt, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: -0.42,
            range: Some((0.45, 0.99)),
            curve: WireCurve::SCurve,
        },
    )?;
    g.connect_wire(
        (m6_gate, OutPort::Out),
        (music_gate_flt, InPort::Param(FILTER_RES)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.32,
            range: Some((0.10, 0.55)),
            curve: WireCurve::Linear,
        },
    )?;

    // -------------------------------------------------------------------------
    // 6. Score Structure (64 Bars: 7 Section Nodes -> 8 × 8-Bar Unrolled Spans)
    //    Intro -> Hook Tease [Δ Intro] -> Build -(Volta 1)-> Drop 1 -> Breakdown
    //                                       ^---(LoopBack 1)--'
    //    Build (pass 2) -(Volta 2)-> Climax Drop [Δ Drop 1] -> Outro
    // -------------------------------------------------------------------------
    let sec_intro = project.start_section;
    g.node_mut(sec_intro).unwrap().name = "Intro".into();
    g.node_mut(sec_intro).unwrap().body = NodeBody::Section(SectionSpec {
        bars: 8,
        deltas: vec![
            SectionDelta::pin(ParamTarget::node(m1_lift, MACRO_VAL), 0.26),
            SectionDelta::pin(ParamTarget::node(m2_wash, MACRO_VAL), 0.42),
        ],
        ..SectionSpec::default()
    });
    g.connect_wire(
        (pats.harmony, OutPort::Out),
        (sec_intro, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [pats.pad_chords, pats.sparkle_arp, pats.warm_sub] {
        activate(g, sec_intro, gen_nid)?;
    }

    // Hook Tease inherits `Intro` (`Pad Chords`, `Sparkle Arp`, `HarmonyIn`) via `Δ`!
    let sec_tease = g.insert_node(
        "Hook Tease",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_intro),
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_lift, MACRO_VAL), 0.46),
                SectionDelta::pin(ParamTarget::node(m2_wash, MACRO_VAL), 0.32),
            ],
            ..SectionSpec::default()
        }),
    )?;
    suppress(g, sec_tease, pats.warm_sub)?;
    for gen_nid in [
        pats.rolling_bass,
        pats.anthem_hook,
        pats.four_kick,
        pats.tease_kit,
    ] {
        activate(g, sec_tease, gen_nid)?;
    }

    let sec_build = g.insert_node(
        "Build",
        NodeBody::Section(SectionSpec {
            bars: 8,
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_lift, MACRO_VAL), 0.74),
                SectionDelta::pin(ParamTarget::node(m2_wash, MACRO_VAL), 0.78),
                SectionDelta::pin(ParamTarget::node(m6_gate, MACRO_VAL), 0.35),
            ],
            ..SectionSpec::default()
        }),
    )?;
    g.connect_wire(
        (pats.harmony, OutPort::Out),
        (sec_build, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [
        pats.pad_chords,
        pats.sparkle_arp,
        pats.anthem_hook,
        pats.build_kick,
        pats.snare_build,
        pats.riser_phrase,
        pats.riser_sweep_curve,
    ] {
        activate(g, sec_build, gen_nid)?;
    }

    let sec_drop1 = g.insert_node(
        "Drop",
        NodeBody::Section(SectionSpec {
            bars: 8,
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_lift, MACRO_VAL), 0.86),
                SectionDelta::pin(ParamTarget::node(m2_wash, MACRO_VAL), 0.14),
                SectionDelta::pin(ParamTarget::node(m4_grit, MACRO_VAL), 0.62),
            ],
            ..SectionSpec::default()
        }),
    )?;
    g.connect_wire(
        (pats.harmony, OutPort::Out),
        (sec_drop1, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [
        pats.drop_stabs,
        pats.sparkle_arp,
        pats.rolling_bass,
        pats.anthem_hook,
        pats.four_kick,
        pats.drop_backbeat,
        pats.drop_hats,
        pats.tom_fills,
    ] {
        activate(g, sec_drop1, gen_nid)?;
    }

    let sec_breakdown = g.insert_node(
        "Breakdown",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_intro),
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_lift, MACRO_VAL), 0.34),
                SectionDelta::pin(ParamTarget::node(m2_wash, MACRO_VAL), 0.68),
                SectionDelta::pin(ParamTarget::node(m5_air, MACRO_VAL), 0.72),
            ],
            ..SectionSpec::default()
        }),
    )?;
    activate(g, sec_breakdown, pats.bell_counter)?;

    // Climax Drop inherits `Drop` via `Δ` and swaps in `Hook Climax` + `Climax Ride` + `Bell` + `Euclid` + 2x Arp!
    let sec_climax = g.insert_node(
        "Climax",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_drop1),
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(pats.arp_node, ARP_RATE), 1.0 / 15.0), // rate_div = 2x
                SectionDelta::pin(ParamTarget::node(m1_lift, MACRO_VAL), 0.94),
                SectionDelta::pin(ParamTarget::node(m2_wash, MACRO_VAL), 0.18),
                SectionDelta::pin(ParamTarget::node(m4_grit, MACRO_VAL), 0.72),
                SectionDelta::pin(
                    ParamTarget::node(synths.bell.pitch_in, RESONATOR_BRIGHT.min(ParamId(5))),
                    0.75,
                ),
            ],
            ..SectionSpec::default()
        }),
    )?;
    suppress(g, sec_climax, pats.anthem_hook)?;
    for gen_nid in [
        pats.hook_climax,
        pats.climax_ride,
        pats.bell_counter,
        pats.tech_euclid,
    ] {
        activate(g, sec_climax, gen_nid)?;
    }

    let sec_outro = g.insert_node(
        "Outro",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_intro),
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_lift, MACRO_VAL), 0.22),
                SectionDelta::pin(ParamTarget::node(m2_wash, MACRO_VAL), 0.60),
            ],
            ..SectionSpec::default()
        }),
    )?;
    activate(g, sec_outro, pats.bell_counter)?;
    activate(g, sec_outro, pats.tease_kit)?;

    // Wire Score Roadmap Transitions (`Next`, `VoltaPass`, `LoopBack`)!
    g.connect_wire(
        (sec_intro, OutPort::Out),
        (sec_tease, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )?;
    g.connect_wire(
        (sec_tease, OutPort::Out),
        (sec_build, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )?;
    g.connect_wire(
        (sec_build, OutPort::Out),
        (sec_drop1, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::volta(1)),
    )?;
    g.connect_wire(
        (sec_build, OutPort::Out),
        (sec_climax, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::volta(2).with_pickup(2)),
    )?;
    g.connect_wire(
        (sec_drop1, OutPort::Out),
        (sec_breakdown, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )?;
    g.connect_wire(
        (sec_breakdown, OutPort::Out),
        (sec_build, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::loop_back(1)),
    )?;
    g.connect_wire(
        (sec_climax, OutPort::Out),
        (sec_outro, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::next()),
    )?;

    Ok(())
}
