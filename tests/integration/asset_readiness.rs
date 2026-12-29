use crate::common;
use cadence_core::store::Destination;

use cadence_app::{workflow::SoundChoice, Action, App, PlacedSound};
use cadence_core::{
    material::{PhaseMode, Project, VoiceSlots},
    mixer::{OutParam, RackRef, RackRole},
    music::{NoteEvent, Pitch},
    params::{ParamRef, RackParam},
    rack::{module_sample_key, RackTemplate},
    sampler::SampleLibrary,
};
use cadence_formats::project::load_project;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn sampled_project(path: &str) -> Project {
    let mut app = App::new_in_memory(Project::empty(), "unused.json".into()).unwrap();
    app.apply(Action::PlacedLane {
        name: "Tone".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Sampler)),
        length_steps: 4,
        events: vec![NoteEvent::note(0, Pitch::degree(1))],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let id = app.project().racks[0].id;
    let mut patch = app.project().voice_patch(id).unwrap().clone();
    for (_, _, smp) in patch.sampler_modules_mut() {
        smp.path = Some(path.into());
    }
    app.apply(Action::SetRackPatch { rack: id, patch }).unwrap();
    app.project().clone()
}
fn save(project: &Project, path: &Path) {
    cadence_formats::project::save_document(
        &Destination::unused(path),
        project,
        &cadence_core::material::LiveFlags::default(),
    )
    .unwrap();
}
fn tone(path: &Path) {
    common::write_sine_wav(path, 1, 8_000, 800, 220.0, 0.61);
}
fn check(path: &Path, cwd: &Path) -> std::process::Output {
    common::cadence(cwd)
        .arg("--project")
        .arg(path)
        .arg("--sample-roots-only")
        .arg("--check")
        .output()
        .unwrap()
}

#[test]
fn a_musicians_own_presets_win_and_a_render_plays_the_grooves_the_editor_does() {
    use cadence_formats::filter_grooves::{load_filter_grooves_for, save_filter_grooves_file};
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let bank = |folder: &str| {
        let presets = root.join(folder);
        fs::create_dir_all(&presets).unwrap();
        let path = presets.join("filter_grooves.json");
        let neutral = cadence_core::filter_patterns::FilterEnvPreset::neutral(1);
        save_filter_grooves_file(&path, &[neutral]).unwrap();
        (presets, path)
    };
    let ((own, own_grooves), (_, song_grooves)) = (bank("own"), bank("song/presets"));
    let config = cadence_core::config::UserConfig {
        preset_dirs: vec![own.display().to_string()],
        ..Default::default()
    };
    let shipped = cadence_formats::resources::bundled_root().unwrap();
    let shipped = shipped.join("presets").canonicalize().unwrap();
    let shipped_grooves = shipped.join("filter_grooves.json");

    for (song, grooves) in [
        // Running from the source folder puts a song that was never saved beside the shipped presets.
        (PathBuf::from("cadence-project.json"), &shipped_grooves),
        (shipped.with_file_name("untitled.json"), &shipped_grooves),
        (root.join("song/song.json"), &song_grooves),
        (root.join("elsewhere.json"), &own_grooves),
    ] {
        let roots = cadence_formats::presets::default_preset_roots(&[], Some(&song), &config);
        let place = |folder| roots.iter().position(|root| root == folder).unwrap();
        assert!(place(&own) < place(&shipped), "{}", song.display());

        let render = load_filter_grooves_for(&song, &roots);
        let library = SampleLibrary::from_roots_only(&[], Some(&song));
        let mut editor = common::app_with_os_io(Project::empty(), song.clone(), library);
        editor.apply_config(config.clone()).unwrap();
        for bank in [&render, editor.filter_grooves()] {
            // The File Hub names this folder, so it is the full one.
            assert_eq!(
                bank.source_path(),
                Some(grooves.as_path()),
                "{}",
                song.display()
            );
        }
    }
}

