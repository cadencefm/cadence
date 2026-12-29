use super::ProfileChoice;
use crate::file_hub::FileDialogRequest;
use crate::*;
use cadence_core::material::Project;
use cadence_core::midi_map::{
    FeedbackProtocol, MidiFeedback, MidiMapping, MidiProfile, MidiProfileFind, MidiSource,
    MidiTarget, MidiValueMode, TransportLedKind,
};
use cadence_core::runtime::MidiMessage;

/// The demo with the shipped MiniLab 3 profile among its controllers.
fn app_with_minilab() -> App {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../controllers");
    let io = MemoryHostIo::default();
    io.set_controllers(cadence_formats::midi_profile::find_midi_profiles(&shipped));
    App::new_with_host_io(Project::demo(), "test.json".into(), Arc::new(io)).unwrap()
}

#[test]
fn midi_learn_soft_pickup_and_unlearn_work_end_to_end() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.json")).unwrap();
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.open_rack(RackRef::Rack(rack_id)).unwrap();
    // Focus Cutoff or first parameter on the Sound Rack deck.
    app.set_control_cursor(0);
    let target_addr = match app.control_descriptors()[0].target {
        ControlTarget::Param(addr) => addr,
        _ => panic!("expected param control"),
    };

    // 1. Arm MIDI Learn, send CC 74 on ch 0 -> binds immediately!
    app.toggle_midi_learn();
    assert_eq!(
        app.midi().learn_target(),
        Some(MidiTarget::Param {
            address: target_addr
        })
    );
    let learn_out = app
        .handle_midi(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: 64,
        })
        .unwrap();
    assert!(app.midi().learn_target().is_none());
    assert_eq!(
        app.midi_badge_for_param(target_addr).as_deref(),
        Some("CC 74")
    );
    assert!(learn_out
        .midi_feedback
        .iter()
        .any(|f| matches!(f, MidiFeedback::Display { .. })));

    // 2. Soft pickup prevents jumping when CC starts far away from current value.
    app.set_midi_pickup_choice(true);
    let before = app.read_param_normalized(target_addr).unwrap();
    let far_cc: u8 = if before > 0.5 { 2 } else { 125 };
    let pickup_out = app
        .handle_midi(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: far_cc,
        })
        .unwrap();
    assert!((app.read_param_normalized(target_addr).unwrap() - before).abs() < 1e-4);
    assert!(pickup_out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line1, .. } if line1.contains("Pickup")
    )));

    // 3. Move CC onto current normalized value to latch pickup, then sweep!
    let latch_cc = (before * 127.0).round() as u8;
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: latch_cc,
    })
    .unwrap();
    let sweep_cc: u8 = if before > 0.5 { 20 } else { 110 };
    let sweep_out = app
        .handle_midi(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: sweep_cc,
        })
        .unwrap();
    assert!(sweep_out.changed);
    assert!((app.read_param_normalized(target_addr).unwrap() - before).abs() > 0.05);

    // 4. Unlearn the focused parameter mapping.
    app.unlearn_midi_target(None);
    assert!(app.config().midi_mappings.is_empty());
}

#[test]
fn minilab3_daw_profile_macros_transport_pads_and_mmc_emit_feedback() {
    let mut app = app_with_minilab();
    let out = app
        .apply(Action::SetMidiProfile {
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
    app.set_midi_pickup_choice(false);
    let mac_addr = app.focused_macro_targets()[0].1;
    let out_knob = app
        .handle_midi(MidiMessage::Control {
            channel: 0,
            controller: 86,
            value: 100,
        })
        .unwrap();
    assert!(out_knob.changed);
    assert!((app.read_param_normalized(mac_addr).unwrap() - (100.0 / 127.0)).abs() < 0.05);
    assert!(out_knob.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display {
            value_bar: Some(_),
            ..
        }
    )));

    // Universal MMC Play / Stop works cleanly!
    let play_out = app.handle_midi(MidiMessage::Mmc { command: 0x02 }).unwrap();
    assert!(app.playing());
    assert!(play_out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::TransportLed {
            kind: TransportLedKind::Play,
            active: true
        }
    )));
    let stop_out = app.handle_midi(MidiMessage::Mmc { command: 0x01 }).unwrap();
    assert!(!app.playing());
    assert!(stop_out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::TransportLed {
            kind: TransportLedKind::Stop,
            active: true
        }
    )));

    // Pad Mode: Sections -> Pad 2 (Note 37 ch 10) selects section 2!
    app.apply(Action::SetMidiPadMode {
        mode: cadence_core::midi_map::MidiPadMode::Sections,
    })
    .unwrap();
    let pad_out = app
        .handle_midi(MidiMessage::NoteOn {
            channel: 9,
            note: 37,
            velocity: 110,
        })
        .unwrap();
    assert!(pad_out.changed);
}

#[test]
fn turning_the_minilab_selector_back_returns_to_the_same_control() {
    let mut app = app_with_minilab();
    app.apply(Action::SetMidiProfile {
        profile: "minilab3_daw".into(),
    })
    .unwrap();
    let rack = app.project().voice_racks().next().unwrap().id;
    app.open_rack(RackRef::Rack(rack)).unwrap();
    app.set_control_cursor(4);
    // The bytes the hardware sends for a slow click and a fast one, each way.
    for (right, left, steps) in [(65, 62, 1), (66, 61, 2)] {
        for (value, expected) in [(right, 4 + steps), (left, 4)] {
            app.handle_midi(MidiMessage::Control {
                channel: 0,
                controller: 28,
                value,
            })
            .unwrap();
            assert_eq!(app.control_cursor(), expected, "sent {value}");
        }
    }
    turn(&mut app, 28, 64);
    assert_eq!(app.control_cursor(), 4, "64 is no movement");
}

