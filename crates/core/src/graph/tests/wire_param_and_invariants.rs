//! Unit tests for `CurveSpec::sample` full-bar ramps & mutation invariants, `InPort::WireParam`
//! modulation (`Macro -> LFO wire amount`), `splice_node` rollback & group healing,
//! `Poly`/`Kit`/`Visual` group scope rules, `SamplerModule` loop bounds, and `MAX_SAFE_ID`.

use crate::graph::*;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn curve_full_bar_ramp_wraparound_and_param_mutation_invariants() {
    let curve = CurveSpec {
        length_steps: 16,
        clock: CurveClock::Section,
        domain: CurveDomain::Unipolar,
        points: vec![
            CurvePoint {
                step_pos: 0.0,
                value: 0.0,
                shape: SegmentShape::Linear,
            },
            CurvePoint {
                step_pos: 16.0,
                value: 1.0,
                shape: SegmentShape::Linear,
            },
        ],
        seed: None,
    };
    assert!(NodeBody::Curve(curve.clone()).validate().is_ok());
    assert!((curve.sample(0.0) - 0.0).abs() < 1e-6);
    assert!((curve.sample(4.0) - 0.25).abs() < 1e-6);
    assert!((curve.sample(8.0) - 0.50).abs() < 1e-6);
    assert!((curve.sample(12.0) - 0.75).abs() < 1e-6);

    // Wrap-around segment from step 12.0 (0.8) across bar boundary to step 4.0 (0.0).
    let wrap_curve = CurveSpec {
        length_steps: 16,
        clock: CurveClock::Section,
        domain: CurveDomain::Unipolar,
        points: vec![
            CurvePoint {
                step_pos: 4.0,
                value: 0.0,
                shape: SegmentShape::Linear,
            },
            CurvePoint {
                step_pos: 12.0,
                value: 0.8,
                shape: SegmentShape::Linear,
            },
        ],
        seed: None,
    };
    assert!((wrap_curve.sample(14.0) - 0.6).abs() < 1e-6);
    assert!((wrap_curve.sample(2.0) - 0.2).abs() < 1e-6);

    // Shrinking Length prunes out-of-range breakpoints; switching Domain clamps point values.
    let mut body = NodeBody::Curve(CurveSpec {
        length_steps: 16,
        clock: CurveClock::Section,
        domain: CurveDomain::Degrees,
        points: vec![
            CurvePoint {
                step_pos: 2.0,
                value: -5.0,
                shape: SegmentShape::Hold,
            },
            CurvePoint {
                step_pos: 14.0,
                value: 7.0,
                shape: SegmentShape::Hold,
            },
        ],
        seed: None,
    });
    assert!(body.validate().is_ok());
    // Shrink length to 8 steps (norm = (8 - 1) / (MAX_CURVE_LENGTH_STEPS - 1)).
    assert!(body.write_param_norm(
        CurveSpec::PARAM_LENGTH,
        7.0 / (MAX_CURVE_LENGTH_STEPS - 1) as f32,
    ));
    assert!(body.validate().is_ok());
    // Switch domain to Unipolar (norm = 0.0).
    assert!(body.write_param_norm(ParamId(2), 0.0));
    assert!(body.validate().is_ok());
    if let NodeBody::Curve(c) = &body {
        assert_eq!(c.points.len(), 1);
        assert_eq!(c.points[0].value, 0.0);
    }

    // SamplerModule symmetric loop_start < loop_end validation when loop_end > 0.
    let bad_sampler = NodeBody::Sampler(crate::rack::SamplerModule {
        loop_start: 500,
        loop_end: 500,
        ..Default::default()
    });
    assert!(bad_sampler.validate().is_err());
}

