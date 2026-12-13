//! End-to-end controller guarantees: retained music, explicit scope, and adapters.
use crate::common::empty_app;
use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::StudioCommand;
use cadence_app::{
    workflow::SoundChoice, Action, App, ChainSite, ControlTarget, DeckKind, Detail, EditScope,
    Focus, InspectionReport, PlacedSound, RackTab, Workspace,
};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::{
    material::{
        ContextMode, Edit, NodeBody, NodeValue, PhaseMode, Project, TransformOp, ValuePoint,
        ValueUnit, VoiceSlots,
    },
    mixer::{EffectParam, RackRef, RackRole},
    music::{NoteEvent, Pitch, StepCondition},
    params::{resolve_control_for_rack, InstrumentParam, ParamRef, ValueMode},
    rack::{ModuleKind, ModuleParam, RackTemplate},
    runtime::TransportIntent,
};

fn key(app: &mut App, c: char, kind: KeyEventKind) -> cadence_app::Outcome {
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char(c),
        KeyModifiers::NONE,
        kind,
    ))
    .unwrap()
}
fn alt(app: &mut App, c: char, kind: KeyEventKind) -> cadence_app::Outcome {
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char(c),
        KeyModifiers::ALT,
        kind,
    ))
    .unwrap()
}
fn deg_events(degrees: &[i16]) -> Vec<NoteEvent> {
    degrees
        .iter()
        .enumerate()
        .map(|(step, &degree)| NoteEvent::degree(step as u32, degree))
        .collect()
}
fn placed_synth(app: &mut App, name: &str, degrees: &[i16]) {
    app.apply(Action::PlacedLane {
        name: name.into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: degrees.len().max(1) as u32,
        events: deg_events(degrees),
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
}
fn note(app: &App, id: u64, t: i64) -> Option<NoteEvent> {
    let NodeValue::Notes(events) = app.project().evaluate_node(id, t).unwrap() else {
        panic!()
    };
    events.into_iter().next()
}

#[test]
fn playable_creation_is_one_undo_and_ids_never_reuse_after_undo() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5, 7, 8]);
    assert_eq!(app.project().nodes.len(), 1);
    assert_eq!(app.project().racks.len(), 1);
    assert_eq!(app.project().voice_racks().count(), 1);
    assert_eq!(app.project().lanes.len(), 1);
    assert_eq!(app.project().lanes[0].placements.len(), 1);
    let prior = app.project().clone();
    let max = prior.max_id();
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &Project::empty());
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.project(), &prior);
    app.apply(Action::Undo).unwrap();
    app.apply(Action::CreateNode {
        name: Some("Fresh".into()),
        body: NodeBody::Notes {
            length_steps: 1,
            events: vec![NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    assert!(app.project().nodes[0].id > max);
}
#[test]
fn failed_playable_and_stale_api_edits_are_atomic() {
    let mut app = empty_app();
    let initial = app.project().clone();
    let result = app.apply(Action::PlacedLane {
        name: "Oops".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 4,
        events: Vec::new(),
        start_step: i32::MAX,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    });
    assert!(result.is_err());
    assert_eq!(app.project(), &initial);
    assert_eq!(app.revision(), 0);
    let err = app.apply_checked(
        Some(1),
        Action::CreateNode {
            name: Some("stale".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: Vec::new(),
            },
        },
    );
    assert!(err.is_err());
    assert_eq!(app.project(), &initial);
}
#[test]
fn key_and_typed_creation_paths_produce_identical_music() {
    let mut keyed = empty_app();
    keyed
        .press_keys([
            cadence_app::KeyStep::stroke("2"),
            cadence_app::KeyStep::stroke("Ctrl+n"),
            cadence_app::KeyStep::text("nMotif"),
            cadence_app::KeyStep::stroke("Enter"),
            cadence_app::KeyStep::stroke("5"),
            cadence_app::KeyStep::stroke("Enter"),
            cadence_app::KeyStep::text("i13587"),
            cadence_app::KeyStep::stroke("Esc"),
        ])
        .unwrap();
    let mut typed = empty_app();
    typed
        .apply(Action::CreateNode {
            name: Some("Motif".into()),
            body: keyed.project().nodes[0].body.clone(),
        })
        .unwrap();
    assert_eq!(keyed.project(), typed.project());
    let prior = keyed.project().clone();
    let rev = keyed.revision();
    keyed.apply(Action::Inspect { node: None }).unwrap();
    assert_eq!(keyed.project(), &prior);
    assert_eq!(keyed.revision(), rev);
    assert_eq!(keyed.mode_name(), "STUDIO");
}
#[test]
fn sources_stay_shared_and_local_exceptions_are_placement_relative_and_undoable() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Motif".into()),
        body: NodeBody::Notes {
            length_steps: 5,
            events: deg_events(&[1, 3, 5, 7, 8]),
        },
    })
    .unwrap();
    let source = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Chords".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 8,
                    value: 3.0,
                },
            ],
        },
    })
    .unwrap();
    let chords = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Lift".into()),
        body: NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: source,
            side: vec![chords],
        },
    })
    .unwrap();
    let derived = app.selected_node().unwrap();
    app.apply(Action::CreateRack {
        name: "Lead".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let lead = app.selected_voice_rack_id().unwrap();
    app.apply(Action::CreateLane {
        name: "A".into(),
        rack: lead,
    })
    .unwrap();
    let lane = app.project().lanes.last().unwrap().id;
    app.apply(Action::PlaceNode {
        lane,
        node: derived,
        start_step: 16,
        length_steps: 16,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let placement = app.selected_placement().unwrap();
    app.apply(Action::OpenLocalScope {
        placement: Some(placement),
    })
    .unwrap();
    assert_eq!(app.scope(), EditScope::Placement(placement));
    let before = app.current_value(0).unwrap();
    app.apply(Action::Edit {
        edit: Edit::SetException {
            placement,
            step: 0,
            events: Some(vec![NoteEvent::degree(0, 10)
                .with_velocity(Velocity::new(0.7).unwrap())
                .with_gate(NoteGate::new(2.0).unwrap())]),
        },
    })
    .unwrap();
    assert_eq!(note(&app, source, 0).unwrap().pitch, Pitch::degree(1));
    assert_eq!(app.placement(placement).unwrap().1.exceptions[0].step, 0);
    let local = app.current_value(0).unwrap();
    assert_ne!(local, before);
    app.apply_pointer_op(cadence_app::pointer::DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 0,
        velocity: 0.85,
    })
    .unwrap();
    let NodeValue::Notes(events) = app.current_value(0).unwrap() else {
        panic!()
    };
    let n = &events[0];
    assert_eq!(n.pitch, Pitch::degree(10));
    assert!((n.velocity.as_f32() - 0.85).abs() < 1e-6);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.current_value(0).unwrap(), local);
    app.apply(Action::Edit {
        edit: Edit::SetException {
            placement,
            step: 0,
            events: None,
        },
    })
    .unwrap();
    assert!(app.placement(placement).unwrap().1.exceptions.is_empty());
    app.apply(Action::SelectNode { node: source }).unwrap();
    app.apply(Action::Edit {
        edit: Edit::SetNote {
            node: source,
            step: 0,
            events: vec![NoteEvent::degree(0, 6)],
        },
    })
    .unwrap();
    assert_eq!(note(&app, derived, 0).unwrap().pitch, Pitch::degree(6));
    assert!(matches!(
        app.node(derived).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            ..
        }
    ));
}
#[test]
fn derived_navigation_fork_and_freeze_preserve_the_relationship() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Motif".into()),
        body: NodeBody::Notes {
            length_steps: 5,
            events: deg_events(&[1, 3, 5, 7, 8]),
        },
    })
    .unwrap();
    let motif = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Chords".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 8,
                    value: 3.0,
                },
            ],
        },
    })
    .unwrap();
    let degrees = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Lift".into()),
        body: NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: motif,
            side: vec![degrees],
        },
    })
    .unwrap();
    let derived = app.selected_node().unwrap();
    // Clicking a source chip directly in the derived Pattern deck opens it; Backspace/Esc returns along trail.
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::OpenSourceNode { node_id: degrees })
        .unwrap();
    assert_eq!(app.selected_node(), Some(degrees));
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.selected_node(), Some(derived));
    app.apply(Action::ForkNode {
        source: derived,
        name: Some("Branch".into()),
    })
    .unwrap();
    assert!(matches!(
        app.selected_node_object().unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            ..
        }
    ));
    app.apply(Action::FreezeNode {
        source: derived,
        name: Some("Frozen".into()),
        start: 3,
        length: 21,
    })
    .unwrap();
    let frozen = app.selected_node().unwrap();
    assert!(matches!(
        app.node(frozen).unwrap().body,
        NodeBody::Notes { .. }
    ));
    let musical_events = |steps: Vec<Vec<NoteEvent>>| {
        steps
            .into_iter()
            .map(|evs| {
                evs.into_iter()
                    .map(|e| (e.pitch, e.offset, e.velocity, e.gate, e.chord))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        musical_events(app.project().preview_notes(frozen, 0, 21).unwrap()),
        musical_events(app.project().preview_notes(derived, 3, 21).unwrap())
    );
}
#[test]
fn solo_audition_uses_exact_period_and_restores_non_bar_song_position() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Motif".into()),
        body: NodeBody::Notes {
            length_steps: 5,
            events: deg_events(&[1, 3, 5, 7, 8]),
        },
    })
    .unwrap();
    let id = app.selected_node().unwrap();
    let original = app.project().clone();
    app.observe_transport(37, 38, false, false);
    let out = app
        .apply(Action::Audition {
            node: id,
            length: None,
        })
        .unwrap();
    let aud = app.audition().unwrap();
    assert!(aud.solo);
    assert_eq!(aud.length, 5);
    assert_eq!(aud.anchor, 0);
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Seek { step: 0 },
            TransportIntent::Play { playing: true }
        ]
    );
    assert_eq!(app.project(), &original);
    assert_eq!(app.project().racks.len(), 0);
    app.observe_transport(2, 3, true, false);
    let out = app.apply(Action::StopAudition).unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Play { playing: false },
            TransportIntent::Seek { step: 37 }
        ]
    );
    assert!(!app.playing());
    assert_eq!(app.transport_step(), 37);
    assert_eq!(app.project(), &original);
}
#[test]
fn undo_and_deleting_audition_source_return_transport_to_song() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Motif".into()),
        body: NodeBody::Notes {
            length_steps: 5,
            events: deg_events(&[1, 3, 5, 7, 8]),
        },
    })
    .unwrap();
    let id = app.selected_node().unwrap();
    app.observe_transport(23, 24, false, false);
    app.apply(Action::Audition {
        node: id,
        length: None,
    })
    .unwrap();
    let out = app.apply(Action::Undo).unwrap();
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Play { playing: false },
            TransportIntent::Seek { step: 23 }
        ]
    );
    assert!(app.audition_node().is_none());
    app.apply(Action::Redo).unwrap();
    app.observe_transport(19, 20, false, false);
    app.apply(Action::Audition {
        node: id,
        length: None,
    })
    .unwrap();
    let out = app
        .apply(Action::Edit {
            edit: Edit::RemoveNode { id },
        })
        .unwrap();
    assert!(out.changed);
    assert!(app.audition_node().is_none());
    assert_eq!(
        out.transport,
        vec![
            TransportIntent::Play { playing: false },
            TransportIntent::Seek { step: 19 }
        ]
    );
}
#[test]
fn mute_and_solo_latch_and_ignore_repeated_keydown() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    app.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
    let lane = app.selected_lane().unwrap();
    let node = app.project().nodes[0].id;
    alt(&mut app, 'm', KeyEventKind::Press);
    alt(&mut app, 'm', KeyEventKind::Repeat);
    alt(&mut app, 'm', KeyEventKind::Release);
    assert!(app.flags().lane_muted(lane));
    app.apply(Action::Edit {
        edit: Edit::SetNote {
            node,
            step: 0,
            events: vec![NoteEvent::degree(0, 3)],
        },
    })
    .unwrap();
    assert!(app.flags().lane_muted(lane));
    let rack = RackRef::Rack(app.project().racks[0].id);
    app.apply(StudioCommand::OpenRack(rack)).unwrap();
    app.apply(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    alt(&mut app, 's', KeyEventKind::Press);
    alt(&mut app, 's', KeyEventKind::Repeat);
    assert!(app.flags().rack_solo(rack));
    app.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
    assert!(app.flags().rack_solo(rack));
}
#[test]
fn jam_release_owns_original_instrument_and_non_release_notes_are_finite() {
    let mut app = empty_app();
    app.apply(Action::CreateRack {
        name: "First".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let first = app.selected_voice_rack_id().unwrap();
    app.apply(cadence_app::SessionCommand::jam(true)).unwrap();
    let on = key(&mut app, 'z', KeyEventKind::Press);
    use cadence_app::LiveNoteEvent::{Off, On};
    assert!(
        matches!(on.live_notes.as_slice(), [On(note)] if note.rack_id == first && note.sustain)
    );
    assert!(key(&mut app, 'z', KeyEventKind::Repeat)
        .live_notes
        .is_empty());
    app.apply(Action::CreateRack {
        name: "Second".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let second = app.selected_voice_rack_id().unwrap();
    assert_ne!(first, second);
    let off = key(&mut app, 'z', KeyEventKind::Release);
    assert!(matches!(off.live_notes.as_slice(), [Off(note)] if note.rack_id == first));
    let out = app
        .handle_script_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE))
        .unwrap();
    assert!(
        matches!(out.live_notes.as_slice(), [On(note)] if note.rack_id == second && !note.sustain)
    );
}
#[test]
fn global_navigation_leaves_deck_focus_but_retains_its_target_and_context() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    let lead = app.project().racks[0].id;
    app.press_keys(["3", "z", "z", "4"]).unwrap();
    assert_eq!(app.workspace(), Workspace::Mixer);
    assert!(!app.deck_focused());
    assert!(!app.deck_zoomed());
    assert_eq!(app.focus(), Focus::Canvas);
    // The sound's deck is one step back along the trail, still zoomed.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.detail(), Detail::Rack(RackRef::Rack(lead)));
    assert!(app.deck_focused() && app.deck_zoomed());
    app.press_keys(["Tab"]).unwrap();
    assert!(
        !app.workspace_zoomed() && !app.deck_zoomed(),
        "moving focus ends a zoom"
    );
    app.press_keys([cadence_app::KeyStep::text("`")]).unwrap();
    assert!(!app.hints().is_empty());
    app.press_keys(["Esc", "2", "3"]).unwrap();
    assert!(matches!(app.detail(), Detail::Rack(_)));
}
#[test]
fn synth_unison_controls_are_registry_backed_and_parameters_keep_native_units() {
    let mut app = empty_app();
    app.apply(Action::CreateRack {
        name: "Lead".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let rack_id = app.selected_voice_rack_id().unwrap();
    app.apply(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.apply(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.apply(cadence_app::Cursor::Panel(1)); // focus VCO 1 module panel
    assert!(app.control_descriptors().iter().any(|c| matches!(
        c.target,
        ControlTarget::Param(ParamRef::Module {
            param: ModuleParam::UnisonVoices,
            ..
        })
    )));
    let zone_id = app.voice_patch(rack_id).unwrap().zones[0].id;
    app.apply(Action::SetParam {
        address: ParamRef::Module {
            rack: rack_id,
            zone: zone_id,
            module: 1,
            param: ModuleParam::UnisonVoices,
        },
        value: 4.0,
    })
    .unwrap();
    app.apply(Action::SetParam {
        address: ParamRef::Module {
            rack: rack_id,
            zone: zone_id,
            module: 2,
            param: ModuleParam::Cutoff,
        },
        value: 1500.0,
    })
    .unwrap();
    let patch = app
        .selected_rack_object()
        .and_then(|r| r.voice_patch())
        .unwrap();
    let ModuleKind::Vco(vco) = patch.zones[0].module(1).unwrap().kind else {
        panic!("expected VCO 1")
    };
    let ModuleKind::Filter(flt) = patch.zones[0].module(2).unwrap().kind else {
        panic!("expected Filter")
    };
    assert_eq!(vco.unison_voices, 4);
    assert!((flt.cutoff_hz - 1500.0).abs() < 1.0);
}
#[test]
fn instrument_links_resolve_pan_to_the_instrument_and_retained_shapes_stay_visible() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    let placement = app.project().lanes[0].placements[0].id;
    let rack_id = app.project().racks[0].id;
    let zone = &app.voice_patch(rack_id).unwrap().zones[0];
    let zone_id = zone.id;
    let out_id = zone.out_module().unwrap().id;
    app.apply(Action::CreateNode {
        name: Some("Pan".into()),
        body: NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            period: 16,
            seed: 303,
            min: 0.2,
            max: 0.8,
        },
    })
    .unwrap();
    let pan_node = app.selected_node().unwrap();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Control {
            target: "pan".into(),
        },
        side: vec![pan_node],
        name: None,
    })
    .unwrap();
    let stage_id = app.project().lanes[0].placements[0].node;
    assert!(matches!(
        &app.node(stage_id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Control { target },
            side,
            ..
        } if target == "pan" && side.as_slice() == [pan_node]
    ));
    assert!(matches!(
        resolve_control_for_rack("pan", app.voice_patch(rack_id).unwrap()),
        Ok(InstrumentParam::Module {
            param: ModuleParam::Pan,
            ..
        })
    ));
    app.apply(Action::AddModulation {
        name: "Drift".into(),
        target: ParamRef::Module {
            rack: rack_id,
            zone: zone_id,
            module: out_id,
            param: ModuleParam::Pan,
        },
        node: pan_node,
    })
    .unwrap();
    assert_eq!(app.project().modulations.len(), 1);
    assert!(app.project().compile().is_ok());
}
#[test]
fn mixer_routing_reverb_controls_and_bypass_are_independent_of_node_ownership() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    let source = app.project().clone().nodes;
    let lead_rack = app.project().racks[0].id;
    app.apply(Action::CreateRack {
        name: "Music".into(),
        role: RackRole::Bus,
        sound: None,
    })
    .unwrap();
    let music_rack = app
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Music")
        .unwrap()
        .id;
    app.apply(Action::CreateRack {
        name: "Space".into(),
        role: RackRole::Return,
        sound: None,
    })
    .unwrap();
    let space_rack = app
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Space")
        .unwrap()
        .id;
    app.apply(Action::SetRackOutput {
        rack: lead_rack,
        output: RackRef::Rack(music_rack),
    })
    .unwrap();
    app.apply(Action::SetRackSend {
        rack: lead_rack,
        target: space_rack,
        amount: Some(0.25),
    })
    .unwrap();
    app.apply(Action::AddEffect {
        rack: RackRef::Rack(space_rack),
        kind: cadence_core::mixer::EffectKindTag::Reverb,
    })
    .unwrap();
    let id = app.project().all_effects().next().unwrap().id;
    app.apply(StudioCommand::OpenEffect(id)).unwrap();
    let before = app.effect(id).unwrap().1.clone();
    app.apply(Action::SetEffectBypass {
        device: id,
        bypassed: true,
    })
    .unwrap();
    assert!(app.effect(id).unwrap().1.bypassed);
    assert_eq!(
        app.effect(id).unwrap().1.read_normalized(EffectParam::Size),
        before.read_normalized(EffectParam::Size)
    );
    app.apply(Action::SetParam {
        address: ParamRef::Effect {
            device: id,
            param: EffectParam::Size,
        },
        value: 0.75,
    })
    .unwrap();
    assert_eq!(
        app.effect(id).unwrap().1.read_normalized(EffectParam::Size),
        Some(0.75)
    );
    assert_eq!(app.project().nodes, source);
    let lead = app.project().rack(lead_rack).unwrap();
    assert_eq!(lead.out.output, RackRef::Rack(music_rack));
    assert_eq!(lead.out.sends[0].amount, 0.25);
}
#[test]
fn asset_diagnostics_and_reload_do_not_mutate_the_score() {
    let mut app = empty_app();
    app.apply(Action::CreateRack {
        name: "Missing".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: Some("./does-not-exist.wav".into()),
            label: None,
        }),
    })
    .unwrap();
    let score = app.project().clone();
    let revision = app.revision();
    let inspect = app.apply(Action::InspectAssets).unwrap();
    let Some(InspectionReport::Assets(report)) = inspect.inspection else {
        panic!("expected Assets inspection report");
    };
    assert_eq!(report.issues.len(), 1);
    assert_eq!(app.inspect_assets().issues.len(), 1);
    let out = app.apply(Action::ReloadSamples).unwrap();
    assert!(out.samples_changed);
    assert_eq!(app.project(), &score);
    assert_eq!(app.revision(), revision);
    assert!(app.ready(), "unused sampler does not block playback");
}

