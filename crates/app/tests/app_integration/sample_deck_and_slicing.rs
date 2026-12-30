//! End-to-end integration tests for the dedicated Sample / Waveform deck (`gw`),
//! RIFF `cue `/`labl` roundtrip read & lossless write-back, transient/grid slicing,
//! active-slice region audition, and atomic Slice-to-Rack-Kit conversion.

use cadence_app::layout::DeckKind;
use cadence_app::view::DeckView;
use cadence_app::workflow::SoundChoice;
use cadence_app::{Action, App, RackTab, SampleToolbarField};
use cadence_core::material::Project;
use cadence_core::mixer::RackRole;
use cadence_core::rack::{ModuleKind, RackTemplate, SampleLoopMode};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::{
    load_sample_file, write_wav_with_metadata, SampleLibrary, SampleMetadata, SampleSlice,
};
use cadence_core::wav::WavFormat;
use std::path::Path;

/// Synthesize a crisp 4-hit stereo percussive loop (`Kick`, `Hat`, `Snare`, `Perc`) at 44.1 kHz
/// with sharp transients and silent gaps between hits, optionally embedding RIFF cue/labl chunks.
fn write_four_hit_break_wav(
    path: &Path,
    sample_rate: u32,
    with_cues: bool,
) -> (Vec<f32>, Vec<f32>) {
    let frames = sample_rate as usize * 2; // 2.0 seconds = 1 bar at 120 BPM
    let mut left = vec![0.0f32; frames];
    let mut right = vec![0.0f32; frames];
    let hit_starts = [0usize, frames / 4, frames / 2, (frames * 3) / 4];
    let freqs = [62.0f32, 3_400.0, 210.0, 880.0];

    for (hit_i, &start) in hit_starts.iter().enumerate() {
        let dur = (sample_rate as usize / 6).min(frames - start);
        let base_f = freqs[hit_i];
        for i in 0..dur {
            let t = i as f32 / sample_rate as f32;
            let env = (-t * 28.0).exp();
            let pitch = if hit_i == 0 {
                base_f * (1.0 + 2.5 * (-t * 45.0).exp())
            } else {
                base_f
            };
            let phase = std::f32::consts::TAU * pitch * t;
            let sig = if hit_i == 1 || hit_i == 2 {
                // Deterministic pseudo-noise burst + tone for crisp HF transient flux
                let n =
                    ((i.wrapping_mul(1103515245).wrapping_add(12345) >> 16) as f32 / 32768.0) - 1.0;
                (phase.sin() * 0.45 + n * 0.55) * env * 0.85
            } else {
                phase.sin() * env * 0.85
            };
            left[start + i] = sig;
            right[start + i] = sig * if hit_i % 2 == 0 { 0.92 } else { 1.0 };
        }
    }

    let meta = if with_cues {
        SampleMetadata {
            root_midi: 60,
            has_root: true,
            loop_mode: SampleLoopMode::Off,
            slices: vec![
                SampleSlice::new(hit_starts[0], Some("Kick".into())),
                SampleSlice::new(hit_starts[1], Some("Hat".into())),
                SampleSlice::new(hit_starts[2], Some("Snare".into())),
                SampleSlice::new(hit_starts[3], Some("Perc".into())),
            ],
            ..SampleMetadata::default()
        }
    } else {
        SampleMetadata::default()
    };

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    write_wav_with_metadata(
        path,
        &left,
        Some(&right),
        sample_rate,
        WavFormat::Pcm16 { dither: false },
        &meta,
    )
    .unwrap();
    (left, right)
}

fn app_with_temp_sampler(wav_name: &str, with_cues: bool) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("project.json");
    let wav_path = dir.path().join("samples").join(wav_name);
    write_four_hit_break_wav(&wav_path, 44_100, with_cues);

    let lib = SampleLibrary::from_roots_only(&[dir.path().join("samples")], Some(&save_path));
    let mut app = App::with_host_io(
        Project::demo(),
        cadence_core::mixer::LiveFlags::default(),
        save_path,
        lib,
        crate::common::test_os_host_io(),
    )
    .unwrap();
    app.apply(Action::CreateRack {
        name: "Break".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: Some(format!("samples/{wav_name}")),
            label: None,
        }),
    })
    .unwrap();
    assert!(app.ready(), "synthetic sampler must load cleanly");
    (dir, app)
}

fn find_sample_view(app: &App) -> cadence_app::view::SampleDeckView {
    let fv = app.frame_view(&AudioSnapshot::default(), "Test");
    fv.decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Sample(sv) => Some(sv),
            _ => None,
        })
        .expect("expected SampleDeckView in FrameView")
}

