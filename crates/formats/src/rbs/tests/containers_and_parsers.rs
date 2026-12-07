//! Tests for `RB40` IFF and ReBirth `1.x` SMF binary containers, header peeks,
//! JSON persistence roundtrips, and malformed/oversized input bounds hardening.

use super::super::parse_iff::parse_single_trak;
use super::super::parse_smf::map_1x_cc;
use super::*;
use crate::presets::SubgraphPresetCatalog;
use cadence_core::graph::{
    parse_project_json, serialize_project_json, GroupKind, GroupScope, NodeBody, TransformOp,
    VERSION,
};

#[test]
fn synthetic_rbs_42_parses_converts_validates_and_roundtrips_json() {
    let bytes = build_synthetic_rbs_42();
    let preview = peek_rbs_header_bytes(&bytes, "fallback").unwrap();
    assert_eq!(preview.title, "Acid Test 1998");
    assert_eq!(preview.bars, 4);
    assert!((preview.bpm - 136.0).abs() < 1e-6);
    assert!(preview.song_mode);

    let (project, summary) =
        import_rbs_bytes_with_presets(&bytes, "fallback", &SubgraphPresetCatalog::empty()).unwrap();
    assert_eq!(project.version, VERSION);
    assert_eq!(project.meta.title, "Acid Test 1998");
    assert!((project.meta.bpm - 136.0).abs() < 1e-6);
    assert_eq!(summary.bars, 4);
    assert_eq!(summary.version.major, 4);
    assert_eq!(summary.version.minor, 2);
    assert!(!summary.notices.is_empty());

    // Verify 4 synthesis groups: 2 Poly (TB-303 A/B) + 2 Split Kit (TR-808, TR-909).
    let poly_count = project
        .graph
        .groups()
        .values()
        .filter(|g| {
            matches!(
                g.scope,
                GroupScope::Poly {
                    voices: 1,
                    legato: true,
                    ..
                }
            )
        })
        .count();
    let kit_count = project
        .graph
        .groups()
        .values()
        .filter(|g| {
            g.kind == GroupKind::Kit
                && g.scope == GroupScope::Visual
                && g.members.iter().any(|&nid| {
                    matches!(
                        project.graph.node(nid).map(|n| &n.body),
                        Some(NodeBody::Split(_))
                    )
                })
        })
        .count();
    assert_eq!(poly_count, 2);
    assert_eq!(kit_count, 2);

    // Shuffle wrapped 303A A1 in `TransformOp::Swing`.
    assert!(project.graph.nodes().values().any(|n| matches!(
        n.body,
        NodeBody::Transform(TransformOp::Swing { amount }) if amount > 0.05
    )));
    // Cutoff automation & PCF groove curve present.
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name.contains("303A Cutoff") && matches!(n.body, NodeBody::Curve(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "303A PCF" && matches!(n.body, NodeBody::Filter(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "303A PCF Groove" && matches!(n.body, NodeBody::Curve(_))));

    project.validate().unwrap();
    let json = serialize_project_json(&project).unwrap();
    let roundtrip = parse_project_json(&json).unwrap();
    assert_eq!(roundtrip, project);
}

#[test]
fn synthetic_rebirth_1x_smf_omits_909_enables_vintage_and_maps_ccs() {
    let mut raw = Box::new([0u8; 0x4000]);
    raw[0..4].copy_from_slice(&[0xBC, 0x03, 0x01, 0x00]);
    raw[5..9].copy_from_slice(b"TinY");
    raw[9] = 110; // master level
    raw[10..14].copy_from_slice(&0u32.to_be_bytes());
    raw[14..18].copy_from_slice(&2u32.to_be_bytes()); // 2 bars
    raw[0x12] = 1; // song mode
    raw[0x2A..0x2E].copy_from_slice(&132_000u32.to_be_bytes());
    raw[0x2E] = 1; // loop on
    raw[0x2F] = 0x83; // delay: 3 steps, 16ths mode
    raw[0x33] = 72; // delay fb
    raw[0x34] = 64; // delay pan
    raw[0x35] = 1; // delay on
    raw[0x36] = 60; // dist amount
    raw[0x37] = 0; // dist on 303#1
    raw[0x38] = 1; // dist enabled
    raw[0x3F] = 1; // pcf enabled
    raw[0x40] = 0; // pcf on 303#1
    raw[0x3160..0x3160 + 13].copy_from_slice(b"Classic 1.5\0\0");

    // Enable 303#1 + pattern 0 with an active note (channel level 100, center pan 64).
    raw[0x100 + 0x17] = 1;
    raw[0x100 + 2] = 100;
    raw[0x100 + 3] = 64;
    raw[0x100 + 5] = 0; // unmuted
    raw[0x100 + 7] = 0xFF; // 16-step pattern
    raw[352 + 16..352 + 23].copy_from_slice(&[64, 50, 95, 80, 90, 90, 0]);
    for s in 0..16 {
        let so = 352 + 30 + s * 4;
        raw[so] = (s % 12) as u8;
        raw[so + 2] = if s == 0 { 0x02 } else { 0x00 };
        raw[so + 3] = u8::from(s % 2 == 1);
    }

    // Enable 808 + kick on beats (channel level 100, center pan 64).
    raw[0x140 + 0x17] = 1;
    raw[0x140 + 2] = 100;
    raw[0x140 + 3] = 64;
    raw[0x140 + 5] = 0;
    raw[0x140 + 7] = 0xFF;
    raw[8544 + 16..8544 + 21].copy_from_slice(&[80, 110, 64, 64, 100]);
    raw[8544 + 48 + 4] = 0b01_00_00_00; // step 0 voice 1 (BD)

    let smf_chunk = |tag: &[u8; 4], payload: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(tag);
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
        out
    };

    let sysex_payload = pack_7bit_sysex(&raw);
    let mthd = smf_chunk(b"MThd", &[0, 1, 0, 6, 0, 96]);
    let mut trk1 = Vec::new();
    trk1.push(0x00);
    trk1.push(0xF0);
    push_vlq(&mut trk1, sysex_payload.len() as u32);
    trk1.extend_from_slice(&sysex_payload);
    trk1.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

    // SMF track 2: 303#1 Cutoff sweep; SMF track 5: Master CC 7 fade.
    let trk2 = vec![0x00, 0xB0, 17, 30, 16, 17, 110, 0x00, 0xFF, 0x2F, 0x00];
    let empty_trk = vec![0x00, 0xFF, 0x2F, 0x00];
    let trk5 = vec![0x00, 0xB0, 7, 115, 16, 7, 70, 0x00, 0xFF, 0x2F, 0x00];

    let mut smf = Vec::new();
    smf.extend_from_slice(&mthd);
    smf.extend_from_slice(&smf_chunk(b"MTrk", &empty_trk));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &trk1));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &trk2));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &empty_trk));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &empty_trk));
    smf.extend_from_slice(&smf_chunk(b"MTrk", &trk5));

    let preview = peek_rbs_header_bytes(&smf, "fb").unwrap();
    assert_eq!(preview.title, "Classic 1.5");
    assert_eq!(preview.bars, 2);

    let song = parse_rbs(&smf).unwrap();
    assert!(song.vintage);
    let (project, summary) =
        import_rbs_bytes_with_presets(&smf, "fb", &SubgraphPresetCatalog::empty()).unwrap();
    assert_eq!(summary.groups, 3); // TB-303 A, TB-303 B, TR-808 (no TR-909!)
    assert!(!project.graph.groups().values().any(|g| g.name == "TR-909"));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| n.name == "Master Gain" && matches!(n.body, NodeBody::Curve(_))));
    assert!(project.validate().is_ok());
}

