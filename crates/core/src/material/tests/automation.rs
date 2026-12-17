use super::*;
use crate::live::Performance;
use crate::mixer::{CompiledMixerTarget, MixerParamTarget, OutParam, Rack, RackRef};
use crate::take::TakeJournal;

const RACK: RackRef = RackRef::Rack(1);
const PAN: MixerParamTarget = MixerParamTarget::Out {
    rack: RACK,
    param: OutParam::Pan,
};
const GAIN: MixerParamTarget = MixerParamTarget::Out {
    rack: RACK,
    param: OutParam::Gain,
};

fn passage() -> Project {
    let mut project = Project::empty();
    project
        .racks
        .push(Rack::voice(1, "Lead", RackPatch::default_sampler()));
    project
}

fn drive(p: &mut Project, target: ParamRef, mode: ValueMode) {
    let id = p.nodes.len() as u64 + 1;
    p.nodes.push(Node::named(
        id,
        format!("Motion {id}"),
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 8,
            mode,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.2,
                },
                ValuePoint {
                    step: 6,
                    value: 0.8,
                },
            ],
        },
    ));
    p.modulations.push(Modulation {
        id,
        target,
        node: id,
        name: format!("Motion {id}"),
    });
}

fn close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "heard {actual}, expected {expected}"
    );
}

#[test]
fn a_ride_owns_only_its_interval_on_the_take_and_live_ring() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Ramp);
    let flags = LiveFlags::default();
    let mut journal = TakeJournal::open_with_sink(None, None, &p, &flags, &[], 0, None).unwrap();
    let mut live = Performance::new(&p);
    for (step, value) in [(4, Some(1.0)), (6, None)] {
        live.next_step = step;
        journal.record(&[live.set_live_value(PAN.into(), value, "Pan".into())]);
    }
    let take = journal.seal(8).unwrap().unwrap();
    let replay = take.compile(0).unwrap();
    let idle = LiveSegment {
        from: 0,
        song: &p,
        flags: &flags,
        active: &[],
        timeline: None,
        audition: None,
        live_values: &[],
    };
    let segments = [
        idle,
        LiveSegment {
            from: 4,
            live_values: &[(PAN.into(), 1.0)],
            ..idle
        },
        LiveSegment { from: 6, ..idle },
    ];
    let window = |base, length| {
        p.compile_live_steps_with_audition(&flags, base, length, &segments, None)
            .unwrap()
    };
    for score in [&replay[0].1, &window(0, 8), &window(3, 5)] {
        for (at, expected) in [
            (3.25, 0.525),
            (3.75, 0.575),
            (4., 1.),
            (5.99, 1.),
            (6., 0.8),
            (7.5, 0.35),
        ] {
            close(score.resolve_mixer_param(PAN, at), expected);
        }
    }
    // Neither adjacent compilation may interpolate into its own first slot.
    close(window(1, 3).resolve_mixer_param(PAN, 3.75), 0.575);
    close(window(4, 1).resolve_mixer_param(PAN, 4.25), 1.0);
}

#[test]
fn pinned_trim_and_independent_gain_scale_follow_their_own_sources() {
    let mut p = passage();
    drive(&mut p, GAIN.into(), ValueMode::Ramp);
    let mut section = Section::new(1, "Break", 4);
    section.values.push((GAIN.into(), 0.0));
    p.sections.push(section);
    p.instances.push(SectionInstance::new(1, 1, 4));
    let pinned = p.compile().unwrap();
    close(pinned.resolve_mixer_param(GAIN, 3.5), 0.75);
    close(pinned.resolve_mixer_param(GAIN, 4.), 0.);
    close(pinned.resolve_mixer_param(GAIN, 7.9), 0.);
    let scale = CompiledMixerTarget::OutGainScale { rack: RACK };
    close(pinned.resolve_mixer_param(scale, 3.5), 0.55);
    let mut mac = MacroControl::new(0, "Trim");
    mac.bindings.push(MacroBinding::new(GAIN.into(), 0., 1.));
    p.macros.push(mac);
    drive(&mut p, ParamRef::Macro { index: 0 }, ValueMode::Ramp);
    if let NodeBody::Values { mode, .. } = &mut p.nodes[0].body {
        *mode = ValueMode::Hold;
    }
    let score = p.compile().unwrap();
    close(score.resolve_mixer_param(GAIN, 1.5), 0.35);
    close(score.resolve_mixer_param(scale, 1.5), 0.2);
    close(score.resolve_mixer_param(GAIN, 3.75), 0.575);
    close(score.resolve_mixer_param(GAIN, 4.), 0.);
}

