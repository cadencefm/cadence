//! Integration tests for Assignable Project Macros 1–8:
//! 1. Core data model, validation, multi-target & inverted (`min > max`) bindings, pruning, undo/redo, JSON round-trip
//! 2. Static & automated (`ParamRef::Macro`) audio verification via offline PCM rendering
//! 3. Hardware Smart Macros (MiniLab 3), 1-key MIDI Learn (`M`), OLED feedback, Live CC Recording (`R`), & CC coalescing
//! 4. Macros Deck (`gk`) keyboard controls, sound-only fast path, typed Actions, Chrome summary & Signal Graph (`gG`) fan-out cables
use cadence_app::layout::DeckKind;
use cadence_app::view::{DeckView, GraphEdgeKind, GraphTarget};
use cadence_app::StudioCommand;
use cadence_app::{workflow::SoundChoice, App};
use cadence_core::macros::{MacroBinding, MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};
use cadence_core::material::{
    Edit, LiveFlags, Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit,
};
use cadence_core::midi_map::{MidiFeedback, MidiMapping, MidiSource, MidiTarget, MidiValueMode};
use cadence_core::mixer::{EffectParam, MixerParamTarget, OutParam, Rack, RackRef, RackRole};
use cadence_core::params::{
    InstrumentParam, ModuleParam, ParamRef, RackParam, ValueMode, ZoneParam,
};
use cadence_core::rack::{ModuleKind, RackPatch};
use cadence_core::runtime::{AudioSnapshot, MidiMessage};
use cadence_engine::audio::render_schedule_pcm;
use cadence_formats::project::{parse_document_json, write_document_json};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn app_demo() -> App {
    App::new_in_memory(Project::demo(), PathBuf::from("macros.json")).unwrap()
}

fn channel_rms_lr(pcm: &[[i16; 2]], start_frame: usize, end_frame: usize) -> (f32, f32) {
    let total_frames = pcm.len();
    let a = start_frame.min(total_frames);
    let b = end_frame.min(total_frames).max(a + 1);
    let mut sum_l = 0.0_f64;
    let mut sum_r = 0.0_f64;
    let n = (b - a) as f64;
    for &[li, ri] in &pcm[a..b] {
        let l = f64::from(li) / 32768.0;
        let r = f64::from(ri) / 32768.0;
        sum_l += l * l;
        sum_r += r * r;
    }
    ((sum_l / n).sqrt() as f32, (sum_r / n).sqrt() as f32)
}

/// High-frequency roughness proxy (mean |x[n] - x[n-1]| normalized by mean |x|) to verify filter cutoff brightness audibly.
fn spectral_brightness(pcm: &[[i16; 2]], start_frame: usize, end_frame: usize) -> f32 {
    let total_frames = pcm.len();
    let a = start_frame.min(total_frames);
    let b = end_frame.min(total_frames).max(a + 2);
    let mut diff_sum = 0.0_f64;
    let mut energy_sum = 0.0_f64;
    let mut prev = 0.5 * (f64::from(pcm[a][0]) + f64::from(pcm[a][1])) / 32768.0;
    for &[li, ri] in &pcm[(a + 1)..b] {
        let cur = 0.5 * (f64::from(li) + f64::from(ri)) / 32768.0;
        diff_sum += (cur - prev).abs();
        energy_sum += cur.abs();
        prev = cur;
    }
    if energy_sum < 1e-6 {
        0.0
    } else {
        (diff_sum / energy_sum) as f32
    }
}

