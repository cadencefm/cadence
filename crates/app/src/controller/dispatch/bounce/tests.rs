//! Media requests can outlive edits to the patch, the destination or the capture.
use super::*;
use cadence_core::runtime::CaptureClock;
use cadence_core::sampler::{
    encode_wav_with_metadata_bytes, RecordedWavStats, SampleMetadata, MAX_SAMPLE_FILE_BYTES,
};
use cadence_core::store::WriteMode;

const RATE: u32 = 48_000;
const FRAMES: usize = 480;

fn session() -> (App, Arc<MemoryHostIo>, Id) {
    let io = Arc::new(MemoryHostIo::new("/virtual/takes"));
    let mut app = App::new_with_host_io(
        Project::demo(),
        "/virtual/takes/song.json".into(),
        io.clone(),
    )
    .unwrap();
    app.hardware(crate::HardwareOp::ConfigureAudioInput {
        device: crate::AudioInputDeviceChoice::Named("Studio".into()),
        mode: None,
        latency_ms: None,
        monitor: None,
    })
    .unwrap();
    let rack = app.document().project().voice_racks().next().unwrap().id;
    (app, io, rack)
}

fn add_pad(app: &mut App, rack: Id) -> Result<u16> {
    app.author(crate::RackOp::ZoneAdd {
        rack: Some(rack),
        name: Some("Hit".into()),
        midi: Some(36),
        sample_path: None,
    })?;
    Ok(app
        .editor()
        .workspace()
        .active_rack_zone(app.document().project(), rack)
        .unwrap()
        .id())
}

fn replacement(rack: Id, zone_id: u16) -> BounceTarget {
    BounceTarget::ReplaceZone {
        rack,
        zone_id,
        zone_name: None,
    }
}

