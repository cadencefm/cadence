use crate::common::{
    build_showcase_project, build_snapshot, rack_id_named, render_checked, repo_root, with_gpu,
    write_test_wav, TempTestDir, DEFAULT_H, DEFAULT_W, STATUS,
};
use cadence_app::view::{DeckView, ModuleVisualView, OverlayView, RackLensVisualView, RackTab};
use cadence_app::workflow::SoundChoice;
use cadence_app::App;
use cadence_app::StudioCommand;
use cadence_core::config::ThemeId;
use cadence_core::dsp::EnvMode;
use cadence_core::material::{Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit};
use cadence_core::mixer::{
    CompressorPatch, DriveMode, DrivePatch, EffectDevice, EffectKind, EqPatch, LimiterPatch,
    RackRef, RackRole,
};
use cadence_core::music::parse_root_midi;
use cadence_core::params::{InstrumentParam, ParamRef, ValueMode};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterMode, FilterModule, InPort, LfoModule, LfoShape, LoFiModule,
    ModuleKind, ModuleParam, NoiseColor, NoiseModule, OutModule, PanelPin, PatchCable,
    PitchTracking, RackModule, RackPatch, RackPatchSpec, RackTemplate, RackZone, RackZoneSpec,
    ResonatorMode, ResonatorModule, SamplerModule, TriggerMode, VcaModule, VcoModule, Waveform,
};
use cadence_core::runtime::MidiMessage;
use cadence_core::sampler::{SampleLibrary, SampleLoopMode};
use cadence_gui::decks::build_display_list;
use cadence_gui::theme::Theme;

/// Showcase Eurorack modular Rack containing all 11 module kinds + a feedback `z-1` cable.
fn build_full_modular_rack(sample_rel_path: &str) -> RackPatch {
    let zone = RackZone::from_spec(RackZoneSpec {
        id: 1,
        name: "Lead Voice".into(),
        modules: vec![
            RackModule::new(
                1,
                "VCO 1",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    tune_semitones: 0.0,
                    fine_cents: 0.0,
                    pulse_width: 0.5,
                    phase_deg: 0.0,
                    level: 0.9,
                    unison_voices: 3,
                    unison_detune_cents: 16.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "FM Mod",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    tune_semitones: 12.0,
                    level: 0.7,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Brass Smp",
                ModuleKind::Sampler(SamplerModule {
                    path: Some(sample_rel_path.into()),
                    sample_start: 12000,
                    sample_end: 58000,
                    loop_mode: SampleLoopMode::Forward,
                    loop_start: 18000,
                    loop_end: 48000,
                    level: 0.75,
                    ..SamplerModule::default()
                }),
            ),
            RackModule::new(
                4,
                "Pink Air",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::Pink,
                    highpass_hz: 320.0,
                    lowpass_hz: 8200.0,
                    level: 0.25,
                }),
            ),
            RackModule::new(
                5,
                "Clap Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 1.5,
                    hold_ms: 4.0,
                    decay_ms: 140.0,
                    sustain: 0.0,
                    release_ms: 60.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 4,
                    burst_spacing_ms: 12.0,
                }),
            ),
            RackModule::new(
                6,
                "Sync LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Triangle,
                    rate_hz: 2.4,
                    sync: true,
                    division_steps: 4.0,
                    retrigger: true,
                    bipolar: true,
                }),
            ),
            RackModule::new(
                7,
                "Acid Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::AcidLowPass,
                    cutoff_hz: 1150.0,
                    resonance: 0.62,
                    drive: 0.25,
                    key_tracking: 0.4,
                    vel_amount: 0.2,
                    mix: 0.92,
                }),
            ),
            RackModule::new(
                8,
                "Fold Drive",
                ModuleKind::Drive(DriveModule {
                    mode: DriveMode::Fold,
                    drive: 0.68,
                    asymmetry: 0.35,
                    tone_hz: 9500.0,
                    output_db: -1.5,
                    mix: 0.85,
                }),
            ),
            RackModule::new(
                9,
                "Crush LoFi",
                ModuleKind::LoFi(LoFiModule {
                    bits: 3.5,
                    rate_hz: 8000.0,
                    mix: 0.90,
                }),
            ),
            RackModule::new(
                10,
                "Ring VCA",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 0.0,
                }),
            ),
            RackModule::new(
                12,
                "Bronze Plate",
                ModuleKind::Resonator(ResonatorModule {
                    mode: ResonatorMode::Plate,
                    pitch_tracking: PitchTracking::Fixed,
                    tune_semitones: 0.0,
                    fine_cents: 0.0,
                    fixed_hz: 520.0,
                    structure: 0.48,
                    decay_ms: 1_250.0,
                    brightness: 0.74,
                    position: 0.58,
                    mix: 0.80,
                }),
            ),
            RackModule::new(
                11,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: -1.2,
                    pan: -0.15,
                    spread: 0.35,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, 7, InPort::In, 0.90),
            PatchCable::new(2, 2, 1, InPort::FmIn, 0.45),
            PatchCable::new(3, 3, 7, InPort::In, 0.60),
            PatchCable::new(4, 4, 8, InPort::In, 0.22),
            PatchCable::new(5, 6, 1, InPort::PitchCv, 2.0),
            PatchCable::new(6, 5, 7, InPort::Cv, 2.5),
            PatchCable::new(7, 6, 5, InPort::TrigIn, 1.0),
            PatchCable::new(8, 7, 8, InPort::In, 1.0),
            PatchCable::new(9, 8, 9, InPort::In, 1.0),
            PatchCable::new(10, 9, 10, InPort::In, 1.0),
            PatchCable::new(11, 2, 10, InPort::Cv, 0.85),
            PatchCable::new(14, 10, 12, InPort::In, 0.85),
            PatchCable::new(12, 12, 11, InPort::In, 1.0),
            // Cycle back-edge rendered as dashed `z-1` feedback cable
            PatchCable::new(13, 8, 1, InPort::FmIn, -0.32),
        ],
        ..RackZoneSpec::default()
    })
    .unwrap();
    RackPatch::from_spec(RackPatchSpec {
        zones: vec![zone],
        cutoff_hz: 18_500.0,
        panel_pins: vec![
            PanelPin {
                label: "Cutoff".into(),
                target: InstrumentParam::Module {
                    zone: 1,
                    module: 7,
                    param: ModuleParam::Cutoff,
                },
            },
            PanelPin {
                label: "Res".into(),
                target: InstrumentParam::Module {
                    zone: 1,
                    module: 7,
                    param: ModuleParam::Resonance,
                },
            },
            PanelPin {
                label: "FM Depth".into(),
                target: InstrumentParam::Cable { zone: 1, cable: 2 },
            },
            PanelPin {
                label: "Drive".into(),
                target: InstrumentParam::Module {
                    zone: 1,
                    module: 8,
                    param: ModuleParam::Drive,
                },
            },
            PanelPin {
                label: "Bits".into(),
                target: InstrumentParam::Module {
                    zone: 1,
                    module: 9,
                    param: ModuleParam::Bits,
                },
            },
            PanelPin {
                label: "Out Gain".into(),
                target: InstrumentParam::Module {
                    zone: 1,
                    module: 11,
                    param: ModuleParam::GainDb,
                },
            },
        ],
        ..RackPatchSpec::default()
    })
    .unwrap()
}

