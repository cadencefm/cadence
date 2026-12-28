use super::common::empty_app;
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    authoring::{DraftField, DraftInput},
    Action, App, DeckKind, EditScope, Focus, PlacedSound, Workspace,
};
use cadence_core::{
    material::{Edit, NodeBody, PhaseMode, TransformOp, ValuePoint, ValueUnit, VoiceSlots},
    mixer::{OutParam, RackRef},
    music::NoteEvent,
    params::{ParamRef, ValueMode},
    rack::RackTemplate,
};

fn app() -> App {
    empty_app()
}
fn add_init_lane(app: &mut App, name: &str) {
    app.apply(Action::PlacedLane {
        name: name.into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 1,
        events: vec![NoteEvent::degree(0, 1)],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
}
fn values(app: &App, name: &str) -> Vec<ValuePoint> {
    let NodeBody::Values { points, .. } = &app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some(name))
        .unwrap()
        .body
    else {
        panic!("Expected values");
    };
    points.clone()
}
fn harmony(app: &mut App) {
    app.press_keys([
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dHarmony"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    for (step, val_text) in [(24, "-2"), (32, "2"), (56, "-1")] {
        app.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step })
            .unwrap();
        app.press_keys([
            cadence_app::KeyStep::stroke("e"),
            cadence_app::KeyStep::text(val_text),
            cadence_app::KeyStep::stroke("Enter"),
        ])
        .unwrap();
    }
}

#[test]
fn modal_harmony_matches_ex_and_typed_gestures_with_meaningful_undo() {
    let mut keys = app();
    harmony(&mut keys);
    assert_eq!(keys.cursor(), 56);
    assert_eq!(keys.value_cursor().unwrap().step, 57);
    assert_eq!(
        keys.revision(),
        4,
        "one creation plus three completed fields"
    );
    let mut typed = app();
    typed
        .apply(Action::CreateNode {
            name: Some("Harmony".into()),
            body: NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 64,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.0,
                }],
            },
        })
        .unwrap();
    let id = typed.selected_node().unwrap();
    for (step, value) in [(24, -2.0), (32, 2.0), (56, -1.0)] {
        typed
            .apply(Action::Edit {
                edit: Edit::SetValue {
                    node: id,
                    step,
                    value: Some(value),
                },
            })
            .unwrap();
    }
    assert_eq!(keys.project(), typed.project());
    assert_eq!(keys.revision(), typed.revision());
    keys.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(values(&keys, "Harmony").len(), 3);
    keys.press_keys(["Ctrl+Shift+Z"]).unwrap();
    assert_eq!(keys.project(), typed.project());
}

#[test]
fn source_pickers_create_moving_atomically_and_edit_preserves_identity() {
    let mut a = app();
    a.press_keys([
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
    let motif = a.selected_node().unwrap();
    harmony(&mut a);
    let harmony = a.selected_node().unwrap();
    let before = a.project().clone();
    let revision = a.revision();
    a.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("Moving"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("l"),
    ])
    .unwrap();
    let choice = a.authoring_view().unwrap();
    assert_eq!(choice.input, DraftInput::Reference);
    assert_eq!(choice.field, DraftField::Notes);
    assert!(choice.candidates.iter().any(|c| c.id == Some(motif)));
    assert!(!choice.candidates.iter().any(|c| c.id == Some(harmony)));
    a.press_keys(["Enter"]).unwrap();
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
    assert_eq!(a.authoring_view().unwrap().field, DraftField::Degrees);
    a.press_keys(["Enter"]).unwrap();
    assert!(a.authoring_view().is_none());
    assert_eq!(a.revision(), revision + 1);
    let moving = a.selected_node().unwrap();
    assert_eq!(
        a.project().node(moving).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: motif,
            side: vec![harmony],
        }
    );
    assert_eq!(a.project().node_period(moving).unwrap(), 320);
    a.press_keys(["e", "t", "Enter", "1", "2", "Enter", "Enter"])
        .unwrap();
    assert_eq!(a.project().node(moving).unwrap().name_str(), Some("Moving"));
    assert_eq!(
        a.project().node(moving).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 12 },
            bypassed: false,
            main: motif,
            side: Vec::new(),
        }
    );
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        a.project().node(moving).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: motif,
            side: vec![harmony],
        }
    );
}

