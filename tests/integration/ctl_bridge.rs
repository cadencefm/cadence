//! Integration tests for host-controller boundaries, CLI/headless dispatch, and the live `--ctl` bridge:
//! - Pure in-memory `App` via `MemoryHostIo` and static zero-OS-IO purity verification on `crates/app/src/`.
//! - Unified `Outcome::merge` & headless `--script` bounce/export host dispatch.
//! - CLI flag conflict guards, standalone `--output` rejection, and `--project foo.rbs --output`.
//! - Live Unix `--ctl` socket (`0o600`), `cadence ctl` CLI client (`state --compact`,
//!   `meters`, `action`, `keys`, `screenshot`, `expected_revision` conflicts, `u` Undo stack, `listen --bars`
//!   with non-mutating `--solo` + per-bar telemetry, and non-blocking `listen --live` ring tap).
use cadence::host::ctl::{send_ctl_request, CtlServer};
use cadence::host::protocol::{
    execute_host_request, execute_host_request_bytes, HostRequest, HostRequestContext,
    HostRequestOutcome, ListenRequest, PointerAction, PointerButton, PointerRequest,
};
use cadence::host::HeadlessOutcomeHooks;
use cadence_app::{
    load_project_with_io, workflow::SoundChoice, Action, App, ExportMode, ExportRequest,
    ExportSource, FileDialogRequest, FileHubTab, HostIo, MemoryHostIo, MidiConnectRequest,
    MidiPort, Outcome,
};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::dsp::StereoSignalMeter;
use cadence_core::material::{Lane, Node, NodeBody, Placement, Project};
use cadence_core::midi_map::MidiFeedback;
use cadence_core::mixer::{CompressorPatch, EffectDevice, EffectKind, Rack, RackRef, RackRole};
use cadence_core::music::{EndRule, NoteEvent, Pitch};
use cadence_core::presets::RACK_PRESET_VERSION;
use cadence_core::rack::{ModuleKind, RackPatch};
use cadence_engine::audio::AudioRuntime;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn cadence_bin(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cadence"));
    cmd.current_dir(dir)
        .env("HOME", dir)
        .env("CADENCE_CONFIG_PATH", dir.join("config.toml"))
        .env("XDG_CONFIG_HOME", dir.join(".config"))
        .env_remove("CADENCE_CTL_SOCK")
        .stdin(Stdio::null());
    cmd
}

/// Build a tiny self-contained synthetic ReBirth 2.0 (4.2) `.rbs` binary fixture.
fn minimal_rbs_bytes() -> Vec<u8> {
    crate::common::minimal_rbs_bytes("Synthetic RBS Test", 132_000)
}

/// Build a loud 2-rack synth project with a Master Compressor so live meters + GR + solo work deterministically.
fn build_loud_synth_project() -> (Project, u64) {
    let mut p = Project::empty();
    p.title = cadence_core::domain::SongName::parse("Ctl Bridge Test").unwrap();
    p.bpm = cadence_core::domain::Bpm::new(128.0).unwrap();
    p.bars = cadence_core::domain::BarCount::new(4).unwrap();
    p.end = EndRule::Loop;
    p.master.out.gain = 1.0;
    let comp_id = 900;
    p.master.chain.push(EffectDevice {
        id: comp_id,
        name: "Master Comp".into(),
        bypassed: false,
        kind: EffectKind::Compressor(CompressorPatch {
            threshold_db: -24.0,
            ratio: 6.0,
            attack_ms: 1.0,
            release_ms: 80.0,
            makeup_db: 0.0,
            mix: 1.0,
        }),
    });

    let bass_events: Vec<NoteEvent> = (0..16u32)
        .map(|step| {
            NoteEvent::note(step, Pitch::degree(1))
                .with_velocity(Velocity::MAX)
                .with_gate(NoteGate::new(0.9).unwrap())
        })
        .collect();
    let lead_events: Vec<NoteEvent> = (0..16u32)
        .map(|step| {
            NoteEvent::note(step, Pitch::degree(8))
                .with_velocity(Velocity::new(0.9).unwrap())
                .with_gate(NoteGate::new(0.8).unwrap())
        })
        .collect();
    p.nodes.push(Node::named(
        1,
        "BassNotes",
        NodeBody::Notes {
            length_steps: 16,
            events: bass_events,
        },
    ));
    p.nodes.push(Node::named(
        2,
        "LeadNotes",
        NodeBody::Notes {
            length_steps: 16,
            events: lead_events,
        },
    ));
    let make_loud_rack = |cutoff_hz: f32| {
        let mut rack = RackPatch::default_synth();
        for m in &mut rack.zones[0].modules {
            match &mut m.kind {
                ModuleKind::Env(e) if m.name == "Amp Env" => {
                    e.attack_ms = 1.0;
                    e.sustain = 1.0;
                }
                ModuleKind::Filter(f) => {
                    f.cutoff_hz = cutoff_hz;
                }
                _ => {}
            }
        }
        rack
    };
    p.racks
        .push(Rack::voice(1, "Bass", make_loud_rack(1_200.0)));
    p.racks
        .push(Rack::voice(2, "Lead", make_loud_rack(4_000.0)));
    let mut l1 = Lane::new(1, "Bass", 1);
    l1.placements.push(Placement::new(1, 1, 0, 64));
    let mut l2 = Lane::new(2, "Lead", 2);
    l2.placements.push(Placement::new(2, 2, 0, 64));
    p.lanes = vec![l1, l2];
    (p, comp_id)
}

#[test]
fn app_runs_100_percent_in_memory_via_memory_host_io() {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let rbs_path = Path::new("/virtual/studio/acid.rbs");
    io.insert_file(rbs_path, minimal_rbs_bytes());

    let wrapped = cadence::host::FormatsHostIo::wrap(Arc::clone(&io) as Arc<dyn HostIo>);
    let mut app = App::new_with_host_io(
        Project::demo(),
        "/virtual/studio/session.json".into(),
        Arc::clone(&wrapped),
    )
    .unwrap();

    // Save project purely in memory, mutate BPM, reload from memory, verify round-trip.
    app.apply(Action::SetTempo { bpm: 140.0 }).unwrap();
    app.apply(Action::Save {
        path: "/virtual/studio/saved.json".into(),
    })
    .unwrap();
    assert!(io.read_file("/virtual/studio/saved.json").is_some());

    let reloaded =
        load_project_with_io(wrapped.as_ref(), Path::new("/virtual/studio/saved.json")).unwrap();
    assert_eq!(reloaded.bpm.as_f64(), 140.0);

    // Save & load RackPreset purely in memory.
    let preset_path = Path::new("/virtual/studio/lead.preset.json");
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.apply(Action::SavePreset {
        rack: rack_id,
        path: preset_path.to_path_buf(),
    })
    .unwrap();
    let preset_bytes = io
        .read_file(preset_path)
        .expect("preset saved into MemoryHostIo");
    let parsed_preset = cadence_formats::presets::parse_preset_json(&preset_bytes).unwrap();
    assert_eq!(parsed_preset.version, RACK_PRESET_VERSION);

    // Save & load MIDI profile purely in memory.
    let midi_path = Path::new("/virtual/studio/controller.midi.json");
    app.apply_file_dialog_result(
        FileDialogRequest::SaveMidiProfile {
            default_name: "controller.midi.json".into(),
        },
        midi_path.to_path_buf(),
    )
    .unwrap();
    let midi_bytes = io
        .read_file(midi_path)
        .expect("midi profile saved into MemoryHostIo");
    let parsed_midi =
        cadence_formats::midi_profile::parse_midi_profile_json(midi_path, &midi_bytes).unwrap();
    assert!(!parsed_midi.name.is_empty());
    app.apply_file_dialog_result(FileDialogRequest::ImportAsset, midi_path.to_path_buf())
        .unwrap();

    // Save portable bundle purely in memory.
    let report = app
        .save_portable_bundle_to(Path::new("/virtual/studio/bundle"))
        .unwrap();
    assert!(io.read_file(&report.project_path).is_some());

    // Save UserConfig purely in memory.
    app.save_config().unwrap();
    assert!(io.saved_config().is_some());

    // Open File Hub purely in memory and verify it lists & previews virtual files.
    app.open_file_hub(FileHubTab::Quick);
    let snap = cadence_core::runtime::AudioSnapshot::default();
    let frame = app.frame_view(&snap, "mem");
    assert!(
        frame.overlay.is_some(),
        "File Hub overlay should open purely over MemoryHostIo"
    );

    // Import .rbs purely from MemoryHostIo (or verify clean feature-disabled error).
    #[cfg(feature = "rbs")]
    {
        app.apply(Action::ImportExternal {
            path: rbs_path.to_path_buf(),
        })
        .unwrap();
        assert_eq!(app.project().title.as_str(), "Synthetic RBS Test");
        assert_eq!(app.project().voice_rack_count(), 4);
    }
    #[cfg(not(feature = "rbs"))]
    {
        let err = app
            .apply(Action::ImportExternal {
                path: rbs_path.to_path_buf(),
            })
            .unwrap_err();
        assert!(format!("{err:#}").to_ascii_lowercase().contains("rbs"));
    }

    // Verify none of the virtual paths ever touched the real OS filesystem.
    assert!(!Path::new("/virtual/studio/saved.json").exists());
}

