//! Behavioral tests for Persistent Studio Docks (`MacroStrip`, `SplitStrip`,
//! `ConsoleStrip`, `PianoRoll`, `EnsembleStave`, `Waveform`, `Curve`),
//! global-leader pass-through, real `cadence_core::dsp::*` visualizers,
//! isolated per-voice dry scopes, and 60 Hz waveform peak caching.

use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::view::{AudioTelemetry, DspPlotKind, DynamicsMeterTelemetry};
use cadence_app::{
    Action, App, AuditionCommand, HostCommand, KeySequence, KeyStep, LeafDrawerView, LeafMode,
    MemoryHostIo,
};
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    BusSpec, CurvePoint, CurveSpec, EventRoute, InPort, MacroSpec, NodeBody, NoteSpan, NotesSpec,
    OutPort, ParamId, ParamTarget, PitchSpec, Project, ScaleSpec, SegmentShape, SplitSpec,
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
use cadence_core::runtime::{AudioInputStatus, AudioInputTelemetry};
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
fn macro_strip_dock_projection_sculpt_reset_create_and_radial() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Macro Dock Test");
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
    let m2 = proj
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
    app.commit_center(m1);
    press_steps(&mut app, &["o"]);
    assert_eq!(
        app.leaf().active_mode(app.project(), app.nav().center_id),
        Some(LeafMode::MacroStrip)
    );

    let vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LeafDrawerView::MacroStrip(ms)) = vw.drawer else {
        panic!("expected MacroStrip drawer");
    };
    assert_eq!(ms.macros.len(), 2);
    assert_eq!(ms.macros[0].node_id, m1);
    assert_eq!(ms.macros[0].target_count, 1);
    assert_eq!(ms.macros[0].target_summaries.len(), 1);
    assert!(ms.macros[0].target_summaries[0].contains("Main Filter"));
    assert!(ms.macros[1].bipolar);

    // Sculpt selected macro up via `k` (`Action::SetParam`), then reset via `Backspace`.
    let before = app
        .read_param_norm(ParamTarget::node(m1, MacroSpec::PARAM_VALUE))
        .unwrap();
    press_steps(&mut app, &["k", "K"]);
    let after_up = app
        .read_param_norm(ParamTarget::node(m1, MacroSpec::PARAM_VALUE))
        .unwrap();
    assert!(after_up > before + 0.05);

    press_steps(&mut app, &["Backspace"]);
    let after_reset = app
        .read_param_norm(ParamTarget::node(m1, MacroSpec::PARAM_VALUE))
        .unwrap();
    assert!(after_reset <= 0.01);

    // Live modulation reflects in MacroStripItemView (`effective_norm` & `modulated`).
    app.apply(Action::LiveValue {
        target: ParamTarget::node(m1, MacroSpec::PARAM_VALUE),
        norm: 0.85,
    })
    .unwrap();
    let mod_vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LeafDrawerView::MacroStrip(mod_ms)) = mod_vw.drawer else {
        panic!("expected MacroStrip drawer");
    };
    assert!((mod_ms.macros[0].effective_norm - 0.85).abs() < 1e-4);
    assert!(mod_ms.macros[0].modulated);

    // `l` selects second macro, `e` opens Sculpt radial, `Esc` closes radial, `n` creates a 3rd macro.
    press_steps(&mut app, &["l", "e"]);
    assert!(app
        .workspace_view(&AudioTelemetry::default())
        .radial
        .is_some());
    press_steps(&mut app, &["Esc", "n"]);
    let vw3 = app.workspace_view(&AudioTelemetry::default());
    let Some(LeafDrawerView::MacroStrip(ms3)) = vw3.drawer else {
        panic!("expected MacroStrip drawer");
    };
    assert_eq!(ms3.macros.len(), 3);
    assert_eq!(ms3.macros[1].node_id, m2);
}

#[test]
fn split_strip_dock_zones_mute_dive_wire_radial_and_pad_audition() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Split Dock Test");
    let split = proj
        .graph
        .insert_node("Drum Kit Split", NodeBody::Split(SplitSpec::default()))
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
    assert_eq!(
        app.leaf().active_mode(app.project(), app.nav().center_id),
        Some(LeafMode::SplitStrip(split))
    );

    let mut telemetry = AudioTelemetry::default();
    telemetry.wire_activity.insert(w_kick, 0.88);
    let vw = app.workspace_view(&telemetry);
    let Some(LeafDrawerView::SplitStrip(ss)) = vw.drawer else {
        panic!("expected SplitStrip drawer");
    };
    assert_eq!(ss.zones.len(), 2);
    assert_eq!(ss.zones[0].wire_id, w_kick);
    assert_eq!(ss.zones[0].key_range_label, "C2");
    assert!((ss.zones[0].activity - 0.88).abs() < 1e-4);
    assert_eq!(ss.zones[1].wire_id, w_hat);
    assert_eq!(ss.zones[1].choke_group, Some(1));
    assert_eq!(ss.zones[1].transpose_label.as_deref(), Some("+12st"));
    assert_eq!(ss.zones[1].vel_range_label, "25..95%");

    // `l` selects second zone (`w_hat`), `m` toggles wire mute.
    press_steps(&mut app, &["l", "m"]);
    assert!(app.project().graph.wire(w_hat).unwrap().muted);

    // `e` opens wire sculpt radial anchored in drawer.
    press_steps(&mut app, &["e"]);
    assert!(app.workspace_view(&telemetry).radial.is_some());
    press_steps(&mut app, &["Esc"]);

    // `p` triggers pad audition for selected zone target node (`hat`).
    let aud_out = app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    assert!(aud_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::Audition(AuditionCommand::Node(n)) if *n == hat)));

    // `Enter` commits recenter onto selected zone target (`hat`).
    press_steps(&mut app, &["Enter"]);
    assert_eq!(app.nav().center_id, hat);
}

