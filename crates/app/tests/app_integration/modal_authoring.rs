use super::common::empty_app;
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    authoring::{DraftField, DraftInput},
    Action, App, EditScope, Focus, PlacedSound, Workspace,
};
use cadence_core::{
    material::{Edit, NodeBody, PhaseMode, TransformOp, ValuePoint, ValueUnit, VoiceSlots},
    mixer::ChannelParam,
    music::NoteEvent,
    params::{ParamAddress, ValueMode},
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
        cadence_app::KeyStep::text("gpndHarmony"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("l"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("-"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("l"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("l"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("-"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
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
    keys.press_keys(["u"]).unwrap();
    assert_eq!(values(&keys, "Harmony").len(), 3);
    keys.press_keys(["U"]).unwrap();
    assert_eq!(keys.project(), typed.project());
}

#[test]
fn source_pickers_create_moving_atomically_and_edit_preserves_identity() {
    let mut a = app();
    a.press_keys([
        cadence_app::KeyStep::text("gpnnMotif"),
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
        cadence_app::KeyStep::text("dMoving"),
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
    a.press_keys(["r", "t", "Enter", "1", "2", "Enter"])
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
    a.press_keys(["u"]).unwrap();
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
        cadence_app::KeyStep::text("ndScratch"),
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
    assert_eq!(a.workspace(), Workspace::Pattern);
    assert_eq!(a.focus(), Focus::Canvas);
    assert_eq!(a.scope(), EditScope::Definition);
    assert_eq!(a.project(), &before);
    assert_eq!(a.revision(), revision);
    a.press_keys([
        cadence_app::KeyStep::text("ndDraft"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("BackTab"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("Renamed"),
        cadence_app::KeyStep::stroke("Enter"),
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
    a.press_keys(["g", "g"]).unwrap();
    let before = a.project().clone();
    let revision = a.revision();
    a.press_keys(["w"]).unwrap();
    assert_eq!(a.cursor(), 24);
    a.press_keys(["j"]).unwrap();
    assert_eq!(a.cursor(), 32);
    a.press_keys(["k"]).unwrap();
    assert_eq!(a.cursor(), 24);
    a.press_keys(["2", "w"]).unwrap();
    assert_eq!(a.cursor(), 56);
    a.press_keys(["2", "b"]).unwrap();
    assert_eq!(a.cursor(), 24);
    a.press_keys(["l"]).unwrap();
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
    a.press_keys(["l", "Enter", "9", "Esc"]).unwrap();
    assert!(!a.value_cursor().unwrap().authored);
    assert_eq!(a.revision(), revision + 1);
    a.press_keys(["@"]).unwrap();
    assert_eq!(
        a.value_cursor().unwrap().value,
        -4.0,
        "repeat retargets the assigned value"
    );
}

#[test]
fn normalized_point_entry_nudges_interpolation_and_delete_have_explicit_scope() {
    let mut a = app();
    a.press_keys([
        cadence_app::KeyStep::text("gpnvSweep"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("l"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("h"),
    ])
    .unwrap();
    let initial = a.project().clone();
    assert!((a.value_cursor().unwrap().value - 0.4).abs() < 1e-6);
    assert!(!a.value_cursor().unwrap().authored);
    let revision = a.revision();
    a.press_keys(["e", "k", "k", "k"]).unwrap();
    assert!((a.value_cursor().unwrap().value - 0.43).abs() < 1e-6);
    assert_eq!(a.revision(), revision + 3);
    a.press_keys(["u", "u", "u"]).unwrap();
    assert_eq!(a.project(), &initial);
    a.press_keys(["m", "h"]).unwrap();
    assert_eq!(a.mode_name(), "EDIT");
    assert_eq!(a.value_cursor().unwrap().mode, ValueMode::Hold);
    assert_eq!(a.value_cursor().unwrap().value, 0.0);
    a.press_keys(["u"]).unwrap();
    assert_eq!(a.project(), &initial);
    a.press_keys(["w", "x", "Esc"]).unwrap();
    assert_eq!(values(&a, "Sweep").len(), 1);
    a.press_keys(["g", "g"]).unwrap();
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
    a.press_keys(["2", "4"]).unwrap();
    assert_eq!(a.pending_count(), Some(24));
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.pending_count(), None);
    assert_eq!(a.cursor(), 56);
    a.press_keys(["m"]).unwrap();
    assert!(
        !a.flags().lane_muted(a.project().lanes[0].id),
        "degree mode key cannot mute a lane"
    );
    a.press_keys(["z"]).unwrap();
    assert!(a.is_window_prefix());
    a.press_keys(["z"]).unwrap();
    assert!(a.workspace_zoomed());
    a.press_keys(["z", "z"]).unwrap();
    assert!(!a.workspace_zoomed());
    a.press_keys([
        cadence_app::KeyStep::text("ndzmwjk"),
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
    a.press_keys(["u"]).unwrap();
    assert_eq!(a.project(), &before);
}

#[test]
fn mixer_strip_keys_use_decibels_and_viewport_pages_without_muting() {
    let mut a = app();
    add_init_lane(&mut a, "One");
    add_init_lane(&mut a, "Two");
    a.press_keys([cadence_app::KeyStep::text("gmgg")]).unwrap();
    let first = a.selected_channel();
    let before = a.project().clone();
    let revision = a.revision();
    // Mixer Fader in Inline Console Mix: `J` drops -3 dB cleanly without muting.
    a.press_keys(["e", "J"]).unwrap();
    assert_eq!(a.mode_name(), "EDIT");
    let channel = match first {
        cadence_core::mixer::ChannelRef::Channel(id) => a.project().channel(id).unwrap(),
        _ => panic!(),
    };
    assert!((cadence_core::dsp::lin_to_db(channel.strip.gain) + 3.0).abs() < 1e-4);
    assert!(!a.flags().channel_muted(first));
    assert_eq!(a.revision(), revision + 1);
    a.press_keys(["u", "Esc"]).unwrap();
    assert_eq!(a.mode_name(), "NORMAL");
    assert_eq!(a.project(), &before);
    a.view_state_mut().mixer_page_size = 2;
    a.press_keys(["PageDown"]).unwrap();
    assert_eq!(
        a.selected_channel(),
        cadence_core::mixer::ChannelRef::Master
    );
    a.press_keys(["PageUp"]).unwrap();
    assert_eq!(a.selected_channel(), first);
    let revision = a.revision();
    a.press_keys(["l", "h"]).unwrap();
    assert_eq!(a.selected_channel(), first);
    assert_eq!(a.revision(), revision);
    a.apply(Action::SetParam {
        address: ParamAddress::Channel {
            channel: first,
            param: ChannelParam::Gain,
        },
        value: 0.001,
    })
    .unwrap();
    a.press_keys(["e", "j"]).unwrap();
    let gain = |a: &App| match first {
        cadence_core::mixer::ChannelRef::Channel(id) => a.project().channel(id).unwrap().strip.gain,
        _ => panic!(),
    };
    assert_eq!(gain(&a), 0.0);
    a.press_keys(["k"]).unwrap();
    assert!((gain(&a) - 0.001).abs() < 1e-8);
    a.press_keys(["Alt+m", "k", "k", "Esc"]).unwrap();
    assert!((cadence_core::dsp::lin_to_db(gain(&a)) + 58.0).abs() < 1e-4);
    assert!(a.flags().channel_muted(first));
}

#[test]
fn mixer_fader_and_detail_channel_nudge_headroom_and_param_db_parsing() {
    use cadence_core::dsp::{
        channel_gain_to_norm, db_to_lin, lin_to_db, CHANNEL_GAIN_UNITY_NORM, MAX_CHANNEL_GAIN,
    };

    let mut a = app();
    add_init_lane(&mut a, "One");
    a.press_keys([cadence_app::KeyStep::text("gmgg")]).unwrap();
    let ch = a.selected_channel();
    let gain = |a: &App| match ch {
        cadence_core::mixer::ChannelRef::Channel(id) => a.project().channel(id).unwrap().strip.gain,
        _ => panic!("expected audio channel"),
    };

    // 1. Mixer Fader in Inline Console Mix: `K` (+3 dB) / `k` (+1 dB) nudge cleanly past unity up to +6.0 dB.
    assert_eq!(gain(&a), 1.0);
    a.press_keys(["e", "K", "k"]).unwrap(); // +4.0 dB
    assert!((lin_to_db(gain(&a)) - 4.0).abs() < 1e-4);
    a.press_keys(["K", "K"]).unwrap(); // clamps at +6.0 dB
    assert!((lin_to_db(gain(&a)) - 6.0).abs() < 1e-4);
    assert!(gain(&a) <= MAX_CHANNEL_GAIN);

    // Stepping down 6 dB (`J` x2) snaps back to exact 1.0 unity.
    a.press_keys(["J", "J", "Esc"]).unwrap();
    assert_eq!(gain(&a), 1.0);

    // 2. Open Detail::Channel (`o`), verify Trim control display & 3/4-throw unity normalized bar.
    a.press_keys(["o"]).unwrap();
    let trim_ctrl = &a.control_descriptors()[0];
    assert_eq!(trim_ctrl.label, "Trim");
    assert_eq!(trim_ctrl.display, "+0.0 dB");
    assert_eq!(trim_ctrl.normalized, Some(CHANNEL_GAIN_UNITY_NORM));

    // Mode::Edit fine (`l`/`h`: ±1 dB) and coarse (`L`/`H`: ±3 dB) nudging up to +6.0 dB and back.
    a.press_keys(["e", "L"]).unwrap(); // +3.0 dB
    assert!((lin_to_db(gain(&a)) - 3.0).abs() < 1e-4);
    assert_eq!(a.control_descriptors()[0].display, "+3.0 dB");
    a.press_keys(["L"]).unwrap(); // +6.0 dB
    assert!((lin_to_db(gain(&a)) - 6.0).abs() < 1e-4);
    a.press_keys(["l"]).unwrap(); // stays clamped at +6.0 dB
    assert!((lin_to_db(gain(&a)) - 6.0).abs() < 1e-4);
    a.press_keys(["H"]).unwrap(); // +3.0 dB
    a.press_keys(["H", "Esc"]).unwrap(); // exact 0.0 dB unity snap
    assert_eq!(gain(&a), 1.0);

    // 3. ValueInput on Trim accepts bare dB, explicit dB, %, and `-inf`, and rejects out-of-range values cleanly.
    let enter_trim = |a: &mut App, text: &str| {
        a.press_keys([
            cadence_app::KeyStep::stroke("Enter"),
            cadence_app::KeyStep::text(text),
            cadence_app::KeyStep::stroke("Enter"),
        ])
    };
    enter_trim(&mut a, "+3.5dB").unwrap();
    assert!((gain(&a) - db_to_lin(3.5)).abs() < 1e-5);
    assert_eq!(a.control_descriptors()[0].display, "+3.5 dB");
    assert!(
        (a.control_descriptors()[0].normalized.unwrap() - channel_gain_to_norm(db_to_lin(3.5)))
            .abs()
            < 1e-5
    );

    enter_trim(&mut a, "-3").unwrap();
    assert!((gain(&a) - db_to_lin(-3.0)).abs() < 1e-5);
    enter_trim(&mut a, "0").unwrap();
    assert_eq!(gain(&a), 1.0);
    enter_trim(&mut a, "150%").unwrap();
    assert!((gain(&a) - 1.5).abs() < 1e-5);
    enter_trim(&mut a, "200%").unwrap();
    assert_eq!(gain(&a), MAX_CHANNEL_GAIN);
    assert_eq!(a.control_descriptors()[0].normalized, Some(1.0));
    enter_trim(&mut a, "-inf").unwrap();
    assert_eq!(gain(&a), 0.0);
    assert_eq!(a.control_descriptors()[0].display, "-inf dB");
    assert_eq!(a.control_descriptors()[0].normalized, Some(0.0));

    // Stepping up from -inf inside Detail::Channel Mode::Edit enters at -60 dB cleanly.
    a.press_keys(["e", "l"]).unwrap();
    assert!((gain(&a) - 0.001).abs() < 1e-8);
    a.press_keys(["h", "Esc"]).unwrap();
    assert_eq!(gain(&a), 0.0);

    // Out-of-range inputs are rejected without mutating state.
    for bad in ["+7dB", "6.1", "+7", "205%"] {
        enter_trim(&mut a, bad).unwrap();
        assert!(
            a.value_input_view().and_then(|v| v.error).is_some(),
            "out-of-range trim `{bad}` must show a ValueInput error"
        );
        a.press_keys(["Esc"]).unwrap();
    }
    assert_eq!(gain(&a), 0.0);
}

#[test]
fn unchanged_explicit_value_is_repeatable_without_a_spurious_undo() {
    let mut a = app();
    a.press_keys([
        cadence_app::KeyStep::text("gpndZeros"),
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
    a.press_keys(["l", "@"]).unwrap();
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
    a.press_keys(["u"]).unwrap();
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
fn stop_clears_pending_counts_and_consumed_motion_status_is_current() {
    let mut a = app();
    add_init_lane(&mut a, "One");
    a.press_keys([cadence_app::KeyStep::text("gmgg")]).unwrap();
    let channel = a.selected_channel();
    a.press_keys(["e"]).unwrap();
    for home in [true, false] {
        a.apply(Action::SetParam {
            address: ParamAddress::Channel {
                channel,
                param: ChannelParam::Gain,
            },
            value: 0.1,
        })
        .unwrap();
        a.press_keys(["2", "4"]).unwrap();
        assert_eq!(a.pending_count(), Some(24));
        if home {
            a.press_keys(["Home"]).unwrap();
        } else {
            a.apply(Action::Stop).unwrap();
        }
        assert_eq!(a.pending_count(), None);
        a.press_keys(["k"]).unwrap();
        let cadence_core::mixer::ChannelRef::Channel(id) = channel else {
            panic!()
        };
        let gain = a.project().channel(id).unwrap().strip.gain;
        assert!(
            (cadence_core::dsp::lin_to_db(gain) + 19.0).abs() < 1e-4,
            "Stop must consume the old 24-count"
        );
    }
    a.press_keys(["Esc"]).unwrap();
    harmony(&mut a);
    a.press_keys([cadence_app::KeyStep::text("gg24l")]).unwrap();
    assert_eq!(a.pending_count(), None);
    assert!(a.status().contains("offset 24"));
    assert!(!a.status().starts_with("Count 24"));
}

#[test]
fn new_document_and_cross_document_undo_clear_pending_entry_state() {
    let mut a = app();
    harmony(&mut a);
    let before = a.project().clone();
    a.press_keys(["Enter", "-", "9"]).unwrap();
    a.apply(Action::New {
        title: Some("Fresh".into()),
    })
    .unwrap();
    assert!(!a.is_value_input());
    assert!(!a.is_authoring());
    assert_eq!(a.pending_count(), None);
    assert_eq!(a.mode_name(), "NORMAL");
    a.apply(Action::Undo).unwrap();
    assert_eq!(a.project(), &before);
    a.press_keys([cadence_app::KeyStep::text("ndUnfinished")])
        .unwrap();
    assert!(a.is_authoring());
    a.apply(Action::New { title: None }).unwrap();
    assert!(!a.is_authoring());
    assert_eq!(a.mode_name(), "NORMAL");
    a.apply(Action::Undo).unwrap();
    a.press_keys(["2", "4"]).unwrap();
    a.apply(Action::New { title: None }).unwrap();
    assert_eq!(a.pending_count(), None);
}
