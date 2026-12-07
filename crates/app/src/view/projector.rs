//! Top-level [`WorkspaceView`] projector: Chrome bar, Arrangement Ribbon, Starfield,
//! Corner Moons, Full-Stage Lenses, Jam HUD, Radials, and Dual-Pane Sheets.

use super::surfaces::{build_jam_hud, build_radial, build_sheet};
use super::*;
use crate::jam::JamController;
use crate::radial::{PetalRole, RadialEffect, RadialKind};
use crate::starfield::solve_starfield_with_timeline;
use crate::App;
use cadence_core::config::TopBarMeterMode;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{ClusterEndpoint, Project, ResolvedSection};
use std::collections::BTreeMap;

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

    let starfield_layout = solve_starfield_with_timeline(
        project,
        app.nav.active_section,
        &app.starfield,
        timeline.as_ref(),
    );
    let (starfield_flash_tags, flash_active, flash_prefix) = extract_flash_tags(app);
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
        timeline.as_ref(),
        &illuminated_nodes,
        &starfield_flash_tags,
        flash_active,
        flash_prefix,
        transport_active,
        cur_step,
        step_frac,
        beat_phase,
        &eval_ctx,
        telemetry,
    );
    let moons = super::starfield::build_corner_moons_view(
        app,
        project,
        &starfield_layout,
        resolved_sec.as_ref(),
        beat_phase,
        &eval_ctx,
    );
    let provenance =
        super::starfield::build_inline_provenance_view(app, project, timeline.as_ref(), &eval_ctx);
    let lens = super::lens::build_lens_view(
        app,
        project,
        timeline.as_ref(),
        &eval_ctx,
        transport_active,
        cur_step,
        step_frac,
        telemetry,
    );
    let mut jam_hud = build_jam_hud(app, project, resolved_sec.as_ref());
    if let Some(jh) = &mut jam_hud {
        let scale = resolved_sec
            .as_ref()
            .map_or(&project.meta.scale, |r| &r.scale);
        jh.scale_label = JamController::inline_scale_chord_hint(scale, app.jam.chord_latch);
    }
    // Inline `f`/`ff` Flash stamps tag pills directly onto Starfield cards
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
        arrangement_ribbon,
        starfield,
        moons,
        lens,
        provenance,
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
        mix_focus: app.starfield.mix_focus,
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

fn extract_flash_tags(app: &App) -> (BTreeMap<ClusterEndpoint, String>, bool, Option<char>) {
    let mut label_map = BTreeMap::new();
    let Some(rad) = app.modals.radial() else {
        return (label_map, false, None);
    };
    if !matches!(rad.kind, RadialKind::Flash { .. }) {
        return (label_map, false, None);
    }
    for (idx, petal) in rad.petals.iter().enumerate() {
        if let PetalRole::Action(RadialEffect::CommitEndpoint(ep)) = &petal.role {
            if let Some(badge) = rad.petal_badge(idx) {
                label_map.insert(*ep, badge);
            }
        }
    }
    (label_map, true, rad.flash_prefix)
}