#[test]
fn sample_bank_and_riff_writeback_run_100_percent_in_memory_via_memory_host_io() {
    use cadence_core::rack::{ModuleKind, SampleLoopMode};
    use cadence_core::sampler::{
        decode_sample_bytes, encode_wav_with_metadata_bytes, SampleMetadata, SampleSlice,
    };
    use std::path::PathBuf;

    let io = Arc::new(MemoryHostIo::new("/virtual/sampler-lab"));
    let sr = 44_100u32;
    let frames = sr as usize; // 1.0s mono sine
    let pcm: Vec<f32> = (0..frames)
        .map(|i| (std::f32::consts::TAU * 220.0 * (i as f32 / sr as f32)).sin() * 0.6)
        .collect();
    let initial_meta = SampleMetadata {
        root_midi: 60,
        has_root: true,
        loop_mode: SampleLoopMode::Off,
        slices: vec![SampleSlice::new(0, Some("Start".into()))],
        ..SampleMetadata::default()
    };
    let wav_bytes = encode_wav_with_metadata_bytes(&pcm, None, sr, &initial_meta).unwrap();
    let wav_path = Path::new("/virtual/sampler-lab/samples/break.wav");
    io.insert_file(wav_path, wav_bytes);

    let mut app = App::new_with_host_io(
        Project::demo(),
        PathBuf::from("/virtual/sampler-lab/session.json"),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    app.apply(Action::CreateRack {
        name: "VirtSampler".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: Some("samples/break.wav".into()),
            label: None,
        }),
    })
    .unwrap();

    // Sample decoded purely through MemoryHostIo with zero OS filesystem reads.
    assert!(
        app.sample_issues().is_empty(),
        "virtual sample must resolve cleanly via HostIo; got issues: {:?}",
        app.sample_issues()
    );
    assert!(app.ready());
    let rack = app
        .project()
        .voice_racks()
        .find(|r| r.name == "VirtSampler")
        .expect("VirtSampler created");
    let rack_id = rack.id;
    let (zone_id, smp_mod_id) = rack
        .voice_patch()
        .expect("VirtSampler voice patch")
        .sampler_modules()
        .next()
        .map(|(z, _, m, _)| (z, m))
        .expect("VirtSampler sampler module");
    let loaded = app
        .sample_bank()
        .into_iter()
        .next()
        .map(|(_, s)| s)
        .expect("virtual sample data must be cached in memory");
    assert_eq!(loaded.frames, frames);
    assert_eq!(loaded.meta.slices.len(), 1);
    assert_eq!(loaded.meta.slices[0].label.as_deref(), Some("Start"));

    // Split into 4 grid slices and write RIFF cue/labl metadata purely in memory.
    let grid_slices = (0..4)
        .map(|i| SampleSlice::new(i * (frames / 4), Some(format!("Slice {}", i + 1))))
        .collect();
    app.apply(Action::SetSamplerSlices {
        rack: rack_id,
        zone: zone_id,
        module: smp_mod_id,
        slices: grid_slices,
    })
    .unwrap();
    app.apply(Action::WriteSampleRiffMetadata {
        rack: rack_id,
        zone: zone_id,
        module: smp_mod_id,
    })
    .unwrap();

    // Verify MemoryHostIo holds updated RIFF cue/labl chunks AND cached SampleData refreshed.
    let updated_bytes = io
        .read_file(wav_path)
        .expect("updated WAV bytes must exist in MemoryHostIo");
    let decoded = decode_sample_bytes(
        &updated_bytes,
        "samples/break.wav".into(),
        "Break".into(),
        wav_path.to_path_buf(),
    )
    .unwrap();
    assert_eq!(
        decoded.meta.slices.len(),
        4,
        "RIFF write-back must persist 4 grid slices in MemoryHostIo"
    );

    // Reload the virtual project in a brand-new App over the same MemoryHostIo:
    // the fresh instance must read back all 4 persisted RIFF slice markers purely from memory!
    let mut project2 = app.project().clone();
    if let Some(patch2) = project2.rack_mut(rack_id).and_then(|r| r.voice_patch_mut()) {
        if let Some(ModuleKind::Sampler(s)) = patch2.zones[0]
            .modules
            .iter_mut()
            .map(|m| &mut m.kind)
            .find(|k| matches!(k, ModuleKind::Sampler(_)))
        {
            s.slices.clear();
        }
    }
    let app2 = App::new_with_host_io(
        project2,
        PathBuf::from("/virtual/sampler-lab/session.json"),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    assert!(app2.sample_issues().is_empty());
    let reloaded = app2
        .sample_bank()
        .into_iter()
        .next()
        .map(|(_, s)| s)
        .expect("reloaded virtual sample must be decoded from updated MemoryHostIo bytes");
    assert_eq!(reloaded.meta.slices.len(), 4);
    assert!(!wav_path.exists());
}

#[test]
fn outcome_merge_preserves_every_field_including_bounce_export_and_dialog() {
    let mut app = App::new_in_memory(Project::demo(), "unused.json".into()).unwrap();
    let bounce_out = app
        .apply(Action::Bounce {
            scope: None,
            name: Some("MergeTest".into()),
            create_lane: false,
            target: None,
        })
        .unwrap();
    assert!(bounce_out.bounce.is_some());

    let mut dst = Outcome {
        changed: false,
        audition: Some(cadence_app::AuditionCommand::RackNote {
            target: cadence_core::rack::RackAudition::Note,
            rack_id: 1,
            midi: 60,
            velocity: 0.85,
        }),
        midi_connect: MidiConnectRequest {
            input: Some(MidiPort::Connected("MiniLab".into())),
            output: None,
        },
        clear_mixer_meters: Some(None),
        ..Outcome::default()
    };
    let src = Outcome {
        changed: true,
        samples_changed: true,
        project_boundary: true,
        audition: Some(cadence_app::AuditionCommand::Stop),
        bounce: bounce_out.bounce.clone(),
        export: Some(ExportRequest {
            path: "out.wav".into(),
            sample_rate: 24_000,
            source: ExportSource::Arrangement {
                mode: ExportMode::MasterWav,
                start_step: 0,
                steps: 16,
            },
        }),
        file_dialog: Some(FileDialogRequest::OpenProject),
        midi_feedback: vec![MidiFeedback::InitDawMode(true)],
        midi_connect: MidiConnectRequest {
            input: None,
            output: Some(MidiPort::Connected("MiniLab Out".into())),
        },
        midi_rescan: true,
        clear_mixer_meters: Some(Some(RackRef::Master)),
        quit: true,
        ..Outcome::default()
    };
    dst.merge(src);

    assert!(dst.changed && dst.samples_changed && dst.project_boundary);
    assert!(
        dst.audition.as_ref().is_some_and(|c| c.is_stop()),
        "Outcome::merge must apply last-write-wins Stop over earlier audition Start"
    );
    assert!(dst.bounce.is_some(), "Outcome::merge must preserve bounce");
    assert!(dst.export.is_some(), "Outcome::merge must preserve export");
    assert_eq!(dst.file_dialog, Some(FileDialogRequest::OpenProject));
    assert_eq!(dst.midi_feedback.len(), 1);
    assert!(dst.midi_rescan);
    assert!(dst.quit);
    assert_eq!(
        dst.clear_mixer_meters,
        Some(None),
        "Clear-all meters must not be narrowed to single channel"
    );
    let conn = dst.midi_connect;
    assert_eq!(conn.input, Some(MidiPort::Connected("MiniLab".into())));
    assert_eq!(conn.output, Some(MidiPort::Connected("MiniLab Out".into())));
}

#[test]
fn headless_script_executes_bounce_and_export_wav_without_audio_runtime() {
    let dir = tempdir().unwrap();
    let proj_path = dir.path().join("project.json");
    let export_wav = dir.path().join("master.wav");
    let script_path = dir.path().join("ops.jsonl");
    let out_proj = dir.path().join("after.json");

    let (proj, _) = build_loud_synth_project();
    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
    crate::common::app_with_os_io(proj, proj_path.clone(), lib)
        .save_project(&proj_path)
        .unwrap();

    let mut script = fs::File::create(&script_path).unwrap();
    for req in [
        json!({"id":"exp","action":{"op":"export","path":export_wav,"bars":1}}),
        json!({"id":"bnc","action":{"op":"bounce","name":"ResampledBass","create_lane":true}}),
        json!({"id":"tempo","action":{"op":"set_tempo","bpm":134.0},"compact":true}),
    ] {
        serde_json::to_writer(&mut script, &req).unwrap();
        writeln!(script).unwrap();
    }

    let output = cadence_bin(dir.path())
        .arg("--project")
        .arg(&proj_path)
        .arg("--sample-roots-only")
        .arg("--script")
        .arg(&script_path)
        .arg("--output")
        .arg(&out_proj)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "headless --script bounce/export failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["ok"], true);
    assert!(lines[0]["export"]["files_written"].as_u64() == Some(1));
    assert_eq!(lines[1]["ok"], true);
    assert_eq!(lines[2]["ok"], true);
    assert_eq!(lines[2]["bpm"], 134.0);
    assert_eq!(lines[2]["active_bpm"], 134.0);
    assert!(
        lines[2].get("project").is_none(),
        "compact response must omit full project JSON"
    );

    // Exported Master WAV must exist on disk and contain audible stereo 16-bit audio.
    let mut reader = hound::WavReader::open(&export_wav).expect("exported WAV exists");
    assert_eq!(reader.spec().channels, 2);
    assert!(reader
        .samples::<i16>()
        .any(|s| s.unwrap().unsigned_abs() > 500));

    // Bounced WAV & new Sampler Voice Rack must be present in saved project!
    let after = cadence_formats::project::load_project(&out_proj).unwrap();
    assert_eq!(after.bpm.as_f64(), 134.0);
    let bounced_rack = after
        .voice_racks()
        .find(|r| r.name == "ResampledBass")
        .expect("headless --script bounce must create the Sampler Voice Rack");
    let (_, _, _, bounced_smp) = bounced_rack
        .voice_patch()
        .expect("bounced voice patch")
        .sampler_modules()
        .next()
        .expect("expected bounced Rack with Sampler module");
    let rel_path = bounced_smp
        .path
        .as_deref()
        .expect("bounced Sampler must reference WAV path");
    let bounced_wav = dir.path().join(rel_path.trim_start_matches("./"));
    assert!(
        bounced_wav.is_file(),
        "headless --script bounce must render WAV at {}",
        bounced_wav.display()
    );
    let mut b_reader = hound::WavReader::open(&bounced_wav).unwrap();
    assert!(b_reader
        .samples::<i16>()
        .any(|s| s.unwrap().unsigned_abs() > 500));

    // Also verify headless `apply_outcome` dispatches MasterAndStems export when `audio == None`.
    let stems_dir = dir.path().join("headless_stems");
    let stem_lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
    let mut stem_app =
        crate::common::app_with_os_io(build_loud_synth_project().0, proj_path, stem_lib);
    let stem_outcome = Outcome {
        export: Some(ExportRequest {
            path: stems_dir.clone(),
            sample_rate: 24_000,
            source: ExportSource::Arrangement {
                mode: ExportMode::MasterAndStems,
                start_step: 0,
                steps: 16,
            },
        }),
        ..Outcome::default()
    };
    cadence::host::apply_outcome(&mut stem_app, None, &stem_outcome).unwrap();
    assert!(stems_dir.join("00-Master.wav").is_file());
    assert!(stems_dir.join("01-Bass.wav").is_file());
    assert!(stems_dir.join("02-Lead.wav").is_file());
    assert_eq!(
        stem_app.last_export_summary().map(|s| s.files_written),
        Some(3)
    );

    let bass = stem_app
        .project()
        .voice_racks()
        .find(|rack| rack.name == "Bass")
        .unwrap()
        .id;
    stem_app
        .apply(Action::SetRackMuted {
            rack: RackRef::Rack(bass),
            muted: true,
        })
        .unwrap();
    let without_bass = dir.path().join("lead_stem");
    let request = stem_app
        .build_export_request(
            without_bass.clone(),
            ExportMode::MasterAndStems,
            cadence_app::ExportScopeKind::CustomBars,
            1,
            24_000,
        )
        .unwrap();
    let summary = cadence::host::execute_export_request(&mut stem_app, &request).unwrap();
    assert_eq!(summary.files_written, 2);
    assert!(without_bass.join("00-Master.wav").is_file());
    assert!(without_bass.join("01-Lead.wav").is_file());
}

