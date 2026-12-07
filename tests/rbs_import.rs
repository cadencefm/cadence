#![cfg(feature = "rbs")]
//! End-to-end integration tests for clean-room ReBirth `.rbs` (`RB40` v4.2 IFF and `1.x` SMF)
//! import into `cadence_core::graph::Project` with `SubgraphPresetCatalog` factory kit resolution,
//! synthesized fallback kits, `Section` deduplication (`VoltaPass` / `LoopBack` / `SectionDelta::Pin`),
//! `Curve` automation, and 48 kHz `cadence-engine` rendering.

mod common;
#[path = "rbs/fixture.rs"]
mod fixture;

use cadence_core::{
    assets::load_graph_samples,
    dsp::ACID_ACCENT_THRESHOLD,
    eval::walk_score,
    graph::{
        parse_project_json, serialize_project_json, EventRoute, GroupKind, GroupScope, InPort,
        NodeBody, NodeId, OutPort, PitchSpec, Project, ProjectGraph, ScoreTransition, TransformOp,
        WirePayload, VERSION,
    },
    rack::drum_midi,
    sampler::SampleLibrary,
};
use cadence_engine::audio::{render_graph_project_f32, render_graph_project_measure};
use cadence_formats::{
    import_file_with_presets, peek_import_header_bytes,
    rbs::{import_rbs_bytes_with_presets, peek_rbs_header},
    SubgraphPresetCatalog,
};
use fixture::{build_full_v42_showcase_rbs, pack_7bit_sysex, push_vlq, SyntheticRbs};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

fn load_factory_samples(project: &Project) -> cadence_core::runtime::SampleBank {
    let mut lib = SampleLibrary::from_prefixed_roots(
        &[(
            Some("factory-samples"),
            common::repo_root().join("factory-samples"),
        )],
        None,
        false,
    );
    let loaded = load_graph_samples(project, &mut lib);
    loaded
        .ensure_ready()
        .expect("factory kit samples must load cleanly");
    loaded.bank
}

fn find_kit_split(graph: &ProjectGraph, kit_name: &str) -> (NodeId, BTreeMap<u8, EventRoute>) {
    let kit = graph
        .groups()
        .values()
        .find(|g| g.name == kit_name)
        .unwrap_or_else(|| panic!("missing {kit_name} Kit group"));
    assert_eq!(kit.scope, GroupScope::Visual);
    assert_eq!(kit.kind, GroupKind::Kit);
    let split_id = kit
        .members
        .iter()
        .copied()
        .find(|&nid| matches!(graph.node(nid).map(|n| &n.body), Some(NodeBody::Split(_))))
        .unwrap_or_else(|| panic!("{kit_name} Kit group missing NodeBody::Split"));
    let mut routes = BTreeMap::new();
    for w in graph.wires().values() {
        if !w.muted && w.from == (split_id, OutPort::Out) {
            if let WirePayload::Events(route) = w.payload {
                routes.entry(route.low_midi).or_insert(route);
            }
        }
    }
    (split_id, routes)
}

fn pad_nodes_for_midi(graph: &ProjectGraph, split_id: NodeId, midi: u8) -> BTreeSet<NodeId> {
    let is_mod = |b: &NodeBody| {
        matches!(
            b,
            NodeBody::Vco(_)
                | NodeBody::Sampler(_)
                | NodeBody::Noise(_)
                | NodeBody::Env(_)
                | NodeBody::Lfo(_)
                | NodeBody::Filter(_)
                | NodeBody::Drive(_)
                | NodeBody::LoFi(_)
                | NodeBody::Resonator(_)
                | NodeBody::Vca(_)
        )
    };
    let mut comp = BTreeSet::new();
    let mut q = VecDeque::new();
    for w in graph.wires().values() {
        if !w.muted && w.from == (split_id, OutPort::Out) {
            if let WirePayload::Events(r) = w.payload {
                if r.low_midi == midi && comp.insert(w.to.0) {
                    q.push_back(w.to.0);
                }
            }
        }
    }
    while let Some(cur) = q.pop_front() {
        for w in graph.wires().values() {
            if w.muted
                || !matches!(
                    w.to.1,
                    InPort::AudioIn
                        | InPort::PitchCv
                        | InPort::TrigIn
                        | InPort::FmIn
                        | InPort::PwCv
                        | InPort::Cv
                )
            {
                continue;
            }
            if w.from.0 == cur
                && graph.node(w.to.0).is_some_and(|n| is_mod(&n.body))
                && comp.insert(w.to.0)
            {
                q.push_back(w.to.0);
            } else if w.to.0 == cur
                && graph.node(w.from.0).is_some_and(|n| is_mod(&n.body))
                && comp.insert(w.from.0)
            {
                q.push_back(w.from.0);
            }
        }
    }
    comp
}

