use crate::common::{demo_app, empty_app, hermetic_app};
use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::StudioCommand;
use cadence_app::{workflow::SoundChoice, App, DeckKind, PlacedSound};
use cadence_core::{
    live::Change,
    material::{Launchable, PhaseMode, Project, VoiceSlots},
    music::{EndRule, NoteEvent},
    runtime::TransportIntent,
};

fn app() -> App {
    let mut app = empty_app();
    let events = [1, 3, 5, 7, 8]
        .into_iter()
        .enumerate()
        .map(|(step, d)| NoteEvent::degree(step as u32, d))
        .collect();
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "Lead".into(),
        sound: PlacedSound::New(SoundChoice::Preset("init".into())),
        length_steps: 5,
        events,
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    app.view(cadence_app::Cursor::Score(None, 64)).unwrap();
    app.view(cadence_app::Cursor::Step(3)).unwrap();
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 43,
        next_step: 44,
        playing: true,
        pending: false,
        ..Default::default()
    });
    app
}

fn add_lane_launchable(app: &mut App, lane_name: &str, node_name: &str) -> (u64, Launchable) {
    let lane = app
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name.eq_ignore_ascii_case(lane_name))
        .expect("lane exists")
        .id;
    let node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| {
            n.name_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(node_name))
        })
        .expect("node exists")
        .id;
    let entry = Launchable {
        node,
        phase: PhaseMode::Song,
        offset_steps: 0,
    };
    app.author(cadence_app::ScoreEdit::AddLaunchable { lane, entry })
        .unwrap();
    (lane, entry)
}

fn section_id(app: &App, name: &str) -> u64 {
    app.document()
        .project()
        .sections
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .expect("section exists")
        .id
}

fn press(app: &mut App, key: char, kind: KeyEventKind) -> cadence_app::Outcome {
    app.key(KeyEvent::new_with_kind(
        KeyCode::Char(key),
        KeyModifiers::NONE,
        kind,
    ))
    .unwrap()
}

#[test]
fn stop_key_action_and_api_restore_song_start_without_editing_music() {
    for path in 0..3 {
        let mut a = app();
        let project = a.document().project().clone();
        let revision = a.document().revision();
        a.live(cadence_app::LiveOp::Audition {
            node: a.editor().workspace().selection().node().unwrap(),
            length: Some(5),
        })
        .unwrap();
        a.studio(cadence_app::StudioCommand::ToggleJam).unwrap();
        assert!(matches!(
            press(&mut a, 'z', KeyEventKind::Press)
                .live_notes
                .as_slice(),
            [cadence_app::LiveNoteEvent::On(_)]
        ));
        let out = match path {
            0 => a.press_keys(["Ctrl+Home"]).unwrap().pop().unwrap(),
            1 => a.live(cadence_app::LiveOp::Stop).unwrap(),
            _ => {
                a.check_revision(Some(revision)).unwrap();
                a.live(cadence_app::LiveOp::Stop).unwrap()
            }
        };
        assert_eq!(
            out.transport,
            vec![
                TransportIntent::Play { playing: false },
                TransportIntent::Seek { step: 0 }
            ]
        );
        assert!(matches!(
            out.live_notes.as_slice(),
            [cadence_app::LiveNoteEvent::Off(_)]
        ));
        assert!(!a.playback().is_any_auditioning());
        assert!(!a.playback().playing());
        assert_eq!(a.playback().playing_loop(), None);
        assert_eq!(a.playback().transport_step(), 0);
        assert_eq!(
            (
                a.editor().workspace().arrange().step,
                a.editor().workspace().material_position().step()
            ),
            (64, 3)
        );
        assert_eq!(a.document().project(), &project);
        assert_eq!(a.document().revision(), revision);
        assert!(a.window_lost_focus(false).live_notes.is_empty());
    }
}