#[test]
fn a_macro_keeps_moving_until_the_voice_pin_lands() {
    let mut p = passage();
    let addr = ParamRef::Rack {
        rack: 1,
        param: RackParam::Cutoff,
    };
    let mut mac = MacroControl::new(0, "Brightness");
    mac.bindings.push(MacroBinding::new(addr, 1., 0.));
    p.macros.push(mac);
    drive(&mut p, ParamRef::Macro { index: 0 }, ValueMode::Ramp);
    let mut section = Section::new(1, "Break", 4);
    section.values.push((addr, 800.));
    p.sections.push(section);
    p.instances.push(SectionInstance::new(1, 1, 4));
    let score = p.compile().unwrap();
    let lane = &score.mod_lanes[0];
    close(lane.evaluate(3.5), 0.45);
    let pin = p.resolve_param_at(addr, Some(4), &[]).unwrap();
    close(lane.evaluate(4.), pin);
    close(lane.evaluate(7.9), pin);
    close(lane.evaluate(8.5), 0.75);
}
fn wrap(p: &mut Project, op: TransformOp, main: Id, side: Vec<Id>) -> Id {
    let id = p.nodes.len() as u64 + 1;
    p.nodes.push(Node::named(
        id,
        format!("Transform {id}"),
        NodeBody::Apply {
            main,
            side,
            op,
            bypassed: false,
        },
    ));
    id
}

#[test]
fn a_reversed_sequence_keeps_the_curve_on_both_sides_of_a_join() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Ramp);
    for (id, high) in [(1, 1.0), (2, 0.0)] {
        let curve = Node::named(
            id,
            format!("Shape {id}"),
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 2,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.0,
                    },
                    ValuePoint {
                        step: 1,
                        value: high,
                    },
                ],
            },
        );
        if id == 1 {
            p.nodes[0] = curve;
        } else {
            p.nodes.push(curve);
        }
    }
    let both = wrap(&mut p, TransformOp::Concat, 1, vec![2]);
    let reversed = wrap(&mut p, TransformOp::Reverse, both, vec![]);
    p.modulations[0].node = reversed;
    let score = p.compile().unwrap();
    for pos in [0., 0.25, 1., 1.5, 2.75, 3., 3.5, 4.25] {
        close(
            score.resolve_mixer_param(PAN, pos),
            p.modulation_at(PAN.into(), pos, &[]).unwrap(),
        );
    }
}

#[test]
fn the_deepest_valid_gain_source_stays_muted() {
    let mut p = passage();
    drive(&mut p, GAIN.into(), ValueMode::Hold);
    if let NodeBody::Values { points, .. } = &mut p.nodes[0].body {
        for point in points {
            point.value = 0.;
        }
    }
    let mut node = 1;
    for _ in 1..MAX_DEPTH {
        node = wrap(&mut p, TransformOp::Shift { steps: 0 }, node, vec![]);
    }
    p.modulations[0].node = node;
    let score = p.compile().unwrap();
    close(
        score.resolve_mixer_param(CompiledMixerTarget::OutGainScale { rack: RACK }, 0.5),
        0.,
    );
    close(p.modulation_at(GAIN.into(), 0.5, &[]).unwrap(), 0.);
}

#[test]
fn a_macro_cannot_recursively_drive_its_own_source_clock() {
    let mut p = passage();
    drive(&mut p, ParamRef::Macro { index: 0 }, ValueMode::Ramp);
    let node = wrap(&mut p, TransformOp::Shift { steps: 0 }, 1, vec![]);
    p.modulations[0].node = node;
    let mut mac = MacroControl::new(0, "Feedback");
    mac.bindings.push(MacroBinding::new(
        ParamRef::Node {
            node,
            param: NodeParam::ShiftSteps,
        },
        0.,
        1.,
    ));
    mac.bindings.push(MacroBinding::new(PAN.into(), 0., 1.));
    p.macros.push(mac);
    let error = p.compile().unwrap_err();
    assert!(error.to_string().contains("depth"), "{error}");
}

