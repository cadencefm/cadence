//! Session document persistence tests: `LiveFlags` outside undo, single-newline save hygiene,
//! stale-flag pruning, and `Launchable` lifecycle invariants.
use crate::common::{demo_app, hermetic_app};
use cadence_core::{
    material::{Launchable, LiveFlags, NodeBody, PhaseMode, Project},
    mixer::RackRef,
    music::NoteEvent,
};
use cadence_formats::project::{load_document, parse_document_json, write_document_json};

#[test]
fn document_round_trips_live_flags_outside_undo_and_prunes_stale_flags() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.json");
    let mut app = hermetic_app(Project::demo(), path.clone());
    let lead = app.document().project().lanes[0].id;
    let rack = RackRef::Rack(app.document().project().racks[0].id);

    let rev0 = app.document().revision();
    app.live(cadence_app::LiveOp::set_lane_muted(lead, true))
        .unwrap();
    app.live(cadence_app::LiveOp::set_rack_solo(rack, true))
        .unwrap();
    assert_eq!(app.document().revision(), rev0, "flags never bump revision");
    assert!(app.document().dirty(), "flags mark document dirty for save");

    // Material edit + undo preserves live flags.
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 144.0 })
        .unwrap();
    assert_eq!(app.document().revision(), rev0 + 1);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 136.0);
    assert!(app.document().flags().lane_muted(lead));
    assert!(app.document().flags().rack_solo(rack));

    // Save writes exactly one trailing newline and reloads cleanly via load_document.
    app.session(cadence_app::SessionOp::Save {
        path: (path).to_owned(),
    })
    .unwrap();
    let raw_text = std::fs::read_to_string(&path).unwrap();
    assert!(raw_text.ends_with('\n'));
    assert!(
        !raw_text.ends_with("\n\n"),
        "save_project must end with a single trailing newline"
    );

    let (loaded, flags) = load_document(&path).unwrap();
    assert_eq!(&loaded, app.document().project());
    assert!(flags.lane_muted(lead));
    assert!(flags.rack_solo(rack));

    // write_document_json prunes flags for deleted lanes/racks before writing.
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
    let lead = app.document().project().lanes[0].id;
    let entry = app.document().project().lanes[0].launch[0];
    let rev = app.document().revision();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane: lead,
        entry,
        at: None,
    })
    .unwrap();
    assert_eq!(
        app.document().revision(),
        rev,
        "launching never bumps revision"
    );
    assert!(
        !app.author(cadence_app::HistoryStep::Undo).unwrap().changed,
        "launching creates no undo entry"
    );

    // Adding a launchable registers it on `lane.launch`, updating preserves uniqueness,
    // and deleting the node removes it from every `lane.launch` in the same transaction.
    let bass_lane = app.document().project().lanes[1].id;
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Spare".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    let spare_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Spare"))
        .unwrap()
        .id;
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: bass_lane,
        entry: Launchable {
            node: spare_id,
            phase: PhaseMode::Restart,
            offset_steps: 0,
        },
    })
    .unwrap();
    assert!(app
        .document()
        .project()
        .lane(bass_lane)
        .unwrap()
        .launch
        .iter()
        .any(|e| e.node == spare_id && e.phase == PhaseMode::Restart));
    app.author(cadence_app::MaterialEdit::DeleteNode { node: spare_id })
        .unwrap();
    assert!(
        app.document()
            .project()
            .lanes
            .iter()
            .all(|l| !l.launch.iter().any(|e| e.node == spare_id)),
        "deleting a node drops it from every lane.launch"
    );
}
