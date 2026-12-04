//! Top-level [`WorkspaceView`] projector: Chrome bar, Score Ribbon, and Compass Cluster.

use super::surfaces::{build_drawer, build_jam_hud, build_radial, build_sheet};
use super::*;
use crate::cluster::{FocusPane, SolvedCard};
use crate::jam::JamController;
use crate::radial::{PetalRole, PetalTag, RadialEffect, RadialKind};
use crate::score_walk::resolve_live_param_norm;
use crate::starfield::solve_starfield_with_timeline;
use crate::App;
use cadence_core::config::TopBarMeterMode;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{
    ClusterEndpoint, GroupScope, InPort, NodeBody, NodeId, OutPort, ParamTarget, Project,
    ResolvedSection, TransformOp, TransposeMode, WirePayload,
};
use std::collections::{BTreeMap, BTreeSet};

const DEFAULT_AUDIO_SAMPLE_RATE_HZ: u32 = 48_000;
const DEFAULT_AUDIO_BUFFER_FRAMES: u32 = 256;
const STEPS_PER_WHOLE_NOTE: u64 = 16;

pub fn project_workspace(app: &App, telemetry: &AudioTelemetry) -> WorkspaceView {
    let project = app.doc.project();
    let revision = app.doc.revision();
    let timeline = app
        .nav
        .view_cache
        .timeline(project, revision, &app.live_values);
    let playing = app.transport.playing || telemetry.playing;
    let cur_step = if telemetry.playing {
        telemetry.absolute_step
    } else {
        app.transport.step
    };
    let step_frac = if telemetry.playing {
        telemetry.step_fraction
    } else {
        app.transport.step_fraction
    }
    .clamp(0.0, 1.0);

    let active_span = timeline.span_at_step(cur_step);
    let resolved_sec = active_span
        .filter(|sp| sp.section_id == app.nav.active_section)
        .map(|sp| sp.resolved.clone())
        .or_else(|| project.resolve_section(app.nav.active_section).ok())
        .or_else(|| project.resolve_section(project.start_section).ok());
    let section_pins = resolved_sec.as_ref().map(|r| &r.pins);
    let active_nodes = resolved_sec.as_ref().map(|r| &r.active_nodes);
    let bound_nodes = app.nav.view_cache.bound_nodes(project, revision);

    let song_step = (cur_step as f64) + f64::from(step_frac);
    let section_step = active_span.map_or(song_step, |sp| {
        let wrapped = if timeline.total_steps > 0 {
            ((cur_step % timeline.total_steps) as f64) + f64::from(step_frac)
        } else {
            song_step
        };
        wrapped - (sp.start_step as f64)
    });
    let eff_bpm = resolved_sec.as_ref().map_or(project.meta.bpm, |r| r.bpm);
    let eval_ctx = ControlEvalCtx::at_song_step(song_step, eff_bpm)
        .with_section(section_step, section_pins)
        .with_live(Some(&app.live_values))
        .with_activation(active_nodes, Some(bound_nodes.as_ref()));

    let solved = app.nav.view_cache.solved_cluster(
        project,
        revision,
        app.nav.center_id,
        app.nav.active_section,
        timeline.as_ref(),
    );
    let starfield_layout = solve_starfield_with_timeline(
        project,
        app.nav.active_section,
        &app.starfield,
        timeline.as_ref(),
    );
    let (flash_tags, starfield_flash_tags, flash_active, flash_two_hop, flash_prefix) =
        extract_flash_tags(app);
    let transport_active =
        playing || telemetry.audition_active || app.transport.audition_node.is_some();
    let beat_phase = (((cur_step % 4) as f32 + step_frac) * 0.25).fract();

    let chrome = build_chrome(
        app,
        project,
        timeline.as_ref(),
        resolved_sec.as_ref(),
        playing,
        cur_step,
        telemetry,
    );
    let ribbon = build_ribbon(app, timeline.as_ref(), playing, cur_step, step_frac);
    let (arrangement_ribbon, illuminated_nodes) = super::starfield::build_arrangement_ribbon_view(
        app,
        project,
        timeline.as_ref(),
        playing,
        cur_step,
        step_frac,
    );
    let starfield = super::starfield::build_starfield_view(
        app,
        project,
        &starfield_layout,
        &illuminated_nodes,
        &starfield_flash_tags,
        flash_active,
        flash_prefix,
        transport_active,
        beat_phase,
        &eval_ctx,
        telemetry,
    );
    let moons = super::starfield::build_corner_moons_view(
        app,
        project,
        &starfield_layout,
        timeline.as_ref(),
        resolved_sec.as_ref(),
        playing,
        cur_step,
        beat_phase,
        &eval_ctx,
        telemetry,
    );
    let lens =
        super::lens::build_lens_view(app, project, &eval_ctx, cur_step, step_frac, telemetry);
    let cluster = build_cluster(
        app,
        project,
        solved.as_ref(),
        &flash_tags,
        flash_active,
        flash_two_hop,
        transport_active,
        beat_phase,
        &eval_ctx,
        telemetry,
    );
    let drawer = build_drawer(app, project, &eval_ctx, cur_step, step_frac, telemetry);
    let mut jam_hud = build_jam_hud(app, project, resolved_sec.as_ref());
    if let Some(jh) = &mut jam_hud {
        let scale = resolved_sec
            .as_ref()
            .map_or(&project.meta.scale, |r| &r.scale);
        jh.scale_label = JamController::inline_scale_chord_hint(scale, app.jam.chord_latch);
    }
    // Inline `f`/`ff` Flash stamps tag pills directly onto Starfield & Cluster cards
    // with zero center RadialHalo occlusion over the Hero.
    let mut radial = if flash_active {
        None
    } else {
        build_radial(app, project, &eval_ctx)
    };
    if let (Some(rv), Some(hint)) = (
        radial.as_mut(),
        app.modals.radial().and_then(|r| r.exact_input_hint()),
    ) {
        rv.title = format!("{} · {hint}", rv.title);
    }
    let sheet = app.modals.sheet().map(|s| build_sheet(app, s, telemetry));
    let confirm = app.modals.confirm().map(|c| ConfirmView {
        title: c.title.clone(),
        message: c.message.clone(),
        confirm_label: c.confirm_label.clone(),
        save_and_continue_label: c.save_and_continue_label.clone(),
        cancel_label: c.cancel_label.clone(),
    });
    let footer_hints = crate::commands::footer_hints_for(crate::commands::active_surface(app));

    WorkspaceView {
        theme: app.config.theme,
        ui_scale: app.config.clamped_ui_scale(),
        font_family: app.config.font_family,
        mode: app.starfield.mode,
        mode_badge: app.mode_badge(),
        status_banner: app.status.clone(),
        status_toast: app.status_toast().map(str::to_owned),
        show_key_hints: app.config.show_key_hints,
        footer_hints,
        chrome,
        ribbon,
        arrangement_ribbon,
        starfield,
        moons,
        lens,
        cluster,
        drawer,
        jam_hud,
        radial,
        sheet,
        confirm,
    }
}