#[test]
fn local_edit_scope_never_compounds_lane_voice_pitch_or_velocity() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    let lane = app.project().lanes[0].id;
    app.apply(Action::UpdateLane {
        lane,
        rack: None,
        voice: Some(VoiceSlots {
            transpose: Some(5),
            dynamics: Some(0.5),
            feel: None,
        }),
    })
    .unwrap();
    let placement = app.selected_placement().unwrap();
    app.apply(Action::OpenLocalScope {
        placement: Some(placement),
    })
    .unwrap();
    let NodeValue::Notes(before_events) = app.current_value(0).unwrap() else {
        panic!()
    };
    let before = before_events[0].clone();
    app.apply_pointer_op(cadence_app::pointer::DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 0,
        velocity: before.velocity.as_f32() + 0.1,
    })
    .unwrap();
    let raw = &app.placement(placement).unwrap().1.exceptions[0].events[0];
    assert_eq!(raw.pitch, before.pitch);
    assert!((raw.velocity.as_f32() - (before.velocity.as_f32() + 0.1)).abs() < 1e-5);
    let heard = &app
        .project()
        .resolve_placement(placement, 0)
        .unwrap()
        .events[0];
    assert!((heard.velocity.as_f32() - raw.velocity.as_f32() * 0.5).abs() < 1e-6);
    assert_eq!(
        app.project().midi_of(heard.pitch),
        app.project().midi_of(raw.pitch.transposed(
            5,
            app.project().root_midi,
            &app.project().scale
        ))
    );
}
#[test]
fn palette_clear_and_search_keep_hidden_focus_reachable() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3]);
    let before = app.project().clone();
    app.press_keys([
        cadence_app::KeyStep::text("`reverb"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("rename song"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("Cleared"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert_eq!(app.project().bpm.as_f64(), before.bpm.as_f64());
    assert_eq!(app.project().title.as_str(), "Cleared");
    app.press_keys(["2", "z", "z", "g", "w"]).unwrap();
    app.press_keys(["/"]).unwrap();
    assert!(!app.workspace_zoomed());
    assert_eq!(app.focus(), Focus::Library);
    assert!(app.search_line().is_some());
}

#[test]
fn lane_inspector_can_edit_voice_slots_and_rebind_without_copying_material() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    let lane = app.project().lanes[0].id;
    let placement = app.project().lanes[0].placements[0].id;
    let source = app.project().nodes[0].clone();
    app.apply(Action::UpdateLane {
        lane,
        rack: None,
        voice: Some(VoiceSlots {
            transpose: Some(5),
            dynamics: Some(0.8),
            feel: None,
        }),
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::ScoreOp::NudgeLaneTranspose {
        lane_id: lane,
        delta: 1,
    })
    .unwrap();
    assert_eq!(app.project().lanes[0].voice.transpose, Some(6));
    assert_eq!(app.project().lanes[0].voice.dynamics, Some(0.8));
    assert_eq!(app.project().nodes[0], source);
    app.apply(Action::CreateNode {
        name: Some("Pan".into()),
        body: NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            period: 16,
            seed: 303,
            min: 0.2,
            max: 0.8,
        },
    })
    .unwrap();
    let pan_node = app.selected_node().unwrap();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Control {
            target: "pan".into(),
        },
        side: vec![pan_node],
        name: None,
    })
    .unwrap();
    let stage = app.project().lanes[0].placements[0].node;
    app.apply(Action::Unwrap {
        site: ChainSite::Placement(placement),
        stage,
    })
    .unwrap();
    assert_eq!(app.project().lanes[0].placements[0].node, source.id);
    assert!(
        app.node(stage).is_none(),
        "unnamed unwrapped stage is collected"
    );
    app.apply(Action::CreateRack {
        name: "Other".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let other = app.selected_voice_rack_id().unwrap();
    app.apply(Action::UpdateLane {
        lane,
        rack: Some(other),
        voice: None,
    })
    .unwrap();
    assert_eq!(app.project().lanes[0].rack, other);
    assert_eq!(app.project().nodes[0], source);
}

#[test]
fn literal_editor_keeps_conditional_notes_and_its_stored_length() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Conditional".into()),
        body: NodeBody::Notes {
            length_steps: 5,
            events: deg_events(&[1, 3, 5, 7, 8]),
        },
    })
    .unwrap();
    let id = app.selected_node().unwrap();
    let step = note(&app, id, 0)
        .unwrap()
        .with_condition(StepCondition { turn: 2, every: 3 });
    app.apply(Action::Edit {
        edit: Edit::SetNote {
            node: id,
            step: 0,
            events: vec![step.clone()],
        },
    })
    .unwrap();
    assert_eq!(app.current_length(), 5);
    assert_eq!(app.current_value(0).unwrap(), NodeValue::Notes(vec![step]));
    assert!(note(&app, id, 0).is_none());
    app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 4 })
        .unwrap();
    assert_eq!(app.cursor(), 4);
}

