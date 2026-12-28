use cadence_app::{
    layout::{DeckKind, WorkspacePreset},
    view::DeckView,
    App, MaterialEditScope,
};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::{
    material::{
        ArpMode, Item, Lane, Node, NodeBody, Placement, Project, Section, SectionInstance,
        TransformOp, ValuePoint, ValueUnit,
    },
    mixer::Rack,
    music::{ChordTone, NoteEvent, Pitch},
    params::ValueMode,
    rack::RackPatch,
    runtime::{AudioSnapshot, MidiMessage},
};
fn shared_chord_two_visit_project() -> Project {
    let mut p = Project::empty();
    p.bars = cadence_core::domain::BarCount::new(4).unwrap(); // 64 steps: Build I at 0..32, Build II at 32..64
    p.root_midi = 60; // C4
    p.scale = vec![0, 2, 4, 5, 7, 9, 11]; // C major

    p.racks
        .push(Rack::voice(10, "Lush Pad", RackPatch::default_synth()));
    p.racks
        .push(Rack::voice(11, "Arp Shimmer", RackPatch::default_synth()));

    // Node 1: Chord Cell (held C-E-G triad for 4 steps, repeating every 4 steps).
    p.nodes.push(Node::named(
        1,
        "Chord Cell",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 1)
                .with_velocity(Velocity::new(0.8).unwrap())
                .with_gate(NoteGate::new(4.0).unwrap())
                .with_chord(vec![
                    ChordTone {
                        pitch: Pitch::degree(3),
                        velocity: Velocity::new(0.75).unwrap(),
                        gate: NoteGate::new(4.0).unwrap(),
                    },
                    ChordTone {
                        pitch: Pitch::degree(5),
                        velocity: Velocity::new(0.70).unwrap(),
                        gate: NoteGate::new(4.0).unwrap(),
                    },
                ])],
        },
    ));
    // Node 2: Harmony (0 degrees on steps 0..4, +2 degrees on steps 4..8).
    p.nodes.push(Node::named(
        2,
        "Harmony",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 8,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 4,
                    value: 2.0,
                },
            ],
        },
    ));
    // Node 3: Pad Chords = Follow(Chord Cell, Harmony).
    p.nodes.push(Node::named(
        3,
        "Pad Chords",
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    ));
    // Node 4: Sparkle Arp = Arp(Up, rate=1) over Pad Chords.
    p.nodes.push(Node::named(
        4,
        "Sparkle Arp",
        NodeBody::Apply {
            op: TransformOp::Arp {
                mode: ArpMode::Up,
                rate: 1,
            },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        },
    ));
    // Node 5: Rhythm Gate ([T, T, T, F] -> step 3 is a MaterialRest).
    p.nodes.push(Node::named(
        5,
        "Rhythm Gate",
        NodeBody::Rhythm {
            steps: vec![true, true, true, false],
        },
    ));
    // Node 6: Arp Shimmer = Mask(Sparkle Arp, Rhythm Gate).
    p.nodes.push(Node::named(
        6,
        "Arp Shimmer",
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 4,
            side: vec![5],
        },
    ));

    p.lanes.push(Lane::new(20, "Lush Pad", 10));
    p.lanes.push(Lane::new(21, "Arp Shimmer", 11));

    // Shared `Build` section (32 steps = 2 bars) placed twice: Build I (0..32) and Build II (32..64).
    let mut build = Section::new(30, "Build", 32);
    build.items.push(Item::Play {
        lane: 20,
        placement: Placement::in_section(100, 3, 0, 32),
    });
    build.items.push(Item::Play {
        lane: 21,
        placement: Placement::in_section(101, 6, 0, 24),
    });
    p.sections.push(build);

    let build_1 = SectionInstance::new(40, 30, 0);
    let mut build_2 = SectionInstance::new(41, 30, 32);
    // Explicit Silence on Arp Shimmer at Build II local steps 16..20 (song steps 48..52),
    // occluding section placement 101.
    build_2.overrides.push(Item::Silence {
        id: 102,
        lane: 21,
        start_step: 16,
        length_steps: 4,
    });
    p.instances.push(build_1);
    p.instances.push(build_2);
    p.validate().unwrap();
    p
}