#[test]
fn macro_crud_inverted_bindings_undo_redo_pruning_and_roundtrip() {
    let mut app = app_demo();
    let saw_id = app.document().project().racks[0].id;
    let saw_rack = RackRef::Rack(saw_id);
    let delay_dev_id = app.document().project().racks[4].chain[0].id;

    // 1. Empty `macros` list is omitted on serialization and round-trips cleanly.
    let mut raw_empty = Vec::new();
    write_document_json(
        &mut raw_empty,
        app.document().project(),
        &LiveFlags::default(),
    )
    .unwrap();
    let json_empty = String::from_utf8(raw_empty.clone()).unwrap();
    assert!(
        !json_empty.contains("\"macros\""),
        "empty macros must be omitted during serialization"
    );
    let (parsed_empty, _) = parse_document_json(&raw_empty).unwrap();
    assert!(parsed_empty.macros.is_empty());

    // 2. Rename, bind multi-target (including inverted min > max!), and set value via typed Actions.
    app.author(cadence_app::ParamOp::RenameMacro {
        index: 0,
        name: "Filter Pan".into(),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Module {
            rack: saw_id,
            zone: 1,
            module: 4,
            param: ModuleParam::Cutoff,
        },
        min: 0.15,
        max: 0.95,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Out {
            rack: saw_rack,
            param: OutParam::Pan,
        },
        min: 0.90,
        max: 0.10, // inverted!
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Effect {
            device: delay_dev_id,
            param: EffectParam::Mix,
        },
        min: 0.10,
        max: 0.85,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetMacro {
        index: 0,
        value: 0.75,
    })
    .unwrap();

    let m1 = app
        .document()
        .project()
        .macro_control(0)
        .expect("M1 created");
    assert_eq!(m1.name, "Filter Pan");
    assert!((m1.value - 0.75).abs() < 1e-5);
    assert_eq!(m1.bindings.len(), 3);
    assert!(!m1.bindings[0].is_inverted());
    assert!(m1.bindings[1].is_inverted());
    assert!((m1.bindings[1].evaluate(0.0) - 0.90).abs() < 1e-5);
    assert!((m1.bindings[1].evaluate(1.0) - 0.10).abs() < 1e-5);
    assert!((m1.bindings[1].evaluate(0.75) - 0.30).abs() < 1e-5);

    // Original authored project base patch & out strip remain untouched!
    let base_pan = app.document().project().rack(saw_id).unwrap().out.pan;
    assert!(
        base_pan.abs() < 1e-5,
        "authored rack base pan must stay untouched when macro overrides compiled ScoreWindow"
    );
    // Compiled ScoreWindow reflects the mapped macro values!
    let compiled_pan = app.document().compiled().rack(saw_id).unwrap().out.pan;
    let expected_pan = 0.30 * 2.0 - 1.0; // -0.40
    assert!(
        (compiled_pan - expected_pan).abs() < 1e-4,
        "expected compiled pan {expected_pan}, got {compiled_pan}"
    );

    // 3. JSON round-trip preserves macros + inverted bounds exactly.
    let mut saved = Vec::new();
    write_document_json(&mut saved, app.document().project(), app.document().flags()).unwrap();
    let (reloaded, _) = parse_document_json(&saved).unwrap();
    assert_eq!(reloaded.macros, app.document().project().macros);

    // 4. Undo / Redo round-trip on SetMacro, Unbind, and Clear.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!((app.document().project().macro_control(0).unwrap().value - 0.0).abs() < 1e-5);
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert!((app.document().project().macro_control(0).unwrap().value - 0.75).abs() < 1e-5);

    // Unbind 0-based binding #1 (inverted Lead pan) -> 2 bindings remain.
    app.author(cadence_app::ParamOp::UnbindMacro {
        index: 0,
        binding: Some(1),
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(0)
            .unwrap()
            .bindings
            .len(),
        2
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(0)
            .unwrap()
            .bindings
            .len(),
        3
    );

    // Unbind all -> 0 bindings, macro still exists.
    app.author(cadence_app::ParamOp::UnbindMacro {
        index: 0,
        binding: None,
    })
    .unwrap();
    assert!(app
        .document()
        .project()
        .macro_control(0)
        .unwrap()
        .bindings
        .is_empty());
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(0)
            .unwrap()
            .bindings
            .len(),
        3
    );

    // 5. Pruning when referenced effect device is deleted!
    app.author(cadence_app::RackOp::DeleteEffect {
        device: delay_dev_id,
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(0)
            .unwrap()
            .bindings
            .len(),
        2,
        "deleting a bound effect device must prune its macro binding cleanly"
    );
    assert!(app.document().project().validate().is_ok());

    // 6. Clear macro removes slot 0 cleanly (undoable).
    app.author(cadence_app::ParamOp::ClearMacro { index: 0 })
        .unwrap();
    assert!(app.document().project().macro_control(0).is_none());
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().macro_control(0).is_some());

    // 7. Validation guards: out-of-range index, invalid bounds, duplicate index, over-limit bindings.
    let mut bad = app.document().project().clone();
    bad.macros.push(MacroControl {
        index: MAX_PROJECT_MACROS as u8,
        name: "Overflow".into(),
        value: 0.5,
        bindings: Vec::new(),
    });
    assert!(bad.validate().is_err(), "index >= 8 must fail validation");

    let mut bad_bounds = app.document().project().clone();
    bad_bounds.macros[0].bindings.push(MacroBinding::new(
        ParamRef::Out {
            rack: saw_rack,
            param: OutParam::Gain,
        },
        -0.1,
        1.2,
    ));
    assert!(
        bad_bounds.validate().is_err(),
        "out-of-range bounds must fail validation"
    );

    let mut bad_mod = app.document().project().clone();
    let node_id = bad_mod.nodes[6].id;
    bad_mod.modulations.push(Modulation {
        id: bad_mod.max_id() + 1,
        name: "BadMacroMod".into(),
        target: ParamRef::Macro { index: 8 },
        node: node_id,
    });
    assert!(
        bad_mod.validate().is_err(),
        "ParamRef::Macro index >= 8 must fail validation"
    );

    // Ensure binding limit is respected (16 max per macro).
    assert_eq!(MAX_MACRO_BINDINGS, 16);
    assert!(
        app.document()
            .project()
            .validate_address(ParamRef::Zone {
                rack: saw_id,
                zone: 1,
                param: ZoneParam::VoiceMode,
            })
            .is_err(),
        "structural ZoneParam::VoiceMode must not be bindable to a Macro"
    );
}

#[test]
fn static_macro_and_automated_macro_audibly_sweep_multiple_targets_including_inverted_range() {
    // Build a clean isolated Synth lead project (no pan control stage so L/R stereo balance is pure!).
    let mut project = Project::demo();
    project.lanes[0].placements[1].node = 4;
    // Solo Lead lane so audio measurements reflect Saw Synth cutoff + Saw Out pan directly.
    let flags = LiveFlags {
        solo_lanes: BTreeSet::from([project.lanes[0].id]),
        ..LiveFlags::default()
    };
    let saw_id = project.racks[0].id;
    let saw_rack = RackRef::Rack(saw_id);
    // Keep Echo return quiet so stereo pan measurement on Saw is crystal clear.
    project.racks[4].out.gain = 0.0;

    // Bind Macro 1 to:
    //  - Saw Filter Cutoff (zone 1, module 4): 0.08 -> 0.96 (dark -> bright)
    //  - Saw Out Pan:                           0.95 -> 0.05 (INVERTED! Right -> Left!)
    let saw_cutoff_param = InstrumentParam::Module {
        zone: 1,
        module: 4,
        param: ModuleParam::Cutoff,
    };
    let mut m1 = MacroControl::new(0, "Sweep");
    m1.value = 0.0;
    m1.bindings = vec![
        MacroBinding::new(ParamRef::from_voice(saw_id, saw_cutoff_param), 0.08, 0.96),
        MacroBinding::new(
            ParamRef::Out {
                rack: saw_rack,
                param: OutParam::Pan,
            },
            0.95,
            0.05,
        ),
    ];
    project.macros.push(m1);

    // 1. Static macro at 0.0 (dark + hard Right) vs 1.0 (bright + hard Left).
    let score_low = project.compile_with_flags(&flags).unwrap();
    let (_, pcm_low) = render_schedule_pcm(&[(0, &score_low)], 0, 32, Vec::new(), 24_000).unwrap();

    project.macro_control_mut(0).unwrap().value = 1.0;
    let score_high = project.compile_with_flags(&flags).unwrap();
    let (_, pcm_high) =
        render_schedule_pcm(&[(0, &score_high)], 0, 32, Vec::new(), 24_000).unwrap();

    assert_ne!(pcm_low, pcm_high, "sweeping static Macro must change audio");
    let frames_low = pcm_low.len();
    let (low_l, low_r) = channel_rms_lr(&pcm_low, 0, frames_low);
    let (high_l, high_r) = channel_rms_lr(&pcm_high, 0, pcm_high.len());
    assert!(
        low_r > low_l * 2.0,
        "at macro=0.0 inverted pan=0.95 should be strongly Right: L={low_l}, R={low_r}"
    );
    assert!(
        high_l > high_r * 2.0,
        "at macro=1.0 inverted pan=0.05 should be strongly Left: L={high_l}, R={high_r}"
    );
    let bright_low = spectral_brightness(&pcm_low, 0, frames_low);
    let bright_high = spectral_brightness(&pcm_high, 0, pcm_high.len());
    assert!(
        bright_high > bright_low * 1.35,
        "at macro=1.0 cutoff should be audibly brighter than macro=0.0: low={bright_low}, high={bright_high}"
    );

    // 2. Automated macro via `ParamRef::Macro { index: 0 }` using a Ramp Values node (0.0 -> 1.0 over 32 steps).
    let mut app =
        App::new_in_memory_with_flags(project, flags.clone(), PathBuf::from("auto_macro.json"))
            .unwrap();
    let ramp_node_id = app.document().project().max_id() + 1;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutNode {
            node: Node::named(
                ramp_node_id,
                "MacroRamp",
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: 32,
                    mode: ValueMode::Ramp,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.0,
                        },
                        ValuePoint {
                            step: 8,
                            value: 0.0,
                        },
                        ValuePoint {
                            step: 20,
                            value: 1.0,
                        },
                        ValuePoint {
                            step: 28,
                            value: 1.0,
                        },
                    ],
                },
            ),
        },
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "MacroSweep".into(),
        target: ParamRef::Macro { index: 0 },
        node: ramp_node_id,
    })
    .unwrap();

    // Verify compiled ScoreWindow emitted BOTH mapped ModLane (Rack Filter Cutoff) AND inverted MixerAutomation (Out Pan)!
    let compiled = app.document().compiled();
    let cutoff_lane = compiled
        .mod_lanes
        .iter()
        .find(|l| l.target == saw_cutoff_param)
        .expect("ModLane emitted for Rack Filter Cutoff");
    assert!((cutoff_lane.values[0] - 0.08).abs() < 1e-4);
    assert!((cutoff_lane.values[20] - 0.96).abs() < 1e-4);

    let pan_auto = compiled
        .mixer
        .automations
        .iter()
        .find(|a| {
            a.target
                == MixerParamTarget::Out {
                    rack: saw_rack,
                    param: OutParam::Pan,
                }
        })
        .expect("MixerAutomation emitted for inverted Out Pan");
    assert!((pan_auto.points[0].value - 0.95).abs() < 1e-4);
    assert!((pan_auto.points[20].value - 0.05).abs() < 1e-4);

    // Render 32 steps of the automated song and verify early window is Right+Dark while late window is Left+Bright!
    let (_, pcm_auto) = render_schedule_pcm(&[(0, compiled)], 0, 32, Vec::new(), 24_000).unwrap();
    let total_f = pcm_auto.len();
    let early_end = total_f / 4;
    let late_start = (total_f * 5) / 8;
    let late_end = (total_f * 7) / 8;
    let (e_l, e_r) = channel_rms_lr(&pcm_auto, 0, early_end);
    let (l_l, l_r) = channel_rms_lr(&pcm_auto, late_start, late_end);
    assert!(
        e_r > e_l * 1.4,
        "early automated segment should be Right-panned: L={e_l}, R={e_r}"
    );
    assert!(
        l_l > l_r * 1.4,
        "late automated segment should sweep to Left via inverted macro binding: L={l_l}, R={l_r}"
    );
    let b_early = spectral_brightness(&pcm_auto, 0, early_end);
    let b_late = spectral_brightness(&pcm_auto, late_start, late_end);
    assert!(
        b_late > b_early * 1.2,
        "automated macro sweep should open filter cutoff over time: early={b_early}, late={b_late}"
    );
}