#[test]
fn gpu_renders_rack_panel_all_modules_patchbay_and_midi_learn_badges() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let tmp = TempTestDir::new("rack-panel");
        let save_path = tmp.path().join("showcase.json");
        write_test_wav(&tmp.path().join("samples/brass-pad.wav"), 64_000, 48_000);
        let (mut project, _) = build_showcase_project();

        let rack0_id = project.voice_racks().next().unwrap().id;
        {
            let r0 = project.rack_mut(rack0_id).unwrap();
            r0.name = "Eurorack Lead".into();
            *r0.voice_patch_mut().unwrap() = build_full_modular_rack("samples/brass-pad.wav");
        }
        project
            .modulations
            .retain(|m| m.target.as_voice().map(|(id, _)| id) != Some(rack0_id));
        for m in &mut project.macros {
            m.bindings
                .retain(|b| b.target.as_voice().map(|(id, _)| id) != Some(rack0_id));
        }
        for s in &mut project.sections {
            s.values
                .retain(|(addr, _)| addr.as_voice().map(|(id, _)| id) != Some(rack0_id));
        }
        for inst in &mut project.instances {
            inst.values
                .retain(|(addr, _)| addr.as_voice().map(|(id, _)| id) != Some(rack0_id));
        }
        let curve_id = project.max_id() + 1;
        let mod_id = curve_id + 1;
        project.nodes.push(Node::named(
            curve_id,
            "FilterSweep",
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
                        step: 16,
                        value: 0.82,
                    },
                ],
            },
        ));
        project.modulations.push(Modulation {
            id: mod_id,
            name: "LeadSweep".into(),
            node: curve_id,
            target: ParamRef::from_voice(
                rack0_id,
                InstrumentParam::Module {
                    zone: 1,
                    module: 7,
                    param: ModuleParam::Cutoff,
                },
            ),
        });
        project.validate().expect("modular showcase validates");

        let snap = build_snapshot(&project, 16);
        let lib = SampleLibrary::from_roots_only(&[tmp.path().join("samples")], Some(&save_path));
        let mut app = crate::common::app_with_sample_library(project, save_path.clone(), lib);

        // 1. PinnedOverview (Dark & Light) + clean H/L Rack hints (no redundant `-/=`).
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack0_id)))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        app.view(cadence_app::Cursor::Panel(0)).unwrap();

        let fv_pinned = app.frame_view(&snap, STATUS);
        let iv_pinned = fv_pinned
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(iv) => Some(iv),
                _ => None,
            })
            .expect("RackLensView");
        match &iv_pinned.visual {
            RackLensVisualView::Voice(r) => match &r.visual {
                ModuleVisualView::PinnedOverview {
                    pin_count,
                    filter_mod_cutoff_norm,
                    ..
                } => {
                    assert_eq!(*pin_count, 6);
                    assert!(
                        filter_mod_cutoff_norm.is_some(),
                        "PinnedOverview Filter curve must display live modulated cutoff"
                    );
                }
                other => panic!("expected PinnedOverview, got {other:?}"),
            },
            other => panic!("expected Voice Rack, got {other:?}"),
        }
        let dl_pinned =
            build_display_list(&fv_pinned, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &dark);
        assert!(
            dl_pinned
                .hits()
                .entries()
                .iter()
                .any(|e| matches!(e.target, cadence_gui::hit::HitTarget::Rack(cadence_gui::hit::RackHit::FilterHandle { module_id: Some(_) }))),
            "Quick Strip per-module Filter card must emit direct-manipulation RackHit::FilterHandle"
        );
        assert!(!dl_pinned.base.texts.iter().any(|t| t.text.contains("H/L")));
        assert!(!dl_pinned.base.texts.iter().any(|t| t.text.contains("-/=")));

        let px_pinned_dark = render_checked(
            gpu,
            "rack-01-panel-pinned-dark.png",
            &fv_pinned,
            &dark,
            0.20,
        );
        let mut fv_pinned_light = fv_pinned;
        fv_pinned_light.chrome.theme = ThemeId::StudioLight;
        let px_pinned_light = render_checked(
            gpu,
            "rack-02-panel-pinned-light.png",
            &fv_pinned_light,
            &light,
            0.20,
        );
        assert_ne!(px_pinned_dark, px_pinned_light);

        // 2. All 11 module faceplates render distinctly (including FM-active VCO & Resonator).
        let module_cases: &[(&str, &str)] = &[
            ("VCO 1", "rack-03-panel-vco-fm.png"),
            ("Brass Smp", "rack-04-panel-sampler.png"),
            ("Pink Air", "rack-05-panel-noise.png"),
            ("Clap Env", "rack-06-panel-env-burst.png"),
            ("Sync LFO", "rack-07-panel-lfo.png"),
            ("Acid Filter", "rack-08-panel-filter-mod.png"),
            ("Fold Drive", "rack-09-panel-drive.png"),
            ("Crush LoFi", "rack-10-panel-lofi.png"),
            ("Ring VCA", "rack-11-panel-vca-ringmod.png"),
            ("Bronze Plate", "rack-12-panel-resonator.png"),
            ("Out", "rack-13-panel-out.png"),
        ];
        let mut prev_px = px_pinned_dark;
        for &(mod_name, file) in module_cases {
            let slot = {
                let probe = app.frame_view(&snap, STATUS);
                probe
                    .decks
                    .iter()
                    .find_map(|d| match &d.view {
                        DeckView::Rack(iv) => match &iv.visual {
                            RackLensVisualView::Voice(r) => {
                                r.modules.iter().position(|p| p.label == mod_name)
                            }
                            _ => None,
                        },
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("module pill '{mod_name}' missing"))
            };
            app.view(cadence_app::Cursor::Panel(slot)).unwrap();
            let fv = app.frame_view(&snap, STATUS);
            if mod_name == "VCO 1" {
                let is_fm = fv.decks.iter().any(|d| match &d.view {
                    DeckView::Rack(iv) => match &iv.visual {
                        RackLensVisualView::Voice(r) => matches!(
                            &r.visual,
                            ModuleVisualView::Vco { fm_active: true, label, curve, .. }
                                if label.contains("FM") && curve.len() >= 96
                        ),
                        _ => false,
                    },
                    _ => false,
                });
                assert!(is_fm, "VCO 1 must display active FM curve & FM label");
            }
            let px = render_checked(gpu, file, &fv, &dark, 0.20);
            assert_ne!(px, prev_px, "{file} must render distinctly from previous");
            prev_px = px;
        }

        // 3. Eurorack Patchbay with live module/cable activity + selected dashed `z-1` feedback cable (Dark & Light).
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        app.pointer_lens(
            crate::common::focused_source(&app)
                .sound(cadence_app::pointer::SoundOp::SelectRackCable(13)),
        )
        .unwrap();
        let mut pb_snap = snap.clone();
        if let Some((rack_id, zone_id)) = app.controls().visible_patchbay() {
            let mut tel = cadence_core::runtime::RackActivityTelemetry::for_zone(rack_id, zone_id);
            for (i, peak) in [
                0.88_f32, 0.72, 0.45, 0.92, 0.64, 0.78, 1.12, 0.56, 0.68, 0.74, 0.82,
            ]
            .into_iter()
            .enumerate()
            {
                tel.set_module_peak((i + 1) as u16, peak);
            }
            for (i, peak) in [
                0.84_f32, 0.66, 0.42, 0.75, 0.58, 0.88, 0.72, 0.61, 0.52, 0.79, 0.64, 0.70, 0.68,
            ]
            .into_iter()
            .enumerate()
            {
                tel.set_cable_peak((i + 1) as u16, peak);
            }
            pb_snap.set_rack_activity(tel);
        }
        let fv_pb = app.frame_view(&pb_snap, STATUS);
        let dl_pb = build_display_list(&fv_pb, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &dark);
        assert!(
            dl_pb.base.texts.iter().any(|t| t.text.contains("z-1")),
            "Patchbay must display ASCII z-1 feedback indicator"
        );
        match &fv_pb
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(iv) => Some(iv),
                _ => None,
            })
            .expect("Patchbay RackLensView")
            .visual
        {
            RackLensVisualView::Voice(r) => {
                assert_eq!(r.active_tab, RackTab::Patchbay);
                assert!(r.patchbay.has_feedback);
                assert_eq!(r.patchbay.feedback_badge, "z-1");
                assert!(r.patchbay.cables.iter().any(|c| c.feedback && c.selected));
                assert!(
                    r.patchbay.nodes.iter().any(|n| n.activity > 0.5)
                        && r.patchbay.cables.iter().any(|c| c.activity > 0.5),
                    "Patchbay view must surface live module and cable activity peaks"
                );
            }
            other => panic!("expected Voice Rack Patchbay, got {other:?}"),
        }
        let px_pb_dark = render_checked(gpu, "rack-14-patchbay-dark.png", &fv_pb, &dark, 0.20);
        let mut fv_pb_light = fv_pb;
        fv_pb_light.chrome.theme = ThemeId::StudioLight;
        let px_pb_light = render_checked(
            gpu,
            "rack-15-patchbay-light.png",
            &fv_pb_light,
            &light,
            0.20,
        );
        assert_ne!(px_pb_dark, px_pb_light);

        // 4. Rack Deck with live `[M1·CC86]` badges + armed `[LEARN…]` pill (`M`).
        let (midi_proj, midi_path) = build_showcase_project();
        let mut midi_app = App::new_in_memory(midi_proj, midi_path).unwrap();
        midi_app
            .hardware(cadence_app::HardwareOp::SetMidiProfile {
                profile: "minilab3_daw".into(),
            })
            .unwrap();
        midi_app
            .apply_config(cadence_core::config::UserConfig {
                midi_pickup: false,
                show_output_monitor: midi_app.editor().workspace().monitor_visible(),
                ..midi_app.config().clone()
            })
            .unwrap();
        midi_app.set_config_persist_on_change(false);
        let _ = midi_app.hardware(MidiMessage::Control {
            channel: 0,
            controller: 86,
            value: 92,
        });
        let _ = midi_app.hardware(MidiMessage::Control {
            channel: 0,
            controller: 87,
            value: 74,
        });
        let anthem_id = rack_id_named(&midi_app, "Anthem Lead");
        midi_app
            .studio(StudioCommand::OpenRack(RackRef::Rack(anthem_id)))
            .unwrap();
        midi_app
            .studio(cadence_app::StudioCommand::MidiLearn)
            .unwrap();
        render_checked(
            gpu,
            "rack-16-midi-learn-badges.png",
            &midi_app.frame_view(&snap, STATUS),
            &dark,
            0.25,
        );
    });
}

