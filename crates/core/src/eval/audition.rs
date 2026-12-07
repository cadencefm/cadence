//! Unified node & group audition compiler (`compile_audition_score`, `compile_audition_plan`)
//! implementing `docs/spec/graph-model.md` §7.3:
//! - `Section`: loops isolated 1-pass section slice (`EndRule::Loop`).
//! - `Notes` / `Euclidean` / `Transform` / `Split`: loops 1 pattern cycle through downstream
//!   synth/kit (or injects a clean demo pattern/zone roll when a `Split` has no upstream feeder,
//!   or a synthesized default preview voice when unconnected).
//! - `Curve` / `Macro`: loops section slice (injecting a modulated preview synth if silent).
//! - `Dsp` / `Sampler` / `Effect` / `Bus` / `Group`: injects a steady gated reference note
//!   (`C3 = MIDI 48`, or `root_midi` on `Sampler` pads) followed by clean release tail
//!   drain steps (`EndRule::Stop`).

use super::audition_routing::{
    activate_all_control_modulators, clear_all_solos, collect_event_audition_chain,
    estimate_release_tail_ms, insert_default_preview_synth, insert_preview_synth_with_filter,
    install_isolated_section, mute_unrelated_sources, prepare_grouped_audio_audition,
    prepare_stream_or_rig_audition, prune_non_audition_event_sinks, strip_all_event_routes,
    unmute_and_ensure_master_path,
};
use super::bar_map::step_seconds_at_bpm;
use super::compile::{compile_graph_project_in, CompileContext};
use super::events::event_node_period_steps_in;
use crate::graph::{
    ActivationSpec, CombineMode, GroupId, GroupScope, InPort, NodeBody, NodeId, NoteSpan,
    NotesSpec, OutPort, PitchSpec, Project, WireCurve, WireId, WirePayload, MAX_BARS_PER_PATTERN,
};
use crate::music::EndRule;
use crate::score::ScoreWindow;
use anyhow::{Context, Result};

/// Reference synth pitch for `Dsp` / `Effect` / `Poly` audition (`C3 = MIDI 48`).
pub const AUDITION_REFERENCE_MIDI: u8 = 48;
/// Default steady sustain duration in 16th-note steps for reference note audition.
pub const AUDITION_GATE_STEPS: f32 = 8.0;

/// Isolated preview compilation result for any [`NodeId`] in a [`Project`].
#[derive(Clone, Debug, PartialEq)]
pub struct AuditionPlan {
    pub target: NodeId,
    pub score: ScoreWindow,
    pub gate_steps: f32,
    pub release_tail_steps: u32,
}

/// Compile an isolated preview [`ScoreWindow`] for `target` in `project`.
pub fn compile_audition_score(project: &Project, target: NodeId) -> Result<ScoreWindow> {
    compile_audition_score_in(project, target, &CompileContext::empty())
}

/// Compile an isolated preview [`ScoreWindow`] for `target` using an explicit [`CompileContext`].
pub fn compile_audition_score_in(
    project: &Project,
    target: NodeId,
    ctx: &CompileContext<'_>,
) -> Result<ScoreWindow> {
    Ok(compile_audition_plan_in(project, target, ctx)?.score)
}

/// Compile an isolated preview [`ScoreWindow`] for a [`GroupId`] (`Poly` or `Visual`).
pub fn compile_group_audition_score(project: &Project, group_id: GroupId) -> Result<ScoreWindow> {
    compile_group_audition_score_in(project, group_id, &CompileContext::empty())
}

/// Compile an isolated preview [`ScoreWindow`] for a [`GroupId`] using an explicit [`CompileContext`].
pub fn compile_group_audition_score_in(
    project: &Project,
    group_id: GroupId,
    ctx: &CompileContext<'_>,
) -> Result<ScoreWindow> {
    let grp = project
        .graph
        .group(group_id)
        .with_context(|| format!("Group {group_id} does not exist"))?;
    let target = match &grp.scope {
        GroupScope::Visual => grp
            .members
            .iter()
            .copied()
            .find(|&nid| {
                project
                    .graph
                    .node(nid)
                    .is_some_and(|n| matches!(n.body, NodeBody::Split(_)))
            })
            .or_else(|| grp.members.first().copied()),
        GroupScope::Poly { .. } => grp.members.first().copied(),
    }
    .with_context(|| {
        format!(
            "Group '{}' ({group_id}) has no member nodes to audition",
            grp.name
        )
    })?;
    compile_audition_score_in(project, target, ctx)
}

