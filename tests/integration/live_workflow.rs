//! Performing over the arrangement through the real application session.
use cadence_app::pointer::{ViewportOp, ViewportTarget};
use cadence_app::StudioCommand;
use cadence_app::{App, KeyStep, StageChoice};
use cadence_core::domain::Velocity;
use cadence_core::{
    material::{
        Boundary, Edit, EditTiming, Id, Launchable, LiveFlags, Node, NodeBody, PhaseMode, Project,
        Section, SectionInstance,
    },
    music::NoteEvent,
    take::Take,
};
use cadence_engine::audio::render_schedule_report;

use cadence_formats::take::load_take;

fn app() -> App {
    let mut app = crate::common::app_with_os_io(
        Project::demo(),
        "unused.json".into(),
        cadence_core::sampler::SampleLibrary::from_roots_only(&[], None),
    );
    let drums = lane(&app, "Drums");
    let pulse = node(&app, "Pulse");
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: drums,
        entry: Launchable {
            node: pulse,
            phase: PhaseMode::Restart,
            offset_steps: 0,
        },
    })
    .unwrap();
    app
}

fn lane(app: &App, name: &str) -> Id {
    app.document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == name)
        .unwrap()
        .id
}

fn launchable(app: &App, lane_name: &str, index: usize) -> Launchable {
    app.document()
        .project()
        .lane(lane(app, lane_name))
        .unwrap()
        .launch[index]
}

fn node(app: &App, name: &str) -> Id {
    app.document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some(name))
        .unwrap()
        .id
}

fn playing_live(app: &mut App) {
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
}

fn advance(app: &mut App, steps: u64) {
    app.live(cadence_app::LiveOp::Advance { steps }).unwrap();
}

fn keys<I, S>(app: &mut App, sequence: I)
where
    I: IntoIterator<Item = S>,
    S: Into<KeyStep>,
{
    app.press_keys(sequence).unwrap();
}

#[test]
fn mute_and_solo_are_live_state_outside_undo_and_revision() {
    let mut app = app();
    let lead = lane(&app, "Lead");
    let revision = app.document().revision();
    app.live(cadence_app::LiveOp::set_lane_muted(lead, true))
        .unwrap();
    assert_eq!(
        app.document().revision(),
        revision,
        "mutes are not song revisions"
    );
    assert!(app.document().flags().lane_muted(lead));
    assert!(
        app.document().dirty(),
        "the saved project keeps how you left it"
    );
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    assert_eq!(app.document().revision(), revision + 1);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 136.0);
    assert!(
        app.document().flags().lane_muted(lead),
        "undo restores material, not live flags"
    );
    let rack = app.document().project().racks[0].id;
    app.live(cadence_app::LiveOp::set_rack_muted(
        cadence_core::mixer::RackRef::Rack(rack),
        true,
    ))
    .unwrap();
    assert_eq!(
        app.document().revision(),
        revision + 2,
        "undo is a revision; the mute is not"
    );
}

#[test]
fn launches_land_on_the_bar_and_a_late_press_joins_the_downbeat() {
    let mut app = app();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    advance(&mut app, 3);
    let bass_lane = lane(&app, "Bass");
    let bass = launchable(&app, "Bass", 0);
    app.live(cadence_app::LiveOp::Launch {
        lane: bass_lane,
        entry: bass,
        at: None,
    })
    .unwrap();
    assert_eq!(app.playback().performance().pending().len(), 1);
    assert_eq!(app.playback().performance().pending()[0].at, 16);
    advance(&mut app, 13);
    assert_eq!(
        app.playback().performance().pending().len(),
        1,
        "step 16 has not played yet"
    );
    advance(&mut app, 1);
    assert!(app.playback().performance().pending().is_empty());
    assert_eq!(
        app.playback()
            .performance()
            .lane_state(bass_lane)
            .unwrap()
            .anchor,
        16
    );
    // The downbeat just played: a press now still lands on it.
    let drums_lane = lane(&app, "Drums");
    let pulse = launchable(&app, "Drums", 0);
    app.live(cadence_app::LiveOp::Launch {
        lane: drums_lane,
        entry: pulse,
        at: None,
    })
    .unwrap();
    assert!(app.playback().performance().pending().is_empty());
    assert_eq!(
        app.playback()
            .performance()
            .lane_state(drums_lane)
            .unwrap()
            .anchor,
        16
    );
    // A count chooses a longer boundary for one launch.
    advance(&mut app, 4);
    let lead_lane = lane(&app, "Lead");
    let lead = launchable(&app, "Lead", 1);
    app.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: lead,
        at: Some(Boundary::Bars { count: 4 }),
    })
    .unwrap();
    assert_eq!(app.playback().performance().pending()[0].at, 64);
}

#[test]
fn a_launch_on_another_lane_keeps_a_lane_that_shares_its_instrument_playing() {
    let mut app = app();
    let lead_lane = lane(&app, "Lead");
    let saw_rack = app.document().project().lane(lead_lane).unwrap().rack;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "Lead Counter".into(),
        rack: saw_rack,
    })
    .unwrap();
    let counter_lane = lane(&app, "Lead Counter");
    assert_eq!(
        app.document().project().lane(counter_lane).unwrap().rack,
        saw_rack
    );
    let motif = node(&app, "Motif");
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: counter_lane,
        entry: Launchable::new(motif),
    })
    .unwrap();
    playing_live(&mut app);
    let moving = launchable(&app, "Lead", 1);
    let counter_motif = launchable(&app, "Lead Counter", 0);
    app.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: moving,
        at: None,
    })
    .unwrap();
    advance(&mut app, 17);
    assert!(app.playback().performance().lane_state(lead_lane).is_some());
    app.live(cadence_app::LiveOp::Launch {
        lane: counter_lane,
        entry: counter_motif,
        at: None,
    })
    .unwrap();
    advance(&mut app, 16);
    assert_eq!(
        app.playback()
            .performance()
            .lane_state(lead_lane)
            .unwrap()
            .entry,
        moving,
        "Lead and Lead Counter share the Saw, and both lanes keep playing"
    );
    assert_eq!(
        app.playback()
            .performance()
            .lane_state(counter_lane)
            .unwrap()
            .entry,
        counter_motif
    );
}

