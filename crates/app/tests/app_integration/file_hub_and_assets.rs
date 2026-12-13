//! Integration tests for File Hub, Settings asset directory management,
//! portable bundles, preset/MIDI JSON routing, bounded previews, and dirty guards.
use crate::common::{self, hermetic_app, hermetic_app_with_roots, snap_view};
use cadence_app::FileLookup;
use cadence_app::StudioCommand;

use cadence_app::host_io::{HostIo, MemoryHostIo};
use cadence_app::view::{FileHubView, OverlayView};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    App, Detail, FileDialogKind, FileHubTab, KeyCode, KeyEvent, KeyModifiers, KeySequence, KeyStep,
};
use cadence_core::material::Project;
use cadence_core::midi_map::MidiProfile;
use cadence_core::mixer::{RackRef, RackRole};
use cadence_core::params::InstrumentParam;
use cadence_core::presets::RackPreset;
use cadence_core::rack::{ModuleKind, ModuleParam, RackPatch, RackTemplate};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::take::TakeJournal;
use cadence_formats::project::load_project;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn file_hub_view(app: &App) -> FileHubView {
    let fv = app.frame_view(&AudioSnapshot::default(), "mem");
    match fv.overlay {
        Some(OverlayView::FileHub(fh)) => fh,
        other => panic!("expected FileHub overlay, got {other:?}"),
    }
}

fn move_file_hub_cursor(app: &mut App, target_idx: usize) {
    let cur = file_hub_view(app).cursor;
    if target_idx > cur {
        for _ in cur..target_idx {
            app.press_keys(["Down"]).unwrap();
        }
    } else if target_idx < cur {
        for _ in target_idx..cur {
            app.press_keys(["Up"]).unwrap();
        }
    }
    assert_eq!(file_hub_view(app).cursor, target_idx);
}

fn write_test_wav(path: &Path, frames: usize, sample_rate: u32) {
    common::write_sine_wav(path, 2, sample_rate, frames, 220.0, 0.43);
}

fn edit_project_path(app: &mut App, path: &Path) {
    move_file_hub_cursor(app, 1);
    app.press_keys(["e", "Ctrl+u"]).unwrap();
    app.press_keys([cadence_app::KeyStep::text(path.to_str().unwrap())])
        .unwrap();
    app.press_key("Enter").unwrap();
    assert_eq!(file_hub_view(app).rows[1].value, path.to_str().unwrap());
}

#[test]
fn preset_and_profile_writes_respect_occupied_files_and_confirmed_content() {
    use cadence_core::store::{read_bounded, WriteMode};
    let dir = tempfile::tempdir().unwrap();
    let song_path = dir.path().join("studio.json");
    std::fs::write(&song_path, b"existing project").unwrap();
    let mut app = hermetic_app(Project::demo(), song_path.clone());
    let rack = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.press_keys(["Ctrl+Shift+S", "Down", "Down", "Down"])
        .unwrap();
    let destination = PathBuf::from(file_hub_view(&app).rows[3].value.clone());
    let prior = RackPreset::new("Before", None, RackPatch::default_synth());
    let io = common::test_os_host_io();
    io.save_preset(&destination, &prior, WriteMode::CreateNew)
        .unwrap();
    app.press_key("Enter").unwrap();
    assert!(app.bindings().confirming());
    let outside = b"new external content";
    std::fs::write(&destination, outside).unwrap();
    assert!(app.press_key("y").is_err());
    assert_eq!(file_hub_view(&app).cursor, 3);
    assert!(io
        .save_preset(&destination, &prior, WriteMode::CreateNew)
        .is_err());
    assert!(io
        .save_midi_profile(&destination, &MidiProfile::generic(), WriteMode::CreateNew)
        .is_err());
    assert_eq!(read_bounded(&destination, 1024).unwrap(), outside);
    app.press_keys(["Enter", "y"]).unwrap();
    let saved = io.load_preset(&destination).unwrap();
    assert_eq!(
        saved.name,
        app.document().project().rack(rack).unwrap().name
    );
    assert_eq!(app.document().revision(), 0);
    assert!(app
        .durable_document()
        .resolve_output_path(&song_path)
        .is_err());
    assert_eq!(read_bounded(&song_path, 1024).unwrap(), b"existing project");
    #[cfg(unix)]
    {
        let alias = dir.path().join("linked.json");
        std::os::unix::fs::symlink(&destination, &alias).unwrap();
        assert!(app
            .session(cadence_app::SessionOp::SavePreset {
                rack,
                path: alias.clone()
            })
            .is_err());
        assert!(alias.is_symlink());
        assert_eq!(io.load_preset(&destination).unwrap(), saved);
        let directory = dir.path().join("linked-directory");
        std::os::unix::fs::symlink(dir.path(), &directory).unwrap();
        assert!(app
            .durable_document()
            .resolve_output_path(&directory.join("studio.json"))
            .is_err());
    }
}

#[test]
fn first_groove_export_creates_the_project_presets_directory() {
    use cadence_core::filter_patterns::FilterEnvPreset;
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::empty(), dir.path().join("studio.json"));
    app.author(cadence_app::RackOp::AddEffect {
        rack: RackRef::Master,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let device = app.document().project().master.chain.last().unwrap();
    let cadence_core::mixer::EffectKind::Filter(filter) = device.kind else {
        panic!("Expected Filter");
    };
    let id = device.id;
    let original = FilterEnvPreset::neutral(filter.env_pattern);
    let path = dir.path().join("source.grooves.json");
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &path,
        std::slice::from_ref(&original),
        cadence_core::store::WriteMode::CreateNew,
    )
    .unwrap();
    app.session(cadence_app::SessionOp::LoadGrooveBank { path })
        .unwrap();
    app.studio(StudioCommand::OpenEffect(id)).unwrap();
    app.press_keys(["q", "g", "s", "Ctrl+u"]).unwrap();
    assert!(!dir.path().join("presets").exists());
    app.press_keys([cadence_app::KeyStep::text("Pulse")])
        .unwrap();
    app.press_key("Enter").unwrap();
    let path = dir.path().join("presets/custom.grooves.json");
    let saved = cadence_formats::filter_grooves::load_filter_grooves_file(&path).unwrap();
    assert_eq!(saved.compiled(0), original.compile());
    assert_eq!(saved.get(0).unwrap().name, "00 Pulse");
}

#[test]
fn first_save_requires_approval_for_a_file_created_while_the_hub_is_open() {
    use cadence_app::pointer::SheetOp;

    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::empty(), dir.path().join("initial.json"));
    app.session(cadence_app::SessionOp::New {
        title: Some("Untitled sketch".into()),
    })
    .unwrap();
    app.press_keys(["Ctrl+s"]).unwrap();
    let hub = file_hub_view(&app);
    assert_eq!(hub.active_tab, FileHubTab::Save);
    let suggested = PathBuf::from(&hub.rows[1].value);
    assert_eq!(
        suggested.parent().unwrap().canonicalize().unwrap(),
        dir.path().canonicalize().unwrap()
    );
    let original = b"unrelated music";
    std::fs::write(&suggested, original).unwrap();
    let click = app.overlay_stamp().unwrap().respond(SheetOp::ClickRow(0));
    assert!(!app.pointer_overlay(click).unwrap().quit);
    assert!(app.bindings().confirming());
    assert_eq!(std::fs::read(&suggested).unwrap(), original);
    app.press_key("Esc").unwrap();
    assert_eq!(file_hub_view(&app).cursor, 0);
    assert!(app.document().is_untitled());
    assert!(app.document().dirty());
    app.press_keys(["Enter", "y"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(!app.document().dirty());
    assert_eq!(load_project(&suggested).unwrap(), *app.document().project());

    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 153.0 })
        .unwrap();
    app.press_key("Ctrl+s").unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(load_project(&suggested).unwrap().bpm.as_f64(), 153.0);
}

#[test]
fn replacement_requires_the_reviewed_document_and_an_unrelated_save_cannot_quit() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("existing.json");
    std::fs::write(&target, b"existing music").unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("song.json"));
    app.session(cadence_app::SessionOp::New {
        title: Some("Unsaved".into()),
    })
    .unwrap();
    app.press_keys(["Ctrl+q", "s"]).unwrap();
    edit_project_path(&mut app, &target);
    app.press_key("Enter").unwrap();
    assert!(app.bindings().confirming());
    assert!(!app
        .commands()
        .hints()
        .iter()
        .any(|(_, description)| description.contains("save")));
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 158.0 })
        .unwrap();
    assert!(app.press_key("y").is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"existing music");
    assert!(app.document().dirty());
    let saved = dir.path().join("remote.json");
    let out = app
        .session(cadence_app::SessionOp::Save {
            path: saved.clone(),
        })
        .unwrap();
    assert!(!out.quit);
    assert_eq!(load_project(&saved).unwrap().bpm.as_f64(), 158.0);
    assert_eq!(file_hub_view(&app).active_tab, FileHubTab::Save);
    assert!(!app.press_key("Esc").unwrap().quit);
}

#[test]
fn palette_save_as_keeps_the_open_project_until_the_new_path_is_approved() {
    let dir = tempfile::tempdir().unwrap();
    let opened = dir.path().join("opened.json");
    let other = dir.path().join("other.json");
    let mut app = hermetic_app(Project::demo(), opened.clone());
    app.session(cadence_app::SessionOp::Save {
        path: (opened).to_owned(),
    })
    .unwrap();
    app.session(cadence_app::SessionOp::Open {
        path: opened.clone(),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 147.0 })
        .unwrap();
    std::fs::write(&other, b"untouched").unwrap();
    app.press_keys([
        KeyStep::stroke("Ctrl+k"),
        KeyStep::text("Save Project / Save As / Bundle"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    edit_project_path(&mut app, &other);
    app.press_key("Enter").unwrap();
    assert!(app.bindings().confirming());
    app.press_key("Esc").unwrap();
    assert_eq!(file_hub_view(&app).cursor, 1);
    assert_eq!(file_hub_view(&app).rows[1].value, other.to_str().unwrap());
    app.press_keys(["Up", "Enter"]).unwrap();
    assert_eq!(std::fs::read(&other).unwrap(), b"untouched");
    assert_eq!(load_project(&opened).unwrap().bpm.as_f64(), 147.0);

    app.press_key("Ctrl+Shift+s").unwrap();
    edit_project_path(&mut app, &other);
    app.press_keys(["Enter", "y"]).unwrap();
    // Undo the tempo change made before Save As. Quick Save still belongs to the new file.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    app.press_key("Ctrl+s").unwrap();
    assert_eq!(load_project(&other).unwrap().bpm, Project::demo().bpm);
    assert_eq!(load_project(&opened).unwrap().bpm.as_f64(), 147.0);
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 151.0 })
        .unwrap();
    app.press_key("Ctrl+s").unwrap();
    assert_eq!(load_project(&other).unwrap().bpm.as_f64(), 151.0);
    assert_eq!(load_project(&opened).unwrap().bpm.as_f64(), 147.0);
}

#[test]
fn save_before_quit_stays_with_the_sheet_across_failure_retry_and_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("blocked");
    std::fs::write(&blocked, b"unrelated").unwrap();
    let saved = dir.path().join("saved.json");
    let mut app = hermetic_app(Project::demo(), dir.path().join("start.json"));
    app.session(cadence_app::SessionOp::New {
        title: Some("First sketch".into()),
    })
    .unwrap();
    app.press_keys(["Ctrl+q", "s"]).unwrap();
    edit_project_path(&mut app, &blocked);
    app.press_key("Enter").unwrap();
    assert!(app.bindings().confirming());
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert!(app.document().dirty());
    app.press_key("Ctrl+s").unwrap();
    edit_project_path(&mut app, &saved);
    assert!(!app.press_key("Enter").unwrap().quit);
    assert_eq!(std::fs::read(&blocked).unwrap(), b"unrelated");

    app.session(cadence_app::SessionOp::New {
        title: Some("Second sketch".into()),
    })
    .unwrap();
    app.press_keys(["Ctrl+q", "s"]).unwrap();
    edit_project_path(&mut app, &blocked.join("invalid.json"));
    assert!(app.press_key("Enter").is_err());
    assert!(app.document().is_untitled());
    assert!(app.document().dirty());
    assert_eq!(file_hub_view(&app).cursor, 1);
    let retry = dir.path().join("retry.json");
    edit_project_path(&mut app, &retry);
    assert!(app.press_key("Enter").unwrap().quit);
    assert_eq!(
        load_project(&retry).unwrap().title.as_str(),
        "Second sketch"
    );
    assert_eq!(load_project(&saved).unwrap().title.as_str(), "First sketch");
    assert_eq!(std::fs::read(&blocked).unwrap(), b"unrelated");
}