#[test]
fn riff_cue_slices_import_into_sampler_and_normal_nav_never_mutates() {
    let (_dir, mut app) = app_with_temp_sampler("break_cues.wav", true);

    // Open Sample Deck via `G → 5` (or `5` directly when Sampler is active)
    app.press_keys(["g", "5"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Sample));

    let sv = find_sample_view(&app);
    assert!(sv.loaded);
    assert!(sv.is_wav_file);
    assert!(sv.has_riff_cues);
    assert!(!sv.riff_sync_dirty, "unmodified RIFF cues must match disk");
    assert_eq!(sv.slices.len(), 4);
    assert_eq!(sv.slices[0].label.as_deref(), Some("Kick"));
    assert_eq!(sv.slices[1].label.as_deref(), Some("Hat"));
    assert_eq!(sv.slices[2].label.as_deref(), Some("Snare"));
    assert_eq!(sv.slices[3].label.as_deref(), Some("Perc"));
    assert_eq!(sv.slices[0].midi_note, Some(36));
    assert_eq!(sv.slices[3].midi_note, Some(39));

    // Non-mutating pointer scroll, zoom, fit (`F`), and slice selection MUST NEVER mutate project!
    let before = app.project().clone();
    let rev = app.revision();
    app.apply_pointer_op(cadence_app::pointer::ViewportOp::ZoomDeckHorizontal {
        anchor: None,
        deck: DeckKind::Sample,
        factor: 2.0,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::ViewportOp::ScrollDeck {
        deck: DeckKind::Sample,
        delta_x: 1.0,
        delta_y: 0.0,
    })
    .unwrap();
    app.press_keys(["f"]).unwrap();
    assert_eq!(app.project(), &before);
    assert_eq!(app.revision(), rev);

    // Select slice 3 (`Snare`) via pointer and audition active slice (`a` / `A`)!
    app.apply_pointer_op(
        crate::common::focused_source(&app)
            .sample(cadence_app::pointer::SampleOp::SelectSampleSlice { index: 2 }),
    )
    .unwrap();
    let sv2 = find_sample_view(&app);
    assert_eq!(sv2.active_slice_idx, Some(2));
    let audition = app.press_keys(["a"]).unwrap().pop().unwrap();
    let preview = audition
        .audition
        .as_ref()
        .and_then(|c| c.sample_preview())
        .expect("a on Sample deck must emit SamplePreview");
    assert_eq!(preview.sample_start, sv2.slices[2].frame);
    assert_eq!(preview.sample_end, sv2.slices[2].end_frame);
    assert!(preview.anti_alias);

    // An audition reads the recording the way the sampler is set to.
    app.apply(Action::SetParam {
        address: cadence_core::params::ParamRef::Module {
            rack: sv2.rack_id,
            zone: sv2.zone_id,
            module: sv2.module_id,
            param: cadence_core::rack::ModuleParam::AntiAlias,
        },
        value: 0.0,
    })
    .unwrap();
    app.press_keys(["a"]).unwrap();
    let audition = app.press_keys(["a"]).unwrap().pop().unwrap();
    let preview = audition.audition.as_ref().and_then(|c| c.sample_preview());
    assert!(!preview.expect("the second press plays again").anti_alias);

    // Also verify `Q → f → v` (Open Sample Deck) from Sound Rack jumps straight into Sample Deck!
    app.press_keys(["3"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Rack));
    app.press_keys(["q", "f", "v"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Sample));
}

#[test]
fn removing_and_restoring_a_cue_cannot_retarget_its_open_rename_prompt() {
    let (_dir, mut app) = app_with_temp_sampler("cues.wav", true);
    app.press_keys(["g", "5", "r"]).unwrap();
    assert!(app.is_value_input());
    let view = find_sample_view(&app);
    app.apply(Action::SetSamplerSlices {
        rack: view.rack_id,
        zone: view.zone_id,
        module: view.module_id,
        slices: view
            .slices
            .iter()
            .map(|cue| SampleSlice::new(cue.frame + 10, cue.label.clone()))
            .collect(),
    })
    .unwrap();
    assert!(app.value_input_view().unwrap().error.is_some());
    app.apply(Action::Undo).unwrap();
    let before = app.project().clone();
    let revision = app.revision();
    app.press_keys([
        cadence_app::KeyStep::text("Changed"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.value_input_view().unwrap().error.is_some());
    assert_eq!(app.project(), &before);
    assert_eq!(app.revision(), revision);
    app.press_keys(["Esc"]).unwrap();
    assert!(!app.is_value_input());
}

#[test]
fn sample_toolbar_prompts_cannot_move_to_an_identical_pinned_twin() {
    use cadence_app::layout::SplitAxis;
    use cadence_app::pointer::{SampleOp, WorkspaceOp};
    for field in [
        SampleToolbarField::Sensitivity,
        SampleToolbarField::LoopXfade,
    ] {
        let (_dir, mut app) = app_with_temp_sampler("twins.wav", true);
        app.press_keys(["g", "5"]).unwrap();
        let first = app.layout().focus();
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(first))
            .unwrap();
        app.apply_pointer_op(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Sample),
        })
        .unwrap();
        let source = app
            .frame_view(&AudioSnapshot::default(), "test")
            .focused_lens_source()
            .unwrap();
        let entry = SampleOp::OpenSampleToolbarValueInput {
            field_idx: field.index(),
        };
        app.apply_pointer_op(source.sample(entry.clone())).unwrap();
        app.press_keys([cadence_app::KeyStep::text("35")]).unwrap();
        assert!(app.value_input_view().unwrap().live_preview.is_some());
        app.apply_pointer_op(WorkspaceOp::FocusTile(first)).unwrap();
        let revision = app.revision();
        let prior = app.sample_ui().sensitivity();
        app.press_keys(["Enter"]).unwrap();
        assert!(app.value_input_view().unwrap().error.is_some());
        assert_eq!(app.revision(), revision);
        assert_eq!(app.sample_ui().sensitivity(), prior);
        app.press_keys(["Esc"]).unwrap();
        let source = app
            .frame_view(&AudioSnapshot::default(), "test")
            .focused_lens_source()
            .unwrap();
        app.apply_pointer_op(source.sample(entry)).unwrap();
        app.press_keys([
            cadence_app::KeyStep::text("35"),
            cadence_app::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert!(!app.is_value_input());
        if field == SampleToolbarField::Sensitivity {
            assert!((app.sample_ui().sensitivity() - 0.35).abs() < 1e-6);
        } else {
            assert_eq!(find_sample_view(&app).loop_xfade_ms, 35.0);
        }
    }
}

#[test]
fn crop_loop_transient_grid_split_nudge_and_lossless_riff_writeback() {
    let (dir, mut app) = app_with_temp_sampler("break_raw.wav", false);
    let wav_path = dir.path().join("samples/break_raw.wav");
    let before_loaded = load_sample_file(&wav_path, None).unwrap();
    assert!(before_loaded.meta.slices.is_empty());

    app.press_keys(["g", "5"]).unwrap();
    let sv0 = find_sample_view(&app);
    assert!(sv0.slices.is_empty());

    // 1. Transient auto-slice (`Q → t`) detects the 4 hits on the synthetic percussive break in modeless Studio!
    app.press_keys(["q", "t"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    let sv_auto = find_sample_view(&app);
    assert!(
        sv_auto.slices.len() >= 3 && sv_auto.slices.len() <= 8,
        "expected ~4 transient slices on 4-hit break, got {}",
        sv_auto.slices.len()
    );
    assert!(
        sv_auto.riff_sync_dirty,
        "modifying slices must flag RIFF metadata as unsaved"
    );

    // 2. Grid slice (`Q → g`, default 8 divisions) and clear (`Shift+X`) + manual split (`c`)
    app.press_keys(["q", "g"]).unwrap();
    assert_eq!(find_sample_view(&app).slices.len(), 8);

    app.press_keys(["X"]).unwrap();
    assert!(find_sample_view(&app).slices.is_empty());

    // Position waveform cursor in middle via pointer, then press `c` — creates 2 regions
    app.apply_pointer_op(
        crate::common::focused_source(&app)
            .sample(cadence_app::pointer::SampleOp::SetSampleCursor { frame: 44_100 }),
    )
    .unwrap();
    app.press_keys(["c"]).unwrap();
    let sv_split = find_sample_view(&app);
    assert_eq!(sv_split.slices.len(), 2);

    // Rename active slice via `r` -> ValueInput in Studio
    app.press_keys([
        cadence_app::KeyStep::text("rDrop"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        find_sample_view(&app).slices[1].label.as_deref(),
        Some("Drop")
    );

    // Drag slice marker directly via always-live cadence_app::pointer::SampleOp::MoveSampleSlice
    let before_frame = find_sample_view(&app).slices[1].frame;
    app.apply_pointer_op(crate::common::focused_source(&app).sample(
        cadence_app::pointer::SampleOp::MoveSampleSlice {
            index: 1,
            frame: before_frame + 512,
        },
    ))
    .unwrap();
    let after_frame = find_sample_view(&app).slices[1].frame;
    assert!(
        after_frame > before_frame,
        "MoveSampleSlice must move slice marker right"
    );

    // Drag crop and loop flags directly (SetSampleLoop auto-enables Forward loop) + step LoopMode knob/switch
    app.apply_pointer_op(crate::common::focused_source(&app).sample(
        cadence_app::pointer::SampleOp::SetSampleCrop {
            start: Some(2_048),
            end: None,
        },
    ))
    .unwrap();
    assert!(find_sample_view(&app).sample_start > 0);
    app.apply_pointer_op(crate::common::focused_source(&app).sample(
        cadence_app::pointer::SampleOp::SetSampleLoop {
            start: Some(4_096),
            end: None,
        },
    ))
    .unwrap();
    assert_eq!(find_sample_view(&app).loop_mode, SampleLoopMode::Forward);
    let rack_id = app.selected_voice_rack_id().unwrap();
    app.apply_pointer_op(cadence_app::pointer::DragOp::SetParamNormalized {
        address: cadence_core::params::ParamRef::Module {
            rack: rack_id,
            zone: 1,
            module: 1,
            param: cadence_core::rack::ModuleParam::LoopMode,
        },
        norm: 1.0,
    })
    .unwrap();
    assert_eq!(find_sample_view(&app).loop_mode, SampleLoopMode::PingPong);

    // Toolbar parameter controls: SnapZero switch + Sensitivity rotary knob via cadence_app::pointer::SampleOp::NudgeSampleToolbar
    assert!(app.sample_ui().snap_zero());
    let snap_idx = SampleToolbarField::ALL
        .iter()
        .position(|&f| f == SampleToolbarField::SnapZero)
        .unwrap();
    app.apply_pointer_op(crate::common::focused_source(&app).sample(
        cadence_app::pointer::SampleOp::NudgeSampleToolbar {
            field_idx: snap_idx,
            delta: 1,
        },
    ))
    .unwrap();
    assert!(!app.sample_ui().snap_zero());
    let sens_idx = SampleToolbarField::ALL
        .iter()
        .position(|&f| f == SampleToolbarField::Sensitivity)
        .unwrap();
    app.apply_pointer_op(crate::common::focused_source(&app).sample(
        cadence_app::pointer::SampleOp::NudgeSampleToolbar {
            field_idx: sens_idx,
            delta: 1,
        },
    ))
    .unwrap();
    assert_eq!(
        app.sample_ui().toolbar_field(),
        SampleToolbarField::Sensitivity
    );
    assert!((app.sample_ui().sensitivity() - 0.60).abs() < 1e-4);

    // 3. Explicit lossless RIFF WAV write-back (`Q → f → w`)!
    let pre_write_view = find_sample_view(&app);
    assert!(pre_write_view.riff_sync_dirty);
    app.press_keys(["q", "f", "w"]).unwrap();

    let post_write_view = find_sample_view(&app);
    assert!(
        !post_write_view.riff_sync_dirty,
        "after W write-back, disk RIFF metadata must match module"
    );
    assert!(post_write_view.has_riff_cues);

    // Independently reload the WAV from disk and verify exact PCM preservation + RIFF chunks!
    let reloaded = load_sample_file(&wav_path, None).unwrap();
    assert_eq!(reloaded.frames, before_loaded.frames);
    assert_eq!(reloaded.left, before_loaded.left);
    assert_eq!(reloaded.right, before_loaded.right);
    assert_eq!(reloaded.meta.loop_mode, SampleLoopMode::PingPong);
    assert_eq!(reloaded.meta.slices.len(), 2);
    assert_eq!(reloaded.meta.slices[1].label.as_deref(), Some("Drop"));
}

#[test]
fn slice_to_rack_kit_creates_chromatic_kit_node_and_undoes_atomically() {
    let (_dir, mut app) = app_with_temp_sampler("kit_break.wav", true);
    let rack_count_before = app.project().voice_racks().count();
    let node_count_before = app.project().nodes.len();
    let lane_count_before = app.project().lanes.len();
    let snapshot_before = app.project().clone();

    // Open Sample Deck -> `Q → f → e` opens Slice-to-Kit picker -> `1` creates New Kit + Slice Node!
    app.press_keys([cadence_app::KeyStep::text("g5qfe1")])
        .unwrap();

    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Rack));
    assert_eq!(app.rack_ui().tab, RackTab::Zones);
    assert_eq!(app.project().voice_racks().count(), rack_count_before + 1);
    assert_eq!(app.project().nodes.len(), node_count_before + 1);
    assert_eq!(app.project().lanes.len(), lane_count_before + 1);

    let kit = app.project().voice_racks().last().unwrap();
    let kit_patch = kit.voice_patch().unwrap();
    assert_eq!(kit_patch.zones.len(), 4);
    assert_eq!(kit_patch.zones[0].name, "Kick");
    assert_eq!(kit_patch.zones[0].low_midi, 36);
    assert_eq!(kit_patch.zones[0].high_midi, 36);
    assert_eq!(kit_patch.zones[0].choke_group, Some(1));
    assert_eq!(kit_patch.zones[2].name, "Snare");
    assert_eq!(kit_patch.zones[2].low_midi, 38);
    if let ModuleKind::Sampler(smp) = &kit_patch.zones[2].modules[0].kind {
        assert_eq!(smp.sample_start, 44_100);
        assert_eq!(smp.sample_end, 66_150);
    } else {
        panic!("expected Sampler module in sliced kit zone");
    }

    // Verify all 4 kit zones have their samples loaded and ready!
    assert!(app.ready());

    // Verify the generated sequential slice node has 4 active notes!
    let node = app.project().nodes.last().unwrap();
    match &node.body {
        cadence_core::material::NodeBody::Notes { events, .. } => {
            assert_eq!(events.len(), 4);
        }
        other => panic!("expected Notes node, got {other:?}"),
    }

    // Single `u` (Undo) cleanly reverts the ENTIRE Slice-to-Kit + Node + Lane + Placement transaction!
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &snapshot_before);

    // Typed SliceToRackKit replacing the existing Sampler rack without creating a node.
    let target_rack = app.project().voice_racks().last().unwrap().id;
    let zone_id = app.voice_patch(target_rack).unwrap().zones[0].id;
    let mod_id = app.voice_patch(target_rack).unwrap().zones[0].modules[0].id;
    let mut slices: Vec<SampleSlice> = (0..4)
        .map(|i| SampleSlice {
            frame: i * 22_050,
            label: None,
        })
        .collect();
    slices[0].label = Some("Boom".into());
    app.apply(Action::SetSamplerSlices {
        rack: target_rack,
        zone: zone_id,
        module: mod_id,
        slices,
    })
    .unwrap();
    app.apply(Action::SliceToRackKit {
        rack: target_rack,
        zone: zone_id,
        module: mod_id,
        replace_existing: true,
        create_node: false,
        choke_group: Some(1),
        kit_name: None,
    })
    .unwrap();
    assert_eq!(
        app.project().voice_racks().count(),
        rack_count_before,
        "replace must not add a new voice rack"
    );
    let replaced = app.project().voice_racks().last().unwrap();
    let replaced_patch = replaced.voice_patch().unwrap();
    assert_eq!(replaced_patch.zones.len(), 4);
    assert_eq!(replaced_patch.zones[0].name, "Boom");
}

#[test]
fn a_sample_reversed_twice_is_the_recording_again() {
    use cadence_app::{HostIo, MemoryHostIo};
    use cadence_core::sampler::encode_wav_with_metadata_bytes;
    use std::sync::Arc;
    let audio: Vec<f32> = (0..4_800)
        .map(|i| 1.8 * (i as f32 * 0.037).sin() * (i as f32 / 4_800.0))
        .collect();
    for (format, rate) in [
        (WavFormat::Pcm16 { dither: false }, 48_000),
        (WavFormat::Pcm24, 48_000),
        (WavFormat::Float32, 48_000),
        (WavFormat::Pcm16 { dither: false }, 6_000),
    ] {
        let io = Arc::new(MemoryHostIo::new("/set"));
        let recording =
            encode_wav_with_metadata_bytes(&audio, None, rate, format, &SampleMetadata::default());
        io.insert_file("/set/samples/source.wav", recording.unwrap());
        let mut app = App::new_with_host_io(
            Project::demo(),
            "/set/project.json".into(),
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();
        app.apply(Action::CreateRack {
            name: "Edited".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Sampler {
                path: Some("samples/source.wav".into()),
                label: None,
            }),
        })
        .unwrap();
        let heard = |app: &App| app.sample_bank()[0].1.left.clone();
        let original = heard(&app);
        app.press_keys(["g", "5", "q", "e", "3"]).unwrap();
        assert!(heard(&app) != original);
        app.press_keys(["q", "e", "3"]).unwrap();
        assert!(heard(&app) == original, "{format:?} lost something");
        assert_eq!(app.sample_bank()[0].1.sample_rate, rate);
    }
}

#[test]
fn offline_sample_ops_trim_normalize_reverse_fade_write_portable_wavs_and_undo_cleanly() {
    use cadence_app::{HostIo, MemoryHostIo};
    use cadence_core::dsp::{db_to_lin, DEFAULT_NORMALIZE_TARGET_DBFS};
    use cadence_core::sampler::encode_wav_with_metadata_bytes;
    use cadence_core::wav::WavFormat;
    use std::path::PathBuf;
    use std::sync::Arc;

    let io = Arc::new(MemoryHostIo::new("/virtual/sample-ops"));
    let sr = 44_100u32;
    let frames = sr as usize; // 1.0s
    let mut left = vec![0.0_f32; frames];
    let mut right = vec![0.0_f32; frames];
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        // Distinct asymmetric amplitude ramp so Reverse, Trim, Normalize, and Fade are unmistakable.
        let env = 0.08 + 0.17 * (i as f32 / frames as f32);
        let wave = (std::f32::consts::TAU * 220.0 * t).sin();
        left[i] = wave * env;
        right[i] = wave * env * 0.85;
    }
    let meta = SampleMetadata {
        root_midi: 60,
        has_root: true,
        loop_mode: SampleLoopMode::Forward,
        loop_start: frames / 4,
        loop_end: (frames * 3) / 4,
        slices: vec![
            SampleSlice::new(0, Some("Kick".into())),
            SampleSlice::new(frames / 3, Some("Hat".into())),
            SampleSlice::new((frames * 2) / 3, Some("Snare".into())),
        ],
        ..SampleMetadata::default()
    };
    let wav_bytes = encode_wav_with_metadata_bytes(
        &left,
        Some(&right),
        sr,
        WavFormat::Pcm16 { dither: false },
        &meta,
    )
    .unwrap();
    let src_abs = Path::new("/virtual/sample-ops/samples/source.wav");
    io.insert_file(src_abs, wav_bytes);

    let mut app = App::new_with_host_io(
        Project::demo(),
        PathBuf::from("/virtual/sample-ops/project.json"),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    app.apply(Action::CreateRack {
        name: "EditTrack".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: Some("samples/source.wav".into()),
            label: None,
        }),
    })
    .unwrap();
    app.press_keys(["g", "5"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Sample));
    let before_proj = app.project().clone();

    let sampler_of = |app: &App| -> cadence_core::rack::SamplerModule {
        let rack = app
            .project()
            .voice_racks()
            .find(|r| r.name == "EditTrack")
            .unwrap();
        match &rack.voice_patch().unwrap().zones[0].modules[0].kind {
            ModuleKind::Sampler(s) => s.clone(),
            _ => panic!("expected Sampler"),
        }
    };

    // 1. Normalize via `Q → e → 1` writes new portable WAV at -0.5 dBFS and undoes cleanly!
    app.press_keys(["q", "e", "1"]).unwrap();
    let norm_smp = sampler_of(&app);
    let norm_rel = norm_smp.path.as_deref().unwrap();
    assert!(norm_rel.starts_with("samples/source-norm"));
    assert!(io
        .read_file(Path::new("/virtual/sample-ops").join(norm_rel))
        .is_some());
    let norm_data = app.sample_bank().into_iter().next().unwrap().1;
    let norm_peak = norm_data
        .left
        .iter()
        .chain(norm_data.right.as_ref().unwrap().iter())
        .fold(0.0_f32, |a, &s| a.max(s.abs()));
    assert!(
        (norm_peak - db_to_lin(DEFAULT_NORMALIZE_TARGET_DBFS)).abs() < 0.01,
        "normalized peak {norm_peak} should match -0.5 dBFS"
    );
    assert_eq!(norm_smp.slices.len(), 3);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &before_proj);

    // 2. Reverse via `Q → e → 3` reverses audio AND labeled slice regions!
    app.press_keys(["q", "e", "3"]).unwrap();
    let rev_smp = sampler_of(&app);
    let rev_rel = rev_smp.path.as_deref().unwrap();
    assert!(rev_rel.starts_with("samples/source-rev"));
    assert_eq!(rev_smp.slices.len(), 3);
    assert_eq!(rev_smp.slices[0].label.as_deref(), Some("Snare"));
    assert_eq!(rev_smp.slices[1].label.as_deref(), Some("Hat"));
    assert_eq!(rev_smp.slices[2].label.as_deref(), Some("Kick"));
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &before_proj);

    // 3. Crop middle `[frames/4 .. frames*3/4]` and Trim via `T` shortcut:
    //    writes trimmed WAV, resets crop to full (0..0), remaps interior slice ("Hat") to frame ~frames/12!
    let rack_id = app
        .project()
        .voice_racks()
        .find(|r| r.name == "EditTrack")
        .unwrap()
        .id;
    app.apply(Action::SetSamplerRegion {
        rack: rack_id,
        zone: 1,
        module: 1,
        sample_start: Some(frames / 4),
        sample_end: Some((frames * 3) / 4),
        loop_mode: None,
        loop_start: None,
        loop_end: None,
        loop_xfade_ms: None,
    })
    .unwrap();
    app.press_keys(["q", "e", "2"]).unwrap();
    let trim_smp = sampler_of(&app);
    assert!(trim_smp
        .path
        .as_deref()
        .unwrap()
        .starts_with("samples/source-trim"));
    assert_eq!(trim_smp.sample_start, 0);
    assert_eq!(trim_smp.sample_end, 0);
    assert_eq!(trim_smp.slices.len(), 2);
    assert_eq!(trim_smp.slices[0].label.as_deref(), Some("Hat"));
    assert_eq!(trim_smp.slices[0].frame, frames / 3 - frames / 4);
    assert_eq!(trim_smp.slices[1].label.as_deref(), Some("Snare"));
    assert_eq!(trim_smp.slices[1].frame, (frames * 2) / 3 - frames / 4);
    let trim_data = app
        .sample_bank()
        .into_iter()
        .find(|(_, d)| d.resolved_path.to_string_lossy().contains("source-trim"))
        .expect("trimmed sample loaded")
        .1;
    assert_eq!(trim_data.frames, frames / 2);
    assert_eq!(trim_data.meta.slices.len(), 2);
    // Two undos revert Trim then Crop back to exact original project.
    app.apply(Action::Undo).unwrap();
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &before_proj);

    // 4. Typed offline fade-in & fade-out (50ms) via Action::ProcessSample.
    app.apply(Action::ProcessSample {
        rack: rack_id,
        zone: 1,
        module: 1,
        edit: cadence_app::SampleEditOp::FadeIn {
            duration_ms: Some(50.0),
        },
    })
    .unwrap();
    let fi_smp = sampler_of(&app);
    assert!(fi_smp
        .path
        .as_deref()
        .unwrap()
        .starts_with("samples/source-fadein"));
    let fi_data = app
        .sample_bank()
        .into_iter()
        .find(|(_, d)| d.resolved_path.to_string_lossy().contains("source-fadein"))
        .unwrap()
        .1;
    assert!(fi_data.left[0].abs() < 1e-4, "fade-in must start at 0.0");
    let mid_peak = fi_data.left[frames / 2 - 100..frames / 2 + 100]
        .iter()
        .fold(0.0_f32, |a, &s| a.max(s.abs()));
    assert!(mid_peak > 0.10, "fade-in must leave interior audio intact");

    app.apply(Action::ProcessSample {
        rack: rack_id,
        zone: 1,
        module: 1,
        edit: cadence_app::SampleEditOp::FadeOut {
            duration_ms: Some(50.0),
        },
    })
    .unwrap();
    let fo_data = app
        .sample_bank()
        .into_iter()
        .find(|(_, d)| d.resolved_path.to_string_lossy().contains("fadeout"))
        .unwrap()
        .1;
    assert!(
        fo_data.left[frames - 1].abs() < 1e-4,
        "fade-out must end at 0.0"
    );
    assert!(!src_abs.exists(), "MemoryHostIo must never touch real disk");
}

