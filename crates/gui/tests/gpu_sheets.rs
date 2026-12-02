//! Standalone Metal/`wgpu` visual verification suite for Floating Stage Glass Sheets,
//! Non-Ex Action Palette, Modal Filter Law, `SegmentedChoice` >3 option wrapping,
//! `gs` Browser (`AUDITION` badge + sample waveform preview), `gt` Take Journal,
//! categorized `?` Help, and dirty-state `Confirm` modal across BOTH `CadenceDark`
//! and `StudioLight` themes at 1440×900.

use cadence_app::view::{AudioTelemetry, SheetBodyView, SheetPreviewView};
use cadence_app::{
    Action, App, AssetRootKind, ConfirmAction, KeySequence, KeyStep, MemoryHostIo, MidiSource,
    MidiTarget, MidiValueMode, SubgraphPresetEntry,
};
use cadence_core::config::ThemeId;
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    InPort, MacroSpec, NodeBody, OutPort, ParamId, ParamTarget, Project, ScaleSpec, SubgraphPreset,
    WirePayload,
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
            (sampler, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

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
    app.config_mut().sample_dirs = vec!["~/Studio/Samples".into()];
    app.config_mut().preset_dirs = vec!["~/Studio/Presets".into()];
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
            cpu_load: 0.12,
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

fn render_png(
    gpu: &mut HeadlessGpu,
    app: &App,
    telemetry: &AudioTelemetry,
    theme_id: ThemeId,
    out_path: &Path,
) {
    let mut view = app.workspace_view(telemetry);
    view.theme = theme_id;
    let theme = Theme::from_id(theme_id);
    let rgba = gpu
        .render_rgba8(&view, &theme)
        .expect("GPU render_rgba8 succeeded");
    assert_eq!(rgba.len(), (WIN_W * WIN_H * 4) as usize);
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > 0.05,
        "rendered frame {} should contain rich UI content, got ratio={ratio:.4}",
        out_path.display()
    );
    save_rgba8_png(out_path, WIN_W, WIN_H, &rgba).expect("write Metal GPU PNG");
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

    // 1. Action Palette (Query-Focused, NO AUDITION badge)
    press_steps(&mut app, &[":", "Down", "Down"]);
    {
        let vw = app.workspace_view(&telemetry);
        let SheetBodyView::FilterList {
            query_focused,
            show_audition_badge,
            ..
        } = &vw.sheet.as_ref().unwrap().body
        else {
            panic!("expected FilterList");
        };
        assert!(*query_focused);
        assert!(!*show_audition_badge);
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
    press_steps(&mut app, &["Esc"]);

    // 2. `gs` Sample & Preset Browser (List-Focused + AUDITION ON badge + waveform preview card)
    press_steps(&mut app, &["g", "s", "j"]);
    {
        let vw = app.workspace_view(&telemetry);
        let SheetBodyView::FilterList {
            query_focused,
            show_audition_badge,
            ..
        } = &vw.sheet.as_ref().unwrap().body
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
            &out_dir.join(format!("02_browser_gs_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 3. `g,` Settings Audio I/O tab (`SegmentedChoice` >3 options: 7 Sample Rates + 7 Buffer Sizes)
    press_steps(&mut app, &["g", ",", "2", "b"]);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("03_settings_segmented_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 4. `gt` Take Journal (List-Focused, NO AUDITION badge + TakeJournalCard diagnostic summary)
    press_steps(&mut app, &["g", "t"]);
    {
        let vw = app.workspace_view(&telemetry);
        assert!(matches!(
            vw.sheet.as_ref().unwrap().preview,
            SheetPreviewView::TakeJournal(_)
        ));
    }
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("04_take_journal_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 5. `?` Categorized Help (List-Focused, NO AUDITION badge, All + 7 CommandCategory tabs)
    press_steps(&mut app, &["?", "j", "j"]);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("05_help_reference_{suffix}.png")),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 6. Dirty-state `Confirm` modal
    app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
    assert!(app.dirty());
    let _ = app.request_destructive(ConfirmAction::Quit);
    assert!(app.confirm().is_some());
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("06_confirm_dirty_{suffix}.png")),
        );
    }
}
