//! Graph-to-Engine execution compiler (`compile_execution_plan`, `compile_graph_project`)
//! lowering `Project` (+ optional live performance overrides) into `ScoreTimeline`,
//! `ScoreWindow`, cross-port `PortMask` events (`Events`, `PitchCv`, `TrigIn`, `Choke`),
//! `Split` `EventRoute` filtering, sidechain ducks, `ModLane`s, and `MixerAutomation`s.

use super::compile_mixer::{lower_audio_graph, LoweredAudioGraph, StreamOp};
use super::compile_modulation::{
    build_dynamic_mixer_automations, build_dynamic_mod_lanes, resolve_voice_param_lock,
};
use super::compile_rigs::CompiledVoiceGroup;
use super::control::{resolve_node_param_denorm, resolve_signal_wire_payload, ControlEvalCtx};
use super::events::{evaluate_events_window, filter_events_by_route, EvalEvent, EventEvalEnv};
use super::walk::{walk_score_with_live, ScoreTimeline, SectionSpan};
use crate::filter_patterns::{CompiledFilterPattern, FilterGrooveCatalog, MAX_FILTER_ENV_STEPS};
use crate::graph::{
    out_port_signal, BusSpec, EventRoute, InPort, NodeBody, NodeId, OutPort, ParamTarget, Project,
    ProjectGraph, SectionDelta, SignalKind, SmartWire, WireId, WirePayload, MAX_LOCKS_PER_NOTE,
};
use crate::mixer::{
    ChannelRef, CompressorPatch, Duck, EffectKind, EffectKindTag, DUCK_RECOVERY_MAX_MS,
    DUCK_RECOVERY_MIN_MS, MAX_DUCKS,
};
use crate::music::{MAX_CHORD_TONES, MAX_GATE_STEPS, MIN_GATE_STEPS};
use crate::score::{
    ParamLock, PortMask, ResolvedChordTone, ScoreEvent, ScoreWindow, FILTER_TRIG_LANE_BIT,
    SIDECHAIN_ONLY_INST,
};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const SIDECHAIN_WIRE_LANE_BIT: u64 = 1_u64 << 48;

/// Explicit non-global compilation context threaded through graph compilation, audition,
/// offline rendering, stem export, and take replay (eliminating process-global state).
#[derive(Clone, Copy, Debug, Default)]
pub struct CompileContext<'a> {
    pub filter_grooves: Option<&'a FilterGrooveCatalog>,
}

impl<'a> CompileContext<'a> {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            filter_grooves: None,
        }
    }

    #[inline]
    pub const fn with_filter_grooves(filter_grooves: &'a FilterGrooveCatalog) -> Self {
        Self {
            filter_grooves: Some(filter_grooves),
        }
    }

    #[inline]
    pub fn compiled_filter_grooves(&self) -> Arc<[CompiledFilterPattern]> {
        self.filter_grooves
            .map_or_else(|| Arc::from([]), FilterGrooveCatalog::compiled_bank)
    }
}

/// Complete compiled execution plan for a [`Project`], combining the unrolled [`ScoreTimeline`],
/// executable [`ScoreWindow`], lowered [`CompiledVoiceGroup`]s, topologically ordered [`StreamOp`]s,
/// auxiliary send wire mappings, and total output Plugin Delay Compensation (`master_pdc_frames`).
#[derive(Clone, Debug, PartialEq)]
pub struct ExecutionPlan {
    pub timeline: ScoreTimeline,
    pub score: ScoreWindow,
    pub voice_groups: Vec<CompiledVoiceGroup>,
    pub stream_ops: Vec<StreamOp>,
    pub send_wires: BTreeMap<WireId, (ChannelRef, u64)>,
    pub master_pdc_frames: usize,
}

/// Compile a [`Project`] into a flat executable [`ScoreWindow`] (at reference `48_000 Hz` PDC).
pub fn compile_graph_project(project: &Project) -> Result<ScoreWindow> {
    compile_graph_project_with_live(project, None)
}

/// Compile a [`Project`] into a [`ScoreWindow`] using an explicit [`CompileContext`].
pub fn compile_graph_project_in(
    project: &Project,
    ctx: &CompileContext<'_>,
) -> Result<ScoreWindow> {
    Ok(compile_execution_plan_with_context(project, None, 48_000, ctx)?.score)
}

/// Compile a [`Project`] with optional live performance overrides (`live_values`) into a [`ScoreWindow`].
pub fn compile_graph_project_with_live(
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
) -> Result<ScoreWindow> {
    Ok(
        compile_execution_plan_with_context(
            project,
            live_values,
            48_000,
            &CompileContext::empty(),
        )?
        .score,
    )
}

/// Compile a [`Project`] into a full [`ExecutionPlan`] at `sample_rate` Hz.
pub fn compile_execution_plan(project: &Project, sample_rate: u32) -> Result<ExecutionPlan> {
    compile_execution_plan_with_context(project, None, sample_rate, &CompileContext::empty())
}

