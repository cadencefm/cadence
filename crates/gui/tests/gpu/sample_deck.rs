use crate::common::{
    rack_id_named, render_checked, with_gpu, TempTestDir, DEFAULT_H, DEFAULT_W, STATUS,
};
use cadence_app::view::{DeckView, FrameView};
use cadence_app::workflow::SoundChoice;
use cadence_app::DeckKind;
use cadence_app::StudioCommand;
use cadence_core::dsp::LivePeakRecorder;
use cadence_core::material::Project;
use cadence_core::mixer::RackRole;
use cadence_core::rack::{RackTemplate, SampleLoopMode};
use cadence_core::runtime::{
    AudioInputMode, AudioInputStatus, AudioInputTelemetry, AudioSnapshot, CapturePhase,
    InputMonitorMode,
};
use cadence_core::sampler::{write_wav_with_metadata, SampleLibrary, SampleMetadata, SampleSlice};
use cadence_gui::decks::build_display_list;
use cadence_gui::hit::{HitTarget, SampleHit};
use cadence_gui::theme::Theme;
use std::path::Path;

const BREAK_SAMPLE_RATE: u32 = 44_100;
const BREAK_FRAMES: usize = BREAK_SAMPLE_RATE as usize * 2;

fn write_visual_break_wav(path: &Path) {
    let sr = BREAK_SAMPLE_RATE;
    let frames = BREAK_FRAMES;
    let mut left = vec![0.0f32; frames];
    let mut right = vec![0.0f32; frames];
    let hits = [
        (0usize, "Kick", 58.0f32, 0.92f32, false),
        (frames / 8, "Hat 1", 4200.0, 0.42, true),
        (frames / 4, "Snare", 220.0, 0.88, true),
        ((frames * 3) / 8, "Ghost", 310.0, 0.35, true),
        (frames / 2, "Kick 2", 58.0, 0.90, false),
        ((frames * 5) / 8, "Open Hat", 5100.0, 0.55, true),
        ((frames * 3) / 4, "Snare 2", 215.0, 0.86, true),
        ((frames * 7) / 8, "Perc", 780.0, 0.65, false),
    ];

    for (idx, &(start, _, freq, amp, noisy)) in hits.iter().enumerate() {
        let dur = (frames / 8).min(frames - start);
        for i in 0..dur {
            let t = i as f32 / sr as f32;
            let env = (-t * if noisy { 18.0 } else { 14.0 }).exp();
            let f = if idx == 0 || idx == 4 {
                freq * (1.0 + 2.4 * (-t * 42.0).exp())
            } else {
                freq
            };
            let osc = (std::f32::consts::TAU * f * t).sin();
            let noise =
                ((i.wrapping_mul(1664525).wrapping_add(1013904223) >> 16) as f32 / 32768.0) - 1.0;
            let sample = if noisy {
                (osc * 0.4 + noise * 0.6) * env * amp
            } else {
                osc * env * amp
            };
            left[start + i] = sample;
            right[start + i] = sample * if idx % 2 == 0 { 0.94 } else { 1.0 };
        }
    }

    let meta = SampleMetadata {
        root_midi: 60,
        has_root: true,
        loop_mode: SampleLoopMode::Forward,
        loop_start: frames / 4,
        loop_end: (frames * 3) / 4,
        slices: hits
            .iter()
            .map(|&(start, lbl, _, _, _)| SampleSlice::new(start, Some(lbl.into())))
            .collect(),
        ..SampleMetadata::default()
    };

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    write_wav_with_metadata(path, &left, Some(&right), sr, &meta).unwrap();
}

fn sample_rack(tmp: &TempTestDir) -> (cadence_app::App, u64, u16, u16) {
    let save_path = tmp.path().join("project.json");
    let wav_path = tmp.path().join("samples/funk_break_120.wav");
    write_visual_break_wav(&wav_path);

    let lib = SampleLibrary::from_roots_only(&[tmp.path().join("samples")], Some(&save_path));
    let mut app = crate::common::app_with_sample_library(Project::demo(), save_path, lib);
    app.author(cadence_app::RackOp::CreateRack {
        name: "BreakLoop".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: Some("samples/funk_break_120.wav".into()),
            label: Some("funk_break_120".into()),
        }),
    })
    .unwrap();
    assert!(app.ready());

    let break_id = rack_id_named(&app, "BreakLoop");
    let (zone_id, mod_id) = {
        let (z, _, m, _) = app
            .document()
            .project()
            .voice_patch(break_id)
            .unwrap()
            .sampler_modules()
            .next()
            .expect("BreakLoop sampler module");
        (z, m)
    };
    (app, break_id, zone_id, mod_id)
}