fn two_visit_app() -> App {
    let mut app =
        App::new_in_memory(shared_chord_two_visit_project(), "build.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Compose,
    ))
    .unwrap();
    app
}
fn material_rack(app: &App) -> cadence_app::view::MaterialRackView {
    *app.frame_view(&AudioSnapshot::default(), "")
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Pattern(p) => p.material_rack.clone(),
            _ => None,
        })
        .unwrap()
}
#[test]
fn bypass_in_build_ii() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 6,
        step: None,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    let mr = material_rack(&app);
    assert_eq!(mr.edit_scope, MaterialEditScope::ThisVisit(41));
    let read = |app: &App| {
        [3, 35].map(|step| {
            app.project()
                .trace_step(21, step, &[])
                .unwrap()
                .sounding_notes
                .len()
        })
    };
    let before = read(&app);
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::ToggleTransformBypass {
        node_id: mr.focused_stage_id,
    })
    .unwrap();
    let after = read(&app);
    assert_eq!(before, [0, 0]);
    assert_eq!(after, [0, 1]);
    app.apply(cadence_app::Action::Undo).unwrap();
    assert_eq!(read(&app), before);
    assert!(app.project().instances[1].node_overrides.is_empty());
    assert_eq!(material_rack(&app).focused_stage_id, 6);
    app.apply(cadence_app::Action::Redo).unwrap();
    assert_eq!(read(&app), after);
    assert_eq!(
        material_rack(&app).focused_stage_id,
        app.project().instances[1].node_overrides[0].1
    );
}
/// A switch can still name the shared stage after the visit has its own copy.
#[test]
fn a_visits_stage_switched_twice_plays_as_it_did() {
    use cadence_app::pointer::{MaterialOp, ScoreOp};
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    let sounding = |app: &App| {
        let trace = app.project().trace_step(21, 35, &[]).unwrap();
        trace.sounding_notes.len()
    };
    let mut heard = vec![sounding(&app)];
    for _ in 0..2 {
        app.apply_pointer_op(MaterialOp::ToggleTransformBypass { node_id: 6 })
            .unwrap();
        heard.push(sounding(&app));
    }
    assert_eq!(heard, [0, 1, 0]);
}
/// `W` and `S` over a stage reach the lane its Material Rack shows, even for a visit's own copy
/// and while another lane that reads the same stage is selected.
#[test]
fn keys_over_a_stage_reach_the_lane_the_material_rack_shows() {
    use cadence_app::pointer::{HoveredContext, HoveredEntity, MaterialOp, ScoreOp, WorkspaceOp};
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    let press_over = |app: &mut App, node_id: u64, key: &str| {
        app.set_hovered_context(Some(HoveredContext {
            cursor_pos: [0.0, 0.0],
            tile: Some(tile),
            deck: Some(DeckKind::Pattern),
            entity: Some(HoveredEntity::PatternSource { node_id }),
            param: None,
            radial_target: None,
        }));
        app.press_keys([key]).unwrap();
        let flags = app.flags();
        let heard = [10, 11].map(|rack| {
            (
                flags.muted_racks.contains(&rack),
                flags.solo_racks.contains(&rack),
            )
        });
        app.press_keys([key]).unwrap();
        assert!(app.flags().is_empty(), "{}", app.status());
        app.set_hovered_context(None);
        heard
    };
    let arp_only = |muted, soloed| [(false, false), (muted, soloed)];
    app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    app.apply_pointer_op(MaterialOp::ToggleTransformBypass { node_id: 4 })
        .unwrap();
    let copy = app.project().instances[1].node_overrides[0].1;
    assert_ne!(material_rack(&app).focused_stage_id, copy);
    assert_eq!(press_over(&mut app, copy, "s"), arp_only(false, true));

    app.apply_pointer_op(WorkspaceOp::ToggleTilePin(tile))
        .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(WorkspaceOp::FocusTile(score)).unwrap();
    app.apply_pointer_op(ScoreOp::SelectArrangePlacement {
        lane_id: 20,
        placement_id: 100,
        start_step: 0,
    })
    .unwrap();
    assert_eq!(press_over(&mut app, 1, "w"), arp_only(true, false));
}
#[test]
fn selecting_placements_follows_both_visits() {
    let mut app = two_visit_app();
    for step in [0, 32] {
        app.apply_pointer_op(cadence_app::pointer::ScoreOp::SelectArrangePlacement {
            lane_id: 21,
            placement_id: 101,
            start_step: step,
        })
        .unwrap();
        let mr = material_rack(&app);
        assert_eq!(
            mr.available_visit.unwrap().0,
            if step == 0 { 40 } else { 41 }
        );
    }
    assert_eq!(material_rack(&app).available_visit.unwrap().0, 41);
}
#[test]
fn open_second_visit() {
    let mut app = two_visit_app();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    let mr = material_rack(&app);
    assert_eq!(mr.available_visit.unwrap().0, 41);
}
#[test]
fn score_focus_is_independent_of_pinned_material_rack() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ToggleTilePin(tile))
        .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::FocusTile(score))
        .unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::SelectArrangePlacement {
        lane_id: 20,
        placement_id: 100,
        start_step: 0,
    })
    .unwrap();
    let focus = app.focus_context();
    let mr = material_rack(&app);
    assert_eq!(mr.available_visit.unwrap().0, 41);
    assert_eq!(
        (focus.visit, focus.placement, focus.lane),
        (Some(40), Some(100), Some(20))
    );

    // The chord feeds both lanes. Opening Mixer from its pinned upstream
    // editor must reveal the arp's rack, even with Score on the pad.
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 1,
        step: None,
    })
    .unwrap();
    assert_eq!(app.focus_context().lane, Some(21));
    app.press_keys(["3"]).unwrap();
    assert_eq!(
        app.detail_rack(),
        Some(cadence_core::mixer::RackRef::Rack(11))
    );
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::FocusTile(tile))
        .unwrap();
    app.open_deck(DeckKind::Mixer).unwrap();
    assert_eq!(app.selected_rack(), cadence_core::mixer::RackRef::Rack(11));
}
#[test]
fn time_scale_trace_includes_the_contributing_source_step() {
    let mut p = shared_chord_two_visit_project();
    p.nodes.push(Node::named(
        77,
        "Offbeat",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(1, 2)],
        },
    ));
    p.nodes.push(Node::named(
        78,
        "Fast",
        NodeBody::Apply {
            main: 77,
            op: TransformOp::TimeScale { num: 2, den: 1 },
            side: vec![],
            bypassed: false,
        },
    ));
    if let Item::Play { placement, .. } = &mut p.sections[0].items[0] {
        placement.node = 78
    }
    p.validate().unwrap();
    let trace = p.trace_step(20, 0, &[]).unwrap();
    assert!(trace
        .stages
        .iter()
        .any(|stage| stage.effective_node == 77 && stage.stage_time == 1 && stage.output.active()));
    let mut app = App::new_in_memory(p, "speed.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 20,
        placement_id: 100,
        start_step: 0,
    })
    .unwrap();
    let tile = app.layout().focus();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternNodeInTile {
        tile,
        node_id: 77,
    })
    .unwrap();
    assert_eq!(app.cursor(), 1);
    assert_eq!(app.focus_context().placement, Some(100));
    assert_eq!(app.revision(), 0);
}
#[test]
fn opening_then_selecting_a_different_visit_updates_trace() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::ToggleMaterialTrace { tile })
        .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::FocusTile(score))
        .unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::SelectArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 0,
    })
    .unwrap();
    let mr = material_rack(&app);
    assert_eq!(mr.available_visit.unwrap().0, 40);
    assert_eq!(mr.uses_count, 2);
    assert_eq!(mr.trace_summary.as_deref(), Some("001.1.1 · Sounded"));
}
#[test]
fn mixer_view_in_second_visit() {
    use cadence_core::{
        material::Modulation,
        mixer::{OutParam, RackRef},
        params::ParamRef,
    };
    let mut p = shared_chord_two_visit_project();
    for (id, value) in [(80, 0.1), (81, 0.9)] {
        p.nodes.push(Node::named(
            id,
            format!("Pan {id}"),
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                mode: ValueMode::Hold,
                period: 4,
                points: vec![ValuePoint { step: 0, value }],
            },
        ));
    }
    let target = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Pan,
    };
    p.modulations.push(Modulation {
        id: 90,
        name: "Master pan".into(),
        node: 80,
        target,
    });
    p.instances[1].node_overrides.push((80, 81));
    let compiled = p.compile().unwrap();
    let mut app = App::new_in_memory(p, "build.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Mix,
    ))
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::SelectArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    assert_eq!(app.focus_context().step, Some(32));
    let snapshot = AudioSnapshot::default();
    let fv = app.frame_view(&snapshot, "");
    let mixer = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .unwrap();
    let master = mixer
        .racks
        .iter()
        .find(|r| r.rack == RackRef::Master)
        .unwrap();
    let compiled_pan = OutParam::Pan.denormalize(compiled.mixer.automations[0].evaluate(32.0));
    assert_eq!(master.effective_pan.unwrap(), compiled_pan);
}
#[test]
fn palette_opens_orbit_on_the_selected_repeat() {
    use cadence_app::KeyStep;
    let mut app = two_visit_app();
    app.set_arrange_cursor(Some(21), 36);
    app.press_keys([
        KeyStep::stroke("`"),
        KeyStep::text("Open Orbit"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Orbit));
    assert_eq!(
        app.layout().focused().unwrap().target,
        cadence_app::layout::Target::Orbit(Some(41))
    );
    app.press_keys(["r"]).unwrap();
    assert_eq!(
        app.value_input_view().map(|input| input.title),
        Some("RENAME · Material".into())
    );
}

#[test]
fn reopening_material_from_score_after_orbit_restores_the_clicked_step() {
    let mut app = two_visit_app();
    app.open_deck(DeckKind::Orbit).unwrap();
    assert!(app.layout().find_kind(DeckKind::Pattern).is_none());
    app.press_keys(["1"]).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::SelectArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 37,
    })
    .unwrap();
    app.press_keys(["2"]).unwrap();
    let focus = app.focus_context();
    assert_eq!(
        (focus.placement, focus.visit, focus.step),
        (Some(101), Some(41), Some(37))
    );
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    assert_eq!(
        app.layout().deck(score).unwrap().state.score.inline_focus,
        cadence_app::ScoreInlineFocus::Placement(101)
    );
}

