//! Unit tests for `Macro` inverse fan-out & modulation precedence, `Section` `Δ` inheritance,
//! `splice_node` / `dissolve_node` healing, `Group` folding, atomic pruning, validation, and JSON I/O.

use crate::graph::*;
use crate::music::{EndRule, TimeSignature};
use crate::rack::Waveform;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn macro_multi_target_inverse_fanout_and_precedence_law() {
    let mut project = Project::new("Macro Rig");
    let g = &mut project.graph;

    let curve_id = g
        .insert_node(
            "Sweep Curve",
            NodeBody::Curve(CurveSpec {
                points: vec![CurvePoint {
                    step_pos: 0.0,
                    value: 0.5,
                    shape: SegmentShape::Hold,
                }],
                ..CurveSpec::default()
            }),
        )
        .unwrap();
    let macro_id = g
        .insert_node(
            "Energy",
            NodeBody::Macro(MacroSpec {
                value: 0.0,
                bipolar: false,
            }),
        )
        .unwrap();
    let filter_id = g
        .insert_node("Filter", NodeBody::Filter(Default::default()))
        .unwrap();
    let reverb_id = g
        .insert_node("Reverb", NodeBody::Reverb(Default::default()))
        .unwrap();

    // Set known base normalized values: Filter Cutoff = 0.20, Reverb Mix = 0.90.
    let cutoff_pid = ParamId(1);
    let mix_pid = ParamId(5);
    g.node_mut(filter_id)
        .unwrap()
        .body
        .write_param_norm(cutoff_pid, 0.20);
    g.node_mut(reverb_id)
        .unwrap()
        .body
        .write_param_norm(mix_pid, 0.90);

    // Curve -> Macro.Value (Set 1.0), Macro -> Filter.Cutoff (+0.8 Add), Macro -> Reverb.Mix (-0.8 Add).
    g.connect_wire(
        (curve_id, OutPort::Out),
        (macro_id, InPort::Param(MacroSpec::PARAM_VALUE)),
        WirePayload::Signal {
            mode: CombineMode::Set,
            amount: 1.0,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .unwrap();
    g.connect_wire(
        (macro_id, OutPort::Out),
        (filter_id, InPort::Param(cutoff_pid)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.8,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .unwrap();
    g.connect_wire(
        (macro_id, OutPort::Out),
        (reverb_id, InPort::Param(mix_pid)),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: -0.8,
            range: None,
            curve: WireCurve::Linear,
        },
    )
    .unwrap();

    // Curve @ 0.5 drives Macro to 0.5 -> Cutoff sweeps UP to 0.60 while Reverb Mix sweeps DOWN to 0.50!
    let cutoff_target = ParamTarget::node(filter_id, cutoff_pid);
    let mix_target = ParamTarget::node(reverb_id, mix_pid);
    let eff_cut = g.resolve_param(cutoff_target, None, None, None).unwrap();
    let eff_mix = g.resolve_param(mix_target, None, None, None).unwrap();
    assert!((eff_cut - 0.60).abs() < 1e-5, "eff_cut={eff_cut}");
    assert!((eff_mix - 0.50).abs() < 1e-5, "eff_mix={eff_mix}");

    // Precedence law: LiveValue overrides Section Pin, which overrides Base, before SmartWires.
    let mut pins = BTreeMap::new();
    pins.insert(cutoff_target, 0.40);
    assert!(
        (g.resolve_param(cutoff_target, Some(&pins), None, None)
            .unwrap()
            - 0.80)
            .abs()
            < 1e-5
    );
    let mut live = BTreeMap::new();
    live.insert(cutoff_target, 0.10);
    assert!(
        (g.resolve_param(cutoff_target, Some(&pins), Some(&live), None)
            .unwrap()
            - 0.50)
            .abs()
            < 1e-5
    );

    // Direct kernel wire-order determinism & range windowing check.
    let w_late = IncomingControlWire {
        wire_id: WireId::new(20).unwrap(),
        signal: 1.0,
        mode: CombineMode::Mul,
        amount: -0.5,
        range: Some((0.1, 0.9)),
        curve: WireCurve::SCurve,
    };
    let w_early = IncomingControlWire {
        wire_id: WireId::new(5).unwrap(),
        signal: 1.0,
        mode: CombineMode::Set,
        amount: 1.0,
        range: Some((0.2, 0.8)),
        curve: WireCurve::Exp,
    };
    // Sorted order: w_early sets to 0.8, then w_late multiplies by (1 - 0.5) -> 0.4.
    assert!((resolve_effective_param(0.0, None, None, &[w_late, w_early]) - 0.4).abs() < 1e-5);
}

#[test]
fn section_delta_inheritance_resolves_overrides_swaps_pins_and_rejects_cycles() {
    let mut project = Project::new("Delta Song");
    let sec_a = project.start_section;

    let kick = project
        .graph
        .insert_node("Kick", NodeBody::Euclidean(EuclidSpec::default()))
        .unwrap();
    let bass_a = project
        .graph
        .insert_node("Bass A", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let bass_b = project
        .graph
        .insert_node("Bass B", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let lead = project
        .graph
        .insert_node("Lead", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let harmony = project
        .graph
        .insert_node(
            "Chords",
            NodeBody::Curve(CurveSpec {
                domain: CurveDomain::Degrees,
                ..CurveSpec::default()
            }),
        )
        .unwrap();
    let macro_id = project
        .graph
        .insert_node("Filter Macro", NodeBody::Macro(MacroSpec::default()))
        .unwrap();
    let macro_val = ParamTarget::node(macro_id, MacroSpec::PARAM_VALUE);

    if let NodeBody::Section(s) = &mut project.graph.node_mut(sec_a).unwrap().body {
        s.bpm = Some(128.0);
        s.deltas.push(SectionDelta::pin(macro_val, 0.25));
    }
    project
        .graph
        .connect_wire(
            (sec_a, OutPort::Activate),
            (kick, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (sec_a, OutPort::Activate),
            (bass_a, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (harmony, OutPort::Out),
            (sec_a, InPort::HarmonyIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Section B inherits from Section A, suppresses Kick and Bass A, activates Bass B and Lead, overrides pin.
    let sec_b = project
        .graph
        .insert_node(
            "Chorus",
            NodeBody::Section(SectionSpec {
                bars: 8,
                bpm: None,
                time_signature: Some(TimeSignature::new(6, 8).unwrap()),
                scale: None,
                swing: Some(0.12),
                base_section: Some(sec_a),
                deltas: vec![SectionDelta::pin(macro_val, 0.85)],
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    project
        .graph
        .upsert_activation_wire(sec_b, kick, ActivationSpec::suppressed())
        .unwrap();
    project
        .graph
        .upsert_activation_wire(sec_b, bass_a, ActivationSpec::suppressed())
        .unwrap();
    project
        .graph
        .upsert_activation_wire(sec_b, bass_b, ActivationSpec::full())
        .unwrap();
    project
        .graph
        .upsert_activation_wire(sec_b, lead, ActivationSpec::full())
        .unwrap();

    assert!(project.validate().is_ok());
    let resolved = project.resolve_section(sec_b).unwrap();
    assert_eq!(resolved.bars, 8);
    assert_eq!(resolved.bpm, 128.0); // Inherited from sec_a!
    assert_eq!(resolved.time_signature, TimeSignature::new(6, 8).unwrap());
    assert!((resolved.swing - 0.12).abs() < 1e-6);
    assert_eq!(resolved.harmony_source, Some(harmony));
    assert_eq!(resolved.active_nodes, BTreeSet::from([bass_b, lead]));
    assert!((resolved.pins[&macro_val] - 0.85).abs() < 1e-6);

    // Cycle in base_section must be rejected by both resolve_section and validate().
    if let NodeBody::Section(s) = &mut project.graph.node_mut(sec_a).unwrap().body {
        s.base_section = Some(sec_b);
    }
    assert!(project.validate().is_err());
    assert!(project.resolve_section(sec_b).is_err());

    // Chain exceeding depth 8 must be rejected.
    if let NodeBody::Section(s) = &mut project.graph.node_mut(sec_a).unwrap().body {
        s.base_section = None;
    }
    let mut prev = sec_b;
    for i in 0..8 {
        prev = project
            .graph
            .insert_node(
                format!("Var {i}"),
                NodeBody::Section(SectionSpec {
                    base_section: Some(prev),
                    ..SectionSpec::default()
                }),
            )
            .unwrap();
    }
    // sec_a -> sec_b -> 8 children = depth 9 (> 8) -> rejected!
    assert!(project.validate().is_err());
}

#[test]
fn splice_and_dissolve_heal_wires_and_preserve_group_membership() {
    let mut project = Project::new("Splice Lab");
    let master = project.graph.master_bus_id().unwrap();

    let vco = project
        .graph
        .insert_node(
            "Osc",
            NodeBody::Vco(crate::rack::VcoModule {
                waveform: Waveform::Saw,
                ..Default::default()
            }),
        )
        .unwrap();
    let vca = project
        .graph
        .insert_node("VCA", NodeBody::Vca(Default::default()))
        .unwrap();
    let poly_gid = project
        .graph
        .create_group(
            "Lead Voice",
            GroupScope::poly_default(),
            BTreeSet::from([vco, vca]),
        )
        .unwrap();

    let orig_payload = WirePayload::Signal {
        mode: CombineMode::Add,
        amount: 0.75,
        range: Some((0.1, 0.9)),
        curve: WireCurve::SCurve,
    };
    let w_voice = project
        .graph
        .connect_wire((vco, OutPort::Out), (vca, InPort::AudioIn), orig_payload)
        .unwrap();
    project
        .graph
        .connect_wire(
            (vca, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Splice Filter inline between VCO and VCA inside the Poly group.
    let (flt, w1, w2) = project
        .splice_node(w_voice, "Filter", NodeBody::Filter(Default::default()))
        .unwrap();
    assert!(project.graph.wire(w_voice).is_none());
    assert!(project.graph.wire(w1).is_some());
    assert_eq!(project.graph.wire(w2).unwrap().payload, orig_payload);
    assert_eq!(project.graph.node(flt).unwrap().group, Some(poly_gid));
    assert!(project
        .graph
        .group(poly_gid)
        .unwrap()
        .members
        .contains(&flt));

    // Folded group proxying check (`effective_cluster_node`).
    project.graph.group_mut(poly_gid).unwrap().folded = true;
    assert_eq!(
        effective_cluster_node(&project.graph, flt, Some(master)),
        ClusterEndpoint::FoldedGroup(poly_gid)
    );
    assert_eq!(
        effective_cluster_node(&project.graph, flt, Some(vco)),
        ClusterEndpoint::Node(flt)
    );

    // Dissolve Filter (`X`) -> heals VCO -> VCA with exact original payload!
    let healed = project.dissolve_node(flt).unwrap();
    assert_eq!(healed.len(), 1);
    let healed_wire = project.graph.wire(healed[0]).unwrap();
    assert_eq!(healed_wire.from, (vco, OutPort::Out));
    assert_eq!(healed_wire.to, (vca, InPort::AudioIn));
    assert_eq!(healed_wire.payload, orig_payload);
    assert!(!project
        .graph
        .group(poly_gid)
        .unwrap()
        .members
        .contains(&flt));
    assert!(project.validate().is_ok());

    // Monotonic ID invariant: next inserted node never recycles `flt`'s NodeId.
    let after_id = project
        .graph
        .insert_node("Chorus", NodeBody::Chorus(Default::default()))
        .unwrap();
    assert!(after_id > flt);
}

#[test]
fn remove_node_protects_master_and_atomically_prunes_all_references() {
    let mut project = Project::new("Prune Test");
    let master = project.graph.master_bus_id().unwrap();
    assert!(project.remove_node(master).is_err());
    assert!(project.dissolve_node(master).is_err());
    // Cannot delete the sole Section.
    assert!(project.remove_node(project.start_section).is_err());

    let flt = project
        .graph
        .insert_node("Filter", NodeBody::Filter(Default::default()))
        .unwrap();
    let cutoff_target = ParamTarget::node(flt, ParamId(1));

    let notes = project
        .graph
        .insert_node(
            "Pattern",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan {
                    locks: vec![(cutoff_target, 0.8)],
                    ..NoteSpan::at_step(0, PitchSpec::degree(1))
                }],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    if let NodeBody::Section(sec) = &mut project.graph.node_mut(project.start_section).unwrap().body
    {
        sec.deltas.push(SectionDelta::mute_override(flt, true));
        sec.deltas.push(SectionDelta::pin(cutoff_target, 0.5));
    }
    let gid = project
        .graph
        .create_group("FX", GroupScope::Visual, BTreeSet::from([flt]))
        .unwrap();
    project
        .graph
        .pin_group_macro(gid, None, "Cutoff", flt, ParamId(1))
        .unwrap();
    project
        .graph
        .connect_wire(
            (flt, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    assert!(project.validate().is_ok());
    project.remove_node(flt).unwrap();

    // Every wire, group member, macro pin, section delta, and note lock referencing `flt` is gone!
    assert!(project.validate().is_ok());
    assert!(project.graph.group(gid).unwrap().members.is_empty());
    assert!(project.graph.group(gid).unwrap().macro_pins.is_empty());
    if let NodeBody::Notes(n) = &project.graph.node(notes).unwrap().body {
        assert!(n.events[0].locks.is_empty());
    }
    if let NodeBody::Section(s) = &project.graph.node(project.start_section).unwrap().body {
        assert!(s.deltas.is_empty());
    }
}

#[test]
fn validation_rejects_cycles_caps_and_unknown_json_fields_and_roundtrips_io() {
    let mut project = Project::new("Persistence Rig");
    project.meta.bpm = 134.0;
    project.meta.end_rule = EndRule::Stop;

    let vco = project
        .graph
        .insert_node("Bass VCO", NodeBody::Vco(Default::default()))
        .unwrap();
    let flt = project
        .graph
        .insert_node("Acid Filter", NodeBody::Filter(Default::default()))
        .unwrap();
    project
        .graph
        .connect_wire(
            (vco, OutPort::Out),
            (flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let gid = project
        .graph
        .create_group(
            "Acid Synth",
            GroupScope::Poly {
                voices: 4,
                legato: true,
                glide_ms: 45.0,
            },
            BTreeSet::from([vco, flt]),
        )
        .unwrap();
    project
        .graph
        .pin_group_macro(gid, None, "Cutoff", flt, ParamId(1))
        .unwrap();

    // Bounded atomic project save/load roundtrip via tempfile.
    let dir = tempfile::tempdir().unwrap();
    let proj_path = dir.path().join("song.cadence");
    save_project(&proj_path, &project).unwrap();
    let loaded = load_project(&proj_path).unwrap();
    assert_eq!(loaded, project);

    // SubgraphPreset extract -> save -> load -> insert roundtrip.
    let mut preset = SubgraphPreset::extract(
        &project.graph,
        "Acid Rig",
        Some("Synth".into()),
        &BTreeSet::from([vco, flt]),
    )
    .unwrap();
    preset.entry_port = Some((vco, InPort::ScoreIn));
    assert!(preset.validate().is_err());
    preset.entry_port = Some((vco, InPort::PitchCv));
    preset.exit_port = Some((flt, OutPort::Out));
    let preset_path = dir.path().join("acid-rig.json");
    save_preset(&preset_path, &preset).unwrap();
    let loaded_preset = load_preset(&preset_path).unwrap();
    assert_eq!(loaded_preset, preset);

    let inserted = project.graph.insert_preset(&loaded_preset).unwrap();
    assert_eq!(inserted.node_map.len(), 2);
    assert_eq!(inserted.group_map.len(), 1);
    assert!(project.validate().is_ok());

    // Strict #[serde(deny_unknown_fields)] rejection.
    let mut raw_val: serde_json::Value =
        serde_json::from_slice(&serialize_project_json(&project).unwrap()).unwrap();
    raw_val["unexpected_field"] = serde_json::json!(true);
    let mutated_bytes = serde_json::to_vec(&raw_val).unwrap();
    assert!(parse_project_json(&mutated_bytes).is_err());

    // Bus -> Bus cycle rejection.
    let bus_a = project
        .graph
        .insert_node("Bus A", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let bus_b = project
        .graph
        .insert_node("Bus B", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    project
        .graph
        .connect_wire(
            (bus_a, OutPort::Out),
            (bus_b, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    assert!(project
        .graph
        .connect_wire(
            (bus_b, OutPort::Out),
            (bus_a, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .is_err());

    // Poly voices > 32 rejection.
    assert!(project
        .graph
        .create_group(
            "Too Many Voices",
            GroupScope::Poly {
                voices: 33,
                legato: false,
                glide_ms: 0.0,
            },
            BTreeSet::new(),
        )
        .is_err());
}
