//! Media requests can outlive edits to the patch, the destination or the capture.
use super::*;
use cadence_core::sampler::{encode_wav_with_metadata_bytes, SampleMetadata};

fn session() -> (App, Arc<MemoryHostIo>, Id) {
    let io = Arc::new(MemoryHostIo::new("/virtual/takes"));
    let mut app = App::new_with_host_io(
        Project::demo(),
        "/virtual/takes/song.json".into(),
        io.clone(),
    )
    .unwrap();
    app.apply(Action::ConfigureAudioInput {
        device: Some(Some("Studio".into())),
        mode: None,
        latency_ms: None,
        monitor: None,
    })
    .unwrap();
    let rack = app.project().voice_racks().next().unwrap().id;
    (app, io, rack)
}

fn add_pad(app: &mut App, rack: Id) -> Result<u16> {
    app.apply(Action::ZoneAdd {
        rack: Some(rack),
        name: Some("Hit".into()),
        midi: Some(36),
        sample_path: None,
    })?;
    Ok(app.active_rack_zone(rack).unwrap().id)
}

fn replacement(rack: Id, zone_id: u16) -> BounceTarget {
    BounceTarget::ReplaceZone {
        rack,
        zone_id,
        zone_name: None,
    }
}

fn bounce(app: &mut App, target: BounceTarget) -> BounceRequest {
    app.apply(Action::Bounce {
        scope: Some(BounceScope::Range {
            start_bar: 1,
            end_bar: 1,
        }),
        name: Some("Take".into()),
        create_lane: false,
        target: Some(target),
    })
    .unwrap()
    .bounce
    .unwrap()
}

fn record(app: &mut App, target: BounceTarget) -> CompletedRecording {
    let arm = app
        .apply(Action::StartAudioRecord {
            mode: Some(RecordingMode::Free),
            target: Some(target),
            place_in_arrange: Some(false),
            bars: None,
            name: Some("Take".into()),
        })
        .unwrap();
    let Some(RecordingHostCommand::Arm { request }) = arm.recording_command else {
        panic!("expected an armed input")
    };
    CompletedRecording {
        request,
        frames: 480,
        sample_rate: 48_000,
        duration_sec: 0.01,
        peak_left_db: -6.0,
        peak_right_db: -6.0,
        full_scale_samples: 0,
        dropped_frames: 0,
        actual_start_abs_step: 0,
        actual_end_abs_step: 0,
    }
}

fn write_wav(io: &MemoryHostIo, path: &Path) {
    io.insert_file(
        path,
        encode_wav_with_metadata_bytes(&[0.5; 480], None, 48_000, &SampleMetadata::default())
            .unwrap(),
    );
}

fn catalog_rows(app: &App) -> Vec<(usize, String, PathBuf)> {
    app.assets()
        .visible_samples()
        .map(|(row, entry)| (row, entry.label.clone(), entry.path.clone()))
        .collect()
}

/// A host may finish a file that the editor cannot put into the song. Each
/// attempt uses a fresh request, including the one that finally succeeds.
fn check_sample_publication<F>(
    app: &mut App,
    io: &MemoryHostIo,
    request: impl Fn(&mut App) -> (PathBuf, F),
) where
    F: FnOnce(&mut App) -> Result<Outcome>,
{
    // Keep an existing playable sample in the browser and an edit on Redo.
    let seed = bounce(app, BounceTarget::NewSampler);
    write_wav(io, &seed.output_path);
    app.complete_bounce(&seed, 0.01).unwrap();
    let song = app.project().clone();
    app.apply(Action::SetTempo { bpm: 149.0 }).unwrap();
    let edited = app.project().clone();
    app.apply(Action::Undo).unwrap();
    let rows = catalog_rows(app);
    let count = app.assets().sample_count();
    assert!(rows.iter().any(|(_, _, path)| path == &seed.output_path));
    let mut rejected = Vec::new();
    for malformed in [true, false] {
        let (path, complete) = request(app);
        if malformed {
            io.insert_file(&path, b"truncated WAV");
            assert!(io.load_sample_file(&path, None).is_err());
        } else {
            write_wav(io, &path);
            assert_eq!(io.load_sample_file(&path, None).unwrap().frames, 480);
            // The rendered file is valid, but the next live ring cannot fit.
            let next = u64::MAX - cadence_core::material::LIVE_RING_STEPS / 2;
            app.observe_transport(next - 1, next, true, false);
        }
        let bytes = io.read_file(&path).unwrap();
        let revision = app.revision();
        let dirty = app.dirty();
        let stamp = app.durable_document().stamp();
        let audio = app.audio_project().clone();
        let error = complete(app).unwrap_err();
        if !malformed {
            assert!(
                format!("{error:#}").contains("window exceeds step range"),
                "{error:#}"
            );
        }
        assert!(!app.recording().is_active());
        assert_eq!(app.assets().sample_count(), count);
        assert_eq!(catalog_rows(app), rows);
        assert_eq!(app.project(), &song);
        assert_eq!(app.audio_project(), &audio);
        assert_eq!(app.durable_document().stamp(), stamp);
        assert_eq!(app.revision(), revision);
        assert_eq!(app.dirty(), dirty);
        assert_eq!(io.read_file(&path).unwrap(), bytes);
        rejected.push((path, bytes));
        app.observe_transport(0, 0, false, false);
        app.apply(Action::Redo).unwrap();
        assert_eq!(app.project(), &edited);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &song);
    }

    let (path, complete) = request(app);
    assert!(rejected.iter().all(|(prior, _)| prior != &path));
    write_wav(io, &path);
    let revision = app.revision();
    let outcome = complete(app).unwrap();
    assert!(outcome.changed && outcome.samples_changed);
    assert_eq!(app.revision(), revision + 1);
    assert_eq!(app.assets().sample_count(), count + 1);
    assert!(app
        .assets()
        .visible_samples()
        .any(|(_, entry)| entry.path == path));
    assert!(app
        .sample_bank()
        .iter()
        .any(|(_, sample)| sample.resolved_path == path));
    for (prior, bytes) in rejected {
        assert_eq!(io.read_file(&prior).unwrap(), bytes);
        assert!(app
            .assets()
            .visible_samples()
            .all(|(_, entry)| entry.path != prior));
    }
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &song);
}

