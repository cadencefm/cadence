use super::*;

fn scene(app: &App) -> (FrameView, DisplayList) {
    let frame = snapshot_frame(app);
    let dl = build_display_list(&frame, 2200.0, 1400.0, 1.0, &Theme::cadence_dark());
    (frame, dl)
}

#[test]
fn velocity_stem_edits_the_root_until_a_lower_chord_tone_is_selected() {
    use cadence_core::domain::Velocity;
    use cadence_core::material::{NodeBody, NoteEvent};
    use cadence_core::music::{ChordTone, Pitch};

    let (mut app, id) = note_drag_project();
    app.author(cadence_app::MaterialEdit::SetNote {
        node: id,
        step: 1,
        events: vec![NoteEvent::midi(1, 60)
            .with_velocity(Velocity::new(0.6).unwrap())
            .with_chord(vec![ChordTone {
                pitch: Pitch::Midi(55),
                velocity: Velocity::new(0.25).unwrap(),
                gate: Default::default(),
            }])
            .unwrap()],
    })
    .unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    app.view(cadence_app::Cursor::Step(0)).unwrap();
    let original = app.document().project().clone();
    let velocities = |app: &App| {
        let NodeBody::Notes { events, .. } = &app.document().project().node(id).unwrap().body
        else {
            panic!("expected notes")
        };
        let root = events.iter().find(|e| e.step == 1).unwrap();
        [root.chord()[0].velocity.as_f32(), root.velocity.as_f32()]
    };
    let before = velocities(&app);
    let button = PointerButtonKind::Left;
    let mods = PointerMods::default();
    for voice in [1, 0] {
        if voice == 0 {
            let (frame, dl) = scene(&app);
            let [x, y] = visible_hit_point_in(
                dl.hits(),
                HitTarget::Pattern(PatternHit::NoteBar {
                    step: 1,
                    midi: 55,
                    voice,
                }),
            );
            PointerController::new().apply_synthetic_gesture(
                SyntheticPointerGesture::Click { x, y, button, mods },
                &mut app,
                &cadence_core::runtime::AudioSnapshot::default(),
                &frame,
                dl.hits(),
            );
            assert_eq!(
                (
                    app.editor().workspace().material_position().step(),
                    app.editor().workspace().material_position().voice()
                ),
                (1, 0)
            );
        }
        let (frame, dl) = scene(&app);
        let [x, y] = visible_hit_point_in(
            dl.hits(),
            HitTarget::Pattern(PatternHit::VelocityStem { step: 1, voice }),
        );
        PointerController::new().apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: x,
                from_y: y,
                to_x: x,
                to_y: y - 12.0,
                button,
                mods,
                steps: 3,
            },
            &mut app,
            &cadence_core::runtime::AudioSnapshot::default(),
            &frame,
            dl.hits(),
        );
        let after = velocities(&app);
        assert!(after[voice] > before[voice]);
        assert_eq!(after[1 - voice], before[1 - voice]);
        app.author(cadence_app::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &original);
    }
}

#[test]
fn material_drag_ends_when_the_following_twin_changes_visit_or_song_step() {
    use cadence_core::material::{
        Item, Lane, Node, NodeBody, NoteEvent, Placement, Section, SectionInstance,
    };
    use cadence_core::mixer::Rack;
    use cadence_core::rack::RackPatch;

    let mut project = Project::empty();
    project.bars = cadence_core::domain::BarCount::new(2).unwrap();
    project.nodes.push(Node::named(
        1,
        "Phrase",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::midi(1, 60)],
        },
    ));
    project
        .racks
        .push(Rack::voice(2, "Lead", RackPatch::default_synth()));
    project.lanes.push(Lane::new(3, "Lead", 2));
    let mut section = Section::new(4, "Verse", 16);
    section.items.push(Item::Play {
        lane: 3,
        placement: Placement::in_section(5, 1, 0, 16),
    });
    project.sections.push(section);
    project.instances.extend([
        SectionInstance::new(6, 4, 0),
        SectionInstance::new(7, 4, 16),
    ]);
    let open = |app: &mut App, start_step| {
        app.pointer_score(ScoreOp::OpenArrangePlacement {
            lane_id: 3,
            placement_id: 5,
            start_step,
        })
        .unwrap();
        app.layout().focus()
    };
    let occurrence = |frame: &FrameView, tile| {
        find_pattern_view_for_tile(frame, Some(tile))
            .unwrap()
            .material_rack
            .as_ref()
            .unwrap()
            .occurrence
            .unwrap()
    };
    // Both destinations read the same step of this repeating phrase.
    for next_step in [0, 20] {
        let mut app = App::new_in_memory(project.clone(), "repeated.json".into()).unwrap();
        let pinned = open(&mut app, 0);
        app.view(WorkspaceOp::ToggleTilePin(pinned)).unwrap();
        let following = open(&mut app, 16);
        assert_ne!(pinned, following);
        let (frame, dl) = scene(&app);
        let hit = dl
            .hits()
            .entries()
            .iter()
            .find(|hit| {
                let [x, y] = hit.bounds.center();
                hit.target == HitTarget::Pattern(PatternHit::VelocityStem { step: 1, voice: 0 })
                    && resolve_tile_at(x, y, hit.target, &frame, dl.hits()) == Some(following)
            })
            .unwrap();
        let [x, y] = hit.bounds.center();
        let mods = PointerMods::default();
        let mut pointer = PointerController::new();
        pointer.handle_event(
            PointerEvent::ButtonDown {
                x,
                y,
                button: PointerButtonKind::Left,
                mods,
            },
            &mut app,
            &frame,
            dl.hits(),
        );
        pointer.handle_event(
            PointerEvent::Move {
                x,
                y: y + 12.0,
                mods,
            },
            &mut app,
            &frame,
            dl.hits(),
        );
        assert_eq!(app.editor().input().drag().edits_committed(), 1);
        let moved = app.document().project().clone();
        assert_eq!(
            occurrence(&snapshot_frame(&app), following),
            occurrence(&frame, following)
        );
        assert_eq!(open(&mut app, next_step), following);
        let (rebound, new_dl) = scene(&app);
        assert!(rebound.continues_timeline(&frame.timeline_stamp(), following));
        assert_eq!(occurrence(&frame, pinned), occurrence(&rebound, pinned));
        assert_eq!(occurrence(&frame, following).song_step, 16);
        assert_eq!(occurrence(&rebound, following).song_step, next_step);
        pointer.handle_event(
            PointerEvent::Move {
                x,
                y: y + 30.0,
                mods,
            },
            &mut app,
            &rebound,
            new_dl.hits(),
        );
        assert!(!pointer.is_dragging());
        assert!(!app.editor().input().drag().is_active());
        assert_eq!(app.document().project(), &moved);
        app.author(cadence_app::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &project);
    }
}
