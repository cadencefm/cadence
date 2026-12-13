//! Integration tests for zone-scoped parameter addressing (`ParamRef::Zone`,
//! `InstrumentParam::Zone`), Rack zone inspector pages, cycle-checked `Bus → Bus`
//! bus routing, `ParamRef::Send` modulation, and unified parameter operations.
use cadence_app::view::{DeckView, GraphEdgeKind, GraphTarget};
use cadence_app::StudioCommand;
use cadence_app::{App, ChainSite, ControlTarget, DeckKind, Detail, MemoryHostIo, RackTab};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::dsp::EnvMode;
use cadence_core::material::{
    Edit, Lane, LiveFlags, Modulation, Node, NodeBody, Placement, Project, TransformOp, ValuePoint,
    ValueUnit, VoiceSlots,
};
use cadence_core::midi_map::{MidiMapping, MidiSource, MidiTarget, MidiValueMode};
use cadence_core::mixer::{MixerParamTarget, Rack, RackRef, RackRole};
use cadence_core::music::NoteEvent;
use cadence_core::params::{InstrumentParam, ParamRef, ValueMode};
use cadence_core::rack::{
    module_sample_key, EnvModule, FilterMode, FilterModule, InPort, ModuleKind, ModuleParam,
    OutModule, PatchCable, RackModule, RackPatch, RackZone, SamplerModule, TriggerMode, VcaModule,
    VcoModule, VoiceSettings, Waveform, ZoneParam,
};
use cadence_core::runtime::{AudioSnapshot, MidiMessage};
use cadence_core::sampler::{SampleData, SampleMetadata};
use cadence_engine::audio::{render_schedule_f32, render_stems_with_samples_report};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn write_half_silent_wav(path: &Path, sample_rate: u32, total_frames: usize, freq_hz: f32) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    let half = total_frames / 2;
    for i in 0..total_frames {
        let s = if i < half {
            0.0
        } else {
            let t = i as f32 / sample_rate as f32;
            (t * freq_hz * std::f32::consts::TAU).sin() * 0.8
        };
        let q = (s * i16::MAX as f32).round() as i16;
        writer.write_sample(q).unwrap();
        writer.write_sample(q).unwrap();
    }
    writer.finalize().unwrap();
}

fn synthetic_sample_data(frames: usize, sample_rate: u32, freq_hz: f32) -> Arc<SampleData> {
    let half = frames / 2;
    let mut ch = Vec::with_capacity(frames);
    for i in 0..frames {
        let s = if i < half {
            0.0
        } else {
            let t = i as f32 / sample_rate as f32;
            (t * freq_hz * std::f32::consts::TAU).sin() * 0.8
        };
        ch.push(s);
    }
    let left = ch.clone().into_boxed_slice();
    let right = Some(ch.into_boxed_slice());
    Arc::new(SampleData {
        path_label: "samples/half_sine.wav".into(),
        resolved_path: PathBuf::from("/virtual/samples/half_sine.wav"),
        name: "half_sine.wav".into(),
        sample_rate,
        channels: 2,
        frames,
        left,
        right,
        peaks: vec![(0.0, 0.0); 16].into_boxed_slice(),
        meta: SampleMetadata::default(),
    })
}

fn note_event(step: u32, degree: i16, velocity: f32, gate: f32) -> NoteEvent {
    NoteEvent::degree(step, degree)
        .with_velocity(Velocity::new(velocity).unwrap())
        .with_gate(NoteGate::new(gate).unwrap())
}

fn build_hybrid_kit_project(sample_rel: &str) -> Project {
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(2).unwrap();
    p.master.out.gain = 1.0;

    let bd_zone = RackZone {
        id: 1,
        name: "BD".into(),
        low_midi: 36,
        high_midi: 36,
        root_midi: 36,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    level: 0.75,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 6_000.0,
                    resonance: 0.1,
                    drive: 0.0,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                4,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    hold_ms: 0.0,
                    decay_ms: 250.0,
                    sustain: 0.6,
                    release_ms: 80.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                }),
            ),
            RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, 2, InPort::In, 1.0),
            PatchCable::new(2, 2, 3, InPort::In, 1.0),
            PatchCable::new(3, 3, 5, InPort::In, 1.0),
            PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
        ],
    };

    let smp_zone = RackZone {
        id: 2,
        name: "SMP".into(),
        low_midi: 48,
        high_midi: 48,
        root_midi: 48,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(
                1,
                "Sampler",
                ModuleKind::Sampler(SamplerModule {
                    path: Some(sample_rel.into()),
                    one_shot: true,
                    root_midi: 48,
                    ..SamplerModule::default()
                }),
            ),
            RackModule::new(
                2,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 18_500.0,
                    resonance: 0.08,
                    drive: 0.0,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                4,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.5,
                    hold_ms: 0.0,
                    decay_ms: 500.0,
                    sustain: 1.0,
                    release_ms: 50.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                }),
            ),
            RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, 2, InPort::In, 1.0),
            PatchCable::new(2, 2, 3, InPort::In, 1.0),
            PatchCable::new(3, 3, 5, InPort::In, 1.0),
            PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
        ],
    };

    let kit = RackPatch {
        kit_name: "HybridKit".into(),
        zones: vec![bd_zone, smp_zone],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins: Vec::new(),
    };
    let mut kit_rack = Rack::voice(10, "KIT", kit);
    kit_rack.out.gain = 1.0;
    p.racks = vec![kit_rack];

    // Project root is C4 (60); compute exact 1-based chromatic degrees for MIDI 36 (BD) and 48 (SMP).
    p.root_midi = 60;
    p.scale = (0..12).collect();
    let (bd_deg, _) = cadence_core::music::midi_to_degree(p.root_midi, &p.scale, 36, 0);
    let (smp_deg, _) = cadence_core::music::midi_to_degree(p.root_midi, &p.scale, 48, 0);
    p.nodes = vec![
        Node::named(
            20,
            "KitNotes",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![
                    note_event(0, bd_deg, 0.85, 4.0),
                    note_event(8, smp_deg, 0.85, 4.0),
                ],
            },
        ),
        Node::named(
            21,
            "Sweep",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.0,
                    },
                    ValuePoint {
                        step: 15,
                        value: 1.0,
                    },
                ],
            },
        ),
        Node::named(
            22,
            "LowVal",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.15,
                }],
            },
        ),
    ];
    p.lanes = vec![Lane {
        id: 40,
        name: "Drums".into(),
        rack: 10,
        voice: VoiceSlots::default(),
        launch: Vec::new(),
        placements: vec![Placement::new(50, 20, 0, 32)],
    }];
    p.validate().unwrap();
    p
}