fn bounce(app: &mut App, target: BounceTarget) -> BounceRequest {
    app.session(crate::SessionOp::Bounce {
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

fn record(app: &mut App, target: BounceTarget) -> Arc<RecordingRequest> {
    let arm = app
        .hardware(crate::HardwareOp::StartAudioRecord(
            crate::StartRecordingOpts {
                mode: Some(RecordingMode::Free),
                target: Some(target),
                place_in_arrange: Some(false),
                bars: None,
                name: Some("Take".into()),
            },
        ))
        .unwrap();
    let Some(RecordingHostCommand::Arm { request }) = arm.recording_command else {
        panic!("expected an armed input")
    };
    app.recording_input().claim(&request).unwrap();
    request
}

fn capture() -> CapturedAudio {
    CapturedAudio {
        frames: vec![[0.5; 2]; FRAMES],
        clock: CaptureClock::new(RATE, 0).unwrap(),
        dropped_frames: 0,
        start_step: 0,
        end_step: 0,
        interrupted: false,
    }
}

fn wav_bytes() -> Vec<u8> {
    let channel = [0.5; FRAMES];
    encode_wav_with_metadata_bytes(&channel, Some(&channel), RATE, &SampleMetadata::default())
        .unwrap()
}

fn write_wav(io: &MemoryHostIo, path: &Path) {
    io.insert_file(path, wav_bytes());
}

fn publish(
    app: &mut App,
    io: &MemoryHostIo,
    ticket: &RecordingWrite,
    bytes: &[u8],
) -> Result<Outcome> {
    app.publish_recording(ticket, |audio, path| {
        io.write_atomic(path, MAX_SAMPLE_FILE_BYTES, bytes, WriteMode::CreateNew)?;
        let frames = audio.frames.len() as u64;
        Ok(RecordedWavStats {
            frames,
            sample_rate: audio.clock.sample_rate(),
            duration_sec: audio.clock.duration_seconds(frames),
            peak_left_db: -6.0,
            peak_right_db: -6.0,
            full_scale_samples: 0,
        })
    })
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
    F: FnOnce(&mut App, &MemoryHostIo, &[u8]) -> Result<Outcome>,
{
    // Keep an existing playable sample in the browser and an edit on Redo.
    let seed = bounce(app, BounceTarget::NewSampler);
    write_wav(io, &seed.output_path);
    app.complete_bounce(&seed, 0.01).unwrap();
    let song = app.document().project().clone();
    app.author(crate::ScoreEdit::SetTempo { bpm: 149.0 })
        .unwrap();
    let edited = app.document().project().clone();
    app.author(crate::HistoryStep::Undo).unwrap();
    let rows = catalog_rows(app);
    let count = app.assets().sample_count();
    assert!(rows.iter().any(|(_, _, path)| path == &seed.output_path));
    let mut rejected = Vec::new();
    for malformed in [true, false] {
        let (path, complete) = request(app);
        let bytes = if malformed {
            b"truncated WAV".to_vec()
        } else {
            // The rendered file is valid, but the next live ring cannot fit.
            let next = u64::MAX - cadence_core::material::LIVE_RING_STEPS / 2;
            app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
                absolute_step: next - 1,
                next_step: next,
                playing: true,
                pending: false,
                ..Default::default()
            });
            wav_bytes()
        };
        let revision = app.document().revision();
        let dirty = app.document().dirty();
        let stamp = app.durable_document().stamp();
        let audio = app.playback().audio_score().clone();
        let error = complete(app, io, &bytes).unwrap_err();
        if malformed {
            assert!(io.load_sample_file(&path, None).is_err());
        } else {
            assert_eq!(io.load_sample_file(&path, None).unwrap().frames, FRAMES);
            assert!(
                format!("{error:#}").contains("window exceeds step range"),
                "{error:#}"
            );
        }
        assert!(!app.recording().is_active());
        assert!(!app.recording().needs_recovery());
        assert_eq!(app.assets().sample_count(), count);
        assert_eq!(catalog_rows(app), rows);
        assert_eq!(app.document().project(), &song);
        assert_eq!(app.playback().audio_score(), &audio);
        assert_eq!(app.durable_document().stamp(), stamp);
        assert_eq!(app.document().revision(), revision);
        assert_eq!(app.document().dirty(), dirty);
        assert_eq!(io.read_file(&path).unwrap(), bytes);
        rejected.push((path, bytes));
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 0,
            next_step: 0,
            playing: false,
            pending: false,
            ..Default::default()
        });
        app.author(crate::HistoryStep::Redo).unwrap();
        assert_eq!(app.document().project(), &edited);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &song);
    }

    let (path, complete) = request(app);
    assert!(rejected.iter().all(|(prior, _)| prior != &path));
    let revision = app.document().revision();
    let outcome = complete(app, io, &wav_bytes()).unwrap();
    assert!(outcome.changed && outcome.samples_changed);
    assert_eq!(app.document().revision(), revision + 1);
    assert_eq!(app.assets().sample_count(), count + 1);
    assert!(app
        .assets()
        .visible_samples()
        .any(|(_, entry)| entry.path == path));
    assert!(app
        .assets()
        .resolved()
        .bank()
        .iter()
        .any(|(_, sample)| sample.resolved_path == path));
    for (prior, bytes) in rejected {
        assert_eq!(io.read_file(&prior).unwrap(), bytes);
        assert!(app
            .assets()
            .visible_samples()
            .all(|(_, entry)| entry.path != prior));
    }
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &song);
}

#[test]
fn bounce_publishes_a_browser_entry_only_with_its_new_sampler() {
    let (mut app, io, _) = session();
    check_sample_publication(&mut app, &io, |app| {
        let render = bounce(app, BounceTarget::NewSampler);
        (
            render.output_path.clone(),
            move |app: &mut App, io: &MemoryHostIo, bytes: &[u8]| {
                io.write_atomic(
                    &render.output_path,
                    MAX_SAMPLE_FILE_BYTES,
                    bytes,
                    WriteMode::CreateNew,
                )?;
                app.complete_bounce(&render, 0.01)
            },
        )
    });
}

