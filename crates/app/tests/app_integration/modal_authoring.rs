use super::common::empty_app;
use cadence_app::pointer::{ViewportOp, ViewportTarget};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    authoring::{DraftField, DraftInput},
    App, DeckKind, EditScope, Focus, PlacedSound, Workspace,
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
    app.author(cadence_app::ScoreEdit::PlacedLane {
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
        .document()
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
        app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step })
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
    assert_eq!(keys.editor().workspace().material_position().step(), 56);
    assert_eq!(
        keys.editor()
            .workspace()
            .value_cursor(keys.document().project())
            .unwrap()
            .step,
        57
    );
    assert_eq!(
        keys.document().revision(),
        4,
        "one creation plus three completed fields"
    );
    let mut typed = app();
    typed
        .author(cadence_app::MaterialEdit::CreateNode {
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
    let id = typed.editor().workspace().selection().node().unwrap();
    for (step, value) in [(24, -2.0), (32, 2.0), (56, -1.0)] {
        typed
            .author(cadence_app::MaterialEdit::Edit {
                edit: Edit::SetValue {
                    node: id,
                    step,
                    value: Some(value),
                },
            })
            .unwrap();
    }
    assert_eq!(keys.document().project(), typed.document().project());
    assert_eq!(keys.document().revision(), typed.document().revision());
    keys.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(values(&keys, "Harmony").len(), 3);
    keys.press_keys(["Ctrl+Shift+Z"]).unwrap();
    assert_eq!(keys.document().project(), typed.document().project());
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
    let motif = a.editor().workspace().selection().node().unwrap();
    harmony(&mut a);
    let harmony = a.editor().workspace().selection().node().unwrap();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    a.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("Moving"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("l"),
    ])
    .unwrap();
    let choice = a.projection(&Default::default()).authoring().unwrap();
    assert_eq!(choice.input, DraftInput::Reference);
    assert_eq!(choice.field, DraftField::Notes);
    assert!(choice.candidates.iter().any(|c| c.id == Some(motif)));
    assert!(!choice.candidates.iter().any(|c| c.id == Some(harmony)));
    a.press_keys(["Enter"]).unwrap();
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    assert_eq!(
        a.projection(&Default::default()).authoring().unwrap().field,
        DraftField::Degrees
    );
    a.press_keys(["Enter"]).unwrap();
    assert!(a.projection(&Default::default()).authoring().is_none());
    assert_eq!(a.document().revision(), revision + 1);
    let moving = a.editor().workspace().selection().node().unwrap();
    assert_eq!(
        a.document().project().node(moving).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: motif,
            side: vec![harmony],
        }
    );
    assert_eq!(a.document().project().node_period(moving).unwrap(), 320);
    a.press_keys(["r", "t", "Enter", "1", "2", "Enter", "Enter"])
        .unwrap();
    assert_eq!(
        a.document().project().node(moving).unwrap().name_str(),
        Some("Moving")
    );
    assert_eq!(
        a.document().project().node(moving).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 12 },
            bypassed: false,
            main: motif,
            side: Vec::new(),
        }
    );
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        a.document().project().node(moving).unwrap().body,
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
    let before = a.document().project().clone();
    let revision = a.document().revision();
    let cursor = a.editor().workspace().material_position().step();
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dScratch"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(a
        .projection(&Default::default())
        .authoring()
        .unwrap()
        .error
        .is_some());
    assert_eq!(a.document().project(), &before);
    a.press_keys(["Home"]).unwrap();
    assert!(
        a.projection(&Default::default()).authoring().is_some(),
        "transport must preserve the field"
    );
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), cursor);
    assert_eq!(a.editor().workspace().workspace(), Workspace::Pattern);
    assert_eq!(a.editor().workspace().focus(), Focus::Canvas);
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Definition
    );
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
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
    let new = a
        .document()
        .project()
        .node(a.editor().workspace().selection().node().unwrap())
        .unwrap();
    assert_eq!(new.name_str(), Some("Renamed"));
    assert!(matches!(new.body, NodeBody::Values { period: 32, .. }));
}

