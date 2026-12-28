//! Open the menu of something in another lens and carry on from where you were.
use super::*;

/// Score on the left with the keys, and `other` beside it under the pointer.
fn score_beside(other: DeckKind) -> App {
    let mut app = demo_app("menus_in_place");
    app.press_keys(["z", "d", "1"]).unwrap();
    app.open_deck(other).unwrap();
    app.open_deck(DeckKind::Arrange).unwrap();
    app.clear_hover_suppression();
    app
}

/// Point at a target and tap `Q`.
fn tap_q(app: &mut App, target: HitTarget) {
    let (frame, dl) = render_frame(app);
    let [x, y] = visible_hit_point(&dl, target);
    let mut pointer = PointerController::new();
    let mods = PointerMods::default();
    pointer.handle_event_at(
        Instant::now(),
        PointerEvent::Move { x, y, mods },
        app,
        &frame,
        dl.hits(),
    );
    let menu = app.workspace_pie_for_key('q').unwrap();
    pointer.begin_key_pie(menu, app, &frame, dl.hits(), [x, y]);
    pointer.finish_key_pie('q', app, &frame);
    assert!(app.radial().is_some(), "{target:?} has a menu");
}

/// Everything the next key would act on.
fn place(app: &App) -> impl PartialEq + std::fmt::Debug {
    (
        app.layout().focus(),
        app.selected_lane(),
        app.selected_placement(),
        app.selected_node(),
        app.selected_rack(),
        app.arrange_ui().step,
        (app.cursor(), app.note_voice()),
    )
}

/// One visible target of each kind in the lens beside the Score.
fn one_of_each(app: &App) -> Vec<HitTarget> {
    let (_, dl) = render_frame(app);
    let mut kinds = std::collections::HashSet::new();
    dl.hits()
        .entries()
        .iter()
        .filter(|entry| {
            let [x, y] = entry.shape.anchor_point();
            dl.hits().hit_test(x, y).map(|top| top.target) == Some(entry.target)
        })
        .map(|entry| entry.target)
        .filter(|target| !matches!(target, HitTarget::Chrome(_)))
        .filter(|target| {
            let name = format!("{target:?}");
            kinds.insert(name.split([' ', '{', '0']).next().unwrap().to_owned())
        })
        .collect()
}

fn hit(app: &App, pick: impl Fn(&HitTarget) -> bool) -> HitTarget {
    let (_, dl) = render_frame(app);
    let found = dl.hits().entries().iter().rev().map(|entry| entry.target);
    found.into_iter().find(pick).expect("target is on screen")
}

#[test]
fn closing_a_menu_leaves_you_where_you_were() {
    for lens in [
        DeckKind::Pattern,
        DeckKind::Rack,
        DeckKind::Mixer,
        DeckKind::Bank,
        DeckKind::Macros,
    ] {
        let mut app = score_beside(lens);
        let before = place(&app);
        for target in one_of_each(&app) {
            tap_q(&mut app, target);
            assert_eq!(place(&app), before, "{target:?} open");
            app.press_keys(["esc"]).unwrap();
            assert!(app.radial().is_none());
            assert_eq!(place(&app), before, "{target:?} closed");
        }
    }
}

#[test]
fn muting_a_strip_from_its_menu_keeps_you_in_the_score() {
    let mut app = score_beside(DeckKind::Mixer);
    let before = place(&app);
    let strip = hit(&app, |t| {
        matches!(t, HitTarget::Mixer(MixerHit::Strip(RackRef::Rack(_))))
    });
    let HitTarget::Mixer(MixerHit::Strip(RackRef::Rack(rack))) = strip else {
        unreachable!()
    };
    tap_q(&mut app, strip);
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().muted_racks.contains(&rack));
    assert_eq!(place(&app), before);
}

#[test]
fn deleting_a_note_from_its_menu_takes_you_to_that_note() {
    let mut app = score_beside(DeckKind::Pattern);
    let cursor = app.cursor();
    let note = hit(
        &app,
        |t| matches!(t, HitTarget::Pattern(PatternHit::NoteBar { step, .. }) if *step != cursor),
    );
    let HitTarget::Pattern(PatternHit::NoteBar { step, .. }) = note else {
        unreachable!()
    };
    let node = app.selected_node();
    let notes = |app: &App, step| app.value_of(node, app.scope(), step).unwrap();
    let (here, there) = (notes(&app, cursor), notes(&app, step));
    tap_q(&mut app, note);
    app.press_keys(["x"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    assert_eq!(app.cursor(), step);
    assert_ne!(notes(&app, step), there);
    assert_eq!(notes(&app, cursor), here);
}

#[test]
fn a_menu_still_knows_its_strip_after_you_turn_its_fader() {
    let mut app = score_beside(DeckKind::Mixer);
    let strip = hit(
        &app,
        |t| matches!(t, HitTarget::Mixer(MixerHit::Strip(rack)) if *rack != app.selected_rack()),
    );
    let HitTarget::Mixer(MixerHit::Strip(rack)) = strip else {
        unreachable!()
    };
    tap_q(&mut app, strip);
    let song = app.project().clone();
    app.press_keys(["1", "r", "backspace"]).unwrap();
    assert_ne!(*app.project(), song, "the fader moved");
    app.press_keys(["r", "g"]).unwrap();
    assert_eq!(app.selected_rack(), rack);
    assert_eq!(app.mode_name(), "PICK");
}

#[test]
fn right_clicking_a_macro_handle_selects_that_macro() {
    let mut app = score_beside(DeckKind::Macros);
    let handle = HitTarget::Macros(MacroHit::AssignHandle(1));
    let (frame, dl) = render_frame(&app);
    let [x, y] = visible_hit_point(&dl, handle);
    PointerController::new().apply_synthetic_gesture(
        SyntheticPointerGesture::RightClick {
            x,
            y,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(app.macro_ui().slot(), 1);
}
