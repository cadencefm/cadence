use crate::*;
use cadence_core::material::Project;
use cadence_core::midi_map::{FeedbackProtocol, MidiFeedback, MidiTarget, TransportLedKind};
use cadence_core::runtime::MidiMessage;

#[test]
fn midi_learn_soft_pickup_and_unlearn_work_end_to_end() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.json")).unwrap();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    // Focus Cutoff or first parameter on the Sound Rack deck.
    app.view(crate::Cursor::Control(0)).unwrap();
    let target_addr = match app.controls().rows()[0].target {
        ControlTarget::Param(addr) => addr,
        _ => panic!("expected param control"),
    };

    // 1. Arm MIDI Learn, send CC 74 on ch 0 -> binds immediately!
    app.studio(crate::StudioCommand::MidiLearn).unwrap();
    assert_eq!(
        app.midi().learn_target(),
        Some(MidiTarget::Param {
            address: target_addr
        })
    );
    let learn_out = app
        .hardware(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: 64,
        })
        .unwrap();
    assert!(app.midi().learn_target().is_none());
    assert_eq!(
        app.midi_surface()
            .midi_badge_for_param(target_addr)
            .as_deref(),
        Some("CC 74")
    );
    assert!(learn_out
        .midi_feedback
        .iter()
        .any(|f| matches!(f, MidiFeedback::Display { .. })));

    // 2. Soft pickup prevents jumping when CC starts far away from current value.
    app.hardware(crate::HardwareOp::SetMidiPickup { enabled: true })
        .unwrap();
    let before = app.parameters().read_param_normalized(target_addr).unwrap();
    let far_cc: u8 = if before > 0.5 { 2 } else { 125 };
    let pickup_out = app
        .hardware(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: far_cc,
        })
        .unwrap();
    assert!((app.parameters().read_param_normalized(target_addr).unwrap() - before).abs() < 1e-4);
    assert!(pickup_out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line1, .. } if line1.contains("Pickup")
    )));

    // 3. Move CC onto current normalized value to latch pickup, then sweep!
    let latch_cc = (before * 127.0).round() as u8;
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: latch_cc,
    })
    .unwrap();
    let sweep_cc: u8 = if before > 0.5 { 20 } else { 110 };
    let sweep_out = app
        .hardware(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: sweep_cc,
        })
        .unwrap();
    assert!(sweep_out.changed);
    assert!((app.parameters().read_param_normalized(target_addr).unwrap() - before).abs() > 0.05);

    // 4. Unlearn the focused parameter mapping.
    app.press_keys(["m", "x"]).unwrap();
    assert!(app.config().midi_mappings.is_empty());
}

#[test]
fn minilab3_daw_profile_macros_transport_pads_and_mmc_emit_feedback() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.json")).unwrap();
    let out = app
        .hardware(crate::HardwareOp::SetMidiProfile {
            profile: "minilab3_daw".into(),
        })
        .unwrap();
    assert_eq!(
        app.active_midi_feedback_protocol(),
        FeedbackProtocol::ArturiaDaw
    );
    assert!(out
        .midi_feedback
        .iter()
        .any(|f| matches!(f, MidiFeedback::InitDawMode(true))));
    assert!(out
        .midi_feedback
        .iter()
        .any(|f| matches!(f, MidiFeedback::PadRgb { .. })));

    // Disable pickup so CC 86 immediately sweeps Focused Macro 1.
    app.hardware(crate::HardwareOp::SetMidiPickup { enabled: false })
        .unwrap();
    let mac_addr = app.midi_surface().focused_macro_targets()[0].1;
    let out_knob = app
        .hardware(MidiMessage::Control {
            channel: 0,
            controller: 86,
            value: 100,
        })
        .unwrap();
    assert!(out_knob.changed);
    assert!(
        (app.parameters().read_param_normalized(mac_addr).unwrap() - (100.0 / 127.0)).abs() < 0.05
    );
    assert!(out_knob.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display {
            value_bar: Some(_),
            ..
        }
    )));

    // Universal MMC Play / Stop works cleanly!
    let play_out = app.hardware(MidiMessage::Mmc { command: 0x02 }).unwrap();
    assert!(app.playback().playing());
    assert!(play_out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::TransportLed {
            kind: TransportLedKind::Play,
            active: true
        }
    )));
    let stop_out = app.hardware(MidiMessage::Mmc { command: 0x01 }).unwrap();
    assert!(!app.playback().playing());
    assert!(stop_out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::TransportLed {
            kind: TransportLedKind::Stop,
            active: true
        }
    )));

    // Pad Mode: Sections -> Pad 2 (Note 37 ch 10) selects section 2!
    app.hardware(crate::HardwareOp::SetMidiPadMode {
        mode: cadence_core::midi_map::MidiPadMode::Sections,
    })
    .unwrap();
    let pad_out = app
        .hardware(MidiMessage::NoteOn {
            channel: 9,
            note: 37,
            velocity: 110,
        })
        .unwrap();
    assert!(pad_out.changed);
}

#[test]
fn live_midi_note_recording_step_entry_and_polyphonic_chord_stacking() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.json")).unwrap();
    // Find a literal Notes node and select it.
    let note_node_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.studio(StudioCommand::OpenNode(note_node_id)).unwrap();
    app.view(crate::Cursor::Step(0)).unwrap();

    // Enable MIDI record.
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    assert!(app.midi().recording());

    // Stopped: step entry writes step 0 and advances cursor to 1!
    let out1 = app
        .hardware(MidiMessage::NoteOn {
            channel: 0,
            note: 62,
            velocity: 100,
        })
        .unwrap();
    assert!(out1.changed);
    assert_eq!(app.editor().workspace().material_position().step(), 1);

    // Playing: two simultaneous notes on the same heard step stack into a real chord!
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.hardware(MidiMessage::NoteOn {
        channel: 0,
        note: 62,
        velocity: 100,
    })
    .unwrap();
    app.hardware(MidiMessage::NoteOn {
        channel: 0,
        note: 65,
        velocity: 96,
    })
    .unwrap();
    let NodeBody::Notes {
        length_steps,
        events,
    } = &app.document().project().node(note_node_id).unwrap().body
    else {
        panic!("expected notes node");
    };
    let step_idx = (app.playback().song_step_heard() % u64::from((*length_steps).max(1))) as u32;
    let recorded = events
        .iter()
        .find(|ev| ev.step == step_idx)
        .expect("recorded note event");
    assert_eq!(recorded.chord.len(), 1);
}

