use cadence_core::{
    material::{
        Edit, InstrumentInstance, Lane, LiveFlags, Modulation, Node, NodeBody, NodeType, NodeValue,
        PhaseMode, Placement, Project, TransformOp, ValuePoint, ValueUnit, VoiceSlots,
    },
    mixer::{Channel, ChannelKind, ChannelParam, ChannelRef, CompiledMixerTarget},
    music::{NoteEvent, StepCondition},
    params::{InstrumentParam, ParamAddress, ValueMode},
    rack::{ModuleParam, RackPatch},
};

fn note(step: u32, degree: i16) -> NoteEvent {
    NoteEvent::degree(step, degree)
        .with_velocity(0.8)
        .with_gate(0.75)
}

#[test]
fn empty_workspace_has_a_real_horizon_and_no_phony_instruments() {
    let mut p = Project::empty();
    p.bars = 256;
    let prepared = p.compile().unwrap();
    assert!(prepared.instruments.is_empty());
    assert_eq!(prepared.bars(), 256);
    assert!(prepared.instruments.is_empty() && prepared.required_instrument_ids.is_empty());
    let reopened: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(reopened, p);
    assert_eq!(reopened.compile().unwrap(), prepared);
}

#[test]
fn independent_clocks_and_explicit_placement_phase_survive_moves() {
    let mut p = Project::demo();
    assert_eq!(p.node_period(4).unwrap(), 320);
    assert_eq!(p.node_type(4).unwrap(), NodeType::Notes);
    let compiled = p.compile().unwrap();
    let lead = compiled.instrument_index(1).unwrap();
    for at in 64..256 {
        let NodeValue::Notes(source) = p.evaluate_node(4, at as i64).unwrap() else {
            panic!()
        };
        let actual = compiled.event_for(lead, at).unwrap();
        assert_eq!(actual.midi, p.midi_of(source[0].pitch));
        assert_eq!(actual.lane_id, Some(1));
    }
    let song = p.resolve_placement(2, 0).unwrap().events[0].clone();
    p.placement_mut(2).unwrap().phase = PhaseMode::Restart;
    let restart = p.resolve_placement(2, 0).unwrap().events[0].clone();
    assert_ne!(song.pitch, restart.pitch);
    p.placement_mut(2).unwrap().start_step = 80;
    p.placement_mut(2).unwrap().length_steps = 176;
    assert_eq!(p.resolve_placement(2, 0).unwrap().events[0], restart);
    p.placement_mut(2).unwrap().offset_steps = -1;
    let shifted = p.resolve_placement(2, 0).unwrap();
    assert_eq!(shifted.pattern_time, -1);
    assert_eq!(shifted.events, p.preview_notes(9, -1, 1).unwrap()[0]);
}

#[test]
fn shared_harmony_updates_two_instruments_without_rewriting_their_bindings() {
    let mut p = Project::demo();
    p.apply(Edit::SetException {
        placement: 2,
        step: 191,
        events: Some(vec![note(191, 1)]),
    })
    .unwrap();
    let before = p.compile().unwrap();
    let lanes = p.lanes.clone();
    let instruments = p.instruments.clone();
    let values = if let NodeBody::Values { points, .. } = &p.node(2).unwrap().body {
        points.clone()
    } else {
        panic!()
    };
    let edits: Vec<_> = values
        .into_iter()
        .map(|v| Edit::SetValue {
            node: 2,
            step: v.step,
            value: Some(v.value + 1.0),
        })
        .collect();
    let after = p.apply_transaction(&edits).unwrap();
    assert_eq!(p.lanes, lanes);
    assert_eq!(p.instruments, instruments);
    for id in [1, 2] {
        let index = after.instrument_index(id).unwrap();
        assert_ne!(
            after.event_for(index, 66).unwrap().midi,
            before.event_for(index, 66).unwrap().midi
        );
    }
    let lead = after.instrument_index(1).unwrap();
    assert_eq!(after.event_for(lead, 255).unwrap().midi, 62);
    assert_eq!(before.event_for(lead, 255).unwrap().midi, 62);
    assert!(matches!(
        &p.node(4).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: 1,
            side,
        } if side == &[2]
    ));
}

