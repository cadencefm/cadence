use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::{
    arrangement_view::{
        adjacent_event, arrangement_notes, event_at, event_by_key, inspect_event,
        ArrangementRequest, EventCursor, EventKey, MAX_VISIBLE_NOTES, MAX_VISIBLE_STEPS,
    },
    material::{
        Lane, Launchable, LiveFlags, Node, NodeBody, NodeValue, PhaseMode, Placement, Project,
        TransformOp, ValuePoint, ValueUnit, VoiceSlots,
    },
    mixer::{Rack, RackRef},
    music::{ChordTone, NoteEvent, Pitch, StepChange, StepCondition},
    params::ValueMode,
    rack::RackPatch,
};

fn note(step: u32, degree: i16, gate: f32) -> NoteEvent {
    NoteEvent::degree(step, degree + 1)
        .with_velocity(Velocity::new(0.8).unwrap())
        .with_gate(NoteGate::new(gate).unwrap())
}

fn fixture() -> Project {
    let mut project = Project::empty();
    project.bars = cadence_core::domain::BarCount::new(8).unwrap();
    project.nodes = vec![
        Node::named(
            1,
            "Motif",
            NodeBody::Notes {
                length_steps: 5,
                events: [0, 2, 4, 7, 6]
                    .into_iter()
                    .enumerate()
                    .map(|(step, d)| note(step as u32, d, 3.5))
                    .collect(),
            },
        ),
        Node::named(
            2,
            "Harmony",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 64,
                mode: ValueMode::Hold,
                points: [(0, 0.), (24, -2.), (32, 2.), (56, -1.)]
                    .into_iter()
                    .map(|(step, value)| ValuePoint { step, value })
                    .collect(),
            },
        ),
        Node::named(
            3,
            "Moving",
            NodeBody::Apply {
                op: TransformOp::Follow,
                bypassed: false,
                main: 1,
                side: vec![2],
            },
        ),
        Node::named(
            4,
            "Higher",
            NodeBody::Apply {
                op: TransformOp::Transpose { semitones: 12 },
                bypassed: false,
                main: 3,
                side: Vec::new(),
            },
        ),
    ];
    for (rack_id, lane_id, placement_id, node_id) in [(21, 23, 24, 4), (31, 33, 34, 1)] {
        project.racks.push(Rack::voice(
            rack_id,
            format!("Synth{rack_id}"),
            RackPatch::default_synth(),
        ));
        let mut lane = Lane::new(lane_id, format!("Lane{lane_id}"), rack_id);
        lane.launch.push(Launchable::new(node_id));
        lane.placements
            .push(Placement::new(placement_id, node_id, 0, 128));
        project.lanes.push(lane);
    }
    project.lanes[0].voice = VoiceSlots {
        transpose: Some(-3),
        dynamics: Some(0.5),
        feel: None,
    };
    let placement = &mut project.lanes[0].placements[0];
    placement.start_step = 16;
    placement.length_steps = 48;
    placement.phase = PhaseMode::Restart;
    placement.offset_steps = -3;
    project
}

fn request(start_step: u32, step_count: usize, lane: Option<u64>) -> ArrangementRequest {
    ArrangementRequest {
        start_step,
        step_count,
        lane,
    }
}