/// The pinned rack is the second reader in D, while Score stays on the first
/// reader in C. Both placements restart at step 2 four steps into the visit.
/// The Lead delay reads step 1 and its placement raises the result an octave.
fn pinned_midi_phrase(scope: MaterialEditScope) -> App {
    use crate::pointer::{MaterialOp, ScoreOp, WorkspaceOp};
    let mut project = Project::empty();
    project.bars = cadence_core::domain::BarCount::new(4).unwrap();
    project.root_midi = 60;
    project.scale = vec![0, 2, 4, 5, 7, 9, 11];
    project.nodes.push(Node::named(
        1,
        "Phrase",
        NodeBody::Notes {
            length_steps: 8,
            events: vec![NoteEvent::degree(1, 1)],
        },
    ));
    project.nodes.push(Node::named(
        2,
        "Delayed",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 1 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    let mut section = Section::new(30, "Verse", 32);
    for (rack, lane, name, placement_id, node) in
        [(10, 20, "Pad", 100, 1), (11, 21, "Lead", 101, 2)]
    {
        project
            .racks
            .push(Rack::voice(rack, name, RackPatch::default_synth()));
        project.lanes.push(Lane::new(lane, name, rack));
        let mut placement = Placement::in_section(placement_id, node, 4, 24);
        placement.phase = PhaseMode::Restart;
        placement.offset_steps = 2;
        if lane == 21 {
            placement.voice.transpose = Some(12);
        }
        section.items.push(Item::Play { lane, placement });
    }
    project.sections.push(section);
    project.instances.push(SectionInstance::new(40, 30, 0));
    let mut repeat = SectionInstance::new(41, 30, 32);
    repeat.conductor.key = Some(Key {
        root_midi: 62,
        scale: project.scale.clone(),
    });
    project.instances.push(repeat);
    let mut app = App::new_in_memory(project, "/studio/verse.json".into()).unwrap();
    app.pointer_score(ScoreOp::OpenArrangePlacement {
        lane_id: 21,
        placement_id: 101,
        start_step: 36,
    })
    .unwrap();
    let tile = app.layout().focus();
    app.view(WorkspaceOp::ToggleTilePin(tile)).unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.view(WorkspaceOp::FocusTile(score)).unwrap();
    app.pointer_score(ScoreOp::SelectArrangePlacement {
        lane_id: 20,
        placement_id: 100,
        start_step: 4,
    })
    .unwrap();
    if scope.local_placement().is_none() {
        app.pointer_material(MaterialOp::SelectMaterialStage {
            tile,
            node_id: 1,
            step: None,
        })
        .unwrap();
    }
    app.pointer_material(MaterialOp::SetMaterialEditScope { tile, scope })
        .unwrap();
    assert_eq!(app.controls().focus_context().visit, Some(41));
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    app
}

fn play_recorded_note(app: &mut App, note: u8) -> Outcome {
    app.hardware(MidiMessage::NoteOn {
        channel: 0,
        note,
        velocity: 96,
    })
    .unwrap()
}

fn lead_pitches(app: &App, step: u32) -> Vec<u8> {
    app.document()
        .project()
        .trace_step(21, step, &[])
        .unwrap()
        .sounding_notes
        .into_iter()
        .map(|note| note.midi)
        .collect()
}

#[test]
fn midi_step_entry_writes_the_local_placement_clock_beyond_the_source_period() {
    let mut app = pinned_midi_phrase(MaterialEditScope::PlacementLocal(101));
    let original = app.document().project().nodes.clone();
    app.view(crate::Cursor::Step(14)).unwrap();
    let out = play_recorded_note(&mut app, 64);
    assert!(out.changed, "{}", app.status());
    assert!(matches!(
        out.live_notes.as_slice(),
        [LiveNoteEvent::On(RackNoteOn {
            rack_id: 11,
            lane_id: Some(21),
            ..
        })]
    ));
    assert_eq!(app.editor().workspace().material_position().step(), 15);
    assert_eq!(app.document().project().nodes, original);
    let block = app.document().project().block(101, Some(41)).unwrap();
    let changes = &block.as_play().unwrap().exceptions;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].step, 14);
    assert_eq!(changes[0].events[0].pitch, Pitch::degree(2));
}

#[test]
fn live_midi_round_trips_both_ends_of_a_transposed_phrase() {
    use cadence_core::params::VoiceSlotParam;
    for (transpose, note) in [(12.0, 4), (-12.0, 124)] {
        let mut app = pinned_midi_phrase(MaterialEditScope::ThisVisit(41));
        app.author(crate::MaterialEdit::Edit {
            edit: Edit::SetParam {
                address: ParamRef::Placement {
                    placement: 101,
                    slot: VoiceSlotParam::Transpose,
                },
                value: transpose,
            },
        })
        .unwrap();
        app.live(crate::LiveOp::CueSong {
            step: 36,
            play: true,
        })
        .unwrap();
        assert!(
            play_recorded_note(&mut app, note).changed,
            "{}",
            app.status()
        );
        assert_eq!(lead_pitches(&app, 36), [note]);
    }
}

#[test]
fn live_midi_chord_uses_the_pinned_visit_and_survives_the_first_private_edit() {
    let mut app = pinned_midi_phrase(MaterialEditScope::ThisVisit(41));
    let original = app.document().project().node(1).unwrap().clone();
    app.live(crate::LiveOp::CueSong {
        step: 36,
        play: true,
    })
    .unwrap();
    for note in [76, 79] {
        let out = play_recorded_note(&mut app, note);
        assert!(out.changed, "{}", app.status());
        assert!(matches!(
            out.live_notes.as_slice(),
            [LiveNoteEvent::On(RackNoteOn {
                rack_id: 11,
                lane_id: Some(21),
                ..
            })]
        ));
    }
    assert_eq!(lead_pitches(&app, 4), [72]);
    assert_eq!(lead_pitches(&app, 36), [76, 79]);
    assert_eq!(app.document().project().node(1).unwrap(), &original);
    assert_eq!(
        app.document()
            .project()
            .instance(41)
            .unwrap()
            .node_overrides
            .len(),
        1
    );
    assert!(app
        .document()
        .project()
        .section(30)
        .unwrap()
        .node_overrides
        .is_empty());
}

#[test]
fn midi_step_entry_writes_a_section_copy_in_the_pinned_key() {
    let mut app = pinned_midi_phrase(MaterialEditScope::SharedSection(30));
    let original = app.document().project().node(1).unwrap().clone();
    assert_eq!(app.editor().workspace().material_position().step(), 1);
    assert!(play_recorded_note(&mut app, 64).changed, "{}", app.status());
    assert_eq!(app.editor().workspace().material_position().step(), 2);
    assert_eq!(app.document().project().node(1).unwrap(), &original);
    assert_eq!(
        app.document()
            .project()
            .section(30)
            .unwrap()
            .node_overrides
            .len(),
        1
    );
    assert_eq!(lead_pitches(&app, 4), [74]);
    assert_eq!(lead_pitches(&app, 36), [76]);
}

#[test]
fn live_midi_skips_a_different_visit_and_an_overridden_lane() {
    let mut app = pinned_midi_phrase(MaterialEditScope::SharedSection(30));
    let original = app.document().project().clone();
    let cursor = app.editor().workspace().material_position().step();
    app.live(crate::LiveOp::CueSong {
        step: 4,
        play: true,
    })
    .unwrap();
    assert!(!play_recorded_note(&mut app, 64).changed);
    assert_eq!(app.document().project(), &original);
    app.live(crate::LiveOp::CueSong {
        step: 36,
        play: true,
    })
    .unwrap();
    app.live(crate::LiveOp::Launch {
        lane: 21,
        entry: Launchable::new(1),
        at: Some(Boundary::Now),
    })
    .unwrap();
    app.live(crate::LiveOp::Advance { steps: 1 }).unwrap();
    assert!(app.playback().performance().lane_state(21).is_some());
    assert!(!play_recorded_note(&mut app, 67).changed);
    assert_eq!(app.document().project(), &original);
    assert_eq!(app.editor().workspace().material_position().step(), cursor);
}

#[test]
fn live_midi_starts_a_new_chord_after_changing_write_scope_on_the_same_step() {
    let mut app = pinned_midi_phrase(MaterialEditScope::SharedSource);
    app.live(crate::LiveOp::CueSong {
        step: 36,
        play: true,
    })
    .unwrap();
    assert!(play_recorded_note(&mut app, 76).changed, "{}", app.status());
    app.pointer_material(crate::pointer::MaterialOp::SetMaterialEditScope {
        tile: app.layout().focus(),
        scope: MaterialEditScope::ThisVisit(41),
    })
    .unwrap();
    assert!(play_recorded_note(&mut app, 79).changed, "{}", app.status());
    assert_eq!(lead_pitches(&app, 4), [74]);
    assert_eq!(lead_pitches(&app, 36), [79]);
}

