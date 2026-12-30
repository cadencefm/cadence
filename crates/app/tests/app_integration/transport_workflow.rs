use crate::common::{demo_app, empty_app, hermetic_app};
use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::{workflow::SoundChoice, Action, App, DeckKind, PlacedSound};
use cadence_core::{
    live::Change,
    material::{Launchable, PhaseMode, Project, VoiceSlots},
    mixer::RackRef,
    music::{EndRule, NoteEvent},
    rack::RackTemplate,
    runtime::TransportIntent,
};

fn app() -> App {
    let mut app = empty_app();
    let events = [1, 3, 5, 7, 8]
        .into_iter()
        .enumerate()
        .map(|(step, d)| NoteEvent::degree(step as u32, d))
        .collect();
    app.apply(Action::PlacedLane {
        name: "Lead".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 5,
        events,
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    app.set_arrange_cursor(None, 64);
    app.set_cursor(3);
    app.observe_transport(43, 44, true, false);
    app
}

fn add_lane_launchable(app: &mut App, lane_name: &str, node_name: &str) -> (u64, Launchable) {
    let lane = app
        .project()
        .lanes
        .iter()
        .find(|l| l.name.eq_ignore_ascii_case(lane_name))
        .expect("lane exists")
        .id;
    let node = app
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
    app.apply(Action::AddLaunchable { lane, entry }).unwrap();
    (lane, entry)
}

fn section_id(app: &App, name: &str) -> u64 {
    app.project()
        .sections
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .expect("section exists")
        .id
}

fn press(app: &mut App, key: char, kind: KeyEventKind) -> cadence_app::Outcome {
    app.handle_key(KeyEvent::new_with_kind(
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
        let project = a.project().clone();
        let revision = a.revision();
        a.apply(Action::Audition {
            node: a.selected_node().unwrap(),
            length: Some(5),
        })
        .unwrap();
        a.set_jam_mode(true);
        assert!(matches!(
            press(&mut a, 'z', KeyEventKind::Press)
                .live_notes
                .as_slice(),
            [cadence_app::LiveNoteEvent::On(_)]
        ));
        let out = match path {
            0 => a.press_keys(["Ctrl+Home"]).unwrap().pop().unwrap(),
            1 => a.apply(Action::Stop).unwrap(),
            _ => a.apply_checked(Some(revision), Action::Stop).unwrap(),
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
        assert!(!a.is_auditioning());
        assert!(!a.playing());
        assert_eq!(a.playing_loop(), None);
        assert_eq!(a.transport_step(), 0);
        assert_eq!((a.arrange_ui().step, a.cursor()), (64, 3));
        assert_eq!(a.project(), &project);
        assert_eq!(a.revision(), revision);
        assert!(a.release_held().live_notes.is_empty());
    }
}

#[test]
fn two_press_home_pauses_at_loop_start_first_then_returns_to_song_start() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("demo.json");
    let mut a = hermetic_app(Project::demo(), save_path);
    a.set_session_takes_dir(dir.path().join("takes"));
    let (lead_lane, motif_entry) = add_lane_launchable(&mut a, "Lead", "Motif");
    let motion = section_id(&a, "Motion");
    a.apply(Action::LoopSection { section: motion }).unwrap(); // bars 5..16 (steps 64..256)
    assert_eq!(a.playing_loop(), Some((64, 256)));
    a.apply(Action::SetTakeArmed { armed: true }).unwrap();
    a.apply(Action::Play { playing: true }).unwrap();
    let take_path = a.active_take_path().unwrap().to_path_buf();
    a.apply(Action::Launch {
        lane: lead_lane,
        entry: motif_entry,
        at: None,
    })
    .unwrap();
    a.apply(Action::Advance { steps: 32 }).unwrap();
    assert!(a.overriding(), "override landed inside the loop");
    assert_eq!(a.song_step_heard(), 95);

    // 1st Home: pauses at loop start (64), keeping loop + active override + open take.
    let first = a.press_keys(["Home"]).unwrap().pop().unwrap();
    assert!(!a.playing());
    assert_eq!(
        a.playing_loop(),
        Some((64, 256)),
        "loop preserved on 1st Home"
    );
    assert!(a.overriding(), "overrides preserved on 1st Home");
    assert_eq!(a.song_step_heard(), 64, "snapped to loop start");
    assert!(a.take_recording().is_some(), "take stays open on 1st Home");
    assert!(
        first
            .transport
            .iter()
            .all(|t| !matches!(t, TransportIntent::Reset { .. })),
        "Home never hard-resets voices/tails"
    );

    // 2nd Home: seals take, clears overrides & loop, returns to song start 0.
    let second = a.press_keys(["Home"]).unwrap().pop().unwrap();
    assert!(!a.playing());
    assert_eq!(a.playing_loop(), None, "loop cleared on 2nd Home");
    assert!(!a.overriding(), "overrides cleared on 2nd Home");
    assert_eq!(a.transport_step(), 0);
    assert_eq!(a.song_step_heard(), 0);
    assert!(a.take_recording().is_none(), "take sealed on 2nd Home");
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
    a.apply(Action::LoopSection { section: motion }).unwrap();
    a.apply(Action::Play { playing: true }).unwrap();
    a.apply(Action::Launch {
        lane: lead_lane,
        entry: motif_entry,
        at: None,
    })
    .unwrap();
    a.apply(Action::Advance { steps: 32 }).unwrap();
    assert!(a.overriding());
    let revision = a.revision();
    let out = a.press_keys(["t", "s", "r"]).unwrap().pop().unwrap();
    assert_eq!(
        out.transport,
        vec![TransportIntent::Seek {
            step: a.transport_step()
        }]
    );
    assert_eq!(a.song_step_heard(), 64, "restarted at loop start");
    assert!(a.playing());
    assert!(a.overriding(), "restart preserves active overrides");
    assert_eq!(a.playing_loop(), Some((64, 256)));

    // Solo audition restart keeps parked song position intact
    a.observe_transport(37, 38, false, false);
    a.apply(Action::Audition {
        node: a.selected_node().unwrap(),
        length: Some(5),
    })
    .unwrap();
    a.apply(Action::Play { playing: false }).unwrap();
    let out = a.apply(Action::RestartLoop).unwrap();
    assert_eq!(out.transport, vec![TransportIntent::Seek { step: 0 }]);
    assert!(a.is_solo_auditioning());
    assert!(!a.playing());
    assert_eq!(a.transport_step(), 0);
    let out = a.apply(Action::StopAudition).unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Play { playing: false },
            TransportIntent::Seek { step: 37 }
        ]
    );
    assert_eq!(a.playing_loop(), Some((64, 256)));
    assert_eq!(a.revision(), revision);
}

#[test]
fn cue_uses_arrange_position_and_explicit_bar_is_validated_before_audition_exit() {
    let mut a = app();
    a.open_deck(DeckKind::Pattern).unwrap();
    a.set_cursor(3);
    a.observe_transport(43, 44, false, false);
    let before = a.project().clone();
    let revision = a.revision();
    let out = a.press_keys(["t", "s", "c"]).unwrap().pop().unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Seek { step: 44 },
            TransportIntent::Play { playing: false }
        ]
    );
    assert_eq!(a.song_step_heard(), 64);
    assert_eq!(a.cursor(), 3);
    let out = a.press_keys(["t", "s", "w"]).unwrap().pop().unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Seek { step: 44 },
            TransportIntent::Play { playing: true }
        ]
    );
    assert!(a.playing());
    a.observe_transport(44, 45, false, false);
    a.apply(Action::Audition {
        node: a.selected_node().unwrap(),
        length: Some(5),
    })
    .unwrap();
    assert!(a.is_solo_auditioning());
    assert!(a.apply(Action::CueBar { bar: 9999 }).is_err());
    assert!(a.is_solo_auditioning());
    assert!(a
        .apply(Action::CueSong {
            step: 9999 * 16,
            play: false,
        })
        .is_err());
    assert!(a.is_solo_auditioning());
    let out = a
        .apply(Action::CueSong {
            step: 112,
            play: false,
        })
        .unwrap();
    assert!(out.changed);
    assert!(!a.is_auditioning());
    assert_eq!(a.song_step_heard(), 112);
    assert_eq!(a.playing_loop(), None);
    assert_eq!(a.arrange_ui().step, 64);
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
}

