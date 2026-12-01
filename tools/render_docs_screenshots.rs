//! Headless Metal/wgpu GPU documentation screenshot generator (`1440x860`).
//!
//! Constructs Unified Musical Graph `cadence_app::App` scenes, captures real 48 kHz
//! engine telemetry via `cadence_engine::audio::render_graph_project_f32` and
//! `cadence::host::project_snapshot_telemetry`, projects `WorkspaceView` snapshots,
//! builds validated painter-ordered `DisplayList`s via `cadence_gui::populate_display_list`,
//! and rasterizes PNGs on `cadence_gui::headless::HeadlessGpu`.
//!
//! Usage:
//! - Write all PNGs to `docs/screenshots/`:
//!   `cargo run --example render-docs-screenshots`
//! - Verify all scenes render cleanly without modifying `docs/screenshots/`:
//!   `cargo run --example render-docs-screenshots -- --check`

use cadence::host::{default_demo_project, project_snapshot_telemetry};
use cadence_app::view::WorkspaceView;
use cadence_app::{Action, App, CoreHostIo, FocusPane, KeySequence, KeyStep};
use cadence_core::config::{ThemeId, UserConfig};
use cadence_core::eval::compile_execution_plan;
use cadence_core::graph::{
    BusRole, BusSpec, NodeBody, NodeId, OutPort, ParamId, ParamTarget, Project, WirePayload,
};
use cadence_core::midi_map::{MidiMapping, MidiPadMode, MidiSource, MidiTarget, MidiValueMode};
use cadence_core::mixer::ChannelRef;
use cadence_core::rack::SamplerModule;
use cadence_core::runtime::{
    AudioHealth, AudioInputMode, AudioInputStatus, AudioInputTelemetry, AudioSnapshot,
    AudioStreamStatus, CapturePhase, ChannelMeter, InputMonitorMode, MidiMessage,
};
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use cadence_engine::audio::render_graph_project_f32;
use cadence_gui::display::DisplayList;
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::populate_display_list;
use cadence_gui::theme::Theme;
use std::path::PathBuf;
use std::sync::Arc;

const SHOT_W: u32 = 1440;
const SHOT_H: u32 = 860;
const TELEMETRY_SR: u32 = 48_000;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn synthetic_pad_sample() -> Arc<SampleData> {
    let frames = 48_000usize;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / TELEMETRY_SR as f32;
        let env = (1.0 - t * 0.65).clamp(0.15, 1.0) * (t * 32.0).min(1.0);
        let a = (t * 220.0 * std::f32::consts::TAU).sin() * 0.45;
        let b = (t * 330.3 * std::f32::consts::TAU).sin() * 0.30;
        let c = (t * 440.8 * std::f32::consts::TAU).sin() * 0.20;
        left.push(((a + b + c) * env).clamp(-0.92, 0.92));
        right.push(((a - b * 0.6 + c) * env).clamp(-0.92, 0.92));
    }
    let mut peaks = Vec::with_capacity(PEAK_BINS);
    for bin in 0..PEAK_BINS {
        let s = (bin * frames) / PEAK_BINS;
        let e = (((bin + 1) * frames) / PEAK_BINS).max(s + 1);
        let mut mn = 0.0_f32;
        let mut mx = 0.0_f32;
        for idx in s..e.min(frames) {
            let v = 0.5 * (left[idx] + right[idx]);
            mn = mn.min(v);
            mx = mx.max(v);
        }
        peaks.push((mn, mx));
    }
    Arc::new(SampleData {
        path_label: "samples/brass-swell.wav".into(),
        resolved_path: PathBuf::from("samples/brass-swell.wav"),
        name: "Brass Swell".into(),
        sample_rate: TELEMETRY_SR,
        channels: 2,
        frames,
        left: left.into_boxed_slice(),
        right: Some(right.into_boxed_slice()),
        peaks: peaks.into_boxed_slice(),
        meta: SampleMetadata::default(),
    })
}