#[test]
fn jam_on_another_lane_plays_without_writing_into_the_pinned_phrase() {
    let mut app = pinned_midi_phrase(MaterialEditScope::SharedSource);
    let before = app.document().project().clone();
    let cursor = app.editor().workspace().material_position().step();
    app.press_key("Ctrl+j").unwrap();
    app.press_key(
        &crate::commands::performance::PerformanceBank::new(
            app.document().project(),
            app.editor().input(),
        )
        .lane_key(20)
        .unwrap()
        .to_string(),
    )
    .unwrap();
    let played = play_recorded_note(&mut app, 67);
    assert!(matches!(
        played.live_notes.as_slice(),
        [LiveNoteEvent::On(RackNoteOn {
            rack_id: 10,
            lane_id: Some(20),
            ..
        })]
    ));
    assert_eq!(app.document().project(), &before);
    assert_eq!(app.editor().workspace().material_position().step(), cursor);
}

#[test]
fn rejected_midi_fork_does_not_advance_step_entry() {
    let mut app = pinned_midi_phrase(MaterialEditScope::ThisVisit(41));
    app.author(crate::MaterialEdit::Edit {
        edit: Edit::PutNode {
            node: Node::named(Id::MAX, "Pulse", NodeBody::Rhythm { steps: vec![true] }),
        },
    })
    .unwrap();
    let cursor = app.editor().workspace().material_position().step();
    let before = app.document().project().clone();
    let out = play_recorded_note(&mut app, 67);
    assert!(!out.changed);
    assert_eq!(app.document().project(), &before);
    assert_eq!(app.editor().workspace().material_position().step(), cursor);
    assert!(
        app.status().contains("identity space exhausted"),
        "{}",
        app.status()
    );
}

#[test]
fn live_midi_preserves_a_quiet_attack_without_borrowing_an_unrelated_lanes_transpose() {
    use cadence_core::domain::Velocity;
    let mut project = Project::empty();
    project.root_midi = 60;
    project.nodes.push(Node::named(
        1,
        "Phrase",
        NodeBody::Notes {
            length_steps: 8,
            events: Vec::new(),
        },
    ));
    for (id, name) in [(10, "Bass"), (11, "Lead")] {
        project
            .racks
            .push(Rack::voice(id, name, RackPatch::default_synth()));
        project.lanes.push(Lane::new(id + 10, name, id));
    }
    project.lanes[0].voice.transpose = Some(12);
    project.lanes[1].launch.push(Launchable::new(1));
    let mut app = App::new_in_memory(project, "/studio/lead.json".into()).unwrap();
    app.studio(StudioCommand::OpenNode(1)).unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(20));
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    app.live(crate::LiveOp::CueSong {
        step: 0,
        play: true,
    })
    .unwrap();
    let out = app
        .hardware(MidiMessage::NoteOn {
            channel: 0,
            note: 60,
            velocity: 1,
        })
        .unwrap();
    assert!(out.changed, "{}", app.status());
    let [LiveNoteEvent::On(attack)] = out.live_notes.as_slice() else {
        panic!("Expected one MIDI attack");
    };
    assert_eq!(attack.rack_id, 11);
    let NodeBody::Notes { events, .. } = &app.document().project().node(1).unwrap().body else {
        panic!("Expected Notes");
    };
    assert_eq!(events[0].pitch, Pitch::degree(1));
    assert_eq!(events[0].velocity, Velocity::from_midi_u7(1));
    assert_eq!(events[0].velocity.as_f32(), attack.velocity);
}

#[test]
fn midi_recording_outside_material_uses_a_playable_lane_definition() {
    let mut project = Project::empty();
    project
        .racks
        .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
    let mut lane = Lane::new(20, "Lead", 10);
    lane.launch.push(Launchable::new(1));
    project.lanes.push(lane);
    project.nodes.push(Node::named(
        1,
        "Phrase",
        NodeBody::Notes {
            length_steps: 8,
            events: Vec::new(),
        },
    ));
    project.nodes.push(Node::named(
        2,
        "Grid",
        NodeBody::Rhythm { steps: vec![true] },
    ));
    let mut app = App::new_in_memory(project, "/studio/controller.json".into()).unwrap();
    app.studio(StudioCommand::OpenNode(2)).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Midi)).unwrap();
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    assert_eq!(app.editor().workspace().selection().node(), Some(2));
    assert!(play_recorded_note(&mut app, 64).changed, "{}", app.status());
    app.live(crate::LiveOp::CueSong {
        step: 11,
        play: true,
    })
    .unwrap();
    assert!(play_recorded_note(&mut app, 67).changed, "{}", app.status());
    let NodeBody::Notes { events, .. } = &app.document().project().node(1).unwrap().body else {
        panic!("Expected the launchable Notes source");
    };
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].step, events[1].step), (0, 3));
    assert_eq!(app.editor().workspace().selection().node(), Some(2));
}

#[test]
fn recorded_chord_survives_midi_loss_reattack_and_reconnection_on_the_same_step() {
    use cadence_core::runtime::MidiInputEvent;
    use std::num::NonZeroU64;
    let mut app = App::new_in_memory(Project::demo(), "live-chord.json".into()).unwrap();
    let node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.studio(StudioCommand::OpenNode(node)).unwrap();
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    let press = |note, velocity| MidiMessage::NoteOn {
        channel: 0,
        note,
        velocity,
    };
    app.hardware(press(60, 100)).unwrap();
    app.hardware(MidiInputEvent::Lost(NonZeroU64::new(1).unwrap()))
        .unwrap();
    app.hardware(press(64, 100)).unwrap();
    assert_eq!(
        app.replace_midi_input(MidiPort::Connected("Keys".into()))
            .len(),
        1
    );
    app.hardware(press(67, 100)).unwrap();
    app.hardware(press(60, 85)).unwrap();
    app.hardware(press(64, 70)).unwrap();
    let step = app.playback().song_step_heard() as u32;
    let events = app
        .editor()
        .workspace()
        .material_context(app.document().project())
        .authored_notes_at(node, step)
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].chord.len(), 2);
    assert_eq!(
        events[0].velocity,
        cadence_core::domain::Velocity::from_midi_u7(85)
    );
    assert_eq!(
        events[0].chord[0].velocity,
        cadence_core::domain::Velocity::from_midi_u7(70)
    );
    assert!(app
        .midi()
        .input_warning()
        .unwrap()
        .contains("recording incomplete"));
}

fn armed_cc_recording(mut project: Project) -> (App, [(ParamRef, MidiMessage); 2]) {
    use cadence_core::midi_map::{MidiMapping, MidiSource, MidiValueMode};
    use cadence_core::mixer::OutParam;

    project
        .apply_transaction_validated(&[Edit::SetMacroValue {
            index: 0,
            value: 0.5,
        }])
        .unwrap();
    let pan = ParamRef::Out {
        rack: RackRef::Rack(project.racks[0].id),
        param: OutParam::Pan,
    };
    let mut app = App::new_in_memory(project, "recording.json".into()).unwrap();
    app.hardware(crate::HardwareOp::SetMidiPickup { enabled: false })
        .unwrap();
    let mut config = app.config().clone();
    let controls = [(7, pan), (74, ParamRef::Macro { index: 0 })].map(|(cc, address)| {
        let target = match address {
            ParamRef::Macro { index } => MidiTarget::ProjectMacro {
                slot: usize::from(index),
            },
            _ => MidiTarget::Param { address },
        };
        config.midi_mappings.push(MidiMapping::new(
            u64::from(cc),
            MidiSource::Cc { channel: None, cc },
            MidiValueMode::Absolute,
            target,
        ));
        (
            address,
            MidiMessage::Control {
                channel: 0,
                controller: cc,
                value: 95,
            },
        )
    });
    app.apply_config(config).unwrap();
    app.live(crate::LiveOp::set_take_armed(true)).unwrap();
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    (app, controls)
}