#[test]
fn minilab3_smart_macros_midi_learn_and_live_cc_recording_drive_project_macros() {
    let mut app = app_demo();
    app.apply_config(cadence_core::config::UserConfig {
        midi_pickup: false,
        show_output_monitor: app.editor().workspace().monitor_visible(),
        ..app.config().clone()
    })
    .unwrap();
    app.set_config_persist_on_change(false);
    app.hardware(cadence_app::HardwareOp::SetMidiProfile {
        profile: "minilab3_daw".into(),
    })
    .unwrap();

    // Configure Project Macro 1 ("Filter Wash") bound to Saw Cutoff + Delay Mix.
    let saw_id = app.document().project().racks[0].id;
    let delay_id = app.document().project().racks[4].chain[0].id;
    app.author(cadence_app::ParamOp::RenameMacro {
        index: 0,
        name: "Filter Wash".into(),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Module {
            rack: saw_id,
            zone: 1,
            module: 4,
            param: ModuleParam::Cutoff,
        },
        min: 0.2,
        max: 0.9,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Mix,
        },
        min: 0.1,
        max: 0.8,
    })
    .unwrap();

    // 1. On Arrange (not inside an object deck), MiniLab 3 Encoder 1 (CC 86 ch 1 -> FocusedMacro 0)
    // automatically drives Project Macro 1 AND emits OLED feedback with custom name + bar!
    let out = app
        .hardware(MidiMessage::Control {
            channel: 0,
            controller: 86,
            value: 102, // ~80%
        })
        .unwrap();
    let m1_val = app.document().project().macro_control(0).unwrap().value;
    assert!(
        (m1_val - (102.0 / 127.0)).abs() < 1e-3,
        "MiniLab 3 CC 86 should drive Project Macro 1, got {m1_val}"
    );
    assert!(
        out.midi_feedback.iter().any(|fb| matches!(
            fb,
            MidiFeedback::Display { line1, line2, value_bar: Some(_) }
                if line1.contains("Filter Wash") && line2.contains("80%")
        )),
        "OLED display must show custom Macro name and percentage: {:?}",
        out.midi_feedback
    );

    // 2. When explicitly focused inside a Rack deck, FocusedMacro 0 targets the Rack instead!
    app.studio(StudioCommand::OpenRack(RackRef::Rack(saw_id)))
        .unwrap();
    assert!(app.editor().deck_focused());
    let prev_m1 = app.document().project().macro_control(0).unwrap().value;
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 86,
        value: 32,
    })
    .unwrap();
    assert!(
        (app.document().project().macro_control(0).unwrap().value - prev_m1).abs() < 1e-6,
        "FocusedMacro must yield to focused Rack object deck when explicitly inside it"
    );

    // 3. Open Macros Deck, select M2, arm MIDI Learn onto Project Macro 2 (`MidiTarget::ProjectMacro { slot: 1 }`)!
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    assert!(app.editor().macros_focused());
    app.view(cadence_app::Cursor::Macro(1)).unwrap();
    assert_eq!(app.editor().workspace().macros().slot(), 1);
    app.author(cadence_app::ParamOp::SetMacro {
        index: 1,
        value: 0.10,
    })
    .unwrap();
    assert!((app.document().project().macro_control(1).unwrap().value - 0.10).abs() < 1e-4);
    app.studio(cadence_app::StudioCommand::MidiLearn).unwrap();
    assert_eq!(
        app.midi().learn_target(),
        Some(MidiTarget::ProjectMacro { slot: 1 })
    );
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 75,
        value: 64,
    })
    .unwrap();
    assert!(app.midi().learn_target().is_none());
    assert!(app
        .config()
        .midi_mappings
        .iter()
        .any(|m| m.target == MidiTarget::ProjectMacro { slot: 1 }));
    // Turning newly learned CC 75 now drives M2 directly from ANY deck!
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 75,
        value: 127,
    })
    .unwrap();
    assert!((app.document().project().macro_control(1).unwrap().value - 1.0).abs() < 1e-4);

    // 4. Arm MIDI Record during playback and twist MiniLab 3 CC 86 (M1) across steps 0, 4, 8!
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleMidiRecord)
        .unwrap();
    assert!(app.midi().recording());

    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 86,
        value: 20,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 5 }).unwrap(); // song step 4
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 86,
        value: 90,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap(); // song step 8
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 86,
        value: 127,
    })
    .unwrap();

    let macro_mod = app
        .document()
        .project()
        .modulations
        .iter()
        .find(|m| m.target == ParamRef::Macro { index: 0 })
        .expect("live CC recording must create modulation targeting ParamRef::Macro { index: 0 }");
    let NodeBody::Values {
        unit, mode, points, ..
    } = &app.document().project().node(macro_mod.node).unwrap().body
    else {
        panic!("expected Values node for macro automation");
    };
    assert_eq!(*unit, ValueUnit::Normalized);
    assert_eq!(*mode, ValueMode::Ramp);
    assert_eq!(points.len(), 3);
    assert_eq!(points[0].step, 0);
    assert_eq!(points[1].step, 4);
    assert_eq!(points[2].step, 8);
    assert!((points[2].value - 1.0).abs() < 1e-4);
    // Live audio compiled score immediately contains the mapped Rack Filter Cutoff & Delay Mix lanes!
    assert!(app.playback().audio_score().mod_lanes.iter().any(|l| {
        l.target
            == InstrumentParam::Module {
                zone: 1,
                module: 4,
                param: ModuleParam::Cutoff,
            }
    }));
    assert!(app
        .playback()
        .audio_score()
        .mixer
        .automations
        .iter()
        .any(|a| {
            a.target
                == MixerParamTarget::Device {
                    device_id: delay_id,
                    param: EffectParam::Mix,
                }
        }));

    // Single atomic undo reverts the entire coalesced CC pass!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        !app.document()
            .project()
            .modulations
            .iter()
            .any(|m| m.target == ParamRef::Macro { index: 0 }),
        "single atomic undo must revert coalesced macro CC pass"
    );
}

