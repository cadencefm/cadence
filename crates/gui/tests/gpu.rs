//! Hermetic Headless Metal/`wgpu` visual verification suite across all `WorkspaceView`
//! surfaces, Full-Stage Lenses, Radial Halos, Dual-Pane Sheets, Jam HUD, and all 3 Themes.

mod common;

use cadence_app::view::{AudioTelemetry, BusMeterTelemetry, DynamicsMeterTelemetry};
use cadence_app::{
    Action, App, AssetRootKind, KeyEventKind, KeySequence, KeyStep, MemoryHostIo,
    SubgraphPresetEntry,
};
use cadence_core::config::ThemeId;
use cadence_core::graph::{
    BusSpec, CurvePoint, CurveSpec, EuclidSpec, GroupScope, InPort, MacroSpec, NodeBody, NodeId,
    NoteSpan, NotesSpec, OutPort, ParamId, PitchSpec, Project, ScoreEdge, ScoreTransition,
    SectionSpec, SegmentShape, SubgraphPreset, WireCurve, WirePayload, TICKS_PER_STEP,
};
use cadence_core::mixer::{CompressorPatch, ReverbPatch};
use cadence_core::rack::{
    DriveModule, FilterModule, NoiseModule, ResonatorModule, SamplerModule, VcoModule,
};
use cadence_core::runtime::{
    AudioDeviceInfo, AudioHealth, AudioInputStatus, AudioInputTelemetry, AudioInventory,
    AudioStreamStatus, MidiMessage,
};
use cadence_core::sampler::{SampleLoopMode, SampleSlice};
use cadence_gui::headless::{distinct_pixel_ratio, HeadlessGpu};
use cadence_gui::theme::Theme;
use common::{press_steps, save_scene_png, synth_pitched_sample, ScreenshotDir};
use std::collections::BTreeSet;
use std::path::PathBuf;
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
        io.insert_sample(
            path,
            synth_pitched_sample(name, path, frames, freq, slices, lm),
        );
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
    let make_note = |step: u32,
                     micro_ticks: i32,
                     midi: u8,
                     gate: f32,
                     velocity: f32,
                     probability: f32,
                     ratchet: u8,
                     slide: bool| {
        let mut span = NoteSpan::at_step(step as u16, PitchSpec::Midi(midi))
            .with_gate_steps(gate)
            .with_velocity(velocity);
        span.start_tick = (step * TICKS_PER_STEP).saturating_add_signed(micro_ticks);
        span.probability = probability;
        span.ratchet = ratchet;
        span.slide = slide;
        span
    };
    let notes_spec = NotesSpec {
        events: vec![
            make_note(0, 0, 62, 1.5, 0.95, 1.0, 1, false),
            make_note(2, 24, 65, 0.85, 0.72, 0.75, 1, false),
            make_note(4, 0, 72, 1.75, 1.0, 1.0, 3, true),
            make_note(7, -19, 67, 1.0, 0.80, 1.0, 1, false),
            make_note(10, 0, 74, 2.0, 0.92, 0.85, 4, false),
            make_note(13, 0, 64, 1.25, 0.78, 1.0, 2, true),
            make_note(15, 0, 60, 0.9, 0.66, 0.60, 1, false),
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
                WirePayload::activate_default(),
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
            WirePayload::activate_default(),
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
        health: AudioHealth {
            status: AudioStreamStatus::Running,
            buffer_frames: 128,
            channels: 2,
            cpu_load: 0.14,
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
        ..AudioTelemetry::default()
    };

    telemetry.bus_meters.insert(
        synth_bus,
        BusMeterTelemetry {
            input_peak: [0.88, 0.84],
            input_peak_hold: [0.96, 0.92],
            output_peak: [0.82, 0.79],
            output_peak_hold: [0.93, 0.89],
            output_rms: [0.54, 0.51],
            stereo_correlation: 0.76,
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
            output_rms: [0.68, 0.65],
            stereo_correlation: 0.91,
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
            output_rms: [0.27, 0.30],
            stereo_correlation: 0.42,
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
            output_rms: [0.57, 0.54],
            stereo_correlation: 0.82,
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

#[test]
fn headless_metal_gpu_renders_all_six_canonical_1440x900_scenes_and_themes() {
    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("HeadlessGpu 1440x900 must initialize");
    let out = ScreenshotDir::new();

    // (a) 01_starfield_cross_port.png: Starfield centered on Cross-Port Modal Pluck with Bezier wires & Arrangement Ribbon
    {
        let mut rig = build_rich_rig();
        assert_eq!(rig.app.nav().center_id, rig.modal_pluck);
        let dark_view = rig.app.workspace_view(&rig.telemetry);
        save_scene_png(
            &mut gpu,
            &dark_view,
            dark_view.theme,
            &out.path().join("01_starfield_cross_port.png"),
            0.04,
        );
        assert!(
            gpu.bloom_targets_allocated(),
            "emissive wires and playhead must exercise half-res phosphor bloom"
        );
        rig.app.config_mut().theme = ThemeId::StudioLight;
        let light_view = rig.app.workspace_view(&rig.telemetry);
        save_scene_png(
            &mut gpu,
            &light_view,
            light_view.theme,
            &out.path().join("01_starfield_studio_light.png"),
            0.04,
        );
    }

    // (b) 02_radial_sculpt_halo.png: `e` Sculpt Radial Halo blooming around focused synth/filter card
    {
        let mut rig = build_rich_rig();
        press_steps(&mut rig.app, &["l", "e"]);
        assert_eq!(rig.app.mode_name(), "RADIAL");
        let dark_view = rig.app.workspace_view(&rig.telemetry);
        save_scene_png(
            &mut gpu,
            &dark_view,
            dark_view.theme,
            &out.path().join("02_radial_sculpt_halo.png"),
            0.04,
        );
        rig.app.config_mut().theme = ThemeId::StudioLight;
        let light_view = rig.app.workspace_view(&rig.telemetry);
        save_scene_png(
            &mut gpu,
            &light_view,
            light_view.theme,
            &out.path().join("02_radial_sculpt_halo_light.png"),
            0.04,
        );
    }

    // (c) 03_phrase_bloom_note_radial.png: Phrase Bloom Full-Stage Lens + `e` Note Radial Halo
    {
        let mut rig = build_rich_rig();
        rig.app.commit_center(rig.pluck_notes);
        assert!(rig.app.dive_active_lens());
        press_steps(&mut rig.app, &["e"]);
        assert_eq!(rig.app.mode_name(), "RADIAL");
        let view = rig.app.workspace_view(&rig.telemetry);
        save_scene_png(
            &mut gpu,
            &view,
            view.theme,
            &out.path().join("03_phrase_bloom_note_radial.png"),
            0.04,
        );
    }

    // (d) 04_sheet_settings_audio.png: `g,` Dual-Pane Settings / Audio Diagnostics Sheet
    {
        let mut rig = build_rich_rig();
        press_steps(&mut rig.app, &["g", ",", "2"]);
        assert_eq!(rig.app.mode_name(), "SHEET");
        let view = rig.app.workspace_view(&rig.telemetry);
        save_scene_png(
            &mut gpu,
            &view,
            view.theme,
            &out.path().join("04_sheet_settings_audio.png"),
            0.04,
        );
    }

    // (e) 05_sheet_sample_browser.png: Dual-Pane Sample Browser Sheet with right-hand Waveform preview
    {
        let mut rig = build_rich_rig();
        press_steps(&mut rig.app, &["g", "s"]);
        assert_eq!(rig.app.mode_name(), "SHEET");
        let view = rig.app.workspace_view(&rig.telemetry);
        save_scene_png(
            &mut gpu,
            &view,
            view.theme,
            &out.path().join("05_sheet_sample_browser.png"),
            0.04,
        );
    }

    // (f) 06_jam_hud_and_soundstage.png: Jam Performance HUD + Soundstage Bus Lens + MidnightNeon / StudioLight coverage
    {
        let mut rig = build_rich_rig();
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
        let dark_view = rig.app.workspace_view(&rig.telemetry);
        let dark_rgba = save_scene_png(
            &mut gpu,
            &dark_view,
            dark_view.theme,
            &out.path().join("06_jam_hud_and_soundstage.png"),
            0.04,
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
                save_scene_png(
                    &mut gpu,
                    &view,
                    theme_id,
                    &out.path().join("07_studio_light_jam_soundstage.png"),
                    0.04,
                );
            }
        }
    }
}

#[test]
fn headless_metal_gpu_verifies_three_layer_painters_order_and_balanced_clips() {
    use cadence_gui::display::{DisplayList, Rect, TextAlign};

    let mut gpu = HeadlessGpu::new(320, 200).expect("HeadlessGpu 320x200 must initialize");
    let theme = Theme::cadence_dark();
    let mut dl = DisplayList::new(320.0, 200.0, 1.0);

    // Layer 1 (`base`): blue fill + bright text across the entire band [20..300, 40..160].
    let col_base = theme.badges.pointer;
    let col_float = theme.accent.playhead;
    let col_overlay = theme.accent.alert;

    dl.with_clip(Rect::new(0.0, 0.0, 320.0, 200.0), |dl| {
        dl.fill(Rect::new(20.0, 40.0, 280.0, 120.0), col_base);
        dl.text(
            Rect::new(24.0, 70.0, 270.0, 60.0),
            "WWWWWWWWWWWWWWWW",
            28.0,
            true,
            theme.text.primary,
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
fn headless_metal_gpu_covers_remaining_lenses_sheet_previews_and_resize() {
    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).unwrap();
    let mut rig = build_rich_rig();

    // 1. Section Conductor Lens (`Enter` on Intro section).
    rig.app.commit_center(rig.intro_sec);
    assert!(rig.app.dive_active_lens());
    let v_stave = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_stave, &Theme::cadence_dark()).unwrap();

    // 2. Breakpoint Curve Lens + `e` CurvePoint Radial (`Morph Curve`).
    rig.app.commit_center(rig.mod_curve);
    assert!(rig.app.dive_active_lens());
    press_steps(&mut rig.app, &["e"]);
    let v_curve = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_curve, &Theme::cadence_dark()).unwrap();
    press_steps(&mut rig.app, &["Esc"]);

    // 3. Analytical Filter Bode Lens (`Acid Ladder`).
    rig.app.commit_center(rig.acid_filter);
    assert!(rig.app.dive_active_lens());
    let v_flt = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_flt, &Theme::cadence_dark()).unwrap();

    // 4. Sampler Waveform & Slice Lens + `e` Slice Radial.
    rig.app.commit_center(rig.sampler_node);
    assert!(rig.app.dive_active_lens());
    press_steps(&mut rig.app, &["Tab", "e"]);
    let v_wave = rig.app.workspace_view(&rig.telemetry);
    gpu.render_rgba8(&v_wave, &Theme::cadence_dark()).unwrap();
    press_steps(&mut rig.app, &["Esc", "Esc"]);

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
        press_steps(&mut rig.app, &steps);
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