#[test]
fn native_save_belongs_to_one_session_sheet_and_destination() {
    let dir = tempfile::tempdir().unwrap();
    let start = dir.path().join("start.json");
    let target = dir.path().join("song.json");
    std::fs::write(&target, b"unrelated").unwrap();
    let mut app = hermetic_app(Project::demo(), start.clone());
    let mut other = hermetic_app(Project::demo(), start);
    let choose = |app: &mut App| app.press_key("F").unwrap().file_dialog.unwrap();

    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Save),
    ))
    .unwrap();
    let closed = choose(&mut app);
    app.press_key("Esc").unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Save),
    ))
    .unwrap();
    assert!(app.session(closed.complete(Some(target.clone()))).is_err());

    app.press_key("Down").unwrap();
    let moved = choose(&mut app);
    for row in [0, 1] {
        let stamp = app.overlay_stamp().unwrap();
        app.pointer_overlay(stamp.respond(cadence_app::pointer::SheetOp::SelectRow(row)))
            .unwrap();
    }
    assert!(app.session(moved.complete(Some(target.clone()))).is_err());
    let edited = choose(&mut app);
    let new_path = dir.path().join("other.json");
    edit_project_path(&mut app, &new_path);
    assert!(app.session(edited.complete(Some(target.clone()))).is_err());
    assert_eq!(
        file_hub_view(&app).rows[1].value,
        new_path.display().to_string()
    );

    let changed = choose(&mut app);
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 141.0 })
        .unwrap();
    assert!(app.session(changed.complete(Some(target.clone()))).is_err());
    assert!(app.document().dirty());

    let superseded = choose(&mut app);
    let current = choose(&mut app);
    assert!(app
        .session(superseded.complete(Some(target.clone())))
        .is_err());
    other
        .studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(FileHubTab::Save),
        ))
        .unwrap();
    let other_request = choose(&mut other);
    assert!(other
        .session(current.complete(Some(target.clone())))
        .is_err());
    assert!(other.is_file_dialog_current(&other_request));
    assert!(app.is_file_dialog_current(&current));

    let copy = current.clone();
    assert!(app
        .session(current.complete(Some(target.join("invalid.json"))))
        .is_err());
    assert!(app.session(copy.complete(Some(target.clone()))).is_err());
    assert!(app.document().dirty());
    assert_eq!(std::fs::read(&target).unwrap(), b"unrelated");
    let retry = choose(&mut app);
    app.session(retry.complete(Some(new_path.clone()))).unwrap();
    assert_eq!(load_project(&new_path).unwrap().bpm.as_f64(), 141.0);
}

#[test]
fn native_export_tracks_the_selected_loop_and_take() {
    let mut app = App::new_in_memory(Project::demo(), "/studio/score.json".into()).unwrap();
    let destination = PathBuf::from("/studio/export.wav");
    app.live(cadence_app::LoopChange::Span {
        start: 0,
        length: 16,
    })
    .unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Export),
    ))
    .unwrap();
    let full_song = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(cadence_app::SessionOp::ReloadGrooveBank)
        .unwrap();
    assert!(app
        .session(full_song.complete(Some(destination.clone())))
        .is_err());
    app.press_keys(["Down", "e", "Right", "Esc"]).unwrap();
    assert!(file_hub_view(&app).rows[1].value.contains("Loop"));
    let region = app.press_key("F").unwrap().file_dialog.unwrap();
    app.live(cadence_app::LoopChange::Span {
        start: 16,
        length: 16,
    })
    .unwrap();
    assert!(app
        .session(region.complete(Some(destination.clone())))
        .is_err());

    app.press_key("Esc").unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Export),
    ))
    .unwrap();
    app.press_keys(["Down", "e", "Left", "Esc"]).unwrap();
    assert!(file_hub_view(&app).rows[1].value.contains("Active Take"));
    let before_recording = app.press_key("F").unwrap().file_dialog.unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    assert!(app
        .session(before_recording.complete(Some(destination.clone())))
        .is_err());
    let selected = app.press_key("F").unwrap().file_dialog.unwrap();
    let outcome = app.session(selected.complete(Some(destination))).unwrap();
    assert!(matches!(
        outcome.export.unwrap().source(&app).unwrap(),
        cadence_app::ExportSource::ActiveTake { .. }
    ));
}

#[test]
fn native_pointer_chooser_keeps_the_path_draft_until_success() {
    let io = Arc::new(MemoryHostIo::new("/studio"));
    let mut app =
        App::new_with_host_io(Project::demo(), "/studio/score.json".into(), io.clone()).unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::SaveMidiProfile,
    ))
    .unwrap();
    app.press_keys(["e", "Ctrl+u"]).unwrap();
    app.press_keys([cadence_app::KeyStep::text("Funky.midi.json")])
        .unwrap();
    let choose = |app: &mut App| {
        let stamp = app.overlay_stamp().unwrap();
        app.pointer_overlay(stamp.respond(cadence_app::pointer::SheetOp::ActivateButton(0)))
            .unwrap()
            .file_dialog
            .unwrap()
    };
    let cancelled = choose(&mut app);
    assert_eq!(
        cancelled.description(),
        &FileDialogKind::SaveMidiProfile {
            default_name: "Funky.midi.json".into()
        }
    );
    app.session(cancelled.complete(None)).unwrap();
    assert_eq!(
        file_hub_view(&app).editing_field.as_deref(),
        Some("Funky.midi.json")
    );
    let request = choose(&mut app);
    let chosen = "/studio/Funk.midi.json";
    app.session(request.complete(Some(chosen.into()))).unwrap();
    let view = file_hub_view(&app);
    assert!(view.editing_field.is_none());
    assert_eq!(view.rows[view.cursor].value, chosen);
    assert!(io.saved_midi_profile(chosen).is_some());
}

#[test]
fn native_settings_chooser_cannot_switch_directory_kind() {
    let mut app = App::new_in_memory(Project::demo(), "/studio/score.json".into()).unwrap();
    app.press_keys(["Ctrl+,", "End"]).unwrap();
    let presets = app.press_key("F").unwrap().file_dialog.unwrap();
    assert_eq!(presets.description(), &FileDialogKind::PickPresetDir);
    app.press_key("Up").unwrap();
    assert!(app
        .session(presets.complete(Some("/studio/presets".into())))
        .is_err());
    assert!(app.config().preset_dirs.is_empty());
    assert!(app.config().sample_dirs.is_empty());
    let samples = app.press_key("F").unwrap().file_dialog.unwrap();
    assert_eq!(samples.description(), &FileDialogKind::PickSampleDir);
    app.session(samples.complete(Some("/studio/hits".into())))
        .unwrap();
    assert_eq!(app.config().sample_dirs, ["/studio/hits"]);
}

#[test]
fn native_folder_result_cannot_fill_a_reopened_workflow() {
    let mut app = App::new_in_memory(Project::demo(), "/studio/score.json".into()).unwrap();
    let open = |app: &mut App| {
        app.press_keys(["Ctrl+n", "i", "Enter", "d", "f"]).unwrap();
        app.press_key("Ctrl+f").unwrap().file_dialog.unwrap()
    };
    let old = open(&mut app);
    app.press_key("Esc").unwrap();
    let current = open(&mut app);
    let folder = PathBuf::from("/studio/kit");
    assert!(app.session(old.complete(Some(folder.clone()))).is_err());
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    app.session(current.complete(Some(folder))).unwrap();
    assert_eq!(
        app.projection(&Default::default())
            .authoring()
            .unwrap()
            .text,
        "/studio/kit"
    );
}

#[test]
fn native_save_as_approval_completes_the_requested_document_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selected.json");
    std::fs::write(&path, b"replace with approval").unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("start.json"));
    app.session(cadence_app::SessionOp::New {
        title: Some("Chosen project".into()),
    })
    .unwrap();
    app.press_keys(["Ctrl+Shift+n", "s"]).unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    assert!(matches!(
        request.description(),
        FileDialogKind::SaveProjectAs { .. }
    ));
    let result = app.session(request.complete(Some(path.clone()))).unwrap();
    assert!(result.project_boundary);
    assert!(!result.quit);
    assert_eq!(
        load_project(&path).unwrap().title.as_str(),
        "Chosen project"
    );
    assert_ne!(app.document().project().title.as_str(), "Chosen project");
    assert!(app.document().is_untitled());
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}