#[test]
fn songs_and_controllers_are_remembered_only_beside_the_settings_the_host_was_given() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let (song, settings) = (root.join("song.json"), root.join("own/config.json"));
    let mut app = App::with_host_io(
        Project::empty(),
        Default::default(),
        song.clone(),
        SampleLibrary::from_roots_only(&[], Some(&song)),
        cadence::host::FormatsHostIo::os(settings.clone()),
    )
    .unwrap();
    app.apply_config(Default::default()).unwrap();
    app.apply(Action::Save {
        to: Destination::unused(song.clone()),
    })
    .unwrap();
    let saved = cadence_formats::config::load_user_config_from(&settings).unwrap();
    assert_eq!(saved.recent_projects, [song]);

    app.open_file_hub_for_midi_profile_save();
    app.press_keys(["Enter"]).unwrap();
    let controllers = fs::read_dir(settings.with_file_name("controllers")).unwrap();
    assert_eq!(controllers.count(), 1);
}

#[cfg(unix)]
#[test]
fn a_linked_song_plays_and_saves_with_the_samples_beside_the_real_one() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let (kept, desk) = (root.join("songs/kept"), root.join("desk"));
    fs::create_dir_all(&kept).unwrap();
    fs::create_dir(&desk).unwrap();
    tone(&kept.join("samples/tone.wav"));
    let song = kept.join("project.json");
    save(&sampled_project("samples/tone.wav"), &song);
    let link = desk.join("project.json");
    std::os::unix::fs::symlink("../songs/kept/project.json", &link).unwrap();
    assert!(check(&link, &root).status.success());

    let library = SampleLibrary::from_roots_only(&[], Some(&link));
    let mut app = common::app_with_os_io(load_project(&link).unwrap(), link.clone(), library);
    app.apply(Action::SetTempo { bpm: 97.0 }).unwrap();
    app.apply(Action::Save {
        to: Destination::unused(link.clone()),
    })
    .unwrap();
    assert!(link.is_symlink());
    let tempo = cadence_core::domain::Bpm::new(97.0).unwrap();
    assert_eq!(load_project(&song).unwrap().bpm, tempo);
    for path in [&song, &link] {
        assert!(check(path, &root).status.success(), "{}", path.display());
    }

    // The song's own presets come along too.
    let presets = kept.join("presets");
    fs::create_dir(&presets).unwrap();
    let config = cadence_core::config::UserConfig::default();
    let roots = cadence_formats::presets::default_preset_roots(&[], Some(&link), &config);
    assert_eq!(roots[0], presets);

    // A bundle holds its own song and samples, and never writes into another one's.
    let read = |name| fs::read(kept.join(name)).unwrap();
    let before = (read("project.json"), read("samples/tone.wav"));
    let pack = root.join("pack");
    fs::create_dir(&pack).unwrap();
    std::os::unix::fs::symlink(kept.join("samples"), pack.join("samples")).unwrap();
    for folder in [&desk, &pack] {
        let to = Destination::replacing(folder);
        assert!(app.apply(Action::SaveBundle { to }).is_err());
    }
    fs::remove_file(pack.join("samples")).unwrap();
    fs::create_dir(pack.join("samples")).unwrap();
    let linked = pack.join("samples/tone.wav");
    std::os::unix::fs::symlink(kept.join("samples/tone.wav"), &linked).unwrap();
    // A copy that fails partway, as reading a folder does, leaves only what was there.
    assert!(cadence_core::store::StagedFile::copy_of(&kept, &linked).is_err());
    assert!(linked.is_symlink());
    assert_eq!(fs::read_dir(pack.join("samples")).unwrap().count(), 1);
    app.apply(Action::SaveBundle {
        to: Destination::unused(&pack),
    })
    .unwrap();
    assert!(linked.is_file() && !linked.is_symlink());
    assert_eq!((read("project.json"), read("samples/tone.wav")), before);
}