fn rms_stereo(frames: &[[f32; 2]]) -> (f64, f64) {
    if frames.is_empty() {
        return (0.0, 0.0);
    }
    let (mut sl, mut sr) = (0.0_f64, 0.0_f64);
    for &[l, r] in frames {
        sl += f64::from(l) * f64::from(l);
        sr += f64::from(r) * f64::from(r);
    }
    let n = frames.len() as f64;
    ((sl / n).sqrt(), (sr / n).sqrt())
}

fn high_freq_diff_rms(frames: &[[f32; 2]]) -> f64 {
    if frames.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for w in frames.windows(2) {
        let dl = f64::from(w[1][0] - w[0][0]);
        let dr = f64::from(w[1][1] - w[0][1]);
        sum += 0.5 * (dl * dl + dr * dr);
    }
    (sum / (frames.len() - 1) as f64).sqrt()
}

#[test]
fn zone_params_commands_macros_mods_plocks_midi_pruning_and_audio_diffs() {
    let dir = tempfile::tempdir().unwrap();
    let sample_rel = "samples/half_sine.wav";
    let sample_abs = dir.path().join(sample_rel);
    let sample_frames = 12_000usize; // 0.25 s at 48 kHz; first 6000 frames silent, second 6000 loud 440 Hz!
    write_half_silent_wav(&sample_abs, 48_000, sample_frames, 440.0);

    let project = build_hybrid_kit_project(sample_rel);
    let save_path = dir.path().join("project.json");
    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&save_path));
    let mut app = crate::common::app_with_os_io(project, save_path, lib);
    assert!(app.ready(), "synthetic zone sample must load cleanly");

    // 1. Typed `Action::SetParam` addresses zone & module parameters directly.
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Module {
            rack: 10,
            zone: 1,
            module: 2,
            param: ModuleParam::Cutoff,
        },
        value: 1200.0,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Zone {
            rack: 10,
            zone: 1,
            param: ZoneParam::Gain,
        },
        value: 6.0,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Zone {
            rack: 10,
            zone: 2,
            param: ZoneParam::Pan,
        },
        value: 1.0,
    })
    .unwrap();
    {
        let kit = app.document().project().voice_patch(10).unwrap();
        assert!((kit.zones[0].gain_db - 6.0).abs() < 1e-4);
        let bd_cutoff = kit
            .read_param_native(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            })
            .unwrap();
        assert!((bd_cutoff - 1200.0).abs() < 1.0);
        assert!((kit.zones[1].pan - 1.0).abs() < 1e-4);
    }

    // 2. Render audio diff: Zone Gain +6 dB, Zone Pan R100, Synth Zone Cutoff, and frame-based static Macro.
    let base_proj = build_hybrid_kit_project(sample_rel);
    let bank = app.assets().resolved().bank();
    assert!(
        bank.iter().any(|(k, _)| *k == module_sample_key(10, 2, 1)),
        "zone 2 Sampler module must be in sample bank"
    );

    let base_score = base_proj.compile().unwrap();
    let (_, base_audio) =
        render_schedule_f32(&[(0, &base_score)], 0, 16, bank.clone(), 48_000).unwrap();
    let bd_window = 0..12_000;
    let smp_start_frame = (8.0 * base_score.step_seconds() * 48_000.0).round() as usize;
    let smp_first_half = smp_start_frame..(smp_start_frame + 5_000);

    // 2a. Zone Gain +6 dB produces measurably louder BD RMS (unclamped linear gain scalar).
    let mut gain_proj = base_proj.clone();
    gain_proj
        .apply(Edit::SetParam {
            address: ParamRef::Zone {
                rack: 10,
                zone: 1,
                param: ZoneParam::Gain,
            },
            value: 6.0,
        })
        .unwrap();
    let gain_score = gain_proj.compile().unwrap();
    let (_, gain_audio) =
        render_schedule_f32(&[(0, &gain_score)], 0, 16, bank.clone(), 48_000).unwrap();
    let (base_l, _) = rms_stereo(&base_audio[bd_window.clone()]);
    let (gain_l, _) = rms_stereo(&gain_audio[bd_window.clone()]);
    assert!(
        gain_l > base_l * 1.7,
        "+6 dB ZoneParam::Gain must boost voice output (~2x): base={base_l}, gain={gain_l}"
    );

    // 2b. Zone Pan R100 routes BD energy strictly to Right channel.
    let mut pan_proj = base_proj.clone();
    pan_proj
        .apply(Edit::SetParam {
            address: ParamRef::Zone {
                rack: 10,
                zone: 1,
                param: ZoneParam::Pan,
            },
            value: 1.0,
        })
        .unwrap();
    let pan_score = pan_proj.compile().unwrap();
    let (_, pan_audio) =
        render_schedule_f32(&[(0, &pan_score)], 0, 16, bank.clone(), 48_000).unwrap();
    let (pan_l, pan_r) = rms_stereo(&pan_audio[bd_window.clone()]);
    assert!(
        pan_r > 0.05 && pan_l < pan_r * 0.05,
        "ZoneParam::Pan = R100 must pan BD hard right: L={pan_l}, R={pan_r}"
    );

    // 2c. Continuous ModuleParam::Cutoff modulation darkens BD dramatically vs bright base.
    let mut cut_proj = base_proj.clone();
    cut_proj
        .apply(Edit::PutModulation {
            modulation: Modulation {
                id: 90,
                name: "BD Dark".into(),
                target: ParamRef::Module {
                    rack: 10,
                    zone: 1,
                    module: 2,
                    param: ModuleParam::Cutoff,
                },
                node: 22, // Hold 0.15 => low cutoff
            },
        })
        .unwrap();
    let cut_score = cut_proj.compile().unwrap();
    let (_, cut_audio) =
        render_schedule_f32(&[(0, &cut_score)], 0, 16, bank.clone(), 48_000).unwrap();
    let hf_base = high_freq_diff_rms(&base_audio[bd_window.clone()]);
    let hf_cut = high_freq_diff_rms(&cut_audio[bd_window.clone()]);
    assert!(
        hf_cut < hf_base * 0.4,
        "Modulated ModuleParam::Cutoff must measurably attenuate HF content: base={hf_base}, cut={hf_cut}"
    );

    // 2d. Static Macro bound to frame-based `ModuleParam::SampleStart` emits a constant ModLane
    // in ScoreWindow so the engine skips the silent first half of `half_sine.wav` and plays the
    // 440 Hz sine immediately at step 8.
    let mut frame_macro_proj = base_proj.clone();
    let mut mac = cadence_core::macros::MacroControl::new(0, "StartMacro");
    mac.value = 1.0;
    mac.bindings.push(cadence_core::macros::MacroBinding {
        target: ParamRef::Module {
            rack: 10,
            zone: 2,
            module: 1,
            param: ModuleParam::SampleStart,
        },
        min: 0.0,
        max: 0.55,
    });
    frame_macro_proj
        .apply(Edit::PutMacro { macro_control: mac })
        .unwrap();
    let frame_macro_score = frame_macro_proj.compile().unwrap();
    let frame_lane = frame_macro_score
        .frame_lanes
        .iter()
        .find(|l| {
            l.target
                == InstrumentParam::Module {
                    zone: 2,
                    module: 1,
                    param: ModuleParam::SampleStart,
                }
        })
        .expect("static macro drives SampleStart at trigger time");
    assert!(!frame_lane.values.is_empty());
    assert!(frame_lane
        .values
        .iter()
        .all(|&value| value == cadence_core::score::FrameValue::Normalized(0.55)));
    let (_, frame_macro_audio) =
        render_schedule_f32(&[(0, &frame_macro_score)], 0, 16, bank.clone(), 48_000).unwrap();
    let (base_smp_l, _) = rms_stereo(&base_audio[smp_first_half.clone()]);
    let (macro_smp_l, _) = rms_stereo(&frame_macro_audio[smp_first_half.clone()]);
    assert!(
        base_smp_l < 0.01 && macro_smp_l > 0.15,
        "static macro SampleStart must skip silent first half: base={base_smp_l}, macro={macro_smp_l}"
    );

    // 2e. Continuous ZoneParam::Pan modulation sweeps a single ringing voice smoothly L -> R!
    let mut sweep_proj = base_proj.clone();
    sweep_proj
        .apply(Edit::PutModulation {
            modulation: Modulation {
                id: 91,
                name: "BD Pan Sweep".into(),
                target: ParamRef::Zone {
                    rack: 10,
                    zone: 1,
                    param: ZoneParam::Pan,
                },
                node: 21, // Ramp 0.0 -> 1.0 across 16 steps
            },
        })
        .unwrap();
    if let NodeBody::Notes { events, .. } = &mut sweep_proj.nodes[0].body {
        events.retain(|ev| ev.step == 0); // isolate BD so SMP doesn't overlap centered at step 8
        events[0].gate = NoteGate::new(14.0).unwrap();
    }
    let sweep_score = sweep_proj.compile().unwrap();
    let (_, sweep_audio) =
        render_schedule_f32(&[(0, &sweep_score)], 0, 16, bank.clone(), 48_000).unwrap();
    let (early_l, early_r) = rms_stereo(&sweep_audio[200..4_000]);
    let (late_l, late_r) = rms_stereo(&sweep_audio[72_000..82_000]);
    assert!(
        early_l > early_r * 2.0 && late_r > late_l * 2.0,
        "Continuous ZoneParam::Pan must sweep a ringing voice from L to R: early=({early_l},{early_r}), late=({late_l},{late_r})"
    );

    // 3. Typed Actions: BindMacro, SetMacro, AddModulation, Wrap(TransformOp::Control) on zone/module targets!
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Module {
            rack: 10,
            zone: 1,
            module: 2,
            param: ModuleParam::Cutoff,
        },
        min: 0.1,
        max: 0.9,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::SetMacro {
        index: 0,
        value: 0.5,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 1,
        target: ParamRef::Module {
            rack: 10,
            zone: 2,
            module: 1,
            param: ModuleParam::SampleStart,
        },
        min: 0.0,
        max: 0.5,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 2,
        target: ParamRef::Module {
            rack: 10,
            zone: 1,
            module: 1,
            param: ModuleParam::Tune,
        },
        min: 0.25,
        max: 0.75,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "BDMod".into(),
        target: ParamRef::Module {
            rack: 10,
            zone: 1,
            module: 2,
            param: ModuleParam::Resonance,
        },
        node: 21,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "BDVcoMod".into(),
        target: ParamRef::Module {
            rack: 10,
            zone: 1,
            module: 1,
            param: ModuleParam::Tune,
        },
        node: 21,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "SMPMod".into(),
        target: ParamRef::Module {
            rack: 10,
            zone: 2,
            module: 2,
            param: ModuleParam::Cutoff,
        },
        node: 22,
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(50),
        transform: TransformOp::Control {
            target: "BD.Filter.cutoff".into(),
        },
        side: vec![21],
        name: None,
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(50),
        transform: TransformOp::Control {
            target: "BD.VCO.tune".into(),
        },
        side: vec![21],
        name: None,
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(50),
        transform: TransformOp::Control {
            target: "SMP.Sampler.sample_start".into(),
        },
        side: vec![22],
        name: None,
    })
    .unwrap();
    assert!(
        app.document().project().check_control_warnings().is_empty(),
        "all 3 zone-qualified Control stages must resolve cleanly on HybridKit: {:?}",
        app.document().project().check_control_warnings()
    );
    assert!(app.document().project().modulations.len() >= 3);
    assert_eq!(
        app.document()
            .project()
            .macro_control(0)
            .unwrap()
            .bindings
            .len(),
        1
    );

    // Verify Signal Graph renders Macro + Modulation edges targeting parent Sound Rack!
    let snap = AudioSnapshot::default();
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let fv_graph = app.frame_view(&snap, "test");
    let graph_view = fv_graph
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Graph(gv) => Some(gv),
            _ => None,
        })
        .expect("GraphDeckView");
    let rack_pos = graph_view
        .columns
        .iter()
        .flat_map(|c| c.nodes.iter())
        .find(|n| n.target == GraphTarget::Rack(RackRef::Rack(10)))
        .map(|n| (n.col, n.row))
        .expect("KIT node in graph");
    assert!(
        graph_view
            .edges
            .iter()
            .any(|e| e.kind == GraphEdgeKind::Macro && (e.to_col, e.to_row) == rack_pos),
        "Signal Graph must emit Macro edge from M1 to parent Rack for ParamRef::Module"
    );
    assert!(
        graph_view
            .edges
            .iter()
            .any(|e| e.kind == GraphEdgeKind::Modulation && (e.to_col, e.to_row) == rack_pos),
        "Signal Graph must emit Modulation edge to parent Rack for InstrumentParam::Module"
    );

    // 4. MIDI Learn + Live MIDI CC Recording on a ParamRef::Module control in the Rack Panel!
    app.studio(StudioCommand::OpenRack(RackRef::Rack(10)))
        .unwrap();
    app.view(cadence_app::ViewOp::ZoneSelect {
        rack: Some(10),
        zone: "BD".into(),
    })
    .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    // Pill 0 is always Rack overview, so pill 1 = VCO (#1), pill 2 = Filter (#2).
    app.view(cadence_app::Cursor::Panel(2)).unwrap();
    let bd_cutoff_addr = ParamRef::Module {
        rack: 10,
        zone: 1,
        module: 2,
        param: ModuleParam::Cutoff,
    };
    let cutoff_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Param(a) if a == bd_cutoff_addr))
        .expect("Cutoff control on BD Filter Panel");
    app.view(cadence_app::Cursor::Control(cutoff_idx)).unwrap();
    // Live modulated readout in RackLensView reflects Macro 1 on BD Cutoff!
    let fv_inst = app.frame_view(&snap, "test");
    let rack_deck = fv_inst
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(rv) => Some(rv),
            _ => None,
        })
        .expect("RackLensView");
    assert!(
        rack_deck.controls[cutoff_idx].controlled,
        "BD Cutoff must report controlled=true when bound to Macro 1"
    );
    assert!(
        rack_deck.controls[cutoff_idx].display.contains('→'),
        "Live modulated BD Cutoff should show 'base → live' readout, got '{}'",
        rack_deck.controls[cutoff_idx].display
    );

    // Arm MIDI Learn on BD Cutoff, send CC 74, verify mapping + live CC dispatch + Live CC Recording!
    app.studio(cadence_app::StudioCommand::MidiLearn).unwrap();
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 100,
    })
    .unwrap();
    assert!(
        app.midi_surface()
            .midi_badge_for_param(bd_cutoff_addr)
            .is_some(),
        "MIDI Learn must bind CC 74 to ParamRef::Module"
    );
    // Toggle MIDI CC Recording, start transport, sweep CC 74 across current value (soft-takeover
    // pickup) then move to 40 -> records direct Rack module modulation!
    app.studio(cadence_app::StudioCommand::ToggleMidiRecord)
        .unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    let cur_cc = (app
        .parameters()
        .read_param_normalized(bd_cutoff_addr)
        .unwrap()
        * 127.0)
        .round() as u8;
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: cur_cc,
    })
    .unwrap();
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 40,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    assert!(
        app.document().project().modulations.iter().any(|m| {
            m.target
                == ParamRef::Module {
                    rack: 10,
                    zone: 1,
                    module: 2,
                    param: ModuleParam::Cutoff,
                }
        }),
        "Live MIDI CC Rec must record a Modulation targeting ParamRef::Module"
    );

    // 5. Pruning: deleting zone 2 (SMP) via `Action::ZoneRemove` must cleanly prune SMP's MacroBinding
    // and Modulation without failing project validation, while rack-agnostic Control transforms
    // report a warning via `check_control_warnings`.
    app.view(cadence_app::ViewOp::ZoneSelect {
        rack: Some(10),
        zone: "SMP".into(),
    })
    .unwrap();
    app.author(cadence_app::RackOp::ZoneRemove { rack: Some(10) })
        .unwrap();
    app.document().project().validate().unwrap();
    assert!(
        app.document()
            .project()
            .macro_control(1)
            .unwrap()
            .bindings
            .is_empty(),
        "Deleting SMP zone must prune its MacroBinding"
    );
    assert!(
        !app.document()
            .project()
            .modulations
            .iter()
            .any(|m| matches!(
                m.target,
                ParamRef::Module {
                    rack: 10,
                    zone: 2,
                    ..
                } | ParamRef::Zone {
                    rack: 10,
                    zone: 2,
                    ..
                }
            )),
        "Deleting SMP zone must prune its Modulation"
    );
    assert!(
        app.document()
            .project()
            .check_control_warnings()
            .iter()
            .any(|w| w.target.as_deref() == Some("SMP.Sampler.sample_start")),
        "Deleting SMP zone must surface a control warning for unresolved SMP.Sampler.sample_start"
    );

    // Deleting Filter module via `Action::RackRemoveModule` must cleanly prune Filter's Macro and Modulations!
    app.view(cadence_app::ViewOp::ZoneSelect {
        rack: Some(10),
        zone: "BD".into(),
    })
    .unwrap();
    app.author(cadence_app::RackOp::RemoveModule {
        rack: 10,
        zone: 1,
        module: 2,
    })
    .unwrap();
    app.document().project().validate().unwrap();
    assert!(
        app.document()
            .project()
            .macro_control(0)
            .unwrap()
            .bindings
            .is_empty(),
        "Deleting BD Filter module must prune its MacroBinding"
    );
    assert!(
        !app.document()
            .project()
            .modulations
            .iter()
            .any(|m| matches!(
                m.target,
                ParamRef::Module {
                    rack: 10,
                    zone: 1,
                    module: 2,
                    ..
                }
            )),
        "Deleting BD Filter module must prune its Modulations"
    );
    assert!(
        app.document()
            .project()
            .check_control_warnings()
            .iter()
            .any(|w| w.target.as_deref() == Some("BD.Filter.cutoff")),
        "Deleting BD Filter module must surface a control warning for unresolved BD.Filter.cutoff"
    );

    // Swapping zone 1 from VCO synth -> Sampler via `Action::ZoneLoadPreset` must prune VCO-only
    // MacroBinding and Modulation while flagging BD.VCO.tune as an unresolved Control warning!
    app.author(cadence_app::RackOp::ZoneLoadPreset {
        rack: Some(10),
        preset: "blank".into(),
    })
    .unwrap();
    app.document().project().validate().unwrap();
    assert!(
        app.document()
            .project()
            .macro_control(2)
            .unwrap()
            .bindings
            .is_empty(),
        "Swapping BD from VCO synth to Sampler must prune VCO-only MacroBinding"
    );
    assert!(
        !app.document()
            .project()
            .modulations
            .iter()
            .any(|m| matches!(
                m.target,
                ParamRef::Module {
                    rack: 10,
                    zone: 1,
                    param: ModuleParam::Tune,
                    ..
                }
            )),
        "Swapping BD from VCO synth to Sampler must prune VCO-only Modulations"
    );
    assert!(
        app.document().project()
            .check_control_warnings()
            .iter()
            .any(|w| w.target.as_deref() == Some("BD.VCO.tune")),
        "Swapping BD from VCO synth to Sampler must surface a control warning for unresolved BD.VCO.tune"
    );
}

