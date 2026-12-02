//! Hermetic Headless Metal/`wgpu` visual verification suite across all `WorkspaceView`
//! surfaces, Leaf Drawers, Radial Halos, Dual-Pane Sheets, Jam HUD, and all 3 Themes.

use cadence_app::view::{AudioTelemetry, BusMeterTelemetry, DynamicsMeterTelemetry};
use cadence_app::{
    Action, App, AssetRootKind, KeyEventKind, KeySequence, KeyStep, MemoryHostIo,
    SubgraphPresetEntry,
};
use cadence_core::config::ThemeId;
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    BusSpec, CurvePoint, CurveSpec, EuclidSpec, GroupScope, InPort, MacroSpec, NodeBody, NodeId,
    NoteSpan, NotesSpec, OutPort, ParamId, PitchSpec, Project, ScoreEdge, ScoreTransition,
    SectionSpec, SegmentShape, SubgraphPreset, WireCurve, WirePayload,
};
use cadence_core::mixer::{CompressorPatch, ReverbPatch};
use cadence_core::rack::{
    DriveModule, FilterModule, NoiseModule, ResonatorModule, SamplerModule, VcoModule,
};
use cadence_core::runtime::{
    AudioDeviceInfo, AudioHealth, AudioInputStatus, AudioInputTelemetry, AudioInventory,
    AudioStreamStatus, MidiMessage,
};
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::theme::Theme;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const WIN_W: u32 = 1440;
const WIN_H: u32 = 900;

struct RichRig {
    app: App,
    telemetry: AudioTelemetry,
    intro_sec: NodeId,
    pluck_notes: NodeId,
    modal_pluck: NodeId,
    acid_filter: NodeId,
    mod_curve: NodeId,
    sampler_node: NodeId,
}

fn synth_sample(
    name: &str,
    path: &str,
    frames: usize,
    freq_hz: f32,
    slices: usize,
    loop_mode: SampleLoopMode,
) -> Arc<SampleData> {
    let sr = 48_000_u32;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let beat_env = (1.0 - ((i % 6_000) as f32 / 6_000.0)).powf(2.2);
        let global_env = (1.0 - (i as f32 / frames as f32) * 0.55).max(0.1);
        let carrier = (t * freq_hz * std::f32::consts::TAU).sin();
        let overtone = 0.45 * (t * freq_hz * 2.01 * std::f32::consts::TAU).sin();
        let sub = 0.30 * (t * freq_hz * 0.5 * std::f32::consts::TAU).cos();
        let s = ((carrier + overtone + sub) * beat_env * global_env * 0.85).clamp(-0.98, 0.98);
        left.push(s);
        right.push((s * 0.92 + 0.08 * (t * 7.0).sin()).clamp(-0.98, 0.98));
    }
    let left_box = left.into_boxed_slice();
    let right_box = right.into_boxed_slice();
    let peaks = compute_waveform_peaks_window(&left_box, Some(&right_box), 0, frames, PEAK_BINS)
        .into_boxed_slice();
    let slice_vec: Vec<SampleSlice> = (0..slices)
        .map(|idx| SampleSlice {
            frame: (frames * idx) / slices.max(1),
            label: Some(format!("S{}", idx + 1)),
        })
        .collect();
    Arc::new(SampleData {
        path_label: path.to_string(),
        resolved_path: PathBuf::from(path),
        name: name.to_string(),
        sample_rate: sr,
        channels: 2,
        frames,
        left: left_box,
        right: Some(right_box),
        peaks,
        meta: SampleMetadata {
            root_midi: 60,
            has_root: true,
            fine_cents: 0.0,
            low_midi: None,
            high_midi: None,
            low_vel: None,
            high_vel: None,
            loop_mode,
            loop_start: frames / 6,
            loop_end: (frames * 5) / 6,
            slices: slice_vec,
        },
    })
}

