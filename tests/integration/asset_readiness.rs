use crate::common;
use cadence_app::FileLookup;
use cadence_app::StudioCommand;

use cadence_app::{workflow::SoundChoice, App, PlacedSound};
use cadence_core::{
    material::{PhaseMode, Project, VoiceSlots},
    mixer::{OutParam, RackRef, RackRole},
    music::{NoteEvent, Pitch},
    params::{ParamRef, RackParam},
    rack::{module_sample_key, RackTemplate},
    sampler::SampleLibrary,
};
use cadence_formats::project::load_project;
use std::{fs, path::Path, process::Command};

fn sampled_project(path: &str) -> Project {
    let mut app = App::new_in_memory(Project::empty(), "unused.json".into()).unwrap();
    app.author(cadence_app::ScoreEdit::PlacedLane {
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
    let id = app.document().project().racks[0].id;
    let mut patch = app.document().project().voice_patch(id).unwrap().clone();
    for (_, _, smp) in patch.sampler_modules_mut() {
        smp.path = Some(path.into());
    }
    app.author(cadence_app::RackOp::SetRackPatch { rack: id, patch })
        .unwrap();
    app.document().project().clone()
}
fn save(project: &Project, path: &Path) {
    cadence_formats::project::save_document(
        path,
        project,
        &cadence_core::material::LiveFlags::default(),
    )
    .unwrap();
}
fn tone(path: &Path) {
    common::write_sine_wav(path, 1, 8_000, 800, 220.0, 0.61);
}
fn check(path: &Path, cwd: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cadence"))
        .current_dir(cwd)
        .arg("--project")
        .arg(path)
        .arg("--sample-roots-only")
        .arg("--check")
        .output()
        .unwrap()
}

#[test]
fn bundle_reopens_the_authored_media_during_a_trial_in_both_virtual_hosts() {
    use cadence_app::{HostIo, MemoryHostIo};
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let tone_path = dir.path().join("pulse.wav");
    tone(&tone_path);
    let bytes = fs::read(tone_path).unwrap();
    for encoded in [false, true] {
        let fs = Arc::new(MemoryHostIo::new("/music"));
        fs.insert_file("pulse.wav", bytes.clone());
        let host: Arc<dyn HostIo> = if encoded {
            cadence::host::FormatsHostIo::wrap(fs.clone())
        } else {
            fs.clone()
        };
        let project = sampled_project("./pulse.wav");
        let rack = project.lanes[0].rack;
        let lane = project.lanes[0].id;
        let mut app =
            App::new_with_host_io(project.clone(), "/music/source.json".into(), host.clone())
                .unwrap();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.studio(cadence_app::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        if !app.durable_document().preview_active() {
            app.press_key("Down").unwrap();
        }
        assert!(app.durable_document().preview_active());
        app.live(cadence_app::LiveOp::set_lane_muted(lane, true))
            .unwrap();
        fs.insert_file("occupied/project.json", b"unrelated".to_vec());
        assert!(app
            .session(cadence_app::SessionOp::SaveBundle {
                dir: "/music/occupied".into()
            })
            .is_err());
        assert_eq!(fs.read_file("occupied/project.json").unwrap(), b"unrelated");
        assert!(!fs.exists(Path::new("occupied/samples")));
        let report = app
            .session(cadence_app::SessionOp::SaveBundle {
                dir: "/music/copied".into(),
            })
            .unwrap()
            .bundle
            .unwrap();
        assert_eq!(report.samples_copied, 1);
        assert!(app.durable_document().preview_active());
        assert_eq!(app.durable_document().project(), &project);
        assert_eq!(
            fs.read_file(report.samples_dir.join("pulse.wav")).unwrap(),
            bytes
        );
        let (song, flags) = host.load_document(&report.project_path).unwrap();
        assert!(flags.lane_muted(lane));
        let reopened = App::new_with_host_io(song, report.project_path, host).unwrap();
        reopened.ensure_samples_ready().unwrap();
        assert_eq!(
            reopened.assets().resolved().bank()[0].1.resolved_path,
            report.samples_dir.join("pulse.wav")
        );
    }
}

#[test]
fn bundle_relocation_preserves_missing_references_and_shared_sample_identity() {
    use cadence_core::rack::{RackPatch, RackZone};
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    fs::create_dir_all(source.join("drums")).unwrap();
    fs::create_dir_all(source.join("pads")).unwrap();
    let a = source.join("drums/Kick hit.wav");
    let b = source.join("pads/kick_hit.wav");
    tone(&a);
    tone(&b);
    let mut project = sampled_project("./drums/Kick hit.wav");
    let mut kit = RackPatch::default_kit();
    kit.zones = vec![
        RackZone::sample_pad(1, "Shared", 36, "./drums/Kick hit.wav"),
        RackZone::sample_pad(2, "Other", 37, "./pads/kick_hit.wav"),
        RackZone::sample_pad(3, "Missing", 38, "./samples/Kick_hit.wav"),
    ];
    project
        .racks
        .push(cadence_core::mixer::Rack::voice(99, "Kit", kit));
    let path = source.join("song.json");
    let library = SampleLibrary::from_roots_only(&[], Some(&path));
    let mut app = common::app_with_os_io(project.clone(), path, library);
    let target = root.path().join("export");
    app.session(cadence_app::SessionOp::SaveBundle {
        dir: target.clone(),
    })
    .unwrap();
    assert_eq!(app.document().project(), &project);
    assert!(!app.document().dirty());
    assert_eq!(fs::read_dir(target.join("samples")).unwrap().count(), 2);
    assert!(!target.join("samples/Kick_hit.wav").exists());
    fs::rename(&source, root.path().join("away")).unwrap();
    let moved = root.path().join("moved");
    fs::rename(target, &moved).unwrap();
    let song_path = moved.join("project.json");
    let library = SampleLibrary::from_roots_only(&[], Some(&song_path));
    let mut reopened =
        common::app_with_os_io(load_project(&song_path).unwrap(), song_path, library);
    assert_eq!(reopened.assets().resolved().issues().len(), 1);
    assert_eq!(reopened.assets().resolved().issues()[0].key.zone_id, 3);
    let second = reopened
        .session(cadence_app::SessionOp::SaveBundle {
            dir: root.path().join("second"),
        })
        .unwrap()
        .bundle
        .unwrap();
    assert_eq!(second.samples_copied, 2);
    assert_eq!(second.missing_samples, ["./samples/Kick_hit.wav"]);
}

#[test]
fn groove_reload_rejects_a_corrupt_default_without_switching_the_playing_bank() {
    use cadence_app::MemoryHostIo;
    use cadence_core::filter_patterns::{FilterEnvPreset, DEFAULT_GROOVE_BANK_FILE};
    use std::sync::Arc;
    let fs = Arc::new(MemoryHostIo::new("/music"));
    let host = cadence::host::FormatsHostIo::wrap(fs.clone());
    let mut app = App::new_with_host_io(Project::demo(), "/music/song.json".into(), host).unwrap();
    let groove = |id| {
        cadence_formats::filter_grooves::write_filter_grooves_json(&[FilterEnvPreset::neutral(id)])
            .unwrap()
    };
    let external = Path::new("/music/another.json");
    fs.insert_file(external, groove(7));
    app.session(cadence_app::SessionOp::LoadGrooveBank {
        path: external.into(),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    let before = app.playback().audio_score().clone();
    let default = Path::new("/music/presets").join(DEFAULT_GROOVE_BANK_FILE);
    fs.insert_file(&default, b"broken".to_vec());
    assert!(app
        .session(cadence_app::SessionOp::ReloadGrooveBank)
        .is_err());
    assert_eq!(app.assets().filter_grooves().source_path(), Some(external));
    assert_eq!(app.playback().audio_score(), &before);
    fs.insert_file(&default, groove(3));
    app.session(cadence_app::SessionOp::ReloadGrooveBank)
        .unwrap();
    assert_eq!(
        app.assets().filter_grooves().source_path(),
        Some(default.as_path())
    );
    assert!(app.playback().playing());
    assert!(!app.document().dirty());
    let bank = app.assets().filter_grooves().compiled_bank();
    assert!(Arc::ptr_eq(
        &app.playback().audio_score().mixer.filter_grooves,
        &bank
    ));
    assert!(Arc::ptr_eq(
        &app.durable_document().score().mixer.filter_grooves,
        &bank
    ));
    assert!(fs.is_file(external));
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
    let rendered = Command::new(env!("CARGO_BIN_EXE_cadence"))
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

#[test]
fn load_undo_redo_and_save_as_keep_the_correct_asset_origin() {
    let folder = tempfile::tempdir().unwrap();
    let base = folder.path().canonicalize().unwrap();
    let first = base.join("first");
    let second = base.join("second");
    let saved = base.join("saved");
    for dir in [&first, &second, &saved] {
        fs::create_dir(dir).unwrap();
    }
    for dir in [&first, &second] {
        tone(&dir.join("tone.wav"));
        save(&sampled_project("./tone.wav"), &dir.join("project.json"));
    }
    let library = SampleLibrary::from_roots(&[], Some(&first.join("project.json")));
    let mut app = common::app_with_os_io(
        sampled_project("./tone.wav"),
        first.join("project.json"),
        library,
    );
    let id = app.document().project().racks[0].id;
    let sample_key = module_sample_key(id, 1, 1);
    app.ensure_samples_ready().unwrap();
    app.session(cadence_app::SessionOp::Open {
        path: second.join("project.json"),
    })
    .unwrap();
    assert_eq!(
        app.assets()
            .resolved()
            .sample(sample_key)
            .unwrap()
            .resolved_path
            .canonicalize()
            .unwrap(),
        second.join("tone.wav")
    );
    assert_eq!(app.document().revision(), 1);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.assets()
            .resolved()
            .sample(sample_key)
            .unwrap()
            .resolved_path
            .canonicalize()
            .unwrap(),
        first.join("tone.wav")
    );
    assert!(app.document().dirty());
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert_eq!(
        app.assets()
            .resolved()
            .sample(sample_key)
            .unwrap()
            .resolved_path
            .canonicalize()
            .unwrap(),
        second.join("tone.wav")
    );
    assert!(!app.document().dirty());
    let before = app.document().project().clone();
    app.session(cadence_app::SessionOp::WriteProjectCopy(
        saved.join("project.json"),
    ))
    .unwrap();
    assert_eq!(app.document().project(), &before);
    assert!(check(&saved.join("project.json"), &base).status.success());
    assert!(!saved.join("tone.wav").exists());
    assert!(load_project(&saved.join("project.json"))
        .unwrap()
        .compile()
        .is_ok());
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
    assert_eq!(app.assets().resolved().issues().len(), 1);
    assert!(app.ready());
    let lane = app.document().project().lanes[0].id;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: cadence_core::material::Edit::PutPlacement { lane, placement },
    })
    .unwrap();
    assert!(!app.ready());
    app.author(cadence_app::HistoryStep::Undo).unwrap();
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
    app.session(cadence_app::SessionOp::Open { path: path.clone() })
        .unwrap();
    assert!(!app.ready());
    tone(&sample);
    app.session(cadence_app::SessionOp::Open { path }).unwrap();
    assert!(app.ready());
    let id = app.document().project().racks[0].id;
    let mut patch = app.document().project().voice_patch(id).unwrap().clone();
    for (_, _, smp) in patch.sampler_modules_mut() {
        smp.path = Some("./missing.wav".into());
    }
    app.author(cadence_app::RackOp::SetRackPatch { rack: id, patch })
        .unwrap();
    assert!(!app.ready());
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.ready());
}

#[test]
fn hot_path_parameter_edits_skip_sample_resync_and_save_as_relativizes_rack_zone_paths() {
    // 1. Hot-path synth parameter & Out fader edits do not trigger SampleBank resync.
    let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
    let synth_id = app
        .document()
        .project()
        .voice_racks()
        .find(|r| !r.voice_patch().unwrap().has_samplers())
        .unwrap()
        .id;
    let out_synth = app
        .author(cadence_app::ParamOp::SetParam {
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
        .author(cadence_app::ParamOp::SetParam {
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
        .author(cadence_app::RackOp::CreateRack {
            name: "KitRel".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(RackTemplate::Kit)),
        })
        .unwrap();
    let kit_id = save_app
        .document()
        .project()
        .voice_racks()
        .find(|r| r.name == "KitRel")
        .unwrap()
        .id;
    save_app
        .author(cadence_app::RackOp::ZoneAdd {
            rack: Some(kit_id),
            name: Some("Snare".into()),
            midi: Some(38),
            sample_path: None,
        })
        .unwrap();
    save_app
        .author(cadence_app::RackOp::ZoneSetSample {
            rack: Some(kit_id),
            path: "../samples/snare.wav".into(),
        })
        .unwrap();
    let save_path = sub_b.join("saved_kit.json");
    save_app
        .session(cadence_app::SessionOp::Save {
            path: save_path.clone(),
        })
        .unwrap();
    let raw_json = fs::read_to_string(&save_path).unwrap();
    let expected = samples_dir.join("snare.wav").canonicalize().unwrap();
    assert!(
        save_app
            .durable_document()
            .sample_bank()
            .iter()
            .any(|(key, sample)| { key.rack_id == kit_id && sample.resolved_path == expected }),
        "The active score must still resolve the authored snare after Save As"
    );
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
