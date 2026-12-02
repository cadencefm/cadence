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
    });
    assert!(body.validate().is_ok());
    // Shrink length to 8 steps (norm = (8 - 1) / 511).
    assert!(body.write_param_norm(ParamId(0), 7.0 / 511.0));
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
