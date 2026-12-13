//! Unit tests covering typed `Action` domain execution, undo/redo,
//! and command targeting across lenses and overlays.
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
fn addressed_value_mode_edits_and_scoped_curve_gestures_keep_distinct_breakpoints() {
    let demo = Project::demo();
    let visit = &demo.instances[0];
    for scope in [
        MaterialEditScope::SharedSection(visit.section),
        MaterialEditScope::ThisVisit(visit.id),
    ] {
        let mut app = App::new_in_memory(demo.clone(), "curves.json".into()).unwrap();
        let source = app.document().project().modulations[0].node;
        let initial = app.document().project().value_mode(source).unwrap();
        let set_source = Action::SetValueMode {
            node: source,
            mode: initial.toggle(),
        };
        app.apply(Action::SelectNode { node: source }).unwrap();
        let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
        app.apply(crate::pointer::MaterialOp::SetMaterialEditScope { tile, scope })
            .unwrap();
        let before = app.document().project().clone();
        app.apply(set_source.clone()).unwrap();
        assert_eq!(
            app.document().project().value_mode(source).unwrap(),
            initial.toggle()
        );
        assert_eq!(app.document().project().nodes.len(), before.nodes.len());
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.document().project(), &before);

        crate::pointer::choose_petal(
            &mut app,
            RadialTarget::Leader(RadialLeader::Interpolation),
            |cmd| matches!(cmd, RadialCommand::SetValueInterpolation(None)),
        );
        let (replacement, owner) = app
            .document()
            .project()
            .resolve_node_override(scope.override_scope(), source);
        assert_eq!(owner, scope.override_scope());
        assert_ne!(replacement, source);
        assert_eq!(app.document().project().node(source), before.node(source));
        assert_eq!(
            app.document().project().value_mode(replacement).unwrap(),
            initial.toggle()
        );
        app.apply(Action::SetValue {
            node: replacement,
            step: 3,
            value: Some(0.37),
        })
        .unwrap();
        let scoped = app.document().project().clone();

        app.apply(set_source).unwrap();
        assert_eq!(
            app.document().project().value_mode(source).unwrap(),
            initial.toggle()
        );
        assert_eq!(
            app.document().project().node(replacement),
            scoped.node(replacement)
        );
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.document().project(), &scoped);

        crate::pointer::choose_petal(
            &mut app,
            RadialTarget::PatternStep {
                node_id: source,
                step: 3,
            },
            |cmd| matches!(cmd,RadialCommand::SetNodeValueMode {mode,..} if *mode==initial),
        );
        let mut expected = scoped.clone();
        let NodeBody::Values { mode, .. } = &mut expected.node_mut(replacement).unwrap().body
        else {
            panic!("the override must remain a literal curve");
        };
        *mode = initial;
        assert_eq!(app.document().project(), &expected);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.document().project(), &scoped);
    }
}

