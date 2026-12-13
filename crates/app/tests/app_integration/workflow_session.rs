use crate::common::{demo_app, empty_app, hermetic_app_with_roots, write_synthetic_wav};
use cadence_app::workflow::SoundChoice;
use cadence_app::StudioCommand;
use cadence_app::{authoring::DraftField, App, PlacedSound};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::{
    material::{ContextMode, NodeBody, PhaseMode, Project, VoiceSlots},
    mixer::{RackRef, RackRole},
    music::NoteEvent,
    rack::RackTemplate,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
fn app() -> App {
    empty_app()
}
fn finish(app: &mut App) {
    for _ in 0..40 {
        if !app.bindings().authoring() {
            return;
        }
        let view = app.projection(&Default::default()).authoring().unwrap();
        assert!(
            view.error.is_none(),
            "{}: {:?}",
            view.field_label,
            view.error
        );
        app.press_keys(["Enter"]).unwrap();
    }
    panic!(
        "workflow did not finish: {:?}",
        app.projection(&Default::default()).authoring()
    );
}
fn reach(app: &mut App, field: DraftField) {
    for _ in 0..40 {
        let view = app
            .projection(&Default::default())
            .authoring()
            .expect("workflow remains open");
        assert!(view.error.is_none(), "{view:?}");
        if view.field == field {
            return;
        }
        app.press_keys(["Enter"]).unwrap();
    }
    panic!("field not reached");
}
fn wait_browser(app: &mut App) -> Vec<cadence_app::Outcome> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut outcomes = Vec::new();
    loop {
        outcomes.push(app.poll_browser_updates().unwrap());
        if !app.browser_busy() {
            return outcomes;
        }
        assert!(Instant::now() < deadline, "browser decode deadline");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn wav(path: &Path, frames: usize) {
    write_synthetic_wav(path, 8_000, frames, 220.0);
}
fn library_app(root: &Path, roots: &[PathBuf]) -> App {
    hermetic_app_with_roots(Project::empty(), root.join("project.json"), roots)
}

#[test]
fn separate_modal_workflows_reuse_material_and_build_an_explicit_placement() {
    let mut a = app();
    a.author(cadence_app::ScoreEdit::SetBars { bars: 4 })
        .unwrap();
    a.press_keys([
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("nMotif"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("i13587"),
        cadence_app::KeyStep::stroke("Esc"),
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dHarmony"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 24 })
        .unwrap();
    a.press_keys(["Enter", "-", "2", "Enter"]).unwrap();
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 32 })
        .unwrap();
    a.press_keys(["Enter", "2", "Enter"]).unwrap();
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 56 })
        .unwrap();
    a.press_keys([
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("-"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("Moving"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("l"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let moving = a.editor().workspace().selection().node().unwrap();
    let sources = a.document().project().nodes.clone();
    let revision = a.document().revision();
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("iLead"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("s/init"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(a.document().project().racks.len(), 0);
    assert_eq!(a.document().revision(), revision);
    finish(&mut a);
    assert_eq!(a.document().project().voice_racks().count(), 1);
    assert_eq!(a.document().project().racks.len(), 1);
    assert_eq!(a.document().revision(), revision + 1);
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("lMain"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    finish(&mut a);
    assert_eq!(a.document().project().lanes.len(), 1);
    assert_eq!(
        a.document().project().lanes[0].rack,
        a.document().project().racks[0].id
    );
    a.press_keys([
        "Ctrl+n", "o", "Enter", "Enter", "2", "Enter", "2", "Enter", "r", "-", "3", "Enter",
    ])
    .unwrap();
    let placement = &a.document().project().lanes[0].placements[0];
    assert_eq!(placement.node, moving);
    assert_eq!(placement.start_step, 16);
    assert_eq!(placement.length_steps, 32);
    assert_eq!(placement.phase, PhaseMode::Restart);
    assert_eq!(placement.offset_steps, -3);
    assert_eq!(a.document().project().nodes, sources);
    assert!(a.document().project().compile().is_ok());
}

#[test]
fn playable_stages_the_complete_bundle_then_commits_one_undo() {
    let mut a = app();
    let original = a.document().project().clone();
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("pNeon"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    for _ in 0..3 {
        a.press_keys(["Enter"]).unwrap();
        assert_eq!(a.document().project(), &original);
        assert_eq!(a.document().revision(), 0);
    }
    finish(&mut a);
    assert_eq!(
        (
            a.document().project().nodes.len(),
            a.document().project().voice_racks().count(),
            a.document().project().racks.len(),
            a.document().project().lanes.len()
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(a.document().project().lanes[0].placements.len(), 1);
    assert_eq!(a.document().revision(), 1);
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    assert!(matches!(
        &a.document().project().nodes[0].body,
        NodeBody::Notes {
            length_steps: 16,
            events
        } if events.is_empty()
    ));
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.document().project(), &original);
    a.press_keys(["Ctrl+Shift+Z"]).unwrap();
    assert_eq!(a.document().project().voice_racks().count(), 1);
}

#[test]
fn nested_cancel_and_overlap_rejection_leave_music_and_navigation_intact() {
    let mut a = app();
    let events: Vec<NoteEvent> = [1, 3, 5, 7, 8]
        .into_iter()
        .enumerate()
        .map(|(step, deg)| NoteEvent::degree(step as u32, deg))
        .collect();
    a.author(cadence_app::ScoreEdit::PlacedLane {
        name: "Existing".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 8,
        events,
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let existing_node = a.document().project().lanes[0].placements[0].node;
    a.view(cadence_app::ViewOp::SelectNode {
        node: existing_node,
    })
    .unwrap();
    a.view(cadence_app::Cursor::Step(7)).unwrap();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("pOther"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("n"),
    ])
    .unwrap();
    assert!(a.bindings().authoring());
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    assert_eq!(a.editor().workspace().material_position().step(), 7);
    a.press_keys(["Ctrl+n", "o"]).unwrap();
    reach(&mut a, DraftField::Offset);
    a.press_keys(["Enter"]).unwrap();
    assert!(a
        .projection(&Default::default())
        .authoring()
        .unwrap()
        .error
        .is_some());
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 7);
}

#[test]
fn new_menu_works_in_every_workspace() {
    let mut a = app();
    for workspace in ["1", "2", "4"] {
        a.press_keys([workspace, "Ctrl+n"]).unwrap();
        let view = a.projection(&Default::default()).authoring().unwrap();
        assert!(view.candidates.iter().any(|c| c.key == Some('i')));
        assert!(view.candidates.iter().any(|c| c.key == Some('d')));
        a.press_keys(["Esc"]).unwrap();
    }
    a.press_keys(["1", "Enter"]).unwrap();
    assert_eq!(a.document().project().lanes.len(), 1);
    let lane = a.document().project().lanes[0].id;
    a.view(cadence_app::Cursor::Score(Some(lane), 0)).unwrap();
    a.press_keys(["Enter"]).unwrap();
    assert_eq!(a.bindings().mode_name(), "PICK");
    a.press_keys(["Esc"]).unwrap();
    assert!(a
        .document()
        .project()
        .lane(lane)
        .unwrap()
        .placements
        .is_empty());
}

#[test]
fn accepted_workflow_stops_audition_but_cancel_does_not() {
    let mut a = app();
    a.press_keys([
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("nCell"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("i13587"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    let cell = a.editor().workspace().selection().node().unwrap();
    a.live(cadence_app::LiveOp::Audition {
        node: cell,
        length: Some(5),
    })
    .unwrap();
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("iDraft"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert!(a.playback().is_any_auditioning());
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("iLead"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let mut last = None;
    for _ in 0..24 {
        if !a.bindings().authoring() {
            break;
        }
        last = a.press_keys(["Enter"]).unwrap().pop();
    }
    let out = last.unwrap();
    assert!(out.changed);
    assert!(!a.playback().is_any_auditioning());
    assert!(out.audition.as_ref().is_some_and(|a| a.is_stop()));
    assert_eq!(a.document().project().voice_racks().count(), 1);
}

#[test]
fn sample_browser_assigns_exact_duplicate_alias_only_on_accept_and_undo_restores_readiness() {
    let folder = tempfile::tempdir().unwrap();
    let first = folder.path().join("a");
    let second = folder.path().join("b");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    wav(&first.join("tone.wav"), 800);
    wav(&second.join("tone.wav"), 1600);
    let mut a = library_app(folder.path(), &[first, second.clone()]);
    a.author(cadence_app::RackOp::CreateRack {
        name: "Voice".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: Some("./missing.wav".into()),
            label: None,
        }),
    })
    .unwrap();
    let id = a.document().project().voice_racks().next().unwrap().id;
    a.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Trigger".into()),
        body: NodeBody::Notes {
            length_steps: 1,
            events: vec![NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    let trigger = a.editor().workspace().selection().node().unwrap();
    a.author(cadence_app::ScoreEdit::CreateLane {
        name: "Main".into(),
        rack: id,
    })
    .unwrap();
    let lane = a.document().project().lanes[0].id;
    a.author(cadence_app::ScoreEdit::PlaceNode {
        lane,
        node: trigger,
        start_step: 0,
        length_steps: 16,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    a.studio(StudioCommand::OpenRack(RackRef::Rack(id)))
        .unwrap();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    assert!(!a.ready());
    a.press_keys(["Ctrl+b", "Down"]).unwrap();
    assert!(a
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .sample
        .is_none());
    wait_browser(&mut a);
    let view = a.projection(&Default::default()).sample_browser().unwrap();
    assert_eq!(view.sample.unwrap().frames, 1600);
    let audition = a.press_keys(["A"]).unwrap().pop().unwrap();
    assert_eq!(
        audition
            .audition
            .as_ref()
            .and_then(|c| c.sample_preview())
            .unwrap()
            .sample
            .frames,
        1600
    );
    assert_eq!(a.document().project(), &before);
    let cancel = a.press_keys(["Esc"]).unwrap().pop().unwrap();
    assert!(cancel.audition.as_ref().is_some_and(|c| c.is_stop()));
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    a.press_keys(["Ctrl+b", "Enter"]).unwrap();
    wait_browser(&mut a);
    assert!(!a.projection(&Default::default()).sample_browser().is_some());
    assert_eq!(a.document().project().racks[0].id, id);
    assert!(a.ready());
    let (_, _, _, patch) = a
        .document()
        .project()
        .voice_patch(id)
        .unwrap()
        .sampler_modules()
        .next()
        .expect("expected Sampler module");
    assert_eq!(patch.path.as_deref(), Some("./b/tone.wav"));
    assert_eq!(patch.sample_end, 1600);
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(a.document().project(), &before);
    assert!(!a.ready());
}

#[test]
fn browser_decode_and_home_never_publish_late_auditions_or_stale_selections() {
    let folder = tempfile::tempdir().unwrap();
    wav(&folder.path().join("a.wav"), 800);
    wav(&folder.path().join("b.wav"), 1600);
    let mut a = library_app(folder.path(), &[folder.path().to_path_buf()]);
    let before = a.document().project().clone();
    a.press_keys(["Ctrl+b", "a", "Home", "Down"]).unwrap();
    for out in wait_browser(&mut a) {
        assert!(out
            .audition
            .as_ref()
            .and_then(|c| c.sample_preview())
            .is_none());
    }
    assert_eq!(
        a.projection(&Default::default())
            .sample_browser()
            .unwrap()
            .sample
            .unwrap()
            .frames,
        1600
    );
    assert_eq!(a.document().project(), &before);
    let out = a.press_keys(["A"]).unwrap().pop().unwrap();
    assert_eq!(
        out.audition
            .as_ref()
            .and_then(|c| c.sample_preview())
            .unwrap()
            .sample
            .frames,
        1600
    );
    a.press_keys(["Esc"]).unwrap();
    for _ in 0..3 {
        assert!(a
            .poll_browser_updates()
            .unwrap()
            .audition
            .as_ref()
            .and_then(|c| c.sample_preview())
            .is_none());
    }
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), 0);
}

#[test]
fn browser_new_sampler_is_staged_after_choice_and_failure_is_recoverable() {
    let folder = tempfile::tempdir().unwrap();
    wav(&folder.path().join("tone.wav"), 800);
    let mut a = library_app(folder.path(), &[folder.path().to_path_buf()]);
    a.press_keys(["Ctrl+b", "Enter"]).unwrap();
    assert_eq!(a.document().project().voice_racks().count(), 0);
    wait_browser(&mut a);
    assert!(a.bindings().authoring());
    assert_eq!(a.document().project().voice_racks().count(), 0);
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.document().revision(), 0);
    a.press_keys(["Ctrl+b", "Enter"]).unwrap();
    wait_browser(&mut a);
    finish(&mut a);
    assert_eq!(a.document().project().voice_racks().count(), 1);
    assert_eq!(a.document().revision(), 1);
    assert!(a
        .document()
        .project()
        .voice_racks()
        .next()
        .unwrap()
        .voice_patch()
        .unwrap()
        .has_samplers());
    let before = a.document().project().clone();
    std::fs::write(folder.path().join("tone.wav"), b"broken sample").unwrap();
    a.press_keys(["Ctrl+b", "r"]).unwrap();
    wait_browser(&mut a);
    assert!(a
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .error
        .is_some());
    a.press_keys(["Enter"]).unwrap();
    assert!(a.projection(&Default::default()).sample_browser().is_some());
    assert_eq!(a.document().project(), &before);
    wav(&folder.path().join("tone.wav"), 1200);
    a.press_keys(["r"]).unwrap();
    wait_browser(&mut a);
    a.press_keys(["Enter"]).unwrap();
    let (_, _, _, p) = a
        .document()
        .project()
        .voice_racks()
        .next()
        .unwrap()
        .voice_patch()
        .unwrap()
        .sampler_modules()
        .next()
        .expect("expected Sampler module");
    assert_eq!(p.sample_end, 1200);
}

#[cfg(unix)]
#[test]
fn browser_handles_symlink_identity_and_rejects_a_retargeted_selection() {
    use std::os::unix::fs::symlink;
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("library");
    std::fs::create_dir(&root).unwrap();
    let source = folder.path().join("source.wav");
    let other = folder.path().join("other.wav");
    wav(&source, 800);
    wav(&other, 1600);
    let link = root.join("linked.wav");
    symlink(&source, &link).unwrap();
    let mut a = library_app(folder.path(), &[root]);
    a.press_keys(["Ctrl+b"]).unwrap();
    wait_browser(&mut a);
    assert_eq!(
        a.projection(&Default::default())
            .sample_browser()
            .unwrap()
            .sample
            .unwrap()
            .frames,
        800
    );
    std::fs::remove_file(&link).unwrap();
    symlink(&other, &link).unwrap();
    a.press_keys(["Enter"]).unwrap();
    assert!(a.projection(&Default::default()).sample_browser().is_some());
    assert!(a
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .error
        .is_some());
    assert_eq!(a.document().project().voice_racks().count(), 0);
    a.press_keys(["r"]).unwrap();
    wait_browser(&mut a);
    a.press_keys(["Enter"]).unwrap();
    finish(&mut a);
    let (_, _, _, p) = a
        .document()
        .project()
        .voice_racks()
        .next()
        .unwrap()
        .voice_patch()
        .unwrap()
        .sampler_modules()
        .next()
        .expect("expected Sampler module");
    assert_eq!(p.path.as_deref(), Some("./other.wav"));
    assert_eq!(p.sample_end, 1600);
}

#[test]
fn accepting_reloaded_equal_metadata_publishes_new_bytes_without_an_undo_entry() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("tone.wav");
    wav(&file, 800);
    let mut a = library_app(folder.path(), &[folder.path().to_path_buf()]);
    a.press_keys(["Ctrl+b", "Enter"]).unwrap();
    wait_browser(&mut a);
    finish(&mut a);
    let id = a.document().project().voice_racks().next().unwrap().id;
    let sample_key = cadence_core::rack::module_sample_key(id, 1, 1);
    let old = a.assets().resolved().sample(sample_key).unwrap().clone();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    let mut writer = hound::WavWriter::create(
        &file,
        hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..800 {
        writer.write_sample(1234_i16).unwrap();
    }
    writer.finalize().unwrap();
    a.press_keys(["Ctrl+b", "r"]).unwrap();
    wait_browser(&mut a);
    let out = a.press_keys(["Enter"]).unwrap().pop().unwrap();
    assert!(!out.changed && out.samples_changed);
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    let new = a.assets().resolved().sample(sample_key).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&old, new));
    assert_ne!(old.frame_stereo(0), new.frame_stereo(0));
}

#[test]
fn rescan_discovers_new_assets_without_mutating_the_project() {
    let folder = tempfile::tempdir().unwrap();
    wav(&folder.path().join("a.wav"), 800);
    let mut a = library_app(folder.path(), &[folder.path().to_path_buf()]);
    a.press_keys(["Ctrl+b"]).unwrap();
    wait_browser(&mut a);
    assert_eq!(
        a.projection(&Default::default())
            .sample_browser()
            .unwrap()
            .total,
        1
    );
    let before = a.document().project().clone();
    wav(&folder.path().join("b.wav"), 1600);
    a.press_keys(["R"]).unwrap();
    wait_browser(&mut a);
    assert_eq!(
        a.projection(&Default::default())
            .sample_browser()
            .unwrap()
            .total,
        2
    );
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), 0);
}

#[test]
fn action_new_honors_user_config_defaults_clears_overlays_and_supports_kit_placed_lane() {
    use cadence_app::view::OverlayView;
    use cadence_app::workflow::SoundChoice;
    use cadence_app::FileHubTab;
    use cadence_core::{config::UserConfig, rack::RackTemplate, runtime::AudioSnapshot};

    // 1. `Action::New` clears open FileHub overlay and applies `config.default_bpm` / `default_root_midi`.
    let mut a = demo_app();
    a.session(cadence_app::SessionOp::SupplyPresets(
        cadence_formats::presets::discover_from_roots(
            &[crate::common::repo_root().join("presets")],
        ),
    ))
    .unwrap();
    a.apply_config(UserConfig {
        default_bpm: 127.0,
        default_root_midi: 62, // D4
        ..UserConfig::default()
    })
    .unwrap();
    a.set_config_persist_on_change(false);
    a.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    assert!(matches!(
        a.frame_view(&AudioSnapshot::default(), "silent").overlay,
        Some(OverlayView::FileHub(_))
    ));
    a.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    assert!(
        a.frame_view(&AudioSnapshot::default(), "silent")
            .overlay
            .is_none(),
        "Action::New must clear file_hub overlay"
    );
    assert_eq!(a.document().project().bpm.as_f64(), 127.0);
    assert_eq!(a.document().project().root_midi, 62);

    // 2. `Action::PlacedLane` supports Rack kit presets ("tr-808").
    a.author(cadence_app::ScoreEdit::PlacedLane {
        name: "EightOhEight".into(),
        sound: cadence_app::PlacedSound::New(SoundChoice::Preset("tr-808".into())),
        length_steps: 1,
        events: vec![NoteEvent::degree(0, 0)
            .with_velocity(Velocity::new(0.9).unwrap())
            .with_gate(NoteGate::new(1.0).unwrap())],
        start_step: 0,
        duration_steps: Some(16),
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    assert!(a.document().project().voice_racks().any(|r| {
        r.name == "EightOhEight"
            && r.voice_patch()
                .is_some_and(|p| p.zones().len() == 16 && p.has_samplers())
    }));

    // 3. `Action::CreateLane` + `Action::UpdateLane` and `Action::PlacedLane` support voice slots.
    let rack_id = a.document().project().voice_racks().next().unwrap().id;
    a.author(cadence_app::ScoreEdit::CreateLane {
        name: "TransposedLane".into(),
        rack: rack_id,
    })
    .unwrap();
    let tl_id = a
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "TransposedLane")
        .unwrap()
        .id;
    a.author(cadence_app::ScoreEdit::UpdateLane {
        lane: tl_id,
        rack: None,
        voice: Some(VoiceSlots {
            transpose: Some(-12),
            dynamics: Some(0.65),
            feel: None,
        }),
    })
    .unwrap();
    let tl = a.document().project().lane(tl_id).unwrap();
    assert_eq!(tl.voice.transpose, Some(-12));
    assert!((tl.voice.dynamics.unwrap() - 0.65).abs() < 1e-4);

    // Default VoiceSlots on PlacedLane produces empty lane voice slots.
    a.author(cadence_app::ScoreEdit::PlacedLane {
        name: "DefaultPlaced".into(),
        sound: cadence_app::PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 1,
        events: vec![NoteEvent::degree(0, 1)
            .with_velocity(Velocity::new(0.8).unwrap())
            .with_gate(NoteGate::new(1.0).unwrap())],
        start_step: 0,
        duration_steps: Some(16),
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let dl = a
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "DefaultPlaced")
        .unwrap();
    assert_eq!(dl.voice, VoiceSlots::default());

    // Out-of-range voice dynamics (> 2.0) is strictly rejected.
    assert!(a
        .author(cadence_app::ScoreEdit::PlacedLane {
            name: "BadScale".into(),
            sound: cadence_app::PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 1,
            events: vec![NoteEvent::degree(0, 1)
                .with_velocity(Velocity::new(0.9).unwrap())
                .with_gate(NoteGate::new(1.0).unwrap())],
            start_step: 0,
            duration_steps: Some(16),
            phase: PhaseMode::Song,
            voice: VoiceSlots {
                transpose: Some(7),
                dynamics: Some(2.5),
                feel: None,
            },
        })
        .is_err());

    a.author(cadence_app::ScoreEdit::PlacedLane {
        name: "ScaledPlaced".into(),
        sound: cadence_app::PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 1,
        events: vec![NoteEvent::degree(0, 1)
            .with_velocity(Velocity::new(0.9).unwrap())
            .with_gate(NoteGate::new(1.0).unwrap())],
        start_step: 0,
        duration_steps: Some(16),
        phase: PhaseMode::Song,
        voice: VoiceSlots {
            transpose: Some(7),
            dynamics: Some(0.85),
            feel: None,
        },
    })
    .unwrap();
    let sl = a
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "ScaledPlaced")
        .unwrap();
    assert_eq!(sl.voice.transpose, Some(7));
    assert!((sl.voice.dynamics.unwrap() - 0.85).abs() < 1e-4);

    // 4. Picker `A` auditions candidate sounds on `Replace::Rack` (via Score inline Lane Swap picker).
    let mut demo = demo_app();
    let lane0 = demo.document().project().lanes[0].id;
    demo.pointer_score(cadence_app::pointer::ScoreOp::OpenLaneReplaceRack { lane_id: lane0 })
        .unwrap();
    assert!(
        demo.projection(&Default::default())
            .picker()
            .is_some_and(|pv| pv.audition),
        "Replace::Rack picker must enable audition"
    );
    demo.press_keys(["A"]).unwrap();
    assert!(
        demo.playback().is_any_auditioning(),
        "Pressing 'A' in Replace::Rack picker must start auditioning candidate sound"
    );
    demo.press_keys(["Esc"]).unwrap();
    assert!(!demo.playback().is_any_auditioning());
}
