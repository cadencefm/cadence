//! Unit tests covering typed `Action` domain execution, undo/redo,
//! and public `App` deck/overlay/focus controller helpers.
use crate::*;
use cadence_core::material::{NodeBody, Project};
use cadence_core::midi_map::MidiPadMode;
use cadence_core::mixer::EffectKind;
use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
use std::path::PathBuf;
use std::sync::Arc;

fn demo_memory_app() -> (App, Arc<MemoryHostIo>) {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let host_io: Arc<dyn HostIo> = Arc::clone(&io) as Arc<dyn HostIo>;
    let app = App::new_with_host_io(
        Project::demo(),
        PathBuf::from("/virtual/studio/demo.json"),
        host_io,
    )
    .unwrap();
    (app, io)
}

#[test]
fn cancelling_a_project_request_preserves_playback_and_redo() {
    let (mut app, _) = demo_memory_app();
    app.apply(Action::SetTempo { bpm: 131.0 }).unwrap();
    app.apply(Action::SetTempo { bpm: 148.0 }).unwrap();
    app.apply(Action::Undo).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(4);
    let lane = &app.project().lanes[0];
    app.apply(Action::Launch {
        lane: lane.id,
        entry: lane.launch[0],
        at: Some(Boundary::Bar),
    })
    .unwrap();
    let live = app.live_state();
    let revision = app.revision();
    assert!(app
        .apply(Action::New {
            title: Some(String::new())
        })
        .is_err());
    assert!(!app.project_replacement_pending());
    app.apply(Action::New {
        title: Some("Next".into()),
    })
    .unwrap();
    assert!(app.project_replacement_pending());
    assert!(app.apply(Action::New { title: None }).is_err());
    app.press_keys(["Esc"]).unwrap();
    assert!(!app.project_replacement_pending());
    assert_eq!(app.live_state(), live);
    assert_eq!(app.revision(), revision);
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.project().bpm.as_f64(), 148.0);
}

#[test]
fn project_prompt_and_save_as_own_input_until_the_choice_is_resolved() {
    use crate::pointer::{DragOp, SheetOp};
    let (mut app, io) = demo_memory_app();
    app.apply(Action::New {
        title: Some("Current".into()),
    })
    .unwrap();
    app.apply(Action::SetTempo { bpm: 131.0 }).unwrap();
    let current = app.project().clone();
    let next = Project::demo();
    let destination = PathBuf::from("/virtual/studio/next.json");
    io.insert_document(&destination, next.clone(), LiveFlags::default());
    app.apply(Action::Load {
        path: destination.clone(),
    })
    .unwrap();
    let revision = app.revision();
    for button in [2, 0] {
        assert!(app.project_replacement_pending());
        app.apply(Action::GetState).unwrap();
        app.apply(Action::Stop).unwrap();
        app.apply(Action::AudioPanic).unwrap();
        assert!(app.project_replacement_pending());
        assert!(app
            .apply(Action::InspectAssets)
            .unwrap()
            .inspection
            .is_some());
        assert!(app.apply(Action::SetTempo { bpm: 142.0 }).is_err());
        assert!(app
            .apply(Action::Save {
                path: destination.clone()
            })
            .is_err());
        app.apply_pointer_op(DragOp::SetRackFader {
            rack: RackRef::Master,
            norm: 0.2,
        })
        .unwrap();
        assert_eq!(app.project(), &current);
        assert_eq!(app.revision(), revision);
        let out = app
            .apply_pointer_op(
                app.overlay_stamp()
                    .unwrap()
                    .respond(SheetOp::ActivateButton(button)),
            )
            .unwrap();
        if let Some(request) = out.file_dialog {
            let saved = PathBuf::from("/virtual/studio/current.json");
            assert!(
                app.apply_file_dialog_result(request, saved.clone())
                    .unwrap()
                    .project_boundary
            );
            assert_eq!(io.saved_document(&saved).unwrap().0, current);
        }
    }
    assert!(!app.project_replacement_pending());
    assert_eq!(app.project(), &next);
    assert_eq!(io.saved_document(&destination).unwrap().0, next);
}