#[test]
fn iff_trak_events_are_stable_sorted_and_1x_tom_tune_cc_is_centered() {
    // Out-of-order cannot occur with saturating_add, so test same-pos order preservation + pre-4.2 tom tune.
    let raw = [
        0, 0, 0, 2, // 2 events
        0, 10, 0, // pos 0, ctrl 10 (LT tune), raw 0 -> pre-4.2 => 32
        0, 10, 120, // pos 0, ctrl 10, raw 120 -> pre-4.2 => 92
    ];
    let evs = parse_single_trak(&raw, super::controls::TRACK_808, false, true).unwrap();
    assert_eq!(evs.len(), 2);
    assert_eq!(evs[0].value, 32);
    assert_eq!(evs[1].value, 92);

    let mut song = RbsSong::default();
    map_1x_cc(4, 0, 24, 0, &mut song); // Track 4 CC 24 -> ctrl 10, val 0 -> 64
    map_1x_cc(4, 8, 24, (-32i8) as u8, &mut song); // -32 / 2 + 64 = 48
    assert_eq!(song.tracks[super::controls::TRACK_808][0].value, 64);
    assert_eq!(song.tracks[super::controls::TRACK_808][1].value, 48);
}

#[test]
fn malformed_and_oversized_rbs_inputs_are_cleanly_rejected() {
    // 1. Oversized byte slice > MAX_RBS_BYTES rejected across peek, parse, and import.
    let oversized = vec![0u8; (MAX_RBS_BYTES as usize) + 1];
    assert!(peek_rbs_header_bytes(&oversized, "x").is_err());
    assert!(parse_rbs(&oversized).is_err());
    assert!(
        import_rbs_bytes_with_presets(&oversized, "x", &SubgraphPresetCatalog::empty()).is_err()
    );

    // 2. Malformed SMF header (`hdr_len < 6`) rejected.
    let bad_smf_hdr = [b'M', b'T', b'h', b'd', 0, 0, 0, 2, 0, 1, 0, 1, 0, 96];
    assert!(parse_rbs(&bad_smf_hdr).is_err());

    // 3. Malformed 5-byte SMF VLQ rejected.
    let mut bad_vlq = Vec::new();
    bad_vlq.extend_from_slice(&chunk(b"MThd", &[0, 1, 0, 2, 0, 96]));
    bad_vlq.extend_from_slice(&chunk(b"MTrk", &[0x00, 0xFF, 0x2F, 0x00]));
    bad_vlq.extend_from_slice(&chunk(
        b"MTrk",
        &[0x81, 0x81, 0x81, 0x81, 0x01, 0xFF, 0x2F, 0x00],
    ));
    assert!(parse_rbs(&bad_vlq).is_err());

    // 4. Control characters in title stripped cleanly.
    let mut song = RbsSong {
        title: "\x00\x07\n  Acid \t Dreams  \r".into(),
        ..RbsSong::default()
    };
    song.tb303[0].patterns[0].steps[0].rest = false;
    let (proj, _) = song
        .to_cadence_project_with_presets("Fallback", &SubgraphPresetCatalog::empty())
        .unwrap();
    assert_eq!(proj.meta.title, "Acid  Dreams");
}