#[test]
fn cancelling_and_invalid_creation_preserve_score_and_navigation() {
    let mut a = app();
    harmony(&mut a);
    let before = a.project().clone();
    let revision = a.revision();
    let cursor = a.cursor();
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dScratch"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(a.authoring_view().unwrap().error.is_some());
    assert_eq!(a.project(), &before);
    a.press_keys(["Home"]).unwrap();
    assert!(
        a.authoring_view().is_some(),
        "transport must preserve the field"
    );
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.cursor(), cursor);
    assert_eq!(a.active_canvas(), Workspace::Pattern);
    assert_eq!(a.focus(), Focus::Canvas);
    assert_eq!(a.scope(), EditScope::Definition);
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dDraft"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("BackTab"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("Renamed"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::stroke("3"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let new = a.project().node(a.selected_node().unwrap()).unwrap();
    assert_eq!(new.name_str(), Some("Renamed"));
    assert!(matches!(new.body, NodeBody::Values { period: 32, .. }));
}

#[test]
fn value_navigation_never_creates_points_and_entry_errors_remain_editable() {
    let mut a = app();
    harmony(&mut a);
    let before = a.project().clone();
    let revision = a.revision();
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 24 })
        .unwrap();
    assert_eq!(a.cursor(), 24);
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 25 })
        .unwrap();
    let view = a.value_cursor().unwrap();
    assert!(!view.authored);
    assert_eq!(view.held_from, 24);
    assert_eq!(view.value, -2.0);
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
    a.press_keys(["Enter", "1", ".", "5", "Enter"]).unwrap();
    assert_eq!(a.value_input_view().unwrap().input, "1.5");
    assert!(a.value_input_view().unwrap().error.is_some());
    assert_eq!(a.project(), &before);
    a.press_keys(["Ctrl+u", "-", "4", "Enter"]).unwrap();
    assert!(a.value_input_view().is_none());
    assert_eq!(a.cursor(), 25);
    assert_eq!(a.value_cursor().unwrap().value, -4.0);
    assert_eq!(a.revision(), revision + 1);
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 26 })
        .unwrap();
    a.press_keys(["Enter", "9", "Esc"]).unwrap();
    assert!(!a.value_cursor().unwrap().authored);
    assert_eq!(a.revision(), revision + 1);
    a.press_keys(["Enter", "-", "4", "Enter"]).unwrap();
    assert_eq!(a.value_cursor().unwrap().value, -4.0);
}

#[test]
fn normalized_point_entry_nudges_interpolation_and_delete_have_explicit_scope() {
    let mut a = app();
    a.press_keys([
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("vSweep"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("r"),
    ])
    .unwrap();
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 8 })
        .unwrap();
    a.press_keys(["Enter", "8", "0", "%", "Enter"]).unwrap();
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 4 })
        .unwrap();
    let initial = a.project().clone();
    assert!((a.value_cursor().unwrap().value - 0.4).abs() < 1e-6);
    assert!(!a.value_cursor().unwrap().authored);
    let revision = a.revision();
    a.apply_pointer_op(cadence_app::pointer::DragOp::SetValuePoint {
        index: 4,
        value: 0.43,
    })
    .unwrap();
    assert!((a.value_cursor().unwrap().value - 0.43).abs() < 1e-6);
    assert_eq!(a.revision(), revision + 1);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.project(), &initial);
    a.press_keys(["v", "w"]).unwrap();
    assert_eq!(a.mode_name(), "STUDIO");
    assert_eq!(a.value_cursor().unwrap().mode, ValueMode::Hold);
    assert_eq!(a.value_cursor().unwrap().value, 0.0);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.project(), &initial);
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 8 })
        .unwrap();
    a.press_keys(["x"]).unwrap();
    assert_eq!(values(&a, "Sweep").len(), 1);
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 0 })
        .unwrap();
    let before = a.project().clone();
    let revision = a.revision();
    assert!(a.press_keys(["x"]).is_err());
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
}

