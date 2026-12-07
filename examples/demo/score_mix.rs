//! Console mixing buses, studio FX chains, `SidechainTrig` ducking, 6 multi-target `Macro`s
//! driven by 64-bar `CurveClock::Song` arcs, and the 64-bar `Section` `Δ` + `VoltaPass` +
//! `LoopBack` score roadmap for **"Afterglow"**.

use super::patterns::AfterglowPatterns;
use super::synths::{AfterglowSynths, FILTER_CUTOFF, FILTER_DRIVE, FILTER_RES, VCA_GAIN, VCO_TUNE};
use anyhow::{Context, Result};
use cadence_core::dsp::{db_to_lin, log_to_norm};
use cadence_core::graph::{
    ActivationSpec, BusSpec, CombineMode, InPort, MacroSpec, NodeBody, NodeId, OutPort, ParamId,
    Project, ProjectGraph, ScoreEdge, SectionSpec, WireCurve, WireId, WirePayload, WIRE_AMOUNT_MAX,
    WIRE_AMOUNT_MIN, WIRE_PARAM_AMOUNT,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, EqPatch, LimiterPatch,
    ReverbPatch,
};
use cadence_core::rack::{DriveModule, FilterMode, FilterModule};

const MACRO_VAL: ParamId = MacroSpec::PARAM_VALUE;
const EQ_HIGH: ParamId = EqPatch::PARAM_HIGH;
const DELAY_FEEDBACK: ParamId = DelayPatch::PARAM_FEEDBACK;
const REVERB_SIZE: ParamId = ReverbPatch::PARAM_SIZE;
const REVERB_DECAY: ParamId = ReverbPatch::PARAM_DECAY;
const REVERB_DAMPING: ParamId = ReverbPatch::PARAM_DAMPING;
const DRIVE_AMOUNT: ParamId = DriveModule::PARAM_DRIVE;
const DRIVE_MIX: ParamId = DriveModule::PARAM_MIX;
const FILTER_ENV_AMOUNT: ParamId = FilterModule::PARAM_ENV_AMOUNT;

#[inline]
fn cutoff_norm(hz: f32) -> f32 {
    log_to_norm(hz, 20.0, 20_000.0)
}

#[inline]
fn res_norm(res: f32) -> f32 {
    (res / 0.95).clamp(0.0, 1.0)
}

#[inline]
fn wire_amt_norm(native_amount: f32) -> f32 {
    ((native_amount - WIRE_AMOUNT_MIN) / (WIRE_AMOUNT_MAX - WIRE_AMOUNT_MIN)).clamp(0.0, 1.0)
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

fn bind_macro_param(
    g: &mut ProjectGraph,
    mac: NodeId,
    dst: NodeId,
    param: ParamId,
    lo_norm: f32,
    hi_norm: f32,
) -> Result<()> {
    let (lo, hi, amount) = if lo_norm <= hi_norm {
        (lo_norm, hi_norm, 1.0)
    } else {
        (hi_norm, lo_norm, -1.0)
    };
    g.connect_wire(
        (mac, OutPort::Out),
        (dst, InPort::Param(param)),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount,
            range: Some((lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0))),
            curve: WireCurve::Linear,
        },
    )?;
    Ok(())
}

fn bind_macro_wire_amount(
    g: &mut ProjectGraph,
    mac: NodeId,
    wire: WireId,
    lo_native: f32,
    hi_native: f32,
) -> Result<()> {
    let dst = g.wire(wire).context("Missing target wire")?.to.0;
    let lo = wire_amt_norm(lo_native);
    let hi = wire_amt_norm(hi_native);
    let (rlo, rhi, amount) = if lo <= hi {
        (lo, hi, 1.0)
    } else {
        (hi, lo, -1.0)
    };
    g.connect_wire(
        (mac, OutPort::Out),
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
            range: Some((rlo, rhi)),
            curve: WireCurve::Linear,
        },
    )?;
    Ok(())
}

