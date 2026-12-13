//! Persistence codec roundtrip, committed-asset schema fidelity, strict unknown-field
//! rejection, bundle export, and take journal byte-cap / crash-recovery tests.

use cadence_core::assets::PortableBundle;
use cadence_core::config::{
    FontFamily, ThemeId, TopBarMeterMode, UserConfig, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH,
};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::filter_patterns::{
    FilterEnvPreset, FilterGrooveCatalog, MAX_FILTER_GROOVES_BYTES,
};
use cadence_core::follow::FollowMode;
use cadence_core::live::{Change, Landed};
use cadence_core::material::{
    ContextMode, Launchable, LiveFlags, Node, NodeBody, Override, Placement, Project, Section,
    SectionInstance, TransformOp, VoiceSlots, VERSION,
};
use cadence_core::midi_map::{
    MidiMapping, MidiPadMode, MidiProfile, MidiSource, MidiTarget, MidiValueMode,
    MAX_MIDI_PROFILE_BYTES,
};
use cadence_core::mixer::{OutParam, Rack, RackRef};
use cadence_core::music::{EndRule, NoteEvent};
use cadence_core::params::{NodeParam, ParamRef, VoiceSlotParam};
use cadence_core::presets::{RackPreset, RACK_PRESET_VERSION};
use cadence_core::rack::{module_sample_key, RackPatch, RackTemplate, RackZone};
use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
use cadence_core::store::{FileMetadataSummary, SessionDir};
use cadence_core::take::{
    diff_project_edits, TakeChange, TakeEvent, TakeHeader, TakeJournal, TAKE_VERSION,
};
use cadence_core::timeline::Segment;
use cadence_formats::bundle::save_portable_bundle;
use cadence_formats::config::{
    load_user_config_from, load_user_config_from_diagnostic, parse_user_config_json,
    save_user_config_to, MAX_CONFIG_BYTES,
};
use cadence_formats::dto::project::EditDto;
use cadence_formats::dto::take::{TakeEndDto, TakeEventDto, TakeHeaderDto};
use cadence_formats::filter_grooves::{
    load_filter_grooves_file, load_filter_grooves_from_roots, parse_filter_grooves_json,
    save_filter_grooves_file, write_filter_grooves_json,
};
use cadence_formats::midi_profile::{
    load_midi_profile, parse_midi_profile_json, save_midi_profile, write_midi_profile_json,
};
use cadence_formats::presets::{discover_from_roots, load_preset, parse_preset_json, save_preset};
use cadence_formats::preview::peek_json_summary;
use cadence_formats::project::{
    load_document, load_session_recovery, parse_document_json, save_document, write_document_json,
    write_session_recovery,
};
use cadence_formats::take::{
    load_take, load_take_recover, open_disk_journal_sink, open_disk_journal_sink_with_limit,
    parse_take_jsonl, write_take_jsonl, MemoryJsonlSink, TAKE_END_RESERVE_BYTES,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

#[test]
fn all_committed_examples_and_presets_parse_and_roundtrip_identically() {
    let root = repo_root();

    // 1. Every committed example project parses cleanly, validates, and roundtrips identically.
    let example_paths = [
        root.join("examples/demo/project.json"),
        root.join("examples/drum-machines/project.json"),
        root.join("examples/fivefold-live/project.json"),
        root.join("examples/glass-cathedral/project.json"),
        root.join("examples/iron-circuit/project.json"),
        root.join("examples/material-lab/project.json"),
        root.join("examples/midnight-pulse/project.json"),
        root.join("examples/shared-ground/project.json"),
    ];
    for path in &example_paths {
        let bytes = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let (project, flags) = parse_document_json(&bytes)
            .unwrap_or_else(|e| panic!("parse {}: {e:#}", path.display()));
        let mut out = Vec::new();
        write_document_json(&mut out, &project, &flags).unwrap();
        let (reloaded, reloaded_flags) = parse_document_json(&out).unwrap();
        assert_eq!(
            reloaded,
            project,
            "roundtrip mismatch for {}",
            path.display()
        );
        assert_eq!(
            reloaded_flags,
            flags,
            "flags roundtrip mismatch for {}",
            path.display()
        );
        match peek_json_summary(&bytes) {
            FileMetadataSummary::Project { title, bars, .. } => {
                assert_eq!(title, project.title.as_str());
                assert_eq!(bars, project.bars.get());
            }
            other => panic!(
                "expected Project summary for {}, got {other:?}",
                path.display()
            ),
        }
    }

    // 2. Every committed preset in presets/ parses cleanly and roundtrips identically.
    let presets_dir = root.join("presets");
    let catalog = discover_from_roots(std::slice::from_ref(&presets_dir));
    assert!(
        !catalog.is_empty(),
        "presets/ directory must contain committed presets"
    );
    assert!(
        catalog.warnings().is_empty(),
        "committed presets/ must load with zero warnings: {:?}",
        catalog.warnings()
    );
    for entry in catalog.entries() {
        let loaded = load_preset(&entry.path)
            .unwrap_or_else(|e| panic!("load preset {}: {e:#}", entry.path.display()));
        let encoded = cadence_formats::presets::write_preset_json(&loaded).unwrap();
        let reparsed = parse_preset_json(&encoded).unwrap();
        assert_eq!(reparsed, loaded, "preset roundtrip mismatch: {}", entry.id);
    }

    // 3. Committed filter_grooves.json parses and roundtrips identically.
    let grooves_path = presets_dir.join("filter_grooves.json");
    let grooves = load_filter_grooves_file(&grooves_path).unwrap();
    assert!(!grooves.is_empty());
    let encoded = write_filter_grooves_json(grooves.grooves()).unwrap();
    let reparsed = parse_filter_grooves_json(&encoded).unwrap();
    assert_eq!(reparsed.grooves(), grooves.grooves());
    assert_eq!(
        peek_json_summary(&encoded),
        FileMetadataSummary::FilterGrooveBank {
            grooves: grooves.len()
        }
    );
}

#[test]
fn document_codec_roundtrips_sections_flags_recovery_and_strictly_rejects_unknown_fields() {
    let mut p = Project::empty();
    p.version = VERSION;
    p.bars = cadence_core::domain::BarCount::new(4).unwrap();
    p.feel = Some(0.18);
    p.racks
        .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
    p.nodes.push(Node::named(
        100,
        "Motif",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 1).with_gate(NoteGate::new(2.0).unwrap())],
        },
    ));
    p.nodes.push(Node::new(
        101,
        NodeBody::Apply {
            op: TransformOp::Velocity { scale: 0.75 },
            bypassed: false,
            main: 100,
            side: Vec::new(),
        },
    ));
    let mut lane = cadence_core::material::Lane::new(20, "Lead", 10);
    lane.voice = VoiceSlots {
        transpose: Some(-12),
        dynamics: Some(0.9),
        feel: None,
    };
    let mut place = Placement::new(30, 101, 0, 64);
    place.context = ContextMode::Instance(40);
    lane.placements.push(place);
    p.lanes.push(lane);

    let mut sec = Section::new(35, "Chorus", 32);
    sec.conductor.tempo = Some(128.0);
    sec.conductor.feel = Some(0.0);
    sec.values.push((
        ParamRef::Node {
            node: 101,
            param: NodeParam::Velocity,
        },
        1.25,
    ));
    sec.values.push((
        ParamRef::Lane {
            lane: 20,
            slot: VoiceSlotParam::Dynamics,
        },
        0.8,
    ));
    p.sections.push(sec);
    p.instances.push(SectionInstance::new(40, 35, 32));

    let mut flags = LiveFlags::default();
    flags.muted_lanes.insert(20);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.json");
    save_document(&path, &p, &flags).unwrap();
    let raw_text = fs::read_to_string(&path).unwrap();
    assert!(raw_text.ends_with('\n') && !raw_text.ends_with("\n\n"));

    let (parsed, parsed_flags) = load_document(&path).unwrap();
    assert_eq!(parsed, p);
    assert_eq!(parsed_flags, flags);

    // SessionDir recovery roundtrip.
    let session = SessionDir::at(dir.path().join("session"));
    write_session_recovery(&session, &p, &flags).unwrap();
    let (rec_proj, rec_flags) = load_session_recovery(&session).unwrap().unwrap();
    assert_eq!(rec_proj, p);
    assert_eq!(rec_flags, flags);

    // Stale flags referencing deleted lanes are pruned on write and rejected on read.
    let mut raw: Value = serde_json::from_str(&raw_text).unwrap();
    raw["flags"]["muted_lanes"] = json!([9999]);
    assert!(parse_document_json(&serde_json::to_vec(&raw).unwrap()).is_err());

    let mut stale_flags = LiveFlags::default();
    stale_flags.set_lane_muted(9999, true);
    let mut pruned_buf = Vec::new();
    write_document_json(&mut pruned_buf, &p, &stale_flags).unwrap();
    let (_, clean_flags) = parse_document_json(&pruned_buf).unwrap();
    assert!(clean_flags.is_empty());

    // Strict schema checks on Project::demo().
    let mut demo_buf = Vec::new();
    write_document_json(&mut demo_buf, &Project::demo(), &LiveFlags::default()).unwrap();
    let base: Value = serde_json::from_slice(&demo_buf).unwrap();

    for bad_ver in [VERSION - 1, VERSION + 1] {
        let mut wrong = base.clone();
        wrong["version"] = json!(bad_ver);
        assert!(parse_document_json(&serde_json::to_vec(&wrong).unwrap()).is_err());
    }

    let mut no_end = base.clone();
    no_end.as_object_mut().unwrap().remove("end");
    assert!(parse_document_json(&serde_json::to_vec(&no_end).unwrap()).is_err());

    let mut bad_top = base.clone();
    bad_top["unexpected_field"] = json!(1);
    assert!(parse_document_json(&serde_json::to_vec(&bad_top).unwrap()).is_err());

    let mut bad_rack = base.clone();
    bad_rack["racks"][0]["unexpected_field"] = json!({});
    assert!(parse_document_json(&serde_json::to_vec(&bad_rack).unwrap()).is_err());

    let mut bad_lane = base.clone();
    bad_lane["lanes"][0]["unexpected_field"] = json!(false);
    assert!(parse_document_json(&serde_json::to_vec(&bad_lane).unwrap()).is_err());

    let mut bad_place = base.clone();
    bad_place["lanes"][0]["placements"][0]["unexpected_field"] = json!([]);
    assert!(parse_document_json(&serde_json::to_vec(&bad_place).unwrap()).is_err());

    let mut bad_out = base.clone();
    bad_out["racks"][0]["out"]["unexpected_field"] = json!(false);
    assert!(parse_document_json(&serde_json::to_vec(&bad_out).unwrap()).is_err());

    let mut bad_ref = base.clone();
    bad_ref["racks"][0]["out"]["output"] = json!({"kind": "unknown_kind", "id": 4});
    assert!(parse_document_json(&serde_json::to_vec(&bad_ref).unwrap()).is_err());

    assert!(serde_json::from_value::<EditDto>(json!({"op": "unknown_edit_op"})).is_err());
}