#[test]
fn missing_required_asset_reports_readiness_and_preserves_export_destination() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("project.json");
    save(&sampled_project("./assets/missing-tone.wav"), &path);
    let checked = check(&path, folder.path());
    assert!(!checked.status.success());
    let summary: serde_json::Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(summary["valid"], true);
    assert_eq!(summary["ready"], false);
    assert_eq!(summary["nodes"], 1);
    assert_eq!(summary["racks"], 1);
    assert_eq!(summary["voice_racks"], 1);
    assert_eq!(summary["lanes"], 1);
    assert!(summary.get("patterns").is_none());
    assert!(summary.get("parts").is_none());
    assert_eq!(
        summary["sample_issues"][0]["path"],
        "./assets/missing-tone.wav"
    );
    let output = folder.path().join("take.wav");
    fs::write(&output, b"keep this existing take").unwrap();
    let rendered = common::cadence(folder.path())
        .arg("--project")
        .arg(&path)
        .arg("--sample-roots-only")
        .arg("--render")
        .arg(&output)
        .args(["--bars", "1"])
        .output()
        .unwrap();
    assert!(!rendered.status.success());
    assert!(String::from_utf8_lossy(&rendered.stderr).contains("missing-tone.wav"));
    assert_eq!(fs::read(output).unwrap(), b"keep this existing take");
}

#[test]
fn portable_relative_assets_do_not_fall_back_to_a_different_library_file() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().join("moved");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("project.json");
    save(&sampled_project("./tone.wav"), &path);
    tone(&dir.join("tone.wav"));
    assert!(check(&path, folder.path()).status.success());
    fs::remove_file(dir.join("tone.wav")).unwrap();
    assert!(!check(&path, folder.path()).status.success());
}

fn open_sampled_project(path: &Path, roots: &[PathBuf]) -> App {
    common::app_with_os_io(
        load_project(path).unwrap(),
        path.to_path_buf(),
        SampleLibrary::from_roots_only(roots, Some(path)),
    )
}

#[test]
fn open_starts_clean_with_its_own_samples_and_empty_history() {
    let folder = tempfile::tempdir().unwrap();
    let base = folder.path().canonicalize().unwrap();
    let first = base.join("first/project.json");
    let second = base.join("second/project.json");
    let project = sampled_project("./tone.wav");
    for (path, frames) in [(&first, 800), (&second, 1600)] {
        common::write_sine_wav(
            &path.with_file_name("tone.wav"),
            1,
            8000,
            frames,
            220.0,
            0.61,
        );
        save(&project, path);
    }
    let mut app = open_sampled_project(&first, &[]);
    let key = module_sample_key(project.racks[0].id, 1, 1);
    assert_eq!(app.rack_sample(key).unwrap().frames, 800);

    // Leave both an undo and a redo available in the first project.
    app.apply(Action::SetTempo { bpm: 137.0 }).unwrap();
    app.press_keys(["Ctrl+s"]).unwrap();
    app.apply(Action::SetTempo { bpm: 143.0 }).unwrap();
    app.apply(Action::Undo).unwrap();
    assert!(!app.dirty());

    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(8);
    let opened = app
        .apply(Action::Load {
            path: second.clone(),
        })
        .unwrap();
    assert!(opened.project_boundary);
    let take = app.current_take().unwrap().compile(0).unwrap();
    assert_eq!(app.prepare_take_samples(&take).unwrap()[0][0].1.frames, 800);
    let revision = app.revision();
    for action in [Action::Undo, Action::Redo] {
        assert!(!app.apply(action).unwrap().changed);
        assert_eq!(app.revision(), revision);
        assert!(!app.dirty());
        assert_eq!(app.project(), &project);
        assert_eq!(app.document().save_path(), &second);
        let sample = app.rack_sample(key).unwrap();
        assert_eq!(sample.frames, 1600);
        assert_eq!(
            sample.resolved_path.canonicalize().unwrap(),
            second.with_file_name("tone.wav")
        );
    }
}