#[test]
fn edits_on_launch_timing_change_the_document_now_and_the_sound_on_the_bar() {
    let mut app = app();
    app.author(cadence_app::ScoreEdit::SetTiming {
        launch: None,
        edits: Some(EditTiming::Launch),
        late_tolerance_steps: None,
    })
    .unwrap();
    playing_live(&mut app);
    let lead_lane = lane(&app, "Lead");
    let moving_entry = launchable(&app, "Lead", 1);
    app.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: moving_entry,
        at: Some(Boundary::Now),
    })
    .unwrap();
    advance(&mut app, 70);
    let mut up = app.document().project().lane(lead_lane).unwrap().clone();
    up.voice.transpose = Some(12);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutLane { lane: up },
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .lane(lead_lane)
            .unwrap()
            .voice
            .transpose,
        Some(12)
    );
    assert_eq!(app.playback().performance().pending().len(), 1);
    assert_eq!(app.playback().performance().pending()[0].at, 80);
    let compiled = app.playback().audio_score();
    let saw = compiled.rack_index(1).unwrap();
    let reference = app.document().compiled();
    let mut checked = (false, false);
    for step in 70..112u64 {
        let live = compiled.event_for(saw, step);
        let song = reference.event_for(saw, step);
        if let (Some(live), Some(song)) = (live, song) {
            let shift = if step < 80 { 12 } else { 0 };
            assert_eq!(live.midi + shift, song.midi, "step {step}");
            if step < 80 {
                checked.0 = true
            } else {
                checked.1 = true
            }
        }
    }
    assert!(checked.0 && checked.1);
}

#[test]
fn home_ends_the_performance_and_returns_to_the_song() {
    let mut app = app();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    advance(&mut app, 3);
    let drums_lane = lane(&app, "Drums");
    let pulse = launchable(&app, "Drums", 0);
    app.live(cadence_app::LiveOp::Launch {
        lane: drums_lane,
        entry: pulse,
        at: None,
    })
    .unwrap();
    advance(&mut app, 40);
    assert_eq!(
        app.playback()
            .performance()
            .lane_state(drums_lane)
            .unwrap()
            .anchor,
        16
    );
    app.live(cadence_app::LiveOp::Stop).unwrap();
    assert!(!app.playback().overriding());
    assert!(!app.playback().playing());
    assert_eq!(app.playback().transport_step(), 0);
    assert!(
        app.playback().performance().active().is_empty(),
        "every lane plays the arrangement"
    );
}

#[test]
fn cues_preserve_overrides_and_audition_layers_cleanly_while_playing() {
    let mut app = app();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    advance(&mut app, 3);
    let drums_lane = lane(&app, "Drums");
    let pulse = launchable(&app, "Drums", 0);
    app.live(cadence_app::LiveOp::Launch {
        lane: drums_lane,
        entry: pulse,
        at: None,
    })
    .unwrap();
    advance(&mut app, 20);
    assert!(app.playback().overriding());
    let motif = app.document().project().nodes[0].id;
    let out = app
        .live(cadence_app::LiveOp::Audition {
            node: motif,
            length: None,
        })
        .unwrap();
    assert!(
        out.transport.is_empty(),
        "layered audition never seeks or stops"
    );
    let aud = app.playback().performance().audition.unwrap();
    assert!(!aud.solo, "audition while playing is layered");
    assert_eq!(aud.anchor, 32, "joins on the next launch boundary");
    assert!(app.playback().overriding(), "active overrides stay intact");

    // Cue preserves active overrides!
    app.live(cadence_app::LiveOp::CueSong {
        step: 64,
        play: true,
    })
    .unwrap();
    assert!(
        app.playback().overriding(),
        "cues preserve active overrides"
    );
    assert_eq!(app.playback().song_step_heard(), 64);
}

#[test]
fn jam_keys_launch_slots_and_toggle_lanes_over_the_arrangement() {
    let mut app = app();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    keys(&mut app, ["Ctrl+j"]);
    assert!(app.bindings().jamming());
    advance(&mut app, 4);
    keys(&mut app, ["w", "1"]);
    assert_eq!(app.playback().performance().pending().len(), 1);
    advance(&mut app, 16);
    assert!(app
        .playback()
        .performance()
        .lane_state(lane(&app, "Bass"))
        .is_some());
    keys(&mut app, ["w", "w"]);
    assert_eq!(
        app.playback().performance().pending().len(),
        1,
        "toggling a playing lane releases it"
    );
    advance(&mut app, 16);
    assert!(app
        .playback()
        .performance()
        .lane_state(lane(&app, "Bass"))
        .is_none());
    keys(&mut app, ["w", "w"]);
    advance(&mut app, 16);
    assert!(
        app.playback()
            .performance()
            .lane_state(lane(&app, "Bass"))
            .is_some(),
        "toggling again relaunches its last slot"
    );
    keys(&mut app, [cadence_app::KeyStep::text("e1q2")]);
    advance(&mut app, 16);
    assert_eq!(app.playback().performance().active().len(), 3);
    keys(&mut app, ["Alt+X"]);
    advance(&mut app, 16);
    assert!(
        app.playback().performance().active().is_empty(),
        "Alt-X releases every lane"
    );
    keys(&mut app, ["Esc"]);
    assert!(!app.bindings().jamming());
}

