//! Mixer console topology (`Synths`, `Drums`, `Echo` Return, `Master` `Bus`es) and shared
//! ReBirth FX (`Echo` `Delay`, `Dist` `Drive`, rhythmic `PCF` `Filter`, and `Compressor`).

use super::automation::{series_val, series_varies, FxTimelines};
use super::calibration::{
    rbs_channel_gain_scale, rbs_comp_ratio, rbs_comp_threshold_db, rbs_delay_feedback,
    rbs_delay_steps, rbs_dist_drive, rbs_dist_output_db, rbs_dist_tone_hz, rbs_level,
    rbs_master_gain, rbs_pan, rbs_pcf_cutoff_hz, rbs_pcf_decay_ms, rbs_pcf_env_pattern,
    rbs_pcf_env_wire_amount, rbs_pcf_filter_mode, rbs_pcf_resonance, RBS_ECHO_RETURN_GAIN,
    RBS_ECHO_SEND_SCALE,
};
use super::controls::{
    FILTER_PARAM_CUTOFF, PCF_CTRL_AMOUNT, PCF_CTRL_DECAY, PCF_CTRL_FREQ, PCF_CTRL_MODE,
    PCF_CTRL_RES, PCF_CTRL_WAVE,
};
use anyhow::{Context, Result};
use cadence_core::dsp::env::RhythmicEnv;
use cadence_core::filter_patterns::{CompiledFilterPattern, FilterGrooveCatalog};
use cadence_core::graph::{
    BusSpec, CombineMode, CurveClock, CurveDomain, CurvePoint, CurveSpec, InPort, NodeBody, NodeId,
    OutPort, ProjectGraph, SegmentShape, WireCurve, WireId, WirePayload, MAX_CURVE_LENGTH_STEPS,
};
use cadence_core::mixer::{CompressorPatch, DelayMode, DelayPatch, DriveMode};
use cadence_core::rack::{DriveModule, FilterModule};

#[derive(Clone, Copy, Debug)]
pub(super) struct ChannelFxChain {
    pub entry_audio_node: NodeId,
    pub channel_bus_id: NodeId,
    pub send_wire_id: Option<WireId>,
    pub dist_id: Option<NodeId>,
    pub pcf_id: Option<NodeId>,
    pub pcf_groove_curve_id: Option<NodeId>,
    pub pcf_groove_wire_id: Option<WireId>,
    pub comp_id: Option<NodeId>,
}

#[derive(Clone, Debug)]
pub(super) struct MixerRig {
    pub master_bus_id: NodeId,
    pub master_comp_id: Option<NodeId>,
    pub echo_delay_id: NodeId,
    pub echo_bus_id: NodeId,
    pub channels: Vec<ChannelFxChain>,
}

/// Sample a rhythmic PCF groove (`CompiledFilterPattern` + `decay_ms` at `song_bpm`) into a
/// looping `CurveSpec` (`CurveClock::Section`, `CurveDomain::Unipolar`).
pub(super) fn build_pcf_groove_curve(
    compiled: CompiledFilterPattern,
    decay_ms: f32,
    song_bpm: f64,
) -> CurveSpec {
    let steps_per_16th = compiled.steps_per_sixteenth();
    let raw_len_16th = (f64::from(compiled.length.max(1)) / steps_per_16th).ceil() as u16;
    let length_steps = raw_len_16th.clamp(1, MAX_CURVE_LENGTH_STEPS);

    // Sample 4 points per 16th step (64th-note grid) for crisp exponential decay contours.
    let subdiv = 4usize;
    let total_samples = (usize::from(length_steps) * subdiv).min(512);
    let step_inc = f32::from(length_steps) / (total_samples.max(1) as f32);
    let mut points = Vec::with_capacity(total_samples);
    for idx in 0..total_samples {
        let pos = (idx as f32) * step_inc;
        let (_, env_val) = RhythmicEnv::eval_at(&compiled, f64::from(pos), song_bpm, decay_ms);
        points.push(CurvePoint {
            step_pos: pos,
            value: env_val.clamp(0.0, 1.0),
            shape: SegmentShape::Linear,
        });
    }
    CurveSpec {
        length_steps,
        clock: CurveClock::Section,
        domain: CurveDomain::Unipolar,
        points,
        ..CurveSpec::default()
    }
}

