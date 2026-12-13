//! End-to-end integration tests for the Interactive Rack Zone Editor
//! and Resampling / Bounce-to-Sampler (`Action::Zone*`, `Action::Bounce`, `execute_bounce_request`).
use crate::common;
use cadence_app::StudioCommand;
use cadence_core::domain::{NoteGate, Velocity};

use cadence::host::execute_bounce_request;
use cadence_app::{
    workflow::SoundChoice, App, BounceScope, ControlTarget, DeckKind, Detail, RackTab, ZoneControl,
};
use cadence_core::material::{
    ContextMode, Lane, Node, NodeBody, PhaseMode, Placement, Project, VoiceSlots,
};
use cadence_core::mixer::{Rack, RackRef, RackRole};
use cadence_core::music::{NoteEvent, Pitch};
use cadence_core::params::{InstrumentParam, ParamRef, ZoneParam};
use cadence_core::rack::{drum_midi, module_sample_key, ModuleKind, ModuleParam, RackTemplate};
use cadence_core::sampler::SampleLoopMode;
use cadence_engine::audio::{render_measure_report, render_schedule_pcm};
use std::path::Path;

fn find_control_index(app: &App, target_field: ZoneControl) -> usize {
    app.controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Zone { field, .. } if field == target_field
            )
        })
        .unwrap_or_else(|| panic!("ZoneControl::{target_field:?} not found in controls"))
}

fn make_temp_demo_app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("project.json");
    let project = Project::demo();
    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&save_path));
    let app = common::app_with_os_io(project, save_path, lib);
    (dir, app)
}

#[test]
fn rack_zone_navigation_controls_direct_edit_and_undo_redo() {
    let (_dir, mut app) = make_temp_demo_app();

    // Create a TR-808 Rack Kit and open it in the Rack deck (Zones tab).
    app.author(cadence_app::RackOp::CreateRack {
        name: "Kit808".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("tr-808".into())),
    })
    .unwrap();
    let kit_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .expect("created kit selected");
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(kit_id))
    );
    assert_eq!(app.editor().workspace().rack_ui().zone_cursor, 0);
    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);

    // Verify RACK and ZONE control groups are exposed for sampled TR-808 zone 0 (BD).
    let sample_controls = app.controls().rows();
    assert!(sample_controls.iter().any(|c| c.group == "RACK"));
    assert!(sample_controls
        .iter()
        .any(|c| c.group == "ZONE" && c.label == "Name"));
    assert!(!sample_controls
        .iter()
        .any(|c| c.group == "ZONE" && c.label == "Zone"));
    assert!(sample_controls
        .iter()
        .any(|c| c.group == "ZONE" && c.label == "MIDI Low"));
    assert!(sample_controls
        .iter()
        .any(|c| c.group == "ZONE" && c.label == "Vel High"));
    assert!(sample_controls
        .iter()
        .any(|c| c.group == "ZONE" && c.label == "Sample"));

    // Load an external synthesized drum preset into Zone 0 via `Action::ZoneLoadPreset` and verify its modular voice!
    app.author(cadence_app::RackOp::ZoneLoadPreset {
        rack: Some(kit_id),
        preset: "analog-kick".into(),
    })
    .unwrap();
    assert!(
        app.document()
            .project()
            .voice_patch(kit_id)
            .unwrap()
            .zones()[0]
            .modules()
            .iter()
            .any(|m| matches!(m.kind, ModuleKind::Vco(_))),
        "analog-kick zone should contain a VCO module"
    );

    // Step zones via helper API and directly via pointer zone selection on Zones.
    app.view(cadence_app::ViewOp::ZoneStep {
        rack: Some(kit_id),
        delta: 1,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().zone_cursor, 1);
    app.view(cadence_app::ViewOp::ZoneStep {
        rack: Some(kit_id),
        delta: -1,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().zone_cursor, 0);

    app.pointer_lens(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(cadence_app::pointer::SoundOp::SelectRackZone(1)),
    )
    .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().zone_cursor, 1);
    app.pointer_lens(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(cadence_app::pointer::SoundOp::SelectRackZone(0)),
    )
    .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().zone_cursor, 0);

    // Adjust MIDI Low upward on a single-note pad (36..36 -> pushes high up to keep low <= high!).
    let low_midi_row = find_control_index(&app, ZoneControl::LowMidi);
    app.view(cadence_app::Cursor::Control(low_midi_row))
        .unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: low_midi_row,
        delta: 1,
    })
    .unwrap();
    {
        let kit = app.document().project().voice_patch(kit_id).unwrap();
        assert_eq!(
            (kit.zones()[0].low_midi(), kit.zones()[0].high_midi()),
            (37, 37)
        );
    }
    // Expand MIDI High up by +12 semitones.
    app.author(cadence_app::RackOp::ZoneSetRange {
        rack: Some(kit_id),
        low_midi: 37,
        high_midi: 49,
        root_midi: None,
    })
    .unwrap();
    {
        let kit = app.document().project().voice_patch(kit_id).unwrap();
        assert_eq!(
            (kit.zones()[0].low_midi(), kit.zones()[0].high_midi()),
            (37, 49)
        );
    }
    // Adjust Vel Low and Vel High via ValueInput while keeping 0 <= low_vel <= high_vel <= 1.
    app.view(cadence_app::Cursor::Control(find_control_index(
        &app,
        ZoneControl::LowVel,
    )))
    .unwrap();
    app.press_keys(["Enter", "5", "%", "Enter"]).unwrap();
    app.view(cadence_app::Cursor::Control(find_control_index(
        &app,
        ZoneControl::HighVel,
    )))
    .unwrap();
    app.press_keys(["Enter", "9", "5", "%", "Enter"]).unwrap();
    // Adjust Zone Gain (+2.0 dB), Zone Pan (+0.10), Choke Group (None -> Group 1).
    let zone0_id = app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[0]
        .id();
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Zone {
            rack: kit_id,
            zone: zone0_id,
            param: ZoneParam::Gain,
        },
        value: 2.0,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Zone {
            rack: kit_id,
            zone: zone0_id,
            param: ZoneParam::Pan,
        },
        value: 0.10,
    })
    .unwrap();
    app.author(cadence_app::RackOp::ZoneSetChoke {
        rack: Some(kit_id),
        choke_group: Some(1),
    })
    .unwrap();

    // Switch to Panel tab, select Zone 0 VCO pill (1), and adjust Tune (+1 st)!
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.view(cadence_app::Cursor::Panel(1)).unwrap();
    let tune_addr = app
        .controls()
        .rows()
        .iter()
        .find_map(|c| match c.target {
            ControlTarget::Param(
                addr @ ParamRef::Module {
                    param: ModuleParam::Tune,
                    ..
                },
            ) => Some(addr),
            _ => None,
        })
        .expect("VCO Tune control exposed on Panel tab");
    app.author(cadence_app::ParamOp::SetParam {
        address: tune_addr,
        value: 1.0,
    })
    .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();

    {
        let kit = app.document().project().voice_patch(kit_id).unwrap();
        let z = &kit.zones()[0];
        assert!((z.low_vel() - 0.05).abs() < 1e-4);
        assert!((z.high_vel() - 0.95).abs() < 1e-4);
        assert!((z.gain_db() - 2.0).abs() < 1e-4);
        assert!((z.pan() - 0.10).abs() < 1e-4);
        assert_eq!(z.choke_group(), Some(1));
        let vco = z
            .modules()
            .iter()
            .find_map(|m| match m.kind {
                ModuleKind::Vco(v) => Some(v),
                _ => None,
            })
            .expect("expected VCO in analog-kick zone");
        assert!((vco.tune_semitones - 1.0).abs() < 1e-4);
    }

    // Direct edit via Enter on Name row!
    app.view(cadence_app::Cursor::Control(find_control_index(
        &app,
        ZoneControl::Name,
    )))
    .unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("SubKick"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .voice_patch(kit_id)
            .unwrap()
            .zones()[0]
            .name(),
        "SubKick"
    );

    // Undo and Redo restore and reapply zone rename cleanly.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .voice_patch(kit_id)
            .unwrap()
            .zones()[0]
            .name(),
        "BD"
    );
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .voice_patch(kit_id)
            .unwrap()
            .zones()[0]
            .name(),
        "SubKick"
    );
}

