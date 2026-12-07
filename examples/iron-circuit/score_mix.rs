//! Nested `Group -> Group` console DAG, 3 dub/room aux returns, all 8 native DSP processors,
//! all 8 Project `Macro`s (`M1..M8`), `SidechainTrig` kick ducking, and the 48-bar (6 × 8-bar)
//! `Section` `Δ` hardware-groovebox arrangement for **"Iron Circuit"**.

use super::patterns::IronPatterns;
use super::synths::{
    IronSynths, DRIVE_AMOUNT, DRIVE_TONE, FILTER_CUTOFF, FILTER_RES, SAMPLER_COARSE,
};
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
const COMP_THRESHOLD: ParamId = ParamId(0);
const COMP_MAKEUP: ParamId = ParamId(4);
const COMP_MIX: ParamId = ParamId(5);
const CHORUS_WIDTH: ParamId = ParamId(2);
const CHORUS_MIX: ParamId = ParamId(3);
const DELAY_FEEDBACK: ParamId = ParamId(2);
const REVERB_WIDTH: ParamId = ParamId(4);
const BUS_PAN: ParamId = ParamId(1);
const MACRO_VAL: ParamId = MacroSpec::PARAM_VALUE;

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
    synths: &IronSynths,
    pats: &IronPatterns,
) -> Result<()> {
    let master_bus = project
        .graph
        .master_bus_id()
        .context("Project missing Master bus")?;
    let g = &mut project.graph;

    // -------------------------------------------------------------------------
    // 1. Master Insert Chain (`Master Tape -> Master EQ -> Master Limiter -> Master`)
    // -------------------------------------------------------------------------
    let master_tape = g.insert_node(
        "Master Tape",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.16,
            asymmetry: 0.04,
            tone_hz: 15_500.0,
            output_db: -0.5,
            mix: 0.65,
        }),
    )?;
    let master_eq = g.insert_node(
        "Master EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 28.0,
            low_db: 0.8,
            mid_db: -0.5,
            mid_hz: 420.0,
            mid_q: 1.1,
            high_db: 1.0,
        }),
    )?;
    let master_limiter = g.insert_node(
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -0.8,
            input_drive_db: 1.4,
            release_ms: 85.0,
            mix: 1.0,
        }),
    )?;
    connect_audio(g, master_tape, master_eq)?;
    connect_audio(g, master_eq, master_limiter)?;
    connect_audio(g, master_limiter, master_bus)?;

    // -------------------------------------------------------------------------
    // 2. Nested `Group -> Group` Console Buses:
    //    `TR-808 + TR-909 -> Percussion Bus -> Perc Comp -> Perc Tape -> Rhythm Bus`
    //    `808 Kick + Fold Bass + Perc Tape -> Rhythm Bus -> Rhythm EQ -> Rhythm Glue -> Master`
    // -------------------------------------------------------------------------
    let perc_bus = g.insert_node(
        "Percussion",
        NodeBody::Bus(BusSpec {
            gain: 0.84,
            width: 1.08,
            ..BusSpec::group()
        }),
    )?;
    let perc_comp = g.insert_node(
        "Perc Comp",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -18.0,
            ratio: 3.5,
            attack_ms: 8.0,
            release_ms: 95.0,
            makeup_db: 1.8,
            mix: 0.65,
        }),
    )?;
    let perc_tape = g.insert_node(
        "Perc Tape",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.22,
            asymmetry: 0.06,
            tone_hz: 13_500.0,
            output_db: -0.6,
            mix: 0.72,
        }),
    )?;
    synths.tr808.wire_audio_to(g, perc_bus)?;
    synths.tr909.wire_audio_to(g, perc_bus)?;
    connect_audio(g, perc_bus, perc_comp)?;
    connect_audio(g, perc_comp, perc_tape)?;

    g.connect_wire(
        (pats.oh_sweep_curve, OutPort::Out),
        (synths.tr909.oh.filter, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.18,
            range: Some((0.55, 0.96)),
            curve: WireCurve::Linear,
        },
    )?;

    let rhythm_bus = g.insert_node(
        "Rhythm",
        NodeBody::Bus(BusSpec {
            gain: 0.86,
            width: 1.0,
            ..BusSpec::group()
        }),
    )?;
    let rhythm_eq = g.insert_node(
        "Rhythm EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 26.0,
            low_db: 1.2,
            mid_db: -1.0,
            mid_hz: 310.0,
            mid_q: 1.3,
            high_db: 0.8,
        }),
    )?;
    let rhythm_glue = g.insert_node(
        "Rhythm Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -16.0,
            ratio: 2.8,
            attack_ms: 14.0,
            release_ms: 110.0,
            makeup_db: 1.2,
            mix: 0.75,
        }),
    )?;
    connect_audio(g, synths.kick_808.out_vca, rhythm_bus)?;
    connect_audio(g, synths.fold_bass.out_vca, rhythm_bus)?;
    connect_audio(g, perc_tape, rhythm_bus)?;
    g.attach_bus_insert(rhythm_bus, rhythm_eq, None)?;
    g.attach_bus_insert(rhythm_bus, rhythm_glue, None)?;
    connect_audio(g, rhythm_bus, master_tape)?;

    // -------------------------------------------------------------------------
    // 3. `Synths` Bus with `Stab Chorus`, Rhythmic `Pad Gate` Filter, and `SidechainTrig` Ducking!
    // -------------------------------------------------------------------------
    let stab_chan = g.insert_node(
        "Stab Trim",
        NodeBody::Bus(BusSpec {
            gain: 0.86,
            pan: -0.14,
            width: 1.10,
            ..BusSpec::group()
        }),
    )?;
    let stab_chorus = g.insert_node(
        "Stab Chorus",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 0.48,
            depth: 0.44,
            width: 0.88,
            mix: 0.42,
        }),
    )?;
    connect_audio(g, synths.electro_stab.out_vca, stab_chan)?;
    connect_audio(g, stab_chan, stab_chorus)?;

    let pad_chan = g.insert_node(
        "Pad Trim",
        NodeBody::Bus(BusSpec {
            gain: 0.84,
            pan: 0.14,
            width: 1.18,
            ..BusSpec::group()
        }),
    )?;
    let pad_gate = g.insert_node(
        "Pad Gate",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 1_900.0,
            resonance: 0.28,
            drive: 0.12,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    connect_audio(g, synths.gate_pad.out_vca, pad_chan)?;
    connect_audio(g, pad_chan, pad_gate)?;
    g.connect_wire(
        (pats.pad_gate_curve, OutPort::Out),
        (pad_gate, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.34,
            range: Some((0.22, 0.94)),
            curve: WireCurve::Linear,
        },
    )?;

    let synths_bus = g.insert_node(
        "Synths",
        NodeBody::Bus(BusSpec {
            gain: 0.84,
            width: 1.12,
            duck_release_ms: 155.0,
            ..BusSpec::group()
        }),
    )?;
    let synths_eq = g.insert_node(
        "Synths EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 105.0,
            low_db: -1.4,
            mid_db: 0.6,
            mid_hz: 1_850.0,
            mid_q: 0.9,
            high_db: 1.2,
        }),
    )?;
    connect_audio(g, synths.acid_303.out_vca, synths_bus)?;
    connect_audio(g, stab_chorus, synths_bus)?;
    connect_audio(g, pad_gate, synths_bus)?;
    g.attach_bus_insert(synths_bus, synths_eq, None)?;
    connect_audio(g, synths_bus, master_tape)?;

    for kick_ev in [pats.electro_kick, pats.overload_kick] {
        g.connect_wire(
            (kick_ev, OutPort::Out),
            (synths_bus, InPort::SidechainTrig),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.78,
                range: None,
                curve: WireCurve::Linear,
            },
        )?;
    }

    // -------------------------------------------------------------------------
    // 4. Three Parallel Return Buses (`Dub Tape`, `PingPong`, `Room`)
    // -------------------------------------------------------------------------
    let dub_bus = g.insert_node(
        "Dub Tape",
        NodeBody::Bus(BusSpec {
            gain: 0.64,
            width: 1.24,
            ..BusSpec::aux_return()
        }),
    )?;
    let dub_delay = g.insert_node(
        "Dub Tape Delay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 3.0,
            feedback: 0.44,
            mix: 1.0,
        }),
    )?;
    let dub_eq = g.insert_node(
        "Dub Tape EQ",
        NodeBody::Eq(EqPatch {
            hpf_hz: 240.0,
            low_db: -3.0,
            mid_db: 1.4,
            mid_hz: 1_200.0,
            mid_q: 1.1,
            high_db: -4.5,
        }),
    )?;
    g.attach_bus_insert(dub_bus, dub_delay, None)?;
    g.attach_bus_insert(dub_bus, dub_eq, None)?;
    connect_audio(g, dub_bus, master_tape)?;

    let ping_bus = g.insert_node(
        "PingPong",
        NodeBody::Bus(BusSpec {
            gain: 0.56,
            width: 1.38,
            ..BusSpec::aux_return()
        }),
    )?;
    let ping_delay = g.insert_node(
        "PingPong Delay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 6.0,
            feedback: 0.40,
            mix: 1.0,
        }),
    )?;
    g.attach_bus_insert(ping_bus, ping_delay, None)?;
    connect_audio(g, ping_bus, master_tape)?;

    let room_bus = g.insert_node(
        "Room",
        NodeBody::Bus(BusSpec {
            gain: 0.52,
            width: 1.25,
            ..BusSpec::aux_return()
        }),
    )?;
    let room_rev = g.insert_node(
        "Machine Room",
        NodeBody::Reverb(ReverbPatch {
            size: 0.62,
            decay_seconds: 2.4,
            damping_hz: 7_200.0,
            predelay_ms: 18.0,
            width: 0.92,
            mix: 1.0,
        }),
    )?;
    g.attach_bus_insert(room_bus, room_rev, None)?;
    connect_audio(g, room_bus, master_tape)?;

    let stab_dub_send = g.connect_wire(
        (stab_chorus, OutPort::Out),
        (dub_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.42,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    let acid_ping_send = g.connect_wire(
        (synths.acid_303.out_vca, OutPort::Out),
        (ping_bus, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.24,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    for (src, dst, amt) in [
        (synths.tr808.cp.out_vca, room_bus, 0.26),
        (synths.tr909.sd.out_vca, room_bus, 0.24),
        (stab_chorus, room_bus, 0.30),
        (pad_gate, room_bus, 0.38),
    ] {
        g.connect_wire(
            (src, OutPort::Out),
            (dst, InPort::AudioIn),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: amt,
                range: None,
                curve: WireCurve::Linear,
            },
        )?;
    }

    // -------------------------------------------------------------------------
    // 5. All 8 Assignable Project Macros (`M1..M8`)
    // -------------------------------------------------------------------------
    let m1_acid = g.insert_node(
        "M1 Acid Squelch",
        NodeBody::Macro(MacroSpec {
            value: 0.38,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m1_acid, OutPort::Out),
        (synths.acid_303.filter, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.38,
            range: Some((0.18, 0.94)),
            curve: WireCurve::Exp,
        },
    )?;
    g.connect_wire(
        (m1_acid, OutPort::Out),
        (synths.acid_303.filter, InPort::Param(FILTER_RES)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.18,
            range: Some((0.45, 0.88)),
            curve: WireCurve::Linear,
        },
    )?;
    if let Some(bite_w) = synths.acid_303.extra_wire {
        g.connect_wire(
            (m1_acid, OutPort::Out),
            (
                synths.acid_303.filter,
                InPort::WireParam {
                    wire: bite_w,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.16,
                range: Some((0.65, 0.95)),
                curve: WireCurve::Linear,
            },
        )?;
    }
    if let Some(diode) = synths.acid_303.drive {
        g.connect_wire(
            (m1_acid, OutPort::Out),
            (diode, InPort::Param(DRIVE_AMOUNT)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.28,
                range: Some((0.18, 0.72)),
                curve: WireCurve::Linear,
            },
        )?;
    }

    let m2_fold = g.insert_node(
        "M2 Fold Grit",
        NodeBody::Macro(MacroSpec {
            value: 0.42,
            bipolar: false,
        }),
    )?;
    if let Some(fold) = synths.fold_bass.drive {
        g.connect_wire(
            (m2_fold, OutPort::Out),
            (fold, InPort::Param(DRIVE_AMOUNT)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.34,
                range: Some((0.18, 0.78)),
                curve: WireCurve::Linear,
            },
        )?;
        g.connect_wire(
            (m2_fold, OutPort::Out),
            (fold, InPort::Param(DRIVE_TONE)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.22,
                range: Some((0.35, 0.85)),
                curve: WireCurve::Linear,
            },
        )?;
    }
    g.connect_wire(
        (m2_fold, OutPort::Out),
        (synths.fold_bass.filter, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.24,
            range: Some((0.25, 0.76)),
            curve: WireCurve::Exp,
        },
    )?;

    let m3_dub = g.insert_node(
        "M3 Dub Throw",
        NodeBody::Macro(MacroSpec {
            value: 0.28,
            bipolar: false,
        }),
    )?;
    for (dst, send_w) in [(dub_bus, stab_dub_send), (ping_bus, acid_ping_send)] {
        g.connect_wire(
            (m3_dub, OutPort::Out),
            (
                dst,
                InPort::WireParam {
                    wire: send_w,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.26,
                range: Some((0.52, 0.92)),
                curve: WireCurve::SCurve,
            },
        )?;
    }
    g.connect_wire(
        (m3_dub, OutPort::Out),
        (dub_delay, InPort::Param(DELAY_FEEDBACK)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.24,
            range: Some((0.35, 0.82)),
            curve: WireCurve::Linear,
        },
    )?;

    let m4_808 = g.insert_node(
        "M4 808 Pitch",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: true,
        }),
    )?;
    for smp in [synths.tr808.cb.sampler, synths.tr808.lc.sampler] {
        g.connect_wire(
            (m4_808, OutPort::Out),
            (smp, InPort::Param(SAMPLER_COARSE)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.18,
                range: Some((0.30, 0.70)),
                curve: WireCurve::Linear,
            },
        )?;
    }
    g.connect_wire(
        (m4_808, OutPort::Out),
        (synths.tr808.cb.filter, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.20,
            range: Some((0.45, 0.95)),
            curve: WireCurve::Linear,
        },
    )?;

    let m5_909 = g.insert_node(
        "M5 909 Air",
        NodeBody::Macro(MacroSpec {
            value: 0.52,
            bipolar: false,
        }),
    )?;
    for flt in [synths.tr909.ch.filter, synths.tr909.oh.filter] {
        g.connect_wire(
            (m5_909, OutPort::Out),
            (flt, InPort::Param(FILTER_CUTOFF)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.18,
                range: Some((0.60, 0.99)),
                curve: WireCurve::Linear,
            },
        )?;
    }
    g.connect_wire(
        (m5_909, OutPort::Out),
        (rhythm_eq, InPort::Param(EQ_HIGH)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.16,
            range: Some((0.45, 0.76)),
            curve: WireCurve::Linear,
        },
    )?;

    let m6_gate = g.insert_node(
        "M6 Pad Gate",
        NodeBody::Macro(MacroSpec {
            value: 0.45,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m6_gate, OutPort::Out),
        (pad_gate, InPort::Param(FILTER_CUTOFF)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.30,
            range: Some((0.28, 0.96)),
            curve: WireCurve::Exp,
        },
    )?;
    g.connect_wire(
        (m6_gate, OutPort::Out),
        (pad_gate, InPort::Param(FILTER_RES)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: -0.22,
            range: Some((0.12, 0.52)),
            curve: WireCurve::Linear,
        },
    )?;

    let m7_wide = g.insert_node(
        "M7 Wide Field",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m7_wide, OutPort::Out),
        (stab_chorus, InPort::Param(CHORUS_WIDTH)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.18,
            range: Some((0.50, 1.0)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m7_wide, OutPort::Out),
        (stab_chorus, InPort::Param(CHORUS_MIX)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.16,
            range: Some((0.25, 0.65)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m7_wide, OutPort::Out),
        (stab_chan, InPort::Param(BUS_PAN)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: -0.14,
            range: Some((0.22, 0.50)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m7_wide, OutPort::Out),
        (pad_chan, InPort::Param(BUS_PAN)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.14,
            range: Some((0.50, 0.78)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m7_wide, OutPort::Out),
        (room_rev, InPort::Param(REVERB_WIDTH)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.14,
            range: Some((0.65, 1.0)),
            curve: WireCurve::Linear,
        },
    )?;

    let m8_glue = g.insert_node(
        "M8 Bus Glue",
        NodeBody::Macro(MacroSpec {
            value: 0.44,
            bipolar: false,
        }),
    )?;
    g.connect_wire(
        (m8_glue, OutPort::Out),
        (perc_comp, InPort::Param(COMP_MIX)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.22,
            range: Some((0.40, 0.92)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m8_glue, OutPort::Out),
        (perc_tape, InPort::Param(DRIVE_AMOUNT)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.20,
            range: Some((0.12, 0.52)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m8_glue, OutPort::Out),
        (rhythm_glue, InPort::Param(COMP_THRESHOLD)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: -0.18,
            range: Some((0.48, 0.76)),
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (m8_glue, OutPort::Out),
        (rhythm_glue, InPort::Param(COMP_MAKEUP)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.10,
            range: Some((0.20, 0.42)),
            curve: WireCurve::Linear,
        },
    )?;

    // -------------------------------------------------------------------------
    // 6. Score Structure (6 Sections × 8 Bars = 48 Bars)
    // -------------------------------------------------------------------------
    let sec_boot = project.start_section;
    g.node_mut(sec_boot).unwrap().name = "Boot".into();
    g.node_mut(sec_boot).unwrap().body = NodeBody::Section(SectionSpec {
        bars: 8,
        deltas: vec![
            SectionDelta::pin(ParamTarget::node(m2_fold, MACRO_VAL), 0.28),
            SectionDelta::pin(ParamTarget::node(m3_dub, MACRO_VAL), 0.48),
        ],
        ..SectionSpec::default()
    });
    g.connect_wire(
        (pats.harmony, OutPort::Out),
        (sec_boot, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [
        pats.electro_kick,
        pats.groove_808,
        pats.electro_stabs,
        pats.fold_tease,
    ] {
        activate(g, sec_boot, gen_nid)?;
    }

    let sec_circuit = g.insert_node(
        "Circuit",
        NodeBody::Section(SectionSpec {
            bars: 8,
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_acid, MACRO_VAL), 0.26),
                SectionDelta::pin(ParamTarget::node(m2_fold, MACRO_VAL), 0.48),
                SectionDelta::pin(ParamTarget::node(m3_dub, MACRO_VAL), 0.26),
            ],
            ..SectionSpec::default()
        }),
    )?;
    g.connect_wire(
        (pats.harmony, OutPort::Out),
        (sec_circuit, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [
        pats.electro_kick,
        pats.groove_808,
        pats.groove_909,
        pats.fold_groove,
        pats.electro_stabs,
        pats.acid_tease,
        pats.oh_sweep_curve,
    ] {
        activate(g, sec_circuit, gen_nid)?;
    }

    let sec_acid = g.insert_node(
        "Acid Line",
        NodeBody::Section(SectionSpec {
            bars: 8,
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_acid, MACRO_VAL), 0.62),
                SectionDelta::pin(ParamTarget::node(m2_fold, MACRO_VAL), 0.56),
                SectionDelta::pin(ParamTarget::node(m6_gate, MACRO_VAL), 0.52),
            ],
            ..SectionSpec::default()
        }),
    )?;
    g.connect_wire(
        (pats.harmony, OutPort::Out),
        (sec_acid, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [
        pats.electro_kick,
        pats.groove_808,
        pats.tuned_congas,
        pats.groove_909,
        pats.tom_turnaround,
        pats.fold_groove,
        pats.acid_main,
        pats.gate_pad_chords,
        pats.pad_gate_curve,
        pats.oh_sweep_curve,
    ] {
        activate(g, sec_acid, gen_nid)?;
    }

    let sec_overload = g.insert_node(
        "Overload",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_acid),
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_acid, MACRO_VAL), 0.88),
                SectionDelta::pin(ParamTarget::node(m2_fold, MACRO_VAL), 0.72),
                SectionDelta::pin(ParamTarget::node(m3_dub, MACRO_VAL), 0.58),
                SectionDelta::pin(ParamTarget::node(m8_glue, MACRO_VAL), 0.64),
            ],
            ..SectionSpec::default()
        }),
    )?;
    suppress(g, sec_overload, pats.electro_kick)?;
    suppress(g, sec_overload, pats.acid_main)?;
    for gen_nid in [
        pats.overload_kick,
        pats.acid_overload,
        pats.cowbell_euclid,
        pats.ride_euclid,
        pats.electro_stabs,
    ] {
        activate(g, sec_overload, gen_nid)?;
    }

    let sec_vdrop = g.insert_node(
        "Voltage Drop",
        NodeBody::Section(SectionSpec {
            bars: 8,
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_acid, MACRO_VAL), 0.54),
                SectionDelta::pin(ParamTarget::node(m3_dub, MACRO_VAL), 0.72),
                SectionDelta::pin(ParamTarget::node(m4_808, MACRO_VAL), 0.62),
                SectionDelta::pin(ParamTarget::node(m6_gate, MACRO_VAL), 0.78),
            ],
            ..SectionSpec::default()
        }),
    )?;
    g.connect_wire(
        (pats.harmony, OutPort::Out),
        (sec_vdrop, InPort::HarmonyIn),
        WirePayload::signal_default(),
    )?;
    for gen_nid in [
        pats.drop_pulse_kick,
        pats.tuned_congas,
        pats.cowbell_euclid,
        pats.gate_pad_chords,
        pats.pad_gate_curve,
        pats.acid_main,
        pats.snare_roll_909,
    ] {
        activate(g, sec_vdrop, gen_nid)?;
    }

    let sec_surge = g.insert_node(
        "Surge & Out",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_overload),
            deltas: vec![
                SectionDelta::pin(ParamTarget::node(m1_acid, MACRO_VAL), 0.82),
                SectionDelta::pin(ParamTarget::node(m2_fold, MACRO_VAL), 0.66),
                SectionDelta::pin(ParamTarget::node(m3_dub, MACRO_VAL), 0.64),
                SectionDelta::pin(ParamTarget::node(m7_wide, MACRO_VAL), 0.68),
            ],
            ..SectionSpec::default()
        }),
    )?;

    for (from_sec, to_sec) in [
        (sec_boot, sec_circuit),
        (sec_circuit, sec_acid),
        (sec_acid, sec_overload),
        (sec_overload, sec_vdrop),
        (sec_vdrop, sec_surge),
    ] {
        g.connect_wire(
            (from_sec, OutPort::Out),
            (to_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )?;
    }

    Ok(())
}
