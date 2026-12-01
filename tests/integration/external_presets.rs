//! Integration tests loading all 63 factory `SubgraphPreset`s (`presets/{synth,drums,kits}/*.json`),
//! inserting each into a `Project`, validating invariants, compiling `ExecutionPlan`s,
//! compiling isolated `AuditionPlan`s, and rendering representative synth, drum, and kit voices.

use crate::common;
use cadence_app::{Action, App};
use cadence_core::{
    eval::{compile_audition_plan, compile_execution_plan, compile_group_audition_score},
    graph::{
        load_preset, parse_preset_json, serialize_preset_json, GroupScope, InPort, NodeBody,
        OutPort, Project, SubgraphPreset, WirePayload, SUBGRAPH_PRESET_VERSION,
    },
};
use cadence_engine::audio::render_schedule_f32;
use std::path::PathBuf;

fn collect_preset_files(subdir: &str) -> Vec<PathBuf> {
    let dir = common::presets_dir().join(subdir);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    files
}

fn wire_inserted_preset_to_master(project: &mut Project) {
    let master = project.graph.master_bus_id().expect("master bus");
    let terminal_ids: Vec<_> = project
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| {
            if nid == master || matches!(n.body, NodeBody::Section(_)) {
                return None;
            }
            let is_vca = matches!(n.body, NodeBody::Vca(_));
            let has_audio_out = project
                .graph
                .wires()
                .values()
                .any(|w| w.from == (nid, OutPort::Out) && w.to.1 == InPort::AudioIn);
            (is_vca && !has_audio_out).then_some(nid)
        })
        .collect();
    for vca_id in terminal_ids {
        project
            .graph
            .connect_wire(
                (vca_id, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }
}

#[test]
fn all_63_factory_presets_load_insert_validate_compile_and_audition() {
    let synth_files = collect_preset_files("synth");
    let drum_files = collect_preset_files("drums");
    let kit_files = collect_preset_files("kits");

    assert_eq!(synth_files.len(), 11, "expected 11 synth presets");
    assert_eq!(drum_files.len(), 46, "expected 46 drum presets");
    assert_eq!(kit_files.len(), 6, "expected 6 kit presets");

    let catalog = common::factory_preset_catalog();
    assert_eq!(
        catalog.entries().len(),
        63,
        "SubgraphPresetCatalog must index all 63 presets"
    );

    for (category, files) in [
        ("synth", &synth_files),
        ("drums", &drum_files),
        ("kits", &kit_files),
    ] {
        for path in files {
            let preset = load_preset(path)
                .unwrap_or_else(|e| panic!("load_preset {}: {e:#}", path.display()));
            assert_eq!(preset.version, SUBGRAPH_PRESET_VERSION);
            preset
                .validate()
                .unwrap_or_else(|e| panic!("validate {}: {e:#}", path.display()));

            // Verify lossless JSON roundtrip on every factory preset.
            let encoded = serialize_preset_json(&preset).unwrap();
            let decoded = parse_preset_json(&encoded).unwrap();
            assert_eq!(
                decoded,
                preset,
                "preset JSON roundtrip mismatch: {}",
                path.display()
            );

            // Insert into a clean Project, wire terminal VCAs to Master, validate, compile, and audition!
            let mut project = Project::new(format!("Test {}", preset.name));
            let ins = project
                .graph
                .insert_preset(&preset)
                .unwrap_or_else(|e| panic!("insert_preset {}: {e:#}", path.display()));
            assert!(
                !ins.node_map.is_empty(),
                "{} inserted zero nodes",
                path.display()
            );
            wire_inserted_preset_to_master(&mut project);

            project
                .validate()
                .unwrap_or_else(|e| panic!("Project::validate after {}: {e:#}", path.display()));
            let plan = compile_execution_plan(&project, 24_000)
                .unwrap_or_else(|e| panic!("compile_execution_plan {}: {e:#}", path.display()));
            assert!(
                !plan.voice_groups.is_empty(),
                "{} must lower at least one voice group",
                path.display()
            );

            if category == "kits" {
                let kit_gid = *ins.group_map.values().next().expect("kit group id");
                let grp = project.graph.group(kit_gid).unwrap();
                assert!(
                    matches!(grp.scope, GroupScope::Kit { ref zones } if zones.len() >= 8),
                    "kit preset {} must have GroupScope::Kit with >= 8 zones",
                    path.display()
                );
                let aud_score =
                    compile_group_audition_score(&project, kit_gid).unwrap_or_else(|e| {
                        panic!("compile_group_audition_score {}: {e:#}", path.display())
                    });
                assert!(aud_score.arrangement_steps() > 0);
            } else {
                let target_nid = if let Some(&gid) = ins.group_map.values().next() {
                    let aud_score = compile_group_audition_score(&project, gid)
                        .unwrap_or_else(|e| panic!("group audition {}: {e:#}", path.display()));
                    assert!(aud_score.arrangement_steps() > 0);
                    *project
                        .graph
                        .group(gid)
                        .unwrap()
                        .members
                        .iter()
                        .next()
                        .unwrap()
                } else {
                    *ins.node_map.values().next().unwrap()
                };
                let aud_plan = compile_audition_plan(&project, target_nid)
                    .unwrap_or_else(|e| panic!("compile_audition_plan {}: {e:#}", path.display()));
                assert!(aud_plan.score.arrangement_steps() > 0);
            }
        }
    }
}

#[test]
fn representative_synth_drum_and_kit_presets_render_non_silent_audio_and_extract_roundtrip() {
    let sr = 24_000_u32;
    for rel in [
        "synth/acid-303.json",
        "synth/warm-pad.json",
        "drums/tr-808-bd.json",
        "drums/tr-909-sd.json",
        "kits/edm-kit.json",
        "kits/tr-808-synth.json",
    ] {
        let path = common::presets_dir().join(rel);
        let preset = load_preset(&path).unwrap();

        let mut app = App::new();
        let master = app.project().graph.master_bus_id().unwrap();
        let out = app
            .apply(Action::InsertPreset {
                preset: preset.clone(),
                attach_to: Some((master, InPort::AudioIn)),
            })
            .unwrap();
        assert!(out.dirty);

        // Ensure multi-zone kit VCAs are all wired to Master before rendering audition.
        let mut proj = app.project().clone();
        wire_inserted_preset_to_master(&mut proj);
        let bank = common::load_ready_samples(&proj, None);

        let target_gid = *proj
            .graph
            .groups()
            .keys()
            .next()
            .expect("inserted preset group");
        let aud_score = compile_group_audition_score(&proj, target_gid).unwrap();
        let steps = (aud_score.arrangement_steps() as u64).clamp(1, 24);
        let (rep, frames) =
            render_schedule_f32(&[(0, &aud_score)], 0, steps, bank, sr).expect("render audition");
        let peak = rep.output.peak[0].max(rep.output.peak[1]);
        assert!(
            peak > 0.005 && frames.iter().all(|f| f[0].is_finite() && f[1].is_finite()),
            "auditioning {rel} must produce finite non-silent audio (peak={peak:.5})"
        );
    }

    // Also test extracting a custom `SubgraphPreset` from a live `ProjectGraph` and re-inserting it.
    let acid = load_preset(&common::presets_dir().join("synth/acid-303.json")).unwrap();
    let mut source_proj = Project::new("Extract Source");
    let ins = source_proj.graph.insert_preset(&acid).unwrap();
    let selection = ins.node_map.values().copied().collect();
    let extracted = SubgraphPreset::extract(
        &source_proj.graph,
        "Custom Acid",
        Some("Synth".into()),
        &selection,
    )
    .expect("extract SubgraphPreset");
    extracted.validate().unwrap();
    assert_eq!(extracted.name, "Custom Acid");

    let mut dst_proj = Project::new("Extract Dest");
    dst_proj.graph.insert_preset(&extracted).unwrap();
    wire_inserted_preset_to_master(&mut dst_proj);
    dst_proj.validate().unwrap();
}
