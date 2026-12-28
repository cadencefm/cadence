//! Play a phrase, reach into another lens, and continue at the original edit point.
use super::*;

fn mix() -> (App, PointerController, RackRef) {
    let mut project = Project::demo();
    let next = project.max_id() + 1;
    let echo = project.racks.iter_mut().find(|r| r.name == "Echo").unwrap();
    echo.chain
        .push(EffectDevice::from_kind_name(next, "drive").unwrap());
    let mut app = App::new_in_memory(project, "mix.json".into()).unwrap();
    app.press_keys(["z", "d", "3", "1"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));
    let rack = RackRef::Rack(
        app.project()
            .racks
            .iter()
            .find(|r| r.name == "Music")
            .unwrap()
            .id,
    );
    assert_ne!(rack, app.selected_rack());
    app.apply(Action::Play { playing: true }).unwrap();
    (app, PointerController::new(), rack)
}

fn point(app: &mut App, pointer: &mut PointerController, target: HitTarget) {
    let (frame, dl) = render_frame(app);
    let [x, y] = visible_hit_point(&dl, target);
    pointer.handle_event_at(
        Instant::now(),
        PointerEvent::Move {
            x,
            y,
            mods: PointerMods::default(),
        },
        app,
        &frame,
        dl.hits(),
    );
}

#[test]
fn mute_solo_and_fit_leave_the_score_ready_for_the_next_gesture() {
    let (mut app, mut pointer, rack) = mix();
    let score = app.focus_context();
    let selected = app.selected_rack();
    let lane = app.selected_lane().unwrap();
    let initial = app.flags().clone();
    let revision = app.revision();
    app.zoom_deck_horizontal(DeckKind::Mixer, 1.5);
    assert!(find_mixer_view(&render_frame(&app).0).zoom.horizontal() > 1.);
    point(
        &mut app,
        &mut pointer,
        HitTarget::Mixer(MixerHit::Strip(rack)),
    );
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.focus_context(), score);
    assert_eq!(app.selected_rack(), selected);
    assert!(app.flags().rack_muted(rack));
    app.press_keys(["w", "s"]).unwrap();
    assert!(app.flags().rack_solo(rack));
    assert_eq!(app.selected_rack(), selected);
    app.press_keys(["s", "f"]).unwrap();
    assert_eq!(app.focus_context(), score);
    assert_eq!(find_mixer_view(&render_frame(&app).0).zoom.horizontal(), 1.);
    assert_eq!(app.flags(), &initial);
    assert_eq!(app.revision(), revision);
    assert!(app.playing());

    point(
        &mut app,
        &mut pointer,
        HitTarget::Arrange(ArrangeHit::LaneMute { lane_id: lane }),
    );
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().lane_muted(lane));
    assert!(!app.flags().rack_muted(rack));
}

#[test]
fn every_row_of_a_strip_mutes_and_solos_it_but_an_empty_header_does_not() {
    let (mut app, mut pointer, _) = mix();
    let project = app.project();
    let rack = project
        .racks
        .iter()
        .filter(|rack| !rack.out.sends.is_empty())
        .map(|rack| RackRef::Rack(rack.id))
        .find(|&rack| project.ducks.iter().any(|duck| duck.target == rack))
        .unwrap();
    let score = app.focus_context();
    let selected = app.selected_rack();
    let initial = app.flags().clone();
    let revision = app.revision();
    for slot in [MixerSlot::Send(0), MixerSlot::Output, MixerSlot::Duck(0)] {
        point(
            &mut app,
            &mut pointer,
            HitTarget::Mixer(MixerHit::DetailRow { rack, slot }),
        );
        app.press_keys(["w"]).unwrap();
        assert!(app.flags().rack_muted(rack), "{slot:?}");
        app.press_keys(["w", "s"]).unwrap();
        assert!(app.flags().rack_solo(rack), "{slot:?}");
        app.press_keys(["s"]).unwrap();
        assert_eq!(app.flags(), &initial, "{slot:?}");
    }
    let mixer = app.layout().find_kind(DeckKind::Mixer).unwrap();
    point(
        &mut app,
        &mut pointer,
        HitTarget::Chrome(ChromeHit::TileHeader(mixer)),
    );
    app.press_keys(["w", "s"]).unwrap();
    assert_eq!(app.flags(), &initial);
    assert_eq!(app.focus_context(), score);
    assert_eq!(app.selected_rack(), selected);
    assert_eq!(app.revision(), revision);
}