fn bead(p: &Project, node: Id, step: f64) -> Option<f32> {
    use crate::playback::{pattern_playback, PlaybackClock, PlaybackRequest, PlaybackScope};
    let req = PlaybackRequest {
        node,
        clock: PlaybackClock::Song { step },
        scope: PlaybackScope::Definition,
        preferred_placement: None,
    };
    pattern_playback(p, &LiveFlags::default(), req)
        .unwrap()
        .markers
        .first()
        .and_then(|m| m.value)
}

#[test]
fn reverse_enters_the_new_child_at_the_boundary_in_both_directions() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Ramp);
    let zero = NodeBody::Values {
        unit: ValueUnit::Normalized,
        mode: ValueMode::Ramp,
        period: 2,
        points: vec![ValuePoint { step: 0, value: 0. }],
    };
    p.nodes[0].body = zero;
    p.nodes.push(Node::named(
        2,
        "Other",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            mode: ValueMode::Ramp,
            period: 2,
            points: vec![ValuePoint { step: 0, value: 1. }],
        },
    ));
    let both = wrap(&mut p, TransformOp::Concat, 1, vec![2]);
    let reversed = wrap(&mut p, TransformOp::Reverse, both, vec![]);
    p.modulations[0].node = reversed;
    assert!(bead(&p, 2, 0.9).is_some() && bead(&p, 1, 0.9).is_none());
    assert!(bead(&p, 1, 1.).is_some() && bead(&p, 2, 1.).is_none());
    let check = |p: &Project, positions: &[(f64, f32)]| {
        let score = p.compile().unwrap();
        for &(pos, expected) in positions {
            close(p.modulation_at(PAN.into(), pos, &[]).unwrap(), expected);
            close(score.resolve_mixer_param(PAN, pos), expected);
        }
    };
    check(
        &p,
        &[
            (0.9, 1.),
            (1., 0.),
            (1.5, 0.),
            (2., 0.),
            (3., 1.),
            (3.5, 1.),
        ],
    );
    if let NodeBody::Values { mode, points, .. } = &mut p.nodes[0].body {
        *mode = ValueMode::Hold;
        points.push(ValuePoint {
            step: 1,
            value: 0.6,
        });
    }
    check(
        &p,
        &[
            (0.5, 1.),
            (1., 0.6),
            (1.5, 0.6),
            (2., 0.),
            (2.75, 0.),
            (3., 1.),
        ],
    );
    for node in [1, both, reversed] {
        assert_eq!(bead(&p, node, 1.), Some(0.6));
    }
    // Reversing a stepped child preserves the offset inside the entered cell.
    let inner = wrap(&mut p, TransformOp::Reverse, 1, vec![]);
    if let NodeBody::Apply { main, .. } =
        &mut p.nodes.iter_mut().find(|n| n.id == both).unwrap().body
    {
        *main = inner;
    }
    check(
        &p,
        &[
            (0.9, 1.),
            (1., 0.),
            (1.5, 0.),
            (2., 0.6),
            (2.5, 0.6),
            (3., 1.),
        ],
    );
}

fn cycle(mode: ValueMode, lo: f32, hi: f32) -> NodeBody {
    NodeBody::Values {
        unit: ValueUnit::Normalized,
        mode,
        period: 2,
        points: vec![
            ValuePoint { step: 0, value: lo },
            ValuePoint { step: 1, value: hi },
        ],
    }
}