#[test]
fn prefixes_cancel_ignore_repeats_and_leave_text_entry_intact() {
    let mut a = app();
    let before = a.project().clone();
    let revision = a.revision();
    press(&mut a, 't', KeyEventKind::Press);
    assert!(a.is_transport_prefix());
    assert_eq!(a.mode_name(), "TRANSPORT");
    assert!(press(&mut a, 's', KeyEventKind::Repeat)
        .transport
        .is_empty());
    assert!(a.is_transport_prefix());
    a.press_keys(["Esc"]).unwrap();
    assert!(!a.is_transport_prefix());
    assert!(a.playing());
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
    assert_eq!(a.command_line(), Some("title draft"));
    assert!(a
        .handle_key(KeyEvent::new_with_kind(
            KeyCode::Home,
            KeyModifiers::CONTROL,
            KeyEventKind::Repeat
        ))
        .unwrap()
        .transport
        .is_empty());
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
}

#[test]
fn monitor_keys_and_actions_are_session_preferences() {
    let mut a = app();
    let before = a.project().clone();
    let revision = a.revision();
    let dirty = a.dirty();
    assert!(!a.monitor_visible());
    a.press_keys(["g", "e", "5"]).unwrap();
    assert!(a.monitor_visible());
    a.apply(Action::SetMonitor { visible: false }).unwrap();
    assert!(!a.monitor_visible());
    a.apply(Action::SetMonitor { visible: true }).unwrap();
    assert!(a.monitor_visible());
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
    assert_eq!(a.dirty(), dirty);
}

