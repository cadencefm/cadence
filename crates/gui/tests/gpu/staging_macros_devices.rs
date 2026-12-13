use crate::common::{
    build_snapshot, lane_id_named, node_id_named, rack_id_named, render_checked, voice_param_addr,
    with_gpu, DEFAULT_H, DEFAULT_W, STATUS,
};
use cadence_app::view::{DeckView, DevicesTab};
use cadence_app::StudioCommand;
use cadence_app::{App, DeckKind};
use cadence_core::material::{
    Boundary, Edit, Launchable, Node, NodeBody, PhaseMode, Project, TransformOp, ValuePoint,
    ValueUnit,
};
use cadence_core::midi_map::{MidiMapping, MidiPadMode, MidiSource, MidiTarget, MidiValueMode};
use cadence_core::mixer::{EffectKind, EffectParam, OutParam, RackRef};
use cadence_core::params::{ConductorSlotParam, ParamRef, ValueMode, VoiceSlotParam};
use cadence_core::runtime::{
    AudioDeviceInfo, AudioErrorCode, AudioHealth, AudioInputMode, AudioInputStatus,
    AudioInputTelemetry, AudioInventory, AudioStreamStatus, CapturePhase, InputMonitorMode,
    MidiMessage,
};
use cadence_gui::theme::Theme;
use std::path::PathBuf;

fn setup_macro_showcase_app() -> App {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("macros_gpu.json")).unwrap();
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

    let delay_id = app
        .document()
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert in demo project")
        .id;

    let curve_id = app.document().project().max_id() + 1;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutNode {
            node: Node::named(
                curve_id,
                "RiserCurve",
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: 32,
                    mode: ValueMode::Ramp,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.15,
                        },
                        ValuePoint {
                            step: 16,
                            value: 0.88,
                        },
                        ValuePoint {
                            step: 28,
                            value: 0.35,
                        },
                    ],
                },
            ),
        },
    })
    .unwrap();

    let lead_rack = RackRef::Rack(rack_id_named(&app, "Saw"));
    let bass_rack = RackRef::Rack(rack_id_named(&app, "Low voice"));
    let music_rack = RackRef::Rack(rack_id_named(&app, "Music"));
    let echo_rack = RackRef::Rack(rack_id_named(&app, "Echo"));
    let energy_id = node_id_named(&app, "Energy");
    let lead_lane_id = lane_id_named(&app, "Lead");
    let section1_id = app.document().project().sections[1].id;

    let bind = |app: &mut App, index: u8, target: ParamRef, min: f32, max: f32| {
        app.author(cadence_app::ParamOp::BindMacro {
            index,
            target,
            min,
            max,
        })
        .unwrap();
    };
    let bind_voice = |app: &mut App, index: u8, rack: &str, param: &str, min: f32, max: f32| {
        let target = voice_param_addr(app, rack, param);
        bind(app, index, target, min, max);
    };

    app.author(cadence_app::ParamOp::RenameMacro {
        index: 0,
        name: "Filter Wash".into(),
    })
    .unwrap();
    bind_voice(&mut app, 0, "Saw", "cutoff", 0.12, 0.95);
    bind_voice(&mut app, 0, "Saw", "resonance", 0.10, 0.72);
    bind(
        &mut app,
        0,
        ParamRef::Out {
            rack: lead_rack,
            param: OutParam::Pan,
        },
        0.92,
        0.08,
    );
    bind(
        &mut app,
        0,
        ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Mix,
        },
        0.08,
        0.82,
    );
    app.author(cadence_app::ParamOp::SetMacro {
        index: 0,
        value: 0.54,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "WashAuto".into(),
        target: ParamRef::Macro { index: 0 },
        node: curve_id,
    })
    .unwrap();

    app.author(cadence_app::ParamOp::RenameMacro {
        index: 1,
        name: "Sub Punch".into(),
    })
    .unwrap();
    bind_voice(&mut app, 1, "Low voice", "cutoff", 0.18, 0.85);
    bind_voice(&mut app, 1, "Low voice", "drive", 0.05, 0.80);
    bind(
        &mut app,
        1,
        ParamRef::Out {
            rack: music_rack,
            param: OutParam::Gain,
        },
        0.90,
        0.45,
    );
    app.author(cadence_app::ParamOp::SetMacro {
        index: 1,
        value: 0.72,
    })
    .unwrap();

    app.author(cadence_app::ParamOp::RenameMacro {
        index: 2,
        name: "Echo Throw".into(),
    })
    .unwrap();
    bind(
        &mut app,
        2,
        ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Feedback,
        },
        0.15,
        0.85,
    );
    bind(
        &mut app,
        2,
        ParamRef::Out {
            rack: echo_rack,
            param: OutParam::Gain,
        },
        0.15,
        0.88,
    );
    app.author(cadence_app::ParamOp::SetMacro {
        index: 2,
        value: 0.36,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "EchoAuto".into(),
        target: ParamRef::Macro { index: 2 },
        node: energy_id,
    })
    .unwrap();

    app.author(cadence_app::ParamOp::RenameMacro {
        index: 3,
        name: "Groove & Feel".into(),
    })
    .unwrap();
    bind_voice(&mut app, 3, "Kick", "Amp Env.attack", 0.40, 0.02);
    bind(
        &mut app,
        3,
        ParamRef::Lane {
            lane: lead_lane_id,
            slot: VoiceSlotParam::Dynamics,
        },
        0.45,
        1.0,
    );
    bind(
        &mut app,
        3,
        ParamRef::Song {
            slot: ConductorSlotParam::Feel,
        },
        0.0,
        0.35,
    );
    bind(
        &mut app,
        3,
        ParamRef::Section {
            section: section1_id,
            slot: ConductorSlotParam::Tempo,
        },
        0.25,
        0.75,
    );
    app.author(cadence_app::ParamOp::SetMacro {
        index: 3,
        value: 0.64,
    })
    .unwrap();

    app.author(cadence_app::ParamOp::RenameMacro {
        index: 4,
        name: "Wide Space".into(),
    })
    .unwrap();
    bind(
        &mut app,
        4,
        ParamRef::Out {
            rack: lead_rack,
            param: OutParam::Pan,
        },
        0.50,
        0.88,
    );
    bind(
        &mut app,
        4,
        ParamRef::Out {
            rack: bass_rack,
            param: OutParam::Pan,
        },
        0.50,
        0.12,
    );
    app.author(cadence_app::ParamOp::SetMacro {
        index: 4,
        value: 0.80,
    })
    .unwrap();

    app.author(cadence_app::ParamOp::RenameMacro {
        index: 5,
        name: "Master Dim".into(),
    })
    .unwrap();
    bind(
        &mut app,
        5,
        ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Gain,
        },
        0.88,
        0.35,
    );
    app.author(cadence_app::ParamOp::SetMacro {
        index: 5,
        value: 0.22,
    })
    .unwrap();

    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 86,
        value: 69,
    })
    .unwrap();
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 87,
        value: 92,
    })
    .unwrap();
    app
}

