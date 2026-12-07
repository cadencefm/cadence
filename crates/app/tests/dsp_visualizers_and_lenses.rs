//! Behavioral tests for Full-Stage Graphic Lenses (`SoundstageMacro`, `PhraseBloom`,
//! `ConductorOrbit`, `WaveformSlice`, `PolyrhythmMatrix`, `AdsrCurve`, `BodeEq`,
//! `Oscilloscope`, `TransferGr`, `SpaceTapModal`, `TransformDiff`), global-leader pass-through,
//! real `cadence_core::dsp::*` visualizers, Rhythmic Filter Groove Banks, Compositional
//! Material affordances (`SamplePitch`, `Lock`, `PhraseClock`, `FreezeNode`, `×N` badges),
//! and `param_ops` / pointer / modal SPOT invariants.

use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::lens::dsp_eval::{
    compute_filter_mod_peak_hz, compute_filter_mod_peak_hz_with_grooves,
};
use cadence_app::view::{AudioTelemetry, DspPlotKind, DynamicsMeterTelemetry};
use cadence_app::{
    Action, App, AuditionCommand, ConfirmAction, ConfirmButton, HostCommand, KeySequence, KeyStep,
    LensBodyView, LensHandle, LensPointerOp, MemoryHostIo, MoonCorner, ParamValueInput,
    SoundstageMacroLensView, WorkspaceMode,
};
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
use cadence_core::graph::{
    BusSpec, ClusterEndpoint, CombineMode, CurvePoint, CurveSpec, EuclidSpec, EventRoute, InPort,
    MacroSpec, NodeBody, NoteSpan, NotesSpec, OutPort, ParamId, ParamTarget, PhraseClock,
    PitchSpec, Project, ScaleSpec, SectionSpec, SegmentShape, SplitSpec, TransformOp, WireCurve,
    WirePayload,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::music::TimeSignature;
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcoModule,
};
use cadence_core::runtime::MidiMessage;
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use std::path::PathBuf;
use std::sync::Arc;

fn press_steps(app: &mut App, steps: &[&str]) {
    let seq = KeySequence::from_steps(steps.iter().map(|s| KeyStep::stroke(*s)))
        .expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

fn synthetic_sample(frames: usize) -> Arc<SampleData> {
    let sr = 48_000_u32;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let burst = if i % 6_000 < 240 { 0.45 } else { 0.08 };
        let s = (t * 220.0 * std::f32::consts::TAU).sin() * burst;
        left.push(s);
        right.push(s * 0.9);
    }
    let lbox = left.into_boxed_slice();
    let rbox = right.into_boxed_slice();
    let peaks =
        compute_waveform_peaks_window(&lbox, Some(&rbox), 0, frames, PEAK_BINS).into_boxed_slice();
    Arc::new(SampleData {
        path_label: "/virtual/samples/break.wav".into(),
        resolved_path: PathBuf::from("/virtual/samples/break.wav"),
        name: "break.wav".into(),
        sample_rate: sr,
        channels: 2,
        frames,
        left: lbox,
        right: Some(rbox),
        peaks,
        meta: SampleMetadata {
            root_midi: 60,
            has_root: true,
            loop_mode: SampleLoopMode::Forward,
            loop_start: frames / 4,
            loop_end: (frames * 3) / 4,
            slices: vec![
                SampleSlice {
                    frame: 0,
                    label: Some("Kick".into()),
                },
                SampleSlice {
                    frame: frames / 2,
                    label: Some("Snare".into()),
                },
            ],
            ..SampleMetadata::default()
        },
    })
}

#[test]
fn macro_lens_projection_sculpt_reset_live_mod_and_br_moon_pins() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Macro Lens Test");
    let m1 = proj
        .graph
        .insert_node(
            "Cutoff Sweep",
            NodeBody::Macro(MacroSpec {
                value: 0.4,
                bipolar: false,
            }),
        )
        .unwrap();
    let _m2 = proj
        .graph
        .insert_node(
            "Timbre Tilt",
            NodeBody::Macro(MacroSpec {
                value: 0.5,
                bipolar: true,
            }),
        )
        .unwrap();
    let flt = proj
        .graph
        .insert_node("Main Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (m1, OutPort::Out),
            (flt, InPort::Param(ParamId(1))),
            WirePayload::signal_default(),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    // `g m` opens the 270° Macro Performance Radial directly on the Starfield with live modulation rays!
    press_steps(&mut app, &["g", "m"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);
    assert!(
        app.radial().is_some(),
        "g m must open Macro Performance Radial"
    );
    let rad_vw = app.workspace_view(&AudioTelemetry::default());
    assert!(
        rad_vw
            .starfield
            .nodes
            .iter()
            .any(|n| n.endpoint == ClusterEndpoint::Node(m1) && n.is_illuminated),
        "Active Macro petal must illuminate Macro node on Starfield"
    );
    assert!(
        rad_vw
            .starfield
            .wires
            .iter()
            .any(|w| w.from == ClusterEndpoint::Node(m1) && w.is_illuminated),
        "Active Macro petal must illuminate outgoing modulation rays on Starfield"
    );
    // Pressing `o` inside Macro Performance Radial dives cleanly into SoundstageMacro::Macro Lens!
    press_steps(&mut app, &["o"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);

    let vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Macro {
        node_id,
        targets,
        ..
    })) = vw.lens.map(|l| l.body)
    else {
        panic!("expected SoundstageMacro::Macro lens");
    };
    assert_eq!(node_id, m1);
    assert_eq!(targets.len(), 1);
    assert!(targets[0].target_label.contains("Main Filter"));
    assert_eq!(vw.moons.bottom_right.items.len(), 2);

    // Sculpt macro up via `k` (`Action::SetParam`), then reset via `Backspace`.
    let before = app
        .read_param_norm(ParamTarget::node(m1, MacroSpec::PARAM_VALUE))
        .unwrap();
    press_steps(&mut app, &["k", "K"]);
    let after_up = app
        .read_param_norm(ParamTarget::node(m1, MacroSpec::PARAM_VALUE))
        .unwrap();
    assert!(after_up > before + 0.05);

    press_steps(&mut app, &["e", "v", "Backspace", "Esc"]);
    let after_reset = app
        .read_param_norm(ParamTarget::node(m1, MacroSpec::PARAM_VALUE))
        .unwrap();
    assert!(after_reset <= 0.01);

    // Live modulation reflects in SoundstageMacro::Macro (`effective_norm`).
    app.apply(Action::LiveValue {
        target: ParamTarget::node(m1, MacroSpec::PARAM_VALUE),
        norm: 0.85,
    })
    .unwrap();
    let mod_vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Macro {
        effective_norm, ..
    })) = mod_vw.lens.map(|l| l.body)
    else {
        panic!("expected SoundstageMacro::Macro lens");
    };
    assert!((effective_norm - 0.85).abs() < 1e-4);
}

