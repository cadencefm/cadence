//! Lock-free `AudioSnapshot` -> `AudioTelemetry` projection (`BusMeterTelemetry`,
//! `DynamicsMeterTelemetry`, control wire/node pulses, and `Sampler` playhead frames).

use cadence_app::view::{AudioTelemetry, BusMeterTelemetry, DynamicsMeterTelemetry};
use cadence_app::App;
use cadence_core::eval::{
    evaluate_control_node, step_seconds_at_bpm, AuditionPlan, ControlEvalCtx, ExecutionPlan,
    StreamOp,
};
use cadence_core::graph::{
    out_port_signal, NodeBody, NodeId, ParamTarget, Project, SignalKind, WireId,
};
use cadence_core::mixer::ChannelRef;
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::SampleLoopMode;
use cadence_core::score::ScoreWindow;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Synced slice of [`App`] model state needed to project [`AudioSnapshot`] into [`AudioTelemetry`]
/// inside `&self` GUI callbacks (`cadence_gui::HostBridge::telemetry`).
#[derive(Clone)]
pub struct TelemetrySnapshot {
    pub revision: u64,
    pub project: Arc<Project>,
    pub live_values: BTreeMap<ParamTarget, f32>,
    pub active_section: NodeId,
    pub transport_playing: bool,
    pub transport_step: u64,
    pub step_fraction: f32,
    pub audition_node: Option<NodeId>,
    pub audition_active: bool,
    /// `(frames, sample_rate)` per loaded `Sampler` node buffer.
    pub sampler_meta: BTreeMap<NodeId, (usize, u32)>,
}

impl TelemetrySnapshot {
    pub fn from_app(app: &App) -> Self {
        let sampler_meta = app
            .sample_buffers()
            .iter()
            .map(|(&nid, s)| (nid, (s.frames, s.sample_rate)))
            .collect();
        Self {
            revision: app.revision(),
            project: app.project_arc(),
            live_values: app.live_values().clone(),
            active_section: app.nav().active_section,
            transport_playing: app.transport().playing,
            transport_step: app.transport().step,
            step_fraction: app.transport().step_fraction,
            audition_node: app.transport().audition_node,
            audition_active: app.audition().is_active(),
            sampler_meta,
        }
    }

    pub fn sync_from_app(&mut self, app: &App) {
        if self.revision != app.revision() || self.sampler_meta.len() != app.sample_buffers().len()
        {
            self.revision = app.revision();
            self.project = app.project_arc();
            self.sampler_meta = app
                .sample_buffers()
                .iter()
                .map(|(&nid, s)| (nid, (s.frames, s.sample_rate)))
                .collect();
        }
        if self.live_values != *app.live_values() {
            self.live_values = app.live_values().clone();
        }
        self.active_section = app.nav().active_section;
        self.transport_playing = app.transport().playing;
        self.transport_step = app.transport().step;
        self.step_fraction = app.transport().step_fraction;
        self.audition_node = app.transport().audition_node;
        self.audition_active = app.audition().is_active();
    }
}

/// Project an [`AudioSnapshot`] and optional [`ExecutionPlan`] into [`AudioTelemetry`].
pub fn project_snapshot_telemetry(
    app: &App,
    snap: &AudioSnapshot,
    plan: Option<&ExecutionPlan>,
    audition_plan: Option<&AuditionPlan>,
) -> AudioTelemetry {
    let ctx = TelemetrySnapshot::from_app(app);
    project_telemetry_from_snapshot(&ctx, snap, plan, audition_plan)
}