#[test]
fn viewport_notes_match_compiler_with_independent_clocks_and_voice_transforms() {
    let project = fixture();
    let flags = LiveFlags::default();
    let before = project.clone();
    let compiled = project.compile().unwrap();
    let projected = arrangement_notes(&project, &compiled, &flags, request(40, 16, None)).unwrap();
    assert_eq!(
        project, before,
        "viewing cannot rewrite or freeze the source graph"
    );
    let event = projected
        .notes
        .iter()
        .find(|n| n.lane == 23 && n.key.song_step == 43)
        .unwrap();
    // Restart local 27 - offset 3 = 24; Motif[4]=6; Harmony[24]=-2;
    // scale degree 4 at D4 is A4, then source +12 and lane voice -3 give F#5.
    assert_eq!(
        (
            event.pattern_time,
            event.source_step,
            event.local_step,
            event.midi
        ),
        (24, 24, 27, 78)
    );
    assert_eq!(event.velocity, 0.4);
    for event in projected.notes {
        let sample = project
            .resolve_placement(event.key.placement, event.local_step)
            .unwrap();
        assert!(sample.eligible);
        let ev = &sample.events[usize::from(event.key.sub_step)];
        assert_eq!(event.midi, project.midi_of(ev.pitch));
        assert_eq!(event.velocity, ev.velocity.as_f32());
        assert_eq!(event.gate, ev.gate.as_f32());
    }
    let source_event = event_by_key(
        &project,
        &compiled,
        &flags,
        EventKey {
            placement: 24,
            song_step: 16,
            sub_step: 0,
            tone: 0,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(source_event.pattern_time, -3);
    assert_eq!(source_event.source_step, 317);
    let inspection = inspect_event(&project, &compiled, &flags, source_event.key).unwrap();
    assert_eq!(
        inspection
            .sources
            .iter()
            .find(|s| s.node == 1)
            .unwrap()
            .step,
        2
    );
    assert_eq!(
        inspection
            .sources
            .iter()
            .find(|s| s.node == 2)
            .unwrap()
            .step,
        61
    );
}

#[test]
fn incoming_chord_gates_keep_true_onset_and_independent_voice_lengths() {
    let mut project = fixture();
    let flags = LiveFlags::default();
    let NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
        panic!()
    };
    *events = vec![note(0, 0, 1.0)
        .with_chord(vec![
            ChordTone {
                pitch: Pitch::degree(3),
                velocity: Velocity::new(0.6).unwrap(),
                gate: NoteGate::new(7.5).unwrap(),
            },
            ChordTone {
                pitch: Pitch::degree(5),
                velocity: Velocity::new(0.3).unwrap(),
                gate: NoteGate::new(16.0).unwrap(),
            },
        ])
        .unwrap()];
    project.lanes[1].placements[0].length_steps = 16;
    let compiled = project.compile().unwrap();
    let page = arrangement_notes(&project, &compiled, &flags, request(16, 16, Some(33))).unwrap();
    assert!(page.notes.iter().all(|n| n.key.song_step < 16));
    assert!(page.notes.iter().all(|n| n.key.tone > 0));
    let incoming = page
        .notes
        .iter()
        .find(|n| n.key.song_step == 15 && n.key.tone == 2)
        .unwrap();
    assert_eq!((incoming.gate, incoming.end_step()), (16.0, 31.0));
    assert!(page
        .notes
        .iter()
        .any(|n| n.key.song_step == 5 && n.key.tone == 2));
    assert!(
        !page.notes.iter().any(|n| n.key.song_step == 0),
        "gate ending at 16 does not overlap page 16"
    );
    let at = event_at(&project, &compiled, &flags, 33, 17, Some(incoming.midi))
        .unwrap()
        .unwrap();
    assert_eq!(
        at.key, incoming.key,
        "tail selects its actual owning placement and onset"
    );
    let first = arrangement_notes(&project, &compiled, &flags, request(0, 1, Some(33))).unwrap();
    assert!(
        first.notes.iter().all(|n| n.key.song_step == 0),
        "do not invent prior-loop tails"
    );
}

#[test]
fn local_override_replaces_one_occurrence_and_inspection_marks_displaced_sources() {
    let mut project = fixture();
    let flags = LiveFlags::default();
    project.nodes.push(Node::named(
        5,
        "Pan",
        NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            period: 16,
            seed: 17,
            min: 0.2,
            max: 0.8,
        },
    ));
    project.nodes.push(Node::named(
        6,
        "Panned Higher",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "pan".into(),
            },
            bypassed: false,
            main: 4,
            side: vec![5],
        },
    ));
    project.lanes[0].placements[0].node = 6;
    project.lanes[0].placements[0]
        .exceptions
        .push(StepChange::events(
            27,
            vec![note(27, 0, 12.0)
                .with_chord(vec![ChordTone {
                    pitch: Pitch::degree(8),
                    velocity: Velocity::new(0.9).unwrap(),
                    gate: NoteGate::new(9.0).unwrap(),
                }])
                .unwrap()],
        ));
    let compiled = project.compile().unwrap();
    let key = EventKey {
        placement: 24,
        song_step: 43,
        sub_step: 0,
        tone: 1,
    };
    let inspection = inspect_event(&project, &compiled, &flags, key).unwrap();
    assert!(inspection.note.local_exception);
    assert_eq!(
        (
            inspection.note.midi,
            inspection.note.velocity,
            inspection.note.gate
        ),
        (71, 0.45, 9.0)
    );
    // Placement exceptions replace the entire node chain at that step, so every traced
    // upstream node (including the Control stage and its side curve) is marked displaced.
    assert!(inspection.sources.iter().all(|s| s.displaced));
    let pan = inspection.sources.iter().find(|s| s.node == 5).unwrap();
    assert_eq!(pan.role, "Control pan");
    assert_eq!((pan.time, pan.step), (24, 8));
    assert_eq!(pan.value, project.evaluate_node(5, 24).unwrap());

    // An adjacent non-exception step is not displaced and traces the active Control curve.
    let regular = inspect_event(
        &project,
        &compiled,
        &flags,
        EventKey {
            placement: 24,
            song_step: 42,
            sub_step: 0,
            tone: 0,
        },
    )
    .unwrap();
    assert!(!regular.note.local_exception);
    assert!(regular.sources.iter().all(|s| !s.displaced));
    let regular_pan = regular.sources.iter().find(|s| s.node == 5).unwrap();
    assert_eq!(regular_pan.role, "Control pan");
    assert_eq!((regular_pan.time, regular_pan.step), (23, 7));
}

