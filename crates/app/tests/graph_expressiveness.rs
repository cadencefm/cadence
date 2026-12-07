//! Full open-graph expressiveness, 5-dimension `Section Δ` inheritance, `Score` wire
//! sculpting & self-loop / `LoopBack` cluster geometry, sibling exhaustiveness across
//! every `NodeBody` / `TransformOp` / `WirePayload` / `ParamTarget`, and canonical
//! open-graph demo verification.

use cadence_app::radial::{element_menus, global_menus, menus, topology_menus};
use cadence_app::view::{AudioTelemetry, RadialAnchor};
use cadence_app::{
    solve_starfield, Action, App, CompassDir, KeySequence, KeyStep, MemoryHostIo, MidiSource,
    MidiTarget, MidiValueMode, ParamValueInput, PetalRole, RadialEffect,
};
use cadence_core::eval::{
    compile_execution_plan_with_context, walk_score, CompileContext, ControlEvalCtx,
};
use cadence_core::graph::demo::canonical_open_graph_project;
use cadence_core::graph::{
    score_wire_param_specs, ArpMode, AudioInSpec, BusRole, BusSpec, ChordVoicing, ClusterEndpoint,
    CurveSpec, EuclidSpec, EventRoute, GroupScope, InPort, MacroSpec, NodeBody, NoteSpan,
    NotesSpec, OutPort, ParamId, ParamTarget, PitchSpec, ScaleSpec, ScoreEdge, SectionDelta,
    SectionSpec, SplitSpec, TransformOp, TransposeMode, WirePayload, SCORE_PARAM_COUNT,
    SCORE_PARAM_PICKUP, SCORE_PARAM_TRANSITION,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::music::TimeSignature;
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};
use std::collections::BTreeSet;
use std::sync::Arc;

fn send_keys(app: &mut App, strokes: &[&str]) -> cadence_app::AppOutcome {
    let steps: Vec<_> = strokes.iter().copied().map(KeyStep::stroke).collect();
    let seq = KeySequence::from_steps(steps).expect("valid key sequence");
    app.handle_key_sequence(&seq)
}

fn fresh_app() -> App {
    App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")))
}