fn build_chrome(
    app: &App,
    project: &Project,
    timeline: &crate::score_walk::ScoreTimeline,
    resolved: Option<&ResolvedSection>,
    playing: bool,
    cur_step: u64,
    telemetry: &AudioTelemetry,
) -> ChromeBarView {
    let active_span = timeline.span_at_step(cur_step);
    let active_section_name = project
        .graph
        .node(app.nav.active_section)
        .map_or_else(|| "Section".into(), |n| n.name.clone());
    let active_pass_label = active_span.map_or_else(
        || "1/1".into(),
        |sp| format!("{}/{}", sp.pass, sp.total_passes),
    );
    let cord_register = app.authoring.cord_source.and_then(|(nid, port)| {
        project
            .graph
            .node(nid)
            .map(|n| format!("{} · {port:?}", n.name))
    });
    let yank_register = app.authoring.blueprint.as_ref().map(|p| p.name.clone());
    let any_solo = project.graph.nodes().values().any(|n| n.solo);
    let show_meter = !matches!(app.config.top_bar_meter, TopBarMeterMode::Off);

    let max_master_pk = telemetry.master_peak[0].max(telemetry.master_peak[1]);
    let master_peak = show_meter.then_some(telemetry.master_peak);
    let master_peak_norm = show_meter.then_some([
        meter_level_to_norm(telemetry.master_peak[0]),
        meter_level_to_norm(telemetry.master_peak[1]),
    ]);
    let master_peak_db_label = show_meter.then(|| {
        if telemetry.master_clipped {
            "CLIP".to_string()
        } else {
            cadence_core::dsp::format_gain_db(max_master_pk)
        }
    });

    let wrapped_step = if timeline.total_steps > 0 {
        cur_step % timeline.total_steps
    } else {
        cur_step
    };
    let bar_span = timeline.bar_map.bar_at_step(wrapped_step);
    let steps_per_beat =
        (STEPS_PER_WHOLE_NOTE / u64::from(bar_span.meter.denominator.max(1))).max(1);
    let rel_step = wrapped_step.saturating_sub(bar_span.start_step);
    let playhead_label = format!(
        "{:03}.{}.{}",
        bar_span.bar + 1,
        (rel_step / steps_per_beat) + 1,
        (rel_step % steps_per_beat) + 1
    );
    let eff_scale = resolved.map_or(&project.meta.scale, |r| &r.scale);
    let key_scale_label = format!(
        "{} {}",
        cadence_core::music::note_name(eff_scale.root_midi),
        eff_scale.label()
    );
    let sr = if telemetry.sample_rate == 0 {
        DEFAULT_AUDIO_SAMPLE_RATE_HZ
    } else {
        telemetry.sample_rate
    };
    let buf = if telemetry.health.buffer_frames == 0 {
        DEFAULT_AUDIO_BUFFER_FRAMES
    } else {
        telemetry.health.buffer_frames
    };
    let sr_str = if sr % 1_000 == 0 {
        format!("{}k", sr / 1_000)
    } else {
        format!("{:.1}k", sr as f32 / 1_000.0)
    };
    let xrun_warning = telemetry.health.xrun_count > 0 || telemetry.health.overloaded;
    let audio_pill = if xrun_warning {
        format!("!XRUN · {sr_str} · {buf}")
    } else {
        format!("{sr_str} · {buf}")
    };

    ChromeBarView {
        title: project.meta.title.clone(),
        mode: app.starfield.mode,
        revision: app.doc.revision(),
        dirty: app.doc.dirty(),
        playing,
        playhead_label,
        bpm: resolved.map_or(project.meta.bpm, |r| r.bpm),
        meter: resolved.map_or(project.meta.time_signature, |r| r.time_signature),
        key_scale_label,
        audio_pill,
        xrun_warning,
        cam_zoom: app.starfield.cam_zoom,
        active_section_name,
        active_pass_label,
        cord_register,
        yank_register,
        any_solo,
        record_armed: app.transport.record_armed,
        vamp_enabled: app.transport.vamp,
        follow_enabled: app.transport.follow,
        audition_node: app.transport.audition_node,
        midi_learn_badge: app
            .midi
            .learning
            .map(|t| format!("LEARN · {}", app.midi.target_label(project, t))),
        cpu_load: app
            .config
            .show_top_bar_cpu
            .then_some(telemetry.health.cpu_load),
        master_peak,
        master_peak_norm,
        master_peak_db_label,
        master_hot: max_master_pk > 1.0,
        master_clipped: telemetry.master_clipped,
        master_waveform: if show_meter {
            telemetry.master_waveform.clone()
        } else {
            Vec::new()
        },
    }
}