#[test]
fn a_soft_midi_attack_keeps_its_velocity_in_the_recording() {
    for playing in [false, true] {
        let mut app = App::new_in_memory(Project::demo(), "pianissimo.json".into()).unwrap();
        let id = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.select_node(id).unwrap();
        app.set_cursor(0);
        app.toggle_midi_record();
        app.apply(Action::Play { playing }).unwrap();
        let out = app
            .handle_midi(MidiMessage::NoteOn {
                channel: 0,
                note: 60,
                velocity: 1,
            })
            .unwrap();
        let [LiveNoteEvent::On(attack)] = out.live_notes.as_slice() else {
            panic!("expected a held attack")
        };
        let NodeBody::Notes { events, .. } = &app.node(id).unwrap().body else {
            panic!("expected Notes")
        };
        let recorded = events.iter().find(|e| e.step == 0).unwrap();
        assert_eq!(attack.velocity, 1.0 / 127.0);
        assert_eq!(recorded.velocity.as_f32(), attack.velocity);
    }
}

#[test]
fn live_midi_note_recording_step_entry_and_polyphonic_chord_stacking() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.json")).unwrap();
    // Find a literal Notes node and select it.
    let note_node_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.select_node(note_node_id).unwrap();
    app.set_cursor(0);

    // Enable MIDI record.
    app.toggle_midi_record();
    assert!(app.midi().recording());

    // Stopped: step entry writes step 0 and advances cursor to 1!
    let out1 = app
        .handle_midi(MidiMessage::NoteOn {
            channel: 0,
            note: 62,
            velocity: 100,
        })
        .unwrap();
    assert!(out1.changed);
    assert_eq!(app.cursor(), 1);

    // Playing: two simultaneous notes on the same heard step stack into a real chord!
    app.apply(Action::Play { playing: true }).unwrap();
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 62,
        velocity: 100,
    })
    .unwrap();
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 65,
        velocity: 96,
    })
    .unwrap();
    let NodeBody::Notes {
        length_steps,
        events,
    } = &app.node(note_node_id).unwrap().body
    else {
        panic!("expected notes node");
    };
    let step_idx = (app.song_step_heard() % u64::from((*length_steps).max(1))) as u32;
    let recorded = events
        .iter()
        .find(|ev| ev.step == step_idx)
        .expect("recorded note event");
    assert_eq!(recorded.chord.len(), 1);
}

#[test]
fn recorded_chord_survives_midi_loss_reattack_and_reconnection_on_the_same_step() {
    use cadence_core::runtime::MidiInputEvent;
    use std::num::NonZeroU64;
    let mut app = App::new_in_memory(Project::demo(), "live-chord.json".into()).unwrap();
    let node = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.select_node(node).unwrap();
    app.toggle_midi_record();
    app.apply(Action::Play { playing: true }).unwrap();
    let press = |note, velocity| MidiMessage::NoteOn {
        channel: 0,
        note,
        velocity,
    };
    app.handle_midi(press(60, 100)).unwrap();
    app.handle_midi(MidiInputEvent::Lost(NonZeroU64::new(1).unwrap()))
        .unwrap();
    app.handle_midi(press(64, 100)).unwrap();
    assert_eq!(
        app.replace_midi_input(MidiPort::Connected("Keys".into()))
            .len(),
        1
    );
    app.handle_midi(press(67, 100)).unwrap();
    app.handle_midi(press(60, 85)).unwrap();
    app.handle_midi(press(64, 70)).unwrap();
    let step = app.song_step_heard() as u32;
    let events = app
        .material_context()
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
    app.set_midi_pickup_choice(false);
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
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.toggle_midi_record();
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
        app.session()
            .takes()
            .active
            .as_ref()
            .unwrap()
            .events()
            .iter()
            .map(|e| (e.at, e.label.clone(), e.change.clone()))
            .collect::<Vec<_>>()
    };
    for (target, message) in controls {
        assert!(app.project().driver(target).is_none());
        app.apply(Action::LiveValue {
            target,
            value: Some(0.25),
        })
        .unwrap();
        let revision = app.revision();
        let sequence = app.session().performance().sequence;
        let events = take_events(&app);
        let error = app
            .handle_midi(message)
            .expect_err("a new automation curve would exceed the project node limit");
        assert!(error.to_string().contains("workspace bounds"), "{error:#}");
        assert_eq!(app.session().performance().live_value(target), Some(0.25));
        assert_eq!(app.session().performance().sequence, sequence);
        assert_eq!(take_events(&app), events);
        assert_eq!(app.revision(), revision);
        assert!(app.doc().peek_step(document::HistoryStep::Undo).is_none());
        assert_eq!(app.midi_cc_last_recorded(), None);
        assert_eq!(app.midi().last_gesture_tick(), None);
    }
}