#[test]
fn rack_preset_and_midi_profile_and_filter_grooves_and_config_roundtrip_and_enforce_bounds() {
    let dir = tempfile::tempdir().unwrap();

    // 1. RackPreset roundtrip + invalid save guard
    let synth_path = dir.path().join("lead.preset.json");
    let mut synth_preset =
        RackPreset::new("My Synth", Some("Lead".into()), RackPatch::default_synth());
    save_preset(&synth_path, &synth_preset).unwrap();
    assert_eq!(load_preset(&synth_path).unwrap(), synth_preset);
    assert_eq!(synth_preset.version, RACK_PRESET_VERSION);
    let prev = fs::read(&synth_path).unwrap();
    assert!(synth_preset.patch.set_cutoff_hz(f32::NAN).is_err());
    synth_preset.name.clear();
    assert!(save_preset(&synth_path, &synth_preset).is_err());
    assert_eq!(fs::read(&synth_path).unwrap(), prev);

    for tmpl in RackTemplate::ALL {
        let bare = RackPreset::bare_default(*tmpl);
        let bytes = cadence_formats::presets::write_preset_json(&bare).unwrap();
        assert_eq!(parse_preset_json(&bytes).unwrap(), bare);
    }

    // 2. MidiProfile roundtrip + oversized cap
    for id in MidiProfile::BUILTIN_IDS {
        let prof = MidiProfile::by_id(id);
        let bytes = write_midi_profile_json(&prof).unwrap();
        let parsed = parse_midi_profile_json(&bytes).unwrap();
        assert_eq!(prof, parsed);
        let p = dir.path().join(format!("{id}.midi.json"));
        save_midi_profile(&p, &prof).unwrap();
        assert_eq!(load_midi_profile(&p).unwrap(), prof);
    }
    let huge_midi = dir.path().join("oversized.midi.json");
    fs::write(
        &huge_midi,
        vec![b' '; (MAX_MIDI_PROFILE_BYTES + 1) as usize],
    )
    .unwrap();
    assert!(load_midi_profile(&huge_midi).is_err());

    // 3. FilterGrooveCatalog save/load/root fallback
    let groove = FilterEnvPreset {
        id: 12,
        name: "12 Bounce".into(),
        category: "Custom".into(),
        resolution: 16,
        length: 4,
        smooth_attack: true,
        steps: vec![127, 40, 100, 0],
    };
    let bank_dir = dir.path().join("grooves_root");
    let bank_path = bank_dir.join("filter_grooves.json");
    let saved_cat = save_filter_grooves_file(
        &bank_path,
        std::slice::from_ref(&groove),
        cadence_core::store::WriteMode::CreateNew,
    )
    .unwrap();
    assert_eq!(saved_cat.len(), 1);
    assert!(save_filter_grooves_file(
        &bank_path,
        &[FilterEnvPreset::neutral(7)],
        cadence_core::store::WriteMode::CreateNew,
    )
    .is_err());
    let discovered = load_filter_grooves_from_roots(std::slice::from_ref(&bank_dir));
    assert_eq!(discovered.grooves(), &[groove]);
    assert!(
        parse_filter_grooves_json(&vec![b' '; (MAX_FILTER_GROOVES_BYTES + 1) as usize]).is_err()
    );

    // 4. UserConfig atomic roundtrip, minimal defaults, and diagnostic corruption guard
    let cfg_path = dir.path().join("nested/config.json");
    let mut cfg = UserConfig {
        theme: ThemeId::MidnightNeon,
        font_family: FontFamily::JetBrainsMono,
        ui_scale: 1.15,
        default_preset: 2,
        default_follow: FollowMode::Active,
        auto_record_takes: true,
        show_output_monitor: false,
        top_bar_meter: TopBarMeterMode::Always,
        show_arrange_lane_meters: true,
        default_bpm: 128.0,
        default_root_midi: 53,
        default_scale: "dorian".into(),
        audio_output_device: Some("Studio DAC".into()),
        audio_input_device: Some("USB Preamp".into()),
        audio_input_mode: AudioInputMode::MonoLeft,
        audio_input_monitor: InputMonitorMode::Auto,
        audio_input_latency_ms: -4.5,
        audio_sample_rate: Some(48_000),
        audio_buffer_size: Some(512),
        midi_in_port: Some("Minilab3 MIDI".into()),
        midi_out_port: Some("Minilab3 MIDI".into()),
        midi_profile: "minilab3_daw".into(),
        midi_profile_path: Some(PathBuf::from("/Users/studio/rig.midi.json")),
        midi_pickup: false,
        midi_pad_mode: MidiPadMode::Sections,
        midi_mappings: vec![MidiMapping::new(
            1,
            MidiSource::Cc {
                channel: Some(0),
                cc: 74,
            },
            MidiValueMode::Absolute,
            MidiTarget::Param {
                address: ParamRef::Out {
                    rack: RackRef::Master,
                    param: OutParam::Gain,
                },
            },
        )],
        recent_projects: Vec::new(),
        sample_dirs: vec!["~/Samples".into()],
        preset_dirs: vec!["~/Presets".into()],
        window_width: Some(1728),
        window_height: Some(1024),
        window_maximized: true,
        window_fullscreen: false,
    };
    cfg.record_recent_project_canonical(cfg_path.with_file_name("afterglow.json"));
    save_user_config_to(&cfg_path, &cfg).unwrap();
    let loaded_cfg = load_user_config_from(&cfg_path).unwrap();
    assert_eq!(loaded_cfg, cfg);

    let minimal = parse_user_config_json(b"{}").unwrap();
    assert_eq!(
        minimal.window_dimensions(),
        (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
    );

    let huge_cfg = dir.path().join("oversized_config.json");
    fs::write(&huge_cfg, vec![b' '; (MAX_CONFIG_BYTES + 1) as usize]).unwrap();
    assert!(load_user_config_from(&huge_cfg).is_err());

    let corrupt = dir.path().join("corrupt.json");
    let raw_corrupt = b"{ \"default_bpm\": 128, broken_json }";
    fs::write(&corrupt, raw_corrupt).unwrap();
    let corrupt_load = load_user_config_from_diagnostic(&corrupt);
    assert!(corrupt_load.corrupt_on_disk);
    assert!(corrupt_load.warning.is_some());
    assert_eq!(fs::read(&corrupt).unwrap(), raw_corrupt);
}

#[test]
fn portable_bundle_copies_samples_and_uses_resolved_hints() {
    let src_dir = tempfile::tempdir().unwrap();
    let sample_file = src_dir.path().join("kick hit.wav");
    fs::write(&sample_file, b"RIFF0000WAVE").unwrap();

    let hidden_dir = tempfile::tempdir().unwrap();
    let hint_file = hidden_dir.path().join("snare_hint.wav");
    fs::write(&hint_file, b"RIFF0000WAVE").unwrap();

    let mut project = Project::demo();
    let rack_id = 9999u64;
    let mut kit = RackPatch::default_kit();
    kit.replace_zones(vec![
        RackZone::sample_pad(1, "Kick", 36, "./kick hit.wav"),
        RackZone::sample_pad(2, "Snare", 38, "missing_label.wav"),
    ])
    .unwrap();
    let snare_mod_id = kit.zones()[1].modules()[0].id;
    project.racks.push(Rack::voice(rack_id, "Bundled Kit", kit));

    let out_dir = tempfile::tempdir().unwrap();
    let bundle_dir = out_dir.path().join("bundle");
    let hint = module_sample_key(rack_id, 2, snare_mod_id);
    let plan = PortableBundle::prepare(
        &project,
        &LiveFlags::default(),
        &FilterGrooveCatalog::empty(),
        |key, locator| {
            if key == hint {
                Some(hint_file.clone())
            } else {
                Some(src_dir.path().join(locator))
            }
        },
    )
    .unwrap();
    let report = save_portable_bundle(&plan, &bundle_dir).unwrap();
    assert_eq!(report.samples_copied, 2);
    assert!(report.missing_samples.is_empty());
    assert!(bundle_dir.join("samples/kick_hit.wav").is_file());
    assert!(bundle_dir.join("samples/snare_hint.wav").is_file());

    let (reloaded, _) = load_document(&report.project_path).unwrap();
    let paths: Vec<Option<&str>> = reloaded
        .voice_rack(rack_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .sampler_modules()
        .map(|(_, _, _, smp)| smp.path.as_deref())
        .collect();
    assert_eq!(
        paths,
        vec![
            Some("./samples/kick_hit.wav"),
            Some("./samples/snare_hint.wav")
        ]
    );
}

#[test]
fn portable_bundle_failure_leaves_the_destination_untouched_and_can_be_retried() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("bundle");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&target).unwrap();
    let kick = source.join("kick.wav");
    let snare = source.join("snare.wav");
    fs::write(&kick, b"kick audio").unwrap();
    let mut kit = RackPatch::default_kit();
    kit.replace_zones(vec![
        RackZone::sample_pad(1, "Kick", 36, "./kick.wav"),
        RackZone::sample_pad(2, "Snare", 38, "./snare.wav"),
    ])
    .unwrap();
    let mut project = Project::empty();
    project.racks.push(Rack::voice(1, "Kit", kit));
    let bundle = PortableBundle::prepare(
        &project,
        &LiveFlags::default(),
        &FilterGrooveCatalog::empty(),
        |_, locator| Some(source.join(locator)),
    )
    .unwrap();
    // The second source disappears after resolution. The first must stay private.
    assert!(save_portable_bundle(&bundle, &target).is_err());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    let oversized = fs::File::create(&snare).unwrap();
    oversized
        .set_len(cadence_core::sampler::MAX_SAMPLE_FILE_BYTES + 1)
        .unwrap();
    drop(oversized);
    assert!(save_portable_bundle(&bundle, &target).is_err());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    fs::write(&snare, b"snare audio").unwrap();
    let saved = save_portable_bundle(&bundle, &target).unwrap();
    assert_eq!(saved.samples_copied, 2);
    let manifest = fs::read(&saved.project_path).unwrap();
    fs::write(&kick, b"different kick").unwrap();
    assert!(save_portable_bundle(&bundle, &target).is_err());
    assert_eq!(fs::read(&saved.project_path).unwrap(), manifest);
    assert_eq!(
        fs::read(saved.samples_dir.join("kick.wav")).unwrap(),
        b"kick audio"
    );
}