#[test]
fn bounce_publishes_a_browser_entry_only_with_its_new_sampler() {
    let (mut app, io, _) = session();
    check_sample_publication(&mut app, &io, |app| {
        let render = bounce(app, BounceTarget::NewSampler);
        (render.output_path.clone(), move |app: &mut App| {
            app.complete_bounce(&render, 0.01)
        })
    });
}

#[test]
fn recording_publishes_a_browser_entry_only_with_its_zone_edit() {
    let (mut app, io, rack) = session();
    let zone = add_pad(&mut app, rack).unwrap();
    check_sample_publication(&mut app, &io, |app| {
        let take = record(app, replacement(rack, zone));
        (take.request.output_path.clone(), move |app: &mut App| {
            app.complete_recording(take)
        })
    });
}

#[test]
fn removed_destinations_stay_retired_after_recreation_and_undo() {
    for restore in [false, true] {
        let (mut app, io, rack) = session();
        let zone = add_pad(&mut app, rack).unwrap();
        let render = bounce(&mut app, replacement(rack, zone));
        let take = record(&mut app, replacement(rack, zone));
        write_wav(&io, &render.output_path);
        write_wav(&io, &take.request.output_path);
        app.apply(Action::ZoneRemove { rack: Some(rack) }).unwrap();
        let next = add_pad(&mut app, rack).unwrap();
        assert!(next > zone);
        if restore {
            app.apply(Action::Undo).unwrap();
            app.apply(Action::Undo).unwrap();
            assert!(app.voice_patch(rack).unwrap().zone(zone).is_some());
        }
        let before = app.project().clone();
        let revision = app.revision();
        let samples = app.assets().sample_count();
        assert!(app
            .complete_bounce(&render, 0.01)
            .unwrap_err()
            .to_string()
            .contains("Target zone"));
        assert!(app
            .complete_recording(take)
            .unwrap_err()
            .to_string()
            .contains("Target zone"));
        assert_eq!(app.project(), &before);
        assert_eq!(app.revision(), revision);
        assert_eq!(app.assets().sample_count(), samples);
        assert!(!app.recording().is_active());
    }
}

#[test]
fn recording_follows_a_renamed_zone_across_reorder() {
    let (mut app, io, rack) = session();
    let zone = add_pad(&mut app, rack).unwrap();
    let take = record(&mut app, replacement(rack, zone));
    write_wav(&io, &take.request.output_path);
    app.rename_zone(rack, zone, "Accent").unwrap();
    app.reorder_rack_zone(rack, -1).unwrap();
    let before = app.project().clone();
    app.complete_recording(take).unwrap();
    let current = app.voice_patch(rack).unwrap().zone(zone).unwrap();
    assert_eq!(current.name, "Accent");
    assert!(current
        .modules
        .iter()
        .any(|m| matches!(m.kind, ModuleKind::Sampler(_))));
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &before);
}