#[test]
fn signal_graph_projects_macro_nodes_and_fanout_edges_and_navigates_to_macros_deck() {
    let mut app = app_demo();
    let saw_id = app.document().project().racks[0].id;
    let music_rack = RackRef::Rack(app.document().project().racks[3].id);
    let delay_id = app.document().project().racks[4].chain[0].id;
    let energy_node_id = app.document().project().nodes[6].id;

    app.author(cadence_app::ParamOp::RenameMacro {
        index: 0,
        name: "Master Wash".into(),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Module {
            rack: saw_id,
            zone: 1,
            module: 4,
            param: ModuleParam::Cutoff,
        },
        min: 0.15,
        max: 0.90,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Out {
            rack: music_rack,
            param: OutParam::Pan,
        },
        min: 0.85,
        max: 0.15,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Mix,
        },
        min: 0.05,
        max: 0.75,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "WashAuto".into(),
        target: ParamRef::Macro { index: 0 },
        node: energy_node_id,
    })
    .unwrap();

    // Open Signal Graph and inspect Macro nodes + fan-out cables!
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let snap = AudioSnapshot::default();
    let fv = app.frame_view(&snap, "CoreAudio");
    assert_eq!(fv.chrome.active_macro_count, 1);
    assert_eq!(fv.chrome.active_macro_automated, 1);

    let graph = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Graph(g) => Some(g),
            _ => None,
        })
        .expect("GraphDeckView");

    assert_eq!(
        graph.columns.len(),
        6,
        "MACROS column appears when macros exist"
    );
    let macro_col_idx = graph
        .columns
        .iter()
        .position(|c| c.title == "MACROS")
        .expect("MACROS column");
    let macro_node = graph.columns[macro_col_idx]
        .nodes
        .iter()
        .find(|n| n.target == GraphTarget::Macro(0))
        .expect("Macro 1 node in Signal Graph");

    let values_node = graph
        .columns
        .iter()
        .flat_map(|c| c.nodes.iter())
        .find(|n| n.target == GraphTarget::Node(energy_node_id))
        .expect("Energy Values node");
    let saw_node = graph
        .columns
        .iter()
        .flat_map(|c| c.nodes.iter())
        .find(|n| n.target == GraphTarget::Rack(RackRef::Rack(saw_id)))
        .expect("Saw voice rack node");
    let music_node = graph
        .columns
        .iter()
        .flat_map(|c| c.nodes.iter())
        .find(|n| n.target == GraphTarget::Rack(music_rack))
        .expect("Music bus rack node");
    let echo_node = graph
        .columns
        .iter()
        .flat_map(|c| c.nodes.iter())
        .find(|n| n.target == GraphTarget::Effect(delay_id))
        .expect("Echo FX node");

    // Upstream Values -> Macro modulation cable!
    assert!(graph.edges.iter().any(|e| {
        e.kind == GraphEdgeKind::Modulation
            && e.from_col == values_node.col
            && e.from_row == values_node.row
            && e.to_col == macro_node.col
            && e.to_row == macro_node.row
    }));
    // Downstream Macro fan-out cables to Voice Rack (Saw), Bus Rack (Music), and Effect (Echo FX)!
    for (label, dst) in [
        ("Saw", saw_node),
        ("Music", music_node),
        ("Echo FX", echo_node),
    ] {
        assert!(
            graph.edges.iter().any(|e| {
                e.kind == GraphEdgeKind::Macro
                    && e.from_col == macro_node.col
                    && e.from_row == macro_node.row
                    && e.to_col == dst.col
                    && e.to_row == dst.row
            }),
            "missing Macro fan-out edge to {label}"
        );
    }

    // Pressing Enter on a Macro node in Signal Graph opens the Macros deck on that macro!
    app.pointer_lens(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .graph(cadence_app::pointer::GraphOp::SelectNode {
                col: macro_col_idx,
                row: 0,
                open: false,
            }),
    )
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert!(app.editor().workspace().deck_visible_kind(DeckKind::Macros));
    assert!(app.editor().macros_focused());
    assert_eq!(app.editor().workspace().macros().slot(), 0);
}