#[test]
fn filehub_take_bundle_preset_library_open_json_routing_and_reload_presets() {
    let tmp_presets = tempfile::tempdir().unwrap();
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));

    // Seed a portable Bundle directory (`/virtual/studio/MyBundle` with `project.json` + `samples/`).
    let mut bundled_proj = Project::empty();
    bundled_proj.title = cadence_core::domain::SongName::parse("Portable Bundle Song").unwrap();
    bundled_proj.bpm = cadence_core::domain::Bpm::new(134.0).unwrap();
    io.insert_document(
        "/virtual/studio/MyBundle/project.json",
        bundled_proj,
        cadence_core::mixer::LiveFlags::default(),
    );
    io.insert_file("/virtual/studio/MyBundle/samples/kick.wav", b"RIFFfake");

    // Seed a standalone RackPreset `.json` (not named `.preset.json`) to verify Open tab routing.
    let mut lead_rack = RackPatch::default_synth();
    lead_rack
        .write_param_native(
            InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            1234.0,
        )
        .unwrap();
    let custom_preset = RackPreset::new("Neon Acid", Some("Lead".into()), lead_rack);
    io.insert_preset("/virtual/studio/neon-acid.json", custom_preset.clone());

    // Seed a MIDI profile `.json` to verify Open tab routes it cleanly too.
    let midi_prof = MidiProfile::minilab3_daw();
    io.insert_midi_profile("/virtual/studio/studio-pad.json", midi_prof);

    // Build an external PresetCatalog from a synthetic temp dir (Synth + Kit Rack) and wire into MemoryHostIo.
    let mut kit = RackPatch::default_kit();
    kit.try_edit_zone_at(0, |z| {
        z.set_name("ExtKick")?;
        z.set_midi_bounds(36, 36, Some(36));
        Ok(())
    })
    .unwrap();
    let kit_preset = RackPreset::new("Ext Kit", Some("Kit".into()), kit);
    cadence_formats::presets::save_preset(
        &tmp_presets.path().join("neon-acid.preset.json"),
        &custom_preset,
    )
    .unwrap();
    cadence_formats::presets::save_preset(
        &tmp_presets.path().join("ext-kit.preset.json"),
        &kit_preset,
    )
    .unwrap();
    io.set_presets(cadence_formats::presets::discover_from_roots(&[
        tmp_presets.path().to_path_buf(),
    ]));

    let mut app = App::new_with_host_io(
        Project::demo(),
        "/virtual/studio/session.json".into(),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    app.session(cadence_app::SessionOp::ReloadPresets).unwrap();

    // 1. Export tab preview copy describes the 32-bit float mix path accurately.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Export),
    ))
    .unwrap();
    let fh_exp = file_hub_view(&app);
    assert!(fh_exp.preview.contains("32-bit float mix"));
    app.press_keys(["Esc"]).unwrap();

    // 2. Load a Take via Action::LoadTake (purely over MemoryHostIo) and Save a Take via FileHub Save tab.
    let mut journal = TakeJournal::open_with_sink(
        None,
        None,
        app.document().project(),
        app.document().flags(),
        &[],
        0,
        None,
        Vec::new(),
    )
    .unwrap();
    let mut muted_flags = app.document().flags().clone();
    muted_flags
        .muted_lanes
        .insert(app.document().project().lanes[0].id);
    journal.record_flags(4, muted_flags, "Mute Lane 1");
    let sealed_take = journal.seal(32).unwrap().expect("sealed take");
    io.insert_take("/virtual/studio/seed.take.jsonl", sealed_take);
    app.session(cadence_app::SessionOp::LoadTake {
        path: "/virtual/studio/seed.take.jsonl".into(),
    })
    .unwrap();
    assert!(app.playback().current_take().is_some());

    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Save),
    ))
    .unwrap();
    let save_take_row = file_hub_view(&app)
        .rows
        .iter()
        .position(|r| r.badge == "TAKE")
        .expect("FileHub Save tab must include Save Take row");
    move_file_hub_cursor(&mut app, save_take_row);
    app.press_keys(["e"]).unwrap();
    app.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL))
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("/virtual/studio/jam-session.take.jsonl"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(
        io.saved_take("/virtual/studio/jam-session.take.jsonl")
            .is_some(),
        "FileHub Save Take must persist .take.jsonl through HostIo"
    );
    app.press_keys(["Esc"]).unwrap();

    // 3. Quick Open lists `.take.jsonl` cleanly without `FILES` clutter; Browse tab lists
    //    both `.take.jsonl`, `MyBundle` Portable Bundle directory, and local `.json` files.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    let fh_quick = file_hub_view(&app);
    assert!(
        fh_quick.rows.iter().all(|r| r.section != "FILES"),
        "Quick Open must keep directory browsing separated into Browse"
    );
    assert!(
        fh_quick.rows.iter().any(|r| r.badge == "TAKE"),
        "Quick Open must surface local .take.jsonl live takes"
    );

    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    let fh_browse = file_hub_view(&app);
    let take_idx = fh_browse
        .rows
        .iter()
        .position(|r| r.badge == "TAKE")
        .expect("Browse tab must detect .take.jsonl files");
    let bundle_idx = fh_browse
        .rows
        .iter()
        .position(|r| r.badge == "BUNDLE" && r.label.contains("MyBundle"))
        .expect("Browse tab must detect portable Bundle directories");
    let preset_json_idx = fh_browse
        .rows
        .iter()
        .position(|r| r.label.contains("neon-acid.json"))
        .expect("Browse tab lists .json files");

    move_file_hub_cursor(&mut app, bundle_idx);
    assert!(file_hub_view(&app).preview.contains("Portable Bundle"));

    // Selecting a preset `.json` in Browse tab loads it onto the active Voice Rack.
    let orig_title = app.document().project().title.to_string();
    move_file_hub_cursor(&mut app, preset_json_idx);
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.document().project().title.as_str(),
        orig_title,
        "Opening a preset .json must not replace the active project"
    );
    let active_patch = app
        .document()
        .project()
        .voice_patch(
            app.editor()
                .workspace()
                .selection()
                .voice_rack(app.document().project())
                .unwrap(),
        )
        .unwrap();
    let loaded_cutoff = active_patch
        .read_param_native(InstrumentParam::Module {
            zone: 1,
            module: 2,
            param: ModuleParam::Cutoff,
        })
        .expect("Filter cutoff on loaded Rack preset");
    assert!((loaded_cutoff - 1234.0).abs() < 1.0);

    // Selecting `.take.jsonl` in Browse tab loads it into the Take deck (`gt`) via HostIo.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    move_file_hub_cursor(&mut app, take_idx);
    app.press_keys(["Enter"]).unwrap();
    assert!(
        app.editor().take_focused(),
        "Loading a take from FileHub opens Take deck"
    );
    assert_eq!(app.playback().current_take().unwrap().events.len(), 1);

    // Selecting the Portable Bundle in Browse tab loads `MyBundle/project.json`.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(!app.document().dirty());
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    let bundle_idx = file_hub_view(&app)
        .rows
        .iter()
        .position(|r| r.badge == "BUNDLE" && r.label.contains("MyBundle"))
        .unwrap();
    move_file_hub_cursor(&mut app, bundle_idx);
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.document().project().title.as_str(),
        "Portable Bundle Song"
    );
    assert_eq!(app.document().project().bpm.as_f64(), 134.0);

    // Create a Kit Voice Rack so PRESET LIBRARY direct load targets it cleanly.
    app.author(cadence_app::RackOp::CreateRack {
        name: "TargetKit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Kit)),
    })
    .unwrap();
    let kit_rack_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();

    // 4. Import tab surfaces `PRESET LIBRARY` entries, loads them directly, and `R` reloads.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let fh_imp = file_hub_view(&app);
    assert!(
        fh_imp
            .rows
            .iter()
            .any(|r| r.section == "PRESET LIBRARY" && r.label == "Ext Kit"),
        "Import tab must list external PRESET LIBRARY entries"
    );

    cadence_formats::presets::save_preset(
        &tmp_presets.path().join("fresh-bass.preset.json"),
        &RackPreset::new(
            "Fresh Bass",
            Some("Bass".into()),
            RackPatch::default_synth(),
        ),
    )
    .unwrap();
    io.set_presets(cadence_formats::presets::discover_from_roots(&[
        tmp_presets.path().to_path_buf(),
    ]));
    app.press_keys(["R"]).unwrap();
    assert!(
        file_hub_view(&app)
            .rows
            .iter()
            .any(|r| r.section == "PRESET LIBRARY" && r.label == "Fresh Bass"),
        "Pressing R in FileHub Import tab must reload external PresetCatalog"
    );

    let kit_idx = file_hub_view(&app)
        .rows
        .iter()
        .position(|r| r.section == "PRESET LIBRARY" && r.label == "Ext Kit")
        .unwrap();
    move_file_hub_cursor(&mut app, kit_idx);
    app.press_keys(["Enter"]).unwrap();
    let loaded_kit = app.document().project().voice_patch(kit_rack_id).unwrap();
    assert!(loaded_kit.zones().iter().any(|z| z.name() == "ExtKick"));

    // 5. `Action::ReloadPresets` reports preset count in status.
    app.session(cadence_app::SessionOp::ReloadPresets).unwrap();
    assert!(
        app.status().contains("Reloaded 3 Rack presets"),
        "expected preset count in status, got: {}",
        app.status()
    );
}

#[test]
fn settings_modal_exposes_and_edits_sample_dirs_and_preset_dirs_with_auto_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let sample_dir = tmp.path().join("my-samples");
    let preset_dir = tmp.path().join("my-presets");
    std::fs::create_dir_all(&sample_dir).unwrap();
    std::fs::create_dir_all(&preset_dir).unwrap();
    write_test_wav(&sample_dir.join("snare_custom.wav"), 2400, 48_000);
    let ext_preset = RackPreset::new("DirPad", Some("Pad".into()), RackPatch::default_synth());
    cadence_formats::presets::save_preset(&preset_dir.join("dir-pad.preset.json"), &ext_preset)
        .unwrap();

    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::new_with_host_io(
        Project::demo(),
        "/virtual/project.json".into(),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    app.apply_config(cadence_core::config::UserConfig {
        sample_dirs: Vec::new(),
        preset_dirs: Vec::new(),
        show_output_monitor: app.editor().workspace().monitor_visible(),
        ..app.config().clone()
    })
    .unwrap();
    app.set_config_persist_on_change(false);
    assert!(!app.config_dirty());

    app.press_keys(["Ctrl+,"]).unwrap();
    let sample_add_row = app
        .frame_view(&AudioSnapshot::default(), "mem")
        .overlay
        .and_then(|o| match o {
            OverlayView::Settings(sv) => sv
                .rows
                .iter()
                .position(|r| r.label.contains("Sample Directories")),
            _ => None,
        })
        .expect("Sample Directories row");
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::SelectRow(sample_add_row)),
    )
    .unwrap();
    app.press_keys([cadence_app::KeyStep::text("agarbage")])
        .unwrap();
    let fv_edit = app.frame_view(&AudioSnapshot::default(), "mem");
    let Some(OverlayView::Settings(sv_edit)) = fv_edit.overlay else {
        panic!("expected Settings overlay");
    };
    assert_eq!(
        sv_edit.editing_prompt.as_ref().map(|(_, b)| b.as_str()),
        Some("garbage")
    );
    app.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL))
        .unwrap();
    let fv_cleared = app.frame_view(&AudioSnapshot::default(), "mem");
    let Some(OverlayView::Settings(sv_cleared)) = fv_cleared.overlay else {
        panic!("expected Settings overlay");
    };
    assert_eq!(
        sv_cleared.editing_prompt.as_ref().map(|(_, b)| b.as_str()),
        Some("")
    );

    let sample_dir_str = sample_dir.display().to_string();
    app.press_keys([KeyStep::text(&sample_dir_str), "Enter".into()])
        .unwrap();
    assert_eq!(app.config().sample_dirs, vec![sample_dir_str.clone()]);
    assert!(app.config_dirty());

    let preset_add_row = app
        .frame_view(&AudioSnapshot::default(), "mem")
        .overlay
        .and_then(|o| match o {
            OverlayView::Settings(sv) => sv
                .rows
                .iter()
                .position(|r| r.label.contains("Preset Directories")),
            _ => None,
        })
        .expect("Preset Directories row");
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::SelectRow(preset_add_row)),
    )
    .unwrap();
    let preset_dir_str = preset_dir.display().to_string();
    app.press_keys(["a".into(), KeyStep::text(&preset_dir_str), "Enter".into()])
        .unwrap();
    assert_eq!(app.config().preset_dirs, vec![preset_dir_str.clone()]);

    // Press `s` to save config via `HostIo`.
    app.press_keys(["s"]).unwrap();
    let saved = io
        .saved_config()
        .expect("Settings save must write UserConfig via HostIo");
    assert_eq!(saved.sample_dirs, vec![sample_dir_str.clone()]);
    assert_eq!(saved.preset_dirs, vec![preset_dir_str.clone()]);
    assert!(!app.config_dirty());

    // Removing a directory row via `x` updates config cleanly.
    let sample_entry_row = app
        .frame_view(&AudioSnapshot::default(), "mem")
        .overlay
        .and_then(|o| match o {
            OverlayView::Settings(sv) => sv.rows.iter().position(|r| r.value == sample_dir_str),
            _ => None,
        })
        .expect("configured sample_dir entry row");
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::SelectRow(sample_entry_row)),
    )
    .unwrap();
    app.press_keys(["x"]).unwrap();
    assert!(app.config().sample_dirs.is_empty());
    assert!(app.config_dirty());

    // Verify `discover_samples_with_config` & `discover_presets` scan configured dirs.
    let cfg = cadence_core::config::UserConfig {
        sample_dirs: vec![sample_dir.display().to_string()],
        preset_dirs: vec![preset_dir.display().to_string()],
        ..cadence_core::config::UserConfig::default()
    };
    let lib = cadence_formats::samples::discover_samples_with_config(&[], None, &cfg);
    assert!(
        lib.visible_entries().any(|(_, e)| e.name == "snare_custom"),
        "discover_samples_with_config must scan configured sample_dirs"
    );
    let pres = cadence_formats::presets::discover_presets(&[], None, &cfg);
    assert!(
        pres.entries().iter().any(|e| e.name == "DirPad"),
        "PresetCatalog::discover must scan configured preset_dirs"
    );
}