#[test]
fn rerecording_the_same_cc_point_releases_one_ride_without_an_authored_change() {
    use cadence_core::take::TakeChange;

    let (mut app, controls) = armed_cc_recording(Project::demo());
    for (target, message) in controls {
        assert!(app.handle_midi(message).unwrap().changed);
        assert!(app.project().driver(target).is_some());
        assert!(app.midi_cc_last_recorded().is_some());
        let revision = app.revision();
        app.apply(Action::LiveValue {
            target,
            value: Some(0.25),
        })
        .unwrap();
        assert!(app.handle_midi(message).unwrap().changed);
        assert_eq!(app.session().performance().live_value(target), None);
        assert!(!app.handle_midi(message).unwrap().changed);
        assert_eq!(app.revision(), revision);
        let take = app.session().takes().active.as_ref().unwrap();
        let release = TakeChange::LiveValue {
            target,
            value: None,
        };
        let releases = take
            .events()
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
    let rack_id = app.project().racks[0].id;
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
        .handle_midi(MidiMessage::Control {
            channel: 0,
            controller: 7,
            value: 127,
        })
        .unwrap();
    assert!((app.rack(rack_id).unwrap().out.gain - MAX_CHANNEL_GAIN).abs() < 1e-5);
    assert!(out_max.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line2, .. } if line2 == "+6.0 dB"
    )));

    // 2. Live non-recording CC 95 -> norm 95/127 -> norm_to_channel_gain(95/127) (~1.0 / +0.0 dB).
    let expected_mid = norm_to_channel_gain(95.0 / 127.0);
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 7,
        value: 95,
    })
    .unwrap();
    assert!((app.rack(rack_id).unwrap().out.gain - expected_mid).abs() < 1e-5);

    // 3. Armed & playing live CC recording preserves the user's base out.gain trim, records 0..1 scale, and displays %.
    app.apply(Action::Play { playing: true }).unwrap();
    app.toggle_midi_record();
    let out_rec = app
        .handle_midi(MidiMessage::Control {
            channel: 0,
            controller: 7,
            value: 64,
        })
        .unwrap();
    assert!(
        (app.rack(rack_id).unwrap().out.gain - expected_mid).abs() < 1e-5,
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
        .project()
        .voice_racks()
        .find(|r| r.name == "Saw")
        .expect("demo Saw rack");
    let saw_id = saw.id;
    let patch = saw.voice_patch().expect("Saw voice");
    let zone_id = patch.zones[0].id;
    let filter_mod_id = patch.zones[0]
        .modules
        .iter()
        .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
        .expect("Saw filter module")
        .id;
    app.apply(Action::BindMacro {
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
    app.apply(Action::AddModulation {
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
    let revision = app.revision();
    let written = app.project().macro_control(0).unwrap().value;

    // The knob is heard over the curve, and the song is not edited.
    let out = app.handle_midi(knob(127)).unwrap();
    assert_eq!(app.session().performance().live_value(target), Some(1.0));
    assert_eq!(app.revision(), revision);
    assert_eq!(app.project().macro_control(0).unwrap().value, written);
    assert!(out.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line2, .. } if line2 == "100%"
    )));

    // Recording the knob writes the curve, so the live value steps aside to let it be heard.
    app.apply(Action::Play { playing: true }).unwrap();
    app.toggle_midi_record();
    app.handle_midi(knob(64)).unwrap();
    assert_eq!(app.session().performance().live_value(target), None);
    assert!(app.revision() > revision);
}

#[test]
fn midi_note_recording_supports_variation_and_surfaces_errors_on_non_note_nodes() {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("midi-var-rec.json")).unwrap();
    let base_notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .expect("demo literal Notes node")
        .id;
    let var_id = app.doc().fresh_ids(1).unwrap()[0];
    app.apply(Action::Edit {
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
    app.select_node(var_id).unwrap();
    app.set_cursor(2);
    app.toggle_midi_record();

    // Recording a MIDI note into a Variation writes Edit::SetVariationStep onto step 2.
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 64,
        velocity: 100,
    })
    .unwrap();
    let var_node = app.node(var_id).unwrap();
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
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Rhythm { .. }))
        .expect("demo Rhythm node")
        .id;
    app.select_node(rhythm_id).unwrap();
    app.show_workspace(Workspace::Pattern);
    let rev_before = app.revision();
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 60,
        velocity: 100,
    })
    .unwrap();
    assert_eq!(
        app.revision(),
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
    app.apply(Action::AddEffect {
        rack: RackRef::Master,
        kind: "delay".into(),
    })
    .unwrap();
    app.show_workspace(Workspace::Mixer);
    app.workspace_mut().select_rack(RackRef::Rack(999_999));
    let targets = app.focused_macro_targets();
    assert!(
        !targets
            .iter()
            .any(|(_, addr)| matches!(addr, ParamRef::Effect { .. })),
        "missing rack must never inherit Master chain FX: {targets:?}"
    );

    // 2. Discrete ZoneParam pins are skipped as continuous Smart Macro targets.
    let rack_id = app.project().voice_racks().next().unwrap().id;
    let mut voice = app.voice_patch(rack_id).unwrap().clone();
    let zone_id = voice.zones[0].id;
    voice.panel_pins.insert(
        0,
        cadence_core::rack::PanelPin::zone(zone_id, ZoneParam::RootMidi, "Root"),
    );
    app.apply(Action::Edit {
        edit: Edit::UpdateRackVoice { id: rack_id, voice },
    })
    .unwrap();
    app.show_workspace(Workspace::Arrange);
    app.workspace_mut().select_rack(RackRef::Rack(rack_id));
    let macro_targets = app.focused_macro_targets();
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
    app.open_rack(RackRef::Rack(rack_id)).unwrap();
    app.set_rack_tab(RackTab::Patchbay);
    let cable_id = app.voice_patch(rack_id).unwrap().zones[0].cables[0].id;
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app)
            .sound(crate::pointer::SoundOp::SelectRackCable(cable_id)),
    )
    .unwrap();
    assert_eq!(
        app.learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: ParamRef::Cable {
                rack: rack_id,
                zone: zone_id,
                cable: cable_id,
            }
        })
    );

    let derived_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.body.primary_node_param().is_some())
        .expect("demo parameterized node")
        .id;
    let expected_node_param = app
        .node(derived_id)
        .unwrap()
        .body
        .primary_node_param()
        .unwrap();
    app.select_node(derived_id).unwrap();
    app.show_workspace(Workspace::Pattern);
    assert_eq!(
        app.learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: ParamRef::Node {
                node: derived_id,
                param: expected_node_param,
            }
        })
    );

    app.open_song_properties(crate::song_props::SongPropRow::Tempo, false);
    assert_eq!(
        app.learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            }
        })
    );
    app.overlays_mut().close_song_properties();

    // 4. ADD MIDI MAPPING picker includes all ParamRef families (Rack, Zone, Module, Cable,
    //    Channel, Send, Effect, Node, Lane, Song, Section, plus ProjectMacro).
    app.open_midi_add_mapping_picker().unwrap();
    let Some(picker) = app.overlays().picker() else {
        panic!("expected ADD MIDI MAPPING picker");
    };
    let crate::picker::Purpose::MidiAddMapping { targets } = picker.purpose() else {
        panic!("expected MidiAddMapping purpose");
    };
    let has = |pred: fn(&MidiTarget) -> bool| targets.iter().any(|(t, _)| pred(t));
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
    let inst = app.project().instances[0].clone();
    let sec_id = inst.section;
    let r0 = RackRef::Rack(app.project().racks[0].id);
    let r0_gain = ParamRef::Out {
        rack: r0,
        param: OutParam::Gain,
    };
    let r0_pan = ParamRef::Out {
        rack: r0,
        param: OutParam::Pan,
    };
    app.apply(Action::SetSectionValue {
        section: sec_id,
        address: r0_gain,
        value: Some(0.8),
    })
    .unwrap();
    app.apply(Action::SetInstanceValue {
        instance: inst.id,
        address: r0_pan,
        value: Some(-0.25),
    })
    .unwrap();
    app.open_section_detail(inst.id, true);
    let sec_targets = app.focused_macro_targets();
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
        .project()
        .racks
        .iter()
        .find(|r| r.role() == cadence_core::mixer::RackRole::Return)
        .expect("demo Return rack")
        .id;
    let src_id = app.project().racks[0].id;
    app.apply(Action::SetRackSend {
        rack: src_id,
        target: ret_id,
        amount: Some(0.45),
    })
    .unwrap();
    app.show_workspace(Workspace::Mixer);
    app.workspace_mut().select_rack(RackRef::Rack(src_id));
    let mix_targets = app.focused_macro_targets();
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
        .handle_midi(MidiMessage::NoteOn {
            channel: 0,
            note: 61,
            velocity: 94,
        })
        .unwrap();
    let [LiveNoteEvent::On(attack)] = played.live_notes.as_slice() else {
        panic!("expected a held note")
    };
    let rack = attack.rack_id;
    app.handle_midi(MidiMessage::Control {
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
    assert!(app.held_midi_notes().is_empty());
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
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.select_node(node).unwrap();
    assert!(app
        .replace_midi_input(MidiPort::Connected("Keys".into()))
        .is_empty());
    app.toggle_midi_record();
    let play = |note| MidiMessage::NoteOn {
        channel: 0,
        note,
        velocity: 95,
    };
    let played = app.handle_midi(play(61)).unwrap();
    let [LiveNoteEvent::On(attack)] = played.live_notes.as_slice() else {
        panic!("expected a held note")
    };
    let first = attack.rack_id;
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 77,
        value: 43,
    })
    .unwrap();
    assert_eq!(app.midi().cc_value(77), Some(43));
    let revision = app.revision();
    let gap = MidiInputEvent::Lost(NonZeroU64::new(3).unwrap());
    let recovery = app.handle_midi(gap).unwrap();
    let [LiveNoteEvent::Off(off)] = recovery.live_notes.as_slice() else {
        panic!("expected a release")
    };
    assert_eq!((off.rack_id, off.midi), (first, 61));
    assert!(app.held_midi_notes().is_empty());
    assert_eq!(app.midi().cc_value(77), None);
    assert_eq!(app.midi().input_port(), Some("Keys"));
    assert!(app.midi().recording());
    assert_eq!(app.revision(), revision);
    assert!(app.status().contains("3 events"));
    let second = app.handle_midi(play(63)).unwrap();
    assert!(second.changed);
    assert!(app.held_midi_notes().contains(&63));
    app.set_status("Next step");
    let frame = app.frame_view(&AudioSnapshot::default(), "");
    assert!(frame.chrome.status_alert);
    assert!(frame.chrome.status.contains("recording incomplete"));
    assert!(frame.chrome.status.contains("Next step"));
    assert!(matches!(
        app.handle_midi(gap).unwrap().live_notes.as_slice(),
        [LiveNoteEvent::Off(_)]
    ));
    assert!(app.midi().input_warning().unwrap().contains("6 events"));
    app.toggle_midi_record();
    assert!(app.status().contains("6 events"));
    app.toggle_midi_record();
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
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 62,
        velocity: 95,
    })
    .unwrap();
    let change = app.observe_midi_ports(names.clone(), replacement.clone());
    assert_eq!(change.output, Some(port.clone()));
    assert_eq!(change.input, None);
    assert!(app.held_midi_notes().contains(&62));
    let change = app.observe_midi_ports(replacement, names.clone());
    assert_eq!(change.output, None);
    assert_eq!(change.input, Some(port.clone()));
    assert_eq!(app.replace_midi_input(change.input.unwrap()).len(), 1);
    assert!(app.held_midi_notes().is_empty());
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
    app.open_rack(RackRef::Rack(1)).unwrap();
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
            let out = app.handle_midi(note_on(channel)).unwrap();
            assert!(
                matches!(out.live_notes.as_slice(), [On(note)] if note.rack_id == 1 && note.midi == 60)
            );
        }
        assert_eq!(app.held_midi_notes(), [60]);
        for channel in [2, first, first] {
            assert!(app
                .handle_midi(note_off(channel))
                .unwrap()
                .live_notes
                .is_empty());
            assert_eq!(app.held_midi_notes(), [60]);
        }
        let out = app.handle_midi(note_off(last)).unwrap();
        assert_eq!(
            out.live_notes,
            [Off(RackNoteOff {
                rack_id: 1,
                midi: 60
            })]
        );
        assert!(app.held_midi_notes().is_empty());
    }
}