fn coincident_markers(tmp: &TempTestDir) -> FrameView {
    let (mut app, rack, zone, module) = sample_rack(tmp);
    app.studio(StudioCommand::GoDeck(DeckKind::Sample)).unwrap();
    app.author(cadence_app::SampleSongOp::SetSamplerRegion {
        rack,
        zone,
        module,
        sample_start: Some(0),
        sample_end: Some(BREAK_FRAMES),
        loop_mode: Some(SampleLoopMode::Forward),
        loop_start: Some(0),
        loop_end: Some(BREAK_FRAMES),
        loop_xfade_ms: None,
    })
    .unwrap();
    app.frame_view(&AudioSnapshot::default(), STATUS)
}

fn marker_themes() -> impl Iterator<Item = (f32, &'static str, Theme)> {
    [0.85, 1.0, 1.5].into_iter().flat_map(|scale| {
        [
            (scale, "dark", Theme::cadence_dark()),
            (scale, "light", Theme::studio_light()),
        ]
    })
}

#[test]
fn all_sample_handles_are_visible_and_reachable_at_shared_edges() {
    let tmp = TempTestDir::new("sample-handles");
    let mut frame = coincident_markers(&tmp);
    for (scale, _, theme) in marker_themes() {
        frame.chrome.ui_scale = scale;
        for loop_mode in [
            SampleLoopMode::Off,
            SampleLoopMode::Forward,
            SampleLoopMode::PingPong,
        ] {
            for zoomed in [false, true] {
                let view = frame
                    .decks
                    .iter_mut()
                    .find_map(|deck| match &mut deck.view {
                        DeckView::Sample(view) => Some(view),
                        _ => None,
                    })
                    .unwrap();
                view.loop_mode = loop_mode;
                view.view_end_frame = if zoomed {
                    view.slices[2].frame
                } else {
                    view.total_frames
                };
                let dl =
                    build_display_list(&frame, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &theme);
                let hits = dl.hits();
                let wave = hits
                    .find_target(HitTarget::Sample(SampleHit::WaveformCanvas))
                    .unwrap()
                    .bounds;
                let mut flags = Vec::new();
                for (marker, label, visible) in [
                    (SampleHit::SliceFlag(0), "01", true),
                    (SampleHit::SliceFlag(2), "03", true),
                    (SampleHit::CropStart, "[", true),
                    (SampleHit::CropEnd, "]", !zoomed),
                    (SampleHit::LoopStart, "{L", loop_mode != SampleLoopMode::Off),
                    (
                        SampleHit::LoopEnd,
                        "L}",
                        loop_mode != SampleLoopMode::Off && !zoomed,
                    ),
                ] {
                    let target = HitTarget::Sample(marker);
                    let flag = hits.find_target(target);
                    assert_eq!(
                        flag.is_some(),
                        visible,
                        "{marker:?} at {scale} zoom={zoomed}"
                    );
                    let Some(flag) = flag else { continue };
                    let [x, y] = flag.shape.anchor_point();
                    assert_eq!(hits.hit_test(x, y).unwrap().target, target);
                    assert!(wave.intersect(flag.bounds).h > 0.0 && flag.bounds.h < wave.h);
                    assert!(
                        dl.text_runs().any(|r| r.text.starts_with(label)
                            && !r.rect.intersect(flag.bounds).is_empty()),
                        "Missing {label} at {scale}"
                    );
                    for &previous in &flags {
                        assert!(
                            flag.bounds.intersect(previous).is_empty(),
                            "Overlapping flags at {scale}"
                        );
                    }
                    flags.push(flag.bounds);
                }
                let line = hits
                    .entries()
                    .iter()
                    .find(|e| {
                        e.target == HitTarget::Sample(SampleHit::SliceFlag(1))
                            && e.bounds.h == wave.h
                    })
                    .unwrap();
                let [x, y] = line.bounds.center();
                assert_eq!(hits.hit_test(x, y).unwrap().target, line.target);
            }
        }
    }
}