/// Compile an [`AuditionPlan`] (including `gate_steps` and `release_tail_steps`) for `target`.
pub fn compile_audition_plan(project: &Project, target: NodeId) -> Result<AuditionPlan> {
    compile_audition_plan_in(project, target, &CompileContext::empty())
}

/// Compile an [`AuditionPlan`] for `target` using an explicit [`CompileContext`].
pub fn compile_audition_plan_in(
    project: &Project,
    target: NodeId,
    ctx: &CompileContext<'_>,
) -> Result<AuditionPlan> {
    let node = project
        .graph
        .node(target)
        .with_context(|| format!("Audition target node {target} does not exist"))?;

    match &node.body {
        NodeBody::Section(_) => compile_section_audition(project, target, ctx),
        NodeBody::Notes(_)
        | NodeBody::Euclidean(_)
        | NodeBody::Transform(_)
        | NodeBody::Variation(_) => compile_events_audition(project, target, ctx),
        NodeBody::Split(_) => compile_split_audition(project, target, ctx),
        NodeBody::Curve(_) | NodeBody::Macro(_) => compile_control_audition(project, target, ctx),
        _ => compile_audio_node_audition(project, target, ctx),
    }
}

fn compile_split_audition(
    project: &Project,
    target: NodeId,
    ctx: &CompileContext<'_>,
) -> Result<AuditionPlan> {
    let has_upstream = project
        .graph
        .wires()
        .values()
        .any(|w| !w.muted && w.to == (target, InPort::Events));
    if has_upstream {
        return compile_events_audition(project, target, ctx);
    }

    let mut aud = project.clone();
    clear_all_solos(&mut aud.graph);
    if let Some(n) = aud.graph.nodes.get_mut(&target) {
        n.muted = false;
    }

    let (_, downstream_emitters, downstream_sinks) =
        collect_event_audition_chain(&mut aud.graph, target);
    prune_non_audition_event_sinks(&mut aud.graph, &downstream_emitters);

    let master_id = aud
        .graph
        .master_bus_id()
        .context("Project missing Master bus")?;
    let resolved = project.resolve_section(project.start_section).ok();
    let bpm = resolved
        .as_ref()
        .map_or(project.meta.bpm, |r| r.bpm)
        .clamp(20.0, 300.0);
    let spb = resolved
        .as_ref()
        .map_or(project.meta.time_signature, |r| r.time_signature)
        .steps_per_bar()
        .max(1);

    let mut demo_hits: Vec<(u8, f32)> = Vec::new();
    for w in aud.graph.wires().values() {
        if !w.muted && w.from == (target, OutPort::Out) {
            if let WirePayload::Events(route) = w.payload {
                let vel = ((route.low_vel + route.high_vel) * 0.5).clamp(0.15, 0.90);
                demo_hits.push((route.low_midi, vel));
            }
        }
    }
    demo_hits.sort_by_key(|&(midi, _)| midi);
    demo_hits.truncate(8);

    let mut sinks = downstream_sinks;
    if sinks.is_empty() {
        let preview_vco = insert_default_preview_synth(&mut aud.graph, master_id)?;
        aud.graph.connect_wire(
            (target, OutPort::Out),
            (preview_vco, InPort::Events),
            WirePayload::events_default(),
        )?;
        sinks.push((preview_vco, InPort::Events));
        if demo_hits.is_empty() {
            demo_hits.push((AUDITION_REFERENCE_MIDI, 0.85));
        }
    } else {
        for &(dst, _) in &sinks {
            unmute_and_ensure_master_path(&mut aud.graph, dst, master_id)?;
        }
    }
    if demo_hits.is_empty() {
        demo_hits.push((AUDITION_REFERENCE_MIDI, 0.85));
    }
    mute_unrelated_sources(&mut aud.graph, target, &sinks);

    let hit_stride = 2_u16;
    let pattern_end = (demo_hits.len() as u16) * hit_stride;
    let tail_ms = estimate_release_tail_ms(&aud.graph, bpm);
    let step_ms = (step_seconds_at_bpm(bpm) * 1_000.0).max(10.0);
    let release_tail_steps = ((tail_ms / step_ms).ceil() as u32).clamp(8, 64);
    let needed_steps = u32::from(pattern_end) + release_tail_steps;
    let bars = needed_steps.div_ceil(spb as u32).clamp(1, 64) as u16;
    let total_steps = u32::from(bars) * (spb as u32);
    let actual_tail_steps = total_steps.saturating_sub(u32::from(pattern_end));

    let aud_sec = install_isolated_section(&mut aud, resolved.as_ref(), bars, EndRule::Stop)?;
    activate_all_control_modulators(&mut aud.graph, aud_sec)?;

    let events: Vec<NoteSpan> = demo_hits
        .into_iter()
        .enumerate()
        .map(|(idx, (midi, vel))| {
            NoteSpan::at_step((idx as u16) * hit_stride, PitchSpec::Midi(midi))
                .with_gate_steps(1.5)
                .with_velocity(vel)
        })
        .collect();
    let notes_id = aud.graph.insert_node(
        "Split Audition Demo",
        NodeBody::Notes(NotesSpec {
            length_bars: bars.clamp(1, MAX_BARS_PER_PATTERN),
            events,
            ..NotesSpec::default()
        }),
    )?;
    aud.graph.connect_wire(
        (aud_sec, OutPort::Activate),
        (notes_id, InPort::ScoreActivate),
        WirePayload::activate_default(),
    )?;
    aud.graph.connect_wire(
        (notes_id, OutPort::Out),
        (target, InPort::Events),
        WirePayload::events_default(),
    )?;

    let score = compile_graph_project_in(&aud, ctx)?;
    Ok(AuditionPlan {
        target,
        score,
        gate_steps: f32::from(pattern_end),
        release_tail_steps: actual_tail_steps,
    })
}