#[test]
fn file_hub_auto_closes_on_preset_load_across_open_import_and_finder_and_keeps_open_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let presets_dir = dir.path().join("my-presets");
    std::fs::create_dir_all(&presets_dir).unwrap();

    let mut bright_patch = RackPatch::default_synth();
    bright_patch
        .try_edit_zone_at(0, |z| {
            z.update_module_kind(2, |kind| {
                if let ModuleKind::Filter(f) = kind {
                    f.cutoff_hz = 4_200.0;
                }
            })
        })
        .unwrap();
    let bright_preset = RackPreset::new("Bright Lead", Some("Leads".into()), bright_patch);
    let bright_path = dir.path().join("bright-lead.preset.json");
    cadence_formats::presets::save_preset(&bright_path, &bright_preset).unwrap();
    let lib_preset_path = presets_dir.join("bright-lead-lib.preset.json");
    cadence_formats::presets::save_preset(&lib_preset_path, &bright_preset).unwrap();

    let sampler_preset = RackPreset::new(
        "Clean Sampler",
        Some("Sampler".into()),
        RackPatch::default_sampler(),
    );
    let sampler_path = dir.path().join("clean-sampler.preset.json");
    cadence_formats::presets::save_preset(&sampler_path, &sampler_preset).unwrap();

    let corrupt_path = dir.path().join("corrupt.preset.json");
    std::fs::write(&corrupt_path, "{ not valid json").unwrap();

    let proj_path = dir.path().join("demo.json");
    let mut app = hermetic_app_with_roots(Project::demo(), proj_path.clone(), &[]);
    app.apply_config(cadence_core::config::UserConfig {
        preset_dirs: vec![presets_dir.display().to_string()],
        show_output_monitor: app.editor().workspace().monitor_visible(),
        ..app.config().clone()
    })
    .unwrap();
    app.set_config_persist_on_change(false);

    let synth_rack = app.document().project().voice_racks().next().unwrap();
    let synth_id = synth_rack.id;
    let synth_name = synth_rack.name.clone();
    app.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(synth_id),
    })
    .unwrap();

    // 1. FileHub Quick Open `/` search matches local `.preset.json` and auto-closes cleanly.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    app.press_keys([
        cadence_app::KeyStep::text("/bright-lead.preset"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "STUDIO",
        "Quick Open search preset load must auto-close FileHub"
    );
    assert!(snap_view(&app).overlay.is_none());
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(synth_id))
    );
    assert!(
        app.editor().deck_focused(),
        "focus must land cleanly on the rack deck"
    );
    assert_eq!(
        app.status(),
        format!("Loaded preset Bright Lead into {synth_name}")
    );
    let Some(ModuleKind::Filter(loaded_flt)) = app
        .document()
        .project()
        .voice_patch(synth_id)
        .unwrap()
        .first_zone()
        .module(2)
        .map(|m| &m.kind)
    else {
        panic!("expected Filter module 2 in loaded Rack preset");
    };
    assert!((loaded_flt.cutoff_hz - 4_200.0).abs() < 1.0);

    // 2. FileHub Import tab (PRESET LIBRARY entry)
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    app.press_keys([
        cadence_app::KeyStep::text("/Bright Lead"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "STUDIO",
        "Import tab preset load must auto-close FileHub"
    );
    assert!(snap_view(&app).overlay.is_none());
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(synth_id))
    );
    assert_eq!(
        app.status(),
        format!("Loaded preset Bright Lead into {synth_name}")
    );

    // 3. Native Finder Dialog (`ImportAsset` and `OpenProject`)
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(bright_path.clone())))
        .unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "STUDIO",
        "Finder ImportAsset must auto-close FileHub"
    );
    assert!(snap_view(&app).overlay.is_none());
    assert_eq!(
        app.status(),
        format!("Loaded preset Bright Lead into {synth_name}")
    );

    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(bright_path))).unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "STUDIO",
        "Finder OpenProject with preset JSON must auto-close FileHub"
    );
    assert!(snap_view(&app).overlay.is_none());
    assert_eq!(
        app.status(),
        format!("Loaded preset Bright Lead into {synth_name}")
    );

    // Cross-topology Sampler Rack preset loads cleanly onto any Voice Rack.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(sampler_path))).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app
        .document()
        .project()
        .voice_patch(synth_id)
        .unwrap()
        .has_samplers());

    // 4. Corrupt preset error keeps FileHub open.
    app.session(cadence_app::SessionOp::Save { path: proj_path })
        .unwrap();
    assert!(!app.document().dirty());
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    let err = app.session(request.complete(Some(corrupt_path)));
    assert!(err.is_err(), "corrupt preset JSON must fail cleanly");
    assert_eq!(
        app.bindings().mode_name(),
        "FILES",
        "FileHub must stay open when preset loading errors"
    );
}

#[test]
fn file_hub_lists_and_routes_json_by_contents_including_preset_directories() {
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_formats::filter_grooves::write_filter_grooves_json;

    let dir = tempfile::tempdir().unwrap();
    let presets = dir.path().join("presets");
    std::fs::create_dir(&presets).unwrap();
    let bank = write_filter_grooves_json(&[FilterEnvPreset::neutral(7)]).unwrap();
    let plain = dir.path().join("pulse.json");
    let disguised = presets.join("steps.preset.json");
    std::fs::write(&plain, &bank).unwrap();
    std::fs::write(&disguised, &bank).unwrap();
    std::fs::write(presets.join("pulse-bank.json"), &bank).unwrap();
    std::fs::write(presets.join("custom.grooves.json"), &bank).unwrap();
    std::fs::write(
        dir.path().join("pads.json"),
        r#"{"id":"pads","name":"Pads"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("resource.json"),
        r#"{"id":"abc","name":"Cover","image":"art.png"}"#,
    )
    .unwrap();
    let song = dir.path().join("song.midi.json");
    cadence_formats::project::save_document(&song, &Project::empty(), &Default::default()).unwrap();
    let patch = RackPreset::new("Solo", None, RackPatch::default_synth());
    cadence_formats::presets::save_preset(&dir.path().join("lead.grooves.json"), &patch).unwrap();
    cadence_formats::presets::save_preset(&presets.join("solo.grooves.json"), &patch).unwrap();
    std::fs::write(presets.join("bad.preset.json"), b"{ broken preset").unwrap();

    let catalog = cadence_formats::presets::discover_from_roots(&[presets]);
    assert_eq!(catalog.entries().len(), 1);
    assert_eq!(catalog.entries()[0].patch, patch.patch);
    assert_eq!(catalog.warnings().len(), 1, "{:?}", catalog.warnings());
    assert!(catalog.warnings()[0].contains("bad.preset.json"));

    let mut app = hermetic_app(Project::demo(), dir.path().join("working.json"));
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 127.0 })
        .unwrap();
    let original = app.document().project().clone();
    let initial_bank = app.assets().filter_grooves().grooves().to_vec();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    let rows = file_hub_view(&app).rows;
    let row = |name: &str| rows.iter().position(|r| r.label == name).unwrap();
    for (name, badge) in [
        ("pulse.json", "GROOVE"),
        ("pads.json", "MIDI"),
        ("song.midi.json", "PROJ"),
        ("lead.grooves.json", "PRESET"),
        ("resource.json", "JSON"),
    ] {
        assert_eq!(rows[row(name)].badge, badge, "{name}");
    }
    move_file_hub_cursor(&mut app, row("pulse.json"));
    assert!(file_hub_view(&app).preview.contains("Filter Groove Bank"));
    assert_eq!(app.assets().filter_grooves().grooves(), initial_bank);
    app.press_key("Enter").unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.assets().filter_grooves().grooves(),
        &[FilterEnvPreset::neutral(7)]
    );

    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let hub = file_hub_view(&app);
    assert!(hub
        .rows
        .iter()
        .any(|r| r.label == "pulse-bank.json" && r.badge == "GROOVE"));
    let idx = hub
        .rows
        .iter()
        .position(|r| r.label == "steps.preset.json" && r.badge == "GROOVE")
        .unwrap();
    move_file_hub_cursor(&mut app, idx);
    app.press_key("Enter").unwrap();
    assert_eq!(
        app.assets()
            .filter_grooves()
            .source_path()
            .unwrap()
            .canonicalize()
            .unwrap(),
        disguised.canonicalize().unwrap()
    );
    assert_eq!(app.document().project(), &original);
    for tab in [FileHubTab::Import, FileHubTab::Quick] {
        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(tab),
        ))
        .unwrap();
        let request = app.press_key("F").unwrap().file_dialog.unwrap();
        app.session(request.complete(Some(song.clone()))).unwrap();
        assert!(app.bindings().confirming());
        assert_eq!(app.document().project(), &original);
        app.press_key("Esc").unwrap();
    }
}