/// Project an [`AudioSnapshot`] using a pre-synced [`TelemetrySnapshot`].
pub fn project_telemetry_from_snapshot(
    ctx: &TelemetrySnapshot,
    snap: &AudioSnapshot,
    plan: Option<&ExecutionPlan>,
    audition_plan: Option<&AuditionPlan>,
) -> AudioTelemetry {
    let master_cm = snap.channel_meter(ChannelRef::Master);
    let master_peak = master_cm.map_or([snap.peak_left, snap.peak_right], |m| m.output_peak);
    let master_peak_hold = master_cm.map_or(master_peak, |m| m.output_peak_hold);
    let master_clipped = master_cm.is_some_and(|m| m.clipped);

    let mut bus_meters = BTreeMap::new();
    let mut dynamics_meters = BTreeMap::new();
    let mut node_activity = BTreeMap::new();
    let mut wire_activity = BTreeMap::new();
    let mut node_waveforms = BTreeMap::new();

    if let Some(exec) = plan {
        let inst_id_by_idx: BTreeMap<u8, u64> = exec
            .voice_groups
            .iter()
            .map(|vg| (vg.inst_idx, vg.inst_id))
            .collect();

        for op in &exec.stream_ops {
            match op {
                &StreamOp::BusMix {
                    node_id, channel, ..
                } => {
                    if let Some(cm) = snap.channel_meter(channel) {
                        let out_pk = cm.output_peak[0].max(cm.output_peak[1]);
                        if out_pk > 0.0 {
                            node_activity.insert(node_id, out_pk.clamp(0.0, 1.0));
                        }
                        bus_meters.insert(
                            node_id,
                            BusMeterTelemetry {
                                input_peak: cm.input_peak,
                                input_peak_hold: cm.input_peak_hold,
                                output_peak: cm.output_peak,
                                output_peak_hold: cm.output_peak_hold,
                                hot: cm.hot,
                                clipped: cm.clipped,
                            },
                        );
                    }
                }
                &StreamOp::EffectInsert {
                    node_id, device_id, ..
                } => {
                    let gr = snap.effect_gain_reduction_db(device_id);
                    let hold = snap.effect_gr_hold_db(device_id);
                    if gr > 0.0 || hold > 0.0 {
                        dynamics_meters.insert(
                            node_id,
                            DynamicsMeterTelemetry {
                                gain_reduction_db: gr,
                                gr_hold_db: hold,
                            },
                        );
                    }
                }
                &StreamOp::AudioInput {
                    node_id,
                    channel_id,
                } => {
                    if let Some(cm) = snap.channel_meter(ChannelRef::Channel(channel_id)) {
                        let pk = cm.output_peak[0].max(cm.output_peak[1]);
                        if pk > 0.0 {
                            node_activity.insert(node_id, pk.clamp(0.0, 1.0));
                        }
                    }
                }
                StreamOp::VoiceGroup {
                    inst_idx, members, ..
                } => {
                    if let Some(&inst_id) = inst_id_by_idx.get(inst_idx) {
                        let wave = snap.track_waveform(inst_id);
                        if !wave.is_empty() {
                            for &nid in members {
                                node_waveforms.insert(nid, wave.to_vec());
                            }
                        }
                    }
                }
                StreamOp::ParallelSend { .. } => {}
            }
        }

        for vg in &exec.voice_groups {
            let ch_peak = snap
                .channel_meter(ChannelRef::Channel(vg.channel_id))
                .map_or(0.0, |m| m.output_peak[0].max(m.output_peak[1]))
                .clamp(0.0, 1.0);
            let vg_wave = snap.track_waveform(vg.inst_id);
            for (&nid, &(zid, mid)) in &vg.node_to_module {
                let mod_pk = snap.rack_module_peak(vg.inst_id, zid, mid);
                let act = if mod_pk > 0.0 { mod_pk } else { ch_peak };
                if act > 0.0 {
                    node_activity.insert(nid, act.clamp(0.0, 1.0));
                }
                if !vg_wave.is_empty() {
                    node_waveforms
                        .entry(nid)
                        .or_insert_with(|| vg_wave.to_vec());
                }
            }
            for (&wid, &(zid, cid, _, _)) in &vg.wire_to_cable {
                let cab_pk = snap.rack_cable_peak(vg.inst_id, zid, cid);
                if cab_pk > 0.0 {
                    wire_activity.insert(wid, cab_pk.clamp(0.0, 1.0));
                }
            }
        }
    }

    // During isolated node audition, map the audition score's dry instrument waveform directly
    // onto the auditioned node (and any sibling nodes in its group).
    if let (Some(aud_nid), Some(aud)) = (ctx.audition_node, audition_plan) {
        if let Some(wave) = aud
            .score
            .instruments
            .iter()
            .map(|inst| snap.track_waveform(inst.id))
            .find(|w| !w.is_empty())
        {
            node_waveforms.insert(aud_nid, wave.to_vec());
            if let Some(gid) = ctx.project.graph.node(aud_nid).and_then(|n| n.group) {
                if let Some(grp) = ctx.project.graph.group(gid) {
                    for &member in &grp.members {
                        node_waveforms.insert(member, wave.to_vec());
                    }
                }
            }
        }
    }

    populate_control_telemetry(ctx, snap, plan, &mut node_activity, &mut wire_activity);
    let sampler_playheads = compute_sampler_playheads(ctx, snap, plan, audition_plan);
    let audition_active =
        (ctx.audition_node.is_some() || ctx.audition_active) && snap.has_visual_activity();
    let effective_playing = if snap.pending {
        ctx.transport_playing && ctx.audition_node.is_none()
    } else {
        snap.playing && ctx.audition_node.is_none()
    };

    AudioTelemetry {
        playing: effective_playing,
        absolute_step: if ctx.audition_node.is_some() || snap.pending {
            ctx.transport_step
        } else {
            snap.absolute_step
        },
        step_fraction: if ctx.audition_node.is_some() || snap.pending {
            0.0
        } else {
            snap.step_fraction
        },
        sample_rate: snap.sample_rate,
        master_peak,
        master_peak_hold,
        master_clipped,
        master_waveform: snap.waveform.clone(),
        health: snap.health,
        input: snap.input,
        input_waveform: snap.input_waveform.clone(),
        bus_meters,
        dynamics_meters,
        node_activity,
        wire_activity,
        node_waveforms,
        sampler_playheads,
        audition_active,
    }
}