#[test]
fn portable_bundle_accepts_only_one_competing_writer() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("shared");
    let gate = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let launch = |name| {
            scope.spawn({
                let target = &target;
                let gate = &gate;
                move || {
                    let mut project = Project::demo();
                    project.title = cadence_core::domain::SongName::parse(name).unwrap();
                    let plan = PortableBundle::prepare(
                        &project,
                        &LiveFlags::default(),
                        &FilterGrooveCatalog::empty(),
                        |_, _| None,
                    )
                    .unwrap();
                    gate.wait();
                    save_portable_bundle(&plan, target).ok().map(|_| name)
                }
            })
        };
        let a = launch("First");
        let b = launch("Second");
        [a.join().unwrap(), b.join().unwrap()]
    });
    let winners: Vec<_> = results.into_iter().flatten().collect();
    assert_eq!(winners.len(), 1);
    let (published, _) = load_document(&target.join("project.json")).unwrap();
    assert_eq!(published.title.as_str(), winners[0]);
    assert!(target.join("samples").is_dir());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
#[cfg(unix)]
fn portable_bundle_leaves_linked_folders_and_unrelated_entries_intact() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("original");
    let link = root.path().join("alias");
    fs::create_dir(&dir).unwrap();
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let plan = PortableBundle::prepare(
        &Project::demo(),
        &LiveFlags::default(),
        &FilterGrooveCatalog::empty(),
        |_, _| None,
    )
    .unwrap();
    assert!(save_portable_bundle(&plan, &link).is_err());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::write(dir.join("notes.txt"), b"unrelated").unwrap();
    assert!(save_portable_bundle(&plan, &dir).is_err());
    assert_eq!(fs::read(dir.join("notes.txt")).unwrap(), b"unrelated");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn take_journal_rejects_oversized_headers_and_never_truncates_an_existing_take() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.take.jsonl");
    let sink = open_disk_journal_sink_with_limit(path.clone(), TAKE_END_RESERVE_BYTES).unwrap();
    let result = TakeJournal::open_with_sink(
        Some(path.clone()),
        Some(sink),
        &Project::demo(),
        &LiveFlags::default(),
        &[],
        0,
        None,
        Vec::new(),
    );
    assert!(result.is_err());
    assert!(!path.exists());
    fs::write(&path, b"earlier take").unwrap();
    assert!(open_disk_journal_sink(path.clone()).is_err());
    assert_eq!(fs::read(path).unwrap(), b"earlier take");
}

