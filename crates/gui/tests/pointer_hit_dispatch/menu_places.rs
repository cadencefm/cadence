//! A `Q` menu edits what it was opened over, at the detail it was opened at, even while the
//! player is working in another lens.
use super::*;
use cadence_app::layout::MaterialEditScope;
use cadence_app::pointer::{MaterialOp, ScoreOp, WorkspaceOp};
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

fn drawn(app: &App, wanted: impl Fn(HitTarget) -> bool) -> HitTarget {
    let (_, dl) = render_frame(app);
    let mut targets = dl.hits().entries().iter().map(|entry| entry.target);
    targets.find(|&target| wanted(target)).expect("a target")
}

/// A phrase made by a transform with a dial, open in a Material Rack beside the Score.
fn stage_beside_the_score() -> (App, u64, u64) {
    let mut app = demo_app("scope");
    app.press_keys(["z", "d", "1"]).unwrap();
    let project = app.project();
    let (lane_id, placement) = project
        .lanes
        .iter()
        .find_map(|lane| {
            let dials = |node| {
                let body = &project.node(node).unwrap().body;
                matches!(body, NodeBody::Apply { .. }) && !body.supported_params().is_empty()
            };
            let placement = lane.placements.iter().find(|p| dials(p.node))?;
            Some((lane.id, placement.clone()))
        })
        .expect("a transformed phrase");
    app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
        lane_id,
        placement_id: placement.id,
        start_step: placement.start_step.max(0) as u32,
    })
    .unwrap();
    (app, placement.id, placement.node)
}

/// The visit that plays a placement, and the placement's first step.
fn visit_of(app: &App, placement: u64) -> (u64, u32) {
    let mut placements = app.project().lanes.iter().flat_map(|lane| &lane.placements);
    let start = placements.find(|p| p.id == placement).unwrap().start_step;
    let (visit, _) = app.project().instance_at(start as u64).unwrap();
    (visit.id, start as u32)
}

fn edit_in(app: &mut App, scope: MaterialEditScope, focused: DeckKind) {
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(MaterialOp::SetMaterialEditScope { tile, scope })
        .unwrap();
    let focused = app.layout().find_kind(focused).unwrap();
    app.apply_pointer_op(WorkspaceOp::FocusTile(focused))
        .unwrap();
}

fn turn_dial(app: &mut App) {
    let dial = drawn(app, |target| {
        matches!(target, HitTarget::Pattern(PatternHit::TransformDial { .. }))
    });
    q(app, dial);
}

#[test]
fn a_dial_turned_from_the_score_follows_the_racks_edit_scope() {
    for typed in [false, true] {
        let (mut app, placement, node) = stage_beside_the_score();
        let (visit, _) = visit_of(&app, placement);
        let shared = app.project().node(node).unwrap().clone();
        edit_in(
            &mut app,
            MaterialEditScope::ThisVisit(visit),
            DeckKind::Arrange,
        );
        turn_dial(&mut app);
        if typed {
            app.press_keys(["="]).unwrap();
            let text = cadence_app::KeyStep::text("1");
            app.press_keys([cadence_app::KeyStep::stroke("Ctrl+u"), text])
                .unwrap();
            app.press_keys(["Enter"]).unwrap();
        } else {
            app.press_keys(["Right"]).unwrap();
        }
        assert_eq!(app.project().node(node).unwrap(), &shared);
        let own = &app.project().instance(visit).unwrap().node_overrides;
        assert_eq!(own.len(), 1, "{}", app.status());
        assert_eq!(app.layout().focused().unwrap().kind, DeckKind::Arrange);
        let rack_scope = |app: &App| {
            let (frame, _) = render_frame(app);
            let rack = find_pattern_view(&frame).material_rack.as_ref().unwrap();
            rack.edit_scope
        };
        assert_eq!(rack_scope(&app), MaterialEditScope::ThisVisit(visit));
        app.press_keys(["Esc", "Ctrl+z"]).unwrap();
        let own = &app.project().instance(visit).unwrap().node_overrides;
        assert!(own.is_empty());
        assert_eq!(rack_scope(&app), MaterialEditScope::ThisVisit(visit));
    }

    let (mut app, placement, node) = stage_beside_the_score();
    let shared = app.project().node(node).unwrap().clone();
    edit_in(
        &mut app,
        MaterialEditScope::PlacementLocal(placement),
        DeckKind::Arrange,
    );
    turn_dial(&mut app);
    let _ = app.press_keys(["Right"]);
    assert_eq!(app.project().node(node).unwrap(), &shared);
}