#[test]
fn empty_sample_lens_has_no_midi_destination() {
    let mut app = two_visit_app();
    app.press_keys(["5"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Sample));
    assert!(app.learn_target_from_focus().is_none());
    let tile = app.layout().focus();
    app.press_keys(["1", "g", "5"]).unwrap();
    assert_eq!(app.layout().focus(), tile);
}

#[test]
fn pinned_orbit_respects_section_instance() {
    let mut app = two_visit_app();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangeSection { instance_id: 41 })
        .unwrap();
    let tile = app.layout().find_kind(DeckKind::Orbit).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ToggleTilePin(tile))
        .unwrap();
    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        sample_rate: 48000,
        ..AudioSnapshot::default()
    };
    let pos = app.song_position_smooth(&snap).unwrap();
    let fv = app.frame_view(&snap, "");
    let orbit = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Orbit(o) => Some(o),
            _ => None,
        })
        .unwrap();
    assert_eq!(orbit.section_instance_id, Some(41));
    assert!(pos < 32.);
    assert!(orbit.master_playhead_norm.is_none());
    let lit: Vec<_> = orbit
        .rings
        .iter()
        .filter(|r| r.playhead_angle_norm.is_some())
        .map(|r| r.placement_id)
        .collect();
    assert!(lit.is_empty());
}
#[test]
fn compare_observes_placement_phase() {
    let mut p = shared_chord_two_visit_project();
    if let Item::Play { placement, .. } = &mut p.sections[0].items[1] {
        placement.offset_steps = 1;
    }
    p.validate().unwrap();
    let mut app = App::new_in_memory(p, "build.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Compose,
    ))
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 0,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::ToggleScoreCompare)
        .unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "");
    let score = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .unwrap();
    let cmp = score.compare_overlay.as_ref().unwrap();
    let dots: Vec<_> = cmp
        .output_steps
        .iter()
        .map(|(step, _)| *step)
        .take_while(|&step| step < 4)
        .collect();
    let played: Vec<_> = (0..4)
        .filter(|&step| {
            !app.project()
                .trace_step(21, cmp.start_step + step, &[])
                .unwrap()
                .sounding_notes
                .is_empty()
        })
        .collect();
    assert_eq!(dots, played);
}

#[test]
fn upstream_note_edit_reaches_only_the_selected_visit_and_survives_reset() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 1,
        step: Some(0),
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    let velocities = |app: &App| {
        [0, 32].map(|at| {
            [20, 21].map(|lane| {
                app.project()
                    .trace_step(lane, at, &[])
                    .unwrap()
                    .sounding_notes[0]
                    .velocity
            })
        })
    };
    let baseline = velocities(&app);
    app.apply_pointer_op(cadence_app::pointer::DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 0,
        velocity: 0.23,
    })
    .unwrap();
    let changed = velocities(&app);
    assert_eq!(changed[0], baseline[0]);
    assert_ne!(changed[1][0], baseline[1][0]);
    assert_ne!(changed[1][1], baseline[1][1]);
    assert_eq!(material_rack(&app).uses_count, 2);
    app.apply_pointer_op(
        cadence_app::pointer::MaterialOp::ClearMaterialScopeOverride {
            tile,
            authored_node: 1,
        },
    )
    .unwrap();
    assert_eq!(velocities(&app), baseline);
    assert_eq!(material_rack(&app).uses_count, 4);
}

/// Select the shared phrase in the second visit's Material Rack and edit that visit alone.
fn edit_second_visit(app: &mut App) {
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 1,
        step: Some(0),
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
}

#[test]
fn quantizing_a_visit_leaves_the_shared_phrase_alone() {
    let mut project = shared_chord_two_visit_project();
    let NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
        unreachable!()
    };
    events[0].gate = NoteGate::new(1.3).unwrap();
    let mut app = App::new_in_memory(project, "build.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Compose,
    ))
    .unwrap();
    edit_second_visit(&mut app);
    let shared = app.node(1).unwrap().clone();
    app.press_keys(["q", "s", "q", "q"]).unwrap();
    assert_eq!(app.node(1), Some(&shared));
    let NodeBody::Notes { events, .. } =
        &app.node(material_rack(&app).focused_stage_id).unwrap().body
    else {
        unreachable!()
    };
    assert_eq!(events[0].gate, NoteGate::new(1.5).unwrap());
}

/// A dial gives the visit its own copy while the menu stays open. What the menu does next
/// builds on that copy.
#[test]
fn a_menu_keeps_what_its_own_dial_just_changed() {
    let mut project = shared_chord_two_visit_project();
    let NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
        unreachable!()
    };
    events[0].gate = NoteGate::new(1.3).unwrap();
    for keys in [["s", "q", "q"].as_slice(), &["t", "f"]] {
        let mut app = App::new_in_memory(project.clone(), "build.json".into()).unwrap();
        app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::Compose,
        ))
        .unwrap();
        edit_second_visit(&mut app);
        app.press_keys(["q"]).unwrap();
        // The first dial of a note's menu is its velocity.
        app.apply_pointer_op(cadence_app::pointer::DragOp::ScrubRadialPetal {
            stamp: app.overlay_stamp().unwrap(),
            index: 0,
            norm: 0.25,
        })
        .unwrap();
        let visit = material_rack(&app).focused_stage_id;
        let before = app.node(visit).unwrap().clone();
        app.press_keys(keys.iter().copied()).unwrap();
        let after = app.node(visit).unwrap();
        assert_ne!(after.body, before.body, "{keys:?} {}", app.status());
        let NodeBody::Notes { events, .. } = &after.body else {
            unreachable!()
        };
        assert_eq!(events[0].velocity, Velocity::new(0.25).unwrap(), "{keys:?}");
        assert_eq!(app.node(1), project.node(1));
    }
}