#[test]
fn sample_deck_live_recording_monitor_targets_active_zone_and_lands_back_in_sample_deck() {
    use cadence_app::{
        BounceTarget, CompletedRecording, HostIo, MemoryHostIo, RecordingHostCommand,
    };
    use cadence_core::dsp::LivePeakRecorder;
    use cadence_core::runtime::{AudioInputStatus, AudioInputTelemetry, CapturePhase};
    use cadence_core::sampler::encode_wav_with_metadata_bytes;
    use cadence_core::wav::WavFormat;
    use std::path::PathBuf;
    use std::sync::Arc;

    let io = Arc::new(MemoryHostIo::new("/virtual/rec-deck"));
    let mut app = App::new_with_host_io(
        Project::demo(),
        PathBuf::from("/virtual/rec-deck/project.json"),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    app.apply_config(cadence_core::config::UserConfig {
        audio_input_device: Some("Studio Interface".into()),
        show_output_monitor: app.monitor_visible(),
        ..app.config().clone()
    })
    .unwrap();
    app.set_config_persist_on_change(false);
    app.apply(Action::CreateRack {
        name: "VocalSlot".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    app.press_keys(["g", "5"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Sample));
    let vocal_id = app
        .project()
        .voice_racks()
        .find(|r| r.name == "VocalSlot")
        .unwrap()
        .id;

    // 1. Empty Sample Deck with running hardware input shows live input oscilloscope monitor.
    let mut snap = AudioSnapshot {
        sample_rate: 48_000,
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            sample_rate: 48_000,
            channels: 2,
            peak: [0.42, 0.38],
            peak_hold: [0.55, 0.50],
            ..AudioInputTelemetry::default()
        },
        input_waveform: (0..256).map(|i| (i as f32 * 0.12).sin() * 0.45).collect(),
        ..AudioSnapshot::default()
    };
    let fv_idle = app.frame_view(&snap, "test");
    let sv_idle = fv_idle
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Sample(s) => Some(s),
            _ => None,
        })
        .expect("SampleDeckView present");
    let mon_idle = sv_idle
        .record_monitor
        .as_ref()
        .expect("empty Sample deck with running input shows live monitor");
    assert_eq!(mon_idle.phase, CapturePhase::Idle);
    assert_eq!(mon_idle.live_scope.len(), 256);

    // 2. Pressing `T → r → r` (Record Audio) on Sample Deck targets THIS Sampler's zone and switches to Armed/Recording monitor!
    let rec_cmd = app
        .press_keys(["t", "r", "r"])
        .unwrap()
        .into_iter()
        .find_map(|o| o.recording_command);
    let req = match rec_cmd {
        Some(RecordingHostCommand::Arm { request }) => request,
        other => panic!("expected RecordingHostCommand::Arm, got {other:?}"),
    };
    assert_eq!(
        *req.target(),
        BounceTarget::ReplaceZone {
            rack: vocal_id,
            zone_id: app.voice_patch(vocal_id).unwrap().zones[0].id,
            zone_name: None,
        }
    );

    // Simulate active recording with streaming LivePeakRecorder peaks!
    snap.input.capture_phase = CapturePhase::Recording;
    snap.input.captured_frames = 48_000;
    app.observe_audio_recording(&snap);
    let mut tracker = LivePeakRecorder::new(512, 128);
    let captured_stereo: Vec<[f32; 2]> = (0..48_000)
        .map(|i| {
            let v = (std::f32::consts::TAU * 330.0 * i as f32 / 48_000.0).sin() * 0.65;
            [v, v * 0.9]
        })
        .collect();
    tracker.push_stereo(&captured_stereo);
    app.set_recording_preview_peaks(tracker.snapshot_peaks());

    let fv_rec = app.frame_view(&snap, "test");
    let sv_rec = fv_rec
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Sample(s) => Some(s),
            _ => None,
        })
        .unwrap();
    let mon_rec = sv_rec.record_monitor.as_ref().unwrap();
    assert_eq!(mon_rec.phase, CapturePhase::Recording);
    assert_eq!(mon_rec.captured_frames, 48_000);
    assert!(!mon_rec.recording_peaks.is_empty());

    // 3. Finalizing recording lands the new WAV directly back onto DeckKind::Sample ready to slice!
    let left: Vec<f32> = captured_stereo.iter().map(|f| f[0]).collect();
    let right: Vec<f32> = captured_stereo.iter().map(|f| f[1]).collect();
    let rec_wav = encode_wav_with_metadata_bytes(
        &left,
        Some(&right),
        48_000,
        WavFormat::Pcm16 { dither: false },
        &SampleMetadata::default(),
    )
    .unwrap();
    io.insert_file(&req.output_path, rec_wav);
    let completed = CompletedRecording {
        request: req,
        frames: 48_000,
        sample_rate: 48_000,
        duration_sec: 1.0,
        peak_left_db: -3.7,
        peak_right_db: -4.6,
        full_scale_samples: 0,
        dropped_frames: 0,
        actual_start_abs_step: 0,
        actual_end_abs_step: 8,
    };
    app.complete_recording(completed).unwrap();
    assert_eq!(
        app.focused_deck_kind(),
        Some(DeckKind::Sample),
        "recording from Sample Deck must land directly back in Sample Deck"
    );

    snap.input.capture_phase = CapturePhase::Idle;
    snap.input.captured_frames = 0;
    let fv_done = app.frame_view(&snap, "test");
    let sv_done = fv_done
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Sample(s) => Some(s),
            _ => None,
        })
        .unwrap();
    assert!(sv_done.loaded);
    assert_eq!(sv_done.total_frames, 48_000);
    assert!(
        sv_done.record_monitor.is_none(),
        "loaded Sample Deck returns cleanly to waveform editor once recording finishes"
    );
}