#[test]
fn local_nudges_copy_an_occurrence_without_its_source_repeat_condition() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    let node = app.selected_node().unwrap();
    let placement = app.selected_placement().unwrap();
    let source = note(&app, node, 0)
        .unwrap()
        .with_condition(StepCondition { turn: 1, every: 2 });
    app.apply(Action::Edit {
        edit: Edit::SetNote {
            node,
            step: 0,
            events: vec![source.clone()],
        },
    })
    .unwrap();
    app.apply(Action::OpenLocalScope {
        placement: Some(placement),
    })
    .unwrap();
    let midi_from = app.project().midi_of(source.pitch);
    let midi_to = app.project().midi_of(source.pitch.shifted_degrees(1));
    app.apply_pointer_op(cadence_app::pointer::DragOp::MovePatternNote {
        from: cadence_app::pointer::PatternNoteSource::Hit {
            step: 0,
            midi: midi_from,
            voice: 0,
        },
        to_step: 0,
        to_midi: midi_to,
    })
    .unwrap();
    let local = &app.placement(placement).unwrap().1.exceptions[0].events[0];
    assert_eq!(local.condition, StepCondition::ALWAYS);
    assert_eq!(local.pitch, source.pitch.shifted_degrees(1));
    assert_eq!(
        app.node(node).unwrap().body,
        NodeBody::Notes {
            length_steps: 3,
            events: vec![
                source,
                note(&app, node, 1).unwrap(),
                note(&app, node, 2).unwrap(),
            ],
        }
    );
}