fn build_compressor_body(
    fx: &FxTimelines,
    first_s: u32,
    active_at_0: bool,
    attack_ms: f32,
    release_ms: f32,
) -> NodeBody {
    let amt0 = series_val(&fx.comp_params[0], first_s, fx.init_comp[1]);
    let thr0 = series_val(&fx.comp_params[1], first_s, fx.init_comp[2]);
    // Official ReBirth 2.0.1 Owner's Manual (`p. 66-67`): zero auto makeup gain.
    NodeBody::Compressor(CompressorPatch {
        threshold_db: rbs_comp_threshold_db(thr0),
        ratio: rbs_comp_ratio(amt0),
        attack_ms,
        release_ms,
        makeup_db: 0.0,
        mix: if active_at_0 { 1.0 } else { 0.0 },
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_mixer_and_fx(
    graph: &mut ProjectGraph,
    song_mode: bool,
    song_bpm: f64,
    dev_count: usize,
    ch_names: &[&str; 4],
    prefixes: &[&str; 4],
    fx: &FxTimelines,
    grooves: &FilterGrooveCatalog,
) -> Result<MixerRig> {
    let master_bus_id = graph
        .master_bus_id()
        .context("ProjectGraph missing Master bus")?;
    if let Some(NodeBody::Bus(master_bus)) = graph.node_mut(master_bus_id).map(|n| &mut n.body) {
        master_bus.gain = rbs_master_gain(fx.init_master_lvl);
        master_bus.pan = 0.0;
    }

    let master_comp_id = if let Some(first_s) = fx.first_active_comp(1) {
        let active_at_0 = fx.init_comp[0] != 0 && fx.init_comp_target == 1;
        let cid = graph.insert_node(
            "Master Comp",
            build_compressor_body(fx, first_s, active_at_0, 8.0, 95.0),
        )?;
        graph.connect_wire(
            (cid, OutPort::Out),
            (master_bus_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
        Some(cid)
    } else {
        None
    };
    let master_sink = master_comp_id.unwrap_or(master_bus_id);

    let synths_bus_id = graph.insert_node("Synths", NodeBody::Bus(BusSpec::group()))?;
    let drums_bus_id = graph.insert_node("Drums", NodeBody::Bus(BusSpec::group()))?;
    let echo_delay_id = graph.insert_node(
        "Echo Delay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: rbs_delay_steps(fx.init_delay[1], fx.init_delay[2]),
            feedback: rbs_delay_feedback(fx.init_delay[3]),
            mix: 1.0,
        }),
    )?;
    let mut echo_spec = BusSpec::aux_return();
    echo_spec.gain = if fx.init_delay[0] != 0 {
        RBS_ECHO_RETURN_GAIN
    } else {
        0.0
    };
    echo_spec.pan = rbs_pan(fx.init_delay[4]);
    let echo_bus_id = graph.insert_node("Echo", NodeBody::Bus(echo_spec))?;

    graph.connect_wire(
        (echo_bus_id, OutPort::Out),
        (echo_delay_id, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    for src_id in [synths_bus_id, drums_bus_id, echo_delay_id] {
        graph.connect_wire(
            (src_id, OutPort::Out),
            (master_sink, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
    }

    let mut channels = Vec::with_capacity(dev_count);
    for c in 0..dev_count {
        let mut ch_bus_spec = BusSpec::group();
        ch_bus_spec.gain = if fx.ch_init_en[c] != 0 {
            (rbs_level(fx.ch_init_lvl[c]) * rbs_channel_gain_scale(c)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        ch_bus_spec.pan = rbs_pan(fx.ch_init_pan[c]);
        let channel_bus_id =
            graph.insert_node(format!("{} Ch", ch_names[c]), NodeBody::Bus(ch_bus_spec))?;

        let group_bus = if c < 2 { synths_bus_id } else { drums_bus_id };
        graph.connect_wire(
            (channel_bus_id, OutPort::Out),
            (group_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;

        let init_send_u8 = fx.ch_send_series[c].get(&0).copied().unwrap_or(0);
        let send_amt = (rbs_level(init_send_u8) * RBS_ECHO_SEND_SCALE).clamp(0.0, 1.0);
        let send_wire_id = if send_amt > 0.0 || (song_mode && series_varies(&fx.ch_send_series[c]))
        {
            Some(graph.connect_wire(
                (channel_bus_id, OutPort::Out),
                (echo_bus_id, InPort::AudioIn),
                WirePayload::Signal {
                    mode: CombineMode::Add,
                    amount: send_amt,
                    range: None,
                    curve: WireCurve::Linear,
                },
            )?)
        } else {
            None
        };

        // Build optional channel insert chain (`[Dist] -> [PCF] -> [Comp] -> Channel Bus`).
        let mut chain_nodes: Vec<NodeId> = Vec::with_capacity(4);
        let dist_id = if let Some(first_s) = fx.first_active_dist(c) {
            let amt0 = series_val(&fx.dist_amt, first_s, fx.init_dist[1]);
            let shp0 = series_val(&fx.dist_shape, first_s, fx.init_dist[2]);
            let active_at_0 = fx.ch_init_dist[c] != 0 && fx.init_dist[0] != 0;
            let drv0 = rbs_dist_drive(amt0, shp0);
            let did = graph.insert_node(
                format!("{} Dist", prefixes[c]),
                NodeBody::Drive(DriveModule {
                    mode: DriveMode::HardClip,
                    drive: drv0,
                    asymmetry: 0.0,
                    tone_hz: rbs_dist_tone_hz(shp0),
                    output_db: rbs_dist_output_db(drv0),
                    mix: if active_at_0 { 1.0 } else { 0.0 },
                }),
            )?;
            chain_nodes.push(did);
            Some(did)
        } else {
            None
        };

        let mut pcf_groove_curve_id = None;
        let mut pcf_groove_wire_id = None;
        let pcf_id = if let Some(first_s) = fx.first_active_pcf(c) {
            let active_at_0 = fx.init_pcf[0] != 0 && fx.init_pcf_target == (c + 1) as u8;
            let raw_freq = series_val(
                &fx.pcf_params[0],
                first_s,
                fx.init_pcf[usize::from(PCF_CTRL_FREQ)],
            );
            let raw_res = series_val(
                &fx.pcf_params[1],
                first_s,
                fx.init_pcf[usize::from(PCF_CTRL_RES)],
            );
            let raw_amt = series_val(
                &fx.pcf_params[2],
                first_s,
                fx.init_pcf[usize::from(PCF_CTRL_AMOUNT)],
            );
            let raw_wave = series_val(
                &fx.pcf_params[3],
                first_s,
                fx.init_pcf[usize::from(PCF_CTRL_WAVE)],
            );
            let raw_dec = series_val(
                &fx.pcf_params[4],
                first_s,
                fx.init_pcf[usize::from(PCF_CTRL_DECAY)],
            );
            let raw_mode = series_val(
                &fx.pcf_params[5],
                first_s,
                fx.init_pcf[usize::from(PCF_CTRL_MODE)],
            );

            let pid = graph.insert_node(
                format!("{} PCF", prefixes[c]),
                NodeBody::Filter(FilterModule {
                    mode: rbs_pcf_filter_mode(raw_mode),
                    cutoff_hz: rbs_pcf_cutoff_hz(raw_freq),
                    resonance: rbs_pcf_resonance(raw_res),
                    drive: 0.12,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: if active_at_0 { 1.0 } else { 0.0 },
                    ..FilterModule::default()
                }),
            )?;
            let groove_curve = build_pcf_groove_curve(
                grooves.compiled(rbs_pcf_env_pattern(raw_wave)),
                rbs_pcf_decay_ms(raw_dec),
                song_bpm,
            );
            let gcid = graph.insert_node(
                format!("{} PCF Groove", prefixes[c]),
                NodeBody::Curve(groove_curve),
            )?;
            let gwid = graph.connect_wire(
                (gcid, OutPort::Out),
                (pid, InPort::Param(FILTER_PARAM_CUTOFF)),
                WirePayload::Signal {
                    mode: CombineMode::Add,
                    amount: rbs_pcf_env_wire_amount(raw_amt),
                    range: None,
                    curve: WireCurve::Linear,
                },
            )?;
            pcf_groove_curve_id = Some(gcid);
            pcf_groove_wire_id = Some(gwid);
            chain_nodes.push(pid);
            Some(pid)
        } else {
            None
        };

        let comp_id = if let Some(first_s) = fx.first_active_comp((c + 2) as u8) {
            let active_at_0 = fx.init_comp[0] != 0 && fx.init_comp_target == (c + 2) as u8;
            let cid = graph.insert_node(
                format!("{} Comp", prefixes[c]),
                build_compressor_body(fx, first_s, active_at_0, 1.2, 90.0),
            )?;
            chain_nodes.push(cid);
            Some(cid)
        } else {
            None
        };

        chain_nodes.push(channel_bus_id);
        for pair in chain_nodes.windows(2) {
            graph.connect_wire(
                (pair[0], OutPort::Out),
                (pair[1], InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
        }

        channels.push(ChannelFxChain {
            entry_audio_node: chain_nodes[0],
            channel_bus_id,
            send_wire_id,
            dist_id,
            pcf_id,
            pcf_groove_curve_id,
            pcf_groove_wire_id,
            comp_id,
        });
    }

    Ok(MixerRig {
        master_bus_id,
        master_comp_id,
        echo_delay_id,
        echo_bus_id,
        channels,
    })
}
