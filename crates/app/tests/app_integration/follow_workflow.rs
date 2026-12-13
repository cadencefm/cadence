use crate::common::demo_app;
use cadence_app::pointer::{ViewportOp, ViewportTarget};
use cadence_app::StudioCommand;
use cadence_app::{Action, App, ArrangeView, DeckKind, EditScope};
use cadence_core::{
    follow::{FollowMode, PageOrigin},
    material::Edit,
    mixer::RackRef,
    params::InstrumentParam,
    playback::PlaybackClock,
};

fn app(node: u64) -> App {
    let mut app = demo_app();
    app.apply(Action::SelectPlacement { placement: 2 }).unwrap();
    app.apply(Action::SelectNode { node }).unwrap();
    app
}

fn follow(app: &mut App) {
    app.apply(Action::SetFollow { enabled: true }).unwrap();
}

#[test]
fn follow_queries_and_toggles_do_not_move_editors_or_create_undo_entries() {
    let mut a = app(4);
    a.apply(cadence_app::Cursor::Score(None, 16)).unwrap();
    a.apply(cadence_app::Cursor::Step(3)).unwrap();
    let project = a.document().project().clone();
    let selected = (
        a.editor().workspace().selection().node(),
        a.editor().workspace().selection().lane(),
        a.editor().workspace().selection().placement(),
        a.editor().workspace().pattern_scope(),
    );
    follow(&mut a);
    let page = a
        .editor()
        .workspace()
        .material_page(a.playback(), 83)
        .unwrap();
    assert_eq!((page.start, page.anchor), (80, Some(83)));
    assert_eq!(
        a.editor()
            .workspace()
            .score_state()
            .page_at(a.playback(), 83, 4)
            .start,
        64
    );
    assert_eq!(
        (
            a.editor().workspace().material_position().step(),
            a.editor().workspace().arrange().step
        ),
        (3, 16)
    );
    assert_eq!(
        selected,
        (
            a.editor().workspace().selection().node(),
            a.editor().workspace().selection().lane(),
            a.editor().workspace().selection().placement(),
            a.editor().workspace().pattern_scope()
        )
    );
    a.press_keys(["t", "w"]).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Off);
    a.apply(Action::ToggleFollow).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    assert!(!a.apply(Action::Undo).unwrap().changed);
    assert_eq!(a.document().revision(), 0);
    assert_eq!(a.document().project(), &project);
    assert!(!a.document().dirty());
    a.apply_checked(Some(0), Action::GetState).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
}

#[test]
fn manual_navigation_returns_to_saved_editing_page_and_tw_resumes() {
    use cadence_app::pointer::{MaterialOp, PointerOp};
    for op in [
        PointerOp::Viewport(ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Pattern),
            delta_x: 1.0,
            delta_y: 0.0,
        }),
        PointerOp::Viewport(ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Pattern),
            delta_x: 16.0,
            delta_y: 0.0,
        }),
        PointerOp::Material(MaterialOp::SelectPatternStep { step: 0 }),
        PointerOp::Material(MaterialOp::SelectPatternStep { step: 31 }),
    ] {
        let mut a = app(4);
        a.apply(cadence_app::Cursor::Step(2)).unwrap();
        follow(&mut a);
        a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 83,
            next_step: 83 + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        a.apply(op.clone()).unwrap();
        assert_eq!(a.playback().follow_mode(), FollowMode::Suspended, "{op:?}");
        let page = a
            .editor()
            .workspace()
            .material_page(a.playback(), 83)
            .unwrap();
        assert_eq!(page.origin, PageOrigin::Editing, "{op:?}");
        if matches!(
            op,
            PointerOp::Material(MaterialOp::SelectPatternStep { .. })
        ) {
            assert_eq!(
                page.start,
                a.editor().workspace().material_position().step() / 16 * 16,
                "{op:?}"
            );
        } else {
            assert_eq!(
                a.editor().workspace().material_position().step(),
                2,
                "ScrollDeck on Pattern must never move cursor"
            );
            assert!(
                page.start >= 80,
                "ScrollDeck hands off from live Follow page 80 without snapping back to cursor"
            );
        }
        a.press_keys(["t", "w"]).unwrap();
        assert_eq!(
            a.editor()
                .workspace()
                .material_page(a.playback(), 83)
                .unwrap()
                .start,
            80
        );
        assert_eq!(a.document().revision(), 0);
    }
    for op in [
        ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Pattern),
            delta_x: 0.0,
            delta_y: 1.0,
        },
        ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Pattern),
            delta_x: 0.0,
            delta_y: -1.0,
        },
    ] {
        let mut a = app(2);
        a.apply(cadence_app::Cursor::Step(32)).unwrap();
        follow(&mut a);
        a.apply(op.clone()).unwrap();
        assert_eq!(a.playback().follow_mode(), FollowMode::Suspended, "{op:?}");
        assert_eq!(
            a.editor()
                .workspace()
                .material_page(a.playback(), 83)
                .unwrap()
                .origin,
            PageOrigin::Editing
        );
    }
    let mut a = app(4);
    a.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
    a.apply(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Arrange),
        factor: 4.0 / a.editor().workspace().score_state().zoom,
        anchor: None,
    })
    .unwrap();
    a.apply(cadence_app::Cursor::Score(None, 16)).unwrap();
    follow(&mut a);
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 200,
        next_step: 200 + 1,
        playing: true,
        pending: false,
        ..Default::default()
    });
    // Playhead-seeded handoff: horizontal scroll (+1 bar) in Arrange Placements pans +1 bar from the live
    // Follow viewport (176 -> 192) while keeping `arrange_ui.step` parked at 16!
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 16);
    assert_eq!(
        a.editor()
            .workspace()
            .score_state()
            .page_at(a.playback(), 200, 4)
            .start,
        192
    );
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    a.apply(Action::SetFollow { enabled: true }).unwrap();
    let resumed = a
        .editor()
        .workspace()
        .score_state()
        .page_at(a.playback(), 200, 4);
    assert_eq!(resumed.origin, PageOrigin::Transport);
    assert_eq!(resumed.anchor, Some(200));
    assert_eq!(
        resumed.start, 176,
        "bar 13 (step 200) frames with 1-bar leading scrolloff on a 4-bar viewport"
    );
}