#[test]
fn save_and_open_reads_the_just_saved_project() {
    let (mut app, io) = demo_memory_app();
    let path = app.document().save_path().clone();
    io.insert_document(&path, app.project().clone(), app.flags().clone());
    app.apply(Action::SetTempo { bpm: 131.0 }).unwrap();
    app.apply(Action::Load { path: path.clone() }).unwrap();
    assert!(app.project_replacement_pending());
    app.press_keys(["Ctrl+s", "Ctrl+z"]).unwrap();
    assert_eq!(app.project().bpm.as_f64(), 131.0);
    assert_ne!(io.saved_document(&path).unwrap().0.bpm, app.project().bpm);
    assert!(app.press_keys(["Enter"]).unwrap()[0].project_boundary);
    assert!(!app.dirty());
    assert_eq!(app.project().bpm.as_f64(), 131.0);
    assert_eq!(&io.saved_document(&path).unwrap().0, app.project());
}

#[test]
fn a_failed_confirmed_open_keeps_both_directions_of_history_and_playback() {
    let (mut app, io) = demo_memory_app();
    let path = PathBuf::from("/virtual/studio/open.json");
    io.insert_document(&path, Project::empty(), LiveFlags::default());
    let source = app.document().save_path().clone();
    let start = app.project().clone();
    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    app.apply(Action::SetTempo { bpm: 151.0 }).unwrap();
    app.apply(Action::Undo).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(7);
    let current = app.project().clone();
    let revision = app.revision();
    let live = app.live_state();
    app.apply(Action::Load { path: path.clone() }).unwrap();
    let mut bad = Project::demo();
    bad.racks.clear();
    io.insert_document(&path, bad, LiveFlags::default());
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(app.project(), &current);
    assert_eq!(app.document().save_path(), &source);
    assert_eq!(app.revision(), revision);
    assert!(app.dirty());
    assert_eq!(app.live_state(), live);
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.project().bpm.as_f64(), 151.0);
    app.apply(Action::Undo).unwrap();
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &start);
    assert!(!app.dirty());
}

#[test]
fn a_rejected_take_path_leaves_the_original_project_recording() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut song = Project::demo();
    let mut voice = cadence_core::rack::RackPatch::default_sampler();
    voice.sampler_modules_mut().next().unwrap().2.path = Some("./tone.wav".into());
    *song.racks[0].voice_patch_mut().unwrap() = voice;
    // The recording's locator fits in its original folder. From the new
    // project, reaching the same recording would exceed the path limit.
    let source = PathBuf::from("/virtual")
        .join("long/".repeat(220))
        .join("song.json");
    let destination = PathBuf::from("/virtual/other/song.json");
    io.insert_document(&destination, Project::empty(), LiveFlags::default());
    let mut app = App::new_with_host_io(song, source.clone(), io).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(6);
    let active = app.take_recording().unwrap();
    let error = app.apply(Action::Load { path: destination }).unwrap_err();
    assert!(error.to_string().contains("Sample path"), "{error:#}");
    assert_eq!(app.take_recording(), Some(active));
    assert!(app.playing());
    assert_eq!(app.document().save_path(), &source);
    app.advance(4);
    app.apply(Action::Stop).unwrap();
    assert_eq!(app.current_take().unwrap().end_step, 10);
}

#[test]
fn new_project_undo_returns_to_its_initial_state_and_first_save_keeps_its_name() {
    let (mut app, io) = demo_memory_app();
    let original = app.document().save_path().clone();
    app.apply(Action::New {
        title: Some("Sketch".into()),
    })
    .unwrap();
    let blank = app.project().clone();
    assert!(app.document().is_untitled());
    assert!(!app.dirty());
    app.apply(Action::SetTempo { bpm: 139.0 }).unwrap();
    app.apply(Action::Undo).unwrap();
    assert!(!app.dirty());
    assert_eq!(app.project(), &blank);
    assert!(!app.apply(Action::Undo).unwrap().changed);
    app.apply(Action::Redo).unwrap();
    let path = PathBuf::from("/virtual/studio/new/song.json");
    app.apply(Action::Save { path: path.clone() }).unwrap();
    app.apply(Action::Undo).unwrap();
    assert!(app.dirty());
    assert!(!app.document().is_untitled());
    assert_eq!(app.document().save_path(), &path);
    app.press_keys(["Ctrl+s"]).unwrap();
    assert_eq!(io.saved_document(&path).unwrap().0, blank);
    assert!(io.saved_document(original).is_none());
    assert!(!app.dirty());
}

