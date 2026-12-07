//! Tests for `TB-303` `Poly` sub-graphs (vintage decay, slides, ties, accents, macro pins),
//! `TR-808`/`TR-909` `Kit` sub-graphs (`SubgraphPresetCatalog`, sampler vs synth calibration,
//! 909 flams, 808 voice switches, multi-VCO tune fan-out, hat choke group), and Mixer/FX.

use super::super::calibration::{rbs_delay_steps, RBS_303_ACCENT_VEL, RBS_303_NORMAL_VEL};
use super::super::controls::{TR808_SELECTOR_SPECS, TRACK_808, TRACK_909};
use super::*;
use crate::presets::SubgraphPresetCatalog;
use cadence_core::dsp::ACID_ACCENT_THRESHOLD;
use cadence_core::graph::{
    BusSpec, CombineMode, CurveDomain, EventRoute, GroupKind, GroupScope, InPort, NodeBody, NodeId,
    OutPort, PitchSpec, ProjectGraph, SplitSpec, SubgraphPreset, WirePayload,
};
use cadence_core::rack::{drum_midi, SamplerModule};
use std::collections::{BTreeSet, VecDeque};

#[test]
fn tb303_poly_subgraph_preserves_vintage_decay_accent_threshold_slides_and_macro_pins() {
    assert!(f64::from(RBS_303_NORMAL_VEL) < ACID_ACCENT_THRESHOLD);
    assert!((RBS_303_ACCENT_VEL - 1.0).abs() < 1e-6);

    let mut song = RbsSong {
        song_mode: false,
        loop_on: false,
        ..RbsSong::default()
    };
    // Step 0: accented C2; Step 1: slid D#2 -> Note; Step 2: slid G2 -> Rest (2-step tie!); Step 3: Rest;
    // Step 15: slid B1 (`note=11, down=true`!) -> Stop (since `loop_on = false`)!
    let pat = &mut song.tb303[0].patterns[0];
    pat.steps[0] = Tb303Step {
        note: 0,
        accent: true,
        rest: false,
        ..Default::default()
    };
    pat.steps[1] = Tb303Step {
        note: 3,
        slide: true,
        rest: false,
        ..Default::default()
    };
    pat.steps[2] = Tb303Step {
        note: 7,
        slide: true,
        rest: false,
        ..Default::default()
    };
    pat.steps[15] = Tb303Step {
        note: 11,
        down: true,
        slide: true,
        rest: false,
        ..Default::default()
    };

    let (modern_proj, _) = song
        .to_cadence_project_with_presets("Modern", &SubgraphPresetCatalog::empty())
        .unwrap();
    song.song_mode = true;
    song.vintage = true;
    let (vintage_proj, _) = song
        .to_cadence_project_with_presets("Vintage", &SubgraphPresetCatalog::empty())
        .unwrap();

    let find_303a_decay = |p: &cadence_core::graph::Project| -> f32 {
        let gid = p
            .graph
            .groups()
            .values()
            .find(|g| g.name == "TB-303 A")
            .unwrap()
            .id;
        let grp = p.graph.group(gid).unwrap();
        assert_eq!(
            grp.scope,
            GroupScope::Poly {
                voices: 1,
                legato: true,
                glide_ms: 60.0
            }
        );
        assert_eq!(grp.macro_pins.len(), 6);
        let (_, _, env_nid, _) = grp
            .macro_pins
            .iter()
            .find(|(_, lbl, _, _)| lbl == "Decay")
            .unwrap();
        match &p.graph.node(*env_nid).unwrap().body {
            NodeBody::Env(env) => env.decay_ms,
            other => panic!("expected Env, got {other:?}"),
        }
    };
    let modern_decay = find_303a_decay(&modern_proj);
    let vintage_decay = find_303a_decay(&vintage_proj);
    assert!(
        (vintage_decay - modern_decay * 0.72).abs() < 1.0,
        "vintage={vintage_decay}, modern={modern_decay}"
    );

    // Pattern Mode (`modern_proj`) keeps a compact 1-bar looping pattern where step 15 wraps into step 0 (`1.52`).
    let loop_notes = modern_proj
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Notes(ns) if !ns.events.is_empty() => Some(ns),
            _ => None,
        })
        .unwrap();
    assert_eq!(loop_notes.length_bars, 1);
    let wrap_last = loop_notes
        .events
        .iter()
        .find(|e| e.step_index() == 15)
        .unwrap();
    assert!(wrap_last.slide && (wrap_last.gate_steps() - 1.52).abs() < 0.005);

    // Non-looped Song Mode (`vintage_proj`) renders a 4-bar span where step 1 -> Note (1.52),
    // step 2 -> Rest tie (1.65), and final step 63 -> Stop (1.05), with `B + down` resolving to MIDI 35!
    let notes = vintage_proj
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Notes(ns) if ns.length_bars == 4 && !ns.events.is_empty() => Some(ns),
            _ => None,
        })
        .unwrap();
    let e0 = notes.events.iter().find(|e| e.step_index() == 0).unwrap();
    let e1 = notes.events.iter().find(|e| e.step_index() == 1).unwrap();
    let e2 = notes.events.iter().find(|e| e.step_index() == 2).unwrap();
    let elast = notes.events.iter().find(|e| e.step_index() == 63).unwrap();
    assert!((e0.velocity - 1.0).abs() < 1e-5);
    assert!(e1.slide && (e1.gate_steps() - 1.52).abs() < 0.005);
    assert!(e2.slide && (e2.gate_steps() - 1.65).abs() < 0.005);
    assert!(elast.slide && (elast.gate_steps() - 1.05).abs() < 0.005);
    if let PitchSpec::Degree {
        degree,
        accidental,
        octave,
        ..
    } = elast.primary_pitch()
    {
        assert_eq!(
            vintage_proj
                .meta
                .scale
                .degree_to_midi(i16::from(degree), accidental, octave),
            35
        );
    } else {
        panic!("expected PitchSpec::Degree on 303");
    }
}