#[test]
fn rack_zone_inspector_panel_pages_and_undo_coalescing() {
    let io = Arc::new(MemoryHostIo::default());
    let sample_path = "/virtual/samples/half_sine.wav";
    io.insert_sample(sample_path, synthetic_sample_data(12_000, 48_000, 440.0));

    let project = build_hybrid_kit_project("samples/half_sine.wav");
    let mut app =
        App::new_with_host_io(project, PathBuf::from("/virtual/project.json"), io).unwrap();

    app.studio(StudioCommand::OpenRack(RackRef::Rack(10)))
        .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);

    // Switch across all 3 Eurorack tabs cleanly via `V` Lens Pie: Panel -> Patchbay -> Zones -> Panel!
    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    app.press_keys(["v", "r"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
    app.press_keys(["v", "w"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);

    // Step from Rack overview (pill 0) -> VCO (pill 1) -> Filter (pill 2) on BD zone (`z1`) and verify Drive control!
    app.view(cadence_app::Cursor::Panel(2)).unwrap();
    let drive_addr = ParamRef::Module {
        rack: 10,
        zone: 1,
        module: 2,
        param: ModuleParam::Drive,
    };
    let drive_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Param(a) if a == drive_addr))
        .expect("Drive control on BD Filter Panel");
    app.view(cadence_app::Cursor::Control(drive_idx)).unwrap();

    // Undo coalescing on continuous pointer drag: 4 drag updates => ONE undo step!
    let read_drive = |app: &App| {
        app.document()
            .project()
            .voice_patch(10)
            .unwrap()
            .read_param_native(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Drive,
            })
            .unwrap()
    };
    let base_drive = read_drive(&app);
    let base_norm = app.parameters().read_param_normalized(drive_addr).unwrap();
    app.begin_drag();
    for step in 1..=4 {
        app.pointer_drag(cadence_app::pointer::DragOp::SetParamNormalized {
            address: drive_addr,
            norm: (base_norm + step as f32 * 0.04).min(1.0),
        })
        .unwrap();
    }
    app.end_drag();
    let nudged_drive = read_drive(&app);
    assert!(nudged_drive > base_drive + 0.02);
    app.press_keys(["Ctrl+z"]).unwrap();
    let undone_drive = read_drive(&app);
    assert!(
        (undone_drive - base_drive).abs() < 1e-5,
        "Coalesced Rack module param edits must revert in one undo step"
    );

    // Switch to Zones tab (`v r`), select SMP zone (`SelectRackZone`), switch to Panel (`v w`) on SMP zone!
    app.press_keys(["v", "r"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
    app.pointer_lens(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(cadence_app::pointer::SoundOp::SelectRackZone(1)),
    )
    .unwrap();
    app.press_keys(["v", "w"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);
    assert_eq!(app.editor().workspace().rack_ui().zone_cursor, 1);

    // Collect every ModuleParam exposed across all 5 module pills (slots 1..=5 after pill 0 Rack overview) of SMP (`Sampler`, `Filter`, `VCA`, `Amp Env`, `Out`).
    let mut exposed = Vec::new();
    for slot in 1..=5 {
        app.view(cadence_app::Cursor::Panel(slot)).unwrap();
        for c in app.controls().rows() {
            if let ControlTarget::Param(ParamRef::Module {
                rack: 10,
                zone: 2,
                param,
                ..
            }) = c.target
            {
                exposed.push(param);
            }
        }
    }
    for required in [
        ModuleParam::Fine,
        ModuleParam::LoopStart,
        ModuleParam::LoopEnd,
        ModuleParam::LoopXfade,
        ModuleParam::Attack,
        ModuleParam::Decay,
        ModuleParam::Sustain,
        ModuleParam::Release,
        ModuleParam::Resonance,
        ModuleParam::Pan,
    ] {
        assert!(
            exposed.contains(&required),
            "SMP zone Panel pills must expose {required:?}, saw {exposed:?}"
        );
    }

    // `v r` switches cleanly back from Panel -> Zones.
    app.press_keys(["v", "r"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
}

#[test]
fn group_to_group_routing_ui_cycler_cycle_rejection_graph_and_stems() {
    let dir = tempfile::tempdir().unwrap();
    let p = Project::demo();
    let proj_path = dir.path().join("project.json");
    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
    let mut app = crate::common::app_with_os_io(p, proj_path, lib);

    // Create two Bus racks: SubBus and MasterBus.
    app.author(cadence_app::RackOp::CreateRack {
        name: "SubBus".into(),
        role: RackRole::Bus,
        sound: None,
    })
    .unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "MasterBus".into(),
        role: RackRole::Bus,
        sound: None,
    })
    .unwrap();
    let sub_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "SubBus")
        .unwrap()
        .id;
    let master_bus_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "MasterBus")
        .unwrap()
        .id;
    let first_voice_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.role() == RackRole::Voice)
        .unwrap()
        .id;

    // Route Voice -> SubBus -> MasterBus -> Master via `Action::SetRackOutput`.
    let voice_name = app
        .document()
        .project()
        .rack(first_voice_id)
        .unwrap()
        .name
        .clone();
    app.author(cadence_app::RackOp::SetRackOutput {
        rack: first_voice_id,
        output: RackRef::Rack(sub_id),
    })
    .unwrap();
    app.author(cadence_app::RackOp::SetRackOutput {
        rack: sub_id,
        output: RackRef::Rack(master_bus_id),
    })
    .unwrap();
    assert_eq!(
        app.document().project().rack(sub_id).unwrap().out.output,
        RackRef::Rack(master_bus_id)
    );

    // Self-loop and 2-hop cycle are rejected with clear errors!
    let self_err = app
        .author(cadence_app::RackOp::SetRackOutput {
            rack: sub_id,
            output: RackRef::Rack(sub_id),
        })
        .unwrap_err()
        .to_string();
    assert!(
        self_err.to_ascii_lowercase().contains("itself")
            || self_err.to_ascii_lowercase().contains("cycle"),
        "self-loop error: {self_err}"
    );
    let cycle_err = app
        .author(cadence_app::RackOp::SetRackOutput {
            rack: master_bus_id,
            output: RackRef::Rack(sub_id),
        })
        .unwrap_err()
        .to_string();
    assert!(
        cycle_err.to_ascii_lowercase().contains("cycle"),
        "2-hop cycle error: {cycle_err}"
    );

    // UI RackOutput cycler on MasterBus excludes SubBus (would form cycle!) and MasterBus itself.
    app.studio(StudioCommand::OpenRack(RackRef::Rack(master_bus_id)))
        .unwrap();
    let out_idx = app
        .controls()
        .for_detail(Detail::Rack(RackRef::Rack(master_bus_id)))
        .iter()
        .position(|c| matches!(c.target, ControlTarget::RackOutput(id) if id == master_bus_id))
        .expect("RackOutput control on Bus rack");
    let valid =
        cadence_core::mixer::valid_output_targets(&app.document().project().racks, master_bus_id);
    assert!(valid.contains(&RackRef::Master));
    assert!(!valid.contains(&RackRef::Rack(master_bus_id)));
    assert!(!valid.contains(&RackRef::Rack(sub_id)));
    assert!(out_idx < 16);

    // Signal Graph renders SubBus -> MasterBus and MasterBus -> Master routing cables!
    let snap = AudioSnapshot::default();
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let fv = app.frame_view(&snap, "test");
    let gv = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Graph(g) => Some(g),
            _ => None,
        })
        .expect("GraphDeckView");
    let pos_of = |target: GraphTarget| {
        gv.columns
            .iter()
            .flat_map(|c| c.nodes.iter())
            .find(|n| n.target == target)
            .map(|n| (n.col, n.row))
            .unwrap()
    };
    let sub_pos = pos_of(GraphTarget::Rack(RackRef::Rack(sub_id)));
    let mb_pos = pos_of(GraphTarget::Rack(RackRef::Rack(master_bus_id)));
    let mst_pos = pos_of(GraphTarget::Rack(RackRef::Master));
    assert!(gv.edges.iter().any(|e| {
        e.kind == GraphEdgeKind::Routing
            && (e.from_col, e.from_row) == sub_pos
            && (e.to_col, e.to_row) == mb_pos
    }));
    assert!(gv.edges.iter().any(|e| {
        e.kind == GraphEdgeKind::Routing
            && (e.from_col, e.from_row) == mb_pos
            && (e.to_col, e.to_row) == mst_pos
    }));

    // Stem export: muting grandparent MasterBus skips `first_voice_id` stem cleanly!
    let mut flags = LiveFlags::default();
    flags.muted_racks.insert(master_bus_id);
    let stems_dir = dir.path().join("stems");
    let report = render_stems_with_samples_report(
        app.document().project(),
        &flags,
        Vec::new(),
        &stems_dir,
        0,
        16,
        24_000,
    )
    .unwrap();
    assert!(
        !report
            .stem_paths
            .iter()
            .any(|p| p.to_string_lossy().contains(&voice_name)),
        "Voice rack routed through muted grandparent Bus must be skipped in stems: {:?}",
        report.stem_paths
    );
}