#[test]
fn a_take_replays_its_changes_and_renders_identically() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("set.take.jsonl");
    let mut app = app();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    let drums_lane = lane(&app, "Drums");
    let pulse = launchable(&app, "Drums", 0);
    app.live(cadence_app::LiveOp::Launch {
        lane: drums_lane,
        entry: pulse,
        at: Some(Boundary::Now),
    })
    .unwrap();
    advance(&mut app, 8);
    assert!(
        app.playback().takes().recording().is_some(),
        "playing automatically opens the always-running take journal"
    );
    let bass_lane = lane(&app, "Bass");
    let bass = launchable(&app, "Bass", 0);
    app.live(cadence_app::LiveOp::Launch {
        lane: bass_lane,
        entry: bass,
        at: None,
    })
    .unwrap();
    advance(&mut app, 24);
    let lead_lane = lane(&app, "Lead");
    let moving = launchable(&app, "Lead", 1);
    app.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: moving,
        at: None,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    advance(&mut app, 32);
    app.live(cadence_app::LiveOp::set_lane_muted(drums_lane, true))
        .unwrap();
    advance(&mut app, 16);
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(path.clone()),
    })
    .unwrap();
    let take = load_take(&path).unwrap();
    assert_eq!(take.header.start_step, 0);
    assert_eq!(take.end_step, app.playback().performance().next_step);
    assert!(take.events.len() >= 4);
    let states = take.states().unwrap();
    let last = &states.last().unwrap();
    assert_eq!(
        last.1.active.len(),
        app.playback().performance().active().len()
    );
    let scores = take.compile(1).unwrap();
    assert_eq!(
        scores.len(),
        2,
        "the tempo change needs its own engine score"
    );
    let render = |name: &str| {
        let out = folder.path().join(name);
        let schedule: Vec<_> = scores.iter().map(|(at, c)| (*at, c)).collect();
        let report = render_schedule_report(
            &schedule,
            take.header.start_step,
            take.steps() + 16,
            Vec::new(),
            &out,
            48_000,
            cadence_core::store::WriteMode::CreateNew,
        )
        .unwrap();
        (std::fs::read(out).unwrap(), report)
    };
    let (first, report) = render("a.wav");
    let (second, _) = render("b.wav");
    assert_eq!(first, second, "takes render deterministically");
    assert!(report.output.peak[0] > 0.01, "the take is audible");
    let _ = PhaseMode::Song;
}

#[test]
fn staging_collects_gestures_previews_them_and_fires_them_together() {
    let mut app = app();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    advance(&mut app, 4);
    // Alt-Enter starts staging; launches and mutes collect instead of landing.
    keys(&mut app, ["Alt+Enter", "Alt+q", "1", "Alt+w", "Alt+m"]);
    assert!(
        app.playback().performance().pending().is_empty(),
        "staged gestures do not land"
    );
    assert!(!app.document().flags().lane_muted(lane(&app, "Bass")));
    assert_eq!(app.playback().stage().changes().unwrap().len(), 2);
    keys(&mut app, ["Alt+Enter", "Enter"]);
    assert!(app.playback().stage().changes().is_none());
    assert!(app
        .playback()
        .performance()
        .pending()
        .iter()
        .all(|p| p.at == 16));
    advance(&mut app, 16);
    assert!(app
        .playback()
        .performance()
        .lane_state(lane(&app, "Lead"))
        .is_some());
    assert!(app.document().flags().lane_muted(lane(&app, "Bass")));
    // Discarding leaves the staged change unapplied.
    keys(&mut app, ["Alt+Enter", "Alt+w", "Alt+m"]);
    app.live(cadence_app::LiveOp::FinishStaging {
        choice: StageChoice::Discard,
    })
    .unwrap();
    assert!(app.playback().stage().changes().is_none());
    assert!(
        app.document().flags().lane_muted(lane(&app, "Bass")),
        "discarding leaves the staged unmute unapplied"
    );
}

