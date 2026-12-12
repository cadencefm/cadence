use cadence_core::{
    live::Performance,
    material::{
        Launchable, LiveFlags, Modulation, Node, NodeBody, Override, PhaseMode, Project,
        TransformOp,
    },
    mixer::{OutParam, RackRef},
    music::{EndRule, StepChange, StepCondition},
    params::{NodeParam, ParamRef, RackParam},
    playback::{
        pattern_playback, pattern_playback_live, LiveProjection, PlaybackClock, PlaybackRequest,
        PlaybackScope, PlaybackUse,
    },
    timeline::Segment,
};

fn request(node: u64, step: f64) -> PlaybackRequest {
    PlaybackRequest {
        node,
        scope: PlaybackScope::Definition,
        preferred_placement: None,
        clock: PlaybackClock::Song { step },
    }
}

#[test]
fn five_step_and_sixty_four_step_sources_keep_independent_song_coordinates() {
    let project = Project::demo();
    let flags = LiveFlags::default();
    let before = project.clone();
    let motif = pattern_playback(&project, &flags, request(1, 66.25)).unwrap();
    assert_eq!(motif.period, 5);
    assert_eq!(motif.markers.len(), 1);
    assert_eq!(motif.markers[0].position, 1.25);
    assert_eq!(motif.markers[0].source_time, 66.25);
    assert_eq!(motif.markers[0].cycle, 13);
    assert_eq!(motif.markers[0].placement, Some(2));
    let harmony = pattern_playback(&project, &flags, request(2, 66.25)).unwrap();
    assert_eq!(harmony.period, 64);
    assert_eq!(harmony.markers.len(), 2);
    assert!(harmony.markers.iter().all(|m| m.position == 2.25));
    let derived = pattern_playback(&project, &flags, request(4, 66.25)).unwrap();
    assert_eq!(derived.period, 320);
    assert_eq!(derived.markers[0].position, 66.25);
    assert_eq!(project, before, "observing playback must not edit material");
}

#[test]
fn live_shift_moves_the_source_marker_and_releases_back_to_the_authored_clock() {
    let mut project = Project::demo();
    project.nodes.push(Node::named(
        10,
        "Delayed motif",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 1 },
            bypassed: false,
            main: 4,
            side: Vec::new(),
        },
    ));
    project.placement_mut(2).unwrap().node = 10;
    project.validate().unwrap();
    let mut performance = Performance::new(&project);
    let target = ParamRef::Node {
        node: 10,
        param: NodeParam::ShiftSteps,
    };
    let source = |perf: &Performance| {
        pattern_playback_live(
            perf.heard(),
            perf.heard_flags(),
            LiveProjection::at(perf, 66),
            request(1, 66.25),
        )
        .unwrap()
    };

    let authored = source(&performance);
    assert_eq!(authored.markers[0].source_time, 65.25);
    assert_eq!(authored.markers[0].position, 0.25);

    let shift = project.normalize_param_native(target, 4.0).unwrap();
    performance.set_live_value(target, Some(shift), "Delay four steps".into());
    let riding = source(&performance);
    assert_eq!(riding.markers.len(), 1);
    assert_eq!(riding.markers[0].placement, Some(2));
    assert_eq!(riding.markers[0].source_time, 62.25);
    assert_eq!(riding.markers[0].position, 2.25);
    assert_eq!(performance.heard(), &project);

    performance.set_live_value(target, None, "Release delay".into());
    assert_eq!(source(&performance), authored);
    assert_eq!(performance.heard(), &project);
}

#[test]
fn nested_sources_observe_restart_and_negative_offset_without_song_modulo_guessing() {
    let mut project = Project::demo();
    let flags = LiveFlags::default();
    project.nodes.push(Node::named(
        10,
        "Higher",
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 12 },
            bypassed: false,
            main: 4,
            side: Vec::new(),
        },
    ));
    let place = project.placement_mut(2).unwrap();
    place.node = 10;
    place.start_step = 80;
    place.length_steps = 176;
    place.phase = PhaseMode::Restart;
    place.offset_steps = -3;
    project.validate().unwrap();
    let motif = pattern_playback(&project, &flags, request(1, 80.5)).unwrap();
    assert_eq!(motif.markers[0].source_time, -2.5);
    assert_eq!(motif.markers[0].position, 2.5);
    assert_eq!(motif.markers[0].cycle, -1);
    let harmony = pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            preferred_placement: Some(2),
            ..request(2, 80.5)
        },
    )
    .unwrap();
    assert_eq!(harmony.markers[0].position, 61.5);
    assert!(harmony.markers[0].preferred);
    let derived = pattern_playback(&project, &flags, request(4, 80.5)).unwrap();
    assert_eq!(derived.markers[0].position, 317.5);
}