#[test]
fn v42_iff_import_with_factory_presets_renders_48khz_unclipped_audio() {
    let dir = tempfile::tempdir().unwrap();
    let rbs_path = dir.path().join("showcase.rbs");
    let bytes = build_full_v42_showcase_rbs();
    std::fs::write(&rbs_path, &bytes).unwrap();

    let catalog = common::factory_preset_catalog();
    let imported = import_file_with_presets(&rbs_path, &catalog).expect("import v4.2 .rbs");
    assert_eq!(imported.format_id, "rbs");
    assert!(
        imported.notices.is_empty(),
        "factory preset catalog must satisfy all kit/pad lookups with zero fallback notices: {:?}",
        imported.notices
    );

    let project = &imported.project;
    assert_eq!(project.version, VERSION);
    assert_eq!(project.meta.title, "ReBirth 42 Showcase");
    assert!((project.meta.bpm - 134.0).abs() < 1e-6);
    project.validate().expect("imported graph project valid");

    // 2 TB-303 `GroupScope::Poly` mono legato acid rigs + 2 `Split` + `GroupKind::Kit` drum rigs (`TR-808`, `TR-909`).
    for tb_name in ["TB-303 A", "TB-303 B"] {
        let grp = project
            .graph
            .groups()
            .values()
            .find(|g| g.name == tb_name)
            .unwrap_or_else(|| panic!("missing {tb_name} Poly group"));
        assert!(matches!(
            grp.scope,
            GroupScope::Poly {
                voices: 1,
                legato: true,
                ..
            }
        ));
        assert!(
            !grp.macro_pins.is_empty(),
            "{tb_name} must expose macro_pins"
        );
    }

    for (kit_name, sample_prefix) in [
        ("TR-808", "factory-samples/tr-808/"),
        ("TR-909", "factory-samples/tr-909/"),
    ] {
        let kit = project
            .graph
            .groups()
            .values()
            .find(|g| g.name == kit_name)
            .unwrap_or_else(|| panic!("missing {kit_name} Kit group"));
        let (_, routes) = find_kit_split(&project.graph, kit_name);
        assert!(routes.len() >= 11, "{kit_name} expected >= 11 drum routes");
        for midi in [drum_midi::CH, drum_midi::OH] {
            let hat_route = routes.get(&midi).expect("hat route present");
            assert_eq!(
                hat_route.choke_group,
                Some(1),
                "{kit_name} hat route MIDI {midi} must carry choke_group=Some(1)"
            );
        }
        let has_factory_sampler = kit.members.iter().any(|&nid| {
            matches!(
                project.graph.node(nid).map(|n| &n.body),
                Some(NodeBody::Sampler(smp))
                    if smp.path.as_deref().is_some_and(|p| p.starts_with(sample_prefix))
            )
        });
        assert!(
            has_factory_sampler,
            "{kit_name} must instantiate Sampler pads from presets/kits/"
        );
    }

    // Console buses & FX (`Synths`, `Drums`, `Echo`, `Master`, `PCF`, `Dist`, `Master Comp`).
    for bus_name in ["Synths", "Drums", "Echo", "Master"] {
        assert!(
            project
                .graph
                .nodes()
                .values()
                .any(|n| n.name == bus_name && matches!(n.body, NodeBody::Bus(_))),
            "missing console bus {bus_name}"
        );
    }
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "303A PCF" && matches!(n.body, NodeBody::Filter(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "303A Dist" && matches!(n.body, NodeBody::Drive(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "Master Comp" && matches!(n.body, NodeBody::Compressor(_))));

    // JSON persistence roundtrip + 48 kHz production render hygiene.
    let json = serialize_project_json(project).unwrap();
    assert_eq!(parse_project_json(&json).unwrap(), *project);

    let bank = load_factory_samples(project);
    let report = render_graph_project_measure(project, bank, 48_000).expect("render 48 kHz");
    assert!(report.frames > 0);
    assert_eq!(report.output.full_scale_samples, 0);
    for ch in 0..2 {
        assert!(report.output.peak[ch].is_finite() && report.output.rms[ch].is_finite());
        assert!(report.output.peak[ch] > 0.05 && report.output.peak[ch] < 1.0);
        assert!(report.output.rms[ch] > 0.005);
    }
    assert!(report.channels.iter().all(|c| !c.clipped));
}

#[test]
fn empty_preset_catalog_synthesizes_fallback_kits_with_notices_and_renders_48khz() {
    let dir = tempfile::tempdir().unwrap();
    let rbs_path = dir.path().join("fallback.rbs");
    std::fs::write(&rbs_path, build_full_v42_showcase_rbs()).unwrap();

    let imported =
        import_file_with_presets(&rbs_path, &SubgraphPresetCatalog::empty()).expect("fallback");
    assert!(
        imported.notices.iter().any(|n| n.contains("tr-808")),
        "empty catalog must report synthesized tr-808 notice: {:?}",
        imported.notices
    );
    assert!(
        imported.notices.iter().any(|n| n.contains("tr-909")),
        "empty catalog must report synthesized tr-909 notice: {:?}",
        imported.notices
    );

    let project = &imported.project;
    project
        .validate()
        .expect("synthesized fallback project valid");
    let sampler_count = project
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Sampler(_)))
        .count();
    assert_eq!(
        sampler_count, 0,
        "synthesized fallback kits must not require external Sampler WAVs"
    );

    let report =
        render_graph_project_measure(project, Vec::new(), 48_000).expect("render fallback 48 kHz");
    assert_eq!(report.output.full_scale_samples, 0);
    assert!(report.output.peak[0] > 0.05 && report.output.peak[1] > 0.05);
    assert!(report.channels.iter().all(|c| !c.clipped));
}