#[test]
fn take_journal_disk_and_memory_sinks_enforce_caps_recovery_and_strict_schema() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::demo();
    let flags = LiveFlags::default();

    // 1. Empty journal discards file on seal.
    let empty_path = dir.path().join("empty.take.jsonl");
    let empty_sink = open_disk_journal_sink(empty_path.clone()).unwrap();
    let empty = TakeJournal::open_with_sink(
        Some(empty_path.clone()),
        Some(empty_sink),
        &project,
        &flags,
        &[],
        0,
        None,
        Vec::new(),
    )
    .unwrap();
    assert!(empty.seal(0).unwrap().is_none());
    assert!(!empty_path.exists());

    // 2. Active journal streams marks, events, edits, seals, reloads, and recovers crashes.
    let live_path = dir.path().join("live.take.jsonl");
    let live_sink = open_disk_journal_sink(live_path.clone()).unwrap();
    let seg = Segment::new(0, 0, None, EndRule::Loop);
    let mut journal = TakeJournal::open_with_sink(
        Some(live_path.clone()),
        Some(live_sink),
        &project,
        &flags,
        &[],
        0,
        Some(seg),
        Vec::new(),
    )
    .unwrap();
    journal.advance_to(16);
    journal.record(&[Landed {
        at: 16,
        change: Change::Launch {
            lane: project.lanes[0].id,
            entry: project.lanes[0].launch[0],
        },
        label: "launch".into(),
    }]);
    let mut edited = project.clone();
    edited.title = cadence_core::domain::SongName::parse("Edited").unwrap();
    let edits = diff_project_edits(&project, &edited);
    journal.record_song(32, Some(edits), &edited, "rename");
    let sealed = journal.seal(48).unwrap().unwrap();
    let loaded = load_take(&live_path).unwrap();
    assert_eq!(loaded.end_step, 48);
    assert_eq!(loaded.events.len(), 2);
    let reencoded = write_take_jsonl(&sealed).unwrap();
    assert_eq!(parse_take_jsonl(&reencoded, false).unwrap().events.len(), 2);

    // Crash simulation: strip TakeEnd and append partial JSON line.
    let text = fs::read_to_string(&live_path).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    lines.pop();
    let mut payload = lines.join("\n");
    payload.push_str("\n{\"at\":64,\"label\":\"half");
    let crash_path = dir.path().join("crash.take.jsonl");
    fs::write(&crash_path, payload).unwrap();
    assert!(load_take(&crash_path).is_err());
    let recovered = load_take_recover(&crash_path).unwrap();
    assert_eq!(recovered.events.len(), 2);

    // 3. Disk and MemoryJsonlSink enforce byte caps synchronously and seal readably.
    let header = TakeHeader {
        take: TAKE_VERSION,
        title: project.title.to_string(),
        start_step: 0,
        active: Vec::new(),
        project: Box::new(project.clone()),
        flags: flags.clone(),
        segment: None,
        filter_grooves: Vec::new(),
    };
    let header_bytes = serde_json::to_vec(&TakeHeaderDto::from(&header))
        .unwrap()
        .len() as u64
        + 1;
    let cap_bytes = header_bytes + 512 + TAKE_END_RESERVE_BYTES;

    let disk_cap_path = dir.path().join("capped.take.jsonl");
    let disk_cap_sink =
        open_disk_journal_sink_with_limit(disk_cap_path.clone(), cap_bytes).unwrap();
    let mut disk_journal = TakeJournal::open_with_sink(
        Some(disk_cap_path.clone()),
        Some(disk_cap_sink),
        &project,
        &flags,
        &[],
        0,
        None,
        Vec::new(),
    )
    .unwrap();
    for i in 0..200u64 {
        let step = (i + 1) * 4;
        disk_journal.advance_to(step);
        disk_journal.record_flags(step, flags.clone(), &format!("event-{i:04}"));
    }
    assert!(disk_journal.is_capped());
    disk_journal.seal(900).unwrap().unwrap();
    assert!(fs::metadata(&disk_cap_path).unwrap().len() <= cap_bytes);
    let capped_loaded = load_take(&disk_cap_path).unwrap();
    assert_eq!(capped_loaded.end_step, 900);
    assert!(!capped_loaded.events.is_empty() && capped_loaded.events.len() < 200);

    let captured: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&captured);
    let mem_sink = MemoryJsonlSink::with_on_seal(move |bytes| {
        *slot.lock().unwrap() = Some(bytes);
        Ok(())
    })
    .with_max_bytes(cap_bytes);
    let mut mem_journal = TakeJournal::open_with_sink(
        None,
        Some(Box::new(mem_sink)),
        &project,
        &flags,
        &[],
        0,
        None,
        Vec::new(),
    )
    .unwrap();
    for i in 0..200u64 {
        let step = (i + 1) * 4;
        mem_journal.advance_to(step);
        mem_journal.record_flags(step, flags.clone(), &format!("mem-{i:04}"));
    }
    assert!(mem_journal.is_capped());
    mem_journal.seal(900).unwrap().unwrap();
    let mem_bytes = captured.lock().unwrap().clone().unwrap();
    assert!(mem_bytes.len() as u64 <= cap_bytes);
    let mem_loaded = parse_take_jsonl(&mem_bytes, false).unwrap();
    assert_eq!(mem_loaded.end_step, 900);
    assert!(!mem_loaded.events.is_empty() && mem_loaded.events.len() < 200);

    // 4. Reject bad take version, non-Notes overrides/launches, and unknown ops.
    let valid_lane = project.lanes[0].id;
    let values_node = project
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Values { .. }))
        .unwrap()
        .id;
    let bad_header = TakeHeader {
        active: vec![Override {
            lane: valid_lane,
            entry: Launchable::new(values_node),
            anchor: 0,
        }],
        ..header.clone()
    };
    let mut bad_bytes = serde_json::to_vec(&TakeHeaderDto::from(&bad_header)).unwrap();
    bad_bytes.push(b'\n');
    assert!(parse_take_jsonl(&bad_bytes, false).is_err());

    let bad_launch = TakeEvent {
        at: 4,
        change: TakeChange::Launch {
            lane: valid_lane,
            entry: Launchable::new(values_node),
        },
        label: "bad launch".into(),
    };
    let mut launch_bytes = serde_json::to_vec(&TakeHeaderDto::from(&header)).unwrap();
    launch_bytes.push(b'\n');
    launch_bytes.extend_from_slice(&serde_json::to_vec(&TakeEventDto::from(&bad_launch)).unwrap());
    launch_bytes.push(b'\n');
    launch_bytes.extend_from_slice(&serde_json::to_vec(&TakeEndDto { end: 16 }).unwrap());
    launch_bytes.push(b'\n');
    assert!(parse_take_jsonl(&launch_bytes, false).is_err());

    for bad_ver in [TAKE_VERSION - 1, TAKE_VERSION + 1] {
        let mut wrong = header.clone();
        wrong.take = bad_ver;
        let mut b = serde_json::to_vec(&TakeHeaderDto::from(&wrong)).unwrap();
        b.push(b'\n');
        b.extend_from_slice(&serde_json::to_vec(&TakeEndDto { end: 16 }).unwrap());
        b.push(b'\n');
        let err = parse_take_jsonl(&b, false).unwrap_err();
        assert!(format!("{err:#}").contains(&format!("Unsupported take version {bad_ver}")));
    }

    let mut bad_op = serde_json::to_vec(&TakeHeaderDto::from(&header)).unwrap();
    bad_op.push(b'\n');
    bad_op.extend_from_slice(br#"{"at":0,"label":"bad","change":{"op":"unknown_change"}}"#);
    bad_op.push(b'\n');
    bad_op.extend_from_slice(&serde_json::to_vec(&TakeEndDto { end: 16 }).unwrap());
    bad_op.push(b'\n');
    assert!(parse_take_jsonl(&bad_op, false).is_err());
}