fn compile_section_audition(
    project: &Project,
    section_id: NodeId,
    ctx: &CompileContext<'_>,
) -> Result<AuditionPlan> {
    let mut aud = project.clone();
    aud.start_section = section_id;
    aud.meta.end_rule = EndRule::Loop;
    if let Some(sec) = aud.graph.nodes.get_mut(&section_id) {
        sec.muted = false;
    }
    let score_wires: Vec<WireId> = aud
        .graph
        .wires()
        .iter()
        .filter_map(|(&wid, w)| {
            (w.from == (section_id, OutPort::Out) && w.to.1 == InPort::ScoreIn).then_some(wid)
        })
        .collect();
    for wid in score_wires {
        aud.graph.disconnect_wire(wid);
    }
    let score = compile_graph_project_in(&aud, ctx)?;
    Ok(AuditionPlan {
        target: section_id,
        score,
        gate_steps: 0.0,
        release_tail_steps: 0,
    })
}

fn compile_events_audition(
    project: &Project,
    target: NodeId,
    ctx: &CompileContext<'_>,
) -> Result<AuditionPlan> {
    let mut aud = project.clone();
    clear_all_solos(&mut aud.graph);
    if let Some(n) = aud.graph.nodes.get_mut(&target) {
        n.muted = false;
    }

    let (upstream_feeders, downstream_emitters, downstream_sinks) =
        collect_event_audition_chain(&mut aud.graph, target);
    prune_non_audition_event_sinks(&mut aud.graph, &downstream_emitters);

    let resolved = project.resolve_section(project.start_section).ok();
    let ts = resolved
        .as_ref()
        .map_or(project.meta.time_signature, |r| r.time_signature);
    let spb = ts.steps_per_bar().max(1);
    // Size the loop window to the longest active emitter period so downstream `Every`/`Concat`/`TimeScale`
    // transforms play a complete pattern cycle.
    let mut period = event_node_period_steps_in(&aud.graph, target, ts)?.max(1.0);
    for &emit_id in &downstream_emitters {
        if let Ok(p) = event_node_period_steps_in(&aud.graph, emit_id, ts) {
            period = period.max(p);
        }
    }
    let bars = ((period / (spb as f64)).ceil() as u16).clamp(1, 64);

    let aud_sec = install_isolated_section(&mut aud, resolved.as_ref(), bars, EndRule::Loop)?;
    for &ev_nid in upstream_feeders.iter().chain(downstream_emitters.iter()) {
        let already = aud.graph.wires().values().any(|w| {
            w.from == (aud_sec, OutPort::Activate) && w.to == (ev_nid, InPort::ScoreActivate)
        });
        if !already {
            let mut spec = ActivationSpec::full();
            if let Some(res) = resolved.as_ref() {
                if let Some(&ph) = res.phase_offsets.get(&ev_nid) {
                    spec = spec.with_phase(ph);
                }
                if let Some(&tr) = res.transposes.get(&ev_nid) {
                    spec = spec.with_transpose(tr);
                }
            }
            let _ = aud.graph.connect_wire(
                (aud_sec, OutPort::Activate),
                (ev_nid, InPort::ScoreActivate),
                WirePayload::activate(spec),
            );
        }
    }
    activate_all_control_modulators(&mut aud.graph, aud_sec)?;

    let master_id = aud
        .graph
        .master_bus_id()
        .context("Project missing Master bus")?;

    if downstream_sinks.is_empty() {
        let preview_vco = insert_default_preview_synth(&mut aud.graph, master_id)?;
        aud.graph.connect_wire(
            (target, OutPort::Out),
            (preview_vco, InPort::PitchCv),
            WirePayload::signal_default(),
        )?;
        mute_unrelated_sources(&mut aud.graph, target, &[(preview_vco, InPort::PitchCv)]);
    } else {
        for &(dst, _) in &downstream_sinks {
            unmute_and_ensure_master_path(&mut aud.graph, dst, master_id)?;
        }
        mute_unrelated_sources(&mut aud.graph, target, &downstream_sinks);
    }

    let score = compile_graph_project_in(&aud, ctx)?;
    Ok(AuditionPlan {
        target,
        score,
        gate_steps: 0.0,
        release_tail_steps: 0,
    })
}