#[test]
fn yank_and_paste_duplicate_a_placement_after_itself_and_copy_a_note() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    app.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
    let lane = app.selected_lane().unwrap();
    let original = app.lane(lane).unwrap().placements[0].clone();
    app.press_keys(["Ctrl+c", "Ctrl+v"]).unwrap();
    let placements = &app.lane(lane).unwrap().placements;
    assert_eq!(placements.len(), 2);
    let copy = placements.iter().find(|p| p.id != original.id).unwrap();
    assert_eq!(copy.node, original.node);
    assert_eq!(
        copy.start_step,
        original.start_step + original.length_steps as i32
    );
    assert_eq!(
        app.selected_placement(),
        Some(copy.id),
        "the cursor moves onto the copy"
    );
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(app.lane(lane).unwrap().placements.len(), 1);
    let node = app.project().lanes[0].placements[0].node;
    app.apply(Action::SelectNode { node }).unwrap();
    assert_eq!(app.selected_node(), Some(node));
    let first = note(&app, node, 0).unwrap();
    app.press_keys(["Ctrl+c", "Ctrl+v"]).unwrap();
    assert_eq!(app.cursor(), 1);
    assert_eq!(note(&app, node, 1).unwrap().pitch, first.pitch);
}

fn shared_visit_app(events: Vec<NoteEvent>) -> App {
    use cadence_core::material::{Item, Key, Lane, Node, Placement, Section, SectionInstance};
    use cadence_core::mixer::Rack;
    use cadence_core::rack::RackPatch;
    let mut project = Project::empty();
    project.bars = cadence_core::domain::BarCount::new(2).unwrap();
    project.root_midi = 60;
    project.scale = cadence_core::music::named_scale("major").unwrap();
    project.nodes.push(Node::named(
        1,
        "Theme",
        NodeBody::Notes {
            length_steps: 4,
            events,
        },
    ));
    let mut section = Section::new(30, "Verse", 16);
    for (rack, lane, placement, name) in [(10, 20, 100, "Lead"), (11, 21, 101, "Pad")] {
        project
            .racks
            .push(Rack::voice(rack, name, RackPatch::default_synth()));
        project.lanes.push(Lane::new(lane, name, rack));
        section.items.push(Item::Play {
            lane,
            placement: Placement::in_section(placement, 1, 0, 16),
        });
    }
    project.sections.push(section);
    project.instances.push(SectionInstance::new(40, 30, 0));
    let mut second = SectionInstance::new(41, 30, 16);
    second.conductor.key = Some(Key {
        root_midi: 62,
        scale: project.scale.clone(),
    });
    project.instances.push(second);
    App::new_in_memory(project, "theme.json".into()).unwrap()
}