#[test]
fn gpu_renders_live_staging_and_bank_32_slot_scroll() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();

        // 1. Live Staging: STAGED badge + Arrange & Bank previews + zoomed Bank Launchpad Matrix.
        let project = Project::demo();
        let snap = build_snapshot(&project, 12);
        let mut app = App::new_in_memory(project, PathBuf::from("live_staging_gpu.json")).unwrap();
        let drums_id = lane_id_named(&app, "Drums");
        let pulse_node = node_id_named(&app, "Pulse");
        app.author(cadence_app::ScoreEdit::AddLaunchable {
            lane: drums_id,
            entry: Launchable {
                node: pulse_node,
                phase: PhaseMode::Restart,
                offset_steps: 0,
            },
        })
        .unwrap();
        app.live(cadence_app::LiveOp::Play { playing: true })
            .unwrap();
        let kick_launch = app.document().project().lane(drums_id).unwrap().launch[0];
        app.live(cadence_app::LiveOp::Launch {
            lane: drums_id,
            entry: kick_launch,
            at: Some(Boundary::Now),
        })
        .unwrap();
        app.live(cadence_app::LiveOp::Advance { steps: 12 })
            .unwrap();

        app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.live(cadence_app::LiveOp::Stage).unwrap();
        let bank_lanes: Vec<_> = app
            .document()
            .project()
            .lanes
            .iter()
            .map(|lane| lane.id)
            .collect();
        let lane0_launch1 = app.document().project().lane(bank_lanes[0]).unwrap().launch[1];
        app.live(cadence_app::LiveOp::Launch {
            lane: bank_lanes[0],
            entry: lane0_launch1,
            at: None,
        })
        .unwrap();
        app.live(cadence_app::LiveOp::Release {
            lane: bank_lanes[2],
            at: None,
        })
        .unwrap();
        app.live(cadence_app::LiveOp::set_lane_muted(bank_lanes[1], true))
            .unwrap();
        app.live(cadence_app::LiveOp::set_lane_solo(bank_lanes[0], true))
            .unwrap();
        let section1 = app.document().project().sections[1].id;
        app.live(cadence_app::LiveOp::JumpSection {
            section: section1,
            at: None,
        })
        .unwrap();

        let fv_stage = app.frame_view(&snap, STATUS);
        assert_eq!(fv_stage.chrome.staged_count, Some(5));
        let px_stage = render_checked(gpu, "stage-01-arrange-bank.png", &fv_stage, &dark, 0.25);

        app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_bank = app.frame_view(&snap, STATUS);
        assert!(fv_bank
            .decks
            .iter()
            .any(|d| matches!(d.view, DeckView::Bank(ref b) if b.staging_count == Some(5))));
        let px_bank = render_checked(
            gpu,
            "stage-02-bank-matrix-zoomed.png",
            &fv_bank,
            &dark,
            0.20,
        );
        assert_ne!(px_bank, px_stage);

        // 2. Bank 32-slot horizontal scroll window (`◀` and `▶`, compact & zoomed) + Material pointer badges.
        let mut bank_proj = Project::demo();
        let base_node = bank_proj.nodes[0].id;
        let next_start = bank_proj.max_id() + 1;
        for i in 0..22u64 {
            let nid = next_start + i;
            bank_proj.nodes.push(Node::named(
                nid,
                format!("Acid {:02}", i + 1),
                NodeBody::Apply {
                    op: TransformOp::Transpose {
                        semitones: (i % 7) as i16,
                    },
                    bypassed: i == 3,
                    main: base_node,
                    side: Vec::new(),
                },
            ));
            if bank_proj.lanes[0].launch.len() < 22 {
                bank_proj.lanes[0].launch.push(Launchable::new(nid));
            }
        }
        bank_proj.lanes[0].launch.truncate(22);
        bank_proj.validate().unwrap();

        let bank_snap = build_snapshot(&bank_proj, 12);
        let mut bank_app = App::new_in_memory(bank_proj, PathBuf::from("bank_32.json")).unwrap();
        bank_app
            .studio(StudioCommand::GoDeck(DeckKind::Bank))
            .unwrap();
        bank_app
            .view(cadence_app::Cursor::BankSlot { lane: 0, slot: 14 })
            .unwrap();
        let px_compact = render_checked(
            gpu,
            "stage-03-bank-32slot-compact.png",
            &bank_app.frame_view(&bank_snap, STATUS),
            &dark,
            0.20,
        );
        if !bank_app.layout().zoomed() {
            bank_app
                .studio(cadence_app::StudioCommand::ToggleZoom)
                .unwrap();
        }
        let px_zoomed = render_checked(
            gpu,
            "stage-04-bank-32slot-zoomed.png",
            &bank_app.frame_view(&bank_snap, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_compact, px_zoomed);

        if bank_app.layout().zoomed() {
            bank_app
                .studio(cadence_app::StudioCommand::ToggleZoom)
                .unwrap();
        }
        let fv_mat = bank_app.frame_view(&bank_snap, STATUS);
        let has_ptr_badge = fv_mat.decks.iter().any(|d| match &d.view {
            DeckView::Bank(b) => b.patterns.iter().any(|p| p.pointer_badge.is_some()),
            _ => false,
        });
        assert!(
            has_ptr_badge,
            "Bank Material must expose shared pointer badges"
        );
        render_checked(
            gpu,
            "stage-05-bank-material-pointers.png",
            &fv_mat,
            &dark,
            0.20,
        );
    });
}