#[test]
fn each_midi_channel_keeps_its_rack_until_release_or_reattack() {
    use LiveNoteEvent::{Off, On};
    let mut app = performance();
    app.handle_midi(note_on(0)).unwrap();
    app.open_rack(RackRef::Rack(2)).unwrap();
    let attack = app.handle_midi(note_on(1)).unwrap();
    assert!(matches!(attack.live_notes.as_slice(), [On(note)] if note.rack_id == 2));
    assert_eq!(
        app.handle_midi(note_off(0)).unwrap().live_notes,
        [Off(RackNoteOff {
            rack_id: 1,
            midi: 60
        })]
    );
    app.open_rack(RackRef::Rack(1)).unwrap();
    let moved = app.handle_midi(note_on(1)).unwrap();
    assert!(
        matches!(moved.live_notes.as_slice(), [Off(old), On(new)] if old.rack_id==2 && new.rack_id==1)
    );
    app.handle_midi(note_on(0)).unwrap();
    app.open_rack(RackRef::Rack(2)).unwrap();
    let shared = app.handle_midi(note_on(0)).unwrap();
    assert!(matches!(shared.live_notes.as_slice(), [On(note)] if note.rack_id==2));
    assert_eq!(
        app.handle_midi(note_off(1)).unwrap().live_notes,
        [Off(RackNoteOff {
            rack_id: 1,
            midi: 60
        })]
    );
    assert_eq!(
        app.handle_midi(note_off(0)).unwrap().live_notes,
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
    app.set_jam_mode(true);
    let jam = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
    let release = Off(RackNoteOff {
        rack_id: 1,
        midi: 60,
    });
    assert!(
        matches!(app.handle_key(jam).unwrap().live_notes.as_slice(), [On(note)] if note.midi == 60)
    );
    app.handle_midi(note_on(0)).unwrap();
    app.handle_midi(note_on(1)).unwrap();
    assert!(app.replace_midi_input(MidiPort::Off).is_empty());
    assert!(!app.capture().midi_holds(60));
    assert_eq!(app.held_midi_notes(), [60]);
    assert_eq!(app.release_held().live_notes, [release]);

    app.handle_midi(note_on(0)).unwrap();
    app.handle_midi(note_on(1)).unwrap();
    app.handle_key(jam).unwrap();
    assert!(app.release_held().live_notes.is_empty());
    assert_eq!(app.held_midi_notes(), [60]);
    let dropped = MidiInputEvent::Lost(NonZeroU64::new(1).unwrap());
    assert_eq!(app.handle_midi(dropped).unwrap().live_notes, [release]);
    assert!(app.held_midi_notes().is_empty());

    app.handle_key(jam).unwrap();
    app.handle_midi(note_on(0)).unwrap();
    assert!(app.handle_midi(dropped).unwrap().live_notes.is_empty());
    assert_eq!(app.release_held().live_notes, [release]);

    app.handle_key(jam).unwrap();
    app.handle_midi(note_on(0)).unwrap();
    app.handle_midi(note_on(1)).unwrap();
    assert_eq!(app.shutdown().live_notes, [release]);
    assert!(app.held_midi_notes().is_empty());
}

#[test]
fn merged_midi_outcomes_preserve_unrelated_attacks_and_releases() {
    use LiveNoteEvent::{Off, On};
    let mut app = performance();
    let mut batch = app.handle_midi(note_on(0)).unwrap();
    batch.merge(
        app.handle_midi(MidiMessage::NoteOn {
            channel: 1,
            note: 67,
            velocity: 108,
        })
        .unwrap(),
    );
    batch.merge(app.handle_midi(note_off(0)).unwrap());
    batch.merge(app.handle_midi(note_on(0)).unwrap());
    batch.merge(
        app.handle_midi(MidiMessage::NoteOff {
            channel: 1,
            note: 67,
        })
        .unwrap(),
    );
    assert!(
        matches!(batch.live_notes.as_slice(), [On(a),On(b),Off(c),On(d),Off(e)]
        if [a.midi,b.midi,c.midi,d.midi,e.midi] == [60,67,60,60,67])
    );
    assert_eq!(app.held_midi_notes(), [60]);
}

#[test]
fn a_controller_added_while_running_is_offered_and_a_missing_one_falls_back_to_generic() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.apply_config(cadence_core::config::UserConfig {
        midi_profile: "studio".into(),
        ..app.config().clone()
    })
    .unwrap();
    assert_eq!(app.active_midi_profile(), MidiProfile::default());

    let studio = MidiProfile {
        id: "studio".into(),
        name: "Studio keys".into(),
        ..MidiProfile::default()
    };
    io.insert_midi_profile("controllers/studio.midi.json", studio.clone());
    app.open_midi_profile_picker().unwrap();
    assert_eq!(app.active_midi_profile(), studio);

    app.apply(Action::SetMidiProfile {
        profile: MidiProfile::GENERIC_ID.into(),
    })
    .unwrap();
    assert_eq!(app.active_midi_profile(), MidiProfile::default());
}

