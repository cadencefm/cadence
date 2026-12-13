use super::*;
use crate::pointer::SheetOp;
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::mixer::FilterPatch;

const FILTER: Id = 1;
const SONG: &str = "/studio/song";
const LOCAL: &str = "/studio/song/presets/filter_grooves.json";
const CUSTOM: &str = "/studio/song/presets/custom.grooves.json";
const EXTERNAL: &str = "/library/other.grooves.json";

fn bank(slots: &[(u8, u8)]) -> FilterGrooveCatalog {
    FilterGrooveCatalog::from_grooves(
        slots
            .iter()
            .map(|&(id, level)| FilterEnvPreset {
                name: format!("{id:02} Pulse"),
                category: "Beats".into(),
                steps: vec![level],
                ..FilterEnvPreset::neutral(id)
            })
            .collect(),
    )
    .unwrap()
}

fn session(io: &Arc<MemoryHostIo>, root: &str) -> App {
    let mut project = Project::empty();
    project.master.chain.push(EffectDevice {
        id: FILTER,
        name: "Pulse filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch {
            env_pattern: 7,
            env_amount: 2.0,
            ..FilterPatch::default()
        }),
    });
    App::with_host_io(
        project,
        LiveFlags::default(),
        DocumentPath::Opened(Path::new(root).join("song.json")),
        SampleLibrary::empty_virtual(root.into()),
        io.clone(),
    )
    .unwrap()
}

fn enter_name(app: &mut App, name: &str) {
    app.press_keys([
        KeyStep::stroke("Ctrl+u"),
        KeyStep::text(name),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
}

#[test]
fn rejected_edit_preserves_the_heard_groove_and_load_is_one_undo() {
    let io = Arc::new(MemoryHostIo::new(SONG));
    io.insert_filter_grooves_file(LOCAL, bank(&[(7, 77), (19, 103)]));
    let mut app = session(&io, SONG);
    let original = app.project().clone();
    app.apply(crate::StudioCommand::BrowseFilterGrooves(Some(FILTER)))
        .unwrap();
    app.press_key("Down").unwrap();
    let trial = app.project().clone();
    let window = app.audio_project().clone();
    assert_ne!(trial, original);
    assert!(app.apply(Action::DeleteEffect { device: 999 }).is_err());
    assert_eq!(app.project(), &trial);
    assert_eq!(app.audio_project(), &window);
    assert_eq!(app.durable_document().project(), &original);
    app.press_key("Enter").unwrap();
    assert_eq!(app.project(), &trial);
    assert_eq!(app.revision(), 1);
    assert!(!app.has_preview_browser());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
}

#[test]
fn exporting_an_imported_groove_does_not_copy_or_activate_a_bank() {
    let io = Arc::new(MemoryHostIo::new(SONG));
    let local = bank(&[(7, 77)]);
    let external = bank(&[(7, 53), (19, 103)]);
    io.insert_filter_grooves_file(LOCAL, local.clone());
    io.insert_filter_grooves_file(EXTERNAL, external.clone());
    let mut app = session(&io, SONG);
    app.apply(Action::LoadGrooveBank {
        path: EXTERNAL.into(),
    })
    .unwrap();
    let before = app.project().clone();
    let audio = app.audio_project().clone();
    let revision = app.revision();
    app.apply(crate::StudioCommand::BrowseFilterGrooves(Some(FILTER)))
        .unwrap();
    app.press_keys(["Down", "s"]).unwrap();
    assert_eq!(
        app.value_input_view().unwrap().subtitle,
        "presets/custom.grooves.json"
    );
    assert!(app.status().contains(CUSTOM));
    enter_name(&mut app, "Answer");
    assert!(app.status().contains(CUSTOM));
    let written = io.saved_filter_grooves(CUSTOM).unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written.compiled(0), external.compiled(7));
    assert_eq!(
        io.saved_filter_grooves(EXTERNAL).unwrap().grooves(),
        external.grooves()
    );
    assert_eq!(
        io.saved_filter_grooves(LOCAL).unwrap().grooves(),
        local.grooves()
    );
    assert_eq!(app.project(), &before);
    assert_eq!(app.audio_project(), &audio);
    assert_eq!(
        app.filter_grooves().source_path(),
        Some(Path::new(EXTERNAL))
    );
    assert_eq!(app.revision(), revision);
    let reopened = session(&io, SONG);
    assert_eq!(reopened.filter_grooves().grooves(), local.grooves());
}

#[test]
fn adding_to_an_existing_project_bank_requires_the_current_confirmation() {
    let io = Arc::new(MemoryHostIo::new(SONG));
    let local = bank(&[(7, 67), (9, 98)]);
    io.insert_filter_grooves_file(LOCAL, local.clone());
    let mut app = session(&io, SONG);
    app.begin_save_filter_groove(FILTER).unwrap();
    assert_eq!(
        app.value_input_view().unwrap().subtitle,
        "presets/filter_grooves.json"
    );
    assert!(app.status().contains(LOCAL));
    enter_name(&mut app, "22 Reply");
    let (_, prompt) = app.confirm_prompt().unwrap();
    assert!(prompt.starts_with("presets/filter_grooves.json\nAdd slot 22"));
    assert!(prompt.contains("22 Reply"));
    let stale = app
        .overlay_stamp()
        .unwrap()
        .respond(SheetOp::ActivateButton(0));
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.value_input_view().unwrap().input, "22 Reply");
    assert_eq!(
        io.saved_filter_grooves(LOCAL).unwrap().grooves(),
        local.grooves()
    );
    app.press_keys(["Enter"]).unwrap();
    app.apply_pointer_op(stale).unwrap();
    assert!(app.in_confirm_mode());
    assert_eq!(
        io.saved_filter_grooves(LOCAL).unwrap().grooves(),
        local.grooves()
    );
    app.apply_pointer_op(
        app.overlay_stamp()
            .unwrap()
            .respond(SheetOp::ActivateButton(0)),
    )
    .unwrap();
    assert!(!app.in_confirm_mode() && !app.is_value_input());
    let updated = io.saved_filter_grooves(LOCAL).unwrap();
    assert_eq!(updated.len(), 3);
    assert_eq!(updated.get(7), local.get(7));
    assert_eq!(updated.get(9), local.get(9));
    assert_eq!(updated.compiled(22), local.compiled(7));
    assert_eq!(app.filter_grooves().grooves(), local.grooves());
    assert!(!app.dirty());

    // Replacing a slot also leaves the running bank and every reference alone.
    app.begin_save_filter_groove(FILTER).unwrap();
    let name = format!("Counter {}", "Pulse ".repeat(9));
    enter_name(&mut app, &format!("9 {name}"));
    let (_, prompt) = app.confirm_prompt().unwrap();
    assert!(prompt.starts_with("presets/filter_grooves.json\nReplace slot 09"));
    assert!(prompt.contains("09 Pulse") && prompt.contains(name.trim()));
    app.press_keys(["y"]).unwrap();
    assert_eq!(
        io.saved_filter_grooves(LOCAL).unwrap().compiled(9),
        local.compiled(7)
    );
    assert_eq!(
        app.audio_project().mixer.resolve_filter_groove(9),
        local.compiled(9)
    );
    assert!(!app.dirty());
}

