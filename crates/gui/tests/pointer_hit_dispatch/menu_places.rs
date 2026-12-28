//! `Q` and right-click open the same menu in the same place, and it acts on exactly what is under
//! the pointer.
use super::*;
use cadence_app::layout::MaterialEditScope;
use cadence_app::pointer::{MaterialOp, ScoreOp};
use cadence_core::music::{ChordTone, Pitch};

fn q_at(app: &mut App, [x, y]: [f32; 2]) {
    app.clear_hover_suppression();
    let (frame, dl) = render_frame(app);
    let mut pointer = PointerController::new();
    let mods = PointerMods::default();
    let over = PointerEvent::Move { x, y, mods };
    pointer.handle_event_at(Instant::now(), over, app, &frame, dl.hits());
    let menu = app.workspace_pie_for_key('q').unwrap();
    pointer.begin_key_pie(menu, app, &frame, dl.hits(), [x, y]);
    pointer.finish_key_pie('q', app, &frame);
}

fn q(app: &mut App, target: HitTarget) {
    let (_, dl) = render_frame(app);
    let at = visible_hit_point(&dl, target);
    q_at(app, at);
}

/// `Q` as a plain key press, the way a script sends it.
fn typed_q(app: &mut App, target: HitTarget) {
    let (frame, dl) = render_frame(app);
    let [x, y] = visible_hit_point(&dl, target);
    let mods = PointerMods::default();
    let over = PointerEvent::Move { x, y, mods };
    PointerController::new().handle_event_at(Instant::now(), over, app, &frame, dl.hits());
    app.press_keys(["q"]).unwrap();
}

fn right_click(app: &mut App, target: HitTarget) {
    let (frame, dl) = render_frame(app);
    let [x, y] = visible_hit_point(&dl, target);
    let mods = PointerMods::default();
    let click = SyntheticPointerGesture::RightClick { x, y, mods };
    PointerController::new().apply_synthetic_gesture(click, app, &frame, dl.hits());
}

fn drawn(app: &App, wanted: impl Fn(HitTarget) -> bool) -> HitTarget {
    let (_, dl) = render_frame(app);
    let mut targets = dl.hits().entries().iter().map(|entry| entry.target);
    targets.find(|&target| wanted(target)).expect("a target")
}

