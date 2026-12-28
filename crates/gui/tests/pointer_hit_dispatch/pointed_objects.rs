//! A direct key acts on the object under the pointer, or on the selection when the pointer
//! is over a place that is not an object.
use super::*;
use cadence_app::pointer::{ScoreOp, WorkspaceOp};
use cadence_core::material::TransformOp;
use cadence_core::mixer::{RackModKindTag, RackModTarget};

fn point(app: &mut App, pointer: &mut PointerController, target: HitTarget) {
    app.clear_hover_suppression();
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

fn click(app: &mut App, pointer: &mut PointerController, target: HitTarget) {
    let (frame, dl) = render_frame(app);
    let [x, y] = visible_hit_point(&dl, target);
    pointer.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        app,
        &frame,
        dl.hits(),
    );
}

const DRIVE: u64 = 9_001;
const DELAY: u64 = 9_002;

/// The demo with one insert on the Music bus and one on the Echo return.
fn two_buses() -> (App, RackRef, RackRef) {
    let mut project = Project::demo();
    let mut give = |name: &str, id, kind| {
        let rack = project.racks.iter_mut().find(|r| r.name == name).unwrap();
        rack.chain = vec![EffectDevice::from_kind_name(id, kind).unwrap()];
        RackRef::Rack(rack.id)
    };
    let (music, echo) = (give("Music", DRIVE, "drive"), give("Echo", DELAY, "delay"));
    let app = App::new_in_memory(project, "buses.json".into()).unwrap();
    (app, music, echo)
}

fn has_insert(app: &App, id: u64) -> bool {
    let mut inserts = app.project().racks.iter().flat_map(|rack| &rack.chain);
    inserts.any(|insert| insert.id == id)
}

#[test]
fn a_bar_on_the_ruler_leaves_the_chosen_section_to_the_keys() {
    let mut app = demo_app("ruler");
    app.press_keys(["1"]).unwrap();
    let visit = app.project().instances[0].clone();
    let section = app.project().section(visit.section).unwrap().name.clone();
    app.apply_pointer_op(ScoreOp::SelectArrangeSection {
        instance_id: visit.id,
    })
    .unwrap();
    let mut pointer = PointerController::new();
    let revision = app.revision();
    point(
        &mut app,
        &mut pointer,
        HitTarget::Arrange(ArrangeHit::Ruler),
    );
    app.press_keys(["x"]).unwrap();
    assert_eq!(app.revision(), revision, "{}", app.status());
    app.press_keys(["X"]).unwrap();
    let (_, asked) = app.confirm_prompt().unwrap();
    assert!(asked.contains(&section), "{asked}");
    app.press_keys(["Esc"]).unwrap();
    point(
        &mut app,
        &mut pointer,
        HitTarget::Arrange(ArrangeHit::Ruler),
    );
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.value_input_view().unwrap().title, "RENAME · Section");
}

#[test]
fn r_renames_the_section_under_the_pointer() {
    let mut app = demo_app("section_name");
    app.press_keys(["1"]).unwrap();
    let visit = app.project().instances[1].clone();
    let band = HitTarget::Arrange(ArrangeHit::SectionBand {
        instance_id: visit.id,
    });
    point(&mut app, &mut PointerController::new(), band);
    app.press_keys(["r"]).unwrap();
    app.press_keys(["Z", "e", "d", "Enter"]).unwrap();
    assert_eq!(app.project().section(visit.section).unwrap().name, "Zed");
}

#[test]
fn a_strip_name_answers_for_the_strip_and_not_for_a_row_chosen_elsewhere() {
    let (mut app, music, echo) = two_buses();
    let mut pointer = PointerController::new();
    app.press_keys(["4"]).unwrap();
    let row = HitTarget::Mixer(MixerHit::DetailRow {
        rack: music,
        slot: MixerSlot::Insert(0),
    });
    click(&mut app, &mut pointer, row);
    let name = HitTarget::Mixer(MixerHit::Strip(echo));
    point(&mut app, &mut pointer, name);
    app.press_keys(["x"]).unwrap();
    assert!(has_insert(&app, DRIVE) && has_insert(&app, DELAY));
    point(&mut app, &mut pointer, name);
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.value_input_view().unwrap().title, "RENAME · Rack");
    app.press_keys(["Esc"]).unwrap();
    point(&mut app, &mut pointer, row);
    app.press_keys(["x"]).unwrap();
    assert!(!has_insert(&app, DRIVE) && has_insert(&app, DELAY));
}