#[test]
fn shared_source_keeps_multiple_use_clocks_and_prioritizes_selected_active_placement() {
    let mut project = Project::demo();
    let mut flags = LiveFlags::default();
    let bass = project.placement_mut(3).unwrap();
    bass.phase = PhaseMode::Restart;
    bass.offset_steps = 7;
    let q = PlaybackRequest {
        preferred_placement: Some(3),
        ..request(2, 66.25)
    };
    let result = pattern_playback(&project, &flags, q).unwrap();
    assert_eq!(result.markers.len(), 2);
    assert_eq!(result.markers[0].placement, Some(3));
    assert_eq!(result.markers[0].position, 9.25);
    assert_eq!(result.markers[1].placement, Some(2));
    assert_eq!(result.markers[1].position, 2.25);
    flags.set_rack_muted(RackRef::Rack(4), true).unwrap();
    assert_eq!(
        pattern_playback(&project, &flags, q).unwrap(),
        result,
        "audio mute preserves musical clocks"
    );
    flags.set_lane_muted(2, true);
    let result = pattern_playback(&project, &flags, q).unwrap();
    assert_eq!(result.markers.len(), 1);
    assert_eq!(result.markers[0].placement, Some(2));
    assert!(!result.markers[0].preferred);
    flags.set_lane_solo(3, true);
    assert!(pattern_playback(&project, &flags, q)
        .unwrap()
        .markers
        .is_empty());
}

#[test]
fn placement_editor_uses_occurrence_time_and_identifies_local_replacements() {
    let mut project = Project::demo();
    let flags = LiveFlags::default();
    let place = project.placement_mut(2).unwrap();
    place.phase = PhaseMode::Restart;
    place.offset_steps = -11;
    place.exceptions.push(StepChange::rest(2));
    let q = PlaybackRequest {
        scope: PlaybackScope::Placement(2),
        ..request(9, 66.75)
    };
    let result = pattern_playback(&project, &flags, q).unwrap();
    assert_eq!(result.period, 192);
    assert_eq!(result.markers.len(), 1);
    assert_eq!(result.markers[0].position, 2.75);
    assert!(result.markers[0].local_exception);
    assert!(result.markers[0].preferred);
    let source = pattern_playback(&project, &flags, request(4, 66.75)).unwrap();
    assert_eq!(source.markers[0].position, 311.75);
    assert!(source.markers[0].local_exception);
    assert!(pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            scope: PlaybackScope::Placement(2),
            ..request(9, 40.0)
        }
    )
    .unwrap()
    .markers
    .is_empty());
}

#[test]
fn conditional_and_rest_positions_still_have_clocks_but_literal_editor_stays_five_steps() {
    let mut project = Project::demo();
    let flags = LiveFlags::default();
    let NodeBody::Notes { events, .. } = &mut project.node_mut(1).unwrap().body else {
        panic!()
    };
    for ev in events {
        ev.condition = StepCondition { turn: 3, every: 3 };
    }
    assert_eq!(project.node_period(1).unwrap(), 15);
    assert!(!project.resolve_placement(1, 6).unwrap().eligible);
    let result = pattern_playback(&project, &flags, request(1, 6.0)).unwrap();
    assert_eq!(result.period, 5);
    assert_eq!(result.markers[0].step, 1);
    assert_eq!(result.markers[0].cycle, 1);
    let NodeBody::Notes { events, .. } = &mut project.node_mut(1).unwrap().body else {
        panic!()
    };
    events.clear();
    assert_eq!(
        pattern_playback(&project, &flags, request(1, 6.0)).unwrap(),
        result
    );
}