#[test]
fn playhead_seeded_follow_handoff_in_arrange_pattern_and_jam() {
    // 1. Arrange Placements: horizontal/vertical scroll suspends Follow and pans from the live Follow viewport
    //    without mutating `arrange_ui.step` or `selected_lane`.
    let mut a = app(4);
    a.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
    a.apply(cadence_app::Cursor::Score(None, 0)).unwrap();
    let lane0 = a.editor().workspace().selection().lane();
    a.press_keys(["t", "w"]).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 135,
        next_step: 136,
        playing: true,
        pending: false,
        ..Default::default()
    }); // bar 9 (bar start = 128)
    let follow_start = a
        .editor()
        .workspace()
        .score_state()
        .page_at(
            a.playback(),
            135,
            a.editor()
                .workspace()
                .score_state()
                .visible_bars(a.document().project()),
        )
        .start;
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: -1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(
        a.editor().workspace().arrange().step,
        0,
        "horizontal scroll must preserve arrange cursor"
    );
    assert_eq!(
        a.editor()
            .workspace()
            .score_state()
            .page_at(
                a.playback(),
                135,
                a.editor()
                    .workspace()
                    .score_state()
                    .visible_bars(a.document().project())
            )
            .start,
        follow_start.saturating_sub(16),
        "horizontal scroll pans -1 bar from Follow viewport"
    );

    // Resume with `T → w`, advance playhead to bar 11 (step 165 -> bar start 160), vertical scroll pans lanes only.
    a.press_keys(["t", "w"]).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 165,
        next_step: 166,
        playing: true,
        pending: false,
        ..Default::default()
    });
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 0.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(
        a.editor().workspace().selection().lane(),
        lane0,
        "vertical lane scroll must preserve selected_lane"
    );

    // 2. Arrange Overview & Lane Roll: horizontal scroll pans viewport from Follow position without moving `arrange_ui.step`.
    a.apply(Action::SetArrangeView {
        view: ArrangeView::Overview,
    })
    .unwrap();
    a.apply(cadence_app::Cursor::Score(None, 0)).unwrap();
    a.press_keys(["t", "w"]).unwrap();
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 98,
        next_step: 99,
        playing: true,
        pending: false,
        ..Default::default()
    });
    let ov_follow_start = a
        .editor()
        .workspace()
        .score_state()
        .page_at(
            a.playback(),
            98,
            a.editor()
                .workspace()
                .score_state()
                .visible_bars(a.document().project()),
        )
        .start;
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(a.editor().workspace().arrange().step, 0);
    assert!(a.editor().workspace().score_state().viewport_start_step >= ov_follow_start);

    a.apply(Action::SetArrangeView {
        view: ArrangeView::Roll,
    })
    .unwrap();
    a.apply(cadence_app::Cursor::Score(None, 0)).unwrap();
    a.press_keys(["t", "w"]).unwrap();
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 100,
        next_step: 101,
        playing: true,
        pending: false,
        ..Default::default()
    });
    let roll_follow_start = a
        .editor()
        .workspace()
        .score_state()
        .page_at(
            a.playback(),
            100,
            a.editor()
                .workspace()
                .score_state()
                .visible_bars(a.document().project()),
        )
        .start;
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(a.editor().workspace().arrange().step, 0);
    assert!(a.editor().workspace().score_state().viewport_start_step >= roll_follow_start);

    // 3. Pattern canvas: horizontal scroll pans `pattern_step_scroll` from Follow page while keeping `cursor` stationary.
    let mut p = app(4);
    p.apply(cadence_app::Cursor::Step(2)).unwrap();
    p.press_keys(["t", "w"]).unwrap();
    p.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 83,
        next_step: 84,
        playing: true,
        pending: false,
        ..Default::default()
    });
    p.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Pattern),
        delta_x: 1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(p.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(
        p.editor().workspace().material_position().step(),
        2,
        "pattern scroll must never move cursor"
    );
    assert!(
        p.editor()
            .workspace()
            .material_page(p.playback(), 83)
            .unwrap()
            .start
            >= 80
    );
    p.press_keys(["t", "w"]).unwrap();
    assert_eq!(p.playback().follow_mode(), FollowMode::Active);
    p.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Pattern),
        delta_x: -1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(p.editor().workspace().material_position().step(), 2);
    assert!(
        p.editor()
            .workspace()
            .material_page(p.playback(), 83)
            .unwrap()
            .start
            < 80
    );

    // 4. Jam mode must not suspend follow or overwrite parked arrange step.
    let mut j = app(4);
    j.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
    j.apply(cadence_app::Cursor::Score(None, 16)).unwrap();
    j.press_keys(["t", "w"]).unwrap();
    j.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 144,
        next_step: 145,
        playing: true,
        pending: false,
        ..Default::default()
    });
    j.apply(cadence_app::StudioCommand::ToggleJam).unwrap();
    assert!(j.bindings().jamming());
    j.press_keys(["l"]).unwrap();
    assert_eq!(j.playback().follow_mode(), FollowMode::Active);
    assert_eq!(j.editor().workspace().arrange().step, 16);
}