#[test]
fn local_exception_addresses_one_occurrence_of_a_short_source() {
    let mut p = Project::demo();
    let compiled = p
        .apply(Edit::SetException {
            placement: 1,
            step: 5,
            events: Some(Vec::new()),
        })
        .unwrap();
    let track = compiled.instrument_index(1).unwrap();
    assert!(compiled.event_for(track, 0).is_some());
    assert!(compiled.event_for(track, 5).is_none());
    assert!(compiled.event_for(track, 10).is_some());
    assert!(p.evaluate_node(1, 5).unwrap().active());
    let restored = p
        .apply(Edit::SetException {
            placement: 1,
            step: 5,
            events: None,
        })
        .unwrap();
    assert!(restored.event_for(track, 5).is_some());
}

#[test]
fn fork_retains_references_and_freeze_captures_an_independent_range() {
    let mut p = Project::demo();
    p.apply_transaction(&[
        Edit::ForkNode {
            source: 4,
            id: 10,
            name: Some("Alternate operation".into()),
        },
        Edit::FreezeNode {
            source: 4,
            id: 11,
            name: Some("Frozen passage".into()),
            start: 64,
            length: 64,
        },
    ])
    .unwrap();
    assert_eq!(p.dependencies(10).unwrap(), vec![1, 2]);
    assert!(p.dependencies(11).unwrap().is_empty());
    let frozen = p.preview_notes(11, 0, 64).unwrap();
    // Freeze normalizes stored `step` fields to `0..length`; compare pitch/offset/vel/gate.
    let source_slice = p.preview_notes(4, 64, 64).unwrap();
    assert_eq!(frozen.len(), source_slice.len());
    for (a, b) in frozen.iter().zip(&source_slice) {
        assert_eq!(a.len(), b.len());
        for (ea, eb) in a.iter().zip(b) {
            assert_eq!(
                (ea.pitch, ea.offset, ea.velocity, ea.gate),
                (eb.pitch, eb.offset, eb.velocity, eb.gate)
            );
        }
    }
    p.apply(Edit::SetValue {
        node: 2,
        step: 0,
        value: Some(3.0),
    })
    .unwrap();
    assert_ne!(
        p.preview_notes(10, 64, 1).unwrap()[0][0].pitch,
        frozen[0][0].pitch
    );
    assert_eq!(p.preview_notes(11, 0, 64).unwrap(), frozen);
}

#[test]
fn invalid_dependencies_and_transactions_leave_the_source_document_unchanged() {
    let mut p = Project::demo();
    let before = p.clone();
    for edit in [
        Edit::PutNode {
            node: Node::named(
                4,
                "Moving lead",
                NodeBody::Apply {
                    op: TransformOp::Mask,
                    bypassed: false,
                    main: 4,
                    side: vec![3],
                },
            ),
        },
        Edit::PutNode {
            node: Node::named(
                4,
                "Moving lead",
                NodeBody::Apply {
                    op: TransformOp::Follow,
                    bypassed: false,
                    main: 1,
                    side: vec![8],
                },
            ),
        },
        Edit::RemoveNode { id: 2 },
        Edit::RemoveInstrument { id: 1 },
        Edit::RemoveChannel { id: 1 },
        Edit::SetValue {
            node: 2,
            step: 0,
            value: Some(0.5),
        },
    ] {
        assert!(p.apply(edit).is_err());
        assert_eq!(p, before);
    }
    assert!(p
        .apply_transaction(&[
            Edit::RenameProject {
                title: "Partial mutation".into()
            },
            Edit::RemoveNode { id: 1 }
        ])
        .is_err());
    assert_eq!(p, before);
}

#[test]
fn lanes_sharing_an_instrument_all_reach_it_in_lane_order() {
    let mut p = Project::demo();
    let shared = p.lanes[0].instrument;
    let events = |score: &cadence_core::score::ScoreWindow| {
        let instrument = score.instrument_index(shared).unwrap();
        (80..96_u64)
            .flat_map(|step| score.step_events(step).to_vec())
            .filter(|event| usize::from(event.inst_idx) == instrument)
            .count()
    };
    let alone = events(&p.compile().unwrap());
    assert!(alone > 0, "the demo plays lane 1 across steps 80..96");

    // A second lane targeting the same instrument places the same node over the same bar.
    let mut lane = Lane::new(4, "Layer", shared);
    lane.placements.push(Placement::new(5, 9, 80, 16));
    p.apply(Edit::PutLane { lane }).unwrap();
    let layered = p.compile().unwrap();
    assert_eq!(events(&layered), alone * 2);

    // At each instant the instrument hears the lanes in lane order.
    let order: Vec<_> = p.lanes.iter().map(|l| l.id).collect();
    let instrument = layered.instrument_index(shared).unwrap();
    for step in 80..96_u64 {
        let heard: Vec<_> = layered
            .step_events(step)
            .iter()
            .filter(|event| usize::from(event.inst_idx) == instrument)
            .collect();
        for pair in heard.windows(2) {
            assert!(pair[0].offset <= pair[1].offset);
        }
    }
    let lanes_heard: Vec<_> = layered
        .provenance
        .iter()
        .filter(|o| o.instrument == shared && (80..96).contains(&o.song_step))
        .map(|o| order.iter().position(|&id| id == o.lane).unwrap())
        .collect();
    assert!(
        lanes_heard.contains(&(order.len() - 1)),
        "the new lane is heard"
    );

    // Deactivating one lane removes only that lane's events.
    let mut flags = LiveFlags::default();
    flags.set_lane_muted(4, true);
    assert_eq!(events(&p.compile_with_flags(&flags).unwrap()), alone);
}