#[test]
fn load_undo_redo_and_save_as_keep_the_correct_asset_origin() {
    let folder = tempfile::tempdir().unwrap();
    let base = folder.path().canonicalize().unwrap();
    let source = base.join("source");
    let copy = base.join("copy");
    fs::create_dir(&copy).unwrap();
    let original = source.join("project.json");
    let destination = copy.join("project.json");
    let low = ("low.wav", 800);
    let middle = ("middle.wav", 1200);
    let high = ("high.wav", 1600);
    for ((name, frames), hz) in [(low, 220.0), (middle, 330.0), (high, 440.0)] {
        common::write_sine_wav(&source.join(name), 1, 8000, frames, hz, 0.61);
    }
    let project = sampled_project("./low.wav");
    save(&project, &original);
    let mut app = open_sampled_project(&original, &[]);
    let rack = project.racks[0].id;
    let key = module_sample_key(rack, 1, 1);
    for (name, _) in [middle, high] {
        app.apply(Action::ZoneSetSample {
            rack: Some(rack),
            path: format!("./{name}"),
        })
        .unwrap();
    }
    app.apply(Action::Undo).unwrap();
    assert!(app.dirty());
    assert_eq!(app.rack_sample(key).unwrap().frames, middle.1);
    // A directory cannot be overwritten by the project file. A failed
    // save must not move either side of the history or the current sample.
    assert!(app
        .apply(Action::Save {
            to: Destination::unused(copy.clone())
        })
        .is_err());
    assert!(app.dirty());
    assert_eq!(app.document().save_path(), &original);
    assert_eq!(app.document().asset_base(), &source);
    assert_eq!(app.rack_sample(key).unwrap().frames, middle.1);
    app.apply(Action::Save {
        to: Destination::unused(destination.clone()),
    })
    .unwrap();

    let check_copy = |app: &App, (name, frames): (&str, usize), dirty| {
        assert_eq!(app.dirty(), dirty);
        assert_eq!(app.document().save_path(), &destination);
        assert_eq!(app.document().asset_base(), &copy);
        let (_, _, _, sampler) = app
            .project()
            .voice_patch(rack)
            .unwrap()
            .sampler_modules()
            .next()
            .unwrap();
        let locator = Path::new(sampler.path.as_deref().unwrap());
        assert!(locator.is_relative());
        assert_eq!(
            copy.join(locator).canonicalize().unwrap(),
            source.join(name)
        );
        app.ensure_samples_ready().unwrap_or_else(|error| {
            panic!("Expected {name} at revision {}: {error}", app.revision())
        });
        let sample = app.rack_sample(key).unwrap();
        assert_eq!(sample.frames, frames);
        assert_eq!(
            sample.resolved_path.canonicalize().unwrap(),
            source.join(name)
        );
        assert!(!copy.join(name).exists());
    };
    check_copy(&open_sampled_project(&destination, &[]), middle, false);
    check_copy(&app, middle, false);
    for (action, sample, dirty) in [
        (Action::Undo, low, true),
        (Action::Redo, middle, false),
        (Action::Redo, high, true),
    ] {
        let step = app.apply(action).unwrap();
        assert!(step.changed && !step.project_boundary);
        check_copy(&app, sample, dirty);
    }

    app.press_keys(["Ctrl+s"]).unwrap();
    check_copy(&app, high, false);
    check_copy(&open_sampled_project(&destination, &[]), high, false);
    assert_eq!(load_project(&original).unwrap(), project);
    app.apply(Action::Undo).unwrap();
    check_copy(&app, middle, true);
    app.apply(Action::Redo).unwrap();
    check_copy(&app, high, false);
}

#[test]
fn save_as_keeps_the_catalog_sample_when_the_destination_has_the_same_filename() {
    let folder = tempfile::tempdir().unwrap();
    let base = folder.path().canonicalize().unwrap();
    let original = base.join("A/project.json");
    let destination = base.join("B/project.json");
    let roots = [base.join("library")];
    let source = roots[0].join("tone.wav");
    tone(&source);
    common::write_sine_wav(
        &destination.with_file_name("tone.wav"),
        1,
        8000,
        1600,
        440.0,
        0.61,
    );
    let project = sampled_project("tone.wav");
    save(&project, &original);
    let key = module_sample_key(project.racks[0].id, 1, 1);
    let assert_catalog_tone = |app: &App| {
        app.ensure_samples_ready().unwrap();
        let sample = app.rack_sample(key).unwrap();
        assert_eq!(sample.resolved_path.canonicalize().unwrap(), source);
        assert_eq!(sample.frames, 800);
    };
    let mut app = open_sampled_project(&original, &roots);
    assert_catalog_tone(&app);
    app.apply(Action::Save {
        to: Destination::unused(destination.clone()),
    })
    .unwrap();
    assert_catalog_tone(&app);
    assert_catalog_tone(&open_sampled_project(&destination, &roots));
}