#[test]
fn point_entry_edits_saved_position_and_invalid_transactions_do_not_suspend() {
    let mut a = app(2);
    a.apply(cadence_app::Cursor::Step(32)).unwrap();
    follow(&mut a);
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 83,
        next_step: 83 + 1,
        playing: true,
        pending: false,
        ..Default::default()
    });
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 83)
            .unwrap()
            .start,
        16
    );
    a.press_keys(["Enter"]).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 83)
            .unwrap()
            .start,
        32
    );
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.document().revision(), 0);
    follow(&mut a);
    assert!(a
        .apply(Action::Edit {
            edit: Edit::SetValue {
                node: 2,
                step: 99,
                value: Some(4.0)
            }
        })
        .is_err());
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.apply(Action::Edit {
        edit: Edit::SetValue {
            node: 2,
            step: 32,
            value: Some(3.0),
        },
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(a.editor().workspace().material_position().step(), 32);
    assert_eq!(a.document().revision(), 1);
    follow(&mut a);
    a.apply(Action::Undo).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(a.document().revision(), 2);
    follow(&mut a);
    // Even a valid no-op point command explicitly targets the editing material.
    a.apply(Action::Edit {
        edit: Edit::SetValue {
            node: 2,
            step: 32,
            value: Some(2.0),
        },
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    assert_eq!(a.document().revision(), 2);
}

#[test]
fn sound_deck_mixer_and_performance_toggles_keep_follow_active() {
    let mut a = app(4);
    follow(&mut a);
    a.apply(Action::SelectRack {
        rack: RackRef::Rack(1),
    })
    .unwrap();
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Rack),
        delta_x: 1.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    let cutoff_param = InstrumentParam::parse_for_rack(
        "cutoff",
        a.document().project().voice_patch(1).unwrap(),
        false,
    )
    .unwrap();
    a.apply(Action::SetParam {
        address: cadence_core::params::ParamRef::from_voice(1, cutoff_param),
        value: 800.0,
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.apply(Action::Undo).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.apply(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    a.apply(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Rack(1),
    ))
    .unwrap();
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Mixer),
        delta_x: 1.0,
        delta_y: 1.0,
    })
    .unwrap();
    a.press_keys(["w", "s"]).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.apply(Action::SetLaneMuted {
        lane: 1,
        muted: true,
    })
    .unwrap();
    a.apply(Action::SetLaneSolo {
        lane: 2,
        solo: true,
    })
    .unwrap();
    a.apply(Action::Play { playing: true }).unwrap();
    a.apply(Action::RestartLoop).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
}

#[test]
fn source_local_navigation_and_back_do_not_restore_old_follow_mode() {
    let mut a = app(4);
    follow(&mut a);
    a.apply(Action::OpenLocalScope { placement: Some(2) })
        .unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Placement(2)
    );
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    a.apply(Action::SetFollow { enabled: true }).unwrap();
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 83)
            .unwrap()
            .anchor,
        Some(19)
    );
    a.press_keys(["g", "e", "s"]).unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Definition
    );
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    a.press_keys(["Backspace"]).unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Placement(2)
    );
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    a.apply(Action::SetFollow { enabled: true }).unwrap();
    a.apply(Action::SelectNode { node: 2 }).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    a.apply(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    a.apply(Action::SetFollow { enabled: true }).unwrap();
    a.apply(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Bank),
        delta_x: 0.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(
        a.playback().follow_mode(),
        FollowMode::Active,
        "viewport scroll on Bank must preserve FollowMode without mutating selection"
    );
    a.apply(cadence_app::pointer::PerformanceOp::SelectBankMaterial {
        index: 0,
        open: false,
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
}

#[test]
fn cached_song_gaps_and_preview_clocks_remain_separate() {
    let mut a = app(4);
    a.apply(cadence_app::Cursor::Score(None, 16)).unwrap();
    a.apply(cadence_app::Cursor::Step(3)).unwrap();
    follow(&mut a);
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 83,
        next_step: 83 + 1,
        playing: false,
        pending: false,
        ..Default::default()
    });
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 20,
        next_step: 20 + 1,
        playing: false,
        pending: false,
        ..Default::default()
    });
    let held = a
        .editor()
        .workspace()
        .material_page(a.playback(), 20)
        .unwrap();
    assert_eq!((held.start, held.origin), (80, PageOrigin::Held));
    a.apply(Action::Audition {
        node: 4,
        length: Some(320),
    })
    .unwrap();
    assert!(matches!(
        a.editor()
            .workspace()
            .material_context(a.document().project())
            .playback_request(a.playback().playback_clock(51))
            .unwrap()
            .clock,
        PlaybackClock::Audition { .. }
    ));
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 51,
        next_step: 51 + 1,
        playing: false,
        pending: false,
        ..Default::default()
    });
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 51)
            .unwrap()
            .start,
        48
    );
    assert_eq!(
        a.editor()
            .workspace()
            .score_state()
            .page_at(a.playback(), 200, 4)
            .start,
        0
    );
    a.apply(Action::StopAudition).unwrap();
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 20)
            .unwrap(),
        held
    );
    a.apply(Action::Stop).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    assert_eq!(a.playback().transport_step(), 0);
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 0)
            .unwrap()
            .origin,
        PageOrigin::Editing
    );
    assert_eq!(
        a.editor()
            .workspace()
            .score_state()
            .page_at(a.playback(), 0, 4)
            .start,
        0
    );
    assert_eq!(
        (
            a.editor().workspace().material_position().step(),
            a.editor().workspace().arrange().step
        ),
        (3, 16)
    );
}