#[test]
fn song_node_chain_and_filter_env_actions_apply_and_undo_cleanly() {
    let (mut app, _) = demo_memory_app();
    let orig_bpm = app.document().project().bpm.as_f64();
    let orig_bars = app.document().project().bars.get();
    let orig_root = app.document().project().root_midi;
    let orig_title = app.document().project().title.to_string();

    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), orig_bpm);

    app.apply(Action::SetBars { bars: 24 }).unwrap();
    assert_eq!(app.document().project().bars.get(), 24);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().project().bars.get(), orig_bars);

    let major = cadence_core::music::named_scale("major").unwrap();
    app.apply(Action::SetKey {
        root_midi: 60,
        scale: major.clone(),
    })
    .unwrap();
    assert_eq!(app.document().project().root_midi, 60);
    assert_eq!(app.document().project().scale, major);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().project().root_midi, orig_root);

    app.apply(Action::SetTitle {
        title: "Solstice".into(),
    })
    .unwrap();
    assert_eq!(app.document().project().title.as_str(), "Solstice");
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().project().title.as_str(), orig_title);

    app.apply(Action::SetTiming {
        launch: Some(Boundary::Beat),
        edits: Some(EditTiming::Launch),
        late_tolerance_steps: Some(2),
    })
    .unwrap();
    assert_eq!(app.document().project().timing.launch, Boundary::Beat);
    assert_eq!(app.document().project().timing.edits, EditTiming::Launch);
    assert_eq!(app.document().project().timing.late_tolerance_steps, 2);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().project().timing.edits, EditTiming::Now);

    // SetValueMode & ResizeNode.
    let val_id = app
        .document()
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
    let orig_mode = match &app.document().project().node(val_id).unwrap().body {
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
        app.document().project().node(val_id).unwrap().body,
        NodeBody::Values { mode, .. } if mode == next_mode
    ));
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        app.document().project().node(val_id).unwrap().body,
        NodeBody::Values { mode, .. } if mode == orig_mode
    ));

    let notes_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    let orig_len = match &app.document().project().node(notes_id).unwrap().body {
        NodeBody::Notes { length_steps, .. } => *length_steps,
        _ => unreachable!(),
    };
    app.apply(Action::ResizeNode {
        node: notes_id,
        length: 8,
    })
    .unwrap();
    assert!(matches!(
        &app.document().project().node(notes_id).unwrap().body,
        NodeBody::Notes {
            length_steps: 8,
            ..
        }
    ));
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        &app.document().project().node(notes_id).unwrap().body,
        NodeBody::Notes { length_steps, .. } if *length_steps == orig_len
    ));

    // Wrap (unnamed inline stage), SetNodeBypass, ReorderChain, and Unwrap (auto-GC unnamed stage).
    let placement_id = app.document().project().lanes[0].placements[0].id;
    let orig_placed_node = app
        .document()
        .project()
        .placement(placement_id)
        .unwrap()
        .1
        .node;
    let site = ChainSite::Placement(placement_id);

    app.apply(Action::Wrap {
        site,
        transform: TransformOp::Transpose { semitones: 5 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let stage1 = app
        .document()
        .project()
        .placement(placement_id)
        .unwrap()
        .1
        .node;
    assert_ne!(stage1, orig_placed_node);
    assert_eq!(app.document().project().node(stage1).unwrap().name, None);

    app.apply(Action::SetNodeBypass {
        node: stage1,
        bypassed: true,
    })
    .unwrap();
    assert!(matches!(
        app.document().project().node(stage1).unwrap().body,
        NodeBody::Apply { bypassed: true, .. }
    ));

    app.apply(Action::Wrap {
        site,
        transform: TransformOp::Velocity { scale: 0.7 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let stage2 = app
        .document()
        .project()
        .placement(placement_id)
        .unwrap()
        .1
        .node;
    assert_ne!(stage2, stage1);

    // Move stage2 earlier (toward source), swapping stage1 and stage2.
    app.apply(Action::ReorderChain {
        site,
        stage: stage2,
        direction: -1,
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .placement(placement_id)
            .unwrap()
            .1
            .node,
        stage1
    );

    // Unwrap both unnamed stages: both are garbage-collected automatically.
    app.apply(Action::Unwrap {
        site,
        stage: stage1,
    })
    .unwrap();
    assert!(app.document().project().node(stage1).is_none());
    assert_eq!(
        app.document()
            .project()
            .placement(placement_id)
            .unwrap()
            .1
            .node,
        stage2
    );

    app.apply(Action::Unwrap {
        site,
        stage: stage2,
    })
    .unwrap();
    assert!(app.document().project().node(stage2).is_none());
    assert_eq!(
        app.document()
            .project()
            .placement(placement_id)
            .unwrap()
            .1
            .node,
        orig_placed_node
    );

    // VaryNode, SetVariationStep, and DetachNode.
    app.apply(Action::VaryNode {
        base: notes_id,
        name: Some("Lead Var".into()),
    })
    .unwrap();
    let var_id = app.editor().workspace().selection().node().unwrap();
    assert!(matches!(
        app.document().project().node(var_id).unwrap().body,
        NodeBody::Variation { base, .. } if base == notes_id
    ));
    app.apply(Action::SetVariationStep {
        node: var_id,
        step: 0,
        events: Some(vec![NoteEvent::degree(0, 5)]),
    })
    .unwrap();
    assert!(matches!(
        &app.document().project().node(var_id).unwrap().body,
        NodeBody::Variation { changes, .. } if changes.len() == 1
    ));
    app.apply(Action::DetachNode {
        node: var_id,
        name: Some("Lead Detached".into()),
    })
    .unwrap();
    let detached_id = app.editor().workspace().selection().node().unwrap();
    assert_ne!(detached_id, var_id);
    assert!(matches!(
        app.document().project().node(detached_id).unwrap().body,
        NodeBody::Notes { .. }
    ));

    // SetSectionFeel preserves explicit Some(0.0) straight override (distinct from None inherit).
    let sec_id = app.document().project().sections[0].id;
    app.apply(Action::SetSectionFeel {
        section: sec_id,
        amount: Some(0.0),
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .section(sec_id)
            .unwrap()
            .conductor
            .feel,
        Some(0.0)
    );
    app.apply(Action::SetSectionFeel {
        section: sec_id,
        amount: None,
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .section(sec_id)
            .unwrap()
            .conductor
            .feel,
        None
    );

    // SetFilterEnvSource, SelectEffect, and SelectLane.
    let r0 = RackRef::Rack(app.document().project().racks[0].id);
    app.apply(Action::AddEffect {
        rack: r0,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let fx_id = app.document().project().racks[0].chain.last().unwrap().id;
    let rhythm_id = app
        .document()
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
        app.document().project().device(fx_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id == Some(rhythm_id)
    ));
    app.apply(Action::SetFilterEnvSource {
        device: fx_id,
        node: None,
    })
    .unwrap();
    assert!(matches!(
        app.document().project().device(fx_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id.is_none()
    ));
    app.apply(Action::SelectEffect { device: fx_id }).unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Effect(fx_id));

    let lane0 = app.document().project().lanes[0].id;
    let lane0_rack = app.document().project().lanes[0].rack;
    app.apply(Action::SelectLane { lane: lane0 }).unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(lane0));
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(lane0_rack))
    );
}

#[test]
fn symmetric_crud_update_and_delete_actions_round_trip_with_undo() {
    let (mut app, _) = demo_memory_app();

    // UpdateLane + undo.
    let lane_id = app.document().project().lanes[0].id;
    let orig_lane = app.document().project().lane(lane_id).unwrap().clone();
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
    let updated = app.document().project().lane(lane_id).unwrap();
    assert_eq!(updated.voice.transpose, Some(7));
    assert!((updated.voice.dynamics.unwrap() - 0.65).abs() < 1e-6);
    assert_eq!(updated.voice.feel, Some(0.1));
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().project().lane(lane_id).unwrap(), &orig_lane);

    // UpdateDuck + DeleteDuck + undo.
    let duck_id = app.document().project().ducks[0].id;
    let orig_duck = app.document().project().ducks[0].clone();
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
        .document()
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert_eq!(duck.name, "TightPump");
    assert!((duck.depth - 0.8).abs() < 1e-6);
    assert!((duck.recovery_ms - 120.0).abs() < 1e-3);
    app.apply(Action::DeleteDuck { duck: duck_id }).unwrap();
    assert!(app
        .document()
        .project()
        .ducks
        .iter()
        .all(|d| d.id != duck_id));
    app.apply(Action::Undo).unwrap();
    assert!(app
        .document()
        .project()
        .ducks
        .iter()
        .any(|d| d.id == duck_id));
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck_id),
        Some(&orig_duck)
    );

    // DeleteModulation + undo.
    let mod_id = app.document().project().modulations[0].id;
    app.apply(Action::DeleteModulation { modulation: mod_id })
        .unwrap();
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .all(|m| m.id != mod_id));
    app.apply(Action::Undo).unwrap();
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .any(|m| m.id == mod_id));

    // DeletePlacement + undo.
    let placement_id = app.document().project().lanes[0].placements[0].id;
    app.apply(Action::DeletePlacement {
        placement: placement_id,
    })
    .unwrap();
    assert!(app.document().project().placement(placement_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.document().project().placement(placement_id).is_some());

    // DeleteSection + undo.
    let section_id = app.document().project().sections[0].id;
    app.apply(Action::DeleteSection {
        section: section_id,
    })
    .unwrap();
    assert!(app.document().project().section(section_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.document().project().section(section_id).is_some());

    // DeleteLane + undo.
    app.apply(Action::DeleteLane { lane: lane_id }).unwrap();
    assert!(app.document().project().lane(lane_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.document().project().lane(lane_id).is_some());

    // DeleteNode (cascading safe delete) + undo.
    let node_id = app.document().project().nodes[0].id;
    app.apply(Action::DeleteNode { node: node_id }).unwrap();
    assert!(app.document().project().node(node_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.document().project().node(node_id).is_some());
}

#[test]
fn live_performance_midi_audio_and_asset_actions_execute_hermetically() {
    let (mut app, io) = demo_memory_app();

    // JumpSection (stopped + playing with explicit boundary).
    let sec1 = app.document().project().sections[1].id;
    let sec1_start = app
        .document()
        .project()
        .instances_of(sec1)
        .first()
        .unwrap()
        .start_step;
    app.apply(Action::JumpSection {
        section: sec1,
        at: None,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, sec1_start);

    app.apply(Action::Play { playing: true }).unwrap();
    let sec0 = app.document().project().sections[0].id;
    app.apply(Action::JumpSection {
        section: sec0,
        at: Some(Boundary::Bar),
    })
    .unwrap();
    assert!(app.playback().performance().pending_timeline().is_some());
    app.apply(Action::Stop).unwrap();

    // KeepOverride (single lane & all lanes) + undo.
    let lane0 = app.document().project().lanes[0].id;
    let node0 = app.document().project().lanes[0].launch[0].node;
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
    let rev_before = app.document().revision();
    app.apply(Action::KeepOverride { lane: Some(lane0) })
        .unwrap();
    assert!(app.document().revision() > rev_before);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().revision(), rev_before + 2);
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
    let rack0 = app.document().project().voice_racks().next().unwrap().id;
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
    assert_eq!(app.assets().filter_grooves().len(), 1);
    app.apply(Action::ReloadGrooveBank).unwrap();

    let bundle_dir = PathBuf::from("/virtual/studio/export_bundle");
    app.apply(Action::SaveBundle {
        dir: bundle_dir.clone(),
    })
    .unwrap();
    assert!(io.is_file(&bundle_dir.join("project.json")));
}

#[test]
fn commands_resolve_lens_focus_and_overlay_targets() {
    let (mut app, _) = demo_memory_app();

    // Deck opening & zoom.
    app.apply(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Mixer)
    );
    if !app.layout().zoomed() {
        app.apply(crate::StudioCommand::ToggleZoom).unwrap();
    }
    assert!(app.layout().zoomed());
    app.apply(crate::StudioCommand::ToggleZoom).unwrap();
    assert!(!app.layout().zoomed());

    // Mixer slot & Macro slot & Arrange cursor.
    app.apply(crate::Cursor::Mixer(MixerSlot::Pan)).unwrap();
    assert_eq!(app.editor().workspace().mixer().slot(), MixerSlot::Pan);
    app.apply(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    app.apply(crate::Cursor::Macro(3)).unwrap();
    assert_eq!(app.editor().workspace().macros().slot(), 3);

    let lane0 = app.document().project().lanes[0].id;
    app.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
    app.apply(crate::Cursor::Score(Some(lane0), 16)).unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(lane0));
    assert_eq!(app.editor().workspace().arrange().step, 16);

    // Graph & dual-live Bank focus.
    app.apply(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    app.apply(StudioCommand::SetGraphMode(GraphMode::Composition))
        .unwrap();
    assert_eq!(
        app.editor().workspace().graph().mode(),
        GraphMode::Composition
    );
    app.apply(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Bank)
    );

    // Devices tab.
    app.apply(StudioCommand::GoDevices(DevicesTab::Audio))
        .unwrap();
    assert_eq!(app.devices().tab, DevicesTab::Audio);
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Midi)
    );

    // Object deck openers + Rack tab/slot + control cursor.
    let rack0 = app.document().project().voice_racks().next().unwrap().id;
    let rack0_ref = RackRef::Rack(rack0);
    app.apply(StudioCommand::OpenRack(rack0_ref)).unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Rack(rack0_ref));
    app.apply(StudioCommand::SetRackTab(RackTab::Patchbay))
        .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    app.apply(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.apply(crate::Cursor::Panel(1)).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().panel_slot, 1);
    app.apply(crate::Cursor::Control(1)).unwrap();
    assert!(app.editor().workspace().control_cursor() <= 1);

    app.apply(StudioCommand::InspectLane(lane0)).unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(lane0));
    assert_eq!(
        app.editor().workspace().score_state().inline_focus,
        crate::layout::ScoreInlineFocus::Lane(lane0)
    );

    let placement0 = app.document().project().lanes[0].placements[0].id;
    app.apply(StudioCommand::OpenPlacement(placement0)).unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(placement0)
    );
    assert_eq!(
        app.editor().workspace().score_state().inline_focus,
        crate::layout::ScoreInlineFocus::Placement(placement0)
    );

    app.apply(StudioCommand::OpenRack(RackRef::Master)).unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Master)
    );

    app.apply(Action::AddEffect {
        rack: rack0_ref,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let fx_id = app
        .document()
        .project()
        .rack(rack0)
        .unwrap()
        .chain
        .last()
        .unwrap()
        .id;
    app.apply(StudioCommand::OpenEffect(fx_id)).unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Effect(fx_id));

    // Modeless Studio, Jam, Phrase Bloom Compose, and Step Insert modes.
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    app.apply(crate::StudioCommand::ToggleJam).unwrap();
    assert!(app.bindings().jamming());
    app.apply(crate::StudioCommand::LeaveJam).unwrap();
    assert!(!app.bindings().jamming());

    let notes_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "COMPOSE");
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // Overlays: Settings, Help, SongProperties, PresetBrowser, GrooveBrowser, Palette.
    app.apply(crate::StudioCommand::OpenSettings).unwrap();
    assert!(app.editor().show_settings());

    app.apply(crate::StudioCommand::OpenHelp {
        tab: Some(HelpTab::SoundFx),
        scroll: 2,
    })
    .unwrap();
    assert!(app.editor().show_help());
    assert_eq!(
        app.projection(&Default::default())
            .build_help_view()
            .active_tab,
        HelpTab::ALL
            .iter()
            .position(|&t| t == HelpTab::SoundFx)
            .unwrap()
    );
    assert_eq!(app.editor().overlays().card_scroll().unwrap(), 2);

    app.apply(crate::StudioCommand::SongProperties {
        row: SongPropRow::Tempo,
        edit: false,
    })
    .unwrap();
    assert!(app
        .projection(&Default::default())
        .song_properties()
        .is_some());

    app.apply(crate::StudioCommand::OpenPalette).unwrap();
    app.press_keys([crate::KeyStep::text("bpm ")]).unwrap();
    assert_eq!(
        app.projection(&Default::default())
            .palette()
            .map(|p| p.query)
            .as_deref(),
        Some("bpm ")
    );

    app.apply(StudioCommand::OpenRack(rack0_ref)).unwrap();
    app.apply(crate::StudioCommand::BrowsePresets(
        app.editor()
            .workspace()
            .active_voice_rack(app.document().project()),
    ))
    .unwrap();
    assert!(app
        .projection(&Default::default())
        .preset_browser()
        .is_some());
    app.apply(crate::StudioCommand::DismissOverlay).unwrap();

    app.apply(crate::StudioCommand::BrowseFilterGrooves(Some(fx_id)))
        .unwrap();
    assert!(app
        .projection(&Default::default())
        .groove_browser()
        .is_some());
    app.apply(crate::StudioCommand::DismissOverlay).unwrap();

    // An empty Sampler has no destructive audio operations.
    app.apply(Action::CreateRack {
        name: "Smp".into(),
        role: RackRole::Voice,
        sound: Some(workflow::SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    app.apply(StudioCommand::GoDeck(crate::DeckKind::Sample))
        .unwrap();
    assert!(app.editor().workspace().sample_deck_focused());
    app.press_key("q").unwrap();
    let ring = app
        .editor()
        .overlays()
        .radial()
        .unwrap()
        .active_ring()
        .unwrap();
    assert!(!ring.petals.iter().any(|petal| petal.label == "Process WAV"));
}

#[test]
fn rename_rack_and_section_duplicate_name_guards() {
    let mut app = App::new_in_memory(Project::demo(), "guards.json".into()).unwrap();
    let rack0 = app.document().project().racks[0].id;
    let orig_name = app.document().project().racks[0].name.clone();
    let rack1_name = app.document().project().racks[1].name.clone();

    // Action::RenameRack trims whitespace, supports Undo/Redo, and rejects empty/colliding names.
    app.apply(Action::RenameRack {
        rack: rack0,
        name: "  Acid Lead  ".into(),
    })
    .unwrap();
    assert_eq!(
        app.document().project().rack(rack0).unwrap().name,
        "Acid Lead"
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.document().project().rack(rack0).unwrap().name,
        orig_name
    );
    app.apply(Action::Redo).unwrap();
    assert_eq!(
        app.document().project().rack(rack0).unwrap().name,
        "Acid Lead"
    );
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
    let start = (app.document().project().bars.get() as u32) * 16;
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
        .document()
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
        app.document()
            .project()
            .sections
            .iter()
            .find(|s| s.id == bridge_id)
            .unwrap()
            .name,
        "bridge"
    );
}
