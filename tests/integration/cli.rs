//! End-to-end CLI integration tests for the `cadence` host binary:
//! `--write-demo`, `--check`, `--render`, `--stems`, `--render-kit`, `--script`,
//! `--key-script`, `--import`, and `.cadpkg` portable bundle round-trips.

use crate::common;
use cadence_app::{Action, App, CoreHostIo};
use cadence_core::{
    assets::load_graph_samples,
    bundle::{export_bundle, load_bundle},
    eval::compile_group_audition_score,
    graph::{
        load_preset, load_project, save_preset, save_project, BusSpec, EventRoute, GroupScope,
        InPort, NodeBody, NoteSpan, NotesSpec, OutPort, PitchSpec, Project, SplitSpec,
        SubgraphPreset, WirePayload, SUBGRAPH_PRESET_VERSION,
    },
    rack::{drum_midi, EnvModule, SamplerModule, VcaModule, VcoModule, Waveform},
    sampler::SampleLibrary,
};
use cadence_engine::audio::RenderReport;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

fn cadence_bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cadence"));
    cmd.current_dir(common::repo_root());
    cmd
}

fn assert_valid_wav(path: &Path) -> hound::WavSpec {
    assert!(path.is_file(), "expected WAV file at {}", path.display());
    let mut reader =
        hound::WavReader::open(path).unwrap_or_else(|e| panic!("open WAV {}: {e}", path.display()));
    let spec = reader.spec();
    assert!(spec.channels >= 1 && spec.sample_rate >= 8_000);
    let samples: Vec<i32> = reader.samples::<i32>().map(|s| s.unwrap()).collect();
    assert!(
        !samples.is_empty(),
        "WAV {} has zero samples",
        path.display()
    );
    assert!(
        samples.iter().any(|&s| s != 0),
        "WAV {} rendered digital silence",
        path.display()
    );
    spec
}

#[test]
fn write_demo_check_render_and_stems_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let demo_json = dir.path().join("demo.json");
    let render_wav = dir.path().join("demo.wav");
    let report_json = dir.path().join("report.json");
    let stems_dir = dir.path().join("stems");

    // 1. `--write-demo` emits a valid standalone `Project` JSON.
    let out_demo = cadence_bin()
        .arg("--write-demo")
        .arg(&demo_json)
        .output()
        .expect("run --write-demo");
    assert!(
        out_demo.status.success(),
        "--write-demo failed: {}",
        String::from_utf8_lossy(&out_demo.stderr)
    );
    let project = load_project(&demo_json).expect("load written demo project");
    project.validate().expect("written demo validates");

    // 2. `--check` validates graph invariants, score compilation, and sample readiness.
    let out_check = cadence_bin()
        .arg(&demo_json)
        .arg("--check")
        .output()
        .expect("run --check");
    assert!(
        out_check.status.success(),
        "--check failed: {}",
        String::from_utf8_lossy(&out_check.stderr)
    );
    let summary: serde_json::Value =
        serde_json::from_slice(&out_check.stdout).expect("parse --check JSON");
    assert_eq!(summary["valid"], true);
    assert_eq!(summary["ready"], true);
    assert!(summary["nodes"].as_u64().unwrap_or(0) >= 10);
    assert!(summary["wires"].as_u64().unwrap_or(0) >= 10);
    assert!(summary["groups"].as_u64().unwrap_or(0) >= 2);
    assert!(summary["bars"].as_u64().unwrap_or(0) >= 2);

    // 3. `--render` + `--render-report` + `--bars 1` exports stereo WAV + telemetry JSON.
    let out_render = cadence_bin()
        .arg(&demo_json)
        .arg("--render")
        .arg(&render_wav)
        .arg("--render-report")
        .arg(&report_json)
        .arg("--bars")
        .arg("1")
        .arg("--sample-rate")
        .arg("24000")
        .output()
        .expect("run --render");
    assert!(
        out_render.status.success(),
        "--render failed: {}",
        String::from_utf8_lossy(&out_render.stderr)
    );
    let spec = assert_valid_wav(&render_wav);
    assert_eq!(spec.channels, 2);
    assert_eq!(spec.sample_rate, 24_000);
    let report: RenderReport =
        serde_json::from_slice(&std::fs::read(&report_json).unwrap()).expect("parse RenderReport");
    assert_eq!(report.sample_rate, 24_000);
    assert!(report.frames > 0 && report.channels.iter().all(|c| !c.clipped));

    // 4. `--stems` exports `00-Master.wav` plus isolated per-voice stem WAVs.
    let out_stems = cadence_bin()
        .arg(&demo_json)
        .arg("--stems")
        .arg(&stems_dir)
        .arg("--bars")
        .arg("2")
        .arg("--sample-rate")
        .arg("24000")
        .output()
        .expect("run --stems");
    assert!(
        out_stems.status.success(),
        "--stems failed: {}",
        String::from_utf8_lossy(&out_stems.stderr)
    );
    assert_valid_wav(&stems_dir.join("00-Master.wav"));
    let stem_wavs: Vec<_> = std::fs::read_dir(&stems_dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("wav"))
        .collect();
    assert!(
        stem_wavs.len() >= 3,
        "expected Master + >= 2 voice stems, got {}",
        stem_wavs.len()
    );
}