#[test]
fn scripted_live_performance_lands_on_planned_bars_and_replays_deterministically() {
    let temp = tempfile::tempdir().unwrap();
    let proj_path = temp.path().join("project.json");
    let take_path = temp.path().join("set.take.jsonl");
    let repeat_take_path = temp.path().join("set_repeat.take.jsonl");

    // Self-contained synthetic 4-section, 3-lane, 10-node performance fixture.
    let mut fixture = Project::demo();
    fixture.title = cadence_core::domain::SongName::parse("Live Set Fixture").unwrap();
    fixture.timing.edits = EditTiming::Launch;
    let drive_id = fixture.max_id() + 1;
    let drive_events: Vec<NoteEvent> = (0..16u32)
        .step_by(2)
        .map(|step| NoteEvent::degree(step, 1).with_velocity(Velocity::new(0.9).unwrap()))
        .collect();
    fixture.nodes.push(Node::named(
        drive_id,
        "Drive",
        NodeBody::Notes {
            length_steps: 16,
            events: drive_events,
        },
    ));
    let drums_lane = fixture
        .lanes
        .iter_mut()
        .find(|l| l.name == "Drums")
        .unwrap();
    drums_lane.launch.push(Launchable {
        node: drive_id,
        phase: PhaseMode::Restart,
        offset_steps: 0,
    });
    fixture.sections = vec![
        Section::new(1, "Seed", 64),
        Section::new(2, "Pulse", 64),
        Section::new(3, "Current", 64),
        Section::new(4, "Landing", 64),
    ];
    fixture.instances = vec![
        SectionInstance::new(1, 1, 0),
        SectionInstance::new(2, 2, 64),
        SectionInstance::new(3, 3, 128),
        SectionInstance::new(4, 4, 192),
    ];
    fixture.validate().unwrap();

    let mut bytes = Vec::new();
    cadence_formats::project::write_document_json(&mut bytes, &fixture, &LiveFlags::default())
        .unwrap();
    std::fs::write(&proj_path, &bytes).unwrap();
    let loaded = cadence_formats::project::load_project(&proj_path).unwrap();
    assert_eq!(loaded, fixture);

    let harmony_id = loaded
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Harmony"))
        .unwrap()
        .id;
    let build_script = |out_take: &std::path::Path| {
        let out_json = serde_json::to_string(out_take).unwrap();
        format!(
            concat!(
                r#"{{"label":"Follow, loop Seed, and arm take recording","keys":["t","w","t","e","t","r","t"]}}"#,
                "\n",
                r#"{{"label":"Enter Jam and verify graph counts","keys":["Ctrl+j"],"expect":{{"mode":"JAM","nodes":10,"lanes":3,"sections":4,"instances":4,"launchables":5,"active_bpm":136.0}}}}"#,
                "\n",
                r#"{{"label":"Seed plays","keys":[{{"text":" "}}],"advance":"40 steps","expect":{{"playing":true,"step":40}}}}"#,
                "\n",
                r#"{{"label":"Pulse waits for Seed pass end (bar 5)","keys":["2"],"advance":"64 steps"}}"#,
                "\n",
                r#"{{"label":"Launch Drums eighth-note build on bar 8","keys":["e","2"],"advance":"32 steps","expect":{{"active":1}}}}"#,
                "\n",
                r#"{{"label":"Release Drums build on bar 10","keys":["e","e"],"advance":"16 steps","expect":{{"active":0}}}}"#,
                "\n",
                r#"{{"label":"Jump to Current on Pulse pass end (bar 13)","keys":["3"],"advance":"64 steps"}}"#,
                "\n",
                r#"{{"label":"Live harmony edit lands on bar 15","action":{{"op":"edit","edit":{{"op":"set_value","node":{harmony_id},"step":32,"value":4.0}}}},"advance":"32 steps"}}"#,
                "\n",
                r#"{{"label":"Mute Drums on bar 17","keys":["e","Alt+m"],"advance":"32 steps"}}"#,
                "\n",
                r#"{{"label":"Unmute Drums on bar 19","keys":["e","Alt+m"],"advance":"32 steps"}}"#,
                "\n",
                r#"{{"label":"Jump to Landing on Current pass end (bar 21)","keys":["4"],"advance":"64 steps"}}"#,
                "\n",
                r#"{{"label":"Undo harmony edit on bar 25","action":{{"op":"undo"}},"advance":"64 steps"}}"#,
                "\n",
                r#"{{"label":"Save take","action":{{"op":"save_take","path":{out_json}}}}}"#,
                "\n",
                r#"{{"label":"Stop, leave Jam, return home","keys":[{{"text":" "}},"Esc","Home"],"expect":{{"mode":"STUDIO","playing":false}}}}"#,
                "\n",
            ),
            harmony_id = harmony_id,
            out_json = out_json,
        )
    };

    let run_once = |out_take: &std::path::Path| -> Take {
        let project = cadence_formats::project::load_project(&proj_path).unwrap();
        let lib = cadence_core::sampler::SampleLibrary::from_roots_only(&[], Some(&proj_path));
        let mut app = crate::common::app_with_os_io(project, proj_path.clone(), lib);
        let script = build_script(out_take);
        cadence::host::replay_key_script_str(&mut app, &script).unwrap();
        load_take(out_take).unwrap()
    };

    let take = run_once(&take_path);
    let repeat = run_once(&repeat_take_path);
    let bars = |take: &Take| {
        take.events
            .iter()
            .map(|e| e.at / 16 + 1)
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        bars(&take),
        [5, 8, 10, 13, 15, 17, 19, 21, 25].into(),
        "every gesture lands on its planned bar"
    );
    assert_eq!(
        bars(&take),
        bars(&repeat),
        "replaying the script lands on identical bars"
    );
    assert_eq!(take.events.len(), repeat.events.len());
    let scores = take.compile(1).unwrap();
    let schedule: Vec<_> = scores.iter().map(|(at, c)| (*at, c)).collect();
    let wav_path = temp.path().join("set.wav");
    let report = render_schedule_report(
        &schedule,
        take.header.start_step,
        take.steps().min(128),
        Vec::new(),
        &wav_path,
        8_000,
        cadence_core::store::WriteMode::CreateNew,
    )
    .unwrap();
    assert!(report.output.peak[0] > 0.01, "recorded take is audible");
}

fn press(app: &mut App, c: char) -> cadence_app::Outcome {
    let key = cadence_app::keys::KeyEvent::new(
        cadence_app::keys::KeyCode::Char(c),
        cadence_app::keys::KeyModifiers::NONE,
    );
    app.key(cadence_app::DecodedKey {
        event: key,
        sustain: false,
    })
    .unwrap()
}

#[test]
fn the_alt_layer_launches_slots_from_compose_without_leaving_it() {
    let mut app = app();
    playing_live(&mut app);
    let motif = node(&app, "Motif");
    app.view(cadence_app::ViewOp::SelectNode { node: motif })
        .unwrap();
    keys(&mut app, ["c"]);
    assert_eq!(app.bindings().mode_name(), "COMPOSE");
    let cursor = app.editor().workspace().material_position().step();
    keys(&mut app, ["Alt+w", "1"]);
    assert_eq!(
        app.playback().performance().pending().len(),
        1,
        "Alt-w and then 1 launches Bass's first slot"
    );
    assert_eq!(app.bindings().mode_name(), "COMPOSE");
    assert_eq!(
        app.editor().workspace().material_position().step(),
        cursor,
        "the digit chose a slot, not a duration"
    );
}