#[test]
fn two_press_home_pauses_at_loop_start_first_then_returns_to_song_start() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("demo.json");
    let mut a = hermetic_app(Project::demo(), save_path);
    a.attach_session(dir.path().join("takes"), None).unwrap();
    let (lead_lane, motif_entry) = add_lane_launchable(&mut a, "Lead", "Motif");
    let motion = section_id(&a, "Motion");
    a.live(cadence_app::LoopChange::Section(motion)).unwrap(); // bars 5..16 (steps 64..256)
    assert_eq!(a.playback().playing_loop(), Some((64, 256)));
    a.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    let take_path = a.playback().takes().active_path().unwrap().to_path_buf();
    a.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: motif_entry,
        at: None,
    })
    .unwrap();
    a.live(cadence_app::LiveOp::Advance { steps: 32 }).unwrap();
    assert!(
        a.playback().performance().overriding(),
        "override landed inside the loop"
    );
    assert_eq!(a.playback().song_step_heard(), 95);

    // 1st Home: pauses at loop start (64), keeping loop + active override + open take.
    let first = a.press_keys(["Home"]).unwrap().pop().unwrap();
    assert!(!a.playback().playing());
    assert_eq!(
        a.playback().playing_loop(),
        Some((64, 256)),
        "loop preserved on 1st Home"
    );
    assert!(
        a.playback().performance().overriding(),
        "overrides preserved on 1st Home"
    );
    assert_eq!(a.playback().song_step_heard(), 64, "snapped to loop start");
    assert!(
        a.playback().takes().recording().is_some(),
        "take stays open on 1st Home"
    );
    assert!(
        first
            .transport
            .iter()
            .all(|t| !matches!(t, TransportIntent::Reset { .. })),
        "Home never hard-resets voices/tails"
    );

    // 2nd Home: seals take, clears overrides & loop, returns to song start 0.
    let second = a.press_keys(["Home"]).unwrap().pop().unwrap();
    assert!(!a.playback().playing());
    assert_eq!(
        a.playback().playing_loop(),
        None,
        "loop cleared on 2nd Home"
    );
    assert!(
        !a.playback().performance().overriding(),
        "overrides cleared on 2nd Home"
    );
    assert_eq!(a.playback().transport_step(), 0);
    assert_eq!(a.playback().song_step_heard(), 0);
    assert!(
        a.playback().takes().recording().is_none(),
        "take sealed on 2nd Home"
    );
    assert!(cadence_formats::take::load_take(&take_path).is_ok());
    assert_eq!(
        second.transport,
        vec![
            TransportIntent::Play { playing: false },
            TransportIntent::Seek { step: 0 }
        ]
    );
}

#[test]
fn restart_preserves_active_loop_overrides_and_solo_audition_parked_context() {
    let mut a = demo_app();
    let (lead_lane, motif_entry) = add_lane_launchable(&mut a, "Lead", "Motif");
    let motion = section_id(&a, "Motion");
    a.live(cadence_app::LoopChange::Section(motion)).unwrap();
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    a.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: motif_entry,
        at: None,
    })
    .unwrap();
    a.live(cadence_app::LiveOp::Advance { steps: 32 }).unwrap();
    assert!(a.playback().performance().overriding());
    let revision = a.document().revision();
    let out = a.press_keys(["t", "s", "r"]).unwrap().pop().unwrap();
    assert_eq!(
        out.transport,
        vec![TransportIntent::Seek {
            step: a.playback().transport_step()
        }]
    );
    assert_eq!(
        a.playback().song_step_heard(),
        64,
        "restarted at loop start"
    );
    assert!(a.playback().playing());
    assert!(
        a.playback().performance().overriding(),
        "restart preserves active overrides"
    );
    assert_eq!(a.playback().playing_loop(), Some((64, 256)));

    // Solo audition restart keeps parked song position intact
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 37,
        next_step: 38,
        playing: false,
        pending: false,
        ..Default::default()
    });
    a.live(cadence_app::LiveOp::Audition {
        node: a.editor().workspace().selection().node().unwrap(),
        length: Some(5),
    })
    .unwrap();
    a.live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    let out = a.live(cadence_app::LiveOp::RestartLoop).unwrap();
    assert_eq!(out.transport, vec![TransportIntent::Seek { step: 0 }]);
    assert!(a.playback().is_solo_auditioning());
    assert!(!a.playback().playing());
    assert_eq!(a.playback().transport_step(), 0);
    let out = a.live(cadence_app::LiveOp::StopAudition).unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Play { playing: false },
            TransportIntent::Seek { step: 37 }
        ]
    );
    assert_eq!(a.playback().playing_loop(), Some((64, 256)));
    assert_eq!(a.document().revision(), revision);
}