#[test]
fn rejected_cc_recording_preserves_live_rides_take_and_recording_state() {
    use cadence_core::material::MAX_NODES;

    let mut project = Project::demo();
    let first = project.max_id() + 1;
    for i in 0..MAX_NODES - project.nodes.len() {
        project.nodes.push(Node::named(
            first + i as Id,
            format!("Pulse {i}"),
            NodeBody::Rhythm { steps: vec![true] },
        ));
    }
    let (mut app, controls) = armed_cc_recording(project);
    let take_events = |app: &App| {
        app.playback()
            .current_take()
            .unwrap()
            .events
            .iter()
            .map(|e| (e.at, e.label.clone(), e.change.clone()))
            .collect::<Vec<_>>()
    };
    for (target, message) in controls {
        assert!(app.document().project().driver(target).is_none());
        app.live(crate::LiveOp::LiveValue {
            target,
            value: Some(0.25),
        })
        .unwrap();
        let revision = app.document().revision();
        let sequence = app.playback().performance().sequence;
        let events = take_events(&app);
        let error = app
            .hardware(message)
            .expect_err("a new automation curve would exceed the project node limit");
        assert!(error.to_string().contains("workspace bounds"), "{error:#}");
        assert_eq!(app.playback().performance().live_value(target), Some(0.25));
        assert_eq!(app.playback().performance().sequence, sequence);
        assert_eq!(take_events(&app), events);
        assert_eq!(app.document().revision(), revision);
        assert!(app
            .document()
            .peek_step(document::HistoryStep::Undo)
            .is_none());
        assert_eq!(app.midi().last_recorded_target(), None);
        assert_eq!(app.midi().last_gesture_tick(), None);
    }
}

#[test]
fn rerecording_the_same_cc_point_releases_one_ride_without_an_authored_change() {
    use cadence_core::take::TakeChange;

    let (mut app, controls) = armed_cc_recording(Project::demo());
    for (target, message) in controls {
        assert!(app.hardware(message).unwrap().changed);
        assert!(app.document().project().driver(target).is_some());
        assert!(app.midi().last_recorded_target().is_some());
        let revision = app.document().revision();
        app.live(crate::LiveOp::LiveValue {
            target,
            value: Some(0.25),
        })
        .unwrap();
        assert!(app.hardware(message).unwrap().changed);
        assert_eq!(app.playback().performance().live_value(target), None);
        assert!(!app.hardware(message).unwrap().changed);
        assert_eq!(app.document().revision(), revision);
        let take = app.playback().current_take().unwrap();
        let release = TakeChange::LiveValue {
            target,
            value: None,
        };
        let releases = take
            .events
            .iter()
            .filter(|event| event.change == release)
            .count();
        assert_eq!(releases, 1);
    }
}

#[test]
fn midi_cc_rack_out_gain_uses_headroom_taper_live_and_level_scale_when_recording() {
    use cadence_core::dsp::{norm_to_channel_gain, MAX_CHANNEL_GAIN};
    use cadence_core::midi_map::{MidiMapping, MidiSource, MidiValueMode};
    use cadence_core::mixer::{OutParam, RackRef};

    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.json")).unwrap();
    let rack_id = app.document().project().racks[0].id;
    let rack_ref = RackRef::Rack(rack_id);
    app.apply_config(cadence_core::config::UserConfig {
        midi_pickup: false,
        midi_mappings: vec![MidiMapping {
            id: 501,
            label: "Rack0 Fader".into(),
            source: MidiSource::Cc {
                channel: None,
                cc: 7,
            },
            mode: MidiValueMode::Absolute,
            target: MidiTarget::Param {
                address: ParamRef::Out {
                    rack: rack_ref,
                    param: OutParam::Gain,
                },
            },
            min: 0.0,
            max: 1.0,
            invert: false,
            pickup: false,
        }],
        ..app.config().clone()
    })
    .unwrap();

    // 1. Live non-recording CC 127 -> norm 1.0 -> MAX_CHANNEL_GAIN (2.0 = +6.0 dB) with dB display.
    let out_max = app
        .hardware(MidiMessage::Control {
            channel: 0,
            controller: 7,
            value: 127,
        })
        .unwrap();
    assert!(
        (app.document().project().rack(rack_id).unwrap().out().gain() - MAX_CHANNEL_GAIN).abs()
            < 1e-5
    );
    assert!(out_max.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line2, .. } if line2 == "+6.0 dB"
    )));

    // 2. Live non-recording CC 95 -> norm 95/127 -> norm_to_channel_gain(95/127) (~1.0 / +0.0 dB).
    let expected_mid = norm_to_channel_gain(95.0 / 127.0);
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 7,
        value: 95,
    })
    .unwrap();
    assert!(
        (app.document().project().rack(rack_id).unwrap().out().gain() - expected_mid).abs() < 1e-5
    );

    // 3. Armed & playing live CC recording preserves the user's base out.gain trim, records 0..1 scale, and displays %.
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    let out_rec = app
        .hardware(MidiMessage::Control {
            channel: 0,
            controller: 7,
            value: 64,
        })
        .unwrap();
    assert!(
        (app.document().project().rack(rack_id).unwrap().out().gain() - expected_mid).abs() < 1e-5,
        "Rack Out Gain CC recording must preserve base fader trim instead of clobbering to 1.0"
    );
    assert!(out_rec.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line2, .. } if line2 == "50%"
    )));
}

#[test]
fn a_knob_on_a_driven_macro_rides_it_and_recording_writes_the_curve_instead() {
    use cadence_core::midi_map::{MidiMapping, MidiSource, MidiValueMode};
    use cadence_core::rack::{ModuleKind, ModuleParam};

    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.json")).unwrap();
    let saw = app
        .document()
        .project()
        .voice_racks()
        .find(|r| r.name == "Saw")
        .expect("demo Saw rack");
    let saw_id = saw.id;
    let patch = saw.voice_patch().expect("Saw voice");
    let zone_id = patch.first_zone().id();
    let filter_mod_id = patch
        .first_zone()
        .modules()
        .iter()
        .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
        .expect("Saw filter module")
        .id;
    app.author(crate::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Module {
            rack: saw_id,
            zone: zone_id,
            module: filter_mod_id,
            param: ModuleParam::Cutoff,
        },
        min: 0.0,
        max: 1.0,
    })
    .unwrap();
    let curve_id = app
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
        .expect("demo normalized values node")
        .id;
    let target = ParamRef::Macro { index: 0 };
    app.author(crate::ParamOp::AddModulation {
        name: "Sweep".into(),
        target,
        node: curve_id,
    })
    .unwrap();
    app.apply_config(cadence_core::config::UserConfig {
        midi_pickup: false,
        midi_mappings: vec![MidiMapping {
            id: 601,
            label: "M1 Knob".into(),
            source: MidiSource::Cc {
                channel: None,
                cc: 74,
            },
            mode: MidiValueMode::Absolute,
            target: MidiTarget::ProjectMacro { slot: 0 },
            min: 0.0,
            max: 1.0,
            invert: false,
            pickup: false,
        }],
        ..app.config().clone()
    })
    .unwrap();
    let knob = |value| MidiMessage::Control {
        channel: 0,
        controller: 74,
        value,
    };
    let revision = app.document().revision();
    let written = app.document().project().macro_control(0).unwrap().value;

    // The knob is heard over the curve, and the song is not edited.
    let out = app.hardware(knob(127)).unwrap();
    assert_eq!(app.playback().performance().live_value(target), Some(1.0));
    assert_eq!(app.document().revision(), revision);
    assert_eq!(
        app.document().project().macro_control(0).unwrap().value,
        written
    );
    assert!(out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line2, .. } if line2 == "100%"
    )));

    // Recording the knob writes the curve, so the live value steps aside to let it be heard.
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    app.hardware(knob(64)).unwrap();
    assert_eq!(app.playback().performance().live_value(target), None);
    assert!(app.document().revision() > revision);
}

