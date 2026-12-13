//! Headless Metal/wgpu GPU documentation screenshot generator (1440×860).
//!
//! Renders all 20 flagship documentation screenshots from the real MIT showcase
//! projects (`examples/demo/project.json` — Afterglow,
//! `examples/iron-circuit/project.json` — Iron Circuit, and
//! `examples/fivefold-live/project.json` + `takes/set.take.jsonl` — Fivefold Live),
//! backed by real repo-relative MIT factory samples, external `presets/` catalog,
//! and live 48 kHz engine telemetry computed directly via
//! `cadence_engine::audio::render_schedule_f32` and
//! `cadence_engine::audio::render_rack_activity_snapshot` (channel peaks, headroom
//! flags, Compressor/Limiter gain reduction, Patchbay module/cable activity, and
//! oscilloscope traces).
//!
//! Usage:
//! - Write all 20 PNGs to `docs/screenshots/`:
//!   `cargo run --no-default-features --features gui --example render-docs-screenshots`
//! - Verify all 20 scenes render cleanly without modifying `docs/screenshots/`:
//!   `cargo run --no-default-features --features gui --example render-docs-screenshots -- --check`
use cadence::host::FormatsHostIo;
use cadence_app::layout::{DeckKind, MaterialRackTab, WorkspacePreset};
use cadence_app::pointer::{ViewportOp, ViewportTarget};
use cadence_app::view::{
    DeckView, DevicesTab, EffectVisualView, FrameView, GraphTarget, ModuleVisualView, OverlayView,
    PatternContentView, RackLensVisualView, RackTab, UiModeKind,
};
use cadence_app::{App, GraphMode, LiveOp, SessionOp, StudioCommand, ViewOp};
use cadence_core::assets::load_project_samples;
use cadence_core::config::ThemeId;
use cadence_core::dsp::ideal_waveform;
use cadence_core::material::{
    Boundary, Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit,
};
use cadence_core::midi_map::{MidiMapping, MidiPadMode, MidiSource, MidiTarget, MidiValueMode};
use cadence_core::mixer::{DriveMode, LiveFlags, OutParam, Rack, RackRef};
use cadence_core::params::{ParamRef, ValueMode};
use cadence_core::rack::{
    DriveModule, InPort, LfoModule, LfoShape, LoFiModule, ModuleKind, PatchCable, RackModule,
    VcoModule, Waveform,
};
use cadence_core::runtime::{
    AudioDeviceInfo, AudioErrorCode, AudioHealth, AudioInputMode, AudioInputStatus,
    AudioInputTelemetry, AudioInventory, AudioSnapshot, AudioStreamStatus, CapturePhase,
    InputMonitorMode, MidiMessage, RackMeter,
};
use cadence_core::sampler::{load_sample_file, SampleLibrary};
use cadence_engine::audio::{render_rack_activity_snapshot, render_schedule_f32, RenderReport};
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::theme::Theme;
use std::path::PathBuf;

const SHOT_W: u32 = 1440;
const SHOT_H: u32 = 860;
const TELEMETRY_SR: u32 = 48_000;
const AUDIO_STATUS: &str = "Metal · 48 kHz";

struct LiveTelemetry {
    report: RenderReport,
    main_wave: Vec<f32>,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn load_mit_project_app(rel_path: &str) -> App {
    let path = repo_root().join(rel_path);
    let project = cadence_formats::project::load_project(&path)
        .unwrap_or_else(|e| panic!("failed to load {rel_path}: {e:#}"));
    // Resolve project-relative samples without scanning user libraries.
    let library = SampleLibrary::from_roots_only(&[], Some(&path));
    let app = App::with_host_io(
        project,
        LiveFlags::default(),
        cadence_app::DocumentPath::Opened(path),
        library,
        FormatsHostIo::default_os(),
    )
    .unwrap_or_else(|e| panic!("failed to initialize App for {rel_path}: {e:#}"));
    assert!(
        app.ready(),
        "{rel_path} must resolve all MIT repo-relative samples cleanly"
    );
    app
}

fn open_rack_by_name(app: &mut App, name: &str) {
    let id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("rack '{name}' missing"))
        .id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(id)))
        .unwrap_or_else(|e| panic!("failed to open rack '{name}': {e:#}"));
}

fn open_node_by_name(app: &mut App, name: &str) {
    let id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|node| node.name_str() == Some(name))
        .unwrap_or_else(|| panic!("node '{name}' missing"))
        .id;
    app.view(ViewOp::SelectNode { node: id })
        .unwrap_or_else(|e| panic!("failed to select node '{name}': {e:#}"));
}

/// Select a lively 256-sample oscilloscope trace from the rendered 32-bit float
/// stereo frames near `focus_step` (e.g. Drop 1 / Overload bar 26 beat 2).
fn extract_scope_wave(frames: &[[f32; 2]], bpm: f64, focus_step: u64) -> Vec<f32> {
    let step_frames = ((60.0 / bpm / 4.0) * f64::from(TELEMETRY_SR)).round() as usize;
    let window_start = (focus_step as usize)
        .saturating_mul(step_frames)
        .min(frames.len().saturating_sub(256));
    let window_end = (window_start + step_frames * 16).min(frames.len());
    let slice = &frames[window_start..window_end];

    let mut best_off = 0usize;
    let mut best_score = f32::NEG_INFINITY;
    for off in (0..=slice.len().saturating_sub(256)).step_by(32) {
        let seg = &slice[off..off + 256];
        let mut mx = 0.0_f32;
        let mut mn = 0.0_f32;
        let mut zc = 0usize;
        let mut mean = 0.0_f32;
        let mut first_half_mean = 0.0_f32;
        let mut second_half_mean = 0.0_f32;
        for (i, lr) in seg.iter().enumerate() {
            let s = 0.5 * (lr[0] + lr[1]);
            mean += s;
            if i < 128 {
                first_half_mean += s;
            } else {
                second_half_mean += s;
            }
            mx = mx.max(s);
            mn = mn.min(s);
            if i > 0 {
                let prev = 0.5 * (seg[i - 1][0] + seg[i - 1][1]);
                if (prev <= 0.0 && s > 0.0) || (prev >= 0.0 && s < 0.0) {
                    zc += 1;
                }
            }
        }
        mean /= 256.0;
        let tilt = (first_half_mean - second_half_mean).abs() / 128.0;
        let balanced_peak = mx.min(-mn);
        if balanced_peak < 0.30 {
            continue;
        }
        let zc_score = if (10..=28).contains(&zc) {
            1.6 + (zc.min(20) as f32) * 0.05
        } else {
            (zc as f32) * 0.03
        };
        let score = balanced_peak * 1.4 + zc_score - mean.abs() * 2.5 - tilt * 2.0;
        if score > best_score {
            best_score = score;
            best_off = off;
        }
    }

    slice[best_off..best_off + 256]
        .iter()
        .map(|lr| (0.5 * (lr[0] + lr[1])).clamp(-0.98, 0.98))
        .collect()
}