#[test]
fn cue_uses_arrange_position_and_explicit_bar_is_validated_before_audition_exit() {
    let mut a = app();
    a.studio(StudioCommand::GoDeck(DeckKind::Pattern)).unwrap();
    a.view(cadence_app::Cursor::Step(3)).unwrap();
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 43,
        next_step: 44,
        playing: false,
        pending: false,
        ..Default::default()
    });
    let before = a.document().project().clone();
    let revision = a.document().revision();
    let out = a.press_keys(["t", "s", "c"]).unwrap().pop().unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Seek { step: 44 },
            TransportIntent::Play { playing: false }
        ]
    );
    assert_eq!(a.playback().song_step_heard(), 64);
    assert_eq!(a.editor().workspace().material_position().step(), 3);
    let out = a.press_keys(["t", "s", "w"]).unwrap().pop().unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Seek { step: 44 },
            TransportIntent::Play { playing: true }
        ]
    );
    assert!(a.playback().playing());
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 44,
        next_step: 45,
        playing: false,
        pending: false,
        ..Default::default()
    });
    a.live(cadence_app::LiveOp::Audition {
        node: a.editor().workspace().selection().node().unwrap(),
        length: Some(5),
    })
    .unwrap();
    assert!(a.playback().is_solo_auditioning());
    assert!(a.live(cadence_app::LiveOp::CueBar { bar: 9999 }).is_err());
    assert!(a.playback().is_solo_auditioning());
    assert!(a
        .live(cadence_app::LiveOp::CueSong {
            step: 9999 * 16,
            play: false,
        })
        .is_err());
    assert!(a.playback().is_solo_auditioning());
    let out = a
        .live(cadence_app::LiveOp::CueSong {
            step: 112,
            play: false,
        })
        .unwrap();
    assert!(out.changed);
    assert!(!a.playback().is_any_auditioning());
    assert_eq!(a.playback().song_step_heard(), 112);
    assert_eq!(a.playback().playing_loop(), None);
    assert_eq!(a.editor().workspace().arrange().step, 64);
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
}

#[test]
fn prefixes_cancel_ignore_repeats_and_leave_text_entry_intact() {
    let mut a = app();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    press(&mut a, 't', KeyEventKind::Press);
    assert!(a.editor().is_transport_prefix());
    assert_eq!(a.bindings().mode_name(), "TRANSPORT");
    assert!(press(&mut a, 's', KeyEventKind::Repeat)
        .transport
        .is_empty());
    assert!(a.editor().is_transport_prefix());
    a.press_keys(["Esc"]).unwrap();
    assert!(!a.editor().is_transport_prefix());
    assert!(a.playback().playing());
    a.press_keys([cadence_app::KeyStep::text("`title draft")])
        .unwrap();
    let out = a.press_keys(["Ctrl+Home"]).unwrap().pop().unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Play { playing: false },
            TransportIntent::Seek { step: 0 }
        ]
    );
    assert_eq!(
        a.projection(&Default::default())
            .palette()
            .map(|p| p.query)
            .as_deref(),
        Some("title draft")
    );
    assert!(a
        .key(KeyEvent::new_with_kind(
            KeyCode::Home,
            KeyModifiers::CONTROL,
            KeyEventKind::Repeat
        ))
        .unwrap()
        .transport
        .is_empty());
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
}

#[test]
fn monitor_keys_and_actions_are_session_preferences() {
    let mut a = app();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    let dirty = a.document().dirty();
    assert!(!a.editor().workspace().monitor_visible());
    a.press_keys(["g", "e", "5"]).unwrap();
    assert!(a.editor().workspace().monitor_visible());
    a.view(cadence_app::ViewOp::set_monitor(false)).unwrap();
    assert!(!a.editor().workspace().monitor_visible());
    a.view(cadence_app::ViewOp::set_monitor(true)).unwrap();
    assert!(a.editor().workspace().monitor_visible());
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    assert_eq!(a.document().dirty(), dirty);
}

