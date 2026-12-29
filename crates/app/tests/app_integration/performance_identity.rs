use cadence_app::keys::{KeyCode, KeyEvent, KeyModifiers};
use cadence_app::{workflow::SoundChoice, Action, App, PlacedSound};
use cadence_core::store::Destination;
use cadence_core::{
    material::{Node, NodeBody, PhaseMode, Project, VoiceSlots},
    music::NoteEvent,
    rack::RackTemplate,
};

fn app() -> App {
    let mut a = App::with_host_io(
        Project::empty(),
        cadence_core::mixer::LiveFlags::default(),
        "unused.json".into(),
        cadence_core::sampler::SampleLibrary::from_roots_only(&[], None),
        crate::common::test_os_host_io(),
    )
    .unwrap();
    a.apply(Action::PlacedLane {
        name: "Tone".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 1,
        events: vec![NoteEvent::degree(0, 1)],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    a
}

fn hold_note(a: &mut App) {
    if !a.is_jam() {
        a.set_jam_mode(true);
    }
    let out = a
        .handle_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE))
        .unwrap();
    assert!(matches!(
        out.live_notes.as_slice(),
        [cadence_app::LiveNoteEvent::On(_)]
    ));
}

fn create_node() -> Action {
    Action::CreateNode {
        name: Some("Another".into()),
        body: NodeBody::Notes {
            length_steps: 1,
            events: Vec::new(),
        },
    }
}

#[test]
fn ids_are_never_reused_after_undo_or_loaded_project_history() {
    let mut a = app();
    a.apply(create_node()).unwrap();
    let id = a.project().nodes.last().unwrap().id;
    a.apply(Action::Undo).unwrap();
    a.apply(create_node()).unwrap();
    assert!(a.project().nodes.last().unwrap().id > id);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("other.json");
    let mut other = Project::empty();
    other.nodes.push(Node::named(
        1000,
        "High",
        NodeBody::Notes {
            length_steps: 1,
            events: Vec::new(),
        },
    ));
    cadence_formats::project::save_document(
        &Destination::unused(&path),
        &other,
        &cadence_core::material::LiveFlags::default(),
    )
    .unwrap();
    a.apply(Action::Load { path }).unwrap();
    assert!(a.press_keys(["y"]).unwrap()[0].project_boundary);
    a.apply(Action::Undo).unwrap();
    a.apply(Action::CreateNode {
        name: Some("After load".into()),
        body: NodeBody::Notes {
            length_steps: 1,
            events: Vec::new(),
        },
    })
    .unwrap();
    assert!(a.project().nodes.last().unwrap().id > 1000);
}

#[test]
fn document_boundaries_release_input_and_reset_but_ordinary_edits_preserve_transport() {
    let mut a = app();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("same-ids.json");
    let mut other = a.project().clone();
    other.title = cadence_core::domain::SongName::parse("Other project").unwrap();
    cadence_formats::project::save_document(
        &Destination::unused(&path),
        &other,
        &cadence_core::material::LiveFlags::default(),
    )
    .unwrap();
    hold_note(&mut a);
    let request = a.apply(Action::Load { path: path.clone() }).unwrap();
    assert!(!request.project_boundary && request.live_notes.is_empty());
    assert!(a.project_replacement_pending());
    let load = a.press_keys(["y"]).unwrap().pop().unwrap();
    assert!(load.changed && load.project_boundary);
    assert!(matches!(
        load.live_notes.as_slice(),
        [cadence_app::LiveNoteEvent::Off(_)]
    ));
    assert!(a.release_held().live_notes.is_empty());
    assert!(load
        .transport
        .contains(&cadence_core::runtime::TransportIntent::Reset { step: 0 }));
    a.apply(Action::SetTempo { bpm: 140.0 }).unwrap();
    let ordinary = a.apply(Action::Undo).unwrap();
    assert!(!ordinary.project_boundary);
    hold_note(&mut a);
    let empty = a.apply(Action::Undo).unwrap();
    assert!(!empty.changed && !empty.project_boundary);
    assert!(empty.transport.is_empty() && empty.live_notes.is_empty());
    assert_eq!(a.project(), &other);
    assert!(!a.dirty());
    assert!(matches!(
        a.release_held().live_notes.as_slice(),
        [cadence_app::LiveNoteEvent::Off(_)]
    ));
    let redo = a.apply(Action::Redo).unwrap();
    assert!(redo.changed && !redo.project_boundary);
    assert_eq!(a.project().bpm.as_f64(), 140.0);
    assert!(a.dirty());
    a.apply(Action::Undo).unwrap();
    assert!(a.apply(Action::Load { path }).unwrap().project_boundary);
    assert!(!a.apply(Action::Redo).unwrap().changed);
}

#[test]
fn rejected_load_and_exhausted_ids_leave_score_and_input_unchanged() {
    let mut a = app();
    hold_note(&mut a);
    let before = a.project().clone();
    let revision = a.revision();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bad.json");
    std::fs::write(&path, b"{invalid}").unwrap();
    assert!(a.apply(Action::Load { path }).is_err());
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
    assert!(matches!(
        a.release_held().live_notes.as_slice(),
        [cadence_app::LiveNoteEvent::Off(_)]
    ));
    let mut p = Project::empty();
    p.nodes.push(Node::named(
        u64::MAX,
        "Last",
        NodeBody::Notes {
            length_steps: 1,
            events: Vec::new(),
        },
    ));
    let mut exhausted = App::new_in_memory(p.clone(), "unused.json".into()).unwrap();
    assert!(exhausted.apply(create_node()).is_err());
    assert_eq!(exhausted.project(), &p);
}