#[test]
fn preset_catalog_scanner_respects_priority_limits_and_skips_groove_banks() {
    use cadence_core::params::InstrumentParam;
    use cadence_core::rack::ModuleParam;
    use cadence_formats::presets::discover_from_roots_with_limits;

    let empty = discover_from_roots(&[PathBuf::from("/nonexistent/cadence/presets")]);
    assert!(empty.is_empty());
    assert!(empty.warnings().is_empty());

    let base = tempfile::tempdir().unwrap();
    let proj_presets = base.path().join("proj_presets");
    let global_presets = base.path().join("global_presets");
    fs::create_dir_all(proj_presets.join("synth")).unwrap();
    fs::create_dir_all(global_presets.join("synth")).unwrap();
    fs::create_dir_all(global_presets.join("kits")).unwrap();

    let mut p_override = RackPatch::acid_303();
    p_override
        .write_param_native(
            InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            999.0,
        )
        .unwrap();
    save_preset(
        &proj_presets.join("synth/acid-303.json"),
        &RackPreset::new("Acid 303", Some("Bass".into()), p_override),
    )
    .unwrap();

    let mut p_global = RackPatch::acid_303();
    p_global
        .write_param_native(
            InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            440.0,
        )
        .unwrap();
    save_preset(
        &global_presets.join("synth/acid-303.json"),
        &RackPreset::new("Acid 303", Some("Bass".into()), p_global),
    )
    .unwrap();
    save_preset(
        &global_presets.join("kits/tr-808.json"),
        &RackPreset::new("TR-808", Some("Drum Kits".into()), RackPatch::default_kit()),
    )
    .unwrap();

    fs::write(
        global_presets.join("filter_grooves.json"),
        b"{\"version\":1,\"grooves\":[]}",
    )
    .unwrap();
    fs::write(
        global_presets.join("acid_custom.grooves.json"),
        b"{\"version\":1,\"grooves\":[]}",
    )
    .unwrap();
    fs::write(global_presets.join("broken.json"), b"{ not valid json").unwrap();

    let catalog = discover_from_roots(&[proj_presets, global_presets]);
    assert_eq!(catalog.entries().len(), 2);
    assert_eq!(catalog.warnings().len(), 1);
    assert!(catalog.warnings()[0].contains("broken.json"));

    let acid = catalog.find("303").expect("alias 303 must resolve");
    let cutoff = acid
        .patch
        .read_param_native(InstrumentParam::Module {
            zone: 1,
            module: 2,
            param: ModuleParam::Cutoff,
        })
        .unwrap();
    assert!((cutoff - 999.0).abs() < 1e-4);
    assert_eq!(
        catalog.find_by_category("Drum Kits", "808").unwrap().id,
        "tr-808"
    );

    let limit_dir = tempfile::tempdir().unwrap();
    for i in 0..12 {
        save_preset(
            &limit_dir.path().join(format!("patch-{i:02}.json")),
            &RackPreset::new(
                format!("Patch {i:02}"),
                Some("Synth".into()),
                RackPatch::default_synth(),
            ),
        )
        .unwrap();
    }
    let limited = discover_from_roots_with_limits(&[limit_dir.path().to_path_buf()], 100, 5);
    assert_eq!(limited.entries().len(), 5);
    assert!(limited
        .warnings()
        .iter()
        .any(|w| w.contains("Preset scan reached item limit (5)")));
}