#[test]
fn insert_bypass_tracks_the_device_and_rejects_a_replacement_at_the_same_row() {
    let (mut app, mut pointer, _) = mix();
    let rack = RackRef::Rack(
        app.project()
            .racks
            .iter()
            .find(|r| r.name == "Echo")
            .unwrap()
            .id,
    );
    let score = app.focus_context();
    let selected = app.selected_rack();
    let device = app.rack_effect_id(rack, 0).unwrap();
    let neighbor = app.rack_effect_id(rack, 1).unwrap();
    let initial = app.flags().clone();
    let hit = HitTarget::Mixer(MixerHit::DetailRow {
        rack,
        slot: MixerSlot::Insert(0),
    });
    point(&mut app, &mut pointer, hit);
    let (frame, _) = render_frame(&app);
    let hint = find_mixer_view(&frame).shortcut_hint.as_deref().unwrap();
    assert!(
        hint.contains("bypass") && hint.contains("solo Echo"),
        "{hint}"
    );
    app.press_keys(["s"]).unwrap();
    assert!(app.flags().rack_solo(rack));
    app.press_keys(["s"]).unwrap();
    assert_eq!(app.flags(), &initial);
    app.press_keys(["w"]).unwrap();
    assert!(app.effect(device).unwrap().1.bypassed);
    assert!(!app.effect(neighbor).unwrap().1.bypassed);
    assert_eq!(app.focus_context(), score);
    assert_eq!(app.selected_rack(), selected);
    app.apply(Action::Undo).unwrap();
    assert!(!app.effect(device).unwrap().1.bypassed);
    point(&mut app, &mut pointer, hit);
    let pending = app.hovered_context().unwrap();
    app.apply(Action::DeleteEffect { device }).unwrap();
    assert_eq!(app.rack_effect_id(rack, 0), Some(neighbor));
    app.set_hovered_context(Some(pending));
    let revision = app.revision();
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.revision(), revision);
    assert!(!app.effect(neighbor).unwrap().1.bypassed);
    assert_eq!(app.flags(), &initial);
}

#[test]
fn parked_pointer_yields_to_navigation_until_it_moves_again() {
    let (mut app, mut pointer, rack) = mix();
    let lane = app.selected_lane().unwrap();
    let hit = HitTarget::Mixer(MixerHit::Fader(rack));
    point(&mut app, &mut pointer, hit);
    let (frame, dl) = render_frame(&app);
    let hint = find_mixer_view(&frame).shortcut_hint.as_deref().unwrap();
    assert!(
        hint.contains("Music") && hint.contains("W mute") && hint.contains("S solo"),
        "{hint}"
    );
    assert!(dl.text_runs().any(|run| run.text.contains(hint)));
    app.press_keys(["w"]).unwrap();
    let (frame, dl) = render_frame(&app);
    pointer.sync_hover_with_app(&mut app, &frame, dl.hits());
    assert!(find_mixer_view(&frame)
        .shortcut_hint
        .as_ref()
        .unwrap()
        .contains("unmute"));
    app.press_keys(["w", "4", "1"]).unwrap();
    let (frame, dl) = render_frame(&app);
    pointer.sync_hover_with_app(&mut app, &frame, dl.hits());
    assert!(find_mixer_view(&frame).shortcut_hint.is_none());
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().lane_muted(lane));
    assert!(!app.flags().rack_muted(rack));
    point(
        &mut app,
        &mut pointer,
        HitTarget::Mixer(MixerHit::Pan(rack)),
    );
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().rack_muted(rack));
    assert!(app.flags().lane_muted(lane));
}

#[test]
fn master_has_mute_but_no_solo_and_jam_keeps_its_keys() {
    let (mut app, mut pointer, _) = mix();
    point(
        &mut app,
        &mut pointer,
        HitTarget::Mixer(MixerHit::Strip(RackRef::Master)),
    );
    let (frame, _) = render_frame(&app);
    let hint = find_mixer_view(&frame).shortcut_hint.as_deref().unwrap();
    assert!(hint.contains("mute") && !hint.contains("solo"));
    app.press_keys(["s"]).unwrap();
    assert!(app.flags().is_empty());
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().rack_muted(RackRef::Master));
    app.press_keys(["w", "Ctrl+j"]).unwrap();
    let (frame, _) = render_frame(&app);
    assert!(find_mixer_view(&frame).shortcut_hint.is_none());
    app.press_keys(["w", "s"]).unwrap();
    assert!(app.flags().is_empty());
}
#[test]
fn a_mixer_hit_cannot_cross_a_document_boundary_even_with_identical_ids() {
    let (mut original, mut pointer, rack) = mix();
    point(
        &mut original,
        &mut pointer,
        HitTarget::Mixer(MixerHit::Strip(rack)),
    );
    let (mut next, _, same_rack) = mix();
    assert_eq!(rack, same_rack);
    assert_eq!(original.revision(), next.revision());
    let score = next.focus_context();
    next.set_hovered_context(original.hovered_context());
    next.press_keys(["w", "s"]).unwrap();
    assert!(next.flags().is_empty());
    assert_eq!(next.focus_context(), score);
}