fn pin_second_visit(app: &mut App) -> cadence_app::layout::TileId {
    use cadence_app::pointer::{ScoreOp, WorkspaceOp};
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
        lane_id: 20,
        placement_id: 100,
        start_step: 16,
    })
    .unwrap();
    let material = app.layout().focus();
    app.apply_pointer_op(WorkspaceOp::ToggleTilePin(material))
        .unwrap();
    app.apply_pointer_op(WorkspaceOp::FocusTile(score)).unwrap();
    app.apply_pointer_op(ScoreOp::SelectArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 0,
    })
    .unwrap();
    assert_eq!(app.focus_context().lane, Some(21));
    app.apply_pointer_op(WorkspaceOp::FocusTile(material))
        .unwrap();
    material
}

fn audition_note(app: &mut App) -> (u64, u8, f32) {
    let out = app.press_key("Enter").unwrap();
    let Some(cadence_app::AuditionCommand::RackNote {
        rack_id,
        midi,
        velocity,
    }) = out.audition
    else {
        panic!("Expected note audition, got {:?}", out.audition);
    };
    (rack_id, midi, velocity)
}

#[test]
fn pinned_visit_audition_follows_the_placed_phrase_and_its_sound_rack() {
    use cadence_app::pointer::WorkspaceOp;
    let mut app = shared_visit_app(deg_events(&[1]));
    let tile = pin_second_visit(&mut app);
    let source = app.focus_context();
    assert_eq!(
        (source.lane, source.visit, source.placement),
        (Some(20), Some(41), Some(100))
    );
    let (destination, pitch, _) = projected_note(&app, tile);
    assert_eq!((destination.lane, destination.rack, pitch), (20, 10, 62));
    app.apply_pointer_op(WorkspaceOp::OpenSoundRack {
        tile,
        lane: destination.lane,
        rack: destination.rack,
    })
    .unwrap();
    assert_eq!(app.detail_rack(), Some(RackRef::Rack(destination.rack)));
    app.press_key("Esc").unwrap();
    assert_eq!(app.focus_context(), source);
    app.press_key("3").unwrap();
    assert_eq!(app.detail_rack(), Some(RackRef::Rack(destination.rack)));
    app.press_key("Esc").unwrap();
    assert_eq!(app.focus_context(), source);
    let (rack, midi, _) = audition_note(&mut app);
    assert_eq!((rack, midi), (destination.rack, pitch));
    app.press_key("Space").unwrap();
    app.press_key("a").unwrap();
    let phrase = app.audition().expect("definition audition");
    assert_eq!((phrase.node, phrase.rack), (1, destination.rack));
    app.press_key("a").unwrap();
    assert!(!app.is_any_auditioning());
    assert_eq!(app.focus_context(), source);
}