/// Compile a [`Project`] with optional `live_values` into a full [`ExecutionPlan`] at `sample_rate` Hz.
pub fn compile_execution_plan_with_live(
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
    sample_rate: u32,
) -> Result<ExecutionPlan> {
    compile_execution_plan_with_context(project, live_values, sample_rate, &CompileContext::empty())
}

/// Compile a [`Project`] with optional `live_values` and an explicit [`CompileContext`]
/// into a full [`ExecutionPlan`] at `sample_rate` Hz.
pub fn compile_execution_plan_with_context(
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
    sample_rate: u32,
    compile_ctx: &CompileContext<'_>,
) -> Result<ExecutionPlan> {
    let timeline = walk_score_with_live(project, live_values)?;
    let total_steps = (timeline.total_steps as usize).max(1);
    let bound_nodes = collect_section_bound_nodes(&project.graph);
    let solo_events = collect_solo_event_nodes(&project.graph);

    let first_span = timeline.spans.first();
    let init_ctx = ControlEvalCtx {
        song_step: 0.0,
        section_step: 0.0,
        trigger_step: 0.0,
        bpm: first_span.map_or(project.meta.bpm, |s| s.bpm),
        pins: first_span.map(|s| &s.pins),
        live: live_values,
        active_nodes: first_span.map(|s| &s.active_nodes),
        active_windows: first_span.map(|s| &s.active_windows),
        section_bound_nodes: Some(&bound_nodes),
    };

    let mut lowered = lower_audio_graph(
        project,
        &init_ctx,
        sample_rate,
        compile_ctx.compiled_filter_grooves(),
    )?;

    let mut step_buckets: Vec<Vec<(u8, ScoreEvent)>> = vec![Vec::new(); total_steps];
    let mut locks_pool: Vec<ParamLock> = Vec::new();
    let mut required_ids = BTreeSet::new();

    for vg in &lowered.voice_groups {
        if vg.ungated_drone {
            let root = lowered
                .instruments
                .get(usize::from(vg.inst_idx))
                .and_then(|i| i.rack.zones.first())
                .map_or(60, |z| z.root_midi);
            let ev = ScoreEvent {
                inst_idx: vg.inst_idx,
                lane_id: None,
                offset: 0.0,
                midi: root,
                velocity: 1.0,
                gate: (total_steps as f32).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS),
                chord: [ResolvedChordTone::default(); MAX_CHORD_TONES],
                chord_len: 0,
                lock_start: 0,
                lock_len: 0,
            }
            .with_continuous_gate(true);
            step_buckets[0].push((PortMask::PitchAndTrig.order_rank(), ev));
            required_ids.insert(vg.inst_id);
        }
    }

    let (event_routes, filter_trigs) = collect_event_routes(&project.graph, &lowered, &init_ctx);
    register_sidechain_ducks(&project.graph, &event_routes, &mut lowered);

    let mut filter_trig_grids: BTreeMap<u64, [u8; MAX_FILTER_ENV_STEPS]> = BTreeMap::new();
    for ft in &filter_trigs {
        filter_trig_grids
            .entry(ft.device_id)
            .or_insert([0; MAX_FILTER_ENV_STEPS]);
        for dev in lowered.mixer.all_inserts_mut() {
            if dev.id == ft.device_id {
                if let EffectKind::Filter(ref mut f) = dev.kind {
                    if f.env_node_id.is_none() {
                        f.env_node_id = Some(ft.ev_source.get());
                    }
                }
            }
        }
    }

    for span in &timeline.spans {
        let win_start = (span.active_start_step as f64) - (span.start_step as f64);
        let win_end = (span.end_step as f64) - (span.start_step as f64);
        if win_end <= win_start {
            continue;
        }
        let env = EventEvalEnv {
            section_start_song_step: span.start_step as f64,
            bpm: span.bpm,
            time_signature: span.time_signature,
            scale: &span.scale,
            section_swing: span.swing,
            capo: span.capo,
            harmony_source: span.harmony_source,
            pins: Some(&span.pins),
            live: live_values,
            active_nodes: Some(&span.active_nodes),
            active_windows: Some(&span.active_windows),
            section_bound_nodes: Some(&bound_nodes),
            solo_nodes: solo_events.as_ref(),
            mute_overrides: Some(&span.mute_overrides),
            node_phase_offsets: Some(&span.phase_offsets),
            node_transposes: Some(&span.transposes),
            unmute_node: None,
            ancestor_activated: false,
        };
        let no_harmony_env = EventEvalEnv {
            harmony_source: None,
            ..env
        };

        let mut source_cache: BTreeMap<NodeId, Vec<EvalEvent>> = BTreeMap::new();
        for route in &event_routes {
            let base_evs = match source_cache.get(&route.ev_source) {
                Some(cached) => cached.clone(),
                None => {
                    let evs = evaluate_events_window(
                        &project.graph,
                        route.ev_source,
                        &env,
                        win_start,
                        win_end,
                    )?;
                    source_cache.insert(route.ev_source, evs.clone());
                    evs
                }
            };
            let mut eval_evs = if let Some(ev_route) = route.route_filter {
                filter_events_by_route(&project.graph, base_evs, ev_route, &no_harmony_env)
            } else {
                base_evs
            };
            if eval_evs.is_empty() {
                continue;
            }
            extend_legato_slide_gates(&mut eval_evs);
            emit_route_events(
                &project.graph,
                span,
                route,
                &eval_evs,
                &lowered,
                total_steps,
                &mut step_buckets,
                &mut locks_pool,
                &mut required_ids,
            );
        }

        for ft in &filter_trigs {
            let flt_muted = span
                .mute_overrides
                .get(&ft.filter_nid)
                .copied()
                .unwrap_or_else(|| project.graph.node(ft.filter_nid).is_none_or(|n| n.muted));
            if flt_muted {
                continue;
            }
            let base_evs = match source_cache.get(&ft.ev_source) {
                Some(cached) => cached.clone(),
                None => {
                    let evs = evaluate_events_window(
                        &project.graph,
                        ft.ev_source,
                        &env,
                        win_start,
                        win_end,
                    )?;
                    source_cache.insert(ft.ev_source, evs.clone());
                    evs
                }
            };
            let eval_evs = if let Some(ev_route) = ft.route_filter {
                filter_events_by_route(&project.graph, base_evs, ev_route, &no_harmony_env)
            } else {
                base_evs
            };
            let lane_id = Some(FILTER_TRIG_LANE_BIT | ft.device_id);
            for ev in &eval_evs {
                let abs_pos = (span.start_step as f64) + ev.step_pos;
                if !abs_pos.is_finite() || abs_pos < 0.0 {
                    continue;
                }
                let step_slot = abs_pos.floor() as usize;
                if step_slot >= total_steps {
                    continue;
                }
                let offset = ((abs_pos - (step_slot as f64)) as f32).clamp(0.0, 0.9999);
                let vel = ev.velocity.clamp(0.0, 1.0);
                if step_slot < MAX_FILTER_ENV_STEPS && vel > 0.0 {
                    if let Some(grid) = filter_trig_grids.get_mut(&ft.device_id) {
                        let vel_u8 = (vel * 127.0).round().clamp(1.0, 127.0) as u8;
                        grid[step_slot] = grid[step_slot].max(vel_u8);
                    }
                }
                let score_ev = ScoreEvent {
                    inst_idx: SIDECHAIN_ONLY_INST,
                    lane_id,
                    offset,
                    midi: 60,
                    velocity: vel,
                    gate: ev.gate.clamp(MIN_GATE_STEPS, MAX_GATE_STEPS),
                    chord: [ResolvedChordTone::default(); MAX_CHORD_TONES],
                    chord_len: 0,
                    lock_start: 0,
                    lock_len: 0,
                }
                .with_port_mask(PortMask::TrigOnly);
                step_buckets[step_slot].push((PortMask::TrigOnly.order_rank(), score_ev));
            }
        }
    }

    let pat_len = total_steps.clamp(1, MAX_FILTER_ENV_STEPS) as u8;
    for (dev_id, steps) in filter_trig_grids {
        lowered.mixer.filter_env_triggers.push((
            dev_id,
            CompiledFilterPattern {
                resolution: 16,
                length: pat_len,
                smooth_attack: false,
                steps,
            },
        ));
    }

    let mut flat_events = Vec::new();
    let mut step_ranges = Vec::with_capacity(total_steps);
    for bucket in &mut step_buckets {
        bucket.sort_by(|(ra, a), (rb, b)| {
            a.offset
                .total_cmp(&b.offset)
                .then_with(|| ra.cmp(rb))
                .then_with(|| a.inst_idx.cmp(&b.inst_idx))
                .then_with(|| a.midi.cmp(&b.midi))
        });
        let start = flat_events.len() as u32;
        for (_, ev) in bucket.drain(..) {
            flat_events.push(ev);
        }
        let end = flat_events.len() as u32;
        step_ranges.push((start, end));
    }

    let mod_lanes = build_dynamic_mod_lanes(
        project,
        &timeline,
        &lowered,
        &bound_nodes,
        live_values,
        total_steps,
    );
    lowered.mixer.automations = build_dynamic_mixer_automations(
        project,
        &timeline,
        &lowered,
        &bound_nodes,
        live_values,
        total_steps,
    );

    let uniform_bpm = timeline
        .step_bpm
        .iter()
        .all(|&b| (b - project.meta.bpm).abs() <= 1e-6);
    let step_bpm = if uniform_bpm {
        Vec::new()
    } else {
        timeline.step_bpm.clone()
    };

    let score = ScoreWindow {
        title: project.meta.title.clone(),
        bpm: first_span.map_or(project.meta.bpm, |s| s.bpm),
        time_signature: first_span.map_or(project.meta.time_signature, |s| s.time_signature),
        root_midi: first_span.map_or(project.meta.scale.root_midi, |s| s.scale.root_midi),
        scale: first_span.map_or_else(
            || project.meta.scale.intervals.clone(),
            |s| s.scale.intervals.clone(),
        ),
        bars: timeline.total_bars.max(1),
        end_rule: timeline.end_rule,
        live_window: None,
        instruments: lowered.instruments,
        mixer: lowered.mixer,
        events: flat_events,
        step_ranges,
        step_bpm,
        locks: locks_pool,
        mod_lanes,
        required_instrument_ids: required_ids.into_iter().collect(),
    };
    score.validate()?;

    Ok(ExecutionPlan {
        timeline,
        score,
        voice_groups: lowered.voice_groups,
        stream_ops: lowered.stream_ops,
        send_wires: lowered.send_wires,
        master_pdc_frames: lowered.master_pdc_frames,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct EventRouteKey {
    low_midi: u8,
    high_midi: u8,
    root_override: Option<u8>,
    low_vel_bits: u32,
    high_vel_bits: u32,
    choke_group: Option<u8>,
    transpose: i8,
}

impl EventRouteKey {
    #[inline]
    fn from_route(r: EventRoute) -> Self {
        Self {
            low_midi: r.low_midi,
            high_midi: r.high_midi,
            root_override: r.root_override,
            low_vel_bits: r.low_vel.to_bits(),
            high_vel_bits: r.high_vel.to_bits(),
            choke_group: r.choke_group,
            transpose: r.transpose,
        }
    }
}

#[derive(Clone, Debug)]
struct SidechainTarget {
    dst_nid: NodeId,
    target_ch: ChannelRef,
    depth: f32,
    rec_ms: f32,
    source_lane: u64,
}

#[derive(Clone, Debug)]
struct CompiledEventRoute {
    ev_source: NodeId,
    route_filter: Option<EventRoute>,
    vg_idx: Option<usize>,
    wired_zones: Vec<(u16, PortMask)>,
    sidechain_targets: Vec<SidechainTarget>,
}

#[derive(Clone, Debug)]
struct FilterTrigRoute {
    ev_source: NodeId,
    route_filter: Option<EventRoute>,
    filter_nid: NodeId,
    device_id: u64,
}

fn collect_event_routes(
    graph: &ProjectGraph,
    lowered: &LoweredAudioGraph,
    init_ctx: &ControlEvalCtx<'_>,
) -> (Vec<CompiledEventRoute>, Vec<FilterTrigRoute>) {
    let mut member_loc: BTreeMap<NodeId, (usize, u16)> = BTreeMap::new();
    for (vg_idx, vg) in lowered.voice_groups.iter().enumerate() {
        for (zid, members) in &vg.zone_members {
            for &nid in members {
                member_loc.insert(nid, (vg_idx, *zid));
            }
        }
    }

    type ZoneWireMap = BTreeMap<
        (NodeId, Option<EventRouteKey>, usize, u16),
        (Option<EventRoute>, BTreeSet<InPort>),
    >;
    let mut zone_port_wires: ZoneWireMap = BTreeMap::new();
    let mut zone_explicit_pitch_sources: BTreeMap<(usize, u16), BTreeSet<NodeId>> = BTreeMap::new();
    let mut zone_explicit_trig_sources: BTreeMap<(usize, u16), BTreeSet<NodeId>> = BTreeMap::new();
    let mut zone_events_sources: BTreeMap<(usize, u16), BTreeSet<NodeId>> = BTreeMap::new();
    let mut zone_has_control_pitch: BTreeSet<(usize, u16)> = BTreeSet::new();
    let mut choke_entries: Vec<(NodeId, Option<EventRoute>, usize, u16)> = Vec::new();
    let mut filter_trigs: Vec<FilterTrigRoute> = Vec::new();
    let mut sidechain_by_src: BTreeMap<NodeId, Vec<SidechainTarget>> = BTreeMap::new();
    let mut filtered_sidechains: Vec<(NodeId, EventRoute, SidechainTarget)> = Vec::new();

    for wire in graph.wires().values() {
        if wire.muted {
            continue;
        }
        let Some(src_node) = graph.node(wire.from.0) else {
            continue;
        };
        let Some(sig) = out_port_signal(&src_node.body, wire.from.1) else {
            continue;
        };
        if sig == SignalKind::Control && wire.to.1 == InPort::PitchCv {
            if let Some(&(vg_idx, zid)) = member_loc.get(&wire.to.0) {
                let is_internal = lowered.voice_groups[vg_idx]
                    .zone_members
                    .iter()
                    .any(|(z, m)| *z == zid && m.contains(&wire.from.0));
                if !is_internal {
                    zone_has_control_pitch.insert((vg_idx, zid));
                }
            }
            continue;
        }
        if sig != SignalKind::Events {
            continue;
        }

        let route_opt = match wire.payload {
            WirePayload::Events(r) => Some(r),
            _ => None,
        };
        let route_key = route_opt.map(EventRouteKey::from_route);

        match wire.to.1 {
            InPort::Events | InPort::PitchCv | InPort::TrigIn => {
                if let Some(&(vg_idx, zid)) = member_loc.get(&wire.to.0) {
                    let entry = zone_port_wires
                        .entry((wire.from.0, route_key, vg_idx, zid))
                        .or_insert_with(|| (route_opt, BTreeSet::new()));
                    entry.1.insert(wire.to.1);
                    match wire.to.1 {
                        InPort::Events => {
                            zone_events_sources
                                .entry((vg_idx, zid))
                                .or_default()
                                .insert(wire.from.0);
                        }
                        InPort::PitchCv => {
                            zone_explicit_pitch_sources
                                .entry((vg_idx, zid))
                                .or_default()
                                .insert(wire.from.0);
                        }
                        InPort::TrigIn => {
                            zone_explicit_trig_sources
                                .entry((vg_idx, zid))
                                .or_default()
                                .insert(wire.from.0);
                        }
                        _ => {}
                    }
                } else if wire.to.1 == InPort::TrigIn {
                    if let Some(&(_ch, dev_id, EffectKindTag::Filter)) =
                        lowered.effect_devices.get(&wire.to.0)
                    {
                        filter_trigs.push(FilterTrigRoute {
                            ev_source: wire.from.0,
                            route_filter: route_opt,
                            filter_nid: wire.to.0,
                            device_id: dev_id,
                        });
                    }
                }
            }
            InPort::Choke => {
                if let Some(&(vg_idx, zid)) = member_loc.get(&wire.to.0) {
                    choke_entries.push((wire.from.0, route_opt, vg_idx, zid));
                }
            }
            InPort::SidechainTrig => {
                if let Some((target_ch, depth, rec_ms)) =
                    resolve_sidechain_target(graph, wire, lowered, init_ctx)
                {
                    if let Some(ev_route) = route_opt {
                        let lane = SIDECHAIN_WIRE_LANE_BIT | wire.id.get();
                        filtered_sidechains.push((
                            wire.from.0,
                            ev_route,
                            SidechainTarget {
                                dst_nid: wire.to.0,
                                target_ch,
                                depth,
                                rec_ms,
                                source_lane: lane,
                            },
                        ));
                    } else {
                        sidechain_by_src
                            .entry(wire.from.0)
                            .or_default()
                            .push(SidechainTarget {
                                dst_nid: wire.to.0,
                                target_ch,
                                depth,
                                rec_ms,
                                source_lane: wire.from.0.get(),
                            });
                    }
                }
            }
            _ => {}
        }
    }

    type VgZoneGroup = BTreeMap<
        (NodeId, Option<EventRouteKey>, usize),
        (Option<EventRoute>, Vec<(u16, PortMask)>),
    >;
    let mut vg_wired_zones: VgZoneGroup = BTreeMap::new();

    for ((ev_src, route_key, vg_idx, zid), (route_opt, ports)) in zone_port_wires {
        let has_events = ports.contains(&InPort::Events);
        let has_pitch = ports.contains(&InPort::PitchCv);
        let has_trig = ports.contains(&InPort::TrigIn);
        let vg = &lowered.voice_groups[vg_idx];

        let other_explicit_pitch = zone_explicit_pitch_sources
            .get(&(vg_idx, zid))
            .is_some_and(|s| s.iter().any(|&id| id != ev_src))
            || zone_has_control_pitch.contains(&(vg_idx, zid));
        let other_explicit_trig = zone_explicit_trig_sources
            .get(&(vg_idx, zid))
            .is_some_and(|s| s.iter().any(|&id| id != ev_src));
        let other_events_exists = zone_events_sources
            .get(&(vg_idx, zid))
            .is_some_and(|s| s.iter().any(|&id| id != ev_src));

        let port_mask = if has_events {
            let wants_pitch = has_pitch || !other_explicit_pitch;
            let wants_trig = has_trig || !other_explicit_trig;
            match (wants_pitch, wants_trig) {
                (true, true) => PortMask::PitchAndTrig,
                (true, false) => PortMask::PitchOnly,
                (false, true) => PortMask::TrigOnly,
                (false, false) => continue,
            }
        } else if has_pitch && has_trig {
            PortMask::PitchAndTrig
        } else if has_pitch {
            if other_explicit_trig || other_events_exists || vg.ungated_drone {
                PortMask::PitchOnly
            } else {
                PortMask::PitchAndTrig
            }
        } else if other_explicit_pitch || other_events_exists {
            PortMask::TrigOnly
        } else {
            PortMask::PitchAndTrig
        };

        vg_wired_zones
            .entry((ev_src, route_key, vg_idx))
            .or_insert_with(|| (route_opt, Vec::new()))
            .1
            .push((zid, port_mask));
    }

    let mut routes = Vec::new();
    let mut sidechain_attached = BTreeSet::new();

    for ((ev_src, route_key, vg_idx), (route_opt, wired_zones)) in vg_wired_zones {
        let sc = if route_key.is_none() && sidechain_attached.insert(ev_src) {
            sidechain_by_src.remove(&ev_src).unwrap_or_default()
        } else {
            Vec::new()
        };
        routes.push(CompiledEventRoute {
            ev_source: ev_src,
            route_filter: route_opt,
            vg_idx: Some(vg_idx),
            wired_zones,
            sidechain_targets: sc,
        });
    }

    for (ev_src, route_opt, vg_idx, zid) in choke_entries {
        routes.push(CompiledEventRoute {
            ev_source: ev_src,
            route_filter: route_opt,
            vg_idx: Some(vg_idx),
            wired_zones: vec![(zid, PortMask::ChokeOnly)],
            sidechain_targets: Vec::new(),
        });
    }

    for (ev_src, ev_route, target) in filtered_sidechains {
        routes.push(CompiledEventRoute {
            ev_source: ev_src,
            route_filter: Some(ev_route),
            vg_idx: None,
            wired_zones: Vec::new(),
            sidechain_targets: vec![target],
        });
    }

    for (ev_src, sc) in sidechain_by_src {
        if !sc.is_empty() {
            routes.push(CompiledEventRoute {
                ev_source: ev_src,
                route_filter: None,
                vg_idx: None,
                wired_zones: Vec::new(),
                sidechain_targets: sc,
            });
        }
    }

    (routes, filter_trigs)
}

fn resolve_sidechain_target(
    graph: &ProjectGraph,
    wire: &SmartWire,
    lowered: &LoweredAudioGraph,
    ctx: &ControlEvalCtx<'_>,
) -> Option<(ChannelRef, f32, f32)> {
    let dst_nid = wire.to.0;
    let node = graph.node(dst_nid)?;
    match &node.body {
        NodeBody::Bus(bus) => {
            let ch = *lowered.bus_channels.get(&dst_nid)?;
            let base_depth =
                resolve_node_param_denorm(graph, dst_nid, BusSpec::PARAM_DUCK_DEPTH, ctx)
                    .unwrap_or(bus.duck_depth)
                    .clamp(0.0, 1.0);
            let depth = match resolve_signal_wire_payload(graph, wire, ctx) {
                None => base_depth,
                Some((_, amt, _, _)) => {
                    let wire_amt = amt.abs().clamp(0.0, 1.0);
                    if (wire_amt - 1.0).abs() < 1e-6 {
                        base_depth
                    } else if (base_depth - 0.75).abs() < 1e-6 {
                        wire_amt
                    } else {
                        (base_depth * wire_amt).clamp(0.0, 1.0)
                    }
                }
            };
            let rec = resolve_node_param_denorm(graph, dst_nid, BusSpec::PARAM_DUCK_RELEASE, ctx)
                .unwrap_or(bus.duck_release_ms)
                .clamp(DUCK_RECOVERY_MIN_MS, DUCK_RECOVERY_MAX_MS);
            Some((ch, depth, rec))
        }
        NodeBody::Compressor(comp) => {
            let &(ch, _, _) = lowered.effect_devices.get(&dst_nid)?;
            let depth = resolve_signal_wire_payload(graph, wire, ctx)
                .map_or(0.75, |(_, amt, _, _)| amt.abs().clamp(0.0, 1.0));
            let rec =
                resolve_node_param_denorm(graph, dst_nid, CompressorPatch::PARAM_RELEASE, ctx)
                    .unwrap_or(comp.release_ms)
                    .clamp(DUCK_RECOVERY_MIN_MS, DUCK_RECOVERY_MAX_MS);
            Some((ch, depth, rec))
        }
        _ => None,
    }
}

fn register_sidechain_ducks(
    graph: &ProjectGraph,
    routes: &[CompiledEventRoute],
    lowered: &mut LoweredAudioGraph,
) {
    let mut next_duck_id = 1_u64;
    for route in routes {
        for sc in &route.sidechain_targets {
            if lowered.mixer.ducks.len() >= MAX_DUCKS {
                break;
            }
            let name = graph.node(sc.dst_nid).map_or_else(
                || format!("SC {next_duck_id}"),
                |n| format!("SC {}", n.name),
            );
            let clean_name: String = name
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect();
            lowered.mixer.ducks.push(Duck {
                id: next_duck_id,
                name: if clean_name.is_empty() {
                    format!("SC {next_duck_id}")
                } else {
                    clean_name
                },
                source_lane: sc.source_lane,
                target: sc.target_ch,
                depth: sc.depth.clamp(0.0, 1.0),
                recovery_ms: sc.rec_ms.clamp(DUCK_RECOVERY_MIN_MS, DUCK_RECOVERY_MAX_MS),
            });
            next_duck_id += 1;
        }
    }
}

fn extend_legato_slide_gates(events: &mut [EvalEvent]) {
    if events.len() < 2 {
        return;
    }
    for i in 0..events.len() - 1 {
        if events[i].slide || events[i + 1].slide {
            let gap = (events[i + 1].step_pos - events[i].step_pos) as f32;
            if gap > 0.0 && events[i].gate <= gap + 0.02 {
                events[i].gate = (gap + 0.12).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
            }
        }
    }
}

fn merge_port_masks(a: PortMask, b: PortMask) -> PortMask {
    if a == b {
        a
    } else {
        PortMask::PitchAndTrig
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_route_events(
    graph: &ProjectGraph,
    span: &SectionSpan,
    route: &CompiledEventRoute,
    eval_evs: &[EvalEvent],
    lowered: &LoweredAudioGraph,
    total_steps: usize,
    step_buckets: &mut [Vec<(u8, ScoreEvent)>],
    locks_pool: &mut Vec<ParamLock>,
    required_ids: &mut BTreeSet<u64>,
) {
    let lane_id = route.sidechain_targets.first().map(|sc| sc.source_lane);

    let Some(vg_idx) = route.vg_idx else {
        for ev in eval_evs {
            let abs_pos = (span.start_step as f64) + ev.step_pos;
            if !abs_pos.is_finite() || abs_pos < 0.0 {
                continue;
            }
            let step_slot = abs_pos.floor() as usize;
            if step_slot >= total_steps {
                continue;
            }
            let offset = ((abs_pos - (step_slot as f64)) as f32).clamp(0.0, 0.9999);
            let score_ev = ScoreEvent {
                inst_idx: SIDECHAIN_ONLY_INST,
                lane_id,
                offset,
                midi: 60,
                velocity: ev.velocity.clamp(0.0, 1.0),
                gate: ev.gate.clamp(MIN_GATE_STEPS, MAX_GATE_STEPS),
                chord: [ResolvedChordTone::default(); MAX_CHORD_TONES],
                chord_len: 0,
                lock_start: 0,
                lock_len: 0,
            }
            .with_port_mask(PortMask::TrigOnly);
            step_buckets[step_slot].push((PortMask::TrigOnly.order_rank(), score_ev));
        }
        return;
    };

    let vg = &lowered.voice_groups[vg_idx];
    let Some(inst) = lowered.instruments.get(usize::from(vg.inst_idx)) else {
        return;
    };
    if !span.mute_overrides.is_empty() {
        let mut any_member = false;
        let mut all_muted = true;
        for (_, members) in &vg.zone_members {
            for &nid in members {
                any_member = true;
                let muted = span
                    .mute_overrides
                    .get(&nid)
                    .copied()
                    .unwrap_or_else(|| graph.node(nid).is_none_or(|n| n.muted));
                if !muted {
                    all_muted = false;
                    break;
                }
            }
            if !all_muted {
                break;
            }
        }
        if any_member && all_muted {
            return;
        }
    }
    required_ids.insert(vg.inst_id);
    let inst_idx = vg.inst_idx;
    let poly_cap = vg.poly_voices;

    // Dedicated explicit `InPort::Choke` emission (`PortMask::ChokeOnly`).
    if route
        .wired_zones
        .iter()
        .all(|&(_, pm)| pm == PortMask::ChokeOnly)
    {
        for ev in eval_evs {
            let abs_pos = (span.start_step as f64) + ev.step_pos;
            if !abs_pos.is_finite() || abs_pos < 0.0 {
                continue;
            }
            let step_slot = abs_pos.floor() as usize;
            if step_slot >= total_steps {
                continue;
            }
            let offset = ((abs_pos - (step_slot as f64)) as f32).clamp(0.0, 0.9999);
            let score_ev = ScoreEvent {
                inst_idx,
                lane_id: None,
                offset,
                midi: 60,
                velocity: ev.velocity.clamp(0.0, 1.0),
                gate: ev.gate.clamp(MIN_GATE_STEPS, MAX_GATE_STEPS),
                chord: [ResolvedChordTone::default(); MAX_CHORD_TONES],
                chord_len: 0,
                lock_start: 0,
                lock_len: 0,
            }
            .with_port_mask(PortMask::ChokeOnly);
            step_buckets[step_slot].push((PortMask::ChokeOnly.order_rank(), score_ev));
        }
        return;
    }

    for ev in eval_evs {
        let abs_pos = (span.start_step as f64) + ev.step_pos;
        if !abs_pos.is_finite() || abs_pos < 0.0 {
            continue;
        }
        let step_slot = abs_pos.floor() as usize;
        if step_slot >= total_steps {
            continue;
        }
        let offset = ((abs_pos - (step_slot as f64)) as f32).clamp(0.0, 0.9999);
        let gate = ev.gate.clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
        let vel = ev.velocity.clamp(0.0, 1.0);

        let lock_start = locks_pool.len() as u32;
        let mut lock_added = 0_u16;
        for &(target, norm) in ev.locks.iter().take(MAX_LOCKS_PER_NOTE) {
            if let Some(pl) = resolve_voice_param_lock(graph, vg, target, norm) {
                locks_pool.push(pl);
                lock_added += 1;
            }
        }

        let tones = ev.pitch.resolve_tones(&span.scale, 0);
        match tones.as_deref() {
            None | Some([]) => {
                // Unpitched `EvalPitch::Trigger`: emit at each wired zone's `root_midi`.
                let mut trigger_dispatches: Vec<(u8, PortMask)> = Vec::new();
                for &(zid, pmask) in &route.wired_zones {
                    if pmask == PortMask::PitchOnly {
                        continue;
                    }
                    let z_root = inst.rack.zone(zid).map_or(60, |z| z.root_midi);
                    if !trigger_dispatches.contains(&(z_root, pmask)) {
                        trigger_dispatches.push((z_root, pmask));
                    }
                }
                if trigger_dispatches.is_empty() {
                    if lane_id.is_some() {
                        let sc_ev = ScoreEvent {
                            inst_idx: SIDECHAIN_ONLY_INST,
                            lane_id,
                            offset,
                            midi: 60,
                            velocity: vel,
                            gate,
                            chord: [ResolvedChordTone::default(); MAX_CHORD_TONES],
                            chord_len: 0,
                            lock_start: 0,
                            lock_len: 0,
                        }
                        .with_port_mask(PortMask::TrigOnly);
                        step_buckets[step_slot].push((PortMask::TrigOnly.order_rank(), sc_ev));
                    }
                    continue;
                }
                for (disp_idx, (z_root, pmask)) in trigger_dispatches.into_iter().enumerate() {
                    let score_ev = ScoreEvent {
                        inst_idx,
                        lane_id: (disp_idx == 0).then_some(lane_id).flatten(),
                        offset,
                        midi: z_root,
                        velocity: vel,
                        gate,
                        chord: [ResolvedChordTone::default(); MAX_CHORD_TONES],
                        chord_len: 0,
                        lock_start,
                        lock_len: lock_added,
                    }
                    .with_port_mask(pmask)
                    .with_slide(ev.slide)
                    .with_poly_voice_cap(poly_cap);
                    step_buckets[step_slot].push((pmask.order_rank(), score_ev));
                }
            }
            Some(all_tones) => {
                let mut matched_tones: Vec<u8> = Vec::with_capacity(all_tones.len());
                let mut merged_mask: Option<PortMask> = None;
                for &m in all_tones {
                    let mut tone_matched = false;
                    for &(zid, pmask) in &route.wired_zones {
                        let matches_zone = inst.rack.zone(zid).is_some_and(|z| {
                            if pmask == PortMask::PitchOnly {
                                m >= z.low_midi && m <= z.high_midi
                            } else {
                                z.matches(m, vel)
                            }
                        });
                        if matches_zone {
                            tone_matched = true;
                            merged_mask = Some(match merged_mask {
                                Some(prev) => merge_port_masks(prev, pmask),
                                None => pmask,
                            });
                        }
                    }
                    if tone_matched {
                        matched_tones.push(m);
                    }
                }

                let Some(eff_mask) = merged_mask else {
                    if lane_id.is_some() {
                        let sc_ev = ScoreEvent {
                            inst_idx: SIDECHAIN_ONLY_INST,
                            lane_id,
                            offset,
                            midi: all_tones[0],
                            velocity: vel,
                            gate,
                            chord: [ResolvedChordTone::default(); MAX_CHORD_TONES],
                            chord_len: 0,
                            lock_start: 0,
                            lock_len: 0,
                        }
                        .with_port_mask(PortMask::TrigOnly);
                        step_buckets[step_slot].push((PortMask::TrigOnly.order_rank(), sc_ev));
                    }
                    continue;
                };

                let root_midi = matched_tones[0];
                let mut chord = [ResolvedChordTone::default(); MAX_CHORD_TONES];
                let extra = matched_tones.len().saturating_sub(1).min(MAX_CHORD_TONES);
                for (i, &m) in matched_tones[1..1 + extra].iter().enumerate() {
                    chord[i] = ResolvedChordTone {
                        midi: m,
                        velocity: vel,
                        gate,
                    };
                }

                let score_ev = ScoreEvent {
                    inst_idx,
                    lane_id,
                    offset,
                    midi: root_midi,
                    velocity: vel,
                    gate,
                    chord,
                    chord_len: extra as u8,
                    lock_start,
                    lock_len: lock_added,
                }
                .with_port_mask(eff_mask)
                .with_slide(ev.slide)
                .with_poly_voice_cap(poly_cap);

                step_buckets[step_slot].push((eff_mask.order_rank(), score_ev));
            }
        }
    }
}

/// Collect all nodes explicitly bound by any `Section` activation wire or orchestration delta.
pub fn collect_section_bound_nodes(graph: &ProjectGraph) -> BTreeSet<NodeId> {
    let mut bound = BTreeSet::new();
    for w in graph.wires().values() {
        if !w.muted && w.from.1 == OutPort::Activate && w.to.1 == InPort::ScoreActivate {
            bound.insert(w.to.0);
        }
    }
    for node in graph.nodes().values() {
        if let NodeBody::Section(sec) = &node.body {
            for d in &sec.deltas {
                match *d {
                    SectionDelta::Activate { node: id, .. }
                    | SectionDelta::Suppress { node: id } => {
                        bound.insert(id);
                    }
                    SectionDelta::Swap {
                        inherited,
                        replacement,
                    } => {
                        bound.insert(inherited);
                        bound.insert(replacement);
                    }
                    SectionDelta::MuteOverride {
                        node: id,
                        muted: true,
                    } => {
                        bound.insert(id);
                    }
                    SectionDelta::Pin { .. }
                    | SectionDelta::MuteOverride { muted: false, .. }
                    | SectionDelta::PhaseOffset { .. }
                    | SectionDelta::Transpose { .. } => {}
                }
            }
        }
    }
    bound
}

fn collect_solo_event_nodes(graph: &ProjectGraph) -> Option<BTreeSet<NodeId>> {
    let mut solo = BTreeSet::new();
    for (&nid, node) in graph.nodes() {
        if node.solo
            && matches!(
                node.body,
                NodeBody::Notes(_)
                    | NodeBody::Euclidean(_)
                    | NodeBody::Transform(_)
                    | NodeBody::Split(_)
            )
        {
            solo.insert(nid);
        }
    }
    (!solo.is_empty()).then_some(solo)
}