/// Deleting a section's or visit's copy brings the shared phrase back there.
#[test]
fn deleting_a_copy_brings_the_original_back() {
    for scope in [
        MaterialEditScope::ThisVisit(41),
        MaterialEditScope::SharedSection(30),
    ] {
        let mut app = two_visit_app();
        edit_second_visit(&mut app);
        let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
        app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
            tile,
            scope,
        })
        .unwrap();
        let before = app.project().clone();
        app.press_keys(["q"]).unwrap();
        app.apply_pointer_op(cadence_app::pointer::DragOp::ScrubRadialPetal {
            stamp: app.overlay_stamp().unwrap(),
            index: 0,
            norm: 0.25,
        })
        .unwrap();
        let edited = app.project().clone();
        app.press_keys(["t", "c", "x"]).unwrap();
        assert!(app.status().contains("this copy of 'Chord Cell'"));
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.project(), &before, "{scope:?} {}", app.status());
        assert_eq!(material_rack(&app).focused_stage_id, 1);
        app.apply(cadence_app::Action::Undo).unwrap();
        assert_eq!(app.project(), &edited);
    }
}

/// A Macro linked from a dial moves the copy that the dial just changed.
#[test]
fn linking_a_moved_dial_links_the_copy_in_use() {
    use cadence_core::params::{NodeParam, ParamRef};
    let mut app = two_visit_app();
    edit_second_visit(&mut app);
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 4,
        step: None,
    })
    .unwrap();
    app.press_keys(["q"]).unwrap();
    app.apply_pointer_op(cadence_app::pointer::DragOp::ScrubRadialPetal {
        stamp: app.overlay_stamp().unwrap(),
        index: 0,
        norm: 0.5,
    })
    .unwrap();
    let copy = material_rack(&app).focused_stage_id;
    assert_ne!(copy, 4);
    let open_links =
        cadence_app::pointer::SheetOp::Ring(cadence_app::pointer::RingOp::Bind { index: 0 });
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(open_links))
        .unwrap();
    app.press_keys(["w", "1"]).unwrap();
    let linked: Vec<_> = app
        .project()
        .macros
        .iter()
        .flat_map(|control| control.bindings.iter().map(|binding| binding.target))
        .collect();
    assert_eq!(
        linked,
        [ParamRef::Node {
            node: copy,
            param: NodeParam::ArpRate
        }]
    );
}

/// An octave shift on a derived stage adds a transform. It follows the Edit scope as a shift of
/// the notes themselves does.
#[test]
fn an_octave_shift_on_a_transform_changes_only_the_chosen_visit() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 4,
        step: None,
    })
    .unwrap();
    let heard = |app: &App| {
        [0, 32].map(|step| {
            let trace = app.project().trace_step(21, step, &[]).unwrap();
            trace.sounding_notes[0].midi
        })
    };
    let [first, second] = heard(&app);
    for (scope, expected) in [
        (MaterialEditScope::PlacementLocal(101), [first, second]),
        (MaterialEditScope::ThisVisit(41), [first, second + 12]),
    ] {
        app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
            tile,
            scope,
        })
        .unwrap();
        let _ = app.press_keys(["q", "t", "e"]);
        assert_eq!(heard(&app), expected, "{scope:?} {}", app.status());
    }
}

#[test]
fn a_recorded_key_lands_in_the_visit_being_edited() {
    let mut app = two_visit_app();
    edit_second_visit(&mut app);
    let shared = app.node(1).unwrap().clone();
    app.toggle_midi_record();
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 67,
        velocity: 100,
    })
    .unwrap();
    assert_eq!(app.node(1), Some(&shared));
    let visit = material_rack(&app).focused_stage_id;
    assert_ne!(visit, 1);
    assert_ne!(app.node(visit).unwrap().body, shared.body);
}

fn play_chord(app: &mut App) {
    for note in [60, 64, 67] {
        play_key(app, note);
    }
}

#[test]
fn a_chord_recorded_during_playback_stays_together_in_the_visit() {
    let mut app = two_visit_app();
    edit_second_visit(&mut app);
    let shared = app.node(1).unwrap().clone();
    app.apply(cadence_app::Action::Play { playing: true })
        .unwrap();
    app.toggle_midi_record();
    play_chord(&mut app);
    assert_eq!(app.node(1), Some(&shared));
    let NodeBody::Notes { events, .. } =
        &app.node(material_rack(&app).focused_stage_id).unwrap().body
    else {
        unreachable!()
    };
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].chord.len(), 2);
}

fn chord_sizes(app: &App, node: u64) -> Vec<usize> {
    let NodeBody::Notes { events, .. } = &app.node(node).unwrap().body else {
        unreachable!()
    };
    events.iter().map(|event| 1 + event.chord.len()).collect()
}

fn play_key(app: &mut App, note: u8) {
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note,
        velocity: 100,
    })
    .unwrap();
}

/// "From here" starts a new phrase for the rest of the song. The whole chord joins it, even when
/// it is chosen while the chord is held, so every later repeat plays all of it.
#[test]
fn a_chord_recorded_from_here_stays_together_in_every_later_repeat() {
    for keys_before in [0, 1] {
        let mut app = two_visit_app();
        edit_second_visit(&mut app);
        app.apply(cadence_app::Action::Play { playing: true })
            .unwrap();
        app.toggle_midi_record();
        for (index, note) in [60, 64, 67].into_iter().enumerate() {
            if index == keys_before {
                app.set_from_here(true);
            }
            play_key(&mut app, note);
        }
        let later = app.selected_node().unwrap();
        assert_eq!(chord_sizes(&app, later), [3], "{keys_before}");
    }
}