#[test]
fn counts_and_unmodified_workspace_leader_do_not_steal_text_or_mute() {
    let mut a = app();
    add_init_lane(&mut a, "Tone");
    harmony(&mut a);
    let before = a.project().clone();
    let revision = a.revision();
    // Direct deck keys `4` (Mixer) -> `2` (Pattern) never mutate musical project or revision.
    a.press_keys(["4", "2"]).unwrap();
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
    assert!(
        !a.flags().lane_muted(a.project().lanes[0].id),
        "Pattern deck keys cannot mute a lane"
    );
    a.press_keys(["z"]).unwrap();
    assert!(a.is_window_prefix());
    a.press_keys(["z"]).unwrap();
    assert!(a.workspace_zoomed());
    a.press_keys(["z", "z"]).unwrap();
    assert!(!a.workspace_zoomed());
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dzmwjk"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        a.project()
            .node(a.selected_node().unwrap())
            .unwrap()
            .name_str(),
        Some("zmwjk")
    );
    assert_eq!(a.revision(), revision + 1);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.project(), &before);
}

#[test]
fn mixer_strip_keys_use_decibels_and_viewport_pages_without_muting() {
    let mut a = app();
    add_init_lane(&mut a, "One");
    add_init_lane(&mut a, "Two");
    a.press_keys(["4"]).unwrap();
    let r0 = RackRef::Rack(a.project().racks[0].id);
    a.apply_pointer_op(cadence_app::pointer::MixerOp::SelectMixerRack(r0))
        .unwrap();
    let first = a.selected_rack();
    let before = a.project().clone();
    let revision = a.revision();
    // Always-live Mixer Fader drag (`SetRackFader` / exact `-3dB`) drops -3 dB cleanly without muting.
    a.apply_pointer_op(cadence_app::pointer::DragOp::SetRackFader {
        rack: first,
        norm: cadence_core::dsp::channel_gain_to_norm(cadence_core::dsp::db_to_lin(-3.0)),
    })
    .unwrap();
    assert_eq!(a.mode_name(), "STUDIO");
    let rack = a.project().rack_ref(first).unwrap();
    assert!((cadence_core::dsp::lin_to_db(rack.out.gain) + 3.0).abs() < 0.05);
    assert!(!a.flags().rack_muted(first));
    assert_eq!(a.revision(), revision + 1);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.mode_name(), "STUDIO");
    assert_eq!(a.project(), &before);

    let revision = a.revision();
    let r_before = a.selected_rack();
    a.apply_pointer_op(cadence_app::pointer::ViewportOp::ScrollDeck {
        deck: DeckKind::Mixer,
        delta_x: 2.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(
        a.selected_rack(),
        r_before,
        "horizontal Mixer scroll must pan bank viewport without mutating selected_rack"
    );
    a.apply_pointer_op(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    assert_eq!(a.selected_rack(), RackRef::Master);
    a.apply_pointer_op(cadence_app::pointer::MixerOp::SelectMixerRack(first))
        .unwrap();
    assert_eq!(a.selected_rack(), first);
    assert_eq!(a.revision(), revision);

    let gain = |a: &App| a.project().rack_ref(first).unwrap().out.gain;
    a.apply_pointer_op(cadence_app::pointer::DragOp::SetRackFader {
        rack: first,
        norm: 0.0,
    })
    .unwrap();
    assert_eq!(gain(&a), 0.0);
    a.press_keys(["Alt+m"]).unwrap();
    assert!(a.flags().rack_muted(first));
}

#[test]
fn mixer_fader_and_detail_channel_nudge_headroom_and_param_db_parsing() {
    use cadence_core::dsp::{
        channel_gain_to_norm, db_to_lin, lin_to_db, CHANNEL_GAIN_UNITY_NORM, MAX_CHANNEL_GAIN,
    };

    let mut a = app();
    add_init_lane(&mut a, "One");
    a.press_keys(["4"]).unwrap();
    let rack = RackRef::Rack(a.project().racks[0].id);
    a.apply_pointer_op(cadence_app::pointer::MixerOp::SelectMixerRack(rack))
        .unwrap();
    let gain = |a: &App| a.project().rack_ref(rack).unwrap().out.gain;

    // 1. Mixer Fader headroom up to +6.0 dB (`norm = 1.0`) and unity reset (`0`).
    assert_eq!(gain(&a), 1.0);
    a.apply_pointer_op(cadence_app::pointer::DragOp::SetRackFader {
        rack,
        norm: channel_gain_to_norm(db_to_lin(4.0)),
    })
    .unwrap();
    assert!((lin_to_db(gain(&a)) - 4.0).abs() < 0.05);
    a.apply_pointer_op(cadence_app::pointer::DragOp::SetRackFader {
        rack,
        norm: channel_gain_to_norm(db_to_lin(6.0)),
    })
    .unwrap();
    assert!((lin_to_db(gain(&a)) - 6.0).abs() < 1e-4);
    a.apply_pointer_op(cadence_app::pointer::DragOp::SetRackFader { rack, norm: 1.0 })
        .unwrap();
    assert_eq!(gain(&a), MAX_CHANNEL_GAIN);

    // `0` resets fader back to exact 1.0 unity.
    a.press_keys(["0"]).unwrap();
    assert_eq!(gain(&a), 1.0);

    // 2. Open Detail::Rack (`Q → r → e`), verify Out Gain control display & 3/4-throw unity normalized bar.
    a.press_keys(["q", "r", "e"]).unwrap();
    let gain_row = a
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                cadence_app::ControlTarget::Param(ParamRef::Out {
                    rack: r,
                    param: OutParam::Gain,
                }) if r == rack
            )
        })
        .expect("Out Gain control on Detail::Rack");
    a.set_control_cursor(gain_row);
    let gain_ctrl = &a.control_descriptors()[gain_row];
    assert_eq!(gain_ctrl.label, "Gain");
    assert_eq!(gain_ctrl.display, "+0.0 dB");
    assert_eq!(gain_ctrl.normalized, Some(CHANNEL_GAIN_UNITY_NORM));

    // Rotary knob nudging (`cadence_app::pointer::DragOp::NudgeControlRow`) up to +6.0 dB and `0` unity reset.
    for _ in 0..3 {
        a.apply_pointer_op(cadence_app::pointer::DragOp::NudgeControlRow {
            row: gain_row,
            delta: 1,
        })
        .unwrap();
    }
    assert!((lin_to_db(gain(&a)) - 3.0).abs() < 1e-4);
    assert_eq!(a.control_descriptors()[gain_row].display, "+3.0 dB");
    for _ in 0..4 {
        a.apply_pointer_op(cadence_app::pointer::DragOp::NudgeControlRow {
            row: gain_row,
            delta: 1,
        })
        .unwrap(); // clamps at +6.0 dB
    }
    assert!((lin_to_db(gain(&a)) - 6.0).abs() < 1e-4);
    a.press_keys(["0"]).unwrap(); // exact 0.0 dB unity snap
    assert_eq!(gain(&a), 1.0);

    // 3. ValueInput on Out Gain accepts bare dB, explicit dB, %, and `-inf`, and rejects out-of-range values cleanly.
    let enter_gain = |a: &mut App, text: &str| {
        a.press_keys([
            cadence_app::KeyStep::stroke("Enter"),
            cadence_app::KeyStep::text(text),
            cadence_app::KeyStep::stroke("Enter"),
        ])
    };
    enter_gain(&mut a, "+3.5dB").unwrap();
    assert!((gain(&a) - db_to_lin(3.5)).abs() < 1e-5);
    assert_eq!(a.control_descriptors()[gain_row].display, "+3.5 dB");
    assert!(
        (a.control_descriptors()[gain_row].normalized.unwrap()
            - channel_gain_to_norm(db_to_lin(3.5)))
        .abs()
            < 1e-5
    );

    enter_gain(&mut a, "-3").unwrap();
    assert!((gain(&a) - db_to_lin(-3.0)).abs() < 1e-5);
    enter_gain(&mut a, "0").unwrap();
    assert_eq!(gain(&a), 1.0);
    enter_gain(&mut a, "150%").unwrap();
    assert!((gain(&a) - 1.5).abs() < 1e-5);
    enter_gain(&mut a, "200%").unwrap();
    assert_eq!(gain(&a), MAX_CHANNEL_GAIN);
    assert_eq!(a.control_descriptors()[gain_row].normalized, Some(1.0));
    enter_gain(&mut a, "-inf").unwrap();
    assert_eq!(gain(&a), 0.0);
    assert_eq!(a.control_descriptors()[gain_row].display, "-inf dB");
    assert_eq!(a.control_descriptors()[gain_row].normalized, Some(0.0));

    // Stepping up from -inf on Detail::Rack enters at -60 dB cleanly.
    a.apply_pointer_op(cadence_app::pointer::DragOp::NudgeControlRow {
        row: gain_row,
        delta: 1,
    })
    .unwrap();
    assert!((gain(&a) - 0.001).abs() < 1e-8);
    a.apply_pointer_op(cadence_app::pointer::DragOp::NudgeControlRow {
        row: gain_row,
        delta: -1,
    })
    .unwrap();
    assert_eq!(gain(&a), 0.0);

    // Out-of-range inputs are rejected without mutating state.
    for bad in ["+7dB", "6.1", "+7", "205%"] {
        enter_gain(&mut a, bad).unwrap();
        assert!(
            a.value_input_view().and_then(|v| v.error).is_some(),
            "out-of-range gain `{bad}` must show a ValueInput error"
        );
        a.press_keys(["Esc"]).unwrap();
    }
    assert_eq!(gain(&a), 0.0);
}

