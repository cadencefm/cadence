//! Project and `TAKE_VERSION` format closure tests: strict schema validation,
//! `LiveFlags` outside undo, `Launchable` invariants, single-newline save hygiene,
//! and strict rejection of mismatched versions, missing required fields, and unknown fields.
use crate::common::{demo_app, hermetic_app};
use cadence_app::{load_document, Action};
use cadence_core::{
    material::{
        parse_document_json, write_document_json, Edit, Launchable, LiveFlags, NodeBody, PhaseMode,
        Project, VERSION,
    },
    mixer::ChannelRef,
    music::NoteEvent,
    take::{Take, TAKE_VERSION},
};
use serde_json::{json, Value};

#[test]
fn document_round_trips_live_flags_outside_undo_and_prunes_stale_flags() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.json");
    let mut app = hermetic_app(Project::demo(), path.clone());
    let lead = app.project().lanes[0].id;
    let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);

    let rev0 = app.revision();
    app.apply(Action::SetLaneMuted {
        lane: lead,
        muted: true,
    })
    .unwrap();
    app.apply(Action::SetChannelSolo {
        channel: ch,
        solo: true,
    })
    .unwrap();
    assert_eq!(app.revision(), rev0, "flags never bump revision");
    assert!(app.dirty(), "flags mark document dirty for save");

    // Material edit + undo preserves live flags.
    app.apply(Action::SetTempo { bpm: 144.0 }).unwrap();
    assert_eq!(app.revision(), rev0 + 1);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().bpm, 136.0);
    assert!(app.flags().lane_muted(lead));
    assert!(app.flags().channel_solo(ch));

    // Save writes exactly one trailing newline and reloads cleanly via load_document.
    app.save_project(&path).unwrap();
    let raw_text = std::fs::read_to_string(&path).unwrap();
    assert!(raw_text.ends_with('\n'));
    assert!(
        !raw_text.ends_with("\n\n"),
        "save_project must end with a single trailing newline"
    );
    let raw: Value = serde_json::from_str(&raw_text).unwrap();
    assert_eq!(raw["version"], VERSION);
    assert!(
        raw.get("end").is_some(),
        "end rule is serialized explicitly"
    );
    assert!(raw.get("flags").is_some());
    assert!(
        raw["instruments"][0].get("rack").is_some(),
        "instruments serialize unified `rack`"
    );

    let (loaded, flags) = load_document(&path).unwrap();
    assert_eq!(&loaded, app.project());
    assert!(flags.lane_muted(lead));
    assert!(flags.channel_solo(ch));

    // Stale flags referencing non-existent lanes/channels are rejected on load.
    let mut bad = raw.clone();
    bad["flags"]["muted_lanes"] = json!([9999]);
    assert!(parse_document_json(&serde_json::to_vec(&bad).unwrap()).is_err());

    // write_document_json prunes flags for deleted lanes/channels before writing.
    let mut stale_flags = LiveFlags::default();
    stale_flags.set_lane_muted(9999, true);
    let mut buf = Vec::new();
    write_document_json(&mut buf, &loaded, &stale_flags).unwrap();
    let (_, clean_flags) = parse_document_json(&buf).unwrap();
    assert!(clean_flags.is_empty());
}