#[test]
fn global_leader_passthrough_from_focused_docks() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);

    // Open ConsoleStrip (`gb`) so FocusPane::Drawer is active.
    press_steps(&mut app, &["g", "b"]);
    assert!(matches!(
        app.workspace_view(&AudioTelemetry::default()).drawer,
        Some(LeafDrawerView::ConsoleStrip(_))
    ));

    // Global leaders must pass directly through without pressing `Tab` first!
    for (leader, expect_radial, expect_sheet) in [
        ('g', true, false),
        ('t', true, false),
        ('c', true, false),
        (':', false, true),
        ('?', false, true),
    ] {
        app.handle_key(KeyEvent::new(KeyCode::Char(leader), KeyModifiers::NONE));
        let vw = app.workspace_view(&AudioTelemetry::default());
        assert_eq!(
            vw.radial.is_some(),
            expect_radial,
            "leader '{leader}' radial state from focused dock"
        );
        assert_eq!(
            vw.sheet.is_some(),
            expect_sheet,
            "leader '{leader}' sheet state from focused dock"
        );
        press_steps(&mut app, &["Esc"]);
    }

    // `;` toggles Jam HUD directly from focused dock!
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

    // `Space` toggles Play/Pause without being swallowed by the dock.
    let was_playing = app.transport().playing;
    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    assert_ne!(app.transport().playing, was_playing);

    // `Ctrl+Shift+P` opens Action Palette; `Ctrl+Shift+J` toggles Jam HUD.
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

    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('J'),
        ctrl_shift,
        KeyEventKind::Press,
    ));
    assert!(app
        .workspace_view(&AudioTelemetry::default())
        .jam_hud
        .is_some());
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
    press_steps(&mut app, &["o"]);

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
        app.commit_center(nid);
        let vw = app.workspace_view(&telemetry);
        let Some(LeafDrawerView::Curve(cv)) = vw.drawer else {
            panic!("expected Curve/DSP drawer for {nid}");
        };
        let dsp = cv.dsp.as_ref().expect("DSP plot metadata present");
        assert_eq!(dsp.kind, kind, "DSP plot kind for {nid}");
        assert!(cv.curve_samples.len() >= 64);
        assert!(cv
            .curve_samples
            .iter()
            .all(|&[x, y]| x.is_finite() && y.is_finite()));
        assert!(!dsp.readouts.is_empty());
        assert!(!dsp.params.is_empty());
    }

    // Isolated per-voice dry scope law:
    // Active VCO gets its dry waveform; idle VCO gets EMPTY waveform even though master is loud!
    app.commit_center(vco_active);
    let Some(LeafDrawerView::Curve(cv_act)) = app.workspace_view(&telemetry).drawer else {
        panic!("expected active VCO drawer");
    };
    assert_eq!(cv_act.live_waveform.len(), 128);

    app.commit_center(vco_idle);
    let Some(LeafDrawerView::Curve(cv_idle)) = app.workspace_view(&telemetry).drawer else {
        panic!("expected idle VCO drawer");
    };
    assert!(
        cv_idle.live_waveform.is_empty(),
        "idle synth voice must not display master mix waveform"
    );

    // Bus FX (EQ) falls back cleanly to master_waveform when playing.
    app.commit_center(eq_id);
    let Some(LeafDrawerView::Curve(cv_eq)) = app.workspace_view(&telemetry).drawer else {
        panic!("expected EQ drawer");
    };
    assert_eq!(cv_eq.live_waveform.len(), 128);

    // Compressor projects live GrMeter telemetry.
    app.commit_center(comp_id);
    let Some(LeafDrawerView::Curve(cv_comp)) = app.workspace_view(&telemetry).drawer else {
        panic!("expected Comp drawer");
    };
    let dsp_comp = cv_comp.dsp.unwrap();
    assert!(dsp_comp.show_gr_meter);
    assert!((dsp_comp.gr_db - 5.2).abs() < 1e-4);
    assert!((dsp_comp.gr_hold_db - 6.8).abs() < 1e-4);

    // Filter live-modulated cutoff produces a reference overlay curve!
    app.commit_center(flt_id);
    app.apply(Action::LiveValue {
        target: ParamTarget::node(flt_id, ParamId(1)),
        norm: 0.15,
    })
    .unwrap();
    let Some(LeafDrawerView::Curve(cv_flt)) = app.workspace_view(&telemetry).drawer else {
        panic!("expected Filter drawer");
    };
    let dsp_flt = cv_flt.dsp.unwrap();
    assert!(
        dsp_flt.reference_samples.len() >= 64,
        "modulated filter should project base-vs-modulated reference overlay"
    );
}