#[test]
fn factory_filter_grooves_validate_roundtrip_nodes_and_fallback_on_corrupt_roots() {
    use cadence_core::filter_patterns::{
        strip_groove_id_prefix, CompiledFilterPattern, MAX_FILTER_ENV_STEPS,
    };

    let path = repo_root().join("presets/filter_grooves.json");
    let catalog = load_filter_grooves_file(&path).unwrap();
    assert_eq!(catalog.len(), 24);
    for (idx, groove) in catalog.grooves().iter().enumerate() {
        assert_eq!(usize::from(groove.id), idx);
        assert!((1..=MAX_FILTER_ENV_STEPS as u8).contains(&groove.length));
        let mut project = Project::empty();
        let (nodes, bound_id) =
            groove.to_project_nodes(10, 11, strip_groove_id_prefix(&groove.name).into(), None);
        for node in nodes {
            project.nodes.push(node);
        }
        project.validate().unwrap();
        let round_tripped = project.compile_filter_node(bound_id).unwrap();
        assert_eq!(round_tripped, groove.compile());
        let rebuilt = FilterEnvPreset::from_compiled(
            groove.id,
            &groove.name,
            &groove.category,
            round_tripped,
        )
        .unwrap();
        assert_eq!(rebuilt, *groove);
    }
    assert_eq!(catalog.compiled(24), CompiledFilterPattern::neutral());

    let bad_dir = tempfile::tempdir().unwrap();
    let good_dir = tempfile::tempdir().unwrap();
    fs::write(bad_dir.path().join("filter_grooves.json"), b"{ not json").unwrap();
    save_filter_grooves_file(
        &good_dir.path().join("filter_grooves.json"),
        &[FilterEnvPreset::neutral(7)],
        cadence_core::store::WriteMode::CreateNew,
    )
    .unwrap();
    let resolved = load_filter_grooves_from_roots(&[
        bad_dir.path().to_path_buf(),
        good_dir.path().to_path_buf(),
    ]);
    assert_eq!(resolved.len(), 1);
    assert!(resolved.contains(7));
    assert_eq!(resolved.warnings().len(), 1);
}

#[test]
fn generated_note_transforms_reject_bad_velocity_and_gate_at_decode() {
    use cadence_formats::dto::project::TransformOpDto;
    let decode = |velocity, gate| {
        TransformOp::try_from(TransformOpDto::NotesFromValues {
            degree_offset: 0,
            velocity,
            gate,
        })
    };
    for (velocity, gate) in [
        (f32::INFINITY, 0.75),
        (1.01, 0.75),
        (-0.1, 0.75),
        (0.8, f32::NAN),
        (0.8, 0.01),
        (0.8, 65.0),
    ] {
        assert!(decode(velocity, gate).is_err());
    }
    assert_eq!(
        decode(0.0, NoteGate::MAX.as_f32()).unwrap(),
        TransformOp::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::MIN,
            gate: NoteGate::MAX,
        }
    );
}