#[test]
fn rack_zone_sample_loading_params_and_audio_effect() {
    let dir = tempfile::tempdir().unwrap();
    let wav_abs = dir.path().join("samples/punch.wav");
    common::write_decay_wav_sec(&wav_abs, 220.0, 0.25, 48_000);

    // Build an isolated 1-bar drum note node triggering MIDI 36 (BD) on beats 1 and 3.
    let presets_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("presets");
    let catalog = cadence_formats::presets::discover_from_roots(&[presets_root]);
    let tr808_patch = catalog
        .find_by_category("Kit", "tr-808")
        .expect("factory TR-808 kit preset must be present in presets/kits/")
        .patch
        .clone();
    let mut project = Project::empty();
    project.racks.push(Rack::voice(2, "Kit808", tr808_patch));
    let (deg, acc) = project.midi_to_degree(drum_midi::BD);
    let events: Vec<NoteEvent> = [0u32, 8]
        .into_iter()
        .map(|step| {
            NoteEvent::note(
                step,
                Pitch::Degree {
                    degree: deg,
                    accidental: acc,
                },
            )
            .with_velocity(Velocity::new(0.85).unwrap())
            .with_gate(NoteGate::new(1.0).unwrap())
        })
        .collect();
    project.nodes.push(Node::named(
        3,
        "Kick",
        NodeBody::Notes {
            length_steps: 16,
            events,
        },
    ));
    project.lanes.push(Lane {
        id: 5,
        name: "Drums".into(),
        rack: 2,
        voice: VoiceSlots::default(),
        launch: Vec::new(),
        placements: vec![Placement::new(6, 3, 0, 16)],
    });
    project.bars = cadence_core::domain::BarCount::new(1).unwrap();

    let kit_path = dir.path().join("kit_audio.json");
    let lib = common::factory_sample_library(Some(&kit_path), false);
    let mut audio_app = common::app_with_os_io(project, kit_path, lib);
    audio_app
        .studio(StudioCommand::OpenRack(RackRef::Rack(2)))
        .unwrap();
    let (base_report, base_pcm) = render_schedule_pcm(
        &[(0, audio_app.document().compiled())],
        0,
        16,
        audio_app.assets().resolved().bank(),
        24_000,
    )
    .unwrap();
    assert!(base_report.output.rms[0] > 0.01);

    let (bd_zone_id, _, bd_mod_id, _) = audio_app
        .document()
        .project()
        .voice_patch(2)
        .unwrap()
        .sampler_modules()
        .next()
        .expect("BD zone must have a Sampler module");

    // Edit BD zone: pan hard right + pitch up +7 st -> audible change + right-heavy stereo!
    audio_app
        .view(cadence_app::ViewOp::ZoneSelect {
            rack: Some(2),
            zone: "1".into(),
        })
        .unwrap();
    audio_app
        .author(cadence_app::ParamOp::SetParam {
            address: ParamRef::Zone {
                rack: 2,
                zone: bd_zone_id,
                param: ZoneParam::Pan,
            },
            value: 1.0,
        })
        .unwrap();
    audio_app
        .author(cadence_app::ParamOp::SetParam {
            address: ParamRef::Module {
                rack: 2,
                zone: bd_zone_id,
                module: bd_mod_id,
                param: ModuleParam::CoarseTune,
            },
            value: 7.0,
        })
        .unwrap();
    let (panned_report, panned_pcm) = render_schedule_pcm(
        &[(0, audio_app.document().compiled())],
        0,
        16,
        audio_app.assets().resolved().bank(),
        24_000,
    )
    .unwrap();
    assert_ne!(
        base_pcm, panned_pcm,
        "zone tune/pan edits must audibly change rendered output"
    );
    assert!(
        panned_report.output.rms[1] > panned_report.output.rms[0] * 1.5,
        "R100 zone pan must bias energy to the right channel (L={}, R={})",
        panned_report.output.rms[0],
        panned_report.output.rms[1]
    );

    // Load custom sample into BD zone Sampler module and verify sample loading + controls + audio!
    let out = audio_app
        .author(cadence_app::RackOp::ZoneSetSample {
            rack: Some(2),
            path: "samples/punch.wav".into(),
        })
        .unwrap();
    assert!(out.samples_changed);
    assert!(
        audio_app.ready(),
        "zone sample should load with zero issues"
    );
    assert!(
        audio_app
            .assets()
            .resolved()
            .bank()
            .iter()
            .any(|(k, s)| *k == module_sample_key(2, bd_zone_id, bd_mod_id) && s.frames > 0),
        "sample bank must contain decoded zone sample under module_sample_key"
    );

    // Focus the BD zone Sampler module (pill 1 after Rack overview pill 0) and verify CoarseTune & LoopMode exposure.
    audio_app
        .studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    audio_app.view(cadence_app::Cursor::Panel(1)).unwrap();
    let smp_controls = audio_app.controls().rows();
    assert!(smp_controls.iter().any(|c| matches!(
        c.target,
        ControlTarget::Param(ParamRef::Module {
            param: ModuleParam::CoarseTune,
            ..
        })
    )));
    assert!(smp_controls.iter().any(|c| matches!(
        c.target,
        ControlTarget::Param(ParamRef::Module {
            param: ModuleParam::LoopMode,
            ..
        })
    )));
    audio_app
        .author(cadence_app::ParamOp::SetParam {
            address: ParamRef::Module {
                rack: 2,
                zone: bd_zone_id,
                module: bd_mod_id,
                param: ModuleParam::CoarseTune,
            },
            value: 8.0,
        })
        .unwrap();
    let loop_param = InstrumentParam::Module {
        zone: bd_zone_id,
        module: bd_mod_id,
        param: ModuleParam::LoopMode,
    };
    audio_app
        .author(cadence_app::ParamOp::SetParam {
            address: ParamRef::from_voice(2, loop_param),
            value: SampleLoopMode::Forward.to_index() as f32,
        })
        .unwrap();
    {
        let rack = audio_app.document().project().voice_patch(2).unwrap();
        let ModuleKind::Sampler(smp) = &rack.zones()[0].module(bd_mod_id).unwrap().kind else {
            panic!("expected Sampler module");
        };
        assert_eq!(smp.coarse_semitones, 8);
        assert_eq!(smp.loop_mode, SampleLoopMode::Forward);
    }

    // Reset loop mode to Off and render sampled zone audio; verify non-silent & distinct!
    audio_app
        .author(cadence_app::ParamOp::SetParam {
            address: ParamRef::from_voice(2, loop_param),
            value: SampleLoopMode::Off.to_index() as f32,
        })
        .unwrap();
    let (sample_report, sample_pcm) = render_schedule_pcm(
        &[(0, audio_app.document().compiled())],
        0,
        16,
        audio_app.assets().resolved().bank(),
        24_000,
    )
    .unwrap();
    assert!(sample_report.output.rms[1] > 0.01);
    assert_ne!(sample_pcm, panned_pcm);
}