#[test]
fn a_macro_keeps_the_same_turn_on_sends_voices_and_sampler_markers_across_wrap() {
    use crate::mixer::RackSend;
    use crate::score::FrameValue;
    let mut p = passage();
    p.racks[0].out.sends.push(RackSend {
        target: 2,
        amount: 0.,
    });
    p.racks.push(Rack::return_rack(2, "Room"));
    let send = MixerParamTarget::Send {
        rack: RACK,
        target: 2,
    };
    let start = ParamRef::Module {
        rack: 1,
        zone: 1,
        module: 1,
        param: ModuleParam::SampleStart,
    };
    let cutoff = ParamRef::Rack {
        rack: 1,
        param: RackParam::Cutoff,
    };
    let mut mac = MacroControl::new(0, "Shape");
    mac.bindings.push(MacroBinding::new(send.into(), 0., 1.));
    mac.bindings.push(MacroBinding::new(start, 0., 1.));
    mac.bindings.push(MacroBinding::new(cutoff, 1., 0.));
    p.macros.push(mac);
    drive(&mut p, ParamRef::Macro { index: 0 }, ValueMode::Ramp);
    p.nodes[0].body = cycle(ValueMode::Ramp, 0., 1.);
    let scaled = wrap(&mut p, TransformOp::TimeScale { num: 2, den: 1 }, 1, vec![]);
    p.modulations[0].node = scaled;
    let ring = idle_ring(&p, 1, 4).unwrap();
    for score in [p.compile().unwrap(), ring] {
        for step in [3., 4.] {
            for (fraction, value) in [(0., 0.), (0.25, 0.5), (0.5, 1.), (0.875, 0.25)] {
                let pos = step + fraction;
                close(score.resolve_mixer_param(send, pos), value);
                close(score.mod_lanes[0].evaluate(pos), 1. - value);
                let (_, frames) = score.sampler_controls(0, 1, pos).next().unwrap();
                assert_eq!(frames.sample_start, FrameValue::Normalized(value));
                assert_eq!(
                    p.sampler_controls_at(1, 1, 1, pos, &[]).sample_start,
                    frames.sample_start
                );
            }
        }
    }
}

#[test]
fn a_hold_changes_on_its_fractional_edge_and_not_before() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Hold);
    p.nodes[0].body = cycle(ValueMode::Hold, 0., 1.);
    p.modulations[0].node = wrap(&mut p, TransformOp::TimeScale { num: 3, den: 2 }, 1, vec![]);
    let score = p.compile().unwrap();
    let edge = 2. / 3.;
    for (t, y) in [
        (edge - 1e-9, 0.),
        (edge, 1.),
        (edge + 1e-9, 1.),
        (2. * edge, 0.),
    ] {
        close(score.resolve_mixer_param(PAN, t), y);
    }
}

