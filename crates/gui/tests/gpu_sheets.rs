//! Standalone Metal/`wgpu` visual verification suite for Zero-Jitter Chrome,
//! Earned-Split Floating Stage Glass Sheets (`SinglePane` & `SplitPane`), 5-tab
//! keyboard-native `FileHub`, Factory Preset `LIVE PREVIEW`, inline Theme Swatch
//! Chips, 1-row `Sample Rate` Audio I/O diagnostics, `Song Properties`, wrapped
//! zero-ellipsis `?` Help, dirty `Confirm` with `Save & Continue [s]`, Jam HUD
//! (`Split` drum kit + inline `[key]` hints), and Radial Halo across `CadenceDark`,
//! `StudioLight`, `1440×900`, and `2560×1440`.

use cadence_app::view::prelude::SheetLayout;
use cadence_app::view::{AudioTelemetry, SheetBodyView, SheetPreviewView};
use cadence_app::{
    Action, App, AssetRootKind, ConfirmAction, KeySequence, KeyStep, MemoryHostIo, MidiSource,
    MidiTarget, MidiValueMode, SubgraphPresetEntry,
};
use cadence_core::config::ThemeId;
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    serialize_project_json, InPort, MacroSpec, NodeBody, OutPort, ParamId, ParamTarget, Project,
    ScaleSpec, SplitSpec, SubgraphPreset, WirePayload,
};
use cadence_core::rack::{FilterMode, FilterModule, SamplerModule, VcoModule, Waveform};
use cadence_core::runtime::{
    AudioDeviceInfo, AudioHealth, AudioInputStatus, AudioInputTelemetry, AudioInventory,
    AudioStreamStatus,
};
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use cadence_core::take::{Take, TakeChange, TakeEvent, TakeHeader};
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::theme::Theme;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const WIN_W: u32 = 1440;
const WIN_H: u32 = 900;
const QHD_W: u32 = 2560;
const QHD_H: u32 = 1440;

fn synth_sample(name: &str, label: &str, base_hz: f32, frames: usize) -> Arc<SampleData> {
    let sr = 48_000_u32;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let transient = (1.0 - ((i % 6_000) as f32 / 6_000.0)).powf(2.2);
        let env = (1.0 - (i as f32 / frames as f32) * 0.4).max(0.18);
        let s = (((t * base_hz * std::f32::consts::TAU).sin()
            + 0.42 * (t * base_hz * 2.0 * std::f32::consts::TAU).sin()
            + 0.20 * (t * base_hz * 0.5 * std::f32::consts::TAU).cos())
            * transient
            * env
            * 0.85)
            .clamp(-0.98, 0.98);
        left.push(s);
        right.push((s * 0.92 + 0.06 * (t * 7.0).sin()).clamp(-0.98, 0.98));
    }
    let lbox = left.into_boxed_slice();
    let rbox = right.into_boxed_slice();
    let peaks =
        compute_waveform_peaks_window(&lbox, Some(&rbox), 0, frames, PEAK_BINS).into_boxed_slice();
    let slices = (0..4)
        .map(|idx| SampleSlice {
            frame: (frames * idx) / 4,
            label: Some(format!("S{}", idx + 1)),
        })
        .collect();
    Arc::new(SampleData {
        path_label: label.into(),
        resolved_path: PathBuf::from(label),
        name: name.into(),
        sample_rate: sr,
        channels: 2,
        frames,
        left: lbox,
        right: Some(rbox),
        peaks,
        meta: SampleMetadata {
            root_midi: 60,
            has_root: true,
            loop_mode: SampleLoopMode::Forward,
            loop_start: frames / 8,
            loop_end: (frames * 7) / 8,
            slices,
            ..SampleMetadata::default()
        },
    })
}