#[test]
fn global_transport_chrome_leaves_the_keyboard_on_the_selected_strip() {
    let (mut app, mut pointer, _) = mix();
    app.open_deck(DeckKind::Mixer).unwrap();
    let strip = app.selected_rack();
    let focus = app.focus_context();
    app.zoom_deck_horizontal(DeckKind::Mixer, 1.5);
    point(
        &mut app,
        &mut pointer,
        HitTarget::Chrome(ChromeHit::PlayToggle),
    );
    app.press_keys(["w", "s", "f"]).unwrap();
    assert!(app.flags().rack_muted(strip));
    assert!(app.flags().rack_solo(strip));
    assert_eq!(app.focus_context(), focus);
    assert_eq!(find_mixer_view(&render_frame(&app).0).zoom.horizontal(), 1.);
}

#[test]
fn stopped_insert_hint_settles_after_one_refresh_without_pointer_motion() {
    let (mut app, mut pointer, _) = mix();
    app.apply(Action::Stop).unwrap();
    let rack = RackRef::Rack(
        app.project()
            .racks
            .iter()
            .find(|r| r.name == "Echo")
            .unwrap()
            .id,
    );
    let hit = HitTarget::Mixer(MixerHit::DetailRow {
        rack,
        slot: MixerSlot::Insert(0),
    });
    point(&mut app, &mut pointer, hit);
    app.press_keys(["w"]).unwrap();
    let (first, dl) = render_frame(&app);
    assert!(pointer.sync_hover_with_app(&mut app, &first, dl.hits()));
    let (settled, dl) = render_frame(&app);
    assert!(find_mixer_view(&settled)
        .shortcut_hint
        .as_deref()
        .unwrap()
        .contains("enable"));
    assert!(!pointer.sync_hover_with_app(&mut app, &settled, dl.hits()));
    assert!(!app.playing());
}

#[test]
fn crossing_unhighlighted_headers_repaints_only_when_the_target_changes() {
    let (mut app, mut pointer, _) = mix();
    app.apply(Action::Stop).unwrap();
    let mut header = |kind| {
        let (frame, dl) = render_frame(&app);
        let id = app.layout().find_kind(kind).unwrap();
        let [x, y] = visible_hit_point(&dl, HitTarget::Chrome(ChromeHit::TileHeader(id)));
        pointer
            .handle_event_at(
                Instant::now(),
                PointerEvent::Move {
                    x,
                    y,
                    mods: PointerMods::default(),
                },
                &mut app,
                &frame,
                dl.hits(),
            )
            .redraw
    };
    header(DeckKind::Arrange);
    assert!(header(DeckKind::Mixer));
    assert!(!header(DeckKind::Mixer));
    assert!(header(DeckKind::Arrange));
}

#[test]
fn output_monitor_owns_no_mute_or_solo_and_leaves_the_next_gesture_on_the_score() {
    let (mut app, mut pointer, rack) = mix();
    app.apply(Action::SetMonitor { visible: true }).unwrap();
    let tile = app.layout().find_kind(DeckKind::Output).unwrap();
    let lane = app.selected_lane().unwrap();
    let score = app.focus_context();
    let selected = app.selected_rack();
    let revision = app.revision();
    let initial = app.flags().clone();
    for target in [
        ChromeHit::DeckBody {
            tile,
            kind: DeckKind::Output,
        },
        ChromeHit::TileHeader(tile),
    ] {
        point(&mut app, &mut pointer, HitTarget::Chrome(target));
        for key in ["w", "s"] {
            app.press_keys([key]).unwrap();
            assert_eq!(app.flags(), &initial);
            assert_eq!(app.focus_context(), score);
            assert_eq!(app.selected_rack(), selected);
            assert_eq!(app.revision(), revision);
            assert!(app.playing());
        }
    }
    point(
        &mut app,
        &mut pointer,
        HitTarget::Arrange(ArrangeHit::LaneMute { lane_id: lane }),
    );
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().lane_muted(lane));
    app.press_keys(["w"]).unwrap();
    point(
        &mut app,
        &mut pointer,
        HitTarget::Mixer(MixerHit::Strip(rack)),
    );
    app.press_keys(["s"]).unwrap();
    assert!(app.flags().rack_solo(rack));
    assert_eq!(app.focus_context(), score);
}

#[test]
fn focused_monitor_never_falls_through_to_a_previous_rack() {
    let (mut app, mut pointer, _) = mix();
    app.apply(Action::SetMonitor { visible: true }).unwrap();
    let tile = app.layout().find_kind(DeckKind::Output).unwrap();
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut pointer,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::DeckBody {
            tile,
            kind: DeckKind::Output,
        }),
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Output));
    point(
        &mut app,
        &mut pointer,
        HitTarget::Chrome(ChromeHit::PlayToggle),
    );
    app.press_keys(["w", "s"]).unwrap();
    assert!(app.flags().is_empty());
    assert_eq!(app.layout().focus(), tile);
    point(
        &mut app,
        &mut pointer,
        HitTarget::Mixer(MixerHit::Strip(RackRef::Master)),
    );
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().rack_muted(RackRef::Master));
    assert_eq!(app.layout().focus(), tile);
}