#[test]
fn param_address_send_modulation_compilation_views_and_midi_cc() {
    let mut app = App::new_in_memory(Project::demo(), "unused.json".into()).unwrap();
    let src_rack = app.document().project().racks[0].id;
    let ret_rack = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.role() == RackRole::Return)
        .unwrap()
        .id;

    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("SendRamp".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.1,
                },
                ValuePoint {
                    step: 8,
                    value: 0.9,
                },
            ],
        },
    })
    .unwrap();
    let node_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("SendRamp"))
        .unwrap()
        .id;

    // 1. Validation rejects Return as source and Voice as target.
    let mut bad = app.document().project().clone();
    bad.modulations.push(Modulation {
        id: 9001,
        name: "BadSrc".into(),
        target: ParamRef::Send {
            rack: RackRef::Rack(ret_rack),
            target: ret_rack,
        },
        node: node_id,
    });
    assert!(bad.validate().is_err());

    let mut bad2 = app.document().project().clone();
    bad2.modulations.push(Modulation {
        id: 9002,
        name: "BadDst".into(),
        target: ParamRef::Send {
            rack: RackRef::Rack(src_rack),
            target: src_rack,
        },
        node: node_id,
    });
    assert!(bad2.validate().is_err());

    // 2. Typed `Action::AddModulation` on `ParamRef::Send` compiles & synthesizes MixerParamTarget::Send.
    let ret_name = app
        .document()
        .project()
        .rack(ret_rack)
        .unwrap()
        .name
        .clone();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "SendAuto".into(),
        target: ParamRef::Send {
            rack: RackRef::Rack(src_rack),
            target: ret_rack,
        },
        node: node_id,
    })
    .unwrap();

    let compiled = app.document().project().compile().unwrap();
    let target = MixerParamTarget::Send {
        rack: RackRef::Rack(src_rack),
        target: ret_rack,
    };
    assert!((compiled.resolve_mixer_param(target, 0.0) - 0.1).abs() < 1e-4);
    assert!((compiled.resolve_mixer_param(target, 8.0) - 0.9).abs() < 1e-4);

    // 3. Projects to MixerDeckView, Detail::Rack controls, and GraphDeckView.
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let mview = app
        .frame_view(&AudioSnapshot::default(), "ready")
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .expect("Mixer deck visible");
    let rack_view = mview
        .racks
        .iter()
        .find(|r| r.rack == RackRef::Rack(src_rack))
        .unwrap();
    assert!(
        rack_view
            .sends
            .iter()
            .any(|(n, amt)| n == &ret_name && (*amt - 0.1).abs() < 1e-3),
        "MixerDeckView must project live modulated Send amount"
    );

    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let graph = app
        .frame_view(&AudioSnapshot::default(), "ready")
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Graph(g) => Some(g),
            _ => None,
        })
        .expect("Graph deck visible");
    assert!(
        graph.edges.iter().any(|e| {
            e.kind == GraphEdgeKind::Modulation
                && graph.columns[e.from_col].nodes[e.from_row].target == GraphTarget::Node(node_id)
                && graph.columns[e.to_col].nodes[e.to_row].target
                    == GraphTarget::Rack(RackRef::Rack(src_rack))
        }),
        "GraphDeckView must show Modulation edge from SendRamp to source rack"
    );
    assert!(
        graph.edges.iter().any(|e| {
            e.kind == GraphEdgeKind::Routing
                && graph.columns[e.from_col].nodes[e.from_row].target
                    == GraphTarget::Rack(RackRef::Rack(src_rack))
                && graph.columns[e.to_col].nodes[e.to_row].target
                    == GraphTarget::Rack(RackRef::Rack(ret_rack))
        }),
        "GraphDeckView must show Routing edge from source rack to Return"
    );

    // 4. Enter on Send row in Detail::Rack opens unified ValueInput, and `Action::SetParam` writes it too.
    app.studio(StudioCommand::OpenRack(RackRef::Rack(src_rack)))
        .unwrap();
    let controls = app.controls().rows();
    let send_row = controls
        .iter()
        .position(|c| c.group == "SENDS" && c.controlled)
        .expect("modulated Send row in Detail::Rack");
    app.view(cadence_app::Cursor::Control(send_row)).unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
    assert!(app
        .projection(&Default::default())
        .value_entry()
        .unwrap()
        .subtitle
        .contains("SEND"));
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Send {
            rack: RackRef::Rack(src_rack),
            target: ret_rack,
        },
        value: 0.45,
    })
    .unwrap();
    let send_val = app
        .document()
        .project()
        .rack(src_rack)
        .unwrap()
        .out
        .sends
        .iter()
        .find(|s| s.target == ret_rack)
        .unwrap()
        .amount;
    assert!((send_val - 0.45).abs() < 1e-4);

    // 5. Live MIDI CC recording (`R`) on ParamRef::Send records a Modulation targeting ParamRef::Send.
    let rack2 = app.document().project().racks[1].id;
    let send_addr = ParamRef::Send {
        rack: RackRef::Rack(rack2),
        target: ret_rack,
    };
    let mut fixture = app.config().clone();
    fixture.show_output_monitor = app.editor().workspace().monitor_visible();
    fixture.midi_mappings.push(MidiMapping {
        id: 501,
        label: "Rack2 Send".into(),
        source: MidiSource::Cc {
            channel: None,
            cc: 91,
        },
        target: MidiTarget::Param { address: send_addr },
        mode: MidiValueMode::Absolute,
        min: 0.0,
        max: 1.0,
        invert: false,
        pickup: false,
    });
    app.apply_config(fixture).unwrap();
    app.set_config_persist_on_change(false);
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleMidiRecord)
        .unwrap();
    let _ = app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 91,
        value: 100,
    });
    assert!(
        app.document().project().modulations.iter().any(|m| {
            m.target
                == ParamRef::Send {
                    rack: RackRef::Rack(rack2),
                    target: ret_rack,
                }
        }),
        "Live MIDI CC recording must create a Modulation targeting ParamRef::Send"
    );
}

#[test]
fn step_gate_reaches_64_step_ceiling_on_pointer_resize() {
    let mut app = App::new_in_memory(Project::demo(), "gate_ceiling.json".into()).unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("LongGate".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![note_event(0, 1, 0.8, 1.0)],
        },
    })
    .unwrap();
    let node_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("LongGate"))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: node_id })
        .unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::SetPatternNoteGate {
        step: 0,
        voice: 0,
        gate: 80.0,
    })
    .unwrap();
    let node = app.document().project().node(node_id).unwrap();
    let gate = match &node.body {
        NodeBody::Notes { events, .. } => events[0].gate.as_f32(),
        other => panic!("expected Notes, got {other:?}"),
    };
    assert!(
        gate > 16.5 && (gate - 64.0).abs() < 1e-3,
        "NoteEvent.gate must reach 64.0 ceiling, got {gate}"
    );
}