#[test]
fn audio_mute_does_not_erase_events_but_lane_activation_does() {
    let p = Project::demo();
    let mut flags = LiveFlags::default();
    flags
        .set_channel_muted(ChannelRef::Channel(3), true)
        .unwrap();
    let muted = p.compile_with_flags(&flags).unwrap();
    let kick = muted.instrument_index(3).unwrap();
    let ev = muted.event_for(kick, 64).unwrap();
    assert_eq!(ev.lane_id, Some(3));
    flags.set_lane_muted(3, true);
    let disabled = p.compile_with_flags(&flags).unwrap();
    assert!(disabled.event_for(kick, 64).is_none());
    assert!(!disabled.required_instrument_ids.contains(&3));
    assert!(p.evaluate_node(6, 64).unwrap().active());
    assert!(disabled.provenance.iter().all(|e| e.lane != 3));
}

#[test]
fn per_note_controls_do_not_leak_and_global_values_remain_separate() {
    let mut p = Project::demo();
    p.nodes.push(Node::named(
        10,
        "Center bias",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.1,
            }],
        },
    ));
    let target = InstrumentParam::Module {
        zone: 1,
        module: 9,
        param: ModuleParam::Pan,
    };
    p.modulations.push(Modulation {
        id: 2,
        name: "Global pan".into(),
        target: ParamAddress::from_instrument(1, target),
        node: 10,
    });
    p.apply(Edit::SetException {
        placement: 2,
        step: 1,
        events: Some(Vec::new()),
    })
    .unwrap();
    let prepared = p.compile().unwrap();
    let lead = prepared.instrument_index(1).unwrap();
    for step in 0..64 {
        if let Some(ev) = prepared.event_for(lead, step) {
            assert!(prepared.event_locks(ev).iter().all(|l| l.target != target));
        }
    }
    let ev64 = prepared.event_for(lead, 64).unwrap();
    let trigger = prepared
        .event_locks(ev64)
        .iter()
        .find(|l| l.target == target)
        .unwrap()
        .value;
    assert!(prepared.event_for(lead, 65).is_none());
    let mod_lane = prepared
        .mod_lanes
        .iter()
        .find(|l| usize::from(l.inst_idx) == lead && l.target == target)
        .unwrap();
    let continuous = mod_lane.evaluate(64.0);
    assert!((continuous - 0.1).abs() < 1e-6);
    assert!((trigger - continuous).abs() > 0.1);
    assert_eq!(trigger, p.value_at(8, 64.0).unwrap());
    assert_eq!(p.value_at(8, 64.0).unwrap(), p.value_at(8, 80.0).unwrap());
}

#[test]
fn channel_trim_is_not_flattened_into_level_shape_or_ducking() {
    let mut p = Project::demo();
    let prepared = p
        .apply(Edit::SetParam {
            address: ParamAddress::Channel {
                channel: ChannelRef::Channel(4),
                param: ChannelParam::Gain,
            },
            value: 0.3,
        })
        .unwrap();
    let target = CompiledMixerTarget::ChannelGainScale {
        channel: ChannelRef::Channel(4),
    };
    assert!((prepared.resolve_mixer_param(target, 0.0) - 0.65).abs() < 1e-6);
    assert!((prepared.channel(4).unwrap().strip.gain - 0.3).abs() < 1e-6);
    assert_eq!(prepared.mixer.ducks, p.ducks);
    assert_eq!(p.modulations[0].node, 7);
}