#[test]
fn a_scaled_join_can_change_its_active_child_inside_a_step() {
    for op in [TransformOp::Concat, TransformOp::Every { interval: 2 }] {
        for mode in [ValueMode::Ramp, ValueMode::Hold] {
            let mut p = passage();
            drive(&mut p, PAN.into(), mode);
            p.nodes[0].body = cycle(mode, 0., 0.25);
            p.nodes.push(Node::named(2, "Other", cycle(mode, 1., 0.75)));
            let join = wrap(&mut p, op.clone(), 1, vec![2]);
            let rev = wrap(&mut p, TransformOp::Reverse, join, vec![]);
            let scaled = wrap(
                &mut p,
                TransformOp::TimeScale { num: 7, den: 3 },
                rev,
                vec![],
            );
            for node in [
                scaled,
                wrap(&mut p, TransformOp::Shift { steps: 1 }, scaled, vec![]),
            ] {
                p.modulations[0].node = node;
                let score = p.compile().unwrap();
                for n in 1..50 {
                    let edge = f64::from(n) * 3. / 7.;
                    for t in [edge - 1e-8, edge, edge + 1e-8] {
                        close(
                            score.resolve_mixer_param(PAN, t),
                            p.modulation_at(PAN.into(), t, &[]).unwrap(),
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn nested_speed_keeps_one_contour_and_recovers_the_slow_clock() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Ramp);
    p.nodes[0].body = cycle(ValueMode::Ramp, 0., 1.);
    let mut root = 1;
    for _ in 0..4 {
        root = wrap(
            &mut p,
            TransformOp::TimeScale { num: 16, den: 1 },
            root,
            vec![],
        );
    }
    p.modulations[0].node = root;
    let score = p.compile().unwrap();
    close(score.resolve_mixer_param(PAN, 3037. / 6000.), 0.13866667);
    close(score.resolve_mixer_param(PAN, 4. + 1. / 65536.), 1.);
    for _ in 0..4 {
        root = wrap(
            &mut p,
            TransformOp::TimeScale { num: 1, den: 16 },
            root,
            vec![],
        );
    }
    p.modulations[0].node = root;
    close(p.compile().unwrap().resolve_mixer_param(PAN, 2.5), 0.5);
}

fn idle_ring(p: &Project, base: u64, length: u64) -> anyhow::Result<crate::score::ScoreWindow> {
    let flags = LiveFlags::default();
    p.compile_live_steps_with_audition(
        &flags,
        base,
        length,
        &[LiveSegment {
            from: 0,
            song: p,
            flags: &flags,
            active: &[],
            timeline: None,
            audition: None,
            live_values: &[],
        }],
        None,
    )
}

fn held(value: f32) -> NodeBody {
    NodeBody::Values {
        unit: ValueUnit::Normalized,
        mode: ValueMode::Hold,
        period: 1,
        points: vec![ValuePoint { step: 0, value }],
    }
}

#[test]
fn fractional_holds_own_their_exact_edge_across_a_rotated_live_ring() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Hold);
    p.nodes[0].body = held(0.);
    p.nodes.push(Node::named(2, "Bright", held(1.)));
    let both = wrap(&mut p, TransformOp::Concat, 1, vec![2]);
    let pair = wrap(
        &mut p,
        TransformOp::TimeScale { num: 3, den: 2 },
        both,
        vec![],
    );
    p.nodes
        .push(Node::named(5, "Cycle", cycle(ValueMode::Hold, 0., 1.)));
    let single = wrap(
        &mut p,
        TransformOp::TimeScale { num: 11, den: 7 },
        5,
        vec![],
    );
    for (root, base, length, at, value) in [
        (pair, 2, 4, 16. / 3., 0.),
        (pair, 6, 6, 22. / 3., 1.),
        (pair, 3, 8, 16. / 3., 0.),
        (single, 1, 4, 49. / 11., 1.),
    ] {
        p.modulations[0].node = root;
        for score in [p.compile().unwrap(), idle_ring(&p, base, length).unwrap()] {
            close(score.resolve_mixer_param(PAN, at - 1e-9), 1. - value);
            close(score.resolve_mixer_param(PAN, at), value);
            close(score.resolve_mixer_param(PAN, at + 1e-9), value);
        }
    }
}

#[test]
fn a_fast_alternative_repeats_only_inside_its_own_part_of_a_join() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Hold);
    p.nodes[0].body = held(0.);
    p.nodes.push(Node::named(2, "Bright", held(1.)));
    p.nodes.push(Node::named(3, "Tail", held(0.25)));
    for alt in [1, 2] {
        let mut root = wrap(&mut p, TransformOp::Every { interval: 2 }, 1, vec![alt]);
        for _ in 0..9 {
            root = wrap(
                &mut p,
                TransformOp::TimeScale { num: 16, den: 1 },
                root,
                vec![],
            );
        }
        let both = wrap(&mut p, TransformOp::Concat, root, vec![3]);
        p.modulations[0].node = both;
        let score = p.compile().unwrap();
        let cell = 1. / 16f64.powi(9);
        for (time, y) in [
            (0., 0.),
            (cell, if alt == 1 { 0. } else { 1. }),
            (0.5, 0.),
            (1., 0.25),
            (2., 0.),
            (3.25, 0.25),
        ] {
            close(score.resolve_mixer_param(PAN, time), y);
        }
    }
}

#[test]
fn repeated_held_inputs_share_their_mode_through_reversal() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Hold);
    p.nodes[0].body = held(0.375);
    let mut root = 1;
    for _ in 0..29 {
        root = wrap(&mut p, TransformOp::Every { interval: 2 }, root, vec![root]);
    }
    p.modulations[0].node = wrap(&mut p, TransformOp::Reverse, root, vec![]);
    close(p.compile().unwrap().resolve_mixer_param(PAN, 0.5), 0.375);
}