fn compile_control_audition(
    project: &Project,
    target: NodeId,
    ctx: &CompileContext<'_>,
) -> Result<AuditionPlan> {
    let mut aud = project.clone();
    clear_all_solos(&mut aud.graph);
    if let Some(n) = aud.graph.nodes.get_mut(&target) {
        n.muted = false;
    }
    aud.meta.end_rule = EndRule::Loop;
    let score_wires: Vec<WireId> = aud
        .graph
        .wires()
        .iter()
        .filter_map(|(&wid, w)| (w.to.1 == InPort::ScoreIn).then_some(wid))
        .collect();
    for wid in score_wires {
        aud.graph.disconnect_wire(wid);
    }

    let has_active_events = aud.graph.wires().values().any(|w| {
        !w.muted
            && w.from == (aud.start_section, OutPort::Activate)
            && aud.graph.node(w.to.0).is_some_and(|n| {
                matches!(
                    n.body,
                    NodeBody::Notes(_)
                        | NodeBody::Euclidean(_)
                        | NodeBody::Transform(_)
                        | NodeBody::Variation(_)
                        | NodeBody::Split(_)
                )
            })
    });

    if !has_active_events {
        let master_id = aud
            .graph
            .master_bus_id()
            .context("Project missing Master bus")?;
        let (vco_id, flt_id) = insert_preview_synth_with_filter(&mut aud.graph, master_id)?;
        let notes_id = aud.graph.insert_node(
            "Audition Notes",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: (0..4)
                    .map(|i| {
                        NoteSpan::at_step(i * 4, PitchSpec::Midi(AUDITION_REFERENCE_MIDI))
                            .with_gate_steps(3.0)
                            .with_velocity(0.85)
                    })
                    .collect(),
                ..NotesSpec::default()
            }),
        )?;
        let start_sec = aud.start_section;
        aud.graph.connect_wire(
            (start_sec, OutPort::Activate),
            (notes_id, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )?;
        aud.graph.connect_wire(
            (notes_id, OutPort::Out),
            (vco_id, InPort::PitchCv),
            WirePayload::signal_default(),
        )?;
        let _ = aud.graph.connect_wire(
            (target, OutPort::Out),
            (
                flt_id,
                InPort::Param(crate::rack::FilterModule::PARAM_CUTOFF),
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.45,
                range: None,
                curve: WireCurve::Linear,
            },
        );
    }
    activate_all_control_modulators(&mut aud.graph, aud.start_section)?;

    let score = compile_graph_project_in(&aud, ctx)?;
    Ok(AuditionPlan {
        target,
        score,
        gate_steps: 0.0,
        release_tail_steps: 0,
    })
}