#[test]
fn a_modulator_answers_for_itself_and_not_the_module_behind_it() {
    let mut app = demo_app("modulator");
    let id = app.project().voice_racks().next().unwrap().id;
    let rack = RackRef::Rack(id);
    app.apply(Action::RackAddModulator {
        rack,
        kind: RackModKindTag::Lfo,
        name: None,
    })
    .unwrap();
    let lfo = app.project().rack(id).unwrap().modulators[0].id;
    app.open_rack(rack).unwrap();
    let mut pointer = PointerController::new();
    click(
        &mut app,
        &mut pointer,
        HitTarget::Rack(RackHit::ModulePill(1)),
    );
    let modules = |app: &App| {
        let rack = app.project().rack(id).unwrap();
        rack.voice_patch().unwrap().zones[0].modules.clone()
    };
    let before = modules(&app);
    let pill = HitTarget::Rack(RackHit::ModulatorPill(lfo));
    point(&mut app, &mut pointer, pill);
    app.press_keys(["w"]).unwrap();
    assert!(app.project().rack(id).unwrap().modulators[0].bypassed);
    point(&mut app, &mut pointer, pill);
    app.press_keys(["x"]).unwrap();
    assert!(app.project().rack(id).unwrap().modulators.is_empty());
    assert_eq!(modules(&app), before);
}

#[test]
fn a_routing_row_beside_the_zones_never_removes_a_zone() {
    let mut app = demo_app("zones");
    let rack = app.project().voice_racks().next().unwrap().id;
    app.apply(Action::SetRackPatch {
        rack,
        patch: RackPatch::from_template(cadence_core::rack::RackTemplate::SynthKit),
    })
    .unwrap();
    app.open_rack(RackRef::Rack(rack)).unwrap();
    app.set_rack_tab(RackTab::Zones);
    let rows = app.control_descriptors();
    let output = rows.iter().position(|row| row.group == "ROUTING").unwrap();
    let revision = app.revision();
    point(
        &mut app,
        &mut PointerController::new(),
        HitTarget::Rack(RackHit::ControlRow(output)),
    );
    app.press_keys(["x"]).unwrap();
    assert_eq!(app.revision(), revision, "{}", app.status());
}

#[test]
fn removing_an_insert_asks_when_a_modulator_link_would_go_too() {
    for keys in [&["x"][..], &["q", "x"]] {
        let (mut app, music, _) = two_buses();
        app.apply(Action::RackAddModulator {
            rack: music,
            kind: RackModKindTag::Lfo,
            name: None,
        })
        .unwrap();
        app.apply(Action::RackAddModLink {
            rack: music,
            from_mod: 1,
            target: RackModTarget::Effect {
                device: DRIVE,
                param: EffectParam::Mix,
            },
            amount: 0.5,
        })
        .unwrap();
        app.open_rack(music).unwrap();
        let insert = HitTarget::Rack(RackHit::ChainEffect(DRIVE));
        point(&mut app, &mut PointerController::new(), insert);
        app.press_keys(keys.iter().copied()).unwrap();
        let (_, asked) = app.confirm_prompt().expect("a prompt");
        assert!(asked.contains("1 modulator link"), "{asked}");
        assert!(has_insert(&app, DRIVE));
    }
}

#[test]
fn an_orbit_mutes_and_auditions_its_lane_where_the_lane_has_nothing_to_play() {
    let mut app = demo_app("orbit");
    let lanes: Vec<_> = app.project().lanes.iter().map(|lane| lane.id).collect();
    let end = app.project().arrangement_steps() as u32;
    app.open_deck(DeckKind::Orbit).unwrap();
    let lane = lanes
        .into_iter()
        .find(|&lane| {
            (0..end).step_by(16).any(|step| {
                app.set_arrange_cursor(Some(lane), step);
                app.selected_placement().is_none()
            })
        })
        .expect("a lane that rests somewhere");
    app.set_hovered_context(None);
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().lane_muted(lane), "{}", app.status());
    app.press_keys(["w", "a"]).unwrap();
    assert!(app.is_any_auditioning(), "{}", app.status());
}