#[test]
fn gpu_renders_rack_zones_tr909_full_keyboard_and_preset_browser() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let tmp = TempTestDir::new("rack-zones");
        let save_path = tmp.path().join("project.json");
        write_test_wav(&tmp.path().join("samples/synth-kick.wav"), 4_410, 44_100);
        let lib = SampleLibrary::from_prefixed_roots(
            &[(Some("factory-samples"), repo_root().join("factory-samples"))],
            Some(&save_path),
            true,
        );
        let mut app = crate::common::app_with_sample_library(Project::demo(), save_path, lib);
        app.session(cadence_app::SessionOp::SupplyPresets(
            cadence_formats::presets::discover_from_roots(&[repo_root().join("presets")]),
        ))
        .unwrap();

        // 1. Multi-zone TR-909 kit (Split + Zoomed Dark & Light).
        app.author(cadence_app::RackOp::CreateRack {
            name: "Kit909".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Preset("tr-909".into())),
        })
        .unwrap();
        let kit_id = rack_id_named(&app, "Kit909");
        app.studio(StudioCommand::OpenRack(RackRef::Rack(kit_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        app.view(cadence_app::ViewOp::ZoneSelect {
            rack: Some(kit_id),
            zone: "CH".into(),
        })
        .unwrap();
        let kit_snap = build_snapshot(app.document().project(), 16);

        let px_split = render_checked(
            gpu,
            "rack-17-zones-tr909-split.png",
            &app.frame_view(&kit_snap, STATUS),
            &dark,
            0.20,
        );
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_z = app.frame_view(&kit_snap, STATUS);
        match &fv_z
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(iv) => Some(iv),
                _ => None,
            })
            .expect("Zones RackLensView")
            .visual
        {
            RackLensVisualView::Voice(r) => {
                assert_eq!(r.active_tab, RackTab::Zones);
                assert!(r.zone_count >= 8, "TR-909 kit should have >= 8 zones");
                assert!(r.zones.iter().any(|z| z.selected && z.name == "CH"));
            }
            other => panic!("expected Voice Rack Zones, got {other:?}"),
        }
        let px_z_dark = render_checked(gpu, "rack-18-zones-tr909-dark.png", &fv_z, &dark, 0.20);
        let mut fv_z_light = fv_z;
        fv_z_light.chrome.theme = ThemeId::StudioLight;
        let px_z_light = render_checked(
            gpu,
            "rack-19-zones-tr909-light.png",
            &fv_z_light,
            &light,
            0.20,
        );
        assert_ne!(px_split, px_z_dark);
        assert_ne!(px_z_dark, px_z_light);

        // 2. Full-keyboard (0..127) overlapping velocity + key split voice rack (Dark & Light).
        app.author(cadence_app::RackOp::CreateRack {
            name: "FullKeys".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(RackTemplate::Synth)),
        })
        .unwrap();
        let fk_id = rack_id_named(&app, "FullKeys");
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        app.author(cadence_app::RackOp::ZoneRename {
            rack: Some(fk_id),
            name: "WarmPad".into(),
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetRange {
            rack: Some(fk_id),
            low_midi: 0,
            high_midi: 127,
            root_midi: Some(60),
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetVelocity {
            rack: Some(fk_id),
            low_vel: 0.0,
            high_vel: 0.55,
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneAdd {
            rack: Some(fk_id),
            name: Some("SubBass".into()),
            midi: Some(36),
            sample_path: None,
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetRange {
            rack: Some(fk_id),
            low_midi: parse_root_midi("C0").unwrap(),
            high_midi: parse_root_midi("B2").unwrap(),
            root_midi: Some(36),
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetVelocity {
            rack: Some(fk_id),
            low_vel: 0.50,
            high_vel: 1.0,
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneAdd {
            rack: Some(fk_id),
            name: Some("LeadKeys".into()),
            midi: Some(60),
            sample_path: None,
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetRange {
            rack: Some(fk_id),
            low_midi: parse_root_midi("C3").unwrap(),
            high_midi: parse_root_midi("B5").unwrap(),
            root_midi: Some(60),
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetVelocity {
            rack: Some(fk_id),
            low_vel: 0.55,
            high_vel: 1.0,
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneAdd {
            rack: Some(fk_id),
            name: Some("AirBell".into()),
            midi: Some(96),
            sample_path: Some("samples/synth-kick.wav".into()),
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetRange {
            rack: Some(fk_id),
            low_midi: parse_root_midi("C6").unwrap(),
            high_midi: parse_root_midi("G9").unwrap(),
            root_midi: Some(96),
        })
        .unwrap();
        app.author(cadence_app::RackOp::ZoneSetVelocity {
            rack: Some(fk_id),
            low_vel: 0.40,
            high_vel: 1.0,
        })
        .unwrap();
        app.view(cadence_app::ViewOp::ZoneSelect {
            rack: Some(fk_id),
            zone: "LeadKeys".into(),
        })
        .unwrap();

        let fv_full = app.frame_view(&kit_snap, STATUS);
        let px_full_dark = render_checked(
            gpu,
            "rack-20-zones-full-keyboard-dark.png",
            &fv_full,
            &dark,
            0.25,
        );
        let px_full_light = render_checked(
            gpu,
            "rack-21-zones-full-keyboard-light.png",
            &fv_full,
            &light,
            0.25,
        );
        assert_ne!(px_full_dark, px_full_light);

        // 2b. Multi-zone Kit on `Panel`: Zone Bar + Kit Zone Macro Card Grid (with M/S states) -> 1-click Zone Circuit (with BYP module).
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        app.pointer_lens(
            crate::common::focused_source(&app)
                .sound(cadence_app::pointer::SoundOp::ToggleRackKitGrid),
        )
        .unwrap();
        let fv_kit_grid = app.frame_view(&kit_snap, STATUS);
        render_checked(
            gpu,
            "rack-25-kit-zone-macro-grid-dark.png",
            &fv_kit_grid,
            &dark,
            0.20,
        );
        app.pointer_lens(
            crate::common::focused_source(&app)
                .sound(cadence_app::pointer::SoundOp::ToggleRackZoneMuted { zone_index: 0 }),
        )
        .unwrap();
        app.pointer_lens(
            crate::common::focused_source(&app)
                .sound(cadence_app::pointer::SoundOp::ToggleRackZoneSolo { zone_index: 1 }),
        )
        .unwrap();
        let fv_kit_ms_dark = app.frame_view(&kit_snap, STATUS);
        let px_kit_ms_dark = render_checked(
            gpu,
            "rack-27-kit-zone-mute-solo-dark.png",
            &fv_kit_ms_dark,
            &dark,
            0.20,
        );
        let mut fv_kit_ms_light = fv_kit_ms_dark;
        fv_kit_ms_light.chrome.theme = ThemeId::StudioLight;
        let px_kit_ms_light = render_checked(
            gpu,
            "rack-28-kit-zone-mute-solo-light.png",
            &fv_kit_ms_light,
            &light,
            0.20,
        );
        assert_ne!(px_kit_ms_dark, px_kit_ms_light);
        // Reset mute/solo and drill into zone 0 circuit with one bypassed module for inspection.
        app.pointer_lens(
            crate::common::focused_source(&app)
                .sound(cadence_app::pointer::SoundOp::ToggleRackZoneMuted { zone_index: 0 }),
        )
        .unwrap();
        app.pointer_lens(
            crate::common::focused_source(&app)
                .sound(cadence_app::pointer::SoundOp::ToggleRackZoneSolo { zone_index: 1 }),
        )
        .unwrap();
        app.pointer_lens(
            crate::common::focused_source(&app)
                .sound(cadence_app::pointer::SoundOp::SelectRackKitZone(0)),
        )
        .unwrap();
        let first_mod_id = app
            .document()
            .project()
            .voice_patch(fk_id)
            .unwrap()
            .first_zone()
            .modules()[0]
            .id;
        app.pointer_lens(crate::common::focused_source(&app).sound(
            cadence_app::pointer::SoundOp::ToggleRackModuleBypass {
                module_id: first_mod_id,
            },
        ))
        .unwrap();
        let fv_kit_circuit = app.frame_view(&kit_snap, STATUS);
        render_checked(
            gpu,
            "rack-26-kit-zone-circuit-dark.png",
            &fv_kit_circuit,
            &dark,
            0.20,
        );
        app.pointer_lens(crate::common::focused_source(&app).sound(
            cadence_app::pointer::SoundOp::ToggleRackModuleBypass {
                module_id: first_mod_id,
            },
        ))
        .unwrap();

        // 3. Preset Browser with all 6 category filter pills (`All..Modular`, Dark & Light).
        app.studio(cadence_app::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        app.press_keys(["Right"]).unwrap();
        let fv_pres = app.frame_view(&kit_snap, STATUS);
        match &fv_pres.overlay {
            Some(OverlayView::PresetBrowser(pb)) => {
                assert_eq!(pb.engine_label, "RACK");
                assert_eq!(pb.active_category, "Synth");
                assert_eq!(pb.categories.len(), 6);
            }
            other => panic!("expected PresetBrowser overlay, got {other:?}"),
        }
        let px_pres_dark = render_checked(
            gpu,
            "rack-22-preset-browser-dark.png",
            &fv_pres,
            &dark,
            0.20,
        );
        let mut fv_pres_light = fv_pres;
        fv_pres_light.chrome.theme = ThemeId::StudioLight;
        let px_pres_light = render_checked(
            gpu,
            "rack-23-preset-browser-light.png",
            &fv_pres_light,
            &light,
            0.20,
        );
        assert_ne!(px_pres_dark, px_pres_light);

        // 4. Empty Arrange + Bank clickable `[+ Create]` pills and narrow split-pane unassigned Sampler Quick card.
        let mut empty_app =
            App::new_in_memory(Project::empty(), tmp.path().join("empty_studio.json")).unwrap();
        let empty_snap = cadence_core::runtime::AudioSnapshot::default();
        empty_app
            .studio(StudioCommand::GoDeck(cadence_app::DeckKind::Arrange))
            .unwrap();
        let fv_empty = empty_app.frame_view(&empty_snap, STATUS);
        let _ = render_checked(
            gpu,
            "empty-01-arrange-bank-create-pills.png",
            &fv_empty,
            &dark,
            0.05,
        );

        let mut smp_rack = RackPatch::default_synth();
        smp_rack
            .try_edit_zone_at(0, |z| {
                let mut modules = z.modules().to_vec();
                let cables = z.cables().to_vec();
                modules[0] =
                    RackModule::new(1, "Drum Smp", ModuleKind::Sampler(SamplerModule::default()));
                z.replace_graph(modules, cables)
            })
            .unwrap();
        smp_rack.clear_panel_pins();
        empty_app
            .author(cadence_app::RackOp::CreateRack {
                name: "Split Sampler".into(),
                role: RackRole::Voice,
                sound: Some(cadence_app::workflow::SoundChoice::Template(
                    cadence_core::rack::RackTemplate::Sampler,
                )),
            })
            .unwrap();
        let smp_rack_id = empty_app.document().project().racks[0].id;
        empty_app
            .author(cadence_app::RackOp::SetRackPatch {
                rack: smp_rack_id,
                patch: smp_rack,
            })
            .unwrap();
        empty_app
            .studio(StudioCommand::OpenRack(RackRef::Rack(smp_rack_id)))
            .unwrap();
        empty_app
            .studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        empty_app.view(cadence_app::Cursor::Panel(0)).unwrap();
        let fv_smp_split = empty_app.frame_view(&empty_snap, STATUS);
        let _ = render_checked(
            gpu,
            "rack-24-unassigned-sampler-quick-split.png",
            &fv_smp_split,
            &dark,
            0.12,
        );
    });
}

#[test]
fn gpu_renders_bus_and_master_sound_rack_chain_meter_and_controls() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let (mut project, path) = build_showcase_project();

        let bus_id = project
            .racks
            .iter()
            .find(|r| r.role() == RackRole::Bus)
            .expect("Music bus rack")
            .id;

        let mut next_id = project.max_id() + 1;
        let mut alloc = || {
            let id = next_id;
            next_id += 1;
            id
        };

        let bus_eq_id = alloc();
        let bus_comp_id = alloc();
        let bus_drive_id = alloc();
        if let Some(bus) = project.rack_mut(bus_id) {
            bus.chain = vec![
                EffectDevice {
                    id: bus_eq_id,
                    name: "Bus Sculpt EQ".into(),
                    bypassed: false,
                    kind: EffectKind::Eq(EqPatch {
                        hpf_hz: 36.0,
                        low_db: 2.0,
                        mid_db: -1.5,
                        mid_hz: 420.0,
                        mid_q: 1.4,
                        high_db: 2.4,
                    }),
                },
                EffectDevice {
                    id: bus_comp_id,
                    name: "Bus Glue Comp".into(),
                    bypassed: false,
                    kind: EffectKind::Compressor(CompressorPatch {
                        threshold_db: -16.0,
                        ratio: 4.0,
                        attack_ms: 8.0,
                        release_ms: 95.0,
                        makeup_db: 2.5,
                        mix: 0.85,
                    }),
                },
                EffectDevice {
                    id: bus_drive_id,
                    name: "Tape Warmth".into(),
                    bypassed: true,
                    kind: EffectKind::Drive(DrivePatch {
                        mode: DriveMode::Tape,
                        drive: 0.45,
                        asymmetry: 0.0,
                        tone_hz: 7200.0,
                        output_db: -1.0,
                        mix: 0.70,
                    }),
                },
            ];
            let mut lfo = cadence_core::mixer::RackModulator::lfo(1, "AutoPan");
            if let cadence_core::mixer::RackModKind::Lfo(ref mut lm) = lfo.kind {
                lm.rate_hz = 1.5;
            }
            bus.modulators = vec![lfo];
            bus.mod_links = vec![cadence_core::mixer::RackModLink::new(
                1,
                1,
                cadence_core::mixer::RackModTarget::Out {
                    param: cadence_core::mixer::OutParam::Pan,
                },
                0.60,
            )
            .unwrap()];
        }

        let master_eq_id = alloc();
        let master_comp_id = alloc();
        let master_lim_id = alloc();
        project.master.chain = vec![
            EffectDevice {
                id: master_eq_id,
                name: "Master Air EQ".into(),
                bypassed: false,
                kind: EffectKind::Eq(EqPatch {
                    hpf_hz: 28.0,
                    low_db: 1.2,
                    mid_db: 0.0,
                    mid_hz: 1800.0,
                    mid_q: 1.2,
                    high_db: 2.0,
                }),
            },
            EffectDevice {
                id: master_comp_id,
                name: "SSL Bus Comp".into(),
                bypassed: false,
                kind: EffectKind::Compressor(CompressorPatch {
                    threshold_db: -14.0,
                    ratio: 2.5,
                    attack_ms: 10.0,
                    release_ms: 120.0,
                    makeup_db: 1.5,
                    mix: 1.0,
                }),
            },
            EffectDevice {
                id: master_lim_id,
                name: "Brickwall Limiter".into(),
                bypassed: false,
                kind: EffectKind::Limiter(LimiterPatch {
                    ceiling_db: -0.5,
                    input_drive_db: 5.0,
                    release_ms: 60.0,
                    mix: 1.0,
                }),
            },
        ];
        project
            .validate()
            .expect("bus/master sound rack fixture validates");

        let mut snap = build_snapshot(&project, 32);
        if let Some(bm) = snap
            .rack_meters
            .iter_mut()
            .find(|m| m.rack == RackRef::Rack(bus_id))
        {
            bm.input_peak = [1.08, 1.02];
            bm.input_peak_hold = [1.14, 1.09];
            bm.output_peak = [0.84, 0.79];
            bm.output_peak_hold = [0.92, 0.87];
            bm.output_rms = [0.58, 0.54];
            bm.stereo_correlation = 0.76;
            bm.hot = true;
        }
        snap.set_effect_meter(bus_comp_id, 4.6, 7.2);
        snap.set_effect_meter(master_lim_id, 3.8, 6.4);

        let mut app = App::new_in_memory(project, path).expect("init bus/master rack app");

        // 1. Bus Sound Rack (`BusRackView`: incoming sources, 3-FX chain with bypassed card, live meter + GR, Out/Sends/Duck pods).
        app.studio(StudioCommand::OpenRack(RackRef::Rack(bus_id)))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_bus = app.frame_view(&snap, STATUS);
        let bus_lens = fv_bus
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => Some(rv),
                _ => None,
            })
            .expect("Bus RackLensView");
        assert_eq!(bus_lens.chain_effects.len(), 3);
        match &bus_lens.visual {
            RackLensVisualView::Bus(bus) => {
                assert!(!bus.incoming_sources.is_empty());
                assert!(bus.meter_norms.is_some());
                assert!(bus.gr_db > 0.0);
                assert!(!bus.out_controls.is_empty());
                assert!(!bus.send_controls.is_empty());
                assert!(!bus.duck_controls.is_empty());
            }
            other => panic!("expected BusRackView for Bus rack, got {other:?}"),
        }
        let dl_bus = build_display_list(&fv_bus, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &dark);
        assert!(
            dl_bus.hits().entries().iter().any(|e| matches!(
                e.target,
                cadence_gui::hit::HitTarget::Rack(cadence_gui::hit::RackHit::AddChainEffect)
            )),
            "Bus Sound Rack must emit RackHit::AddChainEffect"
        );
        assert!(
            dl_bus.hits().entries().iter().any(|e| matches!(
                e.target,
                cadence_gui::hit::HitTarget::Rack(cadence_gui::hit::RackHit::ChainEffect(id))
                    if id == bus_comp_id
            )),
            "Bus Sound Rack must emit RackHit::ChainEffect for FX chain cards"
        );
        let px_bus_dark =
            render_checked(gpu, "rack-29-bus-sound-rack-dark.png", &fv_bus, &dark, 0.18);
        let mut fv_bus_light = fv_bus;
        fv_bus_light.chrome.theme = ThemeId::StudioLight;
        let px_bus_light = render_checked(
            gpu,
            "rack-30-bus-sound-rack-light.png",
            &fv_bus_light,
            &light,
            0.18,
        );
        assert_ne!(px_bus_dark, px_bus_light);

        // 1b. In-place Effect editing inside the Bus Sound Rack (`RackChainFocus::Effect`).
        app.pointer_chain(cadence_app::pointer::ChainOp::FocusRackChain {
            rack: RackRef::Rack(bus_id),
            focus: cadence_app::RackChainFocus::Effect(bus_eq_id),
        })
        .unwrap();
        let fv_bus_fx = app.frame_view(&snap, STATUS);
        let px_bus_fx = render_checked(
            gpu,
            "rack-35-bus-inline-effect-dark.png",
            &fv_bus_fx,
            &dark,
            0.18,
        );
        assert_ne!(px_bus_fx, px_bus_dark);

        // 1c. In-place Rack Modulator editing inside the Bus Sound Rack (`RackChainFocus::Modulator`).
        app.pointer_chain(cadence_app::pointer::ChainOp::FocusRackChain {
            rack: RackRef::Rack(bus_id),
            focus: cadence_app::RackChainFocus::Modulator(1),
        })
        .unwrap();
        let fv_bus_mod = app.frame_view(&snap, STATUS);
        let px_bus_mod_dark = render_checked(
            gpu,
            "rack-36-bus-inline-modulator-dark.png",
            &fv_bus_mod,
            &dark,
            0.18,
        );
        let mut fv_bus_mod_light = fv_bus_mod;
        fv_bus_mod_light.chrome.theme = ThemeId::StudioLight;
        let px_bus_mod_light = render_checked(
            gpu,
            "rack-37-bus-inline-modulator-light.png",
            &fv_bus_mod_light,
            &light,
            0.18,
        );
        assert_ne!(px_bus_mod_dark, px_bus_mod_light);

        // 1d. Expanded `[OUT]` stage inside the Bus Sound Rack (`RackChainFocus::Out`).
        app.pointer_chain(cadence_app::pointer::ChainOp::FocusRackChain {
            rack: RackRef::Rack(bus_id),
            focus: cadence_app::RackChainFocus::Out,
        })
        .unwrap();
        let fv_bus_out = app.frame_view(&snap, STATUS);
        let px_bus_out = render_checked(
            gpu,
            "rack-38-bus-out-stage-dark.png",
            &fv_bus_out,
            &dark,
            0.18,
        );
        assert_ne!(px_bus_out, px_bus_dark);

        // 2. Master Sound Rack (Dark, Studio Light, and 85%/150% UI scale sweep).
        app.studio(StudioCommand::OpenRack(RackRef::Master))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_master = app.frame_view(&snap, STATUS);
        let master_lens = fv_master
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => Some(rv),
                _ => None,
            })
            .expect("Master RackLensView");
        assert_eq!(master_lens.role, RackRole::Master);
        assert_eq!(master_lens.chain_effects.len(), 3);
        match &master_lens.visual {
            RackLensVisualView::Bus(bus) => {
                assert!(!bus.incoming_sources.is_empty());
                assert!(bus.meter_norms.is_some());
                assert!(bus.gr_db > 0.0);
                assert!(!bus.out_controls.is_empty());
            }
            other => panic!("expected BusRackView for Master rack, got {other:?}"),
        }
        let px_master_dark = render_checked(
            gpu,
            "rack-31-master-sound-rack-dark.png",
            &fv_master,
            &dark,
            0.18,
        );
        let mut fv_master_light = fv_master.clone();
        fv_master_light.chrome.theme = ThemeId::StudioLight;
        let px_master_light = render_checked(
            gpu,
            "rack-32-master-sound-rack-light.png",
            &fv_master_light,
            &light,
            0.18,
        );
        assert_ne!(px_master_dark, px_master_light);

        let mut fv_master_85 = fv_master.clone();
        fv_master_85.chrome.ui_scale = 0.85;
        let px_master_85 = render_checked(
            gpu,
            "rack-33-master-sound-rack-85pct-dark.png",
            &fv_master_85,
            &dark,
            0.18,
        );
        let mut fv_master_150 = fv_master;
        fv_master_150.chrome.ui_scale = 1.50;
        let px_master_150 = render_checked(
            gpu,
            "rack-34-master-sound-rack-150pct-dark.png",
            &fv_master_150,
            &dark,
            0.18,
        );
        assert_ne!(px_master_85, px_master_dark);
        assert_ne!(px_master_150, px_master_dark);
    });
}