fn populate_control_telemetry(
    tctx: &TelemetrySnapshot,
    snap: &AudioSnapshot,
    plan: Option<&ExecutionPlan>,
    node_activity: &mut BTreeMap<NodeId, f32>,
    wire_activity: &mut BTreeMap<WireId, f32>,
) {
    let project = &tctx.project;
    let cur_step = if snap.playing && tctx.audition_node.is_none() {
        snap.absolute_step as f64 + f64::from(snap.step_fraction)
    } else {
        tctx.transport_step as f64 + f64::from(tctx.step_fraction)
    };
    let span = plan.and_then(|p| {
        let total = p.timeline.total_steps.max(1);
        p.timeline.span_at_step((cur_step.floor() as u64) % total)
    });
    let section_step = span.map_or(cur_step, |s| (cur_step - s.start_step as f64).max(0.0));
    let resolved_sec = project.resolve_section(tctx.active_section).ok();
    let pins = span
        .map(|s| &s.pins)
        .or_else(|| resolved_sec.as_ref().map(|r| &r.pins));
    let bpm = span.map_or_else(
        || resolved_sec.as_ref().map_or(project.meta.bpm, |r| r.bpm),
        |s| s.bpm,
    );
    let ctx = ControlEvalCtx {
        song_step: cur_step,
        section_step,
        trigger_step: 0.0,
        bpm,
        pins,
        live: Some(&tctx.live_values),
        active_nodes: span.map(|s| &s.active_nodes),
        section_bound_nodes: None,
        active_windows: span.map(|s| &s.active_windows),
    };

    for (&nid, node) in project.graph.nodes() {
        if out_port_signal(&node.body, cadence_core::graph::OutPort::Out)
            == Some(SignalKind::Control)
        {
            let val = evaluate_control_node(&project.graph, nid, &ctx);
            if val.is_finite() {
                node_activity.insert(nid, val);
            }
        }
    }
    for (&wid, wire) in project.graph.wires() {
        if wire.muted || wire_activity.contains_key(&wid) {
            continue;
        }
        if let Some(&act) = node_activity.get(&wire.from.0) {
            let mag = act.abs().clamp(0.0, 1.0);
            if mag > 0.0 {
                wire_activity.insert(wid, mag);
            }
        }
    }
}