fn build_rich_rig() -> RichRig {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    io.set_audio_inventory(AudioInventory {
        outputs: vec![
            AudioDeviceInfo {
                name: "CoreAudio Studio DAC".into(),
                is_default: true,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![44_100, 48_000, 96_000],
                channels: 2,
                ..AudioDeviceInfo::default()
            },
            AudioDeviceInfo {
                name: "MacBook Pro Speakers".into(),
                is_default: false,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![48_000],
                channels: 2,
                ..AudioDeviceInfo::default()
            },
        ],
        inputs: vec![AudioDeviceInfo {
            name: "Studio USB Preamp 2ch".into(),
            is_default: true,
            default_sample_rate: 48_000,
            supported_sample_rates: vec![48_000, 96_000],
            channels: 2,
            ..AudioDeviceInfo::default()
        }],
        ..AudioInventory::default()
    });

    for (name, path, frames, freq, slices, lm) in [
        (
            "analog_modal_pluck_c4.wav",
            "/virtual/studio/samples/analog_modal_pluck_c4.wav",
            48_000,
            261.63,
            8,
            SampleLoopMode::Forward,
        ),
        (
            "crispy_amen_chop_126.wav",
            "/virtual/studio/samples/crispy_amen_chop_126.wav",
            72_000,
            196.0,
            8,
            SampleLoopMode::Off,
        ),
        (
            "glass_shimmer_pad_d3.wav",
            "/virtual/studio/samples/glass_shimmer_pad_d3.wav",
            64_000,
            146.83,
            4,
            SampleLoopMode::PingPong,
        ),
        (
            "warm_sub_808_glide.wav",
            "/virtual/studio/samples/warm_sub_808_glide.wav",
            36_000,
            65.41,
            2,
            SampleLoopMode::Off,
        ),
        (
            "metallic_fm_bell.wav",
            "/virtual/studio/samples/metallic_fm_bell.wav",
            42_000,
            523.25,
            6,
            SampleLoopMode::Forward,
        ),
    ] {
        io.insert_sample(path, synth_sample(name, path, frames, freq, slices, lm));
    }

    let mut project = Project::default();
    project.meta.title = "Obsidian Resonance".into();
    project.meta.bpm = 126.0;

    let intro_sec = project.start_section;
    if let Some(n) = project.graph.node_mut(intro_sec) {
        n.name = "Intro".into();
    }
    let master_bus = project
        .graph
        .master_bus_id()
        .expect("default project has Master bus");

    // Unrolled Score Timeline sections: Intro (4b) -> Verse (8b, Loop x2) -> Chorus (8b) -> Outro (4b).
    let verse_sec = project
        .graph
        .insert_node(
            "Verse",
            NodeBody::Section(SectionSpec {
                bars: 8,
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    let chorus_sec = project
        .graph
        .insert_node(
            "Chorus",
            NodeBody::Section(SectionSpec {
                bars: 8,
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    let outro_sec = project
        .graph
        .insert_node(
            "Outro",
            NodeBody::Section(SectionSpec {
                bars: 4,
                ..SectionSpec::default()
            }),
        )
        .unwrap();

    project
        .graph
        .connect_wire(
            (intro_sec, OutPort::Out),
            (verse_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: -2,
            }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (verse_sec, OutPort::Out),
            (verse_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::LoopBack { repeats: 2 },
                pickup_steps: 0,
            }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (verse_sec, OutPort::Out),
            (chorus_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: 0,
            }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (chorus_sec, OutPort::Out),
            (outro_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: 0,
            }),
        )
        .unwrap();

    // Rich Notes pattern with ratchets, probability, micro-timing, and slide glides.
    let notes_spec = NotesSpec {
        events: vec![
            NoteSpan {
                step: 0,
                micro: 0,
                pitch: PitchSpec::Midi(62),
                gate: 1.5,
                velocity: 0.95,
                probability: 1.0,
                ratchet: 1,
                slide: false,
                locks: Default::default(),
            },
            NoteSpan {
                step: 2,
                micro: 10,
                pitch: PitchSpec::Midi(65),
                gate: 0.85,
                velocity: 0.72,
                probability: 0.75,
                ratchet: 1,
                slide: false,
                locks: Default::default(),
            },
            NoteSpan {
                step: 4,
                micro: 0,
                pitch: PitchSpec::Midi(72),
                gate: 1.75,
                velocity: 1.0,
                probability: 1.0,
                ratchet: 3,
                slide: true,
                locks: Default::default(),
            },
            NoteSpan {
                step: 7,
                micro: -8,
                pitch: PitchSpec::Midi(67),
                gate: 1.0,
                velocity: 0.80,
                probability: 1.0,
                ratchet: 1,
                slide: false,
                locks: Default::default(),
            },
            NoteSpan {
                step: 10,
                micro: 0,
                pitch: PitchSpec::Midi(74),
                gate: 2.0,
                velocity: 0.92,
                probability: 0.85,
                ratchet: 4,
                slide: false,
                locks: Default::default(),
            },
            NoteSpan {
                step: 13,
                micro: 0,
                pitch: PitchSpec::Midi(64),
                gate: 1.25,
                velocity: 0.78,
                probability: 1.0,
                ratchet: 2,
                slide: true,
                locks: Default::default(),
            },
            NoteSpan {
                step: 15,
                micro: 0,
                pitch: PitchSpec::Midi(60),
                gate: 0.9,
                velocity: 0.66,
                probability: 0.60,
                ratchet: 1,
                slide: false,
                locks: Default::default(),
            },
        ],
        ..NotesSpec::default()
    };
    let pluck_notes = project
        .graph
        .insert_node("Pluck Arp", NodeBody::Notes(notes_spec))
        .unwrap();

    // Sibling Euclidean generator in Intro for Ghost Reference hits & Ensemble Stave.
    let euclid = EuclidSpec {
        pulses: 5,
        steps: 16,
        ..EuclidSpec::default()
    };
    let kick_pulse = project
        .graph
        .insert_node("Kick Pulse", NodeBody::Euclidean(euclid))
        .unwrap();

    for gen in [pluck_notes, kick_pulse] {
        project
            .graph
            .connect_wire(
                (intro_sec, OutPort::Activate),
                (gen, InPort::ScoreActivate),
                WirePayload::Activate,
            )
            .unwrap();
    }

    // Cross-Port Modal Pluck Hub + upstream/modulation/downstream neighbors.
    let exciter_noise = project
        .graph
        .insert_node("Burst Exciter", NodeBody::Noise(NoiseModule::default()))
        .unwrap();
    let modal_pluck = project
        .graph
        .insert_node(
            "Modal Pluck",
            NodeBody::Resonator(ResonatorModule::default()),
        )
        .unwrap();
    let sub_fm_vco = project
        .graph
        .insert_node("Audio FM VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let macro_spec = MacroSpec {
        value: 0.68,
        ..MacroSpec::default()
    };
    let timber_macro = project
        .graph
        .insert_node("Timbre Macro", NodeBody::Macro(macro_spec))
        .unwrap();

    let curve_spec = CurveSpec {
        points: vec![
            CurvePoint {
                step_pos: 0.0,
                value: 0.15,
                shape: SegmentShape::Smooth,
            },
            CurvePoint {
                step_pos: 4.0,
                value: 0.90,
                shape: SegmentShape::Exp(-2.0),
            },
            CurvePoint {
                step_pos: 10.0,
                value: 0.35,
                shape: SegmentShape::Linear,
            },
            CurvePoint {
                step_pos: 16.0,
                value: 0.72,
                shape: SegmentShape::Smooth,
            },
        ],
        ..CurveSpec::default()
    };
    let mod_curve = project
        .graph
        .insert_node("Morph Curve", NodeBody::Curve(curve_spec))
        .unwrap();
    project
        .graph
        .connect_wire(
            (intro_sec, OutPort::Activate),
            (mod_curve, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .unwrap();

    let acid_filter = project
        .graph
        .insert_node("Acid Ladder", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let tape_drive = project
        .graph
        .insert_node("Tape Drive", NodeBody::Drive(DriveModule::default()))
        .unwrap();
    let bus_comp = project
        .graph
        .insert_node(
            "Glue Comp",
            NodeBody::Compressor(CompressorPatch::default()),
        )
        .unwrap();
    let mut synth_bus_spec = BusSpec::group();
    synth_bus_spec.gain = 0.84;
    synth_bus_spec.pan = -0.18;
    let synth_bus = project
        .graph
        .insert_node("Synth Bus", NodeBody::Bus(synth_bus_spec))
        .unwrap();
    let mut drum_bus_spec = BusSpec::group();
    drum_bus_spec.gain = 1.15;
    let drum_bus = project
        .graph
        .insert_node("Drum Bus", NodeBody::Bus(drum_bus_spec))
        .unwrap();
    let mut fx_ret_spec = BusSpec::aux_return();
    fx_ret_spec.gain = 0.53;
    fx_ret_spec.width = 1.45;
    let fx_return = project
        .graph
        .insert_node("Shimmer Ret", NodeBody::Bus(fx_ret_spec))
        .unwrap();
    let shimmer_verb = project
        .graph
        .insert_node("Shimmer Verb", NodeBody::Reverb(ReverbPatch::default()))
        .unwrap();

    let sm = SamplerModule {
        path: Some("/virtual/studio/samples/analog_modal_pluck_c4.wav".into()),
        sample_end: 48_000,
        loop_mode: SampleLoopMode::Forward,
        loop_start: 8_000,
        loop_end: 40_000,
        slices: vec![
            SampleSlice::new(0, Some("Atk".into())),
            SampleSlice::new(12_000, Some("Body".into())),
            SampleSlice::new(24_000, Some("Tail".into())),
        ],
        ..SamplerModule::default()
    };
    let sampler_node = project
        .graph
        .insert_node("Break Sampler", NodeBody::Sampler(sm))
        .unwrap();

    // Wire Cross-Port Modal Pluck:
    // West: Pluck Arp -> PitchCv (1V/Oct) + TrigIn, Burst Exciter -> AudioIn
    project
        .graph
        .connect_wire(
            (pluck_notes, OutPort::Out),
            (modal_pluck, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (pluck_notes, OutPort::Out),
            (modal_pluck, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (exciter_noise, OutPort::Out),
            (modal_pluck, InPort::AudioIn),
            WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Add,
                amount: 0.45,
                curve: WireCurve::Linear,
                range: Some((0.0, 1.0)),
            },
        )
        .unwrap();

    // South: Audio FM VCO -> Cv (AudioToModulation!), Timbre Macro -> Param(1), Morph Curve -> Param(2)
    project
        .graph
        .connect_wire(
            (sub_fm_vco, OutPort::Out),
            (modal_pluck, InPort::Cv),
            WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Add,
                amount: 0.35,
                curve: WireCurve::SCurve,
                range: None,
            },
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (timber_macro, OutPort::Out),
            (modal_pluck, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Add,
                amount: 0.62,
                curve: WireCurve::Exp,
                range: Some((0.0, 1.0)),
            },
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (mod_curve, OutPort::Out),
            (modal_pluck, InPort::Param(ParamId(2))),
            WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Add,
                amount: 0.48,
                curve: WireCurve::Linear,
                range: Some((0.0, 1.0)),
            },
        )
        .unwrap();

    // East: Modal Pluck -> Acid Ladder & Shimmer Verb -> Buses -> Master
    project
        .graph
        .connect_wire(
            (modal_pluck, OutPort::Out),
            (acid_filter, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (modal_pluck, OutPort::Out),
            (shimmer_verb, InPort::AudioIn),
            WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Add,
                amount: 0.30,
                curve: WireCurve::Linear,
                range: Some((0.0, 1.0)),
            },
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (acid_filter, OutPort::Out),
            (tape_drive, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (tape_drive, OutPort::Out),
            (bus_comp, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (bus_comp, OutPort::Out),
            (synth_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (kick_pulse, OutPort::Out),
            (sampler_node, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (sampler_node, OutPort::Out),
            (drum_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (shimmer_verb, OutPort::Out),
            (fx_return, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    for bus in [synth_bus, drum_bus, fx_return] {
        project
            .graph
            .connect_wire(
                (bus, OutPort::Out),
                (master_bus, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }

    // Wrap synthesis voice in an unfolded Poly(8) Group so North shows both Section & Group context!
    let mut grp_members = BTreeSet::new();
    grp_members.insert(modal_pluck);
    grp_members.insert(acid_filter);
    let grp_id = project
        .graph
        .create_group(
            "Pluck Voice",
            GroupScope::Poly {
                voices: 8,
                legato: false,
                glide_ms: 0.0,
            },
            grp_members,
        )
        .unwrap();
    if let Some(g) = project.graph.group_mut(grp_id) {
        g.folded = false;
    }

    // Also register a SubgraphPreset in MemoryHostIo for SubgraphCard preview coverage!
    if let Ok(preset) = SubgraphPreset::extract(
        &project.graph,
        "Modal Pluck Chain",
        Some("Synth".into()),
        &[modal_pluck, acid_filter].into_iter().collect(),
    ) {
        io.insert_preset(SubgraphPresetEntry {
            name: "Modal Pluck Chain".into(),
            category: "Synth".into(),
            root: AssetRootKind::Factory,
            path: PathBuf::from("/virtual/studio/presets/modal_pluck_chain.preset.json"),
            preset,
        });
    }

    let mut app = App::from_project(project, io);
    app.commit_center(modal_pluck);
    app.set_playing_from_host(true);
    app.sync_transport_clock(6, 0.0);
    app.set_follow_from_host(true);
    let _ = app.apply(Action::CueSection {
        section: Some(verse_sec),
        pass: Some(1),
    });

    // Populate live audio telemetry for realistic studio meters, pulses, and diagnostics.
    let mut telemetry = AudioTelemetry {
        playing: true,
        absolute_step: 6,
        step_fraction: 0.35,
        sample_rate: 48_000,
        master_peak: [0.86, 0.82],
        master_peak_hold: [0.95, 0.91],
        master_clipped: false,
        master_waveform: Vec::new(),
        health: AudioHealth {
            status: AudioStreamStatus::Running,
            buffer_frames: 128,
            channels: 2,
            cpu_load: 0.14,
            xrun_count: 0,
            ..AudioHealth::default()
        },
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            buffer_frames: 128,
            channels: 2,
            peak: [0.38, 0.34],
            peak_hold: [0.52, 0.48],
            ..AudioInputTelemetry::default()
        },
        input_waveform: Vec::new(),
        bus_meters: Default::default(),
        dynamics_meters: Default::default(),
        node_activity: Default::default(),
        wire_activity: Default::default(),
        node_waveforms: Default::default(),
        sampler_playheads: Default::default(),
        audition_active: false,
    };

    telemetry.bus_meters.insert(
        synth_bus,
        BusMeterTelemetry {
            input_peak: [0.88, 0.84],
            input_peak_hold: [0.96, 0.92],
            output_peak: [0.82, 0.79],
            output_peak_hold: [0.93, 0.89],
            hot: false,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        drum_bus,
        BusMeterTelemetry {
            input_peak: [1.08, 1.05],
            input_peak_hold: [1.14, 1.11],
            output_peak: [1.06, 1.03],
            output_peak_hold: [1.12, 1.09],
            hot: true,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        fx_return,
        BusMeterTelemetry {
            input_peak: [0.44, 0.47],
            input_peak_hold: [0.58, 0.60],
            output_peak: [0.42, 0.45],
            output_peak_hold: [0.55, 0.57],
            hot: false,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        master_bus,
        BusMeterTelemetry {
            input_peak: [0.89, 0.85],
            input_peak_hold: [0.97, 0.94],
            output_peak: [0.86, 0.82],
            output_peak_hold: [0.95, 0.91],
            hot: false,
            clipped: false,
        },
    );
    telemetry.dynamics_meters.insert(
        bus_comp,
        DynamicsMeterTelemetry {
            gain_reduction_db: 3.8,
            gr_hold_db: 5.4,
        },
    );
    for (nid, act) in [
        (modal_pluck, 0.84),
        (pluck_notes, 0.72),
        (exciter_noise, 0.45),
        (sub_fm_vco, 0.64),
        (timber_macro, 0.68),
        (mod_curve, 0.55),
        (acid_filter, 0.79),
        (shimmer_verb, 0.46),
    ] {
        telemetry.node_activity.insert(nid, act);
    }
    for &wid in app.project().graph.wires().keys() {
        telemetry.wire_activity.insert(wid, 0.72);
    }
    telemetry
        .sampler_playheads
        .insert(sampler_node, vec![16_400]);

    RichRig {
        app,
        telemetry,
        intro_sec,
        pluck_notes,
        modal_pluck,
        acid_filter,
        mod_curve,
        sampler_node,
    }
}

fn save_scene_png(
    gpu: &mut HeadlessGpu,
    app: &App,
    telemetry: &AudioTelemetry,
    tmp_dir: &Path,
    filename: &str,
) -> Vec<u8> {
    let view = app.workspace_view(telemetry);
    let theme = Theme::from_id(view.theme);
    let rgba = gpu
        .render_rgba8(&view, &theme)
        .unwrap_or_else(|e| panic!("GPU render failed for {filename}: {e:#}"));
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > 0.04,
        "{filename}: expected rich non-blank GPU frame, got distinct_pixel_ratio={ratio:.4}"
    );
    let tmp_out = tmp_dir.join(filename);
    save_rgba8_png(&tmp_out, gpu.width(), gpu.height(), &rgba).unwrap();
    if let Some(artifact_dir) = std::env::var_os("CADENCE_SCREENSHOT_DIR") {
        let dest = PathBuf::from(artifact_dir).join(filename);
        save_rgba8_png(&dest, gpu.width(), gpu.height(), &rgba).unwrap();
    }
    rgba
}

struct TempPngDir(PathBuf);

impl TempPngDir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "cadence-gui-gpu-test-{}-{seq}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPngDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn headless_metal_gpu_renders_all_six_canonical_1440x900_scenes_and_themes() {
    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("HeadlessGpu 1440x900 must initialize");
    let tmp = TempPngDir::new();

    // (a) 01_cluster_cross_port.png: Cluster centered on Cross-Port Modal Pluck with Bezier wires & Score Ribbon
    {
        let mut rig = build_rich_rig();
        assert_eq!(rig.app.nav().center_id, rig.modal_pluck);
        save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "01_cluster_cross_port.png",
        );
        assert!(
            gpu.bloom_targets_allocated(),
            "emissive wires and playhead must exercise half-res phosphor bloom"
        );
        rig.app.config_mut().theme = ThemeId::StudioLight;
        save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "01_cluster_studio_light.png",
        );
    }

    // (b) 02_radial_sculpt_halo.png: `e` Sculpt Radial Halo blooming around focused synth/filter card
    {
        let mut rig = build_rich_rig();
        // Roam East onto `Acid Ladder` filter card and bloom `e` Sculpt Radial right around it!
        rig.app
            .handle_key_sequence(&KeySequence::from_steps(["l", "e"]).unwrap());
        assert_eq!(rig.app.mode_name(), "RADIAL");
        save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "02_radial_sculpt_halo.png",
        );
        rig.app.config_mut().theme = ThemeId::StudioLight;
        save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "02_radial_sculpt_halo_light.png",
        );
    }

    // (c) 03_piano_roll_note_radial.png: Docked Piano Roll Drawer with ratchets/ghost dots + `e` Note Radial Halo
    {
        let mut rig = build_rich_rig();
        rig.app.commit_center(rig.pluck_notes);
        rig.app.set_leaf_cursor(4, 72);
        rig.app
            .handle_key_sequence(&KeySequence::from_steps(["o", "e"]).unwrap());
        assert_eq!(rig.app.mode_name(), "RADIAL");
        save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "03_piano_roll_note_radial.png",
        );
    }

    // (d) 04_sheet_settings_audio.png: `g,` Dual-Pane Settings / Audio Diagnostics Sheet
    {
        let mut rig = build_rich_rig();
        rig.app
            .handle_key_sequence(&KeySequence::from_steps(["g", ",", "2"]).unwrap());
        assert_eq!(rig.app.mode_name(), "SHEET");
        save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "04_sheet_settings_audio.png",
        );
    }

    // (e) 05_sheet_sample_browser.png: Dual-Pane Sample Browser Sheet with right-hand Waveform preview
    {
        let mut rig = build_rich_rig();
        rig.app
            .handle_key_sequence(&KeySequence::from_steps(["g", "s"]).unwrap());
        assert_eq!(rig.app.mode_name(), "SHEET");
        save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "05_sheet_sample_browser.png",
        );
    }

    // (f) 06_jam_hud_and_console.png: Jam Performance HUD + Console Meter Strip + MidnightNeon / StudioLight coverage
    {
        let mut rig = build_rich_rig();
        // Open Console Strip (`g -> b`), toggle Jam HUD (`Ctrl+Shift+J`), enable Triad chord latch (`0`), Accent (`'`), and hold degree `1` (`C4 + Eb4 + G4` triad across white & black keys)!
        rig.app.handle_key_sequence(
            &KeySequence::from_steps([
                KeyStep::stroke("g"),
                KeyStep::stroke("b"),
                KeyStep::stroke("Ctrl+Shift+J"),
                KeyStep::stroke("0"),
                KeyStep::stroke("'"),
                KeyStep::event("1", KeyEventKind::Press),
            ])
            .unwrap(),
        );
        assert_eq!(rig.app.mode_name(), "JAM");
        let dark_rgba = save_scene_png(
            &mut gpu,
            &rig.app,
            &rig.telemetry,
            tmp.path(),
            "06_jam_hud_and_console.png",
        );

        // Verify `MidnightNeon` and `StudioLight` themes produce distinct, valid, zero-missing-glyph frames!
        for theme_id in [ThemeId::MidnightNeon, ThemeId::StudioLight] {
            rig.app.config_mut().theme = theme_id;
            let view = rig.app.workspace_view(&rig.telemetry);
            let theme = Theme::from_id(theme_id);
            let themed_rgba = gpu.render_rgba8(&view, &theme).unwrap();
            assert_ne!(themed_rgba, dark_rgba);
            assert!(distinct_pixel_ratio(&themed_rgba, theme.surface.canvas) > 0.04);
            if theme_id == ThemeId::StudioLight {
                if let Some(artifact_dir) = std::env::var_os("CADENCE_SCREENSHOT_DIR") {
                    let dest = PathBuf::from(artifact_dir).join("07_studio_light_jam_console.png");
                    save_rgba8_png(&dest, gpu.width(), gpu.height(), &themed_rgba).unwrap();
                }
            }
        }
    }
}

#[test]
fn headless_metal_gpu_verifies_three_layer_painters_order_and_balanced_clips() {
    use cadence_gui::display::{DisplayList, Rect, TextAlign};
    use cadence_gui::theme::Color;

    let mut gpu = HeadlessGpu::new(320, 200).expect("HeadlessGpu 320x200 must initialize");
    let theme = Theme::cadence_dark();
    let mut dl = DisplayList::new(320.0, 200.0, 1.0);

    // Layer 1 (`base`): blue fill + bright text across the entire band [20..300, 40..160].
    let col_base = Color::rgb(30, 80, 200);
    let col_float = Color::rgb(40, 190, 90);
    let col_overlay = Color::rgb(220, 70, 50);

    dl.with_clip(Rect::new(0.0, 0.0, 320.0, 200.0), |dl| {
        dl.fill(Rect::new(20.0, 40.0, 280.0, 120.0), col_base);
        dl.text(
            Rect::new(24.0, 70.0, 270.0, 60.0),
            "WWWWWWWWWWWWWWWW",
            28.0,
            true,
            Color::rgb(255, 255, 255),
            TextAlign::Left,
        );
    });
    assert_eq!(dl.clip_depth(), 1);

    // Layer 2 (`base_float`): green emissive pill covering [100..260, 40..160] strictly ABOVE base text.
    dl.begin_base_float();
    dl.with_clip(Rect::new(100.0, 40.0, 160.0, 120.0), |dl| {
        dl.rounded_glow(Rect::new(100.0, 40.0, 160.0, 120.0), col_float, 0.0, 0.45);
    });
    assert_eq!(dl.clip_depth(), 1);

    // Layer 3 (`overlay`): opaque red modal covering [180..260, 40..160] strictly ABOVE base_float.
    dl.begin_overlay();
    dl.with_clip(Rect::new(180.0, 40.0, 80.0, 120.0), |dl| {
        dl.fill(Rect::new(180.0, 40.0, 80.0, 120.0), col_overlay);
    });
    assert_eq!(dl.clip_depth(), 1);

    let rgba = gpu
        .render_display_list_rgba8(&dl, &theme)
        .expect("3-layer DisplayList must render cleanly on GPU");
    let px = |x: u32, y: u32| -> [u8; 3] {
        let idx = ((y * 320 + x) * 4) as usize;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2]]
    };

    // Sample interior of `base`-only region (x=50, y=50): blue dominates.
    let p_base = px(50, 50);
    assert!(
        p_base[2] > p_base[0] + 60 && p_base[2] > p_base[1] + 40,
        "expected base blue at (50, 50), got {p_base:?}"
    );

    // Sample interior of `base_float` region right over base text (x=140, y=100): green dominates cleanly!
    let p_float = px(140, 100);
    assert!(
        p_float[1] > p_float[0] + 50 && p_float[1] > p_float[2] + 40,
        "expected base_float green covering base text at (140, 100), got {p_float:?}"
    );

    // Sample interior of `overlay` region (x=220, y=100): crisp red dominates with zero green bleed.
    let p_overlay = px(220, 100);
    assert!(
        p_overlay[0] > p_overlay[1] + 80 && p_overlay[0] > p_overlay[2] + 80,
        "expected overlay red covering base_float at (220, 100), got {p_overlay:?}"
    );
}

#[test]
fn headless_metal_gpu_covers_remaining_drawers_sheet_previews_and_resize() {
    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).unwrap();
    let mut rig = build_rich_rig();

    // 1. Section Ensemble Stave drawer (`o` on Intro section).
    rig.app.commit_center(rig.intro_sec);
    rig.app
        .handle_key_sequence(&KeySequence::from_steps(["o"]).unwrap());
    let v_stave = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_stave, &Theme::cadence_dark()).unwrap();

    // 2. Breakpoint Curve drawer + `e` CurvePoint Radial (`o`, `e` on Morph Curve).
    rig.app.commit_center(rig.mod_curve);
    rig.app
        .handle_key_sequence(&KeySequence::from_steps(["e"]).unwrap());
    let v_curve = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_curve, &Theme::cadence_dark()).unwrap();
    rig.app
        .handle_key_sequence(&KeySequence::from_steps(["Esc"]).unwrap());

    // 3. Analytical Filter Transfer Curve drawer (`Acid Ladder`).
    rig.app.commit_center(rig.acid_filter);
    let v_flt = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_flt, &Theme::cadence_dark()).unwrap();

    // 4. Sampler Waveform drawer + `e` Slice Radial.
    rig.app.commit_center(rig.sampler_node);
    rig.app
        .handle_key_sequence(&KeySequence::from_steps(["Tab", "e"]).unwrap());
    let v_wave = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_wave, &Theme::cadence_dark()).unwrap();
    rig.app
        .handle_key_sequence(&KeySequence::from_steps(["Esc", "o"]).unwrap());

    // 5. Remaining SheetPreview variants: ThemePreview (`g,`), MidiMonitor (`g, -> 3`), SubgraphCard (`gs -> 2`), HelpDoc (`?`).
    let _ = rig.app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 62,
        velocity: 100,
    });
    let _ = rig.app.handle_midi(MidiMessage::NoteOff {
        channel: 0,
        note: 62,
    });
    for steps in [
        vec!["g", ","],
        vec!["3"],
        vec!["Esc", "g", "s", "2"],
        vec!["Esc", "?"],
        vec!["Esc", "f", "f"],
    ] {
        rig.app
            .handle_key_sequence(&KeySequence::from_steps(steps).unwrap());
        let view = rig.app.workspace_view(&rig.telemetry);
        gpu.render_rgba8(&view, &Theme::cadence_dark()).unwrap();
    }

    // 6. Minimum supported window resize (`800x520`) renders cleanly without clip imbalance or missing glyphs.
    gpu.resize(800, 520);
    let compact_view = rig.app.workspace_view(&rig.telemetry);
    let compact_rgba = gpu
        .render_rgba8(&compact_view, &Theme::studio_light())
        .unwrap();
    assert_eq!(compact_rgba.len(), 800 * 520 * 4);
}

