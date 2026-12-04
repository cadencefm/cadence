//! Integration tests for `;` Jam HUD live note play & overdub capture, MIDI Learn
//! (`e -> W -> i`), soft-pickup CC takeover, `MidiPadMode`, MMC transport, and
//! `LiveValue` / `ReleaseLiveValues` / `KeepLiveValues` performance overrides.

use cadence_app::{
    Action, App, HostCommand, KeyEventKind, KeySequence, KeyStep, MidiPadMode, MidiSource,
    MidiTarget, MidiTransportAction, MidiValueMode,
};
use cadence_core::{
    graph::{GroupScope, InPort, MacroSpec, NodeBody, OutPort, ParamId, ParamTarget, WirePayload},
    rack::{EnvModule, FilterModule, VcaModule, VcoModule},
    runtime::MidiMessage,
};
use std::collections::BTreeSet;

fn build_playable_synth_app() -> (
    App,
    cadence_core::graph::NodeId,
    cadence_core::graph::NodeId,
) {
    let mut app = App::new();
    let master = app.project().graph.master_bus_id().unwrap();

    let vco = app
        .apply(Action::CreateNode {
            name: "Jam VCO".into(),
            body: NodeBody::Vco(VcoModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let flt = app
        .apply(Action::CreateNode {
            name: "Jam Filter".into(),
            body: NodeBody::Filter(FilterModule {
                cutoff_hz: 1_200.0,
                resonance: 0.3,
                ..FilterModule::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let env = app
        .apply(Action::CreateNode {
            name: "Jam Env".into(),
            body: NodeBody::Env(EnvModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let vca = app
        .apply(Action::CreateNode {
            name: "Jam VCA".into(),
            body: NodeBody::Vca(VcaModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    for (from, to) in [
        ((vco, OutPort::Out), (flt, InPort::AudioIn)),
        ((flt, OutPort::Out), (vca, InPort::AudioIn)),
        ((env, OutPort::Out), (vca, InPort::Cv)),
        ((vca, OutPort::Out), (master, InPort::AudioIn)),
    ] {
        app.apply(Action::ConnectWire {
            from,
            to,
            payload: WirePayload::signal_default(),
        })
        .unwrap();
    }
    app.apply(Action::WrapGroup {
        name: "Jam Synth".into(),
        scope: GroupScope::poly_default(),
        members: BTreeSet::from([vco, flt, env, vca]),
    })
    .unwrap();
    app.commit_center(vco);
    (app, vco, flt)
}

#[test]
fn jam_hud_live_notes_chord_latch_and_quantized_note_capture() {
    let (mut app, vco, _flt) = build_playable_synth_app();

    // 1. `;` opens Jam HUD (`mode == "JAM"`).
    let open_seq = KeySequence::from_steps([";"]).unwrap();
    app.handle_key_sequence(&open_seq);
    assert!(app.jam().is_open());
    assert_eq!(app.mode_name(), "JAM");

    // 2. Sustained chromatic key press + release emits `LiveNoteOn` + `LiveNoteOff`!
    let press_z = KeySequence::from_steps(vec![KeyStep::Event {
        key: "z".into(),
        kind: KeyEventKind::Press,
    }])
    .unwrap();
    let out_on = app.handle_key_sequence(&press_z);
    assert!(
        out_on
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::LiveNoteOn { .. })),
        "pressing `z` in Jam HUD must emit HostCommand::LiveNoteOn"
    );

    let rel_z = KeySequence::from_steps(vec![KeyStep::Event {
        key: "z".into(),
        kind: KeyEventKind::Release,
    }])
    .unwrap();
    let out_off = app.handle_key_sequence(&rel_z);
    assert!(
        out_off
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::LiveNoteOff { .. })),
        "releasing `z` in Jam HUD must emit HostCommand::LiveNoteOff"
    );

    // 3. Octave shift (`>`) and Chord Latch (`/`) with scale degree `1` emit multi-note chord `LiveNoteOn`s!
    let oct_before = app.jam().octave;
    app.handle_key_sequence(&KeySequence::from_steps([">", "/"]).unwrap());
    assert_eq!(app.jam().octave, oct_before + 1);
    let chord_press = KeySequence::from_steps(vec![
        KeyStep::Event {
            key: "1".into(),
            kind: KeyEventKind::Press,
        },
        KeyStep::Event {
            key: "1".into(),
            kind: KeyEventKind::Release,
        },
    ])
    .unwrap();
    let chord_out = app.handle_key_sequence(&chord_press);
    let note_ons = chord_out
        .commands
        .iter()
        .filter(|c| matches!(c, HostCommand::LiveNoteOn { .. }))
        .count();
    assert!(
        note_ons >= 3,
        "triad Chord Latch on degree `1` must fire >= 3 LiveNoteOn commands"
    );
    app.handle_key_sequence(&KeySequence::from_steps(["/", "/"]).unwrap()); // cycle latch back to Single

    // 4. Arm Record (`t -> r`) + Play (`Space`), press `z` at step 0, advance 2 steps, release `z`
    //    -> auto-spawns and wires a `Notes` node into `Jam Synth` with gate ~2.0!
    app.commit_center(vco);
    app.apply(Action::SetPlay { playing: true }).unwrap();
    app.set_record_armed_from_host(true);

    app.handle_key_sequence(&press_z);
    app.advance("2 steps").unwrap();
    app.handle_key_sequence(&rel_z);

    let captured_notes = app
        .project()
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Notes(ns) if !ns.events.is_empty() => Some(ns),
            _ => None,
        })
        .expect("Jam capture while record_armed must auto-create and populate a Notes node");
    let ev = &captured_notes.events[0];
    assert_eq!(ev.step_index(), 0);
    assert!(
        (ev.gate_steps() - 2.0).abs() < 0.25,
        "expected ~2.0 step gate, got {}",
        ev.gate_steps()
    );
}

#[test]
fn midi_learn_soft_pickup_pad_modes_transport_and_live_value_lifecycle() {
    let (mut app, _vco, flt) = build_playable_synth_app();
    app.config_mut().midi_pickup = true;

    let cutoff_target = ParamTarget::node(flt, ParamId(1));
    app.apply(Action::SetParam {
        target: cutoff_target,
        value: 0.50.into(),
    })
    .unwrap();

    // 1. Arm MIDI Learn via `e -> c -> W -> i` chord on `Jam Filter`, then send CC 74 on ch 0!
    app.commit_center(flt);
    app.handle_key_sequence(&KeySequence::from_steps(["e", "c", "W", "i"]).unwrap());
    assert_eq!(
        app.midi().learning,
        Some(MidiTarget::Param {
            target: cutoff_target
        }),
        "`e -> c -> W -> i` must arm MIDI Learn on Filter Cutoff"
    );

    // Interactive MIDI Learn (`val = 64`) completes binding and tracks immediately.
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 64,
    });
    assert_eq!(
        app.midi().learning,
        None,
        "CC message must complete MIDI Learn"
    );
    assert_eq!(app.midi().bindings.len(), 1);

    // Soft-pickup takeover: bind CC 75 (`Action::BindMidi`, unlatched) to Resonance (`ParamId(2)` at `0.50`)!
    let res_target = ParamTarget::node(flt, ParamId(2));
    app.apply(Action::SetParam {
        target: res_target,
        value: 0.50.into(),
    })
    .unwrap();
    app.apply(Action::BindMidi {
        source: MidiSource::Cc {
            channel: Some(0),
            cc: 75,
        },
        mode: MidiValueMode::Absolute,
        target: MidiTarget::Param { target: res_target },
    })
    .unwrap();

    // Send CC 75 below `0.50` (`val = 16` -> `0.126`, then `val = 30` -> `0.236`): soft-pickup holds `0.50`!
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 75,
        value: 16,
    });
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 75,
        value: 30,
    });
    let held = app.read_param_norm(res_target).unwrap();
    assert!(
        (held - 0.50).abs() < 0.02,
        "soft-pickup must prevent parameter jump before crossing 0.50 (got {held:.3})"
    );

    // Cross through `0.50` (`val = 96` -> `~0.756` norm): pickup catches and updates Resonance!
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 75,
        value: 96,
    });
    let picked_up = app.read_param_norm(res_target).unwrap();
    assert!(
        (picked_up - (96.0 / 127.0)).abs() < 0.02,
        "crossing target value must unlock soft-pickup and track CC (got {picked_up:.3})"
    );

    // 2. Bind MIDI transport Play/Pause + `MidiPadMode::Sections` + MMC Play/Stop + LED feedback.
    app.apply(Action::BindMidi {
        source: MidiSource::Cc {
            channel: Some(0),
            cc: 115,
        },
        mode: MidiValueMode::Absolute,
        target: MidiTarget::Transport {
            action: MidiTransportAction::PlayPause,
        },
    })
    .unwrap();
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 115,
        value: 127,
    });
    assert!(
        app.transport().playing,
        "mapped CC 115 must toggle transport Play"
    );

    app.handle_midi(MidiMessage::Mmc { command: 0x01 }); // Stop
    assert!(!app.transport().playing, "MMC Stop must stop transport");
    app.handle_midi(MidiMessage::Mmc { command: 0x02 }); // Play
    assert!(app.transport().playing, "MMC Play must start transport");

    // Pad mode `Sections` cues section 0 on pad MIDI 36 (`channel 9` drum pads).
    app.config_mut().midi_pad_mode = MidiPadMode::Sections;
    app.handle_midi(MidiMessage::NoteOn {
        channel: 9,
        note: 36,
        velocity: 100,
    });
    assert_eq!(
        app.transport().cued_section.map(|(s, _)| s),
        Some(app.project().start_section)
    );

    let feedback = app.poll_midi_feedback();
    assert!(
        !feedback.is_empty(),
        "poll_midi_feedback must emit delta controller LED/CC updates"
    );

    // 3. `LiveValue` -> `ReleaseLiveValues` vs `KeepLiveValues` on a `Macro` node!
    let mac = app
        .apply(Action::CreateNode {
            name: "Perf Macro".into(),
            body: NodeBody::Macro(MacroSpec {
                value: 0.25,
                bipolar: false,
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let mac_target = ParamTarget::node(mac, ParamId(0));

    app.apply(Action::LiveValue {
        target: mac_target,
        norm: 0.85,
    })
    .unwrap();
    assert_eq!(app.live_values().get(&mac_target).copied(), Some(0.85));
    assert!((app.read_param_norm(mac_target).unwrap() - 0.25).abs() < 1e-5);

    app.apply(Action::ReleaseLiveValues).unwrap();
    assert!(app.live_values().is_empty());
    assert!((app.read_param_norm(mac_target).unwrap() - 0.25).abs() < 1e-5);

    app.apply(Action::LiveValue {
        target: mac_target,
        norm: 0.90,
    })
    .unwrap();
    app.apply(Action::KeepLiveValues).unwrap();
    assert!(app.live_values().is_empty());
    assert!(
        (app.read_param_norm(mac_target).unwrap() - 0.90).abs() < 1e-4,
        "KeepLiveValues must commit live performance overrides into base graph parameters"
    );
}