#[test]
fn repeated_turns_keep_moving_the_visits_own_stage() {
    let (mut app, placement, _) = stage_beside_the_score();
    let (visit, _) = visit_of(&app, placement);
    edit_in(
        &mut app,
        MaterialEditScope::ThisVisit(visit),
        DeckKind::Arrange,
    );
    turn_dial(&mut app);
    let mut seen = Vec::new();
    for _ in 0..3 {
        app.press_keys(["Right"]).unwrap();
        let (_, own) = app.project().instance(visit).unwrap().node_overrides[0];
        seen.push(app.project().node(own).unwrap().body.clone());
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "{seen:?}");
}

#[test]
fn a_phrase_edited_from_the_score_ignores_the_scope_of_the_focused_rack() {
    let (mut app, placement, node) = stage_beside_the_score();
    let (visit, _) = visit_of(&app, placement);
    let shared = app.project().node(node).unwrap().clone();
    edit_in(
        &mut app,
        MaterialEditScope::ThisVisit(visit),
        DeckKind::Pattern,
    );
    let shown = drawn(&app, |target| {
        matches!(target, HitTarget::Arrange(ArrangeHit::Placement { placement_id, .. })
            if placement_id == placement)
    });
    q(&mut app, shown);
    app.press_keys(["1", "Right"]).unwrap();
    assert_ne!(app.project().node(node).unwrap(), &shared);
    assert!(app
        .project()
        .instance(visit)
        .unwrap()
        .node_overrides
        .is_empty());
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

#[test]
fn a_notes_menu_does_nothing_once_its_lens_shows_another_phrase() {
    let mut app = demo_app("stale");
    app.press_keys(["z", "d", "1"]).unwrap();
    let notes = |app: &App, id| match &app.project().node(id).unwrap().body {
        NodeBody::Notes { events, .. } => Some(events.clone()),
        _ => None,
    };
    let phrases: Vec<_> = app.project().nodes.iter().map(|node| node.id).collect();
    let phrases = phrases.into_iter().filter(|&id| notes(&app, id).is_some());
    let phrases: Vec<_> = phrases.collect();
    app.apply(Action::SelectNode { node: phrases[0] }).unwrap();
    app.open_deck(DeckKind::Arrange).unwrap();
    let note = drawn(&app, |target| {
        matches!(target, HitTarget::Pattern(PatternHit::NoteBar { .. }))
    });
    let before: Vec<_> = phrases.iter().map(|&id| notes(&app, id)).collect();
    q(&mut app, note);
    app.apply(Action::SelectNode { node: phrases[1] }).unwrap();
    app.press_keys(["x"]).unwrap();
    let after: Vec<_> = phrases.iter().map(|&id| notes(&app, id)).collect();
    assert_eq!(after, before);
}

#[test]
fn a_rack_keeps_its_scope_through_undo_and_the_scores_cursor() {
    let (mut app, placement, _) = stage_beside_the_score();
    let (visit, start) = visit_of(&app, placement);
    let scope = MaterialEditScope::ThisVisit(visit);
    edit_in(&mut app, scope, DeckKind::Arrange);
    let shown = |app: &App| {
        let (frame, _) = render_frame(app);
        let rack = find_pattern_view(&frame).material_rack.as_ref().unwrap();
        rack.edit_scope
    };
    turn_dial(&mut app);
    app.press_keys(["Right", "Right", "Esc"]).unwrap();
    app.apply_pointer_op(ScoreOp::SeekArrangeStep { step: start + 2 })
        .unwrap();
    assert_eq!(shown(&app), scope);
    for step in ["Ctrl+z", "Ctrl+z", "Ctrl+Shift+z", "Ctrl+Shift+z"] {
        app.press_keys([step]).unwrap();
        assert_eq!(shown(&app), scope, "{step}");
    }
}