#[test]
fn cancelled_recording_cannot_finish_an_identical_new_capture() {
    let (mut app, io, _) = session();
    let cancelled = record(&mut app, BounceTarget::NewSampler);
    app.apply(Action::CancelAudioRecord).unwrap();
    let active = record(&mut app, BounceTarget::NewSampler);
    assert_eq!(cancelled.request.output_path, active.request.output_path);
    write_wav(&io, &active.request.output_path);
    let revision = app.revision();
    assert!(app.complete_recording(cancelled).is_err());
    assert!(app.recording().owns(&active.request));
    assert_eq!(app.revision(), revision);
    app.complete_recording(active.clone()).unwrap();
    assert!(app.complete_recording(active).is_err());
    assert_eq!(app.revision(), revision + 1);
}

#[test]
fn replacing_a_patch_retires_matching_zone_numbers_in_both_directions() {
    let (mut app, _, rack) = session();
    let zone = app.voice_patch(rack).unwrap().zones[0].id;
    let old = bounce(&mut app, replacement(rack, zone));
    let mut patch = RackPatch::default_synth();
    patch.zones[0].set_name("New lead").unwrap();
    app.apply_loaded_rack_preset(rack, RackPreset::new("Lead", None, patch))
        .unwrap();
    let new = bounce(&mut app, replacement(rack, zone));
    assert!(app
        .complete_bounce(&old, 0.01)
        .unwrap_err()
        .to_string()
        .contains("replaced"));
    app.apply(Action::Undo).unwrap();
    for req in [&old, &new] {
        assert!(app
            .complete_bounce(req, 0.01)
            .unwrap_err()
            .to_string()
            .contains("replaced"));
    }
    app.apply(Action::Redo).unwrap();
    assert!(app
        .complete_bounce(&new, 0.01)
        .unwrap_err()
        .to_string()
        .contains("replaced"));
}

#[test]
fn zone_allocation_survives_branching_and_refuses_exhaustion() {
    let (mut app, _, rack) = session();
    let abandoned = add_pad(&mut app, rack).unwrap();
    app.apply(Action::Undo).unwrap();
    let fresh = add_pad(&mut app, rack).unwrap();
    assert!(fresh > abandoned);
    let mut patch = app.voice_patch(rack).unwrap().clone();
    patch.zone_mut(fresh).unwrap().id = u16::MAX;
    app.apply(Action::SetRackPatch { rack, patch }).unwrap();
    app.apply(Action::Undo).unwrap();
    let revision = app.revision();
    assert!(add_pad(&mut app, rack)
        .unwrap_err()
        .to_string()
        .contains("exhausted"));
    assert_eq!(app.revision(), revision);
    app.apply(Action::Redo).unwrap();
    assert!(app.voice_patch(rack).unwrap().zone(u16::MAX).is_some());
}

#[test]
fn an_atomic_remove_and_restore_retires_the_old_request_without_an_empty_undo_step() {
    let (mut app, _, rack) = session();
    let zone = add_pad(&mut app, rack).unwrap();
    let request = bounce(&mut app, replacement(rack, zone));
    let before = app.project().clone();
    let revision = app.revision();
    let original = app.voice_patch(rack).unwrap().clone();
    let mut reduced = original.clone();
    reduced.zones.retain(|z| z.id != zone);
    app.apply(Action::Transaction {
        edits: vec![
            Edit::UpdateRackVoice {
                id: rack,
                voice: reduced,
            },
            Edit::UpdateRackVoice {
                id: rack,
                voice: original,
            },
        ],
    })
    .unwrap();
    assert_eq!(app.project(), &before);
    assert_eq!(app.revision(), revision);
    assert!(app
        .complete_bounce(&request, 0.01)
        .unwrap_err()
        .to_string()
        .contains("replaced"));
    app.apply(Action::Undo).unwrap();
    assert!(app.voice_patch(rack).unwrap().zone(zone).is_none());
}

#[test]
fn recovery_and_undo_cannot_redirect_any_kind_of_render() {
    let (mut app, _, rack) = session();
    let zone = app.voice_patch(rack).unwrap().zones[0].id;
    let requests = [
        bounce(&mut app, BounceTarget::NewSampler),
        bounce(
            &mut app,
            BounceTarget::NewZone {
                rack,
                midi: 42,
                zone_name: None,
            },
        ),
        bounce(&mut app, replacement(rack, zone)),
    ];
    let snapshot = app.project().clone();
    app.restore_recovered_snapshot(snapshot, LiveFlags::default())
        .unwrap();
    let after_recovery = bounce(&mut app, replacement(rack, zone));
    app.apply(Action::Undo).unwrap();
    for request in requests.iter().chain([&after_recovery]) {
        assert!(app
            .complete_bounce(request, 0.01)
            .unwrap_err()
            .to_string()
            .contains("replaced"));
    }
}
