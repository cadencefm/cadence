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