#[test]
fn launching_nodes_never_bumps_revision_and_launchable_lifecycle_holds() {
    let mut app = demo_app();
    let lead = app.project().lanes[0].id;
    let entry = app.project().lanes[0].launch[0];
    let rev = app.revision();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Launch {
        lane: lead,
        entry,
        at: None,
    })
    .unwrap();
    assert_eq!(app.revision(), rev, "launching never bumps revision");
    assert!(
        !app.apply(Action::Undo).unwrap().changed,
        "launching creates no undo entry"
    );

    // Adding a launchable registers it on `lane.launch`, updating preserves uniqueness,
    // and deleting the node removes it from every `lane.launch` in the same transaction.
    let bass_lane = app.project().lanes[1].id;
    app.apply(Action::CreateNode {
        name: Some("Spare".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    let spare_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Spare"))
        .unwrap()
        .id;
    app.apply(Action::AddLaunchable {
        lane: bass_lane,
        entry: Launchable {
            node: spare_id,
            phase: PhaseMode::Restart,
            offset_steps: 0,
        },
    })
    .unwrap();
    assert!(app
        .lane(bass_lane)
        .unwrap()
        .launch
        .iter()
        .any(|e| e.node == spare_id && e.phase == PhaseMode::Restart));
    app.apply(Action::DeleteNode { node: spare_id }).unwrap();
    assert!(
        app.project()
            .lanes
            .iter()
            .all(|l| !l.launch.iter().any(|e| e.node == spare_id)),
        "deleting a node drops it from every lane.launch"
    );
}

#[test]
fn strict_schema_rejects_wrong_versions_missing_end_and_unknown_fields() {
    let project = Project::demo();
    let base: Value = serde_json::to_value(&project).unwrap();

    // 1. Mismatched Project::VERSION is rejected.
    for bad_ver in [VERSION - 1, VERSION + 1] {
        let mut wrong = base.clone();
        wrong["version"] = json!(bad_ver);
        assert!(
            parse_document_json(&serde_json::to_vec(&wrong).unwrap()).is_err(),
            "project version {bad_ver} must be rejected (expected {VERSION})"
        );
    }

    // 2. Missing required `end` rule is rejected.
    let mut no_end = base.clone();
    no_end.as_object_mut().unwrap().remove("end");
    assert!(parse_document_json(&serde_json::to_vec(&no_end).unwrap()).is_err());

    // 3. `deny_unknown_fields` rejects unknown keys across Project, Instrument, Lane, Placement,
    //    ChannelStrip, ChannelRef, and Edit.
    let mut bad_top = base.clone();
    bad_top["unexpected_field"] = json!(1);
    assert!(parse_document_json(&serde_json::to_vec(&bad_top).unwrap()).is_err());

    let mut bad_inst = base.clone();
    bad_inst["instruments"][0]["unexpected_field"] = json!({});
    assert!(parse_document_json(&serde_json::to_vec(&bad_inst).unwrap()).is_err());

    let mut bad_lane = base.clone();
    bad_lane["lanes"][0]["unexpected_field"] = json!(false);
    assert!(parse_document_json(&serde_json::to_vec(&bad_lane).unwrap()).is_err());

    let mut bad_place = base.clone();
    bad_place["lanes"][0]["placements"][0]["unexpected_field"] = json!([]);
    assert!(parse_document_json(&serde_json::to_vec(&bad_place).unwrap()).is_err());

    let mut bad_strip = base.clone();
    bad_strip["mixer"]["channels"][0]["strip"]["unexpected_field"] = json!(false);
    assert!(parse_document_json(&serde_json::to_vec(&bad_strip).unwrap()).is_err());

    let mut bad_ref = base.clone();
    bad_ref["mixer"]["channels"][0]["output"] = json!({"kind": "unknown_kind", "id": 4});
    assert!(parse_document_json(&serde_json::to_vec(&bad_ref).unwrap()).is_err());

    assert!(serde_json::from_value::<Edit>(json!({"op": "unknown_edit_op"})).is_err());

    // 4. Mismatched TAKE_VERSION and unknown take event variants are rejected.
    let dir = tempfile::tempdir().unwrap();
    let take_path = dir.path().join("bad.take.jsonl");

    for bad_ver in [TAKE_VERSION - 1, TAKE_VERSION + 1] {
        let wrong_header = json!({
            "take": bad_ver,
            "title": "BadVersion",
            "start_step": 0,
            "active": [],
            "project": base,
        });
        std::fs::write(&take_path, format!("{wrong_header}\n{{\"end\":16}}\n")).unwrap();
        let err = Take::load(&take_path).expect_err("wrong take version must be rejected");
        assert!(
            format!("{err:#}").contains(&format!("Unsupported take version {bad_ver}")),
            "take version {bad_ver} error must report version mismatch, got: {err:#}"
        );
    }

    let valid_header = json!({
        "take": TAKE_VERSION,
        "title": "Current",
        "start_step": 0,
        "active": [],
        "project": base,
    });
    let bad_event = json!({"at": 0, "label": "bad", "change": {"op": "unknown_change"}});
    std::fs::write(
        &take_path,
        format!("{valid_header}\n{bad_event}\n{{\"end\":16}}\n"),
    )
    .unwrap();
    assert!(
        Take::load(&take_path).is_err(),
        "unknown take event op must be rejected"
    );
}