#[test]
fn a_lane_key_then_a_note_plays_that_lane_and_caps_lock_only_accents() {
    let mut app = app();
    keys(&mut app, ["Ctrl+j"]);
    assert!(app.bindings().jamming());
    let selected = app.editor().workspace().selection().lane();
    keys(&mut app, ["w"]);
    let out = press(&mut app, 'z');
    let bass = app
        .document()
        .project()
        .lane(lane(&app, "Bass"))
        .map(|l| l.rack);
    let [cadence_app::LiveNoteEvent::On(note)] = out.live_notes.as_slice() else {
        panic!("expected a bass note")
    };
    assert_eq!(Some(note.rack_id), bass);
    assert!(note.velocity < 1.0);
    assert_eq!(
        app.editor().workspace().selection().lane(),
        selected,
        "naming a lane never moves the selection"
    );
    assert_eq!(app.editor().focused_lane(), Some(lane(&app, "Bass")));
    // With Caps Lock on, lane keys still name lanes and notes are accented.
    keys(&mut app, ["E"]);
    assert_eq!(app.editor().lane_layer(), Some(lane(&app, "Drums")));
    let out = press(&mut app, 'Z');
    let [cadence_app::LiveNoteEvent::On(note)] = out.live_notes.as_slice() else {
        panic!("expected an accented drum note")
    };
    assert_eq!(note.velocity, 1.0);
    assert_eq!(
        Some(note.rack_id),
        app.document()
            .project()
            .lane(lane(&app, "Drums"))
            .map(|l| l.rack)
    );
    keys(&mut app, ["Ctrl+Shift+J"]);
    assert!(!app.bindings().jamming());
}

#[test]
fn alt_chords_mute_named_lanes_and_alt_shift_acts_on_every_lane() {
    let mut app = app();
    let revision = app.document().revision();
    keys(&mut app, ["Alt+q", "Alt+m", "Alt+w", "Alt+m"]);
    assert!(app.document().flags().lane_muted(lane(&app, "Lead")));
    assert!(app.document().flags().lane_muted(lane(&app, "Bass")));
    keys(&mut app, ["Alt+M"]);
    assert!(app
        .document()
        .project()
        .lanes
        .iter()
        .all(|l| !app.document().flags().lane_muted(l.id)));
    keys(&mut app, ["Alt+e", "Alt+s"]);
    assert!(app.document().flags().lane_solo(lane(&app, "Drums")));
    keys(&mut app, ["Alt+S"]);
    assert!(app
        .document()
        .project()
        .lanes
        .iter()
        .all(|l| !app.document().flags().lane_solo(l.id)));
    assert_eq!(
        app.document().revision(),
        revision,
        "mutes and solos stay live state"
    );
}

#[test]
fn a_node_launched_while_the_song_plays_overrides_its_lane_over_the_arrangement() {
    let mut app = app();
    let lead = lane(&app, "Lead");
    let bass = lane(&app, "Bass");
    let motif_entry = launchable(&app, "Lead", 0);
    let motif_node = motif_entry.node;
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 69,
        next_step: 70,
        playing: true,
        pending: false,
        ..Default::default()
    });
    keys(&mut app, ["Alt+q", "1"]);
    assert_eq!(
        app.playback().performance().pending().len(),
        1,
        "the launch waits for its bar"
    );
    advance(&mut app, 16);
    assert!(
        app.playback().overriding(),
        "once landed, the launch overrides the arrangement"
    );
    assert_eq!(
        app.playback()
            .performance()
            .lane_state(lead)
            .map(|s| s.entry),
        Some(motif_entry)
    );
    let origins = |app: &App, lane: Id, from: u32| -> Vec<Id> {
        app.playback()
            .audio_score()
            .provenance
            .iter()
            .filter(|o| o.lane == lane && o.song_step >= from && o.song_step < from + 64)
            .map(|o| o.node)
            .collect()
    };
    let lead_now = origins(&app, lead, 80);
    assert!(!lead_now.is_empty() && lead_now.iter().all(|n| *n == motif_node));
    assert!(
        !origins(&app, bass, 80).is_empty(),
        "lanes without an override keep playing the arrangement"
    );
    // Release: Lead's arrangement plays again from the next bar.
    keys(&mut app, ["Alt+x"]);
    advance(&mut app, 16);
    assert!(app.playback().performance().lane_state(lead).is_none());
    let moving = app.document().project().lane(lead).unwrap().placements[1].node;
    let after = origins(&app, lead, 112);
    assert!(!after.is_empty() && after.iter().all(|n| *n == moving));
    // Keep: the override becomes a placement, splitting what it covers.
    keys(&mut app, ["Alt+q", "1"]);
    advance(&mut app, 48);
    let revision = app.document().revision();
    keys(&mut app, ["Alt+c"]);
    assert_eq!(
        app.document().revision(),
        revision + 1,
        "keep is one undoable edit"
    );
    let placements = &app.document().project().lane(lead).unwrap().placements;
    let kept = placements
        .iter()
        .find(|p| p.node == motif_node && p.start_step >= 64)
        .expect("the kept placement");
    assert_eq!(kept.start_step % 16, 0);
    for other in placements.iter().filter(|p| p.id != kept.id) {
        let overlaps = other.start_step < kept.start_step + kept.length_steps as i32
            && kept.start_step < other.start_step + other.length_steps as i32;
        assert!(!overlaps, "kept placements never overlap the arrangement");
    }
    keys(&mut app, ["Home"]);
    assert!(!app.playback().overriding(), "Home returns to the song");
}

fn frame(app: &App) -> cadence_app::view::FrameView {
    let snapshot = cadence_core::runtime::AudioSnapshot {
        absolute_step: app.playback().performance().next_step,
        playing: true,
        sample_rate: 48000,
        ..Default::default()
    };
    app.frame_view(&snapshot, "Test")
}