#[test]
fn unplaced_sampler_keeps_identity_without_becoming_a_required_render_asset() {
    let mut p = Project::demo();
    let prepared = p
        .apply_transaction(&[
            Edit::CreateChannel {
                channel: Channel::new(6, ChannelKind::Audio, "Sampler channel"),
            },
            Edit::CreateInstrument {
                instrument: InstrumentInstance {
                    id: 4,
                    name: "Unloaded sampler".into(),
                    rack: RackPatch::default_sampler(),
                    channel: 6,
                },
            },
        ])
        .unwrap();
    assert!(prepared.instrument_index(4).is_some());
    assert!(!prepared.required_instrument_ids.contains(&4));
    assert_eq!(
        prepared.instruments[prepared.instrument_index(4).unwrap()].id,
        4
    );
}

#[test]
fn full_horizon_compilation_has_direct_positions_and_preserves_source_bounds() {
    let mut p = Project::demo();
    p.bars = 256;
    p.lanes.truncate(1);
    p.ducks.clear();
    p.lanes[0].placements = vec![Placement::new(1, 1, 0, 4096)];
    let prepared = p.compile().unwrap();
    let track = prepared.instrument_index(1).unwrap();
    assert_eq!(prepared.arrangement_steps(), 4096);
    assert_eq!(prepared.step_slot(4095), Some(4095));
    assert_eq!(prepared.step_slot(4096), Some(0));
    assert_eq!(
        prepared.event_for(track, 4096).unwrap().midi,
        prepared.event_for(track, 0).unwrap().midi
    );
    assert_eq!(p.node_period(1).unwrap(), 5);
    assert_eq!(
        p.nodes.len(),
        9,
        "compiler must not persist expanded variants"
    );
    let mut overflow = Lane::new(99, "Bad lane", 1);
    overflow.voice = VoiceSlots {
        transpose: Some(120),
        ..VoiceSlots::default()
    };
    assert!(p.apply(Edit::PutLane { lane: overflow }).is_err());
}

#[test]
fn repeating_event_period_includes_conditions_without_expanding_literal_storage() {
    let mut project = Project::empty();
    project.nodes.push(Node::named(
        1,
        "Conditional five",
        NodeBody::Notes {
            length_steps: 5,
            events: vec![
                NoteEvent::degree(0, 1).with_condition(StepCondition { turn: 2, every: 2 }),
                NoteEvent::degree(2, 1).with_condition(StepCondition { turn: 3, every: 3 }),
            ],
        },
    ));
    assert_eq!(project.node_period(1).unwrap(), 30);
    assert_eq!(
        project.preview_notes(1, 0, 30).unwrap(),
        project.preview_notes(1, 30, 30).unwrap()
    );
    assert_ne!(
        project.preview_notes(1, 0, 5).unwrap(),
        project.preview_notes(1, 5, 5).unwrap()
    );
    let NodeBody::Notes { length_steps, .. } = &project.node(1).unwrap().body else {
        panic!("source changed");
    };
    assert_eq!(*length_steps, 5);
}

#[test]
fn shared_dependency_dag_is_evaluated_once_per_source_without_exponential_work() {
    let mut project = Project::empty();
    project.nodes.push(Node::named(
        1,
        "Seed",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![NoteEvent::degree(0, 1)],
        },
    ));
    for id in 2..=32 {
        project.nodes.push(Node::named(
            id,
            format!("Shared {id}"),
            NodeBody::Apply {
                op: TransformOp::Mask,
                bypassed: false,
                main: id - 1,
                side: vec![id - 1],
            },
        ));
    }
    project.validate().unwrap();
    assert_eq!(project.node_period(32).unwrap(), 1);
    assert!(project
        .preview_notes(32, 0, 8)
        .unwrap()
        .iter()
        .all(|s| !s.is_empty()));
    project.nodes.push(Node::named(
        33,
        "Too deep",
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 32,
            side: vec![1],
        },
    ));
    assert!(project.validate().is_err());
}

#[test]
fn local_exceptions_reject_repeating_conditions_without_mutating_the_project() {
    let mut project = Project::demo();
    let before = project.clone();
    let condition = StepCondition { turn: 2, every: 2 };
    let error = project
        .apply(Edit::SetException {
            placement: 1,
            step: 0,
            events: Some(vec![NoteEvent::degree(0, 1).with_condition(condition)]),
        })
        .unwrap_err();
    assert!(error.to_string().contains("unconditional"));
    assert_eq!(project, before);
}