#[test]
fn isolated_preview_maps_only_its_sources_and_never_fabricates_song_uses() {
    let project = Project::demo();
    let flags = LiveFlags::default();
    let clock = PlaybackClock::Audition {
        node: 4,
        step: 36.5,
        length: 37,
    };
    let result = pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            clock,
            ..request(1, 0.0)
        },
    )
    .unwrap();
    assert_eq!(result.markers.len(), 1);
    assert_eq!(result.markers[0].kind, PlaybackUse::Audition);
    assert_eq!(result.markers[0].position, 1.5);
    assert_eq!(result.markers[0].placement, None);
    assert_eq!(result.markers[0].lane, None);
    assert!(pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            clock,
            ..request(7, 0.0)
        }
    )
    .unwrap()
    .markers
    .is_empty());
    assert!(pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            scope: PlaybackScope::Placement(2),
            clock,
            ..request(9, 0.0)
        }
    )
    .unwrap()
    .markers
    .is_empty());
    let result = pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            clock: PlaybackClock::Audition {
                node: 4,
                step: 38.25,
                length: 37,
            },
            ..request(2, 0.0)
        },
    )
    .unwrap();
    assert_eq!(
        result.markers[0].position, 1.25,
        "preview length wraps before source clocks"
    );
}

#[test]
fn per_note_controls_follow_placement_time_while_global_sources_follow_song_time() {
    let mut project = Project::demo();
    let mut flags = LiveFlags::default();
    project.placement_mut(2).unwrap().phase = PhaseMode::Restart;
    project.placement_mut(2).unwrap().offset_steps = 3;
    project.nodes.push(Node::named(
        10,
        "Bass pan",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "pan".into(),
            },
            bypassed: false,
            main: 5,
            side: vec![8],
        },
    ));
    project.placement_mut(3).unwrap().node = 10;
    project.modulations.push(Modulation {
        id: 2,
        name: "Global pan".into(),
        target: ParamRef::Rack {
            rack: 1,
            param: RackParam::Pan,
        },
        node: 8,
    });
    project.validate().unwrap();
    let result = pattern_playback(&project, &flags, request(8, 66.25)).unwrap();
    assert_eq!(result.markers.len(), 3);
    let lead = result
        .markers
        .iter()
        .find(|m| m.placement == Some(2))
        .unwrap();
    assert_eq!(lead.kind, PlaybackUse::Placement);
    assert_eq!(lead.position, 5.25);
    let global = result
        .markers
        .iter()
        .find(|m| m.kind == PlaybackUse::Modulation)
        .unwrap();
    assert_eq!(global.position, 2.25);
    assert_eq!(global.modulation, Some(2));
    for lane in &project.lanes {
        flags.set_lane_muted(lane.id, true);
    }
    let result = pattern_playback(&project, &flags, request(8, 66.25)).unwrap();
    assert_eq!(
        result.markers.len(),
        1,
        "song-global control has no lane activation dependency"
    );
    assert_eq!(result.markers[0].kind, PlaybackUse::Modulation);
    let energy = pattern_playback(&project, &flags, request(7, 66.25)).unwrap();
    assert_eq!(energy.markers[0].position, 66.25);
    assert_eq!(
        project.modulations[0].target,
        ParamRef::Out {
            rack: RackRef::Rack(4),
            param: OutParam::Gain,
        }
    );
}

#[test]
fn placement_boundaries_are_half_open_and_song_loop_restarts_the_source_clock() {
    let project = Project::demo();
    let flags = LiveFlags::default();
    let before = pattern_playback(&project, &flags, request(1, 63.75)).unwrap();
    assert_eq!(before.markers[0].placement, Some(1));
    let after = pattern_playback(&project, &flags, request(1, 64.0)).unwrap();
    assert_eq!(after.markers.len(), 1);
    assert_eq!(after.markers[0].placement, Some(2));
    let wrapped = pattern_playback(&project, &flags, request(1, 256.0)).unwrap();
    assert_eq!(wrapped.markers[0].placement, Some(1));
    assert_eq!(wrapped.markers[0].position, 0.0);
}

#[test]
fn malformed_query_coordinates_and_scope_fail_without_guessing() {
    let project = Project::demo();
    let flags = LiveFlags::default();
    for time in [f64::NAN, f64::INFINITY, -1.0] {
        assert!(pattern_playback(&project, &flags, request(1, time)).is_err());
    }
    assert!(pattern_playback(&project, &flags, request(999, 0.0)).is_err());
    assert!(pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            scope: PlaybackScope::Placement(2),
            ..request(1, 80.0)
        }
    )
    .is_err());
    assert!(pattern_playback(
        &project,
        &flags,
        PlaybackRequest {
            clock: PlaybackClock::Audition {
                node: 4,
                step: 0.0,
                length: 0
            },
            ..request(1, 0.0)
        }
    )
    .is_err());
}