fn turn(app: &mut App, controller: u8, value: u8) -> Outcome {
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller,
        value,
    })
    .unwrap()
}

/// What the controller is sent to bring it up to date.
fn lights(app: &mut App) -> Vec<MidiFeedback> {
    let mut out = Outcome::default();
    app.sync_midi_feedback(&mut out);
    out.midi_feedback
}

/// A controller with one knob, on CC `cc`, that steers the first focused control.
fn one_knob(cc: u8, feedback: FeedbackProtocol) -> MidiProfile {
    let mut profile = MidiProfile {
        id: "studio".into(),
        name: "Studio Keys".into(),
        feedback,
        ..MidiProfile::default()
    };
    profile.set_mappings([MidiMapping::new(
        0,
        MidiSource::Cc { channel: None, cc },
        MidiValueMode::Absolute,
        MidiTarget::FocusedMacro { slot: 0 },
    )]);
    profile
}

#[test]
fn editing_the_profile_in_use_takes_effect_when_the_picker_opens() {
    let io = Arc::new(MemoryHostIo::default());
    let file = PathBuf::from("controllers/studio.midi.json");
    let offer = |profile| {
        let file = file.clone();
        io.set_controllers([MidiProfileFind::Profile { file, profile }]);
    };
    offer(one_knob(20, FeedbackProtocol::None));
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.apply(Action::SetMidiProfile {
        profile: "studio".into(),
    })
    .unwrap();
    let id = app.effective_midi_mappings()[0].0.id;
    app.capture_mut().midi_pickup_ready(id, 0.5, 0.5);

    lights(&mut app);

    // Looking and leaving disturbs nothing.
    app.open_midi_profile_picker().unwrap();
    assert!(lights(&mut app).is_empty());
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
        .unwrap();
    assert!(app.capture_mut().midi_pickup_ready(id, 0.0, 1.0));

    // A slip in the file is named, and the knob that worked goes on working.
    let slip = "Cannot read controller studio.midi.json: a comma is missing";
    io.set_controllers([MidiProfileFind::UnreadableFile {
        file: file.clone(),
        reason: slip.into(),
    }]);
    app.open_midi_profile_picker().unwrap();
    assert!(lights(&mut app).is_empty());
    assert_eq!(app.status(), slip);
    assert_eq!(app.midi_profile_problem().as_deref(), Some(slip));
    assert_eq!(
        app.active_midi_profile(),
        one_knob(20, FeedbackProtocol::None)
    );
    assert!(app.capture_mut().midi_pickup_ready(id, 0.0, 1.0));

    let edited = one_knob(21, FeedbackProtocol::ArturiaDaw);
    offer(edited.clone());
    // Choosing one that isn't there reads the folder too, and the lights still follow.
    app.apply(Action::SetMidiProfile {
        profile: "nowhere".into(),
    })
    .unwrap_err();
    assert_eq!(lights(&mut app)[0], MidiFeedback::InitDawMode(true));
    assert_eq!(app.active_midi_profile(), edited);
    assert_eq!(app.midi_profile_problem(), None);
    assert!(!app.capture_mut().midi_pickup_ready(id, 0.0, 1.0));
}