#[test]
fn conditions_masks_and_lane_activation_match_the_finite_scheduled_song() {
    let mut project = fixture();
    let mut flags = LiveFlags::default();
    let NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
        panic!()
    };
    events[0].condition = StepCondition::new(2, 2).unwrap();
    project.nodes.push(Node::named(
        5,
        "Mask",
        NodeBody::Rhythm {
            steps: vec![true, false],
        },
    ));
    project.nodes.push(Node::named(
        6,
        "Gated",
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 1,
            side: vec![5],
        },
    ));
    project.lanes[1].placements[0].node = 6;
    let compiled = project.compile().unwrap();
    let events = arrangement_notes(&project, &compiled, &flags, request(0, 16, Some(33))).unwrap();
    assert!(!events.notes.iter().any(|n| n.key.song_step == 0));
    assert!(events.notes.iter().all(|n| n.key.song_step % 2 == 0));
    assert!(event_by_key(
        &project,
        &compiled,
        &flags,
        EventKey {
            placement: 34,
            song_step: 5,
            sub_step: 0,
            tone: 0
        }
    )
    .unwrap()
    .is_none());
    flags
        .set_rack_muted(RackRef::Rack(project.racks[1].id), true)
        .unwrap();
    let muted = project.compile_with_flags(&flags).unwrap();
    let muted_events =
        arrangement_notes(&project, &muted, &flags, request(0, 16, Some(33))).unwrap();
    assert_eq!(events.notes.len(), muted_events.notes.len());
    assert!(muted_events.notes.iter().all(|n| n.rack_muted));
    for (before, after) in events.notes.iter().zip(&muted_events.notes) {
        assert_eq!(before.key, after.key);
    }
    flags.set_lane_muted(project.lanes[1].id, true);
    let compiled = project.compile_with_flags(&flags).unwrap();
    let projection =
        arrangement_notes(&project, &compiled, &flags, request(0, 16, Some(33))).unwrap();
    assert!(projection.notes.is_empty());
    assert!(!projection.lanes[0].enabled);
    flags.set_lane_muted(project.lanes[1].id, false);
    flags.set_lane_solo(project.lanes[0].id, true);
    let projection = arrangement_notes(
        &project,
        &project.compile_with_flags(&flags).unwrap(),
        &flags,
        request(0, 16, Some(33)),
    )
    .unwrap();
    assert!(projection.notes.is_empty());
    assert!(!projection.lanes[0].enabled);
}