#[test]
fn macro_modulates_wire_param_amount_cascades_disconnect_and_remaps_preset() {
    let mut project = Project::new("Mod Wheel Vibrato");
    let g = &mut project.graph;

    let macro_id = g
        .insert_node(
            "Mod Wheel",
            NodeBody::Macro(MacroSpec {
                value: 0.0,
                bipolar: false,
            }),
        )
        .unwrap();
    let lfo_id = g
        .insert_node("Vibrato LFO", NodeBody::Lfo(Default::default()))
        .unwrap();
    let vco_id = g
        .insert_node("Lead VCO", NodeBody::Vco(Default::default()))
        .unwrap();

    let tune_pid = ParamId(1); // Tune default_norm = 0.5
                               // LFO -> VCO.Tune starts with base amount = 0.0 (norm = 0.5 on -2.0..=2.0).
    let w_lfo = g
        .connect_wire(
            (lfo_id, OutPort::Out),
            (vco_id, InPort::Param(tune_pid)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.0,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    // Macro -> w_lfo.Amount (Add +0.5 in normalized wire-amount space => +2.0 * 0.5 = +1.0 depth at Macro=0.5).
    let w_mod = g
        .connect_wire(
            (macro_id, OutPort::Out),
            (
                vco_id,
                InPort::WireParam {
                    wire: w_lfo,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.5,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    // Wrong host node on WireParam must be rejected.
    assert!(g
        .connect_wire(
            (macro_id, OutPort::Out),
            (
                lfo_id,
                InPort::WireParam {
                    wire: w_lfo,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::signal_default(),
        )
        .is_err());

    let signals = BTreeMap::from([(lfo_id, 0.4_f32)]);
    let tune_target = ParamTarget::node(vco_id, tune_pid);

    // At Macro = 0.0: w_lfo effective amount = 0.0 -> VCO.Tune stays at 0.5.
    let eff_zero = g
        .resolve_param(tune_target, None, None, Some(&signals))
        .unwrap();
    assert!((eff_zero - 0.5).abs() < 1e-5, "eff_zero={eff_zero}");

    // Raise Macro to 0.5 -> w_lfo amount norm becomes 0.5 + 0.25 = 0.75 (+2.0 native on -4.0..=4.0)
    // -> Tune = 0.5 + 0.4 * 2.0 = 1.0 (clamped to [0.0, 1.0]); at Macro = 0.25 -> norm 0.625 (+1.0 native) -> Tune = 0.9!
    g.node_mut(macro_id)
        .unwrap()
        .body
        .write_param_norm(MacroSpec::PARAM_VALUE, 0.25);
    let eff_quarter = g
        .resolve_param(tune_target, None, None, Some(&signals))
        .unwrap();
    assert!(
        (eff_quarter - 0.9).abs() < 1e-5,
        "eff_quarter={eff_quarter}"
    );

    // Macro cycle through WireParam (Macro B -> w_on_macro_a -> Macro A -> Macro B) must be rejected.
    let macro_b = g
        .insert_node("Macro B", NodeBody::Macro(MacroSpec::default()))
        .unwrap();
    let w_lfo_to_macro = g
        .connect_wire(
            (lfo_id, OutPort::Out),
            (macro_id, InPort::Param(MacroSpec::PARAM_VALUE)),
            WirePayload::signal_default(),
        )
        .unwrap();
    g.connect_wire(
        (macro_id, OutPort::Out),
        (macro_b, InPort::Param(MacroSpec::PARAM_VALUE)),
        WirePayload::signal_default(),
    )
    .unwrap();
    assert!(g
        .connect_wire(
            (macro_b, OutPort::Out),
            (
                macro_id,
                InPort::WireParam {
                    wire: w_lfo_to_macro,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::signal_default(),
        )
        .is_err());

    // SubgraphPreset extract & insert remaps InPort::WireParam cleanly.
    let preset = SubgraphPreset::extract(
        &project.graph,
        "Vibrato Patch",
        None,
        &BTreeSet::from([macro_id, lfo_id, vco_id]),
    )
    .unwrap();
    let ins = project.graph.insert_preset(&preset).unwrap();
    let cloned_mod = project.graph.wire(ins.wire_map[&w_mod]).unwrap();
    assert_eq!(
        cloned_mod.to,
        (
            ins.node_map[&vco_id],
            InPort::WireParam {
                wire: ins.wire_map[&w_lfo],
                param: WIRE_PARAM_AMOUNT,
            }
        )
    );
    assert!(project.validate().is_ok());

    // Disconnecting `w_lfo` cascades to remove `w_mod` and prunes pins targeting `w_mod`.
    let mod_amt_target = ParamTarget::wire(w_mod, WIRE_PARAM_AMOUNT);
    if let NodeBody::Section(sec) = &mut project.graph.node_mut(project.start_section).unwrap().body
    {
        sec.deltas.push(SectionDelta::pin(mod_amt_target, 0.6));
    }
    assert!(project.validate().is_ok());
    project.graph.disconnect_wire(w_lfo);
    assert!(project.graph.wire(w_mod).is_none());
    assert!(project.validate().is_ok());
}

#[test]
fn splice_rollback_preserves_pins_kit_zones_heal_and_group_scopes_enforce_membership() {
    let mut project = Project::new("Kit & Rollback");
    let master = project.graph.master_bus_id().unwrap();

    // 1. Failed splice_node rollback must NOT destroy SectionDelta::Pin or NoteSpan.locks on wire.
    let bus_a = project
        .graph
        .insert_node("Bus A", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let bus_b = project
        .graph
        .insert_node("Bus B", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let w_ab = project
        .graph
        .connect_wire(
            (bus_a, OutPort::Out),
            (bus_b, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let w_ab_amt = ParamTarget::wire(w_ab, WIRE_PARAM_AMOUNT);
    if let NodeBody::Section(sec) = &mut project.graph.node_mut(project.start_section).unwrap().body
    {
        sec.deltas.push(SectionDelta::pin(w_ab_amt, 0.8));
    }
    // Attempt invalid splice (Master bus duplicate rejected before/during splice, or Events node onto Audio wire).
    assert!(project
        .splice_node(w_ab, "Duplicate Master", NodeBody::Bus(BusSpec::master()))
        .is_err());
    if let NodeBody::Section(sec) = &project.graph.node(project.start_section).unwrap().body {
        assert_eq!(sec.deltas, vec![SectionDelta::pin(w_ab_amt, 0.8)]);
    }

    // 2. Splicing inside a Visual Split kit group adds the spliced processor to the group.
    let split = project
        .graph
        .insert_node("808 Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let kit_bus = project
        .graph
        .insert_node("808 Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let smp = project
        .graph
        .insert_node("Kick Smp", NodeBody::Sampler(Default::default()))
        .unwrap();
    let vca = project
        .graph
        .insert_node("Kick VCA", NodeBody::Vca(Default::default()))
        .unwrap();
    let hat = project
        .graph
        .insert_node("Hat Noise", NodeBody::Noise(Default::default()))
        .unwrap();
    let kit_gid = project
        .graph
        .create_group(
            "808 Kit",
            GroupScope::Visual,
            BTreeSet::from([split, kit_bus, smp, vca, hat]),
        )
        .unwrap();
    let _ = project.graph.connect_wire(
        (split, OutPort::Out),
        (smp, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(36)),
    );
    let _ = project.graph.connect_wire(
        (split, OutPort::Out),
        (hat, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(42)),
    );
    let w_kick = project
        .graph
        .connect_wire(
            (smp, OutPort::Out),
            (vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let _ = project.graph.connect_wire(
        (vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    );
    let _ = project.graph.connect_wire(
        (kit_bus, OutPort::Out),
        (master, InPort::AudioIn),
        WirePayload::signal_default(),
    );

    let (drv, _, w_kick_2) = project
        .splice_node(w_kick, "Kick Drive", NodeBody::Drive(Default::default()))
        .unwrap();
    assert!(project.graph.group(kit_gid).unwrap().members.contains(&drv));
    let _ = w_kick_2;

    // 3. GroupScope::Poly rejects non-voice nodes (including Split/Bus/Notes/AudioIn);
    //    GroupScope::Visual rejects Section and Master.
    let notes = project
        .graph
        .insert_node("Notes", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let audio_in = project
        .graph
        .insert_node("Ext In", NodeBody::AudioIn(AudioInSpec::default()))
        .unwrap();
    assert!(project
        .graph
        .create_group(
            "Bad Poly Notes",
            GroupScope::poly_default(),
            BTreeSet::from([notes]),
        )
        .is_err());
    assert!(project
        .graph
        .create_group(
            "Bad Poly AudioIn",
            GroupScope::poly_default(),
            BTreeSet::from([audio_in]),
        )
        .is_err());
    assert!(project
        .graph
        .create_group(
            "Bad Poly Split",
            GroupScope::poly_default(),
            BTreeSet::from([split]),
        )
        .is_err());
    assert!(project
        .graph
        .create_group(
            "Bad Visual Section",
            GroupScope::Visual,
            BTreeSet::from([project.start_section]),
        )
        .is_err());
    assert!(project
        .graph
        .create_group(
            "Bad Visual Master",
            GroupScope::Visual,
            BTreeSet::from([master]),
        )
        .is_err());

    // 4. Visual group supports >32 total members (up to 256), while capping Poly at 24.
    let mut all_kit_nodes = BTreeSet::new();
    for z in 0..8_u8 {
        for m in 0..5_u8 {
            let nid = project
                .graph
                .insert_node(format!("Z{z}M{m}"), NodeBody::Vco(Default::default()))
                .unwrap();
            all_kit_nodes.insert(nid);
        }
    }
    assert_eq!(all_kit_nodes.len(), 40);
    assert!(project
        .graph
        .create_group(
            "TR-909 Synth Kit",
            GroupScope::Visual,
            all_kit_nodes.clone()
        )
        .is_ok());

    let twenty_five: BTreeSet<NodeId> = all_kit_nodes.iter().copied().take(25).collect();
    assert!(project
        .graph
        .create_group("Oversized Poly", GroupScope::poly_default(), twenty_five)
        .is_err());
}

#[test]
fn validate_rejects_ids_above_max_safe_id_preventing_saturation_collision() {
    let project = Project::new("ID Ceiling");
    let mut val: serde_json::Value =
        serde_json::from_slice(&serialize_project_json(&project).unwrap()).unwrap();

    // Inject a Group with u64::MAX ID into JSON and verify parse_project_json rejects it.
    let huge = u64::MAX.to_string();
    val["graph"]["groups"][&huge] = serde_json::json!({
        "id": u64::MAX,
        "name": "Overflow Group",
        "scope": { "kind": "visual" },
        "members": [],
        "folded": false
    });
    let bytes = serde_json::to_vec(&val).unwrap();
    assert!(parse_project_json(&bytes).is_err());
}

#[test]
fn all_node_bodies_param_spec_defaults_reverb_order_and_step_bar_formatting() {
    use crate::dsp::RESONATOR_MAX_HZ;
    use crate::graph::demo::canonical_open_graph_project;
    use crate::mixer::{
        ChorusPatch, CompressorPatch, DelayPatch, EffectParam, EqPatch, LimiterPatch, ReverbPatch,
    };
    use crate::rack::{
        DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
        SamplerModule, VcaModule, VcoModule, SAMPLER_PARAM_MAX_FRAMES,
    };

    // 1. Every NodeBody's ParamSpec::default_norm matches its native Default struct roundtrip!
    let dummy_target = ParamTarget::node(NodeId::new(1).unwrap(), ParamId(0));
    let bodies: Vec<NodeBody> = vec![
        NodeBody::Section(SectionSpec::default()),
        NodeBody::Notes(NotesSpec::default()),
        NodeBody::Euclidean(EuclidSpec::default()),
        NodeBody::Curve(CurveSpec::default()),
        NodeBody::Macro(MacroSpec::default()),
        NodeBody::Split(SplitSpec::default()),
        NodeBody::Vco(VcoModule::default()),
        NodeBody::Sampler(SamplerModule::default()),
        NodeBody::Noise(NoiseModule::default()),
        NodeBody::AudioIn(AudioInSpec::default()),
        NodeBody::Env(EnvModule::default()),
        NodeBody::Lfo(LfoModule::default()),
        NodeBody::Filter(FilterModule::default()),
        NodeBody::Drive(DriveModule::default()),
        NodeBody::LoFi(LoFiModule::default()),
        NodeBody::Resonator(ResonatorModule::default()),
        NodeBody::Vca(VcaModule::default()),
        NodeBody::Eq(EqPatch::default()),
        NodeBody::Compressor(CompressorPatch::default()),
        NodeBody::Limiter(LimiterPatch::default()),
        NodeBody::Chorus(ChorusPatch::default()),
        NodeBody::Delay(DelayPatch::default()),
        NodeBody::Reverb(ReverbPatch::default()),
        NodeBody::Bus(BusSpec::group()),
        NodeBody::Transform(TransformOp::Transpose {
            amount: 0,
            mode: TransposeMode::Semitones,
        }),
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 48,
            high_midi: 72,
        }),
        NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::Up,
            rate_div: 1,
            octaves: 1,
            gate: 0.75,
        }),
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
        NodeBody::Transform(TransformOp::Velocity { scale: 1.0 }),
        NodeBody::Transform(TransformOp::TimeScale { num: 1, den: 1 }),
        NodeBody::Transform(TransformOp::Swing { amount: 0.0 }),
        NodeBody::Transform(TransformOp::Rotate { steps: 0 }),
        NodeBody::Transform(TransformOp::Reverse),
        NodeBody::Transform(TransformOp::Ratchet {
            count: 2,
            decay: 0.0,
        }),
        NodeBody::Transform(TransformOp::Degrade { prob: 1.0, seed: 0 }),
        NodeBody::Transform(TransformOp::Every {
            period: 4,
            cycle_hit: 4,
            op: Box::new(TransformOp::Reverse),
        }),
        NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 0 }),
        NodeBody::Transform(TransformOp::Lock {
            target: dummy_target,
        }),
        NodeBody::Transform(TransformOp::Mask),
        NodeBody::Transform(TransformOp::Shape),
        NodeBody::Transform(TransformOp::Concat),
        NodeBody::Transform(TransformOp::Stack),
    ];

    for body in &bodies {
        for spec in body.param_specs() {
            let actual_norm = body
                .read_param_norm(spec.id)
                .unwrap_or_else(|| panic!("missing read_param_norm for {body:?}.{}", spec.name));
            assert!(
                (actual_norm - spec.default_norm).abs() < 2e-3,
                "{body:?}.{} default_norm={} != read_param_norm={}",
                spec.name,
                spec.default_norm,
                actual_norm
            );
            let d_spec = spec.denormalize(spec.default_norm);
            let d_body = spec.denormalize(actual_norm);
            let span = match spec.scale {
                ValueScale::Linear { min, max, .. } | ValueScale::Log { min, max, .. } => {
                    (max - min).abs().max(1.0)
                }
                ValueScale::LogHz { min_hz, max_hz } => (max_hz - min_hz).abs().max(1.0),
                ValueScale::DbLinear { min_db, max_db, .. } => (max_db - min_db).abs().max(1.0),
                ValueScale::DbFader => 2.0,
                ValueScale::Semitones { min, max } => (max - min).unsigned_abs().max(1) as f32,
                ValueScale::Percent { bipolar } => {
                    if bipolar {
                        2.0
                    } else {
                        1.0
                    }
                }
                ValueScale::Choice(c) => c.len().max(1) as f32,
                ValueScale::Bool => 1.0,
            };
            assert!(
                (d_spec - d_body).abs() <= span * 2e-3,
                "{body:?}.{} denormalized default mismatch: spec={} vs body={}",
                spec.name,
                d_spec,
                d_body
            );
        }
    }

    // 2. ReverbPatch parameter table aligns 1:1 with EffectParam::REVERB [Size, Decay, Damping, Predelay, Width, Mix],
    //    and canonical_open_graph_project wires Tone Macro to ReverbPatch::PARAM_MIX (ParamId(5)).
    let rev_specs = NodeBody::Reverb(ReverbPatch::default()).param_specs();
    assert_eq!(rev_specs.len(), EffectParam::REVERB.len());
    assert_eq!(rev_specs[4].id, ReverbPatch::PARAM_WIDTH);
    assert_eq!(rev_specs[4].name, "Width");
    assert_eq!(rev_specs[5].id, ReverbPatch::PARAM_MIX);
    assert_eq!(rev_specs[5].name, "Mix");

    let demo = canonical_open_graph_project();
    let hall_id = demo
        .graph
        .nodes()
        .values()
        .find_map(|n| matches!(n.body, NodeBody::Reverb(_)).then_some(n.id))
        .expect("demo reverb node");
    assert!(
        demo.graph
            .wires()
            .values()
            .any(|w| w.to == (hall_id, InPort::Param(ReverbPatch::PARAM_MIX))),
        "demo Tone macro must modulate ReverbPatch::PARAM_MIX (ParamId(5))"
    );

    // 3. Resonator Fixed Hz ceiling matches RESONATOR_MAX_HZ (12_000 Hz) and Sampler frame ceiling matches 16_777_216.
    let res_fixed = NodeBody::Resonator(ResonatorModule::default())
        .param_spec(ResonatorModule::PARAM_FIXED_HZ)
        .unwrap();
    assert!((res_fixed.denormalize(1.0) - RESONATOR_MAX_HZ).abs() < 1e-2);
    let smp_start = NodeBody::Sampler(SamplerModule::default())
        .param_spec(SamplerModule::PARAM_START)
        .unwrap();
    assert_eq!(
        smp_start.denormalize(1.0).round() as usize,
        SAMPLER_PARAM_MAX_FRAMES
    );

    // 4. `-1 step` / `-1 bar` singular formatting and `"bars"` / `"steps"` parsing.
    let rot_spec = NodeBody::Transform(TransformOp::Rotate { steps: 0 })
        .param_spec(TransformOp::PARAM_ROTATE_STEPS)
        .unwrap();
    assert_eq!(rot_spec.format(rot_spec.normalize(-1.0)), "-1 step");
    assert_eq!(rot_spec.format(rot_spec.normalize(1.0)), "1 step");
    assert_eq!(rot_spec.format(rot_spec.normalize(-2.0)), "-2 steps");
    assert_eq!(
        rot_spec
            .denormalize(rot_spec.parse("-1 step").unwrap())
            .round() as i32,
        -1
    );

    let notes_len_spec = NodeBody::Notes(NotesSpec::default())
        .param_spec(NotesSpec::PARAM_LENGTH_BARS)
        .unwrap();
    assert_eq!(
        notes_len_spec.format(notes_len_spec.normalize(1.0)),
        "1 bar"
    );
    assert_eq!(
        notes_len_spec
            .denormalize(notes_len_spec.parse("4 bars").unwrap())
            .round() as i32,
        4
    );

    // 5. 4_096-step CurveSpec ceiling and deterministic SplitMix64 CurveSeed step mode.
    let seeded = CurveSpec {
        length_steps: MAX_CURVE_LENGTH_STEPS,
        clock: CurveClock::Song,
        domain: CurveDomain::Bipolar,
        points: Vec::new(),
        seed: Some(CurveSeed {
            seed: 1337,
            min: -0.5,
            max: 0.75,
        }),
    };
    assert!(NodeBody::Curve(seeded.clone()).validate().is_ok());
    let s0 = seeded.sample(0.25);
    let s0_repeat = seeded.sample(0.95);
    let s1 = seeded.sample(1.25);
    assert_eq!(s0, s0_repeat, "same integer step must hash identically");
    assert_ne!(s0, s1, "distinct steps must hash independently");
    assert!((-0.5..=0.75).contains(&s0) && (-0.5..=0.75).contains(&s1));
    assert_eq!(
        seeded.sample(f32::from(MAX_CURVE_LENGTH_STEPS) + 0.25),
        s0,
        "CurveSeed must wrap cleanly at length_steps (4_096)"
    );

    let bad_seeded = CurveSpec {
        seed: Some(CurveSeed {
            seed: 1,
            min: 0.8,
            max: 0.2,
        }),
        ..CurveSpec::default()
    };
    assert!(NodeBody::Curve(bad_seeded).validate().is_err());
}

#[test]
fn transform_lock_validation_degradation_and_preset_remapping() {
    let mut project = Project::new("Transform Lock Lifecycle");
    let flt = project
        .graph
        .insert_node("Filter", NodeBody::Filter(Default::default()))
        .unwrap();
    let cutoff = ParamTarget::node(flt, crate::rack::FilterModule::PARAM_CUTOFF);

    // Structural target (Notes Length) is rejected on TransformOp::Lock.
    let notes = project
        .graph
        .insert_node("Notes", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let structural = ParamTarget::node(notes, NotesSpec::PARAM_LENGTH_BARS);
    let bad_lock = project
        .graph
        .insert_node(
            "Bad Lock",
            NodeBody::Transform(TransformOp::Lock { target: structural }),
        )
        .unwrap();
    assert!(project.validate().is_err());
    project.graph.remove_node(bad_lock).unwrap();

    // Valid modulatable target + Control -> SideIn wire validates, extracts/inserts as preset,
    // and degrades cleanly (pruning SideIn wire) if the target node is removed.
    let curve = project
        .graph
        .insert_node("Mod Curve", NodeBody::Curve(CurveSpec::default()))
        .unwrap();
    let lock_tx = project
        .graph
        .insert_node(
            "Cutoff Lock",
            NodeBody::Transform(TransformOp::Lock { target: cutoff }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (notes, OutPort::Out),
            (lock_tx, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (curve, OutPort::Out),
            (lock_tx, InPort::SideIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project.validate().expect("valid Lock transform graph");

    // Preset extraction WITH target node preserves and remaps Lock target; WITHOUT target node degrades cleanly.
    let with_target = SubgraphPreset::extract(
        &project.graph,
        "With Target",
        None,
        &BTreeSet::from([notes, curve, lock_tx, flt]),
    )
    .expect("extract preset with target");
    let inserted = project
        .graph
        .insert_preset(&with_target)
        .expect("insert preset");
    let cloned_lock = inserted.node_map[&lock_tx];
    let cloned_flt = inserted.node_map[&flt];
    assert_eq!(
        project.graph.node(cloned_lock).unwrap().body,
        NodeBody::Transform(TransformOp::Lock {
            target: ParamTarget::node(cloned_flt, crate::rack::FilterModule::PARAM_CUTOFF),
        })
    );
    project.validate().expect("graph valid after preset insert");

    // Removing `flt` degrades `lock_tx` to unity Velocity pass-through and prunes its `Control -> SideIn` wire.
    project.graph.remove_node(flt).unwrap();
    project
        .validate()
        .expect("graph remains valid after removing Lock target node");
    assert_eq!(
        project.graph.node(lock_tx).unwrap().body,
        NodeBody::Transform(TransformOp::Velocity { scale: 1.0 })
    );
}