#[test]
fn midi_note_recording_supports_variation_and_surfaces_errors_on_non_note_nodes() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("midi-var-rec.json")).unwrap();
    let base_notes_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .expect("demo literal Notes node")
        .id;
    let var_id = app.document().fresh_ids(1).unwrap()[0];
    app.author(crate::MaterialEdit::Edit {
        edit: Edit::PutNode {
            node: Node::named(
                var_id,
                "Lead Var",
                NodeBody::Variation {
                    base: base_notes_id,
                    changes: Vec::new(),
                },
            ),
        },
    })
    .unwrap();
    app.studio(StudioCommand::OpenNode(var_id)).unwrap();
    app.view(crate::Cursor::Step(2)).unwrap();
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();

    // Recording a MIDI note into a Variation writes Edit::SetVariationStep onto step 2.
    app.hardware(MidiMessage::NoteOn {
        channel: 0,
        note: 64,
        velocity: 100,
    })
    .unwrap();
    let var_node = app.document().project().node(var_id).unwrap();
    let NodeBody::Variation { changes, .. } = &var_node.body else {
        panic!("expected Variation node");
    };
    assert!(
        changes.iter().any(|c| c.step == 2 && !c.events.is_empty()),
        "Variation must receive SetVariationStep on step 2, got: {changes:?}"
    );

    // Selecting a Rhythm node in Pattern deck surfaces a clear status error instead of
    // silently writing into an unrelated Notes node on the lane.
    let rhythm_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Rhythm { .. }))
        .expect("demo Rhythm node")
        .id;
    app.studio(StudioCommand::OpenNode(rhythm_id)).unwrap();
    app.studio(crate::StudioCommand::GoDeck(crate::DeckKind::Pattern))
        .unwrap();
    let rev_before = app.document().revision();
    app.hardware(MidiMessage::NoteOn {
        channel: 0,
        note: 60,
        velocity: 100,
    })
    .unwrap();
    assert_eq!(
        app.document().revision(),
        rev_before,
        "must not silently record into an unrelated literal Notes node"
    );
    assert!(
        app.status().contains("MIDI Rec skipped"),
        "expected error surfaced in status, got: {}",
        app.status()
    );
}

#[test]
fn midi_feedback_learn_and_add_mapping_cover_all_param_families_and_missing_rack() {
    use cadence_core::rack::{ModuleKind, ZoneParam};

    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("midi-families.json")).unwrap();

    // 1. Missing RackRef::Rack(id) in Mixer must not fall back to Master chain FX.
    app.author(crate::RackOp::AddEffect {
        rack: RackRef::Master,
        kind: cadence_core::mixer::EffectKindTag::Delay,
    })
    .unwrap();
    app.studio(crate::StudioCommand::GoDeck(crate::DeckKind::Mixer))
        .unwrap();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    for rack in [rack_id, 999_999] {
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerRack(RackRef::Rack(
            rack,
        )))
        .unwrap();
        assert_eq!(
            app.editor().workspace().selection().rack(),
            RackRef::Rack(rack_id)
        );
    }
    let surface = app.midi_surface();
    let targets = surface.focused_macro_targets();
    assert!(
        !targets
            .iter()
            .any(|(_, addr)| matches!(addr, ParamRef::Effect { .. })),
        "missing rack must never inherit Master chain FX: {targets:?}"
    );

    // 2. Discrete ZoneParam pins are skipped as continuous Smart Macro targets.
    let mut voice = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .clone();
    let zone_id = voice.first_zone().id();
    voice
        .pin_control(
            cadence_core::rack::PanelPin::zone(zone_id, ZoneParam::RootMidi, "Root"),
            Some(0),
        )
        .unwrap();
    app.author(crate::MaterialEdit::Edit {
        edit: Edit::UpdateRackVoice { id: rack_id, voice },
    })
    .unwrap();
    app.studio(crate::StudioCommand::GoDeck(crate::DeckKind::Arrange))
        .unwrap();
    app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    let surface = app.midi_surface();
    let macro_targets = surface.focused_macro_targets();
    assert!(
        !macro_targets.iter().any(|(_, a)| matches!(
            a,
            ParamRef::Zone {
                param: ZoneParam::RootMidi,
                ..
            }
        )),
        "discrete ZoneParam::RootMidi must not be chosen as a continuous Smart Macro knob"
    );

    // 3. 1-key MIDI Learn covers Patchbay Cable, Pattern Node, and SongProperties Song targets.
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
        .unwrap();
    let cable_id = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .first_zone()
        .cables()[0]
        .id;
    app.pointer_lens(
        crate::pointer::focused_test_source(&app)
            .sound(crate::pointer::SoundOp::SelectRackCable(cable_id)),
    )
    .unwrap();
    assert_eq!(
        app.midi_surface().learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: ParamRef::Cable {
                rack: rack_id,
                zone: zone_id,
                cable: cable_id,
            }
        })
    );

    let derived_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.body.primary_node_param().is_some())
        .expect("demo parameterized node")
        .id;
    let expected_node_param = app
        .document()
        .project()
        .node(derived_id)
        .unwrap()
        .body
        .primary_node_param()
        .unwrap();
    app.studio(StudioCommand::OpenNode(derived_id)).unwrap();
    app.studio(crate::StudioCommand::GoDeck(crate::DeckKind::Pattern))
        .unwrap();
    assert_eq!(
        app.midi_surface().learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: ParamRef::Node {
                node: derived_id,
                param: expected_node_param,
            }
        })
    );

    app.studio(crate::StudioCommand::SongProperties {
        row: crate::SongPropRow::Tempo,
        edit: false,
    })
    .unwrap();
    assert_eq!(
        app.midi_surface().learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            }
        })
    );
    app.press_key("Esc").unwrap();

    // 4. ADD MIDI MAPPING picker includes all ParamRef families (Rack, Zone, Module, Cable,
    //    Channel, Send, Effect, Node, Lane, Song, Section, plus ProjectMacro).
    app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
        .unwrap();
    app.press_key("c").unwrap();
    let count = app
        .projection(&Default::default())
        .picker()
        .unwrap()
        .items
        .len();
    let mut targets = Vec::new();
    for index in 0..count {
        if index > 0 {
            app.press_key("c").unwrap();
        }
        let hit = app
            .overlay_stamp()
            .unwrap()
            .respond(crate::pointer::SheetOp::ActivateRow(index));
        app.pointer_overlay(hit).unwrap();
        targets.push(
            app.midi()
                .learn_target()
                .expect("mapping row arms its target"),
        );
        app.press_key("Esc").unwrap();
    }
    let has = |pred: fn(&MidiTarget) -> bool| targets.iter().any(pred);
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Rack { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Zone { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Module { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Cable { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Out { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Effect { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Node { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Lane { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Song { .. }
        }
    )));
    assert!(has(|t| matches!(
        t,
        MidiTarget::Param {
            address: ParamRef::Section { .. }
        }
    )));
    assert!(has(|t| matches!(t, MidiTarget::ProjectMacro { .. })));
    let _ = ModuleKind::Vco(Default::default());
}

#[test]
fn focused_macro_targets_covers_detail_section_and_mixer_sends() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("midi-focus.json")).unwrap();

    // 1. Detail::Section exposes Section Conductor slots and Section/Instance value pins.
    let inst = app.document().project().instances[0].clone();
    let sec_id = inst.section;
    let r0 = RackRef::Rack(app.document().project().racks[0].id);
    let r0_gain = ParamRef::Out {
        rack: r0,
        param: OutParam::Gain,
    };
    let r0_pan = ParamRef::Out {
        rack: r0,
        param: OutParam::Pan,
    };
    app.author(crate::ScoreEdit::SetSectionValue {
        section: sec_id,
        address: r0_gain,
        value: Some(0.8),
    })
    .unwrap();
    app.author(crate::ScoreEdit::SetInstanceValue {
        instance: inst.id,
        address: r0_pan,
        value: Some(-0.25),
    })
    .unwrap();
    app.studio(crate::StudioCommand::OpenSection(inst.id))
        .unwrap();
    let surface = app.midi_surface();
    let sec_targets = surface.focused_macro_targets();
    assert!(
        sec_targets.iter().any(|(_, a)| matches!(
            a,
            ParamRef::Section {
                section,
                ..
            } if *section == sec_id
        )),
        "Detail::Section must expose section conductor targets: {sec_targets:?}"
    );
    assert!(
        sec_targets.iter().any(|(_, a)| *a == r0_gain),
        "Detail::Section must expose section value pin targets: {sec_targets:?}"
    );
    assert!(
        sec_targets.iter().any(|(_, a)| *a == r0_pan),
        "Detail::Section must expose instance value pin targets: {sec_targets:?}"
    );

    // 2. Mixer focus exposes ParamRef::Send alongside Gain and Pan for racks with sends.
    let ret_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.role() == cadence_core::mixer::RackRole::Return)
        .expect("demo Return rack")
        .id;
    let src_id = app.document().project().racks[0].id;
    app.author(crate::RackOp::SetRackSend {
        rack: src_id,
        target: ret_id,
        amount: Some(0.45),
    })
    .unwrap();
    app.studio(crate::StudioCommand::GoDeck(crate::DeckKind::Mixer))
        .unwrap();
    app.pointer_mixer(crate::pointer::MixerOp::SelectMixerRack(RackRef::Rack(
        src_id,
    )))
    .unwrap();
    let surface = app.midi_surface();
    let mix_targets = surface.focused_macro_targets();
    assert!(
        mix_targets.iter().any(|(_, a)| *a
            == ParamRef::Send {
                rack: RackRef::Rack(src_id),
                target: ret_id,
            }),
        "Mixer focus must include rack send targets: {mix_targets:?}"
    );
}