#[test]
fn gpu_renders_independently_zoomed_bank_and_macros_across_ui_scales() {
    use cadence_app::pointer::{PerformanceOp, ViewportOp, ViewportTarget, WorkspaceOp};
    use cadence_gui::decks::build_display_list;
    use cadence_gui::display::Rect;
    use cadence_gui::hit::{HitTarget, MacroHit};
    use cadence_gui::layout::apply_pane_metrics;
    use cadence_gui::pointer::{
        PointerButtonKind, PointerController, PointerMods, SyntheticPointerGesture,
    };
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        for (scale, percent) in [(0.85, 85), (1.0, 100), (1.5, 150)] {
            let mut app = setup_macro_showcase_app();
            app.apply_config(cadence_core::config::UserConfig {
                ui_scale: scale,
                show_output_monitor: false,
                ..app.config().clone()
            })
            .unwrap();
            for (before, kind) in [
                (DeckKind::Arrange, DeckKind::Bank),
                (DeckKind::Pattern, DeckKind::Macros),
            ] {
                let tile = app.layout().find_kind(before).unwrap();
                app.view(WorkspaceOp::SetTileKind { tile, kind }).unwrap();
            }
            for (kind, horizontal, vertical) in
                [(DeckKind::Bank, 1.25, 1.25), (DeckKind::Macros, 1.5, 1.15)]
            {
                let target = ViewportTarget::active(kind);
                app.view(ViewportOp::ZoomDeckHorizontal {
                    target,
                    factor: horizontal,
                    anchor: None,
                })
                .unwrap();
                app.view(ViewportOp::ZoomDeckVertical {
                    target,
                    factor: vertical,
                })
                .unwrap();
            }
            app.pointer_performance(PerformanceOp::SelectMacroBinding {
                index: 0,
                binding: 2,
            })
            .unwrap();
            let snap = build_snapshot(app.document().project(), 14);
            apply_pane_metrics(
                &mut app,
                Rect::new(0.0, 0.0, DEFAULT_W as f32, DEFAULT_H as f32),
            );
            let frame = app.frame_view(&snap, STATUS);
            for (name, theme) in [
                ("dark", Theme::cadence_dark()),
                ("light", Theme::studio_light()),
            ] {
                let list =
                    build_display_list(&frame, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &theme);
                let row = |binding_index| {
                    HitTarget::Macros(MacroHit::BindingRow {
                        macro_index: 0,
                        binding_index,
                    })
                };
                let selected = list
                    .hits()
                    .find_target(row(2))
                    .expect("selected binding remains visible");
                let [x, y] = selected.bounds.center();
                assert_eq!(list.hits().hit_test(x, y).unwrap().target, row(2));
                let dial = list
                    .hits()
                    .find_target(HitTarget::Macros(MacroHit::Dial(0)))
                    .unwrap();
                assert!(dial.bounds.bottom() <= selected.bounds.y);
                assert!(list
                    .hits()
                    .find_target(HitTarget::Macros(MacroHit::AssignHandle(0)))
                    .is_some());
                render_checked(
                    gpu,
                    &format!("bank-macros-{name}-{percent}.png"),
                    &frame,
                    &theme,
                    0.20,
                );
                if percent == 150 {
                    let rows = list
                        .hits()
                        .entries()
                        .iter()
                        .filter(|e| {
                            matches!(e.target, HitTarget::Macros(MacroHit::BindingRow { .. }))
                        })
                        .count();
                    assert_eq!(rows, 2);
                    assert!(list.hits().find_target(row(3)).is_none());
                    let mut ctrl = PointerController::new();
                    ctrl.apply_synthetic_gesture(
                        SyntheticPointerGesture::Wheel {
                            x,
                            y,
                            delta_x: 0.0,
                            delta_y: -8.0,
                            mods: PointerMods::default(),
                        },
                        &mut app,
                        &cadence_core::runtime::AudioSnapshot::default(),
                        &frame,
                        list.hits(),
                    );
                    assert_eq!(app.editor().workspace().macros().binding(), Some(2));
                    let next = app.frame_view(&snap, STATUS);
                    let next_list =
                        build_display_list(&next, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &theme);
                    let last = next_list
                        .hits()
                        .find_target(row(3))
                        .expect("last binding reachable by wheel");
                    let [x, y] = last.bounds.center();
                    ctrl.apply_synthetic_gesture(
                        SyntheticPointerGesture::Click {
                            x,
                            y,
                            button: PointerButtonKind::Left,
                            mods: PointerMods::default(),
                        },
                        &mut app,
                        &cadence_core::runtime::AudioSnapshot::default(),
                        &next,
                        next_list.hits(),
                    );
                    assert_eq!(app.editor().workspace().macros().binding(), Some(3));
                    app.pointer_performance(PerformanceOp::SelectMacroBinding {
                        index: 0,
                        binding: 2,
                    })
                    .unwrap();
                }
            }
        }
    });
}

