//! Tests for musical `Section` deduplication, `ScoreEdge` transitions (`Next`, `LoopBack`,
//! `VoltaPass`), `TransformOp::Transpose` motif sharing via `SectionDelta::Pin`, `WireParam`
//! modulation (`EnvMod`, `Echo Send`, `PCF Amt`), Douglas-Peucker compression, and `> 32`-bar songs.

use super::super::automation::compress_curve_points;
use super::super::controls::{
    mixer_ch_send_ctrl, InterpMode, DEV_CTRL_ENABLE, DEV_CTRL_PATTERN, PCF_CTRL_AMOUNT, TRACK_808,
    TRACK_MIXER, TRACK_PCF,
};
use super::*;
use crate::presets::SubgraphPresetCatalog;
use cadence_core::graph::{
    resolve_section, CurveClock, InPort, NodeBody, OutPort, ScoreTransition, SegmentShape,
    TransformOp, WirePayload, MAX_STEPS_PER_PATTERN, WIRE_PARAM_AMOUNT,
};
use std::collections::BTreeMap;

#[test]
fn reusable_sections_emit_volta_and_loopback_score_edges_and_share_transposed_303_motifs() {
    // 16-bar song in A-B-A-C form (4 bars each):
    // - Bars 0..4 (A): 303#1 plays pat 0 (C2 riff) + 808 kick (pat 0)
    // - Bars 4..8 (B): 808 muted (Acid break!), 303#1 plays pat 1 (+5 semitones exact transposition of pat 0!)
    // - Bars 8..12 (A): identical return to bars 0..4 (303#1 pat 0 + 808 pat 0) -> MUST reuse Section A via VoltaPass!
    // - Bars 12..16 (C): 303#1 muted, 808 plays pat 0 (Drums outro)
    // Plus unplaced 303#1 pat 2 (+7 semitones) in the bank!
    let mut song = RbsSong {
        song_mode: true,
        loop_on: true,
        loop_start_bar: 0,
        loop_end_bar: 16,
        shuffle: 40,
        ..RbsSong::default()
    };
    song.tb303[1].params[0] = 0;
    song.tr909.params[0] = 0;

    for (p_idx, base_note) in [(0usize, 0u8), (1, 5), (2, 7)] {
        let pat = &mut song.tb303[0].patterns[p_idx];
        pat.shuffle = true;
        pat.length = 16;
        for s in [0usize, 3, 6, 10, 12] {
            pat.steps[s] = Tb303Step {
                note: base_note + if s == 10 { 3 } else { 0 },
                accent: s == 0,
                slide: s == 6,
                rest: false,
                ..Default::default()
            };
        }
    }
    song.tr808.patterns[0].steps[0][1] = 1;
    song.tr808.patterns[0].steps[4][1] = 1;
    song.tr808.patterns[0].steps[8][1] = 1;
    song.tr808.patterns[0].steps[12][1] = 1;

    // Track 1 (303#1): pat 0 @ 0, pat 1 @ bar 4 (pos 128), pat 0 @ bar 8 (pos 256), disable @ bar 12 (pos 384).
    song.tracks[1] = vec![
        TrackEvent {
            pos: 0,
            ctrl: DEV_CTRL_ENABLE,
            value: 1,
        },
        TrackEvent {
            pos: 0,
            ctrl: DEV_CTRL_PATTERN,
            value: 0,
        },
        TrackEvent {
            pos: 128,
            ctrl: DEV_CTRL_PATTERN,
            value: 1,
        },
        TrackEvent {
            pos: 256,
            ctrl: DEV_CTRL_PATTERN,
            value: 0,
        },
        TrackEvent {
            pos: 384,
            ctrl: DEV_CTRL_ENABLE,
            value: 0,
        },
    ];
    // Track 3 (808): enable @ 0, disable @ bar 4 (pos 128), enable @ bar 8 (pos 256).
    song.tracks[TRACK_808] = vec![
        TrackEvent {
            pos: 0,
            ctrl: DEV_CTRL_ENABLE,
            value: 1,
        },
        TrackEvent {
            pos: 0,
            ctrl: DEV_CTRL_PATTERN,
            value: 0,
        },
        TrackEvent {
            pos: 128,
            ctrl: DEV_CTRL_ENABLE,
            value: 0,
        },
        TrackEvent {
            pos: 256,
            ctrl: DEV_CTRL_ENABLE,
            value: 1,
        },
    ];

    let (proj, _) = song
        .to_cadence_project_with_presets("ABAC Acid", &SubgraphPresetCatalog::empty())
        .unwrap();
    assert!(proj.validate().is_ok());

    // 4 spans of 4 bars deduplicated into 3 unique `Section` nodes (A reused on pass 1 & pass 2!).
    let sections: Vec<_> = proj
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Section(_)))
        .collect();
    assert_eq!(
        sections.len(),
        3,
        "A-B-A-C must deduplicate into 3 Section nodes"
    );

    // Start section A must have `VoltaPass { pass: 1 }` -> B and `VoltaPass { pass: 2 }` -> C!
    let start_id = proj.start_section;
    let volta_passes: Vec<u8> = proj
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
    assert_eq!(volta_passes, vec![1, 2]);

    // 303#1 VCO `InPort::PitchCv` must have strictly ONE incoming wire (`TX1 -> Vco.PitchCv`,
    // never `SW1` wired in parallel alongside `TX1`!).
    let gid_303a = proj
        .graph
        .groups()
        .values()
        .find(|g| g.name == "TB-303 A")
        .unwrap()
        .id;
    let vco_303a = proj
        .graph
        .group(gid_303a)
        .unwrap()
        .members
        .iter()
        .copied()
        .find(|&nid| matches!(proj.graph.node(nid).unwrap().body, NodeBody::Vco(_)))
        .unwrap();
    let pitch_wires: Vec<_> = proj
        .graph
        .wires()
        .values()
        .filter(|w| w.to == (vco_303a, InPort::PitchCv))
        .collect();
    assert_eq!(
        pitch_wires.len(),
        1,
        "TB-303 A Vco.PitchCv must receive strictly 1 incoming wire"
    );
    assert!(
        matches!(
            proj.graph.node(pitch_wires[0].from.0).unwrap().body,
            NodeBody::Transform(TransformOp::Transpose { amount: 0, .. })
        ),
        "TB-303 A Vco.PitchCv incoming wire must come from inline Transpose(0)"
    );

    // 303#1 pat 0 and pat 1 (+5 st) share ONE `Notes` base + inline `TransformOp::Transpose` pinned per section,
    // and unplaced bank pat 2 (+7 st) receives its input from `Swing` (`pre_transpose_id`), preserving shuffle!
    let tx_nodes: Vec<_> = proj
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Transform(TransformOp::Transpose { .. })))
        .collect();
    assert_eq!(
        tx_nodes.len(),
        2,
        "expected inline placed Transpose(0) + unplaced bank Transpose(+7)"
    );
    let bank_tx = tx_nodes
        .iter()
        .find(|n| {
            matches!(
                n.body,
                NodeBody::Transform(TransformOp::Transpose { amount: 7, .. })
            )
        })
        .unwrap();
    let bank_tx_src = proj
        .graph
        .wires()
        .values()
        .find(|w| w.to == (bank_tx.id, InPort::MainIn))
        .unwrap()
        .from
        .0;
    assert!(
        matches!(
            proj.graph.node(bank_tx_src).unwrap().body,
            NodeBody::Transform(TransformOp::Swing { .. })
        ),
        "unplaced shuffled bank Transpose must connect from Swing (pre_transpose_id)"
    );

    // Section A resolves canonical `Transpose.Amount = 0` (`norm == 0.5`), and Section B resolves `+5` (`> 0.54`)!
    let resolved_a = resolve_section(&proj, start_id).unwrap();
    assert!(
        resolved_a
            .pins
            .values()
            .any(|&norm| (norm - 0.5).abs() < 1e-5),
        "Section A must canonically pin Transpose.Amount to 0 semitones"
    );
    let sec_b = sections
        .iter()
        .find(|s| s.id != start_id && s.name.contains("Break"))
        .unwrap();
    let resolved_b = resolve_section(&proj, sec_b.id).unwrap();
    assert!(
        resolved_b.pins.values().any(|&norm| norm > 0.54),
        "Section B must pin Transpose.Amount to +5 semitones"
    );
}