#[test]
fn sound_patches_and_live_windows_validate_curves_before_preparing_them() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Ramp);
    let score = p.compile().unwrap();
    for bad in [
        cycle(ValueMode::Ramp, 0., f32::NAN),
        NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            period: u32::MAX,
            seed: 0,
            min: 0.,
            max: 1.,
        },
    ] {
        p.nodes[0].body = bad;
        assert!(p.patch_score_sound(&score, &LiveFlags::default()).is_err());
        assert!(idle_ring(&p, 1, 4).is_err());
    }
}

#[test]
fn macro_driven_shift_moves_the_contour_only_when_the_rounded_offset_changes() {
    let mut p = passage();
    let cutoff = ParamRef::Rack {
        rack: 1,
        param: RackParam::Cutoff,
    };
    drive(&mut p, cutoff, ValueMode::Ramp);
    p.nodes[0].body = cycle(ValueMode::Ramp, 0., 1.);
    let shift = wrap(&mut p, TransformOp::Shift { steps: 0 }, 1, vec![]);
    p.modulations[0].node = shift;
    let addr = ParamRef::Node {
        node: shift,
        param: NodeParam::ShiftSteps,
    };
    let mut mac = MacroControl::new(0, "Offset");
    mac.bindings.push(MacroBinding::new(
        addr,
        p.normalize_param_native(addr, 0.).unwrap(),
        p.normalize_param_native(addr, 1.).unwrap(),
    ));
    p.macros.push(mac);
    drive(&mut p, ParamRef::Macro { index: 0 }, ValueMode::Ramp);
    p.nodes[2].body = NodeBody::Values {
        unit: ValueUnit::Normalized,
        mode: ValueMode::Ramp,
        period: 16,
        points: vec![
            ValuePoint { step: 0, value: 0. },
            ValuePoint { step: 8, value: 1. },
        ],
    };
    let score = p.compile().unwrap();
    let lane = &score.mod_lanes[0];
    for (pos, value) in [
        (2.25, 0.25),
        (3.75, 0.25),
        (4., 1.),
        (4.25, 0.75),
        (13.25, 0.75),
    ] {
        close(lane.evaluate(pos), value);
        close(p.modulation_at(cutoff, pos, &[]).unwrap(), value);
    }
    for node in [1, shift] {
        assert_eq!(bead(&p, node, 4.25), Some(0.75));
    }
    let ctx = EvalContext {
        song_step: Some(4),
        ..p.definition_context()
    };
    assert_eq!(p.value_at_in(shift, 0.25, ctx).unwrap(), 0.75);
    assert_eq!(
        p.value_trace(shift, 0, 2, 2, ctx).unwrap(),
        ValueTrace::Path(vec![(0., 1.), (1., 0.), (2., 1.)])
    );
    // The ramp crosses the rounding threshold twice per sixteen steps.
    assert_eq!(
        lane.steps.iter().count(),
        1 + 2 * score.arrangement_steps() / 16
    );
}

#[test]
fn a_hold_scaled_before_a_join_retains_its_inner_crossing_on_later_cycles() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Hold);
    p.nodes[0].body = cycle(ValueMode::Hold, 0., 1.);
    let main = wrap(&mut p, TransformOp::TimeScale { num: 3, den: 2 }, 1, vec![]);
    p.nodes.push(Node::named(3, "Tail", held(0.5)));
    let both = wrap(&mut p, TransformOp::Concat, main, vec![3]);
    p.modulations[0].node = both;
    for score in [p.compile().unwrap(), idle_ring(&p, 7, 9).unwrap()] {
        for t in [32. / 3., 12.] {
            close(score.resolve_mixer_param(PAN, t - 1e-9), 0.);
            close(score.resolve_mixer_param(PAN, t), 1.);
            close(score.resolve_mixer_param(PAN, t + 1e-9), 1.);
        }
    }
}