#[test]
fn a_custom_profile_that_cannot_be_read_says_so_until_it_can() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    let path = Path::new("/gear/studio.midi.json");
    app.apply_config(cadence_core::config::UserConfig {
        midi_profile_path: Some(path.into()),
        ..app.config().clone()
    })
    .unwrap();
    assert_eq!(app.active_midi_profile(), MidiProfile::default());
    let problem = app.midi_profile_problem().unwrap();
    assert!(problem.contains("studio.midi.json"), "{problem}");

    let profile = one_knob(20, FeedbackProtocol::None);
    io.insert_midi_profile(path, profile.clone());
    app.open_midi_profile_picker().unwrap();
    assert_eq!(app.active_midi_profile(), profile);
    assert_eq!(app.midi_profile_problem(), None);
}

/// Press Enter on the File Hub's row for saving the profile, with `path` in it.
fn save_profile(app: &mut App, path: &Path) -> anyhow::Result<()> {
    app.open_file_hub_for_midi_profile_save();
    let hub = app.overlays_mut().file_hub_mut().unwrap();
    hub.midi_profile_path = path.display().to_string();
    let saved = app.press_keys(["Enter"]);
    app.press_keys(["Esc"])?;
    saved.map(drop)
}

#[test]
fn saving_learned_controls_to_a_new_file_makes_a_new_controller() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.set_midi_pickup_choice(false);
    let learn = |app: &mut App, slot, cc| {
        app.capture_mut()
            .arm_midi_learn(MidiTarget::FocusedMacro { slot });
        turn(app, cc, 64);
    };
    learn(&mut app, 0, 20);
    let path = Path::new("controllers/studio.midi.json");
    save_profile(&mut app, path).unwrap();
    let mut saved = io.load_midi_profile(path).unwrap();
    assert_eq!((&*saved.id, &*saved.name), ("studio", "studio"));

    // The list offers it at once, and it is the one in use.
    assert_eq!(app.active_midi_profile(), saved);
    assert!(app.midi().custom_profile().is_none() && app.config().midi_mappings.is_empty());

    // Another control learned on top joins it without taking the first one's place.
    learn(&mut app, 1, 21);
    save_profile(&mut app, path).unwrap();
    let sources = |profile: &MidiProfile| profile.mappings.iter().map(|m| m.source).collect();
    let cc = |cc| MidiSource::Cc {
        channel: Some(0),
        cc,
    };
    let mut both: Vec<MidiSource> = sources(&io.load_midi_profile(path).unwrap());
    both.sort_by_key(|source| format!("{source:?}"));
    assert_eq!(both, [cc(20), cc(21)]);

    // Saving to the same file again keeps the name the musician gave it.
    saved.name = "Studio Keys".into();
    io.insert_midi_profile(path, saved);
    app.request_midi_profile(ProfileChoice::File(path.into()))
        .unwrap();
    save_profile(&mut app, path).unwrap();
    assert_eq!(io.load_midi_profile(path).unwrap().name, "Studio Keys");
}

#[test]
fn saving_again_updates_the_controller_in_use_and_keeps_changes_made_by_hand() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "song/a.json".into(), io.clone()).unwrap();
    app.set_midi_pickup_choice(false);
    let learn_and_save = |app: &mut App, slot, cc| {
        app.capture_mut()
            .arm_midi_learn(MidiTarget::FocusedMacro { slot });
        turn(app, cc, 64);
        app.open_file_hub_for_midi_profile_save();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
    };
    let file = Path::new("controllers/my_controller.midi.json");
    learn_and_save(&mut app, 0, 20);
    let mut edited = io.load_midi_profile(file).unwrap();
    assert_eq!(app.active_midi_profile(), edited);

    // Named and given a knob in a text editor, with Cadence still running.
    edited.name = "Studio Keys".into();
    let by_hand = one_knob(30, FeedbackProtocol::None).mappings;
    let both: Vec<_> = edited.mappings.iter().cloned().chain(by_hand).collect();
    edited.set_mappings(both);
    io.insert_midi_profile(file, edited);
    learn_and_save(&mut app, 1, 21);

    let saved = io.load_midi_profile(file).unwrap();
    assert_eq!((&*saved.name, saved.mappings.len()), ("Studio Keys", 3));
    assert_eq!(app.active_midi_profile(), saved);
    assert!(app.config().midi_mappings.is_empty() && app.config().midi_profile_path.is_none());

    // Learning on Generic again starts another controller.
    app.apply(Action::SetMidiProfile {
        profile: MidiProfile::GENERIC_ID.into(),
    })
    .unwrap();
    learn_and_save(&mut app, 0, 40);
    assert_eq!(app.active_midi_profile().id, "my_controller_2");
    assert_eq!(io.load_midi_profile(file).unwrap(), saved);
}