#[test]
fn addressed_value_mode_edits_and_scoped_curve_gestures_keep_distinct_breakpoints() {
    let demo = Project::demo();
    let visit = &demo.instances[0];
    for scope in [
        MaterialEditScope::SharedSection(visit.section),
        MaterialEditScope::ThisVisit(visit.id),
    ] {
        let mut app = App::new_in_memory(demo.clone(), "curves.json".into()).unwrap();
        let source = app.project().modulations[0].node;
        let initial = app.project().value_mode(source).unwrap();
        let set_source = Action::SetValueMode {
            node: source,
            mode: initial.toggle(),
        };
        app.apply(Action::SelectNode { node: source }).unwrap();
        let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
        app.apply_pointer_op(crate::pointer::MaterialOp::SetMaterialEditScope { tile, scope })
            .unwrap();
        let before = app.project().clone();
        app.apply(set_source.clone()).unwrap();
        assert_eq!(app.project().value_mode(source).unwrap(), initial.toggle());
        assert_eq!(app.project().nodes.len(), before.nodes.len());
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &before);

        app.execute_radial_command(RadialCommand::SetValueInterpolation(None))
            .unwrap();
        let (replacement, owner) = app
            .project()
            .resolve_node_override(scope.override_scope(), source);
        assert_eq!(owner, scope.override_scope());
        assert_ne!(replacement, source);
        assert_eq!(app.node(source), before.node(source));
        assert_eq!(
            app.project().value_mode(replacement).unwrap(),
            initial.toggle()
        );
        app.apply(Action::SetValue {
            node: replacement,
            step: 3,
            value: Some(0.37),
        })
        .unwrap();
        let scoped = app.project().clone();

        app.apply(set_source).unwrap();
        assert_eq!(app.project().value_mode(source).unwrap(), initial.toggle());
        assert_eq!(app.node(replacement), scoped.node(replacement));
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &scoped);

        app.execute_radial_command(RadialCommand::SetNodeValueMode {
            node_id: source,
            mode: initial,
        })
        .unwrap();
        let mut expected = scoped.clone();
        let NodeBody::Values { mode, .. } = &mut expected.node_mut(replacement).unwrap().body
        else {
            panic!("the override must remain a literal curve");
        };
        *mode = initial;
        assert_eq!(app.project(), &expected);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &scoped);
    }
}

