//! Integration tests for inline vs standalone Bank node lifecycles, automatic unnamed-node
//! garbage collection, `Variation` and `Placement.exceptions`, `TransformOp::{Velocity, Control}`,
//! transform bypass, and per-note control warning diagnostics.
use super::common::empty_app;
use cadence_app::view::DeckView;
use cadence_app::workflow::SoundChoice;
use cadence_app::StudioCommand;
use cadence_app::{ChainSite, EditScope, KeyStep, PlacedSound};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{
    ContextMode, NodeBody, PhaseMode, TransformOp, ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::mixer::RackRole;
use cadence_core::music::NoteEvent;
use cadence_core::params::{InstrumentParam, ValueMode};
use cadence_core::rack::RackTemplate;
use cadence_core::runtime::AudioSnapshot;

#[test]
fn inline_unnamed_creation_vs_bank_named_creation_and_automatic_gc() {
    let mut app = empty_app();

    // 1. `PlacedLane` creates an unnamed 1-pointer Notes node hidden from Bank Material.
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "Lead".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 16,
        events: vec![NoteEvent::degree(0, 1), NoteEvent::degree(4, 3)],
        start_step: 0,
        duration_steps: Some(64),
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let lane_id = app.document().project().lanes[0].id;
    let pl_id = app.document().project().lanes[0].placements[0].id;
    let inline_notes_id = app.document().project().lanes[0].placements[0].node;

    assert!(
        !app.document()
            .project()
            .node(inline_notes_id)
            .unwrap()
            .is_named(),
        "PlacedLane must create an unnamed inline Notes node"
    );
    assert!(
        !app.editor()
            .visible_nodes(app.document().project())
            .any(|n| n.id == inline_notes_id),
        "unnamed 1-pointer node must stay inline and out of Bank Material"
    );

    // 2. Standalone Bank named creation (`CreateNode { name: Some(..), .. }`) appears in Bank
    //    even at 0 pointers and is never garbage-collected.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Bank Motif".into()),
        body: NodeBody::Notes {
            length_steps: 8,
            events: vec![NoteEvent::degree(0, 5)],
        },
    })
    .unwrap();
    let named_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Bank Motif"))
        .expect("named standalone node")
        .id;
    assert!(app.document().project().node(named_id).unwrap().is_named());
    assert!(app
        .editor()
        .visible_nodes(app.document().project())
        .any(|n| n.id == named_id));
    assert_eq!(
        app.document()
            .project()
            .pointer_counts()
            .get(&named_id)
            .copied()
            .unwrap_or(0),
        0
    );

    // 3. Unnamed `Wrap` creates an inline 1-pointer transform stage hidden from Bank Material.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(pl_id),
        transform: TransformOp::Velocity { scale: 0.75 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let vel_stage_id = app.document().project().placement(pl_id).unwrap().1.node;
    assert!(!app
        .document()
        .project()
        .node(vel_stage_id)
        .unwrap()
        .is_named());
    assert!(!app
        .editor()
        .visible_nodes(app.document().project())
        .any(|n| n.id == vel_stage_id));

    // 4. Wrapping `TransformOp::Control` via the authoring form with "+ New inline control curve"
    //    creates BOTH an unnamed Control stage AND an unnamed inline 1-pointer side curve.
    app.studio(StudioCommand::OpenPlacement(pl_id)).unwrap();
    app.press_keys([
        KeyStep::text("`Add Control Transform"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "AUTHORING");
    // Step back to ControlSource, pick "+ New inline control curve", advance to ControlTarget ("cutoff"), and submit.
    app.press_keys([
        KeyStep::stroke("Shift+Tab"),
        KeyStep::text("/inline"),
        KeyStep::stroke("Enter"),
        KeyStep::stroke("Enter"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    let ctrl_stage_id = app.document().project().placement(pl_id).unwrap().1.node;
    assert_ne!(ctrl_stage_id, vel_stage_id);
    let ctrl_node = app.document().project().node(ctrl_stage_id).unwrap();
    assert!(!ctrl_node.is_named());
    let inline_curve_id = match &ctrl_node.body {
        NodeBody::Apply {
            op: TransformOp::Control { target },
            side,
            ..
        } => {
            assert_eq!(target, "cutoff");
            assert_eq!(side.len(), 1);
            side[0]
        }
        other => panic!("expected Control Apply stage, got {other:?}"),
    };
    let inline_curve = app.document().project().node(inline_curve_id).unwrap();
    assert!(!inline_curve.is_named());
    assert!(matches!(
        inline_curve.body,
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            ..
        }
    ));
    assert!(!app
        .editor()
        .visible_nodes(app.document().project())
        .any(|n| n.id == ctrl_stage_id));
    assert!(!app
        .editor()
        .visible_nodes(app.document().project())
        .any(|n| n.id == inline_curve_id));

    // 5. Unwrapping the unnamed Control stage automatically GCs BOTH the unnamed stage AND
    //    its unreferenced unnamed inline side curve; Undo restores both cleanly!
    app.author(cadence_app::MaterialEdit::Unwrap {
        site: ChainSite::Placement(pl_id),
        stage: ctrl_stage_id,
    })
    .unwrap();
    assert!(
        app.document().project().node(ctrl_stage_id).is_none(),
        "unwrapped unnamed stage with 0 pointers must be GC'd"
    );
    assert!(
        app.document().project().node(inline_curve_id).is_none(),
        "inline unnamed side curve orphaned by unwrap must be GC'd"
    );
    assert_eq!(
        app.document().project().placement(pl_id).unwrap().1.node,
        vel_stage_id
    );
    assert!(
        app.document().project().node(named_id).is_some(),
        "0-pointer named node must remain in Bank"
    );

    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().node(ctrl_stage_id).is_some());
    assert!(app.document().project().node(inline_curve_id).is_some());
    assert_eq!(
        app.document().project().placement(pl_id).unwrap().1.node,
        ctrl_stage_id
    );

    // 6. Deleting the sole placement GCs the entire chain of unnamed nodes (Control stage,
    //    inline curve, Velocity stage, and inline Notes source) while named nodes stay in Bank.
    app.author(cadence_app::ScoreEdit::DeletePlacement { placement: pl_id })
        .unwrap();
    assert!(app.document().project().node(ctrl_stage_id).is_none());
    assert!(app.document().project().node(inline_curve_id).is_none());
    assert!(app.document().project().node(vel_stage_id).is_none());
    assert!(app.document().project().node(inline_notes_id).is_none());
    assert!(
        app.document().project().node(named_id).is_some(),
        "named node in Bank stays as unused after unrelated placement delete"
    );

    // Undo restores the whole chain, and promoting the inline Notes node via RenameNode
    // keeps it alive in Bank even after deleting the placement!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    app.author(cadence_app::MaterialEdit::RenameNode {
        node: inline_notes_id,
        name: Some("Promoted Lead".into()),
    })
    .unwrap();
    assert!(app
        .editor()
        .visible_nodes(app.document().project())
        .any(|n| n.id == inline_notes_id));

    app.author(cadence_app::ScoreEdit::DeletePlacement { placement: pl_id })
        .unwrap();
    assert!(app.document().project().node(ctrl_stage_id).is_none());
    assert!(app.document().project().node(vel_stage_id).is_none());
    assert!(
        app.document().project().node(inline_notes_id).is_some(),
        "promoted named node must survive placement deletion as an unused Bank node"
    );
    assert!(app.document().project().lane(lane_id).is_some());
}

#[test]
fn variation_edits_preserve_probability_and_retrigger_detach_flattens_and_exceptions_isolate() {
    let mut app = empty_app();

    // Seed a Voice Rack + lane sharing material.
    app.author(cadence_app::RackOp::CreateRack {
        name: "LeadSynth".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "Main".into(),
        rack: rack_id,
    })
    .unwrap();
    let lane_id = app.document().project().lanes[0].id;

    // Create a base Notes node with probability and retrigger metadata.
    let base_ev0 = NoteEvent::degree(0, 1)
        .with_velocity(Velocity::new(0.85).unwrap())
        .with_gate(NoteGate::new(0.75).unwrap())
        .with_probability(0.65)
        .unwrap()
        .with_retrigger(3)
        .unwrap();
    let base_ev2 = NoteEvent::degree(2, 5)
        .with_velocity(Velocity::new(0.70).unwrap())
        .with_gate(NoteGate::new(1.0).unwrap());
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("BaseLead".into()),
        body: NodeBody::Notes {
            length_steps: 8,
            events: vec![base_ev0.clone(), base_ev2.clone()],
        },
    })
    .unwrap();
    let base_id = app.editor().workspace().selection().node().unwrap();

    // 1. VaryNode creates a NodeBody::Variation following BaseLead.
    app.author(cadence_app::MaterialEdit::VaryNode {
        base: base_id,
        name: Some("Lead Var".into()),
    })
    .unwrap();
    let var_id = app.editor().workspace().selection().node().unwrap();
    assert!(matches!(
        app.document().project().node(var_id).unwrap().body,
        NodeBody::Variation { base, ref changes } if base == base_id && changes.is_empty()
    ));

    // Editing BaseLead at step 2 propagates live to Lead Var.
    app.author(cadence_app::MaterialEdit::SetNote {
        node: base_id,
        step: 2,
        events: vec![NoteEvent::degree(2, 6).with_velocity(Velocity::new(0.9).unwrap())],
    })
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .value_of(Some(var_id), EditScope::Definition, 2)
            .unwrap()
            .notes()
            .unwrap()[0]
            .pitch,
        cadence_core::music::Pitch::degree(6)
    );

    // 2. Step edits on Variation write sparse overrides preserving probability & retrigger.
    let varied_ev0 = NoteEvent::degree(0, 4)
        .with_velocity(Velocity::new(0.85).unwrap())
        .with_gate(NoteGate::new(0.75).unwrap())
        .with_probability(0.50)
        .unwrap()
        .with_retrigger(4)
        .unwrap();
    app.author(cadence_app::MaterialEdit::SetVariationStep {
        node: var_id,
        step: 0,
        events: Some(vec![varied_ev0.clone()]),
    })
    .unwrap();
    // Interactive pointer note move on Variation preserves probability (0.50) & retrigger (4)!
    app.view(cadence_app::ViewOp::SelectNode { node: var_id })
        .unwrap();
    app.press_keys(["2"]).unwrap();
    app.view(cadence_app::Cursor::Step(0)).unwrap();
    let from_midi = app
        .document()
        .project()
        .midi_of(cadence_core::music::Pitch::degree(4));
    let to_midi = app
        .document()
        .project()
        .midi_of(cadence_core::music::Pitch::degree(5));
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternNote {
        from: cadence_app::pointer::PatternNoteSource::Hit {
            step: 0,
            midi: from_midi,
            voice: 0,
        },
        to_step: 0,
        to_midi,
    })
    .unwrap();

    let var_val0 = app
        .editor()
        .workspace()
        .material_context(app.document().project())
        .value_of(Some(var_id), EditScope::Definition, 0)
        .unwrap();
    let var_step0 = &var_val0.notes().unwrap()[0];
    assert_eq!(var_step0.pitch, cadence_core::music::Pitch::degree(5));
    assert!((var_step0.probability() - 0.50).abs() < 1e-5);
    assert_eq!(var_step0.retrigger(), 4);
    // BaseLead step 0 remains completely unchanged.
    let base_val0 = app
        .editor()
        .workspace()
        .material_context(app.document().project())
        .value_of(Some(base_id), EditScope::Definition, 0)
        .unwrap();
    let base_step0 = &base_val0.notes().unwrap()[0];
    assert_eq!(base_step0.pitch, cadence_core::music::Pitch::degree(1));
    assert!((base_step0.probability() - 0.65).abs() < 1e-5);
    assert_eq!(base_step0.retrigger(), 3);

    // 3. DetachNode losslessly flattens Variation into an independent literal Notes node
    //    preserving all base + overridden notes, probability, and retrigger.
    app.author(cadence_app::MaterialEdit::DetachNode {
        node: var_id,
        name: Some("Lead Flat".into()),
    })
    .unwrap();
    let flat_id = app.editor().workspace().selection().node().unwrap();
    match &app.document().project().node(flat_id).unwrap().body {
        NodeBody::Notes {
            length_steps,
            events,
        } => {
            assert_eq!(*length_steps, 8);
            let ev0 = events.iter().find(|e| e.step == 0).expect("step 0");
            let ev2 = events.iter().find(|e| e.step == 2).expect("step 2");
            assert_eq!(ev0.pitch, cadence_core::music::Pitch::degree(5));
            assert!((ev0.probability() - 0.50).abs() < 1e-5);
            assert_eq!(ev0.retrigger(), 4);
            assert_eq!(ev2.pitch, cadence_core::music::Pitch::degree(6));
        }
        other => panic!("DetachNode on Variation must flatten to literal Notes, got {other:?}"),
    }

    // Mutating BaseLead now changes Lead Var (step 2) but NEVER affects Lead Flat.
    app.author(cadence_app::MaterialEdit::SetNote {
        node: base_id,
        step: 2,
        events: vec![NoteEvent::degree(2, 7)],
    })
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .value_of(Some(var_id), EditScope::Definition, 2)
            .unwrap()
            .notes()
            .unwrap()[0]
            .pitch,
        cadence_core::music::Pitch::degree(7)
    );
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .value_of(Some(flat_id), EditScope::Definition, 2)
            .unwrap()
            .notes()
            .unwrap()[0]
            .pitch,
        cadence_core::music::Pitch::degree(6)
    );

    // Clearing the variation step reverts step 0 back to BaseLead.
    app.author(cadence_app::MaterialEdit::SetVariationStep {
        node: var_id,
        step: 0,
        events: None,
    })
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .value_of(Some(var_id), EditScope::Definition, 0)
            .unwrap()
            .notes()
            .unwrap()[0]
            .pitch,
        cadence_core::music::Pitch::degree(1)
    );

    // 4. Placement.exceptions isolate one-off edits (and explicit rests) to one placement only.
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: lane_id,
        node: flat_id,
        start_step: 0,
        length_steps: 16,
        phase: PhaseMode::Restart,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let pl_a = app.editor().workspace().selection().placement().unwrap();
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: lane_id,
        node: flat_id,
        start_step: 16,
        length_steps: 16,
        phase: PhaseMode::Restart,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let _pl_b = app.editor().workspace().selection().placement().unwrap();

    // Override step 2 on pl_a to a fixed MIDI note (MIDI 76) and silence step 0 on pl_a.
    app.author(cadence_app::ScoreEdit::SetException {
        placement: pl_a,
        step: 2,
        events: Some(vec![NoteEvent::midi(2, 76)]),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetException {
        placement: pl_a,
        step: 0,
        events: Some(Vec::new()),
    })
    .unwrap();

    // OpenLocalScope focuses placement-relative editing on pl_a.
    app.view(cadence_app::ViewOp::OpenLocalScope {
        placement: Some(pl_a),
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().pattern_scope(),
        EditScope::Placement(pl_a)
    );
    assert!(app
        .editor()
        .workspace()
        .material_context(app.document().project())
        .value_of(Some(flat_id), EditScope::Placement(pl_a), 0)
        .unwrap()
        .notes()
        .unwrap()
        .is_empty());

    let compiled = app.document().compiled();
    assert!(
        compiled.step_events(0).is_empty(),
        "explicit rest exception silences pl_a step 0"
    );
    assert_eq!(
        compiled.step_events(2)[0].midi,
        76,
        "exception on pl_a step 2 plays MIDI 76"
    );
    // Sibling placement pl_b at step 16+2 = 18 still plays the shared Lead Flat degree 6!
    assert_ne!(compiled.step_events(18)[0].midi, 76);

    // Clearing the exception (`None`) restores pl_a step 2 to Lead Flat.
    app.author(cadence_app::ScoreEdit::SetException {
        placement: pl_a,
        step: 2,
        events: None,
    })
    .unwrap();
    assert_eq!(
        app.document().compiled().step_events(2)[0].midi,
        app.document().compiled().step_events(18)[0].midi
    );
}

#[test]
fn velocity_and_control_transforms_bypass_and_control_warnings() {
    let mut app = empty_app();

    // Create a Synth placed lane with uniform velocity 0.8 on step 0.
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "Acid".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 16,
        events: vec![NoteEvent::degree(0, 1).with_velocity(Velocity::new(0.8).unwrap())],
        start_step: 0,
        duration_steps: Some(16),
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let pl_id = app.document().project().lanes[0].placements[0].id;
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    let base_vel = app.document().compiled().step_events(0)[0].velocity;
    assert!((base_vel - 0.8).abs() < 1e-4);

    // 1. Wrap `TransformOp::Velocity { scale: 0.5 }` -> velocity halves to 0.4.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(pl_id),
        transform: TransformOp::Velocity { scale: 0.5 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let vel_stage = app.document().project().placement(pl_id).unwrap().1.node;
    let scaled_vel = app.document().compiled().step_events(0)[0].velocity;
    assert!(
        (scaled_vel - 0.4).abs() < 1e-4,
        "Velocity 50% stage must halve 0.8 -> 0.4, got {scaled_vel}"
    );

    // 2. Bypassing the Velocity stage restores 0.8 without removing it from the chain.
    app.author(cadence_app::MaterialEdit::SetNodeBypass {
        node: vel_stage,
        bypassed: true,
    })
    .unwrap();
    assert!(app
        .document()
        .project()
        .node(vel_stage)
        .unwrap()
        .body
        .is_bypassed());
    assert!((app.document().compiled().step_events(0)[0].velocity - 0.8).abs() < 1e-4);

    // Re-enabling restores 0.4.
    app.author(cadence_app::MaterialEdit::SetNodeBypass {
        node: vel_stage,
        bypassed: false,
    })
    .unwrap();
    assert!((app.document().compiled().step_events(0)[0].velocity - 0.4).abs() < 1e-4);

    // Structural transforms (`TimeScale`) cannot be bypassed.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(pl_id),
        transform: TransformOp::TimeScale { num: 2, den: 1 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let ts_stage = app.document().project().placement(pl_id).unwrap().1.node;
    assert!(
        app.author(cadence_app::MaterialEdit::SetNodeBypass {
            node: ts_stage,
            bypassed: true,
        })
        .is_err(),
        "TimeScale must reject bypass"
    );
    app.author(cadence_app::MaterialEdit::Unwrap {
        site: ChainSite::Placement(pl_id),
        stage: ts_stage,
    })
    .unwrap();

    // 3. Wrap `TransformOp::Control { target: "cutoff" }` with a normalized Values curve.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("CutoffCurve".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.72,
            }],
        },
    })
    .unwrap();
    let curve_id = app.editor().workspace().selection().node().unwrap();

    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(pl_id),
        transform: TransformOp::Control {
            target: "cutoff".into(),
        },
        side: vec![curve_id],
        name: None,
    })
    .unwrap();
    let ctrl_stage = app.document().project().placement(pl_id).unwrap().1.node;

    let expected_param = InstrumentParam::parse_for_rack(
        "cutoff",
        app.document().project().voice_patch(rack_id).unwrap(),
        true,
    )
    .expect("cutoff resolves on Synth rack");

    assert!(
        app.document().project().check_control_warnings().is_empty(),
        "valid single Control stage must emit zero warnings"
    );
    {
        let score = app.document().compiled();
        let ev = &score.step_events(0)[0];
        let locks = score.event_locks(ev);
        assert_eq!(locks.len(), 1);
        assert_eq!(locks[0].target, expected_param);
        assert!((locks[0].value - 0.72).abs() < 1e-4);
    }

    // Bypassing the Control stage drops the per-note lock cleanly.
    app.author(cadence_app::MaterialEdit::SetNodeBypass {
        node: ctrl_stage,
        bypassed: true,
    })
    .unwrap();
    {
        let score = app.document().compiled();
        assert!(score.event_locks(&score.step_events(0)[0]).is_empty());
    }
    app.author(cadence_app::MaterialEdit::SetNodeBypass {
        node: ctrl_stage,
        bypassed: false,
    })
    .unwrap();

    // 4. `check_control_warnings` reports BOTH duplicate target AND unresolved target names,
    //    and bypassing an offending stage suppresses its warning cleanly.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(pl_id),
        transform: TransformOp::Control {
            target: "cutoff".into(),
        },
        side: vec![curve_id],
        name: None,
    })
    .unwrap();
    let dup_ctrl = app.document().project().placement(pl_id).unwrap().1.node;
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(pl_id),
        transform: TransformOp::Control {
            target: "nonexistent_knob".into(),
        },
        side: vec![curve_id],
        name: None,
    })
    .unwrap();
    let bad_ctrl = app.document().project().placement(pl_id).unwrap().1.node;

    let warnings = app.document().project().check_control_warnings();
    assert!(
        warnings.iter().any(|w| w.message.contains("same target")),
        "expected duplicate control target warning, got {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.target.as_deref() == Some("nonexistent_knob")
                && w.message.contains("does not match")),
        "expected unresolved control target warning, got {warnings:?}"
    );

    // FrameView projects the Material Rack cleanly with the active chain stages + Score inline bar.
    app.studio(StudioCommand::OpenPlacement(pl_id)).unwrap();
    let view = app.frame_view(&AudioSnapshot::default(), "test");
    let mr = view
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => p.material_rack.as_ref(),
            _ => None,
        })
        .expect("Material Rack view projected for placement");
    assert!(mr.stages.len() >= 3);

    // Bypassing both offending stages clears all warnings.
    app.author(cadence_app::MaterialEdit::SetNodeBypass {
        node: dup_ctrl,
        bypassed: true,
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::SetNodeBypass {
        node: bad_ctrl,
        bypassed: true,
    })
    .unwrap();
    assert!(
        app.document().project().check_control_warnings().is_empty(),
        "bypassing offending control stages must suppress their warnings"
    );
}