#[test]
fn dto_schemas_enforce_strict_bounds_choice_slugs_and_compact_defaults() {
    use cadence_core::material::{Edit, Item};
    use cadence_core::mixer::{DelayMode, DriveMode, EffectDevice};
    use cadence_core::music::{ChordTone, Pitch, StepChange, StepCondition, TimeSignature};
    use cadence_core::params::{ChoiceEnum, ValueMode};
    use cadence_core::rack::{
        EnvMode, FilterMode, ModuleKindTag, ResonatorMode, SampleLoopMode, SamplerModule,
    };
    use cadence_core::sampler::SampleSlice;
    use cadence_formats::dto::project::{NodeDto, SectionDto, SectionInstanceDto};
    use cadence_formats::dto::rack::{EffectDeviceDto, RackPatchDto, SamplerModuleDto};
    use cadence_formats::dto::{ChoiceDto, NoteEventDto, StepChangeDto, TimeSignatureDto};

    // 1. NoteEventDto: skips defaults, enforces degree XOR midi, rejects unknown fields.
    let plain = NoteEvent::degree(4, 3);
    let plain_json = serde_json::to_string(&NoteEventDto::from(&plain)).unwrap();
    assert!(!plain_json.contains("offset"));
    assert!(!plain_json.contains("condition"));
    assert!(!plain_json.contains("probability"));
    assert!(!plain_json.contains("retrigger"));
    assert!(!plain_json.contains("chord"));
    assert!(!plain_json.contains("accidental"));
    let parsed_plain: NoteEvent = serde_json::from_str::<NoteEventDto>(&plain_json)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(parsed_plain, plain);

    let minimal_midi: NoteEvent = serde_json::from_str::<NoteEventDto>(r#"{"step":2,"midi":36}"#)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(minimal_midi, NoteEvent::midi(2, 36));

    let rich = NoteEvent::note(
        7,
        Pitch::Degree {
            degree: 5,
            accidental: -1,
        },
    )
    .with_offset(0.5)
    .unwrap()
    .with_velocity(Velocity::new(0.95).unwrap())
    .with_gate(NoteGate::new(2.0).unwrap())
    .with_condition(StepCondition::new(2, 4).unwrap())
    .with_probability(0.6)
    .unwrap()
    .with_retrigger(3)
    .unwrap()
    .with_chord(vec![ChordTone {
        pitch: Pitch::degree(7),
        velocity: Velocity::new(0.7).unwrap(),
        gate: NoteGate::new(1.5).unwrap(),
    }])
    .unwrap();
    let rich_json = serde_json::to_string(&NoteEventDto::from(&rich)).unwrap();
    let rich_back: NoteEvent = serde_json::from_str::<NoteEventDto>(&rich_json)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(rich_back, rich);

    for bad_velocity in [f32::NAN, f32::INFINITY, -0.1, 1.01] {
        let mut root = NoteEventDto::from(&rich);
        root.velocity = bad_velocity;
        assert!(NoteEvent::try_from(root).is_err());
        let mut chord = NoteEventDto::from(&rich);
        chord.chord[0].velocity = bad_velocity;
        assert!(NoteEvent::try_from(chord).is_err());
    }
    for bad_gate in [f32::NAN, f32::INFINITY, 0.01, 65.0] {
        let mut root = NoteEventDto::from(&rich);
        root.gate = bad_gate;
        assert!(NoteEvent::try_from(root).is_err());
        let mut chord = NoteEventDto::from(&rich);
        chord.chord[0].gate = bad_gate;
        assert!(NoteEvent::try_from(chord).is_err());
    }

    for bad_offset in [f32::NAN, f32::INFINITY, -0.01, 1.0, 1.5] {
        let mut dto = NoteEventDto::from(&rich);
        dto.offset = bad_offset;
        assert!(NoteEvent::try_from(dto).is_err());
    }
    for bad_prob in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
        let mut dto = NoteEventDto::from(&rich);
        dto.probability = bad_prob;
        assert!(NoteEvent::try_from(dto).is_err());
    }
    for bad_retrig in [0, cadence_core::music::MAX_RETRIGGER + 1] {
        let mut dto = NoteEventDto::from(&rich);
        dto.retrigger = bad_retrig;
        assert!(NoteEvent::try_from(dto).is_err());
    }
    for (bad_turn, bad_every) in [(0, 1), (1, 0), (3, 2), (1, StepCondition::MAX_EVERY + 1)] {
        let mut dto = NoteEventDto::from(&rich);
        dto.condition = cadence_formats::dto::StepConditionDto {
            turn: bad_turn,
            every: bad_every,
        };
        assert!(NoteEvent::try_from(dto).is_err());
    }
    {
        let mut dto = NoteEventDto::from(&rich);
        dto.chord = (0..=cadence_core::music::MAX_CHORD_TONES)
            .map(|i| {
                ChordTone {
                    pitch: Pitch::degree(i as i16 + 2),
                    velocity: Velocity::new(0.7).unwrap(),
                    gate: NoteGate::new(1.0).unwrap(),
                }
                .into()
            })
            .collect();
        assert!(NoteEvent::try_from(dto).is_err());
    }
    assert!(
        cadence_core::material::Key::try_from(cadence_formats::dto::project::KeyDto {
            root_midi: 60,
            scale: vec![0, 5, 3],
        })
        .is_err()
    );

    assert!(serde_json::from_str::<NoteEventDto>(r#"{"step":0,"degree":1,"extra":true}"#).is_err());
    let both_dto: NoteEventDto =
        serde_json::from_str(r#"{"step":0,"degree":1,"midi":60}"#).unwrap();
    assert!(NoteEvent::try_from(both_dto).is_err());
    let neither_dto: NoteEventDto = serde_json::from_str(r#"{"step":0}"#).unwrap();
    assert!(NoteEvent::try_from(neither_dto).is_err());

    // 2. StepChangeDto & TimeSignatureDto bounds.
    let rest = StepChange::rest(3);
    let rest_json = serde_json::to_string(&StepChangeDto::from(&rest)).unwrap();
    assert_eq!(rest_json, r#"{"step":3}"#);
    assert_eq!(
        StepChange::try_from(serde_json::from_str::<StepChangeDto>(&rest_json).unwrap()).unwrap(),
        rest
    );
    let change = StepChange::events(
        5,
        vec![
            NoteEvent::degree(5, 1),
            NoteEvent::degree(5, 3).with_offset(0.5).unwrap(),
        ],
    );
    let change_json = serde_json::to_string(&StepChangeDto::from(&change)).unwrap();
    assert_eq!(
        StepChange::try_from(serde_json::from_str::<StepChangeDto>(&change_json).unwrap()).unwrap(),
        change
    );

    let ts = TimeSignature::new(7, 8).unwrap();
    let ts_json = serde_json::to_string(&TimeSignatureDto::from(ts)).unwrap();
    assert_eq!(
        TimeSignature::try_from(serde_json::from_str::<TimeSignatureDto>(&ts_json).unwrap())
            .unwrap(),
        ts
    );
    for bad in [
        r#"{"numerator":0,"denominator":4}"#,
        r#"{"numerator":4,"denominator":3}"#,
        r#"{"numerator":17,"denominator":4}"#,
    ] {
        let dto: TimeSignatureDto = serde_json::from_str(bad).unwrap();
        assert!(TimeSignature::try_from(dto).is_err());
    }
    assert!(serde_json::from_str::<TimeSignatureDto>(
        r#"{"numerator":4,"denominator":4,"extra":1}"#
    )
    .is_err());

    // 3. ChoiceDto wire format matches ChoiceEnum::slug() across enums.
    fn assert_choice_json<T: ChoiceEnum + std::fmt::Debug>() {
        for &v in T::ALL {
            let json = serde_json::to_string(&ChoiceDto(v)).unwrap();
            assert_eq!(json, format!("\"{}\"", v.slug()));
            assert_eq!(serde_json::from_str::<ChoiceDto<T>>(&json).unwrap().0, v);
        }
    }
    assert_choice_json::<ValueMode>();
    assert_choice_json::<FilterMode>();
    assert_choice_json::<ResonatorMode>();
    assert_choice_json::<DelayMode>();
    assert_choice_json::<DriveMode>();
    assert_choice_json::<ModuleKindTag>();
    assert_choice_json::<SampleLoopMode>();
    assert_choice_json::<EnvMode>();
    assert_eq!(
        serde_json::to_string(&ChoiceDto(ModuleKindTag::LoFi)).unwrap(),
        "\"lofi\""
    );
    assert_eq!(
        serde_json::to_string(&ChoiceDto(FilterMode::LowPass6)).unwrap(),
        "\"low_pass_6\""
    );

    // 4. SamplerModuleDto flat JSON + deny_unknown_fields + RackPatch templates & demos.
    let sampler = SamplerModule {
        path: Some("drums/kick.wav".into()),
        root_midi: 48,
        coarse_semitones: -5,
        fine_cents: 12.5,
        sample_start: 100,
        sample_end: 4000,
        loop_mode: SampleLoopMode::PingPong,
        loop_start: 500,
        loop_end: 3000,
        loop_xfade_ms: 8.5,
        one_shot: false,
        level: 0.85,
        slices: vec![
            SampleSlice::new(100, Some("Hit 1".into())),
            SampleSlice::new(2000, None),
        ],
    };
    let s_json = serde_json::to_string(&SamplerModuleDto::from(&sampler)).unwrap();
    let s_val: Value = serde_json::from_str(&s_json).unwrap();
    assert_eq!(s_val["path"], "drums/kick.wav");
    assert_eq!(s_val["root_midi"], 48);
    assert_eq!(s_val["loop_mode"], "ping_pong");
    let s_back = SamplerModule::from(serde_json::from_str::<SamplerModuleDto>(&s_json).unwrap());
    assert_eq!(s_back, sampler);
    assert!(serde_json::from_str::<SamplerModuleDto>(r#"{"unknown_field": 1}"#).is_err());

    for rack in [
        RackPatch::default_synth(),
        RackPatch::default_sampler(),
        RackPatch::default_kit(),
        RackPatch::blank_modular(),
        RackPatch::acid_303(),
    ] {
        let json = serde_json::to_string_pretty(&RackPatchDto::from(&rack)).unwrap();
        let parsed =
            RackPatch::try_from(serde_json::from_str::<RackPatchDto>(&json).unwrap()).unwrap();
        assert_eq!(parsed, rack);
    }

    // 5. EffectDeviceDto, NodeDto, SectionDto, EditDto, SectionInstanceDto compact JSON.
    let verb = EffectDevice::reverb(7);
    let verb_json = serde_json::to_string(&EffectDeviceDto::from(&verb)).unwrap();
    assert_eq!(
        EffectDevice::from(serde_json::from_str::<EffectDeviceDto>(&verb_json).unwrap()),
        verb
    );

    let anon = Node::new(
        7,
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "cutoff".into(),
            },
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    );
    let node_json = serde_json::to_string(&NodeDto::from(&anon)).unwrap();
    assert!(!node_json.contains("name"));
    assert!(!node_json.contains("bypassed"));
    assert_eq!(
        Node::try_from(serde_json::from_str::<NodeDto>(&node_json).unwrap()).unwrap(),
        anon
    );

    let mut sec = Section::new(30, "Chorus", 64);
    sec.conductor.tempo = Some(128.0);
    sec.conductor.feel = Some(0.0);
    sec.values.push((
        ParamRef::Node {
            node: 7,
            param: NodeParam::ArpRate,
        },
        2.0,
    ));
    let sec_json = serde_json::to_string(&SectionDto::from(&sec)).unwrap();
    assert_eq!(
        Section::try_from(serde_json::from_str::<SectionDto>(&sec_json).unwrap()).unwrap(),
        sec
    );

    let edit = Edit::SetSectionValue {
        section: 30,
        address: ParamRef::Lane {
            lane: 3,
            slot: VoiceSlotParam::Dynamics,
        },
        value: Some(0.75),
    };
    let edit_json = serde_json::to_string(&EditDto::from(&edit)).unwrap();
    assert_eq!(
        Edit::try_from(serde_json::from_str::<EditDto>(&edit_json).unwrap()).unwrap(),
        edit
    );

    let empty_inst = SectionInstance::new(40, 30, 0);
    let empty_inst_val = serde_json::to_value(SectionInstanceDto::from(&empty_inst)).unwrap();
    assert!(empty_inst_val.get("overrides").is_none());

    let mut play_inst = SectionInstance::new(41, 30, 32);
    play_inst.overrides.push(Item::Play {
        lane: 20,
        placement: Placement::new(70, 3, 0, 16),
    });
    let play_val = serde_json::to_value(SectionInstanceDto::from(&play_inst)).unwrap();
    assert_eq!(play_val["overrides"][0]["kind"], "play");
    assert_eq!(play_val["overrides"][0]["placement"]["node"], 3);

    let mut silence_inst = SectionInstance::new(42, 30, 64);
    silence_inst.overrides.push(Item::Silence {
        id: 71,
        lane: 20,
        start_step: 0,
        length_steps: 16,
    });
    let silence_val = serde_json::to_value(SectionInstanceDto::from(&silence_inst)).unwrap();
    assert_eq!(silence_val["overrides"][0]["kind"], "silence");
}

#[test]
fn project_dto_rejects_invalid_song_fields_and_mismatched_rack_payloads() {
    use cadence_formats::dto::project::ProjectDto;
    let project = Project::demo();
    let mut dto = ProjectDto::from(&project);
    dto.bpm = f64::NAN;
    assert!(Project::try_from(dto).is_err());

    let mut dto = ProjectDto::from(&project);
    dto.title.clear();
    assert!(Project::try_from(dto).is_err());

    let mut dto = ProjectDto::from(&project);
    dto.bars = 0;
    assert!(Project::try_from(dto).is_err());

    let mut dto = ProjectDto::from(&project);
    let patch = dto.racks[0].voice.take().unwrap();
    assert!(Project::try_from(dto).is_err());

    let mut dto = ProjectDto::from(&project);
    dto.master.voice = Some(patch);
    assert!(Project::try_from(dto).is_err());
}