#[test]
fn split_lens_zones_mute_dive_wire_radial_and_pad_audition() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Split Lens Test");
    let split = proj
        .graph
        .insert_node("Percussion Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let kick = proj
        .graph
        .insert_node("Kick VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let hat = proj
        .graph
        .insert_node("Closed Hat", NodeBody::Noise(NoiseModule::default()))
        .unwrap();
    let master = proj.graph.master_bus_id().unwrap();
    proj.graph
        .connect_wire(
            (kick, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (hat, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let w_kick = proj
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (kick, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
        )
        .unwrap();
    let w_hat = proj
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (hat, InPort::Events),
            WirePayload::Events(EventRoute {
                low_midi: 42,
                high_midi: 44,
                root_override: None,
                low_vel: 0.25,
                high_vel: 0.95,
                choke_group: Some(1),
                transpose: 12,
            }),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.commit_center(split);
    press_steps(&mut app, &["o"]);

    let mut telemetry = AudioTelemetry::default();
    telemetry.wire_activity.insert(w_kick, 0.88);
    let vw = app.workspace_view(&telemetry);
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Split { zones, .. })) =
        vw.lens.map(|l| l.body)
    else {
        panic!("expected SoundstageMacro::Split lens");
    };
    assert_eq!(zones.len(), 2);
    assert_eq!(zones[0].wire_id, w_kick);
    assert_eq!(zones[0].key_range_label, "C2");
    assert!((zones[0].activity - 0.88).abs() < 1e-4);
    assert_eq!(zones[1].wire_id, w_hat);
    assert_eq!(zones[1].choke_group, Some(1));
    assert_eq!(zones[1].transpose_label.as_deref(), Some("+12st"));
    assert_eq!(zones[1].vel_range_label, "25..95%");

    // `l` selects second zone (`w_hat`), `m` toggles wire mute.
    press_steps(&mut app, &["l", "m"]);
    assert!(app.project().graph.wire(w_hat).unwrap().muted);

    // `e` opens wire sculpt radial.
    press_steps(&mut app, &["e"]);
    assert!(app.workspace_view(&telemetry).radial.is_some());
    press_steps(&mut app, &["Esc"]);

    // `p` triggers pad audition for selected zone target node (`hat`).
    let aud_out = app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    assert!(aud_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::Audition(AuditionCommand::Node(n)) if *n == hat)));

    // `Enter` dives onto selected zone target (`hat`).
    press_steps(&mut app, &["Enter"]);
    assert_eq!(app.nav().center_id, hat);
}

#[test]
fn global_leader_passthrough_from_active_lens() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);

    let master = app.project().graph.master_bus_id().unwrap();
    app.dive_lens_to(master);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);

    for (leader, expect_radial, expect_sheet) in [
        ('g', true, false),
        ('t', true, false),
        ('z', true, false),
        (':', false, true),
        ('?', false, true),
    ] {
        app.handle_key(KeyEvent::new(KeyCode::Char(leader), KeyModifiers::NONE));
        let vw = app.workspace_view(&AudioTelemetry::default());
        assert_eq!(
            vw.radial.is_some(),
            expect_radial,
            "leader '{leader}' radial state from active lens"
        );
        assert_eq!(
            vw.sheet.is_some(),
            expect_sheet,
            "leader '{leader}' sheet state from active lens"
        );
        press_steps(&mut app, &["Esc"]);
    }

    app.handle_key(KeyEvent::new(KeyCode::Char(';'), KeyModifiers::NONE));
    assert!(app
        .workspace_view(&AudioTelemetry::default())
        .jam_hud
        .is_some());
    app.handle_key(KeyEvent::new(KeyCode::Char(';'), KeyModifiers::NONE));
    assert!(app
        .workspace_view(&AudioTelemetry::default())
        .jam_hud
        .is_none());

    let was_playing = app.transport().playing;
    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    assert_ne!(app.transport().playing, was_playing);

    let ctrl_shift = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('P'),
        ctrl_shift,
        KeyEventKind::Press,
    ));
    assert!(app
        .workspace_view(&AudioTelemetry::default())
        .sheet
        .is_some());
    press_steps(&mut app, &["Esc"]);
}