#[test]
fn value_navigation_never_creates_points_and_entry_errors_remain_editable() {
    let mut a = app();
    harmony(&mut a);
    let before = a.document().project().clone();
    let revision = a.document().revision();
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 24 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 24);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 25 })
        .unwrap();
    let view = a
        .editor()
        .workspace()
        .value_cursor(a.document().project())
        .unwrap();
    assert!(!view.authored);
    assert_eq!(view.held_from, 24);
    assert_eq!(view.value, -2.0);
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    a.press_keys(["Enter", "1", ".", "5", "Enter"]).unwrap();
    assert_eq!(
        a.projection(&Default::default())
            .value_entry()
            .unwrap()
            .input,
        "1.5"
    );
    assert!(a
        .projection(&Default::default())
        .value_entry()
        .unwrap()
        .error
        .is_some());
    assert_eq!(a.document().project(), &before);
    a.press_keys(["Ctrl+u", "-", "4", "Enter"]).unwrap();
    assert!(a.projection(&Default::default()).value_entry().is_none());
    assert_eq!(a.editor().workspace().material_position().step(), 25);
    assert_eq!(
        a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .value,
        -4.0
    );
    assert_eq!(a.document().revision(), revision + 1);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 26 })
        .unwrap();
    a.press_keys(["Enter", "9", "Esc"]).unwrap();
    assert!(
        !a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .authored
    );
    assert_eq!(a.document().revision(), revision + 1);
    a.press_keys(["Enter", "-", "4", "Enter"]).unwrap();
    assert_eq!(
        a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .value,
        -4.0
    );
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
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 8 })
        .unwrap();
    a.press_keys(["Enter", "8", "0", "%", "Enter"]).unwrap();
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 4 })
        .unwrap();
    let initial = a.document().project().clone();
    assert!(
        (a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .value
            - 0.4)
            .abs()
            < 1e-6
    );
    assert!(
        !a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .authored
    );
    let revision = a.document().revision();
    a.pointer_drag(cadence_app::pointer::DragOp::SetValuePoint {
        index: 4,
        value: 0.43,
    })
    .unwrap();
    assert!(
        (a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .value
            - 0.43)
            .abs()
            < 1e-6
    );
    assert_eq!(a.document().revision(), revision + 1);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.document().project(), &initial);
    a.press_keys(["v", "w"]).unwrap();
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    assert_eq!(
        a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .mode,
        ValueMode::Hold
    );
    assert_eq!(
        a.editor()
            .workspace()
            .value_cursor(a.document().project())
            .unwrap()
            .value,
        0.0
    );
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.document().project(), &initial);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 8 })
        .unwrap();
    a.press_keys(["x"]).unwrap();
    assert_eq!(values(&a, "Sweep").len(), 1);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 0 })
        .unwrap();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    assert!(a.press_keys(["x"]).is_err());
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
}

#[test]
fn counts_and_unmodified_workspace_leader_do_not_steal_text_or_mute() {
    let mut a = app();
    add_init_lane(&mut a, "Tone");
    harmony(&mut a);
    let before = a.document().project().clone();
    let revision = a.document().revision();
    // Direct deck keys `4` (Mixer) -> `2` (Pattern) never mutate musical project or revision.
    a.press_keys(["4", "2"]).unwrap();
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
    assert!(
        !a.document()
            .flags()
            .lane_muted(a.document().project().lanes[0].id),
        "Pattern deck keys cannot mute a lane"
    );
    a.press_keys(["z"]).unwrap();
    assert!(a.editor().is_window_prefix());
    a.press_keys(["z"]).unwrap();
    assert!(a.editor().workspace().workspace_zoomed());
    a.press_keys(["z", "z"]).unwrap();
    assert!(!a.editor().workspace().workspace_zoomed());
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
        a.document()
            .project()
            .node(a.editor().workspace().selection().node().unwrap())
            .unwrap()
            .name_str(),
        Some("zmwjk")
    );
    assert_eq!(a.document().revision(), revision + 1);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.document().project(), &before);
}