#[test]
fn cli_rejects_flag_conflicts_standalone_output_and_handles_project_rbs_batch() {
    let dir = tempdir().unwrap();

    // 1. Standalone --output (and --bars without --render/--stems) rejected cleanly before touching disk!
    //    (Mutually exclusive clap flag conflicts are covered in-process in `src/main.rs`.)
    let standalone_out = dir.path().join("should_not_exist.json");
    for bad_args in [
        vec!["--output", standalone_out.to_str().unwrap()],
        vec!["--empty", "--output", standalone_out.to_str().unwrap()],
        vec!["--bars", "4"],
    ] {
        let out = cadence_bin(dir.path()).args(&bad_args).output().unwrap();
        assert!(
            !out.status.success(),
            "expected error for {bad_args:?}, got success"
        );
    }
    assert!(
        !standalone_out.exists(),
        "rejected standalone --output must not create output file"
    );

    // 2. `--project foo.rbs --output bar.json` runs cleanly in batch mode (matching `--import`).
    #[cfg(feature = "rbs")]
    {
        let rbs_path = dir.path().join("batch_acid.rbs");
        let json_path = dir.path().join("batch_acid.json");
        fs::write(&rbs_path, minimal_rbs_bytes()).unwrap();
        let out = cadence_bin(dir.path())
            .arg("--project")
            .arg(&rbs_path)
            .arg("--sample-roots-only")
            .arg("--output")
            .arg(&json_path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "--project foo.rbs --output bar.json must succeed in batch mode: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let converted = cadence_formats::project::load_project(&json_path).unwrap();
        assert_eq!(converted.title.as_str(), "Synthetic RBS Test");
        assert_eq!(converted.voice_rack_count(), 4);
    }
}

/// Two disjoint phrases feed one deliberately loud, synthetic Voice Rack.
fn shared_voice_project(master_gain: f32) -> Project {
    let mut project = Project::empty();
    project.bars = cadence_core::domain::BarCount::new(2).unwrap();
    project.master.out.gain = master_gain;
    let mut synth = RackPatch::default_synth();
    synth.gain_db = 12.0;
    synth.zones[0].gain_db = 6.0;
    project.racks.push(Rack::voice(1, "Keys", synth));
    for (id, name, note, start) in [(1, "Keys", 48, 0), (2, "Answer", 76, 16)] {
        project.nodes.push(Node::named(
            id,
            name,
            NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::midi(0, note).with_velocity(Velocity::MAX)],
            },
        ));
        let mut lane = Lane::new(id, name, 1);
        lane.placements.push(Placement::new(id, id, start, 16));
        project.lanes.push(lane);
    }
    project
}

fn verify_listen_wav(path: &Path, listen: &Value) {
    let mut reader = hound::WavReader::open(path).unwrap();
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(
        reader.spec().sample_rate,
        listen["sample_rate"].as_u64().unwrap() as u32
    );
    let mut samples = reader.samples::<i16>();
    let mut file = StereoSignalMeter::default();
    while let Some(left) = samples.next() {
        file.observe_pcm16([left.unwrap(), samples.next().unwrap().unwrap()]);
    }
    let wav = &listen["wav"];
    assert_eq!(wav["frames"], file.frames());
    assert_eq!(listen["frames"], file.frames());
    assert_eq!(wav["full_scale_samples"], file.full_scale_samples());
    assert_eq!(listen["full_scale_samples"], file.full_scale_samples());
    for (field, expected) in [
        ("peak", file.peak()),
        ("rms", file.rms()),
        ("dc", file.dc()),
    ] {
        for (channel, value) in expected.iter().enumerate() {
            assert!((wav[field][channel].as_f64().unwrap() - value).abs() < 1e-12);
        }
    }
    assert!((wav["peak_db"].as_f64().unwrap() - file.peak_db()).abs() < 1e-12);
    assert!((wav["rms_db"].as_f64().unwrap() - file.rms_db()).abs() < 1e-12);
}