#[test]
fn arrange_draws_overrides_what_they_cover_and_what_waits_to_land() {
    use cadence_app::view::{BankLaunchStatus, DeckView};
    let mut app = app();
    let bass_lane = lane(&app, "Bass");
    let bass_entry = launchable(&app, "Bass", 0);
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    advance(&mut app, 4);
    app.live(cadence_app::LiveOp::Launch {
        lane: bass_lane,
        entry: bass_entry,
        at: None,
    })
    .unwrap();
    let waiting = frame(&app);
    assert_eq!(waiting.chrome.pending_count, 1);
    let arr_wait = waiting
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .unwrap();
    let bass_wait = arr_wait.lanes.iter().find(|l| l.name == "Bass").unwrap();
    assert!(
        bass_wait
            .pending
            .iter()
            .any(|m| m.label.contains("Bass") && !m.is_release),
        "the launch waits for bar 2"
    );

    advance(&mut app, 16);
    app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Bank))
        .unwrap();
    let playing = frame(&app);
    assert_eq!(playing.chrome.override_count, 1);
    let arr_play = playing
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .unwrap();
    let bass_play = arr_play.lanes.iter().find(|l| l.name == "Bass").unwrap();
    assert!(bass_play.pending.is_empty());
    assert!(
        bass_play
            .override_info
            .as_ref()
            .is_some_and(|o| o.node_name.contains("Bass")),
        "the override runs over the lane"
    );
    let bank = playing
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Bank(v) => Some(v),
            _ => None,
        })
        .unwrap();
    assert!(
        bank.lanes
            .iter()
            .flat_map(|l| &l.launches)
            .any(|p| p.status == BankLaunchStatus::Overriding),
        "the Bank marks the override"
    );

    app.live(cadence_app::LiveOp::Release {
        lane: bass_lane,
        at: None,
    })
    .unwrap();
    let rel = frame(&app);
    let arr_rel = rel
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .unwrap();
    let bass_rel = arr_rel.lanes.iter().find(|l| l.name == "Bass").unwrap();
    assert!(bass_rel.pending.iter().any(|m| m.is_release));
}

#[test]
fn arrange_marks_staged_gestures_and_song_edits_waiting_for_their_bar() {
    use cadence_app::view::DeckView;
    let mut app = app();
    let bass_lane = lane(&app, "Bass");
    let bass_entry = launchable(&app, "Bass", 0);
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    advance(&mut app, 4);
    app.live(cadence_app::LiveOp::Stage).unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane: bass_lane,
        entry: bass_entry,
        at: None,
    })
    .unwrap();
    let staged = frame(&app);
    let arr = staged
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .unwrap();
    let bass = arr.lanes.iter().find(|l| l.name == "Bass").unwrap();
    assert!(
        bass.staged.iter().any(|m| m.label.contains("Bass")),
        "a staged launch shows where it would land"
    );
    assert!(bass.pending.is_empty());
    app.live(cadence_app::LiveOp::FinishStaging {
        choice: StageChoice::Discard,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetTiming {
        launch: None,
        edits: Some(EditTiming::Launch),
        late_tolerance_steps: None,
    })
    .unwrap();
    let lead_lane = lane(&app, "Lead");
    let mut up = app.document().project().lane(lead_lane).unwrap().clone();
    up.voice.transpose = Some(12);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutLane { lane: up },
    })
    .unwrap();
    let edited = frame(&app);
    let arr_ed = edited
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .unwrap();
    assert!(
        arr_ed.pending_edit_bars.contains(&1),
        "the edit is marked on bar 2 (0-based 1): {:?}",
        arr_ed.pending_edit_bars
    );
}

#[test]
fn an_edit_from_jam_or_palette_keeps_the_view_following_the_performance() {
    use cadence_core::follow::FollowMode;
    let mut app = app();
    keys(&mut app, ["t", "w"]);
    assert_eq!(app.playback().follow_mode(), FollowMode::Active);
    playing_live(&mut app);
    let harmony = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Values { .. }))
        .expect("a values node")
        .id;
    let revision = app.document().revision();
    keys(&mut app, ["Ctrl+j"]);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetValue {
            node: harmony,
            step: 0,
            value: Some(3.0),
        },
    })
    .unwrap();
    assert!(
        app.document().revision() > revision,
        "the edit changed the material"
    );
    assert!(
        app.bindings().jamming(),
        "typed edits during Jam stay in Jam"
    );
    assert_eq!(app.playback().follow_mode(), FollowMode::Active);

    // Invoking a Fuzzy Action Palette command from Jam executes it and returns to Jam.
    let rev_before_palette = app.document().revision();
    keys(
        &mut app,
        [KeyStep::text("`Cycle Song End Rule"), "Enter".into()],
    );
    assert!(
        app.document().revision() > rev_before_palette,
        "the Palette action committed an edit"
    );
    assert!(
        app.bindings().jamming(),
        "the Fuzzy Action Palette returns to Jam"
    );
    assert_eq!(app.playback().follow_mode(), FollowMode::Active);

    keys(&mut app, ["Esc"]);
    assert!(!app.bindings().jamming());
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(cadence_app::DeckKind::Arrange),
        delta_x: 16.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(
        app.playback().follow_mode(),
        FollowMode::Suspended,
        "outside Jam, scrolling still parks the view"
    );
}

