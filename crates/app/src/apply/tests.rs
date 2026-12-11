//! Unit tests covering typed `Action` JSON serialization, domain execution, undo/redo,
//! and public `App` deck/overlay/focus controller helpers.
use crate::*;
use cadence_core::material::{
    Boundary, ConductorSlots, EditTiming, Launchable, NodeBody, PhaseMode, Project, TransformOp,
    VoiceSlots,
};
use cadence_core::midi_map::MidiPadMode;
use cadence_core::mixer::{EffectKind, RackRef, RackRole};
use cadence_core::params::ValueMode;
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
fn typed_actions_round_trip_through_json_without_loss() {
    let actions: Vec<Action> = vec![
        Action::SelectEffect { device: 42 },
        Action::SelectLane { lane: 7 },
        Action::SelectNode { node: 3 },
        Action::KeepOverride { lane: None },
        Action::KeepOverride { lane: Some(3) },
        Action::KeepLiveValue {
            target: ParamRef::Macro { index: 0 },
            flatten: false,
        },
        Action::KeepLiveValue {
            target: ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            },
            flatten: true,
        },
        Action::KeepAllLiveValues { flatten: false },
        Action::KeepAllLiveValues { flatten: true },
        Action::JumpSection {
            section: 11,
            at: None,
        },
        Action::JumpSection {
            section: 11,
            at: Some(Boundary::Bar),
        },
        Action::SetFilterEnvSource {
            device: 9,
            node: Some(3),
        },
        Action::SetFilterEnvSource {
            device: 9,
            node: None,
        },
        Action::DeleteNode { node: 2 },
        Action::DeleteLane { lane: 4 },
        Action::DeletePlacement { placement: 5 },
        Action::DeleteSection { section: 6 },
        Action::DeleteModulation { modulation: 7 },
        Action::DeleteDuck { duck: 8 },
        Action::UpdateLane {
            lane: 1,
            rack: Some(3),
            voice: Some(VoiceSlots {
                transpose: Some(-12),
                dynamics: Some(0.85),
                feel: Some(0.15),
            }),
        },
        Action::UpdateDuck {
            duck: 4,
            name: Some("Pump".into()),
            source_lane: Some(2),
            target: Some(RackRef::Rack(1)),
            depth: Some(0.7),
            recovery_ms: Some(180.0),
        },
        Action::SetTempo { bpm: 124.5 },
        Action::SetBars { bars: 32 },
        Action::SetKey {
            root_midi: 60,
            scale: vec![0, 2, 4, 5, 7, 9, 11],
        },
        Action::SetTitle {
            title: "Night Drive".into(),
        },
        Action::SetTiming {
            launch: Some(Boundary::Bars { count: 2 }),
            edits: Some(EditTiming::Launch),
            late_tolerance_steps: Some(3),
        },
        Action::SetValueMode {
            node: 7,
            mode: ValueMode::Hold,
        },
        Action::ResizeNode { node: 1, length: 8 },
        Action::SetNodeBypass {
            node: 5,
            bypassed: true,
        },
        Action::Wrap {
            site: ChainSite::Placement(10),
            transform: TransformOp::Transpose { semitones: 5 },
            side: Vec::new(),
            name: None,
        },
        Action::Unwrap {
            site: ChainSite::Placement(10),
            stage: 12,
        },
        Action::ReorderChain {
            site: ChainSite::Placement(10),
            stage: 12,
            direction: -1,
        },
        Action::SetSectionTempo {
            section: 11,
            bpm: Some(132.0),
        },
        Action::SetTimeSignature {
            time_signature: cadence_core::music::TimeSignature::new(7, 8).unwrap(),
        },
        Action::SetSectionTimeSignature {
            section: 11,
            time_signature: Some(cadence_core::music::TimeSignature::new(6, 8).unwrap()),
        },
        Action::SetSectionFeel {
            section: 11,
            amount: Some(0.0),
        },
        Action::SetSectionValue {
            section: 11,
            address: ParamRef::Macro { index: 1 },
            value: Some(0.75),
        },
        Action::SetInstanceConductor {
            instance: 20,
            conductor: ConductorSlots {
                tempo: Some(128.0),
                key: None,
                harmony: None,
                feel: Some(0.25),
                time_signature: None,
            },
        },
        Action::SetInstanceValue {
            instance: 20,
            address: ParamRef::Macro { index: 2 },
            value: None,
        },
        Action::SetSectionNodeOverride {
            section: 11,
            target: 1,
            replacement: Some(2),
        },
        Action::SetInstanceNodeOverride {
            instance: 20,
            target: 1,
            replacement: None,
        },
        Action::SetMidiProfile {
            profile: "minilab3_daw".into(),
        },
        Action::SetMidiPadMode {
            mode: MidiPadMode::Sections,
        },
        Action::SetMidiPickup { enabled: false },
        Action::ConfigureAudioInput {
            device: None,
            mode: Some(AudioInputMode::MonoLeft),
            latency_ms: Some(-4.5),
            monitor: Some(InputMonitorMode::Auto),
        },
        Action::ConfigureAudioInput {
            device: Some(None),
            mode: None,
            latency_ms: None,
            monitor: None,
        },
        Action::ConfigureAudioInput {
            device: Some(Some("USB Audio".into())),
            mode: Some(AudioInputMode::Stereo),
            latency_ms: Some(0.0),
            monitor: Some(InputMonitorMode::On),
        },
        Action::ReloadPresets,
        Action::LoadGrooveBank {
            path: PathBuf::from("presets/filter_grooves.json"),
        },
        Action::ReloadGrooveBank,
        Action::SaveBundle {
            dir: PathBuf::from("out/bundle"),
        },
        Action::SavePreset {
            rack: 1,
            path: PathBuf::from("presets/lead.json"),
        },
    ];

    for action in actions {
        let json = serde_json::to_string(&action).unwrap();
        let round_trip: Action = serde_json::from_str(&json).unwrap();
        assert_eq!(
            serde_json::to_value(&action).unwrap(),
            serde_json::to_value(&round_trip).unwrap(),
            "JSON round-trip mismatch for {json}"
        );
    }

    // Verify tri-state JSON semantics for `ConfigureAudioInput::device`.
    let omitted: Action = serde_json::from_str(r#"{"op":"configure_audio_input"}"#).unwrap();
    assert!(matches!(
        omitted,
        Action::ConfigureAudioInput { device: None, .. }
    ));
    let explicit_null: Action =
        serde_json::from_str(r#"{"op":"configure_audio_input","device":null}"#).unwrap();
    assert!(matches!(
        explicit_null,
        Action::ConfigureAudioInput {
            device: Some(None),
            ..
        }
    ));
    let explicit_name: Action =
        serde_json::from_str(r#"{"op":"configure_audio_input","device":"Mic 1"}"#).unwrap();
    assert!(matches!(
        explicit_name,
        Action::ConfigureAudioInput {
            device: Some(Some(ref s)),
            ..
        } if s == "Mic 1"
    ));
}

#[test]
fn song_node_chain_and_filter_env_actions_apply_and_undo_cleanly() {
    let (mut app, _) = demo_memory_app();
    let orig_bpm = app.project().bpm;
    let orig_bars = app.project().bars;
    let orig_root = app.project().root_midi;
    let orig_title = app.project().title.clone();

    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    assert_eq!(app.project().bpm, 142.0);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().bpm, orig_bpm);

    app.apply(Action::SetBars { bars: 24 }).unwrap();
    assert_eq!(app.project().bars, 24);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().bars, orig_bars);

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
    assert_eq!(app.project().title, "Solstice");
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().title, orig_title);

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
    let next_mode = if orig_mode == ValueMode::Hold {
        ValueMode::Ramp
    } else {
        ValueMode::Hold
    };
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
    let var_id = app.selected_node.unwrap();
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
    let detached_id = app.selected_node.unwrap();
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
    assert_eq!(app.detail, Detail::Effect(fx_id));

    let lane0 = app.project().lanes[0].id;
    app.apply(Action::SelectLane { lane: lane0 }).unwrap();
    assert_eq!(app.detail, Detail::Lane(lane0));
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
    assert_eq!(app.arrange_ui.step, sec1_start);

    app.apply(Action::Play { playing: true }).unwrap();
    let sec0 = app.project().sections[0].id;
    app.apply(Action::JumpSection {
        section: sec0,
        at: Some(Boundary::Bar),
    })
    .unwrap();
    assert!(app.live.pending_timeline().is_some());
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
    assert_eq!(app.config.midi_profile, "minilab3_daw");
    assert!(app
        .apply(Action::SetMidiProfile {
            profile: "not_a_profile".into(),
        })
        .is_err());

    app.apply(Action::SetMidiPadMode {
        mode: MidiPadMode::Mutes,
    })
    .unwrap();
    assert_eq!(app.config.midi_pad_mode, MidiPadMode::Mutes);

    app.apply(Action::SetMidiPickup { enabled: false }).unwrap();
    assert!(!app.config.midi_pickup);

    let out = app
        .apply(Action::ConfigureAudioInput {
            device: Some(Some("Studio Mic".into())),
            mode: Some(AudioInputMode::MonoRight),
            latency_ms: Some(12.5),
            monitor: Some(InputMonitorMode::Auto),
        })
        .unwrap();
    assert_eq!(app.config.audio_input_device.as_deref(), Some("Studio Mic"));
    assert_eq!(app.config.audio_input_mode, AudioInputMode::MonoRight);
    assert!((app.config.audio_input_latency_ms - 12.5).abs() < 1e-4);
    assert_eq!(app.config.audio_input_monitor, InputMonitorMode::Auto);
    assert!(out.audio_input_reconfigure.is_some());

    app.apply(Action::ConfigureAudioInput {
        device: Some(None),
        mode: None,
        latency_ms: None,
        monitor: None,
    })
    .unwrap();
    assert_eq!(app.config.audio_input_device, None);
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
    assert_eq!(app.view_state.mixer_slot, MixerSlot::Pan);
    app.open_deck(DeckKind::Macros).unwrap();
    app.set_macro_slot(3);
    assert_eq!(app.view_state.macro_cursor, 3);

    let lane0 = app.project().lanes[0].id;
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_arrange_cursor(Some(lane0), 16);
    assert_eq!(app.selected_lane, Some(lane0));
    assert_eq!(app.arrange_ui.step, 16);

    // Graph & dual-live Bank focus.
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Composition);
    assert_eq!(app.view_state.graph_mode, GraphMode::Composition);
    app.open_deck(DeckKind::Bank).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Bank));

    // Devices tab.
    app.open_devices_tab(DevicesTab::Audio);
    assert_eq!(app.devices.tab, DevicesTab::Audio);
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Midi));

    // Object deck openers + Rack tab/slot + control cursor.
    let rack0 = app.project().voice_racks().next().unwrap().id;
    let rack0_ref = RackRef::Rack(rack0);
    app.open_rack(rack0_ref).unwrap();
    assert_eq!(app.detail, Detail::Rack(rack0_ref));
    app.set_rack_tab(RackTab::Patchbay);
    assert_eq!(app.rack_ui.tab, RackTab::Patchbay);
    app.set_rack_tab(RackTab::Panel);
    app.set_rack_panel_slot(1);
    assert_eq!(app.rack_ui.panel_slot, 1);
    app.select_control(1);
    assert!(app.control_cursor <= 1);

    app.open_lane(lane0).unwrap();
    assert_eq!(app.detail, Detail::Lane(lane0));

    let placement0 = app.project().lanes[0].placements[0].id;
    app.open_placement(placement0).unwrap();
    assert_eq!(app.detail, Detail::Placement(placement0));

    app.open_rack(RackRef::Master).unwrap();
    assert_eq!(app.detail, Detail::Rack(RackRef::Master));

    app.apply(Action::AddEffect {
        rack: rack0_ref,
        kind: "filter".into(),
    })
    .unwrap();
    let fx_id = app.rack(rack0).unwrap().chain.last().unwrap().id;
    app.open_effect(fx_id).unwrap();
    assert_eq!(app.detail, Detail::Effect(fx_id));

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
        app.help_ui.tab,
        HelpTab::ALL
            .iter()
            .position(|&t| t == HelpTab::SoundFx)
            .unwrap()
    );
    assert_eq!(app.help_ui.overlay_scroll, 2);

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
    app.open_sample_deck_view().unwrap();
    assert!(app.sample_deck_focused());
    // Without a loaded audio file, open_sample_edit_picker_view errors cleanly instead of panicking.
    assert!(app.open_sample_edit_picker_view().is_err());
}

#[test]
fn rename_rack_and_section_duplicate_name_guards() {
    let mut app = App::new_in_memory(Project::demo(), "guards.json".into()).unwrap();
    let rack0 = app.doc.project().racks[0].id;
    let orig_name = app.doc.project().racks[0].name.clone();
    let rack1_name = app.doc.project().racks[1].name.clone();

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
    let start = (app.project().bars as u32) * 16;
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