#[test]
fn render_kit_exports_valid_kit_subgraph_preset_and_voice_presets() {
    let dir = tempfile::tempdir().unwrap();
    let samples_out = dir.path().join("baked-samples");
    let kit_preset_out = dir.path().join("presets").join("custom-kit.json");
    let synth_preset_out = dir.path().join("presets").join("custom-kit-synth.json");
    let voices_out = dir.path().join("voices");
    let source_kit = dir.path().join("source-kit-synth.json");

    let mut kit_src = Project::new("Synthetic Source Kit");
    let mut all_members = std::collections::BTreeSet::new();
    let split = kit_src
        .graph
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let kit_bus = kit_src
        .graph
        .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    all_members.insert(split);
    all_members.insert(kit_bus);
    let specs = [
        ("BD", drum_midi::BD, None, Waveform::Sine, 60.0),
        ("SD", drum_midi::SD, None, Waveform::Triangle, 120.0),
        ("CP", drum_midi::CP, None, Waveform::Saw, 90.0),
        ("CH", drum_midi::CH, Some(1), Waveform::Pulse, 40.0),
        ("OH", drum_midi::OH, Some(1), Waveform::Pulse, 180.0),
        ("LT", drum_midi::LT, None, Waveform::Sine, 140.0),
        ("HT", drum_midi::HT, None, Waveform::Sine, 110.0),
        ("RS", drum_midi::RS, None, Waveform::Triangle, 55.0),
    ];
    for (name, midi, choke_group, wf, decay_ms) in specs {
        let vco = kit_src
            .graph
            .insert_node(
                format!("{name} VCO"),
                NodeBody::Vco(VcoModule {
                    waveform: wf,
                    level: 0.7,
                    ..VcoModule::default()
                }),
            )
            .unwrap();
        let env = kit_src
            .graph
            .insert_node(
                format!("{name} Env"),
                NodeBody::Env(EnvModule {
                    attack_ms: 0.5,
                    decay_ms,
                    sustain: 0.0,
                    release_ms: 25.0,
                    ..EnvModule::default()
                }),
            )
            .unwrap();
        let vca = kit_src
            .graph
            .insert_node(format!("{name} VCA"), NodeBody::Vca(VcaModule::default()))
            .unwrap();
        kit_src
            .graph
            .connect_wire(
                (split, OutPort::Out),
                (vco, InPort::Events),
                WirePayload::Events(EventRoute {
                    choke_group,
                    ..EventRoute::single_pad(midi)
                }),
            )
            .unwrap();
        kit_src
            .graph
            .connect_wire(
                (vco, OutPort::Out),
                (vca, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        kit_src
            .graph
            .connect_wire(
                (env, OutPort::Out),
                (vca, InPort::Cv),
                WirePayload::signal_default(),
            )
            .unwrap();
        kit_src
            .graph
            .connect_wire(
                (vca, OutPort::Out),
                (kit_bus, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        all_members.extend([vco, env, vca]);
    }
    kit_src
        .graph
        .create_group("Source Synth Kit", GroupScope::Visual, all_members.clone())
        .unwrap();
    let mut src_preset = SubgraphPreset::extract(
        &kit_src.graph,
        "Source Synth Kit",
        Some("kits".into()),
        &all_members,
    )
    .unwrap();
    src_preset.entry_port = Some((split, InPort::Events));
    src_preset.exit_port = Some((kit_bus, OutPort::Out));
    save_preset(&source_kit, &src_preset).unwrap();

    let out = cadence_bin()
        .arg("--render-kit")
        .arg(&source_kit)
        .arg("--out-samples")
        .arg(&samples_out)
        .arg("--out-preset")
        .arg(&kit_preset_out)
        .arg("--out-synth-preset")
        .arg(&synth_preset_out)
        .arg("--out-voices-dir")
        .arg(&voices_out)
        .arg("--kit-name")
        .arg("Custom Baked Kit")
        .arg("--sample-rate")
        .arg("24000")
        .output()
        .expect("run --render-kit");
    assert!(
        out.status.success(),
        "--render-kit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Baked open-modular `Split` + `Kit Bus` `Visual` SubgraphPreset validates, carries relative
    // sample paths, preserves hat choke routes, and compiles audition cleanly.
    let baked = load_preset(&kit_preset_out).expect("load baked kit SubgraphPreset");
    assert_eq!(baked.version, SUBGRAPH_PRESET_VERSION);
    assert_eq!(baked.name, "Custom Baked Kit");
    baked.validate().expect("baked kit preset validates");

    let mut proj = Project::new("Baked Kit Host");
    let master = proj.graph.master_bus_id().unwrap();
    let ins = proj.graph.insert_preset(&baked).unwrap();
    let kit_gid = *ins.group_map.values().next().expect("kit group");
    let grp = proj.graph.group(kit_gid).unwrap();
    assert_eq!(
        grp.scope,
        GroupScope::Visual,
        "baked kit preset must wrap Split + pads + Kit Bus in GroupScope::Visual"
    );
    let baked_split = grp
        .members
        .iter()
        .copied()
        .find(|&nid| {
            matches!(
                proj.graph.node(nid).map(|n| &n.body),
                Some(NodeBody::Split(_))
            )
        })
        .expect("baked kit must contain a Split node");
    let split_routes: Vec<EventRoute> = proj
        .graph
        .wires()
        .values()
        .filter(|w| w.from == (baked_split, OutPort::Out))
        .filter_map(|w| match w.payload {
            WirePayload::Events(route) => Some(route),
            _ => None,
        })
        .collect();
    assert!(
        split_routes.len() >= 8,
        "expected >= 8 baked drum Split routes, got {}",
        split_routes.len()
    );
    assert!(
        split_routes.iter().any(
            |r| matches!(r.low_midi, drum_midi::CH | drum_midi::OH) && r.choke_group == Some(1)
        ),
        "baked kit must preserve hat choke_group=Some(1) on Split EventRoute wires"
    );

    for n in proj.graph.nodes().values() {
        if let NodeBody::Sampler(smp) = &n.body {
            let loc = smp.path.as_deref().expect("baked sampler path");
            assert!(
                !Path::new(loc).is_absolute(),
                "baked kit sampler locator must be portable/relative: {loc}"
            );
        }
    }
    let exit = ins
        .exit_port
        .expect("baked kit must expose Kit Bus exit_port");
    proj.graph
        .connect_wire(
            exit,
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let mut lib = SampleLibrary::from_roots(&[], Some(&kit_preset_out));
    let sample_rep = load_graph_samples(&proj, &mut lib);
    sample_rep
        .ensure_ready()
        .expect("baked WAV stems resolve relative to preset path");
    assert!(compile_group_audition_score(&proj, kit_gid).is_ok());

    // Live synth kit preset + per-voice modular presets also validate cleanly.
    let synth_kit = load_preset(&synth_preset_out).expect("load synth kit preset");
    synth_kit.validate().unwrap();
    let voice_files: Vec<_> = std::fs::read_dir(&voices_out)
        .unwrap()
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    assert!(voice_files.len() >= 8, "expected >= 8 per-voice presets");
    for vf in &voice_files {
        load_preset(vf).unwrap().validate().unwrap();
    }
}

#[test]
fn script_key_script_and_portable_cadpkg_bundle_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let script_path = dir.path().join("batch.jsonl");
    let scripted_out = dir.path().join("scripted.json");
    let key_script_path = dir.path().join("keys.jsonl");
    let key_out = dir.path().join("key_built.json");

    // 1. `--script` applies JSONL `HostRequest` actions cleanly and saves `--output`.
    let script_jsonl = concat!(
        r#"{"id":1,"action":{"op":"set_title","title":"Scripted Graph"}}"#,
        "\n",
        r#"{"id":2,"action":{"op":"set_tempo","bpm":135.0}}"#,
        "\n",
        r#"{"id":3,"compact":true,"action":{"op":"get_state","compact":true}}"#,
        "\n"
    );
    std::fs::write(&script_path, script_jsonl).unwrap();

    let out_script = cadence_bin()
        .arg("--empty")
        .arg("--script")
        .arg(&script_path)
        .arg("--output")
        .arg(&scripted_out)
        .output()
        .expect("run --script");
    assert!(
        out_script.status.success(),
        "--script failed: {}",
        String::from_utf8_lossy(&out_script.stderr)
    );
    let scripted_proj = load_project(&scripted_out).unwrap();
    assert_eq!(scripted_proj.meta.title, "Scripted Graph");
    assert!((scripted_proj.meta.bpm - 135.0).abs() < 1e-6);

    // 2. `--key-script` replays radial key chords + `expect` assertions.
    // On an empty project centered on `Section 1` (Score domain), `a -> l -> n` attaches a `Notes` node East!
    let key_jsonl = concat!(
        r#"{"label":"Attach Notes East","keys":["a","l","n"],"expect":{"mode":"MAP","dirty":true}}"#,
        "\n",
        r#"{"label":"Toggle Vamp via Transport radial","keys":["t","v"],"expect":{"vamp":true}}"#,
        "\n"
    );
    std::fs::write(&key_script_path, key_jsonl).unwrap();

    let out_keys = cadence_bin()
        .arg("--empty")
        .arg("--key-script")
        .arg(&key_script_path)
        .arg("--output")
        .arg(&key_out)
        .output()
        .expect("run --key-script");
    assert!(
        out_keys.status.success(),
        "--key-script failed: {}",
        String::from_utf8_lossy(&out_keys.stderr)
    );
    let key_proj = load_project(&key_out).unwrap();
    assert!(
        key_proj
            .graph
            .nodes()
            .values()
            .any(|n| matches!(n.body, NodeBody::Notes(_))),
        "key-script chord `a l n` must attach a Notes node"
    );

    // 3. `.cadpkg` portable bundle round-trip (`export_bundle`, `Action::SaveBundle`, and CLI `<bundle.cadpkg> --check --render`).
    let ext_wav_dir = dir.path().join("external_kit");
    let src_proj_dir = dir.path().join("work");
    std::fs::create_dir_all(&ext_wav_dir).unwrap();
    std::fs::create_dir_all(&src_proj_dir).unwrap();
    common::write_decay_wav(&ext_wav_dir.join("pluck.wav"), 1, 24_000, 4_800, 330.0, 0.7);

    let mut bundle_src = Project::new("Portable Bundle");
    let sec = bundle_src.start_section;
    let master = bundle_src.graph.master_bus_id().unwrap();
    let smp = common::add_node(
        &mut bundle_src,
        "Pluck",
        NodeBody::Sampler(SamplerModule {
            path: Some("../external_kit/pluck.wav".into()),
            root_midi: 60,
            one_shot: true,
            ..SamplerModule::default()
        }),
    );
    let pat = common::add_node(
        &mut bundle_src,
        "Hits",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))],
            ..NotesSpec::default()
        }),
    );
    common::wire_activate(&mut bundle_src, sec, pat);
    common::wire_signal(&mut bundle_src, (pat, OutPort::Out), (smp, InPort::TrigIn));
    common::wire_signal(
        &mut bundle_src,
        (smp, OutPort::Out),
        (master, InPort::AudioIn),
    );

    let src_proj_path = src_proj_dir.join("project.json");
    save_project(&src_proj_path, &bundle_src).unwrap();

    let lib = SampleLibrary::from_roots(&[], Some(&src_proj_path));
    let bundle_path = dir.path().join("relocated").join("song.cadpkg");
    let bundle_rep =
        export_bundle(&bundle_src, &src_proj_dir, &lib, &bundle_path).expect("export_bundle");
    assert_eq!(bundle_rep.samples_copied, 1);

    // Delete original external sample directory to prove `.cadpkg` is 100% self-contained!
    std::fs::remove_dir_all(&ext_wav_dir).unwrap();

    let (loaded_bundle_proj, _) = load_bundle(&bundle_path).expect("load_bundle");
    let bundled_smp_path = loaded_bundle_proj
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Sampler(s) => s.path.clone(),
            _ => None,
        })
        .unwrap();
    assert!(
        bundled_smp_path
            .trim_start_matches("./")
            .starts_with("samples/"),
        "expected bundle-local samples/ locator in .cadpkg, got {bundled_smp_path}"
    );

    // Verify `Action::SaveBundle` on `App` as well, and verify CLI opens `.cadpkg` directly.
    let mut app = App::from_project(loaded_bundle_proj, Arc::new(CoreHostIo));
    app.set_project_path(Some(bundle_path.join("project.json")));
    let second_bundle = dir.path().join("second.cadpkg");
    app.apply(Action::SaveBundle {
        dir: second_bundle.clone(),
    })
    .expect("Action::SaveBundle");

    let bundle_wav = dir.path().join("bundle_render.wav");
    let out_bundle = cadence_bin()
        .arg(&second_bundle)
        .arg("--check")
        .arg("--render")
        .arg(&bundle_wav)
        .arg("--bars")
        .arg("1")
        .arg("--sample-rate")
        .arg("24000")
        .output()
        .expect("CLI check + render .cadpkg");
    assert!(
        out_bundle.status.success(),
        ".cadpkg CLI failed: {}",
        String::from_utf8_lossy(&out_bundle.stderr)
    );
    assert_valid_wav(&bundle_wav);
}

#[cfg(not(feature = "rbs"))]
#[test]
fn import_cli_fails_cleanly_in_standalone_build() {
    let dir = tempfile::tempdir().unwrap();
    let rbs_path = dir.path().join("acid_cli.rbs");
    std::fs::write(&rbs_path, b"not-a-loaded-importer").unwrap();

    let out = cadence_bin()
        .arg("--import")
        .arg(&rbs_path)
        .arg("--check")
        .output()
        .expect("run --import");
    assert!(
        !out.status.success(),
        "--import must fail cleanly when external importers are not enabled"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("not enabled"),
        "expected actionable standalone message: {stderr}"
    );
}

#[cfg(feature = "rbs")]
#[test]
fn import_cli_rejects_malformed_rbs_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let rbs_path = dir.path().join("malformed_cli.rbs");
    std::fs::write(&rbs_path, b"not-a-valid-rbs-file").unwrap();

    let out = cadence_bin()
        .arg("--import")
        .arg(&rbs_path)
        .arg("--check")
        .output()
        .expect("run --import");
    assert!(
        !out.status.success(),
        "--import must reject malformed .rbs bytes cleanly"
    );
}