fn drive_set(g: &mut ProjectGraph, curve: NodeId, dst: NodeId, param: ParamId) -> Result<()> {
    g.connect_wire(
        (curve, OutPort::Out),
        (dst, InPort::Param(param)),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount: 1.0,
            range: None,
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

fn activate_spec(
    g: &mut ProjectGraph,
    sec: NodeId,
    target: NodeId,
    spec: ActivationSpec,
) -> Result<()> {
    g.connect_wire(
        (sec, OutPort::Activate),
        (target, InPort::ScoreActivate),
        WirePayload::activate(spec),
    )?;
    Ok(())
}

fn activate_win(
    g: &mut ProjectGraph,
    sec: NodeId,
    target: NodeId,
    start: u16,
    end: u16,
) -> Result<()> {
    activate_spec(
        g,
        sec,
        target,
        ActivationSpec::full().with_window(start, end),
    )
}

fn suppress(g: &mut ProjectGraph, sec: NodeId, target: NodeId) -> Result<()> {
    activate_spec(g, sec, target, ActivationSpec::suppressed())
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
    // 1. Studio Master Chain (3 owned inserts on `Master`)
    // -------------------------------------------------------------------------
    let master_comp = g.insert_node(
        "Master Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -12.0,
            ratio: 1.8,
            attack_ms: 25.0,
            release_ms: 85.0,
            makeup_db: 0.6,
            mix: 0.65,
        }),
    )?;
    let master_eq = g.insert_node(
        "Master Air",
        NodeBody::Eq(EqPatch {
            hpf_hz: 28.0,
            low_db: 0.6,
            mid_db: -0.4,
            mid_hz: 600.0,
            mid_q: 0.8,
            high_db: 1.0,
        }),
    )?;
    let master_limiter = g.insert_node(
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -0.8,
            input_drive_db: 2.2,
            release_ms: 45.0,
            mix: 1.0,
        }),
    )?;
    g.attach_bus_insert(master_bus, master_comp, None)?;
    g.attach_bus_insert(master_bus, master_eq, None)?;
    g.attach_bus_insert(master_bus, master_limiter, None)?;

    // -------------------------------------------------------------------------
    // 2. Console Group & Return Buses (`Drums`, `Music`, `Echo`, `Hall`, `Bass Bus`, `FX Sweep Bus`)
    // -------------------------------------------------------------------------
    // Drums Group (gain 0.76, 3 owned inserts)
    let mut drums_spec = BusSpec::group();
    drums_spec.gain = 0.76;
    let drums_bus = g.insert_node("Drums", NodeBody::Bus(drums_spec))?;
    let drum_glue = g.insert_node(
        "Drum Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -12.0,
            ratio: 2.6,
            attack_ms: 26.0,
            release_ms: 60.0,
            makeup_db: 0.8,
            mix: 0.65,
        }),
    )?;
    let drum_tape = g.insert_node(
        "Drum Tape",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.30,
            asymmetry: 0.0,
            tone_hz: 15_000.0,
            output_db: 0.0,
            mix: 0.30,
        }),
    )?;
    let drum_punch = g.insert_node(
        "Drum Punch",
        NodeBody::Eq(EqPatch {
            hpf_hz: 30.0,
            low_db: 1.4,
            mid_db: -1.8,
            mid_hz: 360.0,
            mid_q: 1.2,
            high_db: 1.6,
        }),
    )?;
    g.attach_bus_insert(drums_bus, drum_glue, None)?;
    g.attach_bus_insert(drums_bus, drum_tape, None)?;
    g.attach_bus_insert(drums_bus, drum_punch, None)?;
    connect_audio(g, drums_bus, master_bus)?;

    // Music Group (gain 0.76, duck 0.80 / 135 ms, 3 owned inserts: Filter + Compressor + EQ)
    let mut music_spec = BusSpec::group();
    music_spec.gain = 0.76;
    music_spec.duck_depth = 0.80;
    music_spec.duck_release_ms = 135.0;
    let music_bus = g.insert_node("Music", NodeBody::Bus(music_spec))?;
    let music_filter = g.insert_node(
        "Music Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 18_000.0,
            resonance: 0.10,
            drive: 0.06,
            mix: 1.0,
            env_pattern: 8,
            env_amount: 0.0,
            env_decay_ms: 165.0,
            ..FilterModule::default()
        }),
    )?;
    let music_glue = g.insert_node(
        "Music Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -14.0,
            ratio: 2.2,
            attack_ms: 16.0,
            release_ms: 80.0,
            makeup_db: 0.6,
            mix: 0.60,
        }),
    )?;
    let music_carve = g.insert_node(
        "Music Carve",
        NodeBody::Eq(EqPatch {
            hpf_hz: 160.0,
            low_db: -2.2,
            mid_db: -1.6,
            mid_hz: 420.0,
            mid_q: 1.0,
            high_db: 1.4,
        }),
    )?;
    g.attach_bus_insert(music_bus, music_filter, None)?;
    g.attach_bus_insert(music_bus, music_glue, None)?;
    g.attach_bus_insert(music_bus, music_carve, None)?;
    connect_audio(g, music_bus, master_bus)?;
    // Wire `Gate Pulse` rhythm into `Music Filter` trigger input for Build #2 trance gate!
    g.connect_wire(
        (pats.gate_pulse, OutPort::Out),
        (music_filter, InPort::TrigIn),
        WirePayload::events_default(),
    )?;

    // Echo Return (gain 0.84, 2 owned inserts)
    let mut echo_spec = BusSpec::aux_return();
    echo_spec.gain = 0.84;
    let echo_bus = g.insert_node("Echo", NodeBody::Bus(echo_spec))?;
    let echo_delay = g.insert_node(
        "Dotted 8th",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 3.0,
            feedback: 0.36,
            mix: 1.0,
        }),
    )?;
    let echo_sculpt = g.insert_node(
        "Echo Sculpt",
        NodeBody::Eq(EqPatch {
            hpf_hz: 450.0,
            low_db: -4.0,
            mid_db: -1.5,
            mid_hz: 1_400.0,
            mid_q: 0.9,
            high_db: -0.4,
        }),
    )?;
    g.attach_bus_insert(echo_bus, echo_delay, None)?;
    g.attach_bus_insert(echo_bus, echo_sculpt, None)?;
    connect_audio(g, echo_bus, master_bus)?;

    // Hall Return (gain 0.96, duck 0.86 / 175 ms, 2 owned inserts)
    let mut hall_spec = BusSpec::aux_return();
    hall_spec.gain = 0.96;
    hall_spec.duck_depth = 0.86;
    hall_spec.duck_release_ms = 175.0;
    let hall_bus = g.insert_node("Hall", NodeBody::Bus(hall_spec))?;
    let sky_hall = g.insert_node(
        "Sky Hall",
        NodeBody::Reverb(ReverbPatch {
            size: 0.78,
            decay_seconds: 3.4,
            damping_hz: 5_200.0,
            predelay_ms: 24.0,
            width: 0.96,
            mix: 1.0,
        }),
    )?;
    let hall_sculpt = g.insert_node(
        "Hall Sculpt",
        NodeBody::Eq(EqPatch {
            hpf_hz: 380.0,
            low_db: -5.0,
            mid_db: -2.0,
            mid_hz: 800.0,
            mid_q: 0.8,
            high_db: 1.8,
        }),
    )?;
    g.attach_bus_insert(hall_bus, sky_hall, None)?;
    g.attach_bus_insert(hall_bus, hall_sculpt, None)?;
    connect_audio(g, hall_bus, master_bus)?;

    // Bass Bus (direct to Master, gain 0.58, duck 0.82 / 84 ms, 2 owned inserts)
    let mut bass_bus_spec = BusSpec::group();
    bass_bus_spec.gain = 0.58;
    bass_bus_spec.duck_depth = 0.82;
    bass_bus_spec.duck_release_ms = 84.0;
    let bass_bus = g.insert_node("Bass Bus", NodeBody::Bus(bass_bus_spec))?;
    let bass_drive = g.insert_node(
        "Bass Drive",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.38,
            asymmetry: 0.0,
            tone_hz: 2_400.0,
            output_db: 0.0,
            mix: 0.42,
        }),
    )?;
    let bass_sculpt = g.insert_node(
        "Bass Sculpt",
        NodeBody::Eq(EqPatch {
            hpf_hz: 32.0,
            low_db: 2.2,
            mid_db: -1.0,
            mid_hz: 340.0,
            mid_q: 1.0,
            high_db: 2.0,
        }),
    )?;
    g.attach_bus_insert(bass_bus, bass_drive, None)?;
    g.attach_bus_insert(bass_bus, bass_sculpt, None)?;
    connect_audio(g, synths.bass.out_node, bass_bus)?;
    connect_audio(g, bass_bus, master_bus)?;

    // FX Sweep Bus (direct to Master, gain 0.54 automated by Sweep Gain Arc, duck 0.72 / 110 ms)
    let mut sweep_bus_spec = BusSpec::group();
    sweep_bus_spec.gain = 0.54;
    sweep_bus_spec.duck_depth = 0.72;
    sweep_bus_spec.duck_release_ms = 110.0;
    let sweep_bus = g.insert_node("FX Sweep Bus", NodeBody::Bus(sweep_bus_spec))?;
    let sweep_sculpt = g.insert_node(
        "Sweep Sculpt",
        NodeBody::Eq(EqPatch {
            hpf_hz: 180.0,
            low_db: -3.0,
            mid_db: -1.2,
            mid_hz: 1_600.0,
            mid_q: 0.9,
            high_db: 2.0,
        }),
    )?;
    g.attach_bus_insert(sweep_bus, sweep_sculpt, None)?;
    connect_audio(g, synths.fx_sweep.out_node, sweep_bus)?;
    connect_audio(g, sweep_bus, master_bus)?;
    connect_send(g, sweep_bus, hall_bus, 0.50)?;
    connect_send(g, sweep_bus, echo_bus, 0.28)?;

    // -------------------------------------------------------------------------
    // 3. Per-Instrument Channel Inserts, Bus Routing & Aux Sends
    // -------------------------------------------------------------------------
    // Kick -> Kick Sculpt EQ -> Drums
    let kick_sculpt = g.insert_node(
        "Kick Sculpt",
        NodeBody::Eq(EqPatch {
            hpf_hz: 32.0,
            low_db: 1.8,
            mid_db: -2.2,
            mid_hz: 280.0,
            mid_q: 1.3,
            high_db: 1.8,
        }),
    )?;
    connect_audio(g, synths.kick.out_node, kick_sculpt)?;
    connect_audio(g, kick_sculpt, drums_bus)?;

    // EDM Kit Bus -> Drums + sends to Hall (0.14) & Echo (0.08)
    connect_audio(g, synths.edm_kit.out_bus, drums_bus)?;
    let kit_hall_send = connect_send(g, synths.edm_kit.out_bus, hall_bus, 0.14)?;
    connect_send(g, synths.edm_kit.out_bus, echo_bus, 0.08)?;

    // Perc -> Drums + sends to Echo (0.30) & Hall (0.18)
    connect_audio(g, synths.perc.out_node, drums_bus)?;
    connect_send(g, synths.perc.out_node, echo_bus, 0.30)?;
    connect_send(g, synths.perc.out_node, hall_bus, 0.18)?;

    // Chords -> Wide Chorus -> Chord Warmth EQ -> Music + send to Hall (0.28)
    let wide_chorus = g.insert_node(
        "Wide Chorus",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 0.30,
            depth: 0.24,
            width: 1.0,
            mix: 0.16,
        }),
    )?;
    let chord_warmth = g.insert_node(
        "Chord Warmth",
        NodeBody::Eq(EqPatch {
            hpf_hz: 210.0,
            low_db: -3.2,
            mid_db: -3.4,
            mid_hz: 2_300.0,
            mid_q: 1.0,
            high_db: 2.0,
        }),
    )?;
    connect_audio(g, synths.supersaw.out_node, wide_chorus)?;
    connect_audio(g, wide_chorus, chord_warmth)?;
    connect_audio(g, chord_warmth, music_bus)?;
    let chords_hall_send = connect_send(g, chord_warmth, hall_bus, 0.28)?;

    // Lead -> Lead Presence EQ -> Music + sends to Echo (0.30) & Hall (0.28)
    let lead_presence = g.insert_node(
        "Lead Presence",
        NodeBody::Eq(EqPatch {
            hpf_hz: 320.0,
            low_db: -3.2,
            mid_db: 0.8,
            mid_hz: 3_400.0,
            mid_q: 1.0,
            high_db: 2.4,
        }),
    )?;
    connect_audio(g, synths.lead.out_node, lead_presence)?;
    connect_audio(g, lead_presence, music_bus)?;
    let lead_echo_send = connect_send(g, lead_presence, echo_bus, 0.30)?;
    let lead_hall_send = connect_send(g, lead_presence, hall_bus, 0.28)?;

    // Arp -> Music + sends to Echo (0.42) & Hall (0.28)
    connect_audio(g, synths.arp.out_node, music_bus)?;
    connect_send(g, synths.arp.out_node, echo_bus, 0.42)?;
    connect_send(g, synths.arp.out_node, hall_bus, 0.28)?;

    // Bell -> Music + sends to Echo (0.46) & Hall (0.44)
    connect_audio(g, synths.bell.out_node, music_bus)?;
    connect_send(g, synths.bell.out_node, echo_bus, 0.46)?;
    connect_send(g, synths.bell.out_node, hall_bus, 0.44)?;

    // -------------------------------------------------------------------------
    // 4. Sidechain Ducking (5 `Events -> SidechainTrig` connections)
    // -------------------------------------------------------------------------
    // Kick 4x4 -> Music (0.80 / 135 ms), Bass Bus (0.82 / 84 ms), Hall (0.86 / 175 ms), FX Sweep Bus (0.72 / 110 ms)
    for dst_bus in [music_bus, bass_bus, hall_bus, sweep_bus] {
        g.connect_wire(
            (pats.kick_4x4, OutPort::Out),
            (dst_bus, InPort::SidechainTrig),
            WirePayload::signal_default(),
        )?;
    }
    // Kick Build -> Music (effective depth 0.80 * 0.625 = 0.50)
    g.connect_wire(
        (pats.kick_build, OutPort::Out),
        (music_bus, InPort::SidechainTrig),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.50 / 0.80,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    // -------------------------------------------------------------------------
    // 5. Six Multi-Target Project Macros (`M1..M6`) & 64-Bar Song Automations
    // -------------------------------------------------------------------------
    // M1: Filter Lift (automated across 64 bars by `Filter Lift Arc`)
    let m1_lift = g.insert_node(
        "M1 Filter Lift",
        NodeBody::Macro(MacroSpec {
            value: 0.60,
            bipolar: false,
        }),
    )?;
    drive_set(g, pats.filter_lift_arc, m1_lift, MACRO_VAL)?;
    bind_macro_param(
        g,
        m1_lift,
        synths.supersaw.filter,
        FILTER_CUTOFF,
        cutoff_norm(520.0),
        0.90,
    )?;
    bind_macro_param(
        g,
        m1_lift,
        synths.lead.filter,
        FILTER_CUTOFF,
        cutoff_norm(950.0),
        0.89,
    )?;
    bind_macro_param(
        g,
        m1_lift,
        synths.arp.filter,
        FILTER_CUTOFF,
        cutoff_norm(850.0),
        cutoff_norm(8_400.0),
    )?;
    bind_macro_param(
        g,
        m1_lift,
        synths.supersaw.filter,
        FILTER_RES,
        res_norm(0.12),
        res_norm(0.24),
    )?;

    // M2: Drop Wash (automated across 64 bars by `Drop Wash Arc`)
    let m2_wash = g.insert_node(
        "M2 Drop Wash",
        NodeBody::Macro(MacroSpec {
            value: 0.25,
            bipolar: false,
        }),
    )?;
    drive_set(g, pats.drop_wash_arc, m2_wash, MACRO_VAL)?;
    bind_macro_wire_amount(g, m2_wash, chords_hall_send, 0.22, 0.72)?;
    bind_macro_wire_amount(g, m2_wash, lead_hall_send, 0.28, 0.68)?;
    bind_macro_wire_amount(g, m2_wash, lead_echo_send, 0.32, 0.64)?;
    bind_macro_wire_amount(g, m2_wash, kit_hall_send, 0.12, 0.44)?;
    bind_macro_param(
        g,
        m2_wash,
        echo_delay,
        DELAY_FEEDBACK,
        0.32 / 0.88,
        0.60 / 0.88,
    )?;

    // M3: Kit Crisp (playable live at 72%)
    let m3_crisp = g.insert_node(
        "M3 Kit Crisp",
        NodeBody::Macro(MacroSpec {
            value: 0.72,
            bipolar: false,
        }),
    )?;
    bind_macro_param(
        g,
        m3_crisp,
        synths.edm_kit.master_filter,
        FILTER_CUTOFF,
        cutoff_norm(2_200.0),
        cutoff_norm(20_000.0),
    )?;
    bind_macro_param(
        g,
        m3_crisp,
        synths.edm_kit.ch.filter,
        FILTER_CUTOFF,
        cutoff_norm(4_200.0),
        cutoff_norm(20_000.0),
    )?;
    bind_macro_param(
        g,
        m3_crisp,
        synths.edm_kit.oh.filter,
        FILTER_CUTOFF,
        cutoff_norm(5_000.0),
        cutoff_norm(20_000.0),
    )?;
    bind_macro_param(
        g,
        m3_crisp,
        drum_punch,
        EQ_HIGH,
        (-3.0 + 12.0) / 24.0,
        (3.5 + 12.0) / 24.0,
    )?;

    // M4: Bass Grit (playable live at 45%)
    let m4_grit = g.insert_node(
        "M4 Bass Grit",
        NodeBody::Macro(MacroSpec {
            value: 0.45,
            bipolar: false,
        }),
    )?;
    bind_macro_param(
        g,
        m4_grit,
        synths.bass.filter,
        FILTER_CUTOFF,
        cutoff_norm(280.0),
        cutoff_norm(2_400.0),
    )?;
    bind_macro_param(g, m4_grit, synths.bass.filter, FILTER_DRIVE, 0.10, 0.65)?;
    bind_macro_param(g, m4_grit, bass_drive, DRIVE_AMOUNT, 0.15, 0.78)?;
    bind_macro_param(g, m4_grit, bass_drive, DRIVE_MIX, 0.20, 0.75)?;

    // M5: Space Air (playable live at 44%)
    let m5_air = g.insert_node(
        "M5 Space Air",
        NodeBody::Macro(MacroSpec {
            value: 0.44,
            bipolar: false,
        }),
    )?;
    bind_macro_param(
        g,
        m5_air,
        sky_hall,
        REVERB_DECAY,
        (1.8 - 0.2) / 11.8,
        (5.6 - 0.2) / 11.8,
    )?;
    bind_macro_param(
        g,
        m5_air,
        sky_hall,
        REVERB_DAMPING,
        log_to_norm(2_400.0, 500.0, 18_000.0),
        log_to_norm(11_000.0, 500.0, 18_000.0),
    )?;
    bind_macro_param(g, m5_air, sky_hall, REVERB_SIZE, 0.54, 0.96)?;
    if let Some(fm_wire) = synths.bell.extra_wire {
        bind_macro_wire_amount(g, m5_air, fm_wire, 0.08 / 0.35, 0.45 / 0.35)?;
    }

    // M6: Gate Pump (automated on Build #2 by `Gate Pump Arc`)
    let m6_gate = g.insert_node(
        "M6 Gate Pump",
        NodeBody::Macro(MacroSpec {
            value: 0.0,
            bipolar: false,
        }),
    )?;
    drive_set(g, pats.gate_pump_arc, m6_gate, MACRO_VAL)?;
    // Inverted cutoff sweep: 18 kHz transparent at 0% -> 1.8 kHz pulsing floor at 100%
    bind_macro_param(
        g,
        m6_gate,
        music_filter,
        FILTER_CUTOFF,
        cutoff_norm(18_000.0),
        cutoff_norm(1_800.0),
    )?;
    bind_macro_param(
        g,
        m6_gate,
        music_filter,
        FILTER_ENV_AMOUNT,
        (0.0 + 4.0) / 8.0,
        (3.0 + 4.0) / 8.0,
    )?;
    bind_macro_param(
        g,
        m6_gate,
        music_filter,
        FILTER_RES,
        res_norm(0.10),
        res_norm(0.42),
    )?;

    // FX Sweep 64-bar Song-clock automations (Cutoff, Pitch on both VCOs, Bus Gain)
    drive_set(
        g,
        pats.sweep_cutoff_arc,
        synths.fx_sweep.filter,
        FILTER_CUTOFF,
    )?;
    for vco in std::iter::once(synths.fx_sweep.pitch_in).chain(synths.fx_sweep.pitch_in_b) {
        g.connect_wire(
            (pats.sweep_pitch_arc, OutPort::Out),
            (vco, InPort::Param(VCO_TUNE)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.5,
                range: None,
                curve: WireCurve::Linear,
            },
        )?;
    }
    // Linear multiplicative envelope on `Sweep VCA.Gain` (0..db_to_lin(-3 dB)), preserving
    // the static 0.54 bus fader trim and exact linear gain ramp.
    g.connect_wire(
        (pats.sweep_gain_arc, OutPort::Out),
        (synths.fx_sweep.out_node, InPort::Param(VCA_GAIN)),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount: 1.0,
            range: Some((0.0, db_to_lin(-3.0) / 2.0)),
            curve: WireCurve::Linear,
        },
    )?;

    // Drop Rim pan motion (`Rim Pan Motion` curve -> `RS Pan` bus pan, activated in Drop & Climax)
    if let Some(rs_pan_bus) = synths.edm_kit.rs.pan_bus {
        g.connect_wire(
            (pats.rim_pan_motion, OutPort::Out),
            (rs_pan_bus, InPort::Param(BusSpec::PARAM_PAN)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 1.0,
                range: None,
                curve: WireCurve::Linear,
            },
        )?;
    }

    // -------------------------------------------------------------------------
    // 6. Score Structure (64 Bars: 7 Section Nodes -> 8 × 8-Bar Unrolled Spans)
    //    Intro -> Hook Tease [Δ Intro] -> Build -(Volta 1)-> Drop -> Breakdown [Δ Intro]
    //                                       ^---(LoopBack 1)----------'
    //    Build (pass 2) -(Volta 2)-> Climax [Δ Drop] -> Outro [Δ Intro]
    // -------------------------------------------------------------------------
    // S1: Intro (bars 1–8) — bars 1–4 quiet pad only, bars 5–8 Warm Sub & Arp Shimmer enter
    let sec_intro = project.start_section;
    g.node_mut(sec_intro).unwrap().name = "Intro".into();
    g.node_mut(sec_intro).unwrap().body = NodeBody::Section(SectionSpec {
        bars: 8,
        ..SectionSpec::default()
    });
    activate(g, sec_intro, pats.lush_pad)?;
    activate_win(g, sec_intro, pats.arp_shimmer, 64, 128)?;
    activate_win(g, sec_intro, pats.warm_sub, 64, 128)?;

    // S2: Hook Tease [Δ Intro] (bars 9–16)
    let sec_tease = g.insert_node(
        "Hook Tease",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_intro),
            ..SectionSpec::default()
        }),
    )?;
    activate(g, sec_tease, pats.arp_shimmer)?; // full bars 9–16
    suppress(g, sec_tease, pats.warm_sub)?;
    activate(g, sec_tease, pats.hook_tease)?;
    activate(g, sec_tease, pats.rolling_bass_tease)?;
    activate(g, sec_tease, pats.kick_4x4)?;
    activate_win(g, sec_tease, pats.live_hats_soft, 0, 64)?;
    activate_win(g, sec_tease, pats.live_hats_med, 64, 128)?;
    activate_win(g, sec_tease, pats.open_hat_soft, 0, 64)?;
    activate_win(g, sec_tease, pats.open_hat_med, 64, 128)?;
    activate_win(g, sec_tease, pats.rim_soft, 0, 64)?;
    activate_win(g, sec_tease, pats.rim_med, 64, 128)?;
    activate_win(g, sec_tease, pats.backbeat_clap, 64, 128)?;

    // S3 & S6: Build (bars 17–24 pass 1 & bars 41–48 pass 2)
    let sec_build = g.insert_node(
        "Build",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Pre-drop 2-beat breath (`0..120`) on Pad, Arp, Hook Tease, and Build Riser
    activate_win(g, sec_build, pats.lush_pad, 0, 120)?;
    activate_win(g, sec_build, pats.arp_shimmer, 0, 120)?;
    activate_win(g, sec_build, pats.hook_tease, 0, 120)?;
    activate_win(g, sec_build, pats.warm_sub, 0, 64)?;
    activate_win(g, sec_build, pats.kick_build, 64, 128)?;
    activate_win(g, sec_build, pats.live_hats_soft, 0, 64)?;
    activate_win(g, sec_build, pats.open_hat_soft, 0, 64)?;
    activate_win(g, sec_build, pats.rim_soft, 0, 64)?;
    activate_win(g, sec_build, pats.snare_build, 64, 128)?;
    activate_win(g, sec_build, pats.fx_riser, 0, 120)?;
    // Pass 2 overrides: swap `Arp Shimmer` -> 32nd-note `Arp 32nd Lift` & engage `Gate Pulse`!
    activate_spec(
        g,
        sec_build,
        pats.arp_shimmer,
        ActivationSpec::suppressed().with_pass(2),
    )?;
    activate_spec(
        g,
        sec_build,
        pats.arp_32nd_lift,
        ActivationSpec::full().with_window(0, 120).with_pass(2),
    )?;
    activate_spec(
        g,
        sec_build,
        pats.gate_pulse,
        ActivationSpec::full().with_pass(2),
    )?;

    // S4: Drop (bars 25–32, Volta 1)
    let sec_drop = g.insert_node(
        "Drop",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    for target in [
        pats.hook_drop,
        pats.drop_stabs,
        pats.arp_shimmer,
        pats.rolling_bass,
        pats.kick_4x4,
        pats.drop_crash_98,
        pats.drop_backbeat_98,
        pats.live_hats_drop,
        pats.open_hat_drop,
        pats.rim_drop,
        pats.rim_pan_motion,
    ] {
        activate(g, sec_drop, target)?;
    }
    activate_win(g, sec_drop, pats.euclid_perc, 64, 128)?;
    activate_win(g, sec_drop, pats.fx_impact, 0, 64)?;

    // S5: Breakdown [Δ Intro] (bars 33–40)
    let sec_breakdown = g.insert_node(
        "Breakdown",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_intro),
            ..SectionSpec::default()
        }),
    )?;
    activate(g, sec_breakdown, pats.arp_shimmer)?; // full bars 33–40
    activate(g, sec_breakdown, pats.bell_shimmer)?;
    activate_win(g, sec_breakdown, pats.release_crash, 0, 16)?;
    activate_win(g, sec_breakdown, pats.fx_impact, 0, 64)?;

    // S7: Climax [Δ Drop] (bars 49–56, Volta 2)
    let sec_climax = g.insert_node(
        "Climax",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_drop),
            ..SectionSpec::default()
        }),
    )?;
    for dropped in [
        pats.hook_drop,
        pats.arp_shimmer,
        pats.drop_crash_98,
        pats.drop_backbeat_98,
        pats.live_hats_drop,
        pats.open_hat_drop,
        pats.rim_drop,
    ] {
        suppress(g, sec_climax, dropped)?;
    }
    for added in [
        pats.hook_climax,
        pats.arp_32nd_lift,
        pats.bell_shimmer,
        pats.drop_crash_full,
        pats.drop_backbeat_full,
        pats.live_hats_full,
        pats.open_hat_full,
        pats.rim_full,
        pats.climax_ride,
        pats.euclid_perc, // clears Drop's (64, 128) window -> full 8 bars!
    ] {
        activate(g, sec_climax, added)?;
    }

    // S8: Outro [Δ Intro] (bars 57–64) — winds down across bars 57–63, bar 64 clean tail
    let sec_outro = g.insert_node(
        "Outro",
        NodeBody::Section(SectionSpec {
            bars: 8,
            base_section: Some(sec_intro),
            ..SectionSpec::default()
        }),
    )?;
    activate_win(g, sec_outro, pats.lush_pad, 0, 112)?; // bars 57–63 (steps 896..1008)
    activate_win(g, sec_outro, pats.arp_shimmer, 0, 96)?; // bars 57–62 (steps 896..992)
    activate_win(g, sec_outro, pats.warm_sub, 0, 80)?; // bars 57–61 (steps 896..976)
    for target in [
        pats.hook_tease,
        pats.bell_shimmer,
        pats.kick_4x4,
        pats.drop_crash_med,
        pats.backbeat_clap,
        pats.live_hats_med,
    ] {
        activate_win(g, sec_outro, target, 0, 64)?; // bars 57–60 (steps 896..960)
    }

    // Score Roadmap Transitions (`Next`, `VoltaPass`, `LoopBack`)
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
        (sec_drop, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::volta(1)),
    )?;
    g.connect_wire(
        (sec_build, OutPort::Out),
        (sec_climax, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge::volta(2)),
    )?;
    g.connect_wire(
        (sec_drop, OutPort::Out),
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