fn first_bar_bounce(app: &mut App) -> cadence_app::BounceRequest {
    app.session(cadence_app::SessionOp::Bounce {
        scope: Some(BounceScope::Range {
            start_bar: 1,
            end_bar: 1,
        }),
        name: Some("Resample".into()),
        create_lane: false,
        target: None,
    })
    .unwrap()
    .bounce
    .unwrap()
}

#[test]
fn bounce_replays_the_original_audio_after_reloading_the_same_sample_key() {
    use cadence_core::rack::RackPatch;
    use cadence_core::sampler::SampleLibrary;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.json");
    let source = dir.path().join("tone.wav");
    let write_tone = |hz| common::write_sine_wav(&source, 1, 48_000, 4_800, hz, 0.5);
    write_tone(220.0);

    let mut project = Project::empty();
    let mut patch = RackPatch::default_sampler();
    patch.rewrite_sampler_paths(|_, _, path| *path = Some("./tone.wav".into()));
    project.racks.push(Rack::voice(1, "Tone", patch));
    project.nodes.push(Node::named(
        2,
        "Hit",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 1)],
        },
    ));
    let mut lane = Lane::new(3, "Pulse", 1);
    lane.placements.push(Placement::new(4, 2, 0, 16));
    project.lanes.push(lane);
    let library = SampleLibrary::from_roots_only(&[], Some(&path));
    let mut app = common::app_with_os_io(project, path, library);
    let request = first_bar_bounce(&mut app);
    let render_current = |app: &App| {
        let (_, pcm) = render_schedule_pcm(
            &[(0, app.document().compiled())],
            request.start_step(),
            request.steps(),
            app.assets().resolved().bank(),
            request.sample_rate(),
        )
        .unwrap();
        pcm
    };
    let original = render_current(&app);
    assert!(original.iter().flatten().any(|&sample| sample != 0));
    write_tone(880.0);
    app.session(cadence_app::SessionOp::ReloadSamples).unwrap();
    assert!(render_current(&app) != original);

    execute_bounce_request(&mut app, &request).unwrap();
    let mut wav = hound::WavReader::open(request.output_path()).unwrap();
    assert!(wav
        .samples::<i16>()
        .map(Result::unwrap)
        .eq(original.into_iter().flatten()));
}