/// A chord ends when playback stops or its first key is undone, even though the next key can
/// fall on the same step of the song.
#[test]
fn a_new_take_or_an_undo_starts_a_new_chord() {
    use cadence_app::Action;
    let mut app = two_visit_app();
    app.apply(Action::SelectNode { node: 1 }).unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    app.toggle_midi_record();
    app.apply(Action::Play { playing: true }).unwrap();
    play_key(&mut app, 60);
    app.apply(Action::Undo).unwrap();
    play_key(&mut app, 62);
    assert_eq!(chord_sizes(&app, 1), [1]);
    play_key(&mut app, 65);
    assert_eq!(chord_sizes(&app, 1), [2]);

    app.apply(Action::Play { playing: false }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    play_key(&mut app, 67);
    assert_eq!(chord_sizes(&app, 1), [1]);

    app.apply(Action::Play { playing: false }).unwrap();
    let first = app.node(1).unwrap().clone();
    app.apply(Action::CreateNode {
        name: Some("Answer".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: Vec::new(),
        },
    })
    .unwrap();
    let answer = app.selected_node().unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    play_key(&mut app, 72);
    assert_eq!(chord_sizes(&app, answer), [1], "{}", app.status());
    assert_eq!(app.node(1), Some(&first));
}

/// `A` starts and stops playback too. A key belongs to the phrase that is open when it is played,
/// not to one auditioned earlier.
#[test]
fn a_key_played_over_an_audition_goes_into_the_open_phrase() {
    use cadence_app::Action;
    for first_with_audition in [false, true] {
        let mut app = two_visit_app();
        app.apply(Action::SelectNode { node: 1 }).unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        app.toggle_midi_record();
        let toggle = |app: &mut App, audition: bool| {
            app.press_keys([if audition { "a" } else { "Space" }])
                .unwrap();
        };
        toggle(&mut app, first_with_audition);
        assert!(app.playing(), "{}", app.status());
        play_key(&mut app, 60);
        toggle(&mut app, first_with_audition);
        assert!(!app.playing());
        let first = app.node(1).unwrap().clone();
        app.apply(Action::CreateNode {
            name: Some("Answer".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: Vec::new(),
            },
        })
        .unwrap();
        let answer = app.selected_node().unwrap();
        app.apply(Action::Audition {
            node: answer,
            length: None,
        })
        .unwrap();
        assert!(app.playing(), "{}", app.status());
        play_key(&mut app, 72);
        play_key(&mut app, 76);
        assert_eq!(chord_sizes(&app, answer), [2], "{}", app.status());
        app.apply(Action::RestartLoop).unwrap();
        play_key(&mut app, 79);
        assert_eq!(chord_sizes(&app, answer), [1], "{}", app.status());
        assert_eq!(app.node(1), Some(&first));
    }
}

/// Recording can also start from another lens, where the edit may move the selection.
#[test]
fn a_key_recorded_with_the_score_focused_says_where_it_went() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 1,
        step: Some(0),
    })
    .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::FocusTile(score))
        .unwrap();
    app.apply(cadence_app::Action::Play { playing: true })
        .unwrap();
    app.toggle_midi_record();
    play_chord(&mut app);
    let NodeBody::Notes { events, .. } = &app.node(1).unwrap().body else {
        unreachable!()
    };
    assert_eq!(events[0].chord.len(), 2);
    assert!(app.status().contains("Rec step 1"), "{}", app.status());
}

#[test]
fn inspecting_silence_keeps_underlying_stages_and_suppresses_placement_out() {
    let mut app = two_visit_app();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 102,
        start_step: 48,
    })
    .unwrap();
    let rack = material_rack(&app);
    assert_eq!(rack.available_visit.unwrap().0, 41);
    assert!(rack.trace_summary.unwrap().contains("Explicit silence"));
    assert_eq!(rack.trace_ribbon.last().unwrap().node_id, 6);
    let cadence_app::view::SourcePreviewKind::Notes(notes) = &rack.monitors[0].kind else {
        panic!("Expected note stream")
    };
    assert!(notes[12].is_some());
    assert!(notes[16..20].iter().all(Option::is_none));
    assert!(notes[20].is_some());
}

#[test]
fn adding_a_material_stage_updates_the_heard_chain_for_exactly_the_chosen_scope() {
    use cadence_app::Action;
    use cadence_core::material::NodeOverrideScope;
    for scope in [
        MaterialEditScope::SharedSource,
        MaterialEditScope::SharedSection(30),
        MaterialEditScope::ThisVisit(41),
    ] {
        let mut app = two_visit_app();
        let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
        app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
            lane_id: 21,
            placement_id: 101,
            start_step: 32,
        })
        .unwrap();
        app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
            tile,
            scope,
        })
        .unwrap();
        let before = app.project().clone();
        app.apply_pointer_op(
            cadence_app::pointer::MaterialOp::OpenMaterialAddStagePicker {
                tile,
                anchor_node: 6,
            },
        )
        .unwrap();
        app.press_keys(["Enter"]).unwrap();
        let project = app.project();
        let raw = project.any_placement(101).unwrap().1.node;
        let at = |visit| {
            project
                .resolve_node_override(Some(NodeOverrideScope::Instance(visit)), raw)
                .0
        };
        let inserted = at(41);
        assert_ne!(inserted, 6, "{scope:?}: {}", app.status());
        assert_eq!(
            at(40),
            if scope == MaterialEditScope::ThisVisit(41) {
                6
            } else {
                inserted
            }
        );
        let input = project.node(inserted).unwrap().body.main_source().unwrap();
        assert_eq!(
            project.node(input).unwrap().body,
            before.node(6).unwrap().body
        );
        assert_eq!(project.any_placement(100).unwrap().1.node, 3);
        assert!(material_rack(&app).stages.iter().any(|s| s.id == inserted));
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &before);
        app.apply(Action::Redo).unwrap();
        assert!(app.project().node(inserted).is_some());
    }
}

#[test]
fn held_chords_and_substep_controls_trace_the_onsets_that_supply_them() {
    use cadence_core::material::NodeValue;
    let mut p = shared_chord_two_visit_project();
    p.node_mut(1).unwrap().body = NodeBody::Notes {
        length_steps: 16,
        events: vec![NoteEvent::midi(0, 60).with_gate(NoteGate::new(4.0).unwrap())],
    };
    p.node_mut(4).unwrap().body = NodeBody::Apply {
        op: TransformOp::Arp {
            mode: ArpMode::Up,
            rate: 2,
        },
        bypassed: false,
        main: 1,
        side: vec![],
    };
    p.nodes.push(Node::named(
        800,
        "Level",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 4,
                    value: 1.0,
                },
            ],
        },
    ));
    p.node_mut(6).unwrap().body = NodeBody::Apply {
        op: TransformOp::Control {
            target: "cutoff".into(),
        },
        bypassed: false,
        main: 4,
        side: vec![800],
    };
    p.validate().unwrap();
    let trace = p.trace_step(21, 2, &[]).unwrap();
    assert_eq!(trace.stages.first().unwrap().stage_time, 0);
    let sides = &trace.stages.last().unwrap().side_inputs;
    assert_eq!(sides.len(), 2);
    for (side, event) in sides.iter().zip(&trace.output_events) {
        assert_eq!(side.input_index, 0);
        assert_eq!(side.offset, event.offset);
        assert_eq!(
            side.value,
            NodeValue::Value(event.controls.last().unwrap().1)
        );
    }
    assert_eq!(sides[1].value, NodeValue::Value(0.625));
}