#[test]
fn file_hub_rechecks_replaced_json_and_keeps_dirty_work_on_bad_bank() {
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_formats::filter_grooves::write_filter_grooves_json;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("choice.json");
    let mut app = hermetic_app(Project::demo(), dir.path().join("working.json"));
    app.session(cadence_app::SessionOp::Save {
        path: (path).to_owned(),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 127.0 })
        .unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    let initial = file_hub_view(&app);
    assert_eq!(initial.rows[initial.cursor].badge, "PROJ");
    std::fs::write(
        &path,
        write_filter_grooves_json(&[FilterEnvPreset::neutral(3)]).unwrap(),
    )
    .unwrap();
    app.press_key("Enter").unwrap();
    assert_eq!(
        app.assets().filter_grooves().grooves(),
        &[FilterEnvPreset::neutral(3)]
    );
    let project = app.document().project().clone();
    let revision = app.document().revision();
    for invalid in [
        r#"{"version":9,"grooves":[]}"#,
        r#"{"version":1,"grooves":"not a list"}"#,
        r#"{"version":1,"grooves":[{"id":2}]}"#,
        r#"{"version":1,"grooves":["#,
        r#"{"name":"Resource","id":"none","path":"wave.wav"}"#,
    ] {
        std::fs::write(&path, invalid).unwrap();
        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
        ))
        .unwrap();
        let before = file_hub_view(&app);
        let error = app.press_key("Enter").unwrap_err();
        assert!(format!("{error:#}").contains("choice.json"), "{error:#}");
        assert_eq!(file_hub_view(&app).cursor, before.cursor);
        assert_eq!(app.document().project(), &project);
        assert!(app.document().dirty());
        assert_eq!(app.document().revision(), revision);
        assert_eq!(
            app.assets().filter_grooves().grooves(),
            &[FilterEnvPreset::neutral(3)]
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), invalid);
    }
}

#[test]
fn file_hub_recognizes_a_generated_bundle_with_no_external_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::empty(), dir.path().join("song.json"));
    let bundle = app
        .session(cadence_app::SessionOp::SaveBundle {
            dir: dir.path().join("Blank"),
        })
        .unwrap()
        .bundle
        .unwrap();
    assert!(bundle.samples_dir.is_dir());
    assert_eq!(bundle.samples_copied, 0);
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    let view = file_hub_view(&app);
    assert_eq!(view.rows[view.cursor].badge, "BUNDLE");
    app.press_key("Enter").unwrap();
    assert_eq!(
        app.document().save_path().canonicalize().unwrap(),
        bundle.project_path.canonicalize().unwrap()
    );
}

#[test]
fn file_hub_explains_unavailable_project_versions_and_retains_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("incompatible.json");
    let version = cadence_core::material::VERSION + 1;
    let contents = format!(r#"{{"title":"Test","bpm":120,"bars":1,"version":{version}}}"#);
    std::fs::write(&path, &contents).unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("song.json"));
    let revision = app.document().revision();
    let project = app.document().project().clone();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    app.press_keys([
        KeyStep::text("/incompatible.json"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let before = file_hub_view(&app);
    let reason = Project::validate_version(version).unwrap_err().to_string();
    assert!(before.preview.contains(&reason), "{}", before.preview);
    let err = app.press_keys(["Enter"]).unwrap_err();
    assert!(format!("{err:#}").contains(&reason), "{err:#}");
    let after = file_hub_view(&app);
    assert_eq!(after.cursor, before.cursor);
    assert_eq!(after.preview, before.preview);
    assert_eq!(app.document().project(), &project);
    assert_eq!(app.document().revision(), revision);
    assert_eq!(std::fs::read_to_string(path).unwrap(), contents);
}

#[test]
fn file_hub_preserves_state_on_error_bounds_preview_guards_dirty_and_ctrl_c_closes() {
    let dir = tempfile::tempdir().unwrap();
    let valid_proj = dir.path().join("other.json");
    let big_proj = dir.path().join("huge.json");
    let dir_as_file = dir.path().join("cannot_overwrite_dir");
    std::fs::create_dir_all(&dir_as_file).unwrap();

    let mut seed_app = hermetic_app(Project::demo(), valid_proj.clone());
    seed_app
        .session(cadence_app::SessionOp::Save {
            path: valid_proj.clone(),
        })
        .unwrap();

    // Create a >8 MiB file to verify bounded preview skips unbounded read cleanly.
    {
        let f = std::fs::File::create(&big_proj).unwrap();
        f.set_len(9 * 1024 * 1024).unwrap();
    }

    let mut app = hermetic_app(Project::demo(), valid_proj.clone());
    // 1. Bounded preview handles oversized files safely.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
    ))
    .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("/huge.json"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "silent");
    match fv.overlay {
        Some(OverlayView::FileHub(hub)) => {
            assert!(
                !hub.preview.is_empty(),
                "Bounded preview should safely summarize oversized file"
            );
        }
        other => panic!("expected FileHub overlay, got {other:?}"),
    }
    // `Ctrl-c` in FileHub closes and clears the overlay cleanly.
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(
        app.frame_view(&AudioSnapshot::default(), "silent")
            .overlay
            .is_none(),
        "Ctrl-c must close & clear FileHub overlay"
    );

    // 2. Preserve FileHub tab & cursor on error (trying to Save As onto a directory path fails).
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Save),
    ))
    .unwrap();
    app.press_keys(["Down", "e"]).unwrap();
    let edit_seq = KeySequence::from_steps([
        KeyStep::stroke("Ctrl+u"),
        KeyStep::text(dir_as_file.display().to_string()),
        KeyStep::stroke("Enter"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let mut saw_err = false;
    for key in edit_seq.events() {
        if app.key(key).is_err() {
            saw_err = true;
        }
    }
    assert!(saw_err, "Saving over a directory path must error");
    let fv_after_err = app.frame_view(&AudioSnapshot::default(), "silent");
    match fv_after_err.overlay {
        Some(OverlayView::FileHub(hub)) => {
            assert_eq!(hub.active_tab, FileHubTab::Save);
            assert_eq!(
                hub.cursor, 1,
                "FileHub must retain tab & cursor after an error"
            );
        }
        other => panic!("FileHub must stay open on error, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();

    // 3. Dirty guard on destructive native FileDialogKind::OpenProject.
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 144.0 })
        .unwrap();
    assert!(app.document().dirty());
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(valid_proj.clone())))
        .unwrap();
    let fv_confirm = app.frame_view(&AudioSnapshot::default(), "silent");
    assert!(
        matches!(fv_confirm.overlay, Some(OverlayView::Confirm { .. })),
        "Opening a project while dirty must prompt Confirm instead of silently clobbering"
    );
    assert_eq!(
        app.document().project().bpm.as_f64(),
        144.0,
        "Dirty project must remain intact until confirmed"
    );

    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 144.0);
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(valid_proj))).unwrap();
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 136.0);
    assert!(!app.document().dirty());
}