#[test]
fn gpu_renders_macros_deck_console_split_and_deep_scroll() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let mut app = setup_macro_showcase_app();
        let snap = build_snapshot(app.document().project(), 14);

        // 1. Zoomed 8-slot Macros console (Dark & Light)
        app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        app.view(cadence_app::Cursor::Macro(0)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_macros = app.frame_view(&snap, STATUS);
        assert_eq!(fv_macros.chrome.active_macro_count, 6);
        assert_eq!(fv_macros.chrome.active_macro_automated, 2);
        let mview = fv_macros
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Macros(m) => Some(m),
                _ => None,
            })
            .expect("MacrosDeckView");
        assert_eq!(mview.slots.len(), 8);
        assert!(mview.slots[0].effective_value.is_some());
        assert!(mview.slots[0].bindings.iter().any(|b| b.inverted));

        let px_dark = render_checked(gpu, "macros-01-console-dark.png", &fv_macros, &dark, 0.25);
        let px_light = render_checked(gpu, "macros-02-console-light.png", &fv_macros, &light, 0.25);
        assert_ne!(px_dark, px_light);

        // 2. Split-pane 1D strip
        if app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.view(cadence_app::Cursor::Macro(1)).unwrap();
        let px_split = render_checked(
            gpu,
            "macros-03-split-strip.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.25,
        );
        assert_ne!(px_split, px_dark);

        // 3. Deep 12-binding vertical viewport scroll
        app.author(cadence_app::ParamOp::RenameMacro {
            index: 6,
            name: "Deep Matrix".into(),
        })
        .unwrap();
        let lead_rack = RackRef::Rack(rack_id_named(&app, "Saw"));
        let bass_rack = RackRef::Rack(rack_id_named(&app, "Low voice"));
        let deep_bindings = [
            (voice_param_addr(&app, "Saw", "cutoff"), 0.10, 0.90),
            (voice_param_addr(&app, "Saw", "resonance"), 0.05, 0.70),
            (voice_param_addr(&app, "Saw", "drive"), 0.00, 0.85),
            (voice_param_addr(&app, "Saw", "Amp Env.attack"), 0.05, 0.60),
            (voice_param_addr(&app, "Saw", "Amp Env.decay"), 0.20, 0.85),
            (voice_param_addr(&app, "Saw", "Amp Env.release"), 0.15, 0.80),
            (voice_param_addr(&app, "Low voice", "cutoff"), 0.15, 0.92),
            (voice_param_addr(&app, "Low voice", "resonance"), 0.10, 0.65),
            (
                ParamRef::Out {
                    rack: lead_rack,
                    param: OutParam::Gain,
                },
                0.85,
                0.45,
            ),
            (
                ParamRef::Out {
                    rack: lead_rack,
                    param: OutParam::Pan,
                },
                0.20,
                0.80,
            ),
            (
                ParamRef::Out {
                    rack: bass_rack,
                    param: OutParam::Pan,
                },
                0.80,
                0.20,
            ),
            (
                ParamRef::Out {
                    rack: RackRef::Master,
                    param: OutParam::Gain,
                },
                0.95,
                0.55,
            ),
        ];
        for (target, min, max) in deep_bindings {
            app.author(cadence_app::ParamOp::BindMacro {
                index: 6,
                target,
                min,
                max,
            })
            .unwrap();
        }
        app.author(cadence_app::ParamOp::SetMacro {
            index: 6,
            value: 0.62,
        })
        .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
            index: 6,
            binding: 9,
        })
        .unwrap();
        let px_scroll = render_checked(
            gpu,
            "macros-04-deep-bindings-scroll.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.25,
        );
        assert_ne!(px_scroll, px_split);

        // 4. A driven macro ridden by hand: the dial, its header and the top bar say so.
        app.live(cadence_app::LiveOp::LiveValue {
            target: ParamRef::Macro { index: 0 },
            value: Some(0.35),
        })
        .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        app.view(cadence_app::Cursor::Macro(0)).unwrap();
        let fv_live = app.frame_view(&snap, STATUS);
        assert_eq!(fv_live.chrome.live_values, 1);
        let px_live = render_checked(gpu, "macros-05-live-value.png", &fv_live, &dark, 0.25);
        assert_ne!(px_live, px_scroll);

        // 5. Score/Conductor macro target badges (`LANE`, `SONG`, `SEC`, `MOD`) on M4.
        app.view(cadence_app::Cursor::Macro(3)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_score = app.frame_view(&snap, STATUS);
        render_checked(
            gpu,
            "macros-06-score-conductor-targets.png",
            &fv_score,
            &dark,
            0.25,
        );
    });
}