#[test]
fn save_as_through_a_parent_component_preserves_present_and_missing_samples() {
    for (project_path, locator, present) in [
        ("A/project.json", "./tone.wav", true),
        ("A/song/project.json", "../tone.wav", false),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let base = folder.path().canonicalize().unwrap();
        let original = base.join(project_path);
        let destination = base.join("A/../B/project.json");
        let source = base.join("A/tone.wav");
        if present {
            tone(&source);
        }
        let project = sampled_project(locator);
        save(&project, &original);
        let key = module_sample_key(project.racks[0].id, 1, 1);
        let mut app = open_sampled_project(&original, &[]);
        assert_eq!(app.ready(), present);
        assert!(!base.join("B").exists());
        app.apply(Action::Save {
            to: Destination::unused(destination),
        })
        .unwrap();
        assert_eq!(app.ready(), present);
        assert_eq!(load_project(&original).unwrap(), project);

        if !present {
            tone(&source);
        }
        let reopened = open_sampled_project(&base.join("B/project.json"), &[]);
        reopened.ensure_samples_ready().unwrap();
        let sample = reopened.rack_sample(key).unwrap();
        assert_eq!(sample.resolved_path.canonicalize().unwrap(), source);
    }
}

#[test]
fn save_as_keeps_the_samples_heard_before_and_after_a_queued_song_change() {
    use cadence_core::material::{Boundary, Edit, EditTiming};
    for arm_before in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let original = base.join("A/project.json");
        let copy = base.join("B/project.json");
        for (name, frames) in [("low.wav", 800), ("high.wav", 1600)] {
            common::write_sine_wav(&original.with_file_name(name), 1, 8000, frames, 220.0, 0.61);
            common::write_sine_wav(&copy.with_file_name(name), 1, 8000, 3200, 440.0, 0.61);
        }
        let mut project = sampled_project("./low.wav");
        project.timing.edits = EditTiming::Launch;
        project.timing.launch = Boundary::Bar;
        project.end = cadence_core::music::EndRule::Loop;
        save(&project, &original);
        let mut app = open_sampled_project(&original, &[]);
        let rack = project.racks[0].id;
        let journals = base.join("takes");
        app.set_session_takes_dir(journals.clone());
        app.apply(Action::SetTakeArmed { armed: arm_before })
            .unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(4);
        app.apply(Action::ZoneSetSample {
            rack: Some(rack),
            path: "./high.wav".into(),
        })
        .unwrap();
        let voice = app.project().voice_patch(rack).unwrap().clone();
        app.apply(Action::Transaction {
            edits: vec![
                Edit::UpdateRackVoice { id: rack, voice },
                Edit::RenameProject {
                    title: "Refrain".into(),
                },
            ],
        })
        .unwrap();
        app.advance(1);
        let pending = app.live_state().pending;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].at, 16);
        if arm_before {
            let prior = app.active_take_path().unwrap().to_path_buf();
            let before =
                cadence_formats::take::write_take_jsonl(&app.current_take().unwrap()).unwrap();
            let blocked = copy.with_file_name("directory.json");
            fs::create_dir(&blocked).unwrap();
            assert!(app
                .apply(Action::Save {
                    to: Destination::unused(blocked)
                })
                .is_err());
            assert_eq!(app.active_take_path().unwrap(), prior);
            assert_eq!(app.document().save_path(), &original);
            assert_eq!(app.live_state().pending, pending);
            assert_eq!(
                cadence_formats::take::write_take_jsonl(&app.current_take().unwrap()).unwrap(),
                before
            );
            assert_eq!(fs::read_dir(&journals).unwrap().count(), 1);
        }
        app.apply(Action::Save {
            to: Destination::unused(copy.clone()),
        })
        .unwrap();
        assert_eq!(app.live_state().pending, pending);
        assert_eq!(app.sample_bank()[0].1.frames, 1600);
        if !arm_before {
            app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        }
        app.advance(17);
        assert_eq!(app.live().heard(), app.project());
        assert_eq!(app.live().heard().title.as_str(), "Refrain");
        let check_take = |app: &mut App| {
            let take = app.current_take().unwrap();
            let states = take.states().unwrap();
            assert_eq!(
                states.last().unwrap().1.project.as_ref(),
                app.live().heard()
            );
            let scores = take.compile(0).unwrap();
            let banks = app.prepare_take_samples(&scores).unwrap();
            let frames: Vec<_> = banks.iter().map(|bank| bank[0].1.frames).collect();
            assert_eq!(
                frames,
                if arm_before {
                    vec![800, 1600]
                } else {
                    vec![1600]
                }
            );
        };
        check_take(&mut app);
        app.apply(Action::Stop).unwrap();
        app.apply(Action::Save {
            to: Destination::unused(base.join("C/project.json")),
        })
        .unwrap();
        check_take(&mut app);
    }
}