#[test]
fn event_navigation_reaches_individual_chord_voices_across_silent_gaps() {
    let mut project = fixture();
    let flags = LiveFlags::default();
    let NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
        panic!()
    };
    *events = vec![note(0, 0, 1.0)
        .with_chord(vec![ChordTone {
            pitch: Pitch::degree(5),
            velocity: Velocity::new(0.7).unwrap(),
            gate: NoteGate::new(1.0).unwrap(),
        }])
        .unwrap()];
    let compiled = project.compile().unwrap();
    let cursor = |song_step, tone| EventCursor {
        lane: 33,
        song_step,
        sub_step: None,
        tone,
    };
    let first = adjacent_event(&project, &compiled, &flags, cursor(0, None), true)
        .unwrap()
        .unwrap();
    assert_eq!((first.key.song_step, first.key.tone), (0, 0));
    let chord = adjacent_event(&project, &compiled, &flags, cursor(0, Some(0)), true)
        .unwrap()
        .unwrap();
    assert_eq!((chord.key.song_step, chord.key.tone), (0, 1));
    let next = adjacent_event(&project, &compiled, &flags, cursor(0, Some(1)), true)
        .unwrap()
        .unwrap();
    assert_eq!((next.key.song_step, next.key.tone), (5, 0));
    let previous = adjacent_event(&project, &compiled, &flags, cursor(5, Some(0)), false)
        .unwrap()
        .unwrap();
    assert_eq!(previous.key, chord.key);
    let prior = adjacent_event(&project, &compiled, &flags, cursor(4, None), false)
        .unwrap()
        .unwrap();
    assert_eq!(prior.key, chord.key);
    assert!(
        adjacent_event(&project, &compiled, &flags, cursor(0, Some(0)), false)
            .unwrap()
            .is_none()
    );
    assert!(event_by_key(
        &project,
        &compiled,
        &flags,
        EventKey {
            tone: 2,
            ..chord.key
        }
    )
    .unwrap()
    .is_none());
    assert!(event_at(&project, &compiled, &flags, 33, 3, None)
        .unwrap()
        .is_none());
}

#[test]
fn shared_source_dags_are_traced_as_bounded_references() {
    let mut project = fixture();
    let flags = LiveFlags::default();
    project.nodes.push(Node::named(
        5,
        "Shared mask",
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 1,
            side: vec![1],
        },
    ));
    project.lanes[1].placements[0].node = 5;
    let compiled = project.compile().unwrap();
    let inspection = inspect_event(
        &project,
        &compiled,
        &flags,
        EventKey {
            placement: 34,
            song_step: 5,
            sub_step: 0,
            tone: 0,
        },
    )
    .unwrap();
    assert_eq!(inspection.sources.len(), 3);
    assert_eq!(
        inspection
            .sources
            .iter()
            .filter(|s| s.reference_only)
            .count(),
        1
    );
    assert_eq!(inspection.sources[1].role, "Notes");
    assert_eq!(inspection.sources[2].role, "Mask");
    assert_eq!(inspection.sources[1].value, inspection.sources[2].value);
    assert!(matches!(inspection.sources[0].value, NodeValue::Notes(_)));
}