#[test]
fn changed_source_or_destination_invalidates_a_pending_replacement() {
    let io = Arc::new(MemoryHostIo::new(SONG));
    let local = bank(&[(7, 117)]);
    let changed = bank(&[(7, 28)]);
    io.insert_filter_grooves_file(LOCAL, local.clone());
    let mut app = session(&io, SONG);
    app.begin_save_filter_groove(FILTER).unwrap();
    enter_name(&mut app, "Counter");
    io.insert_filter_grooves_file(LOCAL, changed.clone());
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(
        io.saved_filter_grooves(LOCAL).unwrap().grooves(),
        changed.grooves()
    );
    assert_eq!(app.filter_grooves().grooves(), local.grooves());
    assert!(!app.dirty());
    app.press_keys(["Esc"]).unwrap();

    app.begin_save_filter_groove(FILTER).unwrap();
    enter_name(&mut app, "Reply");
    app.apply(Action::SetTempo { bpm: 153.0 }).unwrap();
    app.apply(Action::Undo).unwrap();
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(
        io.saved_filter_grooves(LOCAL).unwrap().grooves(),
        changed.grooves()
    );
    app.press_keys(["Esc"]).unwrap();

    app.begin_save_filter_groove(FILTER).unwrap();
    enter_name(&mut app, "Reply");
    app.apply(Action::ReloadGrooveBank).unwrap();
    io.insert_filter_grooves_file(EXTERNAL, local);
    app.apply(Action::LoadGrooveBank {
        path: EXTERNAL.into(),
    })
    .unwrap();
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(
        io.saved_filter_grooves(LOCAL).unwrap().grooves(),
        changed.grooves()
    );
}

#[test]
fn new_bank_collision_and_malformed_input_leave_audio_and_files_untouched() {
    let io = Arc::new(MemoryHostIo::new(SONG));
    io.set_filter_grooves(bank(&[(7, 47)]));
    let mut app = session(&io, SONG);
    let before = app.audio_project().clone();
    app.begin_save_filter_groove(FILTER).unwrap();
    enter_name(&mut app, "128 Invalid");
    assert!(app.value_input_view().unwrap().error.is_some());
    assert!(!io.exists(Path::new(CUSTOM)));
    io.insert_file(CUSTOM, b"unrelated");
    enter_name(&mut app, "Reply");
    assert!(app.value_input_view().unwrap().error.is_some());
    app.press_keys(["Esc"]).unwrap();
    assert!(app.begin_save_filter_groove(FILTER).is_err());
    assert_eq!(io.read_file(CUSTOM).unwrap(), b"unrelated");
    assert_eq!(app.audio_project(), &before);
    assert!(!app.dirty());
}

#[test]
fn bundled_presets_and_missing_slots_cannot_be_exported_as_local_grooves() {
    let io = Arc::new(MemoryHostIo::new("/studio"));
    io.set_bundled_root("/studio");
    io.insert_filter_grooves_file("/studio/presets/filter_grooves.json", bank(&[(7, 63)]));
    let mut app = session(&io, "/studio");
    assert!(app.begin_save_filter_groove(FILTER).is_err());
    assert_eq!(io.file_paths().len(), 1);

    let mut example = session(&io, "/studio/examples/track");
    io.set_filter_grooves(bank(&[(3, 17)]));
    example.apply(Action::ReloadGrooveBank).unwrap();
    assert!(example.begin_save_filter_groove(FILTER).is_err());
    io.set_filter_grooves(bank(&[(7, 49)]));
    example.apply(Action::ReloadGrooveBank).unwrap();
    example.begin_save_filter_groove(FILTER).unwrap();
    enter_name(&mut example, "Call");
    assert_eq!(
        io.saved_filter_grooves("/studio/examples/track/presets/custom.grooves.json")
            .unwrap()
            .len(),
        1
    );
}
