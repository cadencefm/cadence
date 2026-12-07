//! Synthetic, self-contained full-engine test fixtures covering every studio
//! effect kind, modular rack primitive, mixer routing topology, PDC alignment
//! path, muted-channel metering path, silent sleep window, and live modulation
//! lane — built directly on the unified [`cadence_core::graph::Project`] model.

use cadence_core::eval::compile_execution_plan;
use cadence_core::filter_patterns::CompiledFilterPattern;
use cadence_core::graph::{
    BusRole, BusSpec, ChordVoicing, CombineMode, CurveClock, CurveDomain, CurvePoint, CurveSpec,
    EventRoute, GroupScope, InPort, NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamId,
    ParamTarget, PitchSpec, Project, ScoreEdge, SectionSpec, SegmentShape, SplitSpec, TransformOp,
    WireCurve, WirePayload,
};
use cadence_core::mixer::{
    ChannelRef, ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, EffectKind,
    EffectKindTag, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::music::EndRule;
use cadence_core::rack::{
    drum_midi, module_sample_key, DriveModule, EnvModule, FilterMode, FilterModule, LfoModule,
    LfoShape, NoiseColor, NoiseModule, PitchTracking, ResonatorMode, ResonatorModule,
    SamplerModule, TriggerMode, VcaModule, VcoModule, Waveform,
};
use cadence_core::runtime::SampleBank;
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata};
use cadence_core::score::ScoreWindow;
use std::collections::{BTreeSet, HashSet};
use std::f64::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;

/// Complete synthetic kitchen-sink fixture ready for engine/mixer/render tests.
pub(crate) struct KitchenSinkFixture {
    pub project: Project,
    pub score: ScoreWindow,
    pub samples: SampleBank,
}

/// Build a synthetic mono sine wave `SampleData` for self-contained engine tests.
pub(crate) fn synthetic_mono_sample(
    frames: usize,
    sample_rate: u32,
    freq_hz: f64,
) -> Arc<SampleData> {
    let left: Box<[f32]> = (0..frames)
        .map(|i| (TAU * freq_hz * i as f64 / f64::from(sample_rate)).sin() as f32)
        .collect::<Vec<_>>()
        .into_boxed_slice();
    Arc::new(SampleData {
        path_label: "./test.wav".into(),
        resolved_path: PathBuf::from("test.wav"),
        name: "test".into(),
        sample_rate,
        channels: 1,
        frames,
        left,
        right: None,
        peaks: vec![(-1.0, 1.0); 64].into_boxed_slice(),
        meta: SampleMetadata::default(),
    })
}

/// Voltage-averaged Mid (`0.5 * (L + R)`) RMS across `frames[start..end]`.
pub(crate) fn mid_rms_window(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.is_empty() {
        return 0.0;
    }
    let energy: f64 = slice
        .iter()
        .map(|&[l, r]| {
            let m = 0.5 * (f64::from(l) + f64::from(r));
            m * m
        })
        .sum();
    (energy / (slice.len() as f64)).sqrt()
}

/// Single-channel (`ch = 0` Left, `ch = 1` Right) RMS across `frames[start..end]`.
pub(crate) fn channel_rms_window(frames: &[[f32; 2]], ch: usize, start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.is_empty() {
        return 0.0;
    }
    let energy: f64 = slice
        .iter()
        .map(|f| {
            let s = f64::from(f[ch]);
            s * s
        })
        .sum();
    (energy / (slice.len() as f64)).sqrt()
}

/// Zero-crossing rate of the Mid (`0.5 * (L + R)`) waveform across `frames[start..end]`.
pub(crate) fn zero_crossing_rate_window(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.len() < 2 {
        return 0.0;
    }
    let mut crossings = 0usize;
    let mut prev = 0.5 * (slice[0][0] + slice[0][1]);
    for &[l, r] in &slice[1..] {
        let cur = 0.5 * (l + r);
        if (prev <= 0.0 && cur > 0.0) || (prev >= 0.0 && cur < 0.0) {
            crossings += 1;
        }
        prev = cur;
    }
    (crossings as f64) / ((slice.len() - 1) as f64)
}

fn synthetic_stereo_sample(frames: usize, sample_rate: u32) -> Arc<SampleData> {
    let sr = f64::from(sample_rate);
    let left: Box<[f32]> = (0..frames)
        .map(|i| {
            let t = i as f64 / sr;
            ((TAU * 220.0 * t).sin() * 0.55 + (TAU * 660.0 * t).sin() * 0.25) as f32
        })
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let right: Box<[f32]> = (0..frames)
        .map(|i| {
            let t = i as f64 / sr;
            ((TAU * 277.18 * t).cos() * 0.5 + (TAU * 554.37 * t).sin() * 0.25) as f32
        })
        .collect::<Vec<_>>()
        .into_boxed_slice();
    Arc::new(SampleData {
        path_label: "./synthetic_pad.wav".into(),
        resolved_path: PathBuf::from("synthetic_pad.wav"),
        name: "synthetic_pad".into(),
        sample_rate,
        channels: 2,
        frames,
        left,
        right: Some(right),
        peaks: vec![(-0.8, 0.8); 64].into_boxed_slice(),
        meta: SampleMetadata::default(),
    })
}

