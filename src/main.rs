mod cli;

use anyhow::{bail, ensure, Context, Result};
use cadence::host;
use cadence_app::{Action, App, CoreHostIo};
use cadence_core::{
    config::{ThemeId, UserConfig},
    follow::FollowMode,
    graph::{save_project, NodeBody},
    take::Take,
};
use cadence_engine::audio;
use clap::Parser;
use cli::{has_top_level_session_flags, run_ctl_client, Args, Command};
use std::{
    fs::File,
    io::{self, BufReader},
    path::{Path, PathBuf},
    sync::Arc,
};

const MAX_RENDER_REPORT_BYTES: u64 = 16 * 1024 * 1024;

fn write_render_report(
    report_path: &Path,
    report: &cadence_engine::audio::RenderReport,
) -> Result<()> {
    cadence_core::store::write_atomic(report_path, MAX_RENDER_REPORT_BYTES, |buf| {
        serde_json::to_writer_pretty(&mut *buf, report)
            .context("Serializing render report JSON")?;
        buf.push(b'\n');
        Ok(())
    })
}

fn is_rbs_path(path: &Path) -> bool {
    cadence_formats::find_import_format_for_path(path).is_some()
        || cadence_formats::is_known_import_path(path)
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("rbs"))
}

fn import_rbs_file(
    rbs_path: &Path,
    extra_preset_dirs: &[PathBuf],
    user_config: &UserConfig,
) -> Result<(cadence_core::graph::Project, String)> {
    let catalog = cadence_formats::SubgraphPresetCatalog::discover(
        extra_preset_dirs,
        Some(rbs_path),
        user_config,
    );
    #[cfg(feature = "rbs")]
    {
        let imported = cadence_formats::import_file_with_presets(rbs_path, &catalog)?;
        Ok((imported.project, imported.status_line))
    }
    #[cfg(not(feature = "rbs"))]
    {
        let _ = catalog;
        bail!("ReBirth .rbs import requires building Cadence with the `rbs` feature")
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("cadence: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = Args::parse();
    if let Some(cmd) = args.command.take() {
        match cmd {
            Command::Ctl(ctl_args) => {
                ensure!(
                    !has_top_level_session_flags(&args),
                    "Top-level session flags cannot be combined with `cadence ctl`; pass --sock or --session-dir after `ctl`"
                );
                return run_ctl_client(ctl_args);
            }
            Command::Mcp(mcp_args) => {
                ensure!(
                    !has_top_level_session_flags(&args),
                    "Top-level session flags cannot be combined with `cadence mcp`; pass --sock or --session-dir after `mcp`"
                );
                return host::mcp::run_mcp_stdio(
                    mcp_args.sock.as_deref(),
                    mcp_args.session_dir.as_deref(),
                );
            }
        }
    }

    if args.bars.is_some() && args.render.is_none() && args.stems.is_none() {
        bail!("--bars requires --render or --stems");
    }
    if let Some(frames) = args.buffer_size {
        ensure!(
            (cadence_core::runtime::MIN_AUDIO_BUFFER_FRAMES
                ..=cadence_core::runtime::MAX_AUDIO_BUFFER_FRAMES)
                .contains(&frames),
            "--buffer-size must be between {} and {} frames",
            cadence_core::runtime::MIN_AUDIO_BUFFER_FRAMES,
            cadence_core::runtime::MAX_AUDIO_BUFFER_FRAMES
        );
    }

    let chosen_project_path = args.project.clone().or_else(|| args.path.clone());
    let project_is_import = chosen_project_path.as_deref().is_some_and(is_rbs_path);
    let has_output_producer = args.script.is_some()
        || args.key_script.is_some()
        || args.replay_take.is_some()
        || args.render.is_some()
        || args.stems.is_some()
        || args.check
        || args.import_rbs.is_some()
        || project_is_import;
    if args.output.is_some() && !has_output_producer {
        bail!(
            "--output requires a batch operation (--script, --key-script, --replay-take, --check, --render, --stems, --import-rbs, or <file.rbs>); use --write-demo to export the built-in demo"
        );
    }

    if args.list_midi {
        #[cfg(feature = "midi")]
        {
            let inputs = cadence_engine::midi::list_ports()?;
            let outputs = cadence_engine::midi::list_output_ports()?;
            println!("MIDI Input Ports ({}):", inputs.len());
            if inputs.is_empty() {
                println!("  (none)");
            }
            for port in inputs {
                println!("  {port}");
            }
            println!("MIDI Output Ports ({}):", outputs.len());
            if outputs.is_empty() {
                println!("  (none)");
            }
            for port in outputs {
                println!("  {port}");
            }
            return Ok(());
        }
        #[cfg(not(feature = "midi"))]
        bail!("This build has no MIDI support; build with the midi feature");
    }

    if let Some(path) = &args.write_demo {
        let demo = host::default_demo_project(&UserConfig::default());
        save_project(path, &demo)?;
        println!("Wrote demo project to {}", path.display());
        return Ok(());
    }

    if let Some(source_project) = &args.render_kit {
        let summary = host::render_kit(&host::KitRenderOptions {
            source_project,
            out_samples: args.out_samples.as_deref(),
            out_preset: args.out_preset.as_deref(),
            out_synth_preset: args.out_synth_preset.as_deref(),
            out_voices_dir: args.out_voices_dir.as_deref(),
            kit_name_override: args.kit_name.as_deref(),
            sample_rate: args.sample_rate,
            extra_sample_dirs: &args.sample_dir,
        })?;
        if let Some(preset_path) = &summary.preset_path {
            println!(
                "Rendered baked kit '{}' ({} voices, {:.1} KiB total @ {} Hz) -> {}",
                summary.kit_name,
                summary.voices.len(),
                summary.total_bytes as f64 / 1024.0,
                summary.sample_rate,
                preset_path.display()
            );
            for v in &summary.voices {
                println!(
                    "  {:02} {:<10} MIDI {:>3} {:>2}ch  {:>6.1} ms  peak {:>6.3}  dc {:>7.5}  {:>6.1} KiB  {}",
                    v.index,
                    v.name,
                    v.midi,
                    v.channels,
                    v.frames as f64 * 1000.0 / f64::from(summary.sample_rate),
                    v.peak,
                    v.dc_abs,
                    v.bytes as f64 / 1024.0,
                    v.locator
                );
            }
        }
        if let Some(synth_path) = &summary.synth_preset_path {
            println!(
                "Exported live synth kit '{}' ({} zones, {} pins) -> {}",
                summary.synth_kit_name,
                summary.synth_zone_count,
                summary.synth_pin_count,
                synth_path.display()
            );
        }
        if !summary.voice_presets.is_empty() {
            println!(
                "Exported {} modular voice preset(s) for '{}':",
                summary.voice_presets.len(),
                summary.kit_name
            );
            for vp in &summary.voice_presets {
                println!(
                    "  {:02} {:<14} MIDI {:>3}  {:>2} nodes  {:>2} wires  {:>2} pins  {}",
                    vp.index,
                    vp.name,
                    vp.midi,
                    vp.modules,
                    vp.cables,
                    vp.pins,
                    vp.path.display()
                );
            }
        }
        return Ok(());
    }

    let config_load = UserConfig::load_default_diagnostic();
    if let Some(warning) = &config_load.warning {
        eprintln!("cadence: warning: {warning}");
    }
    let mut user_config = config_load.config.clone();
    let config_corrupt_on_disk = config_load.corrupt_on_disk;
    let mut startup_warning = config_load.warning;

    if let Some(raw_theme) = &args.theme {
        let parsed = ThemeId::parse(raw_theme).with_context(|| {
            format!(
                "Unknown --theme '{raw_theme}' (expected cadence_dark/dark, midnight_neon/neon, or studio_light/light)"
            )
        })?;
        user_config.theme = parsed;
    }

    if args.sample_roots_only {
        user_config.sample_dirs.clear();
    }
    for dir in &args.sample_dir {
        let s = dir.to_string_lossy().into_owned();
        if !user_config.sample_dirs.contains(&s) {
            user_config.sample_dirs.insert(0, s);
        }
    }
    for dir in &args.preset_dir {
        let s = dir.to_string_lossy().into_owned();
        if !user_config.preset_dirs.contains(&s) {
            user_config.preset_dirs.insert(0, s);
        }
    }

    let (project, doc_path, session_anchor_path, import_status) =
        if let Some(path) = &args.import_rbs {
            let (proj, status) = import_rbs_file(path, &args.preset_dir, &user_config)?;
            let target = path.with_extension("cadence.json");
            (proj, None, target, Some(status))
        } else if let Some(path) = &chosen_project_path {
            if is_rbs_path(path) {
                let (proj, status) = import_rbs_file(path, &args.preset_dir, &user_config)?;
                let target = path.with_extension("cadence.json");
                (proj, None, target, Some(status))
            } else {
                let (proj, save_target) = host::load_graph_project_or_bundle(path)?;
                (proj, Some(save_target.clone()), save_target, None)
            }
        } else if args.empty {
            (
                user_config.new_graph_project("Untitled"),
                None,
                PathBuf::from("cadence-project.json"),
                None,
            )
        } else {
            (
                host::default_demo_project(&user_config),
                None,
                PathBuf::from("cadence-project.json"),
                None,
            )
        };

    let grooves = cadence_core::filter_patterns::FilterGrooveCatalog::discover(
        Some(&session_anchor_path),
        &user_config,
    );
    cadence_core::filter_patterns::set_filter_grooves(grooves);

    let mut app = App::from_project(project.clone(), Arc::new(CoreHostIo));
    app.config = user_config.clone();
    if let Some(saved_path) = doc_path {
        let _ = app.doc.replace_clean(project, Some(saved_path), true);
    }
    // Re-hydrate samples now that `app.config` and `project_path` are installed.
    for (&nid, node) in app.project().graph.nodes().clone().iter() {
        if let NodeBody::Sampler(sm) = &node.body {
            if let Some(p) = &sm.path {
                let _ = app.apply(Action::LoadSample {
                    node: nid,
                    path: p.clone(),
                });
            }
        }
    }
    app.doc
        .mark_saved(app.doc.project_path().map(Path::to_path_buf));
    app.transport.follow = if args.no_follow {
        false
    } else {
        user_config.default_follow != FollowMode::Off
    };

    if let Some(status) = import_status {
        app.status = Some(status);
    }

    let take_for_render = args.take.as_ref().or(args.replay_take.as_ref());
    if args.render.is_none() {
        if let Some(replay_path) = &args.replay_take {
            let take = Take::load(replay_path)?;
            app = host::replay_take_into_app(&take, app.config.clone(), Arc::new(CoreHostIo))?;
        }
    }

    let batch_mode = args.script.is_some()
        || args.key_script.is_some()
        || args.render.is_some()
        || args.stems.is_some()
        || args.check
        || args.output.is_some();

    let mut stream_request = app.config.audio_stream_request();
    if let Some(dev) = &args.audio_device {
        let trimmed = dev.trim();
        if !trimmed.is_empty() {
            stream_request.output_device = Some(trimmed.to_owned());
        }
    }
    if let Some(in_dev) = &args.input_device {
        let trimmed = in_dev.trim();
        if !trimmed.is_empty() {
            app.config.audio_input_device = Some(trimmed.to_owned());
        }
    }
    if let Some(frames) = args.buffer_size {
        stream_request.buffer_frames = Some(frames);
    }

    let interactive = !batch_mode && !args.stdio;
    if interactive {
        if let Some(opened) = chosen_project_path.as_ref().or(args.import_rbs.as_ref()) {
            let mut persisted = config_load.config;
            persisted.record_recent_project(opened);
            app.config.recent_projects = persisted.recent_projects.clone();
            if !config_corrupt_on_disk {
                if let Err(err) = persisted.save_default() {
                    let msg = format!("Could not save recent project to config: {err:#}");
                    eprintln!("cadence: warning: {msg}");
                    if startup_warning.is_none() {
                        startup_warning = Some(msg);
                    }
                }
            }
        }
    }

    let mut session_lock = None;
    let mut session_dir = None;
    if interactive || args.recover || args.session_dir.is_some() {
        let dir = match &args.session_dir {
            Some(path) => cadence_core::store::SessionDir::at(path.clone()),
            None => cadence_core::store::SessionDir::for_project(&session_anchor_path)?,
        };
        session_lock = Some(dir.acquire_lock()?);
        if args.recover {
            let rec_project = host::load_session_recovery_project(&dir)?
                .context("No crash-recovery snapshot found for this project")?;
            let start = rec_project.start_section;
            let cur_path = app.doc.project_path().map(Path::to_path_buf);
            app.doc.replace_clean(rec_project, cur_path, false)?;
            app.nav = cadence_app::NavState::new(start);
            app.status = Some("Restored unsaved changes from crash-recovery snapshot".into());
        } else if dir.has_recovery() {
            app.status =
                Some("Crash-recovery snapshot found · restart with --recover to restore".into());
        }
        session_dir = Some(dir);
    }

    if let Some(warning) = startup_warning.take() {
        app.status = Some(match app.status.take() {
            Some(existing) => format!("{warning} · {existing}"),
            None => warning,
        });
    }
    let _session_lock = session_lock;

    if let Some(path) = &args.script {
        let reader = BufReader::new(
            File::open(path).with_context(|| format!("opening script {}", path.display()))?,
        );
        host::process_requests(&mut app, reader, io::stdout().lock(), None)?;
    }
    if let Some(path) = &args.key_script {
        let summary = host::replay_key_script(&mut app, path)?;
        println!("{summary}");
    }
    if args.check {
        app.project().validate()?;
        let (plan, sample_report) = host::inspect_app_samples(&app)?;
        let sections = app
            .project()
            .graph
            .nodes()
            .values()
            .filter(|n| matches!(n.body, NodeBody::Section(_)))
            .count();
        println!(
            "{}",
            serde_json::json!({
                "valid": true,
                "ready": sample_report.issues.is_empty(),
                "sample_issues": sample_report.issues,
                "title": app.project().meta.title,
                "bpm": app.project().meta.bpm,
                "time_signature": app.project().meta.time_signature,
                "nodes": app.project().graph.nodes().len(),
                "wires": app.project().graph.wires().len(),
                "groups": app.project().graph.groups().len(),
                "sections": sections,
                "bars": plan.timeline.total_bars,
                "total_steps": plan.timeline.total_steps,
                "revision": app.revision(),
            })
        );
        if let Some(first) = sample_report.issues.first() {
            bail!(
                "Sample unavailable on '{}': {}",
                first.instrument_name,
                first.message
            );
        }
    }
    if let Some(path) = &args.output {
        save_project(path, app.project())?;
    }

    if let (Some(path), Some(take_path)) = (&args.render, take_for_render) {
        let take = Take::load(take_path)?;
        let report =
            host::render_take_wav(&take, args.take_tail_bars, &app, path, args.sample_rate)?;
        if let Some(report_path) = &args.render_report {
            write_render_report(report_path, &report)?;
        }
        eprintln!(
            "Rendered take ({} changes) at {} Hz to {}",
            take.events.len(),
            args.sample_rate,
            path.display()
        );
    } else if let Some(path) = &args.render {
        let (plan, sample_report) = host::inspect_app_samples(&app)?;
        if let Some(first) = sample_report.issues.first() {
            bail!(
                "Sample unavailable on '{}': {}",
                first.instrument_name,
                first.message
            );
        }
        let report = if let Some(bars) = args.bars {
            let render_plan = cadence_core::eval::compile_execution_plan_with_live(
                app.project(),
                Some(&app.live_values),
                args.sample_rate,
            )?;
            let bank = host::build_sample_bank_for_plan(&app, &render_plan).bank;
            let steps = render_plan.timeline.bar_map.bar_start(bars as usize).max(1);
            audio::render_schedule_report(
                &[(0, &render_plan.score)],
                0,
                steps,
                bank,
                path,
                args.sample_rate,
            )?
        } else {
            audio::render_graph_project(app.project(), sample_report.bank, path, args.sample_rate)?
        };
        if let Some(report_path) = &args.render_report {
            write_render_report(report_path, &report)?;
        }
        let rendered_bars = args.bars.unwrap_or(plan.timeline.total_bars as u32);
        eprintln!(
            "Rendered {} bars at {} Hz to {}",
            rendered_bars,
            args.sample_rate,
            path.display()
        );
    }

    if let Some(stems_dir) = &args.stems {
        let (plan, sample_report) = host::inspect_app_samples(&app)?;
        if let Some(first) = sample_report.issues.first() {
            bail!(
                "Sample unavailable on '{}': {}",
                first.instrument_name,
                first.message
            );
        }
        let bars = args.bars.unwrap_or(plan.timeline.total_bars as u32);
        let stem_steps = if args.bars.is_some() {
            plan.timeline.bar_map.bar_start(bars as usize).max(1)
        } else {
            plan.timeline.total_steps.max(1)
        };
        let summary = host::render_graph_stems(&app, stems_dir, 0, stem_steps, args.sample_rate)?;
        eprintln!(
            "Rendered Master + {} channel stems ({} bars @ {} Hz) to {}",
            summary.stem_paths.len(),
            bars,
            args.sample_rate,
            stems_dir.display()
        );
    }

    if batch_mode {
        return Ok(());
    }

    if let Ok((_, sample_report)) = host::inspect_app_samples(&app) {
        if !sample_report.issues.is_empty() {
            eprintln!(
                "{} sampler node(s) unavailable; affected samplers are silent until repaired.",
                sample_report.issues.len()
            );
        }
    }

    let (mut engine, warning) = host::start_audio_with_config(&app, args.silent, stream_request)?;
    if args.stdio {
        if let Some(warning) = warning {
            eprintln!("{warning}");
        }
        eprintln!("Cadence JSONL engine: {}", engine.description());
        let result = host::process_requests_with_take(
            &mut app,
            io::BufReader::new(io::stdin()),
            io::stdout().lock(),
            Some(&mut engine),
            args.record_take.as_deref(),
        );
        engine.shutdown();
        return result;
    }

    if let Some(warning) = warning {
        app.status = Some(match app.status.take() {
            Some(existing) => format!("{warning} · {existing}"),
            None => warning,
        });
    }

    #[cfg(feature = "gui")]
    {
        let ctl_server = if let Some(ctl_arg) = &args.ctl {
            let trimmed = ctl_arg.trim();
            let (sock_path, ear_path, eye_path) = if trimmed.is_empty() {
                let dir = session_dir
                    .as_ref()
                    .context("Session directory unavailable for default --ctl socket")?;
                (
                    dir.ctl_socket_path(),
                    dir.ear_wav_path(),
                    dir.eye_png_path(),
                )
            } else {
                let explicit = PathBuf::from(trimmed);
                let parent = explicit
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                let ear = session_dir
                    .as_ref()
                    .map(|d| d.ear_wav_path())
                    .unwrap_or_else(|| parent.join("ear.wav"));
                let eye = session_dir
                    .as_ref()
                    .map(|d| d.eye_png_path())
                    .unwrap_or_else(|| parent.join("eye.png"));
                (explicit, ear, eye)
            };
            let server = host::ctl::CtlServer::bind(sock_path, ear_path, eye_path)?;
            eprintln!("Cadence control socket: {}", server.path().display());
            Some(server)
        } else {
            None
        };
        let result = host::run_gui(
            &mut app,
            &mut engine,
            args.midi_in.as_deref(),
            args.midi_out.as_deref(),
            session_dir,
            args.record_take.as_deref(),
            ctl_server,
        );
        engine.shutdown();
        result
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = (
            session_dir,
            args.ctl,
            args.record_take,
            args.midi_in,
            args.midi_out,
        );
        engine.shutdown();
        bail!("This build has no GUI support; build with the gui feature or use --render / --stdio")
    }
}