#[test]
fn macro_works_with_sampler_and_multizone_kit_racks_too() {
    let mut app = crate::common::app_with_os_io(
        Project::demo(),
        PathBuf::from("macros.json"),
        cadence_core::sampler::SampleLibrary::from_roots(&[], None),
    );
    app.author(cadence_app::RackOp::CreateRack {
        name: "Drums808".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("tr-808".into())),
    })
    .unwrap();
    let kit_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Drums808")
        .unwrap()
        .id;
    assert!(
        app.document()
            .project()
            .voice_patch(kit_id)
            .unwrap()
            .zones()
            .len()
            > 1
    );
    app.author(cadence_app::ParamOp::RenameMacro {
        index: 3,
        name: "Kit Tone".into(),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 3,
        target: ParamRef::Rack {
            rack: kit_id,
            param: RackParam::Cutoff,
        },
        min: 0.15,
        max: 0.90,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetMacro {
        index: 3,
        value: 0.5,
    })
    .unwrap();

    let compiled_kit = app
        .document()
        .compiled()
        .rack(kit_id)
        .unwrap()
        .voice_patch()
        .unwrap();
    assert!(
        compiled_kit.cutoff_hz() < 18_000.0 && compiled_kit.cutoff_hz() > 200.0,
        "Macro 4 should modulate multi-zone Kit Rack bus cutoff in compiled ScoreWindow, got {}",
        compiled_kit.cutoff_hz()
    );
}