#[test]
fn visit_property_edit_clones_the_inherited_section_stage_and_keeps_the_authored_target() {
    use cadence_app::{Action, KeyStep};
    let mut project = shared_chord_two_visit_project();
    let section_stage = 103;
    project.nodes.push(Node::named(
        section_stage,
        "Build chord",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 2)],
        },
    ));
    project.sections[0].node_overrides.push((1, section_stage));
    let mut app = App::new_in_memory(project.clone(), "visit.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Compose,
    ))
    .unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 20,
        placement_id: 100,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile,
        node_id: 1,
        step: Some(0),
    })
    .unwrap();
    let set_scope = |app: &mut App, scope| {
        app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope { tile, scope })
            .unwrap()
    };
    set_scope(&mut app, MaterialEditScope::SharedSection(30));
    assert_eq!(material_rack(&app).focused_stage_id, section_stage);
    set_scope(&mut app, MaterialEditScope::ThisVisit(41));
    assert_eq!(material_rack(&app).focused_stage_id, section_stage);
    app.press_keys(["q", "t", "c", "e"]).unwrap();
    let sheet = app.authoring_view().expect("properties of inherited stage");
    assert_eq!(sheet.text, "Build chord");
    app.press_keys([
        KeyStep::stroke("Ctrl+u"),
        KeyStep::text("Second build chord"),
        KeyStep::stroke("Enter"),
        KeyStep::stroke("Ctrl+u"),
        KeyStep::text("8"),
        KeyStep::stroke("Ctrl+Enter"),
    ])
    .unwrap();
    assert!(!app.is_authoring(), "{}", app.status());
    let [(target, replacement)] = app.project().instances[1].node_overrides.as_slice() else {
        panic!("expected a single visit override");
    };
    assert_eq!(*target, 1);
    let replacement = *replacement;
    let rack = material_rack(&app);
    assert_eq!(rack.edit_scope, MaterialEditScope::ThisVisit(41));
    assert_eq!(rack.focused_stage_id, replacement);
    assert_eq!(rack.focused_authored_id, 1);
    let copy = app.node(replacement).unwrap();
    assert_eq!(copy.name_str(), Some("Second build chord"));
    assert!(
        matches!(&copy.body, NodeBody::Notes { length_steps: 8, events } if events[0].pitch == Pitch::degree(2))
    );
    assert_eq!(app.node(1), project.node(1));
    assert_eq!(app.node(section_stage), project.node(section_stage));
    assert!(app.project().instances[0].node_overrides.is_empty());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &project);
    assert_eq!(material_rack(&app).focused_stage_id, section_stage);
    app.apply(Action::Redo).unwrap();
    assert_eq!(material_rack(&app).focused_stage_id, replacement);
    set_scope(&mut app, MaterialEditScope::SharedSection(30));
    assert_eq!(material_rack(&app).focused_stage_id, section_stage);
    set_scope(&mut app, MaterialEditScope::SharedSource);
    assert_eq!(material_rack(&app).focused_stage_id, 1);
}

#[test]
fn local_scope_rejects_stage_changes_but_permits_piano_roll_exceptions() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::PlacementLocal(101),
    })
    .unwrap();
    let original = app.project().clone();
    let revision = app.revision();
    for command in [
        cadence_app::pointer::MaterialOp::ToggleTransformBypass { node_id: 6 },
        cadence_app::pointer::MaterialOp::OpenMaterialSideInputPicker {
            tile,
            target_node: 6,
            side_index: 0,
        },
    ] {
        let error = app.apply_pointer_op(command).unwrap_err();
        assert!(error.to_string().contains("Local edits affect steps only"));
        assert_eq!(app.status(), error.to_string());
        assert_eq!(app.revision(), revision);
        assert_eq!(app.project(), &original);
    }
    app.apply_pointer_op(cadence_app::pointer::DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 0,
        velocity: 0.3,
    })
    .unwrap();
    assert_eq!(app.project().nodes, original.nodes);
    let (_, placement) = app.project().any_placement(101).unwrap();
    assert_eq!(placement.exceptions.len(), 1);
    assert_eq!(placement.exceptions[0].step, 0);
    app.apply(cadence_app::Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
}

#[test]
fn reconnecting_a_side_input_on_a_visit_preserves_the_section_and_the_active_stage() {
    let mut original = shared_chord_two_visit_project();
    let inherited = original.node(6).unwrap().body.clone();
    original
        .nodes
        .push(Node::named(103, "Build mask", inherited));
    original.nodes.push(Node::named(
        104,
        "Open gate",
        NodeBody::Rhythm {
            steps: vec![true; 4],
        },
    ));
    original.sections[0].node_overrides.push((6, 103));
    let mut app = App::new_in_memory(original.clone(), "mask.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Compose,
    ))
    .unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    assert_eq!(material_rack(&app).focused_stage_id, 103);
    app.apply_pointer_op(
        cadence_app::pointer::MaterialOp::OpenMaterialSideInputPicker {
            tile,
            target_node: 103,
            side_index: 0,
        },
    )
    .unwrap();
    let row = app
        .picker_view()
        .unwrap()
        .items
        .iter()
        .position(|(label, ..)| label == "Open gate")
        .unwrap();
    app.apply_pointer_op(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::ActivateRow(row)),
    )
    .unwrap();
    let [(target, replacement)] = app.project().instances[1].node_overrides.as_slice() else {
        panic!("expected a visit override for the mask")
    };
    assert_eq!(*target, 6);
    let rack = material_rack(&app);
    assert_eq!(rack.focused_stage_id, *replacement);
    assert_eq!(rack.focused_authored_id, 6);
    assert_eq!(app.project().node(103), original.node(103));
    assert_eq!(
        [3, 35].map(|step| app
            .project()
            .trace_step(21, step, &[])
            .unwrap()
            .sounding_notes
            .len()),
        [0, 1]
    );
    app.apply(cadence_app::Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
}