fn sig(amount: f32) -> WirePayload {
    WirePayload::Signal {
        mode: CombineMode::Add,
        amount,
        range: None,
        curve: WireCurve::Linear,
    }
}

fn sig_set() -> WirePayload {
    WirePayload::Signal {
        mode: CombineMode::Set,
        amount: 1.0,
        range: None,
        curve: WireCurve::Linear,
    }
}

fn add_node(p: &mut Project, name: &str, body: NodeBody) -> NodeId {
    p.graph.insert_node(name, body).expect("insert_node")
}

fn wire(p: &mut Project, from: (NodeId, OutPort), to: (NodeId, InPort)) {
    p.graph
        .connect_wire(from, to, WirePayload::signal_default())
        .expect("connect_wire");
}

fn wire_amt(p: &mut Project, from: (NodeId, OutPort), to: (NodeId, InPort), amount: f32) {
    p.graph
        .connect_wire(from, to, sig(amount))
        .expect("connect_wire amount");
}

fn deg_span(step: u16, gate: f32, degree: i8, octave: i8, vel: f32) -> NoteSpan {
    NoteSpan::at_step(
        step,
        PitchSpec::Degree {
            degree,
            accidental: 0,
            octave,
            chord: ChordVoicing::Single,
        },
    )
    .with_gate_steps(gate)
    .with_velocity(vel)
}

fn midi_span(step: u16, gate: f32, midi: u8, vel: f32) -> NoteSpan {
    NoteSpan::at_step(step, PitchSpec::Midi(midi))
        .with_gate_steps(gate)
        .with_velocity(vel)
}

fn attach_clocked_air_filter(score: &mut ScoreWindow) {
    let pattern_steps = [
        true, false, true, false, false, true, false, true, true, false, false, true, false, true,
        false, false,
    ];
    let mut steps = [0u8; cadence_core::filter_patterns::MAX_FILTER_ENV_STEPS];
    for (i, &on) in pattern_steps.iter().enumerate() {
        steps[i] = if on { 127 } else { 0 };
    }
    let pat = CompiledFilterPattern {
        resolution: 16,
        length: 16,
        smooth_attack: false,
        steps,
    };
    score.mixer.filter_env_triggers.push((200, pat));
    for dev in score.mixer.all_inserts_mut() {
        if dev.name == "AirFilter" {
            if let EffectKind::Filter(ref mut f) = dev.kind {
                f.env_node_id = Some(200);
                f.env_amount = 2.6;
                f.env_decay_ms = 90.0;
            }
        }
    }
}

fn mute_named_channel(score: &mut ScoreWindow, name: &str) {
    if let Some(cid) = score
        .mixer
        .channels
        .iter()
        .find(|c| c.name == name)
        .map(|c| c.id)
    {
        score
            .mixer
            .flags
            .set_channel_muted(ChannelRef::Channel(cid), true)
            .expect("mute channel");
    }
}