#[test]
fn a_bounce_outliving_its_target_leaves_a_recoverable_wav() {
    let (_dir, mut app) = make_temp_demo_app();
    let request = first_bar_bounce(&mut app);
    app.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    let replacement = app.document().project().clone();
    let error = execute_bounce_request(&mut app, &request).unwrap_err();
    assert!(error
        .to_string()
        .contains(request.output_path().to_str().unwrap()));
    assert!(
        hound::WavReader::open(request.output_path())
            .unwrap()
            .duration()
            > 0
    );
    assert_eq!(app.document().project(), &replacement);
}

#[cfg(unix)]
#[test]
fn a_redirected_bounce_directory_is_rejected_before_writing() {
    let (_dir, mut app) = make_temp_demo_app();
    let request = first_bar_bounce(&mut app);
    let other = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(other.path(), request.output_path().parent().unwrap()).unwrap();
    let revision = app.document().revision();
    assert!(execute_bounce_request(&mut app, &request).is_err());
    assert_eq!(other.path().read_dir().unwrap().count(), 0);
    assert_eq!(app.document().revision(), revision);
}

#[test]
fn bounce_lane_node_and_bars_to_playable_sampler_end_to_end() {
    let (dir, mut app) = make_temp_demo_app();

    // 1. Action::Bounce lane -> LeadBounce
    let first_lane_id = app.document().project().lanes[0].id;
    let out = app
        .session(cadence_app::SessionOp::Bounce {
            scope: Some(BounceScope::Lane(first_lane_id)),
            name: Some("LeadBounce".into()),
            create_lane: false,
            target: None,
        })
        .unwrap();
    let req = out.bounce.expect("expected BounceRequest on Outcome");
    assert_eq!(req.relative_path(), "samples/leadbounce.wav");
    assert!(!Path::new(req.relative_path()).is_absolute());
    assert_eq!(
        req.output_path(),
        dir.path()
            .canonicalize()
            .unwrap()
            .join("samples/leadbounce.wav")
    );

    let complete = execute_bounce_request(&mut app, &req).unwrap();
    assert!(complete.changed && complete.samples_changed);
    assert!(
        req.output_path().is_file(),
        "bounced WAV must exist on disk"
    );
    assert!(app.assets().resolved().issues().is_empty());
    assert!(app.ready());

    // Inspect written WAV directly with hound to verify real stereo 48 kHz non-silent audio.
    let mut reader = hound::WavReader::open(req.output_path()).unwrap();
    let spec = reader.spec();
    assert_eq!(spec.channels, 2);
    assert_eq!(spec.sample_rate, 48_000);
    assert_eq!(spec.bits_per_sample, 16);
    let peak = reader
        .samples::<i16>()
        .map(|s| s.unwrap().unsigned_abs())
        .max()
        .unwrap_or(0);
    assert!(
        peak > 500,
        "bounced lane WAV must be non-silent (peak={peak})"
    );

    // Verify the new Sampler rack is open in Rack deck and uses the portable relative path.
    let Detail::Rack(RackRef::Rack(bounced_rack_id)) = app.editor().workspace().detail() else {
        panic!(
            "expected new Sampler rack open in Rack deck, got {:?}",
            app.editor().workspace().detail()
        );
    };
    let rack = app.document().project().rack(bounced_rack_id).unwrap();
    assert_eq!(rack.name, "LeadBounce");
    let (z_id, _, m_id, patch) = rack
        .voice_patch()
        .unwrap()
        .sampler_modules()
        .next()
        .expect("expected Sampler module in bounced Rack");
    assert_eq!(patch.path.as_deref(), Some("samples/leadbounce.wav"));
    assert_eq!(patch.root_midi, 60);
    assert!(app
        .assets()
        .resolved()
        .sample(module_sample_key(bounced_rack_id, z_id, m_id))
        .is_some());

    // Collision avoidance: bouncing again with same name writes samples/leadbounce-2.wav!
    let out2 = app
        .session(cadence_app::SessionOp::Bounce {
            scope: Some(BounceScope::Lane(first_lane_id)),
            name: Some("LeadBounce".into()),
            create_lane: false,
            target: None,
        })
        .unwrap();
    let req2 = out2.bounce.expect("second bounce request");
    assert_eq!(req2.relative_path(), "samples/leadbounce-2.wav");
    execute_bounce_request(&mut app, &req2).unwrap();
    assert!(dir.path().join("samples/leadbounce-2.wav").is_file());

    // 2. Action::Bounce node -> NodeBounce
    let note_node_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    let out_node = app
        .session(cadence_app::SessionOp::Bounce {
            scope: Some(BounceScope::Node(note_node_id)),
            name: Some("NodeBounce".into()),
            create_lane: false,
            target: None,
        })
        .unwrap();
    let req_node = out_node.bounce.expect("node BounceRequest");
    assert!(matches!(req_node.scope(), BounceScope::Node(_)));
    execute_bounce_request(&mut app, &req_node).unwrap();
    assert!(req_node.output_path().is_file());
    assert!(app.ready());

    // 3. Action::Bounce range bars 1..2 -> MixBounce with trigger lane
    let lanes_before = app.document().project().lanes.len();
    let nodes_before = app.document().project().nodes.len();
    let out_bars = app
        .session(cadence_app::SessionOp::Bounce {
            scope: Some(BounceScope::Range {
                start_bar: 1,
                end_bar: 2,
            }),
            name: Some("MixBounce".into()),
            create_lane: true,
            target: None,
        })
        .unwrap();
    let req_bars = out_bars.bounce.expect("range BounceRequest");
    assert_eq!(
        req_bars.scope(),
        BounceScope::Range {
            start_bar: 1,
            end_bar: 2,
        }
    );
    assert_eq!(req_bars.start_step(), 0);
    assert_eq!(req_bars.steps(), 32);
    assert!(req_bars.create_lane());

    execute_bounce_request(&mut app, &req_bars).unwrap();
    assert!(req_bars.output_path().is_file());
    assert_eq!(app.document().project().lanes.len(), lanes_before + 1);
    assert_eq!(app.document().project().nodes.len(), nodes_before + 1);
    assert!(app.ready());

    let new_lane = app.document().project().lanes.last().unwrap().clone();
    assert_eq!(new_lane.name, "MixBounce");
    let new_node_id = new_lane.launch[0].node;
    let new_node = app.document().project().node(new_node_id).unwrap();
    match &new_node.body {
        NodeBody::Notes {
            length_steps,
            events,
        } => {
            assert_eq!(*length_steps, 32);
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].step, 0);
            assert_eq!(app.document().project().midi_of(events[0].pitch), 60);
        }
        other => panic!("expected Notes trigger node, got {other:?}"),
    }

    // Play ONLY the newly bounced Sampler lane in a 2-bar render and confirm non-silent audio!
    let mut playback_proj = app.document().project().clone();
    playback_proj.bars = cadence_core::domain::BarCount::new(2).unwrap();
    playback_proj.sections.clear();
    playback_proj.instances.clear();
    playback_proj.ducks.clear();
    let lane_id = playback_proj.lanes.iter().map(|l| l.id).max().unwrap_or(0) + 100;
    playback_proj.lanes = vec![Lane {
        id: lane_id,
        name: "BouncedOnly".into(),
        rack: new_lane.rack,
        voice: VoiceSlots::default(),
        launch: Vec::new(),
        placements: vec![Placement {
            id: lane_id + 1,
            node: new_node_id,
            start_step: 0,
            length_steps: 32,
            phase: PhaseMode::Restart,
            offset_steps: 0,
            context: ContextMode::Follow,
            voice: VoiceSlots::default(),
            exceptions: Vec::new(),
        }],
    }];
    let compiled = playback_proj.compile().unwrap();
    let play_report =
        render_measure_report(&compiled, app.assets().resolved().bank(), 2, 24_000).unwrap();
    assert!(
        play_report.output.peak[0] > 0.02 && play_report.output.peak[1] > 0.02,
        "playing the newly created bounced Sampler must produce non-silent stereo audio: {:?}",
        play_report.output
    );

    // 4. Test bounce_selection() helper defaults cleanly.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let sel_out = app
        .session(cadence_app::SessionOp::Bounce {
            scope: None,
            name: None,
            create_lane: false,
            target: None,
        })
        .unwrap();
    assert!(sel_out.bounce.is_some());
}