#[test]
fn a_copy_saved_somewhere_else_is_the_one_in_use() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    let listed = one_knob(20, FeedbackProtocol::None);
    io.insert_midi_profile("controllers/studio.midi.json", listed);
    app.apply(Action::SetMidiProfile {
        profile: "studio".into(),
    })
    .unwrap();
    let copy = Path::new("/gear/studio.midi.json");
    save_profile(&mut app, copy).unwrap();
    assert_eq!(app.config().midi_profile_path.as_deref(), Some(copy));

    let edited = one_knob(21, FeedbackProtocol::None);
    io.insert_midi_profile(copy, edited.clone());
    app.open_midi_profile_picker().unwrap();
    assert_eq!(app.active_midi_profile(), edited);
}

#[test]
fn saving_leaves_a_file_that_cannot_be_read_as_it_was() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.capture_mut()
        .arm_midi_learn(MidiTarget::FocusedMacro { slot: 0 });
    turn(&mut app, 20, 64);
    let file = Path::new("controllers/studio.midi.json");
    let slip = b"{\"name\":\"Studio\"";
    io.insert_file(file, slip.to_vec());
    let err = save_profile(&mut app, file).unwrap_err();
    assert!(format!("{err:#}").contains("studio.midi.json"), "{err:#}");
    assert_eq!(io.read_bounded(file, 1024).unwrap(), slip);
    assert_eq!(app.config().midi_mappings.len(), 1);
}

#[test]
fn saving_after_the_file_has_gone_keeps_everything_in_use() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.set_midi_pickup_choice(false);
    let file = Path::new("controllers/studio.midi.json");
    for path in [file, Path::new("controllers/other.midi.json")] {
        io.insert_midi_profile(file, one_knob(20, FeedbackProtocol::ArturiaDaw));
        app.apply(Action::SetMidiProfile {
            profile: "studio".into(),
        })
        .unwrap();
        io.remove_file(file).unwrap();
        app.open_midi_profile_picker().unwrap();
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.active_midi_profile().id, "studio");
        let problem = app.midi_profile_problem().unwrap();
        assert!(problem.contains("studio.midi.json"), "{problem}");
        app.capture_mut()
            .arm_midi_learn(MidiTarget::FocusedMacro { slot: 1 });
        turn(&mut app, 50, 64);
        save_profile(&mut app, path).unwrap();
        let saved = io.load_midi_profile(path).unwrap();
        assert_eq!(saved.feedback, FeedbackProtocol::ArturiaDaw);
        assert_eq!(saved.mappings.len(), 2);
        assert_eq!(app.active_midi_profile(), saved);
    }
}

/// However the musician leaves a controller, the question names what would be lost and nothing
/// else, and staying keeps it.
#[test]
fn leaving_a_controller_asks_about_exactly_what_would_be_lost() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.set_midi_pickup_choice(false);
    let named = |name: &str| MidiProfile {
        name: name.into(),
        ..one_knob(20, FeedbackProtocol::ArturiaDaw)
    };
    let studio = Path::new("controllers/studio.midi.json");
    let tour = Path::new("/gear/tour.midi.json");
    io.insert_midi_profile(studio, named("Studio Keys"));
    io.insert_midi_profile(tour, named("Tour Keys"));
    let listed = |id: &str| ProfileChoice::Listed(id.into());
    let ask = |app: &mut App, to: ProfileChoice| {
        app.request_midi_profile(to).unwrap();
        app.confirm_prompt().map(|(_, question)| question)
    };

    // The file is there, so there is nothing to ask.
    assert_eq!(ask(&mut app, listed("studio")), None);
    assert_eq!(ask(&mut app, listed("generic")), None);
    assert_eq!(ask(&mut app, listed("studio")), None);

    io.remove_file(studio).unwrap();
    assert_eq!(ask(&mut app, listed("studio")), None);
    for (to, question) in [
        (
            listed("generic"),
            "Switch profile to Generic MIDI? Loses Studio Keys, whose file is gone.",
        ),
        (
            ProfileChoice::File(tour.into()),
            "Switch profile to Tour Keys? Loses Studio Keys, whose file is gone.",
        ),
    ] {
        assert_eq!(ask(&mut app, to).as_deref(), Some(question));
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.active_midi_profile().name, "Studio Keys");
    }

    // With a control learned on top, choosing the same profile again costs only that.
    app.capture_mut()
        .arm_midi_learn(MidiTarget::FocusedMacro { slot: 1 });
    turn(&mut app, 50, 64);
    assert_eq!(
        ask(&mut app, listed("generic")).unwrap(),
        "Switch profile to Generic MIDI? Loses Studio Keys, whose file is gone. \
         Clears 1 user mapping."
    );
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(
        ask(&mut app, listed("studio")).unwrap(),
        "Switch profile to Studio Keys? Clears 1 user mapping."
    );
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.active_midi_profile().name, "Studio Keys");
    assert!(app.config().midi_mappings.is_empty());

    // Renamed or moved, the same controls are still in a file, so nothing is lost.
    let stage = Path::new("controllers/stage.midi.json");
    let away = Path::new("/gear/studio.midi.json");
    for file in [stage, away] {
        io.insert_midi_profile(file, named("Studio Keys"));
    }
    app.request_midi_profile(listed("generic")).unwrap();
    assert_eq!(app.active_midi_profile().id, MidiProfile::GENERIC_ID);
    app.request_midi_profile(listed("stage")).unwrap();
    io.remove_file(stage).unwrap();
    assert_eq!(ask(&mut app, ProfileChoice::File(away.into())), None);
    assert_eq!(app.active_midi_profile().name, "Studio Keys");

    // A control learned while the question is open is asked about before it goes.
    io.remove_file(away).unwrap();
    ask(&mut app, listed("generic")).unwrap();
    app.capture_mut()
        .arm_midi_learn(MidiTarget::FocusedMacro { slot: 1 });
    turn(&mut app, 50, 64);
    app.press_keys(["y"]).unwrap();
    assert_eq!(
        app.confirm_prompt().unwrap().1,
        "Switch profile to Generic MIDI? Loses Studio Keys, whose file can't be read. \
         Clears 1 user mapping."
    );
    app.press_keys(["Esc"]).unwrap();
    app.preferences_mut().clear_mappings();

    // Agreeing loads the chosen file. One on a drive that has gone away is lost the same way.
    ask(&mut app, ProfileChoice::File(tour.into())).unwrap();
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.active_midi_profile().name, "Tour Keys");
    assert_eq!(
        ask(&mut app, listed("generic")).unwrap(),
        "Switch profile to Generic MIDI? Unloads custom profile 'Tour Keys'."
    );
    app.press_keys(["Esc"]).unwrap();
    io.remove_file(tour).unwrap();
    assert_eq!(
        ask(&mut app, listed("generic")).unwrap(),
        "Switch profile to Generic MIDI? Loses Tour Keys, whose file can't be read."
    );
    app.press_keys(["Esc"]).unwrap();

    // Moved in among the listed ones, it isn't lost at all.
    let moved = Path::new("controllers/tour.midi.json");
    io.insert_midi_profile(moved, named("Tour Keys"));
    let question = ask(&mut app, listed("generic")).unwrap();
    assert!(!question.contains("Loses"), "{question}");
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.active_midi_profile().id, MidiProfile::GENERIC_ID);

    // `0` on the Profile row is one more way to leave.
    assert_eq!(ask(&mut app, listed("tour")), None);
    io.remove_file(moved).unwrap();
    app.capture_mut()
        .select_midi_row(super::MidiDeckRow::Profile.index(), 0);
    app.reset_midi_deck_row().unwrap();
    assert_eq!(
        app.confirm_prompt().unwrap().1,
        "Switch profile to Generic MIDI? Loses Tour Keys, whose file is gone."
    );
}