#[test]
fn listen_selects_the_requested_namespace_without_editing_the_session() {
    use cadence::host::protocol::state_json::full_state_response_json;

    let dir = tempdir().unwrap();
    let path = dir.path().join("ear.wav");
    let mut app =
        App::new_in_memory(shared_voice_project(1.0), dir.path().join("song.json")).unwrap();
    let original_bpm = app.project().bpm;
    app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
    app.apply(Action::SetLaneSolo {
        lane: 2,
        solo: true,
    })
    .unwrap();
    app.apply(Action::SetRackSolo {
        rack: RackRef::Rack(1),
        solo: true,
    })
    .unwrap();
    let before = full_state_response_json(&app, None, None);
    let transport = (app.playing(), app.transport_step());
    let render = |app: &mut App, solo: &[&str]| {
        let mut ctx = HostRequestContext {
            audio: None,
            default_ear_path: path.clone(),
            default_eye_path: dir.path().join("eye.png"),
            live_tap_busy: None,
            capture_screenshot: None,
        };
        let bytes = serde_json::to_vec(&json!({"listen":{
            "mode":"bars","start_bar":1,"end_bar":3,"sample_rate":8000,"solo":solo
        }}))
        .unwrap();
        let HostRequestOutcome::Immediate {
            response, mutated, ..
        } = execute_host_request_bytes(app, &bytes, &mut ctx, &mut HeadlessOutcomeHooks)
        else {
            panic!("Offline audition must finish synchronously")
        };
        assert!(!mutated);
        response
    };

    for (token, selected, audible) in [
        ("rack:1", "rack:1", [true, true]),
        ("lane:1", "lane:1", [true, false]),
        ("lane:2", "lane:2", [false, true]),
        ("aNsWeR", "lane:2", [false, true]),
        ("2", "lane:2", [false, true]),
    ] {
        let response = render(&mut app, &[token]);
        assert_eq!(response["ok"], true, "{response}");
        let listen = &response["listen"];
        assert_eq!(listen["resolved_solo"], json!([selected]));
        for (bar, sounds) in audible.into_iter().enumerate() {
            assert_eq!(
                listen["bars"][bar]["peak_db"].as_f64().unwrap() > -60.0,
                sounds,
                "{token} bar {bar}: {listen}"
            );
        }
        assert_eq!(listen["clipped"], true, "{listen}");
        assert_eq!(listen["non_finite"], false);
        assert!(listen["peak_db"].as_f64().unwrap() > 0.0);
        assert_eq!(listen["wav"]["peak_db"], 0.0);
        assert!(listen["full_scale_samples"].as_u64().unwrap() > 0);
        verify_listen_wav(&path, listen);
    }
    let saved = fs::read(&path).unwrap();
    for (tokens, reason) in [
        (&["KEYS"][..], "Ambiguous"),
        (&["1"], "Ambiguous"),
        (&["rack:2"], "Unknown"),
        (&["lane:9"], "Unknown"),
        (&["lane:1", "rack:2"], "Unknown"),
    ] {
        let response = render(&mut app, tokens);
        assert_eq!(response["ok"], false, "{response}");
        let message = response["error"].as_str().unwrap();
        for part in [reason, "rack:1", "lane:1"] {
            assert!(message.contains(part), "{message}");
        }
        assert_eq!(fs::read(&path).unwrap(), saved);
    }
    assert_eq!(full_state_response_json(&app, None, None), before);
    assert_eq!((app.playing(), app.transport_step()), transport);
    app.apply(Action::SetLaneMuted {
        lane: 1,
        muted: true,
    })
    .unwrap();
    let muted = app.flags().clone();
    let mixed = render(&mut app, &["rack:1", "lane:1"]);
    assert_eq!(
        mixed["listen"]["resolved_solo"],
        json!(["rack:1", "lane:1"])
    );
    assert!(mixed["listen"]["bars"][0]["peak_db"].as_f64().unwrap() > 0.0);
    assert_eq!(mixed["listen"]["bars"][1]["peak"], json!([0.0, 0.0]));
    assert_eq!(app.flags(), &muted);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().bpm, original_bpm);

    let mut trimmed =
        App::new_in_memory(shared_voice_project(0.02), dir.path().join("trimmed.json")).unwrap();
    let response = render(&mut trimmed, &["rack:1"]);
    let listen = &response["listen"];
    assert_eq!(listen["clipped"], false, "{response}");
    assert_eq!(listen["non_finite"], false);
    assert_eq!(listen["full_scale_samples"], 0);
    assert!(listen["peak_db"].as_f64().unwrap() < 0.0);
    assert!(listen["racks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| { r["name"] == "Keys" && r["hot"] == true && r["clipped"] == false }));
    verify_listen_wav(&path, listen);
}

#[cfg(unix)]
#[test]
fn listen_scripts_socket_and_mcp_deliver_the_same_passage() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let project = root.join("shared.json");
    let wav = root.join("phrase.wav");
    let script = root.join("listen.jsonl");
    let sock = root.join("ctl.sock");
    let library = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&project));
    let mut app =
        crate::common::app_with_os_io(shared_voice_project(1.0), project.clone(), library);
    app.save_project(&project).unwrap();
    let mut args = json!({"mode":"bars","start_bar":1,"end_bar":3,"sample_rate":8000,
        "solo":["lane:2"],"out_path":wav});
    fs::write(&script, format!("{}\n", json!({"listen":args}))).unwrap();
    let output = cadence_bin(root)
        .arg("--project")
        .arg(&project)
        .arg("--sample-roots-only")
        .arg("--script")
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    let expected = &response["listen"];
    assert_eq!(expected["resolved_solo"], json!(["lane:2"]));
    assert_eq!(expected["bars"][0]["peak"], json!([0.0, 0.0]));
    assert!(expected["bars"][1]["peak_db"].as_f64().unwrap() > 0.0);
    verify_listen_wav(&wav, expected);
    let reference = fs::read(&wav).unwrap();

    let server = CtlServer::bind(sock.clone(), root.join("ear.wav"), root.join("eye.png")).unwrap();
    let mut audio =
        AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
            .unwrap();
    std::thread::scope(|scope| {
        let clients = scope.spawn(|| {
            let ctl = |solo: &str| {
                cadence_bin(root)
                    .args(["ctl", "--sock"])
                    .arg(&sock)
                    .args([
                        "listen", "--bars", "1..3", "--sr", "8000", "--solo", solo, "--out",
                    ])
                    .arg(&wav)
                    .output()
                    .unwrap()
            };
            let output = ctl("lane:2");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(&reply["listen"], expected);
            assert_eq!(fs::read(&wav).unwrap(), reference);
            let failure = ctl("lane:1,rack:2");
            assert!(!failure.status.success());
            assert!(String::from_utf8_lossy(&failure.stdout).contains("Unknown solo target"));
            assert_eq!(fs::read(&wav).unwrap(), reference);

            let mut mcp = cadence_bin(root)
                .args(["mcp", "--sock"])
                .arg(&sock)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut input = mcp.stdin.take().unwrap();
            for (id, inline) in [(1, true), (2, false), (3, true)] {
                args["include_audio"] = json!(inline);
                if id == 3 {
                    args["solo"] = json!(["Keys"]);
                }
                writeln!(
                    input,
                    "{}",
                    json!({"id":id,"jsonrpc":"2.0","method":"tools/call",
                    "params":{"name":"cadence_listen","arguments":args}})
                )
                .unwrap();
            }
            drop(input);
            let output = mcp.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let replies: Vec<Value> = serde_json::Deserializer::from_slice(&output.stdout)
                .into_iter()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(replies.len(), 3);
            for (reply, count) in replies.iter().zip([2, 1]) {
                let content = reply["result"]["content"].as_array().unwrap();
                assert_eq!(reply["result"]["isError"], false, "{reply}");
                assert_eq!(content.len(), count);
                let payload: Value =
                    serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                assert_eq!(&payload["listen"], expected);
                if count == 2 {
                    assert_eq!(content[1]["mimeType"], "audio/wav");
                    let data = content[1]["data"].as_str().unwrap();
                    assert!(data.starts_with("UklGR"));
                    assert_eq!(data.len(), reference.len().div_ceil(3) * 4);
                }
            }
            let failed = &replies[2]["result"];
            assert_eq!(failed["isError"], true);
            assert!(failed["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Ambiguous solo target"));
            assert_eq!(fs::read(&wav).unwrap(), reference);
        });
        while !clients.is_finished() {
            server.poll_and_dispatch(&mut app, &mut audio, &mut HeadlessOutcomeHooks, None);
            std::thread::sleep(Duration::from_millis(1));
        }
        clients.join().unwrap();
    });
    audio.shutdown();
}

