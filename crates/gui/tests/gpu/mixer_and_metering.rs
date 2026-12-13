use crate::common::{
    build_showcase_project, build_snapshot, frame_diff_ratio, render_checked,
    reset_chains_and_out_gain_automation, with_gpu, DEFAULT_H, DEFAULT_W, STATUS,
};
use cadence_app::view::DeckView;
use cadence_app::StudioCommand;
use cadence_app::{App, DeckKind, MixerSlot};
use cadence_core::dsp::db_to_lin;
use cadence_core::material::{Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit};
use cadence_core::mixer::{
    CompressorPatch, EffectDevice, EffectKind, LimiterPatch, OutParam, Rack, RackRef, RackRole,
    RackSend,
};
use cadence_core::params::{ParamRef, ValueMode};
use cadence_core::runtime::{AudioHealth, AudioSnapshot, RackMeter};
use cadence_gui::theme::Theme;

#[test]
fn gpu_renders_float_metering_console_scroll_chrome_cpu_and_automated_strips() {
    use cadence_app::pointer::{ViewportOp, ViewportTarget};

    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let (mut project, demo_path) = build_showcase_project();
        reset_chains_and_out_gain_automation(&mut project);

        let mut next_id = project.max_id() + 1;
        let ch0_id = project.racks[0].id;
        let ch1_id = project.racks[1].id;
        let ch2_id = project.racks[2].id;
        let grp_id = project
            .racks
            .iter()
            .find(|r| r.role() == RackRole::Bus)
            .map(|r| r.id)
            .unwrap_or(ch2_id);

        project.racks[0].set_out_gain(db_to_lin(-6.0)).unwrap();
        project.racks[1].set_out_gain(1.0).unwrap();
        project.racks[2].set_out_gain(db_to_lin(4.0)).unwrap();

        let strip_comp_id = next_id;
        next_id += 1;
        project.racks[1].chain.push(EffectDevice {
            id: strip_comp_id,
            name: "Bus Glue".into(),
            bypassed: false,
            kind: EffectKind::Compressor(CompressorPatch {
                threshold_db: -18.0,
                ratio: 4.5,
                attack_ms: 4.0,
                release_ms: 85.0,
                makeup_db: 3.0,
                mix: 1.0,
            }),
        });

        let grp_comp_id = next_id;
        next_id += 1;
        if let Some(grp) = project.rack_mut(grp_id) {
            grp.chain.push(EffectDevice {
                id: grp_comp_id,
                name: "Group Smash".into(),
                bypassed: false,
                kind: EffectKind::Compressor(CompressorPatch {
                    threshold_db: -14.0,
                    ratio: 6.0,
                    attack_ms: 2.0,
                    release_ms: 60.0,
                    makeup_db: 4.0,
                    mix: 1.0,
                }),
            });
        }

        let master_lim_id = next_id;
        project.master.chain.push(EffectDevice {
            id: master_lim_id,
            name: "Master Limiter".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch {
                ceiling_db: -0.5,
                input_drive_db: 4.0,
                release_ms: 65.0,
                mix: 1.0,
            }),
        });

        let base_snap = build_snapshot(&project, 64);
        let build_meters = |master_clipped: bool| -> Vec<RackMeter> {
            let mut meters = vec![if master_clipped {
                RackMeter {
                    modulators: Default::default(),
                    rack: RackRef::Master,
                    input_peak: [db_to_lin(3.5), db_to_lin(3.1)],
                    input_peak_hold: [db_to_lin(4.2), db_to_lin(3.8)],
                    output_peak: [db_to_lin(2.2), db_to_lin(1.9)],
                    output_peak_hold: [db_to_lin(2.8), db_to_lin(2.4)],
                    output_rms: [db_to_lin(-1.0), db_to_lin(-1.2)],
                    stereo_correlation: 0.72,
                    hot: true,
                    clipped: true,
                }
            } else {
                RackMeter {
                    modulators: Default::default(),
                    rack: RackRef::Master,
                    input_peak: [db_to_lin(2.6), db_to_lin(2.2)],
                    input_peak_hold: [db_to_lin(3.2), db_to_lin(2.9)],
                    output_peak: [db_to_lin(-0.8), db_to_lin(-1.1)],
                    output_peak_hold: [db_to_lin(-0.5), db_to_lin(-0.7)],
                    output_rms: [db_to_lin(-4.0), db_to_lin(-4.3)],
                    stereo_correlation: 0.78,
                    hot: true,
                    clipped: false,
                }
            }];
            for (idx, r) in project.racks.iter().enumerate() {
                let meter = if r.id == ch0_id {
                    RackMeter {
                        modulators: Default::default(),
                        rack: RackRef::Rack(r.id),
                        input_peak: [db_to_lin(3.6), db_to_lin(3.2)],
                        input_peak_hold: [db_to_lin(4.2), db_to_lin(3.9)],
                        output_peak: [db_to_lin(-2.4), db_to_lin(-2.8)],
                        output_peak_hold: [db_to_lin(-1.8), db_to_lin(-2.1)],
                        output_rms: [db_to_lin(-6.0), db_to_lin(-6.4)],
                        stereo_correlation: 0.85,
                        hot: true,
                        clipped: false,
                    }
                } else if r.id == grp_id {
                    RackMeter {
                        modulators: Default::default(),
                        rack: RackRef::Rack(r.id),
                        input_peak: [db_to_lin(1.8), db_to_lin(1.5)],
                        input_peak_hold: [db_to_lin(2.6), db_to_lin(2.2)],
                        output_peak: [db_to_lin(2.1), db_to_lin(1.7)],
                        output_peak_hold: [db_to_lin(2.4), db_to_lin(2.0)],
                        output_rms: [db_to_lin(-2.0), db_to_lin(-2.4)],
                        stereo_correlation: 0.74,
                        hot: true,
                        clipped: false,
                    }
                } else if r.id == ch1_id {
                    RackMeter {
                        modulators: Default::default(),
                        rack: RackRef::Rack(r.id),
                        input_peak: [db_to_lin(-3.0), db_to_lin(-3.6)],
                        input_peak_hold: [db_to_lin(-1.4), db_to_lin(-2.0)],
                        output_peak: [db_to_lin(-5.2), db_to_lin(-5.8)],
                        output_peak_hold: [db_to_lin(-3.6), db_to_lin(-4.2)],
                        output_rms: [db_to_lin(-9.0), db_to_lin(-9.6)],
                        stereo_correlation: 0.65,
                        hot: false,
                        clipped: false,
                    }
                } else {
                    let db = -18.0 + ((idx * 7) % 14) as f32;
                    let lin = db_to_lin(db);
                    let hold = db_to_lin(db + 2.2);
                    RackMeter {
                        modulators: Default::default(),
                        rack: RackRef::Rack(r.id),
                        input_peak: [lin * 1.15, lin * 1.05],
                        input_peak_hold: [hold * 1.15, hold * 1.05],
                        output_peak: [lin, lin * 0.92],
                        output_peak_hold: [hold, hold * 0.92],
                        output_rms: [lin * 0.7, lin * 0.64],
                        stereo_correlation: 0.80,
                        hot: false,
                        clipped: false,
                    }
                };
                meters.push(meter);
            }
            meters
        };

        let mut snap_hot = AudioSnapshot {
            peak: db_to_lin(-0.8),
            peak_left: db_to_lin(-0.8),
            peak_right: db_to_lin(-1.1),
            rack_meters: build_meters(false),
            ..base_snap.clone()
        };
        snap_hot.set_effect_meter(strip_comp_id, 5.8, 9.4);
        snap_hot.set_effect_meter(grp_comp_id, 3.2, 6.7);
        snap_hot.set_effect_meter(master_lim_id, 3.4, 6.1);

        let mut snap_clip = AudioSnapshot {
            peak: db_to_lin(2.2),
            peak_left: db_to_lin(2.2),
            peak_right: db_to_lin(1.9),
            rack_meters: build_meters(true),
            ..base_snap
        };
        snap_clip.set_effect_meter(strip_comp_id, 5.8, 9.4);
        snap_clip.set_effect_meter(grp_comp_id, 3.2, 6.7);
        snap_clip.set_effect_meter(master_lim_id, 1.2, 4.8);

        project.validate().expect("float metering fixture");
        let mut app = App::new_in_memory(project, demo_path).unwrap();

        // 1. Zoomed Mixer HOT vs Unzoomed Master !CLIP
        app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let px_zoom_hot = render_checked(
            gpu,
            "mixer-01-zoomed-hot-dark.png",
            &app.frame_view(&snap_hot, STATUS),
            &dark,
            0.25,
        );
        if app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let px_clip = render_checked(
            gpu,
            "mixer-02-master-clip-dark.png",
            &app.frame_view(&snap_clip, STATUS),
            &dark,
            0.25,
        );
        assert_ne!(px_zoom_hot, px_clip);

        // 2. Smooth console scroll with `<` and `>` rails beside pinned Master + 3-row detail (Dark & Light)
        let mid_rack = app.controls().mixer_racks().nth(5).unwrap();
        use cadence_core::mixer::EffectKindTag::{Chorus, Drive, Eq, Filter};
        for kind in [Eq, Filter, Drive, Chorus] {
            app.author(cadence_app::RackOp::AddEffect {
                rack: mid_rack,
                kind,
            })
            .unwrap();
        }
        app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(mid_rack))
            .unwrap();
        gpu.resize(1100, 660);
        cadence_gui::layout::apply_pane_metrics(
            &mut app,
            cadence_gui::display::Rect::new(0.0, 0.0, gpu.width() as f32, gpu.height() as f32),
        );
        app.view(ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Mixer),
            delta_x: 2.0,
            delta_y: 0.0,
        })
        .unwrap();
        let fv_scrolled = app.frame_view(&snap_hot, STATUS);
        assert!(fv_scrolled.decks.iter().any(|deck| {
            deck.focused
                && matches!(&deck.view, DeckView::Mixer(mixer)
                if mixer.bank_scroll > 0 && mixer.racks[mixer.selected_index].rack == mid_rack)
        }));
        let px_scr_dark = render_checked(
            gpu,
            "mixer-03-scrolled-pinned-master-dark.png",
            &fv_scrolled,
            &dark,
            0.25,
        );
        let px_scr_light = render_checked(
            gpu,
            "mixer-04-scrolled-pinned-master-light.png",
            &fv_scrolled,
            &light,
            0.20,
        );
        assert_ne!(px_scr_dark, px_scr_light);
        gpu.resize(DEFAULT_W, DEFAULT_H);

        // 3. Top-bar DSP CPU pill (nominal & overload) + compact stereo meter + Arrange lane meters
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.view(cadence_app::ViewOp::set_monitor(false)).unwrap();
        app.apply_config(cadence_core::config::UserConfig {
            show_arrange_lane_meters: true,
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        let snap_compact = AudioSnapshot {
            health: AudioHealth {
                cpu_load: 0.18,
                peak_cpu_load: 0.34,
                overloaded: false,
                failed: false,
                xrun_count: 0,
                ..Default::default()
            },
            ..snap_hot.clone()
        };
        let fv_compact = app.frame_view(&snap_compact, STATUS);
        assert!(fv_compact.chrome.show_compact_meter);
        let px_compact_dark = render_checked(
            gpu,
            "mixer-05-compact-chrome-lane-meters-dark.png",
            &fv_compact,
            &dark,
            0.20,
        );
        render_checked(
            gpu,
            "mixer-06-compact-chrome-lane-meters-light.png",
            &fv_compact,
            &light,
            0.20,
        );

        let snap_warn = AudioSnapshot {
            health: AudioHealth {
                cpu_load: 0.88,
                peak_cpu_load: 0.96,
                overloaded: true,
                failed: false,
                xrun_count: 2,
                ..Default::default()
            },
            ..snap_clip
        };
        let px_warn = render_checked(
            gpu,
            "mixer-07-chrome-cpu-overload-clip.png",
            &app.frame_view(&snap_warn, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_compact_dark, px_warn);

        // 4. Automated OutPan + OutGain ghost markers + focusable strip rows (Fader / Pan / Insert)
        let mut auto_proj = Project::demo();
        let mut next = auto_proj.max_id() + 1;
        let rack_ids: Vec<u64> = auto_proj.racks.iter().take(4).map(|r| r.id).collect();
        for (idx, rack_id) in rack_ids.iter().copied().enumerate() {
            if let Some(r) = auto_proj.rack_mut(rack_id) {
                if idx < 2 {
                    r.set_out_gain(0.90).unwrap();
                    r.set_out_pan(if idx == 0 { -0.25 } else { 0.30 }).unwrap();
                }
            }
            let pan_pat = next;
            next += 1;
            let pan_mod = next;
            next += 1;
            let target_pan = [0.14, 0.86, 0.28, 0.74][idx];
            auto_proj.nodes.push(Node::named(
                pan_pat,
                format!("Auto Pan {}", idx + 1),
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: 32,
                    mode: ValueMode::Ramp,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.5,
                        },
                        ValuePoint {
                            step: 12,
                            value: target_pan,
                        },
                        ValuePoint {
                            step: 24,
                            value: 1.0 - target_pan,
                        },
                    ],
                },
            ));
            auto_proj.modulations.push(Modulation {
                id: pan_mod,
                name: format!("Rack{} Pan", idx + 1),
                target: ParamRef::Out {
                    rack: RackRef::Rack(rack_id),
                    param: OutParam::Pan,
                },
                node: pan_pat,
            });
        }
        for (idx, rack_id) in rack_ids.iter().copied().take(2).enumerate() {
            let g_pat = next;
            next += 1;
            let g_mod = next;
            next += 1;
            auto_proj.nodes.push(Node::named(
                g_pat,
                format!("Auto Ride {}", idx + 1),
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: 32,
                    mode: ValueMode::Ramp,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.25,
                        },
                        ValuePoint {
                            step: 12,
                            value: if idx == 0 { 0.42 } else { 0.68 },
                        },
                        ValuePoint {
                            step: 24,
                            value: 0.95,
                        },
                    ],
                },
            ));
            auto_proj.modulations.push(Modulation {
                id: g_mod,
                name: format!("Rack{} Gain", idx + 1),
                target: ParamRef::Out {
                    rack: RackRef::Rack(rack_id),
                    param: OutParam::Gain,
                },
                node: g_pat,
            });
        }
        let mut auto_app = App::new_in_memory(auto_proj, "mixer-auto.json".into()).unwrap();
        let audio_id = auto_app.document().project().racks[0].id;
        auto_app
            .author(cadence_app::RackOp::AddEffect {
                rack: RackRef::Rack(audio_id),
                kind: cadence_core::mixer::EffectKindTag::Filter,
            })
            .unwrap();
        let auto_snap = build_snapshot(auto_app.document().project(), 12);

        auto_app
            .studio(StudioCommand::GoDeck(DeckKind::Mixer))
            .unwrap();
        if !auto_app.layout().zoomed() {
            auto_app
                .studio(cadence_app::StudioCommand::ToggleZoom)
                .unwrap();
        }
        auto_app
            .pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
                RackRef::Rack(rack_ids[0]),
            ))
            .unwrap();
        let fv_fader = auto_app.frame_view(&auto_snap, STATUS);
        let mv = fv_fader
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Mixer(m) => Some(m),
                _ => None,
            })
            .expect("MixerDeckView");
        assert_eq!(mv.focused_slot, MixerSlot::Fader);
        assert!(
            mv.racks
                .iter()
                .filter(|c| c.effective_pan.is_some())
                .count()
                >= 4
        );
        let px_fader = render_checked(
            gpu,
            "mixer-08-automated-pan-fader-dark.png",
            &fv_fader,
            &dark,
            0.25,
        );

        auto_app
            .view(cadence_app::Cursor::Mixer(MixerSlot::Pan))
            .unwrap();
        auto_app
            .author(cadence_app::ParamOp::SetParam {
                address: ParamRef::Out {
                    rack: RackRef::Rack(rack_ids[0]),
                    param: OutParam::Pan,
                },
                value: 0.475,
            })
            .unwrap();
        let fv_pan = auto_app.frame_view(&auto_snap, STATUS);
        assert!(fv_pan.decks.iter().any(|d| matches!(
            &d.view,
            DeckView::Mixer(m) if m.focused_slot == MixerSlot::Pan
        )));
        let px_pan = render_checked(gpu, "mixer-09-focused-pan-dark.png", &fv_pan, &dark, 0.25);
        assert!(frame_diff_ratio(&px_fader, &px_pan) > 0.002);
        render_checked(gpu, "mixer-10-focused-pan-light.png", &fv_pan, &light, 0.20);

        auto_app
            .view(cadence_app::Cursor::Mixer(MixerSlot::Insert(0)))
            .unwrap();
        let fv_ins = auto_app.frame_view(&auto_snap, STATUS);
        assert!(fv_ins.decks.iter().any(|d| matches!(
            &d.view,
            DeckView::Mixer(m) if m.focused_slot == MixerSlot::Insert(0)
        )));
        render_checked(
            gpu,
            "mixer-11-focused-insert-dark.png",
            &fv_ins,
            &dark,
            0.25,
        );

        // 5. Compact bottom Output monitor strip + 3-button dirty Confirm dialog.
        auto_app
            .view(cadence_app::ViewOp::set_monitor(true))
            .unwrap();
        let fv_out = auto_app.frame_view(&auto_snap, STATUS);
        render_checked(gpu, "output-compact-strip-dark.png", &fv_out, &dark, 0.20);
        let _ = auto_app.studio(cadence_app::StudioCommand::Quit).unwrap();
        let fv_confirm = auto_app.frame_view(&auto_snap, STATUS);
        let Some(cadence_app::view::OverlayView::Confirm { buttons, .. }) = &fv_confirm.overlay
        else {
            panic!("expected dirty Quit Confirm overlay");
        };
        let confirm_buttons: Vec<(&str, &str)> = buttons
            .iter()
            .map(|b| (b.label.as_str(), b.shortcut.as_str()))
            .collect();
        assert_eq!(
            confirm_buttons,
            vec![
                ("Save & Quit", "S"),
                ("Discard & Quit", "Y/Enter"),
                ("Cancel", "Esc"),
            ]
        );
        let confirm_dl = cadence_gui::decks::build_display_list(
            &fv_confirm,
            DEFAULT_W as f32,
            DEFAULT_H as f32,
            1.0,
            &dark,
        );
        for (idx, button) in buttons.iter().enumerate() {
            assert!(
                confirm_dl
                    .hits()
                    .find_target(cadence_gui::hit::HitTarget::Overlay(
                        cadence_gui::hit::OverlayHit::ActionButton(idx)
                    ))
                    .is_some(),
                "missing Confirm ActionButton({idx})"
            );
            assert!(
                confirm_dl
                    .text_runs()
                    .any(|r| r.text.contains(button.label.as_str())),
                "missing Confirm button label '{}'",
                button.label
            );
            assert!(
                confirm_dl
                    .text_runs()
                    .any(|r| r.text.contains(button.shortcut.as_str())),
                "missing Confirm button shortcut '{}'",
                button.shortcut
            );
        }
        render_checked(
            gpu,
            "confirm-3button-dirty-dark.png",
            &fv_confirm,
            &dark,
            0.15,
        );
        render_checked(
            gpu,
            "confirm-3button-dirty-light.png",
            &fv_confirm,
            &light,
            0.15,
        );
        let mut fv_confirm_85 = fv_confirm.clone();
        fv_confirm_85.chrome.ui_scale = 0.85;
        render_checked(
            gpu,
            "confirm-3button-dirty-85-dark.png",
            &fv_confirm_85,
            &dark,
            0.15,
        );
        let mut fv_confirm_150 = fv_confirm.clone();
        fv_confirm_150.chrome.ui_scale = 1.50;
        render_checked(
            gpu,
            "confirm-3button-dirty-150-dark.png",
            &fv_confirm_150,
            &dark,
            0.15,
        );

        // 6. Mixer bottom FL-style routing gutter with Bus, Aux Send, and Sidechain Duck links.
        let (mut route_proj, route_path) = build_showcase_project();
        let next = route_proj.max_id() + 1;
        let grp_id = next;
        let ret_id = next + 1;
        let duck_id = next + 2;
        route_proj.racks.push(Rack::bus(grp_id, "Synth Bus"));
        route_proj
            .racks
            .push(Rack::return_rack(ret_id, "Hall Verb"));
        let ch0_id = route_proj.racks[0].id;
        route_proj.racks[0]
            .set_output(RackRef::Rack(grp_id))
            .unwrap();
        route_proj.racks[0]
            .add_send(RackSend::new(ret_id, 0.42).unwrap())
            .unwrap();
        if let Some(r1) = route_proj.racks.get_mut(1) {
            r1.set_output(RackRef::Rack(grp_id)).unwrap();
            r1.add_send(RackSend::new(ret_id, 0.28).unwrap()).unwrap();
        }
        let source_lane = route_proj.lanes[0].id;
        route_proj.ducks.push(
            cadence_core::mixer::Duck::new(
                duck_id,
                "Pump",
                source_lane,
                RackRef::Rack(grp_id),
                0.55,
                140.0,
            )
            .unwrap(),
        );
        let mut route_app = App::new_in_memory(route_proj, route_path).unwrap();
        route_app
            .view(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
                cadence_app::layout::WorkspacePreset::Mix,
            ))
            .unwrap();
        route_app
            .pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
                RackRef::Rack(ch0_id),
            ))
            .unwrap();
        if !route_app.layout().zoomed() {
            route_app
                .studio(cadence_app::StudioCommand::ToggleZoom)
                .unwrap();
        }
        let route_snap = build_snapshot(route_app.document().project(), 24);
        let fv_route = route_app.frame_view(&route_snap, STATUS);
        let px_rd = render_checked(gpu, "mixer-routing-gutter-dark.png", &fv_route, &dark, 0.18);
        let px_rl = render_checked(
            gpu,
            "mixer-routing-gutter-light.png",
            &fv_route,
            &light,
            0.18,
        );
        assert_ne!(px_rd, px_rl);
    });
}