#[test]
fn off_mixer_and_hidden_pattern_views_do_not_record_invisible_clocks() {
    for hidden in ["off", "mixer", "deck"] {
        let mut a = app(4);
        if hidden != "off" {
            follow(&mut a);
        }
        if hidden == "mixer" {
            a.apply(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        }
        if hidden == "deck" {
            a.apply(Action::SelectRack {
                rack: RackRef::Rack(1),
            })
            .unwrap();
            if !a.layout().zoomed() {
                a.apply(cadence_app::StudioCommand::ToggleZoom).unwrap();
            }
        }
        a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 83,
            next_step: 83 + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        a.apply(StudioCommand::GoDeck(DeckKind::Pattern)).unwrap();
        follow(&mut a);
        assert_eq!(
            a.editor()
                .workspace()
                .material_page(a.playback(), 20)
                .unwrap()
                .origin,
            PageOrigin::Editing,
            "{hidden}"
        );
    }
}

#[test]
fn document_boundaries_clear_old_anchors_but_keep_the_preference() {
    let mut a = app(4);
    follow(&mut a);
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 83,
        next_step: 83 + 1,
        playing: true,
        pending: false,
        ..Default::default()
    });
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 20)
            .unwrap()
            .origin,
        PageOrigin::Held
    );
    a.apply(Action::New {
        title: Some("Another".into()),
    })
    .unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.apply(Action::Undo).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.apply(Action::SelectNode { node: 4 }).unwrap();
    follow(&mut a);
    a.apply(cadence_app::Cursor::Step(3)).unwrap();
    assert_eq!(
        a.editor()
            .workspace()
            .material_page(a.playback(), 20)
            .unwrap()
            .origin,
        PageOrigin::Editing
    );
}