#[test]
fn dense_supported_view_and_invalid_requests_are_bounded_without_silent_truncation() {
    let mut project = fixture();
    let flags = LiveFlags::default();
    project.bars = cadence_core::domain::BarCount::new(32).unwrap();
    project.lanes.clear();
    project.racks.clear();
    let dense = note(0, 0, 16.0)
        .with_chord(
            (1..=5)
                .map(|i| ChordTone {
                    pitch: Pitch::degree(i + 1),
                    velocity: Velocity::new(0.5).unwrap(),
                    gate: NoteGate::new(16.0).unwrap(),
                })
                .collect(),
        )
        .unwrap();
    project.nodes = vec![Node::named(
        1,
        "Dense",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![dense],
        },
    )];
    for i in 0..16 {
        let id = 10 + i * 5;
        project.racks.push(Rack::voice(
            id + 1,
            format!("Synth{i}"),
            RackPatch::default_synth(),
        ));
        let mut lane = Lane::new(id + 3, format!("Lane{i}"), id + 1);
        lane.launch.push(Launchable::new(1));
        lane.placements.push(Placement::new(id + 4, 1, 0, 512));
        project.lanes.push(lane);
    }
    let compiled = project.compile().unwrap();
    let projection = arrangement_notes(
        &project,
        &compiled,
        &flags,
        request(128, MAX_VISIBLE_STEPS, None),
    )
    .unwrap();
    assert_eq!(projection.step_count, 512 - 128);
    assert_eq!(
        projection.notes.len(),
        16 * (projection.step_count + 15) * 6
    );
    assert!(projection.notes.len() < MAX_VISIBLE_NOTES);
    const {
        assert!(MAX_VISIBLE_STEPS >= 2048);
        assert!(MAX_VISIBLE_NOTES >= 250_000);
    }
    assert!(arrangement_notes(&project, &compiled, &flags, request(0, 0, None)).is_err());
    assert!(arrangement_notes(
        &project,
        &compiled,
        &flags,
        request(0, MAX_VISIBLE_STEPS + 1, None)
    )
    .is_err());
    assert!(arrangement_notes(&project, &compiled, &flags, request(512, 1, None)).is_err());
    assert!(arrangement_notes(&project, &compiled, &flags, request(0, 1, Some(999))).is_err());
    let end = arrangement_notes(&project, &compiled, &flags, request(510, 16, None)).unwrap();
    assert_eq!(end.step_count, 2);
    let mut stale = project.clone();
    stale.bars = cadence_core::domain::BarCount::new(31).unwrap();
    assert!(arrangement_notes(&stale, &compiled, &flags, request(0, 1, None)).is_err());
    let mut stale = project.clone();
    stale.lanes[0].placements[0].offset_steps = 1;
    assert!(event_by_key(
        &stale,
        &compiled,
        &flags,
        EventKey {
            placement: 14,
            song_step: 0,
            sub_step: 0,
            tone: 0
        }
    )
    .is_err());
}