#[test]
fn mixer_strip_keys_use_decibels_and_viewport_pages_without_muting() {
    let mut a = app();
    add_init_lane(&mut a, "One");
    add_init_lane(&mut a, "Two");
    a.press_keys(["4"]).unwrap();
    let r0 = RackRef::Rack(a.document().project().racks[0].id);
    a.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(r0))
        .unwrap();
    let first = a.editor().workspace().selection().rack();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    // Always-live Mixer Fader drag (`SetRackFader` / exact `-3dB`) drops -3 dB cleanly without muting.
    a.pointer_drag(cadence_app::pointer::DragOp::SetRackFader {
        rack: first,
        norm: cadence_core::dsp::channel_gain_to_norm(cadence_core::dsp::db_to_lin(-3.0)),
    })
    .unwrap();
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    let rack = a.document().project().rack_ref(first).unwrap();
    assert!((cadence_core::dsp::lin_to_db(rack.out().gain()) + 3.0).abs() < 0.05);
    assert!(!a.document().flags().rack_muted(first));
    assert_eq!(a.document().revision(), revision + 1);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    assert_eq!(a.document().project(), &before);

    let revision = a.document().revision();
    let r_before = a.editor().workspace().selection().rack();
    a.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Mixer),
        delta_x: 2.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(
        a.editor().workspace().selection().rack(),
        r_before,
        "horizontal Mixer scroll must pan bank viewport without mutating selected_rack"
    );
    a.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    assert_eq!(a.editor().workspace().selection().rack(), RackRef::Master);
    a.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(first))
        .unwrap();
    assert_eq!(a.editor().workspace().selection().rack(), first);
    assert_eq!(a.document().revision(), revision);

    let gain = |a: &App| a.document().project().rack_ref(first).unwrap().out().gain();
    a.pointer_drag(cadence_app::pointer::DragOp::SetRackFader {
        rack: first,
        norm: 0.0,
    })
    .unwrap();
    assert_eq!(gain(&a), 0.0);
    a.press_keys(["Alt+m"]).unwrap();
    assert!(a.document().flags().rack_muted(first));
}