#[test]
fn unchanged_explicit_value_is_repeatable_without_a_spurious_undo() {
    let mut a = app();
    a.press_keys([
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dZeros"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(a.revision(), 1, "same-value entry adds no musical revision");
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 1 })
        .unwrap();
    a.press_keys(["Enter", "0", "Enter"]).unwrap();
    assert_eq!(a.revision(), 2);
    assert_eq!(
        values(&a, "Zeros"),
        vec![
            ValuePoint {
                step: 0,
                value: 0.0
            },
            ValuePoint {
                step: 1,
                value: 0.0
            }
        ]
    );
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(values(&a, "Zeros").len(), 1);
}

#[test]
fn value_entry_keeps_home_global_and_blocks_unrelated_musical_history() {
    let mut a = app();
    harmony(&mut a);
    let before = a.project().clone();
    let revision = a.revision();
    a.press_keys(["Enter", "-", "9", "Home", "Ctrl+r"]).unwrap();
    assert_eq!(a.value_input_view().unwrap().input, "-9");
    assert!(!a.playing());
    assert_eq!(a.transport_step(), 0);
    assert_eq!(a.revision(), revision);
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.project(), &before);
}

#[test]
fn stopping_preserves_direct_lens_and_step_navigation() {
    let mut a = app();
    add_init_lane(&mut a, "One");
    a.press_keys(["4"]).unwrap();
    let rack = RackRef::Rack(a.project().racks[0].id);
    for home in [true, false] {
        a.apply(Action::SetParam {
            address: ParamRef::Out {
                rack,
                param: OutParam::Gain,
            },
            value: 0.1,
        })
        .unwrap();
        if home {
            a.press_keys(["Home"]).unwrap();
        } else {
            a.apply(Action::Stop).unwrap();
        }
        assert!(!a.playing());
        assert_eq!(a.active_canvas(), cadence_app::Workspace::Mixer);
    }
    harmony(&mut a);
    a.apply_pointer_op(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 24 })
        .unwrap();
    assert_eq!(a.cursor(), 24);
}

#[test]
fn new_document_clears_pending_entry_and_starts_with_its_own_history() {
    let mut a = app();
    harmony(&mut a);
    let before = a.project().clone();
    a.press_keys(["Enter", "-", "9"]).unwrap();
    a.apply(Action::New {
        title: Some("Fresh".into()),
    })
    .unwrap();
    assert!(a.press_keys(["y"]).unwrap()[0].project_boundary);
    assert!(!a.is_value_input());
    assert!(!a.is_authoring());
    assert_eq!(a.mode_name(), "STUDIO");
    assert_ne!(a.project(), &before);
    assert!(!a.dirty());
    assert!(!a.apply(Action::Undo).unwrap().changed);
    assert_eq!(a.project().title.as_str(), "Fresh");
    a.apply(Action::SetTempo { bpm: 141.0 }).unwrap();
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dUnfinished"),
    ])
    .unwrap();
    assert!(a.is_authoring());
    a.apply(Action::New { title: None }).unwrap();
    assert!(a.press_keys(["y"]).unwrap()[0].project_boundary);
    assert!(!a.is_authoring());
    assert_eq!(a.mode_name(), "STUDIO");
}