#[test]
fn layered_audition_leaves_other_instruments_untouched_and_never_records_or_keeps() {
    let dir = tempfile::tempdir().unwrap();
    let take_path = dir.path().join("audition.take.jsonl");
    let mut app = app();
    // Create a distinct note node to audition on Lead while Bass and Drums play.
    let aud_events: Vec<NoteEvent> = [1, 5, 8, 12]
        .into_iter()
        .enumerate()
        .map(|(step, deg)| NoteEvent::degree(step as u32, deg))
        .collect();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("AudTest".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: aud_events,
        },
    })
    .unwrap();
    let aud_node = app.editor().workspace().selection().node().unwrap();
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        cadence_core::mixer::RackRef::Rack(1),
    ))
    .unwrap(); // Lead (Saw rack 1)

    let baseline = app.playback().audio_score().clone();
    let bass_idx = app.playback().audio_score().rack_index(2).unwrap();
    let drums_idx = app.playback().audio_score().rack_index(3).unwrap();
    let lead_idx = app.playback().audio_score().rack_index(1).unwrap();

    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    advance(&mut app, 68); // inside Motion (bars 5..16, all 3 voice racks play)

    let out = app
        .live(cadence_app::LiveOp::Audition {
            node: aud_node,
            length: Some(4),
        })
        .unwrap();
    assert!(out.changed);
    assert!(
        out.transport.is_empty(),
        "layered audition never seeks/stops"
    );
    let aud = app.playback().performance().audition.unwrap();
    assert!(!aud.solo);
    assert_eq!(aud.rack, 1);
    assert_eq!(aud.anchor, 80, "lands on next bar boundary");

    // Every OTHER instrument (Bass & Drums) is 100% identical across steps 64..144!
    let layered = app.playback().audio_score().clone();
    for step in 64..144u64 {
        let b0 = baseline.event_for(bass_idx, step);
        let b1 = layered.event_for(bass_idx, step);
        assert_eq!(b0.map(|e| e.midi), b1.map(|e| e.midi), "bass step {step}");
        let d0 = baseline.event_for(drums_idx, step);
        let d1 = layered.event_for(drums_idx, step);
        assert_eq!(d0.map(|e| e.midi), d1.map(|e| e.midi), "drums step {step}");
    }
    // Auditioned node sounds on Lead starting at anchor 80, not before!
    let aud_ev = layered.event_for(lead_idx, 80).unwrap();
    assert_eq!(aud_ev.lane_id, None);

    // Advance while auditioning, try Keep (must refuse because audition is not an override), then stop.
    advance(&mut app, 32);
    let rev = app.document().revision();
    assert!(
        app.author(cadence_app::ParamOp::KeepOverride { lane: None })
            .is_err(),
        "Keep must never include an audition"
    );
    assert_eq!(app.document().revision(), rev);
    let stop_out = app.live(cadence_app::LiveOp::StopAudition).unwrap();
    assert!(stop_out.changed);
    assert!(
        stop_out.transport.is_empty(),
        "stopping layered audition keeps rolling"
    );
    assert!(app.playback().playing());

    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(take_path.clone()),
    })
    .unwrap();
    let take = load_take(&take_path).unwrap();
    assert!(
        take.events.is_empty(),
        "audition never records events into a take: {:?}",
        take.events
    );
}

#[test]
fn arbitrary_length_take_past_256_bars_compiles_and_renders() {
    use cadence_engine::audio::render_schedule_measure;
    let dir = tempfile::tempdir().unwrap();
    let take_path = dir.path().join("long.take.jsonl");
    let mut app = app();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    playing_live(&mut app);
    // 260 bars = 4160 steps, spanning multiple 64-bar ring windows.
    for _ in 0..13 {
        advance(&mut app, 20 * 16);
    }
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(take_path.clone()),
    })
    .unwrap();
    let take = load_take(&take_path).unwrap();
    assert_eq!(take.steps(), 260 * 16);
    let windows = take.compile(2).unwrap();
    assert!(
        windows.len() >= 5,
        "262 bars should span multiple 64-bar ring windows, got {}",
        windows.len()
    );
    assert_eq!(windows[0].0, 0);
    assert_eq!(windows[1].0, 64 * 16);
    let schedule: Vec<_> = windows.iter().map(|(at, c)| (*at, c)).collect();
    // Render across the 256-bar boundary (bars 255..261 = 6 bars) at 8 kHz to verify seamless swaps.
    let report = render_schedule_measure(&schedule, 255 * 16, 6 * 16, Vec::new(), 8_000).unwrap();
    assert!(
        report.output.peak[0] > 0.01,
        "take past 256 bars must produce audible output"
    );
}

#[test]
fn growing_keep_atomic_keep_all_and_range_keep_with_auto_forking() {
    // 1. Growing Keep in Song mode grows bar-by-bar in ONE undo entry.
    let mut a = app();
    let baseline = a.document().project().clone();
    let lead_lane = lane(&a, "Lead");
    let bass_lane = lane(&a, "Bass");
    let motif_entry = launchable(&a, "Lead", 0);
    let bass_entry = launchable(&a, "Bass", 0);

    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    advance(&mut a, 16); // bar 2
    a.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: motif_entry,
        at: Some(Boundary::Now),
    })
    .unwrap();
    advance(&mut a, 8); // mid bar 2
    a.author(cadence_app::ParamOp::KeepOverride {
        lane: Some(lead_lane),
    })
    .unwrap(); // keep Lead from bar 2 (growing!)
    let pl_bar2 = a
        .document()
        .project()
        .lane(lead_lane)
        .unwrap()
        .placements
        .iter()
        .find(|p| p.start_step == 16 && p.node == motif_entry.node)
        .expect("kept placement at bar 2")
        .length_steps;
    assert_eq!(pl_bar2, 16, "initially kept 1 bar");

    // Advance 2 more bars while override stays active: placement grows automatically!
    advance(&mut a, 32);
    let pl_grown = a
        .document()
        .project()
        .lane(lead_lane)
        .unwrap()
        .placements
        .iter()
        .find(|p| p.start_step == 16 && p.node == motif_entry.node)
        .expect("grown placement at bar 2")
        .length_steps;
    assert_eq!(pl_grown, 48, "growing keep extended cleanly to 3 bars");

    // Release stops further growth, and ONE single Undo reverts the entire 3-bar passage!
    a.live(cadence_app::LiveOp::Release {
        lane: lead_lane,
        at: Some(Boundary::Now),
    })
    .unwrap();
    advance(&mut a, 16);
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        a.document().project().lane(lead_lane).unwrap().placements,
        baseline.lane(lead_lane).unwrap().placements,
        "one Undo reverts the entire growing keep"
    );

    // 2. KeepOverride(None) keeps multiple active overrides in ONE single undo transaction.
    let before_all = a.document().project().clone();
    a.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: motif_entry,
        at: Some(Boundary::Now),
    })
    .unwrap();
    a.live(cadence_app::LiveOp::Launch {
        lane: bass_lane,
        entry: bass_entry,
        at: Some(Boundary::Now),
    })
    .unwrap();
    advance(&mut a, 16);
    a.author(cadence_app::ParamOp::KeepOverride { lane: None })
        .unwrap();
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        a.document().project(),
        &before_all,
        "KeepOverride(None) must commit all lanes in a single undoable transaction"
    );

    // 3. KeepRange keeps take bars with automatic definition forking for mid-take edits.
    let mut b = app();
    let mut harmony_node = b
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Values { .. }))
        .unwrap()
        .clone();
    if let NodeBody::Values { points, .. } = &mut harmony_node.body {
        points.retain(|pt| pt.step != 0);
        points.push(cadence_core::material::ValuePoint {
            step: 0,
            value: 5.0,
        });
        points.sort_by_key(|pt| pt.step);
    }
    let nodes_before = b.document().project().nodes.len();
    b.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    b.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    advance(&mut b, 64); // bars 1..4
                         // Mid-take edit at bar 5!
    b.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutNode { node: harmony_node },
    })
    .unwrap();
    advance(&mut b, 32); // bars 5..6 heard with edited Harmony!
                         // Undo back to original Harmony!
    b.author(cadence_app::HistoryStep::Undo).unwrap();
    advance(&mut b, 16); // bar 7 heard with original Harmony
    b.author(cadence_app::ParamOp::KeepRange {
        start_bar: 5,
        end_bar: 6,
    })
    .unwrap();
    assert!(
        b.document().project().nodes.len() > nodes_before,
        "mid-take edit must fork the edited node and dependents on KeepRange"
    );
    assert!(
        b.document()
            .project()
            .nodes
            .iter()
            .any(|n| n.name_str().is_some_and(|s| s.contains("take"))),
        "forked definitions are named clearly"
    );
}

