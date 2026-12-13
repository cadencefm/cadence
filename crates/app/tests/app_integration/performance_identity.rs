use cadence_app::keys::{KeyCode, KeyEvent, KeyModifiers};
use cadence_app::{workflow::SoundChoice, App, MaterialEdit, PlacedSound};
use cadence_core::{
    material::{Node, NodeBody, PhaseMode, Project, VoiceSlots},
    music::NoteEvent,
    rack::RackTemplate,
};

fn app() -> App {
    let mut a = App::with_host_io(
        Project::empty(),
        cadence_core::mixer::LiveFlags::default(),
        cadence_app::DocumentPath::Opened("unused.json".into()),
        cadence_core::sampler::SampleLibrary::from_roots_only(&[], None),
        crate::common::test_os_host_io(),
    )
    .unwrap();
    a.author(cadence_app::ScoreEdit::PlacedLane {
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
    if !a.bindings().jamming() {
        a.studio(cadence_app::StudioCommand::ToggleJam).unwrap();
    }
    let out = a
        .key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE))
        .unwrap();
    assert!(matches!(
        out.live_notes.as_slice(),
        [cadence_app::LiveNoteEvent::On(_)]
    ));
}

fn create_node() -> MaterialEdit {
    MaterialEdit::CreateNode {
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
    a.author(create_node()).unwrap();
    let id = a.document().project().nodes.last().unwrap().id;
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    a.author(create_node()).unwrap();
    assert!(a.document().project().nodes.last().unwrap().id > id);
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
        &path,
        &other,
        &cadence_core::material::LiveFlags::default(),
    )
    .unwrap();
    a.session(cadence_app::SessionOp::Open { path }).unwrap();
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    a.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("After load".into()),
        body: NodeBody::Notes {
            length_steps: 1,
            events: Vec::new(),
        },
    })
    .unwrap();
    assert!(a.document().project().nodes.last().unwrap().id > 1000);
}

#[test]
fn document_boundaries_release_input_and_reset_but_ordinary_edits_preserve_transport() {
    let mut a = app();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("same-ids.json");
    let mut other = a.document().project().clone();
    other.title = cadence_core::domain::SongName::parse("Other project").unwrap();
    cadence_formats::project::save_document(
        &path,
        &other,
        &cadence_core::material::LiveFlags::default(),
    )
    .unwrap();
    hold_note(&mut a);
    let load = a
        .session(cadence_app::SessionOp::Open { path: path.clone() })
        .unwrap();
    assert!(load.changed && load.project_boundary);
    assert!(matches!(
        load.live_notes.as_slice(),
        [cadence_app::LiveNoteEvent::Off(_)]
    ));
    assert!(a.window_lost_focus(false).live_notes.is_empty());
    assert!(load
        .transport
        .contains(&cadence_core::runtime::TransportIntent::Reset { step: 0 }));
    a.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    let ordinary = a.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(!ordinary.project_boundary);
    hold_note(&mut a);
    let across = a.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(across.project_boundary);
    assert!(matches!(
        across.live_notes.as_slice(),
        [cadence_app::LiveNoteEvent::Off(_)]
    ));
    assert!(across
        .transport
        .contains(&cadence_core::runtime::TransportIntent::Reset { step: 0 }));
    assert!(
        a.author(cadence_app::HistoryStep::Redo)
            .unwrap()
            .project_boundary
    );
    assert!(
        a.session(cadence_app::SessionOp::Open { path })
            .unwrap()
            .project_boundary
    );
}

#[test]
fn rejected_load_and_exhausted_ids_leave_score_and_input_unchanged() {
    let mut a = app();
    hold_note(&mut a);
    let before = a.document().project().clone();
    let revision = a.document().revision();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bad.json");
    std::fs::write(&path, b"{invalid}").unwrap();
    assert!(a.session(cadence_app::SessionOp::Open { path }).is_err());
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    assert!(matches!(
        a.window_lost_focus(false).live_notes.as_slice(),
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
    assert!(exhausted.author(create_node()).is_err());
    assert_eq!(exhausted.document().project(), &p);
}