fn compile_audio_node_audition(
    project: &Project,
    target: NodeId,
    ctx: &CompileContext<'_>,
) -> Result<AuditionPlan> {
    let mut aud = project.clone();
    clear_all_solos(&mut aud.graph);
    strip_all_event_routes(&mut aud.graph);
    if let Some(n) = aud.graph.nodes.get_mut(&target) {
        n.muted = false;
    }

    let master_id = aud
        .graph
        .master_bus_id()
        .context("Project missing Master bus")?;
    let resolved = project.resolve_section(project.start_section).ok();
    let bpm = resolved
        .as_ref()
        .map_or(project.meta.bpm, |r| r.bpm)
        .clamp(20.0, 300.0);
    let spb = resolved
        .as_ref()
        .map_or(project.meta.time_signature, |r| r.time_signature)
        .steps_per_bar()
        .max(1);

    let target_group = aud
        .graph
        .node(target)
        .and_then(|n| n.group)
        .and_then(|gid| aud.graph.group(gid).cloned());

    let (ref_midi, trig_targets) =
        if let Some(grp) = target_group.filter(|g| matches!(g.scope, GroupScope::Poly { .. })) {
            prepare_grouped_audio_audition(&mut aud.graph, target, &grp, master_id)?
        } else {
            prepare_stream_or_rig_audition(&mut aud.graph, target, master_id)?
        };

    // Mute any other unrelated ungated continuous oscillators so only the auditioned path sounds.
    mute_unrelated_sources(&mut aud.graph, target, &trig_targets);

    let tail_ms = estimate_release_tail_ms(&aud.graph, bpm);
    let step_ms = (step_seconds_at_bpm(bpm) * 1_000.0).max(10.0);
    let release_tail_steps = ((tail_ms / step_ms).ceil() as u32).clamp(8, 64);
    let needed_steps = (AUDITION_GATE_STEPS.ceil() as u32) + release_tail_steps;
    let bars = needed_steps.div_ceil(spb as u32).clamp(1, 64) as u16;
    let total_steps = u32::from(bars) * (spb as u32);
    let actual_tail_steps = total_steps.saturating_sub(AUDITION_GATE_STEPS.ceil() as u32);

    let aud_sec = install_isolated_section(&mut aud, resolved.as_ref(), bars, EndRule::Stop)?;
    activate_all_control_modulators(&mut aud.graph, aud_sec)?;

    if !trig_targets.is_empty() {
        let notes_id = aud.graph.insert_node(
            "Audition Gate",
            NodeBody::Notes(NotesSpec {
                length_bars: bars.clamp(1, MAX_BARS_PER_PATTERN),
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(ref_midi))
                    .with_gate_steps(AUDITION_GATE_STEPS)
                    .with_velocity(0.85)],
                ..NotesSpec::default()
            }),
        )?;
        aud.graph.connect_wire(
            (aud_sec, OutPort::Activate),
            (notes_id, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )?;
        for (dst_nid, dst_port) in trig_targets {
            let _ = aud.graph.connect_wire(
                (notes_id, OutPort::Out),
                (dst_nid, dst_port),
                WirePayload::signal_default(),
            );
        }
    }

    let score = compile_graph_project_in(&aud, ctx)?;
    Ok(AuditionPlan {
        target,
        score,
        gate_steps: AUDITION_GATE_STEPS,
        release_tail_steps: actual_tail_steps,
    })
}