/// Render `start_step..start_step + render_steps` of a showcase project through
/// the real 48 kHz audio engine so screenshot channel meters, GR bars, and
/// oscilloscope traces stay automatically synced with the live mixes.
fn capture_live_telemetry(
    rel_path: &str,
    start_step: u64,
    render_steps: u64,
    focus_step: u64,
) -> LiveTelemetry {
    let path = repo_root().join(rel_path);
    let project = cadence_formats::project::load_project(&path)
        .unwrap_or_else(|e| panic!("failed to load {rel_path}: {e:#}"));
    let compiled = project
        .compile()
        .unwrap_or_else(|e| panic!("failed to compile {rel_path}: {e:#}"));
    let mut library = SampleLibrary::from_roots_only(&[], Some(&path));
    let samples = load_project_samples(&compiled, &mut library);
    samples
        .ensure_ready()
        .unwrap_or_else(|e| panic!("failed to load MIT samples for {rel_path}: {e:#}"));

    let (report, frames) = render_schedule_f32(
        &[(0, &compiled)],
        start_step,
        render_steps,
        samples.bank,
        TELEMETRY_SR,
    )
    .unwrap_or_else(|e| panic!("failed to render telemetry for {rel_path}: {e:#}"));

    for ch in &report.racks {
        assert!(
            !ch.clipped && !ch.hot,
            "{rel_path}: showcase rack {:?} exceeded 0 dBFS headroom (hot={}, clipped={}, in={:?}, out={:?})",
            ch.name,
            ch.hot,
            ch.clipped,
            ch.input_peak_hold,
            ch.output_peak_hold
        );
    }

    let rel_focus = focus_step.saturating_sub(start_step);
    let main_wave = extract_scope_wave(&frames, project.bpm.as_f64(), rel_focus);
    LiveTelemetry { report, main_wave }
}

/// Extract a 256-sample dry scope waveform directly from a repo-relative MIT WAV sample.
fn decode_mit_sample_scope(rel_wav: &str) -> Vec<f32> {
    let path = repo_root().join(rel_wav);
    let data = load_sample_file(&path, None)
        .unwrap_or_else(|e| panic!("failed to decode MIT sample {rel_wav}: {e:#}"));
    let window = data.frames.clamp(1, 1024);
    let mut peak = 0.0_f32;
    let mut out = Vec::with_capacity(256);
    for i in 0..256 {
        let idx = (i * window / 256).min(data.left.len().saturating_sub(1));
        let s = data.left[idx];
        peak = peak.max(s.abs());
        out.push(s);
    }
    if peak > 1e-4 {
        let scale = (0.86 / peak).min(1.8);
        for s in &mut out {
            *s = (*s * scale).clamp(-0.96, 0.96);
        }
    }
    out
}

/// Synthesize a realistic dry scope trace for Anthem Lead (detuned Saw + Pulse + Sub)
/// directly via `cadence_core::dsp::ideal_waveform`.
fn anthem_lead_dry_scope() -> Vec<f32> {
    (0..256)
        .map(|i| {
            let phase = (i as f32 / 256.0) * 3.0;
            let osc_a = ideal_waveform(Waveform::Saw, phase % 1.0, 0.5) * 0.50;
            let osc_b = ideal_waveform(Waveform::Pulse, (phase * 1.008 + 0.17) % 1.0, 0.38) * 0.36;
            let sub = ideal_waveform(Waveform::Sine, (phase * 0.5) % 1.0, 0.5) * 0.14;
            (osc_a + osc_b + sub).clamp(-0.95, 0.95)
        })
        .collect()
}

/// Project engine-measured `LiveTelemetry` into an `AudioSnapshot` at `step`.
fn snapshot_from_telemetry(
    telemetry: &LiveTelemetry,
    project: &Project,
    step: u64,
    step_fraction: f32,
    instrument_scopes: &[(&str, &[f32])],
) -> AudioSnapshot {
    let mut meters = Vec::with_capacity(telemetry.report.racks.len());
    let mut master_live = [0.75_f32, 0.75_f32];

    for ch in &telemetry.report.racks {
        let in_h = ch.input_peak_hold;
        let out_h = ch.output_peak_hold;
        let meter = RackMeter {
            rack: ch.rack,
            modulators: Default::default(),
            input_peak: [in_h[0] * 0.88, in_h[1] * 0.88],
            input_peak_hold: in_h,
            output_peak: [out_h[0] * 0.90, out_h[1] * 0.90],
            output_peak_hold: out_h,
            output_rms: ch.output_rms,
            stereo_correlation: ch.stereo_correlation,
            hot: ch.hot,
            clipped: ch.clipped,
        };
        if ch.rack == RackRef::Master {
            master_live = meter.output_peak;
        }
        meters.push(meter);
    }

    let mut track_ids = [0u64; cadence_core::mixer::MAX_RACKS];
    let voice_racks: Vec<_> = project.voice_racks().take(16).collect();
    let mut track_waveforms = Vec::with_capacity(voice_racks.len());
    for (i, rack) in voice_racks.iter().enumerate() {
        track_ids[i] = rack.id;
        let w = instrument_scopes
            .iter()
            .find(|(name, _)| *name == rack.name)
            .map(|(_, wave)| wave.to_vec())
            .unwrap_or_else(|| telemetry.main_wave.clone());
        track_waveforms.push(w);
    }

    let mut snap = AudioSnapshot {
        playing: true,
        absolute_step: step,
        step_fraction,
        sample_rate: TELEMETRY_SR,
        peak: master_live[0].max(master_live[1]),
        peak_left: master_live[0],
        peak_right: master_live[1],
        waveform: telemetry.main_wave.clone(),
        track_count: voice_racks.len(),
        track_ids,
        track_waveforms,
        rack_meters: meters,
        next_step: step + 1,
        health: AudioHealth {
            status: AudioStreamStatus::Running,
            cpu_load: 0.08,
            peak_cpu_load: 0.14,
            buffer_frames: 256,
            channels: 2,
            bit_depth: 32,
            sample_format_is_float: true,
            ..AudioHealth::default()
        },
        ..AudioSnapshot::default()
    };

    for fx in &telemetry.report.effects {
        if fx.max_gr_db > 0.05 {
            let live_gr = (fx.max_gr_db * 0.65).max(fx.avg_gr_db);
            snap.set_effect_meter(fx.device_id, live_gr, fx.max_gr_db);
        }
    }

    snap
}

/// Render a balanced display list and verify the scene is populated.
fn render_and_verify(
    gpu: &mut HeadlessGpu,
    filename: &str,
    frame: &FrameView,
    theme: &Theme,
) -> Vec<u8> {
    let rgba = gpu
        .render_rgba8(frame, theme)
        .unwrap_or_else(|e| panic!("GPU render failed for {filename}: {e:#}"));
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > 0.20,
        "{filename}: rendered too few non-canvas pixels ({ratio:.3})"
    );

    rgba
}