#[test]
fn tb303_slides_accents_shared_transpose_chains_volta_and_loopback_edges() {
    // 20-bar Song Mode in A-B-A-C-C form (4 bars each) with `loop_start_bar = 16` (`loop_on = true`):
    // - Bars 0..4 (A): 303#1 pat 0 (with accent, slide -> note, slide -> rest tie, down-octave) + 808 BD
    // - Bars 4..8 (B): 808 muted, 303#1 pat 1 (exact +5 semitone transposition of pat 0!)
    // - Bars 8..12 (A): exact return to A -> deduplicated Section A with `VoltaPass { pass: 1 }` -> B & `VoltaPass { pass: 2 }` -> C!
    // - Bars 12..16 (C) & Bars 16..20 (C, pinned by `loop_start_bar = 16`): contiguous repeat of Section C -> `LoopBack { repeats: 1 }`!
    let mut rbs = SyntheticRbs::new(20);
    rbs.loop_on = true;
    rbs.loop_start_bar = 16;
    rbs.shuffle = 36;
    rbs.t808[0] = 1;

    for (pat, offset) in [(0usize, 0u8), (1, 5)] {
        rbs.set_303_pat_shuffle(0, pat, true);
        rbs.set_303_pat_step(0, pat, 0, offset, 0x02); // Accent (vel = 1.0 > ACID_ACCENT_THRESHOLD)
        rbs.set_303_pat_step(0, pat, 1, offset + 3, 0x01); // Slide -> Note
        rbs.set_303_pat_step(0, pat, 2, offset + 7, 0x01); // Slide -> Rest (2-step tie)
        rbs.set_303_pat_step(0, pat, 8, offset + 4, 0x08); // Down-octave E1 / A1
    }
    for s in [0, 4, 8, 12] {
        rbs.set_808_pat_step(0, s, 1, 1);
    }

    rbs.tracks[1] = vec![(0, 0, 1), (0, 1, 0), (128, 1, 1), (256, 1, 0), (384, 0, 0)];
    rbs.tracks[3] = vec![(0, 0, 1), (0, 1, 0), (128, 0, 0), (256, 0, 1)];

    let bytes = rbs.build("ABAC Volta Loop");
    let (project, _) =
        import_rbs_bytes_with_presets(&bytes, "ABAC", &common::factory_preset_catalog()).unwrap();
    project.validate().unwrap();

    // Verify `VoltaPass` on reused start section A and `LoopBack` from final section C -> B!
    let start_id = project.start_section;
    let mut volta_passes: Vec<u8> = project
        .graph
        .wires()
        .values()
        .filter_map(|w| match (w.from, w.payload) {
            ((src, OutPort::Out), WirePayload::Score(edge)) if src == start_id => {
                match edge.transition {
                    ScoreTransition::VoltaPass { pass } => Some(pass),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    volta_passes.sort_unstable();
    assert_eq!(
        volta_passes,
        vec![1, 2],
        "Section A must emit VoltaPass 1 & 2"
    );

    let has_loopback = project.graph.wires().values().any(|w| {
        matches!(
            w.payload,
            WirePayload::Score(edge) if matches!(edge.transition, ScoreTransition::LoopBack { .. })
        )
    });
    assert!(
        has_loopback,
        "loop_start_bar > 0 must emit a ScoreTransition::LoopBack edge"
    );

    // Verify 303#1 shares ONE `Notes` base pattern + `TransformOp::Transpose` pinned via `SectionDelta::Pin`.
    let notes_spec = project
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Notes(ns) if n.name.contains("303") && !ns.events.is_empty() => Some(ns),
            _ => None,
        })
        .expect("303 Notes motif");
    let ev0 = notes_spec
        .events
        .iter()
        .find(|e| e.step_index() == 0)
        .unwrap();
    let ev1 = notes_spec
        .events
        .iter()
        .find(|e| e.step_index() == 1)
        .unwrap();
    let ev2 = notes_spec
        .events
        .iter()
        .find(|e| e.step_index() == 2)
        .unwrap();
    assert!(f64::from(ev0.velocity) > ACID_ACCENT_THRESHOLD);
    assert!(ev1.slide && ev1.gate_steps() > 1.5);
    assert!(ev2.slide && ev2.gate_steps() > 1.6);
    if let PitchSpec::Degree { .. } = ev0.primary_pitch() {
    } else {
        panic!("expected scale-degree PitchSpec on TB-303 motif");
    }

    let has_transpose = project
        .graph
        .nodes()
        .values()
        .any(|n| matches!(n.body, NodeBody::Transform(TransformOp::Transpose { .. })));
    assert!(
        has_transpose,
        "transposed 303 pattern must share Transpose node"
    );

    let res_a = project.resolve_section(start_id).unwrap();
    assert!(
        res_a.pins.values().any(|&v| (v - 0.5).abs() < 1e-4),
        "Section A must pin shared Transpose to 0 semitones (norm=0.5)"
    );
    let sec_b = project
        .graph
        .nodes()
        .values()
        .find(|n| {
            n.id != start_id && matches!(n.body, NodeBody::Section(_)) && n.name.contains("Break")
        })
        .expect("Section B");
    let res_b = project.resolve_section(sec_b.id).unwrap();
    assert!(
        res_b.pins.values().any(|&v| v > 0.54),
        "Section B must pin shared Transpose to +5 semitones via SectionDelta::Pin"
    );

    let tl = walk_score(&project).expect("walk ABAC score");
    assert!(tl.total_steps >= 16 * 16);

    let bank = load_factory_samples(&project);
    let (rep, frames) = render_graph_project_f32(&project, bank, 24_000).unwrap();
    assert!(rep.output.peak[0] > 0.05 && rep.channels.iter().all(|c| !c.clipped));
    assert!(common::stereo_rms(&frames, 0, 20_000) > 0.005);
}

#[test]
fn tr808_dynamic_selectors_velocity_accents_choke_groups_and_tr909_flams() {
    let mut rbs = SyntheticRbs::new(2);
    rbs.bpm_millis = 120_000; // 1 step = 0.125 s = 6_000 frames at 48 kHz
    rbs.mixr[0] = 108; // Clean headroom when accented BD + LT stack on step 0
    rbs.t808[0] = 1;
    rbs.t808[2] = 120; // Strong 808 global accent
    rbs.t808[11] = 1; // LT/LC selector starts DN (`1` = LT)
    rbs.t808[22] = 0; // CP/MA selector stays UP (`0` = Alt MA)

    // Pattern 0:
    // - step 0: accented BD (`col 0 = 1, col 1 = 1`) + LT/LC (`col 3 = 1`)
    // - step 4: unaccented BD (`col 0 = 0, col 1 = 1`) + CP/MA (`col 7 = 1`)
    // - step 8: OH (`col 10 = 1`), immediately choked at step 9 by CH (`col 11 = 1`)!
    rbs.set_808_pat_step(0, 0, 0, 1);
    rbs.set_808_pat_step(0, 0, 1, 1);
    rbs.set_808_pat_step(0, 0, 3, 1);
    rbs.set_808_pat_step(0, 4, 1, 1);
    rbs.set_808_pat_step(0, 4, 7, 1);
    rbs.set_808_pat_step(0, 8, 10, 1);
    rbs.set_808_pat_step(0, 9, 11, 1);

    // Switch LT/LC selector (`ctrl 11`) to UP (`0` = LC) at bar 2 (`pos = 32`)!
    rbs.tracks[3] = vec![(0, 0, 1), (0, 1, 0), (0, 11, 1), (32, 11, 0)];

    // TR-909: Flam (`val = 3`) on Snare (`col 2`) at step 12!
    rbs.t909[0] = 1;
    rbs.t909[29] = 80; // flam interval
    rbs.set_909_pat_step(0, 12, 2, 3);
    rbs.tracks[4] = vec![(0, 0, 1), (0, 1, 0)];

    let bytes = rbs.build("808 & 909 Articulations");
    let (project, summary) =
        import_rbs_bytes_with_presets(&bytes, "Drums", &common::factory_preset_catalog()).unwrap();
    assert!(summary.notices.is_empty());
    project.validate().unwrap();

    // Verify dynamic alt LC (`drum_midi::LC`) and static alt MA (retargeted to `drum_midi::CP`) pads exist on TR-808 Split.
    let (split_808, routes_808) = find_kit_split(&project.graph, "TR-808");
    assert!(
        routes_808.contains_key(&drum_midi::LT) && routes_808.contains_key(&drum_midi::LC),
        "TR-808 Split must include both LT and dynamic LC routes"
    );
    let cp_slot_nodes = pad_nodes_for_midi(&project.graph, split_808, drum_midi::CP);
    let cp_slot_is_ma = cp_slot_nodes.iter().any(|&nid| {
        let Some(node) = project.graph.node(nid) else {
            return false;
        };
        node.name.contains("MA")
            || node.name.contains("Maracas")
            || matches!(
                &node.body,
                NodeBody::Sampler(s) if s.path.as_deref().is_some_and(|p| p.contains("ma.wav"))
            )
    });
    assert!(
        cp_slot_is_ma,
        "TR-808 AltOnly CP/MA selector must map MA voice onto CP MIDI slot"
    );

    // Verify 909 flam emitted a sub-step (`micro_percent != 0`) grace/flam hit alongside step 12 SD.
    let has_909_flam = project.graph.nodes().values().any(|n| match &n.body {
        NodeBody::Notes(ns) if n.name.contains("909") => {
            ns.events.iter().any(|e| e.micro_percent() != 0) && ns.events.len() >= 2
        }
        _ => false,
    });
    assert!(
        has_909_flam,
        "TR-909 flam must emit sub-step micro-offset NoteSpan"
    );

    // Verify 808 accented step 0 BD has strictly higher velocity than unaccented step 4 BD.
    let bd_vels: Vec<(u16, f32)> = project
        .graph
        .nodes()
        .values()
        .filter_map(|n| match &n.body {
            NodeBody::Notes(ns) if n.name.contains("808") => Some(&ns.events),
            _ => None,
        })
        .flatten()
        .filter(|e| e.primary_pitch() == PitchSpec::Midi(drum_midi::BD))
        .map(|e| (e.step_index() % 16, e.velocity))
        .collect();
    let vel_acc = bd_vels
        .iter()
        .find(|(s, _)| *s == 0)
        .map(|(_, v)| *v)
        .expect("step 0 accented BD");
    let vel_norm = bd_vels
        .iter()
        .find(|(s, _)| *s == 4)
        .map(|(_, v)| *v)
        .expect("step 4 normal BD");
    assert!(
        vel_acc > vel_norm + 0.1,
        "808 global accent must boost step 0 BD velocity above step 4 ({vel_acc:.3} vs {vel_norm:.3})"
    );

    let bank = load_factory_samples(&project);
    let (rep, frames) = render_graph_project_f32(&project, bank, 48_000).unwrap();
    assert_eq!(rep.output.full_scale_samples, 0);
    assert!(rep.channels.iter().all(|c| !c.clipped));

    let spf = 6_000_usize;
    let rms_acc_bd = common::stereo_rms(&frames, 0, 2 * spf);
    let rms_norm_bd = common::stereo_rms(&frames, 4 * spf, 6 * spf);
    assert!(
        rms_acc_bd > rms_norm_bd * 1.05,
        "accented 808 step 0 must render hotter than unaccented step 4 ({rms_acc_bd:.4} vs {rms_norm_bd:.4})"
    );
    // Open hat at step 8 is choked by CH at step 9 -> step 11 (before 909 flam at step 12) decays tightly.
    let rms_oh_onset = common::stereo_rms(&frames, 8 * spf, 9 * spf);
    let rms_post_choke = common::stereo_rms(&frames, 10 * spf + 3_000, 11 * spf + 5_000);
    assert!(
        rms_oh_onset > 0.01 && rms_post_choke < rms_oh_onset * 0.25,
        "808 CH at step 9 must choke OH tail (onset={rms_oh_onset:.4}, post={rms_post_choke:.4})"
    );
}

#[test]
fn pcf_echo_send_pan_dist_and_automation_curves_drive_48khz_audio() {
    let mut rbs = SyntheticRbs::new(4);
    rbs.bpm_millis = 120_000;
    rbs.loop_on = false;
    rbs.mixr[2] = 1; // PCF on 303#1
    rbs.mixr[16 + 3] = 115; // Strong Echo send on 303#1
    rbs.mixr[16 + 4] = 1; // Dist on 303#1
    rbs.dely = [1, 4, 1, 80, 0, 0, 0, 0]; // 4-step Echo delay, high feedback, panned hard Left initially
    rbs.pcf = [1, 60, 80, 75, 4, 75, 0, 0, 0, 0, 0, 0];
    rbs.dist = [1, 85, 30, 0, 0, 0, 0, 0];

    // Play 303#1 across all 4 bars so channel level, channel pan, cutoff, and PCF automations shape 48 kHz audio.
    for s in (0..16).step_by(2) {
        rbs.set_303_pat_step(0, 0, s, 5, 0x02);
    }

    // Track 0 (MIXR): 303#1 enable (`ctrl 5`), level (`ctrl 6`) fades in `25 -> 115`,
    // channel pan (`ctrl 7`) sweeps Left (`0`) -> Right (`127`), Echo send (`ctrl 8`) automates `75 -> 120`,
    // and Dist (`ctrl 9`) stays active!
    rbs.tracks[0] = vec![
        (0, 2, 1),
        (0, 5, 1),
        (0, 6, 25),
        (32, 6, 115),
        (0, 7, 0),
        (64, 7, 127),
        (0, 8, 75),
        (32, 8, 120),
        (0, 9, 1),
    ];
    // Track 1 (303#1): pat 0 active across song, Cutoff (`ctrl 3`) sweeps `25 -> 115`!
    rbs.tracks[1] = vec![(0, 0, 1), (0, 1, 0), (0, 3, 25), (32, 3, 115)];
    // Track 5 (DELAY): Echo pan (`ctrl 4`) sweeps Left (`0`) -> Right (`127`)!
    rbs.tracks[5] = vec![(0, 0, 1), (0, 4, 0), (64, 4, 127)];
    rbs.tracks[6] = vec![(0, 0, 1), (0, 1, 85)];
    rbs.tracks[7] = vec![(0, 0, 1), (0, 1, 55), (32, 1, 105), (0, 6, 0), (32, 6, 1)];

    let bytes = rbs.build("FX & Automation Curves");
    let (project, _) =
        import_rbs_bytes_with_presets(&bytes, "FX", &SubgraphPresetCatalog::empty()).unwrap();
    project.validate().unwrap();

    // Verify `Curve` nodes modulate both `InPort::Param` and `InPort::WireParam` (Echo Send & PCF Groove),
    // and verify `Echo` Bus + `Echo Delay` + `Send` SmartWire exist on the graph.
    let curve_count = project
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Curve(_)))
        .count();
    assert!(
        curve_count >= 5,
        "expected >= 5 automation/groove Curve nodes, got {curve_count}"
    );
    let has_wire_param_mod = project
        .graph
        .wires()
        .values()
        .any(|w| matches!(w.to.1, InPort::WireParam { .. }));
    assert!(
        has_wire_param_mod,
        "Echo Send / PCF Groove automation must target InPort::WireParam"
    );
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "Echo Delay" && matches!(n.body, NodeBody::Delay(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "Echo" && matches!(n.body, NodeBody::Bus(_))));

    let (rep, frames) = render_graph_project_f32(&project, Vec::new(), 48_000).unwrap();
    assert_eq!(rep.output.full_scale_samples, 0);
    assert!(rep.channels.iter().all(|c| !c.clipped));

    let bar_frames = 16 * 6_000_usize; // 96_000 frames/bar at 120 BPM, 48 kHz
    let rms_bar1 = common::stereo_rms(&frames, 0, bar_frames);
    let rms_bar2 = common::stereo_rms(&frames, bar_frames, 2 * bar_frames);
    assert!(
        rms_bar2 > rms_bar1 * 1.8,
        "channel level + cutoff automation must make bar 2 louder than bar 1 ({rms_bar2:.4} vs {rms_bar1:.4})"
    );
    let bar1_left = common::channel_rms(&frames, 0, 0, bar_frames);
    let bar1_right = common::channel_rms(&frames, 1, 0, bar_frames);
    let bar3_left = common::channel_rms(&frames, 0, 2 * bar_frames + 6_000, 3 * bar_frames);
    let bar3_right = common::channel_rms(&frames, 1, 2 * bar_frames + 6_000, 3 * bar_frames);
    assert!(
        bar1_left > bar1_right * 2.0 && bar3_right > bar3_left * 2.0,
        "channel Pan Curve sweep must steer audio from Left on bar 1 (L={bar1_left:.4}, R={bar1_right:.4}) to Right on bar 3 (L={bar3_left:.4}, R={bar3_right:.4})"
    );
}

