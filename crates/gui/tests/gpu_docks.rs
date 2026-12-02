//! Standalone Metal/`wgpu` visual verification suite for Persistent Studio Docks &
//! Adaptive DSP Visualizers (`MacroStrip`, `SplitStrip`, `ConsoleStrip`, `PianoRoll`,
//! `Waveform`, and `DspPlot` for EQ/Filter/Compressor/Synth VCO/Resonator) across
//! BOTH `CadenceDark` and `StudioLight` themes at 1440×900.

use cadence_app::view::{AudioTelemetry, BusMeterTelemetry, DynamicsMeterTelemetry};
use cadence_app::{Action, App, KeySequence, KeyStep, MemoryHostIo};
use cadence_core::config::ThemeId;
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    BusRole, BusSpec, CombineMode, EventRoute, InPort, MacroSpec, NodeBody, NodeId, NoteSpan,
    NotesSpec, OutPort, ParamId, ParamTarget, PitchSpec, Project, ScaleSpec, SplitSpec, WireCurve,
    WirePayload,
};
use cadence_core::mixer::{CompressorPatch, EqPatch};
use cadence_core::music::TimeSignature;
use cadence_core::rack::{
    FilterMode, FilterModule, NoiseModule, ResonatorMode, ResonatorModule, SamplerModule,
    VcoModule, Waveform,
};
use cadence_core::runtime::{
    AudioHealth, AudioInputStatus, AudioInputTelemetry, AudioStreamStatus,
};
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::theme::Theme;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const WIN_W: u32 = 1440;
const WIN_H: u32 = 900;

struct DocksRig {
    app: App,
    telemetry: AudioTelemetry,
    macro_id: NodeId,
    split_id: NodeId,
    notes_id: NodeId,
    sampler_id: NodeId,
    eq_id: NodeId,
    filter_id: NodeId,
    comp_id: NodeId,
    vco_id: NodeId,
    resonator_id: NodeId,
}

fn synth_sample(frames: usize) -> Arc<SampleData> {
    let sr = 48_000_u32;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let transient = (1.0 - ((i % 7_500) as f32 / 7_500.0)).powf(2.4);
        let env = (1.0 - (i as f32 / frames as f32) * 0.45).max(0.15);
        let s = (((t * 196.0 * std::f32::consts::TAU).sin()
            + 0.4 * (t * 392.0 * std::f32::consts::TAU).sin()
            + 0.25 * (t * 98.0 * std::f32::consts::TAU).cos())
            * transient
            * env
            * 0.85)
            .clamp(-0.98, 0.98);
        left.push(s);
        right.push((s * 0.9 + 0.08 * (t * 5.0).sin()).clamp(-0.98, 0.98));
    }
    let lbox = left.into_boxed_slice();
    let rbox = right.into_boxed_slice();
    let peaks =
        compute_waveform_peaks_window(&lbox, Some(&rbox), 0, frames, PEAK_BINS).into_boxed_slice();
    let slices = (0..6)
        .map(|idx| SampleSlice {
            frame: (frames * idx) / 6,
            label: Some(format!("S{}", idx + 1)),
        })
        .collect();
    Arc::new(SampleData {
        path_label: "/virtual/studio/samples/break_126_chop.wav".into(),
        resolved_path: PathBuf::from("/virtual/studio/samples/break_126_chop.wav"),
        name: "break_126_chop.wav".into(),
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
            loop_start: frames / 6,
            loop_end: (frames * 5) / 6,
            slices,
            ..SampleMetadata::default()
        },
    })
}