#[test]
fn recording_publishes_a_browser_entry_only_with_its_zone_edit() {
    let (mut app, io, rack) = session();
    let zone = add_pad(&mut app, rack).unwrap();
    check_sample_publication(&mut app, &io, |app| {
        let take = record(app, replacement(rack, zone));
        (
            take.output_path.clone(),
            move |app: &mut App, io: &MemoryHostIo, bytes: &[u8]| {
                let ticket = app.recording_input().seal(take, capture())?;
                publish(app, io, &ticket, bytes)
            },
        )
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
        app.author(crate::RackOp::ZoneRemove { rack: Some(rack) })
            .unwrap();
        let next = add_pad(&mut app, rack).unwrap();
        assert!(next > zone);
        if restore {
            app.author(crate::HistoryStep::Undo).unwrap();
            app.author(crate::HistoryStep::Undo).unwrap();
            assert!(app
                .document()
                .project()
                .voice_patch(rack)
                .unwrap()
                .zone(zone)
                .is_some());
        }
        let before = app.document().project().clone();
        let revision = app.document().revision();
        let samples = app.assets().sample_count();
        assert!(app
            .complete_bounce(&render, 0.01)
            .unwrap_err()
            .to_string()
            .contains("Target zone"));
        let output = take.output_path.clone();
        let ticket = app.recording_input().seal(take, capture()).unwrap();
        let error = publish(&mut app, &io, &ticket, &wav_bytes()).unwrap_err();
        assert!(format!("{error:#}").contains("Target zone"), "{error:#}");
        assert_eq!(io.load_sample_file(&output, None).unwrap().frames, FRAMES);
        assert!(!app.recording().needs_recovery());
        assert_eq!(app.document().project(), &before);
        assert_eq!(app.document().revision(), revision);
        assert_eq!(app.assets().sample_count(), samples);
        assert!(!app.recording().is_active());
    }
}

#[test]
fn recording_follows_a_renamed_zone_across_reorder() {
    let (mut app, io, rack) = session();
    let zone = add_pad(&mut app, rack).unwrap();
    let take = record(&mut app, replacement(rack, zone));
    app.author(crate::RackOp::ZoneRename {
        rack: Some(rack),
        name: "Accent".into(),
    })
    .unwrap();
    app.author(crate::MaterialEdit::Edit {
        edit: crate::Edit::ReorderRackZone {
            rack,
            zone,
            target_index: 0,
        },
    })
    .unwrap();
    let before = app.document().project().clone();
    let ticket = app.recording_input().seal(take, capture()).unwrap();
    publish(&mut app, &io, &ticket, &wav_bytes()).unwrap();
    let current = app
        .document()
        .project()
        .voice_patch(rack)
        .unwrap()
        .zone(zone)
        .unwrap();
    assert_eq!(current.name(), "Accent");
    assert!(current
        .modules()
        .iter()
        .any(|m| matches!(m.kind, ModuleKind::Sampler(_))));
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &before);
}

#[test]
fn cancelled_recording_cannot_finish_an_identical_new_capture() {
    let (mut app, io, _) = session();
    let cancelled = record(&mut app, BounceTarget::NewSampler);
    app.hardware(crate::HardwareOp::CancelAudioRecord).unwrap();
    let active = record(&mut app, BounceTarget::NewSampler);
    assert_eq!(cancelled.output_path, active.output_path);
    let revision = app.document().revision();
    assert!(app.recording_input().seal(cancelled, capture()).is_err());
    assert!(app.recording().owns(&active));
    assert_eq!(app.document().revision(), revision);
    let ticket = app
        .recording_input()
        .seal(Arc::clone(&active), capture())
        .unwrap();
    publish(&mut app, &io, &ticket, &wav_bytes()).unwrap();
    assert!(app.recording_input().seal(active, capture()).is_err());
    assert!(app
        .publish_recording(&ticket, |_, _| panic!("expired ticket reached writer"))
        .is_err());
    assert_eq!(app.document().revision(), revision + 1);
}

