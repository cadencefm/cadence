//! Tests for `TB-303` `Poly` sub-graphs (vintage decay, slides, ties, accents, macro pins),
//! `TR-808`/`TR-909` `Kit` sub-graphs (`SubgraphPresetCatalog`, sampler vs synth calibration,
//! 909 flams, 808 voice switches, multi-VCO tune fan-out, hat choke group), and Mixer/FX.

use super::super::calibration::{rbs_delay_steps, RBS_303_ACCENT_VEL, RBS_303_NORMAL_VEL};
use super::super::controls::{TR808_SELECTOR_SPECS, TRACK_808, TRACK_909};
use super::*;
use crate::presets::SubgraphPresetCatalog;
use cadence_core::dsp::ACID_ACCENT_THRESHOLD;
use cadence_core::graph::{
    CombineMode, CurveDomain, GroupScope, InPort, KitZoneSpec, NodeBody, OutPort, PitchSpec,
    ProjectGraph, SubgraphPreset, WirePayload,
};
use cadence_core::rack::{drum_midi, SamplerModule};
use std::collections::BTreeSet;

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

    // Pattern Mode (`modern_proj`) keeps a compact 16-step looping pattern where step 15 wraps into step 0 (`1.52`).
    let loop_notes = modern_proj
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Notes(ns) if !ns.events.is_empty() => Some(ns),
            _ => None,
        })
        .unwrap();
    assert_eq!(loop_notes.length_steps, 16);
    let wrap_last = loop_notes.events.iter().find(|e| e.step == 15).unwrap();
    assert!(wrap_last.slide && (wrap_last.gate - 1.52).abs() < 1e-4);

    // Non-looped Song Mode (`vintage_proj`) renders a 64-step span where step 1 -> Note (1.52),
    // step 2 -> Rest tie (1.65), and final step 63 -> Stop (1.05), with `B + down` resolving to MIDI 35!
    let notes = vintage_proj
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Notes(ns) if ns.length_steps == 64 && !ns.events.is_empty() => Some(ns),
            _ => None,
        })
        .unwrap();
    let e0 = notes.events.iter().find(|e| e.step == 0).unwrap();
    let e1 = notes.events.iter().find(|e| e.step == 1).unwrap();
    let e2 = notes.events.iter().find(|e| e.step == 2).unwrap();
    let elast = notes.events.iter().find(|e| e.step == 63).unwrap();
    assert!((e0.velocity - 1.0).abs() < 1e-5);
    assert!(e1.slide && (e1.gate - 1.52).abs() < 1e-4);
    assert!(e2.slide && (e2.gate - 1.65).abs() < 1e-4);
    assert!(elast.slide && (elast.gate - 1.05).abs() < 1e-4);
    if let PitchSpec::Degree {
        degree,
        accidental,
        octave,
        ..
    } = elast.pitch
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
    let mut zones = Vec::new();
    let mut members = BTreeSet::new();
    for (midi, lbl) in pads {
        let smp = g
            .insert_node(
                format!("{lbl} Sample"),
                NodeBody::Sampler(SamplerModule {
                    path: Some(format!("samples/{lbl}.wav")),
                    root_midi: midi,
                    ..SamplerModule::default()
                }),
            )
            .unwrap();
        members.insert(smp);
        zones.push(KitZoneSpec::single_pad(lbl, midi, BTreeSet::from([smp])));
    }
    g.create_group(name, GroupScope::Kit { zones }, members)
        .unwrap();
    SubgraphPreset::extract(
        &g,
        name,
        Some("Kit".into()),
        &g.nodes().keys().copied().collect(),
    )
    .unwrap()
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

    // 1. Hat choke group == Some(1) on both CH and OH in both kits!
    for grp in proj.graph.groups().values() {
        if let GroupScope::Kit { zones } = &grp.scope {
            for midi in [drum_midi::CH, drum_midi::OH] {
                let z = zones.iter().find(|z| z.low_midi == midi).unwrap();
                assert_eq!(z.choke_group, Some(1));
            }
        }
    }

    // 2. Sampled 808 BD (high decay >= 0.72) has NO spliced Env, while sampled 808 OH (low decay < 0.72) DOES!
    let kit808 = proj
        .graph
        .groups()
        .values()
        .find(|g| g.name == "TR-808")
        .unwrap();
    if let GroupScope::Kit { zones } = &kit808.scope {
        let bd_z = zones.iter().find(|z| z.low_midi == drum_midi::BD).unwrap();
        let oh_z = zones.iter().find(|z| z.low_midi == drum_midi::OH).unwrap();
        assert!(!bd_z
            .nodes
            .iter()
            .any(|nid| matches!(proj.graph.node(*nid).unwrap().body, NodeBody::Env(_))));
        assert!(oh_z
            .nodes
            .iter()
            .any(|nid| matches!(proj.graph.node(*nid).unwrap().body, NodeBody::Env(_))));
        // Dynamic LC alt zone (`drum_midi::LC`) was added alongside `LT`!
        assert!(zones.iter().any(|z| z.low_midi == drum_midi::LT));
        assert!(zones.iter().any(|z| z.low_midi == drum_midi::LC));
    }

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

    // 4. 909 SD flam emitted BOTH `micro == 0` grace hit and `micro > 0` delayed main hit on `PitchSpec::Midi`!
    let has_flam_pair = proj.graph.nodes().values().any(|n| match &n.body {
        NodeBody::Notes(ns) => {
            let grace = ns
                .events
                .iter()
                .any(|e| e.pitch == PitchSpec::Midi(drum_midi::SD) && e.micro == 0);
            let delayed = ns
                .events
                .iter()
                .any(|e| e.pitch == PitchSpec::Midi(drum_midi::SD) && e.micro > 0);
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