fn projected_note(
    app: &App,
    tile: cadence_app::layout::TileId,
) -> (cadence_app::view::SoundDestination, u8, f32) {
    use cadence_app::view::{DeckView, PatternContentView};
    let frame = crate::common::snap_view(app);
    let DeckView::Pattern(material) = &frame
        .decks
        .iter()
        .find(|deck| deck.id == tile)
        .unwrap()
        .view
    else {
        panic!("expected Material Rack")
    };
    let link = material
        .material_rack
        .as_ref()
        .unwrap()
        .destination
        .clone()
        .unwrap();
    let PatternContentView::Notes { steps, .. } = &material.content else {
        panic!("expected notes")
    };
    let step = steps
        .iter()
        .find(|step| step.step_index == material.cursor)
        .unwrap();
    let selected = &step.voices[material.selected_voice];
    (link, selected.midi, selected.velocity)
}

#[test]
fn pinned_visit_audition_preserves_voice_order_in_material_twins() {
    use cadence_app::pointer::{MaterialOp, WorkspaceOp};
    use cadence_core::music::ChordTone;
    let fixed = Velocity::new(0.25).unwrap();
    let degree = Velocity::new(0.75).unwrap();
    let chord = NoteEvent::degree(0, 1)
        .with_velocity(degree)
        .with_chord(vec![ChordTone {
            pitch: Pitch::Midi(61),
            velocity: fixed,
            gate: NoteGate::new(1.0).unwrap(),
        }]);
    let mut app = shared_visit_app(vec![chord]);
    let lead = pin_second_visit(&mut app);
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(WorkspaceOp::FocusTile(score)).unwrap();
    app.press_key("Enter").unwrap();
    let pad = app.layout().focus();
    assert_ne!(lead, pad);
    app.apply_pointer_op(WorkspaceOp::ToggleTilePin(pad))
        .unwrap();

    // The fixed C sharp moves below degree one in D and above it in C.
    for (tile, visit, rack, index, pitch, velocity) in [
        (pad, 40, 11, 0, 60, degree),
        (lead, 41, 10, 0, 61, fixed),
        (pad, 40, 11, 1, 61, fixed),
        (lead, 41, 10, 1, 62, degree),
    ] {
        app.apply_pointer_op(WorkspaceOp::FocusTile(tile)).unwrap();
        app.apply_pointer_op(MaterialOp::SelectPatternNote {
            step: 0,
            voice: index,
        })
        .unwrap();
        assert_eq!(app.focus_context().visit, Some(visit));
        let (link, shown, level) = projected_note(&app, tile);
        let expected = (rack, pitch, velocity.as_f32());
        assert_eq!(
            (link.rack, shown, level),
            expected,
            "visit {visit}, voice {index}"
        );
        assert_eq!(
            audition_note(&mut app),
            expected,
            "visit {visit}, voice {index}"
        );
    }
    assert_eq!(app.revision(), 0);
}