#[test]
fn reconnect_matches_only_the_lost_port_and_releases_its_original_voices() {
    let mut app = App::new_in_memory(Project::demo(), "ports.json".into()).unwrap();
    let port = MidiPort::Connected("Keys".into());
    assert!(app.replace_midi_input(port.clone()).is_empty());
    app.set_midi_out_port(port.clone());
    let keys = vec![String::from("Keys")];
    assert!(app
        .observe_midi_ports(keys.clone(), keys.clone())
        .is_empty());
    let played = app
        .hardware(MidiMessage::NoteOn {
            channel: 0,
            note: 61,
            velocity: 94,
        })
        .unwrap();
    let [LiveNoteEvent::On(attack)] = played.live_notes.as_slice() else {
        panic!("expected a held note")
    };
    let rack = attack.rack_id;
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 45,
    })
    .unwrap();
    assert_eq!(app.midi().cc_value(74), Some(45));
    let missing = app.observe_midi_ports(vec![], keys.clone());
    assert_eq!(missing.output, None);
    let lost = missing.input.unwrap();
    assert_eq!(lost, MidiPort::Missing("Keys".into()));
    let released = app.replace_midi_input(lost);
    assert_eq!(released.len(), 1);
    assert_eq!((released[0].rack_id, released[0].midi), (rack, 61));
    assert!(app.held_pitches().is_empty());
    assert_eq!(app.midi().input_port(), None);
    assert_eq!(app.midi().cc_value(74), None);
    assert!(app
        .observe_midi_ports(vec!["Keys DAW".into()], keys.clone())
        .is_empty());
    assert!(app
        .observe_midi_ports(vec!["Keys".into(), "Keys".into()], keys.clone())
        .is_empty());
    assert_eq!(
        app.observe_midi_ports(keys.clone(), keys.clone()).input,
        Some(port)
    );
    assert!(app.replace_midi_input(MidiPort::Off).is_empty());
    assert!(app.observe_midi_ports(keys.clone(), keys).is_empty());
}

#[test]
fn midi_loss_releases_the_original_notes_and_marks_the_recording_incomplete() {
    use cadence_core::runtime::{AudioSnapshot, MidiInputEvent};
    use std::num::NonZeroU64;

    let mut app = App::new_in_memory(Project::demo(), "midi-input.json".into()).unwrap();
    let node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.studio(StudioCommand::OpenNode(node)).unwrap();
    assert!(app
        .replace_midi_input(MidiPort::Connected("Keys".into()))
        .is_empty());
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    let play = |note| MidiMessage::NoteOn {
        channel: 0,
        note,
        velocity: 95,
    };
    let played = app.hardware(play(61)).unwrap();
    let [LiveNoteEvent::On(attack)] = played.live_notes.as_slice() else {
        panic!("expected a held note")
    };
    let first = attack.rack_id;
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 77,
        value: 43,
    })
    .unwrap();
    assert_eq!(app.midi().cc_value(77), Some(43));
    let revision = app.document().revision();
    let gap = MidiInputEvent::Lost(NonZeroU64::new(3).unwrap());
    let recovery = app.hardware(gap).unwrap();
    let [LiveNoteEvent::Off(off)] = recovery.live_notes.as_slice() else {
        panic!("expected a release")
    };
    assert_eq!((off.rack_id, off.midi), (first, 61));
    assert!(app.held_pitches().is_empty());
    assert_eq!(app.midi().cc_value(77), None);
    assert_eq!(app.midi().input_port(), Some("Keys"));
    assert!(app.midi().recording());
    assert_eq!(app.document().revision(), revision);
    assert!(app.status().contains("3 events"));
    let second = app.hardware(play(63)).unwrap();
    assert!(second.changed);
    assert!(app.held_pitches().contains(&63));
    app.set_status("Next step");
    let frame = app.frame_view(&AudioSnapshot::default(), "");
    assert!(frame.chrome.status_alert);
    assert!(frame.chrome.status.contains("recording incomplete"));
    assert!(frame.chrome.status.contains("Next step"));
    assert!(matches!(
        app.hardware(gap).unwrap().live_notes.as_slice(),
        [LiveNoteEvent::Off(_)]
    ));
    assert!(app.midi().input_warning().unwrap().contains("6 events"));
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    assert!(app.status().contains("6 events"));
    app.studio(crate::StudioCommand::ToggleMidiRecord).unwrap();
    assert_eq!(app.midi().input_warning(), None);
    assert!(
        !app.frame_view(&AudioSnapshot::default(), "")
            .chrome
            .status_alert
    );
}