#[test]
fn sub_step_offsets_and_wide_zoom_windows_preserve_every_note() {
    let mut project = fixture();
    project.bars = cadence_core::domain::BarCount::new(64).unwrap(); // 1024 steps
    project.nodes.push(Node::named(
        10,
        "Substep Triplets",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                NoteEvent::midi(0, 60).with_offset(0.0).unwrap(),
                NoteEvent::midi(0, 64).with_offset(1.0 / 3.0).unwrap(),
                NoteEvent::midi(0, 67).with_offset(2.0 / 3.0).unwrap(),
                NoteEvent::midi(1, 62),
                NoteEvent::midi(2, 65).with_offset(0.0).unwrap(),
                NoteEvent::midi(2, 69).with_offset(0.5).unwrap(),
            ],
        },
    ));
    project.nodes.push(Node::named(
        11,
        "Ratchet 3x",
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 3 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    project.nodes.push(Node::named(
        12,
        "Swung Motif",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.35 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    project.lanes[0].voice = VoiceSlots::default();
    project.lanes[0].placements = vec![Placement::new(24, 10, 0, 1024)];
    project.lanes[1].placements = vec![Placement::new(34, 11, 0, 1024)];

    let flags = LiveFlags::default();
    let compiled = project.compile().unwrap();
    // Request the full 64-bar (1024-step) window in one shot without error or truncation.
    let wide = arrangement_notes(&project, &compiled, &flags, request(0, 1024, None)).unwrap();
    assert_eq!(wide.step_count, 1024);

    // Step 0 triplets produce 3 distinct pitches at 3 distinct sub-step offsets.
    let step0_triplets: Vec<_> = wide
        .notes
        .iter()
        .filter(|n| n.lane == 23 && n.key.song_step == 0)
        .collect();
    assert_eq!(step0_triplets.len(), 3, "expected 3 sub-step notes");
    assert_eq!(
        step0_triplets.iter().map(|n| n.midi).collect::<Vec<_>>(),
        vec![60, 64, 67]
    );
    assert!(step0_triplets[0].offset < 0.01);
    assert!((step0_triplets[1].offset - 1.0 / 3.0).abs() < 0.02);
    assert!((step0_triplets[2].offset - 2.0 / 3.0).abs() < 0.02);
    assert!(step0_triplets[2].start_step() > step0_triplets[1].start_step());
    assert!(step0_triplets[1].start_step() > step0_triplets[0].start_step());

    // Step 0 of Ratchet 3x produces 3 distinct offsets on lane 33.
    let step0_ratchet: Vec<_> = wide
        .notes
        .iter()
        .filter(|n| n.lane == 33 && n.key.song_step == 0)
        .collect();
    assert_eq!(step0_ratchet.len(), 3, "expected 3 sub-step ratchet hits");
    assert!(step0_ratchet[0].offset < 0.01);
    assert!((step0_ratchet[1].offset - 1.0 / 3.0).abs() < 0.02);
    assert!((step0_ratchet[2].offset - 2.0 / 3.0).abs() < 0.02);

    // Verify Swing preserves fractional offset on odd 16th steps.
    project.lanes[1].placements[0].node = 12;
    let swung_compiled = project.compile().unwrap();
    let swung =
        arrangement_notes(&project, &swung_compiled, &flags, request(0, 8, Some(33))).unwrap();
    let odd_hit = swung.notes.iter().find(|n| n.key.song_step == 1).unwrap();
    assert!(
        (odd_hit.offset - 0.35).abs() < 0.01,
        "expected swung odd step offset ~0.35, got {}",
        odd_hit.offset
    );
}

#[test]
fn substep_event_keys_navigation_and_temporal_source_inspection() {
    let mut project = fixture();
    let flags = LiveFlags::default();
    project.nodes.push(Node::named(
        10,
        "Substep Triplets",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                NoteEvent::midi(0, 60).with_offset(0.0).unwrap(),
                NoteEvent::midi(0, 64).with_offset(1.0 / 3.0).unwrap(),
                NoteEvent::midi(0, 67).with_offset(2.0 / 3.0).unwrap(),
                NoteEvent::midi(1, 62),
            ],
        },
    ));
    project.nodes.push(Node::named(
        11,
        "Shifted Motif",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 2 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    project.nodes.push(Node::named(
        12,
        "Reversed Motif",
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    project.lanes[0].voice = VoiceSlots::default();
    project.lanes[0].placements = vec![Placement::new(24, 10, 0, 16)];
    project.lanes[1].placements = vec![Placement::new(34, 11, 0, 16)];

    let compiled = project.compile().unwrap();
    let page = arrangement_notes(&project, &compiled, &flags, request(0, 4, Some(23))).unwrap();
    let step0: Vec<_> = page.notes.iter().filter(|n| n.key.song_step == 0).collect();
    assert_eq!(step0.len(), 3);
    assert_eq!(
        step0.iter().map(|n| n.key.sub_step).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(
        step0.iter().map(|n| n.midi).collect::<Vec<_>>(),
        vec![60, 64, 67]
    );

    // event_by_key disambiguates every sub-step on the same song step and rejects out-of-range sub_step.
    for (sub_step, expected_midi) in [(0, 60), (1, 64), (2, 67)] {
        let resolved = event_by_key(
            &project,
            &compiled,
            &flags,
            EventKey {
                placement: 24,
                song_step: 0,
                sub_step,
                tone: 0,
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(resolved.key.sub_step, sub_step);
        assert_eq!(resolved.midi, expected_midi);
    }
    assert!(event_by_key(
        &project,
        &compiled,
        &flags,
        EventKey {
            placement: 24,
            song_step: 0,
            sub_step: 3,
            tone: 0,
        },
    )
    .unwrap()
    .is_none());

    // adjacent_event navigates forward and backward across every sub-step on step 0 and into step 1.
    let cursor = |song_step, sub_step, tone| EventCursor {
        lane: 23,
        song_step,
        sub_step: Some(sub_step),
        tone: Some(tone),
    };
    let n1 = adjacent_event(&project, &compiled, &flags, cursor(0, 0, 0), true)
        .unwrap()
        .unwrap();
    assert_eq!((n1.key.song_step, n1.key.sub_step, n1.midi), (0, 1, 64));
    let n2 = adjacent_event(&project, &compiled, &flags, cursor(0, 1, 0), true)
        .unwrap()
        .unwrap();
    assert_eq!((n2.key.song_step, n2.key.sub_step, n2.midi), (0, 2, 67));
    let n3 = adjacent_event(&project, &compiled, &flags, cursor(0, 2, 0), true)
        .unwrap()
        .unwrap();
    assert_eq!((n3.key.song_step, n3.key.sub_step, n3.midi), (1, 0, 62));

    let p2 = adjacent_event(&project, &compiled, &flags, cursor(1, 0, 0), false)
        .unwrap()
        .unwrap();
    assert_eq!((p2.key.song_step, p2.key.sub_step, p2.midi), (0, 2, 67));
    let p1 = adjacent_event(&project, &compiled, &flags, cursor(0, 2, 0), false)
        .unwrap()
        .unwrap();
    assert_eq!((p1.key.song_step, p1.key.sub_step, p1.midi), (0, 1, 64));
    let p0 = adjacent_event(&project, &compiled, &flags, cursor(0, 1, 0), false)
        .unwrap()
        .unwrap();
    assert_eq!((p0.key.song_step, p0.key.sub_step, p0.midi), (0, 0, 60));

    // inspect_event traces exact transformed child time and step through Shift (+2).
    let shift_insp = inspect_event(
        &project,
        &compiled,
        &flags,
        EventKey {
            placement: 34,
            song_step: 1,
            sub_step: 0,
            tone: 0,
        },
    )
    .unwrap();
    let shift_src = shift_insp.sources.iter().find(|s| s.node == 1).unwrap();
    assert_eq!(
        (shift_src.time, shift_src.step),
        (-1, 4),
        "Shift(steps=2) at t=1 must sample source Motif (period 5) at t=-1 (step 4)"
    );

    // inspect_event traces exact transformed child time and step through Reverse (period 5).
    project.lanes[1].placements[0].node = 12;
    let rev_compiled = project.compile().unwrap();
    let rev_insp = inspect_event(
        &project,
        &rev_compiled,
        &flags,
        EventKey {
            placement: 34,
            song_step: 1,
            sub_step: 0,
            tone: 0,
        },
    )
    .unwrap();
    let rev_src = rev_insp.sources.iter().find(|s| s.node == 1).unwrap();
    assert_eq!(
        (rev_src.time, rev_src.step),
        (3, 3),
        "Reverse on Motif (period 5) at t=1 must sample source Motif at step 3 (P - 1 - 1)"
    );
}