#[test]
fn pinned_visit_audition_respects_the_pickup_conductor_before_the_downbeat() {
    use cadence_app::pointer::{ScoreOp, WorkspaceOp};
    use cadence_core::material::{Item, Placement};
    for (context, pitch) in [(ContextMode::Follow, 60), (ContextMode::Own, 62)] {
        let mut app = shared_visit_app(deg_events(&[1]));
        let mut second = app.project().instance(41).unwrap().clone();
        let mut pickup = Placement::in_section(102, 1, -1, 1);
        pickup.phase = PhaseMode::Restart;
        pickup.context = context;
        second.overrides.push(Item::Play {
            lane: 20,
            placement: pickup,
        });
        app.apply(Action::Edit {
            edit: Edit::PutInstance { instance: second },
        })
        .unwrap();

        // Step 15 is inside the C visit. The pickup belongs to the D visit at 16.
        assert_eq!(app.project().key_at(15).0, 60);
        let trace = app.project().trace_step(20, 15, &[]).unwrap();
        assert_eq!(trace.placement, Some(102));
        assert_eq!(trace.key_root_midi, pitch);
        assert_eq!(trace.sounding_notes[0].midi, pitch);
        app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
            lane_id: 20,
            placement_id: 102,
            start_step: 15,
        })
        .unwrap();
        let tile = app.layout().focus();
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(tile))
            .unwrap();
        assert_eq!(app.focus_context().visit, Some(41));
        let (destination, displayed, velocity) = projected_note(&app, tile);
        let heard = audition_note(&mut app);
        assert_eq!(
            (destination.rack, displayed),
            (10, pitch),
            "{context:?} pickup, Enter produced {heard:?}"
        );
        assert_eq!(heard, (destination.rack, displayed, velocity));
    }
}