#[test]
fn replacing_an_endpoint_between_scans_reconnects_only_the_interrupted_direction() {
    use cadence_core::runtime::MidiPortScan;
    let mut app = App::new_in_memory(Project::demo(), "midi-ports.json".into()).unwrap();
    let port = MidiPort::Connected("Keys".into());
    assert!(app.replace_midi_input(port.clone()).is_empty());
    app.set_midi_out_port(port.clone());
    let names = vec!["Keys".to_owned()];
    let replacement = MidiPortScan {
        names: names.clone(),
        connection_lost: true,
    };
    assert!(app
        .observe_midi_ports(names.clone(), names.clone())
        .is_empty());
    app.hardware(MidiMessage::NoteOn {
        channel: 0,
        note: 62,
        velocity: 95,
    })
    .unwrap();
    let change = app.observe_midi_ports(names.clone(), replacement.clone());
    assert_eq!(change.output, Some(port.clone()));
    assert_eq!(change.input, None);
    assert!(app.held_pitches().contains(&62));
    let change = app.observe_midi_ports(replacement, names.clone());
    assert_eq!(change.output, None);
    assert_eq!(change.input, Some(port.clone()));
    assert_eq!(app.replace_midi_input(change.input.unwrap()).len(), 1);
    assert!(app.held_pitches().is_empty());
    assert!(app
        .observe_midi_ports(names.clone(), names.clone())
        .is_empty());
    let ambiguous = MidiPortScan {
        names: vec!["Keys".into(), "Keys".into()],
        connection_lost: true,
    };
    assert_eq!(
        app.observe_midi_ports(ambiguous, names).input,
        Some(MidiPort::Missing("Keys".into()))
    );
}

fn performance() -> App {
    let mut project = Project::empty();
    for id in [1, 2] {
        project.racks.push(Rack::voice(
            id,
            format!("Synth {id}"),
            RackPatch::default_synth(),
        ));
    }
    let mut app = App::new_in_memory(project, "held-keys.json".into()).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(1)))
        .unwrap();
    app
}

fn note_on(channel: u8) -> MidiMessage {
    MidiMessage::NoteOn {
        channel,
        note: 60,
        velocity: 98,
    }
}

fn note_off(channel: u8) -> MidiMessage {
    MidiMessage::NoteOff { channel, note: 60 }
}

#[test]
fn held_midi_keys_retrigger_one_gate_and_release_only_its_last_owner() {
    use LiveNoteEvent::{Off, On};
    for (first, last) in [(0, 1), (1, 0)] {
        let mut app = performance();
        for channel in [0, 0, 1] {
            let out = app.hardware(note_on(channel)).unwrap();
            assert!(
                matches!(out.live_notes.as_slice(), [On(note)] if note.rack_id == 1 && note.midi == 60)
            );
        }
        assert_eq!(app.held_pitches(), [60]);
        for channel in [2, first, first] {
            assert!(app
                .hardware(note_off(channel))
                .unwrap()
                .live_notes
                .is_empty());
            assert_eq!(app.held_pitches(), [60]);
        }
        let out = app.hardware(note_off(last)).unwrap();
        assert_eq!(
            out.live_notes,
            [Off(RackNoteOff {
                rack_id: 1,
                midi: 60
            })]
        );
        assert!(app.held_pitches().is_empty());
    }
}

#[test]
fn each_midi_channel_keeps_its_rack_until_release_or_reattack() {
    use LiveNoteEvent::{Off, On};
    let mut app = performance();
    app.hardware(note_on(0)).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(2)))
        .unwrap();
    let attack = app.hardware(note_on(1)).unwrap();
    assert!(matches!(attack.live_notes.as_slice(), [On(note)] if note.rack_id == 2));
    assert_eq!(
        app.hardware(note_off(0)).unwrap().live_notes,
        [Off(RackNoteOff {
            rack_id: 1,
            midi: 60
        })]
    );
    app.studio(StudioCommand::OpenRack(RackRef::Rack(1)))
        .unwrap();
    let moved = app.hardware(note_on(1)).unwrap();
    assert!(
        matches!(moved.live_notes.as_slice(), [Off(old), On(new)] if old.rack_id==2 && new.rack_id==1)
    );
    app.hardware(note_on(0)).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(2)))
        .unwrap();
    let shared = app.hardware(note_on(0)).unwrap();
    assert!(matches!(shared.live_notes.as_slice(), [On(note)] if note.rack_id==2));
    assert_eq!(
        app.hardware(note_off(1)).unwrap().live_notes,
        [Off(RackNoteOff {
            rack_id: 1,
            midi: 60
        })]
    );
    assert_eq!(
        app.hardware(note_off(0)).unwrap().live_notes,
        [Off(RackNoteOff {
            rack_id: 2,
            midi: 60
        })]
    );
}

#[test]
fn a_jam_key_and_midi_channels_keep_the_other_source_sounding_on_interruption() {
    use cadence_core::runtime::MidiInputEvent;
    use std::num::NonZeroU64;
    use LiveNoteEvent::{Off, On};

    let mut app = performance();
    app.studio(crate::StudioCommand::ToggleJam).unwrap();
    let jam = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
    let release = Off(RackNoteOff {
        rack_id: 1,
        midi: 60,
    });
    assert!(matches!(app.key(jam).unwrap().live_notes.as_slice(), [On(note)] if note.midi == 60));
    app.hardware(note_on(0)).unwrap();
    app.hardware(note_on(1)).unwrap();
    assert!(app.replace_midi_input(MidiPort::Off).is_empty());
    assert!(app.hardware(note_off(0)).unwrap().live_notes.is_empty());
    assert_eq!(app.held_pitches(), [60]);
    assert_eq!(app.window_lost_focus(false).live_notes, [release]);

    app.hardware(note_on(0)).unwrap();
    app.hardware(note_on(1)).unwrap();
    app.key(jam).unwrap();
    assert!(app.window_lost_focus(false).live_notes.is_empty());
    assert_eq!(app.held_pitches(), [60]);
    let dropped = MidiInputEvent::Lost(NonZeroU64::new(1).unwrap());
    assert_eq!(app.hardware(dropped).unwrap().live_notes, [release]);
    assert!(app.held_pitches().is_empty());

    app.key(jam).unwrap();
    app.hardware(note_on(0)).unwrap();
    assert!(app.hardware(dropped).unwrap().live_notes.is_empty());
    assert_eq!(app.window_lost_focus(false).live_notes, [release]);

    app.key(jam).unwrap();
    app.hardware(note_on(0)).unwrap();
    app.hardware(note_on(1)).unwrap();
    assert_eq!(app.shutdown().live_notes, [release]);
    assert!(app.held_pitches().is_empty());
}

#[test]
fn merged_midi_outcomes_preserve_unrelated_attacks_and_releases() {
    use LiveNoteEvent::{Off, On};
    let mut app = performance();
    let mut batch = app.hardware(note_on(0)).unwrap();
    batch.merge(
        app.hardware(MidiMessage::NoteOn {
            channel: 1,
            note: 67,
            velocity: 108,
        })
        .unwrap(),
    );
    batch.merge(app.hardware(note_off(0)).unwrap());
    batch.merge(app.hardware(note_on(0)).unwrap());
    batch.merge(
        app.hardware(MidiMessage::NoteOff {
            channel: 1,
            note: 67,
        })
        .unwrap(),
    );
    assert!(
        matches!(batch.live_notes.as_slice(), [On(a),On(b),Off(c),On(d),Off(e)]
        if [a.midi,b.midi,c.midi,d.midi,e.midi] == [60,67,60,60,67])
    );
    assert_eq!(app.held_pitches(), [60]);
}