fn compute_sampler_playheads(
    tctx: &TelemetrySnapshot,
    snap: &AudioSnapshot,
    plan: Option<&ExecutionPlan>,
    audition_plan: Option<&AuditionPlan>,
) -> BTreeMap<NodeId, Vec<usize>> {
    let mut out: BTreeMap<NodeId, Vec<usize>> = BTreeMap::new();
    if !snap.playing {
        return out;
    }

    if let (Some(aud_nid), Some(aud)) = (tctx.audition_node, audition_plan) {
        if let (Some(NodeBody::Sampler(sm)), Some(&(sample_frames, sample_sr))) = (
            tctx.project.graph.node(aud_nid).map(|n| &n.body),
            tctx.sampler_meta.get(&aud_nid),
        ) {
            let cur_pos = snap.absolute_step as f64 + f64::from(snap.step_fraction);
            if let Some(frame) = eval_sampler_frame_at_step(
                sm,
                sample_frames,
                sample_sr,
                aud.score.bpm,
                0.0,
                f64::from(aud.gate_steps.max(1.0)),
                sm.root_midi,
                cur_pos,
            ) {
                out.insert(aud_nid, vec![frame]);
            }
        }
        return out;
    }

    let Some(exec) = plan else {
        return out;
    };
    let score: &ScoreWindow = &exec.score;
    let total_steps = score.step_ranges.len().max(1) as u64;
    let cur_pos = (snap.absolute_step % total_steps) as f64 + f64::from(snap.step_fraction);

    for vg in &exec.voice_groups {
        for &nid in vg.node_to_module.keys() {
            let Some(NodeBody::Sampler(sm)) = tctx.project.graph.node(nid).map(|n| &n.body) else {
                continue;
            };
            let Some(&(sample_frames, sample_sr)) = tctx.sampler_meta.get(&nid) else {
                continue;
            };
            if sample_frames == 0 {
                continue;
            }
            let mut frames = Vec::new();
            for (step_idx, &(s_idx, e_idx)) in score.step_ranges.iter().enumerate() {
                for ev in &score.events[s_idx as usize..e_idx as usize] {
                    if ev.inst_idx != vg.inst_idx {
                        continue;
                    }
                    let onset = step_idx as f64 + f64::from(ev.offset);
                    if onset > cur_pos {
                        continue;
                    }
                    if let Some(fr) = eval_sampler_frame_at_step(
                        sm,
                        sample_frames,
                        sample_sr,
                        score.bpm_at(step_idx),
                        onset,
                        f64::from(ev.gate),
                        ev.midi,
                        cur_pos,
                    ) {
                        if !frames.contains(&fr) {
                            frames.push(fr);
                        }
                    }
                }
            }
            if !frames.is_empty() {
                out.insert(nid, frames);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn eval_sampler_frame_at_step(
    sm: &cadence_core::rack::SamplerModule,
    total_frames: usize,
    sample_sr: u32,
    bpm: f64,
    onset_step: f64,
    gate_steps: f64,
    midi_note: u8,
    cur_step: f64,
) -> Option<usize> {
    if total_frames == 0 || cur_step < onset_step {
        return None;
    }
    let dt_steps = cur_step - onset_step;
    if !sm.one_shot && sm.loop_mode == SampleLoopMode::Off && dt_steps > gate_steps + 2.0 {
        return None;
    }
    let semis = f64::from(i16::from(midi_note) - i16::from(sm.root_midi))
        + f64::from(sm.coarse_semitones)
        + f64::from(sm.fine_cents) / 100.0;
    let ratio = cadence_core::dsp::semitones_to_ratio_f64(semis);
    let dt_sec = dt_steps * step_seconds_at_bpm(bpm);
    let adv_frames = (dt_sec * f64::from(sample_sr.max(8_000)) * ratio).floor() as usize;
    let start = sm.sample_start.min(total_frames.saturating_sub(1));
    let end = if sm.sample_end > start {
        sm.sample_end.min(total_frames)
    } else {
        total_frames
    };
    if sm.loop_mode == SampleLoopMode::Off {
        let pos = start.saturating_add(adv_frames);
        (pos < end).then_some(pos)
    } else {
        if dt_steps > gate_steps {
            return None;
        }
        let l_start = sm.loop_start.clamp(start, end.saturating_sub(1));
        let l_end = if sm.loop_end > l_start {
            sm.loop_end.min(end)
        } else {
            end
        };
        let span = l_end.saturating_sub(l_start).max(1);
        let pos = start.saturating_add(adv_frames);
        if pos < l_end {
            Some(pos)
        } else {
            let rel = pos - l_start;
            match sm.loop_mode {
                SampleLoopMode::Forward => Some(l_start + (rel % span)),
                SampleLoopMode::PingPong => {
                    let cycle = span * 2;
                    let ph = rel % cycle;
                    Some(if ph < span {
                        l_start + ph
                    } else {
                        l_end.saturating_sub(1).saturating_sub(ph - span)
                    })
                }
                SampleLoopMode::Off => None,
            }
        }
    }
}