#[test]
fn visit_insertion_retains_the_parameter_drivers_that_shape_the_inherited_stage() {
    use cadence_core::macros::{MacroBinding, MacroControl};
    use cadence_core::material::{Modulation, NodeOverrideScope};
    use cadence_core::params::{NodeParam, ParamRef};
    let mut p = shared_chord_two_visit_project();
    p.node_mut(6).unwrap().body = NodeBody::Apply {
        op: TransformOp::Arp {
            mode: ArpMode::Up,
            rate: 1,
        },
        bypassed: false,
        main: 3,
        side: vec![],
    };
    let addr = |node| ParamRef::Node {
        node,
        param: NodeParam::ArpRate,
    };
    let mut knob = MacroControl::new(0, "Rate");
    knob.bindings.push(MacroBinding::new(addr(6), 0.0, 1.0));
    p.macros.push(knob);
    p.nodes.push(Node::named(
        800,
        "Motion",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    ));
    p.modulations.push(Modulation {
        id: 801,
        name: "Speed".into(),
        target: addr(6),
        node: 800,
    });
    p.sections[0].values.push((addr(6), 2.0));
    p.instances[1].values.push((addr(6), 3.0));
    let before = p.trace_step(21, 32, &[]).unwrap().output_events;
    let mut app = App::new_in_memory(p.clone(), "scope.json".into()).unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    app.apply_pointer_op(
        cadence_app::pointer::MaterialOp::OpenMaterialAddStagePicker {
            tile,
            anchor_node: 6,
        },
    )
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    let project = app.project();
    let output = project
        .resolve_node_override(Some(NodeOverrideScope::Instance(41)), 6)
        .0;
    let input = project.node(output).unwrap().body.main_source().unwrap();
    assert_eq!(project.section_value_at(addr(input), 32), Some(3.0));
    assert_eq!(project.driver(addr(input)).unwrap().node, 800);
    assert!(project.macros[0]
        .bindings
        .iter()
        .any(|b| b.target == addr(input)));
    assert_eq!(
        project.trace_step(21, 32, &[]).unwrap().output_events,
        before
    );
    app.apply(cadence_app::Action::Undo).unwrap();
    assert_eq!(app.project(), &p);
}

#[test]
fn inline_material_rename_is_scoped_while_an_explicit_action_names_the_requested_node() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 20,
        placement_id: 100,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    let source = material_rack(&app).focused_stage_id;
    let original = app.node(source).unwrap().clone();
    app.open_palette_view("Rename Node");
    app.press_keys(["Enter"]).unwrap();
    assert!(app.value_input_view().unwrap().select_all);
    app.press_keys([
        cadence_app::KeyStep::text("Second pass"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let edited = material_rack(&app).focused_stage_id;
    assert_ne!(edited, source);
    assert_eq!(app.node(edited).unwrap().name_str(), Some("Second pass"));
    assert_eq!(app.node(source), Some(&original));
    app.apply(cadence_app::Action::RenameNode {
        node: source,
        name: Some("Shared chords".into()),
    })
    .unwrap();
    assert_eq!(app.node(source).unwrap().name_str(), Some("Shared chords"));
    assert_eq!(app.node(edited).unwrap().name_str(), Some("Second pass"));
}

#[test]
fn create_from_a_pinned_visit_stays_in_that_tile_and_starts_an_independent_source() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::WorkspaceOp::ToggleTilePin(tile))
        .unwrap();
    let count = app.layout().tile_count();
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::BranchPatternNode {
        tile: Some(tile),
        node_id: 6,
        preset: cadence_app::BranchPatternPreset::Variation,
    })
    .unwrap();
    assert_eq!(app.layout().tile_count(), count);
    let deck = app.layout().deck(tile).unwrap();
    assert!(deck.state.material.occurrence.is_none());
    assert_eq!(
        deck.state.material.edit_scope,
        MaterialEditScope::SharedSource
    );
    let id = deck.state.material.output_node.unwrap();
    assert_eq!(app.project().node(id).unwrap().body.main_source(), Some(6));
    assert!(app
        .project()
        .instance(41)
        .unwrap()
        .node_overrides
        .is_empty());
}

#[test]
fn layout_switch_keeps_the_placed_output_while_inspecting_an_upstream_stage() {
    use cadence_app::pointer::{MaterialOp, ScoreOp};
    let mut app = two_visit_app();
    app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 35,
    })
    .unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(MaterialOp::SelectMaterialStage {
        tile,
        node_id: 4,
        step: None,
    })
    .unwrap();
    app.apply_pointer_op(MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    app.apply_pointer_op(MaterialOp::ToggleMaterialTrace { tile })
        .unwrap();
    let original = material_rack(&app);
    for preset in ["2", "4", "1"] {
        app.press_keys(["z", "d", preset]).unwrap();
        let mr = material_rack(&app);
        assert_eq!(mr.focused_stage_id, 4);
        assert_eq!(mr.output_node_id, 6);
        assert_eq!(mr.available_placement, Some(101));
        assert_eq!(mr.available_visit.as_ref().unwrap().0, 41);
        assert_eq!(mr.edit_scope, MaterialEditScope::ThisVisit(41));
        assert_eq!(mr.trace_summary, original.trace_summary);
        assert_eq!(mr.trace_ribbon, original.trace_ribbon);
    }
    assert_eq!(app.revision(), 0);
}

#[test]
fn orbit_reports_hidden_lanes_and_honors_silence_in_the_visible_visit() {
    let mut p = shared_chord_two_visit_project();
    for i in 0..6 {
        let mut lane = Lane::new(300 + i, format!("Layer {i}"), 10);
        lane.placements.push(Placement::new(400 + i, 1, 0, 64));
        p.lanes.push(lane);
    }
    p.instances.reverse();
    let mut app = App::new_in_memory(p, "orbit-context.json".into()).unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::OpenOrbitLens {
        instance_id: Some(41),
    })
    .unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "");
    let orbit = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Orbit(o) => Some(o),
            _ => None,
        })
        .unwrap();
    assert_eq!(orbit.rings.len(), 6);
    assert!(
        orbit.header.contains("Build #2") && orbit.header.contains("6 of 8 lanes"),
        "{}",
        orbit.header
    );
    let arp = orbit.rings.iter().find(|r| r.lane_id == 21).unwrap();
    assert!(!arp.notes.is_empty());
    assert!(arp
        .notes
        .iter()
        .all(|n| !(16.0..20.0).contains(&(n.angle_norm * arp.cycle_steps as f32))));
}