#[test]
fn growing_keep_preserves_pending_live_changes() {
    let mut a = app();
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();

    let lead_lane = lane(&a, "Lead");
    let bass_lane = lane(&a, "Bass");
    let lead_entry = launchable(&a, "Lead", 1);
    let bass_entry = launchable(&a, "Bass", 0);

    // Launch a live override on Lead and let it take effect at step 16.
    a.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: lead_entry,
        at: None,
    })
    .unwrap();
    advance(&mut a, 17);
    assert!(a.playback().performance().lane_state(lead_lane).is_some());

    // Start a Growing Keep on Lead.
    a.author(cadence_app::ParamOp::KeepOverride {
        lane: Some(lead_lane),
    })
    .unwrap();

    // Queue a pending Bass launch on a 4-bar boundary (step 64) before Growing Keep extends at step 32.
    a.live(cadence_app::LiveOp::Launch {
        lane: bass_lane,
        entry: bass_entry,
        at: Some(Boundary::Bars { count: 4 }),
    })
    .unwrap();
    let queued_at = a
        .playback()
        .performance()
        .pending()
        .iter()
        .find_map(|p| match p.change {
            cadence_core::live::Change::Launch { lane, .. } if lane == bass_lane => Some(p.at),
            _ => None,
        })
        .expect("Bass launch queued");
    assert!(queued_at > 32);

    // Advance across step 32 so `grow_active_keeps` commits a kept bar without dropping pending launches.
    advance(&mut a, 16);
    assert!(
        a.playback().performance().pending().iter().any(|p| matches!(
            p.change,
            cadence_core::live::Change::Launch { lane, .. } if lane == bass_lane && p.at == queued_at
        )),
        "Growing Keep must preserve queued pending live changes"
    );

    // Advance past `queued_at` and verify the preserved pending launch executes.
    let remaining = queued_at.saturating_sub(33) + 2;
    advance(&mut a, remaining);
    assert!(
        a.playback().performance().lane_state(bass_lane).is_some(),
        "Preserved pending launch must fire on its scheduled boundary"
    );
}

#[test]
fn cancelling_pending_flags_restores_doc_flags_from_heard_and_remaining() {
    use cadence_app::StageChoice;

    let mut a = app();
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    advance(&mut a, 4);

    let lead_lane = lane(&a, "Lead");
    let bass_lane = lane(&a, "Bass");
    assert!(!a.document().flags().lane_muted(lead_lane));
    assert!(!a.document().flags().lane_muted(bass_lane));

    // Stage and fire a mute on Lead for bar 2 (step 16) -> queues Change::Flags #1.
    a.live(cadence_app::LiveOp::Stage).unwrap();
    a.live(cadence_app::LiveOp::set_lane_muted(lead_lane, true))
        .unwrap();
    a.live(cadence_app::LiveOp::FinishStaging {
        choice: StageChoice::Fire,
    })
    .unwrap();
    assert_eq!(a.playback().performance().pending().len(), 1);
    assert!(a.document().flags().lane_muted(lead_lane));

    // Advance slightly inside bar 1, then stage and fire a mute on Bass -> queues Change::Flags #2.
    advance(&mut a, 1);
    a.live(cadence_app::LiveOp::Stage).unwrap();
    a.live(cadence_app::LiveOp::set_lane_muted(bass_lane, true))
        .unwrap();
    a.live(cadence_app::LiveOp::FinishStaging {
        choice: StageChoice::Fire,
    })
    .unwrap();
    assert_eq!(a.playback().performance().pending().len(), 2);
    assert!(a.document().flags().lane_muted(lead_lane));
    assert!(a.document().flags().lane_muted(bass_lane));

    // Cancel only the last pending Change::Flags -> Bass mute reverts while Lead mute stays pending.
    a.live(cadence_app::LiveOp::CancelPending { all: false })
        .unwrap();
    assert_eq!(a.playback().performance().pending().len(), 1);
    assert!(
        a.document().flags().lane_muted(lead_lane),
        "Remaining pending Lead mute must stay reflected in doc.flags()"
    );
    assert!(
        !a.document().flags().lane_muted(bass_lane),
        "Cancelled Bass mute must revert out of doc.flags()"
    );

    // Cancel all remaining pending changes -> Lead mute reverts to live.heard_flags().
    a.live(cadence_app::LiveOp::CancelPending { all: true })
        .unwrap();
    assert!(a.playback().performance().pending().is_empty());
    assert!(
        !a.document().flags().lane_muted(lead_lane),
        "Cancelling all pending flags must restore doc.flags() to heard_flags()"
    );
    assert!(!a.document().flags().lane_muted(bass_lane));
}