fn main() {
    let check_only = std::env::args().any(|arg| arg == "--check")
        || std::env::var("CADENCE_WRITE_DOCS_SCREENSHOTS")
            .ok()
            .as_deref()
            == Some("0");
    let write_pngs = !check_only;
    let mut gpu = HeadlessGpu::new(SHOT_W, SHOT_H)
        .expect("the screenshot generator requires a working GPU adapter");

    // Capture live 48 kHz Drop 1 / Overload telemetry from both showcases in parallel
    // (Bars 25..28, steps 384..448, centered around Bar 26.2 step 404).
    let (afterglow_telemetry, iron_telemetry) = std::thread::scope(|s| {
        let h_demo = s.spawn(|| capture_live_telemetry("examples/demo/project.json", 384, 64, 404));
        let h_iron =
            s.spawn(|| capture_live_telemetry("examples/iron-circuit/project.json", 384, 64, 404));
        (h_demo.join().unwrap(), h_iron.join().unwrap())
    });

    let lead_wave = anthem_lead_dry_scope();
    let edm_kit_wave = decode_mit_sample_scope("factory-samples/edm-kit/02-sd.wav");
    let tr808_wave = decode_mit_sample_scope("factory-samples/tr-808/09-cb.wav");
    let tr909_wave = decode_mit_sample_scope("factory-samples/tr-909/02-sd.wav");

    let afterglow_scopes: [(&str, &[f32]); 2] = [
        ("Anthem Lead", lead_wave.as_slice()),
        ("EDM Kit", edm_kit_wave.as_slice()),
    ];
    let iron_scopes: [(&str, &[f32]); 2] = [
        ("TR-808", tr808_wave.as_slice()),
        ("TR-909", tr909_wave.as_slice()),
    ];

    let dark = Theme::cadence_dark();
    let light = Theme::studio_light();
    let neon = Theme::from_id(ThemeId::MidnightNeon);
    let mut rendered = Vec::with_capacity(20);
    let mut capture = |name: &'static str, frame: &FrameView, theme: &Theme| {
        let pixels = render_and_verify(&mut gpu, name, frame, theme);
        rendered.push((name, pixels));
    };

    // -------------------------------------------------------------------------
    // 1. 01-arrange.png — Afterglow (Dark): Score + Material Rack + Output (Drop 1)
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        app.view(ViewOp::set_monitor(true)).unwrap();
        let step = 400; // Lead downbeat in Drop 1
        app.view(cadence_app::Cursor::Score(None, step as u32))
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternNote {
            step: 16,
            voice: 0,
        })
        .unwrap();
        app.pointer_material(cadence_app::pointer::MaterialOp::TogglePatternGhosts)
            .unwrap();
        app.view(ViewportOp::ZoomDeckHorizontal {
            anchor: None,
            target: ViewportTarget::active(DeckKind::Pattern),
            factor: 0.5,
        })
        .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let pattern = fv
            .decks
            .iter()
            .find_map(|slot| match &slot.view {
                DeckView::Pattern(p) => Some(p),
                _ => None,
            })
            .expect("Afterglow lead Material Rack");
        assert_eq!(pattern.name, "Afterglow Hook");
        assert!(
            (pattern.page_start..pattern.page_start + pattern.page_steps).contains(&pattern.cursor)
        );
        assert_eq!(fv.chrome.mode_kind, UiModeKind::Normal);
        assert!(fv
            .decks
            .iter()
            .any(|d| matches!(d.view, DeckView::Arrange(_))));
        assert!(fv.decks.iter().any(|d| matches!(
            &d.view,
            DeckView::Output(o) if matches!(o.master_gr_tag, Some("CMP" | "LIM")) && !o.waveform.is_empty()
        )));
        capture("01-arrange.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 2. 02-signal-graph.png — Iron Circuit (Dark): Zoomed Signal Graph Patchbay
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/iron-circuit/project.json");
        let step = 404; // Bar 26 — Overload
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &iron_telemetry,
            app.document().project(),
            step,
            0.35,
            &iron_scopes,
        );
        app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
        app.studio(StudioCommand::SetGraphMode(GraphMode::Signal))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        // Select the `Rhythm` Group bus in MIXER / FX so TR-808, TR-909, nested
        // Percussion -> Rhythm -> Master DAG, FX inserts, and Macros all illuminate together.
        let rhythm_rack_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "Rhythm")
            .expect("Rhythm bus rack in Iron Circuit")
            .id;
        let fv_probe = app.frame_view(&snap, AUDIO_STATUS);
        let gv = fv_probe
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Graph(g) => Some(g),
                _ => None,
            })
            .expect("GraphDeckView");
        let mut found = false;
        for (c, col) in gv.columns.iter().enumerate() {
            for (r, node) in col.nodes.iter().enumerate() {
                if node.target == GraphTarget::Rack(RackRef::Rack(rhythm_rack_id)) {
                    app.pointer_lens(fv_probe.focused_lens_source().unwrap().graph(
                        cadence_app::pointer::GraphOp::SelectNode {
                            col: c,
                            row: r,
                            open: false,
                        },
                    ))
                    .unwrap();
                    found = true;
                }
            }
        }
        assert!(found, "Rhythm bus node must appear in Signal Graph");

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        capture("02-signal-graph.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 3. 03-mixer.png — Afterglow (Dark): Zoomed 32-bit Float Mixer Console
    // -------------------------------------------------------------------------
    {
        let demo_path = repo_root().join("examples/demo/project.json");
        let mut project =
            cadence_formats::project::load_project(&demo_path).expect("load Afterglow");
        // Add live Drop 1 ChannelGain & ChannelPan rides in-memory so the console showcases
        // glowing automated ghost fader & pan needles alongside real 32f headroom & GR meters.
        let mut next_id = project.max_id() + 1;
        let lane_rack = |name: &str| {
            project
                .lanes
                .iter()
                .find(|lane| lane.name == name)
                .unwrap_or_else(|| panic!("lane {name} missing"))
                .rack
        };
        let chords_rack = lane_rack("Chords");
        let arp_rack = lane_rack("Arp");
        let bell_rack = lane_rack("Bell");

        let gain_node = next_id;
        next_id += 1;
        let gain_mod = next_id;
        next_id += 1;
        project.nodes.push(Node::named(
            gain_node,
            "Drop Ride",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 64,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.72,
                    },
                    ValuePoint {
                        step: 20,
                        value: 0.62,
                    },
                    ValuePoint {
                        step: 48,
                        value: 0.94,
                    },
                ],
            },
        ));
        project.modulations.push(Modulation {
            id: gain_mod,
            name: "Chords Ride".into(),
            node: gain_node,
            target: ParamRef::Out {
                rack: RackRef::Rack(chords_rack),
                param: OutParam::Gain,
            },
        });

        for (rack_id, name, v0, v1) in [
            (arp_rack, "Arp Drift", 0.22_f32, 0.72_f32),
            (bell_rack, "Bell Drift", 0.78_f32, 0.28_f32),
        ] {
            let node_id = next_id;
            next_id += 1;
            let mod_id = next_id;
            next_id += 1;
            project.nodes.push(Node::named(
                node_id,
                name,
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: 64,
                    mode: ValueMode::Ramp,
                    points: vec![
                        ValuePoint { step: 0, value: v0 },
                        ValuePoint {
                            step: 20,
                            value: v1,
                        },
                        ValuePoint {
                            step: 48,
                            value: v0,
                        },
                    ],
                },
            ));
            project.modulations.push(Modulation {
                id: mod_id,
                name: name.into(),
                node: node_id,
                target: ParamRef::Out {
                    rack: RackRef::Rack(rack_id),
                    param: OutParam::Pan,
                },
            });
        }

        let library = SampleLibrary::from_roots_only(&[], Some(&demo_path));
        let mut app = App::with_host_io(
            project,
            LiveFlags::default(),
            cadence_app::DocumentPath::Opened(demo_path),
            library,
            FormatsHostIo::default_os(),
        )
        .unwrap();
        let step = 404; // Bar 26.2.1 (404 % 64 = 20 -> strong visible ghost fader & pan offsets!)
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let drums = app
            .document()
            .project()
            .racks
            .iter()
            .find(|rack| rack.name == "Drums")
            .expect("Drums bus")
            .id;
        app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
            RackRef::Rack(drums),
        ))
        .unwrap();

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let mv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Mixer(m) => Some(m),
                _ => None,
            })
            .expect("MixerDeckView");
        assert!(
            mv.racks.iter().any(|c| c.effective_gain.is_some()),
            "Mixer must show live automated ghost fader"
        );
        assert!(
            mv.racks.iter().any(|c| c.effective_pan.is_some()),
            "Mixer must show live automated ghost pan"
        );
        assert!(
            mv.racks.iter().any(|c| c.gr_tag == Some("CMP"))
                && mv.racks.iter().filter(|c| c.gr_tag.is_some()).count() >= 3,
            "Mixer must show active dynamics GR micro-meters across Drums, Music, and Master"
        );
        capture("03-mixer.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 4. 04-rack-zones.png — Iron Circuit (Dark): TR-808 2D Key×Velocity Zones Map & Inspector
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/iron-circuit/project.json");
        let step = 460; // Overload
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &iron_telemetry,
            app.document().project(),
            step,
            0.30,
            &iron_scopes,
        );
        open_rack_by_name(&mut app, "TR-808");
        app.view(ViewOp::ZoneSelect {
            rack: None,
            zone: "CH".into(),
        })
        .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        // Focus the ZONE Choke Group / Zone Gain inspector row cleanly.
        let zone_row = app
            .frame_view(&snap, AUDIO_STATUS)
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => rv.controls.iter().position(|c| c.label == "Zone Gain"),
                _ => None,
            })
            .unwrap_or(0);
        app.view(cadence_app::Cursor::Control(zone_row)).unwrap();

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let rv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => Some(rv),
                _ => None,
            })
            .expect("RackLensView for TR-808");
        match &rv.visual {
            RackLensVisualView::Voice(rack) => {
                assert_eq!(rack.zones.len(), 16, "TR-808 must render all 16 MIT zones");
                let sel = rack.zones.iter().find(|z| z.selected).expect("selected CH");
                assert_eq!(sel.name, "CH");
                assert_eq!(sel.choke_group, Some(1));
                assert!(
                    !rack.live_waveform.is_empty(),
                    "TR-808 Dry Scope must be active"
                );
            }
            other => panic!("expected Voice Rack visual, got {other:?}"),
        }
        capture("04-rack-zones.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 5. 05-rack-panel.png — Afterglow (Dark): Anthem Lead Eurorack Quick Panel
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 368; // Build 1 peak: M1 Filter Lift = 0.94 sweeps Anthem Lead cutoff visibly bright!
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.40,
            &afterglow_scopes,
        );
        open_rack_by_name(&mut app, "Anthem Lead");
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        app.view(cadence_app::Cursor::Panel(0)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        // Highlight the live-modulated Cutoff row in the balanced 2-column Overview layout.
        let cutoff_row = app
            .frame_view(&snap, AUDIO_STATUS)
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => rv.controls.iter().position(|c| c.label == "Cutoff"),
                _ => None,
            })
            .unwrap_or(0);
        app.view(cadence_app::Cursor::Control(cutoff_row)).unwrap();

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        assert_eq!(fv.chrome.mode_kind, UiModeKind::Normal);
        assert_eq!(fv.chrome.mode_name, "STUDIO");
        let rv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => Some(rv),
                _ => None,
            })
            .expect("RackLensView for Anthem Lead");
        match &rv.visual {
            RackLensVisualView::Voice(rack) => match &rack.visual {
                ModuleVisualView::PinnedOverview {
                    filter_mod_cutoff_norm,
                    live_waveform,
                    ..
                } => {
                    assert!(
                        filter_mod_cutoff_norm.is_some(),
                        "Anthem Lead must display glowing live modulated cutoff sweep"
                    );
                    assert!(!live_waveform.is_empty(), "Dry Scope must be active");
                }
                other => panic!("expected PinnedOverview visual, got {other:?}"),
            },
            other => panic!("expected Voice Rack visual, got {other:?}"),
        }
        capture("05-rack-panel.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 6. 06-fx-filter-pcf.png — Iron Circuit (Dark): Gate Pad rhythmic Filter PCF visualizer
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/iron-circuit/project.json");
        let step = 598; // Voltage Drop peak: M6 Pad Gate active sweep + Pad Gate Groove step 7 accent (vel 1.0)
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &iron_telemetry,
            app.document().project(),
            step,
            0.25,
            &iron_scopes,
        );
        let pad_gate_id = app
            .document()
            .project()
            .racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .find(|d| d.name == "Pad Gate")
            .expect("Pad Gate rhythmic Filter effect in Iron Circuit")
            .id;
        app.studio(StudioCommand::OpenEffect(pad_gate_id)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.view(cadence_app::Cursor::Control(1)).unwrap(); // Focus Cutoff (live-modulated parameter)

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let ev = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Effect(ev) => Some(ev),
                _ => None,
            })
            .expect("EffectDeckView for Pad Gate");
        match &ev.visual {
            EffectVisualView::Filter {
                mod_cutoff_norm,
                env,
                ..
            } => {
                assert!(
                    mod_cutoff_norm.is_some(),
                    "Pad Gate must show live modulated cutoff sweep"
                );
                let env = env.as_ref().expect("Pad Gate must show 16-step FilterEnv");
                assert_eq!(env.steps.len(), 16);
            }
            other => panic!("expected Filter visual, got {other:?}"),
        }
        capture("06-fx-filter-pcf.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 7. 07-macros-deck.png — Iron Circuit (Dark): All 8 Assignable Project Macros
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/iron-circuit/project.json");
        let step = 502;
        app.view(cadence_app::Cursor::Score(None, step as u32))
            .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &iron_telemetry,
            app.document().project(),
            step,
            0.30,
            &iron_scopes,
        );
        // Select M6 Pad Gate — M6 has Hz->kHz, oct, ms, INV badge + live MOD sweep!
        app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        app.view(cadence_app::Cursor::Macro(5)).unwrap();

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let mv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Macros(m) => Some(m),
                _ => None,
            })
            .expect("MacrosDeckView");
        assert_eq!(mv.active_count, 8, "Iron Circuit must show all 8 macros");
        assert!(
            mv.slots
                .iter()
                .filter(|s| s.effective_value.is_some())
                .count()
                >= 5,
            "At least 5 Iron Circuit macros must display live automated sweeps"
        );
        capture("07-macros-deck.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 8. 08-pattern-substeps.png — Afterglow (Dark): Pattern Deck Sub-Step Edit
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 518; // Breakdown Bar 33 where Bell Shimmer plays
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        open_node_by_name(&mut app, "Bell Shimmer");
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternNote {
            step: 3,
            voice: 1,
        })
        .unwrap();

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let pv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Pattern(p) => Some(p),
                _ => None,
            })
            .expect("PatternDeckView for Bell Shimmer");
        assert_eq!(pv.name, "Bell Shimmer");
        assert!(
            matches!(&pv.content, PatternContentView::Notes { sub_notes, .. } if sub_notes.iter().any(|note| note.focused_voice && note.step_index == 3 && note.offset == 0.5)),
            "Bell Shimmer must project evaluated fractional sub-step notes"
        );
        capture("08-pattern-substeps.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 9. 09-jam-perform.png — Afterglow (Dark): Jam Mode + Lane-Layer Card + 13-key HUD
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 404; // Bar 26 Drop 1
        app.view(cadence_app::Cursor::Score(None, step as u32))
            .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();

        // Launch a live override on Bell (`Bell Shimmer`) on Drop 1 downbeat (Bar 25.1.1)
        // where Bell has open arrangement space so the hatched LIVE override bar reads crisply!
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 384,
            next_step: 385,
            playing: true,
            pending: false,
            ..Default::default()
        });
        if let Some(bell_lane) = app
            .document()
            .project()
            .lanes
            .iter()
            .find(|l| l.name == "Bell")
            .cloned()
        {
            if let Some(&bell_launch) = bell_lane.launch.first() {
                app.live(LiveOp::Launch {
                    lane: bell_lane.id,
                    entry: bell_launch,
                    at: Some(Boundary::Now),
                })
                .unwrap();
            }
        }
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        // The Lead layer is open while the live input holds an F-minor triad.
        app.studio(cadence_app::StudioCommand::ToggleJam).unwrap();
        app.pointer_performance(cadence_app::pointer::PerformanceOp::JamKey('q'))
            .unwrap();
        for note in [65_u8, 68, 72] {
            app.hardware(MidiMessage::NoteOn {
                channel: 0,
                note,
                velocity: 108,
            })
            .unwrap();
        }

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        assert_eq!(fv.chrome.mode_kind, UiModeKind::Jam);
        let jam = fv.jam_hud.as_ref().expect("Jam HUD must be visible");
        assert!(
            [65, 68, 72]
                .iter()
                .all(|pitch| jam.keys.iter().any(|k| k.held && k.midi == *pitch)),
            "the Jam keyboard shows F minor"
        );
        assert!(
            fv.lane_layer.is_some(),
            "Floating Lane-Layer card must be visible"
        );
        assert!(
            fv.decks.iter().any(|slot| match &slot.view {
                DeckView::Pattern(pattern) if !pattern.focused => {
                    let visible = pattern.page_start..pattern.page_start + pattern.page_steps;
                    pattern
                        .playheads
                        .iter()
                        .any(|playhead| visible.contains(&(playhead.position as usize)))
                }
                _ => false,
            }),
            "the Material Rack follows the playing phrase while Jam owns focus"
        );
        capture("09-jam-perform.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 10. 10-studio-light.png — Afterglow (Studio Light): Score + Mixer + Output
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        app.apply_config(cadence_core::config::UserConfig {
            theme: ThemeId::StudioLight,
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        let step = 404; // Bar 26 Drop 1
        app.view(cadence_app::Cursor::Score(None, step as u32))
            .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        app.view(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::Mix,
        ))
        .unwrap();
        app.view(ViewOp::set_monitor(true)).unwrap();
        let drums_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "Drums")
            .expect("Drums bus rack in Afterglow")
            .id;
        app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
            RackRef::Rack(drums_id),
        ))
        .unwrap();

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        assert_eq!(fv.chrome.mode_kind, UiModeKind::Normal);
        assert!(fv
            .decks
            .iter()
            .any(|d| matches!(d.view, DeckView::Arrange(_))));
        assert!(fv
            .decks
            .iter()
            .any(|d| matches!(d.view, DeckView::Mixer(_))));
        assert!(fv
            .decks
            .iter()
            .any(|d| matches!(d.view, DeckView::Output(_))));
        capture("10-studio-light.png", &fv, &light);
    }

    // -------------------------------------------------------------------------
    // 11. 11-rack-patchbay.png — Iron Circuit (Dark): Eurorack Modular Patchbay + z-1 Feedback
    // -------------------------------------------------------------------------
    {
        let iron_path = repo_root().join("examples/iron-circuit/project.json");
        let mut project =
            cadence_formats::project::load_project(&iron_path).expect("load Iron Circuit");
        // Expand Iron Circuit's Acid 303 in-memory with authentic Eurorack modules & cables
        // across all 4 Patchbay columns (`SOURCES` | `MODULATORS` | `PROCESSORS` | `VCA / OUT`)
        // plus a cross-column `z-1` feedback loop (`Fold Drive -> VCO.fm -28%`).
        let acid = project
            .racks
            .iter_mut()
            .find(|r| r.name == "Acid 303")
            .expect("Acid 303 in Iron Circuit");
        let fb_cable_id = acid
            .voice_patch_mut()
            .expect("Acid 303 voice")
            .try_edit_zone_at(0, |zone| {
                let vco_id = zone.resolve_module_id("VCO").expect("VCO module");
                let filter_id = zone
                    .resolve_module_id("Acid Filter")
                    .expect("Acid Filter module");
                let vca_id = zone.resolve_module_id("VCA").expect("VCA module");

                let sub_fm_id = zone.next_module_id();
                zone.add_module(RackModule::new(
                    sub_fm_id,
                    "Sub FM",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        tune_semitones: 12.0,
                        level: 0.72,
                        ..VcoModule::default()
                    }),
                ))?;
                let lfo_id = zone.next_module_id();
                zone.add_module(RackModule::new(
                    lfo_id,
                    "Sync LFO",
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::Triangle,
                        rate_hz: 2.2,
                        sync: true,
                        division_steps: 2.0,
                        retrigger: true,
                        bipolar: true,
                    }),
                ))?;
                let drive_id = zone.next_module_id();
                zone.add_module(RackModule::new(
                    drive_id,
                    "Fold Drive",
                    ModuleKind::Drive(DriveModule {
                        mode: DriveMode::Fold,
                        drive: 0.62,
                        asymmetry: 0.25,
                        tone_hz: 8_800.0,
                        output_db: -1.5,
                        mix: 0.85,
                    }),
                ))?;
                let lofi_id = zone.next_module_id();
                zone.add_module(RackModule::new(
                    lofi_id,
                    "Bit Crush",
                    ModuleKind::LoFi(LoFiModule {
                        bits: 8.0,
                        rate_hz: 10_000.0,
                        mix: 0.78,
                    }),
                ))?;

                // Re-route Acid Filter -> Fold Drive -> VCA (with parallel Bit Crush) + FM/LFO + z-1 feedback.
                let old_cables: Vec<u16> = zone
                    .cables()
                    .iter()
                    .filter(|c| c.from_module == filter_id && c.to_module == vca_id)
                    .map(|c| c.id)
                    .collect();
                for cid in old_cables {
                    zone.remove_cable(cid)?;
                }
                for (from, to, port, amt) in [
                    (sub_fm_id, vco_id, InPort::FmIn, 0.35_f32),
                    (lfo_id, vco_id, InPort::PitchCv, 0.25),
                    (lfo_id, filter_id, InPort::Cv, 0.45),
                    (filter_id, drive_id, InPort::In, 1.0),
                    (drive_id, vca_id, InPort::In, 1.0),
                    (drive_id, lofi_id, InPort::In, 0.65),
                    (lofi_id, vca_id, InPort::In, 0.45),
                ] {
                    let cid = zone.next_cable_id();
                    zone.add_cable(PatchCable::new(cid, from, to, port, amt))?;
                }
                let fb_cable_id = zone.next_cable_id();
                zone.add_cable(PatchCable::new(
                    fb_cable_id,
                    drive_id,
                    vco_id,
                    InPort::FmIn,
                    -0.28,
                ))?;
                Ok(fb_cable_id)
            })
            .expect("expand Acid 303 zone");
        project
            .validate()
            .expect("expanded Acid 303 Rack validates");

        // Capture real 48 kHz per-module & per-cable Patchbay activity directly from
        // the production ModularVoice engine on this exact expanded Acid 303 patch!
        let acid_id = project
            .racks
            .iter()
            .find(|r| r.name == "Acid 303")
            .expect("Acid 303 ID")
            .id;
        let acid_zone_id = project
            .racks
            .iter()
            .find(|r| r.id == acid_id)
            .unwrap()
            .voice_patch()
            .expect("Acid 303 voice")
            .first_zone()
            .id();
        let compiled_pb = project.compile().expect("compile expanded Iron Circuit");
        let mut pb_lib = SampleLibrary::from_roots_only(&[], Some(&iron_path));
        let pb_samples = load_project_samples(&compiled_pb, &mut pb_lib);
        pb_samples
            .ensure_ready()
            .expect("MIT samples for expanded Iron Circuit");
        let step = 404; // Bar 26 Overload
        let rack_activity = render_rack_activity_snapshot(
            &compiled_pb,
            pb_samples.bank,
            TELEMETRY_SR,
            384,
            step - 384 + 1,
            acid_id,
            acid_zone_id,
        )
        .expect("capture live Patchbay telemetry");

        let library = SampleLibrary::from_roots_only(&[], Some(&iron_path));
        let mut app = App::with_host_io(
            project,
            LiveFlags::default(),
            cadence_app::DocumentPath::Opened(iron_path),
            library,
            FormatsHostIo::default_os(),
        )
        .unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        open_rack_by_name(&mut app, "Acid 303");
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        app.pointer_lens(
            app.frame_view(&AudioSnapshot::default(), AUDIO_STATUS)
                .focused_lens_source()
                .unwrap()
                .sound(cadence_app::pointer::SoundOp::SelectRackCable(fb_cable_id)),
        )
        .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();
        app.view(ViewportOp::ZoomDeckVertical {
            target: ViewportTarget::active(DeckKind::Rack),
            factor: 1.6,
        })
        .unwrap();

        let mut snap = snapshot_from_telemetry(
            &iron_telemetry,
            app.document().project(),
            step,
            0.35,
            &iron_scopes,
        );
        snap.set_rack_activity(rack_activity);
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let rv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => Some(rv),
                _ => None,
            })
            .expect("RackLensView for Acid 303 Patchbay");
        match &rv.visual {
            RackLensVisualView::Voice(rack) => {
                assert_eq!(rack.active_tab, RackTab::Patchbay);
                assert!(
                    rack.patchbay.has_feedback,
                    "Patchbay showcase must exercise z-1 feedback routing"
                );
                assert_eq!(rack.patchbay.feedback_badge, "z-1");
                assert!(
                    rack.patchbay
                        .cables
                        .iter()
                        .any(|c| c.feedback && c.selected),
                    "Selected z-1 feedback cable must be highlighted"
                );
                assert!(
                    rack.patchbay.columns.iter().all(|c| !c.nodes.is_empty()),
                    "All 4 Patchbay columns must be populated"
                );
                assert!(
                    rack.patchbay.nodes.iter().any(|n| n.activity > 0.05)
                        && rack.patchbay.cables.iter().any(|c| c.activity > 0.05),
                    "Patchbay showcase must render live engine-captured module & cable activity"
                );
            }
            other => panic!("expected Rack Patchbay visual, got {other:?}"),
        }
        capture("11-rack-patchbay.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 12. 12-devices-audio.png — Afterglow (Dark): Devices · Audio Tab + Live Input Meters
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 404;
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        app.observe_audio_inventory(AudioInventory {
            outputs: vec![
                AudioDeviceInfo {
                    name: "MacBook Pro Speakers".into(),
                    is_default: true,
                    default_sample_rate: 48_000,
                    supported_sample_rates: vec![44_100, 48_000, 96_000],
                    min_buffer_frames: Some(128),
                    max_buffer_frames: Some(1024),
                    channels: 2,
                },
                AudioDeviceInfo {
                    name: "Focusrite Scarlett 4i4".into(),
                    is_default: false,
                    default_sample_rate: 48_000,
                    supported_sample_rates: vec![44_100, 48_000, 88_200, 96_000],
                    min_buffer_frames: Some(64),
                    max_buffer_frames: Some(2048),
                    channels: 4,
                },
            ],
            inputs: vec![AudioDeviceInfo {
                name: "Focusrite Scarlett 4i4 In".into(),
                is_default: true,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![48_000, 96_000],
                min_buffer_frames: Some(64),
                max_buffer_frames: Some(2048),
                channels: 4,
            }],
            active_output: Some("Focusrite Scarlett 4i4".into()),
            active_output_is_default: false,
            active_sample_rate: 48_000,
            active_buffer_frames: 256,
            active_channels: 4,
            active_format_label: "32-bit float".into(),
            active_input: Some("Focusrite Scarlett 4i4 In".into()),
            active_input_sample_rate: 48_000,
            active_input_channels: 4,
            active_input_buffer_frames: 256,
            silent_mode: false,
            last_error: None,
            input_last_error: None,
        });
        app.apply_config(cadence_core::config::UserConfig {
            audio_output_device: Some("Focusrite Scarlett 4i4".into()),
            audio_sample_rate: Some(48_000),
            audio_buffer_size: Some(256),
            audio_input_device: Some("Focusrite Scarlett 4i4 In".into()),
            audio_input_mode: AudioInputMode::Stereo,
            audio_input_monitor: InputMonitorMode::Auto,
            audio_input_latency_ms: 2.5,
            ui_scale: 1.25,
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        app.studio(StudioCommand::GoDevices(DevicesTab::Audio))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
            row: cadence_app::AudioDeckRow::ALL
                .iter()
                .position(|&row| row == cadence_app::AudioDeckRow::LatencyTrim)
                .unwrap(),
            activate: false,
        })
        .unwrap();

        let mut snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        snap.health = AudioHealth {
            status: AudioStreamStatus::Running,
            cpu_load: 0.19,
            peak_cpu_load: 0.28,
            xrun_count: 0,
            buffer_frames: 256,
            channels: 4,
            bit_depth: 32,
            sample_format_is_float: true,
            overloaded: false,
            failed: false,
            error_code: AudioErrorCode::None,
            ..AudioHealth::default()
        };
        snap.input = AudioInputTelemetry {
            status: AudioInputStatus::Running,
            sample_rate: 48_000,
            channels: 4,
            buffer_frames: 256,
            peak: [0.58, 0.51],
            peak_hold: [0.74, 0.66],
            clipped: false,
            digital_silence: false,
            mode: AudioInputMode::Stereo,
            monitor_mode: InputMonitorMode::Auto,
            monitoring: true,
            capture_phase: CapturePhase::Idle,
            ..AudioInputTelemetry::default()
        };
        app.observe_snapshot(&snap);

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let dv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Midi(m) => Some(m),
                _ => None,
            })
            .expect("Devices Audio view");
        assert_eq!(dv.active_tab, DevicesTab::Audio);
        capture("12-devices-audio.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 13. 13-devices-midi.png — Afterglow (Dark): Devices · MIDI Tab (MiniLab 3 DAW + RGB Pads)
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 404;
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        assert!(app
            .observe_midi_ports(
                vec!["Arturia MiniLab 3 MIDI".into(), "Launchpad X".into()],
                vec!["Arturia MiniLab 3 DAW".into()],
            )
            .is_empty());
        assert!(app
            .replace_midi_input(cadence_app::MidiPort::Connected(
                "Arturia MiniLab 3 MIDI".into()
            ))
            .is_empty());
        app.set_midi_out_port(cadence_app::MidiPort::Connected(
            "Arturia MiniLab 3 DAW".into(),
        ));
        let mut fixture = app.config().clone();
        fixture.show_output_monitor = app.editor().workspace().monitor_visible();
        fixture.midi_in_port = Some("Arturia MiniLab 3 MIDI".into());
        fixture.midi_out_port = Some("Arturia MiniLab 3 DAW".into());
        fixture.midi_pad_mode = MidiPadMode::Sections;
        fixture.midi_pickup = true;
        fixture.midi_profile = "minilab3_daw".into();
        fixture.midi_mappings.push(MidiMapping::new(
            701,
            MidiSource::Cc {
                channel: Some(0),
                cc: 74,
            },
            MidiValueMode::Absolute,
            MidiTarget::ProjectMacro { slot: 2 },
        ));
        fixture.midi_mappings.push(MidiMapping::new(
            702,
            MidiSource::Cc {
                channel: Some(0),
                cc: 7,
            },
            MidiValueMode::Absolute,
            MidiTarget::Param {
                address: ParamRef::Out {
                    rack: RackRef::Master,
                    param: OutParam::Gain,
                },
            },
        ));
        app.apply_config(fixture).unwrap();
        app.set_config_persist_on_change(false);
        app.hardware(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: 92,
        })
        .unwrap();
        app.hardware(MidiMessage::NoteOn {
            channel: 0,
            note: 65,
            velocity: 108,
        })
        .unwrap();
        app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let dv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Midi(m) => Some(m),
                _ => None,
            })
            .expect("Devices MIDI view");
        assert_eq!(dv.active_tab, DevicesTab::Midi);
        assert_eq!(dv.device_rows.len(), 5);
        capture("13-devices-midi.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 14. 14-preset-browser.png — Iron Circuit (Dark): 6-Category Live Preset Browser
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/iron-circuit/project.json");
        app.session(SessionOp::SupplyPresets(
            cadence_formats::presets::discover_from_roots(&[repo_root().join("presets")]),
        ))
        .unwrap();
        let step = 404;
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        open_rack_by_name(&mut app, "Acid 303");
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.studio(cadence_app::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(cadence_app::pointer::SheetOp::SelectRow(1)),
        )
        .unwrap();

        let snap = snapshot_from_telemetry(
            &iron_telemetry,
            app.document().project(),
            step,
            0.35,
            &iron_scopes,
        );
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        assert!(
            matches!(&fv.overlay, Some(OverlayView::PresetBrowser(browser)) if browser.preview_error.is_none() && browser.live_preview_name.is_some() && browser.cursor==1)
        );
        capture("14-preset-browser.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 15. 15-take-deck.png — Fivefold Live (Dark): Score + Take Lens with a marked range
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/fivefold-live/project.json");
        let take_path = repo_root().join("examples/fivefold-live/takes/set.take.jsonl");
        app.session(SessionOp::LoadTake { path: take_path })
            .unwrap();
        let step = 15 * 16 + 4; // Bar 16.2 — peak of Clap Build + Noise Lift into Prism
        app.view(cadence_app::Cursor::Score(None, step as u32))
            .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: false,
            pending: false,
            ..Default::default()
        });
        app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
        app.pointer_performance(cadence_app::pointer::PerformanceOp::MarqueeSelectTakeBars {
            start_bar: 13,
            end_bar: 16,
        })
        .unwrap();

        let snap = AudioSnapshot {
            playing: false,
            absolute_step: step,
            sample_rate: TELEMETRY_SR,
            ..AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        assert!(
            fv.decks
                .iter()
                .any(|d| matches!(&d.view, DeckView::Take(take) if take.mark_range==Some((13,16)))),
            "Take Deck must be visible"
        );
        capture("15-take-deck.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 16. 16-action-palette.png — Afterglow (Dark): Fuzzy Action Palette
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 404;
        app.view(cadence_app::Cursor::Score(None, step as u32))
            .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        app.studio(StudioCommand::OpenPalette).unwrap();
        app.press_keys([cadence_app::KeyStep::text("filter")])
            .unwrap();

        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        assert!(
            matches!(&fv.overlay, Some(OverlayView::Palette(palette)) if palette.query=="filter" && !palette.items.is_empty())
        );
        capture("16-action-palette.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 17. 17-settings-neon.png — Afterglow (Midnight Neon): Global Settings & Themes
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        app.apply_config(cadence_core::config::UserConfig {
            theme: ThemeId::MidnightNeon,
            sample_dirs: vec!["/virtual/studio/Samples".into()],
            preset_dirs: vec!["/virtual/studio/Presets".into()],
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        let step = 404;
        app.view(cadence_app::Cursor::Score(None, step as u32))
            .unwrap();
        app.live(LiveOp::set_follow(true)).unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        app.studio(StudioCommand::OpenSettings).unwrap();

        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        let mut fv = app.frame_view(&snap, AUDIO_STATUS);
        match fv.overlay.as_mut() {
            Some(OverlayView::Settings(s)) => {
                // Keep public screenshots portable and free of host username paths.
                s.config_path = "~/.config/cadence/config.json".into();
            }
            other => panic!("expected Settings overlay, got {other:?}"),
        }
        capture("17-settings-neon.png", &fv, &neon);
    }

    // -------------------------------------------------------------------------
    // 18. 18-sample-deck.png — Afterglow (Dark): Sample / Waveform & Slicer Deck
    // -------------------------------------------------------------------------
    {
        let demo_path = repo_root().join("examples/demo/project.json");
        let mut project =
            cadence_formats::project::load_project(&demo_path).expect("load Afterglow");
        let rack_id = 999_001;
        let mut patch = cadence_core::rack::RackPatch::default_sampler();
        patch.set_kit_name("Brass Pad").expect("valid kit name");
        patch
            .try_edit_zone_at(0, |z| {
                z.update_first_sampler(|smp| {
                    smp.path = Some("samples/brass-pad.wav".into());
                    smp.sample_start = 2_400;
                    smp.sample_end = 71_500;
                    smp.loop_mode = cadence_core::sampler::SampleLoopMode::Forward;
                    smp.loop_start = 16_800;
                    smp.loop_end = 56_400;
                    smp.loop_xfade_ms = 18.0;
                    smp.one_shot = false;
                    smp.slices = vec![
                        cadence_core::sampler::SampleSlice::new(2_400, Some("Attack".into())),
                        cadence_core::sampler::SampleSlice::new(16_800, Some("Swell".into())),
                        cadence_core::sampler::SampleSlice::new(38_400, Some("Sustain".into())),
                        cadence_core::sampler::SampleSlice::new(56_400, Some("Tail".into())),
                    ];
                })
            })
            .expect("configure Brass Pad sampler");
        project.racks.push(Rack::voice(rack_id, "Brass Pad", patch));
        project.validate().expect("Afterglow + Brass Pad validates");

        let library = SampleLibrary::from_roots_only(&[], Some(&demo_path));
        let mut app = App::with_host_io(
            project,
            LiveFlags::default(),
            cadence_app::DocumentPath::Opened(demo_path),
            library,
            FormatsHostIo::default_os(),
        )
        .unwrap();
        assert!(app.ready(), "Brass Pad MIT sample must load cleanly");

        let step = 404;
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        // Open Sample / Waveform & Slicer Deck full-screen and focus slice 2 ('Swell').
        app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Sample))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.pointer_lens(
            app.frame_view(&AudioSnapshot::default(), AUDIO_STATUS)
                .focused_lens_source()
                .unwrap()
                .sample(cadence_app::pointer::SampleOp::SelectSampleSlice { index: 1 }),
        )
        .unwrap();

        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        let sv = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Sample(s) => Some(s),
                _ => None,
            })
            .expect("SampleDeckView for Brass Pad");
        assert!(sv.loaded, "Sample deck must load MIT brass-pad.wav");
        assert_eq!(
            sv.slices.len(),
            4,
            "Sample deck showcase must show 4 slices"
        );
        assert_eq!(
            sv.active_slice_idx,
            Some(1),
            "Slice 2 ('Swell') must be active"
        );
        capture("18-sample-deck.png", &fv, &dark);
    }

    // -------------------------------------------------------------------------
    // 19. 19-composition-graph.png — Afterglow (Dark): Zoomed Composition Graph
    // -------------------------------------------------------------------------
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 400; // Lead downbeat in Drop 1
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
        app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        // Select the harmony so every chain that follows it lights up across the lanes.
        let view = |app: &App| {
            app.frame_view(&snap, AUDIO_STATUS)
                .decks
                .iter()
                .find_map(|d| match &d.view {
                    DeckView::Composition(view) => Some(view.clone()),
                    _ => None,
                })
                .expect("the Graph deck shows the Composition Graph")
        };
        let graph = view(&app);
        let (col, row) = graph
            .columns
            .iter()
            .enumerate()
            .find_map(|(col, column)| {
                column
                    .nodes
                    .iter()
                    .position(|node| node.name == "Harmony")
                    .map(|row| (col, row))
            })
            .expect("Afterglow has a Harmony node");
        app.pointer_lens(
            app.frame_view(&snap, AUDIO_STATUS)
                .focused_lens_source()
                .unwrap()
                .graph(cadence_app::pointer::GraphOp::SelectNode {
                    col,
                    row,
                    open: false,
                }),
        )
        .unwrap();
        let lit = view(&app);
        assert!(
            lit.columns
                .iter()
                .find(|column| column.title == "LANES")
                .is_some_and(|lanes| lanes.nodes.iter().filter(|node| node.in_path).count() >= 3),
            "the harmony reaches at least three lanes"
        );
        assert!(
            lit.columns
                .iter()
                .flat_map(|column| &column.nodes)
                .any(|node| node.sounding),
            "what plays in Drop 1 is lit"
        );

        let fv = app.frame_view(&snap, AUDIO_STATUS);
        capture("19-composition-graph.png", &fv, &dark);
    }

    // 20. One Arp placement, its musical sources and the synth that plays it.
    {
        let mut app = load_mit_project_app("examples/demo/project.json");
        let step = 404;
        let lane_id = app
            .document()
            .project()
            .lanes
            .iter()
            .find(|lane| lane.name == "Arp")
            .expect("Arp lane")
            .id;
        app.view(cadence_app::Cursor::Score(Some(lane_id), step as u32))
            .unwrap();
        app.view(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::SoundDesign,
        ))
        .unwrap();
        let tile = app
            .layout()
            .active_tile_id_for_kind(DeckKind::Pattern)
            .expect("Material Rack tile");
        app.pointer_material(cadence_app::pointer::MaterialOp::SetMaterialRackTab {
            tile,
            tab: MaterialRackTab::Patchbay,
        })
        .unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = snapshot_from_telemetry(
            &afterglow_telemetry,
            app.document().project(),
            step,
            0.35,
            &afterglow_scopes,
        );
        let fv = app.frame_view(&snap, AUDIO_STATUS);
        assert_eq!(fv.active_preset, Some(WorkspacePreset::SoundDesign));
        let material = fv
            .decks
            .iter()
            .find_map(|slot| match &slot.view {
                DeckView::Pattern(p) => p.material_rack.as_ref(),
                _ => None,
            })
            .expect("Material Rack");
        assert_eq!(material.tab, MaterialRackTab::Patchbay);
        assert!(
            material
                .patchbay
                .as_ref()
                .is_some_and(|pb| pb.nodes.len() >= 4 && pb.cables.len() >= 3),
            "Arp must include note, harmony and transform inputs"
        );
        assert!(
            fv.decks
                .iter()
                .any(|slot| matches!(&slot.view,DeckView::Rack(r) if r.name=="Glass Arp")),
            "Arp lane must play the Glass Arp sound rack"
        );
        capture("20-sound-design.png", &fv, &dark);
    }

    // Confirm all 20 rendered screenshots are unique frames.
    assert_eq!(rendered.len(), 20);
    for (i, (name_a, px_a)) in rendered.iter().enumerate() {
        for (name_b, px_b) in &rendered[i + 1..] {
            assert!(
                px_a != px_b,
                "{name_a} and {name_b} must produce distinct rendered frames"
            );
        }
    }
    // No scene may replace a guide image until all projections and renders pass.
    if write_pngs {
        let directory = repo_root().join("docs/screenshots");
        for (filename, pixels) in rendered {
            let path = directory.join(filename);
            save_rgba8_png(&path, SHOT_W, SHOT_H, &pixels)
                .unwrap_or_else(|e| panic!("failed to write {}: {e:#}", path.display()));
        }
    }
}