/// Build a 4-bar (`64`-step) synthetic project exercising every studio effect kind,
/// chained Groups (`MusicBus -> DrumsBus -> Master`), multi-Return sends, parallel +
/// send + sidechain-duck PDC, muted-channel live input metering, late-entering
/// `Chorus` & clocked `RhythmicFilter` sleeping across bars under live automation,
/// sub-step fractional offsets, chokes, mono legato glide, and P-locks.
pub(crate) fn kitchen_sink_fixture(sample_rate: u32) -> KitchenSinkFixture {
    let mut p = Project::new("KitchenSink");
    p.meta.bpm = 126.0;
    p.meta.scale.root_midi = 48;
    p.meta.end_rule = EndRule::Loop;

    let bar0 = p.start_section;
    if let Some(NodeBody::Section(ref mut s)) = p.graph.node_mut(bar0).map(|n| &mut n.body) {
        s.bars = 1;
    }
    let master_nid = p.graph.master_bus_id().expect("master bus");
    if let Some(NodeBody::Bus(ref mut m)) = p.graph.node_mut(master_nid).map(|n| &mut n.body) {
        m.gain = 0.85;
    }

    // Shared Master insert chain (`MasterComp -> MasterLim -> Master`).
    let master_comp = add_node(
        &mut p,
        "MasterComp",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -12.0,
            ratio: 3.0,
            attack_ms: 6.0,
            release_ms: 80.0,
            makeup_db: 1.0,
            mix: 0.75,
        }),
    );
    let master_lim = add_node(
        &mut p,
        "MasterLim",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -1.0,
            input_drive_db: 4.0,
            release_ms: 60.0,
            mix: 1.0,
        }),
    );
    wire(
        &mut p,
        (master_comp, OutPort::Out),
        (master_lim, InPort::AudioIn),
    );
    wire(
        &mut p,
        (master_lim, OutPort::Out),
        (master_nid, InPort::AudioIn),
    );

    // Group & Return buses (`MusicBus -> MusicEq -> DrumsBus -> DrumsComp -> MasterComp`).
    let grp_drums = add_node(
        &mut p,
        "DrumsBus",
        NodeBody::Bus(BusSpec {
            role: BusRole::Group,
            gain: 0.88,
            pan: 0.0,
            width: 1.0,
            duck_release_ms: 180.0,
            ..BusSpec::group()
        }),
    );
    let drums_comp = add_node(
        &mut p,
        "DrumsComp",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -14.0,
            ratio: 4.0,
            attack_ms: 4.0,
            release_ms: 60.0,
            makeup_db: 1.0,
            mix: 0.8,
        }),
    );
    wire(
        &mut p,
        (grp_drums, OutPort::Out),
        (drums_comp, InPort::AudioIn),
    );
    wire(
        &mut p,
        (drums_comp, OutPort::Out),
        (master_comp, InPort::AudioIn),
    );

    let grp_music = add_node(
        &mut p,
        "MusicBus",
        NodeBody::Bus(BusSpec {
            role: BusRole::Group,
            gain: 0.85,
            pan: 0.0,
            width: 1.0,
            duck_release_ms: 140.0,
            ..BusSpec::group()
        }),
    );
    let music_eq = add_node(
        &mut p,
        "MusicEq",
        NodeBody::Eq(EqPatch {
            hpf_hz: 90.0,
            low_db: -1.5,
            mid_db: 1.5,
            mid_hz: 2_200.0,
            mid_q: 1.0,
            high_db: 2.0,
        }),
    );
    wire(
        &mut p,
        (grp_music, OutPort::Out),
        (music_eq, InPort::AudioIn),
    );
    wire(
        &mut p,
        (music_eq, OutPort::Out),
        (grp_drums, InPort::AudioIn),
    );

    let ret_delay = add_node(
        &mut p,
        "DelayRet",
        NodeBody::Bus(BusSpec {
            role: BusRole::Return,
            gain: 0.5,
            pan: 0.0,
            width: 1.0,
            duck_release_ms: 180.0,
            ..BusSpec::aux_return()
        }),
    );
    let ret_delay_fx = add_node(
        &mut p,
        "RetDelay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 1.5,
            feedback: 0.5,
            mix: 1.0,
        }),
    );
    wire(
        &mut p,
        (ret_delay, OutPort::Out),
        (ret_delay_fx, InPort::AudioIn),
    );
    wire(
        &mut p,
        (ret_delay_fx, OutPort::Out),
        (master_comp, InPort::AudioIn),
    );

    let ret_verb = add_node(
        &mut p,
        "VerbRet",
        NodeBody::Bus(BusSpec {
            role: BusRole::Return,
            gain: 0.45,
            pan: 0.0,
            width: 1.0,
            duck_release_ms: 180.0,
            ..BusSpec::aux_return()
        }),
    );
    let ret_verb_fx = add_node(
        &mut p,
        "RetVerb",
        NodeBody::Reverb(ReverbPatch {
            size: 0.5,
            decay_seconds: 0.65,
            damping_hz: 7_200.0,
            predelay_ms: 10.0,
            mix: 1.0,
            width: 0.9,
        }),
    );
    let ret_lim = add_node(
        &mut p,
        "RetLim",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -4.0,
            input_drive_db: 3.0,
            release_ms: 50.0,
            mix: 1.0,
        }),
    );
    wire(
        &mut p,
        (ret_verb, OutPort::Out),
        (ret_verb_fx, InPort::AudioIn),
    );
    wire(
        &mut p,
        (ret_verb_fx, OutPort::Out),
        (ret_lim, InPort::AudioIn),
    );
    wire(
        &mut p,
        (ret_lim, OutPort::Out),
        (master_comp, InPort::AudioIn),
    );

    // MusicBus send -> VerbRet (0.25).
    wire_amt(
        &mut p,
        (grp_music, OutPort::Out),
        (ret_verb, InPort::AudioIn),
        0.25,
    );

    // 1. KickKit (open-modular `Split` + `KitBus` wrapped in `GroupScope::Visual` with BD + OH/CH choke group 1).
    let kit_split = add_node(&mut p, "KitSplit", NodeBody::Split(SplitSpec::default()));
    let kit_bus = add_node(&mut p, "KitBus", NodeBody::Bus(BusSpec::group()));
    let kick_vco = add_node(
        &mut p,
        "KickBody",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: 58.0,
            level: 0.85,
            ..VcoModule::default()
        }),
    );
    let kick_penv = add_node(
        &mut p,
        "KickPEnv",
        NodeBody::Env(EnvModule {
            attack_ms: 0.5,
            decay_ms: 35.0,
            sustain: 0.0,
            release_ms: 20.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    );
    let kick_vca = add_node(&mut p, "KickVca", NodeBody::Vca(VcaModule::default()));
    let kick_aenv = add_node(
        &mut p,
        "KickAEnv",
        NodeBody::Env(EnvModule {
            attack_ms: 0.5,
            decay_ms: 110.0,
            sustain: 0.0,
            release_ms: 25.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    );
    wire_amt(
        &mut p,
        (kick_penv, OutPort::Out),
        (kick_vco, InPort::PitchCv),
        2.0,
    );
    wire(
        &mut p,
        (kick_vco, OutPort::Out),
        (kick_vca, InPort::AudioIn),
    );
    wire(&mut p, (kick_aenv, OutPort::Out), (kick_vca, InPort::Cv));

    let oh_noise = add_node(
        &mut p,
        "OhNoise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 5_500.0,
            lowpass_hz: 16_000.0,
            level: 0.6,
        }),
    );
    let oh_vca = add_node(&mut p, "OhVca", NodeBody::Vca(VcaModule::default()));
    let oh_env = add_node(
        &mut p,
        "OhEnv",
        NodeBody::Env(EnvModule {
            attack_ms: 0.5,
            decay_ms: 240.0,
            sustain: 0.0,
            release_ms: 40.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    );
    wire(&mut p, (oh_noise, OutPort::Out), (oh_vca, InPort::AudioIn));
    wire(&mut p, (oh_env, OutPort::Out), (oh_vca, InPort::Cv));

    let ch_noise = add_node(
        &mut p,
        "ChNoise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::Pink,
            highpass_hz: 6_500.0,
            lowpass_hz: 15_000.0,
            level: 0.55,
        }),
    );
    let ch_vca = add_node(&mut p, "ChVca", NodeBody::Vca(VcaModule::default()));
    let ch_env = add_node(
        &mut p,
        "ChEnv",
        NodeBody::Env(EnvModule {
            attack_ms: 0.5,
            decay_ms: 35.0,
            sustain: 0.0,
            release_ms: 15.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    );
    wire(&mut p, (ch_noise, OutPort::Out), (ch_vca, InPort::AudioIn));
    wire(&mut p, (ch_env, OutPort::Out), (ch_vca, InPort::Cv));

    let kit_members = BTreeSet::from([
        kit_split, kit_bus, kick_vco, kick_penv, kick_vca, kick_aenv, oh_noise, oh_vca, oh_env,
        ch_noise, ch_vca, ch_env,
    ]);
    p.graph
        .create_group("KickKit", GroupScope::Visual, kit_members)
        .unwrap();

    p.graph
        .connect_wire(
            (kit_split, OutPort::Out),
            (kick_vco, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(drum_midi::BD)),
        )
        .unwrap();
    p.graph
        .connect_wire(
            (kit_split, OutPort::Out),
            (oh_env, InPort::Events),
            WirePayload::Events(EventRoute {
                choke_group: Some(1),
                ..EventRoute::single_pad(drum_midi::OH)
            }),
        )
        .unwrap();
    p.graph
        .connect_wire(
            (kit_split, OutPort::Out),
            (ch_env, InPort::Events),
            WirePayload::Events(EventRoute {
                choke_group: Some(1),
                ..EventRoute::single_pad(drum_midi::CH)
            }),
        )
        .unwrap();

    let kick_comp = add_node(
        &mut p,
        "KickComp",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -18.0,
            ratio: 6.0,
            attack_ms: 2.0,
            release_ms: 45.0,
            makeup_db: 2.0,
            mix: 0.9,
        }),
    );
    for &out_vca in &[kick_vca, oh_vca, ch_vca] {
        wire(&mut p, (out_vca, OutPort::Out), (kit_bus, InPort::AudioIn));
    }
    wire(
        &mut p,
        (kit_bus, OutPort::Out),
        (kick_comp, InPort::AudioIn),
    );
    wire(
        &mut p,
        (kick_comp, OutPort::Out),
        (grp_drums, InPort::AudioIn),
    );
    wire_amt(
        &mut p,
        (kick_vca, OutPort::Out),
        (ret_delay, InPort::AudioIn),
        0.25,
    );

    // 2. Mono legato Acid Bass (`voices = 1, legato = true, glide_ms = 24.0`).
    let bass_vco = add_node(
        &mut p,
        "BassVco",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.8,
            ..VcoModule::default()
        }),
    );
    let bass_flt = add_node(
        &mut p,
        "BassFlt",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 620.0,
            resonance: 0.55,
            drive: 0.35,
            vel_amount: 1.8,
            ..FilterModule::default()
        }),
    );
    let bass_vca = add_node(&mut p, "BassVca", NodeBody::Vca(VcaModule::default()));
    let bass_env = add_node(
        &mut p,
        "BassEnv",
        NodeBody::Env(EnvModule {
            attack_ms: 1.5,
            decay_ms: 140.0,
            sustain: 0.35,
            release_ms: 45.0,
            ..EnvModule::default()
        }),
    );
    wire(
        &mut p,
        (bass_vco, OutPort::Out),
        (bass_flt, InPort::AudioIn),
    );
    wire(
        &mut p,
        (bass_flt, OutPort::Out),
        (bass_vca, InPort::AudioIn),
    );
    wire(&mut p, (bass_env, OutPort::Out), (bass_vca, InPort::Cv));
    p.graph
        .create_group(
            "Bass",
            GroupScope::Poly {
                voices: 1,
                legato: true,
                glide_ms: 24.0,
            },
            BTreeSet::from([bass_vco, bass_flt, bass_vca, bass_env]),
        )
        .unwrap();

    let bass_drive = add_node(
        &mut p,
        "BassDrive",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Fold,
            drive: 0.55,
            asymmetry: 0.25,
            tone_hz: 5_200.0,
            output_db: -2.0,
            mix: 0.75,
        }),
    );
    let bass_eq = add_node(
        &mut p,
        "BassEq",
        NodeBody::Eq(EqPatch {
            hpf_hz: 55.0,
            low_db: 2.5,
            mid_db: -3.0,
            mid_hz: 650.0,
            mid_q: 1.6,
            high_db: 1.5,
        }),
    );
    let bass_lim = add_node(
        &mut p,
        "BassLim",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -3.5,
            input_drive_db: 5.0,
            release_ms: 45.0,
            mix: 1.0,
        }),
    );
    wire(
        &mut p,
        (bass_vca, OutPort::Out),
        (bass_drive, InPort::AudioIn),
    );
    wire(
        &mut p,
        (bass_drive, OutPort::Out),
        (bass_eq, InPort::AudioIn),
    );
    wire(&mut p, (bass_eq, OutPort::Out), (bass_lim, InPort::AudioIn));
    wire(
        &mut p,
        (bass_lim, OutPort::Out),
        (grp_drums, InPort::AudioIn),
    );

    // 3. Polyphonic Air synth (`Chorus` + `Filter` -> `MusicBus`).
    let air_vco = add_node(
        &mut p,
        "AirVco",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            unison_voices: 3,
            unison_detune_cents: 12.0,
            unison_width: 0.75,
            level: 0.55,
            ..VcoModule::default()
        }),
    );
    let air_lfo = add_node(
        &mut p,
        "AirLfo",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 2.5,
            sync: false,
            retrigger: false,
            ..LfoModule::default()
        }),
    );
    let air_vflt = add_node(
        &mut p,
        "AirVFlt",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_200.0,
            resonance: 0.35,
            ..FilterModule::default()
        }),
    );
    let air_vca = add_node(&mut p, "AirVca", NodeBody::Vca(VcaModule::default()));
    let air_env = add_node(
        &mut p,
        "AirEnv",
        NodeBody::Env(EnvModule {
            attack_ms: 8.0,
            decay_ms: 120.0,
            sustain: 0.5,
            release_ms: 90.0,
            ..EnvModule::default()
        }),
    );
    wire(&mut p, (air_vco, OutPort::Out), (air_vflt, InPort::AudioIn));
    wire_amt(&mut p, (air_lfo, OutPort::Out), (air_vflt, InPort::Cv), 0.4);
    wire(&mut p, (air_vflt, OutPort::Out), (air_vca, InPort::AudioIn));
    wire(&mut p, (air_env, OutPort::Out), (air_vca, InPort::Cv));
    p.graph
        .create_group(
            "Air",
            GroupScope::Poly {
                voices: 8,
                legato: false,
                glide_ms: 0.0,
            },
            BTreeSet::from([air_vco, air_lfo, air_vflt, air_vca, air_env]),
        )
        .unwrap();

    let air_chorus = add_node(
        &mut p,
        "AirChorus",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 1.35,
            depth: 0.65,
            width: 0.95,
            mix: 0.65,
        }),
    );
    let air_filter = add_node(
        &mut p,
        "AirFilter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::BandPass,
            cutoff_hz: 700.0,
            resonance: 0.55,
            drive: 0.3,
            mix: 0.85,
            ..FilterModule::default()
        }),
    );
    wire(
        &mut p,
        (air_vca, OutPort::Out),
        (air_chorus, InPort::AudioIn),
    );
    wire(
        &mut p,
        (air_chorus, OutPort::Out),
        (air_filter, InPort::AudioIn),
    );
    wire(
        &mut p,
        (air_filter, OutPort::Out),
        (grp_music, InPort::AudioIn),
    );

    // 4. Sampler (`PingPong` loop + `Resonator` -> `MusicBus`, + send -> `VerbRet`).
    let sample_frames = (sample_rate as usize / 8).max(1024);
    let sample = synthetic_stereo_sample(sample_frames, sample_rate);
    let smp_node = add_node(
        &mut p,
        "SamplerMod",
        NodeBody::Sampler(SamplerModule {
            path: Some("./synthetic_pad.wav".into()),
            root_midi: 60,
            sample_start: 0,
            sample_end: sample_frames,
            loop_mode: SampleLoopMode::PingPong,
            loop_start: 128,
            loop_end: sample_frames.saturating_sub(128).max(256),
            one_shot: false,
            ..SamplerModule::default()
        }),
    );
    let smp_vca = add_node(&mut p, "SmpVca", NodeBody::Vca(VcaModule::default()));
    let smp_env = add_node(
        &mut p,
        "SmpEnv",
        NodeBody::Env(EnvModule {
            attack_ms: 4.0,
            decay_ms: 90.0,
            sustain: 0.35,
            release_ms: 60.0,
            ..EnvModule::default()
        }),
    );
    let smp_res = add_node(
        &mut p,
        "SmpRes",
        NodeBody::Resonator(ResonatorModule {
            mode: ResonatorMode::String,
            decay_ms: 140.0,
            brightness: 0.6,
            structure: 0.45,
            mix: 0.5,
            ..ResonatorModule::default()
        }),
    );
    wire(&mut p, (smp_node, OutPort::Out), (smp_vca, InPort::AudioIn));
    wire(&mut p, (smp_env, OutPort::Out), (smp_vca, InPort::Cv));
    wire(&mut p, (smp_vca, OutPort::Out), (smp_res, InPort::AudioIn));
    p.graph
        .create_group(
            "Sampler",
            GroupScope::Poly {
                voices: 4,
                legato: false,
                glide_ms: 0.0,
            },
            BTreeSet::from([smp_node, smp_vca, smp_env, smp_res]),
        )
        .unwrap();
    wire(
        &mut p,
        (smp_res, OutPort::Out),
        (grp_music, InPort::AudioIn),
    );
    wire_amt(
        &mut p,
        (smp_res, OutPort::Out),
        (ret_verb, InPort::AudioIn),
        0.35,
    );

    // 5. MutedFX (`MutedDelay -> MutedEq -> MasterComp`; channel muted in `score.mixer.flags`
    //    so live pre-insert input metering runs while inserts stay silent).
    let muted_vco = add_node(&mut p, "MutedVco", NodeBody::Vco(VcoModule::default()));
    let muted_vca = add_node(&mut p, "MutedVca", NodeBody::Vca(VcaModule::default()));
    let muted_env = add_node(&mut p, "MutedEnv", NodeBody::Env(EnvModule::default()));
    wire(
        &mut p,
        (muted_vco, OutPort::Out),
        (muted_vca, InPort::AudioIn),
    );
    wire(&mut p, (muted_env, OutPort::Out), (muted_vca, InPort::Cv));
    p.graph
        .create_group(
            "MutedFX",
            GroupScope::Poly {
                voices: 4,
                legato: false,
                glide_ms: 0.0,
            },
            BTreeSet::from([muted_vco, muted_vca, muted_env]),
        )
        .unwrap();
    let muted_delay = add_node(
        &mut p,
        "MutedDelay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 1.0,
            feedback: 0.4,
            mix: 0.5,
        }),
    );
    let muted_eq = add_node(
        &mut p,
        "MutedEq",
        NodeBody::Eq(EqPatch {
            hpf_hz: 110.0,
            low_db: -2.0,
            mid_db: 2.0,
            mid_hz: 1_400.0,
            mid_q: 1.2,
            high_db: 2.0,
        }),
    );
    wire(
        &mut p,
        (muted_vca, OutPort::Out),
        (muted_delay, InPort::AudioIn),
    );
    wire(
        &mut p,
        (muted_delay, OutPort::Out),
        (muted_eq, InPort::AudioIn),
    );
    wire(
        &mut p,
        (muted_eq, OutPort::Out),
        (master_comp, InPort::AudioIn),
    );

    // Event generators & transforms.
    let mut kit_spans = Vec::new();
    for s in [0_u16, 4, 8, 12] {
        kit_spans.push(midi_span(s, 0.5, drum_midi::BD, 0.95));
    }
    for s in [2_u16, 10] {
        kit_spans.push(midi_span(s, 0.5, drum_midi::OH, 0.8));
    }
    for s in [3_u16, 11] {
        kit_spans.push(midi_span(s, 0.25, drum_midi::CH, 0.85));
    }
    let kit_pat = add_node(
        &mut p,
        "KitPat",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: kit_spans,
            ..NotesSpec::default()
        }),
    );
    p.graph
        .connect_wire(
            (kit_pat, OutPort::Out),
            (kit_split, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    wire_amt(
        &mut p,
        (kit_pat, OutPort::Out),
        (grp_music, InPort::SidechainTrig),
        0.6,
    );

    let mut bass_n0 = deg_span(0, 2.2, 1, 0, 0.96);
    bass_n0
        .locks
        .push((ParamTarget::node(bass_flt, ParamId(1)), 0.35));
    let mut bass_n2 = deg_span(4, 2.5, 5, 0, 0.94);
    bass_n2
        .locks
        .push((ParamTarget::node(bass_flt, ParamId(1)), 0.82));
    let bass_pat = add_node(
        &mut p,
        "BassPat",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                bass_n0,
                deg_span(2, 1.5, 3, 0, 0.78),
                bass_n2,
                deg_span(7, 1.2, 4, 0, 0.72),
                deg_span(10, 1.8, 1, 0, 0.92),
                deg_span(12, 2.0, 6, 0, 0.82),
            ],
            ..NotesSpec::default()
        }),
    );
    let bass_substep = add_node(
        &mut p,
        "BassSubStep",
        NodeBody::Transform(TransformOp::TimeScale { num: 3, den: 2 }),
    );
    wire(
        &mut p,
        (bass_pat, OutPort::Out),
        (bass_substep, InPort::MainIn),
    );
    wire(
        &mut p,
        (bass_substep, OutPort::Out),
        (bass_vco, InPort::PitchCv),
    );

    let air_chord_pitch = PitchSpec::Degree {
        degree: 1,
        accidental: 0,
        octave: 1,
        chord: ChordVoicing::Triad,
    };
    let air_pat = add_node(
        &mut p,
        "AirPat",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(0, air_chord_pitch)
                    .with_gate_steps(3.5)
                    .with_velocity(0.85),
                NoteSpan::at_step(8, air_chord_pitch)
                    .with_gate_steps(3.5)
                    .with_velocity(0.85),
            ],
            ..NotesSpec::default()
        }),
    );
    wire(&mut p, (air_pat, OutPort::Out), (air_vco, InPort::PitchCv));

    let smp_pat = add_node(
        &mut p,
        "SamplerPat",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![deg_span(0, 3.0, 1, 1, 0.85), deg_span(8, 2.5, 3, 1, 0.8)],
            ..NotesSpec::default()
        }),
    );
    wire(&mut p, (smp_pat, OutPort::Out), (smp_node, InPort::PitchCv));

    let muted_pat = add_node(
        &mut p,
        "MutedPat",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                deg_span(0, 1.0, 1, 1, 0.9),
                deg_span(4, 1.0, 3, 1, 0.85),
                deg_span(8, 1.0, 5, 1, 0.9),
                deg_span(12, 1.0, 1, 1, 0.8),
            ],
            ..NotesSpec::default()
        }),
    );
    wire(
        &mut p,
        (muted_pat, OutPort::Out),
        (muted_vco, InPort::PitchCv),
    );

    // 4 Sections (`Bar0..Bar3`, 16 steps each = 64 steps total) with deliberate sleep windows:
    // - Kick & Muted: unbound -> active all 4 bars
    // - Bass (`bass_substep`): active bars 0, 1, 3 (sleeps bar 2 = steps 32..48)
    // - Air (`air_pat`): active bars 1, 3 (sleeps bars 0 & 2)
    // - Sampler (`smp_pat`): active bars 0, 2 (sleeps bars 1 & 3)
    let new_bar = |p: &mut Project, name: &str| -> NodeId {
        add_node(
            p,
            name,
            NodeBody::Section(SectionSpec {
                bars: 1,
                ..SectionSpec::default()
            }),
        )
    };
    let bar1 = new_bar(&mut p, "Bar1");
    let bar2 = new_bar(&mut p, "Bar2");
    let bar3 = new_bar(&mut p, "Bar3");
    for &(from_s, to_s) in &[(bar0, bar1), (bar1, bar2), (bar2, bar3)] {
        p.graph
            .connect_wire(
                (from_s, OutPort::Out),
                (to_s, InPort::ScoreIn),
                WirePayload::Score(ScoreEdge::next()),
            )
            .unwrap();
    }
    let activate = |p: &mut Project, sec: NodeId, targets: &[NodeId]| {
        for &t in targets {
            p.graph
                .connect_wire(
                    (sec, OutPort::Activate),
                    (t, InPort::ScoreActivate),
                    WirePayload::activate_default(),
                )
                .unwrap();
        }
    };
    activate(&mut p, bar0, &[kit_pat, muted_pat, bass_pat, smp_pat]);
    activate(&mut p, bar1, &[kit_pat, muted_pat, bass_pat, air_pat]);
    activate(&mut p, bar2, &[kit_pat, muted_pat, smp_pat]);
    activate(&mut p, bar3, &[kit_pat, muted_pat, bass_pat, air_pat]);

    // Continuous Song-clocked modulation curves sweeping across both silent and active bars.
    let add_ramp = |p: &mut Project, name: &str, a: f32, b: f32| -> NodeId {
        add_node(
            p,
            name,
            NodeBody::Curve(CurveSpec {
                length_steps: 64,
                clock: CurveClock::Song,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: a,
                        shape: SegmentShape::Linear,
                    },
                    CurvePoint {
                        step_pos: 32.0,
                        value: b,
                        shape: SegmentShape::Linear,
                    },
                ],
                seed: None,
            }),
        )
    };
    let c_chorus = add_ramp(&mut p, "ChorusRateMod", 0.15, 0.85);
    let c_air_flt = add_ramp(&mut p, "AirFilterCutoffMod", 0.2, 0.85);
    let c_delay_fb = add_ramp(&mut p, "DelayFbMod", 0.25, 0.65);
    let c_verb_damp = add_ramp(&mut p, "VerbDampMod", 0.25, 0.9);
    let c_music_gain = add_ramp(&mut p, "MusicGainMod", 0.6, 0.95);

    for (src, dst, pid) in [
        (c_chorus, air_chorus, ParamId(0)),
        (c_air_flt, air_filter, ParamId(1)),
        (c_delay_fb, ret_delay_fx, ParamId(2)),
        (c_verb_damp, ret_verb_fx, ParamId(2)),
        (c_music_gain, grp_music, ParamId(0)),
        (c_air_flt, air_vflt, ParamId(1)),
    ] {
        p.graph
            .connect_wire((src, OutPort::Out), (dst, InPort::Param(pid)), sig_set())
            .unwrap();
    }

    p.validate()
        .expect("synthetic kitchen_sink_fixture project must validate");
    let plan = compile_execution_plan(&p, sample_rate)
        .expect("synthetic kitchen_sink_fixture must compile");
    let mut score = plan.score;
    mute_named_channel(&mut score, "MutedFX");
    attach_clocked_air_filter(&mut score);

    // Exhaustive self-check: every EffectKindTag::ALL must exist and be un-bypassed in this rig.
    let present: HashSet<EffectKindTag> = score
        .mixer
        .all_inserts()
        .filter(|d| !d.bypassed)
        .map(|d| d.kind.tag())
        .collect();
    for &tag in EffectKindTag::ALL {
        assert!(
            present.contains(&tag),
            "kitchen_sink_fixture missing active EffectKindTag::{tag:?}"
        );
    }

    let kick_inst = plan
        .voice_groups
        .iter()
        .find(|vg| vg.node_to_module.contains_key(&kick_vca))
        .expect("Kick voice group lowered")
        .inst_id;
    let oh_inst = plan
        .voice_groups
        .iter()
        .find(|vg| vg.node_to_module.contains_key(&oh_vca))
        .expect("OH voice group lowered")
        .inst_id;
    let ch_inst = plan
        .voice_groups
        .iter()
        .find(|vg| vg.node_to_module.contains_key(&ch_vca))
        .expect("CH voice group lowered")
        .inst_id;
    assert_ne!(
        oh_inst, ch_inst,
        "OH and CH pads must lower 1:1 onto distinct native instruments"
    );
    assert_ne!(
        kick_inst, oh_inst,
        "Kick pad must lower 1:1 onto its own native instrument"
    );
    assert_ne!(
        kick_inst, ch_inst,
        "Kick and CH pads must lower 1:1 onto distinct native instruments"
    );
    let inst_idx_of = |id: u64| -> u8 {
        score
            .instruments
            .iter()
            .position(|inst| inst.id == id)
            .expect("instrument in score") as u8
    };
    for (expected_idx, required_midi) in [
        (inst_idx_of(kick_inst), drum_midi::BD),
        (inst_idx_of(oh_inst), drum_midi::OH),
        (inst_idx_of(ch_inst), drum_midi::CH),
    ] {
        assert!(
            score
                .events
                .iter()
                .any(|ev| ev.inst_idx == expected_idx && ev.midi == required_midi),
            "kitchen_sink_fixture drum kit must emit MIDI {required_midi} events on inst {expected_idx}"
        );
    }

    let smp_vg = plan
        .voice_groups
        .iter()
        .find(|vg| vg.node_to_module.contains_key(&smp_node))
        .expect("Sampler voice group lowered");
    let &(zid, mid) = smp_vg.node_to_module.get(&smp_node).unwrap();
    let samples = vec![(module_sample_key(smp_vg.inst_id, zid, mid), sample)];

    KitchenSinkFixture {
        project: p,
        score,
        samples,
    }
}