#[test]
fn sampler_source_row_and_rack_zone_sample_open_sample_browser() {
    use cadence_core::sampler::SampleLibrary;

    let dir = tempfile::tempdir().unwrap();
    let samples_dir = dir.path().join("samples");
    std::fs::create_dir_all(&samples_dir).unwrap();
    common::write_decay_wav_sec(&samples_dir.join("kick-fixture.wav"), 220.0, 0.05, 48_000);

    let save_path = dir.path().join("kit.json");
    let lib = SampleLibrary::from_roots(&[samples_dir], Some(&save_path));
    let mut app = common::app_with_os_io(Project::empty(), save_path, lib);

    let wait_browser_close = |app: &mut App| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.bindings().mode_name() == "SAMPLES" && std::time::Instant::now() < deadline {
            app.poll_browser_updates().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };

    // Standalone Sampler Rack: `SOURCE · Sample` top row opens Sample Browser directly on Enter.
    app.author(cadence_app::RackOp::CreateRack {
        name: "SoloSamp".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    let samp_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(samp_id)))
        .unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(samp_id))
    );
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);

    app.view(cadence_app::Cursor::Panel(1)).unwrap();
    let controls = app.controls().rows();
    assert_eq!(controls[0].group, "SOURCE");
    assert_eq!(controls[0].label, "Sample");
    assert!(matches!(
        controls[0].target,
        ControlTarget::SamplerSource {
            rack,
            zone: 1,
            module: 1,
        } if rack == samp_id
    ));
    assert_eq!(controls[0].display, "(Click Browse…)");

    app.view(cadence_app::Cursor::Control(0)).unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SAMPLES");
    app.press_keys(["Enter"]).unwrap();
    wait_browser_close(&mut app);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(app.controls().rows()[0].display, "kick-fixture.wav");

    // Multi-Zone Rack `ZoneControl::SamplePath`: auto-adds a Sampler module while preserving zone metadata & undo.
    app.author(cadence_app::RackOp::CreateRack {
        name: "Kit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Kit)),
    })
    .unwrap();
    let kit_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.author(cadence_app::RackOp::ZoneAdd {
        rack: Some(kit_id),
        name: Some("BD".into()),
        midi: Some(36),
        sample_path: None,
    })
    .unwrap();
    let z_idx = app.editor().workspace().rack_ui().zone_cursor;
    let bd_zone_id = app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[z_idx]
        .id();
    app.author(cadence_app::RackOp::ZoneSetRange {
        rack: Some(kit_id),
        low_midi: 36,
        high_midi: 40,
        root_midi: Some(38),
    })
    .unwrap();
    app.author(cadence_app::RackOp::ZoneSetChoke {
        rack: Some(kit_id),
        choke_group: Some(2),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Zone {
            rack: kit_id,
            zone: bd_zone_id,
            param: ZoneParam::Gain,
        },
        value: -3.0,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Zone {
            rack: kit_id,
            zone: bd_zone_id,
            param: ZoneParam::Pan,
        },
        value: 0.25,
    })
    .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(kit_id)))
        .unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(kit_id))
    );

    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);

    let path_idx = find_control_index(&app, ZoneControl::SamplePath);
    assert_eq!(app.controls().rows()[path_idx].display, "+ Add");
    assert!(app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[z_idx]
        .modules()
        .iter()
        .any(|m| matches!(m.kind, ModuleKind::Vco(_))));
    assert!(app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[z_idx]
        .modules()
        .iter()
        .all(|m| !matches!(m.kind, ModuleKind::Sampler(_))));

    app.view(cadence_app::Cursor::Control(path_idx)).unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "SAMPLES",
        "Enter on ZoneControl::SamplePath must open Sample Browser directly"
    );
    app.press_keys(["Enter"]).unwrap();
    wait_browser_close(&mut app);
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    let z = &app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[z_idx];
    assert_eq!(z.name(), "BD");
    assert_eq!(z.low_midi(), 36);
    assert_eq!(z.high_midi(), 40);
    assert_eq!(z.root_midi(), 38);
    assert_eq!(z.choke_group(), Some(2));
    assert!((z.gain_db() - (-3.0)).abs() < 1e-3);
    assert!((z.pan() - 0.25).abs() < 1e-3);
    assert!(
        z.modules()
            .iter()
            .any(|m| matches!(m.kind, ModuleKind::Vco(_))),
        "existing VCO module in modular zone must be preserved when Sampler is auto-added"
    );
    let smp = z
        .modules()
        .iter()
        .find_map(|m| match &m.kind {
            ModuleKind::Sampler(s) => Some(s),
            _ => None,
        })
        .expect("Sampler module must be auto-added to zone");
    assert!(smp
        .path
        .as_deref()
        .unwrap_or("")
        .contains("kick-fixture.wav"));
    assert_eq!(app.controls().rows()[path_idx].display, "kick-fixture.wav");

    // Pressing `Ctrl+b` on Zones tab also opens Sample Browser cleanly.
    app.press_keys(["Ctrl+b"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SAMPLES");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // Undo cleanly removes the auto-added Sampler while preserving zone metadata.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    let z_undone = &app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[z_idx];
    assert!(z_undone
        .modules()
        .iter()
        .all(|m| !matches!(m.kind, ModuleKind::Sampler(_))));
    assert_eq!(z_undone.choke_group(), Some(2));
    assert!((z_undone.gain_db() - (-3.0)).abs() < 1e-3);
}

#[test]
fn rack_zone_repeat_nudges_coalesce_without_sample_resync() {
    let (_dir, mut app) = make_temp_demo_app();
    app.author(cadence_app::RackOp::CreateRack {
        name: "KitTest".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("tr-808".into())),
    })
    .unwrap();
    let kit_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "KitTest")
        .unwrap()
        .id;
    let init_gain = app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[0]
        .gain_db();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(kit_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    let gain_row = app
        .controls()
        .rows()
        .iter()
        .position(|c| c.group == "ZONE" && c.label.eq_ignore_ascii_case("Zone Gain"))
        .expect("zone gain control");
    let zone_id = app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[0]
        .id();
    let gain_addr = cadence_core::params::ParamRef::Zone {
        rack: kit_id,
        zone: zone_id,
        param: cadence_core::rack::ZoneParam::Gain,
    };
    app.view(cadence_app::Cursor::Control(gain_row)).unwrap();
    app.begin_drag();
    let base_norm = app.parameters().read_param_normalized(gain_addr).unwrap();
    for step in 1..=5 {
        let rep = app
            .pointer_drag(cadence_app::pointer::DragOp::SetParamNormalized {
                address: gain_addr,
                norm: (base_norm + step as f32 * 0.03).min(1.0),
            })
            .unwrap();
        assert!(
            !rep.samples_changed,
            "zone gain drag must not resync SampleBank"
        );
    }
    app.end_drag();
    let nudged_gain = app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[0]
        .gain_db();
    assert!(nudged_gain > init_gain + 0.5);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    let undone_gain = app
        .document()
        .project()
        .voice_patch(kit_id)
        .unwrap()
        .zones()[0]
        .gain_db();
    assert!(
        (undone_gain - init_gain).abs() < 1e-4,
        "5 coalesced zone gain drag updates must collapse into 1 undo step"
    );
}