fn build_sampler_kit_preset(name: &str) -> SubgraphPreset {
    let mut g = ProjectGraph::new();
    let split = g
        .insert_node(
            format!("{name} Split"),
            NodeBody::Split(SplitSpec::default()),
        )
        .unwrap();
    let bus = g
        .insert_node(format!("{name} Bus"), NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let pads = [
        (drum_midi::BD, "BD"),
        (drum_midi::SD, "SD"),
        (drum_midi::LT, "LT"),
        (drum_midi::MT, "MT"),
        (drum_midi::HT, "HT"),
        (drum_midi::RS, "RS"),
        (drum_midi::CP, "CP"),
        (drum_midi::CB_OR_CR, "CB"),
        (drum_midi::CY_OR_RD, "CY"),
        (drum_midi::OH, "OH"),
        (drum_midi::CH, "CH"),
    ];
    let mut members = BTreeSet::from([split, bus]);
    for (midi, lbl) in pads {
        let smp = g
            .insert_node(
                format!("{lbl} Sample"),
                NodeBody::Sampler(SamplerModule {
                    path: Some(format!("factory-samples/synth-test/{lbl}.wav")),
                    root_midi: midi,
                    ..SamplerModule::default()
                }),
            )
            .unwrap();
        g.connect_wire(
            (split, OutPort::Out),
            (smp, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(midi)),
        )
        .unwrap();
        g.connect_wire(
            (smp, OutPort::Out),
            (bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
        members.insert(smp);
    }
    let gid = g
        .create_group(name, GroupScope::Visual, members.clone())
        .unwrap();
    g.group_mut(gid).unwrap().kind = GroupKind::Kit;
    let mut preset = SubgraphPreset::extract(&g, name, Some("Kit".into()), &members).unwrap();
    preset.entry_port = Some((split, InPort::Events));
    preset.exit_port = Some((bus, OutPort::Out));
    preset
}

fn pad_nodes_for_midi(graph: &ProjectGraph, split_id: NodeId, midi: u8) -> BTreeSet<NodeId> {
    let starts: Vec<NodeId> = graph
        .wires()
        .values()
        .filter_map(|w| match w.payload {
            WirePayload::Events(r)
                if !w.muted && w.from == (split_id, OutPort::Out) && r.low_midi == midi =>
            {
                Some(w.to.0)
            }
            _ => None,
        })
        .collect();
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
    for s in starts {
        if comp.insert(s) {
            q.push_back(s);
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
fn kit_presets_sample_decay_threshold_909_flams_808_selectors_and_multi_vco_tune_fanout() {
    let mut song = RbsSong {
        bpm_millis: 125_000,
        loop_end_bar: 4,
        ..RbsSong::default()
    };
    // 808: LT selector (`ctrl 11`) switches mid-song at bar 2 (`pos = 64`): DN (`1` = LT) -> UP (`0` = LC)!
    // RS selector (`ctrl 19`) stays `0` (`AltOnly` -> CL)!
    song.tr808.params[11] = 1;
    song.tr808.params[19] = 0;
    song.tr808.params[5] = 115; // High BD decay (>= 0.72 norm -> must NOT double-envelope sample!)
    song.tr808.params[27] = 30; // Short OH decay (< 0.72 norm -> splices OneShot Env on sample!)
    song.tr808.patterns[0].steps[0][3] = 1; // LT/LC col
    song.tr808.patterns[0].steps[4][6] = 1; // RS/CL col
    song.tracks[TRACK_808].push(TrackEvent {
        pos: 64,
        ctrl: TR808_SELECTOR_SPECS[0].ctrl,
        value: 0,
    });
    // Automate LT/LC Tune (`ctrl 10`) across both primary LT and dynamic alt LC!
    song.tracks[TRACK_808].push(TrackEvent {
        pos: 0,
        ctrl: 10,
        value: 20,
    });
    song.tracks[TRACK_808].push(TrackEvent {
        pos: 64,
        ctrl: 10,
        value: 110,
    });

    // 909: Flam on SD (`val = 3`) + automate 909 SD Tune (`ctrl 8`) across dual-VCO synthesized snare!
    song.tr909.params[0] = 1;
    song.tr909.params[29] = 80; // flam interval
    song.tr909.patterns[0].steps[0][0] = 1; // global accent
    song.tr909.patterns[0].steps[0][2] = 3; // SD flam!
    song.tracks[TRACK_909].push(TrackEvent {
        pos: 0,
        ctrl: 8,
        value: 20,
    });
    song.tracks[TRACK_909].push(TrackEvent {
        pos: 64,
        ctrl: 8,
        value: 115,
    });

    // Supply a Sampler-backed `tr-808` preset while leaving `tr-909` to use synthesized fallback!
    let catalog =
        SubgraphPresetCatalog::from_presets([("tr-808", build_sampler_kit_preset("TR-808"))])
            .unwrap();
    let (proj, notices) = song
        .to_cadence_project_with_presets("Kit Hybrid", &catalog)
        .unwrap();
    assert!(proj.validate().is_ok());
    assert!(!notices.iter().any(|n| n.contains("'tr-808' missing")));
    assert!(notices.iter().any(|n| n.contains("'tr-909' missing")));

    // 1. Hat choke group == Some(1) on both CH and OH in both `Split` + `GroupKind::Kit` rigs!
    let mut kit_groups_checked = 0usize;
    for grp in proj.graph.groups().values() {
        if grp.kind == GroupKind::Kit {
            assert_eq!(grp.scope, GroupScope::Visual);
            let split_id = grp
                .members
                .iter()
                .copied()
                .find(|&nid| {
                    matches!(
                        proj.graph.node(nid).map(|n| &n.body),
                        Some(NodeBody::Split(_))
                    )
                })
                .expect("kit group must contain Split node");
            for midi in [drum_midi::CH, drum_midi::OH] {
                let route = proj
                    .graph
                    .wires()
                    .values()
                    .find_map(|w| match w.payload {
                        WirePayload::Events(r)
                            if w.from == (split_id, OutPort::Out) && r.low_midi == midi =>
                        {
                            Some(r)
                        }
                        _ => None,
                    })
                    .expect("hat route present on Split");
                assert_eq!(route.choke_group, Some(1));
            }
            kit_groups_checked += 1;
        }
    }
    assert_eq!(kit_groups_checked, 2);

    // 2. Sampled 808 BD (high decay >= 0.72) has NO spliced Env, while sampled 808 OH (low decay < 0.72) DOES!
    let kit808 = proj
        .graph
        .groups()
        .values()
        .find(|g| g.name == "TR-808")
        .unwrap();
    assert_eq!(kit808.kind, GroupKind::Kit);
    let split_808 = kit808
        .members
        .iter()
        .copied()
        .find(|&nid| {
            matches!(
                proj.graph.node(nid).map(|n| &n.body),
                Some(NodeBody::Split(_))
            )
        })
        .unwrap();
    let bd_nodes = pad_nodes_for_midi(&proj.graph, split_808, drum_midi::BD);
    let oh_nodes = pad_nodes_for_midi(&proj.graph, split_808, drum_midi::OH);
    assert!(!bd_nodes.is_empty() && !oh_nodes.is_empty());
    assert!(!bd_nodes
        .iter()
        .any(|nid| matches!(proj.graph.node(*nid).unwrap().body, NodeBody::Env(_))));
    assert!(oh_nodes
        .iter()
        .any(|nid| matches!(proj.graph.node(*nid).unwrap().body, NodeBody::Env(_))));
    // Dynamic LC alt route (`drum_midi::LC`) was added alongside `LT`!
    assert!(!pad_nodes_for_midi(&proj.graph, split_808, drum_midi::LT).is_empty());
    assert!(!pad_nodes_for_midi(&proj.graph, split_808, drum_midi::LC).is_empty());

    // 3. Synthesized 909 SD has 2 VCOs, and `909 SD Tune` Bipolar `Add` curve fans out to BOTH VCOs!
    let sd_tune_curve = proj
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "909 SD Tune")
        .expect("909 SD Tune curve");
    if let NodeBody::Curve(c) = &sd_tune_curve.body {
        assert_eq!(c.domain, CurveDomain::Bipolar);
    } else {
        panic!("expected Curve");
    }
    let fanout_wires: Vec<_> = proj
        .graph
        .wires()
        .values()
        .filter(|w| w.from == (sd_tune_curve.id, OutPort::Out))
        .collect();
    assert_eq!(fanout_wires.len(), 2, "must fan out to both 909 SD VCOs");
    for w in fanout_wires {
        assert!(matches!(
            w.payload,
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount,
                ..
            } if (amount - 0.5).abs() < 1e-5
        ));
    }

    // 4. 909 SD flam emitted BOTH `micro_percent == 0` grace hit and `micro_percent > 0` delayed main hit on `PitchSpec::Midi`!
    let has_flam_pair = proj.graph.nodes().values().any(|n| match &n.body {
        NodeBody::Notes(ns) => {
            let grace = ns.events.iter().any(|e| {
                e.primary_pitch() == PitchSpec::Midi(drum_midi::SD) && e.micro_percent() == 0
            });
            let delayed = ns.events.iter().any(|e| {
                e.primary_pitch() == PitchSpec::Midi(drum_midi::SD) && e.micro_percent() > 0
            });
            grace && delayed
        }
        _ => false,
    });
    assert!(
        has_flam_pair,
        "expected 909 SD flam grace + micro-delayed hit"
    );

    // 5. Compressor zero makeup gain & triplet delay math (`mode=0` -> `4/3` steps).
    assert!((rbs_delay_steps(3, 0) - 4.0).abs() < 1e-5);
    assert!((rbs_delay_steps(32, 1) - 32.0).abs() < 1e-5);
    let mut comp_song = RbsSong::default();
    comp_song.mixer.comp_target = 1;
    comp_song.comp = [1, 80, 50];
    let (comp_proj, _) = comp_song
        .to_cadence_project_with_presets("Comp", &SubgraphPresetCatalog::empty())
        .unwrap();
    let master_comp = comp_proj
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Compressor(c) if n.name == "Master Comp" => Some(c),
            _ => None,
        })
        .unwrap();
    assert!((master_comp.makeup_db - 0.0).abs() < 1e-6);
    assert!(comp_proj
        .graph
        .wires()
        .values()
        .any(|w| matches!(w.to.1, InPort::AudioIn)
            && comp_proj.graph.node(w.from.0).unwrap().name == "Synths"));
    assert!(comp_proj
        .graph
        .wires()
        .values()
        .any(|w| matches!(w.to.1, InPort::AudioIn)
            && comp_proj.graph.node(w.from.0).unwrap().name == "Drums"));
}