#[test]
fn file_hub_finder_routing_for_presets_and_midi_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("project.json");
    let mut app = hermetic_app(Project::demo(), save_path);

    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Save),
    ))
    .unwrap();
    app.press_keys(["Down", "Down", "Down"]).unwrap(); // row 3: Save Active Instrument Preset
    let dlg3 = app
        .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
        .unwrap();
    assert!(matches!(
        dlg3.file_dialog
            .as_ref()
            .map(|request| request.description()),
        Some(FileDialogKind::SaveRackPreset { .. })
    ));
    app.press_keys(["Down"]).unwrap(); // row 4: Save Active MIDI Profile
    let dlg4 = app
        .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
        .unwrap();
    assert!(matches!(
        dlg4.file_dialog
            .as_ref()
            .map(|request| request.description()),
        Some(FileDialogKind::SaveMidiProfile { .. })
    ));
    let midi_out = dir.path().join("custom.midi.json");
    assert!(app
        .session(dlg3.file_dialog.unwrap().complete(Some(midi_out.clone())))
        .is_err());
    assert!(!midi_out.exists());
    app.session(dlg4.file_dialog.unwrap().complete(Some(midi_out.clone())))
        .unwrap();
    assert!(midi_out.is_file());

    // On Import tab regardless of selected row, `F` emits unified `FileDialogKind::ImportAsset`.
    let dummy_preset = dir.path().join("aa_lead.preset.json");
    cadence_formats::presets::save_preset(
        &dummy_preset,
        &RackPreset::new("AA", None, RackPatch::default_synth()),
    )
    .unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let dlg_imp_top = app
        .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
        .unwrap();
    assert_eq!(
        dlg_imp_top.file_dialog.unwrap().description(),
        &FileDialogKind::ImportAsset
    );
    app.press_keys(["Down"]).unwrap();
    let dlg_imp = app
        .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
        .unwrap();
    assert_eq!(
        dlg_imp.file_dialog.unwrap().description(),
        &FileDialogKind::ImportAsset
    );
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn import_external_command_respects_dirty_confirm_guard_and_direct_action() {
    struct MockExternalFormatHostIo(MemoryHostIo);

    impl FileLookup for MockExternalFormatHostIo {
        fn current_dir(&self) -> anyhow::Result<PathBuf> {
            self.0.current_dir()
        }
        fn home_dir(&self) -> Option<PathBuf> {
            self.0.home_dir()
        }
        fn exists(&self, path: &Path) -> bool {
            self.0.exists(path)
        }
        fn is_dir(&self, path: &Path) -> bool {
            self.0.is_dir(path)
        }
        fn is_file(&self, path: &Path) -> bool {
            self.0.is_file(path)
        }
        fn file_len(&self, path: &Path) -> anyhow::Result<u64> {
            self.0.file_len(path)
        }
        fn file_identity(&self, path: &Path) -> anyhow::Result<cadence_core::store::FileIdentity> {
            self.0.file_identity(path)
        }
        fn canonicalize(&self, path: &Path) -> anyhow::Result<PathBuf> {
            self.0.canonicalize(path)
        }
        fn read_dir(&self, path: &Path) -> anyhow::Result<Vec<cadence_app::DirEntryInfo>> {
            self.0.read_dir(path)
        }
        fn read_bounded(&self, path: &Path, max_bytes: u64) -> anyhow::Result<Vec<u8>> {
            self.0.read_bounded(path, max_bytes)
        }
        fn load_take(
            &self,
            path: &Path,
            recover: bool,
        ) -> anyhow::Result<cadence_core::take::Take> {
            self.0.load_take(path, recover)
        }
        fn peek_file_summary(&self, path: &Path) -> Option<cadence_app::FileMetadataSummary> {
            self.0.peek_file_summary(path)
        }
        fn supported_import_formats(&self) -> Vec<cadence_app::ImportFormatSpec> {
            vec![cadence_app::ImportFormatSpec {
                id: "ext",
                label: "Mock External .ext",
                badge: "EXT",
                extensions: &["ext"],
                max_bytes: 1024 * 1024,
            }]
        }
        fn is_known_import_path(&self, path: &Path) -> bool {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ext"))
        }
    }

    impl HostIo for MockExternalFormatHostIo {
        fn write_atomic(
            &self,
            path: &Path,
            max_bytes: u64,
            payload: &[u8],
            mode: cadence_core::store::WriteMode,
        ) -> anyhow::Result<()> {
            self.0.write_atomic(path, max_bytes, payload, mode)
        }
        fn create_dir_all(&self, path: &Path) -> anyhow::Result<()> {
            self.0.create_dir_all(path)
        }
        fn discard_take_journal(&self, path: &Path) -> anyhow::Result<()> {
            self.0.discard_take_journal(path)
        }
        fn config_path(&self) -> PathBuf {
            self.0.config_path()
        }
        fn save_user_config(
            &self,
            config: &cadence_core::config::UserConfig,
        ) -> anyhow::Result<PathBuf> {
            self.0.save_user_config(config)
        }
        fn load_document(
            &self,
            path: &Path,
        ) -> anyhow::Result<(Project, cadence_core::mixer::LiveFlags)> {
            self.0.load_document(path)
        }
        fn save_document(
            &self,
            path: &Path,
            project: &Project,
            flags: &cadence_core::mixer::LiveFlags,
            mode: cadence_core::store::WriteMode,
        ) -> anyhow::Result<()> {
            self.0.save_document(path, project, flags, mode)
        }
        fn load_preset(&self, path: &Path) -> anyhow::Result<cadence_core::presets::RackPreset> {
            self.0.load_preset(path)
        }
        fn save_preset(
            &self,
            path: &Path,
            preset: &cadence_core::presets::RackPreset,
            mode: cadence_core::store::WriteMode,
        ) -> anyhow::Result<()> {
            self.0.save_preset(path, preset, mode)
        }
        fn discover_presets(
            &self,
            extra_dirs: &[PathBuf],
            project_path: Option<&Path>,
            config: &cadence_core::config::UserConfig,
        ) -> cadence_core::presets::PresetCatalog {
            self.0.discover_presets(extra_dirs, project_path, config)
        }
        fn discover_samples(
            &self,
            extra_dirs: &[PathBuf],
            project_path: Option<&Path>,
            config: &cadence_core::config::UserConfig,
        ) -> cadence_core::sampler::SampleLibrary {
            self.0.discover_samples(extra_dirs, project_path, config)
        }
        fn load_filter_grooves(
            &self,
            bank_ref: Option<&cadence_core::filter_patterns::GrooveBankRef>,
            asset_base: &Path,
            roots: &[PathBuf],
        ) -> cadence_core::filter_patterns::FilterGrooveCatalog {
            self.0.load_filter_grooves(bank_ref, asset_base, roots)
        }
        fn load_filter_grooves_file(
            &self,
            path: &Path,
        ) -> anyhow::Result<cadence_core::filter_patterns::FilterGrooveCatalog> {
            self.0.load_filter_grooves_file(path)
        }
        fn save_filter_grooves_file(
            &self,
            path: &Path,
            grooves: &[cadence_core::filter_patterns::FilterEnvPreset],
            mode: cadence_core::store::WriteMode,
        ) -> anyhow::Result<cadence_core::filter_patterns::FilterGrooveCatalog> {
            self.0.save_filter_grooves_file(path, grooves, mode)
        }
        fn load_midi_profile(
            &self,
            path: &Path,
        ) -> anyhow::Result<cadence_core::midi_map::MidiProfile> {
            self.0.load_midi_profile(path)
        }
        fn save_midi_profile(
            &self,
            path: &Path,
            profile: &cadence_core::midi_map::MidiProfile,
            mode: cadence_core::store::WriteMode,
        ) -> anyhow::Result<()> {
            self.0.save_midi_profile(path, profile, mode)
        }
        fn save_portable_bundle(
            &self,
            bundle: &cadence_core::assets::PortableBundle,
            target_dir: &Path,
        ) -> anyhow::Result<cadence_core::store::BundleReport> {
            self.0.save_portable_bundle(bundle, target_dir)
        }
        fn create_take_sink(
            &self,
            takes_dir: &Path,
        ) -> anyhow::Result<(PathBuf, Box<dyn cadence_core::take::TakeJournalSink>)> {
            self.0.create_take_sink(takes_dir)
        }
        fn save_take(
            &self,
            path: &Path,
            take: &cadence_core::take::Take,
            mode: cadence_core::store::WriteMode,
        ) -> anyhow::Result<()> {
            self.0.save_take(path, take, mode)
        }
        fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> anyhow::Result<usize> {
            self.0.prune_take_journals(latest, max_keep)
        }
        fn load_sample_file(
            &self,
            path: &Path,
            label: Option<String>,
        ) -> anyhow::Result<Arc<cadence_core::sampler::SampleData>> {
            self.0.load_sample_file(path, label)
        }
        fn import_bytes_with_presets(
            &self,
            _ext: &str,
            _bytes: &[u8],
            fallback_title: &str,
            _catalog: &cadence_core::presets::PresetCatalog,
        ) -> anyhow::Result<cadence_app::ImportedProject> {
            let mut project = Project::empty();
            project.title = cadence_core::domain::SongName::parse(fallback_title)?;
            Ok(cadence_app::ImportedProject {
                format_id: "ext",
                project,
                status_line: format!("Imported {fallback_title}"),
                notices: Vec::new(),
            })
        }
    }

    let io = Arc::new(MockExternalFormatHostIo(MemoryHostIo::new("/virtual")));
    let mut app =
        App::new_with_host_io(Project::demo(), PathBuf::from("/virtual/demo.json"), io).unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 138.0 })
        .unwrap();
    assert!(app.document().dirty());

    let snap = AudioSnapshot::default();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(PathBuf::from("nonexistent_song.ext"))))
        .unwrap();
    let fv = app.frame_view(&snap, "ok");
    assert!(
        matches!(fv.overlay, Some(OverlayView::Confirm { .. })),
        "dirty external import via FileHub/Finder must prompt with Confirm overlay, got {:?}",
        fv.overlay
    );
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert!(app.frame_view(&snap, "ok").overlay.is_none());

    // Direct `Action::ImportExternal` executes immediately (failing cleanly on missing file).
    let err = app
        .session(cadence_app::SessionOp::ImportExternal {
            path: PathBuf::from("nonexistent_song.ext"),
        })
        .unwrap_err();
    assert!(
        err.to_string().contains("nonexistent_song.ext")
            || err.to_string().to_ascii_lowercase().contains("import")
            || err.to_string().to_ascii_lowercase().contains("not found"),
        "direct Action::ImportExternal should attempt import immediately, got: {err:#}"
    );
}