#[test]
fn resetting_settings_asks_before_a_controller_is_lost() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.set_midi_pickup_choice(false);
    let file = Path::new("controllers/studio.midi.json");
    io.insert_midi_profile(file, one_knob(20, FeedbackProtocol::ArturiaDaw));
    app.apply(Action::SetMidiProfile {
        profile: "studio".into(),
    })
    .unwrap();
    app.capture_mut()
        .arm_midi_learn(MidiTarget::FocusedMacro { slot: 1 });
    turn(&mut app, 50, 64);
    io.remove_file(file).unwrap();

    app.press_keys(["Ctrl+,", "r"]).unwrap();
    let (_, question) = app.confirm_prompt().unwrap();
    for cost in [
        "Loses Studio Keys, whose file is gone.",
        "Clears 1 user mapping.",
    ] {
        assert!(question.contains(cost), "{question}");
    }
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.active_midi_profile().id, "studio");
    assert_eq!(app.config().midi_mappings.len(), 1);

    // Another one learned while the question is open is asked about too.
    app.press_keys(["r"]).unwrap();
    app.capture_mut()
        .arm_midi_learn(MidiTarget::FocusedMacro { slot: 2 });
    turn(&mut app, 51, 64);
    app.press_keys(["y"]).unwrap();
    let (_, question) = app.confirm_prompt().unwrap();
    assert!(question.contains("Clears 2 user mappings."), "{question}");
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.active_midi_profile().id, MidiProfile::GENERIC_ID);
    assert!(app.config().midi_mappings.is_empty());
}

#[test]
fn a_profile_repaired_after_launch_keeps_its_controls_when_saved() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.set_midi_pickup_choice(false);
    let file = Path::new("/gear/studio.midi.json");
    io.insert_file(file, b"{\"name\":".to_vec());
    app.preferences_mut().profile_path(file);
    app.reread_custom_midi_profile();
    app.capture_mut()
        .arm_midi_learn(MidiTarget::FocusedMacro { slot: 1 });
    turn(&mut app, 50, 64);

    io.insert_midi_profile(file, one_knob(20, FeedbackProtocol::ArturiaDaw));
    save_profile(&mut app, file).unwrap();
    let saved = io.load_midi_profile(file).unwrap();
    assert_eq!(saved.feedback, FeedbackProtocol::ArturiaDaw);
    assert_eq!(saved.mappings.len(), 2);
}

#[test]
fn saving_leaves_another_controller_alone_unless_told_to_replace_it() {
    let io = Arc::new(MemoryHostIo::default());
    let mut app = App::new_with_host_io(Project::demo(), "test.json".into(), io.clone()).unwrap();
    app.set_midi_pickup_choice(false);
    let file = Path::new("controllers/studio.midi.json");
    let studio = one_knob(20, FeedbackProtocol::ArturiaDaw);
    io.insert_midi_profile(file, studio.clone());
    app.capture_mut()
        .arm_midi_learn(MidiTarget::FocusedMacro { slot: 0 });
    turn(&mut app, 40, 64);

    let err = save_profile(&mut app, file).unwrap_err();
    assert!(err.to_string().contains("studio.midi.json"), "{err:#}");
    assert_eq!(io.load_midi_profile(file).unwrap(), studio);
    assert_eq!(app.config().midi_mappings.len(), 1);

    let request = FileDialogRequest::SaveMidiProfile {
        suggested: file.to_owned(),
    };
    app.apply_file_dialog_result(request, file.to_owned())
        .unwrap();
    let replaced = io.load_midi_profile(file).unwrap();
    assert_eq!(replaced.feedback, FeedbackProtocol::None);
    assert_eq!(app.active_midi_profile(), replaced);
}