#[test]
fn v1x_smf_tin_y_song_imports_three_device_vintage_rig_and_renders_48khz() {
    let mut raw = Box::new([0u8; 0x4000]);
    raw[0..4].copy_from_slice(&[0xBC, 0x03, 0x01, 0x00]);
    raw[5..9].copy_from_slice(b"TinY");
    raw[9] = 110; // master level
    raw[10..14].copy_from_slice(&0u32.to_be_bytes());
    raw[14..18].copy_from_slice(&2u32.to_be_bytes()); // 2 bars
    raw[0x12] = 1; // song mode
    raw[0x2A..0x2E].copy_from_slice(&132_000u32.to_be_bytes());
    raw[0x2E] = 1; // loop on
    raw[0x2F] = 0x83; // delay: 3 steps, 16ths
    raw[0x33] = 70; // delay feedback
    raw[0x34] = 64; // delay pan
    raw[0x35] = 1; // delay on
    raw[0x36] = 60; // dist amount
    raw[0x37] = 0; // dist on 303#1
    raw[0x38] = 1; // dist enabled
    raw[0x39] = 64; // pcf freq
    raw[0x3A] = 60; // pcf res
    raw[0x3B] = 60; // pcf amount
    raw[0x3C] = 4; // pcf wave
    raw[0x3D] = 70; // pcf decay
    raw[0x3E] = 1; // pcf low-pass mode
    raw[0x3F] = 1; // pcf enabled
    raw[0x40] = 0; // pcf on 303#1
    raw[0x3160..0x3160 + 13].copy_from_slice(b"Classic 1.5\0\0");

    // Enable 303#1 + pattern 0 (channel level 100, center pan 64).
    raw[0x100 + 0x17] = 1;
    raw[0x100 + 2] = 100;
    raw[0x100 + 3] = 64;
    raw[0x100 + 5] = 0;
    raw[0x100 + 7] = 0xFF;
    raw[352 + 16..352 + 23].copy_from_slice(&[64, 50, 95, 80, 90, 90, 0]);
    for s in 0..16 {
        let so = 352 + 30 + s * 4;
        raw[so] = (s % 12) as u8;
        raw[so + 2] = if s % 4 == 0 { 0x02 } else { 0x00 };
        raw[so + 3] = u8::from(s % 2 == 0);
    }

    // Enable 808 + BD on downbeats (channel level 100, center pan 64).
    raw[0x140 + 0x17] = 1;
    raw[0x140 + 2] = 100;
    raw[0x140 + 3] = 64;
    raw[0x140 + 5] = 0;
    raw[0x140 + 7] = 0xFF;
    raw[8544 + 16..8544 + 21].copy_from_slice(&[80, 110, 64, 64, 100]);
    raw[8544 + 48 + 4] = 0b01_00_00_00;
    raw[8544 + 48 + 4 + 4 * 6] = 0b01_00_00_00;

    let smf_chunk = |tag: &[u8; 4], payload: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(tag);
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
        out
    };
    let sysex_payload = pack_7bit_sysex(&raw);
    let mthd = smf_chunk(b"MThd", &[0, 1, 0, 6, 0, 96]);
    let mut trk1 = vec![0x00, 0xF0];
    push_vlq(&mut trk1, sysex_payload.len() as u32);
    trk1.extend_from_slice(&sysex_payload);
    trk1.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    let trk2 = vec![0x00, 0xB0, 17, 30, 16, 17, 110, 0x00, 0xFF, 0x2F, 0x00];
    let empty_trk = vec![0x00, 0xFF, 0x2F, 0x00];
    let trk5 = vec![0x00, 0xB0, 7, 115, 16, 7, 85, 0x00, 0xFF, 0x2F, 0x00];

    let mut smf = Vec::new();
    smf.extend_from_slice(&mthd);
    smf.extend_from_slice(&smf_chunk(b"MTrk", &empty_trk));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &trk1));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &trk2));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &empty_trk));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &empty_trk));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &trk5));

    let dir = tempfile::tempdir().unwrap();
    let smf_path = dir.path().join("classic_15.rbs");
    std::fs::write(&smf_path, &smf).unwrap();

    let header = peek_rbs_header(&smf_path).expect("peek 1.x SMF header");
    assert_eq!(header.title, "Classic 1.5");
    assert_eq!(header.bars, 2);
    assert!((header.bpm - 132.0).abs() < 1e-6);
    let header_line = peek_import_header_bytes("rbs", &smf, "fb").unwrap();
    assert!(header_line.contains("Classic 1.5") && header_line.contains("132.0 BPM"));

    let imported =
        import_file_with_presets(&smf_path, &common::factory_preset_catalog()).expect("import 1.x");
    let project = &imported.project;
    project.validate().unwrap();

    // ReBirth 1.x has 3 devices: `TB-303 A`, `TB-303 B`, `TR-808` (zero `TR-909` group).
    assert!(project
        .graph
        .groups()
        .values()
        .any(|g| g.name == "TB-303 A"));
    assert!(project.graph.groups().values().any(|g| g.name == "TR-808"));
    assert!(
        !project.graph.groups().values().any(|g| g.name == "TR-909"),
        "ReBirth 1.x SMF must not spawn a ghost TR-909 group"
    );
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name.contains("303A Cutoff") && matches!(n.body, NodeBody::Curve(_))));

    let bank = load_factory_samples(project);
    let report = render_graph_project_measure(project, bank, 48_000).expect("render 1.x 48 kHz");
    assert_eq!(report.output.full_scale_samples, 0);
    assert!(report.output.peak[0] > 0.05 && report.output.peak[1] > 0.05);
    assert!(report.channels.iter().all(|c| !c.clipped));
}