#[test]
fn wire_param_automations_and_curve_compression_and_long_64_bar_song_validate() {
    // 1. Curve compression: slow linear ramp simplifies to endpoints, stepped jump uses `SegmentShape::Hold`.
    let mut ramp_and_jump = BTreeMap::new();
    for s in 0..=8u32 {
        ramp_and_jump.insert(s, s as f32 * 0.05); // collinear 0.0 -> 0.40
    }
    ramp_and_jump.insert(16, 0.95); // big jump across 8 steps -> Hold!
    let pts = compress_curve_points(&ramp_and_jump, InterpMode::Linear, 32, 0.0, 1.0, None);
    assert_eq!(pts.len(), 3);
    assert_eq!(pts[0].shape, SegmentShape::Linear);
    assert_eq!(pts[1].shape, SegmentShape::Hold);
    assert_eq!(pts[2].shape, SegmentShape::Hold);

    // 2. WireParam automations (`303A EnvMod`, `303A Echo` Send, `303A PCF Amt`).
    let mut short = RbsSong {
        loop_end_bar: 4,
        ..RbsSong::default()
    };
    short.mixer.pcf_target = 1;
    short.pcf[0] = 1;
    short.tb303[0].patterns[0].steps[0].rest = false;
    short.tracks[1] = vec![
        TrackEvent {
            pos: 0,
            ctrl: 5,
            value: 20,
        },
        TrackEvent {
            pos: 64,
            ctrl: 5,
            value: 120,
        },
    ];
    short.tracks[TRACK_MIXER] = vec![
        TrackEvent {
            pos: 0,
            ctrl: mixer_ch_send_ctrl(0),
            value: 10,
        },
        TrackEvent {
            pos: 64,
            ctrl: mixer_ch_send_ctrl(0),
            value: 110,
        },
    ];
    short.tracks[TRACK_PCF] = vec![
        TrackEvent {
            pos: 0,
            ctrl: PCF_CTRL_AMOUNT,
            value: 15,
        },
        TrackEvent {
            pos: 64,
            ctrl: PCF_CTRL_AMOUNT,
            value: 120,
        },
    ];
    let (short_proj, _) = short
        .to_cadence_project_with_presets("WireParam Rig", &SubgraphPresetCatalog::empty())
        .unwrap();
    assert!(short_proj.validate().is_ok());
    let wire_param_edges = short_proj
        .graph
        .wires()
        .values()
        .filter(|w| {
            matches!(
                w.to.1,
                InPort::WireParam {
                    param: WIRE_PARAM_AMOUNT,
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        wire_param_edges, 3,
        "expected EnvMod, Echo Send, and PCF Amt WireParam automations"
    );

    // 3. Long 64-bar (`1024`-step > `MAX_STEPS_PER_PATTERN = 512`) Song-Mode import!
    let mut long_song = RbsSong {
        song_mode: true,
        loop_on: true,
        loop_start_bar: 0,
        loop_end_bar: 64,
        ..RbsSong::default()
    };
    long_song.tb303[0].patterns[0].steps[0].rest = false;
    long_song.tracks[1] = vec![
        TrackEvent {
            pos: 0,
            ctrl: 3,
            value: 25,
        },
        TrackEvent {
            pos: 640,
            ctrl: 3,
            value: 90,
        }, // bar 20 sweep
        TrackEvent {
            pos: 700,
            ctrl: 3,
            value: 120,
        }, // bar 22 sweep
        TrackEvent {
            pos: 1600,
            ctrl: 3,
            value: 40,
        }, // bar 50 (> step 512!)
    ];
    let (long_proj, _) = long_song
        .to_cadence_project_with_presets("Long 64", &SubgraphPresetCatalog::empty())
        .unwrap();
    assert_eq!(long_song.song_bars(), 64);
    assert!(long_proj.validate().is_ok());
    for node in long_proj.graph.nodes().values() {
        if let NodeBody::Curve(c) = &node.body {
            assert!(c.length_steps <= MAX_STEPS_PER_PATTERN);
            assert_eq!(c.clock, CurveClock::Section);
        }
    }
}