fn build_showcase_project() -> (Project, NodeId) {
    let mut project = default_demo_project(&UserConfig::default());
    let master_id = project.graph.master_bus_id().expect("Master bus");

    let lead_bus = project
        .graph
        .insert_node(
            "Synths Bus",
            NodeBody::Bus(BusSpec {
                role: BusRole::Group,
                gain: 0.85,
                pan: -0.08,
                width: 1.0,
                duck_release_ms: 180.0,
            }),
        )
        .expect("insert Synths Bus");
    project
        .graph
        .connect_wire(
            (lead_bus, OutPort::Out),
            (master_id, cadence_core::graph::InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("wire Synths Bus -> Master");

    let sampler_id = project
        .graph
        .insert_node(
            "Brass Pad",
            NodeBody::Sampler(SamplerModule {
                path: Some("samples/brass-swell.wav".into()),
                root_midi: 60,
                sample_start: 1_200,
                sample_end: 44_000,
                loop_mode: SampleLoopMode::Forward,
                loop_start: 8_000,
                loop_end: 36_000,
                loop_xfade_ms: 16.0,
                one_shot: false,
                slices: vec![
                    SampleSlice::new(1_200, Some("Attack".into())),
                    SampleSlice::new(12_000, Some("Swell".into())),
                    SampleSlice::new(24_000, Some("Body".into())),
                    SampleSlice::new(36_000, Some("Tail".into())),
                ],
                ..SamplerModule::default()
            }),
        )
        .expect("insert Brass Pad Sampler");
    project
        .graph
        .connect_wire(
            (sampler_id, OutPort::Out),
            (lead_bus, cadence_core::graph::InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("wire Sampler -> Synths Bus");

    (project, sampler_id)
}

fn extract_scope_wave(frames: &[[f32; 2]]) -> Vec<f32> {
    if frames.len() < 256 {
        return vec![0.0; 256];
    }
    let mut best_off = 0usize;
    let mut best_peak = 0.0_f32;
    for off in (0..frames.len().saturating_sub(256)).step_by(256) {
        let pk = frames[off..off + 256].iter().fold(0.0_f32, |acc, lr| {
            acc.max(0.5 * (lr[0].abs() + lr[1].abs()))
        });
        if pk > best_peak {
            best_peak = pk;
            best_off = off;
        }
    }
    frames[best_off..best_off + 256]
        .iter()
        .map(|lr| (0.5 * (lr[0] + lr[1])).clamp(-0.98, 0.98))
        .collect()
}

fn build_live_snapshot(project: &Project, step: u64) -> AudioSnapshot {
    let sample_bank = Vec::new();
    let (report, frames) =
        render_graph_project_f32(project, sample_bank, TELEMETRY_SR).expect("render showcase");
    let wave = extract_scope_wave(&frames);

    let mut meters = Vec::with_capacity(report.channels.len());
    let mut master_live = [0.68_f32, 0.65_f32];
    for ch in &report.channels {
        let in_h = ch.input_peak_hold;
        let out_h = ch.output_peak_hold;
        let cm = ChannelMeter {
            channel: ch.channel,
            input_peak: [in_h[0] * 0.88, in_h[1] * 0.88],
            input_peak_hold: in_h,
            output_peak: [out_h[0] * 0.90, out_h[1] * 0.90],
            output_peak_hold: out_h,
            hot: ch.hot,
            clipped: ch.clipped,
        };
        if ch.channel == ChannelRef::Master {
            master_live = cm.output_peak;
        }
        meters.push(cm);
    }

    let mut snap = AudioSnapshot {
        playing: true,
        absolute_step: step,
        step_fraction: 0.35,
        sample_rate: TELEMETRY_SR,
        peak: master_live[0].max(master_live[1]),
        peak_left: master_live[0],
        peak_right: master_live[1],
        waveform: wave,
        channel_meters: meters,
        next_step: step + 1,
        health: AudioHealth {
            status: AudioStreamStatus::Running,
            cpu_load: 0.09,
            peak_cpu_load: 0.15,
            buffer_frames: 256,
            channels: 2,
            bit_depth: 32,
            sample_format_is_float: true,
            ..AudioHealth::default()
        },
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            sample_rate: TELEMETRY_SR,
            channels: 2,
            buffer_frames: 256,
            peak: [0.42, 0.39],
            peak_hold: [0.61, 0.58],
            monitoring: true,
            mode: AudioInputMode::Stereo,
            monitor_mode: InputMonitorMode::Auto,
            capture_phase: CapturePhase::Idle,
            ..AudioInputTelemetry::default()
        },
        ..AudioSnapshot::default()
    };

    for fx in &report.effects {
        let live_gr = (fx.max_gr_db * 0.65).max(fx.avg_gr_db).max(1.8);
        snap.set_effect_meter(fx.device_id, live_gr, fx.max_gr_db.max(2.6));
    }
    snap
}

fn find_node_by_name(app: &App, name: &str) -> NodeId {
    app.project()
        .graph
        .nodes()
        .values()
        .find(|n| n.name == name)
        .unwrap_or_else(|| panic!("missing node '{name}'"))
        .id
}

fn new_showcase_app(pad_sample: &Arc<SampleData>) -> (App, NodeId) {
    let (project, sampler_id) = build_showcase_project();
    let mut app = App::from_project(project, Arc::new(CoreHostIo));
    app.doc
        .install_sample_non_undoable(sampler_id, Arc::clone(pad_sample));
    app.transport.playing = true;
    app.transport.step = 36;
    app.transport.follow = true;
    let drop_id = find_node_by_name(&app, "Drop");
    app.nav.active_section = drop_id;
    app.commit_center(drop_id);
    (app, sampler_id)
}

fn send_strokes(app: &mut App, strokes: &[&str]) {
    let steps: Vec<_> = strokes.iter().copied().map(KeyStep::stroke).collect();
    let seq = KeySequence::from_steps(steps).expect("valid key sequence");
    let _ = app.handle_key_sequence(&seq);
}

fn render_and_verify(
    gpu: &mut HeadlessGpu,
    dl: &mut DisplayList,
    filename: &str,
    view: &WorkspaceView,
    theme: &Theme,
    write_pngs: bool,
) {
    populate_display_list(dl, view, SHOT_W as f32, SHOT_H as f32, 1.0, theme);
    assert_eq!(
        dl.current_clip(),
        dl.viewport,
        "{filename}: unbalanced DisplayList clip stack"
    );
    assert!(
        !dl.base.quads.is_empty() && !dl.base.texts.is_empty(),
        "{filename}: empty base DisplayList"
    );
    if let Some((ch, run)) = gpu.first_missing_glyph(dl, theme) {
        panic!(
            "{filename}: missing glyph '{ch}' (U+{:04X}) in {run:?}",
            ch as u32
        );
    }
    let rgba = gpu
        .render_display_list_rgba8(dl, theme)
        .unwrap_or_else(|e| panic!("GPU render failed for {filename}: {e:#}"));
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > 0.04,
        "{filename}: rendered too few non-canvas pixels ({ratio:.3})"
    );

    if write_pngs {
        let out_path = repo_root().join("docs/screenshots").join(filename);
        save_rgba8_png(&out_path, SHOT_W, SHOT_H, &rgba)
            .unwrap_or_else(|e| panic!("failed to write {}: {e:#}", out_path.display()));
    }
}

fn main() {
    let check_only = std::env::args().any(|arg| arg == "--check")
        || std::env::var("CADENCE_WRITE_DOCS_SCREENSHOTS")
            .ok()
            .as_deref()
            == Some("0");
    let write_pngs = !check_only;
    let Ok(mut gpu) = HeadlessGpu::new(SHOT_W, SHOT_H) else {
        eprintln!("No headless GPU adapter available; skipping screenshot render.");
        return;
    };
    let mut dl = DisplayList::new(SHOT_W as f32, SHOT_H as f32, 1.0);

    let pad_sample = synthetic_pad_sample();
    let (ref_project, _) = build_showcase_project();
    let base_snap = build_live_snapshot(&ref_project, 36);

    let dark = Theme::cadence_dark();
    let light = Theme::studio_light();
    let neon = Theme::from_id(ThemeId::MidnightNeon);

    // 1. Cluster Hub & Score Ribbon (`Acid Filter` centered with upstream/downstream ring).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let flt = find_node_by_name(&app, "Acid Filter");
        app.commit_center(flt);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        render_and_verify(
            &mut gpu,
            &mut dl,
            "01-cluster-hub.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 2. Radial Parameter Sculpt Halo (`e` on `Acid Filter`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let flt = find_node_by_name(&app, "Acid Filter");
        app.commit_center(flt);
        send_strokes(&mut app, &["e"]);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.radial.is_some(), "Radial sculpt halo must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "02-radial-sculpt.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 3. Flash Navigation Tags (`f` across Cluster cards & folded `Analog Kit`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let comp = find_node_by_name(&app, "Glue Comp");
        app.commit_center(comp);
        send_strokes(&mut app, &["f"]);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        render_and_verify(
            &mut gpu,
            &mut dl,
            "03-radial-flash.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 4. Contextual Leaf Drawer — `Notes` Piano Roll (`Lead Motif`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let notes = find_node_by_name(&app, "Lead Motif");
        app.commit_center(notes);
        app.leaf.open_for_hub();
        app.nav.focus_pane = FocusPane::Drawer;
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.drawer.is_some(), "Piano Roll drawer must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "04-drawer-piano-roll.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 5. Contextual Leaf Drawer — `Section` Ensemble Stave (`Drop`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let drop_id = find_node_by_name(&app, "Drop");
        app.commit_center(drop_id);
        app.leaf.open_for_hub();
        app.nav.focus_pane = FocusPane::Drawer;
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.drawer.is_some(), "Ensemble Stave drawer must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "05-drawer-ensemble-stave.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 6. Contextual Leaf Drawer — `Curve` Breakpoint Editor (`Rise Curve`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let curve = find_node_by_name(&app, "Rise Curve");
        app.commit_center(curve);
        app.leaf.open_for_hub();
        app.nav.focus_pane = FocusPane::Drawer;
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.drawer.is_some(), "Curve drawer must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "06-drawer-curve.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 7. Contextual Leaf Drawer — `Sampler` Waveform, Loop Crossfade & Slices (`Brass Pad`).
    {
        let (mut app, sampler_id) = new_showcase_app(&pad_sample);
        app.commit_center(sampler_id);
        app.leaf.open_for_hub();
        app.nav.focus_pane = FocusPane::Drawer;
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let mut tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        tel.sampler_playheads.insert(sampler_id, vec![18_400]);
        let view = app.workspace_view(&tel);
        assert!(
            view.drawer.is_some(),
            "Sampler waveform drawer must be open"
        );
        render_and_verify(
            &mut gpu,
            &mut dl,
            "07-drawer-sampler.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 8. Contextual Leaf Drawer — Console Strip & Dynamics GR (`Glue Comp` / `Master`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let comp = find_node_by_name(&app, "Glue Comp");
        app.commit_center(comp);
        app.leaf.open_for_hub();
        app.nav.focus_pane = FocusPane::Drawer;
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.drawer.is_some(), "Console strip drawer must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "08-drawer-console.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 9. Chromatic Jam HUD (`Ctrl+Shift+j`) with held chord triad.
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let vco = find_node_by_name(&app, "Lead Osc");
        app.commit_center(vco);
        send_strokes(&mut app, &["Ctrl+Shift+j"]);
        for note in [62_u8, 65, 69] {
            let _ = app.handle_midi(MidiMessage::NoteOn {
                channel: 0,
                note,
                velocity: 104,
            });
        }
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.jam_hud.is_some(), "Jam HUD must be visible");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "09-jam-hud.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 10. Dual-Pane Sample & SubgraphPreset Browser Sheet (`g` -> `s`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        send_strokes(&mut app, &["g", "s"]);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.sheet.is_some(), "Browser Sheet must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "10-sheet-browser.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 11. Audio & MIDI Devices Sheet (`:devices`) with MIDI CC mapping & live input telemetry.
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let flt = find_node_by_name(&app, "Acid Filter");
        app.config.midi_in_port = Some("Arturia MiniLab 3 MIDI".into());
        app.config.midi_out_port = Some("Arturia MiniLab 3 DAW".into());
        app.config.midi_pad_mode = MidiPadMode::Sections;
        app.config.midi_mappings.push(MidiMapping::new(
            1,
            MidiSource::Cc {
                channel: Some(0),
                cc: 74,
            },
            MidiValueMode::Absolute,
            MidiTarget::Param {
                target: ParamTarget::node(flt, ParamId(1)),
            },
        ));
        let _ = app.apply(Action::BindMidi {
            source: MidiSource::Cc {
                channel: Some(0),
                cc: 74,
            },
            mode: MidiValueMode::Absolute,
            target: MidiTarget::Param {
                target: ParamTarget::node(flt, ParamId(1)),
            },
        });
        let seq = KeySequence::from_steps(vec![
            KeyStep::stroke(":"),
            KeyStep::text("devices"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap();
        let _ = app.handle_key_sequence(&seq);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.sheet.is_some(), "Devices Sheet must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "11-sheet-devices.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 12. Command & Exact-Action Palette Sheet (`:`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let seq =
            KeySequence::from_steps(vec![KeyStep::stroke(":"), KeyStep::text("set")]).unwrap();
        let _ = app.handle_key_sequence(&seq);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.sheet.is_some(), "Command Palette Sheet must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "12-sheet-palette.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 13. Studio Light Theme (`StudioLight` Cluster + Console Drawer).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        app.config.theme = ThemeId::StudioLight;
        let master = app.project().graph.master_bus_id().unwrap();
        app.commit_center(master);
        app.leaf.open_for_hub();
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        render_and_verify(
            &mut gpu,
            &mut dl,
            "13-studio-light.png",
            &view,
            &light,
            write_pngs,
        );
    }

    // 14. Midnight Neon Theme (`MidnightNeon` Cluster + Settings Sheet).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        app.config.theme = ThemeId::MidnightNeon;
        let seq = KeySequence::from_steps(vec![
            KeyStep::stroke(":"),
            KeyStep::text("settings"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap();
        let _ = app.handle_key_sequence(&seq);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.sheet.is_some(), "Settings Sheet must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "14-settings-neon.png",
            &view,
            &neon,
            write_pngs,
        );
    }

    println!(
        "{} 14 Unified Musical Graph screenshots ({}x{}).",
        if write_pngs { "Wrote" } else { "Verified" },
        SHOT_W,
        SHOT_H
    );
}
