use cadence_app::{
    layout::{DeckKind, WorkspacePreset},
    view::DeckView,
    App, MaterialEditScope, PointerOp,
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
    runtime::AudioSnapshot,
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
    app.apply_pointer_op(PointerOp::ApplyWorkspacePreset(WorkspacePreset::Compose))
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
    app.apply_pointer_op(PointerOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::SelectMaterialStage {
        tile,
        node_id: 6,
        step: None,
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::SetMaterialEditScope {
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
    app.apply_pointer_op(PointerOp::ToggleTransformBypass {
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
#[test]
fn selecting_placements_follows_both_visits() {
    let mut app = two_visit_app();
    for step in [0, 32] {
        app.apply_pointer_op(PointerOp::SelectArrangePlacement {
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
    app.apply_pointer_op(PointerOp::OpenArrangePlacement {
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
    app.apply_pointer_op(PointerOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::ToggleTilePin(tile))
        .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(PointerOp::FocusTile(score)).unwrap();
    app.apply_pointer_op(PointerOp::SelectArrangePlacement {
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
}
#[test]
fn opening_then_selecting_a_different_visit_updates_trace() {
    let mut app = two_visit_app();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(PointerOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::ToggleMaterialTrace { tile })
        .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(PointerOp::FocusTile(score)).unwrap();
    app.apply_pointer_op(PointerOp::SelectArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 0,
    })
    .unwrap();
    let mr = material_rack(&app);
    assert_eq!(mr.available_visit.unwrap().0, 40);
    assert_eq!(mr.uses_count, 2);
    assert_eq!(mr.trace_summary.as_deref(), Some("Step 1 · Sounded"));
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
    app.apply_pointer_op(PointerOp::ApplyWorkspacePreset(WorkspacePreset::Mix))
        .unwrap();
    app.apply_pointer_op(PointerOp::SelectArrangePlacement {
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
    let compiled_pan = OutParam::Pan.denormalize(compiled.mixer.automations[0].points[32].value);
    assert_eq!(master.effective_pan.unwrap(), compiled_pan);
}
#[test]
fn pinned_orbit_respects_section_instance() {
    let mut app = two_visit_app();
    app.apply_pointer_op(PointerOp::OpenArrangeSection { instance_id: 41 })
        .unwrap();
    let tile = app.layout().find_kind(DeckKind::Orbit).unwrap();
    app.apply_pointer_op(PointerOp::ToggleTilePin(tile))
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
    app.apply_pointer_op(PointerOp::ApplyWorkspacePreset(WorkspacePreset::Compose))
        .unwrap();
    app.apply_pointer_op(PointerOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 0,
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::ToggleScoreCompare).unwrap();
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
    app.apply_pointer_op(PointerOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 32,
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::SelectMaterialStage {
        tile,
        node_id: 1,
        step: Some(0),
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::SetMaterialEditScope {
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
    app.apply_pointer_op(PointerOp::SetPatternNoteVelocity {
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
    app.apply_pointer_op(PointerOp::ClearMaterialScopeOverride {
        tile,
        authored_node: 1,
    })
    .unwrap();
    assert_eq!(velocities(&app), baseline);
    assert_eq!(material_rack(&app).uses_count, 4);
}

#[test]
fn inspecting_silence_keeps_underlying_stages_and_suppresses_placement_out() {
    let mut app = two_visit_app();
    app.apply_pointer_op(PointerOp::OpenArrangePlacement {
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