#[test]
fn a_recording_counts_time_at_the_rate_of_its_input_not_the_output() {
    use cadence_app::DevicesTab;
    use cadence_core::runtime::{AudioInputStatus, AudioInputTelemetry, CapturePhase};
    let mut app = App::new_in_memory(Project::demo(), "recording.json".into()).unwrap();
    for (input_rate, output_rate) in [(44_100, 48_000), (48_000, 96_000), (96_000, 48_000)] {
        let snap = AudioSnapshot {
            sample_rate: output_rate,
            input: AudioInputTelemetry {
                status: AudioInputStatus::Running,
                sample_rate: input_rate,
                channels: 2,
                capture_phase: CapturePhase::Recording,
                captured_frames: u64::from(input_rate) * 10,
                ..AudioInputTelemetry::default()
            },
            ..AudioSnapshot::default()
        };
        let rates = format!("{input_rate} Hz in, {output_rate} Hz out");

        app.press_keys(["g", "5"]).unwrap();
        let frame = app.frame_view(&snap, "test");
        let badge = frame.chrome.recording_badge.as_deref();
        assert_eq!(badge, Some("● REC · 10.0s"), "{rates}");
        let sample = frame.decks.iter().find_map(|deck| match &deck.view {
            DeckView::Sample(sample) => sample.record_monitor.as_ref(),
            _ => None,
        });
        assert_eq!(sample.unwrap().elapsed_secs, 10.0, "{rates}");

        app.open_devices_tab(DevicesTab::Audio);
        let frame = app.frame_view(&snap, "test");
        let devices = frame.decks.iter().find_map(|deck| match &deck.view {
            DeckView::Midi(devices) => Some(&devices.audio.input),
            _ => None,
        });
        assert_eq!(devices.unwrap().captured_sec, 10.0, "{rates}");
    }
}