#[test]
fn unused_missing_instruments_do_not_block_render_but_scheduling_them_does() {
    let folder = tempfile::tempdir().unwrap();
    let mut project = sampled_project("./absent.wav");
    project.nodes[0].name = Some("Tone".into());
    let placement = project.lanes[0].placements.remove(0);
    let proj_path = folder.path().join("project.json");
    let lib = SampleLibrary::from_roots_only(&[], Some(&proj_path));
    let mut app = common::app_with_os_io(project, proj_path, lib);
    assert_eq!(app.sample_issues().len(), 1);
    assert!(app.ready());
    let lane = app.project().lanes[0].id;
    app.apply(Action::Edit {
        edit: cadence_core::material::Edit::PutPlacement { lane, placement },
    })
    .unwrap();
    assert!(!app.ready());
    app.apply(Action::Undo).unwrap();
    assert!(app.ready());
}

#[test]
fn explicit_reopen_reloads_repaired_or_corrupt_sample_data() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("project.json");
    let sample = folder.path().join("tone.wav");
    let project = sampled_project("./tone.wav");
    save(&project, &path);
    tone(&sample);
    let lib = SampleLibrary::from_roots_only(&[], Some(&path));
    let mut app = common::app_with_os_io(project, path.clone(), lib);
    app.ensure_samples_ready().unwrap();
    fs::write(&sample, b"corrupt replacement").unwrap();
    app.apply(Action::Load { path: path.clone() }).unwrap();
    assert!(!app.ready());
    tone(&sample);
    app.apply(Action::Load { path }).unwrap();
    assert!(app.ready());
    let id = app.project().racks[0].id;
    let mut patch = app.project().voice_patch(id).unwrap().clone();
    for (_, _, smp) in patch.sampler_modules_mut() {
        smp.path = Some("./missing.wav".into());
    }
    app.apply(Action::SetRackPatch { rack: id, patch }).unwrap();
    assert!(!app.ready());
    app.apply(Action::Undo).unwrap();
    assert!(app.ready());
}