#[test]
fn backslash_and_loop_actions_share_the_exact_same_timeline_path() {
    let mut a = demo_app();
    a.press_keys(["1"]).unwrap();
    a.apply(Action::SetLoopRegion {
        start_step: 64,
        length_steps: 64,
    })
    .unwrap();
    assert_eq!(a.loop_region(), Some((64, 128)), "bars 5 to 8");
    assert_eq!(a.playing_loop(), Some((64, 128)));
    a.press_keys(["\\"]).unwrap();
    assert_eq!(a.playing_loop(), None);
    a.press_keys(["\\"]).unwrap();
    assert_eq!(a.playing_loop(), Some((64, 128)));
    a.press_keys(["\\"]).unwrap();
    assert_eq!(a.playing_loop(), None);

    // Playing outside the loop region schedules landing on the launch boundary at region start
    a.press_keys(["Home"]).unwrap();
    a.apply(Action::Play { playing: true }).unwrap();
    a.apply(Action::Advance { steps: 20 }).unwrap(); // bar 2, step 4 (outside 64..128)
    a.press_keys(["\\"]).unwrap();
    let (at, seg) = a
        .live()
        .pending_timeline()
        .expect("pending loop transition");
    assert_eq!(at, 32, "lands on next bar boundary");
    assert_eq!((seg.song, seg.region), (64, Some((64, 64))));
    a.apply(Action::Advance { steps: 16 }).unwrap();
    assert_eq!(a.playing_loop(), Some((64, 128)));
    assert_eq!(a.song_step_heard(), 64 + 3);

    // `DisableLoop` exits through the same path; `LoopSection` from outside schedules on boundary
    a.apply(Action::DisableLoop).unwrap();
    assert_eq!(a.playing_loop(), None);
    let seed = section_id(&a, "Seed");
    a.apply(Action::LoopSection { section: seed }).unwrap();
    let (_, seg) = a
        .live()
        .pending_timeline()
        .expect("LoopSection from outside region queues on launch boundary");
    assert_eq!((seg.song, seg.region), (0, Some((0, 64))));

    let revision = a.revision();
    assert_eq!(a.end_rule(), EndRule::Loop);
    a.press_keys(["t", "d"]).unwrap();
    assert_eq!(a.end_rule(), EndRule::Stop);
    a.press_keys(["t", "d"]).unwrap();
    assert_eq!(a.end_rule(), EndRule::Continue);
    assert_eq!(a.revision(), revision + 2, "the end rule is a song edit");
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.end_rule(), EndRule::Stop);
    // A new, empty song keeps playing past its end.
    let fresh = empty_app();
    assert_eq!(fresh.end_rule(), EndRule::Continue);
}