#[test]
fn headless_metal_gpu_verifies_dense_8_east_3_south_windowing_and_inline_flash() {
    use cadence_gui::canvas::cluster::ClusterViewportLayout;
    use cadence_gui::display::Rect;

    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("HeadlessGpu 1440x900 must initialize");
    let tmp = TempPngDir::new();
    let io = Arc::new(MemoryHostIo::new("/virtual/dense"));

    let mut project = Project::new("Dense Spatial Rig");
    project.meta.bpm = 128.0;
    let base_sec = project.start_section;
    if let Some(n) = project.graph.node_mut(base_sec) {
        n.name = "Drop 1".into();
    }
    let build_sec = project
        .graph
        .insert_node(
            "Build",
            NodeBody::Section(SectionSpec {
                bars: 8,
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    let climax_sec = project
        .graph
        .insert_node(
            "Drop 2 Climax",
            NodeBody::Section(SectionSpec {
                bars: 16,
                base_section: Some(base_sec),
                ..SectionSpec::default()
            }),
        )
        .unwrap();

    // Score timeline chain: Drop 1 -> Build -> Drop 2 Climax
    project
        .graph
        .connect_wire(
            (base_sec, OutPort::Out),
            (build_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::default()),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (build_sec, OutPort::Out),
            (climax_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::default()),
        )
        .unwrap();

    // 3 South outgoing transitions from climax_sec
    for (i, name) in ["Breakdown", "Bridge", "Outro"].iter().enumerate() {
        let next_sec = project
            .graph
            .insert_node(
                *name,
                NodeBody::Section(SectionSpec {
                    bars: 8,
                    ..SectionSpec::default()
                }),
            )
            .unwrap();
        let trans = if i == 0 {
            ScoreTransition::Next
        } else {
            ScoreTransition::VoltaPass {
                pass: (i + 1) as u8,
            }
        };
        project
            .graph
            .connect_wire(
                (climax_sec, OutPort::Out),
                (next_sec, InPort::ScoreIn),
                WirePayload::Score(ScoreEdge {
                    transition: trans,
                    pickup_steps: 0,
                }),
            )
            .unwrap();
    }

    // 8 East active generators connected to climax_sec (dense stress case!)
    let mut east_nodes = Vec::new();
    for (idx, name) in [
        "Kick 4x4",
        "Euclid Hats",
        "909 Backbeat",
        "Sub Offbeat",
        "Chord Cell",
        "Sparkle Arp",
        "Anthem Hook",
        "Riser Lead",
    ]
    .iter()
    .enumerate()
    {
        let body = if idx % 2 == 0 {
            NodeBody::Notes(NotesSpec::default())
        } else {
            NodeBody::Euclidean(EuclidSpec::default())
        };
        let nid = project.graph.insert_node(*name, body).unwrap();
        project
            .graph
            .connect_wire(
                (climax_sec, OutPort::Activate),
                (nid, InPort::ScoreActivate),
                WirePayload::Activate,
            )
            .unwrap();
        east_nodes.push(nid);
    }

    let mut app = App::from_project(project, io);
    app.commit_center(climax_sec);
    let tel = AudioTelemetry::default();
    let view = app.workspace_view(&tel);

    assert_eq!(view.cluster.east.len(), 8);
    assert_eq!(view.cluster.south.len(), 3);
    assert!(
        view.cluster.ghosts.is_empty(),
        "resting cluster must not render ghost slots until `a` is armed"
    );
    assert!(
        !view.cluster.transport_active,
        "stopped transport must report transport_active == false (zero frozen wire orbs)"
    );

    // Verify mathematical zero-overlap & corner-collision immunity at full height AND drawer+jam height!
    for cluster_rect in [
        Rect::new(0.0, 82.0, 1440.0, 790.0),
        Rect::new(0.0, 82.0, 1440.0, 400.0),
        Rect::new(0.0, 82.0, 800.0, 390.0),
    ] {
        let layout = ClusterViewportLayout::compute(cluster_rect, &view.cluster);
        assert!(
            layout
                .overflow_pills
                .iter()
                .any(|p| p.sector == cadence_app::CompassDir::East && p.label.starts_with("▼ +")),
            "8 East cards must emit a clean `▼ +N` overflow pill for rect {cluster_rect:?}"
        );
        // Zero pairwise card bounding-box overlap across every placed card!
        for i in 0..layout.placed_cards.len() {
            for j in (i + 1)..layout.placed_cards.len() {
                let a = layout.placed_cards[i].rect;
                let b = layout.placed_cards[j].rect;
                assert!(
                    a.intersect(b).is_empty(),
                    "Card overlap detected in {cluster_rect:?}: {:?} vs {:?}",
                    layout.placed_cards[i],
                    layout.placed_cards[j]
                );
            }
        }
        // North and South cards must stay strictly inside `[west_col_right + 24, east_col_left - 24]`!
        let ns_min = layout.west_col_right + 24.0 - 0.1;
        let ns_max = layout.east_col_left - 24.0 + 0.1;
        for card in &layout.placed_cards {
            if matches!(
                card.sector,
                Some(cadence_app::CompassDir::North | cadence_app::CompassDir::South)
            ) {
                assert!(
                    card.rect.x >= ns_min && card.rect.right() <= ns_max,
                    "North/South card {:?} violated corner clearance [{ns_min}, {ns_max}] in {cluster_rect:?}",
                    card.rect
                );
            }
        }
    }

    // Roam down to the 8th East card and verify focus-windowing brings it cleanly on screen with `▲ +N`!
    app.handle_key_sequence(
        &KeySequence::from_steps(["l", "j", "j", "j", "j", "j", "j", "j"]).unwrap(),
    );
    let scrolled_view = app.workspace_view(&tel);
    let scrolled_layout =
        ClusterViewportLayout::compute(Rect::new(0.0, 82.0, 1440.0, 790.0), &scrolled_view.cluster);
    assert!(
        scrolled_layout
            .rect_for(cadence_app::view::prelude::ClusterEndpoint::Node(
                east_nodes[7]
            ))
            .is_some(),
        "8th East card must be windowed into view when focused"
    );
    assert!(
        scrolled_layout
            .overflow_pills
            .iter()
            .any(|p| p.sector == cadence_app::CompassDir::East && p.label.starts_with("▲ +")),
        "Scrolling down into East must emit `▲ +N` upper overflow pill"
    );

    // Render dense 8-East + 3-South scene in both CadenceDark and StudioLight!
    save_scene_png(
        &mut gpu,
        &app,
        &tel,
        tmp.path(),
        "08_dense_windowed_cluster_dark.png",
    );
    app.config_mut().theme = ThemeId::StudioLight;
    save_scene_png(
        &mut gpu,
        &app,
        &tel,
        tmp.path(),
        "08_dense_windowed_cluster_light.png",
    );

    // Inline Flash (`f`) scene: zero Hub occlusion (`view.radial.is_none()`), tags stamped on BaseFloat!
    app.config_mut().theme = ThemeId::CadenceDark;
    app.handle_key_sequence(&KeySequence::from_steps(["f"]).unwrap());
    let flash_view = app.workspace_view(&tel);
    assert!(
        flash_view.radial.is_none(),
        "Inline Flash must NOT emit a center RadialHalo covering the Hub"
    );
    assert!(flash_view.cluster.flash_active);
    assert!(
        flash_view
            .cluster
            .east
            .iter()
            .any(|c| c.flash_tag.is_some()),
        "Visible cluster cards must carry inline Flash SafeTags"
    );
    save_scene_png(
        &mut gpu,
        &app,
        &tel,
        tmp.path(),
        "09_flash_inline_zero_occlusion_dark.png",
    );
    app.config_mut().theme = ThemeId::StudioLight;
    save_scene_png(
        &mut gpu,
        &app,
        &tel,
        tmp.path(),
        "09_flash_inline_zero_occlusion_light.png",
    );

    // On-demand `a` Attach armed ghost slots!
    app.config_mut().theme = ThemeId::CadenceDark;
    app.handle_key_sequence(&KeySequence::from_steps(["Esc", "a"]).unwrap());
    let attach_view = app.workspace_view(&tel);
    assert_eq!(attach_view.cluster.ghosts.len(), 4);
    assert!(attach_view.cluster.ghosts.iter().all(|g| g.armed));
    save_scene_png(
        &mut gpu,
        &app,
        &tel,
        tmp.path(),
        "10_attach_armed_ghosts_dark.png",
    );
}