/// Score on the left with the keys, and `other` beside it under the pointer.
fn score_beside(other: DeckKind) -> App {
    let mut app = demo_app("menus");
    app.press_keys(["z", "d", "1"]).unwrap();
    app.open_deck(other).unwrap();
    app.open_deck(DeckKind::Arrange).unwrap();
    app.clear_hover_suppression();
    app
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

#[test]
fn q_and_right_click_open_the_same_menu_in_the_same_place() {
    for lens in [
        DeckKind::Pattern,
        DeckKind::Rack,
        DeckKind::Mixer,
        DeckKind::Bank,
        DeckKind::Macros,
        DeckKind::Orbit,
        DeckKind::Graph,
    ] {
        for target in one_of_each(&score_beside(lens)) {
            let [by_key, by_click, typed] = [q, right_click, typed_q].map(|open| {
                let mut app = score_beside(lens);
                open(&mut app, target);
                let menu = app.radial().map(|menu| menu.active_ring().unwrap());
                let items = menu.map(|ring| {
                    let labels = ring.petals.iter().map(|petal| petal.label.clone());
                    (ring.title.clone(), labels.collect::<Vec<_>>())
                });
                (items, format!("{:?}", place(&app)))
            });
            assert_eq!(by_key, by_click, "{target:?}");
            assert_eq!(typed.0, by_click.0, "{target:?}");
        }
    }
}

#[test]
fn deleting_a_note_from_its_menu_takes_you_to_that_note() {
    let mut app = score_beside(DeckKind::Pattern);
    let cursor = app.cursor();
    let note = drawn(
        &app,
        |t| matches!(t, HitTarget::Pattern(PatternHit::NoteBar { step, .. }) if step != cursor),
    );
    let HitTarget::Pattern(PatternHit::NoteBar { step, .. }) = note else {
        unreachable!()
    };
    let node = app.selected_node();
    let notes = |app: &App, step| app.value_of(node, app.scope(), step).unwrap();
    let (here, there) = (notes(&app, cursor), notes(&app, step));
    q(&mut app, note);
    app.press_keys(["x"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    assert_eq!(app.cursor(), step);
    assert_ne!(notes(&app, step), there);
    assert_eq!(notes(&app, cursor), here);
}

#[test]
fn right_clicking_a_macro_handle_selects_that_macro() {
    let mut app = score_beside(DeckKind::Macros);
    right_click(&mut app, HitTarget::Macros(MacroHit::AssignHandle(1)));
    assert_eq!(app.macro_ui().slot(), 1);
}

/// A phrase whose last stage is `wanted`, open in the Material Rack and edited for one visit.
fn stage_in_one_visit(wanted: fn(&NodeBody) -> bool) -> (App, u64) {
    let mut app = demo_app("one_visit");
    app.press_keys(["z", "d", "1"]).unwrap();
    let project = app.project();
    let (lane_id, placement) = project
        .lanes
        .iter()
        .find_map(|lane| {
            let mut placements = lane.placements.iter();
            let placement = placements.find(|p| wanted(&project.node(p.node).unwrap().body))?;
            Some((lane.id, placement.clone()))
        })
        .expect("such a phrase");
    let start_step = placement.start_step as u32;
    let visit = project.instance_at(u64::from(start_step)).unwrap().0.id;
    app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
        lane_id,
        placement_id: placement.id,
        start_step,
    })
    .unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    let scope = MaterialEditScope::ThisVisit(visit);
    app.apply_pointer_op(MaterialOp::SetMaterialEditScope { tile, scope })
        .unwrap();
    (app, visit)
}

/// The visit's own copy of the stage.
fn own_stage(app: &App, visit: u64) -> Option<NodeBody> {
    let (_, own) = *app.project().instance(visit)?.node_overrides.first()?;
    Some(app.project().node(own)?.body.clone())
}

#[test]
fn a_dial_follows_the_visits_own_stage_as_it_comes_and_goes() {
    let (mut app, visit) = stage_in_one_visit(|body| {
        matches!(body, NodeBody::Apply { .. }) && !body.supported_params().is_empty()
    });
    let dial = drawn(&app, |target| {
        matches!(target, HitTarget::Pattern(PatternHit::TransformDial { .. }))
    });
    q(&mut app, dial);
    let mut seen = Vec::new();
    for _ in 0..3 {
        app.press_keys(["Right"]).unwrap();
        seen.push(own_stage(&app, visit).unwrap());
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "{seen:?}");
    while own_stage(&app, visit).is_some() {
        app.apply(Action::Undo).unwrap();
    }
    assert!(app.radial().is_some());
    app.press_keys(["Right"]).unwrap();
    assert_eq!(own_stage(&app, visit).as_ref(), Some(&seen[0]));
}

#[test]
fn a_dial_turned_for_one_visit_moves_what_that_visit_plays_when_its_section_differs() {
    let (mut app, visit) = stage_in_one_visit(|body| {
        matches!(body, NodeBody::Apply { .. }) && !body.supported_params().is_empty()
    });
    let is_dial =
        |target: HitTarget| matches!(target, HitTarget::Pattern(PatternHit::TransformDial { .. }));
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    let section = app.project().instance(visit).unwrap().section;
    let [for_section, for_visit] = [
        MaterialEditScope::SharedSection(section),
        MaterialEditScope::ThisVisit(visit),
    ];
    let edit_for = |app: &mut App, scope| {
        app.apply_pointer_op(MaterialOp::SetMaterialEditScope { tile, scope })
            .unwrap();
    };
    edit_for(&mut app, for_section);
    let dial = drawn(&app, is_dial);
    q(&mut app, dial);
    app.press_keys(["Right", "Esc"]).unwrap();
    edit_for(&mut app, for_visit);
    let before_drag = app.project().clone();
    let copies = |app: &App| app.project().instance(visit).unwrap().node_overrides.len();

    let dial = drawn(&app, is_dial);
    q(&mut app, dial);
    let mut seen = Vec::new();
    for _ in 0..3 {
        app.press_keys(["Right"]).unwrap();
        seen.push(own_stage(&app, visit).unwrap());
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "{seen:?}");
    assert_eq!(copies(&app), 1);
    app.press_keys(["Esc", "Ctrl+z", "Ctrl+z", "Ctrl+z"])
        .unwrap();
    assert_eq!(*app.project(), before_drag);

    let dial = drawn(&app, is_dial);
    let (frame, dl) = render_frame(&app);
    let [x, y] = visible_hit_point(&dl, dial);
    let drag = SyntheticPointerGesture::Drag {
        from_x: x,
        from_y: y,
        to_x: x,
        to_y: y - 60.0,
        button: PointerButtonKind::Left,
        mods: PointerMods::default(),
        steps: 6,
    };
    PointerController::new().apply_synthetic_gesture(drag, &mut app, &frame, dl.hits());
    assert_eq!(copies(&app), 1);
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(*app.project(), before_drag);
}

#[test]
fn w_twice_puts_a_visits_stage_back() {
    let can_bypass =
        |body: &NodeBody| matches!(body, NodeBody::Apply { op, .. } if op.can_bypass());
    let (mut app, visit) = stage_in_one_visit(can_bypass);
    let chip = drawn(&app, |target| {
        let HitTarget::Pattern(PatternHit::StageChip { node_id, .. }) = target else {
            return false;
        };
        can_bypass(&app.project().node(node_id).unwrap().body)
    });
    let (frame, dl) = render_frame(&app);
    let [x, y] = visible_hit_point(&dl, chip);
    let mods = PointerMods::default();
    let over = PointerEvent::Move { x, y, mods };
    PointerController::new().handle_event_at(Instant::now(), over, &mut app, &frame, dl.hits());
    let bypassed = |app: &App| match own_stage(app, visit).unwrap() {
        NodeBody::Apply { bypassed, .. } => bypassed,
        body => panic!("{body:?}"),
    };
    app.press_keys(["w"]).unwrap();
    assert!(bypassed(&app));
    app.press_keys(["w"]).unwrap();
    assert!(!bypassed(&app));
}

#[test]
fn a_new_phrase_lands_under_the_pointer() {
    let mut app = demo_app("lane");
    app.press_keys(["z", "d", "1"]).unwrap();
    let (frame, dl) = render_frame(&app);
    let score = find_arrange_view(&frame);
    let (lane, at, pointed) = score
        .lanes
        .iter()
        .find_map(|lane| {
            let row = HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id: lane.id });
            let bounds = dl.hits().find_target(row)?.bounds;
            (4..19).rev().find_map(|i| {
                let across = i as f32 / 20.0;
                let at = [bounds.x + bounds.w * across, bounds.y + bounds.h * 0.5];
                let step = score.page_start_step + (score.page_steps as f32 * across) as usize;
                let taken = |p: &cadence_app::view::ArrangePlacementBlock| {
                    (p.start_step as usize..(p.start_step + p.length_steps) as usize)
                        .contains(&step)
                };
                let free = !lane.placements.iter().any(taken);
                let hit = dl.hits().hit_test(at[0], at[1]).map(|hit| hit.target);
                (free && hit == Some(row)).then_some((lane.id, at, step))
            })
        })
        .expect("an empty spot");
    app.press_keys(["2"]).unwrap();
    let placed = |app: &App| {
        let lane = app.project().lanes.iter().find(|l| l.id == lane).unwrap();
        lane.placements.clone()
    };
    let before = placed(&app);
    q_at(&mut app, at);
    app.press_keys(["c"]).unwrap();
    let after = placed(&app);
    let fresh = after
        .iter()
        .find(|placement| before.iter().all(|old| old.id != placement.id))
        .expect("a new placement");
    let bar = pointed as i32 / 16 * 16;
    assert_eq!(fresh.start_step, bar, "pointed at step {pointed}");
}