fn build_sheets_rig() -> (App, AudioTelemetry) {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    io.set_audio_inventory(AudioInventory {
        outputs: vec![
            AudioDeviceInfo {
                name: "Studio Monitor DAC".into(),
                is_default: true,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![44_100, 48_000, 96_000],
                min_buffer_frames: Some(64),
                max_buffer_frames: Some(2048),
                channels: 2,
            },
            AudioDeviceInfo {
                name: "Headphones Bus".into(),
                is_default: false,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![48_000],
                min_buffer_frames: Some(128),
                max_buffer_frames: Some(1024),
                channels: 2,
            },
        ],
        inputs: vec![AudioDeviceInfo {
            name: "USB Audio Interface".into(),
            is_default: true,
            default_sample_rate: 48_000,
            supported_sample_rates: vec![48_000],
            min_buffer_frames: Some(64),
            max_buffer_frames: Some(1024),
            channels: 2,
        }],
        ..AudioInventory::default()
    });
    io.set_midi_ports(
        vec!["Arturia MiniLab 3 MIDI".into(), "Studio Keybed".into()],
        vec!["Arturia MiniLab 3 DAW".into()],
    );

    io.insert_sample(
        "/virtual/studio/samples/analog_kick_01.wav",
        synth_sample(
            "analog_kick_01.wav",
            "/virtual/studio/samples/analog_kick_01.wav",
            110.0,
            32_000,
        ),
    );
    io.insert_sample(
        "/virtual/studio/samples/break_128_loop.wav",
        synth_sample(
            "break_128_loop.wav",
            "/virtual/studio/samples/break_128_loop.wav",
            220.0,
            48_000,
        ),
    );
    io.insert_sample(
        "/virtual/studio/samples/rimshot_crisp.wav",
        synth_sample(
            "rimshot_crisp.wav",
            "/virtual/studio/samples/rimshot_crisp.wav",
            440.0,
            18_000,
        ),
    );

    let mut proj = Project::new("Stage Glass Session");
    proj.meta.bpm = 126.0;
    proj.meta.scale = ScaleSpec::minor(60);
    let master = proj.graph.master_bus_id().unwrap();
    let vco = proj
        .graph
        .insert_node(
            "Acid VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                ..VcoModule::default()
            }),
        )
        .unwrap();
    let filter = proj
        .graph
        .insert_node(
            "Ladder Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::AcidLowPass,
                cutoff_hz: 1_400.0,
                resonance: 0.55,
                ..FilterModule::default()
            }),
        )
        .unwrap();
    let kit_split = proj
        .graph
        .insert_node("808 Drum Kit", NodeBody::Split(SplitSpec {}))
        .unwrap();
    let sampler = proj
        .graph
        .insert_node("Kit Sampler", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();
    let macro_n = proj
        .graph
        .insert_node(
            "Filter Bloom",
            NodeBody::Macro(MacroSpec {
                value: 0.62,
                bipolar: false,
            }),
        )
        .unwrap();

    proj.graph
        .connect_wire(
            (vco, OutPort::Out),
            (filter, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (filter, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (kit_split, OutPort::Out),
            (sampler, InPort::Events),
            WirePayload::Events(cadence_core::graph::EventRoute::default()),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sampler, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Populate synthetic workspace projects, bundles, and external songs for 5-tab FileHub.
    let proj_json = serialize_project_json(&proj).expect("serialize synthetic project");
    io.insert_file("/virtual/studio/stage_glass.cadence", proj_json.clone());
    io.insert_file("/virtual/studio/midnight_pulse.cadence", proj_json.clone());
    io.insert_file("/virtual/studio/live_set.cadpkg/project.json", proj_json);
    io.insert_file(
        "/virtual/studio/live_set.cadpkg/samples/kick.wav",
        vec![0_u8; 2048],
    );
    io.insert_file(
        "/virtual/studio/live_set.cadpkg/samples/snare.wav",
        vec![0_u8; 2048],
    );
    io.insert_external_fixture("/virtual/studio/imports/acid_house_303.rbs", proj.clone());

    if let Ok(preset) = SubgraphPreset::extract(
        &proj.graph,
        "Acid Lead Stack",
        Some("Synth".into()),
        &[vco, filter].into_iter().collect(),
    ) {
        io.insert_preset(SubgraphPresetEntry {
            name: "Acid Lead Stack".into(),
            category: "Synth".into(),
            root: AssetRootKind::Factory,
            path: PathBuf::from("/virtual/studio/presets/acid_lead_stack.json"),
            preset,
        });
    }

    let take1 = Take {
        header: TakeHeader::new(&proj, 0),
        events: vec![
            TakeEvent {
                at: 8,
                label: "filter_sweep".into(),
                change: TakeChange::Param {
                    target: ParamTarget::node(filter, ParamId(1)),
                    norm: 0.72,
                },
            },
            TakeEvent {
                at: 24,
                label: "set_vamp".into(),
                change: TakeChange::SetVamp { vamp: true },
            },
            TakeEvent {
                at: 48,
                label: "macro_ride".into(),
                change: TakeChange::LiveValue {
                    target: ParamTarget::node(macro_n, MacroSpec::PARAM_VALUE),
                    value: Some(0.88),
                },
            },
        ],
        end_step: 128,
    };
    let take2 = Take {
        header: TakeHeader::new(&proj, 0),
        events: vec![TakeEvent {
            at: 16,
            label: "node_mute".into(),
            change: TakeChange::NodeMute {
                node: vco,
                muted: true,
            },
        }],
        end_step: 64,
    };
    io.insert_take(
        "/virtual/studio/takes/take-0002-live-jam.take.jsonl",
        &take1,
    );
    io.insert_take("/virtual/studio/takes/take-0001-intro.take.jsonl", &take2);

    let mut app = App::from_project(proj, io);
    app.set_project_path(Some("/virtual/studio/stage_glass.cadence".into()));
    app.commit_center(filter);
    app.config_mut().audio_sample_rate = Some(48_000);
    app.config_mut().audio_buffer_size = Some(256);
    app.config_mut().show_top_bar_cpu = true;
    app.config_mut().sample_dirs = vec!["~/Studio/Samples".into()];
    app.config_mut().preset_dirs = vec!["~/Studio/Presets".into()];
    app.config_mut().recent_projects = vec![
        PathBuf::from("/virtual/studio/stage_glass.cadence"),
        PathBuf::from("/virtual/studio/live_set.cadpkg"),
    ];
    let _ = app.apply(Action::BindMidi {
        source: MidiSource::Cc {
            channel: Some(0),
            cc: 74,
        },
        mode: MidiValueMode::Absolute,
        target: MidiTarget::param(ParamTarget::node(filter, ParamId(1))),
    });

    let scope_wave: Vec<f32> = (0..128)
        .map(|i| {
            let t = i as f32 / 128.0 * std::f32::consts::TAU * 3.0;
            (t.sin() * 0.65 + (t * 2.0).sin() * 0.2).clamp(-1.0, 1.0)
        })
        .collect();
    let telemetry = AudioTelemetry {
        playing: true,
        absolute_step: 12,
        step_fraction: 0.4,
        sample_rate: 48_000,
        master_peak: [0.76, 0.72],
        master_peak_hold: [0.88, 0.84],
        master_waveform: scope_wave,
        health: AudioHealth {
            status: AudioStreamStatus::Running,
            buffer_frames: 256,
            channels: 2,
            cpu_load: 0.14,
            ..AudioHealth::default()
        },
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            buffer_frames: 256,
            channels: 2,
            peak: [0.34, 0.31],
            peak_hold: [0.46, 0.42],
            ..AudioInputTelemetry::default()
        },
        ..AudioTelemetry::default()
    };

    (app, telemetry)
}

fn press_steps(app: &mut App, steps: &[&str]) {
    let seq = KeySequence::from_steps(steps.iter().map(|s| KeyStep::stroke(*s)))
        .expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

fn render_png_size(
    gpu: &mut HeadlessGpu,
    view: &cadence_app::view::WorkspaceView,
    theme_id: ThemeId,
    w: u32,
    h: u32,
    out_path: &Path,
) {
    let mut themed = view.clone();
    themed.theme = theme_id;
    let theme = Theme::from_id(theme_id);
    let rgba = gpu
        .render_rgba8(&themed, &theme)
        .expect("GPU render_rgba8 succeeded");
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > 0.05,
        "rendered frame {} should contain rich UI content, got ratio={ratio:.4}",
        out_path.display()
    );
    save_rgba8_png(out_path, w, h, &rgba).expect("write Metal GPU PNG");
}

fn render_png(
    gpu: &mut HeadlessGpu,
    app: &App,
    telemetry: &AudioTelemetry,
    theme_id: ThemeId,
    out_path: &Path,
) {
    let view = app.workspace_view(telemetry);
    render_png_size(gpu, &view, theme_id, WIN_W, WIN_H, out_path);
}

#[test]
fn render_all_sheets_palette_and_confirm_dark_and_light() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target/gpu_sheets_previews");
    std::fs::create_dir_all(&out_dir).expect("create preview dir");

    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("initialize headless Metal GPU");
    let (mut app, telemetry) = build_sheets_rig();
    let themes = [
        (ThemeId::CadenceDark, "dark"),
        (ThemeId::StudioLight, "light"),
    ];

    // 1. Action Palette (`SinglePane`, Spotlight-style, `"filter"` ranked #1!)
    press_steps(&mut app, &[":", "f", "i", "l", "t", "e", "r"]);
    {
        let vw = app.workspace_view(&telemetry);
        let sv = vw.sheet.as_ref().expect("Action Palette open");
        assert_eq!(sv.layout, SheetLayout::SinglePane);
        assert!(sv.tabs.is_empty());
        let SheetBodyView::FilterList {
            query_focused,
            show_audition_badge,
            items,
            ..
        } = &sv.body
        else {
            panic!("expected FilterList");
        };
        assert!(*query_focused);
        assert!(!*show_audition_badge);
        assert!(!items.is_empty());
        assert!(
            items[0].title.to_ascii_lowercase().contains("filter"),
            "expected 'filter' ranked #1 in Action Palette, got {:?}",
            items[0].title
        );
    }
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("01_action_palette_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc", "Esc"]);

    // 2. Browser Live Preview (`SplitPane`, Factory Preset + `LIVE PREVIEW` active!)
    press_steps(&mut app, &["g", "s", "Tab", "j"]);
    {
        let vw = app.workspace_view(&telemetry);
        let sv = vw.sheet.as_ref().expect("Browser open");
        assert_eq!(sv.layout, SheetLayout::SplitPane);
        assert!(
            sv.live_preview,
            "expected LIVE PREVIEW active on Factory Preset"
        );
        assert!(matches!(sv.preview, SheetPreviewView::SubgraphCard(_)));
        let SheetBodyView::FilterList {
            query_focused,
            show_audition_badge,
            ..
        } = &sv.body
        else {
            panic!("expected FilterList");
        };
        assert!(!*query_focused);
        assert!(*show_audition_badge);
    }
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("02_browser_live_preview_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 3. Settings `[1] Theme & UI` (`SinglePane` with inline Theme swatch chips, UI Scale, Font)
    for (tid, suffix) in themes {
        app.config_mut().theme = tid;
        press_steps(&mut app, &["g", ","]);
        {
            let vw = app.workspace_view(&telemetry);
            let sv = vw.sheet.as_ref().expect("Settings Theme & UI open");
            assert_eq!(sv.layout, SheetLayout::SinglePane);
            assert_eq!(sv.tabs.len(), 4);
        }
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("03_settings_theme_ui_{suffix}.png")),
        );
        press_steps(&mut app, &["Esc"]);
    }
    app.config_mut().theme = ThemeId::CadenceDark;

    // 4. Settings `[2] Audio I/O` (`SplitPane` with `AudioDiag`, zero truncated labels, 1-row `Sample Rate`)
    press_steps(&mut app, &["g", ",", "Tab", "s"]);
    {
        let vw = app.workspace_view(&telemetry);
        let sv = vw.sheet.as_ref().expect("Settings Audio I/O open");
        assert_eq!(sv.layout, SheetLayout::SplitPane);
        assert!(matches!(sv.preview, SheetPreviewView::AudioDiag(_)));
    }
    let settings_audio_view = app.workspace_view(&telemetry);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("04_settings_audio_split_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 5. `g -> P` Song Properties (`SinglePane`, hidden tab bar)
    press_steps(&mut app, &["g", "P"]);
    {
        let vw = app.workspace_view(&telemetry);
        let sv = vw.sheet.as_ref().expect("Song Properties open");
        assert_eq!(sv.layout, SheetLayout::SinglePane);
        assert!(sv.tabs.is_empty(), "Song Properties must hide tab bar");
    }
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("05_song_properties_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 6. `g -> o` 5-Tab Keyboard-Native `FileHub` (`SplitPane`)
    press_steps(&mut app, &["g", "o"]);
    {
        let vw = app.workspace_view(&telemetry);
        let sv = vw.sheet.as_ref().expect("FileHub open");
        assert_eq!(sv.layout, SheetLayout::SplitPane);
        assert_eq!(
            sv.tabs.len(),
            5,
            "FileHub must expose all 5 keyboard-native tabs"
        );
    }
    let file_hub_view = app.workspace_view(&telemetry);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("06_file_hub_5tab_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 7. `?` Categorized Help (`SinglePane`, zero-ellipsis wrapped descriptions)
    press_steps(&mut app, &["?", "j", "j"]);
    {
        let vw = app.workspace_view(&telemetry);
        let sv = vw.sheet.as_ref().expect("Help open");
        assert_eq!(sv.layout, SheetLayout::SinglePane);
        assert!(sv.tabs.is_empty());
    }
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("07_help_wrapped_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 8. Dirty-state `Confirm` modal with `Save & Continue [s]`
    app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
    assert!(app.dirty());
    let _ = app.request_destructive(ConfirmAction::Quit);
    {
        let vw = app.workspace_view(&telemetry);
        let cv = vw.confirm.as_ref().expect("Confirm modal open");
        assert!(
            cv.save_and_continue_label.is_some(),
            "dirty Confirm modal must surface Save & Continue [s]"
        );
    }
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("08_confirm_save_continue_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 9. Jam HUD (`Split` drum kit target + inline `[key]` Scale/Chord hints) + floating `status_toast` + `!CLIP`
    press_steps(&mut app, &[";"]);
    app.set_status("Saved Stage Glass Session");
    let mut jam_tel = telemetry.clone();
    jam_tel.master_clipped = true;
    jam_tel.master_peak = [1.08, 1.04];
    let mut jam_view = app.workspace_view(&jam_tel);
    jam_view.status_toast = Some("Saved stage_glass.cadence · 0 xruns".into());
    assert!(jam_view.jam_hud.is_some());
    for (tid, suffix) in themes {
        render_png_size(
            &mut gpu,
            &jam_view,
            tid,
            WIN_W,
            WIN_H,
            &out_dir.join(format!("09_jam_hud_chrome_{suffix}.png")),
        );
    }
    press_steps(&mut app, &[";"]);

    // 10. Radial Halo with `=` exact-input hint pill + composable `>` sub-ring chevron capture
    press_steps(&mut app, &["e", "="]);
    let radial_view = app.workspace_view(&telemetry);
    assert!(radial_view.radial.is_some());
    for (tid, suffix) in themes {
        render_png_size(
            &mut gpu,
            &radial_view,
            tid,
            WIN_W,
            WIN_H,
            &out_dir.join(format!("10_radial_exact_hint_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc", "Esc"]);

    press_steps(&mut app, &["g"]);
    let go_radial_view = app.workspace_view(&telemetry);
    assert!(go_radial_view.radial.is_some());
    render_png_size(
        &mut gpu,
        &go_radial_view,
        ThemeId::CadenceDark,
        WIN_W,
        WIN_H,
        &out_dir.join("13_radial_subring_chevrons_dark.png"),
    );
    press_steps(&mut app, &["Esc"]);

    // 11. 2560×1440 QHD Verification Captures (Dark FileHub + Light Audio Settings Split)
    let mut gpu_qhd = HeadlessGpu::new(QHD_W, QHD_H).expect("initialize 2560x1440 Metal GPU");
    render_png_size(
        &mut gpu_qhd,
        &file_hub_view,
        ThemeId::CadenceDark,
        QHD_W,
        QHD_H,
        &out_dir.join("11_qhd_2560x1440_file_hub_dark.png"),
    );
    render_png_size(
        &mut gpu_qhd,
        &settings_audio_view,
        ThemeId::StudioLight,
        QHD_W,
        QHD_H,
        &out_dir.join("12_qhd_2560x1440_settings_audio_light.png"),
    );
}