fn build_ribbon(
    app: &App,
    timeline: &crate::score_walk::ScoreTimeline,
    playing: bool,
    cur_step: u64,
    step_fraction: f32,
) -> ScoreRibbonView {
    let total_bars = timeline.total_bars.max(1) as f32;
    let wrapped_step = if timeline.total_steps > 0 {
        (cur_step % timeline.total_steps) as f32 + step_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let active_idx = timeline.span_at_step(cur_step).map(|s| s.index);
    let spans = timeline
        .spans
        .iter()
        .map(|sp| {
            let is_active = active_idx == Some(sp.index);
            let is_focused_context = sp.section_id == app.nav.active_section;
            let is_cued = app.transport.cued_section.is_some_and(|(sid, pass)| {
                sid == sp.section_id && pass.is_none_or(|p| p == sp.pass)
            });
            let playhead_local_fraction = if is_active && sp.steps > 0 {
                let local = (wrapped_step - sp.start_step as f32) / sp.steps as f32;
                Some(local.clamp(0.0, 1.0))
            } else {
                None
            };
            RibbonSpanView {
                section_id: sp.section_id,
                name: sp.name.clone(),
                pass_label: (sp.total_passes > 1)
                    .then(|| format!("{}/{}", sp.pass, sp.total_passes)),
                start_bar: sp.start_bar,
                bars: sp.bars,
                width_fraction: f32::from(sp.bars) / total_bars,
                pickup_steps: sp.pickup_steps,
                has_loop_back: sp.has_loop_back,
                is_active,
                is_focused_context,
                is_cued,
                is_vamped: is_active && app.transport.vamp,
                playhead_local_fraction,
            }
        })
        .collect();

    let playhead_fraction = if timeline.total_steps > 0 {
        (wrapped_step / timeline.total_steps as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    ScoreRibbonView {
        spans,
        total_bars: timeline.total_bars,
        total_steps: timeline.total_steps,
        playhead_fraction,
        playing,
        cued_section: app.transport.cued_section,
        vamp_enabled: app.transport.vamp,
    }
}

type FlashTagProjection = (
    BTreeMap<ClusterEndpoint, SafeTag>,
    BTreeMap<ClusterEndpoint, String>,
    bool,
    bool,
    Option<char>,
);

fn extract_flash_tags(app: &App) -> FlashTagProjection {
    let mut safe_map = BTreeMap::new();
    let mut label_map = BTreeMap::new();
    let Some(rad) = app.modals.radial() else {
        return (safe_map, label_map, false, false, None);
    };
    let RadialKind::Flash { two_hop } = rad.kind else {
        return (safe_map, label_map, false, false, None);
    };
    for (idx, petal) in rad.petals.iter().enumerate() {
        if let PetalRole::Action(RadialEffect::CommitEndpoint(ep)) = &petal.role {
            if let Some(badge) = rad.petal_badge(idx) {
                label_map.insert(*ep, badge);
            }
            if !rad.flash_pairs.contains_key(&idx) {
                if let PetalTag::Safe(tag) = petal.tag {
                    safe_map.insert(*ep, tag);
                }
            }
        }
    }
    (safe_map, label_map, true, two_hop, rad.flash_prefix)
}

fn format_transform_op(op: &TransformOp) -> String {
    match op {
        TransformOp::Transpose { amount, mode } => match mode {
            TransposeMode::Semitones => format!("{amount:+}st"),
            TransposeMode::Degrees => format!("{amount:+}deg"),
        },
        TransformOp::Fold {
            low_midi,
            high_midi,
        } => format!(
            "fold({}..{})",
            cadence_core::music::note_name(*low_midi),
            cadence_core::music::note_name(*high_midi)
        ),
        TransformOp::Arp {
            rate_div, octaves, ..
        } => {
            if *octaves > 1 {
                format!("arp(×{rate_div} · {octaves}oct)")
            } else {
                format!("arp(×{rate_div})")
            }
        }
        TransformOp::Follow { voice_lead } => {
            if *voice_lead {
                "follow(vl)".into()
            } else {
                "follow".into()
            }
        }
        TransformOp::Velocity { scale } => format!("vel {}%", (scale * 100.0).round() as i32),
        TransformOp::TimeScale { num, den } => format!("time({num}/{den})"),
        TransformOp::Swing { amount } => format!("swing {}%", (amount * 100.0).round() as i32),
        TransformOp::Rotate { steps } => format!("rot({steps:+})"),
        TransformOp::Reverse => "rev".into(),
        TransformOp::Ratchet { count, .. } => format!("ratchet(×{count})"),
        TransformOp::Degrade { prob, .. } => format!("prob {}%", (prob * 100.0).round() as i32),
        TransformOp::Every { period, op, .. } => {
            format!("every {period}: {}", format_transform_op(op))
        }
        TransformOp::Mask => "mask".into(),
        TransformOp::Shape => "shape".into(),
        TransformOp::Concat => "concat".into(),
        TransformOp::Stack => "stack".into(),
    }
}

fn format_node_summary(
    project: &Project,
    nid: NodeId,
    kind_label: &str,
    params: &[ParamChipView],
) -> String {
    let Some(node) = project.graph.node(nid) else {
        return kind_label.to_string();
    };
    match &node.body {
        NodeBody::Section(sec) => {
            let resolved = project.resolve_section(nid).ok();
            let bars = resolved.as_ref().map_or(sec.bars, |r| r.bars);
            let bpm = resolved.as_ref().map_or(project.meta.bpm, |r| r.bpm);
            if let Some(base_id) = sec.base_section {
                let base_name = project
                    .graph
                    .node(base_id)
                    .map_or("Base", |n| n.name.as_str());
                format!("Δ {base_name} · {bars}b · {bpm:.0} BPM")
            } else {
                let scale_str = resolved.as_ref().map_or_else(
                    || {
                        format!(
                            "{} {}",
                            cadence_core::music::note_name(project.meta.scale.root_midi),
                            project.meta.scale.label()
                        )
                    },
                    |r| {
                        format!(
                            "{} {}",
                            cadence_core::music::note_name(r.scale.root_midi),
                            r.scale.label()
                        )
                    },
                );
                format!("{bars}b · {bpm:.0} BPM · {scale_str}")
            }
        }
        NodeBody::Transform(op) => {
            let op_expr = format_transform_op(op);
            let src_name = project
                .graph
                .wires()
                .values()
                .find(|w| {
                    !w.muted && w.to.0 == nid && matches!(w.to.1, InPort::MainIn | InPort::Events)
                })
                .and_then(|w| project.graph.node(w.from.0))
                .map(|n| n.name.as_str());
            match src_name {
                Some(src) => format!("▸ {src} |> {op_expr}"),
                None => format!("▸ {op_expr}"),
            }
        }
        NodeBody::Notes(ns) => format!(
            "Notes · {} · {}b",
            crate::sheet::pluralize(ns.events.len(), "hit", "hits"),
            ns.length_bars
        ),
        NodeBody::Euclidean(eu) => {
            format!("Euclid · {}/{} · rot {}", eu.pulses, eu.steps, eu.rotate)
        }
        NodeBody::Split(_) => {
            let zones = project
                .graph
                .wires()
                .values()
                .filter(|w| {
                    !w.muted
                        && w.from == (nid, OutPort::Out)
                        && matches!(w.payload, WirePayload::Events(_))
                })
                .count();
            format!(
                "Split · {}",
                crate::sheet::pluralize(zones, "zone", "zones")
            )
        }
        _ => {
            if let Some(first) = params.first() {
                format!("{kind_label} · {} {}", first.label, first.value_text)
            } else {
                kind_label.to_string()
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_cluster(
    app: &App,
    project: &Project,
    solved: &crate::cluster::SolvedCluster,
    flash_tags: &BTreeMap<ClusterEndpoint, SafeTag>,
    flash_active: bool,
    flash_two_hop: bool,
    transport_active: bool,
    beat_phase: f32,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
) -> ClusterGraphView {
    let cord_nid = app.authoring.cord_source.map(|(nid, _)| nid);
    let yank_name = app.authoring.blueprint.as_ref().map(|p| p.name.as_str());

    let mk_card = |sc: &SolvedCard| -> ClusterCardView {
        match sc.endpoint {
            ClusterEndpoint::Node(nid) => {
                let node = project.graph.node(nid);
                let title = node.map_or_else(|| format!("Node {nid}"), |n| n.name.clone());
                let kind_label = node.map_or("Node", |n| n.body.kind_label()).to_string();
                let muted = node.is_some_and(|n| n.muted);
                let solo = node.is_some_and(|n| n.solo);
                let group_badge = node
                    .and_then(|n| n.group)
                    .and_then(|gid| project.graph.group(gid))
                    .map(|g| format!("⊞ {}", g.name));
                let mut params = Vec::new();
                if let Some(n) = node {
                    let resolved_section = if matches!(n.body, NodeBody::Section(_)) {
                        project.resolve_section(nid).ok()
                    } else {
                        None
                    };
                    for spec in n.body.param_specs().iter().take(3) {
                        let (base_norm, inherited_section_param) =
                            match (&n.body, spec.id.0, &resolved_section) {
                                (NodeBody::Section(sec), 1, Some(res)) if sec.bpm.is_none() => {
                                    (spec.scale.normalize(res.bpm as f32), true)
                                }
                                (NodeBody::Section(sec), 2, Some(res)) if sec.swing.is_none() => {
                                    (spec.scale.normalize(res.swing), true)
                                }
                                _ => (
                                    n.body.read_param_norm(spec.id).unwrap_or(spec.default_norm),
                                    false,
                                ),
                            };
                        let eff_norm = if inherited_section_param {
                            base_norm
                        } else {
                            resolve_live_param_norm(
                                &project.graph,
                                ParamTarget::node(nid, spec.id),
                                eval_ctx,
                            )
                            .unwrap_or(base_norm)
                        };
                        params.push(ParamChipView {
                            param_id: spec.id,
                            label: spec.name.to_string(),
                            value_text: spec.format(eff_norm),
                            base_norm,
                            effective_norm: eff_norm,
                            default_norm: spec.default_norm,
                            bipolar: spec.scale.is_bipolar(),
                            modulated: (eff_norm - base_norm).abs() > 1e-4,
                        });
                    }
                }
                let summary_line = format_node_summary(project, nid, &kind_label, &params);
                ClusterCardView {
                    endpoint: sc.endpoint,
                    sector: sc.sector,
                    rect: sc.rect,
                    is_cord_source: cord_nid == Some(nid),
                    is_yank_source: yank_name == Some(title.as_str()),
                    title,
                    kind_label,
                    summary_line,
                    domain: sc.domain,
                    muted,
                    solo,
                    group_badge,
                    is_hub: sc.sector.is_none(),
                    is_focused: app.nav.focus == sc.endpoint,
                    is_active_context: sc.is_active_context,
                    flash_tag: flash_tags.get(&sc.endpoint).copied(),
                    params,
                    activity: telemetry.node_activity.get(&nid).copied().unwrap_or(0.0),
                }
            }
            ClusterEndpoint::FoldedGroup(gid) => {
                let group = project.graph.group(gid);
                let title = group.map_or_else(|| format!("Group {gid}"), |g| g.name.clone());
                let member_count = group.map_or(0, |g| g.members.len());
                let kind_label = match group.map(|g| &g.scope) {
                    Some(GroupScope::Poly { voices, .. }) => format!("Poly({voices}) Group"),
                    Some(GroupScope::Visual) | None => "Visual Group".into(),
                };
                let summary_line = format!(
                    "{kind_label} · {}",
                    crate::sheet::pluralize(member_count, "node", "nodes")
                );
                let muted = group.is_some_and(|g| {
                    !g.members.is_empty()
                        && g.members
                            .iter()
                            .all(|&m| project.graph.node(m).is_some_and(|n| n.muted))
                });
                let solo = group.is_some_and(|g| {
                    g.members
                        .iter()
                        .any(|&m| project.graph.node(m).is_some_and(|n| n.solo))
                });
                let mut params = Vec::new();
                if let Some(g) = group {
                    for (_, lbl, mnid, pid) in g.macro_pins.iter().take(3) {
                        if let Some(spec) = project
                            .graph
                            .node(*mnid)
                            .and_then(|n| n.body.param_spec(*pid))
                        {
                            let base = project
                                .graph
                                .node(*mnid)
                                .and_then(|n| n.body.read_param_norm(*pid))
                                .unwrap_or(spec.default_norm);
                            let eff = resolve_live_param_norm(
                                &project.graph,
                                ParamTarget::node(*mnid, *pid),
                                eval_ctx,
                            )
                            .unwrap_or(base);
                            params.push(ParamChipView {
                                param_id: *pid,
                                label: lbl.clone(),
                                value_text: spec.format(eff),
                                base_norm: base,
                                effective_norm: eff,
                                default_norm: spec.default_norm,
                                bipolar: spec.scale.is_bipolar(),
                                modulated: (eff - base).abs() > 1e-4,
                            });
                        }
                    }
                }
                ClusterCardView {
                    endpoint: sc.endpoint,
                    sector: sc.sector,
                    rect: sc.rect,
                    is_cord_source: false,
                    is_yank_source: yank_name == Some(title.as_str()),
                    title,
                    kind_label,
                    summary_line,
                    domain: sc.domain,
                    muted,
                    solo,
                    group_badge: Some("⊞ GRP".into()),
                    is_hub: false,
                    is_focused: app.nav.focus == sc.endpoint,
                    is_active_context: false,
                    flash_tag: flash_tags.get(&sc.endpoint).copied(),
                    params,
                    activity: 0.0,
                }
            }
        }
    };

    let wires = solved
        .wires
        .iter()
        .map(|sw| {
            let pulse = if transport_active && !sw.is_context_cord {
                sw.wire_ids
                    .iter()
                    .filter_map(|wid| telemetry.wire_activity.get(wid).copied())
                    .fold(0.0_f32, f32::max)
            } else {
                0.0
            };
            SmartWireView {
                wire_ids: sw.wire_ids.clone(),
                primary_wire: sw.primary_wire,
                from: sw.from,
                to: sw.to,
                sector: sw.sector,
                domain: sw.domain,
                coercion: sw.coercion,
                p0: sw.p0,
                ctrl1: sw.ctrl1,
                ctrl2: sw.ctrl2,
                p3: sw.p3,
                midpoint: sw.midpoint,
                corridor_px: sw.corridor_px,
                modifier_pill: sw.summary.clone(),
                muted: sw.muted,
                is_focused: app.nav.focus != solved.hub.endpoint
                    && (sw.from == app.nav.focus || sw.to == app.nav.focus),
                is_context_cord: sw.is_context_cord,
                pulse,
            }
        })
        .collect();

    // On-demand `a` ghosts: emit strictly while `a` Attach mode is armed.
    let ghosts = if app.nav.pending_attach {
        solved
            .ghosts
            .iter()
            .map(|g| GhostSlotView {
                dir: g.dir,
                rect: g.rect,
                label: g.label.to_string(),
                armed: true,
            })
            .collect()
    } else {
        Vec::new()
    };

    let visible_eps: BTreeSet<ClusterEndpoint> =
        solved.all_cards().into_iter().map(|c| c.endpoint).collect();
    let mut flash_outer = Vec::new();
    if flash_active && flash_two_hop {
        if let Some(rad) = app.modals.radial() {
            for petal in &rad.petals {
                if let (PetalTag::Safe(tag), PetalRole::Action(RadialEffect::CommitEndpoint(ep))) =
                    (petal.tag, &petal.role)
                {
                    if !visible_eps.contains(ep) {
                        flash_outer.push((tag, petal.label.clone()));
                    }
                }
            }
        }
    }

    let hub = mk_card(&solved.hub);
    let breadcrumb_ctx = project
        .graph
        .node(app.nav.active_section)
        .map_or_else(|| "Section".into(), |n| n.name.clone());
    let breadcrumb_hub = hub.title.clone();
    let hub_kind_badge = hub.kind_label.to_ascii_uppercase();
    let breadcrumb_cursor = (app.nav.focus != solved.hub.endpoint).then(|| match app.nav.focus {
        ClusterEndpoint::Node(nid) => project
            .graph
            .node(nid)
            .map_or_else(|| format!("Node {nid}"), |n| n.name.clone()),
        ClusterEndpoint::FoldedGroup(gid) => project
            .graph
            .group(gid)
            .map_or_else(|| format!("Group {gid}"), |g| format!("⊞ {}", g.name)),
    });

    ClusterGraphView {
        hub,
        north: solved.north.iter().map(mk_card).collect(),
        west: solved.west.iter().map(mk_card).collect(),
        east: solved.east.iter().map(mk_card).collect(),
        south: solved.south.iter().map(mk_card).collect(),
        wires,
        ghosts,
        drawer_has_focus: app.leaf.is_open() && app.nav.focus_pane == FocusPane::Drawer,
        breadcrumb_ctx,
        breadcrumb_hub,
        breadcrumb_cursor,
        hub_kind_badge,
        flash_active,
        flash_two_hop,
        flash_outer,
        transport_active,
        beat_phase,
    }
}