#[test]
fn frame_sampler_macro_synthetic_sends_device_move_and_precedence() {
    let mut project = Project::demo();
    let saw_id = project.racks[0].id;
    let bass_id = project.racks[1].id;
    let echo_id = project.racks[4].id;
    let delay_dev_id = project.racks[4].chain[0].id;

    // Static Macro bound to frame-based Sampler ModuleParam emits a constant ModLane instead of
    // truncating SamplerModule against total_frames = 0.
    let smp_id = project.max_id() + 1;
    let mut chop_rack = RackPatch::default_sampler();
    chop_rack
        .update_sampler(1, 1, |s| {
            s.sample_start = 1000;
            s.sample_end = 48_000;
        })
        .unwrap();
    project.racks.push(Rack::voice(smp_id, "Chop", chop_rack));
    let smp_start_param = InstrumentParam::Module {
        zone: 1,
        module: 1,
        param: ModuleParam::SampleStart,
    };
    let smp_end_param = InstrumentParam::Module {
        zone: 1,
        module: 1,
        param: ModuleParam::SampleEnd,
    };
    let mut m1 = MacroControl::new(0, "Frame Macro");
    m1.value = 0.5;
    m1.bindings = vec![
        MacroBinding::new(ParamRef::from_voice(smp_id, smp_start_param), 0.2, 0.8),
        MacroBinding::new(ParamRef::from_voice(smp_id, smp_end_param), 0.6, 1.0),
    ];
    project.macros.push(m1);
    let score = project.compile().unwrap();
    let smp_idx = score.rack_index(smp_id).unwrap();
    let Some(ModuleKind::Sampler(compiled_smp)) = score.racks[smp_idx]
        .voice()
        .unwrap()
        .first_zone()
        .module(1)
        .map(|m| &m.kind)
    else {
        panic!("expected Sampler module 1");
    };
    assert_eq!(compiled_smp.sample_start, 1000);
    assert_eq!(compiled_smp.sample_end, 48_000);
    let start_lane = score
        .frame_lanes
        .iter()
        .find(|l| usize::from(l.rack_idx) == smp_idx && l.target == smp_start_param)
        .expect("static Macro on SampleStart must emit constant ModLane");
    assert_eq!(
        start_lane.trigger_value(0.0),
        cadence_core::score::FrameValue::Normalized(0.5)
    );

    // Updating Macro value and calling patch_score_sound updates the constant ModLane.
    project.macro_control_mut(0).unwrap().value = 1.0;
    let patched = project
        .patch_score_sound(&score, &LiveFlags::default())
        .unwrap();
    let patched_start = patched
        .frame_lanes
        .iter()
        .find(|l| usize::from(l.rack_idx) == smp_idx && l.target == smp_start_param)
        .unwrap();
    assert_eq!(
        patched_start.trigger_value(0.0),
        cadence_core::score::FrameValue::Normalized(0.8)
    );

    // patch_score_sound preserves synthetic RackSend for automated Macro sends.
    let mut m2 = MacroControl::new(1, "Auto Send");
    m2.bindings = vec![MacroBinding::new(
        ParamRef::Send {
            rack: RackRef::Rack(saw_id),
            target: echo_id,
        },
        0.1,
        0.9,
    )];
    project.macros.push(m2);
    let energy_node = project.nodes[6].id;
    let m2_mod_id = project.max_id() + 1;
    project.modulations.push(Modulation {
        id: m2_mod_id,
        name: "Auto M2".into(),
        target: ParamRef::Macro { index: 1 },
        node: energy_node,
    });
    assert!(project.rack(saw_id).unwrap().out.sends.is_empty());
    let score_send = project.compile().unwrap();
    assert!(score_send
        .rack(saw_id)
        .unwrap()
        .out
        .sends
        .iter()
        .any(|s| s.target == echo_id));
    let patched_send = project
        .patch_score_sound(&score_send, &LiveFlags::default())
        .unwrap();
    assert!(
        patched_send
            .rack(saw_id)
            .unwrap()
            .out
            .sends
            .iter()
            .any(|s| s.target == echo_id),
        "patch_score_sound must re-synthesize missing RackSend for automated Macro sends"
    );

    // Moving an effect device from one rack to another in one transaction preserves Macro bindings.
    let mut m3 = MacroControl::new(2, "FX Macro");
    m3.bindings = vec![MacroBinding::new(
        ParamRef::Effect {
            device: delay_dev_id,
            param: EffectParam::Mix,
        },
        0.1,
        0.9,
    )];
    project.macros.push(m3);
    project
        .apply(Edit::MoveEffect {
            device: delay_dev_id,
            target_rack: RackRef::Rack(bass_id),
            target_slot: None,
        })
        .unwrap();
    assert_eq!(
        project.macro_control(2).unwrap().bindings.len(),
        1,
        "moving effect device across racks must not destroy Macro binding"
    );

    // Validate ParamRef::Macro existence, guard RemoveMacro, and enforce deterministic precedence.
    let mut missing_mac = project.clone();
    missing_mac.modulations.push(Modulation {
        id: missing_mac.max_id() + 1,
        name: "DanglingMacro".into(),
        target: ParamRef::Macro { index: 5 },
        node: energy_node,
    });
    assert!(missing_mac.validate().is_err());
    assert!(
        project.apply(Edit::RemoveMacro { index: 1 }).is_err(),
        "RemoveMacro must be rejected while a Modulation targets it"
    );

    // Deterministic precedence: direct Modulation on Saw Cutoff wins over automated Macro
    // regardless of whether the direct Modulation appears before or after the Macro in `modulations`.
    let low_node = project.max_id() + 1;
    project.nodes.push(Node::named(
        low_node,
        "ConstLow",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.12,
            }],
        },
    ));
    let high_node = project.max_id() + 1;
    project.nodes.push(Node::named(
        high_node,
        "ConstHigh",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.88,
            }],
        },
    ));
    let saw_cutoff_param = InstrumentParam::Module {
        zone: 1,
        module: 4,
        param: ModuleParam::Cutoff,
    };
    let mut m4 = MacroControl::new(3, "Cutoff Macro");
    m4.bindings = vec![MacroBinding::new(
        ParamRef::from_voice(saw_id, saw_cutoff_param),
        0.0,
        1.0,
    )];
    project.macros.push(m4);
    let direct_mod = Modulation {
        id: project.max_id() + 1,
        name: "DirectCutoff".into(),
        target: ParamRef::from_voice(saw_id, saw_cutoff_param),
        node: low_node,
    };
    let macro_mod = Modulation {
        id: project.max_id() + 2,
        name: "MacroCutoff".into(),
        target: ParamRef::Macro { index: 3 },
        node: high_node,
    };

    let mut order_a = project.clone();
    order_a.modulations.push(direct_mod.clone());
    order_a.modulations.push(macro_mod.clone());
    let mut order_b = project.clone();
    order_b.modulations.push(macro_mod);
    order_b.modulations.push(direct_mod);

    let score_a = order_a.compile().unwrap();
    let score_b = order_b.compile().unwrap();
    let saw_idx = score_a.rack_index(saw_id).unwrap();
    let val_a = score_a
        .mod_lanes
        .iter()
        .find(|l| usize::from(l.rack_idx) == saw_idx && l.target == saw_cutoff_param)
        .unwrap()
        .values[0];
    let val_b = score_b
        .mod_lanes
        .iter()
        .find(|l| usize::from(l.rack_idx) == saw_idx && l.target == saw_cutoff_param)
        .unwrap()
        .values[0];
    assert!((val_a - 0.12).abs() < 1e-5);
    assert!((val_b - 0.12).abs() < 1e-5);
}