#[test]
fn eval_memo_keys_by_song_step_across_swing_carryover_and_shared_stack_dags() {
    use cadence_core::material::{Modulation, ValuePoint, ValueUnit};
    use cadence_core::mixer::{Channel, ChannelKind};
    use cadence_core::params::{NodeParam, ParamAddress, ValueMode};
    use cadence_core::rack::RackPatch;

    let mut p = Project::empty();
    p.bars = 1;
    p.root_midi = 60;
    p.scale = vec![0, 2, 4, 5, 7, 9, 11];
    p.mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Synth"));
    p.instruments.push(InstrumentInstance {
        id: 1,
        name: "Synth".into(),
        channel: 1,
        rack: RackPatch::default_synth(),
    });

    // Late sub-step note on odd step 1 (offset 0.75) that swings across into even step 2.
    p.nodes.push(Node::named(
        1,
        "LateOdd",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![NoteEvent::degree(1, 1).with_offset(0.75).with_velocity(0.8)],
        },
    ));
    // Transpose modulated per song_step: +12 at song_step 1, 0 at song_step 2.
    p.nodes.push(Node::named(
        2,
        "ModTrans",
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 0 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    let n_zero = NodeParam::Transpose.normalize(0.0);
    let n_oct = NodeParam::Transpose.normalize(12.0);
    p.nodes.push(Node::named(
        3,
        "TransCurve",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Normalized,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: n_zero,
                },
                ValuePoint {
                    step: 1,
                    value: n_oct,
                },
                ValuePoint {
                    step: 2,
                    value: n_zero,
                },
            ],
        },
    ));
    p.modulations.push(Modulation {
        id: 100,
        name: "TransMod".into(),
        target: ParamAddress::Node {
            node: 2,
            param: NodeParam::Transpose,
        },
        node: 3,
    });
    // Swing 0.40 carries step 1's 0.75 note into step 2 at offset 0.15, reading Node 2 at (time=1, song_step=1) -> MIDI 72.
    p.nodes.push(Node::named(
        4,
        "Swung",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.40 },
            bypassed: false,
            main: 2,
            side: Vec::new(),
        },
    ));
    // Shift +1 reads Node 2 at (time=1, song_step=2) when evaluated at step 2 -> MIDI 60 at offset 0.75.
    p.nodes.push(Node::named(
        5,
        "Shifted",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 1 },
            bypassed: false,
            main: 2,
            side: Vec::new(),
        },
    ));
    // Stack combines both branches in one evaluation query at song_step 2, hitting Node 2 at time=1
    // under two distinct song_steps (Some(1) via Swing carry-over and Some(2) via Shift).
    p.nodes.push(Node::named(
        6,
        "Combined",
        NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: 4,
            side: vec![5],
        },
    ));

    let mut lane = Lane::new(1, "Synth", 1);
    lane.placements.push(Placement::new(10, 6, 0, 4));
    p.lanes.push(lane);
    p.validate().unwrap();

    let score = p.compile().unwrap();
    let step2: Vec<(u8, f32)> = score
        .step_events(2)
        .iter()
        .map(|e| (e.midi, (e.offset * 100.0).round() / 100.0))
        .collect();
    assert_eq!(
        step2,
        vec![(72, 0.15), (60, 0.75)],
        "EvalMemo must distinguish (node=2, time=1, song_step=1) from (node=2, time=1, song_step=2)"
    );

    // Also verify a 30-deep diamond Rhythm Stack DAG with all-false seed (so neither
    // evaluate_memoized nor evaluate_rhythm_offsets_memoized can short-circuit) finishes fast.
    let mut dag = Project::empty();
    dag.nodes.push(Node::named(
        1,
        "RhySilent",
        NodeBody::Rhythm { steps: vec![false] },
    ));
    for id in 2..=30 {
        dag.nodes.push(Node::named(
            id,
            format!("RhyStack {id}"),
            NodeBody::Apply {
                op: TransformOp::Stack,
                bypassed: false,
                main: id - 1,
                side: vec![id - 1],
            },
        ));
    }
    dag.nodes.push(Node::named(
        31,
        "Deg",
        NodeBody::Values {
            period: 1,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        },
    ));
    dag.nodes.push(Node::named(
        32,
        "FromDag",
        NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: 0.8,
                gate: 0.5,
            },
            bypassed: false,
            main: 31,
            side: vec![30],
        },
    ));
    dag.validate().unwrap();
    assert_eq!(dag.evaluate_node(30, 0).unwrap(), NodeValue::Rhythm(false));
    assert_eq!(
        dag.evaluate_node(32, 0).unwrap(),
        NodeValue::Notes(Vec::new())
    );
}