#[test]
fn mixer_hover_and_focus_share_one_control_frame() {
    use cadence_app::pointer::MixerOp;
    use cadence_gui::decks::populate_display_list;
    use cadence_gui::display::DisplayList;
    use cadence_gui::hit::{HitTarget, MixerHit};
    use cadence_gui::pointer::{PointerController, PointerEvent, PointerMods};

    const WIDTH: u32 = 900;
    const HEIGHT: u32 = 640;
    let (project, path) = build_showcase_project();
    let rack = RackRef::Rack(project.racks[0].id);
    let snapshot = build_snapshot(&project, 24);
    let mut app = App::new_in_memory(project, path).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    app.pointer_mixer(MixerOp::SelectMixerRack(rack)).unwrap();

    with_gpu(WIDTH, HEIGHT, |gpu| {
        let mut dl = DisplayList::new(WIDTH as f32, HEIGHT as f32, 1.0);
        for (name, theme) in [
            ("dark", Theme::cadence_dark()),
            ("light", Theme::studio_light()),
        ] {
            for percent in [85, 100, 150] {
                for (part, target, slot, other) in [
                    (
                        "fader",
                        MixerHit::Fader(rack),
                        MixerSlot::Fader,
                        MixerSlot::Pan,
                    ),
                    ("pan", MixerHit::Pan(rack), MixerSlot::Pan, MixerSlot::Fader),
                ] {
                    let mut halo = None;
                    for active in [other, slot] {
                        app.view(cadence_app::Cursor::Mixer(active)).unwrap();
                        let mut frame = app.frame_view(&snapshot, STATUS);
                        frame.chrome.ui_scale = percent as f32 / 100.0;
                        let scaled = populate_display_list(
                            &mut dl,
                            &frame,
                            WIDTH as f32,
                            HEIGHT as f32,
                            1.0,
                            &theme,
                        );
                        let bounds = dl
                            .hits()
                            .find_target(HitTarget::Mixer(target))
                            .unwrap()
                            .bounds;
                        let [mut x, mut y] = bounds.center();
                        // The pointer may be within the hit padding, outside the track.
                        if slot == MixerSlot::Fader {
                            x = bounds.x + 1.0;
                        } else {
                            y = bounds.y + 0.1;
                        }
                        let mut pointer = PointerController::new();
                        let moved = pointer.handle_event(
                            PointerEvent::Move {
                                x,
                                y,
                                mods: PointerMods::default(),
                            },
                            &mut app,
                            &frame,
                            dl.hits(),
                        );
                        assert_eq!(moved.hovered, Some(HitTarget::Mixer(target)));
                        let start = dl.base_float.quads.len();
                        pointer.draw_pointer_overlays(&mut dl, &scaled);
                        let [highlight] = &dl.base_float.quads[start..] else {
                            panic!("expected one control highlight")
                        };
                        let geometry = (highlight.rect, highlight.params[0]);
                        if active == other {
                            assert!(highlight.params[1] > 0.0);
                            halo = Some(geometry);
                            continue;
                        }
                        assert_eq!(halo, Some(geometry));
                        assert_eq!(highlight.params[1], 0.0, "already focused");
                        assert_eq!(
                            dl.base
                                .quads
                                .iter()
                                .filter(|q| (q.rect, q.params[0]) == geometry && q.params[1] > 0.0)
                                .count(),
                            1
                        );
                        let rgba = gpu.render_display_list_rgba8(&dl, &scaled).unwrap();
                        crate::common::maybe_save_png(
                            &format!("mixer-{part}-hover-{name}-{percent}.png"),
                            WIDTH,
                            HEIGHT,
                            &rgba,
                        );
                    }
                }
            }
        }
    });
}