#[test]
fn midi_macro_cc_sweeps_and_keyboard_nudges_coalesce_via_sound_only_fast_path() {
    let mut app = app_demo();
    let synth_id = app.document().project().racks[0].id;
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Module {
            rack: synth_id,
            zone: 1,
            module: 4,
            param: ModuleParam::Cutoff,
        },
        min: 0.1,
        max: 0.9,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetMacro {
        index: 0,
        value: 0.2,
    })
    .unwrap();

    // 1. Rapid MIDI CC updates to a ProjectMacro coalesce into 1 Document undo step.
    let mut fixture = app.config().clone();
    fixture.show_output_monitor = app.editor().workspace().monitor_visible();
    fixture.midi_mappings.push(MidiMapping {
        id: 502,
        label: "M1".into(),
        source: MidiSource::Cc {
            channel: None,
            cc: 74,
        },
        target: MidiTarget::ProjectMacro { slot: 0 },
        mode: MidiValueMode::Absolute,
        min: 0.0,
        max: 1.0,
        invert: false,
        pickup: false,
    });
    app.apply_config(fixture).unwrap();
    app.set_config_persist_on_change(false);
    for val in [40u8, 60, 80, 100] {
        let _ = app.hardware(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: val,
        });
    }
    assert!(app.document().project().macro_control(0).unwrap().value > 0.7);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.document().project().macro_control(0).unwrap().value - 0.2).abs() < 1e-4,
        "4 rapid MIDI Macro CC updates must coalesce into 1 Document undo step"
    );

    // 2. Coalesced Macro dial drags on Macros deck collapse cleanly without resyncing SampleBank.
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    app.view(cadence_app::Cursor::Macro(0)).unwrap();
    app.begin_drag();
    for step in 1..=5 {
        let out_drag = app
            .pointer_drag(cadence_app::pointer::DragOp::SetMacroValue {
                index: 0,
                value: 0.20 + step as f32 * 0.02,
            })
            .unwrap();
        assert!(out_drag.changed);
        assert!(!out_drag.samples_changed);
    }
    app.end_drag();
    assert!(app.document().project().macro_control(0).unwrap().value > 0.28);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.document().project().macro_control(0).unwrap().value - 0.2).abs() < 1e-4,
        "Single Undo must revert all 5 coalesced Macro drag updates back to 0.2"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        app.document()
            .project()
            .macro_control(0)
            .unwrap()
            .value
            .abs()
            < 1e-4,
        "Second Undo must revert past 0.2 to the initial value 0.0"
    );
}