#[test]
fn song_node_chain_and_filter_env_actions_apply_and_undo_cleanly() {
    let (mut app, _) = demo_memory_app();
    let orig_bpm = app.project().bpm.as_f64();
    let orig_bars = app.project().bars.get();
    let orig_root = app.project().root_midi;
    let orig_title = app.project().title.to_string();

    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    assert_eq!(app.project().bpm.as_f64(), 142.0);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().bpm.as_f64(), orig_bpm);

    app.apply(Action::SetBars { bars: 24 }).unwrap();
    assert_eq!(app.project().bars.get(), 24);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().bars.get(), orig_bars);

    let major = cadence_core::music::named_scale("major").unwrap();
    app.apply(Action::SetKey {
        root_midi: 60,
        scale: major.clone(),
    })
    .unwrap();
    assert_eq!(app.project().root_midi, 60);
    assert_eq!(app.project().scale, major);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().root_midi, orig_root);

    app.apply(Action::SetTitle {
        title: "Solstice".into(),
    })
    .unwrap();
    assert_eq!(app.project().title.as_str(), "Solstice");
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().title.as_str(), orig_title);

    app.apply(Action::SetTiming {
        launch: Some(Boundary::Beat),
        edits: Some(EditTiming::Launch),
        late_tolerance_steps: Some(2),
    })
    .unwrap();
    assert_eq!(app.project().timing.launch, Boundary::Beat);
    assert_eq!(app.project().timing.edits, EditTiming::Launch);
    assert_eq!(app.project().timing.late_tolerance_steps, 2);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().timing.edits, EditTiming::Now);

    // SetValueMode & ResizeNode.
    let val_id = app
        .project()
        .nodes
        .iter()
        .find(|n| {
            matches!(
                n.body,
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    ..
                }
            )
        })
        .unwrap()
        .id;
    let orig_mode = match &app.node(val_id).unwrap().body {
        NodeBody::Values { mode, .. } => *mode,
        _ => unreachable!(),
    };
    let next_mode = orig_mode.toggle();
    app.apply(Action::SetValueMode {
        node: val_id,
        mode: next_mode,
    })
    .unwrap();
    assert!(matches!(
        app.node(val_id).unwrap().body,
        NodeBody::Values { mode, .. } if mode == next_mode
    ));
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        app.node(val_id).unwrap().body,
        NodeBody::Values { mode, .. } if mode == orig_mode
    ));

    let notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    let orig_len = match &app.node(notes_id).unwrap().body {
        NodeBody::Notes { length_steps, .. } => *length_steps,
        _ => unreachable!(),
    };
    app.apply(Action::ResizeNode {
        node: notes_id,
        length: 8,
    })
    .unwrap();
    assert!(matches!(
        &app.node(notes_id).unwrap().body,
        NodeBody::Notes {
            length_steps: 8,
            ..
        }
    ));
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        &app.node(notes_id).unwrap().body,
        NodeBody::Notes { length_steps, .. } if *length_steps == orig_len
    ));

    // Wrap (unnamed inline stage), SetNodeBypass, ReorderChain, and Unwrap (auto-GC unnamed stage).
    let placement_id = app.project().lanes[0].placements[0].id;
    let orig_placed_node = app.placement(placement_id).unwrap().1.node;
    let site = ChainSite::Placement(placement_id);

    app.apply(Action::Wrap {
        site,
        transform: TransformOp::Transpose { semitones: 5 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let stage1 = app.placement(placement_id).unwrap().1.node;
    assert_ne!(stage1, orig_placed_node);
    assert_eq!(app.node(stage1).unwrap().name, None);

    app.apply(Action::SetNodeBypass {
        node: stage1,
        bypassed: true,
    })
    .unwrap();
    assert!(matches!(
        app.node(stage1).unwrap().body,
        NodeBody::Apply { bypassed: true, .. }
    ));

    app.apply(Action::Wrap {
        site,
        transform: TransformOp::Velocity { scale: 0.7 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let stage2 = app.placement(placement_id).unwrap().1.node;
    assert_ne!(stage2, stage1);

    // Move stage2 earlier (toward source), swapping stage1 and stage2.
    app.apply(Action::ReorderChain {
        site,
        stage: stage2,
        direction: -1,
    })
    .unwrap();
    assert_eq!(app.placement(placement_id).unwrap().1.node, stage1);

    // Unwrap both unnamed stages: both are garbage-collected automatically.
    app.apply(Action::Unwrap {
        site,
        stage: stage1,
    })
    .unwrap();
    assert!(app.node(stage1).is_none());
    assert_eq!(app.placement(placement_id).unwrap().1.node, stage2);

    app.apply(Action::Unwrap {
        site,
        stage: stage2,
    })
    .unwrap();
    assert!(app.node(stage2).is_none());
    assert_eq!(
        app.placement(placement_id).unwrap().1.node,
        orig_placed_node
    );

    // VaryNode, SetVariationStep, and DetachNode.
    app.apply(Action::VaryNode {
        base: notes_id,
        name: Some("Lead Var".into()),
    })
    .unwrap();
    let var_id = app.selected_node().unwrap();
    assert!(matches!(
        app.node(var_id).unwrap().body,
        NodeBody::Variation { base, .. } if base == notes_id
    ));
    app.apply(Action::SetVariationStep {
        node: var_id,
        step: 0,
        events: Some(vec![NoteEvent::degree(0, 5)]),
    })
    .unwrap();
    assert!(matches!(
        &app.node(var_id).unwrap().body,
        NodeBody::Variation { changes, .. } if changes.len() == 1
    ));
    app.apply(Action::DetachNode {
        node: var_id,
        name: Some("Lead Detached".into()),
    })
    .unwrap();
    let detached_id = app.selected_node().unwrap();
    assert_ne!(detached_id, var_id);
    assert!(matches!(
        app.node(detached_id).unwrap().body,
        NodeBody::Notes { .. }
    ));

    // SetSectionFeel preserves explicit Some(0.0) straight override (distinct from None inherit).
    let sec_id = app.project().sections[0].id;
    app.apply(Action::SetSectionFeel {
        section: sec_id,
        amount: Some(0.0),
    })
    .unwrap();
    assert_eq!(
        app.project().section(sec_id).unwrap().conductor.feel,
        Some(0.0)
    );
    app.apply(Action::SetSectionFeel {
        section: sec_id,
        amount: None,
    })
    .unwrap();
    assert_eq!(app.project().section(sec_id).unwrap().conductor.feel, None);

    // SetFilterEnvSource, SelectEffect, and SelectLane.
    let r0 = RackRef::Rack(app.project().racks[0].id);
    app.apply(Action::AddEffect {
        rack: r0,
        kind: "filter".into(),
    })
    .unwrap();
    let fx_id = app.project().racks[0].chain.last().unwrap().id;
    let rhythm_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Rhythm { .. }))
        .unwrap()
        .id;
    app.apply(Action::SetFilterEnvSource {
        device: fx_id,
        node: Some(rhythm_id),
    })
    .unwrap();
    assert!(matches!(
        app.effect(fx_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id == Some(rhythm_id)
    ));
    app.apply(Action::SetFilterEnvSource {
        device: fx_id,
        node: None,
    })
    .unwrap();
    assert!(matches!(
        app.effect(fx_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id.is_none()
    ));
    app.apply(Action::SelectEffect { device: fx_id }).unwrap();
    assert_eq!(app.detail(), Detail::Effect(fx_id));

    let lane0 = app.project().lanes[0].id;
    let lane0_rack = app.project().lanes[0].rack;
    app.apply(Action::SelectLane { lane: lane0 }).unwrap();
    assert_eq!(app.selected_lane(), Some(lane0));
    assert_eq!(app.detail(), Detail::Rack(RackRef::Rack(lane0_rack)));
}

#[test]
fn symmetric_crud_update_and_delete_actions_round_trip_with_undo() {
    let (mut app, _) = demo_memory_app();

    // UpdateLane + undo.
    let lane_id = app.project().lanes[0].id;
    let orig_lane = app.lane(lane_id).unwrap().clone();
    app.apply(Action::UpdateLane {
        lane: lane_id,
        rack: None,
        voice: Some(VoiceSlots {
            transpose: Some(7),
            dynamics: Some(0.65),
            feel: Some(0.1),
        }),
    })
    .unwrap();
    let updated = app.lane(lane_id).unwrap();
    assert_eq!(updated.voice.transpose, Some(7));
    assert!((updated.voice.dynamics.unwrap() - 0.65).abs() < 1e-6);
    assert_eq!(updated.voice.feel, Some(0.1));
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.lane(lane_id).unwrap(), &orig_lane);

    // UpdateDuck + DeleteDuck + undo.
    let duck_id = app.project().ducks[0].id;
    let orig_duck = app.project().ducks[0].clone();
    app.apply(Action::UpdateDuck {
        duck: duck_id,
        name: Some("TightPump".into()),
        source_lane: None,
        target: None,
        depth: Some(0.8),
        recovery_ms: Some(120.0),
    })
    .unwrap();
    let duck = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert_eq!(duck.name, "TightPump");
    assert!((duck.depth - 0.8).abs() < 1e-6);
    assert!((duck.recovery_ms - 120.0).abs() < 1e-3);
    app.apply(Action::DeleteDuck { duck: duck_id }).unwrap();
    assert!(app.project().ducks.iter().all(|d| d.id != duck_id));
    app.apply(Action::Undo).unwrap();
    assert!(app.project().ducks.iter().any(|d| d.id == duck_id));
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.project().ducks.iter().find(|d| d.id == duck_id),
        Some(&orig_duck)
    );

    // DeleteModulation + undo.
    let mod_id = app.project().modulations[0].id;
    app.apply(Action::DeleteModulation { modulation: mod_id })
        .unwrap();
    assert!(app.project().modulations.iter().all(|m| m.id != mod_id));
    app.apply(Action::Undo).unwrap();
    assert!(app.project().modulations.iter().any(|m| m.id == mod_id));

    // DeletePlacement + undo.
    let placement_id = app.project().lanes[0].placements[0].id;
    app.apply(Action::DeletePlacement {
        placement: placement_id,
    })
    .unwrap();
    assert!(app.placement(placement_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.placement(placement_id).is_some());

    // DeleteSection + undo.
    let section_id = app.project().sections[0].id;
    app.apply(Action::DeleteSection {
        section: section_id,
    })
    .unwrap();
    assert!(app.project().section(section_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.project().section(section_id).is_some());

    // DeleteLane + undo.
    app.apply(Action::DeleteLane { lane: lane_id }).unwrap();
    assert!(app.lane(lane_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.lane(lane_id).is_some());

    // DeleteNode (cascading safe delete) + undo.
    let node_id = app.project().nodes[0].id;
    app.apply(Action::DeleteNode { node: node_id }).unwrap();
    assert!(app.node(node_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.node(node_id).is_some());
}

#[test]
fn live_performance_midi_audio_and_asset_actions_execute_hermetically() {
    let (mut app, io) = demo_memory_app();

    // JumpSection (stopped + playing with explicit boundary).
    let sec1 = app.project().sections[1].id;
    let sec1_start = app.project().instances_of(sec1).first().unwrap().start_step;
    app.apply(Action::JumpSection {
        section: sec1,
        at: None,
    })
    .unwrap();
    assert_eq!(app.workspace().arrange().step, sec1_start);

    app.apply(Action::Play { playing: true }).unwrap();
    let sec0 = app.project().sections[0].id;
    app.apply(Action::JumpSection {
        section: sec0,
        at: Some(Boundary::Bar),
    })
    .unwrap();
    assert!(app.session().performance().pending_timeline().is_some());
    app.apply(Action::Stop).unwrap();

    // KeepOverride (single lane & all lanes) + undo.
    let lane0 = app.project().lanes[0].id;
    let node0 = app.project().lanes[0].launch[0].node;
    app.apply(Action::Launch {
        lane: lane0,
        entry: Launchable {
            node: node0,
            phase: PhaseMode::Song,
            offset_steps: 0,
        },
        at: Some(Boundary::Now),
    })
    .unwrap();
    let rev_before = app.revision();
    app.apply(Action::KeepOverride { lane: Some(lane0) })
        .unwrap();
    assert!(app.revision() > rev_before);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.revision(), rev_before + 2);
    app.apply(Action::KeepOverride { lane: None }).unwrap();

    // MIDI & Audio input config actions.
    app.apply(Action::SetMidiProfile {
        profile: "minilab3_daw".into(),
    })
    .unwrap();
    assert_eq!(app.config().midi_profile, "minilab3_daw");
    assert!(app
        .apply(Action::SetMidiProfile {
            profile: "not_a_profile".into(),
        })
        .is_err());

    app.apply(Action::SetMidiPadMode {
        mode: MidiPadMode::Mutes,
    })
    .unwrap();
    assert_eq!(app.config().midi_pad_mode, MidiPadMode::Mutes);

    app.apply(Action::SetMidiPickup { enabled: false }).unwrap();
    assert!(!app.config().midi_pickup);

    let out = app
        .apply(Action::ConfigureAudioInput {
            device: Some(Some("Studio Mic".into())),
            mode: Some(AudioInputMode::MonoRight),
            latency_ms: Some(12.5),
            monitor: Some(InputMonitorMode::Auto),
        })
        .unwrap();
    assert_eq!(
        app.config().audio_input_device.as_deref(),
        Some("Studio Mic")
    );
    assert_eq!(app.config().audio_input_mode, AudioInputMode::MonoRight);
    assert!((app.config().audio_input_latency_ms - 12.5).abs() < 1e-4);
    assert_eq!(app.config().audio_input_monitor, InputMonitorMode::Auto);
    assert!(out.audio_input_reconfigure.is_some());

    app.apply(Action::ConfigureAudioInput {
        device: Some(None),
        mode: None,
        latency_ms: None,
        monitor: None,
    })
    .unwrap();
    assert_eq!(app.config().audio_input_device, None);
    assert!(app
        .apply(Action::ConfigureAudioInput {
            device: None,
            mode: None,
            latency_ms: Some(f32::NAN),
            monitor: None,
        })
        .is_err());

    // SavePreset, ReloadPresets, LoadGrooveBank, ReloadGrooveBank, SaveBundle via MemoryHostIo.
    let rack0 = app.project().voice_racks().next().unwrap().id;
    let preset_path = PathBuf::from("/virtual/studio/presets/custom_lead.json");
    app.apply(Action::SavePreset {
        rack: rack0,
        path: preset_path.clone(),
    })
    .unwrap();
    assert!(io.is_file(&preset_path));

    let out = app.apply(Action::ReloadPresets).unwrap();
    assert!(out.changed);

    let groove_path = PathBuf::from("/virtual/studio/presets/filter_grooves.json");
    let groove_cat = cadence_core::filter_patterns::FilterGrooveCatalog::from_grooves(vec![
        cadence_core::filter_patterns::FilterEnvPreset {
            id: 0,
            name: "Pulse4".into(),
            category: "House".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: vec![127, 0, 0, 0],
        },
    ])
    .unwrap();
    io.insert_filter_grooves_file(&groove_path, groove_cat);
    app.apply(Action::LoadGrooveBank {
        path: groove_path.clone(),
    })
    .unwrap();
    assert_eq!(app.filter_grooves().len(), 1);
    app.apply(Action::ReloadGrooveBank).unwrap();

    let bundle_dir = PathBuf::from("/virtual/studio/export_bundle");
    app.apply(Action::SaveBundle {
        dir: bundle_dir.clone(),
    })
    .unwrap();
    assert!(io.is_file(&bundle_dir.join("project.json")));
}

#[test]
fn public_view_focus_and_overlay_helpers_control_session_state() {
    let (mut app, _) = demo_memory_app();

    // Deck opening & zoom.
    app.open_deck(DeckKind::Mixer).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
    app.set_zoomed(true);
    assert!(app.layout().zoomed());
    app.toggle_zoom();
    assert!(!app.layout().zoomed());

    // Mixer slot & Macro slot & Arrange cursor.
    app.set_mixer_slot(MixerSlot::Pan);
    assert_eq!(app.mixer_ui().slot(), MixerSlot::Pan);
    app.open_deck(DeckKind::Macros).unwrap();
    app.set_macro_slot(3);
    assert_eq!(app.macro_ui().slot(), 3);

    let lane0 = app.project().lanes[0].id;
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_arrange_cursor(Some(lane0), 16);
    assert_eq!(app.selected_lane(), Some(lane0));
    assert_eq!(app.workspace().arrange().step, 16);

    // Graph & dual-live Bank focus.
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Composition);
    assert_eq!(app.workspace().graph().mode(), GraphMode::Composition);
    app.open_deck(DeckKind::Bank).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Bank));

    // Devices tab.
    app.open_devices_tab(DevicesTab::Audio);
    assert_eq!(app.capture().devices().tab, DevicesTab::Audio);
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Midi));

    // Object deck openers + Rack tab/slot + control cursor.
    let rack0 = app.project().voice_racks().next().unwrap().id;
    let rack0_ref = RackRef::Rack(rack0);
    app.open_rack(rack0_ref).unwrap();
    assert_eq!(app.detail(), Detail::Rack(rack0_ref));
    app.set_rack_tab(RackTab::Patchbay);
    assert_eq!(app.workspace().rack_ui().tab, RackTab::Patchbay);
    app.set_rack_tab(RackTab::Panel);
    app.set_rack_panel_slot(1);
    assert_eq!(app.workspace().rack_ui().panel_slot, 1);
    app.set_control_cursor(1);
    assert!(app.workspace().control_cursor() <= 1);

    app.open_lane(lane0).unwrap();
    assert_eq!(app.selected_lane(), Some(lane0));
    assert_eq!(
        app.workspace().score_state().inline_focus,
        crate::layout::ScoreInlineFocus::Lane(lane0)
    );

    let placement0 = app.project().lanes[0].placements[0].id;
    app.open_placement(placement0).unwrap();
    assert_eq!(app.selected_placement(), Some(placement0));
    assert_eq!(
        app.workspace().score_state().inline_focus,
        crate::layout::ScoreInlineFocus::Placement(placement0)
    );

    app.open_rack(RackRef::Master).unwrap();
    assert_eq!(app.detail(), Detail::Rack(RackRef::Master));

    app.apply(Action::AddEffect {
        rack: rack0_ref,
        kind: "filter".into(),
    })
    .unwrap();
    let fx_id = app.rack(rack0).unwrap().chain.last().unwrap().id;
    app.open_effect(fx_id).unwrap();
    assert_eq!(app.detail(), Detail::Effect(fx_id));

    // Modeless Studio, Jam, Phrase Bloom Compose, and Step Insert modes.
    assert_eq!(app.mode_name(), "STUDIO");

    app.set_jam_mode(true);
    assert!(app.is_jam());
    app.set_jam_mode(false);
    assert!(!app.is_jam());

    let notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.mode_name(), "COMPOSE");
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");

    // Overlays: Settings, Help, SongProperties, PresetBrowser, GrooveBrowser, Palette.
    app.open_settings_view();
    assert!(app.show_settings());

    app.open_help_view(Some(HelpTab::SoundFx), 2);
    assert!(app.show_help());
    assert_eq!(
        app.build_help_view().active_tab,
        HelpTab::ALL
            .iter()
            .position(|&t| t == HelpTab::SoundFx)
            .unwrap()
    );
    assert_eq!(app.overlays().card_scroll().unwrap(), 2);

    app.open_song_properties_view(SongPropRow::Tempo, false);
    assert!(app.song_properties_view().is_some());

    app.open_palette_view("bpm ");
    assert_eq!(app.command_line(), Some("bpm "));

    app.open_rack(rack0_ref).unwrap();
    app.open_preset_browser_view().unwrap();
    assert!(app.preset_browser_view().is_some());
    app.cancel_active_preview_browser().unwrap();

    app.open_groove_browser_view(fx_id).unwrap();
    assert!(app.groove_browser_view().is_some());
    app.cancel_active_preview_browser().unwrap();

    // Sample deck view & Sample edit picker (requires a Sampler Voice Rack).
    app.apply(Action::CreateRack {
        name: "Smp".into(),
        role: RackRole::Voice,
        sound: Some(workflow::SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    app.open_deck(crate::DeckKind::Sample).unwrap();
    assert!(app.sample_deck_focused());
    // Without a loaded audio file, open_sample_edit_picker_view errors cleanly instead of panicking.
    assert!(app.open_sample_edit_picker_view().is_err());
}

#[test]
fn rename_rack_and_section_duplicate_name_guards() {
    let mut app = App::new_in_memory(Project::demo(), "guards.json".into()).unwrap();
    let rack0 = app.doc().project().racks[0].id;
    let orig_name = app.doc().project().racks[0].name.clone();
    let rack1_name = app.doc().project().racks[1].name.clone();

    // Action::RenameRack trims whitespace, supports Undo/Redo, and rejects empty/colliding names.
    app.apply(Action::RenameRack {
        rack: rack0,
        name: "  Acid Lead  ".into(),
    })
    .unwrap();
    assert_eq!(app.rack(rack0).unwrap().name, "Acid Lead");
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.rack(rack0).unwrap().name, orig_name);
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.rack(rack0).unwrap().name, "Acid Lead");
    assert!(app
        .apply(Action::RenameRack {
            rack: rack0,
            name: "   ".into(),
        })
        .is_err());
    assert!(app
        .apply(Action::RenameRack {
            rack: rack0,
            name: rack1_name.to_ascii_uppercase(),
        })
        .is_err());

    // Action::CreateSection and Action::RenameSection reject case-insensitive duplicate names.
    let start = (app.project().bars.get() as u32) * 16;
    app.apply(Action::CreateSection {
        name: "Intro".into(),
        start_step: start,
        length_steps: 32,
    })
    .unwrap();
    let dup_err = app
        .apply(Action::CreateSection {
            name: "intro".into(),
            start_step: start + 32,
            length_steps: 32,
        })
        .unwrap_err()
        .to_string();
    assert!(dup_err.contains("exists"), "{dup_err}");

    app.apply(Action::CreateSection {
        name: "Bridge".into(),
        start_step: start + 32,
        length_steps: 32,
    })
    .unwrap();
    let bridge_id = app
        .project()
        .sections
        .iter()
        .find(|s| s.name == "Bridge")
        .unwrap()
        .id;
    assert!(app
        .apply(Action::RenameSection {
            section: bridge_id,
            name: "INTRO".into(),
        })
        .is_err());
    // Renaming a section to its own name (different casing) is allowed.
    app.apply(Action::RenameSection {
        section: bridge_id,
        name: "bridge".into(),
    })
    .unwrap();
    assert_eq!(
        app.project()
            .sections
            .iter()
            .find(|s| s.id == bridge_id)
            .unwrap()
            .name,
        "bridge"
    );
}