#[test]
fn only_mute_and_solo_leave_you_in_the_score_when_you_point_at_a_strip() {
    for (key, goes) in [
        ("w", false),
        ("s", false),
        ("r", true),
        ("x", true),
        ("X", true),
    ] {
        let mut app = demo_app("strip_keys");
        app.press_keys(["z", "d", "3", "1"]).unwrap();
        let start = app.selected_rack();
        let (_, dl) = render_frame(&app);
        let mut strips = dl.hits().entries().iter().filter_map(|e| match e.target {
            HitTarget::Mixer(MixerHit::Strip(rack @ RackRef::Rack(_))) => Some(rack),
            _ => None,
        });
        let other = strips.find(|rack| *rack != start).expect("another strip");
        let strip = HitTarget::Mixer(MixerHit::Strip(other));
        point(&mut app, &mut PointerController::new(), strip);
        app.press_keys([key]).unwrap();
        let (deck, rack) = if goes {
            (DeckKind::Mixer, other)
        } else {
            (DeckKind::Arrange, start)
        };
        assert_eq!(app.focused_deck_kind(), Some(deck), "{key}");
        assert_eq!(app.selected_rack(), rack, "{key}");
    }
}

#[test]
fn over_empty_mixer_space_a_key_acts_on_the_selected_row() {
    let (mut app, music, _) = two_buses();
    let mut pointer = PointerController::new();
    app.press_keys(["4"]).unwrap();
    let row = HitTarget::Mixer(MixerHit::DetailRow {
        rack: music,
        slot: MixerSlot::Insert(0),
    });
    click(&mut app, &mut pointer, row);
    let tile = app.layout().focus();
    let header = HitTarget::Chrome(ChromeHit::TileHeader(tile));
    point(&mut app, &mut pointer, header);
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.value_input_view().unwrap().title, "RENAME · Effect");
    app.press_keys(["Esc"]).unwrap();
    point(&mut app, &mut pointer, header);
    app.press_keys(["x"]).unwrap();
    assert!(!has_insert(&app, DRIVE) || !has_insert(&app, DELAY));
}

/// A graph with more stages than a column can show, showing one from the middle. It either
/// has focus or follows the stage chosen in the Score's tile.
fn crowded_graph(mode: GraphMode, focused: bool) -> App {
    let mut project = Project::demo();
    let bypassable = |node: &&Node| node.body.can_bypass();
    let stage = project.nodes.iter().find(bypassable).unwrap().clone();
    let first = project.nodes.iter().map(|node| node.id).max().unwrap() + 1;
    project.nodes.extend((first..first + 60).map(|id| Node {
        id,
        name: Some(format!("Stage {id}")),
        ..stage.clone()
    }));
    let mut app = App::new_in_memory(project, "crowded.json".into()).unwrap();
    app.apply(Action::SelectNode { node: first + 45 }).unwrap();
    // Song Map opens on the selected stage.
    app.press_keys(["z", "d", "4"]).unwrap();
    app.set_graph_mode(mode);
    if !focused {
        app.press_keys(["2"]).unwrap();
        app.apply(Action::SelectNode { node: first + 30 }).unwrap();
    }
    app
}

/// Every card and cable of the graph with a spot the pointer can reach, and that spot.
fn reachable(app: &App) -> Vec<(HitTarget, [f32; 2])> {
    let (_, dl) = render_frame(app);
    let hits = dl.hits();
    let mut found = Vec::<(HitTarget, [f32; 2])>::new();
    for entry in hits.entries() {
        let [x, y] = entry.shape.anchor_point();
        let on_graph = matches!(
            entry.target,
            HitTarget::Graph(
                GraphHit::SignalNode { .. } | GraphHit::CompNode { .. } | GraphHit::SignalCable(_)
            )
        );
        if on_graph
            && hits.hit_test(x, y).map(|top| top.target) == Some(entry.target)
            && found.iter().all(|(known, _)| *known != entry.target)
        {
            found.push((entry.target, [x, y]));
        }
    }
    found
}

/// Every card the graph draws, and where.
fn card_places(app: &App) -> Vec<(HitTarget, [f32; 2])> {
    let (_, dl) = render_frame(app);
    let drawn = dl.hits().entries().iter();
    drawn
        .filter(|entry| {
            matches!(
                entry.target,
                HitTarget::Graph(GraphHit::SignalNode { .. } | GraphHit::CompNode { .. })
            )
        })
        .map(|entry| (entry.target, entry.bounds.center()))
        .collect()
}