#[test]
fn hot_path_parameter_edits_skip_sample_resync_and_save_as_relativizes_rack_zone_paths() {
    // 1. Hot-path synth parameter & Out fader edits do not trigger SampleBank resync.
    let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
    let synth_id = app
        .project()
        .voice_racks()
        .find(|r| !r.voice_patch().unwrap().has_samplers())
        .unwrap()
        .id;
    let out_synth = app
        .apply(Action::SetParam {
            address: ParamRef::Rack {
                rack: synth_id,
                param: RackParam::Cutoff,
            },
            value: 1_200.0,
        })
        .unwrap();
    assert!(out_synth.changed, "Rack param edit must mutate state");
    assert!(!out_synth.samples_changed);

    let out_fader = app
        .apply(Action::SetParam {
            address: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Gain,
            },
            value: 0.65,
        })
        .unwrap();
    assert!(out_fader.changed, "Out fader edit must mutate gain");
    assert!(!out_fader.samples_changed);

    // 2. Save As across directories re-relativizes Rack zone Sampler paths cleanly.
    let dir = tempfile::tempdir().unwrap();
    let samples_dir = dir.path().join("samples");
    let sub_a = dir.path().join("sub_a");
    let sub_b = dir.path().join("sub_b").join("nested");
    fs::create_dir_all(&samples_dir).unwrap();
    fs::create_dir_all(&sub_a).unwrap();
    fs::create_dir_all(&sub_b).unwrap();
    tone(&samples_dir.join("snare.wav"));

    let orig_path = sub_a.join("orig.json");
    let lib = SampleLibrary::from_roots_only(&[], Some(&orig_path));
    let mut save_app = common::app_with_os_io(Project::demo(), orig_path, lib);
    save_app
        .apply(Action::CreateRack {
            name: "KitRel".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(RackTemplate::Kit)),
        })
        .unwrap();
    let kit_id = save_app
        .project()
        .voice_racks()
        .find(|r| r.name == "KitRel")
        .unwrap()
        .id;
    save_app
        .apply(Action::ZoneAdd {
            rack: Some(kit_id),
            name: Some("Snare".into()),
            midi: Some(38),
            sample_path: None,
        })
        .unwrap();
    save_app
        .apply(Action::ZoneSetSample {
            rack: Some(kit_id),
            path: "../samples/snare.wav".into(),
        })
        .unwrap();
    let save_path = sub_b.join("saved_kit.json");
    save_app
        .apply(Action::Save {
            to: Destination::unused(save_path.clone()),
        })
        .unwrap();
    let raw_json = fs::read_to_string(&save_path).unwrap();
    assert!(
        raw_json.contains("../../samples/snare.wav"),
        "Rack zone Sampler path must re-relativize on Save As across dirs, got json snippet: {}",
        raw_json
            .lines()
            .filter(|l| l.contains("snare.wav"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn a_standalone_kit_plays_its_sample_through_the_chooser_and_silent_host() {
    use cadence_core::{
        presets::{PresetCatalog, PresetEntry},
        rack::{RackPatch, RackZone},
    };
    use cadence_engine::audio::AudioRuntime;
    use std::time::{Duration, Instant};
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let path = root.join("song.json");
    let kit_dir = root.join("kit");
    fs::create_dir(&kit_dir).unwrap();
    tone(&kit_dir.join("hit.wav"));
    common::write_sine_wav(&root.join("hit.wav"), 1, 8000, 800, 220., 0.);
    let mut app = common::app_with_os_io(
        Project::empty(),
        path.clone(),
        SampleLibrary::from_roots_only(&[], Some(&path)),
    );
    let mut patch = RackPatch::default_sampler();
    patch.panel_pins.clear();
    patch.zones = vec![
        RackZone::sample_pad(1, "Kick", 36, "./hit.wav"),
        RackZone::sample_pad(2, "Snare", 38, "./other.wav"),
    ];
    app.set_preset_catalog(PresetCatalog::from_entries(
        vec![],
        vec![PresetEntry {
            id: "tuned".into(),
            name: "Tuned".into(),
            category: Some("Kit".into()),
            path: kit_dir.join("tuned.json"),
            patch,
        }],
        vec![],
    ));
    let mut rt =
        AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
            .unwrap();
    let play = app.apply(Action::Play { playing: true }).unwrap();
    cadence::host::apply_outcome(&mut app, Some(&mut rt), &play).unwrap();
    for key in [
        "Ctrl+n", "i", "Enter", "d", "/", "t", "u", "n", "e", "d", "Tab", "A",
    ] {
        let out = app.press_keys([key]).unwrap().pop().unwrap();
        cadence::host::apply_outcome(&mut app, Some(&mut rt), &out).unwrap();
    }
    let start = Instant::now();
    loop {
        let out = app.poll_browser_updates().unwrap();
        cadence::host::apply_outcome(&mut app, Some(&mut rt), &out).unwrap();
        let snap = rt.snapshot();
        if snap.peak > 0.01 && snap.playing {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(3), "{}", app.status());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.project().racks.is_empty());
    assert!(app.sample_bank().is_empty());
    assert!(!app.dirty());
    assert_eq!(app.revision(), 0);
    let out = app.press_keys(["Ctrl+Enter"]).unwrap().pop().unwrap();
    cadence::host::apply_outcome(&mut app, Some(&mut rt), &out).unwrap();
    let key = module_sample_key(app.project().racks[0].id, 1, 1);
    assert_eq!(
        app.rack_sample(key).unwrap().resolved_path,
        kit_dir.join("hit.wav")
    );
}