#[test]
fn replacing_a_patch_retires_matching_zone_numbers_in_both_directions() {
    let (mut app, io, rack) = session();
    let zone = app
        .document()
        .project()
        .voice_patch(rack)
        .unwrap()
        .first_zone()
        .id();
    let old = bounce(&mut app, replacement(rack, zone));
    let mut patch = RackPatch::default_synth();
    patch
        .try_edit_zone_at(0, |z| z.set_name("New lead"))
        .unwrap();
    let path = "/virtual/takes/lead.preset.json";
    io.insert_preset(path, RackPreset::new("Lead", None, patch));
    app.author(crate::RackOp::LoadPreset {
        rack,
        preset: path.into(),
    })
    .unwrap();
    let new = bounce(&mut app, replacement(rack, zone));
    assert!(app
        .complete_bounce(&old, 0.01)
        .unwrap_err()
        .to_string()
        .contains("replaced"));
    app.author(crate::HistoryStep::Undo).unwrap();
    for req in [&old, &new] {
        assert!(app
            .complete_bounce(req, 0.01)
            .unwrap_err()
            .to_string()
            .contains("replaced"));
    }
    app.author(crate::HistoryStep::Redo).unwrap();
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
    app.author(crate::HistoryStep::Undo).unwrap();
    let fresh = add_pad(&mut app, rack).unwrap();
    assert!(fresh > abandoned);
    let mut patch = app.document().project().voice_patch(rack).unwrap().clone();
    patch.reid_zone(fresh, u16::MAX).unwrap();
    app.author(crate::RackOp::SetRackPatch { rack, patch })
        .unwrap();
    app.author(crate::HistoryStep::Undo).unwrap();
    let revision = app.document().revision();
    assert!(add_pad(&mut app, rack)
        .unwrap_err()
        .to_string()
        .contains("exhausted"));
    assert_eq!(app.document().revision(), revision);
    app.author(crate::HistoryStep::Redo).unwrap();
    assert!(app
        .document()
        .project()
        .voice_patch(rack)
        .unwrap()
        .zone(u16::MAX)
        .is_some());
}

#[test]
fn an_atomic_remove_and_restore_retires_the_old_request_without_an_empty_undo_step() {
    let (mut app, _, rack) = session();
    let zone = add_pad(&mut app, rack).unwrap();
    let request = bounce(&mut app, replacement(rack, zone));
    let before = app.document().project().clone();
    let revision = app.document().revision();
    let original = app.document().project().voice_patch(rack).unwrap().clone();
    let mut reduced = original.clone();
    reduced.remove_zone(zone).unwrap();
    app.author(crate::MaterialEdit::Transaction {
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
    assert_eq!(app.document().project(), &before);
    assert_eq!(app.document().revision(), revision);
    assert!(app
        .complete_bounce(&request, 0.01)
        .unwrap_err()
        .to_string()
        .contains("replaced"));
    app.author(crate::HistoryStep::Undo).unwrap();
    assert!(app
        .document()
        .project()
        .voice_patch(rack)
        .unwrap()
        .zone(zone)
        .is_none());
}

#[test]
fn recovery_and_undo_cannot_redirect_any_kind_of_render() {
    let (mut app, _, rack) = session();
    let zone = app
        .document()
        .project()
        .voice_patch(rack)
        .unwrap()
        .first_zone()
        .id();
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
    let snapshot = app.document().project().clone();
    app.session(crate::SessionOp::Recover {
        checkpoint: app.document().save_path().clone(),
        project: Box::new(snapshot),
        flags: LiveFlags::default(),
    })
    .unwrap();
    let after_recovery = bounce(&mut app, replacement(rack, zone));
    app.author(crate::HistoryStep::Undo).unwrap();
    for request in requests.iter().chain([&after_recovery]) {
        assert!(app
            .complete_bounce(request, 0.01)
            .unwrap_err()
            .to_string()
            .contains("replaced"));
    }
}
