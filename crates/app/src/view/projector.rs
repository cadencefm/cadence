//! Top-level [`WorkspaceView`] projector: Chrome bar, Score Ribbon, and Compass Cluster.

use super::surfaces::{build_drawer, build_jam_hud, build_radial, build_sheet};
use super::*;
use crate::cluster::{ClusterSolver, FocusPane, SolvedCard};
use crate::radial::{PetalRole, PetalTag, RadialEffect, RadialKind};
use crate::score_walk::{
    collect_section_bound_nodes, resolve_live_param_norm, walk_score_with_live,
};
use crate::App;
use cadence_core::config::TopBarMeterMode;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{ClusterEndpoint, GroupScope, ParamTarget, Project, ResolvedSection};
use std::collections::BTreeMap;

pub fn project_workspace(app: &App, telemetry: &AudioTelemetry) -> WorkspaceView {
    let project = app.doc.project();
    let timeline = walk_score_with_live(project, Some(&app.live_values));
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
    let bound_nodes = collect_section_bound_nodes(&project.graph);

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
        .with_activation(active_nodes, Some(&bound_nodes));

    let solved = ClusterSolver::solve(project, app.nav.center_id, app.nav.active_section);
    let flash_tags = extract_flash_tags(app);

    let chrome = build_chrome(
        app,
        project,
        &timeline,
        resolved_sec.as_ref(),
        playing,
        cur_step,
        telemetry,
    );
    let ribbon = build_ribbon(app, &timeline, cur_step, step_frac);
    let cluster = build_cluster(app, project, &solved, &flash_tags, &eval_ctx, telemetry);
    let drawer = build_drawer(app, project, &eval_ctx, cur_step, step_frac, telemetry);
    let jam_hud = build_jam_hud(app, project, resolved_sec.as_ref());
    let radial = build_radial(app, project, &eval_ctx);
    let sheet = app.modals.sheet().map(|s| build_sheet(app, s, telemetry));
    let confirm = app.modals.confirm().map(|c| ConfirmView {
        title: c.title.clone(),
        message: c.message.clone(),
        confirm_label: c.confirm_label.clone(),
        cancel_label: c.cancel_label.clone(),
    });
    let footer_hints = crate::commands::footer_hints_for(crate::commands::active_surface(app));

    WorkspaceView {
        theme: app.config.theme,
        mode_badge: app.mode_name(),
        status_banner: app.status.clone(),
        show_key_hints: app.config.show_key_hints,
        footer_hints,
        chrome,
        ribbon,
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

    ChromeBarView {
        title: project.meta.title.clone(),
        revision: app.doc.revision(),
        dirty: app.doc.dirty(),
        playing,
        bpm: resolved.map_or(project.meta.bpm, |r| r.bpm),
        meter: resolved.map_or(project.meta.time_signature, |r| r.time_signature),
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
    cur_step: u64,
    step_fraction: f32,
) -> ScoreRibbonView {
    let total_bars = timeline.total_bars.max(1) as f32;
    let active_idx = timeline.span_at_step(cur_step).map(|s| s.index);
    let spans = timeline
        .spans
        .iter()
        .map(|sp| {
            let is_active = active_idx == Some(sp.index);
            let is_cued = app.transport.cued_section.is_some_and(|(sid, pass)| {
                sid == sp.section_id && pass.is_none_or(|p| p == sp.pass)
            });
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
                is_cued,
                is_vamped: is_active && app.transport.vamp,
            }
        })
        .collect();

    let playhead_fraction = if timeline.total_steps > 0 {
        let wrapped = (cur_step % timeline.total_steps) as f32 + step_fraction.clamp(0.0, 1.0);
        (wrapped / timeline.total_steps as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    ScoreRibbonView {
        spans,
        total_bars: timeline.total_bars,
        total_steps: timeline.total_steps,
        playhead_fraction,
        cued_section: app.transport.cued_section,
        vamp_enabled: app.transport.vamp,
    }
}

fn extract_flash_tags(app: &App) -> BTreeMap<ClusterEndpoint, SafeTag> {
    let mut map = BTreeMap::new();
    let Some(rad) = app.modals.radial() else {
        return map;
    };
    if !matches!(rad.kind, RadialKind::Flash { .. }) {
        return map;
    }
    for petal in &rad.petals {
        if let (PetalTag::Safe(tag), PetalRole::Action(RadialEffect::CommitEndpoint(ep))) =
            (petal.tag, &petal.role)
        {
            map.insert(*ep, tag);
        }
    }
    map
}

fn build_cluster(
    app: &App,
    project: &Project,
    solved: &crate::cluster::SolvedCluster,
    flash_tags: &BTreeMap<ClusterEndpoint, SafeTag>,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
) -> ClusterGraphView {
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
                    for spec in n.body.param_specs().iter().take(3) {
                        let base_norm =
                            n.body.read_param_norm(spec.id).unwrap_or(spec.default_norm);
                        let eff_norm = resolve_live_param_norm(
                            &project.graph,
                            ParamTarget::node(nid, spec.id),
                            eval_ctx,
                        )
                        .unwrap_or(base_norm);
                        params.push(ParamChipView {
                            param_id: spec.id,
                            label: spec.name.to_string(),
                            value_text: spec.format(eff_norm),
                            base_norm,
                            effective_norm: eff_norm,
                            modulated: (eff_norm - base_norm).abs() > 1e-4,
                        });
                    }
                }
                ClusterCardView {
                    endpoint: sc.endpoint,
                    sector: sc.sector,
                    rect: sc.rect,
                    title,
                    kind_label,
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
                let kind_label = match group.map(|g| &g.scope) {
                    Some(GroupScope::Poly { voices, .. }) => format!("Poly({voices}) Group"),
                    Some(GroupScope::Visual) | None => "Visual Group".into(),
                };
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
                                modulated: (eff - base).abs() > 1e-4,
                            });
                        }
                    }
                }
                ClusterCardView {
                    endpoint: sc.endpoint,
                    sector: sc.sector,
                    rect: sc.rect,
                    title,
                    kind_label,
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
            let pulse = sw
                .wire_ids
                .iter()
                .filter_map(|wid| telemetry.wire_activity.get(wid).copied())
                .fold(0.0_f32, f32::max);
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
                pulse,
            }
        })
        .collect();

    let ghosts = solved
        .ghosts
        .iter()
        .map(|g| GhostSlotView {
            dir: g.dir,
            rect: g.rect,
            label: g.label.to_string(),
            armed: app.nav.pending_attach,
        })
        .collect();

    ClusterGraphView {
        hub: mk_card(&solved.hub),
        north: solved.north.iter().map(mk_card).collect(),
        west: solved.west.iter().map(mk_card).collect(),
        east: solved.east.iter().map(mk_card).collect(),
        south: solved.south.iter().map(mk_card).collect(),
        wires,
        ghosts,
        drawer_has_focus: app.leaf.is_open() && app.nav.focus_pane == FocusPane::Drawer,
    }
}