#[test]
fn backslash_and_loop_actions_share_the_exact_same_timeline_path() {
    let mut a = demo_app();
    a.press_keys(["1"]).unwrap();
    a.live(cadence_app::LoopChange::Span {
        start: 64,
        length: 64,
    })
    .unwrap();
    assert_eq!(a.playback().loop_region(), Some((64, 128)), "bars 5 to 8");
    assert_eq!(a.playback().playing_loop(), Some((64, 128)));
    a.press_keys(["\\"]).unwrap();
    assert_eq!(a.playback().playing_loop(), None);
    a.press_keys(["\\"]).unwrap();
    assert_eq!(a.playback().playing_loop(), Some((64, 128)));
    a.press_keys(["\\"]).unwrap();
    assert_eq!(a.playback().playing_loop(), None);

    // Playing outside the loop region schedules landing on the launch boundary at region start
    a.press_keys(["Home"]).unwrap();
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    a.live(cadence_app::LiveOp::Advance { steps: 20 }).unwrap(); // bar 2, step 4 (outside 64..128)
    a.press_keys(["\\"]).unwrap();
    let (at, seg) = a
        .playback()
        .performance()
        .pending_timeline()
        .expect("pending loop transition");
    assert_eq!(at, 32, "lands on next bar boundary");
    assert_eq!((seg.song, seg.region), (64, Some((64, 64))));
    a.live(cadence_app::LiveOp::Advance { steps: 16 }).unwrap();
    assert_eq!(a.playback().playing_loop(), Some((64, 128)));
    assert_eq!(a.playback().song_step_heard(), 64 + 3);

    // `DisableLoop` exits through the same path; `LoopSection` from outside schedules on boundary
    a.live(cadence_app::LoopChange::Disable).unwrap();
    assert_eq!(a.playback().playing_loop(), None);
    let seed = section_id(&a, "Seed");
    a.live(cadence_app::LoopChange::Section(seed)).unwrap();
    let (_, seg) = a
        .playback()
        .performance()
        .pending_timeline()
        .expect("LoopSection from outside region queues on launch boundary");
    assert_eq!((seg.song, seg.region), (0, Some((0, 64))));

    let revision = a.document().revision();
    assert_eq!(a.playback().end_rule(), EndRule::Loop);
    a.press_keys(["t", "d"]).unwrap();
    assert_eq!(a.playback().end_rule(), EndRule::Stop);
    a.press_keys(["t", "d"]).unwrap();
    assert_eq!(a.playback().end_rule(), EndRule::Continue);
    assert_eq!(
        a.document().revision(),
        revision + 2,
        "the end rule is a song edit"
    );
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.playback().end_rule(), EndRule::Stop);
    // A new, empty song keeps playing past its end.
    let fresh = empty_app();
    assert_eq!(fresh.playback().end_rule(), EndRule::Continue);
}

#[test]
fn end_rule_stop_auto_pauses_and_space_restarts_from_song_start() {
    let mut a = demo_app();
    a.author(cadence_app::ScoreEdit::SetEndRule {
        rule: EndRule::Stop,
    })
    .unwrap();
    let window = a.playback().audio_score().live_window.unwrap();
    assert_eq!(window.stop_at, Some(256));
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    a.live(cadence_app::LiveOp::Advance { steps: 270 }).unwrap();
    assert!(!a.playback().playing(), "auto-paused at song end");
    assert_eq!(a.playback().transport_step(), 256);

    // Pressing Space while parked at stop_at restarts from song start 0 cleanly
    let out = a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    assert!(a.playback().playing());
    assert!(out.changed);
    assert_eq!(a.playback().song_step_heard(), 0);
}