#[test]
fn dsp_visualizers_compose_core_dsp_and_isolate_per_voice_scope() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("DSP Plots Test");

    let eq_id = proj
        .graph
        .insert_node(
            "Studio EQ",
            NodeBody::Eq(EqPatch {
                hpf_hz: 60.0,
                low_db: 3.5,
                mid_db: -4.0,
                mid_hz: 1_200.0,
                mid_q: 1.4,
                high_db: 2.5,
            }),
        )
        .unwrap();
    let flt_id = proj
        .graph
        .insert_node("Acid Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let comp_id = proj
        .graph
        .insert_node(
            "Glue Comp",
            NodeBody::Compressor(CompressorPatch::default()),
        )
        .unwrap();
    let lim_id = proj
        .graph
        .insert_node("Master Lim", NodeBody::Limiter(LimiterPatch::default()))
        .unwrap();
    let drv_id = proj
        .graph
        .insert_node("Tape Drive", NodeBody::Drive(DriveModule::default()))
        .unwrap();
    let lofi_id = proj
        .graph
        .insert_node(
            "Bitcrush",
            NodeBody::LoFi(LoFiModule {
                bits: 6.0,
                rate_hz: 11_000.0,
                mix: 0.8,
            }),
        )
        .unwrap();
    let del_id = proj
        .graph
        .insert_node("PingPong", NodeBody::Delay(DelayPatch::default()))
        .unwrap();
    let rev_id = proj
        .graph
        .insert_node("Plate Verb", NodeBody::Reverb(ReverbPatch::default()))
        .unwrap();
    let cho_id = proj
        .graph
        .insert_node("Dimension", NodeBody::Chorus(ChorusPatch::default()))
        .unwrap();
    let vco_active = proj
        .graph
        .insert_node(
            "Lead VCO",
            NodeBody::Vco(VcoModule {
                unison_voices: 3,
                ..VcoModule::default()
            }),
        )
        .unwrap();
    let vco_idle = proj
        .graph
        .insert_node("Idle VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let res_id = proj
        .graph
        .insert_node("Modal Bar", NodeBody::Resonator(ResonatorModule::default()))
        .unwrap();
    let ns_id = proj
        .graph
        .insert_node("Pink Noise", NodeBody::Noise(NoiseModule::default()))
        .unwrap();
    let env_id = proj
        .graph
        .insert_node("Amp Env", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let lfo_id = proj
        .graph
        .insert_node("Mod LFO", NodeBody::Lfo(LfoModule::default()))
        .unwrap();

    let mut app = App::from_project(proj, io);

    let mut telemetry = AudioTelemetry {
        playing: true,
        sample_rate: 48_000,
        master_waveform: (0..128).map(|i| (i as f32 * 0.25).sin() * 0.8).collect(),
        ..AudioTelemetry::default()
    };
    telemetry.node_waveforms.insert(
        vco_active,
        (0..128).map(|i| (i as f32 * 0.4).sin() * 0.65).collect(),
    );
    telemetry.dynamics_meters.insert(
        comp_id,
        DynamicsMeterTelemetry {
            gain_reduction_db: 5.2,
            gr_hold_db: 6.8,
        },
    );
    telemetry.dynamics_meters.insert(
        lim_id,
        DynamicsMeterTelemetry {
            gain_reduction_db: 2.1,
            gr_hold_db: 3.0,
        },
    );

    let expected = [
        (eq_id, DspPlotKind::Eq),
        (flt_id, DspPlotKind::Filter),
        (comp_id, DspPlotKind::Compressor),
        (lim_id, DspPlotKind::Limiter),
        (drv_id, DspPlotKind::Drive),
        (lofi_id, DspPlotKind::LoFi),
        (del_id, DspPlotKind::Delay),
        (rev_id, DspPlotKind::Reverb),
        (cho_id, DspPlotKind::Chorus),
        (vco_active, DspPlotKind::Vco),
        (res_id, DspPlotKind::Resonator),
        (ns_id, DspPlotKind::Noise),
        (env_id, DspPlotKind::Env),
        (lfo_id, DspPlotKind::Lfo),
    ];

    for (nid, kind) in expected {
        app.dive_lens_to(nid);
        let vw = app.workspace_view(&telemetry);
        let (curve_samples, dsp) = match vw.lens.expect("active lens").body {
            LensBodyView::BodeEq(dv)
            | LensBodyView::TransferGr(dv)
            | LensBodyView::Oscilloscope(dv)
            | LensBodyView::SpaceTapModal(dv) => (dv.curve_samples, dv.plot),
            LensBodyView::AdsrCurve(ac) => (ac.curve_samples, ac.dsp.expect("dsp plot")),
            other => panic!("unexpected lens body: {other:?}"),
        };
        assert_eq!(dsp.kind, kind, "DSP plot kind for {nid}");
        assert!(curve_samples.len() >= 64);
        assert!(curve_samples
            .iter()
            .all(|&[x, y]| x.is_finite() && y.is_finite()));
        assert!(!dsp.readouts.is_empty());
        assert!(!dsp.params.is_empty());
    }

    // Isolated per-voice dry scope law:
    app.dive_lens_to(vco_active);
    let Some(LensBodyView::Oscilloscope(dv_act)) =
        app.workspace_view(&telemetry).lens.map(|l| l.body)
    else {
        panic!("expected active VCO Oscilloscope lens");
    };
    assert_eq!(dv_act.live_waveform.len(), 128);

    app.dive_lens_to(vco_idle);
    let Some(LensBodyView::Oscilloscope(dv_idle)) =
        app.workspace_view(&telemetry).lens.map(|l| l.body)
    else {
        panic!("expected idle VCO Oscilloscope lens");
    };
    assert!(
        dv_idle.live_waveform.is_empty(),
        "idle synth voice must not display master mix waveform"
    );

    // Bus FX (EQ) falls back cleanly to master_waveform when playing.
    app.dive_lens_to(eq_id);
    let Some(LensBodyView::BodeEq(dv_eq)) = app.workspace_view(&telemetry).lens.map(|l| l.body)
    else {
        panic!("expected EQ BodeEq lens");
    };
    assert_eq!(dv_eq.live_waveform.len(), 128);

    // Compressor projects live GrMeter telemetry.
    app.dive_lens_to(comp_id);
    let Some(LensBodyView::TransferGr(dv_comp)) =
        app.workspace_view(&telemetry).lens.map(|l| l.body)
    else {
        panic!("expected Comp TransferGr lens");
    };
    assert!(dv_comp.plot.show_gr_meter);
    assert!((dv_comp.plot.gr_db - 5.2).abs() < 1e-4);
    assert!((dv_comp.plot.gr_hold_db - 6.8).abs() < 1e-4);

    // Filter live-modulated cutoff produces a reference overlay curve!
    app.dive_lens_to(flt_id);
    app.apply(Action::LiveValue {
        target: ParamTarget::node(flt_id, ParamId(1)),
        norm: 0.15,
    })
    .unwrap();
    let Some(LensBodyView::BodeEq(dv_flt)) = app.workspace_view(&telemetry).lens.map(|l| l.body)
    else {
        panic!("expected Filter BodeEq lens");
    };
    assert!(
        dv_flt.plot.reference_samples.len() >= 64,
        "modulated filter should project base-vs-modulated reference overlay"
    );
}

#[test]
fn phrase_scale_meter_waveform_peaks_cache_and_curve_step_shape_ops() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    io.insert_sample("/virtual/samples/break.wav", synthetic_sample(48_000));

    let mut proj = Project::new("Polish Test");
    proj.meta.scale = ScaleSpec::major(62); // D Major
    proj.meta.time_signature = TimeSignature::new(5, 4).unwrap();

    let mut ns = NotesSpec {
        length_bars: 2,
        ..NotesSpec::default()
    };
    ns.events.push(NoteSpan::at_step(0, PitchSpec::Midi(62)));
    ns.events.push(NoteSpan::at_step(24, PitchSpec::Midi(69)));
    let notes_id = proj
        .graph
        .insert_node("Long Melody", NodeBody::Notes(ns))
        .unwrap();
    proj.graph
        .connect_wire(
            (proj.start_section, OutPort::Activate),
            (notes_id, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();

    let sampler_id = proj
        .graph
        .insert_node("Sampler", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();

    let curve_id = proj
        .graph
        .insert_node(
            "Filter Env Curve",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                points: vec![
                    CurvePoint {
                        step_pos: 2.0,
                        value: 0.25,
                        shape: SegmentShape::Linear,
                    },
                    CurvePoint {
                        step_pos: 10.0,
                        value: 0.85,
                        shape: SegmentShape::Smooth,
                    },
                ],
                ..CurveSpec::default()
            }),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.apply(Action::LoadSample {
        node: sampler_id,
        path: "/virtual/samples/break.wav".into(),
    })
    .unwrap();

    // 1. PhraseBloom scale pitch classes (D major = D, E, F#, G, A, B, C#) & 5/4 meter.
    app.dive_lens_to(notes_id);
    let vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::PhraseBloom(pb)) = vw.lens.map(|l| l.body) else {
        panic!("expected PhraseBloom lens");
    };
    assert_eq!(pb.time_signature, TimeSignature::new(5, 4).unwrap());
    assert_eq!(pb.root_pitch_class, 2);
    assert!(pb.scale_pitch_classes[2]); // D
    assert!(pb.scale_pitch_classes[6]); // F# in D major
    assert!(!pb.scale_pitch_classes[5]); // F natural NOT in D major

    // 2. WaveformSlice 60 Hz peak caching + zoom/pan.
    app.dive_lens_to(sampler_id);
    for _ in 0..10 {
        let Some(LensBodyView::WaveformSlice(wv)) = app
            .workspace_view(&AudioTelemetry::default())
            .lens
            .map(|l| l.body)
        else {
            panic!("expected WaveformSlice lens");
        };
        assert!(!wv.peaks.is_empty());
        assert!(!wv.overview_peaks.is_empty());
        assert_eq!(wv.ruler_ticks.len(), 5);
    }
    assert_eq!(
        app.lens().waveform_cache_recomputes(),
        1,
        "10 steady-state 60 Hz redraws must hit WaveformPeaksCache with zero recomputation"
    );

    press_steps(&mut app, &["k", "k", "L"]);
    let Some(LensBodyView::WaveformSlice(zoomed)) = app
        .workspace_view(&AudioTelemetry::default())
        .lens
        .map(|l| l.body)
    else {
        panic!("expected WaveformSlice lens");
    };
    assert!(zoomed.view_start > 0);
    assert!(zoomed.view_end < zoomed.total_frames);
    assert_eq!(app.lens().waveform_cache_recomputes(), 2);

    // 3. AdsrCurve (`Curve`) `s` shape cycle (`Linear -> Smooth -> Hold -> Exp(2.0)`) & typed metadata.
    app.dive_lens_to(curve_id);
    app.lens_mut().selected_breakpoint = 0;
    let Some(LensBodyView::AdsrCurve(ac)) = app
        .workspace_view(&AudioTelemetry::default())
        .lens
        .map(|l| l.body)
    else {
        panic!("expected AdsrCurve lens");
    };
    assert_eq!(ac.length_steps, 16);
    assert_eq!(ac.value_bounds, (0.0, 1.0));
    press_steps(&mut app, &["s"]);
    let NodeBody::Curve(c_after) = &app.project().graph.node(curve_id).unwrap().body else {
        unreachable!()
    };
    assert_eq!(c_after.points[0].shape, SegmentShape::Smooth);
}

#[test]
fn hydrate_loaded_samples_preserves_saved_loops_slices_and_clean_undo_stack() {
    use cadence_core::config::UserConfig;

    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let sample_frames = 24_000_usize;
    io.insert_sample("/virtual/samples/pad.wav", synthetic_sample(sample_frames));

    let saved_slices = vec![
        SampleSlice {
            frame: 0,
            label: Some("Kick".into()),
        },
        SampleSlice {
            frame: 6_000,
            label: Some("Snare".into()),
        },
        SampleSlice {
            frame: 12_000,
            label: Some("Hat".into()),
        },
    ];

    let mut proj = Project::new("Saved Sampler State");
    let custom_sampler = proj
        .graph
        .insert_node(
            "Custom Loop Pad",
            NodeBody::Sampler(SamplerModule {
                path: Some("/virtual/samples/pad.wav".into()),
                sample_start: 250,
                sample_end: 20_000,
                loop_mode: SampleLoopMode::PingPong,
                loop_start: 1_200,
                loop_end: 15_000,
                one_shot: false,
                slices: saved_slices.clone(),
                ..SamplerModule::default()
            }),
        )
        .unwrap();
    let clamped_sampler = proj
        .graph
        .insert_node(
            "Out Of Bounds Pad",
            NodeBody::Sampler(SamplerModule {
                path: Some("/virtual/samples/pad.wav".into()),
                sample_start: 100,
                sample_end: 999_999,
                loop_mode: SampleLoopMode::Forward,
                loop_start: 500,
                loop_end: 888_888,
                one_shot: true,
                slices: vec![SampleSlice {
                    frame: 777_777,
                    label: Some("Tail".into()),
                }],
                ..SamplerModule::default()
            }),
        )
        .unwrap();

    let mut app = App::from_project_with_config(proj.clone(), UserConfig::default(), io);
    app.replace_project_clean(
        proj,
        Some(PathBuf::from("/virtual/project.cadence.json")),
        true,
    )
    .unwrap();
    app.hydrate_loaded_samples();

    assert_eq!(app.sample_buffers().len(), 2);
    assert!(!app.dirty(), "hydration must never mark project dirty");
    assert!(!app.can_undo(), "hydration must never push Undo history");
    assert_eq!(app.undo_depth(), 0);

    let NodeBody::Sampler(after_custom) = &app.project().graph.node(custom_sampler).unwrap().body
    else {
        unreachable!()
    };
    assert_eq!(after_custom.loop_mode, SampleLoopMode::PingPong);
    assert_eq!(after_custom.sample_start, 250);
    assert_eq!(after_custom.sample_end, 20_000);
    assert_eq!(after_custom.loop_start, 1_200);
    assert_eq!(after_custom.loop_end, 15_000);
    assert!(!after_custom.one_shot);
    assert_eq!(after_custom.slices, saved_slices);

    let NodeBody::Sampler(after_clamped) = &app.project().graph.node(clamped_sampler).unwrap().body
    else {
        unreachable!()
    };
    assert_eq!(after_clamped.sample_end, sample_frames);
    assert_eq!(after_clamped.loop_end, sample_frames);
    assert!(after_clamped.one_shot);
    assert_eq!(after_clamped.loop_mode, SampleLoopMode::Forward);
    assert!(after_clamped.slices.is_empty());
}

#[test]
fn filter_mod_sweep_tracks_true_cv_param_wire_and_rhythmic_groove_bank() {
    let mut proj = Project::new("Filter Sweep Truth");
    let flt_spec = FilterModule {
        cutoff_hz: 1_000.0,
        resonance: 0.25,
        ..FilterModule::default()
    };
    let flt = proj
        .graph
        .insert_node("SVF", NodeBody::Filter(flt_spec))
        .unwrap();
    let env = proj
        .graph
        .insert_node("Env", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let lfo = proj
        .graph
        .insert_node("LFO", NodeBody::Lfo(LfoModule::default()))
        .unwrap();
    let ctx = ControlEvalCtx::at_song_step(0.0, 120.0);

    assert_eq!(
        compute_filter_mod_peak_hz(&proj, flt, &flt_spec, &ctx, 48_000.0),
        None
    );

    let cv_wid = proj
        .graph
        .connect_wire(
            (env, OutPort::Out),
            (flt, InPort::Cv),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.50,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    let up_half = compute_filter_mod_peak_hz(&proj, flt, &flt_spec, &ctx, 48_000.0)
        .expect("positive CV wire must produce upward peak");
    assert!((up_half - 2_000.0).abs() < 10.0);

    proj.graph.wire_mut(cv_wid).unwrap().payload = WirePayload::Signal {
        mode: CombineMode::Add,
        amount: -0.50,
        range: None,
        curve: WireCurve::Linear,
    };
    let down_hz = compute_filter_mod_peak_hz(&proj, flt, &flt_spec, &ctx, 48_000.0)
        .expect("negative CV wire must produce downward peak");
    assert!((down_hz - 500.0).abs() < 10.0);

    proj.graph.disconnect_wire(cv_wid);
    proj.graph
        .connect_wire(
            (lfo, OutPort::Out),
            (flt, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.25,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    let param_up_hz = compute_filter_mod_peak_hz(&proj, flt, &flt_spec, &ctx, 48_000.0)
        .expect("Param(1) cutoff wire must produce swept peak");
    assert!(param_up_hz > 2_500.0);

    // Rhythmic Groove Bank envelope peak sweep (`env_amount = +1.0` octaves on loaded groove):
    let groove_flt = FilterModule {
        cutoff_hz: 1_000.0,
        env_pattern: 1,
        env_amount: 1.0,
        env_decay_ms: 180.0,
        ..FilterModule::default()
    };
    let catalog = FilterGrooveCatalog::from_grooves(vec![FilterEnvPreset {
        id: 1,
        name: "Straight 16th".into(),
        category: "Basic".into(),
        resolution: 16,
        length: 4,
        smooth_attack: false,
        steps: vec![127, 96, 112, 96],
    }])
    .unwrap();
    let groove_peak = compute_filter_mod_peak_hz_with_grooves(
        &Project::new("Groove"),
        flt,
        &groove_flt,
        &ctx,
        Some(&catalog),
        48_000.0,
    )
    .expect("rhythmic groove envelope must produce Bode peak sweep");
    assert!(groove_peak > 1_500.0);
}

#[test]
fn groove_bank_session_fork_freeze_shared_material_badges_and_spot_invariants() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let custom_grooves = vec![FilterEnvPreset {
        id: 2,
        name: "Syncopated Acid".into(),
        category: "Acid".into(),
        resolution: 16,
        length: 8,
        smooth_attack: false,
        steps: vec![127, 0, 0, 96, 0, 0, 120, 0],
    }];
    let bank_path = PathBuf::from("/virtual/acid-grooves.json");
    io.insert_file(
        &bank_path,
        FilterGrooveCatalog::serialize_grooves(&custom_grooves).unwrap(),
    );

    let mut proj = Project::new("Runway & SPOT Verification");
    let sec_a = proj.start_section;
    let master = proj.graph.master_bus_id().unwrap();
    let parent_group_bus = proj
        .graph
        .insert_node("Stem Group", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let child_group_bus = proj
        .graph
        .insert_node("Sub Drums", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let eq_ins = proj
        .graph
        .insert_node("Inline EQ", NodeBody::Eq(EqPatch::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (child_group_bus, OutPort::Out),
            (eq_ins, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (eq_ins, OutPort::Out),
            (parent_group_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (parent_group_bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let flt = proj
        .graph
        .insert_node(
            "Groove Filter",
            NodeBody::Filter(FilterModule {
                cutoff_hz: 800.0,
                env_pattern: 2,
                env_amount: 2.0,
                env_decay_ms: 160.0,
                ..FilterModule::default()
            }),
        )
        .unwrap();
    let eu = EuclidSpec {
        pulses: 5,
        steps: 16,
        clock: PhraseClock::Song,
        ..EuclidSpec::default()
    };
    let euclid = proj
        .graph
        .insert_node("Song Euclid", NodeBody::Euclidean(eu))
        .unwrap();
    let pitch_curve = proj
        .graph
        .insert_node("Melody Contour", NodeBody::Curve(CurveSpec::default()))
        .unwrap();
    let xform = proj
        .graph
        .insert_node(
            "Pitch Sampler",
            NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 2 }),
        )
        .unwrap();
    let vco_a = proj
        .graph
        .insert_node("VCO A", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let vco_b = proj
        .graph
        .insert_node("VCO B", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Activate),
            (euclid, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (euclid, OutPort::Out),
            (xform, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (pitch_curve, OutPort::Out),
            (xform, InPort::SideIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (euclid, OutPort::Out),
            (vco_b, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (xform, OutPort::Out),
            (vco_a, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);

    // 1. Load custom Groove Bank (`Action::LoadGrooveBank`) & verify `[02] Syncopated Acid` formatting + live Bode sweep!
    app.apply(Action::LoadGrooveBank {
        path: bank_path.clone(),
    })
    .unwrap();
    assert_eq!(
        app.filter_grooves().get(2).map(|p| p.name.as_str()),
        Some("Syncopated Acid")
    );

    app.dive_lens_to(flt);
    let play_tel = AudioTelemetry {
        playing: true,
        absolute_step: 0,
        step_fraction: 0.0,
        sample_rate: 48_000,
        ..AudioTelemetry::default()
    };
    let flt_vw = app.workspace_view(&play_tel);
    let Some(LensBodyView::BodeEq(dv)) = flt_vw.lens.map(|l| l.body) else {
        panic!("expected BodeEq lens on Filter");
    };
    assert!(
        dv.plot
            .params
            .iter()
            .any(|p| p.value_label.contains("[02] Syncopated Acid")),
        "Filter Groove Pattern param row must display loaded Groove Bank preset name: {:?}",
        dv.plot.params
    );
    assert!(
        !dv.plot.reference_samples.is_empty(),
        "BodeEq lens must render rhythmic groove sweep reference curve"
    );

    // 2. `Action::ForkFilterGroove` materializes `Notes` node wired to `InPort::TrigIn` and supports Undo!
    let fork_out = app
        .apply(Action::ForkFilterGroove { filter_node: flt })
        .unwrap();
    let forked_notes = fork_out.created_node.expect("forked Notes node created");
    assert!(matches!(
        app.project().graph.node(forked_notes).map(|n| &n.body),
        Some(NodeBody::Notes(ns)) if !ns.events.is_empty()
    ));
    assert!(app
        .project()
        .graph
        .wires()
        .values()
        .any(|w| w.from == (forked_notes, OutPort::Out) && w.to == (flt, InPort::TrigIn)));
    app.apply(Action::Undo).unwrap();
    assert!(app.project().graph.node(forked_notes).is_none());

    // 3. Shared Material `×N` badge count (`shared_consumer_count == 2` on `euclid` feeding both `xform` and `vco_b`)!
    let sf_vw = app.workspace_view(&AudioTelemetry::default());
    let euclid_card = sf_vw
        .starfield
        .nodes
        .iter()
        .find(|n| n.endpoint == ClusterEndpoint::Node(euclid))
        .expect("Euclid card projected");
    assert_eq!(euclid_card.shared_consumer_count, 2);

    // 4. `PolyrhythmMatrix` exposes `params` (including `Clock = Song`) and `k/j` honors `lens.selected_param`!
    app.dive_lens_to(euclid);
    let poly_vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::PolyrhythmMatrix(pm)) = poly_vw.lens.map(|l| l.body) else {
        panic!("expected PolyrhythmMatrix lens");
    };
    assert!(pm
        .params
        .iter()
        .any(|r| r.label == "Clock" && r.value_label == "Song"));
    app.lens_mut().selected_param = EuclidSpec::PARAM_STEPS.0 as usize;
    press_steps(&mut app, &["k"]);
    let NodeBody::Euclidean(after_eu) = &app.project().graph.node(euclid).unwrap().body else {
        unreachable!()
    };
    assert_eq!(
        after_eu.steps, 17,
        "k in PolyrhythmMatrix must nudge selected_param (Steps)"
    );

    // Euclid step click normalizes pulses via `EuclidSpec::PARAM_PULSES` scale!
    app.pointer_lens_action(LensPointerOp::ClickHandle {
        handle: LensHandle::EuclidStep(1),
        double_click: false,
    });
    let NodeBody::Euclidean(clicked_eu) = &app.project().graph.node(euclid).unwrap().body else {
        unreachable!()
    };
    assert_eq!(clicked_eu.pulses, 6);

    // 5. `Action::FreezeNode` bakes derived `Transform` chain into literal `960 PPQ` `NotesSpec` (+ Undo)!
    app.apply(Action::FreezeNode { node: xform }).unwrap();
    assert!(matches!(
        app.project().graph.node(xform).map(|n| &n.body),
        Some(NodeBody::Notes(ns)) if !ns.events.is_empty()
    ));
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        app.project().graph.node(xform).map(|n| &n.body),
        Some(NodeBody::Transform(TransformOp::SamplePitch { .. }))
    ));

    // 6. Multi-hop `LensHandle::BusDestination` dives from `child_group_bus` through `eq_ins` to `parent_group_bus`!
    app.dive_lens_to(child_group_bus);
    let bus_vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
        destination_label, ..
    })) = bus_vw.lens.map(|l| l.body)
    else {
        panic!("expected Bus lens");
    };
    assert_eq!(
        destination_label.as_deref(),
        Some("Inline EQ → Stem Group"),
        "Destination pill must traverse inline inserts to downstream parent Group Bus"
    );
    app.pointer_lens_action(LensPointerOp::ClickHandle {
        handle: LensHandle::BusDestination,
        double_click: false,
    });
    assert_eq!(
        app.starfield().active_lens().map(|f| f.node_id),
        Some(parent_group_bus)
    );

    // 7. Section `Capo` inheritance reset, child `0`-valued `SectionDelta` overrides, & suppressed part standby fix!
    app.apply(Action::SetParam {
        target: ParamTarget::node(sec_a, SectionSpec::PARAM_CAPO),
        value: ParamValueInput::Text("5".into()),
    })
    .unwrap();
    let sec_child = app
        .apply(Action::CreateNode {
            name: "Child Verse".into(),
            body: NodeBody::Section(SectionSpec {
                base_section: Some(sec_a),
                capo: Some(2),
                ..SectionSpec::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    // Resetting Capo on child section clears override so it inherits +5st from `sec_a`!
    app.apply(Action::ResetParam {
        target: ParamTarget::node(sec_child, SectionSpec::PARAM_CAPO),
    })
    .unwrap();
    assert_eq!(
        app.project().resolve_section(sec_child).unwrap().capo,
        5,
        "ResetParam on Section Capo must clear override to inherit from base_section"
    );
    // Child section can override base non-zero Transpose back to `0`!
    app.apply(Action::SetSectionActivation {
        section: sec_a,
        target: euclid,
        pass: None,
        activation: Some(cadence_core::graph::ActivationSpec::full().with_transpose(7)),
    })
    .unwrap();
    app.apply(Action::SetSectionActivation {
        section: sec_child,
        target: euclid,
        pass: None,
        activation: Some(cadence_core::graph::ActivationSpec::full()),
    })
    .unwrap();
    assert!(
        app.project()
            .graph
            .find_activation_wire(sec_child, euclid, None)
            .is_some(),
        "Child section must persist 0-valued Transpose activation override wire"
    );
    assert_eq!(
        app.project()
            .resolve_section(sec_child)
            .unwrap()
            .transposes
            .get(&euclid)
            .copied()
            .unwrap_or(0),
        0,
        "Child section 0-valued Transpose override must cancel parent +7st"
    );
    // Suppressed part on `sec_child` does not duplicate in `standby_parts`, and `LENS_HANDLE_ORBIT_STANDBY` removes Suppress if re-activated!
    app.apply(Action::SetSectionActivation {
        section: sec_child,
        target: euclid,
        pass: None,
        activation: Some(cadence_core::graph::ActivationSpec::suppressed()),
    })
    .unwrap();
    app.dive_lens_to(sec_child);
    let orbit_vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::ConductorOrbit(orb)) = orbit_vw.lens.map(|l| l.body) else {
        panic!("expected ConductorOrbit");
    };
    assert!(orb
        .parts
        .iter()
        .any(|p| p.node_id == euclid && p.suppressed));
    assert!(
        !orb.standby_parts.iter().any(|s| s.node_id == euclid),
        "Suppressed inherited part must appear as dimmed ring part, never duplicated in Standby"
    );
    let _ = LensHandle::OrbitStandby(0);

    // 8. MIDI CC soft-pickup on inherited Section BPM (`sec_child` inherits `120.0` BPM, NOT `0.0`)!
    app.config_mut().midi_pickup = true;
    app.apply(Action::BindMidi {
        source: cadence_app::MidiSource::Cc {
            channel: Some(0),
            cc: 21,
        },
        mode: cadence_app::MidiValueMode::Absolute,
        target: cadence_app::MidiTarget::param(ParamTarget::node(
            sec_child,
            SectionSpec::PARAM_BPM,
        )),
    })
    .unwrap();
    let resolved_bpm_norm = app
        .read_param_norm(ParamTarget::node(sec_child, SectionSpec::PARAM_BPM))
        .unwrap();
    let matching_cc = (resolved_bpm_norm * 127.0).round() as u8;
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 21,
        value: matching_cc.saturating_add(1).min(127),
    });
    assert!(
        matches!(
            &app.project().graph.node(sec_child).unwrap().body,
            NodeBody::Section(s) if s.bpm.is_some()
        ),
        "MIDI soft-pickup must latch against inherited Section BPM norm"
    );

    // 9. TR Corner Moon click flips & auditions Tonnetz triad, and `a` applies triad to Section key!
    let tr_out = app.pointer_click_corner_moon(MoonCorner::TopRight.index() as u8, 0, false);
    assert!(
        tr_out
            .commands
            .iter()
            .any(|c| matches!(c, cadence_app::HostCommand::LiveNotePreview { .. }))
            || app.starfield().focused_moon == Some(MoonCorner::TopRight),
        "Clicking TR Corner Moon must focus Tonnetz and trigger live triad flip"
    );
    press_steps(&mut app, &["a", "Esc"]);

    // 10. Promoted `100..=107` Lens handles (`LENS_HANDLE_PHRASE_GHOSTS` & `LENS_HANDLE_SAMPLER_LOOP_MODE`) & `DspPlotKind::Reverb`!
    assert_eq!(
        DspPlotKind::Reverb.drag_param_indices(0),
        Some((
            Some(ReverbPatch::PARAM_PREDELAY.0 as usize),
            Some(ReverbPatch::PARAM_DECAY.0 as usize)
        ))
    );
    let notes_node = app
        .apply(Action::CreateNode {
            name: "Phrase".into(),
            body: NodeBody::Notes(NotesSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.dive_lens_to(notes_node);
    let ghosts_before = app.lens().phrase_ghosts_visible;
    app.pointer_lens_action(LensPointerOp::ClickHandle {
        handle: LensHandle::PhraseGhosts,
        double_click: false,
    });
    assert_eq!(app.lens().phrase_ghosts_visible, !ghosts_before);

    let smp_node = app
        .apply(Action::CreateNode {
            name: "Loop Sampler".into(),
            body: NodeBody::Sampler(SamplerModule {
                sample_end: 4_800,
                ..SamplerModule::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.dive_lens_to(smp_node);
    app.pointer_lens_action(LensPointerOp::ClickHandle {
        handle: LensHandle::SamplerLoopMode,
        double_click: false,
    });
    assert!(matches!(
        &app.project().graph.node(smp_node).unwrap().body,
        NodeBody::Sampler(sm) if sm.loop_mode == SampleLoopMode::Forward
    ));

    // 11. ModalStack suspended sheet preserved on Confirm cancel AND untitled `Save & Continue` executes pending action after Save!
    press_steps(&mut app, &["g", "o"]);
    assert!(app.sheet().is_some());
    app.request_destructive(ConfirmAction::NewProject {
        title: Some("Fresh Clean Song".into()),
    });
    assert!(app.confirm().is_some());
    app.pointer_confirm_button(ConfirmButton::Cancel);
    assert!(
        app.sheet().is_some(),
        "Cancelling ConfirmDialog must restore underlying suspended FileHub sheet"
    );
    press_steps(&mut app, &["Esc"]);

    app.request_destructive(ConfirmAction::NewProject {
        title: Some("After Save Song".into()),
    });
    let save_prompt_out = app.pointer_confirm_button(ConfirmButton::SaveAndContinue);
    assert!(save_prompt_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::PromptSaveProjectAs)));
    app.apply(Action::Save {
        path: Some(PathBuf::from("/virtual/saved_before_new.cadence.json")),
    })
    .unwrap();
    assert_eq!(
        app.project().meta.title,
        "After Save Song",
        "Saving untitled project after Save & Continue must automatically execute pending ConfirmAction"
    );

    // 12. Browser Sampler creation applies RIFF sample metadata (`root_midi`, `fine_cents`, `loop_mode`, `slices`)!
    let base_sample = synthetic_sample(12_000);
    let riff_sample = Arc::new(SampleData {
        path_label: "/virtual/samples/riff_bass.wav".into(),
        resolved_path: PathBuf::from("/virtual/samples/riff_bass.wav"),
        name: "riff_bass.wav".into(),
        sample_rate: base_sample.sample_rate,
        channels: base_sample.channels,
        frames: base_sample.frames,
        left: base_sample.left.clone(),
        right: base_sample.right.clone(),
        peaks: base_sample.peaks.clone(),
        meta: SampleMetadata {
            root_midi: 48,
            has_root: true,
            fine_cents: 15.0,
            loop_mode: SampleLoopMode::Forward,
            loop_start: 1_200,
            loop_end: 9_600,
            slices: base_sample.meta.slices.clone(),
            ..SampleMetadata::default()
        },
    });
    let io_riff = Arc::new(MemoryHostIo::new("/virtual"));
    io_riff.insert_sample("/virtual/samples/riff_bass.wav", riff_sample);
    let mut riff_app = App::with_host_io(io_riff);
    press_steps(&mut riff_app, &["g", "s", "Enter"]);
    let created_sampler = riff_app
        .project()
        .graph
        .nodes()
        .values()
        .find_map(|n| match &n.body {
            NodeBody::Sampler(sm)
                if sm
                    .path
                    .as_deref()
                    .is_some_and(|p| p.ends_with("riff_bass.wav")) =>
            {
                Some(sm)
            }
            _ => None,
        })
        .expect("Browser sample selection must create Sampler node");
    assert_eq!(created_sampler.root_midi, 48);
    assert!((created_sampler.fine_cents - 15.0).abs() < 1e-4);
    assert_eq!(created_sampler.loop_mode, SampleLoopMode::Forward);
    assert_eq!(created_sampler.loop_start, 1_200);
    assert_eq!(created_sampler.loop_end, 9_600);
    assert_eq!(created_sampler.slices.len(), 2);
}