#[test]
fn past_end_never_wraps_arrangement_while_active_override_stays_visible() {
    let mut project = Project::demo();
    project.end = EndRule::Continue;
    let flags = LiveFlags::default();
    let seg = Segment::new(0, 0, None, EndRule::Continue);

    // Past a continuing end with no overrides: zero wrapped song markers!
    let past_only = pattern_playback_live(
        &project,
        &flags,
        LiveProjection {
            transport_step: 300,
            segment: Some(seg),
            active: &[],
            live_values: &[],
            audition: None,
        },
        PlaybackRequest {
            clock: PlaybackClock::PastEnd,
            ..request(1, 0.0)
        },
    )
    .unwrap();
    assert!(
        past_only.markers.is_empty(),
        "arrangement must never wrap past a continuing/stopping end"
    );

    // With an active override on lane 1 (node 9 consumes node 4 which consumes node 1),
    // the override marker stays visible past the continuing end!
    let active = [Override {
        lane: 1,
        entry: Launchable {
            node: 9,
            phase: PhaseMode::Song,
            offset_steps: 0,
        },
        anchor: 0,
    }];
    let with_override = pattern_playback_live(
        &project,
        &flags,
        LiveProjection {
            transport_step: 300,
            segment: Some(seg),
            active: &active,
            live_values: &[],
            audition: None,
        },
        PlaybackRequest {
            clock: PlaybackClock::PastEnd,
            ..request(1, 0.0)
        },
    )
    .unwrap();
    assert_eq!(with_override.markers.len(), 1);
    assert_eq!(with_override.markers[0].kind, PlaybackUse::Override);
    assert_eq!(with_override.markers[0].lane, Some(1));
    assert_eq!(with_override.markers[0].source_time, 300.0);
}

#[test]
fn source_pass_includes_a_concat_input_entering_between_steps() {
    use cadence_core::playback::SourcePass;
    let mut project = Project::demo();
    for (id, name) in [(10, "Pickup"), (11, "Answer")] {
        project.nodes.push(Node::named(
            id,
            name,
            NodeBody::Notes {
                length_steps: 3,
                events: Vec::new(),
            },
        ));
    }
    for (id, op, main, side) in [
        (12, TransformOp::Concat, 10, vec![11]),
        (13, TransformOp::TimeScale { num: 2, den: 1 }, 12, vec![]),
    ] {
        project.nodes.push(Node::named(
            id,
            format!("Phrase {id}"),
            NodeBody::Apply {
                op,
                main,
                side,
                bypassed: false,
            },
        ));
    }
    let placement = project.placement_mut(2).unwrap();
    placement.node = 13;
    placement.phase = PhaseMode::Restart;
    placement.offset_steps = 0;
    let start = placement.start_step as u32;
    let sheets = project.sheets();
    let played = project
        .lanes
        .iter()
        .find_map(|lane| sheets.at(lane.id, u64::from(start)).filter(|p| p.id() == 2))
        .unwrap();
    let pass = SourcePass::at(&project, played, 11, start + 2, &[]).unwrap();
    let mut onsets = Vec::new();
    for offset in [0.25, 0.75] {
        pass.project(u64::from(start + 1), offset, 0.5, |pos, gate| {
            onsets.push((pos, gate))
        });
    }
    assert_eq!(onsets, [(0.5, 1.0)]);
}

#[test]
fn transparent_stack_diamonds_share_one_source_reading() {
    let mut project = Project::demo();
    let mut source = 1;
    for id in 10..34 {
        project.nodes.push(Node::named(
            id,
            format!("Layer {id}"),
            NodeBody::Apply {
                op: TransformOp::Stack,
                main: source,
                side: vec![source],
                bypassed: false,
            },
        ));
        source = id;
    }
    project.placement_mut(2).unwrap().node = source;
    let playback = pattern_playback(&project, &LiveFlags::default(), request(1, 66.25)).unwrap();
    assert_eq!(playback.markers.len(), 1);
    assert_eq!(playback.markers[0].position, 1.25);
}