/// What is now drawn at `at`.
fn under(app: &App, [x, y]: [f32; 2]) -> Option<HitTarget> {
    let (_, dl) = render_frame(app);
    dl.hits().hit_test(x, y).map(|entry| entry.target)
}

/// The card the graph draws as chosen.
fn graph_cursor(app: &App) -> HitTarget {
    let (frame, _) = render_frame(app);
    let mut views = frame.decks.iter().map(|slot| &slot.view);
    let cursor = views.find_map(|view| match view {
        DeckView::Graph(graph) => Some(GraphHit::SignalNode {
            col: graph.selected_col,
            row: graph.selected_row,
        }),
        DeckView::Composition(graph) => Some(GraphHit::CompNode {
            col: graph.selected_col,
            row: graph.selected_row,
        }),
        _ => None,
    });
    HitTarget::Graph(cursor.unwrap())
}

fn shows_its_cursor(app: &App) -> bool {
    let cursor = graph_cursor(app);
    reachable(app).iter().any(|(card, _)| *card == cursor)
}

const GRAPHS: [(GraphMode, bool); 4] = [
    (GraphMode::Signal, true),
    (GraphMode::Signal, false),
    (GraphMode::Composition, true),
    (GraphMode::Composition, false),
];

#[test]
fn a_click_in_a_graph_leaves_every_card_where_it_was() {
    for (mode, focused) in GRAPHS {
        let still = crowded_graph(mode, focused);
        let cards = card_places(&still);
        assert!(cards.len() > 10, "{mode:?}: {cards:?}");
        for (hit, _) in reachable(&still) {
            let mut app = crowded_graph(mode, focused);
            click(&mut app, &mut PointerController::new(), hit);
            assert_eq!(card_places(&app), cards, "{hit:?}, focused {focused}");
        }
    }
}

#[test]
fn w_twice_over_a_graph_card_restores_it() {
    for (mode, focused) in GRAPHS {
        let mut bypassed = 0;
        for (card, at) in reachable(&crowded_graph(mode, focused)) {
            let mut app = crowded_graph(mode, focused);
            let mut pointer = PointerController::new();
            let song = app.project().clone();
            point(&mut app, &mut pointer, card);
            if app.press_keys(["w"]).is_err() || *app.project() == song {
                continue;
            }
            bypassed += 1;
            let again = under(&app, at).unwrap();
            point(&mut app, &mut pointer, again);
            app.press_keys(["w"]).unwrap();
            assert_eq!(*app.project(), song, "{mode:?} {card:?}: {}", app.status());
        }
        assert!(bypassed > 5, "{mode:?}: {bypassed} stages");
    }
}

#[test]
fn a_graph_shows_its_selection_after_a_zoom_or_a_choice_made_elsewhere() {
    for (mode, focused) in GRAPHS {
        for (card, _) in reachable(&crowded_graph(mode, focused)) {
            let mut app = crowded_graph(mode, focused);
            click(&mut app, &mut PointerController::new(), card);
            if matches!(card, HitTarget::Graph(GraphHit::SignalCable(_))) {
                continue;
            }
            for _ in 0..4 {
                app.zoom_deck_horizontal(DeckKind::Graph, 1.25);
                app.zoom_deck_vertical(DeckKind::Graph, 1.25);
                assert!(shows_its_cursor(&app), "{mode:?} {card:?} zoomed in");
            }

            let mut app = crowded_graph(mode, focused);
            click(&mut app, &mut PointerController::new(), card);
            app.press_keys(["2"]).unwrap();
            let node = app.project().nodes.last().unwrap().id;
            app.apply(Action::SelectNode { node }).unwrap();
            assert!(shows_its_cursor(&app), "{mode:?} {card:?}, then another");
        }
    }
}

#[test]
fn undoing_the_stage_a_graph_is_on_leaves_the_next_click_in_place() {
    let undone = || {
        let mut project = Project::empty();
        let steps = vec![true; 16];
        project.nodes.extend((1..=60).map(|id| {
            let steps = steps.clone();
            Node::named(id, format!("Gate {id}"), NodeBody::Rhythm { steps })
        }));
        let mut app = App::new_in_memory(project, "sources.json".into()).unwrap();
        app.apply(Action::SelectNode { node: 30 }).unwrap();
        app.press_keys(["z", "d", "4"]).unwrap();
        app.set_graph_mode(GraphMode::Signal);
        let shift = NodeBody::Apply {
            op: TransformOp::Shift { steps: 1 },
            main: 30,
            side: Vec::new(),
            bypassed: false,
        };
        let node = Node::named(61, "Late", shift);
        let edits = vec![Edit::PutNode { node }];
        app.apply(Action::Transaction { edits }).unwrap();
        let late = HitTarget::Graph(GraphHit::SignalNode { col: 1, row: 0 });
        click(&mut app, &mut PointerController::new(), late);
        app.apply(Action::Undo).unwrap();
        app
    };
    let still = undone();
    let cards = card_places(&still);
    for (hit, _) in reachable(&still) {
        let mut app = undone();
        click(&mut app, &mut PointerController::new(), hit);
        assert_eq!(card_places(&app), cards, "{hit:?}");
    }
}