fn build_docks_rig() -> DocksRig {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    io.insert_sample(
        "/virtual/studio/samples/break_126_chop.wav",
        synth_sample(60_000),
    );

    let mut proj = Project::new("Studio Docks & Visualizers");
    proj.meta.bpm = 126.0;
    proj.meta.scale = ScaleSpec::minor(60); // C Minor
    proj.meta.time_signature = TimeSignature::new(5, 4).unwrap();

    let master = proj.graph.master_bus_id().unwrap();
    let synth_bus = proj
        .graph
        .insert_node("Synth Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let drum_bus = proj
        .graph
        .insert_node("Drum Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let fx_return = proj
        .graph
        .insert_node(
            "Hall Return",
            NodeBody::Bus(BusSpec {
                role: BusRole::Return,
                ..BusSpec::default()
            }),
        )
        .unwrap();
    for b in [synth_bus, drum_bus, fx_return] {
        proj.graph
            .connect_wire(
                (b, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }

    // 1. Project Macros bound to targets.
    let m1 = proj
        .graph
        .insert_node(
            "Filter Bloom",
            NodeBody::Macro(MacroSpec {
                value: 0.62,
                bipolar: false,
            }),
        )
        .unwrap();
    let m2 = proj
        .graph
        .insert_node(
            "Timbre Tilt",
            NodeBody::Macro(MacroSpec {
                value: 0.74,
                bipolar: true,
            }),
        )
        .unwrap();
    let _m3 = proj
        .graph
        .insert_node(
            "Space Send",
            NodeBody::Macro(MacroSpec {
                value: 0.0, // Exercises zero-state unipolar gauge SPOT fix!
                bipolar: false,
            }),
        )
        .unwrap();

    // 2. DSP & Synth nodes.
    let eq_id = proj
        .graph
        .insert_node(
            "Master Sculpt EQ",
            NodeBody::Eq(EqPatch {
                hpf_hz: 45.0,
                low_db: 3.2,
                mid_db: -4.5,
                mid_hz: 820.0,
                mid_q: 1.5,
                high_db: 4.0,
            }),
        )
        .unwrap();
    let filter_id = proj
        .graph
        .insert_node(
            "Acid Ladder LP",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::AcidLowPass,
                cutoff_hz: 1_450.0,
                resonance: 0.62,
                drive: 0.35,
                mix: 0.92,
                ..FilterModule::default()
            }),
        )
        .unwrap();
    let comp_id = proj
        .graph
        .insert_node(
            "Bus Glue Comp",
            NodeBody::Compressor(CompressorPatch {
                threshold_db: -18.0,
                ratio: 5.5,
                attack_ms: 6.0,
                release_ms: 95.0,
                makeup_db: 3.5,
                mix: 0.85,
            }),
        )
        .unwrap();
    let vco_id = proj
        .graph
        .insert_node(
            "Supersaw Lead",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                pulse_width: 0.42,
                unison_voices: 5,
                unison_detune_cents: 18.0,
                level: 0.88,
                ..VcoModule::default()
            }),
        )
        .unwrap();
    let resonator_id = proj
        .graph
        .insert_node(
            "Modal Marimba",
            NodeBody::Resonator(ResonatorModule {
                mode: ResonatorMode::Bar,
                fixed_hz: 261.63,
                structure: 0.45,
                decay_ms: 1_200.0,
                brightness: 0.72,
                position: 0.30,
                ..ResonatorModule::default()
            }),
        )
        .unwrap();

    proj.graph
        .connect_wire(
            (m1, OutPort::Out),
            (filter_id, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.26,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (m1, OutPort::Out),
            (resonator_id, InPort::Param(ParamId(7))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.25,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (m2, OutPort::Out),
            (eq_id, InPort::Param(ParamId(2))),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vco_id, OutPort::Out),
            (filter_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (filter_id, OutPort::Out),
            (comp_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (comp_id, OutPort::Out),
            (synth_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // 3. Split kit with 4 zones (kick, snare, closed hat with choke C1, open hat with choke C1 + mute).
    let split_id = proj
        .graph
        .insert_node("Analog Kit Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let kick_pad = proj
        .graph
        .insert_node("Sub Kick", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let snare_pad = proj
        .graph
        .insert_node("Crisp Snare", NodeBody::Noise(NoiseModule::default()))
        .unwrap();
    let ch_pad = proj
        .graph
        .insert_node("Closed Hat", NodeBody::Noise(NoiseModule::default()))
        .unwrap();
    let oh_pad = proj
        .graph
        .insert_node("Open Hat", NodeBody::Noise(NoiseModule::default()))
        .unwrap();

    let w_kick = proj
        .graph
        .connect_wire(
            (split_id, OutPort::Out),
            (kick_pad, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
        )
        .unwrap();
    let w_snare = proj
        .graph
        .connect_wire(
            (split_id, OutPort::Out),
            (snare_pad, InPort::Events),
            WirePayload::Events(EventRoute {
                low_midi: 38,
                high_midi: 40,
                root_override: None,
                low_vel: 0.20,
                high_vel: 1.0,
                choke_group: None,
                transpose: 0,
            }),
        )
        .unwrap();
    let w_ch = proj
        .graph
        .connect_wire(
            (split_id, OutPort::Out),
            (ch_pad, InPort::Events),
            WirePayload::Events(EventRoute {
                low_midi: 42,
                high_midi: 42,
                root_override: None,
                low_vel: 0.0,
                high_vel: 0.85,
                choke_group: Some(1),
                transpose: 0,
            }),
        )
        .unwrap();
    let w_oh = proj
        .graph
        .connect_wire(
            (split_id, OutPort::Out),
            (oh_pad, InPort::Events),
            WirePayload::Events(EventRoute {
                low_midi: 46,
                high_midi: 48,
                root_override: None,
                low_vel: 0.35,
                high_vel: 1.0,
                choke_group: Some(1),
                transpose: 5,
            }),
        )
        .unwrap();
    if let Some(w) = proj.graph.wire_mut(w_oh) {
        w.muted = true;
    }

    // 4. 32-step melodic pattern in C Minor / 5/4 meter for PianoRoll scroll + scale shading + VEL lane.
    let mut ns = NotesSpec {
        length_steps: 32,
        ..NotesSpec::default()
    };
    let pattern = [
        (0, 60, 0.96, 1.5, 1, 1.0, false),
        (2, 63, 0.72, 0.8, 1, 1.0, false),
        (4, 67, 0.84, 1.0, 2, 1.0, false),
        (6, 70, 0.58, 1.0, 1, 0.75, false),
        (8, 72, 0.98, 2.0, 1, 1.0, true),
        (11, 67, 0.66, 0.9, 1, 1.0, false),
        (14, 65, 0.78, 1.0, 3, 1.0, false),
        (16, 63, 0.90, 1.5, 1, 1.0, false),
        (20, 60, 0.96, 1.5, 1, 1.0, false),
        (23, 62, 0.55, 0.8, 1, 0.65, false),
        (26, 67, 0.85, 1.2, 2, 1.0, true),
        (29, 70, 0.76, 1.0, 1, 1.0, false),
    ];
    for (step, midi, vel, gate, ratchet, prob, slide) in pattern {
        ns.events.push(NoteSpan {
            step,
            micro: 0,
            gate,
            pitch: PitchSpec::Midi(midi),
            velocity: vel,
            probability: prob,
            ratchet,
            slide,
            locks: Vec::new(),
        });
    }
    let notes_id = proj
        .graph
        .insert_node("C-Min Lead 32st", NodeBody::Notes(ns))
        .unwrap();
    proj.graph
        .connect_wire(
            (proj.start_section, OutPort::Activate),
            (notes_id, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .unwrap();

    // 5. Sampler node with slices & loop.
    let sampler_id = proj
        .graph
        .insert_node("Chop Sampler", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.apply(Action::LoadSample {
        node: sampler_id,
        path: "/virtual/studio/samples/break_126_chop.wav".into(),
    })
    .unwrap();
    // Apply live modulation to Filter cutoff and Macro 1 so visual modulation cues render crisply!
    app.apply(Action::LiveValue {
        target: ParamTarget::node(filter_id, ParamId(1)),
        norm: 0.52,
    })
    .unwrap();
    app.apply(Action::LiveValue {
        target: ParamTarget::node(m1, MacroSpec::PARAM_VALUE),
        norm: 0.81,
    })
    .unwrap();

    let master_wave: Vec<f32> = (0..192)
        .map(|i| {
            let ph = i as f32 / 192.0 * std::f32::consts::TAU * 3.0;
            (ph.sin() * 0.62 + (ph * 2.0).sin() * 0.24).clamp(-0.95, 0.95)
        })
        .collect();
    let dry_vco_wave: Vec<f32> = (0..192)
        .map(|i| {
            let ph = ((i as f32 / 48.0) % 1.0) * 2.0 - 1.0;
            (ph * 0.72).clamp(-0.95, 0.95)
        })
        .collect();
    let dry_res_wave: Vec<f32> = (0..192)
        .map(|i| {
            let t = i as f32 / 192.0;
            let env = (-t * 2.4).exp();
            (((t * 14.0 * std::f32::consts::TAU).sin()
                + 0.45 * (t * 38.0 * std::f32::consts::TAU).sin())
                * env
                * 0.75)
                .clamp(-0.95, 0.95)
        })
        .collect();
    let input_wave: Vec<f32> = (0..128)
        .map(|i| ((i as f32 * 0.22).sin() * 0.45).clamp(-0.9, 0.9))
        .collect();

    let mut telemetry = AudioTelemetry {
        playing: true,
        absolute_step: 10,
        step_fraction: 0.4,
        sample_rate: 48_000,
        master_peak: [0.82, 0.78],
        master_peak_hold: [0.91, 0.88],
        master_clipped: false,
        master_waveform: master_wave,
        health: AudioHealth {
            status: AudioStreamStatus::Running,
            buffer_frames: 128,
            channels: 2,
            cpu_load: 0.16,
            ..AudioHealth::default()
        },
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            peak: [0.46, 0.41],
            peak_hold: [0.58, 0.52],
            ..AudioInputTelemetry::default()
        },
        input_waveform: input_wave,
        ..AudioTelemetry::default()
    };

    telemetry.bus_meters.insert(
        synth_bus,
        BusMeterTelemetry {
            input_peak: [0.84, 0.80],
            input_peak_hold: [0.92, 0.88],
            output_peak: [0.76, 0.73],
            output_peak_hold: [0.86, 0.84],
            hot: false,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        drum_bus,
        BusMeterTelemetry {
            input_peak: [1.06, 1.02],
            input_peak_hold: [1.12, 1.09],
            output_peak: [1.04, 1.01],
            output_peak_hold: [1.10, 1.06],
            hot: true,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        fx_return,
        BusMeterTelemetry {
            input_peak: [0.42, 0.45],
            input_peak_hold: [0.54, 0.56],
            output_peak: [0.38, 0.40],
            output_peak_hold: [0.49, 0.51],
            hot: false,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        master,
        BusMeterTelemetry {
            input_peak: [0.86, 0.83],
            input_peak_hold: [0.94, 0.90],
            output_peak: [0.82, 0.78],
            output_peak_hold: [0.91, 0.88],
            hot: false,
            clipped: false,
        },
    );

    telemetry.dynamics_meters.insert(
        comp_id,
        DynamicsMeterTelemetry {
            gain_reduction_db: 7.4,
            gr_hold_db: 10.2,
        },
    );
    telemetry.dynamics_meters.insert(
        master,
        DynamicsMeterTelemetry {
            gain_reduction_db: 2.8,
            gr_hold_db: 4.1,
        },
    );

    telemetry.wire_activity.insert(w_kick, 0.92);
    telemetry.wire_activity.insert(w_snare, 0.0);
    telemetry.wire_activity.insert(w_ch, 0.64);
    telemetry.node_activity.insert(vco_id, 0.78);
    telemetry.node_activity.insert(filter_id, 0.72);
    telemetry.node_activity.insert(resonator_id, 0.66);
    telemetry.node_activity.insert(eq_id, 0.80);

    telemetry
        .node_waveforms
        .insert(vco_id, dry_vco_wave.clone());
    telemetry.node_waveforms.insert(filter_id, dry_vco_wave);
    telemetry.node_waveforms.insert(resonator_id, dry_res_wave);
    telemetry
        .sampler_playheads
        .insert(sampler_id, vec![18_500, 34_200]);

    DocksRig {
        app,
        telemetry,
        macro_id: m1,
        split_id,
        notes_id,
        sampler_id,
        eq_id,
        filter_id,
        comp_id,
        vco_id,
        resonator_id,
    }
}

fn press_steps(app: &mut App, steps: &[&str]) {
    let seq = KeySequence::from_steps(steps.iter().map(|s| KeyStep::stroke(*s)))
        .expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

fn render_png(
    gpu: &mut HeadlessGpu,
    app: &App,
    telemetry: &AudioTelemetry,
    theme_id: ThemeId,
    out_path: &Path,
) {
    let mut view = app.workspace_view(telemetry);
    view.theme = theme_id;
    let theme = Theme::from_id(theme_id);
    let rgba = gpu
        .render_rgba8(&view, &theme)
        .expect("GPU render_rgba8 succeeded");
    assert_eq!(rgba.len(), (WIN_W * WIN_H * 4) as usize);
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > 0.05,
        "rendered frame {} should contain rich UI content, got ratio={ratio:.4}",
        out_path.display()
    );
    save_rgba8_png(out_path, WIN_W, WIN_H, &rgba).expect("write Metal GPU PNG");
}

#[test]
fn render_all_studio_docks_and_dsp_visualizers_dark_and_light() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target/gpu_docks_previews");
    std::fs::create_dir_all(&out_dir).expect("create preview dir");

    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("initialize headless Metal GPU");
    let mut rig = build_docks_rig();

    let themes = [
        (ThemeId::CadenceDark, "dark"),
        (ThemeId::StudioLight, "light"),
    ];

    // 1. MacroStrip dock
    rig.app.commit_center(rig.macro_id);
    press_steps(&mut rig.app, &["o"]);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("01_macro_strip_{suffix}.png")),
        );
    }

    // 2. SplitStrip dock
    rig.app.commit_center(rig.split_id);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("02_split_strip_{suffix}.png")),
        );
    }

    // 3. ConsoleStrip dock (via `g -> b`)
    press_steps(&mut rig.app, &["g", "b"]);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("03_console_strip_{suffix}.png")),
        );
    }

    // Close pinned console, reopen adaptive hub dock.
    press_steps(&mut rig.app, &["Esc"]);

    // 4. PianoRoll dock (32-step scrolled, scale-shaded, 5/4 meter, VEL lane)
    rig.app.commit_center(rig.notes_id);
    rig.app.set_leaf_cursor(10, 67);
    press_steps(&mut rig.app, &["o"]);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("04_piano_roll_{suffix}.png")),
        );
    }

    // 5. Waveform dock (zoomed + panned, minimap, ruler, slices, playheads, rec monitor)
    rig.app.commit_center(rig.sampler_id);
    press_steps(&mut rig.app, &["k", "L"]);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("05_waveform_{suffix}.png")),
        );
    }

    // 6. DSP Plot — EQ
    rig.app.commit_center(rig.eq_id);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("06_dsp_eq_{suffix}.png")),
        );
    }

    // 7. DSP Plot — Filter (with modulated overlay + dry scope)
    rig.app.commit_center(rig.filter_id);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("07_dsp_filter_{suffix}.png")),
        );
    }

    // 8. DSP Plot — Compressor (with soft-knee curve + active GrMeter)
    rig.app.commit_center(rig.comp_id);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("08_dsp_compressor_{suffix}.png")),
        );
    }

    // 9. DSP Plot — VCO Synth (unison waveform + isolated dry voice Oscilloscope)
    rig.app.commit_center(rig.vco_id);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("09_dsp_vco_{suffix}.png")),
        );
    }

    // 10. DSP Plot — Resonator (32-mode physical spectrum + isolated dry voice Oscilloscope)
    rig.app.commit_center(rig.resonator_id);
    for (tid, suffix) in themes {
        render_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tid,
            &out_dir.join(format!("10_dsp_resonator_{suffix}.png")),
        );
    }
}