#[test]
fn minilab_relative_encoder_neutral_ticks_leave_focused_control_cursor_unchanged() {
    use cadence_core::midi_map::{
        MidiMapping, MidiSource, MidiTarget, MidiTransportAction, MidiValueMode,
    };

    let mut app = App::new_in_memory(Project::demo(), "minilab-neutral.json".into()).unwrap();
    let rack = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.hardware(crate::HardwareOp::SetMidiProfile {
        profile: "minilab3_daw".into(),
    })
    .unwrap();
    assert!(app.controls().rows().len() >= 2);
    assert_eq!(app.editor().workspace().control_cursor(), 0);

    // MiniLab 3 DAW profile binds CC 28 ch 0 (RelativeOffset64) -> NavigateControl.
    let cc28 = |value| MidiMessage::Control {
        channel: 0,
        controller: 28,
        value,
    };
    app.hardware(cc28(65)).unwrap();
    assert_eq!(app.editor().workspace().control_cursor(), 1);
    app.hardware(cc28(64)).unwrap();
    assert_eq!(
        app.editor().workspace().control_cursor(),
        1,
        "RelativeOffset64 neutral tick 64 must not move focused control cursor"
    );
    app.hardware(cc28(63)).unwrap();
    assert_eq!(app.editor().workspace().control_cursor(), 0);

    // RelativeSigned NavigateControl ignores both neutral values 0 and 64.
    let mut cfg = app.config().clone();
    cfg.midi_mappings.push(MidiMapping::new(
        9001,
        MidiSource::Cc {
            channel: Some(0),
            cc: 29,
        },
        MidiValueMode::RelativeSigned,
        MidiTarget::Transport {
            action: MidiTransportAction::NavigateControl,
        },
    ));
    app.apply_config(cfg).unwrap();

    let cc29 = |value| MidiMessage::Control {
        channel: 0,
        controller: 29,
        value,
    };
    app.hardware(cc29(1)).unwrap();
    assert_eq!(app.editor().workspace().control_cursor(), 1);
    for neutral in [0, 64] {
        app.hardware(cc29(neutral)).unwrap();
        assert_eq!(
            app.editor().workspace().control_cursor(),
            1,
            "RelativeSigned neutral tick {neutral} must not move focused control cursor"
        );
    }
    app.hardware(cc29(127)).unwrap();
    assert_eq!(app.editor().workspace().control_cursor(), 0);
}

#[test]
fn learned_exact_channel_cc107_shadows_omni_profile_play_pause_default() {
    use cadence_core::midi_map::{MidiSource, MidiTarget};

    let mut app = App::new_in_memory(Project::demo(), "cc107-shadow.json".into()).unwrap();
    app.hardware(crate::HardwareOp::SetMidiProfile {
        profile: "minilab3_daw".into(),
    })
    .unwrap();
    app.hardware(crate::HardwareOp::SetMidiPickup { enabled: false })
        .unwrap();

    // Baseline: MiniLab omni CC 107 default toggles PlayPause on any channel.
    assert!(!app.playback().playing());
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 107,
        value: 127,
    })
    .unwrap();
    assert!(app.playback().playing());
    app.live(crate::LiveOp::Play { playing: false }).unwrap();
    assert!(!app.playback().playing());

    // Learn exact-channel CC 107 on channel 0 onto Macro M1.
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    app.press_keys(["m"]).unwrap();
    assert!(app.midi().is_macro_learning(0));
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 107,
        value: 64,
    })
    .unwrap();
    assert!(app.midi().learn_target().is_none());
    assert!(app.config().midi_mappings.iter().any(|m| {
        m.source
            == MidiSource::Cc {
                channel: Some(0),
                cc: 107,
            }
            && m.target == MidiTarget::ProjectMacro { slot: 0 }
    }));
    assert!(!app.playback().playing());
    assert!(
        !app.midi_surface()
            .mappings()
            .iter()
            .any(|(m, is_user)| !is_user
                && m.source
                    == MidiSource::Cc {
                        channel: None,
                        cc: 107
                    }),
        "learned exact-channel CC107 must shadow omni profile default on CC107"
    );

    // Exact-channel CC 107 on channel 0 adjusts Macro M1 and never toggles playback.
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 107,
        value: 127,
    })
    .unwrap();
    assert!(!app.playback().playing());
    assert!((app.parameters().macro_position(0) - 1.0).abs() < 1e-4);

    // While playing, channel 0 CC 107 adjusts Macro M1 without pausing playback.
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    assert!(app.playback().playing());
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 107,
        value: 0,
    })
    .unwrap();
    assert!(app.playback().playing());
    assert!(app.parameters().macro_position(0).abs() < 1e-4);
}

#[test]
fn midi_pickup_reads_authored_project_during_active_preset_preview() {
    use cadence_core::midi_map::{MidiMapping, MidiSource, MidiTarget, MidiValueMode};
    use cadence_core::params::ParamRef;
    use cadence_core::presets::{PresetCatalog, PresetEntry};
    use cadence_core::rack::{ModuleKind, ModuleParam};

    let mut project = Project::demo();
    let rack = project.lanes[0].rack;
    let zone = project.voice_patch(rack).unwrap().first_zone().id();
    let module = project.voice_patch(rack).unwrap().first_zone().modules()[0].id;
    let addr = ParamRef::Module {
        rack,
        zone,
        module,
        param: ModuleParam::Level,
    };

    // Authored patch has Level = 0.90; preview preset has the same module ID at Level = 0.10.
    let mut authored_patch = project.voice_patch(rack).unwrap().clone();
    authored_patch
        .try_edit_zone(zone, |z| {
            z.update_module_kind(module, |kind| {
                if let ModuleKind::Vco(vco) = kind {
                    vco.level = 0.90;
                }
            })
        })
        .unwrap();
    let mut preview_patch = authored_patch.clone();
    preview_patch
        .try_edit_zone(zone, |z| {
            z.update_module_kind(module, |kind| {
                if let ModuleKind::Vco(vco) = kind {
                    vco.level = 0.10;
                }
            })
        })
        .unwrap();
    *project
        .voice_rack_mut(rack)
        .unwrap()
        .voice_patch_mut()
        .unwrap() = authored_patch;

    let mut app = App::new_in_memory(project, "pickup-preview.json".into()).unwrap();
    let catalog = PresetCatalog::from_entries(
        Vec::new(),
        vec![PresetEntry {
            id: "quiet-preview".into(),
            name: "Quiet Preview".into(),
            category: Some("Lead".into()),
            path: std::path::PathBuf::from("quiet-preview.json"),
            patch: preview_patch,
        }],
        Vec::new(),
    );
    app.session(crate::SessionOp::SupplyPresets(catalog))
        .unwrap();

    let mut cfg = app.config().clone();
    cfg.midi_pickup = true;
    let mut mapping = MidiMapping::new(
        777,
        MidiSource::Cc {
            channel: Some(0),
            cc: 40,
        },
        MidiValueMode::Absolute,
        MidiTarget::Param { address: addr },
    );
    mapping.pickup = true;
    cfg.midi_mappings.push(mapping);
    app.apply_config(cfg).unwrap();

    // Open PresetBrowser and preview "Quiet Preview" (Level = 0.10 in preview, 0.90 authored).
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.studio(StudioCommand::BrowsePresets(Some(rack)))
        .unwrap();
    app.press_key("Down").unwrap();
    assert!(app.document().preview_active());

    // Sending CC value ~10% matches the preview patch (0.10) but NOT authored (0.90).
    // Pickup MUST read authored_project() (90%), wait for pickup, and preserve the preview!
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 40,
        value: 13,
    })
    .unwrap();
    assert!(
        app.status().contains("Pickup") && app.status().contains("90%"),
        "MIDI pickup must compare against authored 90% instead of preview 10%, got: {}",
        app.status()
    );
    assert!(
        app.document().preview_active(),
        "PickupWait must preserve active preset preview"
    );

    // Sending CC value ~90% (115/127 ≈ 0.905) catches up against authored 90% and applies.
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 40,
        value: 115,
    })
    .unwrap();
    assert!(
        !app.status().contains("Pickup"),
        "matching authored 90% must catch up and apply, got: {}",
        app.status()
    );
}