#[test]
fn bounce_to_rack_zone_and_incremental_register_without_full_rescan() {
    use cadence_app::BounceTarget;
    use cadence_core::sampler::SampleLibrary;

    let tmp = tempfile::tempdir().unwrap();
    let proj_dir = tmp.path().join("session");
    let extra_root = tmp.path().join("extra-samples");
    std::fs::create_dir_all(&proj_dir).unwrap();
    std::fs::create_dir_all(&extra_root).unwrap();
    common::write_decay_wav_sec(&extra_root.join("initial_hat.wav"), 220.0, 0.025, 48_000);

    let proj_path = proj_dir.join("song.json");
    let lib = SampleLibrary::from_roots_only(std::slice::from_ref(&extra_root), Some(&proj_path));
    assert_eq!(lib.total_count(), 1);

    let mut app = common::app_with_os_io(Project::demo(), proj_path, lib);
    app.author(cadence_app::RackOp::CreateRack {
        name: "BounceKit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("tr-808".into())),
    })
    .unwrap();
    let kit_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "BounceKit")
        .unwrap()
        .id;
    let (orig_z0_name, orig_z0_modules) = {
        let z0 = &app
            .document()
            .project()
            .voice_patch(kit_id)
            .unwrap()
            .zones()[0];
        (z0.name().to_owned(), z0.modules().to_vec())
    };

    // Drop an unregistered wav into `extra_root` after discovery to ensure `complete_bounce`
    // registers incrementally rather than rescanning unrelated roots.
    common::write_decay_wav_sec(
        &extra_root.join("sneaky_unscanned.wav"),
        220.0,
        0.025,
        48_000,
    );

    // 1. Action::Bounce 1 bar into existing zone index 0 (`id = 1`).
    let out = app
        .session(cadence_app::SessionOp::Bounce {
            scope: Some(BounceScope::Range {
                start_bar: 1,
                end_bar: 1,
            }),
            name: None,
            create_lane: false,
            target: Some(BounceTarget::ReplaceZone {
                rack: kit_id,
                zone_id: app
                    .document()
                    .project()
                    .voice_patch(kit_id)
                    .unwrap()
                    .zones()[0]
                    .id(),
                zone_name: None,
            }),
        })
        .unwrap();
    let req = out.bounce.expect("BounceRequest emitted");
    assert!(matches!(
        *req.target(),
        BounceTarget::ReplaceZone {
            rack,
            zone_id,
            ..
        } if rack == kit_id && zone_id == app.document().project().voice_patch(kit_id).unwrap().zones()[0].id()
    ));
    let done = execute_bounce_request(&mut app, &req).unwrap();
    assert!(done.samples_changed);

    let kit = app.document().project().voice_patch(kit_id).unwrap();
    let z0 = &kit.zones()[0];
    let (smp_mod_id, smp) = z0
        .modules()
        .iter()
        .find_map(|m| match &m.kind {
            ModuleKind::Sampler(p) => Some((m.id, p)),
            _ => None,
        })
        .expect("zone 0 must have a Sampler module");
    assert_eq!(smp.path.as_deref(), Some(req.relative_path()));
    assert!(smp.one_shot);
    assert!(smp.sample_end > 0);
    assert!(app
        .assets()
        .resolved()
        .bank()
        .iter()
        .any(|(k, _)| *k == module_sample_key(kit_id, z0.id(), smp_mod_id)));

    assert!(
        app.assets()
            .visible_samples()
            .any(|(_, e)| e.path.ends_with(req.output_path().file_name().unwrap())),
        "Newly bounced WAV must be registered in SampleLibrary"
    );
    assert!(
        app.assets()
            .visible_samples()
            .all(|(_, e)| e.name != "sneaky_unscanned"),
        "complete_bounce must not trigger a full library.rescan() across unrelated roots"
    );

    // Undo restores zone 0 cleanly.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    let kit_after_undo = app.document().project().voice_patch(kit_id).unwrap();
    assert_eq!(kit_after_undo.zones()[0].name(), orig_z0_name.as_str());
    assert_eq!(
        kit_after_undo.zones()[0].modules(),
        orig_z0_modules.as_slice()
    );

    // 2. Action::Bounce 1 bar into a brand-new zone at MIDI 72 (C5) named "HighBounce".
    let zones_before = kit_after_undo.zones().len();
    let out2 = app
        .session(cadence_app::SessionOp::Bounce {
            scope: Some(BounceScope::Range {
                start_bar: 1,
                end_bar: 1,
            }),
            name: Some("HighBounce".into()),
            create_lane: false,
            target: Some(BounceTarget::NewZone {
                rack: kit_id,
                midi: 72,
                zone_name: Some("HighBounce".into()),
            }),
        })
        .unwrap();
    let req2 = out2.bounce.expect("BounceRequest for new zone");
    execute_bounce_request(&mut app, &req2).unwrap();
    let kit2 = app.document().project().voice_patch(kit_id).unwrap();
    assert_eq!(kit2.zones().len(), zones_before + 1);
    let new_z = kit2.zones().last().unwrap();
    assert_eq!(new_z.name(), "HighBounce");
    assert_eq!(new_z.low_midi(), 72);
    assert_eq!(new_z.high_midi(), 72);
    assert_eq!(new_z.root_midi(), 72);

    // 3. Focusing the multi-zone Rack deck and pressing `t r d` opens pre-filled Bounce dialog;
    //    pressing `Enter` immediately commits targeting the active zone!
    app.studio(StudioCommand::OpenRack(RackRef::Rack(kit_id)))
        .unwrap();
    app.pointer_lens(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(cadence_app::pointer::SoundOp::SelectRackZone(1)),
    )
    .unwrap();
    app.press_keys(["t", "r", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    let out3 = app.press_keys(["Enter"]).unwrap();
    let req3 = out3
        .into_iter()
        .find_map(|o| o.bounce)
        .expect("t r d + Enter from focused multi-zone Rack emits bounce");
    assert!(matches!(
        *req3.target(),
        BounceTarget::ReplaceZone {
            rack,
            zone_id,
            ..
        } if rack == kit_id && zone_id == app.document().project().voice_patch(kit_id).unwrap().zones()[1].id()
    ));
}

#[test]
fn bounce_dialog_respects_arrange_loop_from_zones_preset_browser_save_reload_and_assets_reload() {
    use cadence_app::BounceTarget;

    let dir = tempfile::tempdir().unwrap();
    let samples_dir = dir.path().join("samples");
    let presets_dir = dir.path().join("presets");
    std::fs::create_dir_all(&samples_dir).unwrap();
    std::fs::create_dir_all(&presets_dir).unwrap();
    common::write_decay_wav_sec(&samples_dir.join("hit.wav"), 180.0, 0.05, 48_000);

    let save_path = dir.path().join("studio.json");
    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[samples_dir], Some(&save_path));
    let mut app = common::app_with_os_io(Project::demo(), save_path, lib);

    // 1. Active Arrange loop is respected when pressing `t r d` from `Rack → Zones`!
    app.live(cadence_app::LoopChange::Span {
        start: 16,
        length: 32,
    })
    .unwrap();
    assert_eq!(app.playback().playing_loop(), Some((16, 48)));
    let rack_id = app.document().project().racks[0].id;
    app.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(rack_id),
    })
    .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
    app.press_keys(["t", "r", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    let draft_view = app
        .projection(&Default::default())
        .authoring()
        .expect("Bounce dialog view");
    assert_eq!(draft_view.title, "BOUNCE / RESAMPLE");
    assert!(
        draft_view.summary.contains("Bars 2..3"),
        "Bounce dialog from Rack → Zones must pre-fill active Arrange loop Bars 2..3, got: {}",
        draft_view.summary
    );
    // `Enter` commits immediately with the loop range and active zone!
    let outs = app.press_keys(["Enter"]).unwrap();
    let req = outs
        .into_iter()
        .find_map(|o| o.bounce)
        .expect("t r d → Enter must emit BounceRequest");
    assert_eq!(
        req.scope(),
        BounceScope::Range {
            start_bar: 2,
            end_bar: 3
        }
    );
    assert!(matches!(
        *req.target(),
        BounceTarget::ReplaceZone { rack, zone_id, .. } if rack == rack_id && zone_id == app.document().project().voice_patch(rack_id).unwrap().zones()[0].id()
    ));

    // 2. Customize Target (`New Zone + MIDI`), MIDI (`C5`), Name (`"LoopSlice"`), and arrange lane (`y`) in Bounce modal!
    app.press_keys(["t", "r", "d", "t"]).unwrap(); // Bounce -> Change target
    app.press_keys(["n"]).unwrap(); // New Zone + MIDI
    app.press_keys(["Enter"]).unwrap(); // accept pre-selected Rack
    app.press_keys(["C", "5", "Enter"]).unwrap(); // MIDI note C5 (72)
    app.press_keys([
        cadence_app::KeyStep::text("LoopSlice"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap(); // Name
    let custom_outs = app.press_keys(["y"]).unwrap(); // Arrange lane = Yes -> submits!
    let custom_req = custom_outs
        .into_iter()
        .find_map(|o| o.bounce)
        .expect("Customized Bounce dialog must emit BounceRequest");
    assert!(custom_req.create_lane());
    assert!(matches!(
        *custom_req.target(),
        BounceTarget::NewZone {
            rack,
            midi: 72,
            ..
        } if rack == rack_id
    ));

    // 3. PresetBrowser `R` reloads newly added external presets, and `s` saves original patch with Category & Name!
    let orig_patch = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .clone();
    app.press_keys(["q", "f", "e"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PRESETS");
    // Drop a brand-new external preset onto disk while PresetBrowser is open and press `R`!
    let ext_preset = cadence_core::presets::RackPreset {
        version: cadence_core::presets::RACK_PRESET_VERSION,
        name: "LiveReloadedSynth".into(),
        category: Some("Synth".into()),
        patch: cadence_core::rack::RackPatch::default_synth(),
    };
    cadence_formats::presets::save_preset(
        &presets_dir.join("live-reloaded.preset.json"),
        &ext_preset,
    )
    .unwrap();
    app.press_keys(["R"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PRESETS");
    assert!(
        app.projection(&Default::default())
            .preset_browser()
            .unwrap()
            .items
            .iter()
            .any(|i| i.name == "LiveReloadedSynth"),
        "Pressing R inside PresetBrowser must reload external presets immediately"
    );
    // Move cursor to preview a different preset, then press `s` to save the ORIGINAL untouched patch!
    app.press_keys(["Down", "s"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    assert_eq!(
        app.projection(&Default::default())
            .authoring()
            .unwrap()
            .title,
        "SAVE PRESET"
    );
    assert_eq!(
        app.document().project().voice_patch(rack_id).unwrap(),
        &orig_patch,
        "Pressing s inside PresetBrowser must restore original patch before saving"
    );
    app.press_keys([
        cadence_app::KeyStep::text("MyCustomLead"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap(); // Name
    app.press_keys(["u"]).unwrap(); // Category = Modular -> submits!
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let saved_file = presets_dir.join("mycustomlead.preset.json");
    assert!(
        saved_file.exists(),
        "Save Preset must write <asset_base>/presets/<slug>.preset.json"
    );
    let parsed = cadence_formats::presets::load_preset(&saved_file).unwrap();
    assert_eq!(parsed.name, "MyCustomLead");
    assert_eq!(parsed.category.as_deref(), Some("Modular"));
    assert_eq!(parsed.patch, orig_patch);

    // 4. Assets overlay `r` triggers Action::ReloadSamples!
    app.studio(StudioCommand::OpenPalette).unwrap();
    app.press_keys([cadence_app::KeyStep::text("Inspect Sample Assets")])
        .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "ASSETS");
    let reload_outs = app.press_keys(["r"]).unwrap();
    assert!(
        reload_outs.iter().any(|o| o.samples_changed)
            || app.status().to_ascii_lowercase().contains("sample"),
        "Pressing r in Assets overlay must trigger Action::ReloadSamples (status: {})",
        app.status()
    );
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}