#[test]
fn every_speed_ratio_enters_the_same_join_in_a_rotated_ring() {
    for num in TIME_SCALE_FACTOR {
        for den in TIME_SCALE_FACTOR {
            let mut p = passage();
            drive(&mut p, PAN.into(), ValueMode::Hold);
            p.nodes[0].body = held(0.);
            p.nodes.push(Node::named(2, "Bright", held(1.)));
            let both = wrap(&mut p, TransformOp::Concat, 1, vec![2]);
            p.modulations[0].node = wrap(&mut p, TransformOp::TimeScale { num, den }, both, vec![]);
            let live = idle_ring(&p, 23, 7).unwrap();
            let full = p.compile().unwrap();
            let (n, d) = (u32::from(num), u32::from(den));
            for k in (23 * n / d + 1)..(30 * n).div_ceil(d) {
                let edge = f64::from(k * d) / f64::from(n);
                let expected = (k % 2) as f32;
                for (pos, y) in [
                    (edge - 1e-9, 1. - expected),
                    (edge, expected),
                    (edge + 1e-9, expected),
                ] {
                    for score in [&full, &live] {
                        assert_eq!(
                            score.resolve_mixer_param(PAN, pos),
                            y,
                            "{num}/{den} at {pos}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn held_edges_and_ramp_joins_have_distinct_limits_in_the_trace() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Hold);
    p.nodes[0].body = cycle(ValueMode::Hold, 0., 1.);
    let scaled = wrap(&mut p, TransformOp::TimeScale { num: 3, den: 2 }, 1, vec![]);
    let edge = 2. / 3.;
    assert_eq!(
        p.value_trace(scaled, 0, 1, 4, p.definition_context())
            .unwrap(),
        ValueTrace::Path(vec![(0., 0.), (edge, 0.), (edge, 1.), (1., 1.)])
    );
    p.nodes[0].body = cycle(ValueMode::Ramp, 0., 1.);
    p.nodes.push(Node::named(3, "Quiet", held(0.25)));
    let join = wrap(&mut p, TransformOp::Concat, 1, vec![3]);
    let reverse = wrap(&mut p, TransformOp::Reverse, join, vec![]);
    for id in [join, reverse] {
        let ValueTrace::Path(path) = p.value_trace(id, 1, 4, 32, p.definition_context()).unwrap()
        else {
            panic!()
        };
        assert!(path
            .windows(2)
            .any(|w| w[0].0 == w[1].0 && w[0].1 != w[1].1));
        for w in path.windows(2) {
            if w[0].0 < w[1].0 {
                let t = (w[0].0 + w[1].0) * 0.5;
                close((w[0].1 + w[1].1) * 0.5, p.value_at(id, t + 1.).unwrap());
            }
        }
    }
}

#[test]
fn dense_repetition_shows_the_actual_extrema_without_unrolling_cycles() {
    let mut p = passage();
    drive(&mut p, PAN.into(), ValueMode::Ramp);
    p.nodes[0].body = cycle(ValueMode::Ramp, 0.1, 0.85);
    let mut id = 1;
    for _ in 0..4 {
        id = wrap(
            &mut p,
            TransformOp::TimeScale { num: 16, den: 1 },
            id,
            vec![],
        );
    }
    assert_eq!(
        p.value_trace(id, 0, 1, 32, p.definition_context()).unwrap(),
        ValueTrace::Range {
            low: 0.1,
            high: 0.85
        }
    );
    // At the same speed a long contour still has individual, audible turns.
    if let NodeBody::Values { period, points, .. } = &mut p.nodes[0].body {
        *period = 8192;
        points[1].step = 4096;
    }
    let ValueTrace::Path(path) = p.value_trace(id, 0, 1, 32, p.definition_context()).unwrap()
    else {
        panic!()
    };
    assert_eq!(path.len(), 17);
    assert_eq!(path[1], (1. / 16., 0.85));
    p.nodes[0].body = cycle(ValueMode::Ramp, 0.1, 0.85);
    let slow = wrap(
        &mut p,
        TransformOp::TimeScale { num: 1, den: 16 },
        1,
        vec![],
    );
    assert_eq!(
        p.value_trace(slow, 0, 17, 1, p.definition_context())
            .unwrap(),
        ValueTrace::DetailLimit
    );
}
