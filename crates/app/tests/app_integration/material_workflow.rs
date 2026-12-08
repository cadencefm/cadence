//! End-to-end controller guarantees: retained music, explicit scope, and adapters.
use crate::common::empty_app;
use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::{
    workflow::SoundChoice, Action, App, BankMode, ChainSite, ControlTarget, DeckKind, Detail,
    EditScope, Focus, PlacedSound, PointerOp, RackTab, Request, Workspace,
};
use cadence_core::{
    material::{
        ContextMode, Edit, NodeBody, NodeValue, PhaseMode, Project, TransformOp, ValuePoint,
        ValueUnit, VoiceSlots,
    },
    mixer::{ChannelKind, ChannelRef, EffectParam},
    music::{NoteEvent, Pitch, StepCondition},
    params::{resolve_control_for_rack, InstrumentParam, ParamAddress, ValueMode},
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
    assert_eq!(app.project().instruments.len(), 1);
    assert_eq!(app.project().lanes.len(), 1);
    assert_eq!(app.project().lanes[0].placements.len(), 1);
    assert_eq!(app.project().mixer.channels.len(), 1);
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
    let (reply, out) = app.execute_request(Request {
        id: None,
        expected_revision: Some(1),
        compact: false,
        action: Action::CreateNode {
            name: Some("stale".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: Vec::new(),
            },
        },
    });
    assert_eq!(reply["ok"], false);
    assert!(!out.changed);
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
    app.apply(Action::CreateInstrument {
        name: "Lead".into(),
        sound: SoundChoice::Template(RackTemplate::Synth),
        channel: None,
    })
    .unwrap();
    let lead = app.selected_instrument().unwrap();
    app.apply(Action::CreateLane {
        name: "A".into(),
        instrument: lead,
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
                .with_velocity(0.7)
                .with_gate(2.0)]),
        },
    })
    .unwrap();
    assert_eq!(note(&app, source, 0).unwrap().pitch, Pitch::degree(1));
    assert_eq!(app.placement(placement).unwrap().1.exceptions[0].step, 0);
    let local = app.current_value(0).unwrap();
    assert_ne!(local, before);
    app.apply_pointer_op(PointerOp::SetPatternNoteVelocity {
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
    assert!((n.velocity - 0.85).abs() < 1e-6);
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
    app.apply_pointer_op(PointerOp::OpenSourceNode { node_id: degrees })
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
    assert_eq!(app.project().instruments.len(), 0);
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
    app.open_deck(DeckKind::Arrange).unwrap();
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
    let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
    app.open_channel(ch).unwrap();
    app.open_deck(DeckKind::Mixer).unwrap();
    alt(&mut app, 's', KeyEventKind::Press);
    alt(&mut app, 's', KeyEventKind::Repeat);
    assert!(app.flags().channel_solo(ch));
    app.open_deck(DeckKind::Arrange).unwrap();
    assert!(app.flags().channel_solo(ch));
}
#[test]
fn jam_release_owns_original_instrument_and_non_release_notes_are_finite() {
    let mut app = empty_app();
    app.apply(Action::CreateInstrument {
        name: "First".into(),
        sound: SoundChoice::Template(RackTemplate::Synth),
        channel: None,
    })
    .unwrap();
    let first = app.selected_instrument().unwrap();
    app.set_jam_mode(true);
    let on = key(&mut app, 'z', KeyEventKind::Press);
    assert_eq!(on.live_notes_on[0].instrument_id, first);
    assert!(on.live_notes_on[0].sustain);
    assert!(key(&mut app, 'z', KeyEventKind::Repeat)
        .live_notes_on
        .is_empty());
    app.apply(Action::CreateInstrument {
        name: "Second".into(),
        sound: SoundChoice::Template(RackTemplate::Synth),
        channel: None,
    })
    .unwrap();
    let second = app.selected_instrument().unwrap();
    assert_ne!(first, second);
    let off = key(&mut app, 'z', KeyEventKind::Release);
    assert_eq!(off.live_notes_off[0].instrument_id, first);
    let out = app
        .handle_script_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE))
        .unwrap();
    assert_eq!(out.live_notes_on[0].instrument_id, second);
    assert!(!out.live_notes_on[0].sustain);
}
#[test]
fn global_navigation_leaves_deck_focus_but_retains_its_target_and_context() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    let lead = app.project().instruments[0].id;
    app.press_keys(["3", "z", "z", "4"]).unwrap();
    assert_eq!(app.workspace(), Workspace::Mixer);
    assert!(!app.deck_focused());
    assert!(!app.deck_zoomed());
    assert_eq!(app.focus(), Focus::Canvas);
    // The sound's deck is one step back along the trail, still zoomed.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.detail(), Detail::Instrument(lead));
    assert!(app.deck_focused() && app.deck_zoomed());
    app.press_keys(["Tab"]).unwrap();
    assert!(
        !app.workspace_zoomed() && !app.deck_zoomed(),
        "moving focus ends a zoom"
    );
    app.view_state_mut().tips = false;
    assert!(!app.view_state().tips);
    app.press_keys([cadence_app::KeyStep::text(":")]).unwrap();
    assert!(!app.hints().is_empty());
    app.press_keys(["Esc", "2", "3"]).unwrap();
    assert!(matches!(app.detail(), Detail::Instrument(_)));
}
#[test]
fn synth_unison_controls_are_registry_backed_and_parameters_keep_native_units() {
    let mut app = empty_app();
    app.apply(Action::CreateInstrument {
        name: "Lead".into(),
        sound: SoundChoice::Template(RackTemplate::Synth),
        channel: None,
    })
    .unwrap();
    let inst_id = app.selected_instrument().unwrap();
    app.open_instrument(inst_id).unwrap();
    app.set_rack_tab(RackTab::Panel);
    app.set_rack_panel_slot(1); // focus VCO 1 module panel
    assert!(app.control_descriptors().iter().any(|c| matches!(
        c.target,
        ControlTarget::Param(ParamAddress::Module {
            param: ModuleParam::UnisonVoices,
            ..
        })
    )));
    let zone_id = app.instrument(inst_id).unwrap().rack.zones[0].id;
    app.apply(Action::SetParam {
        address: ParamAddress::Module {
            instrument: inst_id,
            zone: zone_id,
            module: 1,
            param: ModuleParam::UnisonVoices,
        },
        value: 4.0,
    })
    .unwrap();
    app.apply(Action::SetParam {
        address: ParamAddress::Module {
            instrument: inst_id,
            zone: zone_id,
            module: 2,
            param: ModuleParam::Cutoff,
        },
        value: 1500.0,
    })
    .unwrap();
    let rack = &app.selected_instrument_object().unwrap().rack;
    let ModuleKind::Vco(vco) = rack.zones[0].module(1).unwrap().kind else {
        panic!("expected VCO 1")
    };
    let ModuleKind::Filter(flt) = rack.zones[0].module(2).unwrap().kind else {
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
    let inst_id = app.project().instruments[0].id;
    let zone = &app.instrument(inst_id).unwrap().rack.zones[0];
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
        resolve_control_for_rack("pan", &app.instrument(inst_id).unwrap().rack),
        Ok(InstrumentParam::Module {
            param: ModuleParam::Pan,
            ..
        })
    ));
    app.apply(Action::AddModulation {
        name: "Drift".into(),
        target: ParamAddress::Module {
            instrument: inst_id,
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
    let lead_ch = app.project().mixer.channels[0].id;
    app.apply(Action::CreateChannel {
        name: "Music".into(),
        kind: ChannelKind::Group,
    })
    .unwrap();
    let music_ch = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Music")
        .unwrap()
        .id;
    app.apply(Action::CreateChannel {
        name: "Space".into(),
        kind: ChannelKind::Return,
    })
    .unwrap();
    let space_ch = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Space")
        .unwrap()
        .id;
    app.apply(Action::SetChannelOutput {
        channel: lead_ch,
        output: ChannelRef::Channel(music_ch),
    })
    .unwrap();
    app.apply(Action::SetChannelSend {
        channel: lead_ch,
        target: space_ch,
        amount: Some(0.25),
    })
    .unwrap();
    app.apply(Action::AddEffect {
        channel: ChannelRef::Channel(space_ch),
        kind: "reverb".into(),
    })
    .unwrap();
    let id = app
        .project()
        .mixer
        .channels
        .iter()
        .flat_map(|c| &c.inserts)
        .next()
        .unwrap()
        .id;
    app.open_effect(id).unwrap();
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
        address: ParamAddress::Effect {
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
    let audio = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.id == lead_ch)
        .unwrap();
    assert_eq!(audio.output, ChannelRef::Channel(music_ch));
    assert_eq!(audio.sends[0].amount, 0.25);
}
#[test]
fn asset_diagnostics_and_reload_do_not_mutate_the_score() {
    let mut app = empty_app();
    app.apply(Action::CreateInstrument {
        name: "Missing".into(),
        sound: SoundChoice::Sampler {
            path: Some("./does-not-exist.wav".into()),
            label: None,
        },
        channel: None,
    })
    .unwrap();
    let score = app.project().clone();
    let revision = app.revision();
    let inspect = app.apply(Action::InspectAssets).unwrap();
    assert_eq!(
        inspect.inspection.unwrap()["issues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(app.inspect_assets()["issues"].as_array().unwrap().len(), 1);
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
        instrument: None,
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
    app.apply_pointer_op(PointerOp::SetPatternNoteVelocity {
        step: 0,
        voice: 0,
        velocity: before.velocity + 0.1,
    })
    .unwrap();
    let raw = &app.placement(placement).unwrap().1.exceptions[0].events[0];
    assert_eq!(raw.pitch, before.pitch);
    assert!((raw.velocity - (before.velocity + 0.1)).abs() < 1e-5);
    let heard = &app
        .project()
        .resolve_placement(placement, 0)
        .unwrap()
        .events[0];
    assert!((heard.velocity - raw.velocity * 0.5).abs() < 1e-6);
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
        cadence_app::KeyStep::text(":reverb"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("rename song"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("Cleared"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert_eq!(app.project().bpm, before.bpm);
    assert_eq!(app.project().title, "Cleared");
    app.press_keys(["2", "z", "z", "g", "w"]).unwrap();
    app.set_bank_mode(BankMode::Material);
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
        instrument: None,
        voice: Some(VoiceSlots {
            transpose: Some(5),
            dynamics: Some(0.8),
            feel: None,
        }),
    })
    .unwrap();
    app.open_lane(lane).unwrap();
    // Detail::Lane controls: 0 = Instrument, 1 = Transpose, 2 = Dynamics, 3 = Feel.
    app.apply_pointer_op(PointerOp::NudgeControlRow { row: 1, delta: 1 })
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
    app.apply(Action::CreateInstrument {
        name: "Other".into(),
        sound: SoundChoice::Template(RackTemplate::Synth),
        channel: None,
    })
    .unwrap();
    let other = app.selected_instrument().unwrap();
    app.apply(Action::UpdateLane {
        lane,
        instrument: Some(other),
        voice: None,
    })
    .unwrap();
    assert_eq!(app.project().lanes[0].instrument, other);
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
    app.apply_pointer_op(PointerOp::SelectPatternStep { step: 4 })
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
    app.apply_pointer_op(PointerOp::MovePatternNote {
        from_step: 0,
        from_midi: midi_from,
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
fn insert_writes_one_octave_with_shift_accents_and_octave_keys() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 1, 1, 1]);
    let id = app.selected_node().unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    app.press_keys(["i"]).unwrap();
    assert_eq!(app.mode_name(), "STEP INSERT");
    let before = note(&app, id, 0).unwrap().velocity;
    // Unmapped keys (`9` and `q`) write nothing and keep the cursor in place.
    app.press_keys([cadence_app::KeyStep::text("z9q>Z.")])
        .unwrap();
    let first = note(&app, id, 0).unwrap();
    let second = note(&app, id, 1).unwrap();
    let project = app.project();
    assert_eq!(
        project.midi_of(second.pitch),
        project.midi_of(first.pitch) + 12,
        "> moved the octave up"
    );
    assert_eq!(first.velocity, before);
    assert_eq!(second.velocity, 1.0, "Shift accents");
    assert!(note(&app, id, 2).is_none(), ". writes a rest");
}

#[test]
fn yank_and_paste_duplicate_a_placement_after_itself_and_copy_a_note() {
    let mut app = empty_app();
    placed_synth(&mut app, "Lead", &[1, 3, 5]);
    app.open_deck(DeckKind::Arrange).unwrap();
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