#[cfg(unix)]
#[test]
fn live_unix_ctl_socket_and_cli_client_roundtrip_state_meters_action_undo_and_listen() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    let sock_path = dir.path().join("ctl.sock");
    let ear_path = dir.path().join("ear.wav");
    let eye_path = dir.path().join("eye.png");

    // 1. Refuse to overwrite a non-socket regular file.
    let regular_file = dir.path().join("not_a_socket");
    fs::write(&regular_file, b"keep me").unwrap();
    assert!(
        CtlServer::bind(regular_file.clone(), ear_path.clone(), eye_path.clone()).is_err(),
        "CtlServer must refuse to overwrite a non-socket file"
    );
    assert_eq!(fs::read(&regular_file).unwrap(), b"keep me");

    // 2. Bind live CtlServer and verify 0o600 permissions + live collision guard.
    let server = CtlServer::bind(sock_path.clone(), ear_path.clone(), eye_path.clone()).unwrap();
    let mode = fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "control socket must enforce 0600 permissions");
    assert!(
        CtlServer::bind(sock_path.clone(), ear_path.clone(), eye_path.clone()).is_err(),
        "binding a second server on an active live socket must fail"
    );

    // 3. Spin up a real in-memory App + silent AudioRuntime driven by a GUI-like poll loop.
    // Construct App + AudioRuntime inside the host thread (cpal::Stream is !Send on macOS).
    let (project, comp_id) = build_loud_synth_project();
    let live_proj_path = dir.path().join("live.json");

    let stop = Arc::new(AtomicBool::new(false));
    let handled_requests = Arc::new(AtomicUsize::new(0));
    let wake_pair = Arc::new((Mutex::new(false), Condvar::new()));
    {
        let wp = Arc::clone(&wake_pair);
        server.set_wake(Arc::new(move || {
            let (lock, cvar) = &*wp;
            if let Ok(mut woken) = lock.lock() {
                *woken = true;
                cvar.notify_one();
            }
        }));
    }

    let host_stop = Arc::clone(&stop);
    let host_handled = Arc::clone(&handled_requests);
    let host_wake = Arc::clone(&wake_pair);
    let host_thread = std::thread::spawn(move || {
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&live_proj_path));
        let mut app = crate::common::app_with_os_io(project, live_proj_path, lib);
        let mut engine =
            AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
                .unwrap();
        let mut hooks = HeadlessOutcomeHooks;
        while !host_stop.load(Ordering::Acquire) {
            let summary = server.poll_and_dispatch(&mut app, &mut engine, &mut hooks, None);
            if summary.handled > 0 {
                host_handled.fetch_add(summary.handled, Ordering::Release);
            }
            if summary.quit {
                break;
            }
            let (lock, cvar) = &*host_wake;
            if let Ok(mut woken) = lock.lock() {
                if !*woken {
                    let _ = cvar.wait_timeout(woken, Duration::from_millis(10));
                } else {
                    *woken = false;
                }
            }
        }
        engine.shutdown();
        drop(server);
    });

    let run_ctl = |args: &[&str]| -> (bool, Value) {
        let out = cadence_bin(dir.path())
            .arg("ctl")
            .arg("--sock")
            .arg(&sock_path)
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
            panic!(
                "cadence ctl {args:?} invalid JSON stdout='{stdout}' stderr='{}': {e}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (out.status.success(), parsed)
    };

    // 4. `cadence ctl state --compact` + CADENCE_CTL_SOCK auto-discovery.
    let (ok, state) = run_ctl(&["state", "--compact"]);
    assert!(ok, "state --compact failed: {state}");
    assert_eq!(state["ok"], true);
    assert_eq!(state["revision"], 0);
    assert_eq!(state["bpm"], 128.0);
    assert_eq!(state["active_bpm"], 128.0);
    assert_eq!(state["transport"]["active_bpm"], 128.0);
    assert!(
        state.get("project").is_none(),
        "state --compact must omit full project JSON"
    );
    assert!(state["rack_meters"].is_array());
    assert!(state["effect_meters"].is_array());

    // Auto-discovery via CADENCE_CTL_SOCK env var.
    let env_out = cadence_bin(dir.path())
        .env("CADENCE_CTL_SOCK", &sock_path)
        .args(["ctl", "state", "--compact"])
        .output()
        .unwrap();
    assert!(env_out.status.success());
    let env_val: Value = serde_json::from_slice(&env_out.stdout).unwrap();
    assert_eq!(env_val["bpm"], 128.0);

    // Auto-discovery via `--session-dir`.
    let sess_out = cadence_bin(dir.path())
        .args(["ctl", "--session-dir"])
        .arg(dir.path())
        .args(["state", "--compact"])
        .output()
        .unwrap();
    assert!(sess_out.status.success());

    // 5. `ctl action` with optimistic `expected_revision` + conflict rejection + `u` Undo via `action`!
    let (action_cli_ok, action_ok) = run_ctl(&[
        "action",
        r#"{"op":"set_tempo","bpm":142.0}"#,
        "--expected-revision",
        "0",
        "--compact",
    ]);
    assert!(
        action_cli_ok,
        "ctl action set_tempo 142 failed: {action_ok}"
    );
    assert_eq!(action_ok["ok"], true);
    assert_eq!(action_ok["revision"], 1);
    assert_eq!(action_ok["bpm"], 142.0);
    assert_eq!(action_ok["active_bpm"], 142.0);
    assert_eq!(action_ok["dirty"], true);

    let send_direct = |req: HostRequest| -> Value {
        send_ctl_request(&sock_path, &req).expect("direct Unix socket request must succeed")
    };

    // Stale expected_revision must fail cleanly with ok: false and leave BPM untouched.
    let conflict = send_direct(HostRequest {
        expected_revision: Some(0),
        compact: true,
        action: Some(Action::SetTempo { bpm: 90.0 }),
        ..HostRequest::default()
    });
    assert_eq!(conflict["ok"], false, "stale expected_revision must fail");
    assert_eq!(conflict["revision"], 1);
    assert!(conflict["error"]
        .as_str()
        .unwrap()
        .contains("Revision conflict"));

    // Undo via typed `action` pops the tempo mutation cleanly off Document's undo stack!
    let undone = send_direct(HostRequest {
        expected_revision: Some(1),
        compact: true,
        action: Some(Action::Undo),
        ..HostRequest::default()
    });
    assert_eq!(undone["ok"], true, "undo action failed: {undone}");
    assert_eq!(undone["revision"], 2);
    assert_eq!(undone["bpm"], 128.0);

    // 6. Render WAV + per-bar telemetry without mutating flags.
    let bars_wav = dir.path().join("bars_solo.wav");
    let bars_resp = send_direct(HostRequest {
        listen: Some(ListenRequest::Bars {
            start_bar: 1,
            end_bar: 3,
            solo: vec!["rack:1".into()],
            sample_rate: 12_000,
            out_path: Some(bars_wav.clone()),
        }),
        ..HostRequest::default()
    });
    assert_eq!(bars_resp["ok"], true, "listen --bars failed: {bars_resp}");
    let listen = &bars_resp["listen"];
    assert_eq!(listen["mode"], "bars");
    assert_eq!(listen["sample_rate"], 12_000);
    assert_eq!(listen["start_bar"], 1);
    assert_eq!(listen["end_bar"], 3);
    assert_eq!(listen["bars"].as_array().unwrap().len(), 2);
    assert_eq!(listen["bars"][0]["bar"], 1);
    assert_eq!(listen["bars"][1]["bar"], 2);
    assert!(listen["bars"][0]["rms_db"].as_f64().unwrap() > -40.0);
    assert!(listen["racks"].as_array().unwrap().len() >= 2);
    assert!(listen["effects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["device_id"] == comp_id));

    let mut wav = hound::WavReader::open(&bars_wav).unwrap();
    assert_eq!(wav.spec().sample_rate, 12_000);
    assert_eq!(wav.spec().channels, 2);
    assert_eq!(wav.spec().bits_per_sample, 16);
    assert!(wav
        .samples::<i16>()
        .any(|s| s.unwrap().unsigned_abs() > 1000));

    // Verify CLI inclusive `A..=B` bar syntax also parses cleanly into `[1..3)`.
    let inc_wav = dir.path().join("bars_inc.wav");
    let (ok_inc, inc_resp) = run_ctl(&[
        "listen",
        "--bars",
        "1..=2",
        "--sr",
        "12000",
        "--out",
        inc_wav.to_str().unwrap(),
    ]);
    assert!(ok_inc, "listen --bars 1..=2 failed: {inc_resp}");
    assert_eq!(inc_resp["listen"]["bars"].as_array().unwrap().len(), 2);

    // The temporary solo must leave live flags untouched.
    let full_state = send_direct(HostRequest {
        action: Some(Action::GetState),
        ..HostRequest::default()
    });
    assert_eq!(full_state["ok"], true);
    assert!(
        full_state["flags"]["solo_racks"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "listen --bars --solo must NOT mutate live App flags: {}",
        full_state["flags"]
    );

    // 7. Start live silent playback -> verify `meters` shows active peaks + Master Comp GR!
    let play_resp = send_direct(HostRequest {
        compact: true,
        action: Some(Action::Play { playing: true }),
        ..HostRequest::default()
    });
    assert_eq!(play_resp["ok"], true);

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_live_meters = false;
    while Instant::now() < deadline {
        let meters = send_direct(HostRequest {
            meters: true,
            ..HostRequest::default()
        });
        assert_eq!(meters["ok"], true, "meters failed: {meters}");
        assert_eq!(meters["bpm"], 128.0);
        assert_eq!(meters["active_bpm"], 128.0);
        let has_comp_gr = meters["effect_meters"].as_array().is_some_and(|arr| {
            arr.iter().any(|e| {
                e["device_id"] == comp_id && e["gain_reduction_db"].as_f64().unwrap_or(0.0) > 0.5
            })
        });
        let has_peak = meters["rack_meters"].as_array().is_some_and(|arr| {
            arr.iter().any(|r| {
                r["output_peak"]
                    .as_array()
                    .is_some_and(|p| p[0].as_f64().unwrap_or(0.0) > 0.05)
            })
        });
        if meters["playing"] == true && has_comp_gr && has_peak {
            saw_live_meters = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        saw_live_meters,
        "live `cadence ctl meters` must report active channel peaks and compressor gain_reduction_db"
    );

    // 8. `listen --live 0.25 --sr 24000` captures live speaker output from lock-free tap ring
    // into default `<session>/ear.wav` WITHOUT blocking concurrent GUI `--ctl` requests!
    let live_dir = dir.path().to_path_buf();
    let live_sock = sock_path.clone();
    let handled_before_live = handled_requests.load(Ordering::Acquire);
    let live_finished = Arc::new(AtomicBool::new(false));
    let live_finished_flag = Arc::clone(&live_finished);
    let live_client = std::thread::spawn(move || {
        let out = cadence_bin(&live_dir)
            .arg("ctl")
            .arg("--sock")
            .arg(&live_sock)
            .args(["listen", "--live", "0.25", "--sr", "24000"])
            .output()
            .unwrap();
        live_finished_flag.store(true, Ordering::Release);
        let val: Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.success(), val)
    });
    // Wait until the host thread has actually dispatched `listen --live` onto its background tap
    // worker, then measure direct Unix socket RTT (avoiding debug-binary spawn overhead flakes).
    let dispatch_deadline = Instant::now() + Duration::from_secs(5);
    while handled_requests.load(Ordering::Acquire) == handled_before_live {
        assert!(
            Instant::now() < dispatch_deadline,
            "timed out waiting for host thread to dispatch listen --live"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let t0 = Instant::now();
    let during_state = send_ctl_request(
        &sock_path,
        &HostRequest {
            compact: true,
            action: Some(Action::GetState),
            ..HostRequest::default()
        },
    )
    .expect("direct Unix socket state poll during listen --live must succeed");
    let poll_elapsed = t0.elapsed();
    assert_eq!(
        during_state["ok"], true,
        "concurrent state poll during listen --live failed: {during_state}"
    );
    assert!(
        poll_elapsed < Duration::from_millis(150),
        "listen --live must NOT block the GUI host thread (direct socket RTT took {poll_elapsed:?})"
    );
    assert!(
        !live_finished.load(Ordering::Acquire),
        "concurrent state poll must complete BEFORE the 250ms live capture finishes (RTT {poll_elapsed:?})"
    );
    let (ok, live_resp) = live_client.join().unwrap();
    assert!(ok, "listen --live failed: {live_resp}");
    let live = &live_resp["listen"];
    assert_eq!(live["mode"], "live");
    assert_eq!(live["sample_rate"], 24_000);
    assert_eq!(live["source_sample_rate"], 48_000);
    assert_eq!(live["source"]["frames"], 12_000);
    assert_eq!(live["frames"], 6_000);
    assert_eq!(live["source"]["measurement"], "pre_conversion");
    assert_eq!(live["measurement"], "pre_conversion");
    verify_listen_wav(&ear_path, live);
    assert_eq!(live["dropped_frames"], 0);
    assert_eq!(live["path"].as_str().unwrap(), ear_path.to_str().unwrap());
    assert!(live["frames"].as_u64().unwrap() >= 3_500);
    assert!(live["rms_db"].as_f64().unwrap() > -40.0);
    assert!(live["peak_db"].as_f64().unwrap() > -30.0);

    let mut ear_wav = hound::WavReader::open(&ear_path).expect("default ear.wav written");
    assert_eq!(ear_wav.spec().sample_rate, 24_000);
    assert_eq!(ear_wav.spec().channels, 2);
    assert!(ear_wav
        .samples::<i16>()
        .any(|s| s.unwrap().unsigned_abs() > 1000));

    // 8b. `cadence ctl keys` drives the live keyboard router with zero-delimiter strokes and `--text`,
    //     plus revision guard and explicit sustained `KeyStep::Event` press/release.
    let state_before_keys = run_ctl(&["state", "--compact"]).1;
    let rev_before_keys = state_before_keys["revision"].as_u64().unwrap();
    let bpm_before_keys = state_before_keys["bpm"].as_f64().unwrap();
    let (ok, keys_resp) = run_ctl(&["keys", "g", "e", "2", "v", "e"]);
    assert!(ok, "ctl keys g e 2 v e failed: {keys_resp}");
    assert_eq!(keys_resp["keys_sent"], 5);
    assert_eq!(keys_resp["focused_deck"], "graph");
    assert_eq!(keys_resp["mode"], "STUDIO");

    // Open Song Properties (`Ctrl+i`), move to Tempo (`Down`), open Value Entry (`Enter`),
    // then type literal `"130"` via `--text` + `Enter` + `Esc` to commit and return to STUDIO.
    let (ok, open_bpm_resp) = run_ctl(&["keys", "Ctrl+i", "Down", "Enter"]);
    assert!(ok, "ctl keys Ctrl+i Down Enter failed: {open_bpm_resp}");
    assert_eq!(open_bpm_resp["mode"], "VALUE ENTRY");
    let (ok, text_keys_resp) = run_ctl(&["keys", "--text", "130", "Enter", "Esc"]);
    assert!(ok, "ctl keys --text failed: {text_keys_resp}");
    assert_eq!(text_keys_resp["bpm"], 130.0);
    assert_eq!(text_keys_resp["active_bpm"], 130.0);
    assert_eq!(text_keys_resp["revision"], rev_before_keys + 1);
    assert_eq!(text_keys_resp["mode"], "STUDIO");

    // Undo via `Ctrl+z` chord and verify revision conflict fails cleanly without mutating.
    let (ok, undo_key_resp) = run_ctl(&["keys", "Ctrl+z"]);
    assert!(ok, "ctl keys Ctrl+z failed: {undo_key_resp}");
    assert_eq!(undo_key_resp["bpm"], bpm_before_keys);
    let (conflict_ok, conflict_keys_resp) = run_ctl(&["keys", "1", "--expected-revision", "999"]);
    assert!(!conflict_ok);
    assert!(conflict_keys_resp["error"]
        .as_str()
        .unwrap_or("")
        .contains("Revision conflict"));

    // Explicit `KeyStep::Event` press/release round-trips over the socket without sticking.
    let sustained_resp = cadence::host::ctl::send_ctl_request(
        &sock_path,
        &cadence::host::HostRequest {
            compact: true,
            keys: Some(
                cadence::host::protocol::wire::parse_key_sequence_json(
                    r#"["Ctrl+j",{"key":"z","kind":"press"},{"key":"z","kind":"release"},"Esc"]"#,
                )
                .unwrap(),
            ),
            ..cadence::host::HostRequest::default()
        },
    )
    .unwrap();
    assert_eq!(sustained_resp["ok"], true);
    assert_eq!(sustained_resp["keys_sent"], 4);
    assert_eq!(sustained_resp["mode"], "STUDIO");

    // 8c. `cadence ctl screenshot` renders a valid PNG to default `<session>/eye.png` and custom `--out`,
    //     and `cadence mcp` bridges stdio JSON-RPC 2.0 (including inline PNG/WAV base64) to `--ctl`.
    //     Headless Linux CI runners without a GPU adapter still run the full MCP protocol assertions
    //     and verify clean GPU-unavailable error propagation; macOS always requires Metal rendering.
    #[cfg(feature = "gui")]
    {
        let (ok, shot_default) = run_ctl(&["screenshot"]);
        let gpu_unavailable_on_headless_host = !ok
            && !cfg!(target_os = "macos")
            && shot_default["error"]
                .as_str()
                .unwrap_or("")
                .contains("No GPU adapter available");
        let has_gpu = !gpu_unavailable_on_headless_host;
        if has_gpu {
            assert!(ok, "ctl screenshot default failed: {shot_default}");
            assert_eq!(
                shot_default["screenshot"]["path"].as_str().unwrap(),
                eye_path.to_str().unwrap()
            );
            let default_png = fs::read(&eye_path).expect("default eye.png written");
            assert_eq!(
                &default_png[..8],
                b"\x89PNG\r\n\x1a\n",
                "default screenshot must be a valid PNG"
            );
            assert!(default_png.len() > 2_048);

            let custom_png_path = dir.path().join("custom-shot.png");
            let (ok, shot_custom) = run_ctl(&[
                "screenshot",
                "--out",
                custom_png_path.to_str().unwrap(),
                "--width",
                "960",
                "--height",
                "600",
            ]);
            assert!(ok, "ctl screenshot custom failed: {shot_custom}");
            assert_eq!(shot_custom["screenshot"]["width"], 960);
            assert_eq!(shot_custom["screenshot"]["height"], 600);
            let custom_png = fs::read(&custom_png_path).expect("custom screenshot written");
            assert_eq!(&custom_png[..8], b"\x89PNG\r\n\x1a\n");
        }

        // `cadence ctl pointer` round-trips over the live Unix socket (CPU hit-testing needs no GPU).
        let (ok, arr_keys_resp) = run_ctl(&["keys", "1"]);
        assert!(ok, "ctl keys 1 before pointer failed: {arr_keys_resp}");
        let (play_pos, arrange_pos) = {
            let mut probe_app =
                App::new_in_memory(build_loud_synth_project().0, "probe.json".into()).unwrap();
            for &k in cadence_app::KeySequence::from_steps(["g", "e", "2", "v", "e", "1"])
                .unwrap()
                .decoded()
            {
                let _ = probe_app.dispatch_decoded_key(k).unwrap();
            }
            let probe_snap = cadence_core::runtime::AudioSnapshot::default();
            let probe_frame = probe_app.frame_view(&probe_snap, "probe");
            let theme = cadence_gui::theme::Theme::from_id(probe_frame.chrome.theme);
            let dl =
                cadence_gui::decks::build_display_list(&probe_frame, 1440.0, 900.0, 1.0, &theme);
            let play = dl
                .hits()
                .find_target(cadence_gui::hit::HitTarget::Chrome(
                    cadence_gui::hit::ChromeHit::PlayToggle,
                ))
                .expect("PlayToggle hit entry")
                .shape
                .anchor_point();
            let arrange = dl
                .hits()
                .find_target(cadence_gui::hit::HitTarget::Arrange(
                    cadence_gui::hit::ArrangeHit::TimelineBody,
                ))
                .expect("Arrange TimelineBody hit entry")
                .shape
                .anchor_point();
            (play, arrange)
        };
        let px = format!("{:.1}", play_pos[0]);
        let py = format!("{:.1}", play_pos[1]);
        let ax = format!("{:.1}", arrange_pos[0]);
        let ay = format!("{:.1}", arrange_pos[1]);

        let (ok, ptr_click) = run_ctl(&["pointer", "click", &px, &py]);
        assert!(ok, "ctl pointer click PlayToggle failed: {ptr_click}");
        assert_eq!(ptr_click["ok"], true);
        assert_eq!(ptr_click["pointer"]["cursor"], "pointer");
        assert!(ptr_click["pointer"]["hovered"]
            .as_str()
            .is_some_and(|h| h.contains("PlayToggle")));
        assert_eq!(ptr_click["pointer"]["redraw"], true);

        let (ok, ptr_hzoom) = run_ctl(&["pointer", "wheel", &ax, &ay, "--dy", "2", "--ctrl"]);
        assert!(ok, "ctl pointer wheel horizontal zoom failed: {ptr_hzoom}");
        assert!(
            ptr_hzoom["status"]
                .as_str()
                .is_some_and(|s| s.contains("Score zoom")),
            "expected Score zoom status, got: {ptr_hzoom}"
        );
        assert_eq!(ptr_hzoom["pointer"]["redraw"], true);

        let (ok, ptr_vzoom) = run_ctl(&["pointer", "wheel", &ax, &ay, "--dy", "2", "--alt"]);
        assert!(ok, "ctl pointer wheel vertical zoom failed: {ptr_vzoom}");
        assert!(
            ptr_vzoom["status"]
                .as_str()
                .is_some_and(|s| s.contains("Score vertical zoom")),
            "expected Score vertical zoom status, got: {ptr_vzoom}"
        );
        assert_eq!(ptr_vzoom["pointer"]["redraw"], true);

        // Subprocess `cadence mcp --sock <SOCK>` end-to-end JSON-RPC 2.0 test!
        let mcp_png_path = dir.path().join("mcp-shot.png");
        let mcp_wav_path = dir.path().join("mcp-listen.wav");
        let mcp_input = format!(
            concat!(
                "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"2025-03-26\",\"capabilities\":{{}},\"clientInfo\":{{\"name\":\"test\",\"version\":\"1\"}}}}}}\n",
                "{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}}\n",
                "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}}\n",
                "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"cadence_keys\",\"arguments\":{{\"keys\":[\"1\"]}}}}}}\n",
                "{{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{{\"name\":\"cadence_screenshot\",\"arguments\":{{\"out_path\":{},\"width\":800,\"height\":500}}}}}}\n",
                "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{{\"name\":\"cadence_listen\",\"arguments\":{{\"mode\":\"bars\",\"start_bar\":1,\"end_bar\":2,\"sample_rate\":24000,\"out_path\":{}}}}}}}\n",
                "{{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{{\"name\":\"cadence_action\",\"arguments\":{{\"action\":{{\"op\":\"set_tempo\",\"bpm\":132.0}},\"compact\":true}}}}}}\n",
                "{{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{{\"name\":\"cadence_keys\",\"arguments\":{{\"keys\":[\"Entr\"]}}}}}}\n",
                "{{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"tools/call\",\"params\":{{\"name\":\"cadence_pointer\",\"arguments\":{{\"action\":\"click\",\"x\":{},\"y\":{}}}}}}}\n"
            ),
            serde_json::to_string(mcp_png_path.to_str().unwrap()).unwrap(),
            serde_json::to_string(mcp_wav_path.to_str().unwrap()).unwrap(),
            play_pos[0],
            play_pos[1],
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_cadence"))
            .current_dir(dir.path())
            .args(["mcp", "--sock"])
            .arg(&sock_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(mcp_input.as_bytes()).unwrap();
        }
        let mcp_out = child.wait_with_output().unwrap();
        assert!(
            mcp_out.status.success(),
            "cadence mcp failed: stderr={}",
            String::from_utf8_lossy(&mcp_out.stderr)
        );
        let responses: Vec<serde_json::Value> = String::from_utf8(mcp_out.stdout)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(responses.len(), 8);
        assert_eq!(responses[0]["id"], 1);
        assert_eq!(responses[0]["result"]["serverInfo"]["name"], "cadence");
        assert_eq!(responses[1]["id"], 2);
        let mcp_tool_names: Vec<&str> = responses[1]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(
            mcp_tool_names,
            vec![
                "cadence_state",
                "cadence_meters",
                "cadence_keys",
                "cadence_pointer",
                "cadence_screenshot",
                "cadence_action",
                "cadence_listen",
            ]
        );
        assert_eq!(responses[2]["id"], 3);
        assert_eq!(responses[2]["result"]["isError"], false);
        let keys_payload: serde_json::Value = serde_json::from_str(
            responses[2]["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(keys_payload["workspace"], "arrange");
        assert_eq!(responses[3]["id"], 4);
        if has_gpu {
            assert_eq!(responses[3]["result"]["isError"], false);
            let content = responses[3]["result"]["content"].as_array().unwrap();
            assert_eq!(content.len(), 2);
            assert_eq!(content[1]["type"], "image");
            assert_eq!(content[1]["mimeType"], "image/png");
            let b64 = content[1]["data"].as_str().unwrap();
            assert!(
                b64.starts_with("iVBORw0KGgo"),
                "base64 PNG must start with PNG magic header, got {}",
                &b64[..b64.len().min(20)]
            );
            assert!(mcp_png_path.is_file());
        } else {
            assert_eq!(responses[3]["result"]["isError"], true);
            assert!(responses[3]["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .contains("No GPU adapter available"));
        }
        // `cadence_listen` returns metadata plus an inline `audio/wav` base64 block (`RIFF` = `UklGR`).
        assert_eq!(responses[4]["id"], 5);
        assert_eq!(responses[4]["result"]["isError"], false);
        let audio_content = responses[4]["result"]["content"].as_array().unwrap();
        assert_eq!(audio_content.len(), 2);
        assert_eq!(audio_content[1]["type"], "audio");
        assert_eq!(audio_content[1]["mimeType"], "audio/wav");
        let audio_b64 = audio_content[1]["data"].as_str().unwrap();
        assert!(
            audio_b64.starts_with("UklGR"),
            "base64 WAV must start with RIFF header, got {}",
            &audio_b64[..audio_b64.len().min(20)]
        );
        assert!(mcp_wav_path.is_file());
        // `cadence_action` executes typed Action mutations cleanly over MCP.
        assert_eq!(responses[5]["id"], 6);
        assert_eq!(responses[5]["result"]["isError"], false);
        let action_payload: serde_json::Value = serde_json::from_str(
            responses[5]["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(action_payload["bpm"], 132.0);
        // Invalid stroke returns clean MCP tool error without crashing the server.
        assert_eq!(responses[6]["id"], 7);
        assert_eq!(responses[6]["result"]["isError"], true);
        // `cadence_pointer` dispatches synthetic pointer gestures over MCP cleanly.
        assert_eq!(responses[7]["id"], 8);
        assert_eq!(responses[7]["result"]["isError"], false);
        let ptr_payload: serde_json::Value = serde_json::from_str(
            responses[7]["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(ptr_payload["ok"], true);
        assert_eq!(ptr_payload["pointer"]["cursor"], "pointer");
        assert!(ptr_payload["pointer"]["hovered"]
            .as_str()
            .is_some_and(|h| h.contains("PlayToggle")));
    }

    // 9. Shutdown server & verify `ctl.sock`, `ear.wav`, and `eye.png` are removed on drop!
    stop.store(true, Ordering::Release);
    {
        let (lock, cvar) = &*wake_pair;
        if let Ok(mut woken) = lock.lock() {
            *woken = true;
            cvar.notify_one();
        }
    }
    host_thread.join().unwrap();
    assert!(!sock_path.exists(), "CtlServer drop must clean up ctl.sock");
    assert!(
        !ear_path.exists(),
        "CtlServer drop must auto-clean default ear.wav"
    );
    assert!(
        !eye_path.exists(),
        "CtlServer drop must auto-clean default eye.png"
    );

    // 10. Simulate a stale socket left by a dead process: new CtlServer::bind must recover cleanly!
    {
        let listener = std::os::unix::net::UnixListener::bind(&sock_path).unwrap();
        drop(listener); // leaves stale socket file on disk with no active listener!
        assert!(sock_path.exists());
    }
    let recovered = CtlServer::bind(sock_path.clone(), ear_path.clone(), eye_path.clone())
        .expect("CtlServer::bind must cleanly replace a stale Unix socket");
    drop(recovered);
    assert!(!sock_path.exists());
}

#[test]
fn cadence_app_production_sources_contain_no_direct_os_io() {
    fn collect_rs(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect_rs(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && path.file_name().and_then(|n| n.to_str()) != Some("tests.rs")
            {
                out.push(path);
            }
        }
    }

    let app_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/app/src");
    let mut files = Vec::new();
    collect_rs(&app_src, &mut files);
    assert!(!files.is_empty(), "expected Rust sources in crates/app/src");

    let forbidden = ["std::fs", "std::env", "File::"];
    let mut violations = Vec::new();
    for path in files {
        let src = fs::read_to_string(&path).unwrap();
        for (idx, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            // Stop scanning once the file enters its inline `#[cfg(test)]` module.
            if trimmed == "#[cfg(test)]" {
                break;
            }
            if trimmed.starts_with("//") {
                continue;
            }
            for token in forbidden {
                if line.contains(token) {
                    violations.push(format!("{}:{}: {trimmed}", path.display(), idx + 1));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "cadence-app production code must route all OS I/O through HostIo; found violations:\n{}",
        violations.join("\n")
    );
}

#[cfg(feature = "rbs")]
#[test]
fn rbs_header_peek_sanitizes_control_characters_in_title() {
    let mut iff_bytes = Vec::new();
    let title_body = b"Acid\x00\x07\x1bTrack\nLine";
    let mut chunk = Vec::new();
    chunk.extend_from_slice(b"HEAD");
    chunk.extend_from_slice(&(title_body.len() as u32).to_be_bytes());
    chunk.extend_from_slice(title_body);
    if !title_body.len().is_multiple_of(2) {
        chunk.push(0);
    }
    let form_len = (4 + chunk.len()) as u32;
    iff_bytes.extend_from_slice(b"FORM");
    iff_bytes.extend_from_slice(&form_len.to_be_bytes());
    iff_bytes.extend_from_slice(b"RB40");
    iff_bytes.extend_from_slice(&chunk);
    if let Ok(info) = cadence_formats::rbs::peek_rbs_header_bytes(&iff_bytes, "fallback") {
        assert!(
            !info.title.chars().any(char::is_control),
            "peek_rbs_header_bytes must strip control chars from title: {:?}",
            info.title
        );
    }
}

#[test]
fn pointer_request_validation_rejects_invalid_payloads() {
    let mut app = App::new_in_memory(Project::demo(), "pointer-val.json".into()).unwrap();
    let mut ctx = HostRequestContext {
        audio: None,
        default_ear_path: "/virtual/ear.wav".into(),
        default_eye_path: "/virtual/eye.png".into(),
        live_tap_busy: None,
        capture_screenshot: None,
    };
    let mut hooks = HeadlessOutcomeHooks;

    // 1. Unknown field inside `pointer` rejected by `serde(deny_unknown_fields)`.
    let unknown = execute_host_request_bytes(
        &mut app,
        br#"{"pointer":{"action":"click","x":10,"y":20,"extra_field":1}}"#,
        &mut ctx,
        &mut hooks,
    );
    let HostRequestOutcome::Immediate {
        response, failed, ..
    } = unknown
    else {
        panic!("expected immediate error for unknown pointer field");
    };
    assert!(failed);
    assert_eq!(response["ok"], false);
    assert!(response["error"]
        .as_str()
        .is_some_and(|e| e.contains("unknown field `extra_field`")));

    // 2. Drag missing `to_x`/`to_y` rejected cleanly.
    let missing_drag_end = execute_host_request_bytes(
        &mut app,
        br#"{"pointer":{"action":"drag","x":100,"y":100}}"#,
        &mut ctx,
        &mut hooks,
    );
    let HostRequestOutcome::Immediate {
        response, failed, ..
    } = missing_drag_end
    else {
        panic!("expected immediate error for drag without to_x/to_y");
    };
    assert!(failed);
    assert_eq!(response["ok"], false);
    assert!(response["error"]
        .as_str()
        .is_some_and(|e| e.contains("to_x") && e.contains("to_y")));

    // 3. Non-finite coordinates and out-of-range viewport dimensions rejected cleanly.
    let bad_requests = [
        PointerRequest {
            action: PointerAction::Click,
            x: f32::NAN,
            y: 10.0,
            to_x: None,
            to_y: None,
            button: PointerButton::Left,
            delta_x: 0.0,
            delta_y: 0.0,
            delta: 0.0,
            steps: None,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
            width: None,
            height: None,
        },
        PointerRequest {
            action: PointerAction::Move,
            x: 10.0,
            y: f32::INFINITY,
            to_x: None,
            to_y: None,
            button: PointerButton::Left,
            delta_x: 0.0,
            delta_y: 0.0,
            delta: 0.0,
            steps: None,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
            width: None,
            height: None,
        },
        PointerRequest {
            action: PointerAction::Wheel,
            x: 10.0,
            y: 10.0,
            to_x: None,
            to_y: None,
            button: PointerButton::Left,
            delta_x: 0.0,
            delta_y: f32::NAN,
            delta: 0.0,
            steps: None,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
            width: None,
            height: None,
        },
        PointerRequest {
            action: PointerAction::Click,
            x: 10.0,
            y: 10.0,
            to_x: None,
            to_y: None,
            button: PointerButton::Left,
            delta_x: 0.0,
            delta_y: 0.0,
            delta: 0.0,
            steps: None,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
            width: Some(32),
            height: None,
        },
    ];
    for bad in bad_requests {
        let out = execute_host_request(
            &mut app,
            HostRequest {
                pointer: Some(bad),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response, failed, ..
        } = out
        else {
            panic!("expected immediate validation error");
        };
        assert!(failed);
        assert_eq!(response["ok"], false);
    }

    // 4. Combining `pointer` with another op fails single-op validation.
    let multi = execute_host_request(
        &mut app,
        HostRequest {
            meters: true,
            pointer: Some(PointerRequest {
                action: PointerAction::Move,
                x: 10.0,
                y: 10.0,
                to_x: None,
                to_y: None,
                button: PointerButton::Left,
                delta_x: 0.0,
                delta_y: 0.0,
                delta: 0.0,
                steps: None,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
                width: None,
                height: None,
            }),
            ..HostRequest::default()
        },
        &mut ctx,
        &mut hooks,
    );
    let HostRequestOutcome::Immediate {
        response, failed, ..
    } = multi
    else {
        panic!("expected immediate single-op conflict");
    };
    assert!(failed);
    assert_eq!(response["ok"], false);

    #[cfg(not(feature = "gui"))]
    {
        let no_gui = execute_host_request(
            &mut app,
            HostRequest {
                pointer: Some(PointerRequest {
                    action: PointerAction::Click,
                    x: 10.0,
                    y: 10.0,
                    to_x: None,
                    to_y: None,
                    button: PointerButton::Left,
                    delta_x: 0.0,
                    delta_y: 0.0,
                    delta: 0.0,
                    steps: None,
                    shift: false,
                    ctrl: false,
                    alt: false,
                    meta: false,
                    width: None,
                    height: None,
                }),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response, failed, ..
        } = no_gui
        else {
            panic!("expected immediate error without gui feature");
        };
        assert!(failed);
        assert_eq!(response["ok"], false);
        assert!(response["error"].as_str().is_some_and(
            |e| e.contains("Pointer dispatch requires building with the 'gui' feature")
        ));
    }
}

#[cfg(feature = "gui")]
#[test]
fn headless_pointer_request_toggles_play_and_zooms_arrange_both_axes() {
    let mut app = App::new_in_memory(Project::demo(), "headless-pointer.json".into()).unwrap();
    assert!(!app.playing());

    let snap = cadence_core::runtime::AudioSnapshot::default();
    let frame = app.frame_view(&snap, "headless");
    let theme = cadence_gui::theme::Theme::from_id(frame.chrome.theme);
    let dl = cadence_gui::decks::build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
    let [px, py] = dl
        .hits()
        .find_target(cadence_gui::hit::HitTarget::Chrome(
            cadence_gui::hit::ChromeHit::PlayToggle,
        ))
        .expect("chrome emits PlayToggle hit target")
        .shape
        .anchor_point();
    let [ax, ay] = dl
        .hits()
        .find_target(cadence_gui::hit::HitTarget::Arrange(
            cadence_gui::hit::ArrangeHit::TimelineBody,
        ))
        .expect("arrange emits TimelineBody hit target")
        .shape
        .anchor_point();

    let mut ctx = HostRequestContext {
        audio: None,
        default_ear_path: "/virtual/ear.wav".into(),
        default_eye_path: "/virtual/eye.png".into(),
        live_tap_busy: None,
        capture_screenshot: None,
    };
    let mut hooks = HeadlessOutcomeHooks;

    let mut run_ptr = |app: &mut App, ctx: &mut HostRequestContext<'_, '_>, req: PointerRequest| {
        let HostRequestOutcome::Immediate {
            response,
            mutated,
            failed,
            ..
        } = execute_host_request(
            app,
            HostRequest {
                compact: true,
                pointer: Some(req),
                ..HostRequest::default()
            },
            ctx,
            &mut hooks,
        )
        else {
            panic!("expected Immediate pointer outcome");
        };
        assert!(!failed, "pointer request failed: {response}");
        assert_eq!(response["ok"], true);
        (response, mutated)
    };

    // 1. Click Chrome PlayToggle -> starts playback, second click stops playback.
    let click_play = PointerRequest {
        action: PointerAction::Click,
        x: px,
        y: py,
        to_x: None,
        to_y: None,
        button: PointerButton::Left,
        delta_x: 0.0,
        delta_y: 0.0,
        delta: 0.0,
        steps: None,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
        width: Some(1440),
        height: Some(900),
    };
    let (resp1, mutated1) = run_ptr(&mut app, &mut ctx, click_play.clone());
    assert!(mutated1);
    assert!(app.playing());
    assert_eq!(resp1["playing"], true);
    assert_eq!(resp1["pointer"]["cursor"], "pointer");
    assert_eq!(resp1["pointer"]["redraw"], true);
    assert!(resp1["pointer"]["hovered"]
        .as_str()
        .is_some_and(|h| h.contains("PlayToggle")));

    let (resp2, _) = run_ptr(&mut app, &mut ctx, click_play);
    assert!(!app.playing());
    assert_eq!(resp2["playing"], false);

    // 2. Ctrl+Wheel over Arrange timeline zooms Arrange horizontally.
    let h_zoom_before = app.score_viewport().zoom;
    let (h_resp, h_mutated) = run_ptr(
        &mut app,
        &mut ctx,
        PointerRequest {
            action: PointerAction::Wheel,
            x: ax,
            y: ay,
            to_x: None,
            to_y: None,
            button: PointerButton::Left,
            delta_x: 0.0,
            delta_y: 2.0,
            delta: 0.0,
            steps: None,
            shift: false,
            ctrl: true,
            alt: false,
            meta: false,
            width: None,
            height: None,
        },
    );
    assert!(h_mutated);
    assert_eq!(h_resp["pointer"]["redraw"], true);
    assert!(
        app.score_viewport().zoom > h_zoom_before,
        "Ctrl+Wheel must zoom Arrange horizontally ({} -> {})",
        h_zoom_before,
        app.score_viewport().zoom
    );

    // 3. Alt/Option+Wheel over Arrange timeline zooms Arrange vertically.
    let v_zoom_before = app.score_viewport().v_zoom;
    let (v_resp, v_mutated) = run_ptr(
        &mut app,
        &mut ctx,
        PointerRequest {
            action: PointerAction::Wheel,
            x: ax,
            y: ay,
            to_x: None,
            to_y: None,
            button: PointerButton::Left,
            delta_x: 0.0,
            delta_y: 2.0,
            delta: 0.0,
            steps: None,
            shift: false,
            ctrl: false,
            alt: true,
            meta: false,
            width: None,
            height: None,
        },
    );
    assert!(v_mutated);
    assert_eq!(v_resp["pointer"]["redraw"], true);
    assert!(
        app.score_viewport().v_zoom > v_zoom_before,
        "Alt+Wheel must zoom Arrange vertically ({} -> {})",
        v_zoom_before,
        app.score_viewport().v_zoom
    );

    // 4. Right-click over Arrange timeline populates radial_target metadata.
    let (rc_resp, _) = run_ptr(
        &mut app,
        &mut ctx,
        PointerRequest {
            action: PointerAction::RightClick,
            x: ax,
            y: ay,
            to_x: None,
            to_y: None,
            button: PointerButton::Right,
            delta_x: 0.0,
            delta_y: 0.0,
            delta: 0.0,
            steps: None,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
            width: None,
            height: None,
        },
    );
    assert!(rc_resp["pointer"]["radial_target"]
        .as_str()
        .is_some_and(|t| !t.is_empty()));
}

#[test]
fn focused_audition_plays_the_named_zone_during_transport() {
    use cadence_core::rack::RackAudition;
    let mut patch = RackPatch::default_synth();
    let mut right = patch.zones[0].clone();
    right.id = u16::MAX;
    right.pan = 1.;
    right.name = "Right".into();
    right.low_vel = 0.93;
    right.muted = true;
    patch.zones[0].pan = -1.;
    patch.zones[0].solo = true;
    patch.zones.push(right);
    let mut project = Project::empty();
    project.racks.push(Rack::voice(1, "Split", patch));
    let mut app = App::new_in_memory(project, "zone.json".into()).unwrap();
    app.open_rack(RackRef::Rack(1)).unwrap();
    app.step_zone_cursor(1);
    let mut runtime =
        AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
            .unwrap();
    let play = app.apply(Action::Play { playing: true }).unwrap();
    cadence::host::apply_outcome(&mut app, Some(&mut runtime), &play).unwrap();
    let revision = app.revision();
    let out = app.press_keys(["a"]).unwrap().pop().unwrap();
    let Some(cadence_app::AuditionCommand::RackNote {
        target: RackAudition::Zone(id),
        velocity,
        ..
    }) = out.audition.as_ref()
    else {
        panic!("expected a zone audition")
    };
    assert_eq!(id.get(), u16::MAX);
    assert!(*velocity >= 0.93);
    assert!(app.status().contains("Right"));
    cadence::host::apply_outcome(&mut app, Some(&mut runtime), &out).unwrap();
    let start = Instant::now();
    loop {
        let snapshot = runtime.snapshot();
        if snapshot.peak_right > 0.005 {
            assert!(
                snapshot.peak_left < snapshot.peak_right * 0.01,
                "wrong layer"
            );
            assert!(snapshot.playing);
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "selected layer was silent"
        );
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(app.revision(), revision);
    assert!(!app.dirty());
}