#[test]
fn section_keys_always_use_timeline_segments_and_backspace_cancels() {
    let sections = |a: &mut App| {
        // The demo has Seed (bars 1–4) and Motion (5–16); end Motion at bar 12 and add a
        // Coda (bars 13–16).
        let motion = section_id(a, "Motion");
        a.author(cadence_app::ScoreEdit::ResizeSection {
            section: motion,
            length_steps: 128,
        })
        .unwrap();
        a.author(cadence_app::ScoreEdit::CreateSection {
            name: "Coda".into(),
            start_step: 192,
            length_steps: 64,
        })
        .unwrap();
    };
    let mut a = demo_app();
    sections(&mut a);
    assert!(!a.document().project().sections.is_empty());
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 20,
        next_step: 21,
        playing: true,
        pending: false,
        ..Default::default()
    });
    // 1st press in song mode inside Seed (0..64) queues Coda (192) at end of Seed (64)
    a.press_keys(["Alt+3"]).unwrap();
    let (at, seg) = a
        .playback()
        .performance()
        .pending_timeline()
        .expect("pending timeline remap");
    assert_eq!(at, 64, "end of Seed");
    assert_eq!((seg.from, seg.song, seg.region), (64, 192, None));

    // Backspace cancels the pending section jump cleanly
    a.press_keys(["Backspace"]).unwrap();
    assert!(
        a.playback().performance().pending_timeline().is_none(),
        "Backspace cancels"
    );

    // 2nd press of the same section key brings it forward to the next launch boundary (bar 3 = 32)
    a.press_keys(["Alt+3"]).unwrap();
    a.press_keys(["Alt+3"]).unwrap();
    let (at, seg) = a
        .playback()
        .performance()
        .pending_timeline()
        .expect("brought forward");
    assert_eq!(at, 32, "next bar boundary");
    assert_eq!(seg.song, 192);

    // Outside any section -> next launch boundary immediately on 1st press
    let mut b = demo_app();
    b.author(cadence_app::ScoreEdit::SetBars { bars: 20 })
        .unwrap(); // bars 17..20 (steps 256..320) have no section
    b.live(cadence_app::LiveOp::CueSong {
        step: 260,
        play: true,
    })
    .unwrap();
    b.press_keys(["Alt+1"]).unwrap();
    let (at, seg) = b
        .playback()
        .performance()
        .pending_timeline()
        .expect("outside section -> bar");
    assert_eq!(at, b.playback().transport_next().div_ceil(16) * 16);
    assert_eq!(seg.song, 0);
}

#[test]
fn a_section_key_while_overriding_remaps_the_arrangement_on_its_boundary() {
    let mut a = demo_app();
    add_lane_launchable(&mut a, "Lead", "Motif");
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 20,
        next_step: 21,
        playing: true,
        pending: false,
        ..Default::default()
    });
    a.press_keys(["Alt+q", "1"]).unwrap();
    a.press_keys(["Alt+2"]).unwrap();
    let remap = a
        .playback()
        .performance()
        .pending()
        .iter()
        .find_map(|p| match p.change {
            Change::Timeline { segment } => Some((p.at, segment)),
            _ => None,
        })
        .expect("a pending remap");
    assert_eq!(remap.0, 64, "the end of Seed");
    assert_eq!((remap.1.from, remap.1.song), (64, 64));
}

#[test]
fn steps_still_to_come_map_through_a_pending_section_change() {
    let mut a = demo_app();
    add_lane_launchable(&mut a, "Lead", "Motif");
    let end = a
        .document()
        .project()
        .form()
        .iter()
        .map(|(instance, section)| instance.start_step + section.length_steps)
        .max()
        .unwrap_or(0);
    a.author(cadence_app::ScoreEdit::SetBars { bars: 32 })
        .unwrap();
    a.author(cadence_app::ScoreEdit::CreateSection {
        name: "Far".into(),
        start_step: (end / 16 + 2) * 16,
        length_steps: 32,
    })
    .unwrap();
    let sections: Vec<(u32, u32)> = a
        .document()
        .project()
        .form()
        .iter()
        .map(|(instance, section)| (instance.start_step, section.length_steps))
        .collect();
    assert!(sections.len() >= 3);
    a.press_keys(["t", "e"]).unwrap();
    a.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    a.press_keys(["Alt+q", "1"]).unwrap();
    assert!(a.playback().playing_loop().is_some());
    a.live(cadence_app::LiveOp::Advance { steps: 20 }).unwrap();
    assert!(a.playback().performance().overriding());
    a.press_keys(["Alt+3"]).unwrap();
    let pass_end = u64::from(sections[0].1);
    let third = u64::from(sections[2].0);
    assert_eq!(
        a.playback().song_position(pass_end - 1),
        pass_end - 1,
        "still looping the first"
    );
    assert_eq!(
        a.playback().song_position(pass_end),
        third,
        "the change lands at the end of the pass"
    );
    assert_eq!(a.playback().song_position(pass_end + 16), third + 16);
}