#[test]
fn choosing_a_cables_source_in_another_lens_shows_it() {
    let crowded = || crowded_graph(GraphMode::Signal, true);
    let mut hidden = 0;
    for (cable, _) in reachable(&crowded()) {
        let mut app = crowded();
        click(&mut app, &mut PointerController::new(), cable);
        if shows_its_cursor(&app) {
            continue;
        }
        // Its source is the phrase whose choice lands on the same card.
        let source = graph_cursor(&app);
        app.press_keys(["1"]).unwrap();
        let mut nodes = app.project().nodes.clone().into_iter().map(|node| node.id);
        let found = nodes.any(|node| {
            app.apply(Action::SelectNode { node }).unwrap();
            graph_cursor(&app) == source
        });
        if !found {
            continue;
        }
        hidden += 1;
        assert!(shows_its_cursor(&app), "{cable:?}");
    }
    assert!(hidden > 0, "no cable had its source off screen");
}

#[test]
fn pinning_a_graph_keeps_the_chosen_stage_in_both() {
    for (mode, other) in [
        (GraphMode::Signal, GraphMode::Composition),
        (GraphMode::Composition, GraphMode::Signal),
    ] {
        let mut app = crowded_graph(other, false);
        let graph = app.layout().find_kind(DeckKind::Graph).unwrap();
        let chosen = graph_cursor(&app);
        app.set_graph_mode(mode);
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(graph))
            .unwrap();
        app.set_graph_mode(other);
        assert_eq!(graph_cursor(&app), chosen, "pinned while showing {mode:?}");
    }
}

#[test]
fn clicking_one_graph_leaves_the_card_chosen_in_the_other() {
    let mut app = crowded_graph(GraphMode::Composition, true);
    let tile = app.layout().focus();
    let (card, _) = reachable(&app)[3];
    click(&mut app, &mut PointerController::new(), card);
    app.set_graph_mode(GraphMode::Signal);
    app.press_keys(["2"]).unwrap();
    let node = app.project().nodes.last().unwrap().id;
    app.apply(Action::SelectNode { node }).unwrap();
    let header = HitTarget::Chrome(ChromeHit::TileHeader(tile));
    click(&mut app, &mut PointerController::new(), header);
    app.set_graph_mode(GraphMode::Composition);
    assert_eq!(graph_cursor(&app), card);
}

#[test]
fn a_patchbay_module_stays_under_the_pointer_when_zoomed_in() {
    let zoomed = || {
        let mut app = demo_app("patchbay");
        let mut racks = app.project().racks.iter();
        let rack = racks.find(|rack| rack.voice_patch().is_some()).unwrap().id;
        app.open_rack(RackRef::Rack(rack)).unwrap();
        app.set_rack_tab(RackTab::Patchbay);
        app.zoom_deck_horizontal(DeckKind::Rack, 1.5);
        app
    };
    let (_, dl) = render_frame(&zoomed());
    let drawn = dl.hits().entries().iter();
    let modules: Vec<_> = drawn
        .filter(|entry| matches!(entry.target, HitTarget::Rack(RackHit::PatchbayNode { .. })))
        .filter(|entry| entry.bounds.right() <= entry.clip.right())
        .map(|entry| entry.target)
        .collect();
    assert!(modules.len() > 2, "{modules:?}");
    for module in modules {
        let at = visible_hit_point(&dl, module);
        let mut app = zoomed();
        click(&mut app, &mut PointerController::new(), module);
        assert_eq!(under(&app, at), Some(module), "after a click");

        let mut app = zoomed();
        point(&mut app, &mut PointerController::new(), module);
        app.press_keys(["r", "Esc"]).unwrap();
        assert_eq!(under(&app, at), Some(module), "after a key");
    }
}