/// Build a live hot-swap variant of [`kitchen_sink_fixture`] (changed BPM, effect
/// bypass toggle, Drive/Filter mode switches, and mute flip) for Take & live
/// score replacement parity tests.
pub(crate) fn kitchen_sink_hotswap_variant(base: &Project, sample_rate: u32) -> ScoreWindow {
    let mut next = base.clone();
    next.meta.bpm = 134.0;
    let node_ids: Vec<NodeId> = next.graph.nodes().keys().copied().collect();
    for nid in node_ids {
        let Some(node) = next.graph.node_mut(nid) else {
            continue;
        };
        match node.name.as_str() {
            "BassDrive" => {
                if let NodeBody::Drive(ref mut d) = node.body {
                    d.mode = DriveMode::HardClip;
                    d.drive = 0.72;
                }
            }
            "AirChorus" => {
                node.muted = true;
            }
            "AirFilter" => {
                if let NodeBody::Filter(ref mut f) = node.body {
                    f.mode = FilterMode::HighPass;
                    f.cutoff_hz = 1_100.0;
                }
            }
            _ => {}
        }
    }
    next.validate()
        .expect("kitchen_sink_hotswap_variant must validate");
    let mut score = compile_execution_plan(&next, sample_rate)
        .expect("kitchen_sink_hotswap_variant must compile")
        .score;
    mute_named_channel(&mut score, "Sampler");
    attach_clocked_air_filter(&mut score);
    score
}
