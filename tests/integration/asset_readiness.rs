use crate::common;

use cadence_app::{load_project, workflow::SoundChoice, Action, App, PlacedSound};
use cadence_core::{
    material::{PhaseMode, Project, VoiceSlots},
    mixer::{ChannelParam, ChannelRef},
    music::{NoteEvent, Pitch},
    params::{ParamAddress, RackParam},
    rack::{module_sample_key, RackTemplate},
    sampler::SampleLibrary,
};
use std::{fs, path::Path, process::Command};

fn sampled_project(path: &str) -> Project {
    let mut app = App::new_with_library(
        Project::empty(),
        "unused.json".into(),
        SampleLibrary::from_roots_only(&[], None),
    )
    .unwrap();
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
    let id = app.project().instruments[0].id;
    let mut rack = app.project().instruments[0].rack.clone();
    for (_, _, smp) in rack.sampler_modules_mut() {
        smp.path = Some(path.into());
    }
    app.apply(Action::SetRack {
        instrument: id,
        rack,
    })
    .unwrap();
    app.project().clone()
}
fn save(project: &Project, path: &Path) {
    fs::write(path, serde_json::to_vec_pretty(project).unwrap()).unwrap();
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
    assert_eq!(summary["instruments"], 1);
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
    let mut app = App::new_with_library(
        sampled_project("./tone.wav"),
        first.join("project.json"),
        library,
    )
    .unwrap();
    let id = app.project().instruments[0].id;
    let sample_key = module_sample_key(id, 1, 1);
    app.ensure_samples_ready().unwrap();
    app.apply(Action::Load {
        path: second.join("project.json"),
    })
    .unwrap();
    assert_eq!(
        app.instrument_sample(sample_key)
            .unwrap()
            .resolved_path
            .canonicalize()
            .unwrap(),
        second.join("tone.wav")
    );
    assert_eq!(app.revision(), 1);
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.instrument_sample(sample_key)
            .unwrap()
            .resolved_path
            .canonicalize()
            .unwrap(),
        first.join("tone.wav")
    );
    assert!(app.dirty());
    app.apply(Action::Redo).unwrap();
    assert_eq!(
        app.instrument_sample(sample_key)
            .unwrap()
            .resolved_path
            .canonicalize()
            .unwrap(),
        second.join("tone.wav")
    );
    assert!(!app.dirty());
    let before = app.project().clone();
    app.save_project(&saved.join("project.json")).unwrap();
    assert_eq!(app.project(), &before);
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
    let mut app = App::new_with_library(project, proj_path, lib).unwrap();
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
    let mut app = App::new_with_library(project, path.clone(), lib).unwrap();
    app.ensure_samples_ready().unwrap();
    fs::write(&sample, b"corrupt replacement").unwrap();
    app.apply(Action::Load { path: path.clone() }).unwrap();
    assert!(!app.ready());
    tone(&sample);
    app.apply(Action::Load { path }).unwrap();
    assert!(app.ready());
    let id = app.project().instruments[0].id;
    let mut rack = app.project().instruments[0].rack.clone();
    for (_, _, smp) in rack.sampler_modules_mut() {
        smp.path = Some("./missing.wav".into());
    }
    app.apply(Action::SetRack {
        instrument: id,
        rack,
    })
    .unwrap();
    assert!(!app.ready());
    app.apply(Action::Undo).unwrap();
    assert!(app.ready());
}

#[test]
fn hot_path_parameter_edits_skip_sample_resync_and_save_as_relativizes_rack_zone_paths() {
    // 1. Hot-path synth parameter & mixer fader edits do not trigger SampleBank resync.
    let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
    let synth_id = app
        .project()
        .instruments
        .iter()
        .find(|i| !i.rack.has_samplers())
        .unwrap()
        .id;
    let out_synth = app
        .apply(Action::SetParam {
            address: ParamAddress::Rack {
                instrument: synth_id,
                param: RackParam::Cutoff,
            },
            value: 1_200.0,
        })
        .unwrap();
    assert!(out_synth.changed, "Instrument param edit must mutate state");
    assert!(!out_synth.samples_changed);

    let out_fader = app
        .apply(Action::SetParam {
            address: ParamAddress::Channel {
                channel: ChannelRef::Master,
                param: ChannelParam::Gain,
            },
            value: 0.65,
        })
        .unwrap();
    assert!(out_fader.changed, "Mixer fader edit must mutate gain");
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
    let mut save_app = App::new_with_library(Project::demo(), orig_path, lib).unwrap();
    save_app
        .apply(Action::CreateInstrument {
            name: "KitRel".into(),
            sound: SoundChoice::Template(RackTemplate::Kit),
            channel: None,
        })
        .unwrap();
    let kit_id = save_app
        .project()
        .instruments
        .iter()
        .find(|i| i.name == "KitRel")
        .unwrap()
        .id;
    save_app
        .apply(Action::ZoneAdd {
            instrument: Some(kit_id),
            name: Some("Snare".into()),
            midi: Some(38),
            sample_path: None,
        })
        .unwrap();
    save_app
        .apply(Action::ZoneSetSample {
            instrument: Some(kit_id),
            path: "../samples/snare.wav".into(),
        })
        .unwrap();
    let save_path = sub_b.join("saved_kit.json");
    save_app
        .apply(Action::Save {
            path: save_path.clone(),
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
