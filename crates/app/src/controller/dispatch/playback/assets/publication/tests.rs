use super::*;
use crate::drafts::WorkflowKind;
use crate::file_hub::SaveRow;
use crate::pointer::SheetOp;
use crate::FileLookup;
use crate::StudioCommand;
use crate::{DocumentPath, KeyStep, LiveFlags, MemoryHostIo, Project, RackRef, SampleLibrary};

const ROOT: &str = "/studio";
const SONG: &str = "/studio/song.json";
const PRESET: &str = "/studio/presets/night.preset.json";
const PROFILE: &str = "/studio/my-rig.midi.json";

fn session() -> (App, Arc<MemoryHostIo>, Id) {
    let io = Arc::new(MemoryHostIo::new(ROOT));
    let project = Project::demo();
    let rack = project.voice_racks().next().unwrap().id;
    let mut app = App::with_host_io(
        project,
        LiveFlags::default(),
        DocumentPath::Opened(SONG.into()),
        SampleLibrary::empty_virtual(ROOT.into()),
        io.clone(),
    )
    .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    (app, io, rack)
}

fn edit_path(app: &mut App, path: &str) {
    app.press_keys([
        KeyStep::stroke("e"),
        KeyStep::stroke("Ctrl+u"),
        KeyStep::text(path),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
}

#[test]
fn file_hub_preset_confirmation_is_bound_to_the_authorized_file_and_durable_rack() {
    let (mut app, io, rack) = session();
    let original = app.document().project().clone();
    io.insert_file(PRESET, b"existing file");
    app.press_keys(["Ctrl+Shift+S", "Down", "Down", "Down"])
        .unwrap();
    edit_path(&mut app, PRESET);
    app.press_keys(["Enter"]).unwrap();
    let (title, prompt) = app
        .projection(&Default::default())
        .confirm_prompt()
        .unwrap();
    assert!(title.contains("RACK PRESET"));
    assert!(prompt.contains("night.preset.json") && prompt.contains("/studio/presets"));
    assert!(prompt.contains(&original.rack(rack).unwrap().name));
    let stale = app
        .overlay_stamp()
        .unwrap()
        .respond(SheetOp::ActivateButton(0));
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(
        app.editor()
            .overlays()
            .file_hub()
            .unwrap()
            .path_for(SaveRow::Preset, app.document()),
        Path::new(PRESET)
    );
    assert_eq!(io.read_file(PRESET).unwrap(), b"existing file");
    app.press_keys(["Enter"]).unwrap();
    app.pointer_overlay(stale).unwrap();
    assert!(app.bindings().confirming());
    io.insert_file(PRESET, b"changed outside editor");
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(io.read_file(PRESET).unwrap(), b"changed outside editor");

    app.press_keys(["Enter"]).unwrap();
    app.author(crate::ScoreEdit::SetTempo { bpm: 146.0 })
        .unwrap();
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &original);
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(io.read_file(PRESET).unwrap(), b"changed outside editor");

    app.press_keys(["Enter"]).unwrap();
    let current = app
        .overlay_stamp()
        .unwrap()
        .respond(SheetOp::ActivateButton(0));
    app.pointer_overlay(current).unwrap();
    assert_eq!(
        io.saved_preset(PRESET).unwrap().name,
        original.rack(rack).unwrap().name
    );
    assert_eq!(app.document().project(), &original);
    assert_eq!(app.bindings().mode_name(), "FILES");
}

#[test]
fn save_preset_keeps_draft_and_origin_on_cancel_or_failed_replacement() {
    let (mut app, io, rack) = session();
    let graph = app.document().project().clone();
    let prior = RackPreset::new("Old", None, cadence_core::rack::RackPatch::default_synth());
    io.insert_preset(PRESET, prior.clone());
    app.studio(crate::StudioCommand::Workflow(WorkflowKind::SavePreset(
        rack,
    )))
    .unwrap();
    app.press_keys([KeyStep::text("Night"), KeyStep::stroke("Ctrl+Enter")])
        .unwrap();
    assert!(app.bindings().confirming());
    app.press_keys(["Esc"]).unwrap();
    let draft = app.editor().overlays().workflow().unwrap().clone();
    assert!(app
        .editor()
        .overlays()
        .properties()
        .unwrap()
        .origin
        .is_some());
    assert_eq!(io.saved_preset(PRESET).unwrap(), prior);

    app.press_keys(["Ctrl+Enter"]).unwrap();
    io.insert_file(PRESET, b"other writer");
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(io.read_file(PRESET).unwrap(), b"other writer");
    assert_eq!(app.editor().overlays().workflow(), Some(&draft));
    assert!(app
        .editor()
        .overlays()
        .properties()
        .unwrap()
        .origin
        .is_some());
    app.press_keys(["Ctrl+Enter", "y"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(io.saved_preset(PRESET).unwrap().name, "Night");
    assert_eq!(app.document().project(), &graph);
    assert!(!app.document().dirty());
}

#[test]
fn midi_confirmation_expires_on_profile_switch_even_when_the_original_is_restored() {
    let (mut app, io, _) = session();
    let original = app.midi_surface().profile();
    let previous = MidiProfile::by_id("minilab3_daw");
    io.insert_midi_profile(PROFILE, previous.clone());
    app.studio(crate::StudioCommand::FileHub(
        crate::FileHubTarget::SaveMidiProfile,
    ))
    .unwrap();
    edit_path(&mut app, PROFILE);
    app.press_keys(["Enter"]).unwrap();
    let (title, message) = app
        .projection(&Default::default())
        .confirm_prompt()
        .unwrap();
    assert!(title.contains("MIDI PROFILE") && message.contains("my-rig.midi.json"));
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(
        app.editor()
            .overlays()
            .file_hub()
            .unwrap()
            .path_for(SaveRow::MidiProfile, app.document()),
        Path::new(PROFILE)
    );
    assert!(app.config().midi_profile_path.is_none());
    assert_eq!(io.saved_midi_profile(PROFILE).unwrap(), previous);
    app.press_keys(["Enter"]).unwrap();
    app.hardware(crate::HardwareOp::SetMidiProfile {
        profile: previous.id.clone(),
    })
    .unwrap();
    app.hardware(crate::HardwareOp::SetMidiProfile {
        profile: original.id.clone(),
    })
    .unwrap();
    assert_eq!(app.midi_surface().profile(), original);
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(io.saved_midi_profile(PROFILE).unwrap(), previous);
    assert!(app.config().midi_profile_path.is_none());
    app.press_keys(["Enter", "y"]).unwrap();
    assert_eq!(io.saved_midi_profile(PROFILE).unwrap(), original);
    assert_eq!(
        app.config().midi_profile_path.as_deref(),
        Some(Path::new(PROFILE))
    );
    assert!(!app.document().dirty());
}

#[test]
fn blocked_profile_write_preserves_preferences_and_can_be_retried() {
    let (mut app, io, _) = session();
    let before = app.midi_surface().profile();
    let config = app.config().clone();
    io.insert_file("/studio/blocked", b"not a directory");
    app.studio(crate::StudioCommand::FileHub(
        crate::FileHubTarget::SaveMidiProfile,
    ))
    .unwrap();
    edit_path(&mut app, "/studio/blocked/new.midi.json");
    assert!(app.press_keys(["Enter"]).is_err());
    assert_eq!(app.config(), &config);
    assert_eq!(app.midi_surface().profile(), before);
    assert!(io.saved_config().is_none());
    assert_eq!(app.bindings().mode_name(), "FILES");

    edit_path(&mut app, "/studio/config.json");
    assert!(app.press_keys(["Enter"]).is_err());
    assert_eq!(app.config(), &config);
    assert!(io.saved_midi_profile("/studio/config.json").is_none());
    edit_path(&mut app, PROFILE);
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(io.saved_midi_profile(PROFILE).unwrap(), before);
}

#[test]
fn explicit_preset_destination_does_not_grant_authority_over_project_config_or_factory() {
    let (mut app, io, rack) = session();
    io.set_bundled_root("/install");
    let save = |app: &mut App, path: &str| {
        app.session(crate::SessionOp::SavePreset {
            rack,
            path: path.into(),
        })
    };
    for path in [SONG, "/studio/config.json", "/install/presets/kit.json"] {
        io.insert_file(path, b"protected");
        assert!(save(&mut app, path).is_err());
        assert_eq!(io.read_file(path).unwrap(), b"protected");
    }
    assert!(save(&mut app, "../install/other/../presets/new.json").is_err());
    assert!(!io.exists(Path::new("/install/presets/new.json")));
    io.insert_file(PRESET, b"prior voice");
    save(&mut app, PRESET).unwrap();
    assert!(io.saved_preset(PRESET).is_some());
    assert!(!app.bindings().confirming());
    save(&mut app, "/install/examples/song/presets/voice.json").unwrap();
}

#[test]
fn project_saves_protect_the_settings_and_factory_files() {
    let (mut app, io, _) = session();
    io.set_bundled_root("/install");
    for name in ["/studio/config.json", "/install/presets/factory.json"] {
        io.insert_file(name, b"protected");
        assert!(app
            .session(crate::SessionOp::Save { path: name.into() })
            .is_err());
        assert_eq!(io.read_file(name).unwrap(), b"protected");
        assert_eq!(app.document().current_save_path(), Some(Path::new(SONG)));
    }
}

#[test]
fn take_export_rejects_session_files_and_preserves_the_recording_for_retry() {
    let (mut app, io, _) = session();
    app.live(crate::LiveOp::set_take_armed(true)).unwrap();
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.live(crate::LiveOp::Advance { steps: 16 }).unwrap();
    app.live(crate::LiveOp::Stop).unwrap();
    let before = app.playback().current_take().unwrap();
    for path in [SONG, "/studio/config.json"] {
        io.insert_file(path, b"protected");
        assert!(app
            .session(crate::SessionOp::SaveTake {
                path: Some(path.into())
            })
            .is_err());
        assert_eq!(io.read_file(path).unwrap(), b"protected");
    }
    let output = "/studio/session.take.jsonl";
    app.session(crate::SessionOp::SaveTake {
        path: Some(output.into()),
    })
    .unwrap();
    let saved = io.saved_take(output).unwrap();
    assert_eq!(saved.end_step, before.end_step);
    assert_eq!(saved.header.project, before.header.project);
    assert_eq!(saved.events.len(), before.events.len());
}