#[test]
fn mixer_fader_and_detail_channel_nudge_headroom_and_param_db_parsing() {
    use cadence_core::dsp::{
        channel_gain_to_norm, db_to_lin, lin_to_db, CHANNEL_GAIN_UNITY_NORM, MAX_CHANNEL_GAIN,
    };

    let mut a = app();
    add_init_lane(&mut a, "One");
    a.press_keys(["4"]).unwrap();
    let rack = RackRef::Rack(a.document().project().racks[0].id);
    a.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(rack))
        .unwrap();
    let gain = |a: &App| a.document().project().rack_ref(rack).unwrap().out().gain();

    // 1. Mixer Fader headroom up to +6.0 dB (`norm = 1.0`) and unity reset (`0`).
    assert_eq!(gain(&a), 1.0);
    a.pointer_drag(cadence_app::pointer::DragOp::SetRackFader {
        rack,
        norm: channel_gain_to_norm(db_to_lin(4.0)),
    })
    .unwrap();
    assert!((lin_to_db(gain(&a)) - 4.0).abs() < 0.05);
    a.pointer_drag(cadence_app::pointer::DragOp::SetRackFader {
        rack,
        norm: channel_gain_to_norm(db_to_lin(6.0)),
    })
    .unwrap();
    assert!((lin_to_db(gain(&a)) - 6.0).abs() < 1e-4);
    a.pointer_drag(cadence_app::pointer::DragOp::SetRackFader { rack, norm: 1.0 })
        .unwrap();
    assert_eq!(gain(&a), MAX_CHANNEL_GAIN);

    // `0` resets fader back to exact 1.0 unity.
    a.press_keys(["0"]).unwrap();
    assert_eq!(gain(&a), 1.0);

    // 2. Open Detail::Rack (`Q → r → e`), verify Out Gain control display & 3/4-throw unity normalized bar.
    a.press_keys(["q", "r", "e"]).unwrap();
    let gain_row = a
        .controls()
        .rows()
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
    a.view(cadence_app::Cursor::Control(gain_row)).unwrap();
    let gain_ctrl = &a.controls().rows()[gain_row];
    assert_eq!(gain_ctrl.label, "Gain");
    assert_eq!(gain_ctrl.display, "+0.0 dB");
    assert_eq!(gain_ctrl.normalized, Some(CHANNEL_GAIN_UNITY_NORM));

    // Rotary knob nudging (`cadence_app::pointer::DragOp::NudgeControlRow`) up to +6.0 dB and `0` unity reset.
    for _ in 0..3 {
        a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
            row: gain_row,
            delta: 1,
        })
        .unwrap();
    }
    assert!((lin_to_db(gain(&a)) - 3.0).abs() < 1e-4);
    assert_eq!(a.controls().rows()[gain_row].display, "+3.0 dB");
    for _ in 0..4 {
        a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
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
    assert_eq!(a.controls().rows()[gain_row].display, "+3.5 dB");
    assert!(
        (a.controls().rows()[gain_row].normalized.unwrap() - channel_gain_to_norm(db_to_lin(3.5)))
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
    assert_eq!(a.controls().rows()[gain_row].normalized, Some(1.0));
    enter_gain(&mut a, "-inf").unwrap();
    assert_eq!(gain(&a), 0.0);
    assert_eq!(a.controls().rows()[gain_row].display, "-inf dB");
    assert_eq!(a.controls().rows()[gain_row].normalized, Some(0.0));

    // Stepping up from -inf on Detail::Rack enters at -60 dB cleanly.
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: gain_row,
        delta: 1,
    })
    .unwrap();
    assert!((gain(&a) - 0.001).abs() < 1e-8);
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: gain_row,
        delta: -1,
    })
    .unwrap();
    assert_eq!(gain(&a), 0.0);

    // Out-of-range inputs are rejected without mutating state.
    for bad in ["+7dB", "6.1", "+7", "205%"] {
        enter_gain(&mut a, bad).unwrap();
        assert!(
            a.projection(&Default::default())
                .value_entry()
                .and_then(|v| v.error)
                .is_some(),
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
    assert_eq!(
        a.document().revision(),
        1,
        "same-value entry adds no musical revision"
    );
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 1 })
        .unwrap();
    a.press_keys(["Enter", "0", "Enter"]).unwrap();
    assert_eq!(a.document().revision(), 2);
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
    let before = a.document().project().clone();
    let revision = a.document().revision();
    a.press_keys(["Enter", "-", "9", "Home", "Ctrl+r"]).unwrap();
    assert_eq!(
        a.projection(&Default::default())
            .value_entry()
            .unwrap()
            .input,
        "-9"
    );
    assert!(!a.playback().playing());
    assert_eq!(a.playback().transport_step(), 0);
    assert_eq!(a.document().revision(), revision);
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.document().project(), &before);
}

#[test]
fn stopping_preserves_direct_lens_and_step_navigation() {
    let mut a = app();
    add_init_lane(&mut a, "One");
    a.press_keys(["4"]).unwrap();
    let rack = RackRef::Rack(a.document().project().racks[0].id);
    for home in [true, false] {
        a.author(cadence_app::ParamOp::SetParam {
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
            a.live(cadence_app::LiveOp::Stop).unwrap();
        }
        assert!(!a.playback().playing());
        assert_eq!(
            a.editor().workspace().workspace(),
            cadence_app::Workspace::Mixer
        );
    }
    harmony(&mut a);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 24 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 24);
}

#[test]
fn new_document_and_cross_document_undo_clear_pending_entry_state() {
    let mut a = app();
    harmony(&mut a);
    let before = a.document().project().clone();
    a.press_keys(["Enter", "-", "9"]).unwrap();
    a.session(cadence_app::SessionOp::New {
        title: Some("Fresh".into()),
    })
    .unwrap();
    assert!(!a.bindings().editing_value());
    assert!(!a.bindings().authoring());
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(a.document().project(), &before);
    a.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dUnfinished"),
    ])
    .unwrap();
    assert!(a.bindings().authoring());
    a.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    assert!(!a.bindings().authoring());
    assert_eq!(a.bindings().mode_name(), "STUDIO");
}