#[test]
fn settings_clamps_toggles_persistence_and_workflow_folder_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let io = Arc::new(MemoryHostIo::new(dir.path()));
    let mut app = App::new_with_host_io(
        Project::demo(),
        dir.path().join("settings.json"),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    app.apply_config(cadence_core::config::UserConfig::default())
        .unwrap();

    // 1. Theme selection from Action Palette persists UserConfig via HostIo.
    app.press_keys([
        cadence_app::KeyStep::text("`Theme: Studio Light"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.config().theme,
        cadence_core::config::ThemeId::StudioLight
    );
    let saved_after_palette = io
        .saved_config()
        .expect("Palette SetTheme must persist UserConfig");
    assert_eq!(
        saved_after_palette.theme,
        cadence_core::config::ThemeId::StudioLight
    );

    // Open Settings (`Ctrl+,`), verify BPM clamp (20..300), root clamp (24..84),
    //    exact ValueInput on Enter, Default Scale row, and accurate `Ctrl+s` reset hint!
    app.press_keys(["Ctrl+,"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SETTINGS");

    // Helper to locate a Settings row by label cleanly without hardcoded row indices.
    let find_settings_row = |app: &App, label: &str| -> usize {
        let fv = snap_view(app);
        let Some(cadence_app::view::OverlayView::Settings(sv)) = fv.overlay else {
            panic!("expected Settings overlay");
        };
        sv.rows
            .iter()
            .position(|r| r.label == label)
            .unwrap_or_else(|| panic!("missing Settings row {label:?}"))
    };

    // A live monitor toggle made outside Settings is reflected immediately.
    app.view(cadence_app::ViewOp::set_monitor(true)).unwrap();
    let monitor = find_settings_row(&app, "Output Monitor");
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::SelectRow(monitor)),
    )
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert!(!app.editor().workspace().monitor_visible());
    assert!(!app.config().show_output_monitor);
    app.press_keys(["Ctrl+s"]).unwrap();
    assert!(!io.saved_config().unwrap().show_output_monitor);

    // Default Tempo (BPM) clamps strictly to 20..300 (matching UserConfig::validate).
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(
        cadence_app::pointer::SheetOp::SelectRow(find_settings_row(&app, "Default Tempo")),
    ))
    .unwrap();
    app.press_keys(["Enter", "2", "0", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SETTINGS");
    assert!((app.config().default_bpm - 20.0).abs() < 1e-6);
    app.press_keys(["Shift+Left"]).unwrap(); // coarse down at lower bound must stay at 20.0
    assert_eq!(app.bindings().mode_name(), "SETTINGS");
    assert!((app.config().default_bpm - 20.0).abs() < 1e-6);
    app.press_keys(["Enter", "3", "0", "0", "Enter"]).unwrap();
    assert!((app.config().default_bpm - 300.0).abs() < 1e-6);
    app.press_keys(["Shift+Right"]).unwrap(); // coarse up at upper bound must stay at 300.0
    assert!((app.config().default_bpm - 300.0).abs() < 1e-6);
    assert!(app.config().validate().is_ok());

    // Default Key Root clamps strictly to 24..84 (C1..C6).
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(
        cadence_app::pointer::SheetOp::SelectRow(find_settings_row(&app, "Default Key")),
    ))
    .unwrap();
    app.press_keys(["Enter", "2", "4", "Enter"]).unwrap();
    assert_eq!(app.config().default_root_midi, 24);
    app.press_keys(["Shift+Left"]).unwrap();
    assert_eq!(app.config().default_root_midi, 24);
    app.press_keys(["Enter", "8", "4", "Enter"]).unwrap();
    assert_eq!(app.config().default_root_midi, 84);
    app.press_keys(["Shift+Right"]).unwrap();
    assert_eq!(app.config().default_root_midi, 84);
    assert!(app.config().validate().is_ok());

    // Default Scale cycles cleanly in Settings and applies to `Project::empty_with_config`.
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(
        cadence_app::pointer::SheetOp::SelectRow(find_settings_row(&app, "Default Scale")),
    ))
    .unwrap();
    let orig_scale = app.config().default_scale.clone();
    app.press_keys(["Right"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SETTINGS");
    assert_ne!(app.config().default_scale, orig_scale);
    let new_proj = Project::empty_with_config(app.config());
    let expected_scale = cadence_core::music::named_scale(&app.config().default_scale).unwrap();
    assert_eq!(new_proj.scale, expected_scale);

    app.press_keys(["r"]).unwrap();
    let (save, _) = app
        .commands()
        .hints()
        .into_iter()
        .find(|(_, action)| action == "save")
        .expect("Settings save binding");
    assert!(
        app.status().contains(&save),
        "Settings prompt must match {save}: {}",
        app.status()
    );
    app.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        .unwrap();
    assert!(!app.config_dirty());
    app.press_keys(["Esc"]).unwrap();

    // 4. `WorkflowOutcome::BrowseFolder` emits `FileDialogKind::PickWorkflowSampleFolder`
    //    via `Ctrl+f` (while bare `'F'` types cleanly into the folder path so e.g. `Funk/` works!)
    //    and round-trips through `App::finish_file_dialog`!
    let sample_folder = dir.path().join("kit-hits");
    std::fs::create_dir_all(&sample_folder).unwrap();
    // Open New Voice Rack workflow (`Ctrl+n → i`), accept name (`<Enter>`), choose Kit (`d`), choose Sample folder (`f`).
    app.press_keys(["Ctrl+n", "i", "Enter", "d", "f"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    let typed_f = app
        .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
        .unwrap();
    assert_eq!(
        typed_f.file_dialog, None,
        "Bare 'F' in SampleFolder must type into the path field instead of hijacking to Finder"
    );
    let browse_out = app
        .key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(
        browse_out.file_dialog.as_ref().unwrap().description(),
        &FileDialogKind::PickWorkflowSampleFolder,
        "Pressing Ctrl+f on workflow folder step must request PickWorkflowSampleFolder host dialog"
    );
    app.session(
        browse_out
            .file_dialog
            .unwrap()
            .complete(Some(sample_folder.clone())),
    )
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    let wf_text = match snap_view(&app).overlay {
        Some(OverlayView::Authoring(w)) => w
            .fields
            .iter()
            .find(|f| f.active)
            .map(|f| f.value.clone())
            .unwrap_or_default(),
        other => panic!("expected Authoring/Workflow overlay after applying folder, got {other:?}"),
    };
    assert_eq!(wf_text, sample_folder.display().to_string());
    app.press_keys(["Esc"]).unwrap();
}

type WriteRaceHook = Box<dyn FnOnce(&Path) + Send>;

struct RaceHostIo {
    inner: Arc<dyn HostIo>,
    config_root: PathBuf,
    bundled: Option<PathBuf>,
    on_write: std::sync::Mutex<Option<WriteRaceHook>>,
}

impl RaceHostIo {
    fn new(inner: Arc<dyn HostIo>, config_root: PathBuf, bundled: Option<PathBuf>) -> Self {
        Self {
            inner,
            config_root,
            bundled,
            on_write: std::sync::Mutex::new(None),
        }
    }

    fn arm_once(&self, hook: impl FnOnce(&Path) + Send + 'static) {
        *self.on_write.lock().unwrap() = Some(Box::new(hook));
    }

    fn fire(&self, path: &Path) {
        if let Some(hook) = self.on_write.lock().unwrap().take() {
            hook(path);
        }
    }
}

impl cadence_app::FileLookup for RaceHostIo {
    fn current_dir(&self) -> anyhow::Result<PathBuf> {
        self.inner.current_dir()
    }
    fn bundled_root(&self) -> Option<PathBuf> {
        self.bundled.clone().or_else(|| self.inner.bundled_root())
    }
    fn home_dir(&self) -> Option<PathBuf> {
        self.inner.home_dir()
    }
    fn exists(&self, path: &Path) -> bool {
        self.inner.exists(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }
    fn is_symlink(&self, path: &Path) -> bool {
        self.inner.is_symlink(path)
    }
    fn is_case_insensitive_fs(&self, path: &Path) -> bool {
        self.inner.is_case_insensitive_fs(path)
    }
    fn file_len(&self, path: &Path) -> anyhow::Result<u64> {
        self.inner.file_len(path)
    }
    fn file_identity(&self, path: &Path) -> anyhow::Result<cadence_core::store::FileIdentity> {
        self.inner.file_identity(path)
    }
    fn canonicalize(&self, path: &Path) -> anyhow::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn read_dir(&self, path: &Path) -> anyhow::Result<Vec<cadence_app::DirEntryInfo>> {
        self.inner.read_dir(path)
    }
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> anyhow::Result<Vec<u8>> {
        self.inner.read_bounded(path, max_bytes)
    }
    fn load_take(&self, path: &Path, recover: bool) -> anyhow::Result<cadence_core::take::Take> {
        self.inner.load_take(path, recover)
    }
    fn peek_file_summary(&self, path: &Path) -> Option<cadence_app::FileMetadataSummary> {
        self.inner.peek_file_summary(path)
    }
}

impl HostIo for RaceHostIo {
    fn write_atomic(
        &self,
        path: &Path,
        max_bytes: u64,
        payload: &[u8],
        mode: cadence_core::store::WriteMode,
    ) -> anyhow::Result<()> {
        self.fire(path);
        self.inner.write_atomic(path, max_bytes, payload, mode)
    }
    fn create_dir_all(&self, path: &Path) -> anyhow::Result<()> {
        self.inner.create_dir_all(path)
    }
    fn discard_take_journal(&self, path: &Path) -> anyhow::Result<()> {
        self.inner.discard_take_journal(path)
    }
    fn config_path(&self) -> PathBuf {
        self.config_root.join("config.json")
    }
    fn save_user_config(
        &self,
        config: &cadence_core::config::UserConfig,
    ) -> anyhow::Result<PathBuf> {
        self.inner.save_user_config(config)
    }
    fn load_document(
        &self,
        path: &Path,
    ) -> anyhow::Result<(Project, cadence_core::mixer::LiveFlags)> {
        self.inner.load_document(path)
    }
    fn save_document(
        &self,
        path: &Path,
        project: &Project,
        flags: &cadence_core::mixer::LiveFlags,
        mode: cadence_core::store::WriteMode,
    ) -> anyhow::Result<()> {
        self.fire(path);
        self.inner.save_document(path, project, flags, mode)
    }
    fn load_preset(&self, path: &Path) -> anyhow::Result<cadence_core::presets::RackPreset> {
        self.inner.load_preset(path)
    }
    fn save_preset(
        &self,
        path: &Path,
        preset: &cadence_core::presets::RackPreset,
        mode: cadence_core::store::WriteMode,
    ) -> anyhow::Result<()> {
        self.fire(path);
        self.inner.save_preset(path, preset, mode)
    }
    fn discover_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &cadence_core::config::UserConfig,
    ) -> cadence_core::presets::PresetCatalog {
        self.inner
            .discover_presets(extra_dirs, project_path, config)
    }
    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &cadence_core::config::UserConfig,
    ) -> cadence_core::sampler::SampleLibrary {
        self.inner
            .discover_samples(extra_dirs, project_path, config)
    }
    fn load_filter_grooves(
        &self,
        bank_ref: Option<&cadence_core::filter_patterns::GrooveBankRef>,
        asset_base: &Path,
        roots: &[PathBuf],
    ) -> cadence_core::filter_patterns::FilterGrooveCatalog {
        self.inner.load_filter_grooves(bank_ref, asset_base, roots)
    }
    fn load_filter_grooves_file(
        &self,
        path: &Path,
    ) -> anyhow::Result<cadence_core::filter_patterns::FilterGrooveCatalog> {
        self.inner.load_filter_grooves_file(path)
    }
    fn save_filter_grooves_file(
        &self,
        path: &Path,
        grooves: &[cadence_core::filter_patterns::FilterEnvPreset],
        mode: cadence_core::store::WriteMode,
    ) -> anyhow::Result<cadence_core::filter_patterns::FilterGrooveCatalog> {
        self.fire(path);
        self.inner.save_filter_grooves_file(path, grooves, mode)
    }
    fn load_midi_profile(
        &self,
        path: &Path,
    ) -> anyhow::Result<cadence_core::midi_map::MidiProfile> {
        self.inner.load_midi_profile(path)
    }
    fn save_midi_profile(
        &self,
        path: &Path,
        profile: &cadence_core::midi_map::MidiProfile,
        mode: cadence_core::store::WriteMode,
    ) -> anyhow::Result<()> {
        self.fire(path);
        self.inner.save_midi_profile(path, profile, mode)
    }
    fn save_portable_bundle(
        &self,
        bundle: &cadence_core::assets::PortableBundle,
        target_dir: &Path,
    ) -> anyhow::Result<cadence_core::store::BundleReport> {
        self.inner.save_portable_bundle(bundle, target_dir)
    }
    fn create_take_sink(
        &self,
        takes_dir: &Path,
    ) -> anyhow::Result<(PathBuf, Box<dyn cadence_core::take::TakeJournalSink>)> {
        self.inner.create_take_sink(takes_dir)
    }
    fn save_take(
        &self,
        path: &Path,
        take: &cadence_core::take::Take,
        mode: cadence_core::store::WriteMode,
    ) -> anyhow::Result<()> {
        self.fire(path);
        self.inner.save_take(path, take, mode)
    }
    fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> anyhow::Result<usize> {
        self.inner.prune_take_journals(latest, max_keep)
    }
    fn load_sample_file(
        &self,
        path: &Path,
        label: Option<String>,
    ) -> anyhow::Result<Arc<cadence_core::sampler::SampleData>> {
        self.inner.load_sample_file(path, label)
    }
}

#[test]
fn toctou_replacement_guards_projects_presets_profiles_grooves_and_riff_writeback() {
    use cadence_core::config::UserConfig;
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_core::midi_map::MidiProfile;
    use cadence_core::mixer::LiveFlags;
    use cadence_core::mixer::{EffectKindTag, RackRef};
    use cadence_core::presets::RackPreset;
    use cadence_core::rack::RackPatch;
    use cadence_core::sampler::{encode_wav_with_metadata_bytes, SampleMetadata};
    use cadence_core::store::WriteMode;

    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let bundled = root.join("bundled");
    std::fs::create_dir_all(bundled.join("presets")).unwrap();
    let disk_io = common::test_os_host_io();
    let race_io = Arc::new(RaceHostIo::new(
        disk_io,
        root.clone(),
        Some(bundled.clone()),
    ));

    let song_path = root.join("song.json");
    let other_song = root.join("other.json");
    let preset_path = root.join("presets/lead.preset.json");
    let profile_path = root.join("profiles/pad.midi.json");
    let groove_path = root.join("presets/filter_grooves.json");
    let sample_path = root.join("samples/hit.wav");
    let bundled_sample = bundled.join("presets/factory_hit.wav");

    let mut project = Project::demo();
    project
        .master
        .chain
        .push(cadence_core::mixer::EffectDevice::filter(
            project.max_id() + 1,
        ));
    let wav_bytes =
        encode_wav_with_metadata_bytes(&[0.25_f32; 64], None, 24_000, &SampleMetadata::default())
            .unwrap();
    std::fs::create_dir_all(sample_path.parent().unwrap()).unwrap();
    std::fs::write(&sample_path, &wav_bytes).unwrap();
    std::fs::write(&bundled_sample, &wav_bytes).unwrap();
    cadence_formats::project::save_document(&song_path, &project, &LiveFlags::default()).unwrap();
    std::fs::write(&other_song, b"initial other song").unwrap();
    cadence_formats::presets::save_preset(
        &preset_path,
        &RackPreset::new("Original", None, RackPatch::default_synth()),
    )
    .unwrap();
    cadence_formats::midi_profile::save_midi_profile(&profile_path, &MidiProfile::generic())
        .unwrap();
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &groove_path,
        &[FilterEnvPreset::neutral(0)],
        WriteMode::CreateNew,
    )
    .unwrap();

    let mut app = App::start_session(
        cadence_app::SessionSource::Open(song_path.clone()),
        race_io.clone(),
        &UserConfig::default(),
        Vec::new(),
        cadence_app::SampleRoots::Only(vec![root.join("samples"), bundled.join("presets")]),
    )
    .unwrap();

    // 1a. Quick Save (SaveRequest::Current) aborts if another writer modified song.json before publish.
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 133.0 })
        .unwrap();
    let song_target = song_path.clone();
    race_io.arm_once(move |_| {
        std::fs::write(&song_target, b"competing current save").unwrap();
    });
    assert!(app.press_key("Ctrl+s").is_err());
    assert_eq!(
        std::fs::read(&song_path).unwrap(),
        b"competing current save"
    );

    // 1b. File Hub Save confirm-replace aborts if another writer mutates destination right before publish.
    app.studio(StudioCommand::FileHub(cadence_app::FileHubTarget::Tab(
        FileHubTab::Save,
    )))
    .unwrap();
    app.press_keys(["Down", "e", "Ctrl+u"]).unwrap();
    for ch in other_song.to_string_lossy().chars() {
        app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
            .unwrap();
    }
    app.press_keys(["Enter", "Enter"]).unwrap();
    assert!(app.bindings().confirming());
    let other_target = other_song.clone();
    race_io.arm_once(move |_| {
        std::fs::write(&other_target, b"competing hub save").unwrap();
    });
    assert!(app.press_key("y").is_err());
    assert_eq!(std::fs::read(&other_song).unwrap(), b"competing hub save");
    app.press_key("Esc").unwrap();

    // 2. Preset & MIDI profile confirm-replace abort when destination changes right before publish.
    app.studio(StudioCommand::FileHub(cadence_app::FileHubTarget::Tab(
        FileHubTab::Save,
    )))
    .unwrap();
    app.press_keys(["Down", "Down", "Down", "e", "Ctrl+u"])
        .unwrap();
    for ch in preset_path.to_string_lossy().chars() {
        app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
            .unwrap();
    }
    app.press_keys(["Enter", "Enter"]).unwrap();
    assert!(app.bindings().confirming());
    let preset_target = preset_path.clone();
    race_io.arm_once(move |_| {
        std::fs::write(&preset_target, b"competing preset").unwrap();
    });
    assert!(app.press_key("y").is_err());
    assert_eq!(std::fs::read(&preset_path).unwrap(), b"competing preset");
    app.press_key("Esc").unwrap();

    app.studio(StudioCommand::FileHub(cadence_app::FileHubTarget::Tab(
        FileHubTab::Save,
    )))
    .unwrap();
    app.press_keys(["Down", "Down", "Down", "Down", "e", "Ctrl+u"])
        .unwrap();
    for ch in profile_path.to_string_lossy().chars() {
        app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
            .unwrap();
    }
    app.press_keys(["Enter", "Enter"]).unwrap();
    assert!(app.bindings().confirming());
    let profile_target = profile_path.clone();
    race_io.arm_once(move |_| {
        std::fs::write(&profile_target, b"competing profile").unwrap();
    });
    assert!(app.press_key("y").is_err());
    assert_eq!(std::fs::read(&profile_path).unwrap(), b"competing profile");
    app.press_key("Esc").unwrap();

    // 3. Groove bank confirm-replace aborts if destination mutates right before publish.
    let filter_id = app.document().project().master.chain.last().unwrap().id;
    app.studio(StudioCommand::OpenEffect(filter_id)).unwrap();
    app.studio(StudioCommand::SaveFilterGroove).unwrap();
    app.press_key("Ctrl+u").unwrap();
    for ch in "12 Racing".chars() {
        app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
            .unwrap();
    }
    app.press_key("Enter").unwrap();
    assert!(app.bindings().confirming());
    let groove_target = groove_path.clone();
    race_io.arm_once(move |_| {
        std::fs::write(&groove_target, b"competing groove bank").unwrap();
    });
    assert!(app.press_key("y").is_err());
    assert_eq!(
        std::fs::read(&groove_path).unwrap(),
        b"competing groove bank"
    );
    app.press_key("Esc").unwrap();
    app.press_key("Esc").unwrap();

    // 4. RIFF metadata writeback guards concurrent write, shortened WAVs, bundled roots, and symlinks.
    app.author(cadence_app::RackOp::CreateRack {
        name: "Smp".into(),
        role: cadence_core::mixer::RackRole::Voice,
        sound: Some(cadence_app::workflow::SoundChoice::Template(
            cadence_core::rack::RackTemplate::Sampler,
        )),
    })
    .unwrap();
    let smp_rack = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.author(cadence_app::RackOp::ZoneSetSample {
        rack: Some(smp_rack),
        path: "./samples/hit.wav".into(),
    })
    .unwrap();
    let (zone, module) = app
        .document()
        .project()
        .voice_rack(smp_rack)
        .unwrap()
        .voice_patch()
        .unwrap()
        .sampler_modules()
        .next()
        .map(|(z, _, m, _)| (z, m))
        .unwrap();

    // 4a. Concurrent mutation between read/decode and write_atomic aborts and preserves competing bytes.
    let wav_target = sample_path.clone();
    race_io.arm_once(move |_| {
        std::fs::write(&wav_target, b"competing wav").unwrap();
    });
    assert!(app
        .session(cadence_app::SessionOp::WriteSampleRiffMetadata {
            rack: smp_rack,
            zone,
            module,
        })
        .is_err());
    assert_eq!(std::fs::read(&sample_path).unwrap(), b"competing wav");

    // 4b. Externally shortened WAV refuses stale cached frame/meta splice.
    let shorter_wav =
        encode_wav_with_metadata_bytes(&[0.5_f32; 16], None, 24_000, &SampleMetadata::default())
            .unwrap();
    std::fs::write(&sample_path, &shorter_wav).unwrap();
    assert!(app
        .session(cadence_app::SessionOp::WriteSampleRiffMetadata {
            rack: smp_rack,
            zone,
            module,
        })
        .is_err());
    assert_eq!(std::fs::read(&sample_path).unwrap(), shorter_wav);

    // 4c. Sample inside bundled presets directory is refused by resolve_output_path.
    app.author(cadence_app::RackOp::ZoneSetSample {
        rack: Some(smp_rack),
        path: "./bundled/presets/factory_hit.wav".into(),
    })
    .unwrap();
    assert!(app
        .session(cadence_app::SessionOp::WriteSampleRiffMetadata {
            rack: smp_rack,
            zone,
            module,
        })
        .is_err());

    // 4d. SaveBundle rejects bundled_presets_dir and symlinked parent directories.
    assert!(app
        .session(cadence_app::SessionOp::SaveBundle {
            dir: bundled.join("presets/exported"),
        })
        .is_err());
    #[cfg(unix)]
    {
        let linked_parent = root.join("linked_out");
        let real_other = root.join("real_other");
        std::fs::create_dir(&real_other).unwrap();
        std::os::unix::fs::symlink(&real_other, &linked_parent).unwrap();
        assert!(app
            .session(cadence_app::SessionOp::SaveBundle {
                dir: linked_parent.join("bundle"),
            })
            .is_err());
        assert_eq!(std::fs::read_dir(&real_other).unwrap().count(), 0);

        let linked_wav = root.join("samples/linked_hit.wav");
        std::fs::write(&sample_path, &wav_bytes).unwrap();
        std::os::unix::fs::symlink(&sample_path, &linked_wav).unwrap();
        app.author(cadence_app::RackOp::ZoneSetSample {
            rack: Some(smp_rack),
            path: "./samples/linked_hit.wav".into(),
        })
        .unwrap();
        assert!(app
            .session(cadence_app::SessionOp::WriteSampleRiffMetadata {
                rack: smp_rack,
                zone,
                module,
            })
            .is_err());
        assert!(linked_wav.is_symlink());
    }
    let _ = EffectKindTag::Filter;
    let _ = RackRef::Master;
}

#[test]
fn case_insensitive_aliases_protect_config_open_project_and_bundled_presets() {
    use cadence_core::config::UserConfig;
    use cadence_core::mixer::LiveFlags;

    // 1. Virtual case-insensitive filesystem mode (exercises logic identically on Linux & macOS).
    let io = Arc::new(MemoryHostIo::new("/Studio"));
    io.set_case_insensitive(true);
    io.set_bundled_root("/Studio/Bundled");
    io.insert_document("/Studio/song.json", Project::demo(), LiveFlags::default());

    let mut app = App::start_session(
        cadence_app::SessionSource::Open("/Studio/song.json".into()),
        io.clone(),
        &UserConfig::default(),
        Vec::new(),
        cadence_app::SampleRoots::Only(Vec::new()),
    )
    .unwrap();

    // Non-existent CONFIG.JSON collides with config.json on case-insensitive storage.
    assert!(app
        .durable_document()
        .resolve_output_path(Path::new("/Studio/CONFIG.JSON"))
        .is_err());
    // Open project SONG.JSON is refused as non-project output.
    assert!(app
        .durable_document()
        .resolve_output_path(Path::new("/Studio/SONG.JSON"))
        .is_err());
    // Bundled presets subtree with mixed case (even pending subdirectories) is refused.
    assert!(app
        .durable_document()
        .resolve_output_path(Path::new("/Studio/BUNDLED/PRESETS/NewPack/lead.json"))
        .is_err());
    assert!(app
        .session(cadence_app::SessionOp::SaveBundle {
            dir: PathBuf::from("/Studio/bundled/PRESETS/exported"),
        })
        .is_err());
    // File Hub Save with SONG.JSON recognizes it as the open project rather than prompting Replace.
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 121.0 })
        .unwrap();
    app.studio(StudioCommand::FileHub(cadence_app::FileHubTarget::Tab(
        FileHubTab::Save,
    )))
    .unwrap();
    app.press_keys(["Down", "e", "Ctrl+u"]).unwrap();
    for ch in "/Studio/SONG.JSON".chars() {
        app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
            .unwrap();
    }
    app.press_keys(["Enter", "Enter"]).unwrap();
    assert!(
        !app.bindings().confirming(),
        "Saving to SONG.JSON on case-insensitive FS must recognize the open project"
    );
    assert!(!app.document().dirty());

    // 2. Real OS tempdir check (verifies live APFS / NTFS behavior when host volume is case-insensitive).
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    if cadence_core::store::is_case_insensitive_path(&root) {
        let bundled = root.join("bundled");
        let song = root.join("song.json");
        cadence_formats::project::save_document(&song, &Project::demo(), &LiveFlags::default())
            .unwrap();
        let disk_io = Arc::new(RaceHostIo::new(
            common::test_os_host_io(),
            root.clone(),
            Some(bundled.clone()),
        ));
        let disk_app = App::start_session(
            cadence_app::SessionSource::Open(song),
            disk_io,
            &UserConfig::default(),
            Vec::new(),
            cadence_app::SampleRoots::Only(Vec::new()),
        )
        .unwrap();
        assert!(disk_app
            .durable_document()
            .resolve_output_path(&root.join("CONFIG.JSON"))
            .is_err());
        assert!(disk_app
            .durable_document()
            .resolve_output_path(&root.join("SONG.JSON"))
            .is_err());
        assert!(disk_app
            .durable_document()
            .resolve_output_path(&bundled.join("PRESETS/Pending/evil.json"))
            .is_err());
    }
}