#[test]
fn gpu_renders_coincident_crop_loop_and_slice_flags() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let tmp = TempTestDir::new("sample-flags");
        let mut frame = coincident_markers(&tmp);
        for (scale, polarity, theme) in marker_themes() {
            frame.chrome.ui_scale = scale;
            let name = format!("sample-flags-{polarity}-{:.0}.png", scale * 100.);
            render_checked(gpu, &name, &frame, &theme, 0.20);
        }
    });
}

#[test]
fn gpu_renders_sample_waveform_deck_dark_light_zoomed_and_empty() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let tmp = TempTestDir::new("sample-deck");
        let (mut app, break_id, zone_id, mod_id) = sample_rack(&tmp);
        let slice2_frame = BREAK_FRAMES / 4;

        app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Sample))
            .unwrap();
        app.pointer_lens(crate::common::focused_source(&app).sample(
            cadence_app::pointer::SampleOp::SetSampleCursor {
                frame: slice2_frame,
            },
        ))
        .unwrap();
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Sample)
        );

        let snap = AudioSnapshot {
            playing: false,
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        // 1. Split-pane Dark
        let fv_split = app.frame_view(&snap, STATUS);
        let sv = fv_split
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Sample(s) => Some(s),
                _ => None,
            })
            .expect("SampleDeckView in split pane");
        assert!(sv.loaded);
        assert_eq!(sv.slices.len(), 8);
        assert!(sv.has_riff_cues);
        assert_eq!(sv.active_slice_idx, Some(2));
        assert!(!sv.peaks.is_empty());
        render_checked(gpu, "sample-01-split-dark.png", &fv_split, &dark, 0.20);

        // 2. Zoomed deck + horizontal zoom + cropped end (Dark & Light)
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.studio(cadence_app::StudioCommand::ZoomViewIn).unwrap();
        app.studio(cadence_app::StudioCommand::ZoomViewIn).unwrap();
        app.author(cadence_app::SampleSongOp::SetSamplerRegion {
            rack: break_id,
            zone: zone_id,
            module: mod_id,
            sample_start: None,
            sample_end: Some(BREAK_FRAMES - 4_000),
            loop_mode: None,
            loop_start: None,
            loop_end: None,
            loop_xfade_ms: None,
        })
        .unwrap();
        for frame in [0, slice2_frame] {
            app.pointer_lens(
                crate::common::focused_source(&app)
                    .sample(cadence_app::pointer::SampleOp::SetSampleCursor { frame }),
            )
            .unwrap();
        }
        let fv_zoomed = app.frame_view(&snap, STATUS);
        let sv_z = fv_zoomed
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Sample(s) => Some(s),
                _ => None,
            })
            .expect("zoomed SampleDeckView");
        assert!(sv_z.zoom > 1.5);
        assert!(sv_z.sample_end < sv_z.total_frames);
        let px_dark = render_checked(gpu, "sample-02-zoomed-dark.png", &fv_zoomed, &dark, 0.20);
        let px_light = render_checked(gpu, "sample-03-zoomed-light.png", &fv_zoomed, &light, 0.20);
        assert_ne!(px_dark, px_light);

        // 3. Empty Sampler state
        app.author(cadence_app::RackOp::CreateRack {
            name: "BlankSlot".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
        })
        .unwrap();
        app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Sample))
            .unwrap();
        let fv_empty = app.frame_view(&snap, STATUS);
        let sv_empty = fv_empty
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Sample(s) => Some(s),
                _ => None,
            })
            .expect("empty SampleDeckView");
        assert!(!sv_empty.loaded);
        render_checked(gpu, "sample-04-empty-dark.png", &fv_empty, &dark, 0.10);
    });
}