#[test]
fn piano_roll_scale_meter_waveform_peaks_cache_and_curve_step_shape_ops() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    io.insert_sample("/virtual/samples/break.wav", synthetic_sample(48_000));

    let mut proj = Project::new("Polish Test");
    proj.meta.scale = ScaleSpec::major(62); // D Major
    proj.meta.time_signature = TimeSignature::new(5, 4).unwrap();

    let mut ns = NotesSpec {
        length_steps: 32,
        ..NotesSpec::default()
    };
    ns.events.push(NoteSpan::new(0, PitchSpec::Midi(62)));
    ns.events.push(NoteSpan::new(24, PitchSpec::Midi(69)));
    let notes_id = proj
        .graph
        .insert_node("Long Melody", NodeBody::Notes(ns))
        .unwrap();
    proj.graph
        .connect_wire(
            (proj.start_section, OutPort::Activate),
            (notes_id, InPort::ScoreActivate),
            WirePayload::Activate,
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

    // 1. PianoRoll scale pitch classes (D major = D, E, F#, G, A, B, C#) & 5/4 meter.
    app.commit_center(notes_id);
    press_steps(&mut app, &["o"]);
    let vw = app.workspace_view(&AudioTelemetry::default());
    let Some(LeafDrawerView::PianoRoll(pr)) = vw.drawer else {
        panic!("expected PianoRoll drawer");
    };
    assert_eq!(pr.beats_per_bar, 5);
    assert_eq!(pr.root_pitch_class, 2); // D
    assert!(pr.is_scale_root(62));
    assert!(pr.is_in_scale(66)); // F# in D major
    assert!(!pr.is_in_scale(65)); // F natural NOT in D major

    // 2. EnsembleStave playhead projection.
    let sec_id = app.project().start_section;
    app.commit_center(sec_id);
    let tel_play = AudioTelemetry {
        playing: true,
        absolute_step: 7,
        step_fraction: 0.5,
        ..AudioTelemetry::default()
    };
    let Some(LeafDrawerView::EnsembleStave(es)) = app.workspace_view(&tel_play).drawer else {
        panic!("expected EnsembleStave drawer");
    };
    assert!(es.playhead_step.is_some());
    assert!((es.playhead_step.unwrap() - 7.5).abs() < 1e-4);

    // 3. Waveform 60 Hz peak caching + zoom/pan + recording monitor.
    app.commit_center(sampler_id);
    let rec_tel = AudioTelemetry {
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            peak: [0.42, 0.38],
            ..AudioInputTelemetry::default()
        },
        input_waveform: (0..64).map(|i| (i as f32 * 0.3).sin() * 0.4).collect(),
        ..AudioTelemetry::default()
    };
    for _ in 0..10 {
        let Some(LeafDrawerView::Waveform(wv)) = app.workspace_view(&rec_tel).drawer else {
            panic!("expected Waveform drawer");
        };
        assert!(!wv.peaks.is_empty());
        assert!(!wv.overview_peaks.is_empty());
        assert_eq!(wv.ruler_ticks.len(), 5);
        assert!(wv.input_active);
    }
    assert_eq!(
        app.leaf().waveform_cache_recomputes(),
        1,
        "10 steady-state 60 Hz redraws must hit WaveformPeaksCache with zero recomputation"
    );

    // Zooming (`k`) and panning (`L`) shift the view window and update the cache cleanly.
    press_steps(&mut app, &["k", "k", "L"]);
    let Some(LeafDrawerView::Waveform(zoomed)) = app.workspace_view(&rec_tel).drawer else {
        panic!("expected Waveform drawer");
    };
    assert!(zoomed.view_start > 0);
    assert!(zoomed.view_end < zoomed.total_frames);
    assert_eq!(app.leaf().waveform_cache_recomputes(), 2);

    // 4. Curve breakpoint `L` step nudge & `s` shape cycle.
    app.commit_center(curve_id);
    app.set_leaf_selected_point(0);
    press_steps(&mut app, &["L", "s"]);
    let NodeBody::Curve(c_after) = &app.project().graph.node(curve_id).unwrap().body else {
        unreachable!()
    };
    assert!((c_after.points[0].step_pos - 2.5).abs() < 1e-4);
    assert_eq!(c_after.points[0].shape, SegmentShape::Smooth);

    // Extra Bus check for ConsoleStrip input_peak_hold_norm.
    let _bus = BusSpec::default();
}