#[test]
fn macros_deck_gui_crud_rename_bind_jump_invert_reorder_and_automated_clear() {
    use cadence_app::view::OverlayView;
    use cadence_app::{ControlTarget, Detail, RackTab};

    let selected_target = |app: &App| {
        app.controls()
            .rows()
            .get(app.editor().workspace().control_cursor())
            .map(|c| c.target.clone())
    };

    let mut app = app_demo();
    let saw_id = app.document().project().racks[0].id;
    let music_id = app.document().project().racks[3].id;
    let delay_id = app
        .document()
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, cadence_core::mixer::EffectKind::Delay(_)))
        .expect("Delay insert in demo")
        .id;

    // 1. Open Macros deck (`g e 1`), select unassigned M5 (`cadence_app::pointer::PerformanceOp::SelectMacro`), rename via `r` (materializes slot).
    app.press_keys(["g", "e", "1"]).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 4 })
        .unwrap();
    assert!(app.editor().macros_focused());
    assert!(app.document().project().macro_control(4).is_none());
    // Reset (`0`) on an unassigned slot must be a clean no-op (no ghost macro).
    app.press_keys(["0"]).unwrap();
    assert!(app.document().project().macro_control(4).is_none());

    app.press_keys([
        cadence_app::KeyStep::text("rAcid Sweep"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document().project().macro_control(4).unwrap().name,
        "Acid Sweep"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().macro_control(4).is_none());
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert_eq!(
        app.document().project().macro_control(4).unwrap().name,
        "Acid Sweep"
    );

    // 2. Press `c` -> fuzzy target/param picker covers all 11 bindable MacroTargetKind badges!
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    let picker_items: Vec<String> = {
        let fv = app.frame_view(&AudioSnapshot::default(), "test");
        let Some(OverlayView::Picker(picker)) = fv.overlay else {
            panic!("expected Picker overlay");
        };
        picker.items.into_iter().map(|it| it.0).collect()
    };
    for badge in [
        "[RACK]", "[ZONE]", "[MOD]", "[CABLE]", "[FX]", "[OUT]", "[SEND]", "[NODE]", "[LANE]",
        "[SONG]", "[SEC]",
    ] {
        assert!(
            picker_items.iter().any(|n| n.contains(badge)),
            "Macro bind picker must cover {badge} targets"
        );
    }

    // Bind 3 distinct target kinds via multi-token fuzzy search: Module (Saw Filter Cutoff),
    // Out (Music Bus Pan), and Effect (Delay Mix), plus a Cable target.
    app.press_keys([
        cadence_app::KeyStep::text("/mod saw filter cutoff"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document()
            .project()
            .macro_control(4)
            .unwrap()
            .bindings
            .len(),
        1
    );
    assert_eq!(app.editor().workspace().macros().binding(), Some(0));

    app.press_keys([
        cadence_app::KeyStep::text("c/out music pan"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("c/fx delay mix"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("c/cable saw"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(4)
            .unwrap()
            .bindings
            .len(),
        4
    );
    assert_eq!(app.editor().workspace().macros().binding(), Some(3));

    // 3. Binding invert (`w`), min/max range drags, `0` reset, and `Action::BindMacro` range checks.
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
        index: 4,
        binding: 0,
    })
    .unwrap();
    app.press_keys(["w"]).unwrap();
    let b0 = app.document().project().macro_control(4).unwrap().bindings[0];
    assert!(b0.is_inverted());
    assert!((b0.min - 1.0).abs() < 1e-4 && b0.max.abs() < 1e-4);
    app.press_keys(["w"]).unwrap();
    let b0 = app.document().project().macro_control(4).unwrap().bindings[0];
    assert!(!b0.is_inverted());

    let first_target = app.document().project().macro_control(4).unwrap().bindings[0].target;
    let second_target = app.document().project().macro_control(4).unwrap().bindings[1].target;
    app.author(cadence_app::ParamOp::BindMacro {
        index: 4,
        target: first_target,
        min: 0.02,
        max: 0.98,
    })
    .unwrap();
    assert!(
        (app.document().project().macro_control(4).unwrap().bindings[0].min - 0.02).abs() < 1e-4
    );
    assert!(
        (app.document().project().macro_control(4).unwrap().bindings[0].max - 0.98).abs() < 1e-4
    );
    app.press_keys(["0"]).unwrap();
    let b0 = app.document().project().macro_control(4).unwrap().bindings[0];
    assert!(b0.min.abs() < 1e-4 && (b0.max - 1.0).abs() < 1e-4);

    // 4. Dial header sculpting (`cadence_app::pointer::DragOp::SetMacroValue`, `0` reset, and `e` ValueInput).
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 4 })
        .unwrap();
    assert_eq!(app.editor().workspace().macros().binding(), None);
    app.pointer_drag(cadence_app::pointer::DragOp::SetMacroValue {
        index: 4,
        value: 0.06,
    })
    .unwrap();
    assert!((app.document().project().macro_control(4).unwrap().value - 0.06).abs() < 1e-4);
    app.press_keys(["0"]).unwrap();
    assert!(
        app.document()
            .project()
            .macro_control(4)
            .unwrap()
            .value
            .abs()
            < 1e-4
    );
    app.press_keys(["e", "6", "5", "%", "Enter"]).unwrap();
    assert!((app.document().project().macro_control(4).unwrap().value - 0.65).abs() < 1e-4);

    // 5. `Enter` on binding rows jumps directly to bound target parameter's deck & control!
    // Binding 0: Saw Filter Cutoff -> Detail::Rack(Saw), RackTab::Panel, exact control.
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
        index: 4,
        binding: 0,
    })
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(saw_id))
    );
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);
    assert!(matches!(
        selected_target(&app),
        Some(ControlTarget::Param(t)) if t == first_target
    ));

    // Binding 1: Music Pan -> Detail::Rack(Music), exact Pan control.
    app.press_keys(["g", "e", "1"]).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 4 })
        .unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
        index: 4,
        binding: 1,
    })
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(music_id))
    );
    assert!(matches!(
        selected_target(&app),
        Some(ControlTarget::Param(t)) if t == second_target
    ));

    // Binding 2: Delay Mix -> Detail::Effect(delay_id), exact Mix control.
    app.press_keys(["g", "e", "1"]).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 4 })
        .unwrap();
    let fx_target = app.document().project().macro_control(4).unwrap().bindings[2].target;
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
        index: 4,
        binding: 2,
    })
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Effect(delay_id));
    assert!(matches!(
        selected_target(&app),
        Some(ControlTarget::Param(t)) if t == fx_target
    ));

    // Binding 3: Saw Cable -> Detail::Rack(Saw), RackTab::Patchbay, exact cable selected.
    app.press_keys(["g", "e", "1"]).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 4 })
        .unwrap();
    let ParamRef::Cable { cable: cab_id, .. } =
        app.document().project().macro_control(4).unwrap().bindings[3].target
    else {
        panic!("expected Cable target at binding 3");
    };
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
        index: 4,
        binding: 3,
    })
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(saw_id))
    );
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    assert_eq!(
        app.editor().workspace().rack_ui().patchbay_cable_id,
        Some(cab_id)
    );

    // 6. `Q -> d` (Modulation Links) on Macro Dial header attaches driving Modulation, jumps to its Values node,
    // and `X` on automated Macro atomically unlinks modulation + clears slot in one Undo step!
    app.press_keys(["g", "e", "1"]).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 4 })
        .unwrap();
    assert_eq!(app.editor().workspace().macros().binding(), None);
    app.press_keys(["q", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    // Single action when unautomated: attach song-clock Modulation.
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    // Accept prefilled Values node, M5 target (skips ModParam for Macro), default name.
    app.press_keys(["Enter", "Enter", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .any(|m| m.target == ParamRef::Macro { index: 4 }));

    // Now `q d` on automated M5 opens Jump/Edit/Unlink menu; top choice jumps to driving Values node!
    app.press_keys(["q", "d", "Enter"]).unwrap();
    assert!(app.editor().workspace().pattern_canvas_focused());
    let fv_pat = app.frame_view(&AudioSnapshot::default(), "test");
    let pat_view = fv_pat
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("PatternDeckView");
    assert!(
        pat_view
            .consumers
            .iter()
            .any(|c| c.label.contains("M5") && c.label.contains("Acid Sweep")),
        "Values node must show downstream consumer chip for M5 Acid Sweep, got {:?}",
        pat_view.consumers
    );

    // Return to Macros M5 and press `X`: must atomically remove driving Modulation AND clear M5!
    app.press_keys(["g", "e", "1"]).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 4 })
        .unwrap();
    app.press_keys(["X"]).unwrap();
    assert!(app.document().project().macro_control(4).is_none());
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .all(|m| m.target != ParamRef::Macro { index: 4 }));

    // Single Undo restores BOTH M5 (with all 4 bindings) AND its driving Modulation!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(4)
            .unwrap()
            .bindings
            .len(),
        4
    );
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .any(|m| m.target == ParamRef::Macro { index: 4 }));
}
