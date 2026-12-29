//! Native project identities across documents, recovery and embedded take records.

use cadence_core::material::{LiveFlags, Project, VERSION};
use cadence_core::store::Destination;
use cadence_core::store::{FileMetadataSummary, SessionDir};
use cadence_core::take::TAKE_VERSION;
use cadence_formats::preview::peek_json_summary;
use cadence_formats::project::{
    load_document, parse_document_json, parse_project_json, save_document, write_project_json,
    SessionRecovery,
};
use cadence_formats::take::{load_take, load_take_recover, parse_take_jsonl};
use serde_json::{json, Value};
use std::fs;

fn unsupported(version: u32) -> String {
    format!("Unsupported project version {version} (expected {VERSION})")
}

fn project_json() -> Value {
    let mut bytes = Vec::new();
    write_project_json(&mut bytes, &Project::empty()).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn incompatible_project_identity_precedes_unknown_payload_fields_in_any_order() {
    for version in [VERSION - 1, VERSION + 1] {
        let expected = unsupported(version);
        let raw =
            format!(r#"{{"unknown":true,"title":"Demo","bpm":120,"bars":1,"version":{version}}}"#);
        for bytes in [
            raw.as_bytes(),
            format!(r#"{{"version":{version},"unknown":true}}"#).as_bytes(),
        ] {
            assert_eq!(parse_project_json(bytes).unwrap_err().to_string(), expected);
            assert_eq!(
                parse_document_json(bytes).unwrap_err().to_string(),
                expected
            );
        }
        assert_eq!(
            peek_json_summary(raw.as_bytes()),
            FileMetadataSummary::UnsupportedProject { reason: expected }
        );
    }
}

#[test]
fn malformed_documents_retain_their_payload_diagnostics() {
    let mut project = project_json();
    assert_eq!(project["version"], VERSION);
    let encoded = serde_json::to_vec(&project).unwrap();
    assert_eq!(parse_project_json(&encoded).unwrap(), Project::empty());

    project["unexpected"] = json!(true);
    let error = parse_document_json(&serde_json::to_vec(&project).unwrap()).unwrap_err();
    assert!(format!("{error:#}").contains("unknown field `unexpected`"));
    project["version"] = json!("invalid");
    let bytes = serde_json::to_vec(&project).unwrap();
    assert!(parse_document_json(&bytes)
        .unwrap_err()
        .to_string()
        .contains("Invalid project identity"));
    assert_eq!(peek_json_summary(&bytes), FileMetadataSummary::Unparseable);
    let duplicate = format!(r#"{{"version":{VERSION},"version":{VERSION}}}"#);
    let error = parse_project_json(duplicate.as_bytes()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate field `version`"));
}

#[test]
fn rejected_bundle_and_session_files_are_left_intact() {
    let dir = tempfile::tempdir().unwrap();
    let session = SessionDir::at(dir.path().to_owned());
    let path = dir.path().join("project.json");
    let version = VERSION + 1;
    let bytes = serde_json::to_vec(&json!({"version":version,"unknown":true})).unwrap();
    fs::write(&path, &bytes).unwrap();
    let snapshot = session.next_recovery_path().unwrap();
    fs::write(&snapshot, &bytes).unwrap();
    assert_eq!(
        load_document(&path).unwrap_err().to_string(),
        unsupported(version)
    );
    let mut recovery = SessionRecovery::open(session.acquire_lock().unwrap()).unwrap();
    let recovery = format!("{:#}", recovery.restore().unwrap_err());
    assert!(recovery.contains(&unsupported(version)));
    assert!(recovery.contains(&snapshot.display().to_string()));
    let mut invalid = Project::empty();
    invalid.version = version;
    let to = Destination::replacing(&path);
    assert!(save_document(&to, &invalid, &LiveFlags::default()).is_err());
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read(snapshot).unwrap(), bytes);
}

fn header(project: Value) -> Value {
    json!({"take": TAKE_VERSION, "title": "Set", "start_step": 0, "active": [], "project": project})
}

#[test]
fn take_envelope_and_embedded_project_are_checked_independently() {
    let version = TAKE_VERSION + 1;
    let take = json!({"take": version, "unknown": true}).to_string();
    let error = parse_take_jsonl(take.as_bytes(), false).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("Unsupported take version {version} (expected {TAKE_VERSION})")
    );
    let project_version = VERSION - 1;
    let take = header(json!({"unknown": true, "version": project_version})).to_string();
    for recover in [false, true] {
        let error = parse_take_jsonl(take.as_bytes(), recover).unwrap_err();
        assert!(format!("{error:#}").contains(&unsupported(project_version)));
    }
}

#[test]
fn take_recovery_cannot_drop_an_incompatible_project_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("set.take.jsonl");
    let start = header(project_json());
    let replace = |project: Value| {
        json!({
            "at": 2, "label": "New phrase", "change": {"op": "replace", "project": project}
        })
    };
    let mut project = project_json();
    project["title"] = json!("New phrase");
    let valid = format!("{start}\n{}\n", replace(project));
    fs::write(&path, &valid).unwrap();
    let recovered = load_take_recover(&path).unwrap();
    assert_eq!(recovered.events.len(), 1);
    let states = recovered.states().unwrap();
    assert_eq!(
        states.last().unwrap().1.project.title.as_str(),
        "New phrase"
    );

    let version = VERSION + 1;
    let change = replace(json!({"unknown":true, "version":version}));
    let incomplete = format!("{valid}{change}\n");
    for input in [incomplete.clone(), format!("{incomplete}{{\"end\":8}}\n")] {
        fs::write(&path, &input).unwrap();
        for error in [
            load_take(&path).unwrap_err(),
            load_take_recover(&path).unwrap_err(),
        ] {
            let diagnostic = format!("{error:#}");
            assert!(diagnostic.contains("Take line 3"));
            assert!(diagnostic.contains(&unsupported(version)));
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
    }
}

#[test]
fn recovery_accepts_a_torn_final_label_and_rejects_a_complete_unplayable_change() {
    let start = header(project_json());
    let marked = format!("{start}\n{{\"mark\":16}}\n");
    let mut partial = format!("{marked}{{\"at\":17,\"label\":\"").into_bytes();
    partial.push(0xc3); // Leading byte of a two-byte UTF-8 character.
    assert!(parse_take_jsonl(&partial, false).is_err());
    let recovered = parse_take_jsonl(&partial, true).unwrap();
    assert_eq!(recovered.end_step, 16);

    let launch = json!({
        "at": 17,
        "label": "Lead",
        "change": {"op": "launch", "lane": 1, "entry": {"node": 2}}
    });
    let broken = format!("{marked}{launch}\n");
    let error = parse_take_jsonl(broken.as_bytes(), true).unwrap_err();
    assert!(format!("{error:#}").contains("missing lane"));
}

#[test]
fn a_running_session_can_restore_only_what_an_interrupted_one_left() {
    let dir = tempfile::tempdir().unwrap();
    let session = SessionDir::at(dir.path().join("session"));
    let open = || SessionRecovery::open(session.acquire_lock()?);
    let flags = LiveFlags::default();
    let song = |bpm: f64| {
        let mut project = Project::demo();
        project.bpm = cadence_core::domain::Bpm::new(bpm).unwrap();
        project
    };
    open().unwrap().start(&song(151.0), &flags).unwrap();

    let mut running = open().unwrap();
    let own = running.start(&song(163.0), &flags).unwrap();
    assert!(
        open().is_err(),
        "a second owner could reach this session's snapshot"
    );
    let (restored, work) = running.restore().unwrap().unwrap();
    assert_eq!(work.project.bpm.as_f64(), 151.0);
    assert!(running.restore().unwrap().is_none());
    restored.remove();
    own.remove();
    drop(running);

    // Deleting an interrupted snapshot by hand lets this session reuse its name.
    let path = session.next_recovery_path().unwrap();
    open().unwrap().start(&song(151.0), &flags).unwrap();
    let mut running = open().unwrap();
    fs::remove_file(&path).unwrap();
    running.start(&song(163.0), &flags).unwrap();
    assert!(path.is_file());
    assert!(running.restore().unwrap().is_none());
}