#[test]
fn a_chord_note_held_by_its_edge_or_stem_is_the_one_the_menu_removes() {
    let tone = |degree| ChordTone {
        pitch: Pitch::degree(degree),
        velocity: Velocity::new(0.75).unwrap(),
        gate: NoteGate::new(1.0).unwrap(),
    };
    let mut project = Project::demo();
    let node = project
        .nodes
        .iter_mut()
        .find(|node| matches!(node.body, NodeBody::Notes { .. }))
        .unwrap();
    let id = node.id;
    let NodeBody::Notes { events, .. } = &mut node.body else {
        unreachable!()
    };
    *events = vec![NoteEvent::degree(4, 1).with_chord(vec![tone(3), tone(5)])];
    for (voice, left) in [(0, [3, 5]), (1, [1, 5]), (2, [1, 3])] {
        for stem in [false, true] {
            let mut app = App::new_in_memory(project.clone(), "chord.json".into()).unwrap();
            app.press_keys(["z", "d", "1"]).unwrap();
            app.apply(Action::SelectNode { node: id }).unwrap();
            app.open_deck(DeckKind::Pattern).unwrap();
            app.open_deck(DeckKind::Arrange).unwrap();
            let (_, dl) = render_frame(&app);
            let held = dl.hits().entries().iter().map(|entry| entry.target);
            let held = held.clone().find(|target| match *target {
                HitTarget::Pattern(PatternHit::NoteResizeRight { voice: v, .. }) => {
                    !stem && v == voice
                }
                HitTarget::Pattern(PatternHit::VelocityStem { voice: v, .. }) => stem && v == voice,
                _ => false,
            });
            let Some(held) = held else {
                assert!(stem, "every voice has an edge");
                continue;
            };
            q(&mut app, held);
            app.press_keys(["x"]).unwrap();
            let NodeBody::Notes { events, .. } = &app.project().node(id).unwrap().body else {
                unreachable!()
            };
            let mut pitches = vec![events[0].pitch];
            pitches.extend(events[0].chord.iter().map(|tone| tone.pitch));
            assert_eq!(pitches, left.map(Pitch::degree), "voice {voice}");
        }
    }
}