#[test]
fn end_rule_stop_auto_pauses_and_space_restarts_from_song_start() {
    let mut a = demo_app();
    a.apply(Action::SetEndRule {
        rule: EndRule::Stop,
    })
    .unwrap();
    let window = a.audio_project().live_window.unwrap();
    assert_eq!(window.stop_at, Some(256));
    a.apply(Action::Play { playing: true }).unwrap();
    a.apply(Action::Advance { steps: 270 }).unwrap();
    assert!(!a.playing(), "auto-paused at song end");
    assert_eq!(a.transport_step(), 256);

    // Pressing Space while parked at stop_at restarts from song start 0 cleanly
    let out = a.apply(Action::Play { playing: true }).unwrap();
    assert!(a.playing());
    assert!(out.changed);
    assert_eq!(a.song_step_heard(), 0);
}

#[test]
fn section_keys_always_use_timeline_segments_and_backspace_cancels() {
    let sections = |a: &mut App| {
        // The demo has Seed (bars 1–4) and Motion (5–16); end Motion at bar 12 and add a
        // Coda (bars 13–16).
        let motion = section_id(a, "Motion");
        a.apply(Action::ResizeSection {
            section: motion,
            length_steps: 128,
        })
        .unwrap();
        a.apply(Action::CreateSection {
            name: "Coda".into(),
            start_step: 192,
            length_steps: 64,
        })
        .unwrap();
    };
    let mut a = demo_app();
    sections(&mut a);
    assert!(!a.project().sections.is_empty());
    a.apply(Action::Play { playing: true }).unwrap();
    a.observe_transport(20, 21, true, false);
    // 1st press in song mode inside Seed (0..64) queues Coda (192) at end of Seed (64)
    a.press_keys(["Alt+3"]).unwrap();
    let (at, seg) = a.live().pending_timeline().expect("pending timeline remap");
    assert_eq!(at, 64, "end of Seed");
    assert_eq!((seg.from, seg.song, seg.region), (64, 192, None));

    // Backspace cancels the pending section jump cleanly
    a.press_keys(["Backspace"]).unwrap();
    assert!(a.live().pending_timeline().is_none(), "Backspace cancels");

    // 2nd press of the same section key brings it forward to the next launch boundary (bar 3 = 32)
    a.press_keys(["Alt+3"]).unwrap();
    a.press_keys(["Alt+3"]).unwrap();
    let (at, seg) = a.live().pending_timeline().expect("brought forward");
    assert_eq!(at, 32, "next bar boundary");
    assert_eq!(seg.song, 192);

    // Outside any section -> next launch boundary immediately on 1st press
    let mut b = demo_app();
    b.apply(Action::SetBars { bars: 20 }).unwrap(); // bars 17..20 (steps 256..320) have no section
    b.apply(Action::CueSong {
        step: 260,
        play: true,
    })
    .unwrap();
    b.press_keys(["Alt+1"]).unwrap();
    let (at, seg) = b.live().pending_timeline().expect("outside section -> bar");
    assert_eq!(at, b.transport_next().div_ceil(16) * 16);
    assert_eq!(seg.song, 0);
}