#[test]
fn gpu_renders_sample_deck_live_recording_monitor_and_process_menu() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let tmp = TempTestDir::new("sample-deck-rec");
        let save_path = tmp.path().join("project.json");
        let wav_path = tmp.path().join("samples/funk_break_120.wav");
        write_visual_break_wav(&wav_path);

        let lib = SampleLibrary::from_roots_only(&[tmp.path().join("samples")], Some(&save_path));
        let mut app = crate::common::app_with_sample_library(Project::demo(), save_path, lib);
        app.apply_config(cadence_core::config::UserConfig {
            audio_input_device: Some("Focusrite Scarlett 4i4".into()),
            audio_input_monitor: InputMonitorMode::Auto,
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        app.author(cadence_app::RackOp::CreateRack {
            name: "BreakLoop".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Sampler {
                path: Some("samples/funk_break_120.wav".into()),
                label: Some("funk_break_120".into()),
            }),
        })
        .unwrap();
        app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Sample))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        // 1. Armed Live Recording Monitor (oscilloscope + L/R meters)
        let arm = app
            .hardware(cadence_app::HardwareOp::ToggleAudioRecord)
            .unwrap();
        let Some(cadence_app::RecordingHostCommand::Arm { request }) = arm.recording_command else {
            panic!("expected an arm request")
        };
        app.recording_input().claim(&request).unwrap();
        let live_scope: Vec<f32> = (0..256)
            .map(|i| {
                let t = i as f32 / 256.0;
                (std::f32::consts::TAU * 3.0 * t).sin() * 0.52
                    + (std::f32::consts::TAU * 11.0 * t).sin() * 0.22
            })
            .collect();
        let mut rec_snap = AudioSnapshot {
            playing: true,
            sample_rate: 48_000,
            input: AudioInputTelemetry {
                status: AudioInputStatus::Running,
                sample_rate: 48_000,
                channels: 2,
                buffer_frames: 256,
                peak: [0.58, 0.49],
                peak_hold: [0.74, 0.66],
                clipped: false,
                digital_silence: false,
                mode: AudioInputMode::Stereo,
                monitor_mode: InputMonitorMode::Auto,
                monitoring: true,
                capture_phase: CapturePhase::Armed,
                capture_clock: None,
                capture_interrupted: false,
                capture_start_step: 16,
                capture_end_step: 48,
                captured_frames: 0,
                dropped_frames: 0,
            },
            input_waveform: live_scope,
            ..AudioSnapshot::default()
        };
        render_checked(
            gpu,
            "sample-06-armed-dark.png",
            &app.frame_view(&rec_snap, STATUS),
            &dark,
            0.15,
        );

        // 2. Active Recording Monitor (growing crimson LivePeakRecorder envelope + inset LIVE IN scope)
        rec_snap.input.capture_phase = CapturePhase::Recording;
        rec_snap.input.capture_clock =
            request
                .arm_spec
                .clock(rec_snap.input, rec_snap.health, rec_snap.sample_rate);
        rec_snap.input.captured_frames = 115_200;
        rec_snap.input.peak = [0.76, 0.68];
        rec_snap.input.peak_hold = [0.88, 0.81];
        app.observe_snapshot(&rec_snap);

        let mut tracker = LivePeakRecorder::new(512, 128);
        let synth_take: Vec<[f32; 2]> = (0..115_200)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                let beat = (t * 2.0).fract();
                let env = (-beat * 8.5).exp() * 0.82 + 0.12;
                let sig = (std::f32::consts::TAU * 140.0 * t).sin() * env;
                [sig, sig * 0.9]
            })
            .collect();
        tracker.push_stereo(&synth_take);
        app.recording_input()
            .update_peaks(&request, tracker.snapshot_peaks());

        let fv_rec = app.frame_view(&rec_snap, STATUS);
        let sv_rec = fv_rec
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Sample(s) => Some(s),
                _ => None,
            })
            .expect("SampleDeckView while recording");
        assert!(sv_rec
            .record_monitor
            .as_ref()
            .is_some_and(|m| !m.recording_peaks.is_empty()));

        let px_rec_dark = render_checked(gpu, "sample-07-recording-dark.png", &fv_rec, &dark, 0.18);
        let px_rec_light =
            render_checked(gpu, "sample-08-recording-light.png", &fv_rec, &light, 0.18);
        assert_ne!(px_rec_dark, px_rec_light);

        // 3. Process the sample from its context menu.
        app.hardware(cadence_app::HardwareOp::CancelAudioRecord)
            .unwrap();
        app.live(cadence_app::LiveOp::Stop).unwrap();
        let base_snap = AudioSnapshot {
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        app.press_keys(["q", "e"]).unwrap();
        assert_eq!(
            app.editor()
                .overlays()
                .radial()
                .unwrap()
                .active_ring()
                .unwrap()
                .title,
            "SAMPLE · PROCESS WAV"
        );
        let fv_process = app.frame_view(&base_snap, STATUS);
        assert!(fv_process.overlay.is_some());
        render_checked(gpu, "sample-05-process-dark.png", &fv_process, &dark, 0.20);
    });
}