#[test]
fn a_slices_menu_plays_that_slice() {
    let tmp = TempDirGuard::new("slice-menu");
    let mut app = sample_app(&tmp);
    app.set_zoomed(false);
    app.open_deck(DeckKind::Arrange).unwrap();
    q(&mut app, HitTarget::Sample(SampleHit::SliceFlag(1)));
    app.press_keys(["a"]).unwrap();
    assert!(app.status().contains("Hit 2"), "{}", app.status());
}

#[test]
fn a_header_button_answers_for_its_own_lens() {
    let mut app = demo_app("header");
    app.press_keys(["z", "d", "2", "1"]).unwrap();
    let (frame, _) = render_frame(&app);
    let other = frame.decks.iter().find(|p| p.id != frame.focused).unwrap();
    for button in [
        ChromeHit::TilePinButton(other.id),
        ChromeHit::TileCloseButton(other.id),
    ] {
        q(&mut app, HitTarget::Chrome(ChromeHit::TileHeader(other.id)));
        let own = app.radial().unwrap().active_ring().unwrap().title.clone();
        app.press_keys(["Esc"]).unwrap();
        q(&mut app, HitTarget::Chrome(button));
        assert_eq!(app.radial().unwrap().active_ring().unwrap().title, own);
        app.press_keys(["Esc"]).unwrap();
    }
}
