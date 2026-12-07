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
use cadence_app::{Action, App, CoreHostIo, KeySequence, KeyStep};
use cadence_core::config::{ThemeId, UserConfig, DEFAULT_WINDOW_WIDTH};
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::eval::compile_execution_plan;
use cadence_core::graph::{NodeBody, NodeId, OutPort, ParamId, ParamTarget, Project, WirePayload};
use cadence_core::midi_map::{MidiPadMode, MidiSource, MidiTarget, MidiValueMode};
use cadence_core::mixer::ChannelRef;
use cadence_core::rack::SamplerModule;
use cadence_core::runtime::{
    AudioHealth, AudioInputMode, AudioInputStatus, AudioInputTelemetry, AudioSnapshot,
    AudioStreamStatus, CapturePhase, ChannelMeter, InputMonitorMode, MidiMessage,
    DEFAULT_SAMPLE_RATE_HZ,
};
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use cadence_engine::audio::render_graph_project_f32;
use cadence_engine::SCOPE_SAMPLES;
use cadence_gui::display::DisplayList;
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::populate_display_list;
use cadence_gui::theme::Theme;
use std::path::PathBuf;
use std::sync::Arc;

const SHOT_W: u32 = DEFAULT_WINDOW_WIDTH;
const SHOT_H: u32 = 860;
const TELEMETRY_SR: u32 = DEFAULT_SAMPLE_RATE_HZ;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn synthetic_pad_sample() -> Arc<SampleData> {
    let frames = TELEMETRY_SR as usize;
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
    let peaks = compute_waveform_peaks_window(&left, Some(&right), 0, frames, PEAK_BINS);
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
    let synth_bus = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Synth Bus")
        .map(|n| n.id)
        .unwrap_or_else(|| project.graph.master_bus_id().expect("Master bus"));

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
            (synth_bus, cadence_core::graph::InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("wire Sampler -> Synth Bus");

    (project, sampler_id)
}

fn extract_scope_wave(frames: &[[f32; 2]]) -> Vec<f32> {
    if frames.len() < SCOPE_SAMPLES {
        return vec![0.0; SCOPE_SAMPLES];
    }
    let mut best_off = 0usize;
    let mut best_peak = 0.0_f32;
    for off in (0..frames.len().saturating_sub(SCOPE_SAMPLES)).step_by(SCOPE_SAMPLES) {
        let pk = frames[off..off + SCOPE_SAMPLES]
            .iter()
            .fold(0.0_f32, |acc, lr| {
                acc.max(0.5 * (lr[0].abs() + lr[1].abs()))
            });
        if pk > best_peak {
            best_peak = pk;
            best_off = off;
        }
    }
    frames[best_off..best_off + SCOPE_SAMPLES]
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
            output_rms: ch.output_rms,
            stereo_correlation: ch.stereo_correlation,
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
            buffer_frames: SCOPE_SAMPLES as u32,
            channels: 2,
            bit_depth: 32,
            sample_format_is_float: true,
            ..AudioHealth::default()
        },
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            sample_rate: TELEMETRY_SR,
            channels: 2,
            buffer_frames: SCOPE_SAMPLES as u32,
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
    app.install_sample_buffer(sampler_id, Arc::clone(pad_sample));
    app.set_playing_from_host(true);
    app.sync_transport_clock(22, 0.35);
    app.set_follow_from_host(true);
    let verse_id = find_node_by_name(&app, "Verse");
    app.set_active_section(verse_id);
    app.commit_center(verse_id);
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
        !dl.base.quads.is_empty() && !dl.base.glyphs.is_empty(),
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
    let base_snap = build_live_snapshot(&ref_project, 22);

    let dark = Theme::cadence_dark();
    let light = Theme::studio_light();
    let neon = Theme::from_id(ThemeId::MidnightNeon);

    // 1. Causal Starfield Map, Arrangement Ribbon & 3 Corner Moons (`Poly Filter` Hero at 1.00× and Fit).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let flt = find_node_by_name(&app, "Poly Filter");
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
        send_strokes(&mut app, &["0"]);
        let fit_view = app.workspace_view(&tel);
        render_and_verify(
            &mut gpu,
            &mut dl,
            "01b-starfield-fit.png",
            &fit_view,
            &dark,
            write_pngs,
        );
    }

    // 2. Radial Parameter Sculpt Halo (`e` on `Poly Filter`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let flt = find_node_by_name(&app, "Poly Filter");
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

    // 3. Flash Navigation Tags (`f` across Starfield cards).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let comp = find_node_by_name(&app, "Synth Duck");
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

    // 4. Full-Stage `PhraseBloom` Lens — `Notes` Piano Roll (`Seed Motif`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let notes = find_node_by_name(&app, "Seed Motif");
        app.commit_center(notes);
        assert!(app.dive_active_lens());
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.lens.is_some(), "PhraseBloom Lens must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "04-lens-phrase-bloom.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 5. Full-Stage `ConductorOrbit` Lens — `Section` Orchestration (`Verse`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let verse_id = find_node_by_name(&app, "Verse");
        app.commit_center(verse_id);
        assert!(app.dive_active_lens());
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.lens.is_some(), "ConductorOrbit Lens must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "05-lens-conductor-orbit.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 6. Full-Stage `AdsrCurve` Lens — `Curve` Breakpoint Editor (`Rise Curve`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let curve = find_node_by_name(&app, "Rise Curve");
        app.commit_center(curve);
        assert!(app.dive_active_lens());
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.lens.is_some(), "AdsrCurve Lens must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "06-lens-adsr-curve.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 7. Full-Stage `WaveformSlice` Lens — `Sampler` Waveform, Loop & Slices (`Brass Pad`).
    {
        let (mut app, sampler_id) = new_showcase_app(&pad_sample);
        app.commit_center(sampler_id);
        assert!(app.dive_active_lens());
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let mut tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        tel.sampler_playheads.insert(sampler_id, vec![18_400]);
        let view = app.workspace_view(&tel);
        assert!(view.lens.is_some(), "WaveformSlice Lens must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "07-lens-waveform-slice.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 8. Full-Stage `SoundstageMacro` Lens — Master Soundstage & Confluence (`Master`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let master = app.project().graph.master_bus_id().unwrap();
        app.commit_center(master);
        assert!(app.dive_active_lens());
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.lens.is_some(), "Master Soundstage Lens must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "08-lens-soundstage.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 9. Chromatic Jam HUD (`;`) with held chord triad.
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let vco = find_node_by_name(&app, "Poly VCO");
        app.commit_center(vco);
        send_strokes(&mut app, &[";"]);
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
        send_strokes(&mut app, &["g", "s", "Tab", "j"]);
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
        let flt = find_node_by_name(&app, "Poly Filter");
        app.config_mut().midi_in_port = Some("Arturia MiniLab 3 MIDI".into());
        app.config_mut().midi_out_port = Some("Arturia MiniLab 3 DAW".into());
        app.config_mut().midi_pad_mode = MidiPadMode::Sections;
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

    // 13. Studio Light Theme (`StudioLight` Starfield + Master Soundstage Lens).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        app.config_mut().theme = ThemeId::StudioLight;
        let master = app.project().graph.master_bus_id().unwrap();
        app.commit_center(master);
        assert!(app.dive_active_lens());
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
        app.config_mut().theme = ThemeId::MidnightNeon;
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

    // 15. In-Graph Mix Focus (`X` framing Voice Groups -> Mix & Returns -> Master).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        send_strokes(&mut app, &["X"]);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.starfield.mix_focus, "Mix Focus must be active");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "15-mix-focus.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    // 16. Anchored Inline Event Provenance (`Catch [C]` on `Motif Xform`).
    {
        let (mut app, _) = new_showcase_app(&pad_sample);
        let xform = find_node_by_name(&app, "Motif Xform");
        app.commit_center(xform);
        send_strokes(&mut app, &["C"]);
        let plan = compile_execution_plan(app.project(), TELEMETRY_SR).unwrap();
        let tel = project_snapshot_telemetry(&app, &base_snap, Some(&plan), None);
        let view = app.workspace_view(&tel);
        assert!(view.provenance.is_some(), "Catch provenance must be open");
        render_and_verify(
            &mut gpu,
            &mut dl,
            "16-catch-provenance.png",
            &view,
            &dark,
            write_pngs,
        );
    }

    println!(
        "{} 17 Unified Musical Graph screenshots ({}x{}).",
        if write_pngs { "Wrote" } else { "Verified" },
        SHOT_W,
        SHOT_H
    );
}