#[test]
fn a_queued_jump_carries_the_length_of_what_it_leaves_and_a_middle_click_does_not() {
    use cadence_app::pointer::{ScoreOp, SongSpot};
    let playing_in_seed = || {
        let mut a = demo_app();
        a.apply(Action::Play { playing: true }).unwrap();
        a.observe_transport(20, 21, true, false);
        a
    };
    let leaves = |a: &App| a.live().pending_timeline().map(|(_, seg)| seg.leaves);

    let mut a = playing_in_seed();
    a.press_keys(["Alt+2", "Alt+2"]).unwrap();
    assert_eq!(leaves(&a), Some(Some(64)), "Seed is four bars");
    a.observe_transport(33, 34, true, false);
    assert_eq!(a.live().heard_segment().leaves, Some(64), "once it lands");

    let mut a = playing_in_seed();
    a.apply(Action::CueBar { bar: 8 }).unwrap();
    assert_eq!(leaves(&a), Some(Some(64)), "a cued bar");

    let mut a = playing_in_seed();
    a.apply(Action::SetLoopRegion {
        start_step: 16,
        length_steps: 16,
    })
    .unwrap();
    a.press_keys(["Alt+2"]).unwrap();
    assert_eq!(leaves(&a), Some(Some(16)), "a one-bar loop");

    let mut a = playing_in_seed();
    a.apply_pointer_op(ScoreOp::PlayFrom(SongSpot::Step(100)))
        .unwrap();
    assert_eq!(a.live().heard_segment().song, 100);
    assert_eq!(a.live().heard_segment().leaves, None, "a middle click");
}

#[test]
fn a_section_key_while_overriding_remaps_the_arrangement_on_its_boundary() {
    let mut a = demo_app();
    add_lane_launchable(&mut a, "Lead", "Motif");
    a.apply(Action::Play { playing: true }).unwrap();
    a.observe_transport(20, 21, true, false);
    a.press_keys(["Alt+q", "1"]).unwrap();
    a.press_keys(["Alt+2"]).unwrap();
    let remap = a
        .live()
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
        .project()
        .form()
        .iter()
        .map(|(instance, section)| instance.start_step + section.length_steps)
        .max()
        .unwrap_or(0);
    a.apply(Action::SetBars { bars: 32 }).unwrap();
    a.apply(Action::CreateSection {
        name: "Far".into(),
        start_step: (end / 16 + 2) * 16,
        length_steps: 32,
    })
    .unwrap();
    let sections: Vec<(u32, u32)> = a
        .project()
        .form()
        .iter()
        .map(|(instance, section)| (instance.start_step, section.length_steps))
        .collect();
    assert!(sections.len() >= 3);
    a.press_keys(["t", "e"]).unwrap();
    a.apply(Action::Play { playing: true }).unwrap();
    a.press_keys(["Alt+q", "1"]).unwrap();
    assert!(a.playing_loop().is_some());
    a.apply(Action::Advance { steps: 20 }).unwrap();
    assert!(a.overriding());
    a.press_keys(["Alt+3"]).unwrap();
    let pass_end = u64::from(sections[0].1);
    let third = u64::from(sections[2].0);
    assert_eq!(
        a.song_position(pass_end - 1),
        pass_end - 1,
        "still looping the first"
    );
    assert_eq!(
        a.song_position(pass_end),
        third,
        "the change lands at the end of the pass"
    );
    assert_eq!(a.song_position(pass_end + 16), third + 16);
}

#[test]
fn shift_space_pauses_in_place_and_ends_everything_that_sounds() {
    for jam in [false, true] {
        let mut app = app();
        if jam {
            app.press_keys(["Ctrl+j"]).unwrap();
            assert!(app.is_jam());
            press(&mut app, 'z', KeyEventKind::Press);
            assert!(!app.held_midi_notes().is_empty());
        }
        let place = (app.transport_step(), app.transport_next());
        assert!(app.playing());

        let out = app.press_keys(["Shift+Space"]).unwrap().pop().unwrap();

        assert_eq!(
            out.transport,
            [
                TransportIntent::Play { playing: false },
                TransportIntent::FadeSources { or_rings: false }
            ]
        );
        assert!(!app.playing());
        assert!(app.held_midi_notes().is_empty());
        assert_eq!((app.transport_step(), app.transport_next()), place);

        // Again while paused, it ends whatever was played since, or a rack that still rings.
        let out = app.press_keys(["Shift+Space"]).unwrap().pop().unwrap();
        assert_eq!(
            out.transport,
            [TransportIntent::FadeSources { or_rings: true }]
        );
        assert!(!app.playing());

        app.press_keys(["Space"]).unwrap();
        assert!(app.playing());
        assert_eq!((app.transport_step(), app.transport_next()), place);
    }
}