#[test]
fn score_wire_sculpting_self_loop_petal_and_non_overlapping_loopback_geometry() {
    let mut app = fresh_app();
    let sec_a = app.project().start_section;

    // Create Section B and connect A -> B (Next) and B -> A (LoopBack { repeats: 2 }).
    let sec_b = app
        .apply(Action::CreateNode {
            name: "Section B".into(),
            body: NodeBody::Section(SectionSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let w_fwd = app
        .apply(Action::ConnectWire {
            from: (sec_a, OutPort::Out),
            to: (sec_b, InPort::ScoreIn),
            payload: WirePayload::Score(ScoreEdge::next()),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let w_back = app
        .apply(Action::ConnectWire {
            from: (sec_b, OutPort::Out),
            to: (sec_a, InPort::ScoreIn),
            payload: WirePayload::Score(ScoreEdge::loop_back(2)),
        })
        .unwrap()
        .created_wire
        .unwrap();

    // 1. SmartWire::param_specs / read / write / mode switching for WirePayload::Score.
    assert_eq!(score_wire_param_specs().len(), 3);
    let score_rad =
        topology_menus::build_wire_sculpt_radial(app.project(), w_fwd, [640.0, 360.0]).unwrap();
    assert!(
        score_rad.petals.len() >= 4,
        "Score wire sculptor must expose Transition, Count, Pickup, and Unplug"
    );

    // Switch w_fwd from Next -> VoltaPass (index 2 -> norm 1.0), count = 3, pickup = -4 steps.
    app.apply(Action::SetParam {
        target: ParamTarget::wire(w_fwd, SCORE_PARAM_TRANSITION),
        value: ParamValueInput::Text("VoltaPass".into()),
    })
    .unwrap();
    app.apply(Action::SetParam {
        target: ParamTarget::wire(w_fwd, SCORE_PARAM_COUNT),
        value: ParamValueInput::Text("3".into()),
    })
    .unwrap();
    app.apply(Action::SetParam {
        target: ParamTarget::wire(w_fwd, SCORE_PARAM_PICKUP),
        value: ParamValueInput::Text("-4".into()),
    })
    .unwrap();
    assert_eq!(
        app.project().graph.wire(w_fwd).unwrap().payload,
        WirePayload::Score(ScoreEdge::volta(3).with_pickup(-4))
    );

    // Switch w_fwd back to Next.
    app.apply(Action::SetParam {
        target: ParamTarget::wire(w_fwd, SCORE_PARAM_TRANSITION),
        value: ParamValueInput::Text("Next".into()),
    })
    .unwrap();
    assert_eq!(
        app.project().graph.wire(w_fwd).unwrap().payload,
        WirePayload::Score(ScoreEdge::next().with_pickup(-4))
    );

    // 2. Section Sculpt Radial `Loop` petal (`Off` / `×2..×16`) creates, updates, and removes self-loop.
    app.commit_center(sec_a);
    send_keys(&mut app, &["e", "o", "k", "k", "k", "Esc"]); // Off -> ×2 -> ×3 -> ×4
    let self_wire = app
        .project()
        .graph
        .wires()
        .values()
        .find(|w| w.from == (sec_a, OutPort::Out) && w.to == (sec_a, InPort::ScoreIn))
        .copied()
        .expect("Section Loop petal must create a self-loop Score wire");
    assert_eq!(
        self_wire.payload,
        WirePayload::Score(ScoreEdge::loop_back(3)),
        "×4 passes corresponds to LoopBack {{ repeats: 3 }}"
    );

    // 3. Starfield solver surfaces self-loop AND separates backward LoopBack from forward Next!
    let solved = solve_starfield(app.project(), sec_a, app.starfield());
    let self_solved = solved
        .wires
        .iter()
        .find(|w| w.from == ClusterEndpoint::Node(sec_a) && w.to == ClusterEndpoint::Node(sec_a))
        .expect("Starfield solver must surface self-loop Score wire on Section");
    assert_eq!(self_solved.summary.as_deref(), Some("×4 ↩"));

    let fwd_solved = solved
        .wires
        .iter()
        .find(|w| w.wire_id == w_fwd)
        .expect("forward Next wire visible");
    let back_solved = solved
        .wires
        .iter()
        .find(|w| w.wire_id == w_back)
        .expect("backward LoopBack wire must NOT be buried under forward Next wire");
    let mid_dist = ((fwd_solved.midpoint[0] - back_solved.midpoint[0]).powi(2)
        + (fwd_solved.midpoint[1] - back_solved.midpoint[1]).powi(2))
    .sqrt();
    assert!(
        mid_dist > 12.0,
        "forward Next and backward LoopBack midpoints must separate cleanly, got dist={mid_dist}"
    );

    // Clearing via Backspace on Loop petal removes the self-loop cleanly.
    send_keys(&mut app, &["e", "o", "Backspace", "Esc"]);
    assert!(
        !app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from == (sec_a, OutPort::Out) && w.to == (sec_a, InPort::ScoreIn)),
        "Backspace on Section Loop petal must remove self-loop wire"
    );
}

#[test]
fn section_five_dimension_delta_inheritance_and_backspace_clear_to_inherit() {
    let mut app = fresh_app();
    let sec_a = app.project().start_section;

    // Set non-default project tempo & swing so inherited read is clearly distinct from 120 BPM / 0.0.
    app.apply(Action::SetTempo { bpm: 138.0 }).unwrap();
    app.apply(Action::SetSwing { swing: 0.22 }).unwrap();

    let notes = app
        .apply(Action::CreateNode {
            name: "Lead Notes".into(),
            body: NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))],
                ..NotesSpec::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let vco = app
        .apply(Action::CreateNode {
            name: "Lead VCO".into(),
            body: NodeBody::Vco(VcoModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let flt = app
        .apply(Action::CreateNode {
            name: "Lead Filter".into(),
            body: NodeBody::Filter(FilterModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let master = app.project().graph.master_bus_id().unwrap();
    app.apply(Action::ConnectWire {
        from: (sec_a, OutPort::Activate),
        to: (notes, InPort::ScoreActivate),
        payload: WirePayload::activate_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (notes, OutPort::Out),
        to: (vco, InPort::Events),
        payload: WirePayload::events_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (vco, OutPort::Out),
        to: (flt, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (flt, OutPort::Out),
        to: (master, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();

    let sec_b = app
        .apply(Action::CreateNode {
            name: "Bridge".into(),
            body: NodeBody::Section(SectionSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (sec_a, OutPort::Out),
        to: (sec_b, InPort::ScoreIn),
        payload: WirePayload::Score(ScoreEdge::next()),
    })
    .unwrap();

    // Dim 1: base_section via Action + radial picker.
    let base_rad = menus::build_section_base_picker_radial(
        app.project(),
        sec_b,
        RadialAnchor::Cluster([0.0, 0.0]),
    )
    .unwrap();
    assert!(base_rad.petals.iter().any(|p| matches!(
        p.role,
        PetalRole::Action(RadialEffect::SetSectionBase {
            base_section: Some(id),
            ..
        }) if id == sec_a
    )));
    app.apply(Action::SetSectionBase {
        section: sec_b,
        base_section: Some(sec_a),
    })
    .unwrap();

    // Dim 2: Inherited BPM & Swing display & sculpt from 138.0 / 0.22 (NOT 120.0 / 0.0)!
    app.commit_center(sec_b);
    let tel = AudioTelemetry::default();
    send_keys(&mut app, &["e"]);
    let view = app.workspace_view(&tel);
    let rad_view = view.radial.expect("Section sculpt radial open");
    let bpm_petal = rad_view
        .petals
        .iter()
        .find(|p| p.label == "BPM")
        .expect("BPM petal present");
    assert_eq!(
        bpm_petal.value_label.as_deref(),
        Some("138.0 BPM"),
        "inherited Section BPM must display resolved 138.0 BPM, not 120.0"
    );
    let swing_petal = rad_view
        .petals
        .iter()
        .find(|p| p.label == "Swing")
        .expect("Swing petal present");
    assert_eq!(swing_petal.value_label.as_deref(), Some("0.22"));

    // Nudge BPM up by 1 step (+0.5 BPM) -> overrides to 138.5 BPM!
    send_keys(&mut app, &["t", "k"]);
    let NodeBody::Section(sec_b_spec) = &app.project().graph.node(sec_b).unwrap().body else {
        panic!("expected Section");
    };
    assert_eq!(sec_b_spec.bpm, Some(138.5));

    // Backspace clears override cleanly back to None (inherit)!
    send_keys(&mut app, &["Backspace", "Esc"]);
    let NodeBody::Section(sec_b_spec) = &app.project().graph.node(sec_b).unwrap().body else {
        panic!("expected Section");
    };
    assert_eq!(
        sec_b_spec.bpm, None,
        "Backspace on overridden Section BPM must clear back to None (inherit)"
    );

    // Dim 3: Key (root + scale) & Meter overrides + Backspace clear.
    app.apply(Action::SetSectionKey {
        section: sec_b,
        scale: Some(ScaleSpec::from_named(62, "dorian").unwrap()),
    })
    .unwrap();
    app.apply(Action::SetSectionMeter {
        section: sec_b,
        time_signature: Some(TimeSignature {
            numerator: 5,
            denominator: 4,
        }),
    })
    .unwrap();
    let res = app.project().resolve_section(sec_b).unwrap();
    assert_eq!(res.scale.root_midi, 62);
    assert_eq!(res.scale.id(), "dorian");
    assert_eq!(
        res.time_signature,
        TimeSignature {
            numerator: 5,
            denominator: 4
        }
    );

    // Clear Meter via Section radial Backspace!
    send_keys(&mut app, &["e", "m", "Backspace", "Esc"]);
    let NodeBody::Section(sec_b_spec) = &app.project().graph.node(sec_b).unwrap().body else {
        panic!("expected Section");
    };
    assert_eq!(sec_b_spec.time_signature, None);

    // Dim 4: Section pins (add, update idempotently, clear).
    let cutoff_t = ParamTarget::node(flt, ParamId(1));
    app.apply(Action::SetSectionDelta {
        section: sec_b,
        delta: SectionDelta::pin(cutoff_t, 0.30),
        remove: false,
    })
    .unwrap();
    app.apply(Action::SetSectionDelta {
        section: sec_b,
        delta: SectionDelta::pin(cutoff_t, 0.80),
        remove: false,
    })
    .unwrap();
    let res = app.project().resolve_section(sec_b).unwrap();
    assert!((res.pins[&cutoff_t] - 0.80).abs() < 1e-6);

    // Dim 5: Section mute_overrides (mute notes in sec_b -> sec_b emits 0 events while sec_a emits events!).
    app.apply(Action::SetSectionDelta {
        section: sec_b,
        delta: SectionDelta::mute_override(notes, true),
        remove: false,
    })
    .unwrap();
    let res = app.project().resolve_section(sec_b).unwrap();
    assert_eq!(res.mute_overrides.get(&notes), Some(&true));

    let plan =
        compile_execution_plan_with_context(app.project(), None, 48_000, &CompileContext::empty())
            .unwrap();
    let sec_a_span = &plan.timeline.spans[0];
    let sec_b_span = &plan.timeline.spans[1];
    let events_in_a: usize = (sec_a_span.start_step as usize..sec_a_span.end_step as usize)
        .map(|s| {
            let (lo, hi) = plan.score.step_ranges[s];
            (hi - lo) as usize
        })
        .sum();
    let events_in_b: usize = (sec_b_span.start_step as usize..sec_b_span.end_step as usize)
        .map(|s| {
            let (lo, hi) = plan.score.step_ranges[s];
            (hi - lo) as usize
        })
        .sum();
    assert!(events_in_a > 0, "Section A must emit Lead Notes events");
    assert_eq!(
        events_in_b, 0,
        "Section B mute_override must silence Lead Notes in Section B"
    );

    // Clear mute_override cleanly.
    app.apply(Action::SetSectionDelta {
        section: sec_b,
        delta: SectionDelta::mute_override(notes, false),
        remove: true,
    })
    .unwrap();
    assert!(app
        .project()
        .resolve_section(sec_b)
        .unwrap()
        .mute_overrides
        .is_empty());
}

#[test]
fn open_graph_radials_euclid_pitch_note_locks_poly_controls_and_rename() {
    let mut app = fresh_app();
    let sec = app.project().start_section;
    let master = app.project().graph.master_bus_id().unwrap();

    // 1. All 16 TransformOp variants + Split exposed in `i` Splice & `a` Attach (`Events`).
    let notes = app
        .apply(Action::CreateNode {
            name: "Seq".into(),
            body: NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))],
                ..NotesSpec::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let vco = app
        .apply(Action::CreateNode {
            name: "VCO".into(),
            body: NodeBody::Vco(VcoModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let flt = app
        .apply(Action::CreateNode {
            name: "Filter".into(),
            body: NodeBody::Filter(FilterModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let ev_wire = app
        .apply(Action::ConnectWire {
            from: (notes, OutPort::Out),
            to: (vco, InPort::Events),
            payload: WirePayload::events_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let aud_wire = app
        .apply(Action::ConnectWire {
            from: (vco, OutPort::Out),
            to: (flt, InPort::AudioIn),
            payload: WirePayload::signal_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (flt, OutPort::Out),
        to: (master, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();

    // Helper recursively collecting labels across composable sub-rings while enforcing <= 8 petals per ring.
    fn collect_ring_labels(
        project: &cadence_core::graph::Project,
        rad: &cadence_app::RadialSession,
    ) -> Vec<String> {
        assert!(
            rad.petals.len() <= cadence_app::MAX_RADIAL_PETALS,
            "Radial '{}' exceeded MAX_RADIAL_PETALS ({}): {}",
            rad.title,
            cadence_app::MAX_RADIAL_PETALS,
            rad.petals.len()
        );
        let mut labels = Vec::new();
        for p in &rad.petals {
            labels.push(p.label.clone());
            if let PetalRole::Action(RadialEffect::PushSubRing(sub)) = &p.role {
                let child = topology_menus::build_subring(project, sub.clone(), rad.anchor);
                labels.extend(collect_ring_labels(project, &child));
            }
        }
        labels
    }

    let ev_splice =
        topology_menus::build_splice_radial(app.project(), ev_wire, [0.0, 0.0]).unwrap();
    let ev_attach = topology_menus::build_attach_sector_radial(
        app.project(),
        notes,
        CompassDir::East,
        RadialAnchor::Cluster([0.0, 0.0]),
    )
    .unwrap();
    let ev_splice_labels = collect_ring_labels(app.project(), &ev_splice);
    let ev_attach_labels = collect_ring_labels(app.project(), &ev_attach);
    let expected_events_labels = [
        "Transpose",
        "Fold",
        "Arp",
        "Follow",
        "Velocity",
        "TimeScale",
        "Swing",
        "Rotate",
        "Reverse",
        "Ratchet",
        "Degrade",
        "Every",
        "Mask",
        "Shape",
        "Concat",
        "Stack",
        "Split",
    ];
    for lbl in expected_events_labels {
        assert!(
            ev_splice_labels.iter().any(|l| l == lbl),
            "Events splice radial (+ sub-rings) missing {lbl}"
        );
        assert!(
            ev_attach_labels.iter().any(|l| l == lbl),
            "Events East attach radial (+ sub-rings) missing {lbl}"
        );
    }

    // AudioIn in West Audio attach; Return Bus in Audio splice & East Audio attach (via composable sub-rings).
    let aud_west = topology_menus::build_attach_sector_radial(
        app.project(),
        flt,
        CompassDir::West,
        RadialAnchor::Cluster([0.0, 0.0]),
    )
    .unwrap();
    let aud_west_labels = collect_ring_labels(app.project(), &aud_west);
    assert!(aud_west_labels.iter().any(|l| l == "AudioIn"));
    assert!(aud_west_labels.iter().any(|l| l == "Split"));
    let aud_splice =
        topology_menus::build_splice_radial(app.project(), aud_wire, [0.0, 0.0]).unwrap();
    assert!(collect_ring_labels(app.project(), &aud_splice)
        .iter()
        .any(|l| l == "Return Bus"));
    let aud_east = topology_menus::build_attach_sector_radial(
        app.project(),
        flt,
        CompassDir::East,
        RadialAnchor::Cluster([0.0, 0.0]),
    )
    .unwrap();
    assert!(collect_ring_labels(app.project(), &aud_east)
        .iter()
        .any(|l| l == "Return Bus"));

    // 2. `w` on Hub opens Connect Existing Node Picker for both sources and targets.
    let picker = topology_menus::build_hub_wire_picker_radial(
        app.project(),
        sec,
        RadialAnchor::Cluster([0.0, 0.0]),
    );
    assert!(
        picker.petals.iter().any(|p| matches!(
            p.role,
            PetalRole::Action(RadialEffect::ConnectHubTarget { target, .. }) if target == notes
        )),
        "Hub wire picker on Section must offer connecting existing Notes generator"
    );

    // 3. EuclidSpec.pitch sculpting (Midi, Degree, Trigger) + compilation honors it.
    let euclid = app
        .apply(Action::CreateNode {
            name: "Euclid".into(),
            body: NodeBody::Euclidean(EuclidSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (sec, OutPort::Activate),
        to: (euclid, InPort::ScoreActivate),
        payload: WirePayload::activate_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (euclid, OutPort::Out),
        to: (vco, InPort::Events),
        payload: WirePayload::events_default(),
    })
    .unwrap();
    app.apply(Action::SetParam {
        target: ParamTarget::node(euclid, EuclidSpec::PARAM_PITCH_MODE),
        value: ParamValueInput::Text("MIDI".into()),
    })
    .unwrap();
    app.apply(Action::SetParam {
        target: ParamTarget::node(euclid, EuclidSpec::PARAM_PITCH_VALUE),
        value: ParamValueInput::Text("50".into()),
    })
    .unwrap();
    assert!(matches!(
        app.project().graph.node(euclid).unwrap().body,
        NodeBody::Euclidean(EuclidSpec {
            pitch: PitchSpec::Midi(50),
            ..
        })
    ));
    let plan_eu =
        compile_execution_plan_with_context(app.project(), None, 48_000, &CompileContext::empty())
            .unwrap();
    assert!(
        plan_eu.score.events.iter().any(|e| e.midi == 50),
        "compiled Euclidean events must honor sculpted MIDI pitch 50"
    );
    app.apply(Action::SetEuclidPitch {
        node: euclid,
        pitch: PitchSpec::Degree {
            degree: 5,
            accidental: 0,
            octave: 0,
            chord: ChordVoicing::Single,
        },
    })
    .unwrap();
    let plan_deg =
        compile_execution_plan_with_context(app.project(), None, 48_000, &CompileContext::empty())
            .unwrap();
    assert!(
        plan_deg.score.events.iter().any(|e| e.midi == 67),
        "C minor degree 5 must compile to MIDI 67 (G4)"
    );

    // 4. Notes Degrees, Triggers & Per-Hit ParamLocks via Action + radial (+ sub-rings) + compile verification.
    let note_rad = element_menus::build_note_sculpt_radial(
        notes,
        0,
        PitchSpec::Midi(60),
        RadialAnchor::Cluster([0.0, 0.0]),
    );
    let note_labels = collect_ring_labels(app.project(), &note_rad);
    assert!(note_labels.iter().any(|l| l == "Pitch Mode"));
    assert!(note_labels.iter().any(|l| l == "Scale Degree"));
    assert!(note_labels.iter().any(|l| l == "Param Locks"));

    let grp = app
        .apply(Action::WrapGroup {
            name: "Lead Synth".into(),
            scope: GroupScope::Poly {
                voices: 4,
                legato: false,
                glide_ms: 0.0,
            },
            members: BTreeSet::from([vco, flt]),
        })
        .unwrap()
        .created_group
        .unwrap();

    app.apply(Action::SetNotePitch {
        node: notes,
        step: 0,
        old_pitch: Some(PitchSpec::Midi(60)),
        pitch: PitchSpec::Degree {
            degree: 3,
            accidental: 0,
            octave: 0,
            chord: ChordVoicing::Triad,
        },
    })
    .unwrap();
    let cutoff_t = ParamTarget::node(flt, ParamId(1));
    app.apply(Action::SetNoteParamLock {
        node: notes,
        step: 0,
        pitch: None,
        target: cutoff_t,
        norm: Some(0.85),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (sec, OutPort::Activate),
        to: (notes, InPort::ScoreActivate),
        payload: WirePayload::activate_default(),
    })
    .unwrap();
    let plan_locks =
        compile_execution_plan_with_context(app.project(), None, 48_000, &CompileContext::empty())
            .unwrap();
    assert!(
        !plan_locks.score.locks.is_empty(),
        "eval/compile.rs must emit per-hit ParamLocks onto compiled ScoreWindow"
    );
    // Clear ParamLock cleanly.
    app.apply(Action::SetNoteParamLock {
        node: notes,
        step: 0,
        pitch: None,
        target: cutoff_t,
        norm: None,
    })
    .unwrap();
    let NodeBody::Notes(ns) = &app.project().graph.node(notes).unwrap().body else {
        panic!("expected Notes");
    };
    assert!(ns.events[0].locks.is_empty());

    // 5. GroupScope::Poly controls in `z` Group Radial (`Poly >` sub-ring) + Action::SetGroupScope.
    app.commit_center(vco);
    let grp_rad = global_menus::build_group_radial(
        app.project(),
        vco,
        ClusterEndpoint::Node(vco),
        None,
        RadialAnchor::Cluster([0.0, 0.0]),
    );
    let grp_labels = collect_ring_labels(app.project(), &grp_rad);
    assert!(grp_labels.iter().any(|l| l == "Poly Voices"));
    assert!(grp_labels.iter().any(|l| l == "Alloc Policy"));
    assert!(grp_labels.iter().any(|l| l == "Glide"));
    assert!(grp_labels.iter().any(|l| l == "Rename Group"));

    send_keys(&mut app, &["z", "v", "k", "k", "o", "k", "Esc", "Esc"]);
    let GroupScope::Poly { voices, legato, .. } = app.project().graph.group(grp).unwrap().scope
    else {
        panic!("expected Poly group");
    };
    assert_eq!(voices, 6);
    assert!(legato);

    // 6. Inline RenameGroup & RenameNode via RadialSession.value_input (zero view/mod.rs edits!).
    send_keys(&mut app, &["z", "r"]);
    // Clear existing "Lead Synth" (10 chars) and type "Acid Poly" + Enter.
    for _ in 0..12 {
        send_keys(&mut app, &["Backspace"]);
    }
    send_keys(&mut app, &["A", "c", "i", "d", "Enter"]);
    assert_eq!(app.project().graph.group(grp).unwrap().name, "Acid");

    app.apply(Action::RenameNode {
        node: vco,
        name: "Saw Osc".into(),
    })
    .unwrap();
    assert_eq!(app.project().graph.node(vco).unwrap().name, "Saw Osc");
}

#[test]
fn sibling_exhaustiveness_all_node_bodies_transforms_wires_midi_and_delete_pruning() {
    let mut app = fresh_app();
    let sec = app.project().start_section;
    let master = app.project().graph.master_bus_id().unwrap();

    // Every NodeBody variant (including Split, AudioIn, BusRole::Return) + ALL 16 TransformOps!
    let all_bodies: Vec<(&str, NodeBody)> = vec![
        ("Section Extra", NodeBody::Section(SectionSpec::default())),
        ("Notes", NodeBody::Notes(NotesSpec::default())),
        ("Euclidean", NodeBody::Euclidean(EuclidSpec::default())),
        ("Curve", NodeBody::Curve(CurveSpec::default())),
        ("Macro", NodeBody::Macro(MacroSpec::default())),
        ("Split", NodeBody::Split(SplitSpec::default())),
        ("VCO", NodeBody::Vco(VcoModule::default())),
        ("Sampler", NodeBody::Sampler(SamplerModule::default())),
        ("Noise", NodeBody::Noise(NoiseModule::default())),
        ("AudioIn", NodeBody::AudioIn(AudioInSpec::default())),
        ("Env", NodeBody::Env(EnvModule::default())),
        ("LFO", NodeBody::Lfo(LfoModule::default())),
        ("Filter", NodeBody::Filter(FilterModule::default())),
        ("Drive", NodeBody::Drive(DriveModule::default())),
        ("LoFi", NodeBody::LoFi(LoFiModule::default())),
        ("Resonator", NodeBody::Resonator(ResonatorModule::default())),
        ("VCA", NodeBody::Vca(VcaModule::default())),
        ("EQ", NodeBody::Eq(EqPatch::default())),
        (
            "Compressor",
            NodeBody::Compressor(CompressorPatch::default()),
        ),
        ("Limiter", NodeBody::Limiter(LimiterPatch::default())),
        ("Chorus", NodeBody::Chorus(ChorusPatch::default())),
        ("Delay", NodeBody::Delay(DelayPatch::default())),
        ("Reverb", NodeBody::Reverb(ReverbPatch::default())),
        ("Group Bus", NodeBody::Bus(BusSpec::group())),
        ("Return Bus", NodeBody::Bus(BusSpec::aux_return())),
        // All 16 TransformOp variants:
        (
            "Tx Transpose",
            NodeBody::Transform(TransformOp::Transpose {
                amount: 3,
                mode: TransposeMode::Semitones,
            }),
        ),
        (
            "Tx Fold",
            NodeBody::Transform(TransformOp::Fold {
                low_midi: 48,
                high_midi: 72,
            }),
        ),
        (
            "Tx Arp",
            NodeBody::Transform(TransformOp::Arp {
                mode: ArpMode::Up,
                rate_div: 2,
                octaves: 2,
                gate: 0.75,
            }),
        ),
        (
            "Tx Follow",
            NodeBody::Transform(TransformOp::Follow { voice_lead: true }),
        ),
        (
            "Tx Velocity",
            NodeBody::Transform(TransformOp::Velocity { scale: 1.2 }),
        ),
        (
            "Tx TimeScale",
            NodeBody::Transform(TransformOp::TimeScale { num: 2, den: 1 }),
        ),
        (
            "Tx Swing",
            NodeBody::Transform(TransformOp::Swing { amount: 0.12 }),
        ),
        (
            "Tx Rotate",
            NodeBody::Transform(TransformOp::Rotate { steps: 2 }),
        ),
        ("Tx Reverse", NodeBody::Transform(TransformOp::Reverse)),
        (
            "Tx Ratchet",
            NodeBody::Transform(TransformOp::Ratchet {
                count: 3,
                decay: -0.1,
            }),
        ),
        (
            "Tx Degrade",
            NodeBody::Transform(TransformOp::Degrade {
                prob: 0.85,
                seed: 7,
            }),
        ),
        (
            "Tx Every",
            NodeBody::Transform(TransformOp::Every {
                period: 4,
                cycle_hit: 4,
                op: Box::new(TransformOp::Reverse),
            }),
        ),
        ("Tx Mask", NodeBody::Transform(TransformOp::Mask)),
        ("Tx Shape", NodeBody::Transform(TransformOp::Shape)),
        ("Tx Concat", NodeBody::Transform(TransformOp::Concat)),
        ("Tx Stack", NodeBody::Transform(TransformOp::Stack)),
        (
            "Tx Extract Rhythm",
            NodeBody::Transform(TransformOp::ExtractRhythm { pitch_midi: 60 }),
        ),
        (
            "Tx Extract Contour",
            NodeBody::Transform(TransformOp::ExtractContour { anchor_midi: 60 }),
        ),
        (
            "Variation",
            NodeBody::Variation(cadence_core::graph::VariationSpec::default()),
        ),
    ];
    assert_eq!(all_bodies.len(), 44);

    let mut created_ids = Vec::new();
    for (idx, (name, body)) in all_bodies.into_iter().enumerate() {
        let nid = app
            .apply(Action::CreateNode {
                name: name.into(),
                body,
                group: None,
            })
            .unwrap()
            .created_node
            .unwrap();
        created_ids.push(nid);

        // Sculpt radial builds cleanly and first parameter (if any) sculpts, MIDI-binds, and resolves live.
        let rad = menus::build_node_sculpt_radial(
            app.project(),
            nid,
            RadialAnchor::Cluster([640.0, 360.0]),
            None,
        )
        .expect("node sculpt radial");
        assert!(!rad.petals.is_empty());

        let first_param = app
            .project()
            .graph
            .node(nid)
            .unwrap()
            .body
            .param_specs()
            .first()
            .copied();
        if let Some(spec) = first_param {
            let target = ParamTarget::node(nid, spec.id);
            app.apply(Action::SetParam {
                target,
                value: ParamValueInput::Norm(0.5),
            })
            .unwrap();
            assert!(app.read_param_norm(target).is_some());

            // Live resolution via ControlEvalCtx
            let ctx = ControlEvalCtx::at_song_step(0.0, 120.0);
            let _ = cadence_core::eval::resolve_target_norm(&app.project().graph, target, &ctx);

            // MIDI Learn bind + unbind on ParamTarget
            let src = MidiSource::Cc {
                channel: Some((idx % 16) as u8),
                cc: ((idx * 3) % 120) as u8,
            };
            app.apply(Action::BindMidi {
                source: src,
                mode: MidiValueMode::Absolute,
                target: MidiTarget::param(target),
            })
            .unwrap();
            let bind_id = app.midi().bindings.last().unwrap().id;
            app.apply(Action::UnbindMidi { id: bind_id }).unwrap();
        }
    }

    // Exercise ALL 4 WirePayloads (`Signal`, `Events`, `Score`, `Activate`) + wire ParamTarget sculpting.
    let sec2 = created_ids[0];
    let notes = created_ids[1];
    let split = created_ids[5];
    let vco = created_ids[6];
    let audio_in = created_ids[9];
    let flt = created_ids[12];
    let ret_bus = created_ids[24];

    let w_score = app
        .apply(Action::ConnectWire {
            from: (sec, OutPort::Out),
            to: (sec2, InPort::ScoreIn),
            payload: WirePayload::Score(ScoreEdge::next()),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let w_act = app
        .apply(Action::ConnectWire {
            from: (sec, OutPort::Activate),
            to: (notes, InPort::ScoreActivate),
            payload: WirePayload::activate_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let w_ev = app
        .apply(Action::ConnectWire {
            from: (split, OutPort::Out),
            to: (vco, InPort::Events),
            payload: WirePayload::Events(EventRoute::single_pad(36).with_choke_group(Some(1))),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let w_sig = app
        .apply(Action::ConnectWire {
            from: (audio_in, OutPort::Out),
            to: (ret_bus, InPort::AudioIn),
            payload: WirePayload::signal_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let _ = app
        .apply(Action::ConnectWire {
            from: (ret_bus, OutPort::Out),
            to: (master, InPort::AudioIn),
            payload: WirePayload::signal_default(),
        })
        .unwrap();

    for wid in [w_score, w_act, w_ev, w_sig] {
        let specs = app.project().graph.wire(wid).unwrap().param_specs();
        assert!(!specs.is_empty(), "wire {wid} must expose param_specs");
        let wt = ParamTarget::wire(wid, specs[0].id);
        app.apply(Action::SetParam {
            target: wt,
            value: ParamValueInput::Norm(0.5),
        })
        .unwrap();
        assert!(app.read_param_norm(wt).is_some());
    }

    // Attach group, Section pin, Section mute_override, and MIDI binding to `flt`, then verify
    // non-healing `DeleteNode` atomically prunes ALL references!
    let w_vco_flt = app
        .apply(Action::ConnectWire {
            from: (vco, OutPort::Out),
            to: (flt, InPort::AudioIn),
            payload: WirePayload::signal_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let w_flt_master = app
        .apply(Action::ConnectWire {
            from: (flt, OutPort::Out),
            to: (master, InPort::AudioIn),
            payload: WirePayload::signal_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    let grp_id = app
        .apply(Action::WrapGroup {
            name: "Delete Test Group".into(),
            scope: GroupScope::Visual,
            members: BTreeSet::from([vco, flt]),
        })
        .unwrap()
        .created_group
        .unwrap();
    let flt_cutoff = ParamTarget::node(flt, ParamId(1));
    app.apply(Action::SetSectionDelta {
        section: sec,
        delta: SectionDelta::pin(flt_cutoff, 0.7),
        remove: false,
    })
    .unwrap();
    app.apply(Action::SetSectionDelta {
        section: sec,
        delta: SectionDelta::mute_override(flt, true),
        remove: false,
    })
    .unwrap();
    app.apply(Action::BindMidi {
        source: MidiSource::Cc {
            channel: Some(0),
            cc: 74,
        },
        mode: MidiValueMode::Absolute,
        target: MidiTarget::param(flt_cutoff),
    })
    .unwrap();

    // Non-healing DeleteNode (unlike DissolveNode, does NOT heal vco -> master!).
    app.apply(Action::DeleteNode { node: flt }).unwrap();
    assert!(app.project().graph.node(flt).is_none());
    assert!(app.project().graph.wire(w_vco_flt).is_none());
    assert!(app.project().graph.wire(w_flt_master).is_none());
    assert!(
        !app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from.0 == vco && w.to.0 == master),
        "non-healing DeleteNode must NOT heal upstream -> downstream wires"
    );
    assert!(!app
        .project()
        .graph
        .group(grp_id)
        .unwrap()
        .members
        .contains(&flt));
    let res_sec = app.project().resolve_section(sec).unwrap();
    assert!(!res_sec.pins.contains_key(&flt_cutoff));
    assert!(!res_sec.mute_overrides.contains_key(&flt));
    assert!(
        !app.midi()
            .bindings
            .iter()
            .any(|b| b.target == MidiTarget::param(flt_cutoff)),
        "DeleteNode must prune MIDI bindings referencing the deleted node"
    );
    app.project()
        .validate()
        .expect("graph remains valid after DeleteNode");
}

#[test]
fn canonical_open_graph_demo_validates_and_compiles_with_all_features() {
    let project = canonical_open_graph_project();
    project
        .validate()
        .expect("canonical demo validates cleanly");

    let timeline = walk_score(&project).expect("walk canonical score");
    // Intro -> Verse(1/3) -> Turnaround -> Verse(2/3) -> Chorus(1/2) -> Bridge Delta -> Verse(3/3) -> Chorus(2/2) -> Coda
    assert_eq!(timeline.spans.len(), 9);
    assert_eq!(timeline.spans[0].section_name, "Intro");
    assert_eq!(timeline.spans[1].section_name, "Verse");
    assert_eq!(timeline.spans[1].pass_index, 1);
    assert_eq!(timeline.spans[1].pass_total, 3);
    assert_eq!(timeline.spans[2].section_name, "Turnaround");
    assert_eq!(timeline.spans[3].section_name, "Verse");
    assert_eq!(timeline.spans[3].pass_index, 2);
    assert_eq!(timeline.spans[4].section_name, "Chorus");
    assert_eq!(timeline.spans[4].pass_index, 1);
    assert_eq!(timeline.spans[5].section_name, "Bridge Delta");
    assert!((timeline.spans[5].bpm - 128.0).abs() < 1e-6);
    assert_eq!(
        timeline.spans[5].time_signature,
        TimeSignature {
            numerator: 3,
            denominator: 4
        }
    );
    assert_eq!(timeline.spans[5].capo, 3);
    assert!(!timeline.spans[5].pins.is_empty());
    assert!(!timeline.spans[5].mute_overrides.is_empty());
    assert!(!timeline.spans[5].phase_offsets.is_empty());
    assert!(!timeline.spans[5].transposes.is_empty());
    assert_eq!(timeline.spans[6].section_name, "Verse");
    assert_eq!(timeline.spans[6].pass_index, 3);
    assert_eq!(timeline.spans[7].section_name, "Chorus");
    assert_eq!(timeline.spans[7].pass_index, 2);
    assert_eq!(timeline.spans[8].section_name, "Coda");

    // Verify all BusRoles (Group, Return, Master), Split, Poly group, Macro, TransformOp present.
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| matches!(n.body, NodeBody::Split(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| matches!(n.body, NodeBody::Macro(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| matches!(n.body, NodeBody::Transform(_))));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| matches!(&n.body, NodeBody::Bus(b) if b.role == BusRole::Group)));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| matches!(&n.body, NodeBody::Bus(b) if b.role == BusRole::Return)));
    assert!(project
        .graph
        .nodes()
        .values()
        .any(|n| matches!(&n.body, NodeBody::Bus(b) if b.role == BusRole::Master)));
    assert!(project
        .graph
        .groups()
        .values()
        .any(|g| matches!(g.scope, GroupScope::Poly { .. })));

    let plan =
        compile_execution_plan_with_context(&project, None, 48_000, &CompileContext::empty())
            .expect("canonical demo compiles cleanly");
    assert!(!plan.score.events.is_empty());
    assert!(!plan.score.locks.is_empty());
    assert!(!plan.send_wires.is_empty());
}

#[test]
fn section_variation_attach_roadmap_flags_and_activate_wire_radial_sculpting() {
    let mut app = App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")));
    let start_sec = app.project().start_section;
    app.commit_center(start_sec);

    // 1. One-click `+ Δ Variation Section` attach South (`a -> j -> v`) creates child with
    //    `base_section == Some(start_sec)` and wires `ScoreTransition::Next` from parent -> child.
    let before_count = app.project().graph.nodes().len();
    send_keys(&mut app, &["a", "j", "v"]);
    assert_eq!(app.project().graph.nodes().len(), before_count + 1);
    let var_sec = app
        .nav()
        .focus
        .as_node()
        .expect("focused on newly created variation section");
    let var_node = app.project().graph.node(var_sec).expect("variation node");
    assert!(var_node.name.ends_with('Δ'));
    match &var_node.body {
        NodeBody::Section(sec) => assert_eq!(sec.base_section, Some(start_sec)),
        other => panic!("expected Section, got {other:?}"),
    }
    assert!(app.project().graph.wires().values().any(|w| {
        w.from == (start_sec, OutPort::Out)
            && w.to == (var_sec, InPort::ScoreIn)
            && matches!(w.payload, WirePayload::Score(e) if e.transition == cadence_core::graph::ScoreTransition::Next)
    }));

    // 2. Toggle `§ Segno`, `⊕ Coda`, and `◆ Fine` roadmap flags via Section `e -> d -> s/c/f`.
    app.commit_center(var_sec);
    send_keys(&mut app, &["e", "d", "s"]);
    send_keys(&mut app, &["e", "d", "c"]);
    send_keys(&mut app, &["e", "d", "f"]);
    match &app.project().graph.node(var_sec).unwrap().body {
        NodeBody::Section(sec) => {
            assert!(sec.is_segno);
            assert!(sec.is_coda);
            assert!(sec.is_fine);
        }
        _ => unreachable!(),
    }

    // 3. `w` Wire Sculptor on a `WirePayload::Activate` wire exposes Win Start/End, Phase, Transpose, Pass, State.
    let notes_id = app
        .apply(Action::CreateNode {
            name: "Lead".into(),
            body: NodeBody::Notes(NotesSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let act_wire = app
        .apply(Action::ConnectWire {
            from: (start_sec, OutPort::Activate),
            to: (notes_id, InPort::ScoreActivate),
            payload: WirePayload::activate_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    app.commit_center(start_sec);
    app.set_focus(ClusterEndpoint::Node(notes_id));
    send_keys(&mut app, &["w"]);
    let view = app.workspace_view(&AudioTelemetry::default());
    let rad = view.radial.expect("Activate wire radial open");
    let labels: Vec<&str> = rad.petals.iter().map(|p| p.label.as_str()).collect();
    assert!(labels.contains(&"Win Start"));
    assert!(labels.contains(&"Win End"));
    assert!(labels.contains(&"Phase"));
    assert!(labels.contains(&"Transpose"));
    assert!(labels.contains(&"Pass"));
    assert!(labels.contains(&"State"));
    // Sculpt `Transpose` (`t` -> `k` -> `Enter`) directly on the Activate wire.
    send_keys(&mut app, &["t", "k", "Enter", "Esc"]);
    match app.project().graph.wire(act_wire).unwrap().payload {
        WirePayload::Activate(act) => assert!(act.transpose_semitones > 0),
        other => panic!("expected Activate wire, got {other:?}"),
    }
}