#[test]
fn gpu_renders_devices_midi_and_audio_health_states() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("devices_gpu.json")).unwrap();
        app.live(cadence_app::LiveOp::Play { playing: true })
            .unwrap();
        assert!(app
            .observe_midi_ports(
                vec!["Arturia MiniLab 3 MIDI".into(), "Launchpad X".into()],
                vec!["Arturia MiniLab 3 DAW".into()],
            )
            .is_empty());
        assert!(app
            .replace_midi_input(cadence_app::MidiPort::Connected(
                "Arturia MiniLab 3 MIDI".into()
            ))
            .is_empty());
        app.set_midi_out_port(cadence_app::MidiPort::Connected(
            "Arturia MiniLab 3 DAW".into(),
        ));
        let mut fixture = app.config().clone();
        fixture.show_output_monitor = app.editor().workspace().monitor_visible();
        fixture.midi_in_port = Some("Arturia MiniLab 3 MIDI".into());
        fixture.midi_out_port = Some("Arturia MiniLab 3 DAW".into());
        fixture.midi_pad_mode = MidiPadMode::Sections;
        fixture.midi_pickup = false;
        fixture.midi_profile = "minilab3_daw".into();
        fixture.midi_mappings.push(MidiMapping::new(
            501,
            MidiSource::Cc {
                channel: Some(0),
                cc: 74,
            },
            MidiValueMode::Absolute,
            MidiTarget::Param {
                address: ParamRef::Out {
                    rack: RackRef::Master,
                    param: OutParam::Gain,
                },
            },
        ));
        app.apply_config(fixture).unwrap();
        app.set_config_persist_on_change(false);
        app.studio(cadence_app::StudioCommand::ToggleMidiRecord)
            .unwrap();
        app.report_midi_output_error(Some("MiniLab 3 DAW output port disconnected".into()));
        app.observe_audio_inventory(AudioInventory {
            outputs: vec![
                AudioDeviceInfo {
                    name: "MacBook Pro Speakers".into(),
                    is_default: true,
                    default_sample_rate: 48_000,
                    supported_sample_rates: vec![44_100, 48_000, 96_000],
                    min_buffer_frames: Some(128),
                    max_buffer_frames: Some(1024),
                    channels: 2,
                },
                AudioDeviceInfo {
                    name: "Focusrite Scarlett 4i4".into(),
                    is_default: false,
                    default_sample_rate: 48_000,
                    supported_sample_rates: vec![44_100, 48_000, 88_200, 96_000],
                    min_buffer_frames: Some(64),
                    max_buffer_frames: Some(2048),
                    channels: 4,
                },
            ],
            inputs: vec![AudioDeviceInfo {
                name: "Focusrite Scarlett 4i4 In".into(),
                is_default: true,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![48_000, 96_000],
                min_buffer_frames: Some(64),
                max_buffer_frames: Some(2048),
                channels: 4,
            }],
            active_output: Some("MacBook Pro Speakers".into()),
            active_output_is_default: true,
            active_sample_rate: 48_000,
            active_buffer_frames: 512,
            active_channels: 2,
            active_format_label: "32-bit float".into(),
            active_input: Some("Focusrite Scarlett 4i4 In".into()),
            active_input_sample_rate: 48_000,
            active_input_channels: 4,
            active_input_buffer_frames: 256,
            silent_mode: false,
            last_error: None,
            input_last_error: None,
        });
        app.hardware(MidiMessage::Control {
            channel: 0,
            controller: 74,
            value: 96,
        })
        .unwrap();
        app.hardware(MidiMessage::NoteOn {
            channel: 0,
            note: 60,
            velocity: 110,
        })
        .unwrap();

        let snap = build_snapshot(app.document().project(), 16);

        // 1. Devices · MIDI: Device & Profile + REC·NOTE+CC + last recorded CC (Dark & Light)
        app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_midi = app.frame_view(&snap, STATUS);
        assert!(fv_midi.chrome.midi_recording);
        assert!(fv_midi.chrome.midi_cc_last_recorded.is_some());
        let midi_view = fv_midi
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Midi(m) => Some(m),
                _ => None,
            })
            .expect("MidiDeckView");
        assert_eq!(midi_view.device_rows.len(), 5);
        assert!(midi_view.device_rows[0].selected);

        let px_midi_dark = render_checked(gpu, "devices-01-midi-dark.png", &fv_midi, &dark, 0.20);
        let px_midi_light =
            render_checked(gpu, "devices-02-midi-light.png", &fv_midi, &light, 0.20);
        assert_ne!(px_midi_dark, px_midi_light);

        // 2. MIDI Mappings + Learn armed
        app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
            row: 5,
            activate: false,
        })
        .unwrap();
        app.studio(cadence_app::StudioCommand::MidiLearn).unwrap();
        let px_learn = render_checked(
            gpu,
            "devices-03-midi-learn-dark.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_learn, px_midi_dark);
        app.studio(cadence_app::StudioCommand::MidiLearn).unwrap();
        if app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        // 3. Devices · Audio (Healthy Dark & Light with active `● REC` & input monitoring)
        app.apply_config(cadence_core::config::UserConfig {
            audio_input_device: Some("Focusrite Scarlett 4i4 In".into()),
            audio_input_mode: AudioInputMode::Stereo,
            audio_input_monitor: InputMonitorMode::Auto,
            audio_input_latency_ms: 2.5,
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        app.studio(StudioCommand::GoDevices(DevicesTab::Audio))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let mut healthy_snap = build_snapshot(app.document().project(), 24);
        healthy_snap.sample_rate = 48_000;
        healthy_snap.health = AudioHealth {
            status: AudioStreamStatus::Running,
            cpu_load: 0.28,
            peak_cpu_load: 0.44,
            xrun_count: 0,
            buffer_frames: 512,
            channels: 2,
            bit_depth: 32,
            sample_format_is_float: true,
            overloaded: false,
            failed: false,
            error_code: AudioErrorCode::None,
            ..AudioHealth::default()
        };
        healthy_snap.input = AudioInputTelemetry {
            status: AudioInputStatus::Running,
            sample_rate: 48_000,
            channels: 4,
            buffer_frames: 256,
            peak: [0.62, 0.48],
            peak_hold: [0.78, 0.64],
            clipped: false,
            digital_silence: false,
            mode: AudioInputMode::Stereo,
            monitor_mode: InputMonitorMode::Auto,
            monitoring: true,
            capture_phase: CapturePhase::Recording,
            capture_clock: cadence_core::runtime::CaptureClock::new(48_000, 0),
            capture_interrupted: false,
            captured_frames: 48_000 * 4,
            dropped_frames: 0,
            capture_start_step: 16,
            capture_end_step: 0,
        };
        app.observe_snapshot(&healthy_snap);
        let fv_audio_ok = app.frame_view(&healthy_snap, "CoreAudio · 48 kHz");
        let audio_dv = fv_audio_ok
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Midi(m) => Some(m),
                _ => None,
            })
            .expect("Devices Audio view");
        assert_eq!(audio_dv.active_tab, DevicesTab::Audio);
        assert_eq!(audio_dv.audio.rows.len(), 10);
        assert_eq!(fv_audio_ok.chrome.recording_phase, CapturePhase::Recording);
        assert!(fv_audio_ok.chrome.input_monitoring);

        let px_audio_dark = render_checked(
            gpu,
            "devices-04-audio-healthy-dark.png",
            &fv_audio_ok,
            &dark,
            0.20,
        );
        let px_audio_light = render_checked(
            gpu,
            "devices-05-audio-healthy-light.png",
            &fv_audio_ok,
            &light,
            0.20,
        );
        assert_ne!(px_audio_dark, px_audio_light);

        // 4. OVERLOAD PAUSED alert + input CLIP + `○ ARM`
        let mut overload_snap = healthy_snap.clone();
        overload_snap.playing = false;
        overload_snap.health = AudioHealth {
            status: AudioStreamStatus::Overloaded,
            cpu_load: 0.96,
            peak_cpu_load: 1.08,
            xrun_count: 5,
            buffer_frames: 128,
            channels: 2,
            bit_depth: 32,
            sample_format_is_float: true,
            overloaded: true,
            failed: false,
            error_code: AudioErrorCode::OverloadCircuitBreaker,
            ..AudioHealth::default()
        };
        overload_snap.input.capture_phase = CapturePhase::Armed;
        overload_snap.input.clipped = true;
        overload_snap.input.peak = [0.98, 0.91];
        overload_snap.input.peak_hold = [1.0, 0.96];
        app.observe_snapshot(&overload_snap);
        app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
            row: cadence_app::AudioDeckRow::ALL
                .iter()
                .position(|&row| row == cadence_app::AudioDeckRow::RestartAudio)
                .unwrap(),
            activate: false,
        })
        .unwrap();
        let fv_overload = app.frame_view(&overload_snap, "CoreAudio · 48 kHz");
        assert!(fv_overload.chrome.audio_health.overloaded);
        assert!(fv_overload.chrome.status_alert);
        let px_overload = render_checked(
            gpu,
            "devices-06-audio-overload-dark.png",
            &fv_overload,
            &dark,
            0.20,
        );
        assert_ne!(px_overload, px_audio_dark);

        // 5. STREAM ERROR alert (`!AUDIO ERR` + OS error box)
        let mut err_inv = app.devices().inventory.clone();
        err_inv.last_error = Some(
            "CoreAudio output device 'Focusrite Scarlett 4i4' disconnected during playback".into(),
        );
        app.observe_audio_inventory(err_inv);
        let mut failed_snap = healthy_snap;
        failed_snap.playing = false;
        failed_snap.health = AudioHealth {
            status: AudioStreamStatus::Failed,
            cpu_load: 0.0,
            peak_cpu_load: 0.44,
            xrun_count: 2,
            buffer_frames: 512,
            channels: 2,
            bit_depth: 32,
            sample_format_is_float: true,
            overloaded: false,
            failed: true,
            error_code: AudioErrorCode::DeviceUnavailable,
            ..AudioHealth::default()
        };
        app.observe_snapshot(&failed_snap);
        app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
            row: cadence_app::AudioDeckRow::ALL
                .iter()
                .position(|&row| row == cadence_app::AudioDeckRow::RescanDevices)
                .unwrap(),
            activate: false,
        })
        .unwrap();
        let fv_failed = app.frame_view(&failed_snap, "CoreAudio · error");
        assert!(fv_failed.chrome.audio_health.failed);
        let px_failed = render_checked(
            gpu,
            "devices-07-audio-error-dark.png",
            &fv_failed,
            &dark,
            0.20,
        );
        assert_ne!(px_failed, px_overload);

        // 6. Active input delivering pure 0.0 digital silence (OS mic permission hint)
        let mut sil_inv = app.devices().inventory.clone();
        sil_inv.last_error = None;
        app.observe_audio_inventory(sil_inv);
        let mut sil_snap = build_snapshot(app.document().project(), 24);
        sil_snap.sample_rate = 48_000;
        sil_snap.health = AudioHealth {
            status: AudioStreamStatus::Running,
            cpu_load: 0.12,
            peak_cpu_load: 0.22,
            buffer_frames: 512,
            channels: 2,
            bit_depth: 32,
            sample_format_is_float: true,
            ..AudioHealth::default()
        };
        sil_snap.input = AudioInputTelemetry {
            status: AudioInputStatus::Running,
            sample_rate: 48_000,
            channels: 1,
            buffer_frames: 512,
            peak: [0.0, 0.0],
            peak_hold: [0.0, 0.0],
            clipped: false,
            digital_silence: true,
            mode: AudioInputMode::MonoLeft,
            monitor_mode: InputMonitorMode::On,
            monitoring: true,
            capture_phase: CapturePhase::Idle,
            ..AudioInputTelemetry::default()
        };
        app.observe_snapshot(&sil_snap);
        render_checked(
            gpu,
            "devices-08-audio-digital-silence-dark.png",
            &app.frame_view(&sil_snap, "CoreAudio · 48 kHz"),
            &dark,
            0.20,
        );
    });
}
