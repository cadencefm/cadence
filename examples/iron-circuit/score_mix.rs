//! Nested `Group -> Group` console DAG, 3 dub/room aux returns, owned `BusSpec::inserts`
//! chains, all 8 native DSP processors, all 8 Project `Macro`s (`M1..M8`), `SidechainTrig`
//! kick ducking, song-clock `Curve` automations, and the 48-bar (6 × 8-bar) arrangement for
//! **"Iron Circuit"**.

use super::patterns::IronPatterns;
use super::synths::IronSynths;
use anyhow::{Context, Result};
use cadence_core::graph::{
    ActivationSpec, BusSpec, CombineMode, CurveClock, CurveDomain, CurvePoint, CurveSpec, InPort,
    MacroSpec, NodeBody, NodeId, OutPort, ParamId, Project, ProjectGraph, ScoreEdge, SectionSpec,
    SegmentShape, WireCurve, WireId, WirePayload, WIRE_AMOUNT_MAX, WIRE_AMOUNT_MIN,
    WIRE_PARAM_AMOUNT,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, EqPatch, LimiterPatch,
    ReverbPatch,
};
use cadence_core::rack::{DriveModule, FilterMode, FilterModule, SamplerModule};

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
    // 1. Master Bus Owned Insert Chain (`Master Tape -> Master Tilt -> Master Limiter`)
    // -------------------------------------------------------------------------
    let fx_master_tape = g.insert_node(
        "Master Tape",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.14,
            asymmetry: 0.0,
            tone_hz: 16_800.0,
            output_db: 0.0,
            mix: 0.28,
        }),
    )?;
    let fx_master_eq = g.insert_node(
        "Master Tilt",
        NodeBody::Eq(EqPatch {
            hpf_hz: 26.0,
            low_db: 0.6,
            mid_db: -0.3,
            mid_hz: 360.0,
            mid_q: 0.8,
            high_db: 0.9,
        }),
    )?;
    let fx_master_lim = g.insert_node(
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -0.8,
            input_drive_db: 2.2,
            release_ms: 68.0,
            mix: 1.0,
        }),
    )?;
    g.attach_bus_insert(master_bus, fx_master_tape, None)?;
    g.attach_bus_insert(master_bus, fx_master_eq, None)?;
    g.attach_bus_insert(master_bus, fx_master_lim, None)?;

    // -------------------------------------------------------------------------
    // 2. Three Parallel Return Buses (`Dub Tape`, `PingPong`, `Room`)
    // -------------------------------------------------------------------------
    let mut dub_spec = BusSpec::aux_return();
    dub_spec.gain = 0.68;
    let dub_bus = g.insert_node("Dub Tape", NodeBody::Bus(dub_spec))?;
    let fx_dub_delay = g.insert_node(
        "Dub 3/16",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 3.0,
            feedback: 0.38,
            mix: 1.0,
        }),
    )?;
    let fx_dub_eq = g.insert_node(
        "Dub Filter",
        NodeBody::Eq(EqPatch {
            hpf_hz: 340.0,
            low_db: -4.0,
            mid_db: 0.6,
            mid_hz: 1_200.0,
            mid_q: 0.9,
            high_db: -3.2,
        }),
    )?;
    g.attach_bus_insert(dub_bus, fx_dub_delay, None)?;
    g.attach_bus_insert(dub_bus, fx_dub_eq, None)?;
    connect_audio(g, dub_bus, master_bus)?;

    let mut pp_spec = BusSpec::aux_return();
    pp_spec.gain = 0.64;
    let pp_bus = g.insert_node("PingPong", NodeBody::Bus(pp_spec))?;
    let fx_pp_delay = g.insert_node(
        "PingPong 6/16",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 6.0,
            feedback: 0.36,
            mix: 1.0,
        }),
    )?;
    g.attach_bus_insert(pp_bus, fx_pp_delay, None)?;
    connect_audio(g, pp_bus, master_bus)?;

    let mut room_spec = BusSpec::aux_return();
    room_spec.gain = 0.52;
    let room_bus = g.insert_node("Room", NodeBody::Bus(room_spec))?;
    let fx_room_verb = g.insert_node(
        "Hardware Room",
        NodeBody::Reverb(ReverbPatch {
            size: 0.54,
            decay_seconds: 1.45,
            damping_hz: 4_800.0,
            predelay_ms: 14.0,
            mix: 1.0,
            width: 0.86,
        }),
    )?;
    g.attach_bus_insert(room_bus, fx_room_verb, None)?;
    connect_audio(g, room_bus, master_bus)?;

    // -------------------------------------------------------------------------
    // 3. Nested `Group -> Group` Console DAG (`Percussion -> Rhythm`, `Synths`)
    // -------------------------------------------------------------------------
    let mut rhythm_spec = BusSpec::group();
    rhythm_spec.gain = 0.74;
    let rhythm_bus = g.insert_node("Rhythm", NodeBody::Bus(rhythm_spec))?;
    let fx_rhythm_eq = g.insert_node(
        "Rhythm Sculpt",
        NodeBody::Eq(EqPatch {
            hpf_hz: 28.0,
            low_db: 1.0,
            mid_db: -0.9,
            mid_hz: 320.0,
            mid_q: 0.9,
            high_db: 1.0,
        }),
    )?;
    let fx_rhythm_comp = g.insert_node(
        "Rhythm Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -12.5,
            ratio: 2.2,
            attack_ms: 16.0,
            release_ms: 98.0,
            makeup_db: 0.6,
            mix: 0.62,
        }),
    )?;
    g.attach_bus_insert(rhythm_bus, fx_rhythm_eq, None)?;
    g.attach_bus_insert(rhythm_bus, fx_rhythm_comp, None)?;
    connect_audio(g, rhythm_bus, master_bus)?;

    let mut perc_spec = BusSpec::group();
    perc_spec.gain = 0.70;
    let perc_bus = g.insert_node("Percussion", NodeBody::Bus(perc_spec))?;
    let fx_perc_comp = g.insert_node(
        "Perc Glue",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -13.0,
            ratio: 2.6,
            attack_ms: 12.0,
            release_ms: 82.0,
            makeup_db: 0.8,
            mix: 0.62,
        }),
    )?;
    let fx_perc_tape = g.insert_node(
        "Perc Tape",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.24,
            asymmetry: 0.0,
            tone_hz: 14_500.0,
            output_db: 0.0,
            mix: 0.48,
        }),
    )?;
    g.attach_bus_insert(perc_bus, fx_perc_comp, None)?;
    g.attach_bus_insert(perc_bus, fx_perc_tape, None)?;
    connect_audio(g, perc_bus, rhythm_bus)?;

    // `808 Kit` (808 Kick + TR-808 pads) -> `808 Weight` EQ -> `Percussion` + Dub/Room sends
    let fx_808_eq = g.insert_node(
        "808 Weight",
        NodeBody::Eq(EqPatch {
            hpf_hz: 30.0,
            low_db: 1.2,
            mid_db: -0.8,
            mid_hz: 380.0,
            mid_q: 0.9,
            high_db: 1.0,
        }),
    )?;
    g.attach_bus_insert(synths.tr808.out_bus, fx_808_eq, None)?;
    connect_audio(g, synths.kick_808.out_node, synths.tr808.out_bus)?;
    connect_audio(g, synths.tr808.out_bus, perc_bus)?;
    let kit808_dub_send = connect_send(g, synths.tr808.out_bus, dub_bus, 0.08)?;
    connect_send(g, synths.tr808.out_bus, room_bus, 0.14)?;

    // `909 Kit` -> `909 Air Filter` + `909 Crisp` EQ -> `Percussion` + Dub/Room sends
    let fx_909_air = g.insert_node(
        "909 Air Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 16_000.0,
            resonance: 0.04,
            drive: 0.0,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let fx_909_eq = g.insert_node(
        "909 Crisp",
        NodeBody::Eq(EqPatch {
            hpf_hz: 88.0,
            low_db: -2.0,
            mid_db: 0.8,
            mid_hz: 2_600.0,
            mid_q: 0.9,
            high_db: 1.6,
        }),
    )?;
    g.attach_bus_insert(synths.tr909.out_bus, fx_909_air, None)?;
    g.attach_bus_insert(synths.tr909.out_bus, fx_909_eq, None)?;
    connect_audio(g, synths.tr909.out_bus, perc_bus)?;
    let kit909_dub_send = connect_send(g, synths.tr909.out_bus, dub_bus, 0.06)?;
    connect_send(g, synths.tr909.out_bus, room_bus, 0.18)?;

    // `Fold Bass` -> `West Fold` Drive -> `Fold Anchor` EQ -> `Rhythm`
    let fx_fold_drive = g.insert_node(
        "West Fold",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Fold,
            drive: 0.34,
            asymmetry: 0.0,
            tone_hz: 2_600.0,
            output_db: 0.0,
            mix: 0.56,
        }),
    )?;
    let fx_fold_eq = g.insert_node(
        "Fold Anchor",
        NodeBody::Eq(EqPatch {
            hpf_hz: 34.0,
            low_db: 2.2,
            mid_db: -1.4,
            mid_hz: 460.0,
            mid_q: 0.9,
            high_db: -0.6,
        }),
    )?;
    connect_audio(g, synths.fold_bass.out_node, fx_fold_drive)?;
    connect_audio(g, fx_fold_drive, fx_fold_eq)?;
    connect_audio(g, fx_fold_eq, rhythm_bus)?;

    // `Synths` Group (sidechain Ducked off `808 Kick`: depth 0.42, recovery 118 ms) -> `Master`
    let mut synths_spec = BusSpec::group();
    synths_spec.gain = 0.74;
    synths_spec.duck_depth = 0.42;
    synths_spec.duck_release_ms = 118.0;
    let synths_bus = g.insert_node("Synths", NodeBody::Bus(synths_spec))?;
    let fx_synths_eq = g.insert_node(
        "Synths Pocket",
        NodeBody::Eq(EqPatch {
            hpf_hz: 120.0,
            low_db: -1.4,
            mid_db: 0.5,
            mid_hz: 1_450.0,
            mid_q: 0.8,
            high_db: 1.3,
        }),
    )?;
    g.attach_bus_insert(synths_bus, fx_synths_eq, None)?;
    connect_audio(g, synths_bus, master_bus)?;

    for kick_ev in [pats.kick_808, pats.kick_808_end] {
        g.connect_wire(
            (kick_ev, OutPort::Out),
            (synths_bus, InPort::SidechainTrig),
            WirePayload::signal_default(),
        )?;
    }

    // `Acid 303` (`GroupOutputStage { gain: 0.56 }`) -> `303 Diode` -> `303 Bite` -> `Synths` + sends
    let fx_303_drive = g.insert_node(
        "303 Diode",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::HardClip,
            drive: 0.38,
            asymmetry: 0.0,
            tone_hz: 3_900.0,
            output_db: -2.4,
            mix: 0.56,
        }),
    )?;
    let fx_303_eq = g.insert_node(
        "303 Bite",
        NodeBody::Eq(EqPatch {
            hpf_hz: 155.0,
            low_db: -1.2,
            mid_db: 0.8,
            mid_hz: 1_150.0,
            mid_q: 1.0,
            high_db: -2.2,
        }),
    )?;
    connect_audio(g, synths.acid_303.out_node, fx_303_drive)?;
    connect_audio(g, fx_303_drive, fx_303_eq)?;
    connect_audio(g, fx_303_eq, synths_bus)?;
    let acid_pp_send = connect_send(g, fx_303_eq, pp_bus, 0.16)?;
    connect_send(g, fx_303_eq, room_bus, 0.18)?;

    // `Electro Stab` -> `Stab Bus` (`gain: 1.48, pan: 0.18`, owned `Stab Width` + `Stab Crisp`) -> `Synths`
    let mut stab_spec = BusSpec::group();
    stab_spec.gain = 1.48;
    stab_spec.pan = 0.18;
    let stab_bus = g.insert_node("Electro Stab Bus", NodeBody::Bus(stab_spec))?;
    let fx_stab_chorus = g.insert_node(
        "Stab Width",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 0.52,
            depth: 0.46,
            width: 0.86,
            mix: 0.44,
        }),
    )?;
    let fx_stab_eq = g.insert_node(
        "Stab Crisp",
        NodeBody::Eq(EqPatch {
            hpf_hz: 200.0,
            low_db: -1.6,
            mid_db: 1.6,
            mid_hz: 1_800.0,
            mid_q: 0.9,
            high_db: 2.0,
        }),
    )?;
    g.attach_bus_insert(stab_bus, fx_stab_chorus, None)?;
    g.attach_bus_insert(stab_bus, fx_stab_eq, None)?;
    connect_audio(g, synths.electro_stab.out_node, stab_bus)?;
    connect_audio(g, stab_bus, synths_bus)?;
    let stab_pp_send = connect_send(g, stab_bus, pp_bus, 0.28)?;
    connect_send(g, stab_bus, room_bus, 0.26)?;

    // `Gate Pad` -> `Pad Bus` (`gain: 0.96, pan: -0.14`, owned `Pad Gate` Filter + `Pad Swirl` Chorus) -> `Synths`
    let mut pad_spec = BusSpec::group();
    pad_spec.gain = 0.96;
    pad_spec.pan = -0.14;
    let pad_bus = g.insert_node("Gate Pad Bus", NodeBody::Bus(pad_spec))?;
    let fx_pad_filter = g.insert_node(
        "Pad Gate",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 640.0,
            resonance: 0.36,
            drive: 0.16,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            env_pattern: 0,
            env_amount: 2.35,
            env_decay_ms: 170.0,
        }),
    )?;
    let fx_pad_chorus = g.insert_node(
        "Pad Swirl",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 0.36,
            depth: 0.60,
            width: 0.94,
            mix: 0.48,
        }),
    )?;
    g.attach_bus_insert(pad_bus, fx_pad_filter, None)?;
    g.attach_bus_insert(pad_bus, fx_pad_chorus, None)?;
    g.connect_wire(
        (pats.pad_gate_groove, OutPort::Out),
        (fx_pad_filter, InPort::TrigIn),
        WirePayload::signal_default(),
    )?;
    connect_audio(g, synths.gate_pad.out_node, pad_bus)?;
    connect_audio(g, pad_bus, synths_bus)?;
    connect_send(g, pad_bus, pp_bus, 0.14)?;
    connect_send(g, pad_bus, room_bus, 0.34)?;

    // -------------------------------------------------------------------------
    // 4. All 8 Assignable Project Macros (`M1..M8`)
    // -------------------------------------------------------------------------
    let acid_flt = synths.acid_303.filter.context("missing Acid Filter")?;
    let acid_env_wire = synths
        .acid_303
        .env_mod_wire
        .context("missing Acid Env Mod wire")?;
    let fold_flt = synths.fold_bass.filter.context("missing Fold Filter")?;

    let m1_acid = g.insert_node(
        "M1 Acid Squelch",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m1_acid,
        acid_flt,
        FilterModule::PARAM_CUTOFF,
        190.0,
        1_900.0,
    )?;
    bind_set_param(
        g,
        m1_acid,
        acid_flt,
        FilterModule::PARAM_RESONANCE,
        0.56,
        0.79,
    )?;
    bind_set_param(
        g,
        m1_acid,
        fx_303_drive,
        DriveModule::PARAM_DRIVE,
        0.18,
        0.54,
    )?;
    bind_set_wire_amt(g, m1_acid, acid_flt, acid_env_wire, 1.9 / 2.0, 3.1 / 2.0)?;

    let m2_fold = g.insert_node(
        "M2 Fold Grit",
        NodeBody::Macro(MacroSpec {
            value: 0.45,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m2_fold,
        fx_fold_drive,
        DriveModule::PARAM_DRIVE,
        0.18,
        0.58,
    )?;
    bind_set_param(
        g,
        m2_fold,
        fx_fold_drive,
        DriveModule::PARAM_TONE,
        1_500.0,
        4_400.0,
    )?;
    bind_set_param(
        g,
        m2_fold,
        fold_flt,
        FilterModule::PARAM_CUTOFF,
        420.0,
        1_450.0,
    )?;

    let m3_dub = g.insert_node(
        "M3 Dub Throw",
        NodeBody::Macro(MacroSpec {
            value: 0.14,
            bipolar: false,
        }),
    )?;
    bind_set_wire_amt(g, m3_dub, pp_bus, stab_pp_send, 0.16, 0.78)?;
    bind_set_wire_amt(g, m3_dub, dub_bus, kit808_dub_send, 0.04, 0.56)?;
    bind_set_wire_amt(g, m3_dub, dub_bus, kit909_dub_send, 0.02, 0.42)?;
    bind_set_param(
        g,
        m3_dub,
        fx_dub_delay,
        DelayPatch::PARAM_FEEDBACK,
        0.32,
        0.60,
    )?;

    let m4_808 = g.insert_node(
        "M4 808 Pitch",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m4_808,
        synths.tr808.cb.sampler,
        SamplerModule::PARAM_COARSE,
        -4.0,
        4.0,
    )?;
    bind_set_param(
        g,
        m4_808,
        synths.tr808.cb.filter,
        FilterModule::PARAM_CUTOFF,
        2_600.0,
        16_000.0,
    )?;
    bind_set_param(
        g,
        m4_808,
        synths.tr808.mc.filter,
        FilterModule::PARAM_CUTOFF,
        1_400.0,
        14_000.0,
    )?;
    bind_set_param(
        g,
        m4_808,
        synths.tr808.lc.sampler,
        SamplerModule::PARAM_FINE,
        -40.0,
        40.0,
    )?;

    let m5_909 = g.insert_node(
        "M5 909 Air",
        NodeBody::Macro(MacroSpec {
            value: 0.86,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m5_909,
        fx_909_air,
        FilterModule::PARAM_CUTOFF,
        1_500.0,
        20_000.0,
    )?;
    bind_set_param(
        g,
        m5_909,
        fx_909_air,
        FilterModule::PARAM_RESONANCE,
        0.0,
        0.28,
    )?;
    bind_set_param(g, m5_909, fx_909_eq, EqPatch::PARAM_HIGH, -3.0, 3.2)?;
    bind_set_param(
        g,
        m5_909,
        synths.tr909.ch.filter,
        FilterModule::PARAM_CUTOFF,
        3_200.0,
        20_000.0,
    )?;

    let m6_gate = g.insert_node(
        "M6 Pad Gate",
        NodeBody::Macro(MacroSpec {
            value: 0.50,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m6_gate,
        fx_pad_filter,
        FilterModule::PARAM_CUTOFF,
        280.0,
        2_400.0,
    )?;
    bind_set_param(
        g,
        m6_gate,
        fx_pad_filter,
        FilterModule::PARAM_ENV_AMOUNT,
        0.9,
        3.3,
    )?;
    bind_set_param(
        g,
        m6_gate,
        fx_pad_filter,
        FilterModule::PARAM_RESONANCE,
        0.60,
        0.20,
    )?; // Inverted
    bind_set_param(
        g,
        m6_gate,
        fx_pad_filter,
        FilterModule::PARAM_ENV_DECAY,
        95.0,
        310.0,
    )?;

    let m7_wide = g.insert_node(
        "M7 Wide Field",
        NodeBody::Macro(MacroSpec {
            value: 0.68,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m7_wide,
        fx_stab_chorus,
        ChorusPatch::PARAM_WIDTH,
        0.24,
        1.0,
    )?;
    bind_set_param(
        g,
        m7_wide,
        fx_pad_chorus,
        ChorusPatch::PARAM_MIX,
        0.16,
        0.66,
    )?;
    bind_set_norm_param(g, m7_wide, stab_bus, BusSpec::PARAM_PAN, 0.50, 0.66)?;
    bind_set_norm_param(g, m7_wide, pad_bus, BusSpec::PARAM_PAN, 0.50, 0.38)?; // Inverted
    bind_set_param(
        g,
        m7_wide,
        fx_room_verb,
        ReverbPatch::PARAM_WIDTH,
        0.42,
        1.0,
    )?;

    let m8_glue = g.insert_node(
        "M8 Bus Glue",
        NodeBody::Macro(MacroSpec {
            value: 0.56,
            bipolar: false,
        }),
    )?;
    bind_set_param(
        g,
        m8_glue,
        fx_perc_comp,
        CompressorPatch::PARAM_MIX,
        0.32,
        1.0,
    )?;
    bind_set_param(
        g,
        m8_glue,
        fx_perc_tape,
        DriveModule::PARAM_DRIVE,
        0.08,
        0.44,
    )?;
    bind_set_param(
        g,
        m8_glue,
        fx_rhythm_comp,
        CompressorPatch::PARAM_THRESHOLD,
        -8.0,
        -15.0,
    )?; // Inverted
    bind_set_param(
        g,
        m8_glue,
        fx_rhythm_comp,
        CompressorPatch::PARAM_MAKEUP,
        0.0,
        1.4,
    )?;

    // -------------------------------------------------------------------------
    // 5. Seven Song-Clock Automation Curves (48 bars = 768 steps)
    // -------------------------------------------------------------------------
    let c_m1 = g.insert_node(
        "M1 Acid Squelch Curve",
        NodeBody::Curve(ramp_curve(
            768,
            &[
                (0, 0.16),
                (192, 0.16),
                (254, 0.46),
                (256, 0.42),
                (368, 0.68),
                (384, 0.76),
                (496, 0.90),
                (512, 0.14),
                (576, 0.20),
                (638, 0.84),
                (640, 0.88),
                (704, 0.72),
                (736, 0.50),
                (767, 0.25),
            ],
        )),
    )?;
    bind_set_norm_param(g, c_m1, m1_acid, MacroSpec::PARAM_VALUE, 0.0, 1.0)?;

    let c_m2 = g.insert_node(
        "M2 Fold Grit Curve",
        NodeBody::Curve(ramp_curve(
            768,
            &[
                (0, 0.22),
                (128, 0.42),
                (256, 0.54),
                (384, 0.74),
                (510, 0.82),
                (512, 0.30),
                (640, 0.78),
                (720, 0.48),
                (767, 0.32),
            ],
        )),
    )?;
    bind_set_norm_param(g, c_m2, m2_fold, MacroSpec::PARAM_VALUE, 0.0, 1.0)?;

    let c_m3 = g.insert_node(
        "M3 Dub Throw Curve",
        NodeBody::Curve(ramp_curve(
            768,
            &[
                (0, 0.14),
                (112, 0.14),
                (120, 0.86),
                (128, 0.12),
                (240, 0.12),
                (248, 0.88),
                (256, 0.14),
                (368, 0.16),
                (376, 0.90),
                (384, 0.18),
                (496, 0.22),
                (504, 0.96),
                (514, 0.34),
                (620, 0.26),
                (630, 0.88),
                (640, 0.18),
                (716, 0.20),
                (724, 0.82),
                (734, 0.12),
                (740, 0.0),
                (767, 0.0),
            ],
        )),
    )?;
    bind_set_norm_param(g, c_m3, m3_dub, MacroSpec::PARAM_VALUE, 0.0, 1.0)?;

    let c_m4 = g.insert_node(
        "M4 808 Pitch Curve",
        NodeBody::Curve(ramp_curve(
            768,
            &[
                (0, 0.50),
                (384, 0.50),
                (448, 0.68),
                (512, 0.26),
                (576, 0.78),
                (640, 0.52),
                (767, 0.50),
            ],
        )),
    )?;
    bind_set_norm_param(g, c_m4, m4_808, MacroSpec::PARAM_VALUE, 0.0, 1.0)?;

    let c_m6 = g.insert_node(
        "M6 Pad Gate Curve",
        NodeBody::Curve(ramp_curve(
            768,
            &[
                (0, 0.38),
                (256, 0.36),
                (384, 0.54),
                (512, 0.30),
                (592, 0.88),
                (640, 0.66),
                (736, 0.28),
                (767, 0.20),
            ],
        )),
    )?;
    bind_set_norm_param(g, c_m6, m6_gate, MacroSpec::PARAM_VALUE, 0.0, 1.0)?;

    let c_303_pp = g.insert_node(
        "303 PingPong Throws",
        NodeBody::Curve(ramp_curve(
            768,
            &[
                (0, 0.14),
                (312, 0.16),
                (318, 0.68),
                (324, 0.16),
                (440, 0.18),
                (446, 0.74),
                (452, 0.20),
                (500, 0.22),
                (506, 0.82),
                (516, 0.38),
                (632, 0.64),
                (640, 0.18),
                (720, 0.72),
                (734, 0.10),
                (740, 0.0),
                (767, 0.0),
            ],
        )),
    )?;
    bind_set_wire_amt(g, c_303_pp, pp_bus, acid_pp_send, 0.0, 1.0)?;

    let oh_lo = norm_param(
        g,
        synths.tr909.oh.filter,
        FilterModule::PARAM_CUTOFF,
        6_500.0,
    );
    let oh_hi = norm_param(
        g,
        synths.tr909.oh.filter,
        FilterModule::PARAM_CUTOFF,
        18_500.0,
    );
    let oh_end = norm_param(
        g,
        synths.tr909.oh.filter,
        FilterModule::PARAM_CUTOFF,
        7_200.0,
    );
    let c_909_oh = g.insert_node(
        "909 OH Filter Sweep",
        NodeBody::Curve(ramp_curve(64, &[(0, oh_lo), (32, oh_hi), (63, oh_end)])),
    )?;
    bind_set_norm_param(
        g,
        c_909_oh,
        synths.tr909.oh.filter,
        FilterModule::PARAM_CUTOFF,
        0.0,
        1.0,
    )?;

    // -------------------------------------------------------------------------
    // 6. Score Structure (6 × 8-Bar Sections = 48 Bars / 768 Steps)
    // -------------------------------------------------------------------------
    let sec_boot = project.start_section;
    g.node_mut(sec_boot).unwrap().name = "Boot".into();
    g.node_mut(sec_boot).unwrap().body = NodeBody::Section(SectionSpec {
        bars: 8,
        ..SectionSpec::default()
    });
    // Bars 1..8 (0..128)
    activate(g, sec_boot, pats.pad_gate_groove)?;
    activate(g, sec_boot, pats.kick_808)?;
    activate_window(g, sec_boot, pats.perc_808_boot, 0, 64)?;
    activate_window(g, sec_boot, pats.perc_808_groove, 64, 128)?;
    activate_window(g, sec_boot, pats.fold_teaser, 64, 128)?;
    activate(g, sec_boot, pats.stab_dub)?;

    let sec_circuit = g.insert_node(
        "Circuit",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 9..16 (128..256)
    activate(g, sec_circuit, pats.pad_gate_groove)?;
    activate(g, sec_circuit, pats.kick_808)?;
    activate(g, sec_circuit, pats.perc_808_groove)?;
    activate_window(g, sec_circuit, pats.kit_909_drop_crash, 0, 16)?;
    activate_window(g, sec_circuit, pats.kit_909_groove, 16, 128)?;
    activate(g, sec_circuit, pats.fold_main)?;
    activate_window(g, sec_circuit, pats.acid_line, 64, 128)?;
    activate(g, sec_circuit, pats.stab_drive)?;

    let sec_acid = g.insert_node(
        "Acid Line",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 17..24 (256..384)
    activate(g, sec_acid, pats.pad_gate_groove)?;
    activate(g, sec_acid, pats.kick_808)?;
    activate(g, sec_acid, pats.perc_808_groove)?;
    activate_window(g, sec_acid, pats.kit_909_drop_crash, 0, 16)?;
    activate_window(g, sec_acid, pats.kit_909_groove, 16, 128)?;
    activate(g, sec_acid, pats.fold_main)?;
    activate(g, sec_acid, pats.acid_line)?;
    activate(g, sec_acid, pats.stab_dub)?;
    activate(g, sec_acid, pats.gate_pad_chords)?;

    let sec_overload = g.insert_node(
        "Overload",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 25..32 (384..512)
    activate(g, sec_overload, pats.pad_gate_groove)?;
    activate(g, sec_overload, pats.kick_808)?;
    activate(g, sec_overload, pats.perc_808_overload)?;
    activate_window(g, sec_overload, pats.kit_909_drop_crash, 0, 16)?;
    activate_window(g, sec_overload, pats.kit_909_groove, 16, 64)?;
    activate_window(g, sec_overload, pats.kit_909_overload, 64, 128)?;
    activate(g, sec_overload, pats.fold_main)?;
    activate(g, sec_overload, pats.acid_overload)?;
    activate(g, sec_overload, pats.stab_drive)?;
    activate(g, sec_overload, pats.gate_pad_chords)?;

    let sec_vdrop = g.insert_node(
        "Voltage Drop",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 33..40 (512..640)
    activate(g, sec_vdrop, pats.pad_gate_groove)?;
    activate(g, sec_vdrop, pats.perc_808_drop)?;
    activate_window(g, sec_vdrop, pats.kit_909_tick, 0, 112)?;
    activate_window(g, sec_vdrop, pats.kit_909_riser, 112, 128)?;
    activate_window(g, sec_vdrop, pats.acid_line, 64, 128)?;
    activate(g, sec_vdrop, pats.stab_dub)?;
    activate(g, sec_vdrop, pats.gate_pad_chords)?;

    let sec_surge = g.insert_node(
        "Surge & Out",
        NodeBody::Section(SectionSpec {
            bars: 8,
            ..SectionSpec::default()
        }),
    )?;
    // Bars 41..48 (640..768)
    activate(g, sec_surge, pats.pad_gate_groove)?;
    activate_window(g, sec_surge, pats.kick_808, 0, 96)?;
    activate_window(g, sec_surge, pats.kick_808_end, 96, 112)?;
    activate_window(g, sec_surge, pats.perc_808_overload, 0, 96)?;
    activate_window(g, sec_surge, pats.kit_909_drop_crash, 0, 16)?;
    activate_window(g, sec_surge, pats.kit_909_overload, 16, 64)?;
    activate_window(g, sec_surge, pats.kit_909_groove, 64, 96)?;
    activate_window(g, sec_surge, pats.kit_909_fin, 96, 112)?;
    activate_window(g, sec_surge, pats.fold_main, 0, 64)?;
    activate_window(g, sec_surge, pats.acid_overload, 0, 96)?;
    activate_window(g, sec_surge, pats.acid_fin, 96, 112)?;
    activate_window(g, sec_surge, pats.stab_drive, 0, 64)?;
    activate_window(g, sec_surge, pats.stab_dub, 64, 96)?;
    activate_window(g, sec_surge, pats.stab_fin, 96, 112)?;
    activate_window(g, sec_surge, pats.gate_pad_chords, 0, 64)?;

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