#[test]
fn local_scope_uses_the_focused_visit_even_when_score_selects_another_reader() {
    for placement in [None, Some(100)] {
        let mut app = shared_visit_app(deg_events(&[1]));
        let tile = pin_second_visit(&mut app);
        app.apply(Action::OpenLocalScope { placement }).unwrap();
        assert_eq!(app.layout().focus(), tile);
        assert_eq!(app.scope(), EditScope::Placement(100));
        assert_eq!(app.focus_context().visit, Some(41));
        let (rack, midi, _) = audition_note(&mut app);
        assert_eq!((rack, midi), (10, 62));
        assert_eq!(app.selected_placement(), Some(101));
        assert_eq!(app.revision(), 0);
    }
}

#[test]
fn fitting_either_reader_preserves_the_rack_chosen_on_focus() {
    use cadence_app::pointer::{MaterialOp, WorkspaceOp};
    let mut app = shared_visit_app(deg_events(&[1]));
    let lead = pin_second_visit(&mut app);
    app.apply_pointer_op(MaterialOp::SetMaterialEditScope {
        tile: lead,
        scope: cadence_app::MaterialEditScope::PlacementLocal(100),
    })
    .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(WorkspaceOp::FocusTile(score)).unwrap();
    app.press_key("Enter").unwrap();
    let pad = app.layout().focus();
    assert_ne!(lead, pad);
    for (tile, rack) in [(lead, 10), (pad, 11), (score, 11), (lead, 10)] {
        app.apply_pointer_op(WorkspaceOp::FocusTile(tile)).unwrap();
        let before = app.focus_context();
        let selected = app.selected_rack();
        app.press_key("f").unwrap();
        assert_eq!(app.focus_context(), before);
        assert_eq!(app.selected_rack(), selected);
        assert_eq!(selected, RackRef::Rack(rack));
        assert_eq!(app.selected_placement(), Some(101));
    }
    app.apply_pointer_op(WorkspaceOp::FocusTile(score)).unwrap();
    let before = (
        app.focus_context(),
        app.selected_rack(),
        app.selected_node(),
    );
    app.press_key("f").unwrap();
    assert_eq!(
        (
            app.focus_context(),
            app.selected_rack(),
            app.selected_node()
        ),
        before
    );
}

#[test]
fn pinned_visit_audition_and_local_edits_cannot_fall_through_to_a_surviving_reader() {
    use cadence_app::pointer::{DragOp, MaterialOp};
    let mut app = shared_visit_app(deg_events(&[1]));
    let tile = pin_second_visit(&mut app);
    app.apply_pointer_op(MaterialOp::SetMaterialEditScope {
        tile,
        scope: cadence_app::MaterialEditScope::PlacementLocal(100),
    })
    .unwrap();
    assert_eq!(app.scope(), EditScope::Placement(100));
    app.apply(Action::Edit {
        edit: Edit::RemovePlacement { id: 100 },
    })
    .unwrap();
    let song = app.project().clone();
    assert!(song.any_placement(100).is_none());
    assert_eq!(song.any_placement(101).unwrap().1.node, 1);
    let revision = app.revision();
    for kind in [DeckKind::Mixer, DeckKind::Rack] {
        assert!(app.apply(StudioCommand::GoDeck(kind)).is_err());
        assert_eq!(app.layout().focus(), tile);
    }
    assert!(app
        .apply(Action::Audition {
            node: 1,
            length: None
        })
        .is_err());
    let audition = app.press_key("Enter");
    let drag = app.apply_pointer_op(DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 0,
        velocity: 0.2,
    });
    assert!(
        !audition
            .as_ref()
            .is_ok_and(|out| out.audition.as_ref().is_some_and(|cmd| !cmd.is_stop()))
            && !app.has_preview_audition()
            && app.revision() == revision,
        "Removed placement captured Enter {audition:?} and edit {drag:?}"
    );
    assert_eq!(app.project(), &song);
}