#[test]
fn shift_space_leaves_an_audition_to_fade_with_everything_else() {
    let mut app = demo_app();
    let rack = app.project().racks[0].id;
    app.open_rack(RackRef::Rack(rack)).unwrap();
    app.press_keys(["a"]).unwrap();
    assert!(app.is_any_auditioning());

    let out = app.press_keys(["Shift+Space"]).unwrap().pop().unwrap();

    assert!(!app.is_any_auditioning());
    assert!(
        out.audition.is_none(),
        "stopping it separately cuts its tail"
    );
    assert_eq!(
        out.transport,
        [TransportIntent::FadeSources { or_rings: true }]
    );
}

#[test]
fn shift_space_pauses_and_never_plays_with_a_panel_open() {
    type Open = fn(&mut App);
    let panels: [(&str, Open); 6] = [
        ("Help", |app| drop(app.press_keys(["?"]).unwrap())),
        ("File Hub", |app| drop(app.press_keys(["Ctrl+o"]).unwrap())),
        ("Sample Browser", |app| {
            drop(app.press_keys(["Ctrl+b"]).unwrap())
        }),
        ("Sound presets", |app| {
            drop(app.open_preset_browser_view().unwrap())
        }),
        ("Event card", |app| {
            let view = cadence_app::ArrangeView::Roll;
            app.apply(Action::SetArrangeView { view }).unwrap();
            app.set_arrange_cursor(app.selected_lane(), 0);
            app.press_keys(["Enter"]).unwrap();
            assert!(app.is_arrangement_inspection());
        }),
        ("Pie", |app| drop(app.press_keys(["q"]).unwrap())),
    ];
    for (name, open) in panels {
        let mut app = app();
        assert!(app.playing());
        let studio = app.mode_name();
        open(&mut app);
        let panel = app.mode_name();
        assert_ne!(panel, studio, "{name}");

        let out = app.press_keys(["Shift+Space"]).unwrap().pop().unwrap();
        assert!(!app.playing(), "{name}");
        assert_eq!(
            out.transport,
            [
                TransportIntent::Play { playing: false },
                TransportIntent::FadeSources { or_rings: false }
            ],
            "{name}"
        );

        let out = app.press_keys(["Shift+Space"]).unwrap().pop().unwrap();
        assert!(!app.playing(), "{name}");
        assert_eq!(
            out.transport,
            [TransportIntent::FadeSources { or_rings: true }],
            "{name}"
        );
        assert_eq!(app.mode_name(), panel, "{name} stays open");
    }
}

#[test]
fn playing_from_a_spot_starts_there_whether_or_not_the_song_is_playing() {
    use cadence_app::pointer::{ScoreOp, SongSpot};
    let mut app = demo_app();
    let project = app.project();
    let visit = project
        .instances
        .iter()
        .find(|visit| visit.start_step > 0)
        .unwrap();
    let (visit, visit_start) = (visit.id, visit.start_step);
    let bar_starts = [2, 3].map(|bar| project.bar_map().bar_start(bar) as u32);
    let song_steps = project.arrangement_steps() as u32;

    app.apply(Action::CueBar { bar: 2 }).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Advance { steps: 40 }).unwrap();
    app.apply(Action::Play { playing: false }).unwrap();
    app.apply(Action::SetTakeArmed { armed: false }).unwrap();

    for (spot, step) in [
        (SongSpot::Step(37), 37),
        // The take starts in the song's third bar.
        (SongSpot::TakeBar(0), bar_starts[0]),
        (SongSpot::TakeBar(1), bar_starts[1]),
        (SongSpot::Visit(visit), visit_start),
    ] {
        for playing in [false, true] {
            app.apply(Action::Play { playing }).unwrap();
            let out = app.apply_pointer_op(ScoreOp::PlayFrom(spot)).unwrap();
            assert!(app.playing());
            assert_eq!(app.song_step_heard(), u64::from(step), "{spot:?}");
            assert!(out
                .transport
                .contains(&TransportIntent::Play { playing: true }));
        }
    }

    app.apply(Action::Play { playing: false }).unwrap();
    let out = app
        .apply_pointer_op(ScoreOp::PlayFrom(SongSpot::Step(song_steps)))
        .unwrap();
    assert!(out.transport.is_empty() && !app.playing());
}