#[test]
fn orbit_hover_retains_the_pinned_visit_while_score_points_to_another_repeat() {
    use cadence_app::layout::MaterialOccurrence;
    use cadence_app::pointer::{HoveredContext, HoveredEntity, ScoreOp, WorkspaceOp};

    let mut app = two_visit_app();
    app.apply_pointer_op(ScoreOp::OpenArrangeSection { instance_id: 41 })
        .unwrap();
    let tile = app.layout().find_kind(DeckKind::Orbit).unwrap();
    app.apply_pointer_op(WorkspaceOp::ToggleTilePin(tile))
        .unwrap();
    app.set_arrange_cursor(Some(21), 0);
    let fv = app.frame_view(&AudioSnapshot::default(), "");
    let ring = fv
        .decks
        .iter()
        .find_map(|deck| match &deck.view {
            DeckView::Orbit(orbit) if deck.id == tile => {
                orbit.rings.iter().find(|ring| ring.placement_id == 101)
            }
            _ => None,
        })
        .unwrap();
    let at = ring.occurrence();
    assert_eq!(
        at,
        MaterialOccurrence {
            visit: Some(41),
            lane: 21,
            placement: 101,
            song_step: 32
        }
    );
    let original = app.project().clone();
    app.set_hovered_context(Some(HoveredContext {
        cursor_pos: [0.0, 0.0],
        tile: Some(tile),
        deck: Some(DeckKind::Orbit),
        entity: Some(HoveredEntity::OrbitPlacement(at)),
        param: None,
        radial_target: None,
    }));
    assert_eq!(app.arrange_ui().step, 0);
    let hover = app.hover_context();
    assert_eq!(hover.visit, Some(41));
    assert_eq!(hover.step, Some(32));
    assert_eq!(hover.placement, Some(101));
    assert_eq!(hover.lane, Some(21));
    assert_eq!(app.project(), &original);
    app.press_keys(["s"]).unwrap();
    assert!(app.flags().lane_solo(21));
    assert_eq!(app.arrange_ui().step, 32);
}

#[test]
fn score_twins_keep_distinct_visits_marquees_and_folded_rows() {
    use cadence_app::layout::{DropZone, SplitAxis};
    use cadence_app::pointer::{ScoreOp, WorkspaceOp};
    let mut project = shared_chord_two_visit_project();
    project.lanes.push(Lane::new(22, "Pad doubles", 10));
    let mut app = App::new_in_memory(project, "positions.json".into()).unwrap();
    let first = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(WorkspaceOp::FocusTile(first)).unwrap();
    app.set_arrange_cursor(Some(20), 0);
    app.toggle_fold_shared_lanes().unwrap();
    let select = |app: &mut App, row, step| {
        app.apply_pointer_op(ScoreOp::MarqueeSelectArrange {
            start_row: row,
            end_row: row,
            start_step: step,
            end_step: step,
        })
        .unwrap();
    };
    select(&mut app, 0, 0);
    app.apply_pointer_op(WorkspaceOp::SplitTile {
        tile: first,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Arrange),
    })
    .unwrap();
    let second = app.layout().focus();
    assert_ne!(first, second);
    assert!(!app.has_arrange_multi_selection());
    select(&mut app, 1, 53);
    let inspect = |app: &App, id| {
        let frame = app.frame_view(&AudioSnapshot::default(), "");
        let DeckView::Arrange(score) = &frame.decks.iter().find(|d| d.id == id).unwrap().view
        else {
            panic!("Score expected")
        };
        (
            score.cursor_step,
            score.selected_lane,
            score.lanes.len(),
            score.selected_placements.clone(),
        )
    };
    let pad = (0, Some(20), 2, vec![(100, 0, 0)]);
    let arp = (52, Some(21), 3, vec![(101, 1, 32)]);
    assert_eq!(inspect(&app, first), pad);
    assert_eq!(inspect(&app, second), arp);
    assert_eq!(app.block(101).unwrap().start_step(), 32);
    app.apply_pointer_op(WorkspaceOp::FocusTile(first)).unwrap();
    assert_eq!(app.selected_lane(), Some(20));
    assert_eq!(app.block(100).unwrap().start_step(), 0);
    app.apply_pointer_op(WorkspaceOp::DockTile {
        src: first,
        dst: second,
        zone: DropZone::Swap,
    })
    .unwrap();
    assert_eq!(inspect(&app, first), arp);
    assert_eq!(inspect(&app, second), pad);
    app.apply_pointer_op(WorkspaceOp::FocusTile(first)).unwrap();
    assert_eq!(app.block(101).unwrap().start_step(), 32);
    assert_eq!(app.selected_placement(), Some(101));
    app.apply_pointer_op(ScoreOp::SelectArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 49,
    })
    .unwrap();
    assert_eq!(
        inspect(&app, first),
        arp,
        "a hit masked by Silence is stale"
    );
    assert_eq!(app.revision(), 0);
}

#[test]
fn a_marquee_on_a_resumed_section_phrase_copies_its_whole_occurrence() {
    use cadence_app::pointer::ScoreOp;
    let mut app = two_visit_app();
    app.apply_pointer_op(ScoreOp::MarqueeSelectArrange {
        start_row: 1,
        end_row: 1,
        start_step: 53,
        end_step: 54,
    })
    .unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "");
    let score = frame
        .decks
        .iter()
        .find_map(|slot| match &slot.view {
            DeckView::Arrange(s) => Some(s),
            _ => None,
        })
        .unwrap();
    let spans: Vec<_> = score
        .lanes
        .iter()
        .flat_map(|lane| &lane.placements)
        .filter(|p| p.id == 101)
        .map(|p| (p.start_step, p.selected))
        .collect();
    assert_eq!(spans, vec![(0, false), (32, true), (52, true)]);
    assert_eq!(score.selected_placements, vec![(101, 1, 32)]);
    app.press_keys(["Ctrl+c"]).unwrap();
    assert_eq!(app.revision(), 0);
    let before = app.project().clone();
    app.press_keys(["Ctrl+v"]).unwrap();
    let block = app.block(app.selected_placement().unwrap()).unwrap();
    assert_eq!(block.length_steps(), 24);
    app.apply(cadence_app::Action::Undo).unwrap();
    assert_eq!(app.project(), &before);
}

#[test]
fn orbit_and_score_append_the_same_shared_pass_after_a_later_visit() {
    let mut app = two_visit_app();
    let before = app.project().clone();
    let first = before.instances[0].id;
    let section = before.instances[0].section;
    app.open_radial(
        cadence_app::RadialTarget::ArrangeSection { instance_id: first },
        cadence_app::RadialOrigin::Keyboard,
    );
    app.press_keys(["d"]).unwrap();
    let visits = app.project().instances_of(section);
    assert_eq!(visits.len(), 3);
    assert_eq!(visits[2].start_step, 64);
    app.apply(cadence_app::Action::Undo).unwrap();
    assert_eq!(app.project(), &before);
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::AppendSectionPass {
        section_id: section,
    })
    .unwrap();
    let visits = app.project().instances_of(section);
    assert_eq!(visits.len(), 3);
    assert_eq!(visits[2].start_step, 64);
    app.apply(cadence_app::Action::Undo).unwrap();
    assert_eq!(app.project(), &before);
}
